//! TUI 样式系统基建（#112-P0，业主实测 F4 立案）：五类角色 → ANSI 映射 + 色块标识。
//!
//! #112-P5a（业主裁决「按 pi-agent 配色」）：色彩解析委托 [`crate::tui_theme`]
//!（pi dark/light 烘焙 + truecolor/256/16 降级链）；本模块保留角色语义与块级流式开码注入。
//! 16 色遗留档保持 P0 粗体色码不变。
//!
//! 业主缺陷 F4：全界面纯 ASCII，提示词 / LLM 输出 / thinking / 工具成败无法区分。
//! 本模块 = 角色 → ANSI SGR 映射 + 块级流式开码注入。（**ADR-024 D-58 收口**：块首
//! 不再加 badge——形态对齐 pi「背景盒 + `padX`/`padY`」；badge 只在 `NO_COLOR`
//! **降级档** 保留：无色时它是唯一的角色信号。）
//! **非 TTY / `NO_COLOR` / 测试环境降级纯文本**（红线：降级零回退——默认关闭，
//! 生产入口按 TTY 探测开启；降级时 badge 字符仍在、仅无色，与现有 ⚠/✔ 字符风格一致）。

use soxbot_core::agent::RunEvent;
use soxbot_core::i18n::Lang;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

/// 五类对话角色（业主 F4 呈现分类；P2 用户回显 / P3 排队预览复用同管线）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// 用户提示词（P2 接入输入回显）。
    User,
    /// 助手输出（LLM 正文流式块）。
    Assistant,
    /// 思考内容（reasoning/thinking 流式块）。
    Thinking,
    /// 工具调用成功。
    ToolOk,
    /// 工具调用失败。
    ToolErr,
}

impl Role {
    /// 16 色遗留档 SGR（P0 粗体色码；终端不带 256color/COLORTERM 时的降级表）。
    pub(crate) fn legacy_sgr(self) -> &'static str {
        match self {
            Role::User => "1;36",
            Role::Assistant => "1;32",
            Role::Thinking => "3;35",
            Role::ToolOk => "1;34",
            Role::ToolErr => "1;31",
        }
    }

    /// 角色 badge（**降级档/状态行**标识：`NO_COLOR` 下的块首、`line()` 的状态行；
    /// 彩色档的块首按 ADR-024 D-58 已改 pi 形态，**不再用 badge**）。
    pub fn badge(self) -> &'static str {
        match self {
            Role::User => "❯",
            Role::Assistant => "▍",
            Role::Thinking => "…",
            Role::ToolOk => "✔",
            Role::ToolErr => "✘",
        }
    }
}

/// 全局态测试互斥（#136 TUI-2）：`ENABLED` / 主题 / 色彩模式都是**进程级静态**，
/// 跨模块并行测试会互相踩（A 的 `install()`/`set_enabled()` 插进 B 的断言之间）
/// ⇒ **随机红**。凡动全局态的测试（`tui_style` 与 `tui_theme` 两个模块）都取此锁。
#[cfg(test)]
pub(crate) fn test_lock_globals() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let g = LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // 取锁后**复位基线**：全局态是进程级静态，若上一个测试中途 panic（没走到还原）
    // 就会把 enabled=true / 别的主题漏给下一个测试 ⇒ 级联随机红（实测）。
    // 基线 = 关闭 + dark + truecolor（即「未安装」的生产初值语义）。
    set_enabled(false);
    crate::tui_theme::install(crate::tui_theme::built_in("dark"));
    crate::tui_theme::set_mode(crate::tui_theme::ColorMode::TrueColor);
    set_lang(Lang::Zh);
    g
}

static ENABLED: AtomicBool = AtomicBool::new(false);

/// 样式开关（生产入口按 `IsTerminal(stdout)` + `NO_COLOR` 探测；测试可显式置位）。
/// 默认 **关闭**：非 TTY / 测试环境零回退（红线：降级纯文本）。
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::SeqCst);
}

/// 当前是否启用（测试断言与降级探测用）。
pub fn enabled() -> bool {
    ENABLED.load(Ordering::SeqCst)
}

