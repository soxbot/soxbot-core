//! 会话级队列 + 全局信号量（T2 / Issue #74，ADR-014）。
//!
//! 判据：
//! * `concurrency.max_concurrent_runs` = **全局**同时执行的 Run 数上限（跨会话；默认 1）；
//! * `concurrency.per_session_max` = 单会话并发窗口；
//! * **`max_concurrent_runs=1` 也必须异步非阻塞**（串行 ≠ 单线程：许可等待用 `await`）；
//! * **队列必须可见**：排队时给出"为什么在等"的提示（`Queued` 事件），不得静默阻塞；
//! * **活动任务数**（E6 / AC-2 / AC-11 的机械判定依据）随占用/释放即时变化。

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::sync::Semaphore;

use crate::config::ConcurrencyConfig;

/// 运行时的并发底座（全局共享）。
pub struct RunGate {
    /// 全局信号量（`max_concurrent_runs` 个许可）。
    semaphore: Arc<Semaphore>,
    /// 单会话并发窗口。
    per_session_max: usize,
    /// 当前**已获得许可**并在执行的 Run 数（AC-2「取消后归零」的判定来源）。
    /// ★Arc：许可句柄要能跨任务移动（tokio::spawn），Drop 时独立减一。
    active: Arc<AtomicUsize>,
    /// 当前**排队中**（尚未获得许可）的 Run 数。
    queued: Arc<AtomicUsize>,
}

