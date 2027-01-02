//! 事件分发（T2 / Issue #74；T5 背压改造 / Issue #101 AC-6·F7）。
//!
//! 判据：
//! * 事件流**单调序号**（`Envelope.seq` 严格 +1；缺口可机械检出 —— 复用 T1 的 [`EventSeq`]）；
//! * **多客户端**互不串扰（AC-11）：每客户端独立订阅，事件按序送达；
//! * 取消/断线不得影响其他客户端的事件流（发送失败只影响该客户端）；
//! * **#101-T5（AC-6/F7）：有界背压**——每客户端 ring+channel 双缓冲**有界**；发布端
//!   `try_send` **永不阻塞**；策略 `drop-oldest`（保最新）| `disconnect`（摘除慢消费者）；
//!   丢弃/断开**计数可观测**（AC-6「入 op-log 面」）。

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use soxbot_protocol::negotiate::EventSeq;
use soxbot_protocol::v1::{Envelope, envelope};
use tokio::sync::mpsc;

use crate::error::RuntimeError;

/// 默认每客户端未投递上限（ring 容量；总内存界 ≤ 2×cap：ring + channel）。
pub const DEFAULT_EVENT_CAPACITY: usize = 256;

/// 容量上限（评审 M-1）：`VecDeque::with_capacity` 与每客户端 `mpsc::channel` 都按此值
/// 预分配，超大配置值会触发容量溢出 panic 或 OOM abort。`validate` 与
/// `resolved_event_capacity` 与 `with_backpressure` 三处收口同一常量。
pub const MAX_EVENT_CAPACITY: usize = 1_000_000;

/// 背压策略（AC-6：慢消费者不拖垮服务端；F7 策略可配置）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackpressurePolicy {
    /// 丢最旧（保留最新；丢弃计数可观测）。
    #[default]
    DropOldest,
    /// 断开慢消费者（摘除其出口 ⇒ 客户端读到 EOF）。
    Disconnect,
}

impl BackpressurePolicy {
    /// **#232 T7（AC-6）**：配置串 → 策略（`drop-oldest` | `disconnect`）。
    ///
    /// 大小写不敏感（配置面宽容读）；**其余一律 `None`**（调用方 fail-closed，
    /// 不静默回落缺省——写错的键必须让用户看见）。
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "drop-oldest" | "drop_oldest" | "dropoldest" => Some(Self::DropOldest),
            "disconnect" => Some(Self::Disconnect),
            _ => None,
        }
    }

    /// 配置面/诊断面的规范名（与 [`Self::parse`] 互逆）。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DropOldest => "drop-oldest",
            Self::Disconnect => "disconnect",
        }
    }
}

/// 单客户端出口：ring（未投递）+ 有界通道（在途）双缓冲。
#[derive(Debug)]
struct ClientSink {
    tx: mpsc::Sender<Envelope>,
    pending: Mutex<VecDeque<Envelope>>,
    dropped: AtomicUsize,
    dead: AtomicBool,
}

impl ClientSink {
    /// 投递一个事件（**永不阻塞**；**FIFO 保序**）。返回客户端是否仍然存活。
    ///
    /// 统一路径：先入 ring ⇒ 从**最旧**端向通道排水（通道有空位就送）⇒ 仍溢出 ⇒ 策略。
    /// （先直发再排水会乱序：直发的新事件可能越过 ring 里的旧事件。）
    fn deliver(
        &self,
        event: &Envelope,
        policy: BackpressurePolicy,
        cap: usize,
        dropped_total: &AtomicUsize,
        disconnect_total: &AtomicUsize,
    ) -> bool {
        let mut q = self.pending.lock().expect("事件 ring 锁");
        q.push_back(event.clone());
        // 排水：通道有空位 ⇒ 最旧先出（消费者跟上时 ring 恒空 ⇒ 等价快路径）。
        while let Some(front) = q.front() {
            match self.tx.try_send(front.clone()) {
                Ok(()) => {
                    q.pop_front();
                }
                Err(mpsc::error::TrySendError::Closed(_)) => return false,
                Err(_) => break, // Full：消费者慢，事件留在 ring。
            }
        }
        // 仍溢出 ⇒ 策略处置（AC-6：丢弃/断开计数可观测）。
        while q.len() > cap {
            if policy == BackpressurePolicy::DropOldest {
                q.pop_front();
                self.dropped.fetch_add(1, Ordering::SeqCst);
                dropped_total.fetch_add(1, Ordering::SeqCst);
            } else {
                // Disconnect：摘除慢消费者；其 rx 读到 EOF。
                disconnect_total.fetch_add(1, Ordering::SeqCst);
                self.dead.store(true, Ordering::SeqCst);
                return false;
            }
        }
        true
    }
}

