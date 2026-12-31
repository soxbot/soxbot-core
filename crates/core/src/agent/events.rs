//! Run 事件流（裁定 #5）：回调注入，T7 TUI 与 T10 契约消费。
//!
//! # 工具事件的**数据面**（Epic #136 / TUI-1）
//!
//! 口径：**事件面带全量数据，裁剪在呈现层** —— TUI 要回答「`fs_list` 列了哪些文件」
//! （业主：#136「这是 harness，输出要能让用户据以决策」），故 `ToolStarted` 带**入参**、
//! `ToolFinished` 带**结果正文**与**耗时**。
//!
//! * **入参**：模型给出的**原始 JSON**（`args`）——不 reinterpret，不裁剪。
//! * **结果正文**：`ToolOutput.text` 原文；仅受**事件面硬上限** [`TOOL_EVENT_TEXT_LIMIT_BYTES`]
//!   约束（防单事件爆内存），超限**显式截断并标记**（[`truncate_tool_text`]），**不静默丢**。
//! * **耗时**：工具执行的墙钟毫秒（`duration_ms`）。
//!
//! 渲染侧的折叠/预览行数（pi：read/write 10 行、grep 15、ls/find 20）属 **TUI-4**，
//! **不在本层**——本层丢信息会让渲染层无法恢复。

/// Run 终态（"失败也要交付"——失败/取消同样进事件流与 RunReport）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunOutcome {
    /// 正常完成（finish_reason=stop 或等价）。
    Succeeded,
    /// 循环级失败（provider 错误 / 轮次上限 / 输出截断 / 协议错误）。
    Failed(String),
    /// 用户取消（§4.9：已产出部分保留）。
    Cancelled,
}

/// **S4（longrun-stability）**：看门狗判「本轮卡住」的判据轴。
///
/// 两轴语义不同（**不能混为一谈**）：
/// * [`StallAxis::Idle`] = 无进展（距上次进展 ≥ `run.idleTimeoutSecs`）—— 判死 ⇒ 取消
///   ⇒ **交守护账本续跑**（卡住的轮次换个机会再跑）；
/// * [`StallAxis::Wall`] = 墙钟总预算（`run.maxWallSecs` 到点）—— 判死 ⇒ 取消 ⇒
///   **不续跑**（预算已耗尽，再跑必然立刻再超），诚实失败并说明预算耗尽。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StallAxis {
    /// 无进展（idle）判据。
    Idle,
    /// 墙钟总预算（wall）判据。
    Wall,
}

impl StallAxis {
    /// wire / journal 用的稳定短名（**不随语言变**）。
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Wall => "wall",
        }
    }
}

/// **S9（安全 L4 / AC5）**：安全事件类别（`security.event` 的 `class` 字段）。
///
/// 五类是 plan 的 AC5 枚举（敏感工件 / 出域形态 / 会话哨兵 / Lane C 放行 / 模型不匹配），
/// 外加 [`Self::InjectionExempt`]：AC3（S8 的来源豁免）要求「豁免也要记一条
/// `security.event`」，但 AC5 的枚举里没有对应类目 ⇒ 补第六类，避免把豁免硬塞进
/// 语义不符的类目（那会让审计面撒谎）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecurityClass {
    /// 敏感工件（路径 / 环境整体打印）被拒或需确认。
    SensitivePath,
    /// 出域字符串（URL / 命令串）含凭据形态。
    SensitiveOutbound,
    /// 会话哨兵（canary）出现在出域面或命令串里。
    Canary,
    /// Lane C（难逆操作）被放行。
    LaneCRelease,
    /// 响应模型与请求不符（上游换了模型 / 中转替换端点）。
    ModelMismatch,
    /// 聊天模板标记命中（中和或来源豁免）——记账以便回溯「有人试图注入」。
    ///
    /// ★ AC5 的枚举只列了五类，本类是**第六类**：AC3 要求「豁免也要记一条
    /// `security.event`」，而五类里没有语义相符的类目。硬塞进别的类目会让审计面
    /// 撒谎，故单列。中和（`decision=blocked`）与豁免（`allowed_by_exemption`）共用本类。
    InjectionMarker,
}

impl SecurityClass {
    /// journal / 机器面用的稳定短名（**不随语言变**）。
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::SensitivePath => "sensitive_path",
            Self::SensitiveOutbound => "sensitive_outbound",
            Self::Canary => "canary",
            Self::LaneCRelease => "lane_c_release",
            Self::ModelMismatch => "model_mismatch",
            Self::InjectionMarker => "injection_marker",
        }
    }
}

/// **S9（安全 L4 / AC5）**：安全事件的裁决（`security.event` 的 `decision` 字段）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecurityDecision {
    /// 在工具执行前被拦下（出域形态 / 哨兵 / 模型不匹配）。
    Blocked,
    /// 被审批闸门拒绝（敏感工件）。
    Denied,
    /// 被放行（Lane C 难逆操作 / 逐条确认后的敏感工件读）。
    Allowed,
    /// 命中但按来源豁免（不中和，仍记账）。
    AllowedByExemption,
}

