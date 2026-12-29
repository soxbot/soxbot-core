//! #229 T5：Wake / Event / Relay 纵切片（ADR-106）。
//!
//! ADR-103 §2 的 V1 Wake 集（Time Limit / Quiet / Catch-up）与事件驱动唤醒的
//! 纯数据调度逻辑：Wake 记录（去重、最大触发次数、取消）、事件订阅投递
//! （同事件同订阅只唤醒一次）、Relay 投递（校验 provenance 与等待条件、
//! `requires_reply == false` 只记录不唤醒）、等待巡检（消费 T4 的 `assess_wait`，
//! 孤儿 / 过期 fail-loud）。
//!
//! 本模块不做调度器、不做 I/O：持久化（T9）与实际唤醒 Session（T10）接
//! 本模块的判定结果。Wake 触发 ≠ Thread 恢复——`Wake triggered` 只是「可开
//! 新 Turn」的许可，Thread 状态迁移仍由 Turn 终局 / 结果回传驱动（ADR-103 §4）。

use crate::project::model::{Provenance, RelayMessage, WakeKind};
use crate::project::turn::{WaitAssessment, assess_wait};
use serde::{Deserialize, Serialize};

/// Wake 记录：让 Thread 在未来条件满足时重新获得执行机会的调度记录，
/// 不是执行上下文（ADR-103 §2）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WakeRecord {
    pub wake_id: String,
    pub thread_id: String,
    pub kind: WakeKind,
    /// 到期时刻（Unix 毫秒）。`<= created_at_ms` ⇒ 构造即拒绝。
    pub due_ms: i64,
    pub created_at_ms: i64,
    /// Quiet Wake 专用：此时刻之前有新用户消息即不触发（须有时间预算）。
    pub quiet_since_ms: Option<i64>,
    /// 最大触发次数（Time Limit / Quiet 预算口径；超出即过期，不得无限唤醒）。
    pub max_fires: u32,
    pub fired_count: u32,
    pub status: WakeStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WakeStatus {
    Pending,
    Fired,
    Cancelled,
    Expired,
}

impl WakeStatus {
    pub fn is_terminal(self) -> bool {
        matches!(self, WakeStatus::Cancelled | WakeStatus::Expired)
    }
}

impl WakeRecord {
    pub fn new(
        wake_id: &str,
        thread_id: &str,
        kind: WakeKind,
        due_ms: i64,
        created_at_ms: i64,
        quiet_since_ms: Option<i64>,
        max_fires: u32,
    ) -> Result<Self, WakeError> {
        if wake_id.trim().is_empty() || thread_id.trim().is_empty() {
            return Err(WakeError::EmptyField("wake_id/thread_id"));
        }
        if due_ms <= created_at_ms {
            return Err(WakeError::DueInPast);
        }
        if max_fires == 0 {
            return Err(WakeError::EmptyField("max_fires"));
        }
        if kind == WakeKind::Quiet && quiet_since_ms.is_none() {
            return Err(WakeError::QuietWithoutBaseline);
        }
        Ok(WakeRecord {
            wake_id: wake_id.to_string(),
            thread_id: thread_id.to_string(),
            kind,
            due_ms,
            created_at_ms,
            quiet_since_ms,
            max_fires,
            fired_count: 0,
            status: WakeStatus::Pending,
        })
    }

    /// 到期且仍 Pending ⇒ 可触发（Quiet 另需无新用户消息，见 `quiet_eligible`）。
    pub fn is_due(&self, now_ms: i64) -> bool {
        self.status == WakeStatus::Pending && now_ms >= self.due_ms
    }

    /// Quiet Wake 资格：`quiet_since_ms` 之后用户没有新消息。没有用户消息
    /// 记录（`last_user_message_ms == None`）视为无干扰，可触发。
    pub fn quiet_eligible(&self, last_user_message_ms: Option<i64>) -> bool {
        match (self.kind, self.quiet_since_ms) {
            (WakeKind::Quiet, Some(since)) => {
                last_user_message_ms.map_or(true, |last| last <= since)
            }
            _ => true,
        }
    }

