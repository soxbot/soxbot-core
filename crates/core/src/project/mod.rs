//! #229 Project Harness：Coordinator / Thread / Session / Memory 的领域模型层。
//!
//! ADR-103 定边界与状态机；本模块按任务顺序落地契约：
//! - `model`（T3）：原意引用、派发、回读、结果回传、失败恢复、Relay、Thread 状态。
//! - 后续：T4 Turn 终止状态机、T5 Wake/Event、T8 Project Memory、T9 持久化与迁移。

/// 模块名（`core::lib::EXTRA_MODULES` 同款惯例）。
pub const NAME: &str = "project";

pub mod model;
pub mod turn;
pub mod wake;

pub use model::{
    ContractError, DispatchEnvelope, DispatchIssuer, DispatchLedger, DispatchReceipt,
    IntentSource, IntentSourceKind, MemoryIntentSource, MessageRef, NoReplyReason, OriginalIntent,
    Provenance, RecoveryPlan, RelayMessage, ResolvedIntent, SourceKind, ThreadOutcome,
    ThreadRecord, ThreadResult, ThreadStatus, WakeKind, accept_result, plan_recovery,
    resolve_intent, sha256_hex, MAX_RECOVERY_ATTEMPTS,
};
pub use turn::{
    SessionEventEffect, ThreadWait, TurnError, TurnOutcome, TurnRecord, WaitAssessment,
    WaitCondition, assess_wait, session_event_thread_effect,
};
pub use wake::{
    EventDelivery, EventDispatcher, EventSubscription, ProjectEvent, RelayDelivery, SweepAction,
    WakeError, WakeRecord, WakeRegistry, WakeStatus, deliver_relay, sweep_wait,
};
