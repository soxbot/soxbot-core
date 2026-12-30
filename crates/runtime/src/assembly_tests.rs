//! **#232 M1** 共享装配函数的判据（AC-1 的相等断言 + 各分支覆盖）。
//!
//! 判据口径：
//! * **相等断言**（TC-AC1-1）——「同一输入下 TUI 与 daemon 的装配参数逐字段相等」。
//!   这里不重复两份装配代码来比「看起来一样」，而是断言**装配函数本身是纯函数**
//!   （同输入两次调用结果相等）**且**两处调用点（TUI / daemon）传的是同一个函数。
//! * **非恒真**——每条正向断言都配一条反向对照（换一个输入 ⇒ 结果必须不同）。

use super::*;
use soxbot_core::i18n::Lang;
use std::path::PathBuf;

fn home() -> tempfile::TempDir {
    tempfile::tempdir().expect("tempdir")
}

/// 写一个带 policy sidecar 的角色（返回 home 路径）。
fn write_role(h: &std::path::Path, name: &str, prompt: &str, sidecar: Option<&str>) {
    let dir = h.join("roles");
    std::fs::create_dir_all(&dir).expect("mkdir roles");
    std::fs::write(dir.join(format!("{name}.md")), prompt).expect("write role md");
    if let Some(sc) = sidecar {
        std::fs::write(dir.join(format!("{name}.toml")), sc).expect("write role toml");
    }
}

// ─────────────────────────── 角色装配 ───────────────────────────

/// **TC-AC1-1**：同一输入下装配结果**逐字段相等**（AC-1 的相等断言本体）。
///
/// 断言的是 `RoleAssembly` 的 `PartialEq`——它是结构体内在能力，不是「看起来一样」。
#[test]
fn tc_ac1_1_assemble_role_is_deterministic_and_fieldwise_equal() {
    let h = home();
    write_role(
        h.path(),
        "architect",
        "you are an architect",
        Some("tools_deny = [\"bash\"]\n"),
    );
    let sel = CliToolSelection::default();
    let a = assemble_role(h.path(), Some("architect"), &sel, Lang::Zh).expect("装配");
    let b = assemble_role(h.path(), Some("architect"), &sel, Lang::Zh).expect("装配");
    assert_eq!(a, b, "同输入两次装配必须逐字段相等");
    assert_eq!(a.name.as_deref(), Some("architect"));
    assert_eq!(a.prompt.as_deref(), Some("you are an architect"));
    assert!(
        a.policy.is_some(),
        "sidecar 存在 ⇒ policy 必须为 Some（不是 None）"
    );
}

/// **反向对照（非恒真）**：换角色名 ⇒ 结果必须不同（否则相等断言毫无意义）。
#[test]
fn tc_ac1_1_assemble_role_differs_for_different_roles() {
    let h = home();
    write_role(h.path(), "architect", "you are an architect", None);
    write_role(h.path(), "worker", "you are a worker", None);
    let sel = CliToolSelection::default();
    let a = assemble_role(h.path(), Some("architect"), &sel, Lang::Zh).expect("装配");
    let b = assemble_role(h.path(), Some("worker"), &sel, Lang::Zh).expect("装配");
    assert_ne!(a, b);
    assert_ne!(a.prompt, b.prompt);
}

/// 无角色 ⇒ 三者全 `None`（**零行为变化**，不读任何文件）。
#[test]
fn tc_ac1_1_no_role_yields_all_none() {
    let h = home();
    let sel = CliToolSelection::default();
    let a = assemble_role(h.path(), None, &sel, Lang::Zh).expect("装配");
    assert_eq!(a, RoleAssembly::none());
    assert!(a.name.is_none() && a.prompt.is_none() && a.policy.is_none());
}

/// 角色不存在 ⇒ `Err`（fail-loud，不静默降级成无角色）。
#[test]
fn tc_ac1_1_missing_role_is_an_error() {
    let h = home();
    let sel = CliToolSelection::default();
    let e = assemble_role(h.path(), Some("ghost"), &sel, Lang::Zh).expect_err("必须 Err");
    assert!(!e.is_empty(), "错误文本不得为空");
}

/// sidecar 缺失 ⇒ `policy = Some(全允许)` 还是 `None`？
///
/// 实测口径：#118 「文件不存在 ⇒ Ok(None)（= 全允许）」+ `merge_cli_selection`：
/// `base.is_none() && sel.is_default()` ⇒ 返回 `None`。所以这里是 `None`。
#[test]
fn tc_ac1_1_role_without_sidecar_has_no_policy() {
    let h = home();
    write_role(h.path(), "plain", "plain role", None);
    let sel = CliToolSelection::default();
    let a = assemble_role(h.path(), Some("plain"), &sel, Lang::Zh).expect("装配");
    assert!(a.policy.is_none(), "无 sidecar 且 CLI 选择缺省 ⇒ None");
    assert_eq!(a.name.as_deref(), Some("plain"));
}

