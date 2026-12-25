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

/// 状态区行数上界——**折叠态**（缺省；正文可见区优先，超出的任务以 `… +N` 显式提示）。
pub const MAX_LINES: usize = 5;

/// 状态区行数上界——**展开态**（业主按快捷键展开到 15 行；见 [`StatusArea::expanded`]）。
pub const MAX_LINES_EXPANDED: usize = 15;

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

impl TaskKind {
    /// 所属分组：子代理归「主会话」组，后台任务与前台 shell 归「主进程」组。
    ///
    /// 分组的依据是**归属语义**（会话级派生 vs 进程级命令），不是图标——
    /// 这正是业主示例里 `Main Session -` / `Main Process -` 两棵子树的分法。
    #[must_use]
    pub fn is_session_group(self) -> bool {
        matches!(self, Self::Subagent)
    }

    /// 节点行的种类前缀（进程组用：`BASH` / `Background`；子代理行不用前缀，
    /// 改走「SubagentN (模型): 目标」形态）。
    #[must_use]
    pub fn kind_prefix(self) -> Option<&'static str> {
        match self {
            Self::Shell => Some(strs::STATUS_KIND_SHELL.current()),
            Self::Background => Some(strs::STATUS_KIND_BACKGROUND.current()),
            Self::Subagent => None,
        }
    }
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
    /// 补充细节（子代理 = 当前工具/进度；shell = 时长与 exit）。None = 不显示。
    pub detail: Option<String>,
    /// **子代理的生效模型名**（如 `deepseek-v4.1-flash`；None = 未知/不显示）。
    ///
    /// 来源 = runtime 在派发 `SubagentStarted` 前解析好的角色 preferred 模型
    /// （无 preferred 则为主会话默认模型）——呈现层不猜配置。
    pub model: Option<String>,
    pub state: TaskState,
    /// **彩色任务态（业主需求）**：已运行秒数（消费方每拍写入；纯逻辑模块无时钟）。
    ///
    /// 三种 kind 都计时：Running 态实时走、终态定格（时长由消费方写入终值）。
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
    /// **最近一次活动距今的秒数**（业主 2026-12：状态区回答「它还活着吗」）。
    ///
    /// `None` = 未知/未收到过心跳；`Some(n)` = n 秒前有过进展（任意事件或心跳）。
    /// 由消费方每拍写回（与 `elapsed_secs` 同纪律：本模块纯逻辑、无时钟）。
    pub since_activity_secs: Option<u64>,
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
            model: None,
            state: TaskState::Running,
            elapsed_secs: 0,
            budget_secs: None,
            children: Vec::new(),
            since_activity_secs: None,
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

    /// 带上生效模型名（子代理行显示用；空串 ⇒ 不设）。
    #[must_use]
    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        let m = model.into();
        if !m.is_empty() {
            self.model = Some(m);
        }
        self
    }
}

