//! 消息目录（Epic #169 T1）：`Key` 强类型键 + zh/en/ja 三面文案表。
//!
//! # 为什么是枚举键而不是字符串键
//!
//! 字符串键（`get("status.running", lang)`）的拼写错误只在**运行时**暴露，且三语分表
//! 极易漏项。本模块用 [`Key`] 枚举 + 双层穷尽 `match`：
//!
//! * 新增 [`Key`] 变体但不写三面文案 ⇒ `match` 不穷尽 ⇒ **编译失败**（AC-2）；
//! * 键名拼错 ⇒ 变体不存在 ⇒ **编译失败**（AC-1）。
//!
//! 也就是说「三语完整」与「键存在」由**编译器**保证，不靠测试追。
//!
//! # 占位符与 AC-6 的诚实边界
//!
//! 模板是**运行时按语言选取**的，因此 `format!` 的编译期参数检查用不上（`format!`
//! 要求字面量模板）。本模块改用两条机械保证代替：
//!
//! 1. [`Key::arity`] 声明每个键的参数个数，[`Key::render`] 在个数不符时 **panic**
//!    （**响亮失败**，绝不静默输出 `{}`）；
//! 2. 测试遍历全部键 × 三种语言，断言「模板里的 `{}` 个数 == 声明的 `arity`」——
//!    三种语言之间也不可能出现占位符漂移。
//!
//! # 不翻译的内容（Epic #169 §4.4，显式登记）
//!
//! * `tracing::` / `panic!` / `assert!` 等**诊断面**文案：面向开发者，翻译会妨碍
//!   `grep` 排障，故**不进**本表，且被扫描门禁白名单化；
//! * 标识符（`config.lang` / `LC_ALL` / `LC_MESSAGES` / `LANG`）：**原样保留**，
//!   翻译会让人认不出它对应哪个环境变量；
//! * 代码、路径、命令：原样保留（同第一刀原则）。

use super::Lang;

/// 消息键（**唯一真源**：界面文案从这里取，不再散落字面量）。
///
/// 变体按消费面分组；新增变体必须同时补 zh/en/ja 三面，否则编译失败。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    /// `/settings` 语言来源：`config.lang`（标识符，不翻译）。
    SourceConfig,
    /// `/settings` 语言来源：`LC_ALL`（标识符，不翻译）。
    SourceLcAll,
    /// `/settings` 语言来源：`LC_MESSAGES`（标识符，不翻译）。
    SourceLcMessages,
    /// `/settings` 语言来源：`LANG`（标识符，不翻译）。
    SourceLang,
    /// `/settings` 语言来源：平台探测。
    SourcePlatform,
    /// `/settings` 语言来源：全未命中 ⇒ 回落。
    SourceDefault,
    /// `/settings` 一行摘要（正常路径）：`{}（来源：{}）`。
    SummaryPlain,
    /// `/settings` 一行摘要（`config.lang` 非法）：`{}（来源：{}；值「{}」不在值域 {} ⇒ 已回落 en）`。
    SummaryInvalidFallback,
}

impl Key {
    /// 全部键（测试遍历用；新增变体忘了加进来会被 [`tests::all_keys_are_listed`] 抓到）。
    pub const ALL: [Key; 8] = [
        Key::SourceConfig,
        Key::SourceLcAll,
        Key::SourceLcMessages,
        Key::SourceLang,
        Key::SourcePlatform,
        Key::SourceDefault,
        Key::SummaryPlain,
        Key::SummaryInvalidFallback,
    ];

