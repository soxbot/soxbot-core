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
    /// **终局语义化原因**（#201 S2：五态粘性——委派结算不降级为泛化失败；
    /// 模型/调用方可据此区分「截断 ⇒ 缩短输出」「取消 ⇒ 别重派」换方案）。
    /// 与 `ok` 并存（D2 决议）：约定 `ok == true ⇔ stop_reason == Completed`，
    /// 一致性由单元测试钉死（#201 S3）。
    pub stop_reason: crate::agent::report::StopReason,
}

/// **ADR-033 M2（fanout，路线甲）**：单个子任务入参（`tasks[i]` 项）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelegateTask {
    /// 子任务描述（必填非空；语义同单任务形态的 `goal`）。
    pub goal: String,
    /// 派生角色名（选填；`None` = 无角色）。
    pub role: Option<String>,
}

/// **ADR-033 M2（fanout，路线甲）**：批量执行结果（逐子任务交付，**不整批同生共死**）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelegateBatchOutcome {
    /// 逐子任务结果（**与入参 `tasks` 等长同序**——稳定序合并，调用方按索引取回）。
    pub results: Vec<ChildResult>,
    /// 整批汇总成功位（任一子任务失败 ⇒ false；单任务形态恒等于该子任务的 ok）。
    pub ok: bool,
}

/// 单个子任务的结果（批量交付的最小单元；`ok`/`text` 语义与单任务形态一致）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildResult {
    /// 子会话 id（留痕；前置失败 / `--no-session` ⇒ 空串）。
    pub child_session_id: String,
    /// 结果正文（成功 = 子 Run 模型原文；失败 = 错误/预算原因文本）。
    pub text: String,
    /// 该子任务是否成功。
    pub ok: bool,
    /// 终局语义化原因（语义同 [`DelegateOutcome::stop_reason`]；批量逐槽交付）。
    pub stop_reason: crate::agent::report::StopReason,
}

/// **P1（异步派生）**：`wait: false` 的即时回执。
///
/// 语义：派生**已经发生**（子会话已建、子 Run 已在后台跑），这里只带回寻址句柄与
/// 模型面文本；**结果不经 tool_result 交付**，而是子代理完成后由唤醒通道送回
/// （[`DelegateSpawnExecutor`] 的 runtime 落地负责）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelegateSpawn {
    /// 寻址句柄（展示形 `sub-<hex>`；模型后续可用 `subagent` action 面寻址）。
    pub handle: String,
    /// 子会话 id（`--no-session` ⇒ 空串，诚实语义同 [`DelegateOutcome`]）。
    pub child_session_id: String,
    /// 模型面文本（tool_result 正文——「已在后台启动，去做别的活」）。
    pub text: String,
}

/// **P1（异步派生）**：即时派生 seam（`wait: false` 专用）。
///
/// 与 [`DelegateExecutor`] 的差异**只在交付时机**：
/// - 同步臂：阻塞到子 Run 结束，结果文本作 tool_result（现状）；
/// - 异步臂：**立即返回** [`DelegateSpawn`]，子 Run 在后台跑，完成后经唤醒通道
///   （runtime 侧 steer 队列 follow-up）把结果摘要送回主模型。
///
/// 事件契约：`SubagentStarted` 由 core 臂在派生**前**派发（与同步臂同款观测面），
/// `id` 是 **probe id**（`sub-N`，派生瞬间真子会话 id 还不存在）。`SubagentProgress`
/// 与 `SubagentFinished` 由执行核在子 Run 进行/结束时派发，**`id` 必须用同一个
/// probe id**——状态区树按 id 关联节点，用真子会话 id 会找不到（2026-11 实测：
/// 4 条 started / 3 条 finished，且 id 全对不上，导致「running 幽灵节点」常驻）。
///
/// 为什么完成事件不能由 core 这里派发：异步臂的 worker 在后台线程跑
/// （`thread::scope` 派生），而父 `on_event` 是 `&mut dyn FnMut`——不可跨线程
/// 共享。所以 worker 把 `SubagentFinished` 推进 runtime 侧的共享队列
/// （`Arc<Mutex<Vec<RunEvent>>>`，由 `run_once` 创建并在 scope join 后转发）。
///
/// - `goal` / `role`：模型给出的参数（原样）。
/// - `probe_id`：core 已派发 `SubagentStarted` 用过的 id（worker 收尾必须用它）。
///
/// 完成事件（`SubagentFinished`）由执行核自己写进 runtime 侧的共享队列
/// （`Arc<Mutex<Vec<RunEvent>>>`，在 `run_once` 创建），主 run 返回后由同一线程
/// 排空转发——`on_event` 是 `&mut dyn FnMut`，worker 线程碰不到它。
pub type DelegateSpawnExecutor<'a> =
    &'a dyn Fn(&str, Option<&str>, &str) -> Result<DelegateSpawn, String>;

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
pub type DelegateExecutor<'a> = &'a dyn Fn(
    &str,
    Option<&str>,
    &mut dyn FnMut(&crate::agent::events::RunEvent),
) -> Result<DelegateOutcome, String>;