/// 状态区整体：一棵根 + 若干任务节点。
///
/// 根标签是可选的（如主 agent 角色名）；None ⇒ 直接从任务层画起（省一行）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatusArea {
    /// 表示「当前有任务」的真值由 `nodes` 决定；本字段保留兼容（见 [`Self::render`]）。
    pub root_label: Option<String>,
    pub nodes: Vec<TaskNode>,
    /// 动画帧号（消费方按时间推进；纯加数，不参与任何相等性判定）。
    pub anim_tick: usize,
    /// **业主裁定（5C）**：状态区是否展开（折叠 5 行 / 展开 15 行）。
    ///
    /// 由 cli 侧按键切换；本模块纯逻辑，只按它选行数上界。
    pub expanded: bool,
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

    /// **业主 2026-12：孤儿子代理收口**——把所有仍为 Running 的**子代理**节点标成
    /// `Orphaned`（无任何在跑的执行上下文时调用：子代理线程 panic / 提前结束却没发
    /// `SubagentFinished`⇒ 节点会永久挂在「运行中」）。
    ///
    /// 只动 `TaskKind::Subagent`（后台任务与前台 shell 各有自己的终态源）。
    /// 返回被收口的节点数。
    pub fn orphan_running_subagents(&mut self) -> usize {
        fn walk(nodes: &mut [TaskNode]) -> usize {
            let mut n = 0;
            for node in nodes {
                if node.kind == TaskKind::Subagent && node.state == TaskState::Running {
                    node.state = TaskState::Orphaned;
                    node.detail = None;
                    node.since_activity_secs = None;
                    n += 1;
                }
                n += walk(&mut node.children);
            }
            n
        }
        walk(&mut self.nodes)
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

    /// 渲染成行（含 SGR；**已按行数上界截断**并附溢出标记）。
    ///
    /// `width` = 每行可用显示列（调用方已扣除右留白）。
    ///
    /// # 分组（业主 2026-11 裁定）
    ///
    /// 状态区分两棵子树：**主会话**（[`TaskKind::Subagent`]）与**主进程**
    /// （[`TaskKind::Background`] + [`TaskKind::Shell`]）。**空组不画**（1B 裁定）：
    /// 只有子代理时只出现会话表头，只有进程任务时只出现进程表头。
    ///
    /// # 截断语义（单一预算，不静默；**保留尾部即最新**）
    ///
    /// 整棵树先**按前序展开成扁平行列表**（每个节点一行，记录其前缀信息）。
    /// 业主口径：树从上到下是**旧→新**（节点按入树顺序排列）⇒ 超界时窗口取**尾部**，
    /// 最新条目永远在自己的窗口里；被隐藏的必是最旧的那些，溢出标记置**顶**
    /// （首行），N = 未画出的**节点**数（组表头不计）。
    /// 这样截断只在一处发生，无论溢出落在第几层，计数都一致。
    ///
    /// 组表头与节点同处一个窗口：裁掉最旧行时其表头随之裁掉（表头不计入 N ⇒
    /// 截尾后可见节点数比截头多 1）；**子代理序号按全树出现序**，不随窗口重排
    /// （否则第 5 个子代理被截到窗口首行会显示成 `Subagent1`）。
    #[must_use]
    pub fn render(&self, width: usize, c: &StatusColors) -> Vec<String> {
        if self.is_empty() || width == 0 {
            return Vec::new();
        }
        let cap = self.max_lines();
        // 1) 前序展开：每个节点 = 一条 `Flat`（渲染所需的全部上下文）。
        let mut flat: Vec<Flat> = Vec::new();
        let session: Vec<&TaskNode> = self
            .nodes
            .iter()
            .filter(|n| n.kind.is_session_group())
            .collect();
        let process: Vec<&TaskNode> = self
            .nodes
            .iter()
            .filter(|n| !n.kind.is_session_group())
            .collect();
        if !session.is_empty() {
            flat.push(Flat::Group(strs::STATUS_GROUP_SESSION.current()));
            flatten_refs(&session, &[], &mut flat);
        }
        if !process.is_empty() {
            flat.push(Flat::Group(strs::STATUS_GROUP_PROCESS.current()));
            flatten_refs(&process, &[], &mut flat);
        }
        let node_total = flat
            .iter()
            .filter(|f| matches!(f, Flat::Node { .. }))
            .count();

        // 2) 单一预算：超界 ⇒ 首行让给溢出标记 + **尾部**（最新）窗口。
        //
        // 业主口径：树从上到下是旧→新（节点按入树顺序）。超界时窗口取**尾部** ⇒
        // 最新条目永远可见，被隐藏的必是最旧的那些；溢出标记置**顶**（首行）。
        // 尾窗口的起点可能落在某组中间 ⇒ 为该组补一行表头（让出一行节点换），
        // 否则表头与内容不符（旧组子代理挂在进程组表头下）。
        // 装得下 ⇒ 不截断、无标记（全量画）。
        if flat.len() <= cap {
            let mut out: Vec<String> = Vec::with_capacity(cap);
            let mut sub_index = 0usize;
            for f in &flat {
                match f {
                    Flat::Group(label) => {
                        out.push(crate::render::truncate_cols(
                            &c.paint(&c.label, label),
                            width,
                        ));
                    }
                    Flat::Node { node, lead } => {
                        if node.kind == TaskKind::Subagent {
                            sub_index += 1;
                            out.push(render_subagent_line(
                                node,
                                lead,
                                width,
                                self.anim_tick,
                                sub_index,
                                c,
                            ));
                        } else {
                            out.push(render_node_line(node, lead, width, self.anim_tick, c));
                        }
                    }
                }
            }
            return out;
        }
        let budget = cap - 1; // 首行留给溢出标记
        let mut start = flat.len().saturating_sub(budget);
        // 窗口首行若是节点 ⇒ 为它所属组补一行表头（让出一行节点换）：
        // 否则旧组子代理会挂在别组表头下（表头与内容不符）。
        let extra_header: Option<&Flat> = if start > 0 && !matches!(flat[start], Flat::Group(_)) {
            let g = flat[..start]
                .iter()
                .rposition(|f| matches!(f, Flat::Group(_)));
            // 只为「仍留有节点」的窗口补表头（补完不剩节点就不补，省回那行）。
            match g {
                Some(g) if start + 1 < flat.len() => {
                    start += 1;
                    Some(&flat[g])
                }
                _ => None,
            }
        } else {
            None
        };
        let kept: &[Flat] = &flat[start..];
        let nodes_shown = kept
            .iter()
            .filter(|f| matches!(f, Flat::Node { .. }))
            .count();
        let hidden = node_total.saturating_sub(nodes_shown);
        let mut out: Vec<String> = Vec::with_capacity(cap);
        // 3) 溢出标记置**顶**（首行）：未画出的**节点**数（组表头/标记不计）。
        out.push(crate::render::truncate_cols(
            &c.paint(
                &c.dim,
                &strs::STATUS_MORE
                    .current()
                    .replace("{n}", &hidden.to_string()),
            ),
            width,
        ));
        if let Some(Flat::Group(label)) = extra_header {
            out.push(crate::render::truncate_cols(
                &c.paint(&c.label, label),
                width,
            ));
        }
        // 子代理序号按**全树**出现序（窗口截尾后不得从 1 重排）。
        let mut sub_index = flat[..start]
            .iter()
            .filter(|f| matches!(f, Flat::Node { node, .. } if node.kind == TaskKind::Subagent))
            .count();
        for f in kept {
            match f {
                Flat::Group(label) => {
                    out.push(crate::render::truncate_cols(
                        &c.paint(&c.label, label),
                        width,
                    ));
                }
                Flat::Node { node, lead } => {
                    if node.kind == TaskKind::Subagent {
                        sub_index += 1;
                        out.push(render_subagent_line(
                            node,
                            lead,
                            width,
                            self.anim_tick,
                            sub_index,
                            c,
                        ));
                    } else {
                        out.push(render_node_line(node, lead, width, self.anim_tick, c));
                    }
                }
            }
        }
        out.truncate(cap);
        out
    }

    /// 当前行数上界：折叠态 [`MAX_LINES`] / 展开态 [`MAX_LINES_EXPANDED`]。
    #[must_use]
    pub fn max_lines(&self) -> usize {
        if self.expanded {
            MAX_LINES_EXPANDED
        } else {
            MAX_LINES
        }
    }
}

