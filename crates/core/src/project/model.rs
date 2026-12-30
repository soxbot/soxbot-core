//! #229 T3：Coordinator / Thread 原意传递契约（ADR-104）。
//!
//! 本模块只做**纯数据契约与校验**，不做 I/O、不做调度。持久化（Thread Memory 落盘）、
//! Coordinator Session 的唤醒、Relay 的投递分别由 T5 / T8 / T9 落地；本模块的判据是：
//! 任何实现都必须先通过本模块的校验，否则 fail-closed。
//!
//! 核心不变量（AC-3）：
//! 1. Thread 的原始意图**既有引用又有快照**——引用指向来源 Session 的 journal 行
//!    （可回读原文），快照把原文副本存进 Thread Memory（journal 被 compact 丢弃后仍可读）。
//!    二者不一致时 fail-loud，不静默选边。
//! 2. Coordinator 拆解出的派发必须携带原始意图引用；只传 `goal`（现状 `delegate` 的
//!    唯一入参）不构成派发。
//! 3. 结果回传必须带上派发的 `correlation_id`，否则不能入账（防串线）。
//! 4. 失败恢复由终局类型机械决定，不由调用方临场发挥；未完成副作用不盲目重试
//!    （ADR-103 §3 Compact 边界）。

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// 模块名（`core::lib::EXTRA_MODULES` 同款惯例）。
pub const NAME: &str = "project";

// ── 原始消息引用 ────────────────────────────────────────────────────────────

/// 对一条用户原始消息的引用：指向来源 Session 的 journal 行。
///
/// 引用不携带正文——回读时经 [`IntentSource`] 从 journal 取原文；正文副本见
/// [`OriginalIntent::text`]。`seq` 是 journal 行序号（[`crate::session::model::MessageRecord::seq`]），
/// 与 `session_id` 组成全局唯一键。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct MessageRef {
    /// 来源 Session id。
    pub session_id: String,
    /// journal 行序号（保序、单调）。
    pub seq: u64,
    /// 写入时计算的正文 sha256（小写十六进制；`None` = 未计算，读取时只校验引用存在）。
    ///
    /// 与快照校验配合：journal 正文被改写时 sha 不符 ⇒ fail-loud。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_sha256: Option<String>,
}

/// Thread 的原始意图：引用 + 快照。派发与 Thread 记录都必须持有它。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OriginalIntent {
    /// 引用（回读原文的入口）。
    pub reference: MessageRef,
    /// 原文快照（Thread Memory 的基线；journal compact 丢弃后仍可读）。
    pub text: String,
    /// 快照捕获时间（Unix 毫秒）。
    pub captured_at_ms: i64,
}

impl OriginalIntent {
    /// 校验：引用键非空、快照非空。空快照 = 没有原意 ⇒ fail-closed。
    pub fn validate(&self) -> Result<(), ContractError> {
        if self.reference.session_id.is_empty() {
            return Err(ContractError::EmptyField("reference.session_id"));
        }
        if self.text.trim().is_empty() {
            return Err(ContractError::EmptyField("text"));
        }
        Ok(())
    }
}

/// 原始消息回读的来源（生产实现读 SessionStore journal；测试用 [`MemoryIntentSource`]）。
pub trait IntentSource {
    /// 按引用读原文；`None` = 该行不存在（已被 compact 丢弃 / 从未落盘）。
    fn read_message(&self, reference: &MessageRef) -> Option<String>;
}

/// 回读结果：正文来自 journal 还是快照，以及是否与快照一致。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedIntent {
    /// 权威正文（journal 优先；journal 缺失时为快照）。
    pub text: String,
    /// 正文来源。
    pub via: IntentSourceKind,
    /// journal 正文与快照是否一致（journal 缺失时为 `true`，无可比对）。
    pub snapshot_matches: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntentSourceKind {
    /// 从来源 Session 的 journal 实时回读。
    Journal,
    /// journal 行已不可读（compact 丢弃等），回落到 Thread Memory 快照。
    SnapshotFallback,
}

/// 回读原始意图：journal 优先；缺失回落快照；sha 不符 / 正文不一致 ⇒ fail-loud。
///
/// 这是 AC-3 的判据函数：Coordinator 拆解之后，任何 Thread 都必须能用它取回原意。
pub fn resolve_intent(source: &dyn IntentSource, intent: &OriginalIntent) -> Result<ResolvedIntent, ContractError> {
    intent.validate()?;
    if let Some(journal_text) = source.read_message(&intent.reference) {
        if let Some(expected) = &intent.reference.text_sha256 {
            if sha256_hex(&journal_text) != *expected {
                return Err(ContractError::IntentHashMismatch);
            }
        }
        if journal_text != intent.text {
            return Err(ContractError::IntentMismatch);
        }
        Ok(ResolvedIntent {
            text: journal_text,
            via: IntentSourceKind::Journal,
            snapshot_matches: true,
        })
    } else {
        Ok(ResolvedIntent {
            text: intent.text.clone(),
            via: IntentSourceKind::SnapshotFallback,
            snapshot_matches: true,
        })
    }
}

