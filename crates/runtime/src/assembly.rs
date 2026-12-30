//! **#232 M1：共享装配函数**——role / MCP / skills 的唯一装配点。
//!
//! # 为什么需要它
//!
//! TUI（`crates/cli`）与 daemon（[`crate::run_driver`]）各自装配「跑一轮 Run 需要什么」。
//! 两者**各写一份**的后果实测可见：daemon 的四个装配参数长期是 `None`（role 提示 / role 策略 /
//! MCP 池 / role 名），于是同一条 goal 在两个入口拿到**不同能力**——
//! ADR-002 第 3 条（「TUI 也是客户端，通过同一份协议」）因此在代码里落不了地。
//!
//! 本模块把这三样收成**一个**函数族，两边都调它：
//!
//! | 装配面 | 函数 | 有无副作用 |
//! | --- | --- | --- |
//! | 角色（提示 + 工具策略 + 名字） | [`assemble_role`] | 无（只读文件） |
//! | 技能根 | [`assemble_skill_roots`] | 无 |
//! | MCP 规格（文件 + 旗标合流） | [`mcp_specs`] | 无 |
//! | MCP 池（真起进程） | [`build_mcp_pool`] | **有**（spawn + 握手） |
//!
//! 前三个是纯函数 ⇒ 「同一输入下两处答案必须相等」可以直接断言（AC-1 的判据）；
//! 第四个必须显式分开，否则相等断言会被进程 spawn 污染。
//!
//! # 不在这里的东西
//!
//! `config` 的加载与校验、`RunOverrides` 的构造、审批 hook 的接线都不属装配——
//! 它们各面语义不同（daemon 有 steer 队列与 session model，TUI 有 lane C 记忆）。

use std::path::Path;
use std::sync::Arc;

use soxbot_core::prompt::SkillRoots;
use soxbot_core::tools::registry::{CliToolSelection, RolePolicy};

/// 角色的装配结果（[`assemble_role`] 的产出）。
///
/// 四个字段与 `run_once_in_session` 的三个角色形参 + `role_name` 一一对应：
/// `prompt` → `role_prompt`，`policy` → `role_policy`，`name` → `role_name`。
///
/// **`PartialEq` 是判据的一部分**：AC-1 要求「逐字段相等」，所以这里不能只是个装字段的
/// 结构体——相等必须是结构体内在能力，测试才不会退化成「看起来一样」。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoleAssembly {
    /// 角色名（`can_delegate` 门控用；`None` = 无角色 ⇒ 跟随全局 `delegate.enabled`）。
    pub name: Option<String>,
    /// 角色提示词全文（`<home>/roles/<name>.md`，或内置角色）。
    pub prompt: Option<String>,
    /// 角色工具策略（与 CLI 选择合流后的结果）。
    pub policy: Option<RolePolicy>,
}

impl RoleAssembly {
    /// 无角色（= 全仓既有的「未指定角色」形态）。
    #[must_use]
    pub fn none() -> Self {
        Self::default()
    }
}

/// 装配角色：提示词 + 工具策略 + 名字（**唯一装配点**）。
///
/// 语义与「此前 TUI 每轮重载」「daemon 恒 `None`」两处逐条对齐：
///
/// 1. `role_name = None` ⇒ 三者全 `None`（不读任何文件，零行为变化）；
/// 2. 角色文件缺失 / 值域非法 ⇒ `Err`（**fail-loud**，不静默降级成无角色）；
/// 3. 工具策略 sidecar 缺失 ⇒ `policy = None`（= 全允许，向后兼容）；
/// 4. `tool_selection` 与角色策略**合流**（[`soxbot_core::tools::registry::merge_cli_selection`]）
///    ——这一步是必须的：不合流时角色策略重载会把 CLI 的 `-t/-xt/-nt` 选择**冲掉**
///    （#124 CLI-6 登记的缺陷形态）。
///
/// # Errors
/// 角色提示词或 sidecar 读取/解析失败时返回已本地化的错误文本。
pub fn assemble_role(
    home: &Path,
    role_name: Option<&str>,
    tool_selection: &CliToolSelection,
    lang: soxbot_core::i18n::Lang,
) -> Result<RoleAssembly, String> {
    let Some(name) = role_name else {
        return Ok(RoleAssembly::none());
    };
    let prompt = soxbot_core::prompt::load_role(home, name).map_err(|e| e.message(lang))?;
    let policy = soxbot_core::prompt::load_role_policy(home, name).map_err(|e| e.message(lang))?;
    let policy = soxbot_core::tools::registry::merge_cli_selection(policy.as_ref(), tool_selection);
    Ok(RoleAssembly {
        name: Some(name.to_string()),
        prompt: Some(prompt),
        policy,
    })
}

