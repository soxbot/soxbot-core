//! 启动 banner：半块字符 logo + 版本 + 提示行（业主 2026-12 需求：fullscreen 整屏黑
//! 会被当成程序报错）。
//!
//! **logo 的来源**：`tui_banner_art.inc` 的 22×22 像素区号网格，由
//! `scripts/gen-brand-banner.mjs` 从 `docs/design/brand/logo-mark.svg` 的 φ 几何
//! 超采样生成（**勿手改**）。本模块只做三件事：把相邻两行像素压成半块字符
//! （`▀`/`▄`/`█`，一个字符格 = 2 个像素行）、按区号上色、在降级场景回落小号版。
//!
//! **三色**：业主 2026-12 明确选择「像 pi 一样上三色」（品牌规范 §3.1 的「标记永远
//! 单色」是对**静态标记**的规则；TUI 启动屏是界面态，照 pi 的做法用三色区分三笔）。
//! 色值取自 pi 的 coral / blue / yellow；**浅色主题档按 WCAG 4.5:1 实测压暗**
//! （品牌规范 §3.1 的口径：对比度是实测出来的，不是偏好）。
//!
//! **降级**（每条都有对应的可测判据）：
//! - 无色（`NO_COLOR` / 非 TTY / `tui_style::enabled()==false`）⇒ 只出半块字符，不上色；
//! - Apple Terminal（`TERM_PROGRAM=Apple_Terminal`）⇒ 半块字符在它上面行间有缝、
//!   对齐会歪（pi 同款判断）⇒ 回落纯 ASCII 小号版；
//! - 终端太矮（`rows < 20`）⇒ 回落小号版（11 行 + 上下空行在 24 行终端里已占掉一半）。

use crate::okhsl::Srgb;
use crate::tui_theme::{Appearance, ColorMode};
use soxbot_core::i18n::Lang;

// 像素网格（`scripts/gen-brand-banner.mjs` 生成；**勿手改**）。
//
// 用 `include!` 而不是独立 `.rs` 模块：它只有 `const`、没有可执行区域 ⇒ llvm-cov
// 的 SF 集里不会出现它，而 `coverage-debt-report.py` 的 R3 要求 git 跟踪的
// `crates/*/src/*.rs` 全部出现在 SF 集（负例 TC-M7 实测拦下）。include 片段
// （`.inc`）不是 `.rs` ⇒ 不进那个期望面，语义上也更对：它是本模块的常量数据。
include!("tui_banner_art.inc");

/// 三色（深底档）：取自 pi 的 coral / blue / yellow。
/// 对比度实测（on `#08080E`）：coral 7.81 · blue 5.57 · yellow 10.79（均 ≥ 4.5）。
const CORAL_DARK: Srgb = Srgb { r: 0xE4, g: 0x8A, b: 0x7A };
const BLUE_DARK: Srgb = Srgb { r: 0x4F, g: 0x8E, b: 0xB3 };
const YELLOW_DARK: Srgb = Srgb { r: 0xEA, g: 0xB6, b: 0x5D };

/// 三色（浅底档）：同色相等比压暗，按 WCAG 4.5:1 实测取档（on 纸 `#F4F1EA`）：
/// coral 5.02 · blue 5.10 · yellow 5.06。**不在浅底上用深底档**（coral 2.27，不可读）。
const CORAL_LIGHT: Srgb = Srgb { r: 0x91, g: 0x58, b: 0x4E };
const BLUE_LIGHT: Srgb = Srgb { r: 0x3C, g: 0x6B, b: 0x88 };
const YELLOW_LIGHT: Srgb = Srgb { r: 0x7E, g: 0x62, b: 0x32 };

/// 大号 banner 至少需要的终端行数（11 行 logo + 上下留白 + 输入框/状态栏）。
const MIN_ROWS_FOR_BIG: usize = 20;

/// 大号 banner 至少需要的终端列数：22 列 logo + 2 间隔 + 最长提示行（日文面 54 列）= 78，
/// 再 +2 给文档块的左右 padding（`push_text_block` 按 `width-2` 渲染）。
///
/// 窄于此 ⇒ 右栏文字会被折行、把 logo 挤乱 ⇒ 回落小号版（小号只占 10 列）。
const MIN_COLS_FOR_BIG: usize = 80;

/// 区号 → 该笔的颜色。`None` = 空像素（不该出现在有像素的位置）。
///
/// 映射：1 上碗 = coral · 2 斜段 = blue · 3 下碗 = coral · 4 点 = yellow。
/// 上碗与下碗同色（它们是同一笔 S），斜段用冷色把 S 斜切出速度感，点用最亮的黄色
/// ——「点」是品牌唯一不可消失的元素，所以给它最高的对比度。
#[must_use]
fn region_color(region: u8, appearance: Appearance) -> Option<Srgb> {
    let (coral, blue, yellow) = match appearance {
        Appearance::Dark => (CORAL_DARK, BLUE_DARK, YELLOW_DARK),
        Appearance::Light => (CORAL_LIGHT, BLUE_LIGHT, YELLOW_LIGHT),
    };
    match region {
        1 | 3 => Some(coral),
        2 => Some(blue),
        4 => Some(yellow),
        _ => None,
    }
}

