//! 主题系统（#112-P5a，业主裁决「TUI 按 pi-agent 配色」1+2+3 档）。
//!
//! pi-agent dark/light 主题烘焙值（node + pi-tui okhslColor 现算，见 `okhsl.rs` 测试锚点）
//! + 色彩降级链：**truecolor → 256 色 → 16 色 → 关闭**（非 TTY / `NO_COLOR` 红线不变，
//! 见 `tui_style`）。`/theme` 切换热生效（#112-P5b：全局 Arc 原子替换 + 盘上持久化）。
//!
//! 角色映射（pi token → soxbot 五角色 + 扩展 token）：
//! user=mdLink 蓝、assistant=text 正文色、thinking=thinkingText 石板灰、
//! tool_ok=success 绿、tool_err=error 红、muted/dim/warning/accent 供状态行扩展。

use crate::okhsl::Srgb;
use crate::pi_theme::ThemeError;
use soxbot_core::i18n::{Key, Lang};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, RwLock};

/// 主题明暗外观（决定 16 色档与降级语义）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Appearance {
    Dark,
    Light,
}

/// 色彩模式（降级链档位）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorMode {
    /// 24-bit 真彩（COLORTERM=truecolor/24bit）。
    TrueColor,
    /// 256 色（TERM 含 256color；RGB → 最近调色板项）。
    Ansi256,
    /// 16 色（裸 SGR 遗留档；角色 → 现行粗体色码不变）。
    Ansi16,
}

impl ColorMode {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Ansi256,
            2 => Self::Ansi16,
            _ => Self::TrueColor,
        }
    }
    fn to_u8(self) -> u8 {
        match self {
            Self::TrueColor => 0,
            Self::Ansi256 => 1,
            Self::Ansi16 => 2,
        }
    }
}

/// 主题：pi token **全表**（`crate::pi_theme::TOKEN_NAMES` 56 项，dark/light 逐字照抄
/// pi JSON）+ 兼容字段（由全表派生，供 5 角色面与旧调用点直取）。
///
/// `None` = 终端默认色（渲染时不加码）。
#[derive(Debug, Clone)]
pub struct Theme {
    pub name: String,
    pub appearance: Appearance,
    /// pi token 全表（`None` = 终端默认色 / 缺项）。★#136 TUI-2 起为**唯一真源**，
    /// 兼容字段（`user`/`muted`/…）由它派生——旧代码只挑 9 个 token，状态栏/工具块/
    /// markdown/思考档位各自需要别的 token（`dim`/`borderMuted`/`toolSuccessBg`/…）。
    tokens: std::collections::BTreeMap<&'static str, Option<Srgb>>,
    /// 用户提示词（pi userMessage 蓝系）。
    pub user: Option<Srgb>,
    /// 用户提示词**色条底色**（#112-P6j 业主拍板「蓝色底白字」）：整行满宽背景。
    pub user_bg: Option<Srgb>,
    /// 助手正文（pi text 正文色）。
    pub assistant: Option<Srgb>,
    /// 思考（pi thinkingText 石板灰；渲染附 faint 2;）。
    pub thinking: Option<Srgb>,
    /// 工具成功（pi success 绿）。
    pub tool_ok: Option<Srgb>,
    /// 工具失败（pi error 红）。
    pub tool_err: Option<Srgb>,
    /// 次要文本（pi muted）。
    pub muted: Option<Srgb>,
    /// 弱化文本（pi dim）。
    pub dim: Option<Srgb>,
    /// 警示（pi warning 黄）。
    pub warning: Option<Srgb>,
    /// 强调（pi accent 紫）。
    pub accent: Option<Srgb>,
}

#[cfg(test)]
const fn rgb(r: u8, g: u8, b: u8) -> Option<Srgb> {
    Some(Srgb { r, g, b })
}

/// 内置主题（dark / light）：**从 pi 全表派生**（#136 TUI-2）。
///
/// 兼容字段（`user`=mdLink、`user_bg`=userMessageBg、`assistant`=text、
/// `thinking`=thinkingText、`tool_ok`=success、`tool_err`=error、`muted`/`dim`/
/// `warning`/`accent` 同名）——取值与旧烘焙表**逐位一致**（既有测试锚定）。
/// 未知主题名 ⇒ 落 dark（与旧 `_ =>` 分支同义）。
#[must_use]
pub fn built_in(name: &str) -> Theme {
    let p = crate::pi_theme::built_in(name)
        .or_else(|| crate::pi_theme::built_in("dark"))
        .expect("pi 内置 dark 表必须存在");
    let appearance = if p.appearance == "light" {
        Appearance::Light
    } else {
        Appearance::Dark
    };
    let g = |k: &str| p.token(k);
    Theme {
        name: p.name.to_string(),
        appearance,
        tokens: p.tokens.clone(),
        user: g("mdLink"),
        user_bg: g("userMessageBg"),
        assistant: g("text"),
        thinking: g("thinkingText"),
        tool_ok: g("success"),
        tool_err: g("error"),
        muted: g("muted"),
        dim: g("dim"),
        warning: g("warning"),
        accent: g("accent"),
    }
}

/// 主题 token 查询（#136 TUI-2）：**pi 全表优先**。
///
/// ① `name` 是 pi token 名（`dim`/`toolSuccessBg`/`mdHeading`/`thinkingXhigh`…）⇒ 查表；
/// ② soxbot 短别名（`ok`/`err`/`thinking`/`user`）⇒ 映射到 pi 名后再查；
/// ③ 表里没有（system / 自定义主题的缺项）⇒ **回退兼容字段**（旧行为不破）。
#[must_use]
pub fn token_of(t: &Theme, name: &str) -> Option<Srgb> {
    let pi_name = match name {
        "ok" => "success",
        "err" => "error",
        "thinking" => "thinkingText",
        "user" => "mdLink",
        "userBg" => "userMessageBg",
        other => other,
    };
    if let Some(v) = t.tokens.get(pi_name) {
        return *v;
    }
    match name {
        "muted" => t.muted,
        "dim" => t.dim,
        "warning" => t.warning,
        "accent" => t.accent,
        "text" => t.assistant,
        "ok" | "success" => t.tool_ok,
        "err" | "error" => t.tool_err,
        "thinking" => t.thinking,
        "user" => t.user,
        "userBg" => t.user_bg,
        _ => None,
    }
}

// ── 全局态：主题（热替换 Arc）+ 色彩模式 ──────────────────────────────

static THEME: std::sync::OnceLock<RwLock<Arc<Theme>>> = std::sync::OnceLock::new();

fn theme_cell() -> &'static RwLock<Arc<Theme>> {
    THEME.get_or_init(|| RwLock::new(Arc::new(built_in("dark"))))
}