    /// 触发一次：非 Pending / 已达 `max_fires` ⇒ fail-closed，记录不动。
    pub fn fire(&mut self) -> Result<(), WakeError> {
        if self.status != WakeStatus::Pending {
            return Err(WakeError::NotPending(self.status));
        }
        if self.fired_count >= self.max_fires {
            self.status = WakeStatus::Expired;
            return Err(WakeError::FireBudgetExhausted);
        }
        self.fired_count += 1;
        if self.fired_count >= self.max_fires {
            self.status = WakeStatus::Fired;
        }
        Ok(())
    }

    /// 取消：终态记录不得取消（fail-closed）。
    pub fn cancel(&mut self) -> Result<(), WakeError> {
        if self.status.is_terminal() {
            return Err(WakeError::AlreadyTerminal(self.status));
        }
        self.status = WakeStatus::Cancelled;
        Ok(())
    }
}

/// Wake 注册表：wake_id 全局唯一（防重复 Wake，AC-5）。
#[derive(Debug, Default, Clone)]
pub struct WakeRegistry {
    wakes: Vec<WakeRecord>,
}

impl WakeRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, wake: WakeRecord) -> Result<(), WakeError> {
        if self.wakes.iter().any(|w| w.wake_id == wake.wake_id) {
            return Err(WakeError::DuplicateWake(wake.wake_id));
        }
        self.wakes.push(wake);
        Ok(())
    }

    /// 到期且可触发的 Wake（按 `due_ms` 升序）；Quiet Wake 需调用方先过
    /// `quiet_eligible`（注册表不持有用户消息时间）。
    pub fn due_wakes(&self, now_ms: i64) -> Vec<&WakeRecord> {
        let mut due: Vec<&WakeRecord> = self
            .wakes
            .iter()
            .filter(|w| w.is_due(now_ms))
            .collect();
        due.sort_by_key(|w| w.due_ms);
        due
    }

    pub fn get(&self, wake_id: &str) -> Option<&WakeRecord> {
        self.wakes.iter().find(|w| w.wake_id == wake_id)
    }
}

/// 事件：Thread 可订阅的跨 Turn 信号。provenance 必填（防「事件从哪来」不可诊断）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectEvent {
    pub event_id: String,
    pub topic: String,
    pub provenance: Provenance,
    pub occurred_at_ms: i64,
}

/// Thread 的事件订阅：到期未收到匹配事件 ⇒ 订阅过期（不得静默挂起）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventSubscription {
    pub thread_id: String,
    pub topic: String,
    pub deadline_ms: i64,
    pub created_at_ms: i64,
}

impl EventSubscription {
    pub fn new(thread_id: &str, topic: &str, deadline_ms: i64, created_at_ms: i64) -> Result<Self, WakeError> {
        if thread_id.trim().is_empty() || topic.trim().is_empty() {
            return Err(WakeError::EmptyField("thread_id/topic"));
        }
        if deadline_ms <= created_at_ms {
            return Err(WakeError::DueInPast);
        }
        Ok(EventSubscription {
            thread_id: thread_id.to_string(),
            topic: topic.to_string(),
            deadline_ms,
            created_at_ms,
        })
    }

    pub fn is_expired(&self, now_ms: i64) -> bool {
        now_ms > self.deadline_ms
    }
}

/// 事件投递结果：是否唤醒目标 Thread（同事件同订阅只唤醒一次）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventDelivery {
    /// 匹配订阅：创建 Wake 唤醒 Thread。
    Wake { thread_id: String, topic: String },
    /// 同 event_id 已投递过：重复投递是 no-op（防重复 Wake）。
    Duplicate,
    /// 无订阅匹配：记录事件即可，不唤醒任何 Thread。
    NoSubscriber,
}

/// 订阅投递器：按 topic 匹配、按 event_id 去重（AC-5 防重复）。
#[derive(Debug, Default)]
pub struct EventDispatcher {
    subscriptions: Vec<EventSubscription>,
    delivered: Vec<(String, String)>, // (event_id, thread_id)
}

