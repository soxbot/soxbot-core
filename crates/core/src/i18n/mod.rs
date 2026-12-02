//! 语言判定与 prompt 文案选择（#173）。
//!
//! # 为什么需要
//!
//! prompt 面（基座提示 / 能力段 / 角色段 / 技能段 / 压缩模板 / 工具描述）此前是**中文写死**，
//! 与「模型用什么语言思考、按用户输入语言作答」无关——中文模板会把非中文用户的会话
//! 拉回中文，且 prompt 本身对模型的语种暗示与用户输入冲突。
//!
//! 本模块给出**一条判定链 + 一个文案开关**：
//!
//! 1. 支持语言 = `zh` / `en` / `ja`；**列表外一律回落 `en`**（含空值、脏值、未知语言）；
//! 2. 判定优先级（高 → 低）：
//!    `config.lang`（用户经 `/settings` 显式覆盖）> `LC_ALL` > `LC_MESSAGES` > `LANG`
//!    > 平台探测（macOS `AppleLocale` / Windows `GetUserDefaultLocaleName`）> `en`；
//! 3. **系统提示等 prompt 内容统一用英文**（英文是模型指令遵循最稳的语种，也是本仓
//!    对外可复现的基线）；语种偏好通过一句显式指令交给模型（见 [`language_directive`]）。
//!
//! # 为什么 prompt 不按语言翻译
//!
//! 三份平行 prompt（zh/en/ja）会让**缓存前缀**在语言切换时整体失效，且三份文案必然漂移
//! （改一处漏两处）。本仓选择：**prompt 只有英文一份**，模型行为的多语言由
//! 「按用户输入语言回答」这条指令承担——这也是 pi / Claude Code 的实际做法。
//!
//! # 平台探测的边界（诚实登记）
//!
//! * Linux/BSD：只有环境变量可用（`LC_ALL`/`LC_MESSAGES`/`LANG`），**不**读
//!   `/etc/locale.conf`（那是系统默认，不是会话选择；读它会把「系统装的是 zh_CN」
//!   误当成「用户要说中文」）；
//! * macOS：`LANG` 常为空（Terminal 默认不导出），故补 `AppleLocale`（`defaults read -g`，
//!   只读、无副作用）；读取失败 ⇒ 静默跳过（探测是**尽力而为**，不 fail-loud）；
//! * Windows：`GetUserDefaultLocaleName` 经 `powershell` 只读调用（不新增依赖、不引入
//!   `unsafe`——本工作区 `unsafe_code = "forbid"`）；读取失败/无 powershell ⇒ 静默跳过。
//!
//! 探测全部失败 ⇒ `en`（**确定性**回落，不猜）。

use std::process::Command;

pub mod messages;

pub use messages::Key;

/// 模块名（`core::lib::MODULES` 同款惯例）。
pub const NAME: &str = "i18n";

// `Lang` 本体已下移 `soxbot-protocol::lang`（Epic #169 T5-F：让 shell-tui / cli 在不依赖
// core 的白名单约束下也能共享同一语种类型；`Lang` 是纯类型，不破协议层零依赖契约）。
// core 经 re-export 保持既有 `crate::i18n::Lang` 路径零改动。
pub use soxbot_protocol::lang::Lang;

/// 环境变量读取面（可注入 ⇒ 判定链**可测**、不受测试进程真实环境影响）。
///
/// 生产用 [`EnvSource::process`]；测试用 [`EnvSource::fixed`]。
#[derive(Debug, Clone, Default)]
pub struct EnvSource {
    /// `config.lang`（`/settings` 显式覆盖；最高优先级）。
    pub config_lang: Option<String>,
    /// `LC_ALL`
    pub lc_all: Option<String>,
    /// `LC_MESSAGES`
    pub lc_messages: Option<String>,
    /// `LANG`
    pub lang: Option<String>,
    /// 平台探测结果（macOS `AppleLocale` / Windows `GetUserDefaultLocaleName`）；
    /// `None` = 未探测或探测失败。
    pub platform_locale: Option<String>,
}

