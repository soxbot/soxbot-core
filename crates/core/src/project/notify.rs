//! #229 T6：通知分类 + 在场三态 + 汇报策略（ADR-108）。
//!
//! 对应文章《Claude Project: Harness 设计的巅峰》的「什么信息值得向人汇报」与
//! 「用户是否在场」两节：**默认静默**，只有三类信息主动汇报；用户在场三态决定
//! 立即汇报还是暂存待汇报（hold）；暂存之后用三种 Wake 之一重新唤醒 Coordinator。
//!
//! 与 [`crate::project::wake`] 的分工：`wake` 定「Wake 记录怎么去重 / 预算 / 到期」，
//! 本模块定「该不该汇报、汇报哪一类、要不要先攒着、攒着等哪种 Wake」。
//! 纯判定：不做 I/O、不落盘、不实际发通知（UI 面在 T10）。

use crate::project::model::{NoReplyReason, RecoveryPlan, ThreadOutcome, WakeKind, plan_recovery};
use crate::project::turn::WaitCondition;
use serde::{Deserialize, Serialize};

// ── 阈值（ADR-103 §6 要求 T6 重新裁定）────────────────────────────────────────

/// Active Conversation 窗口：最近一次用户发言距今 ≤ 1 分钟（文章记录值）。
pub const ACTIVE_CONVERSATION_WINDOW_MS: i64 = 60_000;

/// Away 阈值：最近一次用户发言距今 > 30 分钟（文章记录值）。
pub const AWAY_AFTER_MS: i64 = 30 * 60_000;

/// Time Limit Wake 的最小等待：至少 10 分钟（文章原文「至少等待 10 分钟后唤醒」）。
pub const MIN_TIME_LIMIT_WAKE_MS: i64 = 10 * 60_000;

/// 在场阈值集合。
///
/// ADR-103 §6 写明「通知阈值（1 分钟 / 30 分钟）在 T6 重新裁定」。裁定结果：
/// **采纳文章记录值为默认值**，但收进一个可注入的结构体——阈值是策略而非事实，
/// 调用方（配置 / 测试）可改写；`Default` 即文章记录值。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotificationThresholds {
    /// 距今 ≤ 该值 ⇒ 用户正在对话中。
    pub active_conversation_ms: i64,
    /// 距今 > 该值 ⇒ 用户已离开。
    pub away_after_ms: i64,
    /// Time Limit Wake 的最小等待（`hold_earliest_due` 的下限来源）。
    pub min_time_limit_wake_ms: i64,
}

impl Default for NotificationThresholds {
    fn default() -> Self {
        Self {
            active_conversation_ms: ACTIVE_CONVERSATION_WINDOW_MS,
            away_after_ms: AWAY_AFTER_MS,
            min_time_limit_wake_ms: MIN_TIME_LIMIT_WAKE_MS,
        }
    }
}

impl NotificationThresholds {
    /// 校验：三个阈值必须为正，且 Active 窗口不得长于 Away 阈值（否则三态区间重叠）。
    pub fn validate(&self) -> Result<(), NotifyError> {
        if self.active_conversation_ms <= 0
            || self.away_after_ms <= 0
            || self.min_time_limit_wake_ms <= 0
        {
            return Err(NotifyError::InvalidThresholds);
        }
        if self.active_conversation_ms > self.away_after_ms {
            return Err(NotifyError::ThresholdsOverlap);
        }
        Ok(())
    }
}

// ── 通知分类 ────────────────────────────────────────────────────────────────

/// 值得主动汇报的三类信息（文章 §2 原文封闭集：**只有**这三类）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationKind {
    /// Thread 必须得到用户的帮助才能继续。
    NeedsYou,
    /// Thread 完成了用户要求的工作。
    Finished,
    /// Thread 失败，并且 Coordinator 无法使其恢复工作。
    Failed,
}

impl NotificationKind {
    /// wire 名（与 `serde` 的 `snake_case` 一致，供诊断行使用）。
    pub fn wire_name(self) -> &'static str {
        match self {
            NotificationKind::NeedsYou => "needs_you",
            NotificationKind::Finished => "finished",
            NotificationKind::Failed => "failed",
        }
    }
}

/// Thread 上报给 Coordinator 的一件事（文章 §5 的八条过滤规则的输入）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThreadReport {
    /// 普通进展（§5 规则 1 ⇒ 保持沉默）。
    Progress,
    /// 声明已开始工作（§5 规则 2 ⇒ 跳过）。
    Started,
    /// 一条消息同时包含进展与用户必须执行的动作（§5 规则 3 ⇒ 只汇报动作部分）。
    ProgressWithAction { action: String },
    /// 进入等待（T4 的 [`WaitCondition`]）：**只有等用户**才算 Needs you（§4）。
    Waiting { condition: WaitCondition },
    /// 结果回传（T3 的 [`ThreadOutcome`] + 已尝试次数）。
    /// 失败是否值得汇报由 [`plan_recovery`] 判定（还能恢复 ⇒ 先自行解决，§4）。
    Outcome { outcome: ThreadOutcome, attempts: u32 },
    /// 无法恢复且用户也无解（§5 规则 7 ⇒ 汇报但明示无需行动）。
    Unrecoverable { reason: String },
}

/// 一条待汇报的载荷（分类产物）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub kind: NotificationKind,
    /// 用户是否需要采取行动（§5 规则 7 的「无需行动」为 `false`）。
    pub action_required: bool,
    /// 交付物引用（§5 规则 6：走 `attached_outputs` 携带，不从正文重复）。
    pub artifacts: Vec<String>,
}

/// 不值得汇报的原因（每条都对应文章里的一条过滤规则）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SilentReason {
    /// §5 规则 1：Thread 返回普通进展。
    ProgressOnly,
    /// §5 规则 2：Thread 表示已经开始工作。
    AlreadyStarted,
    /// §4：Thread 在等待 Wake / Relay——让它重新运转是 Coordinator 的职责，不是 Needs you。
    SelfHealing,
    /// §4：失败但还能恢复（重试预算未耗尽）⇒ Coordinator 先自行重试。
    Recoverable,
    /// 裁定：用户取消的 Thread 不汇报（文章未提；取消是用户自己的动作）。
    Cancelled,
    /// §5 规则 4：用户正在目标 Thread 中工作 ⇒ 不在 Project Chat 重复汇报。
    UserInThread,
    /// §5 规则 8：同一结果已经汇报过 ⇒ 不重复汇报。
    AlreadyReported,
}

/// 分类的中间结果：要么不值得汇报（带原因），要么得到一条载荷。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Classification {
    Silent(SilentReason),
    Report(Report),
}