/// 当前主题（每次渲染调用即读——热生效）。
#[must_use]
pub fn current() -> Arc<Theme> {
    theme_cell()
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// **#142 DOC-6**：呈现态版本号——主题或色彩模式一变即变，作为**行缓存的失效键**
/// （`TuiDocument` 的源文本没变但主题变了 ⇒ 渲染结果必须重算）。
static REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// 呈现态版本号（行缓存用）。
#[must_use]
pub fn revision() -> u64 {
    REVISION.load(Ordering::SeqCst)
}

fn bump_revision() {
    REVISION.fetch_add(1, Ordering::SeqCst);
}

/// 安装主题（`/theme` 热切换入口；下一次渲染即用新色）。
pub fn install(t: Theme) {
    *theme_cell()
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::new(t);
    bump_revision();
}

static MODE: AtomicU8 = AtomicU8::new(0);

/// 当前色彩模式。
#[must_use]
pub fn mode() -> ColorMode {
    ColorMode::from_u8(MODE.load(Ordering::SeqCst))
}

/// 设置色彩模式（测试显式置位；生产走 [`detect_mode`]）。
pub fn set_mode(m: ColorMode) {
    MODE.store(m.to_u8(), Ordering::SeqCst);
    bump_revision();
}

/// 降级链探测：COLORTERM（truecolor/24bit/color）→ TERM 256color → 16 色。
#[must_use]
pub fn detect_mode() -> ColorMode {
    parse_mode(
        std::env::var("COLORTERM").ok().as_deref(),
        std::env::var("TERM").ok().as_deref(),
    )
}

/// 降级链纯解析（可测）：COLORTERM=truecolor/24bit/color ⇒ 真彩；
/// 否则 TERM 含 256color ⇒ 256 色；否则 16 色遗留档。
#[must_use]
pub fn parse_mode(colorterm: Option<&str>, term: Option<&str>) -> ColorMode {
    if let Some(ct) = colorterm
        && matches!(ct, "truecolor" | "24bit" | "color")
    {
        return ColorMode::TrueColor;
    }
    if let Some(t) = term
        && t.contains("256color")
    {
        return ColorMode::Ansi256;
    }
    ColorMode::Ansi16
}

// ── 256 色近似 ────────────────────────────────────────────────────────

/// 256 调色板第 i 项的 RGB（16-231 6×6×6 立方 + 232-255 24 级灰；基础 16 色
/// 因终端自定义不可靠，近似搜索只扫 16..=255）。
fn ansi256_rgb(i: u32) -> Srgb {
    match i {
        16..=231 => {
            let v = i - 16;
            let step = [0u8, 95, 135, 175, 215, 255];
            Srgb {
                r: step[(v / 36) as usize],
                g: step[((v / 6) % 6) as usize],
                b: step[(v % 6) as usize],
            }
        }
        _ => {
            let g = (8 + (i - 232) * 10) as u8;
            Srgb { r: g, g, b: g }
        }
    }
}

/// RGB → 最近 256 调色板项（欧氏距离；只扫 16..=255——基础 16 色终端自绘不可靠）。
#[must_use]
pub fn ansi256_nearest(c: &Srgb) -> u8 {
    let mut best = 16u8;
    let mut best_d = f64::MAX;
    for i in 16..=255u32 {
        let p = ansi256_rgb(i);
        let d = (f64::from(p.r) - f64::from(c.r)).powi(2)
            + (f64::from(p.g) - f64::from(c.g)).powi(2)
            + (f64::from(p.b) - f64::from(c.b)).powi(2);
        if d < best_d {
            best_d = d;
            best = i as u8;
        }
    }
    best
}

// ── 角色 → SGR ────────────────────────────────────────────────────────

/// 前景色 SGR 参数串（16 色档走遗留表，返回空）。
#[must_use]
pub fn fg_sgr(c: &Srgb, m: ColorMode) -> String {
    match m {
        ColorMode::TrueColor => format!("38;2;{};{};{}", c.r, c.g, c.b),
        ColorMode::Ansi256 => format!("38;5;{}", ansi256_nearest(c)),
        ColorMode::Ansi16 => String::new(), // 16 色档走遗留表，不逐角色现算
    }
}

/// 背景色 SGR 参数串（#112-P6j 用户色条用；16 色档返回空——调用方走 44）。
#[must_use]
pub fn bg_sgr(c: &Srgb, m: ColorMode) -> String {
    match m {
        ColorMode::TrueColor => format!("48;2;{};{};{}", c.r, c.g, c.b),
        ColorMode::Ansi256 => format!("48;5;{}", ansi256_nearest(c)),
        ColorMode::Ansi16 => String::new(),
    }
}

/// 角色 → SGR 参数串（空 = 不加码）。truecolor/256 档按当前主题取色，
/// thinking 附斜体（3;）维持层级（#112-P6k 业主拍板「灰 + 斜体」）；
/// 16 色档走遗留表（P0 粗体色码保留）。
#[must_use]
pub fn role_sgr(role: crate::tui_style::Role) -> String {
    let m = mode();
    if m == ColorMode::Ansi16 {
        return role.legacy_sgr().to_string();
    }
    let t = current();
    let c = match role {
        crate::tui_style::Role::User => t.user,
        crate::tui_style::Role::Assistant => t.assistant,
        crate::tui_style::Role::Thinking => t.thinking,
        crate::tui_style::Role::ToolOk => t.tool_ok,
        crate::tui_style::Role::ToolErr => t.tool_err,
    };
    let italic = matches!(role, crate::tui_style::Role::Thinking);
    match c {
        Some(c) => {
            let fg = fg_sgr(&c, m);
            if italic && !fg.is_empty() {
                format!("3;{fg}")
            } else if italic {
                "3".to_string()
            } else {
                fg
            }
        }
        None => if italic { "3" } else { "" }.to_string(),
    }
}

/// 色条 SGR（#112-P6j）：返回 `(前景, 背景)` 参数串——前景取主题 `assistant`
///（暗底下的高对比文字色，保证“白字”可读），背景取 `user_bg`。16 色档
/// 退化为 `("37", "44")`（白字蓝底，不依赖真彩）。
#[must_use]
pub fn block_sgr(role: crate::tui_style::Role) -> (String, String) {
    if !matches!(role, crate::tui_style::Role::User) {
        return (String::new(), String::new());
    }
    let m = mode();
    if m == ColorMode::Ansi16 {
        return ("37".to_string(), "44".to_string());
    }
    let t = current();
    let fg = t.assistant.map(|c| fg_sgr(&c, m)).unwrap_or_default();
    let bg = t.user_bg.map(|c| bg_sgr(&c, m)).unwrap_or_default();
    (fg, bg)
}

/// 块体背景色（#160）：返回角色的**低对比度背景** SGR 参数串（空串 = 降级/无）。
///
/// - User → 复用 [`block_sgr`]（色条已铺满宽 bg）
/// - User → pi `userMessageBg`（蓝底）
/// - Assistant → pi `customMessageBg`（暗紫低对比）
/// - Thinking → pi `toolPendingBg`（暗灰低对比）
/// - ToolOk → pi `toolSuccessBg`（暗绿）
/// - ToolErr → pi `toolErrorBg`（暗红）
///
/// 16 色档不提供块体 bg（与 syntax_colors 的 code_bg 降级口径一致）；
/// 块体 bg 是 truecolor 专享的「低对比度视觉分组」，16 色档靠空行间隔区分。
#[must_use]
pub fn block_bg(role: crate::tui_style::Role) -> String {
    use crate::tui_style::Role;
    let m = mode();
    if m == ColorMode::Ansi16 {
        return String::new();
    }
    let t = current();
    let token = match role {
        Role::User => "userMessageBg",
        Role::Assistant => "customMessageBg",
        Role::Thinking => "toolPendingBg",
        Role::ToolOk => "toolSuccessBg",
        Role::ToolErr => "toolErrorBg",
    };
    token_of(&t, token)
        .map(|c| bg_sgr(&c, m))
        .unwrap_or_default()
}

/// Timeline 竖线 + 分隔线颜色（业主需求：timeline 线与块不同色）。
///
/// 取 pi `borderMuted`——pi 用它画 UI 边框线，与块体背景（userMessageBg/customMessageBg/
/// toolSuccessBg 等）色相不同、明度低于正文、清晰可辨又不过分抢眼。
/// 16 色档降级为 `2`（dark），空串 = 无色。
#[must_use]
pub fn timeline_sgr() -> String {
    if !crate::tui_style::enabled() {
        return String::new();
    }
    let m = mode();
    if m == ColorMode::Ansi16 {
        return "2".to_string();
    }
    let t = current();
    token_of(&t, "borderMuted")
        .map(|c| fg_sgr(&c, m))
        .unwrap_or_default()
}

/// 语法着色配色（#112-P6l）：主题 token → [`SyntaxColors`]。降级链与 role_sgr
/// 同（Ansi16 走 16 色码；无主题色则空串 ⇒ markdown 层保持 P6c 纯属性口径）。
///
/// **降级零回退红线**：非启用态（非 TTY / `NO_COLOR` / 测试环境）⇒ 返回全空
/// [`SyntaxColors::default()`] ⇒ markdown 走纯属性口径，**不发任何主题 SGR**。
///
/// **2026-10-28 画廊首跑暴露的存量缺陷修复**：此前本函数无条件按当前主题/色深产码、
/// 不看 [`crate::tui_style::enabled`]——生产 TUI 在 `NO_COLOR=1` 下 markdown 文本块
/// 的语法色（标题/行内码/围栏/表格/引用/链接）**照样发 truecolor 码**（与 `tok_fg` /
/// `tok_bg` / `block_sgr` 的降级口径不一致；画廊实证：默认档与 `NO_COLOR=1` 输出
/// 逐字节相同）。修复与既有开关消费面同构：一处收口、全部调用点（`tui_document`
/// ×3 / `tui_session` ×1）自动归正。
#[must_use]
pub fn syntax_colors() -> soxbot_shell_tui::markdown::SyntaxColors {
    if !crate::tui_style::enabled() {
        return soxbot_shell_tui::markdown::SyntaxColors::default();
    }
    let m = mode();
    if m == ColorMode::Ansi16 {
        // 16 色档：pi 的 md\* 角色裁成 ANSI16 近似（无真彩时的降级表）。
        return soxbot_shell_tui::markdown::SyntaxColors {
            code: "7".to_string(), // 反显（16 色档无真彩底色）
            code_bg: String::new(),
            code_block: "32".to_string(), // pi mdCodeBlock = 绿
            code_block_border: "2".to_string(),
            heading: "1;35".to_string(), // 粗体紫
            bullet: "35".to_string(),    // pi mdListBullet = 紫
            quote: "2".to_string(),
            quote_border: "2".to_string(),
            hr: "2".to_string(),
            link: "36".to_string(),
            link_url: "2".to_string(),
            hl_comment: "2".to_string(),
            hl_keyword: "36".to_string(),
            hl_string: "33".to_string(),
            hl_number: "32".to_string(),
            hl_function: "33".to_string(),
            hl_type: "35".to_string(),
        };
    }
    let t = current();
    let f = |c: Option<Srgb>| c.map(|c| fg_sgr(&c, m)).unwrap_or_default();
    let b = |c: Option<Srgb>| c.map(|c| bg_sgr(&c, m)).unwrap_or_default();
    // #136 TUI-2：改取 pi **md\* token**（1:1 —— pi `getMarkdownTheme()` 直映射：
    // heading=mdHeading / code=mdCode / listBullet=mdListBullet / quote=mdQuote）。
    // 旧映射取 accent/tool_ok/dim 是手挑近似（heading 旧=accent 紫，pi 是 warning 黄）。
    // ★登记差异：`code_bg` 是 soxbot 自有的「行内码底色」（pi 无背景，只有前景）——
    //   保留（业主既有观感），登记在 ADR-023 §差异。
    soxbot_shell_tui::markdown::SyntaxColors {
        code: f(token_of(&t, "mdCode")),
        code_bg: b(t.user_bg),
        code_block: f(token_of(&t, "mdCodeBlock")),
        code_block_border: f(token_of(&t, "mdCodeBlockBorder")),
        heading: f(token_of(&t, "mdHeading")),
        bullet: f(token_of(&t, "mdListBullet")),
        quote: f(token_of(&t, "mdQuote")),
        quote_border: f(token_of(&t, "mdQuoteBorder")),
        hr: f(token_of(&t, "mdHr")),
        link: f(token_of(&t, "mdLink")),
        link_url: f(token_of(&t, "mdLinkUrl")),
        hl_comment: f(token_of(&t, "syntaxComment")),
        hl_keyword: f(token_of(&t, "syntaxKeyword")),
        hl_string: f(token_of(&t, "syntaxString")),
        hl_number: f(token_of(&t, "syntaxNumber")),
        hl_function: f(token_of(&t, "syntaxFunction")),
        hl_type: f(token_of(&t, "syntaxType")),
    }
}

/// **选中行 SGR**（pi `selectedBg` 底色 + `text` 前景；业主实测「pi 是彩色的，我们是黑白」
/// ——反显 `7` 是黑白，pi 的列表/菜单选中是**蓝底**）。
///
/// 降级：未启用 ⇒ 空串（调用方回落反显 `7`，仍是「一行条」）；16 色档 ⇒ `44;37`（蓝底白字，
/// 与 `block_sgr` 的 16 色档一致）。
#[must_use]
pub fn selected_sgr() -> String {
    if !crate::tui_style::enabled() {
        return String::new();
    }
    let m = mode();
    if m == ColorMode::Ansi16 {
        return "44;37".to_string();
    }
    let t = current();
    let bg = token_of(&t, "selectedBg")
        .map(|c| bg_sgr(&c, m))
        .unwrap_or_default();
    let fg = t.assistant.map(|c| fg_sgr(&c, m)).unwrap_or_default();
    match (bg.is_empty(), fg.is_empty()) {
        (true, true) => String::new(),
        (true, false) => fg,
        (false, true) => bg,
        (false, false) => format!("{bg};{fg}"),
    }
}

/// **搜索匹配 SGR**（backlog#2；口径照 pi `tui-renderer.js`）：普通匹配 =
/// `theme.underline(styleSearchMatch(t))`（`searchMatchBg` 底 + `searchMatchText` 字 + 下划线）；
/// 当前匹配 = `theme.bold(theme.inverse(styleSearchMatch(t)))`（粗体 + 反显 + 同色）。
///
/// 降级：关闭着色 ⇒ 只留属性（`4` / `1;7`，两者仍可区分）；Ansi16 ⇒ 属性 + 黄字。
#[must_use]
pub fn search_sgr(is_current: bool) -> String {
    let attr = if is_current { "1;7" } else { "4" };
    if !crate::tui_style::enabled() {
        return attr.to_string();
    }
    let m = mode();
    if m == ColorMode::Ansi16 {
        return format!("{attr};33");
    }
    let t = current();
    let bg = token_of(&t, "searchMatchBg")
        .map(|c| bg_sgr(&c, m))
        .unwrap_or_default();
    let fg = token_of(&t, "searchMatchText")
        .map(|c| fg_sgr(&c, m))
        .unwrap_or_default();
    match (bg.is_empty(), fg.is_empty()) {
        (true, true) => attr.to_string(),
        (true, false) => format!("{attr};{fg}"),
        (false, true) => format!("{attr};{bg}"),
        (false, false) => format!("{attr};{bg};{fg}"),
    }
}

/// 状态区 token 级 SGR（#112-P6d）：主题 9 token 直取（不走 Role 表——
/// warning/accent/muted 不属 5 角色面）。降级链与 role_sgr 同（Ansi16 ⇒ 裸文本）。
#[must_use]
pub fn token_sgr(token: &str) -> String {
    // P6e 补：Ansi16 档降级 16 色码（原空串 ⇒ 16 色终端状态栏全裸，业主实测
    // 「着色全无」的一半根因）；muted/dim 暗色、warning 黄、accent 紫、ok 绿、err 红。
    if mode() == ColorMode::Ansi16 {
        // 16 色档：用**粗体 + 色相**拉开区分度（原 text=37 与终端默认前景同色、
        // muted=2 只是变暗 ⇒ 整体看着「无色」）。
        return match token {
            "ok" => "1;32".to_string(),
            "err" => "1;31".to_string(),
            "warning" => "1;33".to_string(),
            "accent" => "1;35".to_string(),
            "text" => "37".to_string(),
            _ => "2".to_string(), // muted/dim/未知
        };
    }
    let t = current();
    // #136 TUI-2：**pi 全表优先**（`dim`/`toolSuccessBg`/`mdHeading`/`thinkingXhigh`… 皆可取）；
    // 表里没有的（system/自定义主题缺项）⇒ 兼容字段回退；仍未命中 ⇒ muted（旧行为）。
    let c = token_of(&t, token).or(t.muted);
    match c {
        Some(c) => fg_sgr(&c, mode()),
        None => String::new(),
    }
}

/// **彩色任务态（业主需求）**：临近超时的**橙色** SGR。
///
/// theme 的 56 token 表**没有橙**（pi 里最接近的是 `warning` 黄）——业主明确要求
/// 「时间即将超时 = 橙色」，故这里现算一档橙，并**完整走降级链**（不绕过
/// `tui_style::enabled()` / `NO_COLOR` / 非 TTY 的红线）：
/// - TrueColor ⇒ `38;2;224;138;58`（琥珀橙）。
/// - Ansi256 ⇒ 最近调色板项（208 号，纯橙）。
/// - Ansi16 ⇒ `1;33`（黄，绝大多数终端把 33 当琥珀/橙）。
/// - 关闭着色 ⇒ 空串（降级裸文本，语义仍在文案 `…/…` 进度里）。
///
/// 与 `token_sgr` 同纪律：本函数只**取色**，什么时候用（阈值判定）归
/// `status_area`/消费方——渲染层不做时间判定（纯函数无时钟）。
#[must_use]
pub fn urgency_sgr() -> String {
    if !crate::tui_style::enabled() {
        return String::new();
    }
    match mode() {
        ColorMode::TrueColor => {
            const ORANGE: Srgb = Srgb {
                r: 224,
                g: 138,
                b: 58,
            };
            fg_sgr(&ORANGE, ColorMode::TrueColor)
        }
        ColorMode::Ansi256 => "38;5;208".to_string(),
        ColorMode::Ansi16 => "1;33".to_string(),
    }
}

// ── system 主题（#112-P5c）：pi system-theme.js 子集移植 ─────────────────
// 色相家族逐值照抄 pi 源码（FAMILIES）；soxbot 9 token 的家族归属取 TOKEN_FAMILIES
// 子集。对比度等级裁剪为 text/readable/subtle/panel 四族（系数照抄，未用项不移植）。

struct Family {
    hue: f64,
    sat_min: f64,
    sat_max: f64,
}

const F_NEUTRAL: Family = Family {
    hue: 231.49,
    sat_min: 0.02,
    sat_max: 0.08,
};
const F_BLUE: Family = Family {
    hue: 231.49,
    sat_min: 0.1,
    sat_max: 0.68,
};
const F_GREEN: Family = Family {
    hue: 158.68,
    sat_min: 0.1,
    sat_max: 0.76,
};
const F_RED: Family = Family {
    hue: 20.0,
    sat_min: 0.1,
    sat_max: 0.92,
};
const F_YELLOW: Family = Family {
    hue: 82.36,
    sat_min: 0.5,
    sat_max: 1.0,
};

const F_VIOLET: Family = Family {
    hue: 295.0,
    sat_min: 0.2,
    sat_max: 0.6,
};

/// token → 家族（pi TOKEN_FAMILIES 子集）。
fn family_of(token: &str) -> Family {
    match token {
        "user" => F_BLUE,
        "assistant" | "muted" | "dim" | "thinking" => F_NEUTRAL,
        "tool_ok" => F_GREEN,
        "tool_err" => F_RED,
        "warning" => F_YELLOW,
        "accent" => F_VIOLET,
        _ => F_NEUTRAL,
    }
}

/// 等级系数（pi LEVELS 的 dark/light 两列；reachable 区间同源）。
struct Level {
    dark: [f64; 6],
    dark_reachable: (f64, f64),
    light: [f64; 6],
    light_reachable: (f64, f64),
}

const L_TEXT: Level = Level {
    dark: [0.89242, 0.02311, -0.44862, 2.34417, -0.06084, -2.63844],
    dark_reachable: (0.0, 0.5),
    light: [
        -2004.67048,
        6664.47299,
        -6060.70202,
        -1792.61209,
        5133.82359,
        -1939.85583,
    ],
    light_reachable: (0.894, 1.0),
};
const L_READABLE: Level = Level {
    dark: [0.66937, 0.04704, -1.06871, 6.43941, -8.9332, 4.17229],
    dark_reachable: (0.0, 0.77),
    light: [
        -1554.52576,
        8733.56817,
        -19604.93507,
        21977.72696,
        -12300.99599,
        2749.81288,
    ],
    light_reachable: (0.751, 1.0),
};
const L_SUBTLE: Level = Level {
    dark: [0.56762, -0.02475, -0.5383, 5.12628, -7.10931, 3.17324],
    dark_reachable: (0.0, 0.848),
    light: [
        -232.85459,
        1376.54473,
        -3249.11801,
        3827.91186,
        -2248.29472,
        526.55751,
    ],
    light_reachable: (0.657, 1.0),
};
const L_PANEL: Level = Level {
    dark: [0.29131, -0.39746, 2.33185, -0.85524, -1.2076, 0.86276],
    dark_reachable: (0.0, 0.979),
    light: [-3.74073, 27.94549, -78.44258, 112.6798, -79.60015, 22.11277],
    light_reachable: (0.348, 1.0),
};

fn level_target(level: &Level, appearance: Appearance, surface_l: f64) -> Option<f64> {
    let (coeffs, reach) = match appearance {
        Appearance::Dark => (&level.dark, level.dark_reachable),
        Appearance::Light => (&level.light, level.light_reachable),
    };
    if surface_l < reach.0 || surface_l > reach.1 {
        return None;
    }
    Some(
        coeffs[0]
            + coeffs[1] * surface_l
            + coeffs[2] * surface_l * surface_l
            + coeffs[3] * surface_l.powi(3)
            + coeffs[4] * surface_l.powi(4)
            + coeffs[5] * surface_l.powi(5),
    )
}

/// 明度处饱和权重：高斯（中心 0.5，σ 0.25），黑白处 0。
fn bell_weight(lightness: f64) -> f64 {
    let gaussian = |x: f64| (-((x - 0.5) * (x - 0.5)) / (2.0 * 0.25 * 0.25)).exp();
    (gaussian(lightness) - gaussian(0.0)) / (1.0 - gaussian(0.0))
}

/// WCAG 2 相对亮度。
#[must_use]
pub fn relative_luminance(c: &crate::okhsl::Srgb) -> f64 {
    let lin = |v: u8| {
        let v = f64::from(v) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

/// WCAG 2 对比度（1-21）。
#[must_use]
pub fn wcag_contrast(a: &crate::okhsl::Srgb, b: &crate::okhsl::Srgb) -> f64 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// 明暗判定（pi terminalAppearance 同口径：前景方向 + 对比择优）。
#[must_use]
pub fn terminal_appearance(
    background: &crate::okhsl::Srgb,
    foreground: Option<&crate::okhsl::Srgb>,
) -> Appearance {
    let white = crate::okhsl::Srgb {
        r: 255,
        g: 255,
        b: 255,
    };
    let black = crate::okhsl::Srgb { r: 0, g: 0, b: 0 };
    let wc = wcag_contrast(&white, background);
    let bc = wcag_contrast(&black, background);
    if let Some(fg) = foreground {
        let fl = crate::okhsl::oklab_lightness(*fg);
        let bl = crate::okhsl::oklab_lightness(*background);
        if (fl - bl).abs() > 0.05 {
            let appearance = if fl > bl {
                Appearance::Dark
            } else {
                Appearance::Light
            };
            let best = if appearance == Appearance::Dark {
                wc
            } else {
                bc
            };
            if best >= 4.5 {
                return appearance;
            }
        }
    }
    if wc >= bc {
        Appearance::Dark
    } else {
        Appearance::Light
    }
}

/// system 主题装配入口（P5c）：终端报告背景 ⇒ 按报告色生成；未报告（超时/不答）
/// ⇒ 探针暗底生成（保可用）。前景同透传（明暗判定用）。
#[must_use]
pub fn system_from_report(
    background: Option<crate::okhsl::Srgb>,
    foreground: Option<crate::okhsl::Srgb>,
) -> Theme {
    let bg = background.unwrap_or(crate::okhsl::Srgb {
        r: 30,
        g: 30,
        b: 34,
    });
    generate_system_colors(bg, foreground)
}

/// system 主题求解（pi generateSystemThemeColors 子集）：输入终端报告的背景/前景，
/// 输出 soxbot 9 token 主题。求解次序：先背景相关表面（user 底色）再文字类。
fn generate_system_colors(
    background: crate::okhsl::Srgb,
    foreground: Option<crate::okhsl::Srgb>,
) -> Theme {
    let appearance = terminal_appearance(&background, foreground.as_ref());
    let lighter = appearance == Appearance::Dark;
    let extreme = if lighter { 1.0 } else { 0.0 };
    let bg_l = crate::okhsl::oklab_lightness(background);

    // token 在 Oklab 明度 l 处的着色（无调色板档：家族色相 + 饱和曲线）。
    let paint = |token: &str, oklab_l: f64| -> crate::okhsl::Srgb {
        let lightness = crate::okhsl::oklab_to_okhsl_lightness(oklab_l);
        let f = family_of(token);
        crate::okhsl::okhsl_color(
            f.hue,
            f.sat_min + (f.sat_max - f.sat_min) * bell_weight(lightness),
            lightness,
        )
    };

    // 求解：soxbot 面板 = user 底色（blue 家族 panel 级）；其余按 readable/subtle/text。
    let solve = || -> Vec<(&'static str, crate::okhsl::Srgb)> {
        let mut out = Vec::new();
        // 1) user 前景（readable 级，blue 家族）——**不是**面板底色：`user` token
        //    在 soxbot 是 `Role::User` 的**前景**（用户提示行着色）。赋 panel 底色
        //    （#1f333d）会让用户输入在暗底上近乎不可见（#112-P6f 实测：system 主题
        //    下用户提示行「消失」）。
        let user_l = level_target(&L_READABLE, appearance, bg_l).unwrap_or(extreme);
        out.push(("user", paint("user", user_l)));
        // 1b) user 色条底色（#112-P6j：panel 级，blue 家族）——业主拍板「蓝底白字」。
        //     L_PANEL 在暗底给出与背景拉开层次、又足够暗以衬白字的蓝。
        let user_bg_l = level_target(&L_PANEL, appearance, bg_l).unwrap_or(bg_l);
        out.push(("user_bg", paint("user", user_bg_l)));
        // 2) 文字与功能色（readable 级，多表面取极值——soxbot 单背景面，直接解）。
        for token in [
            "assistant",
            "muted",
            "dim",
            "thinking",
            "tool_ok",
            "tool_err",
            "warning",
            "accent",
        ] {
            let level = if token == "assistant" {
                &L_TEXT
            } else if token == "dim" {
                &L_SUBTLE
            } else {
                &L_READABLE
            };
            let l = level_target(level, appearance, bg_l).unwrap_or(extreme);
            out.push((box_name(token), paint(token, l)));
        }
        out
    };
    let solved = solve();
    let get = |name: &str| -> crate::okhsl::Srgb {
        solved
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, c)| *c)
            .unwrap_or(background)
    };
    // #136 TUI-2：把生成结果按 **pi token 名**入表（footer/markdown/工具块按 pi 名取色 ⇒
    // system 主题下同样可用）。未生成的 token 不在表中 ⇒ `token_of` 回退兼容字段。
    let tokens: std::collections::BTreeMap<&'static str, Option<Srgb>> = [
        ("text", "assistant"),
        ("thinkingText", "thinking"),
        ("success", "tool_ok"),
        ("error", "tool_err"),
        ("muted", "muted"),
        ("dim", "dim"),
        ("warning", "warning"),
        ("accent", "accent"),
        ("mdLink", "user"),
        ("userMessageBg", "user_bg"),
        ("mdCode", "accent"),
        ("mdHeading", "warning"),
        ("mdListBullet", "accent"),
        ("mdQuote", "muted"),
    ]
    .iter()
    .map(|(pi_name, boxed)| (*pi_name, Some(get(boxed))))
    .collect();
    Theme {
        name: "system".into(),
        appearance,
        tokens,
        user: Some(get("user")),
        user_bg: Some(get("user_bg")),
        assistant: Some(get("assistant")),
        thinking: Some(get("thinking")),
        tool_ok: Some(get("tool_ok")),
        tool_err: Some(get("tool_err")),
        muted: Some(get("muted")),
        dim: Some(get("dim")),
        warning: Some(get("warning")),
        accent: Some(get("accent")),
    }
}