impl EnvSource {
    /// 从真实进程环境构造（**不**做平台探测——探测见 [`detect_platform_locale`]）。
    #[must_use]
    pub fn process() -> Self {
        let get = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        Self {
            config_lang: None,
            lc_all: get("LC_ALL"),
            lc_messages: get("LC_MESSAGES"),
            lang: get("LANG"),
            platform_locale: None,
        }
    }

    /// 测试用：全部固定值。
    #[must_use]
    pub fn fixed(
        config_lang: Option<&str>,
        lc_all: Option<&str>,
        lc_messages: Option<&str>,
        lang: Option<&str>,
        platform_locale: Option<&str>,
    ) -> Self {
        let own = |v: Option<&str>| v.map(str::to_string);
        Self {
            config_lang: own(config_lang),
            lc_all: own(lc_all),
            lc_messages: own(lc_messages),
            lang: own(lang),
            platform_locale: own(platform_locale),
        }
    }

    /// 按判定链求语言（见模块文档的优先级）。
    ///
    /// ★ **`config.lang` 非法值不静默吞**：它来自 `/settings` 的显式输入，
    ///   写配置前由 `runtime::config_ops` 复验拒绝；此处若仍见到脏值（手改配置），
    ///   按「列表外回落 `en`」处理，并由调用方（`resolve` 的 `notes`）告知。
    #[must_use]
    pub fn resolve(&self) -> Resolved {
        // ① 显式配置优先（含显式非法值 ⇒ 回落 en，但留痕）。
        if let Some(raw) = self.config_lang.as_deref() {
            let parsed = Lang::parse(raw);
            return Resolved {
                lang: parsed.unwrap_or(Lang::En),
                source: Source::Config,
                invalid: parsed.is_none().then(|| raw.to_string()),
            };
        }
        // ②–⑤ 环境变量（LC_ALL > LC_MESSAGES > LANG）。
        for (raw, source) in [
            (self.lc_all.as_deref(), Source::LcAll),
            (self.lc_messages.as_deref(), Source::LcMessages),
            (self.lang.as_deref(), Source::Lang),
        ] {
            if let Some(lang) = raw.and_then(Lang::parse) {
                return Resolved {
                    lang,
                    source,
                    invalid: None,
                };
            }
        }
        // ⑥ 平台探测。
        if let Some(lang) = self.platform_locale.as_deref().and_then(Lang::parse) {
            return Resolved {
                lang,
                source: Source::Platform,
                invalid: None,
            };
        }
        // ⑦ 回落（确定性）。
        Resolved {
            lang: Lang::En,
            source: Source::Default,
            invalid: None,
        }
    }
}

/// 判定结果来源（`/settings` 与 `sox doctor` 可核；**不造数**：如实标出处）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// `config.lang`（用户显式覆盖）。
    Config,
    /// `LC_ALL`。
    LcAll,
    /// `LC_MESSAGES`。
    LcMessages,
    /// `LANG`。
    Lang,
    /// 平台探测（macOS `AppleLocale` / Windows 用户默认 locale）。
    Platform,
    /// 全未命中 ⇒ 回落 `en`。
    Default,
}

impl Source {
    /// 该来源对应的文案键（**单一真源**：`label` 与扫描门禁共用）。
    #[must_use]
    pub fn key(self) -> Key {
        match self {
            Source::Config => Key::SourceConfig,
            Source::LcAll => Key::SourceLcAll,
            Source::LcMessages => Key::SourceLcMessages,
            Source::Lang => Key::SourceLang,
            Source::Platform => Key::SourcePlatform,
            Source::Default => Key::SourceDefault,
        }
    }

    /// 展示名（`/settings` 用）。
    ///
    /// ★ **保留无参形态**（第一刀的调用面不破坏）：标识符类来源（`config.lang` /
    ///   `LC_ALL` / `LC_MESSAGES` / `LANG`）三语同形，故 zh 面与原文一致；
    ///   需要按语言取词时用 [`Source::label_in`]。
    #[must_use]
    pub fn label(self) -> &'static str {
        self.key().get(Lang::Zh)
    }

    /// 按语言取展示名（Epic #169 AC-3）。
    #[must_use]
    pub fn label_in(self, lang: Lang) -> &'static str {
        self.key().get(lang)
    }
}