impl SecurityDecision {
    /// journal / 机器面用的稳定短名（**不随语言变**）。
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Blocked => "blocked",
            Self::Denied => "denied",
            Self::Allowed => "allowed",
            Self::AllowedByExemption => "allowed_by_exemption",
        }
    }
}

/// Run 事件（循环过程与终态的统一流）。
// `IntentRouted.confidence` 是 f64 ⇒ 枚举只能 derive `PartialEq`（`Eq` 需全字段
// 总序；`AssertParamIsEq` 判例）。既有消费面全部按臂匹配，无 `Eq` 依赖。
#[derive(Debug, Clone, PartialEq)]
pub enum RunEvent {
    /// 轮次开始（1-based）。
    RoundStarted(usize),
    /// 正文增量（透传）。
    TextDelta(String),
    /// 推理增量（透传）。
    ReasoningDelta(String),
    /// 工具开始执行（#136 TUI-1）：`args` = 模型给出的**原始入参**（JSON，不 reinterpret）。
    ToolStarted {
        name: String,
        args: serde_json::Value,
    },
    /// 工具执行结束（ok=false ⇒ 错误已入史，模型可换方案）。
    ///
    /// - `summary`：结果**正文**（成功 = `ToolOutput.text`；失败 = 错误文本）——
    ///   供 TUI 展示/展开（#136 TUI-4）；超限已按 [`truncate_tool_text`] 标记。
    /// - `duration_ms`：工具执行墙钟毫秒（**本层测量**，不是在呈现层猜）。
    ToolFinished {
        name: String,
        ok: bool,
        summary: String,
        duration_ms: u64,
    },
    /// ADR-031：后台任务入队（并发满，排队等待；不报错、不刷屏）。
    BackgroundTaskQueued { task_id: String, command: String },
    /// ADR-031：后台任务启动（`bash_bg` 注册到 BgTaskRegistry）。
    BackgroundTaskStarted { task_id: String, command: String },
    /// ADR-031：后台任务完成（监控线程 waitpid → 注入 task.finished）。
    ///
    /// **S2（#bg-governance）**：附资源摘要——`death_cause`（死因：退出码/信号/超时）、
    /// `peak_rss_kb`（峰值 RSS，0=未知）、`elapsed_ms`（墙钟耗时）。
    BackgroundTaskFinished {
        task_id: String,
        exit_code: i32,
        summary: String,
        death_cause: crate::agent::bg_registry::DeathCause,
        peak_rss_kb: u64,
        elapsed_ms: u64,
    },
    /// ADR-031：后台任务被孤儿化（Run 结束时未完成 ⇒ run() 清理阶段 kill + report）。
    BackgroundTaskOrphaned { task_id: String, command: String },
    /// #171 T1（AC-1）：steer 插话注入（运行中收到 RPC steer ⇒ 下一模型请求前）。
    /// `text` = 插话正文；journal 由 on_event 链落盘（provenance 留痕——ADR-030 面）。
    SteerInjected { text: String },
    /// Issue #201 S1（4.5 采纳）：模型可见工具集在相邻轮发生变化（deferred 激活 /
    /// advisor/council/delegate/code/tool_search 条件注入）⇒ 恰派发一次本事件。
    /// `text` = 已渲染的注入文本（与史中 `Role::User` 消息同串——不静默，ADR-018）。
    ///
    /// 定位与 `SteerInjected` 同组：进程内呈现事件 + journal 既有链留痕；
    /// wire 不上（toolset 全量清单已在后续请求 `request.tools` 自然可见，无需 wire）。
    ToolsetChanged { text: String },
    /// Issue #201 S4（4.3 采纳）：pre-step 准入钩子拒绝了本轮请求
    ///（**开轮不开步**：零模型调用、零史写入）。
    ///
    /// `hook` = 拦截的钩子名（D6 命名形态的价值兑现——留痕可定位是哪道门禁拦的）；
    /// `reason` = 钩子给出的原因（原始文本，未渲染）；`text` = 结算文本
    ///（已按 zh 取词，与 `RunOutcome::Failed` / 模型可见面同串）。
    ///
    /// 定位与 `ToolsetChanged` 同组：进程内呈现事件 + journal 既有链留痕；
    /// wire 不上（终局 `RunOutcome::Failed` 已随 `RunStateChanged.detail` 上 wire）。
    PreStepRejected {
        hook: String,
        reason: String,
        text: String,
    },
    /// #201 S2（4.2/4.6）：Run 终局的语义化原因（粘性载体）。恰在
    /// [`RunEvent::Finished`] 之前派发一次；委派链的子执行核经此把
    /// `max_tokens` 语义带出主环（`RunOnceOutcome` 不承载，S3 贯通）。
    StopReason {
        reason: crate::agent::report::StopReason,
    },
    /// 用量上报（AC-12 数据源）。
    ///
    /// - `used`：累计用量（**provider 真值优先**，无真值 ⇒ 轮首估算诚实回落，见 `run.rs`）。
    /// - `limit`：模型上下文窗口。
    /// - `input` / `output`：累计**真实** input / output token（#136 TUI-2：footer 的
    ///   `↑in ↓out`）。`0` = 本次**无真值**（provider 不给 usage）⇒ 呈现层**不显示该段**
    ///   （不造数：宁缺勿假）。
    /// - `cache_read` / `cache_write`（#198 T2）：累计**真实**缓存分项 token。
    ///   口径：anthropic `cache_read_input_tokens` / `cache_creation_input_tokens`；
    ///   openai `prompt_tokens_details.cached_tokens`（cache_write 恒 0，无此概念）。
    ///   `0` = 无真值 ⇒ footer 成本段不计该分项（不猜）。
    Usage {
        used: u64,
        limit: u64,
        input: u64,
        output: u64,
        cache_read: u64,
        cache_write: u64,
    },
    /// 节点开始执行（#100-T3 拓扑驱动；多节点编排）。done/total 供 TUI 计数（T6）。
    NodeStarted {
        node_id: String,
        done: usize,
        total: usize,
    },
    /// 节点执行结束（ok=false ⇒ 失败或被传播跳过；无 NodeStarted 的 NodeFinished = 跳过语义）。
    NodeFinished {
        node_id: String,
        ok: bool,
        done: usize,
        total: usize,
    },
    /// Run 结束（每次 Run 恰好一次）。
    Finished(RunOutcome),
    /// `intent-cache-echo` S2（D3=A/D4=A）：**本轮实际生效模型**回显（`provider/model`）。
    ///
    /// 每 run 至多一次；**三终态（成功/失败/取消）都派发**——由 cli run 线程出口
    /// （`tui_session.rs` 四处提交路径共用）按 `RunOnceOutcome::effective_model` 派发。
    /// 路由启用 ⇒ 判定/缓存结论；路由未启用 ⇒ 运行侧回落主力模型（S1 兜底注释落地）。
    /// **无真值不造数**：空串 ⇒ 不派发（呈现层同样不上屏）。
    /// 呈现通道 = 瞬时行（`push_event_line_raw`）：不迁 7 态、不入 scrollback
    ///（与 IntentRouted 同组——过程信息，不是正文）。不上 wire（同组判例）。
    EffectiveModel { model: String },
    /// **流中断重试**（#166）：流中途错误 + 已收**纯文本**载荷（零工具执行）⇒
    /// 可安全重试（工具执行发生在流成功后，流中断 ⇒ 零工具副作用）。
    /// 通知呈现层：刚才那段正文是**中断的半截**（`partial_text`），正在重试。
    /// `reason` = 末次失败错误体（**结构化**，按生效语言渲染）。
    StreamInterrupted {
        partial_text: String,
        reason: crate::provider::ProviderError,
    },
    /// #152 §6.5：第 `attempt` 次重试（1-based；**禁止静默重试**——AC-6 fail-closed）。
    /// `reason` = 末次失败错误体（**结构化**，按生效语言渲染）。
    ///
    /// # 为什么载荷从 `String` 改为 `ProviderError`（Epic #169 T4-C）
    ///
    /// 旧形态存的是 `e.to_string()` —— 流失败那一刻就被铸成中文，呈现层的
    /// `⟳ 第 N 次重试：{reason}` 只能原样透传 ⇒ `lang=en` 时必然半翻译（§23.2）。
    /// 现在载荷是错误体本身，`ProviderError::message(lang)` 是**唯一**取词入口；
    /// 同一份载荷也喂 `report.last_retry_reason`（契约③），两边不再各自铸字串。
    Retrying {
        attempt: u32,
        reason: crate::provider::ProviderError,
    },
    /// #151 顾问调用完成（D7①：journal `advising.finished` 的真源）。
    ///
    /// - `model`：顾问模型名（`provider/model`）。
    /// - `status`：三态（[`crate::agent::advisor::AdvisorStatus`]）。
    /// - `tokens_in`/`tokens_out`：顾问 provider 真值（无真值 ⇒ 0，不造数 AC-9）。
    AdvisingFinished {
        model: String,
        status: crate::agent::advisor::AdvisorStatus,
        tokens_in: u64,
        tokens_out: u64,
    },
    /// **ADR-032**：上下文压缩完成（Run 边界、`run_with_history` 调用前派发）。
    ///
    /// - `est_before`/`est_after`：压缩前/后装配估算（诚实计量）。
    /// - `kept_messages`：保留段消息条数。
    /// - `compact_cost_tokens`：压缩请求自身消耗（不隐藏成本）。
    Compacted {
        est_before: u64,
        est_after: u64,
        kept_messages: usize,
        compact_cost_tokens: u64,
    },
    /// **能力降级提示**（Epic #169 T4 修复的**真缺陷**：`Plan.notices` 此前算完就丢）。
    ///
    /// # 修的是什么
    ///
    /// `plan_request` 从 #77 起就产出「模型不支持推理/工具 ⇒ 本次已降级」两条提示，
    /// 但**生产路径从未消费它们**：`agent/run.rs` 只读 `plan.use_reasoning` /
    /// `plan.use_tools`，`notices` 算完即丢；全仓唯一读点是 `capability.rs` 的单元测试。
    /// 后果：`supportsTools: false` 的模型会**静默变成纯文本对话** —— 用户看到的是
    /// 「模型不调工具」而不是「工具被降级了」，违反 ADR-018「不静默」。
    ///
    /// # 为什么是事件而不是 `String`
    ///
    /// 载荷是结构化的 [`crate::provider::capability::Notice`]（键 + 原样模型名），
    /// 呈现层按**生效语言**渲染（旧形态是预拼中文串，`lang=en` 时必然半翻译）。
    Notices {
        notices: Vec<crate::provider::capability::Notice>,
    },
    /// **B3（#180）**：仅推理截断 ⇒ 思考档位自动降一级后重发（ADR-041 划界：
    /// 降档换参重试 ≠ #179 原样重发）。每次降档必派发（禁止静默降档，ADR-018）；
    /// `from`/`to` = 降档前后 wire 名；`note` = 台账 zh 文本（恒 zh 机器面，§26.4 判例）。
    ThinkingDegraded {
        from: String,
        to: String,
        note: String,
    },
    /// **子代理启动**（ADR-033 D1；TUI 状态区树形呈现的**数据源**）。
    ///
    /// 此前子 Run 的事件被 `execute_delegate_subagent` 的 `child_on_event = |_| {}`
    /// **整条丢弃** ⇒ 父 TUI 只看得见一条 `delegate` 工具的 `ToolStarted/ToolFinished`，
    /// 拿不到子代理的角色、进度、耗时 ⇒ 树形可视化无数据可画。本事件是补齐该缺口的
    /// 第一环：派生**即刻**派发（在子 Run 开跑之前），使状态区能在子任务运行期间
    /// 就显示它。
    ///
    /// * `id`：子会话 id（`--no-session` ⇒ 空串，与 [`crate::agent::delegate::DelegateOutcome::child_session_id`]
    ///   同口径）；呈现层据此关联后续 `SubagentProgress`/`SubagentFinished`。
    /// * `role`：派生的角色名（None = 无角色，继承主 agent 缺省）。
    /// * `goal`：子任务描述首行（呈现层只用首行做单行摘要，避免多行撑爆状态区）。
    /// * `parent_id`：父会话 id（树形层级依据；空串 = 无会话）。
    SubagentStarted {
        id: String,
        role: Option<String>,
        goal: String,
        parent_id: String,
        /// **状态区显示（业主 2B 裁定）**：子代理**实际生效的模型名**。
        ///
        /// 由 runtime 在派发前解析（role 的 `[model] preferred`，无则主会话默认模型），
        /// 呈现层只显示不猜。`None` = 未知/解析失败（照旧显示，不编造）。
        model: Option<String>,
    },
    /// **子代理进度**（ADR-033 D1）：子 Run 内的工具执行转发给父事件流。
    ///
    /// 与 [`RunEvent::SubagentStarted`] 配套：状态区据此显示「子代理当前在干什么」
    /// （而不是只有一个「运行中」的哑行）。`tool` = 子 Run 当前工具名。
    ///
    /// `timeout_secs` = 该工具自带的超时预算（模型给的 `timeout` 参数；`None` =
    /// 未知）。**呈现层据此开宽限窗**——与 runtime 看护线程同一口径：子代理在跑一个
    /// 给了 600s 预算的 bash 时，300s 的「无进展」判据不该把它报成卡住。
    SubagentProgress {
        id: String,
        tool: String,
        timeout_secs: Option<u64>,
    },
    /// **子代理活性心跳**（业主 2026-12）：子 Run 仍在活动（有任意进展事件）时按
    /// 节流窗由执行核定期派发，使呈现层能回答「它还活着吗、最近一次动静是什么时候」。
    ///
    /// 为什么需要它：runtime 侧的无进展判据把**任意** `RunEvent`（轮次开始 / 正文增量 /
    /// 工具始末）都算进展，而呈现层此前只收到 `SubagentProgress`（仅工具开始）⇒
    /// 子代理长时间纯思考/流式输出时，TUI 的 300s 巡检会误报「卡住」。
    /// 心跳让两处口径同源（同一份 `last_activity`）。
    ///
    /// 载荷只有 `id`（状态区节点关联键）；`elapsed`/`tokens` 等统计由呈现层自算。
    SubagentHeartbeat { id: String },
    /// **子代理结束**（ADR-033 D1）：结果交回主模型之前派发。
    ///
    /// * `ok`：子 Run 是否成功（false ⇒ 错误文本已入 tool_result，模型可换方案）。
    /// * `duration_ms`：子 Run 墙钟毫秒（**runtime 测量**，呈现层不猜）。
    SubagentFinished {
        id: String,
        ok: bool,
        duration_ms: u64,
    },
    /// **模型循环检测**（业主 2026-11，Q7A）：同一工具调用已连续重复 N 次。
    ///
    /// 两次载荷（同事件，用 `aborting` 区分）——
    /// - `aborting=false`：已注入提醒（要求模型换策略），任务继续；
    /// - `aborting=true`：模型未理会，本轮已被中止。
    ///
    /// `signature` = 重复的调用签名（工具名 + 参数）；`repeat_count` = 连续重复次数。
    LoopGuard {
        signature: String,
        repeat_count: u32,
        aborting: bool,
    },
    /// **运行级自动续跑**（业主 2026-11，Q6A）：整轮 `StopReason::Error` 后由
    /// [`crate::agent::GuardianLedger`] 决定续跑，这里把这决策告知呈现面
    /// （禁止静默重试：ADR-018）。
    ///
    /// * `attempt`：第几次续跑（1-based，上限 [`crate::agent::MAX_RESTARTS`]）；
    /// * `backoff_secs`：本次续跑前的退避秒数（2/4/8）。
    GuardianRestart {
        attempt: u32,
        backoff_secs: u64,
    },
    /// **「中途叙述即停工」续跑**（业主 2026-11）：模型做过工具调用后输出了一段
    /// 纯文本叙述、却没有交付契约（四节编号报告），主循环判定为「未交付」，
    /// 把叙述入史、注入提醒并续跑——不收尾。
    ///
    /// 与 [`RunEvent::GuardianRestart`] **不同源、不得复用**：后者是整轮以错误
    /// 结束后的运行级续跑（上限 [`crate::agent::MAX_RESTARTS`]、带退避），
    /// 前者是轮内未交付续跑（上限
    /// [`crate::agent::MAX_CONTINUE_WITHOUT_CONTRACT`]、无退避）。共用同一事件
    /// 会让呈现面把「未交付续跑」误报成「错误续跑 n/3（0s 后重试）」。
    ///
    /// * `attempt`：第几次续跑（1-based，上限
    ///   [`crate::agent::MAX_CONTINUE_WITHOUT_CONTRACT`]）；
    /// * `max`：本 run 的续跑上限（与 `attempt` 同源，呈现面不另查常量）。
    ContinueNoContract {
        attempt: u32,
        max: u32,
    },
    /// **S4（longrun-stability）**：看门狗判「本轮卡住」并已取消它。
    ///
    /// 与 [`RunEvent::GuardianRestart`] 配对出现：先告知判死（哪个轴、超了多少秒），
    /// 再由守护账本决定续跑还是暂停——**不静默**（ADR-018）。
    ///
    /// * `axis`：判据轴（[`StallAxis::Idle`] 无进展 / [`StallAxis::Wall`] 墙钟预算）；
    /// * `secs`：该轴上的实际耗时（秒）。
    RunStallDetected { axis: StallAxis, secs: u64 },
    /// **S4（longrun-stability）**：守护账本用尽续跑预算 ⇒ **诚实暂停**等业主。
    ///
    /// 此前 `GuardianDecision::Pause` 分支只是 `return`（事件流里什么都没有）——
    /// 业主看到的是「跑着跑着停了」，不知道是暂停还是挂死。现在如实告知。
    ///
    /// * `attempts`：本轮已用掉的续跑次数（[`crate::agent::MAX_RESTARTS`]）。
    GuardianPaused { attempts: u32 },
    /// **超时预算升级**（业主 2026-12）：同一单元超时后，执行核把下一次的超时预算
    /// 按指数放大（基础 ×2、×4），并把这件事如实告知（禁止静默，ADR-018）。
    ///
    /// 两次载荷（同事件，用 `exhausted` 区分）——
    /// - `exhausted=false`：下一次对该单元的调用会用 `timeout_secs`（`attempt` = 第几次尝试）；
    /// - `exhausted=true`：重试预算已用尽 —— 该单元**不再派发**（`attempt` = 已跑过的次数）。
    ///
    /// `unit` = 单元签名（工具名 + 参数，不含 timeout 字段）；`timeout_secs` = 本次/末次预算。
    TimeoutEscalated {
        unit: String,
        attempt: u32,
        timeout_secs: u64,
        exhausted: bool,
    },
    /// **意图路由判定完成**（#197 T4）：本轮 run 入口判定后派发（每 run 至多一次，
    /// AC-5 不重判）。**进程内呈现事件**（与 `SubagentStarted` 同组——不上 wire，
    /// RPC 消费方看 journal `intent-route` 行）。
    ///
    /// * `routed`：是否命中便宜模型（false = 回落主力，含未配置以外的所有 fail-open 臂）。
    /// * `from`/`to`：主力/实际生效模型名（`provider/model`；未命中时 from == to）。
    /// * `status`：判定三态（`Classified`/`Unclear`/`Unavailable`——与 #176 同款语义）。
    /// * `confidence`：choice 置信度（无真值 ⇒ 0.0，不造数——AC-9 口径）。
    IntentRouted {
        routed: bool,
        from: String,
        to: String,
        status: crate::agent::classifier::ClassifyStatus,
        confidence: f64,
    },
    /// **意图路由装配失败（S3 fail-open）**：decision-model D3——装配期错误
    /// （决策模型缺/role 未标/low 指错/凭据缺失）不再中止会话，改为一次性
    /// warning 事件后禁用路由、主力模型照跑。`reason` = 装配错误原文（不含
    /// 凭据——错误面永不回显 key，R13）。
    IntentRoutedDisabled { reason: String },
    /// **#211 A3 审批辅助建议（旁路，建议 ≠ 决策）**：`ask` 档提问产生时，决策模型
    /// 在**独立请求**中给出 allow/escalate 建议（不阻塞提问、不改裁决）。UI 仅渲染
    /// 瞬时提示行；`advice` 已按 fail-closed 映射（不可用/不达标 ⇒ escalate）。
    ApprovalAdvised {
        /// `allow` / `escalate`。
        advice: String,
        /// 操作类型标签（`bash`/`fs_write`/`fs_read`/`net`）。
        kind: String,
        /// 操作文本（命令/URL/路径——与提问文本一致）。
        text: String,
        /// Noul 风险门概率（不可用 ⇒ 0.0）。
        prob: f64,
        /// 会话内同操作已被人批准的次数（0 = 首次；A6 重复识别）。
        prior_approvals: u32,
        /// choice 置信度（观测面；journal `approval-assist` 行的判定证据）。
        choice_prob: f64,
        /// escalate 原因（allow ⇒ 空串；journal 判定证据，不含凭据）。
        reason: String,
        /// `decision.showInTui`——只控 TUI 瞬时行；journal 留痕不受此控。
        show_in_tui: bool,
    },
    /// **单元退回五元组**（#207 M3）：delegate 结算失败时派发（每失败单元一条）。
    ///
    /// journal 留痕面（AC-3/AC-5 的机械断言载体：S 层「退回单元而非整批」从
    /// journal 的 `DelegateVerdict` 行序列可判定）。UNIT id 由父侧分配
    /// （probe id / probe_ids），verdict/scope 为稳定 snake_case 串。
    DelegateVerdict {
        /// 失败单元 id（`sub-N` / `sub-N-M`）。
        unit: String,
        /// 裁决（`fail` / `blocked`；成功单元不派发本事件）。
        verdict: String,
        /// 受影响范围（`this-unit-only` 默认；`whole-plan` 须附传染路径）。
        scope: String,
        /// 第几次失败（1 起）。
        attempt: u8,
    },
    /// **学习边约束事件**（#208 M4）：蒸馏入库 / 违反衰减 / 淘汰时派发。
    ///
    /// journal 留痕面（AC-2/AC-5 机械断言载体）：`/logs` 从本事件序列可判定
    /// 约束的完整生命周期（learned → missed×K → expired）。
    ConstraintLifecycle {
        /// 约束稳定 id（`lc-<hash>`）。
        id: String,
        /// 生命周期动作（`learned` / `reinforced` / `missed` / `expired`）。
        action: String,
        /// 丢弃原因（仅学习失败时非空；`unstructured-source` 等）。
        discard_reason: String,
    },
    /// **S9（安全 L4 / AC5）**：安全事件（五类 + 注入豁免）——**当场可见 + 落 journal**。
    ///
    /// # 为什么是一个事件而不是五个
    ///
    /// 五类安全事件的**字段集完全相同**（类 / 对象 / 裁决 / 原因 / 可选哈希）。若每类各造
    /// 一个变体，就会出现五份各自「正确」但接缝处对不齐的字段（AGENTS.md §7 那条判例）。
    /// 统一成一个变体 + [`SecurityClass`] 判别，消费方（journal sink / TUI / 交付契约）
    /// 只需一处扩展。
    ///
    /// # 载荷纪律（承 #169 T4-C「存结构不存渲染句」）
    ///
    /// * **无自由文本**：`reason` 是机器可读键（如 `sensitive-path` / `canary` /
    ///   `model-mismatch`），不是渲染好的句子——渲染留给呈现层按生效语言做；
    /// * `subject` ≤200 字节（`subject` 可能是命令串 / URL / 路径，**截断而非全文**）；
    /// * 凭据形态 / 哨兵**只留 SHA-256**（`hash`），绝不回显原文（ADR-095 F10 口径）。
    ///
    /// # 不上 wire（同 `RunStallDetected` 判例）
    ///
    /// 进程内呈现 + journal 留痕；终局的 `RunOutcome::Failed` 已随
    /// `RunStateChanged.detail` 上 wire，无需再扩 RPC 契约面。
    SecurityEvent {
        /// 事件类别。
        class: SecurityClass,
        /// 对象标识（命令串 / URL / 路径 / 模型名；已截断 ≤200B）。
        subject: String,
        /// 裁决。
        decision: SecurityDecision,
        /// 机器可读原因键（**不是渲染句**）。
        reason: String,
        /// 可选：凭据形态 / 哨兵 / 对象的 SHA-256（**只留哈希，不回显原文**）。
        hash: Option<String>,
    },
    /// **#232 M4**：产物被登记（`fs_write` / `fs_edit` 成功写到 workspace 内的文件）。
    ///
    /// # 谁判定「这是产物」
    ///
    /// **单一真源 = `AgentLoop::record_artifact`**（`core/src/agent/run.rs`）：
    /// `name ∈ {fs_write, fs_edit}` 且 `args.path` 经沙箱解析为 workspace 内路径。
    /// 本事件只是把该判定的**结果**告诉呈现层/协议层（含 `path` 与 `bytes`）。
    ///
    /// # 载荷纪律
    ///
    /// * `path`：**workspace 相对路径**（不是绝对 — 便于跨机/脱敏）；
    /// * `bytes`：文件字节数（登记时）；`0` = 未取到（不造数）。
    ///
    /// # wire
    ///
    /// 上 wire（`ArtifactCreated`，proto 早已定义 —— 本轮终于**有生产者**）；
    /// `RpcProjector::project` 有对应臂。
    ArtifactCreated {
        /// workspace 相对路径。
        path: String,
        /// 字节数（0 = 未取到）。
        bytes: u64,
    },
}