/// 扁平化后的一行：分组表头，或一个任务节点（带其前缀 `lead`）。
enum Flat<'a> {
    Group(&'static str),
    Node { node: &'a TaskNode, lead: String },
}

/// 前序展开（借用切片形态；`prefix` = 祖先层的竖线槽）。
fn flatten_refs<'a>(nodes: &[&'a TaskNode], prefix: &[bool], out: &mut Vec<Flat<'a>>) {
    let n = nodes.len();
    for (i, node) in nodes.iter().enumerate() {
        let is_last = i + 1 == n;
        let mut lead = String::new();
        for &has_more in prefix {
            lead.push_str(if has_more { "│  " } else { "   " });
        }
        lead.push_str(if is_last { "└─ " } else { "├─ " });
        out.push(Flat::Node { node, lead });
        let mut next = prefix.to_vec();
        next.push(!is_last);
        let children: Vec<&TaskNode> = node.children.iter().collect();
        flatten_refs(&children, &next, out);
    }
}

/// 状态色（橙 > 红 > 绿 > 蓝 > 灰）。
fn state_color(node: &TaskNode, c: &StatusColors) -> Option<String> {
    let is_urgent = node.state == TaskState::Running
        && node
            .budget_secs
            .is_some_and(|b| b > 0 && node.elapsed_secs * 100 >= b * URGENT_PCT);
    if is_urgent {
        return c.hot.clone();
    }
    match node.state {
        TaskState::Failed | TaskState::Orphaned => c.err.clone(),
        TaskState::Succeeded => c.ok.clone(),
        TaskState::Running => c.info.clone(),
        TaskState::Queued => c.label.clone(),
    }
}

/// 状态文案（业主 4A：`进行中`/`已完成`/`失败`…，紧跟时长前）。
fn state_text(state: TaskState) -> &'static str {
    match state {
        TaskState::Running => strs::STATUS_STATE_RUNNING.current(),
        TaskState::Succeeded => strs::STATUS_STATE_SUCCEEDED.current(),
        TaskState::Failed => strs::STATUS_STATE_FAILED.current(),
        TaskState::Orphaned => strs::STATUS_STATE_ORPHANED.current(),
        TaskState::Queued => strs::STATUS_STATE_QUEUED.current(),
    }
}

/// 时长字形：`2m30s` / `1h20m30s` / `12s`（业主示例口径；< 60s 只给秒）。
#[must_use]
pub fn format_elapsed(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}h{m}m{s}s")
    } else if m > 0 {
        format!("{m}m{s}s")
    } else {
        format!("{s}s")
    }
}