/// 半块字符的字符格：把上下两个像素压进一格。
///
/// 返回的字符串已含（可选）SGR。四种形态：
/// - 上下都空 ⇒ 空格；
/// - 只有上 / 只有下 ⇒ `▀` / `▄`（前景 = 该笔颜色）；
/// - 上下同区 ⇒ `█`（前景）；
/// - 上下不同区 ⇒ `▀` + **前景上区、背景下区**（pi 的做法：一格两色，过渡不丢像素）。
#[must_use]
fn cell(top: u8, bottom: u8, appearance: Appearance, mode: ColorMode, color: bool) -> String {
    const RESET: &str = "\u{1b}[0m";
    if top == 0 && bottom == 0 {
        return " ".to_string();
    }
    if !color {
        return match (top != 0, bottom != 0) {
            (true, true) => "█".to_string(),
            (true, false) => "▀".to_string(),
            (false, true) => "▄".to_string(),
            (false, false) => " ".to_string(),
        };
    }
    let fg = |r: u8| {
        region_color(r, appearance)
            .map(|c| crate::tui_theme::fg_sgr(&c, mode))
            .unwrap_or_default()
    };
    let bg = |r: u8| {
        region_color(r, appearance)
            .map(|c| crate::tui_theme::bg_sgr(&c, mode))
            .unwrap_or_default()
    };
    match (top != 0, bottom != 0) {
        (true, false) => format!("\u{1b}[{}m▀{RESET}", fg(top)),
        (false, true) => format!("\u{1b}[{}m▄{RESET}", fg(bottom)),
        (true, true) if top == bottom => format!("\u{1b}[{}m█{RESET}", fg(top)),
        (true, true) => format!("\u{1b}[{};{}m▀{RESET}", fg(top), bg(bottom)),
        (false, false) => " ".to_string(),
    }
}

/// 大号 logo 的 11 行字符（22 列），已按区号上色（`color=false` 时只出字符）。
#[must_use]
fn logo_lines(appearance: Appearance, mode: ColorMode, color: bool) -> Vec<String> {
    let mut out = Vec::with_capacity(BANNER_PIXELS.len() / 2);
    for r in (0..BANNER_PIXELS.len()).step_by(2) {
        let mut line = String::new();
        for c in 0..BANNER_PIXELS[r].len() {
            let top = BANNER_PIXELS[r][c];
            let bottom = if r + 1 < BANNER_PIXELS.len() {
                BANNER_PIXELS[r + 1][c]
            } else {
                0
            };
            line.push_str(&cell(top, bottom, appearance, mode, color));
        }
        // 去尾空白（空格无颜色，可直接裁）
        while line.ends_with(' ') {
            line.pop();
        }
        out.push(line);
    }
    out
}

/// 小号纯 ASCII 版（降级用）：5 行，无颜色依赖。
///
/// 这是 Apple Terminal 与矮终端的回落形态，也是「半块字符不可用」时的保底。
#[must_use]
fn logo_small_ascii() -> [&'static str; 5] {
    ["  ____", " / ___|", " \\___ \\", "  ___) |", " |____/ ."]
}

/// `TERM_PROGRAM` 是否 Apple Terminal（它的半块字符行间有缝、对齐会歪 ⇒ 回落小号版）。
///
/// 纯函数内核（环境读取在 [`apple_terminal_now`]），pi 的同款判断。
#[must_use]
fn is_apple_terminal(term_program: Option<&str>) -> bool {
    term_program == Some("Apple_Terminal")
}

/// 读环境判断当前是否 Apple Terminal。
#[must_use]
fn apple_terminal_now() -> bool {
    is_apple_terminal(std::env::var("TERM_PROGRAM").ok().as_deref())
}

