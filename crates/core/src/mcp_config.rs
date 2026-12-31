//! `mcp.json` 配置文件式声明（#173 M1 / F-1 补全——ADR-020 声明式路线）。
//!
//! 真源：`$SOXBOT_HOME/mcp.json`；形态是 `{ "servers": { <server name>: <定义> } }`
//! ——**带 `servers` 外层键**（不是裸 map；以 [`parse_mcp_json`] 的文档与
//! `docs/schema/config/mcp-json.md` 为准）。解析**纯函数**、fail-closed：任何非法形态报错并
//! **定位到字段**（不静默跳过——R3/§4.3）；加载成功 ⇒ [`McpFileSpec`] 列表，交
//! [`soxbot_core::mcp::McpPool::spawn_all`]（既有原子操作——不新造执行机制）。
//!
//! 合并语义（AC-2，评审定稿口径）：`--mcp name=path` 旗标与 mcp.json **同名时旗标覆盖**
//! 并产告警（旗标是显式意图，文件是持久基线）；`--no-mcp` 整体禁用优先于两者。
//!
//! schema 文档：`docs/schema/config/mcp-json.md`（字段表 + 用例）。
//! 错误文案：三语走 [`crate::i18n`] 文案表（`MpkReason*` 族——Epic #169 判例：用户面
//! 错误不得硬编码）。

/// 模块名（`core::lib::EXTRA_MODULES` 同款惯例）。
pub const NAME: &str = "mcp_config";

use serde_json::Value;

use crate::i18n::{Key, Lang};
use crate::provider::keychain::valid_credential_part;

/// 单 server 声明（解析产物；与 `--mcp` 解析产物 [`soxbot_core::mcp::McpServerSpec`] 同构）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpFileSpec {
    pub name: String,
    pub path: String,
    pub args: Vec<String>,
}

impl McpFileSpec {
    /// 转 MCP 池规格（同一结构，零映射成本——S4 预留的 `args` 在此开放）。
    #[must_use]
    pub fn into_pool_spec(self) -> crate::mcp::McpServerSpec {
        crate::mcp::McpServerSpec {
            name: self.name,
            path: self.path,
            args: self.args,
        }
    }
}

/// 解析错误（定位到字段——AC-1 fail-closed 判据；reason = 文案表渲染，wire 恒 zh 判例）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpConfigError {
    /// 机器可读定位（如 `servers.fetch.path: 缺失`）。
    pub field: String,
    pub reason: String,
}

impl McpConfigError {
    fn zh(field: impl Into<String>, key: Key, args: &[&str]) -> Self {
        Self {
            field: field.into(),
            reason: key.render(Lang::Zh, args),
        }
    }
}

impl std::fmt::Display for McpConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.field, self.reason)
    }
}