/// 分类：把一条 Thread 上报机械映射成三类之一；`None` = 不值得汇报（默认静默）。
pub fn classify(report: &ThreadReport) -> Result<Option<Report>, NotifyError> {
    match classify_inner(report)? {
        Classification::Silent(_) => Ok(None),
        Classification::Report(report) => Ok(Some(report)),
    }
}

fn classify_inner(report: &ThreadReport) -> Result<Classification, NotifyError> {
    Ok(match report {
        ThreadReport::Progress => Classification::Silent(SilentReason::ProgressOnly),
        ThreadReport::Started => Classification::Silent(SilentReason::AlreadyStarted),
        ThreadReport::ProgressWithAction { action } => {
            if action.trim().is_empty() {
                return Err(NotifyError::EmptyField("action"));
            }
            // §5 规则 3：混合消息只汇报用户必须执行的部分 ⇒ Needs you。
            Classification::Report(Report {
                kind: NotificationKind::NeedsYou,
                action_required: true,
                artifacts: Vec::new(),
            })
        }
        ThreadReport::Waiting { condition } => match condition {
            WaitCondition::User { question } => {
                if question.trim().is_empty() {
                    return Err(NotifyError::EmptyField("question"));
                }
                Classification::Report(Report {
                    kind: NotificationKind::NeedsYou,
                    action_required: true,
                    artifacts: Vec::new(),
                })
            }
            // 等待 Wake / 等待 Relay：Coordinator 自己让它重新运转（§4），不是 Needs you。
            WaitCondition::Wake(_) | WaitCondition::Relay { .. } => {
                Classification::Silent(SilentReason::SelfHealing)
            }
        },
        ThreadReport::Unrecoverable { reason } => {
            if reason.trim().is_empty() {
                return Err(NotifyError::EmptyField("reason"));
            }
            // §5 规则 7：无法恢复且用户也无解 ⇒ 告知，但明示无需行动。
            Classification::Report(Report {
                kind: NotificationKind::Failed,
                action_required: false,
                artifacts: Vec::new(),
            })
        }
        ThreadReport::Outcome { outcome, attempts } => classify_outcome(outcome, *attempts),
    })
}

/// Thread 终局 → 分类。`Failed` 的判据复用 T3 的 [`plan_recovery`]（单一真相源：
/// 「能不能恢复」只有一处算）。
fn classify_outcome(outcome: &ThreadOutcome, attempts: u32) -> Classification {
    match outcome {
        ThreadOutcome::Completed { artifacts, .. } => Classification::Report(Report {
            kind: NotificationKind::Finished,
            action_required: false,
            artifacts: artifacts.clone(),
        }),
        ThreadOutcome::Blocked { .. } => Classification::Report(Report {
            kind: NotificationKind::NeedsYou,
            action_required: true,
            artifacts: Vec::new(),
        }),
        ThreadOutcome::Failed { .. } => {
            if plan_recovery(outcome, attempts) == RecoveryPlan::Terminal {
                Classification::Report(Report {
                    kind: NotificationKind::Failed,
                    action_required: true,
                    artifacts: Vec::new(),
                })
            } else {
                Classification::Silent(SilentReason::Recoverable)
            }
        }
        ThreadOutcome::Cancelled => Classification::Silent(SilentReason::Cancelled),
    }
}

// ── 在场三态 ────────────────────────────────────────────────────────────────

/// 用户在场三态（文章 §6）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Presence {
    /// 最近 1 分钟内在项目主会话发过言。
    ActiveConversation,
    /// 未达到离开条件。
    Present,
    /// 最近一次发言距今超过 30 分钟。
    Away,
}

/// 按「最近一次用户发言时刻」判定在场三态。
///
/// 边界：`elapsed <= active_conversation_ms` ⇒ ActiveConversation；
/// `elapsed > away_after_ms` ⇒ Away（文章原文「超过 30 分钟」是严格大于）；
/// 其余 ⇒ Present。
///
/// 裁定（文章未提）：**没有发言记录**（`None`）⇒ `Present`。「Away」表示「离开」，
/// 不等于「从没说过话」；把无记录判成 Away 会让首个会话的通知全部被暂缓。
///
/// 裁定（文章未提）：**未来时间戳**（`last > now`，时钟回拨 / 跨机时钟差）
/// ⇒ `elapsed` 为负 ⇒ 落在 `<= active_conversation_ms` ⇒ `ActiveConversation`
/// （最保守的一档：宁可当用户正在对话、少打断）。不 panic、不报错。
pub fn classify_presence(
    last_user_message_ms: Option<i64>,
    now_ms: i64,
    thresholds: &NotificationThresholds,
) -> Presence {
    let Some(last) = last_user_message_ms else {
        return Presence::Present;
    };
    let elapsed = now_ms.saturating_sub(last);
    if elapsed > thresholds.away_after_ms {
        Presence::Away
    } else if elapsed <= thresholds.active_conversation_ms {
        Presence::ActiveConversation
    } else {
        Presence::Present
    }
}

// ── 汇报策略 ────────────────────────────────────────────────────────────────

/// 为什么先攒着不报。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldCause {
    /// 用户已离开（§6 Away）⇒ 暂缓所有更新，**包括**需要用户介入的阻塞。
    UserAway,
    /// 用户正在交流（§6 Active Conversation）⇒ 等用户停止连续发言（Quiet Wake 的理由）。
    ConversationActive,
    /// 已有待汇报项（§6 Present + 多任务）⇒ 等这批收敛，用 Time Limit 兜底防无限推迟。
    BatchPending,
}

/// 汇报决策（AC-6：每个决策都可解释——见 [`ReportDecision::reason_code`]）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportDecision {
    /// 不汇报。
    Silent(SilentReason),
    /// 立即汇报。
    Report(Report),
    /// 暂存待汇报：由 `wake` 重新唤醒 Coordinator 后合并汇报。
    Hold {
        report: Report,
        wake: WakeKind,
        cause: HoldCause,
        /// Quiet Wake 的基线（用户最后一次发言的时刻）。
        ///
        /// `WakeKind::Quiet` 必须带它（`WakeRecord::new` 的 `QuietWithoutBaseline`
        /// 守卫）；`None` ⇒ 调用方用 [`hold_wake_params`] 回退到 TimeLimit。
        quiet_since_ms: Option<i64>,
    },
}

