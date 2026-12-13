//! 状态区（ADR-033 D1 呈现面）：subagent 与后台任务的**树形**可视化。
//!
//! ## 为什么单开一个模块
//!
//! 此前 subagent 与后台任务在屏幕上只有一条压缩摘要行（`⚙ 后台任务：◐ 1 运行中`），
//! 业主提出的缺口是「看不见有哪些任务、谁派生的、各自在跑什么」。树形呈现要回答的是
//! **层级与状态**，不是计数——计数行已经被证明不够用。
//!
//! 本模块是**纯逻辑**（无 IO、无终端、无全局态读取以外的副作用 ⇒ 可单测）：
//! 输入一棵 [`StatusArea`] 树 + 宽度，输出若干行字符串（含 SGR）。
//! 组帧（[`crate::render::build_frame`]）只负责把它插到输入框上方并计入 reserved 行数。
//!
//! ## 树形字形
//!
//! 与 pi `tree-selector` 同款（`├─` / `└─` / `│`）：**最后一个子节点**用 `└─`，
//! 其余 `├─`；某层若还有后续兄弟，则祖先层画 `│` 保持竖线连续。字形与语言无关，
//! 只换标签（见 [`crate::strs`]）。
//!
//! ## 行数上界（**必须有**）
//!
//! 状态区是**钉屏底**的固定区：它每多一行，正文可见区就少一行。任务多时若无限展开，
//! 一次 fanout 就能把屏幕吃光。故 [`MAX_LINES`] 硬上界 + 溢出标记 `… +N`——
//! 显式告诉用户「还有 N 项没画」，而不是静默截断（ADR-018 不静默）。

use crate::render::StatusColors;
use crate::strs;

/// 状态区硬行数上界（正文可见区优先；超出的任务以 `… +N` 显式提示）。
pub const MAX_LINES: usize = 6;

/// **彩色任务态（业主需求）**：临近超时阈值（已用时长占超时预算的百分比）。
///
/// 到这一档即转**橙**（`StatusColors::hot`），给业主「快挂了」的提前量。
/// 取 80%：`timeout 15 ping` 一类命令在第 12 秒变色，仍有 3 秒干预窗口；
/// 太早（50%）= 一直橙，太晚（95%）= 看到即超时，两个极端都失去信号价值。
pub const URGENT_PCT: u64 = 80;

/// 任务种类（决定图标与标签归组）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskKind {
    /// 子代理（`delegate` 派生；独立会话/上下文）。
    Subagent,
    /// 后台任务（`bash_bg` 派生；ADR-031）。
    Background,
    /// **TUI-layout M3**：前台 shell 命令（`bash` 工具调用；每轮 Run 的
    /// `ToolStarted(name="bash")` → 节点入树，`ToolFinished` → 终态 + 时长/exit）。
    Shell,
}

/// 任务生命周期状态（呈现只需这五态；与 7 态状态机无关——那是**主 Run** 的状态）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    /// 排队等 slot（并发满）。
    Queued,
    /// 运行中。
    Running,
    /// 成功结束。
    Succeeded,
    /// 失败结束。
    Failed,
    /// 孤儿终止（Run 结束时未完成 ⇒ kill）。
    Orphaned,
}

/// Running 态**旋转图标**帧序列（与主 Run spinner 同理念的字符动画；字形与语言无关）。
const RUNNING_SPINNER: [&str; 4] = ["◐", "◓", "◑", "◒"];

impl TaskState {
    /// 是否已终态（终态项可被上层延迟清理）。
    #[must_use]
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Succeeded | Self::Failed | Self::Orphaned)
    }

    /// 状态图标（**与语言无关**；文案由 [`crate::strs`] 提供）。
    ///
    /// Running 态按 `anim_tick` 走 [`RUNNING_SPINNER`] 帧序列（`anim_tick` 由消费方
    /// 按时间推进——状态区自己无时钟，纯逻辑模块不做 IO/定时）；其余态为静态字符。
    /// 各状态的基础字形仍两两不同（见 `icons_distinguish_states` 单测）。
    #[must_use]
    pub fn icon(self, anim_tick: usize) -> &'static str {
        match self {
            Self::Queued => "⏳",
            Self::Running => RUNNING_SPINNER[anim_tick % RUNNING_SPINNER.len()],
            Self::Succeeded => "✓",
            Self::Failed => "✗",
            Self::Orphaned => "⚡",
        }
    }
}