/// `security.event` 的 `subject` 硬上限（AC5：`subject` ≤200 字节）。
///
/// 取 200 的理由：够放一条命令串或 URL 的诊断前段，又不至于把整条含密文的命令写进
/// journal（journal 是持久层，写进去就删不掉）。
pub const SECURITY_SUBJECT_LIMIT_BYTES: usize = 200;

/// 把 `security.event` 的 `subject` 截断到 [`SECURITY_SUBJECT_LIMIT_BYTES`]（UTF-8 安全）。
///
/// **不追加截断标记**：本字段是机器面标识（不是给人读的正文），追加标记会污染标识；
/// 原长由 `hash`（对**原始** subject 的哈希）侧证。未超限 ⇒ 原样返回。
#[must_use]
pub fn truncate_security_subject(text: &str) -> String {
    if text.len() <= SECURITY_SUBJECT_LIMIT_BYTES {
        return text.to_string();
    }
    let mut end = SECURITY_SUBJECT_LIMIT_BYTES;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

/// **S9（安全 L4 / AC5）**：一条安全事件的结构载荷（[`RunEvent::SecurityEvent`] 的原料）。
///
/// 为什么单独成类型而不是在每个产生点直接构造事件：产生点在**工具层**（闸门 / net / 注入），
/// 而事件只能由 **Run 循环**派发（`on_event` 在循环手里）。所以工具层先把它交给台账，
/// 循环在每次工具调用后取走并派发——**同一事实只有一个构造点**（AGENTS.md §7）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecurityRecord {
    /// 事件类别。
    pub class: SecurityClass,
    /// 对象标识（已按 [`SECURITY_SUBJECT_LIMIT_BYTES`] 截断）。
    pub subject: String,
    /// 裁决。
    pub decision: SecurityDecision,
    /// 机器可读原因键（**不是渲染句**）。
    pub reason: String,
    /// 可选：凭据形态 / 哨兵 / 对象的 SHA-256（**只留哈希，不回显原文**）。
    pub hash: Option<String>,
}

