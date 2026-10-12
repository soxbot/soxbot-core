//! 角色文件面（#106-T6）：`<home>/roles/<name>.md` 追加式 system 段。
//!
//! 值域同 F4 口径（`[A-Za-z0-9._-]{1,64}`）——防 `..`/分隔符路径穿越；
//! 未知角色 fail-closed 并列可用清单（管理=直接编辑 roles/ 目录，cli-surface 裁定）。

use std::path::Path;

/// 角色名值域校验（F4 口径）。
#[must_use]
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && name != "."
        && name != ".."
}

/// 角色目录：`<home>/roles`。
#[must_use]
pub fn roles_dir(home: &Path) -> std::path::PathBuf {
    home.join("roles")
}

/// 可用角色清单（stem 排序；目录缺失 = 空）。
#[must_use]
pub fn list_roles(home: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(roles_dir(home)) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "md")
                && let Some(stem) = p.file_stem().and_then(|s| s.to_str())
            {
                out.push(stem.to_string());
            }
        }
    }
    out.sort();
    out
}

/// 载入角色内容（追加式 system 段全文）；未知/非法 fail-closed + 可用清单。
pub fn load_role(home: &Path, name: &str) -> Result<String, String> {
    if !valid_name(name) {
        return Err(format!("角色名非法：{name}（值域 [A-Za-z0-9._-]{{1,64}}）"));
    }
    let path = roles_dir(home).join(format!("{name}.md"));
    std::fs::read_to_string(&path).map_err(|_| {
        let avail = list_roles(home);
        format!(
            "角色不存在：{name}——可用：{}（管理=直接编辑 {}/roles/<name>.md）",
            if avail.is_empty() {
                "（无）".to_string()
            } else {
                avail.join(" ")
            },
            home.display()
        )
    })
}

/// 角色工具策略 sidecar（#118）：`<home>/roles/<name>.toml`（**可选**）。
///
/// - 文件不存在 ⇒ `Ok(None)`（= 全允许，= 既有行为，向后兼容）；
/// - 语法错 / 未知能力组 ⇒ `Err`（fail-loud，字段路径进文案）；
/// - 组名值域 = [`crate::tools::registry::TOOL_GROUP_NAMES`]（唯一真源）。
pub fn load_role_policy(
    home: &Path,
    name: &str,
) -> Result<Option<crate::tools::registry::RolePolicy>, String> {
    if !valid_name(name) {
        return Err(format!("角色名非法：{name}（值域 [A-Za-z0-9._-]{{1,64}}）"));
    }
    let path = roles_dir(home).join(format!("{name}.toml"));
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("读取角色策略失败（{}）：{e}", path.display())),
    };
    #[derive(serde::Deserialize)]
    struct Raw {
        #[serde(default)]
        tools_allow: Vec<String>,
        #[serde(default)]
        tools_deny: Vec<String>,
    }
    let raw: Raw = toml::from_str(&text).map_err(|e| {
        format!(
            "角色策略解析失败（{}）：{e}\n期望形状：tools_allow=[\"fs\", \"search\"]；tools_deny=[\"net\"]",
            path.display()
        )
    })?;
    for g in raw.tools_allow.iter().chain(raw.tools_deny.iter()) {
        if !crate::tools::registry::TOOL_GROUP_NAMES.contains(&g.as_str()) {
            return Err(format!(
                "角色 {name} 策略含未知能力组「{g}」——可用：{}",
                crate::tools::registry::TOOL_GROUP_NAMES.join(" ")
            ));
        }
    }
    Ok(Some(crate::tools::registry::RolePolicy {
        allow: raw.tools_allow.into_iter().collect(),
        deny: raw.tools_deny.into_iter().collect(),
        ..Default::default()
    }))
}

