//! 支持语言类型 [`Lang`]（值域 / 解析 / 规范标签）。
//!
//! ★ 归属：放在 `soxbot-protocol`（**零依赖叶节点**），使 shell-tui / cli / core /
//!   runtime 都能取到同一个语种类型——`Lang` 本体是纯类型（无 IO、无文案表），
//!   依赖判定链（`EnvSource` / 平台探测）属实现层，留在 `soxbot-core::i18n`
//!   （core 经 `pub use` 转出，既有 `crate::i18n::Lang` 路径零改动）。
//!
//! # 值域与回落
//!
//! 支持语言 = `zh` / `en` / `ja`；**列表外一律回落 `en`**（含空值、脏值、未知语言）。

/// 支持的语言（值域；列表外一律回落 [`Lang::En`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lang {
    /// 中文（`zh` / `zh-CN` / `zh_CN.UTF-8` / `zh-Hans` / `zh-TW` …）。
    Zh,
    /// 英文（`en` / `en-US` / `C` / `POSIX` …）。
    En,
    /// 日文（`ja` / `ja-JP` / `ja_JP.UTF-8` …）。
    Ja,
}

impl Lang {
    /// 全部支持语言（`/settings` 展示与测试遍历用）。
    pub const ALL: [Lang; 3] = [Lang::Zh, Lang::En, Lang::Ja];

    /// 规范标签（`zh` / `en` / `ja`；写配置、展示用）。
    #[must_use]
    pub fn tag(self) -> &'static str {
        match self {
            Lang::Zh => "zh",
            Lang::En => "en",
            Lang::Ja => "ja",
        }
    }

    /// 从**任意** locale 串/标签解析；不认识 ⇒ `None`（调用方决定回落）。
    ///
    /// 接受形态（大小写不敏感、`-` 与 `_` 等价、可带编码与修饰符）：
    /// `zh`、`zh-CN`、`zh_CN.UTF-8`、`zh-Hans-CN`、`en_US.utf8`、`ja_JP@mod` …
    /// `C` / `POSIX` 视作 `en`（POSIX 语义上就是「无本地化」= 英文基线）。
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.is_empty() {
            return None;
        }
        // 去编码（`.UTF-8`）与修饰符（`@mod`），再把 `_` 归一为 `-`。
        let head = s
            .split(['.', '@'])
            .next()
            .unwrap_or("")
            .replace('_', "-")
            .to_ascii_lowercase();
        if head.is_empty() {
            return None;
        }
        // `C` / `POSIX` = 无本地化 ⇒ 英文基线。
        if head == "c" || head == "posix" {
            return Some(Lang::En);
        }
        match head.split('-').next().unwrap_or("") {
            "zh" => Some(Lang::Zh),
            "en" => Some(Lang::En),
            "ja" => Some(Lang::Ja),
            _ => None,
        }
    }

    /// 解析或回落（列表外/空/脏值 ⇒ [`Lang::En`]）。
    #[must_use]
    pub fn parse_or_default(raw: &str) -> Self {
        Self::parse(raw).unwrap_or(Lang::En)
    }

    /// 英文语言名（**prompt 面统一英文** ⇒ 语种名也用英文写在指令里）。
    #[must_use]
    pub fn english_name(self) -> &'static str {
        match self {
            Lang::Zh => "Chinese",
            Lang::En => "English",
            Lang::Ja => "Japanese",
        }
    }
}

impl Default for Lang {
    fn default() -> Self {
        Lang::En
    }
}

impl std::fmt::Display for Lang {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.tag())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 值域解析：常见 locale 形态全部归一到三语；脏值/未知 ⇒ `None`。
    #[test]
    fn parse_covers_real_world_locale_forms() {
        for raw in [
            "zh",
            "zh-CN",
            "zh_CN",
            "zh_CN.UTF-8",
            "zh-Hans-CN",
            "zh_TW.utf8",
            "ZH_cn",
        ] {
            assert_eq!(Lang::parse(raw), Some(Lang::Zh), "{raw}");
        }
        for raw in ["ja", "ja-JP", "ja_JP.UTF-8", "JA"] {
            assert_eq!(Lang::parse(raw), Some(Lang::Ja), "{raw}");
        }
        for raw in ["en", "en-US", "en_GB.UTF-8", "C", "POSIX", "c.UTF-8"] {
            assert_eq!(Lang::parse(raw), Some(Lang::En), "{raw}");
        }
        for raw in ["", "  ", "fr", "de-DE", "zhx", "klingon", ".UTF-8"] {
            assert_eq!(Lang::parse(raw), None, "{raw}");
        }
    }

    /// 列表外一律回落 `en`（不猜、不保留脏值）。
    #[test]
    fn unsupported_falls_back_to_english() {
        for raw in ["fr", "de", "ko", "", "xx-YY"] {
            assert_eq!(Lang::parse_or_default(raw), Lang::En, "{raw}");
        }
    }

    /// 标签 / 语言名 / Display / Default（三语穷举）。
    #[test]
    fn tag_display_default_cover_all() {
        for (lang, tag, name) in [
            (Lang::Zh, "zh", "Chinese"),
            (Lang::En, "en", "English"),
            (Lang::Ja, "ja", "Japanese"),
        ] {
            assert_eq!(lang.tag(), tag);
            assert_eq!(lang.to_string(), tag, "Display == tag");
            assert_eq!(lang.english_name(), name);
        }
        assert_eq!(Lang::default(), Lang::En, "缺省回落 en");
        assert_eq!(Lang::ALL, [Lang::Zh, Lang::En, Lang::Ja]);
    }
}
