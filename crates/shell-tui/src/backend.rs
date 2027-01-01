//! crossterm 薄后端（裁定 #1/#4/#8）：终端初始化/事件循环/绘制。
//!
//! 行编辑**由调用方驱动**（#94）：backend 只回单键事件，输入行缓冲与
//! 提交解析在 `main`（slash::parse）——raw mode 无回显，draw 负责渲染输入行。
//!
//! 帧布局（行式，自上而下）：
//! 1. 流式/结果区（尾部跟随，宽度自适应）
//! 2. 排队行（仅排队时）
//! 3. 用量行（有用量数据时）
//! 4. 状态行（7 态）
//! 5. 输入行（缓冲 + 块光标）

use std::io::{BufWriter, Stdout, Write as _};
use std::time::Duration;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEventKind};
use crossterm::terminal::{ClearType, disable_raw_mode, enable_raw_mode};
use crossterm::{ExecutableCommand as _, QueueableCommand as _, queue};

use crate::event::TuiEvent;
use crate::render;

/// 光标位置标记（#112-P6b）：APC 序列（`ESC _ pi:c BEL`），终端零宽忽略。
/// 组帧层埋在光标插入位，`paint_active` 写行时剥除并换算硬件光标列
/// （pi-tui `CURSOR_MARKER` 同口径；IME 候选窗锚定硬件光标）。
pub const MARKER: &str = "\u{1b}_pi:c\u{7}";

/// **编辑器动作**（item 3；键位与语义照 pi `keybindings.md` 的 `tui.editor.*` 缺省）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditAction {
    /// 按词左移（`alt+←` / `ctrl+←` / `alt+b`）。
    WordLeft,
    /// 按词右移（`alt+→` / `ctrl+→` / `alt+f`）。
    WordRight,
    /// 前向删字符（`delete` / `ctrl+d`）。
    DeleteForward,
    /// 按词后删（`ctrl+w` / `alt+backspace`）。
    DeleteWordBackward,
    /// 按词前删（`alt+d` / `alt+delete`）。
    DeleteWordForward,
    /// 删到行首（`ctrl+u`）。
    DeleteToLineStart,
    /// 删到行尾（`ctrl+k`）。
    DeleteToLineEnd,
    /// 粘贴剪贴环首条（`ctrl+y`）。
    Yank,
    /// 剪贴环轮换（`alt+y`）。
    YankPop,
    /// 撤销（`ctrl+-`）。
    Undo,
}

/// 可打印字符判定（供输入线程区分「插入」与「动作」——目前只用于文档说明）。
///
/// 单键事件（#94：backend 只回键，行编辑/语义在调用方）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Backspace,
    /// ←：光标左移（P6b）。
    Left,
    /// →：光标右移（P6b）。
    Right,
    /// Home / Ctrl+A：跳行首（P6b）。
    Home,
    /// End / Ctrl+E：跳行尾（P6b）。
    End,
    /// ↑：输入历史上一条（P6b）；**选择器打开时**= 选中项上移（#149 P2）。
    Up,
    /// ↓：输入历史下一条（P6b）；**选择器打开时**= 选中项下移（#149 P2）。
    Down,
    /// Tab：选择器切作用域 / `/` 命令补全接受（#149 P2/P3；pi `Tab to view all.`）。
    Tab,
    Esc,
    CtrlC,
    /// `Ctrl+D`（backlog#2/M1）：空编辑器时退出；非空时前向删字符（等价 Delete），
    /// 与 `delete` 键区分以便会话层实现 pi 语义。
    CtrlD,
    /// Ctrl+J：插入换行（#156；pi `tui.input.newLine = shift+enter, ctrl+j`）。
    /// crossterm 在扩展键协议终端把 Ctrl+J 解析为 `Char('j') + CONTROL`。
    CtrlJ,
    /// Ctrl+O：折叠/展开工具输出（#136 TUI-4；pi `app.tools.expand` 缺省键位）。
    CtrlO,
    /// Ctrl+T：折叠/展开思考块（#136 TUI-4；pi `app.thinking.toggle` 缺省键位）。
    CtrlT,
    /// **Ctrl+B**（业主 5C 裁定）：折叠/展开**状态区**（默认 5 行 / 展开 15 行）。
    CtrlB,
    /// 粘贴开始标记（bracketed paste）：会话层在 PasteStart..PasteEnd 之间
    /// 批量插入字符、**跳过补全菜单**（避免粘贴 `/` 或 `@` 触发候选弹出）。
    PasteStart,
    /// 粘贴结束标记。
    PasteEnd,
    /// PageUp：整页上滚（#142 DOC-2；pi `tui.altScreen.pageUp`）。
    PageUp,
    /// PageDown：整页下滚（#142 DOC-2；pi `tui.altScreen.pageDown`）。
    PageDown,
    /// Ctrl+Home：跳到文档顶（#142 DOC-2；pi `tui.altScreen.top`）。
    CtrlHome,
    /// Ctrl+End：跳到底（恢复贴底跟随；#142 DOC-2；pi `tui.altScreen.bottom`）。
    CtrlEnd,
    /// 滚轮（#142 DOC-2）：`(方向, Alt)`；方向 `-1` = 上、`+1` = 下（Alt ⇒ pi ×5）。
    Wheel(i8, bool),
    /// 左键按下（#142 DOC-4）：屏坐标 `(x, y)`（0 基，SGR 1006 上报）。
    MouseDown(usize, usize),
    /// 左键释放（#142 DOC-4）。
    MouseUp(usize, usize),
    /// 左键**按下期间**的移动（#142 DOC-4；pi 用 `button & 32` 判定拖动）。
    MouseDrag(usize, usize),
    /// **指针移动（无按键）**（#142 DOC-2 hover）：crossterm `MouseEventKind::Moved`。
    ///
    /// 仅用于**滚动条 hover 可见性**——pi 就是为这个才开 `?1003h` any-motion 上报
    /// （`updateScrollbarHover`）。另一个用途是选区拖动中的边缘自动滚动（待做）。
    MouseMove(usize, usize),
    /// **Ctrl+Shift+F**（backlog#2）：开关转录内搜索（pi `tui.altScreen.search`）。
    CtrlShiftF,
    /// **Ctrl+G**（backlog#2）：下一个匹配（pi `tui.altScreen.searchNext`）。
    CtrlG,
    /// **Ctrl+Shift+G**（backlog#2）：上一个匹配（pi `tui.altScreen.searchPrevious`）。
    CtrlShiftG,
    /// **Ctrl+L**（backlog#5）：打开**模型选择器**（pi `app.model.select`）。
    CtrlL,
    /// **Ctrl+P**（backlog#5）：循环到**下一个**模型（pi `app.model.cycleForward`）。
    CtrlP,
    /// **Ctrl+Shift+P**（backlog#5）：循环到**上一个**模型（pi `app.model.cycleBackward`）。
    CtrlShiftP,
    /// **Shift+Tab**（backlog#5）：循环**思考档位**（pi `app.thinking.cycle`）。
    ShiftTab,
    /// **Ctrl+↑**（backlog#6）：跳到**上一条提问**（pi `tui.altScreen.previousPrompt`）。
    CtrlUp,
    /// **Ctrl+↓**（backlog#6）：跳到**下一条提问**（pi `tui.altScreen.nextPrompt`）。
    CtrlDown,
    /// **Ctrl+Shift+↑**（backlog#6）：同上（pi 的另一个缺省键；macOS/Linux 主用）。
    CtrlShiftUp,
    /// **Ctrl+Shift+↓**（backlog#6）：同上。
    CtrlShiftDown,
    /// **编辑器动作**（item 3：pi `tui.editor.*` 的非基础动作）。
    ///
    /// 用**单变体携带操作**而不是每动作加一个 `Key` 变体：后者要在所有 `match Key` 站点
    /// 逐个补臂（易漏），前者只多一个臂。
    EditOp(EditAction),
    Resize,
    Other,
}

/// OSC 应答吞除状态机单步（#112-P6f，纯逻辑可测）。
///
/// 输入 `(swallowing, left, code, modifiers)` ⇒ 输出
/// `(吞除中?, 剩余预算, 该事件是否应丢弃)`。
/// 把 crossterm `Event` 翻译成 `Key`（输入线程用——纯函数无状态）。
/// `Event::Paste` 特殊处理：返回 `Some(Key::PasteStart)`，**不**拆字符——
/// 主线程 `poll_key` 收到 `PasteStart` 后标记 `pasting=true`，
/// 后续 `poll_key` 从 `paste_queue` 逐枚返回字符 + `PasteEnd`。
/// 但输入线程无法写主线程的 `paste_queue`（它归 `Terminal` struct 私有）⇒
/// `Paste` 事件改为在输入线程内拆成 `Key::PasteStart` + 逐个 `Key::Char` + `Key::PasteEnd`，
/// 全部推入 channel，主线程的 `poll_key` 逐枚取出。
#[cfg(test)]
fn translate_event(ev: &Event) -> Vec<Key> {
    translate_event_with(ev, None)
}

