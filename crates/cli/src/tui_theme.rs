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

/// 主题：soxbot 消费的 pi token 子集（`None` = 终端默认色，渲染时不加码）。
#[derive(Debug, Clone)]
pub struct Theme {
    pub name: String,
    pub appearance: Appearance,
    /// 用户提示词（pi userMessage 蓝系）。
    pub user: Option<Srgb>,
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

const fn rgb(r: u8, g: u8, b: u8) -> Option<Srgb> {
    Some(Srgb { r, g, b })
}

/// pi dark 主题烘焙值（#dee0e1 等 9 token；okhsl.rs 测试与 node 现算双锚定）。
#[must_use]
pub fn built_in(name: &str) -> Theme {
    match name {
        "light" => Theme {
            name: "light".into(),
            appearance: Appearance::Light,
            user: rgb(47, 120, 153),      // #2f7899 mdLink/blue
            assistant: rgb(59, 63, 65),   // #3b3f41 text
            thinking: rgb(124, 134, 140), // #7c868c thinkingText
            tool_ok: rgb(51, 126, 88),    // #337e58 success
            tool_err: rgb(200, 37, 61),   // #c8253d error
            muted: rgb(103, 113, 118),    // #677176 muted
            dim: rgb(135, 144, 149),      // #879095 dim
            warning: rgb(143, 104, 2),    // #8f6802 warning
            accent: rgb(116, 89, 180),    // #7459b4 accent
        },
        _ => Theme {
            name: "dark".into(),
            appearance: Appearance::Dark,
            user: rgb(105, 173, 208),      // #69add0 mdLink/blue
            assistant: rgb(222, 224, 225), // #dee0e1 text
            thinking: rgb(150, 160, 164),  // #96a0a4 thinkingText
            tool_ok: rgb(104, 183, 141),   // #68b78d success
            tool_err: rgb(234, 127, 129),  // #ea7f81 error
            muted: rgb(157, 165, 169),     // #9da5a9 muted
            dim: rgb(126, 136, 142),       // #7e888e dim
            warning: rgb(205, 154, 34),    // #cd9a22 warning
            accent: rgb(167, 152, 215),    // #a798d7 accent
        },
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

/// 安装主题（`/theme` 热切换入口；下一次渲染即用新色）。
pub fn install(t: Theme) {
    *theme_cell()
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::new(t);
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

fn fg_sgr(c: &Srgb, m: ColorMode) -> String {
    match m {
        ColorMode::TrueColor => format!("38;2;{};{};{}", c.r, c.g, c.b),
        ColorMode::Ansi256 => format!("38;5;{}", ansi256_nearest(c)),
        ColorMode::Ansi16 => String::new(), // 16 色档走遗留表，不逐角色现算
    }
}

/// 角色 → SGR 参数串（空 = 不加码）。truecolor/256 档按当前主题取色，
/// thinking 附 faint（2;）维持层级；16 色档走遗留表（P0 粗体色码保留）。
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
    let faint = matches!(role, crate::tui_style::Role::Thinking);
    match c {
        Some(c) => {
            let fg = fg_sgr(&c, m);
            if faint && !fg.is_empty() {
                format!("2;{fg}")
            } else if faint {
                "2".to_string()
            } else {
                fg
            }
        }
        None => if faint { "2" } else { "" }.to_string(),
    }
}

// ── 装配入口 ──────────────────────────────────────────────────────────

/// 生产初始化（main.rs `cmd_tui` 调用）：红线探测（非 TTY/NO_COLOR 不启用、不查询）→
/// 降级链探测 → 主题装配（失败 fail-soft 落 dark 并明示）。
pub fn init(cfg_theme: Option<&str>, themes_dir: &std::path::Path) {
    let tty = std::io::IsTerminal::is_terminal(&std::io::stdout());
    crate::tui_style::set_enabled(tty && std::env::var_os("NO_COLOR").is_none());
    if crate::tui_style::enabled() {
        set_mode(detect_mode());
    }
    match startup_theme(cfg_theme, themes_dir) {
        Ok(Some(t)) => install(t),
        Ok(None) => {}
        Err((name, e)) => {
            // fail-soft：落 dark 不阻塞会话；错误明示（stderr 在 alternate screen 前后均可见）。
            eprintln!("soxbot: 主题「{name}」加载失败：{e}（落 dark）");
            install(built_in("dark"));
        }
    }
}

/// 启动主题决策（纯逻辑可测）：红线未启用 ⇒ None（不动全局态）；
/// 启用 ⇒ 解析主题（失败返回 (名字, 错误) 供调用方 fail-soft）。
pub fn startup_theme(
    cfg_theme: Option<&str>,
    themes_dir: &std::path::Path,
) -> Result<Option<Theme>, (String, String)> {
    if !crate::tui_style::enabled() {
        return Ok(None);
    }
    let name = cfg_theme.unwrap_or("system");
    resolve(name, themes_dir).map(Some).map_err(|e| (name.to_string(), e))
}

/// 主题名 → 主题。
#[must_use]
pub fn resolve(name: &str, themes_dir: &std::path::Path) -> Result<Theme, String> {
    match name {
        "dark" | "light" => Ok(built_in(name)),
        // P5a 桩：system 主题生成器在 P5c 接线（OSC 查询 + 生成）；此处先落 dark 保可用。
        "system" => Ok(built_in("dark")),
        custom => {
            let path = themes_dir.join(format!("{custom}.json"));
            load_custom(&path)
        }
    }
}

/// 自定义主题文件（`~/.soxbot/themes/<name>.json`）：
/// `{"name": "...", "appearance": "dark|light", "colors": {"user": "#hex", ...}}`
/// ——缺省 token 落 dark 同名值（部分覆盖友好）；未知键忽略（前向兼容）。
#[must_use]
pub fn load_custom(path: &std::path::Path) -> Result<Theme, String> {
    let raw =
        std::fs::read_to_string(path).map_err(|e| format!("读取 {} 失败：{e}", path.display()))?;
    let v: serde_json::Value = serde_json::from_str(&raw).map_err(|e| format!("解析失败：{e}"))?;
    let mut t = built_in(
        v.get("appearance")
            .and_then(|a| a.as_str())
            .unwrap_or("dark"),
    );
    if let Some(n) = v.get("name").and_then(|n| n.as_str()) {
        t.name = n.to_string();
    }
    let hex = |s: &str| -> Result<Srgb, String> {
        let h = s.trim().trim_start_matches('#');
        if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!("非法色值「{s}」（需 #rrggbb）"));
        }
        Ok(Srgb {
            r: u8::from_str_radix(&h[0..2], 16).map_err(|e| e.to_string())?,
            g: u8::from_str_radix(&h[2..4], 16).map_err(|e| e.to_string())?,
            b: u8::from_str_radix(&h[4..6], 16).map_err(|e| e.to_string())?,
        })
    };
    if let Some(colors) = v.get("colors").and_then(|c| c.as_object()) {
        for (k, val) in colors {
            let s = val
                .as_str()
                .ok_or_else(|| format!("colors.{k} 需为字符串"))?;
            let c = hex(s)?;
            match k.as_str() {
                "user" => t.user = Some(c),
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

    /// 降级链探测（env 注入不跨测试安全——只测纯解析分支的静态锚点）。
    #[test]
    fn ansi256_nearest_anchors() {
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
        use crate::tui_style::Role;
        install(built_in("dark"));
        set_mode(ColorMode::TrueColor);
        assert_eq!(role_sgr(Role::User), "38;2;105;173;208");
        assert_eq!(role_sgr(Role::Assistant), "38;2;222;224;225");
        assert_eq!(role_sgr(Role::Thinking), "2;38;2;150;160;164");
        assert_eq!(role_sgr(Role::ToolOk), "38;2;104;183;141");
        assert_eq!(role_sgr(Role::ToolErr), "38;2;234;127;129");
        set_mode(ColorMode::Ansi256);
        assert_eq!(role_sgr(Role::User), "38;5;74"); // #69add0 → 立方 (95,175,215) 最近项
        assert_eq!(role_sgr(Role::Thinking), "2;38;5;247"); // #96a0a4 → 灰阶 158（247 号）
        set_mode(ColorMode::Ansi16);
        assert_eq!(role_sgr(Role::User), "1;36");
        assert_eq!(role_sgr(Role::Thinking), "2;35");
        // None token（终端默认色）→ 空/faint 属性。
        let mut t = built_in("dark");
        t.assistant = None;
        t.thinking = None;
        install(t);
        set_mode(ColorMode::TrueColor);
        assert_eq!(role_sgr(Role::Assistant), "");
        assert_eq!(role_sgr(Role::Thinking), "2");
        // 还原默认（防污染其他并行测试的全局读）。
        install(built_in("dark"));
        set_mode(ColorMode::TrueColor);
    }

    /// 自定义主题：部分覆盖 + 未知 token 忽略 + 非法色值 fail-loud + 缺文件明示。
    #[test]
    fn load_custom_partial_and_errors() {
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
        assert!(err.contains("nothex"), "{err}");
        assert!(
            load_custom(&tmp.path().join("nope.json")).is_err(),
            "缺文件报错"
        );
    }

    /// 降级链解析矩阵：COLORTERM 优先 → TERM 256color → 16 色。
    #[test]
    fn parse_mode_matrix() {
        use ColorMode::{Ansi16, Ansi256, TrueColor};
        assert_eq!(parse_mode(Some("truecolor"), None), TrueColor);
        assert_eq!(parse_mode(Some("24bit"), Some("xterm")), TrueColor);
        assert_eq!(parse_mode(Some("color"), None), TrueColor);
        assert_eq!(parse_mode(Some("yes"), Some("xterm-256color")), Ansi256);
        assert_eq!(parse_mode(None, Some("xterm-256color")), Ansi256);
        assert_eq!(parse_mode(None, Some("xterm")), Ansi16);
        assert_eq!(parse_mode(None, None), Ansi16);
    }

    /// 启动主题决策：红线未启用 ⇒ None 不动全局；启用 ⇒ 解析结果；坏名 ⇒ (名, 错误)。
    #[test]
    fn startup_theme_gates_and_resolves() {
        use crate::tui_style::set_enabled;
        let tmp = tempfile::tempdir().expect("tempdir");
        // 降级态（默认）：None——不装配。
        set_enabled(false);
        assert!(startup_theme(Some("dark"), tmp.path()).expect("ok").is_none());
        // 启用：内置直配。
        set_enabled(true);
        let t = startup_theme(Some("dark"), tmp.path()).expect("ok").expect("theme");
        assert_eq!(t.name, "dark");
        // 启用 + 坏名：错误带名字。
        let err = startup_theme(Some("nope"), tmp.path()).expect_err("err");
        assert_eq!(err.0, "nope");
        assert!(err.1.contains("nope"), "{err:?}");
        set_enabled(false);
    }

    /// 自定义主题全 token 覆盖 + colors 值非字符串错误 + JSON 坏文错误。
    #[test]
    fn load_custom_full_tokens_and_value_errors() {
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
        assert!(e1.contains("colors.user"), "{e1}");
        // JSON 坏文 ⇒ 解析错误。
        let badj = tmp.path().join("badj.json");
        std::fs::write(&badj, "{oops").expect("write");
        let e2 = load_custom(&badj).expect_err("坏 JSON");
        assert!(e2.contains("解析失败"), "{e2}");
    }

    /// fg 空值与 16 色档的 role_sgr 出口：None+faint ⇒ "2"；Ansi16 走遗留表全五角色。
    #[test]
    fn role_sgr_none_and_legacy_paths() {
        use crate::tui_style::Role;
        let mut t = built_in("dark");
        t.thinking = None;
        t.tool_err = None;
        install(t);
        set_mode(ColorMode::TrueColor);
        assert_eq!(role_sgr(Role::Thinking), "2");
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
        // stdout 非 TTY（测试环境）⇒ init 后保持降级——红线闸门生效。
        crate::tui_style::set_enabled(false);
        init(Some("dark"), std::path::Path::new("/tmp"));
        assert!(!crate::tui_style::enabled());
        // 强制启用态 + 坏名：fail-soft 落 dark（stderr 提示，不 panic）。
        crate::tui_style::set_enabled(true);
        let tmp = tempfile::tempdir().expect("tempdir");
        init(Some("nope"), tmp.path());
        assert_eq!(current().name, "dark");
        // 恢复。
        crate::tui_style::set_enabled(false);
    }

    /// resolve：内置名直配；system 桩=P5c 前 dark 保可用。
    #[test]
    fn resolve_builtin_and_system_stub() {
        let tmp = tempfile::tempdir().expect("tempdir");
        assert_eq!(resolve("dark", tmp.path()).expect("dark").name, "dark");
        assert_eq!(resolve("light", tmp.path()).expect("light").name, "light");
        assert_eq!(resolve("system", tmp.path()).expect("system").name, "dark");
        assert!(resolve("nope", tmp.path()).is_err());
    }
}