/// 正文摘要（**真 SHA-256**，FIPS 180-4；小写十六进制 64 字符）。
///
/// 名字与实现一致：本函数只是 [`crate::encoding::sha256_hex`] 的 `&str` 入口
/// （ADR-114 §4 登记的「同名不同物」已在此消除——它曾叫 `sha256_hex` 却算 FNV-1a，
/// 48 bit 截断下 1 字节差分即可构造碰撞，只够当一致性哨兵）。
///
/// 用于快照一致性哨兵（[`resolve_intent`] 的 `text_sha256` 比对）与上下文项版本
/// （[`crate::project::context::ContextItem::source_version`]）。
pub fn sha256_hex(text: &str) -> String {
    crate::encoding::sha256_hex(text.as_bytes())
}

// ── 派发 ────────────────────────────────────────────────────────────────────

/// 派发发起者。V1 只有 Coordinator（按需唤醒的 Session）与用户直接指定。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DispatchIssuer {
    Coordinator,
    User,
}

/// Coordinator → Thread 的派发契约。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DispatchEnvelope {
    /// 派发唯一 id（去重键；重发同一 id ⇒ [`ContractError::DuplicateDispatch`]）。
    pub dispatch_id: String,
    /// 所属 Project id。
    pub project_id: String,
    /// 目标 Thread id。
    pub thread_id: String,
    /// 关联 id：结果回传必须原样带回（防串线）。
    pub correlation_id: String,
    /// 原始意图（引用 + 快照，必填——只传 goal 不构成派发）。
    pub original_intent: OriginalIntent,
    /// 拆解后的子任务目标（非空）。
    pub goal: String,
    /// 约束（Coordinator 从原意与 Project instructions 归纳的硬约束）。
    #[serde(default)]
    pub constraints: Vec<String>,
    /// 验收标准（非空——与任务板同款 fail-closed：没有验收标准不能派发）。
    pub acceptance: Vec<String>,
    /// 发起者。
    pub issued_by: DispatchIssuer,
    /// 发起时间（Unix 毫秒）。
    pub issued_at_ms: i64,
}

impl DispatchEnvelope {
    /// 校验派发契约。任一必填缺失 ⇒ fail-closed，不允许「先派发、后补原意」。
    pub fn validate(&self) -> Result<(), ContractError> {
        for (field, value) in [
            ("dispatch_id", &self.dispatch_id),
            ("project_id", &self.project_id),
            ("thread_id", &self.thread_id),
            ("correlation_id", &self.correlation_id),
            ("goal", &self.goal),
        ] {
            if value.trim().is_empty() {
                return Err(ContractError::EmptyField(field));
            }
        }
        if self.acceptance.iter().all(|a| a.trim().is_empty()) {
            return Err(ContractError::EmptyField("acceptance"));
        }
        self.original_intent.validate()?;
        Ok(())
    }
}

/// Thread 接受派发的回执（`open → active` 的依据）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DispatchReceipt {
    pub dispatch_id: String,
    pub thread_id: String,
    /// 承接的 Primary Session id。
    pub session_id: String,
    pub accepted_at_ms: i64,
}

/// 派发去重台账（纯内存；T9 持久化时改为存储层唯一约束，语义不变）。
#[derive(Debug, Default)]
pub struct DispatchLedger {
    seen: BTreeSet<String>,
}

impl DispatchLedger {
    /// 登记派发并签发回执；重复 `dispatch_id` ⇒ fail-closed（防双派发）。
    pub fn record(&mut self, dispatch: &DispatchEnvelope, session_id: &str) -> Result<DispatchReceipt, ContractError> {
        dispatch.validate()?;
        if session_id.trim().is_empty() {
            return Err(ContractError::EmptyField("session_id"));
        }
        if !self.seen.insert(dispatch.dispatch_id.clone()) {
            return Err(ContractError::DuplicateDispatch(dispatch.dispatch_id.clone()));
        }
        Ok(DispatchReceipt {
            dispatch_id: dispatch.dispatch_id.clone(),
            thread_id: dispatch.thread_id.clone(),
            session_id: session_id.to_string(),
            accepted_at_ms: dispatch.issued_at_ms,
        })
    }

    pub fn contains(&self, dispatch_id: &str) -> bool {
        self.seen.contains(dispatch_id)
    }
}

// ── 结果回传 ────────────────────────────────────────────────────────────────

/// Thread 的终局（Turn 结束 ≠ Thread 终局，见 ADR-103 §4）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThreadOutcome {
    /// 完成：结果正文 + 产物引用。
    Completed {
        result: String,
        artifacts: Vec<String>,
    },
    /// 阻塞：需要用户介入（问题文本必填）。
    Blocked { reason: String },
    /// 失败：`recoverable` 决定是否可换新 Session 重试（副作用未完成的调用不许重试）。
    Failed { reason: String, recoverable: bool },
    /// 取消。
    Cancelled,
}

impl ThreadOutcome {
    /// 是否终态（Completed / Failed / Cancelled 终结 Thread；Blocked 仍等待用户）。
    pub fn is_terminal(&self) -> bool {
        !matches!(self, ThreadOutcome::Blocked { .. })
    }
}

/// Thread → Coordinator 的结果回传契约。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadResult {
    pub thread_id: String,
    pub dispatch_id: String,
    /// 必须与派发原样相等（防串线）。
    pub correlation_id: String,
    /// 承接结果的 Primary Session id（Child Session 不得直接回传终局）。
    pub produced_by_session: String,
    pub outcome: ThreadOutcome,
    pub finished_at_ms: i64,
}