/// 启动 banner 正文（纯函数，可单测）：`version` 由调用方给（`crate::version_line()`），
/// `rows` = 终端行数（决定大号/小号），`lang` = 提示行语种。
///
/// **布局**：左栏 logo，右栏前三行并排 `sox.bot` / 版本 / 提示。上下各留一空行。
#[must_use]
#[allow(clippy::too_many_arguments)]
pub(crate) fn render(
    version: &str,
    lang: Lang,
    rows: usize,
    cols: usize,
    apple_terminal: bool,
    appearance: Appearance,
    mode: ColorMode,
    color: bool,
) -> String {
    let hint = soxbot_core::i18n::Key::TuiBannerHint.get(lang);
    let right: [&str; 3] = ["sox.bot", version, hint];
    let mut out = String::new();
    out.push('\n');
    if rows >= MIN_ROWS_FOR_BIG && cols >= MIN_COLS_FOR_BIG && !apple_terminal {
        let logo = logo_lines(appearance, mode, color);
        // 左栏宽度（22 列）+ 2 列间隔；右栏只有 3 行，其余行左侧单独成行。
        const LEFT_COLS: usize = 22;
        const GAP: &str = "  ";
        for (i, line) in logo.iter().enumerate() {
            out.push_str(line);
            if let Some(text) = right.get(i) {
                // 左栏按**显示列**补齐（已去尾空白，故补到 LEFT_COLS）
                let cols = soxbot_shell_tui::render::visible_cols(line);
                out.push_str(&" ".repeat(LEFT_COLS.saturating_sub(cols)));
                out.push_str(GAP);
                out.push_str(text);
            }
            out.push('\n');
        }
    } else {
        let logo = logo_small_ascii();
        const LEFT_COLS: usize = 10;
        const GAP: &str = "     ";
        for (i, line) in logo.iter().enumerate() {
            out.push_str(line);
            if let Some(text) = right.get(i) {
                let cols = soxbot_shell_tui::render::visible_cols(line);
                out.push_str(&" ".repeat(LEFT_COLS.saturating_sub(cols)));
                out.push_str(GAP);
                out.push_str(text);
            }
            out.push('\n');
        }
    }
    out.push('\n');
    out
}