/// **ADR-033 M2（fanout，路线甲）**：批量执行 seam（真并发——runtime 侧按
/// `maxConcurrent` 开工作池并行跑子任务，全部结束后**稳定序**返回）。
///
/// 入参：
/// - `tasks`：子任务数组（结果**等长同序**返回 [`DelegateBatchOutcome::results`]）；
/// - `probe_ids`：与 `tasks` **等长**的观测 id（core 拦截臂已按它们派发
///   `SubagentStarted`；执行核的 `SubagentProgress` / `SubagentFinished` 事件
///   **必须**用同款 id 标记——状态区树据此关联）；
/// - `on_event`：父事件流回调（同 [`DelegateExecutor`]）——执行核在多线程工作池里
///   产生事件，经 channel 归并回**单线程**回调（`&mut dyn FnMut` 不可跨线程共享）。
///
/// 事件契约：`SubagentStarted` 由 core 臂派发；`SubagentProgress`（子任务工具活动）
/// 与 `SubagentFinished`（真子会话 id / 单任务耗时）由执行核派发。
///
/// 返回 `Err` 仅限整批前置失败；单个子任务的失败（role 装载失败 / 预算拒绝 /
/// 子 Run 失败 / 预算超限）一律 `Ok` + 对应 `ChildResult { ok: false }`
/// （诚实交付，不整批连坐）。
pub type DelegateBatchExecutor<'a> = &'a dyn Fn(
    &[DelegateTask],
    &[String],
    &mut dyn FnMut(&crate::agent::events::RunEvent),
) -> Result<DelegateBatchOutcome, String>;

/// `delegate` 工具定义（advisor `tool_def()` 同构；进 prompt 工具段由 run.rs 注入）。
#[must_use]
pub fn tool_def() -> crate::prompt::ToolDef {
    crate::prompt::ToolDef {
        name: DELEGATE_TOOL_NAME.to_string(),
        description: "Delegate a subtask to a subagent: it runs as its own session with its own context and tool set, then hands the result back to you. Use it proactively when a subtask is self-contained (research, bulk checks, independent review) or when the task splits into independent parts — pass a `tasks` array to run them in parallel (results come back in the same order). Do NOT delegate subtasks that depend on each other or write to the same files. Each goal should state: the objective, which files/scope it may touch, and what a good result looks like. Pass \"wait\": false to start the subagent in the background and keep working meanwhile — the result is delivered back automatically when it finishes. Parameters: goal (required unless tasks), role (optional), tasks (optional array of {goal, role}), wait (optional bool, default true).".to_string(),
        parameters_schema: serde_json::json!({
            "type": "object",
            "properties": {
                "goal": {"type": "string", "description": "Self-contained subtask description for the subagent (single-task form)"},
                "role": {"type": "string", "description": "Optional role name for the subagent (single-task form). Available roles: researcher, planner, worker, reviewer (see docs; \"general\" is the main session's fixed role and is accepted as a role-less pass-through). Omit for a plain role-less subagent"},
                "wait": {"type": "boolean", "description": "true (default) = block until the subagent finishes and return its result; false = start it in the background and continue — the result is delivered back automatically on completion (single-task form only)"},
                "tasks": {
                    "type": "array",
                    "description": "Parallel fanout: run several independent subtasks concurrently; results are returned in the same order as this array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "goal": {"type": "string", "description": "Self-contained subtask description (required)"},
                            "role": {"type": "string", "description": "Optional role name for this subtask"}
                        },
                        "required": ["goal"]
                    }
                }
            }
        }),
    }
}

/// **ADR-033 M2**：单次 fanout 的子任务数上界（与缺省 `delegate.maxSubagents` 同值；
/// 超界 fail-closed 拒绝整批——护栏语义在预算闸，这里只挡「一次调用想派 N 个」的
/// 明显滥用，N 更大时应拆多次调用让累计护栏记账）。
pub const MAX_FANOUT: usize = 8;