/// 判定结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    /// 生效语言。
    pub lang: Lang,
    /// 判定来源（可核）。
    pub source: Source,
    /// `config.lang` 的非法原值（仅 `source = Config` 且值不在值域时）。
    pub invalid: Option<String>,
}

impl Resolved {
    /// 生效语言。
    #[must_use]
    pub fn lang(&self) -> Lang {
        self.lang
    }

    /// 供 `/settings` 的一行摘要（含来源；非法值显式标注）。
    ///
    /// ★ **语种由生效语言决定**（AC-3 / AC-4）：`lang=en` 时整行英文。
    ///   非法值回落时，摘要用**回落后的语言**书写，并显式标出已回落。
    #[must_use]
    pub fn summary(&self) -> String {
        let lang = self.lang;
        let source = self.source.label_in(lang);
        match &self.invalid {
            Some(raw) => Key::SummaryInvalidFallback.render(
                lang,
                &[lang.tag(), source, raw, &Lang::ALL.map(Lang::tag).join("/")],
            ),
            None => Key::SummaryPlain.render(lang, &[lang.tag(), source]),
        }
    }
}

/// 平台 locale 探测（尽力而为；失败 ⇒ `None`，不 fail-loud）。
///
/// * macOS：`defaults read -g AppleLocale`（如 `zh_CN`）；只读。
/// * Windows：`powershell -NoProfile -Command "GetUserDefaultLocaleName"`（如 `zh-CN`）；只读。
/// * 其余平台：`None`（Linux/BSD 只看环境变量——见模块文档的边界说明）。
#[must_use]
pub fn detect_platform_locale() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        read_command_output("defaults", &["read", "-g", "AppleLocale"])
    }
    #[cfg(windows)]
    {
        read_command_output(
            "powershell",
            &[
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "[System.Globalization.CultureInfo]::CurrentCulture.Name",
            ],
        )
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        None
    }
}

/// 跑一条只读命令取首行（失败/空/非 UTF-8 ⇒ `None`）。
fn read_command_output(bin: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(bin).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().next()?.trim();
    (!line.is_empty()).then(|| line.to_string())
}

/// 生效语言（生产路径：进程环境 + 平台探测；`config.lang` 由调用方先塞进 [`EnvSource`]）。
#[must_use]
pub fn resolve_lang(config_lang: Option<&str>) -> Resolved {
    let mut env = EnvSource::process();
    env.config_lang = config_lang.map(str::to_string);
    env.platform_locale = detect_platform_locale();
    env.resolve()
}

/// 交给模型的**语种指令**（拼在基座提示末尾）。
///
/// ★ 只表达**行为要求**，具体语种由用户的输入决定；`lang` 只回答「用户输入没有语言
///   信号时（只给了个路径、只敲了一条命令）默认用哪种语言」——这样 `config.lang`
///   才有实际作用（否则它只是个界面字符串）。
///
/// ★ 指令本身英文书写（prompt 面统一英文）；`Chinese`/`Japanese` 是**语言名**，
///   不是把指令翻译成中文——两者不矛盾。
/// **#198 T1**：平台 locale → 缺省币种映射（业主裁定 A）。
///
/// ★ 与 `Lang` 三语归一**解耦**（Issue #198 P2 断层）：`Lang` 只有 `Zh|En|Ja` 三值，
/// `en-GB`/`en-AU` 等 locale 会被 `Lang::parse` 塔缩为 `En`——若按 `Lang` 映射，
/// 8 币种中 GBP/EUR/AUD/SGD/KRW **永远成不了缺省**（只能 `/settings` 手设）。
/// 故本函数直接吃 `detect_platform_locale()` / `LC_*` 的**原始串**（`en_GB` / `en-GB`
/// 两种分隔符都接受），不经 `Lang::parse`。
///
/// 覆盖口径（业主批准的 7 条 + fallback）：
/// `zh→CNY`、`ja→JPY`、`en-GB→GBP`、`en-AU→AUD`、`en-SG→SGD`、`ko→KRW`、
/// `de/fr/es/it→EUR`、其余（含 `en` 裸值）→ `USD`。
#[must_use]
pub fn currency_for_locale(locale: &str) -> &'static str {
    // 规范化：`_` → `-`，取小写；region 取第二段。
    let norm = locale.replace('_', "-").to_lowercase();
    let mut segs = norm.split('-');
    let lang = segs.next().unwrap_or("");
    let region = segs.next().unwrap_or("");
    match (lang, region) {
        ("zh", _) => "CNY",
        ("ja", _) => "JPY",
        ("ko", _) => "KRW",
        ("en", "gb") => "GBP",
        ("en", "au") => "AUD",
        ("en", "sg") => "SGD",
        ("de", _) | ("fr", _) | ("es", _) | ("it", _) => "EUR",
        _ => "USD",
    }
}

