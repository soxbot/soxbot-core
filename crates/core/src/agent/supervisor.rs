//! **统一任务调度/巡检（业主 2026-11 需求）**：进程、后台任务、子代理、模型轮次
//! 都由这里纳管，定期轮询状态 —— 有始有终，不无限等待。
//!
//! # 为什么要有这一层
//!
//! 业主原话：「进程、subagent、agent team 这些，都需要有始有终，不要无限等待……
//! 这些需要有个调度、管理器，定期轮询这些任务的状态，当任务卡住了，及时发现并按
//! 失败处理，如果中途停止了，没有完成预期的目标时，需要继续」「这个功能是 agent
//! 最基础最根本的基础设施」。
//!
//! 此前各任务的超时判定各管各的（后台任务看自身 timeout、子代理看
//! `delegate.timeoutSecs`、前台 bash 看 `bash_tool::execute` 的超时），没有任何
//! 统一的「卡住」判定 —— 一个不发输出的子代理会一直挂到墙钟预算烧完。
//!
//! # 纯逻辑（无时钟、无 IO）
//!
//! 本模块只吃「调用方每拍喂进来的 `now_secs`」——与 `status_area` 同纪律
//! （纯逻辑可单测，`Instant` 不进结构体）。真正的墙钟来源在消费方（TUI 主循环
//! 或 runtime 的看护线程）。
//!
//! # 判据（业主 5C + 2026-11 澄清）
//!
//! - **无进展（idle）**：距上次进展超过 [`IDLE_FAIL_SECS`]（300s）⇒ 判**卡住失败**；
//!   超过 [`IDLE_WARN_SECS`]（180s）先**告警**（不静默，先给业主一次提前量）。
//! - **有进展即重置 idle**：子代理每完成一个 turn（`RoundStarted`）、每发起一次工具
//!   调用（`ToolStarted`），后台任务每产生新输出片，都算进展 ⇒ idle 计时清零。
//! - **硬超时（budget）**：`elapsed >= budget_secs` ⇒ 判**超时失败**（budget 来自
//!   模型给的 `timeout` 参数；无 budget 的任务只走 idle 判据）。

/// 无进展告警阈值（秒）：到这一档先告警「疑似卡住」，不终止。
pub const IDLE_WARN_SECS: u64 = 180;

/// 无进展失败阈值（秒）：业主口径 ——「如果是 idle，那么 300s 就可以判定这个
/// subagent 执行有问题了」。
pub const IDLE_FAIL_SECS: u64 = 300;

/// 任务种类（巡检判据只按 kind 差异化文案，不差异化阈值）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackedKind {
    /// 前台 shell 命令（`bash` 工具调用）。
    Shell,
    /// 后台任务（`bash_bg`）。
    Background,
    /// 子代理（`delegate` / `/spawn`）。
    Subagent,
    /// 模型轮次/整轮 Run。
    Model,
}

impl TrackedKind {
    /// 该 kind 是否受**无进展（idle）**判据约束。
    ///
    /// 子代理与模型轮次会产生「进展事件」（每个 turn / 每次工具调用），卡住时
    /// 表现为长期无事件 ⇒ 300s 判死。命令类（shell/后台任务）则合法地长时间无输出
    /// （编译/下载），它们的死期由模型给的 `timeout` 硬预算管 ⇒ 不走 idle 判据。
    #[must_use]
    pub fn has_idle_judgement(self) -> bool {
        matches!(self, Self::Subagent | Self::Model)
    }

    /// 该 kind 是否受**硬超时（budget）**巡检约束。
    ///
    /// **前台 shell（`TrackedKind::Shell`）不走巡检**：它的硬超时由 `bash_tool` 自己
    /// 以 20ms 轮询强制执行（`bash_tool::execute` 的 deadline），而巡检的计时起点是
    /// `ToolStarted`——那一刻命令可能还卡在审批闸门后面没启动。两个计时源不同源 ⇒
    /// 巡检会在命令**真正开始之前**就判「超过预算」，并在真实运行期每秒重复报。
    /// 单一真相源：前台命令的超时只由 `bash_tool` 判定，结果经 `ToolFinished` 落到
    /// 状态区（成功/失败），巡检不重复判。
    #[must_use]
    pub fn has_hard_timeout_judgement(self) -> bool {
        !matches!(self, Self::Shell)
    }