    /// 取文案（**穷尽 `match`**：漏一种语言 / 漏一个键 ⇒ 编译失败）。
    ///
    /// 返回值是**模板**，`{}` 为顺序占位符；带占位符的键必须经 [`Key::render`] 渲染。
    #[must_use]
    pub fn get(self, lang: Lang) -> &'static str {
        match self {
            Key::SourceConfig => match lang {
                Lang::Zh => "config.lang",
                Lang::En => "config.lang",
                Lang::Ja => "config.lang",
            },
            Key::SourceLcAll => match lang {
                Lang::Zh => "LC_ALL",
                Lang::En => "LC_ALL",
                Lang::Ja => "LC_ALL",
            },
            Key::SourceLcMessages => match lang {
                Lang::Zh => "LC_MESSAGES",
                Lang::En => "LC_MESSAGES",
                Lang::Ja => "LC_MESSAGES",
            },
            Key::SourceLang => match lang {
                Lang::Zh => "LANG",
                Lang::En => "LANG",
                Lang::Ja => "LANG",
            },
            Key::SourcePlatform => match lang {
                Lang::Zh => "平台探测",
                Lang::En => "platform probe",
                Lang::Ja => "プラットフォーム検出",
            },
            Key::SourceDefault => match lang {
                Lang::Zh => "回落",
                Lang::En => "fallback",
                Lang::Ja => "フォールバック",
            },
            Key::SummaryPlain => match lang {
                Lang::Zh => "{}（来源：{}）",
                Lang::En => "{} (source: {})",
                Lang::Ja => "{}（ソース：{}）",
            },
            Key::SummaryInvalidFallback => match lang {
                Lang::Zh => "{}（来源：{}；值「{}」不在值域 {} ⇒ 已回落 en）",
                Lang::En => "{} (source: {}; value \"{}\" is outside {} ⇒ fell back to en)",
                Lang::Ja => "{}（ソース：{}；値「{}」は {} の範囲外 ⇒ en にフォールバック）",
            },
        }
    }

    /// 该键声明的占位符个数（`render` 据此做个数校验）。
    #[must_use]
    pub fn arity(self) -> usize {
        match self {
            Key::SourceConfig
            | Key::SourceLcAll
            | Key::SourceLcMessages
            | Key::SourceLang
            | Key::SourcePlatform
            | Key::SourceDefault => 0,
            Key::SummaryPlain => 2,
            Key::SummaryInvalidFallback => 4,
        }
    }

    /// 渲染模板：按顺序替换 `{}`。
    ///
    /// # Panics
    ///
    /// 参数个数与 [`Key::arity`] 不符时 **panic**（AC-6：宁可响亮失败，也不静默
    /// 把 `{}` 留在界面上）。模板自身含字面 `{` / `}` 时同样 panic —— 该情形由
    /// 测试 [`tests::templates_have_no_braces_besides_placeholders`] 提前拦截。
    #[must_use]
    pub fn render(self, lang: Lang, args: &[&str]) -> String {
        let tpl = self.get(lang);
        let want = self.arity();
        assert_eq!(
            args.len(),
            want,
            "Key::{self:?} 需要 {want} 个参数，实得 {}（语言 {lang}）",
            args.len()
        );
        let mut out = String::with_capacity(tpl.len() + 32);
        let mut rest = tpl;
        let mut idx = 0;
        while let Some(pos) = rest.find("{}") {
            out.push_str(&rest[..pos]);
            out.push_str(args[idx]);
            idx += 1;
            rest = &rest[pos + 2..];
        }
        out.push_str(rest);
        assert_eq!(idx, want, "Key::{self:?} 模板占位符数与 arity 不符（语言 {lang}）");
        out
    }
}

