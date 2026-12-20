//! S5 profile 声明与 fallback 链解析（plan Q3=A / Q9=A / Q15=A）。
//!
//! 职责边界：
//! - profile = 「provider + model + 可选参数 + 显式 fallback 链」的**声明**。
//! - 本模块只做**声明层**：加载期校验（引用存在 + 无环 + 无自引用）与链解析。
//! - 「只沿链向下切、禁自动升级」不靠运行时检查兜底——而是**不提供向上 API**：
//!   唯一的移动原语是 [`ProfileTable::resolve_chain`]（链首 = 生效 profile）与
//!   S4 `guardian::RestartLedger` 的 `SwitchFallback`（游标只增），无任何向链首方向的移动。
//! - `models sync`（Q15）归 CLI 层；models.json 仍是唯一真源，sync 只产出候选片段。

use std::collections::BTreeMap;

/// 单个模型 profile 声明。
///
/// 与 [`super::config::ModelDef`] 的关系：`ModelDef` 是 models.json 对 provider/model
/// 的**事实描述**（能力面），`ModelProfile` 是**消费面选择**（用哪个、参数是什么、
/// 失败了沿谁降级）。二者分离，models.json 仍是唯一真源。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelProfile {
    /// 目标 provider 名（必须存在于 models.json 的 `providers` 表）。
    pub provider: String,
    /// 目标模型 id（必须存在于该 provider 的 `models` 表）。
    pub model: String,
    /// 采样温度（选填；None = 用 client 缺省；原样串，加载层不解释）。
    pub temperature: Option<String>,
    /// 单次最大输出 token（选填；None = 用 `ModelDef::max_tokens`）。
    pub max_tokens: Option<u64>,
    /// 显式 fallback 链（**按降级顺序**声明；元素必须是已声明的 profile 名，禁止自引用）。
    pub fallback: Vec<String>,
}

/// profile 表：名字 → 声明。
///
/// 构造入口只有 [`ProfileTable::new`]（校验）——保证任何被持有的 `ProfileTable`
/// 都满足：所有 fallback 引用存在、无自引用、链无环。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileTable {
    profiles: BTreeMap<String, ModelProfile>,
}

/// profile 校验失败（fail-loud：加载期拒绝，不静默降级）。
///
/// 与 `ProviderError` 同款约定：`Display` 渲染 zh 诊断面；载荷保持结构化供上层分类。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileError {
    /// fallback 引用了未声明的 profile。
    UnknownRef { profile: String, missing: String },
    /// fallback 链自引用（自己引用自己）。
    SelfLoop { profile: String },
    /// fallback 链成环（A→B→…→A）。
    Cycle { profile: String, chain: String },
    /// profile 引用的 provider/model 不存在于 models.json。
    UnknownTarget {
        profile: String,
        provider: String,
        model: String,
    },
    /// task frontmatter 的 profile 覆盖引用了未声明的 profile。
    UnknownTaskProfile { task: String, missing: String },
}

impl ProfileError {
    /// 按语言渲染（调用点有 `lang` 时用；`Display` 是其 zh 面）。
    #[must_use]
    pub fn message(&self, lang: crate::i18n::Lang) -> String {
        use crate::i18n::Key;
        match self {
            Self::UnknownRef { profile, missing } => {
                Key::ProfErrUnknownRef.render(lang, &[profile, missing])
            }
            Self::SelfLoop { profile } => Key::ProfErrSelfLoop.render(lang, &[profile]),
            Self::Cycle { profile, chain } => Key::ProfErrCycle.render(lang, &[profile, chain]),
            Self::UnknownTarget {
                profile,
                provider,
                model,
            } => Key::ProfErrUnknownTarget.render(lang, &[profile, provider, model]),
            Self::UnknownTaskProfile { task, missing } => {
                Key::ProfErrUnknownTaskProfile.render(lang, &[task, missing])
            }
        }
    }
}

impl std::fmt::Display for ProfileError {
    /// zh 面（与 `ProviderError` 同款约定：`Display` 恒 zh，需要按语言取词用 `message`）。
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message(crate::i18n::Lang::Zh))
    }
}

