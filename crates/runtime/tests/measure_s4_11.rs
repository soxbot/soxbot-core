//! §4.11 Run 级测量 harness（T11，#84）：合成事件源，**不依赖模型**。
//!
//! 判据（Epic §4.11 逐字）：
//! - **首事件延迟**：N=20 丢前 2，中位数 **< 30ms**（run.start → 首个 delta）；
//! - **事件吞吐/连续性**：1000 events 注入 ⇒ 接收端**序号缺口 = 0**；
//! - **取消时效**：N=20，中位数 **≤ 100ms** 且 **active=0**。
//!
//! 裁定（#84 裁定 #1）：
//! - M1a 的 Run 事件传输骨架 = `EventBus`（agent→publish 的端到端在 daemon 化
//!   后测，→ T13）；
//! - **30s 全样本吞吐 → T13 批次**：门禁用 1000 events 即时注入（量级同判据，
//!   墙钟成本不进每轮 gate）；
//! - M1a 无独立 cancel API（run 级取消 = T12 AtomicBool + daemon 化 cancel
//!   路由）——取消时效按 **RunPermit 释放 → active_tasks 归零**测量。
//! - warmup 纪律与 T1 `perf_framing` 同款（前 2 样本丢弃）。

use soxbot_protocol::v1;
use soxbot_runtime::config::{ConcurrencyConfig, QueuePolicy};
use soxbot_runtime::dispatch::EventBus;
use soxbot_runtime::queue::RunGate;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// 合成 `session.message.delta` 事件体（确定性内容，不依赖模型）。
fn delta_body(seq: u64) -> v1::envelope::Body {
    v1::envelope::Body::SessionMessageDelta(v1::SessionMessageDelta {
        session_id: "s-measure".to_string(),
        run_id: "r-measure".to_string(),
        message_id: format!("m-{seq}"),
        text: format!("δ{seq}"),
        done: false,
    })
}

/// 中位数（升序取中位；样本数偶数取下中位——判据口径）。
fn median(samples: &mut [Duration]) -> Duration {
    samples.sort();
    samples[samples.len() / 2]
}

/// TC-AC2（首事件，§4.11）：N=20 丢前 2 ⇒ 中位数 < 30ms。
/// #170-M3：真性能预算墙钟上界 ⇒ 迁 perf 门禁（`#[ignore]`；unit 不再承担计时断言）。
/// 执行：`scripts/perf.sh`（快路径 `--include-ignored` 纳入）。
#[tokio::test]
#[ignore = "#170-M3 性能预算墙钟：scripts/perf.sh 快路径 --include-ignored 纳入，不进每轮 unit"]
async fn first_event_latency_median_under_30ms() {
    const N: usize = 20;
    let mut samples: Vec<Duration> = Vec::with_capacity(N);
    for _ in 0..N {
        let bus = EventBus::new();
        let mut rx = bus.attach();
        let t0 = Instant::now();
        bus.publish_body(delta_body(1))
            .expect("合成 run.start/delta 发布");
        let first = rx.recv().await.expect("首事件到达");
        let dt = t0.elapsed();
        assert!(
            matches!(first.body, Some(v1::envelope::Body::SessionMessageDelta(_))),
            "首事件必须是 delta"
        );
        samples.push(dt);
    }
    let kept = &mut samples[2..]; // 丢前 2（warmup）
    let med = median(kept);
    assert!(
        med < Duration::from_millis(30),
        "首事件中位数 {med:?} ≥ 30ms——超出 §4.11 预算"
    );
}

/// TC-AC2（吞吐连续性，§4.11）：1000 events ⇒ 缺口 = 0（30s 全样本 → T13）。
#[tokio::test]
async fn throughput_1000_events_zero_loss() {
    const N: u64 = 1000;
    // #101-T5：零丢失测量需大容量（背压语义由 dispatch::tests::tc_c6_1 覆盖）。
    let bus = soxbot_runtime::dispatch::EventBus::with_backpressure(
        10_000,
        soxbot_runtime::dispatch::BackpressurePolicy::DropOldest,
    );
    let mut rx = bus.attach();
    for i in 1..=N {
        bus.publish_body(delta_body(i))
            .unwrap_or_else(|e| panic!("publish {i} 失败：{e}"));
    }
    let mut got: u64 = 0;
    let mut expect: u64 = 1;
    let mut gaps: u64 = 0;
    while got < N {
        let env = rx.recv().await.expect("事件流");
        if env.seq != expect {
            gaps += 1; // 缺口/跳号
        }
        expect = env.seq + 1;
        got += 1;
    }
    assert_eq!(got, N, "必须全部收到");
    assert_eq!(gaps, 0, "丢失数（缺口数）必须为 0");
    assert_eq!(bus.last_seq(), N, "发布端序号一致");
}

/// TC-AC2（取消时效，§4.11）：N=20 ⇒ 中位数 ≤ 100ms 且 active=0。
/// #170-M3：同上迁 perf 门禁（结构断言 active/queued=0 的覆盖由
/// `cancel.rs` unit 与 `queue.rs` unit 承接）。
#[tokio::test]
#[ignore = "#170-M3 性能预算墙钟：scripts/perf.sh 快路径 --include-ignored 纳入，不进每轮 unit"]
async fn cancel_latency_median_under_100ms_and_zero_active() {
    const N: usize = 20;
    let cfg = ConcurrencyConfig {
        max_concurrent_runs: 1,
        per_session_max: 1,
        queue_policy: QueuePolicy::Fifo,
    };
    let gate = RunGate::new(&cfg);
    let seq = AtomicU64::new(0);
    let mut samples: Vec<Duration> = Vec::with_capacity(N);
    for _ in 0..N {
        let permit = gate
            .acquire(|_| {
                // 排队回调（本测试单许可不触发排队）
                let _ = seq.fetch_add(1, Ordering::SeqCst);
            })
            .await; // acquire 直接返回 RunPermit（E4 重试窗口内自行处理）
        let t0 = Instant::now();
        permit.release(); // "取消"语义（裁定：许可释放 → active 归零）
        while gate.active_tasks() > 0 {
            tokio::task::yield_now().await;
        }
        samples.push(t0.elapsed());
    }
    assert_eq!(gate.active_tasks(), 0, "活动任务数必须为 0");
    assert_eq!(gate.queued_tasks(), 0, "排队任务数必须为 0");
    let med = median(&mut samples[2..]); // 丢前 2（同 warmup 纪律）
    assert!(
        med <= Duration::from_millis(100),
        "取消时效中位数 {med:?} > 100ms——超出 §4.11 预算"
    );
}