impl SecurityRecord {
    /// 构造一条记录（**唯一构造点**：`subject` 在这里统一截断，避免各产生点各截一份）。
    #[must_use]
    pub fn new(
        class: SecurityClass,
        subject: impl AsRef<str>,
        decision: SecurityDecision,
        reason: impl Into<String>,
        hash: Option<String>,
    ) -> Self {
        Self {
            class,
            subject: truncate_security_subject(subject.as_ref()),
            decision,
            reason: reason.into(),
            hash,
        }
    }

    /// 转成 Run 事件（派发面唯一入口）。
    #[must_use]
    pub fn into_event(self) -> RunEvent {
        RunEvent::SecurityEvent {
            class: self.class,
            subject: self.subject,
            decision: self.decision,
            reason: self.reason,
            hash: self.hash,
        }
    }
}

/// **S9（安全 L4）**：工具层的安全事件收集器（`Mutex` 版；由 Run 循环持一份、工具层推入）。
///
/// 为什么需要它：事件只能由 **Run 循环**派发（`on_event` 在循环手里），但「注入豁免」这个
/// 事实是在**工具出口**（`finalize_tool_output`）产生的。所以出口把它推进这里，循环在
/// 每次工具调用后取走并派发——**同一事实只有一个构造点**（AGENTS.md §7）。
#[derive(Debug, Default)]
pub struct SecuritySink {
    items: std::sync::Mutex<Vec<SecurityRecord>>,
}