/// #177 T2：带键位覆盖表的翻译（覆盖先行、默认表兜底）——`None` = 纯默认表
/// （与 [`translate_event`] 逐字节同行为）。覆盖命中 ⇒ 该物理键**只**产生
/// 覆盖动作对应的 `Key`（不叠加默认臂）。
fn translate_event_with(ev: &Event, keymap: Option<&crate::keymap::Keymap>) -> Vec<Key> {
    match ev {
        Event::Key(KeyEvent {
            code,
            modifiers,
            kind: KeyEventKind::Press,
            ..
        }) => {
            // #177 T2：覆盖表先行（精确三元组匹配；未命中落下方默认 match）。
            // 只对**键事件**生效——鼠标/resize/paste 不参与键位自定义。
            if let Some(km) = keymap
                && let Some(action) = km.lookup(*code, *modifiers)
            {
                return vec![action.to_key()];
            }
            vec![match (code, modifiers) {
                (KeyCode::Esc, _) => Key::Esc,
                // **item 3：pi `tui.editor.*` 动作键**——带修饰的臂**必须先于**裸键臂
                // （否则 `alt+←` 会落进 `(KeyCode::Left, _) => Key::Left`）。
                (KeyCode::Left, m)
                    if m.contains(KeyModifiers::ALT) || m.contains(KeyModifiers::CONTROL) =>
                {
                    Key::EditOp(EditAction::WordLeft)
                }
                (KeyCode::Right, m)
                    if m.contains(KeyModifiers::ALT) || m.contains(KeyModifiers::CONTROL) =>
                {
                    Key::EditOp(EditAction::WordRight)
                }
                (KeyCode::Char('b'), m) if m.contains(KeyModifiers::ALT) => {
                    Key::EditOp(EditAction::WordLeft)
                }
                (KeyCode::Char('f'), m) if m.contains(KeyModifiers::ALT) => {
                    Key::EditOp(EditAction::WordRight)
                }
                (KeyCode::Char('b'), m)
                    if m.contains(KeyModifiers::CONTROL) && !m.contains(KeyModifiers::SHIFT) =>
                {
                    Key::Left
                }
                (KeyCode::Char('f'), m)
                    if m.contains(KeyModifiers::CONTROL) && !m.contains(KeyModifiers::SHIFT) =>
                {
                    Key::Right
                }
                (KeyCode::Delete, m) if m.contains(KeyModifiers::ALT) => {
                    Key::EditOp(EditAction::DeleteWordForward)
                }
                (KeyCode::Delete, _) => Key::EditOp(EditAction::DeleteForward),
                (KeyCode::Char('d'), m) if m.contains(KeyModifiers::ALT) => {
                    Key::EditOp(EditAction::DeleteWordForward)
                }
                (KeyCode::Char('d'), m) if m.contains(KeyModifiers::CONTROL) => Key::CtrlD,
                (KeyCode::Char('w'), m) if m.contains(KeyModifiers::CONTROL) => {
                    Key::EditOp(EditAction::DeleteWordBackward)
                }
                (KeyCode::Backspace, m) if m.contains(KeyModifiers::ALT) => {
                    Key::EditOp(EditAction::DeleteWordBackward)
                }
                (KeyCode::Char('u'), m) if m.contains(KeyModifiers::CONTROL) => {
                    Key::EditOp(EditAction::DeleteToLineStart)
                }
                (KeyCode::Char('k'), m) if m.contains(KeyModifiers::CONTROL) => {
                    Key::EditOp(EditAction::DeleteToLineEnd)
                }
                (KeyCode::Char('y'), m) if m.contains(KeyModifiers::ALT) => {
                    Key::EditOp(EditAction::YankPop)
                }
                (KeyCode::Char('y'), m) if m.contains(KeyModifiers::CONTROL) => {
                    Key::EditOp(EditAction::Yank)
                }
                (KeyCode::Char('-'), m) if m.contains(KeyModifiers::CONTROL) => {
                    Key::EditOp(EditAction::Undo)
                }
                // **backlog#1 / pi `tui.input.newLine` = `shift+enter` / `ctrl+j`**：shift+enter 插换行，
                // **不得**当提交（旧行为把它当 `Enter` ⇒ 半截输入被误提交）。
                // 仅当终端把 shift+enter 与 enter 区分开时可达 ⇒ 进屏启用 kitty 协议
                // `DISAMBIGUATE_ESCAPE_CODES`（见 `enhanced_keys_enabled`）。
                (KeyCode::Enter, m) if m.contains(KeyModifiers::SHIFT) => Key::CtrlJ,
                (KeyCode::Enter, _) => Key::Enter,
                // **backlog#5**：`shift+tab`——两个来源：crossterm 的 `BackTab`（传统终端）
                // 与 kitty 协议下的 `Tab+SHIFT`（见下臂）；两处都必须**先于**裸 `Tab`，
                // 否则 shift+tab 会被当补全键吞掉。
                (KeyCode::Tab, m) if m.contains(KeyModifiers::SHIFT) => Key::ShiftTab,
                (KeyCode::Tab, _) => Key::Tab,
                (KeyCode::Backspace, _) => Key::Backspace,
                (KeyCode::Char('c'), m) if m.contains(KeyModifiers::CONTROL) => Key::CtrlC,
                // **backlog#2**：检索键（pi `tui.altScreen.search*`）。带 SHIFT 的臂**必须先于**
                // 不带 SHIFT 的臂（否则 `ctrl+shift+f` 会被当成未分配）。
                (KeyCode::Char('f'), m)
                    if m.contains(KeyModifiers::CONTROL) && m.contains(KeyModifiers::SHIFT) =>
                {
                    Key::CtrlShiftF
                }
                (KeyCode::Char('g'), m)
                    if m.contains(KeyModifiers::CONTROL) && m.contains(KeyModifiers::SHIFT) =>
                {
                    Key::CtrlShiftG
                }
                (KeyCode::Char('g'), m) if m.contains(KeyModifiers::CONTROL) => Key::CtrlG,
                (KeyCode::Char('o'), m) if m.contains(KeyModifiers::CONTROL) => Key::CtrlO,
                (KeyCode::Char('t'), m) if m.contains(KeyModifiers::CONTROL) => Key::CtrlT,
                (KeyCode::Char('b'), m) if m.contains(KeyModifiers::CONTROL) => Key::CtrlB,
                // **backlog#5**：模型选择/循环 + 思考档位循环（pi `app.model.*`/`app.thinking.cycle`）。
                // `ctrl+p` 与 `ctrl+shift+p` 必须先于裸键臂判定（带 SHIFT 先判）。
                (KeyCode::Char('l'), m) if m.contains(KeyModifiers::CONTROL) => Key::CtrlL,
                (KeyCode::Char('p'), m)
                    if m.contains(KeyModifiers::CONTROL) && m.contains(KeyModifiers::SHIFT) =>
                {
                    Key::CtrlShiftP
                }
                (KeyCode::Char('p'), m) if m.contains(KeyModifiers::CONTROL) => Key::CtrlP,
                // **backlog#5**：`shift+tab`——必须在裸 `Tab` 臂**之前**（旧实现
                // `(KeyCode::Tab, _) => Key::Tab` 会把 shift+tab 当补全键吞掉）。
                (KeyCode::BackTab, _) => Key::ShiftTab,
                // **backlog#6**：提问跳转（pi `tui.altScreen.previousPrompt/nextPrompt`）。
                // 带 SHIFT 的臂先判（`ctrl+shift+up` 不得落进 `ctrl+up`）。
                (KeyCode::Up, m)
                    if m.contains(KeyModifiers::CONTROL) && m.contains(KeyModifiers::SHIFT) =>
                {
                    Key::CtrlShiftUp
                }
                (KeyCode::Down, m)
                    if m.contains(KeyModifiers::CONTROL) && m.contains(KeyModifiers::SHIFT) =>
                {
                    Key::CtrlShiftDown
                }
                (KeyCode::Up, m) if m.contains(KeyModifiers::CONTROL) => Key::CtrlUp,
                (KeyCode::Down, m) if m.contains(KeyModifiers::CONTROL) => Key::CtrlDown,
                (KeyCode::Char('j'), m) if m.contains(KeyModifiers::CONTROL) => Key::CtrlJ,
                (KeyCode::Char('a'), m) if m.contains(KeyModifiers::CONTROL) => Key::Home,
                (KeyCode::Char('e'), m) if m.contains(KeyModifiers::CONTROL) => Key::End,
                (KeyCode::Left, _) => Key::Left,
                (KeyCode::Right, _) => Key::Right,
                (KeyCode::Up, _) => Key::Up,
                (KeyCode::Down, _) => Key::Down,
                (KeyCode::Home, m) if m.contains(KeyModifiers::CONTROL) => Key::CtrlHome,
                (KeyCode::End, m) if m.contains(KeyModifiers::CONTROL) => Key::CtrlEnd,
                (KeyCode::PageUp, _) => Key::PageUp,
                (KeyCode::PageDown, _) => Key::PageDown,
                (KeyCode::Home, _) => Key::Home,
                (KeyCode::End, _) => Key::End,
                (KeyCode::Char(c), m) if !m.contains(KeyModifiers::CONTROL) => Key::Char(*c),
                _ => Key::Other,
            }]
        }
        Event::Resize(_, _) => vec![Key::Resize],
        Event::Mouse(me) => vec![match me.kind {
            MouseEventKind::ScrollUp => Key::Wheel(-1, me.modifiers.contains(KeyModifiers::ALT)),
            MouseEventKind::ScrollDown => Key::Wheel(1, me.modifiers.contains(KeyModifiers::ALT)),
            MouseEventKind::Down(crossterm::event::MouseButton::Left) => {
                Key::MouseDown(me.column as usize, me.row as usize)
            }
            MouseEventKind::Up(crossterm::event::MouseButton::Left) => {
                Key::MouseUp(me.column as usize, me.row as usize)
            }
            MouseEventKind::Drag(crossterm::event::MouseButton::Left) => {
                Key::MouseDrag(me.column as usize, me.row as usize)
            }
            // #142 DOC-2：指针移动（无按键）——滚动条 hover（pi `updateScrollbarHover`）。
            // 原先落到 `_ => Key::Other` 被丢弃 ⇒ 开着 `?1003h` 却永远没有 hover。
            MouseEventKind::Moved => Key::MouseMove(me.column as usize, me.row as usize),
            _ => Key::Other,
        }],
        // #112-P6f：bracketed paste——拆成 PasteStart → 逐字符 → PasteEnd，
        // 全部推入 channel。主线程 poll_key 逐枚取出：
        // PasteStart → 标记 pasting；逐字符 → paste_queue；PasteEnd → 结束态。
        Event::Paste(data) => {
            let mut keys = vec![Key::PasteStart];
            for c in data.chars() {
                if !c.is_control() || c == '\n' {
                    keys.push(Key::Char(c));
                }
            }
            keys.push(Key::PasteEnd);
            keys
        }
        _ => vec![],
    }
}

/// 起始：`Alt+]`（crossterm 把 `ESC ]` 解析成 Alt+']'）。
/// 终止：Alt+'\'（ST）或 Ctrl+G（BEL）或预算耗尽。
fn osc_swallow_step(
    swallowing: bool,
    left: u32,
    code: KeyCode,
    mods: KeyModifiers,
) -> (bool, u32, bool) {
    if swallowing {
        let left = left.saturating_sub(1);
        let st = code == KeyCode::Char('\\') && mods.contains(KeyModifiers::ALT);
        let bel = code == KeyCode::Char('g') && mods.contains(KeyModifiers::CONTROL);
        let done = st || bel || left == 0;
        (!done, left, true)
    } else if code == KeyCode::Char(']') && mods.contains(KeyModifiers::ALT) {
        (true, 4096, true)
    } else {
        (false, left, false)
    }
}

/// 临时置 stdin 非阻塞（#112-P6f）：rustix 安全封装（workspace `unsafe_code =
/// "forbid"` ⇒ 不直调 libc）。用于 OSC 应答排干——避免阻塞读挂死，也避免
/// crossterm 事件源抢先吃掉字节后再以按键形式吐回。
///
/// Windows 没有「置 fd 非阻塞」这一步（#223 M3）：那边由 `drain_osc` 的
/// `#[cfg(windows)]` 分支直接退化为不读（见该函数注释）。
#[cfg(unix)]
fn set_stdin_nonblocking(on: bool) -> std::io::Result<()> {
    rustix::io::ioctl_fionbio(std::io::stdin(), on).map_err(std::io::Error::other)
}

/// **键盘协议开关**（backlog#1：`shift+enter` 插换行）。
///
/// 背景：传统终端编码下 `shift+enter` 与 `enter` 都是 `\r`（不可区分）⇒ 只能靠终端侧键盘协议。
/// 启用 kitty 协议 `DISAMBIGUATE_ESCAPE_CODES`（`CSI > 1 u`）后终端会发 `CSI 13;2u`
/// （Enter+SHIFT）——crossterm 0.29 直接解成 `KeyCode::Enter` + SHIFT。
///
/// **只开 disambiguate**（不开事件类型 / 不把全键转义）：影响面最小——普通 `enter` 仍是 `\r`，
/// `esc` 变 `CSI 27u`（crossterm 解回 `Esc`）、`ctrl+字母` 变 `CSI {cp};5u`（解回 Char+CONTROL）。
///
/// **不查询终端能力**：crossterm 的 `supports_keyboard_enhancement()` 需要写查询串并读应答，
/// 会与输入线程抢 stdin（P0 刚根除的那类竞争）；直接推送，不被支持的终端忽略未知 CSI。
/// 逃生开关：`SOXBOT_NO_ENHANCED_KEYS=1`（某终端解码有偏差时可一键回退到旧行为）。
fn enhanced_keys_enabled() -> bool {
    std::env::var_os("SOXBOT_NO_ENHANCED_KEYS").is_none()
}

/// **#124 CLI-7 ①(a)**：TUI 渲染模式（`--tui-mode <regular|fullscreen>`）。
///
/// 缺省 = [`TuiMode::Regular`]（**零行为变化**：#112-P6a 的 inline 主屏结论继续成立）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TuiMode {
    /// **inline 主屏**（#112-P6a）：输出块经 [`Terminal::commit`] 写入主屏 ⇒
    /// 自然流入终端**原生 scrollback**（滚轮回看 / 终端搜索 / 复制历史白得）。
    #[default]
    Regular,
    /// **备用屏全屏**（显式 opt-in）：`EnterAlternateScreen` / 退屏 `LeaveAlternateScreen`。
    ///
    /// ⚠️ **能力退化**（已在 `docs/design/product/cli-surface.md` §6.3 登记）：备用屏
    /// **没有 scrollback** ⇒ 超出屏高的历史内容**滚不回去**。这正是 #112-P6a 当初
    /// 弃备用屏的理由；本模式只为「想要干净全屏」的场景提供，**不做缺省**。
    Fullscreen,
}

/// 终端会话（#112-P6a **inline 主屏**：raw mode；不用备用屏）。
///
/// 完整输出块经 [`commit`] 写入主屏——自然流入终端原生 scrollback，滚轮回看/
/// 终端搜索白得；屏上活动区（输入行+状态栏）由 [`draw`] 从屏底上起重绘。
/// Drop 兜底还原（复位色/显光标/关 raw）。
/// 主线程写出口（**#166-render-thread 不变量**）。
///
/// - [`Sink::Direct`]：直写 stdout——只用于**渲染线程已停**的路径
///   （`enter_mode` 初始化、`leave`、`leave_dump`）与 `write_raw` 兜底。
/// - [`Sink::Ops`]：把序列攒进内存缓冲——[`Terminal::draw`] / [`Terminal::commit`] /
///   [`Terminal::on_resize`] 经此产出**自带行定位/清行**的完整序列，再由
///   [`Terminal::emit`] 整体交给渲染线程写出。
///
/// 判据：主线程与渲染线程**不得同时**持有 stdout（两个 `BufWriter<Stdout>` 并存会
/// 交错撕屏）。#166-render-thread 之后 `draw` 仍直写 `self.out`，与该不变量冲突，
/// 于是在 #166-block 被整支删掉；本类型把"主线程产出、渲染线程写出"补回来。
enum Sink {
    Direct(BufWriter<Stdout>),
    Ops(Vec<u8>),
}

impl std::io::Write for Sink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Sink::Direct(w) => w.write(buf),
            Sink::Ops(v) => v.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Sink::Direct(w) => w.flush(),
            // 缓冲态无下游可 flush：`emit` 统一交付；保持既有 `self.out.flush()?` 语义。
            Sink::Ops(_) => Ok(()),
        }
    }
}