pub fn language_directive(lang: Lang) -> String {
    format!(
        "## Language\n\
         Reply in the language the user writes in. If the user writes Chinese, answer in Chinese; \
         if Japanese, answer in Japanese; if English, answer in English. \
         Switch language immediately when the user switches. \
         If a message carries no language signal (a bare path, a single command, a one-word \
         acknowledgement), default to {default}. \
         Keep code, identifiers, file paths, shell commands, and error messages verbatim — \
         do not translate them.",
        default = lang.english_name()
    )
}

/// Issue #201 S1（4.5）：把「名清单」渲染为**可读串**，空清单 ⇒ `Key::RolNone` 取词。
///
/// 用途：工具集变化通知（`run.rs` 组装点）里「新增 {}，移除 {}」两处占位符。
/// 三语分隔符统一用 `, `（ASCII 逗号 + 空格）——工具名是标识符，不本地化标点，
/// 与 wire / 日志里的清单形态一致（避免同一清单在模型面与日志面呈现不同）。
#[must_use]
pub fn join_or_none(names: &[&str], lang: Lang) -> String {
    if names.is_empty() {
        Key::RolNone.render(lang, &[])
    } else {
        names.join(", ")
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

    /// 判定链优先级：config > LC_ALL > LC_MESSAGES > LANG > 平台 > 默认。
    #[test]
    fn precedence_is_config_then_env_then_platform_then_default() {
        // 全给 ⇒ config 赢。
        let r = EnvSource::fixed(
            Some("ja"),
            Some("zh_CN.UTF-8"),
            Some("zh"),
            Some("zh"),
            Some("zh"),
        )
        .resolve();
        assert_eq!((r.lang, r.source), (Lang::Ja, Source::Config));

        // 无 config ⇒ LC_ALL 赢。
        let r = EnvSource::fixed(
            None,
            Some("zh_CN.UTF-8"),
            Some("ja"),
            Some("ja"),
            Some("ja"),
        )
        .resolve();
        assert_eq!((r.lang, r.source), (Lang::Zh, Source::LcAll));

        // 无 LC_ALL ⇒ LC_MESSAGES。
        let r = EnvSource::fixed(None, None, Some("ja_JP.UTF-8"), Some("zh"), Some("zh")).resolve();
        assert_eq!((r.lang, r.source), (Lang::Ja, Source::LcMessages));

        // 只剩 LANG。
        let r = EnvSource::fixed(None, None, None, Some("zh_CN.UTF-8"), Some("ja")).resolve();
        assert_eq!((r.lang, r.source), (Lang::Zh, Source::Lang));

        // 环境全空 ⇒ 平台探测。
        let r = EnvSource::fixed(None, None, None, None, Some("ja_JP")).resolve();
        assert_eq!((r.lang, r.source), (Lang::Ja, Source::Platform));

        // 全空 ⇒ 回落 en（确定性）。
        let r = EnvSource::fixed(None, None, None, None, None).resolve();
        assert_eq!((r.lang, r.source), (Lang::En, Source::Default));
    }

    /// ★ 关键语义：**非法 config 值不得静默**——回落 en 且留痕（`/settings` 可见）。
    ///
    /// ★ Epic #169 AC-10 差异登记：摘要文案**跟随生效语言**（此处 `fr` ⇒ 回落 `en`
    ///   ⇒ 英文书写），故断言从旧中文串 `"已回落 en"` 改为「三语任一都不静默」的
    ///   语义断言：**三种语言下都点名原值、都点明已回落**。测试意图不变。
    #[test]
    fn invalid_config_lang_falls_back_and_is_reported() {
        let r = EnvSource::fixed(Some("fr"), Some("zh_CN"), None, None, None).resolve();
        assert_eq!(r.lang, Lang::En, "列表外回落 en");
        assert_eq!(r.source, Source::Config);
        assert_eq!(r.invalid.as_deref(), Some("fr"));
        let s = r.summary();
        // 生效语言是 en ⇒ 英文摘要，且必须：点名原值 fr、点明回落、给出值域。
        assert!(s.contains("fr"), "摘要必须点名非法原值：{s}");
        assert!(s.contains("fell back to en"), "摘要必须点明已回落：{s}");
        assert!(s.contains("zh/en/ja"), "摘要必须给出值域：{s}");
    }

    /// AC-10 护栏（Epic #169）：**`lang=zh` 时中文用户看到的摘要不变**。
    ///
    /// 这是「迁移到文案表不得顺手改坏中文面」的机械证据 —— 逐字比对第一刀的原文。
    #[test]
    fn zh_summary_is_byte_identical_to_first_cut() {
        let cases = [
            (
                EnvSource::fixed(Some("zh"), None, None, None, None).resolve(),
                "zh（来源：config.lang）",
            ),
            (
                EnvSource::fixed(None, Some("zh_CN.UTF-8"), None, None, None).resolve(),
                "zh（来源：LC_ALL）",
            ),
            (
                EnvSource::fixed(None, None, Some("zh_CN"), None, None).resolve(),
                "zh（来源：LC_MESSAGES）",
            ),
            (
                EnvSource::fixed(None, None, None, Some("zh_CN"), None).resolve(),
                "zh（来源：LANG）",
            ),
            (
                EnvSource::fixed(None, None, None, None, Some("zh_CN")).resolve(),
                "zh（来源：平台探测）",
            ),
            (
                EnvSource::fixed(Some("zh"), None, None, None, Some("en_US")).resolve(),
                "zh（来源：config.lang）",
            ),
        ];
        for (r, want) in cases {
            assert_eq!(r.lang, Lang::Zh);
            assert_eq!(
                r.summary(),
                want,
                "lang=zh 的摘要必须与第一刀逐字一致（AC-10 护栏）"
            );
        }
    }

    /// 环境变量里的**不支持**语言不阻断判定链（继续往下找，而不是直接回落）。
    #[test]
    fn unsupported_env_value_does_not_stop_the_chain() {
        // LC_ALL=fr（不支持）⇒ 继续看 LC_MESSAGES=ja。
        let r = EnvSource::fixed(None, Some("fr_FR.UTF-8"), Some("ja_JP"), None, None).resolve();
        assert_eq!((r.lang, r.source), (Lang::Ja, Source::LcMessages));
    }

    /// `C` / `POSIX` 视作英文基线（不是「未知」）。
    #[test]
    fn c_and_posix_mean_english() {
        let r = EnvSource::fixed(None, Some("C"), None, None, None).resolve();
        assert_eq!((r.lang, r.source), (Lang::En, Source::LcAll));
        let r = EnvSource::fixed(None, None, Some("POSIX"), None, None).resolve();
        assert_eq!((r.lang, r.source), (Lang::En, Source::LcMessages));
    }

    /// 语种指令：含「按用户输入语言回答」；指令本身**英文**（不含 CJK 字符）；
    /// `config.lang` 只决定「无语言信号时的默认语言」——三种取值各自出现在文案里。
    #[test]
    fn language_directive_is_english_and_follows_user_input() {
        for (lang, name) in [
            (Lang::Zh, "Chinese"),
            (Lang::En, "English"),
            (Lang::Ja, "Japanese"),
        ] {
            let d = language_directive(lang);
            assert!(d.starts_with("## Language"), "{d}");
            assert!(
                d.contains("Reply in the language the user writes in"),
                "{d}"
            );
            assert!(d.contains("Switch language immediately"), "{d}");
            assert!(
                d.contains(&format!("default to {name}")),
                "lang 必须落到「无信号时默认语言」：{lang:?} → {d}"
            );
            assert!(
                !d.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                "指令本身必须是英文（prompt 面统一英文）：{d}"
            );
        }
    }

    /// 真机探测不 panic（值可能为 None——依赖宿主环境，只断言不崩）。
    #[test]
    fn platform_detection_is_infallible() {
        let _ = detect_platform_locale();
    }
}
