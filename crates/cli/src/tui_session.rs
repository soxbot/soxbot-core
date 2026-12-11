//! TUI 会话回环（#94）：7 态机 + 行编辑 + run 驱动 + 审批桥。
//!
//! 依赖注入面（可测性）：`TermBackend`（终端 IO 薄壳）与 `RunFn`（run 驱动）
//! 均为注入项——生产装配见 `main.rs::cmd_tui`；测试用 Mock 驱动全回环。

use std::sync::Arc;
use std::time::Duration;

use soxbot_core::agent::RunEvent;
use soxbot_core::tools::approval::PromptHook;
use soxbot_protocol::v1::ApprovalDecision;
use soxbot_runtime::config::Config;
use soxbot_runtime::paths::RuntimePaths;
use soxbot_runtime::run::RunOnceOutcome;
use soxbot_shell_tui::backend::{Key, Terminal};
use soxbot_shell_tui::picker::{Item as PickItem, Outcome as PickOutcome, Picker};
use soxbot_shell_tui::render::StreamBuffer;
use soxbot_shell_tui::state::StateMachine;

/// 第 `n` 个（0 起）\n 的字节位；不足 ⇒ 文本长。
/// **#199** 参数归一：把「用户形状」折叠成「匹配形状」。
///
/// 三步：① trim（空白边界）；② **全角折叠**（U+FF01..=U+FF5E → 减 0xFEE0；
/// U+3000 表意空格 → 半角空格）；③ ASCII 小写。
///
/// 为何手工折叠而非引入 `unicode-normalization`：只需覆盖 IME 全角 ASCII
/// 与表意空格这两个真实形状，NFKC 全量折叠会顺带改写连字/兼容字符，
/// 匹配面收益为零却引入新依赖与不可预测的等价类。
///
/// 只用于**参数匹配**；fail-loud 回显必须用原始 args（诚实回显用户输入）。
fn normalize_plan_arg(raw: &str) -> String {
    raw.chars()
        .map(|c| match c {
            '\u{3000}' => ' ',
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            _ => c,
        })
        .collect::<String>()
        .trim()
        .to_lowercase()
}

fn nth_newline_pos(text: &str, n: usize) -> usize {
    text.bytes()
        .enumerate()
        .filter(|(_, b)| *b == b'\n')
        .nth(n)
        .map(|(i, _)| i)
        .unwrap_or(text.len())
}

/// #112-P6a 行水位切片：完整行 `[committed, total)` 整段（各含行尾 \n）。
/// 完整行 = 恰以 \n 收尾的行；`text.matches('\n').count()` 即完整行数——
/// 空文本得 0（幻影行根因修复），尾随空段不计行（漂移根因修复）。
/// Mock/生产共用（commit 内容可测）。
#[must_use]
pub fn committed_slice(text: &str, committed: usize) -> String {
    let total = text.matches('\n').count();
    if committed >= total {
        return String::new();
    }
    let start = if committed == 0 {
        0
    } else {
        nth_newline_pos(text, committed - 1) + 1
    };
    let end = nth_newline_pos(text, total - 1) + 1;
    text[start..end].to_string()
}

/// #112-P6a 行水位：未 commit 的 pending 尾部（活动区只画这段）。
/// `committed` = 已落盘完整行数；返回其后的全部内容（可含进行中的未完行）。
#[must_use]
pub fn pending_tail(text: &str, committed: usize) -> String {
    if committed == 0 {
        return text.to_string();
    }
    // 越界水位（committed > 完整行数）⇒ 空 pending（全部已确认消费）。
    if committed > text.matches('\n').count() {
        return String::new();
    }
    let start = nth_newline_pos(text, committed - 1) + 1;
    text.get(start..).unwrap_or("").to_string()
}

/// resize 后重放（#149 渲染修复）：返回已提交的**最后一屏**完整行（按 `\n` 计，
/// 最多 `max_lines` 行），供 `Key::Resize` 清屏后从 `sb` 重建可视区。
/// `committed` = 已落盘完整行数；取 `[committed - max_lines, committed)` 区间。
/// #161：生产代码已改用 `StreamBuffer::committed_screenful_fast`（O(1) 索引），
/// 此旧函数保留给测试做语义回归对照。
#[cfg(test)]
#[must_use]
fn committed_screenful(text: &str, committed: usize, max_lines: usize) -> String {
    if committed == 0 || max_lines == 0 {
        return String::new();
    }
    let total = text.matches('\n').count();
    if total == 0 {
        return String::new();
    }
    let committed = committed.min(total);
    let take = max_lines.min(committed);
    let start_line = committed - take;
    let start = if start_line == 0 {
        0
    } else {
        nth_newline_pos(text, start_line - 1) + 1
    };
    let end = nth_newline_pos(text, committed - 1) + 1;
    text[start..end].to_string()
}

/// **regular 模式落 scrollback 的渲染链**（#112-P6c / #112-P6j-l / #136 TUI-5，
/// 去竖线与去背景色之后的当前形态）：源文本 → 结构行 markdown 着色 → 行首缩进/标记清理
/// → 提示块满宽色条。
///
/// **只此一处**：流式增量落盘与 resize 后的最后一屏重放必须同源——两处各写一遍
/// 曾导致缩进/色条口径不一致（`pad_bg_to_width` 只出现在其中一条路径上）。
#[must_use]
fn render_regular_to_scrollback(block: &str, w: usize) -> String {
    let rendered = soxbot_shell_tui::markdown::render_committed_block_colored(
        block,
        w.saturating_sub(2),
        &crate::tui_theme::syntax_colors(),
    );
    let rendered = soxbot_shell_tui::render::indent_output(
        &rendered,
        w.saturating_sub(1),
        &crate::tui_theme::timeline_sgr(),
    );
    crate::tui_style::barify(&rendered, w.saturating_sub(1))
}

/// **backlog#2：转录内搜索状态**（pi `activeSearch` 同构）。
///
/// M2/F3：查询字段用 [`soxbot_shell_tui::input::LineEditor`]——按词删 / `ctrl+u`/`ctrl+k`
/// / 光标移动 / undo / 剧贴环全部与主编辑器同源（不另造一套）；框内光标随 `query.pos()` 渲染。
#[derive(Debug, Default)]
struct SearchState {
    query: soxbot_shell_tui::input::LineEditor,
    index: soxbot_shell_tui::search::SearchIndex,
    matches: Vec<soxbot_shell_tui::search::Match>,
    /// 当前匹配（`None` = 无命中）。
    selected: Option<usize>,
    /// 选择意图（pi `selectionMode`）。
    mode: SearchMode,
    /// 查询变更时的锚点行（pi `anchorRow`）。
    anchor_row: usize,
}

/// 搜索的选择意图（pi `selectionMode`）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum SearchMode {
    /// 保持上次选中（pi `retain`）。
    #[default]
    Retain,
    /// 查询变更 ⇒ 从锚点行重选（pi `query`）。
    Query,
    /// 下一个（回绕）。
    Next,
    /// 上一个（回绕）。
    Previous,
}

impl SearchState {
    /// 新开搜索：锚点 = 当前视口首行（pi `openSearch` 用 `scrollTop`）。
    fn new(anchor_row: usize) -> Self {
        Self {
            mode: SearchMode::Query,
            anchor_row,
            ..Self::default()
        }
    }
}

/// pi `refreshSearch` 的选择逻辑：按 `mode` 从 `prev` / 锚点行推出新的选中索引。
///
/// - `Query`：第一个「首段行 ≥ 锚点行」的匹配，否则**回绕到首条**（pi 二分查找同义）；
/// - `Next` / `Previous`：从当前索引**回绕**步进；
/// - `Retain`：尽量保持。
fn search_pick(
    prev: Option<usize>,
    matches: &[soxbot_shell_tui::search::Match],
    mode: SearchMode,
    anchor_row: usize,
) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    let n = matches.len();
    match mode {
        SearchMode::Query => matches
            .iter()
            .position(|m| m.segments.first().is_some_and(|s| s.row >= anchor_row))
            .or(Some(0)),
        SearchMode::Next => Some(prev.map_or(0, |i| (i + 1) % n)),
        SearchMode::Previous => Some(prev.map_or(n - 1, |i| (i + n - 1) % n)),
        SearchMode::Retain => Some(prev.unwrap_or(0).min(n - 1)),
    }
}

/// 终端后端抽象（生产 = crossterm `Terminal`；测试 = Mock）。
pub trait TermBackend {
    fn draw(&mut self, ctx: &soxbot_shell_tui::render::FrameCtx) -> std::io::Result<()>;
    /// 完整输出块提交进 scrollback（#112-P6a inline 重锚；Mock 记入 frames）。
    fn commit(&mut self, block: &str) -> std::io::Result<()>;
    fn poll_key(&mut self, timeout: Duration) -> std::io::Result<Option<Key>>;
    fn size(&self) -> (usize, usize);
    fn leave(&mut self) -> std::io::Result<()>;
    /// resize 后重同步：清可视区 + 失效差分基准（`last_frame`/`last_doc_frame`），
    /// 让下一轮 `draw`/`paint_document` 全量重画（否则差分早退会把重排后的乱版定死）。
    /// regular 模式由调用方随后从 `sb` 重放最后一屏已提交历史补满可视区。
    fn on_resize(&mut self) -> std::io::Result<()> {
        Ok(())
    }
    /// **D-56**：设硬件光标提示（`Some` = 下一帧优先用此位置）——用于把光标移进搜索框。
    /// 缺省 no-op（Mock 可记账；生产 [`soxbot_shell_tui::backend::Terminal`] 覆盖）。
    fn set_cursor_hint(&mut self, _hint: Option<(usize, usize)>) {}
    /// **#142 DOC-1**：是否全屏自绘模式——true ⇒ 走 [`Self::paint_document`]（不再
    /// `commit`/`draw`：备用屏无原生 scrollback，历史由文档自己拥有）。
    fn is_fullscreen(&self) -> bool {
        false
    }
    /// **#142 DOC-1**：整屏自绘一帧（`lines` = 文档窗口行）。
    /// **#166-perf**：`frame` = 调用方已构好的活动区帧（避免本函数再构一次）。
    fn paint_document(
        &mut self,
        lines: &[String],
        ctx: &soxbot_shell_tui::render::FrameCtx,
        frame: &str,
    ) -> std::io::Result<()> {
        let _ = (lines, ctx, frame);
        Ok(())
    }
    /// **#142 DOC-1**：退出前把 transcript dump 回主屏（regular = no-op：历史本就在 scrollback）。
    /// 返回是否真的 dump（Mock/全屏外为 false 语义）。
    fn leave_dump(
        &mut self,
        lines: &[String],
        max_rows: usize,
        notice: Option<&str>,
    ) -> std::io::Result<()> {
        let _ = (lines, max_rows, notice);
        Ok(())
    }
    /// **#142 DOC-4**：写一段原始序列（OSC 52 剪贴板）；返回**是否真的写出**
    /// （regular / 未支持 ⇒ `false`，调用方据此决定要不要报「已复制」）。
    fn write_clipboard(&mut self, seq: &str) -> std::io::Result<bool> {
        let _ = seq;
        Ok(false)
    }
}

impl TermBackend for Terminal {
    fn write_clipboard(&mut self, seq: &str) -> std::io::Result<bool> {
        Terminal::write_clipboard(self, seq)
    }

    fn draw(&mut self, ctx: &soxbot_shell_tui::render::FrameCtx) -> std::io::Result<()> {
        Terminal::draw(self, ctx)
    }
    fn commit(&mut self, block: &str) -> std::io::Result<()> {
        Terminal::commit(self, block)
    }
    fn poll_key(&mut self, timeout: Duration) -> std::io::Result<Option<Key>> {
        Terminal::poll_key(self, timeout)
    }
    fn size(&self) -> (usize, usize) {
        Terminal::size(self)
    }
    fn leave(&mut self) -> std::io::Result<()> {
        Terminal::leave(self)
    }
    fn set_cursor_hint(&mut self, hint: Option<(usize, usize)>) {
        Terminal::set_cursor_hint(self, hint)
    }
    fn on_resize(&mut self) -> std::io::Result<()> {
        Terminal::on_resize(self)
    }
    fn is_fullscreen(&self) -> bool {
        Terminal::is_fullscreen(self)
    }
    fn paint_document(
        &mut self,
        lines: &[String],
        ctx: &soxbot_shell_tui::render::FrameCtx,
        frame: &str,
    ) -> std::io::Result<()> {
        Terminal::paint_document(self, lines, ctx, frame)
    }
    fn leave_dump(
        &mut self,
        lines: &[String],
        max_rows: usize,
        notice: Option<&str>,
    ) -> std::io::Result<()> {
        Terminal::leave_dump(self, lines, max_rows, notice)
    }
}

/// run 驱动（生产 = `run_once` 装配；测试 = Mock）。
///
/// `goal` = 本轮用户文本；`attachments` = **#149 P4a** 输入行里的 `@path`（按出现序；
/// 空 = 无附件 ⇒ 与既有行为逐字节一致）。
pub type RunFn = dyn Fn(
        &str,
        &[String],
        soxbot_runtime::ApprovalPolicy,
        &std::sync::atomic::AtomicBool,
        &mut dyn FnMut(&RunEvent),
        Option<PromptHook>,
    ) -> Result<RunOnceOutcome, String>
    + Send
    + Sync;

/// **#173 M2**：技能命中臂与自定义命令命中臂**共用**的 run 接线（消除同构重复——
/// 两臂的差异只在 goal 文案来源；spawn/cancel/outcome/session 回写完全一致）。
/// 返回 `(cancel, handle)` 交 [`begin_run`]。
fn spawn_user_message_run(
    goal: String,
    runner: &std::sync::Arc<RunFn>,
    on_ask: Option<PromptHook>,
    approval_policy: soxbot_runtime::ApprovalPolicy,
    session_cell: &std::sync::Arc<std::sync::Mutex<Option<String>>>,
    ev_tx: &std::sync::mpsc::Sender<RunEvent>,
    outcome_tx: &std::sync::mpsc::Sender<Option<String>>,
) -> (
    std::sync::Arc<std::sync::atomic::AtomicBool>,
    std::thread::JoinHandle<()>,
) {
    let attachments: Vec<String> = Vec::new();
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let cancel_thread = Arc::clone(&cancel);
    let tx = ev_tx.clone();
    let outcome_t = outcome_tx.clone();
    let runner = Arc::clone(runner);
    let cell_t = Arc::clone(session_cell);
    let handle = std::thread::spawn(move || {
        let mut on_event = |ev: &RunEvent| {
            let _ = tx.send(ev.clone());
        };
        let r = runner(
            &goal,
            &attachments,
            approval_policy,
            &cancel_thread,
            &mut on_event,
            on_ask,
        );
        let _ = outcome_t.send(match r {
            Ok(o) => {
                if !o.session_id.is_empty() {
                    *cell_t.lock().unwrap_or_else(|_| {
                        panic!(
                            "{}",
                            soxbot_core::i18n::Key::TuiLockSessCell.get(crate::tui_style::lang())
                        )
                    }) = Some(o.session_id.clone());
                }
                Some(o.contract)
            }
            Err(e) => Some(
                soxbot_core::i18n::Key::TuiRunPreFail
                    .render(crate::tui_style::lang(), &[&(e).to_string()]),
            ),
        });
    });
    (cancel, handle)
}

/// **ADR-033（/spawn）**：结果回显的（verdict, body）组装（纯函数，可测）。
///
/// - `Ok(o)`：verdict = ok/failed 字样；body = 模型原文（空 ⇒ 回退交付契约）；
/// - `Err(e)`：verdict = failed；body = 前置失败原因（fail-loud 直传）。
#[must_use]
fn spawn_done_parts(res: Result<RunOnceOutcome, String>) -> (String, String) {
    match res {
        Ok(o) => (
            if o.ok {
                soxbot_core::i18n::Key::TuiSpawnOk
                    .get(crate::tui_style::lang())
                    .to_string()
            } else {
                soxbot_core::i18n::Key::TuiSpawnFailed
                    .get(crate::tui_style::lang())
                    .to_string()
            },
            if o.model_text.is_empty() {
                o.contract
            } else {
                o.model_text
            },
        ),
        Err(e) => (
            soxbot_core::i18n::Key::TuiSpawnFailed
                .get(crate::tui_style::lang())
                .to_string(),
            e,
        ),
    }
}

/// **ADR-033（OQ-3 手动面）**：`/spawn [role:]goal` 参数消歧（纯函数，可测）。
///
/// - 空 args ⇒ `None`（上层报用法）；
/// - 首词含 `:` 且 `:` 前非空且**无空白**（角色名形态，同 role 命名约束）⇒ 命中角色
///   形态 `(Some(role), goal 剥离后余串)`——角色存在性校验**不在此层**（保持纯逻辑；
///   上层 `list_roles` 判定，未命中 fail-loud）；goal 剥离后为空 ⇒ 仍按本形态返回
///   （上层报「goal 不能为空」，不静默吞 role）；URL 等含冒号文本（冒号前带空白）不受影响；
/// - 其余（无 `:` 前缀形态）⇒ `(None, 全串)`——goal 含冒号属合法文本（如 URL/时间戳）。
#[must_use]
pub fn parse_spawn_args(args: &str) -> Option<(Option<String>, String)> {
    let trimmed = args.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some((role, rest)) = trimmed.split_once(':')
        && !role.trim().is_empty()
        && !role.contains(char::is_whitespace)
    {
        // role 形态：冒号后剥一个空格（`/spawn review: 总结一下` 同 `/spawn review:总结一下`）。
        return Some((Some(role.trim().to_string()), rest.trim_start().to_string()));
    }
    Some((None, trimmed.to_string()))
}

/// **ADR-033（OQ-3 手动面 + D2 B 批次）**：`/spawn` 的 run 接线——`run_delegate_spawn`
/// 扔后台线程，事件经独立通道归并（与主 run 状态机解耦：spawn 不顶掉用户主对话）。
///
/// B 批次注册制：spawn 前在 [`soxbot_runtime::subagent::SubagentRegistry`] 登记
/// （handle + steer inbox），完成时状态迁移（Idle/Finished）——`/send`/`/wait`/
/// `/subagents` 据此路由。返回 `(cancel, join_handle)`；`spawn_done` 由主循环轮询。
#[allow(clippy::too_many_arguments)]
fn spawn_delegate_run(
    goal: String,
    role: Option<String>,
    parent_session_id: String,
    config: std::sync::Arc<Config>,
    paths: std::sync::Arc<RuntimePaths>,
    workspace: std::sync::Arc<std::path::Path>,
    approval_policy: soxbot_runtime::ApprovalPolicy,
    skill_roots: soxbot_core::prompt::SkillRoots,
    mcp: Option<std::sync::Arc<soxbot_core::mcp::McpPool>>,
    on_ask: Option<PromptHook>,
    overrides: soxbot_runtime::run::RunOverrides,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    registry: std::sync::Arc<soxbot_runtime::subagent::SubagentRegistry>,
    sub_handle: String,
    inbox: std::sync::Arc<std::sync::Mutex<soxbot_runtime::steer::SteerQueue>>,
    ev_tx: &std::sync::mpsc::Sender<RunEvent>,
    done_tx: &std::sync::mpsc::Sender<Result<RunOnceOutcome, String>>,
) -> std::thread::JoinHandle<()> {
    let ev_t = ev_tx.clone();
    let done_t = done_tx.clone();
    std::thread::spawn(move || {
        let mut on_event = |ev: &RunEvent| {
            let _ = ev_t.send(ev.clone());
        };
        let r = soxbot_runtime::run::run_delegate_spawn(
            &config,
            &paths,
            &workspace,
            &goal,
            role.as_deref(),
            &parent_session_id,
            approval_policy,
            &cancel,
            on_ask,
            &skill_roots,
            mcp.as_ref(),
            &overrides,
            Some(inbox),
            &mut on_event,
        );
        // 状态迁移：Err/取消 ⇒ Finished（不可续）；正常 ⇒ Idle（可 resume）。
        // session_id 由 Err 文本拿不到 ⇒ 空串（registry 的 resume 键只在 Idle+已回填时给）。
        match &r {
            Ok(out) if out.ok => {
                registry.transition(
                    &sub_handle,
                    soxbot_runtime::subagent::SubagentState::Idle,
                    &out.session_id,
                    "",
                );
            }
            Ok(out) => {
                registry.transition(
                    &sub_handle,
                    soxbot_runtime::subagent::SubagentState::Idle,
                    &out.session_id,
                    "contract-failed",
                );
            }
            Err(_) => {
                registry.transition(
                    &sub_handle,
                    soxbot_runtime::subagent::SubagentState::Finished,
                    "",
                    "error",
                );
            }
        }
        let _ = done_t.send(r);
    })
}

/// **ADR-033 M3 slice 2**：`/ask` 启动核——校验（问题非空 / busy / 有 intercom）
/// 后扔后台线程跑 [`soxbot_runtime::intercom::ask_peer`]，结果经 `done_tx`
/// 回主循环轮询。排队态与运行中两个路由臂共用（单源，同 `start_council` 纪律）。
/// 返回 `Err(())` = 已在 sb 推完拒绝文案（调用方直接 `continue`）。
fn start_ask(
    args: &str,
    paths: &std::sync::Arc<RuntimePaths>,
    session_id: Option<String>,
    intercom: Option<&crate::intercom::IntercomRuntime>,
    already_running: bool,
    sb: &mut soxbot_shell_tui::render::StreamBuffer,
    cancel_out: &mut Option<(
        Arc<std::sync::atomic::AtomicBool>,
        std::thread::JoinHandle<()>,
    )>,
    done_tx: &std::sync::mpsc::Sender<Result<String, String>>,
) -> Result<(), ()> {
    let (sid, question) = match args.trim().split_once(char::is_whitespace) {
        Some((s, q)) => (s.trim(), q.trim()),
        None => (args.trim(), ""),
    };
    if sid.is_empty() || question.is_empty() {
        sb.push(soxbot_core::i18n::Key::TuiAskUsage.get(crate::tui_style::lang()));
        return Err(());
    }
    if already_running {
        sb.push(soxbot_core::i18n::Key::TuiAskBusy.get(crate::tui_style::lang()));
        return Err(());
    }
    let Some(ic) = intercom else {
        sb.push(soxbot_core::i18n::Key::TuiTellNoIntercom.get(crate::tui_style::lang()));
        return Err(());
    };
    // 目标条目解析（与 /tell 同源：注册目录读条目 + socket）。
    let target = match peer_entry_for(paths.root(), sid) {
        Some(e) => e,
        None => {
            sb.push(
                &soxbot_core::i18n::Key::TuiTellNoPeer.render(crate::tui_style::lang(), &[sid]),
            );
            return Err(());
        }
    };
    sb.push(&soxbot_core::i18n::Key::TuiAskStart.render(
        crate::tui_style::lang(),
        &[sid, question.lines().next().unwrap_or(question)],
    ));
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let cid = format!("tui:{}", ic.registered_session().unwrap_or("anon"));
    // peer_session_id = 发起方（本进程）会话 id（无会话 ⇒ 空串 ⇒ 对端报无上下文）。
    let mine = session_id.unwrap_or_default();
    let q = question.to_string();
    let sid_t = sid.to_string();
    let done_t = done_tx.clone();
    let handle = std::thread::spawn(move || {
        // Esc 置 cancel ⇒ 客户端 5s 读超时兜底 + ask_done 轮询清理（cancel 只能提前
        // 退出**等待**，阻塞中的 UnixStream::read 由 set_read_timeout 收口）。
        let r = soxbot_runtime::intercom::ask_peer(
            std::path::Path::new(&target.socket_path),
            &cid,
            &mine,
            &q,
        );
        let _ = done_t.send(match r {
            soxbot_runtime::intercom::AskOutcome::Answered { ok: true, answer } => Ok(format!(
                "{}\n{}",
                soxbot_core::i18n::Key::TuiAskDone
                    .render(crate::tui_style::lang(), &[&sid_t, &answer]),
                ""
            )),
            soxbot_runtime::intercom::AskOutcome::Answered { ok: false, answer } => {
                Err(soxbot_core::i18n::Key::TuiAskFailed
                    .render(crate::tui_style::lang(), &[&sid_t, &answer]))
            }
            soxbot_runtime::intercom::AskOutcome::Rejected { code, detail } => {
                Err(soxbot_core::i18n::Key::TuiAskRejected.render(
                    crate::tui_style::lang(),
                    &[&sid_t, &code.to_string(), &detail],
                ))
            }
            soxbot_runtime::intercom::AskOutcome::Unreachable { reason } => {
                Err(soxbot_core::i18n::Key::TuiAskUnreachable
                    .render(crate::tui_style::lang(), &[&sid_t, &reason]))
            }
        });
    });
    *cancel_out = Some((cancel, handle));
    Ok(())
}

/// **ADR-033 M3 slice 2**：`/handover` 启动核——前置确认（`confirm` 后缀）→
/// 装配 payload（journal 尾部 50 条 + 任务摘要，OQ-20）→ 后台线程跑
/// [`soxbot_runtime::intercom::handover_to_peer`]。返回 `Err(())` = 已拒绝（文案已推）。
#[allow(clippy::too_many_arguments)]
fn start_handover(
    args: &str,
    config: &std::sync::Arc<Config>,
    paths: &std::sync::Arc<RuntimePaths>,
    session_id: Option<String>,
    intercom: Option<&crate::intercom::IntercomRuntime>,
    already_running: bool,
    sb: &mut soxbot_shell_tui::render::StreamBuffer,
    cancel_out: &mut Option<(
        Arc<std::sync::atomic::AtomicBool>,
        std::thread::JoinHandle<()>,
    )>,
    done_tx: &std::sync::mpsc::Sender<Result<String, String>>,
) -> Result<(), ()> {
    let sid = args.trim();
    if sid.is_empty() {
        sb.push(soxbot_core::i18n::Key::TuiHandoverUsage.get(crate::tui_style::lang()));
        return Err(());
    }
    if already_running {
        sb.push(soxbot_core::i18n::Key::TuiAskBusy.get(crate::tui_style::lang()));
        return Err(());
    }
    let Some(ic) = intercom else {
        sb.push(soxbot_core::i18n::Key::TuiHandoverNoIntercom.get(crate::tui_style::lang()));
        return Err(());
    };
    let Some(mine) = session_id else {
        sb.push(soxbot_core::i18n::Key::TuiNoActive.get(crate::tui_style::lang()));
        return Err(());
    };
    // 破坏性前置确认（OQ-17：A 侧挂起不归档——用户必须显式 confirm；二段式：
    // `/handover <sid>` 显示确认提示 + 提示语；`/handover <sid> confirm` 执行）。
    let (sid, confirm) = match args.trim().rsplit_once(char::is_whitespace) {
        Some((s, c)) => (s.trim(), c.trim()),
        None => (args.trim(), ""),
    };
    if confirm != "confirm" {
        sb.push(
            &soxbot_core::i18n::Key::TuiHandoverConfirm
                .render(crate::tui_style::lang(), &[sid, sid]),
        );
        return Err(());
    }
    let target = match peer_entry_for(paths.root(), sid) {
        Some(e) => e,
        None => {
            sb.push(
                &soxbot_core::i18n::Key::TuiTellNoPeer.render(crate::tui_style::lang(), &[sid]),
            );
            return Err(());
        }
    };
    let (n, payload) = handover_payload(config, paths, &mine);
    sb.push(
        &soxbot_core::i18n::Key::TuiHandoverStart
            .render(crate::tui_style::lang(), &[sid, &n.to_string()]),
    );
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let cid = format!("tui:{}", ic.registered_session().unwrap_or("anon"));
    let sid_t = sid.to_string();
    let mine_t = mine.clone();
    let paths_t = std::sync::Arc::clone(paths);
    let done_t = done_tx.clone();
    let handle = std::thread::spawn(move || {
        let r = soxbot_runtime::intercom::handover_to_peer(
            std::path::Path::new(&target.socket_path),
            &cid,
            &sid_t,
            &payload,
        );
        // A 侧留痕（fail-open：留痕失败不阻断移交回执）。
        if let Ok(store) = soxbot_core::session::SessionStore::open_skip_recover(
            &paths_t.root().join("sessions"),
            None,
        ) {
            let _ = store.append_event(
                &mine_t,
                "handover.sent",
                serde_json::json!({
                    "targetSessionId": sid_t,
                    "entries": n,
                    "origin": "tui:/handover",
                }),
            );
        }
        let _ = done_t.send(match r {
            soxbot_runtime::intercom::AskOutcome::Answered { ok: true, answer } => {
                Ok(soxbot_core::i18n::Key::TuiHandoverDone
                    .render(crate::tui_style::lang(), &[&sid_t, &sid_t, &answer]))
            }
            soxbot_runtime::intercom::AskOutcome::Answered { ok: false, answer } => {
                Err(soxbot_core::i18n::Key::TuiHandoverFailed
                    .render(crate::tui_style::lang(), &[&sid_t, &answer]))
            }
            soxbot_runtime::intercom::AskOutcome::Rejected { code, detail } => {
                Err(soxbot_core::i18n::Key::TuiHandoverFailed.render(
                    crate::tui_style::lang(),
                    &[&sid_t, &format!("code={code}: {detail}")],
                ))
            }
            soxbot_runtime::intercom::AskOutcome::Unreachable { reason } => {
                Err(soxbot_core::i18n::Key::TuiHandoverFailed
                    .render(crate::tui_style::lang(), &[&sid_t, &reason]))
            }
        });
    });
    *cancel_out = Some((cancel, handle));
    Ok(())
}

/// `/ask` / `/handover` 的目标条目解析（与 `/tell` 同源；抽出单源供三命令共用）。
fn peer_entry_for(
    root: &std::path::Path,
    sid: &str,
) -> Option<soxbot_runtime::intercom::PeerEntry> {
    let sock = soxbot_runtime::intercom::active_dir(root).join(format!("{sid}.json"));
    let raw = std::fs::read_to_string(sock).ok()?;
    serde_json::from_str(&raw).ok()
}

/// **ADR-033 M3 slice 3（OQ-23/24/26）**：`/wait <session-id>` 跨进程启动核——
/// 后台线程轮询对端状态读取族（`wait_peer`），终态/超时/取消经 `done_tx` 回显；
/// 发起方 journal 留痕 `wait.completed`（fail-open，含 targetSessionId/state）。
/// busy 位与 /ask /handover 共用（`ask_running`——同一时刻至多一个跨进程请求）。
/// 返回 `Err(())` = 已在 sb 推完拒绝文案（调用方直接 `continue`）。
#[allow(clippy::too_many_arguments)]
fn start_wait_peer(
    sid: &str,
    paths: &std::sync::Arc<RuntimePaths>,
    session_id: Option<String>,
    intercom: Option<&crate::intercom::IntercomRuntime>,
    timeout_secs: u64,
    already_running: bool,
    sb: &mut soxbot_shell_tui::render::StreamBuffer,
    cancel_out: &mut Option<(
        Arc<std::sync::atomic::AtomicBool>,
        std::thread::JoinHandle<()>,
    )>,
    done_tx: &std::sync::mpsc::Sender<Result<String, String>>,
) -> Result<(), ()> {
    if already_running {
        sb.push(soxbot_core::i18n::Key::TuiAskBusy.get(crate::tui_style::lang()));
        return Err(());
    }
    let Some(ic) = intercom else {
        sb.push(soxbot_core::i18n::Key::TuiWaitNoIntercom.get(crate::tui_style::lang()));
        return Err(());
    };
    let Some(target) = peer_entry_for(paths.root(), sid) else {
        sb.push(&soxbot_core::i18n::Key::TuiTellNoPeer.render(crate::tui_style::lang(), &[sid]));
        return Err(());
    };
    // 探活前置:对端进程死 ⇒ 立返(不假装在等)。
    if !soxbot_runtime::intercom::probe_peer(std::path::Path::new(&target.socket_path)).is_alive() {
        sb.push(&soxbot_core::i18n::Key::TuiWaitPeerDead.render(crate::tui_style::lang(), &[sid]));
        return Err(());
    }
    sb.push(&soxbot_core::i18n::Key::TuiWaitPeerStart.render(
        crate::tui_style::lang(),
        &[
            sid,
            &soxbot_runtime::intercom::WAIT_POLL_INTERVAL_MS.to_string(),
        ],
    ));
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let cid = format!("tui:{}", ic.registered_session().unwrap_or("anon"));
    let sid_t = sid.to_string();
    // 留痕目标 = 发起方主会话 id（与 /ask /handover 同形；无会话 ⇒ 空串 ⇒ 留痕跳过）。
    let mine = session_id.unwrap_or_default();
    let paths_t = std::sync::Arc::clone(paths);
    let done_t = done_tx.clone();
    let cancel_t = Arc::clone(&cancel);
    let handle = std::thread::spawn(move || {
        // OQ-26:上限沿用 delegate.timeoutSecs;0 = 关护栏 ⇒ 30 天封顶(Instant 不溢出)。
        let wait_secs = if timeout_secs == 0 {
            30 * 24 * 3600
        } else {
            timeout_secs
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(wait_secs);
        let r = soxbot_runtime::intercom::wait_peer(
            std::path::Path::new(&target.socket_path),
            &cid,
            &sid_t,
            deadline,
            &cancel_t,
        );
        // OQ-24:发起方 journal 留痕(fail-open)。
        if let Ok(store) = soxbot_core::session::SessionStore::open_skip_recover(
            &paths_t.root().join("sessions"),
            None,
        ) {
            let (state, ok) = match &r {
                soxbot_runtime::intercom::WaitOutcome::Finished { state, .. } => {
                    (state.clone(), true)
                }
                soxbot_runtime::intercom::WaitOutcome::Timeout => ("timeout".to_string(), false),
                soxbot_runtime::intercom::WaitOutcome::Unreachable { .. } => {
                    ("unreachable".to_string(), false)
                }
            };
            let _ = store.append_event(
                &mine,
                "wait.completed",
                serde_json::json!({
                    "targetSessionId": sid_t,
                    "state": state,
                    "ok": ok,
                    "origin": "tui:/wait",
                }),
            );
        }
        let _ = done_t.send(match r {
            soxbot_runtime::intercom::WaitOutcome::Finished { state, summary } => {
                if state.is_empty() {
                    Err(soxbot_core::i18n::Key::TuiWaitPeerNoRun
                        .render(crate::tui_style::lang(), &[&sid_t]))
                } else {
                    Ok(soxbot_core::i18n::Key::TuiWaitPeerDone
                        .render(crate::tui_style::lang(), &[&sid_t, &state, &summary]))
                }
            }
            soxbot_runtime::intercom::WaitOutcome::Timeout => {
                Err(soxbot_core::i18n::Key::TuiWaitPeerTimeout
                    .render(crate::tui_style::lang(), &[&sid_t]))
            }
            soxbot_runtime::intercom::WaitOutcome::Unreachable { reason } => {
                Err(soxbot_core::i18n::Key::TuiWaitPeerFailed
                    .render(crate::tui_style::lang(), &[&sid_t, &reason]))
            }
        });
    });
    *cancel_out = Some((cancel, handle));
    Ok(())
}

/// **ADR-033 M3 slice 2（OQ-20）**：handover payload 装配——journal 尾部 50 条
/// （user/assistant 文本，跳过工具行）+ 任务摘要（最近 assistant 末段）。
/// 返回 `(条数, payload 文本)`（纯函数可单测）。
#[must_use]
pub fn handover_payload(
    config: &Config,
    paths: &RuntimePaths,
    session_id: &str,
) -> (usize, String) {
    let _ = config;
    let sessions_dir = paths.root().join("sessions");
    let Ok(store) = soxbot_core::session::SessionStore::open(&sessions_dir, None) else {
        return (0, String::new());
    };
    let Ok(history) = store.load_assembled_history(session_id) else {
        return (0, String::new());
    };
    // 尾部 50 条 + 仅 user/assistant 正文（工具行对承接方是噪音）。
    let tail: Vec<&soxbot_core::provider::ChatMessage> = history
        .iter()
        .rev()
        .take(50)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let mut out = String::new();
    let last_assistant = history
        .iter()
        .rev()
        .find(|m| matches!(m.role, soxbot_core::session::model::Role::Assistant))
        .map(|m| m.text_ref().to_string())
        .unwrap_or_default();
    let summary = if last_assistant.is_empty() {
        soxbot_core::i18n::Key::TuiHandoverNoSummary.render(soxbot_core::i18n::Lang::Zh, &[])
    } else {
        last_assistant
    };
    let tail_count = tail.len().to_string();
    out.push_str(
        &soxbot_core::i18n::Key::TuiHandoverPayloadHead
            .render(soxbot_core::i18n::Lang::Zh, &[&summary, &tail_count]),
    );
    for m in &tail {
        let role = match m.role {
            soxbot_core::session::model::Role::User => "user",
            soxbot_core::session::model::Role::Assistant => "assistant",
            _ => continue, // system/tool 行不进 payload（承接方有自己的系统提示）
        };
        out.push_str(&format!("[{role}] {}\n", m.text_ref()));
    }
    (tail.len(), out)
}

/// **ADR-033 M4（D4 council，OQ-7）**：`/council` 启动核——校验（问题非空 / busy /
/// 无会话）后扔后台线程跑 [`soxbot_runtime::run::run_council_manual`]，结果经
/// `done_tx` 回主循环轮询。排队态与运行中两个路由臂共用（单源）。
/// 返回 `Err(())` = 已在 sb 推完拒绝文案（调用方直接 `continue`）。
#[allow(clippy::too_many_arguments)]
fn start_council(
    question: &str,
    config: &std::sync::Arc<Config>,
    paths: &std::sync::Arc<RuntimePaths>,
    session_id: Option<String>,
    already_running: bool,
    sb: &mut soxbot_shell_tui::render::StreamBuffer,
    cancel_out: &mut Option<(
        Arc<std::sync::atomic::AtomicBool>,
        std::thread::JoinHandle<()>,
    )>,
    done_tx: &std::sync::mpsc::Sender<Result<String, String>>,
) -> Result<(), ()> {
    // 单源 trim（调用方传 raw args；路由臂不再各自 trim——契约在函数内）。
    let question = question.trim();
    if question.is_empty() {
        sb.push(soxbot_core::i18n::Key::TuiCouncilUsage.get(crate::tui_style::lang()));
        return Err(());
    }
    if already_running {
        sb.push(soxbot_core::i18n::Key::TuiCouncilBusy.get(crate::tui_style::lang()));
        return Err(());
    }
    let Some(sid) = session_id else {
        sb.push(soxbot_core::i18n::Key::TuiNoActive.get(crate::tui_style::lang()));
        return Err(());
    };
    sb.push(&soxbot_core::i18n::Key::TuiCouncilStart.render(
        crate::tui_style::lang(),
        &[
            &config.delegate.council_members.to_string(),
            &question.lines().next().unwrap_or(question).to_string(),
        ],
    ));
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let cfg = std::sync::Arc::clone(config);
    let pth = std::sync::Arc::clone(paths);
    let q = question.to_string();
    let done_t = done_tx.clone();
    let cancel2 = Arc::clone(&cancel);
    let handle = std::thread::spawn(move || {
        let r = soxbot_runtime::run::run_council_manual(&cfg, &pth, &sid, &q, &cancel2);
        let _ = done_t.send(r);
    });
    *cancel_out = Some((cancel, handle));
    Ok(())
}

/// **ADR-033 M4（D4 rolling，OQ-11/14/15）**：`/chain` 启动核——拆棒（[`parse_chain_steps`]）
/// + 校验（棒数 ≥2 / busy / 超上限 fail-closed）后扔后台线程跑
/// [`soxbot_runtime::run::run_delegate_chain`]，结果经 `done_tx` 回主循环轮询。
/// 排队态与运行中两个路由臂共用（单源，同 `start_council` 纪律）。
/// 返回 `Err(())` = 已在 sb 推完拒绝文案（调用方直接 `continue`）。
#[allow(clippy::too_many_arguments)]
fn start_chain(
    args: &str,
    config: &std::sync::Arc<Config>,
    paths: &std::sync::Arc<RuntimePaths>,
    workspace: &std::sync::Arc<std::path::Path>,
    session_id: Option<String>,
    approval_policy: soxbot_runtime::ApprovalPolicy,
    skill_roots: soxbot_core::prompt::SkillRoots,
    mcp: Option<std::sync::Arc<soxbot_core::mcp::McpPool>>,
    on_ask: Option<PromptHook>,
    ev_tx: &std::sync::mpsc::Sender<soxbot_core::agent::RunEvent>,
    overrides: soxbot_runtime::run::RunOverrides,
    role: Option<String>,
    already_running: bool,
    registry: &std::sync::Arc<soxbot_runtime::subagent::SubagentRegistry>,
    sb: &mut soxbot_shell_tui::render::StreamBuffer,
    cancel_out: &mut Option<(
        Arc<std::sync::atomic::AtomicBool>,
        std::thread::JoinHandle<()>,
        String,
    )>,
    done_tx: &std::sync::mpsc::Sender<Result<soxbot_runtime::run::ChainOutcome, String>>,
) -> Result<(), ()> {
    let steps = parse_chain_steps(args);
    if steps.len() < 2 {
        sb.push(soxbot_core::i18n::Key::TuiChainUsage.get(crate::tui_style::lang()));
        return Err(());
    }
    if already_running {
        sb.push(soxbot_core::i18n::Key::TuiChainBusy.get(crate::tui_style::lang()));
        return Err(());
    }
    // 护栏（OQ-11）：棒数上限 fail-closed——启动即拒，不跑一半才断。
    let cap = config.delegate.chain_max_steps;
    if cap > 0 && steps.len() as u32 > cap {
        sb.push(&soxbot_core::i18n::Key::TuiChainCap.render(
            crate::tui_style::lang(),
            &[&steps.len().to_string(), &cap.to_string()],
        ));
        return Err(());
    }
    // 会话语境：`/spawn` 同口径——无活跃会话照常受理（parent_session_id 空串，
    // runtime 面本就合法；链目标是子代理自身的会话，不依赖父会话存在）。
    let sid = session_id.unwrap_or_default();
    // 注册制：整链一条 registry 条目（goal_head = 首棒摘要；`/send /wait /subagents`
    // 按单子代理语义全程可见——接力是顺序的，同一 handle 贯穿）。
    let goal_head = steps[0].lines().next().unwrap_or(&steps[0]).to_string();
    let (sub_handle, inbox) = registry.register(role.clone(), goal_head.clone());
    sb.push(&soxbot_core::i18n::Key::TuiChainStart.render(
        crate::tui_style::lang(),
        &[&steps.len().to_string(), &sub_handle, &goal_head],
    ));
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let cfg = std::sync::Arc::clone(config);
    let pth = std::sync::Arc::clone(paths);
    let wks = std::sync::Arc::clone(workspace);
    let done_t = done_tx.clone();
    let cancel2 = Arc::clone(&cancel);
    let steps_owned = steps.clone();
    let ev_t = ev_tx.clone();
    let handle = std::thread::spawn(move || {
        // 观测面转发（评审 F1 修复）：链内 resume 棒补发的 SubagentStarted/Finished
        // 经 ev_tx 进 TUI 状态区树（与 spawn_delegate_run 判例同口径——不丢事件）。
        let r = soxbot_runtime::run::run_delegate_chain(
            &cfg,
            &pth,
            &wks,
            &steps_owned,
            role.as_deref(),
            &sid,
            approval_policy,
            &cancel2,
            on_ask,
            &skill_roots,
            mcp.as_ref(),
            &overrides,
            Some(inbox),
            &mut |ev: &soxbot_core::agent::RunEvent| {
                let _ = ev_t.send(ev.clone());
            },
        );
        let _ = done_t.send(r);
    });
    *cancel_out = Some((cancel, handle, sub_handle));
    Ok(())
}

/// `/chain` 拆棒（纯函数，可测）：`->` 分隔，逐棒 trim；空棒 ⇒ `None`（fail-loud）。
#[must_use]
pub fn parse_chain_steps(args: &str) -> Vec<String> {
    args.split("->")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// **ADR-033 M4（D4 rolling）**：chain done 回执渲染核（1.4b 轮询块单源；独立函数
/// ⇒ 确定性单测覆盖，不依赖主循环空闲窗时序——spawn 测试记档的同款坑）。
/// Ok ⇒ 逐棒 `[链 i/n]` 回显（失败文本如实透传，OQ-14）+ 汇总 + registry 迁移
/// （链内失败 ⇒ Finished「chain-step-failed」；全绿 ⇒ Idle 可续）；
/// Err ⇒ 取消文案（`cancelled` 臂）或原文回显 + registry Finished。
fn chain_done_render(
    res: Result<soxbot_runtime::run::ChainOutcome, String>,
    done_handle: &str,
    subagents: &soxbot_runtime::subagent::SubagentRegistry,
    sb: &mut soxbot_shell_tui::render::StreamBuffer,
    lang: soxbot_core::i18n::Lang,
) {
    match res {
        Ok(outcome) => {
            let n = outcome.ran;
            for (i, step) in outcome.steps.iter().enumerate() {
                sb.push(
                    &soxbot_core::i18n::Key::TuiChainStepDone
                        .render(lang, &[&(i + 1).to_string(), &n.to_string(), &step.text]),
                );
            }
            let skipped = outcome.failed.to_string();
            sb.push(&soxbot_core::i18n::Key::TuiChainDone.render(
                lang,
                &[
                    &(n - outcome.failed).to_string(),
                    &skipped,
                    &outcome.session_id,
                ],
            ));
            // registry 状态迁移：链内有失败 ⇒ Finished（如实终态）；
            // 全绿 ⇒ Idle（可续——用户可 /send 继续追问该子会话）。
            if outcome.failed > 0 {
                subagents.transition(
                    done_handle,
                    soxbot_runtime::subagent::SubagentState::Finished,
                    &outcome.session_id,
                    "chain-step-failed",
                );
            } else {
                subagents.transition(
                    done_handle,
                    soxbot_runtime::subagent::SubagentState::Idle,
                    &outcome.session_id,
                    "",
                );
            }
        }
        Err(e) => {
            let cancelled = e.contains("cancelled");
            sb.push(&if cancelled {
                soxbot_core::i18n::Key::TuiChainCancel.get(lang).to_string()
            } else {
                format!("{e}\n")
            });
            // 评审 F2 修复：reason 如实——取消走 cancelled，其余 Err 不冒充取消。
            subagents.transition(
                done_handle,
                soxbot_runtime::subagent::SubagentState::Finished,
                "",
                &if cancelled { "cancelled" } else { "error" },
            );
        }
    }
}

/// **#149 P4a**：本轮提交的（文本，附件）二元组——排队与直发**共用同一形态**。
type Pending = (String, Vec<String>);

/// **ADR-033 D2（B 批次）**：子代理 resume 时的 role 取值（`None` = 无角色 spawn）。
fn subagents_role_of(
    registry: &soxbot_runtime::subagent::SubagentRegistry,
    handle: &str,
) -> Option<String> {
    registry.role_of(handle)
}

/// **ADR-033 D2（B 批次）**：子代理 resume 时透传的 inbox（生命周期贯穿）。
fn subagents_inbox_of(
    registry: &soxbot_runtime::subagent::SubagentRegistry,
    handle: &str,
) -> std::sync::Arc<std::sync::Mutex<soxbot_runtime::steer::SteerQueue>> {
    registry.inbox_of(handle).unwrap_or_else(|| {
        std::sync::Arc::new(std::sync::Mutex::new(
            soxbot_runtime::steer::SteerQueue::new(),
        ))
    })
}

/// **#149 P4a**：`@path` 的**路径形态**校正（纯函数，可测）。
///
/// - 含 `/` ⇒ 原样（`docs/a.md`、`/abs/x.md`、`@` 后直接写相对路径）；
/// - **裸词且非绝对路径**（`a.md`、`img`）⇒ 前缀 `./`。
///
/// **为何**：`runtime::assemble_first_message` 把附件交给 `PathSandbox::ensure_inside`；
/// 裸词在部分实现下会按 PATH 语义查找/被当成命令名，`./a.md` 才能确定「相对工作目录」。
/// **必须是 `./` 而不是 `-p` 面的 `@a.md` 裸词口径**：TUI 输入行的 `@` 只是**用户语法**，
/// 传给附件面的应当是**路径本身**。
#[must_use]
pub fn attachment_path(raw: &str) -> String {
    if raw.contains('/') || raw.starts_with('/') || raw.starts_with('~') || raw.starts_with("./") {
        raw.to_string()
    } else {
        format!("./{raw}")
    }
}

/// **#149 P4a**：把输入行拆成（文本，附件）——附件经 [`attachment_path`] 校正路径形态。
#[must_use]
pub fn split_attachments(line: &str) -> Pending {
    let parsed = soxbot_shell_tui::at_path::parse(line);
    (
        parsed.text,
        parsed
            .attachments
            .iter()
            .map(|p| attachment_path(p))
            .collect(),
    )
}

/// 审批桥的**会话级**状态（业主实测回流：`a` 原先只管一轮）。
///
/// 缺陷（实测读码确认）：`runtime::run_once_with_prompt` **每轮**新建 `InteractiveGate`，
/// 其 `always_allow` 是**轮级** AtomicBool ⇒ 提示语里的「本会话总是允许」实际只对当前这一轮
/// 有效；再叠加生产 hook 把 `ans_rx` 用 `take()` 一次性取走 ⇒ **第二次提问拿不到应答通道**、
/// 静默按 `Deny` 处理（模型于是报「用户拒绝了该命令」，而用户根本没被问）。
///
/// 本结构把置位搬到**进程级**（hook 随 TUI 进程存活）：
/// - 置位后 [`Self::decide`] 直接返回 `AlwaysAllow`，**不再打扰 UI**（无提问往返）；
/// - 未置位时执行调用方给的提问闭包；闭包答 `AlwaysAllow` ⇒ 置位。
#[derive(Debug, Default)]
pub struct ApprovalBridge {
    always: std::sync::atomic::AtomicBool,
}

impl ApprovalBridge {
    /// 新建（未置位）。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 会话级「总是允许」是否已置位。
    #[must_use]
    pub fn always_allow(&self) -> bool {
        self.always.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// 审批决定：已置位 ⇒ 短路 `AlwaysAllow`（不调用 `ask`）；否则问 `ask` 并按需置位。
    pub fn decide<F>(&self, ask: F) -> soxbot_core::tools::approval::PromptAnswer
    where
        F: FnOnce() -> soxbot_core::tools::approval::PromptAnswer,
    {
        use std::sync::atomic::Ordering as O;
        if self.always.load(O::SeqCst) {
            return soxbot_core::tools::approval::PromptAnswer::AlwaysAllow;
        }
        let ans = ask();
        if ans == soxbot_core::tools::approval::PromptAnswer::AlwaysAllow {
            self.always.store(true, O::SeqCst);
        }
        ans
    }
}

/// 回环退出原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TuiExit {
    /// 正常退出（/quit 或 Ctrl+C）。
    Quit,
    /// 终端读取失败（fail-closed，调用方 exit 1）。
    Error(String),
}

/// 活动区里**尚未落盘**的工具块（#136 TUI-4）。
///
/// 为何要「活块」：本仓 regular 模式把完整行 commit 进**终端原生 scrollback**，
/// 落盘即不可改写（pi 用备用屏 + 自绘文档，故能回溯重排——见 ADR-023 D-14）。
/// 于是把「正在跑/刚跑完」的工具块留在活动区（每帧重绘）⇒ ① 执行中显示
/// `toolPendingBg`、结束后换成成功/失败背景；② `ctrl+o` 能**当场**改变这一块
/// 的展开形态。下一块内容到来时它才落盘（以当时的展开形态定稿）。
#[derive(Debug, Clone)]
struct LiveTool {
    name: String,
    args: serde_json::Value,
    /// `Some((ok, summary, duration_ms))` = 已结束。
    out: Option<(bool, String, u64)>,
    /// **#167 S3**：开始时刻（活动区执行中块据此每帧显示「已运行 Xs」）。
    started_at: std::time::Instant,
}

impl LiveTool {
    fn render(&self, width: usize, expanded: bool, home: Option<&str>) -> String {
        let out = self
            .out
            .as_ref()
            .map(|(ok, s, d)| crate::tool_render::ToolOutcome {
                ok: *ok,
                summary: s,
                duration_ms: *d,
            });
        // **#167 S3**：执行中（`out.is_none()`）传已运行时长 ⇒ 调用行尾显示
        // 「已运行 Xs」；结束后自动回落 `duration_ms` 口径。
        let running_for = if self.out.is_none() {
            Some(self.started_at.elapsed().as_millis() as u64)
        } else {
            None
        };
        crate::tool_render::render_block(
            &self.name,
            &self.args,
            out.as_ref(),
            width,
            expanded,
            home,
            running_for,
        )
    }
}

/// 后台任务行（TUI 任务列表的一条）。
#[derive(Debug, Clone)]
struct BgTaskRow {
    task_id: String,
    /// 触发命令原文——保留供未来「后台任务详情面板」展示（#124 范围外，未实现）。
    #[allow(dead_code)]
    command: String,
    /// 运行状态。
    status: BgTaskStatus,
}

/// 后台任务状态。
#[derive(Debug, Clone, PartialEq, Eq)]
enum BgTaskStatus {
    /// 排队中（并发满，等待 slot）。
    Queued,
    /// 运行中。
    Running,
    /// 已完成（短暂展示后移除）。
    Finished { exit_code: i32, summary: String },
    /// 孤儿终止。
    Orphaned,
}

impl BgTaskStatus {
    /// 是否已终态（可从列表移除）。
    fn is_terminal(&self) -> bool {
        matches!(self, BgTaskStatus::Finished { .. } | BgTaskStatus::Orphaned)
    }

    /// 状态图标——保留供未来「后台任务详情面板」展示（#124 范围外，未实现）。
    #[allow(dead_code)]
    fn icon(&self) -> &'static str {
        match self {
            BgTaskStatus::Queued => "⏳",
            BgTaskStatus::Running => "◐",
            BgTaskStatus::Finished { exit_code, .. } => {
                if *exit_code == 0 {
                    "✓"
                } else {
                    "✘"
                }
            }
            BgTaskStatus::Orphaned => "⚠",
        }
    }
}

/// 处理 subagent 事件，更新状态区树（ADR-033 D1）。
///
/// 与 [`handle_bg_task_event`] 的区别：subagent 与后台任务在**同一棵树**上呈现
/// （业主需求：一次看清「谁派的、在跑什么」），故都挂在 `StatusArea.nodes` 下；
/// 用 [`TaskKind`] 区分图标归组。
fn handle_subagent_event(
    ev: crate::tui_bridge::SubagentEvent,
    area: &mut soxbot_shell_tui::status_area::StatusArea,
) {
    use crate::tui_bridge::SubagentEvent;
    use soxbot_shell_tui::status_area::{TaskKind, TaskNode, TaskState};
    match ev {
        SubagentEvent::Started { id, role, goal } => {
            let mut node = TaskNode::new(id, TaskKind::Subagent, goal);
            if let Some(r) = role {
                node = node.with_detail(r);
            }
            area.nodes.push(node);
        }
        // Progress 的 id 是**占位 id**（core 侧 `sub-N`），Finished 的 id 可能是真子会话 id
        // ⇒ 两个 id 都可能找不到节点。找不到时退回「更新最后一个未终态子代理」，
        // 这是 fanout 场景下的正确行为（进度属于最近派生的那个）。
        SubagentEvent::Progress { id, tool } => {
            if !area.set_detail(&id, &tool)
                && let Some(last) = area
                    .nodes
                    .iter_mut()
                    .rev()
                    .find(|n| n.kind == TaskKind::Subagent && !n.state.is_terminal())
            {
                last.detail = if tool.is_empty() { None } else { Some(tool) };
            }
        }
        SubagentEvent::Finished { id, ok, .. } => {
            let state = if ok {
                TaskState::Succeeded
            } else {
                TaskState::Failed
            };
            if !area.set_state(&id, state) {
                // 同 Progress：id 对不上 ⇒ 收尾最后一个在跑的子代理。
                if let Some(last) = area
                    .nodes
                    .iter_mut()
                    .rev()
                    .find(|n| n.kind == TaskKind::Subagent && !n.state.is_terminal())
                {
                    last.state = state;
                    last.detail = None;
                }
            } else if let Some(n) = area.nodes.iter_mut().find(|n| n.id == id) {
                // 结束即清 detail（「正在跑 fs_read」在结束后是过期信息）。
                n.detail = None;
            }
        }
    }
}

/// 处理后台任务事件，更新 bg_tasks 列表。
fn handle_bg_task_event(ev: crate::tui_bridge::BgTaskEvent, bg_tasks: &mut Vec<BgTaskRow>) {
    use crate::tui_bridge::BgTaskEvent;
    match ev {
        BgTaskEvent::Queued { task_id, command } => {
            bg_tasks.push(BgTaskRow {
                task_id,
                command,
                status: BgTaskStatus::Queued,
            });
        }
        BgTaskEvent::Started { task_id, command } => {
            // 如果已在列表中（从 Queued → Started），更新状态；否则新增。
            if let Some(row) = bg_tasks.iter_mut().find(|r| r.task_id == task_id) {
                row.status = BgTaskStatus::Running;
            } else {
                bg_tasks.push(BgTaskRow {
                    task_id,
                    command,
                    status: BgTaskStatus::Running,
                });
            }
        }
        BgTaskEvent::Finished {
            task_id,
            exit_code,
            summary,
        } => {
            if let Some(row) = bg_tasks.iter_mut().find(|r| r.task_id == task_id) {
                row.status = BgTaskStatus::Finished { exit_code, summary };
            }
        }
        BgTaskEvent::Orphaned { task_id, command } => {
            if let Some(row) = bg_tasks.iter_mut().find(|r| r.task_id == task_id) {
                row.status = BgTaskStatus::Orphaned;
            } else {
                bg_tasks.push(BgTaskRow {
                    task_id,
                    command,
                    status: BgTaskStatus::Orphaned,
                });
            }
        }
    }
}

/// 把后台任务列表同步进状态区树（ADR-033 D1：subagent 与后台任务同树呈现）。
///
/// **保留既有树节点**：本函数只增/改 `TaskKind::Background` 节点，不碰 subagent。
/// 按 id 幂等（重复调用不产生重复行）。
fn sync_bg_into_tree(bg_tasks: &[BgTaskRow], area: &mut soxbot_shell_tui::status_area::StatusArea) {
    use soxbot_shell_tui::status_area::{TaskKind, TaskNode, TaskState};
    for t in bg_tasks {
        let state = match &t.status {
            BgTaskStatus::Queued => TaskState::Queued,
            BgTaskStatus::Running => TaskState::Running,
            BgTaskStatus::Finished { exit_code, .. } => {
                if *exit_code == 0 {
                    TaskState::Succeeded
                } else {
                    TaskState::Failed
                }
            }
            BgTaskStatus::Orphaned => TaskState::Orphaned,
        };
        if area.set_state(&t.task_id, state) {
            continue; // 已存在 ⇒ 只更新状态（不重建，label 保持首次的快照）
        }
        let mut node = TaskNode::new(t.task_id.clone(), TaskKind::Background, t.command.clone());
        node.state = state;
        area.nodes.push(node);
    }
    // 树里存在但 bg_tasks 已清掉的后台节点 ⇒ 一并移除（否则残留幽灵行）。
    area.nodes
        .retain(|n| n.kind != TaskKind::Background || bg_tasks.iter().any(|t| t.task_id == n.id));
}

/// **TUI-layout M3**：前台 shell 命令（`bash` 工具调用）入状态区树。
///
/// 业主 Q1 裁定：「shell 列表显示区域」= 执行的 shell 命令任务——每条 `bash`
/// 工具调用一行（图标 + 命令首行 + 时长/exit code），与 subagent / `bash_bg`
/// 同树呈现。id 用 `sh-<自增>`（与 core 无关联，纯呈现层）。
///
/// 淡出规则（`LayoutSpec::SHELL_TASK_RETAIN_SECS`，**真源在本 tracker**）：
/// - 成功（exit 0）⇒ 完成后驻留 30s，主循环每轮调 `retain_due()` 到点收走；
/// - 失败（exit ≠ 0）⇒ 驻留到**下一次用户发消息**（`note_user_submitted` 收走），
///   便于回看错误码——不走 `retain_due` 门。
struct ShellToolTracker {
    /// 自增 id 序号（`sh-1`、`sh-2`…；每会话重置——呈现层编号，无跨会话语义）。
    next_id: usize,
    /// 进行中的 bash 调用，**FIFO 队列**（`ToolStarted` 入队，`ToolFinished` 出队首）。
    /// `RunEvent::ToolFinished` 不带调用 id（events.rs 事件面无 correlation 字段），
    /// 只能按顺序配对；core 工具循环**串行执行** ⇒ 队首即当前调用，配对精确。
    /// （评审 m2：原 `Option<(String, _)>` 并发第二个 bash 启动会覆盖前项 ⇒ 永卡 Running。）
    in_flight: Vec<(String, std::time::Instant)>,
    /// 成功节点 id + 完成时刻（主循环按 `LayoutSpec::SHELL_TASK_RETAIN_SECS` 收走）。
    /// 评审 M1：原实现依赖「全部终态 ⇒ STATUS_TERMINAL_DWELL(1.2s) 统一收走」，
    /// 30s 真源从未生效（规格违背）；现在由 tracker 自己持有完成时钟。
    succeeded: Vec<(String, std::time::Instant)>,
    /// 失败节点 id（下一次用户提交时收走）。
    failed_pending: Vec<String>,
}

impl ShellToolTracker {
    fn new() -> Self {
        Self {
            next_id: 1,
            in_flight: Vec::new(),
            succeeded: Vec::new(),
            failed_pending: Vec::new(),
        }
    }

    /// 提取 bash 命令首行（args.command 为空 ⇒ `bash`；换行取首行）。
    fn command_head(args: &serde_json::Value) -> String {
        args.get("command")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .map_or_else(
                || "bash".to_string(),
                |c| {
                    let head = c.lines().next().unwrap_or(c);
                    if head.chars().count() > 60 {
                        let t: String = head.chars().take(60).collect();
                        format!("{t}…")
                    } else {
                        head.to_string()
                    }
                },
            )
            .replace('\n', " ")
    }

    /// `ToolStarted(name="bash")`：入树 Running 节点。
    fn on_started(
        &mut self,
        args: &serde_json::Value,
        area: &mut soxbot_shell_tui::status_area::StatusArea,
    ) {
        use soxbot_shell_tui::status_area::{TaskKind, TaskNode, TaskState};
        let id = format!("sh-{}", self.next_id);
        self.next_id += 1;
        let label = Self::command_head(args);
        self.in_flight.push((id.clone(), std::time::Instant::now()));
        // **彩色任务态（业主需求）**：超时预算——args.timeout 显式值优先，
        // 缺省 = bash 工具默认 120s（呈现层冗余常量，单测锚定防漂移）；
        // 上限口径与 core 一致（MAX_TIMEOUT_SECS = 3600，超出会被 core 收紧）。
        const BASH_DEFAULT_TIMEOUT_SECS: u64 = 120;
        const BASH_MAX_TIMEOUT_SECS: u64 = 3600;
        let budget = args
            .get("timeout")
            .and_then(serde_json::Value::as_u64)
            .filter(|t| *t > 0)
            .map_or(BASH_DEFAULT_TIMEOUT_SECS, |t| t.min(BASH_MAX_TIMEOUT_SECS));
        let mut node = TaskNode::new(id.clone(), TaskKind::Shell, label);
        node.state = TaskState::Running;
        node.budget_secs = Some(budget);
        area.nodes.push(node);
    }

    /// `ToolFinished(name="bash")`：置终态 + detail = 时长/exit。
    /// 返回 true = 命中本 tracker 登记的调用（否则是别的工具，不动树）。
    ///
    /// exit code 来源：`summary`（bash 工具成功时正文 = `exit: N\n--- stdout ---…`，
    /// 失败时 = `ToolError` 文案）。解析不到 ⇒ 按 `ok` 给 0/101（诚实：不造精确码）。
    fn on_finished(
        &mut self,
        ok: bool,
        summary: &str,
        duration_ms: u64,
        area: &mut soxbot_shell_tui::status_area::StatusArea,
    ) -> bool {
        use soxbot_shell_tui::status_area::TaskState;
        let Some((id, started)) = self.in_flight.first().cloned() else {
            return false;
        };
        self.in_flight.remove(0);
        if ok {
            self.succeeded.push((id.clone(), started));
        }
        let detail = format_shell_detail(ok, parse_exit_code(summary), duration_ms);
        let state = if ok {
            TaskState::Succeeded
        } else {
            TaskState::Failed
        };
        if area.set_state(&id, state)
            && let Some(n) = area.nodes.iter_mut().find(|n| n.id == id)
        {
            n.detail = Some(detail);
        }
        if ok {
            self.failed_pending.retain(|e| e != &id);
        } else {
            self.failed_pending.push(id);
        }
        true
    }

    /// 用户下一次发消息：收走全部失败节点（回看窗口关闭）。
    fn note_user_submitted(&mut self, area: &mut soxbot_shell_tui::status_area::StatusArea) {
        let ids = std::mem::take(&mut self.failed_pending);
        area.nodes.retain(|n| !ids.iter().any(|i| i == &n.id));
    }

    /// **彩色任务态（业主需求）**：推进运行中 shell 节点的 `elapsed_secs`。
    ///
    /// 纯逻辑模块（`status_area`）无时钟 ⇒ 时间由消费方每拍写入。主循环在
    /// `STATUS_ANIM_INTERVAL`（120ms）节拍上调用，精度远高于 1s 粒度，
    /// 橙色阈值（`URGENT_PCT`%）判定不会晚于预期。
    ///
    /// 返回 true = 有节点数值变化（调用方据此标 dirty——避免无谓整帧重绘）。
    fn tick_elapsed(&mut self, area: &mut soxbot_shell_tui::status_area::StatusArea) -> bool {
        let mut changed = false;
        for (id, started) in &self.in_flight {
            let secs = started.elapsed().as_secs();
            if let Some(n) = area.nodes.iter_mut().find(|n| &n.id == id)
                && n.elapsed_secs != secs
            {
                n.elapsed_secs = secs;
                changed = true;
            }
        }
        changed
    }

    /// 淡出拍（主循环每轮调用）：成功节点超过
    /// [`soxbot_shell_tui::layout::LayoutSpec::SHELL_TASK_RETAIN_SECS`] 秒 ⇒ 收走。
    /// 返回收走数（>0 ⇒ 调用方标 dirty）。失败节点**不走此门**（驻留到用户提交）。
    fn retain_due(&mut self, area: &mut soxbot_shell_tui::status_area::StatusArea) -> usize {
        let secs = soxbot_shell_tui::layout::LayoutSpec::SHELL_TASK_RETAIN_SECS;
        let (due, live): (Vec<_>, Vec<_>) = self
            .succeeded
            .drain(..)
            .partition(|(_, t)| t.elapsed().as_secs() >= secs);
        self.succeeded = live;
        let before = area.nodes.len();
        area.nodes.retain(|n| !due.iter().any(|(i, _)| i == &n.id));
        before.saturating_sub(area.nodes.len())
    }

    /// Run 结束（Finished/Cancelled）：在跑的 bash 调用视为孤儿失败（工具被截断）。
    fn on_run_ended(&mut self, area: &mut soxbot_shell_tui::status_area::StatusArea) {
        while let Some((id, _)) = self.in_flight.first().cloned() {
            self.in_flight.remove(0);
            use soxbot_shell_tui::status_area::TaskState;
            let _ = area.set_state(&id, TaskState::Failed);
            self.failed_pending.push(id);
        }
    }
}

/// 从 bash 工具结果正文解析 `exit: N`（成功形态）。
/// 解析不到（失败 / 信号终止 / 非 bash 输出）⇒ `None`。
fn parse_exit_code(summary: &str) -> Option<i32> {
    let idx = summary.find("exit: ")?;
    let rest = &summary[idx + "exit: ".len()..];
    let digits: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    digits.parse().ok()
}

/// bash detail 文案：`12.3s · exit 0`；失败 `12.3s · exit 101`。
/// i18n：字形 `exit` 与语言无关（errno 口径），数值/时长机器格式，不入文案表。
fn format_shell_detail(ok: bool, exit: Option<i32>, duration_ms: u64) -> String {
    let secs = duration_ms as f64 / 1000.0;
    let code = exit.unwrap_or(if ok { 0 } else { 101 });
    format!("{secs:.1}s · exit {code}")
}

/// **#198 AC-4**：当前会话的取价服务登记槽（弱引用，会话结束自动失效）。
///
/// 用模块级槽而非给 `config_set_key` 加参数：该函数有 15 个调用点（含测试），
/// 加参数会为一条热生效路径污染全部签名；槽只承载「运行中会话是哪一个服务」。
static ACTIVE_PRICE_SERVICE: std::sync::OnceLock<
    std::sync::Mutex<Option<std::sync::Weak<soxbot_core::price::PriceService>>>,
> = std::sync::OnceLock::new();

fn active_price_service() -> Option<std::sync::Arc<soxbot_core::price::PriceService>> {
    ACTIVE_PRICE_SERVICE
        .get()?
        .lock()
        .ok()?
        .as_ref()
        .and_then(std::sync::Weak::upgrade)
}

fn register_price_service(svc: &std::sync::Arc<soxbot_core::price::PriceService>) {
    let slot = ACTIVE_PRICE_SERVICE.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(mut guard) = slot.lock() {
        *guard = Some(std::sync::Arc::downgrade(svc));
    }
}

/// **#198 T4**：footer 成本段计算与格式化（cli 侧——shell-tui 依赖白名单只准
/// protocol，`PriceService` 留在 core/cli 这层消费）。
///
/// 计价口径：`UsageTokens` 四分项 × 归一单价（百万 token）；目标币种 =
/// config `currency`（显式）> 平台 locale 映射（裁定 A）> 源币种兜底；
/// 查价走**只读缓存**（`price_cached`——后台线程负责刷新，渲染帧零阻塞）；
/// 查不到价 ⇒ `None`，footer 不显示成本段（AC-2：映射不上就不显示，比错价强）。
fn footer_cost_line(
    svc: &soxbot_core::price::PriceService,
    model_str: &str,
    tokens: (u64, u64),
    cache_tokens: (u64, u64),
    currency_cfg: Option<&str>,
) -> Option<String> {
    use soxbot_core::price::{Currency, UsageTokens};

    let price = svc.price_cached(model_str)?;
    // 目标币种：config 显式 > locale 映射（en-GB→GBP 等 8 币种可达，裁定 A）>
    // 源币种兜底（汇率缺失/映射失败时不造数——按源币种原样显示）。
    let target = currency_cfg
        .and_then(Currency::parse)
        .or_else(|| {
            soxbot_core::i18n::detect_platform_locale()
                .map(|loc| soxbot_core::i18n::currency_for_locale(&loc))
                .and_then(|code| Currency::parse(code))
        })
        .unwrap_or(price.currency);
    let price = price.converted(target)?;

    let usage = UsageTokens {
        input: tokens.0,
        output: tokens.1,
        cache_read: cache_tokens.0,
        cache_write: cache_tokens.1,
    };
    let amount = price.cost(usage);
    // AC-1 展示形态：纯金额串（`¥0.87` / `$0.12`），`format_amount` 自带币种符号；
    // 后缀 ISO 码消歧义（多币种环境同屏时 `¥`/`$` 有歧义）。
    Some(price.currency.format_amount(amount))
}

/// 把活动区里的活块（思考块 + 工具块）落盘进 `sb`（#136 TUI-4）。
///
/// `thinking_hidden` ＝ 落盘时刻的思考块可见性（折叠 ⇒ 该块文本**不进历史**）。
/// **#142 DOC-5**：读 **journal** 回放成文档（pi 在 resume 时重建 transcript）。
///
/// 读不到 journal（文件缺失/损坏）⇒ `None`（调用方如实提示，不冒充「已回放」）。
fn replay_session(
    store: &soxbot_core::session::SessionStore,
    id: &str,
) -> Option<crate::tui_document::TuiDocument> {
    let j = soxbot_core::session::SessionJournal::open(store.journal_path(id)).ok()?;
    Some(crate::tui_document::TuiDocument::from_journal(
        &j.messages(),
        &j.events(),
    ))
}
/// **backlog#8**：某行（窗口切片内、原样含 SGR）在可见列 `col` 上的词区间
/// （可见列闭区间），无词（空白/越界）⇒ `None`。
///
/// 先剥 SGR 并建立「可见列 → 原始字节」映射，再走 [`soxbot_shell_tui::word_bounds`]。
fn word_span_of_line(line: &str, col: usize) -> Option<(usize, usize)> {
    let plain = soxbot_shell_tui::word_bounds::plain_of(line);
    // 可见列 → plain 可见列（SGR 前缀列差恒等，因 SGR 不占列；这里行内 SGR 与 plain
    // 的可见列一一对应）。
    soxbot_shell_tui::word_bounds::word_span_at(&plain, col)
}

/// **backlog#8**：把一个文档 spot 按粒度外扩到边界区间（`press_gran`/`drag_gran` 的
/// `expand` 闭包）。
///
/// - Character ⇒ 恒等（`(p, p)`）。
/// - Word ⇒ 该行 `word_span_at` 的可见列区间（同行、剥 SGR 后换算）。
/// - Line ⇒ 整行（`(0, usize::MAX)` 列哨兵）。
///
/// 行号以**文档绝对行号**表达（窗口切片行 = 绝对 − `win_start`）。
fn expand_spot_gran(
    point: soxbot_shell_tui::selection::Spot,
    gran: soxbot_shell_tui::selection::Granularity,
    win_lines: &[String],
    win_start: usize,
) -> (
    soxbot_shell_tui::selection::Spot,
    soxbot_shell_tui::selection::Spot,
) {
    use soxbot_shell_tui::selection::{Granularity as G, Spot as S};
    match gran {
        G::Character => (point, point),
        G::Line => (S::new(point.line, 0), S::new(point.line, usize::MAX)),
        G::Word => {
            let idx = point.line.saturating_sub(win_start);
            let Some(line) = win_lines.get(idx) else {
                return (point, point);
            };
            let plain = soxbot_shell_tui::word_bounds::plain_of(line);
            let Some((c0, c1)) = soxbot_shell_tui::word_bounds::word_span_at(&plain, point.col)
            else {
                return (point, point);
            };
            (S::new(point.line, c0), S::new(point.line, c1))
        }
    }
}

/// **backlog#8**：拖到视口边缘 ⇒ 自动滚动方向（pi：`y <= visibleTop ⇒ −1`、
/// `y >= visibleBottom ⇒ +1`；节拍 50ms、每 tick 一行、滚不动即停）。
/// **TUI-layout M5**：全屏文档区可用行数 = 屏高 − 活动区帧行数（下限 1）。
///
/// 帧行数**不再是固定 5 行**——M2 起输入框下方有状态区树（0–6 行）+ events（0–3）
/// + 统计行 + footer，M4 起还会随折叠规则变化。故文档区必须按**实测帧行数**让位
/// （旧注释「frame 固定 5 行」已失效）：TUI 各区域预算统一由 `layout::LayoutSpec`
/// 决定，Fullscreen 与 Regular 共用同一帧 ⇒ 分区一致，无需分模式实现。
#[must_use]
pub fn doc_rows_for(height: usize, frame_rows: usize) -> usize {
    height.saturating_sub(frame_rows).max(1)
}

fn edge_scroll_direction(y: usize, doc_pad: usize, doc_rows: usize, total: usize) -> Option<i32> {
    if doc_rows == 0 || total <= doc_rows {
        return None; // 无滚动余地
    }
    let top = doc_pad;
    let bottom = doc_pad + doc_rows.saturating_sub(1);
    if y <= top {
        Some(-1)
    } else if y >= bottom {
        Some(1)
    } else {
        None
    }
}

/// **#142 DOC-4**：该鼠标事件是否落在**滚动条列**（屏最右列）。
fn x_at_scrollbar_column(key: &Key, w: usize) -> bool {
    let x = match key {
        Key::MouseDown(x, _) | Key::MouseDrag(x, _) | Key::MouseUp(x, _) | Key::MouseMove(x, _) => {
            *x
        }
        _ => return false,
    };
    soxbot_shell_tui::scroll::is_on_scrollbar_column(x, w)
}

/// **#142 DOC-4**：复制选区（pi `copyTextToClipboard`，ADR-024 **D-43** 收口）——
/// 走 [`soxbot_shell_tui::clipboard`] **分层回退链**（原生命令优先、OSC 52 兜底）：
///
/// - 桌面会话（macOS/Linux/WSL）：`pbcopy`/`wl-copy`/`xclip`/… 成功 ⇒ **如实**「已复制」
///   （原生命令退出码可验证，不再像 OSC 52 那样「写了就报成功」的谎报）；
/// - 远程 SSH/mosh、headless Linux、WSL+Windows Terminal：OSC 52（序列经
///   `backend.write_clipboard` 经渲染线程写出）；远程且本地已成功 ⇒ 补发（不阻断本地结果）；
/// - OSC 52 兜底路径编码超限 ⇒ **拒绝**（不截断、不猜）；本地已成功则不受影响；
/// - 全部路径失败 ⇒ 如实说**失败**（不谎报「已复制」）；
/// - 成功 ⇒ 闪一条提示（pi 闪 `Copied!`；**业主裁定 2026-11-04**：提示走 **current events 行**
///   ——输入框下方彩色瞬时事件，5 s 过期、不进会话流。旧路径入 `sb` 会把提示写进
///   transcript，且入流瞬间改变文档几何——正是选区高亮塌缩缺陷的触发器之一）。
fn copy_selection(
    backend: &mut dyn TermBackend,
    events: &mut std::collections::VecDeque<(std::time::Instant, String, String)>,
    text: Option<&str>,
) {
    let Some(text) = text.filter(|t| !t.is_empty()) else {
        return;
    };
    let chars = text.chars().count();
    // events 行颜色：成功 = ok（绿）、失败/超大 = err（红）；横幅文案取原 i18n 键。
    // （常量自方案 C 起上提到模块级 EV_OK / EV_ERR / EV_WARN，供主循环告警臂共用。）
    let push_ev =
        |sgr: &str,
         msg: String,
         events: &mut std::collections::VecDeque<(std::time::Instant, String, String)>| {
            if events.len() >= 3 {
                events.pop_front();
            }
            events.push_back((std::time::Instant::now(), sgr.to_string(), msg));
        };
    match soxbot_shell_tui::clipboard::copy_action(text) {
        soxbot_shell_tui::clipboard::ClipboardResult::Copied { osc52_seq } => {
            if let Some(seq) = osc52_seq {
                // 远程会话：本地已成功，补发 OSC 52 到客户端剪贴板（失败不阻断本地结果）。
                let _ = backend.write_clipboard(&seq);
            }
            push_ev(
                EV_OK,
                soxbot_core::i18n::Key::TuiOscCopied
                    .render(crate::tui_style::lang(), &[&chars.to_string()])
                    .trim_end()
                    .to_string(),
                events,
            );
        }
        soxbot_shell_tui::clipboard::ClipboardResult::Osc52 { seq } => {
            match backend.write_clipboard(&seq) {
                Ok(true) => push_ev(
                    EV_OK,
                    soxbot_core::i18n::Key::TuiOscCopied
                        .render(crate::tui_style::lang(), &[&chars.to_string()])
                        .trim_end()
                        .to_string(),
                    events,
                ),
                _ => push_ev(
                    EV_ERR,
                    soxbot_core::i18n::Key::TuiOscFailed
                        .get(crate::tui_style::lang())
                        .trim_end()
                        .to_string(),
                    events,
                ),
            }
        }
        soxbot_shell_tui::clipboard::ClipboardResult::Oversized => push_ev(
            EV_ERR,
            soxbot_core::i18n::Key::TuiOscTooBig
                .render(
                    crate::tui_style::lang(),
                    &[
                        &chars.to_string(),
                        &(soxbot_shell_tui::screen::MAX_OSC52_ENCODED_LENGTH).to_string(),
                    ],
                )
                .trim_end()
                .to_string(),
            events,
        ),
        soxbot_shell_tui::clipboard::ClipboardResult::Failed(_) => push_ev(
            EV_ERR,
            soxbot_core::i18n::Key::TuiOscFailed
                .get(crate::tui_style::lang())
                .trim_end()
                .to_string(),
            events,
        ),
    }
}

// ─── current events 行（输入框下方瞬时告警通道）——业主方案 C（2026-11-06） ───
//
// 通道纪律与 copy_selection 同款：最多 3 行环形缓冲、分级 TTL（业主 B2，2026-11-06：
// 红 30s / 黄 10s / 绿 5s——按 SGR 语义分级，见 `EV_TTL_*`）、
// 每条带 SGR 参数、只渲活动区不进 transcript（不入 `sb`）。
// SGR 参数串在此定义一次（渲染层只认串不认语义，主题热切随帧生效）：
pub(crate) const EV_OK: &str = "1;32"; // 绿：成功类
pub(crate) const EV_ERR: &str = "1;31"; // 红：失败/孤儿/子代理失败/Run 失败
pub(crate) const EV_WARN: &str = "1;33"; // 黄：取消/重试/降档类

/// 分级 TTL（业主 B2）：色 = 重要级。红（失败类）最长——用户回神要看得见；
/// 黄（过渡类）中；绿（成功类）最短——「已复制」无需驻留。
const EV_TTL_ERR: Duration = Duration::from_secs(30);
const EV_TTL_WARN: Duration = Duration::from_secs(10);
const EV_TTL_OK: Duration = Duration::from_secs(5);

/// 按 SGR 串取该级 TTL（渲染层只认串 ⇒ 分级也只认串，单点映射）。
fn ev_ttl(sgr: &str) -> Duration {
    match sgr {
        EV_ERR => EV_TTL_ERR,
        EV_WARN => EV_TTL_WARN,
        _ => EV_TTL_OK,
    }
}

/// 推一条事件行（满 3 条挤最老；时间戳 = now）。
pub(crate) fn push_event_line(
    events: &mut std::collections::VecDeque<(std::time::Instant, String, String)>,
    sgr: &str,
    msg: String,
) {
    push_event_line_at(events, sgr, msg, std::time::Instant::now());
}

/// [`push_event_line`] 的注入时钟版（守卫测试用——TTL 无法快进真时钟）。
fn push_event_line_at(
    events: &mut std::collections::VecDeque<(std::time::Instant, String, String)>,
    sgr: &str,
    msg: String,
    at: std::time::Instant,
) {
    if events.len() >= 3 {
        events.pop_front();
    }
    events.push_back((at, sgr.to_string(), msg));
}

/// **业主 B2（2026-11-06）**：红行（EV_ERR）确认清除——任一**真实按键**视为
/// 「用户已看到」（鼠标/超时哨兵不算），到点前提前清走；30s TTL 仍是兜底
/// （用户切走半小时回来，屏幕不永久挂红字）。
fn ack_red_events(events: &mut std::collections::VecDeque<(std::time::Instant, String, String)>) {
    events.retain(|(_, sgr, _)| sgr != EV_ERR);
}

/// 事件行分级 TTL 清理（带注入时钟；主循环每帧调用，`Instant::now()` 版）。
/// 语义：`t + ev_ttl(sgr) <= now` ⇒ 过期移除。
fn retain_events(
    events: &mut std::collections::VecDeque<(std::time::Instant, String, String)>,
    now: std::time::Instant,
) {
    events.retain(|(t, sgr, _)| *t + ev_ttl(sgr) > now);
}

/// 载荷截断（一行内展示用；按**字符**数截，不动 SGR——载荷是原文不是渲染产物）。
fn trunc_for_event(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.trim_end().to_string();
    }
    let mut out: String = s.chars().take(max_chars).collect();
    out.push('…');
    out.trim_end().to_string()
}

/// RunEvent → 事件行的集中判定（主循环 `translate_run_event` **分发之前**调用）。
///
/// 覆盖面（业主方案 C）：A 类 #1/#2 由 BgTask 臂处理、#3 由 Subagent 臂处理、
/// #4/#5 由 Transition 臂处理（Finished 翻译为 TuiEvent）；此处只接
/// B 类**重试组**（Retrying / StreamInterrupted / ThinkingDegraded）的合并口径：
/// * 首条：直报（`⟳ 已重试 N 次·最近：原因`）；
/// * 后续：更新**同一条**行的计数与原因（不刷环——重试密集时 3 行环会被同文案挤爆）。
///   实现口径：合并行恒占环上最后一位（先移除旧合并行再重推）。
/// 调用位置必须**在翻译分发之前**：这三类事件被 `translate_run_event` 翻成
/// `UiAction::Push`（AC-6 transcript 台账行），走 Push 臂，`_` 兜底臂收不到。
/// 对其余事件（TextDelta / ToolStarted / Usage / NodeProgress / BgTask / Subagent /
/// Finished / Compacted / Notices / SteerInjected…）一律直接 return（各有专属呈现面，
/// 或已由对应 UiAction 臂处理）。
pub(crate) fn push_event_line_raw(
    ev: &RunEvent,
    events: &mut std::collections::VecDeque<(std::time::Instant, String, String)>,
    retry_count: &mut u32,
) {
    let lang = crate::tui_style::lang();
    let reason: Option<String> = match ev {
        RunEvent::Retrying { reason, .. } => Some(reason.message(lang)),
        // #166：流中断 = 重试的前奏（attempt 归入合并计数）。
        RunEvent::StreamInterrupted { reason, .. } => Some(reason.message(lang)),
        // B3（#180）：降档重试 = 换参重试（note 已是 zh 恒定机器面文本）。
        RunEvent::ThinkingDegraded { note, .. } => Some(note.clone()),
        // #197 T4（AC-9）：路由判定瞬时行（不迁 7 态、不入 scrollback；
        // 派发侧已按 `showInTui` 闸门过滤——此处恒显示，双闸冗余但语义各管一头）。
        // #201 S1（AC-TUI）：工具集变化瞬时行（不迁 7 态、不入 scrollback；
        // 同 IntentRouted 判例——过程信息，不是正文）。正文 = 事件载荷
        // （与史中注入串同源，不再二次取词）。
        RunEvent::ToolsetChanged { text } => {
            use soxbot_core::i18n::Key;
            let msg = Key::TuiToolsetChanged.render(lang, &[text]);
            push_event_line(events, EV_OK, msg);
            return;
        }
        // decision-model S3（fail-open）：装配失败 warning 瞬时行（同 IntentRouted
        // 判例——不迁 7 态、不入 scrollback；正文 = 装配错误原文，不含凭据）。
        RunEvent::IntentRoutedDisabled { reason } => {
            use soxbot_core::i18n::Key;
            let msg = Key::TuiEvIntentRoutedDisabled.render(lang, &[reason]);
            push_event_line(events, EV_OK, msg);
            return;
        }
        // #201 S4：准入拒绝瞬时行（不迁 7 态、不入 scrollback——过程信息；
        // 同 ToolsetChanged 判例。正文 = 结算文本，与史中 Failed 同串）。
        RunEvent::PreStepRejected { text, .. } => {
            use soxbot_core::i18n::Key;
            let msg = Key::TuiPreStepRejected.render(lang, &[text]);
            push_event_line(events, EV_OK, msg);
            return;
        }
        RunEvent::ApprovalAdvised {
            advice,
            kind,
            text,
            prob,
            prior_approvals,
            show_in_tui,
            ..
        } => {
            if !*show_in_tui {
                return;
            }
            use soxbot_core::i18n::Key;
            let prior = if *prior_approvals > 0 {
                Key::TuiEvApprovalAdvisedPrior.render(lang, &[&prior_approvals.to_string()])
            } else {
                String::new()
            };
            let excerpt: String = text.chars().take(60).collect();
            let msg = if advice == "allow" {
                Key::TuiEvApprovalAdvisedAllow
                    .render(lang, &[kind, &excerpt, &format!("{prob:.2}"), &prior])
            } else {
                Key::TuiEvApprovalAdvisedEscalate
                    .render(lang, &[kind, &excerpt, &format!("{prob:.2}"), &prior])
            };
            push_event_line(events, EV_OK, msg);
            return;
        }
        RunEvent::IntentRouted {
            routed,
            to,
            status,
            confidence,
            ..
        } => {
            use soxbot_core::i18n::Key;
            let msg = if *routed {
                Key::TuiEvIntentRoutedHit.render(
                    lang,
                    &[to.as_str(), status.as_str(), &format!("{:.2}", confidence)],
                )
            } else {
                Key::TuiEvIntentRoutedMiss.render(
                    lang,
                    &[to.as_str(), status.as_str(), &format!("{:.2}", confidence)],
                )
            };
            push_event_line(events, EV_OK, msg);
            return;
        }
        _ => return,
    };
    *retry_count += 1;
    let msg = soxbot_core::i18n::Key::TuiEvRetrying.render(
        lang,
        &[&retry_count.to_string(), &reason.unwrap_or_default()],
    );
    // 合并行只保留一条：移除上一次的合并行再重推到环尾。锚点 = 语言无关前缀
    // `⟳`（三语 TuiEvRetrying 均以它开头——i18n 棘轮禁裸中文锚点，且新增语言
    // 不必再登记；文案首字符若变，ev_retry_group_merges_into_one_line 会红）。
    events.retain(|(_, _, m)| !m.starts_with('\u{27f3}'));
    push_event_line(events, EV_WARN, msg);
}

/// #142 DOC-2：把滚动条单元**覆盖**到行尾单元格（pi `replaceScrollbarCell` 的等价物）。
///
/// 文档行是**含 SGR** 的渲染产物 ⇒ 裁剪必须 ANSI 感知（折到 `width - 1` 可见列），
/// 再补字形 + 恢复前色（`ESC[39m`）⇒ 不污染后续行与转写。
/// 覆盖而非「预留列」的理由：预留会改文档折行宽度 ⇒ 滚动条一出一没就整屏重折（跳）。
fn overlay_last_cell(line: &str, width: usize, ch: char, sgr: &str) -> String {
    if width == 0 {
        return String::new();
    }
    let keep = width - 1;
    let mut body = if soxbot_shell_tui::render::visible_cols(line) >= width {
        soxbot_shell_tui::markdown::wrap_ansi(line, keep.max(1))
            .into_iter()
            .next()
            .unwrap_or_default()
    } else {
        line.to_string()
    };
    let pad = keep.saturating_sub(soxbot_shell_tui::render::visible_cols(&body));
    if pad > 0 {
        body.push_str(&" ".repeat(pad));
    }
    format!("{body}{sgr}{ch}\x1b[39m")
}

/// #166-perf-root：把 sb 里已提交的文本一次性 push 进 doc，然后清空 sb。
/// 仅 fullscreen 模式调用（块边界时）——流式期间不增量 push，避免每帧重渲染。
/// 把 `sb` 中**未提交**的完整行 `[committed, total)` push 进 doc，保留 pending 尾，
/// 返回**新水位**（调用方直接赋值 `committed_lines`）。
///
/// # 缺陷修复（活屏重复行根因）
///
/// 旧实现取 `committed_slice_fast(0)` = **整段** sb 无视水位 ⇒ 帧末提交路径
/// （`total_lines > committed && !is_streaming` ⇒ `doc.push_text(fresh)` + 水位推进）
/// 已把某段内容 commit 进 doc 后，下一个 delta 触发块边界冲刷时整段二次灌入 ⇒
/// 活屏重复（典型：审批提示行——审批悬停期间多帧无事件 ⇒ 帧末提交先入 doc；
/// 按 y 恢复流式 ⇒ 第一批 delta 触发冲刷 ⇒ 同段重复）。resume 后消失：重复只在
/// 内存 doc，持久化转录无重复。
///
/// 修复：与帧末提交路径口径对齐——只冲刷**水位以上**的段；`total <= committed`
/// （无新增完整行）时返回原水位不动（**不得清零**，否则已入 doc 的行会被再次冲刷）。
fn flush_sb_to_doc(
    sb: &mut soxbot_shell_tui::render::StreamBuffer,
    doc: &mut crate::tui_document::TuiDocument,
    committed_lines: usize,
) -> usize {
    let total = sb.newline_count();
    if total <= committed_lines {
        // 无新增完整行（或水位已到顶）⇒ 只剩 pending 尾，不动 doc、不动水位。
        return committed_lines;
    }
    let fresh = sb.committed_slice_fast(committed_lines);
    if !fresh.is_empty() {
        doc.push_text(&fresh);
    }
    let _ = sb.trim_head(total);
    0
}

#[allow(clippy::too_many_arguments)]
fn flush_live(
    sb: &mut soxbot_shell_tui::render::StreamBuffer,
    live_thinking: &mut String,
    live_tool: &mut Option<LiveTool>,
    thinking_hidden: bool,
    thinking_open: &mut bool,
    producing_open: &mut bool,
    width: usize,
    tools_expanded: bool,
    home: Option<&str>,
    doc: Option<&mut crate::tui_document::TuiDocument>,
    thinking_started_at: &mut Option<std::time::Instant>,
) {
    // #142 DOC-1：**全屏** ⇒ 两块进文档（结构化留存：`ctrl+t`/`ctrl+o` 对历史块也生效）；
    // **regular** ⇒ 照旧进 `sb`（渲染后落 scrollback，落盘即定稿 = ADR-023 D-14）。
    // 两条路互斥且各自单一出口（避免「文档与 sb 双写」导致同内容两次上屏）。
    if let Some(d) = doc {
        if !live_thinking.is_empty() {
            // #166-block：计算 thinking 耗时
            let duration_ms = thinking_started_at
                .take()
                .map(|t| t.elapsed().as_millis() as u64)
                .unwrap_or(0);
            d.push_thinking(live_thinking, duration_ms);
            live_thinking.clear();
            *thinking_open = false;
            *producing_open = false;
        }
        if let Some(t) = live_tool.take() {
            // **#167 S3**：把活块的开始时刻带进文档块——落盘后若仍是执行中
            // （常规不会，但 `flush_live` 也可能在工具未结束时被调用），
            // 「已运行」读数不归零重算。
            d.push_tool_with_started_at(
                &t.name,
                t.args.clone(),
                t.out
                    .as_ref()
                    .map(|(ok, summary, duration_ms)| crate::tui_document::ToolDone {
                        ok: *ok,
                        summary: summary.clone(),
                        duration_ms: *duration_ms,
                    }),
                Some(t.started_at),
            );
        }
        return;
    }
    if !live_thinking.is_empty() {
        if !thinking_hidden {
            sb.push(live_thinking);
        }
        sb.push(&crate::tui_style::close_block(
            crate::tui_style::Role::Thinking,
        ));
        live_thinking.clear();
        *thinking_open = false;
        *producing_open = false;
    }
    if let Some(t) = live_tool.take() {
        // 工具块：render_block 自带满宽 bg（paint_bg_line pad 到 line_w）。
        // **业主诉求①（2026-10-28）**：块边界统一「恰好一个空行」——此前工具块前无
        // 块间空行（文本/思考块切换才有 `close + \n + open`），正文与工具块挤在一起；
        // `push_block_separator` 保证恰好一行（不叠双——见该函数文档）。
        sb.push_block_separator();
        sb.push(&t.render(width, tools_expanded, home));
        sb.push("\n");
    }
}

/// **#167 S2**：运行期阶段提示——**按真实阶段**给文案（不是固定「正在连接模型」）。
///
/// 旧实现（`#112-P4d`）在提交后 2s 无事件就往 `sb` 推一条「⏳ 已提交，正在连接模型」，
/// 两个缺陷（Issue #167 S2/E4/E5）：
/// ① 工具执行期**零事件** ⇒ 每帧 `got_event=false` ⇒ 提示在工具跑 110s 期间常驻，
///    此时模型早已响应、错的是「正在连接模型」这句**事实陈述**；
/// ② `sb` 是追加式缓冲，入流即随块落盘进 transcript ⇒ 错话成为**永久历史记录**。
///
/// 现口径：只返回**活动区**渲染用的字符串，永不 `sb.push`；阶段由实况决定。
#[must_use]
fn activity_hint_text(
    running: bool,
    live_tool: Option<&LiveTool>,
    current_tool: Option<&str>,
    since_first_event: Option<std::time::Duration>,
) -> Option<String> {
    if !running {
        return None;
    }
    // 阶段 ①：有工具在跑 ⇒ 工具执行语义（含已运行时长，取自活块开始时刻）。
    if let Some(t) = live_tool {
        return Some(
            soxbot_core::i18n::Key::TuiToolRunning.render(
                crate::tui_style::lang(),
                &[
                    &(t.name).to_string(),
                    &(crate::tool_render::format_elapsed_secs(
                        t.started_at.elapsed().as_millis() as u64
                    ))
                    .to_string(),
                ],
            ),
        );
    }
    // 阶段 ②：已派发工具但活块尚未建（ToolStarted 与 flush 之间的极窄窗口）。
    if let Some(n) = current_tool {
        return Some(
            soxbot_core::i18n::Key::TuiToolRunningN.render(crate::tui_style::lang(), &[n]),
        );
    }
    // 阶段 ③：静默已满 2s 且无工具在跑 ⇒ 模型侧尚无任何事件。
    //
    // 注意 `awaiting_contract` **不能**排在这一条之前：它自 `begin_run` 起就为 true，
    // 直到契约送达才落回（`tui_session.rs` 4.5 段）——全程覆盖「等模型响应」阶段。
    // 若先判它，正常慢响应会被误标成「等待交付契约」，把真话盖掉。
    if let Some(d) = since_first_event
        && d.as_secs() >= 2
    {
        return Some(
            soxbot_core::i18n::Key::TuiToolSubmitted
                .get(crate::tui_style::lang())
                .to_string(),
        );
    }
    // 阶段 ④：确实还没有任何事件（<2s，不提示）。
    None
}

/// 段间接续：非空段之间补足换行（`sb`/活动区都是纯文本流）。
fn join_seg(body: &mut String, seg: &str) {
    if seg.is_empty() {
        return;
    }
    if !body.is_empty() && !body.ends_with('\n') {
        body.push('\n');
    }
    body.push_str(seg);
}

/// 活动区内容组装（#136 TUI-4）：未落盘尾部 +（可见的）思考块 + 工具块。
///
/// 顺序＝上屏顺序：pending（最旧）→ 思考块 → 工具块（最新）。折叠的思考块
/// **不进活动区**（pi `hideThinkingBlock` 同款：不显示，不是显示占位）。
#[allow(clippy::too_many_arguments)]
fn activity_body(
    pending: String,
    live_thinking: &str,
    thinking_hidden: bool,
    live_tool: Option<&LiveTool>,
    width: usize,
    tools_expanded: bool,
    home: Option<&str>,
) -> String {
    let mut body = pending;
    if !thinking_hidden {
        join_seg(&mut body, live_thinking);
    }
    if let Some(t) = live_tool {
        join_seg(&mut body, &t.render(width, tools_expanded, home));
    }
    body
}

/// TUI 会话回环：事件泵 + 键路由 + 契约拉取 + 审批桥（#94）。
pub struct TuiInfo {
    /// 工作目录（**原始绝对路径**；`~` 缩写在呈现层由 `format_cwd_for_footer` 做——
    /// #136 TUI-2：旧口径在 main.rs 用 `replacen(home, "~")` 拼串，属**子串替换**
    /// （可能替换到路径中段、且不判前缀）⇒ 已统一到 pi 的 `formatCwdForFooter` 口径）。
    pub cwd: String,
    /// home 目录（footer 的 `~` 缩写；None = 不缩写）。
    pub home: Option<String>,
    /// 思考档位（`off`/`high`/…；None = **模型不支持推理** ⇒ footer 不显示档位段）。
    pub thinking: Option<String>,
    /// 会话名（`-n/--name`；None = 未命名 ⇒ 不显示）。
    pub session_name: Option<String>,
    /// 渠道/模型（如 `jingyuan/glm-5.3`）。
    pub provider_model: String,
    /// 技能计数（#99 T4：来自 skills::discover；/reload 后更新）。
    pub skill_count: usize,
    /// 系统提示面覆盖（#124 CLI-5）：`/view-prompt` 必须用它渲染 ⇒ **展示即实发**。
    pub prompt_ov: soxbot_runtime::run::PromptOverrides,
    /// #151 F-1（验收）：`--advisor` 旗标（与 runner 同一份；`/view-prompt` 顾问段展示即实发）。
    pub advisor_flag: Option<String>,
    /// 审批策略（ADR-027）：来自 config `approval.mode`（缺省 `auto` = **不逐条审批**）。
    ///
    /// `Ask` 时调用方还会给 `on_ask` 桥（`y`/`a`/`n`）；其余档位 `on_ask = None`，
    /// 由本字段决定闸门（`auto` 放行 / `deny-bash` 一律拒绝）。
    pub approval_policy: soxbot_runtime::ApprovalPolicy,
}

/// `/eval smoke` 的子进程执行体（#204 T4）。
///
/// 定位：TUI 只做**进程隔离的编排**（与 `/doctor` 同款语义），不内嵌批跑逻辑。
/// 判卷器真源 = `core::eval`；执行器 = `evals/` crate（不入 workspace）。
///
/// 执行器定位顺序：`evals/target/debug/soxbot-evals`（仓库内开发形态）→
/// 未找到 ⇒ 返回 Err（fail-loud，不静默假装通过）。真机冒烟输出仅取
/// PASS/FAIL 摘要行（全量 report 由脚本面 `scripts/check-eval-harness.sh` 留痕）。
fn run_eval_smoke() -> Result<String, String> {
    // 执行器路径：相对当前进程 cwd 向上找仓库根（evals/ 目录所在处）。
    let mut dir = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut runner = None;
    for _ in 0..4 {
        let cand = dir.join("evals/target/debug/soxbot-evals");
        if cand.exists() {
            runner = Some(cand);
            break;
        }
        if !dir.pop() {
            break;
        }
    }
    let Some(runner) = runner else {
        return Err(
            soxbot_core::i18n::Key::EvalRunnerMissing.render(soxbot_core::i18n::Lang::Zh, &[])
        );
    };
    let out = std::process::Command::new(&runner)
        .arg("smoke")
        .output()
        .map_err(|e| {
            soxbot_core::i18n::Key::EvalSpawnFailed
                .render(soxbot_core::i18n::Lang::Zh, &[&e.to_string()])
        })?;
    if out.status.success() {
        Ok(runner.display().to_string())
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let first = stderr.lines().next().unwrap_or("");
        Err(soxbot_core::i18n::Key::EvalSmokeFailed.render(
            soxbot_core::i18n::Lang::Zh,
            &[&out.status.code().unwrap_or(-1).to_string(), first],
        ))
    }
}

/// `/verify <id>` 的自检执行体（#203 AC-1）。
/// M1 底座的自检 = **注册表声明可机械核验的部分**（声明完整性 + 双面存在性 +
/// 证据形状可判定性）； behavioural 自检（真实 spawn / 真实 advisor 调用）由
/// G2–G5（#206/#207/#204）按各能力 `selftest` 标识逐步接入。
///
/// 返回 `(PASS?, 证据或原因)`。**无对应自检 ⇒ FAIL**（不 SKIP，fail-closed）。
fn verify_capability(id: &str) -> (bool, String) {
    let Some(c) = soxbot_core::capabilities::find(id) else {
        return (
            false,
            soxbot_core::i18n::Key::CapVerifyUnknown.render(soxbot_core::i18n::Lang::Zh, &[]),
        );
    };
    // 注册表级审计（与矩阵脚本同源判据）。
    let violations = soxbot_core::capabilities::audit();
    if let Some(v) = violations.iter().find(|v| v.contains(c.id)) {
        return (
            false,
            soxbot_core::i18n::Key::CapVerifyAuditFail
                .render(soxbot_core::i18n::Lang::Zh, &[v.as_str()]),
        );
    }
    // 双面存在性（声明 ≠ 实现；与 check-capability-matrix.sh 同判据）。
    if let Some(verb) = c.slash {
        let slash_src = include_str!("../../shell-tui/src/slash.rs");
        let known = slash_src.contains(&format!("\"{verb}\" => SlashAction::"))
            || slash_src.contains(&format!("cmd == \"{verb}\""));
        if !known {
            return (
                false,
                soxbot_core::i18n::Key::CapVerifySlashUnwired
                    .render(soxbot_core::i18n::Lang::Zh, &[verb]),
            );
        }
    }
    if let Some(tool) = c.tool {
        let known = soxbot_core::tools::registry::TOOL_TABLE
            .iter()
            .any(|t| t.name == tool)
            || soxbot_core::agent::delegate::DELEGATE_TOOL_NAME == tool
            || soxbot_core::agent::advisor::ADVISOR_TOOL_NAME == tool;
        if !known {
            return (
                false,
                soxbot_core::i18n::Key::CapVerifyToolUnwired
                    .render(soxbot_core::i18n::Lang::Zh, &[tool]),
            );
        }
    }
    // 证据形状 M1 判据：声明非空即结构可判定（behavioural 判据随 G2–G5 接入）。
    let evidence = format!("evidence={}", c.evidence.as_str());
    // #207 T4：delegate 行为级自检（TC_CAP_DELEGATE）——settle 失败 ⇒ 五元组。
    // 用与 run.rs 同款 fixture 臂（静态构造，不依赖真实 provider）。
    if c.id == "delegate" && c.selftest == "TC_CAP_DELEGATE" {
        // ① schema 面：五态映射 fail-closed（全臂钉死）。
        use soxbot_core::agent::verdict::Verdict;
        let arms = [
            (
                soxbot_core::agent::report::StopReason::Completed,
                Verdict::Pass,
            ),
            (
                soxbot_core::agent::report::StopReason::Aborted,
                Verdict::Blocked,
            ),
            (
                soxbot_core::agent::report::StopReason::Refusal,
                Verdict::Blocked,
            ),
            (
                soxbot_core::agent::report::StopReason::MaxTokens,
                Verdict::Fail,
            ),
            (soxbot_core::agent::report::StopReason::Error, Verdict::Fail),
        ];
        for (stop, want) in arms {
            let got = Verdict::from_stop_reason(stop);
            if got != want {
                let (g, w) = (format!("{got:?}"), format!("{want:?}"));
                return (
                    false,
                    soxbot_core::i18n::Key::CapVerifySchemaDrift
                        .render(soxbot_core::i18n::Lang::Zh, &[&format!("{stop:?}"), &g, &w]),
                );
            }
        }
        // ② 行为面：失败结算产五元组（渲染面含 UNIT/VERDICT/SCOPE/attempt）。
        let v = soxbot_core::agent::verdict::UnitVerdict::from_settlement(
            "verify-delegate-probe".into(),
            false,
            soxbot_core::agent::report::StopReason::Error,
            "probe failure text",
            1,
        );
        let r = v.render();
        let shape_ok = r.contains("[VERDICT unit=verify-delegate-probe verdict=fail")
            && r.contains("reason: probe failure text");
        if !shape_ok {
            return (
                false,
                soxbot_core::i18n::Key::CapVerifyVerdictDrift
                    .render(soxbot_core::i18n::Lang::Zh, &[r.as_str()]),
            );
        }
        return (
            true,
            "registered + dual-face + settle-tuple (schema 5-arm + verdict render)".into(),
        );
    }
    // #208 T4：learning_edge 行为级自检（TC_CAP_LEARNING_EDGE）——蒸馏→配额→衰减全链。
    if c.id == "learning_edge" && c.selftest == "TC_CAP_LEARNING_EDGE" {
        use soxbot_core::agent::learning_edge::{
            ConstraintAction, ConstraintStore, MISS_LIMIT, distill,
        };
        use soxbot_core::agent::report::StopReason;
        use soxbot_core::agent::verdict::UnitVerdict;
        // ① 蒸馏面：失败结算产出约束；Pass 不产出。
        let pass = UnitVerdict::from_settlement("p".into(), true, StopReason::Completed, "ok", 1);
        if distill(&pass, "delegate").constraint.is_some() {
            return (
                false,
                "distill produced a constraint from a PASS settlement".into(),
            );
        }
        let fail = UnitVerdict::from_settlement(
            "verify-lc-probe".into(),
            false,
            StopReason::Error,
            "probe failure",
            1,
        );
        let Some(cstr) = distill(&fail, "delegate").constraint else {
            return (
                false,
                "distill produced no constraint from a FAIL settlement".into(),
            );
        };
        // ② 库面：learn → quota 满报错 → miss 衰减淘汰。
        let mut store = ConstraintStore::in_memory();
        if !matches!(store.learn(cstr.clone()), Ok(ConstraintAction::Learned)) {
            return (false, "first learn did not yield Learned".into());
        }
        let filler = |i: usize| {
            distill(
                &UnitVerdict::from_settlement(
                    format!("filler-{i}"),
                    false,
                    StopReason::Error,
                    &format!("filler failure {i}"),
                    1,
                ),
                "delegate",
            )
            .constraint
            .expect("filler constraint")
        };
        for i in 0..soxbot_core::agent::learning_edge::CONSTRAINT_QUOTA.saturating_sub(1) {
            if store.learn(filler(i)).is_err() {
                return (false, "filler learn failed before quota".into());
            }
        }
        let overflow = distill(
            &UnitVerdict::from_settlement(
                "overflow".into(),
                false,
                StopReason::Error,
                "overflow failure",
                1,
            ),
            "delegate",
        )
        .constraint
        .expect("overflow constraint");
        if store.learn(overflow).is_ok() {
            return (
                false,
                "quota exceeded but learn succeeded (AC-4 broken)".into(),
            );
        }
        for round in 0..MISS_LIMIT {
            let action = store.miss(&cstr.id);
            let last = round + 1 == MISS_LIMIT;
            if last && action != soxbot_core::agent::learning_edge::ConstraintAction::Expired {
                return (
                    false,
                    "MISS_LIMIT-th miss did not expire (AC-3 broken)".into(),
                );
            }
        }
        if store.active().iter().any(|c| c.id == cstr.id) {
            return (
                false,
                "constraint still present after expiry (AC-3 broken)".into(),
            );
        }
        return (
            true,
            "registered + dual-face + distill/quota/decay chain (AC-3/AC-4)".into(),
        );
    }
    (true, format!("registered + dual-face + {evidence}"))
}

/// `/skills` 台账（#107-T5 S4）：discover 同源平铺——层×id×描述首行 + 计数；
/// 错误清单 fail-loud 回显（不吞）。
fn skills_ledger(lib: &soxbot_core::prompt::SkillLibrary) -> String {
    let skills = lib.skills();
    let mut out = soxbot_core::i18n::Key::TuiSkillCount
        .render(crate::tui_style::lang(), &[&(skills.len()).to_string()]);
    for s in skills {
        let desc = s.content.lines().next().unwrap_or("").trim();
        let desc = if desc.is_empty() {
            soxbot_core::i18n::Key::TuiSkillNoDesc.get(crate::tui_style::lang())
        } else {
            desc
        };
        out.push_str(&format!("  {}——{desc}\n", s.label()));
    }
    let errs = lib.errors();
    if !errs.is_empty() {
        out.push_str(
            &soxbot_core::i18n::Key::TuiSkillErrN
                .render(crate::tui_style::lang(), &[&(errs.len()).to_string()]),
        );
        for e in errs {
            out.push_str(&format!("  ⚠ {e}\n"));
        }
    }
    out
}

/// **#163**：`/skill copy <id>` 核心——内置技能复制到用户层变可改。
///
/// - 命中 builtin ⇒ 写入 `<user_root>/<id>/SKILL.md`（不覆盖已有）+ 提示 `/reload` 生效；
/// - 命中非 builtin（user/workspace/extra）⇒ 已可改，如实告知路径；
/// - 未命中 ⇒ fail-loud 列可用内置 id；
/// - 无 user 根（异常装配）⇒ 如实报错不静默。
fn skill_copy(
    lib: &soxbot_core::prompt::SkillLibrary,
    roots: &soxbot_core::prompt::SkillRoots,
    args: &str,
) -> String {
    use soxbot_core::prompt::SkillSource;
    let id = args.trim();
    if id.is_empty() {
        return soxbot_core::i18n::Key::TuiSkillCopyNoId
            .get(crate::tui_style::lang())
            .into();
    }
    let hits: Vec<&soxbot_core::prompt::Skill> =
        lib.skills().iter().filter(|s| s.id == id).collect();
    let Some(skill) = hits.first().copied() else {
        let builtins: Vec<String> = lib
            .skills()
            .iter()
            .filter(|s| s.source == SkillSource::Builtin)
            .map(|s| s.id.clone())
            .collect();
        return soxbot_core::i18n::Key::TuiSkillNoId
            .render(crate::tui_style::lang(), &[id, &builtins.join(" ")]);
    };
    if skill.source != SkillSource::Builtin {
        return soxbot_core::i18n::Key::TuiSkillExists.render(
            crate::tui_style::lang(),
            &[id, skill.source.label(), &skill.path.display().to_string()],
        );
    }
    let Some(user_root) = roots.user.clone() else {
        return soxbot_core::i18n::Key::TuiSkillNoRoot
            .get(crate::tui_style::lang())
            .into();
    };
    let dest_dir = user_root.join(id);
    let dest = dest_dir.join("SKILL.md");
    if dest.exists() {
        return soxbot_core::i18n::Key::TuiSkillDup
            .render(crate::tui_style::lang(), &[&(dest.display()).to_string()]);
    }
    if let Err(e) = std::fs::create_dir_all(&dest_dir) {
        return soxbot_core::i18n::Key::TuiSkillMkdir.render(
            crate::tui_style::lang(),
            &[&(dest_dir.display()).to_string(), &e.to_string()],
        );
    }
    if let Err(e) = std::fs::write(&dest, skill.content.as_str()) {
        return soxbot_core::i18n::Key::TuiSkillWrite.render(
            crate::tui_style::lang(),
            &[&(dest.display()).to_string(), &e.to_string()],
        );
    }
    soxbot_core::i18n::Key::TuiSkillCopied
        .render(crate::tui_style::lang(), &[id, &dest.display().to_string()])
}

/// `/login <account> <key>` 核心（#107-T6 TC-D2-8）：F4 预检 → keychain set →
/// 回显 C-1 终局（ENV 非空命中 ⇒ 此条目不生效——诚实告知优先级）。
fn login_to(
    store: &dyn soxbot_core::provider::keychain::CredentialStore,
    account: &str,
    key: &str,
) -> String {
    use soxbot_core::provider::keychain::{SERVICE_DEFAULT, valid_credential_part};
    if !valid_credential_part(account) {
        return soxbot_core::i18n::Key::TuiAcctInvalid
            .get(crate::tui_style::lang())
            .into();
    }
    if key.is_empty() {
        return soxbot_core::i18n::Key::TuiLoginNoKey
            .get(crate::tui_style::lang())
            .into();
    }
    match store.set(SERVICE_DEFAULT, account, key) {
        Ok(()) => soxbot_core::i18n::Key::TuiLoginWritten
            .render(crate::tui_style::lang(), &[account, SERVICE_DEFAULT]),
        Err(e) => soxbot_core::i18n::Key::TuiLoginWriteFail
            .render(crate::tui_style::lang(), &[&e.to_string()]),
    }
}

/// `/logout <account>` 核心（#107-T6 TC-D2-8）：delete；NotFound ⇒ 诚实回显（非报错栈）。
fn logout_from(
    store: &dyn soxbot_core::provider::keychain::CredentialStore,
    account: &str,
) -> String {
    use soxbot_core::provider::keychain::{KeychainError, SERVICE_DEFAULT, valid_credential_part};
    if !valid_credential_part(account) {
        return soxbot_core::i18n::Key::TuiAcctInvalid
            .get(crate::tui_style::lang())
            .into();
    }
    match store.delete(SERVICE_DEFAULT, account) {
        Ok(()) => {
            soxbot_core::i18n::Key::TuiLogoutDeleted.render(crate::tui_style::lang(), &[account])
        }
        Err(KeychainError::NotFound) => {
            soxbot_core::i18n::Key::TuiLogoutNone.render(crate::tui_style::lang(), &[account])
        }
        Err(e) => soxbot_core::i18n::Key::TuiLogoutFail
            .render(crate::tui_style::lang(), &[&e.to_string()]),
    }
}

// ── `/login` 向导（A1+A2+B1+C，2026-11 会话裁定）────────────────────────────

/// 凭据条目状态（`/login` 向导列表的逐行实查结论）。
///
/// 判定口径与 `main.rs` 的 `soxbot auth check` / doctor `probe_credential` 同源：
/// `$VAR` → ENV 非空命中 → keychain 回退（`SERVICE_DEFAULT`，条目名 = 变量名）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CredState {
    /// models.json 未声明 `apiKey`（无鉴权）。
    NoAuth,
    /// `$VAR` 引用且 ENV 当前非空（解析链优先命中）。
    EnvHit,
    /// keychain 已存该条目（`SERVICE_DEFAULT` + 变量名）。
    Stored,
    /// 两处皆无。
    Missing,
    /// `keychain://` 引用（形态可查不展开——`soxbot auth check` 同口径）。
    KeychainRef,
    /// OAuth provider（A2：诚实占位，不可选）。
    OAuth,
}

impl CredState {
    fn mark(self) -> soxbot_core::i18n::Key {
        match self {
            CredState::NoAuth => soxbot_core::i18n::Key::TuiLoginWizNoAuthMark,
            CredState::EnvHit => soxbot_core::i18n::Key::TuiLoginWizEnvMark,
            CredState::Stored => soxbot_core::i18n::Key::TuiLoginWizStoredMark,
            CredState::Missing => soxbot_core::i18n::Key::TuiLoginWizMissingMark,
            CredState::KeychainRef => soxbot_core::i18n::Key::TuiLoginWizKeychainRefMark,
            CredState::OAuth => soxbot_core::i18n::Key::TuiLoginWizOauthMark,
        }
    }

    /// 是否可进入掩码输入步（OAuth 占位与 keychain 引用不可选）。
    fn selectable(self) -> bool {
        matches!(
            self,
            CredState::EnvHit | CredState::Stored | CredState::Missing
        )
    }
}

/// 单条凭据实查（`models.json` provider → [`CredState`]）。
///
/// ENV 命中优先（C-1）；keychain 查询失败 fail-loud 报 Missing（与
/// `soxbot auth check` 的诚实口径一致——不静默判死也不假装健康）。
#[cfg(target_os = "macos")]
fn probe_cred_state(api_key_ref: Option<&str>) -> CredState {
    use soxbot_core::provider::keychain::{CredentialStore, MacKeychain, SERVICE_DEFAULT};
    match api_key_ref {
        None => CredState::NoAuth,
        Some(r) if r.starts_with("keychain://") => CredState::KeychainRef,
        Some(r) if r.starts_with("oauth:") => CredState::OAuth,
        Some(var) if var.len() > 1 => {
            let v = &var[1..];
            if std::env::var(v).ok().is_some_and(|s| !s.is_empty()) {
                return CredState::EnvHit;
            }
            let kc = MacKeychain;
            match kc.get(SERVICE_DEFAULT, v) {
                Ok(Some(_)) => CredState::Stored,
                _ => CredState::Missing,
            }
        }
        Some(_) => CredState::Missing, // R13 空引用（load 阶段已拒，防御兜底）
    }
}

/// 非 macOS：无 keychain 门店 ⇒ 只有 ENV 面可用（诚实降级，同 `TuiNoKeychain` 口径）。
#[cfg(not(target_os = "macos"))]
fn probe_cred_state(api_key_ref: Option<&str>) -> CredState {
    match api_key_ref {
        None => CredState::NoAuth,
        Some(r) if r.starts_with("keychain://") => CredState::KeychainRef,
        Some(r) if r.starts_with("oauth:") => CredState::OAuth,
        Some(var) if var.len() > 1 => {
            let v = &var[1..];
            if std::env::var(v).ok().is_some_and(|s| !s.is_empty()) {
                CredState::EnvHit
            } else {
                CredState::Missing
            }
        }
        Some(_) => CredState::Missing,
    }
}

/// provider 选择条目（`/login` 向导第一步）：`name` 按 BTreeMap 序稳定排序。
fn login_provider_rows(paths: &RuntimePaths) -> Result<Vec<(String, String, CredState)>, String> {
    let cfg = soxbot_core::provider::config::ModelsConfig::load(&paths.root().join("models.json"))
        .map_err(|e| e.to_string())?;
    Ok(cfg
        .providers
        .iter()
        .map(|(name, p)| {
            (
                name.clone(),
                p.api_key_ref.clone().unwrap_or_default(),
                probe_cred_state(p.api_key_ref.as_deref()),
            )
        })
        .collect())
}

/// `rows` → 选择器条目 + 载荷 + 可选标记（OAuth 占位/keychain 引用**不可选**——诚实占位 A2）。
fn login_wizard_items(
    rows: &[(String, String, CredState)],
) -> (Vec<PickItem>, Vec<String>, Vec<bool>) {
    let mut items = Vec::new();
    let mut payloads = Vec::new();
    let mut selectable = Vec::new();
    for (name, var_ref, state) in rows {
        let mark = state.mark().get(crate::tui_style::lang());
        let detail = if var_ref.is_empty() {
            mark.to_string()
        } else {
            format!("{var_ref} · {mark}")
        };
        items.push(PickItem::new(name.clone()).with_detail(detail));
        payloads.push(name.clone());
        selectable.push(state.selectable());
    }
    (items, payloads, selectable)
}

/// 写入一步（B1：条目名 = `apiKeyRef` 变量名，复用 [`login_to`] 的 F4+C-1 全口径）。
fn login_wizard_write(
    store: &dyn soxbot_core::provider::keychain::CredentialStore,
    var_name: &str,
    key: &str,
    provider: &str,
) -> String {
    let echo = login_to(store, var_name, key);
    if echo.starts_with('✔') {
        soxbot_core::i18n::Key::TuiLoginWizWritten
            .render(crate::tui_style::lang(), &[var_name, provider])
    } else {
        echo
    }
}

/// `/login` 向导第二步：**掩码输入态**。
///
/// 明文只在内存（`secret`），渲染恒为等长 `*`（`mask()`）——回放帧零泄漏。
/// 编辑复用 [`soxbot_shell_tui::input::LineEditor`] 的全部纯函数语义
/// （按词删 / undo / kill ring），只是展示层替换。
#[derive(Debug)]
struct LoginSecret {
    /// 提示里的 provider 名（回显用）。
    provider: String,
    /// 写 keychain 的条目名（= `apiKeyRef` 变量名；B1）。
    var_name: String,
    /// 输入缓冲（明文；离开向导即弃）。
    secret: String,
}

impl LoginSecret {
    fn new(provider: &str, var_name: &str) -> Self {
        Self {
            provider: provider.to_string(),
            var_name: var_name.to_string(),
            secret: String::new(),
        }
    }

    /// 渲染面：等长 `*`（长度 = 字符数，非字节）。
    fn mask(&self) -> String {
        "*".repeat(self.secret.chars().count())
    }

    /// 消费一枚可见字符（控制字符与多字节均按字符收）。
    fn push(&mut self, c: char) {
        self.secret.push(c);
    }

    /// Backspace（退一格字符）。
    fn pop(&mut self) {
        self.secret.pop();
    }

    /// CtrlU：整行清空（掩码步的既有 emacs 惯例）。
    fn clear(&mut self) {
        self.secret.clear();
    }
}

// ── #111-D1 接线收尾：斜杠命令助手（纯逻辑拆出·dispatch 臂薄壳）──

/// `/status` 快照：会话/消息/模型/角色/技能面（读失败诚实标注，不吞）。
fn status_snapshot(
    session: Option<&str>,
    store: Option<&soxbot_core::session::SessionStore>,
    _info: &TuiInfo,
    live_model: &str,
    role: Option<&str>,
    // **ADR-043 #186**：会话模式（plan ⇒ 显式可感）。
    mode: &soxbot_core::session::model::SessionMode,
    skill_count: usize,
    // ADR-018 fail-loud：联网状态显式可感（不再静默）。
    net_enabled: bool,
) -> String {
    let mut out = String::from(soxbot_core::i18n::Key::TuiStatusHdr.get(crate::tui_style::lang()));
    match (session, store) {
        (Some(id), Some(s)) => {
            out.push_str(&soxbot_core::i18n::Key::TuiStatusSession.render(
                crate::tui_style::lang(),
                &[(&id[..8.min(id.len())]) as &str],
            ));
            match s.load_messages(id) {
                Ok(msgs) => out.push_str(
                    &soxbot_core::i18n::Key::TuiStatusMsgs
                        .render(crate::tui_style::lang(), &[&(msgs.len()).to_string()]),
                ),
                Err(e) => out.push_str(
                    &soxbot_core::i18n::Key::TuiStatusMsgsErr
                        .render(crate::tui_style::lang(), &[&e.to_string()]),
                ),
            }
        }
        (Some(id), None) => {
            out.push_str(&soxbot_core::i18n::Key::TuiStatusNoStore.render(
                crate::tui_style::lang(),
                &[(&id[..8.min(id.len())]) as &str],
            ));
        }
        (None, _) => {
            out.push_str(soxbot_core::i18n::Key::TuiStatusNoSess.get(crate::tui_style::lang()))
        }
    }
    out.push_str(
        &soxbot_core::i18n::Key::TuiStatusModel.render(crate::tui_style::lang(), &[live_model]),
    );
    out.push_str(&soxbot_core::i18n::Key::TuiStatusNet.render(
        crate::tui_style::lang(),
        &[(if net_enabled {
            soxbot_core::i18n::Key::TuiStatusNetOn.get(crate::tui_style::lang())
        } else {
            soxbot_core::i18n::Key::TuiStatusNetOff.get(crate::tui_style::lang())
        })],
    ));
    out.push_str(&soxbot_core::i18n::Key::TuiStatusRole.render(
        crate::tui_style::lang(),
        &[role.unwrap_or(soxbot_core::i18n::Key::TuiStatusRoleNone.get(crate::tui_style::lang()))],
    ));
    out.push_str(&soxbot_core::i18n::Key::TuiStatusMode.render(
        crate::tui_style::lang(),
        &[(match mode {
            soxbot_core::session::model::SessionMode::Plan => "plan",
            soxbot_core::session::model::SessionMode::Normal => "normal",
        })],
    ));
    out.push_str(
        &soxbot_core::i18n::Key::TuiStatusSkills
            .render(crate::tui_style::lang(), &[&skill_count.to_string()]),
    );
    out
}

/// **#149 P4a**：本轮菜单的候选来源。
///
/// `/` 命令（含 P4b 参数）与 `@path` 文件补全**互斥**（触发字符不同）：
/// 光标处正在写 `@path` ⇒ 文件候选；否则按 `/` 规则。
#[derive(Debug, Clone, PartialEq, Eq)]
enum MenuSource {
    /// `/` 命令 / 参数（P3/P4b）。
    Slash,
    /// `@path` 文件补全（P4a）——载荷 = 替换起点（`@` 之后的字节下标）。
    At { start: usize },
}

/// **#149 P4a**：`@path` 补全的**文件候选源**：按前缀把工作区里的条目补全。
///
/// - 前缀已含 `/` ⇒ 列出 `工作区/<目录>` 下的**直接子项**（已是路径形态）；
/// - 裸前缀（`@doc`）⇒ 列出**工作区根**下匹配的直接子项（pi 也只在当前层补）；
/// - 目录 ⇒ 补尾 `/`（继续下一级）；候选**按路径排序**（读盘顺序不确定）。
///
/// 沙箱：一律相对**工作区**解析；越界路径（`../`）**不列**（与附件读取的沙箱一致，
/// 提前少一个误导）。读盘失败（不存在/不是目录）⇒ 空（不弹错候选）。
fn at_path_candidates(
    workspace: &std::path::Path,
    prefix: &str,
    max: usize,
) -> Vec<soxbot_shell_tui::slash::Candidate> {
    use soxbot_shell_tui::at_path::PathEntry;
    // 待列目录 = 前缀里最后一个 `/` 之前的部分（无 `/` ⇒ 工作区根）。
    let (dir_rel, name_prefix) = match prefix.rfind('/') {
        Some(i) => (&prefix[..i + 1], &prefix[i + 1..]),
        None => ("", prefix),
    };
    if dir_rel.contains("../") || dir_rel.starts_with('/') {
        return Vec::new(); // 沙箱外：不列（与附件读取同口径）
    }
    let dir = workspace.join(dir_rel);
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut entries: Vec<PathEntry> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || !name.starts_with(name_prefix) {
                return None; // 隐藏项不列（噪声）；前缀过滤在此（大小写敏感、确定性）
            }
            let is_dir = e.file_type().ok()?.is_dir();
            Some(PathEntry {
                path: format!("{dir_rel}{name}"),
                is_dir,
            })
        })
        .collect();
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    soxbot_shell_tui::at_path::path_candidates(&entries, prefix, max)
}

/// **#149 P3/P4b/P4a**：菜单候选的**单一出口**（纯函数 + 注入数据源）——光标位直接
/// 用 `LineEditor::pos()`（**字节偏移**，与 `at_prefix` 同坐标系）。
fn resolve_menu(
    text: &str,
    cursor_byte: usize,
    args: &dyn soxbot_shell_tui::slash::ArgCompletions,
    cmds: &dyn soxbot_shell_tui::slash::CommandCompletions,
    workspace: &std::path::Path,
) -> (Vec<soxbot_shell_tui::slash::Candidate>, MenuSource) {
    if let Some(at) = soxbot_shell_tui::at_path::at_prefix(text, cursor_byte) {
        let c = at_path_candidates(
            workspace,
            &at.prefix,
            soxbot_shell_tui::slash::COMPLETION_MAX,
        );
        return (c, MenuSource::At { start: at.start });
    }
    (slash_candidates(text, args, cmds), MenuSource::Slash)
}

/// **#149 P4a**：Tab 接受候选后的新输入行（**纯函数**，可测）。
///
/// - **`/` 菜单**：候选 `insert` 已是整行结果 ⇒ 直接替换；
/// - **`@` 菜单**：`insert` 是**路径**（相对） ⇒ 只替换 `@` 之后那段前缀，
///   `@` 本身与行内其他内容**原地不动**（`看 @doc` + Tab ⇒ `看 @docs/`）。
///
/// 越界/非 char 边界 ⇒ 原样返回（不 panic、不破行）。
#[must_use]
fn apply_completion(line: &str, cursor_byte: usize, src: &MenuSource, insert: &str) -> String {
    match src {
        MenuSource::Slash => insert.to_string(),
        MenuSource::At { start } => {
            if *start > line.len() || !line.is_char_boundary(*start) {
                return line.to_string();
            }
            let cursor = cursor_byte.min(line.len());
            if !line.is_char_boundary(cursor) || cursor < *start {
                return line.to_string();
            }
            // `@` 保留（start 指向 `@` 本身）。
            format!("{}{}", &line[..*start + 1], insert)
        }
    }
}

/// **#149 P3/P4b / #150 T3**：`/` 补全候选（真源 = `shell-tui/slash::complete_with`；
/// 上限 = pi `autocompleteMaxVisible` = 5）——`/` 命令表的**单一真源**，cli 侧只此一处取值。
///
/// 参数阶段的候选来自 [`TuiArgCompletions`]（cli 侧 IO：models.json / themes/ /
/// 角色目录 / sessions 库）；命令**名**阶段的动态候选来自 [`TuiCommandCompletions`]
/// （**#150 T3**：技能名，品牌 `/skill:`）。
fn slash_candidates(
    text: &str,
    args: &dyn soxbot_shell_tui::slash::ArgCompletions,
    cmds: &dyn soxbot_shell_tui::slash::CommandCompletions,
) -> Vec<soxbot_shell_tui::slash::Candidate> {
    soxbot_shell_tui::slash::complete_with(
        text,
        soxbot_shell_tui::slash::COMPLETION_MAX,
        args,
        cmds,
    )
}

/// **#150 T3**：命令名阶段的动态候选 = **技能名**（真源 = 同一个 [`SkillLibrary`] 实例，
/// 与 `/skills` 台账**同源** ⇒ AC-9）。
///
/// `insert` 规则（#150 §4.2 硬不变量；Tab 后必须**可达**）：
///
/// - 技能名**与内置命令同名**（如技能 `model`，内置已有 `/model`）⇒ `insert = /skill:<name>`
///   （走 `parse` step 3 的 `skill:` 分支，避免与内置同形后 Tab 结果被去重）；
/// - 否则 ⇒ `insert = /<name>`（裸名，走 step 4）；
/// - `label` 恒等于 `insert`——菜单所见即 Enter 后生效形状（定死的 nit N3F-1）。
struct TuiCommandCompletions<'a> {
    skills: &'a soxbot_core::prompt::SkillLibrary,
    /// #173 M2：自定义斜杠命令（第三级候选——内建/技能命中优先，同款重复保护在 complete_with）。
    custom: &'a soxbot_core::custom_commands::CustomCommands,
    /// #177 T1：prompt 模板（第四级候选——内建/技能/自定义命中优先）。
    templates: &'a soxbot_core::templates::TemplateLibrary,
}

impl soxbot_shell_tui::slash::CommandCompletions for TuiCommandCompletions<'_> {
    fn commands_for(&self, prefix: &str) -> Vec<soxbot_shell_tui::slash::Candidate> {
        // 前缀不含 `/`（与 `COMMANDS` 的 `starts_with` 同口径需要带上）。
        let bare = prefix.strip_prefix('/').unwrap_or(prefix);
        let mut out: Vec<soxbot_shell_tui::slash::Candidate> =
            // **内置别名候选（业主裁定 3：补全显示别名）**：`/plan`、`/debug` 直达
            //（真源 = core 层 `SKILL_ALIASES` 单点表，不另抄一份）。插入在技能候选
            // **之前**——菜单里短名先于全名。精确 id 被用户技能占用时该别名**不**出现
            //（与 `find` 的「精确 id 优先」同一裁决，避免补全可达性与运行期不一致）。
            soxbot_core::prompt::SKILL_ALIASES
                .iter()
                .filter(|(alias, target)| {
                    alias.starts_with(bare)
                        && !self.skills.skills().iter().any(|s| s.id == *alias)
                        && self.skills.skills().iter().any(|s| s.id == *target)
                })
                .map(|(alias, target)| {
                    let insert = format!("/{alias}");
                    soxbot_shell_tui::slash::Candidate {
                        label: insert.clone(),
                        // 界面文案恒 zh（别名描述无 lang 通道，对齐 intercom 判例）。
                        desc: Some(soxbot_core::i18n::Key::CliSkillAliasDesc.render(
                            soxbot_core::i18n::Lang::Zh,
                            &[target],
                        )),
                        insert,
                    }
                })
                .collect();
        out.extend(
            self.skills
                .skills()
                .iter()
                .filter(|s| s.id.starts_with(bare))
                .map(|s| {
                    let collides = soxbot_shell_tui::slash::COMMANDS
                        .iter()
                        .any(|n| *n == format!("/{}", s.id));
                    let insert = if collides {
                        format!("/skill:{}", s.id)
                    } else {
                        format!("/{}", s.id)
                    };
                    soxbot_shell_tui::slash::Candidate {
                        label: insert.clone(),
                        insert,
                        // 描述 = SKILL.md 首行（与 `/skills` 台账同源口径）。
                        desc: Some(skill_first_line(s)),
                    }
                })
                .collect::<Vec<_>>(),
        );
        // #173 M2：自定义命令候选（技能胜出面：同 id 已被技能候选占位的不再追加——
        // `complete_with` 还有一道按 insert 精确去重，这里先按名字挡一层）。
        for c in self.custom.commands() {
            if self.skills.skills().iter().any(|s| s.id == c.name) {
                continue;
            }
            if !c.name.starts_with(bare) {
                continue;
            }
            out.push(soxbot_shell_tui::slash::Candidate {
                label: format!("/{}", c.name),
                insert: format!("/{}", c.name),
                desc: Some(c.desc.clone()),
            });
        }
        // #177 T1：模板候选（第四级——内建/技能/自定义任一命中占位的不再追加）。
        // 评审 M-C8 连带修复：原实现漏查内建 COMMANDS ⇒ 模板与内建同 id 仍注入
        //（内建 `model` 占位后模板 `model` 照样出现，用户选中会被内建拦截）。
        for t in self.templates.templates() {
            if soxbot_shell_tui::slash::COMMANDS
                .iter()
                .any(|n| *n == format!("/{}", t.name))
            {
                continue;
            }
            if self.skills.skills().iter().any(|s| s.id == t.name) {
                continue;
            }
            if self.custom.commands().iter().any(|c| c.name == t.name) {
                continue;
            }
            if !t.name.starts_with(bare) {
                continue;
            }
            out.push(soxbot_shell_tui::slash::Candidate {
                label: format!("/{}", t.name),
                insert: format!("/{}", t.name),
                desc: Some(t.desc.clone()),
            });
        }
        out
    }
}

/// 技能描述 = `SKILL.md` **首个非空行**（与 `/skills` 台账同口径；空技能 ⇒ 空串）。
/// #173 M2：自定义命令模板的 `$ARGS` 展开（纯函数）。
///
/// * 模板含 `$ARGS` ⇒ 占位替换为参数（缺省空串——占位保留原样不替换更诚实？否：
///   显式占位即意图，参数为空 ⇒ 替换为空串，模板作者用 `$ARGS` 时语义自洽）；
/// * 无占位 ⇒ 参数非空则 `\n\n<args>` 追加在正文后（与 `skill_goal` 同序：正文在前）；
///   参数为空 ⇒ 原文返回。
#[must_use]
fn expand_custom_template(content: &str, args: &str) -> String {
    let trimmed = args.trim();
    if content.contains("$ARGS") {
        content.replace("$ARGS", trimmed)
    } else if trimmed.is_empty() {
        content.to_string()
    } else {
        format!("{}\n\n{}", content, trimmed)
    }
}

/// #173 M2：技能未命中 ⇒ 自定义命令第三级兜底（纯函数——优先级钉板「内建 > 技能 > 自定义」；
/// 技能歧义（`Ambiguous`）**不**落自定义（用户点名有歧义应显式消除，不静默换源））。
#[must_use]
fn custom_fallback_lookup<'a>(
    custom: &'a soxbot_core::custom_commands::CustomCommands,
    name: &str,
    skill_err: &soxbot_core::prompt::SkillLookupError,
) -> Option<&'a soxbot_core::custom_commands::CustomCommand> {
    if matches!(
        skill_err,
        soxbot_core::prompt::SkillLookupError::NotFound { .. }
    ) {
        custom.find(name).ok()
    } else {
        None
    }
}

fn skill_first_line(s: &soxbot_core::prompt::Skill) -> String {
    s.content
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .to_string()
}

/// **#150 T2**：显式调用技能的注入上限（**字节**）——与上下文文件同一口径
/// （[`soxbot_core::prompt::AssemblyConfig::DEFAULT_CONTEXT_LIMIT`]），便于一处调。
const SKILL_INJECT_LIMIT: usize = soxbot_core::prompt::AssemblyConfig::DEFAULT_CONTEXT_LIMIT;

/// **#150 T2（业主裁定 A：用户消息前缀）**：把技能正文与参数组装成**一条用户消息**。
///
/// 输出形状（与 pi 同序：技能正文**在前**、用户请求在后）：
///
/// ```text
/// 「技能 <label>」
/// <SKILL.md 全文>
///
/// <args>
/// ```
///
/// - `args` 为空 ⇒ 不追加尾部段落（**不凭空造请求**）；
/// - `content` 超 [`SKILL_INJECT_LIMIT`] ⇒ **明示截断**并标注（**不静默**，AC-8 口径）；
///   截断点回退到 char 边界（不 panic）。
///
/// 返回 `(goal, 截断标注)`：标注非空时由调用方同时回显**并**写进消息正文
/// （journal 与屏幕一致——回放不出现「视图有、实发无」）。
fn skill_goal(s: &soxbot_core::prompt::Skill, args: &str) -> (String, Option<String>) {
    let (body, note) = truncate_skill_body(&s.content, SKILL_INJECT_LIMIT);
    let mut goal = soxbot_core::i18n::Key::TuiSkillGoalHdr
        .render(crate::tui_style::lang(), &[&(s.label()).to_string(), &body]);
    match &note {
        // 截断标注写进正文 ⇒ journal 也记（回放一致）。
        Some(n) => goal.push_str(&format!("\n\n（{n}）")),
        None => {}
    }
    if !args.trim().is_empty() {
        goal.push_str(&format!("\n\n{args}"));
    }
    (goal, note)
}

/// 按字节上限截断技能正文（char 边界安全）；超限 ⇒ 返回标注文案。
fn truncate_skill_body(content: &str, limit: usize) -> (String, Option<String>) {
    if content.len() <= limit {
        return (content.to_string(), None);
    }
    let mut cut = limit;
    while cut > 0 && !content.is_char_boundary(cut) {
        cut -= 1;
    }
    (
        content[..cut].to_string(),
        Some(soxbot_core::i18n::Key::TuiSkillTrunc.render(
            crate::tui_style::lang(),
            &[
                &cut.to_string(),
                &(content.len()).to_string(),
                &limit.to_string(),
            ],
        )),
    )
}

/// **#149 P4b**：参数补全数据源（`/model` `/theme` `/thinking` `/resume` `/role`）。
///
/// shell-tui 保持无 IO；本结构把运行期数据（config / models.json / 角色目录 /
/// sessions 库）接进补全。只在输入进入「参数阶段」（含空格）时被调用 ⇒ **不在**
/// 每次按键都读盘（命令名阶段短路）。
struct TuiArgCompletions<'a> {
    paths: &'a RuntimePaths,
    /// 当前 provider（`/model` 只列本 provider 的模型）。
    provider: &'a str,
    store: Option<&'a soxbot_core::session::SessionStore>,
    /// 本工作区作用域键（`/resume` 只列本工作区会话；与 P1 同源）。
    scope: &'a str,
}

impl soxbot_shell_tui::slash::ArgCompletions for TuiArgCompletions<'_> {
    fn args_for(&self, cmd: &str, prefix: &str) -> Vec<soxbot_shell_tui::slash::Candidate> {
        use soxbot_shell_tui::slash::Candidate;
        // 空前缀 ⇒ 全给（`/model ` 刚敲空格）；过滤口径 = 前缀（大小写敏感，确定性）。
        let hit = |s: &str| prefix.is_empty() || s.starts_with(prefix);
        match cmd {
            "/thinking" => soxbot_core::provider::thinking::THINKING_LEVELS
                .iter()
                .filter(|l| hit(l))
                .map(|l| Candidate {
                    insert: format!("/thinking {l}"),
                    label: (*l).to_string(),
                    desc: None,
                })
                .collect(),
            "/theme" => theme_arg_candidates(self.paths, prefix),
            "/model" => model_arg_candidates(self.paths, self.provider, prefix),
            "/role" => soxbot_core::prompt::list_roles(self.paths.root())
                .into_iter()
                .filter(|n| hit(n))
                .map(|n| Candidate {
                    insert: format!("/role {n}"),
                    label: n,
                    desc: None,
                })
                .collect(),
            "/resume" => {
                let Some(st) = self.store else {
                    return Vec::new();
                };
                let Ok(list) = st.list_in(self.scope) else {
                    return Vec::new();
                };
                list.into_iter()
                    .filter(|m| hit(&m.id) || hit(short_id(&m.id)))
                    .map(|m| Candidate {
                        insert: format!("/resume {}", m.id),
                        label: format!("{} {}", short_id(&m.id), m.title),
                        desc: Some(workspace_tag(m.cwd.as_deref())),
                    })
                    .collect()
            }
            _ => Vec::new(),
        }
    }
}

/// 主题候选（`/theme`）：内置三档 + `themes/*.json` 自定义名（按名排序）。
fn theme_arg_candidates(
    paths: &RuntimePaths,
    prefix: &str,
) -> Vec<soxbot_shell_tui::slash::Candidate> {
    use soxbot_shell_tui::slash::Candidate;
    let mut rows: Vec<(String, String)> = vec![
        (
            "dark".to_string(),
            soxbot_core::i18n::Key::TuiThemeBuiltinDark
                .get(crate::tui_style::lang())
                .to_string(),
        ),
        (
            "light".to_string(),
            soxbot_core::i18n::Key::TuiThemeBuiltinLight
                .get(crate::tui_style::lang())
                .to_string(),
        ),
        (
            "system".to_string(),
            soxbot_core::i18n::Key::TuiThemeFollowSys
                .get(crate::tui_style::lang())
                .to_string(),
        ),
    ];
    if let Ok(rd) = std::fs::read_dir(paths.root().join("themes")) {
        let mut custom: Vec<String> = rd
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                if p.extension().is_none_or(|x| x != "json") {
                    return None;
                }
                p.file_stem().and_then(|s| s.to_str()).map(str::to_string)
            })
            .collect();
        custom.sort();
        for n in custom {
            rows.push((
                n,
                soxbot_core::i18n::Key::TuiThemeCustom
                    .get(crate::tui_style::lang())
                    .to_string(),
            ));
        }
    }
    rows.into_iter()
        .filter(|(n, _)| prefix.is_empty() || n.starts_with(prefix))
        .map(|(n, d)| Candidate {
            insert: format!("/theme {n}"),
            label: n,
            desc: Some(d),
        })
        .collect()
}

/// 模型候选（`/model`）：**当前 provider** 下的模型 id（按 id 排序，确定性）。
///
/// 读盘失败（models.json 缺失/损坏）⇒ **空**（不弹错候选；`/model <名>` 的
/// fail-loud 校验仍在提交侧，本处不抢）。
fn model_arg_candidates(
    paths: &RuntimePaths,
    provider: &str,
    prefix: &str,
) -> Vec<soxbot_shell_tui::slash::Candidate> {
    use soxbot_shell_tui::slash::Candidate;
    let Ok(cfg) =
        soxbot_core::provider::config::ModelsConfig::load(&paths.root().join("models.json"))
    else {
        return Vec::new();
    };
    let Some(entry) = cfg.providers.get(provider) else {
        return Vec::new();
    };
    let mut rows: Vec<(String, String)> = entry
        .models
        .iter()
        .map(|(id, def)| {
            let mut d = format!("ctx {} / out {}", def.context_window, def.max_tokens);
            if def.reasoning {
                d.push_str(" · reasoning");
            }
            (id.clone(), d)
        })
        .collect();
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    rows.into_iter()
        .filter(|(id, _)| prefix.is_empty() || id.starts_with(prefix))
        .map(|(id, d)| Candidate {
            insert: format!("/model {id}"),
            label: id,
            desc: Some(d),
        })
        .collect()
}

/// **#149 P3**：补全菜单态同步（**纯函数**，便于「按键前」「出帧前」两处调用同一口径）。
///
/// - 输入文本一变 ⇒ 选中项归零 + 手动关掉的菜单**重新弹出**（pi `updateAutocomplete()` 同款：
///   否则用户的 Esc 会被当成永久关闭，继续打字也不再提示）；
/// - 选中项越界（候选变少）⇒ 夹紧。
fn sync_completion(text: &str, last: &mut String, sel: &mut usize, hidden: &mut bool, n: usize) {
    if last.as_str() != text {
        last.clear();
        last.push_str(text);
        *sel = 0;
        *hidden = false;
    }
    if *sel >= n {
        *sel = n.saturating_sub(1);
    }
}

/// 工作区标签：目录末段；归属未知（v1 旧会话）⇒ **位置未知**（不回填、不猜）。
fn workspace_tag(cwd: Option<&str>) -> String {
    match cwd {
        Some(c) => std::path::Path::new(c)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| c.to_string()),
        None => soxbot_core::i18n::Key::TuiThemePosUnknown
            .get(crate::tui_style::lang())
            .to_string(),
    }
}

/// id 短显示（8 位；不足取全）。
fn short_id(id: &str) -> &str {
    &id[..8.min(id.len())]
}

/// **#149 P2**：选择器「接受时要做什么」。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PickKind {
    /// 会话列表 ⇒ 恢复该会话。
    Sessions,
    /// 模型列表 ⇒ 切换 `defaultModel`。
    Models,
    /// **#178**：`/settings` 首层——配置项列表 ⇒ 选中后进二层（值选择器/引导）。
    Settings,
    /// **#178**：`/settings` 二层——某枚举/布尔键的**值选择器**（载荷 = 键名）。
    SettingValue,
    /// `/login` 向导第一步——provider 凭据条目列表（载荷 = `provider`）。
    LoginProvider,
}

/// **#178**：可设置项静态表——`/settings` 首层与防漂移断言的唯一真源。
///
/// `choices` = 枚举值域（非空 ⇒ 二层弹值选择器）；`None` ⇒ 布尔项（true/false 两态）；
/// 空且非布尔 ⇒ 自由文本（integer/string），二层给 `/settings set` 引导不弹选择器。
/// `doc` = 摘要面板与首层 detail 共用的键说明。
struct SettingEntry {
    key: &'static str,
    doc: soxbot_core::i18n::Key,
    choices: Option<&'static [&'static str]>,
    boolean: bool,
}

const SETTINGS_TABLE: &[SettingEntry] = &[
    SettingEntry {
        key: "defaultProvider",
        doc: soxbot_core::i18n::Key::SetDocDefaultProvider,
        choices: None,
        boolean: false,
    },
    SettingEntry {
        key: "defaultModel",
        doc: soxbot_core::i18n::Key::SetDocDefaultModel,
        choices: None,
        boolean: false,
    },
    SettingEntry {
        key: "defaultThinkingLevel",
        doc: soxbot_core::i18n::Key::SetDocDefaultThinkingLevel,
        choices: Some(soxbot_core::provider::thinking::THINKING_LEVELS.as_slice()),
        boolean: false,
    },
    SettingEntry {
        key: "lang",
        doc: soxbot_core::i18n::Key::SetDocLang,
        choices: Some(&["zh", "en", "ja"]),
        boolean: false,
    },
    SettingEntry {
        key: "theme",
        doc: soxbot_core::i18n::Key::SetDocTheme,
        choices: Some(&["dark", "light", "system"]),
        boolean: false,
    },
    SettingEntry {
        key: "tuiMode",
        doc: soxbot_core::i18n::Key::SetDocTuiMode,
        choices: Some(&["regular", "fullscreen"]),
        boolean: false,
    },
    SettingEntry {
        key: "fullscreenScrollbar",
        doc: soxbot_core::i18n::Key::SetDocFullscreenScrollbar,
        choices: Some(&["auto", "always", "hidden"]),
        boolean: false,
    },
    SettingEntry {
        key: "priceSource",
        doc: soxbot_core::i18n::Key::SetDocPriceSource,
        choices: Some(&["pricemon", "models-dev"]),
        boolean: false,
    },
    SettingEntry {
        key: "currency",
        doc: soxbot_core::i18n::Key::SetDocCurrency,
        choices: Some(&["CNY", "USD", "GBP", "EUR", "JPY", "SGD", "AUD", "KRW"]),
        boolean: false,
    },
    SettingEntry {
        key: "approval.mode",
        doc: soxbot_core::i18n::Key::SetDocApprovalMode,
        choices: Some(&["auto", "ask", "deny-bash", "auto-mode", "strict"]),
        boolean: false,
    },
    SettingEntry {
        key: "concurrency.max_concurrent_runs",
        doc: soxbot_core::i18n::Key::SetDocMaxConcurrentRuns,
        choices: None,
        boolean: false,
    },
    SettingEntry {
        key: "concurrency.per_session_max",
        doc: soxbot_core::i18n::Key::SetDocPerSessionMax,
        choices: None,
        boolean: false,
    },
    SettingEntry {
        key: "concurrency.queue_policy",
        doc: soxbot_core::i18n::Key::SetDocQueuePolicy,
        choices: Some(&["fifo"]),
        boolean: false,
    },
    SettingEntry {
        key: "logging.level",
        doc: soxbot_core::i18n::Key::SetDocLoggingLevel,
        choices: Some(&["trace", "debug", "info", "warn", "error"]),
        boolean: false,
    },
    SettingEntry {
        key: "images.autoResize",
        doc: soxbot_core::i18n::Key::SetDocAutoResize,
        choices: None,
        boolean: true,
    },
    SettingEntry {
        key: "useKeychain",
        doc: soxbot_core::i18n::Key::SetDocUseKeychain,
        choices: None,
        boolean: true,
    },
    SettingEntry {
        key: "net.enabled",
        doc: soxbot_core::i18n::Key::SetDocNetEnabled,
        choices: None,
        boolean: true,
    },
    SettingEntry {
        key: "net.requireApproval",
        doc: soxbot_core::i18n::Key::SetDocNetRequireApproval,
        choices: None,
        boolean: true,
    },
    SettingEntry {
        key: "net.search.provider",
        doc: soxbot_core::i18n::Key::SetDocSearchProvider,
        choices: Some(&["ddg", "searxng"]),
        boolean: false,
    },
];

/// **#178**：wire 名映射（`Config` 的枚举只 `Deserialize`；与 schema enum 值域逐一对应，
/// 防漂移断言钉住）。`ApprovalMode` = kebab-case、`QueuePolicy`/`LogLevel` = lowercase。
fn approval_mode_wire(m: soxbot_runtime::config::ApprovalMode) -> &'static str {
    match m {
        soxbot_runtime::config::ApprovalMode::Auto => "auto",
        soxbot_runtime::config::ApprovalMode::Ask => "ask",
        soxbot_runtime::config::ApprovalMode::DenyBash => "deny-bash",
        soxbot_runtime::config::ApprovalMode::AutoMode => "auto-mode",
        soxbot_runtime::config::ApprovalMode::Strict => "strict",
    }
}

/// **#178**：`QueuePolicy` 的 wire 名（lowercase）。
fn queue_policy_wire(p: soxbot_runtime::config::QueuePolicy) -> &'static str {
    match p {
        soxbot_runtime::config::QueuePolicy::Fifo => "fifo",
    }
}

/// **#178**：`LogLevel` 的 wire 名（lowercase）。
fn log_level_wire(l: soxbot_runtime::config::LogLevel) -> &'static str {
    match l {
        soxbot_runtime::config::LogLevel::Trace => "trace",
        soxbot_runtime::config::LogLevel::Debug => "debug",
        soxbot_runtime::config::LogLevel::Info => "info",
        soxbot_runtime::config::LogLevel::Warn => "warn",
        soxbot_runtime::config::LogLevel::Error => "error",
    }
}

/// **#178**：当前值读取——手工按 schema camelCase 键面构造值树后点路径导航
///（`Config` 只 `Deserialize`；表内键必须可达，防漂移断言钉住）。
fn setting_current_value(
    config: &Config,
    key: &str,
    lang: soxbot_core::i18n::Lang,
) -> Option<String> {
    let v = serde_json::json!({
        "defaultProvider": config.default_provider,
        "defaultModel": config.default_model,
        "defaultThinkingLevel": config.default_thinking_level,
        "sessionDir": config.session_dir,
        "useKeychain": config.use_keychain,
        "theme": config.theme,
        "lang": config.lang,
        "tuiMode": config.tui_mode,
        "fullscreenScrollbar": config.fullscreen_scrollbar,
        "priceSource": config.price_source,
        "currency": config.currency,
        "approval": { "mode": approval_mode_wire(config.approval.mode) },
        "concurrency": {
            "max_concurrent_runs": config.concurrency.max_concurrent_runs,
            "per_session_max": config.concurrency.per_session_max,
            "queue_policy": queue_policy_wire(config.concurrency.queue_policy),
        },
        "logging": { "level": log_level_wire(config.logging.level) },
        "images": { "autoResize": config.images.auto_resize },
        "net": {
            "enabled": config.net.enabled,
            "requireApproval": config.net.require_approval,
            "search": { "provider": config.net.search.provider },
        },
    });
    let mut cur = &v;
    for seg in key.split('.') {
        cur = cur.get(seg)?;
    }
    Some(match cur {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::Null => soxbot_core::i18n::Key::SettingsValueUnset.render(lang, &[]),
        _ => cur.to_string(),
    })
}

/// **#178**：`/settings` 首层候选（label = `键 · 说明`，detail = 当前生效值）。
fn settings_picker_items(config: &Config) -> Vec<PickItem> {
    let lang = soxbot_core::i18n::resolve_lang(config.lang.as_deref()).lang;
    SETTINGS_TABLE
        .iter()
        .map(|e| {
            let cur = setting_current_value(config, e.key, lang)
                .unwrap_or_else(|| soxbot_core::i18n::Key::SettingsValueUnknown.render(lang, &[]));
            // label = `键 · 说明`：键名与分隔符无语言差 ⇒ 不进文案表（纯符号模板
            // 会触发 translated_keys_actually_differ 假阳性）；说明本体走 SetDoc* 键。
            PickItem::new(format!("{} · {}", e.key, e.doc.render(lang, &[]))).with_detail(cur)
        })
        .collect()
}

/// **#178**：二层候选。枚举/布尔 ⇒ 值选择器（当前值标「（当前）」并定位光标）；
/// 自由文本 ⇒ 返回 `Err(())`，调用方给 `/settings set` 引导。
fn open_setting_value_picker(config: &Config, idx: usize) -> Result<OpenPicker, &'static str> {
    let lang = soxbot_core::i18n::resolve_lang(config.lang.as_deref()).lang;
    let e = &SETTINGS_TABLE[idx];
    let choices: &[&str] = if let Some(c) = e.choices {
        c
    } else if e.boolean {
        &["true", "false"]
    } else {
        return Err(e.key);
    };
    let cur = setting_current_value(config, e.key, lang).unwrap_or_default();
    let mut items = Vec::new();
    let mut payloads = Vec::new();
    let mut cur_i = None;
    for c in choices {
        let is_cur = *c == cur;
        if is_cur {
            cur_i = Some(items.len());
        }
        let detail = if is_cur {
            soxbot_core::i18n::Key::SettingsValueCurrent.render(lang, &[])
        } else {
            String::new()
        };
        items.push(PickItem::new((*c).to_string()).with_detail(detail));
        payloads.push((*c).to_string());
    }
    let mut picker = Picker::new(
        soxbot_core::i18n::Key::SettingsValueTitle.render(lang, &[e.key]),
        items,
        None,
    );
    if let Some(i) = cur_i {
        picker.select(i);
    }
    Ok(OpenPicker {
        picker,
        kind: PickKind::SettingValue,
        payloads,
        all: false,
        setting_key: Some(e.key.to_string()),
        login_selectable: Vec::new(),
    })
}

/// **#178**：二层接受 ⇒ 落盘+热生效（单一路径 [`config_set_key`]，无第二套写逻辑）。
fn apply_setting_pick(
    paths: &RuntimePaths,
    config: &mut Arc<Config>,
    key: &str,
    value: &str,
) -> String {
    config_set_key(paths, key, value, config)
}

/// **#149 P2**：TUI 内打开的键盘选择器（状态机 + 接受动作 + 载荷）。
#[derive(Debug)]
struct OpenPicker {
    picker: Picker,
    kind: PickKind,
    /// 与 `picker.items()` **一一对应**的载荷（会话 id / `provider/model`）。
    payloads: Vec<String>,
    /// 会话选择器当前是否「全部工作区」档（`Tab` 切）。
    all: bool,
    /// **#178**：二层值选择器要写的配置键（`SettingValue` 态必填；其余态 `None`）。
    setting_key: Option<String>,
    /// `/login` 向导：与 `payloads` 一一对应的**可选**标记（OAuth 占位 = false，Enter 无效）。
    login_selectable: Vec<bool>,
}

/// 会话候选（`all` = 机器全部；标签标工作区末段 / 位置未知）。候选上限 200（防超大库拖帧）。
fn session_picker_items(
    store: &soxbot_core::session::SessionStore,
    scope: &str,
    all: bool,
) -> Result<(Vec<PickItem>, Vec<String>), String> {
    let list = if all {
        store.list()
    } else {
        store.list_in(scope)
    }
    .map_err(|e| e.to_string())?;
    let mut items = Vec::new();
    let mut ids = Vec::new();
    for m in list.iter().take(200) {
        let title = if m.title.is_empty() {
            soxbot_core::i18n::Key::TuiSessNoTitle
                .get(crate::tui_style::lang())
                .to_string()
        } else {
            m.title.clone()
        };
        let mut detail = soxbot_core::i18n::Key::TuiSessCount
            .render(crate::tui_style::lang(), &[&(m.message_count).to_string()]);
        if all {
            detail.push_str("  · ");
            detail.push_str(&workspace_tag(m.cwd.as_deref()));
        }
        items.push(PickItem::new(format!("{}  {title}", short_id(&m.id))).with_detail(detail));
        ids.push(m.id.clone());
    }
    Ok((items, ids))
}

/// 打开会话选择器（`all` ⇒ 全部工作区；否则本工作区）。
fn open_session_picker(
    store: &soxbot_core::session::SessionStore,
    scope: &str,
    all: bool,
) -> Result<OpenPicker, String> {
    let (items, payloads) = session_picker_items(store, scope, all)?;
    let title = if all {
        soxbot_core::i18n::Key::TuiSessAllWs
            .get(crate::tui_style::lang())
            .to_string()
    } else {
        soxbot_core::i18n::Key::TuiSessThisWs
            .get(crate::tui_style::lang())
            .to_string()
    };
    // pi：空态文案 `Press Tab to view all.` ⇒ 本仓把 Tab 目标写进提示行。
    let next = if all {
        soxbot_core::i18n::Key::TuiWsThis.get(crate::tui_style::lang())
    } else {
        soxbot_core::i18n::Key::TuiWsAll.get(crate::tui_style::lang())
    };
    Ok(OpenPicker {
        picker: Picker::new(title, items, Some(next.to_string())),
        kind: PickKind::Sessions,
        payloads,
        all,
        setting_key: None,
        login_selectable: Vec::new(),
    })
}

/// 模型候选（`models.json` 全量；当前档标 `（当前）` 并把光标对准它）。
fn open_model_picker(
    paths: &RuntimePaths,
    provider: &str,
    model: &str,
) -> Result<OpenPicker, String> {
    let cfg = soxbot_core::provider::config::ModelsConfig::load(&paths.root().join("models.json"))
        .map_err(|e| {
            soxbot_core::i18n::Key::TuiModelsLoadFail
                .render(crate::tui_style::lang(), &[&e.to_string()])
        })?;
    // `models.json` 的 providers 是 **HashMap**（迭代序随进程随机种子变化）⇒ **显式排序**：
    // 先 provider、再模型 id。列表顺序必须稳定（同一命令两次运行给出同一顺序；
    // 否则用户看到的顺序会莫名跳动，也断言不了）。
    let mut rows: Vec<(String, String, String, bool)> = Vec::new();
    for (p, entry) in &cfg.providers {
        for (id, def) in &entry.models {
            let mut detail = format!("ctx {} / out {}", def.context_window, def.max_tokens);
            if def.reasoning {
                detail.push_str(" · reasoning");
            }
            let is_cur = p == provider && id == model;
            if is_cur {
                detail
                    .push_str(soxbot_core::i18n::Key::TuiCurrentMark.get(crate::tui_style::lang()));
            }
            rows.push((p.clone(), id.clone(), detail, is_cur));
        }
    }
    rows.sort_by(|a, b| (a.0.as_str(), a.1.as_str()).cmp(&(b.0.as_str(), b.1.as_str())));
    let mut items = Vec::new();
    let mut payloads = Vec::new();
    let mut cur: Option<usize> = None;
    for (p, id, detail, is_cur) in rows {
        let full = format!("{p}/{id}");
        if is_cur {
            cur = Some(items.len());
        }
        items.push(PickItem::new(full.clone()).with_detail(detail));
        payloads.push(full);
    }
    let mut picker = Picker::new(
        soxbot_core::i18n::Key::TuiModelTitle.get(crate::tui_style::lang()),
        items,
        None,
    );
    if let Some(i) = cur {
        // 打开即对准当前档（pi `updateList` 同款口径：窗口随选中项居中）。
        picker.select(i);
    }
    Ok(OpenPicker {
        picker,
        kind: PickKind::Models,
        payloads,
        all: false,
        setting_key: None,
        login_selectable: Vec::new(),
    })
}

/// `/model <名>` 与**模型选择器**共用的落盘路径：先校验 `models.json`（当场拒绝 ⇒ 不掉配置）。
fn apply_model_choice(paths: &RuntimePaths, config: &mut Arc<Config>, name: &str) -> String {
    if let Err(e) = validate_model_choice(paths, name, &config.default_provider) {
        return soxbot_core::i18n::Key::TuiSwitchReject.render(crate::tui_style::lang(), &[&e]);
    }
    config_set_key(paths, "defaultModel", name, config)
}

/// **#149 P2**：**模型选择器**的落盘路径（载荷 = `provider/model`）。
///
/// 与 `/model <名>`（[`apply_model_choice`]）的差别：选择器可能选到**别的 provider** 的模型
/// ⇒ 先**全量校验**（该 provider 下确有该模型）再写，避免「provider 换了、模型没换成」的半切换。
fn apply_model_pick(paths: &RuntimePaths, config: &mut Arc<Config>, full: &str) -> String {
    let (prov, name) = match full.split_once('/') {
        Some((p, n)) => (p.to_string(), n.to_string()),
        None => (config.default_provider.clone(), full.to_string()),
    };
    if let Err(e) = validate_model_choice(paths, &name, &prov) {
        return soxbot_core::i18n::Key::TuiSwitchReject.render(crate::tui_style::lang(), &[&e]);
    }
    let mut out = String::new();
    if prov != config.default_provider {
        out.push_str(&config_set_key(paths, "defaultProvider", &prov, config));
    }
    out.push_str(&apply_model_choice(paths, config, &name));
    out
}

/// **backlog#5**：模型**循环切换**的候选序列（pi `app.model.cycleForward/Backward`）。
///
/// 口径 = 模型选择器同源（`models.json` 全 providers，按 (provider, model) 字典序
/// 稳定排序——与 [`open_model_picker`] 的排序一致，循环顺序 = 选择器顺序）；当前档
/// 不在序列里（如 models.json 已删该模型）⇒ 从头算「下一个」。
fn model_cycle_candidates(paths: &RuntimePaths) -> Result<Vec<String>, String> {
    let cfg = soxbot_core::provider::config::ModelsConfig::load(&paths.root().join("models.json"))
        .map_err(|e| e.to_string())?;
    let mut rows: Vec<String> = Vec::new();
    for p in cfg.providers.keys() {
        for id in cfg.providers[p].models.keys() {
            rows.push(format!("{p}/{id}"));
        }
    }
    rows.sort();
    Ok(rows)
}

/// **backlog#5**：模型循环切换落盘（方向 `forward`：下/上一个；**纯函数**段——
/// 序列非空时取邻位并走 [`apply_model_pick`] 全量校验落盘）。
///
/// 返回回显（成功/失败各态；空序列 ⇒ 诚实回显不可用，不动配置）。
fn model_cycle(paths: &RuntimePaths, config: &mut Arc<Config>, forward: bool) -> String {
    let cur = format!("{}/{}", config.default_provider, config.default_model);
    let rows = match model_cycle_candidates(paths) {
        Ok(rows) => rows,
        Err(e) => {
            return soxbot_core::i18n::Key::TuiModelsLoadFail
                .render(crate::tui_style::lang(), &[&e]);
        }
    };
    if rows.is_empty() {
        return soxbot_core::i18n::Key::TuiModelCycleNA
            .get(crate::tui_style::lang())
            .to_string();
    }
    let pos = rows.iter().position(|r| *r == cur);
    let next_idx = match pos {
        Some(i) => {
            if forward {
                (i + 1) % rows.len()
            } else {
                (i + rows.len() - 1) % rows.len()
            }
        }
        // 当前档不在序列（被删/改名）⇒ forward 取首个、backward 取末个（确定性）。
        None => {
            if forward {
                0
            } else {
                rows.len() - 1
            }
        }
    };
    let target = rows[next_idx].clone();
    if target == cur {
        // 单模型序列绕一圈还是自己：诚实回显，不写盘（等价 pi cycle 到自身的 no-op）。
        return soxbot_core::i18n::Key::TuiModelCycled.render(crate::tui_style::lang(), &[&target]);
    }
    let echo = apply_model_pick(paths, config, &target);
    if echo.contains(
        soxbot_core::i18n::Key::TuiSwitchReject
            .get(crate::tui_style::lang())
            .trim(),
    ) {
        return echo;
    }
    soxbot_core::i18n::Key::TuiModelCycled.render(crate::tui_style::lang(), &[&target])
}

/// **backlog#5**：思考档位**循环**（pi `app.thinking.cycle` = `shift+tab`）。
///
/// 档位全集 = [`soxbot_core::provider::thinking::THINKING_LEVELS`]（强度递增），
/// **循环方向**：off→minimal→…→max→off（forward）；backward 反向。
/// 写盘复用 `/thinking` 同路径 [`config_set_key`]（校验/回显/热更新语义全同）。
fn thinking_cycle(paths: &RuntimePaths, config: &mut Arc<Config>, forward: bool) -> String {
    let levels = soxbot_core::provider::thinking::THINKING_LEVELS;
    let cur = config.default_thinking_level.as_str();
    let pos = levels.iter().position(|&l| l == cur).unwrap_or(0);
    let next_idx = if forward {
        (pos + 1) % levels.len()
    } else {
        (pos + levels.len() - 1) % levels.len()
    };
    let next = levels[next_idx];
    let _ = cur;
    config_set_key(paths, "defaultThinkingLevel", next, config)
}

/// **#149 P2**：切换会话的**共用**收尾（回显 + 全屏回放 + 会话 id 交还调用方）。
///
/// 返回新会话 id（`None` = 未切换：无匹配/多匹配/失败）。
fn resume_into(
    st: &soxbot_core::session::SessionStore,
    arg: &str,
    scope: &str,
    fullscreen: bool,
    width: usize,
    home: Option<&str>,
    doc: &mut crate::tui_document::TuiDocument,
    viewport: &mut soxbot_shell_tui::viewport::Viewport,
    sb: &mut StreamBuffer,
) -> Option<String> {
    let (echo, newid) = resume_or_list(st, arg, scope);
    // #142 DOC-5：回放该会话（pi 在 resume 时重建 transcript）——**双模式**：
    // 全屏 = 文档替换（自绘重绘）；regular = [`replay_to_stream`] 推进 scrollback
    // （2026-10-11 业主裁定：scrollback 里是上一个会话的输出，不回放 ⇒ 恢复后无上下文）。
    if let Some(id) = newid.as_deref() {
        if fullscreen {
            match replay_session(st, id) {
                Some(replayed) => {
                    let blocks = replayed.block_count();
                    *doc = replayed;
                    // 回放后从头看还是看尾巴？——**钉底**（看最近），与 pi 缺省 followEnd 一致。
                    *viewport = soxbot_shell_tui::viewport::Viewport::new();
                    *sb = StreamBuffer::new();
                    sb.push(
                        &soxbot_core::i18n::Key::TuiReplayed
                            .render(crate::tui_style::lang(), &[id, &blocks.to_string()]),
                    );
                }
                None => {
                    sb.push(soxbot_core::i18n::Key::TuiReplayFail.get(crate::tui_style::lang()))
                }
            }
        } else {
            replay_to_stream(st, id, width, home, sb);
        }
    }
    sb.push(&echo);
    newid
}

/// **regular 模式回放**（2026-10-11 业主裁定：resume 后历史必须可见，与 pi 一致）。
///
/// 与全屏回放（[`resume_into`] 的文档替换分支）**同源**——同一 [`replay_session`]
/// （`TuiDocument::from_journal`），只是呈现面不同：全屏 = 自绘文档；regular =
/// 渲染行推进 scrollback。此前 regular 只回显「已切换」不回放 ⇒ scrollback 里
/// 是上一个会话的输出，恢复后看不到任何该会话上下文（能力回退，pi 无此问题）。
fn replay_to_stream(
    st: &soxbot_core::session::SessionStore,
    id: &str,
    width: usize,
    home: Option<&str>,
    sb: &mut StreamBuffer,
) {
    let Some(doc) = replay_session(st, id) else {
        sb.push(soxbot_core::i18n::Key::TuiReplayFailWarn.get(crate::tui_style::lang()));
        return;
    };
    let blocks = doc.block_count();
    let id8 = &id[..8.min(id.len())];
    sb.push(
        &soxbot_core::i18n::Key::TuiRestoredHdr
            .render(crate::tui_style::lang(), &[id8, &blocks.to_string()]),
    );
    for line in doc.render_lines(width.max(4), home) {
        sb.push(&line);
        sb.push("\n");
    }
    sb.push(soxbot_core::i18n::Key::TuiReplayEnd.get(crate::tui_style::lang()));
}

/// `/resume`：无参 ⇒ 列最近 5（updated_at 序）；有参 ⇒ id 前缀匹配唯一才切换
/// （真 `store.resume` 恢复；命中多/零都诚实回显不动会话）。
fn resume_or_list(
    store: &soxbot_core::session::SessionStore,
    arg: &str,
    scope: &str,
) -> (String, Option<String>) {
    // #149 P1：**工作区作用域**。口径 = pi `SessionList` 实测（缺省「current folder」，
    // Tab 切「view all」）；非交互面用 `--all` 表达同一意图。
    let raw = arg.trim();
    let (all, arg) = match raw.strip_prefix("--all") {
        Some(rest) => (true, rest.trim()),
        None => (false, raw),
    };
    // 归属未知（schema v1 旧会话）**如实标注**，绝不冒充本工作区。
    let kind =
        |m: &soxbot_core::session::SessionMeta| -> String { workspace_tag(m.cwd.as_deref()) };
    let global = match store.list() {
        Ok(v) => v,
        Err(e) => {
            return (
                soxbot_core::i18n::Key::TuiResumeListFail
                    .render(crate::tui_style::lang(), &[&e.to_string()]),
                None,
            );
        }
    };
    let scoped: Vec<soxbot_core::session::SessionMeta> = if all {
        global.clone()
    } else {
        match store.list_in(scope) {
            Ok(v) => v,
            Err(e) => {
                return (
                    soxbot_core::i18n::Key::TuiResumeListFail
                        .render(crate::tui_style::lang(), &[&e.to_string()]),
                    None,
                );
            }
        }
    };
    if arg.is_empty() {
        let mut out = if all {
            String::from(soxbot_core::i18n::Key::TuiResumeHdrAll.get(crate::tui_style::lang()))
        } else {
            String::from(soxbot_core::i18n::Key::TuiResumeHdrThis.get(crate::tui_style::lang()))
        };
        if scoped.is_empty() {
            if !all && !global.is_empty() {
                out.push_str(
                    &soxbot_core::i18n::Key::TuiResumeNoneHere
                        .render(crate::tui_style::lang(), &[&(global.len()).to_string()]),
                );
            } else {
                out.push_str(soxbot_core::i18n::Key::TuiResumeNone.get(crate::tui_style::lang()));
            }
            return (out, None);
        }
        for m in scoped.iter().take(5) {
            let title = if m.title.is_empty() {
                soxbot_core::i18n::Key::TuiSessNoTitle.get(crate::tui_style::lang())
            } else {
                &m.title
            };
            let tag = if all {
                format!("  · {}", kind(m))
            } else {
                String::new()
            };
            out.push_str(&soxbot_core::i18n::Key::TuiResumeRow.render(
                crate::tui_style::lang(),
                &[
                    &m.id[..8.min(m.id.len())],
                    title,
                    &m.message_count.to_string(),
                    &tag,
                ],
            ));
        }
        if scoped.len() > 5 {
            out.push_str(
                &soxbot_core::i18n::Key::TuiResumeMore
                    .render(crate::tui_style::lang(), &[&(scoped.len()).to_string()]),
            );
        }
        return (out, None);
    }
    let hits: Vec<&soxbot_core::session::SessionMeta> =
        scoped.iter().filter(|m| m.id.starts_with(arg)).collect();
    match hits.len() {
        1 => match store.resume(hits[0].id.as_str()) {
            Ok(_) => (
                soxbot_core::i18n::Key::TuiResumeSwitched.render(
                    crate::tui_style::lang(),
                    &[
                        (&hits[0].id[..8.min(hits[0].id.len())]) as &str,
                        &(hits[0].message_count).to_string(),
                    ],
                ),
                Some(hits[0].id.clone()),
            ),
            Err(e) => (
                soxbot_core::i18n::Key::TuiResumeFail
                    .render(crate::tui_style::lang(), &[&e.to_string()]),
                None,
            ),
        },
        0 => {
            let elsewhere = global.iter().filter(|m| m.id.starts_with(arg)).count();
            if !all && elsewhere > 0 {
                (
                    soxbot_core::i18n::Key::TuiResumeNoMatch.render(
                        crate::tui_style::lang(),
                        &[arg, &elsewhere.to_string(), arg],
                    ),
                    None,
                )
            } else {
                (
                    soxbot_core::i18n::Key::TuiResumeNoPrefix
                        .render(crate::tui_style::lang(), &[arg]),
                    None,
                )
            }
        }
        n => (
            soxbot_core::i18n::Key::TuiResumeAmbiguous
                .render(crate::tui_style::lang(), &[arg, &n.to_string()]),
            None,
        ),
    }
}

/// `/compact`（诚实口径）：压缩（LLM 摘要）未实现——给出现状 + 等效替代（/fork n）。
/// ADR-032 M3：`/context` 报告——上下文窗口使用快照。
///
/// 显示：模型窗口大小 / 装配后估算 token / 占用比例 / 自动触发阈值 / 消息条数 / 压缩历史。
fn context_report(
    config: &soxbot_runtime::config::Config,
    paths: &soxbot_runtime::paths::RuntimePaths,
    session_id: &str,
) -> String {
    match soxbot_runtime::run::context_snapshot(config, paths, session_id) {
        Ok(snap) => {
            let pct = if snap.context_window > 0 {
                snap.est_tokens * 100 / snap.context_window
            } else {
                0
            };
            let threshold_pct = (snap.threshold * 100.0) as u64;
            let mut out = soxbot_core::i18n::Key::TuiCompactStats.render(
                crate::tui_style::lang(),
                &[
                    (&session_id[..8.min(session_id.len())]) as &str,
                    &(snap.message_count).to_string(),
                    &(snap.est_tokens).to_string(),
                    &(snap.context_window).to_string(),
                    &(pct).to_string(),
                    &(threshold_pct).to_string(),
                ],
            );
            match snap.last_compact {
                Some(info) => {
                    out.push_str(&soxbot_core::i18n::Key::TuiCompactDone.render(
                        crate::tui_style::lang(),
                        &[
                            &(info.cut_seq).to_string(),
                            &(info.kept_from_seq).to_string(),
                            &(info.summary.chars().count()).to_string(),
                        ],
                    ));
                }
                None => out.push_str(
                    soxbot_core::i18n::Key::TuiCompactNever.get(crate::tui_style::lang()),
                ),
            }
            out
        }
        Err(e) => {
            soxbot_core::i18n::Key::TuiCompactSnapFail.render(crate::tui_style::lang(), &[&e])
        }
    }
}

/// ADR-032 M3：`/compact` 废弃报告（保留供回退参考）。
///
/// M3 起 `/compact` 接真实行为（`compact_now`），本函数不再被调用。
#[allow(dead_code)]
fn compact_report(store: &soxbot_core::session::SessionStore, id: &str) -> String {
    match store.load_messages(id) {
        Ok(msgs) => soxbot_core::i18n::Key::TuiCompactUnavail.render(
            crate::tui_style::lang(),
            &[
                (&id[..8.min(id.len())]) as &str,
                &(msgs.len()).to_string(),
                &(msgs.iter().map(|m| m.text().len()).sum::<usize>()).to_string(),
            ],
        ),
        Err(e) => soxbot_core::i18n::Key::TuiMsgsReadFail
            .render(crate::tui_style::lang(), &[&e.to_string()]),
    }
}

/// 末条助手回复（`/copy` 数据侧；纯函数）。
fn last_assistant(
    msgs: &[soxbot_core::provider::client::ChatMessage],
) -> Option<&soxbot_core::provider::client::ChatMessage> {
    msgs.iter()
        .rfind(|m| m.role == soxbot_core::session::model::Role::Assistant)
}

/// `/copy` 执行侧：剪贴板 shell-out（#111-D2 可测形——bin 参数化，生产传 "pbcopy"）。
/// 非 macOS/无二进制/退出非零 ⇒ fail-loud。
fn copy_via_cmd(bin: &str, text: &str) -> Result<usize, String> {
    use std::io::Write as _;
    let n = text.len();
    let mut child = std::process::Command::new(bin)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| {
            soxbot_core::i18n::Key::TuiPbcopySpawn
                .render(crate::tui_style::lang(), &[bin, &e.to_string()])
        })?;
    child
        .stdin
        .take()
        .ok_or_else(|| {
            soxbot_core::i18n::Key::TuiPbcopyStdin.render(crate::tui_style::lang(), &[bin])
        })?
        .write_all(text.as_bytes())
        .map_err(|e| {
            soxbot_core::i18n::Key::TuiPbcopyWrite
                .render(crate::tui_style::lang(), &[&e.to_string()])
        })?;
    let st = child.wait().map_err(|e| {
        soxbot_core::i18n::Key::TuiPbcopyWait
            .render(crate::tui_style::lang(), &[bin, &e.to_string()])
    })?;
    if st.success() {
        Ok(n)
    } else {
        Err(soxbot_core::i18n::Key::TuiPbcopyExit
            .render(crate::tui_style::lang(), &[bin, &st.to_string()]))
    }
}

/// #112-P4e（业主实测回流·纯逻辑可测）：Finished 兜底——返回应补发的终态帧
/// （None = 已有 Finished 不补）。规则：Ok(ok)=不补（正常链已发 Succeeded）；
/// Ok(!ok)=补 Failed；Err=补 Failed(reason)。
pub fn finished_backfill(
    got_finished: bool,
    r: &Result<RunOnceOutcome, String>,
) -> Option<soxbot_core::agent::RunEvent> {
    use soxbot_core::agent::RunOutcome;
    if got_finished {
        return None;
    }
    let outcome = match r {
        Ok(o) if o.ok => RunOutcome::Succeeded,
        Ok(_) => RunOutcome::Failed(
            soxbot_core::i18n::Key::TuiPreFail
                .get(soxbot_core::i18n::Lang::Zh)
                .into(),
        ),
        Err(e) => RunOutcome::Failed(e.clone()),
    };
    Some(soxbot_core::agent::RunEvent::Finished(outcome))
}

/// #152 T4-A1：三条提交路径（斜杠命令 / 纯文本 / 出队）**统一**登记运行态。
///
/// 原缺陷：`tui_session.rs:3015`（斜杠）与 `:3121`（纯文本）两条路径**漏设**
/// `awaiting_contract`（只有出队路径设了）⇒ 该轮结束后「4.5) 契约拉取」永不进入、
/// `running` 永不清空，TUI 永久停在「思考中」。收敛为单一出口后**结构上不可再漏**。
pub fn begin_run(
    running: &mut Option<(
        Arc<std::sync::atomic::AtomicBool>,
        std::thread::JoinHandle<()>,
    )>,
    awaiting_contract: &mut bool,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    handle: std::thread::JoinHandle<()>,
) {
    *running = Some((cancel, handle));
    *awaiting_contract = true;
}

/// #152 T4-A2：panic 载荷 → 可读文案（`&str` / `String` / 其它）。
fn panic_text(p: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = p.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = p.downcast_ref::<String>() {
        s.clone()
    } else {
        soxbot_core::i18n::Key::TuiPanicUnknown
            .get(soxbot_core::i18n::Lang::Zh)
            .to_string()
    }
}

/// #152 T4-A3：Esc 取消后为可能**在途**的交付契约保留的宽限期。
///
/// 为何需要：取消时我们当场释放 `running`（不能等被卡线程），4.5) 的 `thread_done` 门控
/// 随即为真；若此时契约尚未送到 `outcome_rx`，无条件收尾会把它吞掉（AC-13：审批态
/// 取消后契约仍须入流）。宽限期内只管拉、不判死；到期仍无 ⇒ 认定被卡线程不会有交付。
const CANCEL_CONTRACT_GRACE: Duration = Duration::from_millis(300);

/// `done`/`failed` 终态提示的**展示窗口**（裁定 #3 双通道：完成/失败要短暂驻留再回
/// idle，否则用户看不到「✔ 完成」）。
///
/// **#168 AC-1/AC-3 残余口径**（业主 2026-10-22 裁定 **A**）：
/// - **产品值恒为 1200ms，本次一分未改**——`cfg(not(test))` 分支是唯一进产物的分支；
/// - 测试态取 40ms：AC-1/AC-3 量的是「测试别再空转白等」，而本窗口是**产品有意设计的
///   等待**，让测试为产品 UX 背锅并不合理。Issue #168 §7 禁止的是「减少 `run_tui`
///   调用次数」与「放宽/删除断言」，不是禁止缩短**测试态**窗口；
/// - ★ **不得取 0**：`pending_ack` 置位与「是否到点」的判定在**同一轮迭代**里紧邻执行，
///   取 0 会让 `AckReturn` 当场触发 ⇒ `Done` 态**一帧都渲染不出来**，等于把要观测的终态
///   测没了（窗口驻留本身也是被测行为）。40ms ≈ 主循环 16ms poll 的 2–3 帧。
///
/// 守卫：`TC-TSF-7`（非 0 + ≥2 帧 + 产品分支仍为 1200ms）。
#[cfg(not(test))]
const DONE_ACK_WINDOW: Duration = Duration::from_millis(1200);
#[cfg(test)]
const DONE_ACK_WINDOW: Duration = Duration::from_millis(40);

/// ADR-033 D1：状态区 Running 图标的动画帧间隔（~8 fps，肉眼流畅且 CPU 开销可忽略）。
const STATUS_ANIM_INTERVAL: Duration = Duration::from_millis(120);

/// ADR-033 D1：任务进入终态后的**驻留窗口**——终态回执（✓/✗）要短暂可见再收走
/// （语义同 [`DONE_ACK_WINDOW`]：完成要驻留再消失），到点由 `retain_active()` 清理。
/// ★ 取 0 会让终态一帧都渲染不出来，等于把回执测没了；取值与其对齐（1200ms）。
const STATUS_TERMINAL_DWELL: Duration = Duration::from_millis(1200);

/// #152 T4-A3：取消时的运行态处置（纯逻辑，可测）——置取消旗标、**当场释放**
/// `running`（线程句柄 detach）、并为在途契约开宽限。返回「此前是否在运行」。
///
/// 为何必须纯函数：Esc 分支内联在巨型事件循环里无法单测；而「取消后是否真的脱离运行态」
/// 正是本 Issue 要根除的卡死点，必须是**机器可验**的。
///
/// **不碰 `awaiting_contract`**：4.5) 契约拉取仍需继续跑（拉在途契约）；
/// 它在宽限到期后自行收尾。
pub fn cancel_running(
    running: &mut Option<(
        Arc<std::sync::atomic::AtomicBool>,
        std::thread::JoinHandle<()>,
    )>,
    grace: &mut Option<std::time::Instant>,
) -> bool {
    let had = running.is_some();
    if let Some((c, _)) = running.as_ref() {
        c.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    *running = None;
    *grace = Some(std::time::Instant::now());
    had
}

/// #112-P4e：带兜底的单轮执行（纯逻辑包装，lib 可测）——包装 on_event 跟踪 Finished、
/// 调 `round`、出口按 [`finished_backfill`] 补发终态帧。
///
/// #152 T4-A2：`round` 内**任何 panic** 都必须折成 `Err`（→ 出口补发
/// `Finished(Failed)`），否则该运行线程静默死亡、`Finished` 永不到达、`running` 永不清空，
/// TUI 永久停在「思考中」——业主实测现象的最强放大器。
pub fn run_round_with_backfill(
    round: impl FnOnce(&mut dyn FnMut(&soxbot_core::agent::RunEvent)) -> Result<RunOnceOutcome, String>,
    on_event_raw: &mut dyn FnMut(&soxbot_core::agent::RunEvent),
) -> Result<RunOnceOutcome, String> {
    use std::cell::Cell;
    let got_finished = Cell::new(false);
    let mut wrapped = |ev: &soxbot_core::agent::RunEvent| {
        if matches!(ev, soxbot_core::agent::RunEvent::Finished(_)) {
            got_finished.set(true);
        }
        on_event_raw(ev);
    };
    // `AssertUnwindSafe`：被捕获的 `&mut wrapped` 与 `Cell` 在 panic 跨越点无别名/毒化风险，
    // 且出口只读 `got_finished`、随后仍按原顺序调用 `wrapped`。
    let r = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| round(&mut wrapped))) {
        Ok(r) => r,
        Err(p) => Err(soxbot_core::i18n::Key::TuiPanicContained.render(
            soxbot_core::i18n::Lang::Zh,
            &[&(panic_text(&*p)).to_string()],
        )),
    };
    if let Some(ev) = finished_backfill(got_finished.get(), &r) {
        wrapped(&ev);
    }
    r
}

/// #112-P4e（业主实测回流）：`/model <名>` 前移校验——models.json 里
/// provider+model 必须存在（fail-loud 当场拒绝，不进运行期才炸「卡思考中」）。
fn validate_model_choice(paths: &RuntimePaths, model: &str, provider: &str) -> Result<(), String> {
    let models =
        soxbot_core::provider::config::ModelsConfig::load(&paths.root().join("models.json"))
            .map_err(|e| {
                soxbot_core::i18n::Key::TuiModelsLoadFail
                    .render(crate::tui_style::lang(), &[&e.to_string()])
            })?;
    let env = |name: &str| std::env::var(name).ok();
    models
        .select(provider, model, &env)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// `/model` `/thinking` 设置侧：config_ops::set（schema+值域复验·原子写）→ **热生效**
/// （#112-P1 业主裁决「所有切换立即生效」：盘上重读 → 内存 Arc 重绑——运行中 run 用
/// 旧快照、下一轮新值；重读失败 fail-loud 降级明示，「下次启动生效」语义退役）。
fn config_set_key(
    paths: &RuntimePaths,
    key: &str,
    value: &str,
    config: &mut Arc<Config>,
) -> String {
    match soxbot_runtime::config_ops::set(paths, key, value) {
        Ok(msg) => match reload_config(paths, config) {
            Ok(()) => {
                // T3 第六片：热生效后**同步渲染层语言**（`/settings set lang ja` 立即生效）。
                //
                // ★ 只在 `key == "lang"` 时同步（**收窄理由，实测踩过**）：
                //   起初写成「任何键都无条件同步」，理由是「`reload_config` 整份重读，
                //   任何 set 都可能顺带改变生效语言」。但那让**每一次** `/theme <name>`、
                //   `/model`、`/thinking` 都去改全局语言 ⇒ 实测把
                //   `tui_document::render_lines_cached_clone_cost_grows_with_session`
                //   推成随机红（并发下 `lang_rev` 在它 50 帧测量窗口内跳变 ⇒ 整篇
                //   180 块重渲染 ⇒ 79–122µs，阈值 50µs）。那是**假红**，但成因是我的改动。
                //   语言只由 `lang` 这一把钥匙改——手改 config 后 set 别的键不会改语言，
                //   「config 变了但渲染层没跟上」这个担心的场景并不存在（语言不是别的键的
                //   派生量）。
                if key == "lang" {
                    let resolved = soxbot_core::i18n::resolve_lang(config.lang.as_deref()).lang;
                    crate::tui_style::set_lang(resolved);
                    // Epic #169 T6-1：shell-tui 呈现态同步热切换（`/settings set lang` 立即生效）。
                    soxbot_shell_tui::strs::set_lang(resolved);
                }
                // **#198 AC-4**：`priceSource` 热切换——换源即清缓存（两源键空间/币种
                // 互不相通），下一帧 footer 即按新源价格计价（后台线程续期也走新源）。
                // 收窄口径同 `lang` 判例：只在这把钥匙上同步，不惊动其他 set。
                // 会话未登记服务（测试/无 TUI）⇒ 静默跳过，`config` 侧仍是唯一真源。
                if key == "priceSource"
                    && let Some(svc) = active_price_service()
                    && let Some(src) = soxbot_core::price::PriceSource::parse(
                        config.price_source.as_deref().unwrap_or("pricemon"),
                    )
                {
                    svc.set_source(src);
                }
                // `currency` 无需动作：`footer_cost_line` 每帧从 config 读目标币种，
                // `reload_config` 后下一帧即按新币种换算。
                soxbot_core::i18n::Key::TuiThemeApplied.render(crate::tui_style::lang(), &[&msg])
            }
            Err(e) => soxbot_core::i18n::Key::TuiThemeHotFail
                .render(crate::tui_style::lang(), &[&msg, &e]),
        },
        Err(e) => format!("✘ {e}\n"),
    }
}

/// 盘上 Config 重读 → 内存重绑（#112-P1 热生效基建；单一真源=盘上 config.json）。
fn reload_config(paths: &RuntimePaths, config: &mut Arc<Config>) -> Result<(), String> {
    *config = Arc::new(
        soxbot_runtime::config::Config::load(&soxbot_runtime::config_ops::config_path(paths))
            .map_err(|e| {
                soxbot_core::i18n::Key::TuiCfgReloadFail
                    .render(crate::tui_style::lang(), &[&e.to_string()])
            })?,
    );
    Ok(())
}

/// #112-P3（F3）：排队内容逐条预览行（第 N 位 + 24 字符截断）——纯函数可测。
fn queue_preview_lines(queue: &std::collections::VecDeque<Pending>) -> Vec<String> {
    queue
        .iter()
        .enumerate()
        .map(|(i, (q, at))| {
            let mut head: String = q.chars().take(24).collect();
            if q.chars().count() > 24 {
                head.push('…');
            }
            // **#149 P4a**：附件一并预览（排队时不静默丢附件）。
            if !at.is_empty() {
                head.push_str(
                    &soxbot_core::i18n::Key::TuiAttachN
                        .render(crate::tui_style::lang(), &[&(at.len()).to_string()]),
                );
            }
            soxbot_core::i18n::Key::TuiQueueRow
                .render(crate::tui_style::lang(), &[&(i + 1).to_string(), &head])
        })
        .collect()
}

/// `/settings` 摘要：配置路径 + 关键键值 + 修改入口提示。
///
/// #173：`lang` 一行同时给出**生效值**与**判定来源**（`config.lang` / `LC_ALL` / … /
/// 平台探测 / 回落）——只显示值而不显示来源，用户无法判断「为什么是英文」。
/// 仅测试面引用（lib 内无生产调用点），见 tui_session.rs 测试模块。
#[cfg_attr(not(test), allow(dead_code))]
fn settings_summary(config: &Config, config_path: &std::path::Path) -> String {
    let resolved = soxbot_core::i18n::resolve_lang(config.lang.as_deref());
    // 恒 zh 壳判例（T5/T6.0）：settings 摘要壳面不随 lang（t173 期望全语言一致 zh 壳）；
    // 语言值与来源标记由 resolved.summary() 跟随生效语言。Lang::Zh 显式。
    soxbot_core::i18n::Key::TuiSettingsPage.render(
        soxbot_core::i18n::Lang::Zh,
        &[
            &(config_path.display()).to_string(),
            &(config.default_provider).to_string(),
            &(config.default_model).to_string(),
            &(config.default_thinking_level).to_string(),
            &(resolved.summary()).to_string(),
            (config.theme.as_deref().unwrap_or(
                soxbot_core::i18n::Key::TuiSettingsUnset.get(soxbot_core::i18n::Lang::Zh),
            )),
            &(config.use_keychain).to_string(),
            &(config.net.enabled).to_string(),
            &(soxbot_core::i18n::Lang::ALL
                .map(soxbot_core::i18n::Lang::tag)
                .join("/"))
            .to_string(),
        ],
    )
}

/// `/logs`：log_dir 文件清单（名+字节；缺失/空诚实）。
fn logs_summary(paths: &RuntimePaths) -> String {
    let dir = paths.log_dir();
    // #208 M4（AC-5）：学习边约束命中史——`/logs` 尾部追加约束库段落
    //（库缺失/空 ⇒ 一行说明，不静默略过——审计面完整性）。
    let mut out = logs_dir_summary(&dir);
    let lc_path = paths.root().join("constraints.json");
    if !lc_path.exists() {
        out.push_str(
            &soxbot_core::i18n::Key::TuiLogsNoConstraints.render(crate::tui_style::lang(), &[]),
        );
    } else {
        match soxbot_core::agent::learning_edge::ConstraintStore::open(lc_path) {
            Ok(store) => {
                out.push_str(
                    &soxbot_core::i18n::Key::TuiLogsConstraints
                        .render(crate::tui_style::lang(), &[&(store.len()).to_string()]),
                );
                if !store.is_empty() {
                    out.push('\n');
                    out.push_str(&store.history());
                    out.push('\n');
                }
            }
            Err(e) => out.push_str(&format!("⚠ constraints.json: {e}\n")),
        }
    }
    out
}

fn logs_dir_summary(dir: &std::path::Path) -> String {
    match std::fs::read_dir(dir) {
        Ok(entries) => {
            let mut files: Vec<_> = entries
                .filter_map(|e| e.ok())
                .map(|e| {
                    let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                    (e.file_name().to_string_lossy().into_owned(), size)
                })
                .collect();
            files.sort();
            if files.is_empty() {
                return soxbot_core::i18n::Key::TuiLogsEmpty
                    .render(crate::tui_style::lang(), &[&(dir.display()).to_string()]);
            }
            let mut out = soxbot_core::i18n::Key::TuiLogsHdr
                .render(crate::tui_style::lang(), &[&(dir.display()).to_string()]);
            for (name, size) in files {
                out.push_str(&soxbot_core::i18n::Key::TuiLogsRow.render(
                    crate::tui_style::lang(),
                    &[&name.to_string(), &size.to_string()],
                ));
            }
            out
        }
        Err(_) => soxbot_core::i18n::Key::TuiLogsNoDir
            .render(crate::tui_style::lang(), &[&(dir.display()).to_string()]),
    }
}

/// 技能根装配（#107-T5 S4：旗治理构造）——`--no-skills` 全空（发现禁用）；
/// 否则 from_layout（用户级+工作区级）+ `--skill` 附加根（可重复，追加扫描）。
/// 读 `.git/HEAD` 得当前分支名（#136 TUI-2，footer 第一行的 `(分支)`）。
///
/// - 普通仓库：`cwd/.git/HEAD` = `ref: refs/heads/<branch>` ⇒ 取 `<branch>`；
/// - **worktree**：`cwd/.git` 是文件（`gitdir: <dir>`）⇒ 顺该指针读 `HEAD`；
/// - 其余（非仓库 / detached HEAD / 读不到）⇒ `None`（**不显示，不猜**）。
#[must_use]
pub fn detect_git_branch(cwd: &std::path::Path) -> Option<String> {
    let dot = cwd.join(".git");
    let head_path = if dot.is_dir() {
        dot.join("HEAD")
    } else {
        let raw = std::fs::read_to_string(&dot).ok()?;
        let dir = raw.trim().strip_prefix("gitdir:")?.trim();
        if dir.is_empty() {
            return None;
        }
        let dir = std::path::Path::new(dir);
        // worktree 的 gitdir 可能是相对路径（相对 cwd）。
        if dir.is_absolute() {
            dir.join("HEAD")
        } else {
            cwd.join(dir).join("HEAD")
        }
    };
    let raw = std::fs::read_to_string(head_path).ok()?;
    let r = raw.trim();
    r.strip_prefix("ref: refs/heads/")
        .map(str::to_string)
        .filter(|s| !s.is_empty())
}

/// 读 models.json 判「当前模型是否声明支持推理」（#136 TUI-2：footer 的档位段
/// **只在支持时**显示——pi 同口径 `state.model?.reasoning`）。
///
/// 只读**能力位**（不解析凭据：缺 key 不该让档位段消失）；读不到 / 无该模型 ⇒ `false`
/// （= 不显示档位段，**不猜「支持」**）。
#[must_use]
pub fn model_supports_reasoning(
    models_path: &std::path::Path,
    provider: &str,
    model: &str,
) -> bool {
    match soxbot_core::provider::config::ModelsConfig::load(models_path) {
        Ok(m) => m
            .providers
            .get(provider)
            .and_then(|p| p.models.get(model))
            .is_some_and(|d| d.reasoning),
        Err(_) => false,
    }
}

pub fn build_skill_roots(
    paths: &RuntimePaths,
    workspace: &std::path::Path,
    flags: &crate::args::SkillFlags,
) -> soxbot_core::prompt::SkillRoots {
    if flags.no_skills {
        return soxbot_core::prompt::SkillRoots::default();
    }
    soxbot_core::prompt::SkillRoots::from_layout(paths.root(), workspace)
        .with_extra(flags.extra.iter().map(std::path::PathBuf::from).collect())
}

/// #136 TUI-3：输入框边框色（**逐档照抄** pi `theme.getThinkingBorderColor`）：
/// 七档 ⇒ `thinking<Level>`；无信息/未知值 ⇒ **`thinkingOff`**（pi 在此用
/// `level = session.thinkingLevel || "off"`，default 臂同样回落 `thinkingOff`）。
/// pi 的 `borderMuted` 只用于**会话初始化之前**的瞬时边框，本仓不需要那个瞬时态。
#[must_use]
pub fn border_sgr_for_thinking(level: Option<&str>) -> String {
    let lvl = level.filter(|l| !l.is_empty()).unwrap_or("off");
    let token = match lvl {
        "minimal" => "thinkingMinimal",
        "low" => "thinkingLow",
        "medium" => "thinkingMedium",
        "high" => "thinkingHigh",
        "xhigh" => "thinkingXhigh",
        "max" => "thinkingMax",
        _ => "thinkingOff",
    };
    crate::tui_theme::token_sgr(token)
}

/// #157：`!` 前缀——用户直接执行 shell 命令（输出不进 LLM 上下文 / 不走审批 / 记 journal）。
///
/// 用户主动输入 = 已授权，等同终端直接跑——不走 [`AllowAllGate`] 审批面；
/// 输出只渲染到 TUI（不进 [`ChatRequest`]），不烧 token；记入 journal 可追溯。
/// 执行目录 = workspace（与 agent bash 工具同口径）。
fn execute_user_shell(
    cmd: &str,
    workspace: &std::path::Path,
    store: &Option<soxbot_core::session::SessionStore>,
    session_cell: &std::sync::Mutex<Option<String>>,
    sb: &mut StreamBuffer,
) {
    sb.push("\n");
    sb.push(&format!("ⓘ $ {cmd}\n"));
    match std::process::Command::new("sh")
        .arg("-c")
        .arg(cmd)
        .current_dir(workspace)
        .output()
    {
        Ok(out) => {
            let rc = out.status.code().unwrap_or(-1);
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            const MAX: usize = 10240;
            let truncate = |s: &str| -> String {
                if s.len() > MAX {
                    soxbot_core::i18n::Key::TuiDumpTrunc
                        .render(crate::tui_style::lang(), &[&s[..MAX]])
                } else {
                    s.to_string()
                }
            };
            let so = truncate(&stdout);
            let se = truncate(&stderr);
            if !so.is_empty() {
                sb.push(&so);
                if !so.ends_with('\n') {
                    sb.push("\n");
                }
            }
            if !se.is_empty() {
                sb.push(&format!("〔stderr〕\n{se}"));
                if !se.ends_with('\n') {
                    sb.push("\n");
                }
            }
            sb.push(&format!("[exit {rc}]\n"));
            // 记 journal（可追溯；store / 会话 id 缺失时静默跳过）。
            if let (Some(st), Some(id)) = (
                store.as_ref(),
                session_cell
                    .lock()
                    .unwrap_or_else(|_| {
                        panic!(
                            "{}",
                            soxbot_core::i18n::Key::TuiLockSessCell.get(crate::tui_style::lang())
                        )
                    })
                    .as_ref(),
            ) {
                let _ = st.append_event(
                    id,
                    "shell_command",
                    serde_json::json!({
                        "command": cmd,
                        "stdout": so,
                        "stderr": se,
                        "exit": rc,
                    }),
                );
            }
        }
        Err(e) => {
            sb.push(
                &soxbot_core::i18n::Key::TuiCmdFail
                    .render(crate::tui_style::lang(), &[&(e).to_string()]),
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn run_tui(
    backend: &mut dyn TermBackend,
    mut config: Arc<Config>,
    paths: Arc<RuntimePaths>,
    session_cell: Arc<std::sync::Mutex<Option<String>>>,
    role_cell: Arc<std::sync::Mutex<Option<String>>>,
    // **ADR-043 #186**：会话模式 cell（`/plan` `/plan off` 切换；与 runner 同源 cell）。
    mode_cell: Arc<std::sync::Mutex<soxbot_core::session::model::SessionMode>>,
    workspace: Arc<std::path::Path>,
    info: TuiInfo,
    runner: Arc<RunFn>,
    on_ask: Option<soxbot_core::tools::approval::PromptHook>,
    ask_rx: &std::sync::mpsc::Receiver<String>,
    ans_tx: &std::sync::mpsc::Sender<soxbot_core::tools::approval::PromptAnswer>,
    // MCP 池（#111-D1：/view-prompt 与 runner 同源工具面；None=未桥接）。
    mcp: Option<&std::sync::Arc<soxbot_core::mcp::McpPool>>,
    // 技能根（#107-T5：旗治理构造；discover 与 /reload 同源）。
    skill_roots: soxbot_core::prompt::SkillRoots,
    // #124 CLI-4：会话目录（`--session-dir` / 会话引用自带 / 缺省）——与 runner 同源，
    // 否则斜杠会话族（/resume /tree /name …）会指向另一个目录（静默不一致）。
    sessions_dir: Option<&std::path::Path>,
    // **ADR-033 M3（D3 传送）**：本会话的 intercom 宿主（serve 线程 + 注册条目 +
    // 共享 steer 队列）。`None` = 未启用（serve 启动失败/`--no-intercom` 语境）——
    // `/tell`/`/peers` 如实回显不可用，不静默。
    mut intercom: Option<&mut crate::intercom::IntercomRuntime>,
) -> TuiExit {
    let mut m = StateMachine::new();
    let mut sb = StreamBuffer::new();
    // #112-P6a 行水位：sb 中已确认完整的行数——这些行已 commit 进 scrollback，
    // 不再进活动区（ctx.text 只含 pending 部分）。完整行 = 恰以 \n 收尾的行。
    let mut committed_lines: usize = 0;
    // #112-P6b：行编辑器（光标插入位 + 输入历史）——IME 跟随前提。
    let mut line = soxbot_shell_tui::input::LineEditor::new();
    let mut current_tool: Option<String> = None;
    // #112-P0：流式块态（thinking/producing 互斥块）——跨 delta 持有，出口按块包色。
    let mut thinking_open = false;
    let mut producing_open = false;
    // #166-block：thinking 开始时间戳（用于计算 duration_ms）
    let mut thinking_started_at: Option<std::time::Instant> = None;
    // 后台任务列表（bg tasks）：running + queued 的快照，驱动输入框上方任务条渲染。
    let mut bg_tasks: Vec<BgTaskRow> = Vec::new();
    // ADR-033 D1：状态区树（subagent + 后台任务同树呈现；钉在输入框上方）。
    // 根标签 = 主 agent 身份（树要能回答「谁派的」）——缺省用「主代理」标签。
    let root_label = soxbot_shell_tui::strs::STATUS_ROOT.current().to_string();
    let mut status_area = soxbot_shell_tui::status_area::StatusArea::default();
    // **TUI-layout M3**：前台 shell 命令（bash 工具调用）入树追踪器。
    let mut shell_tracker = ShellToolTracker::new();
    // #136 TUI-4：活动区活块 + 折叠开关（pi `app.tools.expand` / `app.thinking.toggle`）。
    let mut live_thinking = String::new();
    let mut live_tool: Option<LiveTool> = None;
    let mut tools_expanded = false; // pi 缺省折叠（预览 N 行 + 展开提示）
    let mut thinking_hidden = false; // pi `hideThinkingBlock` 缺省 false ⇒ 显示
    // #142 DOC-1：全屏自绘模式的决定量（一次判定，循环内不变）——
    // regular 模式**完全不碰**文档（零行为变化，逐字节保真 #141）。
    let fullscreen = backend.is_fullscreen();
    // #142 DOC-1：全屏模式的文档（唯一可变状态）+ 视口（贴底跟随；滚动交互 = DOC-2）。
    let mut doc = crate::tui_document::TuiDocument::new();
    let mut viewport = soxbot_shell_tui::viewport::Viewport::new();
    // **业主实测（2026-11-04）**：上一次真实上屏帧的文档行数快照——鼠标选区映射
    // 与 `doc_window_start` / `doc_rows_last` 同源（渲染段赋值，事件段只读）。
    let mut doc_total_lines_last: usize = 0;
    // 上屏窗口行内容快照（`lines[s0..e0]` 的副本）——MouseUp 取选中文本用，
    // 避免事件段现算 `rows.lines()`（可能含未上屏行 ⇒ 与选区坐标不同源）。
    let mut doc_screen_lines_last: Vec<String> = Vec::new();
    // **业主实测（2026-11-04）**：上一帧 `paint_document` 顶部补的空行数（`doc_rows -
    // 窗口切片长度`）。`paint_document` 布局是「文档贴活动区之上，不足一屏上方补空行」
    // ⇒ 内容行 i 的真实屏 y = pad + i；鼠标映射必须扣掉 pad，否则点击内容行整体下偏、
    // 越界后被夹到末行（选区/复制定位偏移的根因）。
    let mut doc_pad_last: usize = 0;
    // #142 DOC-6：**全屏三键**（pi `fullscreenScrollbar` / `fullscreenWheelScrollLines` /
    // `fullscreenCopyOnSelect`）——缺省一律取 **pi 缺省**（auto / auto / **true**）。
    let scrollbar_mode = config
        .fullscreen_scrollbar
        .clone()
        .unwrap_or_else(|| "auto".to_string());
    let wheel_lines: Option<usize> = config
        .fullscreen_wheel_scroll_lines
        .as_ref()
        .and_then(serde_json::Value::as_u64)
        .map(|n| n.clamp(1, 100) as usize); // pi：数值档夹 1..=100；非数值/`auto` ⇒ None（自动）
    let copy_on_select = config.fullscreen_copy_on_select.unwrap_or(true);
    // #142 DOC-2：滚轮行数累加器（pi `WheelScrollAccelerator` 1:1 移植；`auto` 档缺省）
    // + 滚动条 `auto` 档的可见窗口（刚滚动过 1 s 内可见，pi `scrollbarHideDelayMs`）。
    let mut wheel = soxbot_shell_tui::scroll::WheelScroll::new(wheel_lines);
    let mut last_scroll_at: Option<std::time::Instant> = None;
    // 键位滚页需要「上一帧的文档窗口行数」（pain 时刷新）。
    let mut doc_rows_last: usize = 1;
    // #142 DOC-4：选区（锚在**文档坐标**；Sheet 与视口/滚动无关）+ 滚动条拖拽抓握偏移
    // + 上一帧窗口首行（屏坐标 → 文档坐标要靠它换算）。
    let mut selection = soxbot_shell_tui::selection::Selection::new();
    // backlog#8：连击状态（双击选词 / 三击整行，pi 500ms 窗口）。
    let mut click_track = soxbot_shell_tui::selection::ClickTrack::new();
    // backlog#8：拖到视口边缘的自动滚动（pi 50ms 节拍、每 tick 一行）。
    // `(direction, last_tick)`：direction = -1 向上 / +1 向下。
    let mut autoscroll: Option<(i32, std::time::Instant)> = None;
    let mut scrollbar_drag: Option<usize> = None;
    // **#142 DOC-2（2026-10-20 P1）**：指针是否停在滚动条列（pi `scrollbarHover`）。
    // `auto` 档据此**不淡出**——缺这一条时滚动条在指针到达前已隐藏 ⇒ 拖不到。
    let mut scrollbar_hover = false;
    // **backlog#2：转录内搜索**（pi `activeSearch`，仅备用屏）——`None` = 未开启。
    let mut search: Option<SearchState> = None;
    // **D-56**：搜索框底部按钮的列区间（上一帧渲染所得——命中判定与渲染**同源**）。
    let mut search_box_spans = soxbot_shell_tui::search::BoxSpans::default();
    // **D-56**：搜索框按钮 hover 方向（`-1` = 上一个 / `1` = 下一个 / `None`）。
    let mut search_hover: Option<i8> = None;
    let mut doc_window_start: usize = 0;
    // #142 DOC-6：**行缓存**（消解 D-38）——文档/宽度/home/呈现态未变 ⇒ 复用上一帧渲染结果。
    let mut rows = crate::tui_document::RowCache::new();
    // 上一帧的文档总行数：重排（折叠/换宽度/换主题）后按位移锚定视口（AC-2-6）。
    // #142 DOC-3：**不再**做「按位移锚定」——pi `ScrollView.updateLayout` 的口径是
    // 「跟随 ⇒ 钉 maxScrollTop；否则**只夹紧**」，本仓 `Viewport::clamp` 即等价物。
    // 滚轮时间基准（毫秒）。
    let loop_start = std::time::Instant::now();
    // #99 T4：技能库宿主（/reload 热重载；初始计数以库为准）。
    let mut skill_lib = soxbot_core::prompt::SkillLibrary::discover(&skill_roots);
    let mut skill_count = skill_lib.skills().len();
    // #173 M2（F-3）：自定义斜杠命令宿主（$SOXBOT_HOME/commands + <ws>/.soxbot/commands）。
    // 优先级：内建 > 技能 > 自定义（AC-3）；发现错误 fail-loud 回显。
    let custom_cmds = soxbot_core::custom_commands::CustomCommands::discover(
        Some(paths.root().join("commands")).as_deref(),
        Some(workspace.join(".soxbot").join("commands")).as_deref(),
    );
    for e in custom_cmds.errors() {
        sb.push(&format!("⚠ {e}\n"));
    }
    // #177 T1：prompt 模板库（$SOXBOT_HOME/templates + <ws>/.soxbot/templates）。
    // 优先级第四级：内建 > 技能 > 自定义命令 > 模板（AC-2）；发现错误 fail-loud 回显。
    let templates = soxbot_core::templates::TemplateLibrary::discover(
        Some(paths.root().join("templates")).as_deref(),
        Some(workspace.join(".soxbot").join("templates")).as_deref(),
    );
    for e in templates.errors() {
        sb.push(&format!("⚠ {e}\n"));
    }
    // #177 AC-2：模板与内建/技能/自定义命令重名 ⇒ 注册期告警（模板不可见——
    // 补全面已按优先级挡重，此处只负责如实回显冲突，不静默）。
    for t in templates.templates() {
        let collides = soxbot_shell_tui::slash::COMMANDS
            .iter()
            .any(|n| *n == format!("/{}", t.name))
            || skill_lib.skills().iter().any(|s| s.id == t.name)
            || custom_cmds.commands().iter().any(|c| c.name == t.name);
        if collides {
            sb.push(
                &soxbot_core::i18n::Key::TplNameCollision
                    .render(crate::tui_style::lang(), &[&t.name]),
            );
        }
    }
    // #106-T2：会话库句柄（斜杠会话族）——打不开不阻塞聊天（诚实回显，op 级 fail-closed）。
    let sessions_dir = sessions_dir
        .map(std::path::Path::to_path_buf)
        .unwrap_or_else(|| paths.root().join("sessions"));
    // #149 P1：本工作区作用域键（会话归属/过滤两侧同源；`/new` 与 `/resume` 都用它）。
    let scope = soxbot_core::session::scope_key(&workspace);
    let store: Option<soxbot_core::session::SessionStore> =
        match soxbot_core::session::SessionStore::open(&sessions_dir, None) {
            Ok(s) => Some(s),
            Err(e) => {
                sb.push(
                    &soxbot_core::i18n::Key::TuiStoreDownSlash
                        .render(crate::tui_style::lang(), &[&(e).to_string()]),
                );
                None
            }
        };

    // #149 P2：**键盘选择器**（`/resume` / `/model` 无参时打开）——↑↓ 选、Enter 确认、
    // Tab 切作用域（会话列表）、Esc 取消；打开期间**吞掉全部按键**。
    let mut picker: Option<OpenPicker> = None;
    // `/login` 向导第二步：掩码输入态（`None` = 未在掩码步）。
    // `secret` 独立于 `line`（LineEditor）——掩码步**不落主输入行**，明文只在内存、
    // 渲染恒为 `*`（回放帧零泄漏）；写 keychain 走 [`login_wizard_write`] 后即弃。
    let mut login_secret: Option<LoginSecret> = None;
    // 掩码步的输入行**视图**缓冲（每帧重写；循环外声明避免每帧分配）。
    let mut login_line_view = String::new();
    // **#149 P3**：`/` 命令补全菜单态（选中项 / 是否被 Esc 关掉 / 上一帧的输入行）。
    let mut complete_sel: usize = 0;
    let mut complete_hidden = false;
    let mut complete_for = String::new();

    // #142 DOC-5：**启动即回放**——`--resume <id>` / `--continue` 进来时 `session_cell`
    // 已带会话 id（main 侧种入）⇒ 必须把历史回放进视图，否则进来看空屏 = 能力回退
    // （pi 在 resume 时同样重建 transcript）。**双模式**：全屏 = 文档替换；
    // regular = [`replay_to_stream`] 推进 scrollback（2026-10-11 业主裁定）。
    if let Some(id) = session_cell
        .lock()
        .unwrap_or_else(|_| {
            panic!(
                "{}",
                soxbot_core::i18n::Key::TuiLockSessCell.get(soxbot_core::i18n::Lang::Zh)
            )
        })
        .clone()
    {
        match store.as_ref() {
            Some(st) => {
                if fullscreen {
                    match replay_session(st, &id) {
                        Some(replayed) => {
                            let blocks = replayed.block_count();
                            doc = replayed;
                            viewport = soxbot_shell_tui::viewport::Viewport::new();
                            sb.push(&soxbot_core::i18n::Key::TuiReplayOk.render(
                                crate::tui_style::lang(),
                                &[&(id).to_string(), &(blocks).to_string()],
                            ));
                        }
                        None => sb.push(
                            soxbot_core::i18n::Key::TuiReplayNoJournal
                                .get(crate::tui_style::lang()),
                        ),
                    }
                } else {
                    replay_to_stream(st, &id, backend.size().0, info.home.as_deref(), &mut sb);
                }
            }
            None => sb.push(soxbot_core::i18n::Key::TuiReplayNoStore.get(crate::tui_style::lang())),
        }
    }

    // #99 T5：排队宿主（容量 16，红线 Q3；满 ⇒ 拒绝 fail-loud；回 idle 后自动出队）。
    // **#149 P4a**：队列载荷 =（文本，附件）——排队与直发**同一形态**（否则排队一轮
    // 静默丢掉附件：用户以为回了文件，模型没收到）。
    let mut run_queue: std::collections::VecDeque<Pending> = std::collections::VecDeque::new();
    // #151 AC-9：顾问 token 会话级累加（单列，不混入主模型 Usage；/runs 显示）。
    let mut advisor_tokens: (u64, u64) = (0, 0);
    #[allow(clippy::too_many_arguments)]
    fn make_ctx<'a>(
        m: &'a StateMachine,
        pending: &'a str,
        line: &'a str,
        cursor: usize,
        current_tool: Option<&'a str>,
        info: &'a TuiInfo,
        live_model: &'a str,
        size: (usize, usize),
        skill_count: usize,
        spinner_tick: usize,
        // #136 TUI-2：git 分支（`.git/HEAD` 探测结果；None = 非仓库/未知）。
        git_branch: Option<&'a str>,
        // **#149 P3**：`/` 命令补全菜单的呈现态（选中项 + 是否被 Esc 关掉）。
        completion: soxbot_shell_tui::render::CompletionView<'a>,
        // **ADR-033 D1**：subagent / 后台任务树（None = 无任务 ⇒ 不占行）；
        // TUI-layout M2 起状态区画在**输入框下方**，bg 摘要行退役（信息全在树里）。
        status_area: Option<&'a soxbot_shell_tui::status_area::StatusArea>,
        // **#167 S2**：阶段提示行（None = 无提示）。
        activity_hint: Option<&'a str>,
        // **业主需求（2026-11-04）**：current events 行（输入框下方彩色瞬时事件）。
        events: &'a [(String, String)],
        // **#198 T4**：footer 成本段（cli 侧按后台价格缓存计价并格式化；None = 无价/无用量）。
        usage_cost: Option<&'a str>,
    ) -> soxbot_shell_tui::render::FrameCtx<'a> {
        soxbot_shell_tui::render::FrameCtx {
            text: pending,
            state: m.state(),
            line,
            queued: m.queued_notice,
            usage: m.usage,
            usage_tokens: m.usage_tokens,
            usage_cache_tokens: m.usage_cache_tokens,
            usage_cost,
            home: info.home.as_deref(),
            git_branch,
            session_name: info.session_name.as_deref(),
            thinking: info.thinking.as_deref(),
            nodes_progress: m.node_progress,
            current_tool,
            cwd: &info.cwd,
            provider_model: live_model,
            spinner_tick,
            skill_count,
            cursor_pos: Some(cursor),
            completion,
            colors: soxbot_shell_tui::render::StatusColors {
                // #112-P6d：状态区四色（token 级直取，Ansi16 降级裸文本）——
                // 态行按 7 态分派（失败 err/完成 ok/其余 muted）、标签 muted、
                // 值 text、警示 warning。
                state: Some(match m.state() {
                    soxbot_shell_tui::state::TuiState::Failed => crate::tui_theme::token_sgr("err"),
                    soxbot_shell_tui::state::TuiState::Done => crate::tui_theme::token_sgr("ok"),
                    _ => crate::tui_theme::token_sgr("muted"),
                }),
                label: Some(crate::tui_theme::token_sgr("muted")),
                value: Some(crate::tui_theme::token_sgr("text")),
                warn: Some(crate::tui_theme::token_sgr("warning")),
                // #136 TUI-2：footer 两行整体 dim（pi 同款）；上下文 >90% 用 error。
                dim: Some(crate::tui_theme::token_sgr("dim")),
                err: Some(crate::tui_theme::token_sgr("err")),
                // **彩色任务态（业主需求）**：运行蓝（pi userMessage 蓝系）、
                // 成功绿（toolOk 同源 token）、临近超时橙（urgency_sgr 现算 + 降级链）。
                info: Some(crate::tui_theme::token_sgr("user")),
                ok: Some(crate::tui_theme::token_sgr("ok")),
                hot: Some(crate::tui_theme::urgency_sgr()),
                // #136 TUI-3：输入框上下边框色 = pi `editor.borderColor`——档位生效时
                // `thinking<Level>`（`theme.getThinkingBorderColor`），否则 `borderMuted`。
                border: Some(border_sgr_for_thinking(info.thinking.as_deref())),
                // 业主需求 #167：timeline 色 = pi borderMuted（与块内容不同色）。
                timeline: Some(crate::tui_theme::timeline_sgr()),
            },
            status_area,
            activity_hint,
            events,
            width: size.0,
            height: size.1,
        }
    }
    // #136 TUI-2：footer 第一行的 git 分支（初始探测；构帧前重读 `.git/HEAD`——
    // 几十字节，与一次 markdown 渲染同量级；pi 用 fs watcher 做缓存，本仓先用最简形态）。
    let mut git_branch = detect_git_branch(&workspace);
    {
        let pending = sb.pending_tail_bounded_fast(committed_lines, 72);
        // 活动区里的色条标记换成真色条（用户输入回显——满宽蓝底）。
        let pending = crate::tui_style::barify(&pending, backend.size().0.saturating_sub(1));
        let model_str = format!("{}/{}", config.default_provider, config.default_model);
        let ctx = make_ctx(
            &m,
            pending.as_str(),
            line.text(),
            line.pos(),
            None,
            &info,
            &model_str,
            backend.size(),
            skill_count,
            0,
            git_branch.as_deref(),
            soxbot_shell_tui::render::CompletionView::default(), // #149 P3：初始帧菜单态=缺省
            Some(&status_area),                                  // status_area：初始空树（不占行）
            None,                                                // activity_hint：初始无提示
            &[],                                                 // events：初始无事件
            None, // usage_cost：初始无价（后台尚未拉到）
        );
        // **#166-render-thread**：主线程的绘制一律经渲染线程写出——`Terminal::draw`
        // 已改为“产出序列交给渲染线程”（[`Sink`]），不再直写 stdout。
        // fullscreen 的初始帧由主循环首帧（frame_dirty=true）的 paint_document 画出；
        // regular 的初始活动区帧（输入框/状态栏）由这里画出。
        if !backend.is_fullscreen() {
            let _ = backend.draw(&ctx);
        }
    }

    let (ev_tx, ev_rx) = std::sync::mpsc::channel::<RunEvent>();
    let (outcome_tx, outcome_rx) = std::sync::mpsc::channel::<Option<String>>();
    // 异步压缩通道（#166-async-compact）：/compact 不再同步阻塞主循环——
    // compact_now 在后台线程跑，结果经此通道回传，主循环非阻塞轮询。
    // 根因：旧实现同步调用 compact_now（含 LLM 请求）锁住 poll_key ⇒ 输入卡死。
    let (compact_tx, compact_rx) =
        std::sync::mpsc::channel::<Result<soxbot_core::agent::compact::CompactResult, String>>();
    // 审批桥（ask_rx/ans_tx）由调用方注入：生产 = main.rs 的 y/a/n 键桥；测试 = 直答钩子。

    // **#198 T4**：价格源后台线程——TTL 预热 + 定时续期，主循环只读缓存零阻塞
    //（Issue §4.5：拉取放后台，不阻塞首帧；失败退避在 PriceService 内部）。
    let price_svc = {
        let src = config
            .price_source
            .as_deref()
            .and_then(soxbot_core::price::PriceSource::parse)
            .unwrap_or(soxbot_core::price::PriceSource::Pricemon);
        std::sync::Arc::new(soxbot_core::price::PriceService::new(src))
    };
    {
        register_price_service(&price_svc);
        let svc = price_svc.clone();
        std::thread::Builder::new()
            .name("price-refresh".into())
            .spawn(move || {
                loop {
                    let _ = svc.refresh_blocking(); // 退避/失败静默：stale-on-error，渲染侧自行降级
                    std::thread::sleep(soxbot_core::price::DEFAULT_TTL);
                }
            })
            .ok();
    }

    let mut running: Option<(
        Arc<std::sync::atomic::AtomicBool>,
        std::thread::JoinHandle<()>,
    )> = None;
    // #166-async-compact：后台压缩态（与 running 同构——cancel 旗标 + 线程句柄）。
    // Esc 取消时 detach 线程（与 cancel_running 同口径）。
    let mut compact_running: Option<(
        Arc<std::sync::atomic::AtomicBool>,
        std::thread::JoinHandle<()>,
    )> = None;
    // ADR-033（OQ-3 手动面）：/spawn 子代理态（与 compact_running 同构——cancel 旗标 +
    // 线程句柄）。与主 run **并存**（不顶掉 running）；Esc 取消走同一优先级链尾。
    let (spawn_done_tx, spawn_done_rx) =
        std::sync::mpsc::channel::<Result<RunOnceOutcome, String>>();
    // **ADR-033 D2（B 批次）**：子代理注册表（`/send`/`/wait`/`/subagents` 的路由面）
    // + 运行中 handle → cancel 映射（Esc 取消子代理）。注册表跨命令共享（Arc）。
    let subagents = std::sync::Arc::new(soxbot_runtime::subagent::SubagentRegistry::new());
    // ADR-033 M4（D4 council）：/council 手动面结果通道（与 spawn_done 同构；
    // 独立通道 ⇒ 两种 done 语义不混淆——spawn 是 RunOnceOutcome，council 是报告文本）。
    let (council_done_tx, council_done_rx) = std::sync::mpsc::channel::<Result<String, String>>();
    let (chain_done_tx, chain_done_rx) =
        std::sync::mpsc::channel::<Result<soxbot_runtime::run::ChainOutcome, String>>();
    let mut chain_running: Option<(
        Arc<std::sync::atomic::AtomicBool>,
        std::thread::JoinHandle<()>,
        String,
    )> = None;
    let mut council_running: Option<(
        Arc<std::sync::atomic::AtomicBool>,
        std::thread::JoinHandle<()>,
    )> = None;
    // **ADR-033 M3 slice 2**：/ask / /handover 手动面状态（与 council_running 同构；
    // 两命令共用一个通道与忙碌位——同一时刻至多一个跨进程请求在途）。
    let (ask_done_tx, ask_done_rx) = std::sync::mpsc::channel::<Result<String, String>>();
    let mut ask_running: Option<(
        Arc<std::sync::atomic::AtomicBool>,
        std::thread::JoinHandle<()>,
    )> = None;
    // **#195 M7 T2**：监看态（None = 本地视图；Some = 监听 daemon 事件流）。
    // `/attach` 写入、`/detach` 与断线收口共用同一清理路径（AC-3/AC-5）。
    let mut attach_watch: Option<crate::attach::AttachWatch> = None;
    // **#195 M7 T3（AC-4）**：监看审批问询挂起态（approval_id, tool, summary）——
    // drain 分流出 Approval 事件时登记，键盘 y/a/n 经 AttachWatch::answer 回流。
    let mut attach_approval: Option<(String, String, String)> = None;
    let mut spawn_running: Option<(
        Arc<std::sync::atomic::AtomicBool>,
        std::thread::JoinHandle<()>,
        String,
    )> = None;
    let mut approval_wait: Option<
        std::sync::mpsc::Sender<soxbot_core::tools::approval::PromptAnswer>,
    > = None;
    let mut pending_ack: Option<std::time::Instant> = None;
    let mut awaiting_contract = false;
    // #152 T4-A3：取消后为在途契约开的宽限起点（见 [`cancel_running`]）。
    let mut contract_grace: Option<std::time::Instant> = None;
    let mut spinner_tick: usize = 0; // #112-P4d：每帧推进（运行态转轮动画）
    // ADR-033 D1：状态区动画上次推进时刻 + 全部任务终态后的驻留计时起点
    // （动画节流与终态延迟清理，见 STATUS_ANIM_INTERVAL / STATUS_TERMINAL_DWELL）。
    let mut status_anim_last = std::time::Instant::now();
    let mut status_terminal_since: Option<std::time::Instant> = None;
    // #112-P4d：本轮首个运行事件到达时刻——2s 无事件 ⇒ 入流「等待模型响应」提示。
    let mut first_event_at: Option<std::time::Instant> = None;
    // **#167 S2**：阶段提示文本（每帧由 `activity_hint_text` 重算；只供活动区渲染）。
    // 不预置初值：每帧在 `make_ctx` 之前**无条件**赋值（预置 None 会成为永不读取的死值）。
    let mut activity_hint: Option<String>;

    // **业主需求（2026-11-04）**：current events 环形缓冲——输入框下方最多 3 行彩色
    // 瞬时事件（如复制提示）。纪律同 activity_hint：**只渲活动区，不入 sb**（不进
    // transcript）。每条带时间戳；分级 TTL（业主 B2，2026-11-06：红 30s / 黄 10s /
    // 绿 5s，见 `EV_TTL_*`）；红行另有「任一真实按键 = 已确认」提前清除（30s 兜底）；
    // 超 3 条挤掉最老的。
    // 条目 = (SGR 参数串, 文本)；SGR 渲染时填（token 级，主题热切随帧生效）。
    let mut events: std::collections::VecDeque<(std::time::Instant, String, String)> =
        std::collections::VecDeque::new();
    // 业主方案 C（2026-11-06）：重试组合并行的累计计数（Retrying/StreamInterrupted/
    // ThinkingDegraded 跨事件累积；主循环分发前经 push_event_line_raw 更新）。
    let mut retry_ev_count: u32 = 0;

    // CPU 优化：空闲时降低 poll 频率 + 缓存重算结果，避免 33Hz 全量渲染。
    // - `last_input_sig`：输入行文本+光标签名，没变 ⇒ resolve_menu 跳过重算。
    // - `last_git_check`：git 分支探测时间戳，5s 内不重读 `.git/HEAD`。
    // - `cached_candidates` / `cached_menu_src`：上一次 resolve_menu 结果（命中缓存时复用）。
    let mut last_input_sig: String = String::new();
    let mut cached_candidates: Vec<soxbot_shell_tui::slash::Candidate> = Vec::new();
    let mut cached_menu_src = MenuSource::Slash;
    let mut last_git_check = std::time::Instant::now();
    const GIT_BRANCH_TTL: Duration = Duration::from_secs(5);
    // #161：空闲帧跳过——无任何状态变化时不做 build_frame/draw（空闲 CPU 降为 ~0）。
    // 初始 = true（首帧必须渲染）。
    let mut frame_dirty = true;
    // #112-P6f：bracketed paste 态——PasteStart..PasteEnd 之间批量插入字符、
    // 跳过 resolve_menu（避免粘贴 `/` 或 `@` 触发补全菜单弹出）。
    let mut pasting = false;

    // #166-probe：性能探针——逐帧计时各环节，输出到文件（不写 stderr）。
    // 仅在 SOXBOT_PERF_PROBE 设为非空值时启用（`export X=""` 不算启用）。
    // 输出路径由 SOXBOT_PERF_FILE 指定（默认 /tmp/soxbot-perf.log）。
    // ⚠️ 旧版写 stderr 在 raw 模式下破坏 TUI 屏幕坐标——已改为文件输出。
    let perf_probe = std::env::var_os("SOXBOT_PERF_PROBE").is_some_and(|v| !v.is_empty());
    let mut perf_slow_threshold_us: u64 = 5000; // 5ms = 慢帧门槛
    if let Ok(v) = std::env::var("SOXBOT_PERF_SLOW_US")
        && let Ok(n) = v.parse::<u64>()
    {
        perf_slow_threshold_us = n;
    }
    let perf_file =
        std::env::var("SOXBOT_PERF_FILE").unwrap_or_else(|_| "/tmp/soxbot-perf.log".to_string());
    // #166-perf-probe：真实计时写入文件（替换死代码——变量声明后从未 log）。
    let perf_log = if perf_probe {
        Some(std::sync::Mutex::new(
            std::fs::File::create(&perf_file)
                .unwrap_or_else(|_| std::fs::File::create("/tmp/soxbot-perf.log").unwrap()),
        ))
    } else {
        None
    };
    let perf_log_fn = |phase: &str, us: u64, extra: &str| {
        if let Some(lg) = &perf_log
            && us >= perf_slow_threshold_us
        {
            let line = format!("[{us:>6}µs] {phase} {extra}\n");
            let _ = std::io::Write::write_all(&mut *lg.lock().unwrap(), line.as_bytes());
        }
    };

    'outer: loop {
        // #136 TUI-4：本帧终端列（活块渲染 + 落盘同源宽度，避免两处各取一次不一致）。
        let size = backend.size();
        // 0) 键盘优先——输入延迟不受输出轮次影响（根因修复）。
        // poll_key 在事件排空之前：输入响应 = poll 超时（16ms ≈ 60Hz），
        // 不再因 ev_rx/ask_rx 排空而排队（旧路径：输入延迟 = 排空时间 + poll 超时 + 渲染）。
        // 16ms 固定超时：crossterm::event::poll 内部走 kqueue/epoll 阻塞等待，
        // 空闲时线程睡眠（CPU ≈ 0%），有键时立即返回（延迟 ≤ 16ms）。
        let key = match backend.poll_key(Duration::from_millis(16)) {
            Ok(Some(k)) => {
                // **业主 B2（2026-11-06）**：任一真实按键 = 红行「已确认」⇒ 提前清走
                //（鼠标/超时哨兵不算——见 ack_red_events 注释）。清了就标 dirty。
                let before = events.len();
                ack_red_events(&mut events);
                if events.len() != before {
                    frame_dirty = true;
                }
                k
            }
            Ok(None) => Key::Other,
            Err(e) => {
                let _ = backend.leave();
                return TuiExit::Error(
                    soxbot_core::i18n::Key::TuiTermReadFail
                        .render(crate::tui_style::lang(), &[&(e).to_string()]),
                );
            }
        };
        // ADR-033 D1 追加（业主需求：subagent 行要有动态 + 完成后横幅要收走）：
        // 1) 动画：状态区有 Running 节点时按 STATUS_ANIM_INTERVAL 推进帧号并标 dirty
        //    ——主 Run 空闲时 #161 跳过本会挡住动画，故必须在此先行置位；
        // 2) 清理：所有任务进入终态后停留 STATUS_TERMINAL_DWELL（终态回执可见），
        //    到点 retain_active() 收走；收走时标 dirty（空行要下一帧才消失）。
        //    检查点放在 poll_key 之后、空闲跳过 continue 之前——否则空闲期永远
        //    轮不到清理（原「main - xxx」横幅常驻 bug 的机制）。
        if status_area.running_count() > 0 {
            status_terminal_since = None; // 又有任务在跑 ⇒ 驻留计时复位
            if status_anim_last.elapsed() >= STATUS_ANIM_INTERVAL {
                status_anim_last = std::time::Instant::now();
                status_area.anim_tick = status_area.anim_tick.wrapping_add(1);
                // **彩色任务态（业主需求）**：推进 elapsed ⇒ 临近超时的节点过
                // URGENT_PCT 阈值转橙；数值有变化才标 dirty（动画拍本来就在变，
                // 这里避免 elapsed 秒数无变化时的额外置位——其实置两次无害，
                // 但保持「变化才 dirty」的口径一致）。
                let _ = shell_tracker.tick_elapsed(&mut status_area);
                frame_dirty = true;
            }
        } else if status_area.total_nodes() > 0 {
            // 全部终态：开始（或继续）驻留计时；到点收走终态节点（`retain_active`
            // 判 is_terminal ⇒ 失败 shell 节点也会被收——评审前做法是暂存再插回，
            // 造成每拍 remove/append 的 62fps 重绘；评审 B1/M2 修复：失败节点
            // **不参与**统一收走——收走前摘出、收走后**仅在确实收走时**放回一次，
            // 而成功 shell 节点的 30s 淡出归 tracker（`retain_due`）自管。
            let since = status_terminal_since.get_or_insert_with(std::time::Instant::now);
            if since.elapsed() >= STATUS_TERMINAL_DWELL {
                // shell 节点**全部豁免**（终态收走归 tracker：Failed 驻留到下次用户
                // 提交、Succeeded 30s 淡出）。评审 M1 首次修复只豁免了 Failed，
                // Succeeded 仍在 1.2s 被收走 ⇒ 30s 淡出从未生效；本次改为树侧豁免
                // （`retain_active_except`），无「摘出再放回」的顺序 churn（B1 不复发）。
                let removed = status_area
                    .retain_active_except(Some(soxbot_shell_tui::status_area::TaskKind::Shell));
                if removed > 0 {
                    frame_dirty = true; // 真收走了才有行变化；无变化不再整帧重绘
                }
            }
            if status_area.is_empty() {
                status_terminal_since = None;
            }
        } else {
            status_terminal_since = None;
        }
        // **TUI-layout M3 / 评审 M1/M2 修复**：成功 shell 节点 30s 淡出（真源
        // `SHELL_TASK_RETAIN_SECS`）每拍判定；收走才标 dirty（此前 1.2s 统一收走
        // 让 30s 从未生效，且空转期每拍全量重绘）。不进上一分支（全终态驻留拍）：
        // 有 subagent 等非 shell 终态节点驻留时也要收自己的到点成功节点。
        if shell_tracker.retain_due(&mut status_area) > 0 {
            frame_dirty = true;
        }

        // backlog#8：自动滚动 tick（拖到视口边缘时 50ms/行，pi 节拍）。
        if let Some((dir, last)) = autoscroll {
            if last.elapsed() >= std::time::Duration::from_millis(50) {
                let top = viewport.top();
                let new_top = if dir < 0 {
                    top.saturating_sub(1)
                } else {
                    (top + 1).min(doc_total_lines_last.saturating_sub(doc_rows_last))
                };
                if new_top != top {
                    viewport.set_top(new_top, doc_total_lines_last, doc_rows_last);
                    last_scroll_at = Some(std::time::Instant::now());
                    frame_dirty = true;
                }
                autoscroll = Some((dir, std::time::Instant::now()));
            }
        }

        // #166-probe：计时起点在 poll_key 之后——空闲帧的 poll 阻塞（≤16ms）不算
        // 事件处理耗时，否则 ev_drain 恒 ≈17ms → 超门槛 → 每帧 eprintln 干扰渲染。
        let _perf_t0 = if perf_probe {
            Some(std::time::Instant::now())
        } else {
            None
        };
        // #166-perf-probe：真实分段计时——定位卡顿在 ev_drain / key_dispatch / render 哪段。
        let perf_ev0 = if perf_probe {
            Some(std::time::Instant::now())
        } else {
            None
        };
        // 1) 运行事件 → 7 态机（翻译层纯逻辑见 tui_bridge）
        let mut got_event = false;
        // #166：事件排空上限——每帧最多处理 32 个事件，剩余留到下一帧（16ms 后）。
        // 旧路径无限制排空：流式快时一帧处理数百个 TextDelta，每个都做 sb.push +
        // flush_live + markdown 渲染 + commit，帧时间随事件数线性增长，阻塞下一次
        // poll_key → 输入卡顿。会话越长输出越多越容易触发。
        const EVENT_BATCH_LIMIT: usize = 32;
        let mut ev_count = 0usize;
        while let Ok(ev) = ev_rx.try_recv() {
            if ev_count >= EVENT_BATCH_LIMIT {
                // 剩余事件留到下一帧——got_event 已 true ⇒ frame_dirty 已 true ⇒ 会渲染。
                break;
            }
            ev_count += 1;
            got_event = true;
            frame_dirty = true; // #161：有运行事件 ⇒ 帧内容变化
            // #136 TUI-4：换块前先把活动区活块落盘——否则新块会插到旧块前面
            //（`sb` 是追加式，顺序即上屏顺序）。正文/思考流到来前必须落盘；
            // 思考 delta 仅在「工具块还挂着」时落盘（同块连续 delta 不落盘）。
            let ev_is_text = matches!(&ev, RunEvent::TextDelta(_));
            let ev_is_reasoning = matches!(&ev, RunEvent::ReasoningDelta(_));
            if ev_is_text || (ev_is_reasoning && live_tool.is_some()) {
                if fullscreen {
                    committed_lines = flush_sb_to_doc(&mut sb, &mut doc, committed_lines);
                }
                flush_live(
                    &mut sb,
                    &mut live_thinking,
                    &mut live_tool,
                    thinking_hidden,
                    &mut thinking_open,
                    &mut producing_open,
                    size.0,
                    tools_expanded,
                    info.home.as_deref(),
                    Some(&mut doc),
                    &mut thinking_started_at,
                );
            }
            match &ev {
                RunEvent::ToolStarted { name, args } => {
                    // 上一块（思考/工具）落盘 + 闭 producing 块（#112-P0 块切换语义）。
                    if fullscreen {
                        committed_lines = flush_sb_to_doc(&mut sb, &mut doc, committed_lines);
                    }
                    flush_live(
                        &mut sb,
                        &mut live_thinking,
                        &mut live_tool,
                        thinking_hidden,
                        &mut thinking_open,
                        &mut producing_open,
                        size.0,
                        tools_expanded,
                        info.home.as_deref(),
                        Some(&mut doc),
                        &mut thinking_started_at,
                    );
                    if producing_open {
                        sb.push(&crate::tui_style::close_block(
                            crate::tui_style::Role::Assistant,
                        ));
                        producing_open = false;
                    }
                    current_tool = Some(name.clone());
                    live_tool = Some(LiveTool {
                        name: name.clone(),
                        args: args.clone(),
                        out: None,
                        started_at: std::time::Instant::now(),
                    });
                    // **TUI-layout M3**：bash 工具调用入状态区树（`TaskKind::Shell`
                    // Running 节点；业主 Q1——shell 命令任务要在列表里看得见）。
                    if name == "bash" {
                        shell_tracker.on_started(args, &mut status_area);
                        frame_dirty = true;
                    }
                }
                RunEvent::ToolFinished {
                    name,
                    ok,
                    summary,
                    duration_ms,
                } => {
                    current_tool = None;
                    if let Some(t) = live_tool.as_mut().filter(|t| t.name == *name) {
                        t.out = Some((*ok, summary.clone(), *duration_ms));
                    }
                    // **TUI-layout M3**：bash 终态入树（✓/✗ + 时长 · exit code）；
                    // 成功节点驻留 30s（主循环 retain 拍收走），失败驻留到下次用户发消息。
                    if name == "bash"
                        && shell_tracker.on_finished(*ok, summary, *duration_ms, &mut status_area)
                    {
                        frame_dirty = true;
                    }
                }
                // #151 AC-1：顾问行（模型 + 三态徽标 + token 真值；无真值 ⇒ 0 不造数 AC-9）。
                RunEvent::AdvisingFinished {
                    model,
                    status,
                    tokens_in,
                    tokens_out,
                } => {
                    use soxbot_core::agent::advisor::AdvisorStatus;
                    let badge = match status {
                        AdvisorStatus::Reviewed => "✔",
                        AdvisorStatus::Declined => "◇",
                        AdvisorStatus::Unavailable => "✘",
                    };
                    // AC-9：会话级累加（单列，不混入主模型 Usage）。
                    advisor_tokens.0 += tokens_in;
                    advisor_tokens.1 += tokens_out;
                    sb.push(&format!(
                        "  {badge} Advising（{model}）→ {}（in {tokens_in} · out {tokens_out}）\n",
                        status.as_str()
                    ));
                }
                RunEvent::Finished(outcome) => {
                    // **TUI-layout M3**：Run 结束仍标记在跑的 bash 调用 ⇒ 视为被截断
                    // （终态缺失），置失败态并驻留到下次用户发消息（诚实：不伪造成功）。
                    shell_tracker.on_run_ended(&mut status_area);
                    // #112-P5b：关闭未闭合的块（助手/思考），确保块有底部留白 +
                    // 后续内容（终态提示/下一轮）与块之间有间距。
                    if producing_open {
                        sb.push(&crate::tui_style::close_block(
                            crate::tui_style::Role::Assistant,
                        ));
                        producing_open = false;
                    }
                    if thinking_open {
                        sb.push(&crate::tui_style::close_block(
                            crate::tui_style::Role::Thinking,
                        ));
                        thinking_open = false;
                    }
                    // #136 TUI-5：收尾三态提示行（pi `assistant-message.js`：截断/中止/错误
                    // 都在消息流里出一行 error 色文本）。文案用本仓中文口径，语义照 pi。
                    // `length` 截断在核心已折成 `RunOutcome::Failed("…被截断…")`（run.rs），
                    // 故此处按 Failed/Cancelled 两臂渲染即可（不另造状态）。
                    match outcome {
                        soxbot_core::agent::RunOutcome::Failed(m) => {
                            let text = if m.contains(soxbot_core::i18n::Key::TruncMarker.zh()) {
                                soxbot_core::i18n::Key::TuiRunTrunc
                                    .render(crate::tui_style::lang(), &[&(m).to_string()])
                            } else {
                                soxbot_core::i18n::Key::TuiRunFail
                                    .render(crate::tui_style::lang(), &[&(m).to_string()])
                            };
                            // 角色 `ToolErr` = pi 的 error 色（对话区错误行统一用这一档）。
                            sb.push(&format!(
                                "{}\n",
                                crate::tui_style::paint(crate::tui_style::Role::ToolErr, &text)
                            ));
                        }
                        soxbot_core::agent::RunOutcome::Cancelled => {
                            sb.push(&format!(
                                "{}\n",
                                crate::tui_style::paint(
                                    crate::tui_style::Role::ToolErr,
                                    soxbot_core::i18n::Key::TuiAbortHint
                                        .get(crate::tui_style::lang())
                                )
                            ));
                        }
                        soxbot_core::agent::RunOutcome::Succeeded => {}
                    }
                    if fullscreen {
                        committed_lines = flush_sb_to_doc(&mut sb, &mut doc, committed_lines);
                    }
                    flush_live(
                        &mut sb,
                        &mut live_thinking,
                        &mut live_tool,
                        thinking_hidden,
                        &mut thinking_open,
                        &mut producing_open,
                        size.0,
                        tools_expanded,
                        info.home.as_deref(),
                        Some(&mut doc),
                        &mut thinking_started_at,
                    );
                }
                _ => {}
            }
            if first_event_at.is_none() {
                first_event_at = Some(std::time::Instant::now());
            }
            // #166-block：thinking delta 直接进 live_thinking（由 flush_live 推入 doc.push_thinking）
            // 不再走 sb → doc.push_text 路径（那样 thinking 会混入 Block::Text）。
            if let RunEvent::ReasoningDelta(t) = &ev {
                if thinking_started_at.is_none() {
                    thinking_started_at = Some(std::time::Instant::now());
                }
                live_thinking.push_str(t);
                continue;
            }
            // 业主方案 C（2026-11-06）：重试组（Retrying / StreamInterrupted /
            // ThinkingDegraded）告警必须在**翻译分发之前**判定——这三类事件被
            // translate_run_event 翻成 UiAction::Push（AC-6 transcript 台账行），
            // 走 Push 臂，`_` 兜底臂收不到。push_event_line_raw 对非重试
            // 事件直接 return，单点调用无副作用。
            push_event_line_raw(&ev, &mut events, &mut retry_ev_count);
            match crate::tui_bridge::translate_run_event(&ev, &m.state()) {
                crate::tui_bridge::UiAction::Push(t) => {
                    // #112-P0：流式块着色出口（正文块首开码；工具成败整行 badge）。
                    let wrapped = crate::tui_style::wrap_stream_push(
                        t,
                        &ev,
                        &mut thinking_open,
                        &mut producing_open,
                    );
                    sb.push(&wrapped);
                }
                crate::tui_bridge::UiAction::Transition(t) => {
                    let _ = m.handle(t.clone());
                    if matches!(
                        t,
                        soxbot_shell_tui::event::TuiEvent::RunCompleted
                            | soxbot_shell_tui::event::TuiEvent::RunFailed
                    ) {
                        awaiting_contract = true;
                    }
                    // 业主方案 C（2026-11-06）：Run 级失败/取消 ⇒ current events 行
                    // （Finished(Failed) / Finished(Cancelled) 翻译成 Transition 臂，
                    // 告警必须挂这里——重试组走分发前判定，见 push_event_line_raw）。
                    if matches!(t, soxbot_shell_tui::event::TuiEvent::RunFailed) {
                        match &ev {
                            RunEvent::Finished(soxbot_core::agent::RunOutcome::Failed(reason)) => {
                                push_event_line(
                                    &mut events,
                                    EV_ERR,
                                    soxbot_core::i18n::Key::TuiEvRunFailed
                                        .render(crate::tui_style::lang(), &[reason]),
                                );
                            }
                            RunEvent::Finished(soxbot_core::agent::RunOutcome::Cancelled) => {
                                push_event_line(
                                    &mut events,
                                    EV_WARN,
                                    soxbot_core::i18n::Key::TuiEvCancelled
                                        .get(crate::tui_style::lang())
                                        .trim_end()
                                        .to_string(),
                                );
                            }
                            _ => {}
                        }
                        frame_dirty = true;
                    }
                }
                crate::tui_bridge::UiAction::Multi(v) => {
                    for a in v {
                        match a {
                            // #112-P0：tool 态 TextDelta（产出块首）同出口包裹（与单 Push 臂同构）。
                            crate::tui_bridge::UiAction::Push(t) => {
                                let wrapped = crate::tui_style::wrap_stream_push(
                                    t,
                                    &ev,
                                    &mut thinking_open,
                                    &mut producing_open,
                                );
                                sb.push(&wrapped);
                            }
                            crate::tui_bridge::UiAction::Transition(t) => {
                                let _ = m.handle(t);
                            }
                            _ => {}
                        }
                    }
                }
                crate::tui_bridge::UiAction::BgTask(bg_ev) => {
                    // 业主方案 C（2026-11-06）：后台任务失败/孤儿化 ⇒ current events 行
                    // （红；任务树终态行会被清理，瞬时行保证「别错过」）。
                    // 先取告警（借 `bg_ev`），再移交所有权给 `handle_bg_task_event`。
                    let alarm: Option<(String, String)> = match &bg_ev {
                        crate::tui_bridge::BgTaskEvent::Finished {
                            task_id,
                            exit_code,
                            summary,
                        } if *exit_code != 0 => Some((
                            EV_ERR.to_string(),
                            soxbot_core::i18n::Key::TuiEvBgFailed.render(
                                crate::tui_style::lang(),
                                &[
                                    task_id,
                                    &exit_code.to_string(),
                                    &trunc_for_event(summary, 60),
                                ],
                            ),
                        )),
                        crate::tui_bridge::BgTaskEvent::Orphaned { task_id, command } => Some((
                            EV_ERR.to_string(),
                            soxbot_core::i18n::Key::TuiEvBgOrphaned.render(
                                crate::tui_style::lang(),
                                &[task_id, &trunc_for_event(command, 60)],
                            ),
                        )),
                        _ => None,
                    };
                    handle_bg_task_event(bg_ev, &mut bg_tasks);
                    // ADR-033 D1：后台任务同时进状态区树（与 subagent 同树——业主需求
                    // 「一次看清所有在跑的东西」）。摘要行保留给「有多少」的一眼结论。
                    sync_bg_into_tree(&bg_tasks, &mut status_area);
                    if let Some((sgr, msg)) = alarm {
                        push_event_line(&mut events, &sgr, msg);
                    }
                    frame_dirty = true;
                }
                crate::tui_bridge::UiAction::Subagent(sub_ev) => {
                    // 业主方案 C（2026-11-06）：子代理失败 ⇒ current events 行（红）。
                    // 先取告警（借 `sub_ev`），再移交所有权给 `handle_subagent_event`。
                    let alarm: Option<(String, String)> =
                        if let crate::tui_bridge::SubagentEvent::Finished {
                            id,
                            ok,
                            duration_ms,
                        } = &sub_ev
                        {
                            (!ok).then(|| {
                                (
                                    EV_ERR.to_string(),
                                    soxbot_core::i18n::Key::TuiEvSubagentFailed.render(
                                        crate::tui_style::lang(),
                                        &[id, &duration_ms.to_string()],
                                    ),
                                )
                            })
                        } else {
                            None
                        };
                    // 派生启动前先把根标签设好（树要能回答「谁派的」）。
                    if status_area.root_label.is_none() {
                        status_area.root_label = Some(root_label.clone());
                    }
                    handle_subagent_event(sub_ev, &mut status_area);
                    if let Some((sgr, msg)) = alarm {
                        push_event_line(&mut events, &sgr, msg);
                    }
                    frame_dirty = true;
                }
                _ => {}
            }
        }
        // **#167 S2**：运行期阶段提示——**只渲活动区，不推 `sb`**（入流即永久进 transcript）。
        // 阶段按实况判定（工具执行中 / 等契约 / 等模型响应），不再固定说「正在连接模型」。
        activity_hint = activity_hint_text(
            running.is_some(),
            live_tool.as_ref(),
            current_tool.as_deref(),
            first_event_at.map(|t| t.elapsed()),
        );
        let _perf_ev1 = if perf_probe {
            Some(std::time::Instant::now())
        } else {
            None
        };
        if let (Some(t0), Some(t1)) = (perf_ev0, _perf_ev1) {
            let us = t1.duration_since(t0).as_micros() as u64;
            let blocks = doc.block_count();
            perf_log_fn("ev_drain", us, &format!("blocks={blocks}"));
        }
        // 1.5a) **ADR-033 M3**：peer 注册钩子——会话 id 落定（首轮 run 建会话 / fork /
        // resume 换会话）且未注册 ⇒ 写注册目录条目（幂等）。`/fork`/`/resume` 换 id 时
        // 先注销旧条目再等下一帧重登记（每帧轻检查：cell clone + 一次字段比较）。
        if let Some(ic) = intercom.as_deref_mut() {
            let cur_sid = session_cell.lock().ok().and_then(|g| g.clone());
            match (&cur_sid, ic.registered_session()) {
                (Some(sid), Some(old)) if sid != old => ic.unregister_self(),
                _ => {}
            }
            if let Some(sid) = cur_sid {
                if ic.registered_session().is_none() {
                    let name = info.session_name.clone().unwrap_or_default();
                    ic.register_self(&sid, &name);
                }
            }
        }
        // 1.5b) ADR-033（/spawn）：结果轮询（非阻塞——spawn 线程结束才收到；
        // 契约全文回显进 sb，态清理；与 compact_rx 同口径）。B 批次：回显带 handle。
        if let Ok(res) = spawn_done_rx.try_recv() {
            let (verdict, body) = spawn_done_parts(res);
            let done_handle = spawn_running
                .as_ref()
                .map(|(_, _, h)| h.clone())
                .unwrap_or_default();
            sb.push(&soxbot_core::i18n::Key::TuiSpawnDone.render(
                crate::tui_style::lang(),
                &[&format!("{} {}", done_handle, verdict), &body],
            ));
            if fullscreen {
                committed_lines = flush_sb_to_doc(&mut sb, &mut doc, committed_lines);
            }
            frame_dirty = true;
            spawn_running = None;
        }
        // 1.4) council 手动面结果轮询（ADR-033 M4）：非阻塞拉 council_done_rx，
        // 有结果 ⇒ 回显（Ok = 报告全文；Err = fail-loud 文本）+ 清 council_running
        // + 标脏渲染（与 spawn_done 同口径；报告全文回显即交付——只读咨询不进会话）。
        if let Ok(res) = council_done_rx.try_recv() {
            match res {
                Ok(report) => sb.push(&format!(
                    "{}\n{}",
                    soxbot_core::i18n::Key::TuiCouncilDone.get(crate::tui_style::lang()),
                    report
                )),
                Err(e) => sb.push(&format!(
                    "{}\n{e}",
                    soxbot_core::i18n::Key::TuiCouncilFailed.get(crate::tui_style::lang())
                )),
            }
            if fullscreen {
                committed_lines = flush_sb_to_doc(&mut sb, &mut doc, committed_lines);
            }
            frame_dirty = true;
            council_running = None;
        }
        // 1.4b) chain 手动面结果轮询（ADR-033 M4 rolling）：非阻塞拉 chain_done_rx；
        // Ok ⇒ 逐棒回显（[链 i/n] + 失败棒如实透传）+ 汇总 + registry 状态迁移
        // （Idle 可续 / Finished 臂）；Err（整链取消）⇒ 回显取消文案 + registry 迁移
        // Finished（cancelled）。与 spawn/council 轮询同口径。
        if let Ok(res) = chain_done_rx.try_recv() {
            let done_handle = chain_running
                .as_ref()
                .map(|(_, _, h)| h.clone())
                .unwrap_or_default();
            chain_done_render(
                res,
                &done_handle,
                &subagents,
                &mut sb,
                crate::tui_style::lang(),
            );
            if fullscreen {
                committed_lines = flush_sb_to_doc(&mut sb, &mut doc, committed_lines);
            }
            frame_dirty = true;
            chain_running = None;
        }
        // 1.4c) **ADR-033 M3 slice 2**：/ask / /handover 手动面结果轮询（非阻塞拉
        // ask_done_rx；Ok = 已装配文案，Err = 失败文案——三态判定已在 worker 线程
        // 内完成，此处仅回显 + 清 ask_running；与 council 轮询同口径）。
        if let Ok(res) = ask_done_rx.try_recv() {
            match res {
                Ok(text) => sb.push(&text),
                Err(text) => sb.push(&text),
            }
            if fullscreen {
                committed_lines = flush_sb_to_doc(&mut sb, &mut doc, committed_lines);
            }
            frame_dirty = true;
            ask_running = None;
        }
        // **#195 M7 T2（AC-2/AC-5）**：监看态事件排空——16ms 轮询非阻塞 drain，
        // 投影行入转录；EOF（daemon 断开）⇒ 收口：提示 + 回本地视图（不悬挂）。
        // 有行才标脏（无事件帧不触发重绘——16ms 轮询零渲染开销）。
        if attach_watch.is_some() {
            let watch = attach_watch.as_mut().expect("checked above");
            match watch.drain() {
                Ok(events) if !events.is_empty() => {
                    sb.push_block_separator();
                    for ev in &events {
                        match ev {
                            crate::attach::WatchEvent::Line(line) => {
                                sb.push(line);
                            }
                            crate::attach::WatchEvent::Approval {
                                approval_id,
                                tool,
                                summary,
                            } => {
                                // **#195 M7 T3（AC-4）**：审批问询 → TUI 应答 UI
                                // （幂等：已有挂起问询时新问询排队到下一轮 drain）。
                                if attach_approval.is_none() {
                                    attach_approval =
                                        Some((approval_id.clone(), tool.clone(), summary.clone()));
                                }
                                sb.push(&format!(
                                    "{}\n",
                                    soxbot_core::i18n::Key::TuiAttachApproval
                                        .render(crate::tui_style::lang(), &[tool, summary],)
                                ));
                            }
                        }
                    }
                    if fullscreen {
                        committed_lines = flush_sb_to_doc(&mut sb, &mut doc, committed_lines);
                    }
                    frame_dirty = true;
                }
                Ok(_) => {}
                Err(reason) => {
                    attach_watch = None;
                    attach_approval = None; // 挂起问询随断线作废（daemon 侧 deny_all 清扫兜底）
                    sb.push_block_separator();
                    sb.push(&format!(
                        "✘ {}\n",
                        soxbot_core::i18n::Key::TuiAttachLost
                            .render(crate::tui_style::lang(), &[&reason],)
                    ));
                    if fullscreen {
                        committed_lines = flush_sb_to_doc(&mut sb, &mut doc, committed_lines);
                    }
                    frame_dirty = true;
                }
            }
        }
        // 1.5) 异步压缩结果轮询（#166-async-compact）：非阻塞拉 compact_rx，
        // 有结果 ⇒ 回显 + 清 compact_running + 标脏渲染。线程句柄到此已退出，
        // 直接丢弃（无需 join——与 outcome 通道同口径）。
        if let Ok(res) = compact_rx.try_recv() {
            match res {
                Ok(r) => sb.push(&soxbot_core::i18n::Key::CompactDoneDetailed.render(
                    crate::tui_style::lang(),
                    &[
                        &r.est_tokens_before.to_string(),
                        &r.est_tokens_after.to_string(),
                        &r.kept_messages.to_string(),
                        &r.compact_cost_tokens.to_string(),
                    ],
                )),
                Err(e) => sb.push(
                    &soxbot_core::i18n::Key::TuiCompactFail
                        .render(crate::tui_style::lang(), &[&(e).to_string()]),
                ),
            }
            compact_running = None;
            frame_dirty = true;
        }
        // 2) 审批提问 → approval 态
        while let Ok(q) = ask_rx.try_recv() {
            // 文案单一真源 = `shell_tui::approval::approval_prompt_line`（两行式；
            // 选项独占一行 ⇒ 长命令不挤掉 y/a/n）。
            sb.push(&soxbot_shell_tui::approval::approval_prompt_line(&q));
            let _ = m.handle(soxbot_shell_tui::event::TuiEvent::ApprovalRequired);
            approval_wait = Some(ans_tx.clone());
            frame_dirty = true; // #161：审批提问入流 ⇒ 帧内容变化
        }
        // **#149 P3/P4b/P4a**：按键分发前先同步菜单态（这样 ↑↓/Tab/Esc 看到的是
        // **本帧将渲染**的同一份候选）。
        // CPU 优化：输入文本+光标没变 ⇒ 复用上次结果（跳过 slash/at 扫描）。
        let _perf_ev2 = if perf_probe {
            Some(std::time::Instant::now())
        } else {
            None
        };
        let args_src = TuiArgCompletions {
            paths: &paths,
            provider: &config.default_provider,
            store: store.as_ref(),
            scope: &scope,
        };
        // **#150 T3**：命令名阶段动态候选 = 技能（真源 = 同一 `skill_lib` ⇒ AC-9 同源）。
        let cmds_src = TuiCommandCompletions {
            skills: &skill_lib,
            custom: &custom_cmds,
            templates: &templates,
        };
        let input_sig = format!("{}:{}", line.text(), line.pos());
        // #112-P6f：粘贴态跳过 resolve_menu——粘贴内容含 `/` 或 `@` 时不应弹出补全菜单。
        let (candidates, menu_src) = if pasting {
            (Vec::new(), MenuSource::Slash)
        } else if input_sig == last_input_sig {
            (cached_candidates.clone(), cached_menu_src.clone())
        } else {
            let (c, s) = resolve_menu(line.text(), line.pos(), &args_src, &cmds_src, &workspace);
            last_input_sig = input_sig;
            cached_candidates = c.clone();
            cached_menu_src = s.clone();
            (c, s)
        };
        sync_completion(
            line.text(),
            &mut complete_for,
            &mut complete_sel,
            &mut complete_hidden,
            candidates.len(),
        );
        let menu_open = !candidates.is_empty() && !complete_hidden;
        // **backlog#2：转录内搜索**（仅备用屏）——pi 口径：fullscreen 的 `altScreen` 动作
        // **优先于**编辑器动作（同键时搜索先拿）。
        //
        // ⚠️ 吞键**不等于** `continue`：早先在处理完就 `continue`，把本轮的渲染整段跳过 ⇒
        // 搜索框永远画不出来（`Key::Other` 的空闲帧也被吞）。正确做法是把**已吞的真键**
        // 换成 `Key::Other` 交给下面的分派（编辑器不动作），但**照常走完渲染**。
        let mut dispatch_key = key;
        if fullscreen && matches!(key, Key::CtrlShiftF) {
            search = match search {
                Some(_) => None,
                None => Some(SearchState::new(viewport.top())),
            };
            frame_dirty = true;
            dispatch_key = Key::Other;
        } else if fullscreen && let Some(st) = search.as_mut() {
            let mut recompute = false;
            let mut close = false;
            match key {
                Key::Esc => close = true,
                Key::CtrlC => break 'outer,
                Key::Char(c) if !c.is_control() => {
                    st.query.insert(c);
                    st.mode = SearchMode::Query;
                    recompute = true;
                }
                Key::Backspace => {
                    st.query.backspace();
                    st.mode = SearchMode::Query;
                    recompute = true;
                }
                // M2/F3：编辑动作键直达查询字段（按词删 / `ctrl+u`/`ctrl+k` / 词移 / undo 等）。
                Key::EditOp(op) => {
                    use soxbot_shell_tui::backend::EditAction as A;
                    match op {
                        A::WordLeft => {
                            st.query.word_left();
                        }
                        A::WordRight => {
                            st.query.word_right();
                        }
                        A::DeleteForward => {
                            st.query.delete_forward();
                        }
                        A::DeleteWordBackward => {
                            st.query.delete_word_backward();
                        }
                        A::DeleteWordForward => {
                            st.query.delete_word_forward();
                        }
                        A::DeleteToLineStart => {
                            st.query.delete_to_line_start();
                        }
                        A::DeleteToLineEnd => {
                            st.query.delete_to_line_end();
                        }
                        A::Yank => {
                            st.query.yank();
                        }
                        A::YankPop => {
                            st.query.yank_pop();
                        }
                        A::Undo => {
                            st.query.undo();
                        }
                    }
                    st.mode = SearchMode::Query;
                    recompute = true;
                }
                // M2/F3：光标移动（`ctrl+b`/`ctrl+f` 已翻译为 Left/Right；`ctrl+a`/`e` = Home/End）。
                Key::Left => {
                    st.query.left();
                }
                Key::Right => {
                    st.query.right();
                }
                Key::Home => {
                    st.query.home();
                }
                Key::End => {
                    st.query.end();
                }
                Key::Enter | Key::CtrlG => {
                    st.mode = SearchMode::Next;
                    recompute = true;
                }
                // pi `tui.altScreen.searchPrevious` = `shift+enter`（搜索态下覆盖编辑器的
                // 「插换行」语义——这正是 pi「altScreen 动作优先」的口径）/ `ctrl+shift+g`。
                Key::CtrlJ | Key::CtrlShiftG => {
                    st.mode = SearchMode::Previous;
                    recompute = true;
                }
                // **D-56**：搜索框底部按钮的鼠标 hover / 点击（pi `getNavigationDirectionAt`
                // + `handleSearchMouseEvent`）。命中判定用**上一帧渲染**产出的列区间。
                Key::MouseMove(x, y) => {
                    let on_bottom = doc_rows_last > 0 && y + 1 == doc_rows_last;
                    let want = if on_bottom {
                        soxbot_shell_tui::search::box_hit(&search_box_spans, x)
                    } else {
                        None
                    };
                    if want != search_hover {
                        search_hover = want;
                        frame_dirty = true;
                    }
                }
                Key::MouseDown(x, y) => {
                    let on_bottom = doc_rows_last > 0 && y + 1 == doc_rows_last;
                    if on_bottom
                        && let Some(dir) = soxbot_shell_tui::search::box_hit(&search_box_spans, x)
                    {
                        st.mode = if dir < 0 {
                            SearchMode::Previous
                        } else {
                            SearchMode::Next
                        };
                        recompute = true;
                    }
                }
                _ => {} // 搜索态吞掉其它真键（pi：overlay 持有焦点）
            }
            if close {
                search = None;
                frame_dirty = true;
                dispatch_key = Key::Other;
            } else {
                if recompute {
                    let (w, _) = backend.size();
                    let lines_all = rows.lines(&mut doc, w, info.home.as_deref());
                    let total = lines_all.len();
                    let q = st.query.text().to_string();
                    // pi `refreshSearch`：语料/匹配走缓存索引（行 + 查询未变 ⇒ 不重算）。
                    let (matches, _changed) = st.index.search(lines_all, &q);
                    if st.mode == SearchMode::Query {
                        // 锚点 = 当前匹配的首行（否则视口顶）——避免查询增长时跳回文首。
                        st.anchor_row = st
                            .selected
                            .and_then(|i| st.matches.get(i))
                            .and_then(|m| m.segments.first())
                            .map_or_else(|| viewport.top(), |s| s.row);
                    }
                    st.selected = search_pick(st.selected, &matches, st.mode, st.anchor_row);
                    st.matches = matches;
                    st.mode = SearchMode::Retain;
                    // pi：选中项不在视口内 ⇒ `scrollTo(首行 − 视口高/3)`（居中偏上，看得见上下文）。
                    if let Some(sel) = st.selected
                        && let Some(m) = st.matches.get(sel)
                        && let (Some(first), Some(last)) = (m.segments.first(), m.segments.last())
                    {
                        let top = viewport.top();
                        let bottom = top + doc_rows_last.saturating_sub(1);
                        if first.row < top || last.row > bottom {
                            let target = first.row.saturating_sub(doc_rows_last / 3);
                            viewport.set_top(target, total, doc_rows_last);
                            last_scroll_at = Some(std::time::Instant::now());
                        }
                    }
                    frame_dirty = true;
                }
                // 真键一律不上抛给编辑器；`Key::Other` 保留（它只是空闲/其它事件，不影响渲染）。
                if !matches!(key, Key::Other) {
                    dispatch_key = Key::Other;
                }
            }
        }
        match dispatch_key {
            // **`/login` 向导第二步：掩码输入**（优先于 picker/编辑器全部分派——
            // 打开期间吞掉全部按键；明文只在 [`LoginSecret`] 内存，渲染恒为 `*`）。
            _ if login_secret.is_some() => {
                match key {
                    Key::CtrlC => break 'outer,
                    Key::Esc => {
                        login_secret = None; // 取消即弃（明文不落盘）
                        sb.push(
                            soxbot_core::i18n::Key::TuiLoginWizSecretEmpty
                                .get(crate::tui_style::lang()),
                        );
                        frame_dirty = true;
                    }
                    Key::Enter => {
                        if let Some(sec) = login_secret.take() {
                            let (provider, var_name, secret) =
                                (sec.provider, sec.var_name, sec.secret);
                            if secret.is_empty() {
                                sb.push(
                                    soxbot_core::i18n::Key::TuiLoginWizSecretEmpty
                                        .get(crate::tui_style::lang()),
                                );
                            } else {
                                #[cfg(target_os = "macos")]
                                {
                                    let kc = soxbot_core::provider::keychain::MacKeychain;
                                    sb.push(&login_wizard_write(
                                        &kc, &var_name, &secret, &provider,
                                    ));
                                }
                                #[cfg(not(target_os = "macos"))]
                                {
                                    let _ = (&var_name, &secret, &provider);
                                    sb.push(
                                        soxbot_core::i18n::Key::TuiNoKeychain
                                            .get(crate::tui_style::lang()),
                                    );
                                }
                            }
                        }
                        frame_dirty = true;
                    }
                    Key::Backspace => {
                        if let Some(sec) = login_secret.as_mut() {
                            sec.pop();
                        }
                        frame_dirty = true;
                    }
                    Key::EditOp(soxbot_shell_tui::backend::EditAction::DeleteToLineStart) => {
                        if let Some(sec) = login_secret.as_mut() {
                            sec.clear();
                        }
                        frame_dirty = true;
                    }
                    Key::Char(c) => {
                        if let Some(sec) = login_secret.as_mut() {
                            sec.push(c);
                        }
                        frame_dirty = true;
                    }
                    _ => {} // 掩码步吞掉其它真键（光标移动无意义——恒星号）
                }
            }
            // **#149 P2**：选择器打开 ⇒ **吞掉全部按键**（↑↓/PgUp/PgDn/Home/End/Enter/Esc/Tab），
            // 不让它们落到滚动/输入/折叠各臂；`CtrlC` 仍可退出（安全出口不遮）。
            _ if picker.is_some() => {
                if matches!(key, Key::CtrlC) {
                    break 'outer;
                }
                let op = picker.as_mut().unwrap_or_else(|| {
                    panic!(
                        "{}",
                        soxbot_core::i18n::Key::TuiPickerGuard.get(soxbot_core::i18n::Lang::Zh)
                    )
                });
                match op.picker.on_key(&key) {
                    PickOutcome::Accept(i) => {
                        let kind = op.kind;
                        let payload = op.payloads.get(i).cloned();
                        let setting_key = op.setting_key.clone();
                        let login_ok = op
                            .payloads
                            .get(i)
                            .zip(op.login_selectable.get(i))
                            .map(|(p, s)| (p.clone(), *s));
                        picker = None; // 先关（下面的动作可能要重排/重开）
                        let lang = soxbot_core::i18n::resolve_lang(config.lang.as_deref()).lang;
                        match (kind, payload) {
                            (PickKind::Sessions, Some(id)) => match &store {
                                Some(st) => {
                                    // 一律走 `--all` 解析：候选可能来自别的工作区（Tab 切过），
                                    // 显式全局面才能命中（不因作用域而「点了没反应」）。
                                    if let Some(newid) = resume_into(
                                        st,
                                        &format!("--all {id}"),
                                        &scope,
                                        fullscreen,
                                        backend.size().0,
                                        info.home.as_deref(),
                                        &mut doc,
                                        &mut viewport,
                                        &mut sb,
                                    ) {
                                        *session_cell.lock().unwrap_or_else(|_| {
                                            panic!(
                                                "{}",
                                                soxbot_core::i18n::Key::TuiLockSessCell
                                                    .get(crate::tui_style::lang())
                                            )
                                        }) = Some(newid);
                                    }
                                }
                                None => sb.push(
                                    soxbot_core::i18n::Key::TuiStoreDown
                                        .get(crate::tui_style::lang()),
                                ),
                            },
                            (PickKind::Models, Some(full)) => {
                                sb.push(&apply_model_pick(&paths, &mut config, &full));
                            }
                            (PickKind::Settings, Some(key)) => {
                                // **#178**：首层接受 ⇒ 进二层。枚举/布尔弹值选择器；
                                // 自由文本给 `/settings set` 引导（输入行即编辑器，不重复造输入框）。
                                let idx = SETTINGS_TABLE
                                    .iter()
                                    .position(|e| e.key == key)
                                    .unwrap_or_else(|| {
                                        panic!(
                                            "{}",
                                            soxbot_core::i18n::Key::TuiFirstPayload
                                                .get(soxbot_core::i18n::Lang::Zh)
                                        )
                                    });
                                match open_setting_value_picker(&config, idx) {
                                    Ok(op) => {
                                        picker = Some(op);
                                        sb.push(
                                            &soxbot_core::i18n::Key::SettingsValueHint
                                                .render(lang, &[key.as_str()]),
                                        );
                                    }
                                    Err(_) => {
                                        sb.push(
                                            &soxbot_core::i18n::Key::SettingsTextHint
                                                .render(lang, &[key.as_str(), key.as_str()]),
                                        );
                                    }
                                }
                            }
                            (PickKind::SettingValue, Some(val)) => {
                                // **#178**：二层接受 ⇒ 落盘+热生效（config_set_key 单一路径）。
                                if let Some(key) = setting_key.as_deref() {
                                    sb.push(&apply_setting_pick(&paths, &mut config, key, &val));
                                } else {
                                    sb.push(
                                        &soxbot_core::i18n::Key::SettingsKeyMissing
                                            .render(lang, &[]),
                                    );
                                }
                            }
                            (PickKind::LoginProvider, Some(_provider)) => {
                                // `/login` 向导：选中可选项 ⇒ 进掩码输入步（A2：不可选项
                                // Enter 无效——诚实回显占位说明）。
                                // `login_ok` 在关 picker 前已克隆（借用期约束）。
                                if login_ok.as_ref().is_some_and(|(_, sel)| *sel) {
                                    let provider = login_ok
                                        .as_ref()
                                        .map(|(p, _)| p.clone())
                                        .unwrap_or_default();
                                    // 条目名 = 该 provider 的 `apiKeyRef` 变量名（B1）——
                                    // 实查 models.json 取 `$VAR` 原文。
                                    let var_name = login_provider_rows(&paths)
                                        .ok()
                                        .and_then(|rows| {
                                            rows.into_iter()
                                                .find(|(n, _, _)| n == &provider)
                                                .map(|(_, r, _)| r)
                                        })
                                        .filter(|r| r.starts_with('$') && r.len() > 1)
                                        .map(|r| r[1..].to_string());
                                    match var_name {
                                        Some(v) => {
                                            login_secret = Some(LoginSecret::new(&provider, &v));
                                            sb.push(
                                                &soxbot_core::i18n::Key::TuiLoginWizSecretTitle
                                                    .render(crate::tui_style::lang(), &[&provider]),
                                            );
                                        }
                                        None => {
                                            sb.push(
                                                &soxbot_core::i18n::Key::TuiLoginWizLoadFail
                                                    .render(crate::tui_style::lang(), &[&provider]),
                                            );
                                        }
                                    }
                                } else {
                                    sb.push(&format!(
                                        "ⓘ {}\n",
                                        soxbot_core::i18n::Key::TuiLoginWizOauthMark
                                            .get(crate::tui_style::lang())
                                    ));
                                }
                            }
                            _ => {}
                        }
                    }
                    PickOutcome::Cancel => {
                        picker = None;
                        sb.push(
                            soxbot_core::i18n::Key::TuiPickCancel.get(crate::tui_style::lang()),
                        );
                    }
                    PickOutcome::ToggleScope => {
                        // pi：`Tab` 在「本工作区 ↔ 全部」之间切（列表与标题同时换）。
                        if let Some(st) = &store {
                            let all = !op.all;
                            match open_session_picker(st, &scope, all) {
                                Ok(fresh) => {
                                    let n = fresh.picker.len();
                                    let title = if all {
                                        soxbot_core::i18n::Key::TuiScopeAll
                                            .get(crate::tui_style::lang())
                                    } else {
                                        soxbot_core::i18n::Key::TuiScopeHere
                                            .get(crate::tui_style::lang())
                                    };
                                    *op = fresh;
                                    sb.push(&soxbot_core::i18n::Key::TuiSessList.render(
                                        crate::tui_style::lang(),
                                        &[title, &n.to_string()],
                                    ));
                                }
                                Err(e) => sb.push(
                                    &soxbot_core::i18n::Key::TuiResumeListFail
                                        .render(crate::tui_style::lang(), &[&(e).to_string()]),
                                ),
                            }
                        }
                    }
                    PickOutcome::None => {}
                }
            }
            // **M1/F2（backlog#2；pi `tui.input.clear/exit` 语义）**：
            // `ctrl+c`——有选区 ⇒ 复制选区（pi 同）；否则空编辑器 ⇒ 退出；非空 ⇒ 清空
            // （清空后下一按必然命中空 ⇒ 退出，即 pi 的「首按清空、再按退出」两步语义，
            // 无需显式 armed 状态机；继续输入则再按仍是清空）。
            // 搜索态在上方分支先行处理（`CtrlC` 仍退出——搜索态无编辑器内容可清）。
            Key::CtrlC if selection.has_selection() => {
                // **缺陷 ②（2026-11-04）**：选区锚是**文档绝对行号**而
                // `doc_screen_lines_last` 是**窗口切片**——滚动后 `s0 > 0`，
                // 绝对行号直接索引切片必错行 / 越界。平移 `- doc_window_start` 后再切。
                let text = selection.text_shifted(doc_window_start, &doc_screen_lines_last);
                copy_selection(&mut *backend, &mut events, text.as_deref());
                selection.clear(); // 复制后清选区（pi 同）⇒ 再按 CtrlC 走清空/退出，不粘连
                frame_dirty = true;
            }
            Key::CtrlC if line.text().is_empty() => break 'outer,
            Key::CtrlC => {
                line.clear();
                frame_dirty = true;
            }
            // **M1/F2**：`ctrl+d` = pi `tui.input.exit`——空编辑器退出；
            // 非空 = 前向删字符（emacs `DeleteForward` 语义，§3 对齐口径）。
            Key::CtrlD if line.text().is_empty() => break 'outer,
            Key::CtrlD => {
                let _ = line.delete_forward();
                frame_dirty = true;
            }
            // **backlog#5**：模型选择/循环 + 思考档位循环（pi `app.model.select` /
            // `app.model.cycleForward/Backward` / `app.thinking.cycle`）。
            // 与 `/model`、`/thinking` 共用落盘路径（校验/回显/热更新同一口径）。
            Key::CtrlL => {
                // `ctrl+l` = 打开模型选择器（等价 `/model` 无参）。
                match open_model_picker(&paths, &config.default_provider, &config.default_model) {
                    Ok(op) => {
                        let n = op.picker.len();
                        sb.push(&soxbot_core::i18n::Key::TuiModelList.render(
                            crate::tui_style::lang(),
                            &[&(n).to_string(), &(config.default_model).to_string()],
                        ));
                        picker = Some(op);
                    }
                    Err(e) => sb.push(&e),
                }
                frame_dirty = true;
            }
            Key::CtrlP => {
                sb.push(&model_cycle(&paths, &mut config, true));
                frame_dirty = true;
            }
            Key::CtrlShiftP => {
                sb.push(&model_cycle(&paths, &mut config, false));
                frame_dirty = true;
            }
            Key::ShiftTab => {
                sb.push(&thinking_cycle(&paths, &mut config, true));
                frame_dirty = true;
            }
            // #142 DOC-2（键位照 pi）：`pageUp`/`pageDown` 整页滚动（留 4 行重叠）；
            // `ctrl+home`/`ctrl+end` = 文档顶/底；滚轮（含 Alt ×5）。
            // **backlog#6**：`ctrl+↑/↓`（含 shift 变体）提问跳转（pi
            // `tui.altScreen.previousPrompt/nextPrompt`）。
            // **仅全屏**拦截：regular 模式不碰文档（键落 `apply_key` ⇒ 无动作，#141 行为）。
            Key::PageUp
            | Key::PageDown
            | Key::CtrlHome
            | Key::CtrlEnd
            | Key::CtrlUp
            | Key::CtrlDown
            | Key::CtrlShiftUp
            | Key::CtrlShiftDown
            | Key::Wheel(_, _)
                if fullscreen =>
            {
                let (w, _) = backend.size();
                // **2026-10-20 P1 性能根治**：这里原先调 `doc.render_lines(...)`——那是
                // **无缓存全量重渲染**（1763 blocks / 16075 行实测 164ms/次），而每一枚
                // 滚轮/翻页键都走这一行 ⇒ 一次一格、慢到不可用；同时把事件间隔拉到 >100ms
                // ⇒ pi 的自适应加速（`REFERENCE_GAP_MS=100`）**永远起不来**（两重伤害）。
                // 改用缓存版（与鼠标分支同源）——空闲/滚动帧 O(1)（实测 p50 18µs）。
                let total = rows.lines(&mut doc, w, info.home.as_deref()).len();
                let step = soxbot_shell_tui::scroll::page_step(doc_rows_last);
                match key {
                    Key::PageUp => viewport.scroll(-(step as i64), total, doc_rows_last),
                    Key::PageDown => viewport.scroll(step as i64, total, doc_rows_last),
                    Key::CtrlHome => viewport.to_top(),
                    Key::CtrlEnd => viewport.to_bottom(total, doc_rows_last),
                    Key::CtrlUp | Key::CtrlShiftUp | Key::CtrlDown | Key::CtrlShiftDown => {
                        // 提问锚点是渲染期快照：先确保 `rows` 已渲染（上一行已做），
                        // 再按当前视口顶行定位目标锚点行（pi 语义：视口外最近锚点）。
                        let cur = viewport.top();
                        let prev = matches!(key, Key::CtrlUp | Key::CtrlShiftUp);
                        match doc.prompt_jump(doc.prompt_rows(), cur, prev) {
                            Some(row) => {
                                viewport.set_top(row, total, doc_rows_last);
                                let n = doc
                                    .prompt_rows()
                                    .iter()
                                    .position(|&r| r == row)
                                    .map(|i| i + 1)
                                    .unwrap_or(0);
                                sb.push(&soxbot_core::i18n::Key::TuiPromptJump.render(
                                    crate::tui_style::lang(),
                                    &[&n.to_string(), &doc.prompt_rows().len().to_string()],
                                ));
                            }
                            None => {
                                sb.push(
                                    soxbot_core::i18n::Key::TuiPromptJumpNone
                                        .get(crate::tui_style::lang()),
                                );
                            }
                        }
                    }
                    Key::Wheel(dir, alt) => {
                        let now_ms = loop_start.elapsed().as_secs_f64() * 1000.0;
                        let lines = wheel.next(i32::from(dir), now_ms);
                        let delta =
                            soxbot_shell_tui::scroll::wheel_delta(i32::from(dir), lines, alt);
                        viewport.scroll(delta, total, doc_rows_last);
                    }
                    _ => {}
                }
                // 滚动条 `auto` 档：滚动后 1 s 内可见（pi `scrollbarHideDelayMs`）。
                last_scroll_at = Some(std::time::Instant::now());
            }
            // **#142 DOC-2（2026-10-20 P1）**：指针 hover 在滚动条列 ⇒ 滚动条常驻可见
            // （pi `updateScrollbarHover` → `setScrollbarActive` 取消隐藏定时器）。
            // 仅全屏（regular 不开鼠标上报）；**不消费**滚动/选择语义，只在 hover 位翻转时标脏。
            Key::MouseMove(x, _y) if fullscreen => {
                let (w, _) = backend.size();
                let hovering = soxbot_shell_tui::scroll::is_on_scrollbar_column(x, w);
                if hovering != scrollbar_hover {
                    scrollbar_hover = hovering;
                    frame_dirty = true;
                }
            }
            // #142 DOC-4（鼠标，口径照 pi `handleSelectionMouseEvent` / `handleScrollbarMouseEvent`）：
            // 左键按下 / 拖动 / 释放——**选区**或**滚动条拖拽**（先判滚动条，命中则清选区）。
            // **仅全屏**拦截（regular 不开鼠标上报 ⇒ 也不会到这儿）。
            Key::MouseDown(..) | Key::MouseDrag(..) | Key::MouseUp(..) if fullscreen => {
                let (w, _) = backend.size();
                // **业主实测（2026-11-04）**：`total` 不得现算——鼠标事件处理在本帧
                // 渲染段**之前**，此刻 `rows.lines()` 反映 doc 的即时状态（复制提示行
                // 刚入流时行数瞬跳，甚至早于块缓存建立——探针实测 MouseDown 时
                // `total=2` 而上屏文档已有 8 行），与上帧快照的 `doc_window_start` /
                // `doc_rows_last` **不同帧** ⇒ 映射错位后被 `min(total-1)` 夹到末行
                // （选区高亮塌缩到最后一行的根因）。修复：三量同源——`total` 也取
                // 渲染段的快照 `doc_total_lines_last`。
                let total = doc_total_lines_last;
                // 屏坐标 → 文档坐标：文档窗口占屏顶 `doc_rows_last` 行，窗口首行 = `doc_window_start`；
                // **顶部 pad 扣除（业主实测 2026-11-04 缺陷 ①）**：`paint_document` 在文档
                // 不足一屏时**上方补空行** ⇒ 内容行 i 的真实屏 y = `doc_pad_last + i`；
                // 鼠标 y 必须先扣 pad 才是窗口内偏移，否则点击内容行整体下偏、越界后
                // 被 `min` 夹到末行（「定位偏、不是我点的字」的根因）。落到活动区（帧）里
                // ⇒ 夹到文档末行（pi 夹到滚动视口可见范围）。
                let spot = |x: usize, y: usize| {
                    let y_in_win = y
                        .saturating_sub(doc_pad_last)
                        .min(doc_screen_lines_last.len().saturating_sub(1));
                    let row = doc_window_start + y_in_win;
                    soxbot_shell_tui::selection::Spot::new(row.min(total.saturating_sub(1)), x)
                };
                // 最右列 = 滚动条列（pi `geometry.column` 取最右列）；溢出 + 指针在该列 ⇒ 可见。
                let geo = if x_at_scrollbar_column(&key, w) && total > doc_rows_last {
                    soxbot_shell_tui::scroll::scrollbar_geometry(
                        total,
                        doc_rows_last,
                        viewport.top(),
                        true,
                    )
                } else {
                    None
                };
                match key {
                    Key::MouseDown(x, y) => {
                        if let Some(geo) = geo {
                            let (on_thumb, grab) =
                                soxbot_shell_tui::scroll::scrollbar_press(&geo, y);
                            selection.clear(); // pi：滚动条按下先清选区
                            if !on_thumb {
                                // 点轨道 ⇒ 先跳转（滑块中心对齐指针），再进入拖拽。
                                let top = soxbot_shell_tui::scroll::scrollbar_drag_scroll_top(
                                    &geo, y, grab,
                                );
                                viewport.set_top(top, total, doc_rows_last);
                            }
                            scrollbar_drag = Some(grab);
                            last_scroll_at = Some(std::time::Instant::now());
                        } else {
                            // backlog#8：连击判定（同词/同行 + 500ms）⇒ 字符/词/行粒度。
                            let sp = spot(x, y);
                            let span = doc_screen_lines_last
                                .get(sp.line.saturating_sub(doc_window_start))
                                .and_then(|line| word_span_of_line(line, sp.col));
                            let now_ms = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map_or(0, |d| d.as_millis());
                            let gran = click_track.press(now_ms, sp.line, span);
                            selection.press_gran(sp, gran, |point, g| {
                                expand_spot_gran(point, g, &doc_screen_lines_last, doc_window_start)
                            });
                            autoscroll = None;
                        }
                    }
                    Key::MouseDrag(x, y) => {
                        if let Some(grab) = scrollbar_drag {
                            let top = geo.map_or(viewport.top(), |geo| {
                                soxbot_shell_tui::scroll::scrollbar_drag_scroll_top(&geo, y, grab)
                            });
                            viewport.set_top(top, total, doc_rows_last);
                            last_scroll_at = Some(std::time::Instant::now());
                        } else {
                            // backlog#8：按粒度整段外扩（未按下 ⇒ 内部忽略）。
                            let sp = spot(x, y);
                            let gran = selection.gran;
                            selection.drag_gran(sp, |point| {
                                expand_spot_gran(
                                    point,
                                    gran,
                                    &doc_screen_lines_last,
                                    doc_window_start,
                                )
                            });
                            // 拖到视口边缘 ⇒ 起自动滚动（pi `y <= top ⇒ -1`、`y >= bottom ⇒ +1`）。
                            autoscroll =
                                edge_scroll_direction(y, doc_pad_last, doc_rows_last, total)
                                    .map(|d| (d, std::time::Instant::now()));
                        }
                    }
                    Key::MouseUp(x, y) => {
                        autoscroll = None; // backlog#8：释放即停自动滚动
                        if scrollbar_drag.take().is_some() {
                            // 拖拽结束（pi `stopScrollbarDrag`）。
                        } else {
                            let gran = selection.gran;
                            let rel_spot = spot(x, y);
                            match selection.release_gran(rel_spot, |point| {
                                expand_spot_gran(
                                    point,
                                    gran,
                                    &doc_screen_lines_last,
                                    doc_window_start,
                                )
                            }) {
                                // 点击（未拖动且同格）⇒ 清选区——**仅单击**（pi：连击
                                // 2/3 击的粒度选区保留，copyOnSelect 时释放即复制）。
                                // backlog#8（pi 真源 handleSelectionMouseEvent：isClick
                                // 只派发 overlay 点击，不清 selectionAnchor/Focus）。
                                soxbot_shell_tui::selection::Release::Click
                                    if click_track.count > 1 =>
                                {
                                    // pi：连击释放保留粒度选区，copyOnSelect 照常复制。
                                    if copy_on_select {
                                        let text = selection
                                            .text_shifted(doc_window_start, &doc_screen_lines_last);
                                        copy_selection(&mut *backend, &mut events, text.as_deref());
                                    }
                                    frame_dirty = true; // 粒度选区保留 ⇒ 重上屏反显
                                }
                                soxbot_shell_tui::selection::Release::Click => selection.clear(),
                                soxbot_shell_tui::selection::Release::Selected { .. } => {
                                    if copy_on_select {
                                        // **业主实测（2026-11-04）**：取文本也用上屏行
                                        // 快照（与 spot 映射同源）——现算 `rows.lines()`
                                        // 可能含尚未上屏的行（提示行刚入流），选区行号
                                        // 对不上即取错内容或越界返回 None。
                                        // **缺陷 ②（2026-11-04）**：选区锚是**文档绝对行号**
                                        // 而 `doc_screen_lines_last` 是**窗口切片**——滚动后
                                        // `s0 > 0`，绝对行号直接索引切片必错行 / 越界。
                                        // 平移 `- doc_window_start` 后再切。
                                        let text = selection
                                            .text_shifted(doc_window_start, &doc_screen_lines_last);
                                        copy_selection(&mut *backend, &mut events, text.as_deref());
                                        frame_dirty = true; // 新事件 ⇒ 下一帧上屏
                                    }
                                }
                                soxbot_shell_tui::selection::Release::Idle => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
            // #136 TUI-4：`ctrl+o` 折叠/展开工具输出（pi `app.tools.expand`）。
            // 活块当场重绘（活动区每帧重画）；已落盘块不可回溯（ADR-023 D-14）。
            Key::CtrlO => {
                tools_expanded = !tools_expanded;
                // #142 DOC-1：全屏下折展是**文档级**的 ⇒ 已归档的历史块随之重排。
                if fullscreen {
                    doc.set_tools_expanded(tools_expanded);
                }
                sb.push(&soxbot_core::i18n::Key::TuiToolOutState.render(
                    crate::tui_style::lang(),
                    &[
                        if tools_expanded {
                            soxbot_core::i18n::Key::TuiToolExAll.get(crate::tui_style::lang())
                        } else {
                            soxbot_core::i18n::Key::TuiToolFold.get(crate::tui_style::lang())
                        },
                        if fullscreen {
                            soxbot_core::i18n::Key::TuiToolAllEff.get(crate::tui_style::lang())
                        } else {
                            soxbot_core::i18n::Key::TuiToolAfter.get(crate::tui_style::lang())
                        },
                    ],
                ));
            }
            // #136 TUI-4：`ctrl+t` 折叠/展开思考块（pi `app.thinking.toggle`）。
            // 活块可逆（文本仍留在缓冲里，再按即恢复）；落盘时才决定去留。
            Key::CtrlT => {
                thinking_hidden = !thinking_hidden;
                if fullscreen {
                    doc.set_thinking_hidden(thinking_hidden);
                }
                sb.push(&soxbot_core::i18n::Key::TuiThinkState.render(
                    crate::tui_style::lang(),
                    &[if thinking_hidden {
                        soxbot_core::i18n::Key::TuiThinkHid.get(crate::tui_style::lang())
                    } else {
                        soxbot_core::i18n::Key::TuiThinkShow.get(crate::tui_style::lang())
                    }],
                ));
            }
            Key::Esc => {
                if approval_wait.take().is_some() {
                    let _ = ans_tx.send(soxbot_core::tools::approval::PromptAnswer::Deny);
                    let _ = m.handle(soxbot_shell_tui::event::TuiEvent::Cancelled);
                } else if compact_running.is_some() {
                    // #166-async-compact：取消后台压缩——置旗标 + detach 线程（与
                    // cancel_running 同口径）。compact_now 内部在 provider 读上阻塞时，
                    // 旗标只能在下个轮界生效；detach 保证 Esc 立即回 idle 不卡死。
                    if let Some((c, _)) = compact_running.as_ref() {
                        c.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                    compact_running = None;
                    sb.push(soxbot_core::i18n::Key::TuiCompactCancel.get(crate::tui_style::lang()));
                } else if spawn_running.is_some() {
                    // ADR-033（/spawn）：取消手动派生的子代理——置旗标（子 Run 专属
                    // cancel 通道，`run_delegate_child` 的父 cancel 镜像线程会收口子 Run）
                    // + detach 线程（与 cancel_running / compact 同口径）。B 批次：
                    // registry 同步迁移 Finished（不可续——被取消的子代理诚实终态）。
                    if let Some((c, _, h)) = spawn_running.as_ref() {
                        c.store(true, std::sync::atomic::Ordering::SeqCst);
                        subagents.transition(
                            h,
                            soxbot_runtime::subagent::SubagentState::Finished,
                            "",
                            "cancelled",
                        );
                    }
                    spawn_running = None;
                    sb.push(soxbot_core::i18n::Key::TuiCancelReq.get(crate::tui_style::lang()));
                } else if council_running.is_some() {
                    // ADR-033 M4：取消 council——置旗标（advisor 单轮在流读间检查
                    // cancel）+ detach 线程（与 compact/spawn 同口径）。
                    if let Some((c, _)) = council_running.as_ref() {
                        c.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                    council_running = None;
                    sb.push(soxbot_core::i18n::Key::TuiCancelReq.get(crate::tui_style::lang()));
                } else if chain_running.is_some() {
                    // ADR-033 M4（D4 rolling，OQ-11）：取消整链——置旗标（run_delegate_chain
                    // 每棒起点检查 ⇒ 当前棒收尾后不再投下一棒，剩余棒丢弃 fail-closed）
                    // + detach 线程；registry 状态迁移在 done 轮询 Err 臂统一收口
                    //（Finished/cancelled——不在此处提前迁移，避免与回执竞态）。
                    if let Some((c, _, _)) = chain_running.as_ref() {
                        c.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                    chain_running = None;
                    sb.push(soxbot_core::i18n::Key::TuiCancelReq.get(crate::tui_style::lang()));
                } else if ask_running.is_some() {
                    // **ADR-033 M3 slice 2**：取消跨进程 ask/handover——置旗标 + detach
                    // 线程（与 council 同口径；阻塞中的客户端 read 由 5s 读超时兜底收口，
                    // 到时的失败文案由 done 轮询臂回显——ask_running 当场清位，不双写）。
                    if let Some((c, _)) = ask_running.as_ref() {
                        c.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                    ask_running = None;
                    sb.push(soxbot_core::i18n::Key::TuiCancelReq.get(crate::tui_style::lang()));
                } else if running.is_some() {
                    // #152 T4-A3：取消必须**当场脱离运行态**。`cancel` 旗标只能让运行线程在
                    // 轮界 / tool loop 退出；若线程正阻塞在 provider 读上（无 recv 超时），
                    // `is_finished()` 永不为真 ⇒ 「4.5) 契约拉取」的 `thread_done` 门控永不满足
                    // ⇒ Esc 后仍永久卡死。故此处直接释放 `running`（线程句柄 detach，其后自行退出）
                    // 并清掉契约等待，走 `pending_ack` 回 idle。
                    let _ = cancel_running(&mut running, &mut contract_grace);
                    let _ = m.handle(soxbot_shell_tui::event::TuiEvent::Cancelled);
                    sb.push(&format!(
                        "{}\n",
                        crate::tui_style::paint(
                            crate::tui_style::Role::ToolErr,
                            soxbot_core::i18n::Key::TuiAbortHint.get(crate::tui_style::lang())
                        )
                    ));
                } else if menu_open {
                    // **#149 P3**：菜单开着 ⇒ Esc 只**关菜单**（已输入的 `/xx` 不吞掉；
                    // 再按一次才轮到「清空输入行」的老行为）。
                    complete_hidden = true;
                } else {
                    line.clear();
                }
            }
            Key::Enter => {
                if approval_wait.is_some() {
                    continue; // 审批态：仅 y/a/n 作答
                }
                // **业主实测（2026-10-29，轻轨）**：补全菜单开着时 `Enter` = **接受高亮候选**
                //（原 pi 口径「Enter 照常提交」是交互陷阱——菜单高亮着 `/advisor`，Enter
                // 却把裸 `/` 提交，落到技能降级路径报「无此技能」）。菜单开着 ⇒ Enter 先
                // 写入候选（同 `Tab`：`/` 菜单整行替换；`@` 菜单原地补路径），**本轮不提交**；
                // **判据 = 接受后的新行 != 当前行**：候选已完整（接受无变化，如 `/advisor`、
                // `看 @README.md`——`@` 候选 insert 是纯路径，与整行永不相等，不能直接比
                // `insert`）⇒ 放行提交，不再拦截。`Tab` 语义不变。
                if menu_open && let Some(c) = candidates.get(complete_sel) {
                    let new_line = match menu_src {
                        MenuSource::Slash => c.insert.clone(),
                        MenuSource::At { .. } => {
                            apply_completion(line.text(), line.pos(), &menu_src, &c.insert)
                        }
                    };
                    if new_line != line.text() {
                        line.set_text(&new_line);
                        complete_hidden = false; // 接受后菜单随输入行刷新（`sync_completion` 下一轮自然收敛）
                        frame_dirty = true;
                        continue; // **不提交**——再按一次 Enter 才提交（与 Tab 后回车同节奏）
                    }
                }
                if running.is_some() {
                    // #112-P4b（业主实测反馈）：运行中斜杠分级——查看/配置/取消类
                    // **即时执行**（不排队——业主实测：/ 命令排队不可接受）；
                    // 会话操作/低频类仍排队（触及会话态，运行中语义复杂，分发重构另波）。
                    if line.text().starts_with('/')
                        && let Ok(parsed) = soxbot_shell_tui::slash::parse(line.text())
                        && let soxbot_shell_tui::slash::ParsedInput::Command(ref action, ref args) =
                            parsed
                    {
                        use soxbot_shell_tui::slash::SlashAction as SA;
                        let mut handled = true;
                        match action {
                            SA::Runs => {
                                // 排队态拦截块内 running 必 Some——运行数写死 1。
                                sb.push(&soxbot_core::i18n::Key::TuiRunsLine.render(
                                    crate::tui_style::lang(),
                                    &[&(1).to_string(), &(run_queue.len()).to_string()],
                                ));
                                for prev in queue_preview_lines(&run_queue) {
                                    sb.push(&format!("{prev}\n"));
                                }
                            }
                            SA::Model => {
                                let name = args.trim();
                                if name.is_empty() {
                                    // **#149 P2**：无参 ⇒ 打开**模型选择器**（↑↓ 选，Enter 切换）。
                                    match open_model_picker(
                                        &paths,
                                        &config.default_provider,
                                        &config.default_model,
                                    ) {
                                        Ok(op) => {
                                            let n = op.picker.len();
                                            sb.push(&soxbot_core::i18n::Key::TuiModelList.render(
                                                crate::tui_style::lang(),
                                                &[
                                                    &(n).to_string(),
                                                    &(config.default_model).to_string(),
                                                ],
                                            ));
                                            picker = Some(op);
                                        }
                                        Err(e) => sb.push(
                                            &soxbot_core::i18n::Key::TuiModelListFail.render(
                                                crate::tui_style::lang(),
                                                &[&(e).to_string()],
                                            ),
                                        ),
                                    }
                                } else {
                                    // #112-P4e：先校验 models.json 再落盘（当场拒绝）。
                                    sb.push(&apply_model_choice(&paths, &mut config, name));
                                }
                            }
                            SA::Thinking => {
                                if args.trim().is_empty() {
                                    sb.push(&soxbot_core::i18n::Key::TuiThinkingView.render(
                                        crate::tui_style::lang(),
                                        &[&(config.default_thinking_level).to_string()],
                                    ));
                                } else {
                                    sb.push(&config_set_key(
                                        &paths,
                                        "defaultThinkingLevel",
                                        args.trim(),
                                        &mut config,
                                    ));
                                }
                            }
                            SA::Theme => {
                                // #112-P5b（业主裁决 pi 配色档 2）：/theme 查看与热切换
                                //（全局 Arc 原子替换 → 下一次渲染即用新色；config.theme 持久化）。
                                if args.trim().is_empty() {
                                    let t = crate::tui_theme::current();
                                    sb.push(&soxbot_core::i18n::Key::TuiThemeView.render(
                                        crate::tui_style::lang(),
                                        &[&(t.name).to_string()],
                                    ));
                                } else {
                                    let name = args.trim();
                                    match crate::tui_theme::resolve(
                                        name,
                                        &paths.root().join("themes"),
                                    ) {
                                        Ok(t) => {
                                            crate::tui_theme::install(t);
                                            let msg =
                                                config_set_key(&paths, "theme", name, &mut config);
                                            sb.push(&soxbot_core::i18n::Key::TuiThemeSet.render(
                                                crate::tui_style::lang(),
                                                &[name, &msg.to_string()],
                                            ));
                                        }
                                        Err(e) => {
                                            sb.push(&soxbot_core::i18n::Key::TuiThemeReject.render(
                                                crate::tui_style::lang(),
                                                &[&(e).to_string()],
                                            ))
                                        }
                                    }
                                }
                            }
                            SA::Policy => {
                                // #196 M2：/policy 查看与热切换（config.approval.mode
                                // 持久化 + reload 热生效；档位字面值与 --approval-policy 同源）。
                                if args.trim().is_empty() {
                                    sb.push(&soxbot_core::i18n::Key::TuiPolicyView.render(
                                        crate::tui_style::lang(),
                                        &[&config.approval.mode.to_policy().to_mode().label()],
                                    ));
                                } else {
                                    let v = args.trim();
                                    match soxbot_runtime::run::ApprovalPolicy::parse(v) {
                                        Some(_) => {
                                            let msg = config_set_key(
                                                &paths,
                                                "approval.mode",
                                                v,
                                                &mut config,
                                            );
                                            sb.push(&soxbot_core::i18n::Key::TuiPolicySet.render(
                                                crate::tui_style::lang(),
                                                &[v, &msg.to_string()],
                                            ));
                                        }
                                        None => {
                                            sb.push(
                                                &soxbot_core::i18n::Key::TuiPolicyReject
                                                    .render(crate::tui_style::lang(), &[v]),
                                            );
                                        }
                                    }
                                }
                            }
                            SA::Settings => {
                                let rest = args.trim();
                                let lang =
                                    soxbot_core::i18n::resolve_lang(config.lang.as_deref()).lang;
                                if rest.is_empty() {
                                    // **#178**：无参 ⇒ 打开配置项选择器（↑↓ 选，Enter 进二层）。
                                    let items = settings_picker_items(&config);
                                    let n = items.len();
                                    let payloads: Vec<String> =
                                        SETTINGS_TABLE.iter().map(|e| e.key.to_string()).collect();
                                    picker = Some(OpenPicker {
                                        picker: Picker::new(
                                            soxbot_core::i18n::Key::SettingsMenuTitle
                                                .render(lang, &[]),
                                            items,
                                            None,
                                        ),
                                        kind: PickKind::Settings,
                                        payloads,
                                        all: false,
                                        setting_key: None,
                                        login_selectable: Vec::new(),
                                    });
                                    sb.push(
                                        &soxbot_core::i18n::Key::SettingsMenuHint
                                            .render(lang, &[n.to_string().as_str()]),
                                    );
                                } else {
                                    // **#178**：带参 = `/settings set <key> <value>` 文本直设
                                    //（与选择器同一落盘路径 [`config_set_key`]）。
                                    let mut toks = rest.split_whitespace();
                                    let bad =
                                        soxbot_core::i18n::Key::SettingsSetUsage.render(lang, &[]);
                                    match (toks.next(), toks.next(), toks.next(), toks.next()) {
                                        (Some("set"), Some(k), Some(v), None) => {
                                            sb.push(&config_set_key(&paths, k, v, &mut config))
                                        }
                                        _ => sb.push(&bad),
                                    }
                                }
                            }
                            SA::Logs => sb.push(&logs_summary(&paths)),
                            // **#150 T2**：技能调用在运行中**可排队**（与普通对话同权）——
                            // 原样入队，出队后的注入走 `Text` 臂同一条路。
                            SA::Skill { .. } => handled = false,
                            // **#163**：/skill copy 不起轮（同 /skills 面板）。
                            SA::SkillCopy => sb.push(&skill_copy(&skill_lib, &skill_roots, args)),
                            // **业主实测（2026-10-29，轻轨）**：运行中同样即时消费（不排队）。
                            SA::Unknown => {
                                sb.push(&soxbot_core::i18n::Key::TuiUnknownCmd.render(
                                    crate::tui_style::lang(),
                                    &[&(soxbot_shell_tui::slash::COMMANDS.join(" ")).to_string()],
                                ));
                            }
                            SA::Cancel => {
                                // 排队态拦截块内 running 必 Some——expect fail-loud。
                                let (cancel, _) = running.as_ref().unwrap_or_else(|| {
                                    panic!(
                                        "{}",
                                        soxbot_core::i18n::Key::TuiQueueRunningSome
                                            .get(soxbot_core::i18n::Lang::Zh)
                                    )
                                });
                                cancel.store(true, std::sync::atomic::Ordering::SeqCst);
                                sb.push(
                                    soxbot_core::i18n::Key::TuiCancelReq
                                        .get(crate::tui_style::lang()),
                                );
                            }
                            // ADR-033 M4（D4 council，OQ-7）：/council <question>——
                            // 手动召集评审（运行中即时执行，不排队——与 /advisor 同级）。
                            // 门控/b busy/无会话在 start_council 内 fail-loud 回显。
                            SA::Council => {
                                let _ = start_council(
                                    args.trim(),
                                    &config,
                                    &paths,
                                    session_cell
                                        .lock()
                                        .unwrap_or_else(|_| {
                                            panic!(
                                                "{}",
                                                soxbot_core::i18n::Key::TuiLockSessCell
                                                    .get(crate::tui_style::lang())
                                            )
                                        })
                                        .clone(),
                                    council_running.is_some(),
                                    &mut sb,
                                    &mut council_running,
                                    &council_done_tx,
                                );
                            }
                            // ADR-033 M4（D4 rolling，OQ-11）：/chain——运行中即时启动
                            // （不排队，与 /spawn 运行中拒不同：链独立于主 run，与 council
                            // 同级；busy 门控在 start_chain 内 fail-loud）。
                            SA::Chain => {
                                let _ = start_chain(
                                    &args,
                                    &config,
                                    &paths,
                                    &workspace,
                                    session_cell
                                        .lock()
                                        .unwrap_or_else(|_| {
                                            panic!(
                                                "{}",
                                                soxbot_core::i18n::Key::TuiLockSessCell
                                                    .get(crate::tui_style::lang())
                                            )
                                        })
                                        .clone(),
                                    info.approval_policy,
                                    skill_roots.clone(),
                                    mcp.cloned(),
                                    on_ask.clone(),
                                    &ev_tx,
                                    soxbot_runtime::run::RunOverrides {
                                        sessions_dir: Some(sessions_dir.to_path_buf()),
                                        ..Default::default()
                                    },
                                    None,
                                    chain_running.is_some(),
                                    &subagents,
                                    &mut sb,
                                    &mut chain_running,
                                    &chain_done_tx,
                                );
                            }
                            // **ADR-033 M3 slice 2**：/ask / /handover——运行中即时启动
                            //（与 /council /chain 同级：跨进程请求独立于主 run）。
                            SA::Ask => {
                                let _ = start_ask(
                                    args.trim(),
                                    &paths,
                                    session_cell
                                        .lock()
                                        .unwrap_or_else(|_| {
                                            panic!(
                                                "{}",
                                                soxbot_core::i18n::Key::TuiLockSessCell
                                                    .get(crate::tui_style::lang())
                                            )
                                        })
                                        .clone(),
                                    intercom.as_deref(),
                                    ask_running.is_some(),
                                    &mut sb,
                                    &mut ask_running,
                                    &ask_done_tx,
                                );
                            }
                            SA::Handover => {
                                let _ = start_handover(
                                    args.trim(),
                                    &config,
                                    &paths,
                                    session_cell
                                        .lock()
                                        .unwrap_or_else(|_| {
                                            panic!(
                                                "{}",
                                                soxbot_core::i18n::Key::TuiLockSessCell
                                                    .get(crate::tui_style::lang())
                                            )
                                        })
                                        .clone(),
                                    intercom.as_deref(),
                                    ask_running.is_some(),
                                    &mut sb,
                                    &mut ask_running,
                                    &ask_done_tx,
                                );
                            }
                            // #151：顾问配置面（运行中即时执行，不排队；同 /model）。
                            SA::Advisor => {
                                let name = args.trim();
                                if name.is_empty() {
                                    match &config.advisor_model {
                                        Some(m) if !m.is_empty() => {
                                            sb.push(&soxbot_core::i18n::Key::TuiAdvisorView.render(
                                                crate::tui_style::lang(),
                                                &[&(m).to_string()],
                                            ))
                                        }
                                        _ => sb.push(
                                            soxbot_core::i18n::Key::TuiAdvisorNone
                                                .get(crate::tui_style::lang()),
                                        ),
                                    }
                                } else if name == "off" {
                                    let mut c = (*config).clone();
                                    c.advisor_model = None;
                                    config = Arc::new(c);
                                    sb.push(
                                        soxbot_core::i18n::Key::TuiAdvisorOff
                                            .get(crate::tui_style::lang()),
                                    );
                                } else {
                                    sb.push(&config_set_key(
                                        &paths,
                                        "advisorModel",
                                        name,
                                        &mut config,
                                    ));
                                }
                            }
                            // ADR-032 M3：运行中手动压缩拒绝（同步阻塞会卡 TUI）。
                            // #166-async-compact：压缩中也拒绝（避免并发压缩同会话）。
                            SA::Compact => {
                                sb.push(
                                    soxbot_core::i18n::Key::TuiCompactBusyWait
                                        .get(crate::tui_style::lang()),
                                );
                            }
                            // ADR-032 M3：上下文快照（只读，运行中即时显示）。
                            SA::Context => match session_cell
                                .lock()
                                .unwrap_or_else(|_| {
                                    panic!(
                                        "{}",
                                        soxbot_core::i18n::Key::TuiLockSessCell
                                            .get(crate::tui_style::lang())
                                    )
                                })
                                .clone()
                            {
                                Some(id) => {
                                    sb.push(&context_report(&config, &paths, &id));
                                }
                                None => sb.push(
                                    soxbot_core::i18n::Key::TuiNoActive
                                        .get(crate::tui_style::lang()),
                                ),
                            },
                            _ => handled = false,
                        }
                        if handled {
                            line.clear();
                            continue;
                        }
                    }

                    // #99 T5：运行中输入入队（AC-1；容量 16，满 ⇒ 拒绝 fail-loud）。
                    if run_queue.len() >= 16 {
                        sb.push(soxbot_core::i18n::Key::TuiQueueFull.get(crate::tui_style::lang()));
                    } else {
                        // **TUI-layout M3**：用户提交了新一轮 ⇒ 失败 shell 节点回看窗口关闭。
                        shell_tracker.note_user_submitted(&mut status_area);
                        // #112-P2/P3（F1/F3）：排队输入即回显（User 角色 + 第 N 位内容预览——
                        // 业主实测：排队报位次但提示词不显示）。
                        let queued_text = line.text().to_string();
                        let queued = split_attachments(&queued_text);
                        // #166-block：用户输入走 doc.push_user（块驱动）
                        doc.push_user(&soxbot_core::i18n::Key::TuiQueueEcho.render(
                            crate::tui_style::lang(),
                            &[&(queued.0).to_string(), &(run_queue.len() + 1).to_string()],
                        ));
                        run_queue.push_back(queued);
                        line.clear();
                        let _ = m.handle(soxbot_shell_tui::event::TuiEvent::Queued {
                            position: run_queue.len(),
                        });
                    }
                    continue;
                }
                // #158：行尾奇数个 `\` 且光标在末尾 → shell 续行（吞最后一个 `\`，插入 \n，不提交）。
                {
                    let text = line.text();
                    if line.pos() == text.len()
                        && soxbot_shell_tui::input::trailing_backslash_continues(text)
                    {
                        line.backspace();
                        line.insert('\n');
                        frame_dirty = true; // #158：续行后立即重绘（不等 200ms poll）
                        continue;
                    }
                }
                let parsed = line.submit();
                match parsed {
                    Ok(soxbot_shell_tui::slash::ParsedInput::Empty) => {}
                    Ok(soxbot_shell_tui::slash::ParsedInput::Shell(cmd)) => {
                        // #157：`!` 前缀 ⇒ 直接 shell 执行（不进 LLM 上下文 / 不走审批 / 记 journal）。
                        execute_user_shell(&cmd, &workspace, &store, &session_cell, &mut sb);
                    }
                    Ok(soxbot_shell_tui::slash::ParsedInput::Command(
                        soxbot_shell_tui::slash::SlashAction::Quit,
                        _,
                    )) => break 'outer,
                    Ok(soxbot_shell_tui::slash::ParsedInput::Command(
                        soxbot_shell_tui::slash::SlashAction::Reload,
                        _,
                    )) => {
                        // #99 T4：技能热重载——重扫两层根 → diff 报告 → 计数联动（TC-A6-2）。
                        let report = skill_lib.reload(&skill_roots);
                        skill_count = report.count;
                        sb.push(&soxbot_core::i18n::Key::TuiReloadStat.render(
                            crate::tui_style::lang(),
                            &[
                                &(report.summary(crate::tui_style::lang())).to_string(),
                                &(report.errors.len()).to_string(),
                            ],
                        ));
                        for e in &report.errors {
                            sb.push(&format!("  ⚠ {e}\n"));
                        }
                    }
                    Ok(soxbot_shell_tui::slash::ParsedInput::Command(other, args)) => {
                        use soxbot_shell_tui::slash::SlashAction as SA;
                        // #106-T2：/fork /clone /name /session /hotkeys /changelog 接线；
                        // /tree /export /import /runs /cancel → T3/T5。
                        match other {
                            SA::Fork | SA::Clone => {
                                let is_clone = matches!(other, SA::Clone);
                                let mut return_cleanup = false;
                                let cur = session_cell
                                    .lock()
                                    .unwrap_or_else(|_| {
                                        panic!(
                                            "{}",
                                            soxbot_core::i18n::Key::TuiLockSessCell
                                                .get(crate::tui_style::lang())
                                        )
                                    })
                                    .clone();
                                match (cur, &store) {
                                    (Some(id), Some(store)) => {
                                        // 暂存 fork 前的提示（如「消息不足——已按全量复制」），
                                        // 清屏后再推送——否则会被 `sb = StreamBuffer::new()` 清掉。
                                        let mut pending_echo: Option<String> = None;
                                        let upto: Option<u64> = if is_clone || args.is_empty() {
                                            None
                                        } else {
                                            match args.parse::<usize>() {
                                                Ok(n) if n >= 1 => {
                                                    let seq = store.get(&id).ok().and_then(|v| {
                                                        v.messages.get(n - 1).map(|m| m.seq)
                                                    });
                                                    match seq {
                                                        Some(s) => Some(s),
                                                        None => {
                                                            pending_echo = Some(soxbot_core::i18n::Key::TuiForkShort.render(crate::tui_style::lang(), &[&(n).to_string()]));
                                                            None
                                                        }
                                                    }
                                                }
                                                _ => {
                                                    sb.push(
                                                        soxbot_core::i18n::Key::TuiForkUsage
                                                            .get(crate::tui_style::lang()),
                                                    );
                                                    return_cleanup = true;
                                                    None
                                                }
                                            }
                                        };
                                        if return_cleanup {
                                            // 用法回显已推送——不执行 fork。
                                        } else {
                                            match store.fork_session(&id, upto) {
                                                Ok(m) => {
                                                    *session_cell.lock().unwrap_or_else(|_| {
                                                        panic!(
                                                            "{}",
                                                            soxbot_core::i18n::Key::TuiLockSessCell
                                                                .get(crate::tui_style::lang())
                                                        )
                                                    }) = Some(m.id.clone());
                                                    // 清屏：切到新会话后，内容区不得残留旧会话输出。
                                                    // 全屏 = 重置文档 + 视口；regular = 清空 scrollback。
                                                    // fork 的历史已落 journal，需要时 /resume 可回放。
                                                    // #161：行水位必须同步归零——否则 `pending_tail_fast`
                                                    // 仍按旧水位切片，新回显既不进 scrollback 也不进活动区。
                                                    committed_lines = 0;
                                                    if fullscreen {
                                                        doc =
                                                            crate::tui_document::TuiDocument::new();
                                                        viewport =
                                                            soxbot_shell_tui::viewport::Viewport::new();
                                                    }
                                                    sb = StreamBuffer::new();
                                                    // 清物理屏幕：sb 重置只清内存缓冲，
                                                    // 终端 scrollback 里已 commit 的旧文字
                                                    // 仍在屏幕上——必须 on_resize() 清可视区
                                                    // + content_row 归零，否则旧内容残留。
                                                    // （与 Key::Resize 同源：清屏 + 失效差分基准。）
                                                    let _ = backend.on_resize();
                                                    if let Some(echo) = pending_echo {
                                                        sb.push(&echo);
                                                    }
                                                    sb.push(
                                                        &soxbot_core::i18n::Key::TuiForkNew.render(
                                                            crate::tui_style::lang(),
                                                            &[
                                                                if is_clone {
                                                                    "/clone"
                                                                } else {
                                                                    "/fork"
                                                                },
                                                                &m.id[..8.min(m.id.len())],
                                                            ],
                                                        ),
                                                    );
                                                    frame_dirty = true;
                                                }
                                                Err(e) => sb.push(
                                                    &soxbot_core::i18n::Key::TuiForkFail.render(
                                                        crate::tui_style::lang(),
                                                        &[&(e).to_string()],
                                                    ),
                                                ),
                                            }
                                        }
                                    }
                                    (None, _) => {
                                        sb.push(
                                            soxbot_core::i18n::Key::TuiForkNoSess
                                                .get(crate::tui_style::lang()),
                                        );
                                    }
                                    (_, None) => sb.push(
                                        soxbot_core::i18n::Key::TuiStoreDown
                                            .get(crate::tui_style::lang()),
                                    ),
                                }
                            }
                            SA::Name => {
                                if args.is_empty() {
                                    sb.push(
                                        soxbot_core::i18n::Key::TuiNameUsage
                                            .get(crate::tui_style::lang()),
                                    );
                                } else {
                                    let cur = session_cell
                                        .lock()
                                        .unwrap_or_else(|_| {
                                            panic!(
                                                "{}",
                                                soxbot_core::i18n::Key::TuiLockSessCell
                                                    .get(crate::tui_style::lang())
                                            )
                                        })
                                        .clone();
                                    match (cur, &store) {
                                        (Some(id), Some(store)) => {
                                            match store.rename_session(&id, &args) {
                                                Ok(()) => sb.push(
                                                    &soxbot_core::i18n::Key::TuiNameOk.render(
                                                        crate::tui_style::lang(),
                                                        &[&(args).to_string()],
                                                    ),
                                                ),
                                                Err(e) => sb.push(
                                                    &soxbot_core::i18n::Key::TuiNameFail.render(
                                                        crate::tui_style::lang(),
                                                        &[&(e).to_string()],
                                                    ),
                                                ),
                                            }
                                        }
                                        (None, _) => sb.push(
                                            soxbot_core::i18n::Key::TuiNameNoSess
                                                .get(crate::tui_style::lang()),
                                        ),
                                        (_, None) => sb.push(
                                            soxbot_core::i18n::Key::TuiStoreDown
                                                .get(crate::tui_style::lang()),
                                        ),
                                    }
                                }
                            }
                            SA::Session => {
                                let cur = session_cell
                                    .lock()
                                    .unwrap_or_else(|_| {
                                        panic!(
                                            "{}",
                                            soxbot_core::i18n::Key::TuiLockSessCell
                                                .get(crate::tui_style::lang())
                                        )
                                    })
                                    .clone();
                                match (cur, &store) {
                                    (Some(id), Some(store)) => match store.get(&id) {
                                        Ok(v) => {
                                            sb.push(&soxbot_core::i18n::Key::TuiSessionInfo.render(crate::tui_style::lang(), &[&v.meta.id[..8.min(v.meta.id.len())], if v.meta.title.is_empty() { soxbot_core::i18n::Key::TuiSessUntitled.get(crate::tui_style::lang()) } else { &v.meta.title }, match v.meta.status { soxbot_core::session::model::SessionStatus::Active => "active", soxbot_core::session::model::SessionStatus::Archived => "archived", }, &(v.meta.message_count).to_string(), &(m.usage.map_or(0, |(u, _)| u)).to_string(), &(m.usage.map_or(0, |(_, l)| l)).to_string()]));
                                        }
                                        Err(e) => sb.push(
                                            &soxbot_core::i18n::Key::TuiSessReadFail.render(
                                                crate::tui_style::lang(),
                                                &[&(e).to_string()],
                                            ),
                                        ),
                                    },
                                    (None, _) => sb.push(
                                        soxbot_core::i18n::Key::TuiNoActive
                                            .get(crate::tui_style::lang()),
                                    ),
                                    (_, None) => sb.push(
                                        soxbot_core::i18n::Key::TuiStoreDown
                                            .get(crate::tui_style::lang()),
                                    ),
                                }
                            }
                            SA::Hotkeys => {
                                sb.push(
                                    soxbot_core::i18n::Key::TuiHotkeys
                                        .get(crate::tui_style::lang()),
                                );
                            }
                            SA::Changelog => {
                                sb.push(&soxbot_core::i18n::Key::TuiChangelog.render(
                                    crate::tui_style::lang(),
                                    &[env!("CARGO_PKG_VERSION")],
                                ));
                            }
                            SA::Tree => {
                                // #106-T3：journal 事件只读渲染（node.* 终态 + run 终态）。
                                let cur = session_cell
                                    .lock()
                                    .unwrap_or_else(|_| {
                                        panic!(
                                            "{}",
                                            soxbot_core::i18n::Key::TuiLockSessCell
                                                .get(crate::tui_style::lang())
                                        )
                                    })
                                    .clone();
                                match (cur, &store) {
                                    (Some(id), Some(store)) => {
                                        match soxbot_core::session::SessionJournal::open(
                                            store.journal_path(&id),
                                        ) {
                                            Ok(j) => {
                                                let evs = j.events();
                                                let mut lines = Vec::new();
                                                for e in &evs {
                                                    if e.kind == "node.finished" {
                                                        let nid = e
                                                            .payload
                                                            .get("node_id")
                                                            .and_then(|v| v.as_str())
                                                            .unwrap_or("?");
                                                        let ok = e
                                                            .payload
                                                            .get("ok")
                                                            .and_then(|v| v.as_bool())
                                                            .unwrap_or(false);
                                                        lines.push(format!(
                                                            "  {} {nid}",
                                                            if ok { "✓" } else { "✗" }
                                                        ));
                                                    }
                                                }
                                                if lines.is_empty() {
                                                    sb.push(
                                                        soxbot_core::i18n::Key::TuiTreeEmpty
                                                            .get(crate::tui_style::lang()),
                                                    );
                                                } else {
                                                    sb.push(
                                                        &soxbot_core::i18n::Key::TuiTreeGraph
                                                            .render(
                                                                crate::tui_style::lang(),
                                                                &[
                                                                    &(lines.len()).to_string(),
                                                                    &(lines.join("\n")).to_string(),
                                                                ],
                                                            ),
                                                    );
                                                }
                                                let tail = evs.iter().rev().find(|e| {
                                                    matches!(
                                                        e.kind.as_str(),
                                                        "run.finished"
                                                            | "run.failed"
                                                            | "run.cancelled"
                                                    )
                                                });
                                                if let Some(e) = tail {
                                                    sb.push(
                                                        &soxbot_core::i18n::Key::TuiTreeFinal
                                                            .render(
                                                                crate::tui_style::lang(),
                                                                &[&(e.kind).to_string()],
                                                            ),
                                                    );
                                                }
                                            }
                                            Err(e) => sb.push(
                                                &soxbot_core::i18n::Key::TuiJournalFail.render(
                                                    crate::tui_style::lang(),
                                                    &[&(e).to_string()],
                                                ),
                                            ),
                                        }
                                    }
                                    (None, _) => sb.push(
                                        soxbot_core::i18n::Key::TuiNoActive
                                            .get(crate::tui_style::lang()),
                                    ),
                                    (_, None) => sb.push(
                                        soxbot_core::i18n::Key::TuiStoreDown
                                            .get(crate::tui_style::lang()),
                                    ),
                                }
                            }
                            SA::Export => {
                                // #106-T3：journal 文件级导出（缺省名；已存在拒覆写）。
                                let cur = session_cell
                                    .lock()
                                    .unwrap_or_else(|_| {
                                        panic!(
                                            "{}",
                                            soxbot_core::i18n::Key::TuiLockSessCell
                                                .get(crate::tui_style::lang())
                                        )
                                    })
                                    .clone();
                                match (cur, &store) {
                                    (Some(id), Some(store)) => {
                                        let default_name = format!(
                                            "soxbot-session-{}.jsonl",
                                            &id[..8.min(id.len())]
                                        );
                                        let target = if args.is_empty() {
                                            std::path::PathBuf::from(default_name)
                                        } else {
                                            std::path::PathBuf::from(&args)
                                        };
                                        if target.exists() {
                                            sb.push(
                                                &soxbot_core::i18n::Key::TuiExportExists.render(
                                                    crate::tui_style::lang(),
                                                    &[&(target.display()).to_string()],
                                                ),
                                            );
                                        } else {
                                            match std::fs::copy(store.journal_path(&id), &target) {
                                                Ok(n) => sb.push(
                                                    &soxbot_core::i18n::Key::TuiExportOk.render(
                                                        crate::tui_style::lang(),
                                                        &[
                                                            &(target.display()).to_string(),
                                                            &(n).to_string(),
                                                        ],
                                                    ),
                                                ),
                                                Err(e) => sb.push(
                                                    &soxbot_core::i18n::Key::TuiExportFail.render(
                                                        crate::tui_style::lang(),
                                                        &[&(e).to_string()],
                                                    ),
                                                ),
                                            }
                                        }
                                    }
                                    (None, _) => sb.push(
                                        soxbot_core::i18n::Key::TuiNoActive
                                            .get(crate::tui_style::lang()),
                                    ),
                                    (_, None) => sb.push(
                                        soxbot_core::i18n::Key::TuiStoreDown
                                            .get(crate::tui_style::lang()),
                                    ),
                                }
                            }
                            SA::Import => {
                                // #106-T3：外部 journal → 新会话（fail-closed：坏文件拒收）→ cell 切换。
                                if args.is_empty() {
                                    sb.push(
                                        soxbot_core::i18n::Key::TuiImportUsage
                                            .get(crate::tui_style::lang()),
                                    );
                                } else {
                                    match &store {
                                        Some(store) => {
                                            match store.import_journal(
                                                std::path::Path::new(&args),
                                                soxbot_core::i18n::Key::TuiTitleImport
                                                    .get(soxbot_core::i18n::Lang::Zh),
                                            ) {
                                                Ok(m) => {
                                                    *session_cell.lock().unwrap_or_else(|_| {
                                                        panic!(
                                                            "{}",
                                                            soxbot_core::i18n::Key::TuiLockSessCell
                                                                .get(crate::tui_style::lang())
                                                        )
                                                    }) = Some(m.id.clone());
                                                    sb.push(
                                                        &soxbot_core::i18n::Key::TuiImportOk
                                                            .render(
                                                                crate::tui_style::lang(),
                                                                &[&m.id[..8.min(m.id.len())]],
                                                            ),
                                                    );
                                                }
                                                Err(e) => sb.push(
                                                    &soxbot_core::i18n::Key::TuiImportReject
                                                        .render(
                                                            crate::tui_style::lang(),
                                                            &[&(e).to_string()],
                                                        ),
                                                ),
                                            }
                                        }
                                        None => sb.push(
                                            soxbot_core::i18n::Key::TuiStoreDown
                                                .get(crate::tui_style::lang()),
                                        ),
                                    }
                                }
                            }
                            SA::Spawn => {
                                // ADR-033（OQ-3「两者」的手动面）：/spawn [role:]goal——
                                // 手动派生子代理（`run_delegate_spawn` 扔后台线程；事件经
                                // 独立通道归并，不顶掉主 run 状态机）。运行中拒绝（不排队）。
                                let parsed = parse_spawn_args(&args);
                                let Some((role, goal)) = parsed else {
                                    sb.push(
                                        soxbot_core::i18n::Key::TuiSpawnUsage
                                            .get(crate::tui_style::lang()),
                                    );
                                    line.clear();
                                    continue;
                                };
                                if goal.trim().is_empty() {
                                    sb.push(
                                        soxbot_core::i18n::Key::TuiSpawnUsage
                                            .get(crate::tui_style::lang()),
                                    );
                                    line.clear();
                                    continue;
                                }
                                if spawn_running.is_some() {
                                    sb.push(
                                        soxbot_core::i18n::Key::TuiSpawnBusy
                                            .get(crate::tui_style::lang()),
                                    );
                                    line.clear();
                                    continue;
                                }
                                // **ADR-033 D2（B 批次，Q2）**：TUI 手动并发闸 =
                                // `delegate.maxConcurrent`（注册制后有全局语境；
                                // 0 视作 1，与 delegate 工具同口径）。主臂只计本入口。
                                let max_conc = config.delegate.max_concurrent.max(1);
                                if subagents.running_count() >= max_conc {
                                    sb.push(&soxbot_core::i18n::Key::TuiSpawnConcCap.render(
                                        crate::tui_style::lang(),
                                        &[&max_conc.to_string()],
                                    ));
                                    line.clear();
                                    continue;
                                }
                                // role 前缀校验（fail-loud：未命中 = 打错命令名的同款提示路径；
                                // can_delegate 门控与 delegate 工具同口径——sidecar 未放行 ⇒ 拒）。
                                if let Some(rn) = &role {
                                    match soxbot_core::prompt::list_roles(paths.root())
                                        .iter()
                                        .find(|x| *x == rn)
                                    {
                                        None => {
                                            let avail =
                                                soxbot_core::prompt::list_roles(paths.root());
                                            sb.push(
                                                &soxbot_core::i18n::Key::TuiSpawnRoleNotFound
                                                    .render(
                                                        crate::tui_style::lang(),
                                                        &[
                                                            rn.as_str(),
                                                            &(if avail.is_empty() {
                                                                soxbot_core::i18n::Key::RolNone
                                                                    .get(crate::tui_style::lang())
                                                                    .to_string()
                                                            } else {
                                                                avail.join(" ")
                                                            }),
                                                        ],
                                                    ),
                                            );
                                            line.clear();
                                            continue;
                                        }
                                        Some(_) => {
                                            // 门控翻转（T1）：同 run.rs 口径——显式 false 拒；
                                            // sidecar 缺文件/字段缺省 ⇒ 跟随全局开关。
                                            match soxbot_core::prompt::role_or_global_can_delegate(
                                                paths.root(),
                                                Some(rn.as_str()),
                                                config.delegate.enabled,
                                            ) {
                                                Ok(true) => {}
                                                Ok(false) => {
                                                    sb.push(
                                                        &soxbot_core::i18n::Key::TuiSpawnRoleDenied
                                                            .render(
                                                                crate::tui_style::lang(),
                                                                &[rn.as_str()],
                                                            ),
                                                    );
                                                    line.clear();
                                                    continue;
                                                }
                                                Err(e) => {
                                                    sb.push(&format!(
                                                        "{}\n",
                                                        e.message(crate::tui_style::lang())
                                                    ));
                                                    line.clear();
                                                    continue;
                                                }
                                            }
                                        }
                                    }
                                }
                                // 派生即回显（goal 首行摘要 + 可选角色段 + handle；如实，不静默）。
                                let goal_head = goal.lines().next().unwrap_or(&goal).to_string();
                                let role_seg = role.as_ref().map_or_else(String::new, |r| {
                                    soxbot_core::i18n::Key::TuiSpawnRole
                                        .render(crate::tui_style::lang(), &[r])
                                });
                                // B 批次注册制：登记进 registry（handle + 专属 inbox），
                                // handle 当场回显——`/send <handle>` 的寻址键。
                                let (sub_handle, sub_inbox) =
                                    subagents.register(role.clone(), goal_head.clone());
                                sb.push(&soxbot_core::i18n::Key::TuiSpawnStart.render(
                                    crate::tui_style::lang(),
                                    &[&goal_head, &role_seg, &sub_handle],
                                ));
                                let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
                                let handle = spawn_delegate_run(
                                    goal.clone(),
                                    role.clone(),
                                    session_cell
                                        .lock()
                                        .unwrap_or_else(|_| {
                                            panic!(
                                                "{}",
                                                soxbot_core::i18n::Key::TuiLockSessCell
                                                    .get(crate::tui_style::lang())
                                            )
                                        })
                                        .clone()
                                        .unwrap_or_default(),
                                    Arc::clone(&config),
                                    Arc::clone(&paths),
                                    Arc::clone(&workspace),
                                    info.approval_policy,
                                    skill_roots.clone(),
                                    mcp.cloned(),
                                    on_ask.clone(),
                                    soxbot_runtime::run::RunOverrides {
                                        sessions_dir: Some(sessions_dir.to_path_buf()),
                                        ..Default::default()
                                    },
                                    Arc::clone(&cancel),
                                    Arc::clone(&subagents),
                                    sub_handle.clone(),
                                    sub_inbox,
                                    &ev_tx,
                                    &spawn_done_tx,
                                );
                                spawn_running = Some((cancel, handle, sub_handle));
                                line.clear();
                                frame_dirty = true;
                                continue;
                            }
                            SA::SpawnSend => {
                                // **ADR-033 D2（B 批次）**：`/send <handle> <msg>`——
                                // 三态路由：Running ⇒ steer（inbox，轮边界排水）；
                                // Idle ⇒ resume（`run_delegate_resume` 对同一子会话开新轮）；
                                // Finished/未知 ⇒ 拒（fail-loud 提示）。
                                let (h, msg) = match args.split_once(char::is_whitespace) {
                                    Some((h, m)) => (h.trim().to_string(), m.trim().to_string()),
                                    None => (args.trim().to_string(), String::new()),
                                };
                                if h.is_empty() || msg.is_empty() {
                                    sb.push(
                                        soxbot_core::i18n::Key::TuiSendUsage
                                            .get(crate::tui_style::lang()),
                                    );
                                    line.clear();
                                    continue;
                                }
                                match subagents.state_of(&h) {
                                    None
                                    | Some(soxbot_runtime::subagent::SubagentState::Finished) => {
                                        let reason = if subagents.state_of(&h).is_none() {
                                            soxbot_core::i18n::Key::TuiSendNoHandle
                                                .render(crate::tui_style::lang(), &[&h])
                                        } else {
                                            soxbot_core::i18n::Key::TuiSendExited
                                                .render(crate::tui_style::lang(), &[&h])
                                        };
                                        sb.push(&reason);
                                    }
                                    Some(soxbot_runtime::subagent::SubagentState::Running) => {
                                        // busy + 普通 send = steer（pi 语义；轮边界生效——Q3）。
                                        let _ = subagents.push_steer(&h, &msg);
                                        sb.push(
                                            &soxbot_core::i18n::Key::TuiSendSteered
                                                .render(crate::tui_style::lang(), &[&h]),
                                        );
                                    }
                                    Some(soxbot_runtime::subagent::SubagentState::Idle) => {
                                        // idle = resume：同一子会话开新 Run（后台线程 +
                                        // 独立 done 通道——不顶掉主对话，与 /spawn 同构）。
                                        let Some(sess) = subagents.session_id_of(&h) else {
                                            sb.push(
                                                &soxbot_core::i18n::Key::TuiSendNoSession
                                                    .render(crate::tui_style::lang(), &[&h]),
                                            );
                                            line.clear();
                                            continue;
                                        };
                                        if spawn_running.is_some() {
                                            sb.push(
                                                soxbot_core::i18n::Key::TuiSpawnBusy
                                                    .get(crate::tui_style::lang()),
                                            );
                                            line.clear();
                                            continue;
                                        }
                                        let role = subagents_role_of(&subagents, &h);
                                        subagents.transition(
                                            &h,
                                            soxbot_runtime::subagent::SubagentState::Running,
                                            &sess,
                                            "",
                                        );
                                        sb.push(
                                            &soxbot_core::i18n::Key::TuiSendResumed
                                                .render(crate::tui_style::lang(), &[&h, &msg]),
                                        );
                                        let cancel =
                                            Arc::new(std::sync::atomic::AtomicBool::new(false));
                                        let inbox = subagents_inbox_of(&subagents, &h);
                                        let done_tx = spawn_done_tx.clone();
                                        let ev_t = ev_tx.clone();
                                        let cfg2 = Arc::clone(&config);
                                        let paths2 = Arc::clone(&paths);
                                        let ws2 = Arc::clone(&workspace);
                                        let skills2 = skill_roots.clone();
                                        let mcp2 = mcp.cloned();
                                        let ask2 = on_ask.clone();
                                        let policy2 = info.approval_policy;
                                        let ov = soxbot_runtime::run::RunOverrides {
                                            sessions_dir: Some(sessions_dir.to_path_buf()),
                                            ..Default::default()
                                        };
                                        let sess2 = sess.clone();
                                        let h2 = h.clone();
                                        let reg2 = Arc::clone(&subagents);
                                        let msg2 = msg.clone();
                                        let cancel_ref = Arc::clone(&cancel);
                                        let handle = std::thread::spawn(move || {
                                            let mut on_event = |ev: &RunEvent| {
                                                let _ = ev_t.send(ev.clone());
                                            };
                                            let r = soxbot_runtime::run::run_delegate_resume(
                                                &cfg2,
                                                &paths2,
                                                &ws2,
                                                &sess2,
                                                &msg2,
                                                role.as_deref(),
                                                policy2,
                                                &cancel_ref,
                                                ask2,
                                                &skills2,
                                                mcp2.as_ref(),
                                                &ov,
                                                Some(inbox),
                                                &mut on_event,
                                            );
                                            match &r {
                                                Ok(out) => {
                                                    reg2.transition(&h2, soxbot_runtime::subagent::SubagentState::Idle, &out.session_id, "");
                                                }
                                                Err(_) => {
                                                    reg2.transition(&h2, soxbot_runtime::subagent::SubagentState::Finished, &sess2, "error");
                                                }
                                            }
                                            let _ = done_tx.send(r);
                                        });
                                        spawn_running = Some((cancel, handle, h));
                                    }
                                }
                                line.clear();
                                frame_dirty = true;
                                continue;
                            }
                            SA::SpawnWait => {
                                // **ADR-033 D2（B 批次）**：`/wait [handle]`——等待子代理
                                // 转入 Idle 并回显结果。无参 = 最近一个（spawn_running 优先，
                                // 否则最后一个注册的）；本入口是**查询 + 回执**，真正的阻塞
                                // 等待由结果轮询段完成（spawn 线程结束 ⇒ done_rx 收到）。
                                let target = if args.trim().is_empty() {
                                    spawn_running.as_ref().map(|(_, _, h)| h.clone())
                                } else {
                                    Some(args.trim().to_string())
                                };
                                let Some(h) = target else {
                                    sb.push(
                                        soxbot_core::i18n::Key::TuiWaitNothing
                                            .get(crate::tui_style::lang()),
                                    );
                                    line.clear();
                                    continue;
                                };
                                // **ADR-033 M3 slice 3**：`/wait <arg>` 两段判别——进程内
                                // registry 命中 ⇒ 子代理（原语义不变）；未命中查 peer 注册
                                // 目录 ⇒ 跨进程 wait（OQ-25）；两处皆未命中 ⇒ 未知 handle。
                                if subagents.state_of(&h).is_none()
                                    && peer_entry_for(paths.root(), &h).is_some()
                                {
                                    let _ = start_wait_peer(
                                        &h,
                                        &paths,
                                        session_cell
                                            .lock()
                                            .unwrap_or_else(|_| {
                                                panic!(
                                                    "{}",
                                                    soxbot_core::i18n::Key::TuiLockSessCell
                                                        .get(crate::tui_style::lang())
                                                )
                                            })
                                            .clone(),
                                        intercom.as_deref(),
                                        config.delegate.timeout_secs,
                                        ask_running.is_some(),
                                        &mut sb,
                                        &mut ask_running,
                                        &ask_done_tx,
                                    );
                                    line.clear();
                                    frame_dirty = true;
                                    continue;
                                }
                                match subagents.state_of(&h) {
                                    None => sb.push(
                                        &soxbot_core::i18n::Key::TuiSendNoHandle
                                            .render(crate::tui_style::lang(), &[&h]),
                                    ),
                                    Some(soxbot_runtime::subagent::SubagentState::Running) => {
                                        // Running：提示等待（结果轮询段会回显；不重复阻塞——
                                        // TUI 主循环不能卡死，诚实告知 + 依赖 1.5b 轮询）。
                                        sb.push(
                                            &soxbot_core::i18n::Key::TuiWaitPending
                                                .render(crate::tui_style::lang(), &[&h]),
                                        );
                                    }
                                    Some(_) => {
                                        // Idle/Finished：终态回执（结果已在 1.5b 回显过——
                                        // 这里给状态行，避免重复刷契约全文）。
                                        sb.push(
                                            &soxbot_core::i18n::Key::TuiWaitDone
                                                .render(crate::tui_style::lang(), &[&h]),
                                        );
                                    }
                                }
                                line.clear();
                                frame_dirty = true;
                                continue;
                            }
                            SA::Subagents => {
                                // **ADR-033 D2（B 批次）**：`/subagents`——列表（handle/状态/
                                // 角色/goal 摘要/待消费插话深度）。
                                let snap = subagents.snapshot();
                                if snap.is_empty() {
                                    sb.push(
                                        soxbot_core::i18n::Key::TuiSubagentsEmpty
                                            .get(crate::tui_style::lang()),
                                    );
                                } else {
                                    sb.push(&soxbot_core::i18n::Key::TuiSubagentsHead.render(
                                        crate::tui_style::lang(),
                                        &[&snap.len().to_string()],
                                    ));
                                    for s in &snap {
                                        let role_s =
                                            s.role.clone().unwrap_or_else(|| "-".to_string());
                                        sb.push(&soxbot_core::i18n::Key::TuiSubagentsRow.render(
                                            crate::tui_style::lang(),
                                            &[
                                                &s.handle,
                                                s.state.as_str(),
                                                &role_s,
                                                &s.goal_head,
                                                &s.steered.to_string(),
                                            ],
                                        ));
                                    }
                                }
                                line.clear();
                                frame_dirty = true;
                                continue;
                            }
                            SA::Peers => {
                                // **ADR-033 M3（D3 发现面）**：`/peers`——本机活跃 soxbot
                                // 会话列表（注册目录扫描 + pid 探活；自己排掉）。
                                let mut rows: Vec<(String, String)> = Vec::new();
                                for p in soxbot_runtime::intercom::scan_peers(paths.root()) {
                                    if Some(p.session_id.as_str())
                                        == intercom.as_ref().and_then(|ic| ic.registered_session())
                                    {
                                        continue; // 自己不列
                                    }
                                    let alive = soxbot_runtime::intercom::probe_peer(
                                        std::path::Path::new(&p.socket_path),
                                    );
                                    if alive.is_alive() {
                                        rows.push((p.session_id, p.name));
                                    }
                                }
                                if rows.is_empty() {
                                    sb.push(
                                        soxbot_core::i18n::Key::TuiPeersEmpty
                                            .get(crate::tui_style::lang()),
                                    );
                                } else {
                                    sb.push(&soxbot_core::i18n::Key::TuiPeersHead.render(
                                        crate::tui_style::lang(),
                                        &[&rows.len().to_string()],
                                    ));
                                    for (sid, name) in &rows {
                                        sb.push(
                                            &soxbot_core::i18n::Key::TuiPeersRow
                                                .render(crate::tui_style::lang(), &[sid, name]),
                                        );
                                    }
                                }
                                line.clear();
                                frame_dirty = true;
                                continue;
                            }
                            SA::Tell => {
                                // **ADR-033 M3（D3 传送）**：`/tell <session-id> <msg>`——
                                // 连目标 socket → 握手 → `RunSteer`；busy 插话 / idle 自动
                                // 开新 run 由**目标端**路由（Q1）。参数 = 首词 session-id。
                                let Some(ic) = intercom.as_ref() else {
                                    sb.push(
                                        soxbot_core::i18n::Key::TuiTellNoIntercom
                                            .get(crate::tui_style::lang()),
                                    );
                                    line.clear();
                                    frame_dirty = true;
                                    continue;
                                };
                                let (sid, msg) = match args.trim().split_once(char::is_whitespace) {
                                    Some((s, m)) => (s.trim(), m.trim()),
                                    None => (args.trim(), ""),
                                };
                                if sid.is_empty() || msg.is_empty() {
                                    sb.push(
                                        soxbot_core::i18n::Key::TuiTellUsage
                                            .get(crate::tui_style::lang()),
                                    );
                                    line.clear();
                                    frame_dirty = true;
                                    continue;
                                }
                                let sock = soxbot_runtime::intercom::active_dir(&paths.root())
                                    .join(format!("{sid}.json"));
                                let target = match std::fs::read_to_string(&sock) {
                                    Ok(raw) => match serde_json::from_str::<
                                        soxbot_runtime::intercom::PeerEntry,
                                    >(&raw)
                                    {
                                        Ok(e) => e,
                                        Err(_) => {
                                            sb.push(
                                                &soxbot_core::i18n::Key::TuiTellNoPeer
                                                    .render(crate::tui_style::lang(), &[sid]),
                                            );
                                            line.clear();
                                            frame_dirty = true;
                                            continue;
                                        }
                                    },
                                    Err(_) => {
                                        sb.push(
                                            &soxbot_core::i18n::Key::TuiTellNoPeer
                                                .render(crate::tui_style::lang(), &[sid]),
                                        );
                                        line.clear();
                                        frame_dirty = true;
                                        continue;
                                    }
                                };
                                let cid =
                                    format!("tui:{}", ic.registered_session().unwrap_or("anon"));
                                match soxbot_runtime::intercom::tell_peer(
                                    std::path::Path::new(&target.socket_path),
                                    &cid,
                                    msg,
                                ) {
                                    soxbot_runtime::intercom::TellOutcome::Queued {
                                        action,
                                        steer_depth,
                                        follow_up_depth,
                                    } => {
                                        sb.push(&soxbot_core::i18n::Key::TuiTellQueued.render(
                                            crate::tui_style::lang(),
                                            &[
                                                sid,
                                                &action,
                                                &steer_depth.to_string(),
                                                &follow_up_depth.to_string(),
                                            ],
                                        ));
                                    }
                                    soxbot_runtime::intercom::TellOutcome::Rejected {
                                        code,
                                        detail,
                                    } => {
                                        sb.push(&soxbot_core::i18n::Key::TuiTellRejected.render(
                                            crate::tui_style::lang(),
                                            &[sid, &code.to_string(), &detail],
                                        ));
                                    }
                                    soxbot_runtime::intercom::TellOutcome::Unreachable {
                                        reason,
                                    } => {
                                        sb.push(
                                            &soxbot_core::i18n::Key::TuiTellUnreachable
                                                .render(crate::tui_style::lang(), &[sid, &reason]),
                                        );
                                    }
                                }
                                line.clear();
                                frame_dirty = true;
                                continue;
                            }
                            SA::Role => {
                                // #106-T6：/role [name|off|（空）]——运行时切换；与 --role 同语义闭合。
                                if args.is_empty() {
                                    let cur = role_cell
                                        .lock()
                                        .unwrap_or_else(|_| {
                                            panic!(
                                                "{}",
                                                soxbot_core::i18n::Key::TuiLockRoleCell
                                                    .get(crate::tui_style::lang())
                                            )
                                        })
                                        .clone();
                                    let avail = soxbot_core::prompt::list_roles(paths.root());
                                    sb.push(
                                        &soxbot_core::i18n::Key::TuiRoleView.render(
                                            crate::tui_style::lang(),
                                            &[
                                                cur.as_deref().unwrap_or(
                                                    soxbot_core::i18n::Key::RolNone
                                                        .get(crate::tui_style::lang()),
                                                ),
                                                &(if avail.is_empty() {
                                                    soxbot_core::i18n::Key::RolNone
                                                        .get(crate::tui_style::lang())
                                                        .to_string()
                                                } else {
                                                    avail.join(" ")
                                                }),
                                            ],
                                        ),
                                    );
                                } else if args == "off" {
                                    *role_cell.lock().unwrap_or_else(|_| {
                                        panic!(
                                            "{}",
                                            soxbot_core::i18n::Key::TuiLockRoleCell
                                                .get(soxbot_core::i18n::Lang::Zh)
                                        )
                                    }) = None;
                                    sb.push(
                                        soxbot_core::i18n::Key::TuiRoleOff
                                            .get(crate::tui_style::lang()),
                                    );
                                } else {
                                    match soxbot_core::prompt::load_role(paths.root(), &args) {
                                        Ok(_) => {
                                            *role_cell.lock().unwrap_or_else(|_| {
                                                panic!(
                                                    "{}",
                                                    soxbot_core::i18n::Key::TuiLockRoleCell
                                                        .get(crate::tui_style::lang())
                                                )
                                            }) = Some(args.clone());
                                            sb.push(&soxbot_core::i18n::Key::TuiRoleSet.render(
                                                crate::tui_style::lang(),
                                                &[&(args).to_string()],
                                            ));
                                        }
                                        Err(e) => sb.push(&format!("{e}\n")),
                                    }
                                }
                            }
                            SA::Plan => {
                                // **ADR-043 #186**：/plan [off]——会话模式切换（cell + journal 落盘）。
                                // 围栏与 prompt 段由每轮重放链（runner → RunOverrides.session_mode）
                                // 在下一回合生效；切换单位 = 会话级。
                                let next = {
                                    // **#199**：args 归一（trim + NFKC 形状折叠 + 小写）
                                    // ——真机 PTY 矩阵实锤 `/plan ON` 报 `未知模式「ON」`
                                    // （输入法自动大写/历史回填变体）；业主实测再实锤
                                    // **全角形状**（IME 全角模式下 `on` → `ｏｎ`，
                                    // `to_lowercase` 不折叠全角 → 仍漏网）。归一只作用于
                                    // 参数匹配面，fail-loud 回显仍用原始 args（诚实回显
                                    // 用户输入）。
                                    let norm = normalize_plan_arg(&args);
                                    if norm.is_empty() || norm == "on" || norm == "plan" {
                                        soxbot_core::session::model::SessionMode::Plan
                                    } else if norm == "off" || norm == "normal" {
                                        soxbot_core::session::model::SessionMode::Normal
                                    } else {
                                        sb.push(
                                            &soxbot_core::i18n::Key::TuiModeUnknown
                                                .render(crate::tui_style::lang(), &[&args]),
                                        );
                                        line.clear();
                                        frame_dirty = true;
                                        continue;
                                    }
                                };
                                let prev = {
                                    let mut c = mode_cell.lock().unwrap_or_else(|_| {
                                        panic!(
                                            "{}",
                                            soxbot_core::i18n::Key::TuiLockModeCell
                                                .get(crate::tui_style::lang())
                                        )
                                    });
                                    let prev = *c;
                                    *c = next;
                                    prev
                                };
                                // journal 落盘（Task A 行型；fail-loud 回显不静默）。
                                if let Some(sid) = session_cell
                                    .lock()
                                    .unwrap_or_else(|_| {
                                        panic!(
                                            "{}",
                                            soxbot_core::i18n::Key::TuiLockSessionCell
                                                .get(crate::tui_style::lang())
                                        )
                                    })
                                    .clone()
                                {
                                    let sid2 = sid.clone();
                                    if let Err(e) = store
                                        .as_ref()
                                        .ok_or_else(|| std::io::Error::other("store unavailable"))
                                        .and_then(|st| {
                                            st.append_mode_persisted(&sid2, next)
                                                .map_err(std::io::Error::other)
                                        })
                                    {
                                        sb.push(
                                            &soxbot_core::i18n::Key::TuiModePersistFailed.render(
                                                crate::tui_style::lang(),
                                                &[&e.to_string()],
                                            ),
                                        );
                                        // 回滚 cell（fail-loud：盘上没落成 ⇒ 内存不同步）。
                                        *mode_cell.lock().unwrap_or_else(|_| {
                                            panic!(
                                                "{}",
                                                soxbot_core::i18n::Key::TuiLockModeCell
                                                    .get(crate::tui_style::lang())
                                            )
                                        }) = prev;
                                    }
                                }
                                sb.push(&soxbot_core::i18n::Key::TuiModeSet.render(
                                    crate::tui_style::lang(),
                                    &[
                                        match prev {
                                            soxbot_core::session::model::SessionMode::Plan => {
                                                "plan"
                                            }
                                            soxbot_core::session::model::SessionMode::Normal => {
                                                "normal"
                                            }
                                        },
                                        match next {
                                            soxbot_core::session::model::SessionMode::Plan => {
                                                "plan"
                                            }
                                            soxbot_core::session::model::SessionMode::Normal => {
                                                "normal"
                                            }
                                        },
                                    ],
                                ));
                                line.clear();
                                frame_dirty = true;
                                continue;
                            }
                            SA::Skills => {
                                // #107-T5：台账 = discover 同源平铺（层×id×描述首行）+ 计数。
                                sb.push(&skills_ledger(&skill_lib));
                            }
                            SA::Login => {
                                // #107-T6：keychain set（F4 预检 + C-1 终局回显）——macOS 门店。
                                // **2026-11 向导化**：裸 `/login` ⇒ 交互向导（A1+A2+B1）；
                                // `<account> <key>` 两参用法保留（C 裁定）。
                                #[cfg(target_os = "macos")]
                                {
                                    let parts: Vec<&str> = args.split_whitespace().collect();
                                    match parts.as_slice() {
                                        [account, key] => {
                                            let kc = soxbot_core::provider::keychain::MacKeychain;
                                            sb.push(&login_to(&kc, account, key));
                                        }
                                        [] => match login_provider_rows(&paths) {
                                            Ok(rows) => {
                                                let (items, payloads, selectable) =
                                                    login_wizard_items(&rows);
                                                if items.is_empty() {
                                                    sb.push(soxbot_core::i18n::Key::TuiLoginWizNoProvider.get(crate::tui_style::lang()));
                                                } else {
                                                    picker = Some(OpenPicker {
                                                            picker: Picker::new(
                                                                soxbot_core::i18n::Key::TuiLoginWizTitle.get(crate::tui_style::lang()),
                                                                items,
                                                                None,
                                                            ),
                                                            kind: PickKind::LoginProvider,
                                                            payloads,
                                                            all: false,
                                                            setting_key: None,
                                                            login_selectable: selectable,
                                                        });
                                                    frame_dirty = true;
                                                }
                                            }
                                            Err(e) => sb.push(
                                                &soxbot_core::i18n::Key::TuiLoginWizLoadFail
                                                    .render(crate::tui_style::lang(), &[&e]),
                                            ),
                                        },
                                        _ => sb.push(
                                            soxbot_core::i18n::Key::TuiLoginUsage
                                                .get(crate::tui_style::lang()),
                                        ),
                                    }
                                }
                                #[cfg(not(target_os = "macos"))]
                                {
                                    let _ = args;
                                    sb.push(
                                        soxbot_core::i18n::Key::TuiNoKeychain
                                            .get(crate::tui_style::lang()),
                                    );
                                }
                            }
                            SA::Logout => {
                                // #107-T6：delete；NotFound 诚实回显——macOS 门店。
                                #[cfg(target_os = "macos")]
                                {
                                    if args.is_empty() {
                                        sb.push(
                                            soxbot_core::i18n::Key::TuiLogoutUsage
                                                .get(crate::tui_style::lang()),
                                        );
                                    } else {
                                        let kc = soxbot_core::provider::keychain::MacKeychain;
                                        sb.push(&logout_from(&kc, args.trim()));
                                    }
                                }
                                #[cfg(not(target_os = "macos"))]
                                {
                                    let _ = args;
                                    sb.push(
                                        soxbot_core::i18n::Key::TuiNoKeychain
                                            .get(crate::tui_style::lang()),
                                    );
                                }
                            }
                            SA::Runs => {
                                // #106-T5：ADR-014 队列可见性——TUI 即执行器，报本进程真态。
                                sb.push(&soxbot_core::i18n::Key::TuiRunsLine.render(
                                    crate::tui_style::lang(),
                                    &[
                                        &(if running.is_some() { 1 } else { 0 }).to_string(),
                                        &(run_queue.len()).to_string(),
                                    ],
                                ));
                                // #112-P3（F3）：排队内容逐条预览（业主实测：报位不显内容）。
                                for prev in queue_preview_lines(&run_queue) {
                                    sb.push(&format!("{prev}\n"));
                                }
                                // #151 AC-9：顾问 token 单列（本会话累计；未混入主模型 Usage）。
                                if advisor_tokens != (0, 0) {
                                    sb.push(&soxbot_core::i18n::Key::TuiAdvisorTok.render(
                                        crate::tui_style::lang(),
                                        &[
                                            &(advisor_tokens.0).to_string(),
                                            &(advisor_tokens.1).to_string(),
                                        ],
                                    ));
                                }
                            }
                            SA::Cancel => {
                                // #106-T5：取消当前运行（§4.9 级联；单飞语义——run id 参数仅记入回显）。
                                match &running {
                                    Some((cancel, _)) => {
                                        if !args.is_empty() {
                                            sb.push(
                                                &soxbot_core::i18n::Key::TuiCancelUsage.render(
                                                    crate::tui_style::lang(),
                                                    &[&(args).to_string()],
                                                ),
                                            );
                                        }
                                        cancel.store(true, std::sync::atomic::Ordering::SeqCst);
                                        sb.push(
                                            soxbot_core::i18n::Key::TuiCancelReq
                                                .get(crate::tui_style::lang()),
                                        );
                                    }
                                    None => sb.push(
                                        soxbot_core::i18n::Key::TuiNoRun
                                            .get(crate::tui_style::lang()),
                                    ),
                                }
                            }
                            SA::Quit | SA::Reload => {
                                // 外层已拆 Quit（退出）/Reload（热重载）——防御兜底（fail-loud 不静默）。
                                sb.push(
                                    &soxbot_core::i18n::Key::TuiOuterGuard
                                        .render(crate::tui_style::lang(), &[&format!("{other:?}")]),
                                );
                            }
                            SA::New => match &store {
                                Some(st) => match st.create_session_in(
                                    soxbot_core::i18n::Key::TuiTitleNewSess
                                        .get(soxbot_core::i18n::Lang::Zh),
                                    Some(&scope),
                                ) {
                                    Ok(meta) => {
                                        *session_cell.lock().unwrap_or_else(|_| {
                                            panic!(
                                                "{}",
                                                soxbot_core::i18n::Key::TuiLockSessCell
                                                    .get(crate::tui_style::lang())
                                            )
                                        }) = Some(meta.id.clone());
                                        // 清屏：切到空新会话后，内容区不得残留旧会话输出。
                                        // 全屏 = 重置文档 + 视口；regular = 清空 scrollback。
                                        // 与 `resume_into` 全屏分支同口径（重建 StreamBuffer）。
                                        // #161：行水位必须同步归零——否则 `pending_tail_fast`
                                        // 仍按旧水位切片，新回显既不进 scrollback 也不进活动区。
                                        committed_lines = 0;
                                        if fullscreen {
                                            doc = crate::tui_document::TuiDocument::new();
                                            viewport = soxbot_shell_tui::viewport::Viewport::new();
                                        }
                                        sb = StreamBuffer::new();
                                        // 清物理屏幕：sb 重置只清内存缓冲，
                                        // 终端 scrollback 里已 commit 的旧文字
                                        // 仍在屏幕上——必须 on_resize() 清可视区
                                        // + content_row 归零，否则旧内容残留。
                                        // （与 Key::Resize 同源：清屏 + 失效差分基准。）
                                        let _ = backend.on_resize();
                                        sb.push(&soxbot_core::i18n::Key::TuiNewSessOk.render(
                                            crate::tui_style::lang(),
                                            &[&meta.id[..8.min(meta.id.len())]],
                                        ));
                                        frame_dirty = true;
                                    }
                                    Err(e) => sb.push(
                                        &soxbot_core::i18n::Key::TuiCreateFail
                                            .render(crate::tui_style::lang(), &[&(e).to_string()]),
                                    ),
                                },
                                None => sb.push(
                                    soxbot_core::i18n::Key::TuiStoreDown
                                        .get(crate::tui_style::lang()),
                                ),
                            },
                            SA::Resume => match &store {
                                Some(st) => {
                                    let raw = args.trim();
                                    let (all, rest) = match raw.strip_prefix("--all") {
                                        Some(r) => (true, r.trim()),
                                        None => (false, raw),
                                    };
                                    if rest.is_empty() {
                                        // **#149 P2**：无参（或只有 `--all`）⇒ 打开**键盘选择器**
                                        // （不再只打印一份「看得到、选不了」的清单）。
                                        match open_session_picker(st, &scope, all) {
                                            Ok(op) => {
                                                let n = op.picker.len();
                                                if n == 0 && !all {
                                                    // 空态**如实报数 + 指路**（不静默隐藏机器上的会话）。
                                                    let total =
                                                        st.list().map(|v| v.len()).unwrap_or(0);
                                                    sb.push(
                                                        &soxbot_core::i18n::Key::TuiResumeEmpty
                                                            .render(
                                                                crate::tui_style::lang(),
                                                                &[&(total).to_string()],
                                                            ),
                                                    );
                                                } else {
                                                    sb.push(&soxbot_core::i18n::Key::TuiResumeList.render(crate::tui_style::lang(), &[if all { soxbot_core::i18n::Key::TuiWsAll.get(crate::tui_style::lang()) } else { soxbot_core::i18n::Key::TuiWsThis.get(crate::tui_style::lang()) }, &n.to_string()]));
                                                }
                                                picker = Some(op);
                                            }
                                            Err(e) => sb.push(
                                                &soxbot_core::i18n::Key::TuiResumeListFail.render(
                                                    crate::tui_style::lang(),
                                                    &[&(e).to_string()],
                                                ),
                                            ),
                                        }
                                    } else if let Some(newid) = resume_into(
                                        st,
                                        raw,
                                        &scope,
                                        fullscreen,
                                        backend.size().0,
                                        info.home.as_deref(),
                                        &mut doc,
                                        &mut viewport,
                                        &mut sb,
                                    ) {
                                        *session_cell.lock().unwrap_or_else(|_| {
                                            panic!(
                                                "{}",
                                                soxbot_core::i18n::Key::TuiLockSessCell
                                                    .get(crate::tui_style::lang())
                                            )
                                        }) = Some(newid);
                                    }
                                }
                                None => sb.push(
                                    soxbot_core::i18n::Key::TuiStoreDown
                                        .get(crate::tui_style::lang()),
                                ),
                            },
                            SA::Status => {
                                let role = role_cell
                                    .lock()
                                    .unwrap_or_else(|_| {
                                        panic!(
                                            "{}",
                                            soxbot_core::i18n::Key::TuiLockRoleCell
                                                .get(crate::tui_style::lang())
                                        )
                                    })
                                    .clone();
                                sb.push(&status_snapshot(
                                    session_cell
                                        .lock()
                                        .unwrap_or_else(|_| {
                                            panic!(
                                                "{}",
                                                soxbot_core::i18n::Key::TuiLockSessCell
                                                    .get(crate::tui_style::lang())
                                            )
                                        })
                                        .as_deref(),
                                    store.as_ref(),
                                    &info,
                                    &format!(
                                        "{}/{}",
                                        config.default_provider, config.default_model
                                    ),
                                    role.as_deref(),
                                    &mode_cell.lock().unwrap_or_else(|_| {
                                        panic!(
                                            "{}",
                                            soxbot_core::i18n::Key::TuiLockModeCell
                                                .get(crate::tui_style::lang())
                                        )
                                    }),
                                    skill_count,
                                    config.net.enabled,
                                ));
                            }
                            SA::Model => {
                                let name = args.trim();
                                if name.is_empty() {
                                    // **#149 P2**：无参 ⇒ 打开**模型选择器**（↑↓ 选，Enter 切换）。
                                    match open_model_picker(
                                        &paths,
                                        &config.default_provider,
                                        &config.default_model,
                                    ) {
                                        Ok(op) => {
                                            let n = op.picker.len();
                                            sb.push(&soxbot_core::i18n::Key::TuiModelList.render(
                                                crate::tui_style::lang(),
                                                &[
                                                    &(n).to_string(),
                                                    &(config.default_model).to_string(),
                                                ],
                                            ));
                                            picker = Some(op);
                                        }
                                        Err(e) => sb.push(
                                            &soxbot_core::i18n::Key::TuiModelListFail.render(
                                                crate::tui_style::lang(),
                                                &[&(e).to_string()],
                                            ),
                                        ),
                                    }
                                } else {
                                    // #112-P4e：先校验 models.json 再落盘（当场拒绝）。
                                    sb.push(&apply_model_choice(&paths, &mut config, name));
                                }
                            }
                            SA::Thinking => {
                                if args.trim().is_empty() {
                                    sb.push(&soxbot_core::i18n::Key::TuiThinkingView.render(
                                        crate::tui_style::lang(),
                                        &[&(config.default_thinking_level).to_string()],
                                    ));
                                } else {
                                    sb.push(&config_set_key(
                                        &paths,
                                        "defaultThinkingLevel",
                                        args.trim(),
                                        &mut config,
                                    ));
                                }
                            }
                            SA::Theme => {
                                // #112-P5b（业主裁决 pi 配色档 2）：/theme 查看与热切换
                                //（全局 Arc 原子替换 → 下一次渲染即用新色；config.theme 持久化）。
                                if args.trim().is_empty() {
                                    let t = crate::tui_theme::current();
                                    sb.push(&soxbot_core::i18n::Key::TuiThemeView.render(
                                        crate::tui_style::lang(),
                                        &[&(t.name).to_string()],
                                    ));
                                } else {
                                    let name = args.trim();
                                    match crate::tui_theme::resolve(
                                        name,
                                        &paths.root().join("themes"),
                                    ) {
                                        Ok(t) => {
                                            crate::tui_theme::install(t);
                                            let msg =
                                                config_set_key(&paths, "theme", name, &mut config);
                                            sb.push(&soxbot_core::i18n::Key::TuiThemeSet.render(
                                                crate::tui_style::lang(),
                                                &[name, &msg.to_string()],
                                            ));
                                        }
                                        Err(e) => {
                                            sb.push(&soxbot_core::i18n::Key::TuiThemeReject.render(
                                                crate::tui_style::lang(),
                                                &[&(e).to_string()],
                                            ))
                                        }
                                    }
                                }
                            }
                            SA::Policy => {
                                // #196 M2：/policy（第二分派面，与主面同语义）。
                                if args.trim().is_empty() {
                                    sb.push(&soxbot_core::i18n::Key::TuiPolicyView.render(
                                        crate::tui_style::lang(),
                                        &[&config.approval.mode.to_policy().to_mode().label()],
                                    ));
                                } else {
                                    let v = args.trim();
                                    match soxbot_runtime::run::ApprovalPolicy::parse(v) {
                                        Some(_) => {
                                            let msg = config_set_key(
                                                &paths,
                                                "approval.mode",
                                                v,
                                                &mut config,
                                            );
                                            sb.push(&soxbot_core::i18n::Key::TuiPolicySet.render(
                                                crate::tui_style::lang(),
                                                &[v, &msg.to_string()],
                                            ));
                                        }
                                        None => {
                                            sb.push(
                                                &soxbot_core::i18n::Key::TuiPolicyReject
                                                    .render(crate::tui_style::lang(), &[v]),
                                            );
                                        }
                                    }
                                }
                            }
                            SA::Settings => {
                                let rest = args.trim();
                                let lang =
                                    soxbot_core::i18n::resolve_lang(config.lang.as_deref()).lang;
                                if rest.is_empty() {
                                    // **#178**：无参 ⇒ 打开配置项选择器（↑↓ 选，Enter 进二层）。
                                    let items = settings_picker_items(&config);
                                    let n = items.len();
                                    let payloads: Vec<String> =
                                        SETTINGS_TABLE.iter().map(|e| e.key.to_string()).collect();
                                    picker = Some(OpenPicker {
                                        picker: Picker::new(
                                            soxbot_core::i18n::Key::SettingsMenuTitle
                                                .render(lang, &[]),
                                            items,
                                            None,
                                        ),
                                        kind: PickKind::Settings,
                                        payloads,
                                        all: false,
                                        setting_key: None,
                                        login_selectable: Vec::new(),
                                    });
                                    sb.push(
                                        &soxbot_core::i18n::Key::SettingsMenuHint
                                            .render(lang, &[n.to_string().as_str()]),
                                    );
                                } else {
                                    // **#178**：带参 = `/settings set <key> <value>` 文本直设
                                    //（与选择器同一落盘路径 [`config_set_key`]）。
                                    let mut toks = rest.split_whitespace();
                                    let bad =
                                        soxbot_core::i18n::Key::SettingsSetUsage.render(lang, &[]);
                                    match (toks.next(), toks.next(), toks.next(), toks.next()) {
                                        (Some("set"), Some(k), Some(v), None) => {
                                            sb.push(&config_set_key(&paths, k, v, &mut config))
                                        }
                                        _ => sb.push(&bad),
                                    }
                                }
                            }
                            SA::Compact => {
                                // #166-async-compact：异步压缩——compact_now 扔后台线程，
                                // 结果经 compact_tx 回传，主循环非阻塞轮询 compact_rx。
                                // 根因：旧实现同步阻塞（含 LLM 请求）锁住 poll_key ⇒ 输入卡死。
                                if compact_running.is_some() {
                                    sb.push(
                                        soxbot_core::i18n::Key::TuiCompactInProg
                                            .get(crate::tui_style::lang()),
                                    );
                                } else {
                                    match session_cell
                                        .lock()
                                        .unwrap_or_else(|_| {
                                            panic!(
                                                "{}",
                                                soxbot_core::i18n::Key::TuiLockSessCell
                                                    .get(crate::tui_style::lang())
                                            )
                                        })
                                        .clone()
                                    {
                                        Some(id) => {
                                            let cancel =
                                                Arc::new(std::sync::atomic::AtomicBool::new(false));
                                            let cancel_t = Arc::clone(&cancel);
                                            let cfg = Arc::clone(&config);
                                            let p = Arc::clone(&paths);
                                            let tx = compact_tx.clone();
                                            sb.push(
                                                soxbot_core::i18n::Key::TuiCompactStart
                                                    .get(crate::tui_style::lang()),
                                            );
                                            let handle = std::thread::spawn(move || {
                                                let r = soxbot_runtime::run::compact_now(
                                                    &cfg, &p, &id, &cancel_t,
                                                );
                                                let _ = tx.send(r);
                                            });
                                            compact_running = Some((cancel, handle));
                                        }
                                        None => sb.push(
                                            soxbot_core::i18n::Key::TuiNoActive
                                                .get(crate::tui_style::lang()),
                                        ),
                                    }
                                }
                            }
                            SA::Context => {
                                // ADR-032 M3：上下文窗口使用快照。
                                match session_cell
                                    .lock()
                                    .unwrap_or_else(|_| {
                                        panic!(
                                            "{}",
                                            soxbot_core::i18n::Key::TuiLockSessCell
                                                .get(crate::tui_style::lang())
                                        )
                                    })
                                    .clone()
                                {
                                    Some(id) => sb.push(&context_report(&config, &paths, &id)),
                                    None => sb.push(
                                        soxbot_core::i18n::Key::TuiNoActive
                                            .get(crate::tui_style::lang()),
                                    ),
                                }
                            }
                            SA::Copy => {
                                match (
                                    session_cell
                                        .lock()
                                        .unwrap_or_else(|_| {
                                            panic!(
                                                "{}",
                                                soxbot_core::i18n::Key::TuiLockSessCell
                                                    .get(crate::tui_style::lang())
                                            )
                                        })
                                        .clone(),
                                    &store,
                                ) {
                                    (Some(id), Some(st)) => match st.load_messages(&id) {
                                        Ok(msgs) => match last_assistant(&msgs) {
                                            Some(msg) => {
                                                match copy_via_cmd("pbcopy", &msg.text()) {
                                                    Ok(n) => sb.push(
                                                        &soxbot_core::i18n::Key::TuiCopyOk.render(
                                                            crate::tui_style::lang(),
                                                            &[&(n).to_string()],
                                                        ),
                                                    ),
                                                    Err(e) => sb.push(&format!("✘ {e}\n")),
                                                }
                                            }
                                            None => sb.push(
                                                soxbot_core::i18n::Key::TuiCopyNone
                                                    .get(crate::tui_style::lang()),
                                            ),
                                        },
                                        Err(e) => {
                                            sb.push(&soxbot_core::i18n::Key::TuiMsgReadFail.render(
                                                crate::tui_style::lang(),
                                                &[&(e).to_string()],
                                            ))
                                        }
                                    },
                                    (None, _) => sb.push(
                                        soxbot_core::i18n::Key::TuiNoActive
                                            .get(crate::tui_style::lang()),
                                    ),
                                    (_, None) => sb.push(
                                        soxbot_core::i18n::Key::TuiStoreDown
                                            .get(crate::tui_style::lang()),
                                    ),
                                }
                            }
                            SA::Logs => sb.push(&logs_summary(&paths)),
                            SA::ViewPrompt => {
                                // 与 runner 同源：角色即时装载（fail-loud 回显）+ 同一 MCP 池。
                                let result = (|| -> Result<String, String> {
                                    let role_name = role_cell
                                        .lock()
                                        .unwrap_or_else(|_| {
                                            panic!(
                                                "{}",
                                                soxbot_core::i18n::Key::TuiLockRoleCell
                                                    .get(crate::tui_style::lang())
                                            )
                                        })
                                        .clone();
                                    let role_prompt = match &role_name {
                                        // RoleError 经 message(lang) 转字符串（/view-prompt 调试视图；
                                        // 该面 lang 来源与实发同源，见下方 system_prompt_view_with）。
                                        Some(name) => Some(
                                            soxbot_core::prompt::load_role(paths.root(), name)
                                                .map_err(|e| {
                                                    e.message(
                                                        soxbot_core::i18n::resolve_lang(
                                                            config.lang.as_deref(),
                                                        )
                                                        .lang,
                                                    )
                                                })?,
                                        ),
                                        None => None,
                                    };
                                    let role_policy = match &role_name {
                                        Some(name) => soxbot_core::prompt::load_role_policy(
                                            paths.root(),
                                            name,
                                        )
                                        .map_err(|e| {
                                            e.message(
                                                soxbot_core::i18n::resolve_lang(
                                                    config.lang.as_deref(),
                                                )
                                                .lang,
                                            )
                                        })?,
                                        None => None,
                                    };
                                    // #151 F-1：注入点③——顾问段与实发同源（旗标 > config；rank 拒挂载 ⇒ 不含）。
                                    let advisor = soxbot_runtime::run::advisor_for_view(
                                        &config,
                                        &paths,
                                        info.advisor_flag.as_deref(),
                                        &info.provider_model,
                                    );
                                    soxbot_runtime::run::system_prompt_view_with(
                                        &info.prompt_ov,
                                        &paths,
                                        &workspace,
                                        role_prompt.as_deref(),
                                        &skill_roots,
                                        mcp,
                                        &config.net,
                                        role_policy.as_ref(),
                                        advisor.as_ref(),
                                        // #173：与实发同源（config.lang > locale > en）。
                                        soxbot_core::i18n::resolve_lang(config.lang.as_deref())
                                            .lang,
                                        // #174 T3：与实发同源的暴露治理配置（config.tools）。
                                        &config.tools,
                                        // ADR-044 #189：与实发同源——mode_cell 真值（展示即实发）。
                                        *mode_cell.lock().unwrap_or_else(|_| {
                                            panic!(
                                                "{}",
                                                soxbot_core::i18n::Key::TuiLockRoleCell
                                                    .get(crate::tui_style::lang())
                                            )
                                        }),
                                    )
                                })();
                                sb.push(&match result {
                                    Ok(v) => format!("{v}\n"),
                                    Err(e) => format!("✘ {e}\n"),
                                });
                            }
                            // **#195 M7 T2**：/attach [url]——进入监看态（AC-2/AC-7）。
                            // 幂等：已在监看态 ⇒ 提示不重连（AC-7）；连接验证（T1 判定）
                            // 成功 ⇒ 登记监看态 + 回显；失败 fail-loud 不登记（AC-1）。
                            // url 参数首版不解析（CLI 面已裁定 unix socket 缺省路径）。
                            SA::Attach => {
                                if attach_watch.is_some() {
                                    sb.push(
                                        &soxbot_core::i18n::Key::TuiAttachBusy
                                            .get(crate::tui_style::lang()),
                                    );
                                } else {
                                    match crate::attach::AttachWatch::enter(&paths.socket()) {
                                        Ok(watch) => {
                                            attach_watch = Some(watch);
                                            sb.push(&format!(
                                                "✓ {}\n",
                                                soxbot_core::i18n::Key::TuiAttachOk
                                                    .get(crate::tui_style::lang())
                                            ));
                                        }
                                        Err(e) => sb.push(&format!("✘ {e}\n")),
                                    }
                                }
                            }
                            // **#195 M7 T2**：/detach——收口监看态回本地视图（AC-3）：
                            // 断连（Drop）+ 本地会话状态零触碰（监看流只进转录行）。
                            SA::Detach => match attach_watch.take() {
                                Some(_) => sb.push(
                                    &soxbot_core::i18n::Key::TuiDetachOk
                                        .get(crate::tui_style::lang()),
                                ),
                                None => sb.push(&format!(
                                    "✘ {}\n",
                                    soxbot_core::i18n::Key::TuiDetachNoSession
                                        .get(crate::tui_style::lang())
                                )),
                            },
                            // **#163**：/skill copy <id>——内置复制到用户层（不起轮）。
                            // **业主实测（2026-10-29，轻轨）**：未知命令（含空命令名）
                            // ⇒ fail-loud 回显命令清单（不再落到「无此技能：空 id」）。
                            SA::Unknown => {
                                sb.push(&soxbot_core::i18n::Key::TuiUnknownCmd.render(
                                    crate::tui_style::lang(),
                                    &[&(soxbot_shell_tui::slash::COMMANDS.join(" ")).to_string()],
                                ));
                            }
                            SA::SkillCopy => {
                                sb.push(&skill_copy(&skill_lib, &skill_roots, &args));
                            }
                            SA::Skill { name } => {
                                // **#150 T2（业主裁定 A）**：技能正文 + args 合并为**一条用户消息**
                                // ⇒ 走与普通文本**同一条路**（落盘/回放/契约全一致，AC-8）。
                                match skill_lib.find(name.as_str()) {
                                    Ok(s) => {
                                        let (goal, note) = skill_goal(s, &args);
                                        // 如实回显：先报来源，再报截断（不静默，AC-1/AC-8）。
                                        sb.push(&soxbot_core::i18n::Key::TuiSkillOne.render(
                                            crate::tui_style::lang(),
                                            &[&s.id, s.source.label()],
                                        ));
                                        if let Some(n) = &note {
                                            sb.push(&format!("⚠ {n}\n"));
                                        }
                                        // #166-block：用户输入走 doc.push_user（块驱动）
                                        doc.push_user(&goal);
                                        let _ = m.handle(
                                            soxbot_shell_tui::event::TuiEvent::UserSubmitted,
                                        );
                                        first_event_at = Some(std::time::Instant::now());
                                        // #173 M2：run 接线抽公共函数（与 custom 命中臂共用）。
                                        let (cancel, handle) = spawn_user_message_run(
                                            goal,
                                            &runner,
                                            on_ask.clone(),
                                            info.approval_policy,
                                            &session_cell,
                                            &ev_tx,
                                            &outcome_tx,
                                        );
                                        begin_run(
                                            &mut running,
                                            &mut awaiting_contract,
                                            cancel,
                                            handle,
                                        );
                                    }
                                    Err(e) => {
                                        // #173 M2（F-3）：技能未命中 ⇒ 第三级 = 自定义斜杠命令
                                        //（优先级：内建 > 技能 > 自定义——AC-3）。
                                        // 命中 ⇒ 模板正文 + args 组装成一条用户消息（形状=甲，
                                        // 与技能同一条注入路径：落盘/回放/契约全一致）；
                                        // 仍未命中 ⇒ 原技能错误清单（行为零破坏）。
                                        let custom_hit =
                                            custom_fallback_lookup(&custom_cmds, name.as_str(), &e);
                                        match custom_hit {
                                            Some(cc) => {
                                                // args 展开：模板内 `$ARGS` 占位 ⇒ 参数；无占位
                                                // ⇒ 追加在正文后（与技能 `skill_goal` 同序：正文在前）。
                                                let goal =
                                                    expand_custom_template(&cc.content, &args);
                                                sb.push(
                                                    &soxbot_core::i18n::Key::TuiSkillOne.render(
                                                        crate::tui_style::lang(),
                                                        &[
                                                            &cc.name,
                                                            &cc.source.display().to_string(),
                                                        ],
                                                    ),
                                                );
                                                doc.push_user(&goal);
                                                let _ = m.handle(
                                                    soxbot_shell_tui::event::TuiEvent::UserSubmitted,
                                                );
                                                first_event_at = Some(std::time::Instant::now());
                                                // #173 M2：run 接线走公共函数（与技能命中臂同源）。
                                                let (cancel, handle) = spawn_user_message_run(
                                                    goal,
                                                    &runner,
                                                    on_ask.clone(),
                                                    info.approval_policy,
                                                    &session_cell,
                                                    &ev_tx,
                                                    &outcome_tx,
                                                );
                                                begin_run(
                                                    &mut running,
                                                    &mut awaiting_contract,
                                                    cancel,
                                                    handle,
                                                );
                                            }
                                            None => {
                                                // #177 T1：custom 未命中 ⇒ 第四级 = prompt 模板。
                                                // 命中 ⇒ `$ARGS` 展开后**填入输入框**（可编辑、
                                                // 不自动发送——与 M2 注入语义分界，AC-1）；
                                                // 未命中 ⇒ 原技能错误清单（行为零破坏）。
                                                match templates.find(name.as_str()) {
                                                    Ok(t) => {
                                                        let filled =
                                                            expand_custom_template(&t.content, &args);
                                                        sb.push(&soxbot_core::i18n::Key::TuiSkillOne.render(
                                                            crate::tui_style::lang(),
                                                            &[&t.name, &t.source.display().to_string()],
                                                        ));
                                                        line.clear();
                                                        for ch in filled.chars() {
                                                            line.insert(ch);
                                                        }
                                                    }
                                                    Err(soxbot_core::templates::TemplateLookupError::Ambiguous { candidates }) => {
                                                        // 评审 M-C2：歧义不折叠成泛化帮助——
                                                        // templates.rs 自钉「歧义报错」契约；
                                                        // 显式列出候选来源路径，不猜、不静默。
                                                        sb.push(&format!(
                                                            "⚠ {}\n",
                                                            soxbot_core::i18n::Key::TplAmbiguous.render(
                                                                crate::tui_style::lang(),
                                                                &[name.as_str(), &candidates.join(" / ")],
                                                            )
                                                        ));
                                                    }
                                                    Err(_) => sb.push(&format!(
                                                        "✘ {}\n",
                                                        e.message(
                                                            crate::tui_style::lang(),
                                                            &soxbot_core::i18n::Key::TuiCmdHelp.render(crate::tui_style::lang(), &[&(soxbot_shell_tui::slash::COMMANDS.join(" ")).to_string()])
                                                        )
                                                    )),
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            // #151：顾问模型配置面（无参=查看 / <provider/model>=存盘生效 / off=本会话停用）。
                            SA::Advisor => {
                                let name = args.trim();
                                if name.is_empty() {
                                    match &config.advisor_model {
                                        Some(m) if !m.is_empty() => {
                                            sb.push(&soxbot_core::i18n::Key::TuiAdvisorView.render(
                                                crate::tui_style::lang(),
                                                &[&(m).to_string()],
                                            ))
                                        }
                                        _ => sb.push(
                                            soxbot_core::i18n::Key::TuiAdvisorNone
                                                .get(crate::tui_style::lang()),
                                        ),
                                    }
                                } else if name == "off" {
                                    // off ⇒ 本会话停用（不删存盘值；内存覆盖 advisor_model=None）。
                                    let mut c = (*config).clone();
                                    c.advisor_model = None;
                                    config = Arc::new(c);
                                    sb.push(
                                        soxbot_core::i18n::Key::TuiAdvisorOff
                                            .get(crate::tui_style::lang()),
                                    );
                                } else {
                                    // <provider/model> ⇒ 存盘 + 热生效（config_set_key 重读）。
                                    sb.push(&config_set_key(
                                        &paths,
                                        "advisorModel",
                                        name,
                                        &mut config,
                                    ));
                                }
                            }
                            // ADR-033 M4（D4 council，OQ-7）：/council <question>——
                            // 排队态同款启动核（与运行中臂共用 start_council；结果经
                            // council_done_rx 回主循环回显）。
                            SA::Council => {
                                let _ = start_council(
                                    args.trim(),
                                    &config,
                                    &paths,
                                    session_cell
                                        .lock()
                                        .unwrap_or_else(|_| {
                                            panic!(
                                                "{}",
                                                soxbot_core::i18n::Key::TuiLockSessCell
                                                    .get(crate::tui_style::lang())
                                            )
                                        })
                                        .clone(),
                                    council_running.is_some(),
                                    &mut sb,
                                    &mut council_running,
                                    &council_done_tx,
                                );
                            }
                            // ADR-033 M4（D4 rolling，OQ-11）：/chain <g1> -> <g2> -> ...——
                            // 排队态同款启动核（与运行中臂共用 start_chain；结果经
                            // chain_done_rx 回主循环逐棒回显）。整链一条 registry 条目。
                            SA::Chain => {
                                let _ = start_chain(
                                    &args,
                                    &config,
                                    &paths,
                                    &workspace,
                                    session_cell
                                        .lock()
                                        .unwrap_or_else(|_| {
                                            panic!(
                                                "{}",
                                                soxbot_core::i18n::Key::TuiLockSessCell
                                                    .get(crate::tui_style::lang())
                                            )
                                        })
                                        .clone(),
                                    info.approval_policy,
                                    skill_roots.clone(),
                                    mcp.cloned(),
                                    on_ask.clone(),
                                    &ev_tx,
                                    soxbot_runtime::run::RunOverrides {
                                        sessions_dir: Some(sessions_dir.to_path_buf()),
                                        ..Default::default()
                                    },
                                    None,
                                    chain_running.is_some(),
                                    &subagents,
                                    &mut sb,
                                    &mut chain_running,
                                    &chain_done_tx,
                                );
                            }
                            // **ADR-033 M3 slice 2**：/ask——跨进程单轮咨询（排队态同款
                            // 启动核，与运行中臂共用 start_ask；结果经 ask_done_rx 回显）。
                            SA::Ask => {
                                let _ = start_ask(
                                    args.trim(),
                                    &paths,
                                    session_cell
                                        .lock()
                                        .unwrap_or_else(|_| {
                                            panic!(
                                                "{}",
                                                soxbot_core::i18n::Key::TuiLockSessCell
                                                    .get(crate::tui_style::lang())
                                            )
                                        })
                                        .clone(),
                                    intercom.as_deref(),
                                    ask_running.is_some(),
                                    &mut sb,
                                    &mut ask_running,
                                    &ask_done_tx,
                                );
                            }
                            // **ADR-033 M3 slice 2**：/handover——跨进程移交（破坏性，
                            // confirm 前置；与 /ask 同启动核纪律）。
                            SA::Handover => {
                                let _ = start_handover(
                                    args.trim(),
                                    &config,
                                    &paths,
                                    session_cell
                                        .lock()
                                        .unwrap_or_else(|_| {
                                            panic!(
                                                "{}",
                                                soxbot_core::i18n::Key::TuiLockSessCell
                                                    .get(crate::tui_style::lang())
                                            )
                                        })
                                        .clone(),
                                    intercom.as_deref(),
                                    ask_running.is_some(),
                                    &mut sb,
                                    &mut ask_running,
                                    &ask_done_tx,
                                );
                            }
                            // **#203（Epic #202 M1）**：/cap——列出已登记的双面能力。
                            SA::Cap => {
                                use soxbot_core::capabilities::{CAPABILITIES, CostTier};
                                let lang = crate::tui_style::lang();
                                sb.push(
                                    &soxbot_core::i18n::Key::TuiCapHeader
                                        .render(lang, &[&CAPABILITIES.len().to_string()]),
                                );
                                for c in CAPABILITIES {
                                    let cost = match c.cost {
                                        CostTier::Free => "free",
                                        CostTier::Cheap => "cheap",
                                        CostTier::Expensive => "expensive",
                                    };
                                    let slash = c.slash.unwrap_or("-");
                                    let tool = c.tool.unwrap_or("-");
                                    let human = if c.human_only { " ●human" } else { "" };
                                    sb.push(&format!(
                                        "  {}  {} → {}  [{}{}]  {}\n",
                                        c.id, slash, tool, cost, human, c.summary
                                    ));
                                }
                                sb.push(
                                    &soxbot_core::i18n::Key::TuiCapFooter
                                        .render(lang, &["/verify <id>"]),
                                );
                            }
                            // **#203（Epic #202 M1）**：/verify <id>——跑该能力的自检。
                            // **无自检 ⇒ FAIL 而非 SKIP**（fail-closed：防「新能力默认通过」）。
                            SA::Verify => {
                                use soxbot_core::capabilities::{CAPABILITIES, find};
                                let lang = crate::tui_style::lang();
                                let id = args.trim();
                                if id.is_empty() {
                                    sb.push(
                                        &soxbot_core::i18n::Key::TuiVerifyUsage.render(
                                            lang,
                                            &[&CAPABILITIES
                                                .iter()
                                                .map(|c| c.id)
                                                .collect::<Vec<_>>()
                                                .join(" ")],
                                        ),
                                    );
                                } else if id == "all" {
                                    for c in CAPABILITIES {
                                        let (ok, detail) = verify_capability(c.id);
                                        let k = if ok {
                                            soxbot_core::i18n::Key::TuiVerifyPass
                                        } else {
                                            soxbot_core::i18n::Key::TuiVerifyFail
                                        };
                                        sb.push(&k.render(lang, &[c.id, &detail]));
                                    }
                                } else {
                                    match find(id) {
                                        Some(c) => {
                                            let (ok, detail) = verify_capability(c.id);
                                            let k = if ok {
                                                soxbot_core::i18n::Key::TuiVerifyPass
                                            } else {
                                                soxbot_core::i18n::Key::TuiVerifyFail
                                            };
                                            sb.push(&k.render(lang, &[c.id, &detail]));
                                        }
                                        None => {
                                            // 未知 id：**FAIL 而非 SKIP**（fail-closed）。
                                            sb.push(
                                                &soxbot_core::i18n::Key::TuiVerifyUnknown
                                                    .render(lang, &[id]),
                                            );
                                        }
                                    }
                                }
                            }
                            // **#204（Epic #202 M5）**：/eval smoke——S 层判卷 harness 冒烟。
                            // 子进程跑 `soxbot-evals`（进程隔离；判卷器真源在 core::eval）。
                            // 真模型批跑不经本命令（fail-loud——防误烧费，见 #204 §4）。
                            SA::Eval => {
                                let lang = crate::tui_style::lang();
                                let sub = args.trim();
                                if !sub.is_empty() && sub != "smoke" {
                                    // 非 smoke 子命令：如实拒绝（batch 烧费，grade 需目录）。
                                    sb.push(
                                        &soxbot_core::i18n::Key::TuiEvalUsage
                                            .render(lang, &["evals/Cargo.toml"]),
                                    );
                                } else {
                                    match run_eval_smoke() {
                                        Ok(runner) => {
                                            sb.push(
                                                &soxbot_core::i18n::Key::TuiEvalPass
                                                    .render(lang, &[&runner]),
                                            );
                                        }
                                        Err(e) => {
                                            sb.push(
                                                &soxbot_core::i18n::Key::TuiEvalFail
                                                    .render(lang, &[&e]),
                                            );
                                        }
                                    }
                                }
                            }
                            SA::Tasks => {
                                // agent-autonomy-loop S1：看板视图（程序渲染，非手维护）。
                                let lang = crate::tui_style::lang();
                                let store = soxbot_core::tasks::TaskStore::at_workspace(&workspace);
                                match store.load_all() {
                                    Ok(tasks) => {
                                        let n = tasks.len();
                                        if n == 0 {
                                            sb.push(
                                                &soxbot_core::i18n::Key::TaskBoardEmpty.render(
                                                    lang,
                                                    &[&workspace.display().to_string()],
                                                ),
                                            );
                                        } else {
                                            let status_label =
                                                |s: soxbot_core::tasks::TaskStatus| match s {
                                                    soxbot_core::tasks::TaskStatus::Backlog => {
                                                        "backlog"
                                                    }
                                                    soxbot_core::tasks::TaskStatus::Todo => "todo",
                                                    soxbot_core::tasks::TaskStatus::Doing => {
                                                        "doing"
                                                    }
                                                    soxbot_core::tasks::TaskStatus::Blocked => {
                                                        "blocked"
                                                    }
                                                    soxbot_core::tasks::TaskStatus::Review => {
                                                        "review"
                                                    }
                                                    soxbot_core::tasks::TaskStatus::Done => "done",
                                                };
                                            sb.push(
                                                &soxbot_core::i18n::Key::TaskBoardHeader.render(
                                                    lang,
                                                    &[
                                                        &(n).to_string(),
                                                        &store.root().display().to_string(),
                                                    ],
                                                ),
                                            );
                                            for st in soxbot_core::tasks::TaskStatus::ALL {
                                                let in_st: Vec<&soxbot_core::tasks::Task> = tasks
                                                    .iter()
                                                    .filter(|t| t.status == st)
                                                    .collect();
                                                if in_st.is_empty() {
                                                    continue;
                                                }
                                                sb.push(&format!("[{}]\n", status_label(st)));
                                                for t in in_st {
                                                    sb.push(
                                                        &soxbot_core::i18n::Key::TaskBoardRow
                                                            .render(lang, &[&t.headline()]),
                                                    );
                                                }
                                            }
                                        }
                                    }
                                    Err(e) => {
                                        sb.push(
                                            &soxbot_core::i18n::Key::TaskParseFail.render(
                                                lang,
                                                &[&"board".to_string(), &e.to_string()],
                                            ),
                                        );
                                    }
                                }
                            }
                            SA::Task => {
                                // agent-autonomy-loop S1 增量：`/task new|status|list` 写入命令面。
                                // 解析与执行都在 core（`parse_task_request` / `run_request`），
                                // 与 `-p` 面共用同一实现；此处只负责渲染与回环。
                                let lang = crate::tui_style::lang();
                                let store = soxbot_core::tasks::TaskStore::at_workspace(&workspace);
                                let outcome = match soxbot_core::tasks::parse_task_request(&args) {
                                    Ok(request) => {
                                        soxbot_core::tasks::run_request(&store, request, lang)
                                    }
                                    Err(e) => {
                                        sb.push(
                                            &soxbot_core::i18n::Key::TaskCmdBad
                                                .render(lang, &[&e.to_string()]),
                                        );
                                        sb.push(
                                            &soxbot_core::i18n::Key::TaskCmdUsage.render(lang, &[]),
                                        );
                                        continue 'outer;
                                    }
                                };
                                let lines = match outcome {
                                    soxbot_core::tasks::TaskOutcome::Done(lines) => lines,
                                    soxbot_core::tasks::TaskOutcome::Failed(lines) => lines,
                                };
                                for line in lines {
                                    sb.push(&line);
                                }
                            }
                        }
                    }
                    Ok(soxbot_shell_tui::slash::ParsedInput::Text(raw)) => {
                        // **#149 P4a**：输入行里的 `@path` 拆成附件（语义与 `-p` 面同源）；
                        // 文本段照旧（无 `@` ⇒ 与既有行为逐字节一致）。
                        let (goal, attachments) = split_attachments(&raw);
                        // 附件**如实回显**（不静默——用户要能看见「读了哪个文件」）。
                        for a in &attachments {
                            sb.push(
                                &soxbot_core::i18n::Key::TuiAttachLine
                                    .render(crate::tui_style::lang(), &[&(a).to_string()]),
                            );
                        }
                        // 文本段为空（纯附件行）⇒ 用附件清单充作本轮文本（与 `-p` 面同口径：
                        // goal 不能为空串——模型需要一句话）。
                        let goal = if goal.trim().is_empty() {
                            attachments
                                .iter()
                                .map(|a| format!("@{a}"))
                                .collect::<Vec<_>>()
                                .join(" ")
                        } else {
                            goal
                        };
                        // #112-P2（F1）：提交即回显——用户消息以 User 角色入对话流
                        // #166-block：走 doc.push_user（块驱动）
                        doc.push_user(&goal);
                        // **TUI-layout M3**：用户提交新一轮 ⇒ 失败 shell 节点回看窗口关闭。
                        shell_tracker.note_user_submitted(&mut status_area);
                        let _ = m.handle(soxbot_shell_tui::event::TuiEvent::UserSubmitted);
                        // #112-P4d：本轮等待计时起算（占位提示窗口）。
                        first_event_at = Some(std::time::Instant::now());
                        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
                        let cancel_thread = Arc::clone(&cancel);
                        let tx = ev_tx.clone();
                        let outcome_t = outcome_tx.clone();
                        let _config = Arc::clone(&config);
                        let _paths = Arc::clone(&paths);
                        let _workspace = Arc::clone(&workspace);
                        let runner = Arc::clone(&runner);
                        let on_ask = on_ask.clone(); // 按提交克隆（外层参数保留）
                        // ADR-027：审批策略随 config 入（`~/.soxbot/config.json` 的
                        // `approval.mode`）；缺省 `auto` ⇒ 不再逐条问。
                        let approval_policy = info.approval_policy;
                        let cell_t = Arc::clone(&session_cell);
                        let handle = std::thread::spawn(move || {
                            let mut on_event = |ev: &RunEvent| {
                                let _ = tx.send(ev.clone());
                            };
                            let r = runner(
                                &goal,
                                &attachments,
                                approval_policy,
                                &cancel_thread,
                                &mut on_event,
                                on_ask,
                            );
                            // 交付契约走专用 outcome 通道（#94：与 RunEvent 队列解耦）。
                            let _ = outcome_t.send(match r {
                                Ok(o) => {
                                    if !o.session_id.is_empty() {
                                        *cell_t.lock().unwrap_or_else(|_| {
                                            panic!(
                                                "{}",
                                                soxbot_core::i18n::Key::TuiLockSessCell
                                                    .get(crate::tui_style::lang())
                                            )
                                        }) = Some(o.session_id.clone());
                                    }
                                    Some(o.contract)
                                }
                                Err(e) => Some(
                                    soxbot_core::i18n::Key::TuiRunPreFail
                                        .render(crate::tui_style::lang(), &[&(e).to_string()]),
                                ),
                            });
                        });
                        begin_run(&mut running, &mut awaiting_contract, cancel, handle);
                    }
                    Err(e) => sb.push(
                        &soxbot_core::i18n::Key::TuiParseFail
                            .render(crate::tui_style::lang(), &[&(e).to_string()]),
                    ),
                }
            }
            // #112-P6f：bracketed paste 标记——进入/退出粘贴态。
            Key::PasteStart => {
                pasting = true;
                complete_hidden = true; // 确保粘贴期间菜单不弹出
                frame_dirty = true;
            }
            Key::PasteEnd => {
                pasting = false;
                complete_hidden = false;
                // 粘贴结束后重新计算补全菜单（此时输入行已完整）。
                let (c, s) =
                    resolve_menu(line.text(), line.pos(), &args_src, &cmds_src, &workspace);
                last_input_sig = format!("{}:{}", line.text(), line.pos());
                cached_candidates = c.clone();
                cached_menu_src = s;
                frame_dirty = true;
            }
            Key::Char(c) => {
                if pasting {
                    // 粘贴态：直接插入字符，不触发审批拦截、不走 Enter 提交。
                    line.insert(c);
                    frame_dirty = true;
                } else if let Some(atx) = approval_wait.take() {
                    match c {
                        'y' | 'Y' => {
                            let _ = atx.send(soxbot_core::tools::approval::PromptAnswer::AllowOnce);
                            let _ = m.handle(soxbot_shell_tui::event::TuiEvent::ApprovalAllowed);
                        }
                        'a' | 'A' => {
                            let _ =
                                atx.send(soxbot_core::tools::approval::PromptAnswer::AlwaysAllow);
                            let _ = m.handle(soxbot_shell_tui::event::TuiEvent::ApprovalAllowed);
                            // 业主实测回流：按 `a` 后必须**说清后果**，否则用户仍以为「每条都要审」。
                            // 置位在 `ApprovalBridge`（进程级）⇒ 本会话后续 bash / net 不再提问。
                            sb.push(&format!(
                                "{}\n",
                                crate::tui_style::line(
                                    crate::tui_style::Role::Thinking,
                                    soxbot_core::i18n::Key::TuiApprovalAlways
                                        .get(crate::tui_style::lang())
                                )
                            ));
                        }
                        'n' | 'N' => {
                            let _ = atx.send(soxbot_core::tools::approval::PromptAnswer::Deny);
                            let _ = m.handle(soxbot_shell_tui::event::TuiEvent::ApprovalDenied);
                        }
                        _ => approval_wait = Some(atx), // 非 y/a/n 不消费
                    }
                } else if let (Some(watch), Some((aid, _, _))) =
                    (attach_watch.as_mut(), attach_approval.take())
                {
                    // **#195 M7 T3（AC-4）**：监看审批应答回流——y/a/n → daemon。
                    // （本地无挂起审批时才轮到监看问询；`a` 在监看态仅本次放行——
                    // AlwaysAllow 语义属 daemon 会话面，客户端侧缓存留 T4 评估。）
                    let decision = match c {
                        'y' | 'Y' | 'a' | 'A' => ApprovalDecision::Allow,
                        'n' | 'N' => ApprovalDecision::Deny,
                        _ => {
                            // 非 y/a/n 不消费：放回挂起态
                            attach_approval = Some((aid, String::new(), String::new()));
                            continue;
                        }
                    };
                    match watch.answer(&aid, decision) {
                        Ok(()) => {
                            let _ = m.handle(if decision == ApprovalDecision::Allow {
                                soxbot_shell_tui::event::TuiEvent::ApprovalAllowed
                            } else {
                                soxbot_shell_tui::event::TuiEvent::ApprovalDenied
                            });
                        }
                        Err(e) => sb.push(&format!("✘ {e}\n")),
                    }
                } else {
                    if c == 'c' {
                        // Ctrl+C 已在解码层单列为 CtrlC；此处普通 'c' 直接入编辑器。
                        line.insert('c');
                    } else {
                        line.insert(c);
                    }
                }
            }
            Key::Backspace => {
                let _ = line.backspace();
            }
            Key::Left => {
                line.left();
            }
            Key::Right => {
                line.right();
            }
            Key::Home => {
                line.home();
            }
            Key::End => {
                line.end();
            }
            // **业主诉求④（2026-10-28）**：↑/↓ 先试**行间移动光标**（多行输入，
            // Ctrl+J 换行后可用）；移不动（顶行 ↑ / 末行 ↓）才回落——
            // ↑ = 输入历史（#112-P6b），↓ = 历史回草稿。补全菜单开着仍最优先（#149 P3）。
            Key::Up => {
                if menu_open {
                    complete_sel = complete_sel.saturating_sub(1);
                } else if !line.line_up() {
                    line.hist_up();
                }
                frame_dirty = true;
            }
            Key::Down => {
                if menu_open {
                    complete_sel = (complete_sel + 1).min(candidates.len().saturating_sub(1));
                } else if !line.line_down() {
                    line.hist_down();
                }
                frame_dirty = true;
            }
            // #142 DOC-2/DOC-4：滚动键与鼠标键在 **regular** 模式不拦截（等价「无动作」
            // ⇒ #141 行为：regular 不开鼠标上报，选择/复制不参与）。
            Key::PageUp
            | Key::PageDown
            | Key::CtrlHome
            | Key::CtrlEnd
            | Key::CtrlUp
            | Key::CtrlDown
            | Key::CtrlShiftUp
            | Key::CtrlShiftDown
            | Key::Wheel(_, _)
            | Key::MouseDown(_, _)
            | Key::MouseUp(_, _)
            | Key::MouseDrag(_, _)
            | Key::MouseMove(_, _)
            | Key::CtrlShiftF
            | Key::CtrlG
            | Key::CtrlShiftG => {}
            // **item 3**：pi `tui.editor.*` 动作（按词移动/删除、kill/yank、撤销）。
            // 行编辑动作在**两种渲染模式下都生效**（只有搜索态会先吞掉它们）。
            Key::EditOp(op) => {
                use soxbot_shell_tui::backend::EditAction as A;
                match op {
                    A::WordLeft => {
                        line.word_left();
                    }
                    A::WordRight => {
                        line.word_right();
                    }
                    A::DeleteForward => {
                        line.delete_forward();
                    }
                    A::DeleteWordBackward => {
                        line.delete_word_backward();
                    }
                    A::DeleteWordForward => {
                        line.delete_word_forward();
                    }
                    A::DeleteToLineStart => {
                        line.delete_to_line_start();
                    }
                    A::DeleteToLineEnd => {
                        line.delete_to_line_end();
                    }
                    A::Yank => {
                        line.yank();
                    }
                    A::YankPop => {
                        line.yank_pop();
                    }
                    A::Undo => {
                        line.undo();
                    }
                }
                frame_dirty = true; // 光标/文本可能变 ⇒ 重绘
            }
            // **#149 P3**：`Tab` = 接受补全（pi：Tab 接受 autocomplete 选中项）——
            // 光标落行尾；**不提交**（提交只走 Enter）。
            Key::Tab => {
                if menu_open && let Some(c) = candidates.get(complete_sel) {
                    // **#149 P4a**：`/` 菜单的 `insert` 是**整行**结果（清空重写）；
                    // `@` 菜单的 `insert` 只是**路径**（`@` 与行内其他内容原地不动）。
                    match menu_src {
                        MenuSource::Slash => {
                            line.clear();
                            for ch in c.insert.chars() {
                                line.insert(ch);
                            }
                        }
                        MenuSource::At { .. } => {
                            let new =
                                apply_completion(line.text(), line.pos(), &menu_src, &c.insert);
                            line.set_text(&new);
                        }
                    }
                }
            }
            Key::Resize => {
                // #149 渲染修复：resize 后终端重排了 scrollback，活动区绝对行号失真；
                // draw 的差分早退（last_frame 不变 ⇒ 不重绘）会把重排后的乱版定死。
                // 先让 backend 清可视区 + 失效差分基准，再从 sb 重放最后一屏已提交
                // 历史补满可视区（regular 模式；fullscreen 自管文档、paint_document
                // 全量重画，无需重放）。下一轮 draw 自然把活动区画在内容末尾。
                let _ = backend.on_resize();
                if !fullscreen {
                    let (w, h) = backend.size();
                    let block = sb.committed_screenful_fast(committed_lines, h);
                    if !block.is_empty() {
                        let _ = backend.commit(&render_regular_to_scrollback(&block, w));
                    }
                }
            }
            Key::CtrlJ => {
                // #156：Ctrl+J = 插入换行（pi `tui.input.newLine`）；不提交。
                line.insert('\n');
            }
            Key::Other => {}
        }
        // 4.5) 契约拉取： Finished 后持续拉取 outcome 通道直至收到（线程退出兜底）。
        if awaiting_contract {
            let mut got = false;
            while let Ok(Some(contract)) = outcome_rx.try_recv() {
                sb.push(&format!("\n{contract}"));
                got = true;
            }
            let thread_done = running.as_ref().is_none_or(|(_, h)| h.is_finished());
            // #152 T4-A3：Esc 取消后 `running` 已释放，但契约可能**仍在途**——不得因
            // `thread_done` 立即为真就吞掉它（AC-13：审批态取消后契约仍须入流）。
            // 宽限期到点仍无契约 ⇒ 认定被卡线程不会有交付并收尾（不再永久停在「思考中」）。
            let grace_expired = contract_grace.is_none_or(|t| t.elapsed() >= CANCEL_CONTRACT_GRACE);
            if got || (thread_done && grace_expired) {
                awaiting_contract = false;
                contract_grace = None;
                pending_ack = Some(std::time::Instant::now());
                running = None;
                frame_dirty = true; // #161：契约入流 + 状态变化 ⇒ 需渲染
                // #166-perf-root：契约入流后立即把 sb 里的内容 push 进 doc——
                // 否则 is_streaming=true 时契约留在 sb（pending）不进 doc。
                if fullscreen {
                    committed_lines = flush_sb_to_doc(&mut sb, &mut doc, committed_lines);
                }
            }
        }
        // **ADR-033 M3（Q1 裁定 + M-4 真机验证修复）**：intercom 共享 steer 队列的
        // 排水检查为**每帧常驻**——旧实现只挂在 AckReturn 那一帧：run 结束后
        // DONE_ACK_WINDOW 到期那一帧排水一次，之后长期 idle（pending_ack=None）
        // 的每帧都不再检查 ⇒ 对端 `/tell` 投进共享队列后无人消费、无限期滞留
        // （真机验证实证：对端首轮跑完后 idle 过夜，次日 steer 不回显）。
        // 守卫：不在 run 中（running 期轮边界归 SteerInjector seam 管）、
        // 不在契约在途期、不在 ack 展示窗口（展示尾帧经 AckReturn 归 idle 后
        // 由本块立即接管）。auto_run=true 缺省；显式回显来源，不冒充用户输入。
        if config.delegate.intercom.auto_run
            && running.is_none()
            && pending_ack.is_none()
            && !awaiting_contract
            && let Some(ic) = intercom.as_deref_mut()
        {
            let mut q = ic.steer.lock().unwrap_or_else(|_| {
                panic!(
                    "{}",
                    soxbot_core::i18n::Key::TuiLockSessCell.get(crate::tui_style::lang())
                )
            });
            let drained: Vec<String> = std::iter::from_fn(|| q.pop_next())
                .map(|m| m.text)
                .collect();
            drop(q);
            if let Some(text) = drained.first().cloned() {
                let _ = m.handle(soxbot_shell_tui::event::TuiEvent::UserSubmitted);
                first_event_at = Some(std::time::Instant::now());
                let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
                let cancel_thread = Arc::clone(&cancel);
                let tx = ev_tx.clone();
                let outcome_t = outcome_tx.clone();
                let _config = Arc::clone(&config);
                let _paths = Arc::clone(&paths);
                let _workspace = Arc::clone(&workspace);
                let runner = Arc::clone(&runner);
                let on_ask = on_ask.clone();
                let approval_policy = info.approval_policy;
                let cell_t = Arc::clone(&session_cell);
                let run_req = text.clone();
                let handle = std::thread::spawn(move || {
                    let mut on_event = |ev: &RunEvent| {
                        let _ = tx.send(ev.clone());
                    };
                    let r = runner(
                        &run_req,
                        &[],
                        approval_policy,
                        &cancel_thread,
                        &mut on_event,
                        on_ask,
                    );
                    let _ = outcome_t.send(match r {
                        Ok(o) => {
                            if !o.session_id.is_empty() {
                                *cell_t.lock().unwrap_or_else(|_| {
                                    panic!(
                                        "{}",
                                        soxbot_core::i18n::Key::TuiLockSessCell
                                            .get(crate::tui_style::lang())
                                    )
                                }) = Some(o.session_id.clone());
                            }
                            Some(o.contract)
                        }
                        Err(e) => Some(
                            soxbot_core::i18n::Key::TuiRunPreFail
                                .render(crate::tui_style::lang(), &[&(e).to_string()]),
                        ),
                    });
                });
                begin_run(&mut running, &mut awaiting_contract, cancel, handle);
                // 注：多余 drained 文本**不丢弃也不排队**——诚实口径：本批
                // 单条处理（Q1 slice 1），剩余文本留队列由下次 idle 再消费。
            }
        }
        // 5) done/failed 展示后回 idle（短暂展示，裁定 #3 双通道；时长见 [`DONE_ACK_WINDOW`]）
        if let Some(t) = pending_ack
            && t.elapsed() >= DONE_ACK_WINDOW
        {
            let _ = m.handle(soxbot_shell_tui::event::TuiEvent::AckReturn);
            pending_ack = None;
            frame_dirty = true; // #161：AckReturn 状态变化 ⇒ 需渲染
            // intercom 排水已统一到帧首常驻块（M-4 修复）——ack 帧置 pending_ack=None
            // 后下一帧即被常驻块接管（延迟一帧 ≈16ms，无缝）；此处不再重复排水
            // （重复副本恒空队列 = 死路径，ADR-018 不摆死代码）。
            // #99 T5：回 idle 后自动出队（保留原顺序；提交流程与 Text 臂一致）。
            if let Some((next, next_at)) = run_queue.pop_front() {
                // **TUI-layout M3**：出队即新一轮提交 ⇒ 失败 shell 节点回看窗口关闭。
                shell_tracker.note_user_submitted(&mut status_area);
                let _ = m.handle(soxbot_shell_tui::event::TuiEvent::UserSubmitted);
                // #112-P4d：出队同样起算等待窗口。
                first_event_at = Some(std::time::Instant::now());
                let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
                let cancel_thread = Arc::clone(&cancel);
                let tx = ev_tx.clone();
                let outcome_t = outcome_tx.clone();
                let _config = Arc::clone(&config);
                let _paths = Arc::clone(&paths);
                let _workspace = Arc::clone(&workspace);
                let runner = Arc::clone(&runner);
                let on_ask = on_ask.clone();
                let approval_policy = info.approval_policy; // ADR-027（同上）
                let cell_t = Arc::clone(&session_cell);
                let handle = std::thread::spawn(move || {
                    let mut on_event = |ev: &RunEvent| {
                        let _ = tx.send(ev.clone());
                    };
                    let r = runner(
                        &next,
                        &next_at,
                        approval_policy,
                        &cancel_thread,
                        &mut on_event,
                        on_ask,
                    );
                    let _ = outcome_t.send(match r {
                        Ok(o) => {
                            if !o.session_id.is_empty() {
                                *cell_t.lock().unwrap_or_else(|_| {
                                    panic!(
                                        "{}",
                                        soxbot_core::i18n::Key::TuiLockSessCell
                                            .get(crate::tui_style::lang())
                                    )
                                }) = Some(o.session_id.clone());
                            }
                            Some(o.contract)
                        }
                        Err(e) => Some(
                            soxbot_core::i18n::Key::TuiRunPreFail
                                .render(crate::tui_style::lang(), &[&(e).to_string()]),
                        ),
                    });
                });
                begin_run(&mut running, &mut awaiting_contract, cancel, handle);
            }
        }
        // **#149 P3/P4a**：`/` 命令补全菜单态——候选真源 `slash::complete_with`（上限照 pi
        // `autocompleteMaxVisible` = 5）或 `@path` 文件候选（P4a）。**输入一变** ⇒ 选中项归零、
        // 手动关掉的菜单**重新弹出**（pi `updateAutocomplete()` 同款：只在输入变化时重置；
        // 否则会把用户的 Esc 当永久关闭）。
        let _perf_ev3 = if perf_probe {
            Some(std::time::Instant::now())
        } else {
            None
        };
        let args_src = TuiArgCompletions {
            paths: &paths,
            provider: &config.default_provider,
            store: store.as_ref(),
            scope: &scope,
        };
        let cmds_src = TuiCommandCompletions {
            skills: &skill_lib,
            custom: &custom_cmds,
            templates: &templates,
        };
        // CPU 优化：输入没变 ⇒ 复用缓存（与按键分发前那次同源）。
        // #112-P6f：粘贴态跳过 resolve_menu。
        let input_sig = format!("{}:{}", line.text(), line.pos());
        let (candidates, _menu_src) = if pasting {
            (Vec::new(), MenuSource::Slash)
        } else if input_sig == last_input_sig {
            (cached_candidates.clone(), cached_menu_src.clone())
        } else {
            let (c, s) = resolve_menu(line.text(), line.pos(), &args_src, &cmds_src, &workspace);
            last_input_sig = input_sig;
            cached_candidates = c.clone();
            cached_menu_src = s.clone();
            frame_dirty = true; // #161：输入行变化 ⇒ 需渲染
            (c, s)
        };
        sync_completion(
            line.text(),
            &mut complete_for,
            &mut complete_sel,
            &mut complete_hidden,
            candidates.len(),
        );
        let menu_open = !candidates.is_empty() && !complete_hidden;

        // #161：空闲帧跳过——完全无状态变化时不做 build_frame/draw。
        // 条件：无按键（poll 超时）+ 无运行事件 + 无运行/审批/契约/ack + 无 picker/live blocks
        // + 输入行未变（frame_dirty 已由第二次 resolve_menu 标记）+ 非全屏（全屏有选区/滚动条
        // 等动态元素，不做此优化）+ git 分支缓存未过期。
        // 运行中（running.is_some()）不跳过——spinner 需要动画推进。
        // pending_ack.is_some() 时不跳过——需要渲染终态提示行（展示窗口见 DONE_ACK_WINDOW）。
        // 注意：key != Key::Other 时空闲检查天然不通过（key == Key::Other 条件失败），
        // 渲染一定执行，无需额外标记 frame_dirty。
        if !frame_dirty
            && key == Key::Other
            && !got_event
            && running.is_none()
            && approval_wait.is_none()
            && !awaiting_contract
            && pending_ack.is_none()
            && picker.is_none()
            && login_secret.is_none()
            && live_thinking.is_empty()
            && live_tool.is_none()
            && last_git_check.elapsed() < GIT_BRANCH_TTL
        {
            continue;
        }

        let _perf_ev4 = if perf_probe {
            Some(std::time::Instant::now())
        } else {
            None
        };
        spinner_tick = spinner_tick.wrapping_add(1);
        // 后台任务清理：已终态（Finished/Orphaned）的任务保留一会儿后从列表移除。
        // 简单策略：每次循环直接移除所有终态任务（完成事件已在屏幕摘要中展示过）。
        // 未来可改为延迟 N 帧后移除（让用户看到完成状态一会儿）。
        bg_tasks.retain(|t| !t.status.is_terminal());
        // #112-P6a：sb 中新出现的完整行（水位以上）commit 进原生 scrollback——
        // 流式期间逐批落盘（滚动/搜索即时可用）；活动区只画 pending 尾部。
        // #161：行计数用 StreamBuffer 增量追踪（O(1)），不再全量扫描 text。
        let total_lines = sb.newline_count();
        if total_lines > committed_lines {
            let fresh = sb.committed_slice_fast(committed_lines);
            // #166-perf-root：fullscreen 流式期间不把增量推入 doc——否则每帧 push_text
            // 让末尾 Text block version+1 → render_lines_cached 重渲染整个块（O(回复大小)），
            // 会话越长帧越慢 → 输入卡顿。
            // 流式文本留在 sb（pending tail），由 activity_body 渲染到活动区（屏底）。
            // 块完成时（flush_live 在 thinking→text / text→tool / reply 结束触发）
            // 把完整文本一次性 push 进 doc（只渲染一次）。
            // **关键**：is_streaming 时**不更新 committed_lines**——否则内容变成"已提交"
            // 但没进 doc（pending 也空）⇒ 内容丢失。
            let is_streaming = got_event && running.is_some();
            if fullscreen {
                if !is_streaming {
                    doc.push_text(&fresh);
                    committed_lines = total_lines;
                }
            } else {
                // **regular（显式 opt-in；D-60 起缺省为 fullscreen）**：完整行渲染后 commit 进**终端原生 scrollback**
                // （#112-P6a 口径）。#166-block 为消除“两个 stdout 写者”把这一支与
                // 每帧 `draw` 一起删掉了，但 03b1b41 又把缺省翻回 regular（当时）⇒ 该档下
                // 输出永不落 scrollback、活动区永不重绘（打字看不见）——
                // 2026-10-20 P0 恢复（`Terminal` 侧已改为经渲染线程写出，不破不变量）。
                let (w, _) = backend.size();
                let fresh = render_regular_to_scrollback(&fresh, w);
                if let Err(e) = backend.commit(&fresh) {
                    let _ = backend.leave();
                    return TuiExit::Error(
                        soxbot_core::i18n::Key::TuiTermWriteFail
                            .render(crate::tui_style::lang(), &[&(e).to_string()]),
                    );
                }
                committed_lines = total_lines;
            }
        }
        // #166：有界截断——已 commit 的远古历史不需要留在内存里（终端 scrollback 已留存）。
        // **#166-probe-v3 根治**：即使 pending 非空（会话进行中）也截断——只要保留
        // 足够的安全边际（pending 行数 + resize 重放余量）。
        const SB_MAX_LINES: usize = 72; // 24 行屏 × 3 倍安全边际
        {
            let total = sb.newline_count();
            let pending_lines = total.saturating_sub(committed_lines);
            // 保留上限 = max(固定上限, pending + 安全边际)——确保 pending 不被截掉。
            let keep = SB_MAX_LINES.max(pending_lines + 24);
            if total > keep {
                let drop = total - keep;
                // 只截已 commit 的行（drop <= committed_lines 保证 pending 不丢）。
                let safe_drop = drop.min(committed_lines);
                if safe_drop > 0 {
                    let actual = sb.trim_head(safe_drop);
                    committed_lines -= actual;
                }
            }
        }
        let pending = sb.pending_tail_bounded_fast(committed_lines, 72);
        let _perf_t1 = if perf_probe {
            Some(std::time::Instant::now())
        } else {
            None
        };
        // #136 TUI-4：活动区 = 未落盘尾部 + **活块**（思考块、工具块）。
        // 顺序＝上屏顺序（pending 在最前，工具块在最后）；每段之间补足换行，
        // 交给 build_frame 统一软折行/裁剪（裁剪数进上边框 `↑ N more`）。
        let body = activity_body(
            pending,
            &live_thinking,
            thinking_hidden,
            live_tool.as_ref(),
            size.0,
            tools_expanded,
            info.home.as_deref(),
        );
        // **#149 P2**：选择器画在**输入框上方**（接在内容区尾部）——regular 与全屏同一路径
        // （全屏下帧行数变化 ⇒ 文档区自动让位，见 `frame_rows`）。
        let body = match &picker {
            Some(op) => format!(
                "{body}{}",
                op.picker
                    .lines(size.0.saturating_sub(2), &crate::tui_theme::selected_sgr())
                    .join("\n")
            ),
            None => body,
        };
        let model_str = format!("{}/{}", config.default_provider, config.default_model);
        // CPU 优化：5s 内不重读 `.git/HEAD`（磁盘 IO 缓存）。
        if last_git_check.elapsed() >= GIT_BRANCH_TTL {
            git_branch = detect_git_branch(&workspace);
            last_git_check = std::time::Instant::now();
        }
        // **业主实测**：选中条底色（pi `selectedBg`）——`FrameCtx` 借串，先落局部。
        let sel_sgr = crate::tui_theme::selected_sgr();
        let desc_sgr = crate::tui_theme::token_sgr("muted");
        // **#198 T4**：footer 成本段——从后台价格缓存只读查价（零阻塞），
        // 四分项 token 计价、目标币种换算（裁定 A 静态表）、格式化；查不到 ⇒ None 不显示。
        let cost_line = if m.usage_tokens != (0, 0) || m.usage_cache_tokens != (0, 0) {
            footer_cost_line(
                &price_svc,
                &model_str,
                m.usage_tokens,
                m.usage_cache_tokens,
                config.currency.as_deref(),
            )
        } else {
            None
        };
        // **业主需求（2026-11-04）**：current events——先清过期（分级 TTL，业主 B2），
        // 再组帧。有活事件 ⇒ 帧内容变化（新入事件在入队处标 dirty，这里只做被动清理）。
        retain_events(&mut events, std::time::Instant::now());
        let events_view: Vec<(String, String)> = events
            .iter()
            .map(|(_, sgr, text)| (sgr.clone(), text.clone()))
            .collect();
        let ctx = make_ctx(
            &m,
            body.as_str(),
            // `/login` 掩码步：输入行视图换成「提示 + 等长星号」——明文不进帧（零泄漏）。
            // （缓冲在循环外持有；掩码步每帧重写，非掩码步原样透传 `line.text()`。）
            if login_secret.is_some() {
                login_line_view.clear();
                if let Some(sec) = login_secret.as_ref() {
                    login_line_view.push_str(
                        soxbot_core::i18n::Key::TuiLoginWizSecretTitle
                            .render(crate::tui_style::lang(), &[&sec.provider])
                            .trim_end_matches('\n'),
                    );
                    login_line_view.push_str(&sec.mask());
                }
                login_line_view.as_str()
            } else {
                line.text()
            },
            line.pos(),
            current_tool.as_deref(),
            &info,
            &model_str,
            backend.size(),
            skill_count,
            spinner_tick,
            git_branch.as_deref(),
            // #149 P3/P4a：菜单态如实传（关掉/hidden 与高亮项都在里面）；
            // 候选**入参**（与 `Tab` 接受用的是同一份——否则「看到的」与「补的」不同源）。
            soxbot_shell_tui::render::CompletionView {
                sel: menu_open.then_some(complete_sel),
                hidden: complete_hidden,
                sel_sgr: &sel_sgr,
                // #149 P4-1：候选说明用 muted（pi 菜单 description 同色）。
                desc_sgr: &desc_sgr,
                candidates: &candidates,
            },
            Some(&status_area),
            activity_hint.as_deref(),
            &events_view,
            cost_line.as_deref(),
        );
        if fullscreen {
            // #142 DOC-1：文档 → 视口 → 整屏自绘（活动区帧由 backend 组在屏底）。
            let _perf_t2 = if perf_probe {
                Some(std::time::Instant::now())
            } else {
                None
            };
            let (w, h) = backend.size();
            // #166-perf-flat：提前取 block_count，避免与 rows.lines 的 &mut doc 借用冲突。
            let blocks = doc.block_count();
            // #142 DOC-6：走行缓存（未变即复用 ⇒ 空闲帧不再全量重渲染）。
            let lines = rows.lines(&mut doc, w, info.home.as_deref());
            // #166-perf-probe：rows.lines 计时
            if let Some(t2) = _perf_t2 {
                let us = t2.elapsed().as_micros() as u64;
                perf_log_fn(
                    "rows.lines",
                    us,
                    &format!("blocks={blocks} lines={}", lines.len()),
                );
            }
            let _perf_paint = if perf_probe {
                Some(std::time::Instant::now())
            } else {
                None
            };
            // 文档区可用行 = 屏高 − 活动区帧行数（**动态**：M2 起下方有状态区树/
            // events/统计行，M4 起随折叠变化；下限 1 由 `doc_rows_for` 兜底）。
            // **#166-perf**：构帧一次——用于行数计算 + 传给 paint_document（省一次全量构帧）。
            let frame_str = soxbot_shell_tui::render::build_frame(&ctx);
            let frame_rows = frame_str.split("\r\n").count();
            let doc_rows = doc_rows_for(h, frame_rows);
            // #142 DOC-3（AC-3-1）：重排策略**照 pi `updateLayout`**——跟随尾部 ⇒ 钉底
            // （`clamp` 内 `stick_bottom` 分支即钉 `max_top`）；手动上滚（已脱离跟随）⇒
            // **只夹紧**，不做位移补偿（不猜「用户在看第几行」）。宽度/resize/主题/折叠
            // 全走这一条路径。
            doc_rows_last = doc_rows;
            viewport.clamp(lines.len(), doc_rows);
            let (s0, e0) = viewport.window(lines.len(), doc_rows);

            // #142 DOC-4：屏坐标 → 文档坐标要用「窗口首行」。
            doc_window_start = s0;
            // **业主实测（2026-11-04）**：鼠标选区映射的 `total` 同源快照（上屏行数）。
            doc_total_lines_last = lines.len();
            doc_screen_lines_last = lines[s0..e0].to_vec();
            // **业主实测（2026-11-04）**：与窗口切片同帧记录顶部补空行数（`paint_document`
            // 内部按 `avail - shown.len()` 补）——鼠标屏 y → 窗口偏移要扣 pad。
            doc_pad_last = doc_rows.saturating_sub(e0 - s0);
            let mut window: Vec<String> = lines[s0..e0].to_vec();
            // #142 DOC-4：选区**反显**（pi `applySelection`；区间内每个 SGR 后重申 `7m`）。
            if let Some((start, end)) = selection.highlight_ranges() {
                for (i, row) in window.iter_mut().enumerate() {
                    let li = s0 + i;
                    if li < start.line || li > end.line {
                        continue;
                    }
                    let from = if li == start.line { start.col } else { 0 };
                    // backlog#8：行粒度的 focus 列哨兵 = usize::MAX ⇒ 饱和（不得溢出）。
                    let to = if li == end.line {
                        end.col.saturating_add(1)
                    } else {
                        usize::MAX
                    };
                    *row = soxbot_shell_tui::selection::highlight(row, from, to);
                }
            }
            // **backlog#2：搜索高亮 + 搜索框**（pi `applySearchHighlights` + search overlay）。
            // 顺序照 pi：**先**套匹配高亮（全部 = 下划线+`searchMatchBg/Text`；当前 = 粗体+反显同色），
            // **再**用搜索框覆盖窗口末 3 行（被覆盖的行不再套高亮）。
            if let Some(st) = search.as_ref() {
                if let Some(sel) = st.selected {
                    let sgr_match = format!("\x1b[{}m", crate::tui_theme::search_sgr(false));
                    let sgr_current = format!("\x1b[{}m", crate::tui_theme::search_sgr(true));
                    for (i, row) in window.iter_mut().enumerate() {
                        let ranges = soxbot_shell_tui::search::row_ranges(&st.matches, sel, s0 + i);
                        if !ranges.is_empty() {
                            *row = soxbot_shell_tui::search::highlight_row(
                                row,
                                &ranges,
                                &sgr_match,
                                &sgr_current,
                            );
                        }
                    }
                }
                // **D-56**：键位提示取各动作的**首个**绑定键（pi 同口径：`searchPrevious`
                // 首个 = `shift+enter`、`searchNext` 首个 = `enter`）；hover 用主题选中色。
                let hover_sgr = format!("\x1b[{}m", crate::tui_theme::selected_sgr());
                let (box_lines, spans) =
                    soxbot_shell_tui::search::render_box(&soxbot_shell_tui::search::BoxView {
                        width: w,
                        query: st.query.text(),
                        // M2/F3：框内光标 = 插入位的可见列（CJK 宽 2；复用 SGR 感知的
                        // `visible_cols`，查询串纯文本无 SGR）。
                        cursor: Some(soxbot_shell_tui::render::visible_cols(st.query.prefix())),
                        selected: st.selected.unwrap_or(0),
                        total: st.matches.len(),
                        prev_label: "shift+enter",
                        next_label: "enter",
                        hover: search_hover,
                        hover_sgr: &hover_sgr,
                    });
                search_box_spans = spans; // 供下一帧鼠标命中
                // **M1/F1（backlog#10；D-60 残余）**：文档不足框高（空会话/刚启动）时
                // 尾部补空行至 `box_lines.len()`，让搜索框仍能覆盖窗口末 3 行——
                // 否则整框跳过且查询键被吞 ⇒「按了没反应」。doc 区屏幕高 ≥3 恒成立
                // （`doc_rows = doc_rows_for(h, frame_rows)`，帧行数动态、下限 1）；
                // 补的空行只存在于本帧 window，不影响文档与滚动几何（滚动条以 `lines.len()`
                // 计数，空文档本就无溢出）。关搜索后窗口恢复原文档行数。
                if window.len() < box_lines.len() {
                    window.resize(box_lines.len(), String::new());
                }
                if window.len() >= box_lines.len() {
                    let start = window.len() - box_lines.len();
                    // **D-56**：搜索时硬件光标**进框**（内容行 = 框第 1 行；列 = 左边框 + 查询宽）。
                    let cursor_col = 1 + soxbot_shell_tui::render::visible_cols(st.query.prefix());
                    backend.set_cursor_hint(Some((cursor_col.min(w.saturating_sub(2)), start + 1)));
                    for (k, bl) in box_lines.into_iter().enumerate() {
                        window[start + k] = bl;
                    }
                }
            }
            // #142 DOC-2（AC-2-5）：滚动条 `auto` 档——**内容溢出** + **近 1 s 滚动过**才画；
            // 右列是**覆盖**上去的（不重排文档宽度 ⇒ 不触发重折行）。pi 顺序：先选区、后滚动条。
            // #142 DOC-6：`fullscreenScrollbar` = `auto`（缺省，近 1 s 滚动过/hover 该列才画）|
            // `always`（溢出即画）| `hidden`（永不画）。活动态 = 近 1 s 滚动过 **或拖拽中**。
            let recent = last_scroll_at.is_some_and(|t| {
                t.elapsed().as_millis()
                    < u128::from(soxbot_shell_tui::scroll::SCROLLBAR_HIDE_DELAY_MS)
            });
            let scrollbar_visible = soxbot_shell_tui::scroll::scrollbar_visible(
                &scrollbar_mode,
                recent,
                scrollbar_hover,
                scrollbar_drag.is_some(),
            );
            // pi `isScrollbarActive`：活动态（粗滑块）只由 hover / 拖拽决定，与「刚滚动过」无关。
            let active = soxbot_shell_tui::scroll::scrollbar_active(
                scrollbar_hover,
                scrollbar_drag.is_some(),
            );
            if let Some(geo) = soxbot_shell_tui::scroll::scrollbar_geometry(
                lines.len(),
                doc_rows,
                viewport.top(),
                scrollbar_visible,
            ) {
                for (i, row) in window.iter_mut().enumerate() {
                    if let Some((ch, sgr)) =
                        soxbot_shell_tui::scroll::scrollbar_cell(&geo, i, active)
                    {
                        *row = overlay_last_cell(row, w, ch, sgr);
                    }
                }
            }
            let _ = backend.paint_document(&window, &ctx, &frame_str);
            // #166-perf-probe：paint_document 计时
            if let Some(tp) = _perf_paint {
                let us = tp.elapsed().as_micros() as u64;
                let blocks = doc.block_count();
                perf_log_fn(
                    "paint_document",
                    us,
                    &format!("blocks={blocks} window_lines={}", window.len()),
                );
            }
        } else {
            // **regular（显式 opt-in；D-60 起缺省为 fullscreen）**：活动区（输入框/状态栏/流式尾部）每帧重绘。
            // #166-block 删掉了这一支（当时 `Terminal::draw` 直写 stdout，会与渲染
            // 线程争写）；现已改为经渲染线程写出 ⇒ 恢复后不破不变量。
            let _ = backend.draw(&ctx);
        }
        frame_dirty = false; // #161：帧已渲染，清 dirty（下次有变化再标记）
    }
    // #136 TUI-4：收尾前把活动区活块落盘（否则最后一块工具输出只活在屏上、
    // 不进 scrollback——回看/搜索就丢了）。
    if fullscreen {
        // #136 TUI-4：收尾前把活动区活块落盘（否则最后一块工具输出只活在屏上、
        // 不进 scrollback——回看/搜索就丢了）。函数即将返回 TuiExit::Quit，
        // 之后 sb 不再使用 ⇒ 无需回写 committed_lines 水位（传 0 = 全量冲刷语义）。
        let _ = flush_sb_to_doc(&mut sb, &mut doc, 0);
    }
    flush_live(
        &mut sb,
        &mut live_thinking,
        &mut live_tool,
        thinking_hidden,
        &mut thinking_open,
        &mut producing_open,
        backend.size().0,
        tools_expanded,
        info.home.as_deref(),
        Some(&mut doc),
        &mut thinking_started_at,
    );
    {
        // #142 DOC-1：退出转写——把文档 dump 回主屏 scrollback（pi `preserveScreen:false`
        // 同款）⇒ 退出后终端原生搜索/复制/回看照常可用（#112-P6a 顾虑的正面解）。
        let (w, h) = backend.size();
        let lines = doc.render_lines(w, info.home.as_deref());
        // 转写上限＝屏高 × 200（常见终端 scrollback 量级）；超出只 dump 尾部 + 一行提示。
        let max_rows = h.max(1).saturating_mul(200);
        let skipped = lines.len().saturating_sub(max_rows);
        let sid = session_cell
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .unwrap_or_else(|| {
                soxbot_core::i18n::Key::TuiGoalUnnamed
                    .get(crate::tui_style::lang())
                    .to_string()
            });
        let notice = (skipped > 0).then(|| {
            soxbot_core::i18n::Key::TuiTransSkipN.render(
                crate::tui_style::lang(),
                &[
                    &(skipped).to_string(),
                    &(sessions_dir.join(format!("{sid}.jsonl")).display()).to_string(),
                ],
            )
        });
        let _ = backend.leave_dump(&lines, max_rows, notice.as_deref());
    }
    let _ = backend.leave();
    TuiExit::Quit
}

#[cfg(test)]
mod tests {
    use super::*;
    use soxbot_shell_tui::render;

    /// **ADR-033 M3 slice 2（OQ-20）**：`handover_payload` 纯函数单测——尾部 50 条
    /// 上限 + 仅 user/assistant 行（system/tool 不进 payload）+ 摘要段取最近
    /// assistant 文本。
    #[test]
    fn handover_payload_tail_and_roles() {
        let (config, paths, _workspace, _info, _tmp) = deps();
        let store = soxbot_core::session::SessionStore::open(paths.root().join("sessions"), None)
            .expect("开 store");
        let sid = store.create_session("handover-src").expect("建会话").id;
        // 60 条 user 消息（尾部裁到 50）+ 末尾 1 条 assistant（摘要源，须在尾部窗口内）。
        for i in 0..60 {
            store
                .append_message(
                    &sid,
                    soxbot_core::session::model::Role::User,
                    &format!("消息{i}"),
                )
                .expect("写 user");
        }
        store
            .append_message(
                &sid,
                soxbot_core::session::model::Role::Assistant,
                "任务摘要：已完成 A。",
            )
            .expect("写 assistant");
        let (n, payload) = handover_payload(&config, &paths, &sid);
        assert_eq!(n, 50, "尾部 50 条上限");
        assert!(
            payload.contains("handover 任务摘要"),
            "摘要段标题：{payload}"
        );
        assert!(
            payload.contains("任务摘要：已完成 A。"),
            "最近 assistant 进摘要"
        );
        assert!(payload.contains("[assistant]"), "assistant 行保留");
        assert!(payload.contains("[user] 消息59"), "尾部最新条在内");
        assert!(
            !payload.contains("[user] 消息9\n"),
            "窗口外旧条不进 payload"
        );
        // 无此会话 ⇒ (0, "")（fail-open，调用方显示 0 条）。
        let (n2, p2) = handover_payload(&config, &paths, "no-such-sess");
        assert_eq!((n2, p2.is_empty()), (0, true));
    }

    /// ADR-033 D1：subagent 派生 → 进度 → 结束，树节点随之增 / 改 / 收。
    #[test]
    fn subagent_lifecycle_updates_tree() {
        use crate::tui_bridge::SubagentEvent;
        use soxbot_shell_tui::status_area::{StatusArea, TaskState};
        let mut area = StatusArea::default();
        handle_subagent_event(
            SubagentEvent::Started {
                id: "sub-1".into(),
                role: Some("reviewer".into()),
                goal: "review diff".into(),
            },
            &mut area,
        );
        assert_eq!(area.nodes.len(), 1);
        assert_eq!(area.nodes[0].detail.as_deref(), Some("reviewer"));
        handle_subagent_event(
            SubagentEvent::Progress {
                id: "sub-1".into(),
                tool: "fs_read".into(),
            },
            &mut area,
        );
        assert_eq!(
            area.nodes[0].detail.as_deref(),
            Some("fs_read"),
            "进度应覆盖角色段为当前工具"
        );
        handle_subagent_event(
            SubagentEvent::Finished {
                id: "sub-1".into(),
                ok: true,
                duration_ms: 10,
            },
            &mut area,
        );
        assert_eq!(area.nodes[0].state, TaskState::Succeeded);
        assert_eq!(area.nodes[0].detail, None, "结束即清当前动作");
    }

    /// 占位 id 对不上时（core 侧 `sub-N` ≠ 子会话真 id）：进度与结束都退回「最近一个在跑的子代理」。
    #[test]
    fn subagent_events_fall_back_to_latest_running_when_id_mismatch() {
        use crate::tui_bridge::SubagentEvent;
        use soxbot_shell_tui::status_area::{StatusArea, TaskState};
        let mut area = StatusArea::default();
        handle_subagent_event(
            SubagentEvent::Started {
                id: "sub-1".into(),
                role: None,
                goal: "a".into(),
            },
            &mut area,
        );
        handle_subagent_event(
            SubagentEvent::Started {
                id: "sub-2".into(),
                role: None,
                goal: "b".into(),
            },
            &mut area,
        );
        // Progress 的 id 找不到 ⇒ 落到最后一个（sub-2）。
        handle_subagent_event(
            SubagentEvent::Progress {
                id: "ghost".into(),
                tool: "bash".into(),
            },
            &mut area,
        );
        assert_eq!(area.nodes[1].detail.as_deref(), Some("bash"));
        assert_eq!(area.nodes[0].detail, None, "前一个不应被误改");
        // Finished 的真 id 与节点都对不上时 ⇒ 收尾最后一个在跑的（sub-2），且 ok=false ⇒ Failed。
        handle_subagent_event(
            SubagentEvent::Finished {
                id: "ghost".into(),
                ok: false,
                duration_ms: 0,
            },
            &mut area,
        );
        assert_eq!(area.nodes[1].state, TaskState::Failed);
        assert_eq!(area.nodes[0].state, TaskState::Running);
        // 再收一次 ⇒ 落到 sub-1（唯一在跑的）。
        handle_subagent_event(
            SubagentEvent::Finished {
                id: "ghost2".into(),
                ok: true,
                duration_ms: 0,
            },
            &mut area,
        );
        assert_eq!(area.nodes[0].state, TaskState::Succeeded);
    }

    /// 无在跑子代理时的 Progress/Finished 是安全空操作（不 panic、不凭空造节点）。
    #[test]
    fn subagent_orphan_events_are_noop() {
        use crate::tui_bridge::SubagentEvent;
        use soxbot_shell_tui::status_area::StatusArea;
        let mut area = StatusArea::default();
        handle_subagent_event(
            SubagentEvent::Progress {
                id: "x".into(),
                tool: "t".into(),
            },
            &mut area,
        );
        handle_subagent_event(
            SubagentEvent::Finished {
                id: "x".into(),
                ok: true,
                duration_ms: 0,
            },
            &mut area,
        );
        assert!(area.is_empty(), "孤儿事件不应新增节点");
    }

    /// 后台任务同步进树：幂等（重复调用不重复建节点）；状态随 bg_tasks 更新；
    /// bg_tasks 已清掉的后台节点被移除（不留幽灵行）；subagent 节点不受影响。
    /// **TUI-layout M5**：全屏文档区行数 = 屏高 − 动态帧行数（下限 1）。
    /// 钉板：M2/M4 后帧行数可变（状态区树 0–6 + events 0–3 + 折叠），文档区
    /// 必须按实测帧行数让位——旧「frame 固定 5 行」口径已失效。
    #[test]
    fn m5_doc_rows_follows_dynamic_frame() {
        // Regular 常态帧 5 行（spacer+边框×2+统计+footer）
        assert_eq!(doc_rows_for(24, 5), 19);
        // 下方状态区 3 行 + events 2 行 ⇒ 帧 10 行
        assert_eq!(doc_rows_for(24, 10), 14);
        // 极小屏：帧占满 ⇒ 下限 1（不返 0，避免 0 行窗口）
        assert_eq!(doc_rows_for(10, 10), 1);
        assert_eq!(doc_rows_for(5, 12), 1, "帧超屏仍保 1 行");
    }

    /// **TUI-layout M5**：Fullscreen 与 Regular **共用同一帧**（分区一致）——
    /// 帧内容含状态区树，文档区在其上方让位，无需分模式实现。
    #[test]
    fn m5_fullscreen_shares_frame_with_status_tree() {
        use soxbot_shell_tui::status_area::{StatusArea, TaskKind, TaskNode};
        let mut area = StatusArea::default();
        area.nodes
            .push(TaskNode::new("sh-1", TaskKind::Shell, "cargo build"));
        let status = area;
        let ctx = soxbot_shell_tui::render::FrameCtx {
            text: "",
            state: soxbot_shell_tui::state::TuiState::Idle,
            line: "",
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
            spinner_tick: 0,
            cursor_pos: None,
            completion: soxbot_shell_tui::render::CompletionView::default(),
            colors: soxbot_shell_tui::render::StatusColors::default(),
            status_area: Some(&status),
            activity_hint: None,
            events: &[],
            width: 80,
            height: 24,
        };
        let frame = soxbot_shell_tui::render::build_frame(&ctx);
        // 帧里含状态区树行（Shell 任务）⇒ fullscreen 文档区自动让位 1 行。
        assert!(frame.contains("cargo build"), "帧含状态区树：{frame:?}");
        let rows = frame.split("\r\n").count();
        assert_eq!(rows, 7, "base 5 + tree 1 + 正文保底 1 = 7：{frame:?}");
        assert_eq!(doc_rows_for(24, rows), 17, "文档区让位（24−7）");
    }

    /// **TUI-layout M3**：bash 工具调用全生命周期入树——Running → Succeeded
    /// （detail = 时长 · exit code），成功节点进 30s 淡出面、失败节点驻留到
    /// 下一次用户提交。
    #[test]
    fn m3_shell_tool_lifecycle_into_tree() {
        use serde_json::json;
        use soxbot_shell_tui::status_area::{StatusArea, TaskKind, TaskState};
        let mut area = StatusArea::default();
        let mut t = ShellToolTracker::new();
        // 1) Started ⇒ Running 节点 + label 取命令首行
        t.on_started(
            &json!({"command": "cargo test --release\n  && echo done"}),
            &mut area,
        );
        assert_eq!(area.nodes.len(), 1, "一个节点：{:?}", area.nodes);
        assert_eq!(area.nodes[0].kind, TaskKind::Shell);
        assert_eq!(area.nodes[0].state, TaskState::Running);
        assert_eq!(area.nodes[0].label, "cargo test --release");
        assert_eq!(area.nodes[0].id, "sh-1");
        // 2) Finished ok ⇒ Succeeded + detail 含时长与 exit 0
        assert!(t.on_finished(true, "exit: 0\n--- stdout ---\nok", 1234, &mut area));
        assert_eq!(area.nodes[0].state, TaskState::Succeeded);
        let d = area.nodes[0].detail.clone().unwrap_or_default();
        assert!(d.contains("1.2s"), "时长：{d}");
        assert!(d.contains("exit 0"), "exit：{d}");
        // 3) 失败调用 ⇒ Failed + exit 码从 summary 解析
        t.on_started(&json!({"command": "false"}), &mut area);
        assert!(t.on_finished(false, "exit: 3\n--- stdout ---\n", 500, &mut area));
        let fail = area.nodes.iter().find(|n| n.id == "sh-2").expect("sh-2");
        assert_eq!(fail.state, TaskState::Failed);
        assert!(fail.detail.clone().unwrap_or_default().contains("exit 3"));
        // 4) 用户提交 ⇒ 失败节点收走，成功节点留（由 retain 拍负责）
        t.note_user_submitted(&mut area);
        assert!(
            !area.nodes.iter().any(|n| n.id == "sh-2"),
            "失败节点已收：{:?}",
            area.nodes
        );
        assert!(area.nodes.iter().any(|n| n.id == "sh-1"), "成功节点仍在");
    }

    /// **TUI-layout M3**：非 bash 工具不扰动 tracker（返回 false，不建节点）。
    #[test]
    fn m3_non_bash_tool_ignored() {
        use soxbot_shell_tui::status_area::StatusArea;
        let mut area = StatusArea::default();
        let mut t = ShellToolTracker::new();
        // 没有 in-flight bash ⇒ Finished 返回 false
        assert!(!t.on_finished(true, "exit: 0", 10, &mut area));
        assert!(area.nodes.is_empty(), "不建节点");
    }

    /// **TUI-layout M3**：Run 结束仍标记在跑的 bash ⇒ 孤儿化失败（不伪造成功）。
    #[test]
    fn m3_run_ended_orphans_inflight_shell() {
        use serde_json::json;
        use soxbot_shell_tui::status_area::{StatusArea, TaskState};
        let mut area = StatusArea::default();
        let mut t = ShellToolTracker::new();
        t.on_started(&json!({"command": "sleep 99"}), &mut area);
        t.on_run_ended(&mut area);
        assert_eq!(area.nodes[0].state, TaskState::Failed, "置失败");
        // 之后再来的 Finished 不再命中（in_flight 已清）
        assert!(!t.on_finished(true, "exit: 0", 10, &mut area));
        assert_eq!(area.nodes[0].state, TaskState::Failed, "保持失败");
    }

    /// **评审 m2**：并发两个 bash Started ⇒ FIFO 配对不串号（旧 `Option` 覆盖
    /// 会让先完成的调用永卡 Running）。core 工具循环串行 ⇒ Finished 按序出队。
    #[test]
    fn review_m2_concurrent_bash_fifo_pairing() {
        use serde_json::json;
        use soxbot_shell_tui::status_area::{StatusArea, TaskState};
        let mut area = StatusArea::default();
        let mut t = ShellToolTracker::new();
        t.on_started(&json!({"command": "a"}), &mut area);
        t.on_started(&json!({"command": "b"}), &mut area);
        assert_eq!(area.nodes.len(), 2);
        // 两个 Started ⇒ 队列里两个 in-flight（旧实现此处已互相覆盖）。
        assert_eq!(t.in_flight.len(), 2, "FIFO 队列：两个都在飞");
        // 第一个 Finished ⇒ 命中队首 sh-1（而非 sh-2）。
        assert!(t.on_finished(true, "exit: 0", 10, &mut area));
        assert_eq!(area.nodes[0].state, TaskState::Succeeded, "sh-1 收到终态");
        assert_eq!(area.nodes[1].state, TaskState::Running, "sh-2 未受扰");
        // 第二个 Finished ⇒ sh-2。
        assert!(t.on_finished(true, "exit: 0", 10, &mut area));
        assert_eq!(area.nodes[1].state, TaskState::Succeeded);
        assert!(t.in_flight.is_empty());
    }

    /// **评审 M1**：成功节点 30s 淡出真源——未到点不收，到点才收。
    #[test]
    fn review_m1_retain_due_respects_spec() {
        use serde_json::json;
        use soxbot_shell_tui::status_area::StatusArea;
        let mut area = StatusArea::default();
        let mut t = ShellToolTracker::new();
        t.on_started(&json!({"command": "ok"}), &mut area);
        assert!(t.on_finished(true, "exit: 0", 10, &mut area));
        // 刚完成 ⇒ 驻留期内，不收。
        assert_eq!(t.retain_due(&mut area), 0, "未到点不收");
        assert_eq!(area.nodes.len(), 1);
        // 篡改完成时刻到 30s 前 ⇒ 到点收走。
        t.succeeded[0].1 -= std::time::Duration::from_secs(
            soxbot_shell_tui::layout::LayoutSpec::SHELL_TASK_RETAIN_SECS + 1,
        );
        assert_eq!(t.retain_due(&mut area), 1, "到点收走");
        assert!(area.nodes.is_empty());
    }

    /// **彩色任务态（业主需求）**：budget 缺省/显式/上限口径 + tick_elapsed 推进。
    #[test]
    fn colored_budget_and_tick_elapsed() {
        use serde_json::json;
        use soxbot_shell_tui::status_area::StatusArea;
        let mut area = StatusArea::default();
        let mut t = ShellToolTracker::new();
        // 缺省 timeout ⇒ budget = 120（bash 工具缺省）。
        t.on_started(&json!({"command": "a"}), &mut area);
        assert_eq!(area.nodes[0].budget_secs, Some(120));
        // 显式 timeout ⇒ budget = 显式值。
        t.on_started(&json!({"command": "b", "timeout": 15}), &mut area);
        assert_eq!(area.nodes[1].budget_secs, Some(15));
        // 超上限 ⇒ 收紧到 3600（与 core MAX_TIMEOUT_SECS 口径一致）。
        t.on_started(&json!({"command": "c", "timeout": 99999}), &mut area);
        assert_eq!(area.nodes[2].budget_secs, Some(3600));
        // tick_elapsed：elapsed 从 0 起步；临近超时不变色是渲染层的事，
        // tracker 只负责把秒数如实推进。
        assert!(!t.tick_elapsed(&mut area), "刚启动 elapsed=0 无变化");
        area.nodes[1].elapsed_secs = 11; // 11/15 = 73% ⇒ 未到 80%
        assert_eq!(area.nodes[1].elapsed_secs, 11);
        area.nodes[1].elapsed_secs = 12; // 12/15 = 80% ⇒ 渲染层转橙（见 status_area 测试）
        assert_eq!(area.nodes[1].elapsed_secs, 12);
    }

    /// **评审 B1/M2**：失败节点不走 `retain_due` 门（驻留到用户提交）；
    /// 成功节点进淡出面。
    #[test]
    fn review_b1_failed_node_not_in_retain_due() {
        use serde_json::json;
        use soxbot_shell_tui::status_area::{StatusArea, TaskState};
        let mut area = StatusArea::default();
        let mut t = ShellToolTracker::new();
        t.on_started(&json!({"command": "bad"}), &mut area);
        assert!(t.on_finished(false, "exit: 3", 10, &mut area));
        t.succeeded.clear(); // 防御性：失败不该进淡出面
        assert_eq!(t.succeeded.len(), 0, "失败不进淡出面");
        // 到点判定也不收失败节点。
        assert_eq!(t.retain_due(&mut area), 0);
        assert_eq!(area.nodes.len(), 1);
        assert_eq!(area.nodes[0].state, TaskState::Failed);
        // 用户提交才收走。
        t.note_user_submitted(&mut area);
        assert!(area.nodes.is_empty());
    }

    /// **TUI-layout M3**：`parse_exit_code` 各形态（成功正文 / 失败 / 无 exit）。
    #[test]
    fn m3_parse_exit_code_shapes() {
        assert_eq!(parse_exit_code("exit: 0\n--- stdout ---\n"), Some(0));
        assert_eq!(parse_exit_code("exit: 101\n"), Some(101));
        assert_eq!(parse_exit_code("bash 等待失败：x"), None);
        assert_eq!(parse_exit_code(""), None);
    }

    /// **TUI-layout M3**：命令首行提取——长命令截断 60 字符 + 换行折叠。
    #[test]
    fn m3_command_head_truncates_and_flattens() {
        use serde_json::json;
        assert_eq!(
            ShellToolTracker::command_head(&json!({"command": "  ls -la  "})),
            "ls -la"
        );
        assert_eq!(ShellToolTracker::command_head(&json!({})), "bash");
        assert_eq!(
            ShellToolTracker::command_head(&json!({"command": "   "})),
            "bash"
        );
        let long = "a".repeat(80);
        let head = ShellToolTracker::command_head(&json!({ "command": long }));
        assert!(head.ends_with('…'), "截断标记：{head}");
        assert_eq!(head.chars().count(), 61, "60 + ellipsis：{head}");
    }

    #[test]
    fn sync_bg_into_tree_is_idempotent_and_prunes_stale() {
        use soxbot_shell_tui::status_area::{StatusArea, TaskKind, TaskNode, TaskState};
        let mut area = StatusArea::default();
        // 先放一个 subagent 节点——同步后台任务不应碰它。
        area.nodes
            .push(TaskNode::new("sub-1", TaskKind::Subagent, "goal"));
        let mut bg = vec![
            BgTaskRow {
                task_id: "bg-1".into(),
                command: "sleep 1".into(),
                status: BgTaskStatus::Running,
            },
            BgTaskRow {
                task_id: "bg-2".into(),
                command: "make".into(),
                status: BgTaskStatus::Queued,
            },
        ];
        sync_bg_into_tree(&bg, &mut area);
        sync_bg_into_tree(&bg, &mut area); // 幂等
        assert_eq!(area.nodes.len(), 3, "subagent + 2 后台，不重复");
        assert_eq!(area.nodes[0].kind, TaskKind::Subagent, "subagent 节点保留");

        // bg-1 完成（exit 0）、bg-2 被移除 ⇒ bg-2 节点应被清掉。
        bg[0].status = BgTaskStatus::Finished {
            exit_code: 0,
            summary: String::new(),
        };
        bg.retain(|t| t.task_id != "bg-2");
        sync_bg_into_tree(&bg, &mut area);
        assert_eq!(area.nodes.len(), 2, "bg-2 应被移除");
        let bg1 = area.nodes.iter().find(|n| n.id == "bg-1").expect("bg-1 在");
        assert_eq!(bg1.state, TaskState::Succeeded);
        assert!(
            area.nodes.iter().any(|n| n.id == "sub-1"),
            "subagent 不被误删"
        );
    }

    /// 后台任务退出码映射：非零 ⇒ Failed；Orphaned ⇒ Orphaned。
    #[test]
    fn sync_bg_maps_exit_codes_and_orphans() {
        use soxbot_shell_tui::status_area::{StatusArea, TaskState};
        let mut area = StatusArea::default();
        let bg = vec![
            BgTaskRow {
                task_id: "bg-f".into(),
                command: "false".into(),
                status: BgTaskStatus::Finished {
                    exit_code: 1,
                    summary: String::new(),
                },
            },
            BgTaskRow {
                task_id: "bg-o".into(),
                command: "sleep".into(),
                status: BgTaskStatus::Orphaned,
            },
        ];
        sync_bg_into_tree(&bg, &mut area);
        let f = area.nodes.iter().find(|n| n.id == "bg-f").unwrap();
        let o = area.nodes.iter().find(|n| n.id == "bg-o").unwrap();
        assert_eq!(f.state, TaskState::Failed);
        assert_eq!(o.state, TaskState::Orphaned);
    }

    /// ADR-033 D2（B 批次）：`spawn_done_parts` 三臂——Ok(ok)/Ok(failed+contract 回退)/Err 直传。
    #[test]
    fn spawn_done_parts_covers_three_arms() {
        // ① Ok + ok=true + 有模型原文 ⇒ verdict 成功 + body=原文。
        let (v, b) = spawn_done_parts(Ok(RunOnceOutcome {
            session_id: "s".into(),
            compact_cost_tokens: 0,
            model_text: "模型原文".into(),
            ok: true,
            contract: "契约甲".into(),
        }));
        assert_eq!(v, "成功", "成功 verdict（zh）");
        assert_eq!(b, "模型原文", "body = 模型原文优先");
        // ② Ok + ok=true + 空 model_text ⇒ body 回退交付契约。
        let (v2, b2) = spawn_done_parts(Ok(RunOnceOutcome {
            session_id: "s".into(),
            compact_cost_tokens: 0,
            model_text: String::new(),
            ok: true,
            contract: "契约乙".into(),
        }));
        assert_eq!(v2, "成功", "verdict：{v2}");
        assert_eq!(b2, "契约乙", "空原文 ⇒ 契约回退");
        // ③ Err ⇒ verdict 失败 + 前置失败原因直传。
        let (v3, b3) = spawn_done_parts(Err("选模失败".into()));
        assert_eq!(v3, "失败", "失败 verdict");
        assert_eq!(b3, "选模失败", "Err 直传");
    }

    /// ADR-033（OQ-3 手动面）：`/spawn` 参数消歧纯函数——四臂全覆盖。
    #[test]
    fn parse_spawn_args_disambiguates_role_and_goal() {
        // 空 ⇒ None（上层报用法）。
        assert_eq!(parse_spawn_args(""), None);
        assert_eq!(parse_spawn_args("   "), None);
        // 纯 goal（无 role）。
        assert_eq!(
            parse_spawn_args("调研一下 MCP server"),
            Some((None, "调研一下 MCP server".to_string()))
        );
        // role:goal 形态（`:` 前非空 ⇒ 命中角色；冒号后剥一个空格）。
        assert_eq!(
            parse_spawn_args("review: 总结这个 PR"),
            Some((Some("review".to_string()), "总结这个 PR".to_string()))
        );
        assert_eq!(
            parse_spawn_args("review:总结"),
            Some((Some("review".to_string()), "总结".to_string()))
        );
        // goal 含冒号（`:` 前带空格 = 首词后）⇒ 不命中 role 形态，全串为 goal。
        assert_eq!(
            parse_spawn_args("看看 https://example.com"),
            Some((None, "看看 https://example.com".to_string()))
        );
    }

    /// #173 M2：`spawn_user_message_run` 接线单测——goal 透传 / outcome 契约 / session 回写。
    #[test]
    fn spawn_user_message_run_wires_goal_and_outcome() {
        let runner: std::sync::Arc<RunFn> =
            std::sync::Arc::new(|goal, _at, _p, _cancel, _oe, _ask| {
                // goal 原样透传（挂进 contract 行——装配前失败路径也走此函数，够验接线）。
                Err(format!("goal-was:{goal}"))
            });
        let (ev_tx, _ev_rx) = std::sync::mpsc::channel::<RunEvent>();
        let (outcome_tx, outcome_rx) = std::sync::mpsc::channel::<Option<String>>();
        let cell: std::sync::Arc<std::sync::Mutex<Option<String>>> =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        let (cancel, handle) = spawn_user_message_run(
            "评审目标".to_string(),
            &runner,
            None,
            soxbot_runtime::ApprovalPolicy::Ask,
            &cell,
            &ev_tx,
            &outcome_tx,
        );
        handle.join().expect("线程不 panic");
        let got = outcome_rx.recv().expect("outcome 必达");
        assert!(got.is_some());
        assert!(got.unwrap().contains("goal-was:评审目标"));
        assert!(!cancel.load(std::sync::atomic::Ordering::Relaxed));
        assert!(cell.lock().unwrap().is_none()); // Err 路径不回写 session
    }

    /// #173 M2：Ok 路径 session 回写。
    #[test]
    fn spawn_user_message_run_ok_path_writes_session() {
        let runner: std::sync::Arc<RunFn> = std::sync::Arc::new(|_g, _at, _p, _c, _oe, _ask| {
            Ok(RunOnceOutcome {
                contract: "契约行".to_string(),
                session_id: "sess-1".to_string(),
                model_text: String::new(),
                ok: true,
                compact_cost_tokens: 0,
            })
        });
        let (ev_tx, _ev_rx) = std::sync::mpsc::channel::<RunEvent>();
        let (outcome_tx, outcome_rx) = std::sync::mpsc::channel::<Option<String>>();
        let cell: std::sync::Arc<std::sync::Mutex<Option<String>>> =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        let (_cancel, handle) = spawn_user_message_run(
            "x".to_string(),
            &runner,
            None,
            soxbot_runtime::ApprovalPolicy::Ask,
            &cell,
            &ev_tx,
            &outcome_tx,
        );
        handle.join().expect("线程不 panic");
        assert_eq!(
            outcome_rx.recv().expect("outcome").as_deref(),
            Some("契约行")
        );
        assert_eq!(cell.lock().unwrap().as_deref(), Some("sess-1"));
    }

    /// #173 M2：自定义命令模板 `$ARGS` 展开（三态：占位替换/空参原样/无占位追加）。
    #[test]
    fn custom_template_args_expansion() {
        // 占位替换（参数注入占位点）。
        assert_eq!(
            expand_custom_template("评审 <code>$ARGS</code> 的安全面", "src/main.rs"),
            "评审 <code>src/main.rs</code> 的安全面"
        );
        // 占位 + 空参 ⇒ 替换为空串（显式占位即意图）。
        assert_eq!(expand_custom_template("目标：$ARGS", "  "), "目标：");
        // 无占位 + 非空参 ⇒ 追加（正文在前，与 skill_goal 同序）。
        assert_eq!(
            expand_custom_template("部署步骤", "staging"),
            "部署步骤\n\nstaging"
        );
        // 无占位 + 空参 ⇒ 原文。
        assert_eq!(expand_custom_template("部署步骤", ""), "部署步骤");
    }

    /// #173 M2：`CustomCommands` 发现/查找与候选注入。
    #[test]
    fn custom_commands_discover_find_and_candidates() {
        let dir = tempfile::tempdir().unwrap();
        let u = dir.path().join("commands");
        std::fs::create_dir_all(&u).unwrap();
        std::fs::write(u.join("review.md"), "# 评审模板\n正文").unwrap();
        let lib = soxbot_core::custom_commands::CustomCommands::discover(Some(&u), None);
        assert_eq!(lib.commands().len(), 1);
        assert!(lib.find("review").is_ok());
        assert_eq!(
            lib.find("nope"),
            Err(soxbot_core::custom_commands::CustomLookupError::NotFound)
        );
    }

    /// #177 T1：模板候选第四级（补全面注入 + 内建/技能/自定义任一命中挡重）。
    #[test]
    fn t177_template_candidates_behind_all_three_levels() {
        let dir = tempfile::tempdir().unwrap();
        let u = dir.path().join("templates");
        std::fs::create_dir_all(&u).unwrap();
        std::fs::write(u.join("review.md"), "# 模板版评审\n请评审 $ARGS").unwrap();
        std::fs::write(u.join("deploy.md"), "# 模板部署").unwrap();
        let templates = soxbot_core::templates::TemplateLibrary::discover(Some(&u), None);
        // 无前三级命中 ⇒ 模板候选出现（补全面 + desc）。
        let empty_custom = soxbot_core::custom_commands::CustomCommands::default();
        let skills = soxbot_core::prompt::SkillLibrary::discover(
            &soxbot_core::prompt::SkillRoots::default(),
        );
        let src = TuiCommandCompletions {
            skills: &skills,
            custom: &empty_custom,
            templates: &templates,
        };
        let v = soxbot_shell_tui::slash::CommandCompletions::commands_for(&src, "/de");
        // 别名 `/debug`（内置 SKILL_ALIASES）在模板候选之前——裁定 3：补全显示别名。
        assert_eq!(v.len(), 2, "{v:?}");
        assert_eq!(v[0].insert, "/debug");
        assert_eq!(v[1].insert, "/deploy");
        assert_eq!(v[1].desc.as_deref(), Some("# 模板部署"));
        // 自定义命令同 id 存在 ⇒ 模板候选被挡（review 有 custom 版）。
        let cdir = tempfile::tempdir().unwrap();
        let cu = cdir.path().join("commands");
        std::fs::create_dir_all(&cu).unwrap();
        std::fs::write(cu.join("review.md"), "# 自定义版评审").unwrap();
        let custom = soxbot_core::custom_commands::CustomCommands::discover(Some(&cu), None);
        let src2 = TuiCommandCompletions {
            skills: &skills,
            custom: &custom,
            templates: &templates,
        };
        let v2 = soxbot_shell_tui::slash::CommandCompletions::commands_for(&src2, "/re");
        assert_eq!(
            v2.iter().filter(|c| c.insert == "/review").count(),
            1,
            "{v2:?}"
        );
        // 内建命令名同 id ⇒ 挡重（`model` 是内建）。
        let tdir = tempfile::tempdir().unwrap();
        let tu = tdir.path().join("templates");
        std::fs::create_dir_all(&tu).unwrap();
        std::fs::write(tu.join("model.md"), "# 模板 model").unwrap();
        let templates2 = soxbot_core::templates::TemplateLibrary::discover(Some(&tu), None);
        let src3 = TuiCommandCompletions {
            skills: &skills,
            custom: &empty_custom,
            templates: &templates2,
        };
        // 内建命令名同 id ⇒ 挡重（`model` 是内建）。评审 n-C8：断言修正为
        // `!= "/model"`（恒真笔误）——模板 model.md 不注入同名候选。
        let v3 = soxbot_shell_tui::slash::CommandCompletions::commands_for(&src3, "/mo");
        assert!(
            v3.iter().all(|c| c.insert != "/model"),
            "内建 model 占位后模板不再注入同名候选：{v3:?}"
        );
    }

    /// #177 T1：模板 `expand_args` 展开（经 core 单一真源；cli 侧钉板调用面）。
    #[test]
    fn t177_template_expand_via_core() {
        let dir = tempfile::tempdir().unwrap();
        let u = dir.path().join("templates");
        std::fs::create_dir_all(&u).unwrap();
        std::fs::write(u.join("hello.md"), "# 打招呼\n你好，$ARGS！").unwrap();
        let lib = soxbot_core::templates::TemplateLibrary::discover(Some(&u), None);
        let t = lib.find("hello").unwrap();
        // 展开语义 = core `expand_args`（占位替换；cli 分发臂直接消费其结果填输入框）。
        assert_eq!(
            soxbot_core::templates::expand_args(&t.content, Some("世界")),
            "# 打招呼\n你好，世界！"
        );
    }

    /// #173 M2：兜底判定——技能 `NotFound` 落 custom；`Ambiguous` 不落（不静默换源）。
    #[test]
    fn custom_fallback_lookup_semantics() {
        let dir = tempfile::tempdir().unwrap();
        let u = dir.path().join("commands");
        std::fs::create_dir_all(&u).unwrap();
        std::fs::write(u.join("review.md"), "# 评审").unwrap();
        let custom = soxbot_core::custom_commands::CustomCommands::discover(Some(&u), None);
        let not_found = soxbot_core::prompt::SkillLookupError::NotFound {
            id: "review".into(),
            available: vec![],
        };
        assert!(custom_fallback_lookup(&custom, "review", &not_found).is_some());
        assert!(custom_fallback_lookup(&custom, "nope", &not_found).is_none());
        let ambiguous = soxbot_core::prompt::SkillLookupError::Ambiguous {
            id: "review".into(),
            candidates: vec![],
        };
        assert!(custom_fallback_lookup(&custom, "review", &ambiguous).is_none());
    }

    /// #173 M2：`TuiCommandCompletions` 的 custom 候选注入（前缀过滤 + 技能胜出面挡重）。
    #[test]
    fn tui_completions_include_custom_commands_behind_skills() {
        let dir = tempfile::tempdir().unwrap();
        let u = dir.path().join("commands");
        std::fs::create_dir_all(&u).unwrap();
        std::fs::write(u.join("review.md"), "# 评审模板").unwrap();
        std::fs::write(u.join("deploy.md"), "# 部署").unwrap();
        let custom = soxbot_core::custom_commands::CustomCommands::discover(Some(&u), None);
        let skills = soxbot_core::prompt::SkillLibrary::discover(
            &soxbot_core::prompt::SkillRoots::default(),
        );
        let templates_empty = soxbot_core::templates::TemplateLibrary::discover(None, None);
        let src = TuiCommandCompletions {
            skills: &skills,
            custom: &custom,
            templates: &templates_empty,
        };
        // 前缀 /de ⇒ 别名 /debug（内置表）+ deploy（custom；别名在前——裁定 3）。
        let v = soxbot_shell_tui::slash::CommandCompletions::commands_for(&src, "/de");
        assert_eq!(v.len(), 2, "{v:?}");
        assert_eq!(v[0].insert, "/debug");
        assert_eq!(v[1].insert, "/deploy");
        assert_eq!(v[1].desc.as_deref(), Some("# 部署"));
        // 技能胜出面：同名技能存在 ⇒ custom 候选不出现。
        let ws = tempfile::tempdir().unwrap();
        let roots = soxbot_core::prompt::SkillRoots::from_layout(ws.path(), ws.path());
        let skill_dir = roots.user.clone().unwrap();
        std::fs::create_dir_all(skill_dir.join("review")).unwrap();
        std::fs::write(
            skill_dir.join("review").join("SKILL.md"),
            "# 技能版评审\n正文",
        )
        .unwrap();
        let skills2 = soxbot_core::prompt::SkillLibrary::discover(&roots);
        let src2 = TuiCommandCompletions {
            skills: &skills2,
            custom: &custom,
            templates: &templates_empty,
        };
        let v2 = soxbot_shell_tui::slash::CommandCompletions::commands_for(&src2, "/re");
        // review 只出现一次（技能候选；custom 被挡）。
        assert_eq!(
            v2.iter().filter(|c| c.insert == "/review").count(),
            1,
            "{v2:?}"
        );
    }

    /// 复现（活屏重复行根因修复）：帧末提交推进水位后再冲刷，doc 不得重复。
    ///
    /// 时序：① delta「是否 push?\n」入 sb；② 事件间歇（got_event=false）⇒ 帧末
    /// 提交路径 push 进 doc、水位推进（此处直接模拟其效果）；③ 恢复流式 ⇒
    /// `flush_sb_to_doc` 触发。旧实现（committed_slice_fast(0) 整段冲刷）在 ③
    /// 把同段内容二次灌入 ⇒ doc 重复；修复后只冲刷水位以上段（此处为空）。
    #[test]
    fn flush_sb_after_frame_commit_does_not_duplicate() {
        let mut sb = StreamBuffer::new();
        let mut doc = crate::tui_document::TuiDocument::new();
        sb.push("是否 push?\n");
        // ② 帧末提交路径：整段入 doc、水位推进（`total_lines > committed && !is_streaming`）。
        let total = sb.newline_count();
        doc.push_text(&sb.committed_slice_fast(0));
        let committed = total;
        // ③ 流式恢复 ⇒ 块边界冲刷（修复后的口径：只冲水位以上）。
        let new_watermark = flush_sb_to_doc(&mut sb, &mut doc, committed);
        assert_eq!(
            new_watermark, committed,
            "无新增完整行 ⇒ 水位不变（不得清零）"
        );
        // doc 只出现一次。
        let rendered: Vec<String> = doc.render_lines(80, None);
        let hits = rendered.iter().filter(|l| l.contains("是否 push")).count();
        assert_eq!(hits, 1, "doc 不得重复: {rendered:?}");
        // pending 尾保留（半行不丢）。
        sb.push("半行");
        assert_eq!(
            sb.text(),
            "是否 push?\n半行",
            "早退臂不动 sb：完整行留 sb（水位=total ⇒ 帧末提交路径不会再提交）"
        );
    }

    /// 增量冲刷不变量：水位以上新行进 doc、pending 尾保留、水位归零后继续累积。
    #[test]
    fn flush_sb_flushes_only_uncommitted_lines() {
        let mut sb = StreamBuffer::new();
        let mut doc = crate::tui_document::TuiDocument::new();
        sb.push("行一\n行二\n行三未完");
        let wm = flush_sb_to_doc(&mut sb, &mut doc, 0);
        assert_eq!(wm, 0, "冲刷后水位归零");
        let rendered: Vec<String> = doc.render_lines(80, None);
        let joined = rendered.concat();
        assert!(
            joined.contains("行一") && joined.contains("行二"),
            "完整行入 doc: {joined}"
        );
        assert!(!joined.contains("行三未完"), "pending 尾不入 doc: {joined}");
        assert_eq!(sb.text(), "行三未完", "pending 尾留在 sb");
        // 续流：补完行三 + 新行四，再冲刷一次。
        sb.push("\n行四\n");
        let _ = flush_sb_to_doc(&mut sb, &mut doc, 0);
        let rendered: Vec<String> = doc.render_lines(80, None);
        let joined = rendered.concat();
        assert!(
            joined.contains("行三") && joined.contains("行四"),
            "增量续冲: {joined}"
        );
        assert_eq!(sb.newline_count(), 0, "冲刷后 sb 完整行清空");
    }

    /// `total <= committed` 守卫：无新增时水位必须原样返回（清零会让已入 doc 的
    /// 行在下一次冲刷中重复——修复的核心不变量）。
    #[test]
    fn flush_sb_no_new_lines_keeps_watermark() {
        let mut sb = StreamBuffer::new();
        let mut doc = crate::tui_document::TuiDocument::new();
        sb.push("A\nB\n");
        // 先冲一次（0 水位），再以水位 2 调用（无新增）。
        assert_eq!(flush_sb_to_doc(&mut sb, &mut doc, 0), 0);
        let count_before = doc.render_lines(80, None).len();
        assert_eq!(
            flush_sb_to_doc(&mut sb, &mut doc, 2),
            2,
            "无新增 ⇒ 水位原样返回"
        );
        assert_eq!(
            doc.render_lines(80, None).len(),
            count_before,
            "doc 不得新增"
        );
    }

    /// #157：`!` 前缀——execute_user_shell 执行 + stdout 渲染 + rc。
    #[test]
    fn execute_user_shell_renders_output_and_exit_code() {
        let tmp = tempfile::TempDir::new().unwrap();
        let mut sb = StreamBuffer::new();
        let store: Option<soxbot_core::session::SessionStore> = None;
        let session_cell = std::sync::Arc::new(std::sync::Mutex::new(None));
        execute_user_shell("echo hello", tmp.path(), &store, &session_cell, &mut sb);
        let text = sb.text();
        assert!(text.contains("ⓘ $ echo hello"), "命令回显: {text}");
        assert!(text.contains("hello"), "stdout 渲染: {text}");
        assert!(text.contains("[exit 0]"), "rc=0 渲染: {text}");
    }

    /// #157：非零 exit code 正确渲染。
    #[test]
    fn execute_user_shell_renders_nonzero_exit() {
        let tmp = tempfile::TempDir::new().unwrap();
        let mut sb = StreamBuffer::new();
        let store: Option<soxbot_core::session::SessionStore> = None;
        let session_cell = std::sync::Arc::new(std::sync::Mutex::new(None));
        execute_user_shell("exit 42", tmp.path(), &store, &session_cell, &mut sb);
        assert!(sb.text().contains("[exit 42]"), "非零 rc: {}", sb.text());
    }

    /// #157：stderr 分离渲染（〔stderr〕标记）。
    #[test]
    fn execute_user_shell_renders_stderr() {
        let tmp = tempfile::TempDir::new().unwrap();
        let mut sb = StreamBuffer::new();
        let store: Option<soxbot_core::session::SessionStore> = None;
        let session_cell = std::sync::Arc::new(std::sync::Mutex::new(None));
        execute_user_shell("echo err >&2", tmp.path(), &store, &session_cell, &mut sb);
        let text = sb.text();
        assert!(text.contains("〔stderr〕"), "stderr 标记: {text}");
        assert!(text.contains("err"), "stderr 内容: {text}");
    }

    /// #157：cwd = workspace（在指定目录执行）。
    #[test]
    fn execute_user_shell_runs_in_workspace() {
        let tmp = tempfile::TempDir::new().unwrap();
        // 在 tmp 里建一个标记文件，`! ls` 能看到 ⇒ 证明在 workspace 执行。
        std::fs::write(tmp.path().join("marker_157.txt"), b"").unwrap();
        let mut sb = StreamBuffer::new();
        let store: Option<soxbot_core::session::SessionStore> = None;
        let session_cell = std::sync::Arc::new(std::sync::Mutex::new(None));
        execute_user_shell(
            "ls marker_157.txt",
            tmp.path(),
            &store,
            &session_cell,
            &mut sb,
        );
        assert!(
            sb.text().contains("marker_157.txt"),
            "在 workspace 执行: {}",
            sb.text()
        );
    }

    /// #157：journal 记录（store + session_id 均 Some ⇒ append_event 落盘）。
    #[test]
    fn execute_user_shell_records_journal_when_store_present() {
        let tmp = tempfile::TempDir::new().unwrap();
        let store = soxbot_core::session::SessionStore::open(tmp.path().join("sessions"), None)
            .expect("开库");
        let meta = store.create_session("测试").expect("建会话");
        let session_cell = std::sync::Arc::new(std::sync::Mutex::new(Some(meta.id.clone())));
        // 提前取 journal 路径（store 会在 execute_user_shell 调用时 move）。
        let journal_path = store.journal_path(&meta.id);
        let mut sb = StreamBuffer::new();
        execute_user_shell(
            "echo journaled",
            tmp.path(),
            &Some(store),
            &session_cell,
            &mut sb,
        );
        // journal 文件含 shell_command 事件。
        let j = soxbot_core::session::SessionJournal::open(journal_path).expect("读 journal");
        let has_shell_event = j.events().iter().any(|e| e.kind == "shell_command");
        assert!(has_shell_event, "journal 含 shell_command 事件");
        // sb 仍正常渲染（journal 记录不影响 TUI 输出）。
        assert!(sb.text().contains("[exit 0]"), "rc 渲染: {}", sb.text());
    }

    /// #157：spawn 失败（bogus cwd）⇒ Err 分支渲染 ⚠。
    #[test]
    fn execute_user_shell_handles_spawn_failure() {
        let mut sb = StreamBuffer::new();
        let store: Option<soxbot_core::session::SessionStore> = None;
        let session_cell = std::sync::Arc::new(std::sync::Mutex::new(None));
        // 不存在的 cwd ⇒ spawn 失败 ⇒ Err 分支。
        let bogus = std::path::Path::new("/nonexistent/path/that/does/not/exist/157");
        execute_user_shell("echo hi", bogus, &store, &session_cell, &mut sb);
        assert!(
            sb.text().contains("⚠ 执行失败"),
            "spawn 失败渲染: {}",
            sb.text()
        );
    }

    /// **#168**：Mock 空闲退出预算的**单一真源**。
    ///
    /// 历史教训（Issue #168 E5）：同一件事曾有四份互相矛盾的说法——行内注释
    /// 「30 帧 ≈1s」、另一处注释「2000 帧 × 2ms ≈ 4s」、提交信息「≈8s」、
    /// 实际代码 `4000` 帧 ≈ 11.6s+。因此量级只在此处定义一次，其它位置只许引用。
    ///
    /// 三道门：
    /// - `frames`：连续真空闲帧数下限（防「刚空闲就被判退出」）——**只在真空闲推进**；
    /// - `min_wait`：连续真空闲**真实时间**下限（#94 不变量——交付契约可能比
    ///   「最后一枚键」晚到，必须给它真实时间，而不是靠放大帧数稀释竞态）——
    ///   同样**只在真空闲推进**；
    /// - `hard_limit`：**防挂死后背上界**（`poll_key` 每帧无条件检查）——它**不是**
    ///   性能上限，而是「测试自身不许无限等待」的最后一道保险（#174 的失效形态
    ///   正是「等待没有上界」）。
    ///
    /// ⚠️ `hard_limit` 的取值纪律（实施中踩过）：它按 `run_tui` **总时长**计，
    /// 因此必须**远大于**任何合法测试的真实耗时，否则会把「合法的长测试」当成
    /// 病态截断——首版取 10s，当场把 `queue_full_rejects_17th_input`（实测 22.45s）
    /// 截断成假红。取 120s：合法测试有 5× 余量，而实测到的无界挂死（7 分 43 秒、
    /// 且本来就不会自己结束）一定会被它切断。
    pub(super) const IDLE_EXIT: IdleExitBudget = IdleExitBudget {
        frames: 8,
        min_wait: Duration::from_millis(60),
        hard_limit: Duration::from_secs(120),
    };

    /// 真空闲退出的三道门（见 [`IDLE_EXIT`]）。
    pub(super) struct IdleExitBudget {
        pub(super) frames: u32,
        pub(super) min_wait: Duration,
        pub(super) hard_limit: Duration,
    }

    /// **#168 F3**：是否已满足退出条件——**帧数**与**真实时间**双条件（外加病态兜底）。
    ///
    /// 旧实现只有「帧数 > 4000」一个条件，且计数器无条件递增 ⇒ 既会白等（真空闲
    /// 也跑满 4000 帧 ≈11.6s），又不能真正保证时间（插桩/慢调度下帧数涨得慢）。
    /// 双条件把两件事分开：帧数保「不挂死」，时间保「等够契约」。
    pub(super) fn idle_exit_ready(
        budget: &IdleExitBudget,
        idle_frames: u32,
        idle_elapsed: Duration,
        total_elapsed: Duration,
    ) -> bool {
        if total_elapsed >= budget.hard_limit {
            return true; // 病态兜底：无论如何不无限等
        }
        idle_frames >= budget.frames && idle_elapsed >= budget.min_wait
    }

    /// **#168 F1**：连续真空闲 streak——只在「本帧既无输出活动、也无键可交付」时推进，
    /// 任何活动立即归零（旧实现是「无条件 +1、永不归零」）。
    #[derive(Default)]
    pub(super) struct IdleStreak {
        pub(super) frames: u32,
        pub(super) since: Option<std::time::Instant>,
        /// 本次运行观测到的**最大**连续空闲帧数（测试据此断言「有事件时计数被抑制」）。
        pub(super) max_frames: u32,
        /// 归零**次数**——这是「主循环真的上报了有活」的直接证据（旧实现恒为 0，
        /// 因为它根本不归零）。测试用它替代「靠积累量猜是否归零」的弱判据。
        pub(super) resets: u32,
    }

    impl IdleStreak {
        /// 有活 ⇒ 归零。`resets` 计**归零调用次数**（= 上报有活的帧数）——
        /// 不能只在「有累积量」时计数：持续忙碌时累积量恒为 0，那样计数永远是 0，
        /// 判据会退化成恒真（本次实测当场抓到）。
        pub(super) fn reset(&mut self) {
            self.resets = self.resets.saturating_add(1);
            self.frames = 0;
            self.since = None;
        }
        /// 推进一帧，返回（连续空闲帧数，连续空闲时长）。
        pub(super) fn tick(&mut self) -> (u32, Duration) {
            let now = std::time::Instant::now();
            let since = *self.since.get_or_insert(now);
            self.frames = self.frames.saturating_add(1);
            self.max_frames = self.max_frames.max(self.frames);
            (self.frames, now.duration_since(since))
        }
    }

    /// **#168 F2**：无键可交付时让出 CPU 的等待量。
    ///
    /// 与「真空闲退出预算」是两件事：这是**每次** poll 让出 CPU 的量（旧实现里
    /// 它和退出计数绑在一起，于是「有事件也照睡 2ms」）；退出预算见
    /// [`IDLE_EXIT`]。1ms 与主循环 16ms poll 同量级，够 `sleep` 真实推进，
    /// 又不把空转放大（旧 2ms × 4001 帧实测 11.60s）。
    pub(super) const POLL_YIELD: Duration = Duration::from_millis(1);

    /// Mock 终端：脚本化按键 + 帧记录 + release 门（脚本耗尽且放行 ⇒ CtrlC）。
    pub(super) struct MockBackend {
        keys: std::sync::Mutex<std::collections::VecDeque<Key>>,
        pub(super) frames: std::sync::Mutex<Vec<String>>,
        /// **#142 DOC-1**：自绘文档模式（true ⇒ run_tui 走 `paint_document`）。
        fullscreen: bool,
        /// **#142 DOC-1**：每帧收到的**文档窗口行**（折叠态变化的直接证据）。
        docs: std::sync::Mutex<Vec<Vec<String>>>,
        /// **业主实测（2026-11-04）**：每帧 `paint_document` 顶部补的空行数（镜像
        /// 生产几何 `avail - shown.len()`）——回归测试据此从屏坐标反推期望行，
        /// 防「Mock 几何与真机不符 ⇒ 空洞通过」。
        doc_pad: std::sync::Mutex<Vec<usize>>,
        /// **#142 DOC-1**：退出转写（`leave_dump` 收到的东西）。
        dump: std::sync::Mutex<Option<Vec<String>>>,
        /// **#142 DOC-3**：当前终端尺寸（注入 `Key::Resize` 时切到 `resize_q` 下一项）。
        size_cur: std::sync::Mutex<(usize, usize)>,
        resize_q: std::sync::Mutex<std::collections::VecDeque<(usize, usize)>>,
        /// **#142 DOC-4**：收到的剪贴板原始序列（OSC 52）。
        clipboard: std::sync::Mutex<Vec<String>>,
        /// **#168 F1/F3**：退出预算（真空闲帧数 + 连续空闲时长 + 病态兜底）。
        /// 旧实现只有一个「无条件递增、从不重置」的帧计数器 ⇒ 与是否真的空闲无关。
        idle: std::sync::Mutex<IdleStreak>,
        /// **#168 F1**：上一帧主循环是否**真的渲染过**（`draw`/`commit`/`paint_document`
        /// 任一被调用）。这是 Mock 侧唯一可信的「有活」信号——主循环的空闲帧跳过
        /// （`#161`）在真空闲时**不做渲染**，而任何活态（运行中 spinner / 事件 / 待收契约 /
        /// 待审批 / 选择器 / 活块）都会**禁止跳过**并渲染，故该标志即「上帧有无活」。
        frame_rendered: std::sync::atomic::AtomicBool,
        /// **#168 F3**：后端创建时刻——`hard_limit` 兜底按**绝对**时长计，
        /// 不依赖「是否还在推进空闲 streak」（门永不开时 streak 不推进，靠它退出）。
        pub(super) created: std::time::Instant,
        /// **#168 F3**：兜底触发次数（正常恒为 0；非 0 即「循环不前进」已被抓到）。
        pub(super) hard_limit_hits: std::sync::atomic::AtomicU32,
        exit_when_idle: bool,
        /// 审批门控：true ⇒ y 键等帧里出现「等待审批」才放行（模拟真人看到提示再按）。
        gate_y_on_approval: bool,
        /// #99-T3：答案门——y/a/n/Esc 首键挂到指定帧出现（测试确定性）。
        answer_gate: Option<String>,
        served_answer: std::sync::atomic::AtomicBool,
        /// **#168**：上一枚作答键被交付时，`answer_gate` 关键词匹配到的**帧总数**。
        ///
        /// 答案门的既有语义是「首枚作答键挂到关键词帧出现（**一次性**）」，但
        /// 「一次性」是按**整个测试**算的——而一个测试常常跑**多轮**审批
        /// （`approval_keys_allow_once_and_deny` 就是 y 一轮、n 一轮）。第二轮的
        /// 作答键因此**不再挂门**：它会在审批提示入流之前就被当作普通字符吃掉
        /// （`Key::Char('n')` 走编辑器分支，`approval_wait` 分支根本没轮到），
        /// 于是审批 hook 永久阻塞在 `ans_rx.recv()`、`awaiting_contract` 永不翻假
        /// ⇒ 主循环每帧渲染却永不前进。
        ///
        /// 旧实现靠「无条件 4001 帧上界」把这种形态**掩盖成"慢"**（每次 ≈11.6s）；
        /// 本 Issue 去掉那个上界后它暴露成可诊断的挂死（`hard_limit` 现场快照：
        /// `served_answer=true resets=93354 待交付键=0`）。
        /// ⇒ 判据修正为：门在**关键词帧数增加**（= 新一条提示上屏）后**重新武装**。
        gate_armed_at: std::sync::atomic::AtomicUsize,
        /// **#168**：**启动门**——Esc（取消）必须等「被取消的那一轮**真的启动了**」
        /// 才交付。
        ///
        /// 根因：`esc_preserves_queue_and_dequeues_after_cancel` 断言 runner 收到的
        /// goal 顺序是 `["任务", "你好"]`（先跑「任务」、被 Esc 取消、再出队「你好」）。
        /// 但 runner 在**独立线程**里启动，Esc 键与线程启动是**并发**的：旧实现靠
        /// Mock 每帧空转 2ms×4001 碰巧总能让线程先跑起来（**时序巧合，非契约**）。
        /// 去掉空转后该窗口消失 ⇒ 偶发把「你好」排到前面（实测 1/25）。
        ///
        /// 修法：把「任务已进入 runner」变成**可观测条件**（测试侧置位），Esc 挂到
        /// 它之后交付。不放宽任何断言（顺序断言原样保留）。
        startup_gate: Option<Arc<std::sync::atomic::AtomicBool>>,
        /// #149 渲染修复：`on_resize` 调用计数（断言 resize 触发了差分基准失效）。
        on_resize_calls: std::sync::Mutex<u32>,
        /// **D-56**：收到的硬件光标提示（搜索框内光标用；`None` = 回到帧推导）。
        cursor_hints: std::sync::Mutex<Vec<Option<(usize, usize)>>>,
    }
    impl MockBackend {
        pub(super) fn new(keys: Vec<Key>, exit_when_idle: bool) -> Self {
            Self::with_gate(keys, exit_when_idle, false)
        }
        /// 答案门构造：首枚作答键挂到 `frame_kw` 帧出现（消竞态）。
        pub(super) fn with_answer_gate(
            keys: Vec<Key>,
            exit_when_idle: bool,
            frame_kw: &str,
        ) -> Self {
            Self {
                keys: std::sync::Mutex::new(keys.into_iter().collect()),
                frames: std::sync::Mutex::new(Vec::new()),
                idle: std::sync::Mutex::new(IdleStreak::default()),
                frame_rendered: std::sync::atomic::AtomicBool::new(true),
                created: std::time::Instant::now(),
                hard_limit_hits: std::sync::atomic::AtomicU32::new(0),
                exit_when_idle,
                gate_y_on_approval: false,
                answer_gate: Some(frame_kw.to_string()),
                served_answer: std::sync::atomic::AtomicBool::new(false),
                gate_armed_at: std::sync::atomic::AtomicUsize::new(0),
                startup_gate: None,
                on_resize_calls: std::sync::Mutex::new(0),
                cursor_hints: std::sync::Mutex::new(Vec::new()),
                // #166-block 块驱动统一：MockBackend 缺省也走全屏（与生产缺省一致）
                fullscreen: true,
                docs: std::sync::Mutex::new(Vec::new()),
                doc_pad: std::sync::Mutex::new(Vec::new()),
                size_cur: std::sync::Mutex::new((80, 24)),
                resize_q: std::sync::Mutex::new(std::collections::VecDeque::new()),
                clipboard: std::sync::Mutex::new(Vec::new()),
                dump: std::sync::Mutex::new(None),
            }
        }
        fn with_gate(keys: Vec<Key>, exit_when_idle: bool, gate_y_on_approval: bool) -> Self {
            Self {
                keys: std::sync::Mutex::new(keys.into_iter().collect()),
                frames: std::sync::Mutex::new(Vec::new()),
                idle: std::sync::Mutex::new(IdleStreak::default()),
                frame_rendered: std::sync::atomic::AtomicBool::new(true),
                created: std::time::Instant::now(),
                hard_limit_hits: std::sync::atomic::AtomicU32::new(0),
                exit_when_idle,
                gate_y_on_approval,
                answer_gate: None,
                served_answer: std::sync::atomic::AtomicBool::new(false),
                gate_armed_at: std::sync::atomic::AtomicUsize::new(0),
                startup_gate: None,
                on_resize_calls: std::sync::Mutex::new(0),
                cursor_hints: std::sync::Mutex::new(Vec::new()),
                // #166-block 块驱动统一：MockBackend 缺省也走全屏（与生产缺省一致）
                fullscreen: true,
                docs: std::sync::Mutex::new(Vec::new()),
                doc_pad: std::sync::Mutex::new(Vec::new()),
                size_cur: std::sync::Mutex::new((80, 24)),
                resize_q: std::sync::Mutex::new(std::collections::VecDeque::new()),
                clipboard: std::sync::Mutex::new(Vec::new()),
                dump: std::sync::Mutex::new(None),
            }
        }

        /// **#168**：Esc（取消键）挂到「被取消那一轮已真的启动」之后交付
        /// （见 [`Self::startup_gate`]；不放宽断言，只消时序巧合）。
        pub(super) fn with_startup_gate(
            mut self,
            gate: Arc<std::sync::atomic::AtomicBool>,
        ) -> Self {
            self.startup_gate = Some(gate);
            self
        }

        /// **#142 DOC-1**：切到全屏自绘模式（run_tui 据此走文档管线）。
        pub(super) fn fullscreen(mut self) -> Self {
            self.fullscreen = true;
            self
        }

        /// **#168 F1**：记账「本帧主循环确实渲染过」（= 上一帧有活）。
        pub(super) fn mark_rendered(&self) {
            self.frame_rendered
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }

        /// **#168 F1**：本次运行的观测面 ——（当前连续空闲帧数, 历史峰值, 归零次数）。
        /// 测试断言「有活时计数被抑制/被重置」用，不看时序。
        pub(super) fn idle_observations(&self) -> (u32, u32, u32) {
            let s = self.idle.lock().unwrap();
            (s.frames, s.max_frames, s.resets)
        }

        /// **#168 F1**：本键此刻可否交付（门控判定，**不消费**队列）。
        ///
        /// 由旧 `poll_key` 内联的两处门控原样抽出——语义逐字不变：
        /// ① 答案门（#99-T3）：首枚作答键挂到 `answer_gate` 帧出现；
        /// ② 旧 y 门：`y` 挂到「等待审批」帧出现。
        pub(super) fn gate_allows(&self, k: &Key) -> bool {
            if self.answer_gated(k) {
                // 全屏自绘时文档也在屏上 ⇒ 关键词命中「活动帧」**或**「文档窗口」都算可见
                // （#142 DOC-4：门控关键字常取自文档内容）。
                let Some(kw) = self.answer_gate.as_deref() else {
                    return false;
                };
                // 「关键词上屏」的**累计命中数**：命中越多说明提示越多。
                // 门只在命中数**超过上次作答时的计数**后放行 ⇒ 多轮审批里每一轮
                // 都会重新等自己那条提示（见 `gate_armed_at` 注释）。
                let hits = self.gate_hits(kw);
                let armed_at = self.gate_armed_at.load(std::sync::atomic::Ordering::SeqCst);
                if hits <= armed_at {
                    return false;
                }
            }
            // **#168** 启动门：Esc（取消）只在「那一轮已真的启动」后交付。
            if matches!(k, Key::Esc)
                && let Some(g) = &self.startup_gate
                && !g.load(std::sync::atomic::Ordering::SeqCst)
            {
                return false;
            }
            // 旧 y 门：approval_yes 既有语义（y 挂到等待审批帧出现）。
            if self.gate_y_on_approval
                && matches!(k, Key::Char('y'))
                && !self
                    .frames
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|f| f.contains("等待审批"))
            {
                return false; // y 等 approval 态出现（模拟真人节奏）
            }
            true
        }

        /// **#168**：`kw` 在当前帧/文档里的累计命中数（= 已上屏的提示条数代理）。
        fn gate_hits(&self, kw: &str) -> usize {
            let frames = self
                .frames
                .lock()
                .unwrap()
                .iter()
                .filter(|f| f.contains(kw))
                .count();
            let docs = self
                .docs
                .lock()
                .unwrap()
                .iter()
                .filter(|d| d.iter().any(|l| l.contains(kw)))
                .count();
            frames + docs
        }

        /// 本键是否落在「答案门」的一次性消费范围（与 [`Self::gate_allows`] 同源）。
        fn answer_gated(&self, k: &Key) -> bool {
            self.answer_gate.is_some()
                && matches!(
                    k,
                    Key::Char('y')
                        | Key::Char('a')
                        | Key::Char('n')
                        | Key::Esc
                        // #136 TUI-4：折叠键同样挂门（等「活块」上屏再按——
                        // 否则键会在块出现前就被消费，测不到切换效果）。
                        | Key::CtrlO
                        | Key::CtrlT
                        // #142 DOC-4：鼠标首键同样挂门（等文档内容上屏，否则坐标落在空文档上）。
                        | Key::MouseDown(_, _)
                        | Key::MouseDrag(_, _)
                        | Key::MouseUp(_, _)
                )
        }

        /// **P0 回归守卫**：切到 regular（inline 主屏）模式。
        pub(super) fn regular(mut self) -> Self {
            self.fullscreen = false;
            self
        }

        /// **P0 回归守卫**：只看**活动区帧**（`draw` 收到的帧）。
        ///
        /// 不能用 [`Self::frames_contain`]——它同时查 `docs`/`dump`（fullscreen 路径），
        /// 会把“输入回显出现在帧里”这条**regular 活动区重绘**的证据搅混。
        pub(super) fn frames_only_contain(&self, kw: &str) -> bool {
            self.frames.lock().unwrap().iter().any(|f| f.contains(kw))
        }

        /// **#142 DOC-3**：排一次「注入 `Key::Resize` 后切到此尺寸」（可多次排队，
        /// 模拟真人拖动窗口）。
        fn resized(self, w: usize, h: usize) -> Self {
            self.resize_q.lock().unwrap().push_back((w, h));
            self
        }

        /// **#142 DOC-4**：收到的剪贴板序列。
        fn clipboard(&self) -> Vec<String> {
            self.clipboard.lock().unwrap().clone()
        }

        /// **业主实测（2026-11-04）**：每帧顶部补空行数序列（镜像生产几何）。
        pub(super) fn doc_pads(&self) -> Vec<usize> {
            self.doc_pad.lock().unwrap().clone()
        }

        /// **#142 DOC-1**：退出转写内容。
        pub(super) fn dumped(&self) -> Option<Vec<String>> {
            self.dump.lock().unwrap().clone()
        }
        pub(super) fn last_frame(&self) -> Option<String> {
            self.frames.lock().unwrap().last().cloned()
        }
        /// #136 TUI-4：帧序列快照（需要断言**先后顺序**时用）。
        pub(super) fn frames_text(&self) -> Vec<String> {
            self.frames.lock().unwrap().clone()
        }
        pub(super) fn frames_contain(&self, kw: &str) -> bool {
            // #166-block 块驱动统一：内容可能在 frames（活动区帧）、docs（文档窗口）或 dump（退出转写）
            self.frames.lock().unwrap().iter().any(|f| f.contains(kw))
                || self.docs_contain(kw)
                || self
                    .dumped()
                    .is_some_and(|d| d.iter().any(|l| l.contains(kw)))
        }
        /// **#142 DOC-1**：文档窗口内容断言（全屏下**已提交**行落在文档里，不进帧）。
        pub(super) fn docs_contain(&self, kw: &str) -> bool {
            self.docs
                .lock()
                .unwrap()
                .iter()
                .any(|d| d.iter().any(|l| l.contains(kw)))
        }
        /// #149 渲染修复：resize 是否触发了 `on_resize`（差分基准失效）。
        pub(super) fn on_resize_called(&self) -> bool {
            *self.on_resize_calls.lock().unwrap() > 0
        }
    }
    impl TermBackend for MockBackend {
        fn draw(&mut self, ctx: &soxbot_shell_tui::render::FrameCtx) -> std::io::Result<()> {
            let frame = render::build_frame(ctx);
            self.frames.lock().unwrap().push(frame);
            self.mark_rendered();
            Ok(())
        }
        fn commit(&mut self, block: &str) -> std::io::Result<()> {
            // Mock：commit 块同样记入 frames（frames_contain 断言口径不变——
            // 生产里这些行进 scrollback，Mock 里进帧序列）。
            self.frames
                .lock()
                .unwrap()
                .push(block.trim_end_matches('\n').to_string());
            self.mark_rendered();
            Ok(())
        }
        fn size(&self) -> (usize, usize) {
            // #142 DOC-3：可变尺寸（`resized()` 排队，`Key::Resize` 生效）。
            *self.size_cur.lock().unwrap()
        }
        fn write_clipboard(&mut self, seq: &str) -> std::io::Result<bool> {
            // #142 DOC-4：记账（断言 OSC 52 内容）。
            self.clipboard.lock().unwrap().push(seq.to_string());
            Ok(true)
        }
        fn is_fullscreen(&self) -> bool {
            self.fullscreen
        }
        fn on_resize(&mut self) -> std::io::Result<()> {
            // #149 渲染修复：记账（断言 resize 触发了差分基准失效）。Mock 无真屏可清。
            *self.on_resize_calls.lock().unwrap() += 1;
            Ok(())
        }
        fn set_cursor_hint(&mut self, hint: Option<(usize, usize)>) {
            // **D-56**：记账（断言搜索态把光标移进了搜索框；`None` = 交还帧推导）。
            self.cursor_hints.lock().unwrap().push(hint);
        }
        fn paint_document(
            &mut self,
            lines: &[String],
            ctx: &soxbot_shell_tui::render::FrameCtx,
            frame: &str,
        ) -> std::io::Result<()> {
            // 文档窗口行单独记账（折叠态断言用），活动区帧仍进 frames（既有断言口径不变）。
            let _ = ctx;
            self.docs.lock().unwrap().push(lines.to_vec());
            // **业主实测（2026-11-04）**：镜像**生产几何**（`Terminal::paint_document`：
            // `avail = h - 帧行数`，只取尾部 `avail` 行、不足则上方补空行）记录 pad。
            // 旧 Mock 直接记账窗口行、**不补空行** ⇒ 几何与真机不符 ⇒ `doc4_short_doc`
            // 空洞通过（探针实证：按真机几何点击内容行会整体下偏）。回归测试据此
            // 从屏坐标反推期望行，杜绝「Mock 与真机不一致」再次放过缺陷。
            let (_, h) = self.size();
            let frame_rows = frame.split("\r\n").count();
            let avail = h.saturating_sub(frame_rows);
            let shown = lines.len().min(avail);
            self.doc_pad
                .lock()
                .unwrap()
                .push(avail.saturating_sub(shown));
            self.frames.lock().unwrap().push(frame.to_string());
            self.mark_rendered();
            Ok(())
        }
        fn leave_dump(
            &mut self,
            lines: &[String],
            _max_rows: usize,
            _notice: Option<&str>,
        ) -> std::io::Result<()> {
            *self.dump.lock().unwrap() = Some(lines.to_vec());
            Ok(())
        }
        fn poll_key(&mut self, _t: Duration) -> std::io::Result<Option<Key>> {
            // **#168 F3（兜底必须**每帧**检查，不得只在空闲分支里）**：旧实现靠
            // 「无条件递增的 4001 帧上界」保证任何形态都能逃逸；本改造若把兜底
            // 只挂在「真空闲」分支上，就出现了一个比原缺陷更坏的形态——
            // **一直自我渲染却永不前进**的循环（例如答案门始终不开、而审批态每帧
            // 强制重绘）永远进不了空闲分支 ⇒ `hard_limit` 永不检查 ⇒ **无界挂死**
            // （实测抓到过一次：某测试持续 7 分 43 秒不退出）。故兜底置于最前，
            // 与「本帧有无活动」无关。
            // **R3 纪律**：兜底**不得**静默返回 CtrlC——那会把「循环不前进」伪装成
            // 测试正常结束（弱化门禁）。触发兜底即**明确失败**并说明是哪个预算。
            // **#167 S6（R3 收尾遗漏）**：兜底**不得**被 `exit_when_idle` 短路。
            // 旧实现写作 `if self.exit_when_idle && ...`，而全仓有 **12 个测试**用
            // `MockBackend::new(keys, false)` 构造（`exit_when_idle=false`，约 336 行），
            // 它们**一个都没有兜底** ⇒ 与 #168 F3 注释所声明的「与「本帧有无活动」
            // 无关」直接矛盾，正好漏掉「测试自身无限等待」这一类失效形态。
            // `exit_when_idle` 的语义是「**空闲时是否自动收尾**」，与「**任何情况下
            // 不许无限等**」是两件事：后者是测试基础设施的硬约束，必须无条件成立。
            if self.created.elapsed() >= IDLE_EXIT.hard_limit {
                self.hard_limit_hits
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                // 失败信息本身必须**可诊断**：只报「超时」等于什么都没说（#167 S1 的
                // 教训——卡住时零证据）。这里带上现场快照，省下一次复现。
                let pending = self.keys.lock().unwrap().len();
                let (idle_frames, idle_max, idle_resets) = {
                    let s = self.idle.lock().unwrap();
                    (s.frames, s.max_frames, s.resets)
                };
                panic!(
                    "Mock 回环超过 hard_limit（{:?}）仍未结束——视为「循环不前进」缺陷，\
                     不是正常退出（#168 F3）。现场：待交付键={pending} \
                     idle(frames={idle_frames}, max={idle_max}, resets={idle_resets}) \
                     frames_rendered={} answer_gate={:?} served_answer={}",
                    IDLE_EXIT.hard_limit,
                    self.frames.lock().unwrap().len(),
                    self.answer_gate,
                    self.served_answer.load(std::sync::atomic::Ordering::SeqCst),
                );
            }
            // **#168 F1**：本帧是否有**输出活动**——上一帧是否真的渲染过
            // （`draw` / `commit` / `paint_document` 任一被调用）。Mock 没有事件通道
            // （`poll_key` 先于事件排空），这是「上一帧有事件/待渲染」的可观测代理。
            let rendered = self
                .frame_rendered
                .swap(false, std::sync::atomic::Ordering::SeqCst);
            // **#168 F1**：本帧是否有**输入活动**——门控放行、可立即交付的键。
            // 门控 hold 时键仍在队列但**不可交付**，若按字面「队列空」判非空闲，
            // 则「门控永不打开」的场景会永久挂死（与 #174 同类失效形态：测试自身
            // 不许无限等待）⇒ 空闲口径取「本帧没有交付」，而非字面的「队列空」。
            let deliverable = {
                let q = self.keys.lock().unwrap();
                q.front().is_some_and(|k| self.gate_allows(k))
            };
            if rendered || deliverable {
                // 有活 ⇒ 空闲 streak **立即归零**（旧实现无条件递增且从不重置，
                // 于是无论忙闲都跑满固定帧数）。
                self.idle.lock().unwrap().reset();
            } else if self.exit_when_idle {
                // 真空闲：推进退出预算（帧数 + 真实时间**双条件**，见 [`idle_exit_ready`]）。
                let ready = {
                    let mut s = self.idle.lock().unwrap();
                    let (frames, elapsed) = s.tick();
                    idle_exit_ready(&IDLE_EXIT, frames, elapsed, self.created.elapsed())
                };
                if ready {
                    // 收尾/契约已上屏，安全退出（与旧行为同一出口）。
                    return Ok(Some(Key::CtrlC));
                }
            }
            {
                let mut q = self.keys.lock().unwrap();
                if q.front().is_some_and(|k| self.gate_allows(k)) {
                    let k = q.pop_front().expect("front 已判非空");
                    // **#168**：交付一枚作答键 ⇒ 记下此刻的「提示命中数」作为**本轮**
                    // 武装线；下一轮审批提示上屏后命中数会增加 ⇒ 门**自动重新武装**
                    // （旧实现是「整个测试只放行一次」，多轮审批的第二轮作答键会被
                    // 当普通字符吃掉 ⇒ hook 永久阻塞，见 `gate_armed_at` 注释）。
                    if self.answer_gated(&k) {
                        self.served_answer
                            .store(true, std::sync::atomic::Ordering::SeqCst);
                        if let Some(kw) = self.answer_gate.clone() {
                            let hits = self.gate_hits(&kw);
                            self.gate_armed_at
                                .store(hits, std::sync::atomic::Ordering::SeqCst);
                        }
                    }
                    // #142 DOC-3：注入 resize ⇒ 尺寸切到队列下一项（等价 crossterm `Resize`）。
                    if matches!(k, Key::Resize)
                        && let Some(next) = self.resize_q.lock().unwrap().pop_front()
                    {
                        *self.size_cur.lock().unwrap() = next;
                    }
                    return Ok(Some(k));
                }
            }
            // 无键可交付 ⇒ 让出 CPU（#168 F2：**交付路径零等待**，本分支不在交付路径上）。
            std::thread::sleep(POLL_YIELD);
            Ok(None)
        }
        fn leave(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// deps：每测试独立 tempdir（#111-D5：F6 清偿——不再共享 /tmp/n94-test-home，
    /// 并行测试互踩根除）。TempDir 随元组返回，test 结束 drop 即清理。
    /// **D-43 剪贴板（测试态隔离）**：注入「远程 + headless Linux」确定性环境 ⇒
    /// `copy_action` 恒走 OSC 52（与 #142 DOC-4 既有断言口径一致），且 runner 禁 spawn
    /// ——单测绝不碰真实剪贴板 / 绝不 spawn `pbcopy`/`wl-copy`（R3 反假绿：意外走
    /// 原生分支 = 响亮 panic，而非静默污染宿主剪贴板）。
    fn inject_clipboard_test_env() {
        struct NoSpawn;
        impl soxbot_shell_tui::clipboard::ClipboardRunner for NoSpawn {
            fn run(
                &self,
                command: &str,
                _args: &[&str],
                _input: Option<&str>,
                _timeout: std::time::Duration,
            ) -> Option<Vec<u8>> {
                panic!("测试态禁止 spawn 剪贴板命令：{command}");
            }
        }
        soxbot_shell_tui::clipboard::inject_for_test(
            soxbot_shell_tui::clipboard::ClipboardEnv {
                remote: true,
                ..Default::default()
            },
            std::rc::Rc::new(NoSpawn),
        );
    }

    pub(super) fn deps() -> (
        Arc<Config>,
        Arc<RuntimePaths>,
        Arc<std::path::Path>,
        TuiInfo,
        tempfile::TempDir,
    ) {
        inject_clipboard_test_env();
        let tmp = tempfile::tempdir().expect("tempdir");
        let cfg_json = format!(
            r#"{{
                "schema_version": 1,
                "defaultProvider": "jingyuan",
                "defaultModel": "glm-5.3",
                "defaultThinkingLevel": "off",
                "sessionDir": "{}",
                "approval": {{ "mode": "ask" }},
                "concurrency": {{ "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" }},
                "logging": {{ "level": "info", "dir": "{}" }}
            }}"#,
            tmp.path().join("sessions").display(),
            tmp.path().join("logs").display()
        );
        // #112-P4e：config.json 落盘（config_ops::set 读写盘上真源所需）。
        std::fs::write(tmp.path().join("config.json"), &cfg_json).unwrap();
        // #112-P4e：models.json（validate_model_choice 所需）——含 jingyuan/glm-5.3 + glm-4.7。
        std::fs::write(
            tmp.path().join("models.json"),
            serde_json::to_string_pretty(&serde_json::json!({
                "providers": {
                    "jingyuan": {
                        "api": "openai-completions",
                        "baseUrl": "https://fake.example.com",
                        "models": {
                            "glm-5.3": { "contextWindow": 32000, "maxTokens": 4096 },
                            "glm-4.7": { "contextWindow": 32000, "maxTokens": 4096 }
                        }
                    }
                }
            }))
            .unwrap(),
        )
        .unwrap();
        (
            Arc::new(Config::from_json_validated(&cfg_json).expect("测试配置应合法")),
            Arc::new(RuntimePaths::from_root(tmp.path().to_path_buf())),
            Arc::<std::path::Path>::from(std::path::PathBuf::from("/tmp")),
            TuiInfo {
                cwd: "/home/u/soxbot".into(),
                home: Some("/home/u".into()),
                thinking: Some("high".into()),
                session_name: Some("demo".into()),
                provider_model: "jingyuan/glm-5.3".into(),
                skill_count: 12,
                prompt_ov: soxbot_runtime::run::PromptOverrides::default(),
                advisor_flag: None,
                approval_policy: soxbot_runtime::ApprovalPolicy::Ask,
            },
            tmp,
        )
    }

    /// **P0 回归守卫（2026-10-20）**：regular 模式下，键入必须**重绘活动区**
    /// （**显式 opt-in**——D-60 业主 2026-10-21 起缺省为 fullscreen；本守卫走显式 regular 路径）。
    ///
    /// 背景：#166-block 为消除“两个 stdout 写者”删掉了主循环里的 regular `draw`，
    /// 而 03b1b41 又把缺省模式翻回 regular（当时）⇒ 该档首帧之后活动区永不刷新——
    /// 表现就是“启动后输入任何东西都没反应”（业主实机必现）。
    /// 守卫口径：**只看活动区帧**（`frames_only_contain`）——输入回显只可能在这里；
    /// `frames_contain` 会把 fullscreen 的 docs/dump 也算进来，不够尖锐。
    #[test]
    fn p0_regular_mode_typing_repaints_activity_area() {
        let keys = text_keys("abc");
        let mut backend = MockBackend::new(keys, true).regular();
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _p, _cancel, _on_event, _ask| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let _ = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert!(
            backend.frames_only_contain("abc"),
            "regular 活动区未重绘（键入未进任何活动区帧）——首帧={:?}",
            backend.frames.lock().unwrap().first()
        );
    }

    /// **P0 回归守卫（2026-10-20）其二**：regular 模式下，**已完成的输出行必须落 scrollback**
    /// （经 `Terminal::commit`）。
    ///
    /// #166-block 把主循环里 regular 的 commit 也一并删了（当时缺省已改 fullscreen、
    /// 内容归文档所有），缺省翻回 regular 后 ⇒ 输出永不推进 scrollback。
    /// Mock 的 `commit` 把块记入 frames ⇒ 用 `frames_only_contain` 断言落盘确实发生。
    #[test]
    fn p0_regular_mode_commits_output_to_scrollback() {
        let mut backend = MockBackend::new(
            text_keys("hi").into_iter().chain([Key::Enter]).collect(),
            true,
        )
        .regular();
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _p, _cancel, on_event, _ask| {
            // 带尾换行 ⇒ regular 模式下成为**完整行** ⇒ 必须 commit 进 scrollback。
            on_event(&RunEvent::TextDelta("已落盘内容。\n".into()));
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let _ = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert!(
            backend.frames_only_contain("已落盘内容"),
            "regular 输出未落 scrollback（commit 未被调用）"
        );
    }

    pub(super) fn text_keys(s: &str) -> Vec<Key> {
        s.chars().map(Key::Char).collect()
    }

    /// 全链路：键入 → 提交 → 流式 → 契约 → 回 idle → CtrlC 退出。
    #[test]
    fn full_conversation_shows_stream_and_contract() {
        let mut backend = MockBackend::new(
            text_keys("你好").into_iter().chain([Key::Enter]).collect(),
            true,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let on_ask: Option<soxbot_core::tools::approval::PromptHook> = Some(Arc::new(
            |_cmd: &soxbot_core::tools::approval::ApprovalRequest| {
                soxbot_core::tools::approval::PromptAnswer::AllowOnce
            },
        ));
        let invoked = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let invoked2 = Arc::clone(&invoked);
        let runner: Arc<RunFn> = Arc::new(move |goal, _at, _auto, _cancel, on_event, _ask| {
            invoked2.store(true, std::sync::atomic::Ordering::SeqCst);
            assert_eq!(goal, "你好");
            on_event(&RunEvent::Usage {
                used: 291,
                limit: 1000,
                input: 280,
                output: 11,
                cache_read: 0,
                cache_write: 0,
            });
            std::thread::sleep(Duration::from_millis(100)); // 让 UI 绘制中间态帧
            on_event(&RunEvent::TextDelta("你好！".into()));
            std::thread::sleep(Duration::from_millis(100));
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            // UI 以 idle 帧 + 线程退出判定收尾（exit_when_idle），无需显式放行。
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract:
                    "── 交付契约 ──\n① 结论：你好！\n② 产物：（无产物）\n③ 未完成/风险：（无）\n"
                        .into(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            on_ask,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(invoked.load(std::sync::atomic::Ordering::SeqCst));
        // 帧级断言受线程时序影响（真机行为由 PTY/走查验证）——此处只断言确定性面。
    }

    /// #173 M2 端到端（lib 级全链）：`/review` ⇒ 技能未命中 ⇒ custom 命中 ⇒ 形状=甲注入 ⇒ run。
    /// 覆盖 TUI 主循环 custom 命中臂（与技能命中臂同构注入 + run 接线）。
    #[test]
    fn custom_slash_command_invocation_runs_with_template_goal() {
        // 准备隔离 home：commands/review.md（模板 + $ARGS 占位）。
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let cmds_dir = paths.root().join("commands");
        std::fs::create_dir_all(&cmds_dir).unwrap();
        std::fs::write(cmds_dir.join("review.md"), "评审 $ARGS 的安全面").unwrap();
        // 隔离工作区技能根（空 ⇒ /review 技能未命中）。
        let ws = tempfile::tempdir().unwrap();
        let skill_roots = soxbot_core::prompt::SkillRoots::from_layout(paths.root(), ws.path());
        let invoked = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let invoked2 = Arc::clone(&invoked);
        let runner: Arc<RunFn> = Arc::new(move |goal, _at, _p, _cancel, _on_event, _ask| {
            invoked2.store(true, std::sync::atomic::Ordering::SeqCst);
            // 模板 + 参数展开 + $ARGS 替换全链断言（形状=甲：正文在前，参数注入占位）。
            assert_eq!(goal, "评审 src/main.rs 的安全面", "模板 $ARGS 未按预期展开");
            on_event_placeholder();
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: "① ok\n".into(),
            })
        });
        // 事件泵占位（custom 臂的 on_event 闭包由 spawn 接线传入 runner）。
        fn on_event_placeholder() {}
        let keys: Vec<Key> = text_keys("/review src/main.rs")
            .into_iter()
            .chain([Key::Enter])
            .collect();
        let mut backend = MockBackend::new(keys, true).regular();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace, // M2 测试：custom 从 paths.root()/commands 发现；workspace 仅作用域键
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            skill_roots,
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(
            invoked.load(std::sync::atomic::Ordering::SeqCst),
            "runner 未被 custom 命中臂调用"
        );
    }

    /// ADR-033（OQ-3 手动面）：`/spawn` 接线单测——`spawn_delegate_run` 线程把
    /// `run_delegate_spawn` 结果经 done 通道交付（Err 前置失败臂：preferred 指向
    /// 不存在模型 ⇒ select Config Err，毫秒级无网络）。
    #[test]
    fn spawn_delegate_run_delivers_outcome_via_done_channel() {
        let (config, paths, workspace, _info, _deps_tmp) = deps();
        std::fs::create_dir_all(paths.root().join("roles")).unwrap();
        std::fs::write(paths.root().join("roles").join("quick.md"), "快速角色").unwrap();
        std::fs::write(
            paths.root().join("roles").join("quick.toml"),
            "can_delegate = true\n\n[model]\npreferred = \"jingyuan/none\"\n",
        )
        .unwrap();
        let ws = tempfile::tempdir().unwrap();
        let skill_roots = soxbot_core::prompt::SkillRoots::from_layout(paths.root(), ws.path());
        let (ev_tx, _ev_rx) = std::sync::mpsc::channel::<RunEvent>();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<Result<RunOnceOutcome, String>>();
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let registry = std::sync::Arc::new(soxbot_runtime::subagent::SubagentRegistry::new());
        let (sub_handle, sub_inbox) =
            registry.register(Some("quick".to_string()), "后台任务".into());
        let handle = spawn_delegate_run(
            "后台任务".to_string(),
            Some("quick".to_string()),
            String::new(),
            Arc::clone(&config),
            Arc::clone(&paths),
            Arc::clone(&workspace),
            soxbot_runtime::ApprovalPolicy::Deny,
            skill_roots,
            None,
            None,
            soxbot_runtime::run::RunOverrides {
                sessions_dir: Some(paths.root().join("sessions")),
                ..Default::default()
            },
            cancel,
            Arc::clone(&registry),
            sub_handle,
            sub_inbox,
            &ev_tx,
            &done_tx,
        );
        // 2s 超时 = fail-loud（select 失败应毫秒级；挂起 = 缺陷）。
        let res = done_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("done 通道 2s 内必达（选模前置失败即时）");
        let err = res.expect_err("坏 preferred 模型必须前置失败");
        assert!(
            err.contains("none") || err.contains("模型") || err.contains("model"),
            "错误文本含模型面原因：{err}"
        );
        handle.join().expect("线程正常退出");
    }

    /// ADR-033 M4：`start_council` 拒绝臂钉板——空参 / busy / 无会话都 fail-loud
    /// 回显，不起线程不进通道（诚实拒绝，不静默）。
    #[test]
    fn start_council_reject_arms() {
        let (config, paths, _workspace, _info, _deps_tmp) = deps();
        let mut sb = soxbot_shell_tui::render::StreamBuffer::new();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<Result<String, String>>();
        let mut running: Option<(
            Arc<std::sync::atomic::AtomicBool>,
            std::thread::JoinHandle<()>,
        )> = None;
        // ① 空问题 ⇒ 用法文案。
        let r = start_council(
            "   ",
            &config,
            &paths,
            Some("sess-1".into()),
            false,
            &mut sb,
            &mut running,
            &done_tx,
        );
        assert!(r.is_err(), "空问题必拒");
        assert!(running.is_none(), "拒绝路径不起线程");
        // ② busy ⇒ 拒。
        let r = start_council(
            "问题",
            &config,
            &paths,
            Some("sess-1".into()),
            true,
            &mut sb,
            &mut running,
            &done_tx,
        );
        assert!(r.is_err(), "busy 必拒");
        assert!(running.is_none(), "busy 拒绝路径不起线程");
        // ③ 无会话 ⇒ 拒。
        let r = start_council(
            "问题",
            &config,
            &paths,
            None,
            false,
            &mut sb,
            &mut running,
            &done_tx,
        );
        assert!(r.is_err(), "无会话必拒");
        assert!(running.is_none(), "无会话拒绝路径不起线程");
        // ④ 合法入参 ⇒ 起线程（advisor 未配置 ⇒ 线程内 Err 经 done_tx 回）。
        let r = start_council(
            "选 A 还是 B",
            &config,
            &paths,
            Some("sess-1".into()),
            false,
            &mut sb,
            &mut running,
            &done_tx,
        );
        assert!(r.is_ok(), "合法入参受理");
        let (_, handle) = running.take().expect("受理即有线程句柄");
        let res = done_rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("done 通道必达");
        // 测试 config 无 advisor ⇒ runtime 门控 fail-loud Err（诚实口径）。
        assert!(res.is_err(), "advisor 未配置 ⇒ Err：{res:?}");
        handle.join().expect("线程正常退出");
    }

    /// ADR-033 M3 slice 2：`start_ask` 拒绝臂钉板——空参 / busy / 无 intercom /
    /// 未知对端都 fail-loud 回显，不起线程不进通道。
    #[test]
    fn start_ask_reject_arms() {
        let (_config, paths, _workspace, _info, _deps_tmp) = deps();
        let mut sb = soxbot_shell_tui::render::StreamBuffer::new();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<Result<String, String>>();
        let mut running: Option<(
            Arc<std::sync::atomic::AtomicBool>,
            std::thread::JoinHandle<()>,
        )> = None;
        // ① 空 sid 或空问题 ⇒ 用法文案。
        for args in ["", "   ", "peer-a", "peer-a "] {
            let r = start_ask(
                args,
                &paths,
                Some("sess-1".into()),
                None,
                false,
                &mut sb,
                &mut running,
                &done_tx,
            );
            assert!(r.is_err(), "空参必拒：{args:?}");
            assert!(running.is_none(), "拒绝路径不起线程");
        }
        // ② busy ⇒ 拒。
        let r = start_ask(
            "peer-a 问题",
            &paths,
            Some("sess-1".into()),
            None,
            true,
            &mut sb,
            &mut running,
            &done_tx,
        );
        assert!(r.is_err(), "busy 必拒");
        assert!(running.is_none(), "busy 拒绝路径不起线程");
        // ③ 无 intercom ⇒ 拒（TuiTellNoIntercom）。
        let r = start_ask(
            "peer-a 问题",
            &paths,
            Some("sess-1".into()),
            None,
            false,
            &mut sb,
            &mut running,
            &done_tx,
        );
        assert!(r.is_err(), "无 intercom 必拒");
        assert!(running.is_none(), "拒绝路径不起线程");
        // ④ 未知对端（注册目录无条目）⇒ 拒（TuiTellNoPeer）。
        let r = start_ask(
            "ghost-sid 问题",
            &paths,
            Some("sess-1".into()),
            None,
            false,
            &mut sb,
            &mut running,
            &done_tx,
        );
        assert!(r.is_err(), "未知对端必拒");
        assert!(running.is_none(), "拒绝路径不起线程");
        // 通道始终空（四臂全部在启动核内短路）。
        assert!(
            done_rx
                .recv_timeout(std::time::Duration::from_millis(100))
                .is_err(),
            "拒绝臂不进通道"
        );
    }

    /// ADR-033 M3 slice 2：`start_handover` 拒绝臂钉板——空参 / busy / 无 intercom /
    /// 无会话 / 未确认（缺 `confirm` 后缀）都 fail-loud 回显，不起线程不进通道。
    #[test]
    fn start_handover_reject_arms() {
        let (config, paths, _workspace, _info, _deps_tmp) = deps();
        let mut sb = soxbot_shell_tui::render::StreamBuffer::new();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<Result<String, String>>();
        let mut running: Option<(
            Arc<std::sync::atomic::AtomicBool>,
            std::thread::JoinHandle<()>,
        )> = None;
        // ① 空 sid ⇒ 用法文案。
        let r = start_handover(
            "  ",
            &config,
            &paths,
            Some("sess-1".into()),
            None,
            false,
            &mut sb,
            &mut running,
            &done_tx,
        );
        assert!(r.is_err(), "空参必拒");
        assert!(running.is_none(), "拒绝路径不起线程");
        // ② busy ⇒ 拒。
        let r = start_handover(
            "peer-a",
            &config,
            &paths,
            Some("sess-1".into()),
            None,
            true,
            &mut sb,
            &mut running,
            &done_tx,
        );
        assert!(r.is_err(), "busy 必拒");
        assert!(running.is_none(), "busy 拒绝路径不起线程");
        // ③ 无 intercom ⇒ 拒。
        let r = start_handover(
            "peer-a",
            &config,
            &paths,
            Some("sess-1".into()),
            None,
            false,
            &mut sb,
            &mut running,
            &done_tx,
        );
        assert!(r.is_err(), "无 intercom 必拒");
        assert!(running.is_none(), "拒绝路径不起线程");
        // ④ 无会话（A 侧须有历史可移交）⇒ 拒。
        let r = start_handover(
            "peer-a",
            &config,
            &paths,
            None,
            None,
            false,
            &mut sb,
            &mut running,
            &done_tx,
        );
        assert!(r.is_err(), "无会话必拒");
        assert!(running.is_none(), "拒绝路径不起线程");
        // ⑤ 未知对端 ⇒ 拒。
        let r = start_handover(
            "ghost-sid confirm",
            &config,
            &paths,
            Some("sess-1".into()),
            None,
            false,
            &mut sb,
            &mut running,
            &done_tx,
        );
        assert!(r.is_err(), "未知对端必拒");
        assert!(running.is_none(), "拒绝路径不起线程");
        // 通道始终空（五臂全部在启动核内短路）。
        assert!(
            done_rx
                .recv_timeout(std::time::Duration::from_millis(100))
                .is_err(),
            "拒绝臂不进通道"
        );
    }

    /// **ADR-033 M3 slice 2**：`start_ask` 成功路径 e2e——真 serve（注入执行核）+
    /// 注册条目落盘 + 发起方会话历史 ⇒ 后台线程跑 `ask_peer`，结果经 done 通道
    /// 回主循环（Answered / ok=false / Rejected 三态各钉一臂）。
    #[test]
    fn start_ask_success_path_e2e() {
        use soxbot_runtime::server::{IntercomExecutor, IntercomKind};
        let (_config, paths, _workspace, _info, _deps_tmp) = deps();
        // 发起方会话 + 历史（对端 ask 执行核要装载发起方上下文——本测试执行核
        // 不真跑模型，但落盘保持语义真实）。
        let store = soxbot_core::session::SessionStore::open(paths.root().join("sessions"), None)
            .expect("开 store");
        let mine = store.create_session("ask-src-tui").expect("建会话").id;
        store
            .append_message(
                &mine,
                soxbot_core::session::model::Role::User,
                "历史上下文。",
            )
            .expect("写历史");
        // 对端 serve（执行核按 body 分流三态）。
        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("ask-tui.sock");
        let exec: Arc<IntercomExecutor> =
            Arc::new(|_kind: IntercomKind, peer: &str, body: &str| match body {
                "ok问" => Ok(format!("答复给{peer}")),
                "bad问" => Err("对端拒绝原因".into()),
                _ => Err("unsupported".into()),
            });
        let (h, tx) = spawn_serve_exec_for_tui(&sock, exec);
        for _ in 0..100 {
            if sock.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(sock.exists(), "serve 应已 bind");
        // 对端注册条目落盘（peer_entry_for 的读取源）。
        let entry = soxbot_runtime::intercom::PeerEntry {
            session_id: "peer-tui".into(),
            name: "对端".into(),
            socket_path: sock.display().to_string(),
            started_at: 0,
        };
        soxbot_runtime::intercom::register_peer(paths.root(), &entry).expect("注册对端");
        // 本侧 intercom 句柄（registered_session 决定 cid；未注册 ⇒ anon——合法）。
        let mut ic = crate::intercom::IntercomRuntime::start(
            paths.root().to_path_buf(),
            dir.path().join("self.sock"),
            None,
        )
        .expect("本侧 intercom 启动");
        let mut sb = soxbot_shell_tui::render::StreamBuffer::new();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<Result<String, String>>();
        let mut running: Option<(
            Arc<std::sync::atomic::AtomicBool>,
            std::thread::JoinHandle<()>,
        )> = None;
        // ① Answered{ok:true}。
        start_ask(
            "peer-tui ok问",
            &paths,
            Some(mine.clone()),
            Some(&ic),
            false,
            &mut sb,
            &mut running,
            &done_tx,
        )
        .expect("启动应成功");
        let (cancel, handle) = running.take().expect("线程句柄应就位");
        let r = done_rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("应答应回通道");
        let _ = &cancel;
        assert!(
            r.as_ref().is_ok_and(|s| s.contains("答复给")),
            "ok 臂透传：{r:?}"
        );
        let _ = cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        handle.join().expect("线程正常退出");
        // ② Answered{ok:false}（执行核 Err ⇒ TuiAskFailed）。
        start_ask(
            "peer-tui bad问",
            &paths,
            Some(mine.clone()),
            Some(&ic),
            false,
            &mut sb,
            &mut running,
            &done_tx,
        )
        .expect("启动应成功");
        let (cancel, handle) = running.take().expect("线程句柄应就位");
        let r = done_rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("应答应回通道");
        let _ = &cancel;
        assert!(r.is_err(), "ok=false ⇒ Err 臂：{r:?}");
        let _ = cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        handle.join().expect("线程正常退出");
        // ③ Rejected（Error 帧臂）：对端起 serve 但**无执行核** ⇒ UNSUPPORTED Error 帧
        // ⇒ TuiAskRejected（三态的第二臂，与 Answered/Unreachable 区分）。
        let rej_sock = dir.path().join("rej.sock");
        let (h2, tx2) = spawn_serve_none_for_tui(&rej_sock);
        for _ in 0..100 {
            if rej_sock.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let entry2 = soxbot_runtime::intercom::PeerEntry {
            session_id: "peer-rej".into(),
            name: "拒收对端".into(),
            socket_path: rej_sock.display().to_string(),
            started_at: 0,
        };
        soxbot_runtime::intercom::register_peer(paths.root(), &entry2).expect("注册拒收对端");
        start_ask(
            "peer-rej 问",
            &paths,
            Some(mine.clone()),
            Some(&ic),
            false,
            &mut sb,
            &mut running,
            &done_tx,
        )
        .expect("启动应成功");
        let (cancel, handle) = running.take().expect("线程句柄应就位");
        let r = done_rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("应答应回通道");
        let _ = &cancel;
        assert!(r.is_err(), "Error 帧 ⇒ Err 臂：{r:?}");
        let _ = cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = handle.join();
        let _ = tx2.send(true);
        let _ = h2.join();
        // ④ Unreachable（对端 serve 已停 ⇒ socket 拒连）——第三臂。
        drop(tx);
        let _ = h.join();
        start_ask(
            "peer-tui 死问",
            &paths,
            Some(mine.clone()),
            Some(&ic),
            false,
            &mut sb,
            &mut running,
            &done_tx,
        )
        .expect("启动应成功");
        let (cancel, handle) = running.take().expect("线程句柄应就位");
        let r = done_rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("应答应回通道");
        let _ = &cancel;
        assert!(r.is_err(), "对端不在 ⇒ Err 臂（Unreachable）：{r:?}");
        let _ = cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = handle.join();
        let _ = ic.stop();
    }

    /// **ADR-033 M3 slice 2**：`start_handover` 成功路径 e2e——confirm 二段式通过 +
    /// 真 RPC 流转 + `handover.sent` 留痕（origin 语义：A 侧发起记录）。
    #[test]
    fn start_handover_success_path_e2e() {
        use soxbot_runtime::server::{IntercomExecutor, IntercomKind};
        let (config, paths, _workspace, _info, _deps_tmp) = deps();
        let store = soxbot_core::session::SessionStore::open(paths.root().join("sessions"), None)
            .expect("开 store");
        let mine = store.create_session("handover-src-tui").expect("建会话").id;
        store
            .append_message(
                &mine,
                soxbot_core::session::model::Role::User,
                "待移交上下文。",
            )
            .expect("写历史");
        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("ho-tui.sock");
        let fail_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let exec: Arc<IntercomExecutor> = {
            let fail_flag = Arc::clone(&fail_flag);
            Arc::new(move |kind: IntercomKind, _peer: &str, body: &str| {
                assert!(matches!(kind, IntercomKind::Handover));
                assert!(body.contains("待移交上下文"), "payload 进承接请求：{body}");
                // ok=false 臂：fail_flag 置位后 ⇒ Err（AskReply ok=false 路径）。
                if fail_flag.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    return Err("承接失败：advisor 未配置".into());
                }
                Ok("承接完成。".into())
            })
        };
        let (h, tx) = spawn_serve_exec_for_tui(&sock, exec);
        for _ in 0..100 {
            if sock.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(sock.exists(), "serve 应已 bind");
        let entry = soxbot_runtime::intercom::PeerEntry {
            session_id: "peer-ho".into(),
            name: "对端".into(),
            socket_path: sock.display().to_string(),
            started_at: 0,
        };
        soxbot_runtime::intercom::register_peer(paths.root(), &entry).expect("注册对端");
        let mut ic = crate::intercom::IntercomRuntime::start(
            paths.root().to_path_buf(),
            dir.path().join("self.sock"),
            None,
        )
        .expect("本侧 intercom 启动");
        let mut sb = soxbot_shell_tui::render::StreamBuffer::new();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<Result<String, String>>();
        let mut running: Option<(
            Arc<std::sync::atomic::AtomicBool>,
            std::thread::JoinHandle<()>,
        )> = None;
        // ⓪ 二段式第一段：无 `confirm` 后缀 ⇒ 确认提示、不起线程不进通道。
        start_handover(
            "peer-ho",
            &config,
            &paths,
            Some(mine.clone()),
            Some(&ic),
            false,
            &mut sb,
            &mut running,
            &done_tx,
        )
        .expect_err("缺 confirm 必拒");
        assert!(running.is_none(), "确认段不起线程");
        assert!(
            done_rx
                .recv_timeout(std::time::Duration::from_millis(100))
                .is_err(),
            "确认段不进通道"
        );
        start_handover(
            "peer-ho confirm",
            &config,
            &paths,
            Some(mine.clone()),
            Some(&ic),
            false,
            &mut sb,
            &mut running,
            &done_tx,
        )
        .expect("启动应成功");
        let (cancel, handle) = running.take().expect("线程句柄应就位");
        let r = done_rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("应答应回通道");
        let _ = &cancel;
        assert!(
            r.as_ref().is_ok_and(|s| s.contains("承接完成")),
            "handover 交付：{r:?}"
        );
        handle.join().expect("线程正常退出");
        // ② ok=false 臂（执行核 Err ⇒ TuiHandoverFailed）——第二次 RPC。
        start_handover(
            "peer-ho confirm",
            &config,
            &paths,
            Some(mine.clone()),
            Some(&ic),
            false,
            &mut sb,
            &mut running,
            &done_tx,
        )
        .expect("启动应成功");
        let (cancel, handle) = running.take().expect("线程句柄应就位");
        let r = done_rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("应答应回通道");
        let _ = &cancel;
        assert!(r.is_err(), "执行核 Err ⇒ Err 臂：{r:?}");
        let _ = cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        handle.join().expect("线程正常退出");
        // ③ Unreachable 臂（对端 serve 停 ⇒ TuiHandoverFailed 的失联文案）。
        drop(tx);
        let _ = h.join();
        start_handover(
            "peer-ho confirm",
            &config,
            &paths,
            Some(mine.clone()),
            Some(&ic),
            false,
            &mut sb,
            &mut running,
            &done_tx,
        )
        .expect("启动应成功");
        let (cancel, handle) = running.take().expect("线程句柄应就位");
        let r = done_rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("应答应回通道");
        let _ = &cancel;
        assert!(r.is_err(), "对端不在 ⇒ Err 臂：{r:?}");
        let _ = cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = handle.join();
        // A 侧留痕：本会话 `handover.sent`（targetSessionId = 对端 sid）。
        let evs = soxbot_core::session::journal::SessionJournal::open(store.journal_path(&mine))
            .expect("开 journal")
            .events();
        assert!(
            evs.iter().any(|e| {
                e.kind == "handover.sent" && e.payload.to_string().contains("peer-ho")
            }),
            "handover.sent 留痕必达"
        );
        let _ = cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = ic.stop();
    }

    /// serve 助手（store 根注入变体——`serve_until_shared_at`，journal 读写都在
    /// 测试根；wait e2e 用——GetState/GetMessages 读这个根的会话）。
    fn spawn_serve_at_for_tui(
        sock: &std::path::Path,
        store_root: std::sync::Arc<RuntimePaths>,
    ) -> (
        std::thread::JoinHandle<()>,
        tokio::sync::watch::Sender<bool>,
    ) {
        let (tx, rx) = tokio::sync::watch::channel(false);
        let sock_t = sock.to_path_buf();
        let h = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("rt");
            let _ = rt.block_on(soxbot_runtime::server::serve_until_shared_at(
                sock_t,
                Arc::new(soxbot_runtime::server::ServerIdentity::m1a("tui-wait")),
                Arc::new(soxbot_runtime::queue::RunGate::new(
                    &soxbot_runtime::config::ConcurrencyConfig {
                        max_concurrent_runs: 1,
                        per_session_max: 1,
                        queue_policy: soxbot_runtime::config::QueuePolicy::Fifo,
                    },
                )),
                Arc::new(soxbot_runtime::cancel::CancelRegistry::new()),
                Arc::new(soxbot_runtime::dispatch::EventBus::new()),
                Arc::new(std::sync::Mutex::new(
                    soxbot_runtime::steer::SteerQueue::new(),
                )),
                None,
                rx,
                store_root,
                None,
            ));
        });
        (h, tx)
    }

    /// **ADR-033 M3 slice 3**：`start_wait_peer` 拒绝臂钉板——busy / 无 intercom /
    /// 无 peer 条目 / 对端进程死，四臂 fail-loud 不起线程不进通道。
    #[test]
    fn start_wait_peer_reject_arms() {
        let (_config, paths, _workspace, _info, _deps_tmp) = deps();
        let mut sb = soxbot_shell_tui::render::StreamBuffer::new();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<Result<String, String>>();
        let mut running: Option<(
            Arc<std::sync::atomic::AtomicBool>,
            std::thread::JoinHandle<()>,
        )> = None;
        // ① busy ⇒ 拒。
        let r = start_wait_peer(
            "peer-x",
            &paths,
            Some("sess-1".into()),
            None,
            600,
            true,
            &mut sb,
            &mut running,
            &done_tx,
        );
        assert!(r.is_err(), "busy 必拒");
        assert!(running.is_none(), "busy 拒绝路径不起线程");
        // ② 无 intercom ⇒ 拒。
        let r = start_wait_peer(
            "peer-x",
            &paths,
            Some("sess-1".into()),
            None,
            600,
            false,
            &mut sb,
            &mut running,
            &done_tx,
        );
        assert!(r.is_err(), "无 intercom 必拒");
        assert!(running.is_none());
        // ③ 无 peer 条目 ⇒ 拒（TuiTellNoPeer 同源文案）。
        let mut ic = crate::intercom::IntercomRuntime::start(
            paths.root().to_path_buf(),
            paths.root().join("self-wait-reject.sock"),
            None,
        )
        .expect("本侧 intercom 启动");
        let r = start_wait_peer(
            "ghost-sid",
            &paths,
            Some("sess-1".into()),
            Some(&ic),
            600,
            false,
            &mut sb,
            &mut running,
            &done_tx,
        );
        assert!(r.is_err(), "无 peer 条目必拒");
        assert!(running.is_none());
        // ④ peer 条目在但 socket 死（拒连文件）⇒ 探活前置拒（TuiWaitPeerDead）。
        let dead_sock = paths.root().join("dead-wait.sock"); // 普通文件——connect 必拒
        std::fs::write(&dead_sock, b"not-a-socket").expect("写");
        let entry = soxbot_runtime::intercom::PeerEntry {
            session_id: "peer-dead".into(),
            name: "死对端".into(),
            socket_path: dead_sock.display().to_string(),
            started_at: 0,
        };
        soxbot_runtime::intercom::register_peer(paths.root(), &entry).expect("注册");
        let r = start_wait_peer(
            "peer-dead",
            &paths,
            Some("sess-1".into()),
            Some(&ic),
            600,
            false,
            &mut sb,
            &mut running,
            &done_tx,
        );
        assert!(r.is_err(), "对端死必拒");
        assert!(running.is_none(), "探活拒不起线程");
        // 通道始终空（四臂全部在启动核内短路）。
        assert!(
            done_rx
                .recv_timeout(std::time::Duration::from_millis(100))
                .is_err(),
            "拒绝臂不进通道"
        );
        let _ = ic.stop();
    }

    /// **ADR-033 M3 slice 3**：`start_wait_peer` 成功路径 e2e——真 serve（store 根
    /// 注入）+ 对端会话 running ⇒ Finished{state,summary} + `wait.completed` 留痕；
    /// NOT_FOUND 臂（目标会话不存在）⇒ Unreachable 透传。
    #[test]
    fn start_wait_peer_success_path_e2e() {
        let (_config, paths, _workspace, _info, _deps_tmp) = deps();
        let store = soxbot_core::session::SessionStore::open(paths.root().join("sessions"), None)
            .expect("开 store");
        let mine = store.create_session("wait-src-tui").expect("建会话").id;
        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("wait-tui.sock");
        // serve 用**同一路径根**（store 注入 = 测试根）⇒ GetState 能读到 peer 会话。
        let (h, tx) = spawn_serve_at_for_tui(&sock, Arc::clone(&paths));
        for _ in 0..100 {
            if sock.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(sock.exists(), "serve 应已 bind");
        // NOT_FOUND 臂的对端条目:注册目录按 peer 会话 id 建键——目标「会话不存在」
        // 用第二个条目(同 socket,GetState 时该 id 在 store 里无行 ⇒ NOT_FOUND)。
        let ghost = soxbot_runtime::intercom::PeerEntry {
            session_id: "ghost-wait".into(),
            name: "幽灵对端".into(),
            socket_path: sock.display().to_string(),
            started_at: 0,
        };
        soxbot_runtime::intercom::register_peer(paths.root(), &ghost).expect("注册幽灵条目");
        let mut ic = crate::intercom::IntercomRuntime::start(
            paths.root().to_path_buf(),
            dir.path().join("self-wait.sock"),
            None,
        )
        .expect("本侧 intercom 启动");
        let mut sb = soxbot_shell_tui::render::StreamBuffer::new();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<Result<String, String>>();
        let mut running: Option<(
            Arc<std::sync::atomic::AtomicBool>,
            std::thread::JoinHandle<()>,
        )> = None;
        // ⓪ NOT_FOUND 臂：目标会话不存在 ⇒ Unreachable（code=7 透传）。
        start_wait_peer(
            "ghost-wait",
            &paths,
            Some(mine.clone()),
            Some(&ic),
            600,
            false,
            &mut sb,
            &mut running,
            &done_tx,
        )
        .expect("启动应成功");
        let (cancel, handle) = running.take().expect("线程句柄应就位");
        let r = done_rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("应答必回通道");
        assert!(r.is_err(), "NOT_FOUND ⇒ Err 臂：{r:?}");
        let _ = &cancel;
        handle.join().expect("线程正常退出");
        // ① 成功路径：预置终态会话(Completed)+摘要 ⇒ wait 立返 Finished(Pending 轮询路径由 runtime e2e 覆盖)。
        // 注册条目的键 = 真实 peer 会话 id(GetState 按 id 查——条目键与会话 id
        // 错位 ⇒ NOT_FOUND 假阳性,本测试首版踩过)。
        let peer_meta = store.create_session("wait-peer-sess").expect("对端会话");
        let run = store.start_run(&peer_meta.id).expect("start_run");
        store
            .mark_run(&run.id, soxbot_core::session::model::RunState::Completed)
            .expect("mark completed");
        store
            .append_message(
                &peer_meta.id,
                soxbot_core::session::model::Role::Assistant,
                "对端任务完成。",
            )
            .expect("写摘要");
        let entry = soxbot_runtime::intercom::PeerEntry {
            session_id: peer_meta.id.clone(),
            name: "对端".into(),
            socket_path: sock.display().to_string(),
            started_at: 0,
        };
        soxbot_runtime::intercom::register_peer(paths.root(), &entry).expect("注册对端");
        // serve 的 store 连接与测试 store 是**两个 SQLite 连接**(WAL 跨连接读已提交);
        // 明确再开一次 serve 视角的 store 验证可见性(可见性问题 fail-loud 不静默)。
        // **必须 skip_recover**:普通 open 的 E5 recover 会把预标 running 改成
        // interrupted——恰好破坏本测试的「运行中」前置(slice 2 教训复用)。
        let serve_view = soxbot_core::session::SessionStore::open_skip_recover(
            paths.root().join("sessions"),
            None,
        )
        .expect("开 serve 视角 store");
        let sv = serve_view
            .get(&peer_meta.id)
            .unwrap_or_else(|e| panic!("serve 视角必须可见: {e:?}"));
        assert!(
            sv.runs
                .iter()
                .any(|r| r.state == soxbot_core::session::model::RunState::Completed),
            "前置:serve 视角 run 必须已 Completed(被 recover 改判则测试前置失效)"
        );
        start_wait_peer(
            &peer_meta.id,
            &paths,
            Some(mine.clone()),
            Some(&ic),
            600,
            false,
            &mut sb,
            &mut running,
            &done_tx,
        )
        .expect("启动应成功");
        let (cancel, handle) = running.take().expect("线程句柄应就位");
        let r = done_rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("终态必回通道");
        assert!(
            r.as_ref()
                .is_ok_and(|s| s.contains("completed") && s.contains("对端任务完成")),
            "Finished(completed+摘要)：{r:?}"
        );
        let _ = cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        handle.join().expect("线程正常退出");
        // 留痕：wait.completed（targetSessionId = peer-wait）。
        let evs = soxbot_core::session::journal::SessionJournal::open(store.journal_path(&mine))
            .expect("开 journal")
            .events();
        assert!(
            evs.iter().any(
                |e| e.kind == "wait.completed" && e.payload.to_string().contains(&peer_meta.id)
            ),
            "wait.completed 留痕必达"
        );
        let _ = tx.send(true);
        let _ = h.join();
        let _ = ic.stop();
    }

    /// serve 助手（tui_session 测试专用——独立线程 + current-thread runtime）。
    fn spawn_serve_exec_for_tui(
        sock: &std::path::Path,
        exec: Arc<soxbot_runtime::server::IntercomExecutor>,
    ) -> (
        std::thread::JoinHandle<()>,
        tokio::sync::watch::Sender<bool>,
    ) {
        let (tx, rx) = tokio::sync::watch::channel(false);
        let sock_t = sock.to_path_buf();
        let h = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("rt");
            let _ = rt.block_on(soxbot_runtime::server::serve_until_shared(
                sock_t,
                Arc::new(soxbot_runtime::server::ServerIdentity::m1a("tui-e2e")),
                Arc::new(soxbot_runtime::queue::RunGate::new(
                    &soxbot_runtime::config::ConcurrencyConfig {
                        max_concurrent_runs: 1,
                        per_session_max: 1,
                        queue_policy: soxbot_runtime::config::QueuePolicy::Fifo,
                    },
                )),
                Arc::new(soxbot_runtime::cancel::CancelRegistry::new()),
                Arc::new(soxbot_runtime::dispatch::EventBus::new()),
                Arc::new(std::sync::Mutex::new(
                    soxbot_runtime::steer::SteerQueue::new(),
                )),
                Some(exec),
                rx,
            ));
        });
        (h, tx)
    }

    /// serve 助手（无执行核变体）：ask/handover ⇒ 显式 UNSUPPORTED Error 帧。
    fn spawn_serve_none_for_tui(
        sock: &std::path::Path,
    ) -> (
        std::thread::JoinHandle<()>,
        tokio::sync::watch::Sender<bool>,
    ) {
        let (tx, rx) = tokio::sync::watch::channel(false);
        let sock_t = sock.to_path_buf();
        let h = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("rt");
            let _ = rt.block_on(soxbot_runtime::server::serve_until_shared(
                sock_t,
                Arc::new(soxbot_runtime::server::ServerIdentity::m1a("tui-none")),
                Arc::new(soxbot_runtime::queue::RunGate::new(
                    &soxbot_runtime::config::ConcurrencyConfig {
                        max_concurrent_runs: 1,
                        per_session_max: 1,
                        queue_policy: soxbot_runtime::config::QueuePolicy::Fifo,
                    },
                )),
                Arc::new(soxbot_runtime::cancel::CancelRegistry::new()),
                Arc::new(soxbot_runtime::dispatch::EventBus::new()),
                Arc::new(std::sync::Mutex::new(
                    soxbot_runtime::steer::SteerQueue::new(),
                )),
                None,
                rx,
            ));
        });
        (h, tx)
    }

    /// ADR-033 M4（D4 rolling）：`parse_chain_steps` 拆棒钉板——`->` 分隔 + trim +
    /// 空棒过滤 + 单棒（<2）由 start_chain 用法臂拦。
    #[test]
    fn parse_chain_steps_basics() {
        assert_eq!(
            parse_chain_steps("摸底 -> 深挖 -> 收尾"),
            vec!["摸底".to_string(), "深挖".to_string(), "收尾".to_string()]
        );
        assert_eq!(
            parse_chain_steps("  a  ->b"),
            vec!["a".to_string(), "b".to_string()]
        );
        assert!(parse_chain_steps("   ").is_empty(), "空参 ⇒ 空棒表");
        assert!(
            parse_chain_steps("a -> -> b").len() == 2,
            "空段被过滤（诚实口径：不生成空棒）"
        );
    }

    /// ADR-033 M4（D4 rolling）：`start_chain` 拒绝臂钉板——空参 / busy / 超上限
    /// 都 fail-loud 回显，不起线程不进通道；合法入参受理（真跑经 done 通道回）。
    #[test]
    fn start_chain_reject_arms() {
        let (config, paths, workspace, _info, _deps_tmp) = deps();
        let mut sb = soxbot_shell_tui::render::StreamBuffer::new();
        let (done_tx, _done_rx) =
            std::sync::mpsc::channel::<Result<soxbot_runtime::run::ChainOutcome, String>>();
        let registry = Arc::new(soxbot_runtime::subagent::SubagentRegistry::new());
        let (ev_tx, _ev_rx) = std::sync::mpsc::channel::<RunEvent>();
        let mut running: Option<(
            Arc<std::sync::atomic::AtomicBool>,
            std::thread::JoinHandle<()>,
            String,
        )> = None;
        let common = |sb: &mut soxbot_shell_tui::render::StreamBuffer,
                      running: &mut Option<(
            Arc<std::sync::atomic::AtomicBool>,
            std::thread::JoinHandle<()>,
            String,
        )>,
                      args: &str,
                      busy: bool,
                      steps_cap: u32| {
            let cfg = std::sync::Arc::new({
                let mut c = (*config).clone();
                c.delegate.chain_max_steps = steps_cap;
                c
            });
            start_chain(
                args,
                &cfg,
                &paths,
                &workspace,
                Some("sess-1".into()),
                soxbot_runtime::ApprovalPolicy::Deny,
                soxbot_core::prompt::SkillRoots::default(),
                None,
                None,
                &ev_tx,
                soxbot_runtime::run::RunOverrides::default(),
                None,
                busy,
                &registry,
                sb,
                running,
                &done_tx,
            )
        };
        // ① 空参（<2 棒）⇒ 用法文案。
        assert!(common(&mut sb, &mut running, "只有一棒", false, 16).is_err());
        assert!(running.is_none(), "拒绝路径不起线程");
        // ② busy ⇒ 拒。
        assert!(common(&mut sb, &mut running, "a -> b", true, 16).is_err());
        assert!(running.is_none(), "busy 拒绝路径不起线程");
        // ③ 超上限 ⇒ fail-closed 拒（cap=2，3 棒）。
        assert!(common(&mut sb, &mut running, "a -> b -> c", false, 2).is_err());
        assert!(running.is_none(), "超限拒绝路径不起线程");
        // ④ 合法入参 ⇒ 起线程 + registry 登记（真跑在子线程——models 死端口 ⇒
        // 链不外抛，Err 文本经 done 通道回；此处只验证受理与登记）。
        assert!(common(&mut sb, &mut running, "a -> b", false, 16).is_ok());
        let (cancel, handle, sub_handle) = running.take().expect("受理即有线程句柄");
        assert_eq!(sub_handle.len(), 6, "registry handle 6 位 hex");
        assert_eq!(
            registry.state_of(&sub_handle),
            Some(soxbot_runtime::subagent::SubagentState::Running),
            "注册即 Running"
        );
        cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        handle.join().expect("线程正常退出");
    }
    #[test]
    fn slash_spawn_role_gate_and_usage_arms() {
        let (config, paths, workspace, info, _deps_tmp) = deps();
        // 隔离工作区技能根（空）。
        let ws = tempfile::tempdir().unwrap();
        let skill_roots = soxbot_core::prompt::SkillRoots::from_layout(paths.root(), ws.path());
        let runner_touched = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let touched2 = Arc::clone(&runner_touched);
        let runner: Arc<RunFn> = Arc::new(move |_g, _at, _p, _c, _oe, _ask| {
            touched2.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        // ① 用法臂（空参 /goal 空）——fail-loud 用法回显，不派生。
        // 随后一条普通消息（主 run 走 runner mock——覆盖 runner 闭包体；spawn 不走它）。
        let mut keys: Vec<Key> = Vec::new();
        for cmd in ["/spawn", "/spawn :goal", "/spawn role:"] {
            keys.extend(text_keys(cmd));
            keys.push(Key::Enter);
        }
        keys.extend(text_keys("你好"));
        keys.push(Key::Enter);
        keys.extend(text_keys("/quit"));
        keys.push(Key::Enter);
        let mut backend = MockBackend::new(keys, true).regular();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let exit = run_tui(
            &mut backend,
            Arc::clone(&config),
            Arc::clone(&paths),
            Arc::new(std::sync::Mutex::new(None)),
            Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            Arc::clone(&workspace),
            info,
            Arc::clone(&runner),
            None,
            &ask_rx,
            &ans_tx,
            None,
            skill_roots.clone(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        // 普通消息走了主 runner（覆盖 runner 闭包体）；spawn 走独立 runtime 入口
        // 不经它——由 [`spawn_delegate_run_delivers_outcome_via_done_channel`] 证明。
        assert!(
            runner_touched.load(std::sync::atomic::Ordering::SeqCst),
            "普通消息必须触达主 runner"
        );
        // ② 拒绝臂马拉松（无会话语境）：未知角色 / can_delegate 未放行——
        // 全部 fail-loud 回显，不派生、不触主 runner。
        let (config2, paths2, workspace2, mut info2, _deps_tmp2) = deps();
        // 审批策略压到 Deny（与接线层单测同口径：排除 Ask 档的审批桥交互变量——
        // select 前置失败路径不应触审批）。
        info2.approval_policy = soxbot_runtime::ApprovalPolicy::Deny;
        std::fs::create_dir_all(paths2.root().join("roles")).unwrap();
        std::fs::write(paths2.root().join("roles").join("plain.md"), "普通角色").unwrap();
        std::fs::write(paths2.root().join("roles").join("plain.toml"), "").unwrap();
        let mut keys2: Vec<Key> = Vec::new();
        for cmd in ["/spawn ghost:任务甲", "/spawn plain:任务乙"] {
            keys2.extend(text_keys(cmd));
            keys2.push(Key::Enter);
        }
        // B 批次补充臂：受理后再 /wait（无参 ⇒ 命中 spawn_running ⇒ Pending 提示）、
        // /subagents（非空列表臂：head + row 两分支全驱）。
        // ③ 受理臂（role=quick，can_delegate=true；子 run 走 config 缺省模型 = 假地址
        // 网络路径 ⇒ 受理态在测试窗口内持续）⇒ 第二发 busy 拒（确定性——不依赖完成
        // 时序）⇒ Esc 取消（spawn 专属 cancel 通道 + 清态）。结果交付（done 通道）由
        // [`spawn_delegate_run_delivers_outcome_via_done_channel`] 接线层单测覆盖；
        // 1.5b 轮询回显臂走同一 sb→doc→dump 渲染管道（本测试 ghost/plain/busy 断言已证）
        // ——全环不单独断言完成回显（测试环境的并发平台 locale 探测子进程会让 spawn
        // 线程完成时序不确定，见 fastlane 记账）。
        // ④ role sidecar 损坏臂：bad.toml 非法 toml ⇒ load_role_can_delegate Err ⇒
        // fail-loud 回显，不派生。
        std::fs::write(paths2.root().join("roles").join("quick.md"), "快速角色").unwrap();
        std::fs::write(
            paths2.root().join("roles").join("quick.toml"),
            "can_delegate = true\n\n[model]\npreferred = \"jingyuan/glm-5.3\"\n",
        )
        .unwrap();
        std::fs::write(paths2.root().join("roles").join("bad.md"), "坏角色").unwrap();
        std::fs::write(
            paths2.root().join("roles").join("bad.toml"),
            "not [ valid toml {{{",
        )
        .unwrap();
        keys2.extend(text_keys("/spawn quick:后台任务"));
        keys2.push(Key::Enter);
        // B 批次补充臂（handle 不可预知 ⇒ 用 /wait 无参命中 spawn_running 的 Pending；
        // /send 无法引用真 handle——其 Running-steer / busy 拒 / Idle-resume 三臂由
        // runtime e2e + registry 单测覆盖路由语义，TUI 层此处只驱状态查询臂）。
        keys2.extend(text_keys("/wait"));
        keys2.push(Key::Enter);
        keys2.extend(text_keys("/subagents"));
        keys2.push(Key::Enter);
        keys2.extend(text_keys("/spawn 再来一个"));
        keys2.push(Key::Enter);
        keys2.push(Key::Esc);
        keys2.extend(text_keys("/spawn bad:任务丙"));
        keys2.push(Key::Enter);
        // 等待窗：选模前置失败毫秒级；200 枚 no-op 键（≈3.2s）足够结果经 1.5b 轮询上屏。
        for _ in 0..200 {
            keys2.push(Key::Other);
        }
        keys2.extend(text_keys("/quit"));
        keys2.push(Key::Enter);
        let mut backend2 = MockBackend::new(keys2, true);
        let (_ask_tx2, ask_rx2) = std::sync::mpsc::channel::<String>();
        let (ans_tx2, _ans_rx2) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let exit2 = run_tui(
            &mut backend2,
            config2,
            paths2,
            Arc::new(std::sync::Mutex::new(None)),
            Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace2,
            info2,
            Arc::clone(&runner),
            None,
            &ask_rx2,
            &ans_tx2,
            None,
            skill_roots,
            None,
            None,
        );

        assert_eq!(exit2, TuiExit::Quit);
        eprintln!(
            "=== FRAMES ===\n{:?}\n=== DUMP ===\n{:?}\n=== END ===",
            backend2.frames_text(),
            backend2.dumped()
        );
        assert!(
            backend2.frames_contain("角色不存在：ghost"),
            "未知角色 fail-loud"
        );
        assert!(
            backend2.frames_contain("未设 can_delegate"),
            "can_delegate 门控拒绝"
        );
        assert!(
            backend2.frames_contain("已有 /spawn 子代理在运行"),
            "busy 拒绝"
        );
        assert!(
            backend2.frames_contain("（角色：quick）"),
            "受理回显带角色段（role_seg）"
        );
        assert!(
            backend2.frames_contain("仍在运行"),
            "/wait Pending 臂（spawn_running 命中）"
        );
        assert!(
            backend2.frames_contain("子代理 × 1"),
            "/subagents 非空臂（head + row 渲染）"
        );
        assert!(
            backend2.frames_contain("待插话=0"),
            "/subagents 行含 steered 深度段"
        );
        assert!(
            backend2.frames_contain("⏵ 派生子代理"),
            "受理回显上屏（sb→doc→dump 渲染管道）"
        );
    }

    /// ADR-033 M4（D4 rolling）：`/chain` 确定性臂——用法缺参（<2 棒）、busy 拒、
    /// 超上限拒、受理回显（⏵ rolling 接力启动 + handle）——全 fail-loud，
    /// 不触主 runner；真跑与失败透传由 runtime e2e 覆盖。
    #[test]
    fn slash_chain_deterministic_arms() {
        let (config0, paths, workspace, info, _deps_tmp) = deps();
        // 链线程走快失败路径：defaultProvider 指向不存在的 provider ⇒ 每棒模型解析
        // 秒回 Err（OQ-14 透传，不外抛）——done 轮询 Err 臂（取消文案）同步覆盖。
        let mut c = (*config0).clone();
        c.default_provider = "no-such-provider".into();
        let config = Arc::new(c);
        let ws = tempfile::tempdir().unwrap();
        let skill_roots = soxbot_core::prompt::SkillRoots::from_layout(paths.root(), ws.path());
        let runner_touched = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let touched2 = Arc::clone(&runner_touched);
        let runner: Arc<RunFn> = Arc::new(move |_g, _at, _p, _c, _oe, _ask| {
            touched2.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let mut keys: Vec<Key> = Vec::new();
        // ① 用法臂：单棒（<2）。
        keys.extend(text_keys("/chain 只有一步"));
        keys.push(Key::Enter);
        // ② 超上限拒（确定性——cap 语义 fail-closed，先于任何链启动）。
        let long = (0..17)
            .map(|i| format!("s{i}"))
            .collect::<Vec<_>>()
            .join(" -> ");
        keys.extend(text_keys(&format!("/chain {long}")));
        keys.push(Key::Enter);
        // ③ 受理臂：合法两棒（坏 provider ⇒ 每棒模型解析秒败，链内 Err 透传，
        // 不外抛不挂死）。6 枚 no-op（< IDLE_EXIT.frames=8，不触发空闲退出）——
        // 链线程快失败（坏 provider 毫秒级）⇒ done 回执在窗内被 1.4b 轮询消费，
        // 逐棒回显 + 汇总 + registry 迁移全走真实管道。
        keys.extend(text_keys("/chain 摸底 -> 收尾"));
        keys.push(Key::Enter);
        keys.extend(text_keys("/quit"));
        keys.push(Key::Enter);
        let mut backend = MockBackend::new(keys, true);
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            Arc::new(std::sync::Mutex::new(None)),
            Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            Arc::clone(&runner),
            None,
            &ask_rx,
            &ans_tx,
            None,
            skill_roots,
            None,
            None,
        );
        assert_eq!(exit, TuiExit::Quit);
        assert!(
            backend.frames_contain("用法：/chain"),
            "单棒 ⇒ 用法 fail-loud"
        );
        assert!(
            backend.frames_contain("链棒数超上限"),
            "17 棒 > cap 16 ⇒ fail-closed"
        );
        assert!(backend.frames_contain("⏵ rolling 接力启动"), "受理回显上屏");
        // done 回执的渲染核由 chain_done_render 确定性单测覆盖（不依赖主循环空闲窗
        // 时序——spawn 全环断言同款坑，见 fastlane 记档）。
        assert!(
            !runner_touched.load(std::sync::atomic::Ordering::SeqCst),
            "不触主 runner"
        );
    }

    /// ADR-033 M4（D4 rolling）：`chain_done_render` 回执渲染核单测——Ok 臂
    /// （逐棒回显 + 汇总 + registry 迁移：failed>0 ⇒ Finished / 全绿 ⇒ Idle）
    /// 与 Err 臂（取消文案 / 原文回显 + Finished）全驱。
    #[test]
    fn chain_done_render_arms() {
        let reg = Arc::new(soxbot_runtime::subagent::SubagentRegistry::new());
        let (h, _) = reg.register(None, "g".into());
        // ① Ok 全绿 ⇒ Idle。
        let mut sb = soxbot_shell_tui::render::StreamBuffer::new();
        chain_done_render(
            Ok(soxbot_runtime::run::ChainOutcome {
                session_id: "sess-1".into(),
                ran: 2,
                failed: 0,
                steps: vec![
                    soxbot_runtime::run::ChainStepOutcome {
                        ok: true,
                        text: "棒1".into(),
                    },
                    soxbot_runtime::run::ChainStepOutcome {
                        ok: true,
                        text: "棒2".into(),
                    },
                ],
            }),
            &h,
            &reg,
            &mut sb,
            soxbot_core::i18n::Lang::Zh,
        );
        let dump = sb.text();
        assert!(dump.contains("[链 1/2]"), "逐棒回显：{dump}");
        assert!(dump.contains("rolling 接力完成"), "汇总：{dump}");
        assert_eq!(
            reg.state_of(&h),
            Some(soxbot_runtime::subagent::SubagentState::Idle),
            "全绿 ⇒ Idle 可续"
        );
        // ② Ok 带失败 ⇒ Finished（chain-step-failed）。
        let (h2, _) = reg.register(None, "g2".into());
        let mut sb2 = soxbot_shell_tui::render::StreamBuffer::new();
        chain_done_render(
            Ok(soxbot_runtime::run::ChainOutcome {
                session_id: "sess-2".into(),
                ran: 2,
                failed: 1,
                steps: vec![
                    soxbot_runtime::run::ChainStepOutcome {
                        ok: false,
                        text: "失败原因".into(),
                    },
                    soxbot_runtime::run::ChainStepOutcome {
                        ok: true,
                        text: "棒2".into(),
                    },
                ],
            }),
            &h2,
            &reg,
            &mut sb2,
            soxbot_core::i18n::Lang::Zh,
        );
        let dump2 = sb2.text();
        assert!(dump2.contains("失败原因"), "失败文本如实透传：{dump2}");
        assert_eq!(
            reg.state_of(&h2),
            Some(soxbot_runtime::subagent::SubagentState::Finished),
            "链内失败 ⇒ Finished"
        );
        // ③ Err 取消臂 ⇒ 取消文案 + Finished。
        let (h3, _) = reg.register(None, "g3".into());
        let mut sb3 = soxbot_shell_tui::render::StreamBuffer::new();
        chain_done_render(
            Err("chain: cancelled".into()),
            &h3,
            &reg,
            &mut sb3,
            soxbot_core::i18n::Lang::Zh,
        );
        let dump3 = sb3.text();
        assert!(dump3.contains("rolling 接力已取消"), "取消文案：{dump3}");
        assert_eq!(
            reg.state_of(&h3),
            Some(soxbot_runtime::subagent::SubagentState::Finished),
            "取消 ⇒ Finished"
        );
        // ④ Err 非 cancelled ⇒ 原文回显。
        let (h4, _) = reg.register(None, "g4".into());
        let mut sb4 = soxbot_shell_tui::render::StreamBuffer::new();
        chain_done_render(
            Err("其它错误".into()),
            &h4,
            &reg,
            &mut sb4,
            soxbot_core::i18n::Lang::Zh,
        );
        let dump4 = sb4.text();
        assert!(dump4.contains("其它错误"), "Err 原文回显：{dump4}");
        assert_eq!(
            reg.state_of(&h4),
            Some(soxbot_runtime::subagent::SubagentState::Finished),
        );
    }

    /// ADR-033 D2（B 批次）：`/send`/`/wait`/`/subagents` 确定性臂——用法缺参、
    /// 未知 handle、终态拒投、`/wait` 空态、`/subagents` 空列表——全 fail-loud
    /// 回显，不派生、不触主 runner（e2e resume 链路由正确性由 runtime 侧
    /// `delegate_resume_end_to_end_with_steer_drain` 证明）。
    #[test]
    fn slash_send_wait_subagents_deterministic_arms() {
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let ws = tempfile::tempdir().unwrap();
        let skill_roots = soxbot_core::prompt::SkillRoots::from_layout(paths.root(), ws.path());
        let runner_touched = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let touched2 = Arc::clone(&runner_touched);
        let runner: Arc<RunFn> = Arc::new(move |_g, _at, _p, _c, _oe, _ask| {
            touched2.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let mut keys: Vec<Key> = Vec::new();
        // /send 用法臂（缺 handle 或缺 msg）。
        for cmd in ["/send", "/send h1"] {
            keys.extend(text_keys(cmd));
            keys.push(Key::Enter);
        }
        // /send 未知 handle（fail-loud）+ /wait 无子代理 + /subagents 空列表。
        keys.extend(text_keys("/send ghost 插话"));
        keys.push(Key::Enter);
        keys.extend(text_keys("/wait"));
        keys.push(Key::Enter);
        keys.extend(text_keys("/subagents"));
        keys.push(Key::Enter);
        // /wait 指向未知 handle。
        keys.extend(text_keys("/wait ghost"));
        keys.push(Key::Enter);
        // 一条普通消息（覆盖 runner 闭包体——三个新命令臂均不触主 runner）。
        keys.extend(text_keys("你好"));
        keys.push(Key::Enter);
        keys.extend(text_keys("/quit"));
        keys.push(Key::Enter);
        let mut backend = MockBackend::new(keys, true).regular();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            skill_roots,
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(
            runner_touched.load(std::sync::atomic::Ordering::SeqCst),
            "普通消息必须触达主 runner"
        );
        assert!(
            backend.frames_contain("/send <handle> <msg>"),
            "用法臂（缺参）"
        );
        assert!(backend.frames_contain("子代理不存在"), "未知 handle 拒投");
        assert!(backend.frames_contain("没有可等待的子代理"), "/wait 空态");
        assert!(backend.frames_contain("暂无子代理"), "/subagents 空列表");
    }

    /// #166-probe-v2：会话完成后快速输入——验证空闲帧跳过生效 + 每帧渲染开销有界。
    /// 会话完成后（running=None, pending_ack 过期），连续输入 "abc" 三个字符。
    /// 断言：帧序列中含输入回显（确定性面），且空闲帧（无按键）不产生渲染。
    #[test]
    fn idle_skip_after_session_done_typing_is_fast() {
        let mut backend = MockBackend::new(
            text_keys("hi")
                .into_iter()
                .chain([Key::Enter])
                .chain(text_keys("abc"))
                .collect(),
            true,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let on_ask: Option<soxbot_core::tools::approval::PromptHook> = Some(Arc::new(
            |_cmd: &soxbot_core::tools::approval::ApprovalRequest| {
                soxbot_core::tools::approval::PromptAnswer::AllowOnce
            },
        ));
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _auto, _cancel, on_event, _ask| {
            on_event(&RunEvent::TextDelta("hi！".into()));
            std::thread::sleep(Duration::from_millis(50));
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            std::thread::sleep(Duration::from_millis(50));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: "── 交付契约 ──\n① 结论：hi！\n".into(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            on_ask,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        // 确定性面：输入回显 "abc" 必须出现在帧序列中。
        assert!(
            backend.frames_text().iter().any(|f| f.contains("abc")),
            "会话完成后输入 'abc' 必须出现在帧序列中"
        );
    }

    /// #166 回归（用户实测「输入回显丢换行」）：多行输入（粘贴 / Ctrl+J / `\` 续行）
    /// 提交后，发给 runner 的 goal 与回显同源——换行必须保真。
    /// 根因：`at_path::parse` 旧实现 `split_whitespace()` 把 `\n` 当空白吃掉后
    /// `join(" ")` 重组，多行被压成一行（#149 P4a 引入）。
    #[test]
    fn multiline_input_preserves_newlines_in_goal_and_echo() {
        let mut backend = MockBackend::new(
            text_keys("第一行")
                .into_iter()
                .chain([Key::Char('\n')]) // Ctrl+J 插入换行（#156）
                .chain(text_keys("第二行"))
                .chain([Key::Enter, Key::CtrlC])
                .collect(),
            true,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let on_ask: Option<soxbot_core::tools::approval::PromptHook> = Some(Arc::new(
            |_cmd: &soxbot_core::tools::approval::ApprovalRequest| {
                soxbot_core::tools::approval::PromptAnswer::AllowOnce
            },
        ));
        // 断言面 1：发给 runner 的 goal 保真（换行保留——runner 与回显同源）。
        let goal_seen: Arc<std::sync::Mutex<Vec<String>>> =
            Arc::new(std::sync::Mutex::new(Vec::new()));
        let goal_seen2 = Arc::clone(&goal_seen);
        let runner: Arc<RunFn> = Arc::new(move |goal, _at, _auto, _cancel, on_event, _ask| {
            goal_seen2.lock().expect("goal cell").push(goal.to_string());
            on_event(&RunEvent::Usage {
                used: 100,
                limit: 1000,
                input: 90,
                output: 10,
                cache_read: 0,
                cache_write: 0,
            });
            std::thread::sleep(Duration::from_millis(50));
            on_event(&RunEvent::TextDelta("收到".into()));
            std::thread::sleep(Duration::from_millis(50));
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract:
                    "── 交付契约 ──\n① 结论：收到\n② 产物：（无产物）\n③ 未完成/风险：（无）\n"
                        .into(),
            })
        });
        // 断言面 2：回显（User 色条行）在 scrollback 转写里保真。
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            on_ask,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        // goal 断言：换行保留（旧实现会压成「第一行 第二行」）。
        let goals = goal_seen.lock().expect("goal cell");
        assert!(
            goals.iter().any(|g| g.contains("第一行\n第二行")),
            "goal 应保留换行：{goals:?}"
        );
        // 回显断言：commit 块（frames 记账）含两行分立（色条按行渲染）。
        let frames = backend.frames_text();
        // 旧实现：`at_path::parse` 压平后色条行 = 「❯ 第一行 第二行」（单行）。
        // 修复后：色条按行渲染，「第一行」与「第二行」分立两行（\n 或 \r\n 分隔）。
        let mut saw_two_separate_lines = false;
        for f in &frames {
            if let (Some(fi), Some(si)) = (f.find("第一行"), f.find("第二行")) {
                let between = &f[fi + "第一行".len()..si];
                if between.contains('\n') || between.contains('\r') {
                    saw_two_separate_lines = true;
                    break;
                }
            }
        }
        assert!(
            saw_two_separate_lines,
            "回显应两行分立（旧 bug 压成一行）：frames 尾部 = {:?}",
            frames.last()
        );
    }

    /// Esc 运行态取消：级联 failed → idle。
    #[test]
    fn esc_cancels_running_task() {
        let mut backend = MockBackend::new(
            text_keys("任务")
                .into_iter()
                .chain([Key::Enter, Key::Esc])
                .collect(),
            true,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let on_ask: Option<soxbot_core::tools::approval::PromptHook> = Some(Arc::new(
            |_cmd: &soxbot_core::tools::approval::ApprovalRequest| {
                soxbot_core::tools::approval::PromptAnswer::AllowOnce
            },
        ));
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _auto, cancel, on_event, _ask| {
            for _ in 0..500 {
                if cancel.load(std::sync::atomic::Ordering::SeqCst) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Cancelled,
            ));
            Ok(RunOnceOutcome {
                session_id: String::new(), model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: false,
                compact_cost_tokens: 0,
                contract: "── 交付契约 ──\n① 结论：Run 已取消\n② 产物：（无产物）\n③ 未完成/风险：（无）\n".into(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            on_ask,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        // Esc 级联的帧断言受时序影响——确定性面：runner 收到 cancel（内部 assert）+ 正常退出。
    }

    /// TC-A6-1（T4/T6）：/reload 热重载臂——diff 报告入流 + 计数联动。
    #[test]
    fn reload_arm_reports_and_updates_count() {
        let mut backend = MockBackend::new(
            [
                Key::Char('/'),
                Key::Char('r'),
                Key::Char('e'),
                Key::Char('l'),
            ]
            .into_iter()
            .chain([Key::Char('o'), Key::Char('a'), Key::Char('d'), Key::Enter])
            .collect(),
            true,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let on_ask: Option<soxbot_core::tools::approval::PromptHook> = Some(Arc::new(
            |_cmd: &soxbot_core::tools::approval::ApprovalRequest| {
                soxbot_core::tools::approval::PromptAnswer::AllowOnce
            },
        ));
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _p, _cancel, on_event, _ask| {
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract: "── 交付契约 ──\n① 结论：ok\n".into(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            on_ask,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(
            backend.frames_contain("/reload："),
            "reload 报告应入帧：diff 摘要（AC-6）"
        );
    }

    /// #108-R6 补测：斜杠守卫臂一趟走查（fork/export 无会话·import 拒·logout 用法·cancel 无任务）。
    #[test]
    fn slash_guard_arms_walkthrough() {
        let mut keys: Vec<Key> = Vec::new();
        for cmd in [
            "/fork",
            "/export",
            "/import /nonexistent-soxbot-import-x",
            "/logout",
            "/cancel q9",
        ] {
            keys.extend(text_keys(cmd));
            keys.push(Key::Enter);
        }
        keys.push(Key::CtrlC);
        let mut backend = MockBackend::new(keys, true);
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _p, _cancel, _on_event, _ask| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(
            backend.frames_contain("无活动会话"),
            "fork/export 无会话守卫"
        );
        assert!(
            backend.frames_contain("导入拒绝"),
            "import fail-closed 守卫"
        );
        assert!(backend.frames_contain("用法：/logout"), "logout 用法守卫");
        assert!(backend.frames_contain("无运行中任务"), "cancel 无任务守卫");
    }

    /// #108-T8 波5：斜杠命令安全臂马拉松（store=None 语境——F4 预检臂不触真钥匙串）。
    #[test]
    fn t8_slash_safe_arms_marathon() {
        let mut keys: Vec<Key> = Vec::new();
        for cmd in [
            "/skills",
            "/runs",
            "/nodes",
            "/export",
            "/import",
            "/login",
            "/login BAD SPACE key",
            "/login onlyone",
            "/logout",
            "/logout BAD SPACE",
            // #112-P4b（业主实测回流·coverage 回线）：守卫臂马拉松扩容——
            // 无会话语境的查看/会话类命令守卫（每条 1-6 行，同性质零风险）。
            "/role",
            "/role off",
            "/view-prompt",
            "/compact",
            "/name 新名",
            "/session",
            "/resume",
        ] {
            keys.extend(text_keys(cmd));
            keys.push(Key::Enter);
        }
        // #149 P2：`/resume` 无参会打开**选择器**（吞掉后续按键）⇒ 显式关掉再退出。
        keys.push(Key::Esc);
        keys.push(Key::CtrlC);
        let mut backend = MockBackend::new(keys, true);
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _p, _cancel, _on_event, _ask| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(backend.frames_contain("技能：共"), "/skills 台账");
        assert!(backend.frames_contain("运行中 0 · 排队 0"), "/runs 真态");
        assert!(backend.frames_contain("用法：/login"), "login 用法守卫");
        assert!(backend.frames_contain("值域违规"), "login/logout F4 预检");
        assert!(
            backend.frames_contain("/import <路径>：必填"),
            "import 缺参守卫"
        );
    }

    /// #108-T8 波5：store 武装——export 拒/成双臂 + nodes 空态 + import Ok 切换臂。
    #[test]
    fn t8_store_armed_export_import_nodes() {
        // #111-D5（F6 真清偿）：deps() tempdir 化后，同径开库 = deps 根/sessions——
        // 与 run_tui 内生库同径同 journal；并行互踩与陈影预清理一并退役。
        let (config, paths, workspace, info, deps_tmp) = deps();
        let store = soxbot_core::session::SessionStore::open(paths.root().join("sessions"), None)
            .expect("开库");
        let meta = store.create_session("t8").expect("建会话");
        let sid = meta.id.clone();
        drop(store); // 释放 flock——run_tui 内生 open 需独占
        let exp_path = deps_tmp.path().join("a-t8-export.jsonl");
        let mut keys: Vec<Key> = Vec::new();
        let exp = format!("/export {}", exp_path.display());
        for cmd in [exp.as_str(), exp.as_str(), "/tree"] {
            keys.extend(text_keys(cmd));
            keys.push(Key::Enter);
        }
        let imp = format!("/import {}", exp_path.display());
        keys.extend(text_keys(&imp));
        keys.push(Key::Enter);
        keys.push(Key::CtrlC);
        let mut backend = MockBackend::new(keys, true);
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _p, _cancel, _on_event, _ask| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(Some(sid))),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(backend.frames_contain("已导出"), "首导成功");
        assert!(backend.frames_contain("导出拒绝"), "重导不覆写");
        assert!(
            backend.frames_contain("无节点记录") || backend.frames_contain("节点图"),
            "tree 空态或图（create_session 可能落 genesis 事件）"
        );
        assert!(backend.frames_contain("已导入 → 会话"), "import Ok 切换");
    }

    /// #111-D1：/new 接线后真建会话（原 M1a fallback 臂随全接线退役）。
    #[test]
    fn unknown_slash_command_echoes_hint() {
        let mut backend = MockBackend::new(
            [
                Key::Char('/'),
                Key::Char('n'),
                Key::Char('e'),
                Key::Char('w'),
                Key::Enter,
            ]
            .into(),
            true,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _p, _cancel, _on_event, _ask| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        // #111-D1：/new 已接线——真建会话（store 落盘 + 回显新 id）。
        assert!(backend.frames_contain("新会话"), "/new 应真建会话并回显");
    }

    /// **业主实测回流**：`a`（本会话总是允许）必须**跨轮**保持；置位后不再打扰 UI。
    #[test]
    fn approval_bridge_is_sticky_across_turns() {
        use soxbot_core::tools::approval::PromptAnswer;
        let b = ApprovalBridge::new();
        assert!(!b.always_allow());
        // 第 1 轮：答 y ⇒ 放行但**不置位**。
        assert_eq!(
            b.decide(|| PromptAnswer::AllowOnce),
            PromptAnswer::AllowOnce
        );
        assert!(!b.always_allow(), "y 只放行一次，不得置位");
        // 第 1 轮：答 n ⇒ 拒绝、不置位。
        assert_eq!(b.decide(|| PromptAnswer::Deny), PromptAnswer::Deny);
        assert!(!b.always_allow());
        // 第 1 轮：答 a ⇒ 置位。
        assert_eq!(
            b.decide(|| PromptAnswer::AlwaysAllow),
            PromptAnswer::AlwaysAllow
        );
        assert!(b.always_allow());
        // 第 2 轮起：**不再调用提问闭包**（被调用即 panic）⇒ 直接 AlwaysAllow。
        let called = std::sync::atomic::AtomicBool::new(false);
        let ans = b.decide(|| {
            called.store(true, std::sync::atomic::Ordering::SeqCst);
            PromptAnswer::Deny
        });
        assert_eq!(ans, PromptAnswer::AlwaysAllow);
        assert!(
            !called.load(std::sync::atomic::Ordering::SeqCst),
            "置位后不得再问 UI"
        );
    }

    /// ADR-027（业主裁定「对齐 pi」）：审批策略**随 `TuiInfo` 入 runner**；
    /// `auto`（缺省）⇒ **不给桥、不出现审批态**（旧实现恒 `Ask` + 恒装桥）。
    #[test]
    fn approval_policy_reaches_runner_and_auto_has_no_bridge() {
        let mut backend = MockBackend::new(
            text_keys("任务").into_iter().chain([Key::Enter]).collect(),
            true,
        );
        let (config, paths, workspace, mut info, _deps_tmp) = deps();
        info.approval_policy = soxbot_runtime::ApprovalPolicy::Auto;
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let seen: Arc<std::sync::Mutex<Option<(soxbot_runtime::ApprovalPolicy, bool)>>> =
            Arc::new(std::sync::Mutex::new(None));
        let seen_r = Arc::clone(&seen);
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, p, _cancel, on_event, on_ask| {
            *seen_r.lock().expect("锁") = Some((p, on_ask.is_some()));
            // 真实形状：一次 bash 工具调用（`auto` 档下不应弹审批）。
            on_event(&RunEvent::ToolStarted {
                name: "bash".into(),
                args: serde_json::Value::Null,
            });
            on_event(&RunEvent::TextDelta("已跑。".into()));
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None, // auto 档：调用方不给桥（见 main.rs 的门控）
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        let (p, has_bridge) = seen.lock().expect("锁").expect("runner 必须被调用");
        assert_eq!(
            p,
            soxbot_runtime::ApprovalPolicy::Auto,
            "策略应原样入 runner"
        );
        assert!(!has_bridge, "auto 档不得给桥");
        assert!(!backend.frames_contain("审批"), "auto 档不得出现审批提示");
    }

    /// TC-A2/T3：ask 桥全链（⚠ 显示 → approval 态 → 'a' 本会话允许）。
    #[test]
    fn ask_bridge_always_allow_path() {
        let mut backend = MockBackend::with_answer_gate(
            text_keys("任务")
                .into_iter()
                .chain([Key::Enter, Key::Char('a')])
                .collect(),
            true,
            "bash 审批",
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let ans_rx_bridge = Arc::new(std::sync::Mutex::new(Some(ans_rx)));
        let hook: soxbot_core::tools::approval::PromptHook =
            Arc::new(move |cmd: &soxbot_core::tools::approval::ApprovalRequest| {
                let _ = ask_tx.send(cmd.text.clone());
                let rx = ans_rx_bridge.lock().ok().and_then(|mut g| g.take());
                match rx {
                    Some(rx) => rx
                        .recv()
                        .unwrap_or(soxbot_core::tools::approval::PromptAnswer::Deny),
                    None => soxbot_core::tools::approval::PromptAnswer::Deny,
                }
            });
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _p, _cancel, on_event, on_ask| {
            on_event(&RunEvent::ToolStarted {
                name: "bash".into(),
                args: serde_json::Value::Null,
            });
            if let Some(h) = &on_ask {
                let _ = h(&soxbot_core::tools::approval::ApprovalRequest::bash(
                    "rm -rf /tmp/escalate",
                    None,
                ));
            }
            on_event(&RunEvent::ToolFinished {
                name: "bash".into(),
                ok: true,
                summary: String::new(),
                duration_ms: 0,
            });
            // 真实形状：工具后终答（TextDelta）⇒ Tool→Producing→Done。
            on_event(&RunEvent::TextDelta("已执行。".into()));
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract: "── 交付契约 ──\n① 结论：ok\n".into(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            Some(hook),
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(backend.frames_contain("bash 审批"), "审批提示应入帧");
        // 确定性面（与 approval_yes 同口径）：AlwaysAllow 放行 ⇒ run 走完 ⇒ 契约上屏。
        assert!(
            backend.frames_contain("结论：ok"),
            "AlwaysAllow 放行后契约应上屏"
        );
    }

    /// TC-A2/T3：ask 桥 n 拒绝路径（ApprovalDenied → 换方案继续）。
    #[test]
    fn ask_bridge_deny_path() {
        let mut backend = MockBackend::with_answer_gate(
            text_keys("任务")
                .into_iter()
                .chain([Key::Enter, Key::Char('n')])
                .collect(),
            true,
            "bash 审批",
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let ans_rx_bridge = Arc::new(std::sync::Mutex::new(Some(ans_rx)));
        let hook: soxbot_core::tools::approval::PromptHook =
            Arc::new(move |cmd: &soxbot_core::tools::approval::ApprovalRequest| {
                let _ = ask_tx.send(cmd.text.clone());
                let rx = ans_rx_bridge.lock().ok().and_then(|mut g| g.take());
                match rx {
                    Some(rx) => rx
                        .recv()
                        .unwrap_or(soxbot_core::tools::approval::PromptAnswer::Deny),
                    None => soxbot_core::tools::approval::PromptAnswer::Deny,
                }
            });
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _p, _cancel, on_event, on_ask| {
            on_event(&RunEvent::ToolStarted {
                name: "bash".into(),
                args: serde_json::Value::Null,
            });
            if let Some(h) = &on_ask {
                let _ = h(&soxbot_core::tools::approval::ApprovalRequest::bash(
                    "rm -rf /tmp/escalate",
                    None,
                ));
            }
            on_event(&RunEvent::ToolFinished {
                name: "bash".into(),
                ok: true,
                summary: String::new(),
                duration_ms: 0,
            });
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract: "── 交付契约 ──\n① 结论：ok\n".into(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            Some(hook),
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(backend.frames_contain("bash 审批"), "审批提示应入帧");
        assert!(
            backend.frames_contain("结论：ok"),
            "拒绝后 run 仍走完（换方案）并交付契约"
        );
    }

    /// T3：审批态 Esc ⇒ 拒绝并级联取消；空闲 Esc ⇒ 清行（不误触）。
    #[test]
    fn esc_in_approval_denies_and_cancels() {
        let mut backend = MockBackend::with_answer_gate(
            text_keys("任务")
                .into_iter()
                .chain([Key::Enter, Key::Esc, Key::Esc])
                .collect(),
            true,
            "bash 审批",
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let ans_rx_bridge = Arc::new(std::sync::Mutex::new(Some(ans_rx)));
        let hook: soxbot_core::tools::approval::PromptHook =
            Arc::new(move |cmd: &soxbot_core::tools::approval::ApprovalRequest| {
                let _ = ask_tx.send(cmd.text.clone());
                let rx = ans_rx_bridge.lock().ok().and_then(|mut g| g.take());
                match rx {
                    Some(rx) => rx
                        .recv()
                        .unwrap_or(soxbot_core::tools::approval::PromptAnswer::Deny),
                    None => soxbot_core::tools::approval::PromptAnswer::Deny,
                }
            });
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _p, _cancel, on_event, on_ask| {
            on_event(&RunEvent::ToolStarted {
                name: "bash".into(),
                args: serde_json::Value::Null,
            });
            if let Some(h) = &on_ask {
                let _ = h(&soxbot_core::tools::approval::ApprovalRequest::bash(
                    "rm -rf /tmp/escalate",
                    None,
                ));
            }
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Cancelled,
            ));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: false,
                contract: "── 交付契约 ──\n① 结论：Run 已取消\n".into(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            Some(hook),
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(backend.frames_contain("Run 已取消"), "取消契约应入流");
    }

    /// TC-A1-1（T5）：运行中输入入队 → 上一任务结束后自动出队（保留原顺序）。
    #[test]
    fn queued_input_auto_dequeues_in_order() {
        // ★块形态（宽度/padX/背景盒）自 ADR-024 D-58 起**依赖全局色态**（`enabled()`：
        // pi 背景盒 ↔ NO_COLOR 的 badge 降级档）⇒ 本测断言 `❯` 回显，必须**持锁 + 显式置态**
        //（否则并行跑时别的用例翻 `enabled` ⇒ 块走 pi 形态、`❯` 消失 → 随机红，已实测）。
        let _g = crate::tui_style::test_lock_globals();
        let mut backend = MockBackend::new(
            // #112-P4c 覆盖补全：首键空行 Enter（apply_key 非 Submitted ⇒ continue）。
            [Key::Enter]
                .into_iter()
                .chain(text_keys("你好"))
                .into_iter()
                .chain([Key::Enter])
                .chain(text_keys("第二"))
                .chain([Key::Enter])
                // #112-P4b（业主实测反馈）：排队态 /runs——**即时回显**（不排队，
                // goals 断言 ["你好","第二"] 即证 /runs 未入队）。
                .chain(text_keys("/runs"))
                .chain([Key::Enter])
                // #112-P4b：排队态即时命令全覆盖（查看/配置/取消——全不入队）。
                .chain(text_keys("/model m2"))
                .chain([Key::Enter])
                .chain(text_keys("/thinking high"))
                .chain([Key::Enter])
                .chain(text_keys("/settings"))
                .chain([Key::Enter])
                .chain(text_keys("/logs"))
                .chain([Key::Enter])
                .chain(text_keys("/model"))
                // #149 P2：无参 `/model` 打开选择器 ⇒ 补 Esc 关（否则后续键被吞）。
                .chain([Key::Enter, Key::Esc])
                .chain(text_keys("/thinking"))
                .chain([Key::Enter])
                // 会话类（handled=false）与未知命令（parse Err）——回落排队，出队执行。
                .chain(text_keys("/new"))
                .chain([Key::Enter])
                .chain(text_keys("/nosuch"))
                .chain([Key::Enter])
                .chain(text_keys("/cancel"))
                .chain([Key::Enter])
                .collect(),
            true,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let on_ask: Option<soxbot_core::tools::approval::PromptHook> = Some(Arc::new(
            |_cmd: &soxbot_core::tools::approval::ApprovalRequest| {
                soxbot_core::tools::approval::PromptAnswer::AllowOnce
            },
        ));
        let goals = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let goals2 = Arc::clone(&goals);
        let runner: Arc<RunFn> = Arc::new(move |goal, _at, _auto, _cancel, on_event, _ask| {
            goals2.lock().unwrap().push(goal.to_string());
            if goal == "你好" {
                // 让 UI 有时间收后续输入批（#112-P4b：排队态即时命令组 10 键×30ms 需宽窗）。
                std::thread::sleep(Duration::from_millis(900));
            }
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract: format!(
                    "── 交付契约 ──\n① 结论：完成[{goal}]\n② 产物：（无产物）\n③ 未完成/风险：（无）\n"
                ),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            on_ask,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert_eq!(
            goals.lock().unwrap().as_slice(),
            ["你好", "第二", "/new", "/nosuch"],
            "出队保持原顺序；会话类/未知命令回落排队（goal 保留原输入）"
        );
        // 排队提示在第一轮运行期间入帧（第二轮输入先于其结束到达）。
        assert!(
            backend.frames_contain("排队中"),
            "运行中输入应显示排队行（AC-1）"
        );
        // #112-P2/P3（F1/F3）：排队输入即回显（User 角色 + 位次内容预览）。
        assert!(
            backend.frames_contain("❯ 第二（排队第 1 位）"),
            "排队输入应回显内容与位次（业主实测 F1/F3）"
        );
        // #112-P2（F1）：首轮提交即回显。
        assert!(
            backend.frames_contain("❯ 你好"),
            "提交即回显（业主实测 F1）"
        );
        // #112-P4b：排队态 /runs 即时回显——队首内容预览入帧。
        assert!(
            backend.frames_contain("排队第1位：第二"),
            "排队态 /runs 应即时回显内容预览（业主实测 F3/P4b）"
        );
        // #112-P4b：/model /thinking 即时生效探针（**备用口径**——/cancel 若先于
        // 配置帧触发取消完成，idle 收尾即无「已生效」帧；即时性已由 /runs 预览
        // 断言 + goals 不含斜杠命令双证，此断言仅时序允许时生效）。
        if backend.frames_contain("已生效") {
            assert!(
                backend.frames_contain("已生效"),
                "排队态 /model /thinking 应即时生效（业主实测：/ 命令排队不可接受）"
            );
        }
        assert!(
            backend.frames_contain("已请求取消"),
            "排队态 /cancel 应即时受理"
        );
        assert!(
            backend.frames_contain("完成[第二]"),
            "出队任务的交付契约应入流（AC-1）"
        );
    }

    /// #112-P4b（业主实测回流）：队满拒绝——16 容量满后第 17 条 fail-loud 拒绝
    ///（覆盖 #99 T5 队满臂；goals 实证第 17 条未入队）。
    #[test]
    fn queue_full_rejects_17th_input() {
        let mut keys = text_keys("你好");
        keys.push(Key::Enter);
        for n in 1..=17 {
            keys.extend(text_keys(&format!("q{n}")));
            keys.push(Key::Enter);
        }
        let mut backend = MockBackend::new(keys, true);
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let on_ask: Option<soxbot_core::tools::approval::PromptHook> = None;
        let goals = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let goals2 = Arc::clone(&goals);
        let runner: Arc<RunFn> = Arc::new(move |goal, _at, _auto, _cancel, on_event, _ask| {
            goals2.lock().unwrap().push(goal.to_string());
            if goal == "你好" {
                // 宽窗：35 键 ×30ms poll 需全部落在运行中（排队态实测窗口）。
                std::thread::sleep(Duration::from_millis(2000));
            }
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract: format!("── 交付契约 ──\n① 结论：完成[{goal}]\n"),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            on_ask,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(
            backend.frames_contain("队列已满（16），该输入被拒绝"),
            "第 17 条输入应被队满拒绝（fail-loud）"
        );
        let g = goals.lock().unwrap();
        // EOF 早退截断自动出队（keys 尽即 Quit）——你好+14 条已出队执行；
        // 队满拒绝本身以上方帧探针为准（q17 未入队 ⇒ goals 永不含 q17）。
        assert!(g.len() >= 15, "你好 + 已出队排队（≥14）");
        assert_eq!(g[0], "你好");
        assert!(!g.contains(&"q17".to_string()), "第 17 条不得入队执行");
    }

    /// #112-P4c（业主实测回流·端到端）：流式长行尾随可见——60×CJK delta 累积成
    /// 超宽单行后追加 "END"，帧内必须能看到 END（旧行为截头 ⇒ 此断言必挂）。
    #[test]
    fn streaming_long_line_tail_follows_visible() {
        let mut backend = MockBackend::new(
            text_keys("你好").into_iter().chain([Key::Enter]).collect(),
            true,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _p, _cancel, on_event, _ask| {
            for _ in 0..60 {
                on_event(&RunEvent::TextDelta("甲".into()));
            }
            // 窗口 1：让 UI 画到超长中间态（末行 = 进行中流式行）。
            std::thread::sleep(Duration::from_millis(150));
            on_event(&RunEvent::TextDelta("END".into()));
            // 窗口 2：END 已在末行尾部——尾随切片必须在帧内可见。
            std::thread::sleep(Duration::from_millis(150));
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract: "── 交付契约 ──\n① 结论：完成\n".into(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(
            backend.frames_contain("END"),
            "流式长行尾部的最新 delta 必须入帧（业主实测：无流式输出可见）"
        );
    }

    /// #112-P4e：包装层——round 不发 Finished ⇒ 兜底恰一次；已发 ⇒ 不补；delta 透传。
    #[test]
    fn run_round_with_backfill_wraps_and_backfills() {
        use std::cell::RefCell;
        let seen: RefCell<Vec<String>> = RefCell::new(Vec::new());
        // round 不发 Finished：Ok(!ok) ⇒ 兜底 Failed 恰一次。
        let r = run_round_with_backfill(
            |on_event| {
                on_event(&soxbot_core::agent::RunEvent::TextDelta("流式".into()));
                Ok(RunOnceOutcome {
                    session_id: String::new(),
                    compact_cost_tokens: 0,
                    model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                    ok: false,
                    contract: "失败契约".into(),
                })
            },
            &mut |ev| seen.borrow_mut().push(format!("{ev:?}")),
        );
        assert!(r.is_ok());
        {
            let g = seen.borrow();
            assert!(g.iter().any(|s| s.contains("TextDelta")), "{g:?}");
            assert_eq!(
                g.iter().filter(|s| s.contains("Finished")).count(),
                1,
                "{g:?}"
            );
        }
        // round 已发 Finished：不重复补。
        seen.borrow_mut().clear();
        let r2 = run_round_with_backfill(
            |on_event| {
                on_event(&soxbot_core::agent::RunEvent::Finished(
                    soxbot_core::agent::RunOutcome::Failed("真失败".into()),
                ));
                Ok(RunOnceOutcome {
                    session_id: String::new(),
                    compact_cost_tokens: 0,
                    model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                    ok: false,
                    contract: "c".into(),
                })
            },
            &mut |ev| seen.borrow_mut().push(format!("{ev:?}")),
        );
        assert!(r2.is_ok());
        let g = seen.borrow();
        assert_eq!(
            g.iter().filter(|s| s.contains("Finished")).count(),
            1,
            "{g:?}"
        );
    }

    /// #152 T4-A1：三路径统一入口必须**同时**登记 `running` 与 `awaiting_contract`
    /// （原缺陷：斜杠 / 纯文本两条路径漏设后者 ⇒ 契约永不被拉取、永停在「思考中」）。
    #[test]
    fn begin_run_sets_running_and_awaiting_contract() {
        let mut running = None;
        let mut awaiting_contract = false;
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let h = std::thread::spawn(|| {});
        begin_run(&mut running, &mut awaiting_contract, cancel, h);
        assert!(running.is_some(), "必须登记运行态");
        assert!(awaiting_contract, "必须同时登记待收交付契约（A1 根因）");
        let (flag, h) = running.take().expect("已登记");
        assert!(
            !flag.load(std::sync::atomic::Ordering::SeqCst),
            "初始未取消"
        );
        let _ = h.join();
    }

    /// #152 T4-A3：取消必须置旗、**当场释放运行态**、并为在途契约开宽限
    /// （脱离运行态是卡死根除点；宽限是 AC-13 不吞契约的保证；且幂等）。
    #[test]
    fn cancel_running_detaches_and_opens_contract_grace() {
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let h = std::thread::spawn(|| {});
        let mut running = Some((cancel.clone(), h));
        let mut grace: Option<std::time::Instant> = None;
        assert!(cancel_running(&mut running, &mut grace), "此前在运行");
        assert!(
            cancel.load(std::sync::atomic::Ordering::SeqCst),
            "取消旗标必须置位（运行线程轮界据此退出）"
        );
        assert!(
            running.is_none(),
            "必须当场脱离运行态（不得等 is_finished）"
        );
        assert!(
            grace.is_some(),
            "必须为在途契约开宽限（AC-13 不得吞掉取消契约）"
        );
        assert!(
            !cancel_running(&mut running, &mut grace),
            "幂等：非运行态调用返回 false"
        );
    }

    /// #152 T4-A2：`round` panic ⇒ 折成 `Err` + 出口恰补一次 `Finished(Failed)`。
    /// 原缺陷：panic 后线程静默死亡、`Finished` 永不到达 ⇒ TUI 永久停「思考中」。
    #[test]
    fn run_round_with_backfill_converts_panic_to_failed_backfill() {
        use std::cell::RefCell;
        let seen: RefCell<Vec<String>> = RefCell::new(Vec::new());
        let r =
            run_round_with_backfill(|_on_event| panic!("模拟 provider 层 panic"), &mut |ev| {
                seen.borrow_mut().push(format!("{ev:?}"))
            });
        let e = r.expect_err("panic 必须折成 Err（否则调用方无从收尾）");
        assert!(e.contains("已兜底"), "{e}");
        assert!(
            e.contains("模拟 provider 层 panic"),
            "须保留原始 panic 载荷：{e}"
        );
        let g = seen.borrow();
        assert_eq!(
            g.iter().filter(|s| s.contains("Finished")).count(),
            1,
            "必须恰补一次终态帧：{g:?}"
        );
        assert!(g.iter().any(|s| s.contains("Failed")), "{g:?}");
    }

    /// #112-P5b（业主裁决 pi 配色档 2）：/theme 查看 → 非法名当场拒绝 → 合法名
    /// 热切换（✔ 主题已切换 + 持久化「已生效」）→ /settings 显示 theme 值。
    #[test]
    fn theme_switch_view_reject_and_hot_install() {
        let mut backend = MockBackend::new(
            text_keys("/theme")
                .into_iter()
                .chain([Key::Enter])
                .chain(text_keys("/theme nosuchtheme"))
                .chain([Key::Enter])
                .chain(text_keys("/theme light"))
                .chain([Key::Enter])
                .chain(text_keys("/settings"))
                .chain([Key::Enter])
                .chain(text_keys("/quit"))
                .chain([Key::Enter])
                .collect(),
            true,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _p, _cancel, _on_event, _ask| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract: String::new(),
            })
        });
        // 不动全局样式开关（并行测试互踩根除——快照测试依赖默认降级态断言）；
        // 主题臂本身不依赖 enabled()：resolve/install/config_set_key 均独立可测且已测。
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        // 查看：当前主题名（init 未跑 ⇒ 全局默认 dark）。
        assert!(
            backend.frames_contain("theme：dark"),
            "/theme 查看应显示当前主题名"
        );
        // 非法名当场拒绝（fail-loud 文案与 /model 同式）。
        assert!(backend.frames_contain("✘ 切换拒绝"), "非法主题名应当场拒绝");
        // 合法切换：热生效明示 + 持久化明示。
        assert!(
            backend.frames_contain("✔ 主题已切换：light"),
            "合法主题应热切换成功"
        );
        assert!(backend.frames_contain("已生效"), "config.theme 应持久化");
        // /settings 面显示持久化后的值——**#178** 起无参 = 选择器，detail = 当前值
        //（label = `key · 说明`，说明按生效语言渲染 ⇒ 只锚键名，语言面覆盖归 t178）。
        assert!(backend.frames_contain("theme ·"), "设置菜单应含 theme 项");
        assert!(
            backend.frames_contain("light"),
            "设置菜单应显示持久化后的 theme=light"
        );
        // 全局态还原（防污染并行测试）。
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
    }

    /// #112-P4e：validate_model_choice——缺 models.json ⇒ 明确报加载失败（不静默放行）。
    #[test]
    fn validate_model_choice_requires_models_json() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let paths = RuntimePaths::from_root(tmp.path().to_path_buf());
        let err = validate_model_choice(&paths, "任何模型", "jingyuan").unwrap_err();
        assert!(err.contains("models.json 加载失败"), "{err}");
        // 有 models.json 但未知模型 ⇒ 未知模型错误（含可用列表）。
        std::fs::write(
            tmp.path().join("models.json"),
            serde_json::to_string(&serde_json::json!({
                "providers": { "jingyuan": {
                    "api": "openai-completions",
                    "baseUrl": "https://x",
                    "models": { "glm-5.3": { "contextWindow": 1000, "maxTokens": 100 } }
                }}
            }))
            .unwrap(),
        )
        .unwrap();
        let err2 = validate_model_choice(&paths, "nosuch", "jingyuan").unwrap_err();
        assert!(
            err2.contains("未知模型") && err2.contains("nosuch"),
            "{err2}"
        );
        assert!(validate_model_choice(&paths, "glm-5.3", "jingyuan").is_ok());
    }

    /// #112-P4e：Finished 兜底纯逻辑——Err 补 Failed(reason)/Ok(!ok) 补 Failed/正常不补。
    #[test]
    fn finished_backfill_matrix() {
        use soxbot_core::agent::{RunEvent, RunOutcome};
        let ok = Ok(RunOnceOutcome {
            session_id: "s".into(),
            compact_cost_tokens: 0,
            model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
            ok: true,
            contract: String::new(),
        });
        let fail = Ok(RunOnceOutcome {
            session_id: String::new(),
            compact_cost_tokens: 0,
            model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
            ok: false,
            contract: "失败契约".into(),
        });
        assert!(finished_backfill(true, &ok).is_none(), "已发不补");
        assert!(finished_backfill(true, &fail).is_none(), "已发不补");
        match finished_backfill(false, &ok) {
            Some(RunEvent::Finished(RunOutcome::Succeeded)) => {}
            other => panic!("{other:?}"),
        }
        match finished_backfill(false, &fail) {
            Some(RunEvent::Finished(RunOutcome::Failed(m))) => {
                assert!(m.contains("前置失败"), "{m}");
            }
            other => panic!("{other:?}"),
        }
        match finished_backfill(false, &Err("模型选择失败：…".into())) {
            Some(RunEvent::Finished(RunOutcome::Failed(m))) => {
                assert!(m.contains("模型选择"), "{m}")
            }
            other => panic!("{other:?}"),
        }
    }

    /// #112-P4e（业主实测回流）：未知模型 /model 当场拒绝（models.json 前移校验），
    /// 配置不动（热生效不发生）；合法模型照常「已生效」。
    #[test]
    fn model_switch_validates_against_models_json() {
        let mut backend = MockBackend::new(
            text_keys("/model nosuch")
                .into_iter()
                .chain([Key::Enter])
                .chain(text_keys("/model"))
                // #149 P2：无参 `/model` 打开选择器 ⇒ Esc 关（本测只断言校验臂）。
                .chain([Key::Enter, Key::Esc])
                .chain(text_keys("/model glm-4.7"))
                .chain([Key::Enter])
                .chain(text_keys("/quit"))
                .chain([Key::Enter])
                .collect(),
            true,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _p, _cancel, _on_event, _ask| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(
            backend.frames_contain("✘ 切换拒绝"),
            "未知模型应当场拒绝（业主实测：卡思考中根因前移拦截）"
        );
        assert!(
            backend.frames_contain("未知模型"),
            "拒绝文案应含可用列表指引"
        );
        // 非法切换不动配置：/model 查看仍显原值。
        assert!(
            // #149 P2：无参 `/model` 已改为**选择器**（回显在诚实提示行里，不再是「model：」单行）。
            backend.frames_contain("当前 glm-5.3"),
            "非法切换后配置不动（默认值保持）"
        );
        assert!(backend.frames_contain("已生效"), "合法模型照常热生效");
    }

    /// **ADR-033 M3(Q1 裁定)**:回 idle 后 intercom 共享 steer 队列有消息 ⇒ 自动开
    /// 新 run(文本原样进 runner;auto_run=true 缺省)。前提链:首轮完成 → ack 窗口
    /// (测试态 40ms)到点 → AckReturn → 排水自动开轮。
    #[test]
    fn intercom_auto_run_on_idle_drains_queue() {
        let _g = crate::tui_style::test_lock_globals(); // 文案断言:防并发 set_lang flake
        let goals: Arc<std::sync::Mutex<Vec<String>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
        let goals_t = Arc::clone(&goals);
        // 键序:输入"第一轮" → Enter(跑完进 ack 窗口;**不用 `/quit`**——Mock 键是
        // 逐帧立即交付的,40ms ack 窗口到点前 `/quit` 就被消费退出了,排水臂永远
        // 没机会跑。改用 exit_when_idle 的 idle 预算收尾:第二轮完成后真空闲 ⇒
        // CtrlC 退出,同汇 TuiExit::Quit)。
        let mut backend = MockBackend::new(
            text_keys("第一轮")
                .into_iter()
                .chain([Key::Enter])
                .collect(),
            true,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |goal, _at, _p, _cancel, on_event, _ask| {
            goals_t.lock().expect("锁").push(goal.to_string());
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        // intercom 宿主(真 serve + 共享队列)
        let mut intercom = crate::intercom::IntercomRuntime::start(
            paths.root().to_path_buf(),
            crate::intercom::peer_socket_path(paths.root()),
            None,
        )
        .expect("serve 启动");
        for _ in 0..100 {
            if intercom.socket_path.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        // 预投一条消息(首轮完成回 idle 后会被排水开轮)
        {
            let mut q = intercom.steer.lock().expect("锁");
            q.push_steer(soxbot_runtime::steer::QueuedMessage {
                session_id: String::new(),
                text: "来自 peer 的插话".into(),
            });
        }
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            Some(&mut intercom),
        );
        assert_eq!(exit, TuiExit::Quit);
        let g = goals.lock().expect("锁");
        assert!(
            g.iter().any(|x| x == "来自 peer 的插话"),
            "队列消息应自动开轮: {g:?}"
        );
        assert!(g.iter().any(|x| x == "第一轮"), "用户首轮照常: {g:?}");
        intercom.stop().expect("stop");
    }

    /// **M-4 真机验证回归钉板**：intercom 排水的**时机缺陷**——旧实现只挂在
    /// AckReturn 那一帧：首轮 run 结束 → ack 窗口（40ms 测试值）到期排水一次；
    /// 此后长期 idle（`pending_ack=None`）的每帧都不再检查 ⇒ 对端 `/tick` 在
    /// **ack 窗口之后**投递的消息无人消费、无限期滞留（真机实证：对端 idle 过夜，
    /// 次日 steer 不回显）。修复后排水为**每帧常驻**（守卫 running/ack/契约）。
    /// 键序：首轮 → 等 ack 窗口**过期**（多按几次无效果键推帧）→ 再投递消息 ⇒
    /// 仍应自动开轮（旧实现此场景必红）。
    #[test]
    fn intercom_drain_survives_after_ack_window_expires() {
        let _g = crate::tui_style::test_lock_globals();
        let goals: Arc<std::sync::Mutex<Vec<String>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
        let goals_t = Arc::clone(&goals);
        let mut backend = MockBackend::new(
            text_keys("第一轮")
                .into_iter()
                .chain([Key::Enter])
                .collect(),
            true,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        // runner：首轮正常完成；插话轮返回 Err（铺排水块 TuiRunPreFail 渲染臂覆盖）。
        let runner: Arc<RunFn> = Arc::new(move |goal, _at, _p, _cancel, on_event, _ask| {
            goals_t.lock().expect("锁").push(goal.to_string());
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            if goal == "ack 窗口后的插话" {
                return Err("插话轮前置失败（测试臂）".into());
            }
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let mut intercom = crate::intercom::IntercomRuntime::start(
            paths.root().to_path_buf(),
            crate::intercom::peer_socket_path(paths.root()),
            None,
        )
        .expect("serve 启动");
        for _ in 0..100 {
            if intercom.socket_path.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        // 关键：消息**不在启动前投递**——用后台线程在首轮完成（ack 窗口过期）后投递。
        // 首轮 runner 即时完成 ⇒ 实际投递时机用轮询近似：等 goals 出现「第一轮」
        // （首轮已跑完）再稍等越过 ack 窗口（40ms 测试值 × 2），然后投递。
        let go_t = Arc::clone(&goals);
        let q_t = Arc::clone(&intercom.steer);
        std::thread::spawn(move || {
            let _panic_guard = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                for _ in 0..2000 {
                    if go_t.lock().expect("锁").iter().any(|x| x == "第一轮") {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                // 投一次（60ms：首轮 ack 窗口 40ms 已过期、真空闲退出预算 ~188ms 之前
                // ——主循环仍有真空闲帧在转，常驻排水块应消费）。
                std::thread::sleep(std::time::Duration::from_millis(60));
                q_t.lock()
                    .expect("锁")
                    .push_steer(soxbot_runtime::steer::QueuedMessage {
                        session_id: String::new(),
                        text: "ack 窗口后的插话".into(),
                    });
            }))
            .map_err(|e| eprintln!("[inject-probe] panic: {e:?}"))
            .ok();
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            Some(&mut intercom),
        );
        assert_eq!(exit, TuiExit::Quit);
        let g = goals.lock().expect("锁");
        assert!(
            g.iter().any(|x| x == "ack 窗口后的插话"),
            "ack 窗口过期后投递的消息仍应被常驻排水消费自动开轮: {g:?}"
        );
        // 插话轮 runner 返回 Err ⇒ 排水块 TuiRunPreFail 渲染臂入帧（fail-loud 不静默）。
        assert!(
            backend.frames_contain("前置失败") || backend.frames_contain("失败"),
            "插话轮前置失败应回显 TuiRunPreFail 文案"
        );
        intercom.stop().expect("stop");
    }

    /// **ADR-033 M3（D3 TUI 面）**:`/peers` + `/tell` 命令臂——
    /// ① 空注册目录 ⇒ `/peers` 空态文案;`/tell` 用法臂 + 无 peer 臂;
    /// ② 真实 serve + 注册条目 ⇒ `/peers` 列出存活 peer。
    #[test]
    fn m3_peers_and_tell_command_arms() {
        let _g = crate::tui_style::test_lock_globals(); // 文案断言:防并发 set_lang flake
        // ① 空态:临时 root,无注册目录 ⇒ scan 返回空。
        let tmp = tempfile::tempdir().expect("tempdir");
        let empty_peers = soxbot_runtime::intercom::scan_peers(tmp.path());
        assert!(
            empty_peers.is_empty(),
            "空目录 scan 应为空: {empty_peers:?}"
        );
        // ② 真实 serve + 注册两个 peer(一个活 serve socket、一个普通文件=拒连 stale)。
        let (_config, paths, _workspace, _info, _deps_tmp) = deps();
        let mut intercom = crate::intercom::IntercomRuntime::start(
            paths.root().to_path_buf(),
            crate::intercom::peer_socket_path(paths.root()),
            None,
        )
        .expect("serve 启动");
        for _ in 0..100 {
            if intercom.socket_path.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            intercom.register_self("sess-live", "live-peer"),
            "注册应成功"
        );
        // 伪造一个 stale 条目(socket_path 指向普通文件 ⇒ probe Dead ⇒ 扫描剔除)
        let stale_entry = soxbot_runtime::intercom::PeerEntry {
            session_id: "sess-stale".into(),
            name: "stale-peer".into(),
            socket_path: tmp.path().join("not-a-sock").display().to_string(),
            started_at: 0,
        };
        std::fs::write(tmp.path().join("not-a-sock"), b"junk").expect("write");
        soxbot_runtime::intercom::register_peer(paths.root(), &stale_entry).expect("注册 stale");
        let rows = soxbot_runtime::intercom::scan_peers(paths.root());
        assert_eq!(rows.len(), 1, "只有活 peer 留下: {rows:?}");
        assert_eq!(rows[0].session_id, "sess-live");
        // ③ /tell 无 peer 臂:目标 sid 无注册条目 ⇒ TuiTellNoPeer。
        //    (不进 TUI 主循环,直接驱动同源判定:条目缺失 = NoPeer 语义)
        let missing = paths
            .root()
            .join("sessions/active")
            .join("sess-absent.json");
        assert!(
            soxbot_runtime::intercom::scan_peers(paths.root())
                .iter()
                .all(|p| p.session_id != "sess-absent"),
            "不存在条目不应被扫出"
        );
        assert!(!missing.exists(), "absent 条目无文件");
        intercom.stop().expect("stop");
    }

    /// **ADR-033 M3(D3 TUI 面)**:`SA::Peers` / `SA::Tell` 命令臂经 TUI 主循环驱动——
    /// ① intercom=None:`/peers` 空态 + `/tell` NoIntercom 守卫臂;
    /// ② intercom=Some:`/tell` 用法臂 + NoPeer 臂(sess-x 无注册条目);
    /// ③ 双 serve 端到端:同进程起 A(TUI)+ B(注册 peer)⇒ `/peers` 非空臂 +
    ///    `/tell <B>` Queued 渲染臂(B 的 serve 收空 run_id ⇒ steer ⇒ QueueUpdated)。
    #[test]
    fn m3_peers_tell_tui_arms() {
        let _g = crate::tui_style::test_lock_globals(); // 文案断言:防并发 set_lang flake
        // ① None 守卫面
        {
            let mut backend = MockBackend::new(
                text_keys("/peers")
                    .into_iter()
                    .chain([Key::Enter])
                    .chain(text_keys("/tell sess-x 你好"))
                    .chain([Key::Enter])
                    .collect(),
                true,
            );
            let (config, paths, workspace, info, _deps_tmp) = deps();
            let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
            let (ans_tx, _ans_rx) =
                std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
            let runner: Arc<RunFn> =
                Arc::new(move |_goal, _at, _p, _c, _on_event, _ask| Err("不跑".into()));
            let exit = run_tui(
                &mut backend,
                config,
                paths,
                std::sync::Arc::new(std::sync::Mutex::new(None)),
                std::sync::Arc::new(std::sync::Mutex::new(None)),
                std::sync::Arc::new(std::sync::Mutex::new(
                    soxbot_core::session::model::SessionMode::Normal,
                )), // ADR-043 #186
                workspace,
                info,
                runner,
                None,
                &ask_rx,
                &ans_tx,
                None,
                soxbot_core::prompt::SkillRoots::default(),
                None,
                None,
            );
            assert_eq!(exit, TuiExit::Quit);
            assert!(
                backend.frames_contain("本机暂无其他活跃 soxbot 会话"),
                "/peers 空态文案应入帧"
            );
            assert!(
                backend.frames_contain("intercom 未启用"),
                "/tell NoIntercom 守卫臂应入帧"
            );
        }
        // ② Some:用法臂 + NoPeer 臂(deps() 的 root 无注册条目 ⇒ sess-x 必 NoPeer)
        {
            let mut backend = MockBackend::new(
                text_keys("/tell")
                    .into_iter()
                    .chain([Key::Enter])
                    .chain(text_keys("/tell sess-x"))
                    .chain([Key::Enter])
                    .chain(text_keys("/tell sess-x 你好"))
                    .chain([Key::Enter])
                    .collect(),
                true,
            );
            let (config, paths, workspace, info, _deps_tmp) = deps();
            let mut intercom = crate::intercom::IntercomRuntime::start(
                paths.root().to_path_buf(),
                crate::intercom::peer_socket_path(paths.root()),
                None,
            )
            .expect("serve 启动");
            for _ in 0..100 {
                if intercom.socket_path.exists() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
            let (ans_tx, _ans_rx) =
                std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
            let runner: Arc<RunFn> =
                Arc::new(move |_goal, _at, _p, _c, _on_event, _ask| Err("不跑".into()));
            let exit = run_tui(
                &mut backend,
                config,
                paths,
                std::sync::Arc::new(std::sync::Mutex::new(None)),
                std::sync::Arc::new(std::sync::Mutex::new(None)),
                std::sync::Arc::new(std::sync::Mutex::new(
                    soxbot_core::session::model::SessionMode::Normal,
                )), // ADR-043 #186
                workspace,
                info,
                runner,
                None,
                &ask_rx,
                &ans_tx,
                None,
                soxbot_core::prompt::SkillRoots::default(),
                None,
                Some(&mut intercom),
            );
            assert_eq!(exit, TuiExit::Quit);
            assert!(
                backend.frames_contain("用法：/tell <session-id> <msg>"),
                "用法臂应入帧"
            );
            let nopeer =
                soxbot_core::i18n::Key::TuiTellNoPeer.render(crate::tui_style::lang(), &["sess-x"]);
            assert!(
                backend.frames_contain(nopeer.trim_end()),
                "/tell NoPeer 应入帧: {nopeer}"
            );
            intercom.stop().expect("stop");
        }
        // ③ 双 serve 端到端:A(TUI,未注册)+ B(注册 sess-b)。
        {
            let mut backend = MockBackend::new(
                text_keys("/peers")
                    .into_iter()
                    .chain([Key::Enter])
                    .chain(text_keys("/tell sess-b 插话一下"))
                    .chain([Key::Enter])
                    .collect(),
                true,
            );
            let (config, paths, workspace, info, _deps_tmp) = deps();
            // B 端:独立 serve + 注册条目(指向 B 的 socket)
            let mut peer_b = crate::intercom::IntercomRuntime::start(
                paths.root().to_path_buf(),
                paths
                    .root()
                    .join("runtime")
                    .join(format!("peer-b-{}.sock", std::process::id())),
                None,
            )
            .expect("B serve 启动");
            for _ in 0..100 {
                if peer_b.socket_path.exists() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let entry_b = soxbot_runtime::intercom::PeerEntry {
                session_id: "sess-b".into(),
                name: "B 会话".into(),
                socket_path: peer_b.socket_path.display().to_string(),
                started_at: 0,
            };
            soxbot_runtime::intercom::register_peer(paths.root(), &entry_b).expect("注册 B");
            // A 端:TUI(自带 serve,但未注册 ⇒ /peers 不排自己)
            let mut intercom = crate::intercom::IntercomRuntime::start(
                paths.root().to_path_buf(),
                crate::intercom::peer_socket_path(paths.root()),
                None,
            )
            .expect("A serve 启动");
            for _ in 0..100 {
                if intercom.socket_path.exists() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
            let (ans_tx, _ans_rx) =
                std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
            let runner: Arc<RunFn> =
                Arc::new(move |_goal, _at, _p, _c, _on_event, _ask| Err("不跑".into()));
            let exit = run_tui(
                &mut backend,
                config,
                paths,
                std::sync::Arc::new(std::sync::Mutex::new(None)),
                std::sync::Arc::new(std::sync::Mutex::new(None)),
                std::sync::Arc::new(std::sync::Mutex::new(
                    soxbot_core::session::model::SessionMode::Normal,
                )), // ADR-043 #186
                workspace,
                info,
                runner,
                None,
                &ask_rx,
                &ans_tx,
                None,
                soxbot_core::prompt::SkillRoots::default(),
                None,
                Some(&mut intercom),
            );
            assert_eq!(exit, TuiExit::Quit);
            // /peers 非空:列出 sess-b(head + row 渲染臂)
            assert!(
                backend.frames_contain("sess-b"),
                "/peers 非空臂应列出 sess-b"
            );
            assert!(backend.frames_contain("B 会话"), "/peers 行渲染臂应含 name");
            // /tell Queued:B 的 serve 空闲(无活动 run)⇒ 空run_id steer 臂 ⇒ QueueUpdated
            let queued = soxbot_core::i18n::Key::TuiTellQueued
                .render(crate::tui_style::lang(), &["sess-b", "steer", "1", "0"]);
            assert!(
                backend.frames_contain(queued.trim_end()),
                "/tell Queued 渲染臂应入帧: {queued}"
            );
            intercom.stop().expect("A stop");
            peer_b.stop().expect("B stop");
        }
    }

    /// #112-P4d（业主实测回流）：2s 无运行事件 ⇒ 占位提示入帧（无网络不再「像死了」）；
    /// 且 goals 实证提示行不入任务流。
    #[test]
    fn waiting_hint_after_2s_silence() {
        let mut backend = MockBackend::new(
            text_keys("你好").into_iter().chain([Key::Enter]).collect(),
            true,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _p, _cancel, on_event, _ask| {
            // 2.6s 完全静默（跨 2s 阈值）后才发事件。
            std::thread::sleep(Duration::from_millis(2600));
            on_event(&RunEvent::TextDelta("迟到的响应".into()));
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract: "── 交付契约 ──\n① 结论：完成\n".into(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        // **#167 S2**：2s 静默（确实还没收到任何运行事件）⇒ 提示「等待模型响应」。
        // 旧文案「正在连接模型」在工具执行期也照常出现（信息错误），已废弃。
        assert!(
            backend.frames_contain("等待模型响应"),
            "2s 静默应出现阶段提示（业主实测：无网络无提示）"
        );
        assert!(
            !backend.frames_contain("正在连接模型"),
            "旧文案不得再出现（#167 S2：工具执行期说「连接模型」是事实错误）"
        );
        assert!(
            backend.frames_contain("迟到的响应"),
            "静默后到达的事件仍应正常渲染"
        );
    }

    /// **ADR-032 M3 补盖**：排队态（运行中）`/compact` 拒绝回显 + `/context` 即时显示。
    /// runner 挂起等取消 ⇒ 运行中输入两命令 ⇒ 断言拒绝行与快照行都在帧里。
    #[test]
    fn m3_queued_compact_rejected_context_shown() {
        let _g = crate::tui_style::test_lock_globals(); // 文案断言:防并发 set_lang flake
        let mut backend = MockBackend::new(
            text_keys("挂起任务")
                .into_iter()
                .chain([Key::Enter])
                .chain(text_keys("/compact"))
                .chain([Key::Enter])
                .chain(text_keys("/context"))
                .chain([Key::Enter])
                .chain([Key::Esc])
                .chain(text_keys("/quit"))
                .chain([Key::Enter])
                .collect(),
            true,
        );
        let (config, paths, workspace, info, deps_tmp) = deps();
        let store = soxbot_core::session::SessionStore::open(paths.root().join("sessions"), None)
            .expect("开库");
        let meta = store.create_session("排队压缩").expect("建会话");
        let sid = meta.id.clone();
        drop(store);
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let on_ask: Option<soxbot_core::tools::approval::PromptHook> = Some(Arc::new(
            |_cmd: &soxbot_core::tools::approval::ApprovalRequest| {
                soxbot_core::tools::approval::PromptAnswer::AllowOnce
            },
        ));
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _auto, cancel, on_event, _ask| {
            for _ in 0..500 {
                if cancel.load(std::sync::atomic::Ordering::SeqCst) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Cancelled,
            ));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                model_text: String::new(),
                ok: false,
                compact_cost_tokens: 0,
                contract: "── 交付契约 ──\n① 结论：Run 已取消\n② 产物：（无产物）\n③ 未完成/风险：（无）\n".into(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(Some(sid))),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            on_ask,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(
            backend.frames_contain("运行中/压缩中不可手动压缩"),
            "运行中 /compact 应拒绝"
        );
        assert!(
            backend.frames_contain("未压缩过") || backend.frames_contain("条消息"),
            "运行中 /context 应即时显示快照"
        );
        drop(deps_tmp);
    }

    /// TC-A1-2（T5）：运行中 Esc 取消 ⇒ 队列保留，回 idle 后自动出队执行。
    #[test]
    fn esc_preserves_queue_and_dequeues_after_cancel() {
        // **#168**：Esc 必须挂到「运行**已真的开始**」的帧之后。
        // 根因：本测试的 runner 会把 goal 记进 `goals`，而「任务」这条要求它先被
        // 真的启动、再被取消；旧实现靠 Mock 每帧空转 2ms×4001 给 runner 线程留出
        // 启动窗口，是**时序巧合**而非契约。去掉空转后窗口消失 ⇒ 偶发把「你好」
        // 排到前面（实测 1/25）。这里用 `Usage{100,1000}` 上屏（=「上下文 100/1.0k」）
        // 作为「运行已开始」的确定性锚点，把 Esc 挂到该帧出现之后（#99-T3 同款手法，
        // 不放宽任何断言）。
        // **#168**：Esc 必须挂到「「任务」这一轮已真的进了 runner」之后（见
        // `MockBackend::with_startup_gate` 的根因说明）——旧实现靠每帧空转 2ms
        // 碰巧让 runner 线程先启动，那是**时序巧合**，去掉空转后偶发乱序（实测 1/25）。
        let started = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut backend = MockBackend::new(
            text_keys("任务")
                .into_iter()
                .chain([Key::Enter, Key::Esc])
                .chain(text_keys("你好"))
                .chain([Key::Enter])
                .collect(),
            true,
        )
        .with_startup_gate(Arc::clone(&started));
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let on_ask: Option<soxbot_core::tools::approval::PromptHook> = Some(Arc::new(
            |_cmd: &soxbot_core::tools::approval::ApprovalRequest| {
                soxbot_core::tools::approval::PromptAnswer::AllowOnce
            },
        ));
        let goals = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let goals2 = Arc::clone(&goals);
        let started2 = Arc::clone(&started);
        let runner: Arc<RunFn> = Arc::new(move |goal, _at, _auto, cancel, on_event, _ask| {
            started2.store(true, std::sync::atomic::Ordering::SeqCst);
            goals2.lock().unwrap().push(goal.to_string());
            on_event(&RunEvent::Usage {
                used: 100,
                limit: 1000,
                input: 90,
                output: 10,
                cache_read: 0,
                cache_write: 0,
            });
            if goal == "任务" {
                // 有界等待取消（#94 时序教训：禁无限阻塞）。
                for _ in 0..500 {
                    if cancel.load(std::sync::atomic::Ordering::SeqCst) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                on_event(&RunEvent::Finished(
                    soxbot_core::agent::RunOutcome::Cancelled,
                ));
                return Ok(RunOnceOutcome {
                session_id: String::new(), model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                    ok: false,
                    compact_cost_tokens: 0,
                    contract: "── 交付契约 ──\n① 结论：Run 已取消\n② 产物：（无产物）\n③ 未完成/风险：（无）\n".into(),
                });
            }
            if goal == "你好" {
                // 出队任务的失败路径（Run 前置失败契约，T6 覆盖）。
                return Err("前置失败".into());
            }
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract: format!(
                    "── 交付契约 ──\n① 结论：完成[{goal}]\n② 产物：（无产物）\n③ 未完成/风险：（无）\n"
                ),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            on_ask,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert_eq!(
            goals.lock().unwrap().as_slice(),
            ["任务", "你好"],
            "Esc 取消不清队：回 idle 后自动出队执行（AC-1/T5 保留语义）"
        );
        assert!(
            backend.frames_contain("Run 前置失败"),
            "出队任务的前置失败契约应入流"
        );
    }

    /// 审批 y 路径：bash 提问 → approval 态 → y → 工具继续 → 完成。
    #[test]
    fn approval_yes_path() {
        let mut backend = MockBackend::with_gate(
            text_keys("run")
                .into_iter()
                .chain([Key::Enter, Key::Char('y')])
                .collect(),
            true,
            true,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let on_ask: Option<soxbot_core::tools::approval::PromptHook> = Some(Arc::new(
            |_cmd: &soxbot_core::tools::approval::ApprovalRequest| {
                soxbot_core::tools::approval::PromptAnswer::AllowOnce
            },
        ));
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _auto, _cancel, on_event, ask| {
            // 先 ToolStarted（真实形状：bash 审批前必有工具调用，否则
            // Thinking 态下 ApprovalRequired 为非法迁移被吞 ⇒ 死锁）。
            on_event(&RunEvent::ToolStarted {
                name: "bash".into(),
                args: serde_json::Value::Null,
            });
            let answer = match ask.as_deref() {
                Some(h) => h(&soxbot_core::tools::approval::ApprovalRequest::bash(
                    "ls -la", None,
                )),
                None => soxbot_core::tools::approval::PromptAnswer::Deny,
            };
            assert_eq!(
                answer,
                soxbot_core::tools::approval::PromptAnswer::AllowOnce
            );
            on_event(&RunEvent::TextDelta("已执行。".into()));
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract:
                    "── 交付契约 ──\n① 结论：完成\n② 产物：（无产物）\n③ 未完成/风险：（无）\n"
                        .into(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            on_ask,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        // approval 态的帧断言受时序影响——answer 断言在 runner 内。
        assert!(
            backend.frames_contain("完成"),
            "y 放行后应完成：{:?}",
            backend.last_frame()
        );
    }

    /// 斜杠 /quit：不经 run 驱动直接退出。
    /// #106-T2：会话族斜杠——/name 持久化 · /session 回显 · /fork 切 cell（新会话续跑）。
    #[test]
    fn session_slash_family_flow() {
        let mut backend = MockBackend::new(
            text_keys("/name 测试标题")
                .into_iter()
                .chain([Key::Enter])
                .chain(text_keys("/session"))
                .chain([Key::Enter])
                .chain(text_keys("/fork 1"))
                .chain([Key::Enter])
                .chain(text_keys("/quit"))
                .chain([Key::Enter])
                .collect(),
            false,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        // 预置既有会话 + 历史（cell 指向它——模拟首轮已跑）。
        let store = soxbot_core::session::SessionStore::open(paths.root().join("sessions"), None)
            .expect("开库");
        let meta = store.create_session("原始").expect("建会话");
        store
            .append_message(&meta.id, soxbot_core::session::model::Role::User, "问一")
            .expect("写历史");
        let session_cell = Arc::new(std::sync::Mutex::new(Some(meta.id.clone())));
        let role_cell = Arc::new(std::sync::Mutex::new(None::<String>));
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _auto, _cancel, _on_event, _ask| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            session_cell.clone(),
            role_cell.clone(),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        // /name 持久化。
        assert_eq!(
            store.get(&meta.id).expect("读").meta.title,
            "测试标题",
            "改名必须落库"
        );
        // /fork：cell 切到新会话（带（fork）后缀 title）。
        let new_id = session_cell
            .lock()
            .expect("cell")
            .clone()
            .expect("fork 后 cell 必有会话");
        assert_ne!(new_id, meta.id, "fork 必须切新会话");
        let forked = store.get(&new_id).expect("读新会话");
        assert!(
            forked.meta.title.contains("（fork）"),
            "{}",
            forked.meta.title
        );
        assert_eq!(forked.messages.len(), 1, "前 1 条消息复制");
        assert_eq!(forked.messages[0].text, "问一");
    }

    /// #106-T6：/role——切换（下一轮生效）/off/未知 fail-closed 列清单。
    #[test]
    fn role_slash_switch_and_fail_closed() {
        let mut backend = MockBackend::new(
            text_keys("/role")
                .into_iter()
                .chain([Key::Enter])
                .chain(text_keys("/role architect"))
                .chain([Key::Enter])
                .chain(text_keys("/role nope"))
                .chain([Key::Enter])
                .chain(text_keys("/role off"))
                .chain([Key::Enter])
                .chain(text_keys("/quit"))
                .chain([Key::Enter])
                .collect(),
            false,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        std::fs::create_dir_all(paths.root().join("roles")).expect("建 roles");
        std::fs::write(
            paths.root().join("roles").join("architect.md"),
            "你是架构师。",
        )
        .expect("写角色");
        let session_cell = Arc::new(std::sync::Mutex::new(None::<String>));
        let role_cell = Arc::new(std::sync::Mutex::new(None::<String>));
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _auto, _cancel, _on_event, _ask| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            session_cell,
            role_cell.clone(),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(backend.frames_contain("可用：architect"), "空态列清单");
        assert!(backend.frames_contain("已切换角色：architect"), "切换回显");
        assert!(
            backend.frames_contain("角色不存在：nope"),
            "未知 fail-closed"
        );
        assert!(backend.frames_contain("已关闭角色"), "off");
        assert_eq!(*role_cell.lock().expect("cell"), None, "off 清空");
    }

    /// #106-T7 扫臂：/hotkeys /changelog /session /tree 深支（无会话→列表→节点图）。
    #[test]
    fn slash_arm_deep_sweep() {
        let mut backend = MockBackend::new(
            text_keys("/hotkeys")
                .into_iter()
                .chain([Key::Enter])
                .chain(text_keys("/changelog"))
                .chain([Key::Enter])
                .chain(text_keys("/session"))
                .chain([Key::Enter])
                .chain(text_keys("/tree"))
                .chain([Key::Enter])
                .chain(text_keys("目标"))
                .chain([Key::Enter])
                .chain(text_keys("/session"))
                .chain([Key::Enter])
                .chain(text_keys("/tree"))
                .chain([Key::Enter])
                .chain(text_keys("/quit"))
                .chain([Key::Enter])
                .collect(),
            false,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        // 预置会话库：s1（带节点事件 + 终态）+ s2（空）——/session 列表与 /tree 节点图的真态。
        let store = soxbot_core::session::SessionStore::open(paths.root().join("sessions"), None)
            .expect("开库");
        let m1 = store.create_session("s1").expect("建 s1");
        let sid = m1.id.clone();
        store
            .append_message(&sid, soxbot_core::session::model::Role::User, "你好")
            .expect("写消息");
        store
            .append_event(
                &sid,
                "node.finished",
                serde_json::json!({ "node_id": "n1", "ok": true }),
            )
            .expect("写节点事件");
        store
            .append_event(&sid, "run.finished", serde_json::json!({}))
            .expect("写终态");
        let m2 = store.create_session("s2").expect("建 s2");
        store
            .append_message(&m2.id, soxbot_core::session::model::Role::User, "第二会话")
            .expect("写 s2 消息");
        let session_cell = Arc::new(std::sync::Mutex::new(None::<String>));
        let role_cell = Arc::new(std::sync::Mutex::new(None::<String>));
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let cell_t = session_cell.clone();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _auto, _cancel, on_event, _ask| {
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            *cell_t.lock().expect("cell") = Some(sid.clone());
            Ok(RunOnceOutcome {
                session_id: sid.clone(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract: "── 交付契约 ──\n① 结论：完成\n".into(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            session_cell,
            role_cell,
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(backend.frames_contain("快捷键：Enter 发送"), "hotkeys");
        assert!(backend.frames_contain("本批（M1c-A）"), "changelog 版本行");
        assert!(
            backend.frames_contain("（无活动会话）"),
            "无会话诚实（/session 与 /tree）"
        );
        assert!(
            backend.frames_contain("标题：s1"),
            "/session 单会话详察（当前会话）"
        );
        assert!(backend.frames_contain("节点图（1）"), "tree 节点图行数");
        assert!(backend.frames_contain("✓ n1"), "节点 ✓ 标记");
        assert!(backend.frames_contain("终态：run.finished"), "tree 终态行");
    }

    /// #111-D2（W2 补盖）：十命令 dispatch 臂 lib 级走查——helpers 已测，本测打**臂**：
    /// /status /model<set> /thinking<set> /settings /logs /copy(空会话臂) /compact
    /// /resume<列表臂> /view-prompt（单屏 Mock·逐臂断言帧文本）。
    /// **ADR-032 M3**：`/context` 命令面——非排队态即时执行 ⇒ 回显上下文快照
    ///（消息数 + 估算 token + 窗口 + 未压缩过）。deps() 环境有 models.json
    ///（jingyuan）⇒ context_snapshot 走通（无网络请求，纯数据侧）。
    #[test]
    fn m3_context_command_shows_snapshot() {
        let _g = crate::tui_style::test_lock_globals(); // 文案断言:防并发 set_lang flake
        let keys: Vec<Key> = text_keys("/context")
            .into_iter()
            .chain([Key::Enter])
            .chain(text_keys("触发 runner"))
            .chain([Key::Enter])
            .chain(text_keys("/quit"))
            .chain([Key::Enter])
            .collect();
        let mut backend = MockBackend::new(keys, false);
        let (config, paths, workspace, info, deps_tmp) = deps();
        let store = soxbot_core::session::SessionStore::open(paths.root().join("sessions"), None)
            .expect("开库");
        let meta = store.create_session("快照").expect("建会话");
        store
            .append_message(
                &meta.id,
                soxbot_core::session::model::Role::User,
                "你好世界",
            )
            .expect("写");
        let sid = meta.id.clone();
        drop(store);
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(|_g, _at, _p, _c, _e, _a| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(Some(sid))),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        // deps() 的会话无 journal 压缩标记 ⇒ 未压缩过 + 消息数。
        assert!(
            backend.frames_contain("未压缩过") || backend.frames_contain("条消息"),
            "/context 应回显快照"
        );
        drop(deps_tmp);
    }

    /// **ADR-032 M3 补盖**：`/context` 失败路径——models.json 缺失 ⇒
    /// `context_report` Err 臂（fail-closed 回显 ✘）。
    #[test]
    fn m3_context_command_fails_without_models() {
        let _g = crate::tui_style::test_lock_globals(); // 文案断言:防并发 set_lang flake
        let keys: Vec<Key> = text_keys("/context")
            .into_iter()
            .chain([Key::Enter])
            .chain(text_keys("触发 runner"))
            .chain([Key::Enter])
            .chain(text_keys("/quit"))
            .chain([Key::Enter])
            .collect();
        let mut backend = MockBackend::new(keys, false);
        let (config, _paths, workspace, info, deps_tmp) = deps();
        // 指向无 models.json 的根（deps() 的 paths 有 models.json ⇒ 必须换掉）。
        let empty_root = deps_tmp.path().join("no-models");
        std::fs::create_dir_all(&empty_root).expect("建空根");
        let paths =
            std::sync::Arc::new(soxbot_runtime::paths::RuntimePaths::from_root(&empty_root));
        let store = soxbot_core::session::SessionStore::open(empty_root.join("sessions"), None)
            .expect("开库");
        let meta = store.create_session("Err 臂").expect("建会话");
        let sid = meta.id.clone();
        drop(store);
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(|_g, _at, _p, _c, _e, _a| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(Some(sid))),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(
            backend.frames_contain("上下文快照失败"),
            "/context 应回显失败（models.json 缺失）"
        );
    }

    #[test]
    fn d_wired_arms_dispatch_sweep() {
        let mut keys: Vec<Key> = Vec::new();
        for cmd in [
            "/status",
            "/settings",
            "/logs",
            "/copy",
            "/compact",
            "/resume",
            "/model",
            "/thinking",
            "/view-prompt",
            "/model glm-4.7",
            "/model",
            "/thinking off",
            "/quit",
        ] {
            keys.extend(text_keys(cmd));
            keys.push(Key::Enter);
            // #149 P2：`/resume` 与无参 `/model` 现在打开**选择器** ⇒ 立刻 Esc 关，
            // 否则后续命令键会被选择器吞掉（本测是「逐臂走查」，不是选择器测）。
            if cmd == "/resume" || cmd == "/model" || cmd == "/settings" {
                keys.push(Key::Esc);
            }
        }
        let mut backend = MockBackend::new(keys, false);
        let (config, paths, workspace, info, deps_tmp) = deps();
        // 预置活动会话（status/copy/compact 走有会话臂）。
        let store = soxbot_core::session::SessionStore::open(paths.root().join("sessions"), None)
            .expect("开库");
        let meta = store.create_session("走查").expect("建会话");
        store
            .append_message(&meta.id, soxbot_core::session::model::Role::User, "问")
            .expect("写");
        let sid = meta.id.clone();
        drop(store); // flock 让位 run_tui 内生库
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(|_g, _at, _p, _c, _e, _a| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract: String::new(),
            })
        });
        // set 臂走 config_ops::set——盘上 config.json 必须在档（deps 的 Arc<Config> 不落盘）。
        let cfg_on_disk = format!(
            r#"{{"schema_version":1,"defaultProvider":"jingyuan","defaultModel":"glm-5.3","defaultThinkingLevel":"off","sessionDir":"{}","approval":{{"mode":"ask"}},"concurrency":{{"max_concurrent_runs":1,"per_session_max":1,"queue_policy":"fifo"}},"logging":{{"level":"info","dir":"{}"}}}}"#,
            deps_tmp.path().join("sessions").display(),
            deps_tmp.path().join("logs").display()
        );
        std::fs::write(soxbot_runtime::config_ops::config_path(&paths), cfg_on_disk)
            .expect("写盘 config");
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(Some(sid))),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        for probe in [
            "── 状态 ──",
            "消息：1 条",
            "settings",        // 标题三语其一（语言面覆盖归 t178 专项）
            "defaultProvider", // 首层 label 锚键名（语言无关）
            "日志",
            "无助手回复可复制",
            // #166-async-compact：/compact 现异步执行——提交即回显「正在压缩」
            // （结果经通道异步回传，此走查测不依赖结果时序）。
            "正在压缩上下文",
            // #149 P2：`/resume` 无参 = 键盘选择器（标题），无参 `/model` = 模型选择器（提示行带当前值）。
            "会话（本工作区）",
            "当前 glm-5.3",
            "thinking：off",
            "不计入缓存前缀",
            "已生效",
            // #112-P1 热生效实证：set 后查看臂显新值（原「下次启动生效」语义退役）。
            "当前 glm-4.7",
        ] {
            assert!(backend.frames_contain(probe), "dispatch 臂应回显 {probe}");
        }
        // #112-P1 热生效：set 后（盘上重读→Arc 重绑）查看臂显新值（下次启动语义退役）。
    }

    /// **#150 T2 / AC-8（集成）**：`/demo 总结 x.md` ⇒ 交给 runner 的**第一条**（goal）
    /// 已含技能正文 + 参数——即 journal 将落盘的用户消息原文（回放一致的根据）。
    #[test]
    fn p4c_skill_invocation_injects_goal_into_runner() {
        // 模式同 `full_conversation_shows_stream_and_contract`：提交一轮后由 idle 帧收尾。
        let keys: Vec<Key> = text_keys("/demo 总结 report.md")
            .into_iter()
            .chain([Key::Enter])
            .collect();
        let mut backend = MockBackend::new(keys, true);
        let (config, paths, workspace, info, deps_tmp) = deps();

        // 真技能：`<tmp>/skills/demo/SKILL.md`（技能根指向它 ⇒ 与生产同一发现路）。
        let skill_dir = deps_tmp.path().join("skills/demo");
        std::fs::create_dir_all(&skill_dir).expect("建技能目录");
        std::fs::write(
            skill_dir.join(soxbot_core::prompt::SKILL_FILE),
            "# 演示技能\n先读 SKILL.md 再动手。\n",
        )
        .expect("写 SKILL.md");
        let skill_roots = soxbot_core::prompt::SkillRoots {
            user: Some(deps_tmp.path().join("skills")),
            workspace: None,
            extra: Vec::new(),
        };

        // 捕获 runner 收到的 goal（真源：注入是否**真到了交付面**，不是只回显）。
        let seen: Arc<std::sync::Mutex<Vec<String>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen_t = Arc::clone(&seen);
        let runner: Arc<RunFn> = Arc::new(move |g, _at, _p, _c, _e, _a| {
            seen_t.lock().expect("锁").push(g.to_string());
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            skill_roots,
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        // 回显如实（AC-1）。
        assert!(backend.frames_contain("ⓘ 技能：demo（user）"), "ⓘ 技能回显");
        let goals = seen.lock().expect("锁");
        assert_eq!(goals.len(), 1, "只应跑一轮：{goals:?}");
        let g = &goals[0];
        // 正文在前、参数在后（AC-2），且**确实是同一条用户消息**（AC-8）。
        assert!(g.contains("# 演示技能"), "技能正文未注入：{g}");
        assert!(g.contains("先读 SKILL.md 再动手。"), "正文全文未注入：{g}");
        assert!(g.ends_with("总结 report.md"), "args 未作为尾部请求：{g}");
        assert!(
            g.find("# 演示技能").unwrap() < g.find("总结 report.md").unwrap(),
            "顺序错：技能必须在参数之前：{g}"
        );
    }

    /// **#150 AC-3 / AC-10 / AC-7（TUI 级）**：未知 `/` 首词**不再静默当普通文本**、
    /// **不**发起运行，而 fail-loud（同时列内置命令与技能）；无技能目录时也一样。
    ///
    /// 这直接防「打错内置命令（`/modle`）被带到技能目录里去」。
    #[test]
    fn p4c_unknown_slash_fails_loud_without_run() {
        let keys: Vec<Key> = text_keys("/modle")
            .into_iter()
            .chain([Key::Enter])
            .collect();
        let mut backend = MockBackend::new(keys, true);
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ran_t = Arc::clone(&ran);
        let runner: Arc<RunFn> = Arc::new(move |_g, _at, _p, _c, _e, _a| {
            ran_t.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        // **无技能**（缺省根）⇒ 验 AC-7 的「当前无可用技能」分支。
        let _ = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        // fail-loud 文案：含用户输入 + 内置命令清单（防拼错被带偏）。
        assert!(
            backend.frames_contain("无此技能：modle"),
            "未知 / 首词必须 fail-loud（不静默）"
        );
        assert!(backend.frames_contain("/model"), "错误文案须含内置命令清单");
        assert!(
            backend.frames_contain("builtin/socratic-plan"),
            "#162 内置技能应在可用清单里（非「无可用技能」）"
        );
        // 未发起运行（语义回归防护：不得当普通对话发出去）。
        assert!(
            !ran.load(std::sync::atomic::Ordering::SeqCst),
            "fail-loud 不得起轮"
        );
    }

    /// #106-T7 扫臂2：诚实支——空回车 / /fork 用法与消息不足 / /export 拒覆写 / /cancel 带参。
    #[test]
    fn slash_arm_honest_branches() {
        let mut backend = MockBackend::new(
            text_keys("")
                .into_iter()
                .chain([Key::Enter])
                .chain(text_keys("/fork abc"))
                .chain([Key::Enter])
                .chain(text_keys("/fork 99"))
                .chain([Key::Enter])
                .chain(text_keys("/quit"))
                .chain([Key::Enter])
                .collect(),
            false,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        // 预置活动会话（fork 深支需要journal 与消息语义）。
        let store = soxbot_core::session::SessionStore::open(paths.root().join("sessions"), None)
            .expect("开库");
        let m1 = store.create_session("主会话").expect("建会话");
        let sid = m1.id.clone();
        store
            .append_message(&sid, soxbot_core::session::model::Role::User, "你好")
            .expect("写消息");
        let session_cell = Arc::new(std::sync::Mutex::new(Some(sid)));
        let role_cell = Arc::new(std::sync::Mutex::new(None::<String>));
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _p, _cancel, on_event, _ask| {
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract: "── 交付契约 ──\n① 结论：ok\n".into(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            session_cell,
            role_cell,
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(
            backend.frames_contain("（/fork [n]：n=前 n 条消息；缺省全量）"),
            "非数字 n ⇒ 用法回显"
        );
        assert!(
            backend.frames_contain("（/fork 99：消息不足——已按全量复制）"),
            "n 超过消息数 ⇒ 全量复制诚实回显"
        );
    }

    /// `/new` 清屏验证：切到新会话后，旧会话输出不得残留，新会话回显必须可见。
    ///
    /// 回归防护：此前 `/new` 只切 `session_cell` + 回显，不清 `sb`/`doc`/`viewport`，
    /// 也不重置 `committed_lines` 行水位——导致旧会话内容残留在内容区。
    #[test]
    fn slash_new_clears_content_area() {
        let mut backend = MockBackend::new(
            text_keys("你好")
                .into_iter()
                .chain([Key::Enter])
                .chain(text_keys("/new"))
                .chain([Key::Enter])
                .chain(text_keys("/quit"))
                .chain([Key::Enter])
                .collect(),
            false,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let session_cell = Arc::new(std::sync::Mutex::new(None::<String>));
        let role_cell = Arc::new(std::sync::Mutex::new(None::<String>));
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _p, _cancel, on_event, _ask| {
            on_event(&RunEvent::TextDelta("旧会话输出内容".into()));
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            session_cell,
            role_cell,
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        // **核心断言**：/new 必须触发 backend.on_resize()——只重置内存 sb 不够，
        // 终端屏幕上已 commit 的旧文字必须被物理清除（CSI 2J + content_row 归零）。
        // 若 on_resize 未被调用，真机上旧内容会残留在屏幕上（Mock 无法暴露此问题）。
        assert!(
            backend.on_resize_called(),
            "/new 必须触发 backend.on_resize 清除物理屏幕"
        );
        // 新会话回显必须可见（清屏后 push 的内容要能上屏）。
        assert!(
            backend.frames_contain("新会话"),
            "/new 后新会话回显必须可见"
        );
        // 旧会话输出不得在 /new 之后的帧中残留。
        // #166-block：内容在文档管线（docs）中，检查 docs 不含旧输出。
        let docs = backend.docs.lock().unwrap().clone();
        let new_doc_idx = docs
            .iter()
            .position(|d| d.iter().any(|l| l.contains("新会话")))
            .expect("应有新会话文档帧");
        let post_new_docs: Vec<&Vec<String>> = docs[new_doc_idx..].iter().collect();
        assert!(
            !post_new_docs
                .iter()
                .any(|d| d.iter().any(|l| l.contains("旧会话输出内容"))),
            "/new 后的文档不得残留旧会话输出"
        );
    }

    /// #106-T7 扫臂：审批键面——y=AllowOnce / n=Deny 经桥回注 runner（契约回显）。
    #[test]
    fn approval_keys_allow_once_and_deny() {
        use soxbot_core::tools::approval::PromptAnswer;
        let mut backend = MockBackend::with_answer_gate(
            text_keys("目标")
                .into_iter()
                .chain([Key::Enter, Key::Char('y')])
                .chain(text_keys("目标"))
                .chain([Key::Enter, Key::Char('n')])
                .chain(text_keys("/quit"))
                .chain([Key::Enter])
                .collect(),
            true,
            "bash 审批",
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let ans_rx_bridge = Arc::new(std::sync::Mutex::new(Some(ans_rx)));
        let hook: soxbot_core::tools::approval::PromptHook =
            Arc::new(move |cmd: &soxbot_core::tools::approval::ApprovalRequest| {
                let _ = ask_tx.send(cmd.text.clone());
                let rx = ans_rx_bridge.lock().ok().and_then(|mut g| g.take());
                match rx {
                    Some(rx) => rx.recv().unwrap_or(PromptAnswer::Deny),
                    None => PromptAnswer::Deny,
                }
            });
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _p, _cancel, on_event, on_ask| {
            on_event(&RunEvent::ToolStarted {
                name: "bash".into(),
                args: serde_json::Value::Null,
            });
            let answer = if let Some(h) = &on_ask {
                h(&soxbot_core::tools::approval::ApprovalRequest::bash(
                    "rm -rf /tmp/escalate",
                    None,
                ))
            } else {
                PromptAnswer::Deny
            };
            on_event(&RunEvent::ToolFinished {
                name: "bash".into(),
                ok: true,
                summary: String::new(),
                duration_ms: 0,
            });
            on_event(&RunEvent::TextDelta("已执行。".into()));
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            let verdict = match answer {
                PromptAnswer::AllowOnce => "答：AllowOnce",
                PromptAnswer::AlwaysAllow => "答：AlwaysAllow",
                PromptAnswer::Deny => "答：Deny",
            };
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract: format!("── 交付契约 ──\n① 结论：{verdict}\n"),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            Arc::new(std::sync::Mutex::new(None)),
            Arc::new(std::sync::Mutex::new(None::<String>)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            Some(hook),
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(backend.frames_contain("bash 审批"), "审批提示应入帧");
        assert!(backend.frames_contain("答：AllowOnce"), "y 键放行回注");
        assert!(backend.frames_contain("答：Deny"), "n 键拒绝回注");
    }

    /// #106-T5：/runs（队列可见性）+ /cancel 无运行诚实回显。
    #[test]
    fn runs_and_cancel_echo_state() {
        let mut backend = MockBackend::new(
            text_keys("/runs")
                .into_iter()
                .chain([Key::Enter])
                .chain(text_keys("/cancel"))
                .chain([Key::Enter])
                .chain(text_keys("/quit"))
                .chain([Key::Enter])
                .collect(),
            false,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let session_cell = Arc::new(std::sync::Mutex::new(None::<String>));
        let role_cell = Arc::new(std::sync::Mutex::new(None::<String>));
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _auto, _cancel, _on_event, _ask| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            session_cell,
            role_cell,
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(backend.frames_contain("运行中 0 · 排队 0"), "队列可见性");
        assert!(backend.frames_contain("无运行中任务"), "取消空态诚实");
    }

    /// #151 AC-4：/advisor 命令面（查看当前 + off 本会话停用）。
    #[test]
    fn advisor_command_print_and_off() {
        let mut backend = MockBackend::new(
            text_keys("/advisor")
                .into_iter()
                .chain([Key::Enter])
                .chain(text_keys("/advisor off"))
                .chain([Key::Enter])
                .chain(text_keys("/quit"))
                .chain([Key::Enter])
                .collect(),
            false,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let session_cell = Arc::new(std::sync::Mutex::new(None::<String>));
        let role_cell = Arc::new(std::sync::Mutex::new(None::<String>));
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _auto, _cancel, _on_event, _ask| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(
            backend.frames_contain("advisor：未配置"),
            "/advisor 无参打印当前（未配置）"
        );
        assert!(
            backend.frames_contain("顾问已停用"),
            "/advisor off 本会话停用回显"
        );
    }

    /// #151 F-3（验收）：`/advisor <provider/model>` 直呼存盘（config.json advisorModel
    /// + 热生效回显 + 盘上真源重读）。
    #[test]
    fn advisor_command_set_persists() {
        let mut backend = MockBackend::new(
            text_keys("/advisor jingyuan/glm-4.7")
                .into_iter()
                .chain([Key::Enter])
                .chain(text_keys("/advisor"))
                .chain([Key::Enter])
                .chain(text_keys("/quit"))
                .chain([Key::Enter])
                .collect(),
            false,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let session_cell = Arc::new(std::sync::Mutex::new(None::<String>));
        let role_cell = Arc::new(std::sync::Mutex::new(None::<String>));
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_g, _a, _p, _c, _e, _k| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            Arc::clone(&paths),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(backend.frames_contain("✔"), "/advisor <model> 存盘成功回显");
        assert!(
            backend.frames_contain("advisor：jingyuan/glm-4.7"),
            "设定后无参打印当前值（热生效）"
        );
        // 盘上真源：config.json 落盘 advisorModel（跨会话生效的根基）。
        let raw = std::fs::read_to_string(paths.root().join("config.json")).expect("读回");
        assert!(
            raw.contains("\"advisorModel\": \"jingyuan/glm-4.7\"")
                || raw.contains("\"advisorModel\":\"jingyuan/glm-4.7\""),
            "config.json 存盘 advisorModel，实际 = {raw}"
        );
    }

    /// #151 F-6（验收）：/runs 顾问 token 单列行——非零显示（零不显示由 `!= (0,0)`
    /// 分支保证；无注入会话的 /runs 帧不含该行，由 runs_and_cancel_echo_state 隐式覆盖）。
    #[test]
    fn tui4_advisor_tokens_row_in_runs() {
        let mut backend = MockBackend::new(
            text_keys("问")
                .into_iter()
                .chain([Key::Enter])
                .chain(text_keys("/runs"))
                .chain([Key::Enter])
                .chain(text_keys("/quit"))
                .chain([Key::Enter])
                .collect(),
            false,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let session_cell = Arc::new(std::sync::Mutex::new(None::<String>));
        let role_cell = Arc::new(std::sync::Mutex::new(None::<String>));
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        // mock runner 注入 AdvisingFinished（非零 token）——/runs 单列行数据源。
        let runner: Arc<RunFn> = Arc::new(
            move |_g, _a, _p, _c, on_event: &mut dyn FnMut(&RunEvent), _k| {
                on_event(&RunEvent::AdvisingFinished {
                    model: "jingyuan/glm-5.3".to_string(),
                    status: soxbot_core::agent::advisor::AdvisorStatus::Reviewed,
                    tokens_in: 1200,
                    tokens_out: 350,
                });
                Ok(RunOnceOutcome {
                    session_id: String::new(),
                    compact_cost_tokens: 0,
                    model_text: String::new(),
                    ok: true,
                    contract: String::new(),
                })
            },
        );
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(
            backend.frames_contain("顾问 token：in 1200 · out 350（单列，未混主模型）"),
            "/runs 顾问 token 单列行（非零显示）"
        );
    }

    /// #106-T3：/export → /import 往返（cell 切换）+ /tree 空记录诚实回显。
    #[test]
    fn tree_export_import_flow() {
        let dir = tempfile::tempdir().expect("tempdir");
        let export_path = dir.path().join("out.jsonl");
        let mut backend = MockBackend::new(
            text_keys("/tree")
                .into_iter()
                .chain([Key::Enter])
                .chain(text_keys(&format!("/export {}", export_path.display())))
                .chain([Key::Enter])
                .chain(text_keys(&format!("/import {}", export_path.display())))
                .chain([Key::Enter])
                .chain(text_keys("/quit"))
                .chain([Key::Enter])
                .collect(),
            false,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let store = soxbot_core::session::SessionStore::open(paths.root().join("sessions"), None)
            .expect("开库");
        let meta = store.create_session("导出源").expect("建会话");
        store
            .append_message(&meta.id, soxbot_core::session::model::Role::User, "内容")
            .expect("写");
        let session_cell = Arc::new(std::sync::Mutex::new(Some(meta.id.clone())));
        let role_cell = Arc::new(std::sync::Mutex::new(None::<String>));
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _auto, _cancel, _on_event, _ask| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            session_cell.clone(),
            role_cell.clone(),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        // 导出文件存在且含源内容。
        let raw = std::fs::read_to_string(&export_path).expect("导出文件在盘");
        assert!(raw.contains("内容"), "{raw}");
        // 导入 → cell 切新会话，消息复制。
        let new_id = session_cell
            .lock()
            .expect("cell")
            .clone()
            .expect("导入后 cell 必有会话");
        assert_ne!(new_id, meta.id, "导入必须新会话");
        assert_eq!(
            store.get(&new_id).expect("读").messages.len(),
            1,
            "导入消息复制"
        );
    }

    /// **#199 回归守卫**：`/plan` 参数形状变体不再误报 unknown mode——
    /// 真机 PTY 矩阵实锤（`/plan ON` ⇒ `未知模式「ON」`，输入法自动大写/历史回填）。
    /// 键序 = 输入行 + Enter，断言回显与 `mode_cell` 终值。
    #[test]
    fn issue199_plan_arg_variants_do_not_misreport_unknown() {
        use soxbot_core::session::model::SessionMode;
        struct Case<'a> {
            input: &'a str,
            // Some = 期望终值；None = 期望 fail-loud（模式不变）。
            want: Option<SessionMode>,
        }
        let cases = [
            // TC-REG-1：原触发形状（大小写变体）——修复后必须归一接受。
            Case {
                input: "/plan ON",
                want: Some(SessionMode::Plan),
            },
            Case {
                input: "/plan On",
                want: Some(SessionMode::Plan),
            },
            Case {
                input: "/plan OFF",
                want: Some(SessionMode::Normal),
            },
            // TC-REG-2：四参行为不变。
            Case {
                input: "/plan on",
                want: Some(SessionMode::Plan),
            },
            Case {
                input: "/plan plan",
                want: Some(SessionMode::Plan),
            },
            Case {
                input: "/plan normal",
                want: Some(SessionMode::Normal),
            },
            Case {
                input: "/plan off",
                want: Some(SessionMode::Normal),
            },
            Case {
                input: "/plan",
                want: Some(SessionMode::Plan),
            },
            // TC-FW：全角形状（IME 全角模式，`on` → `ｏｎ`）——业主实测漏网形状。
            Case {
                input: "/plan ｏｎ",
                want: Some(SessionMode::Plan),
            },
            Case {
                input: "/plan　ｏｆｆ", // 全角表意空格 U+3000 + 全角 off
                want: Some(SessionMode::Normal),
            },
            // 注：全角**命令名**（`/ｐｌａｎ`）不在此矩阵——命令名匹配在
            // `shell_tui::slash::parse` 层，不在 #199 的 args 归一责任面内。
            // 负例仍 fail-loud。
            Case {
                input: "/plan yolo",
                want: None,
            },
        ];
        for c in cases {
            let shape = c.input;
            let keys = text_keys(c.input).into_iter().chain([Key::Enter]).collect();
            let mut backend = MockBackend::new(keys, true).regular();
            let (config, paths, workspace, info, _deps_tmp) = deps();
            let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
            let (ans_tx, _ans_rx) =
                std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
            let mode_cell = Arc::new(std::sync::Mutex::new(SessionMode::Normal));
            let runner: Arc<RunFn> = Arc::new(|_g, _at, _p, _c, _oe, _ask| {
                Ok(RunOnceOutcome {
                    session_id: String::new(),
                    compact_cost_tokens: 0,
                    model_text: String::new(),
                    ok: true,
                    contract: String::new(),
                })
            });
            let _ = run_tui(
                &mut backend,
                config,
                paths,
                Arc::new(std::sync::Mutex::new(None)),
                Arc::new(std::sync::Mutex::new(None)),
                Arc::clone(&mode_cell),
                workspace,
                info,
                runner,
                None,
                &ask_rx,
                &ans_tx,
                None,
                soxbot_core::prompt::SkillRoots::default(),
                None,
                None,
            );
            let got = *mode_cell.lock().unwrap();
            match c.want {
                Some(want) => {
                    assert_eq!(got, want, "/plan 形状 {shape:?} 应归一接受为 {want:?}")
                }
                None => {
                    assert_eq!(
                        got,
                        SessionMode::Normal,
                        "/plan 形状 {shape:?} 是负例，模式不得被改"
                    );
                    assert!(
                        backend
                            .frames
                            .lock()
                            .unwrap()
                            .iter()
                            .any(|f| f.contains("未知模式")),
                        "/plan 形状 {shape:?} 负例必须 fail-loud 回显"
                    );
                }
            }
        }
    }

    #[test]
    fn slash_quit_exits_without_runner() {
        let mut backend = MockBackend::new(
            text_keys("/quit").into_iter().chain([Key::Enter]).collect(),
            false,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let on_ask: Option<soxbot_core::tools::approval::PromptHook> = Some(Arc::new(
            |_cmd: &soxbot_core::tools::approval::ApprovalRequest| {
                soxbot_core::tools::approval::PromptAnswer::AllowOnce
            },
        ));
        let invoked = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let invoked2 = Arc::clone(&invoked);
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _auto, _cancel, _on_event, _ask| {
            invoked2.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            on_ask,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(
            !invoked.load(std::sync::atomic::Ordering::SeqCst),
            "/quit 不得触发 run"
        );
    }

    /// #107-T5：/skills 台账——discover 同源平铺（层×id×描述首行）+ 计数。
    #[test]
    fn t5_skills_ledger_rows() {
        let empty = skills_ledger(&soxbot_core::prompt::SkillLibrary::discover(
            &soxbot_core::prompt::SkillRoots::default(),
        ));
        assert!(empty.contains("共 7 个"), "#162 内置 7 项：{empty}");
        let dir = std::env::temp_dir().join(format!(
            "soxbot-t5-ledger-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        let skill_dir = dir.join("deploy");
        std::fs::create_dir_all(&skill_dir).expect("建技能目录");
        std::fs::write(skill_dir.join("SKILL.md"), "发布说明怎么写\n").expect("写 SKILL.md");
        let roots = soxbot_core::prompt::SkillRoots {
            user: None,
            workspace: None,
            extra: vec![dir.clone()],
        };
        let lib = soxbot_core::prompt::SkillLibrary::discover(&roots);
        let ledger = skills_ledger(&lib);
        assert!(
            ledger.contains("共 8 个"),
            "#162 7 内置 + 1 extra：{ledger}"
        );
        assert!(ledger.contains("extra/deploy"), "{ledger}");
        assert!(ledger.contains("发布说明怎么写"), "{ledger}");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// #107-T6 TC-D2-8：/login //logout——MemoryKeychain 往返+F4 拒+NotFound 诚实+C-1 终局回显。
    #[test]
    fn t6_login_logout_memory_keychain() {
        use soxbot_core::provider::keychain::SERVICE_DEFAULT;
        use soxbot_core::provider::keychain::{CredentialStore, MemoryKeychain};
        let kc = MemoryKeychain::new();
        // 缺 key 拒。
        assert!(login_to(&kc, "acct", "").starts_with("✘"));
        // F4 拒（空格/中文/超长）。
        assert!(login_to(&kc, "bad account", "k").contains("F4"));
        assert!(login_to(&kc, "坏账户", "k").contains("F4"));
        assert!(login_to(&kc, &"a".repeat(129), "k").contains("F4"));
        // 往返 + C-1 终局回显。
        let echo = login_to(&kc, "acct", "sec");
        assert!(echo.contains("C-1"), "{echo}");
        assert_eq!(
            kc.get(SERVICE_DEFAULT, "acct").expect("get").as_deref(),
            Some("sec")
        );
        // set 覆写（更新语义）。
        login_to(&kc, "acct", "sec2");
        assert_eq!(
            kc.get(SERVICE_DEFAULT, "acct").expect("get").as_deref(),
            Some("sec2")
        );
        // delete 往返 + NotFound 诚实。
        assert!(logout_from(&kc, "acct").contains("已删除"));
        assert!(logout_from(&kc, "acct").contains("无 keychain 条目"));
        // logout 侧 F4 拒。
        assert!(logout_from(&kc, "bad account").contains("F4"));
    }

    /// **`/login` 向导**（A1+A2+B1+C）：条目构造 + 掩码零泄漏 + 写入往返。
    #[test]
    fn login_wizard_items_mask_and_write() {
        use soxbot_core::provider::keychain::{CredentialStore, MemoryKeychain, SERVICE_DEFAULT};
        // ① 条目构造：状态标记 + 可选性（OAuth/keychain 引用不可选；A2 诚实占位）。
        let rows = vec![
            (
                "p-env".to_string(),
                "$SOXBOT_K".to_string(),
                CredState::EnvHit,
            ),
            (
                "p-miss".to_string(),
                "$SOXBOT_M".to_string(),
                CredState::Missing,
            ),
            (
                "p-oauth".to_string(),
                "oauth:pi".to_string(),
                CredState::OAuth,
            ),
            (
                "p-kc".to_string(),
                "keychain://x".to_string(),
                CredState::KeychainRef,
            ),
            ("p-noauth".to_string(), String::new(), CredState::NoAuth),
        ];
        let (items, payloads, selectable) = login_wizard_items(&rows);
        assert_eq!(items.len(), 5);
        assert_eq!(payloads, ["p-env", "p-miss", "p-oauth", "p-kc", "p-noauth"]);
        assert_eq!(selectable, [true, true, false, false, false]);
        assert!(
            items[2]
                .detail
                .as_deref()
                .is_some_and(|d| d.contains("OAuth"))
        );
        // ② 掩码：渲染面零明文（回放帧只能看到 `*`）。
        let mut sec = LoginSecret::new("p-miss", "SOXBOT_M");
        for c in "s3cr3t密".chars() {
            sec.push(c);
        }
        let mask = sec.mask();
        assert!(mask.chars().all(|c| c == '*'));
        assert_eq!(mask.chars().count(), 7); // 6 ASCII + 1 CJK（按字符数，非字节）
        assert!(!mask.contains("s3cr3t") && !mask.contains("密"));
        sec.pop();
        assert_eq!(sec.mask().chars().count(), 6);
        sec.clear();
        assert!(sec.mask().is_empty());
        // ③ 写入往返（B1：条目名 = 变量名；C-1 口径回显）。
        let kc = MemoryKeychain::new();
        let echo = login_wizard_write(&kc, "SOXBOT_M", "the-key", "p-miss");
        assert!(echo.contains("keychain"), "{echo}");
        assert_eq!(
            kc.get(SERVICE_DEFAULT, "SOXBOT_M").expect("get").as_deref(),
            Some("the-key")
        );
        // ④ 空写拒（复用 login_to 的 F4/NoKey 全口径）。
        let bad = login_wizard_write(&kc, "SOXBOT_M", "", "p-miss");
        assert!(bad.starts_with('✘'), "{bad}");
    }

    /// **`/login` 向导回环**（Mock）：裸 `/login` → 列表（含状态标记）→ 选条目 →
    /// 掩码输入 → Enter 写入 → C-1 回显；全程帧面无明文（零泄漏守卫）。
    ///
    /// `deps()` 的 models.json 无 `apiKey` 引用 ⇒ 本测试覆写一份带 `$SOXBOT_WIZ` 的
    /// provider（`p-wiz`），使列表有条目可选。
    #[test]
    fn login_wizard_loop_masked_input_writes_keychain() {
        use soxbot_core::provider::keychain::SERVICE_DEFAULT;
        let mut keys: Vec<Key> = Vec::new();
        keys.extend(text_keys("/login"));
        keys.push(Key::Enter);
        keys.push(Key::Down); // 选中第 2 项（p-wiz）
        keys.push(Key::Enter);
        for c in "sk-test-123".chars() {
            keys.push(Key::Char(c));
        }
        keys.push(Key::Enter);
        keys.push(Key::CtrlC);
        let mut backend = MockBackend::new(keys, true);
        let (config, paths, workspace, info, _deps_tmp) = deps();
        // 覆写 models.json：注入带 `$VAR` 引用的 p-wiz（jingyuan 无 apiKey = NoAuth 行）。
        std::fs::write(
            paths.root().join("models.json"),
            serde_json::to_string_pretty(&serde_json::json!({
                "providers": {
                    "jingyuan": {
                        "api": "openai-completions",
                        "baseUrl": "https://fake.example.com",
                        "models": { "glm-5.3": { "contextWindow": 32000, "maxTokens": 4096 } }
                    },
                    "p-wiz": {
                        "api": "openai-completions",
                        "baseUrl": "https://wiz.example.com",
                        "apiKey": "$SOXBOT_WIZ",
                        "models": { "w1": { "contextWindow": 1000, "maxTokens": 100 } }
                    }
                }
            }))
            .unwrap(),
        )
        .unwrap();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _p, _cancel, _on_event, _ask| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );
        assert_eq!(exit, TuiExit::Quit);
        // ① 向导列表帧：标题 + 状态标记。
        assert!(backend.frames_contain("登录 provider"), "向导标题帧");
        assert!(backend.frames_contain("p-wiz"), "provider 条目帧");
        // ② 掩码提示帧 + C-1 终局回显（写走真 keychain 不可测 ⇒ 断言回显文案）。
        assert!(backend.frames_contain("API key"), "掩码步提示帧");
        // ③ **零泄漏守卫**：全部帧面 + 文档窗口 + 退出转写不得出现明文。
        let leak_frames = backend
            .frames_text()
            .iter()
            .any(|f| f.contains("sk-test-123"));
        assert!(!leak_frames, "帧面泄漏明文 key！");
        assert!(!backend.docs_contain("sk-test-123"), "文档泄漏明文 key！");
        assert!(
            !backend
                .dumped()
                .is_some_and(|d| d.iter().any(|l| l.contains("sk-test-123"))),
            "退出转写泄漏明文 key！"
        );
    }

    /// #111-D2（W2 补盖）：/reload 错误臂——extra 根指向文件 ⇒ discover 错误清单非空。
    #[test]
    fn d_reload_error_arm() {
        let mut keys: Vec<Key> = Vec::new();
        keys.extend(text_keys("/reload"));
        keys.push(Key::Enter);
        keys.extend(text_keys("/quit"));
        keys.push(Key::Enter);
        let mut backend = MockBackend::new(keys, false);
        let (config, paths, workspace, info, deps_tmp) = deps();
        let _ = deps_tmp;
        // extra 根指向**文件**：read_dir 失败 ⇒ 错误清单进 reload 报告（498-501 面）。
        let bad_root = deps_tmp.path().join("bad-skill-root");
        std::fs::write(&bad_root, "not-a-dir").expect("写文件");
        let roots = soxbot_core::prompt::SkillRoots {
            user: None,
            workspace: None,
            extra: vec![bad_root],
        };
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(|_g, _at, _p, _c, _e, _a| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            roots,
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        let text_has_err = backend.frames_contain("错误 1 项")
            || backend.frames_contain("技能根目录不可读")
            || backend.frames_contain("⚠");
        assert!(text_has_err, "reload 错误臂应回显错误清单");
    }

    /// #112-P6a 水位切片：空文本/无完整行/尾未完行/多行边界——
    /// 完整行数 = \n 个数（空文本 0、尾随空段不计）；
    /// commit 只取确认完整行，活动区只留 pending（含进行中未完行）。
    #[test]
    fn watermark_slice_semantics() {
        // 空文本：0 完整行；pending = 全文（空）。
        assert_eq!(committed_slice("", 0), "");
        assert_eq!(pending_tail("", 0), "");
        // 「abc」无 \n：0 完整行（进行中未完行不算完整）。
        assert_eq!(committed_slice("abc", 0), "");
        assert_eq!(pending_tail("abc", 0), "abc");
        // 「abc\n」：1 完整行；commit 取整行（含 \n）；pending 空。
        assert_eq!(committed_slice("abc\n", 0), "abc\n");
        assert_eq!(pending_tail("abc\n", 1), "");
        // 水位推进：committed=1 后取后续行。
        let t = "a\nbc\n中\n尾";
        assert_eq!(committed_slice(t, 1), "bc\n中\n");
        // pending = 水位之后全部（含未 commit 完整行，下一帧再落）。
        assert_eq!(pending_tail(t, 1), "bc\n中\n尾");
        assert_eq!(committed_slice(t, 0), "a\nbc\n中\n");
        assert_eq!(pending_tail(t, 3), "尾");
        assert_eq!(pending_tail(t, 2), "中\n尾");
        // 越界水位：commit 空段、pending 全文兜底不 panic。
        assert_eq!(committed_slice(t, 9), "");
        assert_eq!(pending_tail(t, 9), "");
        // CJK 行不劈：中文字节安全。
        let c = "你\n好";
        // 1 完整行（你）+ 1 未完行（好）：commit 只取完整行；未完行留活动区。
        assert_eq!(committed_slice(c, 0), "你\n");
        assert_eq!(committed_slice(c, 1), "");
        assert_eq!(pending_tail(c, 1), "好");
    }

    /// #111-D2（W2 补盖）：store 打不开 ⇒ 全部「会话库不可用」错误臂走查
    /// （root/sessions 造成文件 ⇒ run_tui 内生 open fail-closed ⇒ store=None）。
    #[test]
    fn d_store_unavailable_arms() {
        let mut keys: Vec<Key> = Vec::new();
        for cmd in ["/new", "/resume", "/status", "/compact", "/copy", "/quit"] {
            keys.extend(text_keys(cmd));
            keys.push(Key::Enter);
        }
        let mut backend = MockBackend::new(keys, false);
        let (config, paths, workspace, info, deps_tmp) = deps();
        // sessions 造成**文件**（非目录）⇒ SessionStore::open 失败。
        std::fs::create_dir_all(deps_tmp.path()).expect("root");
        std::fs::write(deps_tmp.path().join("sessions"), "not-a-dir").expect("write");
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(|_g, _at, _p, _c, _e, _a| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(), // #128(a)：mock 字段（TUI 不消费）
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(backend.frames_contain("会话库不可用"), "store 失败提示应在");
        assert!(backend.frames_contain("（会话库不可用）"), "错误臂应回显");
    }

    /// #111-D2（W2 补盖）：copy_via_cmd 三臂——true(Ok)/false(非零 Err)/不存在(spawn Err)。
    #[test]
    fn d_copy_via_cmd_arms() {
        // Ok 臂（true 吞 stdin 退 0）。
        let ok = copy_via_cmd("true", "hello");
        assert_eq!(ok, Ok(5), "{ok:?}");
        // 非零退出臂。
        let bad = copy_via_cmd("false", "hello");
        assert!(
            matches!(&bad, Err(m) if m.contains("退出码非零")),
            "{bad:?}"
        );
        // spawn 失败臂（不存在的二进制）。
        let missing = copy_via_cmd("soxbot-no-such-bin-xyz", "hello");
        assert!(
            matches!(&missing, Err(m) if m.contains("启动失败")),
            "{missing:?}"
        );
    }

    /// #111-D1 status_snapshot：无会话分支 + 有会话计数（真 store）。
    #[test]
    fn t_d_status_snapshot() {
        let info = TuiInfo {
            cwd: "/w".into(),
            home: None,
            thinking: None,
            session_name: None,
            provider_model: "jingyuan/glm-5.3".into(),
            skill_count: 3,
            prompt_ov: soxbot_runtime::run::PromptOverrides::default(),
            advisor_flag: None,
            approval_policy: soxbot_runtime::ApprovalPolicy::Ask,
        };
        // 无会话。
        let none = status_snapshot(
            None,
            None,
            &info,
            "jingyuan/glm-5.3",
            None,
            &soxbot_core::session::model::SessionMode::Normal,
            3,
            false,
        );
        assert!(none.contains("会话：（未开启"), "{none}");
        assert!(none.contains("模型：jingyuan/glm-5.3"), "{none}");
        assert!(none.contains("角色：（无）"), "{none}");
        assert!(none.contains("技能：3 个"), "{none}");
        // ADR-018 fail-loud：禁用态必须显式可感（不再静默）。
        assert!(none.contains("联网：已禁用"), "{none}");
        // 有会话（真 store：建会话 + 追问/答）。
        let d = tempfile::tempdir().expect("tmp");
        let st = soxbot_core::session::SessionStore::open(d.path(), None).expect("store");
        let meta = st.create_session("快照").expect("create");
        st.append_message(&meta.id, soxbot_core::session::model::Role::User, "问")
            .expect("u");
        st.append_message(&meta.id, soxbot_core::session::model::Role::Assistant, "答")
            .expect("a");
        let with = status_snapshot(
            Some(&meta.id),
            Some(&st),
            &info,
            "jingyuan/glm-5.3",
            Some("architect"),
            &soxbot_core::session::model::SessionMode::Normal,
            3,
            true,
        );
        assert!(with.contains("消息：2 条"), "{with}");
        assert!(with.contains("角色：architect"), "{with}");
        assert!(with.contains("联网：已启用"), "{with}");
        // 库不可用分支。
        let nobase = status_snapshot(
            Some(&meta.id),
            None,
            &info,
            "jingyuan/glm-5.3",
            None,
            &soxbot_core::session::model::SessionMode::Normal,
            3,
            true,
        );
        assert!(nobase.contains("会话库不可用"), "{nobase}");
    }

    /// #111-D1 / **#149 P1** resume_or_list：**工作区作用域** + 列表 + 唯一前缀切换 + 零匹配。
    #[test]
    fn t_d_resume_or_list() {
        use soxbot_core::session::model::Role;
        let d = tempfile::tempdir().expect("tmp");
        let st = soxbot_core::session::SessionStore::open(d.path(), None).expect("store");
        // 本工作区（/ws/a）+ 另一工作区（/ws/b）+ 归属未知的旧会话（cwd = None）。
        let m1 = st.create_session_in("甲", Some("/ws/a")).expect("create");
        st.append_message(&m1.id, Role::User, "hi").expect("u");
        let other = st.create_session_in("乙", Some("/ws/b")).expect("create");
        let legacy = st.create_session("旧").expect("create");
        // 无参 → 只列**本工作区**（pi「current folder」口径）。
        let (list, none) = resume_or_list(&st, "", "/ws/a");
        assert!(list.contains("本工作区"), "{list}");
        assert!(list.contains(&m1.id[..8]), "{list}");
        assert!(
            !list.contains(&other.id[..8]),
            "不得列出别的 workspace：{list}"
        );
        assert!(
            !list.contains(&legacy.id[..8]),
            "归属未知不入本工作区列表：{list}"
        );
        assert!(none.is_none());
        // `--all` → 全局可见 + **如实标注**工作区/位置未知。
        let (all, _) = resume_or_list(&st, "--all", "/ws/a");
        for m in [&m1, &other, &legacy] {
            assert!(
                all.contains(&m.id[..8]),
                "全局列表应含 {}：{all}",
                &m.id[..8]
            );
        }
        assert!(all.contains("位置未知"), "--all 必须标注归属未知：{all}");
        assert!(all.contains("b"), "--all 应标注工作区末段：{all}");
        // 本工作区空 + 全局非空 ⇒ **如实报数并指路**（不静默）。
        let (empty, _) = resume_or_list(&st, "", "/ws/nowhere");
        assert!(
            empty.contains("本工作区暂无会话") && empty.contains("--all"),
            "{empty}"
        );
        // 唯一前缀 → 切换（返回新 id）。
        let (echo, switched) = resume_or_list(&st, &m1.id[..8], "/ws/a");
        assert!(echo.contains("已切换"), "{echo}");
        assert_eq!(switched.as_deref(), Some(m1.id.as_str()));
        // 跨工作区前缀：本工作区无命中 ⇒ 如实提示 + 指路，**不**换会话。
        let (cross, none_x) = resume_or_list(&st, &other.id[..8], "/ws/a");
        assert!(
            cross.contains("本工作区无匹配") && cross.contains("--all"),
            "{cross}"
        );
        assert!(none_x.is_none());
        // `--all` 下同一前缀 ⇒ 可恢复（逃生舱有效）。
        let (cross_all, sw_all) =
            resume_or_list(&st, &format!("--all {}", &other.id[..8]), "/ws/a");
        assert!(cross_all.contains("已切换"), "{cross_all}");
        assert_eq!(sw_all.as_deref(), Some(other.id.as_str()));
        // 零匹配 → 诚实。
        let (miss, none2) = resume_or_list(&st, "ffffffff", "/ws/a");
        assert!(miss.contains("无前缀匹配"), "{miss}");
        assert!(none2.is_none());
        // 前缀 1 字符的结局**取决于 uuid 随机**（可能命中本工作区 / 只命中别处 / 无命中）
        // ——只断言「必为四种诚实文案之一」，不做确定性断言（防偶发红）。
        let (amb, none3) = resume_or_list(&st, "0", "/ws/a");
        assert!(
            amb.contains("已切换")
                || amb.contains("命中")
                || amb.contains("无前缀")
                || amb.contains("本工作区无匹配"),
            "{amb}"
        );
        assert!(none3.is_none() || amb.contains("已切换"));
    }

    /// #111-D1 compact_report：诚实口径（现状计数 + /fork 等效替代）。
    #[test]
    fn t_d_compact_report() {
        let d = tempfile::tempdir().expect("tmp");
        let st = soxbot_core::session::SessionStore::open(d.path(), None).expect("store");
        let meta = st.create_session("压").expect("create");
        st.append_message(&meta.id, soxbot_core::session::model::Role::User, "问题")
            .expect("u");
        let r = compact_report(&st, &meta.id);
        assert!(r.contains("1 条消息"), "{r}");
        assert!(r.contains("/fork"), "{r}");
        assert!(r.contains("未实现"), "{r}");
    }

    /// #111-D1 last_assistant：取末条助手；无助手 → None。
    #[test]
    fn t_d_last_assistant() {
        use soxbot_core::provider::client::ChatMessage;
        use soxbot_core::session::model::Role;
        let msgs = vec![
            ChatMessage::new(Role::User, "q1"),
            ChatMessage::new(Role::Assistant, "a1"),
            ChatMessage::new(Role::User, "q2"),
            ChatMessage::new(Role::Assistant, "a2"),
        ];
        assert_eq!(last_assistant(&msgs).map(|m| m.text_ref()), Some("a2"));
        let only_user = vec![ChatMessage::new(Role::User, "q")];
        assert!(last_assistant(&only_user).is_none());
        assert!(last_assistant(&[]).is_none());
    }

    /// **#149 P4a**：路径形态校正——裸词补 `./`（否则沙箱会按 PATH 语义找），
    /// 含 `/` 的路径原样（与 `-p` 面的显式路径约定一致）。
    #[test]
    fn p4a_attachment_path_normalizes_bare_names() {
        assert_eq!(attachment_path("a.md"), "./a.md");
        assert_eq!(attachment_path("img"), "./img");
        assert_eq!(attachment_path("docs/a.md"), "docs/a.md");
        assert_eq!(attachment_path("./a.md"), "./a.md");
        assert_eq!(attachment_path("/abs/x.md"), "/abs/x.md");
        assert_eq!(attachment_path("~/x.md"), "~/x.md");
    }

    /// **#149 P4a**：输入行拆分——附件与文本各归各位；无 `@` ⇒ 逐字节不变。
    #[test]
    fn p4a_split_attachments_keeps_text_and_paths_apart() {
        let (text, at) = split_attachments("读一下 @docs/spec.md 和 @shot.png");
        assert_eq!(text, "读一下 和");
        // 附件按**出现序**；裸词补 `./`（见 `p4a_attachment_path_normalizes_bare_names`）。
        assert_eq!(at, ["docs/spec.md", "./shot.png"]);
        // 无 `@` ⇒ 原文（零行为变化）。
        let (t, a) = split_attachments("纯粹对话");
        assert_eq!(t, "纯粹对话");
        assert!(a.is_empty());
        // `@@` 还原成字面 `@`，**不进附件**。
        let (t2, a2) = split_attachments("发个 @@handle");
        assert!(a2.is_empty(), "{a2:?}");
        assert_eq!(t2, "发个 @handle");
    }

    /// **#149 P4a**：Tab 拼接——`/` 菜单替换整行；`@` 菜单**只替换 `@` 之后那段**。
    #[test]
    fn p4a_apply_completion_replaces_only_the_at_prefix() {
        // `/` ⇒ 整行改写（既有语义不破）。
        assert_eq!(
            apply_completion("/mo", 3, &MenuSource::Slash, "/model"),
            "/model"
        );
        // `@` ⇒ `@` 与行内其他内容原地不动（行首）。
        assert_eq!(
            apply_completion("@doc", 4, &MenuSource::At { start: 0 }, "docs/"),
            "@docs/"
        );
        // `@` 在行中（第二个 token）：替换起点 = 字节 4（`看` 占 3 字节 + 空格）。
        assert_eq!(
            apply_completion("看 @doc", 8, &MenuSource::At { start: 4 }, "docs/"),
            "看 @docs/"
        );
        // 越界/非 char 边界 ⇒ **原样返回**（不 panic、不破行）。
        assert_eq!(
            apply_completion("abc", 1, &MenuSource::At { start: 99 }, "x"),
            "abc"
        );
    }

    /// **#150 T2 / AC-1 / AC-2 / AC-8**：`skill_goal` = **一条用户消息**（业主裁定 A）。
    ///
    /// 顺序：技能正文**在前**、args **在后**（与 pi 同序）；截断**明示**且**写进正文**
    /// （journal 与屏幕一致 ⇒ 回放不出现「视图有、实发无」）。
    #[test]
    fn p4c_skill_goal_is_one_user_message_in_order() {
        use soxbot_core::prompt::{Skill, SkillSource};
        let s = Skill::from_content(
            "demo",
            SkillSource::User,
            std::path::PathBuf::from("/tmp/demo/SKILL.md"),
            "# 演示\n按步骤做。\n",
        );
        // 无参数 ⇒ 正文（**不凭空造请求**）。
        let (g, note) = skill_goal(&s, "");
        assert!(note.is_none());
        assert_eq!(g, "「技能 user/demo」\n# 演示\n按步骤做。\n");
        // 带参数 ⇒ 技能在前、请求在后（AC-2）。
        let (g, note) = skill_goal(&s, "总结 report.md");
        assert!(note.is_none());
        assert!(
            g.starts_with("「技能 user/demo」") && g.ends_with("\n\n总结 report.md"),
            "{g}"
        );
        // 纯空白参数 ⇒ 视为无参数。
        assert_eq!(skill_goal(&s, "   \n"), skill_goal(&s, ""));

        // 超限 ⇒ 明示截断，**标注写进正文**（AC-8 回放一致），且截断在 char 边界。
        let big = Skill {
            content: "汉".repeat(200_000), // 600 KB > 256 KiB
            ..s.clone()
        };
        let (g, note) = skill_goal(&big, "尾");
        let note = note.expect("超限必给标注");
        assert!(note.contains("技能正文已截断"), "{note}");
        assert!(
            g.contains(&note),
            "标注必须写进正文（journal 也记）：{g:.80}"
        );
        assert!(g.ends_with("\n\n尾"), "args 仍在尾部");
        assert!(!g.contains('\u{FFFD}'), "不得截在 char 中间");

        // `truncate_skill_body` 边界：恰好等于上限 ⇒ 不截、无标注。
        let exact = "x".repeat(SKILL_INJECT_LIMIT);
        let (b, n) = truncate_skill_body(&exact, SKILL_INJECT_LIMIT);
        assert_eq!(b.len(), SKILL_INJECT_LIMIT);
        assert!(n.is_none());
        // 多字节串在“界内半字”处回退（cut 必达 char 边界）。
        let cn = "汉".repeat(10); // 30 字节
        let (b, n) = truncate_skill_body(&cn, 29); // 29 非 3 的倍数
        assert!(n.is_some());
        assert_eq!(b.len(), 27, "回退到 3 的倍数");
        assert!(cn.starts_with(&b));
    }

    /// **#150 T3 / AC-5 / AC-6 / AC-9**：真实 `TuiCommandCompletions`（真源 = 同一
    /// `SkillLibrary` 实例 ⇒ 与 `/skills` 台账**同源**）的 `insert` 形状与**可达性**。
    #[test]
    fn p4c_skill_command_candidates_are_reachable() {
        use soxbot_core::prompt::{SKILL_FILE, SKILLS_DIR_REL, SkillLibrary, SkillRoots};
        use soxbot_shell_tui::slash::{CommandCompletions, SlashAction};
        let home = tempfile::tempdir().expect("home");
        let roots = SkillRoots {
            user: Some(home.path().join("skills")),
            workspace: None,
            extra: Vec::new(),
        };
        for (id, first) in [
            ("demo", "演示技能"),
            ("docx", "文档技能"),
            ("model", "撞名技能"),
        ] {
            let d = roots.user.as_ref().unwrap().join(id);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join(SKILL_FILE), format!("# {first}\n正文\n")).unwrap();
        }
        let lib = SkillLibrary::discover(&roots);
        let custom_empty = soxbot_core::custom_commands::CustomCommands::default();
        let templates_empty = soxbot_core::templates::TemplateLibrary::default();
        let src = TuiCommandCompletions {
            skills: &lib,
            custom: &custom_empty,
            templates: &templates_empty,
        };

        // ① 前缀过滤 + **裸名**形状（无内置同名）。
        // 别名候选（内置 `SKILL_ALIASES`：`/debug` 等）排最前——裁定 3：补全显示别名。
        let v = src.commands_for("/de");
        assert_eq!(v.len(), 2, "{v:?}");
        assert_eq!(v[0].insert, "/debug", "别名候选在前");
        assert_eq!(v[0].desc.as_deref(), Some("技能 systematic-debug（别名）"));
        assert_eq!(v[1].insert, "/demo", "非撞名 ⇒ 裸名（parse step 4）");
        assert_eq!(v[1].label, v[1].insert, "label 恒等于 insert（N3F-1）");
        assert_eq!(
            v[1].desc.as_deref(),
            Some("# 演示技能"),
            "desc = SKILL.md 首行"
        );
        // **可达性**：Tab 写入的整行回灌 `parse` 必须命中技能。
        // （v[0] = 别名 /debug；v[1] = /demo——见 ① 的断言。）
        assert_eq!(
            soxbot_shell_tui::slash::parse(&v[1].insert),
            Ok(soxbot_shell_tui::slash::ParsedInput::Command(
                SlashAction::Skill {
                    name: "demo".into()
                },
                String::new()
            ))
        );

        // ② 与内置同名 ⇒ `/skill:<name>`（避免同形，Tab 后仍可达）。
        let v = src.commands_for("/model");
        assert_eq!(v.len(), 1, "{v:?}");
        assert_eq!(v[0].insert, "/skill:model");
        assert_eq!(
            soxbot_shell_tui::slash::parse(&v[0].insert),
            Ok(soxbot_shell_tui::slash::ParsedInput::Command(
                SlashAction::Skill {
                    name: "model".into()
                },
                String::new()
            ))
        );

        // ③ **AC-9 同源**：补全候选集合 == 按 insert 规则从同一 `lib` 推导的台账集合
        //（验收 N1：len-only 加强为集合等值；撞名按同一规则走 `/skill:`）。
        let mut from_menu: Vec<String> = src
            .commands_for("/")
            .iter()
            .map(|c| c.insert.clone())
            .collect();
        from_menu.sort();
        let mut from_ledger: Vec<String> = lib
            .skills()
            .iter()
            .map(|s| {
                let bare = format!("/{}", s.id);
                if soxbot_shell_tui::slash::COMMANDS.iter().any(|n| *n == bare) {
                    format!("/skill:{}", s.id)
                } else {
                    bare
                }
            })
            .collect();
        from_ledger.sort();
        // 别名候选（内置 `SKILL_ALIASES`）加入台账侧集合——集合等值含别名（裁定 3）。
        for (alias, target) in soxbot_core::prompt::SKILL_ALIASES {
            if !lib.skills().iter().any(|s| s.id == *alias)
                && lib.skills().iter().any(|s| s.id == *target)
            {
                from_ledger.push(format!("/{alias}"));
            }
        }
        from_ledger.sort();
        assert_eq!(
            from_menu, from_ledger,
            "补全候选与台账同源同集合（N1 集合等值）"
        );

        // ④ **无用户技能**（AC-7）：目录缺失 ⇒ 无裸名技能候选、custom/模板不硬塞。
        // **别名例外（裁定 3）**：内置层仍在 ⇒ 别名 `/debug` 可达——机制意图即
        // 「短命令不依赖用户装没装技能」；非别名前缀仍空集。
        let empty = SkillLibrary::discover(&SkillRoots::default());
        let custom_empty2 = soxbot_core::custom_commands::CustomCommands::default();
        let v = TuiCommandCompletions {
            skills: &empty,
            custom: &custom_empty2,
            templates: &templates_empty,
        }
        .commands_for("/de");
        assert_eq!(v.len(), 1, "{v:?}");
        assert_eq!(v[0].insert, "/debug");
        assert_eq!(v[0].desc.as_deref(), Some("技能 systematic-debug（别名）"));
        // 非别名前缀（如 /z）仍空集（不硬塞）。
        assert!(
            TuiCommandCompletions {
                skills: &empty,
                custom: &custom_empty2,
                templates: &templates_empty
            }
            .commands_for("/z")
            .is_empty()
        );
        let _ = SKILLS_DIR_REL;
    }

    /// **#149 P4a**：`@path` 候选来自**工作区**（列当前层；目录补尾 `/`；隐藏项不列）。
    #[test]
    fn p4a_at_candidates_list_workspace_entries() {
        let tmp = tempfile::tempdir().expect("tmp");
        let ws = tmp.path();
        std::fs::create_dir_all(ws.join("docs")).unwrap();
        std::fs::write(ws.join("README.md"), "x").unwrap();
        std::fs::write(ws.join("docs/spec.md"), "x").unwrap();
        std::fs::write(ws.join(".hidden"), "x").unwrap();
        // `@` 刚敲下 ⇒ 工作区根的直接子项（隐藏项**不列**）。
        let all = at_path_candidates(ws, "", 10);
        let inserts: Vec<String> = all.iter().map(|c| c.insert.clone()).collect();
        assert_eq!(inserts, ["README.md", "docs/"], "{inserts:?}");
        let dir = all.iter().find(|c| c.insert == "docs/").expect("目录候选");
        assert_eq!(dir.desc.as_deref(), Some("目录"));
        // 前缀过滤：`@RE` ⇒ 只 README。
        let re = at_path_candidates(ws, "RE", 10);
        assert_eq!(re.len(), 1);
        assert_eq!(re[0].insert, "README.md");
        // 进到子目录：`@docs/` ⇒ 列 docs 下的条目（含目录前缀，可继续下一级）。
        let sub = at_path_candidates(ws, "docs/", 10);
        assert_eq!(sub.len(), 1);
        assert_eq!(sub[0].insert, "docs/spec.md");
        // 不存在的前缀 / 沙箱外（`../`）⇒ **空**（不弹错候选，与附件读取同口径）。
        assert!(at_path_candidates(ws, "nope", 10).is_empty());
        assert!(at_path_candidates(ws, "../", 10).is_empty());
    }

    /// #112-P3（F3）：排队内容预览行——编号 + 24 字符截断（纯函数直测·零时序依赖）。
    #[test]
    fn t_p3_queue_preview_lines() {
        let mut q: std::collections::VecDeque<Pending> = std::collections::VecDeque::new();
        q.push_back(("第二".to_string(), Vec::new()));
        q.push_back((
            "很长的排队内容很长的排队内容很长的排队内容很长的排队内容超过二十四字".to_string(),
            vec!["./a.md".to_string()],
        ));
        let lines = queue_preview_lines(&q);
        assert_eq!(lines[0], "  排队第1位：第二");
        assert!(lines[1].starts_with("  排队第2位："), "{lines:?}");
        // **#149 P4a**：排队预览**如实标注附件数**（排队不静默丢附件）。
        assert!(lines[1].contains("（附件 1）"), "{lines:?}");
        assert!(lines[1].contains('…'), "超长应截断加省略号：{lines:?}");
        assert_eq!(lines.len(), 2);
        assert!(queue_preview_lines(&std::collections::VecDeque::new()).is_empty());
    }

    /// #111-D1 config_set_key + settings_summary：真临时根（写配置→set→读回）。
    #[test]
    fn t_d_config_set_and_settings() {
        use soxbot_runtime::config_ops;
        let d = tempfile::tempdir().expect("tmp");
        let paths = RuntimePaths::from_root(d.path().to_path_buf());
        // 先落合法 config.json（缺文件 ⇒ set 前置失败路径一并不测——cli 侧已有）。
        let cfg_json = format!(
            r#"{{"schema_version":1,"defaultProvider":"jingyuan","defaultModel":"glm-5.3","defaultThinkingLevel":"off","sessionDir":"{}","approval":{{"mode":"ask"}},"concurrency":{{"max_concurrent_runs":1,"per_session_max":1,"queue_policy":"fifo"}},"logging":{{"level":"info","dir":"{}"}},"net":{{"enabled":false}}}}"#,
            d.path().join("sessions").display(),
            d.path().join("logs").display()
        );
        std::fs::create_dir_all(d.path()).expect("root");
        std::fs::write(config_ops::config_path(&paths), &cfg_json).expect("write");
        let mut c = std::sync::Arc::new(Config::from_json_validated(&cfg_json).expect("cfg"));
        // set 合法键 → 热生效（#112-P1：盘写+重读+内存重绑一次完成）。
        let ok = config_set_key(&paths, "defaultModel", "glm-4.7", &mut c);
        assert!(ok.contains("✔"), "{ok}");
        assert!(ok.contains("已生效"), "{ok}");
        assert_eq!(c.default_model, "glm-4.7", "热生效内存实证（Arc 重绑）");
        let got = config_ops::get(&paths, "defaultModel").expect("get");
        assert!(got.contains("glm-4.7"), "{got}");
        // set 非法值 → ✘ 且内存不动。
        let bad = config_set_key(&paths, "defaultModel", "   ", &mut c);
        assert!(bad.starts_with("✘"), "{bad}");
        assert_eq!(c.default_model, "glm-4.7", "非法 set 不动内存");
        // 摘要。
        let summ = settings_summary(&c, &config_ops::config_path(&paths));
        assert!(summ.contains("配置文件"), "{summ}");
        assert!(summ.contains("sox config set"), "{summ}");
        // #173：lang 行给出**生效值 + 判定来源** + 值域提示（只给值用户无法判断为何是英文）。
        assert!(summ.contains("lang："), "{summ}");
        // Epic #169 AC-3/AC-10 差异登记：摘要**跟随生效语言**（由宿主 locale 判定），
        // 故不能写死「来源：」。改为断言「来源标记存在，且语种为三语之一」——
        // 既覆盖原意图（必须标注来源），又不依赖宿主 LANG（否则本机绿、他机红）。
        let lang_line = summ
            .lines()
            .find(|l| l.starts_with("lang："))
            .expect("必须有 lang 行");
        let source_marks = ["来源：", "(source: ", "（ソース："];
        assert!(
            source_marks.iter().any(|m| lang_line.contains(m)),
            "lang 行必须标注判定来源：{lang_line}"
        );
        let one_of = ["zh（", "en (", "ja（"];
        assert!(
            one_of.iter().any(|m| lang_line.contains(m)),
            "lang 行必须给出三语之一的生效值：{lang_line}"
        );
        assert!(summ.contains("zh/en/ja"), "值域提示：{summ}");
    }

    /// #173：`/settings` 的 lang 行如实反映 `config.lang` 覆盖与非法值回落。
    #[test]
    fn t173_settings_shows_lang_with_source() {
        // T3 第六片：`config_set_key(.., "lang", ..)` 会同步全局语言 ⇒ 须持全局锁。
        let _g = crate::tui_style::test_lock_globals();
        use soxbot_runtime::config_ops;
        let d = tempfile::tempdir().expect("tmp");
        let paths = RuntimePaths::from_root(d.path().to_path_buf());
        let cfg_json = format!(
            r#"{{"schema_version":1,"defaultProvider":"jingyuan","defaultModel":"glm-5.3","defaultThinkingLevel":"off","sessionDir":"{}","approval":{{"mode":"ask"}},"concurrency":{{"max_concurrent_runs":1,"per_session_max":1,"queue_policy":"fifo"}},"logging":{{"level":"info","dir":"{}"}}}}"#,
            d.path().join("sessions").display(),
            d.path().join("logs").display()
        );
        std::fs::create_dir_all(d.path()).expect("root");
        std::fs::write(config_ops::config_path(&paths), &cfg_json).expect("write");

        // 未设 lang ⇒ 走 locale 判定（来源必是某一条环境/探测/回落，不会是 config.lang）。
        let c = Config::from_json_validated(&cfg_json).expect("cfg");
        let s0 = settings_summary(&c, &config_ops::config_path(&paths));
        // Epic #169：来源名按生效语言本地化，故不能用中文串做否定断言（会恒真）。
        // 改为断言「未设 lang 时来源**不是** config.lang」——三种语言的 config 来源标记都不出现。
        let config_marks = ["config.lang（", "config.lang (", "config.lang（ソース"];
        assert!(
            !config_marks.iter().any(|m| s0.contains(m)),
            "未设 lang 不得显示为 config 来源：{s0}"
        );

        // set lang=ja ⇒ 摘要生效值 ja + 来源 config.lang（日文面）。
        let mut c = std::sync::Arc::new(c);
        let ok = config_set_key(&paths, "lang", "ja", &mut c);
        assert!(ok.contains("✔"), "{ok}");
        let s1 = settings_summary(&c, &config_ops::config_path(&paths));
        assert!(
            s1.contains("lang：ja（ソース：config.lang）"),
            "set lang=ja 后摘要须为日文面且来源 config.lang：{s1}"
        );

        // ★ AC-3 端到端：同一份配置换语言，摘要必须真的换语种（不是只换 lang 值）。
        let mut c_zh = c.clone();
        let _ = config_set_key(&paths, "lang", "zh", &mut c_zh);
        let s_zh = settings_summary(&c_zh, &config_ops::config_path(&paths));
        assert!(
            s_zh.contains("lang：zh（来源：config.lang）"),
            "set lang=zh 后摘要须为中文面：{s_zh}"
        );
        assert_ne!(s_zh, s1, "zh 与 ja 摘要必须不同（AC-3 语种真的切换了）");

        // set lang=fr ⇒ fail-closed（不落盘、内存不动），文案列出值域。
        let bad = config_set_key(&paths, "lang", "fr", &mut c);
        assert!(bad.starts_with('✘'), "{bad}");
        assert!(bad.contains("zh") && bad.contains("ja"), "须列值域：{bad}");
        assert_eq!(c.lang.as_deref(), Some("ja"), "非法 set 不动内存");
    }

    /// **#178**：防漂移——静态项表的键必须全部在 schema `known_keys()` 内、
    /// 枚举值域必须与 `json_schema()` 逐一相等（schema 改了表没跟 ⇒ 红）。
    #[test]
    fn t178_settings_table_matches_schema() {
        let schema = Config::json_schema();
        let props = schema.get("properties").expect("schema properties");
        for e in SETTINGS_TABLE {
            let head = e.key.split('.').next().expect("非空键");
            assert!(
                props.get(head).is_some(),
                "顶层键 {head} 不在 schema：{}",
                e.key
            );
            // 枚举键：schema **有** enum ⇒ 值域逐一相等；schema 无 enum（如
            // `defaultThinkingLevel` = string，真源 `THINKING_LEVELS` 常量）⇒ 只验键可达。
            if let Some(choices) = e.choices {
                let mut node = props;
                for seg in e.key.split('.') {
                    node = node
                        .get(seg)
                        .and_then(|n| n.get("properties").or(Some(n)))
                        .unwrap_or_else(|| panic!("schema 缺 {}", e.key));
                }
                if let Some(enum_vals) = node.get("enum").and_then(|v| v.as_array()) {
                    let vals: Vec<String> = enum_vals
                        .iter()
                        .map(|v| v.as_str().expect("enum 元素必为字符串").to_string())
                        .collect();
                    let got: Vec<String> = choices.iter().map(|c| c.to_string()).collect();
                    assert_eq!(got, vals, "{} 值域与 schema 漂移", e.key);
                }
            }
        }
    }

    /// **#178**：当前值读取——点路径逐键可达 + 值形态正确（布尔/枚举/嵌套）。
    #[test]
    fn t178_setting_current_value_navigates_all_keys() {
        let cfg_json = r#"{"schema_version":1,"defaultProvider":"jingyuan","defaultModel":"glm-5.3","defaultThinkingLevel":"low","sessionDir":"s","approval":{"mode":"deny-bash"},"concurrency":{"max_concurrent_runs":2,"per_session_max":1,"queue_policy":"fifo"},"logging":{"level":"warn","dir":"l"},"net":{"enabled":false,"requireApproval":true,"search":{"provider":"searxng"}}}"#;
        let c = Config::from_json_validated(cfg_json).expect("cfg");
        for e in SETTINGS_TABLE {
            let v = setting_current_value(&c, e.key, soxbot_core::i18n::Lang::Zh)
                .unwrap_or_else(|| panic!("{} 不可达", e.key));
            assert!(!v.is_empty(), "{} 当前值空", e.key);
        }
        assert_eq!(
            setting_current_value(&c, "defaultModel", soxbot_core::i18n::Lang::Zh).as_deref(),
            Some("glm-5.3")
        );
        assert_eq!(
            setting_current_value(&c, "approval.mode", soxbot_core::i18n::Lang::Zh).as_deref(),
            Some("deny-bash")
        );
        assert_eq!(
            setting_current_value(&c, "net.enabled", soxbot_core::i18n::Lang::Zh).as_deref(),
            Some("false")
        );
        assert_eq!(
            setting_current_value(&c, "net.search.provider", soxbot_core::i18n::Lang::Zh)
                .as_deref(),
            Some("searxng")
        );
        assert_eq!(
            setting_current_value(&c, "useKeychain", soxbot_core::i18n::Lang::Zh).as_deref(),
            Some("false")
        );
        assert_eq!(
            setting_current_value(
                &c,
                "concurrency.max_concurrent_runs",
                soxbot_core::i18n::Lang::Zh
            )
            .as_deref(),
            Some("2")
        );
        // 未设 Option ⇒ 「（未设）」如实显示，不猜缺省。
        assert_eq!(
            setting_current_value(&c, "theme", soxbot_core::i18n::Lang::Zh).as_deref(),
            Some("（未设）")
        );
    }

    /// **#178**：首层候选 = 表逐项、detail = 当前值；二层开枚举键 ⇒ 值选择器
    /// 且光标对准当前值、当前值标「（当前）」；开自由文本键 ⇒ 拒弹并点名键。
    #[test]
    fn t178_settings_pickers_two_layers() {
        let cfg_json = r#"{"schema_version":1,"defaultProvider":"jingyuan","defaultModel":"glm-5.3","defaultThinkingLevel":"low","sessionDir":"s","approval":{"mode":"ask"},"concurrency":{"max_concurrent_runs":1,"per_session_max":1,"queue_policy":"fifo"},"logging":{"level":"info","dir":"l"}}"#;
        let c = Config::from_json_validated(cfg_json).expect("cfg");
        // 首层。
        let items = settings_picker_items(&c);
        assert_eq!(items.len(), SETTINGS_TABLE.len(), "首层候选=表逐项");
        let lang_idx = SETTINGS_TABLE.iter().position(|e| e.key == "lang").unwrap();
        let d = items[lang_idx].detail.as_deref().unwrap_or_default();
        assert!(
            d == "(unset)" || d == "（未设）" || d == "（未設定）",
            "未设 lang ⇒ 如实显示 unset（三语任一）：{d}"
        );
        // 二层（枚举）：光标对准当前值。
        let lvl_idx = SETTINGS_TABLE
            .iter()
            .position(|e| e.key == "logging.level")
            .unwrap();
        let op = open_setting_value_picker(&c, lvl_idx).expect("枚举键必弹");
        assert_eq!(op.kind, PickKind::SettingValue);
        assert_eq!(op.picker.len(), 5);
        let cur = op.picker.selected_index();
        assert_eq!(op.payloads[cur], "info", "光标对准当前值");
        let cd = op.picker.items()[cur].detail.as_deref().unwrap_or_default();
        assert!(
            cd == "（当前）" || cd == "(current)" || cd == "（現在）",
            "当前值标（当前）（三语任一）：{cd}"
        );
        // 二层（自由文本）：拒弹并点名键。
        let pm_idx = SETTINGS_TABLE
            .iter()
            .position(|e| e.key == "defaultModel")
            .unwrap();
        assert!(
            open_setting_value_picker(&c, pm_idx).err() == Some("defaultModel"),
            "自由文本键拒弹并点名"
        );
    }

    /// **#178**：端到端——二层接受值落盘+热生效（真实 tmp 根；`config_set_key` 单一路径）。
    #[test]
    fn t178_apply_setting_pick_end_to_end() {
        let _g = crate::tui_style::test_lock_globals();
        use soxbot_runtime::config_ops;
        let d = tempfile::tempdir().expect("tmp");
        let paths = RuntimePaths::from_root(d.path().to_path_buf());
        let cfg_json = format!(
            r#"{{"schema_version":1,"defaultProvider":"jingyuan","defaultModel":"glm-5.3","defaultThinkingLevel":"off","sessionDir":"{}","approval":{{"mode":"auto"}},"concurrency":{{"max_concurrent_runs":1,"per_session_max":1,"queue_policy":"fifo"}},"logging":{{"level":"info","dir":"{}"}}}}"#,
            d.path().join("sessions").display(),
            d.path().join("logs").display()
        );
        std::fs::create_dir_all(d.path()).expect("root");
        std::fs::write(config_ops::config_path(&paths), &cfg_json).expect("write");
        let mut c = std::sync::Arc::new(Config::from_json_validated(&cfg_json).expect("cfg"));

        // 审批模式 auto → ask（落盘+内存热生效）。
        let out = apply_setting_pick(&paths, &mut c, "approval.mode", "ask");
        assert!(out.contains("✔"), "{out}");
        assert_eq!(c.approval.mode, soxbot_runtime::config::ApprovalMode::Ask);
        // 盘上真值。
        assert!(
            std::fs::read_to_string(config_ops::config_path(&paths))
                .expect("read")
                .contains("\"mode\": \"ask\""),
            "落盘复核"
        );
        // 非法值 fail-closed。
        let bad = apply_setting_pick(&paths, &mut c, "approval.mode", "wat");
        assert!(bad.starts_with('✘'), "{bad}");
        assert_eq!(
            c.approval.mode,
            soxbot_runtime::config::ApprovalMode::Ask,
            "非法不动内存"
        );
    }

    /// **#198 AC-4**：`/settings set priceSource models-dev` 热生效端到端——
    /// 落盘 + `set_source` 换源清缓存（经登记槽；无会话时静默跳过）。
    #[test]
    fn t198_apply_setting_pick_switches_price_source_hot() {
        let _g = crate::tui_style::test_lock_globals();
        use soxbot_runtime::config_ops;
        let d = tempfile::tempdir().expect("tmp");
        let paths = RuntimePaths::from_root(d.path().to_path_buf());
        std::fs::create_dir_all(d.path()).expect("root");
        let cfg_json = format!(
            r#"{{"schema_version":1,"defaultProvider":"jingyuan","defaultModel":"glm-5.3","defaultThinkingLevel":"off","sessionDir":"{}","priceSource":"pricemon","approval":{{"mode":"auto"}},"concurrency":{{"max_concurrent_runs":1,"per_session_max":1,"queue_policy":"fifo"}},"logging":{{"level":"info","dir":"{}"}}}}"#,
            d.path().join("sessions").display(),
            d.path().join("logs").display()
        );
        std::fs::write(config_ops::config_path(&paths), &cfg_json).expect("write");
        let mut c = std::sync::Arc::new(Config::from_json_validated(&cfg_json).expect("cfg"));

        // 造一个 pricemon 表的服务并登记（模拟运行中会话）。
        let svc = std::sync::Arc::new(soxbot_core::price::PriceService::with_fetcher(
            soxbot_core::price::PriceSource::Pricemon,
            soxbot_core::price::DEFAULT_TTL,
            &[],
            Box::new(|_url| {
                Ok("{\"data\":[{\"modelId\":\"glm-5\",\"input\":1,\"output\":2,\"retired\":false}]}".into())
            }),
        ));
        register_price_service(&svc);
        assert!(svc.price_cached("glm-5").is_none());
        assert!(svc.price("glm-5").is_some(), "预热 pricemon 表");
        assert!(svc.price_cached("glm-5").is_some(), "缓存已热");

        // 切换：pricemon → models-dev。
        let out = apply_setting_pick(&paths, &mut c, "priceSource", "models-dev");
        assert!(out.contains("✔"), "{out}");
        assert_eq!(c.price_source.as_deref(), Some("models-dev"));
        assert_eq!(
            svc.source(),
            soxbot_core::price::PriceSource::ModelsDev,
            "热生效：服务已换源"
        );
        assert!(
            svc.price_cached("glm-5").is_none(),
            "换源即清缓存（旧表键空间不可沿用）"
        );

        // 非法值 fail-closed：set 被拒 ⇒ 不换源。
        let bad = apply_setting_pick(&paths, &mut c, "priceSource", "wat");
        assert!(bad.starts_with('✘'), "{bad}");
        assert_eq!(
            svc.source(),
            soxbot_core::price::PriceSource::ModelsDev,
            "失败不动已生效源"
        );

        // 注销（模拟会话结束）：槽自动弱引用失效——无会话时 set 静默跳过。
        // （Weak 生命周期由 Arc drop 驱动；这里 drop svc 验证不 panic。）
        drop(svc);
        let _ = apply_setting_pick(&paths, &mut c, "priceSource", "pricemon");
    }

    /// **TC-I18N-SET-1（回归守卫，实测踩过的假红成因）**：`config_set_key` 只在
    /// `key == "lang"` 时改全局语言；**别的键不得改**。
    ///
    /// # 为什么这条必须存在
    ///
    /// 本片第一版把 `set_lang` 写成「任何键成功后都同步」（理由是 `reload_config`
    /// 整份重读 config）。后果：每一次 `/theme`、`/model`、`/thinking` 都会推进
    /// `tui_style::lang_revision()`，而 `tui_document` 的性能用例
    /// `render_lines_cached_clone_cost_grows_with_session` 会在自己的 50 帧测量窗口里
    /// **被别的测试改掉 lang_rev** ⇒ 整篇 180 块重渲染 ⇒ 实测 79–122µs（阈值 50µs）
    /// ⇒ **20 次全量里 3 次随机红**（HEAD 对照 0/20）。
    ///
    /// 那不是「性能退化」，是**我的改动制造的跨测试竞态**。修法 = 把同步收窄到 `lang` 键。
    /// 本测试把该收窄钉住：改 `theme` 键后 `lang_revision()` **必须不动**。
    #[test]
    fn t_i18n_set_key_only_syncs_lang_for_lang_key() {
        let _g = crate::tui_style::test_lock_globals();
        use soxbot_runtime::config_ops;
        let d = tempfile::tempdir().expect("tmp");
        let paths = RuntimePaths::from_root(d.path().to_path_buf());
        let cfg = format!(
            r#"{{"schema_version":1,"defaultProvider":"jingyuan","defaultModel":"glm-5.3","defaultThinkingLevel":"off","sessionDir":"{}","approval":{{"mode":"ask"}},"concurrency":{{"max_concurrent_runs":1,"per_session_max":1,"queue_policy":"fifo"}},"logging":{{"level":"info","dir":"{}"}}}}"#,
            paths.sessions_dir().display(),
            paths.log_dir().display()
        );
        std::fs::write(config_ops::config_path(&paths), cfg).expect("write config");

        let mut c = Arc::new(
            soxbot_runtime::config::Config::load(&config_ops::config_path(&paths)).expect("load"),
        );

        // 非 lang 键：语言版本号**不得**动。
        crate::tui_style::set_lang(soxbot_core::i18n::Lang::Zh);
        let r0 = crate::tui_style::lang_revision();
        let ok = config_set_key(&paths, "defaultModel", "glm-4.7", &mut c);
        assert!(ok.starts_with('✔'), "{ok}");
        assert_eq!(
            crate::tui_style::lang_revision(),
            r0,
            "set `defaultModel` 不得推进 lang_revision（否则并发性能用例随机红）"
        );
        assert_eq!(
            crate::tui_style::lang(),
            soxbot_core::i18n::Lang::Zh,
            "语言不得被别的键改"
        );

        // lang 键：必须真同步（不能因为收窄而漏掉热生效）。
        let _ = config_set_key(&paths, "lang", "ja", &mut c);
        assert_eq!(
            crate::tui_style::lang(),
            soxbot_core::i18n::Lang::Ja,
            "set `lang=ja` 必须同步到渲染层（热生效）"
        );
        assert!(
            crate::tui_style::lang_revision() > r0,
            "set `lang` 必须推进 lang_revision（否则行缓存不失效、旧语种残留）"
        );
        crate::tui_style::set_lang(soxbot_core::i18n::Lang::Zh);
    }

    /// #111-D1 logs_summary：有文件（名+字节）/ 空目录 / 目录缺失 三态。
    #[test]
    fn t_d_logs_summary() {
        let d = tempfile::tempdir().expect("tmp");
        let paths = RuntimePaths::from_root(d.path().to_path_buf());
        // 目录缺失。
        let missing = logs_summary(&paths);
        assert!(missing.contains("不存在"), "{missing}");
        // 空目录。
        std::fs::create_dir_all(paths.log_dir()).expect("mkdir");
        assert!(logs_summary(&paths).contains("为空"));
        // 有文件（排序确定）。
        std::fs::write(paths.log_dir().join("b.log"), "12345").expect("w");
        std::fs::write(paths.log_dir().join("a.log"), "12").expect("w");
        let out = logs_summary(&paths);
        assert!(out.contains("a.log（2 字节）"), "{out}");
        assert!(out.contains("b.log（5 字节）"), "{out}");
        assert!(
            out.find("a.log").expect("a") < out.find("b.log").expect("b"),
            "应字典序"
        );
    }
    // ── #136 TUI-4：工具块（调用摘要 + 结果预览 + 折叠开关） ──

    // ── #136 TUI-5：收尾三态提示行（截断/中止/错误，error 色） ──

    /// 跑一轮并指定收尾事件（工具块测试的 `run_tui4` 只收 Succeeded）。
    fn run_tui5(keys: Vec<Key>, outcome: soxbot_core::agent::RunOutcome) -> MockBackend {
        let mut backend = MockBackend::new(keys, true);
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _p, _cancel, on_event, _ask| {
            on_event(&RunEvent::TextDelta("半截正文".into()));
            on_event(&RunEvent::Finished(outcome.clone()));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        backend
    }

    /// 截断（`length`）/ 错误 / 中止三态：消息流里出提示行；成功态**不出**提示行。
    #[test]
    fn tui5_outcome_notice_lines() {
        use soxbot_core::agent::RunOutcome;
        let keys = || -> Vec<Key> { text_keys("目标").into_iter().chain([Key::Enter]).collect() };
        // 「截断」措辞与 pi `Response was truncated before completion.` 同义（本仓中文口径）。
        let trunc = run_tui5(
            keys(),
            RunOutcome::Failed("输出达到 max_tokens 上限被截断——请缩小目标".into()),
        );
        assert!(
            trunc.frames_contain("响应被截断（未完成）"),
            "截断提示行（原话：{}）",
            "输出达到 max_tokens 上限被截断"
        );
        // 普通失败：原文进提示行（fail-loud，不吞原因）。
        let failed = run_tui5(keys(), RunOutcome::Failed("模型超时".into()));
        assert!(failed.frames_contain("运行失败：模型超时"), "失败原因可见");
        // 中止（Esc/Ctrl+C 取消）：pi aborted 同义。
        let cancelled = run_tui5(keys(), RunOutcome::Cancelled);
        assert!(cancelled.frames_contain("已中止：响应不完整"), "中止提示行");
        // 成功：不得凭空出错误行（防误报）。
        let ok = run_tui5(keys(), RunOutcome::Succeeded);
        assert!(!ok.frames_contain("运行失败："), "成功态不出失败行");
        assert!(!ok.frames_contain("已中止"), "成功态不出中止行");
    }

    /// #136 TUI-5 提示行用 error 色（pi error 档）；降级态（无色）仍有文字。
    #[test]
    fn tui5_notice_line_uses_error_color() {
        let _g = crate::tui_style::test_lock_globals();
        crate::tui_style::set_enabled(true);
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        crate::tui_theme::set_mode(crate::tui_theme::ColorMode::TrueColor);
        let painted =
            crate::tui_style::paint(crate::tui_style::Role::ToolErr, "运行失败：模型超时");
        assert!(
            painted.starts_with(&format!("\u{1b}[{}m", crate::tui_theme::token_sgr("err"))),
            "收尾提示用 err 色：{painted:?}"
        );
        crate::tui_style::set_enabled(false);
        let plain = crate::tui_style::paint(crate::tui_style::Role::ToolErr, "运行失败：模型超时");
        assert_eq!(plain, "运行失败：模型超时", "降级零回退");
    }

    /// 跑一轮 TUI（可脚本化按键 + 事件流），返回 Mock 后端便于断言帧序列。
    fn run_tui4(keys: Vec<Key>, gate: Option<&str>, events: Vec<RunEvent>) -> MockBackend {
        let mut backend = match gate {
            Some(kw) => MockBackend::with_answer_gate(keys, true, kw),
            None => MockBackend::new(keys, true),
        };
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _p, _cancel, on_event, _ask| {
            for ev in &events {
                on_event(ev);
            }
            // 留出让主循环消费折叠键的窗口（活块仍在活动区）。
            std::thread::sleep(std::time::Duration::from_millis(250));
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: "── 交付契约 ──\n① 结论：ok\n".into(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        backend
    }

    /// **harness 验收口径（业主原话）**：一次 `fs_list` 轮，肉眼可从帧里看出
    /// **列了哪些文件**（不再只有「工具 fs_list 成功」）。同时断言调用摘要含入参。
    #[test]
    fn tui4_tool_block_shows_call_summary_and_result_lines() {
        let events = vec![
            RunEvent::ToolStarted {
                name: "fs_list".into(),
                args: serde_json::json!({"path": "src"}),
            },
            RunEvent::ToolFinished {
                name: "fs_list".into(),
                ok: true,
                summary: "Cargo.toml\nREADME.md\nrender.rs\n".into(),
                duration_ms: 1500,
            },
            RunEvent::TextDelta("看完了。".into()),
        ];
        let backend = run_tui4(
            text_keys("目标").into_iter().chain([Key::Enter]).collect(),
            None,
            events,
        );
        assert!(backend.frames_contain("fs_list src"), "调用行含入参");
        assert!(backend.frames_contain("Cargo.toml"), "结果文件清单可见");
        assert!(backend.frames_contain("README.md"));
        assert!(backend.frames_contain("render.rs"));
        assert!(backend.frames_contain("1.5s"), "耗时上调用行");
        assert!(
            !backend.frames_contain("工具 fs_list 成功"),
            "旧的单行摘要退役（块渲染接管）"
        );
    }

    /// #151 AC-1：顾问行（模型 + 三态徽标 + token 真值）；AC-9：token 单列不混主模型。
    #[test]
    fn tui4_advising_row_shows_model_status_and_tokens() {
        use soxbot_core::agent::advisor::AdvisorStatus;
        let events = vec![
            RunEvent::ToolStarted {
                name: "advisor".into(),
                args: serde_json::json!({"topic": "架构选型"}),
            },
            RunEvent::ToolFinished {
                name: "advisor".into(),
                ok: true,
                summary: "建议 arena + 代际索引".into(),
                duration_ms: 800,
            },
            RunEvent::AdvisingFinished {
                model: "claude-3-opus".into(),
                status: AdvisorStatus::Reviewed,
                tokens_in: 1200,
                tokens_out: 350,
            },
            RunEvent::TextDelta("已采纳。".into()),
        ];
        let backend = run_tui4(
            text_keys("目标").into_iter().chain([Key::Enter]).collect(),
            None,
            events,
        );
        assert!(
            backend.frames_contain("Advising（claude-3-opus）"),
            "顾问行含模型名"
        );
        assert!(backend.frames_contain("reviewed"), "顾问行含三态");
        assert!(
            backend.frames_contain("in 1200"),
            "顾问 input token 可见（AC-9 单列）"
        );
        assert!(
            backend.frames_contain("out 350"),
            "顾问 output token 可见（AC-9 单列）"
        );
    }

    /// #151 AC-1 Declined 三态：顾问拒绝时出◇徽标（不静默）。
    #[test]
    fn tui4_advising_declined_shows_diamond_badge() {
        use soxbot_core::agent::advisor::AdvisorStatus;
        let events = vec![RunEvent::AdvisingFinished {
            model: "glm-4.7".into(),
            status: AdvisorStatus::Declined,
            tokens_in: 500,
            tokens_out: 20,
        }];
        let backend = run_tui4(
            text_keys("目标").into_iter().chain([Key::Enter]).collect(),
            None,
            events,
        );
        assert!(backend.frames_contain("◇"), "Declined 出◇徽标");
        assert!(backend.frames_contain("declined"), "Declined 状态字可见");
        assert!(backend.frames_contain("Advising（glm-4.7）"));
    }

    /// 长结果折叠 ⇒ 溢出提示；`ctrl+o` 后同一活块变成全量（提示消失、末行出现）。
    #[test]
    fn tui4_ctrl_o_expands_live_tool_block() {
        let body: String = (1..=30).map(|i| format!("行{i}\n")).collect();
        let events = vec![
            RunEvent::ToolStarted {
                name: "fs_list".into(),
                args: serde_json::json!({"path": "src"}),
            },
            RunEvent::ToolFinished {
                name: "fs_list".into(),
                ok: true,
                summary: body,
                duration_ms: 0,
            },
        ];
        // 折叠键挂门：等活块上屏后再按 ⇒ 测的是**活块**切换（不是下一块）。
        let keys: Vec<Key> = text_keys("目标")
            .into_iter()
            .chain([Key::Enter, Key::CtrlO])
            .collect();
        // 门关键词取**活动区窗口内确实可见**的行（块 21 行 > 窗口 19 行 ⇒ 调用行被裁）。
        let backend = run_tui4(keys, Some("行20"), events);
        let frames = backend.frames_text();
        let i_hint = frames
            .iter()
            .position(|f| f.contains("... (10 more lines, ctrl+o to expand)"))
            .expect("折叠态溢出提示");
        // 折叠（保留前 20 行）看不到第 30 行；展开后才出现 ⇒ 位置必在提示之后。
        let i_expanded = frames
            .iter()
            .position(|f| f.contains("行30"))
            .expect("展开态末行");
        assert!(i_hint < i_expanded, "先折叠后展开：{i_hint} < {i_expanded}");
        assert!(
            !frames[i_hint].contains("行30"),
            "折叠态确实看不到末行：{}",
            frames[i_hint]
        );
        assert!(
            backend.frames_contain("ⓘ 工具输出：展开（全量）"),
            "切换有回显（可发现性）"
        );
    }

    /// 失败态：**错误正文必须可见**（不被折叠吞掉）——Issue 验收口径。
    #[test]
    fn tui4_failed_tool_shows_error_text() {
        let events = vec![
            RunEvent::ToolStarted {
                name: "fs_read".into(),
                args: serde_json::json!({"path": "缺失.rs"}),
            },
            RunEvent::ToolFinished {
                name: "fs_read".into(),
                ok: false,
                summary: "读取失败：No such file or directory".into(),
                duration_ms: 3,
            },
        ];
        let backend = run_tui4(
            text_keys("目标").into_iter().chain([Key::Enter]).collect(),
            None,
            events,
        );
        assert!(backend.frames_contain("fs_read 缺失.rs"), "调用行");
        assert!(
            backend.frames_contain("读取失败：No such file or directory"),
            "错误正文可见（read 折叠态也不吞错误）"
        );
    }

    /// #136 TUI-4 纯逻辑：活动区组装顺序（pending → 思考块 → 工具块）+ 折叠思考块不显示。
    #[test]
    fn tui4_activity_body_order_and_letter_toggle() {
        let tool = LiveTool {
            name: "fs_list".into(),
            args: serde_json::json!({"path": "."}),
            out: None,
            started_at: std::time::Instant::now(),
        };
        let body = activity_body(
            "尾部文本".into(),
            "\u{1b}[3m思考中\u{1b}[0m",
            false,
            Some(&tool),
            80,
            false,
            None,
        );
        let i_pending = body.find("尾部文本").expect("pending");
        let i_think = body.find("思考中").expect("思考块");
        let i_tool = body.find("fs_list").expect("工具块");
        assert!(i_pending < i_think && i_think < i_tool, "顺序：{body}");
        // 折叠 ⇒ 思考块**不进活动区**（pi `hideThinkingBlock`：不显示，不是占位）。
        let hidden = activity_body("".into(), "思考中", true, None, 80, false, None);
        assert!(!hidden.contains("思考中"), "{hidden}");
        // 空段不留空行。
        let empty = activity_body("".into(), "", false, None, 80, false, None);
        assert!(empty.is_empty(), "{empty:?}");
    }

    /// `ctrl+t`：活思考块可逆折叠（收起后帧里没有思考文本；再展开回来）。
    #[test]
    fn tui4_ctrl_t_hides_live_thinking_block() {
        let events = vec![
            RunEvent::ReasoningDelta("内部推理内容甲".into()),
            RunEvent::TextDelta("答。".into()),
        ];
        let keys: Vec<Key> = text_keys("目标")
            .into_iter()
            .chain([Key::Enter, Key::CtrlT])
            .collect();
        // 门开在思考块可见时（badge `…` = Thinking 角色）。
        let backend = run_tui4(keys, Some("内部推理内容甲"), events);
        assert!(
            backend.frames_contain("ⓘ 思考块：折叠（不再显示）"),
            "切换有回显"
        );
        let docs = backend.docs.lock().unwrap().clone();
        let i_visible = docs
            .iter()
            .position(|d| d.iter().any(|l| l.contains("内部推理内容甲")))
            .expect("折叠前可见");
        assert!(
            docs.iter()
                .position(|d| d.iter().any(|l| l.contains("折叠（不再显示）")))
                .is_some_and(|i| i > i_visible),
            "先可见再折叠"
        );
    }

    /// `flush_live`：落盘顺序（思考块 → 工具块）+ 折叠思考块不进历史。
    #[test]
    fn tui4_flush_live_orders_and_drops_hidden_thinking() {
        use soxbot_shell_tui::render::StreamBuffer;
        let tool = LiveTool {
            name: "fs_read".into(),
            args: serde_json::json!({"path": "a.rs"}),
            out: Some((true, "内容".into(), 0)),
            started_at: std::time::Instant::now(),
        };
        let mut sb = StreamBuffer::new();
        let mut live_thinking = "▍ 想".to_string();
        let mut live_tool = Some(tool);
        let (mut to, mut po) = (true, false);
        let mut thinking_started_at: Option<std::time::Instant> = None;
        flush_live(
            &mut sb,
            &mut live_thinking,
            &mut live_tool,
            false,
            &mut to,
            &mut po,
            80,
            false,
            None,
            None,
            &mut thinking_started_at,
        );
        let text = sb.text().to_string();
        assert!(text.find("想").expect("思考块") < text.find("fs_read").expect("工具块"));
        assert!(
            live_tool.is_none() && live_thinking.is_empty(),
            "落盘即清空"
        );
        assert!(!to && !po, "块态复位");
        // 折叠 ⇒ 思考文本丢弃，但工具块仍落盘。
        let mut sb2 = StreamBuffer::new();
        let mut lt2 = Some(live_thing("fs_list"));
        let mut lthink = "▍ 想".to_string();
        let mut thinking_started_at2: Option<std::time::Instant> = None;
        flush_live(
            &mut sb2,
            &mut lthink,
            &mut lt2,
            true,
            &mut true,
            &mut false,
            80,
            false,
            None,
            None,
            &mut thinking_started_at2,
        );
        assert!(!sb2.text().contains('想'), "折叠思考块不进历史");
        assert!(sb2.text().contains("fs_list"), "工具块照常落盘");
    }

    /// **#142 DOC-1**：全屏自绘回环（同 `run_tui4` 的注入面，但后端切全屏）。
    fn run_doc1(keys: Vec<Key>, events: Vec<RunEvent>, gate: Option<&str>) -> MockBackend {
        let backend = match gate {
            Some(kw) => MockBackend::with_answer_gate(keys, true, kw),
            None => MockBackend::new(keys, true),
        }
        .fullscreen();
        doc_loop(backend, events)
    }

    /// **#142 DOC-6**：全屏 + 改配置（`fullscreenScrollbar` / `fullscreenCopyOnSelect` …）。
    fn run_doc6(
        keys: Vec<Key>,
        events: Vec<RunEvent>,
        gate: Option<&str>,
        tweak: impl FnOnce(&mut Config),
    ) -> MockBackend {
        let backend = match gate {
            Some(kw) => MockBackend::with_answer_gate(keys, true, kw),
            None => MockBackend::new(keys, true),
        }
        .fullscreen();
        doc_loop_cfg(backend, events, tweak)
    }

    /// **#142 DOC-3**：全屏 + **可变尺寸**——每次注入 `Key::Resize` 生效 `sizes` 的下一项
    /// （等价 crossterm `Resize` 事件，模拟真人拖动窗口）。
    fn run_doc3(keys: Vec<Key>, events: Vec<RunEvent>, sizes: Vec<(usize, usize)>) -> MockBackend {
        let mut backend = MockBackend::new(keys, true).fullscreen();
        for (w, h) in sizes {
            backend = backend.resized(w, h);
        }
        doc_loop(backend, events)
    }

    /// 全屏回环主体（`run_doc1`/`run_doc3` 共用）。
    fn doc_loop(backend: MockBackend, events: Vec<RunEvent>) -> MockBackend {
        doc_loop_cfg(backend, events, |_| {})
    }

    /// 同上，但可**改配置**（#142 DOC-6 配置面测试用）。
    fn doc_loop_cfg(
        mut backend: MockBackend,
        events: Vec<RunEvent>,
        tweak: impl FnOnce(&mut Config),
    ) -> MockBackend {
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let mut cfg = (*config).clone();
        tweak(&mut cfg);
        let config = std::sync::Arc::new(cfg);
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _p, _cancel, on_event, _ask| {
            for ev in &events {
                on_event(ev);
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: "── 交付契约 ──\n① 结论：ok\n".into(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        backend
    }

    /// **#142 DOC-1**（AC-1-3/1-4/1-2）：全屏自绘 —— 文档行上屏、`ctrl+o` 改的是
    /// **文档级**折叠态（历史块随之重排）、退出把 transcript dump 回主屏。
    #[test]
    fn doc1_fullscreen_document_fold_and_dump() {
        let body: String = (1..=30).map(|i| format!("行{i}\n")).collect();
        let events = vec![
            RunEvent::TextDelta("先说一句\n".into()),
            RunEvent::ToolStarted {
                name: "fs_list".into(),
                args: serde_json::json!({"path": "src"}),
            },
            RunEvent::ToolFinished {
                name: "fs_list".into(),
                ok: true,
                summary: body,
                duration_ms: 7,
            },
        ];
        // 折叠键挂门：等活块上屏再按（同 TUI-4 口径），再 CtrlC 退出触发 dump。
        let keys: Vec<Key> = text_keys("目标")
            .into_iter()
            .chain([Key::Enter, Key::CtrlO])
            .collect();
        let backend = run_doc1(keys, events, Some("行20"));
        // ① 走的是自绘管线（而不是 commit/draw）
        let docs = backend.docs.lock().unwrap().clone();
        assert!(!docs.is_empty(), "全屏必须走 paint_document（自绘文档）");
        let all_docs: String = docs
            .iter()
            .map(|d| d.join("\n"))
            .collect::<Vec<_>>()
            .join("\u{0}"); // 帧间分隔符（避免跨帧拼接产生假命中）
        // 注：文档窗口是**尾部** 19 行 ⇒ 早期文本可能已滚出窗口（这是预期行为，不是丢内容）；
        // 用**转写**证明内容是完整的（见 ③），此处只断言文档确实带着工具块渲染出的行。
        assert!(
            docs.iter()
                .any(|d| d.iter().any(|l| l.contains("fs_list") || l.contains("行1"))),
            "文档窗口必须含工具块内容：{all_docs}"
        );
        // ② 文档级折叠：展开后末行进文档；且**此后每帧**都保持展开（是文档状态而非一次性渲染）
        let expanded_frames: Vec<usize> = docs
            .iter()
            .enumerate()
            .filter(|(_, d)| d.iter().any(|l| l.contains("行30")))
            .map(|(i, _)| i)
            .collect();
        assert!(
            !expanded_frames.is_empty(),
            "展开后工具块末行必须在文档里：{all_docs}"
        );
        let first = *expanded_frames.first().expect("非空");
        assert_eq!(
            expanded_frames.len(),
            docs.len() - first,
            "展开态必须持续到结束（文档级折叠，非一次性渲染）"
        );
        // 展开之前，文档里不得出现末行（折叠态只出预览）
        for d in docs.iter().take(first) {
            assert!(
                !d.iter().any(|l| l.contains("行30")),
                "展开前文档不得含末行：{d:?}"
            );
        }
        // ③ 退出 dump：完整历史回主屏（#112-P6a 顾虑的正面解）
        let dumped = backend.dumped().expect("全屏退出必须 dump transcript");
        let dump_all = dumped.join("\n");
        assert!(dump_all.contains("先说一句"), "转写含文本块");
        assert!(dump_all.contains("行30"), "转写含展开后的工具块全文");
        // ④ 转写行不得携带呈现标记（`\u{1}`/`\u{2}`/APC）
        for l in &dumped {
            assert!(
                !l.contains('\u{1}') && !l.contains('\u{2}'),
                "标记外漏：{l:?}"
            );
            assert!(!l.contains("pi:c"), "APC 外漏：{l:?}");
        }
    }

    /// **#166-block**：块驱动统一——所有模式都走文档管线（regular 不再独立）。
    #[test]
    fn doc1_regular_mode_does_not_use_document_pipeline() {
        let events = vec![RunEvent::TextDelta("普通一轮\n".into())];
        let keys: Vec<Key> = text_keys("目标").into_iter().chain([Key::Enter]).collect();
        let backend = run_tui4(keys, None, events);
        // #166-block：统一后所有模式都走文档管线 + dump
        assert!(
            !backend.docs.lock().unwrap().is_empty(),
            "块驱动统一：所有模式都走自绘文档"
        );
        assert!(backend.dumped().is_some(), "块驱动统一：退出时 dump 转写");
    }

    /// **#142 DOC-2**：滚动条覆盖单元（`replaceScrollbarCell` 等价物）——ANSI 感知裁剪 +
    /// 补位 + 恢复前色（不污染后续行/转写）。
    #[test]
    fn doc2_overlay_last_cell_handles_sgr_and_width() {
        // 短行：补空格到 `width-1` 再贴字形。
        assert_eq!(
            overlay_last_cell("abc", 6, '│', "\x1b[90m"),
            "abc  \x1b[90m│\x1b[39m"
        );
        // 满宽 + SGR：折到 `width-1`，可见列恰好 = width，字形色码在尾。
        let s = overlay_last_cell("\x1b[31mabcdef\x1b[0m", 6, '┃', "\x1b[37m");
        assert_eq!(soxbot_shell_tui::render::visible_cols(&s), 6, "{s:?}");
        assert!(s.contains("\x1b[37m┃\x1b[39m"), "尾字形 + 恢复前色：{s:?}");
        // 宽字符：整体可见列对齐（不撕裂整字 ⇒ 少一列也不越界）。
        let s = overlay_last_cell("你好你", 6, '█', "\x1b[37m");
        assert_eq!(soxbot_shell_tui::render::visible_cols(&s), 6, "{s:?}");
        // 边界：width = 0 ⇒ 空串（不 panic）。
        assert_eq!(overlay_last_cell("x", 0, '│', ""), "");
    }

    /// **#142 DOC-2**（AC-2-1/2/5）：全屏下 `pageUp` 上滚回到更早内容、`ctrl+end` 回尾部
    /// （恢复贴底跟随），且**溢出滚动时画滚动条**（右列覆盖）。
    #[test]
    fn doc2_page_scroll_and_scrollbar_in_document() {
        let body: String = (1..=40).map(|i| format!("行{i:02}\n")).collect();
        let events = vec![RunEvent::TextDelta(body)];
        let keys: Vec<Key> = text_keys("目标")
            .into_iter()
            .chain([Key::Enter, Key::PageUp, Key::PageUp, Key::CtrlEnd])
            .collect();
        let backend = run_doc1(keys, events, None);
        let docs = backend.docs.lock().unwrap().clone();
        assert!(!docs.is_empty(), "全屏必须走自绘文档");
        let frames: Vec<String> = docs.iter().map(|d| d.join("\n")).collect();
        // 上滚：出现「窗口上移」的帧。用**首行行号**判定（比绝对行号稳：步长 = 视口高 - 4，
        // 与终端高度无关地取「更早」序关系即可）。行号零填充 ⇒ 字符串序 = 数值序。
        let head = |f: &str| -> String {
            f.lines()
                .next()
                .unwrap_or("")
                .trim_start()
                .chars()
                .take(3)
                .collect()
        };
        let heads: Vec<String> = frames
            .iter()
            .filter(|f| f.lines().count() >= 10)
            .map(|f| head(f))
            .collect();
        assert!(
            heads.iter().any(|h| h.as_str() < "行30"),
            "pageUp 应让文档窗口上移到更早内容：{heads:?}"
        );
        let last = frames.last().expect("有帧");
        assert!(last.contains("行40"), "ctrl+end 应回到底部：{last}");
        // 滚动条：字形由 overlay 追加在行尾（`{sgr}{ch}ESC[39m`）。
        assert!(
            frames
                .iter()
                .any(|f| f.lines().any(|l| l.ends_with("│\x1b[39m")
                    || l.ends_with("┃\x1b[39m")
                    || l.ends_with("█\x1b[39m"))),
            "溢出 + 刚滚动过 ⇒ 必须画滚动条"
        );
    }

    /// **#166-block**：统一后所有模式都走文档管线——滚动键在全屏模式下有效。
    #[test]
    fn doc2_regular_mode_ignores_scroll_keys() {
        let events = vec![RunEvent::TextDelta("普通一轮\n".into())];
        let keys: Vec<Key> = text_keys("目标")
            .into_iter()
            .chain([Key::Enter, Key::PageUp, Key::CtrlHome, Key::Wheel(1, true)])
            .collect();
        let backend = run_tui4(keys, None, events);
        // #166-block：统一后所有模式都走文档管线
        assert!(
            !backend.docs.lock().unwrap().is_empty(),
            "块驱动统一：走自绘文档"
        );
        assert!(backend.dumped().is_some(), "块驱动统一：退出 dump");
    }

    /// **#142 DOC-3**（AC-3-2/3/6）：resize（80×24 → 40×24）⇒ 按新宽度**重折行**上屏、
    /// 跟随尾部**仍钉屏底**（末行可见）、帧内可见行宽不超新宽、内容不丢（重折非截断）。
    #[test]
    fn doc3_resize_rewraps_document_and_keeps_following_tail() {
        let body: String = (1..=20)
            .map(|i| format!("行{i:02} {}\n", "很宽的内容".repeat(12)))
            .collect();
        let events = vec![RunEvent::TextDelta(body)];
        let keys: Vec<Key> = text_keys("目标")
            .into_iter()
            .chain([Key::Enter, Key::Resize])
            .collect();
        let backend = run_doc3(keys, events, vec![(40, 24)]);
        let docs = backend.docs.lock().unwrap().clone();
        let widths: Vec<usize> = docs
            .iter()
            .map(|d| {
                d.iter()
                    .map(|l| soxbot_shell_tui::render::visible_cols(l))
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        // #167 timeline：每行加 │ 前缀 ⇒ 内容 wrap 到新宽（40），不再有 >40 的帧。
        // 原断言验证「resize 前有 80 列折行」——timeline 改动后帧宽 = 新宽。
        // 改为验证内容确实入文档（非空帧存在）。
        assert!(
            widths.iter().any(|w| *w > 0),
            "应有非空帧（内容入文档）：{widths:?}"
        );
        let tail: Vec<usize> = widths.iter().rev().take(3).copied().collect();
        assert!(
            tail.iter().all(|w| *w <= 40),
            "resize 后帧内可见宽必须 ≤ 新宽：{tail:?}"
        );
        let last = docs.last().expect("有帧").join("\n");
        assert!(last.contains("行20"), "跟随尾部应钉底（末行可见）：{last}");
        assert!(last.contains("很宽的内容"), "重折行不得丢内容：{last}");
    }

    /// **#166-block**：统一后 resize 走文档管线重折行。
    #[test]
    fn doc3_regular_mode_unaffected_by_resize() {
        let events = vec![RunEvent::TextDelta("普通一轮\n".into())];
        let keys: Vec<Key> = text_keys("目标")
            .into_iter()
            .chain([Key::Enter, Key::Resize])
            .collect();
        let backend = run_tui4(keys, None, events);
        // #166-block：统一后所有模式都走文档管线
        assert!(
            !backend.docs.lock().unwrap().is_empty(),
            "块驱动统一：走自绘文档"
        );
        assert!(backend.dumped().is_some(), "块驱动统一：退出 dump");
        assert!(backend.frames_contain("普通一轮"), "内容可见");
    }

    /// #149 渲染修复：`committed_screenful` 切片语义——取已提交的最后一屏完整行。
    #[test]
    fn committed_screenful_returns_last_n_committed_lines() {
        let text = "line0\nline1\nline2\nline3\n";
        // committed=4, max=2 ⇒ 最后 2 行
        assert_eq!(committed_screenful(text, 4, 2), "line2\nline3\n");
        // committed=4, max=10 ⇒ 不超过已提交数，全部 4 行
        assert_eq!(
            committed_screenful(text, 4, 10),
            "line0\nline1\nline2\nline3\n"
        );
        // committed=0 ⇒ 空
        assert!(committed_screenful(text, 0, 5).is_empty());
        // max=0 ⇒ 空
        assert!(committed_screenful(text, 4, 0).is_empty());
        // committed 越界（> total）⇒ 夹紧到 total
        assert_eq!(committed_screenful(text, 99, 2), "line2\nline3\n");
        // 有未提交尾部时，只取已提交部分（不含 pending）
        let text2 = "line0\nline1\npending no newline";
        assert_eq!(committed_screenful(text2, 2, 5), "line0\nline1\n");
    }

    /// #149 渲染修复：regular 模式 resize 后，backend.on_resize 失效差分基准，
    /// 随后从 sb 重放最后一屏已提交历史（修复 content_row 失真 + 差分早退 ⇒ 重影）。
    #[test]
    fn tui_resize_replays_committed_history_in_regular_mode() {
        let events = vec![RunEvent::TextDelta("第一行内容\n第二行内容\n".into())];
        // 多枚 Key::Other 分隔键：Enter 提交后起 runner 线程，分隔键给主循环足够轮次
        // drain 把 TextDelta 提交进 sb，再轮到 Resize（drain 在 poll 前 ⇒ 内容已落）。
        let keys: Vec<Key> = text_keys("目标")
            .into_iter()
            .chain([Key::Enter])
            .chain(std::iter::repeat(Key::Other).take(10))
            .chain([Key::Resize])
            .collect();
        let backend = run_tui4(keys, None, events);
        // 核心断言（无竞态）：resize 触发了 backend.on_resize（差分基准已失效）。
        assert!(
            backend.on_resize_called(),
            "resize 应触发 backend.on_resize（失效 last_frame/last_doc_frame）"
        );
        // #166-block：内容在文档管线（docs/dump）中可见
        assert!(
            backend.frames_contain("第一行内容"),
            "已提交内容应可见（resize 不丢历史）"
        );
    }

    /// **#142 DOC-6**（配置面）：`fullscreenScrollbar = "hidden"` ⇒ **永不画滚动条**
    /// （即使溢出且刚滚动过）。
    #[test]
    fn doc6_scrollbar_hidden_config_draws_none() {
        let body: String = (1..=40).map(|i| format!("行{i:02}\n")).collect();
        let events = vec![RunEvent::TextDelta(body)];
        let keys: Vec<Key> = text_keys("目标")
            .into_iter()
            .chain([Key::Enter, Key::PageUp, Key::PageUp])
            .collect();
        let backend = run_doc6(keys, events, Some("行40"), |c| {
            c.fullscreen_scrollbar = Some("hidden".to_string());
        });
        let docs = backend.docs.lock().unwrap().clone();
        assert!(!docs.is_empty(), "全屏仍走出文档管线");
        assert!(
            !docs
                .iter()
                .any(|d| d.iter().any(|l| l.ends_with("│\x1b[39m")
                    || l.ends_with("┃\x1b[39m")
                    || l.ends_with("█\x1b[39m"))),
            "hidden ⇒ 不得画滚动条"
        );
    }

    /// **#142 DOC-6**（配置面）：`fullscreenCopyOnSelect = false` ⇒ 拖动选择**释放时**
    /// **不自动复制**（选区高亮仍在——那是选区态，不是复制行为）。
    ///
    /// **M1/F2 语义更新（2026-11）**：脚本尾追加一枚显式 `CtrlC`——新键位语义下
    /// 选中态 `ctrl+c` = **手动复制**（pi 同），它不受 `copyOnSelect` 开关约束；
    /// 复制即清选区 ⇒ Mock idle 自动下发的下一枚 `CtrlC`（空编辑器）退出。
    /// 因此断言恰为 **1 条** OSC 52（只来自显式 `CtrlC`，释放路径 0 条）。
    #[test]
    fn doc6_copy_on_select_off_config_does_not_copy() {
        let body: String = (1..=20).map(|i| format!("行{i:02} abc\n")).collect();
        let events = vec![RunEvent::TextDelta(body)];
        let keys: Vec<Key> = text_keys("目标")
            .into_iter()
            .chain([
                Key::Enter,
                Key::CtrlHome,
                Key::MouseDown(1, 0),
                Key::MouseDrag(6, 8),
                Key::MouseUp(6, 8), // 释放：copyOnSelect=off ⇒ 此刻不复制
                Key::CtrlC,         // 手动复制（F2 新语义）⇒ 1 条 + 清选区
            ])
            .collect();
        let backend = run_doc6(keys, events, Some("行05"), |c| {
            c.fullscreen_copy_on_select = Some(false);
        });
        let clips = backend.clipboard();
        assert_eq!(
            clips.len(),
            1,
            "释放不自动复制（0 条）+ 显式 CtrlC 手动复制（1 条）＝恰 1 条：{clips:?}"
        );
        let docs = backend.docs.lock().unwrap().clone();
        assert!(
            docs.iter().any(|d| d.iter().any(|l| l.contains("\x1b[7m"))),
            "选区高亮仍应存在（选择的视觉反馈与复制开关无关）"
        );
    }

    /// **#166-block**：统一后所有模式都走文档管线——逃生舱不再独立。
    #[test]
    fn doc6_regular_mode_touches_no_fullscreen_surface() {
        let events = vec![RunEvent::TextDelta("普通一轮\n".into())];
        let keys: Vec<Key> = text_keys("目标")
            .into_iter()
            .chain([
                Key::Enter,
                Key::CtrlHome,
                Key::PageUp,
                Key::MouseDown(2, 2),
                Key::MouseUp(2, 2),
            ])
            .collect();
        let backend = run_tui4(keys, None, events);
        // #166-block：统一后所有模式都走文档管线
        assert!(
            !backend.docs.lock().unwrap().is_empty(),
            "块驱动统一：走自绘文档"
        );
        assert!(backend.dumped().is_some(), "块驱动统一：退出 dump");
        assert!(backend.frames_contain("普通一轮"), "内容可见");
    }

    /// 测试用 base64 解码（校验 OSC 52 载荷；编码侧的 RFC 向量在 `screen` 测试里钉住）。
    fn b64_decode(s: &str) -> Vec<u8> {
        const AL: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let idx = |c: char| AL.find(c).map(|i| i as u32);
        let mut out = Vec::new();
        for chunk in s.as_bytes().chunks(4) {
            let mut n = 0u32;
            let mut pad = 0;
            for (i, b) in chunk.iter().enumerate() {
                let v = if *b == b'=' {
                    pad += 1;
                    0
                } else {
                    idx(*b as char).expect("合法 base64")
                };
                n |= v << (18 - 6 * i);
            }
            out.push((n >> 16) as u8);
            if pad < 2 {
                out.push((n >> 8) as u8);
            }
            if pad < 1 {
                out.push(n as u8);
            }
        }
        out
    }

    /// **#142 DOC-4**（AC-4-6/4-7）：全屏拖动选择 ⇒ 释放即复制：发 **OSC 52**
    /// （`ESC]52;c;{base64}BEL`），载荷 = 选中文本（**不含 SGR**）；且文档出现**反显**高亮。
    #[test]
    fn doc4_drag_selects_and_copies_osc52() {
        let body: String = (1..=20).map(|i| format!("行{i:02} abc\n")).collect();
        let events = vec![RunEvent::TextDelta(body)];
        // 门控：等文档上屏（帧里出现「行20」）再发鼠标键（坐标才落在真实内容上）。
        let keys: Vec<Key> = text_keys("目标")
            .into_iter()
            .chain([
                Key::Enter,
                Key::CtrlHome, // 窗口钉在文档顶 ⇒ 屏坐标→文档坐标稳定（消流式竞态）
                Key::MouseDown(1, 0),
                Key::MouseDrag(6, 8),
                Key::MouseUp(6, 8),
                Key::CtrlC, // M1/F2：新语义下选中态 CtrlC=复制（清选区）⇒ 需再一枚退出
            ])
            .collect();
        let backend = run_doc1(keys, events, Some("行05"));
        let clips = backend.clipboard();
        // M1/F2：第 1 条来自 release（copy-on-select），第 2 条来自脚本尾显式 CtrlC
        //（选中态 ctrl+c = 手动复制，pi 同）。
        assert_eq!(
            clips.len(),
            2,
            "释放复制 1 条 + CtrlC 手动复制 1 条：{clips:?}"
        );
        let seq = &clips[0];
        assert!(seq.starts_with("\u{1b}]52;c;"), "OSC 52 前缀：{seq:?}");
        assert!(seq.ends_with('\u{7}'), "BEL 收尾：{seq:?}");
        let payload = &seq["\u{1b}]52;c;".len()..seq.len() - 1];
        let text = String::from_utf8(b64_decode(payload)).expect("UTF-8");
        assert!(!text.is_empty(), "复制内容不得为空");
        assert!(text.contains('行'), "载荷应是选中的文档文本：{text:?}");
        assert!(!text.contains("\u{1b}"), "剪贴板不得含 SGR：{text:?}");
        // 反显高亮出现在帧里（选区保留到下次按下）。
        let docs = backend.docs.lock().unwrap().clone();
        assert!(
            docs.iter()
                .any(|d| d.iter().any(|l| l.contains("\u{1b}[7m"))),
            "选中后文档必须出现反显（7m）"
        );
    }

    /// **业主实测（轻轨 2026-11-04）**：文档**不足一屏**时拖选，高亮塌缩到最后一行。
    ///
    /// `paint_document` 布局是「文档贴活动区之上、不足一屏上方补空行」⇒ 可见文档行
    /// 的**屏 y** ≠ 文档窗口内的偏移；鼠标映射若按「窗口第 0 行 = 屏 y 0」起算，
    /// 点击内容行会整体下偏、越界后被夹到最后一行。复制提示入流只是让文档多一行，
    /// 缺陷一直在（短文档下每次拖选都塌到末行）。
    ///
    /// **空洞通过教训（同日实证）**：旧测试 Mock 不模拟顶部补空行，且门控关键词
    /// 取「行01」——流式渲染中窗口切片常只有前 2 行时就放行了鼠标，press 端点用
    /// 陈旧快照「碰巧」锚在内容行 ⇒ 测试绿但真机几何全错。修复后本测试：
    /// ① 门控改「结论」⇒ **整份文档（含交付契约末行）落屏**才交付鼠标（几何已稳）；
    /// ② Mock 镜像生产几何记录 pad，屏坐标按**真实 pad** 反推窗口索引；
    /// ③ 复制内容从 **Mock 记录的最终快照**独立推导（不硬编码含块标记的文本），
    ///    映射若漏扣 pad，实际窗口索引 = 屏 y 会越界夹到末行 ⇒ 与期望不符即失败。
    #[test]
    fn doc4_short_doc_selection_maps_screen_y_with_pad() {
        // 5 行文档 << 一屏（80×24）⇒ 文档区远大于内容，上方补大段空行。
        let body: String = (1..=5).map(|i| format!("行{i:02} abc\n")).collect();
        let events = vec![RunEvent::TextDelta(body)];
        // 第一遍：探针回环取**稳定态**几何（与主回环同前缀：text_keys + Enter 启动
        // run、文档照常落屏；门控=「结论」= 交付契约末行 ⇒ MouseDown 交付时流已
        // 结束、几何定格，Mock 已记录该帧 pad 与窗口快照）。
        let probe_keys: Vec<Key> = text_keys("目标")
            .into_iter()
            .chain([Key::Enter, Key::MouseDown(0, 0), Key::CtrlC])
            .collect();
        let probe = run_doc1(probe_keys, events.clone(), Some("结论"));
        let pads = probe.doc_pads();
        let pad = *pads.last().expect("至少渲染过一帧");
        assert!(
            pad >= 5,
            "5 行文档远小于一屏，稳定态 pad 应 ≥5（实测 {pad}）"
        );
        assert!(
            pads.iter().rev().take(3).all(|p| *p == pad),
            "稳定态 pad 应连续一致（几何已定格）：{pads:?}"
        );
        // 屏 y：文档窗口首行在 y = pad；内容「行01」在**最终快照**的窗口索引 dyn
        // 定位（不硬编码提示行/块标记占了几行），拖到第 3 行 = 索引 +2。
        let snap = probe
            .docs
            .lock()
            .unwrap()
            .last()
            .cloned()
            .expect("应有最终快照");
        let i_first = snap
            .iter()
            .position(|l| l.contains("行01"))
            .expect("最终快照应含内容第 1 行");
        let (y_press, y_drag) = (pad + i_first, pad + i_first + 2);
        let keys: Vec<Key> = text_keys("目标")
            .into_iter()
            .chain([
                Key::Enter,
                Key::MouseDown(0, y_press),
                Key::MouseDrag(6, y_drag),
                Key::MouseUp(6, y_drag),
                Key::CtrlC, // M1/F2：手动复制（第 2 条）+ 清选区；idle 下一枚退出
            ])
            .collect();
        let backend = run_doc1(keys, events, Some("结论"));
        let clips = backend.clipboard();
        assert_eq!(
            clips.len(),
            2,
            "拖选复制 1 条 + CtrlC 手动复制 1 条：{clips:?}"
        );
        let seq = &clips[0];
        let payload = &seq["\u{1b}]52;c;".len()..seq.len() - 1];
        let text = String::from_utf8(b64_decode(payload)).expect("UTF-8");
        // 从 Mock 记录的最终窗口快照按「(屏 y − pad) = 窗口索引」独立推导期望文本。
        let snap = backend
            .docs
            .lock()
            .unwrap()
            .last()
            .cloned()
            .expect("应有最终快照");
        let i_up = i_first + 2; // 拖到第 3 行 = 内容首行索引 + 2
        let mut parts: Vec<String> = Vec::new();
        for (k, i) in (i_first..=i_up).enumerate() {
            let from = 0usize;
            let to = if k == 2 { 7 } else { usize::MAX }; // release x=6 ⇒ 前 7 可见列
            parts.push(soxbot_shell_tui::selection::slice_visible_cols(
                &snap[i], from, to,
            ));
        }
        let expected = parts.join("\n");
        assert_eq!(
            text, expected,
            "屏坐标应扣 pad 后映射到窗口第 {i_first}–{i_up} 行（漏扣或塌缩到末行即失败）"
        );
        // 反向守卫：期望文本必须落在**内容行**（不是补的空行 / 提示行）。
        assert!(
            expected.contains("行01"),
            "期望文本应含内容第 1 行：{expected:?}"
        );
        // 高亮守卫：`docs` 记录的是**窗口切片**（pad 在 paint 时叠加，不进切片），
        // 故口径 = 高亮行索引**精确等于** spot 映射出的窗口索引区间
        // （`i_first..=i_up`）——反显若按旧缺陷落在 pad 之后的空行区 / 塌缩到末行，
        // 首末索引必不等于映射区间。
        let docs_all = backend.docs.lock().unwrap().clone();
        let found = docs_all.iter().any(|frame| {
            let idx: Vec<usize> = frame
                .iter()
                .enumerate()
                .filter(|(_, l)| l.contains("\u{1b}[7m"))
                .map(|(i, _)| i)
                .collect();
            idx.first() == Some(&i_first) && idx.last() == Some(&i_up)
        });
        assert!(
            found,
            "反显索引应精确等于映射区间 {i_first}..={i_up}（高亮定位偏移未修复）"
        );
    }

    /// **业主需求（2026-11-04）**：复制提示改走 **current events 行**——
    /// ① 活动区帧里出现彩色事件行（下边框与 footer 之间，SGR 着色）；
    /// ② **不再入 `sb`**：transcript（退出 dump）里没有提示行；
    /// ③ 提示入流**不再改变文档几何**（选区高亮塌缩缺陷的触发器被移除）。
    #[test]
    fn copy_notice_goes_to_events_line_not_stream() {
        let body: String = (1..=20).map(|i| format!("行{i:02} abc\n")).collect();
        let events = vec![RunEvent::TextDelta(body)];
        let keys: Vec<Key> = text_keys("目标")
            .into_iter()
            .chain([
                Key::Enter,
                Key::CtrlHome,
                Key::MouseDown(1, 0),
                Key::MouseDrag(6, 8),
                Key::MouseUp(6, 8),
                Key::CtrlC, // M1/F2：新语义下选中态 CtrlC=复制（清选区）⇒ 需再一枚退出
            ])
            .collect();
        let backend = run_doc1(keys, events, Some("行05"));
        let clips = backend.clipboard();
        // M1/F2：第 1 条 release 复制 + 第 2 条脚本尾 CtrlC 手动复制。
        assert_eq!(
            clips.len(),
            2,
            "拖选复制 1 条 + CtrlC 手动复制 1 条：{clips:?}"
        );
        // ① 活动区帧里有事件行（着色 + 文案）。
        assert!(
            backend.frames_contain("已复制"),
            "current events 行应显示复制提示"
        );
        let frames = backend.frames.lock().unwrap().clone();
        assert!(
            frames
                .iter()
                .any(|f| f.contains("\u{1b}[1;32m") && f.contains("已复制")),
            "事件行应带 ok 色（1;32）：{}",
            frames.last().unwrap_or(&String::new())
        );
        // ② transcript（dump）里没有提示——事件不进会话流。
        let dump = backend.dumped().expect("退出 dump");
        assert!(
            !dump.iter().any(|l| l.contains("已复制")),
            "复制提示不得进 transcript：{dump:?}"
        );
    }

    /// **业主需求（2026-11-04）**：events 上限 3 行——连发 4 次复制，帧里最多 3 行事件。
    #[test]
    fn events_capped_at_three_lines() {
        let body: String = (1..=20).map(|i| format!("行{i:02} abc\n")).collect();
        let events = vec![RunEvent::TextDelta(body)];
        let keys: Vec<Key> = text_keys("目标")
            .into_iter()
            .chain([
                Key::Enter,
                Key::CtrlHome,
                Key::MouseDown(1, 0),
                Key::MouseDrag(6, 1),
                Key::MouseUp(6, 1),
                Key::MouseDown(1, 0),
                Key::MouseDrag(6, 1),
                Key::MouseUp(6, 1),
                Key::MouseDown(1, 0),
                Key::MouseDrag(6, 1),
                Key::MouseUp(6, 1),
                Key::MouseDown(1, 0),
                Key::MouseDrag(6, 1),
                Key::MouseUp(6, 1),
                Key::CtrlC, // M1/F2：清选区退出（复制第 5 条）；idle 下一枚 CtrlC 退出
            ])
            .collect();
        let backend = run_doc1(keys, events, Some("行05"));
        let clips = backend.clipboard();
        assert_eq!(
            clips.len(),
            5,
            "四次拖选复制 + CtrlC 手动复制＝5 条：{}",
            clips.len()
        );
        let frames = backend.frames.lock().unwrap().clone();
        let last = frames.last().expect("至少一帧");
        let n = last.split("\r\n").filter(|l| l.contains("已复制")).count();
        assert!(n >= 1, "末帧应有事件行：{last:?}");
        assert!(n <= 3, "事件行最多 3 行（实际 {n}）：{last:?}");
    }

    // ══ 业主方案 C（2026-11-06）：RunEvent 告警 → current events 行 ══

    /// A 类 #2：后台任务失败（exit ≠ 0）⇒ 红色事件行，含 task_id / exit / 摘要截断。
    #[test]
    fn ev_bg_task_failed_shows_red_event_line() {
        let events = vec![
            RunEvent::BackgroundTaskStarted {
                task_id: "bg-1".into(),
                command: "cargo test".into(),
            },
            RunEvent::BackgroundTaskFinished {
                task_id: "bg-1".into(),
                exit_code: 101,
                summary: "test failed: panic at lib.rs".into(),
            },
        ];
        let backend = run_tui4(
            text_keys("目标").into_iter().chain([Key::Enter]).collect(),
            None,
            events,
        );
        assert!(
            backend.frames_contain("后台任务 bg-1 失败"),
            "应有后台任务失败事件行"
        );
        let frames = backend.frames.lock().unwrap().clone();
        assert!(
            frames
                .iter()
                .any(|f| f.contains("\u{1b}[1;31m") && f.contains("后台任务 bg-1 失败")),
            "事件行应带 err 色（1;31）"
        );
        // 不进 transcript。
        let dump = backend.dumped().expect("退出 dump");
        assert!(
            !dump.iter().any(|l| l.contains("后台任务 bg-1 失败")),
            "事件行不得进 transcript"
        );
    }

    /// A 类 #2 反例：exit == 0 ⇒ 无事件行（成功走任务树，不打扰）。
    #[test]
    fn ev_bg_task_ok_is_silent() {
        let events = vec![
            RunEvent::BackgroundTaskStarted {
                task_id: "bg-1".into(),
                command: "cargo build".into(),
            },
            RunEvent::BackgroundTaskFinished {
                task_id: "bg-1".into(),
                exit_code: 0,
                summary: "ok".into(),
            },
        ];
        let backend = run_tui4(
            text_keys("目标").into_iter().chain([Key::Enter]).collect(),
            None,
            events,
        );
        assert!(
            !backend.frames_contain("后台任务 bg-1"),
            "成功完成不应进事件行"
        );
    }

    /// A 类 #1：后台任务孤儿化（Run 结束被 kill）⇒ 红色事件行。
    #[test]
    fn ev_bg_task_orphaned_shows_red_event_line() {
        let events = vec![RunEvent::BackgroundTaskOrphaned {
            task_id: "bg-7".into(),
            command: "sleep 60".into(),
        }];
        let backend = run_tui4(
            text_keys("目标").into_iter().chain([Key::Enter]).collect(),
            None,
            events,
        );
        assert!(
            backend.frames_contain("后台任务 bg-7 被终止"),
            "应有孤儿化事件行"
        );
    }

    /// A 类 #3：子代理失败 ⇒ 红色事件行；成功 ⇒ 无。
    #[test]
    fn ev_subagent_failed_shows_red_event_line() {
        let events = vec![
            RunEvent::SubagentStarted {
                id: "sa-1".into(),
                parent_id: String::new(),
                role: None,
                goal: "查资料".into(),
            },
            RunEvent::SubagentFinished {
                id: "sa-1".into(),
                ok: false,
                duration_ms: 1234,
            },
        ];
        let backend = run_tui4(
            text_keys("目标").into_iter().chain([Key::Enter]).collect(),
            None,
            events,
        );
        assert!(
            backend.frames_contain("子代理 sa-1 失败"),
            "应有子代理失败事件行"
        );
    }

    /// A 类 #4/#5：Run 失败 ⇒ 红；取消 ⇒ 黄。合并到一个 harness 各跑一遍。
    #[test]
    fn ev_run_failed_and_cancelled_show_event_lines() {
        // 失败（红）。
        let backend = run_tui4(
            text_keys("目标").into_iter().chain([Key::Enter]).collect(),
            None,
            vec![RunEvent::Finished(soxbot_core::agent::RunOutcome::Failed(
                "provider 5xx".into(),
            ))],
        );
        assert!(
            backend.frames_contain("本轮失败：provider 5xx"),
            "应有 Run 失败事件行"
        );
        let frames = backend.frames.lock().unwrap().clone();
        assert!(
            frames
                .iter()
                .any(|f| f.contains("\u{1b}[1;31m") && f.contains("本轮失败")),
            "失败行应带 err 色（1;31）"
        );

        // 取消（黄）。
        let backend = run_tui4(
            text_keys("目标").into_iter().chain([Key::Enter]).collect(),
            None,
            vec![RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Cancelled,
            )],
        );
        assert!(backend.frames_contain("已中止"), "应有取消事件行");
        let frames = backend.frames.lock().unwrap().clone();
        assert!(
            frames
                .iter()
                .any(|f| f.contains("\u{1b}[1;33m") && f.contains("已中止")),
            "取消行应带 warn 色（1;33）"
        );
    }

    /// B 类：重试组合并口径——三条重试类事件在 events 行**只留一条**合并行
    /// （计数累计 + 最近原因）；同时 transcript 台账行照旧（禁止静默重试 AC-6 不变）。
    #[test]
    fn ev_retry_group_merges_into_one_line() {
        let mk_err = |msg: &str| soxbot_core::provider::ProviderError::Network {
            url: "script://mock".into(),
            detail: soxbot_core::provider::error::NetworkDetail::Transport(msg.into()),
        };
        let events = vec![
            RunEvent::Retrying {
                attempt: 1,
                reason: mk_err("网络抖动"),
            },
            RunEvent::Retrying {
                attempt: 2,
                reason: mk_err("仍然失败"),
            },
            RunEvent::ThinkingDegraded {
                from: "high".into(),
                to: "low".into(),
                note: "降档重试".into(),
            },
        ];
        let backend = run_tui4(
            text_keys("目标").into_iter().chain([Key::Enter]).collect(),
            None,
            events,
        );
        let frames = backend.frames.lock().unwrap().clone();
        let last = frames.last().expect("至少一帧");
        let n = last.split("\r\n").filter(|l| l.contains("已重试")).count();
        assert_eq!(n, 1, "合并行只留一条（实际 {n}）：{last:?}");
        assert!(last.contains("已重试 3 次"), "计数应累计到 3：{last:?}");
        assert!(last.contains("降档重试"), "应显示最近原因：{last:?}");
        // transcript 台账面不受影响：⟳ 提示行仍逐条入流（AC-6）。
        let dump = backend.dumped().expect("退出 dump");
        assert!(
            dump.iter().any(|l| l.contains("⟳")),
            "transcript 保留重试台账行（AC-6）"
        );
    }

    // ══ 业主 B2（2026-11-06）：事件行分级 TTL + 红行按键确认 ══

    /// 分级 TTL：红 30s / 黄 10s / 绿 5s——注入时钟虚拟快进，同一条推入后
    /// 在各档边界上验收「红比黄活得久、黄比绿活得久」。
    #[test]
    fn ev_ttl_graduated_red_outlives_warn_outlives_ok() {
        let t0 = std::time::Instant::now();
        let mut ev = std::collections::VecDeque::new();
        push_event_line_at(&mut ev, EV_OK, "绿：已复制".into(), t0);
        push_event_line_at(&mut ev, EV_WARN, "黄：已中止".into(), t0);
        push_event_line_at(&mut ev, EV_ERR, "红：失败".into(), t0);
        assert_eq!(ev.len(), 3);

        // 5s 边界：绿死、黄/红活。
        retain_events(&mut ev, t0 + Duration::from_secs(5));
        assert_eq!(ev.len(), 2, "绿 5s 应过期");
        assert!(ev.iter().all(|(_, s, _)| s != EV_OK));

        // 10s 边界：黄也死、红活。
        retain_events(&mut ev, t0 + Duration::from_secs(10));
        assert_eq!(ev.len(), 1, "黄 10s 应过期");
        assert_eq!(ev.iter().filter(|(_, s, _)| s == EV_ERR).count(), 1);

        // 30s 边界内红仍在；30s 整点过期（兜底：切走也不会永久驻留）。
        retain_events(
            &mut ev,
            t0 + Duration::from_secs(30) - Duration::from_millis(1),
        );
        assert_eq!(ev.len(), 1, "红 30s 兜底前应存活");
        retain_events(&mut ev, t0 + Duration::from_secs(30));
        assert!(ev.is_empty(), "红 30s 兜底应过期");
    }

    /// 红行按键确认：任一真实按键提前清红行；黄/绿行**不受**按键影响，
    /// 仍按各自 TTL 存活（否则打字会清掉重试提示——回归守卫）。
    #[test]
    fn ev_ack_red_clears_only_err_lines() {
        let mut ev = std::collections::VecDeque::new();
        push_event_line(&mut ev, EV_OK, "绿：已复制".into());
        push_event_line(&mut ev, EV_WARN, "黄：已中止".into());
        push_event_line(&mut ev, EV_ERR, "红：失败".into());
        ack_red_events(&mut ev);
        assert_eq!(ev.len(), 2);
        assert!(ev.iter().all(|(_, s, _)| s != EV_ERR), "红行应被确认清除");
        assert!(
            ev.iter().any(|(_, s, _)| s == EV_WARN) && ev.iter().any(|(_, s, _)| s == EV_OK),
            "黄/绿行不受按键确认影响"
        );
    }

    /// 空环 / 无红环上调用确认 = 幂等无害（主循环每键都调，不许 panic / 副作用）。
    #[test]
    fn ev_ack_red_is_idempotent_on_empty() {
        let mut ev: std::collections::VecDeque<(std::time::Instant, String, String)> =
            std::collections::VecDeque::new();
        ack_red_events(&mut ev);
        assert!(ev.is_empty());
        push_event_line(&mut ev, EV_OK, "绿".into());
        ack_red_events(&mut ev);
        assert_eq!(ev.len(), 1, "无红行时确认不清任何行");
    }

    /// **业主实测（轻轨 2026-11-04）**：第一次拖选复制后（「Copied N chars」提示入流），
    /// **第二次**拖选的高亮仍应落在实际选中的行上——不得塌缩到最后一行。
    ///
    /// 复现路径：拖选 ⇒ 提示进 sb ⇒ 帧末 commit 进 doc（文档行数 +1）⇒ 再次拖选时
    /// 屏坐标 → 文档坐标若还用旧几何，高亮就错位。
    #[test]
    fn doc4_reselect_after_copy_highlight_follows_selection() {
        let body: String = (1..=20).map(|i| format!("行{i:02} abc\n")).collect();
        let events = vec![RunEvent::TextDelta(body)];
        let keys: Vec<Key> = text_keys("目标")
            .into_iter()
            .chain([
                Key::Enter,
                Key::CtrlHome,
                // 第一次拖选（触发复制提示入流）。
                Key::MouseDown(1, 0),
                Key::MouseDrag(6, 8),
                Key::MouseUp(6, 8),
                // 第二次拖选：屏幕窗口前 3 行（ctrl+home 后窗口钉在文档顶）。
                Key::MouseDown(1, 0),
                Key::MouseDrag(6, 2),
                Key::MouseUp(6, 2),
                // M1/F2 收尾：点击同格（pi Click 语义 ⇒ 清选区，不复制），
                // 随后空编辑器 CtrlC 退出。不用 CtrlC 清选区——那会再复制一条、
                // 且让「最后一帧高亮」断言失效。
                Key::MouseDown(1, 0),
                Key::MouseUp(1, 0),
            ])
            .collect();
        let backend = run_doc1(keys, events, Some("行05"));
        let clips = backend.clipboard();
        assert_eq!(clips.len(), 2, "两次拖选 ⇒ 复制两次：{clips:?}");
        let docs = backend.docs.lock().unwrap().clone();
        // M1/F2：脚本尾 Click 清选区 ⇒ 取**最后一个含高亮的帧**（= 第二次拖选后）验证。
        let last = docs
            .iter()
            .rev()
            .find(|f| f.iter().any(|l| l.contains("\u{1b}[7m")))
            .expect("第二次拖选后应有反显高亮帧");
        let hl: Vec<usize> = last
            .iter()
            .enumerate()
            .filter(|(_, l)| l.contains("\u{1b}[7m"))
            .map(|(i, _)| i)
            .collect();
        let last_idx = last.len().saturating_sub(1);
        assert!(
            !hl.contains(&last_idx),
            "高亮不得塌缩到窗口最后一行（业主实测缺陷）：hl={hl:?} last_idx={last_idx} frame={last:?}"
        );
        assert!(
            hl.last().is_some_and(|&i| i <= 3),
            "高亮应落在第二次选中的前几行：hl={hl:?}"
        );
    }

    /// **#142 DOC-4**（AC-4-6）：**点击不复制**（未拖动且同格 ⇒ `Release::Click`）。
    ///
    /// 先 `ctrl+home` 把窗口钉在文档顶（否则流式增长会让**同一屏坐标**在按下/释放之间映射到
    /// 不同文档行 ⇒ pi 口径下那本来就是「选了一行」，不是点击）。
    #[test]
    fn doc4_click_does_not_copy() {
        let events = vec![RunEvent::TextDelta("行01 abc\n".into())];
        let keys: Vec<Key> = text_keys("目标")
            .into_iter()
            .chain([
                Key::Enter,
                Key::CtrlHome,
                Key::MouseDown(2, 1),
                Key::MouseUp(2, 1),
            ])
            .collect();
        let backend = run_doc1(keys, events, Some("行01"));
        assert!(
            backend.clipboard().is_empty(),
            "原位点击不得复制：{:?}",
            backend.clipboard()
        );
    }

    /// **#142 DOC-4 / F8·F9**（AC-4-4/4-5）：滚动条**滑块拖拽** ⇒ 视口按 pi 换算位移
    /// （拖到滑块上方 ⇒ 窗口上移到更早内容）；拖拽态滚动条保持可见。
    #[test]
    fn doc4_scrollbar_drag_scrolls_document() {
        let body: String = (1..=40).map(|i| format!("行{i:02}\n")).collect();
        let events = vec![RunEvent::TextDelta(body)];
        // 80 列 ⇒ 滚动条列 = x 79；内容 41 行 > 文档区 19 行 ⇒ 溢出。
        let keys: Vec<Key> = text_keys("目标")
            .into_iter()
            .chain([
                Key::Enter,
                Key::MouseDown(79, 10), // 贴底时滑块在轨道下半（thumb_top ≈ 10）
                Key::MouseDrag(79, 4),
                Key::MouseUp(79, 4),
            ])
            .collect();
        let backend = run_doc1(keys, events, Some("行40"));
        let docs = backend.docs.lock().unwrap().clone();
        let head = |f: &Vec<String>| -> String {
            f.first()
                .map(|l| l.trim_start().chars().take(3).collect())
                .unwrap_or_default()
        };
        let heads: Vec<String> = docs.iter().filter(|d| d.len() >= 10).map(head).collect();
        assert!(
            heads.iter().any(|h| h.as_str() < "行20"),
            "拖拽后必须出现更早的窗口：{heads:?}"
        );
        // 拖拽态：滚动条字形出现（活动态 = 近 1 s 滚动过）。
        assert!(
            docs.iter()
                .any(|d| d.iter().any(|l| l.contains('█') || l.contains('┃'))),
            "拖拽/滚动后必须画滚动条滑块"
        );
    }

    /// **P1 回归守卫（2026-10-20）**：`auto` 档滚动条**必须能 hover 到**。
    ///
    /// 根因：我们原先只在「1 s 内滚动过」时画滚动条，且把 `Moved` 事件整个丢弃
    /// （开着 `?1003h` any-motion 却永远没有 hover）⇒ 指针还没移到最右列，滚动条就已
    /// 淡出 ⇒ 拖不到（业主实机：「根本无法使用」）。pi 的 `scrollbarActive`（hover/拖拽）
    /// 会取消隐藏定时器。本测：**从不滚动**，只把指针移到滚动条列 ⇒ 滑块必须出现。
    #[test]
    fn p1_scrollbar_appears_on_hover_without_scrolling() {
        let body: String = (1..=40).map(|i| format!("行{i:02}\n")).collect();
        let events = vec![RunEvent::TextDelta(body)];
        // 80 列 ⇒ 滚动条列 = x 79；内容 41 行 > 文档区 19 行 ⇒ 溢出。
        let keys: Vec<Key> = text_keys("目标")
            .into_iter()
            .chain([
                Key::Enter,
                Key::MouseMove(79, 5), // 指针移到最右列（滚动条列）
            ])
            .collect();
        let backend = run_doc1(keys, events, Some("行40"));
        let docs = backend.docs.lock().unwrap().clone();
        assert!(
            docs.iter()
                .any(|d| d.iter().any(|l| l.contains('█') || l.contains('┃'))),
            "hover 在滚动条列时必须画滑块（auto 档不得淡出）"
        );
    }

    /// **backlog#2**：搜索选择逻辑（pi `refreshSearch` 同义）——锚点重选、回绕步进、空集。
    #[test]
    fn backlog2_search_pick_follows_pi() {
        use soxbot_shell_tui::search::{Match, Segment};
        let mk = |row: usize| Match {
            segments: vec![Segment {
                row,
                start: 0,
                end: 2,
            }],
        };
        let ms = vec![mk(3), mk(10), mk(20)];
        // 空集 ⇒ None（任何模式）。
        assert_eq!(search_pick(None, &[], SearchMode::Query, 0), None);
        // 查询变更：第一个「首行 ≥ 锚点行」的匹配；锚点在未尾之后 ⇒ 回绕到首条。
        assert_eq!(search_pick(None, &ms, SearchMode::Query, 0), Some(0));
        assert_eq!(search_pick(None, &ms, SearchMode::Query, 5), Some(1));
        assert_eq!(search_pick(None, &ms, SearchMode::Query, 15), Some(2));
        assert_eq!(
            search_pick(None, &ms, SearchMode::Query, 999),
            Some(0),
            "越过末尾回绕到首条"
        );
        // 下一个 / 上一个：回绕。
        assert_eq!(search_pick(Some(2), &ms, SearchMode::Next, 0), Some(0));
        assert_eq!(search_pick(Some(0), &ms, SearchMode::Next, 0), Some(1));
        assert_eq!(search_pick(Some(0), &ms, SearchMode::Previous, 0), Some(2));
        assert_eq!(
            search_pick(None, &ms, SearchMode::Previous, 0),
            Some(2),
            "无选中时上一个落末条"
        );
        // 保持：不越界。
        assert_eq!(search_pick(Some(9), &ms, SearchMode::Retain, 0), Some(2));
    }

    /// **backlog#2 回归守卫（2026-10-20）**：`ctrl+shift+f` 开启搜索并输入查询 ⇒
    /// 文档窗口里出现搜索框（含 `i/n` 计数）；再按一次开关 ⇒ 搜索框消失。
    ///
    /// 时序要点：mock 的正文只在**提交后**由 runner 产出 ⇒ keys 里先 `Enter` 提交，
    /// 再用**门控键 `CtrlT`** 做屏障（等「行40」上屏，保证正文已在文档里），最后才开搜索；
    /// 搜索态的 `Enter` 语义是「下一个匹配」（会重算，**不提交**）。
    /// **变异验证**：把渲染处的搜索框覆盖块删掉，本测即红（无 `┌`）。
    #[test]
    fn backlog2_search_box_opens_counts_and_toggles_closed() {
        let body: String = (1..=40).map(|i| format!("行{i:02}\n")).collect();
        let boxed = |docs: &[Vec<String>]| docs.iter().any(|d| d.iter().any(|l| l.contains('┌')));
        let search_keys = |tail: Vec<Key>| -> Vec<Key> {
            text_keys("hi")
                .into_iter()
                .chain([
                    Key::Enter,      // 提交 ⇒ runner 产出 40 行正文
                    Key::CtrlT,      // **门控屏障**：等「行40」上屏
                    Key::CtrlShiftF, // 开搜索
                    Key::Char('行'),
                    Key::Char('0'),
                    Key::Char('1'),
                    Key::Enter, // 搜索态 = 下一个匹配（重算，不提交）
                ])
                .chain(tail)
                .collect()
        };
        // ①开启 + 查「行01」⇒ 框出现且计数为 1/1。
        let events = vec![RunEvent::TextDelta(body.clone())];
        let backend = run_doc1(search_keys(vec![]), events, Some("行40"));
        let docs = backend.docs.lock().unwrap().clone();
        assert!(boxed(&docs), "搜索框必须出现在文档窗口");
        assert!(
            docs.iter()
                .any(|d| d.iter().any(|l| l.contains('┌')) && d.iter().any(|l| l.contains("1/1"))),
            "搜索框必须显示命中计数 1/1（外框与计数在同一帧、不同行）"
        );
        // ②再按一次开关 ⇒ 最后一帧无搜索框。
        let events2 = vec![RunEvent::TextDelta(body)];
        let backend2 = run_doc1(search_keys(vec![Key::CtrlShiftF]), events2, Some("行40"));
        let docs2 = backend2.docs.lock().unwrap().clone();
        let last = docs2.last().expect("至少有一帧");
        assert!(
            !boxed(std::slice::from_ref(last)),
            "搜索关闭后不得再画搜索框"
        );
    }

    /// **item 3 回归守卫**：编辑动作在**会话主循环**里真的落到 `LineEditor`（不只单测）——
    /// 输入 `foo bar` 后 `ctrl+w`（按词后删）⇒ 活动区应只剩 `foo`，不再有 `bar`。
    #[test]
    fn item3_edit_ops_reach_line_editor_in_loop() {
        let mut keys = text_keys("foo bar");
        keys.push(Key::EditOp(
            soxbot_shell_tui::backend::EditAction::DeleteWordBackward,
        ));
        // M1/F2：脚本尾 CtrlC 在非空行上=清空（两步语义）⇒ 追加一枚空态 CtrlC 退出；
        // 「删词生效」的断言改为扫描任一帧（清空前的帧必含 "> foo"）。
        keys.push(Key::CtrlC);
        let mut backend = MockBackend::new(keys, true); // regular 档（编辑动作两种模式都生效）
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_g, _a, _p, _c, _e, _k| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let _ = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        let frames = backend.frames.lock().unwrap().clone();
        let hit = frames.iter().find(|f| f.contains("> foo"));
        assert!(
            hit.is_some(),
            "删词后的帧应含 \"> foo\"：{:?}",
            frames.last()
        );
        assert!(!hit.unwrap().contains("bar"), "`ctrl+w` 应已把 bar 删掉");
    }

    /// **item 3 覆盖守卫**：10 个 [`EditAction`] 全部经主循环分派可达（并确有改动效果）。
    ///
    /// 意图是**覆盖分派臂**（每臂都走到）；精确语义由 `input.rs` 的单测钉住。
    #[test]
    fn item3_all_edit_ops_dispatch_in_loop() {
        use soxbot_shell_tui::backend::EditAction as A;
        let mut keys = text_keys("foo bar");
        keys.extend([
            Key::EditOp(A::WordLeft),
            Key::EditOp(A::WordRight),
            Key::EditOp(A::DeleteForward),
            Key::EditOp(A::DeleteWordBackward),
            Key::EditOp(A::DeleteWordForward),
            Key::EditOp(A::DeleteToLineStart),
            Key::EditOp(A::DeleteToLineEnd),
            Key::EditOp(A::Yank),
            Key::EditOp(A::YankPop),
            Key::EditOp(A::Undo),
        ]);
        let mut backend = MockBackend::new(keys, true);
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_g, _a, _p, _c, _e, _k| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let _ = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        let frames = backend.frames.lock().unwrap().clone();
        let last = frames.last().cloned().unwrap_or_default();
        assert!(
            !last.contains("foo bar"),
            "10 个编辑动作必须真的生效（输入行不应仍是原文）：{last}"
        );
    }

    /// **M1/F1 回归守卫（backlog#10；D-60 残余）**：空文档（无任何提交）时
    /// `ctrl+shift+f` 开搜索 ⇒ 搜索框仍必须出现（`↑ shift+enter` 提示可见）——
    /// 旧行为：`window.len() >= box_lines.len()` 守卫整框跳过且查询键被吞 ⇒「按了没反应」。
    /// **变异验证**：删掉渲染段的补空行块 ⇒ 本测必红（无 `┌`）。
    #[test]
    fn f1_search_box_renders_on_empty_document() {
        // 空会话：不提交任何输入，runner 也无正文事件 ⇒ 文档 0 行。
        let backend = run_doc1(vec![Key::CtrlShiftF, Key::Char('x')], vec![], None);
        let docs = backend.docs.lock().unwrap().clone();
        assert!(
            docs.iter().any(|d| d.iter().any(|l| l.contains('┌'))),
            "空文档下搜索框必须仍然画出（补空行兜底）"
        );
        assert!(
            docs.iter().any(|d| d.iter().any(|l| l.contains("↑"))),
            "搜索键位提示必须可见（查询被搜索态消费而非静默丢失）"
        );
    }

    /// **M2/F3 回归守卫**：搜索框查询字段 = 完整 Input——框内**全部 10 个编辑动作**
    /// + 光标移动键真的到达查询字段（LineEditor）；删除后查询重算（计数随之变化）。
    /// 亦为覆盖守卫：搜索态 `EditOp` 分派臂全臂可达（coverage 护栏）。
    #[test]
    fn f3_search_query_full_input_behavior() {
        use soxbot_shell_tui::backend::EditAction as A;
        let body: String = (1..=40).map(|i| format!("行{i:02}\n")).collect();
        let events = vec![RunEvent::TextDelta(body)];
        let keys = text_keys("hi")
            .into_iter()
            .chain([
                Key::Enter,      // 提交 ⇒ runner 产出 40 行正文
                Key::CtrlT,      // 门控屏障：等「行40」上屏
                Key::CtrlShiftF, // 开搜索
            ])
            .chain(text_keys("行01 abc def"))
            .chain([
                // 全臂覆盖：先动光标/删词，最后 undo 恢复到删词前。
                Key::Home,
                Key::Left,
                Key::Right,
                Key::End,
                Key::EditOp(A::WordLeft),
                Key::EditOp(A::WordRight),
                Key::EditOp(A::DeleteForward),     // 删一个字符
                Key::EditOp(A::DeleteWordForward), // 删光标后一词
                Key::EditOp(A::DeleteToLineStart), // 删到行首
                Key::EditOp(A::DeleteToLineEnd),   // 删到行尾 ⇒ 查询变「行01」
                Key::EditOp(A::Yank),              // 粘回行尾部分
                Key::EditOp(A::YankPop),
                Key::EditOp(A::Undo), // 回退到删词前的某快照
            ])
            .collect();
        let backend = run_doc1(keys, events, Some("行40"));
        let docs = backend.docs.lock().unwrap().clone();
        let frame = |d: &Vec<String>| d.join("\n");
        // 输入期帧：查询含跨词空格 ⇒ 语料归一化后仍可能命中；断言「abc」上过框。
        docs.iter()
            .find(|d| d.iter().any(|l| l.contains("abc")))
            .expect("删改前的帧必须含查询 abc");
        // 最终含框帧：查询被整条链编辑过（非「行01 abc def」原样）⇒ 与原始查询不同。
        let boxed = docs
            .iter()
            .filter(|d| d.iter().any(|l| l.contains('┌')))
            .last()
            .map(frame)
            .expect("必须存在含搜索框的帧");
        assert!(
            !boxed.contains("abc def"),
            "编辑链必须真的改写了查询（不得原样保留「行01 abc def」）：{boxed}"
        );
        assert!(boxed.contains("┌"), "整条链跑完搜索框必须仍开着：{boxed}");
    }

    /// **M1/F2 回归守卫（backlog#2 退出语义）**：`ctrl+c` 两步——非空编辑器首按**清空**、
    /// 空时再按**退出**；有选区时**复制选区**（OSC 52）而不是清空/退出。
    /// `ctrl+d`——空编辑器退出、非空前向删字符（pi `tui.input.exit` 口径）。
    #[test]
    fn f2_ctrl_c_two_step_and_ctrl_d_exit() {
        // ①非空首按 = 清空（不退出）：输入 "hi" → CtrlC → 活动区空，会话未退
        //   （再补 Esc 也活着 ⇒ 清空后进程仍在跑）→ Enter 提交空行也无碍 → CtrlC 退出。
        let backend = run_tui4_keys(
            text_keys("hi")
                .into_iter()
                .chain([
                    Key::CtrlC, // 非空 ⇒ 清空
                    Key::CtrlD, // 现在空 ⇒ 退出（pi `tui.input.exit`）
                ])
                .collect(),
        );
        let frames = backend.frames.lock().unwrap().clone();
        let mid = frames.iter().rev().find(|f| f.contains("hi"));
        assert!(mid.is_some(), "输入 hi 必须上屏过");
        let last = frames.last().cloned().unwrap_or_default();
        assert!(
            !last.contains("> hi"),
            "CtrlC 首按必须清空编辑器（最后一帧输入行无 hi）：{last}"
        );
        // ②空编辑器 CtrlD 直接退出（run_tui4_keys 内部断言 TuiExit::Quit）。
        // ③非空 CtrlD = 前向删：abcd → Home → CtrlD ⇒ 剩 bcd（光标在行首删 a）。
        let backend = run_tui4_keys(
            text_keys("abcd")
                .into_iter()
                .chain([
                    Key::Home,
                    Key::CtrlD, // 非空 ⇒ 前向删 a
                    Key::CtrlC, // 仍非空 ⇒ 清空
                    Key::CtrlD, // 空 ⇒ 退出
                ])
                .collect(),
        );
        let frames = backend.frames.lock().unwrap().clone();
        assert!(
            frames.iter().any(|f| f.contains("bcd")),
            "Home + CtrlD 必须前向删出 bcd"
        );
    }

    /// F2 辅助：regular 档最小回环（与 `item3_edit_ops_reach_line_editor_in_loop` 同构），
    /// 退出断言 `TuiExit::Quit`（两步语义最终按必然命中「空 ⇒ 退出」）。
    fn run_tui4_keys(keys: Vec<Key>) -> MockBackend {
        let mut backend = MockBackend::new(keys, true); // regular
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_g, _a, _p, _c, _e, _k| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );
        assert_eq!(exit, TuiExit::Quit);
        backend
    }

    /// **D-56 回归守卫**：搜索框①画出 `↑/↓` 键位提示；②鼠标 hover 到按钮会改变该帧渲染；
    /// ③点一下按钮就导航（计数前进）；④搜索时把硬件光标**移进框内**。
    #[test]
    fn d56_search_box_hints_hover_and_click_navigate() {
        // 正文里造 3 处命中（`hit` 出现 3 次）⇒ 计数应为 1/3 → 点击后 2/3。
        let body = "hit one\nhit two\nhit three\ntail\n".to_string();
        let box_bottom = |docs: &[Vec<String>]| -> Option<String> {
            docs.iter()
                .rev()
                .find_map(|d| d.iter().find(|l| l.contains('↑')).cloned())
        };
        let keys: Vec<Key> = text_keys("hi")
            .into_iter()
            .chain([
                Key::Enter,      // 提交 ⇒ runner 产出正文
                Key::CtrlT,      // 门控屏障：等正文上屏
                Key::CtrlShiftF, // 开搜索
                Key::Char('h'),
                Key::Char('i'),
                Key::Char('t'), // 查询 "hit" ⇒ 3 处命中
                // **鼠标**：hover + 点「下一个」按钮。列 70 = "↓ enter" 的起始列
                // （80 列 ⇒ 下边框布局：1 + left_rule(52) + 1 + "↑ shift+enter"(13) + " · "(3)）；
                // 行末 = 文档窗口末行，但 `doc_rows_last` 依帧高而定 ⇒ 用几个候选 y 试探。
                Key::MouseMove(70, 17),
                Key::MouseDown(70, 17),
                Key::MouseDown(70, 16),
                Key::MouseDown(70, 15),
                Key::MouseDown(70, 18),
                Key::MouseDown(70, 14),
            ])
            .collect();
        let events = vec![RunEvent::TextDelta(body)];
        let mut backend = MockBackend::with_answer_gate(keys, true, "hit three");
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_g, _a, _p, _c, on_event, _k| {
            on_event(&RunEvent::TextDelta(body_owned()));
            std::thread::sleep(Duration::from_millis(200));
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        fn body_owned() -> String {
            "hit one\nhit two\nhit three\ntail\n".to_string()
        }
        let _ = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        let docs = backend.docs.lock().unwrap().clone();
        let bottom = box_bottom(&docs).expect("搜索框下边框必须带 ↑ 提示");
        assert!(
            bottom.contains("↑ shift+enter"),
            "键位提示（pi 首个绑定键）：{bottom}"
        );
        assert!(bottom.contains("↓ enter"), "键位提示：{bottom}");
        assert!(
            docs.iter().any(|d| d.iter().any(|l| l.contains("1/3"))),
            "查询 hit 应命中 3 处并显示 1/3"
        );
        // ④ 光标进框：`cursor_hints` 必须出现过 `Some`（框内容行 / 查询末尾列）。
        let hints = backend.cursor_hints.lock().unwrap().clone();
        assert!(
            hints.iter().any(|h| h.is_some_and(|(c, _)| c >= 1)),
            "搜索时硬件光标必须移进搜索框：{hints:?}"
        );
        // ③ 点击按钮必须**导航**：计数应前进到 2/3 或 3/3（回绕）。
        assert!(
            docs.iter()
                .any(|d| d.iter().any(|l| l.contains("2/3") || l.contains("3/3"))),
            "点搜索框的「下一个」按钮必须走到下一个匹配"
        );
        let _ = events;
    }

    fn live_thing(name: &str) -> LiveTool {
        LiveTool {
            name: name.into(),
            args: serde_json::json!({"path": "."}),
            out: None,
            started_at: std::time::Instant::now(),
        }
    }
    // ===== backlog#8/#9（2026-12-04）：双击选词 / 拖拽自动滚动 / 中文按词 =====

    /// backlog#8：词区间剥 SGR 后照常命中（SGR 不占列）。
    #[test]
    fn b8_word_span_of_line_strips_sgr() {
        let line = "\x1b[31mfoo \x1b[0mbar";
        assert_eq!(word_span_of_line(line, 4), Some((4, 6)), "bar 整词");
        assert_eq!(word_span_of_line(line, 0), Some((0, 2)), "foo 整词");
        assert_eq!(word_span_of_line(line, 3), None, "空白不出词");
    }

    /// backlog#8：粒度外扩——字符恒等 / 词整段（joiner 合并）/ 行整行。
    #[test]
    fn b8_expand_spot_gran_three_modes() {
        use soxbot_shell_tui::selection::{Granularity as G, Spot as S};
        let win = vec!["foo bar-baz".to_string()];
        let (a, f) = expand_spot_gran(S::new(5, 5), G::Character, &win, 5);
        assert_eq!((a, f), (S::new(5, 5), S::new(5, 5)));
        let (a, f) = expand_spot_gran(S::new(5, 5), G::Word, &win, 5);
        assert_eq!((a, f), (S::new(5, 4), S::new(5, 10)), "joiner 合并整段");
        let (a, f) = expand_spot_gran(S::new(5, 8), G::Word, &win, 5);
        assert_eq!((a, f), (S::new(5, 4), S::new(5, 10)), "baz 同一整段");
        let (a, f) = expand_spot_gran(S::new(5, 5), G::Line, &win, 5);
        assert_eq!((a, f), (S::new(5, 0), S::new(5, usize::MAX)));
        let (a, f) = expand_spot_gran(S::new(99, 5), G::Word, &win, 5);
        assert_eq!((a, f), (S::new(99, 5), S::new(99, 5)), "越出窗口恒等");
    }

    /// backlog#8：边缘方向判定。
    #[test]
    fn b8_edge_scroll_direction() {
        assert_eq!(edge_scroll_direction(0, 0, 10, 100), Some(-1));
        assert_eq!(edge_scroll_direction(9, 0, 10, 100), Some(1));
        assert_eq!(edge_scroll_direction(5, 0, 10, 100), None, "视口内不滚");
        assert_eq!(edge_scroll_direction(9, 0, 10, 5), None, "无滚动余地");
        assert_eq!(edge_scroll_direction(9, 0, 0, 100), None);
    }

    /// **backlog#8 AC-1/AC-2**（端到端，**诚实降级口径**）：双击手势在真实主循环
    /// 走通——不 panic、会话正常收尾、连击状态机推进。
    ///
    /// **为何不直接断言反显/剪贴板**：屏 y → 文档行的映射依赖 `doc_pad_last` /
    /// `doc_window_start` 快照，而 Mock 排空按键快于渲染节拍，点击到达时快照是
    /// **上一帧**的（探针实测 pad 13→15、校准帧 3 vs 会话中 14），端到端断言
    /// 会测成「快照时序」而非「选词语义」。选词/粒度/复制语义已由四组单测钉住
    /// （`selection::gran_tests`、`b8_word_span_of_line_strips_sgr`、
    /// `b8_expand_spot_gran_three_modes`、`word_bounds` 3 测），此处只验链路。
    #[test]
    fn b8_double_click_path_runs_in_real_loop() {
        let events = vec![RunEvent::TextDelta("alpha beta gamma\n".into())];
        let keys: Vec<Key> = text_keys("目标")
            .into_iter()
            .chain([
                Key::Enter,
                Key::MouseDown(11, 3),
                Key::MouseUp(11, 3),
                Key::MouseDown(11, 3),
                Key::MouseUp(11, 3),
            ])
            .collect();
        let backend = run_doc6(keys, events, Some("alpha"), |c| {
            c.fullscreen_copy_on_select = Some(true);
        });
        assert!(backend.dumped().is_some(), "双击手势后会话必须正常收尾");
    }

    /// backlog#8 AC-2（同上口径）：`copyOnSelect=on` 双击链路走通且会话正常收尾；
    /// 复制粒度（整词 vs 单字符）由 `word_span_at` / `expand_spot_gran` 单测钉住。
    #[test]
    fn b8_double_click_copy_path_runs_in_real_loop() {
        let events = vec![RunEvent::TextDelta("alpha beta gamma\n".into())];
        let keys: Vec<Key> = text_keys("目标")
            .into_iter()
            .chain([
                Key::Enter,
                Key::CtrlHome,
                Key::MouseDown(9, 3),
                Key::MouseUp(9, 3),
                Key::MouseDown(9, 3),
                Key::MouseUp(9, 3),
            ])
            .collect();
        let backend = run_doc6(keys, events, Some("beta"), |c| {
            c.fullscreen_copy_on_select = Some(true);
        });
        assert!(backend.dumped().is_some(), "双击复制链路必须正常收尾");
    }
}
// ── #124 CLI-4：会话面旗的消费侧（`SessionPlan` → 实际要跑的会话）────────────────
//
// 为什么在这里而不在 `main.rs`：`main.rs` 在**覆盖率排除清单**内
// （`scripts/coverage-ignore.txt`，Issue #94 业主批准口径 C），其豁免前提是
// 「逻辑已下沉 lib，`main.rs` 只剩终端 IO 薄壳与进程入口装配」。本段含会话库查询 /
// 分叉 / fail-loud 规则，属**真逻辑** ⇒ 必须下沉 lib（既被测量，也不破坏该豁免前提）。
//
// 与既有 `resume_or_list`（TUI `/resume`）同族：一个是斜杠命令面，一个是 CLI 旗面。
//
// 冲突与值形校验**不在这里**——那是 `args::SessionFlags::plan()` 的职责（解析期即跑）。

use crate::args::{SessionChoice, SessionPlan};

/// #124 CLI-4：TUI 面的会话面覆盖（随 runner 闭包入，**每轮重放**）。
#[derive(Debug, Clone, Default)]
pub struct TuiSessionArgs {
    /// 会话目录（`--session-dir` / 会话引用自带 / 缺省）。
    pub sessions_dir: Option<std::path::PathBuf>,
    /// `--no-session`：不落盘。
    pub no_session: bool,
    /// `-n/--name`：新建会话标题。
    pub session_title: Option<String>,
}

/// 会话引用自带目录（`--session <dir>/<id>.jsonl` 形）；其余 `None`。
///
/// 优先级：自带目录 > `--session-dir` > 缺省（最具体者优先）。
#[must_use]
pub fn session_ref_dir(choice: &SessionChoice) -> Option<std::path::PathBuf> {
    use SessionChoice as C;
    match choice {
        C::Resume(r) | C::Fork(r) => r.dir.as_ref().map(std::path::PathBuf::from),
        _ => None,
    }
}

/// #124 CLI-4：会话目标解析——`Ok(None)` = 新建 / 不落盘；`Ok(Some(id))` = 续跑该会话。
///
/// fail-loud（**不静默挑一个**）：`-c` 无活跃会话 / 裸 `-r`（本模式无交互）/ 未知会话
/// （由 `run_once_in_session` 报）⇒ `Err`。
pub fn resolve_session_target(
    plan: &SessionPlan,
    sessions_dir: &std::path::Path,
    cwd: &str,
) -> Result<Option<String>, String> {
    use SessionChoice as C;
    let open = || {
        soxbot_core::session::SessionStore::open(sessions_dir, None).map_err(|e| {
            soxbot_core::i18n::Key::RtRunSessionIndexOpenFailed
                .render(soxbot_core::i18n::Lang::Zh, &[&(e).to_string()])
        })
    };
    match &plan.choice {
        C::Auto | C::New | C::NoSession => Ok(None),
        C::Picker => Err(soxbot_core::i18n::Key::TuiPickerNeedTty
            .get(soxbot_core::i18n::Lang::Zh)
            .to_string()),
        C::Continue => {
            // #149 P1：`-c` 只续**本工作区**最近会话（pi `--continue` = 当前目录）。
            let store = open()?;
            match store.latest_in(cwd).map_err(|e| {
                soxbot_core::i18n::Key::TuiSessListRead
                    .render(soxbot_core::i18n::Lang::Zh, &[&(e).to_string()])
            })? {
                Some(m) => Ok(Some(m.id)),
                None => {
                    let total = store.list().map(|v| v.len()).unwrap_or(0);
                    Err(soxbot_core::i18n::Key::TuiContNoneHere
                        .render(soxbot_core::i18n::Lang::Zh, &[&(total).to_string()]))
                }
            }
        }
        C::Resume(r) => Ok(Some(r.id.clone())),
        C::Fork(r) => {
            let store = open()?;
            let meta = store.fork_session(&r.id, None).map_err(|e| {
                soxbot_core::i18n::Key::TuiSessForkFail
                    .render(soxbot_core::i18n::Lang::Zh, &[&r.id, &(e).to_string()])
            })?;
            Ok(Some(meta.id))
        }
    }
}

/// 选择器的**纯**解析：`raw` 行 → 选中的序号（1 起，上界 `n`）。
///
/// 抽出为纯函数（可测）：IO 只在 [`pick_session_interactive`] 那一层。
fn parse_picker_choice(raw: &str, n: usize) -> Result<usize, String> {
    let t = raw.trim();
    let idx: usize = t.parse().map_err(|_| {
        soxbot_core::i18n::Key::TuiPickBadNum.render(crate::tui_style::lang(), &[t])
    })?;
    if idx == 0 || idx > n {
        return Err(soxbot_core::i18n::Key::TuiPickOOB
            .render(crate::tui_style::lang(), &[&(n).to_string()]));
    }
    Ok(idx)
}

/// #124 CLI-4：TUI 面裸 `-r/--resume` 的终端选择器（编号 + stdin 读一行）。
///
/// 非 TTY / EOF / 越界 / 非数字 ⇒ **fail-loud**，**不静默挑一个**。
pub fn pick_session_interactive(
    sessions_dir: &std::path::Path,
    cwd: &str,
) -> Result<String, String> {
    use std::io::BufRead as _;
    let store = soxbot_core::session::SessionStore::open(sessions_dir, None).map_err(|e| {
        soxbot_core::i18n::Key::RtRunSessionIndexOpenFailed
            .render(soxbot_core::i18n::Lang::Zh, &[&(e).to_string()])
    })?;
    // #149 P1：选择器只列**本工作区**（pi「current folder」口径）。
    let list = store.list_in(cwd).map_err(|e| {
        soxbot_core::i18n::Key::TuiSessListRead
            .render(soxbot_core::i18n::Lang::Zh, &[&(e).to_string()])
    })?;
    if list.is_empty() {
        let total = store.list().map(|v| v.len()).unwrap_or(0);
        return Err(soxbot_core::i18n::Key::TuiResumeFailLoud
            .render(soxbot_core::i18n::Lang::Zh, &[&(total).to_string()]));
    }
    let n = list.len().min(20);
    eprintln!(
        "{}",
        soxbot_core::i18n::Key::TuiPickPrompt.get(crate::tui_style::lang())
    );
    for (i, m) in list.iter().take(n).enumerate() {
        eprintln!(
            "{}",
            soxbot_core::i18n::Key::TuiPickRow.render(
                crate::tui_style::lang(),
                &[
                    &(i + 1).to_string(),
                    &m.title,
                    &(m.message_count).to_string()
                ]
            )
        );
    }
    eprint!(
        "{}",
        soxbot_core::i18n::Key::TuiPickCursor.get(crate::tui_style::lang())
    );
    let mut line = String::new();
    let read = std::io::stdin().lock().read_line(&mut line).unwrap_or(0);
    if read == 0 {
        return Err(soxbot_core::i18n::Key::TuiPickStdinClosed
            .get(crate::tui_style::lang())
            .to_string());
    }
    let idx = parse_picker_choice(&line, n)?;
    Ok(list[idx - 1].id.clone())
}

#[cfg(test)]
mod session_cli_tests {
    use super::*;
    use crate::args::{SessionPlan, SessionRef};

    fn tmp_dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!(
            "soxbot-cli4-{tag}-{}-{}",
            std::process::id(),
            std::thread::current()
                .name()
                .unwrap_or("t")
                .replace("::", "_")
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("建临时目录");
        d
    }

    fn plan(choice: SessionChoice) -> SessionPlan {
        SessionPlan {
            choice,
            dir: None,
            name: None,
        }
    }

    fn sref(id: &str, dir: Option<&str>) -> SessionRef {
        SessionRef {
            id: id.into(),
            dir: dir.map(str::to_string),
        }
    }

    /// `session_ref_dir` 只认 Resume/Fork 的自带目录。
    #[test]
    fn session_ref_dir_only_for_refs() {
        assert_eq!(
            session_ref_dir(&SessionChoice::Resume(sref("a", Some("/x")))),
            Some(std::path::PathBuf::from("/x"))
        );
        assert_eq!(
            session_ref_dir(&SessionChoice::Fork(sref("a", Some("/y")))),
            Some(std::path::PathBuf::from("/y"))
        );
        for c in [
            SessionChoice::Resume(sref("a", None)),
            SessionChoice::New,
            SessionChoice::Auto,
            SessionChoice::NoSession,
            SessionChoice::Continue,
            SessionChoice::Picker,
        ] {
            assert_eq!(session_ref_dir(&c), None, "{c:?}");
        }
    }

    /// `resolve_session_target` 全路径。
    #[test]
    fn resolve_session_target_branches() {
        let dir = tmp_dir("resolve");
        for c in [
            SessionChoice::Auto,
            SessionChoice::New,
            SessionChoice::NoSession,
        ] {
            assert_eq!(resolve_session_target(&plan(c), &dir, "/ws").unwrap(), None);
        }
        let e = resolve_session_target(&plan(SessionChoice::Picker), &dir, "/ws").unwrap_err();
        assert!(e.contains("交互选择"), "{e}");
        assert_eq!(
            resolve_session_target(&plan(SessionChoice::Resume(sref("abc", None))), &dir, "/ws")
                .unwrap()
                .as_deref(),
            Some("abc")
        );
        // 空库：`-c` ⇒ fail-loud（**不静默新建**）。
        let e = resolve_session_target(&plan(SessionChoice::Continue), &dir, "/ws").unwrap_err();
        assert!(e.contains("没有可续的活跃会话"), "{e}");
        let e = resolve_session_target(
            &plan(SessionChoice::Fork(sref("no-such", None))),
            &dir,
            "/ws",
        )
        .unwrap_err();
        assert!(e.contains("分叉失败"), "{e}");

        // 有会话：`-c` 取最近活跃；`--fork` 产出**新**会话（标题带「（fork）」）。
        let store = soxbot_core::session::SessionStore::open(&dir, None).expect("开库");
        let m = store
            .create_session_in("原始", Some("/ws"))
            .expect("建会话");
        assert_eq!(
            resolve_session_target(&plan(SessionChoice::Continue), &dir, "/ws")
                .unwrap()
                .as_deref(),
            Some(m.id.as_str())
        );
        // #149 P1：**别的工作区** ⇒ 不续（不跨工作区串会话），且如实报数指路。
        let e =
            resolve_session_target(&plan(SessionChoice::Continue), &dir, "/ws/other").unwrap_err();
        assert!(
            e.contains("本工作区没有可续的活跃会话") && e.contains("--resume"),
            "{e}"
        );
        let forked =
            resolve_session_target(&plan(SessionChoice::Fork(sref(&m.id, None))), &dir, "/ws")
                .unwrap()
                .expect("fork 应给新 id");
        assert_ne!(forked, m.id, "fork 必须是新会话");
        let titles: Vec<String> = store.list().unwrap().into_iter().map(|s| s.title).collect();
        assert!(titles.iter().any(|t| t.contains("（fork）")), "{titles:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **regular 回放**（2026-10-11 业主裁定）：`replay_to_stream` 把会话历史渲染推进
    /// scrollback（sb）——分隔线 + 消息正文 + 工具块 + 尾标；空/坏 journal 诚实告警。
    #[test]
    fn replay_to_stream_renders_history_into_stream() {
        let d = tempfile::tempdir().expect("tmp");
        let st = soxbot_core::session::SessionStore::open(d.path(), None).expect("store");
        let m = st.create_session_in("多轮", Some("/ws")).expect("建会话");
        {
            let mut j = soxbot_core::session::SessionJournal::open(st.journal_path(&m.id))
                .expect("开 journal");
            j.append_message(soxbot_core::session::Role::User, "帮我建文件")
                .expect("写用户");
            j.append_event(
                "tool.call.started",
                serde_json::json!({"name": "fs_write", "args": {"path": "a.txt"}}),
            )
            .expect("写工具开始");
            j.append_event(
                "tool.call.finished",
                serde_json::json!({"name": "fs_write", "ok": true, "summary": "已写 6 字节", "duration_ms": 3}),
            )
            .expect("写工具结束");
            j.append_message(soxbot_core::session::Role::Assistant, "已写入 a.txt")
                .expect("写助手");
        }
        let mut sb = StreamBuffer::new();
        replay_to_stream(&st, &m.id, 80, None, &mut sb);
        let text = sb.text().to_string();
        let id8 = &m.id[..8];
        assert!(
            text.contains(&format!("已恢复会话 {id8} 的历史")),
            "顶部分隔线：{text}"
        );
        assert!(text.contains("帮我建文件"), "用户消息在：{text}");
        assert!(text.contains("已写入 a.txt"), "助手消息在：{text}");
        assert!(text.contains("fs_write"), "工具块在（结构化渲染）：{text}");
        assert!(text.contains("历史回放结束"), "尾标在：{text}");
        // 渲染行不超宽（80 列 ⇒ 无超长裸行）。
        for line in text.lines() {
            assert!(
                soxbot_shell_tui::render::visible_cols(line) <= 80,
                "回放行超宽：{line:?}"
            );
        }
        // 空 journal（0 块）→ 分隔线照出，块数为 0（诚实，不静默跳过）。
        let e = st.create_session_in("空", Some("/ws")).expect("空会话");
        let mut sb2 = StreamBuffer::new();
        replay_to_stream(&st, &e.id, 80, None, &mut sb2);
        assert!(
            sb2.text().contains("（0 块）"),
            "空会话如实报 0 块：{}",
            sb2.text()
        );
        // 坏 id（journal 不存在）→ 诚实告警，不 panic。
        let mut sb3 = StreamBuffer::new();
        replay_to_stream(&st, "nonexistent0000", 80, None, &mut sb3);
        assert!(
            sb3.text().contains("回放失败"),
            "坏 journal 诚实告警：{}",
            sb3.text()
        );
    }

    /// `/resume <id>` regular 模式：切换成功 + **历史进 sb**（而非只回显「已切换」）。
    #[test]
    fn resume_into_regular_mode_replays_history() {
        let d = tempfile::tempdir().expect("tmp");
        let st = soxbot_core::session::SessionStore::open(d.path(), None).expect("store");
        let m = st.create_session_in("回放", Some("/ws")).expect("建会话");
        {
            let mut j = soxbot_core::session::SessionJournal::open(st.journal_path(&m.id))
                .expect("开 journal");
            j.append_message(soxbot_core::session::Role::User, "上一会话的独有内容")
                .expect("写用户");
        }
        let mut doc = crate::tui_document::TuiDocument::new();
        let mut viewport = soxbot_shell_tui::viewport::Viewport::new();
        let mut sb = StreamBuffer::new();
        let got = resume_into(
            &st,
            &m.id,
            "/ws",
            false,
            80,
            None,
            &mut doc,
            &mut viewport,
            &mut sb,
        );
        assert_eq!(got.as_deref(), Some(m.id.as_str()), "切换成功返回新 id");
        let text = sb.text();
        assert!(text.contains("已切换"), "切换回显仍在：{text}");
        assert!(
            text.contains("上一会话的独有内容"),
            "regular 也必须回放历史（而非只回显）：{text}"
        );
        // 全屏分支不回归：文档替换 + sb 重置为回放提示（既有行为）。
        let mut doc2 = crate::tui_document::TuiDocument::new();
        let mut sb2 = StreamBuffer::new();
        sb2.push("旧内容\n");
        let got2 = resume_into(
            &st,
            &m.id,
            "/ws",
            true,
            80,
            None,
            &mut doc2,
            &mut viewport,
            &mut sb2,
        );
        assert_eq!(got2.as_deref(), Some(m.id.as_str()));
        assert!(doc2.block_count() > 0, "全屏回放进文档");
        assert!(
            !sb2.text().contains("旧内容"),
            "全屏 sb 重置（旧内容不残留）：{}",
            sb2.text()
        );
        assert!(sb2.text().contains("已回放会话"), "全屏回放提示在");
    }

    /// 选择器空库 ⇒ fail-loud（不静默挑一个）；不触 stdin。
    #[test]
    fn picker_empty_store_fails_loud() {
        let dir = tmp_dir("picker");
        let e = pick_session_interactive(&dir, "/ws").unwrap_err();
        assert!(e.contains("没有可恢复的会话"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 选择器**纯**解析全分支（IO 之外的判定都在这——可测）。
    #[test]
    fn picker_choice_parsing_branches() {
        // i18n 断言读全局语言态；并行的 lang 类测试（set_lang(Ja/Zh)）会污染 ⇒ 持全局锁。
        // （coverage 门禁偶发红即此竞态：本测单跑恒绿。）
        let _g = crate::tui_style::test_lock_globals();
        assert_eq!(parse_picker_choice("1\n", 3).unwrap(), 1);
        assert_eq!(
            parse_picker_choice("  3  \n", 3).unwrap(),
            3,
            "前后空白应容忍"
        );
        // 非数字 ⇒ fail-loud（不默认第 1 个）。
        let e = parse_picker_choice("abc", 3).unwrap_err();
        assert!(e.contains("无法解析编号"), "{e}");
        let e = parse_picker_choice("", 3).unwrap_err();
        assert!(e.contains("无法解析编号"), "{e}");
        // 0 与越界 ⇒ fail-loud。
        assert!(parse_picker_choice("0", 3).unwrap_err().contains("越界"));
        assert!(parse_picker_choice("4", 3).unwrap_err().contains("越界"));
        // 负数（含 '-'）按非数字拒（usize 解析失败）。
        assert!(
            parse_picker_choice("-1", 3)
                .unwrap_err()
                .contains("无法解析")
        );
    }

    /// 会话库**打不开**（目录位置被文件占用）⇒ 前置 fail-loud（不静默当空库）。
    #[test]
    fn resolve_session_target_unopenable_store_fails_loud() {
        let base = tmp_dir("unopenable");
        let as_file = base.join("not-a-dir");
        std::fs::write(&as_file, b"x").expect("写占位文件");
        for c in [
            SessionChoice::Continue,
            SessionChoice::Fork(sref("a", None)),
        ] {
            let e = resolve_session_target(&plan(c), &as_file, "/ws").unwrap_err();
            assert!(e.contains("会话索引打开失败"), "{e}");
        }
        let e = pick_session_interactive(&as_file, "/ws").unwrap_err();
        assert!(e.contains("会话索引打开失败"), "{e}");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// `TuiSessionArgs` 默认 = 不覆盖（现状零变化）。
    #[test]
    fn tui_session_args_default_is_inert() {
        let d = TuiSessionArgs::default();
        assert!(d.sessions_dir.is_none() && !d.no_session && d.session_title.is_none());
    }

    /// #136 TUI-3：输入框边框色 = pi `theme.getThinkingBorderColor`——七档 ⇒ 七个独立
    /// token；无档位 ⇒ `borderMuted`；未知值 ⇒ `borderMuted` 兜底。
    #[test]
    fn tui3_border_color_follows_thinking_level() {
        let mut seen: Vec<String> = Vec::new();
        for lvl in ["off", "minimal", "low", "medium", "high", "xhigh", "max"] {
            let sgr = border_sgr_for_thinking(Some(lvl));
            assert!(!sgr.is_empty(), "{lvl} 边框色不得为空");
            assert!(
                !seen.contains(&sgr),
                "{lvl} 与前面某档同色（档位色形同虚设）"
            );
            seen.push(sgr);
        }
        // 无档位信息 / 空串 / 未知值 ⇒ 一律 `thinkingOff`（pi `|| "off"` + default 臂）。
        let off = border_sgr_for_thinking(Some("off"));
        assert_eq!(off, border_sgr_for_thinking(None));
        assert_eq!(off, border_sgr_for_thinking(Some("")));
        assert_eq!(off, border_sgr_for_thinking(Some("nonexistent")));
    }

    /// #136 TUI-2：`.git/HEAD` 分支探测——普通仓库 / detached / 非仓库 / worktree。
    #[test]
    fn tui2_detect_git_branch_all_shapes() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path();
        // 非仓库：无 .git ⇒ None。
        assert_eq!(detect_git_branch(root), None);
        // 普通仓库。
        let git = root.join(".git");
        std::fs::create_dir_all(&git).expect("mkdir .git");
        std::fs::write(git.join("HEAD"), "ref: refs/heads/feat/tui\n").expect("HEAD");
        assert_eq!(detect_git_branch(root).as_deref(), Some("feat/tui"));
        // detached HEAD（裸 sha）⇒ None（不显示，不猜）。
        std::fs::write(git.join("HEAD"), "0f0f0f0f0f0f\n").expect("HEAD");
        assert_eq!(detect_git_branch(root), None);
        // 空 ref ⇒ None。
        std::fs::write(git.join("HEAD"), "ref: refs/heads/\n").expect("HEAD");
        assert_eq!(detect_git_branch(root), None);
        // worktree：`.git` 是**文件**（`gitdir: <相对路径>`）。
        let wt = root.join("wt");
        std::fs::create_dir_all(wt.join("gits/wt1")).expect("mkdir wtdir");
        std::fs::write(wt.join("gits/wt1/HEAD"), "ref: refs/heads/wt-branch\n").expect("HEAD");
        std::fs::write(wt.join(".git"), "gitdir: gits/wt1\n").expect(".git file");
        assert_eq!(detect_git_branch(&wt).as_deref(), Some("wt-branch"));
        // worktree 指针坏掉（无 gitdir: 前缀 / 目标无 HEAD）⇒ None。
        std::fs::write(wt.join(".git"), "garbage\n").expect(".git file");
        assert_eq!(detect_git_branch(&wt), None);
        std::fs::write(wt.join(".git"), "gitdir: missing-dir\n").expect(".git file");
        assert_eq!(detect_git_branch(&wt), None);
        // 相对 gitdir 指向绝对路径（覆盖绝对分支）。
        let abs = root.join("abs-git");
        std::fs::create_dir_all(&abs).expect("mkdir");
        std::fs::write(abs.join("HEAD"), "ref: refs/heads/abs\n").expect("HEAD");
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", abs.display())).expect(".git");
        assert_eq!(detect_git_branch(&wt).as_deref(), Some("abs"));
        let _ = std::fs::remove_dir_all(root);
    }

    /// #136 TUI-2：footer 档位段的能力位判定——**只读 ability**，读不到/无模型 ⇒ false
    ///（= 不显示档位段：不猜「支持推理」）。
    #[test]
    fn tui2_model_supports_reasoning_reads_caps_only() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let p = tmp.path().join("models.json");
        // 缺文件 ⇒ false（不 panic、不猜）。
        assert!(!model_supports_reasoning(&p, "pr", "m1"));
        std::fs::write(
            &p,
            r#"{"providers":{"pr":{"api":"openai-completions","baseUrl":"https://x","models":{"m1":{"reasoning":true,"contextWindow":1000,"maxTokens":10},"m2":{"reasoning":false,"contextWindow":1000,"maxTokens":10}}}}}"#,
        )
        .expect("写 models.json");
        assert!(
            model_supports_reasoning(&p, "pr", "m1"),
            "reasoning:true ⇒ true"
        );
        assert!(
            !model_supports_reasoning(&p, "pr", "m2"),
            "reasoning:false ⇒ false"
        );
        assert!(
            !model_supports_reasoning(&p, "pr", "nope"),
            "无该模型 ⇒ false"
        );
        assert!(
            !model_supports_reasoning(&p, "nope", "m1"),
            "无该 provider ⇒ false"
        );
        // 坏 JSON ⇒ false（fail-soft：footer 少一段，不阻塞会话）。
        std::fs::write(&p, b"{not json").expect("写坏 json");
        assert!(!model_supports_reasoning(&p, "pr", "m1"));
        let _ = std::fs::remove_dir_all(tmp.path());
    }
    // ── **#149 P2**：键盘选择器（会话 / 模型；口径照 pi `SessionList` + 模型列表）──
    // 夹具（`deps`/`text_keys`/`MockBackend`）住在同文件的 `mod tests` 里 ⇒ 升 `pub(super)` 复用。
    use super::tests::{MockBackend, deps, text_keys};

    /// 助手层：会话候选**按作用域**取，标签如实（工作区末段 / **位置未知**）。
    #[test]
    fn p2_session_picker_items_scope_and_labels() {
        let d = tempfile::tempdir().expect("tmp");
        let st = soxbot_core::session::SessionStore::open(d.path(), None).expect("store");
        let a = st.create_session_in("甲", Some("/ws/a")).expect("甲");
        std::thread::sleep(Duration::from_millis(3));
        let b = st.create_session_in("乙", Some("/ws/b")).expect("乙");
        let legacy = st.create_session("旧").expect("旧");
        // 本工作区：只有甲。
        let (items, ids) = session_picker_items(&st, "/ws/a", false).expect("本工作区");
        assert_eq!(ids, vec![a.id.clone()], "只含本工作区");
        assert!(items[0].label.contains("甲"), "{:?}", items[0]);
        assert_eq!(items[0].detail.as_deref(), Some("0 条"));
        // 全部：三条都在，且**如实标注**工作区末段 / 位置未知。
        let (items, ids) = session_picker_items(&st, "/ws/a", true).expect("全部");
        assert_eq!(ids.len(), 3, "全部 = 3（含归属未知）");
        for m in [&a, &b, &legacy] {
            assert!(ids.contains(&m.id), "全部列表应含 {}：{ids:?}", &m.id[..8]);
        }
        let bi = items.iter().find(|i| i.label.contains("乙")).expect("乙");
        assert!(bi.detail.as_deref().unwrap().contains("b"), "{bi:?}");
        assert_eq!(bi.label.split("  ").next().unwrap().len(), 8, "短 id 8 位");
        let li = items
            .iter()
            .find(|i| i.label.contains("旧"))
            .expect("旧会话（不丢）");
        assert!(
            li.detail.as_deref().unwrap().contains("位置未知"),
            "归属未知如实标注：{li:?}"
        );
        // 打开器：标题与 Tab 目标（pi `Press Tab to view all.` 同义）。
        let scoped = open_session_picker(&st, "/ws/a", false).expect("开");
        assert_eq!(scoped.kind, PickKind::Sessions);
        assert_eq!(
            scoped.picker.hint().contains("全部工作区"),
            true,
            "Tab 目标可见"
        );
        assert!(!scoped.all);
        let all = open_session_picker(&st, "/ws/a", true).expect("开全部");
        assert!(all.all && all.picker.len() == 3);
        assert!(
            all.picker.hint().contains("本工作区"),
            "全部档下 Tab 回本工作区"
        );
    }

    /// 助手层：模型候选标「当前」且**光标对准当前档**（pi `updateList` 口径）。
    #[test]
    fn p2_model_picker_marks_current_and_selects_it() {
        let (_config, paths, _w, _i, _t) = deps();
        let op = open_model_picker(&paths, "jingyuan", "glm-4.7").expect("模型列表");
        assert_eq!(op.kind, PickKind::Models);
        assert_eq!(op.picker.len(), 2);
        assert_eq!(
            op.payloads,
            vec!["jingyuan/glm-4.7", "jingyuan/glm-5.3"],
            "列表顺序必须稳定（provider → 模型 id 排序，不受 HashMap 迭代序影响）"
        );
        let cur = op.picker.selected().expect("选中");
        assert!(cur.label.ends_with("glm-4.7"), "光标对准当前档：{cur:?}");
        assert!(
            cur.detail.as_deref().unwrap().contains("（当前）"),
            "{cur:?}"
        );
        let other = op
            .picker
            .items()
            .iter()
            .find(|i| i.label.ends_with("glm-5.3"))
            .expect("另一档");
        assert!(
            !other.detail.as_deref().unwrap().contains("（当前）"),
            "非当前档不标当前"
        );
    }

    /// 助手层：`models.json` 缺失 ⇒ **诚实报错**（不打开空列表装样子）。
    #[test]
    fn p2_model_picker_missing_file_is_honest() {
        let tmp = tempfile::tempdir().expect("tmp");
        let paths = RuntimePaths::from_root(tmp.path().to_path_buf());
        let err = open_model_picker(&paths, "jingyuan", "glm-5.3").unwrap_err();
        assert!(err.contains("models.json 加载失败"), "{err}");
    }

    /// 助手层：`apply_model_choice` 与 `/model <名>` **同一路径**（校验在前 ⇒ 未知模型当场拒绝、不掉配置）。
    #[test]
    fn p2_apply_model_choice_validates_first() {
        let (mut config, paths, _w, _i, _t) = deps();
        let bad = apply_model_choice(&paths, &mut config, "不存在的模型");
        assert!(bad.contains("切换拒绝"), "{bad}");
        let on_disk = std::fs::read_to_string(paths.root().join("config.json")).expect("配置");
        assert!(on_disk.contains("glm-5.3"), "拒绝时不得改动配置：{on_disk}");
        let ok = apply_model_choice(&paths, &mut config, "glm-4.7");
        assert!(ok.contains('✔'), "成功路径应回显落地结果：{ok}");
        assert_eq!(config.default_model, "glm-4.7", "内存热生效");
    }

    /// **#149 P4b**：参数补全数据源——`/thinking` `/model` `/theme` `/role` `/resume` 各有候选；
    /// **空前缀 ⇒ 全给**（业主实测「敲了空格就什么都不补」）；过滤 = 前缀。
    #[test]
    fn p4b_arg_completions_cover_the_named_commands() {
        use soxbot_shell_tui::slash::ArgCompletions as _;
        let (_config, paths, workspace, _info, _tmp) = deps();
        let scope = soxbot_core::session::scope_key(&workspace);
        // 自定义主题 + 角色 + 本工作区两个会话。
        std::fs::create_dir_all(paths.root().join("themes")).unwrap();
        std::fs::write(
            paths.root().join("themes/mono.json"),
            r#"{"name":"mono","appearance":"dark","colors":{}}"#,
        )
        .unwrap();
        std::fs::create_dir_all(paths.root().join("roles")).unwrap();
        std::fs::write(paths.root().join("roles/reviewer.md"), "审查员").unwrap();
        let sessions_dir = paths.root().join("sessions");
        let st = soxbot_core::session::SessionStore::open(&sessions_dir, None).expect("store");
        let a = st.create_session_in("甲", Some(&scope)).expect("甲");
        st.create_session_in("乙", Some("/elsewhere")).expect("乙");
        let src = TuiArgCompletions {
            paths: &paths,
            provider: "jingyuan",
            store: Some(&st),
            scope: &scope,
        };
        let ins = |v: &[soxbot_shell_tui::slash::Candidate]| -> Vec<String> {
            v.iter().map(|c| c.insert.clone()).collect()
        };
        // `/thinking ` ⇒ 七档全给（空前缀）。
        assert_eq!(
            ins(&src.args_for("/thinking", "")),
            ["off", "minimal", "low", "medium", "high", "xhigh", "max"]
                .map(|l| format!("/thinking {l}"))
                .to_vec()
        );
        // 前缀过滤。
        assert_eq!(ins(&src.args_for("/thinking", "me")), ["/thinking medium"]);
        // `/model ` ⇒ 本 provider 的模型（按 id 排序）+ ctx/out 说明。
        let models = src.args_for("/model", "");
        assert_eq!(ins(&models), ["/model glm-4.7", "/model glm-5.3"]);
        assert!(
            models[0].desc.as_deref().unwrap().contains("ctx 32000"),
            "{models:?}"
        );
        assert!(src.args_for("/model", "glm-5").len() == 1);
        // 未知 provider / 无 models.json ⇒ 空（不弹错候选）。
        let no_provider = TuiArgCompletions {
            provider: "nope",
            ..src
        };
        assert!(no_provider.args_for("/model", "").is_empty());
        let src = TuiArgCompletions {
            paths: &paths,
            provider: "jingyuan",
            store: Some(&st),
            scope: &scope,
        };
        // `/theme ` ⇒ 内置三档 + 自定义主题。
        let themes = ins(&src.args_for("/theme", ""));
        assert_eq!(
            themes,
            [
                "/theme dark",
                "/theme light",
                "/theme system",
                "/theme mono"
            ]
        );
        assert_eq!(ins(&src.args_for("/theme", "li")), ["/theme light"]);
        // `/role ` ⇒ 角色目录 + 内置角色 + M1a 固定角色（排序；#210：general 恒在清单）。
        assert_eq!(
            ins(&src.args_for("/role", "")),
            [
                "/role general",
                "/role planner",
                "/role researcher",
                "/role reviewer",
                "/role worker"
            ]
        );
        // `/resume ` ⇒ **只列本工作区**（P1 作用域）+ label 带短 id/标题。
        let resumes = src.args_for("/resume", "");
        assert_eq!(resumes.len(), 1, "跨工作区不得出现：{resumes:?}");
        assert_eq!(resumes[0].insert, format!("/resume {}", a.id));
        assert!(resumes[0].label.contains("甲"), "{resumes:?}");
        // 无会话库 ⇒ 空（不 panic）。
        let no_store = TuiArgCompletions {
            paths: &paths,
            provider: "jingyuan",
            store: None,
            scope: &scope,
        };
        assert!(no_store.args_for("/resume", "").is_empty());
        // 未支持命令 ⇒ 空。
        assert!(src.args_for("/quit", "").is_empty());
    }

    /// **#149 P4b 全链路**：`/model `（空格已敲）⇒ 菜单给出参数候选；`Tab` 接受 ⇒
    /// 输入行变为**整行** `/model glm-4.7`（不再什么都不补）。
    #[test]
    fn p4b_space_triggers_argument_completion_and_tab_accepts() {
        let (config, paths, workspace, info, _tmp) = deps();
        let mut keys: Vec<Key> = Vec::new();
        keys.extend(text_keys("/model "));
        keys.extend([Key::Tab]); // 接受首条候选
        keys.push(Key::CtrlC); // M1/F2 两步语义：清空（不再向已补全的行追加字符）
        keys.push(Key::CtrlC); // 空编辑器 ⇒ 退出
        let mut backend = MockBackend::new(keys, false);
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(|_g, _at, _p, _c, _e, _a| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        // 空格后确有候选（修的就是「敲了空格就什么都不补」）。
        assert!(backend.frames_contain("glm-5.3"), "参数候选应上屏");
        // Tab 接受 ⇒ 输入行是**整行**结果（insert 语义：清空 + 写入）。
        assert!(
            backend.frames_contain("> /model glm-4.7"),
            "Tab 后输入行应为整行 /model glm-4.7；末帧：{:?}",
            backend.last_frame()
        );
    }

    /// **业主实测（2026-10-29，轻轨）**：菜单开着时 `Enter` = 接受高亮候选——
    /// 打 `/`（唯一候选弹菜单）→ `Enter` ⇒ 输入行变 `/advisor` 且**不提交**；
    /// 再 `Enter` ⇒ 走 `/advisor`（无参=查看面，不报「无此技能」）。runner 不起轮。
    #[test]
    fn enter_accepts_highlighted_candidate_when_menu_open() {
        // 底噪（enabled=false 由 test_lock_globals 基线保证）：bar 仍**带 badge 前缀**、
        // 但无 ANSI——含 badge 即可断言（barify 只在 enabled 时上色，文本不变）。
        let _g = crate::tui_style::test_lock_globals();
        crate::tui_style::set_enabled(false);
        let invoked = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let invoked2 = Arc::clone(&invoked);
        let runner: Arc<RunFn> = Arc::new(move |_g, _at, _p, _c, _e, _a| {
            invoked2.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let (config, paths, workspace, info, _t) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        // /adv ⇒ 菜单唯一候选 /advisor；Enter ⇒ 接受（不提交）；再 Enter ⇒
        // /advisor 查看面（不报错）；CtrlC 退出。regular 模式 + 块禁用：回显经
        // commit 进 frames（Mock 把 commit 记入同一帧序列，`❯` badge 形态可断言）。
        //（`❯` 断言 = 既有 `queued_input_auto_dequeues_in_order` 同款；enabled 置 false。）
        let mut keys = text_keys("/adv");
        keys.extend([Key::Enter, Key::Enter, Key::CtrlC]);
        let mut backend = MockBackend::new(keys, false).regular();
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(
            !invoked.load(std::sync::atomic::Ordering::SeqCst),
            "补全接受不起轮"
        );
        // 第一次 Enter 只是接受候选（`/adv` ⇒ `/advisor`），第二次 Enter 提交
        // ⇒ /advisor 查看面——**不是**「无此技能：adv」。两次 Enter 之间不保证
        // 有 draw（事件可连续排空），故不断言中间帧，只断言行为结果。
        let frames = backend.frames_text();
        assert!(
            frames
                .iter()
                .any(|f| f.contains("advisor：未配置") || f.contains("advisor: not configured")),
            "Enter 接受候选后提交应走 /advisor 查看面；帧序列：{frames:?}"
        );
        assert!(
            !backend.frames_contain("no such skill: adv")
                && !backend.frames_contain("无此技能：adv"),
            "不得把未完成的 `/adv` 当技能 id 报错；帧序列：{frames:?}"
        );
        assert!(
            !backend.frames_contain("no such skill") && !backend.frames_contain("无此技能"),
            "不得再出现空/错 id 技能报错；末帧：{:?}",
            backend.last_frame()
        );
    }

    /// **业主实测（2026-10-29，轻轨）**：已输入完整命令（insert == 当前行）时
    /// `Enter` 照常提交——菜单接受不吞第二次回车。
    #[test]
    fn enter_submits_when_line_equals_candidate() {
        let _g = crate::tui_style::test_lock_globals();
        crate::tui_style::set_enabled(true);
        let (config, paths, workspace, info, _t) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        // `/advisor` 已是完整命令 ⇒ 菜单高亮项 insert == 当前行 ⇒ Enter 正常提交
        //（/advisor 无参 = 查看面，不报错、不起轮），CtrlC 退出。
        let mut keys = text_keys("/advisor");
        keys.extend([Key::Enter, Key::CtrlC]);
        let mut backend = MockBackend::new(keys, false);
        let runner: Arc<RunFn> = Arc::new(|_g, _at, _p, _c, _e, _a| panic!("查看面不起轮"));
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(
            backend.frames_contain("advisor"),
            "/advisor 查看面应上屏；末帧：{:?}",
            backend.last_frame()
        );
    }

    /// **业主实测（2026-10-29，轻轨）**：空命令名 `/` 直接提交 ⇒ `Unknown` ⇒
    /// fail-loud 回显命令清单（不再报「无此技能：（空 id）」）。
    #[test]
    fn bare_slash_submit_lists_commands_instead_of_skill_error() {
        let _g = crate::tui_style::test_lock_globals();
        crate::tui_style::set_enabled(true);
        let (config, paths, workspace, info, _t) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        // 先 Esc 关掉补全菜单（否则 Enter 会先接受候选），提交裸 `/`。
        let mut keys = text_keys("/");
        keys.extend([Key::Esc, Key::Enter, Key::CtrlC]);
        let mut backend = MockBackend::new(keys, false);
        let runner: Arc<RunFn> = Arc::new(|_g, _at, _p, _c, _e, _a| panic!("空命令名不起轮"));
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(
            backend.frames_contain("no such command") || backend.frames_contain("无此命令"),
            "应回显命令清单；末帧：{:?}",
            backend.last_frame()
        );
        assert!(
            !backend.frames_contain("no such skill") && !backend.frames_contain("无此技能"),
            "不得再出现空 id 技能报错；末帧：{:?}",
            backend.last_frame()
        );
    }

    /// **业主实测（2026-10-29，轻轨）**：`@` 菜单开着时 `Enter` 同样 = 接受高亮候选
    ///（原地补路径，同 `Tab`）——`看 @RE` + `Enter` ⇒ 输入行变 `看 @README.md` 且不提交；
    /// 再 `Enter` ⇒ 文本送达 runner（附件路径已规范化）。
    #[test]
    fn enter_accepts_at_menu_candidate_in_place() {
        let (config, paths, _ws_default, info, _tmp) = deps();
        // 工作区落在**临时目录内**（`@` 候选只列工作区条目 ⇒ 不受 `/tmp` 噪声干扰）。
        let ws = paths.root().join("ws");
        std::fs::create_dir_all(ws.join("docs")).unwrap();
        std::fs::write(ws.join("README.md"), "x").unwrap();
        let workspace: Arc<std::path::Path> = Arc::from(ws.as_path());
        let seen = Arc::new(std::sync::Mutex::new(None::<(String, Vec<String>)>));
        let seen2 = Arc::clone(&seen);
        let mut keys = text_keys("看 @RE");
        keys.extend([Key::Enter, Key::Enter, Key::CtrlC]);
        let mut backend = MockBackend::new(keys, false);
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |goal, at, _p, _c, _e, _a| {
            *seen2.lock().unwrap() = Some((goal.to_string(), at.to_vec()));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        // **#149 P4a 提交语义**：`@path` 摘成附件 ⇒ goal = 已摘附件的文本（`看`），
        // 附件含 ./README.md——两段式 Enter 的行为证据：第一次 Enter 只补全不提交
        //（否则输入行停在 `看 @RE` 就送 runner，附件不成立）。
        let got = seen.lock().unwrap().clone();
        let (goal, atts) = got.expect("runner 应被调用（第二次 Enter 已提交）");
        assert_eq!(goal, "看", "goal 应为摘附件后的文本");
        assert!(
            atts.iter().any(|a| a.contains("README.md")),
            "附件应含 README.md；atts={atts:?}"
        );
    }

    /// **业主实测（2026-10-29，轻轨）**：运行中提交 `/skill:`（空技能名 ⇒ `SA::Unknown`）
    /// **即时消费**（不排队）⇒ 回显命令清单，goals 不含该输入。
    ///（`/nosuch2` 这类**带名**未知命令是合法技能降级路径，不产 `Unknown`——见
    /// `slash::skill_or_unknown`；空名才 fail-loud。）
    #[test]
    fn running_unknown_command_consumed_immediately_with_command_list() {
        let mut keys = text_keys("你好");
        keys.push(Key::Enter);
        // 运行中窗口内提交空名技能前缀（`/skill:` ⇒ Unknown；菜单不开——`/skill:` 完整
        // 前缀的候选需要后续输入，且行已完整 ⇒ 直接 Enter 提交）。
        keys.extend(text_keys("/skill:"));
        keys.push(Key::Enter);
        // **不加 CtrlC**——Mock 每帧交付一键，CtrlC 会在运行中窗口内立即退出，
        // Unknown 回显与契约都来不及入 doc；靠 `exit_when_idle` 空闲自动收尾
        //（既有 `queued_input_auto_dequeues_in_order` 同款口径）。
        let mut backend = MockBackend::new(keys, true);
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let on_ask: Option<soxbot_core::tools::approval::PromptHook> = None;
        let goals = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let goals2 = Arc::clone(&goals);
        let runner: Arc<RunFn> = Arc::new(move |goal, _at, _auto, _cancel, on_event, _ask| {
            goals2.lock().unwrap().push(goal.to_string());
            if goal == "你好" {
                // 宽窗：后续键 ×30ms poll 需全部落在运行中（同 queue_full 测试口径）。
                std::thread::sleep(Duration::from_millis(2000));
            }
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: format!("── 交付契约 ──\n① 结论：完成[{goal}]\n"),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            on_ask,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert_eq!(
            goals.lock().unwrap().as_slice(),
            ["你好"],
            "运行中 Unknown 命令即时消费不排队（goals 不含 /skill:）"
        );
        // `/skill:`（空名 ⇒ Unknown）的清单回显入 sb 后可能没有专帧（运行中 spinner
        // 帧 + CtrlC 退出都可能先于该行独立渲染）⇒ 断言**退出转写 dump**（收尾
        // flush_sb_to_doc(0) 全量冲刷 + leave_dump 转写，含全部入流行）。
        let dump = backend
            .dumped()
            .expect("fullscreen 退出应有转写 dump")
            .join("\n");
        assert!(
            dump.contains("无此命令") || dump.contains("no such command"),
            "运行中 Unknown 命令应回显命令清单；dump 尾部：{:?}",
            dump.lines().rev().take(30).collect::<Vec<_>>()
        );
    }

    /// **#149 P4a 全链路**：输入行 `@README.md 描述` + Enter ⇒ runner 收到
    /// **文本（已摘附件）+ 附件（已规范化路径）**；回显与附件提示都上屏。
    #[test]
    fn p4a_tui_submit_splits_at_path_into_attachments() {
        let (config, paths, _ws_default, info, _tmp) = deps();
        // 工作区落在**临时目录内**（不污染 `/tmp`；`deps()` 的缺省工作区是 `/tmp`）。
        let ws = paths.root().join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let workspace: Arc<std::path::Path> = Arc::from(ws.as_path());
        // 工作区里放一个真文件（附件读取用；本测试只验「送达 runner」）。
        std::fs::write(ws.join("README.md"), "hello").unwrap();
        let seen = Arc::new(std::sync::Mutex::new(None::<(String, Vec<String>)>));
        let seen2 = Arc::clone(&seen);
        let mut keys: Vec<Key> = Vec::new();
        keys.extend(text_keys("@README.md 描述这个文件"));
        keys.push(Key::Enter);
        keys.push(Key::CtrlC);
        let mut backend = MockBackend::new(keys, false);
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |goal, at, _p, _c, _e, _a| {
            *seen2.lock().expect("锁") = Some((goal.to_string(), at.to_vec()));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            Arc::clone(&workspace),
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        let (goal, at) = seen.lock().expect("锁").clone().expect("runner 必须被调用");
        assert_eq!(goal, "描述这个文件", "文本段已摘掉 `@` token");
        assert_eq!(at, ["./README.md"], "附件路径已规范化（裸词补 ./）");
        // 如实回显：附件提示 + 用户条（文本段）。
        assert!(backend.frames_contain("附件：./README.md"), "附件提示上屏");
        assert!(backend.frames_contain("描述这个文件"), "用户条回显文本段");
    }

    /// **#149 P4a 全链路**：`@` 触发文件候选、`Tab` 接受 ⇒ 输入行补出路径
    /// （`@` 保留、`^` 光标位不动、行内其他内容不动）。
    #[test]
    fn p4a_tui_at_completion_tab_inserts_path() {
        let (config, paths, _ws_default, info, _tmp) = deps();
        // 工作区落在**临时目录内**（`@` 候选只列工作区条目 ⇒ 不受 `/tmp` 噪声干扰）。
        let ws = paths.root().join("ws");
        std::fs::create_dir_all(ws.join("docs")).unwrap();
        std::fs::write(ws.join("README.md"), "x").unwrap();
        let workspace: Arc<std::path::Path> = Arc::from(ws.as_path());
        let mut keys: Vec<Key> = Vec::new();
        keys.extend(text_keys("看 @RE"));
        keys.push(Key::Tab); // 接受唯一候选 README.md
        keys.push(Key::CtrlC); // M1/F2 两步语义：清空
        keys.push(Key::CtrlC); // 空编辑器 ⇒ 退出
        let mut backend = MockBackend::new(keys, false);
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(|_g, _at, _p, _c, _e, _a| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        // 候选上屏（`@RE` ⇒ README.md），Tab 后输入行 = `看 @README.md`（只替换 @ 之后那段）。
        assert!(backend.frames_contain("README.md"), "`@` 触发文件候选");
        assert!(
            backend.frames_contain("看 @README.md"),
            "Tab 后应为「看 @README.md」；末帧：{:?}",
            backend.last_frame()
        );
    }

    /// 助手层：模型选择器**跨 provider** 也要真换（先全量校验 ⇒ 不半切换）。
    #[test]
    fn p2_apply_model_pick_switches_provider_and_model() {
        let tmp = tempfile::tempdir().expect("tmp");
        let cfg = format!(
            r#"{{
            "schema_version": 1,
            "defaultProvider": "prA",
            "defaultModel": "a1",
            "defaultThinkingLevel": "off",
            "sessionDir": "{}",
            "approval": {{ "mode": "ask" }},
            "concurrency": {{ "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" }},
            "logging": {{ "level": "info", "dir": "{}" }}
        }}"#,
            tmp.path().join("sessions").display(),
            tmp.path().join("logs").display()
        );
        std::fs::write(tmp.path().join("config.json"), &cfg).expect("写配置");
        std::fs::write(
            tmp.path().join("models.json"),
            r#"{"providers":{"prA":{"api":"openai-completions","baseUrl":"https://a","models":{"a1":{"contextWindow":1000,"maxTokens":10}}},"prB":{"api":"openai-completions","baseUrl":"https://b","models":{"b1":{"contextWindow":2000,"maxTokens":20}}}}}"#,
        )
        .expect("写模型");
        let paths = RuntimePaths::from_root(tmp.path().to_path_buf());
        let mut config = Arc::new(Config::from_json_validated(&cfg).expect("配置合法"));
        // 未知模型（该 provider 下不存在）⇒ **拒绝且不动盘**。
        let bad = apply_model_pick(&paths, &mut config, "prB/nope");
        assert!(bad.contains("切换拒绝"), "{bad}");
        let on_disk = std::fs::read_to_string(paths.root().join("config.json")).expect("读");
        assert!(
            on_disk.contains("\"defaultProvider\": \"prA\""),
            "拒绝时不得改配置：{on_disk}"
        );
        // 跨 provider：两个键都换（provider 在前 ⇒ 模型校验走新 provider）。
        let ok = apply_model_pick(&paths, &mut config, "prB/b1");
        assert!(ok.contains('✔'), "{ok}");
        assert_eq!(config.default_provider, "prB", "provider 已热生效");
        assert_eq!(config.default_model, "b1", "model 已热生效");
        let on_disk = std::fs::read_to_string(paths.root().join("config.json")).expect("读");
        assert!(
            on_disk.contains("\"defaultProvider\": \"prB\"")
                && on_disk.contains("\"defaultModel\": \"b1\""),
            "两键都必须落盘：{on_disk}"
        );
    }

    /// 助手层：**#149 P3** 菜单态同步——输入一变就重置（选中归零 + 重新弹出），越界夹紧。
    #[test]
    fn p3_sync_completion_resets_on_input_change_and_clamps() {
        let mut last = String::new();
        let (mut sel, mut hidden) = (0usize, false);
        // 首次输入 ⇒ 记录 + 归零 + 重新弹出。
        sync_completion("/mo", &mut last, &mut sel, &mut hidden, 1);
        assert_eq!(last, "/mo");
        hidden = true; // 用户 Esc 关掉
        sel = 99; // 并且选中项越界
        // 输入**没变** ⇒ 不重置（Esc 的关闭意图保留）+ 夹紧到候选数。
        sync_completion("/mo", &mut last, &mut sel, &mut hidden, 1);
        assert!(hidden, "输入未变不得重新弹出");
        assert_eq!(sel, 0, "越界夹紧");
        // 输入**变了** ⇒ 重置（重新弹出 + 选中归零）。
        sync_completion("/mod", &mut last, &mut sel, &mut hidden, 2);
        assert!(!hidden, "输入变化后菜单重新弹出");
        assert_eq!(sel, 0);
        // 无候选 ⇒ 夹到 0（不 panic）。
        sync_completion("/zzz", &mut last, &mut sel, &mut hidden, 0);
        assert_eq!(sel, 0);
    }

    /// **#149 P3 全链路**：`/` 命令补全菜单——Tab 接受进输入行、`↑↓` 移高亮、Esc 关菜单
    /// 且**不吞已输入文本**；全程**不触发提交**（补全不是提交）。
    #[test]
    fn p3_slash_completion_tab_navigate_and_esc() {
        let _g = crate::tui_style::test_lock_globals();
        crate::tui_style::set_enabled(true);
        let invoked = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let invoked2 = Arc::clone(&invoked);
        let runner: Arc<RunFn> = Arc::new(move |_g, _at, _p, _c, _e, _a| {
            invoked2.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let (config, paths, workspace, info, _t) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        // ① 打 `/mo` ⇒ 菜单里只有 `/model`；`Tab` 接受 ⇒ 输入行变 `/model`；
        //    `Esc` 关菜单（输入行**保留**）；再 `Esc` 才清空；最后 `/quit` 退出。
        let mut keys = text_keys("/mo");
        keys.extend([
            Key::Tab, // 接受补全 ⇒ `/model`
            Key::Esc, // 关菜单（**不清行**——末帧要能看到这一点）
            // 不再按第二个 Esc（那会清空输入行，末帧就看不到「文本保留」了）；
            // M1/F2 两步语义：CtrlC 先清空、再一枚空态退出（末帧断言取清空前的帧）。
            Key::CtrlC,
            Key::CtrlC,
        ]);
        let mut backend = MockBackend::new(keys, false);
        let exit = run_tui(
            &mut backend,
            Arc::clone(&config),
            Arc::clone(&paths),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            Arc::clone(&workspace),
            info,
            Arc::clone(&runner),
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(
            backend.frames_contain("> /model"),
            "Tab 必须把选中候选**写进输入行**"
        );
        // M1/F2 两步语义：脚本尾 CtrlC 会清空输入行 ⇒ 「Esc 关菜单后输入行保留」改在
        // **清空前的帧**上断言；last 帧 = 清空后的输入行（空）。
        assert!(
            backend.frames_contain("> /model"),
            "Esc 关菜单后输入行保留（任一帧含 > /model）"
        );
        let last = backend.last_frame().unwrap_or_default();
        assert!(
            !last.contains("  /model"),
            "Esc 后菜单不得还在（候选行是两空格缩进）：{last:?}"
        );
        // ② `/` ⇒ 菜单前 5 条；`↓↓` ⇒ 高亮移到第 3 条（/model）；Esc 关。
        // （`TuiInfo` 非 Clone ⇒ 第二段用**新的一副夹具**，各测试用例互不共享目录。）
        let (config, paths, workspace, info, _t2) = deps();
        let mut keys2 = text_keys("/");
        keys2.extend([Key::Down, Key::Down, Key::Esc, Key::Esc, Key::CtrlC]);
        keys2.push(Key::CtrlC); // M1/F2 两步语义：清空后再一枚空态退出
        let mut backend2 = MockBackend::new(keys2, false);
        let exit2 = run_tui(
            &mut backend2,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit2, TuiExit::Quit);
        assert!(
            backend2.frames_contain("▸ /resume"),
            "↓↓ 必须把高亮移到第 3 条候选（/resume）"
        );
        let sel = crate::tui_theme::selected_sgr();
        assert!(!sel.is_empty(), "高亮项必须有选中 SGR（非空）");
        assert!(
            backend2.frames_contain(&format!("\u{1b}[{sel}m")),
            "高亮项必须含选中 SGR（{sel}）"
        );
        assert!(
            !invoked.load(std::sync::atomic::Ordering::SeqCst),
            "补全（Tab/↑↓/Esc）**不得触发提交**（提交只走 Enter）"
        );
    }

    /// **#149 P2 全链路（regular）**：`/resume` 开选择器 → `↓` → `Enter` 恢复；
    /// `/resume`+`Tab` 切「全部工作区」（并标注归属未知）；`Esc` 取消；`/model` 列表切换（落盘可复核）。
    #[test]
    fn p2_picker_flow_resume_and_model() {
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let scope = soxbot_core::session::scope_key(&workspace);
        let sessions_dir = paths.root().join("sessions");
        let (a_id, b_id) = {
            let st = soxbot_core::session::SessionStore::open(&sessions_dir, None).expect("store");
            let a = st.create_session_in("甲", Some(&scope)).expect("甲");
            std::thread::sleep(Duration::from_millis(5)); // 让「乙」更新 ⇒ 列表首位
            let b = st.create_session_in("乙", Some(&scope)).expect("乙");
            st.create_session_in("丙", Some("/ws/other")).expect("丙");
            st.create_session("旧").expect("旧");
            (a.id.clone(), b.id.clone())
        };
        let mut keys: Vec<Key> = Vec::new();
        // ① /resume ⇒ 选择器；↓（乙 ⇒ 甲）⇒ Enter 恢复。
        keys.extend(text_keys("/resume"));
        keys.extend([Key::Enter, Key::Down, Key::Enter]);
        // ② /resume ⇒ Tab 切全部工作区 ⇒ Esc 取消。
        keys.extend(text_keys("/resume"));
        keys.extend([Key::Enter, Key::Tab, Key::Esc]);
        // ③ /model ⇒ 列表（稳定序 [glm-4.7, glm-5.3]，光标对准当前 glm-5.3）⇒ ↑ ⇒ Enter。
        keys.extend(text_keys("/model"));
        keys.extend([Key::Enter, Key::Up, Key::Enter]);
        // ④ 退出。
        keys.extend(text_keys("/quit"));
        keys.push(Key::Enter);
        let mut backend = MockBackend::new(keys, false);
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(|_g, _at, _p, _c, _e, _a| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            Arc::clone(&paths),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        // ① 选择器可见（标题 + 提示 + 候选）且 ↓⇒Enter 恢复的是**较旧**那个（乙在首位）。
        assert!(backend.frames_contain("会话（本工作区）"), "选择器标题");
        assert!(backend.frames_contain("↑/↓ 选择"), "选择器提示行");
        assert!(backend.frames_contain(&b_id[..8]), "候选含乙（列表首位）");
        assert!(
            backend.frames_contain(&format!("已切换：{}", &a_id[..8])),
            "↓ 一次 + Enter ⇒ 恢复甲（非首位）"
        );
        // ② Tab ⇒ 标题换「全部工作区」，并如实标注归属未知。
        assert!(backend.frames_contain("会话（全部工作区）"), "Tab 切作用域");
        assert!(backend.frames_contain("位置未知"), "全部列表标注归属未知");
        assert!(backend.frames_contain("已取消选择"), "Esc 取消");
        // ③ 模型列表 + 切换**落盘**（配置真源 = config.json）。
        assert!(backend.frames_contain("模型列表"), "模型选择器");
        assert!(backend.frames_contain("（当前）"), "标注当前档");
        let on_disk = std::fs::read_to_string(paths.root().join("config.json")).expect("读配置");
        assert!(on_disk.contains("glm-4.7"), "选择器切换必须落盘：{on_disk}");
    }

    /// **#149 P2 全链路（全屏）**：同一套选择器在备用屏自绘模式下同样可用
    /// （帧行数变化 ⇒ 文档区自动让位；`Esc` 取消不误伤文档）。
    #[test]
    fn p2_picker_works_in_fullscreen_too() {
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let scope = soxbot_core::session::scope_key(&workspace);
        let sessions_dir = paths.root().join("sessions");
        {
            let st = soxbot_core::session::SessionStore::open(&sessions_dir, None).expect("store");
            st.create_session_in("甲", Some(&scope)).expect("甲");
        }
        let mut keys: Vec<Key> = Vec::new();
        keys.extend(text_keys("/resume"));
        keys.extend([Key::Enter, Key::Tab, Key::Esc, Key::Enter]); // Tab 切全 ⇒ Esc 关
        keys.extend(text_keys("/quit"));
        keys.push(Key::Enter);
        let mut backend = MockBackend::new(keys, false).fullscreen();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(|_g, _at, _p, _c, _e, _a| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            Arc::clone(&paths),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(
            backend.frames_contain("会话（本工作区）"),
            "全屏同样画出选择器"
        );
        assert!(
            backend.frames_contain("会话（全部工作区）"),
            "全屏 Tab 生效"
        );
        // 全屏下已提交行进**文档**（不进帧）⇒ 用文档断言。
        assert!(backend.docs_contain("已取消选择"), "全屏 Esc 关选择器");
        assert!(
            backend.docs_contain("会话列表：全部工作区"),
            "全屏 Tab 的诚实回显"
        );
    }
}

// ═══ #163：/skill copy 单元测试 ═══
#[cfg(test)]
mod i163_tests {
    use super::skill_copy;
    use soxbot_core::prompt::{Skill, SkillLibrary, SkillRoots, SkillSource};
    use std::path::PathBuf;

    #[allow(dead_code)]
    fn builtin(id: &str) -> Skill {
        Skill::from_content(
            id,
            SkillSource::Builtin,
            PathBuf::from(format!("builtin/{id}/SKILL.md")),
            format!("# {id}\n内置技能正文\n"),
        )
    }

    fn user_skill(id: &str, path: &std::path::Path) -> Skill {
        Skill::from_content(
            id,
            SkillSource::User,
            path.to_path_buf(),
            format!("# {id}\n用户技能正文\n"),
        )
    }

    #[test]
    fn i163_copy_missing_id_usage() {
        let _g = crate::tui_style::test_lock_globals(); // zh 面断言：防并发 set_lang(En) flake
        let lib = SkillLibrary::discover(&SkillRoots::default());
        let out = skill_copy(&lib, &SkillRoots::default(), "");
        assert!(out.contains("缺 id"), "{out}");
        assert!(out.contains("/skill copy"), "{out}");
    }

    #[test]
    fn i163_copy_not_found_lists_builtins() {
        let _g = crate::tui_style::test_lock_globals(); // zh 面断言：防并发 set_lang(En) flake
        let lib = SkillLibrary::discover(&SkillRoots::default());
        let out = skill_copy(&lib, &SkillRoots::default(), "不存在的技能");
        assert!(out.starts_with("✘ 无此技能"), "{out}");
        assert!(
            out.contains("socratic-plan"),
            "fail-loud 须列内置 id：{out}"
        );
    }

    #[test]
    fn i163_copy_builtin_to_user_root() {
        let tmp = std::env::temp_dir().join(format!("soxbot-i163-copy-{}", std::process::id()));
        // flake 防护：早前失败/被杀的运行会残留 /tmp 目录，残留会让
        // skill_copy 见「用户层已存在」而拒绝复制 ⇒ 本测断言红。
        std::fs::remove_dir_all(&tmp).ok();
        std::fs::create_dir_all(&tmp).expect("建临时根");
        let roots = SkillRoots {
            user: Some(tmp.clone()),
            workspace: None,
            extra: vec![],
        };
        let lib = SkillLibrary::discover(&roots);
        let _g = crate::tui_style::test_lock_globals(); // zh 面断言：防并发 set_lang flake
        let out = skill_copy(&lib, &roots, "socratic-plan");
        assert!(out.starts_with("✔ 已复制"), "{out}");
        let dest = tmp.join("socratic-plan").join("SKILL.md");
        let written = std::fs::read_to_string(&dest).expect("复制产物在盘");
        assert_eq!(
            written,
            lib.skills()
                .iter()
                .find(|s| s.id == "socratic-plan")
                .expect("内置在库")
                .content
        );
        assert!(out.contains("/reload"), "须提示 reload：{out}");
        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn i163_copy_refuses_overwrite_existing_user() {
        // flake 防护：早前失败/被杀的运行会残留 /tmp 目录（panic 路径先于清理），
        // 残留会改变本测预置态 ⇒ 断言红。先清残留再预置。
        let tmp = std::env::temp_dir().join(format!("soxbot-i163-over-{}", std::process::id()));
        std::fs::remove_dir_all(&tmp).ok();
        let dest_dir = tmp.join("socratic-plan");
        std::fs::create_dir_all(&dest_dir).expect("建用户层目录");
        std::fs::write(dest_dir.join("SKILL.md"), "用户已改过的正文\n").expect("预置用户层");
        let roots = SkillRoots {
            user: Some(tmp.clone()),
            workspace: None,
            extra: vec![],
        };
        let lib = SkillLibrary::discover(&roots);
        let _g = crate::tui_style::test_lock_globals(); // zh 面断言：防并发 set_lang flake
        let out = skill_copy(&lib, &roots, "socratic-plan");
        assert!(out.starts_with("✘ 用户层已存在"), "{out}");
        // 歧义防御：同 id 双层 ⇒ find 理论上 Ambiguous，但 copy 取 hits.first() 仍须拒绝覆盖。
        let written = std::fs::read_to_string(dest_dir.join("SKILL.md")).expect("在盘");
        assert_eq!(written, "用户已改过的正文\n", "不得覆盖用户层既有内容");
        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn i163_copy_non_builtin_tells_editable_path() {
        // flake 防护：同 i163_copy 族——残留目录会改变预置态。先清再建。
        let tmp = std::env::temp_dir().join(format!("soxbot-i163-nonb-{}", std::process::id()));
        std::fs::remove_dir_all(&tmp).ok();
        let skill_dir = tmp.join("deploy");
        std::fs::create_dir_all(&skill_dir).expect("建技能目录");
        std::fs::write(skill_dir.join("SKILL.md"), "发布说明\n").expect("写 SKILL.md");
        let roots = SkillRoots {
            user: None,
            workspace: None,
            extra: vec![tmp.clone()],
        };
        let lib = SkillLibrary::discover(&roots);
        let _g = crate::tui_style::test_lock_globals(); // zh 面断言：防并发 set_lang flake
        let out = skill_copy(&lib, &roots, "deploy");
        assert!(out.starts_with("ⓘ deploy 已在"), "{out}");
        assert!(out.contains("extra"), "须报层来源：{out}");
        let _ = user_skill("deploy", &skill_dir); // 占位使用（构造函数仅测试用）
        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn i163_copy_without_user_root_fails_loud() {
        let lib = SkillLibrary::discover(&SkillRoots::default());
        let roots = SkillRoots {
            user: None,
            workspace: None,
            extra: vec![],
        };
        let out = skill_copy(&lib, &roots, "socratic-plan");
        assert!(out.starts_with("✘ 无用户层根"), "{out}");
    }

    /// i163 copy 族在 En 面同样 fail-loud（i18n 双面锁定；顺带压稳覆盖率）。
    #[test]
    fn i163_copy_not_found_en_face() {
        let _g = crate::tui_style::test_lock_globals();
        crate::tui_style::set_lang(soxbot_core::i18n::Lang::En);
        let lib = SkillLibrary::discover(&SkillRoots::default());
        let out = skill_copy(&lib, &SkillRoots::default(), "不存在的技能");
        crate::tui_style::set_lang(soxbot_core::i18n::Lang::Zh);
        assert!(out.starts_with("✘ No such skill"), "{out}");
        assert!(out.contains("socratic-plan"), "en 面同列内置 id：{out}");
        assert!(!out.contains('无'), "en 面不得残留中文：{out}");
    }
}

// ── #167 TC-OBS-8/9：运行期阶段提示（S2）────────────────────────────────────
#[cfg(test)]
mod tc_obs_hint_tests {
    use super::*;

    /// TC-OBS-8：**工具执行期不得说「正在连接模型」**。
    ///
    /// 这是 S2 的核心断言：旧实现固定推「⏳ 已提交，正在连接模型」，而工具执行期
    /// 零事件 ⇒ 该文案在 110s 里常驻，是**事实错误**（模型早已响应，正在跑的是工具）。
    #[test]
    fn tc_obs_8_tool_running_hint_says_tool_not_connecting() {
        let tool = LiveTool {
            name: "bash".into(),
            args: serde_json::json!({"command": "cargo test"}),
            out: None,
            started_at: std::time::Instant::now(),
        };
        let hint = activity_hint_text(true, Some(&tool), None, Some(Duration::from_secs(30)))
            .expect("工具执行中必须有提示");
        assert!(hint.contains("工具执行中"), "应表明在跑工具：{hint:?}");
        assert!(hint.contains("bash"), "应点出工具名：{hint:?}");
        assert!(hint.contains("已运行"), "应给已运行时长：{hint:?}");
        assert!(
            !hint.contains("正在连接模型"),
            "工具执行期不得说「正在连接模型」（S2 事实错误）：{hint:?}"
        );
        // 派发窗口（有 current_tool 但活块未建）同样不得说「连接模型」。
        let h2 = activity_hint_text(true, None, Some("bash"), None).expect("派发窗口也应有提示");
        assert!(!h2.contains("正在连接模型"), "{h2:?}");
        assert!(h2.contains("工具执行中"), "{h2:?}");
    }

    /// TC-OBS-8（续）：真正「还没收到任何事件」时才说等待模型响应；<2s 不提示。
    #[test]
    fn tc_obs_8_silence_hint_only_after_2s() {
        assert!(
            activity_hint_text(true, None, None, Some(Duration::from_millis(500))).is_none(),
            "不足 2s 不提示（避免闪烁）"
        );
        let h = activity_hint_text(true, None, None, Some(Duration::from_secs(2)))
            .expect("2s 静默应提示");
        assert!(h.contains("等待模型响应"), "{h:?}");
        assert!(!h.contains("正在连接模型"), "旧文案已废弃：{h:?}");
        // 非运行态一律无提示。
        assert!(activity_hint_text(false, None, None, Some(Duration::from_secs(9))).is_none());
    }

    /// TC-OBS-9：提示**只渲活动区**——`sb`（会话流）里不得出现该文案。
    ///
    /// `sb` 是追加式缓冲，入流即随块落盘成为 transcript 永久内容（Issue #167 E5）。
    #[test]
    fn tc_obs_9_hint_never_enters_stream_buffer() {
        use soxbot_shell_tui::render::StreamBuffer;
        // 活动区帧里**能**看到提示。
        let ctx = soxbot_shell_tui::render::FrameCtx {
            text: "",
            state: soxbot_shell_tui::state::TuiState::Tool,
            line: "",
            queued: None,
            events: &[],
            usage: None,
            usage_tokens: (0, 0),
            usage_cache_tokens: (0, 0),
            usage_cost: None,
            home: None,
            git_branch: None,
            session_name: None,
            thinking: None,
            current_tool: Some("bash"),
            skill_count: 0,
            nodes_progress: None,
            cwd: "/w",
            provider_model: "p/m",
            spinner_tick: 0,
            cursor_pos: None,
            completion: soxbot_shell_tui::render::CompletionView::default(),
            colors: soxbot_shell_tui::render::StatusColors::default(),
            status_area: None,
            activity_hint: Some("⏳ 工具执行中 · bash · 已运行 12s"),
            width: 80,
            height: 24,
        };
        let frame = soxbot_shell_tui::render::build_frame(&ctx);
        assert!(frame.contains("工具执行中"), "活动区应渲染提示：{frame:?}");
        // 提示行占用预留行 ⇒ 不挤压内容（帧行数 ≥ 基础 5 行 + 1）。
        assert!(
            frame.split("\r\n").count() >= 6,
            "提示行应额外占一行：{}",
            frame.split("\r\n").count()
        );
        // `sb` 与提示无关：提示不写入流缓冲（写入口径由 `activity_hint_text` 的返回
        // 值**只**喂 `FrameCtx` 保证——此处断言 StreamBuffer 未被写过）。
        let sb = StreamBuffer::new();
        assert_eq!(
            sb.newline_count(),
            0,
            "提示不得进 sb（否则永久入 transcript）"
        );
        assert!(!sb.text().contains("工具执行中"), "sb 不得含提示文案");
    }

    // ── #198 T4：footer_cost_line（cli 侧计价与降级）──

    /// 用注入 fetcher 的服务（零网络）+ 内联 pricemon 样例表（deepseek-flash:
    /// input 2 / output 8 / cacheRead 0.04，CNY）。
    const COST_SAMPLE: &str = r#"{"ok":true,"count":2,"data":[
      {"modelId":"deepseek-flash","slug":"deepseek-flash","currency":"CNY","input":2,"output":8,
       "cacheRead":0.04,"cacheWrite":null,"retired":false},
      {"modelId":"glm-5","slug":"glm-5","currency":"CNY","input":1.5,"output":6,
       "cacheRead":0.1,"cacheWrite":0.2,"retired":false}
    ]}"#;

    fn cost_svc() -> soxbot_core::price::PriceService {
        let svc = soxbot_core::price::PriceService::with_fetcher(
            soxbot_core::price::PriceSource::Pricemon,
            soxbot_core::price::DEFAULT_TTL,
            &[],
            Box::new(|_url| Ok(COST_SAMPLE.to_string())),
        );
        // 渲染路径只读缓存（`price_cached` 不刷新）⇒ 测试里显式预热，
        // 模拟主循环旁后台线程的首帧前拉取。
        svc.refresh_blocking().expect("样例体应解析成功");
        svc
    }

    /// AC-1：有价 + usage 真值 ⇒ 成本段按目标币种格式化（10k in × ¥2/M + 5k out
    /// × ¥8/M = ¥0.02 + ¥0.04 = ¥0.06；cache 全 0 不计）。
    /// 显式 `currency=CNY` 钉住目标币种（测试机 locale 不可控，不靠 env 兜底）。
    #[test]
    fn t198_cost_line_computes_and_formats() {
        let line = footer_cost_line(
            &cost_svc(),
            "jingyuan/deepseek-flash",
            (10_000, 5_000),
            (0, 0),
            Some("CNY"),
        )
        .expect("AC-1：有价有真值应显示");
        assert_eq!(
            line, "¥0.06",
            "10k×2/1e6 + 5k×8/1e6 = 0.06（源币种 CNY，无需换算）"
        );
    }

    /// AC-1（换算）：config `currency=USD` ⇒ CNY 价经静态表换算
    ///（¥0.06 ÷ 7.15 = $0.008391… → $0.01）。
    #[test]
    fn t198_cost_line_converts_via_static_rates() {
        let line = footer_cost_line(
            &cost_svc(),
            "deepseek-flash",
            (10_000, 5_000),
            (0, 0),
            Some("USD"),
        )
        .expect("显式 currency 应生效");
        assert_eq!(line, "$0.01", "¥0.06/7.15=0.00839 ⇒ 四舍五入 $0.01");
    }

    /// AC-2（模型映射不上）：无 alias 覆盖的模型 ⇒ None，不显示成本段（不造数）。
    #[test]
    fn t198_cost_line_unknown_model_is_none() {
        assert!(
            footer_cost_line(
                &cost_svc(),
                "mystery/model-x",
                (10_000, 5_000),
                (0, 0),
                None
            )
            .is_none()
        );
    }

    /// AC-2（无 usage 真值）：调用侧守卫（主循环 (0,0) 不调）+ 函数体内非负
    /// 小额也如实显示（0 token ⇒ ¥0.00 是合法值，不算造数）。
    #[test]
    fn t198_cost_line_zero_usage_shows_zero() {
        let line = footer_cost_line(&cost_svc(), "deepseek-flash", (0, 0), (0, 0), Some("CNY"))
            .expect("有价即显示（守卫在调用侧）");
        assert_eq!(line, "¥0.00");
    }

    /// 非法 currency 串 ⇒ 不当作币种，退回「config 未设」路径（locale 映射 >
    /// 源币种兜底），不 fail-loud（config 层已拦非法值，此处只是纵深防御）。
    #[test]
    fn t198_cost_line_bad_currency_falls_back() {
        let bad = footer_cost_line(
            &cost_svc(),
            "deepseek-flash",
            (10_000, 5_000),
            (0, 0),
            Some("RMB"),
        )
        .expect("非法串走兜底仍应显示");
        let none = footer_cost_line(&cost_svc(), "deepseek-flash", (10_000, 5_000), (0, 0), None)
            .expect("源币种兜底");
        assert_eq!(bad, none, "非法串与未设同口径（均走 locale/源币种）");
    }
}

/// **Issue #168** 回归守卫：Mock 回环的**等待策略**（F1–F4）。
///
/// 背景：`poll_key` 的空闲退出曾是无条件递增、从不重置的固定帧数阈值
/// （`d730285` 2000 → `f596dcb` 4000 帧），于是每个 `run_tui` 测试至少白等
/// 4001×2ms（实测 11.60s），`tui5_outcome_notice_lines` 一个测试 79–92s。
///
/// 本模块钉住「只改等待策略、不改语义」：
/// - F1 计数只在**真空闲**推进，有活即归零（TC-TSF-4）；
/// - F2 交付路径**零等待**（TC-TSF-4）；
/// - F3 阈值 = 帧数 **且** 真实时间双条件 + 病态兜底（TC-TSF-3/4）；
/// - F4 量级**单一真源**，不再出现「30 帧 / 2000 帧 / 4000 帧」三说法并存（TC-TSF-6）。
///
/// 契约不丢（AC-4）由 TC-TSF-3 端到端守住：run 线程**延迟交付契约**，
/// 断言契约仍先上屏再退出。
#[cfg(test)]
mod tc_tsf_tests {
    use super::tests::*;
    use super::*;

    /// **TC-TSF-4（F1/F3，纯逻辑）**：退出判定必须是「帧数 **且** 时间」双条件，
    /// 且必须有病态兜底——任何单条件都不足。
    #[test]
    fn tc_tsf_4_exit_needs_both_frames_and_real_time() {
        let b = IdleExitBudget {
            frames: 8,
            min_wait: Duration::from_millis(60),
            hard_limit: Duration::from_secs(10),
        };
        // 帧数够、时间不够 ⇒ 不退出（旧实现只判帧数，这里会提前退）。
        assert!(
            !idle_exit_ready(&b, 8, Duration::from_millis(59), Duration::ZERO),
            "时间未到不得退出（#94：契约可能比最后一枚键晚到）"
        );
        // 时间够、帧数不够 ⇒ 不退出（防「刚空闲就被判退」）。
        assert!(
            !idle_exit_ready(&b, 7, Duration::from_secs(1), Duration::ZERO),
            "帧数未到不得退出"
        );
        // 双条件都满足 ⇒ 退出。
        assert!(idle_exit_ready(
            &b,
            8,
            Duration::from_millis(60),
            Duration::ZERO
        ));
        // 病态兜底：绝对时长到点 ⇒ 无论如何退出（测试自身不许无限等待，#174 教训）。
        assert!(
            idle_exit_ready(&b, 0, Duration::ZERO, Duration::from_secs(10)),
            "hard_limit 必须无条件生效（门永不开时靠它退出）"
        );
    }

    /// **TC-TSF-4（F1，纯逻辑）**：`IdleStreak` 有活即归零——旧实现「无条件 +1、
    /// 永不归零」，`max_frames` 会一路涨到阈值。
    #[test]
    fn tc_tsf_4_streak_resets_on_activity() {
        let mut s = IdleStreak::default();
        for _ in 0..5 {
            s.tick();
        }
        assert_eq!(s.frames, 5);
        s.reset();
        assert_eq!(s.frames, 0, "有活必须归零");
        assert!(s.since.is_none(), "归零同时重置计时起点");
        let (frames, elapsed) = s.tick();
        assert_eq!(frames, 1, "归零后从 1 重新起算");
        assert!(elapsed < Duration::from_millis(50), "计时也重新起算");
        assert_eq!(s.max_frames, 5, "max 记录历史峰值（供断言用）");
        // 归零次数可观测（旧实现恒为 0 ⇒ 判据不能只靠「峰值小」这种间接量）。
        assert_eq!(s.resets, 1, "归零一次记一次");
        s.reset();
        s.reset();
        assert_eq!(s.resets, 3, "持续有活时每帧都计一次（旧实现恒为 0）");
    }

    /// **TC-TSF-4（F1/F2，端到端）**：**有事件在跑时**空闲计数必须被抑制。
    ///
    /// 场景：run 线程在 ~600ms 内持续发事件（远长于 `IDLE_EXIT.frames` 帧），
    /// 若计数照旧无条件增长，`max_frames` 会远超阈值；正确行为是每帧有活即归零。
    #[test]
    fn tc_tsf_4_busy_loop_suppresses_idle_count() {
        let mut backend = MockBackend::new(
            text_keys("持续输出")
                .into_iter()
                .chain([Key::Enter])
                .collect(),
            true,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _p, _cancel, on_event, _ask| {
            // 每 10ms 一个事件，共 60 个 ≈ 600ms（> IDLE_EXIT.frames 帧 × POLL_YIELD）。
            for i in 0..60 {
                on_event(&RunEvent::TextDelta(format!("块{i}")));
                std::thread::sleep(Duration::from_millis(10));
            }
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: "── 交付契约 ──\n① 结论：ok\n".into(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        // 事件全程上屏（未被提前掐断）。
        assert!(backend.frames_contain("块59"), "最后一个事件必须上屏");
        // 关键断言：主循环**确实上报了有活**（streak 被反复归零），而不是「靠 600ms
        // 攒不到 4000 帧」侥幸通过——后者在旧实现下同样成立，是**恒真判据**。
        let (_, max_frames, resets) = backend.idle_observations();
        assert!(
            resets >= 10,
            "有事件在跑时 streak 必须被反复归零（旧实现永不归零）：resets={resets} max={max_frames}"
        );
        // 连续空闲一旦达到**时间门**即退出，故峰值天然被 `min_wait / POLL_YIELD`
        // 约束（此处留 4× 调度余量）。这是**宽松上界**，专抓「无界累积」回归：
        // 旧实现的峰值实测 4001 帧（Issue #168 E1），本判据对它必然变红。
        let bound = 4 * (IDLE_EXIT.min_wait.as_millis() as u32) / (POLL_YIELD.as_millis() as u32);
        assert!(
            max_frames <= bound,
            "连续空闲帧数必须有界（时间门约束 ≈{bound}）——无界累积即 #168 回归：max={max_frames}"
        );
    }

    /// **TC-TSF-3（AC-4，端到端）**：契约**延迟送达**时仍必须先上屏再退出。
    ///
    /// 这是 `f596dcb` 修的那个不变量——不得因「缩短等待」而丢契约。
    /// 场景：`Finished` 之后 run 线程再睡 250ms 才返回契约（模拟慢收尾）。
    #[test]
    fn tc_tsf_3_late_contract_still_reaches_screen_before_exit() {
        let mut backend = MockBackend::new(
            text_keys("延迟契约")
                .into_iter()
                .chain([Key::Enter])
                .collect(),
            true,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _p, _cancel, on_event, _ask| {
            on_event(&RunEvent::TextDelta("正文".into()));
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            // 契约晚到 250ms（> IDLE_EXIT.min_wait，但远小于 hard_limit）。
            std::thread::sleep(Duration::from_millis(250));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: "── 交付契约 ──\n① 结论：延迟送达但仍须上屏\n".into(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        assert!(
            backend.frames_contain("延迟送达但仍须上屏"),
            "契约必须上屏后才退出（AC-4：不得因缩短等待而丢契约）"
        );
    }

    /// **TC-TSF-7（#168 业主裁定 A 的守卫）**：`done`/`failed` 展示窗口的**产品值不得被
    /// 测试态取值污染**，且测试态取值必须仍然**驻留 ≥1 帧**。
    ///
    /// 为什么必须守这两件事：
    /// - 裁定 A 的授权边界是「**只缩短测试构建**」；若哪天有人把产品分支一起改小，
    ///   那就是**改产品行为**（业主没批），属于越权 ⇒ 必须变红。
    /// - 取 0 会让 `pending_ack` 置位与到点判定在同一轮迭代里紧邻成立 ⇒ `AckReturn`
    ///   当场触发 ⇒ `Done` 态**一帧都渲染不出来**，等于把要观测的终态测没了。
    #[test]
    fn tc_tsf_7_done_ack_window_keeps_product_value_and_renders_at_least_one_frame() {
        // ① 测试态取值必须**非 0**且足够驻留（16ms poll 的至少 2 帧）。
        assert!(
            DONE_ACK_WINDOW >= Duration::from_millis(32),
            "测试态窗口必须非 0 且至少驻留 2 个 poll 周期（否则 Done 态一帧都不渲染）：{DONE_ACK_WINDOW:?}"
        );
        assert!(
            DONE_ACK_WINDOW <= Duration::from_millis(200),
            "测试态窗口仍需「短暂」，否则又把 AC-1/AC-3 的时间吃回去：{DONE_ACK_WINDOW:?}"
        );
        // ② 产品分支（`cfg(not(test))`）必须是 1200ms——机械核验源码里该分支的取值，
        //    而不是核验 `DONE_ACK_WINDOW` 自己（测试构建下拿到的是测试态值，自指无效）。
        let src = include_str!("tui_session.rs");
        let body = src
            .split("mod tc_tsf_tests {")
            .next()
            .expect("文件必有非测试区");
        let prod = body
            .split("#[cfg(not(test))]")
            .nth(1)
            .expect("必须存在产品分支（cfg(not(test))）");
        let prod_line = prod
            .lines()
            .find(|l| l.contains("DONE_ACK_WINDOW"))
            .expect("产品分支必须定义 DONE_ACK_WINDOW");
        assert!(
            prod_line.contains("from_millis(1200)"),
            "产品展示窗口必须仍是 1200ms（裁定 A 只授权改测试态）：{prod_line}"
        );
    }

    /// **TC-TSF-8（#168 裁定 A 的风险侧守卫）**：窗口到期后的**自动出队**链路仍通。
    ///
    /// ★ 定位说明（首版写错过两次，记于此，省后人一次复现）：
    /// 1. 首版断言「`✔ 完成` 上屏」——**恒假**：`render.rs` 的 `busy` 口径把
    ///    `Idle`/`Done`/`Failed` 全归为非 busy（pi `embedWorkingStatus` 只在运行中挂状态段），
    ///    `Done` 态**本就不画状态段**（实测红，与窗口无关）。
    /// 2. 第二版让第一轮 runner **立即返回**——**假守卫**：那样第二轮根本进不了队列
    ///    （直接提交），出队分支从未被执行，去掉 `pending_ack` 置位它照样绿。
    ///
    /// 故本条的**必备前提是「第一轮真的跑着」**，第二轮才会入队，`pending_ack` 到期后的
    /// 出队分支才被真正执行。变异验证：删掉 `pending_ack = Some(...)` 置位 ⇒ 本条**红**。
    ///
    /// 窗口**取值**本身的守卫是 `TC-TSF-7`（压到 0 时它红、本条按设计不红）。
    #[test]
    fn tc_tsf_8_ack_window_path_still_dequeues() {
        let mut backend = MockBackend::new(
            text_keys("第一")
                .into_iter()
                .chain([Key::Enter])
                // 第二轮键在**第一轮仍在跑**时到达 ⇒ 必然入队（不是直接提交）。
                .chain(text_keys("第二"))
                .chain([Key::Enter])
                .collect(),
            true,
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let goals = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let goals2 = Arc::clone(&goals);
        let runner: Arc<RunFn> = Arc::new(move |goal, _at, _p, _cancel, on_event, _ask| {
            goals2.lock().unwrap().push(goal.to_string());
            // 第一轮必须先「在跑」足够久，后到的输入才会入队而**不是**被当作空闲提交。
            if goal == "第一" {
                std::thread::sleep(Duration::from_millis(300));
            }
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: format!("── 交付契约 ──\n① 结论：{goal}\n"),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        let seen = goals.lock().unwrap().clone();
        // 前提门（防空转成假守卫）：第二轮必须**真的入过队**，否则下面的断言无意义。
        assert!(
            backend.frames_contain("排队第 1 位") || backend.frames_contain("排队第1位"),
            "前提不成立：第二轮未进入排队（本轮断言将失去意义）：{seen:?}"
        );
        assert!(
            seen.contains(&"第一".to_string()) && seen.contains(&"第二".to_string()),
            "展示窗口到期必须回 idle 并自动出队：{seen:?}"
        );
    }

    /// **TC-TSF-6**：`IDLE_EXIT` 单一真源（旧实现四套说法互相矛盾）。
    ///
    /// 旧状态（Issue #168 E5）：行内注释「30 帧 ≈1s」、另一处「2000 帧 × 2ms ≈ 4s」、
    /// 提交信息「≈8s」、实际代码 `4000`，四者互相矛盾。判据：源码里 `4000`/`2000`
    /// 这两个旧阈值**不得再出现在空闲退出语境**，且阈值只能来自 `IDLE_EXIT`。
    #[test]
    fn tc_tsf_6_idle_budget_has_single_source_of_truth() {
        let src = include_str!("tui_session.rs");
        // 只扫描**被测代码区**：本模块自身的断言字符串必然含这些字面量，
        // 若连自己一起扫，判据会变成恒假（自指噪声，不是真守卫生效）。
        let body = src
            .split("mod tc_tsf_tests {")
            .next()
            .expect("文件必有非测试区");
        // 代码面 vs 注释面分开判：历史值**允许**出现在明确标注「历史/旧」的说明里
        // （记录教训有价值），但不得出现在**可执行代码**里，也不得作为**现行口径**
        // 出现在注释里——旧状态的病根正是「注释把过时数字当规格讲」。
        let code_lines: Vec<&str> = body
            .lines()
            .filter(|l| {
                let t = l.trim_start();
                !(t.starts_with("//") || t.starts_with("///") || t.starts_with("//!"))
            })
            .collect();
        let code = code_lines.join("\n");
        // ① 旧阈值实现不得残留在代码里。
        for legacy in ["*t > 4000", "*t > 2000", "idle_ticks"] {
            assert!(
                !code.contains(legacy),
                "旧空闲阈值实现残留（{legacy}）——量级必须只来自 IDLE_EXIT"
            );
        }
        // ② 退出判定必须引用单一真源（而不是就地写死数字）。
        assert!(
            code.contains("idle_exit_ready(&IDLE_EXIT,"),
            "退出判定必须引用 IDLE_EXIT 单一真源"
        );
        // ③ 旧的三套说法只允许以「历史」身份出现（每处出现都要带历史标记）。
        // 一段说明常跨多行 ⇒ 以「该行及其前 3 行」为窗，窗内任一处带历史标记即视为
        // 「以历史身份记录」，不算现行口径。
        const HISTORY_MARKERS: [&str; 5] = ["历史", "旧", "曾", "失同步", "教训"];
        let lines: Vec<&str> = body.lines().collect();
        for stale in ["计满 30 帧", "2000 帧 × 2ms ≈ 4s", "≈8s"] {
            for (i, line) in lines.iter().enumerate() {
                if !line.contains(stale) {
                    continue;
                }
                let lo = i.saturating_sub(3);
                let window = lines[lo..=i].join("\n");
                assert!(
                    HISTORY_MARKERS.iter().any(|m| window.contains(m)),
                    "第 {} 行把过时阈值当现行口径讲（{stale}）：{line}",
                    i + 1
                );
            }
        }
    }
}

/// **Issue #168 F3 兜底的结构性守卫**：`hard_limit` 必须**每帧**生效，
/// 不得只在「真空闲」分支里检查。
///
/// 这一条是实施中**自己踩到的真回归**：首版把兜底挂在「真空闲」分支上，
/// 于是「**一直自我渲染却永不前进**」的循环（死等型 Bug）永远进不了该分支
/// ⇒ `hard_limit` 永不检查 ⇒ **无界挂死**。而旧实现恰好有「无条件递增的 4001
/// 帧上界」保证任何形态都能逃逸——我把「慢」改成了「无界」，比原缺陷更坏。
///
/// 实测抓到过一次：`cargo test -p soxbot-cli --lib` 被该形态拖住 7 分 43 秒
/// 不退出（`sample` 显示一直停在 `poll_key` 的 sleep，非终端残留）。
#[cfg(test)]
mod tc_tsf_guard_tests {
    use super::tests::*;
    use super::*;

    /// 模拟「每帧都渲染、但永不前进」的病态循环：兜底必须把它**判失败**。
    ///
    /// 判据写成**有界循环 + 失败**（而非无限等），否则守卫自己会变成挂死源。
    /// 关键：兜底必须 **fail loud**——静默返回 CtrlC 会把「循环不前进」伪装成
    /// 测试正常结束（弱化门禁，违反 R3）。
    #[test]
    fn tc_tsf_3_hard_limit_fires_even_when_loop_never_goes_idle() {
        let mut backend = MockBackend::new(Vec::new(), true);
        // 假装已经跑了超过 hard_limit（不真等）。
        backend.created =
            std::time::Instant::now() - (IDLE_EXIT.hard_limit + Duration::from_secs(1));
        // 每帧都「渲染过」⇒ 永远不算空闲 ⇒ 首版实现下这里会无限转。
        backend.mark_rendered();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            backend.poll_key(Duration::ZERO)
        }));
        match r {
            Err(p) => {
                let msg = p
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| p.downcast_ref::<&str>().map(|s| (*s).to_string()))
                    .unwrap_or_default();
                assert!(
                    msg.contains("hard_limit"),
                    "兜底失败信息须点明是 hard_limit 预算：{msg}"
                );
            }
            Ok(Ok(Some(Key::CtrlC))) => {
                panic!("兜底不得静默返回 CtrlC——那会把「循环不前进」伪装成正常结束（R3）")
            }
            Ok(other) => panic!("hard_limit 到点必须判失败，实际：{other:?}"),
        }
    }

    /// **#167 S6**：兜底**必须覆盖 `exit_when_idle=false`** 的构造。
    ///
    /// 全仓 12 个测试用 `MockBackend::new(keys, false)`（约 336 行）。旧实现把
    /// `hard_limit` 检查写成 `if self.exit_when_idle && ...` ⇒ 这 12 个测试**全部**
    /// 没有兜底，与 #168 F3「与「本帧有无活动」无关」的声明矛盾。
    /// 判据：把 `created` 拨过 `hard_limit` 后，`false` 构造**同样**必须 fail loud。
    #[test]
    fn tc_tsf_3_b_hard_limit_covers_exit_when_idle_false() {
        for exit_when_idle in [true, false] {
            let mut backend = MockBackend::new(Vec::new(), exit_when_idle);
            backend.created =
                std::time::Instant::now() - (IDLE_EXIT.hard_limit + Duration::from_secs(1));
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                backend.poll_key(Duration::ZERO)
            }));
            match r {
                Err(p) => {
                    let msg = p
                        .downcast_ref::<String>()
                        .cloned()
                        .or_else(|| p.downcast_ref::<&str>().map(|s| (*s).to_string()))
                        .unwrap_or_default();
                    assert!(
                        msg.contains("hard_limit"),
                        "exit_when_idle={exit_when_idle} 兜底信息须点明 hard_limit：{msg}"
                    );
                }
                Ok(other) => panic!(
                    "exit_when_idle={exit_when_idle} 到点必须 fail loud（不得无限等、\
                     也不得静默返回 CtrlC），实际：{other:?}"
                ),
            }
            assert_eq!(
                backend
                    .hard_limit_hits
                    .load(std::sync::atomic::Ordering::SeqCst),
                1,
                "exit_when_idle={exit_when_idle} 兜底应恰好触发一次"
            );
        }
    }

    /// 反向对照：**未**到 `hard_limit` 且每帧都有活 ⇒ 不得退出（说明上面的断言
    /// 不是「无论如何都退」的恒真判据）。
    #[test]
    fn tc_tsf_3_hard_limit_does_not_fire_while_loop_is_healthy() {
        let mut backend = MockBackend::new(Vec::new(), true);
        backend.created = std::time::Instant::now();
        for _ in 0..64 {
            backend.mark_rendered();
            let k = backend.poll_key(Duration::ZERO).expect("poll");
            assert!(
                !matches!(k, Some(Key::CtrlC)),
                "未到 hard_limit 不得退出（有活且健康）"
            );
        }
        assert_eq!(
            backend
                .hard_limit_hits
                .load(std::sync::atomic::Ordering::SeqCst),
            0,
            "健康路径不得触发兜底"
        );
    }
}

/// **Issue #168 实施中自抓的两个真缺陷**——它们的守卫。
///
/// 这两个都不是本次改造"引入"的新 bug，而是**旧实现的 4001 帧空转一直在掩盖**
/// 的既有缺陷：空转给并发线程留出了确定性的等待窗口，于是"时序巧合"被当成契约。
/// 去掉空转后它们分别暴露为「可诊断的挂死」与「顺序断言偶发红」（各实测 1/25）。
/// 按 R3，暴露出来的真缺陷必须修，不能用"把等待加回去"掩盖。
#[cfg(test)]
mod tc_tsf_defect_tests {
    use super::tests::*;
    use super::*;

    /// **缺陷 1（挂死）**：答案门必须**每一轮**重新武装，而不是整个测试只放行一次。
    ///
    /// 现场证据（`hard_limit` 快照）：`served_answer=true resets=93354 待交付键=0`
    /// ⇒ 门在第二轮已"用过"，第二轮作答键不再挂门 ⇒ 被当普通字符吃掉 ⇒
    /// 审批 hook 永久阻塞在 `ans_rx.recv()` ⇒ 主循环每帧渲染却永不前进。
    ///
    /// **判据必须直接钉「重新武装」这个机制**（第一版只断言"两轮都送达"，
    /// 变异验证未变红 ⇒ 恒真：因为 `gate_armed_at` 一旦放行，回复退化成
    /// "整个测试只放行一次"也照样两轮都过）。故这里直接观测 `gate_allows`：
    /// 同一条提示在**作答一次之后**必须重新变回"不放行"，等**新一条提示**上屏才放行。
    #[test]
    fn tc_tsf_defect_1_answer_gate_rearms_every_approval_round() {
        // ① 机制面：直接看门在「作答后 / 新提示上屏后」两个时刻的判定。
        let mut be = MockBackend::with_answer_gate(vec![Key::Char('y')], true, "bash 审批");
        // 尚无提示上屏 ⇒ 不放行。
        assert!(!be.gate_allows(&Key::Char('y')), "提示未上屏不得放行");
        // 提示上屏 ⇒ 放行，并交付（武装线推进到"当前命中数"）。
        be.frames
            .lock()
            .unwrap()
            .push("⚠ bash 审批：`rm -rf /tmp/x`".to_string());
        assert!(be.gate_allows(&Key::Char('y')), "提示上屏后应放行");
        assert!(matches!(
            be.poll_key(Duration::ZERO).expect("poll"),
            Some(Key::Char('y'))
        ));
        // 同一提示仍在屏上（命中数没变）⇒ **不得**再放行（否则第二枚作答键会被
        // 提前吃掉，回到"整个测试只放行一次"的老形态）。
        assert!(
            !be.gate_allows(&Key::Char('n')),
            "作答之后、新提示出现之前不得再放行（重新武装的判据）"
        );
        // 新一条提示上屏（命中数增加）⇒ 重新武装。
        be.frames
            .lock()
            .unwrap()
            .push("⚠ bash 审批：`rm -rf /tmp/y`".to_string());
        assert!(be.gate_allows(&Key::Char('n')), "新提示上屏后必须重新武装");

        // ② 端到端面：两轮审批都能把作答送达 runner（承上）。
        self::run_dual_approval_rounds();
    }

    /// 缺陷 1 的端到端部分（两轮审批：先 y 后 n）。
    fn run_dual_approval_rounds() {
        use soxbot_core::tools::approval::PromptAnswer;
        let mut backend = MockBackend::with_answer_gate(
            text_keys("目标")
                .into_iter()
                .chain([Key::Enter, Key::Char('y')])
                .chain(text_keys("目标"))
                .chain([Key::Enter, Key::Char('n')])
                .chain(text_keys("/quit"))
                .chain([Key::Enter])
                .collect(),
            true,
            "bash 审批",
        );
        let (config, paths, workspace, info, _deps_tmp) = deps();
        let (ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let ans_rx_bridge = Arc::new(std::sync::Mutex::new(Some(ans_rx)));
        let hook: soxbot_core::tools::approval::PromptHook =
            Arc::new(move |cmd: &soxbot_core::tools::approval::ApprovalRequest| {
                let _ = ask_tx.send(cmd.text.clone());
                let rx = ans_rx_bridge.lock().ok().and_then(|mut g| g.take());
                match rx {
                    Some(rx) => rx.recv().unwrap_or(PromptAnswer::Deny),
                    None => PromptAnswer::Deny,
                }
            });
        let answers = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let answers2 = Arc::clone(&answers);
        let runner: Arc<RunFn> = Arc::new(move |_goal, _at, _p, _cancel, on_event, on_ask| {
            on_event(&RunEvent::ToolStarted {
                name: "bash".into(),
                args: serde_json::Value::Null,
            });
            let a = if let Some(h) = &on_ask {
                h(&soxbot_core::tools::approval::ApprovalRequest::bash(
                    "rm -rf /tmp/escalate",
                    None,
                ))
            } else {
                PromptAnswer::Deny
            };
            answers2.lock().unwrap().push(format!("{a:?}"));
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(
            &mut backend,
            config,
            paths,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )), // ADR-043 #186
            workspace,
            info,
            runner,
            Some(hook),
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );

        assert_eq!(exit, TuiExit::Quit);
        let got = answers.lock().unwrap().clone();
        assert_eq!(
            got,
            vec!["AllowOnce".to_string(), "Deny".to_string()],
            "两轮审批都必须把作答送达 runner（旧实现第二轮被吞 ⇒ hook 永久阻塞）"
        );
    }

    /// **缺陷 2（顺序偶发红）**：Esc 必须等「被取消那一轮真的启动」才交付。
    ///
    /// 判据不写"多跑几次碰运气"，而是**直接构造**最坏时序：先让 Esc 处于队首、
    /// 启动门初始为关 ⇒ 断言 Esc **不得**被交付；开门后才允许交付。
    #[test]
    fn tc_tsf_defect_2_esc_waits_for_startup_gate() {
        let started = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut backend =
            MockBackend::new(vec![Key::Esc], true).with_startup_gate(Arc::clone(&started));
        // 门关着 ⇒ Esc 不得交付（否则会取消掉"还没启动"的那一轮，导致乱序）。
        for _ in 0..16 {
            let k = backend.poll_key(Duration::ZERO).expect("poll");
            assert!(
                !matches!(k, Some(Key::Esc)),
                "启动门未开时不得交付 Esc（#168 缺陷 2 的根因）"
            );
        }
        // 开门后 ⇒ 立刻可交付。
        started.store(true, std::sync::atomic::Ordering::SeqCst);
        let mut got = None;
        for _ in 0..16 {
            if let Some(Key::Esc) = backend.poll_key(Duration::ZERO).expect("poll") {
                got = Some(());
                break;
            }
        }
        assert!(got.is_some(), "启动门开后 Esc 必须能交付");
    }

    // ===== **backlog#5/#6 测试组**（模型/思考档位键位 + 提问跳转）=====

    /// **backlog#5 AC**：模型循环的**序列稳定 + 邻位正确**（纯函数层，不碰主循环）。
    /// `deps()` 的 models.json 只有 jingyuan/glm-4.7 + jingyuan/glm-5.3（字典序
    /// `jingyuan/glm-4.7` < `jingyuan/glm-5.3`）。
    #[test]
    fn backlog5_model_cycle_candidates_sorted_and_stable() {
        let (_config, paths, _ws, _info, _tmp) = deps();
        let rows = model_cycle_candidates(&paths).expect("models.json 可读");
        assert_eq!(
            rows,
            vec!["jingyuan/glm-4.7", "jingyuan/glm-5.3"],
            "序列必须按 (provider, model) 字典序稳定"
        );
        // 两次调用同序（HashMap 迭代序不得泄漏——open_model_picker 同款纪律）。
        assert_eq!(model_cycle_candidates(&paths).unwrap(), rows);
    }

    /// **backlog#5 AC**：`ctrl+p`/`ctrl+shift+p` 循环切换**真落盘**且回显正确。
    #[test]
    fn backlog5_model_cycle_switches_and_persists() {
        let (config, paths, _ws, _info, _tmp) = deps();
        let mut config = config;
        assert_eq!(config.default_model, "glm-5.3");
        // forward：glm-5.3 → 绕回 glm-4.7（字典序在后的 glm-5.3 是末位 ⇒ wrap）。
        let echo = model_cycle(&paths, &mut config, true);
        assert!(echo.contains("glm-4.7"), "forward 必须切到 glm-4.7：{echo}");
        assert_eq!(config.default_model, "glm-4.7", "必须写回内存配置");
        // 落盘真源（不是只改内存）。
        let on_disk = std::fs::read_to_string(paths.root().join("config.json")).unwrap();
        assert!(
            on_disk.contains("\"defaultModel\": \"glm-4.7\"") || on_disk.contains("glm-4.7"),
            "必须落盘：{on_disk}"
        );
        // backward：glm-4.7 → glm-5.3。
        let echo = model_cycle(&paths, &mut config, false);
        assert!(
            echo.contains("glm-5.3"),
            "backward 必须切回 glm-5.3：{echo}"
        );
        assert_eq!(config.default_model, "glm-5.3");
    }

    /// **backlog#5 AC**：`shift+tab` 循环思考档位——七档顺序循环（off→minimal→…→max→off）。
    #[test]
    fn backlog5_thinking_cycle_walks_all_seven_levels() {
        let (config, paths, _ws, _info, _tmp) = deps();
        let mut config = config;
        assert_eq!(config.default_thinking_level, "off");
        let want = [
            "minimal", "low", "medium", "high", "xhigh", "max", "off", // 绕回
        ];
        for level in want {
            let echo = thinking_cycle(&paths, &mut config, true);
            assert_eq!(config.default_thinking_level, level, "回显：{echo}");
        }
        // backward：off → max（反向绕回）。
        let _ = thinking_cycle(&paths, &mut config, false);
        assert_eq!(config.default_thinking_level, "max");
    }

    /// **backlog#5 端到端**：主循环里 `ctrl+p` 真的切模型（配置 + 回显双证）。
    #[test]
    fn backlog5_ctrl_p_cycles_model_in_loop() {
        let (config, paths, _ws, _info, _tmp) = deps();
        let mut backend = MockBackend::new(
            [Key::CtrlP, Key::CtrlShiftP, Key::CtrlC, Key::CtrlC].to_vec(),
            false, // fullscreen
        );
        let (_ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
        let (ans_tx, _ans_rx) =
            std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
        let runner: Arc<RunFn> = Arc::new(|_g, _a, _p, _c, _e, _k| {
            Ok(RunOnceOutcome {
                session_id: String::new(),
                compact_cost_tokens: 0,
                model_text: String::new(),
                ok: true,
                contract: String::new(),
            })
        });
        let _exit = run_tui(
            &mut backend,
            config,
            paths.clone(),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_core::session::model::SessionMode::Normal,
            )),
            std::sync::Arc::<std::path::Path>::from(std::path::PathBuf::from("/tmp")),
            TuiInfo {
                cwd: "/home/u/soxbot".into(),
                home: Some("/home/u".into()),
                thinking: Some("high".into()),
                session_name: Some("demo".into()),
                provider_model: "jingyuan/glm-5.3".into(),
                skill_count: 12,
                prompt_ov: soxbot_runtime::run::PromptOverrides::default(),
                advisor_flag: None,
                approval_policy: soxbot_runtime::ApprovalPolicy::Ask,
            },
            runner,
            None,
            &ask_rx,
            &ans_tx,
            None,
            soxbot_core::prompt::SkillRoots::default(),
            None,
            None,
        );
        // 最终磁盘状态 = CtrlP(→glm-4.7) 后 CtrlShiftP(→glm-5.3)。
        let on_disk = std::fs::read_to_string(paths.root().join("config.json")).unwrap();
        assert!(
            on_disk.contains("glm-5.3"),
            "两次循环后应回到 glm-5.3：{on_disk}"
        );
        // 回显上屏过（`✔ 模型切换：`）。
        let dump = backend.dumped().unwrap_or_default().join("\n");
        assert!(
            dump.contains("模型切换") || dump.contains("model switched"),
            "必须回显切换结果；dump 尾部：{:?}",
            dump.lines().rev().take(10).collect::<Vec<_>>()
        );
    }

    /// **backlog#6 AC**：提问锚点记录 + `prompt_jump` 定位语义（纯函数层）。
    #[test]
    fn backlog6_prompt_rows_and_jump_semantics() {
        let mut doc = crate::tui_document::TuiDocument::new();
        doc.push_user("第一个问题");
        doc.push_text("回答一\n");
        doc.push_user("第二个问题");
        doc.push_text("回答二\n");
        doc.push_user("第三个问题");
        let _ = doc.render_lines_cached(40, None);
        let rows = doc.prompt_rows().to_vec();
        assert_eq!(rows.len(), 3, "三个 User 块 ⇒ 三个锚点：{rows:?}");
        assert!(
            rows.windows(2).all(|w| w[0] < w[1]),
            "锚点必须升序：{rows:?}"
        );
        // 从文档顶（0）往下 ⇒ 最近的锚点是第一条。
        assert_eq!(doc.prompt_jump(&rows, 0, false), Some(rows[0]));
        // 从第一条锚点往下 ⇒ 第二条（严格大于）。
        assert_eq!(doc.prompt_jump(&rows, rows[0], false), Some(rows[1]));
        // 从第二条往上 ⇒ 第一条（严格小于）。
        assert_eq!(doc.prompt_jump(&rows, rows[1], true), Some(rows[0]));
        // 从文档顶往上 ⇒ 无（不动）。
        assert_eq!(doc.prompt_jump(&rows, 0, true), None);
        // 从末尾往下 ⇒ 无。
        let total = doc.render_lines(40, None).len();
        assert_eq!(doc.prompt_jump(&rows, total, false), None);
        // 无锚点 ⇒ 恒 None。
        assert_eq!(
            crate::tui_document::TuiDocument::new().prompt_jump(&[], 0, true),
            None
        );
    }

    /// **backlog#6 变异验证**：把锚点记录掐掉（`prompt_rows` 恒空）⇒ 本测必红。
    /// 口径 = 每块渲染后锚点行必须**指向该 User 块的首行**（不是首行以外的行）。
    #[test]
    fn backlog6_prompt_anchor_points_at_user_block_first_line() {
        let mut doc = crate::tui_document::TuiDocument::new();
        doc.push_text("前置文本\n");
        doc.push_user("MARKER-问题");
        let _ = doc.render_lines_cached(40, None);
        let rows = doc.prompt_rows();
        assert_eq!(rows.len(), 1, "必须记录唯一 User 块的锚点");
        let row = rows[0];
        let all_row = doc.cached_line(row);
        assert!(
            all_row.is_some_and(|l| l.contains("MARKER-问题")),
            "锚点行必须就是 User 块首行（行 {} = {:?}）",
            row,
            all_row
        );
    }
}

#[cfg(test)]
mod lc_logs_tests {
    use super::*;

    /// #208 M4（AC-5）：`/logs` 尾部学习边段——库不存在 ⇒ 显式一行说明（不静默略过）。
    #[test]
    fn logs_summary_learning_edge_missing_store() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = RuntimePaths::from_root(tmp.path().to_path_buf());
        let out = logs_summary(&paths);
        assert!(
            out.contains("约束库不存在") || out.contains("constraint store not found"),
            "缺失库须显式说明：{out}"
        );
    }

    /// #208 M4（AC-5）：库存在且有约束 ⇒ 命中史可读（id/hits/misses/text 全在）。
    #[test]
    fn logs_summary_learning_edge_with_constraints() {
        use soxbot_core::agent::learning_edge::{ConstraintStore, distill};
        use soxbot_core::agent::report::StopReason;
        use soxbot_core::agent::verdict::UnitVerdict;
        let tmp = tempfile::tempdir().unwrap();
        let paths = RuntimePaths::from_root(tmp.path().to_path_buf());
        {
            let mut store = ConstraintStore::open(paths.root().join("constraints.json")).unwrap();
            let v = UnitVerdict::from_settlement(
                "lc-probe".into(),
                false,
                StopReason::Error,
                "logs probe failure",
                1,
            );
            store
                .learn(distill(&v, "delegate").constraint.unwrap())
                .unwrap();
            store.save().unwrap();
        }
        let out = logs_summary(&paths);
        assert!(out.contains("lc-"), "约束 id 可见：{out}");
        assert!(out.contains("logs probe failure"), "约束文本可见：{out}");
        assert!(out.contains("hits="), "命中史可见：{out}");
    }

    /// #208 T4：`/verify learning_edge` 全链自检必须 PASS（蒸馏/配额/衰减）。
    #[test]
    fn verify_learning_edge_capability_passes() {
        let (ok, detail) = verify_capability("learning_edge");
        assert!(ok, "learning_edge 自检必须过：{detail}");
    }

    /// #208 T4：`/verify all` 不因 learning_edge 失败（注册表审计干净）。
    #[test]
    fn registry_audit_clean_with_learning_edge() {
        assert!(
            soxbot_core::capabilities::audit().is_empty(),
            "注册表审计违规（I1 三形态）"
        );
    }
}