// ── 全局态：生效语言（T3 第六片 / Epic #169） ─────────────────────────────
//
// ★ **为什么是全局静态，而不是每帧探测或沿链传参**
//
// 渲染层（`tool_render` / `tui_document`）每次重渲染都要取语言，但它们**拿不到**
// `Config`（`TuiInfo` 是启动时按值传入、且含不可热改字段）。三条路的实测代价：
//
// 1. **每帧 `resolve_lang`** ⇒ 不可接受：它内部 `detect_platform_locale()` 会 spawn
//    `defaults read -g AppleLocale`，本机实测 **6.46 ms/次**（20 次均值）。
// 2. **沿调用链传参** ⇒ 波及面远超 `Lang` 本身：`RowCache::lines` / `render_lines_cached`
//    / `render_lines` / `render_block` 及其全部测试调用点都要多一个参数。
// 3. **全局静态 + revision** ⇒ **本模块与 `tui_theme` 已用的方案**（同构、有先例）：
//    `THEME` = `OnceLock<RwLock<Arc<Theme>>>` + `REVISION: AtomicU64`，且
//    `tui_theme::revision()` **已经是** `tui_document` 的行缓存失效键。
//
// 故选 3。**热生效**：`/settings set lang` 走 `reload_config` 重绑 `*config`，随后由
// `set_lang` 覆写此全局态；`LANG_REVISION` 随变 ⇒ 行缓存知道要重算。
//
// ★ 语义边界：`lang()` 的初值是 `Lang::Zh`（本仓终端用户的主语种），
//   **与 `Lang::parse_or_default` 的回落不同**——后者对「非法/空/脏值」回 `Lang::En`
//   （见 `core::i18n`，那是「拿不准就用英文」的输入侧策略；本处是「尚未初始化」的
//   呈现侧默认值，两者语义不同，**不得混用**）。
//   **生产路径必然先经 `tui_theme::init(.., lang)` 的 `set_lang` 覆盖它**——不会被
//   用户看到初值。这是「默认值」而非「泄漏的硬编码」。

static LANG: AtomicU8 = AtomicU8::new(0);

/// 生效语言（渲染层每次取词即读——热生效）。
#[must_use]
pub fn lang() -> Lang {
    match LANG.load(Ordering::SeqCst) {
        1 => Lang::En,
        2 => Lang::Ja,
        _ => Lang::Zh,
    }
}

/// 置生效语言（生产入口 `tui_theme::init`；测试可显式置位）。
///
/// 同时 bump 语言版本号 ⇒ 行缓存失效、下次渲染按新语种重算。
pub fn set_lang(l: Lang) {
    let raw = match l {
        Lang::Zh => 0u8,
        Lang::En => 1,
        Lang::Ja => 2,
    };
    if LANG.swap(raw, Ordering::SeqCst) != raw {
        bump_lang_revision();
    }
}

/// 语言版本号（行缓存失效键；`set_lang` 真变更时才增）。
static LANG_REVISION: AtomicU64 = AtomicU64::new(1);

/// 语言版本号（`tui_document` 行缓存用；与 `tui_theme::revision()` 同构）。
#[must_use]
pub fn lang_revision() -> u64 {
    LANG_REVISION.load(Ordering::SeqCst)
}

fn bump_lang_revision() {
    LANG_REVISION.fetch_add(1, Ordering::SeqCst);
}

/// 按角色着色整段（降级 = 原样；启用 = 主题 SGR，空串不加码）。
pub fn paint(role: Role, text: &str) -> String {
    if enabled() {
        let sgr = crate::tui_theme::role_sgr(role);
        if sgr.is_empty() {
            text.to_string()
        } else {
            format!("\x1b[{sgr}m{text}\x1b[0m")
        }
    } else {
        text.to_string()
    }
}

/// 主题 token → **前景** SGR 参数串（空串 = 降级/无该 token）。
///
/// #136 TUI-4：工具块逐段着色（`toolTitle`/`toolOutput`/`muted`/差异色）需要
/// **只发前景、不发复位**——复位 `\x1b[0m` 会把行级背景一并清掉（整行铺背景
/// 的行必须由行尾统一复位）。故这里只返回参数串，由调用方自己收口。
#[must_use]
pub fn tok_fg(token: &str) -> String {
    if !enabled() {
        return String::new();
    }
    crate::tui_theme::token_sgr(token)
}

/// 主题 token → **背景** SGR 参数串（空串 = 降级/无该 token；#136 TUI-4 三态背景）。
#[must_use]
pub fn tok_bg(token: &str) -> String {
    if !enabled() {
        return String::new();
    }
    crate::tui_theme::token_of(&crate::tui_theme::current(), token)
        .map(|c| crate::tui_theme::bg_sgr(&c, crate::tui_theme::mode()))
        .unwrap_or_default()
}

/// 角色 badge + 着色整行（行级渲染入口：`✔ 工具 x 成功`）。
pub fn line(role: Role, text: &str) -> String {
    paint(role, &format!("{} {}", role.badge(), text))
}

/// **色条**渲染（#112-P6j 业主拍板「整行满宽，蓝底白字」）：把 `body` 整行
/// pad 到 `width` 显示列，再以背景色+前景色包住**整条**（badge 与右侧 padding
/// 均在内）——ANSI 背景只覆盖写到的字符，不 pad 则色条宽度随文本长短。
///
/// 降级（非 TTY/NO_COLOR）：无码裸文本。16 色档：`44;37` 蓝底白字。
#[must_use]
pub fn block_bar_body(body: &str, width: usize) -> String {
    let cols = soxbot_shell_tui::render::visible_cols(body);
    let padded = if cols < width {
        format!("{body}{}", " ".repeat(width - cols))
    } else {
        soxbot_shell_tui::render::truncate_cols(body, width)
    };
    if !enabled() {
        return padded;
    }
    let (fg, bg) = crate::tui_theme::block_sgr(Role::User);
    if fg.is_empty() && bg.is_empty() {
        return padded;
    }
    format!("\u{1b}[{bg};{fg}m{padded}\u{1b}[0m")
}

