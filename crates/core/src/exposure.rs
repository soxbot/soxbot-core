//! 工具暴露治理（#174 / T1——exposure 档位 + deferred 索引 + 阈值守卫）。
//!
//! 档位（最小集起步——立案 §7 风险缓解）：
//! * [`Exposure::Full`]：注入 system prompt 工具段 + 注册执行（**内建工具的缺省**）；
//! * [`Exposure::Deferred`]：**不进** prompt，只进 `tool_search` 索引（名称+描述子串检索）；
//!   命中后 [`Registry::promote`] 按需注入（AC-2/AC-3）；
//! * [`Exposure::Disabled`]：不注入、不索引、执行 fail-closed（`ToolNotAllowed` 同域）。
//!
//! 配置键：`tools.exposure`（`{ "<tool_name>": "deferred" }`）——内建与 MCP 工具
//! **统一面**（MCP 按 wire 名 `mcp_<server>_<tool>`，与执行分发同键）。
//!
//! **缺省分档（本文件 S1 起）**：MCP 工具（`mcp_` 前缀）未显式覆盖时缺省 `Deferred`
//! ——MCP 工具数量随用户接入的 server 增长（实测单个 server 可达数百个、描述+schema
//! 合计数百 KB），全量注入会把 system prompt 工具段撑到 10 万 token 量级；
//! 内建工具缺省 `Full`。显式 `tools.exposure` 覆盖优先。
//!
//! 阈值守卫（AC-4）：`tools.promptCharsLimit`（缺省 0 = 不设限）；组装后工具段超限
//! ⇒ fail-closed 报错（报实际值与阈值）。

/// 模块名（`core::lib::EXTRA_MODULES` 同款惯例）。
pub const NAME: &str = "exposure";

use std::collections::BTreeMap;

/// 暴露档位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Exposure {
    /// 注入 + 注册（缺省——零配置零变化）。
    #[default]
    Full,
    /// 只进检索索引；命中后按需注入。
    Deferred,
    /// 不注入不索引；执行 fail-closed。
    Disabled,
}

impl Exposure {
    /// 配置字面量解析（未知值 ⇒ `None` 由调用方报错）。
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "full" => Self::Full,
            "deferred" => Self::Deferred,
            "disabled" => Self::Disabled,
            _ => return None,
        })
    }

    /// 配置字面量（schema 文档与错误提示用）。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Deferred => "deferred",
            Self::Disabled => "disabled",
        }
    }
}

/// 暴露配置（`tools.exposure` 解析产物；BTreeMap = 确定性序）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExposureConfig {
    pub overrides: BTreeMap<String, Exposure>,
}

impl ExposureConfig {
    /// 空 = 无显式覆盖（走缺省分档：MCP 工具 Deferred，其余 Full）。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 未显式覆盖时的缺省档位（唯一判定点）：`mcp_` 前缀（MCP 工具池 wire 名
    /// `mcp_<server>_<tool>`）⇒ `Deferred`；其余 ⇒ `Full`。
    #[must_use]
    pub fn default_for(tool_name: &str) -> Exposure {
        if tool_name.starts_with("mcp_") {
            Exposure::Deferred
        } else {
            Exposure::Full
        }
    }

    /// 单工具档位：显式 `tools.exposure` 覆盖优先，否则 [`Self::default_for`]
    /// （未知名**不报错**——工具面动态（MCP 池按启动装配），配置超前/滞后均合法；
    /// `disabled` 对不存在名无效果）。
    #[must_use]
    pub fn exposure_of(&self, tool_name: &str) -> Exposure {
        self.overrides
            .get(tool_name)
            .copied()
            .unwrap_or_else(|| Self::default_for(tool_name))
    }