pub struct Terminal {
    /// 主线程写出口（[`Sink`]）：**直写**只用于渲染线程已停的路径
    /// （`enter_mode` 初始化 / `leave` / `leave_dump`）；regular 模式的绘制与落盘
    /// 经 [`Sink::Ops`] 缓冲后整体交给渲染线程（**#166-render-thread 不变量**：
    /// stdout 同一时刻只能有一个写者）。
    out: Sink,
    /// 上一活动区帧（无变化不重绘，消除高频闪烁；#94）。
    last_frame: Option<String>,
    /// 上次活动区行数（含尾部空行清残影范围）。
    last_rows: u16,
    /// 活动区首行的**屏幕行**（#112-P6i 内容跟随模型）：活动区不再恒钉屏底，
    /// 而是紧跟在「已提交内容末尾」之下——commit 写块后活动区随之下移，
    /// 空间不足时才滚动。这样块内容不会被下帧活动区重绘覆盖。
    content_row: u16,
    /// 屏高缓存（resize 由 draw 的 size 重算兜底）。
    height: u16,
    /// **#124 CLI-7 ①(a)**：本次会话的渲染模式（决定 `enter`/`leave` 是否进出备用屏）。
    mode: TuiMode,
    /// **#142 DOC-1**：上一帧**自绘文档**屏（差分基准；仅全屏模式用）。
    last_doc_frame: Option<Vec<String>>,
    /// **#142 DOC-1**：备用屏是否已退出（[`Self::leave_dump`] 已退屏 ⇒ `leave` 不重复退）。
    alt_down: bool,
    /// #142 DOC-2：已开启的鼠标上报序列（`None` = 未开；regular 恒 `None`）。
    mouse: Option<&'static str>,
    /// #149 P4a：上次 draw 算出的硬件光标屏位（供 `repaint_active` 重画后复位光标）。
    last_cursor: Option<(u16, u16)>,
    /// #112-P6f：bracketed paste 缓冲——`Event::Paste` 内容拆成逐字符队列，
    /// `poll_key` 先从队列取 `Key::Char`，队首/尾分别发 `PasteStart`/`PasteEnd`。
    paste_queue: std::collections::VecDeque<char>,
    /// paste 队列正在输出（已发 `PasteStart`，未发 `PasteEnd`）。
    pasting: bool,
    /// **输入线程解耦**（根治会话变长后输入丢失）：专用线程持续
    /// `crossterm::event::read()`，把解析后的 `Key` 推入 `key_rx` channel。
    /// 主线程从 channel 读，draw 期间按键安全缓存在 channel 里不丢失。
    key_rx: std::sync::mpsc::Receiver<Key>,
    /// 输入线程句柄（`leave` 时发送停止信号并 join）。
    input_thread: Option<std::thread::JoinHandle<()>>,
    /// 输入线程停止信号（`true` ⇒ 线程退出 read 循环）。
    input_stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// **启动 OSC 查询门**：主线程做终端配色查询期间置 true，输入线程睡在
    /// 循环顶不 poll——独占 stdin 给 drain_osc，消除启动竞争（见 enter_mode 注释）。
    input_paused: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// **#166-render-thread 渲染线程解耦**：渲染独立线程，主线程只标记 dirty。
    /// 渲染线程从 `render_buf` 取最新帧写终端——主线程 poll_key 永不因渲染阻塞。
    render_buf: std::sync::Arc<std::sync::Mutex<RenderPayload>>,
    /// 渲染线程句柄（`leave` 时停止并 join）。
    render_thread: Option<std::thread::JoinHandle<()>>,
    /// 渲染线程停止信号。
    render_stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// **#166-render-thread**：渲染线程的一次载荷（主线程 → 渲染线程）。
#[derive(Clone, Default)]
struct RenderPayload {
    /// 屏幕行（文档窗口 + 活动区帧）。
    ///
    /// `None` = 本次载荷**不含屏幕帧**：regular 模式的 raw 序列自带行定位/清行，
    /// 不能再过 `paint_frame` 的整屏行差分（否则会按"旧全屏帧"把 regular 的内容抹掉）。
    screen_lines: Option<Vec<String>>,
    /// 光标位置（0 基 `(col, row)`；`None` = 不变）。
    cursor: Option<(usize, usize)>,
    /// 有新载荷待渲染（主线程设 true，渲染线程取后清 false）。
    dirty: bool,
    /// **#166-render-thread**：原始序列直写（OSC 52 剪贴板等）——渲染线程写完再绘帧。
    raw_writes: Vec<String>,
    /// **#166-on_resize-fix**：强制渲染线程全量重绘（清其 `last_frame` 差分基准）。
    /// `on_resize()` 清物理屏幕后，渲染线程缓存的 `last_frame` 仍残留旧帧——
    /// 若新帧的边框/状态栏行恰好与旧帧相同，差分早退跳过写，屏上这些行就空了
    /// （`/new` / `/fork` / `/clone` 后边框消失的根因）。
    force_full: bool,
    /// **D-56**：硬件光标**覆盖**位置（`Some` ⇒ 优先于从活动区帧推导的光标）。
    /// 用途：搜索框内光标——备用屏搜索时硬件光标要落到搜索框的查询末尾。
    /// 一次性语义：`mem::take` 后自然回到 `None`，调用方每帧按需重设。
    cursor_hint: Option<(usize, usize)>,
}

impl Terminal {
    /// 进入**缺省模式**会话（`TuiMode::Regular`，#112-P6a：弃备用屏，换原生 scrollback）。
    pub fn enter() -> std::io::Result<Self> {
        Self::enter_mode(TuiMode::Regular)
    }

    /// 进入指定模式会话（`--tui-mode`）。
    ///
    /// `Regular` = 清屏进主屏（现有行为，逐字节不变）；`Fullscreen` = 进备用屏
    /// （初始即空白 ⇒ 不必 `Clear`）。光标保持**可见**——IME 候选窗锚定硬件光标
    /// （P6b 再精确定位到插入位；本波先钉活动区底行）。
    pub fn enter_mode(mode: TuiMode) -> std::io::Result<Self> {
        Self::enter_mode_with(mode, None)
    }

    /// #177 T2：带键位覆盖表的进入（键位自定义入口；`None` = 纯默认表）。
    pub fn enter_mode_with(
        mode: TuiMode,
        keymap: Option<std::sync::Arc<crate::keymap::Keymap>>,
    ) -> std::io::Result<Self> {
        let mut out = Sink::Direct(BufWriter::new(std::io::stdout()));
        enable_raw_mode()?;
        // #142 DOC-2：鼠标上报只在全屏开（regular 保持零行为变化）。
        let mut mouse: Option<&'static str> = None;
        match mode {
            TuiMode::Regular => {
                out.execute(crossterm::terminal::Clear(ClearType::All))?;
            }
            TuiMode::Fullscreen => {
                // #142 DOC-1：进屏同时**禁自动换行**（自绘模型下行宽由我们保证）+ 清屏归位。
                // #142 DOC-2：一并开鼠标上报（滚轮）；分流照 pi（多路复用层去掉 any-motion）。
                let term = std::env::var("TERM").unwrap_or_default();
                mouse = Some(crate::screen::mouse_tracking_sequence(
                    &term,
                    std::env::var_os("TMUX").is_some(),
                    std::env::var_os("ZELLIJ").is_some(),
                    std::env::var_os("STY").is_some(),
                ));
                crate::screen::enter_alt_screen(&mut out, mouse)?;
            }
        }
        out.execute(crossterm::cursor::MoveTo(0, 0))?;
        // #112-P6f：启用 bracketed paste——终端把粘贴内容包在 `ESC[200~ ... ESC[201~` 中，
        // crossterm 解析为 `Event::Paste(String)`，`poll_key` 拆成逐字符队列 + PasteStart/End 标记。
        // 未启用时粘贴被终端拆成逐字符 Key::Char，`/` 或 `@` 触发补全菜单弹出。
        // crossterm 默认特性含 `bracketed-paste`，此处直接用。
        {
            use crossterm::ExecutableCommand as _;
            let _ = out.execute(crossterm::event::EnableBracketedPaste);
            // backlog#1：启用键盘协议 disambiguate（让 `shift+enter` 可区分）；见 `enhanced_keys_enabled`。
            if enhanced_keys_enabled() {
                let _ = out.execute(crossterm::event::PushKeyboardEnhancementFlags(
                    crossterm::event::KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES,
                ));
            }
        };
        let (_, h) = crossterm::terminal::size().unwrap_or((80, 24));
        // 初始无内容：活动区（6 行状态区）钉屏底。
        let content_row = h.saturating_sub(6);
        // **输入线程解耦**：spawn 专用线程持续读 crossterm 事件，推入 channel。
        // 主线程不再调 `crossterm::event::poll/read`——draw/commit/事件排空期间
        // 按键安全缓存在 channel 里，根治「会话变长后 draw 变慢 → 按键丢失」。
        let (key_tx, key_rx) = std::sync::mpsc::channel::<Key>();
        let input_stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_clone = std::sync::Arc::clone(&input_stop);
        // **启动 OSC 查询门**：主线程做终端配色查询（`send_color_query` + `drain_osc`
        // 直读 stdin）期间必须独占 stdin——否则 crossterm 抢到应答头几字节吐回
        // `Alt+']'` 按键、武装吞咽状态机后，剩余字节又被 drain_osc 抢走丢弃，
        // 吞咽状态机永远等不到 ST/BEL 终止符 ⇒ 之后所有按键被吞（「有的目录
        // 启动无法输入」根因，#166 输入线程解耦引入的启动竞争）。门协议：
        // paused=true 时输入线程睡在循环顶不 poll；主线程 pause 后睡 60ms
        //（> poll 上限 50ms，保证线程已停在门口）再独占读写，resume 放行。
        let input_paused = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let paused_clone = std::sync::Arc::clone(&input_paused);
        let input_thread = std::thread::Builder::new()
            .name("soxbot-input".to_string())
            .spawn(move || {
                let mut swallowing_osc = false;
                let mut osc_swallow_left: u32 = 0;
                while !stop_clone.load(std::sync::atomic::Ordering::Relaxed) {
                    // OSC 查询门：主线程独占 stdin 期间不 poll、不 read——
                    // kqueue 边沿触发与 O_NONBLOCK 切换都只归主线程。
                    if paused_clone.load(std::sync::atomic::Ordering::Relaxed) {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                        continue;
                    }
                    // poll 阻塞最多 50ms——短到无感、长到不忙等。
                    // 线程退出靠 stop 信号——poll 超时后检查信号再循环。
                    match crossterm::event::poll(std::time::Duration::from_millis(50)) {
                        Ok(true) => {}
                        _ => continue,
                    }
                    // 一次性排干就绪事件（减少 poll→read 的往返开销）。
                    // #166：内层 read() 无超时，若 stdin 是不完整事件（OSC 应答
                    // 残留、半截 paste、Sixel 流）会永久阻塞 → leave() 的 join 死锁。
                    //
                    // #166-fix2（输入卡顿）：第一读直接 read（外层 poll 已确认就绪，
                    // 不会有死锁风险）；后续排干用 poll(ZERO) 非阻塞检查——有就立即读，
                    // 无就 break。避免每次按键都等 50ms（快打 3-4 键累计 150-200ms 延迟）。
                    // 死锁兜底仍由 leave() 的 join_timeout(200ms) 兜。
                    let mut first = true;
                    loop {
                        if !first {
                            match crossterm::event::poll(Duration::ZERO) {
                                Ok(true) => {}
                                _ => break,
                            }
                        }
                        first = false;
                        let ev = match crossterm::event::read() {
                            Ok(ev) => ev,
                            Err(_) => break,
                        };
                        // OSC 应答过滤（终端配色查询回吐被 crossterm 解析成 Alt+']' + 逐字符）。
                        if let Event::Key(KeyEvent {
                            code,
                            modifiers,
                            kind: KeyEventKind::Press,
                            ..
                        }) = &ev
                        {
                            let (sw, left, drop) = osc_swallow_step(
                                swallowing_osc,
                                osc_swallow_left,
                                *code,
                                *modifiers,
                            );
                            swallowing_osc = sw;
                            osc_swallow_left = left;
                            if drop {
                                continue;
                            }
                        }
                        let keys = translate_event_with(&ev, keymap.as_deref());
                        for k in keys {
                            if key_tx.send(k).is_err() {
                                return; // 主线程走了（channel 断）⇒ 线程退出。
                            }
                        }
                    }
                }
            })
            .expect("spawn input thread");
        // **#166-render-thread**：渲染线程——独立写终端，主线程只标记 dirty。
        // 主线程 poll_key 永不因 paint_frame 阻塞 → 输入零延迟（根因修复）。
        // 渲染线程拥有 `out: BufWriter<Stdout>` 的独占写权——主线程不再直接写 stdout
        // （退出路径 leave/leave_dump 除外，退出时渲染线程已停）。
        let render_buf = std::sync::Arc::new(std::sync::Mutex::new(RenderPayload::default()));
        let render_stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let rb_clone = std::sync::Arc::clone(&render_buf);
        let rs_clone = std::sync::Arc::clone(&render_stop);
        let mut render_out = std::io::BufWriter::new(std::io::stdout());
        let render_thread = std::thread::Builder::new()
            .name("soxbot-render".to_string())
            .spawn(move || {
                let mut last_frame: Option<Vec<String>> = None;
                while !rs_clone.load(std::sync::atomic::Ordering::Relaxed) {
                    let payload = {
                        let mut buf = rb_clone.lock().expect("render lock");
                        if !buf.dirty {
                            drop(buf);
                            std::thread::sleep(std::time::Duration::from_millis(2));
                            continue;
                        }
                        buf.dirty = false;
                        std::mem::take(&mut *buf)
                    };
                    // 先写原始序列（OSC 52 剪贴板等）——写完再绘帧，同一 stdout 不竞争。
                    for seq in &payload.raw_writes {
                        let _ = render_out.write_all(seq.as_bytes());
                        let _ = render_out.flush();
                    }
                    // #166-on_resize-fix：force_full 时清差分基准——`on_resize` 已清物理屏，
                    // 但渲染线程的 last_frame 仍缓存旧帧 ⇒ 差分会跳过与旧帧相同的行
                    // （边框/状态栏恰好相同 ⇒ 屏上空行）。
                    if payload.force_full {
                        last_frame = None;
                    }
                    // 写终端（同步输出 + 差分）——只写变化行。
                    // `screen_lines == None` ⇒ regular 载荷：raw 序列已自带定位/清行，
                    // 过 `paint_frame` 会按旧全屏帧差分把内容抹掉 ⇒ 只复位差分基准。
                    match payload.screen_lines {
                        Some(lines) => {
                            let _ = crate::screen::paint_frame(
                                &mut render_out,
                                last_frame.as_deref(),
                                &lines,
                                payload.cursor,
                            );
                            last_frame = Some(lines);
                        }
                        None => last_frame = None,
                    }
                }
            })
            .expect("spawn render thread");
        Ok(Self {
            out,
            last_frame: None,
            last_rows: 0,
            height: h,
            content_row,
            mode,
            last_doc_frame: None,
            alt_down: false,
            mouse,
            last_cursor: None,
            paste_queue: std::collections::VecDeque::new(),
            pasting: false,
            key_rx,
            input_thread: Some(input_thread),
            input_stop,
            input_paused,
            render_buf,
            render_thread: Some(render_thread),
            render_stop,
        })
    }

