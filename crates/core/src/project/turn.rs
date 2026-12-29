//! #229 T4：Turn 终止与 Thread 生命周期状态机（ADR-105）。
//!
//! ADR-103 §4 的契约先行落地：Turn 结束只表示这一轮执行结束，下一状态必须显式
//! 落入六终态之一；`等待 Wake` / `等待用户` 是非终态，**必须记录等待条件与超时**——
//! 无超时即孤儿，超时即 `Thread failed`（Wake 超时），不得静默停留。
//!
//! 与 [`crate::project::model`] 的分工：`model` 定派发 / 回传 / Thread 状态迁移表；
//! 本模块定 Turn 的终局语义、等待守卫与「Session 完成 ≠ Thread 完成」的隔离判据。
//! 本模块只做纯数据与机械判定，不做调度、不做 I/O（唤醒由 T5 落地）。

use crate::project::model::{ThreadOutcome, ThreadStatus, WakeKind};
use serde::{Deserialize, Serialize};

/// Turn 的六终态（ADR-103 §4）。前四个是终态，后两个是非终态等待。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TurnOutcome {
    /// 继续执行：同一 Primary Session 内开启下一轮 Turn（Thread 保持 active）。
    Continue,
    /// 等待 Wake：到期 / 条件满足时由 Wake 触发新 Turn。
    WaitForWake { kind: WakeKind, deadline_ms: i64 },
    /// 等待用户：用户消息触发新 Turn。问题文本必填（无问题即无等待理由）。
    WaitForUser { question: String, deadline_ms: i64 },
    /// 已完成：结果正文 + 产物引用。`requires_followup == false` 即
    /// `no_reply_needed` 的 Turn 级等价语义——结果已记录、不再唤醒 Coordinator
    /// 开启新 Turn（避免无限互相唤醒）。原因值仍未取证，见 ADR-104 §5。
    Completed {
        result: String,
        artifacts: Vec<String>,
        requires_followup: bool,
    },
    /// 失败：`recoverable` 决定是否可换新 Session 重试（见 `plan_recovery`）。
    Failed { reason: String, recoverable: bool },
    /// 取消。
    Cancelled,
}