    /// 从 JSON 解析（`tools.exposure` 节点；非法值域报错定位键名）。
    ///
    /// # Errors
    /// 非对象 / 值非三档字面量 ⇒ 定位到键。
    pub fn from_json(v: &serde_json::Value) -> Result<Self, String> {
        let obj = v.as_object().ok_or_else(|| {
            crate::i18n::Key::ExpReasonNotObject.render(crate::i18n::Lang::Zh, &[])
        })?;
        let mut overrides = BTreeMap::new();
        for (k, val) in obj {
            let s = val.as_str().ok_or_else(|| {
                crate::i18n::Key::ExpReasonNotString.render(crate::i18n::Lang::Zh, &[k])
            })?;
            let e = Exposure::parse(s).ok_or_else(|| {
                crate::i18n::Key::ExpReasonUnknownValue
                    .render(crate::i18n::Lang::Zh, &[k, s, "full | deferred | disabled"])
            })?;
            overrides.insert(k.clone(), e);
        }
        Ok(Self { overrides })
    }
}

/// 工具定义的最小投影（检索索引行——不持执行面）。
#[derive(Debug, Clone, PartialEq)]
pub struct DeferredEntry {
    pub name: String,
    pub description: String,
    /// #174-B2（评审修复）：保留入参 schema——promote 回注时不再丢（回注空对象会导致
    /// 模型侧无法构造合法调用参数）。
    pub parameters_schema: serde_json::Value,
}

/// 按 exposure 档位切分工具定义集（组装器/Registry 共用的**纯函数**）。
///
/// 返回 `(注入集, 索引集)`——`Full` 进前者，`Deferred` 进后者，`Disabled` 两边都不进。
#[must_use]
pub fn split_defs(
    defs: &[crate::prompt::ToolDef],
    config: &ExposureConfig,
) -> (Vec<crate::prompt::ToolDef>, Vec<DeferredEntry>) {
    let mut full = Vec::new();
    let mut index = Vec::new();
    for d in defs {
        match config.exposure_of(&d.name) {
            Exposure::Full => full.push(d.clone()),
            Exposure::Deferred => index.push(DeferredEntry {
                name: d.name.clone(),
                description: d.description.clone(),
                parameters_schema: d.parameters_schema.clone(),
            }),
            Exposure::Disabled => {}
        }
    }
    (full, index)
}

/// `tool_search` 单次命中上限（S1）：超出的命中不注入（避免一次检索把工具段拉回原点），
/// 由 `Registry::tool_search` 在文本尾部提示缩小关键词。
/// 注：[`search_index`] 本身不截断（纯函数，测试与调用方可自行取用全集）。
pub const MAX_SEARCH_HITS: usize = 12;

/// `tool_search` 检索（AC-2）：名称/描述**大小写不敏感子串**；多词 = 全部命中（AND）。
/// 空查询 ⇒ 空 + 提示（不硬塞全表）。
#[must_use]
pub fn search_index(index: &[DeferredEntry], query: &str) -> Vec<DeferredEntry> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let terms: Vec<&str> = q.split_whitespace().collect();
    index
        .iter()
        .filter(|e| {
            let hay = format!("{} {}", e.name, e.description).to_lowercase();
            terms.iter().all(|t| hay.contains(t))
        })
        .cloned()
        .collect()
}

