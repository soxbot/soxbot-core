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
use std::collections::BTreeMap;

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
fn resolve_var<'a>(spec: &'a str, vars: &'a [(&str, &str)]) -> Result<&'a str, String> {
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
            None => return Err(format!("变量引用 {cur} 未定义")),
        }
    }
    Err(format!("变量引用成环：{s}"))
}

/// 解析 pi 色值形态：`""`（终端默认 ⇒ `Ok(None)`）/ `#rgb` / `#rrggbb` / `okhsl(h s% l%)`。
///
/// 与 pi `pi-tui` 的 `parseColor` 同口径（`h` 度；`s`/`l` 带 `%` ⇒ /100，否则按 0-1）。
/// ★未支持形态 **fail-loud**（pi 允许的 `oklch(...)` 与 256 色索引整数）——不静默换色。
pub fn parse_color_spec(spec: &str) -> Result<Option<Srgb>, String> {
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
    Err(format!(
        "不支持的色值形态「{spec}」（支持：#rgb / #rrggbb / okhsl(h s% l%) / 空串=终端默认）"
    ))
}

fn parse_hex(h: &str) -> Result<Srgb, String> {
    if !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("非法十六进制「#{h}」"));
    }
    let expand = |d: &str| u8::from_str_radix(d, 16).map_err(|e| e.to_string());
    match h.len() {
        3 => {
            let d: Vec<String> = h.chars().map(|c| format!("{c}{c}")).collect();
            Ok(Srgb {
                r: expand(&d[0])?,
                g: expand(&d[1])?,
                b: expand(&d[2])?,
            })
        }
        6 => Ok(Srgb {
            r: expand(&h[0..2])?,
            g: expand(&h[2..4])?,
            b: expand(&h[4..6])?,
        }),
        _ => Err(format!("非法十六进制「#{h}」（需 3 或 6 位）")),
    }
}

fn parse_okhsl(inner: &str) -> Result<Srgb, String> {
    let parts: Vec<&str> = inner.split_whitespace().collect();
    if parts.len() != 3 {
        return Err(format!("okhsl 需三段「h s% l%」：「okhsl({inner})」"));
    }
    let pct = |t: &str| -> Result<f64, String> {
        match t.strip_suffix('%') {
            Some(v) => v.trim().parse::<f64>().map(|x| x / 100.0),
            None => t.trim().parse::<f64>(),
        }
        .map_err(|e| format!("非法数值「{t}」：{e}"))
    };
    let h = parts[0]
        .trim_end_matches("deg")
        .parse::<f64>()
        .map_err(|e| format!("非法色相「{}」：{e}", parts[0]))?;
    let s = pct(parts[1])?;
    let l = pct(parts[2])?;
    if !(0.0..=1.0).contains(&s) || !(0.0..=1.0).contains(&l) {
        return Err(format!("饱和/明度需 0-1：「okhsl({inner})」"));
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
        assert!(resolve_var("nope", &vars).is_err(), "未定义必须报错");
        let cyc = [("a", "b"), ("b", "a")];
        assert!(resolve_var("a", &cyc).is_err(), "成环必须报错");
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
        for bad in [
            "oklch(0.7 0.1 200)",
            "42",
            "#12",
            "#gggggg",
            "okhsl(200 50%)",
            "okhsl(200 1.5 0.5)",
            "rgb(1,2,3)",
        ] {
            assert!(parse_color_spec(bad).is_err(), "{bad} 应 fail-loud");
        }
    }
}