impl std::error::Error for ProfileError {}

impl ProfileTable {
    /// 校验并构造。
    ///
    /// 校验三件事（全部 fail-loud）：
    /// 1. 每个 fallback 引用的名字都存在；
    /// 2. 无自引用；
    /// 3. 从任一 profile 出发沿链（每步取 `fallback[0]`，与 `resolve_chain` 同一走法）不成环。
    pub fn new(profiles: BTreeMap<String, ModelProfile>) -> Result<Self, ProfileError> {
        // 1 + 2：引用存在 + 无自引用。
        for (name, p) in &profiles {
            for fb in &p.fallback {
                if fb == name {
                    return Err(ProfileError::SelfLoop {
                        profile: name.clone(),
                    });
                }
                if !profiles.contains_key(fb) {
                    return Err(ProfileError::UnknownRef {
                        profile: name.clone(),
                        missing: fb.clone(),
                    });
                }
            }
        }
        // 3：沿链走，检测环（走法与 `resolve_chain` 一致：每步取 fallback[0]）。
        for name in profiles.keys() {
            let mut seen = vec![name.clone()];
            let mut cursor = name.clone();
            while let Some(next) = profiles
                .get(&cursor)
                .and_then(|p| p.fallback.first())
                .cloned()
            {
                if seen.contains(&next) {
                    seen.push(next);
                    return Err(ProfileError::Cycle {
                        profile: name.clone(),
                        chain: seen.join("→"),
                    });
                }
                seen.push(next.clone());
                cursor = next;
            }
        }
        Ok(Self { profiles })
    }

    /// 按名取 profile。
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&ModelProfile> {
        self.profiles.get(name)
    }