fn box_name(token: &str) -> &'static str {
    match token {
        "assistant" => "assistant",
        "muted" => "muted",
        "dim" => "dim",
        "thinking" => "thinking",
        "tool_ok" => "tool_ok",
        "tool_err" => "tool_err",
        "warning" => "warning",
        "accent" => "accent",
        _ => "muted",
    }
}

// ── 装配入口 ──────────────────────────────────────────────────────────

/// 生产初始化（main.rs `cmd_tui` 调用）：红线探测（非 TTY/NO_COLOR 不启用、不查询）→
/// 降级链探测 → 主题装配（失败 fail-soft 落 dark 并明示）。
///
/// `lang` = **生效语言**（`main` 已按 `config.lang` > locale 链解析；Epic #169 AC-3）。
pub fn init(cfg_theme: Option<&str>, themes_dir: &std::path::Path, no_themes: bool, lang: Lang) {
    let tty = std::io::IsTerminal::is_terminal(&std::io::stdout());
    crate::tui_style::set_enabled(tty && std::env::var_os("NO_COLOR").is_none());
    crate::tui_style::set_lang(lang);
    // Epic #169 T6-1：shell-tui 侧的生效语言同步（状态行/排队/用量/选择器/审批/
    // 斜杠描述表取词用）。与上一行同一处接入口——cli 是 shell-tui 呈现态的唯一写者。
    soxbot_shell_tui::strs::set_lang(lang);
    // T3 第六片：生效语言落全局态（渲染层 `tool_render` / `tui_document` 取词用）。
    //
    // ★ 这里**是**生产唯一接入口：`init` 在 TUI 启动路径上、且已按
    //   `config.lang` > locale 链解析好 `lang`（`main.rs` 的 `cmd_tui` 调用处）。
    //   渲染层不能在每帧自行 `resolve_lang`（6.46 ms/次的平台 spawn，实测），
    //   也不能从 `TuiInfo` 拿（它按值传入且不含 lang）——理由详见 `tui_style::lang`。
    if crate::tui_style::enabled() {
        set_mode(detect_mode());
    }
    match startup_theme(cfg_theme, themes_dir, no_themes) {
        Ok(Some(t)) => install(t),
        Ok(None) => {}
        Err((name, e)) => {
            // fail-soft：落 dark 不阻塞会话；错误明示（stderr 在 alternate screen 前后均可见）。
            eprintln!("{}", theme_load_failure_line(&name, &e, lang));
            install(built_in("dark"));
        }
    }
}