    /// **#142 DOC-1**：本会话是否全屏自绘模式。
    #[must_use]
    pub fn is_fullscreen(&self) -> bool {
        self.mode == TuiMode::Fullscreen
    }

    /// **#142 DOC-1**：整屏自绘一帧（全屏模式；regular 走 [`Self::commit`]/[`Self::draw`]）。
    ///
    /// `doc_lines` = 文档渲染行（已含宽度换行、已剥标记）；活动区帧由 `ctx` 现构。
    /// 布局：**文档窗口在上、活动区钉在屏底**（文档不足一屏时上方补空行 ⇒ 活动区
    /// 位置稳定，不随内容多少上下跳）。宽度换行由文档层负责（进屏已禁自动换行）。
    /// **#166-perf**：`frame` = 调用方已构好的活动区帧（避免本函数再构一次 build_frame）。
    pub fn paint_document(
        &mut self,
        doc_lines: &[String],
        ctx: &render::FrameCtx,
        frame: &str,
    ) -> std::io::Result<()> {
        if !self.is_fullscreen() {
            return Ok(());
        }
        let (_, h) = crossterm::terminal::size().unwrap_or((80, 24));
        self.height = h;
        let frame_lines: Vec<&str> = frame.split("\r\n").collect();
        let avail = (h as usize).saturating_sub(frame_lines.len());
        // 文档窗口贴活动区之上：只取尾部 avail 行，不足则上方补空行。
        let start = doc_lines.len().saturating_sub(avail);
        let shown = &doc_lines[start..];
        let mut screen_lines: Vec<String> = Vec::with_capacity(h as usize);
        for _ in shown.len()..avail {
            screen_lines.push(String::new());
        }
        screen_lines.extend(shown.iter().cloned());
        // #149 P4a：硬件光标定位到输入行光标列（经 frame_input_cursor 从 ctx.cursor_pos
        // + 帧反查；无可见标记 ^）。帧行原样入屏。
        let frame_start = screen_lines.len();
        let cursor = render::frame_input_cursor(ctx, frame)
            .map(|(col, i)| (col as usize, frame_start + i as usize));
        for l in frame_lines.iter() {
            screen_lines.push((*l).to_string());
        }
        // **D-56**：搜索框光标覆盖优先（搜索时硬件光标要落在框内查询末尾）。
        let hint = self.render_buf.lock().expect("render lock").cursor_hint;
        let cursor = hint.or(cursor);
        // **#166-render-thread**：不直接写终端——把载荷推入共享缓冲区，渲染线程异步写。
        // 主线程从这里返回是即时的（lock + clone，不阻塞）→ poll_key 永不等渲染。
        {
            let mut buf = self.render_buf.lock().expect("render lock");
            buf.screen_lines = Some(screen_lines);
            buf.cursor = cursor;
            buf.dirty = true;
        }
        Ok(())
    }

    /// **#142 DOC-1**：全屏退出——退备用屏后把 transcript **dump 回主屏**
    /// （pi `preserveScreen:false` 同款：终端原生搜索/复制/回看照常可用），
    /// 末尾一行 `notice`（截断提示；`lines` 未超限则不打印）。
    ///
    /// 幂等：已退屏则只补 dump（不重复退屏）。regular 模式 → no-op（历史本就在 scrollback）。
    pub fn leave_dump(
        &mut self,
        lines: &[String],
        max_rows: usize,
        notice: Option<&str>,
    ) -> std::io::Result<()> {
        if !self.is_fullscreen() {
            return Ok(());
        }
        // **#166-render-thread**：先停渲染线程——它持有 stdout 写权，停后才能安全写。
        self.stop_render();
        if !self.alt_down {
            crate::screen::exit_alt_screen(&mut self.out, self.mouse.is_some())?;
            self.alt_down = true;
        }
        crate::screen::dump_transcript(&mut self.out, lines, max_rows, notice)?;
        Ok(())
    }

    /// 提交一块完整输出到主屏（进原生 scrollback）：旧活动区抹净 → 写块 → 活动区重画。
    /// `block` 行以 \n 分隔（尾 \n 可带）；行尾统一补 \r（raw mode 无 ONLCR，#94）。
    /// 活动区重画（快速路径：无新块时恢复被滚走的活动区）。
    /// **主线程产出 → 渲染线程写出**（[`Sink::Ops`]）：闭包内的所有 `self.out` 写入
    /// 落进内存缓冲，返回后由 [`Self::emit`] 整体交给渲染线程。
    ///
    /// 不把 writer 参数化到 `draw`/`commit`/`erase_active`/`repaint_active` 每一处，
    /// 是因为这些函数写入点很密，逐点换 writer 容易漏改；换写出通道只改这一层。
    fn with_ops<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> std::io::Result<T>,
    ) -> std::io::Result<T> {
        let mut sink = Sink::Ops(Vec::new());
        std::mem::swap(&mut self.out, &mut sink);
        let r = f(self);
        std::mem::swap(&mut self.out, &mut sink);
        if let Sink::Ops(ops) = sink {
            self.emit(&ops)?;
        }
        r
    }

    /// 把主线程产出的一段完整序列交给渲染线程写出（**主线程唯一出口**，见 [`Sink`]）。
    fn emit(&self, ops: &[u8]) -> std::io::Result<()> {
        if ops.is_empty() {
            return Ok(());
        }
        let mut buf = self.render_buf.lock().expect("render lock");
        buf.raw_writes
            .push(String::from_utf8_lossy(ops).into_owned());
        buf.dirty = true;
        Ok(())
    }

    pub fn repaint_active(&mut self) -> std::io::Result<()> {
        if let Some(frame) = self.last_frame.take() {
            self.paint_active_at(&frame, self.content_row, self.last_cursor)?;
        }
        Ok(())
    }

    /// 活动区首行的屏幕行（#112-P6i：内容跟随模型，非恒钉屏底）。
    /// 生产路径 `commit`/`draw` 直接读 `content_row`（同一语义的单点真源）；
    /// 本方法保留为语义锚点，供测试断言「活动区起点 = 内容末尾」不变式。
    #[cfg(test)]
    fn active_top(&self) -> u16 {
        self.content_row
    }

    /// 抹净旧活动区：`last_rows` 行，自 [`Self::active_top`] 起。
    fn erase_active(&mut self) -> std::io::Result<()> {
        if self.last_rows == 0 {
            return Ok(());
        }
        let bottom = self.height.saturating_sub(1);
        for i in 0..self.last_rows {
            let r = self.content_row.saturating_add(i);
            if r > bottom {
                break;
            }
            queue!(
                self.out,
                crossterm::cursor::MoveTo(0, r),
                crossterm::terminal::Clear(ClearType::CurrentLine)
            )?;
        }
        Ok(())
    }

    /// 在屏幕行 `start` 起画活动区帧 `n` 行：硬件光标定位到输入行光标列
    /// （组帧层在插入位埋 [`MARKER`]；IME 候选窗锚定硬件光标，#112-P6b）。
    /// 行尾**不带 \r\n**（避免写越屏底触发滚动），行定位全靠 MoveTo，
    /// 每行先 Clear 再写（短行覆盖长行的右端残影兜底）。
    fn paint_active_at(
        &mut self,
        frame: &str,
        start: u16,
        cursor: Option<(u16, u16)>,
    ) -> std::io::Result<()> {
        let lines: Vec<&str> = frame.split("\r\n").collect();
        let bottom = self.height.saturating_sub(1);
        for (i, l) in lines.iter().enumerate() {
            let row = start.saturating_add(i as u16);
            if row > bottom {
                break;
            }
            queue!(
                self.out,
                crossterm::cursor::MoveTo(0, row),
                crossterm::terminal::Clear(ClearType::CurrentLine),
                crossterm::style::Print(*l)
            )?;
        }
        // #149 P4a：硬件光标定位到调用方给的屏位（draw 从 ctx+帧算；repaint_active
        // 复用上次 draw 的 last_cursor）；越屏底则回退屏底。
        match cursor {
            Some((col, row)) if row <= bottom => {
                queue!(self.out, crossterm::cursor::MoveTo(col, row))?
            }
            _ => queue!(self.out, crossterm::cursor::MoveTo(0, bottom))?,
        }
        Ok(())
    }

    /// 画一帧：组帧逻辑在 render::build_frame（纯逻辑可测）；本函数只做 IO 落屏。
    /// 终端尺寸（width, height）。
    pub fn size(&self) -> (usize, usize) {
        crossterm::terminal::size()
            .map(|(w, h)| (w as usize, h as usize))
            .unwrap_or((80, 24))
    }

    /// **#142 DOC-4**：写一段**原始序列**到终端（当前用途：OSC 52 剪贴板）。
    /// #149 P4a / #166-render-thread：OSC 52 剪贴板——通过渲染线程写出（不与渲染竞争 stdout）。
    pub fn write_clipboard(&mut self, seq: &str) -> std::io::Result<bool> {
        let mut buf = self.render_buf.lock().expect("render lock");
        buf.raw_writes.push(seq.to_string());
        buf.dirty = true;
        Ok(true)
    }

    ///
    /// 直接走 `self.out`（与绘制同一条流）⇒ 与同步输出/差分绘制不打架；写完 flush。
    pub fn write_raw(&mut self, seq: &str) -> std::io::Result<()> {
        self.out.write_all(seq.as_bytes())?;
        self.out.flush()
    }

    /// resize 重同步（#149 渲染修复）：终端重排 scrollback 后活动区绝对行号失真，
    /// 而 `draw` 的差分早退（`last_frame` 不变 ⇒ 不重绘）会把重排后的乱版定死。
    /// 这里清整个可视区（`CSI 2J` 不影响原生 scrollback，已提交历史不丢）、刷新屏高、
    /// `content_row` 归零、失效 `last_frame`/`last_rows`/`last_doc_frame`，让下一轮
    /// `draw`/`paint_document` 全量重画。regular 模式下调用方再从 `sb` 重放最后一屏
    /// 已提交内容补满可视区（fullscreen 自管文档、`paint_document` 全量重画，无需重放）。
    pub fn on_resize(&mut self) -> std::io::Result<()> {
        self.with_ops(|s| s.on_resize_inner())
    }

    fn on_resize_inner(&mut self) -> std::io::Result<()> {
        let (_, h) = crossterm::terminal::size().unwrap_or((80, 24));
        self.height = h;
        queue!(self.out, crossterm::terminal::Clear(ClearType::All))?;
        self.content_row = 0;
        self.last_frame = None;
        self.last_rows = 0;
        self.last_doc_frame = None;
        self.out.flush()?;
        // #166-on_resize-fix：通知渲染线程清其差分基准（last_frame）。
        // 渲染线程有自己的 last_frame 缓存——on_resize 只清 backend 侧的 last_frame/last_doc_frame
        // 不够，渲染线程的缓存仍残留旧帧 ⇒ 下一帧 paint_document 的边框/状态栏行若与旧帧
        // 相同，差分早退跳过写，屏上就空了（/new /fork /clone 后边框消失的根因）。
        {
            let mut buf = self.render_buf.lock().expect("render lock");
            buf.force_full = true;
            buf.dirty = true;
        }
        Ok(())
    }

    /// 画活动区帧（#112-P6a/P6i）：组帧（纯逻辑）→ 差异检测 → 从
    /// [`Self::content_row`]（内容末尾）起重绘；空间不足时滚动腾位。
    /// 无变化不重绘（#94）；#166：行级差分——帧变了但只有部分行变化时，
    /// 只更新变化的行（旧路径全量 erase+repaint，终端 IO 量 = 全屏 × 行宽）。
    pub fn draw(&mut self, ctx: &render::FrameCtx) -> std::io::Result<()> {
        self.with_ops(|s| s.draw_inner(ctx))
    }