    /// 机器面标签（journal / 日志用；不翻译）。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Shell => "shell",
            Self::Background => "background",
            Self::Subagent => "subagent",
            Self::Model => "model",
        }
    }
}

/// 巡检结论（对单个任务的一次判定）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SupervisorVerdict {
    /// 健康（未到任何阈值）。
    Healthy,
    /// 无进展告警（[`IDLE_WARN_SECS`] ≤ idle < [`IDLE_FAIL_SECS`]）。
    IdleWarn {
        id: String,
        kind: TrackedKind,
        idle_secs: u64,
    },
    /// 无进展判失败（idle ≥ [`IDLE_FAIL_SECS`]）。
    IdleFail {
        id: String,
        kind: TrackedKind,
        idle_secs: u64,
    },
    /// 超硬超时（elapsed ≥ budget）。
    TimedOut {
        id: String,
        kind: TrackedKind,
        elapsed_secs: u64,
        budget_secs: u64,
    },
    /// 临近硬超时（已用 ≥ 80% budget，尚未到点）—— 与 `status_area` 的
    /// `URGENT_PCT` 同口径（先给业主一次提前量）。
    NearTimeout {
        id: String,
        kind: TrackedKind,
        elapsed_secs: u64,
        budget_secs: u64,
    },
}

impl SupervisorVerdict {
    /// 是否应当终止该任务（失败类结论）。
    #[must_use]
    pub fn is_failure(&self) -> bool {
        matches!(self, Self::IdleFail { .. } | Self::TimedOut { .. })
    }

    /// 是否需要向业主呈现（告警或失败）。
    #[must_use]
    pub fn is_notable(&self) -> bool {
        !matches!(self, Self::Healthy)
    }

    /// 任务 id（Healthy 返回 None）。
    #[must_use]
    pub fn task_id(&self) -> Option<&str> {
        match self {
            Self::Healthy => None,
            Self::IdleWarn { id, .. }
            | Self::IdleFail { id, .. }
            | Self::TimedOut { id, .. }
            | Self::NearTimeout { id, .. } => Some(id.as_str()),
        }
    }
}

/// 一个被纳管任务的巡检记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackedTask {
    /// 任务 id（与状态区节点 id 同源）。
    pub id: String,
    pub kind: TrackedKind,
    /// 开始时刻（秒；调用方喂入的墙钟）。
    pub started_at: u64,
    /// 最近一次「有进展」的时刻（秒）。等于 `started_at` 初始值。
    pub last_progress_at: u64,
    /// 硬超时预算（秒；None = 无硬超时，只走 idle 判据）。
    pub budget_secs: Option<u64>,
    /// **工具宽限窗的终点**（秒）：子代理在跑一个自带 `timeout` 预算的工具时，
    /// 到该时刻前不判「无进展」（与 runtime 看护线程的 `tool_grace_until` 同口径）。
    /// 工具结束时清空（回到正常口径）。
    grace_until: Option<u64>,
    /// 已发过告警的结论（避免每拍重复告警——同一档只报一次）。
    warned: Option<WarnMark>,
}

/// 已告警标记（去重键）。
///
/// **所有结论都去重（每档只报一次）**：失败类结论（`IdleFail` / `TimedOut`）此前是
/// 「每拍都报」，理由写的是「调用方据此终止并 untrack」——但调用方（TUI 主循环）只
/// 对 `is_terminal()` 的节点 untrack，而超时那一刻 shell 节点仍是 Running ⇒ 每秒
/// 重复出一条红行 ⇒ 事件环被填满 ⇒ 帧行数变化 ⇒ 文档区上下跳动（业主实测）。
/// 去重后同一档结论只报一次；真终态由 `ToolFinished` 落到状态区。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WarnMark {
    Idle,
    IdleFail,
    Near,
    TimedOut,
}

