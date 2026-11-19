//! pi 内置主题表（dark / light）——**逐字照抄** pi 的
//! `dist/modes/interactive/theme/{dark,light}.json`（`vars` + `colors` 全表 56 token）。
//!
//! 为什么单独立表（#136 TUI-2）：旧 `tui_theme::built_in` 只烘焙了 **9 个手挑 token**
//! （业主口径「主题色要照 pi 全表」）——状态栏/工具块/markdown/思考档位各自需要不同
//! token（`dim`/`borderMuted`/`toolSuccessBg`/`mdHeading`/`thinkingXhigh`…），
//! 手挑子集无法 1:1。本表把 pi 的**色值文本原样**搬过来，由 `crate::okhsl` 现算
//! sRGB（`okhsl.rs` 与 pi `pi-tui/oklab.js` 同源逐常量移植 ⇒ 位级一致）。
//!
//! 值形态（与 pi 相同）：`okhsl(h s% l%)` / `#rgb` / `#rrggbb` / 变量名引用 / `""`（终端默认色）。
//! ★**差异登记**：pi 还允许 `oklch(...)` 与 256 色调色板索引（整数）——本表未用
//! （dark/light 不含这两种形态）；自定义主题若给出这两种形态 ⇒ **fail-loud**
//! （不静默降级成别的颜色）。

use crate::okhsl::{Srgb, okhsl_color};
use soxbot_core::i18n::{Key, Lang};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// 主题层**唯一的**错误体（Epic #169 T3 第四片：`Result<_, String>` 结构性收紧）。
///
/// # 为什么合成一个类型（而不是各函数继续返回 `String`）
///
/// 旧形态的错误体是**预拼好的中文字符串**：`Err(format!("非法色值「{s}」（需 #rrggbb）"))`。
/// 它有两个结构性缺陷：
///
/// 1. **无法按语言渲染**——句子在出错那一刻就被铸成中文，调用点只能原样透传；
/// 2. **无法结构化处理**——载荷（色值串 / token 名 / 路径 / 底层 reason）与模板粘在
///    一个 `String` 里，既无法翻译也不能被调用方区别对待。
///
/// 现在载荷与模板**分开**：变体持有**原样 token**（不翻译：色值、token 名、路径、
/// 底层 `io`/`serde_json` 的 reason），取词与拼装统一走 [`ThemeError::message`]。
/// 与 `args::ArgsError::Invalid(Key, Vec<String>)` 同款判例（台账 §23.1）。
///
/// # 为什么 `Display` 仍渲染中文面
///
/// 保留 `Display` 是为了**不打断既有调用点**（`/theme` 臂的 `{e}`、
/// `built_in` 的 `panic!` 诊断面）——与 `i18n::Source::label()` 同款先例：
/// 无参形态 = zh 面，需要按语言取词时用 [`ThemeError::message`]。
/// `Display` 恒为 zh **不是**漏译：它在 `/theme` 臂里与同样恒为 zh 的前缀
/// `✘ 切换拒绝：` 同处一行（该臂属 `tui_session.rs`，本轮未迁）——
/// 半翻译的边界**整行一致**，不产出「前缀中文、正文英文」的混排。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThemeError {
    /// 主题色值表：变量引用未定义（载荷 = 未定义的变量名，原样）。
    VarUndefined(String),
    /// 主题色值表：变量引用成环（载荷 = 起点色值串，原样）。
    VarCycle(String),
    /// 主题色值：不支持的形态（载荷 = 原样色值串）。
    ColorFormUnsupported(String),
    /// 主题色值：十六进制含非法字符（载荷 = `#` **之后**的原样串）。
    BadHex(String),
    /// 主题色值：十六进制位数不是 3 / 6（载荷 = `#` **之后**的原样串）。
    BadHexLen(String),
    /// 主题色值：`okhsl(...)` 段数不对（载荷 = 括号内原样串）。
    OkhslNeedParts(String),
    /// 主题色值：数值段不可解析（载荷 = 原样段 + 底层 reason）。
    BadNumber(String, String),
    /// 主题色值：色相段不可解析（载荷 = 原样段 + 底层 reason）。
    BadHue(String, String),
    /// 主题色值：饱和/明度越界（载荷 = 括号内原样串）。
    OkhslRange(String),
    /// 自定义主题：文件读不到（载荷 = 路径 + 底层 reason）。
    ReadFailed(PathBuf, String),
    /// 自定义主题：JSON 解析失败（载荷 = 底层 reason）。
    JsonParse(String),
    /// 自定义主题：短名色值非法（载荷 = 原样值；口径 `#rrggbb`）。
    BadColorValue(String),
    /// 自定义主题：`colors.<k>` 不是字符串（载荷 = 键名，原样）。
    ColorNotString(String),
    /// `--no-themes`：自定义主题名被禁用（不读 `themes/` 目录）。
    NoThemesBlocked,
}