    fn draw_inner(&mut self, ctx: &render::FrameCtx) -> std::io::Result<()> {
        let (_, h) = crossterm::terminal::size().unwrap_or((80, 24));
        self.height = h;
        let frame = render::build_frame(ctx);
        // #161：去掉双重 clone——用引用比较，帧不变时零 clone。
        let new_cursor = render::frame_input_cursor(ctx, &frame);
        if self.last_frame.as_deref() == Some(frame.as_str()) {
            // 帧不变但光标可能变了 ⇒ 只移光标（IME 场景的关键修复）。
            if new_cursor != self.last_cursor {
                let bottom = self.height.saturating_sub(1);
                let start = self.content_row;
                if let Some((col, row_in_frame)) = new_cursor {
                    let screen_row = start.saturating_add(row_in_frame);
                    if screen_row <= bottom {
                        queue!(self.out, crossterm::cursor::MoveTo(col, screen_row))?;
                        self.out.flush()?;
                        self.last_cursor = Some((col, screen_row));
                    }
                }
            }
            return Ok(()); // 帧无变化不重绘
        }
        let new_lines: Vec<&str> = frame.split("\r\n").collect();
        let rows = new_lines.len() as u16;
        // #166：行级差分——行数相同 + 有旧帧 ⇒ 只更新变化的行（不 erase 全活动区）。
        // 用户打一个字时，帧只有输入行变化 ⇒ 只写 1 行（旧路径清全屏 + 重画全帧）。
        // 行数不同（resize / 内容区高度变化）⇒ 回退全量重绘（安全兜底）。
        let old_lines: Option<Vec<&str>> =
            self.last_frame.as_ref().map(|f| f.split("\r\n").collect());
        let same_row_count = old_lines
            .as_ref()
            .is_some_and(|o| o.len() == new_lines.len());

        let bottom = self.height.saturating_sub(1);
        let mut start = self.content_row;

        self.out
            .queue(crossterm::terminal::BeginSynchronizedUpdate)?;

        if same_row_count {
            // 行数不变 ⇒ 逐行差分。先处理滚动（行数没变但 content_row 可能需要调整）。
            let need = start as u32 + rows as u32;
            if need > self.height as u32 {
                let scroll = (need - self.height as u32) as u16;
                queue!(
                    self.out,
                    crossterm::cursor::MoveTo(0, self.height.saturating_sub(1)),
                    crossterm::style::Print("\r\n".repeat(scroll as usize))
                )?;
                start = start.saturating_sub(scroll);
            }
            // 逐行比较：只更新变化的行。
            let old = old_lines.expect("same_row_count 保证旧帧存在");
            for (i, &new_line) in new_lines.iter().enumerate() {
                let old_line = old[i];
                if new_line == old_line {
                    continue; // 行不变跳过
                }
                let row = start.saturating_add(i as u16);
                if row > bottom {
                    break;
                }
                queue!(
                    self.out,
                    crossterm::cursor::MoveTo(0, row),
                    crossterm::terminal::Clear(ClearType::CurrentLine),
                    crossterm::style::Print(new_line)
                )?;
            }
        } else {
            // 行数不同 ⇒ 全量重绘（旧路径）。
            // 清旧活动区（按当前坐标，滚动前完成）。
            self.erase_active()?;
            // 空间不足 ⇒ 滚动腾位（把屏顶内容推入 scrollback），随后所有行上移。
            let need = start as u32 + rows as u32;
            if need > self.height as u32 {
                let scroll = (need - self.height as u32) as u16;
                queue!(
                    self.out,
                    crossterm::cursor::MoveTo(0, self.height.saturating_sub(1)),
                    crossterm::style::Print("\r\n".repeat(scroll as usize))
                )?;
                start = start.saturating_sub(scroll);
            }
            // 全量画帧。
            for (i, &l) in new_lines.iter().enumerate() {
                let row = start.saturating_add(i as u16);
                if row > bottom {
                    break;
                }
                queue!(
                    self.out,
                    crossterm::cursor::MoveTo(0, row),
                    crossterm::terminal::Clear(ClearType::CurrentLine),
                    crossterm::style::Print(l)
                )?;
            }
        }

        // #149 P4a：从 ctx.cursor_pos + 帧算硬件光标屏位。
        let cursor = render::frame_input_cursor(ctx, &frame).and_then(|(col, i)| {
            let row = start.saturating_add(i);
            if row <= bottom {
                Some((col, row))
            } else {
                None
            }
        });
        self.last_cursor = cursor;
        match cursor {
            Some((col, row)) if row <= bottom => {
                queue!(self.out, crossterm::cursor::MoveTo(col, row))?
            }
            _ => queue!(self.out, crossterm::cursor::MoveTo(0, bottom))?,
        }
        self.out.queue(crossterm::terminal::EndSynchronizedUpdate)?;
        self.out.flush()?;
        self.last_frame = Some(frame);
        self.last_rows = rows;
        self.content_row = start;
        Ok(())
    }

    /// 提交一块完整输出（进终端原生 scrollback，#112-P6i 内容跟随）：
    /// 抹旧活动区 → 自活动区首行起逐行写块（每行带换行，光标落到块下方）→
    /// 活动区起点随之下移（越底则 clamp）。下一帧 draw 在块**之下**重画活动区，
    /// 因此块内容不会被覆盖。
    pub fn commit(&mut self, block: &str) -> std::io::Result<()> {
        self.with_ops(|s| s.commit_inner(block))
    }

    fn commit_inner(&mut self, block: &str) -> std::io::Result<()> {
        self.erase_active()?;
        let mut ls: Vec<&str> = block.split('\n').collect();
        if ls.last() == Some(&"") {
            ls.pop(); // 尾空段不占行
        }
        if ls.is_empty() {
            self.last_frame = None;
            self.last_rows = 0;
            return self.repaint_active();
        }
        let bottom = self.height.saturating_sub(1);
        let k = ls.len() as u16;
        let top = self.content_row.min(bottom);
        queue!(self.out, crossterm::cursor::MoveTo(0, top))?;
        // 每行（含末行）带换行：光标落到块下一行；写越屏底由终端自然滚动
        // （块上部随之上移进入 scrollback）。
        let mut text = String::new();
        for l in &ls {
            text.push_str(l);
            text.push_str("\r\n");
        }
        queue!(self.out, crossterm::style::Print(text))?;
        // 活动区新起点 = 块末尾下一行（滚动则 clamp 到屏底）。
        let end = self.content_row as u32 + k as u32;
        self.content_row = if end > bottom as u32 {
            bottom
        } else {
            end as u16
        };
        self.last_rows = 0;
        self.last_frame = None;
        self.repaint_active()
    }

    /// **启动 OSC 查询门（暂停输入线程）**：置位后等输入线程停在循环顶。
    ///
    /// 输入线程的 `crossterm::event::poll` 单次最多阻塞 50ms，这里睡 60ms
    /// 保证它已回到循环顶、检测到 paused ⇒ 之后 stdin 完全归主线程的
    /// `drain_osc`（O_NONBLOCK 直读）独占。配套 [`Self::resume_input`]。
    pub fn pause_input_for_osc(&mut self) {
        self.input_paused
            .store(true, std::sync::atomic::Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(60));
    }

    /// **启动 OSC 查询门（恢复输入线程）**：放行后输入线程恢复 poll stdin。
    pub fn resume_input(&mut self) {
        self.input_paused
            .store(false, std::sync::atomic::Ordering::Relaxed);
    }

    /// 非阻塞读一个键事件（#94：poll 化——主循环需同时泵运行事件通道）。
    ///
    /// 无事件 ⇒ `None`。仅按 `KeyEventKind::Press` 过滤（部分终端会补发 Release）。
    ///
    /// **输入线程解耦**：crossterm 事件由专用输入线程读取并推入 `key_rx` channel，
    /// 本方法只从 channel 取——主线程 draw/commit 期间按键安全缓存在 channel 里不丢失。
    pub fn poll_key(&mut self, timeout: Duration) -> std::io::Result<Option<Key>> {
        // #112-P6f：bracketed paste 缓冲——粘贴内容拆成逐字符队列，先取队列。
        // 会话层在 PasteStart..PasteEnd 之间批量插入字符、跳过补全菜单。
        loop {
            if let Some(c) = self.paste_queue.pop_front() {
                // 过滤控制字符（仅放行可见字符 + \n；与 apply_key 同口径）。
                if !c.is_control() || c == '\n' {
                    return Ok(Some(Key::Char(c)));
                }
                // 控制字符丢弃，继续取下一个（不阻塞）。
                continue;
            } else if self.pasting {
                self.pasting = false;
                return Ok(Some(Key::PasteEnd));
            }
            break;
        }
        // 从输入线程 channel 读——有键就立即返回，无键就阻塞最多 timeout。
        // 主线程 draw/commit 期间按键安全缓存在 channel 里不丢失（根治输入丢失）。
        match self.key_rx.recv_timeout(timeout) {
            Ok(Key::PasteStart) => {
                // 输入线程对 Paste 事件拆成了 PasteStart → 逐 Char → PasteEnd。
                // PasteStart 标记：设 pasting=true，返回 PasteStart 给会话层。
                self.pasting = true;
                Ok(Some(Key::PasteStart))
            }
            Ok(Key::PasteEnd) => {
                // paste 结束标记——直接返回 PasteEnd（pasting 在上面的队列逻辑处理）。
                self.pasting = false;
                Ok(Some(Key::PasteEnd))
            }
            Ok(Key::Char(c)) if self.pasting => {
                // paste 中间字符——入队列（会话层在 PasteStart..PasteEnd 间批量插入）。
                self.paste_queue.push_back(c);
                // 队列有内容 ⇒ 下次循环从队列取。但为了减少延迟，直接返回。
                Ok(Some(Key::Char(c)))
            }
            Ok(key) => Ok(Some(key)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                // 输入线程已退出（正常 leave 或 panic）⇒ 无更多按键。
                Ok(None)
            }
        }
    }

    /// #112-P5c：查询终端配色（OSC 10/11/4 + DA1 终止标记，pi-tui 同式查询串）。
    /// 写查询串到终端；响应经 [`Self::drain_osc`] 在主循环泵出。
    /// 超时与「终端不答」由调用方治理（system 主题落暗色保可用）。
    pub fn send_color_query(&mut self) -> std::io::Result<()> {
        const PALETTE: usize = 16;
        let mut q = String::from("\x1b]10;?\x07\x1b]11;?\x07");
        for i in 0..PALETTE {
            q.push_str(&format!("\x1b]4;{i};?\x07"));
        }
        q.push_str("\x1b[c"); // DA1：响应终点标记
        // **#166-render-thread**：通过渲染线程写出（不与渲染竞争 stdout）。
        let mut buf = self.render_buf.lock().expect("render lock");
        buf.raw_writes.push(q);
        buf.dirty = true;
        Ok(())
    }

    /// #112-P5c：非阻塞泵 stdin 原始字节 → 增量 OSC 解析器（跨 poll 累积）。
    /// 返回累计完整响应（foreground/background/palette）——未完整则 None。
    ///
    /// **Windows（#223 M3）**：Windows 控制台不走「fd 非阻塞直读」这条路（没有
    /// `ioctl(FIONBIO)` 这种通道，应答是控制台输入记录而不是字节流）。本轮退化为
    /// **不读、立即返回 `Ok(None)`**——调用方（`main.rs`）对「终端不答」已有治理
    /// （system 主题落暗色保可用），因此行为是「Windows 上用缺省暗色主题」而不是
    /// 挂死或误读。这是**显式降级**，不是静默失败。
    #[cfg(not(unix))]
    pub fn drain_osc(&mut self, acc: &mut OscAccumulator) -> std::io::Result<Option<OscColors>> {
        let _ = acc;
        Ok(None)
    }

    #[cfg(unix)]
    pub fn drain_osc(&mut self, acc: &mut OscAccumulator) -> std::io::Result<Option<OscColors>> {
        // ★ #112-P6f 关键修：stdin 在 raw 模式下**仍是阻塞**的（crossterm raw mode
        //   只改 termios 的 ICANON/ECHO，未设 O_NONBLOCK）——原实现直接
        //   `rustix::io::read` 会在终端不回答 OSC 查询时**永久挂死**。
        //   且**不得**用 `crossterm::event::poll` 探就绪：crossterm 的 mio 事件源
        //   会把字节吃进它自己的解析器，随后以 `Alt+']'` + 逐字符的形式吐回
        //   （业主实测：输入行被 `]10;rgb:…` 污染）。
        //   正解：临时把 stdin 置 O_NONBLOCK（rustix 安全封装，workspace forbid
        //   unsafe ⇒ 不直调 libc），读干后复位——读到的字节只归本解析器。
        let stdin = std::io::stdin();
        // 置非阻塞失败（非 tty 环境等）⇒ 退化为「不读」，绝不阻塞。
        let set_ok = set_stdin_nonblocking(true).is_ok();
        let mut buf = [0u8; 512];
        if set_ok {
            loop {
                match rustix::io::read(&stdin, &mut buf) {
                    Ok(0) => break,
                    Ok(n) => acc.feed(&buf[..n]),
                    // EAGAIN/EWOULDBLOCK = 暂无数据（正常轮询路径）——读干即停。
                    Err(rustix::io::Errno::AGAIN) => break,
                    Err(_) => break,
                }
            }
            let _ = set_stdin_nonblocking(false);
        }
        Ok(acc.take_if_complete())
    }

    /// **D-56**：设硬件光标提示（`Some` = 下一帧优先用此位置；见 `RenderPayload::cursor_hint`）。
    pub fn set_cursor_hint(&mut self, hint: Option<(usize, usize)>) {
        let mut buf = self.render_buf.lock().expect("render lock");
        buf.cursor_hint = hint;
        buf.dirty = true;
    }

    /// **#166-render-thread**：停渲染线程（让出 stdout 写权给主线程）。
    /// `leave_dump` 前调用——渲染线程停后主线程才能安全写 stdout。
    pub fn stop_render(&mut self) {
        self.render_stop
            .store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(handle) = self.render_thread.take() {
            let _ = handle.join();
        }
    }