/// 校验结果回传：关联 id 与派发一致、Thread 一致、终局正文非空。
pub fn accept_result(dispatch: &DispatchEnvelope, result: &ThreadResult) -> Result<(), ContractError> {
    if result.thread_id != dispatch.thread_id {
        return Err(ContractError::ThreadMismatch);
    }
    if result.correlation_id != dispatch.correlation_id {
        return Err(ContractError::CorrelationMismatch);
    }
    if result.dispatch_id != dispatch.dispatch_id {
        return Err(ContractError::DispatchMismatch);
    }
    if result.produced_by_session.trim().is_empty() {
        return Err(ContractError::EmptyField("produced_by_session"));
    }
    match &result.outcome {
        ThreadOutcome::Completed { result: text, .. } if text.trim().is_empty() => {
            Err(ContractError::EmptyField("outcome.result"))
        }
        ThreadOutcome::Blocked { reason } if reason.trim().is_empty() => {
            Err(ContractError::EmptyField("outcome.reason"))
        }
        ThreadOutcome::Failed { reason, .. } if reason.trim().is_empty() => {
            Err(ContractError::EmptyField("outcome.reason"))
        }
        _ => Ok(()),
    }
}

// ── 失败恢复 ────────────────────────────────────────────────────────────────

/// 失败 / 阻塞后的恢复计划（机械决定，不由调用方临场发挥）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryPlan {
    /// 换一个全新 Primary Session 重试（旧 Session 保留审计，不 resume）。
    RetryWithNewSession,
    /// 恢复原 Primary Session 继续（仅用于未执行副作用的纯中断）。
    ResumePrimarySession,
    /// 等用户回答（Blocked 必走此路；问题 = 阻塞原因）。
    WaitForUser { question: String },
    /// 到期由 Wake 重新唤醒（T5 落地；此处只定契约形态）。
    WakeAfter { deadline_ms: i64, wake_kind: WakeKind },
    /// 终结：标 Thread failed / cancelled，不再自动恢复。
    Terminal,
}

/// Wake 种类（ADR-103 §2 的 V1 最小集）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WakeKind {
    TimeLimit,
    Quiet,
    CatchUp,
}

/// 可恢复失败的重试上限（超出 ⇒ Terminal；与 ADR-102 重试预算口径一致：预算只约束重试类）。
pub const MAX_RECOVERY_ATTEMPTS: u32 = 3;

/// 按终局与已尝试次数决定恢复计划。
pub fn plan_recovery(outcome: &ThreadOutcome, attempts: u32) -> RecoveryPlan {
    match outcome {
        ThreadOutcome::Completed { .. } | ThreadOutcome::Cancelled => RecoveryPlan::Terminal,
        ThreadOutcome::Blocked { reason } => RecoveryPlan::WaitForUser {
            question: reason.clone(),
        },
        ThreadOutcome::Failed { recoverable, .. } => {
            if *recoverable && attempts < MAX_RECOVERY_ATTEMPTS {
                RecoveryPlan::RetryWithNewSession
            } else {
                RecoveryPlan::Terminal
            }
        }
    }
}

// ── Relay ───────────────────────────────────────────────────────────────────

/// Relay 消息的来源类型（provenance 必填，防「结果从哪来」不可诊断）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceKind {
    UserMessage,
    Thread,
    SessionJournal,
    Relay,
    CoordinatorDecision,
    ToolOutput,
}

/// 来源标注：谁、哪份、哪个版本、何时捕获。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Provenance {
    pub source_kind: SourceKind,
    pub source_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_version: Option<String>,
    pub captured_at_ms: i64,
}

/// `no_reply_needed` 的原因值——T6 已取证（文章 `article.content.entityMap` 的
/// `MARKDOWN` 实体 `key=0`）：
///
/// ```text
/// mcp__hearthbot__no_reply_needed({
///   reason:
///     | "nothing_to_add"
///     | "not_for_me"
///     | "asked_to_be_quiet"
///     | "holding_updates"
/// })
/// ```
///
/// 原文正文块只放了 `atomic` 占位符（文字不在 `blocks` 里），上一轮据此误判为
/// 「图片、无法复核」；实际内容在 `entityMap` 中。**四个取值名逐字有据，但文章
/// 只解释了 `holding_updates` 的副作用**，其余三个的含义按名推断（注释里标 🔍）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoReplyReason {
    /// 没有需要补充的内容（含义按名推断 🔍）。
    NothingToAdd,
    /// 与己无关 / 不是发给自己的（含义按名推断 🔍）。
    NotForMe,
    /// 用户要求保持安静（含义按名推断 🔍）。
    AskedToBeQuiet,
    /// 暂存待汇报的更新。**文章明述的副作用**：Harness 会在之后重新唤醒
    /// Coordinator（TimeLimit / Quiet / CatchUp 三种 Wake 之一）。
    HoldingUpdates,
}

impl NoReplyReason {
    /// 是否带「之后重新唤醒 Coordinator」的副作用（文章只对 `holding_updates` 明述）。
    pub fn schedules_followup_wake(self) -> bool {
        matches!(self, NoReplyReason::HoldingUpdates)
    }
}

/// Thread 之间的 Relay 消息（目标是 Thread，不是具体 Session）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelayMessage {
    pub relay_id: String,
    pub source_thread: String,
    pub target_thread: String,
    /// 关联 id：回信必须原样带回。
    pub correlation_id: String,
    pub message: String,
    pub provenance: Provenance,
    /// `true` ⇒ 需要对方处理并回信；`false` ⇒ 只记录（`no_reply_needed` 语义）。
    pub requires_reply: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_reply_reason: Option<NoReplyReason>,
    pub created_at_ms: i64,
}