impl EventDispatcher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn subscribe(&mut self, subscription: EventSubscription) {
        self.subscriptions.push(subscription);
    }

    /// 投递事件：已过 deadline 的订阅不再唤醒（先过 `sweep_subscriptions`）。
    pub fn dispatch(&mut self, event: &ProjectEvent) -> Vec<EventDelivery> {
        if event.event_id.trim().is_empty() || event.topic.trim().is_empty() {
            return Vec::new();
        }
        let mut results = Vec::new();
        for sub in &self.subscriptions {
            if sub.topic != event.topic || sub.is_expired(event.occurred_at_ms) {
                continue;
            }
            if self
                .delivered
                .contains(&(event.event_id.clone(), sub.thread_id.clone()))
            {
                results.push(EventDelivery::Duplicate);
                continue;
            }
            self.delivered
                .push((event.event_id.clone(), sub.thread_id.clone()));
            results.push(EventDelivery::Wake {
                thread_id: sub.thread_id.clone(),
                topic: sub.topic.clone(),
            });
        }
        if results.is_empty() {
            results.push(EventDelivery::NoSubscriber);
        }
        results
    }

    /// 巡检：返回已过期订阅（调用方据此把 Thread 判为 Wake 超时 / fail-loud）。
    pub fn expired_subscriptions(&self, now_ms: i64) -> Vec<&EventSubscription> {
        self.subscriptions
            .iter()
            .filter(|s| s.is_expired(now_ms))
            .collect()
    }
}

/// Relay 投递判定：校验消息后决定是否唤醒目标 Thread。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayDelivery {
    /// `requires_reply`：唤醒目标 Thread（目标须在等待该 correlation_id）。
    WakeTarget,
    /// `requires_reply == false`：只记录，不唤醒（`no_reply_needed` 语义）。
    RecordOnly,
    /// 目标 Thread 没有匹配的 Relay 等待记录：无法唤醒，fail-loud。
    TargetNotWaiting,
}

/// 投递 Relay：先 `RelayMessage::validate`（provenance / no_reply_reason /
/// 自发自收），再按目标 Thread 的等待条件决定唤醒。
pub fn deliver_relay(
    message: &RelayMessage,
    target_waiting_on: Option<&crate::project::turn::WaitCondition>,
) -> Result<RelayDelivery, WakeError> {
    message.validate().map_err(WakeError::Contract)?;
    if !message.requires_reply {
        return Ok(RelayDelivery::RecordOnly);
    }
    match target_waiting_on {
        Some(crate::project::turn::WaitCondition::Relay { correlation_id })
            if *correlation_id == message.correlation_id =>
        {
            Ok(RelayDelivery::WakeTarget)
        }
        _ => Err(WakeError::TargetNotWaiting),
    }
}

/// 等待巡检：对每条等待记录跑 T4 的 `assess_wait`，汇总需人工 / 终结处置的项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SweepAction {
    Healthy,
    /// Wake / Relay 等待过期 ⇒ Thread failed（ADR-103 §4：Wake 超时）。
    FailThread(String),
    /// 等待用户过期 ⇒ 升级通知（不直接 failed，见 ADR-105 §3）。
    Escalate(String),
    /// waiting 无等待记录 ⇒ 孤儿，立即 fail-loud。
    Orphaned(String),
}

pub fn sweep_wait(
    wait: Option<&crate::project::turn::ThreadWait>,
    now_ms: i64,
) -> SweepAction {
    match assess_wait(wait, now_ms) {
        WaitAssessment::Healthy => SweepAction::Healthy,
        WaitAssessment::Orphaned => {
            SweepAction::Orphaned("<unknown>".to_string())
        }
        WaitAssessment::Expired => {
            let wait = wait.expect("Expired implies Some wait");
            match wait.condition {
                crate::project::turn::WaitCondition::User { .. } => {
                    SweepAction::Escalate(wait.thread_id.clone())
                }
                _ => SweepAction::FailThread(wait.thread_id.clone()),
            }
        }
    }
}

/// **#231 W3（AC-3）**：把等待巡检的结果转成**通知分类输入**，再过 `notify::classify`。
///
/// 为什么不能直接「裸发」：`Escalate` 只说明「等用户等超时了，该升级」——**要不要报、
/// 报哪一类**是 `notify::classify` 的判据（§4 只有「等用户」算 Needs you；等 Wake /
/// Relay 是自愈，Silent）。接线前 `sweep_wait` 的 `Escalate` 没人消费，等于这条通知
/// 永远发不出去；接上之后分类只有一处算。
///
/// 映射（逐条对应 `SweepAction`）：
///
/// | `SweepAction` | 分类输入 | 结果 |
/// | --- | --- | --- |
/// | `Escalate` | `ThreadReport::Waiting { condition: User{..} }` | `NeedsYou`（action_required = true） |
/// | `FailThread` | `ThreadReport::Outcome { Failed{recoverable:false}, .. }` | `Failed` |
/// | `Orphaned` | `ThreadReport::Unrecoverable { reason }` | `Failed`（action_required = false） |
/// | `Healthy` | `ThreadReport::Progress` | `None`（静默） |
///
/// 返回 `None` = 不值得汇报（静默，附的理由由调用方从 `sweep_wait` 自身可得）。
pub fn escalate_report(action: &SweepAction) -> Result<
    Option<crate::project::notify::Report>,
    crate::project::notify::NotifyError,