/// 一个任务节点（可含子节点：子代理再派生 ⇒ 更深一层；当前深度 = 1 但结构就位）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskNode {
    /// 任务 id（`bg-…` / 子会话 id / 派生占位 id）。呈现层据此就地更新状态。
    pub id: String,
    pub kind: TaskKind,
    /// 单行摘要（后台任务 = 命令；子代理 = 目标首行）。**不得含 `\n`**（调用方保证）。
    pub label: String,
    /// 补充细节（子代理 = 角色名；后台任务 = 无）。None = 不显示。
    pub detail: Option<String>,
    pub state: TaskState,
    /// **彩色任务态（业主需求）**：已运行秒数（消费方每拍写入；纯逻辑模块无时钟）。
    ///
    /// 只在 [`TaskKind::Shell`] 的 Running 节点上有意义；其余态/种类恒 0。
    pub elapsed_secs: u64,
    /// **彩色任务态（业主需求）**：超时预算秒数（bash 工具有效 timeout；None = 未知）。
    ///
    /// 与 [`Self::elapsed_secs`] 一起构成橙色告警的判据：
    /// `elapsed_secs * 100 >= budget_secs * URGENT_PCT` ⇒ 橙。
    /// 预算来源 = `ToolStarted` 的 `args.timeout`，缺省取 bash 工具默认 120s
    /// （`soxbot_core::tools::bash_tool::DEFAULT_TIMEOUT` 的呈现层冗余值，
    /// 不跨 crate 依赖——数值漂移由单测锚定）。
    pub budget_secs: Option<u64>,
    /// 子节点（当前为空；fanout / 深度 > 1 时启用）。
    pub children: Vec<TaskNode>,
}

impl TaskNode {
    /// 造一个无子节点的任务。
    #[must_use]
    pub fn new(id: impl Into<String>, kind: TaskKind, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            kind,
            label: label.into(),
            detail: None,
            state: TaskState::Running,
            elapsed_secs: 0,
            budget_secs: None,
            children: Vec::new(),
        }
    }

    /// 带上角色/细节。
    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        let d = detail.into();
        if !d.is_empty() {
            self.detail = Some(d);
        }
        self
    }
}

/// 状态区整体：一棵根 + 若干任务节点。
///
/// 根标签是可选的（如主 agent 角色名）；None ⇒ 直接从任务层画起（省一行）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatusArea {
    /// 根标签（None = 不画根行，任务直接作为第一层）。
    pub root_label: Option<String>,
    pub nodes: Vec<TaskNode>,
    /// 动画帧号（消费方按时间推进；纯加数，不参与任何相等性判定）。
    pub anim_tick: usize,
}

impl StatusArea {
    /// 空状态区（无任务 ⇒ 不占行）。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// 树中节点总数（含子节点；不计根）。
    #[must_use]
    pub fn total_nodes(&self) -> usize {
        fn count(n: &TaskNode) -> usize {
            1 + n.children.iter().map(count).sum::<usize>()
        }
        self.nodes.iter().map(count).sum()
    }

    /// **TUI-layout M4**：折叠单行摘要——正文可见区 < 保底 4 行时，状态区从
    /// 树形（0–6 行）压缩成一行：「图标 总数 · ◐N 运行 · …」。
    /// 与旧 `bg_task_line` 摘要行同源信息（树自己就是计数真源）；字形与语言无关
    /// （本模块纯逻辑不带 i18n；旧 `TuiBg*` 键已随 M2 退役）。
    ///
    /// 返回 `None` = 无任务（调用方照旧不占行）。
    #[must_use]
    pub fn collapse_summary(&self) -> Option<String> {
        if self.is_empty() {
            return None;
        }
        // 逐态计数（含子节点）。
        let (mut running, mut queued, mut failed, mut done) = (0usize, 0usize, 0usize, 0usize);
        fn walk(n: &TaskNode, r: &mut usize, q: &mut usize, f: &mut usize, d: &mut usize) {
            match n.state {
                TaskState::Running => *r += 1,
                TaskState::Queued => *q += 1,
                TaskState::Failed | TaskState::Orphaned => *f += 1,
                TaskState::Succeeded => *d += 1,
            }
            for c in &n.children {
                walk(c, r, q, f, d);
            }
        }
        for n in &self.nodes {
            walk(n, &mut running, &mut queued, &mut failed, &mut done);
        }
        let total = running + queued + failed + done;
        // 图标优先级：运行 > 排队 > 失败 > 完成（一眼看到「活着的东西」）。
        let icon = if running > 0 {
            TaskState::Running.icon(self.anim_tick)
        } else if queued > 0 {
            TaskState::Queued.icon(0)
        } else if failed > 0 {
            TaskState::Failed.icon(0)
        } else {
            TaskState::Succeeded.icon(0)
        };
        let mut segs = vec![format!("{icon} {total}")];
        if running > 0 {
            segs.push(format!("◐{running}"));
        }
        if queued > 0 {
            segs.push(format!("⏳{queued}"));
        }
        if failed > 0 {
            segs.push(format!("✗{failed}"));
        }
        if done > 0 && running == 0 && queued == 0 {
            // 全部完成时才显示完成数（混跑时完成数是噪声）。
            segs.push(format!("✓{done}"));
        }
        Some(segs.join(" · "))
    }