/// 事件总线：**序号唯一真相源** + 按客户端分发（有界背压）。
#[derive(Debug)]
pub struct EventBus {
    seq: Mutex<EventSeq>,
    /// T12-T3（#193）：事件历史环形缓冲（`EventsResume` 回放真源；容量 = `capacity`）。
    history: Mutex<VecDeque<Envelope>>,
    clients: Mutex<Vec<Arc<ClientSink>>>,
    policy: BackpressurePolicy,
    capacity: usize,
    dropped_total: AtomicUsize,
    disconnect_total: AtomicUsize,
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

impl EventBus {
    /// 新建（默认容量与 drop-oldest 策略；序号从 1 开始）。
    #[must_use]
    pub fn new() -> Self {
        Self::with_backpressure(DEFAULT_EVENT_CAPACITY, BackpressurePolicy::DropOldest)
    }

    /// 指定背压参数构造（F7：策略可配置；容量下限 1、上限 [`MAX_EVENT_CAPACITY`]）。
    #[must_use]
    pub fn with_backpressure(capacity: usize, policy: BackpressurePolicy) -> Self {
        let capacity = capacity.max(1).min(crate::dispatch::MAX_EVENT_CAPACITY);
        Self {
            seq: Mutex::new(EventSeq::new()),
            history: Mutex::new(VecDeque::with_capacity(capacity)),
            clients: Mutex::new(Vec::new()),
            policy,
            capacity,
            dropped_total: AtomicUsize::new(0),
            disconnect_total: AtomicUsize::new(0),
        }
    }

    /// 注册一个客户端（返回有界接收端；慢消费者由背压策略处置，不拖垮发布端）。
    #[must_use]
    pub fn attach(&self) -> mpsc::Receiver<Envelope> {
        let (tx, rx) = mpsc::channel(self.capacity);
        self.clients
            .lock()
            .expect("事件总线锁")
            .push(Arc::new(ClientSink {
                tx,
                pending: Mutex::new(VecDeque::new()),
                dropped: AtomicUsize::new(0),
                dead: AtomicBool::new(false),
            }));
        rx
    }

    /// 客户端数（`runtime status` / 测试用）。
    #[must_use]
    pub fn client_count(&self) -> usize {
        self.clients.lock().expect("事件总线锁").len()
    }

    /// 背压策略（配置回读）。
    #[must_use]
    pub fn policy(&self) -> BackpressurePolicy {
        self.policy
    }

    /// 每客户端容量（配置回读）。
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// 全局丢弃事件总数（drop-oldest；AC-6/F7 可观测）。
    #[must_use]
    pub fn dropped_events(&self) -> usize {
        self.dropped_total.load(Ordering::SeqCst)
    }

    /// 断开慢消费者次数（disconnect 策略；可观测）。
    #[must_use]
    pub fn disconnect_count(&self) -> usize {
        self.disconnect_total.load(Ordering::SeqCst)
    }

    /// 发布一个事件：加盖**全局单调序号**后分发给所有客户端（永不阻塞）。
    ///
    /// # Errors
    /// 序号状态被污染（理论上不可能：Mutex 内 [`EventSeq::stamp`] 只在未初始化时失败）⇒ [`RuntimeError`]。
    pub fn publish(&self, mut event: Envelope) -> Result<u64, RuntimeError> {
        let mut seq = self.seq.lock().expect("事件总线锁");
        let n = seq.stamp(&mut event);
        drop(seq);
        // T12-T3：历史缓冲（回放真源；满 ⇒ 丢最旧，与 drop-oldest 同向）。
        {
            let mut hist = self.history.lock().expect("事件历史锁");
            if hist.len() >= self.capacity {
                hist.pop_front();
            }
            hist.push_back(event.clone());
        }
        let mut clients = self.clients.lock().expect("事件总线锁");
        // 逐客户端投递；死亡（断开/策略摘除）的在本轮清除（AC-11 互不串扰）。
        clients.retain(|sink| {
            if sink.dead.load(Ordering::SeqCst) {
                return false;
            }
            sink.deliver(
                &event,
                self.policy,
                self.capacity,
                &self.dropped_total,
                &self.disconnect_total,
            )
        });
        Ok(n)
    }

    /// 按 `event` 体构造并发布（便捷方法）。
    ///
    /// # Errors
    /// 同 [`EventBus::publish`]。
    pub fn publish_body(&self, body: envelope::Body) -> Result<u64, RuntimeError> {
        self.publish(Envelope {
            seq: 0,
            body: Some(body),
        })
    }

    /// 当前序号（最后已发布；`EventSeq::next_expected()` − 1，未发布过 ⇒ 0）。
    #[must_use]
    pub fn last_seq(&self) -> u64 {
        let seq = self.seq.lock().expect("事件总线锁");
        seq.next_expected().saturating_sub(1)
    }