impl ReportDecision {
    /// 机器可读理由码（最小诊断面，供 TUI 诊断行 / 日志使用）。
    pub fn reason_code(&self) -> &'static str {
        match self {
            ReportDecision::Silent(SilentReason::ProgressOnly) => "silent.progress",
            ReportDecision::Silent(SilentReason::AlreadyStarted) => "silent.started",
            ReportDecision::Silent(SilentReason::SelfHealing) => "silent.self_healing",
            ReportDecision::Silent(SilentReason::Recoverable) => "silent.recoverable",
            ReportDecision::Silent(SilentReason::Cancelled) => "silent.cancelled",
            ReportDecision::Silent(SilentReason::UserInThread) => "silent.user_in_thread",
            ReportDecision::Silent(SilentReason::AlreadyReported) => "silent.already_reported",
            ReportDecision::Report(Report {
                kind: NotificationKind::NeedsYou,
                ..
            }) => "report.needs_you",
            ReportDecision::Report(Report {
                kind: NotificationKind::Finished,
                ..
            }) => "report.finished",
            ReportDecision::Report(Report {
                kind: NotificationKind::Failed,
                ..
            }) => "report.failed",
            ReportDecision::Hold {
                cause: HoldCause::UserAway,
                ..
            } => "hold.away",
            ReportDecision::Hold {
                cause: HoldCause::ConversationActive,
                ..
            } => "hold.active_conversation",
            ReportDecision::Hold {
                cause: HoldCause::BatchPending,
                ..
            } => "hold.batch",
        }
    }
}

/// 决策上下文：在场三态 + 「用户是不是正在这个 Thread 里」 + 待汇报队列长度。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportContext {
    pub presence: Presence,
    /// 本条汇报所属 Thread（§5 规则 4 的比对键）。
    pub thread_id: String,
    /// 用户当前正在其中工作的 Thread；`None` = 不在任何 Thread 里。
    pub user_active_thread: Option<String>,
    /// 除本条之外已排队待汇报的条数（`>= 1` ⇒ 多任务场景）。
    pub pending: u32,
    /// 用户最后一次发言的时刻（Quiet Wake 的基线）。
    ///
    /// `WakeRecord::new` 要求 `WakeKind::Quiet` 必须带 `quiet_since_ms`
    /// （`wake.rs` 的 `QuietWithoutBaseline`）；这个值就是它。
    /// `None` = 没有发言记录 ⇒ 无法构造 Quiet Wake（调用方应回退到 TimeLimit）。
    pub quiet_since_ms: Option<i64>,
}

/// 已汇报台账：防「多项结果已经汇报过 ⇒ 不重复汇报」（§5 规则 8）。
#[derive(Debug, Default, Clone)]
pub struct ReportLedger {
    reported: Vec<(String, NotificationKind)>,
}

impl ReportLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// 这一 Thread 的这一类结果是否已经汇报过。
    pub fn contains(&self, thread_id: &str, kind: NotificationKind) -> bool {
        self.reported
            .iter()
            .any(|(id, k)| id == thread_id && *k == kind)
    }

    /// 记账一次汇报。返回 `true` = 首次记账；`false` = 已存在（幂等）或 `thread_id` 为空。
    pub fn record(&mut self, thread_id: &str, kind: NotificationKind) -> bool {
        if thread_id.trim().is_empty() || self.contains(thread_id, kind) {
            return false;
        }
        self.reported.push((thread_id.to_string(), kind));
        true
    }
}

/// 汇报决策：分类 → 去重/在场过滤 → 在场三态与队列长度决定立即还是暂存。
pub fn decide(
    report: &ThreadReport,
    ctx: &ReportContext,
    ledger: &ReportLedger,
) -> Result<ReportDecision, NotifyError> {
    if ctx.thread_id.trim().is_empty() {
        return Err(NotifyError::EmptyField("thread_id"));
    }
    let payload = match classify_inner(report)? {
        Classification::Silent(reason) => return Ok(ReportDecision::Silent(reason)),
        Classification::Report(payload) => payload,
    };
    // §5 规则 8：同一 Thread 的同一类结果报过就不再报。
    if ledger.contains(&ctx.thread_id, payload.kind) {
        return Ok(ReportDecision::Silent(SilentReason::AlreadyReported));
    }
    // §5 规则 4：用户正在目标 Thread 中工作 ⇒ 不在 Project Chat 重复汇报。
    if ctx.user_active_thread.as_deref() == Some(ctx.thread_id.as_str()) {
        return Ok(ReportDecision::Silent(SilentReason::UserInThread));
    }
    let cause = match ctx.presence {
        // §6 Away：暂缓所有更新，包括需要用户介入的阻塞。
        Presence::Away => Some(HoldCause::UserAway),
        // 裁定 🔍：文章对 Active Conversation 只说「避免插入普通进展」；这里进一步
        // 让三类也等 Quiet Wake——理由与 Quiet Wake 的原文一致（避免打断正在交流的用户）。
        Presence::ActiveConversation => Some(HoldCause::ConversationActive),
        // §6 Present：单任务及时汇报；多任务等这批收敛（Time Limit 兜底）。
        Presence::Present if ctx.pending > 0 => Some(HoldCause::BatchPending),
        Presence::Present => None,
    };
    Ok(match cause {
        Some(cause) => ReportDecision::Hold {
            report: payload,
            wake: hold_wake_for(ctx.presence),
            cause,
            // Quiet Wake 的基线（`WakeRecord::new` 要 `quiet_since_ms`）；
            // 无发言记录 ⇒ `None`（调用方用 `hold_wake_params` 回退到 TimeLimit）。
            quiet_since_ms: ctx.quiet_since_ms,
        },
        None => ReportDecision::Report(payload),
    })
}

/// 在场三态 → 三种 Wake（文章 F8 的三个理由与三态一一对应）。
pub fn hold_wake_for(presence: Presence) -> WakeKind {
    match presence {
        // 用户离开期间集中汇报，避免用户回来之后收到大量零散通知。
        Presence::Away => WakeKind::CatchUp,
        // 等用户停止连续发言，避免打断正在交流的用户。
        Presence::ActiveConversation => WakeKind::Quiet,
        // 至少等待 10 分钟，避免因等待其他 Thread 而无限推迟汇报。
        Presence::Present => WakeKind::TimeLimit,
    }
}