impl TurnOutcome {
    /// 稳定 wire 名（诊断面与序列化同一份名单，不得手写副本）。
    ///
    /// 与 `NotificationKind::wire_name` / `MemoryStatus::wire_name` 同口径：
    /// 诊断输出（`soxbot project status` 的 `[turn]` 行）消费本方法，
    /// 改枚举时必须同步改这里，否则标签表断言会红。
    pub fn wire_name(&self) -> &'static str {
        match self {
            TurnOutcome::Continue => "continue",
            TurnOutcome::WaitForWake { .. } => "wait_for_wake",
            TurnOutcome::WaitForUser { .. } => "wait_for_user",
            TurnOutcome::Completed { .. } => "completed",
            TurnOutcome::Failed { .. } => "failed",
            TurnOutcome::Cancelled => "cancelled",
        }
    }

    /// 是否终态（`Continue` / `WaitFor*` 仍在 Thread 生命周期内继续）。
    pub fn is_terminal(self: &TurnOutcome) -> bool {
        matches!(
            self,
            TurnOutcome::Completed { .. }
                | TurnOutcome::Failed { .. }
                | TurnOutcome::Cancelled
        )
    }

    /// 是否等待类非终态（必须带等待条件与超时）。
    pub fn is_waiting(self: &TurnOutcome) -> bool {
        matches!(
            self,
            TurnOutcome::WaitForWake { .. } | TurnOutcome::WaitForUser { .. }
        )
    }

    /// 校验终局：等待类必须有未来 deadline；终局正文 / 原因必填。
    /// `now_ms` 用于拒绝已过期 deadline（写入即孤儿的等待）。
    pub fn validate(&self, now_ms: i64) -> Result<(), TurnError> {
        match self {
            TurnOutcome::Continue => Ok(()),
            TurnOutcome::WaitForUser { question, .. } if question.trim().is_empty() => {
                Err(TurnError::EmptyField("question"))
            }
            TurnOutcome::WaitForWake { deadline_ms, .. }
            | TurnOutcome::WaitForUser { deadline_ms, .. } => {
                if *deadline_ms <= now_ms {
                    Err(TurnError::WaitingDeadlineInPast)
                } else {
                    Ok(())
                }
            }
            TurnOutcome::Completed { result, .. } if result.trim().is_empty() => {
                Err(TurnError::EmptyField("result"))
            }
            TurnOutcome::Failed { reason, .. } if reason.trim().is_empty() => {
                Err(TurnError::EmptyField("reason"))
            }
            _ => Ok(()),
        }
    }

    /// 推导 Thread 目标状态：`Continue` ⇒ 保持 active（不迁移）；等待类 ⇒ waiting；
    /// 完成 / 失败 / 取消 ⇒ 对应终态。
    pub fn thread_status(&self) -> ThreadStatus {
        match self {
            TurnOutcome::Continue => ThreadStatus::Active,
            TurnOutcome::WaitForWake { .. } | TurnOutcome::WaitForUser { .. } => {
                ThreadStatus::Waiting
            }
            TurnOutcome::Completed { .. } => ThreadStatus::Completed,
            TurnOutcome::Failed { .. } => ThreadStatus::Failed,
            TurnOutcome::Cancelled => ThreadStatus::Cancelled,
        }
    }

    /// 推导 `ThreadOutcome`（结果回传契约的终局），等待类 / 继续不构成回传。
    pub fn thread_outcome(&self) -> Option<ThreadOutcome> {
        match self {
            TurnOutcome::Completed {
                result,
                artifacts,
                ..
            } => Some(ThreadOutcome::Completed {
                result: result.clone(),
                artifacts: artifacts.clone(),
            }),
            TurnOutcome::Failed { reason, recoverable } => Some(ThreadOutcome::Failed {
                reason: reason.clone(),
                recoverable: *recoverable,
            }),
            TurnOutcome::Cancelled => Some(ThreadOutcome::Cancelled),
            _ => None,
        }
    }
}

/// Turn 的执行记录（内存契约层；T9 落盘时改为存储行）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnRecord {
    pub turn_id: String,
    pub thread_id: String,
    /// 承接本轮的 Session id（Primary Session；Child Session 不开 Turn）。
    pub session_id: String,
    pub started_at_ms: i64,
    /// `None` = 仍在执行中；`Some` = 已落终局。
    pub outcome: Option<TurnOutcome>,
}

impl TurnRecord {
    pub fn new(turn_id: &str, thread_id: &str, session_id: &str, started_at_ms: i64) -> Result<Self, TurnError> {
        for (field, value) in [
            ("turn_id", turn_id),
            ("thread_id", thread_id),
            ("session_id", session_id),
        ] {
            if value.trim().is_empty() {
                return Err(TurnError::EmptyField(field));
            }
        }
        Ok(TurnRecord {
            turn_id: turn_id.to_string(),
            thread_id: thread_id.to_string(),
            session_id: session_id.to_string(),
            started_at_ms,
            outcome: None,
        })
    }

    /// 落终局：已落终局的 Turn 不得二次终结（fail-closed，记录不动）。
    pub fn finish(&mut self, outcome: TurnOutcome, now_ms: i64) -> Result<(), TurnError> {
        if self.outcome.is_some() {
            return Err(TurnError::AlreadyFinished);
        }
        outcome.validate(now_ms)?;
        self.outcome = Some(outcome);
        Ok(())
    }
}