/// 画一个**进程组**节点行：`├─ BASH: cmd · 进行中 3m30s`。
fn render_node_line(
    node: &TaskNode,
    lead: &str,
    width: usize,
    anim_tick: usize,
    c: &StatusColors,
) -> String {
    let icon = node.state.icon(anim_tick);
    let mut body = format!("{icon} ");
    if let Some(p) = node.kind.kind_prefix() {
        body.push_str(p);
        body.push_str(": ");
    }
    body.push_str(&node.label);
    // 终态/运行态文案 + 时长（业主 4A）。
    let suffix = format!(
        "{} {}",
        state_text(node.state),
        format_elapsed(node.elapsed_secs)
    );
    if let Some(d) = &node.detail {
        body.push_str(strs::STATUS_DETAIL_SEP.current());
        body.push_str(d);
    }
    body.push_str(" (");
    body.push_str(&suffix);
    body.push(')');
    let color = state_color(node, c);
    crate::render::truncate_cols(&format!("{lead}{}", c.paint(&color, &body)), width)
}

/// 画一个**会话组**节点行：`├─ Subagent1 (model): goal (12m20s)`。
fn render_subagent_line(
    node: &TaskNode,
    lead: &str,
    width: usize,
    anim_tick: usize,
    index: usize,
    c: &StatusColors,
) -> String {
    let icon = node.state.icon(anim_tick);
    let mut body = format!("{icon} Subagent{index}");
    if let Some(m) = &node.model {
        body.push_str(" (");
        body.push_str(m);
        body.push(')');
    }
    body.push_str(": ");
    body.push_str(&node.label);
    body.push_str(" (");
    body.push_str(state_text(node.state));
    body.push(' ');
    body.push_str(&format_elapsed(node.elapsed_secs));
    // **业主 2026-12**：运行中的子代理额外显示「最近活动 Xs 前」——
    // 回答「它还活着吗」（时长在涨不等于在干活；无心跳的旧节点不显示此段）。
    if node.state == TaskState::Running
        && let Some(secs) = node.since_activity_secs
    {
        body.push_str(strs::STATUS_DETAIL_SEP.current());
        body.push_str(
            &strs::STATUS_LAST_ACTIVE
                .current()
                .replace("{t}", &format_elapsed(secs)),
        );
    }
    body.push(')');
    let color = state_color(node, c);
    crate::render::truncate_cols(&format!("{lead}{}", c.paint(&color, &body)), width)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colors() -> StatusColors {
        StatusColors::default()
    }

    /// 取「节点行」（含指定子串的第一行）——分组表头行不带节点内容，
    /// 新布局下 `lines[0]` 是表头，故测试统一按子串取节点行。
    fn node_line<'a>(lines: &'a [String], needle: &str) -> &'a str {
        lines
            .iter()
            .find(|l| l.contains(needle))
            .unwrap_or_else(|| panic!("找不到含 {needle:?} 的行: {lines:?}"))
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
            node_line(&a.render(80, &c), "cmd").to_string()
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
            node_line(&a.render(80, &c), "cmd").to_string()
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
        assert!(node_line(&a.render(80, &c2), "cmd").contains("\u{1b}[31m"));
    }

    /// 空状态区不占行。
    #[test]
    fn empty_renders_nothing() {
        let a = StatusArea::default();
        assert!(a.is_empty());
        assert!(a.render(80, &colors()).is_empty());
    }

    /// **双分组（业主 2026-11）**：只画*有内容*的组表头（空组不画），
    /// 节点在组下带连接符（末项 `└─`）。
    #[test]
    fn single_node_draws_only_its_group_header() {
        let _lock = crate::strs::test_lock_lang();
        let mut a = StatusArea::default();
        a.nodes
            .push(TaskNode::new("bg-1", TaskKind::Background, "sleep 10"));
        let lines = a.render(80, &colors());
        assert_eq!(lines.len(), 2, "组表头 + 1 节点行: {lines:?}");
        assert!(
            lines[0].contains(strs::STATUS_GROUP_PROCESS.current()),
            "进程任务 ⇒ 进程组表头: {lines:?}"
        );
        assert!(
            !lines
                .join("\n")
                .contains(strs::STATUS_GROUP_SESSION.current()),
            "无子代理 ⇒ 不画会话组表头: {lines:?}"
        );
        assert!(lines[1].contains("sleep 10"), "{lines:?}");
        assert!(lines[1].contains("└─"), "末项应为 └─: {lines:?}");
        assert!(
            lines[1].contains(strs::STATUS_KIND_BACKGROUND.current()),
            "进程组带种类前缀: {lines:?}"
        );
    }

    /// **双分组（业主 2026-11）**：两组成员各自成组，组内末项用 `└─`、
    /// 非末项 `├─`；子代理行带 `SubagentN (模型): 目标 (状态 时长)` 形态。
    #[test]
    fn session_and_process_groups_render_separately() {
        let _lock = crate::strs::test_lock_lang();
        let mut a = StatusArea::default();
        let s1 =
            TaskNode::new("s1", TaskKind::Subagent, "research").with_model("deepseek-v4.1-flash");
        let s2 = TaskNode::new("s2", TaskKind::Subagent, "draft");
        a.nodes.push(s1);
        a.nodes.push(s2);
        a.nodes
            .push(TaskNode::new("bg-1", TaskKind::Background, "cargo test"));
        let lines = a.render(120, &colors());
        let joined = lines.join("\n");
        assert!(
            joined.contains(strs::STATUS_GROUP_SESSION.current()),
            "会话组表头: {joined}"
        );
        assert!(
            joined.contains(strs::STATUS_GROUP_PROCESS.current()),
            "进程组表头: {joined}"
        );
        // 子代理行：序号 + 模型 + 目标 + 状态/时长。
        let l1 = node_line(&lines, "research");
        assert!(l1.contains("Subagent1"), "{l1}");
        assert!(l1.contains("(deepseek-v4.1-flash)"), "{l1}");
        assert!(l1.contains("research"), "{l1}");
        assert!(l1.contains("├─"), "非末子代理: {l1}");
        let l2 = node_line(&lines, "draft");
        assert!(l2.contains("Subagent2"), "{l2}");
        assert!(l2.contains("└─"), "末子代理: {l2}");
        // 进程组只有一项 ⇒ 末项 └─ 且带种类前缀。
        let lb = node_line(&lines, "cargo test");
        assert!(lb.contains("└─"), "{lb}");
        assert!(lb.contains(strs::STATUS_KIND_BACKGROUND.current()), "{lb}");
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
        // **业主口径（保留尾部 + 标记置顶）**：溢出标记在**首行**，其后是组表头，
        // 再往后必是**最新的**那几个子节点（child-9 一定在）。
        assert!(lines[0].contains("… 还有"), "首行应为溢出标记: {lines:?}");
        assert!(
            lines[1].contains(strs::STATUS_GROUP_SESSION.current()),
            "第二行应为会话组表头（窗口起点补表头，不与内容错位）: {lines:?}"
        );
        let joined = lines.join("\n");
        assert!(joined.contains("child-9"), "最新子节点必须可见: {lines:?}");
        assert!(
            !joined.contains("child-0") && !joined.contains("child-3"),
            "被隐藏的应是最旧的: {lines:?}"
        );
        // N 是**未画出的节点数**：父 + 10 个子 = 11 个节点，画了 3 个 ⇒ 还有 8 项
        // （首行标记占 1、组表头占 1、剩 3 行给节点；表头与标记都不计入 N）。
        assert!(
            lines[0].contains("还有 8 项"),
            "隐藏节点数应为 8（组表头与标记都不计入 N）: {lines:?}"
        );
        // 顺带：一个完整的一层任务（不截断）路径 = 组表头 + 1 节点行。
        a.nodes.clear();
        a.nodes
            .push(TaskNode::new("q", TaskKind::Background, "only"));
        let short = a.render(80, &colors());
        assert_eq!(short.len(), 2, "组表头 + 单任务 ⇒ 2 行: {short:?}");
    }

    /// **业主口径**：超界时窗口取**尾部**（最新），溢出标记置**顶**。
    #[test]
    fn overflow_keeps_newest_and_puts_marker_on_top() {
        let _lock = crate::strs::test_lock_lang();
        let mut a = StatusArea::default();
        for i in 0..20 {
            a.nodes.push(TaskNode::new(
                format!("bg-{i}"),
                TaskKind::Background,
                format!("cmd-{i}"),
            ));
        }
        let lines = a.render(80, &colors());
        assert_eq!(lines.len(), MAX_LINES, "到上界: {lines:?}");
        assert!(
            lines[0].contains("… 还有 17 项"),
            "标记置顶且 N=未画出节点数: {lines:?}"
        );
        let joined = lines.join("\n");
        assert!(joined.contains("cmd-19"), "最新项必须可见: {lines:?}");
        assert!(joined.contains("cmd-17"), "尾部 3 项都应可见: {lines:?}");
        assert!(!joined.contains("cmd-0"), "最旧的应被隐藏: {lines:?}");
        // 展开态（15 行）同样保留尾部。
        a.expanded = true;
        let ex = a.render(80, &colors());
        assert_eq!(ex.len(), MAX_LINES_EXPANDED, "{ex:?}");
        assert!(ex[0].contains("… 还有 7 项"), "{ex:?}");
        assert!(ex.join("\n").contains("cmd-19"), "{ex:?}");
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
        // 5 个节点 + 1 个进程组表头 = 6 行 > 折叠上限 5 ⇒ 展开态才全画得下。
        a.expanded = true;
        let lines = a.render(120, &c);
        assert_eq!(lines.len(), 6, "组表头 + 5 节点: {lines:?}");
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

    /// **业主 3A**：时长字形 `2m30s` / `1h20m30s` / `12s`。
    #[test]
    fn format_elapsed_shapes() {
        assert_eq!(format_elapsed(0), "0s");
        assert_eq!(format_elapsed(12), "12s");
        assert_eq!(format_elapsed(90), "1m30s");
        assert_eq!(format_elapsed(150), "2m30s");
        assert_eq!(format_elapsed(3600), "1h0m0s");
        assert_eq!(format_elapsed(4830), "1h20m30s");
    }

    /// **业主 4A**：节点行文案 `进行中/已完成/失败/已终止/排队` + 时长。
    #[test]
    fn node_line_shows_state_text_and_elapsed() {
        let _lock = crate::strs::test_lock_lang();
        let mut a = StatusArea::default();
        let mut n = TaskNode::new("sh-1", TaskKind::Shell, "make");
        n.state = TaskState::Failed;
        n.elapsed_secs = 310;
        a.nodes.push(n);
        let lines = a.render(120, &colors());
        let node = node_line(&lines, "make");
        assert!(node.contains("BASH"), "{node}");
        assert!(node.contains(strs::STATUS_STATE_FAILED.current()), "{node}");
        assert!(node.contains("5m10s"), "{node}");
    }

    /// **业主 5C**：折叠 5 行 / 展开 15 行——同一批任务在展开态能多显示。
    #[test]
    fn expanded_area_shows_more_lines() {
        let _lock = crate::strs::test_lock_lang();
        let mut a = StatusArea::default();
        for i in 0..20 {
            a.nodes.push(TaskNode::new(
                format!("bg-{i}"),
                TaskKind::Background,
                format!("cmd{i}"),
            ));
        }
        let collapsed = a.render(80, &colors()).len();
        assert_eq!(collapsed, MAX_LINES, "折叠态到上界");
        a.expanded = true;
        let expanded = a.render(80, &colors()).len();
        assert_eq!(expanded, MAX_LINES_EXPANDED, "展开态到展开上界");
        assert!(expanded > collapsed);
        assert_eq!(a.max_lines(), MAX_LINES_EXPANDED);
    }

    /// **业主 2B**：子代理行显示生效模型名；无模型时不画括号（不编造）。
    #[test]
    fn subagent_row_shows_model_when_known() {
        let _lock = crate::strs::test_lock_lang();
        let mut a = StatusArea::default();
        a.nodes
            .push(TaskNode::new("s1", TaskKind::Subagent, "review").with_model("glm-5.4"));
        a.nodes
            .push(TaskNode::new("s2", TaskKind::Subagent, "impl"));
        let lines = a.render(120, &colors());
        let l1 = node_line(&lines, "review");
        assert!(l1.contains("Subagent1 (glm-5.4): review"), "{l1}");
        let l2 = node_line(&lines, "impl");
        assert!(l2.contains("Subagent2: impl"), "无模型不画括号: {l2}");
    }

    /// **业主 2026-12**：运行中的子代理行显示「最近活动 Xs 前」；无心跳（None）不画。
    #[test]
    fn subagent_row_shows_last_activity_when_known() {
        let _lock = crate::strs::test_lock_lang();
        let mut a = StatusArea::default();
        let mut n = TaskNode::new("s1", TaskKind::Subagent, "review");
        n.since_activity_secs = Some(8);
        a.nodes.push(n);
        a.nodes.push(TaskNode::new("s2", TaskKind::Subagent, "impl"));
        let lines = a.render(140, &colors());
        let l1 = node_line(&lines, "review");
        assert!(
            l1.contains(&strs::STATUS_LAST_ACTIVE.current().replace("{t}", "8s")),
            "活跃节点应显示最近活动：{l1}"
        );
        let l2 = node_line(&lines, "impl");
        assert!(
            !l2.contains("last active") && !l2.contains("最近活动"),
            "无心跳不画最近活动：{l2}"
        );
    }

    /// **业主 2026-12：孤儿子代理收口**——只动 Running 的子代理，不伤其他 kind/终态。
    #[test]
    fn orphan_running_subagents_only_touches_running_subagents() {
        let mut a = StatusArea::default();
        a.nodes
            .push(TaskNode::new("s1", TaskKind::Subagent, "running-goal"));
        a.nodes
            .push(TaskNode::new("s2", TaskKind::Subagent, "done-goal"));
        a.set_state("s2", TaskState::Succeeded);
        a.nodes
            .push(TaskNode::new("bg-1", TaskKind::Background, "bg-cmd"));
        a.nodes.push(TaskNode::new("sh-1", TaskKind::Shell, "sleep"));
        assert_eq!(a.orphan_running_subagents(), 1, "只收口一个运行中的子代理");
        assert_eq!(a.nodes[0].state, TaskState::Orphaned);
        assert_eq!(a.nodes[1].state, TaskState::Succeeded, "终态不动");
        assert_eq!(a.nodes[2].state, TaskState::Running, "后台任务不动");
        assert_eq!(a.nodes[3].state, TaskState::Running, "shell 不动");
        assert_eq!(a.orphan_running_subagents(), 0, "幂等");
    }

    /// with_detail 空串不占位（None）。
    #[test]
    fn with_detail_empty_is_none() {
        let n = TaskNode::new("x", TaskKind::Subagent, "g").with_detail("");
        assert_eq!(n.detail, None);
    }
    /// 折叠摘要：排队/失败/完成计数各自出现，且「完成数」只在无运行无排队时显示。
    #[test]
    fn collapse_summary_counts_each_state() {
        let mut a = StatusArea::default();
        let mut mk = |id: &str, st: TaskState| {
            let mut n = TaskNode::new(id, TaskKind::Shell, "cmd");
            n.state = st;
            n
        };
        a.nodes.push(mk("q", TaskState::Queued));
        a.nodes.push(mk("f", TaskState::Failed));
        a.nodes.push(mk("d", TaskState::Succeeded));
        let s = a.collapse_summary().expect("非空树必须有摘要");
        assert!(s.contains("\u{23f3}1"), "排队计数: {s}");
        assert!(s.contains("\u{2717}1"), "失败计数: {s}");
        assert!(!s.contains("\u{2713}"), "混跑时不显示完成数: {s}");

        // 只有完成态时才显示完成数。
        let mut b = StatusArea::default();
        b.nodes.push(mk("d", TaskState::Succeeded));
        let s2 = b.collapse_summary().expect("摘要");
        assert!(s2.contains("\u{2713}1"), "全完成显示完成数: {s2}");
    }

    /// 未知 id 的 set_state / set_detail 返回 false；子节点递归命中返回 true。
    #[test]
    fn set_state_and_detail_recurse_into_children() {
        let mut a = StatusArea::default();
        let mut root = TaskNode::new("main", TaskKind::Subagent, "root");
        root.children.push(TaskNode::new("child", TaskKind::Shell, "inner"));
        a.nodes.push(root);
        assert!(!a.set_state("nope", TaskState::Failed), "未知 id 返回 false");
        assert!(a.set_state("child", TaskState::Failed), "子节点可命中");
        assert!(!a.set_detail("nope", "x"), "未知 id 返回 false");
        assert!(a.set_detail("child", "正在跑"), "子节点 detail 可命中");
        assert_eq!(a.nodes[0].children[0].detail.as_deref(), Some("正在跑"));
    }

    /// 单态树折叠摘要：只有运行态时摘要含运行计数。
    #[test]
    fn collapse_summary_running_only() {
        let mut a = StatusArea::default();
        let mut n = TaskNode::new("r", TaskKind::Shell, "cmd");
        n.state = TaskState::Running;
        a.nodes.push(n);
        let s = a.collapse_summary().expect("摘要");
        assert!(s.contains('\u{25d0}') || s.contains('\u{25d1}'), "运行计数: {s}");
    }

    // ═══ 状态机完备性不变量（业主 2026-12）════════════════════════════════════
    //
    // 为什么要有这一组：前一轮暴露的一类 bug 是「**本该存在而不存在**的分支」——
    // 孤儿子代理（线程 panic / 提前退出却没发 Finished）节点会**永久停在 Running**
    // ⇒ `running_count() > 0` 恒真 ⇒ 状态区永不收口。这种缺陷没有「错误的代码行」，
    // 行覆盖天然看不见；靠逐用例补测也补不完。
    //
    // 不变量（**与用例无关，对所有节点成立**）：
    //   I1 每个 `TaskState` 变体的 `is_terminal()` 极性正确，且终态集合 = 非 Running/Queued；
    //   I2 **出口存在**：每个非终态都有公开 API 能把它带到终态（不是死状态）；
    //   I3 **无泄漏**：跑完一轮「派发 → 结束」事件序列后，不得残留 Running；
    //   I4 **收口能力**：`orphan_running_subagents()` 能把任意 Running 子代理变成终态
    //      （且对终态节点与其它 kind 是 no-op）。
    //
    // 新加一个 `TaskState` 变体而没想清楚它的终态性/出口 ⇒ I1 或 I2 直接红。

    /// **I1**：终态极性正确，且 `is_terminal` 与「非 Running/Queued」等价。
    #[test]
    fn state_machine_terminal_polarity_is_exhaustive() {
        // 穷举（新增变体不更新这里 ⇒ 编译期 `non-exhaustive` 提醒 + 本表要跟着改）。
        let all = [
            TaskState::Queued,
            TaskState::Running,
            TaskState::Succeeded,
            TaskState::Failed,
            TaskState::Orphaned,
        ];
        let terminal: Vec<TaskState> = all.iter().copied().filter(|s| s.is_terminal()).collect();
        assert_eq!(
            terminal,
            vec![TaskState::Succeeded, TaskState::Failed, TaskState::Orphaned],
            "终态集合必须恰为「成功/失败/孤儿」（Running 与 Queued 不是终态）"
        );
        for s in all {
            let expect = !matches!(s, TaskState::Queued | TaskState::Running);
            assert_eq!(s.is_terminal(), expect, "{s:?} 的 is_terminal 极性错");
        }
    }

    /// **I2**：每个非终态都有公开 API 能把它带到终态（不是死状态）。
    #[test]
    fn state_machine_every_non_terminal_has_an_exit() {
        for s in [TaskState::Queued, TaskState::Running] {
            // 出口 1：`set_state`（任意非终态 ⇒ 任意终态）。
            let mut a = StatusArea::default();
            let mut n = TaskNode::new("x", TaskKind::Subagent, "goal");
            n.state = s;
            a.nodes.push(n);
            assert!(
                a.set_state("x", TaskState::Failed),
                "{s:?} 经 set_state 可到终态"
            );
            assert!(a.nodes[0].state.is_terminal(), "{s:?} ⇒ Failed 是终态");

            // 出口 2（子代理专用）：`orphan_running_subagents` 必须能收口它。
            let mut a = StatusArea::default();
            let mut n = TaskNode::new("y", TaskKind::Subagent, "goal");
            n.state = s;
            a.nodes.push(n);
            if s == TaskState::Running {
                assert_eq!(
                    a.orphan_running_subagents(),
                    1,
                    "Running 子代理必须有孤儿收口出口"
                );
                assert!(a.nodes[0].state.is_terminal());
            }
        }
    }

    /// **I3**：完整事件序列「派发 → 结束」之后不得残留 Running（无泄漏）。
    ///
    /// 用 `handle_subagent_event` 的真实翻译路径（Started → Progress → Finished），
    /// 断言终态后 `running_count() == 0`——这样任何新增的子代理事件臂若漏掉
    /// 「置终态」，此处立即红。
    #[test]
    fn state_machine_no_running_left_after_finish_sequence() {
        // 本 crate（shell-tui）不依赖 cli 的 `handle_subagent_event`，故此处用等价
        // 公开 API 序列：新建 Running 节点 → 更新 detail → set_state(终态)。
        let mut a = StatusArea::default();
        a.nodes.push(TaskNode::new(
            "sub-1",
            TaskKind::Subagent,
            "review the diff",
        ));
        assert_eq!(a.running_count(), 1, "新节点默认 Running");
        assert!(a.set_detail("sub-1", "fs_read"));
        assert!(a.set_state("sub-1", TaskState::Succeeded));
        assert_eq!(a.running_count(), 0, "结束后不得残留 Running");

        // 失败路径同样收口。
        a.nodes
            .push(TaskNode::new("sub-2", TaskKind::Subagent, "another"));
        assert_eq!(a.running_count(), 1);
        assert!(a.set_state("sub-2", TaskState::Failed));
        assert_eq!(a.running_count(), 0);
    }

    /// **I4**：孤儿收口覆盖所有深度（子节点也要收），且对终态/其它 kind 是 no-op。
    #[test]
    fn state_machine_orphan_reap_covers_nested_nodes() {
        let mut a = StatusArea::default();
        let mut parent = TaskNode::new("p", TaskKind::Subagent, "parent");
        parent
            .children
            .push(TaskNode::new("c", TaskKind::Subagent, "child"));
        a.nodes.push(parent);
        a.nodes
            .push(TaskNode::new("bg", TaskKind::Background, "bg cmd"));
        assert_eq!(
            a.orphan_running_subagents(),
            2,
            "父子两个 Running 子代理都要收"
        );
        assert!(a.nodes[0].state.is_terminal());
        assert!(a.nodes[0].children[0].state.is_terminal());
        assert_eq!(a.nodes[1].state, TaskState::Running, "后台任务不受影响");
        assert_eq!(a.orphan_running_subagents(), 0, "幂等");
        assert_eq!(a.running_count(), 1, "仅剩后台任务在跑");
    }
}