/// fail-soft 落 dark 时的**那一行**告警（纯函数 ⇒ 可测；`init` 与测试同源）。
///
/// ★ 抽出来不是为了好看：`init` 要探测 TTY / 改全局态，端到端断言它打印什么很难
/// （`eprintln` 不可捕获，且测试环境 stdout 非 TTY ⇒ 走的是「不启用」分支）。
/// 抽成纯函数后，「`lang=en` 时这一行零 CJK」是可机械断言的（AC-3）。
#[must_use]
pub fn theme_load_failure_line(name: &str, e: &ThemeError, lang: Lang) -> String {
    Key::ThemeLoadFailed.render(lang, &[name, &e.message(lang)])
}

/// 启动主题决策（纯逻辑可测）：红线未启用 ⇒ None（不动全局态）；
/// 启用 ⇒ 解析主题（失败返回 (名字, 错误) 供调用方 fail-soft）。
///
/// **#124 CLI-7** `no_themes`（`--no-themes`）：**不读** `themes/` 目录 —— 只认内置
/// `dark` / `light` / `system`；自定义名 **fail-loud**（不静默落 dark 让人以为加载了）。
///
/// # Errors
/// 返回 `(主题名, ThemeError)`：名字供调用方点名，错误体供按语言渲染。
pub fn startup_theme(
    cfg_theme: Option<&str>,
    themes_dir: &std::path::Path,
    no_themes: bool,
) -> Result<Option<Theme>, (String, ThemeError)> {
    if !crate::tui_style::enabled() {
        return Ok(None);
    }
    let name = cfg_theme.unwrap_or("system");
    if no_themes && !matches!(name, "dark" | "light" | "system") {
        return Err((name.to_string(), ThemeError::NoThemesBlocked));
    }
    resolve(name, themes_dir)
        .map(Some)
        .map_err(|e| (name.to_string(), e))
}

/// 主题名 → 主题。
///
/// # Errors
/// 自定义主题文件读不到 / JSON 坏 / 色值非法（见 [`ThemeError`]）。
pub fn resolve(name: &str, themes_dir: &std::path::Path) -> Result<Theme, ThemeError> {
    match name {
        "dark" | "light" => Ok(built_in(name)),
        // P5c：system 主题——OSC 未报告背景时生成器落暗色系保可用。
        "system" => Ok(generate_system_colors(
            crate::okhsl::Srgb {
                r: 30,
                g: 30,
                b: 34,
            },
            None,
        )),
        custom => {
            let path = themes_dir.join(format!("{custom}.json"));
            load_custom(&path)
        }
    }
}