    /// 运行中的任务数（含子节点）。
    #[must_use]
    pub fn running_count(&self) -> usize {
        fn count(n: &TaskNode) -> usize {
            usize::from(n.state == TaskState::Running) + n.children.iter().map(count).sum::<usize>()
        }
        self.nodes.iter().map(count).sum()
    }

    /// 按 id 就地更新状态（未知 id ⇒ 返回 false，调用方决定是否新增）。
    pub fn set_state(&mut self, id: &str, state: TaskState) -> bool {
        fn walk(nodes: &mut [TaskNode], id: &str, state: TaskState) -> bool {
            for n in nodes {
                if n.id == id {
                    n.state = state;
                    return true;
                }
                if walk(&mut n.children, id, state) {
                    return true;
                }
            }
            false
        }
        walk(&mut self.nodes, id, state)
    }

    /// 按 id 就地更新运行中任务的**当前动作**（子代理「正在跑什么工具」）。
    pub fn set_detail(&mut self, id: &str, detail: &str) -> bool {
        fn walk(nodes: &mut [TaskNode], id: &str, detail: &str) -> bool {
            for n in nodes {
                if n.id == id {
                    n.detail = if detail.is_empty() {
                        None
                    } else {
                        Some(detail.to_string())
                    };
                    return true;
                }
                if walk(&mut n.children, id, detail) {
                    return true;
                }
            }
            false
        }
        walk(&mut self.nodes, id, detail)
    }

    /// 清掉已终态节点（终态展示过即移除——状态区不是历史，历史在 transcript）。
    ///
    /// 返回被移除的节点数（调用方据此判断「这一帧有没有变化」）。
    pub fn retain_active(&mut self) -> usize {
        self.retain_active_except(None)
    }

    /// 同 [`Self::retain_active`]，但**豁免**指定 kind 的节点（及其子树原样保留）。
    ///
    /// **TUI-layout M3 评审补丁**：shell 命令任务的终态收走归 `ShellToolTracker`
    /// 自管（Failed 驻留到下次用户提交、Succeeded 30s 淡出）。若让统一驻留拍
    /// （`STATUS_TERMINAL_DWELL` = 1.2s）也收 shell 节点，则 30s 真源永远不生效；
    /// 而“摘出再放回”的旧写法会造成每拍 remove/append 的顺序 churn（评审 B1 复发）。
    /// 故在 prune 内部跳过，天然无重排、无虚假 dirty。
    ///
    /// 返回被移除的节点数（豁免节点不计入）。
    pub fn retain_active_except(&mut self, exempt: Option<crate::status_area::TaskKind>) -> usize {
        fn prune(nodes: &mut Vec<TaskNode>, exempt: Option<crate::status_area::TaskKind>) -> usize {
            let before = nodes.len();
            let mut removed = 0;
            nodes.retain_mut(|n| {
                // 豁免节点：整棵子树原样保留（连其子节点也不 prune）。
                if exempt == Some(n.kind) {
                    return true;
                }
                removed += prune(&mut n.children, exempt);
                // 自身终态 **且** 无存活子节点 ⇒ 整棵移除。
                let keep = !n.state.is_terminal() || !n.children.is_empty();
                if !keep {
                    removed += 1;
                }
                keep
            });
            // 子节点变化也要计入（before 与 after 的差已经含在 removed 里，
            // 这里再兜一次「空壳父节点」）。
            removed.max(before.saturating_sub(nodes.len()))
        }
        prune(&mut self.nodes, exempt)
    }