    /// 历史窗口首条序号（空历史 ⇒ `None`；`EventsResumed.gap_from` 用）。
    #[must_use]
    pub fn first_seq(&self) -> Option<u64> {
        let hist = self.history.lock().expect("事件历史锁");
        hist.front().map(|e| e.seq)
    }

    /// **T12-T3（#193）**：`EventsResume` 回放——`since_seq` **之后**（不含）的历史事件，
    /// 按序返回；`since_seq >= last_seq` ⇒ 空表（无缺）。
    ///
    /// **fail-closed**：`since_seq` 早已滑出历史窗口（首条历史 seq > `since_seq + 1`）
    /// ⇒ `None`——缺口不可静默跨越（回放半段历史冒充完整语义更危险），
    /// 调用方按 UNSUPPORTED/ERROR 显式拒绝（语义钉板：与协议注释「缺口可机械检出」同源）。
    #[must_use]
    pub fn replay_since(&self, since_seq: u64) -> Option<Vec<Envelope>> {
        let hist = self.history.lock().expect("事件历史锁");
        // 空历史：发布过 ⇒ since_seq 之后无事件 = 空表（合法）；从未发布 ⇒
        // since_seq 0 亦合法（空表）。
        if hist.is_empty() {
            return Some(Vec::new());
        }
        let first = hist.front().expect("非空").seq;
        if first > since_seq.saturating_add(1) {
            return None; // 缺口：请求起点早于窗口起点 ⇒ fail-closed。
        }
        Some(hist.iter().filter(|e| e.seq > since_seq).cloned().collect())
    }
}

#[cfg(test)]
mod tests {
    /// #108-T8 波15：dead-sink retain 剔除（drop 接收端后 publish 清理）。
    #[test]
    fn t8_dead_sink_retained_out() {
        let bus = EventBus::new();
        let rx = bus.attach();
        drop(rx);
        let _ = bus.publish_body(event_warning("t8-retains").body.expect("有 body"));
        assert_eq!(bus.client_count(), 0, "dead sink 应被剔除");
    }

    /// #108-T8 波13：EventBus::default 与 policy 回读（默认 drop-oldest）。
    #[test]
    fn t8_default_and_policy_getters() {
        let bus = EventBus::default();
        assert!(
            matches!(bus.policy(), BackpressurePolicy::DropOldest),
            "默认 drop-oldest"
        );
        assert_eq!(bus.client_count(), 0, "初始无客户端");
    }

    use super::*;
    use soxbot_protocol::v1::{RunStateChanged, RunStatus, Warning};

    fn event_warning(text: &str) -> Envelope {
        Envelope {
            seq: 0,
            body: Some(envelope::Body::Warning(Warning {
                message: text.to_string(),
            })),
        }
    }

    fn event_state_changed(run_id: &str) -> Envelope {
        Envelope {
            seq: 0,
            body: Some(envelope::Body::RunStateChanged(RunStateChanged {
                run_id: run_id.to_string(),
                status: RunStatus::Running as i32,
                detail: String::new(),
            })),
        }
    }

    /// 序号严格 +1（缺口可机械检出 —— T1 的 EventSeq 语义）。
    #[tokio::test]
    async fn seq_is_strictly_increasing() {
        let bus = EventBus::new();
        let mut rx = bus.attach();
        assert_eq!(bus.publish(event_warning("a")).expect("发布"), 1);
        assert_eq!(bus.publish(event_warning("b")).expect("发布"), 2);
        assert_eq!(bus.publish(event_warning("c")).expect("发布"), 3);
        let e1 = rx.recv().await.expect("事件");
        let e2 = rx.recv().await.expect("事件");
        let e3 = rx.recv().await.expect("事件");
        assert_eq!(e1.seq, 1);
        assert_eq!(e2.seq, 2);
        assert_eq!(e3.seq, 3);
    }

    /// AC-11：两个客户端都能收到**同一全局顺序**的事件（互不串扰）。
    #[tokio::test]
    async fn two_clients_share_global_order() {
        let bus = EventBus::new();
        let mut r1 = bus.attach();
        let mut r2 = bus.attach();
        assert_eq!(bus.client_count(), 2);
        for i in 0..3 {
            bus.publish(event_state_changed(&format!("run-{i}")))
                .expect("发布");
        }
        for (rx, name) in [(&mut r1, "c1"), (&mut r2, "c2")] {
            for i in 0..3 {
                let e = rx.recv().await.expect(name);
                assert_eq!(e.seq, i + 1, "{name} 序号必须连续");
                match e.body.expect("有 body") {
                    envelope::Body::RunStateChanged(s) => {
                        assert_eq!(s.run_id, format!("run-{i}"), "{name} 顺序必须一致");
                    }
                    other => panic!("{name} 收到非预期消息：{other:?}"),
                }
            }
        }
    }