/// 解析 `mcp.json` 正文（**纯函数**——文件读取由调用方做，便于测试与错误归属分层）。
///
/// 形态：
/// ```json
/// { "servers": { "weather": { "path": "/usr/local/bin/weather-mcp", "args": ["--verbose"] } } }
/// ```
/// * 顶层非对象 / 缺 `servers` / `servers` 非对象 ⇒ 报错定位；
/// * 每个 server 定义：`path`（string，必填）、`args`（string 数组，可选）、其余字段**忽略**
///   （前瞻兼容——schema 只增不改，注释字段允许）；
/// * `name` 走 F4 值域（`[A-Za-z0-9._-]{1,128}`——与 `--mcp` name 同一口径）；
/// * 空 `servers` 对象 = 合法（零声明）。
///
/// # Errors
/// 任何形态违规 ⇒ [`McpConfigError`]（字段定位；多条错误取首个——fail-fast 逐轮修）。
#[must_use]
pub fn parse_mcp_json(raw: &str) -> Result<Vec<McpFileSpec>, McpConfigError> {
    let v: Value = serde_json::from_str(raw)
        .map_err(|e| McpConfigError::zh("<root>", Key::MpkReasonJsonParse, &[&e.to_string()]))?;
    let servers = v
        .get("servers")
        .ok_or_else(|| McpConfigError::zh("servers", Key::MpkReasonServersMissing, &[]))?
        .as_object()
        .ok_or_else(|| McpConfigError::zh("servers", Key::MpkReasonServersNotObject, &[]))?;

    let mut out = Vec::new();
    for (name, def) in servers {
        if !valid_credential_part(name) {
            return Err(McpConfigError::zh(
                format!("servers.{name}"),
                Key::MpkReasonNameDomain,
                &[],
            ));
        }
        let obj = def.as_object().ok_or_else(|| {
            McpConfigError::zh(format!("servers.{name}"), Key::MpkReasonDefNotObject, &[])
        })?;
        let path = obj
            .get("path")
            .ok_or_else(|| {
                McpConfigError::zh(format!("servers.{name}.path"), Key::MpkReasonMissing, &[])
            })?
            .as_str()
            .ok_or_else(|| {
                McpConfigError::zh(format!("servers.{name}.path"), Key::MpkReasonNotString, &[])
            })?;
        if path.trim().is_empty() {
            return Err(McpConfigError::zh(
                format!("servers.{name}.path"),
                Key::MpkReasonEmpty,
                &[],
            ));
        }
        let args = match obj.get("args") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => {
                let mut parsed = Vec::with_capacity(items.len());
                for (i, item) in items.iter().enumerate() {
                    parsed.push(
                        item.as_str()
                            .ok_or_else(|| {
                                McpConfigError::zh(
                                    format!("servers.{name}.args[{i}]"),
                                    Key::MpkReasonNotStringArray,
                                    &[],
                                )
                            })?
                            .to_string(),
                    );
                }
                parsed
            }
            Some(_) => {
                return Err(McpConfigError::zh(
                    format!("servers.{name}.args"),
                    Key::MpkReasonNotStringArray,
                    &[],
                ));
            }
        };
        out.push(McpFileSpec {
            name: name.clone(),
            path: path.to_string(),
            args,
        });
    }
    // map 形天然无重名；按 name 排序保证加载顺序确定（跨平台 JSON 序不一致——确定性优先）。
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// 合并语义（AC-2）：文件基线 + 旗标覆盖。同名 ⇒ 旗标项胜出并产告警行。
///
/// `--no-mcp` 在调用方（`build_mcp_pool`）短路——不进本函数。
#[must_use]
pub fn merge_specs(
    file: Vec<McpFileSpec>,
    flags: Vec<McpFileSpec>,
) -> (Vec<McpFileSpec>, Vec<String>) {
    let mut warnings = Vec::new();
    let mut merged: Vec<McpFileSpec> = file;
    for f in flags {
        if let Some(existing) = merged.iter_mut().find(|s| s.name == f.name) {
            warnings
                .push(Key::MpkFlagOverride.render(Lang::Zh, &[&f.name, &existing.path, &f.path]));
            *existing = f;
        } else {
            merged.push(f);
        }
    }
    merged.sort_by(|a, b| a.name.cmp(&b.name));
    (merged, warnings)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = r#"{"servers":{"weather":{"path":"/usr/local/bin/weather-mcp","args":["--verbose"]},"fs":{"path":"/opt/fs-mcp"}}}"#;

    #[test]
    fn tc_ac1_1_multi_server_loads_sorted() {
        let specs = parse_mcp_json(VALID).expect("合法配置");
        assert_eq!(specs.len(), 2);
        assert_eq!(specs[0].name, "fs"); // 排序确定性
        assert_eq!(specs[1].name, "weather");
        assert_eq!(specs[1].args, vec!["--verbose"]);
    }

    #[test]
    fn tc_ac1_2_empty_servers_is_legal() {
        let specs = parse_mcp_json(r#"{"servers":{}}"#).expect("空声明合法");
        assert!(specs.is_empty());
    }

    #[test]
    fn tc_ac1_3_unknown_fields_ignored() {
        // 前瞻兼容：注释性未知字段忽略不报错（schema 只增不改）。
        let specs = parse_mcp_json(r#"{"servers":{"a":{"path":"/x","note":"foo","version":2}}}"#)
            .expect("未知字段忽略");
        assert_eq!(specs.len(), 1);
    }

    #[test]
    fn tc_ac1_4_broken_json_locates_root() {
        let e = parse_mcp_json("{not json").expect_err("fail-closed");
        assert_eq!(e.field, "<root>");
    }

    #[test]
    fn tc_ac1_5_missing_servers_locates_field() {
        let e = parse_mcp_json("{}").expect_err("fail-closed");
        assert_eq!(e.field, "servers");
    }

    #[test]
    fn tc_ac1_6_missing_path_locates_field() {
        let e = parse_mcp_json(r#"{"servers":{"a":{"args":[]}}}"#).expect_err("fail-closed");
        assert_eq!(e.field, "servers.a.path");
    }

    #[test]
    fn tc_ac1_7_bad_name_locates_field() {
        let e =
            parse_mcp_json(r#"{"servers":{"bad name!":{"path":"/x"}}}"#).expect_err("fail-closed");
        assert_eq!(e.field, "servers.bad name!");
    }

    #[test]
    fn tc_ac1_8_bad_args_type_locates_field() {
        let e = parse_mcp_json(r#"{"servers":{"a":{"path":"/x","args":"--v"}}}"#)
            .expect_err("fail-closed");
        assert_eq!(e.field, "servers.a.args");
    }

    #[test]
    fn tc_ac1_9_nonstring_arg_locates_indexed_field() {
        let e = parse_mcp_json(r#"{"servers":{"a":{"path":"/x","args":["ok",3]}}}"#)
            .expect_err("fail-closed");
        assert_eq!(e.field, "servers.a.args[1]");
    }

    #[test]
    fn tc_ac1_10_path_whitespace_rejected() {
        let e = parse_mcp_json(r#"{"servers":{"a":{"path":"   "}}}"#).expect_err("fail-closed");
        assert_eq!(e.field, "servers.a.path");
    }

    #[test]
    fn tc_ac2_1_flag_overrides_same_name_with_warning() {
        let file = vec![McpFileSpec {
            name: "w".into(),
            path: "/old".into(),
            args: vec![],
        }];
        let flags = vec![McpFileSpec {
            name: "w".into(),
            path: "/new".into(),
            args: vec!["-v".into()],
        }];
        let (merged, warnings) = merge_specs(file, flags);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].path, "/new");
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn tc_ac2_2_disjoint_names_union() {
        let file = vec![McpFileSpec {
            name: "a".into(),
            path: "/a".into(),
            args: vec![],
        }];
        let flags = vec![McpFileSpec {
            name: "b".into(),
            path: "/b".into(),
            args: vec![],
        }];
        let (merged, warnings) = merge_specs(file, flags);
        assert_eq!(merged.len(), 2);
        assert!(warnings.is_empty());
        assert_eq!(merged[0].name, "a");
    }

    #[test]
    fn tc_ac1_11_display_renders_field_and_reason() {
        let e = parse_mcp_json("{}").expect_err("fail-closed");
        let rendered = format!("{e}");
        assert!(rendered.starts_with("servers: "), "{rendered}");
    }

    #[test]
    fn tc_ac1_12_servers_not_object_locates_field() {
        let e = parse_mcp_json(r#"{"servers": [1]}"#).expect_err("fail-closed");
        assert_eq!(e.field, "servers");
    }

    #[test]
    fn tc_ac1_13_def_not_object_locates_field() {
        let e = parse_mcp_json(r#"{"servers":{"a": 3}}"#).expect_err("fail-closed");
        assert_eq!(e.field, "servers.a");
    }

    #[test]
    fn tc_ac1_14_path_not_string_locates_field() {
        let e = parse_mcp_json(r#"{"servers":{"a":{"path": 3}}}"#).expect_err("fail-closed");
        assert_eq!(e.field, "servers.a.path");
    }

    #[test]
    fn tc_ac2_3_into_pool_spec_roundtrip() {
        let specs = parse_mcp_json(VALID).expect("合法配置");
        let pool_spec = specs[1].clone().into_pool_spec();
        assert_eq!(pool_spec.name, "weather");
        assert_eq!(pool_spec.args, vec!["--verbose"]);
    }
}