/// **P1（异步派生）**：`wait` 参数解析——缺省/`true` = 同步等待（现状），`false` = 即时回执。
/// 非布尔值 fail-closed。
fn parse_wait_arg(args: &serde_json::Value) -> Result<bool, String> {
    match args.get("wait") {
        None | Some(serde_json::Value::Bool(true)) => Ok(true),
        Some(serde_json::Value::Bool(false)) => Ok(false),
        Some(_) => Err("delegate: wait must be a boolean (true = block until done, false = start in background)".to_string()),
    }
}

/// `delegate` 入参解析（fail-closed；单任务形态 `goal` 必填非空）。
///
/// **路线甲（M2）**：`tasks` 数组优先——存在即按批量解析（每项 goal 必填非空、
/// 条数 `1..=MAX_FANOUT`）；`tasks` 缺失/非数组 ⇒ 回退单任务旧形态（**字节级不变**）。
/// **P1**：`wait: false` 仅单任务形态有效（批量 fanout 本身是阻塞聚合面，
/// `wait:false` 与批量组合 ⇒ fail-closed）。
/// 返回 `(单任务形态), Err` / `Ok(批量)` 由调用方按形状分派。
#[must_use]
pub fn parse_args(
    args: &serde_json::Value,
) -> Result<(String, Option<String>, Option<Vec<DelegateTask>>), String> {
    let tasks = parse_tasks_arg(args)?;
    let goal = args
        .get("goal")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if goal.is_empty() && tasks.is_none() {
        return Err("delegate: goal is required and must be a non-empty string".to_string());
    }
    let role = args
        .get("role")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    Ok((goal, role, tasks))
}

/// **P1**：解析结果（goal/role/tasks + wait 位）——`parse_args` 的超集。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedArgs {
    pub goal: String,
    pub role: Option<String>,
    pub tasks: Option<Vec<DelegateTask>>,
    /// `wait: false` ⇒ 后台派生（缺省 true = 同步等待，与现状逐字节一致）。
    pub wait: bool,
}

/// `parse_args` 的 P1 扩展版（新增 `wait` 位；单任务 `goal` + `wait:false` 组合合法，
/// 批量 + `wait:false` fail-closed）。
///
/// # Errors
/// 同 [`parse_args`]；另加：`wait` 非布尔、批量形态携带 `wait:false`。
pub fn parse_args_v2(args: &serde_json::Value) -> Result<ParsedArgs, String> {
    let (goal, role, tasks) = parse_args(args)?;
    let wait = parse_wait_arg(args)?;
    if tasks.is_some() && !wait {
        return Err(
            "delegate: wait:false is only supported for the single-task form (tasks fanout always delivers as a whole)".to_string(),
        );
    }
    Ok(ParsedArgs {
        goal,
        role,
        tasks,
        wait,
    })
}

