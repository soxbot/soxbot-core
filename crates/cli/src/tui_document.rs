//! 自绘文档模型（#142 DOC-1）：**文档 → 视口 → 帧** 里的唯一可变状态。
//!
//! 与 regular 模式的根本差别：regular 把渲染结果**写出去就定稿**（进终端原生
//! scrollback，落盘即不可改写——ADR-023 **D-14**）；本模块把**内容**留在内存里，
//! 需要时**重新渲染**成行 ⇒ 折叠/换宽度/换主题都能整屏重排（Epic #142 的目标）。
//!
//! 块的两类存法（这是本设计的要点）：
//!
//! - [`Block::Tool`] **结构化**（name/args/结果）：`ctrl+o` 折展 ⇒ **重新渲染**本块，
//!   因而**历史块**也随 `ctrl+o` 改变形态（D-14 的正面解）；
//! - [`Block::Text`] / [`Block::Thinking`] 存**源文本**（不是已渲染字符串）：
//!   主题/宽度变化时重新走 markdown 管线（AC-1-5）。
//!
//! 渲染**复用**既有呈现函数（`markdown::render_committed_block_colored` /
//! `render::indent_output` / `tui_style::barify` / `tool_render::render_block`），
//! 与 regular 落盘路径**同源** ⇒ 同一内容两种模式观感一致（AC-1-6 的基础）。

use soxbot_core::i18n::Key;
use soxbot_shell_tui::render;
use soxbot_shell_tui::{markdown, screen};

/// 工具块的**结果**（所有权版本）。
///
/// `tool_render::ToolOutcome` 借 `&str`（渲染期瞬时用），文档要长期持有 ⇒ 另立
/// 自有类型；`summary` 由 [`Block::Tool`] 归一。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolDone {
    /// 成功（`false` ⇒ 错误背景 + 错误正文）。
    pub ok: bool,
    /// 结果正文（工具输出原文，截断由渲染层按预览上限做）。
    pub summary: String,
    /// 耗时毫秒（`0` = 无数据 ⇒ 不显示）。
    pub duration_ms: u64,
}

/// 文档块。
#[derive(Debug, Clone)]
pub enum Block {
    /// 文本块（助手流式文本 / 系统提示 / 斜杠回显）：**存源文本**。
    Text {
        /// 源文本（含行尾 `\n`；渲染时才决定结构/配色/宽度）。
        source: String,
    },
    /// 思考块：**存源文本**；`ctrl+t` 决定整块是否出屏。
    /// `duration_ms` = 思考耗时（0 = 无数据 ⇒ 不显示）。
    Thinking {
        /// 源文本。
        source: String,
        /// 耗时毫秒（0 = 无数据 ⇒ badge 行不显示耗时）。
        duration_ms: u64,
    },
    /// 用户输入块：独立成块 + `userMessageBg` 背景区分。
    User {
        /// 源文本（用户输入原文）。
        source: String,
    },
    /// 工具块：**结构化**（可重新渲染 ⇒ 折展对历史块生效）。
    Tool {
        /// 工具名。
        name: String,
        /// 模型原始参数（渲染层负责摘要形态）。
        args: serde_json::Value,
        /// `Some` = 已结束（成败/正文/耗时）；`None` = 执行中（`toolPendingBg`）。
        done: Option<ToolDone>,
        /// **#167 S3**：开始时刻（`None` = 未知/回放，不显示已运行时长）。
        ///
        /// `done.is_none()` 时渲染层据此每帧推进「已运行 Xs」；`done.is_some()` 后
        /// 改用 [`ToolDone::duration_ms`]（终态口径不变，见 TC-OBS-7）。
        started_at: Option<std::time::Instant>,
    },
    /// **#232 M4**：子代理块（`RunEvent::Subagent*` 的历史渲染）。
    ///
    /// 与 `Tool` 同款「结构化 + 可重新渲染」：`state` 由 `None`（运行中）→
    /// `Some(ok)`（收尾）——回放里**未收尾**的标「已中断」（同 Tool 的收尾口径）。
    Subagent {
        /// 子代理 id（`SubagentStarted.id`）。
        id: String,
        /// 角色名（`None` = 无角色，继承主 agent 缺省）。
        role: Option<String>,
        /// 子任务描述（首行摘要）。
        goal: String,
        /// 三态：`None` = 运行中；`Some(None)` = 未收尾（回放里未配对 ⇒ 已中断）；
        /// `Some(Some(ok))` = 已收尾（`ok` 真值）。
        ///
        /// **为什么三态**：二态（`Option<bool>`）里「未收尾」与「失败」都会是
        /// `Some(false)` ⇒ 渲染上一律 `failed`，会把「已中断」说成「失败」
        /// （实测踩到，见 `m4_subagent_and_bgtask_blocks_render_their_state`）。
        done: Option<Option<bool>>,
        /// **#232 M4**：最近一次进度（工具名；`None` = 无进度）。
        last_tool: Option<String>,
    },
    /// **#232 M4**：后台任务块（`RunEvent::BackgroundTask*` 的历史渲染）。
    BgTask {
        /// 任务 id。
        task_id: String,
        /// 命令串（首行摘要）。
        command: String,
        /// 终态：`None` = 运行中；`Some(Ok(exit_code))` = 正常结束；
        /// `Some(Err(cause))` = 失败/孤儿/被取消。
        done: Option<Result<i32, String>>,
    },
}

/// **行缓存**（#142 DOC-6）：把 [`TuiDocument::render_lines`] 的结果按**失效键**缓存，
/// 键未变即**复用**——消解 ADR-024 **D-38**（此前每帧无条件全量重渲染；万块实测 53.6 ms/帧）。
///
/// 失效键 = `(文档版本, 宽度, home, 呈现态版本)`：文档任何改动/宽度变化/home 变化/主题或色彩
/// 模式变化（`tui_theme::revision()`）/色觉开关（`tui_style::enabled()`）都会使键不同。
///
/// **#166-perf**：帧级缓存已被 per-block 缓存取代（`render_lines_cached`），RowCache 现在
/// 只保留 `lines` 作为 `&[String]` 借用的载体，`renders` 供测试断言。
#[derive(Debug, Default)]
pub struct RowCache {
    lines: Vec<String>,
    renders: u64,
}

/// **per-block 渲染缓存**（#166-perf 根治输入卡顿）：每个块独立缓存渲染结果，
/// 只有内容变化的块才重渲染——流式期间每帧渲染复杂度从 O(会话总文本) 降到 O(当前块增量)。
///
/// 失效条件：块内容变化（`version` 变）、全局态变化（宽度/主题/折叠/home）。
#[derive(Debug, Default, Clone)]
struct BlockCache {
    /// 上次渲染时的失效键。
    key: Option<BlockCacheKey>,
    /// 渲染结果行。
    lines: Vec<String>,
}

/// per-block 缓存失效键。
#[derive(Debug, PartialEq, Eq, Clone)]
struct BlockCacheKey {
    /// 块内容版本（`push_text` 等改动 +1）。
    version: u64,
    /// 渲染宽度。
    width: usize,
    /// `home`（路径缩写依据）。
    home: Option<String>,
    /// 呈现态版本（主题 + 色彩模式）。
    theme: u64,
    /// 呈现态版本（生效语言；`T3 第六片`）。
    ///
    /// ★ 必须进缓存键：文案按语种取词，语种变了而键不变 ⇒ 缓存命中 ⇒ **旧语种残留**
    ///   （`/settings set lang ja` 后界面仍显示中文）。这与 `theme` 同理。
    lang: u64,
    /// 色觉开关。
    enabled: bool,
    /// 全局折叠态：工具展开。
    tools_expanded: bool,
    /// 全局折叠态：思考隐藏。
    thinking_hidden: bool,
}

impl RowCache {
    /// 新缓存（空 ⇒ 首次必渲染）。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 取文档行——**#166-perf**：直接委托 `render_lines_cached`（per-block 增量缓存）。
    /// RowCache 自身不再做帧级缓存——per-block 缓存已在 `render_lines_cached` 内完成，
    /// 空闲帧（无 push）时所有块命中缓存，零渲染开销。
    /// `renders` 统计**实际重渲染的块数**（命中为 0，全量首次为 blocks.len()）。
    ///
    /// **#166-perf-flat**：空闲帧（零块重渲染）时直接返回 `&doc.cached_all_lines`，
    /// 跳过全量 String clone（900 行会话 = 每帧省 900 次 clone）。
    pub fn lines<'a>(
        &'a mut self,
        doc: &'a mut TuiDocument,
        width: usize,
        home: Option<&str>,
    ) -> &'a [String] {
        let rendered_blocks = doc.render_lines_cached(width, home);
        self.renders = self.renders.wrapping_add(rendered_blocks as u64);
        if rendered_blocks == 0 {
            // 空闲帧：所有块命中缓存，`doc.cached_all_lines` 已含完整行集——直接借用。
            &doc.cached_all_lines
        } else {
            // 有块重渲染：同步到 RowCache.lines 以保持借用存活。
            self.lines.clone_from(&doc.cached_all_lines);
            &self.lines
        }
    }

    /// 真实重渲染次数（测试/台账用：命中不得 +1）。
    #[must_use]
    pub fn renders(&self) -> u64 {
        self.renders
    }
}

/// 自绘文档：块序列 + 两个**文档级**折叠态。
///
/// 折叠态放在文档上（不是活动区上）是本期的关键：`ctrl+o` / `ctrl+t` 改变的是
/// **整份文档**的渲染形态 ⇒ 已落盘的历史块随之重排。
#[derive(Debug, Clone, Default)]
pub struct TuiDocument {
    blocks: Vec<Block>,
    /// **#166-perf**：与 `blocks` 平行的 per-block 渲染缓存。
    /// `push_*` / `finish_tool` 只让**对应块**的 version+1（不再全量 `touch()`），
    /// `render_lines` 逐块检查缓存命中——历史块直接复用。
    block_versions: Vec<u64>,
    /// per-block 渲染缓存（与 blocks 平行；None 或 key 不匹配则重渲染）。
    block_caches: Vec<BlockCache>,
    /// **#166-perf-flat**：扁平行缓存——所有 per-block 缓存命中时直接复用，跳过全量 clone。
    /// 任何块重渲染都会重建（`render_lines_cached` 内 `clear` + `extend`）。
    cached_all_lines: Vec<String>,
    /// **#166-perf-flat**：`cached_all_lines` 是否已与当前所有块缓存同步。
    /// 空闲帧（全命中）时设为 true，跳过重建——直接返回已有行集，零 clone。
    cached_all_lines_valid: bool,
    /// **#166-perf-flat**：上次渲染的参数（宽度/主题/home/enabled/折叠态）——
    /// 参数变化时即使无 mutation 也需重建（缓存键含这些字段）。
    cached_width: usize,
    cached_theme_rev: u64,
    cached_lang_rev: u64,
    cached_enabled: bool,
    cached_home: Option<String>,
    cached_tools_expanded: bool,
    cached_thinking_hidden: bool,
    tools_expanded: bool,
    thinking_hidden: bool,
    /// 全局版本号（全局态变化时 +1：`set_thinking_hidden`/`set_tools_expanded`/主题）。
    /// 仅用于触发 per-block 缓存的**全局态部分**失效，不再作为 RowCache 的主失效键。
    global_version: u64,
    /// **backlog#6**：提问锚点——每个 `Block::User` 块渲染后**首行**在扁平行集中的
    /// 绝对行号（升序；随 `render_lines_cached` 重建同步刷新）。
    /// 只存**渲染行号**而非块号：提问跳转是「滚到那一行」，与块边界解耦。
    prompt_rows: Vec<usize>,
}

impl TuiDocument {
    /// 全局版本号（全局态变化的标记，不再作为主缓存键）。
    /// 保留 pub 供 RowCache 兼容（但 RowCache 现在用 per-block 缓存，此值仅供调试）。
    #[must_use]
    pub fn version(&self) -> u64 {
        self.global_version
    }

    /// 记一次**全局态**改动（折叠/主题）——触发所有块的缓存失效。
    fn touch_global(&mut self) {
        self.global_version = self.global_version.wrapping_add(1);
        self.cached_all_lines_valid = false;
    }

    /// 记一次**单块**内容改动——只让指定块的 version+1。
    fn touch_block(&mut self, idx: usize) {
        if let Some(v) = self.block_versions.get_mut(idx) {
            *v = v.wrapping_add(1);
        }
        self.cached_all_lines_valid = false;
    }

    /// 记一次**末尾块**内容改动（流式 `push_text` 合并进末尾 Text block 的常见路径）。
    fn touch_last(&mut self) {
        if !self.blocks.is_empty() {
            let idx = self.blocks.len() - 1;
            self.touch_block(idx);
        }
    }

    /// 新文档：工具折叠、思考可见（与活动区初值同口径）。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 追加文本源：**并入末尾文本块**（流式增量不该裂成无数块），
    /// 末尾不是文本块则新建。
    pub fn push_text(&mut self, source: &str) {
        if source.is_empty() {
            return;
        }
        match self.blocks.last_mut() {
            Some(Block::Text { source: s }) => {
                s.push_str(source);
                self.touch_last(); // 只让末尾块失效
            }
            _ => {
                self.blocks.push(Block::Text {
                    source: source.to_string(),
                });
                self.block_versions.push(1);
                self.block_caches.push(BlockCache::default());
                self.cached_all_lines_valid = false;
            }
        }
    }

    /// 追加思考块（各自成块：`ctrl+t` 是文档级开关，但保留块边界便于后续按块折叠）。
    /// `duration_ms` = 思考耗时（0 = 无数据 ⇒ badge 行不显示耗时）。
    pub fn push_thinking(&mut self, source: &str, duration_ms: u64) {
        if source.is_empty() {
            return;
        }
        self.blocks.push(Block::Thinking {
            source: source.to_string(),
            duration_ms,
        });
        self.block_versions.push(1);
        self.block_caches.push(BlockCache::default());
        self.cached_all_lines_valid = false;
    }

    /// 追加用户输入块（独立成块 + `userMessageBg` 背景区分）。
    pub fn push_user(&mut self, source: &str) {
        if source.is_empty() {
            return;
        }
        self.blocks.push(Block::User {
            source: source.to_string(),
        });
        self.block_versions.push(1);
        self.block_caches.push(BlockCache::default());
        self.cached_all_lines_valid = false;
    }

    /// 追加工具块（已结束或执行中都走这里；执行中的块随后由 [`Self::finish_tool`] 补结果）。
    ///
    /// **#167 S3**：`done.is_none()`（执行中）⇒ 记 `started_at = now`，供渲染层
    /// 每帧推进「已运行 Xs」；`done.is_some()`（终态）⇒ `None`（耗时取 `done.duration_ms`）。
    pub fn push_tool(&mut self, name: &str, args: serde_json::Value, done: Option<ToolDone>) {
        let started_at = done.is_none().then(std::time::Instant::now);
        self.push_tool_inner(name, args, done, started_at);
    }

    /// 追加**已指定开始时刻**的工具块（测试/回放用；`Since` = 回溯时刻）。
    pub fn push_tool_since(
        &mut self,
        name: &str,
        args: serde_json::Value,
        started_at: Option<std::time::Instant>,
    ) {
        self.push_tool_inner(name, args, None, started_at);
    }

    /// 追加工具块并**显式指定开始时刻**（`flush_live` 从活块落盘时用——保住
    /// 执行中的「已运行」读数，不因换块归零）。
    pub fn push_tool_with_started_at(
        &mut self,
        name: &str,
        args: serde_json::Value,
        done: Option<ToolDone>,
        started_at: Option<std::time::Instant>,
    ) {
        self.push_tool_inner(name, args, done, started_at);
    }

    fn push_tool_inner(
        &mut self,
        name: &str,
        args: serde_json::Value,
        done: Option<ToolDone>,
        started_at: Option<std::time::Instant>,
    ) {
        self.blocks.push(Block::Tool {
            name: name.to_string(),
            args,
            done,
            started_at,
        });
        self.block_versions.push(1);
        self.block_caches.push(BlockCache::default());
        self.cached_all_lines_valid = false;
    }

    /// 给**最后一个**同名未结束工具块补结果（跑完时调用）；无匹配则追加新块。
    pub fn finish_tool(&mut self, name: &str, done: ToolDone) {
        for i in (0..self.blocks.len()).rev() {
            if let Block::Tool {
                name: n,
                done: d @ None,
                started_at,
                ..
            } = &mut self.blocks[i]
                && n == name
            {
                *d = Some(done);
                // #167 S3：终态口径回 `duration_ms` ⇒ 不再需要活动时刻。
                *started_at = None;
                self.touch_block(i); // 只让这个块失效
                return;
            }
        }
        self.push_tool(name, serde_json::Value::Null, Some(done));
    }