    /// 离开 AlternateScreen + 关 raw mode。
    pub fn leave(&mut self) -> std::io::Result<()> {
        // **#166-render-thread**：确保渲染线程已停（leave_dump 可能已停；幂等）。
        self.stop_render();
        // **输入线程停止**：发停止信号，线程在 ≤50ms 内退出 poll 循环。
        // drop channel + join 确保线程真正退出后再关 raw mode（否则线程可能
        // 在 raw mode 关闭后还在 read stdin，行为未定义）。
        self.input_stop
            .store(true, std::sync::atomic::Ordering::Relaxed);
        // drop Receiver 让 channel 断开（双保险——线程 send 失败也会退出）。
        // 但 key_rx 是 struct 字段不能提前 drop，所以靠 stop 信号 + join。
        if let Some(handle) = self.input_thread.take() {
            // #166：join 无超时——若输入线程卡在 read()（不完整 stdin 事件），
            // 主线程会永久阻塞，/quit 死锁。用 helper thread + recv_timeout
            // 兜底：200ms 内未退出则 detach（进程即将退出，OS 回收线程）。
            let (tx, rx) = std::sync::mpsc::channel::<()>();
            let _helper = std::thread::Builder::new()
                .name("soxbot-join".to_string())
                .spawn(move || {
                    let _ = handle.join();
                    let _ = tx.send(());
                })
                .expect("spawn join helper");
            if rx.recv_timeout(Duration::from_millis(200)).is_err() {
                // 输入线程未在 200ms 内退出——大概率卡在 read()，detach。
            }
        }
        // #112-P6f：排刷 stdin 中残留的 OSC 应答——查询响应到达晚于 100ms 窗口
        // 时会滞留在 tty 输入缓冲；raw 关闭后**必须先排清**，否则这些字节被
        // shell 回显成 `4;1;rgb:…` 一串（业主实测「退出后调色盘串回流」）。
        // 注意：输入线程已停，drain_osc 的非阻塞读不会与 crossterm 竞争 stdin。
        let mut acc = OscAccumulator::default();
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(30);
        while std::time::Instant::now() < deadline {
            let _ = self.drain_osc(&mut acc);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        match self.mode {
            // inline 主屏：复位色态 + 活动区留屏（输出历史不销毁）+ 换行让 shell 提示符起新行。
            TuiMode::Regular => {
                self.out.execute(crossterm::style::Print("\r\n\x1b[0m"))?;
            }
            // #142 DOC-1 备用屏：正常路径由 [`Self::leave_dump`] 先退屏 + dump 转写；
            // 走到这里说明**没 dump**（异常/兜底）⇒ 退屏并补一个换行让提示符干净起行
            // （屏内自绘内容随之丢弃，但文档仍在内存里，退出前 dump 才是正路）。
            TuiMode::Fullscreen => {
                if !self.alt_down {
                    crate::screen::exit_alt_screen(&mut self.out, self.mouse.is_some())?;
                    self.alt_down = true;
                    self.out.execute(crossterm::style::Print("\r\n"))?;
                }
            }
        }
        self.out.execute(crossterm::cursor::Show)?;
        // #112-P6f：关 bracketed paste（与 raw mode 同步关闭）。
        {
            use crossterm::ExecutableCommand as _;
            let _ = self.out.execute(crossterm::event::DisableBracketedPaste);
            // backlog#1：弹出键盘协议（与 `enter_mode` 的 push 配对；未支持该协议的终端上是 no-op）。
            if enhanced_keys_enabled() {
                let _ = self
                    .out
                    .execute(crossterm::event::PopKeyboardEnhancementFlags);
            }
        }
        let _ = self.out.flush();
        disable_raw_mode()
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.leave();
    }
}

/// #112-P5c：终端配色查询结果（OSC 10/11 前景/背景 + OSC 4 调色板 16 项）。
#[derive(Debug, Clone, Default)]
pub struct OscColors {
    /// 默认前景色（OSC 10 响应）。
    pub foreground: Option<crate::render::Rgb>,
    /// 默认背景色（OSC 11 响应）。
    pub background: Option<crate::render::Rgb>,
    /// ANSI 0-15 调色板（OSC 4 响应；全 16 到齐才 Some——pi 同口径）。
    pub palette: Option<[crate::render::Rgb; 16]>,
}

/// #112-P5c：OSC 响应增量累积器（跨 poll 字节流 → 结构化颜色）。
#[derive(Debug, Default)]
pub struct OscAccumulator {
    buf: Vec<u8>,
    colors: OscColors,
    got_da1: bool,
}

impl OscAccumulator {
    /// 喂入原始字节（跨 poll 累积；OSC ST 终止 `\` 与 BEL `` 均支持）。
    pub fn feed(&mut self, data: &[u8]) {
        if self.got_da1 {
            return;
        }
        self.buf.extend_from_slice(data);
        // 逐段扫描完整 OSC 响应。
        let mut consumed = 0usize;
        let bytes = &self.buf;
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] != 0x1b || i + 1 >= bytes.len() {
                i += 1;
                continue;
            }
            match bytes[i + 1] {
                b']' => {
                    // OSC：找终止（BEL 或 ST）
                    let rest = &bytes[i..];
                    let term = rest.iter().position(|&b| b == 0x07);
                    let st = rest.windows(2).position(|w| w == b"\x1b\\");
                    let (end, term_len) = match (term, st) {
                        (Some(t), _) => (t, 1),
                        (None, Some(t)) => (t, 2),
                        _ => break, // 未完整，等更多
                    };
                    let body = &rest[2..end];
                    if let Some(c) = parse_osc_body(body) {
                        match c {
                            OscReply::Foreground(rgb) => self.colors.foreground = Some(rgb),
                            OscReply::Background(rgb) => self.colors.background = Some(rgb),
                            OscReply::Palette(idx, rgb) => {
                                let p = self
                                    .colors
                                    .palette
                                    .get_or_insert([crate::render::Rgb::default(); 16]);
                                if idx < 16 {
                                    p[idx] = rgb;
                                }
                            }
                        }
                    }
                    consumed = i + 2 + end + term_len;
                    i = consumed;
                }
                b'[' => {
                    // CSI（DA1 响应 `[?...c`）——终点标记。
                    if let Some(pos) = bytes[i..].iter().position(|&b| b == b'c') {
                        if bytes[i + 2..i + 1 + pos].first() == Some(&b'?')
                            || bytes.get(i + 2) == Some(&b'?')
                        {
                            self.got_da1 = true;
                        }
                        consumed = i + pos + 1;
                        i = consumed;
                    } else {
                        break;
                    }
                }
                _ => i += 1,
            }
        }
        if consumed > 0 {
            self.buf.drain(..consumed);
        }
    }

    /// 响应完整（背景必达 + DA1 或 16 色全）⇒ 取走结果。
    pub fn take_if_complete(&mut self) -> Option<OscColors> {
        let complete = self.colors.background.is_some()
            && (self.got_da1
                || self
                    .colors
                    .palette
                    .is_some_and(|p| p.iter().all(|c| *c != crate::render::Rgb::default())));
        if complete {
            Some(std::mem::take(&mut self.colors))
        } else {
            None
        }
    }
}

/// 单条 OSC 响应体解析结果。
enum OscReply {
    Foreground(crate::render::Rgb),
    Background(crate::render::Rgb),
    Palette(usize, crate::render::Rgb),
}

/// 解析 OSC body：`10;rgb:rrrr/gggg/bbbb`、`4;idx;rgb:...`（pi-tui parseOscColorResponse 同口径）。
fn parse_osc_body(body: &[u8]) -> Option<OscReply> {
    let s = std::str::from_utf8(body).ok()?;
    let (head, value) = s.split_once(';')?;
    let parse_rgb = |v: &str| -> Option<crate::render::Rgb> {
        let v = v.trim();
        let v = v.strip_prefix("rgb:")?;
        let parts: Vec<&str> = v.split('/').collect();
        if parts.len() != 3 {
            return None;
        }
        let ch = |h: &str| -> Option<u8> {
            // 1-4 位十六进制/通道（4 位=16bit 精度取高 8 位）。
            if h.is_empty() || h.len() > 4 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            let max = 16u32.pow(h.len() as u32) - 1;
            let v = u32::from_str_radix(h, 16).ok()?;
            Some((v * 255 / max) as u8)
        };
        Some(crate::render::Rgb {
            r: ch(parts[0])?,
            g: ch(parts[1])?,
            b: ch(parts[2])?,
        })
    };
    match head {
        "10" => parse_rgb(value).map(OscReply::Foreground),
        "11" => parse_rgb(value).map(OscReply::Background),
        "4" => {
            let (idx, v) = value.split_once(';')?;
            let idx: usize = idx.trim().parse().ok()?;
            parse_rgb(v).map(|rgb| OscReply::Palette(idx, rgb))
        }
        _ => None,
    }
}

