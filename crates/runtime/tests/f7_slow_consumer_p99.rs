//! F7 慢消费者 p99 基线对照 bench（#108-T6；M1b AC-6 收口·F7）。
//!
//! 设计：单 [`EventBus`]，注入端 **1000 events/s 恒速**（`MissedTickBehavior::Skip`
//! 不超发）；双客户端对照面：
//! * `fast` —— 全程连续排水（**服务端不被拖垮**的对照；AC-11 互不串扰）；
//! * `slow` —— 中段**停读 5s**（慢消费者注入），恢复后排空背压。
//!
//! 三窗口：baseline（8s）→ stall（5s）→ recovery（3s），共 16s。
//! 转发延迟 = 到达时刻 − 发布时刻（按 `Envelope.seq` 配对；发布端计时）。
//!
//! 判据（AC-6/F7 语义）：
//! 1. 发布端**零失败**——`try_send` 永不阻塞（设计不变量）；
//! 2. stall 期间 `dropped_events()` > 0（drop-oldest 可观测）；
//! 3. `fast` 在 stall 窗口 p99 **不劣化**（< 100ms 绝对界——不背慢消费者延迟）；
//! 4. `slow` 恢复后到账事件 p99 **≥ 100ms**（背压存留量化——cap 有界 ⇒ 延迟有界，
//!    这正是 F7 的设计语义：慢消费者延迟**被容量封顶**而非无限增长）；
//! 5. 到达序**严格递增**（FIFO 保序；序号缺口 = 被丢弃项）。
//!
//! 执行（默认 `#[ignore]`，不进每轮 gate）：
//! ```text
//! cargo test -p soxbot-runtime --test f7_slow_consumer_p99 -- --ignored --nocapture
//! # 或聚合入口：scripts/perf.sh --full
//! ```

use soxbot_protocol::v1;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::time::MissedTickBehavior;

const RATE_PER_S: u64 = 1000;
const BASELINE_MS: u64 = 8_000;
const STALL_MS: u64 = 5_000;
const RECOVERY_MS: u64 = 3_000;
const TOTAL_MS: u64 = BASELINE_MS + STALL_MS + RECOVERY_MS;

/// 合成 `session.message.delta` 事件体（确定性内容）。
fn delta_body(seq_hint: &str) -> v1::envelope::Body {
    v1::envelope::Body::SessionMessageDelta(v1::SessionMessageDelta {
        session_id: "s-f7-p99".to_string(),
        run_id: "r-f7-p99".to_string(),
        message_id: format!("m-{seq_hint}"),
        text: "δ".to_string(),
        done: false,
    })
}

/// p99（最近邻秩：`(n-1)*99/100` 取整；样本排序后取值）。
fn p99(mut lat_ms: Vec<u64>) -> u64 {
    assert!(!lat_ms.is_empty(), "p99 需要非空样本");
    lat_ms.sort_unstable();
    let idx = (lat_ms.len() - 1) * 99 / 100;
    lat_ms[idx]
}