/// 暂存待汇报的 Wake 参数（可直接交给 `WakeRecord::new`）。
///
/// **为什么要这个函数**：`WakeRecord::new` 要求 `WakeKind::Quiet` 必须带
/// `quiet_since_ms`（否则 `QuietWithoutBaseline`）。若调用方自己再算一次「用户最后
/// 发言时刻」，就是同一事实两处计算。本函数把「Hold → Wake 参数」的映射收在一处：
///
/// - `WakeKind::Quiet` 且 `quiet_since_ms` 有值 ⇒ 原样给 Quiet + 基线；
/// - `WakeKind::Quiet` 但**没有**基线（无发言记录）⇒ 回退到 `WakeKind::TimeLimit`
///   （时间下限是 TimeLimit 的性质，由 [`hold_earliest_due`] 给）。
pub fn hold_wake_params(
    wake: WakeKind,
    quiet_since_ms: Option<i64>,
) -> (WakeKind, Option<i64>) {
    match (wake, quiet_since_ms) {
        (WakeKind::Quiet, Some(since)) => (WakeKind::Quiet, Some(since)),
        // 没有基线就不能造 Quiet Wake（WakeRecord::new 会拒）⇒ 回退 TimeLimit。
        (WakeKind::Quiet, None) => (WakeKind::TimeLimit, None),
        (other, since) => (other, since),
    }
}

/// 暂存待汇报的**最早**到期时刻（`None` = 事件驱动，没有时间下限）。
///
/// Time Limit Wake 有「至少 10 分钟」的原文下限；Quiet / Catch-up 是事件驱动
/// （用户停止发言 / 用户回来），本函数不下时间界。T4 要求等待必须带 deadline，
/// 因此等待守卫上限仍由调用方给（本函数只给下限）。
pub fn hold_earliest_due(
    presence: Presence,
    now_ms: i64,
    thresholds: &NotificationThresholds,
) -> Option<i64> {
    match hold_wake_for(presence) {
        WakeKind::TimeLimit => Some(now_ms.saturating_add(thresholds.min_time_limit_wake_ms)),
        WakeKind::Quiet | WakeKind::CatchUp => None,
    }
}

/// **#231 W2（AC-2）**：把 `ReportDecision::Hold` 落成可直接入库的 `WakeRecord`。
///
/// 这是「判定 → 真行为」的接缝：`decide` 返回 `Hold{wake, quiet_since_ms}` 只是**打算**
/// 暂存汇报；没有人把它变成 `WakeRecord` 之前，等待就悬在半空（T5 的
/// `WakeRegistry` 里没有这一条 ⇒ 到期不会有人被唤醒）。
///
/// 三条语义（都收在这里，调用方不重算）：
///
/// 1. **Quiet 需要基线**：`hold_wake_params` 决定「给 Quiet + 基线」还是「回退 TimeLimit」；
/// 2. **到期时刻**：TimeLimit 有原文下限（`MIN_TIME_LIMIT_WAKE_MS`），取
///    `now_ms + 下限`；Quiet / CatchUp 是事件驱动 ⇒ 用一个最短可观测到期（`now_ms + 1`），
///    否则 `WakeRecord::new` 会以 `DueInPast` 拒掉（`due <= created` 即拒）；
/// 3. **`max_fires` 恒为 1**：这三类 Wake 都是「一次性提醒」（T5 的预算语义：超出即过期，
///    不得无限唤醒）。
///
/// 返回 `Err(decision)` 的情形：`decision` 不是 `Hold`（调用方传错了）——用 `Result`
/// 而不是 panic，因为这是跨模块接缝（判错代价是可恢复的调用错误）。
pub fn hold_wake_record(
    decision: &ReportDecision,
    wake_id: &str,
    thread_id: &str,
    now_ms: i64,
    thresholds: &NotificationThresholds,
) -> Result<crate::project::wake::WakeRecord, NotifyError> {
    let ReportDecision::Hold {
        wake,
        quiet_since_ms,
        ..
    } = decision
    else {
        return Err(NotifyError::EmptyField("Hold decision"));
    };
    let (kind, since) = hold_wake_params(*wake, *quiet_since_ms);
    let due_ms = match kind {
        crate::project::model::WakeKind::TimeLimit => {
            now_ms.saturating_add(thresholds.min_time_limit_wake_ms)
        }
        // 事件驱动：没有原文时间下限，但 WakeRecord 要求 due > created ⇒ 取 +1ms。
        _ => now_ms.saturating_add(1),
    };
    crate::project::wake::WakeRecord::new(
        wake_id,
        thread_id,
        kind,
        due_ms,
        now_ms,
        since,
        1,
    )
    .map_err(|_| NotifyError::InvalidThresholds)
}

// ── `no_reply_needed` 的细分：暂存待汇报 ────────────────────────────────────

/// `no_reply_needed` 之后干什么。
///
/// ADR-105 §5 说 `TurnOutcome::Completed { requires_followup }` 可按原因值细分，
/// 这里落成机械判据：只有 `holding_updates` 需要后续唤醒（文章明述的唯一副作用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoReplyDisposition {
    /// 无后续（`nothing_to_add` / `not_for_me` / `asked_to_be_quiet`）。
    Done,
    /// 暂存待汇报：按在场三态选一种 Wake 重新唤醒 Coordinator。
    Holding { wake: WakeKind },
}

impl NoReplyDisposition {
    /// 是否需要后续唤醒。与 [`NoReplyReason::schedules_followup_wake`] 必须恒等
    /// （同一条事实的两个计算点，见 `no_reply_followup_truth_has_single_answer`）。
    pub fn requires_wake(self) -> bool {
        matches!(self, NoReplyDisposition::Holding { .. })
    }
}

/// 按原因值与在场三态决定 `no_reply_needed` 的后续处置。
pub fn no_reply_disposition(reason: NoReplyReason, presence: Presence) -> NoReplyDisposition {
    if reason.schedules_followup_wake() {
        NoReplyDisposition::Holding {
            wake: hold_wake_for(presence),
        }
    } else {
        NoReplyDisposition::Done
    }
}

/// 把 `no_reply_needed` 落成 T4 的 Turn 终局（ADR-105 §5 明说「按原因值细分留给 T6」）。
///
/// `requires_followup == true` 当且仅当 `holding_updates`——「暂存待汇报」与「无话可说」
/// 在 Turn 层由此分开：前者要重新唤醒 Coordinator 汇总，后者就此收口。
pub fn completed_for_no_reply(
    result: &str,
    artifacts: Vec<String>,
    reason: NoReplyReason,
) -> crate::project::turn::TurnOutcome {
    crate::project::turn::TurnOutcome::Completed {
        result: result.to_string(),
        artifacts,
        requires_followup: reason.schedules_followup_wake(),
    }
}

// ── 错误 ────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotifyError {
    EmptyField(&'static str),
    InvalidThresholds,
    ThresholdsOverlap,
}

impl std::fmt::Display for NotifyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NotifyError::EmptyField(field) => write!(f, "notify: required field empty: {field}"),
            NotifyError::InvalidThresholds => {
                write!(f, "notify: thresholds must be positive")
            }
            NotifyError::ThresholdsOverlap => {
                write!(f, "notify: active window must not exceed away threshold")
            }
        }
    }
}

