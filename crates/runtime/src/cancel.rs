//! 运行取消注册表（#100 后 M1b 批 C T5，Issue #101 AC-5；ADR-012 L70）。
//!
//! 语义：`register(run_id)` → 执行任务持有取消监听端；`cancel(run_id)` → 广播取消并
//! 注销；`complete(run_id)` → 正常完成注销。**AC-5 判据**：cancel 后活动任务数归零
//! （RunPermit 释放），中位数 ≤ 100ms（TC-C5-1，N=20，沿用 SP1 口径）。

use std::collections::HashMap;
use std::sync::Mutex;
use tokio::sync::watch;

/// 取消注册表：run_id → 取消信号（watch；true = 已取消）。
#[derive(Default)]
pub struct CancelRegistry {
    inner: Mutex<HashMap<String, watch::Sender<bool>>>,
}

impl CancelRegistry {
    /// 新建（空表）。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 注册一个可取消任务（重复注册同 id ⇒ 覆盖旧信号端——旧任务自行收尾）。
    /// 返回监听端：`changed()` 醒来 / 初值即 true（重复注册被顶掉）⇒ 应尽快中止。
    pub fn register(&self, run_id: &str) -> watch::Receiver<bool> {
        let (tx, rx) = watch::channel(false);
        self.inner
            .lock()
            .expect("取消注册表锁")
            .insert(run_id.to_string(), tx);
        rx
    }

    /// 取消：信号广播 + 注销。返回是否确有活动任务被取消。
    pub fn cancel(&self, run_id: &str) -> bool {
        let Some(tx) = self
            .inner
            .lock()
            .expect("取消注册表锁")
            .remove(run_id)
        else {
            return false;
        };
        let _ = tx.send(true);
        true
    }

    /// 正常完成注销（无信号）。
    pub fn complete(&self, run_id: &str) {
        self.inner.lock().expect("取消注册表锁").remove(run_id);
    }

    /// 当前注册（活动/待取消）任务数。
    #[must_use]
    pub fn active(&self) -> usize {
        self.inner.lock().expect("取消注册表锁").len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ConcurrencyConfig;
    use crate::queue::RunGate;
    use std::time::{Duration, Instant};

    /// 注册/取消/完成/计数基本语义。
    #[test]
    fn registry_lifecycle() {
        let r = CancelRegistry::new();
        assert_eq!(r.active(), 0);
        let rx = r.register("run-1");
        assert_eq!(r.active(), 1);
        assert!(!*rx.borrow(), "初值未取消");
        assert!(r.cancel("run-1"), "活动任务必须被取消");
        assert!(!r.cancel("run-1"), "重复取消=未知 id");
        assert_eq!(r.active(), 0);
        let rx2 = r.register("run-2");
        r.complete("run-2");
        assert_eq!(r.active(), 0);
        assert!(!*rx2.borrow());
        // 重复注册覆盖：旧监听端被顶掉（初值语义不变，新端独立）。
        let _old = r.register("run-3");
        let _new = r.register("run-3");
        assert_eq!(r.active(), 1);
    }

    /// TC-C5-1（#101 AC-5，C-3 复验）：cancel → 运行中止 → 活动任务数=0；
    /// **N=20 中位数 ≤ 100ms**（SP1 口径）。
    #[tokio::test]
    async fn tc_c5_1_cancel_latency_median_100ms() {
        let gate = RunGate::new(&ConcurrencyConfig {
            max_concurrent_runs: 2,
            per_session_max: 2,
            queue_policy: crate::config::QueuePolicy::Fifo,
        });
        let registry = CancelRegistry::new();
        let mut samples: Vec<Duration> = Vec::new();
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
            "中位数 {median:?} 超 100ms 口径"
        );
    }
}