/// Thread 的等待记录：进入 `waiting` 时必须一并写入（等待条件 + 超时）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadWait {
    pub thread_id: String,
    /// 等待什么：Wake / 用户 / Relay 回复。
    pub condition: WaitCondition,
    /// 超时时刻（Unix 毫秒）。`<= now` ⇒ 守卫判过期。
    pub deadline_ms: i64,
    pub entered_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WaitCondition {
    Wake(WakeKind),
    User { question: String },
    Relay { correlation_id: String },
}

impl WaitCondition {
    pub fn validate(&self) -> Result<(), TurnError> {
        match self {
            WaitCondition::User { question } if question.trim().is_empty() => {
                Err(TurnError::EmptyField("question"))
            }
            WaitCondition::Relay { correlation_id } if correlation_id.trim().is_empty() => {
                Err(TurnError::EmptyField("correlation_id"))
            }
            _ => Ok(()),
        }
    }
}

impl ThreadWait {
    pub fn new(thread_id: &str, condition: WaitCondition, deadline_ms: i64, entered_at_ms: i64) -> Result<Self, TurnError> {
        if thread_id.trim().is_empty() {
            return Err(TurnError::EmptyField("thread_id"));
        }
        condition.validate()?;
        if deadline_ms <= entered_at_ms {
            return Err(TurnError::WaitingDeadlineInPast);
        }
        Ok(ThreadWait {
            thread_id: thread_id.to_string(),
            condition,
            deadline_ms,
            entered_at_ms,
        })
    }
}

/// 等待守卫判定（T5 调度器每轮巡检的判据）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitAssessment {
    /// 仍在等待窗口内。
    Healthy,
    /// 已过 deadline：Wake 超时 ⇒ Thread failed；等待用户超时 ⇒ 升级为
    /// `WaitForUser` 通知（不直接标 failed，见 ADR-105 §3）。
    Expired,
    /// Thread 在 waiting 但没有等待记录：孤儿等待，立即 fail-loud。
    Orphaned,
}

pub fn assess_wait(wait: Option<&ThreadWait>, now_ms: i64) -> WaitAssessment {
    match wait {
        None => WaitAssessment::Orphaned,
        Some(w) if now_ms > w.deadline_ms => WaitAssessment::Expired,
        Some(_) => WaitAssessment::Healthy,
    }
}

/// Session 事件对 Thread 的影响：**永远为「无影响」**（ADR-103 §4）。
/// Session `Completed` 不把 Thread 标 `completed`；Thread `waiting` 不把
/// Session 标 `Archived`。Thread 状态只由 Turn 终局 / 结果回传 / 等待守卫改动。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEventEffect {
    None,
}

pub fn session_event_thread_effect(_session_completed: bool) -> SessionEventEffect {
    SessionEventEffect::None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnError {
    EmptyField(&'static str),
    WaitingDeadlineInPast,
    AlreadyFinished,
    OrphanedWait,
}

impl std::fmt::Display for TurnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TurnError::EmptyField(field) => write!(f, "turn: required field empty: {field}"),
            TurnError::WaitingDeadlineInPast => {
                write!(f, "turn: waiting deadline must be in the future")
            }
            TurnError::AlreadyFinished => write!(f, "turn: already finished"),
            TurnError::OrphanedWait => write!(f, "turn: thread waiting without a wait record"),
        }
    }
}