impl RelayMessage {
    /// 校验：`requires_reply == false` 当且仅当带 `no_reply_reason`；同 Thread 互发非法。
    pub fn validate(&self) -> Result<(), ContractError> {
        if self.source_thread == self.target_thread {
            return Err(ContractError::SelfRelay);
        }
        for (field, value) in [
            ("relay_id", &self.relay_id),
            ("source_thread", &self.source_thread),
            ("target_thread", &self.target_thread),
            ("correlation_id", &self.correlation_id),
            ("message", &self.message),
            ("provenance.source_id", &self.provenance.source_id),
        ] {
            if value.trim().is_empty() {
                return Err(ContractError::EmptyField(field));
            }
        }
        match (self.requires_reply, self.no_reply_reason) {
            (false, None) => Err(ContractError::NoReplyReasonMissing),
            (true, Some(_)) => Err(ContractError::NoReplyReasonUnexpected),
            _ => Ok(()),
        }
    }
}

// ── Thread 状态 ─────────────────────────────────────────────────────────────

/// Thread 状态（ADR-103 §4）。Session 状态复用既有枚举，不得互推。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThreadStatus {
    /// 已创建、未派发。
    Open,
    /// Primary Session 执行中。
    Active,
    /// 等待 Wake / 等待用户 / 等待 Relay 回复（必须记录等待条件与超时）。
    Waiting,
    /// 终态：完成。
    Completed,
    /// 终态：失败（含 Wake 超时）。
    Failed,
    /// 终态：取消。
    Cancelled,
}

impl ThreadStatus {
    pub fn is_terminal(self) -> bool {
        matches!(self, ThreadStatus::Completed | ThreadStatus::Failed | ThreadStatus::Cancelled)
    }

    /// 合法迁移表。每个非终态都有可达终态路径（测试钉死，AGENTS.md §7 判例）。
    pub fn can_transition_to(self, next: ThreadStatus) -> bool {
        use ThreadStatus::*;
        match (self, next) {
            (Open, Active) | (Open, Cancelled) => true,
            (Active, Waiting) | (Active, Completed) | (Active, Failed) | (Active, Cancelled) => true,
            (Waiting, Active) | (Waiting, Failed) | (Waiting, Cancelled) => true,
            _ => false,
        }
    }

    /// 按终局推导目标状态（Blocked ⇒ Waiting 等待用户；其余终局直达）。
    pub fn from_outcome(outcome: &ThreadOutcome) -> ThreadStatus {
        match outcome {
            ThreadOutcome::Completed { .. } => ThreadStatus::Completed,
            ThreadOutcome::Failed { .. } => ThreadStatus::Failed,
            ThreadOutcome::Cancelled => ThreadStatus::Cancelled,
            ThreadOutcome::Blocked { .. } => ThreadStatus::Waiting,
        }
    }
}

/// Thread 记录的最小契约面（持久化字段在 T9 定案；此处只钉原意与状态不变量）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadRecord {
    pub thread_id: String,
    pub project_id: String,
    /// 原始意图（必填——Thread 没有原意就没有恢复基线）。
    pub original_intent: OriginalIntent,
    pub status: ThreadStatus,
    /// 已派发次数（恢复规划的 `attempts` 来源）。
    pub dispatch_count: u32,
    pub updated_at_ms: i64,
}

impl ThreadRecord {
    /// 新建 Thread：`open`、未派发。
    pub fn new(thread_id: &str, project_id: &str, original_intent: OriginalIntent, now_ms: i64) -> Result<Self, ContractError> {
        if thread_id.trim().is_empty() || project_id.trim().is_empty() {
            return Err(ContractError::EmptyField("thread_id/project_id"));
        }
        original_intent.validate()?;
        Ok(ThreadRecord {
            thread_id: thread_id.to_string(),
            project_id: project_id.to_string(),
            original_intent,
            status: ThreadStatus::Open,
            dispatch_count: 0,
            updated_at_ms: now_ms,
        })
    }

    /// 状态迁移：非法迁移 ⇒ fail-closed，记录不动。
    pub fn transition_to(&mut self, next: ThreadStatus, now_ms: i64) -> Result<(), ContractError> {
        if !self.status.can_transition_to(next) {
            return Err(ContractError::IllegalTransition(self.status, next));
        }
        self.status = next;
        self.updated_at_ms = now_ms;
        Ok(())
    }
}

// ── 错误 ────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContractError {
    EmptyField(&'static str),
    DuplicateDispatch(String),
    IntentHashMismatch,
    IntentMismatch,
    ThreadMismatch,
    CorrelationMismatch,
    DispatchMismatch,
    SelfRelay,
    NoReplyReasonMissing,
    NoReplyReasonUnexpected,
    IllegalTransition(ThreadStatus, ThreadStatus),
}

