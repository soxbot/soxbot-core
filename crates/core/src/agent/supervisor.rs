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
    /// 已发过告警的结论（避免每拍重复告警——同一档只报一次）。
    warned: Option<WarnMark>,
}

/// 已告警标记（去重键）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WarnMark {
    Idle,
    Near,
}

/// **统一任务巡检器**：注册 → 喂进展 → 按节拍轮询。
///
/// 纯逻辑：调用方每拍喂 `now_secs`，返回「需要处理」的结论列表（Healthy 不入列）。
#[derive(Debug, Default)]
pub struct TaskSupervisor {
    tasks: Vec<TrackedTask>,
}

impl TaskSupervisor {
    /// 新建空巡检器。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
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

    /// 一次巡检（按节拍调用）：返回「值得呈现」的结论（告警去重、失败每拍都报）。
    ///
    /// 去重口径：同一任务的同一档告警只报一次（`warned` 标记）；失败结论每拍都返回
    /// （调用方据此终止并 `untrack`——不终止就会每拍重复，这是呼叫方的责任）。
    pub fn poll(&mut self, now_secs: u64) -> Vec<SupervisorVerdict> {
        let mut out = Vec::new();
        for t in &mut self.tasks {
            let elapsed = now_secs.saturating_sub(t.started_at);
            let idle = now_secs.saturating_sub(t.last_progress_at);
            // ① 硬超时优先（更硬的原因先讲）。
            if let Some(budget) = t.budget_secs {
                if budget > 0 && elapsed >= budget {
                    out.push(SupervisorVerdict::TimedOut {
                        id: t.id.clone(),
                        kind: t.kind,
                        elapsed_secs: elapsed,
                        budget_secs: budget,
                    });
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
            if idle >= IDLE_FAIL_SECS {
                out.push(SupervisorVerdict::IdleFail {
                    id: t.id.clone(),
                    kind: t.kind,
                    idle_secs: idle,
                });
                continue;
            }
            if idle >= IDLE_WARN_SECS {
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
        s.track("sh-1", TrackedKind::Shell, 0, Some(60));
        let v = s.poll(60);
        assert!(
            matches!(v.as_slice(), [SupervisorVerdict::TimedOut { budget_secs: 60, .. }]),
            "{v:?}"
        );
        assert!(v[0].is_failure());
    }

    #[test]
    fn near_timeout_warns_once_at_80pct() {
        let mut s = TaskSupervisor::new();
        s.track("sh-1", TrackedKind::Shell, 0, Some(100));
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
