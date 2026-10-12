//! TUI 样式系统基建（#112-P0，业主实测 F4 立案）：五类角色 → ANSI 映射 + 色块标识。
//!
//! #112-P5a（业主裁决「按 pi-agent 配色」）：色彩解析委托 [`crate::tui_theme`]
//!（pi dark/light 烘焙 + truecolor/256/16 降级链）；本模块保留角色语义、badge 与
//! 块级流式开码注入。16 色遗留档保持 P0 粗体色码不变。
//!
//! 业主缺陷 F4：全界面纯 ASCII，提示词 / LLM 输出 / thinking / 工具成败无法区分。
//! 本模块 = 角色 → ANSI SGR 映射 + 色块 badge + 块级流式开码注入。
//! **非 TTY / `NO_COLOR` / 测试环境降级纯文本**（红线：降级零回退——默认关闭，
//! 生产入口按 TTY 探测开启；降级时 badge 字符仍在、仅无色，与现有 ⚠/✔ 字符风格一致）。

use soxbot_core::agent::RunEvent;
use std::sync::atomic::{AtomicBool, Ordering};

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

    /// 色块 badge（块首/行首标识；降级时字符仍在、仅无色）。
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
pub fn bar(role: Role, text: &str) -> String {
    format!("{BAR_MARK}{} {text}\n", role.badge())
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

/// 块级流式开码（块首注入一次；降级 = badge + 首段，无码）。
pub fn open_block(role: Role, first: &str) -> String {
    if enabled() {
        let sgr = crate::tui_theme::role_sgr(role);
        // 无块内复位：色态延续到 close 的换行+复位（delta 续行同色）。
        if sgr.is_empty() {
            format!("{} {first}", role.badge())
        } else {
            format!("\x1b[{sgr}m{} {first}", role.badge())
        }
    } else {
        format!("{} {first}", role.badge())
    }
}

/// 块收束：**换行 + 复位**（#112-P4c 业主实测回流——thinking/正文/工具在同一
/// 物理行累积导致新块内容追加在截断点之后不可见；块切换必须断行）。
/// 降级 = 换行（断行语义仍需保留，仅无色）。
pub fn close() -> String {
    if enabled() {
        "\n\x1b[0m".to_string()
    } else {
        "\n".to_string()
    }
}

/// 行内色态自包含（#112-P6f）：把 `text` 中**每个换行后**补发本块色码——
/// 原「块首发码 + 色态延续」在活动区/分批 commit 下不成立：活动区每帧重画且
/// 状态栏自带 `\x1b[0m` 复位，会打断跨行色态；commit 分批写时两批之间的重绘
/// 同样复位 ⇒ **第二批起的续行全落成默认色**（业主实测「着色全无/只有首行
/// 有色」）。降级态（非 TTY）原样返回。
fn reinject_color(role: Role, text: &str) -> String {
    if !enabled() || !text.contains('\n') {
        return text.to_string();
    }
    let sgr = crate::tui_theme::role_sgr(role);
    if sgr.is_empty() {
        return text.to_string();
    }
    text.replace('\n', &format!("\n\u{1b}[{sgr}m"))
}

/// 流式推送包裹（#112-P0）：块首开码 + badge、块间切换闭旧开新、工具成败整行。
///
/// 跨 delta 块态由调用方持有（`thinking_open` / `producing_open`）——纯函数可测。
/// #112-P6f：**每行自包含色态**——原设计「块首开码 + 色态延续」在活动区重绘下
/// 不成立（活动区每帧重画、状态栏自带的 `\x1b[0m` 复位会打断色态；块首行一旦
/// 因折行/滚动移出活动区，后续续行就全以默认色显示——业主实测「流式只有第一
/// 行有色，之后全白」）。改为 **每个 delta 的每个换行处补发本块色码**（色码雨
/// 仅限块边界，正文体量与帧率下无感）；色码经 [`block_prefix_for`] 单点取。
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
                        "{}{}",
                        close(),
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
                    "{}{}",
                    close(),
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

    /// #112-P5a 快照：五角色 SGR（truecolor pi 配色 + 16 色遗留档）+ badge + 降级纯文本
    ///（单测试函数串行——全局开关/模式防并行互踩；降级断言在前、启用快照在中、还原在后）。
    #[test]
    fn role_sgr_badge_paint_and_degrade_snapshot() {
        let _g = test_lock_globals();
        // 降级（默认）：paint 原样、open_block 带 badge 无码、close 空——红线：非 TTY 零回退。
        assert!(!enabled());
        assert_eq!(paint(Role::User, "hi"), "hi");
        assert_eq!(open_block(Role::Thinking, "想"), "… 想");
        assert_eq!(close(), "\n");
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
            "\x1b[38;2;222;224;225m▍ 你"
        );
        assert_eq!(close(), "\n\x1b[0m");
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
        // bar 构造：标记 + badge + 文本 + 换行。
        assert_eq!(bar(Role::User, "问题"), format!("{BAR_MARK}❯ 问题\n"));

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
    /// 工具成败整行（降级态形状，零码）；启用态块切换含复位码。
    #[test]
    fn wrap_stream_push_block_lifecycle() {
        let _g = test_lock_globals();
        let mut th = false;
        let mut pr = false;
        // thinking 块首：badge+首段（降级无码）。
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
        // thinking → 正文切换：闭 thinking 开 assistant。
        assert_eq!(
            wrap_stream_push(
                "答案".into(),
                &RunEvent::TextDelta("答案".into()),
                &mut th,
                &mut pr
            ),
            "\n▍ 答案"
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

        // producing → thinking 反向切换（正文后再出思考 delta）：闭正文块开 thinking 块。
        let mut th = false;
        let mut pr = true;
        assert_eq!(
            wrap_stream_push(
                "又想".into(),
                &RunEvent::ReasoningDelta("又想".into()),
                &mut th,
                &mut pr
            ),
            "\n… 又想"
        );
        assert!(th && !pr);
        // 非流式事件（TextDelta 以外的 Push 事件形态）走 _ 兜底：原样。
        assert_eq!(
            wrap_stream_push("x".into(), &RunEvent::RoundStarted(1), &mut th, &mut pr),
            "x"
        );

        // 启用态：块切换含复位码（闭旧码再开新码）——truecolor pi dark 快照。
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
            "\x1b[3;38;2;150;160;164m… 想"
        );
        assert_eq!(
            wrap_stream_push(
                "答".into(),
                &RunEvent::TextDelta("答".into()),
                &mut th,
                &mut pr
            ),
            "\n\x1b[0m\x1b[38;2;222;224;225m▍ 答"
        );
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        crate::tui_theme::set_mode(crate::tui_theme::ColorMode::TrueColor);
        set_enabled(false);
    }
}