impl std::fmt::Display for ContractError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ContractError::EmptyField(field) => write!(f, "contract: required field empty: {field}"),
            ContractError::DuplicateDispatch(id) => write!(f, "contract: duplicate dispatch: {id}"),
            ContractError::IntentHashMismatch => write!(f, "contract: journal text hash differs from snapshot"),
            ContractError::IntentMismatch => write!(f, "contract: journal text differs from snapshot"),
            ContractError::ThreadMismatch => write!(f, "contract: result thread differs from dispatch"),
            ContractError::CorrelationMismatch => write!(f, "contract: result correlation_id differs from dispatch"),
            ContractError::DispatchMismatch => write!(f, "contract: result dispatch_id differs from dispatch"),
            ContractError::SelfRelay => write!(f, "contract: relay source and target thread are the same"),
            ContractError::NoReplyReasonMissing => {
                write!(f, "contract: no_reply_needed requires a no_reply_reason")
            }
            ContractError::NoReplyReasonUnexpected => {
                write!(f, "contract: requires_reply message must not carry a no_reply_reason")
            }
            ContractError::IllegalTransition(from, to) => {
                write!(f, "contract: illegal thread transition {from:?} -> {to:?}")
            }
        }
    }
}

impl std::error::Error for ContractError {}

#[cfg(test)]
mod tests {
    use super::*;