/// **统一任务巡检器**：注册 → 喂进展 → 按节拍轮询。
///
/// 纯逻辑：调用方每拍喂 `now_secs`，返回「需要处理」的结论列表（Healthy 不入列）。
///
/// **阈值可配（S3 `run.idleTimeoutSecs`）**：`idle_fail_secs` 缺省 = [`IDLE_FAIL_SECS`]，
/// 值 `0` = **关闭 idle 判据**（只留硬超时）。抽成字段而不是常量直读的理由：
/// 该阈值是业主可配的事实（`config.run.idleTimeoutSecs`），而「同一事实只有一处算」
/// ——阈值只在 [`Self::poll`] 里被读，消费方（TUI / 接缝测试）不自己比大小。
#[derive(Debug)]
pub struct TaskSupervisor {
    tasks: Vec<TrackedTask>,
    /// 无进展判失败阈值（秒）。`0` = 关闭 idle 判据（见 [`Self::set_idle_fail_secs`]）。
    idle_fail_secs: u64,
}

impl Default for TaskSupervisor {
    fn default() -> Self {
        Self {
            tasks: Vec::new(),
            idle_fail_secs: IDLE_FAIL_SECS,
        }
    }
}

impl TaskSupervisor {
    /// 新建空巡检器（idle 阈值取缺省 [`IDLE_FAIL_SECS`]）。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 新建空巡检器并指定 idle 阈值（`0` = 关闭 idle 判据）。
    ///
    /// 与 [`Self::new`] 分开是为了让既有调用面（缺省阈值）零改动。
    #[must_use]
    pub fn with_idle_fail_secs(idle_fail_secs: u64) -> Self {
        Self {
            tasks: Vec::new(),
            idle_fail_secs,
        }
    }

    /// 当前 idle 判失败阈值（秒；`0` = 关闭）。文案层用它渲染「{}s 后将判失败」，
    /// 不再直读常量——否则配了 600 时文案仍说 300（说谎）。
    #[must_use]
    pub fn idle_fail_secs(&self) -> u64 {
        self.idle_fail_secs
    }

    /// 改 idle 判失败阈值（秒；`0` = 关闭）。热重载配置后调用即生效。
    ///
    /// **不重置任何计时**：改阈值不该被当成「有进展」（否则配一次配置就把
    /// 所有正在卡的计时清零，等于给卡住的任务续命）。
    pub fn set_idle_fail_secs(&mut self, idle_fail_secs: u64) {
        self.idle_fail_secs = idle_fail_secs;
    }

    /// 纳管一个任务（重复 id 覆盖——幂等）。
    pub fn track(
        &mut self,
        id: impl Into<String>,
        kind: TrackedKind,
        now_secs: u64,
        budget_secs: Option<u64>,
    ) {
        let id = id.into();
        if let Some(t) = self.tasks.iter_mut().find(|t| t.id == id) {
            t.kind = kind;
            t.started_at = now_secs;
            t.last_progress_at = now_secs;
            t.budget_secs = budget_secs;
            t.warned = None;
            return;
        }
        self.tasks.push(TrackedTask {
            id,
            kind,
            started_at: now_secs,
            last_progress_at: now_secs,
            budget_secs,
            warned: None,
            grace_until: None,
        });
    }

    /// 记录一次进展（重置 idle 计时）——子代理每个 turn、每次工具调用都算。
    /// 返回是否命中已纳管任务（未纳管 ⇒ false，调用方忽略即可）。
    pub fn note_progress(&mut self, id: &str, now_secs: u64) -> bool {
        match self.tasks.iter_mut().find(|t| t.id == id) {
            Some(t) => {
                t.last_progress_at = now_secs;
                t.warned = None; // 有进展 ⇒ 告警状态清零（下次再卡住要重新报）
                true
            }
            None => false,
        }
    }

    /// **工具宽限窗**（业主 2026-12）：子代理开始跑一个带 `timeout` 预算的工具 ⇒
    /// 到 `until_secs` 前不判无进展（与 runtime 看护线程同口径：跑 600s 命令是
    /// 正常等待，不是卡住）。`until_secs` 用与 `now_secs` 同一时钟。
    pub fn note_tool_grace(&mut self, id: &str, until_secs: u64) -> bool {
        match self.tasks.iter_mut().find(|t| t.id == id) {
            Some(t) => {
                t.grace_until = Some(until_secs);
                t.warned = None;
                true
            }
            None => false,
        }
    }