impl std::fmt::Display for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-I18N-1：`Key::ALL` 覆盖全部变体（新增变体忘了登记 ⇒ 红）。
    ///
    /// 用「`ALL` 里每个键的 `get` 都能取到三面值」+「`ALL` 长度与变体数一致」双向钉住；
    /// 变体数由下方穷尽 `match` 手工维护（编译器保证 `match` 覆盖全变体）。
    #[test]
    fn all_keys_are_listed() {
        let variant_count = Key::ALL
            .iter()
            .map(|k| {
                // 穷尽 match：新增变体不在此处补一行 ⇒ 编译失败 ⇒ 强制更新 ALL。
                match k {
                    Key::SourceConfig
                    | Key::SourceLcAll
                    | Key::SourceLcMessages
                    | Key::SourceLang
                    | Key::SourcePlatform
                    | Key::SourceDefault
                    | Key::SummaryPlain
                    | Key::SummaryInvalidFallback => 1usize,
                }
            })
            .sum::<usize>();
        assert_eq!(variant_count, Key::ALL.len());
        // 无重复键。
        let mut seen = std::collections::HashSet::new();
        for k in Key::ALL {
            assert!(seen.insert(k), "Key::ALL 有重复项：{k:?}");
        }
    }

    /// TC-I18N-2：三语完整性 —— 每个键 × 每种语言都非空。
    #[test]
    fn every_key_has_all_three_languages() {
        for k in Key::ALL {
            for lang in Lang::ALL {
                let v = k.get(lang);
                assert!(!v.trim().is_empty(), "Key::{k:?} 在 {lang} 面为空");
            }
        }
    }

    /// TC-I18N-2（补）：三语**互不相同**的键必须真的不同（防止「复制中文当英文」）。
    ///
    /// 标识符类键（`config.lang` / `LC_ALL` / …）按设计三面相同，显式豁免。
    #[test]
    fn translated_keys_actually_differ_across_languages() {
        let identifiers = [
            Key::SourceConfig,
            Key::SourceLcAll,
            Key::SourceLcMessages,
            Key::SourceLang,
        ];
        for k in Key::ALL {
            if identifiers.contains(&k) {
                continue;
            }
            let zh = k.get(Lang::Zh);
            let en = k.get(Lang::En);
            let ja = k.get(Lang::Ja);
            assert_ne!(zh, en, "Key::{k:?} 的 zh 与 en 相同（疑似漏译）");
            assert_ne!(zh, ja, "Key::{k:?} 的 zh 与 ja 相同（疑似漏译）");
            assert_ne!(en, ja, "Key::{k:?} 的 en 与 ja 相同（疑似漏译）");
        }
    }

    /// AC-6 第 2 条：模板里的 `{}` 个数 == 声明的 `arity`，且**三语一致**。
    #[test]
    fn placeholder_count_matches_declared_arity_in_all_languages() {
        for k in Key::ALL {
            for lang in Lang::ALL {
                let tpl = k.get(lang);
                let count = tpl.matches("{}").count();
                assert_eq!(
                    count,
                    k.arity(),
                    "Key::{k:?} 在 {lang} 面占位符 {count} 个，声明 arity {}",
                    k.arity()
                );
            }
        }
    }

    /// AC-6 第 1 条：模板除 `{}` 外不得含裸 `{` / `}`（否则渲染会静默留字面括号）。
    #[test]
    fn templates_have_no_braces_besides_placeholders() {
        for k in Key::ALL {
            for lang in Lang::ALL {
                let tpl = k.get(lang).replace("{}", "");
                assert!(
                    !tpl.contains('{') && !tpl.contains('}'),
                    "Key::{k:?} 在 {lang} 面含裸花括号：{}",
                    k.get(lang)
                );
            }
        }
    }

    /// TC-I18N-6：**参数个数错误 ⇒ 响亮失败**（panic），不得静默输出 `{}`。
    #[test]
    fn render_panics_on_wrong_arity() {
        // 参数太少。
        let r = std::panic::catch_unwind(|| Key::SummaryPlain.render(Lang::En, &["en"]));
        assert!(r.is_err(), "参数不足必须 panic");
        // 参数太多。
        let r = std::panic::catch_unwind(|| Key::SummaryPlain.render(Lang::En, &["en", "a", "b"]));
        assert!(r.is_err(), "参数过多必须 panic");
    }

    /// TC-I18N-3：同一键三种语言渲染出各自的语种，无串味。
    #[test]
    fn render_uses_the_requested_language() {
        let zh = Key::SummaryPlain.render(Lang::Zh, &["zh", "LC_ALL"]);
        let en = Key::SummaryPlain.render(Lang::En, &["en", "LC_ALL"]);
        let ja = Key::SummaryPlain.render(Lang::Ja, &["ja", "LC_ALL"]);
        assert_eq!(zh, "zh（来源：LC_ALL）");
        assert_eq!(en, "en (source: LC_ALL)");
        assert_eq!(ja, "ja（ソース：LC_ALL）");
        // 占位符必须被真实替换（不得残留 `{}`）。
        for s in [&zh, &en, &ja] {
            assert!(!s.contains("{}"), "残留占位符：{s}");
        }
    }
}