impl ThemeError {
    /// 按语言渲染可操作报文（**唯一渲染入口**；同 `ArgsError::message`）。
    ///
    /// # Panics
    ///
    /// 参数个数与键的占位符数不符时 panic（AC-6：宁可响亮失败，也不静默把 `{}` 留在界面上）。
    #[must_use]
    pub fn message(&self, lang: Lang) -> String {
        match self {
            ThemeError::VarUndefined(v) => Key::ThemeVarUndefined.render(lang, &[v]),
            ThemeError::VarCycle(spec) => Key::ThemeVarCycle.render(lang, &[spec]),
            ThemeError::ColorFormUnsupported(spec) => {
                Key::ThemeColorFormUnsupported.render(lang, &[spec])
            }
            ThemeError::BadHex(h) => Key::ThemeBadHex.render(lang, &[h]),
            ThemeError::BadHexLen(h) => Key::ThemeBadHexLen.render(lang, &[h]),
            ThemeError::OkhslNeedParts(inner) => Key::ThemeOkhslNeedParts.render(lang, &[inner]),
            ThemeError::BadNumber(seg, why) => Key::ThemeBadNumber.render(lang, &[seg, why]),
            ThemeError::BadHue(seg, why) => Key::ThemeBadHue.render(lang, &[seg, why]),
            ThemeError::OkhslRange(inner) => Key::ThemeOkhslRange.render(lang, &[inner]),
            ThemeError::ReadFailed(path, why) => {
                Key::ThemeReadFailed.render(lang, &[&path.display().to_string(), why])
            }
            ThemeError::JsonParse(why) => Key::ThemeJsonParse.render(lang, &[why]),
            ThemeError::BadColorValue(s) => Key::ThemeBadColorValue.render(lang, &[s]),
            ThemeError::ColorNotString(k) => Key::ThemeColorNotString.render(lang, &[k]),
            ThemeError::NoThemesBlocked => Key::ThemeNoThemesBlocked.get(lang).to_string(),
        }
    }
}

impl std::fmt::Display for ThemeError {
    /// zh 面（无参形态；见类型文档「为什么 `Display` 仍渲染中文面」）。
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message(Lang::Zh))
    }
}

impl std::error::Error for ThemeError {}

/// 单个十六进制半字节（`0`–`15`）。
///
/// 调用方**必须**先经 `is_ascii_hexdigit` 校验（[`parse_hex`] 的唯一入口即如此）——
/// 故此处 `unwrap_or(0)` 是**不可达兜底**而非静默容错；写成 `Result` 会造出一条
/// 永远不执行的分支（覆盖率门禁会如实指出来，见台账 §22）。
fn nibble(c: u8) -> u8 {
    (c as char).to_digit(16).unwrap_or(0) as u8
}

/// `#rgb` 的一位展开成两位（`a` ⇒ `0xaa`）。
fn expand_nibble(c: u8) -> u8 {
    nibble(c) * 17
}

/// 两个十六进制字符 ⇒ 1 字节（`"a0"` ⇒ `0xa0`）。调用方须先经 `is_ascii_hexdigit` 校验。
///
/// `pub(crate)`：`tui_theme::load_custom` 的短名色值（`#rrggbb`）走同一实现
/// —— 两处各写一遍曾是重复解析逻辑（`from_str_radix` + 错误映射），漂移源。
pub(crate) fn hex_pair(h: &str, i: usize) -> u8 {
    let b = h.as_bytes();
    nibble(b[i]) * 16 + nibble(b[i + 1])
}

/// `#rrggbb`（已校验）⇒ `Srgb`。`tui_theme::load_custom` 的短名色值走这里
/// —— 与 pi 全表 token 共用同一位级口径。
pub(crate) fn hex_rgb(h: &str) -> Srgb {
    Srgb {
        r: hex_pair(h, 0),
        g: hex_pair(h, 2),
        b: hex_pair(h, 4),
    }
}

/// pi token 全表（键序 = `dark.json` 的 `colors` 键序；两主题 token 集一致，有断言）。
pub const TOKEN_NAMES: [&str; 56] = [
    "accent",
    "border",
    "borderAccent",
    "borderMuted",
    "success",
    "error",
    "warning",
    "muted",
    "dim",
    "text",
    "thinkingText",
    "selectedBg",
    "scrollbarTrack",
    "scrollbarThumb",
    "searchMatchBg",
    "searchMatchText",
    "userMessageBg",
    "userMessageText",
    "customMessageBg",
    "customMessageText",
    "customMessageLabel",
    "toolPendingBg",
    "toolSuccessBg",
    "toolErrorBg",
    "toolTitle",
    "toolOutput",
    "mdHeading",
    "mdLink",
    "mdLinkUrl",
    "mdCode",
    "mdCodeBlock",
    "mdCodeBlockBorder",
    "mdQuote",
    "mdQuoteBorder",
    "mdHr",
    "mdListBullet",
    "toolDiffAdded",
    "toolDiffRemoved",
    "toolDiffContext",
    "syntaxComment",
    "syntaxKeyword",
    "syntaxFunction",
    "syntaxVariable",
    "syntaxString",
    "syntaxNumber",
    "syntaxType",
    "syntaxOperator",
    "syntaxPunctuation",
    "thinkingOff",
    "thinkingMinimal",
    "thinkingLow",
    "thinkingMedium",
    "thinkingHigh",
    "thinkingXhigh",
    "thinkingMax",
    "bashMode",
];

/// pi `dark.json` 的 `vars`。
const VARS_DARK: [(&str, &str); 8] = [
    ("text", "okhsl(234 3% 89%)"),
    ("muted", "okhsl(229 6% 67%)"),
    ("violet", "okhsl(295 50% 67%)"),
    ("blue", "okhsl(232 54% 67%)"),
    ("green", "okhsl(159 59% 67%)"),
    ("red", "okhsl(20 72% 67%)"),
    ("yellow", "okhsl(83 88% 67%)"),
    ("blueBg", "okhsl(233 41% 24%)"),
];