/// 角色**模型段**（#126）：`<home>/roles/<name>.toml` 的
/// `[model]` 段 `thinking = "high"`（形状见 `docs/design/product/roles.md`；本函数只读 `thinking`）。
///
/// - 文件不存在 / 字段缺省 ⇒ `Ok(None)`（= 不干预，落回 `config.default_thinking_level`）；
/// - 值非法 ⇒ `Err`（fail-loud；值域 = [`crate::provider::thinking::THINKING_LEVELS`]）。
///
/// ★ 与 [`load_role_policy`] **读同一文件**（同一 sidecar 的模型段与工具段）：两函数各自解析、
///   字段互不依赖（`serde` 默认忽略未知字段）⇒ 只写工具段或只写模型段都合法。
pub fn load_role_thinking(
    home: &Path,
    name: &str,
) -> Result<Option<crate::provider::thinking::ThinkingLevel>, String> {
    if !valid_name(name) {
        return Err(format!("角色名非法：{name}（值域 [A-Za-z0-9._-]{{1,64}}）"));
    }
    let path = roles_dir(home).join(format!("{name}.toml"));
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("读取角色模型段失败（{}）：{e}", path.display())),
    };
    #[derive(serde::Deserialize)]
    struct ModelSection {
        #[serde(default)]
        thinking: Option<String>,
    }
    #[derive(serde::Deserialize)]
    struct Raw {
        #[serde(default)]
        model: Option<ModelSection>,
    }
    let raw: Raw = toml::from_str(&text).map_err(|e| {
        format!(
            "角色模型段解析失败（{}）：{e}\n期望形状：[model]\nthinking = \"high\"",
            path.display()
        )
    })?;
    match raw.model.and_then(|m| m.thinking) {
        None => Ok(None),
        Some(v) => crate::provider::thinking::ThinkingLevel::parse(&v)
            .map(Some)
            .map_err(|e| format!("角色 {name} 的 [model] thinking 非法：{e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_roundtrip_and_missing_lists_available() {
        let home = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(roles_dir(home.path())).expect("建 roles");
        std::fs::write(roles_dir(home.path()).join("architect.md"), "你是架构师。")
            .expect("写角色");
        let c = load_role(home.path(), "architect").expect("载入");
        assert_eq!(c, "你是架构师。");
        let e = load_role(home.path(), "nope").expect_err("未知角色");
        assert!(e.contains("architect") && e.contains("可用"), "{e}");
    }

    #[test]
    fn name_validation_rejects_traversal() {
        let home = tempfile::tempdir().expect("tempdir");
        for bad in ["..", "a/b", "a\\b", "", ".hidden/.md", &"x".repeat(65)] {
            assert!(load_role(home.path(), bad).is_err(), "必须拒绝：{bad}");
        }
        // 合法形态放行（文件不存在 → NotFound 类错误而非值域错）。
        let e = load_role(home.path(), "ok-name_1.md").expect_err("不存在但值域合法");
        assert!(e.contains("角色不存在"), "{e}");
    }

    #[test]
    fn list_roles_sorted_and_empty_safe() {
        let home = tempfile::tempdir().expect("tempdir");
        assert!(list_roles(home.path()).is_empty(), "目录缺失 = 空");
        std::fs::create_dir_all(roles_dir(home.path())).expect("建 roles");
        std::fs::write(roles_dir(home.path()).join("b.md"), "").expect("写");
        std::fs::write(roles_dir(home.path()).join("a.md"), "").expect("写");
        std::fs::write(roles_dir(home.path()).join("c.txt"), "").expect("非 md 忽略");
        assert_eq!(
            list_roles(home.path()),
            vec!["a".to_string(), "b".to_string()]
        );
    }

    /// #118 TC-AC5-1：无 sidecar ⇒ `Ok(None)`（= 全允许，向后兼容）。
    #[test]
    fn t118_ac5_missing_sidecar_is_none() {
        let home = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(roles_dir(home.path())).expect("建 roles");
        std::fs::write(roles_dir(home.path()).join("plain.md"), "你是助手。").expect("写");
        assert!(
            load_role_policy(home.path(), "plain")
                .expect("缺 sidecar 非错")
                .is_none()
        );
    }

    /// #118 TC-AC1-1：sidecar 解析为 `RolePolicy`（allow/deny）。
    #[test]
    fn t118_ac1_sidecar_parses_policy() {
        let home = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(roles_dir(home.path())).expect("建 roles");
        std::fs::write(
            roles_dir(home.path()).join("coding.toml"),
            "tools_allow = [\"fs\", \"search\"]\ntools_deny = [\"net\"]\n",
        )
        .expect("写 sidecar");
        let p = load_role_policy(home.path(), "coding")
            .expect("解析应成")
            .expect("应有策略");
        assert!(p.allows("fs_read"));
        assert!(p.allows("search_grep"));
        assert!(!p.allows("bash"), "白名单外必拒");
        assert!(!p.allows("fetch"), "deny 必生效");
    }

    /// #118 TC-AC4-1：未知能力组 ⇒ fail-loud（列出可用组）。
    #[test]
    fn t118_ac4_unknown_group_fails_loud() {
        let home = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(roles_dir(home.path())).expect("建 roles");
        std::fs::write(
            roles_dir(home.path()).join("ops.toml"),
            "tools_allow = [\"net-remote\"]\n",
        )
        .expect("写");
        let e = load_role_policy(home.path(), "ops").expect_err("未知组必拒");
        assert!(e.contains("net-remote"), "{e}");
        assert!(e.contains("fs") && e.contains("bash"), "应列可用组：{e}");
    }

    /// #118 TC-AC6-1：sidecar 语法错 ⇒ 字段/形状进文案（fail-loud）。
    #[test]
    fn t118_ac6_bad_toml_fails_loud() {
        let home = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(roles_dir(home.path())).expect("建 roles");
        std::fs::write(
            roles_dir(home.path()).join("broken.toml"),
            "tools_allow = [\n",
        )
        .expect("写");
        let e = load_role_policy(home.path(), "broken").expect_err("语法错必拒");
        assert!(e.contains("角色策略解析失败"), "{e}");
        assert!(e.contains("tools_allow"), "应给形状提示：{e}");
    }

    /// #118：角色名非法 ⇒ 与 `load_role` 同口径 fail-closed。
    #[test]
    fn t118_policy_name_validation() {
        let home = tempfile::tempdir().expect("tempdir");
        for bad in ["..", "a/b", ""] {
            assert!(load_role_policy(home.path(), bad).is_err(), "必拒：{bad}");
        }
    }

    /// #126：角色**模型段**（同 sidecar 文件）——缺文件 / 缺字段 ⇒ `None`；非法 ⇒ fail-loud；
    /// 与 `load_role_policy` 共读同一文件而互不影响。
    #[test]
    fn t126_role_thinking_section() {
        use crate::provider::thinking::ThinkingLevel;
        let home = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(roles_dir(home.path())).expect("建 roles");
        // 无 sidecar ⇒ None
        assert_eq!(
            load_role_thinking(home.path(), "arch").expect("缺文件 ⇒ Ok(None)"),
            None
        );
        // 只有工具段 ⇒ None（同文件不同字段互不干扰）
        std::fs::write(
            roles_dir(home.path()).join("arch.toml"),
            "tools_allow = [\"fs\"]\n",
        )
        .expect("写");
        assert_eq!(
            load_role_thinking(home.path(), "arch").expect("工具段文件 ⇒ Ok(None)"),
            None
        );
        // 模型段可解析
        std::fs::write(
            roles_dir(home.path()).join("arch.toml"),
            "[model]\nthinking = \"high\"\n",
        )
        .expect("写");
        assert_eq!(
            load_role_thinking(home.path(), "arch").expect("可解析"),
            Some(ThinkingLevel::High)
        );
        // 值与角色名非法 ⇒ fail-loud
        std::fs::write(
            roles_dir(home.path()).join("arch.toml"),
            "[model]\nthinking = \"HIGH\"\n",
        )
        .expect("写");
        let e = load_role_thinking(home.path(), "arch").expect_err("必须 fail-loud");
        assert!(e.contains("[model] thinking"), "{e}");
        assert!(
            load_role_thinking(home.path(), "../x").is_err(),
            "角色名非法"
        );
        // 两段同文件共存（工具段仍可读）
        std::fs::write(
            roles_dir(home.path()).join("arch.toml"),
            "tools_allow = [\"fs\"]\n\n[model]\npreferred = \"jingyuan/glm-5.3\"\nthinking = \"low\"\n",
        )
        .expect("写");
        assert_eq!(
            load_role_thinking(home.path(), "arch").expect("可解析"),
            Some(ThinkingLevel::Low)
        );
        assert!(
            load_role_policy(home.path(), "arch")
                .expect("工具段仍可读")
                .is_some()
        );
    }
}
