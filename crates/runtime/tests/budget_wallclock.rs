//! #170-M3 迁出的**性能预算墙钟**用例（A 类：真性能预算上界）。
//!
//! 判据源头：
//! - A3（TC-C6-1 / #101 AC-6·F7）：慢消费者在场 ⇒ 50 次发布 **< 250ms**
//!   （发布端不被拖垮）；
//! - A4（TC-C5-1 / #101 AC-5）：cancel → 许可释放 → active=0，
//!   N=20 中位数 **≤ 100ms**。
//!
//! #170-M3 裁定（业主 2026-10-29）：墙钟上界断言不进每轮 unit（CI 负载下
//! 假红源），迁 perf 门禁执行——`scripts/perf.sh` 快路径以 `--include-ignored`
//! 纳入本文件，并以 passed 计数防呆（0 用例 / 漏迁 / 改名 ⇒ 假绿被拦截）。
//!
//! 结构性断言留守 unit（不随迁）：
//! - `dispatch.rs::tc_c6_1_drop_oldest_slow_consumer`（丢弃计数 / 排水 FIFO /
//!   disconnect 计数）；
//! - `cancel.rs::tc_c5_1_cancel_latency_median_100ms`（逐轮 active=1→0 语义）。

use soxbot_protocol::v1;
use soxbot_runtime::cancel::CancelRegistry;
use soxbot_runtime::config::{ConcurrencyConfig, QueuePolicy};
use soxbot_runtime::dispatch::{BackpressurePolicy, EventBus};
use soxbot_runtime::queue::RunGate;
use std::time::{Duration, Instant};

/// 合成 `session.message.delta` 事件体（确定性内容，不依赖模型）。
fn delta_body(seq: u64) -> v1::envelope::Body {
    v1::envelope::Body::SessionMessageDelta(v1::SessionMessageDelta {
        session_id: "s-budget".to_string(),
        run_id: "r-budget".to_string(),
        message_id: format!("m-{seq}"),
        text: format!("δ{seq}"),
        done: false,
    })
}

/// A3（TC-C6-1 / #101 AC-6·F7）：慢消费者在场 ⇒ 50 次发布 < 250ms。
///
/// 计时面 = 发布端 `publish_body` 全程（慢消费者 attach 后**不读**——F7 拖垮面）。
#[tokio::test]
#[ignore = "#170-M3 性能预算墙钟：scripts/perf.sh 快路径 --include-ignored 纳入，不进每轮 unit"]
async fn tc_c6_1_publish_overhead_wallclock() {
    let bus = EventBus::with_backpressure(4, BackpressurePolicy::DropOldest);
    let _slow = bus.attach(); // 慢消费者：在场但不排水。
    let t0 = Instant::now();
    for i in 0..50 {
        bus.publish_body(delta_body(i))
            .unwrap_or_else(|e| panic!("publish {i} 失败：{e}"));
    }
    let elapsed = t0.elapsed();
    assert!(
        elapsed < Duration::from_millis(250),
        "50 次发布 {elapsed:?} ≥ 250ms——发布端预算（F7）超限"
    );
    println!(
        "[budget] A3 发布端：50 次 {elapsed:?}（< 250ms）· dropped={}（drop-oldest 可观测）",
        bus.dropped_events()
    );
}

/// A4（TC-C5-1 / #101 AC-5）：cancel → 许可释放 → active=0，N=20 中位数 ≤ 100ms。
///
/// 计时面 = `cancel()` 起至任务收尾（许可 Drop ⇒ active 归零）——与原
/// `cancel.rs::tc_c5_1` 口径逐字一致，仅迁移落位。
#[tokio::test]
#[ignore = "#170-M3 性能预算墙钟：scripts/perf.sh 快路径 --include-ignored 纳入，不进每轮 unit"]
async fn tc_c5_1_cancel_release_wallclock() {
    let gate = RunGate::new(&ConcurrencyConfig {
        max_concurrent_runs: 2,
        per_session_max: 2,
        queue_policy: QueuePolicy::Fifo,
    });
    let registry = CancelRegistry::new();
    let mut samples: Vec<Duration> = Vec::with_capacity(20);
    for i in 0..20 {
        let permit = gate.acquire(|_| {}).await;
        assert_eq!(gate.active_tasks(), 1);
        let run_id = format!("run-{i}");
        let mut rx = registry.register(&run_id);
        let handle = tokio::spawn(async move {
            // 模拟运行任务：等取消信号 ⇒ 释放许可（Drop 原地减活动计数）。
            let _ = rx.changed().await;
            drop(permit);
        });
        let t0 = Instant::now();
        assert!(registry.cancel(&run_id), "取消必须命中活动任务");
        handle.await.expect("任务收尾");
        let elapsed = t0.elapsed();
        assert_eq!(gate.active_tasks(), 0, "AC-5：取消后活动数归零");
        samples.push(elapsed);
    }
    samples.sort_unstable();
    let median = samples[samples.len() / 2];
    assert!(
        median <= Duration::from_millis(100),
        "取消时效中位数 {median:?} > 100ms——AC-5 预算超限"
    );
    println!("[budget] A4 取消时效：N=20 中位数 {median:?}（≤ 100ms）");
}