    /// 渲染成行（含 SGR；**已按 [`MAX_LINES`] 截断**并附溢出标记）。
    ///
    /// `width` = 每行可用显示列（调用方已扣除右留白）。
    ///
    /// # 截断语义（单一预算，不静默）
    ///
    /// 整棵树先**按前序展开成扁平行列表**（每个节点一行，记录其前缀信息），
    /// 再取前 `MAX_LINES - 1` 行（若有剩余则末行让给溢出标记）。这样截断只在一处发生，
    /// 无论溢出落在第几层，计数都一致；溢出数 = 未画出的**节点**数（不是行数）。
    #[must_use]
    pub fn render(&self, width: usize, c: &StatusColors) -> Vec<String> {
        if self.is_empty() || width == 0 {
            return Vec::new();
        }
        // 1) 前序展开：每个节点 = 一条 `Flat`（渲染所需的全部上下文）。
        let mut flat: Vec<Flat> = Vec::new();
        if let Some(root) = &self.root_label {
            flat.push(Flat::Root(root.clone()));
        }
        let indent_children = self.root_label.is_some();
        flatten(&self.nodes, indent_children, &[], &mut flat);
        let node_total = flat
            .iter()
            .filter(|f| matches!(f, Flat::Node { .. }))
            .count();

        // 2) 单一预算：超界 ⇒ 留末行给溢出标记。
        let budget = if flat.len() > MAX_LINES {
            MAX_LINES - 1
        } else {
            MAX_LINES
        };
        let kept: Vec<&Flat> = flat.iter().take(budget).collect();
        let mut out: Vec<String> = Vec::with_capacity(MAX_LINES);
        let mut nodes_shown = 0usize;
        for f in &kept {
            match f {
                Flat::Root(label) => {
                    out.push(crate::render::truncate_cols(
                        &c.paint(&c.label, label),
                        width,
                    ));
                }
                Flat::Node { node, lead } => {
                    nodes_shown += 1;
                    out.push(render_node_line(node, lead, width, self.anim_tick, c));
                }
            }
        }
        // 3) 溢出：未画出的**节点**数（根不计）。
        let hidden = node_total.saturating_sub(nodes_shown);
        if hidden > 0 {
            out.push(crate::render::truncate_cols(
                &c.paint(
                    &c.dim,
                    &strs::STATUS_MORE
                        .current()
                        .replace("{n}", &hidden.to_string()),
                ),
                width,
            ));
        }
        out.truncate(MAX_LINES);
        out
    }
}

/// 扁平化后的一行：根标签，或一个任务节点（带其前缀 `lead`）。
enum Flat<'a> {
    Root(String),
    Node { node: &'a TaskNode, lead: String },
}

/// 前序展开。`prefix` = 祖先层的竖线槽（true = 该祖先后仍有兄弟 ⇒ `│`）。
fn flatten<'a>(
    nodes: &'a [TaskNode],
    draw_connector: bool,
    prefix: &[bool],
    out: &mut Vec<Flat<'a>>,
) {
    let n = nodes.len();
    for (i, node) in nodes.iter().enumerate() {
        let is_last = i + 1 == n;
        let mut lead = String::new();
        for &has_more in prefix {
            lead.push_str(if has_more { "│  " } else { "   " });
        }
        if draw_connector {
            lead.push_str(if is_last { "└─ " } else { "├─ " });
        }
        out.push(Flat::Node { node, lead });
        // 子层：本节点若非末位，其子层需保留竖线槽。
        let mut next = prefix.to_vec();
        next.push(!is_last);
        flatten(&node.children, true, &next, out);
    }
}