/// 工具段大小守卫（AC-4）：`limit_chars > 0` 且段超限 ⇒ fail-closed 文案。
///
/// # Errors
/// 超限 ⇒ 定位文案（实际值 / 阈值）。
pub fn check_prompt_chars_limit(section_chars: usize, limit_chars: usize) -> Result<(), String> {
    if limit_chars > 0 && section_chars > limit_chars {
        return Err(crate::i18n::Key::ExpPromptOverLimit.render(
            crate::i18n::Lang::Zh,
            &[&section_chars.to_string(), &limit_chars.to_string()],
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prompt::ToolDef;

    fn def(name: &str, desc: &str) -> ToolDef {
        ToolDef {
            name: name.to_string(),
            description: desc.to_string(),
            parameters_schema: serde_json::json!({}),
        }
    }

    #[test]
    fn tc_ac5_1_empty_config_all_full() {
        let defs = vec![def("bash", "shell"), def("fetch", "web")];
        let (full, index) = split_defs(&defs, &ExposureConfig::new());
        assert_eq!(full.len(), 2);
        assert!(index.is_empty());
    }

    #[test]
    fn tc_ac1_1_deferred_goes_to_index_not_prompt() {
        let defs = vec![def("bash", "shell"), def("big_tool", "A very long tool")];
        let cfg = ExposureConfig::from_json(&serde_json::json!({"big_tool": "deferred"})).unwrap();
        let (full, index) = split_defs(&defs, &cfg);
        assert_eq!(full.len(), 1);
        assert_eq!(full[0].name, "bash");
        assert_eq!(index.len(), 1);
        assert_eq!(index[0].name, "big_tool");
    }

    #[test]
    fn tc_ac1_2_disabled_in_neither() {
        let defs = vec![def("bash", "shell"), def("gone", "x")];
        let cfg = ExposureConfig::from_json(&serde_json::json!({"gone": "disabled"})).unwrap();
        let (full, index) = split_defs(&defs, &cfg);
        assert_eq!(full.len(), 1);
        assert!(index.is_empty());
    }

    #[test]
    fn tc_ac1_3_bad_value_locates_key() {
        let e = ExposureConfig::from_json(&serde_json::json!({"x": "sometimes"}))
            .expect_err("fail-closed");
        assert!(e.contains("x"), "{e}");
        assert!(e.contains("full | deferred | disabled"));
    }

    #[test]
    fn tc_ac1_4_not_object_locates() {
        assert!(ExposureConfig::from_json(&serde_json::json!([1])).is_err());
    }

    /// 值非字符串臂（fail-closed 定位键名——`ExpReasonNotString`）。
    #[test]
    fn tc_ac1_6_non_string_value_locates_key() {
        let e = ExposureConfig::from_json(&serde_json::json!({"toolx": 42}))
            .expect_err("非字符串值必拒");
        assert!(e.contains("toolx"), "{e}");
    }

    #[test]
    fn tc_ac2_1_search_hit_and_miss() {
        let index = vec![
            DeferredEntry {
                name: "big_tool".into(),
                description: "Search the web deeply".into(),
                parameters_schema: serde_json::json!({ "type": "object" }),
            },
            DeferredEntry {
                name: "other".into(),
                description: "Unrelated".into(),
                parameters_schema: serde_json::json!({ "type": "object" }),
            },
        ];
        let hits = search_index(&index, "web");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "big_tool");
        assert!(search_index(&index, "zzz-nothing").is_empty());
        assert!(search_index(&index, "").is_empty());
    }

    #[test]
    fn tc_ac2_2_multi_term_is_and_case_insensitive() {
        let index = vec![DeferredEntry {
            name: "BigTool".into(),
            description: "Search the WEB".into(),
            parameters_schema: serde_json::json!({ "type": "object" }),
        }];
        assert_eq!(search_index(&index, "search web").len(), 1);
        assert!(search_index(&index, "search missing").is_empty());
    }

    #[test]
    fn tc_ac1_5_as_str_roundtrip() {
        for s in ["full", "deferred", "disabled"] {
            let e = Exposure::parse(s).expect("合法字面量");
            assert_eq!(e.as_str(), s);
        }
        assert!(Exposure::parse("sometimes").is_none());
    }

    #[test]
    fn tc_ac4_1_limit_guard_fail_closed() {
        assert!(check_prompt_chars_limit(100, 0).is_ok()); // 0 = 不设限
        assert!(check_prompt_chars_limit(100, 100).is_ok()); // 恰等 = 过
        let e = check_prompt_chars_limit(101, 100).expect_err("fail-closed");
        assert!(e.contains("101") && e.contains("100"), "{e}");
    }

    /// #174 T3（AC-4）：度量口径与实发同源——`tools_section_bytes` 量的就是
    /// 装配器 `tools_section` 渲染进 prompt 的字节（钉死不另立口径）。
    #[test]
    fn tc_ac4_2_measure_matches_assembler_rendering() {
        let defs = vec![
            def("bash", "run a shell command"),
            def("fetch", "GET a url"),
        ];
        let measured = crate::prompt::tools_section_bytes(&defs);
        // 从真实装配结果里抠出工具段，逐字节同长。
        let root = std::env::temp_dir().join("soxbot-t174-measure");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let caps = crate::prompt::Capabilities::default();
        let cfg = crate::prompt::AssemblyConfig {
            capabilities: &caps,
            tools: &defs,
            project_root: &root,
            home: None,
            skills: &[],
            user_turn: None,
            session_mode: crate::session::model::SessionMode::Normal,
            context_limit: crate::prompt::AssemblyConfig::DEFAULT_CONTEXT_LIMIT,
            role_override: None,
            system_prompt: None,
            append_system_prompt: None,
            no_context_files: true,
            net_enabled: true,
            lang: crate::i18n::Lang::En,
            learned_constraints: None,
            safety_notice: None,
        };
        let assembled = crate::prompt::assemble(&cfg);
        let cap_seg = &assembled.segments[1].content;
        let idx = cap_seg
            .find("Tool definitions")
            .expect("工具定义段应在能力段内");
        let rendered = &cap_seg[idx..];
        assert_eq!(measured, rendered.len(), "度量 = 实发字节"); // deferred 档移出 prompt ⇒ 度量同步收敛（治理面确实压缩段大小）。
        let cfg2 = ExposureConfig::from_json(&serde_json::json!({"fetch": "deferred"})).unwrap();
        let (full, _) = split_defs(&defs, &cfg2);
        assert!(tools_section_bytes_check(&full) < measured);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// S1：缺省分档——`mcp_` 前缀缺省 Deferred，其余（内建）缺省 Full；
    /// 显式 `tools.exposure` 覆盖优先（两个方向都覆盖）。
    #[test]
    fn s1_default_for_mcp_prefix_is_deferred() {
        assert_eq!(ExposureConfig::default_for("mcp_rea_inspect_tree"), Exposure::Deferred);
        assert_eq!(ExposureConfig::default_for("mcp_blender_look"), Exposure::Deferred);
        assert_eq!(ExposureConfig::default_for("bash"), Exposure::Full);
        assert_eq!(ExposureConfig::default_for("fs_read"), Exposure::Full);
        // 空配置：MCP 走缺省 deferred，内建 Full。
        let cfg = ExposureConfig::new();
        assert_eq!(cfg.exposure_of("mcp_x_y"), Exposure::Deferred);
        assert_eq!(cfg.exposure_of("bash"), Exposure::Full);
        // 显式覆盖双向优先：MCP 可改回 full，内建可改 deferred。
        let cfg =
            ExposureConfig::from_json(&serde_json::json!({"mcp_x_y": "full", "fetch": "deferred"}))
                .unwrap();
        assert_eq!(cfg.exposure_of("mcp_x_y"), Exposure::Full);
        assert_eq!(cfg.exposure_of("fetch"), Exposure::Deferred);
    }

    /// S1：`split_defs` 对 `mcp_` 前缀工具在空配置下即移出 prompt 面、进索引。
    #[test]
    fn s1_split_defs_defers_mcp_by_default() {
        let defs = vec![
            def("bash", "shell"),
            def("mcp_rea_look", "look at scene"),
            def("mcp_blender_look", "look at scene"),
        ];
        let (full, index) = split_defs(&defs, &ExposureConfig::new());
        assert_eq!(full.len(), 1);
        assert_eq!(full[0].name, "bash");
        assert_eq!(index.len(), 2);
    }

    // 包装：测内不便引私有路径全名，走 pub 重导出同函数。
    fn tools_section_bytes_check(defs: &[ToolDef]) -> usize {
        crate::prompt::tools_section_bytes(defs)
    }
}
