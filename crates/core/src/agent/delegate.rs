//! #173 M4（AC-5）：子 agent 委派——`delegate` 工具 + 交接 seam。
//!
//! 架构（ADR-020 口径「声明式 + 既有原子操作」+ ADR-033 D1/D2 单次委派）：
//! - **工具面**：与 advisor 同构——工具段注入（`can_delegate` 角色 sidecar 开）+ 主环拦截，
//!   **不进 `TOOL_TABLE`**（零配置 ⇒ 工具不存在 ⇒ AC-6 逐字节零变化）。
//! - **执行 seam**：core 定义 [`DelegateExecutor`] 闭包类型，runtime 在构建
//!   `AgentLoop` 时注入真实执行核（子会话 + 子 journal + 角色覆盖模型）——
//!   core 不依赖 runtime（与 steer_source 同款解耦判例）。
//! - **深度 = 1**：子 Run 由 runtime 构造时**不注入** delegate seam ⇒ 结构性防环
//!   （子 agent 不可能再派生），对应 ADR-033 D2「深度限制」的本批落地口径。
//! - **交接**：子 Run 结束后结果文本作为 tool_result 回主模型；派生链留痕
//!   （主会话 `delegate.finished` + 子会话 `delegate.spawned`，journal 由 runtime 落）。

/// `delegate` 工具名（模型可见；主环拦截键）。
pub const DELEGATE_TOOL_NAME: &str = "delegate";

/// 委派执行结果（AC-5 交接契约）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelegateOutcome {
    /// 子会话 id（派生链留痕；`--no-session` ⇒ 空串，诚实语义）。
    pub child_session_id: String,
    /// 子 Run 结果文本（tool_result 正文——回主模型）。
    pub text: String,
    /// 子 Run 是否成功（false ⇒ 错误文本已入 text，模型可换方案）。
    pub ok: bool,
}

/// 委派执行 seam（**闭包解耦**——core 不依赖 runtime，与 steer_source 判例同款）。
///
/// 入参：
/// - `goal`：模型给出的子任务描述（`goal` 参数，原样）；
/// - `role`：派生角色名（`role` 参数；None = 无角色 = 主 agent 同款无角色）；
/// - `on_event`：**父事件流回调**（ADR-033 D1 观测面）——执行核用它派发
///   [`crate::agent::events::RunEvent::SubagentStarted`] / `SubagentProgress` /
///   `SubagentFinished`，使状态区能实时呈现子代理树。
///
/// 为什么把回调**当参数传**而不是让 runtime 闭包捕获父 `on_event`：父 `on_event`
/// 本身是 `&mut dyn FnMut`，既要交给 `run_once_with_prompt` 又要给派生核用 ⇒
/// 双可变借用不成立。由**调用点**（主环拦截臂）把自己的 `on_event` 借出来传下去，
/// 借用关系天然线性。
///
/// 父会话 id 由 runtime 构造闭包时捕获（AgentLoop 不知会话 id，core 不传）。
///
/// 返回 `Result<DelegateOutcome, String>`：Err = 前置失败（模型面文本，fail-closed 不炸主会话）。
pub type DelegateExecutor<'a> =
    &'a dyn Fn(&str, Option<&str>, &mut dyn FnMut(&crate::agent::events::RunEvent)) -> Result<DelegateOutcome, String>;

/// `delegate` 工具定义（advisor `tool_def()` 同构；进 prompt 工具段由 run.rs 注入）。
#[must_use]
pub fn tool_def() -> crate::prompt::ToolDef {
    crate::prompt::ToolDef {
        name: DELEGATE_TOOL_NAME.to_string(),
        description: "Delegate a subtask to a subagent: it runs as its own session with its own context and tool set, then hands the result back to you. Use this for self-contained subtasks (research, bulk checks, drafting) that would flood the main conversation. Parameters: goal (required), role (optional, a role name for the subagent).".to_string(),
        parameters_schema: serde_json::json!({
            "type": "object",
            "properties": {
                "goal": {"type": "string", "description": "Self-contained subtask description for the subagent"},
                "role": {"type": "string", "description": "Optional role name (a role defined in the roles directory) for the subagent"}
            },
            "required": ["goal"]
        }),
    }
}

/// `delegate` 入参解析（fail-closed；`goal` 必填非空）。
#[must_use]
pub fn parse_args(args: &serde_json::Value) -> Result<(String, Option<String>), String> {
    let goal = args
        .get("goal")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if goal.is_empty() {
        return Err("delegate: goal is required and must be a non-empty string".to_string());
    }
    let role = args
        .get("role")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    Ok((goal, role))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_def_shape() {
        let d = tool_def();
        assert_eq!(d.name, "delegate");
        assert!(d.description.contains("subagent"));
        assert_eq!(d.parameters_schema["required"][0], "goal");
        assert!(d.parameters_schema["properties"]["role"].is_object());
    }

    #[test]
    fn parse_args_goal_required() {
        let e = parse_args(&serde_json::json!({})).expect_err("缺 goal 必拒");
        assert!(e.contains("goal is required"), "{e}");
        let e = parse_args(&serde_json::json!({"goal": "   "})).expect_err("纯空白必拒");
        assert!(e.contains("goal is required"), "{e}");
        let (goal, role) = parse_args(&serde_json::json!({"goal": "查一下"})).expect("合法");
        assert_eq!(goal, "查一下");
        assert_eq!(role, None);
        let (goal, role) =
            parse_args(&serde_json::json!({"goal": "g", "role": "architect"})).expect("合法");
        assert_eq!(goal, "g");
        assert_eq!(role.as_deref(), Some("architect"));
        // 空 role ⇒ None（视为未指定）。
        let (_, role) = parse_args(&serde_json::json!({"goal": "g", "role": "  "}))
            .expect("空白 role = 未指定");
        assert_eq!(role, None);
    }
}