impl std::error::Error for NotifyError {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::model::MAX_RECOVERY_ATTEMPTS;

    fn ctx(presence: Presence) -> ReportContext {
        ReportContext {
            presence,
            thread_id: "thread-1".into(),
            user_active_thread: None,
            pending: 0,
            quiet_since_ms: None,
        }
    }

    fn completed() -> ThreadReport {
        ThreadReport::Outcome {
            outcome: ThreadOutcome::Completed {
                result: "done".into(),
                artifacts: vec!["out/pr.diff".into()],
            },
            attempts: 0,
        }
    }

    fn failed(recoverable: bool, attempts: u32) -> ThreadReport {
        ThreadReport::Outcome {
            outcome: ThreadOutcome::Failed {
                reason: "ci red".into(),
                recoverable,
            },
            attempts,
        }
    }

    /// 三类是封闭集，wire 名与文章一致（needs_you / finished / failed）。
    #[test]
    fn notification_kinds_are_three_with_stable_wire_names() {
        let all = [
            (NotificationKind::NeedsYou, "needs_you"),
            (NotificationKind::Finished, "finished"),
            (NotificationKind::Failed, "failed"),
        ];
        for (kind, wire) in all {
            assert_eq!(kind.wire_name(), wire);
            let json = serde_json::to_string(&kind).expect("encode kind");
            assert_eq!(json, format!("\"{wire}\""));
            let back: NotificationKind = serde_json::from_str(&json).expect("decode kind");
            assert_eq!(back, kind);
        }
    }

    /// 默认静默：普通进展 / 已开始 / 取消 / 可恢复失败 ⇒ 都不汇报。
    #[test]
    fn default_is_silence_for_progress_started_cancel_and_recoverable() {
        assert_eq!(classify(&ThreadReport::Progress).expect("classify"), None);
        assert_eq!(classify(&ThreadReport::Started).expect("classify"), None);
        assert_eq!(
            classify(&ThreadReport::Outcome {
                outcome: ThreadOutcome::Cancelled,
                attempts: 0,
            })
            .expect("classify"),
            None
        );
        // 可恢复且预算未耗尽 ⇒ Coordinator 先自行重试（§4），不打扰用户。
        assert_eq!(
            classify(&failed(true, MAX_RECOVERY_ATTEMPTS - 1)).expect("classify"),
            None
        );
    }

    /// 三类各自的机械来源：完成 / 阻塞 / 恢复预算耗尽的失败。
    #[test]
    fn classify_maps_three_kinds() {
        let finished = classify(&completed()).expect("classify").expect("Finished");
        assert_eq!(finished.kind, NotificationKind::Finished);
        assert!(!finished.action_required);
        assert_eq!(finished.artifacts, vec!["out/pr.diff".to_string()]);

        let blocked = classify(&ThreadReport::Outcome {
            outcome: ThreadOutcome::Blocked {
                reason: "which branch?".into(),
            },
            attempts: 0,
        })
        .expect("classify")
        .expect("NeedsYou");
        assert_eq!(blocked.kind, NotificationKind::NeedsYou);
        assert!(blocked.action_required);

        // 不可恢复 ⇒ plan_recovery == Terminal ⇒ Failed。
        let hard = classify(&failed(false, 0)).expect("classify").expect("Failed");
        assert_eq!(hard.kind, NotificationKind::Failed);
        assert!(hard.action_required);

        // 可恢复但重试预算已耗尽 ⇒ Terminal ⇒ Failed。
        let exhausted = classify(&failed(true, MAX_RECOVERY_ATTEMPTS))
            .expect("classify")
            .expect("Failed");
        assert_eq!(exhausted.kind, NotificationKind::Failed);
    }

    /// 只有「等用户」才算 Needs you；等 Wake / Relay 是 Coordinator 自己的职责（§4）。
    #[test]
    fn waiting_only_needs_user_counts_as_needs_you() {
        let by_user = classify(&ThreadReport::Waiting {
            condition: WaitCondition::User {
                question: "approve?".into(),
            },
        })
        .expect("classify")
        .expect("NeedsYou");
        assert_eq!(by_user.kind, NotificationKind::NeedsYou);

        assert_eq!(
            classify(&ThreadReport::Waiting {
                condition: WaitCondition::Wake(WakeKind::TimeLimit),
            })
            .expect("classify"),
            None
        );
        assert_eq!(
            classify(&ThreadReport::Waiting {
                condition: WaitCondition::Relay {
                    correlation_id: "corr-1".into(),
                },
            })
            .expect("classify"),
            None
        );
    }

    /// §5 规则 3 与 7：混合消息只报必做部分；无法恢复且用户也无解 ⇒ 无需行动。
    #[test]
    fn mixed_message_and_unrecoverable_shapes() {
        let mixed = classify(&ThreadReport::ProgressWithAction {
            action: "run the migration".into(),
        })
        .expect("classify")
        .expect("NeedsYou");
        assert_eq!(mixed.kind, NotificationKind::NeedsYou);
        assert!(mixed.action_required);

        let unrecoverable = classify(&ThreadReport::Unrecoverable {
            reason: "upstream deleted".into(),
        })
        .expect("classify")
        .expect("Failed");
        assert_eq!(unrecoverable.kind, NotificationKind::Failed);
        assert!(!unrecoverable.action_required, "§5 规则 7：明示无需行动");
    }

    /// 分类的空字段一律 fail-closed。
    #[test]
    fn classification_rejects_empty_fields() {
        assert_eq!(
            classify(&ThreadReport::ProgressWithAction {
                action: " ".into()
            })
            .expect_err("empty action"),
            NotifyError::EmptyField("action")
        );
        assert_eq!(
            classify(&ThreadReport::Waiting {
                condition: WaitCondition::User { question: " ".into() },
            })
            .expect_err("empty question"),
            NotifyError::EmptyField("question")
        );
        assert_eq!(
            classify(&ThreadReport::Unrecoverable { reason: " ".into() }).expect_err("empty reason"),
            NotifyError::EmptyField("reason")
        );
    }