    /// 回放收尾：把所有仍未结束的工具块标为**已中断**（进程退出时工具未收尾，
    /// journal 里只有 `tool.call.started`、没有配对的 `tool.call.finished`）。
    ///
    /// 判据与实时路径的差别：实时执行中是「将完成」，回放里永远不会再完成——
    /// 若不标，文档会把历史工具块永久渲染为「执行中」，误导为「还在跑」。
    /// 标为失败终态（错误背景 + 本地化说明）即诚实交付：无结果、不猜。
    pub fn mark_unfinished_tools_interrupted(&mut self) {
        let summary = Key::TuiToolInterrupted.get(crate::tui_style::lang());
        for i in 0..self.blocks.len() {
            if let Block::Tool {
                done: d @ None,
                started_at,
                ..
            } = &mut self.blocks[i]
            {
                *d = Some(ToolDone {
                    ok: false,
                    summary: summary.to_string(),
                    duration_ms: 0,
                });
                *started_at = None;
                self.touch_block(i);
            }
        }
    }

    /// **#232 M4**：回放收尾——**未收尾**的子代理/后台任务块标「已中断」
    /// （与 [`Self::mark_unfinished_tools_interrupted`] 同一收尾口径：回放里它们
    /// 永远不会再完成，不标会误导为「还在跑」）。
    pub fn mark_unfinished_subagents_and_tasks_interrupted(&mut self) {
        for i in 0..self.blocks.len() {
            let unfinished = matches!(
                &self.blocks[i],
                Block::Subagent { done: None, .. } | Block::BgTask { done: None, .. }
            );
            if unfinished {
                match &mut self.blocks[i] {
                    Block::Subagent { done, .. } => *done = Some(None),
                    Block::BgTask { done, .. } => {
                        *done = Some(Err(
                            Key::TuiSubagentInterrupted
                                .get(crate::tui_style::lang())
                                .to_string(),
                        ));
                    }
                    _ => {}
                }
                self.touch_block(i);
            }
        }
    }

    /// **#232 M4**：追加子代理块（`SubagentStarted`）。
    pub fn push_subagent(&mut self, id: &str, role: Option<String>, goal: String) {
        self.blocks.push(Block::Subagent {
            id: id.to_string(),
            role,
            goal,
            done: None,
            last_tool: None,
        });
        self.block_versions.push(1);
        self.block_caches.push(BlockCache::default());
        self.cached_all_lines_valid = false;
    }

    /// **#232 M4**：记子代理的最近进度工具（`SubagentProgress`）——更新**最后一个**
    /// 同 id 的块；无匹配则忽略（不新造块）。
    pub fn note_subagent_tool(&mut self, id: &str, tool: &str) {
        for i in (0..self.blocks.len()).rev() {
            if let Block::Subagent {
                id: bid,
                last_tool,
                ..
            } = &mut self.blocks[i]
                && bid == id
            {
                *last_tool = Some(tool.to_string());
                self.touch_block(i);
                return;
            }
        }
    }

    /// **#232 M4**：给**最后一个**同 id 的子代理块收尾（`SubagentFinished`）。
    pub fn finish_subagent(&mut self, id: &str, ok: bool) {
        for i in (0..self.blocks.len()).rev() {
            if let Block::Subagent {
                id: bid,
                done: d @ None,
                ..
            } = &mut self.blocks[i]
                && bid == id
            {
                *d = Some(Some(ok));
                self.touch_block(i);
                return;
            }
        }
    }

    /// **#232 M4**：追加后台任务块（`BackgroundTaskQueued` / `Started`）。
    ///
    /// **同一个 `task_id` 只建一块**（ADR-145 §4 登记的那条）：真实事件流里
    /// `Queued`（并发满排队）与 `Started`（随后启动）会**先后到达同一个 task_id**
    /// ——此前两次 `push` 会建两个块（历史里同一条后台任务出现两次）。
    /// 现在：已有同 id 块 ⇒ **只更新 command**（若新串非空），不新建。
    pub fn push_bgtask(&mut self, task_id: &str, command: &str) {
        for i in (0..self.blocks.len()).rev() {
            if let Block::BgTask {
                task_id: bid,
                command: cmd,
                ..
            } = &mut self.blocks[i]
                && bid == task_id
            {
                if !command.is_empty() && cmd != command {
                    *cmd = command.to_string();
                    self.touch_block(i);
                }
                return;
            }
        }
        self.blocks.push(Block::BgTask {
            task_id: task_id.to_string(),
            command: command.to_string(),
            done: None,
        });
        self.block_versions.push(1);
        self.block_caches.push(BlockCache::default());
        self.cached_all_lines_valid = false;
    }

    /// **#232 M4**：给**最后一个**同 id 的后台任务块收尾。
    pub fn finish_bgtask(&mut self, task_id: &str, result: Result<i32, String>) {
        for i in (0..self.blocks.len()).rev() {
            if let Block::BgTask {
                task_id: bid,
                done: d @ None,
                ..
            } = &mut self.blocks[i]
                && bid == task_id
            {
                *d = Some(result);
                self.touch_block(i);
                return;
            }
        }
    }

    /// 块数（测试/台账用）。
    #[must_use]
    pub fn block_count(&self) -> usize {
        self.blocks.len()
    }

    /// **backlog#6**：提问锚点行号（升序；最近一次 [`Self::render_lines_cached`] 重建的
    /// 快照——重建前为空，调用方须先渲染再查询，主循环顺序天然满足）。
    #[must_use]
    pub fn prompt_rows(&self) -> &[usize] {
        &self.prompt_rows
    }

    /// **backlog#6**：锚点行内容快照（**同一缓存代**的行集——测试用；
    /// 与 `render_lines` 不同源，不受并发全局态（主题/lang）切换影响，保证「锚点行
    /// 内容断言」与「锚点记录」出自同一次重建，无 flaky 面）。
    #[cfg(test)]
    pub(crate) fn cached_line(&self, row: usize) -> Option<&str> {
        self.cached_all_lines.get(row).map(String::as_str)
    }

    /// **backlog#6**：提问跳转的**行号定位**（纯函数；`cur` = 当前视口顶行）。
    ///
    /// pi `tui.altScreen.previousPrompt/nextPrompt` 语义：跳到**当前视口之前（后）**
    /// 最近的提问锚点行；无锚点 / 无更早（更晚）锚点 ⇒ `None`（视口不动）。
    pub fn prompt_jump(&self, rows: &[usize], cur: usize, prev: bool) -> Option<usize> {
        if rows.is_empty() {
            return None;
        }
        if prev {
            // 上一条：严格小于 cur 的最大锚点。
            rows.iter().rev().find(|&&r| r < cur).copied()
        } else {
            // 下一条：严格大于 cur 的最小锚点。
            rows.iter().find(|&&r| r > cur).copied()
        }
    }

    /// 工具块数。
    #[must_use]
    pub fn tool_count(&self) -> usize {
        self.blocks
            .iter()
            .filter(|b| matches!(b, Block::Tool { .. }))
            .count()
    }

    /// 思考块数。
    #[must_use]
    pub fn thinking_count(&self) -> usize {
        self.blocks
            .iter()
            .filter(|b| matches!(b, Block::Thinking { .. }))
            .count()
    }

    /// 是否有内容。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// 工具是否展开。
    #[must_use]
    pub fn tools_expanded(&self) -> bool {
        self.tools_expanded
    }

    /// 思考块是否隐藏。
    #[must_use]
    pub fn thinking_hidden(&self) -> bool {
        self.thinking_hidden
    }

    /// 置工具展开态（与活动区开关同步）。
    pub fn set_tools_expanded(&mut self, on: bool) {
        self.tools_expanded = on;
        self.touch_global();
    }

    /// 置思考隐藏态。
    pub fn set_thinking_hidden(&mut self, on: bool) {
        self.thinking_hidden = on;
        self.touch_global();
    }

    /// 翻转工具展开态；返回受影响的**工具块数**（提示行「N 块已折叠」用）。
    pub fn toggle_tools(&mut self) -> usize {
        self.tools_expanded = !self.tools_expanded;
        self.touch_global();
        self.tool_count()
    }

    /// 翻转思考隐藏态；返回受影响的**思考块数**。
    pub fn toggle_thinking(&mut self) -> usize {
        self.thinking_hidden = !self.thinking_hidden;
        self.touch_global();
        self.thinking_count()
    }