    /// 工具结束 ⇒ 关宽限窗（回到正常 idle 口径），并以「此刻」重置 idle 计时。
    pub fn clear_tool_grace(&mut self, id: &str, now_secs: u64) {
        if let Some(t) = self.tasks.iter_mut().find(|t| t.id == id) {
            t.grace_until = None;
            t.last_progress_at = now_secs;
            t.warned = None;
        }
    }

    /// 停止纳管（任务终态：成功/失败/取消 —— 巡检不再看它）。
    pub fn untrack(&mut self, id: &str) -> bool {
        let before = self.tasks.len();
        self.tasks.retain(|t| t.id != id);
        self.tasks.len() != before
    }

    /// 当前纳管数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.tasks.len()
    }

    /// 是否空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tasks.is_empty()
    }

    /// 某任务是否仍被纳管。
    #[must_use]
    pub fn is_tracked(&self, id: &str) -> bool {
        self.tasks.iter().any(|t| t.id == id)
    }

    /// 一次巡检（按节拍调用）：返回「值得呈现」的结论（**结论去重**）。
    ///
    /// 去重口径：同一任务的同一档结论只报一次（`warned` 标记）；有新进展（
    /// [`Self::note_progress`]）则清零，下次卡住重新报。失败结论**不**每拍重复——
    /// 重复报会抬高事件行数 ⇒ 文档区跳动（业主实测）。
    pub fn poll(&mut self, now_secs: u64) -> Vec<SupervisorVerdict> {
        let mut out = Vec::new();
        for t in &mut self.tasks {
            let elapsed = now_secs.saturating_sub(t.started_at);
            let idle = now_secs.saturating_sub(t.last_progress_at);
            // ① 硬超时优先（更硬的原因先讲）。
            //
            // **前台 shell 不在此判**（见 `TrackedKind::has_hard_timeout_judgement`）：
            // 它的硬超时由 `bash_tool` 自己判（单一真相源），巡检起点是 `ToolStarted`
            // 会早于命令真正启动，重复误报。跳过后本条对 Shell 只剩 idle（也不适用）
            // ⇒ Shell 实为「不巡检」的 kind。
            if let Some(budget) = t.budget_secs
                && t.kind.has_hard_timeout_judgement()
            {
                if budget > 0 && elapsed >= budget {
                    // 同一任务的超时结论只报一次（与告警同款去重）——否则调用方尚未
                    // untrack 期间（终态事件还没到）每秒重复出一条红行，事件环被填满
                    // ⇒ 帧行数变化 ⇒ 文档区上下跳动。
                    if t.warned != Some(WarnMark::TimedOut) {
                        t.warned = Some(WarnMark::TimedOut);
                        out.push(SupervisorVerdict::TimedOut {
                            id: t.id.clone(),
                            kind: t.kind,
                            elapsed_secs: elapsed,
                            budget_secs: budget,
                        });
                    }
                    continue;
                }
                // 临近超时（80% 口径，与 status_area::URGENT_PCT 一致）。
                if budget > 0 && elapsed.saturating_mul(100) >= budget.saturating_mul(80) {
                    if t.warned != Some(WarnMark::Near) {
                        t.warned = Some(WarnMark::Near);
                        out.push(SupervisorVerdict::NearTimeout {
                            id: t.id.clone(),
                            kind: t.kind,
                            elapsed_secs: elapsed,
                            budget_secs: budget,
                        });
                    }
                    continue;
                }
            }
            // ② 无进展（idle）——仅适用于会报进展的 kind（子代理 / 模型轮次）。
            if !t.kind.has_idle_judgement() {
                continue;
            }
            // 阈值 `0` = 关闭 idle 判据（配置 `run.idleTimeoutSecs: 0`）⇒ 不判也不告警。
            if self.idle_fail_secs == 0 {
                continue;
            }
            // **工具宽限窗**（业主 2026-12）：窗内不判无进展（与 runtime 看护线程同口径）。
            if t.grace_until.is_some_and(|u| now_secs < u) {
                continue;
            }
            if idle >= self.idle_fail_secs {
                // 失败结论同样只报一次：重复每拍报会抬高事件行数 ⇒ 页面跳动。
                if t.warned != Some(WarnMark::IdleFail) {
                    t.warned = Some(WarnMark::IdleFail);
                    out.push(SupervisorVerdict::IdleFail {
                        id: t.id.clone(),
                        kind: t.kind,
                        idle_secs: idle,
                    });
                }
                continue;
            }
            if idle >= idle_warn_secs(self.idle_fail_secs) {
                if t.warned != Some(WarnMark::Idle) {
                    t.warned = Some(WarnMark::Idle);
                    out.push(SupervisorVerdict::IdleWarn {
                        id: t.id.clone(),
                        kind: t.kind,
                        idle_secs: idle,
                    });
                }
                continue;
            }
        }
        out
    }
}