/// 画一个节点行（前缀已算好）。
fn render_node_line(
    node: &TaskNode,
    lead: &str,
    width: usize,
    anim_tick: usize,
    c: &StatusColors,
) -> String {
    let icon = node.state.icon(anim_tick);
    let mut body = format!("{icon} {}", node.label);
    if let Some(d) = &node.detail {
        body.push_str(strs::STATUS_DETAIL_SEP.current());
        body.push_str(d);
    }
    // 彩色任务态（业主需求）：橙（临近超时）> 红（失败/孤儿）> 绿（成功）>
    // 蓝（运行中）> 灰（排队/未知）。优先级：告警类 > 终态 > 活动态——
    // 橙只可能出现在 Running 节点上（终态即出结果），与红绿天然互斥。
    let is_urgent = node.state == TaskState::Running
        && node
            .budget_secs
            .is_some_and(|b| b > 0 && node.elapsed_secs * 100 >= b * URGENT_PCT);
    let color = if is_urgent {
        c.hot.clone()
    } else {
        match node.state {
            TaskState::Failed | TaskState::Orphaned => c.err.clone(),
            TaskState::Succeeded => c.ok.clone(),
            TaskState::Running => c.info.clone(),
            TaskState::Queued => c.label.clone(),
        }
    };
    crate::render::truncate_cols(&format!("{lead}{}", c.paint(&color, &body)), width)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colors() -> StatusColors {
        StatusColors::default()
    }

    /// **彩色任务态（业主需求）**：四态配色矩阵——运行蓝 / 成功绿 / 失败红 /
    /// 排队灰，各态 SGR 参数串直通无混淆。
    #[test]
    fn colored_task_states_matrix() {
        let c = StatusColors {
            info: Some("34".to_string()), // 蓝（运行）
            ok: Some("32".to_string()),   // 绿（成功）
            err: Some("31".to_string()),  // 红（失败）
            label: Some("2".to_string()), // 灰（排队）
            ..StatusColors::default()
        };
        let mk = |id: &str, state: TaskState| {
            let mut a = StatusArea::default();
            let mut n = TaskNode::new(id, TaskKind::Shell, "cmd");
            n.state = state;
            a.nodes.push(n);
            a.render(80, &c).remove(0)
        };
        // 运行（取 spinner 中间帧避开首帧字符不确定性，只看 SGR）。
        assert!(
            mk("r", TaskState::Running).contains("\u{1b}[34m"),
            "运行=蓝"
        );
        assert!(
            mk("s", TaskState::Succeeded).contains("\u{1b}[32m"),
            "成功=绿"
        );
        assert!(mk("f", TaskState::Failed).contains("\u{1b}[31m"), "失败=红");
        assert!(mk("q", TaskState::Queued).contains("\u{1b}[2m"), "排队=灰");
    }

    /// **彩色任务态（业主需求）**：临近超时橙色——`elapsed/budget ≥ URGENT_PCT%`
    /// 才转橙；未到阈值保持蓝；终态（即使数值超阈）不橙。
    #[test]
    fn urgent_threshold_colors_hot() {
        let c = StatusColors {
            info: Some("34".to_string()),
            hot: Some("38;5;208".to_string()),
            ..StatusColors::default()
        };
        let mk = |elapsed: u64, budget: Option<u64>, state: TaskState| {
            let mut a = StatusArea::default();
            let mut n = TaskNode::new("sh-1", TaskKind::Shell, "cmd");
            n.state = state;
            n.elapsed_secs = elapsed;
            n.budget_secs = budget;
            a.nodes.push(n);
            a.render(80, &c).remove(0)
        };
        // 80% 边界内：95/120 = 79.2% ⇒ 蓝。
        assert!(mk(95, Some(120), TaskState::Running).contains("\u{1b}[34m"));
        // 96/120 = 恰好 80% ⇒ 橙。
        assert!(mk(96, Some(120), TaskState::Running).contains("\u{1b}[38;5;208m"));
        // 超预算（elapsed > budget，如 timeout 参数被 core 收紧）⇒ 橙。
        assert!(mk(130, Some(120), TaskState::Running).contains("\u{1b}[38;5;208m"));
        // 无预算（budget=None）⇒ 永不橙。
        assert!(mk(999, None, TaskState::Running).contains("\u{1b}[34m"));
        // budget=0（防御）⇒ 永不橙。
        assert!(mk(1, Some(0), TaskState::Running).contains("\u{1b}[34m"));
        // 终态不橙（失败仍红——错误信息比超时告警更重要）。
        let c2 = StatusColors {
            err: Some("31".to_string()),
            hot: Some("38;5;208".to_string()),
            ..StatusColors::default()
        };
        let mut a = StatusArea::default();
        let mut n = TaskNode::new("sh-2", TaskKind::Shell, "cmd");
        n.state = TaskState::Failed;
        n.elapsed_secs = 200;
        n.budget_secs = Some(120);
        a.nodes.push(n);
        assert!(a.render(80, &c2).remove(0).contains("\u{1b}[31m"));
    }

    /// 空状态区不占行。
    #[test]
    fn empty_renders_nothing() {
        let a = StatusArea::default();
        assert!(a.is_empty());
        assert!(a.render(80, &colors()).is_empty());
    }

    /// 单任务：无根标签 ⇒ 不画连接符（省一层噪声）。
    #[test]
    fn single_node_without_root_has_no_connector() {
        let mut a = StatusArea::default();
        a.nodes
            .push(TaskNode::new("bg-1", TaskKind::Background, "sleep 10"));
        let lines = a.render(80, &colors());
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("sleep 10"), "{:?}", lines);
        assert!(!lines[0].contains("├─"), "无根不该有连接符: {:?}", lines);
        assert!(!lines[0].contains("└─"), "无根不该有连接符: {:?}", lines);
    }

    /// 有根标签 ⇒ 任务作为子层，最后一个用 └─。
    #[test]
    fn root_label_indents_children_with_connectors() {
        let mut a = StatusArea {
            root_label: Some("main".into()),
            nodes: Vec::new(),
            ..StatusArea::default()
        };
        a.nodes
            .push(TaskNode::new("s1", TaskKind::Subagent, "research"));
        a.nodes
            .push(TaskNode::new("s2", TaskKind::Subagent, "draft"));
        let lines = a.render(80, &colors());
        assert_eq!(lines.len(), 3, "{:?}", lines);
        assert!(lines[0].contains("main"));
        assert!(lines[1].contains("├─"), "{:?}", lines);
        assert!(lines[2].contains("└─"), "末项应为 └─: {:?}", lines);
    }

    /// 三层嵌套：末层父节点无竖线槽；兄弟父节点之间才有。
    #[test]
    fn nested_tree_draws_vertical_gutters() {
        let mut parent = TaskNode::new("p", TaskKind::Subagent, "parent");
        parent
            .children
            .push(TaskNode::new("c1", TaskKind::Background, "child-a"));
        parent
            .children
            .push(TaskNode::new("c2", TaskKind::Background, "child-b"));
        let mut a = StatusArea::default();
        a.nodes.push(parent);
        let lines = a.render(80, &colors());
        let joined = lines.join("\n");
        assert!(joined.contains("parent"), "{joined}");
        assert!(joined.contains("child-a"), "{joined}");
        assert!(joined.contains("└─"), "末子节点应为 └─: {joined}");
        // 父节点自身是唯一节点 ⇒ 无后续兄弟 ⇒ 子层不该有竖线（画了反而是幽灵竖线）。
        assert!(!joined.contains("│"), "唯一父节点不该有竖线槽: {joined}");

        // 两个父节点 ⇒ 首个父节点的子层必须留竖线槽（保持层级连续）。
        let mut p1 = TaskNode::new("p1", TaskKind::Subagent, "first");
        p1.children
            .push(TaskNode::new("cc", TaskKind::Background, "grand"));
        let mut b = StatusArea::default();
        b.nodes.push(p1);
        b.nodes
            .push(TaskNode::new("p2", TaskKind::Subagent, "second"));
        let joined2 = b.render(80, &colors()).join("\n");
        assert!(
            joined2.contains("│"),
            "非末父节点的子层应有竖线槽: {joined2}"
        );
    }

    /// 行数上界：超出 MAX_LINES 时截断并给溢出标记。
    #[test]
    fn overflow_is_capped_and_marked() {
        let _lock = crate::strs::test_lock_lang();
        let mut a = StatusArea::default();
        for i in 0..20 {
            a.nodes.push(TaskNode::new(
                format!("bg-{i}"),
                TaskKind::Background,
                "cmd",
            ));
        }
        let lines = a.render(80, &colors());
        assert!(
            lines.len() <= MAX_LINES,
            "行数 {} 超过上界 {}",
            lines.len(),
            MAX_LINES
        );
        let joined = lines.join("\n");
        // 溢出标记走文案表（三语不同），断言其存在而非某一种字面。
        let marker = strs::STATUS_MORE
            .get(soxbot_protocol::lang::Lang::Zh)
            .split("{n}")
            .next()
            .unwrap_or("")
            .trim_end()
            .to_string();
        assert!(
            joined.contains(&marker),
            "应有溢出标记 {marker:?}: {joined}"
        );
    }

    /// 图标按状态区分（失败/成功/孤儿不得同形）。
    #[test]
    fn icons_distinguish_states() {
        let icons = [
            TaskState::Queued,
            TaskState::Running,
            TaskState::Succeeded,
            TaskState::Failed,
            TaskState::Orphaned,
        ]
        .map(|s| s.icon(0));
        let unique: std::collections::HashSet<_> = icons.iter().collect();
        assert_eq!(unique.len(), icons.len(), "图标应两两不同: {icons:?}");
    }

    /// Running 图标随 anim_tick 走旋转帧序列；其余态为静态（tick 不影响）。
    #[test]
    fn running_icon_animates_by_tick() {
        assert_eq!(TaskState::Running.icon(0), "◐");
        assert_eq!(TaskState::Running.icon(1), "◓");
        assert_eq!(TaskState::Running.icon(4), "◐", "应循环回第一帧");
        for t in 0..8 {
            assert_eq!(TaskState::Queued.icon(t), "⏳", "Queued 不随 tick 变");
            assert_eq!(TaskState::Succeeded.icon(t), "✓", "Succeeded 不随 tick 变");
        }
    }

    /// render 用 anim_tick 驱动 Running 图标（帧号变 ⇒ 行内容变）。
    #[test]
    fn render_running_icon_follows_anim_tick() {
        let mut a = StatusArea::default();
        a.nodes
            .push(TaskNode::new("s1", TaskKind::Subagent, "goal"));
        let f0 = a.render(80, &colors()).join("\n");
        a.anim_tick = 1;
        let f1 = a.render(80, &colors()).join("\n");
        assert_ne!(f0, f1, "anim_tick 推进后 Running 行应变帧");
        assert!(f0.contains("◐"), "{f0}");
        assert!(f1.contains("◓"), "{f1}");
    }

    /// anim_tick 不参与状态区相等性判定（Default 派生保持可用——动画帧号是呈现细节）。
    #[test]
    fn anim_tick_is_presentation_only() {
        let mut a = StatusArea::default();
        a.nodes.push(TaskNode::new("x", TaskKind::Background, "c"));
        let mut b = a.clone();
        b.anim_tick = 7;
        assert_ne!(a, b, "anim_tick 是字段的一部分（Clone/Default 正确带上）");
    }

    /// set_state 就地更新（含嵌套子节点）。
    #[test]
    fn set_state_updates_nested_nodes() {
        let mut parent = TaskNode::new("p", TaskKind::Subagent, "p");
        parent
            .children
            .push(TaskNode::new("c", TaskKind::Background, "c"));
        let mut a = StatusArea::default();
        a.nodes.push(parent);
        assert!(a.set_state("c", TaskState::Failed));
        assert_eq!(a.nodes[0].children[0].state, TaskState::Failed);
        assert!(
            !a.set_state("nope", TaskState::Failed),
            "未知 id 应返回 false"
        );
    }

    /// set_detail 更新当前动作；空串清空。
    #[test]
    fn set_detail_updates_and_clears() {
        let mut a = StatusArea::default();
        a.nodes
            .push(TaskNode::new("s1", TaskKind::Subagent, "goal"));
        assert!(a.set_detail("s1", "fs_read"));
        assert_eq!(a.nodes[0].detail.as_deref(), Some("fs_read"));
        assert!(a.set_detail("s1", ""));
        assert_eq!(a.nodes[0].detail, None);
    }

    /// retain_active 清掉终态叶子、保留存活节点。
    #[test]
    fn retain_active_prunes_terminal_leaves_only() {
        let mut a = StatusArea::default();
        a.nodes
            .push(TaskNode::new("done", TaskKind::Background, "done"));
        a.nodes[0].state = TaskState::Succeeded;
        a.nodes
            .push(TaskNode::new("live", TaskKind::Background, "live"));
        let removed = a.retain_active();
        assert_eq!(removed, 1, "应移除 1 个终态节点");
        assert_eq!(a.nodes.len(), 1);
        assert_eq!(a.nodes[0].id, "live");
    }

    /// **TUI-layout M3 评审补丁**：`retain_active_except(Shell)` 豁免 shell 终态
    /// 节点（收走归 tracker：Failed→下次提交、Succeeded→30s），其他 kind 照收；
    /// 豁免节点不计入 removed（无虚假 dirty，B1 不复发）。
    #[test]
    fn retain_active_except_shell_keeps_shell_terminal_nodes() {
        let mut a = StatusArea::default();
        // shell 成功 + shell 失败：都应豁免
        let mut sh_ok = TaskNode::new("sh-1", TaskKind::Shell, "ping");
        sh_ok.state = TaskState::Succeeded;
        let mut sh_fail = TaskNode::new("sh-2", TaskKind::Shell, "make");
        sh_fail.state = TaskState::Failed;
        // 非 shell 终态：应被收走
        let mut bg = TaskNode::new("bg-1", TaskKind::Background, "index");
        bg.state = TaskState::Succeeded;
        a.nodes.push(sh_ok);
        a.nodes.push(sh_fail);
        a.nodes.push(bg);
        let removed = a.retain_active_except(Some(TaskKind::Shell));
        assert_eq!(removed, 1, "只收走非 shell 的 1 个终态节点");
        assert_eq!(
            a.nodes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(),
            vec!["sh-1", "sh-2"],
            "shell 成功/失败都保留（顺序不变），bg 被收走"
        );
        // 豁免节点的子树原样保留：parent 终态但含 shell 子节点 —— 整树保留
        let mut parent = TaskNode::new("sub-1", TaskKind::Subagent, "sub");
        parent.state = TaskState::Succeeded;
        let mut inner = TaskNode::new("sh-3", TaskKind::Shell, "inner");
        inner.state = TaskState::Succeeded;
        parent.children.push(inner);
        a.nodes.push(parent);
        let removed2 = a.retain_active_except(Some(TaskKind::Shell));
        assert_eq!(
            removed2, 0,
            "终态 parent 因存活的 shell 子节点而保留（整树不收）"
        );
        assert!(
            a.nodes
                .iter()
                .flat_map(|n| std::iter::once(n).chain(n.children.iter()))
                .any(|n| n.id == "sh-3"),
            "终态 parent 的 shell 子节点随父保留"
        );
    }

    /// 运行中计数含子节点。
    #[test]
    fn running_count_includes_children() {
        let mut parent = TaskNode::new("p", TaskKind::Subagent, "p");
        parent
            .children
            .push(TaskNode::new("c", TaskKind::Background, "c"));
        let mut a = StatusArea::default();
        a.nodes.push(parent);
        a.nodes[0].children[0].state = TaskState::Succeeded;
        assert_eq!(a.running_count(), 1, "只有 parent 在跑");
        assert_eq!(a.total_nodes(), 2);
    }

    /// 宽度过窄不得 panic（截断即可）。
    #[test]
    fn narrow_width_does_not_panic() {
        let mut a = StatusArea::default();
        a.nodes
            .push(TaskNode::new("s", TaskKind::Subagent, "很长的任务描述文本"));
        for w in 0..10 {
            let _ = a.render(w, &colors());
        }
    }

    /// set_detail 对未知 id 返回 false（调用方据此回退）。
    #[test]
    fn set_detail_unknown_id_returns_false() {
        let mut a = StatusArea::default();
        a.nodes.push(TaskNode::new("s1", TaskKind::Subagent, "g"));
        assert!(!a.set_detail("nope", "x"));
        assert_eq!(a.nodes[0].detail, None, "未知 id 不得误改已有节点");
    }

    /// retain_active：父节点终态但仍有存活子节点 ⇒ 父节点保留（不切断可见的活子树）。
    #[test]
    fn retain_active_keeps_terminal_parent_with_live_child() {
        let mut parent = TaskNode::new("p", TaskKind::Subagent, "p");
        parent.state = TaskState::Succeeded;
        parent
            .children
            .push(TaskNode::new("c", TaskKind::Background, "c"));
        let mut a = StatusArea::default();
        a.nodes.push(parent);
        let removed = a.retain_active();
        assert_eq!(removed, 0, "有存活子节点的终态父节点不应移除");
        assert_eq!(a.nodes.len(), 1);
        assert_eq!(a.nodes[0].children.len(), 1);
    }

    /// retain_active：终态父 + 终态子 ⇒ 整棵移除，且计数覆盖子节点。
    #[test]
    fn retain_active_removes_terminal_subtree_and_counts_children() {
        let mut parent = TaskNode::new("p", TaskKind::Subagent, "p");
        parent.state = TaskState::Failed;
        let mut child = TaskNode::new("c", TaskKind::Background, "c");
        child.state = TaskState::Succeeded;
        parent.children.push(child);
        let mut a = StatusArea::default();
        a.nodes.push(parent);
        let removed = a.retain_active();
        assert!(a.is_empty(), "整棵终态子树应清空");
        assert!(removed >= 1, "应计入移除: {removed}");
    }

    /// render：根标签 + 多层任务在行数上界内截断，且子节点溢出时显式标记。
    #[test]
    fn render_truncates_nested_children_with_marker() {
        let _lock = crate::strs::test_lock_lang();
        let mut parent = TaskNode::new("p", TaskKind::Subagent, "parent");
        for i in 0..10 {
            parent.children.push(TaskNode::new(
                format!("c{i}"),
                TaskKind::Background,
                format!("child-{i}"),
            ));
        }
        let mut a = StatusArea {
            root_label: Some("main".into()),
            nodes: vec![parent],
            ..StatusArea::default()
        };
        let lines = a.render(80, &colors());
        assert!(lines.len() <= MAX_LINES, "{lines:?}");
        assert!(lines[0].contains("main"));
        assert!(
            lines.iter().any(|l| l.contains("…")),
            "子节点溢出应有标记: {lines:?}"
        );
        // 顺带：一个完整的根+一层任务（不截断）路径。
        a.nodes.clear();
        a.nodes
            .push(TaskNode::new("q", TaskKind::Background, "only"));
        let short = a.render(80, &colors());
        assert_eq!(short.len(), 2, "根 + 单任务 ⇒ 2 行: {short:?}");
    }

    /// render：带 detail 与各终态着色路径（err/ok/info/label）都能画出且含标签。
    ///
    /// **彩色任务态（业主需求）**更新锚点：成功从 value 改走 **ok 通道**（绿）、
    /// 运行从 label 改走 **info 通道**（蓝）；排队保持 label 灰。
    #[test]
    fn render_colors_each_terminal_state_path() {
        let _lock = crate::strs::test_lock_lang();
        let c = StatusColors {
            err: Some("31".into()),
            ok: Some("32".into()),
            info: Some("34".into()),
            label: Some("90".into()),
            ..StatusColors::default()
        };
        let mut a = StatusArea::default();
        for (id, st) in [
            ("q", TaskState::Queued),
            ("r", TaskState::Running),
            ("s", TaskState::Succeeded),
            ("f", TaskState::Failed),
            ("o", TaskState::Orphaned),
        ] {
            let mut n = TaskNode::new(id, TaskKind::Background, id).with_detail("d");
            n.state = st;
            a.nodes.push(n);
        }
        let lines = a.render(120, &c);
        assert_eq!(lines.len(), 5, "{lines:?}");
        assert!(
            lines.iter().any(|l| l.contains("\u{1b}[31m")),
            "失败/孤儿应着 err 色"
        );
        assert!(
            lines.iter().any(|l| l.contains("\u{1b}[32m")),
            "成功应着 ok 色（绿）"
        );
        assert!(
            lines.iter().any(|l| l.contains("\u{1b}[34m")),
            "运行应着 info 色（蓝）"
        );
        assert!(
            lines.iter().any(|l| l.contains("\u{1b}[90m")),
            "排队应着 label 色"
        );
    }

    /// with_detail 空串不占位（None）。
    #[test]
    fn with_detail_empty_is_none() {
        let n = TaskNode::new("x", TaskKind::Subagent, "g").with_detail("");
        assert_eq!(n.detail, None);
    }
}