    /// **ADR-119**：`sha256_hex` 必须**名副其实**——它是真 SHA-256（FIPS 180-4），
    /// 不是 FNV-1a。判据取 FIPS 已知向量（`abc` 的 SHA-256 是标准值），
    /// 一旦有人再换回任何非 SHA-256 摘要，这条立刻红。
    #[test]
    fn sha256_hex_is_really_sha256() {
        assert_eq!(
            sha256_hex("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            "必须是真 SHA-256（64 hex），不是 FNV-1a"
        );
        assert_eq!(sha256_hex("").len(), 64, "SHA-256 十六进制恒为 64 字符");
        // 与 encoding 的同源实现一致（同一个事实只算一处）。
        assert_eq!(sha256_hex("abc"), crate::encoding::sha256_hex(b"abc"));
        // 1 字节差分必须改变摘要（FNV-1a 48 bit 截断下的那类构造在这里不成立）。
        assert_ne!(sha256_hex("aaaaaaaa"), sha256_hex("aaaaaaab"));
    }

    fn intent() -> OriginalIntent {
        OriginalIntent {
            reference: MessageRef {
                session_id: "sess-user-1".into(),
                seq: 7,
                text_sha256: Some(sha256_hex("fix the flaky retry test")),
            },
            text: "fix the flaky retry test".into(),
            captured_at_ms: 1_000,
        }
    }

    fn dispatch() -> DispatchEnvelope {
        DispatchEnvelope {
            dispatch_id: "d-1".into(),
            project_id: "proj-a".into(),
            thread_id: "thread-1".into(),
            correlation_id: "corr-1".into(),
            original_intent: intent(),
            goal: "investigate flaky retry test".into(),
            constraints: vec!["do not change retry budget".into()],
            acceptance: vec!["test passes 10/10".into()],
            issued_by: DispatchIssuer::Coordinator,
            issued_at_ms: 1_100,
        }
    }

    fn completed_result() -> ThreadResult {
        ThreadResult {
            thread_id: "thread-1".into(),
            dispatch_id: "d-1".into(),
            correlation_id: "corr-1".into(),
            produced_by_session: "sess-primary-1".into(),
            outcome: ThreadOutcome::Completed {
                result: "fixed".into(),
                artifacts: vec![],
            },
            finished_at_ms: 2_000,
        }
    }

    /// AC-3 TC-1：派发只带 goal（无原意）⇒ fail-closed。
    #[test]
    fn dispatch_without_original_intent_fails() {
        let mut d = dispatch();
        d.original_intent.text.clear();
        assert_eq!(
            d.validate().expect_err("empty intent"),
            ContractError::EmptyField("text")
        );
    }

    /// AC-3 TC-2：拆解后 Thread 仍能从 journal 回读原意。
    #[test]
    fn resolve_intent_from_journal() {
        let mut journal = MemoryIntentSource::default();
        journal.insert("sess-user-1", 7, "fix the flaky retry test");
        let resolved = resolve_intent(&journal, &intent()).expect("read back");
        assert_eq!(resolved.text, "fix the flaky retry test");
        assert_eq!(resolved.via, IntentSourceKind::Journal);
        assert!(resolved.snapshot_matches);
    }

    /// AC-3 TC-3：journal 被 compact 丢弃 ⇒ 回落快照，诚实标注来源。
    #[test]
    fn resolve_intent_falls_back_to_snapshot() {
        let journal = MemoryIntentSource::default();
        let resolved = resolve_intent(&journal, &intent()).expect("snapshot fallback");
        assert_eq!(resolved.via, IntentSourceKind::SnapshotFallback);
        assert_eq!(resolved.text, "fix the flaky retry test");
    }

    /// AC-3 TC-4：journal 正文被改写（sha 不符）⇒ fail-loud，不静默选边。
    #[test]
    fn resolve_intent_hash_mismatch_fails() {
        let mut journal = MemoryIntentSource::default();
        journal.insert("sess-user-1", 7, "fix the OTHER test");
        assert_eq!(
            resolve_intent(&journal, &intent()).expect_err("hash"),
            ContractError::IntentHashMismatch
        );
    }

    /// 派发去重：同一 dispatch_id 第二次 ⇒ fail-closed。
    #[test]
    fn duplicate_dispatch_rejected() {
        let mut ledger = DispatchLedger::default();
        ledger.record(&dispatch(), "sess-primary-1").expect("first");
        assert_eq!(
            ledger
                .record(&dispatch(), "sess-primary-2")
                .expect_err("duplicate"),
            ContractError::DuplicateDispatch("d-1".into())
        );
    }

    /// 结果回传串线（correlation 不符）⇒ 拒绝。
    #[test]
    fn result_with_wrong_correlation_rejected() {
        let mut result = completed_result();
        result.correlation_id = "corr-OTHER".into();
        assert_eq!(
            accept_result(&dispatch(), &result).expect_err("correlation"),
            ContractError::CorrelationMismatch
        );
    }

    /// 结果回传合法 ⇒ 接受；Thread 终局推导为 Completed。
    #[test]
    fn result_accepted_and_derives_completed() {
        accept_result(&dispatch(), &completed_result()).expect("accept");
        assert_eq!(
            ThreadStatus::from_outcome(&completed_result().outcome),
            ThreadStatus::Completed
        );
    }

    /// 阻塞终局 ⇒ Waiting（非终态），恢复计划为等用户。
    #[test]
    fn blocked_outcome_waits_for_user() {
        let outcome = ThreadOutcome::Blocked {
            reason: "which branch to merge into?".into(),
        };
        assert!(!outcome.is_terminal());
        assert_eq!(ThreadStatus::from_outcome(&outcome), ThreadStatus::Waiting);
        assert_eq!(
            plan_recovery(&outcome, 0),
            RecoveryPlan::WaitForUser {
                question: "which branch to merge into?".into()
            }
        );
    }

    /// 可恢复失败在上限内换新 Session；超限或不可恢复 ⇒ Terminal。
    #[test]
    fn recovery_attempt_budget() {
        let recoverable = ThreadOutcome::Failed {
            reason: "model timeout".into(),
            recoverable: true,
        };
        assert_eq!(plan_recovery(&recoverable, 2), RecoveryPlan::RetryWithNewSession);
        assert_eq!(plan_recovery(&recoverable, 3), RecoveryPlan::Terminal);
        let irreversible = ThreadOutcome::Failed {
            reason: "side effect already applied".into(),
            recoverable: false,
        };
        assert_eq!(plan_recovery(&irreversible, 0), RecoveryPlan::Terminal);
    }

    /// Relay：no_reply_needed 必须带原因；requires_reply 不许带原因；自发自收非法。
    #[test]
    fn relay_no_reply_reason_rules() {
        let base = RelayMessage {
            relay_id: "r-1".into(),
            source_thread: "thread-1".into(),
            target_thread: "thread-2".into(),
            correlation_id: "corr-9".into(),
            message: "done".into(),
            provenance: Provenance {
                source_kind: SourceKind::Thread,
                source_id: "thread-1".into(),
                source_version: None,
                captured_at_ms: 1_500,
            },
            requires_reply: false,
            no_reply_reason: None,
            created_at_ms: 1_500,
        };
        assert_eq!(
            base.validate().expect_err("missing reason"),
            ContractError::NoReplyReasonMissing
        );
        let mut with_reason = base.clone();
        with_reason.no_reply_reason = Some(NoReplyReason::NothingToAdd);
        with_reason.validate().expect("with reason");
        let mut reply_with_reason = with_reason.clone();
        reply_with_reason.requires_reply = true;
        assert_eq!(
            reply_with_reason.validate().expect_err("unexpected reason"),
            ContractError::NoReplyReasonUnexpected
        );
        let mut self_relay = with_reason;
        self_relay.target_thread = "thread-1".into();
        assert_eq!(self_relay.validate().expect_err("self"), ContractError::SelfRelay);
    }

    /// no_reply_needed 原因值取证（文章 entityMap 的 MARKDOWN 实体 key=0）：
    /// 四个取值名与原文逐字一致，且只有 holding_updates 带后续唤醒副作用。
    #[test]
    fn no_reply_reason_values_match_article_and_side_effect() {
        let all = [
            (NoReplyReason::NothingToAdd, "nothing_to_add"),
            (NoReplyReason::NotForMe, "not_for_me"),
            (NoReplyReason::AskedToBeQuiet, "asked_to_be_quiet"),
            (NoReplyReason::HoldingUpdates, "holding_updates"),
        ];
        for (variant, wire) in all {
            let json = serde_json::to_string(&variant).expect("encode reason");
            assert_eq!(json, format!("\"{wire}\""), "serde 名必须与原文取值名一致");
            let back: NoReplyReason = serde_json::from_str(&json).expect("decode reason");
            assert_eq!(back, variant);
        }
        assert!(NoReplyReason::HoldingUpdates.schedules_followup_wake());
        for quiet in [
            NoReplyReason::NothingToAdd,
            NoReplyReason::NotForMe,
            NoReplyReason::AskedToBeQuiet,
        ] {
            assert!(!quiet.schedules_followup_wake(), "{quiet:?} 不应带后续唤醒");
        }
    }

    /// Thread 状态机：每个非终态都有可达终态路径（AGENTS.md §7 出口判例）。
    #[test]
    fn every_non_terminal_state_has_terminal_exit() {
        for start in [
            ThreadStatus::Open,
            ThreadStatus::Active,
            ThreadStatus::Waiting,
        ] {
            let mut reachable = vec![start];
            loop {
                let mut next = Vec::new();
                for state in &reachable {
                    for target in [
                        ThreadStatus::Open,
                        ThreadStatus::Active,
                        ThreadStatus::Waiting,
                        ThreadStatus::Completed,
                        ThreadStatus::Failed,
                        ThreadStatus::Cancelled,
                    ] {
                        if state.can_transition_to(target) && !reachable.contains(&target) {
                            next.push(target);
                        }
                    }
                }
                if next.is_empty() {
                    break;
                }
                reachable.extend(next);
            }
            assert!(
                reachable.iter().any(|s| s.is_terminal()),
                "{start:?} has no terminal exit"
            );
        }
        // 终态不可迁出。
        for terminal in [
            ThreadStatus::Completed,
            ThreadStatus::Failed,
            ThreadStatus::Cancelled,
        ] {
            assert!(terminal.is_terminal());
            assert!(!terminal.can_transition_to(ThreadStatus::Active));
        }
    }

    /// ThreadRecord：open → active → waiting → active → completed 全程合法；
    /// 终态后迁移 fail-closed 且记录不动。
    #[test]
    fn thread_record_transition_flow() {
        let mut record =
            ThreadRecord::new("thread-1", "proj-a", intent(), 1_000).expect("new");
        record.transition_to(ThreadStatus::Active, 1_100).expect("active");
        record.transition_to(ThreadStatus::Waiting, 1_200).expect("waiting");
        record.transition_to(ThreadStatus::Active, 1_300).expect("re-active");
        record.transition_to(ThreadStatus::Completed, 2_000).expect("completed");
        let err = record
            .transition_to(ThreadStatus::Active, 2_100)
            .expect_err("terminal exit");
        assert!(matches!(
            err,
            ContractError::IllegalTransition(ThreadStatus::Completed, ThreadStatus::Active)
        ));
        assert_eq!(record.status, ThreadStatus::Completed);
    }

    /// 校验错误分支逐一钉死：空 session_id、空快照、派发各必填字段与
    /// 验收标准空、ledger 空 session、accept_result 全部错位与空终局正文。
    #[test]
    fn validation_error_branches() {
        let mut bad = intent();
        bad.reference.session_id.clear();
        assert_eq!(
            bad.validate().expect_err("empty session"),
            ContractError::EmptyField("reference.session_id")
        );
        bad = intent();
        bad.text = "   ".into();
        assert_eq!(
            bad.validate().expect_err("blank text"),
            ContractError::EmptyField("text")
        );

        for field in ["dispatch_id", "project_id", "thread_id", "correlation_id", "goal"] {
            let mut d = dispatch();
            match field {
                "dispatch_id" => d.dispatch_id.clear(),
                "project_id" => d.project_id.clear(),
                "thread_id" => d.thread_id.clear(),
                "correlation_id" => d.correlation_id.clear(),
                _ => d.goal = " ".into(),
            }
            assert_eq!(
                d.validate().expect_err(field),
                ContractError::EmptyField(field),
                "field {field}"
            );
        }
        let mut d = dispatch();
        d.acceptance = vec![" ".into()];
        assert_eq!(
            d.validate().expect_err("blank acceptance"),
            ContractError::EmptyField("acceptance")
        );

        let mut ledger = DispatchLedger::default();
        assert_eq!(
            ledger.record(&dispatch(), " ").expect_err("empty session"),
            ContractError::EmptyField("session_id")
        );
        assert!(!ledger.contains("d-1"));

        let mut result = completed_result();
        result.thread_id = "thread-OTHER".into();
        assert_eq!(
            accept_result(&dispatch(), &result).expect_err("thread"),
            ContractError::ThreadMismatch
        );
        let mut result = completed_result();
        result.dispatch_id = "d-OTHER".into();
        assert_eq!(
            accept_result(&dispatch(), &result).expect_err("dispatch"),
            ContractError::DispatchMismatch
        );
        let mut result = completed_result();
        result.produced_by_session = " ".into();
        assert_eq!(
            accept_result(&dispatch(), &result).expect_err("session"),
            ContractError::EmptyField("produced_by_session")
        );
        for (outcome, expected) in [
            (
                ThreadOutcome::Completed {
                    result: " ".into(),
                    artifacts: vec![],
                },
                ContractError::EmptyField("outcome.result"),
            ),
            (
                ThreadOutcome::Blocked { reason: " ".into() },
                ContractError::EmptyField("outcome.reason"),
            ),
            (
                ThreadOutcome::Failed {
                    reason: " ".into(),
                    recoverable: true,
                },
                ContractError::EmptyField("outcome.reason"),
            ),
        ] {
            let mut result = completed_result();
            result.outcome = outcome;
            assert_eq!(
                accept_result(&dispatch(), &result).expect_err("outcome"),
                expected
            );
        }
        // Cancelled 无正文要求 ⇒ 接受。
        let mut result = completed_result();
        result.outcome = ThreadOutcome::Cancelled;
        accept_result(&dispatch(), &result).expect("cancelled ok");
    }

    /// 回读：journal 有行但无 sha（`text_sha256 == None`）且正文与快照
    /// 不符 ⇒ IntentMismatch（sha 校验被跳过后仍靠正文比对 fail-loud）。
    #[test]
    fn resolve_intent_text_mismatch_without_sha_fails() {
        let mut journal = MemoryIntentSource::default();
        journal.insert("sess-user-1", 7, "fix the OTHER test");
        let mut no_sha = intent();
        no_sha.reference.text_sha256 = None;
        assert_eq!(
            resolve_intent(&journal, &no_sha).expect_err("text mismatch"),
            ContractError::IntentMismatch
        );
    }

    /// 恢复规划其余分支：Cancelled ⇒ Terminal；可恢复失败恰在上限前
    /// 一次仍可重试。
    #[test]
    fn plan_recovery_remaining_branches() {
        assert_eq!(
            plan_recovery(&ThreadOutcome::Cancelled, 0),
            RecoveryPlan::Terminal
        );
        let recoverable = ThreadOutcome::Failed {
            reason: "boom".into(),
            recoverable: true,
        };
        assert_eq!(
            plan_recovery(&recoverable, MAX_RECOVERY_ATTEMPTS - 1),
            RecoveryPlan::RetryWithNewSession
        );
        assert_eq!(
            plan_recovery(&recoverable, MAX_RECOVERY_ATTEMPTS),
            RecoveryPlan::Terminal
        );
    }

    /// ThreadRecord 构造校验：空 id ⇒ fail-closed；非法迁移记录不动。
    #[test]
    fn thread_record_construction_guards() {
        assert_eq!(
            ThreadRecord::new(" ", "proj-a", intent(), 1_000).expect_err("empty id"),
            ContractError::EmptyField("thread_id/project_id")
        );
        let mut record = ThreadRecord::new("thread-1", "proj-a", intent(), 1_000).expect("new");
        assert_eq!(
            record
                .transition_to(ThreadStatus::Completed, 1_100)
                .expect_err("open -> completed"),
            ContractError::IllegalTransition(ThreadStatus::Open, ThreadStatus::Completed)
        );
        assert_eq!(record.status, ThreadStatus::Open);
        assert_eq!(record.updated_at_ms, 1_000);
    }

    /// Relay 校验其余分支：各必填字段空 ⇒ 对应 EmptyField。
    #[test]
    fn relay_empty_fields_rejected() {
        fn relay() -> RelayMessage {
            RelayMessage {
                relay_id: "r-1".into(),
                source_thread: "t-1".into(),
                target_thread: "t-2".into(),
                correlation_id: "c-1".into(),
                message: "hi".into(),
                provenance: Provenance {
                    source_kind: SourceKind::Thread,
                    source_id: "t-1".into(),
                    source_version: None,
                    captured_at_ms: 1_500,
                },
                requires_reply: true,
                no_reply_reason: None,
                created_at_ms: 1_500,
            }
        }
        for name in [
            "relay_id",
            "source_thread",
            "target_thread",
            "correlation_id",
            "message",
            "provenance.source_id",
        ] {
            let mut m = relay();
            match name {
                "relay_id" => m.relay_id.clear(),
                "source_thread" => m.source_thread.clear(),
                "target_thread" => m.target_thread.clear(),
                "correlation_id" => m.correlation_id.clear(),
                "message" => m.message = " ".into(),
                _ => m.provenance.source_id.clear(),
            }
            assert_eq!(
                m.validate().expect_err(name),
                ContractError::EmptyField(name),
                "{name}"
            );
        }
    }

    /// ContractError 的全部 Display 文案可渲染（判据：不 panic、含关键标识）。
    #[test]
    fn contract_error_display_covers_all_variants() {
        let errors = [
            ContractError::EmptyField("x"),
            ContractError::DuplicateDispatch("d-9".into()),
            ContractError::IntentHashMismatch,
            ContractError::IntentMismatch,
            ContractError::ThreadMismatch,
            ContractError::CorrelationMismatch,
            ContractError::DispatchMismatch,
            ContractError::SelfRelay,
            ContractError::NoReplyReasonMissing,
            ContractError::NoReplyReasonUnexpected,
            ContractError::IllegalTransition(ThreadStatus::Open, ThreadStatus::Failed),
        ];
        for err in errors {
            let rendered = err.to_string();
            assert!(rendered.starts_with("contract:"), "{err:?} -> {rendered}");
        }
        assert!(ContractError::DuplicateDispatch("d-9".into())
            .to_string()
            .contains("d-9"));
        let _: &dyn std::error::Error = &ContractError::SelfRelay;
    }

    /// 契约结构可序列化往返（持久化层 T9 的前置：字段不丢）。
    #[test]
    fn contract_roundtrip_serde() {
        let d = dispatch();
        let json = serde_json::to_string(&d).expect("encode");
        assert_eq!(serde_json::from_str::<DispatchEnvelope>(&json).expect("decode"), d);
        let r = RelayMessage {
            relay_id: "r-1".into(),
            source_thread: "t-1".into(),
            target_thread: "t-2".into(),
            correlation_id: "c-1".into(),
            message: "hi".into(),
            provenance: Provenance {
                source_kind: SourceKind::UserMessage,
                source_id: "sess-user-1:7".into(),
                source_version: Some("v3".into()),
                captured_at_ms: 1_500,
            },
            requires_reply: true,
            no_reply_reason: None,
            created_at_ms: 1_500,
        };
        let json = serde_json::to_string(&r).expect("encode relay");
        assert_eq!(serde_json::from_str::<RelayMessage>(&json).expect("decode relay"), r);
    }
}

/// 内存版 [`IntentSource`]（测试用；生产实现读 SessionStore journal）。
#[derive(Default)]
pub struct MemoryIntentSource {
    rows: BTreeMap<(String, u64), String>,
}

impl MemoryIntentSource {
    pub fn insert(&mut self, session_id: &str, seq: u64, text: &str) {
        self.rows.insert((session_id.to_string(), seq), text.to_string());
    }
}

impl IntentSource for MemoryIntentSource {
    fn read_message(&self, reference: &MessageRef) -> Option<String> {
        self.rows
            .get(&(reference.session_id.clone(), reference.seq))
            .cloned()
    }
}