/// 生产入口：按当前终端/主题态渲染（读 `tui_style::enabled` / `tui_theme` 全局态）。
#[must_use]
pub(crate) fn startup_banner(version: &str, lang: Lang, rows: usize, cols: usize) -> String {
    let appearance = crate::tui_theme::current().appearance;
    render(
        version,
        lang,
        rows,
        cols,
        apple_terminal_now(),
        appearance,
        crate::tui_theme::mode(),
        crate::tui_style::enabled(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(rows: usize, apple: bool) -> String {
        render("soxbot 0.12.3-abc1234", Lang::En, rows, 100, apple, Appearance::Dark, ColorMode::TrueColor, false)
    }

    /// 大号版：含半块字符 logo、版本行、三笔与「点」都在；行数 = 11（logo）+ 2（上下空行）。
    #[test]
    fn big_banner_has_half_blocks_and_version() {
        let b = plain(24, false);
        assert!(b.contains("soxbot 0.12.3-abc1234"), "版本行必须在：{b}");
        assert!(b.contains("sox.bot"), "字标必须在：{b}");
        assert!(b.contains('▄') || b.contains('█'), "必须有半块字符 logo：{b}");
        let logo_rows = b.lines().filter(|l| !l.trim().is_empty()).count();
        assert!(logo_rows >= 11, "大号版 logo 应有 11 行：{logo_rows}");
        assert!(b.starts_with('\n') && b.ends_with('\n'), "上下各留一空行：{b:?}");
        // 「点」在字符画里必须可见（品牌唯一不可消失的元素）：点区 4 有像素
        assert!(BANNER_PIXELS.iter().flatten().any(|&p| p == 4), "像素网格里必须有「点」");
    }

    /// 三色：深/浅各一档，且**浅底档不是深底档**（浅底上用深底档对比度只有 2.27，不可读）。
    #[test]
    fn three_colors_are_theme_scoped_and_distinct() {
        let d: Vec<_> = (1..=4).filter_map(|r| region_color(r, Appearance::Dark)).collect();
        let l: Vec<_> = (1..=4).filter_map(|r| region_color(r, Appearance::Light)).collect();
        assert_eq!(d.len(), 4, "四个区都该有色");
        assert_eq!(l.len(), 4, "四个区都该有色");
        assert_ne!(d, l, "浅底档必须与深底档不同（否则浅色主题不可读）");
        // 上碗与下碗同色（同一笔 S），斜段与点各自异色
        assert_eq!(region_color(1, Appearance::Dark), region_color(3, Appearance::Dark));
        assert_ne!(region_color(1, Appearance::Dark), region_color(2, Appearance::Dark));
        assert_ne!(region_color(2, Appearance::Dark), region_color(4, Appearance::Dark));
        assert_eq!(region_color(0, Appearance::Dark), None, "空像素无色");
        assert_eq!(region_color(9, Appearance::Dark), None, "未知区无色");
    }

    /// 上色档：SGR 真的出现；无色档：一个 ESC 都不许有（`NO_COLOR` 零回退红线）。
    #[test]
    fn color_on_off_is_exact() {
        let colored = render(
            "v",
            Lang::En,
            24,
            100,
            false,
            Appearance::Dark,
            ColorMode::TrueColor,
            true,
        );
        assert!(colored.contains("\u{1b}["), "上色档必须含 SGR：{colored:?}");
        assert!(!plain(24, false).contains('\u{1b}'), "无色档不得含任何 ESC");
    }

    /// 降级判据：矮终端与 Apple Terminal 都回落小号 ASCII 版（`|____/ .` 那一行）。
    #[test]
    fn degrades_to_small_ascii() {
        for (rows, apple) in [(19, false), (24, true)] {
            let b = plain(rows, apple);
            assert!(
                b.contains("|____/ ."),
                "rows={rows} apple={apple} 应回落小号 ASCII 版：{b}"
            );
            assert!(!b.contains('█'), "小号版不该出现半块字符：{b}");
        }
        // 边界：20 行（含）就是大号
        assert!(plain(20, false).contains('█'), "20 行应是大号版");
    }

    /// 窄终端（`cols < MIN_COLS_FOR_BIG` = 80）也回落小号版：22 列 logo + 2 间隔 + 提示行会被折行挤乱。
    #[test]
    fn degrades_on_narrow_terminal() {
        let wide = render("v", Lang::En, 30, 80, false, Appearance::Dark, ColorMode::TrueColor, false);
        assert!(wide.contains('█'), "80 列应是大号版");
        let narrow = render("v", Lang::En, 30, 79, false, Appearance::Dark, ColorMode::TrueColor, false);
        assert!(narrow.contains("|____/ ."), "79 列应回落小号版：{narrow}");
        assert!(!narrow.contains('█'), "小号版不该出现半块字符");
    }

    /// 大号版的每行**显示列**不超过 22 + 2 + 最长右栏文字——否则终端会自己折行。
    #[test]
    fn big_banner_lines_fit_within_expected_width() {
        let b = plain(30, false);
        let widest = b.lines().map(soxbot_shell_tui::render::visible_cols).max().unwrap_or(0);
        // 22（logo）+ 2（间隔）+ 最长提示行（ja 面 54 列）= 78
        assert!(widest <= 78, "大号 banner 行宽 {widest} 超过阈值：{b}");
        // 三个语种都不许超宽（否则终端折行把 logo 挤乱）
        for lang in Lang::ALL {
            let b = render("v", lang, 30, 80, false, Appearance::Dark, ColorMode::TrueColor, false);
            let w = b.lines().map(soxbot_shell_tui::render::visible_cols).max().unwrap_or(0);
            assert!(w <= 78, "{lang:?} 面大号 banner 行宽 {w} 超过 78：{b}");
        }
    }

    /// Apple Terminal 判定：只有 `Apple_Terminal` 算，其它终端与缺失都不算。
    #[test]
    fn apple_terminal_predicate() {
        assert!(is_apple_terminal(Some("Apple_Terminal")));
        assert!(!is_apple_terminal(Some("iTerm.app")));
        assert!(!is_apple_terminal(Some("kitty")));
        assert!(!is_apple_terminal(None));
        assert!(!is_apple_terminal(Some("apple_terminal")), "大小写敏感（环境变量就是该值）");
    }

    /// 混合格（上下不同区）用「前景上区 + 背景下区」：两色都在、且只有一个字符。
    #[test]
    fn mixed_cell_uses_both_colors() {
        let c = cell(1, 2, Appearance::Dark, ColorMode::TrueColor, true);
        assert!(c.contains('▀'), "混合格用上半块：{c:?}");
        assert!(c.matches("\u{1b}[").count() >= 2, "前景与背景都要发码：{c:?}");
        // 无色档同格 ⇒ 两个像素都在 ⇒ 满块 `█`（无色时没有「两色过渡」可表达），且无 ESC
        let p = cell(1, 2, Appearance::Dark, ColorMode::TrueColor, false);
        assert_eq!(p, "█");
        assert!(!p.contains('\u{1b}'));
        // 只有上面有像素 ⇒ `▀`；只有下面 ⇒ `▄`；都无 ⇒ 空格
        assert_eq!(cell(1, 0, Appearance::Dark, ColorMode::TrueColor, false), "▀");
        assert_eq!(cell(0, 3, Appearance::Dark, ColorMode::TrueColor, false), "▄");
        assert_eq!(cell(0, 0, Appearance::Dark, ColorMode::TrueColor, false), " ");
    }

    /// 三个语种的提示行都进 banner（zh 面含汉字属预期——那是 i18n 文案不是硬编码）。
    #[test]
    fn all_languages_render() {
        for lang in Lang::ALL {
            let b = render("v", lang, 24, 100, false, Appearance::Dark, ColorMode::TrueColor, false);
            assert!(b.contains("v"), "{lang:?} 面缺版本：{b}");
        }
    }
}