    /// 在场三态边界：≤1 分钟 Active；>30 分钟 Away；其余 Present；无记录 ⇒ Present。
    #[test]
    fn presence_three_states_and_boundaries() {
        let th = NotificationThresholds::default();
        let now = 10_000_000;
        assert_eq!(
            classify_presence(None, now, &th),
            Presence::Present,
            "无发言记录不判 Away"
        );
        assert_eq!(
            classify_presence(Some(now), now, &th),
            Presence::ActiveConversation
        );
        assert_eq!(
            classify_presence(Some(now - th.active_conversation_ms), now, &th),
            Presence::ActiveConversation,
            "边界含等号：1 分钟整仍算在场对话"
        );
        assert_eq!(
            classify_presence(Some(now - th.active_conversation_ms - 1), now, &th),
            Presence::Present
        );
        assert_eq!(
            classify_presence(Some(now - th.away_after_ms), now, &th),
            Presence::Present,
            "边界不含等号：正好 30 分钟还没「超过」"
        );
        assert_eq!(
            classify_presence(Some(now - th.away_after_ms - 1), now, &th),
            Presence::Away
        );
        // 裁定：未来时间戳（时钟回拨）⇒ 负 elapsed ⇒ ActiveConversation（最保守）。
        // 注：这条断言是语义裁定，不是覆盖（任何负值都落 Active，不具区分力）。
        assert_eq!(
            classify_presence(Some(now + 5_000), now, &th),
            Presence::ActiveConversation
        );
    }

    /// 阈值校验：非正数 / 窗口重叠 ⇒ 拒绝。
    #[test]
    fn thresholds_validation() {
        NotificationThresholds::default().validate().expect("defaults ok");
        assert_eq!(
            NotificationThresholds {
                active_conversation_ms: 0,
                ..Default::default()
            }
            .validate()
            .expect_err("zero"),
            NotifyError::InvalidThresholds
        );
        assert_eq!(
            NotificationThresholds {
                away_after_ms: 0,
                ..Default::default()
            }
            .validate()
            .expect_err("zero away"),
            NotifyError::InvalidThresholds
        );
        assert_eq!(
            NotificationThresholds {
                min_time_limit_wake_ms: 0,
                ..Default::default()
            }
            .validate()
            .expect_err("zero wake"),
            NotifyError::InvalidThresholds
        );
        assert_eq!(
            NotificationThresholds {
                active_conversation_ms: 2_000_000,
                away_after_ms: 1_000_000,
                ..Default::default()
            }
            .validate()
            .expect_err("overlap"),
            NotifyError::ThresholdsOverlap
        );
    }

    /// Away ⇒ 暂缓所有更新，**包括** Needs you，并挂 Catch-up Wake。
    #[test]
    fn away_holds_everything_including_needs_you() {
        let ledger = ReportLedger::new();
        let decision = decide(
            &ThreadReport::Outcome {
                outcome: ThreadOutcome::Blocked {
                    reason: "need approval".into(),
                },
                attempts: 0,
            },
            &ctx(Presence::Away),
            &ledger,
        )
        .expect("decide");
        let code = decision.reason_code();
        match decision {
            ReportDecision::Hold {
                report, wake, cause, ..
            } => {
                assert_eq!(report.kind, NotificationKind::NeedsYou);
                assert_eq!(wake, WakeKind::CatchUp);
                assert_eq!(cause, HoldCause::UserAway);
            }
            other => panic!("expected Hold, got {other:?}"),
        }
        assert_eq!(code, "hold.away");
    }

    /// 用户正在交流 ⇒ 等 Quiet Wake（不打断用户）。
    #[test]
    fn active_conversation_holds_until_quiet() {
        let ledger = ReportLedger::new();
        let decision = decide(&completed(), &ctx(Presence::ActiveConversation), &ledger)
            .expect("decide");
        match decision {
            ReportDecision::Hold {
                wake,
                cause,
                quiet_since_ms,
                ..
            } => {
                assert_eq!(wake, WakeKind::Quiet);
                assert_eq!(cause, HoldCause::ConversationActive);
                assert_eq!(quiet_since_ms, None, "ctx 没带基线 ⇒ None");
            }
            other => panic!("expected Hold, got {other:?}"),
        }
    }

    /// 交叉接缝：Hold 产出的 Wake 参数必须能被 `WakeRecord::new` 接受。
    ///
    /// 没有这层，`ActiveConversation` 的 `WakeKind::Quiet` 会 100% 被
    /// `WakeRecord::new` 的 `QuietWithoutBaseline` 拒——判定层与调度层的缝隙
    /// 只有相等断言能看见。
    #[test]
    fn hold_wake_params_feed_wake_record() {
        use crate::project::wake::{WakeRecord, WakeRegistry};

        // 有基线：Quiet Wake 可以构造。
        let mut with_base = ctx(Presence::ActiveConversation);
        with_base.quiet_since_ms = Some(5_000);
        let decision = decide(&completed(), &with_base, &ReportLedger::new()).expect("decide");
        let ReportDecision::Hold {
            wake, quiet_since_ms, ..
        } = decision
        else {
            panic!("expected Hold");
        };
        let (kind, since) = hold_wake_params(wake, quiet_since_ms);
        assert_eq!(kind, WakeKind::Quiet);
        assert_eq!(since, Some(5_000));
        let record = WakeRecord::new(
            "w-quiet",
            "thread-1",
            kind,
            60_000,
            6_000,
            since,
            3,
        )
        .expect("Quiet Wake 有基线 ⇒ 构造成功");
        let mut registry = WakeRegistry::new();
        registry.insert(record).expect("insert");

        // 无基线：回退到 TimeLimit（不会撞 QuietWithoutBaseline）。
        let (kind, since) = hold_wake_params(WakeKind::Quiet, None);
        assert_eq!(kind, WakeKind::TimeLimit);
        assert_eq!(since, None);
        WakeRecord::new("w-tl", "thread-1", kind, 60_000, 6_000, since, 3)
            .expect("TimeLimit 不需要基线");

        // 非 Quiet 的 Wake 原样透传。
        assert_eq!(
            hold_wake_params(WakeKind::CatchUp, None),
            (WakeKind::CatchUp, None)
        );
        assert_eq!(
            hold_wake_params(WakeKind::TimeLimit, Some(1)),
            (WakeKind::TimeLimit, Some(1))
        );
    }

    /// Present：单任务立即汇报；已有待汇报项（多任务）⇒ 攒批，挂 Time Limit Wake。
    #[test]
    fn present_single_reports_multi_batches_under_time_limit() {
        let ledger = ReportLedger::new();
        let single = decide(&completed(), &ctx(Presence::Present), &ledger).expect("decide");
        assert!(matches!(single, ReportDecision::Report(_)), "{single:?}");
        assert_eq!(single.reason_code(), "report.finished");

        let mut multi = ctx(Presence::Present);
        multi.pending = 1;
        let batched = decide(&completed(), &multi, &ledger).expect("decide");
        match batched {
            ReportDecision::Hold { wake, cause, .. } => {
                assert_eq!(wake, WakeKind::TimeLimit);
                assert_eq!(cause, HoldCause::BatchPending);
            }
            other => panic!("expected Hold, got {other:?}"),
        }
        assert_eq!(batched.reason_code(), "hold.batch");
    }