    /// 断开的客户端不影响其他客户端（发送失败只影响自己）。
    #[tokio::test]
    async fn disconnected_client_does_not_disturb_others() {
        let bus = EventBus::new();
        let mut r1 = bus.attach();
        {
            let _r2 = bus.attach(); // 该客户端随后被丢弃（接收端关闭）。
        }
        bus.publish(event_warning("x")).expect("发布");
        let e = r1.recv().await.expect("c1 仍应收到");
        assert_eq!(e.seq, 1);
        // 再发一条：总线仍正常（内部 retain 清理已关闭的客户端）。
        assert_eq!(bus.publish(event_warning("y")).expect("发布"), 2);
        let e2 = r1.recv().await.expect("c1 第二条");
        assert_eq!(e2.seq, 2);
    }

    /// publish_body 便捷方法。
    #[tokio::test]
    async fn publish_body_assigns_seq() {
        let bus = EventBus::new();
        let mut rx = bus.attach();
        let n = bus
            .publish_body(envelope::Body::Warning(Warning {
                message: "queued".into(),
            }))
            .expect("发布");
        assert_eq!(n, 1);
        let e = rx.recv().await.expect("事件");
        assert_eq!(e.seq, 1);
    }

    // ── T5（#101 AC-6/F7）：有界背压 ──

    /// TC-C6-1（#101 AC-6）：慢消费者（不读）⇒ drop-oldest 保最新 + 丢弃计数 +
    /// 排水后最新事件可达（F7 发布端不被拖垮的**计时半边**已迁
    /// `tests/budget_wallclock.rs`，#170-M3——unit 不承担墙钟断言）。
    #[tokio::test]
    async fn tc_c6_1_drop_oldest_slow_consumer() {
        let bus = EventBus::with_backpressure(4, BackpressurePolicy::DropOldest);
        assert_eq!(bus.capacity(), 4);
        let mut rx = bus.attach();
        for i in 0..50 {
            bus.publish(event_state_changed(&format!("run-{i}")))
                .expect("发布");
        }
        // AC-6：丢弃可观测（50 发：通道 4 + ring 4 ⇒ 丢 42）。
        assert_eq!(bus.dropped_events(), 42, "丢弃计数");
        assert_eq!(bus.disconnect_count(), 0, "drop-oldest 不断开");
        assert_eq!(bus.client_count(), 1);
        // 排水验证：读空通道 4 条 ⇒ 再发 1 条触发 ring 排水 ⇒ 收到的是**最新**事件。
        for i in 0..4 {
            let e = rx.try_recv().expect("在途事件");
            assert_eq!(e.seq, i + 1);
        }
        bus.publish(event_state_changed("run-latest"))
            .expect("发布");
        let seqs: Vec<u64> = (0..4)
            .filter_map(|_| rx.try_recv().ok())
            .map(|e| e.seq)
            .collect();
        // 通道容量 4 ⇒ 恰送出 ring 最旧 4 条（FIFO 保序）；seq 51 留在 ring（有界内存语义）。
        assert_eq!(seqs, vec![47, 48, 49, 50], "ring 最旧先出（FIFO）");
        bus.publish(event_state_changed("run-52")).expect("发布");
        let seqs2: Vec<u64> = (0..2)
            .filter_map(|_| rx.try_recv().ok())
            .map(|e| e.seq)
            .collect();
        assert_eq!(seqs2, vec![51, 52], "滞留的最新事件随后送达");
    }

    /// TC-C6-1（#101 AC-6/F7）：disconnect 策略 ⇒ 慢消费者被摘除（EOF）+ 计数可观测 +
    /// 健康客户端**全量送达**（AC-11；并发读使其在突发期不成为慢消费者）。
    #[tokio::test]
    async fn tc_c6_1_disconnect_policy_removes_slow_consumer() {
        let bus = Arc::new(EventBus::with_backpressure(
            4,
            BackpressurePolicy::Disconnect,
        ));
        let mut healthy = bus.attach();
        let slow = bus.attach();
        std::mem::forget(slow); // 慢消费者：从不消费（接收端仍存活）。
        // 健康客户端并发持续读（真实客户端形态：不会因突发被误断）。
        let reader = tokio::spawn(async move {
            let mut n = 0usize;
            while healthy.recv().await.is_some() {
                n += 1;
            }
            n
        });
        for i in 0..9 {
            bus.publish(event_state_changed(&format!("run-{i}")))
                .expect("发布");
            // current-thread runtime：让位 reader 调度（真实客户端形态——健康端持续读）。
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
        assert_eq!(bus.disconnect_count(), 1, "慢消费者被断开");
        assert_eq!(bus.client_count(), 1, "摘除后仅剩健康客户端");
        drop(bus); // 触发健康端 EOF ⇒ reader 收尾。
        let delivered = reader.await.expect("reader");
        assert_eq!(delivered, 9, "健康客户端必须全量送达（AC-11）");
    }
}
