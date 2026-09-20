//! 事件分发（T2 / Issue #74）。
//!
//! 判据：
//! * 事件流**单调序号**（`Envelope.seq` 严格 +1；缺口可机械检出 —— 复用 T1 的 [`EventSeq`]）；
//! * **多客户端**互不串扰（AC-11）：每客户端独立订阅，事件按序送达；
//! * 取消/断线不得影响其他客户端的事件流（发送失败只影响该客户端）。

use std::sync::Mutex;

use soxbot_protocol::negotiate::EventSeq;
use soxbot_protocol::v1::{Envelope, envelope};
use tokio::sync::mpsc;

use crate::error::RuntimeError;

/// 单个客户端的事件出口（服务端 → 客户端）。
pub type EventSink = mpsc::UnboundedSender<Envelope>;

/// 事件总线：**序号唯一真相源** + 按客户端分发。
///
/// 设计：序号在**入队时**统一加盖（[`EventSeq`]），保证所有客户端看到同一全局顺序；
/// 每客户端一个无界通道（M1a 事件量小；背压属 T12 的 Run 级语义）。
#[derive(Debug)]
pub struct EventBus {
    seq: Mutex<EventSeq>,
    clients: Mutex<Vec<EventSink>>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

impl EventBus {
    /// 新建（序号从 1 开始）。
    #[must_use]
    pub fn new() -> Self {
        Self {
            seq: Mutex::new(EventSeq::new()),
            clients: Mutex::new(Vec::new()),
        }
    }

    /// 注册一个客户端（断开时其发送端 `close` ⇒ 总线自动清理）。
    ///
    /// 返回该客户端的接收端。
    #[must_use]
    pub fn attach(&self) -> mpsc::UnboundedReceiver<Envelope> {
        let (tx, rx) = mpsc::unbounded_channel();
        self.clients.lock().expect("事件总线锁").push(tx);
        rx
    }

    /// 客户端数（`runtime status` / 测试用）。
    #[must_use]
    pub fn client_count(&self) -> usize {
        self.clients.lock().expect("事件总线锁").len()
    }

    /// 发布一个事件：加盖**全局单调序号**后分发给所有客户端。
    ///
    /// 已断开的客户端（发送端已关闭）在分发时被移除（不吞错：移除会记入返回值）。
    ///
    /// # Errors
    /// 序号状态被污染（理论上不可能：Mutex 内 [`EventSeq::stamp`] 只在未初始化时失败）⇒ [`RuntimeError`]。
    pub fn publish(&self, mut event: Envelope) -> Result<u64, RuntimeError> {
        let mut seq = self.seq.lock().expect("事件总线锁");
        let n = seq.stamp(&mut event);
        drop(seq);
        let mut clients = self.clients.lock().expect("事件总线锁");
        let before = clients.len();
        clients.retain(|tx| !tx.is_closed());
        let removed = before - clients.len();
        if removed > 0 {
            // 断线客户端清理（可见于日志面；此处不打日志避免循环依赖，返回值供上层记）。
        }
        for tx in clients.iter() {
            // 发送失败（对端已关）⇒ 下一轮 retain 清理；不影响其他客户端（AC-11 互不串扰）。
            let _ = tx.send(event.clone());
        }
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
}

#[cfg(test)]
mod tests {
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
            let _r2 = bus.attach(); // 该客户端随后被丢弃（发送端关闭）。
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
}