/// **CLI 选择必须与角色策略合流**（#124 CLI-6：不合流会被角色策略重载冲掉）。
///
/// 判据：无 sidecar 的角色 + `-nt`（no_tools）⇒ policy 必须是 `Some`（不是 None）。
#[test]
fn tc_ac1_1_cli_selection_is_merged_into_role_policy() {
    let h = home();
    write_role(h.path(), "plain", "plain role", None);
    let mut sel = CliToolSelection::default();
    sel.no_tools = true;
    assert!(!sel.is_default());
    let a = assemble_role(h.path(), Some("plain"), &sel, Lang::Zh).expect("装配");
    let p = a.policy.expect("CLI 选择非缺省 ⇒ 必须合流出 Some");
    assert!(p.cli_no_tools, "`-nt` 必须体现在合流结果里");
}

// ─────────────────────────── 技能根 ───────────────────────────

/// `no_skills` ⇒ 空根集（发现整体禁用）；否则含 user + workspace。
#[test]
fn tc_ac1_1_skill_roots_respect_no_skills_and_extra() {
    let root = PathBuf::from("/tmp/sox-home-x");
    let ws = PathBuf::from("/tmp/sox-ws-x");
    let off = assemble_skill_roots(&root, &ws, true, &[]);
    assert_eq!(off, SkillRoots::default());
    let on = assemble_skill_roots(&root, &ws, false, &[]);
    assert_ne!(on, SkillRoots::default());
    let plus = assemble_skill_roots(&root, &ws, false, &["/tmp/extra".to_string()]);
    assert_ne!(plus, on, "附加根必须改变结果（非恒真）");
    assert_eq!(plus.extra.len(), 1);
}

// ─────────────────────────── MCP 规格 ───────────────────────────

/// `no_mcp` ⇒ 空规格（不读文件、不起进程）。
#[test]
fn tc_ac1_1_no_mcp_yields_empty_specs() {
    let h = home();
    std::fs::write(
        h.path().join("mcp.json"),
        r#"{"servers":{"a":{"path":"/bin/echo"}}}"#,
    )
    .expect("write mcp.json");
    let got = mcp_specs(h.path(), true, &[], Lang::Zh).expect("装配");
    assert_eq!(got, McpSpecs::default());
}

/// 旗标 `--mcp name=path` 与文件同名 ⇒ **覆盖 + 告警**；不同名 ⇒ 两条都在。
#[test]
fn tc_ac1_1_mcp_flag_overrides_file_entry_with_warning() {
    let h = home();
    std::fs::write(
        h.path().join("mcp.json"),
        r#"{"servers":{"srv":{"path":"/bin/echo","args":["x"]}}}"#,
    )
    .expect("write mcp.json");
    // 同名覆盖
    let got = mcp_specs(h.path(), false, &["srv=/other/bin".to_string()], Lang::Zh)
        .expect("装配");
    assert_eq!(got.specs.len(), 1, "同名覆盖不新增条目");
    assert_eq!(got.specs[0].path, "/other/bin");
    assert!(!got.warnings.is_empty(), "覆盖必须留告警");
    // 不同名 ⇒ 两条
    let two = mcp_specs(h.path(), false, &["extra=/other/bin".to_string()], Lang::Zh)
        .expect("装配");
    assert_eq!(two.specs.len(), 2);
}

/// 旗标形态非法（缺 `=`）⇒ `Err`（fail-closed）。
#[test]
fn tc_ac1_1_mcp_flag_without_equals_is_an_error() {
    let h = home();
    let e = mcp_specs(h.path(), false, &["broken".to_string()], Lang::Zh).expect_err("必须 Err");
    assert!(!e.is_empty());
}

/// 空规格 ⇒ 不挂池（`build_mcp_pool` 返回 `Ok(None)`，**不 spawn**）。
#[test]
fn tc_ac1_1_empty_specs_never_spawns() {
    let got = build_mcp_pool(&[], Lang::Zh).expect("空规格不应报错");
    assert!(got.is_none());
}

/// `mcp.json` 解析失败 ⇒ `Err`（不静默忽略）。
#[test]
fn tc_ac1_1_broken_mcp_json_is_an_error() {
    let h = home();
    std::fs::write(h.path().join("mcp.json"), "{not json").expect("write");
    assert!(mcp_specs(h.path(), false, &[], Lang::Zh).is_err());
}