    /// 全部 profile 名（BTreeMap 序 = 字典序，确定性）。
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.profiles.keys().map(String::as_str)
    }

    /// 校验 profile 的 provider/model 目标存在于 models.json（加载期调用）。
    pub fn validate_targets(&self, cfg: &super::config::ModelsConfig) -> Result<(), ProfileError> {
        for (name, p) in &self.profiles {
            let ok = cfg
                .providers
                .get(&p.provider)
                .map(|prov| prov.models.contains_key(&p.model))
                .unwrap_or(false);
            if !ok {
                return Err(ProfileError::UnknownTarget {
                    profile: name.clone(),
                    provider: p.provider.clone(),
                    model: p.model.clone(),
                });
            }
        }
        Ok(())
    }

    /// 解析生效链（链首 = 生效 profile；其后 = 沿 `fallback[0]` 逐级降级）。
    ///
    /// `task_profile` = task frontmatter 的 `profile:` 覆盖（Q3=A：Task 级 > 全局）。
    /// - `task_profile = Some(p)` 且 `p` 已声明 ⇒ 链首为 `p`；
    /// - `task_profile = Some(p)` 但未声明 ⇒ [`ProfileError::UnknownTaskProfile`]（fail-loud）；
    /// - `task_profile = None` ⇒ 链首为 `global`；`global` 也未声明（空表）⇒ 空链
    ///   （调用方视作「无 profile，沿用 defaultModel 现行为」，零迁移）。
    ///
    /// **只降级**：返回值是唯一移动方向的数据表示——guardian 游标只在它上面单向前进。
    pub fn resolve_chain(
        &self,
        global: &str,
        task_profile: Option<&str>,
        task_id: &str,
    ) -> Result<Vec<String>, ProfileError> {
        let head = match task_profile {
            Some(p) if !self.profiles.contains_key(p) => {
                return Err(ProfileError::UnknownTaskProfile {
                    task: task_id.to_string(),
                    missing: p.to_string(),
                });
            }
            Some(p) => p,
            None => global,
        };
        if !self.profiles.contains_key(head) {
            // 空表 / 全局未声明：无 profile 可用，沿用 defaultModel 现行为。
            return Ok(Vec::new());
        }
        let mut chain = vec![head.to_string()];
        let mut cursor = head.to_string();
        while let Some(next) = self
            .profiles
            .get(&cursor)
            .and_then(|p| p.fallback.first())
            .cloned()
        {
            if chain.contains(&next) {
                // `new()` 已拒绝环；此处仅防御性终止，不改变语义。
                break;
            }
            chain.push(next.clone());
            cursor = next;
        }
        Ok(chain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(provider: &str, model: &str, fallback: &[&str]) -> ModelProfile {
        ModelProfile {
            provider: provider.to_string(),
            model: model.to_string(),
            temperature: None,
            max_tokens: None,
            fallback: fallback.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn table(entries: &[(&str, ModelProfile)]) -> ProfileTable {
        ProfileTable::new(
            entries
                .iter()
                .map(|(n, p)| (n.to_string(), p.clone()))
                .collect(),
        )
        .unwrap()
    }

    #[test]
    fn s5_accepts_valid_chain() {
        let t = table(&[
            ("fast", p("a", "m1", &["slow"])),
            ("slow", p("a", "m2", &[])),
        ]);
        assert_eq!(t.names().collect::<Vec<_>>(), vec!["fast", "slow"]);
    }

    #[test]
    fn s5_rejects_unknown_ref() {
        let err = ProfileTable::new(
            [("a".to_string(), p("a", "m", &["ghost"]))]
                .into_iter()
                .collect(),
        )
        .unwrap_err();
        assert_eq!(
            err,
            ProfileError::UnknownRef {
                profile: "a".into(),
                missing: "ghost".into()
            }
        );
    }

    #[test]
    fn s5_rejects_self_loop() {
        let err = ProfileTable::new(
            [("a".to_string(), p("a", "m", &["a"]))]
                .into_iter()
                .collect(),
        )
        .unwrap_err();
        assert_eq!(
            err,
            ProfileError::SelfLoop {
                profile: "a".into()
            }
        );
    }

    #[test]
    fn s5_rejects_cycle() {
        let err = ProfileTable::new(
            [
                ("a".to_string(), p("a", "m", &["b"])),
                ("b".to_string(), p("a", "m", &["a"])),
            ]
            .into_iter()
            .collect(),
        )
        .unwrap_err();
        assert!(matches!(err, ProfileError::Cycle { .. }));
    }

    #[test]
    fn s5_rejects_longer_cycle() {
        // a → b → c → a
        let err = ProfileTable::new(
            [
                ("a".to_string(), p("a", "m", &["b"])),
                ("b".to_string(), p("a", "m", &["c"])),
                ("c".to_string(), p("a", "m", &["a"])),
            ]
            .into_iter()
            .collect(),
        )
        .unwrap_err();
        assert!(matches!(err, ProfileError::Cycle { .. }));
    }

    #[test]
    fn s5_task_profile_overrides_global() {
        let t = table(&[
            ("default", p("a", "m1", &["cheap"])),
            ("cheap", p("a", "m2", &[])),
            ("vision", p("a", "m3", &["default"])),
        ]);
        // 无覆盖 ⇒ 全局链。
        assert_eq!(
            t.resolve_chain("default", None, "T-0001").unwrap(),
            vec!["default", "cheap"]
        );
        // task 覆盖 ⇒ 从覆盖的 profile 起链。
        assert_eq!(
            t.resolve_chain("default", Some("vision"), "T-0001")
                .unwrap(),
            vec!["vision", "default", "cheap"]
        );
    }

    #[test]
    fn s5_unknown_task_profile_fails_loud() {
        let t = table(&[("default", p("a", "m1", &[]))]);
        assert_eq!(
            t.resolve_chain("default", Some("nope"), "T-0002")
                .unwrap_err(),
            ProfileError::UnknownTaskProfile {
                task: "T-0002".into(),
                missing: "nope".into()
            }
        );
    }

    #[test]
    fn s5_empty_table_yields_empty_chain_zero_migration() {
        let t = ProfileTable::default();
        assert!(
            t.resolve_chain("whatever", None, "T-0003")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn s5_chain_only_moves_downward_by_construction() {
        // 链是显式声明的静态顺序；resolve_chain 从链首出发只能沿 fallback[0] 前进。
        // guardian 的游标只增不减 ⇒ 不存在「升级」路径。
        let t = table(&[
            ("main", p("a", "big", &["mid"])),
            ("mid", p("a", "mid", &["small"])),
            ("small", p("a", "small", &[])),
        ]);
        let chain = t.resolve_chain("main", None, "T-0004").unwrap();
        assert_eq!(chain, vec!["main", "mid", "small"]);
        // 链尾无 fallback ⇒ 终止，不会绕回。
        assert!(t.get("small").unwrap().fallback.is_empty());
    }

    #[test]
    fn s5_validate_targets_rejects_missing_provider_or_model() {
        use super::super::config::{Api, ModelDef, ModelsConfig, Provider};
        use super::super::thinking::ThinkingMode;
        let mut cfg = ModelsConfig::default();
        cfg.providers.insert(
            "a".to_string(),
            Provider {
                api: Api::OpenAiCompletions,
                base_url: "https://x".into(),
                api_key_ref: None,
                api_version: None,
                auth: None,
                models: [(
                    "m1".to_string(),
                    ModelDef {
                        name: None,
                        reasoning: false,
                        context_window: 1,
                        max_tokens: 1,
                        supports_tools: true,
                        image_auto_resize: None,
                        rank: None,
                        thinking_mode: ThinkingMode::Budget,
                        role: super::super::config::ModelRole::Execution,
                    },
                )]
                .into_iter()
                .collect(),
            },
        );
        let good = table(&[("p", p("a", "m1", &[]))]);
        assert!(good.validate_targets(&cfg).is_ok());
        let bad = table(&[("p", p("a", "m404", &[]))]);
        assert!(matches!(
            bad.validate_targets(&cfg),
            Err(ProfileError::UnknownTarget { .. })
        ));
    }

    /// 五类错误 × 三语必须都有非空且互不相同的文案（防漏译回落成同一串）。
    #[test]
    fn s5_profile_errors_render_in_all_three_langs() {
        use crate::i18n::Lang;
        let errs = [
            ProfileError::UnknownRef {
                profile: "p".into(),
                missing: "q".into(),
            },
            ProfileError::SelfLoop {
                profile: "p".into(),
            },
            ProfileError::Cycle {
                profile: "p".into(),
                chain: "p -> q -> p".into(),
            },
            ProfileError::UnknownTarget {
                profile: "p".into(),
                provider: "a".into(),
                model: "m".into(),
            },
            ProfileError::UnknownTaskProfile {
                task: "T-1".into(),
                missing: "q".into(),
            },
        ];
        for lang in [Lang::Zh, Lang::En, Lang::Ja] {
            let mut seen = Vec::new();
            for e in &errs {
                let msg = e.message(lang);
                assert!(!msg.trim().is_empty(), "{e:?} 缺 {lang:?} 面文案");
                seen.push(msg);
            }
            let unique: std::collections::BTreeSet<_> = seen.iter().collect();
            assert_eq!(unique.len(), seen.len(), "{lang:?} 面五条文案有重复");
        }
    }

    /// `Display` 恒为 zh 面，与 `message(Lang::Zh)` 一字不差。
    #[test]
    fn s5_profile_display_is_zh_message() {
        use crate::i18n::Lang;
        let e = ProfileError::SelfLoop {
            profile: "p".into(),
        };
        assert_eq!(e.to_string(), e.message(Lang::Zh));
    }

    /// `names()` 按名排序遍列全部条目；空表 ⇒ 零条目。
    #[test]
    fn s5_profile_names_lists_all_sorted() {
        let t = table(&[("b", p("x", "m1", &[])), ("a", p("x", "m1", &[]))]);
        let names: Vec<_> = t.names().collect();
        assert_eq!(names, vec!["a", "b"]);
        let empty = ProfileTable::default();
        assert_eq!(empty.names().count(), 0);
    }

    /// `get` 命中 / 未命中的两侧都覆盖。
    #[test]
    fn s5_profile_get_hit_and_miss() {
        let t = table(&[("p", p("a", "m1", &[]))]);
        assert!(t.get("p").is_some());
        assert!(t.get("nope").is_none());
    }
}