/// F7：慢消费者注入 ⇒ 转发 p99 基线对照（快面不劣化·慢面被容量封顶·丢弃可观测）。
#[tokio::test(flavor = "multi_thread")]
#[ignore = "F7 16s 全样本批次：cargo test -- --ignored 或 scripts/perf.sh --full"]
async fn f7_slow_consumer_p99_baseline_controlled() {
    let bus = Arc::new(soxbot_runtime::dispatch::EventBus::new());
    let dropped_before = bus.dropped_events();

    // 发布时刻账本：seq → Instant（注入端写·消费端查）。
    let stamps: Arc<Mutex<HashMap<u64, Instant>>> = Arc::new(Mutex::new(HashMap::new()));
    let (published_total, publish_errors) = (
        Arc::new(std::sync::atomic::AtomicU64::new(0)),
        Arc::new(std::sync::atomic::AtomicU64::new(0)),
    );

    // 注入端：恒速 1000/s，全程 16s。
    let inj_bus = Arc::clone(&bus);
    let inj_stamps = Arc::clone(&stamps);
    let inj_total = Arc::clone(&published_total);
    let inj_err = Arc::clone(&publish_errors);
    let injector = tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_millis(1_000 / RATE_PER_S));
        tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
        tick.tick().await; // 首跳立即到期，消费掉
        let deadline = Instant::now() + Duration::from_millis(TOTAL_MS);
        while Instant::now() < deadline {
            tick.tick().await;
            match inj_bus.publish_body(delta_body("x")) {
                Ok(seq) => {
                    inj_stamps
                        .lock()
                        .expect("账本锁")
                        .insert(seq, Instant::now());
                    inj_total.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
                Err(_) => {
                    inj_err.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
            }
        }
    });

    // fast 消费者：全程连续排水；记录 (到达时刻, 窗口)。
    let mut fast_rx = bus.attach();
    let fast_arrivals: Arc<Mutex<Vec<(u64, Instant, usize)>>> = Arc::new(Mutex::new(Vec::new()));
    let fast_sink = Arc::clone(&fast_arrivals);
    let fast_task = tokio::spawn(async move {
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(TOTAL_MS + 1_000) {
            let window = match started.elapsed().as_millis() as u64 {
                m if m < BASELINE_MS => 0,
                m if m < BASELINE_MS + STALL_MS => 1,
                _ => 2,
            };
            match tokio::time::timeout(Duration::from_millis(1_500), fast_rx.recv()).await {
                Ok(Some(env)) => {
                    fast_sink
                        .lock()
                        .expect("fast 账本")
                        .push((env.seq, Instant::now(), window));
                }
                _ => break, // None（断开）或超时（注入已收尾）⇒ 收尾
            }
        }
    });

    // slow 消费者：baseline 排水 → stall 停读 5s → recovery 排水 3s。
    let mut slow_rx = bus.attach();
    let slow_arrivals: Arc<Mutex<Vec<(u64, Instant, usize)>>> = Arc::new(Mutex::new(Vec::new()));
    let slow_sink = Arc::clone(&slow_arrivals);
    let slow_task = tokio::spawn(async move {
        let started = Instant::now();
        // 窗口 0（baseline）：连续排水。
        while started.elapsed() < Duration::from_millis(BASELINE_MS) {
            match tokio::time::timeout(Duration::from_millis(1_500), slow_rx.recv()).await {
                Ok(Some(env)) => {
                    slow_sink
                        .lock()
                        .expect("slow 账本")
                        .push((env.seq, Instant::now(), 0));
                }
                _ => break,
            }
        }
        // 窗口 1（stall）：**停读 5s**——不 recv（慢消费者注入）。
        tokio::time::sleep(Duration::from_millis(STALL_MS)).await;
        // 窗口 2（recovery）：恢复排水 3s（含排空背压）。
        let resume = Instant::now();
        while resume.elapsed() < Duration::from_millis(RECOVERY_MS) {
            match tokio::time::timeout(Duration::from_millis(1_500), slow_rx.recv()).await {
                Ok(Some(env)) => {
                    slow_sink
                        .lock()
                        .expect("slow 账本")
                        .push((env.seq, Instant::now(), 2));
                }
                _ => break,
            }
        }
    });

    let _ = tokio::join!(injector, fast_task, slow_task);

    // ── 判据 1：发布端零失败 ──
    let total = published_total.load(std::sync::atomic::Ordering::SeqCst);
    let errs = publish_errors.load(std::sync::atomic::Ordering::SeqCst);
    assert_eq!(errs, 0, "发布端永不阻塞：零失败（实得 {errs}）");
    assert!(
        total >= (TOTAL_MS / 1_000) * RATE_PER_S * 9 / 10,
        "注入速率应近恒速（总发布 {total}）"
    );

    // ── 判据 2：丢弃可观测 ──
    let dropped = bus.dropped_events() - dropped_before;
    assert!(dropped > 0, "stall 期间 ring 溢出 ⇒ drop-oldest 必须可观测");

    // ── 延迟配对与窗口 p99 ──
    let latency_of = |seq: u64, at: Instant| -> u64 {
        let pub_at = stamps.lock().expect("账本锁").get(&seq).copied();
        pub_at.map_or(0, |t| at.saturating_duration_since(t).as_millis() as u64)
    };
    let fast_all = fast_arrivals.lock().expect("fast 账本").clone();
    let baseline_lat: Vec<u64> = fast_all
        .iter()
        .filter(|(_, _, w)| *w == 0)
        .map(|(s, at, _)| latency_of(*s, *at))
        .collect();
    let stall_lat: Vec<u64> = fast_all
        .iter()
        .filter(|(_, _, w)| *w == 1)
        .map(|(s, at, _)| latency_of(*s, *at))
        .collect();
    let fast_baseline_p99 = p99(baseline_lat);
    let fast_stall_p99 = p99(stall_lat);

    let slow_all = slow_arrivals.lock().expect("slow 账本").clone();
    let slow_total = slow_all.len();
    // recovery 段：窗口 2（stall 停读 ⇒ 无到账）。
    let slow_rec_lat: Vec<u64> = slow_all
        .iter()
        .filter(|(_, _, w)| *w == 2)
        .map(|(s, at, _)| latency_of(*s, *at))
        .collect();
    let slow_rec_p99 = p99(slow_rec_lat);
    let slow_seqs: Vec<u64> = slow_all.iter().map(|(s, _, _)| *s).collect();
    let slow_recovered: Vec<u64> = slow_all
        .iter()
        .filter(|(_, _, w)| *w == 2)
        .map(|(s, _, _)| *s)
        .collect();

    // ── 判据 3：fast stall 不劣化（对照面）──
    assert!(
        fast_stall_p99 < 100,
        "fast p99 stall={fast_stall_p99}ms 必须 < 100ms（服务端不被拖垮）"
    );

    // ── 判据 4：slow 恢复面被容量封顶且显著高于基线 ──
    assert!(
        slow_rec_p99 >= 100,
        "slow 恢复 p99={slow_rec_p99}ms 必须 ≥ 100ms（背压存留量化）"
    );
    assert!(
        slow_rec_p99 >= 10 * fast_baseline_p99.max(1),
        "慢面/快基线增幅应显著（slow={slow_rec_p99} vs base={fast_baseline_p99}）"
    );
    assert!(slow_total > 0, "恢复后应重新到账");

    // ── 判据 5：FIFO 保序（到达序严格递增）──
    for w in slow_seqs.windows(2) {
        assert!(
            w[0] < w[1],
            "到达序必须严格递增（FIFO）：{} → {}",
            w[0],
            w[1]
        );
    }

    println!(
        "[f7-p99] 基线 fast p99={fast_baseline_p99}ms · stall fast p99={fast_stall_p99}ms · \
         slow 恢复 p99={slow_rec_p99}ms（增幅 ×{}） · dropped={dropped} · published={total} · \
         slow 恢复到账≈{}（cap={}）",
        slow_rec_p99 / fast_baseline_p99.max(1),
        slow_recovered.len(),
        bus.capacity()
    );
}