/// pi `dark.json` 的 `colors`（值可能是变量名引用）。
const COLORS_DARK: [(&str, &str); 56] = [
    ("accent", "violet"),
    ("border", "okhsl(231 57% 65%)"),
    ("borderAccent", "okhsl(295 53% 64%)"),
    ("borderMuted", "okhsl(229 8% 53%)"),
    ("success", "green"),
    ("error", "red"),
    ("warning", "yellow"),
    ("muted", "muted"),
    ("dim", "okhsl(229 8% 56%)"),
    ("text", "text"),
    ("thinkingText", "okhsl(226 7% 65%)"),
    ("selectedBg", "blueBg"),
    ("scrollbarTrack", "okhsl(237 7% 33%)"),
    ("scrollbarThumb", "okhsl(232 7% 65%)"),
    ("searchMatchBg", "okhsl(53 51% 24%)"),
    ("searchMatchText", "muted"),
    ("userMessageBg", "blueBg"),
    ("userMessageText", "text"),
    ("customMessageBg", "okhsl(295 42% 24%)"),
    ("customMessageText", "muted"),
    ("customMessageLabel", "violet"),
    ("toolPendingBg", "okhsl(229 5% 24%)"),
    ("toolSuccessBg", "okhsl(158 46% 25%)"),
    ("toolErrorBg", "okhsl(19 54% 25%)"),
    ("toolTitle", "text"),
    ("toolOutput", "muted"),
    ("mdHeading", "yellow"),
    ("mdLink", "blue"),
    ("mdLinkUrl", "muted"),
    ("mdCode", "violet"),
    ("mdCodeBlock", "green"),
    ("mdCodeBlockBorder", "muted"),
    ("mdQuote", "muted"),
    ("mdQuoteBorder", "muted"),
    ("mdHr", "muted"),
    ("mdListBullet", "violet"),
    ("toolDiffAdded", "green"),
    ("toolDiffRemoved", "red"),
    ("toolDiffContext", "muted"),
    ("syntaxComment", "muted"),
    ("syntaxKeyword", "blue"),
    ("syntaxFunction", "yellow"),
    ("syntaxVariable", "okhsl(202 58% 67%)"),
    ("syntaxString", "okhsl(52 67% 67%)"),
    ("syntaxNumber", "green"),
    ("syntaxType", "violet"),
    ("syntaxOperator", "muted"),
    ("syntaxPunctuation", "muted"),
    ("thinkingOff", "okhsl(229 8% 49%)"),
    ("thinkingMinimal", "okhsl(232 20% 52%)"),
    ("thinkingLow", "okhsl(232 45% 54%)"),
    ("thinkingMedium", "okhsl(263 59% 56%)"),
    ("thinkingHigh", "okhsl(295 73% 59%)"),
    ("thinkingXhigh", "okhsl(337 81% 61%)"),
    ("thinkingMax", "okhsl(20 99% 63%)"),
    ("bashMode", "okhsl(159 64% 65%)"),
];

/// pi `light.json` 的 `vars`。
const VARS_LIGHT: [(&str, &str); 8] = [
    ("text", "okhsl(225 5% 27%)"),
    ("muted", "okhsl(229 8% 47%)"),
    ("violet", "okhsl(295 60% 46%)"),
    ("blue", "okhsl(231 68% 47%)"),
    ("green", "okhsl(159 75% 46%)"),
    ("red", "okhsl(20 91% 47%)"),
    ("yellow", "okhsl(83 99% 47%)"),
    ("blueBg", "okhsl(235 19% 91%)"),
];

/// pi `light.json` 的 `colors`（值可能是变量名引用）。
const COLORS_LIGHT: [(&str, &str); 56] = [
    ("accent", "violet"),
    ("border", "okhsl(231 67% 55%)"),
    ("borderAccent", "okhsl(295 59% 55%)"),
    ("borderMuted", "okhsl(235 7% 66%)"),
    ("success", "green"),
    ("error", "red"),
    ("warning", "yellow"),
    ("muted", "muted"),
    ("dim", "okhsl(229 7% 59%)"),
    ("text", "text"),
    ("thinkingText", "okhsl(234 8% 55%)"),
    ("selectedBg", "blueBg"),
    ("scrollbarTrack", "okhsl(248 3% 90%)"),
    ("scrollbarThumb", "okhsl(226 7% 65%)"),
    ("searchMatchBg", "okhsl(56 22% 91%)"),
    ("searchMatchText", "muted"),
    ("userMessageBg", "blueBg"),
    ("userMessageText", "text"),
    ("customMessageBg", "okhsl(295 25% 91%)"),
    ("customMessageText", "muted"),
    ("customMessageLabel", "violet"),
    ("toolPendingBg", "okhsl(248 3% 91%)"),
    ("toolSuccessBg", "okhsl(156 21% 91%)"),
    ("toolErrorBg", "okhsl(24 23% 91%)"),
    ("toolTitle", "text"),
    ("toolOutput", "muted"),
    ("mdHeading", "yellow"),
    ("mdLink", "blue"),
    ("mdLinkUrl", "muted"),
    ("mdCode", "violet"),
    ("mdCodeBlock", "green"),
    ("mdCodeBlockBorder", "muted"),
    ("mdQuote", "muted"),
    ("mdQuoteBorder", "muted"),
    ("mdHr", "muted"),
    ("mdListBullet", "violet"),
    ("toolDiffAdded", "green"),
    ("toolDiffRemoved", "red"),
    ("toolDiffContext", "muted"),
    ("syntaxComment", "muted"),
    ("syntaxKeyword", "blue"),
    ("syntaxFunction", "yellow"),
    ("syntaxVariable", "okhsl(203 73% 46%)"),
    ("syntaxString", "okhsl(52 84% 46%)"),
    ("syntaxNumber", "green"),
    ("syntaxType", "violet"),
    ("syntaxOperator", "muted"),
    ("syntaxPunctuation", "muted"),
    ("thinkingOff", "okhsl(223 5% 80%)"),
    ("thinkingMinimal", "okhsl(229 14% 78%)"),
    ("thinkingLow", "okhsl(232 33% 76%)"),
    ("thinkingMedium", "okhsl(264 48% 74%)"),
    ("thinkingHigh", "okhsl(295 62% 72%)"),
    ("thinkingXhigh", "okhsl(337 74% 70%)"),
    ("thinkingMax", "okhsl(20 98% 68%)"),
    ("bashMode", "okhsl(159 74% 55%)"),
];