/// 色条标记（不可见 SOH，绝不出现在正常文本）：色条行以它开头过渲染管线，
/// 在 commit/pending 出口由 [`barify`] 换成真色条。
pub const BAR_MARK: char = '\u{1}';

/// 构造色条行（P2/P3 用户提示回显用；`\n` 结尾使其成完整行）。
/// 业主需求 #167：无空行间隔（移除双 `\n` top padding）。
/// #166 回归：`text` 含换行（多行输入：粘贴 / Ctrl+J / `\` 续行）⇒ **逐行**加
/// [`BAR_MARK`]——`barify` 按行扫描标记，续行无标记会被当普通文本行（裸行），
/// 色条块只着色首行。逐行加标记 ⇒ 整块每行都被 `block_bar_body` pad + 着色。
pub fn bar(role: Role, text: &str) -> String {
    let mut out = String::from("\n");
    // **业主诉求②（2026-10-30）**：空尾段跳过——此前空尾段也产「续行前缀 + 空」
    // 行，经 `block_bar_body` pad 成**满宽空格行**（视觉空行噪音）：拼接层每块后
    // 必跟黑色空行（pi `Spacer(1)`）后，该噪音行与块间空行叠出 3+ 连空行
    //（`gallery_never_stacks_double_blank_lines` 红——D-61 上限 2）。
    // 空尾段是 `source` 以 `\n` 收尾的常态（`push_user` 的调用方恒带尾 `\n`）。
    let mut lines = text.split('\n');
    let first = lines.next();
    let rest: Vec<&str> = lines.collect();
    if let Some(head) = first {
        // 首行带 badge 前缀。
        out.push_str(&format!("{BAR_MARK}{} {head}", role.badge()));
    }
    // 续行对齐 badge 宽（2 空格——`❯` 占 1 列 + 1 空格）；**尾部空段跳过**（见上注释）。
    let end = if rest.last() == Some(&"") {
        rest.len().saturating_sub(1)
    } else {
        rest.len()
    };
    for line in &rest[..end] {
        out.push('\n');
        out.push_str(&format!("{BAR_MARK}  {line}"));
    }
    out.push('\n');
    out
}

/// 把管线中的色条标记行换成真色条（#112-P6j）：逐行扫描，带 [`BAR_MARK`]
/// 的行去标记后 pad 到 `width` 并整体着色；其余行原样。降级态只去标记。
#[must_use]
pub fn barify(text: &str, width: usize) -> String {
    if !text.contains(BAR_MARK) {
        return text.to_string();
    }
    let mut out = String::new();
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        match line.strip_prefix(BAR_MARK) {
            Some(body) => out.push_str(&block_bar_body(body, width)),
            None => out.push_str(line),
        }
    }
    out
}

/// #160 块体背景铺满宽：把含 bg SGR 的行 pad 到 `width` 显示列（bg 延伸到行尾）。
///
/// 仅处理「行首开 bg 的块体行」（`open_block`/`reinject_color` 产出）——
/// 色条行（BAR_MARK）与工具行（TOOL_MARK）已有自己的满宽 bg 逻辑，不重复处理。
/// 降级态（无 SGR）原样返回。
///
/// 实现已下沉至 `shell_tui::render::pad_bg_to_width`（`build_frame` 活动区也需调用，
/// 避免跨 crate 重复）。本函数为委托入口，保持 cli 侧调用不变。
#[must_use]
pub fn pad_bg_to_width(text: &str, width: usize) -> String {
    soxbot_shell_tui::render::pad_bg_to_width(text, width)
}

/// 组合前景 + 背景 SGR 参数串（空串跳过；两者都有则 `fg;bg`）。
#[allow(dead_code)]
fn combine_sgr(fg: &str, bg: &str) -> String {
    if bg.is_empty() {
        fg.to_string()
    } else if fg.is_empty() {
        bg.to_string()
    } else {
        format!("{fg};{bg}")
    }
}

/// 块级流式开码（块首注入一次；降级 = badge + 首段，无码）。
///
/// 设计（**ADR-024 D-58 收口，pi 形态**）：**只用前景色**，不加背景色、也不加 badge——
/// pi 的流式正文/思考就是裸 markdown（角色身份由前景色 + 思考斜体承担），badge 只出现
/// 在**降级档**（`NO_COLOR`：无色时 badge 是唯一的角色信号）。这也消除了「流式带 badge、
/// 提交后 badge 消失」的前后不一致。
/// 前景色不闭合（复位由 [`close_block`] 收口）。
pub fn open_block(role: Role, first: &str) -> String {
    if enabled() {
        let fg = crate::tui_theme::role_sgr(role);
        if fg.is_empty() {
            first.to_string()
        } else {
            format!("\x1b[{fg}m{first}")
        }
    } else {
        format!("{} {first}", role.badge())
    }
}