impl std::error::Error for TurnError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn() -> TurnRecord {
        TurnRecord::new("turn-1", "thread-1", "sess-primary-1", 1_000).expect("new")
    }

    /// 六终态：Continue / WaitFor* 非终局终态；Completed / Failed / Cancelled 终态。
    #[test]
    fn six_outcomes_terminality() {
        assert!(!TurnOutcome::Continue.is_terminal());
        assert!(!TurnOutcome::WaitForWake {
            kind: WakeKind::Quiet,
            deadline_ms: 2_000,
        }
        .is_terminal());
        assert!(!TurnOutcome::WaitForUser {
            question: "which branch?".into(),
            deadline_ms: 2_000,
        }
        .is_terminal());
        assert!(TurnOutcome::Completed {
            result: "done".into(),
            artifacts: vec![],
            requires_followup: true,
        }
        .is_terminal());
        assert!(TurnOutcome::Failed {
            reason: "boom".into(),
            recoverable: true,
        }
        .is_terminal());
        assert!(TurnOutcome::Cancelled.is_terminal());
    }

    /// 六个 wire 名逐一定住（诊断面消费 `wire_name()`，不得手写副本）。
    #[test]
    fn six_outcomes_have_stable_wire_names() {
        let cases = [
            (TurnOutcome::Continue, "continue"),
            (
                TurnOutcome::WaitForWake {
                    kind: WakeKind::Quiet,
                    deadline_ms: 2_000,
                },
                "wait_for_wake",
            ),
            (
                TurnOutcome::WaitForUser {
                    question: "q".into(),
                    deadline_ms: 2_000,
                },
                "wait_for_user",
            ),
            (
                TurnOutcome::Completed {
                    result: "r".into(),
                    artifacts: vec![],
                    requires_followup: false,
                },
                "completed",
            ),
            (
                TurnOutcome::Failed {
                    reason: "x".into(),
                    recoverable: false,
                },
                "failed",
            ),
            (TurnOutcome::Cancelled, "cancelled"),
        ];
        let mut names: Vec<&str> = cases.iter().map(|(_, n)| *n).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 6, "六个 wire 名必须互不相同");
        for (outcome, expected) in cases {
            assert_eq!(outcome.wire_name(), expected);
        }
    }

    /// Turn 终局推导 Thread 状态：等待类 ⇒ waiting；继续 ⇒ active（不迁移）。
    #[test]
    fn outcome_derives_thread_status() {
        assert_eq!(TurnOutcome::Continue.thread_status(), ThreadStatus::Active);
        assert_eq!(
            TurnOutcome::WaitForUser {
                question: "q".into(),
                deadline_ms: 2_000,
            }
            .thread_status(),
            ThreadStatus::Waiting
        );
        assert_eq!(
            TurnOutcome::Completed {
                result: "r".into(),
                artifacts: vec![],
                requires_followup: false,
            }
            .thread_status(),
            ThreadStatus::Completed
        );
    }

    /// 等待终局必须带未来 deadline：已过期即 fail-closed（写入即孤儿）。
    #[test]
    fn waiting_deadline_must_be_future() {
        assert_eq!(
            TurnOutcome::WaitForWake {
                kind: WakeKind::TimeLimit,
                deadline_ms: 1_000,
            }
            .validate(1_000)
            .expect_err("past deadline"),
            TurnError::WaitingDeadlineInPast
        );
        TurnOutcome::WaitForWake {
            kind: WakeKind::TimeLimit,
            deadline_ms: 1_001,
        }
        .validate(1_000)
        .expect("future deadline ok");
    }

    /// Turn 落终局后不得二次终结（fail-closed，记录不动）。
    #[test]
    fn finished_turn_cannot_finish_again() {
        let mut t = turn();
        t.finish(TurnOutcome::Continue, 1_100).expect("first finish");
        let err = t
            .finish(TurnOutcome::Cancelled, 1_200)
            .expect_err("second finish");
        assert_eq!(err, TurnError::AlreadyFinished);
        assert_eq!(t.outcome, Some(TurnOutcome::Continue));
    }

    /// 等待守卫：无记录 ⇒ 孤儿；窗口内 ⇒ 健康；过 deadline ⇒ 过期。
    #[test]
    fn wait_guard_orphan_and_expiry() {
        assert_eq!(assess_wait(None, 1_500), WaitAssessment::Orphaned);
        let wait = ThreadWait::new(
            "thread-1",
            WaitCondition::Wake(WakeKind::CatchUp),
            2_000,
            1_000,
        )
        .expect("wait record");
        assert_eq!(assess_wait(Some(&wait), 1_500), WaitAssessment::Healthy);
        assert_eq!(assess_wait(Some(&wait), 2_001), WaitAssessment::Expired);
    }

    /// ThreadWait 构造：deadline 不在未来 ⇒ 拒绝（不允许无超时等待入账）。
    #[test]
    fn wait_record_requires_future_deadline() {
        assert_eq!(
            ThreadWait::new(
                "thread-1",
                WaitCondition::User { question: "q".into() },
                1_000,
                1_000,
            )
            .expect_err("past deadline"),
            TurnError::WaitingDeadlineInPast
        );
    }

    /// Session 完成不推 Thread 完成（ADR-103 §4 隔离判据）。
    #[test]
    fn session_completion_does_not_change_thread() {
        assert_eq!(session_event_thread_effect(true), SessionEventEffect::None);
        assert_eq!(session_event_thread_effect(false), SessionEventEffect::None);
    }

    /// no_reply_needed 等价：requires_followup=false 的完成不触发后续 Turn，
    /// 但仍是终态（Thread completed）；requires_followup=true 需 Coordinator 汇总。
    #[test]
    fn no_reply_completed_is_terminal_without_followup() {
        let no_reply = TurnOutcome::Completed {
            result: "recorded only".into(),
            artifacts: vec![],
            requires_followup: false,
        };
        assert!(no_reply.is_terminal());
        assert_eq!(no_reply.thread_status(), ThreadStatus::Completed);
        assert!(matches!(
            no_reply.thread_outcome(),
            Some(ThreadOutcome::Completed { .. })
        ));
    }

    /// 终局正文 / 原因必填：空结果 ⇒ fail-closed。
    #[test]
    fn completed_requires_result_text() {
        assert_eq!(
            TurnOutcome::Completed {
                result: "  ".into(),
                artifacts: vec![],
                requires_followup: true,
            }
            .validate(1_000)
            .expect_err("empty result"),
            TurnError::EmptyField("result")
        );
    }

    /// validate 其余分支：等待类空问题、失败空原因、Cancelled 恒合法。
    #[test]
    fn validate_remaining_branches() {
        assert_eq!(
            TurnOutcome::WaitForUser {
                question: " ".into(),
                deadline_ms: 2_000,
            }
            .validate(1_000)
            .expect_err("empty question"),
            TurnError::EmptyField("question")
        );
        assert_eq!(
            TurnOutcome::Failed {
                reason: " ".into(),
                recoverable: false,
            }
            .validate(1_000)
            .expect_err("empty reason"),
            TurnError::EmptyField("reason")
        );
        TurnOutcome::Cancelled.validate(1_000).expect("cancelled ok");
        TurnOutcome::Continue.validate(1_000).expect("continue ok");
        // WaitForUser 过去 deadline 同样拒绝（与 WaitForWake 共用分支）。
        assert_eq!(
            TurnOutcome::WaitForUser {
                question: "q".into(),
                deadline_ms: 999,
            }
            .validate(1_000)
            .expect_err("past user deadline"),
            TurnError::WaitingDeadlineInPast
        );
    }

    /// is_waiting / thread_status / thread_outcome 的剩余分支逐一钉死。
    #[test]
    fn outcome_classification_remaining_branches() {
        assert!(TurnOutcome::WaitForWake {
            kind: WakeKind::CatchUp,
            deadline_ms: 2_000,
        }
        .is_waiting());
        assert!(!TurnOutcome::Continue.is_waiting());
        assert!(!TurnOutcome::Cancelled.is_waiting());
        assert_eq!(
            TurnOutcome::WaitForWake {
                kind: WakeKind::CatchUp,
                deadline_ms: 2_000,
            }
            .thread_status(),
            ThreadStatus::Waiting
        );
        assert_eq!(
            TurnOutcome::Failed {
                reason: "boom".into(),
                recoverable: true,
            }
            .thread_status(),
            ThreadStatus::Failed
        );
        assert_eq!(TurnOutcome::Cancelled.thread_status(), ThreadStatus::Cancelled);
        assert_eq!(
            TurnOutcome::Failed {
                reason: "boom".into(),
                recoverable: false,
            }
            .thread_outcome(),
            Some(ThreadOutcome::Failed {
                reason: "boom".into(),
                recoverable: false,
            })
        );
        assert_eq!(TurnOutcome::Cancelled.thread_outcome(), Some(ThreadOutcome::Cancelled));
        assert_eq!(TurnOutcome::Continue.thread_outcome(), None);
        assert_eq!(
            TurnOutcome::WaitForUser {
                question: "q".into(),
                deadline_ms: 2_000,
            }
            .thread_outcome(),
            None
        );
    }

    /// TurnRecord 构造校验：各字段空 ⇒ 对应 EmptyField；finish 校验失败不落终局。
    #[test]
    fn turn_record_construction_and_finish_validation() {
        assert_eq!(
            TurnRecord::new(" ", "thread-1", "sess-1", 1_000).expect_err("turn_id"),
            TurnError::EmptyField("turn_id")
        );
        assert_eq!(
            TurnRecord::new("turn-1", " ", "sess-1", 1_000).expect_err("thread_id"),
            TurnError::EmptyField("thread_id")
        );
        assert_eq!(
            TurnRecord::new("turn-1", "thread-1", " ", 1_000).expect_err("session_id"),
            TurnError::EmptyField("session_id")
        );
        let mut t = turn();
        assert_eq!(
            t.finish(
                TurnOutcome::Completed {
                    result: " ".into(),
                    artifacts: vec![],
                    requires_followup: true,
                },
                1_100,
            )
            .expect_err("invalid outcome"),
            TurnError::EmptyField("result")
        );
        assert_eq!(t.outcome, None, "校验失败不得落终局");
    }

    /// WaitCondition 校验：User 空问题 / Relay 空 correlation_id ⇒ 拒绝；
    /// ThreadWait 空 thread_id ⇒ 拒绝。
    #[test]
    fn wait_condition_validation_branches() {
        assert_eq!(
            WaitCondition::User { question: " ".into() }.validate().expect_err("user"),
            TurnError::EmptyField("question")
        );
        assert_eq!(
            WaitCondition::Relay { correlation_id: " ".into() }
                .validate()
                .expect_err("relay"),
            TurnError::EmptyField("correlation_id")
        );
        WaitCondition::Wake(WakeKind::TimeLimit)
            .validate()
            .expect("wake ok");
        assert_eq!(
            ThreadWait::new(
                " ",
                WaitCondition::Wake(WakeKind::TimeLimit),
                2_000,
                1_000,
            )
            .expect_err("empty thread"),
            TurnError::EmptyField("thread_id")
        );
    }

    /// assess_wait 边界：now == deadline 仍健康（过期定义为严格大于）。
    #[test]
    fn assess_wait_deadline_boundary_is_healthy() {
        let wait = ThreadWait::new(
            "thread-1",
            WaitCondition::Wake(WakeKind::TimeLimit),
            2_000,
            1_000,
        )
        .expect("wait");
        assert_eq!(assess_wait(Some(&wait), 2_000), WaitAssessment::Healthy);
        assert_eq!(assess_wait(Some(&wait), 2_001), WaitAssessment::Expired);
    }

    /// TurnError 的全部 Display 文案可渲染。
    #[test]
    fn turn_error_display_covers_all_variants() {
        for err in [
            TurnError::EmptyField("question"),
            TurnError::WaitingDeadlineInPast,
            TurnError::AlreadyFinished,
            TurnError::OrphanedWait,
        ] {
            assert!(err.to_string().starts_with("turn:"), "{err:?}");
        }
        let _: &dyn std::error::Error = &TurnError::OrphanedWait;
    }
}