/// `tasks` 数组解析（fail-closed；缺失/非数组 ⇒ `None` = 单任务形态回退）。
fn parse_tasks_arg(args: &serde_json::Value) -> Result<Option<Vec<DelegateTask>>, String> {
    let Some(v) = args.get("tasks") else {
        return Ok(None);
    };
    let Some(arr) = v.as_array() else {
        return Err("delegate: tasks must be an array of {goal, role?}".to_string());
    };
    if arr.is_empty() {
        return Err(
            "delegate: tasks must not be empty (use the single-task form instead)".to_string(),
        );
    }
    if arr.len() > MAX_FANOUT {
        return Err(format!(
            "delegate: tasks length {} exceeds the per-call fanout cap {MAX_FANOUT} (split into multiple delegate calls)",
            arr.len()
        ));
    }
    let mut out = Vec::with_capacity(arr.len());
    for (i, item) in arr.iter().enumerate() {
        let goal = item
            .get("goal")
            .and_then(|g| g.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if goal.is_empty() {
            return Err(format!(
                "delegate: tasks[{i}].goal is required and must be a non-empty string"
            ));
        }
        let role = item
            .get("role")
            .and_then(|r| r.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        out.push(DelegateTask { goal, role });
    }
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_def_shape() {
        let d = tool_def();
        assert_eq!(d.name, "delegate");
        assert!(d.description.contains("subagent"));
        assert!(d.description.contains("tasks"), "M2 fanout 参数进描述面");
        // M2 起必填语义移入 parse_args（单任务形态才强制 goal）——schema 顶层无 required。
        assert!(d.parameters_schema.get("required").is_none());
        assert!(d.parameters_schema["properties"]["role"].is_object());
        assert!(
            d.parameters_schema["properties"]["tasks"]["items"].is_object(),
            "M2：tasks 数组参数（items = {{goal 必填, role 选填}}）"
        );
        assert_eq!(
            d.parameters_schema["properties"]["tasks"]["items"]["required"][0],
            "goal"
        );
    }

    #[test]
    fn parse_args_goal_required() {
        let e = parse_args(&serde_json::json!({})).expect_err("缺 goal 必拒");
        assert!(e.contains("goal is required"), "{e}");
        let e = parse_args(&serde_json::json!({"goal": "   "})).expect_err("纯空白必拒");
        assert!(e.contains("goal is required"), "{e}");
        let (goal, role, tasks) = parse_args(&serde_json::json!({"goal": "查一下"})).expect("合法");
        assert_eq!(goal, "查一下");
        assert_eq!(role, None);
        assert_eq!(tasks, None, "无 tasks ⇒ 单任务形态");
        let (goal, role, tasks) =
            parse_args(&serde_json::json!({"goal": "g", "role": "architect"})).expect("合法");
        assert_eq!(goal, "g");
        assert_eq!(role.as_deref(), Some("architect"));
        assert_eq!(tasks, None);
        // 空 role ⇒ None（视为未指定）。
        let (_, role, _) = parse_args(&serde_json::json!({"goal": "g", "role": "  "}))
            .expect("空白 role = 未指定");
        assert_eq!(role, None);
    }

    // ── ADR-033 M2（fanout 路线甲）：tasks 数组解析 ──

    #[test]
    fn m2_parse_tasks_batch_form() {
        let (_, _, tasks) = parse_args(&serde_json::json!({
            "tasks": [
                {"goal": "查 A", "role": "senior"},
                {"goal": "查 B"}
            ]
        }))
        .expect("批量合法");
        let tasks = tasks.expect("tasks = Some");
        assert_eq!(tasks.len(), 2);
        assert_eq!(
            tasks[0],
            DelegateTask {
                goal: "查 A".into(),
                role: Some("senior".into())
            }
        );
        assert_eq!(
            tasks[1],
            DelegateTask {
                goal: "查 B".into(),
                role: None
            }
        );
    }

    #[test]
    fn m2_parse_tasks_fail_closed() {
        // 空数组必拒。
        let e = parse_args(&serde_json::json!({"tasks": []})).expect_err("空 tasks 必拒");
        assert!(e.contains("must not be empty"), "{e}");
        // 非数组必拒。
        let e = parse_args(&serde_json::json!({"tasks": "x"})).expect_err("非数组必拒");
        assert!(e.contains("must be an array"), "{e}");
        // 项缺 goal 必拒（fail-closed 带索引定位）。
        let e = parse_args(&serde_json::json!({"tasks": [{"goal": "a"}, {}]}))
            .expect_err("项缺 goal 必拒");
        assert!(e.contains("tasks[1].goal is required"), "{e}");
        // 纯空白 goal 必拒。
        let e = parse_args(&serde_json::json!({"tasks": [{"goal": "   "}]}))
            .expect_err("空白 goal 必拒");
        assert!(e.contains("tasks[0].goal is required"), "{e}");
        // 超过单次 fanout 上界必拒。
        let many: Vec<_> = (0..=MAX_FANOUT)
            .map(|i| serde_json::json!({"goal": format!("g{i}")}))
            .collect();
        let e = parse_args(&serde_json::json!({"tasks": many})).expect_err("超上界必拒");
        assert!(e.contains("fanout cap"), "{e}");
        // 上界恰好 = MAX_FANOUT ⇒ 合法。
        let ok: Vec<_> = (0..MAX_FANOUT)
            .map(|i| serde_json::json!({"goal": format!("g{i}")}))
            .collect();
        let (_, _, tasks) = parse_args(&serde_json::json!({"tasks": ok})).expect("=MAX 合法");
        assert_eq!(tasks.expect("Some").len(), MAX_FANOUT);
        // 空白 role ⇒ None。
        let (_, _, tasks) =
            parse_args(&serde_json::json!({"tasks": [{"goal": "g", "role": " "}]})).expect("合法");
        assert_eq!(tasks.expect("Some")[0].role, None);
    }
}