/// 装配技能根（**唯一装配点**）。
///
/// `no_skills` ⇒ 空根集（发现整体禁用）；否则「用户 + workspace 布局」再追加 `--skill` 附加根。
/// 这两条语义此前写在 `crates/cli` 侧（`tui_session::build_skill_roots`），daemon 用的是
/// 无附加根的简版——**同一事实两处实现**，本函数把它收成一处。
#[must_use]
pub fn assemble_skill_roots(
    soxbot_root: &Path,
    workspace: &Path,
    no_skills: bool,
    extra: &[String],
) -> SkillRoots {
    if no_skills {
        return SkillRoots::default();
    }
    SkillRoots::from_layout(soxbot_root, workspace)
        .with_extra(extra.iter().map(std::path::PathBuf::from).collect())
}

/// MCP 规格装配结果（[`mcp_specs`] 的产出）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct McpSpecs {
    /// 合流后的 server 规格（空 ⇒ 不挂 MCP 池）。
    pub specs: Vec<soxbot_core::mcp::McpServerSpec>,
    /// 「同名被旗标覆盖」类告警（已本地化，调用方负责打印）。
    pub warnings: Vec<String>,
}

/// 装配 MCP 规格：`mcp.json` 基线 + 旗标覆盖（**无副作用**，不起进程）。
///
/// 合流语义（#173 M1 / AC-2）：
/// 1. `mcp.json` 存在则读（解析失败 ⇒ `Err`，**不静默忽略**）；
/// 2. 旗标 `--mcp name=path` 与文件**同名覆盖**，覆盖时产生一条告警；
/// 3. 合并后为空 ⇒ `specs` 为空（调用方据此不挂池，零行为变化）。
///
/// # Errors
/// `mcp.json` 读取失败、解析失败、旗标形态非法时返回已本地化的错误文本。
pub fn mcp_specs(
    root: &Path,
    no_mcp: bool,
    flag_servers: &[String],
    lang: soxbot_core::i18n::Lang,
) -> Result<McpSpecs, String> {
    if no_mcp {
        return Ok(McpSpecs::default());
    }
    // ① mcp.json 基线（存在才读）。
    let mcp_path = root.join("mcp.json");
    let mut file_specs: Vec<soxbot_core::mcp_config::McpFileSpec> = Vec::new();
    if mcp_path.exists() {
        let raw = std::fs::read_to_string(&mcp_path).map_err(|e| {
            soxbot_core::i18n::Key::ErrMcpConfigRead
                .render(lang, &[&mcp_path.display().to_string(), &e.to_string()])
        })?;
        let parsed = soxbot_core::mcp_config::parse_mcp_json(&raw).map_err(|e| e.to_string())?;
        for s in parsed {
            file_specs.push(s);
        }
    }
    // ② 旗标（`name=path`；形态非法 ⇒ fail-closed）。
    let mut flag_specs = Vec::new();
    for s in flag_servers {
        let Some((name, path)) = s.split_once('=') else {
            return Err(soxbot_core::i18n::Key::ErrMcpNeedsNamePath.render(lang, &[s]));
        };
        flag_specs.push(soxbot_core::mcp_config::McpFileSpec {
            name: name.to_string(),
            path: path.to_string(),
            args: Vec::new(),
        });
    }
    // ③ 合流（文件基线 + 旗标同名覆盖 + 告警）。
    let (merged, merge_warnings) = soxbot_core::mcp_config::merge_specs(file_specs, flag_specs);
    let specs: Vec<soxbot_core::mcp::McpServerSpec> = merged
        .into_iter()
        .map(soxbot_core::mcp_config::McpFileSpec::into_pool_spec)
        .collect();
    let warnings = merge_warnings
        .iter()
        .map(|w| soxbot_core::i18n::Key::McpWarnLine.render(lang, &[w]))
        .collect();
    Ok(McpSpecs { specs, warnings })
}

/// 由规格**真起** MCP 池（有副作用：spawn 子进程 + 握手）。
///
/// 与 [`mcp_specs`] 分开的理由写在模块文档：相等断言必须能绕开进程 spawn。
///
/// # Errors
/// 任一端握手失败 ⇒ `Err`（fail-closed，**不降级成「没有 MCP」**——那会让工具静默消失）。
pub fn build_mcp_pool(
    specs: &[soxbot_core::mcp::McpServerSpec],
    lang: soxbot_core::i18n::Lang,
) -> Result<Option<Arc<soxbot_core::mcp::McpPool>>, String> {
    if specs.is_empty() {
        return Ok(None);
    }
    let (pool, warnings) = soxbot_core::mcp::McpPool::spawn_all(specs).map_err(|e| {
        soxbot_core::i18n::Key::ErrMcpConnectFailed.render(lang, &[&e.message(lang)])
    })?;
    for w in &warnings {
        eprintln!(
            "{}",
            soxbot_core::i18n::Key::McpWarnLine.render(lang, &[&w.render(lang)])
        );
    }
    Ok(Some(Arc::new(pool)))
}

#[cfg(test)]
#[path = "assembly_tests.rs"]
mod tests;