/// 自定义主题文件（`~/.soxbot/themes/<name>.json`）：
/// `{"name": "...", "appearance": "dark|light", "colors": {"user": "#hex", ...}}`
/// ——缺省 token 落 dark 同名值（部分覆盖友好）；未知键忽略（前向兼容）。
///
/// # Errors
/// 读取 / JSON / 色值形态 / `colors` 值类型（见 [`ThemeError`]）。
pub fn load_custom(path: &std::path::Path) -> Result<Theme, ThemeError> {
    let raw = std::fs::read_to_string(path)
        .map_err(|e| ThemeError::ReadFailed(path.to_path_buf(), e.to_string()))?;
    let v: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| ThemeError::JsonParse(e.to_string()))?;
    let mut t = built_in(
        v.get("appearance")
            .and_then(|a| a.as_str())
            .unwrap_or("dark"),
    );
    if let Some(n) = v.get("name").and_then(|n| n.as_str()) {
        t.name = n.to_string();
    }
    // 自定义 `vars` 别名层（pi `dark.json`/`light.json` 同构：`{"vars": {"名": "值"}}`）。
    // 解析推迟到 `colors` 引用时按需进行（懒解析）——`vars` 键不是色值，仅是别名。
    let mut user_vars: Vec<(String, String)> = Vec::new();
    if let Some(vars) = v.get("vars").and_then(|c| c.as_object()) {
        for (k, val) in vars {
            let s = val
                .as_str()
                .ok_or_else(|| ThemeError::ColorNotString(k.clone()))?;
            user_vars.push((k.clone(), s.to_string()));
        }
    }
    // vars 引用解析（pi 全表 token 名与短名共用的前置步骤）：
    // 引用链先经 `resolve_var`（链式 + 环检测，`vars` 未命中再落内建 `vars` 表——
    // 自定义 vars 可**覆盖**内建别名），再走对应色值口径解析。
    let resolve_spec = |s: &str| -> Result<String, ThemeError> {
        let owned: Vec<(&str, &str)> = user_vars
            .iter()
            .map(|(k, val)| (k.as_str(), val.as_str()))
            .collect();
        crate::pi_theme::resolve_var(s, &owned).map(str::to_string)
    };
    // 短名（`user` / `toolOk` …）的色值口径：`#rrggbb`（pi 全表 token 走 `parse_color_spec`）。
    let resolve_short = |s: &str| -> Result<String, ThemeError> {
        let owned: Vec<(&str, &str)> = user_vars
            .iter()
            .map(|(k, val)| (k.as_str(), val.as_str()))
            .collect();
        match crate::pi_theme::resolve_var(s, &owned) {
            // 短名值域严格 `#rrggbb`：引用链失败（含未定义变量）统一落 `BadColorValue`
            // ——报文与短名语义对齐（非色值），不暴露变量解析细节。
            Err(_) | Ok("") => Err(ThemeError::BadColorValue(s.to_string())),
            Ok(spec) => Ok(spec.to_string()),
        }
    };
    if let Some(colors) = v.get("colors").and_then(|c| c.as_object()) {
        for (k, val) in colors {
            let s = val
                .as_str()
                .ok_or_else(|| ThemeError::ColorNotString(k.clone()))?;
            // #136 TUI-2：pi 全表 token 名（`dim`/`toolSuccessBg`/`mdHeading`…）**直取**；
            // 值形态与 pi 同（`#rgb` / `#rrggbb` / `okhsl(h s% l%)`）——未知形态 fail-loud。
            if let Some(pi_name) = crate::pi_theme::TOKEN_NAMES.iter().find(|n| **n == k) {
                // `None` = pi 的空串「终端默认色」⇒ 兼容字段同步清空（不残留旧色）。
                let spec = resolve_spec(s)?;
                let c = crate::pi_theme::parse_color_spec(&spec)?;
                t.tokens.insert(*pi_name, c);
                // 与兼容字段联动（同一 token 两个名字：pi 名 / soxbot 短名）。
                match *pi_name {
                    "mdLink" => t.user = c,
                    "userMessageBg" => t.user_bg = c,
                    "text" => t.assistant = c,
                    "thinkingText" => t.thinking = c,
                    "success" => t.tool_ok = c,
                    "error" => t.tool_err = c,
                    "muted" => t.muted = c,
                    "dim" => t.dim = c,
                    "warning" => t.warning = c,
                    "accent" => t.accent = c,
                    _ => {}
                }
                continue;
            }
            let spec = resolve_short(s)?;
            let h = spec.trim().trim_start_matches('#');
            if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(ThemeError::BadColorValue(s.to_string()));
            }
            let c = crate::pi_theme::hex_rgb(&h);
            match k.as_str() {
                "user" => t.user = Some(c),
                "userBg" => t.user_bg = Some(c),
                "assistant" => t.assistant = Some(c),
                "thinking" => t.thinking = Some(c),
                "toolOk" => t.tool_ok = Some(c),
                "toolErr" => t.tool_err = Some(c),
                "muted" => t.muted = Some(c),
                "dim" => t.dim = Some(c),
                "warning" => t.warning = Some(c),
                "accent" => t.accent = Some(c),
                _ => {} // 未知 token 忽略（前向兼容，与 config F6 口径一致）
            }
        }
    }
    Ok(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 全局态锁（#136 TUI-2）：`theme` / `mode` / `enabled` 都是**进程级静态**，
    /// 并行跑测试时 A 的 `install()` 会插进 B 的断言之间 ⇒ **随机红**（实测：
    /// 151 条测试并行时 `role_sgr_matrix` 偶发拿到别的测试的 mode/主题）。
    /// 纪律：本模块凡动全局态的测试都先取此锁（轻量，只在本模块内串行）。
    fn lock_globals() -> std::sync::MutexGuard<'static, ()> {
        // 与 `tui_style` 模块**共用**同一把锁（两个模块都动主题/模式/开关全局态）。
        crate::tui_style::test_lock_globals()
    }
    /// 降级链探测（env 注入不跨测试安全——只测纯解析分支的静态锚点）。
    #[test]
    fn ansi256_nearest_anchors() {
        let _g = lock_globals();
        assert_eq!(ansi256_nearest(&Srgb { r: 255, g: 0, b: 0 }), 196);
        assert_eq!(ansi256_nearest(&Srgb { r: 0, g: 0, b: 0 }), 16);
        assert_eq!(
            ansi256_nearest(&Srgb {
                r: 255,
                g: 255,
                b: 255
            }),
            231
        );
        assert_eq!(
            ansi256_nearest(&Srgb {
                r: 128,
                g: 128,
                b: 128
            }),
            244
        );
    }

    /// 烘焙主题值锚定（node 现算对照；okhsl.rs 测试同源）。
    #[test]
    fn built_in_theme_values() {
        let _g = lock_globals();
        let d = built_in("dark");
        assert_eq!(d.name, "dark");
        assert_eq!(d.appearance, Appearance::Dark);
        assert_eq!(d.user, rgb(105, 173, 208));
        assert_eq!(d.assistant, rgb(222, 224, 225));
        assert_eq!(d.thinking, rgb(150, 160, 164));
        assert_eq!(d.tool_ok, rgb(104, 183, 141));
        assert_eq!(d.tool_err, rgb(234, 127, 129));
        let l = built_in("light");
        assert_eq!(l.appearance, Appearance::Light);
        assert_eq!(l.user, rgb(47, 120, 153));
        assert_eq!(l.tool_err, rgb(200, 37, 61));
    }

    /// role_sgr 矩阵：truecolor 精确序列（含 thinking faint）/ 256 色 / 16 色遗留表 /
    /// 空主题（None token）降为属性码或空。
    #[test]
    fn role_sgr_matrix() {
        let _g = lock_globals();
        use crate::tui_style::Role;
        install(built_in("dark"));
        set_mode(ColorMode::TrueColor);
        assert_eq!(role_sgr(Role::User), "38;2;105;173;208");
        assert_eq!(role_sgr(Role::Assistant), "38;2;222;224;225");
        assert_eq!(role_sgr(Role::Thinking), "3;38;2;150;160;164");
        assert_eq!(role_sgr(Role::ToolOk), "38;2;104;183;141");
        assert_eq!(role_sgr(Role::ToolErr), "38;2;234;127;129");
        set_mode(ColorMode::Ansi256);
        assert_eq!(role_sgr(Role::User), "38;5;74"); // #69add0 → 立方 (95,175,215) 最近项
        assert_eq!(role_sgr(Role::Thinking), "3;38;5;247"); // #96a0a4 → 灰阶 158（247 号）
        set_mode(ColorMode::Ansi16);
        assert_eq!(role_sgr(Role::User), "1;36");
        assert_eq!(role_sgr(Role::Thinking), "3;35");
        // None token（终端默认色）→ 空/斜体属性。
        let mut t = built_in("dark");
        t.assistant = None;
        t.thinking = None;
        install(t);
        set_mode(ColorMode::TrueColor);
        assert_eq!(role_sgr(Role::Assistant), "");
        assert_eq!(role_sgr(Role::Thinking), "3");
        // 还原默认（防污染其他并行测试的全局读）。
        install(built_in("dark"));
        set_mode(ColorMode::TrueColor);
    }

    /// #112-P6j：色条 SGR——User 角色给 (前景=assistant 白字, 背景=userBg 蓝底)；
    /// 非 User 角色不产生色条（(空,空)）；16 色档退化为 (37, 44)。
    /// 另断言暗/亮两主题下 **前景对底色对比度 ≥ 4.5**（WCAG AA，
    /// 「蓝底白字」的可读性硬保证）。
    #[test]
    fn block_sgr_bar_and_contrast() {
        let _g = lock_globals();
        use crate::tui_style::Role;
        for name in ["dark", "light"] {
            install(built_in(name));
            set_mode(ColorMode::TrueColor);
            let (fg, bg) = block_sgr(Role::User);
            assert!(fg.starts_with("38;2;"), "{name} 前景应为真彩：{fg}");
            assert!(bg.starts_with("48;2;"), "{name} 背景应为真彩：{bg}");
            let t = current();
            let c = wcag_contrast(&t.assistant.unwrap(), &t.user_bg.unwrap());
            assert!(c >= 4.5, "{name} 色条对比度 {c:.2} < 4.5（白字蓝底不可读）");
            // 非 User 角色无色条。
            assert_eq!(block_sgr(Role::Assistant), (String::new(), String::new()));
        }
        // 16 色档：白字蓝底，不依赖真彩。
        set_mode(ColorMode::Ansi16);
        assert_eq!(block_sgr(Role::User), ("37".to_string(), "44".to_string()));
        install(built_in("dark"));
        set_mode(ColorMode::TrueColor);
    }

    /// **业主实测**：选中行底色 = pi `selectedBg`（不是反显）——三档矩阵。
    #[test]
    fn selected_sgr_uses_selected_bg_token() {
        let _g = crate::tui_style::test_lock_globals();
        crate::tui_style::set_enabled(true);
        install(built_in("dark"));
        set_mode(ColorMode::TrueColor);
        // dark 主题：selectedBg = blueBg(233 41% 24%)，前景 = text。不是 `7`。
        let s = selected_sgr();
        assert!(s.contains("48;2;33;59;73"), "dark 选中底色：{s}");
        assert!(!s.split(';').any(|p| p == "7"), "不得回落反显：{s}");
        // 16 色档：蓝底白字（与 block_sgr 一致）。
        set_mode(ColorMode::Ansi16);
        assert_eq!(selected_sgr(), "44;37");
        // 未启用（降级）：空串 ⇒ 调用方回落反显。
        crate::tui_style::set_enabled(false);
        assert_eq!(selected_sgr(), "");
    }

    /// #112-P6l：语法着色配色三档——truecolor 全真彩、Ansi16 走 16 色码、
    /// Ansi256 走 256 档；且 code 前景与 code_bg 不同（真色块而非同色）。
    #[test]
    fn syntax_colors_three_tiers() {
        let _g = lock_globals();
        // ★ 2026-10-28 画廊收口：syntax_colors 现在吃 enabled 开关（降级红线收口）
        // ⇒ 三档断言前必须显式置位（与 tok_fg/block_sgr 消费面同口径）。
        crate::tui_style::set_enabled(true);
        install(built_in("dark"));
        set_mode(ColorMode::TrueColor);
        let sc = syntax_colors();
        assert!(sc.active());
        assert!(sc.code.starts_with("38;2;"));
        assert!(sc.code_bg.starts_with("48;2;"));
        assert_ne!(sc.code, sc.code_bg, "行内码前景/背景应不同（色块）");
        // #136 TUI-2：pi `getMarkdownTheme()` 直映射 —— heading=mdHeading（warning 黄）、
        // code=mdCode（accent 紫）、bullet=mdListBullet、quote=mdQuote；
        // 旧断言「标题与码同取 accent」是手挑近似，已随 1:1 更正。
        assert_eq!(
            sc.code,
            fg_sgr(&rgb(167, 152, 215).unwrap(), ColorMode::TrueColor)
        );
        assert_eq!(
            sc.heading,
            fg_sgr(&rgb(205, 154, 34).unwrap(), ColorMode::TrueColor)
        );
        assert_ne!(
            sc.heading, sc.code,
            "标题(mdHeading) 与行内码(mdCode) 不同色"
        );
        set_mode(ColorMode::Ansi256);
        let sc2 = syntax_colors();
        assert!(sc2.code.starts_with("38;5;"), "256 档：{}", sc2.code);
        set_mode(ColorMode::Ansi16);
        let sc3 = syntax_colors();
        assert!(sc3.active());
        assert_eq!(sc3.code, "7", "16 色档行内码走反显");
        // #136 TUI-5：16 色降级表照 pi 角色语义（bullet 紫、codeBlock 绿、link 青、hr dim）。
        assert_eq!(sc3.bullet, "35");
        assert_eq!(sc3.code_block, "32");
        assert_eq!(sc3.link, "36");
        assert_eq!(sc3.hr, "2");
        assert!(sc3.active());
        install(built_in("dark"));
        set_mode(ColorMode::TrueColor);
        // #136 TUI-5：md\* 全角色逐一命中主题表（token 名写错 ⇒ 退化 muted/空 ⇒ 当场炸）。
        let sc4 = syntax_colors();
        for (name, got, token) in [
            ("code_block", &sc4.code_block, "mdCodeBlock"),
            (
                "code_block_border",
                &sc4.code_block_border,
                "mdCodeBlockBorder",
            ),
            ("quote_border", &sc4.quote_border, "mdQuoteBorder"),
            ("hr", &sc4.hr, "mdHr"),
            ("link", &sc4.link, "mdLink"),
            ("link_url", &sc4.link_url, "mdLinkUrl"),
        ] {
            assert_eq!(
                got,
                &token_sgr(token),
                "{name} 应取 {token}（不得退化为 muted）"
            );
            assert!(!got.is_empty(), "{name} 不得为空");
        }
        // 两两不同：代码块(绿) ≠ 引用(muted) ≠ 链接(蓝) —— 旧实现「代码块当引用上色」的回归守卫。
        assert_ne!(sc4.code_block, sc4.quote);
        assert_ne!(sc4.code_block, sc4.link);
        // 边框色：pi 里 `mdCodeBlockBorder` 与 `mdQuoteBorder` **都是 muted**（实测同值）。
        assert_eq!(sc4.code_block_border, sc4.quote_border);
    }

    /// token_sgr 三档矩阵（P6e 补）：truecolor/256 直取、Ansi16 降级 16 色码
    /// （业主实测「着色全无」：原 Ansi16 返回空 ⇒ 状态栏全裸）。
    #[test]
    fn token_sgr_matrix() {
        let _g = lock_globals();
        install(built_in("dark"));
        set_mode(ColorMode::TrueColor);
        let tc = token_sgr("warning");
        assert!(tc.starts_with("38;2;"), "truecolor 直取：{tc}");
        set_mode(ColorMode::Ansi256);
        let a256 = token_sgr("muted");
        assert!(a256.starts_with("38;5;"), "256 降级：{a256}");
        set_mode(ColorMode::Ansi16);
        assert_eq!(token_sgr("ok"), "1;32");
        assert_eq!(token_sgr("err"), "1;31");
        assert_eq!(token_sgr("warning"), "1;33");
        assert_eq!(token_sgr("accent"), "1;35");
        assert_eq!(token_sgr("text"), "37");
        assert_eq!(token_sgr("muted"), "2");
        assert_eq!(token_sgr("dim"), "2");
        assert_eq!(token_sgr("unknown"), "2");
        // 还原默认（防污染其他并行测试的全局读）。
        install(built_in("dark"));
        set_mode(ColorMode::TrueColor);
    }

    /// 自定义主题：部分覆盖 + 未知 token 忽略 + 非法色值 fail-loud + 缺文件明示。
    #[test]
    fn load_custom_partial_and_errors() {
        let _g = lock_globals();
        let tmp = tempfile::tempdir().expect("tempdir");
        let p = tmp.path().join("mine.json");
        std::fs::write(
            &p,
            r##"{"name": "mine", "appearance": "light", "colors": {"user": "#112233", "futureToken": "#ffffff"}}"##,
        )
        .expect("write");
        let t = load_custom(&p).expect("加载");
        assert_eq!(t.name, "mine");
        assert_eq!(t.appearance, Appearance::Light);
        assert_eq!(t.user, rgb(17, 34, 51));
        assert_eq!(t.assistant, rgb(59, 63, 65)); // 缺省落 light 同名值
        // 非法色值 fail-loud：整体报错（非法值≠未知键，不静默跳过）。
        let bad = tmp.path().join("bad.json");
        std::fs::write(&bad, r##"{"colors": {"user": "nothex"}}"##).expect("write");
        let err = load_custom(&bad).expect_err("非法色值应报错");
        assert_eq!(err, ThemeError::BadColorValue("nothex".to_string()));
        assert!(err.to_string().contains("nothex"), "{err}");
        // #169 T3 第四片：缺文件的**载荷**必须带路径（否则用户不知读的是哪个文件）。
        match load_custom(&tmp.path().join("nope.json")) {
            Err(ThemeError::ReadFailed(path, why)) => {
                assert!(path.ends_with("nope.json"), "{path:?}");
                assert!(!why.is_empty(), "底层 reason 不得丢");
            }
            other => panic!("缺文件应报 ReadFailed：{other:?}"),
        }
    }

    /// **F4（backlog#4 残余）**：自定义主题 `vars` 别名层——与 pi `dark.json`/`light.json` 同构。
    /// 判据：①链式引用解析生效；②自定义 vars **覆盖**内建别名；③未定义引用 fail-loud
    /// （载荷 = 变量名原样）；④`okhsl(...)` 直书不经 vars；⑤vars 值非字符串报 `ColorNotString`。
    #[test]
    fn f4_custom_theme_vars_layer() {
        let _g = lock_globals();
        let tmp = tempfile::tempdir().expect("tempdir");
        // ①链式（accent → primary → 具体 okhsl）+ ④okhsl 直书（pi 全表 token `success`）。
        let p = tmp.path().join("vars.json");
        std::fs::write(
            &p,
            r##"{"appearance": "dark", "vars": {"primary": "okhsl(200 50% 50%)", "accent": "primary"}, "colors": {"accent": "accent", "success": "okhsl(120 40% 45%)"}}"##,
        )
        .expect("write");
        let t = load_custom(&p).expect("加载");
        let want = crate::pi_theme::parse_color_spec("okhsl(200 50% 50%)")
            .expect("want")
            .expect("want");
        assert_eq!(t.accent, Some(want), "链式 vars 应解析到终值");
        assert_eq!(
            t.tool_ok,
            Some(
                crate::pi_theme::parse_color_spec("okhsl(120 40% 45%)")
                    .expect("want")
                    .expect("want")
            ),
            "pi 全表 token okhsl 直书不经 vars"
        );
        // ②自定义 vars 覆盖内建别名（自造名链式覆盖验证）。
        let p2 = tmp.path().join("override.json");
        std::fs::write(
            &p2,
            r##"{"appearance": "dark", "vars": {"c": "#111111", "d": "c"}, "colors": {"user": "d"}}"##,
        )
        .expect("write");
        let t2 = load_custom(&p2).expect("加载");
        assert_eq!(t2.user, rgb(17, 17, 17), "链式覆盖应生效");
        // ③未定义引用 fail-loud（pi 全表 token 路径：`VarUndefined` 载荷 = 变量名原样）。
        let p3 = tmp.path().join("undef.json");
        std::fs::write(&p3, r##"{"colors": {"mdHeading": "不存在的变量"}}"##).expect("write");
        let err = load_custom(&p3).expect_err("未定义变量应报错");
        assert_eq!(err, ThemeError::VarUndefined("不存在的变量".to_string()));
        // ③′短名路径的未定义引用同样 fail-loud（报文落 `BadColorValue`，载荷 = 原样串）。
        let p5 = tmp.path().join("undef_short.json");
        std::fs::write(&p5, r##"{"colors": {"user": "不存在的变量"}}"##).expect("write");
        let err = load_custom(&p5).expect_err("短名未定义变量也应报错");
        assert_eq!(err, ThemeError::BadColorValue("不存在的变量".to_string()));
        // ⑤vars 值非字符串。
        let p4 = tmp.path().join("nonstr.json");
        std::fs::write(&p4, r##"{"vars": {"c": 7}}"##).expect("write");
        let err = load_custom(&p4).expect_err("非字符串应报错");
        assert_eq!(err, ThemeError::ColorNotString("c".to_string()));
    }

    // ────────────── #169 T3 第四片：主题层错误体入表（AC-3 / AC-10） ──────────────

    /// **AC-3**：fail-soft 落 dark 的那一行告警随语言渲染，且 **en 面零 CJK/全角标点**。
    ///
    /// 口径同 `cli_entry::t169_entry_faces_have_no_cjk_in_english`（含全角标点：
    /// 只查汉字/假名会漏掉「英文正文 + 中文全角冒号」这种**半翻译**，那是假守卫）。
    #[test]
    fn t169_theme_fail_soft_line_follows_language() {
        let e = ThemeError::NoThemesBlocked;
        let zh = theme_load_failure_line("mine", &e, Lang::Zh);
        let en = theme_load_failure_line("mine", &e, Lang::En);
        let ja = theme_load_failure_line("mine", &e, Lang::Ja);
        // 主题名是**原样载荷**：三语都必须点名（否则用户不知道是哪个主题失败）。
        for s in [&zh, &en, &ja] {
            assert!(s.contains("mine"), "必须点名主题：{s}");
            assert!(s.contains("dark"), "必须点明落 dark：{s}");
        }
        assert_ne!(zh, en, "en 面未切换语种：{en}");
        assert_ne!(zh, ja, "ja 面未切换语种：{ja}");
        // en 面：零 CJK + 零全角标点（`—`/`⇒` 等排版符号不在判定区间内）。
        let bad = en
            .chars()
            .find(|c| {
                let u = *c as u32;
                matches!(u,
                    0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff
                        | 0x3000..=0x303f | 0xff00..=0xffef)
            })
            .map(|c| (c, en.clone()));
        assert!(bad.is_none(), "en 面残留 CJK/全角：{bad:?}");
    }

    /// **AC-10 冻结（zh 面逐字）**：迁移只改**取值来源**，不改措辞。
    ///
    /// 钉的是用户实际在 stderr 上看到的那一行（`init` 的 fail-soft 臂）。
    /// 与 `cli_entry` 的冻结守卫互补：那边钉 CLI 入口面，这边钉主题装配面。
    #[test]
    fn t169_theme_fail_soft_zh_wording_is_frozen() {
        use std::path::PathBuf;
        assert_eq!(
            theme_load_failure_line("mine", &ThemeError::NoThemesBlocked, Lang::Zh),
            "soxbot: 主题「mine」加载失败：被 --no-themes 禁用（本次不读 themes/ 目录）——可用：dark / light / system（落 dark）"
        );
        // 另一条路径（自定义主题文件读不到）也逐字冻结：载荷是路径 + reason。
        assert_eq!(
            theme_load_failure_line(
                "broken",
                &ThemeError::ReadFailed(PathBuf::from("/t/broken.json"), "No such file".into()),
                Lang::Zh
            ),
            "soxbot: 主题「broken」加载失败：读取 /t/broken.json 失败：No such file（落 dark）"
        );
    }

    /// **结构收紧的不变量**：主题层对外错误面**只有一个**类型（`ThemeError`）。
    ///
    /// 这条钉的是本片的**目的**：旧形态是 `Result<_, String>`（预拼中文、无法按语言渲染）。
    /// 若哪天有人把某个函数改回 `Result<_, String>`，`ThemeError` 就不再是唯一出口，
    /// 「换语种必须换文案」这条保证随即失效。
    ///
    /// ★ 实现手段（为什么不是类型断言）：Rust 没有「函数签名的运行时反射」，
    ///   而 `String` 与 `ThemeError` 都实现 `Display` ⇒ 类型层面无法机械区分。
    ///   改用**行为断言**：三个入口的错误都必须能被 `ThemeError` 承载并按语言渲染
    ///   （反证：若返回 `String`，`e.message(lang)` 根本编译不过 —— 编译期已是绊线）。
    ///   此处额外钉「同一错误在 zh/en 面渲染结果不同」，这是 `String` 载荷**做不到**的。
    #[test]
    fn t169_theme_errors_are_translatable_not_prebuilt_strings() {
        use std::path::PathBuf;
        let errs: Vec<ThemeError> = vec![
            ThemeError::NoThemesBlocked,
            ThemeError::ReadFailed(PathBuf::from("/t/x.json"), "io".into()),
            ThemeError::BadColorValue("nope".into()),
        ];
        for e in errs {
            assert_ne!(
                e.message(Lang::Zh),
                e.message(Lang::En),
                "{e:?} 的 zh 与 en 面相同 ⇒ 疑似未接文案表"
            );
        }
    }

    /// 降级链解析矩阵：COLORTERM 优先 → TERM 256color → 16 色。
    #[test]
    fn parse_mode_matrix() {
        let _g = lock_globals();
        use ColorMode::{Ansi16, Ansi256, TrueColor};
        assert_eq!(parse_mode(Some("truecolor"), None), TrueColor);
        assert_eq!(parse_mode(Some("24bit"), Some("xterm")), TrueColor);
        assert_eq!(parse_mode(Some("color"), None), TrueColor);
        assert_eq!(parse_mode(Some("yes"), Some("xterm-256color")), Ansi256);
        assert_eq!(parse_mode(None, Some("xterm-256color")), Ansi256);
        assert_eq!(parse_mode(None, Some("xterm")), Ansi16);
        assert_eq!(parse_mode(None, None), Ansi16);
    }

    /// P5c：明暗判定与 WCAG 对比度锚点。
    #[test]
    fn appearance_and_contrast_anchors() {
        let _g = lock_globals();
        let dark_bg = crate::okhsl::Srgb {
            r: 30,
            g: 30,
            b: 34,
        };
        let light_bg = crate::okhsl::Srgb {
            r: 240,
            g: 240,
            b: 238,
        };
        let white = crate::okhsl::Srgb {
            r: 255,
            g: 255,
            b: 255,
        };
        assert_eq!(terminal_appearance(&dark_bg, None), Appearance::Dark);
        assert_eq!(terminal_appearance(&light_bg, None), Appearance::Light);
        // 亮度对比：白底白字不可读 ⇒ fallback 黑字判断（亮）。
        assert_eq!(
            terminal_appearance(&light_bg, Some(&white)),
            Appearance::Light
        );
        assert!(wcag_contrast(&white, &dark_bg) > 4.5, "白字对暗底可读");
        assert!(wcag_contrast(&white, &white) < 1.01, "同色对比度=1");
    }

    /// P5c：system 生成器——暗底产出暗主题（文字亮/工具色可辨）、亮底产出亮主题。
    #[test]
    fn generate_system_dark_and_light() {
        let _g = lock_globals();
        let t = generate_system_colors(
            crate::okhsl::Srgb {
                r: 30,
                g: 30,
                b: 34,
            },
            None,
        );
        assert_eq!(t.name, "system");
        assert_eq!(t.appearance, Appearance::Dark);
        let a = t.assistant.expect("assistant");
        let l = crate::okhsl::oklab_lightness(a);
        assert!(l > 0.7, "暗底正文应亮（L={l}）");
        // 工具成败色相可辨（绿系 vs 红系：G 通道序）。
        let ok = t.tool_ok.expect("tool_ok");
        let err = t.tool_err.expect("tool_err");
        assert!(ok.g > ok.r && err.r > err.g, "成功绿/失败红可辨");
        // 亮底：正文应暗。
        let lt = generate_system_colors(
            crate::okhsl::Srgb {
                r: 240,
                g: 240,
                b: 238,
            },
            None,
        );
        assert_eq!(lt.appearance, Appearance::Light);
        let al = crate::okhsl::oklab_lightness(lt.assistant.expect("a"));
        assert!(al < 0.4, "亮底正文应暗（L={al}）");
    }

    /// P5c：system_from_report 三态——报告背景直用 / 未报告探针暗底 / 前景参与明暗判定。
    #[test]
    fn system_from_report_paths() {
        let _g = lock_globals();
        let reported = crate::okhsl::Srgb {
            r: 24,
            g: 26,
            b: 30,
        };
        let fg = crate::okhsl::Srgb {
            r: 230,
            g: 230,
            b: 230,
        };
        // 报告背景：外观按报告色判定（暗）。
        let t1 = system_from_report(Some(reported), Some(fg));
        assert_eq!(t1.appearance, Appearance::Dark);
        // 未报告：探针暗底保可用（仍产出完整主题）。
        let t2 = system_from_report(None, None);
        assert_eq!(t2.appearance, Appearance::Dark);
        assert!(t2.assistant.is_some() && t2.user.is_some());
        // #112-P6f：`user` 必须是**可读前景**（Role::User 用色），不是面板底色——
        // 原实现赋 L_PANEL（#1f333d）⇒ 用户提示行在暗底上近乎不可见。
        let u = t2.user.expect("user 前景");
        let bg_probe = crate::okhsl::Srgb {
            r: 30,
            g: 30,
            b: 34,
        };
        assert!(
            wcag_contrast(&u, &bg_probe) >= 3.0,
            "user 前景对比不足（疑为面板底色）：{u:?}"
        );
        // 暗底下 user 应偏亮（面板底色会明显偏暗）。
        assert!(
            relative_luminance(&u) > relative_luminance(&bg_probe) * 3.0,
            "{u:?}"
        );
        // 亮背景 + 暗前景：亮主题。
        let light_bg = crate::okhsl::Srgb {
            r: 245,
            g: 245,
            b: 240,
        };
        let dark_fg = crate::okhsl::Srgb {
            r: 40,
            g: 40,
            b: 40,
        };
        let t3 = system_from_report(Some(light_bg), Some(dark_fg));
        assert_eq!(t3.appearance, Appearance::Light);
    }

    /// P5c：terminal_appearance 前景方向分支——亮前景暗底 ⇒ Dark（对比达标直接判）。
    #[test]
    fn appearance_foreground_direction() {
        let _g = lock_globals();
        let dark_bg = crate::okhsl::Srgb {
            r: 30,
            g: 30,
            b: 34,
        };
        let light_fg = crate::okhsl::Srgb {
            r: 230,
            g: 230,
            b: 230,
        };
        assert_eq!(
            terminal_appearance(&dark_bg, Some(&light_fg)),
            Appearance::Dark
        );
        // 灰底 + 中间明度前景：方向不明 ⇒ 对比择优。
        let mid_bg = crate::okhsl::Srgb {
            r: 128,
            g: 128,
            b: 128,
        };
        let mid_fg = crate::okhsl::Srgb {
            r: 120,
            g: 120,
            b: 120,
        };
        let _ = terminal_appearance(&mid_bg, Some(&mid_fg)); // 不 panic 即可（分支全覆盖）
    }

    /// P5c：resolve("system") 直配生成器（不再落 dark 桩）。
    #[test]
    fn resolve_system_uses_generator() {
        let _g = lock_globals();
        let tmp = tempfile::tempdir().expect("tempdir");
        let t = resolve("system", tmp.path()).expect("system");
        assert_eq!(t.name, "system");
    }

    /// **#124 CLI-7**：`--no-themes` ⇒ 不读 themes/ 目录，自定义名 fail-loud；内置名照常。
    #[test]
    fn t124_cli7_no_themes_blocks_custom_dir() {
        let _g = lock_globals();
        use crate::tui_style::set_enabled;
        let tmp = tempfile::tempdir().expect("tempdir");
        let dir = tmp.path().join("themes");
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(
            dir.join("mine.json"),
            r##"{"name":"mine","appearance":"dark","colors":{"user":"#010203"}}"##,
        )
        .expect("write");
        set_enabled(true);
        // 无 `--no-themes`：自定义名可解析
        assert!(startup_theme(Some("mine"), &dir, false).is_ok());
        // `--no-themes`：自定义名 **fail-loud**（不静默落 dark）
        let err = startup_theme(Some("mine"), &dir, true).expect_err("应拒");
        assert_eq!(err.0, "mine");
        assert_eq!(err.1, ThemeError::NoThemesBlocked);
        assert!(err.1.to_string().contains("--no-themes"), "{}", err.1);
        // 内置名不受影响
        assert!(startup_theme(Some("dark"), &dir, true).is_ok());
        set_enabled(false);
    }

    /// 启动主题决策：红线未启用 ⇒ None 不动全局；启用 ⇒ 解析结果；坏名 ⇒ (名, 错误)。
    #[test]
    fn startup_theme_gates_and_resolves() {
        let _g = lock_globals();
        use crate::tui_style::set_enabled;
        let tmp = tempfile::tempdir().expect("tempdir");
        // 降级态（默认）：None——不装配。
        set_enabled(false);
        assert!(
            startup_theme(Some("dark"), tmp.path(), false)
                .expect("ok")
                .is_none()
        );
        // 启用：内置直配。
        set_enabled(true);
        let t = startup_theme(Some("dark"), tmp.path(), false)
            .expect("ok")
            .expect("theme");
        assert_eq!(t.name, "dark");
        // 启用 + 坏名：错误带名字。
        let err = startup_theme(Some("nope"), tmp.path(), false).expect_err("err");
        assert_eq!(err.0, "nope");
        // 载荷 = 文件路径 ⇒ 名字必须出现在渲染结果里（不丢失定位信息）。
        assert!(err.1.to_string().contains("nope"), "{err:?}");
        set_enabled(false);
    }

    /// 自定义主题全 token 覆盖 + colors 值非字符串错误 + JSON 坏文错误。
    #[test]
    fn load_custom_full_tokens_and_value_errors() {
        let _g = lock_globals();
        let tmp = tempfile::tempdir().expect("tempdir");
        let p = tmp.path().join("full.json");
        std::fs::write(
            &p,
            r##"{"name": "full", "appearance": "dark", "colors": {"user": "#010203", "assistant": "#040506", "thinking": "#070809", "toolOk": "#0a0b0c", "toolErr": "#0d0e0f", "muted": "#101112", "dim": "#131415", "warning": "#161718", "accent": "#191a1b"}}"##,
        )
        .expect("write");
        let t = load_custom(&p).expect("加载");
        assert_eq!(t.user, rgb(1, 2, 3));
        assert_eq!(t.assistant, rgb(4, 5, 6));
        assert_eq!(t.thinking, rgb(7, 8, 9));
        assert_eq!(t.tool_ok, rgb(10, 11, 12));
        assert_eq!(t.tool_err, rgb(13, 14, 15));
        assert_eq!(t.muted, rgb(16, 17, 18));
        assert_eq!(t.dim, rgb(19, 20, 21));
        assert_eq!(t.warning, rgb(22, 23, 24));
        assert_eq!(t.accent, rgb(25, 26, 27));
        // colors 值非字符串 ⇒ 报错指明 token。
        let badv = tmp.path().join("badv.json");
        std::fs::write(&badv, r##"{"colors": {"user": 3}}"##).expect("write");
        let e1 = load_custom(&badv).expect_err("非字符串");
        assert_eq!(e1, ThemeError::ColorNotString("user".to_string()));
        assert!(e1.to_string().contains("colors.user"), "{e1}");
        // JSON 坏文 ⇒ 解析错误。
        let badj = tmp.path().join("badj.json");
        std::fs::write(&badj, "{oops").expect("write");
        let e2 = load_custom(&badj).expect_err("坏 JSON");
        assert!(matches!(e2, ThemeError::JsonParse(_)), "{e2:?}");
        assert!(e2.to_string().contains("解析失败"), "{e2}");
    }

    /// fg 空值与 16 色档的 role_sgr 出口：None+斜体 ⇒ "3"；Ansi16 走遗留表全五角色。
    #[test]
    fn role_sgr_none_and_legacy_paths() {
        let _g = lock_globals();
        use crate::tui_style::Role;
        let mut t = built_in("dark");
        t.thinking = None;
        t.tool_err = None;
        install(t);
        set_mode(ColorMode::TrueColor);
        assert_eq!(role_sgr(Role::Thinking), "3");
        assert_eq!(role_sgr(Role::ToolErr), "");
        set_mode(ColorMode::Ansi16);
        assert_eq!(role_sgr(Role::Assistant), "1;32");
        assert_eq!(role_sgr(Role::ToolOk), "1;34");
        assert_eq!(role_sgr(Role::ToolErr), "1;31");
        install(built_in("dark"));
        set_mode(ColorMode::TrueColor);
    }

    /// init：降级态（红线关）不动全局；启用态装配成功；坏名 fail-soft 落 dark。
    /// （env 探测分支走 init 内部——stdout 非 TTY 时 set_enabled(false)，双路径都可测。）
    #[test]
    fn init_paths_soft_fail_and_gates() {
        let _g = lock_globals();
        // stdout 非 TTY（测试环境）⇒ init 后保持降级——红线闸门生效。
        crate::tui_style::set_enabled(false);
        init(Some("dark"), std::path::Path::new("/tmp"), false, Lang::Zh);
        assert!(!crate::tui_style::enabled());
        // 强制启用态 + 坏名：fail-soft 落 dark（stderr 提示，不 panic）。
        crate::tui_style::set_enabled(true);
        let tmp = tempfile::tempdir().expect("tempdir");
        init(Some("nope"), tmp.path(), false, Lang::Zh);
        assert_eq!(current().name, "dark");
        // 恢复。
        crate::tui_style::set_enabled(false);
    }

    /// resolve：内置名直配；system=P5c 生成器（默认暗底探针色，P5c 装配后走真 OSC 报告）。
    #[test]
    fn resolve_builtin_and_system() {
        let _g = lock_globals();
        let tmp = tempfile::tempdir().expect("tempdir");
        assert_eq!(resolve("dark", tmp.path()).expect("dark").name, "dark");
        assert_eq!(resolve("light", tmp.path()).expect("light").name, "light");
        assert_eq!(
            resolve("system", tmp.path()).expect("system").name,
            "system"
        );
        assert!(resolve("nope", tmp.path()).is_err());
    }

    // ─────────── 生效语言的生产接线（T3 第六片 / Epic #169） ───────────

    /// TC-I18N-WIRE-1（**变异验证发现缺口后补的**）：`init` 必须把 `lang` 落全局态。
    ///
    /// # 为什么需要这一条（不是重复覆盖）
    ///
    /// 变异 M6：把 `init` 里的 `crate::tui_style::set_lang(lang);` **整行删掉**后，
    /// 全部 300+ 测试**照绿** —— 因为它们都自己调 `set_lang` 构造前置态，
    /// **绕过生产入口**。也就是说「`lang` 从未接进生产」这种致命缺陷会静默上线，
    /// 界面对任何用户都恒为 zh。本测试直接调 `init`（生产入口本体），断言其副作用。
    ///
    /// ★ 不用「grep 源码里有没有 `set_lang`」那种结构断言：注释、死代码、
    ///   错误分支都能让它误绿。**行为断言**才是硬的。
    #[test]
    fn t_i18n_init_wires_lang_into_global_state() {
        let _g = lock_globals();
        let tmp = tempfile::tempdir().expect("tempdir");

        for want in [Lang::Ja, Lang::En, Lang::Zh] {
            // 先置一个**相反**的值，确保下面的成功不是「本来就在那儿」。
            let other = if want == Lang::Zh { Lang::Ja } else { Lang::Zh };
            crate::tui_style::set_lang(other);
            assert_eq!(crate::tui_style::lang(), other, "前置态构造失败");

            init(Some("dark"), tmp.path(), true, want);

            assert_eq!(
                crate::tui_style::lang(),
                want,
                "`init(.., {want:?})` 必须把 lang 落全局态——否则渲染层恒为旧语种"
            );
        }
        crate::tui_style::set_lang(Lang::Zh);
    }

    /// TC-I18N-WIRE-2：`init` 传同一语言时**不** bump revision（避免每帧重渲染）。
    ///
    /// 与 `t_lang_revision_only_bumps_on_real_change` 互补：那条测 `set_lang` 本身，
    /// 这条测**经生产入口**调用时的行为不变。
    #[test]
    fn t_i18n_init_does_not_churn_revision() {
        let _g = lock_globals();
        let tmp = tempfile::tempdir().expect("tempdir");
        crate::tui_style::set_lang(Lang::En);
        init(Some("dark"), tmp.path(), true, Lang::En);
        let r0 = crate::tui_style::lang_revision();
        init(Some("dark"), tmp.path(), true, Lang::En);
        assert_eq!(
            crate::tui_style::lang_revision(),
            r0,
            "重复 init 同一语言不应 bump revision"
        );
        crate::tui_style::set_lang(Lang::Zh);
    }
}