/// 提交事件便捷构造（backend 供调用方桥接用）。
pub fn user_submitted() -> TuiEvent {
    TuiEvent::UserSubmitted
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::TuiEvent as _TuiEvent;
    use crate::render::StreamBuffer;
    use crate::state::StateMachine;

    /// #177 T2：覆盖表先行、默认表兜底（`translate_event_with` 集成钉板）。
    #[test]
    fn t177_keymap_override_precedes_default() {
        use crate::keymap::{BindAction, KeySpec, Keymap};
        let ev = |code: KeyCode, mods: KeyModifiers| {
            Event::Key(crossterm::event::KeyEvent::new(code, mods))
        };
        // ctrl+o 重绑到 ThinkingToggle：覆盖命中 ⇒ 完全替换（原 CtrlO 不再产生）。
        let mut km = Keymap::new();
        km.bind(
            KeySpec::parse("ctrl+o").unwrap(),
            BindAction::ThinkingToggle,
        );
        assert_eq!(
            translate_event_with(&ev(KeyCode::Char('o'), KeyModifiers::CONTROL), Some(&km)),
            vec![Key::CtrlT]
        );
        // 未覆盖的键走默认表（ctrl+t 仍 ThinkingToggle——默认臂原样）。
        assert_eq!(
            translate_event_with(&ev(KeyCode::Char('t'), KeyModifiers::CONTROL), Some(&km)),
            vec![Key::CtrlT]
        );
        // None = 纯默认表（与 translate_event 逐字节同行为）。
        assert_eq!(
            translate_event_with(&ev(KeyCode::Char('o'), KeyModifiers::CONTROL), None),
            vec![Key::CtrlO]
        );
    }

    /// #112-P6f 回归守卫：OSC 应答吞除状态机（业主实测输入行被 `]10;rgb:…`
    /// 污染的根因）。覆盖：起始/吞中/ST 终止/BEL 终止/预算耗尽/真实按键放行。
    #[test]
    fn osc_swallow_state_machine() {
        let none = KeyModifiers::empty();
        let alt = KeyModifiers::ALT;
        let ctrl = KeyModifiers::CONTROL;
        // 起始：Alt+] ⇒ 进入吞除、丢弃。
        let (sw, left, drop) = osc_swallow_step(false, 0, KeyCode::Char(']'), alt);
        assert!(sw && drop && left == 4096, "Alt+] 应起始吞除");
        // 吞中：应答内容字符逐个丢弃、预算递减。
        let (sw2, left2, drop2) = osc_swallow_step(sw, left, KeyCode::Char('1'), none);
        assert!(sw2 && drop2 && left2 == 4095, "吞中丢弃+递减");
        // ST 终止：Alt+'\' ⇒ 退出吞除（该事件也丢弃）。
        let (sw3, _, drop3) = osc_swallow_step(true, 10, KeyCode::Char('\\'), alt);
        assert!(!sw3 && drop3, "ST 终止");
        // BEL 终止：Ctrl+G ⇒ 退出。
        let (sw4, _, drop4) = osc_swallow_step(true, 10, KeyCode::Char('g'), ctrl);
        assert!(!sw4 && drop4, "BEL 终止");
        // 预算耗尽 ⇒ 退出（防用户真按 Alt+] 时无限吞）。
        let (sw5, left5, _) = osc_swallow_step(true, 1, KeyCode::Char('x'), none);
        assert!(!sw5 && left5 == 0, "预算耗尽即退出");
        // 非吞除态的普通按键：放行（不丢弃、不进吞除）。
        let (sw6, _, drop6) = osc_swallow_step(false, 0, KeyCode::Char('h'), none);
        assert!(!sw6 && !drop6, "普通按键放行");
        // 非吞除态的 Esc：放行。
        let (_, _, drop7) = osc_swallow_step(false, 0, KeyCode::Esc, none);
        assert!(!drop7, "Esc 放行");
        // Alt+] 之后的真实文本仍可恢复（吞除退出后放行）——
        // 模拟完整应答：Alt+] ... ST，随后 'h'。
        let mut st = (false, 0u32);
        let seq: Vec<(KeyCode, KeyModifiers)> = vec![
            (KeyCode::Char(']'), alt),
            (KeyCode::Char('1'), none),
            (KeyCode::Char('0'), none),
            (KeyCode::Char('\\'), alt),
            (KeyCode::Char('h'), none),
        ];
        let mut kept = Vec::new();
        for (c, m) in seq {
            let (sw, left, drop) = osc_swallow_step(st.0, st.1, c, m);
            st = (sw, left);
            if !drop && let KeyCode::Char(ch) = c {
                kept.push(ch);
            }
        }
        assert_eq!(kept, vec!['h'], "应答全吞、真实按键保留");
    }

    /// #112-P6f 回归守卫：`drain_osc` **不得阻塞**——终端不回答 OSC 查询时
    /// 必须立即返回 None。**测试 ignore 原因**：`drain_osc` 用 `ioctl_fionbio`
    /// 改进程级 stdin 非阻塞标志，与同进程其他测试（`draw_smoke` 调
    /// `terminal::size()`）的 crossterm 内部读产生全局 fd 状态竞争 ⇒ 偶发挂起。
    /// 真实路径由 `cli_entry tui_without_tty_fails_closed`（跑真实二进制）覆盖。
    #[ignore]
    #[test]
    fn drain_osc_never_blocks_without_input() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            // 测试环境 stdin 非 tty：poll 应即返回（无数据或错误），绝不挂死。
            let mut t = Terminal {
                out: Sink::Direct(BufWriter::new(std::io::stdout())),
                last_frame: None,
                last_rows: 0,
                height: 24,
                content_row: 18,
                mode: TuiMode::Regular,
                last_doc_frame: None,
                alt_down: false,
                mouse: None,
                last_cursor: None,
                paste_queue: std::collections::VecDeque::new(),
                pasting: false,
                key_rx: std::sync::mpsc::channel().1,
                input_thread: None,
                input_stop: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
                input_paused: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                render_buf: std::sync::Arc::new(std::sync::Mutex::new(RenderPayload::default())),
                render_thread: None,
                render_stop: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
            };
            let mut acc = OscAccumulator::default();
            let r = t.drain_osc(&mut acc);
            let _ = tx.send(r.is_ok());
        });
        let got = rx.recv_timeout(std::time::Duration::from_secs(3));
        assert!(got.is_ok(), "drain_osc 阻塞（疑似回归为阻塞读）：{got:?}");
    }

    /// **#124 CLI-7 ①(a)**：缺省渲染模式必须是 `Regular`（#112-P6a inline 主屏）——
    /// 若有人把 `#[default]` 挪到 `Fullscreen`，缺省行为会**悄悄**退化（备用屏无 scrollback），
    /// 而业主口径是「缺省零行为变化」，故用断言钉住。
    #[test]
    fn tui_mode_default_is_regular_inline() {
        assert_eq!(TuiMode::default(), TuiMode::Regular);
        assert_ne!(TuiMode::default(), TuiMode::Fullscreen);
    }

    /// **#112-P6i** 内容跟随：active_top = content_row（活动区首行随内容下移，
    /// 非恒钉屏底）。commit 后活动区起点 = 块末尾下一行（clamp 屏底）。
    ///
    /// **ignore 原因**：构造真实 Terminal 写 stdout，与并行测试的 stdin 竞争。
    #[ignore]
    #[test]
    fn active_top_follows_content() {
        let mut t = Terminal {
            out: Sink::Direct(BufWriter::new(std::io::stdout())),
            last_frame: None,
            last_rows: 6,
            height: 24,
            content_row: 18,
            mode: TuiMode::Regular,
            last_doc_frame: None,
            alt_down: false,
            mouse: None,
            last_cursor: None,
            paste_queue: std::collections::VecDeque::new(),
            pasting: false,
            key_rx: std::sync::mpsc::channel().1,
            input_thread: None,
            input_stop: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
            input_paused: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            render_buf: std::sync::Arc::new(std::sync::Mutex::new(RenderPayload::default())),
            render_thread: None,
            render_stop: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
        };
        // 初始（无内容）：活动区钉屏底 18..23。
        assert_eq!(t.active_top(), 18);
        // 内容增长 ⇒ 起点下移。
        t.content_row = 20;
        assert_eq!(t.active_top(), 20);
        // 屏底夹紧：起点不会越底（commit 内部 clamp）。
        t.content_row = 23;
        assert_eq!(t.active_top(), 23);
    }

    /// #112-P6i 关键回归（业主实测「返回内容根本没打印」）：commit 写的块
    /// **必须留在屏上/进 scrollback**，不得被下帧 draw 的活动区重绘覆盖。
    /// 推演：块 k 行自 content_row 起写（每行带换行）⇒ 光标到 content_row+k；
    /// 下一帧活动区自该处（clamp 屏底）起画，与块**不重叠**。
    #[test]
    fn commit_content_not_overwritten_by_draw() {
        let height = 24u16;
        let bottom = height - 1; // 23
        // 场景：初始活动区 18..23（6 行），commit 3 行块。
        let content_row = 18u16;
        let screen_rows: Vec<u16> = (0..height).collect();
        let block = vec!["b0", "b1", "b2"];
        let k = block.len() as u16;
        // commit：写块（每行带换行）⇒ 光标 = content_row + k。
        let end = content_row as u32 + k as u32;
        let new_content_row = if end > bottom as u32 {
            bottom
        } else {
            end as u16
        };
        // 块占据的行（写块期间未滚动时）。
        let block_rows: Vec<u16> = (0..k).map(|i| content_row + i).collect();
        assert_eq!(block_rows, vec![18, 19, 20]);
        assert_eq!(new_content_row, 21);
        // 下一帧：活动区 n=6 行，自 new_content_row 起；空间不足 ⇒ 滚动
        // scroll 行，所有内容上移 scroll，活动区起点 = new_content_row - scroll。
        let n = 6u16;
        let need = new_content_row as u32 + n as u32;
        let scroll = if need > height as u32 {
            (need - height as u32) as u16
        } else {
            0
        };
        assert_eq!(scroll, 3, "需滚 3 行腾出活动区");
        let start = new_content_row - scroll;
        assert_eq!(start, 18);
        // 滚动后块行上移 scroll：18,19,20 → 15,16,17；活动区 18..23。
        let block_after: Vec<u16> = block_rows.iter().map(|r| r - scroll).collect();
        assert_eq!(block_after, vec![15, 16, 17]);
        // 断言：块行与活动区行**无交集**（这就是「不被覆盖」的充要条件）。
        let active_rows: Vec<u16> = (start..start + n).collect();
        assert_eq!(active_rows, vec![18, 19, 20, 21, 22, 23]);
        for br in &block_after {
            assert!(
                !active_rows.contains(br),
                "块行 {br} 落入活动区 {active_rows:?} ⇒ 会被覆盖"
            );
        }
        // 全部块行仍在屏内（内容不丢）。
        for br in &block_after {
            assert!(screen_rows.contains(br), "块行 {br} 越屏");
        }
    }

    /// #112-P6i 端到端屏模拟（业主「返回内容根本没打印」的根治验证）：
    /// 用真屏幕缓冲推演 commit + 多轮 draw，断言**已提交内容始终留在屏上**
    /// （既不被活动区覆盖，也不丢失）。
    #[test]
    fn committed_content_persists_across_draws() {
        let height = 24u16;
        let bottom = height - 1;
        let active_rows = 6u16; // 状态区 6 行
        let mut screen: Vec<String> = vec![String::new(); height as usize];
        let mut content_row = bottom + 1 - active_rows; // 初始：活动区钉屏底
        let mut last_rows = 0u16;

        // 屏幕操作原语（真终端语义）。
        let scroll_n = |screen: &mut Vec<String>, n: u16| {
            for _ in 0..n {
                screen.remove(0);
                screen.push(String::new());
            }
        };
        let write_at = |screen: &mut Vec<String>, row: u16, text: &str| {
            if (row as usize) < screen.len() {
                screen[row as usize] = text.to_string();
            }
        };
        let erase = |screen: &mut Vec<String>, row: u16, n: u16, bottom: u16| {
            for i in 0..n {
                let r = row + i;
                if r > bottom {
                    break;
                }
                screen[r as usize].clear();
            }
        };

        // 模拟一段长回答（分 3 批 commit，每批 5 行）。
        let batches: Vec<Vec<String>> = (0..3)
            .map(|b| (0..5).map(|i| format!("c{b}_{i}")).collect())
            .collect();
        let mut committed: Vec<String> = Vec::new();

        for batch in &batches {
            // ── commit：抹旧活动区 → 自 content_row 逐行写块（每行带换行）──
            erase(&mut screen, content_row, last_rows, bottom);
            let k = batch.len() as u16;
            let top = content_row.min(bottom);
            for (i, l) in batch.iter().enumerate() {
                let row = top as u32 + i as u32;
                if row > bottom as u32 {
                    scroll_n(&mut screen, 1);
                    write_at(&mut screen, bottom, l);
                } else {
                    write_at(&mut screen, row as u16, l);
                }
            }
            committed.extend(batch.iter().cloned());
            let end = content_row as u32 + k as u32;
            content_row = if end > bottom as u32 {
                bottom
            } else {
                end as u16
            };
            last_rows = 0;

            // ── 下一帧 draw：清旧区 → 空间不足滚动 → 画活动区 ──
            erase(&mut screen, content_row, last_rows, bottom);
            let rows = active_rows;
            let need = content_row as u32 + rows as u32;
            let scroll = if need > height as u32 {
                (need - height as u32) as u16
            } else {
                0
            };
            if scroll > 0 {
                scroll_n(&mut screen, scroll);
            }
            let start = content_row - scroll;
            // 活动区填占位（真实为状态栏帧）。
            for i in 0..rows {
                write_at(&mut screen, start + i, "[status]");
            }
            content_row = start;
            last_rows = rows;

            // ★ 断言：本批提交的内容此刻必须在屏上可见（不被活动区覆盖）。
            for l in batch {
                assert!(
                    screen.contains(l),
                    "commit 后内容 {l} 不在屏上（被覆盖/丢失）；屏={screen:?}"
                );
            }
        }

        // 最终：最近提交的内容可见（早期内容已滚入 scrollback——正常）。
        for l in batches.last().unwrap() {
            assert!(screen.contains(l), "末批内容 {l} 不可见");
        }
        // 活动区不得占用已提交内容所在行。
        let active_start = content_row;
        for i in 0..last_rows {
            let r = active_start + i;
            assert!(
                !screen[r as usize].starts_with('c'),
                "活动区行 {r} 覆盖了提交内容"
            );
        }
    }

    /// #112-P6i 反证（业主「返回内容根本没打印」的机理）：**旧模型**把块写到
    /// 活动区首行且不推进活动区起点 ⇒ 块整片落在活动区内 ⇒ 下帧 draw 重画
    /// 活动区把它清掉 ⇒ 内容永远不可见。本测复现旧行为并断言「内容丢失」，
    /// 从而证明新模型的推进逻辑是必需的（不是等价改写）。
    #[test]
    fn old_pinned_model_would_lose_content() {
        let height = 24u16;
        let bottom = height - 1;
        let active = 6u16;
        let mut screen: Vec<String> = vec![String::new(); height as usize];
        let content_row = bottom + 1 - active; // 旧模型：恒定不动
        // 旧 commit：自 content_row 写 3 行块（不推进起点）。
        for (i, l) in ["b0", "b1", "b2"].iter().enumerate() {
            screen[content_row as usize + i] = (*l).to_string();
        }
        // 下帧 draw：清旧活动区（自 content_row 起 active 行）后重画活动区。
        for i in 0..active {
            screen[(content_row + i) as usize] = "[status]".to_string();
        }
        // 断言：块内容**确实被清掉**（这就是旧模型的 bug 现象）。
        for l in ["b0", "b1", "b2"] {
            assert!(
                !screen.contains(&l.to_string()),
                "旧模型下 {l} 竟仍在屏上——与本 bug 机理不符"
            );
        }
    }

    /// draw() 冒烟：非 tty 环境（size() 失败回退 80 列）下构帧不 panic、
    /// 帧内容含状态行/用量行（终端 IO 薄壳的可测路径）。
    /// **ignore 原因**：`draw` 调 `crossterm::terminal::size()` 写 OSC 查询 + 读 stdin
    /// 应答，与并行测试的全局 stdin 竞争 ⇒ 偶发挂起。
    /// 真实路径由 `cli_entry tui_without_tty_fails_closed` 覆盖。
    #[ignore]
    #[test]
    fn draw_smoke_builds_frame_without_tty() {
        let mut m = StateMachine::new();
        m.handle(_TuiEvent::Usage {
            used: 110_000,
            limit: 128_000,
            input: 100_000,
            output: 10_000,
            cache_read: 0,
            cache_write: 0,
        })
        .expect("用量旁路");
        let mut t = Terminal {
            out: Sink::Direct(BufWriter::new(std::io::stdout())),
            last_frame: None,
            last_rows: 0,
            height: 24,
            content_row: 18,
            mode: TuiMode::Regular,
            last_doc_frame: None,
            alt_down: false,
            mouse: None,
            last_cursor: None,
            paste_queue: std::collections::VecDeque::new(),
            pasting: false,
            key_rx: std::sync::mpsc::channel().1,
            input_thread: None,
            input_stop: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
            input_paused: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            render_buf: std::sync::Arc::new(std::sync::Mutex::new(RenderPayload::default())),
            render_thread: None,
            render_stop: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
        };
        let mut sb = StreamBuffer::new();
        sb.push("你好 streaming");
        // pi-lens-ignore: E0063
        let ctx = render::FrameCtx {
            text: sb.text(),
            state: m.state(),
            line: "正在输入",
            queued: None,
            usage: Some((110_000, 128_000)),
            usage_tokens: (100_000, 10_000),
            usage_cache_tokens: (0, 0),
            usage_cost: None,
            home: None,
            git_branch: Some("main"),
            session_name: None,
            thinking: Some("off"),
            current_tool: None,
            skill_count: 0,
            nodes_progress: None,
            cwd: "~/soxbot",
            provider_model: "jingyuan/glm-5.3",
            intent_model: None,
            spinner_tick: 0,
            cursor_pos: None,
            completion: render::CompletionView::default(),
            colors: Default::default(),
            status_area: None,
            activity_hint: None,
            approval: None,
            warnings: &[],
        warning_selected: None,
        events: &[],
            width: 80,
            height: 24,
        };
        t.draw(&ctx).expect("构帧 + 写出不 panic");
    }

    /// **#142 DOC-1**：regular 模式下 `paint_document` / `leave_dump` 必须是 **no-op**——
    /// regular 的历史归终端原生 scrollback，不得把自绘管线的副作用混进来
    /// （这是 #141 行为逐字节保真的前提）。
    ///
    /// **ignore 原因**：`paint_document` 调 `crossterm::terminal::size()` 写 OSC 14t
    /// 查询 + 读 stdin 应答，与并行测试的全局 stdin 竞争 ⇒ 偶发挂起。
    /// 真实路径由 `cli_entry tui_without_tty_fails_closed` 覆盖。
    #[ignore]
    #[test]
    fn doc1_regular_mode_paint_and_dump_are_noop() {
        let m = StateMachine::new();
        let mut t = Terminal {
            out: Sink::Direct(BufWriter::new(std::io::stdout())),
            last_frame: None,
            last_rows: 0,
            height: 24,
            content_row: 18,
            mode: TuiMode::Regular,
            last_doc_frame: None,
            alt_down: false,
            mouse: None,
            last_cursor: None,
            paste_queue: std::collections::VecDeque::new(),
            pasting: false,
            key_rx: std::sync::mpsc::channel().1,
            input_thread: None,
            input_stop: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
            input_paused: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            render_buf: std::sync::Arc::new(std::sync::Mutex::new(RenderPayload::default())),
            render_thread: None,
            render_stop: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
        };
        assert!(!t.is_fullscreen());
        let mut sb = StreamBuffer::new();
        sb.push("x");
        let ctx = render::FrameCtx {
            text: sb.text(),
            state: m.state(),
            line: "输入",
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
            provider_model: "p/m",
            intent_model: None,
            spinner_tick: 0,
            cursor_pos: None,
            completion: render::CompletionView::default(),
            colors: Default::default(),
            status_area: None,
            activity_hint: None,
            approval: None,
            warnings: &[],
        warning_selected: None,
        events: &[],
            width: 80,
            height: 24,
        };
        t.paint_document(&["文档行".to_string()], &ctx, "")
            .expect("no-op");
        assert!(t.last_doc_frame.is_none(), "regular 不得记录自绘帧");
        t.leave_dump(&["文档行".to_string()], 10, None)
            .expect("no-op");
        assert!(!t.alt_down, "regular 不得动备用屏状态位");
        // 全屏标志只随模式走。
        t.mode = TuiMode::Fullscreen;
        assert!(t.is_fullscreen());
    }

    /// **backlog#1 回归守卫（2026-10-20）**：`shift+enter` 必须插换行（`Key::CtrlJ` = pi
    /// `tui.input.newLine`），**不得**当提交；普通 `enter` 仍提交。
    ///
    /// 变异验证：把 `(KeyCode::Enter, m) if m.contains(SHIFT)` 那一行删掉，本测即红。
    #[test]
    fn backlog1_shift_enter_is_newline_not_submit() {
        use crossterm::event::KeyEvent as KE;
        let ev = |code: KeyCode, mods: KeyModifiers| Event::Key(KE::new(code, mods));
        // CSI-u `ESC[13;2u`（kitty 协议 disambiguate）⇒ Enter + SHIFT ⇒ 换行。
        assert_eq!(
            translate_event(&ev(KeyCode::Enter, KeyModifiers::SHIFT)),
            vec![Key::CtrlJ],
            "shift+enter 必须插换行（不得提交）"
        );
        // 普通 enter（`\r`）⇒ 提交。
        assert_eq!(
            translate_event(&ev(KeyCode::Enter, KeyModifiers::NONE)),
            vec![Key::Enter]
        );
        // alt+enter（pi `app.message.followUp`）不得被误判成换行。
        assert_eq!(
            translate_event(&ev(KeyCode::Enter, KeyModifiers::ALT)),
            vec![Key::Enter]
        );
        // ctrl+j 仍是换行（pi 同键位）。
        assert_eq!(
            translate_event(&ev(KeyCode::Char('j'), KeyModifiers::CONTROL)),
            vec![Key::CtrlJ]
        );
        // 开着 disambiguate 后 esc/ctrl+字母 会变 CSI-u ⇒ 仍须解回原语义。
        assert_eq!(
            translate_event(&ev(KeyCode::Esc, KeyModifiers::NONE)),
            vec![Key::Esc]
        );
        assert_eq!(
            translate_event(&ev(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            vec![Key::CtrlC]
        );
        // 逃生开关默认开（未设 `SOXBOT_NO_ENHANCED_KEYS`）。
        assert!(enhanced_keys_enabled());
    }

    /// user_submitted() 便捷构造等价 UserSubmitted。
    #[test]
    fn user_submitted_equivalent() {
        assert_eq!(user_submitted(), TuiEvent::UserSubmitted);
    }

    /// 构造一个**不会直写 stdout** 的 Terminal（仅供不碰 `crossterm::terminal::size()`
    /// 的写出口单测用）：`out` 是 `Direct`，但测试路径不触发任何直写。
    fn plain_terminal() -> Terminal {
        Terminal {
            out: Sink::Direct(BufWriter::new(std::io::stdout())),
            last_frame: None,
            last_rows: 0,
            height: 24,
            content_row: 18,
            mode: TuiMode::Regular,
            last_doc_frame: None,
            alt_down: false,
            mouse: None,
            last_cursor: None,
            paste_queue: std::collections::VecDeque::new(),
            pasting: false,
            key_rx: std::sync::mpsc::channel().1,
            input_thread: None,
            input_stop: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
            input_paused: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            render_buf: std::sync::Arc::new(std::sync::Mutex::new(RenderPayload::default())),
            render_thread: None,
            render_stop: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
        }
    }

    /// **P0 回归守卫（写出口不变量）**：主线程的绘制序列**不得直写 stdout**，
    /// 必须经 [`Sink::Ops`] 缓冲后由 [`Terminal::emit`] 交给渲染线程载荷。
    ///
    /// 这条正是 #166-block 当年漏掉的不变量：`draw` 直写 `self.out` ⇒ 与渲染
    /// 线程争写 stdout ⇒ 那一支被删 ⇒ regular 渲染整个消失。
    #[test]
    fn p0_main_thread_ops_go_through_render_thread() {
        let mut t = plain_terminal();
        t.with_ops(|s| s.out.write_all(b"\x1b[2Krow"))
            .expect("with_ops 缓冲写出");
        {
            let buf = t.render_buf.lock().expect("render lock");
            assert!(buf.dirty, "emit 必须置 dirty 唤醒渲染线程");
            assert_eq!(buf.raw_writes, vec!["\x1b[2Krow".to_string()]);
            assert!(
                buf.screen_lines.is_none(),
                "regular 载荷不得带屏幕帧（否则过 paint_frame 会抹屏）"
            );
        }
        // 空序列不得无谓唤醒渲染线程。
        t.render_buf.lock().expect("render lock").dirty = false;
        t.emit(b"").expect("emit 空序列");
        assert!(
            !t.render_buf.lock().expect("render lock").dirty,
            "空序列不得置 dirty"
        );
    }

    /// [`Sink`] 两态语义：`Ops` 攒字节、`flush` 是无下游 no-op（保持既有
    /// `self.out.flush()?` 调用点语义）；`Direct` 透传到下游 writer。
    #[test]
    fn p0_sink_ops_buffers_and_flush_is_noop() {
        let mut s = Sink::Ops(Vec::new());
        s.write_all(b"abc").expect("write_all");
        s.flush().expect("缓冲态 flush 不得报错");
        match s {
            Sink::Ops(v) => assert_eq!(v, b"abc"),
            Sink::Direct(_) => panic!("Sink::Ops 被替换了"),
        }
        // Direct 透传（空切片 = 不产生输出，也不污染测试 stdout）。
        let mut direct = Sink::Direct(BufWriter::new(std::io::stdout()));
        assert_eq!(direct.write(&[]).expect("Direct write"), 0);
        direct.flush().expect("Direct flush");
    }

    /// **item 3 回归守卫**：pi `tui.editor.*` 缺省键位 → [`EditAction`] 映射。
    /// 顺序敏感项（带修饰的臂必须先于裸键臂）一并钉住。
    #[test]
    fn item3_editor_keys_map_to_edit_ops() {
        use crossterm::event::KeyEvent as KE;
        let ev = |code: KeyCode, mods: KeyModifiers| Event::Key(KE::new(code, mods));
        let c = KeyModifiers::CONTROL;
        let a = KeyModifiers::ALT;
        let cases: Vec<(KeyCode, KeyModifiers, Key)> = vec![
            (KeyCode::Left, a, Key::EditOp(EditAction::WordLeft)),
            (KeyCode::Left, c, Key::EditOp(EditAction::WordLeft)),
            (KeyCode::Char('b'), a, Key::EditOp(EditAction::WordLeft)),
            (KeyCode::Right, a, Key::EditOp(EditAction::WordRight)),
            (KeyCode::Right, c, Key::EditOp(EditAction::WordRight)),
            (KeyCode::Char('f'), a, Key::EditOp(EditAction::WordRight)),
            (
                KeyCode::Delete,
                KeyModifiers::NONE,
                Key::EditOp(EditAction::DeleteForward),
            ),
            (KeyCode::Char('d'), c, Key::CtrlD),
            // M1/F2：Ctrl+D 空编辑器退出；非空前向删走会话层（与 delete 键区分）。
            (
                KeyCode::Char('w'),
                c,
                Key::EditOp(EditAction::DeleteWordBackward),
            ),
            (
                KeyCode::Backspace,
                a,
                Key::EditOp(EditAction::DeleteWordBackward),
            ),
            (
                KeyCode::Char('d'),
                a,
                Key::EditOp(EditAction::DeleteWordForward),
            ),
            (
                KeyCode::Delete,
                a,
                Key::EditOp(EditAction::DeleteWordForward),
            ),
            (
                KeyCode::Char('u'),
                c,
                Key::EditOp(EditAction::DeleteToLineStart),
            ),
            (
                KeyCode::Char('k'),
                c,
                Key::EditOp(EditAction::DeleteToLineEnd),
            ),
            (KeyCode::Char('y'), c, Key::EditOp(EditAction::Yank)),
            (KeyCode::Char('y'), a, Key::EditOp(EditAction::YankPop)),
            (KeyCode::Char('-'), c, Key::EditOp(EditAction::Undo)),
            // pi `cursorLeft/Right` 的 emacs 别名。
            (KeyCode::Char('b'), c, Key::Left),
            (KeyCode::Char('f'), c, Key::Right),
        ];
        for (code, mods, want) in cases {
            assert_eq!(
                translate_event(&ev(code, mods)),
                vec![want],
                "{code:?}+{mods:?} 映射错误"
            );
        }
        // 不得抢走既有语义：`ctrl+shift+f` 仍是检索、`shift+enter` 仍是换行、`ctrl+a/e` 仍是行首行尾。
        assert_eq!(
            translate_event(&ev(KeyCode::Char('f'), c | KeyModifiers::SHIFT)),
            vec![Key::CtrlShiftF]
        );
        assert_eq!(
            translate_event(&ev(KeyCode::Enter, KeyModifiers::SHIFT)),
            vec![Key::CtrlJ]
        );
        assert_eq!(translate_event(&ev(KeyCode::Char('a'), c)), vec![Key::Home]);
        assert_eq!(translate_event(&ev(KeyCode::Char('e'), c)), vec![Key::End]);
        // 裸 alt+← 不再落进 `(Left, _) => Key::Left`。
        assert_ne!(translate_event(&ev(KeyCode::Left, a)), vec![Key::Left]);
    }

    /// **backlog#5/#6 回归守卫**：模型/思考档位/提问跳转的物理键映射。
    ///
    /// pi 1.7.0 `keybindings.md` 缺省（真源）：`app.model.select=ctrl+l`、
    /// `app.model.cycleForward=ctrl+p`、`app.model.cycleBackward=shift+ctrl+p`、
    /// `app.thinking.cycle=shift+tab`、`tui.altScreen.previousPrompt=ctrl+shift+up,ctrl+up`、
    /// `nextPrompt=ctrl+shift+down,ctrl+down`。
    #[test]
    fn backlog56_model_thinking_prompt_keys_map_to_actions() {
        use crossterm::event::KeyEvent as KE;
        let ev = |code: KeyCode, mods: KeyModifiers| Event::Key(KE::new(code, mods));
        let c = KeyModifiers::CONTROL;
        let s = KeyModifiers::SHIFT;
        let cases = [
            (KeyCode::Char('l'), c, Key::CtrlL),
            (KeyCode::Char('p'), c, Key::CtrlP),
            (KeyCode::Char('p'), c | s, Key::CtrlShiftP),
            // crossterm 把 shift+tab 解成 BackTab，**不得**落进裸 Tab（补全键）。
            (KeyCode::BackTab, KeyModifiers::NONE, Key::ShiftTab),
            (KeyCode::Tab, s, Key::ShiftTab),
            (KeyCode::Up, c, Key::CtrlUp),
            (KeyCode::Up, c | s, Key::CtrlShiftUp),
            (KeyCode::Down, c, Key::CtrlDown),
            (KeyCode::Down, c | s, Key::CtrlShiftDown),
        ];
        for (code, mods, want) in cases {
            assert_eq!(
                translate_event(&ev(code, mods)),
                vec![want],
                "{code:?}+{mods:?} 映射错误"
            );
        }
        // 不得抢走既有语义：裸 Tab 仍是补全/切作用域、裸 ↑↓ 仍是历史/选择器、
        // 裸 PageUp/PageDown 仍是整页滚动。
        assert_eq!(
            translate_event(&ev(KeyCode::Tab, KeyModifiers::NONE)),
            vec![Key::Tab]
        );
        assert_eq!(
            translate_event(&ev(KeyCode::Up, KeyModifiers::NONE)),
            vec![Key::Up]
        );
        assert_eq!(
            translate_event(&ev(KeyCode::PageUp, KeyModifiers::NONE)),
            vec![Key::PageUp]
        );
        // `ctrl+shift+p` 不得落进 `ctrl+p`（带 SHIFT 的臂必须先判）。
        assert_ne!(
            translate_event(&ev(KeyCode::Char('p'), c | s)),
            vec![Key::CtrlP]
        );
    }
}