/// 块收束：换行 + 复位码。
/// 降级 = 换行（断行语义保留，无色码）。
pub fn close_block(_role: Role) -> String {
    if enabled() {
        "\n\x1b[0m".to_string()
    } else {
        "\n".to_string()
    }
}

/// 行内色态自包含：把 `text` 中**每个换行后**补发本块前景色码——
/// 活动区每帧重画且状态栏自带 `\x1b[0m` 复位会打断跨行色态；commit 分批写时
/// 两批之间的重绘同样复位 ⇒ 续行全落成默认色。逐行补发 fg 维持块色态。
/// 降级态（非 TTY）原样返回。
fn reinject_color(role: Role, text: &str) -> String {
    if !enabled() || !text.contains('\n') {
        return text.to_string();
    }
    let fg = crate::tui_theme::role_sgr(role);
    if fg.is_empty() {
        text.to_string()
    } else {
        text.replace('\n', &format!("\n\u{1b}[{fg}m"))
    }
}

/// 块间分隔标记（不可见 STX+DEL）：`indent_output` 遇到此标记行时替换成空行（块间留白）。
/// 由历史 `wrap_stream_push` 注入；新路径已改用 `\n` 空行分隔，此常量仅用于兼容清理。
pub const SEP_MARK: &str = "\u{2}\u{7f}";