/// 告警档阈值：**由失败阈值按同一比例推出**（缺省 300 → 180，比例 3/5）。
///
/// 为什么derive 而不是并列一个常量：阈值是业主可配的（`run.idleTimeoutSecs`），
/// 若告警档写死 180 而失败档配成 120 ⇒ 告警永远不会先于判死出现（顺序颠倒）。
/// derive 后「告警必在判死之前」是结构性保证；`0` 无告警档（调用方已短路）。
#[must_use]
fn idle_warn_secs(idle_fail_secs: u64) -> u64 {
    idle_fail_secs.saturating_mul(3) / 5
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_warn_then_fail_at_300s() {
        let mut s = TaskSupervisor::new();
        s.track("sub-1", TrackedKind::Subagent, 1000, None);
        assert!(s.poll(1000).is_empty(), "刚纳管：健康");
        assert!(s.poll(1000 + IDLE_WARN_SECS - 1).is_empty(), "尚未到告警档");
        // 告警档（只报一次）。
        let v = s.poll(1000 + IDLE_WARN_SECS);
        assert!(matches!(v.as_slice(), [SupervisorVerdict::IdleWarn { .. }]), "{v:?}");
        assert!(
            s.poll(1000 + IDLE_WARN_SECS + 1).is_empty(),
            "同一档告警只报一次"
        );
        // 失败档（300s）——每拍都报（调用方负责终止 + untrack）。
        let v = s.poll(1000 + IDLE_FAIL_SECS);
        assert!(
            matches!(v.as_slice(), [SupervisorVerdict::IdleFail { idle_secs, .. }] if *idle_secs == IDLE_FAIL_SECS),
            "{v:?}"
        );
        assert!(v[0].is_failure());
    }

    /// **业主 2026-12：工具宽限窗**——子代理跑一个带 `timeout` 预算的工具时，
    /// 窗内不判无进展（与 runtime 看护线程同口径）；关窗后按新起点重新计时。
    #[test]
    fn tool_grace_window_suppresses_idle_verdicts() {
        let mut s = TaskSupervisor::new();
        s.track("sub-1", TrackedKind::Subagent, 0, None);
        // 600s 的 bash 开始：宽限到 600。
        assert!(s.note_tool_grace("sub-1", 600));
        assert!(s.poll(300).is_empty(), "宽限窗内不得报无进展");
        assert!(s.poll(599).is_empty(), "窗口边界内");
        // 窗过期（未关窗但时间到了）⇒ 恢复判据（且 idle 已远超 300s）。
        let v = s.poll(610);
        assert!(
            v.iter().any(|x| x.is_failure()),
            "宽限窗过期后应判失败：{v:?}"
        );
        // 关窗 ⇒ idle 从此刻重新计时。
        s.clear_tool_grace("sub-1", 610);
        assert!(s.poll(610 + 179).is_empty(), "关窗后 idle 重新计时");
        let v = s.poll(610 + 300);
        assert!(v.iter().any(|x| x.is_failure()), "重新数到 300s 再次判失败：{v:?}");
    }

    #[test]
    fn progress_resets_idle_timer() {
        let mut s = TaskSupervisor::new();
        s.track("sub-1", TrackedKind::Subagent, 0, None);
        // 250s 时来了一个 turn 进展 ⇒ idle 清零。
        assert!(s.note_progress("sub-1", 250));
        assert!(s.poll(250 + IDLE_WARN_SECS - 1).is_empty(), "进展后重新计时");
        // 累计已 549s（近 550）但 idle 仅 299s ⇒ 不得判失败（硬超时才是累计口径）
        // （此时可能报告警，但不得是失败）。
        let v = s.poll(250 + IDLE_FAIL_SECS - 1);
        assert!(
            v.iter().all(|x| !x.is_failure()),
            "idle 未到 300s 不得判失败：{v:?}"
        );
        let v = s.poll(250 + IDLE_FAIL_SECS);
        assert!(matches!(v.as_slice(), [SupervisorVerdict::IdleFail { .. }]), "{v:?}");
    }

    #[test]
    fn progress_clears_warned_state() {
        let mut s = TaskSupervisor::new();
        s.track("t", TrackedKind::Subagent, 0, None);
        let _ = s.poll(IDLE_WARN_SECS); // 触发一次告警
        assert!(s.note_progress("t", IDLE_WARN_SECS));
        // 再次卡到告警档（idle 200s，仍 < 300s 失败线）⇒ 重新报一次（不是永久静音）。
        let again = s.poll(IDLE_WARN_SECS + 200);
        assert!(
            again.iter().any(|v| matches!(v, SupervisorVerdict::IdleWarn { .. })),
            "{again:?}"
        );
    }

    #[test]
    fn budget_timeout_beats_idle() {
        let mut s = TaskSupervisor::new();
        // 后台任务（`TrackedKind::Background`）仍由巡检判硬超时；前台 shell 不判
        //（单一真相源在 `bash_tool`，见 `has_hard_timeout_judgement`）。
        s.track("bg-1", TrackedKind::Background, 0, Some(60));
        let v = s.poll(60);
        assert!(
            matches!(v.as_slice(), [SupervisorVerdict::TimedOut { budget_secs: 60, .. }]),
            "{v:?}"
        );
        assert!(v[0].is_failure());
        // 同一任务的超时结论只报一次（不每拍重复）。
        assert!(s.poll(61).is_empty(), "超时结论去重：不得每拍重复");
    }

    #[test]
    fn foreground_shell_is_not_judged_by_hard_timeout() {
        let mut s = TaskSupervisor::new();
        // 前台 shell 的硬超时由 `bash_tool` 自己轮询强制（单一真相源）。
        // 巡检起点是 `ToolStarted`（可能早于命令真正启动，中间还隔着审批闸门）
        // ⇒ 巡检不得对 Shell 判超时，否则会提前误报并每秒重复。
        s.track("sh-1", TrackedKind::Shell, 0, Some(60));
        assert!(s.poll(60).is_empty(), "前台 shell 不走巡检硬超时");
        assert!(s.poll(3600).is_empty(), "再久也不判（我是另一层的事）");
        assert!(!TrackedKind::Shell.has_hard_timeout_judgement());
        assert!(TrackedKind::Background.has_hard_timeout_judgement());
        assert!(TrackedKind::Subagent.has_hard_timeout_judgement());
        assert!(TrackedKind::Model.has_hard_timeout_judgement());
    }

    #[test]
    fn near_timeout_warns_once_at_80pct() {
        let mut s = TaskSupervisor::new();
        s.track("bg-1", TrackedKind::Background, 0, Some(100));
        assert!(s.poll(79).is_empty());
        let v = s.poll(80);
        assert!(matches!(v.as_slice(), [SupervisorVerdict::NearTimeout { .. }]), "{v:?}");
        assert!(s.poll(85).is_empty(), "同一档告警只报一次");
        assert!(s.poll(100).iter().any(|v| v.is_failure()), "到点判超时");
    }

    #[test]
    fn untrack_removes_from_polling() {
        let mut s = TaskSupervisor::new();
        s.track("a", TrackedKind::Background, 0, Some(10));
        s.track("b", TrackedKind::Background, 0, None);
        assert_eq!(s.len(), 2);
        assert!(s.untrack("a"));
        assert!(!s.is_tracked("a") && s.is_tracked("b"));
        assert!(s.poll(1000).iter().all(|v| v.task_id() == Some("b")));
    }

    #[test]
    fn retrack_same_id_is_idempotent() {
        let mut s = TaskSupervisor::new();
        s.track("a", TrackedKind::Shell, 0, Some(10));
        s.track("a", TrackedKind::Shell, 5, Some(100));
        assert_eq!(s.len(), 1, "重复 id 覆盖不新增");
        assert!(s.poll(50).is_empty(), "重置到新起点");
    }

    /// **S3（longrun-stability）**：idle 阈值可配（`run.idleTimeoutSecs`）。
    /// - `with_idle_fail_secs` / `set_idle_fail_secs` / `idle_fail_secs` 三者一致；
    /// - `0` = 关闭 idle 判据（不判、不告警）；
    /// - 告警档由失败档按同一比例推出（「告警必在判死之前」是结构性保证）。
    #[test]
    fn s3_idle_threshold_is_configurable() {
        // 缺省 300（`new()` 与 `with_idle_fail_secs(IDLE_FAIL_SECS)` 等价）。
        let d = TaskSupervisor::new();
        assert_eq!(d.idle_fail_secs(), IDLE_FAIL_SECS);

        // 配 600 ⇒ 360 告警、600 判死（不是写死的 180/300）。
        let mut s = TaskSupervisor::with_idle_fail_secs(600);
        assert_eq!(s.idle_fail_secs(), 600);
        s.track("m-1", TrackedKind::Model, 0, None);
        assert!(s.poll(359).is_empty());
        let v = s.poll(360);
        assert!(
            matches!(v.as_slice(), [SupervisorVerdict::IdleWarn { .. }]),
            "600 的告警档应为 360：{v:?}"
        );
        let v = s.poll(600);
        assert!(
            matches!(v.as_slice(), [SupervisorVerdict::IdleFail { .. }]),
            "600 判死：{v:?}"
        );

        // 改阈值不重置计时（配置热生效不得给卡住的任务续命）。
        let mut s2 = TaskSupervisor::new();
        s2.track("m-2", TrackedKind::Model, 0, None);
        let _ = s2.poll(IDLE_WARN_SECS); // 已进告警档
        s2.set_idle_fail_secs(600);
        assert_eq!(s2.idle_fail_secs(), 600);
        // 起点仍是 0 ⇒ 299s 时 idle=299 < 360（新告警档）⇒ 无新结论。
        assert!(
            s2.poll(IDLE_FAIL_SECS - 1).is_empty(),
            "改阈值不得重置计时起点"
        );

        // 0 = 关闭：不判、也不告警。
        let mut off = TaskSupervisor::with_idle_fail_secs(0);
        assert_eq!(off.idle_fail_secs(), 0);
        off.track("m-3", TrackedKind::Model, 0, None);
        assert!(off.poll(999_999).is_empty(), "0 = 关闭 idle 判据");
        // 关闭 idle 不妨碍硬超时判据（两轴独立）。
        let mut off2 = TaskSupervisor::with_idle_fail_secs(0);
        off2.track("bg-1", TrackedKind::Background, 0, Some(10));
        assert!(
            off2.poll(10).iter().any(|v| v.is_failure()),
            "idle 关闭时硬超时仍应判"
        );
    }

    #[test]
    fn verdict_accessors() {
        let mut s = TaskSupervisor::new();
        s.track("x", TrackedKind::Model, 0, None);
        let v = s.poll(IDLE_FAIL_SECS);
        assert!(v[0].is_notable() && v[0].is_failure());
        assert_eq!(v[0].task_id(), Some("x"));
        assert!(!SupervisorVerdict::Healthy.is_notable());
        assert_eq!(SupervisorVerdict::Healthy.task_id(), None);
    }

    #[test]
    fn kind_labels_are_machine_strings() {
        assert_eq!(TrackedKind::Shell.as_str(), "shell");
        assert_eq!(TrackedKind::Background.as_str(), "background");
        assert_eq!(TrackedKind::Subagent.as_str(), "subagent");
        assert_eq!(TrackedKind::Model.as_str(), "model");
    }

    /// 命令类不走 idle 判据（编译/下载合法地无输出）——只受 `timeout` 硬预算管。
    #[test]
    fn command_kinds_are_not_judged_by_idle() {
        let mut s = TaskSupervisor::new();
        s.track("sh-1", TrackedKind::Shell, 0, None);
        s.track("bg-1", TrackedKind::Background, 0, None);
        assert!(
            s.poll(IDLE_FAIL_SECS * 10).is_empty(),
            "shell/后台任务无硬预算时不得被 idle 判死"
        );
        assert!(TrackedKind::Shell.has_idle_judgement() == false);
        assert!(TrackedKind::Background.has_idle_judgement() == false);
        assert!(TrackedKind::Subagent.has_idle_judgement());
        assert!(TrackedKind::Model.has_idle_judgement());
    }
}