    /// §5 规则 4：用户正在目标 Thread 中工作 ⇒ 不在 Project Chat 重复汇报。
    #[test]
    fn user_working_in_target_thread_is_not_repeated() {
        let ledger = ReportLedger::new();
        let mut c = ctx(Presence::Present);
        c.user_active_thread = Some("thread-1".into());
        let decision = decide(&completed(), &c, &ledger).expect("decide");
        assert_eq!(
            decision,
            ReportDecision::Silent(SilentReason::UserInThread)
        );
        assert_eq!(decision.reason_code(), "silent.user_in_thread");

        // 用户在别的 Thread 里工作 ⇒ 不影响本条汇报。
        let mut other = ctx(Presence::Present);
        other.user_active_thread = Some("thread-2".into());
        let decision = decide(&completed(), &other, &ledger).expect("decide");
        assert!(matches!(decision, ReportDecision::Report(_)));
    }

    /// §5 规则 8：已汇报过的不再汇报；台账记账幂等。
    #[test]
    fn already_reported_result_is_not_repeated() {
        let mut ledger = ReportLedger::new();
        assert!(ledger.record("thread-1", NotificationKind::Finished));
        assert!(
            !ledger.record("thread-1", NotificationKind::Finished),
            "重复记账幂等"
        );
        assert!(
            !ledger.record(" ", NotificationKind::Finished),
            "空 thread_id 不记账"
        );
        let decision = decide(&completed(), &ctx(Presence::Present), &ledger).expect("decide");
        assert_eq!(
            decision,
            ReportDecision::Silent(SilentReason::AlreadyReported)
        );
        // 同 Thread 的另一种类仍可汇报（Finished 报过 ≠ Needs you 报过）。
        assert!(!ledger.contains("thread-1", NotificationKind::NeedsYou));
    }

    /// decide 的空 thread_id ⇒ fail-closed。
    #[test]
    fn decide_rejects_empty_thread_id() {
        let ledger = ReportLedger::new();
        let mut c = ctx(Presence::Present);
        c.thread_id = " ".into();
        assert_eq!(
            decide(&completed(), &c, &ledger).expect_err("empty thread"),
            NotifyError::EmptyField("thread_id")
        );
    }

    /// 静默原因与决策理由码可全覆盖（AC-6「所有通知决策可解释」）。
    #[test]
    fn silent_decisions_carry_reason_codes() {
        let ledger = ReportLedger::new();
        for (report, expected) in [
            (ThreadReport::Progress, "silent.progress"),
            (ThreadReport::Started, "silent.started"),
            (
                ThreadReport::Waiting {
                    condition: WaitCondition::Wake(WakeKind::Quiet),
                },
                "silent.self_healing",
            ),
            (failed(true, 0), "silent.recoverable"),
            (
                ThreadReport::Outcome {
                    outcome: ThreadOutcome::Cancelled,
                    attempts: 0,
                },
                "silent.cancelled",
            ),
        ] {
            let decision = decide(&report, &ctx(Presence::Present), &ledger).expect("decide");
            assert_eq!(decision.reason_code(), expected, "{report:?}");
            assert!(matches!(decision, ReportDecision::Silent(_)));
        }
        // 三类汇报的理由码各一。
        let needs = decide(
            &ThreadReport::Waiting {
                condition: WaitCondition::User { question: "q".into() },
            },
            &ctx(Presence::Present),
            &ledger,
        )
        .expect("decide");
        assert_eq!(needs.reason_code(), "report.needs_you");
        let failed_decision = decide(&failed(false, 0), &ctx(Presence::Present), &ledger)
            .expect("decide");
        assert_eq!(failed_decision.reason_code(), "report.failed");
        let active = decide(&completed(), &ctx(Presence::ActiveConversation), &ledger)
            .expect("decide");
        assert_eq!(active.reason_code(), "hold.active_conversation");
    }

    /// 在场三态 × 三种 Wake 的双射，且 Time Limit 有「至少 10 分钟」下限。
    #[test]
    fn hold_wake_maps_three_presences_to_three_wakes() {
        assert_eq!(hold_wake_for(Presence::Away), WakeKind::CatchUp);
        assert_eq!(
            hold_wake_for(Presence::ActiveConversation),
            WakeKind::Quiet
        );
        assert_eq!(hold_wake_for(Presence::Present), WakeKind::TimeLimit);

        let th = NotificationThresholds::default();
        assert_eq!(
            hold_earliest_due(Presence::Present, 1_000, &th),
            Some(1_000 + MIN_TIME_LIMIT_WAKE_MS)
        );
        assert_eq!(hold_earliest_due(Presence::Away, 1_000, &th), None);
        assert_eq!(
            hold_earliest_due(Presence::ActiveConversation, 1_000, &th),
            None
        );
    }

    /// holding_updates 细分「暂存待汇报」：只有它带后续 Wake，其余三个 ⇒ 无后续。
    #[test]
    fn holding_updates_is_the_only_no_reply_reason_that_holds() {
        assert_eq!(
            no_reply_disposition(NoReplyReason::HoldingUpdates, Presence::Away),
            NoReplyDisposition::Holding {
                wake: WakeKind::CatchUp
            }
        );
        assert_eq!(
            no_reply_disposition(
                NoReplyReason::HoldingUpdates,
                Presence::ActiveConversation
            ),
            NoReplyDisposition::Holding {
                wake: WakeKind::Quiet
            }
        );
        assert_eq!(
            no_reply_disposition(NoReplyReason::HoldingUpdates, Presence::Present),
            NoReplyDisposition::Holding {
                wake: WakeKind::TimeLimit
            }
        );
        for reason in [
            NoReplyReason::NothingToAdd,
            NoReplyReason::NotForMe,
            NoReplyReason::AskedToBeQuiet,
        ] {
            for presence in [
                Presence::ActiveConversation,
                Presence::Present,
                Presence::Away,
            ] {
                assert_eq!(
                    no_reply_disposition(reason, presence),
                    NoReplyDisposition::Done,
                    "{reason:?} / {presence:?}"
                );
            }
        }
    }

    /// 同一事实的两个计算点必须给出同一答案：`NoReplyReason::schedules_followup_wake`
    /// 与 `NoReplyDisposition::requires_wake` 对同一输入恒等（AGENTS.md §7「改了某个事实
    /// 怎么算 ⇒ 两处答案必须相等」判例）。
    #[test]
    fn no_reply_followup_truth_has_single_answer() {
        for reason in [
            NoReplyReason::NothingToAdd,
            NoReplyReason::NotForMe,
            NoReplyReason::AskedToBeQuiet,
            NoReplyReason::HoldingUpdates,
        ] {
            for presence in [
                Presence::ActiveConversation,
                Presence::Present,
                Presence::Away,
            ] {
                assert_eq!(
                    no_reply_disposition(reason, presence).requires_wake(),
                    reason.schedules_followup_wake(),
                    "{reason:?} / {presence:?}"
                );
            }
        }
    }