impl RunGate {
    /// 由并发配置构造。
    #[must_use]
    pub fn new(cfg: &ConcurrencyConfig) -> Self {
        Self {
            semaphore: Arc::new(Semaphore::new(cfg.global_permits())),
            per_session_max: cfg.per_session_permits(),
            active: Arc::new(AtomicUsize::new(0)),
            queued: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// 全局许可数（配置回读，便于 `runtime status` / 测试）。
    #[must_use]
    pub fn global_permits(&self) -> usize {
        self.semaphore.available_permits() + self.active.load(Ordering::SeqCst)
    }

    /// 当前**活动**任务数（已获许可、正在执行）。
    #[must_use]
    pub fn active_tasks(&self) -> usize {
        self.active.load(Ordering::SeqCst)
    }

    /// 当前**排队**任务数（未获许可、在等）。
    #[must_use]
    pub fn queued_tasks(&self) -> usize {
        self.queued.load(Ordering::SeqCst)
    }

    /// 单会话并发窗口。
    #[must_use]
    pub const fn per_session_max(&self) -> usize {
        self.per_session_max
    }

    /// 取得一个全局许可（**异步等待**，不阻塞线程 —— ADR-014「串行 ≠ 单线程」）。
    ///
    /// 返回的 [`RunPermit`] Drop 时自动归还并把活动数减一（取消/完成/panic 皆然）。
    /// 等待期间 `on_queued` 会被调用（若确实需要排队）⇒ 调用方据此产生**可见**的排队提示。
    pub async fn acquire(&self, on_queued: impl FnOnce(usize)) -> RunPermit {
        // 先探测：若没有空闲许可 ⇒ 本次会排队（可见性）。
        if self.semaphore.available_permits() == 0 {
            self.queued.fetch_add(1, Ordering::SeqCst);
            // ★排队守卫：await 点被取消（future 被 drop）⇒ Drop 回落排队数。
            //   否则「递增在 await 前、递减在 await 后」会因取消而**泄漏排队计数**（AC-2 级联取消）。
            let mut guard = QueuedGuard {
                counter: Arc::clone(&self.queued),
                armed: true,
            };
            let position = self.queued.load(Ordering::SeqCst);
            on_queued(position);
            // ★Owned 许可必须经 `Arc::clone + acquire_owned`（`acquire()` 返回借用期许可）。
            let permit = Arc::clone(&self.semaphore)
                .acquire_owned()
                .await
                .expect("信号量不会关闭");
            guard.armed = false;
            self.queued.fetch_sub(1, Ordering::SeqCst);
            self.active.fetch_add(1, Ordering::SeqCst);
            RunPermit {
                permit: Some(permit),
                active: Arc::clone(&self.active),
            }
        } else {
            let permit = Arc::clone(&self.semaphore)
                .try_acquire_owned()
                .expect("刚探测过有许可（单线程内无竞争窗口的快速路径）");
            self.active.fetch_add(1, Ordering::SeqCst);
            RunPermit {
                permit: Some(permit),
                active: Arc::clone(&self.active),
            }
        }
    }
}

/// 排队计数守卫：`armed` 时 Drop ⇒ 排队数回落（取消安全）。
#[derive(Debug)]
struct QueuedGuard {
    counter: Arc<AtomicUsize>,
    armed: bool,
}

impl Drop for QueuedGuard {
    fn drop(&mut self) {
        if self.armed {
            self.counter.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

/// 全局许可句柄：**Drop 即归还**，且活动数随之减一（AC-2：取消后活动任务数归零）。
///
/// ★自持 `Arc`（不借 `&RunGate`）⇒ 无生命周期参数、可跨任务移动（`Send`）。
#[derive(Debug)]
pub struct RunPermit {
    permit: Option<tokio::sync::OwnedSemaphorePermit>,
    active: Arc<AtomicUsize>,
}

impl RunPermit {
    /// 显式归还（通常不需要：Drop 即归还）。
    pub fn release(mut self) {
        self.release_inner();
    }

    fn release_inner(&mut self) {
        if let Some(p) = self.permit.take() {
            drop(p);
            self.active.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

impl Drop for RunPermit {
    fn drop(&mut self) {
        self.release_inner();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn cfg(max: usize, per: usize) -> ConcurrencyConfig {
        ConcurrencyConfig {
            max_concurrent_runs: max,
            per_session_max: per,
            queue_policy: crate::config::QueuePolicy::Fifo,
        }
    }

    /// 取得许可 ⇒ 活动数 +1；Drop ⇒ 归零（AC-2 的机械判定依据）。
    #[tokio::test]
    async fn acquire_then_drop_returns_active_to_zero() {
        let gate = RunGate::new(&cfg(1, 1));
        assert_eq!(gate.active_tasks(), 0);
        let p = gate.acquire(|_| panic!("第一个许可不应排队")).await;
        assert_eq!(gate.active_tasks(), 1);
        assert_eq!(gate.queued_tasks(), 0);
        drop(p);
        assert_eq!(
            gate.active_tasks(),
            0,
            "AC-2：取消/结束后活动任务数必须归零"
        );
    }

    /// `max_concurrent_runs=1`：第二个必须**排队**且收到可见提示（AC-11）。
    #[tokio::test]
    async fn second_run_queues_with_visible_notice() {
        let gate = Arc::new(RunGate::new(&cfg(1, 1)));
        let _p1 = gate.acquire(|_| panic!("第一个不应排队")).await;
        let g2 = Arc::clone(&gate);
        let queued_positions = Arc::new(std::sync::Mutex::new(Vec::new()));
        let qp = Arc::clone(&queued_positions);
        let handle = tokio::spawn(async move {
            g2.acquire(move |pos| {
                qp.lock().expect("锁").push(pos);
            })
            .await
        });
        // 让第二个任务先跑到等待点。
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(gate.queued_tasks(), 1, "排队数必须可见");
        assert_eq!(
            queued_positions.lock().expect("锁").as_slice(),
            &[1],
            "排队提示必须给出位置（为什么在等）"
        );
        // 释放第一个 ⇒ 第二个获得许可（fifo 语义下的推进）。
        drop(_p1);
        let p2 = handle.await.expect("任务不应 panic");
        assert_eq!(gate.active_tasks(), 1);
        assert_eq!(gate.queued_tasks(), 0);
        drop(p2);
        assert_eq!(gate.active_tasks(), 0);
    }

    /// 并发上限确实生效：`max_concurrent_runs=2` 时最多 2 个同时活动。
    #[tokio::test]
    async fn global_limit_is_enforced() {
        let gate = Arc::new(RunGate::new(&cfg(2, 1)));
        let p1 = gate.acquire(|_| panic!()).await;
        let p2 = gate.acquire(|_| panic!()).await;
        assert_eq!(gate.active_tasks(), 2);
        let g3 = Arc::clone(&gate);
        let h3 = tokio::spawn(async move { g3.acquire(|_| {}).await });
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(gate.queued_tasks(), 1);
        drop(p1);
        let _p3 = h3.await.expect("不应 panic");
        assert_eq!(gate.active_tasks(), 2);
        drop(p2);
        drop(_p3);
        assert_eq!(gate.active_tasks(), 0);
    }

    /// 取消（Drop）发生在排队等待期间 ⇒ 排队数回落、不泄漏（AC-2 级联取消语义）。
    #[tokio::test]
    async fn cancelled_while_queued_does_not_leak() {
        let gate = Arc::new(RunGate::new(&cfg(1, 1)));
        let _p1 = gate.acquire(|_| panic!()).await;
        let g2 = Arc::clone(&gate);
        let h2 = tokio::spawn(async move { g2.acquire(|_| {}).await });
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(gate.queued_tasks(), 1);
        // ★`JoinHandle::drop` 只是**脱钩**（任务继续跑），不是取消 —— 必须显式 `abort()`。
        //   这个区别本身就是本测试要钉住的语义：只有取消才触发守卫回落。
        h2.abort();
        let _ = h2.await; // 等待取消完成（future 在 await 点被 drop ⇒ 守卫回落）。
        assert_eq!(gate.queued_tasks(), 0, "取消后排队数必须回落");
        drop(_p1);
        assert_eq!(gate.active_tasks(), 0);
    }

    /// panic 传播时许可也必须归还（Drop 保证，不因 panic 泄漏）。
    #[tokio::test]
    async fn permit_returned_even_on_panic_path() {
        let gate = Arc::new(RunGate::new(&cfg(1, 1)));
        let p = gate.acquire(|_| panic!()).await;
        // 模拟"持有者异常退出"：直接 Drop（不调用 release）。
        std::mem::drop(p);
        // 立即可再取得 ⇒ 未泄漏。
        let again = gate.acquire(|_| panic!("不应排队")).await;
        drop(again);
        assert_eq!(gate.active_tasks(), 0);
    }

    /// per_session_max 语义回读（窗口本身由 T12 的执行循环使用）。
    #[tokio::test]
    async fn per_session_window_is_reported() {
        let gate = RunGate::new(&cfg(3, 2));
        assert_eq!(gate.per_session_max(), 2);
        assert_eq!(gate.global_permits(), 3);
    }
}