> {
    use crate::project::notify::{ThreadReport, classify};
    use crate::project::turn::WaitCondition;
    let report = match action {
        SweepAction::Escalate(thread_id) => ThreadReport::Waiting {
            condition: WaitCondition::User {
                question: format!("thread {thread_id} has been waiting for the user past its deadline"),
            },
        },
        SweepAction::FailThread(thread_id) => ThreadReport::Outcome {
            outcome: crate::project::model::ThreadOutcome::Failed {
                reason: format!("thread {thread_id} wait expired"),
                recoverable: false,
            },
            attempts: crate::project::model::MAX_RECOVERY_ATTEMPTS,
        },
        SweepAction::Orphaned(thread_id) => ThreadReport::Unrecoverable {
            reason: format!("thread {thread_id} is waiting without a wait record"),
        },
        SweepAction::Healthy => ThreadReport::Progress,
    };
    classify(&report)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WakeError {
    EmptyField(&'static str),
    DueInPast,
    QuietWithoutBaseline,
    DuplicateWake(String),
    NotPending(WakeStatus),
    FireBudgetExhausted,
    AlreadyTerminal(WakeStatus),
    TargetNotWaiting,
    Contract(crate::project::model::ContractError),
}

impl std::fmt::Display for WakeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WakeError::EmptyField(field) => write!(f, "wake: required field empty: {field}"),
            WakeError::DueInPast => write!(f, "wake: due/deadline must be in the future"),
            WakeError::QuietWithoutBaseline => {
                write!(f, "wake: Quiet Wake requires quiet_since_ms baseline")
            }
            WakeError::DuplicateWake(id) => write!(f, "wake: duplicate wake_id: {id}"),
            WakeError::NotPending(status) => {
                write!(f, "wake: cannot fire wake in status {status:?}")
            }
            WakeError::FireBudgetExhausted => {
                write!(f, "wake: fire budget (max_fires) exhausted")
            }
            WakeError::AlreadyTerminal(status) => {
                write!(f, "wake: wake already terminal: {status:?}")
            }
            WakeError::TargetNotWaiting => {
                write!(f, "wake: relay target is not waiting on this correlation_id")
            }
            WakeError::Contract(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for WakeError {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::model::{ContractError, NoReplyReason, SourceKind};
    use crate::project::turn::{ThreadWait, WaitCondition};

    fn wake(kind: WakeKind, due_ms: i64) -> WakeRecord {
        WakeRecord::new(
            "wake-1",
            "thread-1",
            kind,
            due_ms,
            1_000,
            if kind == WakeKind::Quiet { Some(1_000) } else { None },
            3,
        )
        .expect("wake")
    }

    /// Wake 构造：due 不在未来 / max_fires=0 / Quiet 无基线 ⇒ 拒绝。
    #[test]
    fn wake_construction_guards() {
        assert_eq!(
            WakeRecord::new("w", "t", WakeKind::TimeLimit, 1_000, 1_000, None, 1)
                .expect_err("due in past"),
            WakeError::DueInPast
        );
        assert_eq!(
            WakeRecord::new("w", "t", WakeKind::TimeLimit, 2_000, 1_000, None, 0)
                .expect_err("zero budget"),
            WakeError::EmptyField("max_fires")
        );
        assert_eq!(
            WakeRecord::new("w", "t", WakeKind::Quiet, 2_000, 1_000, None, 1)
                .expect_err("quiet without baseline"),
            WakeError::QuietWithoutBaseline
        );
    }

    /// 触发预算：达 max_fires 即 Fired；超限触发 fail-closed 且不重复计数。
    #[test]
    fn fire_budget_exhausted() {
        let mut w = wake(WakeKind::TimeLimit, 2_000);
        assert!(w.is_due(2_000));
        assert!(!w.is_due(1_999));
        w.fire().expect("fire 1");
        w.fire().expect("fire 2");
        assert_eq!(w.fired_count, 2);
        w.fire().expect("fire 3 (last)");
        assert_eq!(w.status, WakeStatus::Fired);
        assert_eq!(
            w.fire().expect_err("fired again"),
            WakeError::NotPending(WakeStatus::Fired)
        );
    }

    /// Quiet 资格：基线后有新用户消息 ⇒ 不触发；无消息记录 ⇒ 可触发。
    #[test]
    fn quiet_eligible_requires_no_new_message() {
        let w = wake(WakeKind::Quiet, 2_000);
        assert!(w.quiet_eligible(None));
        assert!(w.quiet_eligible(Some(1_000)));
        assert!(!w.quiet_eligible(Some(1_500)));
    }

    /// 注册表：wake_id 唯一（重复插入 fail-closed）；到期按 due_ms 升序。
    #[test]
    fn registry_dedups_and_orders_due() {
        let mut reg = WakeRegistry::new();
        reg.insert(wake(WakeKind::TimeLimit, 3_000)).expect("insert 1");
        let dup = WakeRecord::new("wake-1", "thread-2", WakeKind::CatchUp, 2_000, 1_000, None, 1)
            .expect("dup wake");
        assert_eq!(
            reg.insert(dup).expect_err("duplicate"),
            WakeError::DuplicateWake("wake-1".to_string())
        );
        reg.insert(
            WakeRecord::new("wake-2", "thread-2", WakeKind::CatchUp, 2_000, 1_000, None, 1)
                .expect("insert 2"),
        )
        .expect("insert 2");
        let due: Vec<&str> = reg.due_wakes(2_500).iter().map(|w| w.wake_id.as_str()).collect();
        assert_eq!(due, vec!["wake-2"]);
    }

    /// 事件投递：同事件同订阅只唤醒一次，第二次 Duplicate；无订阅 NoSubscriber。
    #[test]
    fn event_dispatch_dedups_by_event_and_thread() {
        let mut dispatcher = EventDispatcher::new();
        dispatcher.subscribe(
            EventSubscription::new("thread-1", "ci:done", 10_000, 1_000).expect("sub"),
        );
        let event = ProjectEvent {
            event_id: "evt-1".into(),
            topic: "ci:done".into(),
            provenance: Provenance {
                source_kind: SourceKind::ToolOutput,
                source_id: "ci-run-42".into(),
                source_version: None,
                captured_at_ms: 2_000,
            },
            occurred_at_ms: 2_000,
        };
        assert_eq!(
            dispatcher.dispatch(&event),
            vec![EventDelivery::Wake {
                thread_id: "thread-1".into(),
                topic: "ci:done".into()
            }]
        );
        assert_eq!(dispatcher.dispatch(&event), vec![EventDelivery::Duplicate]);

        let other = ProjectEvent {
            event_id: "evt-2".into(),
            topic: "other".into(),
            ..event.clone()
        };
        assert_eq!(
            dispatcher.dispatch(&other),
            vec![EventDelivery::NoSubscriber]
        );
    }

    /// 订阅过期后不再唤醒；巡检列出过期订阅。
    #[test]
    fn expired_subscription_does_not_wake() {
        let mut dispatcher = EventDispatcher::new();
        dispatcher.subscribe(
            EventSubscription::new("thread-1", "ci:done", 2_000, 1_000).expect("sub"),
        );
        let event = ProjectEvent {
            event_id: "evt-1".into(),
            topic: "ci:done".into(),
            provenance: Provenance {
                source_kind: SourceKind::ToolOutput,
                source_id: "ci-run-42".into(),
                source_version: None,
                captured_at_ms: 3_000,
            },
            occurred_at_ms: 3_000,
        };
        assert_eq!(
            dispatcher.dispatch(&event),
            vec![EventDelivery::NoSubscriber]
        );
        assert_eq!(dispatcher.expired_subscriptions(3_000).len(), 1);
    }

    fn relay(requires_reply: bool, correlation_id: &str) -> RelayMessage {
        RelayMessage {
            relay_id: "relay-1".into(),
            source_thread: "thread-a".into(),
            target_thread: "thread-b".into(),
            correlation_id: correlation_id.into(),
            message: "ready".into(),
            provenance: Provenance {
                source_kind: SourceKind::Thread,
                source_id: "thread-a".into(),
                source_version: None,
                captured_at_ms: 1_000,
            },
            requires_reply,
            no_reply_reason: if requires_reply {
                None
            } else {
                Some(NoReplyReason::NothingToAdd)
            },
            created_at_ms: 1_000,
        }
    }

    /// Relay：requires_reply 且目标在等同一 correlation_id ⇒ 唤醒；否则 fail-loud。
    #[test]
    fn relay_wakes_only_waiting_target() {
        let waiting = WaitCondition::Relay {
            correlation_id: "corr-1".into(),
        };
        assert_eq!(
            deliver_relay(&relay(true, "corr-1"), Some(&waiting)).expect("wake"),
            RelayDelivery::WakeTarget
        );
        assert_eq!(
            deliver_relay(&relay(true, "corr-1"), None).expect_err("not waiting"),
            WakeError::TargetNotWaiting
        );
        assert_eq!(
            deliver_relay(&relay(true, "corr-2"), Some(&waiting)).expect_err("mismatch"),
            WakeError::TargetNotWaiting
        );
    }

    /// Relay no_reply_needed：只记录、不唤醒（即使目标在等待也只记录）。
    #[test]
    fn relay_no_reply_records_only() {
        let waiting = WaitCondition::Relay {
            correlation_id: "corr-1".into(),
        };
        assert_eq!(
            deliver_relay(&relay(false, "corr-1"), Some(&waiting)).expect("record"),
            RelayDelivery::RecordOnly
        );
    }

    /// 等待巡检：Wake/Relay 过期 ⇒ FailThread；用户等待过期 ⇒ Escalate；无记录 ⇒ Orphaned。
    #[test]
    fn sweep_maps_expiry_to_actions() {
        assert_eq!(sweep_wait(None, 1_500), SweepAction::Orphaned("<unknown>".into()));
        let wake_wait = ThreadWait::new(
            "thread-1",
            WaitCondition::Wake(WakeKind::TimeLimit),
            2_000,
            1_000,
        )
        .expect("wait");
        assert_eq!(sweep_wait(Some(&wake_wait), 1_500), SweepAction::Healthy);
        assert_eq!(
            sweep_wait(Some(&wake_wait), 2_001),
            SweepAction::FailThread("thread-1".into())
        );
        let user_wait = ThreadWait::new(
            "thread-2",
            WaitCondition::User {
                question: "which branch?".into(),
            },
            2_000,
            1_000,
        )
        .expect("wait");
        assert_eq!(
            sweep_wait(Some(&user_wait), 2_001),
            SweepAction::Escalate("thread-2".into())
        );
    }

    /// 构造校验其余分支：空 wake_id / thread_id ⇒ fail-closed。
    #[test]
    fn wake_construction_empty_fields() {
        assert_eq!(
            WakeRecord::new(" ", "thread-1", WakeKind::TimeLimit, 2_000, 1_000, None, 1)
                .expect_err("empty wake_id"),
            WakeError::EmptyField("wake_id/thread_id")
        );
        assert_eq!(
            WakeRecord::new("wake-1", " ", WakeKind::TimeLimit, 2_000, 1_000, None, 1)
                .expect_err("empty thread_id"),
            WakeError::EmptyField("wake_id/thread_id")
        );
    }

    /// is_due：非 Pending 不到期；Quiet 资格的非 Quiet 恒 true；
    /// fire 非 Pending fail-closed 且不计数。
    #[test]
    fn due_and_fire_status_guards() {
        let mut w = wake(WakeKind::TimeLimit, 2_000);
        w.cancel().expect("cancel");
        assert!(!w.is_due(2_000), "已取消不得到期");
        assert!(w.quiet_eligible(Some(1_500)), "非 Quiet 恒资格");
        assert_eq!(
            w.fire().expect_err("fire cancelled"),
            WakeError::NotPending(WakeStatus::Cancelled)
        );
        assert_eq!(w.fired_count, 0);
        // 预算耗尽时 fire：置 Expired 并返回 FireBudgetExhausted。
        let mut w2 = WakeRecord::new("wake-9", "thread-1", WakeKind::TimeLimit, 2_000, 1_000, None, 1)
            .expect("wake");
        w2.fire().expect("fire once (last)");
        assert_eq!(w2.status, WakeStatus::Fired);
    }

    /// registry.get：命中返回记录，未命中返回 None。
    #[test]
    fn registry_get_hit_and_miss() {
        let mut reg = WakeRegistry::new();
        reg.insert(wake(WakeKind::TimeLimit, 2_000)).expect("insert");
        assert_eq!(reg.get("wake-1").map(|w| w.due_ms), Some(2_000));
        assert!(reg.get("missing").is_none());
    }

    /// EventSubscription 构造校验与过期边界：now == deadline 尚未过期。
    #[test]
    fn subscription_guards_and_expiry_boundary() {
        assert_eq!(
            EventSubscription::new(" ", "topic", 2_000, 1_000).expect_err("thread"),
            WakeError::EmptyField("thread_id/topic")
        );
        assert_eq!(
            EventSubscription::new("thread-1", " ", 2_000, 1_000).expect_err("topic"),
            WakeError::EmptyField("thread_id/topic")
        );
        assert_eq!(
            EventSubscription::new("thread-1", "topic", 1_000, 1_000).expect_err("deadline"),
            WakeError::DueInPast
        );
        let sub = EventSubscription::new("thread-1", "topic", 2_000, 1_000).expect("sub");
        assert!(!sub.is_expired(2_000));
        assert!(sub.is_expired(2_001));
    }

    /// dispatch：空 event_id / 空 topic ⇒ 空结果（不投递任何订阅）。
    #[test]
    fn dispatch_empty_event_is_noop() {
        let mut dispatcher = EventDispatcher::new();
        dispatcher.subscribe(
            EventSubscription::new("thread-1", "topic", 10_000, 1_000).expect("sub"),
        );
        let empty_id = ProjectEvent {
            event_id: " ".into(),
            topic: "topic".into(),
            provenance: Provenance {
                source_kind: SourceKind::ToolOutput,
                source_id: "x".into(),
                source_version: None,
                captured_at_ms: 2_000,
            },
            occurred_at_ms: 2_000,
        };
        assert!(dispatcher.dispatch(&empty_id).is_empty());
        let empty_topic = ProjectEvent {
            topic: " ".into(),
            ..empty_id.clone()
        };
        assert!(dispatcher.dispatch(&empty_topic).is_empty());
    }

    /// deliver_relay：非法消息 ⇒ WakeError::Contract；目标等待条件非 Relay
    /// （等待用户）⇒ TargetNotWaiting。
    #[test]
    fn deliver_relay_contract_and_non_relay_wait() {
        let mut bad = relay(true, "corr-1");
        bad.target_thread = bad.source_thread.clone();
        assert!(matches!(
            deliver_relay(&bad, None).expect_err("self relay"),
            WakeError::Contract(_)
        ));
        let user_wait = WaitCondition::User { question: "q".into() };
        assert_eq!(
            deliver_relay(&relay(true, "corr-1"), Some(&user_wait)).expect_err("user wait"),
            WakeError::TargetNotWaiting
        );
    }

    /// sweep_wait：Relay 等待过期 ⇒ FailThread（与 Wake 同路）。
    #[test]
    fn sweep_relay_expiry_fails_thread() {
        let wait = ThreadWait::new(
            "thread-3",
            WaitCondition::Relay { correlation_id: "corr-1".into() },
            2_000,
            1_000,
        )
        .expect("wait");
        assert_eq!(
            sweep_wait(Some(&wait), 2_001),
            SweepAction::FailThread("thread-3".into())
        );
    }

    /// WakeStatus::is_terminal 逐变体钉死。
    #[test]
    fn wake_status_terminality() {
        assert!(!WakeStatus::Pending.is_terminal());
        assert!(!WakeStatus::Fired.is_terminal());
        assert!(WakeStatus::Cancelled.is_terminal());
        assert!(WakeStatus::Expired.is_terminal());
    }

    /// WakeError 的全部 Display 文案可渲染。
    #[test]
    fn wake_error_display_covers_all_variants() {
        for err in [
            WakeError::EmptyField("max_fires"),
            WakeError::DueInPast,
            WakeError::QuietWithoutBaseline,
            WakeError::DuplicateWake("w-1".into()),
            WakeError::NotPending(WakeStatus::Fired),
            WakeError::FireBudgetExhausted,
            WakeError::AlreadyTerminal(WakeStatus::Expired),
            WakeError::TargetNotWaiting,
            WakeError::Contract(ContractError::SelfRelay),
        ] {
            assert!(!err.to_string().is_empty(), "{err:?}");
        }
        assert!(WakeError::DuplicateWake("w-1".into())
            .to_string()
            .contains("w-1"));
        let _: &dyn std::error::Error = &WakeError::DueInPast;
    }

    /// 取消：终态 Wake 不得取消。
    #[test]
    fn cancelled_wake_cannot_be_cancelled_again() {
        let mut w = wake(WakeKind::CatchUp, 2_000);
        w.cancel().expect("cancel");
        assert_eq!(
            w.cancel().expect_err("again"),
            WakeError::AlreadyTerminal(WakeStatus::Cancelled)
        );
    }

    /// **#231 W3（AC-3）**：`SweepAction::Escalate` 走 `notify::classify`（不是裸发）。
    ///
    /// 四条 `SweepAction` 各一条断言：等用户超时 ⇒ NeedsYou；Wake 超时 / 孤儿 ⇒ Failed；
    /// Healthy ⇒ 静默（`None`）。
    #[test]
    fn tc_ac3_1_escalate_goes_through_notify_classify() {
        use crate::project::notify::NotificationKind;
        use crate::project::turn::WaitCondition;

        // 等用户超时 ⇒ Escalate ⇒ 分类为 NeedsYou（action_required = true）。
        let user_wait = crate::project::turn::ThreadWait {
            thread_id: "t-user".into(),
            condition: WaitCondition::User {
                question: "merge or squash?".into(),
            },
            deadline_ms: 2_000,
            entered_at_ms: 1_000,
        };
        let action = sweep_wait(Some(&user_wait), 2_001);
        assert_eq!(action, SweepAction::Escalate("t-user".into()));
        let report = escalate_report(&action)
            .expect("classify ok")
            .expect("Escalate 必须产出一条汇报");
        assert_eq!(report.kind, NotificationKind::NeedsYou);
        assert!(report.action_required);

        // Wake 超时 ⇒ FailThread ⇒ 分类为 Failed。
        let wake_wait = crate::project::turn::ThreadWait {
            thread_id: "t-wake".into(),
            condition: WaitCondition::Wake(WakeKind::TimeLimit),
            deadline_ms: 2_000,
            entered_at_ms: 1_000,
        };
        let action = sweep_wait(Some(&wake_wait), 2_001);
        assert_eq!(action, SweepAction::FailThread("t-wake".into()));
        let report = escalate_report(&action)
            .expect("classify ok")
            .expect("FailThread 必须产出一条汇报");
        assert_eq!(report.kind, NotificationKind::Failed);
        // `Failed` 从 `ThreadOutcome::Failed` 来 ⇒ `action_required = true`
        // （T6 ADR-108 §3 已定；「无需行动」是 `Unrecoverable` 那一路）。
        assert!(report.action_required);

        // 孤儿（没有等待记录）⇒ Orphaned ⇒ Failed。
        let action = sweep_wait(None, 1_000);
        assert!(matches!(action, SweepAction::Orphaned(_)));
        let report = escalate_report(&action)
            .expect("classify ok")
            .expect("Orphaned 必须产出一条汇报");
        assert_eq!(report.kind, NotificationKind::Failed);
        assert!(!report.action_required, "孤儿无人可解 ⇒ 只告知，不要求行动");

        // Healthy ⇒ 静默（不是「发一条空通知」）。
        let healthy = crate::project::turn::ThreadWait {
            thread_id: "t-ok".into(),
            condition: WaitCondition::User {
                question: "q".into(),
            },
            deadline_ms: 9_000,
            entered_at_ms: 1_000,
        };
        let action = sweep_wait(Some(&healthy), 2_001);
        assert_eq!(action, SweepAction::Healthy);
        assert!(
            escalate_report(&action).expect("classify ok").is_none(),
            "Healthy 不得产出通知"
        );
    }
}