    /// Turn 层细分：`holding_updates` ⇒ `requires_followup = true`（暂存待汇报），
    /// 其余三个 ⇒ `false`（无话可说，就此收口）。
    #[test]
    fn completed_for_no_reply_splits_holding_updates_from_the_rest() {
        let holding = completed_for_no_reply("later", vec!["a".into()], NoReplyReason::HoldingUpdates);
        match &holding {
            crate::project::turn::TurnOutcome::Completed {
                result,
                artifacts,
                requires_followup,
            } => {
                assert_eq!(result, "later");
                assert_eq!(artifacts, &vec!["a".to_string()]);
                assert!(requires_followup);
            }
            other => panic!("expected Completed, got {other:?}"),
        }
        assert!(holding.is_terminal());
        assert_eq!(
            holding.thread_status(),
            crate::project::model::ThreadStatus::Completed
        );

        for quiet in [
            NoReplyReason::NothingToAdd,
            NoReplyReason::NotForMe,
            NoReplyReason::AskedToBeQuiet,
        ] {
            match completed_for_no_reply("ok", vec![], quiet) {
                crate::project::turn::TurnOutcome::Completed {
                    requires_followup, ..
                } => assert!(!requires_followup, "{quiet:?}"),
                other => panic!("expected Completed, got {other:?}"),
            }
        }
    }

    /// 在场与通知决策的类型 wire 名固定（诊断行用）。
    #[test]
    fn presence_wire_names() {
        for (presence, wire) in [
            (Presence::ActiveConversation, "active_conversation"),
            (Presence::Present, "present"),
            (Presence::Away, "away"),
        ] {
            assert_eq!(
                serde_json::to_string(&presence).expect("encode"),
                format!("\"{wire}\"")
            );
        }
    }

    /// NotifyError 文案可渲染。
    #[test]
    fn notify_error_display_covers_all_variants() {
        for err in [
            NotifyError::EmptyField("action"),
            NotifyError::InvalidThresholds,
            NotifyError::ThresholdsOverlap,
        ] {
            assert!(err.to_string().starts_with("notify:"), "{err:?}");
        }
        let _: &dyn std::error::Error = &NotifyError::InvalidThresholds;
    }

    /// **#231 W2（AC-2）**：`decide` 的 Hold 经 [`hold_wake_record`] 落成 `WakeRecord`，
    /// 三种在场态各一条（含 Quiet 基线回退），且能进 `WakeRegistry` 等调度。
    #[test]
    fn tc_ac2_1_hold_becomes_a_real_wake_record_for_each_presence() {
        use crate::project::wake::WakeRegistry;

        let thresholds = NotificationThresholds::default();
        let now = 100_000;

        // 1) ActiveConversation + 有基线 ⇒ Quiet + 基线。
        let mut c = ctx(Presence::ActiveConversation);
        c.quiet_since_ms = Some(99_000);
        let d = decide(&completed(), &c, &ReportLedger::new()).expect("decide");
        let rec = hold_wake_record(&d, "w-1", "thread-1", now, &thresholds).expect("Quiet Wake");
        assert_eq!(rec.kind, WakeKind::Quiet);
        assert_eq!(rec.quiet_since_ms, Some(99_000));
        assert_eq!(rec.max_fires, 1);
        assert!(rec.due_ms > rec.created_at_ms);
        assert_eq!(rec.wake_id, "w-1");

        // 2) ActiveConversation 但**无基线** ⇒ 回退 TimeLimit，仍能构造（不撞
        //    QuietWithoutBaseline），到期 = now + 10 分钟下限。
        let c = ctx(Presence::ActiveConversation);
        let d = decide(&completed(), &c, &ReportLedger::new()).expect("decide");
        let rec = hold_wake_record(&d, "w-2", "thread-1", now, &thresholds).expect("回退 TimeLimit");
        assert_eq!(rec.kind, WakeKind::TimeLimit);
        assert_eq!(rec.quiet_since_ms, None);
        assert_eq!(rec.due_ms, now + MIN_TIME_LIMIT_WAKE_MS);

        // 3) Away ⇒ CatchUp（一次性；事件驱动，到期 > created）。
        let c = ctx(Presence::Away);
        let d = decide(&completed(), &c, &ReportLedger::new()).expect("decide");
        let rec = hold_wake_record(&d, "w-3", "thread-1", now, &thresholds).expect("CatchUp");
        assert_eq!(rec.kind, WakeKind::CatchUp);
        assert!(rec.due_ms > rec.created_at_ms);

        // 4) Present + 已有待汇报（多任务）⇒ TimeLimit + 下限。
        let mut c = ctx(Presence::Present);
        c.pending = 1;
        let d = decide(&completed(), &c, &ReportLedger::new()).expect("decide");
        let rec = hold_wake_record(&d, "w-4", "thread-1", now, &thresholds).expect("TimeLimit");
        assert_eq!(rec.kind, WakeKind::TimeLimit);
        assert_eq!(rec.due_ms, now + MIN_TIME_LIMIT_WAKE_MS);

        // 五条 Wake 都能进注册表（等调度真的会到期）。
        let mut reg = WakeRegistry::new();
        for id in ["w-1", "w-2", "w-3", "w-4"] {
            let c = match id {
                "w-1" => {
                    let mut c = ctx(Presence::ActiveConversation);
                    c.quiet_since_ms = Some(99_000);
                    c
                }
                "w-2" => ctx(Presence::ActiveConversation),
                "w-3" => ctx(Presence::Away),
                _ => {
                    let mut c = ctx(Presence::Present);
                    c.pending = 1;
                    c
                }
            };
            let d = decide(&completed(), &c, &ReportLedger::new()).expect("decide");
            reg.insert(hold_wake_record(&d, id, "thread-1", now, &thresholds).expect("record"))
                .expect("insert");
        }
        for id in ["w-1", "w-2", "w-3", "w-4"] {
            assert!(reg.get(id).is_some(), "{id} 应在注册表里");
        }

        // 传错决策（不是 Hold）⇒ Err，不 panic。
        let c = ctx(Presence::Present);
        let report = decide(&completed(), &c, &ReportLedger::new()).expect("decide");
        assert!(!matches!(report, ReportDecision::Hold { .. }));
        assert!(hold_wake_record(&report, "w-x", "thread-1", now, &thresholds).is_err());
    }
}