impl SecuritySink {
    /// 空收集器。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 推入一条（锁中毒不抛——留痕缺失不该让工具调用失败）。
    pub fn push(&self, rec: SecurityRecord) {
        if let Ok(mut v) = self.items.lock() {
            v.push(rec);
        }
    }

    /// 取走全部（顺序即发生顺序）。
    #[must_use]
    pub fn take(&self) -> Vec<SecurityRecord> {
        self.items
            .lock()
            .map(|mut v| std::mem::take(&mut *v))
            .unwrap_or_default()
    }
}

/// 工具结果正文在**事件面**的硬上限（Epic #136 TUI-1）：1 MiB。
///
/// * 取值理由：pi 的结果预览只需几十行，但**展开**要能看全量；1 MiB ≈ 万行级，
///   已覆盖真实工具输出，同时避免单事件 + 无界事件通道造成内存尖峰。
/// * **一行可改**：改此常量即改全局口径（渲染层不重复设限）。
pub const TOOL_EVENT_TEXT_LIMIT_BYTES: usize = 1024 * 1024;

/// 按 [`TOOL_EVENT_TEXT_LIMIT_BYTES`] 截断工具文本（**UTF-8 边界安全**，不劈字）。
///
/// 超限 ⇒ 追加显式标记（含原文字节数与上限）——**不静默丢**（ADR-018 教训：静默降级最难查）。
/// 未超限 ⇒ 原样返回（逐字节不变）。
#[must_use]
pub fn truncate_tool_text(text: &str) -> String {
    if text.len() <= TOOL_EVENT_TEXT_LIMIT_BYTES {
        return text.to_string();
    }
    let mut end = TOOL_EVENT_TEXT_LIMIT_BYTES;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    crate::i18n::Key::AgEventTruncated.render(
        crate::i18n::Lang::Zh,
        &[
            &text[..end],
            &text.len().to_string(),
            &TOOL_EVENT_TEXT_LIMIT_BYTES.to_string(),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 事件可比较/克隆（测试断言与回调分发用）。
    #[test]
    fn events_are_comparable() {
        let e = RunEvent::ToolStarted {
            name: "fs_read".into(),
            args: serde_json::json!({"path": "a.md"}),
        };
        assert_eq!(e.clone(), e);
        assert_ne!(RunOutcome::Succeeded, RunOutcome::Cancelled);
        assert_ne!(
            RunEvent::Finished(RunOutcome::Succeeded),
            RunEvent::Finished(RunOutcome::Cancelled)
        );
    }

    /// #136 TUI-1：未超限 ⇒ **逐字节原样**（含空串）。
    #[test]
    fn tui1_truncate_passthrough_below_limit() {
        assert_eq!(truncate_tool_text(""), "");
        assert_eq!(truncate_tool_text("a.md\nb.md"), "a.md\nb.md");
        let at_limit = "x".repeat(TOOL_EVENT_TEXT_LIMIT_BYTES);
        assert_eq!(truncate_tool_text(&at_limit), at_limit, "恰在上限 ⇒ 不截断");
    }

    /// #136 TUI-1：超限 ⇒ 截断 + **显式标记**（不静默丢）；**UTF-8 边界安全**（CJK 不劈字）。
    #[test]
    fn tui1_truncate_is_marked_and_char_safe() {
        // 全 CJK（3 字节/字）：上限不是 3 的倍数 ⇒ 必须回退到边界。
        let text = "文".repeat(TOOL_EVENT_TEXT_LIMIT_BYTES);
        let out = truncate_tool_text(&text);
        assert!(out.starts_with('文'));
        assert!(
            out.contains(&format!("原文 {} 字节", text.len())),
            "截断必须带原文大小标记：{}",
            &out[out.len() - 60..]
        );
        let head = out.split('\n').next().expect("首行");
        assert!(
            head.len() <= TOOL_EVENT_TEXT_LIMIT_BYTES,
            "截断后正文不得超过上限：{}",
            head.len()
        );
        assert!(head.is_char_boundary(head.len()), "截断点必须是字符边界");
    }
}