/// pi 主题调色板（token → 解析后的 sRGB；`None` = 终端默认色 `""`）。
#[derive(Debug, Clone)]
pub struct Palette {
    /// 主题名（`dark` / `light`）。
    pub name: &'static str,
    /// 设计面向的背景（`dark` / `light`）。
    pub appearance: &'static str,
    /// 56 token 全表（键 = [`TOKEN_NAMES`]）。
    pub tokens: BTreeMap<&'static str, Option<Srgb>>,
}

impl Palette {
    /// 取 token 色（未知 token ⇒ `None`）。
    #[must_use]
    pub fn token(&self, name: &str) -> Option<Srgb> {
        self.tokens.get(name).copied().flatten()
    }
}

/// 内置主题（`dark` / `light`）⇒ 调色板；其它名字 ⇒ `None`（由调用方决定 fail-soft 或 fail-loud）。
#[must_use]
pub fn built_in(name: &str) -> Option<Palette> {
    let (vars, colors, appearance): (&[(&str, &str)], &[(&str, &str)], &'static str) = match name {
        "dark" => (&VARS_DARK, &COLORS_DARK, "dark"),
        "light" => (&VARS_LIGHT, &COLORS_LIGHT, "light"),
        _ => return None,
    };
    let mut tokens = BTreeMap::new();
    for (k, v) in colors {
        let spec = resolve_var(v, vars).unwrap_or_else(|e| panic!("pi 主题表 {name}.{k}：{e}"));
        let c = parse_color_spec(spec).unwrap_or_else(|e| panic!("pi 主题表 {name}.{k}：{e}"));
        tokens.insert(*k, c);
    }
    Some(Palette {
        name: if appearance == "dark" {
            "dark"
        } else {
            "light"
        },
        appearance,
        tokens,
    })
}

/// 变量引用解析（支持链式；循环引用 ⇒ 错）。
///
/// `pub(crate)`：`tui_theme::load_custom` 的自定义主题 `vars` 层共用同一实现
/// ——与 pi 内建表（`VARS_DARK`/`VARS_LIGHT`）同口径（链式 + 16 步上限 + 环检测）。
pub(crate) fn resolve_var<'a>(
    spec: &'a str,
    vars: &'a [(&str, &str)],
) -> Result<&'a str, ThemeError> {
    let s = spec.trim();
    if s.is_empty() || s.starts_with('#') || s.starts_with("okhsl(") || s.starts_with("oklch(") {
        return Ok(s);
    }
    let mut cur = s;
    for _ in 0..16 {
        if cur.is_empty()
            || cur.starts_with('#')
            || cur.starts_with("okhsl(")
            || cur.starts_with("oklch(")
        {
            return Ok(cur);
        }
        match vars.iter().find(|(k, _)| *k == cur) {
            Some((_, v)) => cur = v,
            None => return Err(ThemeError::VarUndefined(cur.to_string())),
        }
    }
    Err(ThemeError::VarCycle(s.to_string()))
}

/// 解析 pi 色值形态：`""`（终端默认 ⇒ `Ok(None)`）/ `#rgb` / `#rrggbb` / `okhsl(h s% l%)`。
///
/// 与 pi `pi-tui` 的 `parseColor` 同口径（`h` 度；`s`/`l` 带 `%` ⇒ /100，否则按 0-1）。
/// ★未支持形态 **fail-loud**（pi 允许的 `oklch(...)` 与 256 色索引整数）——不静默换色。
///
/// # Errors
/// 形态不受支持 / 十六进制非法 / `okhsl` 段数或数值非法（均带**原样 token** 载荷）。
pub fn parse_color_spec(spec: &str) -> Result<Option<Srgb>, ThemeError> {
    let s = spec.trim();
    if s.is_empty() {
        return Ok(None);
    }
    if let Some(hex) = s.strip_prefix('#') {
        return parse_hex(hex).map(Some);
    }
    if let Some(inner) = s.strip_prefix("okhsl(").and_then(|r| r.strip_suffix(')')) {
        return parse_okhsl(inner).map(Some);
    }
    Err(ThemeError::ColorFormUnsupported(spec.to_string()))
}