    /// **#142 DOC-5**：从 **journal 回放**（pi 在 resume 时重建 transcript）。
    ///
    /// 按 `seq` 归并「消息」与「事件」（两类共用会话内单调序号 ⇒ 顺序即真实时序）：
    ///
    /// - `User` 消息 ⇒ 用户条（复用 [`crate::tui_style::bar`]，与实时提交**同一渲染**）；
    /// - `Assistant` / `System` / `Tool` 消息 ⇒ 文本块（存**源文本**）；
    /// - `tool.call.started` ⇒ 工具块（执行中）；`tool.call.finished` ⇒ 补全对应块
    ///   （#136 TUI-1 起工具结果/耗时随事件落盘 ⇒ 回放能还原工具块形态）；
    /// - 其它事件（`round.*` / `node.*` / `run.*`）⇒ 忽略。
    ///
    /// 图像消息（#125 `MessageBlock::Image`）回放为**一行占位文本**（本仓不渲染位图 = ADR-024 **D-48**）。
    #[must_use]
    pub fn from_journal(
        messages: &[soxbot_core::session::MessageRecord],
        events: &[soxbot_core::session::EventRecord],
    ) -> Self {
        enum Item<'a> {
            Msg(&'a soxbot_core::session::MessageRecord),
            Ev(&'a soxbot_core::session::EventRecord),
        }
        let mut items: Vec<(u64, Item)> = messages
            .iter()
            .map(|m| (m.seq, Item::Msg(m)))
            .chain(events.iter().map(|e| (e.seq, Item::Ev(e))))
            .collect();
        items.sort_by_key(|(seq, _)| *seq);

        let mut doc = Self::new();
        for (_, item) in items {
            match item {
                Item::Msg(m) => {
                    use soxbot_core::session::{MessageBlock, Role};
                    if m.role == Role::User {
                        doc.push_user(&m.text);
                        continue;
                    }
                    if m.blocks.is_empty() {
                        let body = if m.text.ends_with('\n') || m.text.is_empty() {
                            m.text.clone()
                        } else {
                            format!("{}\n", m.text)
                        };
                        doc.push_text(&body);
                        continue;
                    }
                    // #125：含块消息以 `blocks` 为权威（保序）。
                    for b in &m.blocks {
                        match b {
                            MessageBlock::Text { text } => {
                                doc.push_text(&format!("{}\n", text.trim_end_matches('\n')));
                            }
                            MessageBlock::Image(r) => {
                                let what = r
                                    .path
                                    .clone()
                                    .unwrap_or_else(|| format!("inline {}", r.mime));
                                doc.push_text(
                                    &Key::TuiImageReplayPlaceholder
                                        .render(crate::tui_style::lang(), &[&what]),
                                );
                            }
                        }
                    }
                }
                Item::Ev(e) => match e.kind.as_str() {
                    "tool.call.started" => {
                        let name = e.payload["name"].as_str().unwrap_or("tool").to_string();
                        let args = e.payload.get("args").cloned().unwrap_or_default();
                        doc.push_tool(&name, args, None);
                    }
                    "tool.call.finished" => {
                        let name = e.payload["name"].as_str().unwrap_or("tool").to_string();
                        let ok = e.payload["ok"].as_bool().unwrap_or(false);
                        let summary = e.payload["summary"].as_str().unwrap_or("").to_string();
                        let duration_ms = e.payload["duration_ms"].as_u64().unwrap_or(0);
                        doc.finish_tool(
                            &name,
                            ToolDone {
                                ok,
                                summary,
                                duration_ms,
                            },
                        );
                    }
                    _ => {}
                },
            }
        }
        // 回放收尾：未配对的 `tool.call.started` ⇒ 标「已中断」而非「执行中」
        // （回放里它们永远不会再完成——不标会误导为「还在跑」）。
        doc.mark_unfinished_tools_interrupted();
        doc
    }

    /// **#232 M4**：由**事件流**（`RunEvent`）建文档 —— 协议回放的**两段式**第一段。
    ///
    /// # 为什么要有它
    ///
    /// 本地 journal 回放走 [`Self::from_journal`]（读 `MessageRecord`/`EventRecord`）。
    /// 协议模式下的回放拿到的是**反投影出来的 `RunEvent` 流**（[`crate::protocol_runner::decode`]）。
    /// 两条来源**同一套块模型**（文本 / 思考 / 工具块），所以历史渲染形态一致：
    /// 工具块**可折叠**、thinking 有背景块 —— 而不是 ADR-142 那样的纯文本行。
    ///
    /// # 折法（与 `from_journal` 的 `Item::Ev` 分支同一套调用）
    ///
    /// * `TextDelta(t)` ⇒ `push_text`（**并入末尾文本块**，与流式增量同语义）；
    /// * `ReasoningDelta(t)` ⇒ `push_thinking(t, 0)`（耗时 wire 不承载 ⇒ 0 = 不显示）；
    /// * `ToolStarted{name,args}` ⇒ `push_tool(name, args, None)`；
    /// * `ToolFinished{name,ok,summary,duration_ms}` ⇒ `finish_tool(name, ToolDone{…})`；
    /// * `SubagentStarted/Progress/Finished` 与 `BackgroundTask*` ⇒ **不建块**（它们不是
    ///   历史正文块，`from_journal` 也不建；要显示得另立块类型 —— 本轮不做）；
    /// * 其余（`Finished` / `RoundStarted` / `Usage` / …）⇒ 跳过。
    ///
    /// 收尾调 [`Self::mark_unfinished_tools_interrupted`]——回放里未配对的
    /// `ToolStarted` 永远不会再完成（与 `from_journal` 同一收尾口径）。
    #[must_use]
    pub fn from_run_events(events: &[soxbot_core::agent::RunEvent]) -> Self {
        use soxbot_core::agent::RunEvent as E;
        let mut doc = Self::new();
        for ev in events {
            match ev {
                E::TextDelta(t) => doc.push_text(t),
                E::ReasoningDelta(t) => doc.push_thinking(t, 0),
                E::ToolStarted { name, args } => {
                    doc.push_tool(name, args.clone(), None);
                }
                E::ToolFinished {
                    name,
                    ok,
                    summary,
                    duration_ms,
                } => {
                    doc.finish_tool(
                        name,
                        ToolDone {
                            ok: *ok,
                            summary: summary.clone(),
                            duration_ms: *duration_ms,
                        },
                    );
                }
                // **#232 M4**：子代理与后台任务也进历史（此前只在状态区树里）。
                E::SubagentStarted { id, role, goal, .. } => {
                    doc.push_subagent(id, role.clone(), goal.clone());
                }
                E::SubagentProgress { id, tool, .. } => {
                    doc.note_subagent_tool(id, tool);
                }
                E::SubagentFinished { id, ok, .. } => {
                    doc.finish_subagent(id, *ok);
                }
                E::BackgroundTaskQueued { task_id, command }
                | E::BackgroundTaskStarted { task_id, command } => {
                    doc.push_bgtask(task_id, command);
                }
                E::BackgroundTaskFinished {
                    task_id, exit_code, ..
                } => {
                    doc.finish_bgtask(task_id, Ok(*exit_code));
                }
                E::BackgroundTaskOrphaned { task_id, .. } => {
                    doc.finish_bgtask(task_id, Err("orphaned".to_string()));
                }
                _ => {}
            }
        }
        doc.mark_unfinished_tools_interrupted();
        // **#232 M4**：子代理/后台任务同样收尾（回放里未配对的标「已中断」）。
        doc.mark_unfinished_subagents_and_tasks_interrupted();
        doc
    }

    /// 渲染为屏幕行（宽度 `width`）：文本块走 markdown 管线，工具块走 [`crate::tool_render`]。
    ///
    /// **每行可见宽度 ≤ `width`**：备用屏禁了自动换行（`?7l`），换行必须由我们做。
    ///
    /// **#166-block 块驱动渲染**：thinking 块三合一样式（灰+斜体+faint）+ bg；
    /// user 块 `userMessageBg` 背景；每行 pad bg 到满宽（背景色区分段，不用空行分隔）。
    ///
    /// **#166-perf 根治输入卡顿**：per-block 增量缓存——只有内容变化的块才重渲染。
    /// 流式期间每帧只有末尾 Text block 的 version 变了，历史块直接复用缓存行，
    /// 渲染复杂度从 O(会话总文本) 降到 O(当前块增量)。
    ///
    /// 返回 `(渲染行, 实际重渲染的块数)`——块数 0 = 全命中（空闲帧零渲染开销）。
    #[must_use]
    /// **#166-perf-flat**：返回 `rendered_count`（实际重渲染块数）。
    /// 空闲帧（全命中）时 `rendered_count=0`，结果行存在 `self.cached_all_lines`——
    /// 调用方可直接借用跳过 clone。有块重渲染时 `cached_all_lines` 已含最新全量行。
    pub fn render_lines_cached(&mut self, width: usize, home: Option<&str>) -> usize {
        let syntax = crate::tui_theme::syntax_colors();
        let width = width.max(4);
        let theme_rev = crate::tui_theme::revision();
        let lang_rev = crate::tui_style::lang_revision();
        let enabled = crate::tui_style::enabled();
        let home_s = home.map(str::to_string);

        // 确保 cache 数组与 blocks 对齐（from_journal 等批量构造后可能未对齐）。
        if self.block_caches.len() != self.blocks.len() {
            self.block_caches
                .resize(self.blocks.len(), BlockCache::default());
            self.block_versions.resize(self.blocks.len(), 1);
        }

        // #166-perf-flat：空闲帧快速路径——若扁平行缓存仍有效 **且** 渲染参数未变，
        // 直接返回，零遍历零 clone。
        // `cached_all_lines_valid` 在任何 mutation（push/touch/set_*）时置 false；
        // 渲染参数变化（宽度/主题/home/折叠态）通过参数比对检测。
        let params_unchanged = self.cached_width == width
            && self.cached_theme_rev == theme_rev
            && self.cached_lang_rev == lang_rev
            && self.cached_enabled == enabled
            && self.cached_home == home_s
            && self.cached_tools_expanded == self.tools_expanded
            && self.cached_thinking_hidden == self.thinking_hidden;
        if self.cached_all_lines_valid && params_unchanged {
            return 0;
        }

        let mut rendered_count: usize = 0;
        self.cached_all_lines.clear();
        self.prompt_rows.clear();
        // **业主诉求①（2026-10-28，方案 A）**：块间「恰好一个空行」——逐块推进：
        // 首块前不垫（无顶部留白，#160 同口径）。
        for i in 0..self.blocks.len() {
            let block_start = self.cached_all_lines.len();
            let key = BlockCacheKey {
                version: self.block_versions[i],
                width,
                home: home_s.clone(),
                theme: theme_rev,
                lang: lang_rev,
                enabled,
                tools_expanded: self.tools_expanded,
                thinking_hidden: self.thinking_hidden,
            };
            // 命中缓存：直接复用，跳过渲染。
            let block_lines: Vec<String> = if self.block_caches[i].key.as_ref() == Some(&key) {
                self.block_caches[i].lines.clone()
            } else {
                // 未命中：渲染本块，写入缓存。
                rendered_count += 1;
                let mut block_lines: Vec<String> = Vec::new();
                match &self.blocks[i] {
                    Block::Text { source } => {
                        push_text_block(&mut block_lines, source, width, &syntax);
                    }
                    Block::Thinking {
                        source,
                        duration_ms,
                    } => {
                        if self.thinking_hidden {
                            push_thinking_hidden_label(&mut block_lines, *duration_ms);
                        } else {
                            push_thinking_block(&mut block_lines, source, width, &syntax);
                        }
                    }
                    Block::User { source } => {
                        push_user_block(&mut block_lines, source, width);
                    }
                    Block::Tool {
                        name,
                        args,
                        done,
                        started_at,
                    } => {
                        let owned = done.as_ref().map(|d| crate::tool_render::ToolOutcome {
                            ok: d.ok,
                            summary: &d.summary,
                            duration_ms: d.duration_ms,
                        });
                        let running_for = running_for(done, started_at);
                        let rendered = crate::tool_render::render_block(
                            name,
                            args,
                            owned.as_ref(),
                            width,
                            self.tools_expanded,
                            home,
                            running_for,
                        );
                        push_raw_lines(&mut block_lines, &rendered, width);
                    }
                Block::Subagent {
                    id,
                    role,
                    goal,
                    done,
                    last_tool,
                } => {
                    push_subagent_block(&mut block_lines, id, role.as_deref(), goal, *done, last_tool.as_deref(), width);
                }
                Block::BgTask {
                    task_id,
                    command,
                    done,
                } => {
                    push_bgtask_block(&mut block_lines, task_id, command, done, width);
                }
                }
                self.block_caches[i] = BlockCache {
                    key: Some(key),
                    lines: block_lines.clone(),
                };
                block_lines
            };
            // **backlog#6**：User 块 ⇒ 记提问锚点——块内**首个有可见内容**的渲染行
            //（padY 顶垫是「SGR+空格」的着色空行——主题开启时非空但零内容；
            // 判据 = **剥掉 SGR 序列后**含非空白字符，语义 = 「跳到该提问的可见首行」）。
            // 注：`block_lines` 随后被 move 进 `cached_all_lines`，故先算出偏移。
            let anchor_off = matches!(self.blocks[i], Block::User { .. })
                .then(|| {
                    block_lines
                        .iter()
                        .position(|l| strip_sgr_inline(l).chars().any(|c| !c.is_whitespace()))
                })
                .flatten();
            self.cached_all_lines.extend(block_lines);
            if let Some(off) = anchor_off {
                self.prompt_rows.push(block_start + off);
            }
            if i + 1 < self.blocks.len() {
                self.cached_all_lines.push(String::new());
            }
        }
        // #166-perf-flat：重建完成，标记扁平行缓存有效 + 记录渲染参数——后续空闲帧可直接返回。
        self.cached_all_lines_valid = true;
        self.cached_width = width;
        self.cached_theme_rev = theme_rev;
        self.cached_lang_rev = lang_rev;
        self.cached_enabled = enabled;
        self.cached_home = home_s;
        self.cached_tools_expanded = self.tools_expanded;
        self.cached_thinking_hidden = self.thinking_hidden;
        rendered_count
    }

    /// 兼容旧接口（无缓存，全量渲染）——仅供测试/from_journal 等一次性场景。
    #[must_use]
    pub fn render_lines(&self, width: usize, home: Option<&str>) -> Vec<String> {
        let syntax = crate::tui_theme::syntax_colors();
        let width = width.max(4);
        let mut out: Vec<String> = Vec::new();
        for b in &self.blocks {
            // **业主诉求②（2026-10-30）**：每块后必跟一行黑色空行（见缓存路径同位注释）。
            if !out.is_empty() {
                out.push(String::new());
            }
            match b {
                Block::Text { source } => push_text_block(&mut out, source, width, &syntax),
                Block::Thinking {
                    source,
                    duration_ms,
                } => {
                    if self.thinking_hidden {
                        push_thinking_hidden_label(&mut out, *duration_ms);
                    } else {
                        push_thinking_block(&mut out, source, width, &syntax);
                    }
                }
                Block::User { source } => {
                    push_user_block(&mut out, source, width);
                }
                Block::Tool {
                    name,
                    args,
                    done,
                    started_at,
                } => {
                    let owned = done.as_ref().map(|d| crate::tool_render::ToolOutcome {
                        ok: d.ok,
                        summary: &d.summary,
                        duration_ms: d.duration_ms,
                    });
                    let running_for = running_for(done, started_at);
                    let rendered = crate::tool_render::render_block(
                        name,
                        args,
                        owned.as_ref(),
                        width,
                        self.tools_expanded,
                        home,
                        running_for,
                    );
                    push_raw_lines(&mut out, &rendered, width);
                }
                Block::Subagent {
                    id,
                    role,
                    goal,
                    done,
                    last_tool,
                } => push_subagent_block(&mut out, id, role.as_deref(), goal, *done, last_tool.as_deref(), width),
                Block::BgTask {
                    task_id,
                    command,
                    done,
                } => push_bgtask_block(&mut out, task_id, command, done, width),
            }
        }
        out
    }
}

/// **#167 S3**：执行中块的「已运行毫秒数」——终态返回 `None`（耗时改由
/// [`ToolDone::duration_ms`] 承担，终态口径不变）。
///
/// 取整到**秒**后返回：调用方用它决定缓存键粒度（秒级变化才重渲染）。
fn running_for(done: &Option<ToolDone>, started_at: &Option<std::time::Instant>) -> Option<u64> {
    if done.is_some() {
        return None;
    }
    let started = started_at.as_ref()?;
    Some(started.elapsed().as_millis() as u64)
}

/// 文本块 → 屏幕行：**与 regular 落盘路径同源**（markdown → 缩进 → 色条 → 换行）。
fn push_text_block(
    out: &mut Vec<String>,
    source: &str,
    width: usize,
    syntax: &markdown::SyntaxColors,
) {
    let rendered =
        markdown::render_committed_block_colored(source, width.saturating_sub(2), syntax);
    let rendered = render::indent_output(
        &rendered,
        width.saturating_sub(1),
        &crate::tui_theme::timeline_sgr(),
    );
    let rendered = crate::tui_style::barify(&rendered, width.saturating_sub(1));
    push_raw_lines(out, &rendered, width);
}

/// 块体行（**pi `Box(1,1)`／`Markdown(padX=1)` 形态**）：左侧 1 列 padding + 整行块背景
/// 铺满到 `width`。
///
/// 行首开 `{sgr}`，**行内内层复位码之后补发 `{sgr}`**——否则内层 `\x1b[0m`（markdown
/// 语法色 / 标题收束 / 链接收口）会把块背景提前掐断，行尾只剩「半截色条」。pi 的
/// `bgColor` 是逐行包住整行（`Box` 把整行交回组件后统一上色），故必须补发。
fn paint_block_line(text: &str, width: usize, sgr: &str) -> String {
    let inner = text.replace("\u{1b}[0m", &format!("\u{1b}[0m\u{1b}[{sgr}m"));
    let body = format!(" {inner}");
    let cols = soxbot_shell_tui::render::visible_cols(&body);
    let pad = " ".repeat(width.saturating_sub(cols));
    format!("\u{1b}[{sgr}m{body}{pad}\u{1b}[0m")
}

/// 块体内容行（去呈现标记 + 去尾空段——与 [`push_raw_lines`] 同口径）。
fn block_body_lines(rendered: &str) -> Vec<String> {
    let mut ls: Vec<String> = rendered.split('\n').map(screen::strip_marks).collect();
    while ls.last().is_some_and(String::is_empty) {
        ls.pop();
    }
    ls
}

/// 逐行铺块背景（含**超宽兜底**）：markdown 已按 `width-2` 折行，此处再防一层——
/// 「不可断长串」（URL / 长哈希）若溢出，终端会自动折行，块体逐行铺背景随之破裂。
fn push_painted_lines(out: &mut Vec<String>, rendered: &str, width: usize, sgr: &str) {
    for line in block_body_lines(rendered) {
        let pieces = markdown::wrap_ansi(&line, width.saturating_sub(1));
        if pieces.is_empty() {
            out.push(paint_block_line("", width, sgr));
            continue;
        }
        for piece in pieces {
            out.push(paint_block_line(&piece, width, sgr));
        }
    }
}

/// **ADR-024 D-58 收口（pi 形态）**：thinking 块 = pi `assistant-message.js` 的
/// `Markdown(padX=1, padY=0, {color: thinkingText, italic: true})`——**无块背景**
/// （pi 主题表无 `thinkingBg`），与正文的区分靠「斜体 + `thinkingText` 灰」。
///
/// **业主诉求②（2026-10-28）**：块首加**块头行**「思考 (Reasoning)」——pi 无此行
/// （差异登记：超出 pi 的信息）；多个块挤在一起时才知道哪段是推理。块头同用
/// thinking 样式（斜体灰），不引入背景色（既有口径：无 `48;`）。
///
/// 差异登记：pi 的**可见** thinking 不显示时长；本仓把时长放进**折叠档标签行**
/// （`ctrl+t`，见 [`push_thinking_hidden_label`]）——超出 pi 的信息保留、且不占正文。
fn push_thinking_block(
    out: &mut Vec<String>,
    source: &str,
    width: usize,
    syntax: &markdown::SyntaxColors,
) {
    let sgr = italic_thinking_sgr();
    out.push(format!(
        "\u{1b}[{sgr}m {}\u{1b}[0m",
        soxbot_core::i18n::Key::TuiThinkingBlockHeader.get(crate::tui_style::lang())
    ));
    let rendered =
        markdown::render_committed_block_colored(source, width.saturating_sub(2), syntax);
    let rendered = render::indent_output(
        &rendered,
        width.saturating_sub(1),
        &crate::tui_theme::timeline_sgr(),
    );
    for line in block_body_lines(&rendered) {
        out.push(format!("\u{1b}[{sgr}m {line}\u{1b}[0m"));
    }
}

/// 思考块的 SGR：pi `{color: thinkingText, italic: true}`（`3;`）——pi 的 JSON 主题
/// 不把 `thinkingText` 放进 `dimTokens` ⇒ **不加 faint**；`thinkingText` 缺项
/// （16 色档 `fg_sgr` 返回空）时只留斜体。
fn italic_thinking_sgr() -> String {
    let fg = crate::tui_style::tok_fg("thinkingText");
    if fg.is_empty() {
        "3".to_string()
    } else {
        format!("3;{fg}")
    }
}

/// pi `hiddenThinkingLabel`（`Text(italic(fg("thinkingText", label)))`，默认
/// `Thinking...`）的同位替换：折叠档（`ctrl+t`）占 1 行标签，文案本地化为 `思考`；
/// `duration_ms > 0` 附时长——pi 无此信息，本仓保留（D-58 差异登记）。
fn push_thinking_hidden_label(out: &mut Vec<String>, duration_ms: u64) {
    let lang = crate::tui_style::lang();
    let label = if duration_ms > 0 {
        let secs = duration_ms as f64 / 1000.0;
        // 小数位由本处格式化好再作为载荷传入（`Key` 的 `{}` 只做原样替换，
        // 不认 `{:.1}` 这类格式说明符——见 `catalog!` 的占位符文档）。
        if secs >= 10.0 {
            Key::TuiThinkingLabelLong.render(lang, &[&format!("{secs:.0}")])
        } else {
            Key::TuiThinkingLabelShort.render(lang, &[&format!("{secs:.1}")])
        }
    } else {
        Key::TuiThinkingLabelPlain.get(lang).to_string()
    };
    out.push(format!(
        "\u{1b}[{}m {label}\u{1b}[0m",
        italic_thinking_sgr()
    ));
}

/// **backlog#6**：剥掉 ANSI CSI（SGR 等）序列——供「可见内容」判据（锚点定位、
/// 空行识别）使用：主题开启时 padY 垫行是「SGR + 空格」，字面上非空但**零内容**。
/// APC（`ESC _ … BEL`）一并零宽剥除（与 `render::visible_cols` 同口径）。
fn strip_sgr_inline(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            match chars.peek() {
                Some('[') => {
                    chars.next();
                    // CSI：参数字节 → 终止字节（0x40–0x7E）。
                    for d in chars.by_ref() {
                        if ('@'..='~').contains(&d) {
                            break;
                        }
                    }
                }
                Some('_') => {
                    chars.next();
                    for d in chars.by_ref() {
                        if d == '\u{7}' {
                            break;
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        out.push(ch);
    }
    out
}

/// **ADR-024 D-58 收口（pi 形态）**：user 块 = pi `UserMessageComponent`——
/// `Markdown(text, padX=1, padY=1, {color: userMessageText, bgColor: userMessageBg})`：
/// 内容走 markdown（保留语法色）、左右各 1 列 padding、**上下各 1 行块体空行**
/// （padY=1）、**无 `❯` badge**（块身份由 `userMessageBg` 承担）。
///
/// **降级档**（`NO_COLOR` / 无块背景）：回落 badge 形态——`❯` 是那时唯一的块信号。
fn push_user_block(out: &mut Vec<String>, source: &str, width: usize) {
    use crate::tui_style::Role;
    let (fg, bg) = crate::tui_theme::block_sgr(Role::User);
    if !crate::tui_style::enabled() || bg.is_empty() {
        let bar = crate::tui_style::bar(Role::User, source);
        let bar = crate::tui_style::barify(&bar, width.saturating_sub(1));
        let bar = soxbot_shell_tui::render::pad_bg_to_width(&bar, width);
        push_raw_lines(out, &bar, width);
        return;
    }
    let sgr = if fg.is_empty() {
        bg
    } else {
        format!("{bg};{fg}")
    };
    let rendered = markdown::render_committed_block_colored(
        source,
        width.saturating_sub(2),
        &crate::tui_theme::syntax_colors(),
    );
    let rendered = render::indent_output(
        &rendered,
        width.saturating_sub(1),
        &crate::tui_theme::timeline_sgr(),
    );
    // pi `chatContainer` 在每条用户消息前加 `Spacer(1)`（首条除外；本仓恒加 = 块间留白）。
    out.push(String::new());
    out.push(paint_block_line("", width, &sgr)); // padY=1 上（块体空行）
    push_painted_lines(out, &rendered, width, &sgr);
    out.push(paint_block_line("", width, &sgr)); // padY=1 下（块体空行）
}

/// 已渲染文本 → 屏幕行：剥呈现标记（`\u{1}`/`\u{2}`/APC）后按宽度硬换行。
///
/// 尾随空段不占行（与 `Terminal::commit` 同口径）；行内空行保留（段落间距）。
/// **#232 M4**：子代理块渲染（历史回放形态——**单块一行摘要**，不是状态区树）。
///
/// 形态：`↳ subagent {id} [{role}] — {goal}` +（有进度时）`  ↳ {last_tool}`
/// +（已收尾时）`  ↳ ok` / `  ↳ failed`；**未收尾（回放里未配对）⇒ 「已中断」**
/// （与 Tool 块同一收尾口径，不误标「执行中」）。
fn push_subagent_block(
    out: &mut Vec<String>,
    id: &str,
    role: Option<&str>,
    goal: &str,
    done: Option<Option<bool>>,
    last_tool: Option<&str>,
    width: usize,
) {
    let role_s = role.map(|r| format!(" [{r}]")).unwrap_or_default();
    let head = format!("↳ subagent {id}{role_s} — {goal}");
    push_raw_lines(out, &head, width);
    if let Some(t) = last_tool {
        push_raw_lines(out, &format!("  ↳ {t}"), width);
    }
    let tail = match done {
        None => format!("  ↳ {}", Key::TuiSubagentRunning.get(crate::tui_style::lang())),
        Some(None) => format!(
            "  ↳ {}",
            Key::TuiSubagentInterrupted.get(crate::tui_style::lang())
        ),
        Some(Some(true)) => "  ↳ ok".to_string(),
        Some(Some(false)) => "  ↳ failed".to_string(),
    };
    push_raw_lines(out, &tail, width);
}

/// **#232 M4**：后台任务块渲染（历史回放形态）。
///
/// 形态：`⏵ bg {task_id}: {command}` + 终态行（`⏹ exit N` / `⏹ failed…` /
/// 未收尾 ⇒ `⏹ 已中断`）。
fn push_bgtask_block(
    out: &mut Vec<String>,
    task_id: &str,
    command: &str,
    done: &Option<Result<i32, String>>,
    width: usize,
) {
    let head = format!("⏵ bg {task_id}: {command}");
    push_raw_lines(out, &head, width);
    let tail = match done {
        None => format!("⏹ {}", Key::TuiSubagentInterrupted.get(crate::tui_style::lang())),
        Some(Ok(code)) => format!("⏹ exit {code}"),
        Some(Err(why)) => format!("⏹ {why}"),
    };
    push_raw_lines(out, &tail, width);
}

fn push_raw_lines(out: &mut Vec<String>, rendered: &str, width: usize) {
    let mut ls: Vec<&str> = rendered.split('\n').collect();
    // 尾空段不占行（与 `Terminal::commit` 同口径）；行内空行保留（段落间距）。
    while ls.last().is_some_and(|l| l.is_empty()) {
        ls.pop();
    }
    for line in ls {
        let clean = screen::strip_marks(line);
        for w in markdown::wrap_ansi(&clean, width) {
            out.push(w);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **全局呈现态是进程级静态**（enabled / 主题 / 色深）——任何依赖它的断言都必须
    /// 持 [`crate::tui_style::test_lock_globals`] 并**显式设定态**：并行跑测试时别的用例
    /// 会翻 enabled/主题，未持锁的断言会随机红（TUI-3 起的既有纪律；本轮 coverage 门
    /// 并行执行时实测复现过一次）。
    fn lock_colors(enabled: bool) -> crate::tui_style::GlobalLockGuard {
        let g = crate::tui_style::test_lock_globals();
        crate::tui_style::set_enabled(enabled);
        g
    }

    fn tool(name: &str, ok: bool, summary: &str) -> Block {
        Block::Tool {
            name: name.to_string(),
            args: serde_json::json!({ "path": "." }),
            done: Some(ToolDone {
                ok,
                summary: summary.to_string(),
                duration_ms: 12,
            }),
            started_at: None,
        }
    }

    /// 文本块：流式增量并入同一块；空增量不入块；尾空行不占行。
    #[test]
    fn text_block_merges_and_trims_trailing_blank() {
        let _g = lock_colors(false);
        let mut d = TuiDocument::new();
        assert!(d.is_empty());
        d.push_text("");
        assert!(d.is_empty(), "空增量不得建块");
        d.push_text("第一行\n");
        d.push_text("第二行\n");
        assert_eq!(d.block_count(), 1, "连续文本必须并入同一块");
        let lines = d.render_lines(40, None);
        assert!(!lines.is_empty());
        assert_eq!(
            lines.last().map(String::as_str),
            Some("第二行"),
            "普通行原样输出，尾空段不占行"
        );
        // 换块（工具块打断）后再来文本 ⇒ 新块。
        d.push_tool("bash", serde_json::Value::Null, None);
        d.push_text("第三行\n");
        assert_eq!(d.block_count(), 3);
    }

    /// **ADR-024 D-58 收口（pi 块形态）**：块形态照 pi——
    ///
    /// - **user 块** = `Markdown(text, padX=1, padY=1, {fg:userMessageText, bg:userMessageBg})`：
    ///   **无 `❯` badge**、左 1 列 padding、上下各 1 行**块体空行**、每行 bg 铺满到 `width`；
    /// - **thinking 块** = `Markdown({color:thinkingText, italic:true})`：**无 badge、无块背景**
    ///   （pi 主题表无 `thinkingBg`）；
    /// - **折叠档**（`ctrl+t`）= 1 行标签（含时长——超出 pi 的信息保留）；
    /// - **降级档**（`NO_COLOR`）：user 块回落 badge 形态（`❯` 是那时唯一的块信号）。
    ///
    /// 变异验证：把 `push_user_block` 的 pi 分支改回 `bar()`（badge 形态）⇒ 首条断言必红。
    #[test]
    fn pi_block_idiom_user_thinking_and_degradation() {
        use soxbot_shell_tui::render::visible_cols;
        /// 去 SGR（CSI）后的可见文本。
        fn plain(l: &str) -> String {
            let mut out = String::new();
            let mut it = l.chars().peekable();
            while let Some(c) = it.next() {
                if c == '\u{1b}' {
                    if it.peek() == Some(&'[') {
                        it.next();
                        while let Some(d) = it.next() {
                            if ('@'..='~').contains(&d) {
                                break;
                            }
                        }
                    }
                    continue;
                }
                out.push(c);
            }
            out
        }
        // ★整测持锁（`MutexGuard` 存活到测试结束；取锁即复位基线）。
        let _g = lock_colors(true);
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        crate::tui_theme::set_mode(crate::tui_theme::ColorMode::TrueColor);
        let w = 24usize;
        // ── user 块：pi 背景盒（无 badge）
        let mut d = TuiDocument::new();
        d.push_user("你好\n");
        let rows = d.render_lines(w, None);
        assert_eq!(
            rows.len(),
            4,
            "user 块 = Spacer(1) + padY 上 + 1 行内容 + padY 下：{rows:?}"
        );
        assert_eq!(rows[0], "", "首行 = pi `Spacer(1)`（纯空行，不铺背景）");
        for r in &rows[1..] {
            assert!(r.contains("48;2;"), "块体行必须带块背景：{r:?}");
            assert_eq!(visible_cols(r), w, "块体行 bg 铺满到 width：{r:?}");
            assert!(!r.contains('\u{1}'), "呈现标记外漏：{r:?}");
        }
        let content = plain(&rows[2]);
        assert!(!content.contains('❯'), "pi 形态无 badge：{content:?}");
        assert_eq!(
            content.trim_end(),
            " 你好",
            "左 1 列 padding（padX=1）：{content:?}"
        );
        assert!(plain(&rows[1]).trim().is_empty(), "padY 上是空行：{rows:?}");
        assert!(plain(&rows[3]).trim().is_empty(), "padY 下是空行：{rows:?}");
        // ── thinking 块：斜体 + thinkingText，无 badge / 无块背景
        let mut t = TuiDocument::new();
        t.push_thinking("先想一步\n", 1234);
        let rows = t.render_lines(w, None);
        assert!(
            rows.iter().all(|r| !r.contains("48;")),
            "thinking 块无块背景（pi 无 thinkingBg）：{rows:?}"
        );
        assert!(
            rows.iter().all(|r| r.contains("\u{1b}[3;")),
            "thinking 必须整块斜体：{rows:?}"
        );
        let shown = plain(&rows.join("\n"));
        assert!(shown.contains("先想一步"), "正文在：{shown:?}");
        assert!(!shown.contains('…'), "pi 形态无 badge 行：{shown:?}");
        // ── 业主诉求②：块头行「思考 (Reasoning)」常驻可见思考块首（多块才分得清谁是谁）。
        assert!(
            shown.contains("思考 (Reasoning)"),
            "可见思考块必须有块头：{shown:?}"
        );
        let header_row = rows.iter().position(|r| r.contains("思考 (Reasoning)"));
        assert_eq!(header_row, Some(0), "块头在第 0 行：{rows:?}");
        // 块头同用 thinking 样式（斜体、无背景——既有口径：无 48;）。
        let header = &rows[0];
        assert!(header.contains("\u{1b}[3;"), "块头随整块斜体：{header:?}");
        assert!(!header.contains("48;"), "块头无背景：{header:?}");
        // ── 折叠档：1 行标签（含时长）+ 正文不显
        assert_eq!(t.toggle_thinking(), 1);
        let hidden = t.render_lines(w, None);
        assert_eq!(hidden.len(), 1, "折叠档 = 1 行标签：{hidden:?}");
        let label = plain(&hidden[0]);
        assert!(label.contains("思考 (1.2s)"), "标签含时长：{label:?}");
        assert!(!label.contains("先想一步"), "折叠档不显正文：{label:?}");
        // ── 降级档（NO_COLOR）：唯一块信号是 badge。（★全局态是进程级静态 + 测试锁
        // **不可重入** —— 整测只取一次锁，档位用 `set_enabled` 原地翻，不再 `lock_colors`。）
        crate::tui_style::set_enabled(false);
        let mut u = TuiDocument::new();
        u.push_user("你好\n");
        let rows = u.render_lines(w, None);
        assert!(
            plain(&rows.join("\n")).contains("❯ 你好"),
            "NO_COLOR 降级保留 badge：{rows:?}"
        );
        // ── 超宽兜底：不可断长串（URL / 长哈希）也必须逐行 ≤ width
        //（否则终端自动折行，块体逐行铺背景随之破裂）
        crate::tui_style::set_enabled(true);
        crate::tui_theme::set_mode(crate::tui_theme::ColorMode::TrueColor);
        let mut long = TuiDocument::new();
        long.push_user(&format!("{}\n", "x".repeat(w * 3)));
        for r in long.render_lines(w, None) {
            assert!(visible_cols(&r) <= w, "块体行不得超宽：{r:?}");
        }
    }

    /// **业主诉求②（2026-10-30）**：块间分隔 = 每块后必跟一行**黑色空行**（pi
    /// `chatContainer` 每消息后 `Spacer(1)` 的同位形态）——
    /// ① 相邻非空块（text → tool）之间恰好一个空行（块边界可见）；
    /// ② user / 工具块的 padY 着色空行属**块体**，其后仍跟黑色空行（视觉 ≤2 连空行）；
    /// ③ 两个入口（`render_lines` 全量 / `render_lines_cached` 缓存）行数同构；
    /// ④ 缓存命中路径与首渲路径同构（`cached_all_lines` 直接借用面）；
    /// ⑤ 全文档 **3+ 连空行必红**（D-61 上限 2）。
    /// 变异验证：掐掉文档路径垫行 ⇒ ①红（直接相邻无空行）；垫行重复进缓存 ⇒
    /// 二渲行数漂移 ⇒ ③④红。
    #[test]
    fn block_spacing_exactly_one_blank_line_at_boundaries() {
        use soxbot_shell_tui::render::visible_cols;
        let _g = lock_colors(false);
        let w = 40usize;
        // ── ① 相邻非空块（text → tool）之间恰好一个空行
        let mut d = TuiDocument::new();
        d.push_text("第一块正文\n");
        d.push_tool("bash", serde_json::Value::Null, None);
        let lines = d.render_lines(w, None);
        let mut blanks_between = 0usize;
        let mut seen_tool = false;
        for l in &lines {
            if l.contains("$ ...") {
                seen_tool = true;
                break;
            }
            if visible_cols(l) == 0 {
                blanks_between += 1;
            } else {
                blanks_between = 0; // 只数紧邻工具块的连续空行
            }
        }
        assert!(seen_tool, "工具块在屏：{lines:?}");
        assert_eq!(blanks_between, 1, "text → tool 之间恰好一个空行：{lines:?}");
        // 首块之前无空行。
        assert!(
            visible_cols(&lines[0]) > 0,
            "首块不产生顶部留白：{:?}",
            lines[0]
        );
        // ── ② user / 工具块的 padY 空行属块体 ⇒ 其后黑色空行 ≤2 连、≥1
        let mut d2 = TuiDocument::new();
        d2.push_user("用户输入\n");
        d2.push_text("助手回答\n");
        let lines2 = d2.render_lines(w, None);
        let mut max_run = 0usize;
        let mut run = 0usize;
        for l in &lines2 {
            if visible_cols(l) == 0 {
                run += 1;
                max_run = max_run.max(run);
            } else {
                run = 0;
            }
        }
        assert!(
            max_run <= 2,
            "user（padY 尾空行）与下一块之间不得叠出 3 连空行，实测 {max_run}：{lines2:?}"
        );
        assert!(max_run >= 1, "块间至少一个空行：{lines2:?}");
        // ── ⑤ 全文档 3+ 连空行必红（D-61 上限 2；含 user→user 连续块边界）。
        let mut d25 = TuiDocument::new();
        d25.push_text("甲\n");
        d25.push_user("短问\n");
        d25.push_user("再问\n");
        d25.push_tool("fs_list", serde_json::Value::Null, None);
        d25.push_text("乙\n");
        d25.push_thinking("思考\n", 0);
        let all = d25.render_lines(w, None);
        let mut run5 = 0usize;
        for l in &all {
            if visible_cols(l) == 0 {
                run5 += 1;
                assert!(run5 < 3, "3+ 连空行（D-61 上限 2）：{all:?}");
            } else {
                run5 = 0;
            }
        }
        // ── ③+④ 缓存路径与全量路径行数同构：首渲（全 miss）与二渲（全 hit）后
        // `RowCache::lines` 借用面都必须与 `render_lines` 一致。
        let mut d3 = TuiDocument::new();
        d3.push_text("甲\n");
        d3.push_tool("bash", serde_json::Value::Null, None);
        d3.push_text("乙\n");
        let full = d3.render_lines(w, None);
        let mut rows = RowCache::default();
        // ★ 全局锁**不可重入**（本文件头注释）——整测开头 `lock_colors(false)` 已持锁，
        // 此处直接调 `render_lines_cached`（它自身不取锁），**不得**再取一次 ⇒ 会自死锁。
        let n1 = d3.render_lines_cached(w, None);
        let first: Vec<String> = rows.lines(&mut d3, w, None).to_vec();
        let n2 = d3.render_lines_cached(w, None);
        let second: Vec<String> = rows.lines(&mut d3, w, None).to_vec();
        assert_eq!(n1, 3, "三块首渲都重渲染");
        assert_eq!(n2, 0, "二渲全命中");
        assert_eq!(
            first.len(),
            full.len(),
            "缓存首渲 == 全量：full={full:?} first={first:?}"
        );
        assert_eq!(
            second.len(),
            full.len(),
            "命中借用面行数漂移 ⇒ 垫行被重复计入缓存：{second:?}"
        );
    }

    /// **历史块折叠（D-14 的正面解）**：先入块、后 `ctrl+o` ⇒ 早先的块形态随之改变。
    #[test]
    fn toggle_tools_refolds_historical_blocks() {
        let _g = lock_colors(true);
        let mut d = TuiDocument::new();
        d.push_tool(
            "bash",
            serde_json::json!({ "cmd": "ls -la" }),
            Some(ToolDone {
                ok: true,
                summary: (1..=30)
                    .map(|i| format!("file{i}.txt"))
                    .collect::<Vec<_>>()
                    .join("\n"),
                duration_ms: 5,
            }),
        );
        d.push_text("后面的助手文本\n");
        assert!(!d.tools_expanded(), "缺省折叠");
        let folded = d.render_lines(60, None).len();
        assert_eq!(d.toggle_tools(), 1, "受影响工具块数 = 1");
        assert!(d.tools_expanded());
        let expanded = d.render_lines(60, None).len();
        assert!(
            expanded > folded,
            "展开后行数必须增加：折叠 {folded} → 展开 {expanded}"
        );
        assert_eq!(d.toggle_tools(), 1, "再按一次收回折叠");
        assert_eq!(d.render_lines(60, None).len(), folded, "折叠态可复现");
    }

    /// 思考块：`ctrl+t` 整块出/入屏；计数正确。
    #[test]
    fn thinking_block_hidden_by_toggle() {
        let _g = lock_colors(true);
        let mut d = TuiDocument::new();
        d.push_thinking("先想一步\n再想一步\n", 0);
        d.push_text("答案\n");
        let visible = d.render_lines(40, None).len();
        assert!(visible >= 3, "思考块可见时应有其行");
        assert_eq!(d.toggle_thinking(), 1);
        assert!(d.thinking_hidden());
        let hidden = d.render_lines(40, None).len();
        assert!(hidden < visible, "隐藏思考后行数减少：{visible} → {hidden}");
        assert_eq!(d.toggle_thinking(), 1, "再次翻转仍报 1 块");
        assert!(!d.thinking_hidden());
        assert_eq!(d.render_lines(40, None).len(), visible, "可见态可复现");
    }

    /// 工具三态：执行中 / 成功 / 失败 ⇒ 背景 token 各不相同（照 pi 三态）。
    #[test]
    fn tool_three_states_render_distinct_backgrounds() {
        let _g = lock_colors(true);
        let mk = |done: Option<ToolDone>| {
            let mut d = TuiDocument::new();
            d.push_tool("bash", serde_json::json!({ "cmd": "echo hi" }), done);
            d.render_lines(60, None).join("\n")
        };
        let pending = mk(None);
        let ok = mk(Some(ToolDone {
            ok: true,
            summary: "hi".into(),
            duration_ms: 3,
        }));
        let bad = mk(Some(ToolDone {
            ok: false,
            summary: "boom".into(),
            duration_ms: 3,
        }));
        let tok = |t: &str| crate::tui_style::tok_bg(t);
        assert!(pending.contains(&tok("toolPendingBg")), "执行中=等待背景");
        assert!(ok.contains(&tok("toolSuccessBg")), "成功=成功背景");
        assert!(bad.contains(&tok("toolErrorBg")), "失败=错误背景");
    }

    /// 源文本未被冻结：**同一文档换宽度重新渲染 ⇒ 行数/断行随之变化**（AC-1-5）。
    #[test]
    fn width_change_rerenders_source() {
        let _g = lock_colors(true);
        let mut d = TuiDocument::new();
        let para = "这是一段比较长的中文说明文字，用于验证文档保留的是源文本而不是已经渲染定稿的行，因此换一个宽度就能重新断行。\n";
        d.push_text(para);
        let wide = d.render_lines(120, None);
        let narrow = d.render_lines(30, None);
        assert!(
            narrow.len() > wide.len(),
            "窄宽度必须断成更多行：{wide:?} vs {narrow:?}"
        );
        for l in &narrow {
            assert!(
                render::visible_cols(l) <= 30,
                "每行可见宽度不得超过渲染宽度（备用屏禁自动换行）：{l:?}"
            );
        }
        for l in &wide {
            assert!(render::visible_cols(l) <= 120, "宽档也要守住宽度：{l:?}");
        }
    }

    /// **#142 DOC-5**：**journal 回放**（真 IO 往返）——消息与事件按 `seq` 归并成块序列：
    /// 用户条 → 助手文本 → 工具块（`started` + `finished` 补全形态）→ 图像占位。
    #[test]
    fn doc5_from_journal_replays_messages_and_tools() {
        let _g = lock_colors(false);
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("s1.jsonl");
        {
            let mut j = soxbot_core::session::SessionJournal::create(&path, "s1").expect("create");
            j.append_message(soxbot_core::session::Role::User, "你好")
                .expect("user");
            j.append_message(soxbot_core::session::Role::Assistant, "第一段")
                .expect("asst");
            j.append_event(
                "tool.call.started",
                serde_json::json!({"name": "fs_read", "args": {"path": "src/a.rs"}}),
            )
            .expect("tool start");
            j.append_event(
                "tool.call.finished",
                serde_json::json!({"name": "fs_read", "ok": true, "summary": "a.rs 正文", "duration_ms": 12}),
            )
            .expect("tool done");
            j.append_message_with_blocks(
                soxbot_core::session::Role::Assistant,
                "带图",
                vec![
                    soxbot_core::session::MessageBlock::Text {
                        text: "看图".into(),
                    },
                    soxbot_core::session::MessageBlock::Image(soxbot_core::session::ImageRef {
                        mime: "image/png".into(),
                        path: Some("shots/a.png".into()),
                        data_b64: None,
                        sha256: None,
                        width: Some(2),
                        height: Some(2),
                    }),
                ],
            )
            .expect("blocks");
            j.append_message(soxbot_core::session::Role::System, "（运行结论）ok")
                .expect("system");
            j.sync().expect("sync");
        }
        let j = soxbot_core::session::SessionJournal::open(&path).expect("open");
        let d = TuiDocument::from_journal(&j.messages(), &j.events());
        // 块数 = 4：用户块（Block::User，独立成块）+ 助手文本块 + 工具块 + 后续文本块（图占位 + system）
        assert_eq!(d.block_count(), 4, "用户块独立成块（#166-block）");
        assert_eq!(
            d.tool_count(),
            1,
            "工具块 1 个（started 建、finished 补全）"
        );
        assert_eq!(d.thinking_count(), 0, "本仓不持久化思考 ⇒ 回放无思考块");
        let lines = d.render_lines(120, None).join("\n");
        assert!(lines.contains("你好"), "用户条必须回放：{lines}");
        assert!(lines.contains("第一段"), "助手文本必须回放");

        // 折叠态（缺省）只出工具头（`fs_read src/a.rs · …` = ADR-023 D-15 的本仓形态）；
        // **展开**后必须能看到回放来的结果正文（TUI-1 落的 summary）。
        assert!(
            lines.contains("fs_read src/a.rs"),
            "工具头必须回放：{lines}"
        );
        let mut expanded = TuiDocument::from_journal(&j.messages(), &j.events());
        expanded.set_tools_expanded(true);
        let elines = expanded.render_lines(120, None).join("\n");
        assert!(
            elines.contains("a.rs 正文"),
            "展开后工具结果必须回放（TUI-1 落的 summary）：{elines}"
        );
        assert!(lines.contains("看图"), "含块消息的文本块必须回放");
        assert!(lines.contains("shots/a.png"), "图像回放为占位行：{lines}");
        assert!(lines.contains("运行结论"), "system 消息必须回放");
        // 顺序：用户条在助手文本之前（seq 归并）。
        let iu = lines.find("你好").expect("用户条");
        let ia = lines.find("第一段").expect("助手文本");
        assert!(iu < ia, "回放顺序必须按 seq：{iu} vs {ia}");
    }

    /// **回放未配对的 `tool.call.started`**：journal 只有 started、没有
    /// finished（进程退出时工具未收尾）⇒ 回放后该工具块必须是**失败终态**
    /// （错误背景 + 「已中断」说明），**不得**渲染为「执行中」——回放里它
    /// 永远不会再完成，误标会让业主误以为还在跑。
    #[test]
    fn doc5_from_journal_marks_unpaired_tool_start_as_interrupted() {
        let _g = lock_colors(false);
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("s2.jsonl");
        {
            let mut j = soxbot_core::session::SessionJournal::create(&path, "s2").expect("create");
            j.append_message(soxbot_core::session::Role::User, "跑一个")
                .expect("user");
            j.append_event(
                "tool.call.started",
                serde_json::json!({"name": "bash", "args": {"cmd": "cargo test"}}),
            )
            .expect("tool start");
            j.sync().expect("sync");
        }
        let j = soxbot_core::session::SessionJournal::open(&path).expect("open");
        let mut d = TuiDocument::from_journal(&j.messages(), &j.events());
        assert_eq!(d.tool_count(), 1, "工具块 1 个");
        // 结构层：终态而非执行中。
        let is_terminal = d.blocks.iter().any(|b| {
            matches!(b, Block::Tool { done, .. } if done.is_some())
        });
        assert!(
            is_terminal,
            "回放后工具块必须已收尾（done.is_some()）：{:?}",
            d.blocks
        );
        d.set_tools_expanded(true);
        let lines = d.render_lines(120, None).join("\n");
        assert!(
            lines.contains("已中断"),
            "展开后必须显示「已中断」说明：{lines}"
        );
        assert!(
            !lines.contains("已运行"),
            "不得渲染为「已运行」执行中态：{lines}"
        );
    }

    /// **#232 M4**：`from_run_events`（协议回放的两段式第二段）—— 与 `from_journal`
    /// **同一套块模型**：文本块 / 思考块 / 工具块（可折叠）。
    ///
    /// 双向：① 正文 → Text 块；推理 → Thinking 块；工具 started+finished → 一个
    /// **已收尾**的 Tool 块（`done.is_some()`）；② **未配对**的 `ToolStarted` ⇒
    /// 收尾时标「已中断」（与 `from_journal` 同一收尾口径，不是「执行中」）；
    /// ③ 子代理/后台任务/终态 ⇒ **不建块**（不是历史正文块）。
    #[test]
    fn m4_from_run_events_builds_the_same_block_model() {
        use soxbot_core::agent::RunEvent as E;
        let _g = lock_colors(false);
        let events = vec![
            E::TextDelta("正文一".into()),
            E::ReasoningDelta("想一想".into()),
            E::ToolStarted {
                name: "fs_read".into(),
                args: serde_json::json!({"path": "a.rs"}),
            },
            E::ToolFinished {
                name: "fs_read".into(),
                ok: true,
                summary: "a.rs 正文".into(),
                duration_ms: 12,
            },
            E::SubagentStarted {
                id: "a1".into(),
                role: Some("worker".into()),
                goal: "查一下".into(),
                parent_id: String::new(),
                model: None,
            },
            E::Finished(soxbot_core::agent::RunOutcome::Succeeded),
        ];
        let d = TuiDocument::from_run_events(&events);
        assert_eq!(d.tool_count(), 1, "工具块 1 个");
        assert!(
            d.blocks
                .iter()
                .any(|b| matches!(b, Block::Tool { done: Some(_), .. })),
            "配对 started/finished ⇒ 已收尾的 Tool 块：{:?}",
            d.blocks
        );
        assert!(
            d.blocks.iter().any(|b| matches!(b, Block::Thinking { .. })),
            "推理 delta ⇒ Thinking 块"
        );
        assert!(
            d.blocks.iter().any(|b| matches!(b, Block::Text { .. })),
            "正文 delta ⇒ Text 块"
        );
        // ③ **#232 M4**：子代理**也建块**（此前只建 Text/Thinking/Tool）；终态仍不建块。
        // 块数 = 文本 + 思考 + 工具 + 子代理（未配对 ⇒ 已收尾标 Some(None)）= 4。
        assert_eq!(
            d.block_count(),
            4,
            "文本/思考/工具/子代理各 1 块（终态不建块）：{:?}",
            d.blocks
        );
        assert!(
            d.blocks
                .iter()
                .any(|b| matches!(b, Block::Subagent { id, .. } if id == "a1")),
            "子代理块应存在（id=a1）"
        );

        // ② 未配对的 ToolStarted ⇒ 已中断（不是「执行中」）。
        let unpaired = vec![E::ToolStarted {
            name: "bash".into(),
            args: serde_json::json!({"cmd": "cargo test"}),
        }];
        let d2 = TuiDocument::from_run_events(&unpaired);
        assert!(
            d2.blocks
                .iter()
                .any(|b| matches!(b, Block::Tool { done: Some(_), .. })),
            "未配对 ⇒ 收尾标已中断：{:?}",
            d2.blocks
        );
        let mut d2 = d2;
        d2.set_tools_expanded(true);
        let lines = d2.render_lines(120, None).join("\n");
        assert!(lines.contains("已中断"), "展开后必须显示「已中断」：{lines}");
    }

    /// **#232 M4**：子代理 / 后台任务块的**生命周期**与**渲染文本**。
    ///
    /// 双向：① `SubagentStarted` + `Progress` + `Finished(ok)` ⇒ 一个块、`done == Some(true)`、
    /// 渲染含 `↳ subagent a1 [worker] — 查一下` / `  ↳ bash` / `  ↳ ok`；
    /// ② **未收尾**（只有 Started）⇒ 收尾标「已中断」（`done == Some(false)`），
    /// 渲染含「已中断」；③ 后台任务：Started+Finished ⇒ `⏹ exit 0`；未收尾 ⇒ `⏹ 已中断`；
    /// ④ `push_bgtask` 不重复建块（Queued+Started 同 task_id ⇒ **两个块**，
    ///    因为它是两次 push——已登记为已知形态，见注释）。
    #[test]
    fn m4_subagent_and_bgtask_blocks_render_their_state() {
        use soxbot_core::agent::RunEvent as E;
        use soxbot_core::agent::bg_registry::DeathCause;
        let _g = lock_colors(false);

        // ① 子代理完整生命周期
        let full = vec![
            E::SubagentStarted {
                id: "a1".into(),
                role: Some("worker".into()),
                goal: "查一下".into(),
                parent_id: String::new(),
                model: None,
            },
            E::SubagentProgress {
                id: "a1".into(),
                tool: "bash".into(),
                timeout_secs: None,
            },
            E::SubagentFinished {
                id: "a1".into(),
                ok: true,
                duration_ms: 7,
            },
        ];
        let mut d = TuiDocument::from_run_events(&full);
        assert!(
            d.blocks
                .iter()
                .any(|b| matches!(b, Block::Subagent { done: Some(Some(true)), .. })),
            "完整生命周期 ⇒ done == Some(Some(true))：{:?}",
            d.blocks
        );
        let lines = d.render_lines(120, None).join("\n");
        assert!(lines.contains("↳ subagent a1 [worker] — 查一下"), "{lines}");
        assert!(lines.contains("  ↳ bash"), "进度工具应显示：{lines}");
        assert!(lines.contains("  ↳ ok"), "收尾应显示 ok：{lines}");

        // ② 未收尾 ⇒ 已中断
        let only_started = vec![E::SubagentStarted {
            id: "a2".into(),
            role: None,
            goal: "干一半".into(),
            parent_id: String::new(),
            model: None,
        }];
        let mut d2 = TuiDocument::from_run_events(&only_started);
        assert!(
            d2.blocks
                .iter()
                .any(|b| matches!(b, Block::Subagent { done: Some(None), .. })),
            "未收尾 ⇒ done == Some(None)（已中断，非 failed）：{:?}",
            d2.blocks
        );
        let l2 = d2.render_lines(120, None).join("\n");
        assert!(l2.contains("已中断"), "未收尾应显示「已中断」：{l2}");

        // ③ 后台任务：完整 / 未收尾
        let bg_full = vec![
            E::BackgroundTaskStarted {
                task_id: "t1".into(),
                command: "sleep 1".into(),
            },
            E::BackgroundTaskFinished {
                task_id: "t1".into(),
                exit_code: 0,
                summary: String::new(),
                death_cause: DeathCause::Exit(0),
                peak_rss_kb: 0,
                elapsed_ms: 1,
            },
        ];
        let d3 = TuiDocument::from_run_events(&bg_full);
        let l3 = d3.render_lines(120, None).join("\n");
        assert!(l3.contains("⏵ bg t1: sleep 1"), "{l3}");
        assert!(l3.contains("⏹ exit 0"), "{l3}");

        let bg_open = vec![E::BackgroundTaskStarted {
            task_id: "t2".into(),
            command: "sleep 99".into(),
        }];
        let d4 = TuiDocument::from_run_events(&bg_open);
        let l4 = d4.render_lines(120, None).join("\n");
        assert!(l4.contains("⏹ 已中断"), "未收尾 ⇒ 已中断：{l4}");

        // ④ **同一个 task_id 的 Queued + Started 只建一块**（ADR-145 §4 登记的去重）。
        let bg_queued_then_started = vec![
            E::BackgroundTaskQueued {
                task_id: "t4".into(),
                command: "sleep 4".into(),
            },
            E::BackgroundTaskStarted {
                task_id: "t4".into(),
                command: "sleep 4".into(),
            },
        ];
        let d6 = TuiDocument::from_run_events(&bg_queued_then_started);
        let n6 = d6
            .blocks
            .iter()
            .filter(|b| matches!(b, Block::BgTask { task_id, .. } if task_id == "t4"))
            .count();
        assert_eq!(
            n6, 1,
            "同 task_id 的 Queued+Started 只应建一块（去重）：{n6} blocks: {:?}",
            d6.blocks
        );

        // ⑤ 孤儿化 ⇒ 终态 Err(orhoned)；渲染含 orphaned
        let bg_orphan = vec![
            E::BackgroundTaskStarted {
                task_id: "t3".into(),
                command: "sleep 3".into(),
            },
            E::BackgroundTaskOrphaned {
                task_id: "t3".into(),
                command: "sleep 3".into(),
            },
        ];
        let d5 = TuiDocument::from_run_events(&bg_orphan);
        let l5 = d5.render_lines(120, None).join("\n");
        assert!(l5.contains("orphaned"), "孤儿化应显示 orphaned：{l5}");
    }

    /// **业主实测反馈（「深色背景下文字块出现白底」）⇒ 钉住不变量**：**暗色主题的**
    /// 面板底色必须**暗**、亮色主题必须**亮**（防止 token→底色映射再次串色；本仓 panel 底色
    /// = 近白/深色由 `appearance` 决定，主题与终端背景不匹配是**选择问题**、不是渲染缺陷）。
    #[test]
    fn panel_backgrounds_match_theme_appearance() {
        let _g = lock_colors(true);
        /// `"48;2;r;g;b"` ⇒ 近似亮度（0..255）；非该形态 ⇒ `None`（不参与断言）。
        fn luma(bg: &str) -> Option<u32> {
            let p: Vec<u32> = bg
                .split(';')
                .skip(2)
                .filter_map(|x| x.parse().ok())
                .collect();
            (p.len() == 3).then(|| (p[0] * 299 + p[1] * 587 + p[2] * 114) / 1000)
        }
        let panels = [
            "userMessageBg",
            "toolPendingBg",
            "toolSuccessBg",
            "toolErrorBg",
            "selectedBg",
        ];
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        for t in panels {
            let bg = crate::tui_style::tok_bg(t);
            let l = luma(&bg).unwrap_or_else(|| panic!("{t} 应是真彩底色：{bg:?}"));
            assert!(
                l < 110,
                "暗色主题的 {t} 底色必须暗（防白底）：{bg:?} 亮度 {l}"
            );
        }
        crate::tui_theme::install(crate::tui_theme::built_in("light"));
        for t in panels {
            let bg = crate::tui_style::tok_bg(t);
            let l = luma(&bg).unwrap_or_else(|| panic!("{t} 应是真彩底色：{bg:?}"));
            assert!(l > 180, "亮色主题的 {t} 底色必须亮：{bg:?} 亮度 {l}");
        }
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
    }

    /// **#142 DOC-6（消解 D-38）**：**行缓存**——键未变**绝不重渲染**（`renders` 计数可判），
    /// 文档 / 宽度 / home / 主题 / 折叠态任一变化才重算。
    #[test]
    fn doc6_row_cache_hits_and_invalidations() {
        let _g = lock_colors(true);
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        let mut d = TuiDocument::new();
        d.push_text("一段文字\n");
        let mut c = RowCache::new();
        let first = c.lines(&mut d, 60, None).to_vec();
        assert_eq!(c.renders(), 1, "首次必渲染（1 块）");
        let again = c.lines(&mut d, 60, None).to_vec();
        assert_eq!(c.renders(), 1, "同键必须命中（0 块重渲染）");
        assert_eq!(first, again, "命中结果必须与上次逐行一致");
        d.push_text("第二段\n");
        c.lines(&mut d, 60, None);
        // push_text 合并进末尾块 ⇒ 只有 1 块重渲染（末尾 Text block）。
        assert_eq!(c.renders(), 2, "末尾块内容变 ⇒ 1 块重渲染");
        // 宽度变 ⇒ 所有块缓存失效（width 是全局键）。
        // 注意用**前后快照差**而非绝对计数：并行测试的 lock_colors 复位基线会
        // bump 全局 revision，干扰跨锁窗口的 renders 绝对值（全套件并行时实测）。
        let r0 = c.renders();
        c.lines(&mut d, 40, None);
        assert!(c.renders() > r0, "宽度变 ⇒ 块重渲染");
        let r1 = c.renders();
        c.lines(&mut d, 40, Some("/tmp"));
        assert!(c.renders() > r1, "home 变 ⇒ 块重渲染");
        crate::tui_theme::install(crate::tui_theme::built_in("light"));
        let r2 = c.renders();
        c.lines(&mut d, 40, Some("/tmp"));
        assert!(c.renders() > r2, "主题变 ⇒ 块重渲染");
        d.toggle_tools();
        let r3 = c.renders();
        c.lines(&mut d, 40, Some("/tmp"));
        assert!(c.renders() > r3, "折叠态变 ⇒ 块重渲染");
        // T3 第六片：语言是**呈现态**的一部分（文案按语种取词）⇒ 必须进缓存失效键。
        // 少这一条，`/settings set lang ja` 后旧语种会**残留在缓存里**（真正确性缺陷）。
        crate::tui_style::set_lang(soxbot_core::i18n::Lang::Ja);
        let r4 = c.renders();
        c.lines(&mut d, 40, Some("/tmp"));
        assert!(c.renders() > r4, "语言变 ⇒ 块重渲染");
        // 复原主题与语言（其它用例依赖缺省暗色 + zh）。
        crate::tui_style::set_lang(soxbot_core::i18n::Lang::Zh);
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
    }

    /// **#142 DOC-5/F11**：**性能实测**（ADR-024 **D-38**：本仓每帧**全量重渲染**，
    /// pi 为可视区虚拟化）。此处**只测量不设门槛**——阈值待业主口径确认后才进门禁；
    /// 数字进台账，供 DOC-6 决定是否必须先做窗口化。
    #[test]
    fn doc5_perf_full_reflow_of_10k_blocks() {
        let _g = lock_colors(false);
        let mut d = TuiDocument::new();
        for i in 0..5_000 {
            d.push_text(&format!("行 {i}：一段普通文本，用来量全量重渲染\n"));
            d.push_tool(
                "fs_read",
                serde_json::json!({"path": format!("src/f{i}.rs")}),
                Some(ToolDone {
                    ok: true,
                    summary: "第一行\n第二行\n第三行".into(),
                    duration_ms: 3,
                }),
            );
        }
        assert_eq!(d.block_count(), 10_000, "构造 1 万块");
        // 只测**大档**（小档由同一构造按比例推断；10k = 往返每次渲染的完整成本）。
        let t = std::time::Instant::now();
        let lines = d.render_lines(120, None);
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        eprintln!(
            "DOC-5 性能实测：10_000 块全量重渲染 = {ms:.1} ms / {} 行（每帧都跑 ⇒ 即每帧成本）",
            lines.len()
        );
        // 再来一次「典型会话」档（500 块），给出台账用的曲线两端。
        let mut small = TuiDocument::new();
        for i in 0..250 {
            small.push_text(&format!("行 {i}：普通文本\n"));
            small.push_tool(
                "fs_read",
                serde_json::json!({"path": format!("src/f{i}.rs")}),
                Some(ToolDone {
                    ok: true,
                    summary: "第一行\n第二行".into(),
                    duration_ms: 3,
                }),
            );
        }
        let t2 = std::time::Instant::now();
        let slines = small.render_lines(120, None);
        eprintln!(
            "DOC-5 性能实测：500 块全量重渲染 = {:.2} ms / {} 行",
            t2.elapsed().as_secs_f64() * 1000.0,
            slines.len()
        );
        // #142 DOC-6：缓存路径——同一文档第二次取行必须**命中**（O(1)），这才是稳态每帧成本。
        let mut cache = RowCache::new();
        let t3 = std::time::Instant::now();
        let c1 = cache.lines(&mut d, 120, None).len();
        let cold_ms = t3.elapsed().as_secs_f64() * 1000.0;
        let renders_after_cold = cache.renders();
        let t4 = std::time::Instant::now();
        let c2 = cache.lines(&mut d, 120, None).len();
        let hit_ms = t4.elapsed().as_secs_f64() * 1000.0;
        let renders_after_warm = cache.renders();
        eprintln!(
            "DOC-6 缓存：冷帧（首算）{cold_ms:.1} ms / 命中帧 {hit_ms:.3} ms（{c1} 行，冷渲染 {renders_after_cold} 块，热渲染 {} 块）",
            renders_after_warm - renders_after_cold
        );
        assert_eq!(c1, c2, "命中结果必须一致");
        assert_eq!(
            renders_after_warm, renders_after_cold,
            "命中不得触发重渲染（第二次调用 renders 不应增长）"
        );
        assert!(!lines.is_empty() && !slines.is_empty());
    }

    /// **#142 DOC-3**（AC-3-4）：**主题热切** ⇒ 已上屏的历史块在**下一帧**换色。
    ///
    /// 文档存的是**源文本**，渲染是 `(源文本 × 宽度 × 主题)` 的纯函数 ⇒ 切主题只需重渲染，
    /// 不需要重放会话。本条同时钉住「纯函数」：换回去必须逐字节回到原样。
    #[test]
    fn doc3_theme_switch_recolors_same_source() {
        let _g = lock_colors(true);
        /// 去掉 SGR（CSI）后的可见文本——用来断言「只换色、不改文本」。
        fn plain(v: &[String]) -> String {
            v.iter()
                .map(|l| {
                    let mut out = String::new();
                    let mut it = l.chars().peekable();
                    while let Some(c) = it.next() {
                        if c == '\u{1b}' {
                            if it.peek() == Some(&'[') {
                                it.next();
                                while let Some(d) = it.next() {
                                    if ('@'..='~').contains(&d) {
                                        break;
                                    }
                                }
                            }
                            continue;
                        }
                        out.push(c);
                    }
                    out
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
        // 带色元素（标题/代码/工具块背景）随主题换色；纯正文不带 SGR（终端缺省前景色）。
        let mut d = TuiDocument::new();
        d.push_text("## 标题行\n\n正文一行\n");
        d.push_tool("bash", serde_json::json!({"cmd": "ls"}), None);
        // 断言前先钉死主题（主题是进程级全局 ⇒ 别的用例会改）。
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        let dark = d.render_lines(60, None);
        let plain_doc_dark = {
            let mut p = TuiDocument::new();
            p.push_text("仅正文一行\n");
            p.render_lines(60, None)
        };
        crate::tui_theme::install(crate::tui_theme::built_in("light"));
        let light = d.render_lines(60, None);
        let plain_doc_light = {
            let mut p = TuiDocument::new();
            p.push_text("仅正文一行\n");
            p.render_lines(60, None)
        };
        assert_eq!(plain(&dark), plain(&light), "换主题不得改文本内容");
        assert_ne!(dark, light, "换主题必须换色（重渲染生效，不是一次性定稿）");
        assert_eq!(
            plain(&plain_doc_dark),
            plain(&plain_doc_light),
            "纯正文内容不随主题变化（timeline │ 色随主题变，但 plain 剥码后文本不变）"
        );
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        assert_eq!(
            d.render_lines(60, None),
            dark,
            "渲染必须是主题的纯函数（换回 ⇒ 逐字节原样）"
        );
    }

    /// 呈现标记绝不外漏（`\u{1}` 色条标记 / `\u{2}` 工具标记 / APC）。
    #[test]
    fn rendered_lines_have_no_internal_marks() {
        let _g = lock_colors(true);
        let mut d = TuiDocument::new();
        d.push_text(&format!(
            "{}\u{1}用户提示\u{1}\n",
            crate::tui_style::bar(crate::tui_style::Role::User, "x")
        ));
        d.push_tool(
            "fs_list",
            serde_json::json!({ "path": "." }),
            Some(ToolDone {
                ok: true,
                summary: "a\nb".into(),
                duration_ms: 0,
            }),
        );
        for l in d.render_lines(50, None) {
            assert!(!l.contains('\u{1}'), "色条标记外漏：{l:?}");
            assert!(!l.contains('\u{2}'), "工具标记外漏：{l:?}");
            assert!(!l.contains("pi:c"), "APC 标记外漏：{l:?}");
        }
    }

    /// `finish_tool`：给最后的同名未结束块补结果；无匹配则追加（不漏掉结果）。
    #[test]
    fn finish_tool_attaches_or_appends() {
        let _g = lock_colors(true);
        let mut d = TuiDocument::new();
        d.push_tool("bash", serde_json::json!({ "cmd": "sleep 1" }), None);
        assert_eq!(d.tool_count(), 1);
        d.finish_tool(
            "bash",
            ToolDone {
                ok: true,
                summary: "done".into(),
                duration_ms: 1000,
            },
        );
        assert_eq!(d.tool_count(), 1, "补结果不得新增块");
        assert_eq!(d.block_count(), 1);
        assert!(d.render_lines(60, None).join("\n").contains("done"));
        // 无未结束块 ⇒ 追加（宁可多一块，不可丢结果）。
        d.finish_tool(
            "fetch",
            ToolDone {
                ok: false,
                summary: "err".into(),
                duration_ms: 7,
            },
        );
        assert_eq!(d.tool_count(), 2);
        assert!(!d.is_empty());
    }

    /// （编译期即可见的）辅助：工具块构造走文档入口（非直接 `Block`）。
    #[test]
    fn tool_block_via_document_entry() {
        let _g = lock_colors(true);
        let mut d = TuiDocument::new();
        d.push_tool("git", serde_json::json!({ "args": ["status"] }), None);
        assert_eq!(d.tool_count(), 1);
        assert_eq!(d.thinking_count(), 0);
        // 结构化块仍持有原始 args（折叠重渲染依赖它）。
        let txt = d.render_lines(70, None).join("\n");
        assert!(txt.contains("git"), "调用摘要应含工具名：{txt:?}");
        // 空文档渲染为空。
        assert!(TuiDocument::new().render_lines(10, None).is_empty());
        // Block 的构造面（三态）可克隆/比较键位（结构体字段是 pub）。
        let b = tool("bash", true, "x");
        assert!(matches!(b.clone(), Block::Tool { .. }));
    }

    /// **#166-probe-v4 输入卡顿根因复现**：测量空闲帧（无 push，全命中缓存）的
    /// `render_lines_cached` 耗时随会话轮数线性增长——复现「会话完成后输入卡顿」。
    ///
    /// 现象：用户报告会话进行到 7%/13%/17% 上下文时，输入字符需敲 5-6 下才回显。
    /// 根因假设：`render_lines_cached` 即使全命中缓存，仍遍历所有块并 clone
    /// 每块的缓存行（`out.extend(lines.iter().cloned())`），复杂度 O(总行数)。
    /// 会话越长块越多行越多，每帧 clone 耗时上升，阻塞 poll_key → 输入延迟。
    ///
    /// 本测试不 assert 硬阈值（CI 机器差异大），而是打印耗时 + 行数 + 块数，
    /// 并断言「大文档耗时 > 小文档耗时」（线性增长的定性证据）。
    #[test]
    fn render_lines_cached_clone_cost_grows_with_session() {
        let _g = lock_colors(true);
        let width = 100;

        /// 构造 N 轮对话文档：每轮 = user + thinking + tool + text。
        fn build_session(rounds: usize) -> TuiDocument {
            let mut d = TuiDocument::new();
            for r in 0..rounds {
                d.push_user(&format!("第 {r} 轮问题：请帮我分析这段代码的性能问题。"));
                d.push_thinking(
                    "这段代码的主要问题在于循环内的重复计算，每次迭代都重新分配内存。\
                     可以通过预分配缓冲区来优化。另外，缓存策略也值得重新审视——\
                     当前 LRU 实现在高并发下会有锁竞争。",
                    1234,
                );
                d.push_tool(
                    "bash",
                    serde_json::json!({ "command": "grep -rn 'fn render' crates/" }),
                    Some(ToolDone {
                        ok: true,
                        summary: format!(
                            "found 42 matches across 8 files\n\
                             render_lines_cached at tui_document.rs:436\n\
                             build_frame at render.rs:708"
                        ),
                        duration_ms: 56,
                    }),
                );
                // 模拟更真实的会话：每轮回复含长 markdown（表格 + 代码块 + 多段）
                #[cfg_attr(not(test), allow(dead_code))]
                #[allow(dead_code)]
                fn build_session(rounds: usize) -> TuiDocument {
                    let mut d = TuiDocument::new();
                    for r in 0..rounds {
                        d.push_user(&format!("第 {r} 轮问题：请帮我分析这段代码的性能问题。"));
                        d.push_thinking(
                            "这段代码的主要问题在于循环内的重复计算，每次迭代都重新分配内存。\
                     可以通过预分配缓冲区来优化。另外，缓存策略也值得重新审视——\
                     当前 LRU 实现在高并发下会有锁竞争。还需要考虑内存对齐、\
                     缓存行伪共享、分支预测失败等微观因素。",
                            1234,
                        );
                        d.push_tool(
                    "bash",
                    serde_json::json!({ "command": "grep -rn 'fn render' crates/ | head -50" }),
                    Some(ToolDone {
                        ok: true,
                        summary: format!(
                            "crates/shell-tui/src/render.rs:708:pub fn build_frame\n\
                             crates/shell-tui/src/render.rs:645:pub fn frame_input_cursor\n\
                             crates/cli/src/tui_document.rs:436:pub fn render_lines_cached\n\
                             crates/cli/src/tui_session.rs:4287:let lines = rows.lines\n\
                             （共 50 行匹配，已截断）"
                        ),
                        duration_ms: 56,
                    }),
                );
                        // 模拟真实长回复：markdown 表格 + 代码块 + 多段列表（渲染后 ~40-60 行）
                        d.push_text(&format!(
                            "分析完成（第 {r} 轮）：\n\n\
                     ## 性能问题汇总\n\n\
                     | 文件 | 行号 | 问题 | 严重度 |\n\
                     | --- | --- | --- | --- |\n\
                     | render.rs | 708 | 每帧全量 build_frame | 高 |\n\
                     | tui_document.rs | 436 | clone 全量行 | 高 |\n\
                     | backend.rs | 422 | 渲染线程 lock 竞争 | 中 |\n\
                     | tui_session.rs | 4296 | build_frame 仅数行数 | 中 |\n\
                     | markdown.rs | 232 | wrap_ansi 逐字符 | 低 |\n\n\
                     ## 代码示例\n\n\
                     ```rust\n\
                     // 问题代码：每帧 clone 全量行\n\
                     for i in 0..self.blocks.len() {{\n\
                         if self.block_caches[i].key.as_ref() == Some(&key) {{\n\
                             out.extend(self.block_caches[i].lines.iter().cloned());\n\
                             continue;\n\
                         }}\n\
                     }}\n\
                     ```\n\n\
                     ## 优化建议\n\n\
                     1. **缓存行用 `Rc<str>`**：避免每帧 clone，引用计数零成本复制\n\
                     2. **帧行数独立计算**：不靠 `build_frame().split().count()`\n\
                     3. **视口窗口切片引用**：`window[s0..e0]` 不 clone\n\
                     4. **增量 diff**：只传变化的行给渲染线程\n\n\
                     ## 风险评估\n\n\
                     - **Rc<str> 线程安全**：需确认渲染线程不跨线程借用\n\
                     - **增量 diff 复杂度**：行级 diff 实现成本高，建议先用 Rc<str>\n\
                     - **回归风险**：需补充 perf 基准测试守住不退化\n"
                        ));
                    }
                    d
                }
            }
            d
        }

        /// 测量空闲帧耗时：先渲染一次（填充缓存），再渲染 N 次（全命中）取平均。
        fn measure_idle(d: &mut TuiDocument, width: usize) -> (std::time::Duration, usize, usize) {
            let mut rows = RowCache::new();
            let _ = rows.lines(d, width, None); // 首帧填充缓存
            let blocks = d.block_count();
            let n = 50; // 模拟 50 次按键（50 帧空闲渲染）
            let t0 = std::time::Instant::now();
            let mut last_lines = 0;
            for _ in 0..n {
                let l = rows.lines(d, width, None);
                last_lines = l.len();
            }
            let total = t0.elapsed();
            (total / n, last_lines, blocks)
        }

        let cases = [10, 30, 60, 100];
        let mut results: Vec<(usize, std::time::Duration, usize, usize)> = Vec::new();
        for &rounds in &cases {
            let mut d = build_session(rounds);
            let (per_frame, lines, blocks) = measure_idle(&mut d, width);
            results.push((rounds, per_frame, lines, blocks));
            eprintln!(
                "  轮数={rounds:>3} 块数={blocks:>4} 行数={lines:>5} \
                 空闲帧耗时={per_frame:?} (renders={})",
                d.version()
            );
        }

        // #166-perf-flat：空闲帧现在走快速路径（零遍历零 clone），耗时与会话长度无关。
        // 旧断言「大文档耗时 >= 小文档 80%」基于 O(n) clone 行为；现在空闲帧恒定 ~5µs，
        // 计时噪声会导致 ratio < 0.8。新断言：空闲帧耗时应保持低位（< 50µs），
        // 且大文档不应比小文档慢 10x 以上（旧路径 10x 会话增长 ⇒ 5x 耗时增长）。
        for (rounds, per_frame, lines, _) in &results {
            assert!(
                per_frame.as_micros() < 50,
                "空闲帧耗时应 < 50µs（flat cache 快速路径）：\
                 rounds={} lines={} 实际={:?}",
                rounds,
                lines,
                per_frame,
            );
        }
        let small = &results[0];
        let large = &results.last().unwrap();
        let growth = large.1.as_secs_f64() / small.1.as_secs_f64();
        assert!(
            growth < 10.0,
            "空闲帧耗时应与会长无关（< 10x 增长）：\
             小会话 {:?} → 大会话 {:?} 增长 {:.1}x",
            small.1,
            large.1,
            growth,
        );
        // 打印根因诊断摘要
        eprintln!(
            "\n  ═══ flat cache 效果 ═══\n  \
             小会话({}轮/{:4}块/{:5}行): {:?}/帧\n  \
             大会话({}轮/{:4}块/{:5}行): {:?}/帧\n  \
             增长倍数: 行 {:.1}x / 耗时 {:.1}x\n  \
             → 空闲帧走 flat cache 快速路径，耗时与会话长度无关",
            small.0,
            small.3,
            small.2,
            small.1,
            large.0,
            large.3,
            large.2,
            large.1,
            large.2 as f64 / small.2 as f64,
            large.1.as_secs_f64() / small.1.as_secs_f64(),
        );

        // ═══ 第二阶段：测完整纯逻辑单帧（build_frame + rows.lines）═══
        // 真实主循环每帧：resolve_menu(O(1)) → build_frame(O(pending)) → rows.lines(O(blocks))
        // **#166-perf**：build_frame 现在每帧只调一次（传入 paint_document 复用）。
        // 本阶段测 build_frame 对大 pending 的开销 + 组合开销。
        eprintln!("\n  ═══ 完整纯逻辑单帧（build_frame ×1 + rows.lines）═══");
        let mut d100 = build_session(100);
        let mut rows100 = RowCache::new();
        let _ = rows100.lines(&mut d100, width, None); // 填充缓存
        let doc_lines = rows100.lines(&mut d100, width, None);

        // 构造 FrameCtx：pending = 尾部 72 行（模拟 pending_tail_bounded_fast）
        let pending_tail: String = doc_lines
            .iter()
            .rev()
            .take(72)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        let line_text = "测试输入";
        let ctx = soxbot_shell_tui::render::FrameCtx {
            text: &pending_tail,
            state: soxbot_shell_tui::state::TuiState::Idle,
            line: line_text,
            queued: None,
            usage: Some((17000, 100000)),
            usage_tokens: (5000, 12000),
            usage_cache_tokens: (0, 0),
            usage_cost: None,
            home: Some("~"),
            git_branch: Some("main"),
            session_name: Some("perf-test"),
            thinking: Some("high"),
            current_tool: None,
            skill_count: 6,
            nodes_progress: None,
            cwd: "~/soxbot",
            provider_model: "jingyuan/glm-5.3",
            intent_model: None,
            spinner_tick: 0,
            cursor_pos: Some(line_text.len()),
            completion: soxbot_shell_tui::render::CompletionView::default(),
            colors: soxbot_shell_tui::render::StatusColors::default(),
            status_area: None,
            activity_hint: None,
            approval: None,
            warnings: &[],
            warning_selected: None,
            events: &[],
            width,
            height: 24,
        };

        let n_frames = 100;
        let t0 = std::time::Instant::now();
        for _ in 0..n_frames {
            // **#166-perf**：build_frame 只调一次——行数计算 + paint_document 复用同一帧。
            let _frame_str = soxbot_shell_tui::render::build_frame(&ctx);
            let _frame_rows = _frame_str.split("\r\n").count();
            // 模拟 rows.lines（空闲帧全命中）
            let _ = rows100.lines(&mut d100, width, None);
        }
        let per_frame = t0.elapsed() / n_frames;
        eprintln!(
            "  100轮会话 完整纯逻辑单帧: {:?}/帧 (build_frame×1 + rows.lines)",
            per_frame
        );
        eprintln!(
            "  → 纯逻辑 {:?}/帧 + 终端 IO + lock 竞争 = 真实单帧",
            per_frame
        );

        // ═══ 第三阶段：build_frame 随 pending 长度退化 ═══
        // 用户报告 7%/13%/17% 上下文卡顿——pending 行数随会话增长。
        // 测 build_frame 对不同 pending 行数的单次开销。
        eprintln!("\n  ═══ build_frame 随 pending 行数退化 ═══");
        let widths = [24, 72, 200, 500, 1000, 2000];
        for &n_lines in &widths {
            let big_pending: String = (0..n_lines)
                .map(|i| format!("\u{1b}[36m行{i}\u{1b}[0m 这是第 {i} 行内容，包含 SGR 色码和中文"))
                .collect::<Vec<_>>()
                .join("\n");
            let ctx_big = soxbot_shell_tui::render::FrameCtx {
                text: &big_pending,
                state: soxbot_shell_tui::state::TuiState::Idle,
                line: "x",
                queued: None,
                usage: None,
                usage_tokens: (0, 0),
                usage_cache_tokens: (0, 0),
                usage_cost: None,
                home: None,
                git_branch: None,
                session_name: None,
                thinking: None,
                current_tool: None,
                skill_count: 0,
                nodes_progress: None,
                cwd: "~",
                provider_model: "m",
                intent_model: None,
                spinner_tick: 0,
                cursor_pos: Some(1),
                completion: soxbot_shell_tui::render::CompletionView::default(),
                colors: soxbot_shell_tui::render::StatusColors::default(),
                status_area: None,
                activity_hint: None,
                approval: None,
                warnings: &[],
            warning_selected: None,
            events: &[],
                width: 100,
                height: 24,
            };
            let n = 50;
            let t0 = std::time::Instant::now();
            for _ in 0..n {
                let _ = soxbot_shell_tui::render::build_frame(&ctx_big);
            }
            let per = t0.elapsed() / n;
            eprintln!(
                "  pending={n_lines:>5}行  build_frame={per:?}  (×1/帧 = {:?})",
                per
            );
        }
    }

    // ─────────── 渲染层三语（T3 第六片 / Epic #169 AC-3、AC-10） ───────────

    /// TC-I18N-DOC-1：`tui_document` 的两处文案**真的按语种出词**。
    ///
    /// 覆盖 `TuiImageReplayPlaceholder`（图片回放占位行）与
    /// `TuiThinkingLabelShort/Long/Plain`（折叠思考标签）。
    ///
    /// 判据三层同 `tool_render` 那条：zh 面冻结 / 三面互异 / en 面零 CJK。
    /// ja 面不用「零 CJK」判定（日文正文本来就含汉字，见 `english_face_has_no_cjk`
    /// 的登记口径）——改用日文特征词正面断言。
    #[test]
    fn t_i18n_document_texts_three_langs() {
        use soxbot_core::i18n::Lang;
        let _g = crate::tui_style::test_lock_globals();

        // 思考标签：三档（短 / 长 / 无时长）都要覆盖——它们分属三个不同的键。
        let strip = |s: &str| -> String {
            let mut out = String::new();
            let mut it = s.chars().peekable();
            while let Some(c) = it.next() {
                if c == '\u{1b}' {
                    if it.peek() == Some(&'[') {
                        it.next();
                        while let Some(d) = it.next() {
                            if ('@'..='~').contains(&d) {
                                break;
                            }
                        }
                    }
                } else {
                    out.push(c);
                }
            }
            out
        };

        let mut seen: Vec<(Lang, Vec<String>)> = Vec::new();
        for lang in [Lang::Zh, Lang::En, Lang::Ja] {
            crate::tui_style::set_lang(lang);
            let mut outs = Vec::new();
            for ms in [1_500u64, 42_000, 0] {
                let mut v = Vec::new();
                push_thinking_hidden_label(&mut v, ms);
                outs.push(strip(&v[0]).trim().to_string());
            }
            seen.push((lang, outs));
        }
        crate::tui_style::set_lang(Lang::Zh);

        let zh = &seen[0].1;
        // ① zh 面逐字冻结（AC-10，对照迁移前的字面量）。
        assert_eq!(zh[0], "思考 (1.5s)", "zh 短时长冻结");
        assert_eq!(zh[1], "思考 (42s)", "zh 长时长冻结");
        assert_eq!(zh[2], "思考", "zh 无时长冻结");

        let cjk = |s: &str| {
            s.chars().find(|c| {
                matches!(*c as u32, 0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff)
            })
        };
        for i in 0..3 {
            let (z, e, j) = (&zh[i], &seen[1].1[i], &seen[2].1[i]);
            assert_ne!(z, e, "第 {i} 档 zh==en：{z:?}");
            assert_ne!(z, j, "第 {i} 档 zh==ja：{z:?}");
            assert_ne!(e, j, "第 {i} 档 en==ja：{e:?}");
            if let Some(c) = cjk(e) {
                panic!("第 {i} 档 en 面含 CJK {c:?}：{e:?}");
            }
        }
        // 日文特征词正面断言（防「英文照抄当译文」）。
        assert!(
            seen[2].1[0].contains("推論"),
            "ja 短时长应用日文：{:?}",
            seen[2].1[0]
        );
        assert!(
            seen[2].1[2].contains("推論"),
            "ja 无时长应用日文：{:?}",
            seen[2].1[2]
        );
    }

    /// TC-I18N-DOC-2：思考标签的**数值格式化**不因语种而变（只有词变）。
    ///
    /// 载荷是「已格式化的秒数」——若有人把格式化也搬进文案表（例如写成 `{:.1}`），
    /// 小数位会失效（`render` 只认裸 `{}`）⇒ 本测变红。
    #[test]
    fn t_i18n_document_thinking_label_keeps_numeric_format() {
        use soxbot_core::i18n::Lang;
        let _g = crate::tui_style::test_lock_globals();
        for lang in [Lang::Zh, Lang::En, Lang::Ja] {
            crate::tui_style::set_lang(lang);
            // 短档（<10s）：一位小数，必须出现。
            let mut v = Vec::new();
            push_thinking_hidden_label(&mut v, 1_500);
            assert!(
                v[0].contains("1.5s"),
                "{lang:?} 短档须保留一位小数：{:?}",
                v[0]
            );
            // 长档（≥10s）：整数秒，不得出现小数。
            let mut v2 = Vec::new();
            push_thinking_hidden_label(&mut v2, 42_000);
            assert!(v2[0].contains("42s"), "{lang:?} 长档须为整秒：{:?}", v2[0]);
            assert!(
                !v2[0].contains("42.0s"),
                "{lang:?} 长档不得带小数：{:?}",
                v2[0]
            );
        }
        crate::tui_style::set_lang(Lang::Zh);
    }

    /// TC-I18N-DOC-3：图片回放占位行按语种出词，且**载荷（路径/MIME）原样保留**。
    #[test]
    fn t_i18n_document_image_replay_placeholder_keeps_payload() {
        use soxbot_core::i18n::{Key, Lang};
        let _g = crate::tui_style::test_lock_globals();
        crate::tui_style::set_lang(Lang::Zh);
        let zh = Key::TuiImageReplayPlaceholder.render(crate::tui_style::lang(), &["/tmp/a.png"]);
        assert!(zh.contains("图片"), "zh 面：{zh:?}");
        assert!(zh.contains("/tmp/a.png"), "载荷路径须原样：{zh:?}");
        assert!(
            zh.ends_with('\n'),
            "占位行须以换行结尾（原行为一致）：{zh:?}"
        );

        crate::tui_style::set_lang(Lang::En);
        let en = Key::TuiImageReplayPlaceholder.render(crate::tui_style::lang(), &["/tmp/a.png"]);
        assert!(en.contains("image"), "en 面：{en:?}");
        assert!(!en.contains("图片"), "en 面不得残留中文：{en:?}");
        assert!(
            en.contains("/tmp/a.png"),
            "载荷路径须原样（不翻译）：{en:?}"
        );
        crate::tui_style::set_lang(Lang::Zh);
    }

    /// **AC-10 逐字节冻结**（T3 第六片）：`tui_document` 两处文案的 zh 面与
    /// **`git HEAD` 的字面量**逐字节相同。
    ///
    /// 期望值照抄 HEAD 原始行（出处标在注释里），不是我手抄的转写——见
    /// `tool_render::tc_obs_tests::t_ac10_zh_face_is_byte_identical_to_head` 的理由。
    #[test]
    fn t_ac10_document_zh_face_is_byte_identical_to_head() {
        use soxbot_core::i18n::{Key, Lang};
        let _g = crate::tui_style::test_lock_globals();
        crate::tui_style::set_lang(Lang::Zh);

        // ① 图片占位行（HEAD `tui_document.rs:470`）：
        //    `format!("ⓘ [图片] {what}（回放不渲染位图）\n")`
        assert_eq!(
            Key::TuiImageReplayPlaceholder.render(Lang::Zh, &["a.png"]),
            "ⓘ [图片] a.png（回放不渲染位图）\n"
        );

        // ②③④ 思考标签（HEAD `tui_document.rs:786-793`）：
        //    短档 `format!("思考 ({secs:.1}s)")` / 长档 `format!("思考 ({secs:.0}s)")` /
        //    无时长 `"思考".to_string()`。**用与生产相同的 push 函数**取结果。
        let strip = |s: &str| -> String {
            let mut out = String::new();
            let mut it = s.chars().peekable();
            while let Some(c) = it.next() {
                if c == '\u{1b}' {
                    if it.peek() == Some(&'[') {
                        it.next();
                        while let Some(d) = it.next() {
                            if ('@'..='~').contains(&d) {
                                break;
                            }
                        }
                    }
                } else {
                    out.push(c);
                }
            }
            out
        };
        for (ms, want) in [
            (1_500u64, "思考 (1.5s)"),
            (42_000, "思考 (42s)"),
            (0, "思考"),
        ] {
            let mut v = Vec::new();
            push_thinking_hidden_label(&mut v, ms);
            assert_eq!(
                strip(&v[0]).trim(),
                want,
                "duration_ms={ms} 的 zh 面须与 HEAD 逐字节一致"
            );
        }
    }
    // ═══ M4：渲染快照 + 缓存性质（Issue #170 TC-M4-1..4；AC-6/AC-7）═══
    //
    // 固定输入四锚（快照逐字节可复现的理由）：① 块内容全字面量；② 固定宽度 40；
    // ③ 全局呈现态显式安装（colors=on / dark / zh，经 `lock_colors` 串行）；④ 工具块
    // 终态（done=Some ⇒ started_at=None ⇒ 无「已运行」读钟）。渲染路径不读钟不读环境。
    //
    // 黄金文件 `tests/data/render-zh.golden`（include_str! 字面冻结，help-zh.golden 先例）。
    // **显式重生成通道（唯一合法更新方式，AC-6 禁静默更新）**：
    //   `cargo test -p soxbot-cli --lib t_m4_regen_golden -- --ignored --nocapture`
    //   重生成后必须人工审阅 diff 再提交。

    /// M4 固定输入：text / thinking / tool 三块，全字面量（工具路径含 home 前缀，
    /// 供 TC-M4-4 观测 home 失效键的 `~` 缩写）。
    fn t_m4_fixed_document() -> TuiDocument {
        let mut d = TuiDocument::new();
        d.push_text(
            "第一块正文：普通源文本，含 **加粗** 与 `行内代码`，长度足以在窄宽度下换行。\n",
        );
        d.push_thinking("内部推演：先查缓存，再渲染。\n", 42);
        d.push_tool(
            "fs_read",
            serde_json::json!({ "path": "/home/u/proj/f1.rs" }),
            Some(ToolDone {
                ok: true,
                summary: "第一行\n第二行\n第三行".into(),
                duration_ms: 3,
            }),
        );
        d
    }

    /// 显式重生成命令本体（`#[ignore]` 维护通道，不在常规门禁运行面）。
    #[test]
    #[ignore = "显式维护命令：cargo test -p soxbot-cli --lib t_m4_regen_golden -- --ignored --nocapture"]
    fn t_m4_regen_golden() {
        let _g = lock_colors(true);
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        crate::tui_style::set_lang(soxbot_core::i18n::Lang::Zh);
        let out = t_m4_fixed_document().render_lines(40, None).join("\n");
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/render-zh.golden");
        std::fs::write(&path, out).expect("写黄金文件");
        println!(
            "黄金文件已重生成：{}（提交前必须人工审阅 diff）",
            path.display()
        );
    }

    /// TC-M4-1（AC-6）：固定输入渲染 == 黄金文件**逐字节**。
    #[test]
    fn t_m4_1_snapshot_matches_golden() {
        let _g = lock_colors(true);
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        crate::tui_style::set_lang(soxbot_core::i18n::Lang::Zh);
        let out = t_m4_fixed_document().render_lines(40, None).join("\n");
        assert_eq!(
            out,
            include_str!("../tests/data/render-zh.golden"),
            "渲染输出与黄金文件逐字节不同（AC-6 快照漂移；更新只许走 t_m4_regen_golden + 人工审阅）"
        );
    }

    /// TC-M4-2（AC-6 变异）：快照断言有判别力——黄金面 / 输出面任一侧掐 1 字符必不等
    /// （等价于「改 1 字符渲染输出 ⇒ 红」，不真改生产代码即证明非恒真）。
    #[test]
    fn t_m4_2_mutation_one_char_is_red() {
        let _g = lock_colors(true);
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        crate::tui_style::set_lang(soxbot_core::i18n::Lang::Zh);
        let out = t_m4_fixed_document().render_lines(40, None).join("\n");
        let golden = include_str!("../tests/data/render-zh.golden");
        let mut g1 = golden.to_string();
        g1.remove(0);
        assert_ne!(
            out, g1,
            "黄金面变异 1 字符后仍相等 ⇒ 快照恒真，AC-6 护栏失效"
        );
        let mut o1 = out.clone();
        o1.remove(0);
        assert_ne!(
            o1, golden,
            "输出面变异 1 字符后仍相等 ⇒ 快照恒真，AC-6 护栏失效"
        );
    }

    /// TC-M4-3（AC-7 性质）：缓存命中输出 == 冷渲染输出（逐字节）；二渲零重渲染。
    #[test]
    fn t_m4_3_cache_hit_equals_cold_render() {
        let _g = lock_colors(true);
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        crate::tui_style::set_lang(soxbot_core::i18n::Lang::Zh);
        let cold = t_m4_fixed_document().render_lines(40, None);
        let mut d = t_m4_fixed_document();
        let mut rc = RowCache::new();
        let first = rc.lines(&mut d, 40, None).to_vec();
        assert_eq!(rc.renders(), 3, "首渲 3 块全 miss");
        let second = rc.lines(&mut d, 40, None).to_vec();
        assert_eq!(rc.renders(), 3, "二渲必须全命中（0 重渲染）");
        assert_eq!(first, cold, "缓存首渲 == 冷渲染（逐字节）");
        assert_eq!(second, cold, "缓存命中输出 == 冷渲染输出（逐字节，AC-7）");
    }

    /// TC-M4-4（AC-7 变异）：8 个失效键任一变化 ⇒ 输出必变（键被掐掉 ⇒ 缓存陈旧 ⇒ 此处红）。
    /// 全局键（theme/lang/enabled）变更后复原，不污染其它用例（doc6 同纪律）。
    #[test]
    fn t_m4_4_invalidation_keys_all_observable() {
        let _g = lock_colors(true);
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        crate::tui_style::set_lang(soxbot_core::i18n::Lang::Zh);
        let mut d = t_m4_fixed_document();
        let mut rc = RowCache::new();
        let _ = rc.lines(&mut d, 40, None).to_vec(); // 预热：全量入缓存

        // ① version（块内容变）
        let prev = rc.lines(&mut d, 40, None).to_vec();
        d.push_text("追加一段\n");
        assert_ne!(rc.lines(&mut d, 40, None), prev, "version 变 ⇒ 输出必变");
        // ② width
        let prev = rc.lines(&mut d, 40, None).to_vec();
        assert_ne!(rc.lines(&mut d, 60, None), prev, "width 变 ⇒ 输出必变");
        // ③ home（工具路径 /home/u/… ⇒ ~/… 缩写）
        let prev = rc.lines(&mut d, 40, None).to_vec();
        assert_ne!(
            rc.lines(&mut d, 40, Some("/home/u")),
            prev,
            "home 变 ⇒ 输出必变（~ 缩写）"
        );
        // ④ theme（dark → light：ANSI 序列变化）
        let prev = rc.lines(&mut d, 40, None).to_vec();
        crate::tui_theme::install(crate::tui_theme::built_in("light"));
        assert_ne!(rc.lines(&mut d, 40, None), prev, "theme 变 ⇒ 输出必变");
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        // ⑤ lang（zh → ja：文案取词变化）
        let prev = rc.lines(&mut d, 40, None).to_vec();
        crate::tui_style::set_lang(soxbot_core::i18n::Lang::Ja);
        assert_ne!(rc.lines(&mut d, 40, None), prev, "lang 变 ⇒ 输出必变");
        crate::tui_style::set_lang(soxbot_core::i18n::Lang::Zh);
        // ⑥ enabled（colors on → off：ANSI 有无）
        let prev = rc.lines(&mut d, 40, None).to_vec();
        crate::tui_style::set_enabled(false);
        assert_ne!(rc.lines(&mut d, 40, None), prev, "enabled 变 ⇒ 输出必变");
        crate::tui_style::set_enabled(true);
        // ⑦ tools_expanded（工具块折叠/展开）
        let prev = rc.lines(&mut d, 40, None).to_vec();
        d.set_tools_expanded(true);
        assert_ne!(
            rc.lines(&mut d, 40, None),
            prev,
            "tools_expanded 变 ⇒ 输出必变"
        );
        d.set_tools_expanded(false);
        // ⑧ thinking_hidden（思考块折叠成标签行）
        let prev = rc.lines(&mut d, 40, None).to_vec();
        d.set_thinking_hidden(true);
        assert_ne!(
            rc.lines(&mut d, 40, None),
            prev,
            "thinking_hidden 变 ⇒ 输出必变"
        );
        d.set_thinking_hidden(false);
    }

    // ── M6：缓存账本有界（AC-9 替代口径，登记见 issue-170 §M6）────────────────
    // AC-9 字面口径（`#[global_allocator]` 计数分配器）在本仓二次不可实施：workspace
    // `unsafe_code = "forbid"` 不可被 allow 覆盖（frame.rs 先例 / issue-67 同判，业主已接受）。
    // 替代口径 = **容器账本**：三处缓存容器（文档扁平行缓存、per-block 行缓存、
    // RowCache 载体行）的 `Vec::capacity()` 总账——按实例计数，无需单线程，强于原口径；
    // 判据函数与泄漏正对照共用（TC-M6-2）。

    /// 缓存账本：文档两处缓存 + RowCache 载体的 capacity 总和（行位）。
    fn t_m6_ledger(doc: &TuiDocument, rc: &RowCache) -> usize {
        let per_block: usize = doc.block_caches.iter().map(|c| c.lines.capacity()).sum();
        per_block + doc.cached_all_lines.capacity() + rc.lines.capacity()
    }

    /// 判据：账本 ≤ k × 渲染内容字符数 + 常数——只随**内容**伸缩、与**帧数**无关。
    /// 内容基线取 `block_caches[].lines`（真实渲染产物）：**不得**从 `cached_all_lines`
    /// 取——TC-M6-2 的注入正是膨胀该容器，基线若随之增长则上界自膨胀、变异永不红。
    fn t_m6_assert_bounded(doc: &TuiDocument, rc: &RowCache, what: &str) {
        let chars: usize = doc
            .block_caches
            .iter()
            .flat_map(|c| c.lines.iter())
            .map(|l| l.chars().count())
            .sum();
        let ledger = t_m6_ledger(doc, rc);
        let bound = 8 * chars + 4096;
        assert!(
            ledger <= bound,
            "{what}：缓存账本 {ledger} 行位 > 上界 {bound}（内容 {chars} 字符）——缓存随帧数增长 ⇒ 泄漏（AC-9）"
        );
    }

    /// TC-M6-1（AC-9）：同内容、悬殊帧数 ⇒ 账本一致有界；稳态 K 轮账本增量 == 0；
    /// per-block 缓存条目数 == 块数（有界 ∝ 内容，不 ∝ 帧）。
    #[test]
    fn t_m6_1_cache_ledger_bounded_and_steady() {
        // 持全局锁：稳态「账本增量==0」依赖空闲帧早退——并行翻全局态会触发
        // 全量重建使增量非零（假红）；M4 起的既有纪律。
        let _g = lock_colors(true);
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        crate::tui_style::set_lang(soxbot_core::i18n::Lang::Zh);
        let chunks: Vec<&str> = vec![
            "流式分片一：普通正文，长度足以在窄宽度下换行若干行。\n",
            "流式分片二：含 `行内代码` 与 **加粗** 的正文片段。\n",
            "流式分片三：普通正文，另一段足够长的文本。\n",
            "流式分片四：普通正文，继续填充内容。\n",
        ];
        // 路径 A：逐帧推 1 片 ×16 帧 + 8 空闲帧；路径 B：一次推 4 片 ×4 帧 + 200 空闲帧。
        // 内容相同、帧数悬殊——若缓存 ∝ 帧数增长，B 必爆上界。
        let mut a = TuiDocument::new();
        let mut rca = RowCache::new();
        for c in &chunks {
            for _ in 0..4 {
                a.push_text(c);
            }
            let _ = rca.lines(&mut a, 40, None).to_vec();
        }
        for _ in 0..8 {
            let _ = rca.lines(&mut a, 40, None).to_vec();
        }
        t_m6_assert_bounded(&a, &rca, "路径 A");

        let mut b = TuiDocument::new();
        let mut rcb = RowCache::new();
        for c in &chunks {
            for _ in 0..4 {
                b.push_text(c);
            }
        }
        let _ = rcb.lines(&mut b, 40, None).to_vec();
        for _ in 0..200 {
            let _ = rcb.lines(&mut b, 40, None).to_vec();
        }
        t_m6_assert_bounded(&b, &rcb, "路径 B（200 空闲帧）");

        assert_eq!(
            a.block_caches.len(),
            a.block_count(),
            "per-block 缓存条目应与块数一致（有界 ∝ 内容）"
        );
        assert_eq!(b.block_caches.len(), b.block_count());

        // 稳态：纯空闲帧 30 轮，账本增量必须 == 0（「末 K 轮分配增量 ≈ 0」的机械形态）。
        let before = t_m6_ledger(&a, &rca);
        for _ in 0..30 {
            let _ = rca.lines(&mut a, 40, None).to_vec();
        }
        assert_eq!(
            t_m6_ledger(&a, &rca),
            before,
            "稳态 30 空闲帧账本增量 != 0 ⇒ 空闲路径在增长缓存（AC-9）"
        );
    }

    /// TC-M6-2（AC-9 变异）：向缓存路径注入无界增长（每轮倍增扁平行缓存——模拟
    /// 「extend 而非 clear+extend」的实现缺陷；同模块测试直接触达私有容器），
    /// 判据函数必须在数轮内红（`#[should_panic]` 捕获 = 「注入泄漏 ⇒ 红」的机械实证）。
    #[test]
    #[should_panic(expected = "缓存账本")]
    fn t_m6_2_injected_leak_is_red() {
        // 必须持全局锁：注入的膨胀滞留依赖「空闲帧早退」（params_unchanged）——
        // 并行测试翻主题/语言 ⇒ 参数变 ⇒ 全量重建 clear ⇒ 注入被擦 ⇒ 恒不红
        // （2026-10-31 全量 unit 实测复现；M4 起的既有纪律）。
        let _g = lock_colors(true);
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        crate::tui_style::set_lang(soxbot_core::i18n::Lang::Zh);
        let mut d = TuiDocument::new();
        let mut rc = RowCache::new();
        d.push_text("基准内容：若干行正文。\n第二行。\n第三行。\n");
        let _ = rc.lines(&mut d, 40, None).to_vec();
        t_m6_assert_bounded(&d, &rc, "注入前（必须先绿，防基准即红）");
        for _ in 0..12 {
            let grown = d.cached_all_lines.clone();
            d.cached_all_lines.extend(grown); // 注入泄漏：只增长、不压缩
            let _ = rc.lines(&mut d, 40, None).to_vec(); // 空闲帧不清理（缺陷形态）
        }
        t_m6_assert_bounded(&d, &rc, "注入后（必须红）");
    }
}
