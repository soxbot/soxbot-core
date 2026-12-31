//! #229 Project Harness：Coordinator / Thread / Session / Memory 的领域模型层。
//!
//! ADR-103 定边界与状态机；本模块按任务顺序落地契约：
//! - `model`（T3）：原意引用、派发、回读、结果回传、失败恢复、Relay、Thread 状态。
//! - `turn`（T4）：Turn 六终态、等待守卫、Session↔Thread 状态隔离。
//! - `wake`（T5）：Wake 去重/预算、事件订阅投递、Relay 唤醒、等待巡检。
//! - `notify`（T6）：通知三分类、在场三态、quiet/time-limit/catch-up 汇报策略。
//! - `context`（T7）：Project registry、显式知识边界、上下文优先级与 provenance。
//! - `memory`（T8）：Project Memory 主题唯一文档、来源信任边界、OCC 与冲突解决。
//! - `binding`（T9）：Session 归属、策略继承（只收紧不放宽）、兼容迁移判定。
//! - `store`（#230）：**落盘面**——Project Memory 与 Session 归属的 SQLite 存储（#230 起 v4；
//!   现随 #233 到 v5）、
//!   OCC 落盘、旧会话登记为未归属。
//! - 接线面（#231）：`soxbot project [status|policy]` 诊断子命令、`/project` 斜杠命令、
//!   层 5 由 `plan_context` 驱动、`Hold → WakeRecord`、`sweep_wait::Escalate → classify`、
//!   `resolve_policy` 接进 `agent::run`。**已落地**。

/// 模块名（`core::lib::EXTRA_MODULES` 同款惯例）。
pub const NAME: &str = "project";

pub mod binding;
pub mod context;
pub mod memory;
pub mod model;
pub mod notify;
pub mod store;
pub mod turn;
pub mod wake;

pub use binding::{
    migrate_legacy_batch, migrate_legacy_session, resolve_policy, AgentRole, ApprovalPolicy,
    BindingError, BindingRegistry, EffectivePolicy, LegacySession, MigratedSession,
    MigrationBatch, ModelPolicy, PolicyLayer, PolicyOverride, PolicyStack, SessionBinding,
    SessionRole, ToolPolicy,
};
pub use context::{
    plan_context, ContextError, ContextItem, ContextPlan, ContextSourceKind, DroppedContext,
    KnowledgeDenial, ProjectRegistry, ProjectSpec,
};
pub use memory::{
    can_reach_terminal, confirm_policy, effective_status, injection_note, is_version_token,
    judge_write, listing_is_data_only, may_inject, parse_if_version, preview_of, render_listing,
    requires_reverify, resolve_conflict, store_policy, stricter_policy, transition, trust_for,
    version_token, ConflictResolution, ConfirmPolicy, IfVersion, JudgedWrite, MemoryAudience,
    MemoryEntry, MemoryError, MemoryEvent, MemoryIndexItem, MemoryLimits, MemoryOrigin,
    MemoryRisk, MemoryStatus, MemoryStore, MemoryTrust, MemoryWrite, MemoryWriteOutcome,
    StorePolicy, LISTING_HEADER, MEMORY_DESCRIPTION_MAX_CHARS, MEMORY_DOC_MAX_BYTES,
    PREVIEW_MAX_CHARS, VERSION_TOKEN_LEN,
};
pub use model::{
    ContractError, DispatchEnvelope, DispatchIssuer, DispatchLedger, DispatchReceipt,
    IntentSource, IntentSourceKind, MemoryIntentSource, MessageRef, NoReplyReason, OriginalIntent,
    Provenance, RecoveryPlan, RelayMessage, ResolvedIntent, SourceKind, ThreadOutcome,
    ThreadRecord, ThreadResult, ThreadStatus, WakeKind, accept_result, plan_recovery,
    resolve_intent, sha256_hex, MAX_RECOVERY_ATTEMPTS,
};
pub use notify::{
    classify, classify_presence, completed_for_no_reply, decide, hold_earliest_due,
    hold_wake_for, hold_wake_params,
    no_reply_disposition, HoldCause, NoReplyDisposition, NotificationKind, NotificationThresholds,
    NotifyError, Presence, Report, ReportContext, ReportDecision, ReportLedger, SilentReason,
    ThreadReport, ACTIVE_CONVERSATION_WINDOW_MS, AWAY_AFTER_MS, MIN_TIME_LIMIT_WAKE_MS,
};

pub use store::{ProjectStore, StoreError, StoreSnapshot};

pub use turn::{
    SessionEventEffect, ThreadWait, TurnError, TurnOutcome, TurnRecord, WaitAssessment,
    WaitCondition, assess_wait, session_event_thread_effect,
};
pub use wake::{
    EventDelivery, EventDispatcher, EventSubscription, ProjectEvent, RelayDelivery, SweepAction,
    WakeError, WakeRecord, WakeRegistry, WakeStatus, deliver_relay, sweep_wait,
};