fn parse_hex(h: &str) -> Result<Srgb, ThemeError> {
    if !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(ThemeError::BadHex(h.to_string()));
    }
    match h.len() {
        // `#rgb`：每位展开成两位（`#abc` ⇒ `#aabbcc`）。按**字节**取（已验 ASCII 十六进制）。
        3 => Ok(Srgb {
            r: expand_nibble(h.as_bytes()[0]),
            g: expand_nibble(h.as_bytes()[1]),
            b: expand_nibble(h.as_bytes()[2]),
        }),
        6 => Ok(Srgb {
            r: hex_pair(h, 0),
            g: hex_pair(h, 2),
            b: hex_pair(h, 4),
        }),
        _ => Err(ThemeError::BadHexLen(h.to_string())),
    }
}

fn parse_okhsl(inner: &str) -> Result<Srgb, ThemeError> {
    let parts: Vec<&str> = inner.split_whitespace().collect();
    if parts.len() != 3 {
        return Err(ThemeError::OkhslNeedParts(inner.to_string()));
    }
    let pct = |t: &str| -> Result<f64, ThemeError> {
        match t.strip_suffix('%') {
            Some(v) => v.trim().parse::<f64>().map(|x| x / 100.0),
            None => t.trim().parse::<f64>(),
        }
        .map_err(|e| ThemeError::BadNumber(t.to_string(), e.to_string()))
    };
    let h = parts[0]
        .trim_end_matches("deg")
        .parse::<f64>()
        .map_err(|e| ThemeError::BadHue(parts[0].to_string(), e.to_string()))?;
    let s = pct(parts[1])?;
    let l = pct(parts[2])?;
    if !(0.0..=1.0).contains(&s) || !(0.0..=1.0).contains(&l) {
        return Err(ThemeError::OkhslRange(inner.to_string()));
    }
    Ok(okhsl_color(h, s, l))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(r: u8, g: u8, b: u8) -> Option<Srgb> {
        Some(Srgb { r, g, b })
    }

    /// pi `{theme}.json` 全表金标（RGB 由 pi 自身 `parseColor`+`colorToHex` 现算得出；
    /// 用于证明本表 + `okhsl.rs` 与 pi **位级一致**，而不是「看着差不多」）。
    #[test]
    fn dark_table_matches_pi_bitwise() {
        let p = built_in("dark").expect("内置主题");
        assert_eq!(p.tokens.len(), TOKEN_NAMES.len(), "token 数");
        let golden: [(&str, Option<Srgb>); 56] = [
            ("accent", rgb(167, 152, 215)),
            ("border", rgb(95, 168, 204)),
            ("borderAccent", rgb(160, 142, 213)),
            ("borderMuted", rgb(118, 129, 134)),
            ("success", rgb(104, 183, 141)),
            ("error", rgb(234, 127, 129)),
            ("warning", rgb(205, 154, 34)),
            ("muted", rgb(157, 165, 169)),
            ("dim", rgb(126, 136, 142)),
            ("text", rgb(222, 224, 225)),
            ("thinkingText", rgb(150, 160, 164)),
            ("selectedBg", rgb(33, 59, 73)),
            ("scrollbarTrack", rgb(72, 78, 82)),
            ("scrollbarThumb", rgb(151, 160, 165)),
            ("searchMatchBg", rgb(78, 47, 27)),
            ("searchMatchText", rgb(157, 165, 169)),
            ("userMessageBg", rgb(33, 59, 73)),
            ("userMessageText", rgb(222, 224, 225)),
            ("customMessageBg", rgb(58, 48, 85)),
            ("customMessageText", rgb(157, 165, 169)),
            ("customMessageLabel", rgb(167, 152, 215)),
            ("toolPendingBg", rgb(52, 56, 58)),
            ("toolSuccessBg", rgb(37, 65, 49)),
            ("toolErrorBg", rgb(91, 40, 42)),
            ("toolTitle", rgb(222, 224, 225)),
            ("toolOutput", rgb(157, 165, 169)),
            ("mdHeading", rgb(205, 154, 34)),
            ("mdLink", rgb(105, 173, 208)),
            ("mdLinkUrl", rgb(157, 165, 169)),
            ("mdCode", rgb(167, 152, 215)),
            ("mdCodeBlock", rgb(104, 183, 141)),
            ("mdCodeBlockBorder", rgb(157, 165, 169)),
            ("mdQuote", rgb(157, 165, 169)),
            ("mdQuoteBorder", rgb(157, 165, 169)),
            ("mdHr", rgb(157, 165, 169)),
            ("mdListBullet", rgb(167, 152, 215)),
            ("toolDiffAdded", rgb(104, 183, 141)),
            ("toolDiffRemoved", rgb(234, 127, 129)),
            ("toolDiffContext", rgb(157, 165, 169)),
            ("syntaxComment", rgb(157, 165, 169)),
            ("syntaxKeyword", rgb(105, 173, 208)),
            ("syntaxFunction", rgb(205, 154, 34)),
            ("syntaxVariable", rgb(93, 179, 186)),
            ("syntaxString", rgb(222, 141, 90)),
            ("syntaxNumber", rgb(104, 183, 141)),
            ("syntaxType", rgb(167, 152, 215)),
            ("syntaxOperator", rgb(157, 165, 169)),
            ("syntaxPunctuation", rgb(157, 165, 169)),
            ("thinkingOff", rgb(108, 118, 123)),
            ("thinkingMinimal", rgb(104, 128, 141)),
            ("thinkingLow", rgb(84, 137, 164)),
            ("thinkingMedium", rgb(97, 133, 204)),
            ("thinkingHigh", rgb(151, 118, 229)),
            ("thinkingXhigh", rgb(222, 84, 193)),
            ("thinkingMax", rgb(254, 84, 98)),
            ("bashMode", rgb(94, 178, 134)),
        ];
        for (k, want) in golden {
            assert_eq!(p.token(k), want, "token {k} 色值（pi dark）");
        }
        assert_eq!(p.appearance, "dark");
    }

    /// pi `{theme}.json` 全表金标（RGB 由 pi 自身 `parseColor`+`colorToHex` 现算得出；
    /// 用于证明本表 + `okhsl.rs` 与 pi **位级一致**，而不是「看着差不多」）。
    #[test]
    fn light_table_matches_pi_bitwise() {
        let p = built_in("light").expect("内置主题");
        assert_eq!(p.tokens.len(), TOKEN_NAMES.len(), "token 数");
        let golden: [(&str, Option<Srgb>); 56] = [
            ("accent", rgb(116, 89, 180)),
            ("border", rgb(61, 142, 179)),
            ("borderAccent", rgb(138, 114, 203)),
            ("borderMuted", rgb(154, 162, 167)),
            ("success", rgb(51, 126, 88)),
            ("error", rgb(200, 37, 61)),
            ("warning", rgb(143, 104, 2)),
            ("muted", rgb(103, 113, 118)),
            ("dim", rgb(135, 144, 149)),
            ("text", rgb(59, 63, 65)),
            ("thinkingText", rgb(124, 134, 140)),
            ("selectedBg", rgb(223, 231, 236)),
            ("scrollbarTrack", rgb(225, 227, 228)),
            ("scrollbarThumb", rgb(150, 160, 164)),
            ("searchMatchBg", rgb(237, 227, 221)),
            ("searchMatchText", rgb(103, 113, 118)),
            ("userMessageBg", rgb(223, 231, 236)),
            ("userMessageText", rgb(59, 63, 65)),
            ("customMessageBg", rgb(230, 228, 238)),
            ("customMessageText", rgb(103, 113, 118)),
            ("customMessageLabel", rgb(116, 89, 180)),
            ("toolPendingBg", rgb(228, 229, 230)),
            ("toolSuccessBg", rgb(222, 233, 225)),
            ("toolErrorBg", rgb(238, 226, 225)),
            ("toolTitle", rgb(59, 63, 65)),
            ("toolOutput", rgb(103, 113, 118)),
            ("mdHeading", rgb(143, 104, 2)),
            ("mdLink", rgb(47, 120, 153)),
            ("mdLinkUrl", rgb(103, 113, 118)),
            ("mdCode", rgb(116, 89, 180)),
            ("mdCodeBlock", rgb(51, 126, 88)),
            ("mdCodeBlockBorder", rgb(103, 113, 118)),
            ("mdQuote", rgb(103, 113, 118)),
            ("mdQuoteBorder", rgb(103, 113, 118)),
            ("mdHr", rgb(103, 113, 118)),
            ("mdListBullet", rgb(116, 89, 180)),
            ("toolDiffAdded", rgb(51, 126, 88)),
            ("toolDiffRemoved", rgb(200, 37, 61)),
            ("toolDiffContext", rgb(103, 113, 118)),
            ("syntaxComment", rgb(103, 113, 118)),
            ("syntaxKeyword", rgb(47, 120, 153)),
            ("syntaxFunction", rgb(143, 104, 2)),
            ("syntaxVariable", rgb(40, 122, 129)),
            ("syntaxString", rgb(164, 84, 23)),
            ("syntaxNumber", rgb(51, 126, 88)),
            ("syntaxType", rgb(116, 89, 180)),
            ("syntaxOperator", rgb(103, 113, 118)),
            ("syntaxPunctuation", rgb(103, 113, 118)),
            ("thinkingOff", rgb(194, 200, 202)),
            ("thinkingMinimal", rgb(181, 196, 203)),
            ("thinkingLow", rgb(159, 194, 213)),
            ("thinkingMedium", rgb(162, 183, 224)),
            ("thinkingHigh", rgb(181, 165, 232)),
            ("thinkingXhigh", rgb(229, 133, 205)),
            ("thinkingMax", rgb(254, 116, 121)),
            ("bashMode", rgb(64, 151, 108)),
        ];
        for (k, want) in golden {
            assert_eq!(p.token(k), want, "token {k} 色值（pi light）");
        }
        assert_eq!(p.appearance, "light");
    }

    /// token 集两主题一致 + 名字集合与 `TOKEN_NAMES` 完全一致（防「加了 token 忘了登记」）。
    #[test]
    fn token_names_match_both_themes() {
        let d = built_in("dark").expect("dark");
        let l = built_in("light").expect("light");
        let dk: Vec<&str> = d.tokens.keys().copied().collect();
        let lk: Vec<&str> = l.tokens.keys().copied().collect();
        assert_eq!(dk, lk, "两主题 token 集必须一致");
        assert_eq!(dk.len(), TOKEN_NAMES.len());
        for n in TOKEN_NAMES {
            assert!(d.tokens.contains_key(n), "TOKEN_NAMES 里的 {n} 不在表中");
        }
        assert!(built_in("system").is_none(), "非内置名 ⇒ None");
    }

    /// 变量引用解析：链式 + 未定义 + 成环（fail-loud，不静默）。
    #[test]
    fn var_resolution_chain_and_errors() {
        let vars = [("a", "b"), ("b", "okhsl(200 50% 50%)")];
        assert_eq!(
            resolve_var("a", &vars).expect("链式引用"),
            "okhsl(200 50% 50%)"
        );
        // #169 T3 第四片：错误体已结构化 ⇒ 断言**变体与载荷**，不只断言「is_err」。
        assert_eq!(
            resolve_var("nope", &vars),
            Err(ThemeError::VarUndefined("nope".to_string())),
            "未定义必须报错并点名变量"
        );
        let cyc = [("a", "b"), ("b", "a")];
        assert_eq!(
            resolve_var("a", &cyc),
            Err(ThemeError::VarCycle("a".to_string())),
            "成环必须报错并点名起点"
        );
    }

    /// 色值形态：`#rgb`/`#rrggbb`/`okhsl`/空串=终端默认；未支持形态 fail-loud。
    #[test]
    fn color_spec_forms() {
        assert_eq!(parse_color_spec("").expect("空串"), None);
        assert_eq!(parse_color_spec("  ").expect("空白"), None);
        assert_eq!(
            parse_color_spec("#abc").expect("三位"),
            rgb(0xaa, 0xbb, 0xcc)
        );
        assert_eq!(
            parse_color_spec("#A0b1C2").expect("六位"),
            rgb(0xa0, 0xb1, 0xc2)
        );
        // 与 pi 同口径：`%` ⇒ /100；无 `%` 按 0-1。
        assert_eq!(
            parse_color_spec("okhsl(200 50% 50%)").expect("百分号"),
            Some(okhsl_color(200.0, 0.5, 0.5))
        );
        assert_eq!(
            parse_color_spec("okhsl(200 0.5 0.5)").expect("小数"),
            Some(okhsl_color(200.0, 0.5, 0.5))
        );
        // #169 T3 第四片：逐条钉**变体**（不是只钉「is_err」）——否则「所有错都报同一条
        // 泛化文案」也能通过，用户拿不到可操作的定位信息。
        for (bad, want) in [
            (
                "oklch(0.7 0.1 200)",
                ThemeError::ColorFormUnsupported("oklch(0.7 0.1 200)".into()),
            ),
            ("42", ThemeError::ColorFormUnsupported("42".into())),
            (
                "rgb(1,2,3)",
                ThemeError::ColorFormUnsupported("rgb(1,2,3)".into()),
            ),
            ("#12", ThemeError::BadHexLen("12".into())),
            ("#gggggg", ThemeError::BadHex("gggggg".into())),
            (
                "okhsl(200 50%)",
                ThemeError::OkhslNeedParts("200 50%".into()),
            ),
            (
                "okhsl(200 1.5 0.5)",
                ThemeError::OkhslRange("200 1.5 0.5".into()),
            ),
        ] {
            assert_eq!(parse_color_spec(bad), Err(want), "{bad} 应 fail-loud");
        }
        // 非数值段：载荷 = 原样段 + 底层 reason（reason 由 `f64::parse` 给出，不冻结字面量）。
        match parse_color_spec("okhsl(x 50% 50%)") {
            Err(ThemeError::BadHue(seg, why)) => {
                assert_eq!(seg, "x");
                assert!(!why.is_empty(), "底层 reason 不得丢");
            }
            other => panic!("色相非法应报 BadHue：{other:?}"),
        }
        match parse_color_spec("okhsl(200 x% 50%)") {
            Err(ThemeError::BadNumber(seg, why)) => {
                assert_eq!(seg, "x%");
                assert!(!why.is_empty(), "底层 reason 不得丢");
            }
            other => panic!("数值非法应报 BadNumber：{other:?}"),
        }
    }

    // ────────────── #169 T3 第四片：主题层错误体入表（AC-3 / AC-5 / AC-10） ──────────────

    /// en 面不得含 **CJK 或全角标点**（**半翻译**机械守卫，口径同 `cli_entry` 的 T3 第三片）。
    ///
    /// ★ 为何含全角标点：T3 第三片实测过真缺陷——前缀是英文、标点却是中文全角冒号
    ///   `runtime：`。只查汉字/假名的守卫**抓不到**它（那是**假守卫**，变异验证当场变红）。
    ///   `—`/`…`/`⇒`/`→` 属通用排版符号，**不纳入**（英文文案刻意使用）。
    #[test]
    fn t169_theme_errors_have_no_cjk_in_english() {
        let cjk_or_fullwidth = |s: &str| {
            s.chars().find(|c| {
                let u = *c as u32;
                matches!(u,
                    0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff
                        | 0x3000..=0x303f | 0xff00..=0xffef)
            })
        };
        for e in theme_error_samples() {
            let en = e.message(Lang::En);
            assert!(
                cjk_or_fullwidth(&en).is_none(),
                "ThemeError::{e:?} 的 en 面残留 CJK/全角「{:?}」：{en}",
                cjk_or_fullwidth(&en)
            );
        }
    }

    /// 三语**互不相同**（防「复制中文当译文」）+ 三面均非空（AC-2 的消费面复核）。
    ///
    /// 边界（如实登记）：`ThemeError::NoThemesBlocked` 的 zh 面含 `--no-themes` /
    /// `dark / light / system` 等**标识符**，三语都原样保留 —— 但整句仍不同，
    /// 故本条对全部样本成立（若哪天出现「整句只剩标识符」的键，本条会红 ⇒ 需显式登记豁免）。
    #[test]
    fn t169_theme_errors_differ_across_languages() {
        for e in theme_error_samples() {
            let (zh, en, ja) = (
                e.message(Lang::Zh),
                e.message(Lang::En),
                e.message(Lang::Ja),
            );
            assert!(!zh.trim().is_empty(), "{e:?} zh 面为空");
            assert!(!en.trim().is_empty(), "{e:?} en 面为空");
            assert!(!ja.trim().is_empty(), "{e:?} ja 面为空");
            assert_ne!(zh, en, "{e:?} zh 与 en 相同（疑似漏译）");
            assert_ne!(zh, ja, "{e:?} zh 与 ja 相同（疑似漏译）");
            assert_ne!(en, ja, "{e:?} en 与 ja 相同（疑似漏译）");
        }
    }

    /// **载荷不丢**：每个变体的原样 token 必须出现在渲染结果里（三语皆然）。
    ///
    /// 这条钉的是「结构收紧」最容易引入的回归：把载荷挪进枚举后**忘了在某个语言面
    /// 用上它** ⇒ 用户看到「非法色值「」，却不知道是哪个值非法。
    #[test]
    fn t169_theme_error_payload_survives_every_language() {
        for (e, payloads) in [
            (ThemeError::VarUndefined("violetX".into()), vec!["violetX"]),
            (ThemeError::VarCycle("a→b".into()), vec!["a→b"]),
            (
                ThemeError::ColorFormUnsupported("oklch(0.7 0.1 200)".into()),
                vec!["oklch(0.7 0.1 200)"],
            ),
            (ThemeError::BadHex("gg0000".into()), vec!["gg0000"]),
            (ThemeError::BadHexLen("12".into()), vec!["12"]),
            (
                ThemeError::OkhslNeedParts("200 50%".into()),
                vec!["200 50%"],
            ),
            (
                ThemeError::BadNumber("abc%".into(), "invalid float".into()),
                vec!["abc%", "invalid float"],
            ),
            (
                ThemeError::BadHue("deg".into(), "invalid float".into()),
                vec!["deg", "invalid float"],
            ),
            (
                ThemeError::OkhslRange("200 1.5 0.5".into()),
                vec!["200 1.5 0.5"],
            ),
            (
                ThemeError::ReadFailed(PathBuf::from("/t/x.json"), "No such file".into()),
                vec!["/t/x.json", "No such file"],
            ),
            (
                ThemeError::JsonParse("expected value".into()),
                vec!["expected value"],
            ),
            (ThemeError::BadColorValue("nope".into()), vec!["nope"]),
            (ThemeError::ColorNotString("user".into()), vec!["user"]),
            (ThemeError::NoThemesBlocked, vec![]),
        ] {
            for lang in Lang::ALL {
                let s = e.message(lang);
                for p in &payloads {
                    assert!(s.contains(p), "{e:?} 在 {lang} 面丢了载荷「{p}」：{s}");
                }
            }
        }
    }

    /// **AC-6 / 结构收紧的不变量**：`Display`（无参形态）必须 == zh 面。
    ///
    /// 这条是「收紧而非放宽」的机械证据：`Display` 走 `message(Lang::Zh)`，
    /// 两者**结构上不可能**漂移；若哪天有人在 `Display` 里另写一套字面量，本条即红。
    #[test]
    fn t169_theme_error_display_equals_zh_face() {
        for e in theme_error_samples() {
            assert_eq!(e.to_string(), e.message(Lang::Zh), "{e:?}");
        }
    }

    /// 全部错误变体的样本（**穷尽**：新增变体不登记 ⇒ 上面的三条守卫覆盖不到它）。
    ///
    /// ★ 诚实边界：这里是一份手写清单，「新增变体忘了加样本」拦不住（`match` 不参与）。
    ///   缓解手段是 [`ThemeError::message`] 的穷尽 `match`（新增变体必须写渲染臂 ⇒ 编译期
    ///   逼人面对它），以及本清单紧邻 `message` 定义放在同一模块里（评审一眼可见）。
    fn theme_error_samples() -> Vec<ThemeError> {
        vec![
            ThemeError::VarUndefined("violetX".into()),
            ThemeError::VarCycle("a→b".into()),
            ThemeError::ColorFormUnsupported("oklch(0.7 0.1 200)".into()),
            ThemeError::BadHex("gg0000".into()),
            ThemeError::BadHexLen("12".into()),
            ThemeError::OkhslNeedParts("200 50%".into()),
            ThemeError::BadNumber("abc%".into(), "invalid float".into()),
            ThemeError::BadHue("deg".into(), "invalid float".into()),
            ThemeError::OkhslRange("200 1.5 0.5".into()),
            ThemeError::ReadFailed(PathBuf::from("/t/x.json"), "No such file".into()),
            ThemeError::JsonParse("expected value".into()),
            ThemeError::BadColorValue("nope".into()),
            ThemeError::ColorNotString("user".into()),
            ThemeError::NoThemesBlocked,
        ]
    }
}