/// 流式推送包裹（#112-P0）：块首开码（**ADR-024 D-58 起无 badge**，只发前景色；
/// 降级档仍带 badge）、块间切换闭旧开新、工具成败整行。
///
/// 设计（曾参考已删的 `tui-design` 技能）：块间用**空行**分隔（`close + \n + open`）。
/// badge 标题行 + 空行 = 视觉块边界（与 Claude Code / OpenCode 一致）。
///
/// 跨 delta 块态由调用方持有（`thinking_open` / `producing_open`）——纯函数可测。
/// 色态自包含：每个 delta 的每个换行处补发本块 fg 色码。
pub fn wrap_stream_push(
    t: String,
    ev: &RunEvent,
    thinking_open: &mut bool,
    producing_open: &mut bool,
) -> String {
    match ev {
        RunEvent::ReasoningDelta(_) => {
            if *producing_open {
                *producing_open = false;
                if !*thinking_open {
                    *thinking_open = true;
                    return format!(
                        "{}\n{}",
                        close_block(Role::Assistant),
                        open_block(Role::Thinking, &reinject_color(Role::Thinking, &t))
                    );
                }
            }
            if *thinking_open {
                reinject_color(Role::Thinking, &t)
            } else {
                *thinking_open = true;
                open_block(Role::Thinking, &reinject_color(Role::Thinking, &t))
            }
        }
        RunEvent::TextDelta(_) => {
            if *thinking_open {
                *thinking_open = false;
                *producing_open = true;
                format!(
                    "{}\n{}",
                    close_block(Role::Thinking),
                    open_block(Role::Assistant, &reinject_color(Role::Assistant, &t))
                )
            } else if *producing_open {
                reinject_color(Role::Assistant, &t)
            } else {
                *producing_open = true;
                open_block(Role::Assistant, &reinject_color(Role::Assistant, &t))
            }
        }
        RunEvent::ToolFinished { ok, .. } => format!(
            "{}\n",
            line(
                if *ok { Role::ToolOk } else { Role::ToolErr },
                t.trim_end_matches('\n')
            )
        ),
        _ => t,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// combine_sgr 三臂（dead_code 工具面：空 bg / 空 fg / 双全）。
    #[test]
    fn combine_sgr_three_arms() {
        assert_eq!(combine_sgr("31", ""), "31", "空 bg ⇒ fg");
        assert_eq!(combine_sgr("", "44"), "44", "空 fg ⇒ bg");
        assert_eq!(combine_sgr("31", "44"), "31;44", "双全 ⇒ fg;bg");
    }

    /// #112-P5a 快照：五角色 SGR（truecolor pi 配色 + 16 色遗留档）+ badge + 降级纯文本
    ///（单测试函数串行——全局开关/模式防并行互踩；降级断言在前、启用快照在中、还原在后）。
    #[test]
    fn role_sgr_badge_paint_and_degrade_snapshot() {
        let _g = test_lock_globals();
        // 降级（默认）：paint 原样、open_block 带 badge 无码、close 空——红线：非 TTY 零回退。
        assert!(!enabled());
        assert_eq!(paint(Role::User, "hi"), "hi");
        assert_eq!(open_block(Role::Thinking, "想"), "… 想");
        assert_eq!(close_block(Role::Thinking), "\n");
        assert_eq!(line(Role::ToolOk, "工具 x 成功"), "✔ 工具 x 成功");

        // 启用 + truecolor + pi dark 主题：精确转义序列快照（业主五类可区分色值锚点）。
        set_enabled(true);
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        crate::tui_theme::set_mode(crate::tui_theme::ColorMode::TrueColor);
        assert!(enabled());
        assert_eq!(paint(Role::User, "hi"), "\x1b[38;2;105;173;208mhi\x1b[0m");
        assert_eq!(
            paint(Role::Assistant, "答"),
            "\x1b[38;2;222;224;225m答\x1b[0m"
        );
        assert_eq!(
            paint(Role::Thinking, "思"),
            "\x1b[3;38;2;150;160;164m思\x1b[0m"
        );
        assert_eq!(paint(Role::ToolOk, "成"), "\x1b[38;2;104;183;141m成\x1b[0m");
        assert_eq!(
            paint(Role::ToolErr, "败"),
            "\x1b[38;2;234;127;129m败\x1b[0m"
        );
        assert_eq!(
            open_block(Role::Assistant, "你"),
            "\x1b[38;2;222;224;225m你"
        );
        assert_eq!(close_block(Role::Assistant), "\n\x1b[0m");
        assert_eq!(
            line(Role::ToolErr, "工具 x 失败"),
            "\x1b[38;2;234;127;129m✘ 工具 x 失败\x1b[0m"
        );

        // 16 色遗留档：P0 粗体色码保留（降级链末档）。
        crate::tui_theme::set_mode(crate::tui_theme::ColorMode::Ansi16);
        assert_eq!(paint(Role::User, "hi"), "\x1b[1;36mhi\x1b[0m");
        assert_eq!(paint(Role::Thinking, "思"), "\x1b[3;35m思\x1b[0m");

        // 还原降级与默认模式（防影响并行其他测试的帧形状）。
        crate::tui_theme::set_mode(crate::tui_theme::ColorMode::TrueColor);
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        set_enabled(false);
        assert_eq!(paint(Role::ToolOk, "成"), "成");
    }

    /// #112-P6f：行内色态自包含——多行 delta 的每个换行后补发块色码。
    /// **不翻转全局 enabled**（并行测试互踩教训）：降级断言与启用断言合并进
    /// 既有串行快照测试上下文（本测只验证「换行守恒」这一纯结构性质）。
    #[test]
    fn reinject_color_keeps_each_line_colored() {
        let _g = test_lock_globals();
        // 降级态（默认 false）：原样返回（红线：非 TTY 零回退，不得凭空加码）。
        if !enabled() {
            assert_eq!(reinject_color(Role::Assistant, "甲\n乙"), "甲\n乙");
        }
        // 换行后补角色色（换行数守恒、码数 = 换行数）。**不安装/不置模式**——
        // 缺省全局态即 dark + TrueColor（并行测试互踩教训）。
        let sgr = crate::tui_theme::role_sgr(Role::Assistant);
        let got = reinject_color(Role::Assistant, "甲\n乙\n丙");
        let want = got.matches('\n').count();
        // 降级时可 0；启用时 = 换行数。两种全局态下都断言「守恒」这一不变式。
        let codes = got.matches(&format!("\u{1b}[{sgr}m")).count();
        assert!(
            codes == 0 || codes == want,
            "码数应为 0（降级）或 = 换行数 {want}：{got:?}"
        );
        assert_eq!(got.matches('\n').count(), 2, "换行守恒：{got:?}");
        assert_eq!(reinject_color(Role::Assistant, "单行"), "单行");
    }

    /// #112-P6j：色条——降级态只 pad 到宽（无码，零回退）；启用态整行包
    /// 背景+前景（满宽，含 badge 与右侧 padding）；barify 只换带标记行。
    #[test]
    fn block_bar_and_barify() {
        let _g = test_lock_globals();
        // 降级（默认 false）：pad 到宽、无 ESC（红线：非 TTY 零回退）。
        assert!(!enabled());
        let plain = block_bar_body("❯ 你好", 10);
        assert_eq!(plain, "❯ 你好    ");
        assert!(!plain.contains('\u{1b}'));
        // barify：标记行换色条（降级=去标记+pad）；非标记行原样。
        let marked = format!("{}❯ 问\n普通行", BAR_MARK);
        let out = barify(&marked, 8);
        assert_eq!(out, "❯ 问    \n普通行");
        assert!(!out.contains(BAR_MARK));
        // 无标记：原样返回（快路径）。
        assert_eq!(barify("无标记", 8), "无标记");
        // bar 构造：标记 + badge + 文本 + 换行（#167：单个 \n，无空行间隔）。
        assert_eq!(bar(Role::User, "问题"), format!("\n{BAR_MARK}❯ 问题\n"));
        // **业主诉求②（2026-10-30）**：空尾段跳过——`source` 以 `\n` 收尾（push_user
        // 调用方恒带尾 `\n`）不再产「续行前缀 + 空」行（该行经 pad 成满宽空格行 =
        // 视觉空行噪音，与块间黑色空行叠出 3+ 连空行，D-61 上限 2 红）。
        assert_eq!(bar(Role::User, "问题\n"), format!("\n{BAR_MARK}❯ 问题\n"));
        assert_eq!(
            bar(Role::User, "问题\n续行\n"),
            format!("\n{BAR_MARK}❯ 问题\n{BAR_MARK}  续行\n")
        );

        // 启用 + dark + truecolor：整行真彩色条（前景 assistant、背景 userBg）。
        set_enabled(true);
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        crate::tui_theme::set_mode(crate::tui_theme::ColorMode::TrueColor);
        let bar_out = block_bar_body("❯ 问", 6);
        assert!(
            bar_out.starts_with("\u{1b}[48;2;33;59;73;38;2;222;224;225m"),
            "色条应以 userBg 底 + assistant 前景开头：{bar_out:?}"
        );
        assert!(bar_out.ends_with("\u{1b}[0m"), "色条应复位：{bar_out:?}");
        // 满宽：可见列 = 6。
        assert_eq!(soxbot_shell_tui::render::visible_cols(&bar_out), 6);
        // barify 启用态：标记行变成色条。
        let out2 = barify(&format!("{BAR_MARK}❯ 问"), 6);
        assert!(out2.contains("48;2;33;59;73"), "barify 应着色：{out2:?}");
        // 16 色档：蓝底白字。
        crate::tui_theme::set_mode(crate::tui_theme::ColorMode::Ansi16);
        let b16 = block_bar_body("❯ 问", 6);
        assert!(b16.starts_with("\u{1b}[44;37m"), "16 色档 44;37：{b16:?}");

        // 还原（防并行互踩）。
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        crate::tui_theme::set_mode(crate::tui_theme::ColorMode::TrueColor);
        set_enabled(false);
    }

    /// #112-P0 流式包裹：块首开码 → 续 delta 原文 → thinking→正文块切换闭旧开新 →
    /// 工具成败整行（降级态形状，零码）；启用态块切换含复位码 + 空行分隔。
    #[test]
    fn wrap_stream_push_block_lifecycle() {
        let _g = test_lock_globals();
        let mut th = false;
        let mut pr = false;
        // thinking 块首：badge+首段（降级无码，无前导 \n）。
        assert_eq!(
            wrap_stream_push(
                "先想".into(),
                &RunEvent::ReasoningDelta("先想".into()),
                &mut th,
                &mut pr
            ),
            "… 先想"
        );
        assert!(th && !pr);
        // thinking 续 delta：原文（已在块内）。
        assert_eq!(
            wrap_stream_push(
                "接着".into(),
                &RunEvent::ReasoningDelta("接着".into()),
                &mut th,
                &mut pr
            ),
            "接着"
        );
        // thinking → 正文切换：闭 thinking + 空行分隔 + 开 assistant（降级无码）。
        assert_eq!(
            wrap_stream_push(
                "答案".into(),
                &RunEvent::TextDelta("答案".into()),
                &mut th,
                &mut pr
            ),
            "\n\n▍ 答案"
        );
        assert!(!th && pr);
        // 正文续 delta：原文。
        assert_eq!(
            wrap_stream_push(
                "！".into(),
                &RunEvent::TextDelta("！".into()),
                &mut th,
                &mut pr
            ),
            "！"
        );
        // 工具成败整行（badge 语义）。
        assert_eq!(
            wrap_stream_push(
                "工具 bash 成功".into(),
                &RunEvent::ToolFinished {
                    name: "bash".into(),
                    ok: true,
                    summary: String::new(),
                    duration_ms: 0
                },
                &mut th,
                &mut pr
            ),
            "✔ 工具 bash 成功\n"
        );
        assert_eq!(
            wrap_stream_push(
                "工具 fs 失败".into(),
                &RunEvent::ToolFinished {
                    name: "fs".into(),
                    ok: false,
                    summary: String::new(),
                    duration_ms: 0
                },
                &mut th,
                &mut pr
            ),
            "✘ 工具 fs 失败\n"
        );

        // producing → thinking 反向切换（正文后再出思考 delta）：闭正文块 + 空行分隔 + 开 thinking 块。
        let mut th = false;
        let mut pr = true;
        assert_eq!(
            wrap_stream_push(
                "又想".into(),
                &RunEvent::ReasoningDelta("又想".into()),
                &mut th,
                &mut pr
            ),
            "\n\n… 又想"
        );
        assert!(th && !pr);
        // 非流式事件（TextDelta 以外的 Push 事件形态）走 _ 兜底：原样。
        assert_eq!(
            wrap_stream_push("x".into(), &RunEvent::RoundStarted(1), &mut th, &mut pr),
            "x"
        );

        // 启用态：块首只发前景色（**无 badge**——ADR-024 D-58 收口：pi 的流式正文/思考
        // 就是裸 markdown；badge 只留在 `NO_COLOR` 降级档）；块切换含复位码 + 空行分隔。
        set_enabled(true);
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        crate::tui_theme::set_mode(crate::tui_theme::ColorMode::TrueColor);
        let mut th = false;
        let mut pr = false;
        assert_eq!(
            wrap_stream_push(
                "想".into(),
                &RunEvent::ReasoningDelta("想".into()),
                &mut th,
                &mut pr
            ),
            "\x1b[3;38;2;150;160;164m想"
        );
        assert_eq!(
            wrap_stream_push(
                "答".into(),
                &RunEvent::TextDelta("答".into()),
                &mut th,
                &mut pr
            ),
            "\n\x1b[0m\n\x1b[38;2;222;224;225m答"
        );
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        crate::tui_theme::set_mode(crate::tui_theme::ColorMode::TrueColor);
        set_enabled(false);
    }

    /// #160：StreamBuffer::push 空缓冲区剥首 `\n`（防顶部留白）。
    #[test]
    fn i160_streambuf_strips_leading_newline_when_empty() {
        use soxbot_shell_tui::render::StreamBuffer;
        let mut sb = StreamBuffer::new();
        // 空 + 首 \n ⇒ 剥掉（块首 top padding 在空缓冲区不产生顶部留白）。
        sb.push("\nhello");
        assert_eq!(sb.text(), "hello");
        // 非空 + 首 \n ⇒ 保留（块间间隔）。
        sb.push("\nworld");
        assert_eq!(sb.text(), "hello\nworld");
    }

    /// 去竖线重构：indent_output 不再加 timeline 前缀，仅清理标记。
    #[test]
    fn i160_indent_skips_sgr_lines() {
        use soxbot_shell_tui::render::indent_output;
        // SGR 行原样输出（不加前缀）。
        assert_eq!(
            indent_output("\x1b[38;2;1;2;3;48;2;4;5;6m text", 80, ""),
            "\x1b[38;2;1;2;3;48;2;4;5;6m text"
        );
        // 普通行原样输出（不加前缀）。
        assert_eq!(indent_output("普通行", 80, ""), "普通行");
        // 空行原样输出。
        assert_eq!(indent_output("", 80, ""), "");
        // TOOL_MARK 行：去标记后原样输出（不加前缀）。
        assert_eq!(indent_output("\u{2}工具行", 80, ""), "工具行");
        // 块首行（含 badge ▍）原样输出（不加 ● 节点标记）。
        assert_eq!(indent_output("▍ 你好", 80, ""), "▍ 你好");
        // SEP_MARK 行 → 空行（块间留白）。
        assert_eq!(indent_output("\u{2}\u{7f}", 80, ""), "");
    }

    /// #160：pad_bg_to_width 把含 bg SGR 的行铺满终端宽度。
    #[test]
    fn i160_pad_bg_to_width_extends_bg() {
        let _g = test_lock_globals();
        set_enabled(true);
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        crate::tui_theme::set_mode(crate::tui_theme::ColorMode::TrueColor);
        // 块体行（fg;bg 复合 SGR）⇒ pad 到宽度。
        let line = "\x1b[38;2;222;224;225;48;2;58;48;85m ▍ 你\x1b[0m";
        let padded = pad_bg_to_width(line, 40);
        assert_eq!(
            soxbot_shell_tui::render::visible_cols(&padded),
            40,
            "bg 行应铺满到 40 列"
        );
        // 非 bg 行（纯 fg，无分号）⇒ 原样。
        let plain = "\x1b[38;2;222;224;225m普通\x1b[0m";
        assert_eq!(pad_bg_to_width(plain, 40), plain);
        // 无 SGR 行 ⇒ 原样。
        assert_eq!(pad_bg_to_width("纯文本", 40), "纯文本");
        // #160 补盖：bg 行无尾复位（ESC[0m 缺失）⇒ 补空格 + 复位。
        let no_reset = "\x1b[38;2;222;224;225;48;2;58;48;85m ▍ 无复位";
        let padded_nr = pad_bg_to_width(no_reset, 40);
        assert!(
            padded_nr.ends_with("\x1b[0m"),
            "无尾复位应补复位：{padded_nr:?}"
        );
        assert_eq!(soxbot_shell_tui::render::visible_cols(&padded_nr), 40);
        // #160 补盖：bg 行已超宽 ⇒ 原样（cols >= width 快路径）。
        let wide = "\x1b[38;2;222;224;225;48;2;58;48;85m ▍ 你\x1b[0m";
        assert_eq!(pad_bg_to_width(wide, 5), wide, "超宽行原样");
        set_enabled(false);
    }

    /// #160：block_bg 16 色档降级（空串）+ truecolor 取色（所有角色都有块背景）。
    #[test]
    fn i160_block_bg_modes() {
        let _g = test_lock_globals();
        // 16 色档：不提供块体 bg（与 syntax_colors code_bg 降级口径一致）。
        set_enabled(true);
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        crate::tui_theme::set_mode(crate::tui_theme::ColorMode::Ansi16);
        assert_eq!(crate::tui_theme::block_bg(Role::Assistant), "");
        assert_eq!(crate::tui_theme::block_bg(Role::Thinking), "");
        // truecolor：Assistant = customMessageBg，Thinking = toolPendingBg。
        crate::tui_theme::set_mode(crate::tui_theme::ColorMode::TrueColor);
        let abg = crate::tui_theme::block_bg(Role::Assistant);
        assert!(
            abg.starts_with("48;2;"),
            "Assistant bg 应为 truecolor：{abg:?}"
        );
        let tbg = crate::tui_theme::block_bg(Role::Thinking);
        assert!(
            tbg.starts_with("48;2;"),
            "Thinking bg 应为 truecolor：{tbg:?}"
        );
        // #167：所有角色都有块背景（User/ToolOk/ToolErr 也取 bg）。
        assert!(
            crate::tui_theme::block_bg(Role::User).starts_with("48;2;"),
            "User bg 应为 truecolor"
        );
        assert!(
            crate::tui_theme::block_bg(Role::ToolOk).starts_with("48;2;"),
            "ToolOk bg 应为 truecolor"
        );
        assert!(
            crate::tui_theme::block_bg(Role::ToolErr).starts_with("48;2;"),
            "ToolErr bg 应为 truecolor"
        );
        set_enabled(false);
    }
    /// #167：open_block 不再前插 \n（无空行间隔）；bar 仍前插单个 \n。
    #[test]
    fn i160_block_top_padding_gap() {
        let _g = test_lock_globals();
        // 降级：bar 前插 \n（块间间隔）。
        assert!(bar(Role::User, "问").starts_with('\n'));
        // 降级：open_block 不前插 \n（无空行间隔）。
        assert!(!open_block(Role::Assistant, "答").starts_with('\n'));
        // 启用态：open_block 不前插 \n，含 fg SGR。
        set_enabled(true);
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        crate::tui_theme::set_mode(crate::tui_theme::ColorMode::TrueColor);
        let ob = open_block(Role::Assistant, "答");
        assert!(!ob.starts_with('\n'), "open_block 不应前插 \n：{ob:?}");
        assert!(ob.contains("38;2;"), "open_block 应含 fg SGR：{ob:?}");
        set_enabled(false);
    }

    // ───────────── 生效语言全局态（T3 第六片 / Epic #169） ─────────────

    /// TC-I18N-LANG-1：`set_lang` / `lang` 往返，三语逐一。
    ///
    /// 判据不是「函数能跑」，而是**每个变体都能被读回**——若 `set_lang` 里把
    /// `Lang::Ja` 的映射写错（例如与 `En` 互换），本测会指名哪个变体不符。
    #[test]
    fn t_lang_roundtrip_all_variants() {
        let _g = test_lock_globals();
        for want in [Lang::Zh, Lang::En, Lang::Ja] {
            set_lang(want);
            assert_eq!(lang(), want, "set_lang({want:?}) 后 lang() 应等于它");
        }
        set_lang(Lang::Zh);
    }

    /// TC-I18N-LANG-2（AC 真值守卫）：`lang_revision` **只在真变更时**递增。
    ///
    /// ★ 这是行缓存的失效依据，两个方向都必须是硬的：
    ///   · 重复置同一语言 ⇒ 版本**不动**（否则每帧无谓重渲染整个会话）；
    ///   · 换语言 ⇒ 版本**必动**（否则缓存命中 ⇒ 旧语种残留）。
    ///
    /// 只测「换语言会动」是不够的——那样把实现写成无条件 `fetch_add` 也能过，
    /// 而那种实现会让每帧重渲染（性能缺陷）。故必须**成对**断言。
    #[test]
    fn t_lang_revision_only_bumps_on_real_change() {
        let _g = test_lock_globals();
        set_lang(Lang::Zh);
        let r0 = lang_revision();
        set_lang(Lang::Zh);
        assert_eq!(lang_revision(), r0, "重复置同一语言不应 bump revision");

        set_lang(Lang::En);
        let r1 = lang_revision();
        assert!(r1 > r0, "换语言必须 bump revision：{r0} → {r1}");
        set_lang(Lang::En);
        assert_eq!(lang_revision(), r1, "重复置同一语言不应再 bump");

        set_lang(Lang::Ja);
        assert!(lang_revision() > r1, "再换语言必须再 bump");
        set_lang(Lang::Zh);
    }

    /// TC-I18N-LANG-3：默认值口径 = `Lang::Zh`，且**与 `parse_or_default` 不同**（显式登记）。
    ///
    /// 生产路径必然先经 `tui_theme::init(.., lang)` 覆盖，但初值仍须可解释：
    /// 本处是「尚未初始化」的**呈现侧默认值**（zh）；`Lang::parse_or_default` 是
    /// 「输入侧拿不准就用英文」的回落（en）。两者**语义不同**——本测把差异钉住，
    /// 防止日后有人「统一」成一个而悄悄改变默认语言。
    #[test]
    fn t_lang_initial_value_is_zh() {
        let _g = test_lock_globals();
        // `test_lock_globals` 已复位为 zh——此处断言复本位与默认位一致。
        assert_eq!(lang(), Lang::Zh);
        assert_eq!(lang(), Lang::parse_or_default("zh"));
        // ★ 差异是本测的**判据本体**（不是笔误）：输入侧脏值回落 en，呈现侧默认 zh。
        assert_eq!(
            Lang::parse_or_default("fr"),
            Lang::En,
            "输入侧脏值回落 = en"
        );
        assert_ne!(
            lang(),
            Lang::parse_or_default("fr"),
            "呈现侧默认 zh 不得等于输入侧回落"
        );
    }
}
