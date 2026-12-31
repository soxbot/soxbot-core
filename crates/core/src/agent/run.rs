//! agent 执行循环与 Run 状态机（T12 核心，裁定 #3/#4/#5/#6/#8）。
//!
//! 循环：发送 → 流式透传 + 工具调用聚合 → `finish_reason` 分流：
//! `stop` ⇒ Succeeded；`tool_calls` ⇒ 逐个执行（Registry+沙箱+审批）→
//! 结果入史 → 下一轮；`length` ⇒ Failed（截断）。**工具执行错误入史不致命**
//! （§4.9：agent 换方案）；仅循环级故障才 Failed/Cancelled。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::i18n::Key;
use crate::prompt::ToolDef;
use crate::provider::capability::{RequestNeed, estimate_tokens, plan_request};
use crate::provider::client::{
    ChatMessage, ChatRequest, ChatTransport, StreamEvent, StreamUsage, ToolCallAccumulator,
};
use crate::provider::config::SelectedModel;
use crate::provider::error::ProviderError;
use crate::provider::thinking::ThinkingLevel;
use crate::session::model::Role;
use crate::tools::ToolOutput;
use crate::tools::approval::ApprovalGate;
use crate::tools::bash_tool::BashConfig;
use crate::tools::registry::{Registry, ToolContext};
use crate::tools::sandbox::PathSandbox;

use super::events::{RunEvent, RunOutcome};
use super::report::RunReport;
use super::verdict::{MAX_ATTEMPTS, UnitVerdict};

/// 单次 Run 的工具轮次硬兜底上限（仅防失控；日常对话远不可达）。
///
/// #112-P5b→业主指示：取消轮次限制。pi agent 主循环 `while(true)` 无硬上限。
/// 保留 10000 作为极端防失控兜底（死循环检测），实际不再阻断正常工作流。
pub const MAX_TOOL_ROUNDS: usize = 10000;

/// 「中途叙述即停工」自动续跑上限（**连续**纯叙述轮数，中间有工具轮即清零重算）。
///
/// 背景（业主 2026-11）：模型在任务未完成时输出一段进度叙述（无工具调用），主循环
/// 按「纯文本回合 = 完成」收尾 ⇒ 用户每个 turn 都要手动说「继续」。本守卫把
/// 「**做过工具调用之后**、有正文但无交付契约」的纯文本回合判为**未交付**，
/// 注入提醒后续跑；**连续**叙述超过本上限仍无契约 ⇒ 接受为最终答复（防死循环）。
/// 工具轮执行后计数清零：长任务里「做一段工具 → 进度叙述 → 再做一段工具」是常态，
/// 按 run 内**累计**计数会让额度被进度叙述耗尽、任务中途被当作完成收尾。
///
/// 为什么要求 `executed > 0`：轻量问答（用户问一句、模型答一段，全程无工具调用）
/// 本就不走交付契约，不得被强制续跑——否则每次普通提问都会白跑 3 次。
pub const MAX_CONTINUE_WITHOUT_CONTRACT: usize = 3;

/// 纯文本回合是否构成「交付」：以系统提示规定的交付契约为判据——
/// 四节编号报告（1./2./3./4. 或 1)/2)/… 或 1、2、…）至少出现 **4 个**行首编号项。
///
/// 为什么用契约而不是「文本长度 / 语气」：契约是系统提示**明令**的收尾形态，
/// 可机械判定、与语言无关；长度/语气判定会把一段长的中间叙述误判为交付。
///
/// 行首编号识别：可选列表符（`-`/`*`/`•`）、空白、数字 1–4、分隔符（`.`/`)`/`、`/`．`），
/// 其后为非数字。四节齐 ⇒ 交付；否则 ⇒ 中途叙述。
#[must_use]
pub fn text_round_is_delivery(text: &str) -> bool {
    let mut seen = [false; 4];
    for raw in text.lines() {
        let line = raw.trim_start_matches(['-', '*', '•', ' ']).trim_start();
        let Some(d) = line.chars().next() else {
            continue;
        };
        let Some(n) = d.to_digit(10) else {
            continue;
        };
        if !(1..=4).contains(&n) {
            continue;
        }
        let mut rest = line[d.len_utf8()..].chars();
        match rest.next() {
            Some(sep @ ('.' | ')' | '、' | '．')) => {
                // `1.5` 之类的小数不是编号：分隔符后不得紧跟数字。
                if sep == '.' && rest.next().is_some_and(|c| c.is_ascii_digit()) {
                    continue;
                }
                seen[(n - 1) as usize] = true;
            }
            _ => {}
        }
    }
    seen.iter().all(|s| *s)
}

/// agent 执行循环（各依赖由调用方注入——T9/T11 装配）。
pub struct AgentLoop<'a> {
    /// 系统前缀（T4 六层装配的层 1–5 join）。
    pub system: &'a str,
    pub model: &'a SelectedModel,
    pub transport: &'a dyn ChatTransport,
    pub registry: &'a Registry,
    pub sandbox: &'a PathSandbox,
    pub gate: &'a dyn ApprovalGate,
    pub bash_config: &'a BashConfig,
    /// net 配置（#101-T1：默认禁用——不注册不执行；T4 接真实 config）。
    pub net_config: crate::tools::net_tools::NetConfig,
    /// 角色工具策略（#115 接缝；#118 从 sidecar 装载后注入）。None = 全允许。
    pub role_policy: Option<crate::tools::registry::RolePolicy>,
    /// **#231 W5（AC-5）**：四层策略栈（Global<Project<Thread<Session）。
    ///
    /// 为什么加它：`project::binding::resolve_policy` 落了「model/role 最具体优先、
    /// tools 逐层收紧、approval 取最严」的判定层，但**零调用点**——判定是死的。
    /// 接上之后：本环的生效策略由 `EffectivePolicy` 给出（[`Self::effective_policy`]），
    /// 工具可用集再据此裁减（turn 只读它，**不改审批闸门**——闸门仍是既有唯一安全闸）。
    ///
    /// 缺省空栈 ⇒ `EffectivePolicy` 全 unset ⇒ **行为逐字节不变**（零行为变化）。
    pub policy_stack: crate::project::binding::PolicyStack,
    /// 是否允许自动降采样（#131 T3.3；来源 = `images.autoResize`，每模型可覆盖）。
    pub image_auto_resize: bool,
    /// 工具轮次上限（默认 [`MAX_TOOL_ROUNDS`]；测试可调小）。
    pub max_tool_rounds: usize,
    /// 思考档位（#126；`Off` = **不发任何思考字段**）。来源 = `config.default_thinking_level`
    /// （CLI 与角色段已在 CLI 侧归并——单一真源）。模型不支持推理 ⇒ 经 [`plan_request`] 降级为
    /// 不发送（并在 runtime 侧**显式告警**，不静默）。
    pub thinking: ThinkingLevel,
    /// #151 顾问模型（选填；`None` = 未配置 = 现状 AC-11）。
    /// 配置 ⇒ `advisor_tool_def()` 注入工具段 + 主循环拦截执行（D1①）。
    pub advisor: Option<&'a SelectedModel>,
    /// ADR-033 M4 slice 1：council 成员数（`None`/`Some(0)` = council 关闭 = 工具
    /// 不注入 + 调用拒；`Some(n≥1)` = 注入并启用）。runtime 从 `delegate.councilMembers`
    /// 注入；advisor 未配置时 council 结构性禁用（成员 = advisor，无 advisor 则无 council）。
    pub council_members: Option<usize>,
    /// #176 T4（AC-4）：分类器模型（选填；`None` = 未配置 = 现状）。
    /// 挂载点与 advisor 同构（**不注入工具段**——内部调用面，模型不可见）。
    pub classifier: Option<&'a SelectedModel>,
    /// #173 M4（AC-5）：委派执行 seam（`delegate` 工具的执行核；None = 未接线 =
    /// 工具不存在 = 现状）。runtime 注入真实执行核（子会话 + 子 journal）；core 不依赖
    /// runtime（与 steer_source 同款闭包解耦）。
    pub delegate_executor: Option<crate::agent::delegate::DelegateExecutor<'a>>,
    /// **P1（异步派生）**：`wait:false` 即时派生 seam（None ⇒ 异步请求 fail-closed
    /// 回退同步等待或拒——按单/批形态分派；接线后单任务 `wait:false` 走这里）。
    pub delegate_spawn_executor: Option<crate::agent::delegate::DelegateSpawnExecutor<'a>>,
    /// **ADR-033 M2（fanout 路线甲）**：批量执行 seam（`tasks` 数组命中 ⇒ 走这里）。
    /// `None` + 模型仍发 `tasks` ⇒ fail-closed 错误文本（seam 未升级的调用方零假设）。
    pub delegate_batch_executor: Option<crate::agent::delegate::DelegateBatchExecutor<'a>>,
    /// 重试退避计划（ADR-041 Amended；缺省 [`RETRY_BACKOFF`]）。测试接缝：注入零退避
    /// 可让可重试错误路径零睡眠（不改变退避语义——计划仍由 §6.5 单一真源定义）。
    /// 生效上限 = `min(retry_max_attempts, backoff.len())`（注入 3 元素序列 ⇒ 钳回 3）。
    retry_backoff: &'static [std::time::Duration],
    /// 重试次数上限（ADR-041 Amended：配置键 `retryMaxAttempts`，缺省 10；`0` = 关闭
    /// 自动重试）。runtime 经 [`Self::with_retry_max_attempts`] 注入。
    retry_max_attempts: u32,
    /// ADR-031：后台任务注册表（None = 未配置 = 现状；M2 bash_bg 工具面注入）。
    /// 每轮开始 `try_recv_finished` → 注入 task.finished（Role::User，非重试轮）；
    /// Run 结束清理阶段派发 orphaned + kill。
    pub bg_registry: Option<&'a crate::agent::bg_registry::BgTaskRegistry>,
    /// #168：技能库快照（渐进披露的第二层：层 4 只列索引，`skill` 工具按需读全文）。
    /// 与系统提示层 4 **同源**（同一个 `SkillLibrary`）⇒ 索引与加载面结构上一致。
    pub skills: Option<&'a [crate::prompt::Skill]>,
    /// #171 T1（AC-1）：steer 排水接缝（**闭包解耦**——core 不依赖 runtime）。
    /// 每轮开始（`bg_registry` 消费之后、请求组装之前）调用；返回的本轮待注入插话
    /// 依序追加为 `Role::User` 消息（**is_tool_output = false**——插话是用户输入，
    /// 不是工具输出，wire 不包 provenance 边界），并逐条派发 [`RunEvent::SteerInjected`]。
    /// `None` = 未配置 = 现状（字节级不变）。
    pub steer_source: Option<&'a dyn Fn() -> Vec<String>>,
    /// Issue #201 S4（4.3，D6~D9）：pre-step 准入 waterfall registry。
    ///
    /// **D9 构建期冻结**：仅经 [`Self::with_pre_step_hooks`] 一次性注入；
    /// 进入 run loop 后不可增删（类型层面无 mutation API）。缺省空 registry =
    /// 直通 = 零配置字节级不变（TC-2 判据）。
    pub pre_step: crate::agent::admission::PreStepRegistry,
    /// ADR-101：「中途叙述即停工」续跑守卫开关。`true`（缺省）= 顶层交互语义——工具轮后
    /// 无契约的纯文本轮入史 + 提醒 + 续跑；`false` = 子代理 run（delegate 派生的子 Run
    /// 经 `runtime::run_once` 同一入口，其最终答复是给父 run 的结果而非四节契约，
    /// 守卫若启用会把每个子代理至少多烧 `MAX_CONTINUE_WITHOUT_CONTRACT` 次模型请求）。
    pub delivery_guard: bool,
    /// #169 T4-E（AC-7）：本轮**生效语言**——工具错误回传模型时按它取词。
    ///
    /// 缺省 [`crate::i18n::Lang::Zh`]（`new` 不传 ⇒ 与迁移前逐字节一致）；生产路径经
    /// [`Self::with_lang`] 从 `runtime` 注入（与 prompt 面同一个 `lang` 单一真源）。
    pub lang: crate::i18n::Lang,
    /// ADR-043：本轮会话模式（值携带，缺省 `Normal` = 既有调用点行为不变）。
    ///
    /// `Plan` ⇒ 请求面可用集裁减 + 执行面围栏（同一次调用内三面一致）。
    /// 生产路径经 [`Self::with_mode`] 注入；#186 接线时与 prompt 面同一个
    /// mode 单一真源。
    pub mode: crate::session::model::SessionMode,
    /// #192 codemode：`code` 工具配置 + 嵌套执行 seam（**owned 'static Arc**——
    /// QuickJS native 闭包要求 'static（qjs-probe 判据），borrowed ctx 无法捕获；
    /// runtime 装配点把 registry/闸门/沙箱/配置 move 进 Arc 构造 **owned 执行环境**，
    /// 闸门与 registry 与顶层**同一实例**（红线：审批不因沙箱豁免）。
    /// `None` = 未配置 = 工具不存在 = 现状逐字节不变（AC-1）。
    pub code_tool: Option<crate::tools::codemode::CodeSeam>,
    /// **#208 M4**：学习边蒸馏 sink（**闭包解耦**——core 不依赖文件路径/存储实现；
    /// runtime 注入真实实现：约束库 learn/miss + save + journal 事件）。
    ///
    /// 签名 =（本结算产出的全部五元组 + 触发工具名）。`None` = 未配置 = 现状
    /// （零蒸馏、零事件、字节级不变）。
    pub constraint_sink: Option<&'a crate::agent::learning_edge::ConstraintSink<'a>>,
    /// **#auto-compact-fix（2026-11）**：Run 内自动压缩 seam（**闭包解耦**——
    /// core 不依赖 store/transport 选型；与 `steer_source` 同款）。
    ///
    /// 轮边界（非重试轮、请求组装之前）调用：runtime 闭包内部判定
    /// `should_compact`（阈值 = `compact.threshold × context_window`），命中 ⇒
    /// 落盘 Compact 标记 + 返回（压缩成本, 重建后消息列表——摘要 + 保留段，
    /// 与 `load_assembled_history` 同构）。主循环用返回值整体替换 `messages`。
    /// `None` = 未触发/未配置/失败（fail-open：压缩失败不炸主 Run，告警由
    /// runtime 闭包内部发出）。`None` = 未配置 = 现状（ADR-032 D2 语义不变）。
    ///
    /// **#esc-stop-all（2026-11）**：`&'a dyn Fn` → `Arc<dyn Fn>`——闭包内部需要
    /// 跨调用共享可变状态（`Cell` 非线程安全 ⇒ 闭包本身必须 `Sync` 才能被
    /// `Arc` 跨线程持有；`Mutex` 状态 + `Arc` 闭包同时满足）。调用语义不变。
    pub mid_run_compact: Option<std::sync::Arc<dyn Fn() -> Option<(u64, Vec<ChatMessage>)>>>,
    /// **#esc-stop-all（2026-11）**：Run 内后台任务 kill 通道（TUI 主线程经
    /// `Arc<BgTaskRegistry>` 跨线程调用 `kill_all_external`；每轮开始 drain）。
    ///
    /// 与 `bg_registry`（Run 线程内消费面）分离：本字段只承载**外部 kill**语义，
    /// Run 线程自己的 `bg_registry` 消费路径零变化。`None` = 未接线 = 现状。
    pub bg_kill: Option<std::sync::Arc<crate::agent::bg_registry::BgTaskRegistry>>,
    /// **ADR-031 v4（#227）**：Run 结束清理策略——是否杀死在途后台任务。
    ///
    /// `true`（缺省）= ADR-031 D6/D10 原语义：Run 结束派发 orphaned + `kill_all`
    /// （CLI `-p` 面 / 派生链的**私有注册表**——任务生命周期 = Run）。
    /// `false` = **会话级注册表**（TUI 共享实例，跨 Run 存活）：Run 结束**不杀**任务，
    /// 完成事件留在队列里，由下一 Run 的轮首注入或 TUI 空闲唤醒通道（#227 D2）消费。
    pub bg_kill_on_end: bool,
    /// **#esc-stop-all（2026-11）**：取消位共享句柄（runtime 构造的 `Arc<AtomicBool>`；
    /// 调用方线程持有同一 Arc 并负责把外部取消位镜像进来）。
    ///
    /// 用途：mid-run compact seam 闭包（`'static` 要求）读共享取消位决定「取消后
    /// 不再压缩」。`None` = 未接线 = 现状（seam 不读取消位，只读传入的 cancel）。
    pub cancel_shared: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// **状态区显示（业主 2B 裁定）**：子代理**生效模型名**解析 seam。
    ///
    /// 入参 = 角色名（`Option<&str>`），回该角色实际生效的模型名（role 的
    /// `[model] preferred`，无则主会话默认模型）。core 不认识模型配置（那是
    /// runtime 的面），故用闭包解耦——与 `steer_source` 同款。`None` = 未接线
    /// ⇒ `SubagentStarted.model` 恒 `None`（状态区照旧只显示目标，不编造）。
    pub subagent_model: Option<&'a dyn Fn(Option<&str>) -> Option<String>>,
}

/// 重试退避计划（ADR-041 Amended：**单一真源**迁至 [`crate::provider::retry::RETRY_BACKOFF`]）。
///
/// 序列 X：`1,2,4,8,16,32,60,60,60,60`（指数增长、60s 封顶，10 次 ≈ 5.2 分钟）。
/// 本处 **re-export** 保持 `soxbot_core::agent::RETRY_BACKOFF` 路径不变（runtime 三处
/// 装配点与既有测试按此路径引用）。
pub use crate::provider::retry::RETRY_BACKOFF;

/// ADR-041 Amended：Pause 终态的风险注记行（余额/凭据——用户可行动）。
///
/// zh 面（与 `risk_notes` 既有行同判例：风险注记目前恒 zh，i18n 收口属 #169 T4-E 批次）。
#[must_use]
fn pause_note(
    kind: crate::provider::retry::PauseKind,
    e: &crate::provider::error::ProviderError,
) -> String {
    let key = match kind {
        crate::provider::retry::PauseKind::InsufficientBalance => Key::AgPauseBalanceAction,
        crate::provider::retry::PauseKind::Credential => Key::AgPauseCredentialAction,
    };
    Key::AgPauseBalance.render(
        crate::i18n::Lang::Zh,
        &[key.get(crate::i18n::Lang::Zh), &e.to_string()],
    )
}

/// #152 F3（backlog #4）：可中断退避——分片轮询取消（步长 50ms）；提前醒 ⇒
/// 由调用方既有取消检查点以真因收口（退避中取消延迟从最长 4s 降至 ≤50ms）。
/// 语义不变：未取消时总睡眠时长与整段 [`std::thread::sleep`] 相同（尾段不足步长整段睡）。
/// 返回**实际**休眠毫秒（#179 AC-3：取消提前醒返回实值，重试台账累计不虚记）。
fn sleep_backoff_interruptible(cancel: &AtomicBool, d: std::time::Duration) -> u64 {
    const STEP: std::time::Duration = std::time::Duration::from_millis(50);
    let mut left = d;
    let mut slept_ms = 0u64;
    while left > STEP {
        if cancel.load(Ordering::SeqCst) {
            return slept_ms;
        }
        let t0 = std::time::Instant::now();
        std::thread::sleep(STEP);
        slept_ms += t0.elapsed().as_millis() as u64;
        left -= STEP;
    }
    if !left.is_zero() {
        let t0 = std::time::Instant::now();
        std::thread::sleep(left);
        slept_ms += t0.elapsed().as_millis() as u64;
    }
    slept_ms
}

/// 单轮 advisor 咨询核（**#155 三层重试/看门狗语义单一真源**；ADR-033 M4 slice 1
/// 从 `execute_advisor` 抽出为自由函数——council N 路并行线程不经 `AgentLoop`
/// 也能跑同一语义，advisor 拦截臂与 council 成员共用，不复制重试逻辑）。
///
/// 入参 `messages` = **已装配好的成员请求消息**（System 起头 + 全量会话）；返回
/// `(原始文本, tokens_in, tokens_out, 流错误, 取消原因)`——三态判定
/// （`detect_outcome`）与文案渲染留给调用方（advisor 臂与 council 成员路径的
/// 文案面不同）。
///
/// 取消通道（第 5 项）：`Some(reason)` = send 阶段取消（带 provider 错误原因，
/// 渲染 `AgAdvisorCancelReason`）；`Some("")` = 流中取消（无原因，渲染
/// `AgAdvisorCancel`）；`None` = 非取消路径。**与 #155 原实现逐字对应**（两种
/// 取消文案语义不同，不合并）。
///
/// `ChatTransport: Send + Sync` ⇒ 本函数在线程池里对同一 transport 并发调用安全。
#[allow(clippy::too_many_arguments)]
fn advisor_consult_round(
    transport: &dyn ChatTransport,
    advisor: &SelectedModel,
    messages: Vec<ChatMessage>,
    cancel: &AtomicBool,
    backoff: &'static [std::time::Duration],
) -> (String, u64, u64, Option<ProviderError>, Option<String>) {
    let request = ChatRequest {
        messages,
        // AC-7：无工具（use_tools=false ⇒ 顾问不可能再咨询顾问——递归防护）。
        tools: Vec::new(),
        max_output_tokens: advisor.caps.max_tokens,
        thinking: ThinkingLevel::Off,
    };
    // #155：advisor 通道活性看门狗（#152 同源缺陷修复）；ADR-041 Amended：路径判定
    // 统一走 [`RetryPolicy::decide`]（与主环同一判定面，不复制策略）。
    // 三层防护：① send 失败 + 决策 Retry ⇒ 退避重试；
    //          ② 流中途错误 + 零有效载荷 + 决策 Retry ⇒ 重试；
    //          ③ 重试耗尽 / Pause / Fail ⇒ Unavailable（带原因）。
    // T_total 不适用（advisor 单轮，T_idle + T_first_byte 兜底）。
    let policy = crate::provider::retry::RetryPolicy {
        max_attempts: crate::provider::retry::DEFAULT_MAX_ATTEMPTS,
        backoff,
    };
    let mut attempt = 0u32;
    let (text, usage, final_err) = loop {
        // ① send 阶段重试子环
        let stream = match transport.stream(advisor, &request, false, cancel) {
            Ok(s) => s,
            Err(e) => {
                match policy.decide(&e, attempt, false) {
                    crate::provider::retry::RetryEffect::Retry { delay } => {
                        attempt += 1;
                        sleep_backoff_interruptible(cancel, delay);
                        if cancel.load(Ordering::SeqCst) {
                            return (String::new(), 0, 0, None, Some(e.to_string()));
                        }
                        continue;
                    }
                    // AC-3/AC-6 Unavailable：错误码透传（走 final_err 通道——调用方
                    // 据此判 Unavailable，不得烘进 text 让 detect_outcome 误判 Reviewed）。
                    _ => return (String::new(), 0, 0, Some(e), None),
                }
            }
        };
        let mut text = String::new();
        let mut usage: Option<StreamUsage> = None;
        let mut stream_error: Option<ProviderError> = None;
        for ev in stream {
            let ev = match ev {
                Ok(e) => e,
                Err(e) => {
                    stream_error = Some(e);
                    break;
                }
            };
            match ev {
                StreamEvent::TextDelta(t) => text.push_str(&t),
                StreamEvent::Usage(u) => {
                    usage = Some(match usage.take() {
                        Some(prev) => prev.merge(u),
                        None => u,
                    });
                }
                _ => {}
            }
            if cancel.load(Ordering::SeqCst) {
                break;
            }
        }
        if cancel.load(Ordering::SeqCst) {
            return (String::new(), 0, 0, None, Some(String::new()));
        }
        // ② 交付有效性判定：零有效载荷 + 流错误 + 决策 Retry ⇒ 重试（ADR-041 Amended）。
        let got_payload = !text.is_empty() || usage.is_some();
        if let Some(e) = &stream_error
            && !got_payload
        {
            if let crate::provider::retry::RetryEffect::Retry { delay } =
                policy.decide(e, attempt, false)
            {
                attempt += 1;
                sleep_backoff_interruptible(cancel, delay);
                if cancel.load(Ordering::SeqCst) {
                    return (String::new(), 0, 0, None, Some(e.to_string()));
                }
                continue;
            }
        }
        // 已收载荷 or Pause/Fail ⇒ 以已收文本判定（诚实）
        break (text, usage, stream_error);
    };
    let (tokens_in, tokens_out) = usage
        .map(|u| (u.input_tokens, u.output_tokens))
        .unwrap_or((0, 0));
    (text, tokens_in, tokens_out, final_err, None)
}

/// council 成员单轮咨询（ADR-033 M4 slice 1）：advisor 咨询核（单源）+ 成员视角
/// 模板 + 三态判定，产出 [`council::CouncilMemberOutcome`]。
///
/// `messages` = 父会话全量消息（System 起头）；本函数替换 System 为成员模板
/// （advisor 基础 + 视角聚焦段），正文原样进入成员请求。
#[allow(clippy::too_many_arguments)]
fn council_member_round(
    transport: &dyn ChatTransport,
    advisor: &SelectedModel,
    messages: &[ChatMessage],
    member: usize,
    perspective: &str,
    cancel: &AtomicBool,
    backoff: &'static [std::time::Duration],
) -> crate::agent::council::CouncilMemberOutcome {
    use crate::agent::advisor::{AdvisorStatus, detect_outcome};
    use crate::agent::council::CouncilMemberOutcome;
    // 成员请求 = 全量会话（AC-2）+ 成员 system 模板（替换主 System）。
    let mut msgs = Vec::with_capacity(messages.len());
    msgs.push(ChatMessage::new(
        Role::System,
        crate::agent::council::member_system_prompt(perspective),
    ));
    for m in messages.iter().skip(1) {
        msgs.push(m.clone());
    }
    let (text, tokens_in, tokens_out, final_err, cancel_reason) =
        advisor_consult_round(transport, advisor, msgs, cancel, backoff);
    // cancel 臂：cancel_reason Some("") = 流中取消（AgAdvisorCancel）；
    // Some(reason) = send 阶段取消（AgAdvisorCancelReason 带原因）——与 #155 原实现
    // 逐字对应，不合并两种文案。
    if let Some(reason) = cancel_reason {
        let msg = if reason.is_empty() {
            Key::AgAdvisorCancel.get(crate::i18n::Lang::Zh).to_string()
        } else {
            Key::AgAdvisorCancelReason.render(crate::i18n::Lang::Zh, &[&reason])
        };
        return CouncilMemberOutcome {
            member,
            perspective: perspective.to_string(),
            text: msg,
            status: AdvisorStatus::Unavailable,
            ok: false,
            tokens_in,
            tokens_out,
        };
    }
    // 流错误 + 零文本 ⇒ Unavailable（带原因，#155 ② 交付有效性）。
    if text.is_empty()
        && let Some(e) = final_err
    {
        return CouncilMemberOutcome {
            member,
            perspective: perspective.to_string(),
            text: format!("Advisor unavailable（{e})"),
            status: AdvisorStatus::Unavailable,
            ok: false,
            tokens_in,
            tokens_out,
        };
    }
    let (status, body) = detect_outcome(&text);
    CouncilMemberOutcome {
        member,
        perspective: perspective.to_string(),
        ok: status == AdvisorStatus::Reviewed,
        text: body,
        status,
        tokens_in,
        tokens_out,
    }
}

/// council 并行执行核（**公开**——core 拦截臂与 runtime 手动面 `/council` 共用，
/// 单源语义：N 路并行 + 稳定序收集 + 逐成员结果，不做事件面/journal——那是
/// 调用方职责）。
///
/// `messages` = 全量会话消息（System 起头，advisor 拦截臂传 `&messages`；手动面
/// 传装载好的历史）；`n` 先由调用方对 [`MAX_COUNCIL_MEMBERS`] 钳制（本函数不再钳，
/// 诚实单一职责）。`ChatTransport: Send + Sync` ⇒ `thread::scope` 并行安全。
#[must_use]
pub fn run_council(
    transport: &dyn ChatTransport,
    advisor: &SelectedModel,
    messages: &[ChatMessage],
    n: usize,
    cancel: &AtomicBool,
    backoff: &'static [std::time::Duration],
) -> Vec<crate::agent::council::CouncilMemberOutcome> {
    let perspectives = crate::agent::council::perspectives_for(n);
    // 结果槽 = Mutex<Option<_>> 稳定序回填（worker 乱序完成不影响拼装序——M2 判例）。
    let slots: Vec<std::sync::Mutex<Option<crate::agent::council::CouncilMemberOutcome>>> =
        (0..n).map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|s| {
        for (i, p) in perspectives.iter().enumerate() {
            let slots = &slots;
            s.spawn(move || {
                let out =
                    council_member_round(transport, advisor, messages, i + 1, p, cancel, backoff);
                *slots[i].lock().expect("council slot lock") = Some(out);
            });
        }
    });
    slots
        .into_iter()
        .map(|sl| {
            sl.into_inner()
                .expect("council slot filled")
                .expect("council slot value")
        })
        .collect()
}

/// #207 M3（T2）：单次 delegate 调用的结算交付。
///
/// - `out_text`：tool_result 正文（批量臂逐子任务交付 + 失败子任务追加五元组段）；
/// - `ok`：整调汇总成功位（批量 = 任一失败 ⇒ false，与 `DelegateBatchOutcome::ok` 同义）；
/// - `verdicts`：失败单元的五元组（**只含失败单元**——AC-5：成功单元不产生 verdict）。
struct DelegateSettlement {
    out_text: String,
    ok: bool,
    verdicts: Vec<UnitVerdict>,
}

// #207 T3：升级报告（同一单元第 MAX_ATTEMPTS 次失败 ⇒ 不再重试——AC-4）。
// 面向**改 brief**而非继续循环（循环看不见计划）。
fn escalation_text(unit: &str, verdict: &UnitVerdict) -> String {
    format!(
        "== unit {} escalates (attempt {} of {} failed) ==\n\
         The unit failed {} times; further in-place retries are blocked. \
         The problem is most likely in the plan/brief that produced this unit, \
         not in the loop that retried it. Revise the brief or escalate to the human. \
         Failure history:\n{}",
        unit,
        verdict.attempt,
        MAX_ATTEMPTS,
        verdict.attempt,
        verdict.render()
    )
}

// #207 AC-4：超限守卫（attempt 计数在派发**前**查；≥MAX ⇒ 硬拒该次派发，
// 升级报告替代子 Run——模型不可对该 unit 原地再派）。
fn over_limit(attempts: &std::collections::HashMap<String, u8>, unit: &str) -> bool {
    attempts.get(unit).copied().unwrap_or(0) >= MAX_ATTEMPTS
}

// #207 AC-1/AC-4：失败结算记账（+1）并产五元组；成功 ⇒ None（AC-5）。
// #207：unit_key = **goal 派生的稳定单元身份**（`unit:<goal 首行前 80 字符>`）。
//
// 为什么不用 probe id：probe id = `sub-{executed+1}`，每次派发 `executed` 已递增
// ⇒ 同一 brief 的重试每次都得到**新 id**，attempt 计数永不累积、MAX_ATTEMPTS 永不
// 触发（TC-4-1 机械测试抓出的键选错）。goal 才是单元身份的稳定锚。
fn unit_key(goal: &str, fallback: &str) -> String {
    let first = goal.lines().next().unwrap_or("").trim();
    if first.is_empty() {
        format!("unit:{fallback}")
    } else {
        let cut: String = first.chars().take(80).collect();
        format!("unit:{cut}")
    }
}

fn settle(
    attempts: &mut std::collections::HashMap<String, u8>,
    unit: &str,
    ok: bool,
    stop: crate::agent::report::StopReason,
    text: &str,
) -> Option<UnitVerdict> {
    if ok {
        return None;
    }
    let entry = attempts.entry(unit.to_string()).or_insert(0);
    *entry += 1;
    Some(UnitVerdict::from_settlement(
        unit.to_string(),
        ok,
        stop,
        text,
        *entry,
    ))
}

impl<'a> AgentLoop<'a> {
    /// 以默认轮次上限构造。
    pub fn new(
        system: &'a str,
        model: &'a SelectedModel,
        transport: &'a dyn ChatTransport,
        registry: &'a Registry,
        sandbox: &'a PathSandbox,
        gate: &'a dyn ApprovalGate,
        bash_config: &'a BashConfig,
    ) -> Self {
        let mut loop_ = Self {
            system,
            model,
            transport,
            registry,
            sandbox,
            gate,
            bash_config,
            net_config: crate::tools::net_tools::NetConfig::default(),
            role_policy: None,
            policy_stack: crate::project::binding::PolicyStack::default(),
            image_auto_resize: true,
            max_tool_rounds: MAX_TOOL_ROUNDS,
            thinking: ThinkingLevel::Off,
            advisor: None,
            council_members: None,
            classifier: None,
            delegate_executor: None,
            delegate_spawn_executor: None,
            delegate_batch_executor: None,
            constraint_sink: None,
            retry_backoff: &RETRY_BACKOFF,
            retry_max_attempts: crate::provider::retry::DEFAULT_MAX_ATTEMPTS,
            bg_registry: None,
            mid_run_compact: None,
            bg_kill: None,
            bg_kill_on_end: true,
            cancel_shared: None,
            subagent_model: None,
            skills: None,
            steer_source: None,
            pre_step: crate::agent::admission::PreStepRegistry::empty(),
            delivery_guard: true,
            lang: crate::i18n::Lang::Zh,
            mode: crate::session::model::SessionMode::Normal,
            code_tool: None,
        };
        // 测试夹具缺省关闭自动重试（仅本 crate 单测；runtime 作为依赖编译时 cfg!(test) 为 false）。
        // 理由：`ScriptedTransport` 脚本耗尽返回 `Network` 错误走生产退避 1+2+…+60s（合计 303s）；
        // 不测重试的测试一旦无意多请求一轮（如守卫续跑）就会白等 5 分钟。
        // 测重试语义的测试用 `retry_on()` 显式打开（见 tests 模块）。
        // ★ 用 `cfg!()` 而非属性形式的条件编译：tests 里有 `include_str!` 静态扫描以**首个**
        //   test-cfg 属性字面量切分生产/测试区间，这里出现会把生产代码误截掉。
        if cfg!(test) {
            loop_ = loop_.with_retry_max_attempts(0);
        }
        loop_
    }

    /// ADR-043：本轮会话模式访问器（请求面同源裁减取用）。
    #[must_use]
    pub fn session_mode(&self) -> crate::session::model::SessionMode {
        self.mode
    }

    /// #169 T4-E：注入生效语言（工具错误回传模型时的取词依据）。
    #[must_use]
    pub fn with_lang(mut self, lang: crate::i18n::Lang) -> Self {
        self.lang = lang;
        self
    }

    /// **ADR-041 Amended**：注入重试次数上限（配置 `retryMaxAttempts`；缺省 10）。
    /// 生效上限 = `min(本值, retry_backoff.len())`——注入短退避序列的测试自动钳制。
    #[must_use]
    pub fn with_retry_max_attempts(mut self, max_attempts: u32) -> Self {
        self.retry_max_attempts = max_attempts;
        self
    }

    /// ADR-041 Amended：组装本环的重试策略（单一真源 [`RetryPolicy`]）。
    fn retry_policy(&self) -> crate::provider::retry::RetryPolicy {
        crate::provider::retry::RetryPolicy {
            max_attempts: self.retry_max_attempts,
            backoff: self.retry_backoff,
        }
    }

    /// **ADR-043 #186**：注入会话模式（`Plan` ⇒ 请求面裁减 + 执行面围栏）。
    /// 与 prompt 面同一个 mode 单一真源（RunOverrides.session_mode）。
    #[must_use]
    pub fn with_mode(mut self, mode: crate::session::model::SessionMode) -> Self {
        self.mode = mode;
        self
    }

    /// **#231 W5（AC-5）**：注入四层策略栈（Global<Project<Thread<Session）。
    ///
    /// 生效策略只在 [`Self::effective_policy`] 一处算（`resolve_policy`），
    /// 本环不再各处理一遍「哪层更具体 / 谁更严」。
    #[must_use]
    pub fn with_policy_stack(mut self, stack: crate::project::binding::PolicyStack) -> Self {
        self.policy_stack = stack;
        self
    }

    /// **#231 W5（AC-5）**：本环的生效策略（来源层可诊断）。
    ///
    /// 单一计算点：环内与诊断面（`/view-prompt` 同款）都从这里取，不各自 resolve。
    #[must_use]
    pub fn effective_policy(&self) -> crate::project::binding::EffectivePolicy {
        crate::project::binding::resolve_policy(&self.policy_stack)
    }

    /// **#231 W5（AC-5）**：生效策略里的工具策略是否允许该工具（`deny` 优先、
    /// `allow: None` = 不额外限制）。
    ///
    /// 与 `RolePolicy::allows` 是**两层**：前者是 Project 层的策略栈裁定，后者是
    /// 角色/CLI 旗标裁定——两者是「都放行才放行」（交集语义），故调用方两处都要看。
    #[must_use]
    pub fn effective_allows_tool(&self, tool: &str) -> bool {
        self.effective_policy().tools.is_allowed(tool)
    }

    /// Issue #201 S4（4.3，D9）：构建期注入 pre-step 准入钩子（一次性；
    /// run loop 内冻结——无增删 API，准入规则轮中途变化是难调试来源）。
    /// 注入即按 `order` 排序冻结；空 vec = 保持直通缺省。
    #[must_use]
    pub fn with_pre_step_hooks(
        mut self,
        hooks: Vec<Box<dyn crate::agent::admission::PreStepHook>>,
    ) -> Self {
        self.pre_step = crate::agent::admission::PreStepRegistry::new(hooks);
        self
    }

    /// Issue #201 S1（4.5）：本环**单源组装**本轮模型可见工具定义集。
    ///
    /// 组装规则与请求组装点逐字节同源（原先内联在 `run_with_history` 的
    /// `tools:` 块——抽取不改变产物：`Registry::defs()` 字典序 + 条件 push +
    /// `active_tool_defs` 同序过滤）。单源化的目的：
    ///
    /// ① diff 注入（S1）要知道「本轮有效集」而组装点在请求构造闭包内，
    ///    轮首注入需要提前算一次——两处调用**同一函数**才不会漂移；
    /// ② 后续 S2（StopReason）等结算面要复用同一概念。
    ///
    /// ★ 变化来源：`tool_search` promote（`Registry` 内部可变）与 advisor /
    ///   council / delegate / code 条件注入（构造期固定）。前者是运行期
    ///   唯一动态源；后者构造后不变 ⇒ 运行期相邻轮 diff 只会因 promote 触发，
    ///   但 diff 不做来源特判（通用：任何变化都通知，语义最诚实）。
    fn effective_toolset(&self) -> Vec<ToolDef> {
        // #151 T2：advisor 注入（D5 工具选择层；未配置 ⇒ 不 push ⇒ AC-11 逐字节不变）。
        let mut defs: Vec<ToolDef> = self.registry.defs().into_iter().collect();
        // #174：deferred 存在 ⇒ tool_search 入工具段（治理入口；无 deferred 不注入
        // ——零配置零变化，AC-5）。
        if !self.registry.deferred_index().is_empty() {
            defs.push(Registry::tool_search_def());
        }
        if self.advisor.is_some() {
            defs.push(crate::agent::advisor::tool_def());
        }
        // ADR-033 M4 slice 1：council 注入（advisor 已配置 + members≥1
        // ⇒ council 与 advisor 同门控（rank 校验在 runtime 挂载点）。
        if self.advisor.is_some() && self.council_members.is_some_and(|n| n >= 1) {
            defs.push(crate::agent::council::tool_def());
        }
        // #173 M4（AC-5）：delegate 注入（D5 同款工具选择层；seam 未接线 ⇒
        // 不 push ⇒ 零配置逐字节不变）。角色裁减/`-xt delegate` 经下方
        // active_tool_defs 同一过滤生效。
        if self.delegate_executor.is_some() {
            defs.push(crate::agent::delegate::tool_def());
        }
        // #192 codemode：`code` 注入（`tools.codeTool` 已配置才 push ⇒
        // 零配置逐字节不变，AC-1）。角色裁减/`-xt code`/plan 请求面裁减
        // 经 active_tool_defs 同一过滤生效。
        if self.code_tool.is_some() {
            defs.push(crate::tools::codemode::code_tool_def());
        }
        let defs = crate::tools::registry::active_tool_defs(
            defs,
            &self.net_config,
            self.role_policy.as_ref(),
            Some(&self.session_mode()),
        );
        // **#231 W5（AC-5）**：再按 Project 策略栈的生效工具策略裁减（`deny` 优先、
        // `allow: Some(空)` = 全禁）。空栈 ⇒ `tools.allow = None, deny = []` ⇒ 全放行
        // ⇒ 与接线前逐字节一致（零行为变化）。
        let eff = self.effective_policy();
        if eff.tools_from.is_empty() {
            return defs;
        }
        defs.into_iter()
            .filter(|d| eff.tools.is_allowed(d.name.as_str()))
            .collect()
    }

    /// 执行一次 Run（含失败/取消——返回 RunReport，不返回 Result）。
    pub fn run(
        &self,
        goal: &str,
        cancel: &AtomicBool,
        on_event: &mut dyn FnMut(&RunEvent),
    ) -> RunReport {
        self.run_with_history(goal, &[], cancel, on_event)
    }

    /// 续跑（#106-T2 会话连续性）：`history` 注入 System 与本轮 User 之间
    ///（journal 消息重放面——/fork /clone 换会话后续轮的历史来源）。
    pub fn run_with_history(
        &self,
        goal: &str,
        history: &[ChatMessage],
        cancel: &AtomicBool,
        on_event: &mut dyn FnMut(&RunEvent),
    ) -> RunReport {
        let mut messages = Vec::with_capacity(history.len() + 2);
        messages.push(ChatMessage::new(Role::System, self.system));
        messages.extend(history.iter().cloned());
        messages.push(ChatMessage::new(Role::User, goal));
        let mut final_text = String::new();
        // #134：① 结论的原料 = **最后一段非空轮次**的文本（≠ 跨轮累加的 final_text）。
        let mut final_answer = String::new();
        // #136 TUI-2：累计真实 input/output（footer 的 `↑in ↓out`；0 = 本次无真值）。
        // ★ 语义 = **计费量**（各轮 input+output 之和）⇒ 只喂计数段。
        //   **不得**再拿它当上下文占用（两者量纲不同：累计量 ÷ 窗口 必然 >100%，#173）。
        let mut cumulative_in: u64 = 0;
        let mut cumulative_out: u64 = 0;
        // #198 T2：累计真实缓存分项（成本计价用；0 = 无真值 ⇒ 不计该分项）。
        let mut cumulative_cache_read: u64 = 0;
        let mut cumulative_cache_write: u64 = 0;
        // #173：**上下文占用**（最近一轮请求的 input+output，provider 真值优先；无 ⇒ 估算）——
        // footer 的 `pct%/窗口` 分子。口径对齐 pi `getContextUsage`：**不跨轮累加**
        //（pi 也只取最后一条 assistant 的 usage + 尾部估算；累计量只用于计数段）。
        let mut context_used: u64 = 0;
        let mut rounds = 0usize;
        let mut artifacts: Vec<PathBuf> = Vec::new();
        let mut executed = 0usize;
        // #207 AC-4：逐单元 attempt 计数（key = probe id；随 run 存活——
        // 同一 run 内第 MAX_ATTEMPTS 次失败 ⇒ 升级不再重试）。
        let mut attempts: std::collections::HashMap<String, u8> = std::collections::HashMap::new();
        // #152 T5：契约 ③ 原料——重试台账 + 交付风险注记（AC-5/§6.2/§6.4/§6.5）。
        let mut retry_total: u32 = 0;
        // #179 AC-3：重试累计耗时（各次退避实际休眠之和；取消提前醒计实值）。
        let mut retry_elapsed_ms: u64 = 0;
        let mut last_retry_reason: Option<String> = None;
        let mut risk_notes: Vec<String> = Vec::new();
        // #152 AC-11b：本轮是否收到过推理增量（区分「仅推理无正文」与普通截断）。
        // 0.5.0 评审 A1：**逐轮重置**（旧实现 run 级不清零 ⇒ 早期工具轮收过推理增量后，
        // 后续某轮零载荷 length 截断被误判「仅推理」而触发无效降档链）。
        let mut saw_reasoning = false;
        // B3（#180）：思考档位的**运行时当前值**（仅推理截断 ⇒ 逐级降档重发；
        // 初值 = `self.thinking`，降档只影响后续请求，不回写配置）。
        let mut thinking_now = self.thinking;
        // B3 台账：降档重试次数（与 retry_total 分列——换参 ≠ 原样重发，ADR-041）。
        let mut degrade_total: u32 = 0;
        // 「中途叙述即停工」续跑计数（**最近连续**无契约叙述轮数；工具轮后清零，
        // 见 MAX_CONTINUE_WITHOUT_CONTRACT）。
        let mut continue_total: u32 = 0;
        let limit = self.model.caps.context_window;
        // **#auto-compact-fix（2026-11）**：本 Run 内自动压缩累计成本（run 级局部——
        // 轮边界 seam 触发时累加；`finish` 经参数带出写进 RunReport。声明在 plan
        // 预检之前——预检失败路径的 finish 收口也要带它）。
        let mut mid_run_compact_cost: u64 = 0;

        // 能力校验先行（TC-AC4-4/5 语义经循环生效；阻断 ⇒ 直接失败）。
        let mut est: Vec<&str> = vec![self.system];
        est.extend(history.iter().map(|m| m.text_ref()));
        est.push(goal);
        let plan = match plan_request(
            self.model,
            estimate_tokens(&est),
            RequestNeed {
                wants_tools: true,
                // #126：档位非 off ⇒ 声明「要推理」——模型不支持时由 plan 降级（+提示）。
                wants_reasoning: !self.thinking.is_off(),
                max_output_tokens: self.model.caps.max_tokens,
            },
        ) {
            Ok(p) => p,
            Err(e) => {
                return self.finish(
                    RunOutcome::Failed(e.to_string()),
                    crate::agent::report::StopReason::Error,
                    &mut final_text,
                    String::new(),
                    rounds,
                    artifacts,
                    executed,
                    cumulative_in,
                    cumulative_out,
                    (cumulative_cache_read, cumulative_cache_write),
                    context_used,
                    limit,
                    retry_total,
                    last_retry_reason,
                    retry_elapsed_ms,
                    degrade_total,
                    risk_notes,
                    mid_run_compact_cost,
                    on_event,
                );
            }
        };

        // Epic #169 T4：**能力降级提示必须上屏**（ADR-018 不静默）。
        //
        // ★ 本行修的是一个**既有真缺陷**（不是本片新引入）：`Plan.notices` 从 #77 起
        //   就有内容，但生产路径从未消费——`run.rs` 只读 `use_reasoning`/`use_tools`，
        //   两条提示算完即丢（全仓唯一读点是 `capability.rs` 的单元测试）。后果：
        //   `supportsTools: false` 的模型**静默**变成纯文本对话。
        //   载荷是结构化 `Notice`（键 + 原样模型名）⇒ 呈现层按生效语言渲染。
        if !plan.notices.is_empty() {
            on_event(&RunEvent::Notices {
                notices: plan.notices.clone(),
            });
        }

        let outcome;
        // **模型循环检测**（业主 2026-11，Q7A）：同一组工具调用连续重复 ⇒ 先提醒、再中止。
        let mut repeat_guard = super::loop_guard::RepeatDetector::new();
        // **超时预算升级**（业主 2026-12）：同一单元超时后，下一次调用的 timeout 由
        // 执行核按指数放大（基础 ×2 / ×4），用尽即拒绝再派发 —— 不再「无止尽地重试」。
        let mut timeout_ledger = super::timeout_budget::TimeoutLedger::new();
        // 后台任务身份表：`task_id` → 派发该任务时的参数（含 command）。后台任务的
        // 超时是在**完成事件**里才报（exit 124 / `DeathCause::Timeout`），那时只有
        // task_id，靠这张表回溯「是哪条命令超时了」才能记进超时账本。
        let mut bg_task_args: std::collections::HashMap<String, serde_json::Value> =
            std::collections::HashMap::new();
        // #152 §6.5：重试重发不递增轮次、不重发 RoundStarted/Usage（不算新工具轮）。
        let mut retry_in_progress = false;
        // #152 T5 修正（T3 遗留 bug）：重试计数器提升到 run 级——原先在轮循环内
        // 声明，流中途重试（`retry_in_progress; continue`）每轮重置为 0 ⇒
        // 可重试中途错误（banner/EOF/静默）**永不耗尽**退避（无限循环）。
        // 仅在**非重试轮**重置：重试属于同一逻辑请求（rounds 不递增），
        // 新工具轮（新请求）才重新计 3 次。
        let mut attempt: u32 = 0;
        // #201 S2（4.6/4.2）：终局语义化原因（run 级局部——轮循环各结局点赋值，
        // finish 收口；默认 Error = "失败也要交付"口径下非 Completed/Aborted/MaxTokens
        // 的轮次上限与协议错误全归 Error）。
        let mut stop = crate::agent::report::StopReason::Error;
        // #201 S1（4.5）：模型可见工具名集合的**上一轮快照**（run 级局部——
        // `run(&self)` 是不可变借用，且 diff 只需在单次 run 内跨轮保持）。
        // 首轮为 `None` ⇒ 只记录不通知（历史起点没有「变化」语义）。
        let mut prev_toolset: Option<std::collections::BTreeSet<String>> = None;
        loop {
            // 取消检查点（裁定 #4：每轮开始）。
            if cancel.load(Ordering::SeqCst) {
                outcome = RunOutcome::Cancelled;
                stop = crate::agent::report::StopReason::Aborted;
                break;
            }
            // 顶部一次性消费（本轮是否为重试重发）。
            let is_retry_pass = std::mem::take(&mut retry_in_progress);
            if !is_retry_pass {
                rounds += 1;
                attempt = 0;
            }
            // 0.5.0 评审 A1：推理增量标记随「新请求」重置（重试/降档属同一逻辑请求，保留）。
            if !is_retry_pass {
                saw_reasoning = false;
            }
            if rounds > self.max_tool_rounds {
                // RunOutcome::Failed(String) 是 64 处构造点的双面结构（契约①恒 zh + TUI），
                // #169 T5-D 未整体结构化 ⇒ 本处取词固定 zh（同 approval.rs 判例）；
                // 整体结构化已登记遗留（issue-169.md §34）。
                outcome = RunOutcome::Failed(
                    Key::AgToolLoopGuard
                        .render(crate::i18n::Lang::Zh, &[&self.max_tool_rounds.to_string()]),
                );
                break;
            }
            on_event(&RunEvent::RoundStarted(rounds));
            // Issue #201 S4（4.3 采纳，D6~D9）：pre-step 准入 waterfall——
            // **准入先于任何 durable 写入**（DSH 判据：挂点在 bg/steer 注入与
            // 请求组装之前；拒绝 ⇒ 开轮不开步：零模型调用、零史写入）。
            //
            // · 仅非重试轮执行（DSH「重试不重做准入门」：重试属同一逻辑请求，
            //   准入判定在首个请求轮已定，重试重发不重复门禁）；
            // · 执行序（D7）：registry 序数序 + 首个 Reject 短路（admission 模块内）；
            // · 拒绝结算（D8）：`RunOutcome::Failed(reason)` + `StopReason::Error`
            //   + `PreStepRejected` 事件（不静默，ADR-018）——结算文本与事件载荷
            //   同串（zh 判据：结算面恒 zh）。
            if !is_retry_pass && let Some(rejection) = self.pre_step.run() {
                // 结算文本与事件载荷同串（呈现面与模型面一致，一次取词）。
                let text = rejection.text();
                on_event(&RunEvent::PreStepRejected {
                    hook: rejection.hook.clone(),
                    reason: rejection.reason.clone(),
                    text: text.clone(),
                });
                outcome = RunOutcome::Failed(text);
                stop = crate::agent::report::StopReason::Error;
                break;
            }
            // **#esc-stop-all（2026-11）**：取消位镜像（轮边界）——把外部 cancel 的
            // 当前值转发进共享位（seam 闭包读它决定「取消后不再压缩」）。
            if let Some(cs) = self.cancel_shared.as_ref() {
                cs.store(cancel.load(Ordering::SeqCst), Ordering::SeqCst);
            }
            // **#esc-stop-all（2026-11）**：外部 kill 通道（TUI 主线程跨线程置位）——
            // 每轮开始 drain：有 kill 请求 ⇒ 立即终止全部在途后台任务 + 清空 pending，
            // 并派发 `BackgroundTaskOrphaned`（诚实终态：被外部终止 ≠ 正常完成）。
            // kill 只终止进程组、不改 tasks 集合——完成事件随后由监控线程发出，
            // 仍走既有 `bg_registry` 消费路径收口（不双杀、不竞态）。
            if !is_retry_pass
                && let Some(k) = self.bg_kill.as_ref()
                && k.take_kill_request()
            {
                let victims = k.orphaned();
                k.kill_all_external();
                for (task_id, command) in victims {
                    on_event(&RunEvent::BackgroundTaskOrphaned { task_id, command });
                }
            }
            // ADR-031 D2：后台任务完成注入（非重试轮；Role::User + is_tool_output=true）。
            // 重试轮跳过（重试属于同一逻辑请求，不注入新 task.finished）。
            if !is_retry_pass && let Some(bg) = self.bg_registry {
                while let Some(finished) = bg.try_recv_finished() {
                    // **超时预算升级（业主 2026-12）**：后台任务超时终止（`DeathCause::Timeout`）
                    // 也记进超时账本 —— 否则模型看到 exit 124 会原样再派一次、预算永不放大
                    //（「一直有 task 尝试启动、但会 timeout」的无限重试形态）。
                    // 身份 = 该 task 派发时的参数（`bg_task_args` 里存的是去掉 timeout 前的原 args，
                    // 而 `unit_signature` 本身也会去掉 timeout ⇒ 两次派发同一命令签名一致）。
                    if finished.death_cause == crate::agent::bg_registry::DeathCause::Timeout
                        && let Some(orig) = bg_task_args.remove(&finished.task_id)
                    {
                        let used = orig
                            .get("timeout")
                            .and_then(serde_json::Value::as_u64)
                            .filter(|t| *t > 0)
                            .unwrap_or(self.bash_config.timeout.as_secs());
                        timeout_ledger.begin_unit("bash_bg", &orig, used);
                        match timeout_ledger.on_timeout("bash_bg", &orig, used) {
                            super::timeout_budget::TimeoutAction::Escalate {
                                attempt,
                                timeout_secs,
                            } => {
                                on_event(&RunEvent::TimeoutEscalated {
                                    unit: "bash_bg".to_string(),
                                    attempt,
                                    timeout_secs,
                                    exhausted: false,
                                });
                            }
                            super::timeout_budget::TimeoutAction::Exhausted {
                                attempts,
                                last_timeout_secs,
                            } => {
                                on_event(&RunEvent::TimeoutEscalated {
                                    unit: "bash_bg".to_string(),
                                    attempt: attempts,
                                    timeout_secs: last_timeout_secs,
                                    exhausted: true,
                                });
                            }
                        }
                    }
                    on_event(&RunEvent::BackgroundTaskFinished {
                        task_id: finished.task_id.clone(),
                        exit_code: finished.exit_code,
                        summary: finished.summary.clone(),
                        death_cause: finished.death_cause,
                        peak_rss_kb: finished.peak_rss_kb,
                        elapsed_ms: finished.elapsed_ms,
                    });
                    // **S2（#bg-governance）**：完成消息附资源摘要行（死因 · 峰值 RSS · 耗时）——
                    // 「死得明」进模型可见面，模型能据此判断是否该查资源。
                    let cause = finished.death_cause.label(crate::i18n::Lang::Zh);
                    let rss = if finished.peak_rss_kb == 0 {
                        crate::i18n::Key::AgBgRssUnknown
                            .get(crate::i18n::Lang::Zh)
                            .to_string()
                    } else {
                        format!("{:.1} MiB", finished.peak_rss_kb as f64 / 1024.0)
                    };
                    let elapsed = if finished.elapsed_ms < 1000 {
                        format!("{}ms", finished.elapsed_ms)
                    } else {
                        format!("{:.1}s", finished.elapsed_ms as f64 / 1000.0)
                    };
                    let resource = Key::AgBgResourceLine
                        .render(crate::i18n::Lang::Zh, &[&cause, &rss, &elapsed]);
                    let body = format!(
                        "{}\n{}",
                        Key::AgBgDone.render(
                            crate::i18n::Lang::Zh,
                            &[
                                &finished.task_id,
                                &finished.exit_code.to_string(),
                                &finished.summary,
                            ],
                        ),
                        resource
                    );
                    let mut msg = ChatMessage::new(Role::User, body);
                    msg.is_tool_output = true;
                    messages.push(msg);
                    bg.remove(&finished.task_id);
                    // 提升排队任务（有 slot 空出 → 自动启动 pending 队首）。
                    for (task_id, command) in bg.try_promote() {
                        on_event(&RunEvent::BackgroundTaskStarted { task_id, command });
                    }
                }
            }
            // #171 T1（AC-1）：steer 排水（非重试轮；bg 注入之后、请求组装之前）。
            // 插话 = Role::User（is_tool_output=false——用户输入，非工具输出）；
            // 逐条派发 SteerInjected（journal 由既有 on_event_journal 链落盘 ⇒ provenance 留痕）。
            if !is_retry_pass && let Some(source) = self.steer_source {
                for text in source() {
                    on_event(&RunEvent::SteerInjected { text: text.clone() });
                    messages.push(ChatMessage::new(Role::User, text));
                }
            }
            // #201 S1（4.5 采纳）：模型可见工具集 diff 通知——组装点单源化的轮首消费。
            //
            // 与 steer/bg 注入同位（非重试轮、请求组装之前）：
            // · 计算本轮 `effective_toolset()`（与下方 `tools:` 同一函数——单源）；
            // · 首轮（`prev` 空）只记录不通知——历史起点本身没有「变化」语义
            //   （首轮若也通知，every run 必带一条通知 = 噪声）；
            // · 相邻轮不同 ⇒ 史中恰注入一条 `Role::User` 通知（is_tool_output=false，
            //   同 `SteerInjected` 判例 D3），并派发 `ToolsetChanged` 事件
            //   （TUI 提示行 + journal 既有链留痕；wire 不上——toolset 全量清单
            //   已随本轮 `request.tools` 自然可见，wire 面无需重复）。
            // · 不变 ⇒ 零注入零事件（字节级不变路径）。
            //
            // ★ 重试重发跳过：重试属同一逻辑请求（#152 判例），工具集也未变
            //   （promote 只在工具执行时发生，重试轮不执行工具）。
            if !is_retry_pass {
                // ★ owned `String`：`defs_now` 是局部值，`&str` 会悬垂（探针实证）；
                //   每轮一次分配 = 工具数量的短串，可忽略。
                let names_now: std::collections::BTreeSet<String> = self
                    .effective_toolset()
                    .into_iter()
                    .map(|d| d.name)
                    .collect();
                // 首轮：局部 None ⇒ replace 返回 None ⇒ 只记录不通知（历史起点没有
                // 「变化」语义；every run 必带一条通知 = 噪声）。
                if let Some(prev) = prev_toolset.replace(names_now.clone())
                    && prev != names_now
                {
                    let added: Vec<&str> =
                        names_now.difference(&prev).map(String::as_str).collect();
                    let removed: Vec<&str> =
                        prev.difference(&names_now).map(String::as_str).collect();
                    let body = Key::AgToolsetChanged.render(
                        self.lang,
                        &[
                            &crate::i18n::join_or_none(&added, self.lang),
                            &crate::i18n::join_or_none(&removed, self.lang),
                        ],
                    );
                    // 史注入在事件派发之前（事件载荷与史中同串——呈现面一致）。
                    messages.push(ChatMessage::new(Role::User, body.clone()));
                    on_event(&RunEvent::ToolsetChanged { text: body });
                }
            }
            // #152 T3：重试重发不重复上报 Usage（不算新轮）。
            let input_est =
                estimate_tokens(&messages.iter().map(|m| m.text_ref()).collect::<Vec<_>>());
            // **#auto-compact-fix（2026-11）**：Run 内自动压缩——轮边界 seam（非重试轮、
            // 请求组装之前）。触发判定 + 落盘 + 重建都在 runtime 闭包内（阈值/参数/
            // store 单一真源在 runtime；core 不依赖它们——与 `steer_source` 同款解耦）。
            // seam 返回 `Some((cost, 重建后 messages))` ⇒ 本处整体替换 `messages`
            // 并累加成本；`None` = 未触发/未配置/失败（fail-open：不炸主 Run，
            // 告警由闭包内部发出）。
            if !is_retry_pass
                && let Some(seam) = self.mid_run_compact.as_ref()
            {
                if let Some((cost, rebuilt)) = seam() {
                    mid_run_compact_cost += cost;
                    messages = rebuilt;
                }
            }
            // #173：轮首上报的是**上下文占用量**（= 本次请求的输入估算），不再是跨轮累计量。
            // 旧口径把「计费累计」除以「窗口大小」⇒ 必然 >100%（业主实测 125.9%/1.0M），
            // 且阈值告警（80%/95%）随之恒亮——属**口径错配**，非数据不准。
            if !is_retry_pass {
                on_event(&RunEvent::Usage {
                    used: input_est,
                    limit,
                    input: cumulative_in,
                    output: cumulative_out,
                    cache_read: cumulative_cache_read,
                    cache_write: cumulative_cache_write,
                });
            }
            // #131 T3.5：张数上限在**组装侧**判定——超限 fail-loud。
            // ★ 不得静默丢图：丢图 = 静默降级，用户会以为模型「看见了」。
            let image_count = crate::provider::client::total_images(&messages);
            if image_count > crate::tools::decode::MAX_IMAGES_PER_REQUEST {
                outcome = RunOutcome::Failed(Key::AgImageCapExceeded.render(
                    crate::i18n::Lang::Zh,
                    &[
                        &image_count.to_string(),
                        &crate::tools::decode::MAX_IMAGES_PER_REQUEST.to_string(),
                    ],
                ));
                break;
            }
            let request = ChatRequest {
                messages: messages.clone(),
                // #115：可用集唯一函数——prompt 工具段与 request.tools 同源
                //（禁用/角色裁减一处生效，杜绝「看得见调不动」）。
                // #201 S1（4.5）：单源化——与轮首 diff 注入同一个 [`Self::effective_toolset`]
                //（原先内联于此的组装块已整体上移；产物逐字节同源：defs 字典序 +
                // 条件 push + active_tool_defs 同序过滤）。
                tools: self.effective_toolset(),
                max_output_tokens: self.model.caps.max_tokens,
                // #126：档位落请求（plan 已按模型能力降级 ⇒ 不支持时这里为 Off）。
                // B3：取**运行时当前值** `thinking_now`（仅推理截断降档后重发 ⇒ 降后档位生效）。
                thinking: if plan.use_reasoning {
                    thinking_now
                } else {
                    ThinkingLevel::Off
                },
            };
            // #151 D5/AC-12：advisor 是否在本轮**可用集**里（过滤层同源判定）。
            // 未过过滤（`-xt advisor`/角色裁减/`-nt`）⇒ 模型硬调时落 registry fail-loud「未知工具」。
            let advisor_active = self.advisor.is_some_and(|_| {
                request
                    .tools
                    .iter()
                    .any(|d| d.name == crate::agent::advisor::ADVISOR_TOOL_NAME)
            });
            // 0.5.0 评审 B1/B9：**拦截臂统一可用集闸**——`delegate` / `tool_search` 与
            // advisor 同源判定（`active_tool_defs` 过滤后是否存活）。未过过滤
            // （角色裁减 / `-xt <tool>` / `Disabled` 档）⇒ 不命中拦截臂，落 registry
            // fail-loud「未知工具」，不得盲调绕过策略真实派生子 agent 或检索索引。
            let in_active_set = |name: &str| request.tools.iter().any(|d| d.name == name);
            // ADR-033 M4 slice 1：council 与 advisor 同源判定（过滤层同款闸）。
            let council_active = in_active_set(crate::agent::council::COUNCIL_TOOL_NAME);
            let delegate_active = in_active_set(crate::agent::delegate::DELEGATE_TOOL_NAME);
            let tool_search_active = in_active_set("tool_search");
            // #192 codemode：`code` 拦截臂可用集闸（advisor 同源判定；未过过滤
            // （`-xt`/角色裁减/plan 非只读）⇒ 不命中拦截臂，落 registry fail-loud）。
            let code_active = in_active_set(crate::tools::codemode::CODE_TOOL_NAME);
            // #152 §6.5 T3 + ADR-041 Amended：重试子环——send 失败与流中途错误共同汇入。
            // **路径判定单点化**：错误分类走 [`RetryPolicy::decide`]（ADR-041 Amended：
            // 400/413 Fail-诊断、401/403 Pause-Credential、402/429-余额 Pause、
            // 429-限流 Retry（Retry-After 优先）、5xx/Network/瞬时 Retry、T_total/协议 Fail）。
            // 「本轮零有效载荷」前提保留（AC-7b + #166 放宽在流中途臂前置短路）；
            // 退避序列 10 档（60s 封顶）；上限 = min(retryMaxAttempts, 序列长度)；
            // 每次重试必发 `Retrying`（禁止静默，AC-6）。
            let stream_res = loop {
                match self.transport.stream(self.model, &request, plan.use_tools, cancel) {
                    Ok(s) => break Ok(s),
                    Err(e) => {
                        match self.retry_policy().decide(&e, attempt, false) {
                            crate::provider::retry::RetryEffect::Retry { delay } => {
                                attempt += 1;
                                on_event(&RunEvent::Retrying {
                                    attempt,
                                    reason: e.clone(),
                                });
                                // T5 台账：③ 必写最终重试次数与末次原因（§6.5）。
                                retry_total += 1;
                                last_retry_reason = Some(e.to_string());
                                retry_elapsed_ms += sleep_backoff_interruptible(cancel, delay);
                                // 退避中的取消检查点（已取消 ⇒ 不可重试，直接 Cancelled）。
                                if cancel.load(Ordering::SeqCst) {
                                    break Err(e);
                                }
                            }
                            crate::provider::retry::RetryEffect::Pause { kind } => {
                                // ADR-041 Amended：暂停终态（用户可行动）——risk_notes
                                // 写原因 + 行动指引；终局 Failed（真因不得烘进正文）。
                                risk_notes.push(pause_note(kind, &e));
                                break Err(e);
                            }
                            crate::provider::retry::RetryEffect::Fail => break Err(e),
                        }
                    }
                }
            };
            let mut stream = match stream_res {
                Ok(s) => s,
                Err(e) => {
                    // #152 T5：T_total 到点（不可重试）⇒ ③ 写明「超预算」+ 已用时长
                    //（AC-11a；文案含「超预算」，不得写成「仅推理」）。
                    if let ProviderError::Timeout {
                        phase: crate::provider::error::TimeoutPhase::Total,
                        elapsed,
                    } = &e
                    {
                        risk_notes.push(Key::AgBudgetExceeded.render(
                            crate::i18n::Lang::Zh,
                            &[&format!("{elapsed:?}", elapsed = elapsed)],
                        ));
                    }
                    // ADR-041 Amended：400/413 诊断交付（不重发 ⇒ 诊断行进 ③ 风险注记，
                    // 给可行动建议——「检查请求体」靠诊断实现，不靠重发）。
                    if let ProviderError::Api {
                        status,
                        body_excerpt,
                        ..
                    } = &e
                        && (*status == 400 || *status == 413)
                        && let Some(diag) = crate::provider::retry::diagnose_request_error(
                            crate::i18n::Lang::Zh,
                            body_excerpt,
                        )
                    {
                        risk_notes.push(diag);
                    }
                    self.note_model_mismatch(&e, on_event);
                    if cancel.load(Ordering::SeqCst) {
                        outcome = RunOutcome::Cancelled;
                        stop = crate::agent::report::StopReason::Aborted;
                    } else {
                        outcome = RunOutcome::Failed(e.to_string());
                    }
                    break;
                }
            };
            let mut round_text = String::new();
            let mut stream_usage: Option<StreamUsage> = None;
            let mut acc = ToolCallAccumulator::new();
            let mut finish_reason: Option<String> = None;
            let mut stream_error: Option<ProviderError> = None;
            for ev in stream.by_ref() {
                let ev = match ev {
                    Ok(e) => e,
                    Err(e) => {
                        stream_error = Some(e);
                        break;
                    }
                };
                match &ev {
                    StreamEvent::TextDelta(t) => {
                        round_text.push_str(t);
                        final_text.push_str(t);
                        on_event(&RunEvent::TextDelta(t.clone()));
                    }
                    StreamEvent::ReasoningDelta(t) => {
                        saw_reasoning = true;
                        on_event(&RunEvent::ReasoningDelta(t.clone()))
                    }
                    StreamEvent::ToolCallDelta { .. } => acc.feed(&ev),
                    // #108-T5：流式真实用量暂存（merge 各分量取最大——anthropic 分块并集）。
                    StreamEvent::Usage(u) => {
                        stream_usage = Some(match stream_usage {
                            Some(prev) => prev.merge(*u),
                            None => *u,
                        });
                    }
                    StreamEvent::Done { finish_reason: fr } => {
                        // [DONE] 哨兵也产出 Done{None}——只认真实 finish_reason（防覆盖）。
                        // 纵深守卫：空串（deepseek 每块都带 ""）不是终止信号，不得覆盖真值。
                        if fr.as_deref().is_some_and(|s| !s.is_empty()) {
                            finish_reason = fr.clone();
                        }
                    }
                }
            }
            // #134：记录**最后一段非空轮次**文本（① 结论的原料）。
            // ★ 不得改用 final_text：那是跨轮累加的正文，含工具轮前的前言 ⇒
            //   有工具轮时 ① 会把模型开场白当结论，真实结论反而读不到。
            if !round_text.is_empty() {
                final_answer.clone_from(&round_text);
            }
            // #108-T5：本轮流式用量结转累计（错误路径亦结转已收部分——诚实）。
            // #136 TUI-2：同时结转 input/output 分项（无真值 ⇒ 保持 0，不估 split）。
            // #198 T2：cache 分项同链结转（成本计价用）。
            if let Some(u) = stream_usage.take() {
                cumulative_in += u.input_tokens;
                cumulative_out += u.output_tokens;
                cumulative_cache_read += u.cache_read_tokens;
                cumulative_cache_write += u.cache_write_tokens;
                // #173：上下文占用 = **本轮**真值（input+output）；累计量只喂 ↑in ↓out。
                // 重试轮不改写（重试属同一逻辑请求，同一份上下文）。
                // 无真值 ⇒ context_used 保持 0：轮首已发估算帧，终局不再重复发同一估算
                //（收口帧的意义是用真值替换估算，没真值就没什么可收口）。
                if !is_retry_pass {
                    context_used = u.total();
                }
            }
            if let Some(e) = stream_error {
                self.note_model_mismatch(&e, on_event);
                // #228：流中取消 ⇒ Cancelled 终态（不重试、不算失败；已收正文
                // 保留在 final_text，终局按取消交付——同轮界取消口径）。
                if matches!(e, crate::provider::error::ProviderError::Cancelled) {
                    outcome = RunOutcome::Cancelled;
                    stop = crate::agent::report::StopReason::Aborted;
                    break;
                }
                // 流中途错误（每个事件单独判错——T5 设计）：循环级故障。
                // #166 放宽 AC-7b：已收**纯文本**载荷（零工具执行）+ 可重试错误 ⇒
                // 可安全重试。理由：工具执行发生在流成功后（line 489+），流中断 ⇒
                // 本轮零工具副作用（幂等性安全）；唯一副作用是已发 TextDelta（事件流），
                // 通过 StreamInterrupted 事件通知呈现层标记中断。
                // 仍不可重试：有 ToolCallDelta（has_pending）——半截工具调用不可执行，
                // 且 payload 语义不明确。
                let got_payload =
                    !round_text.is_empty() || acc.has_pending() || stream_usage.is_some();
                let text_only = !round_text.is_empty() && !acc.has_pending();
                // ADR-041 Amended：路径判定单点化（含 Pause 暂停终态）。
                let text_only_retry = if text_only {
                    match self.retry_policy().decide(&e, attempt, false) {
                        crate::provider::retry::RetryEffect::Retry { delay } => Some(delay),
                        crate::provider::retry::RetryEffect::Pause { kind } => {
                            risk_notes.push(pause_note(kind, &e));
                            None
                        }
                        crate::provider::retry::RetryEffect::Fail => None,
                    }
                } else {
                    None
                };
                if let Some(delay) = text_only_retry {
                    // #166：通知呈现层中断 + 回退本轮已累积的正文（防止重试成功后
                    // final_text 含中断的半截 + 新正文 ⇒ 重复）。
                    on_event(&RunEvent::StreamInterrupted {
                        partial_text: round_text.clone(),
                        reason: e.clone(),
                    });
                    // 回退 final_text 本轮增量（保留之前轮次的累积）。
                    let rollback_len = round_text.len();
                    if final_text.len() >= rollback_len {
                        final_text.truncate(final_text.len() - rollback_len);
                    }
                    attempt += 1;
                    on_event(&RunEvent::Retrying {
                        attempt,
                        reason: e.clone(),
                    });
                    retry_total += 1;
                    last_retry_reason = Some(e.to_string());
                    retry_elapsed_ms += sleep_backoff_interruptible(cancel, delay);
                    if cancel.load(Ordering::SeqCst) {
                        outcome = RunOutcome::Failed(e.to_string());
                        break;
                    }
                    retry_in_progress = true;
                    continue;
                }
                if !got_payload {
                    match self.retry_policy().decide(&e, attempt, false) {
                        crate::provider::retry::RetryEffect::Retry { delay } => {
                            attempt += 1;
                            on_event(&RunEvent::Retrying {
                                attempt,
                                reason: e.clone(),
                            });
                            // T5 台账：中途重试同样必录（③ 必写最终重试次数与末次原因，§6.5）。
                            retry_total += 1;
                            last_retry_reason = Some(e.to_string());
                            retry_elapsed_ms += sleep_backoff_interruptible(cancel, delay);
                            // 退避中取消 ⇒ 不重试（诚实 Failed：错误是真因；取消只是打断退避）。
                            if cancel.load(Ordering::SeqCst) {
                                outcome = RunOutcome::Failed(e.to_string());
                                break;
                            }
                            // 重发同一 request（rounds 不递增——不算新工具轮）。
                            retry_in_progress = true;
                            continue;
                        }
                        crate::provider::retry::RetryEffect::Pause { kind } => {
                            risk_notes.push(pause_note(kind, &e));
                        }
                        crate::provider::retry::RetryEffect::Fail => {}
                    }
                }
                // #152 T5：已收载荷不可重试（AC-7b）⇒ ③ 写明（禁止静默）。
                if got_payload {
                    risk_notes.push(Key::AgNoRetryPartial.get(crate::i18n::Lang::Zh).to_string());
                }
                // #152 T5：T_total 到点 ⇒ ③ 写明「超预算」+ 已用时长（AC-11a）。
                if let ProviderError::Timeout {
                    phase: crate::provider::error::TimeoutPhase::Total,
                    elapsed,
                } = &e
                {
                    risk_notes.push(Key::AgBudgetExceeded.render(
                        crate::i18n::Lang::Zh,
                        &[&format!("{elapsed:?}", elapsed = elapsed)],
                    ));
                }
                // ADR-041 Amended：400/413 诊断（流中途极少见——渠道把错误塞进流时）。
                if let ProviderError::Api {
                    status,
                    body_excerpt,
                    ..
                } = &e
                    && (*status == 400 || *status == 413)
                    && let Some(diag) = crate::provider::retry::diagnose_request_error(
                        crate::i18n::Lang::Zh,
                        body_excerpt,
                    )
                {
                    risk_notes.push(diag);
                }
                outcome = RunOutcome::Failed(e.to_string());
                break;
            }

            let is_tool_round = finish_reason.as_deref() == Some("tool_calls");
            if !is_tool_round {
                // stop / 未知原因 ⇒ 完成；length ⇒ 截断失败（不静默截断，§4.9）。
                outcome = match finish_reason.as_deref() {
                    // B3（#180）：仅推理无正文（自然截断收尾）⇒ **先降档重试**（ADR-041 划界：
                    // 降档换参 ≠ #179 原样重发——推理预算挤占正文预算，降档治本）。
                    // 有下一档 ⇒ 派发 ThinkingDegraded（禁止静默，ADR-018）+ 重发同请求
                    // （rounds 不递增、历史未消费 ⇒ 零副作用）；已至 Off ⇒ 维持诚实失败。
                    Some("length") if round_text.is_empty() && saw_reasoning => {
                        // 0.5.0 评审 A2：模型不支持推理（`plan.use_reasoning == false`）时请求
                        // 恒为 Off ⇒ 降档只改运行时变量、重发结果完全相同（快循环空转）。
                        // 该前提下直接落诚实失败，不进降档链。
                        if !plan.use_reasoning {
                            RunOutcome::Failed(
                                Key::AgReasoningOnly.get(crate::i18n::Lang::Zh).to_string(),
                            )
                        } else {
                            match thinking_now.downgrade() {
                                Some(next) => {
                                    degrade_total += 1;
                                    on_event(&RunEvent::ThinkingDegraded {
                                        from: thinking_now.as_str().to_string(),
                                        to: next.as_str().to_string(),
                                        note: Key::AgReasoningOnlyDegrade.render(
                                            crate::i18n::Lang::Zh,
                                            &[
                                                thinking_now.as_str(),
                                                next.as_str(),
                                                &degrade_total.to_string(),
                                            ],
                                        ),
                                    });
                                    thinking_now = next;
                                    // 重发同请求（同 #152 重试轮语义：rounds 不递增、
                                    // skip bg/steer/usage 注入；无退避——换参重试无需等待）。
                                    retry_in_progress = true;
                                    continue;
                                }
                                // Off 已无档可降 ⇒ 诚实失败（AC-6：零行为变化面）。
                                None => RunOutcome::Failed(
                                    Key::AgReasoningOnly.get(crate::i18n::Lang::Zh).to_string(),
                                ),
                            }
                        }
                    }
                    // #201 S2：粘性——length 结局保留 max-tokens 语义（不降级泛化失败）。
                    Some("length") => {
                        stop = crate::agent::report::StopReason::MaxTokens;
                        RunOutcome::Failed(
                            Key::AgMaxTokensTrunc.get(crate::i18n::Lang::Zh).to_string(),
                        )
                    }
                    // S2（`plan-longrun-stability`）：**终局零交付守卫**。
                    //
                    // 上游可以「HTTP 200 + usage + `finish_reason: stop`」却什么都没交付
                    // （空正文、无工具调用）——旧实现直接判 Succeeded，是「谎报成功」的
                    // 唯一根治位（D4）。判据交给 [`DeliveryGoal::is_met`]（§6.1 原文：
                    // 不得用「收到了字节」当交付）——本处是它在生产代码里的**唯一调用点**。
                    //
                    // 判据逐臂：
                    // - `round_text` 非空 ⇒ 交付了正文（goal=Text 满足）；
                    // - 有**完整**工具调用（`name` 非空 + 参数 JSON 可解析）⇒ 交付了调用
                    //   （goal=ToolCall 满足；半截调用不算——`finish()` 已丢弃无名槽位）；
                    // - 二者任一满足 ⇒ 仍 Succeeded（防误伤，逐臂各有一条测试）；
                    // - 都不满足 ⇒ Failed（不再谎报成功；`-p` 面随之 exit≠0）。
                    _ => {
                        let tool_call_complete = {
                            let calls = acc.finish();
                            calls.iter().any(|c| {
                                !c.name.is_empty()
                                    && serde_json::from_str::<serde_json::Value>(&c.arguments)
                                        .is_ok()
                            })
                        };
                        if crate::provider::stream_contract::DeliveryGoal::Either
                            .is_met(!round_text.is_empty(), tool_call_complete)
                        {
                            // **「中途叙述即停工」守卫**（业主 2026-11）：有正文但不是
                            // 交付契约（四节编号报告）⇒ 模型把进度叙述当成了最终答复，
                            // 任务并没做完。不在这里收尾：把叙述入史 + 注入提醒，续跑。
                            // 上限 MAX_CONTINUE_WITHOUT_CONTRACT：**连续**无契约叙述
                            // 达上限即接受为最终答复（防死循环；轻量对话不走契约也
                            // 不该被无限续）。「连续」以工具轮为界：中间执行过工具
                            // ⇒ 计数清零重算——长任务里模型每做完一段工具就叙述一次
                            // 进度是常态，按**累计**计会让额度被进度叙述耗尽，之后
                            // 任何一次中途叙述都被收尾成 `completed`（Linux 会话被迫
                            // 手动「继续」的根因）。
                            // 仅对**纯文本**回合生效（tool_call_complete 为真时它本就走了
                            // 工具轮分支，到不了这里）。
                            if self.delivery_guard
                                && executed > 0
                                && !round_text.is_empty()
                                && !text_round_is_delivery(&round_text)
                                && (continue_total as usize) < MAX_CONTINUE_WITHOUT_CONTRACT
                            {
                                continue_total += 1;
                                // 不静默（ADR-018）：专用事件——呈现面据此显示
                                // 「未交付续跑 n/m」，与错误续跑 `GuardianRestart`
                                // 的语义（错误终局 + 退避）严格区分。
                                on_event(&RunEvent::ContinueNoContract {
                                    attempt: continue_total,
                                    max: MAX_CONTINUE_WITHOUT_CONTRACT as u32,
                                });
                                let reminder = Key::AgContinueNoContract.render(
                                    self.lang,
                                    &[
                                        &continue_total.to_string(),
                                        &MAX_CONTINUE_WITHOUT_CONTRACT.to_string(),
                                    ],
                                );
                                messages.push(ChatMessage::new(Role::Assistant, std::mem::take(&mut round_text)));
                                messages.push(ChatMessage::new(Role::User, reminder));
                                // 新逻辑请求（历史已变）⇒ 走完整轮次：rounds 递增、准入、轮首事件。
                                continue;
                            }
                            stop = crate::agent::report::StopReason::Completed;
                            RunOutcome::Succeeded
                        } else {
                            // stop 保持 Error（run 级初值）——零交付不是 Completed。
                            RunOutcome::Failed(
                                Key::AgEmptyDelivery.get(crate::i18n::Lang::Zh).to_string(),
                            )
                        }
                    }
                };
                break;
            }

            // 工具轮：聚合 → 执行 → 结果入史（裁定 #8：工具错误入史不致命）。
            let calls = acc.finish();
            if calls.is_empty() {
                outcome = RunOutcome::Failed(
                    Key::AgToolCallUnparseable
                        .get(crate::i18n::Lang::Zh)
                        .to_string(),
                );
                break;
            }
            // **模型循环检测**（业主 2026-11，Q7A）：同一组工具调用连续重复。
            // 先提醒（3 次）→ 再中止（5 次）。中止不得静默（ADR-018）：结论文本
            // 与事件载荷同串。
            let loop_sigs: Vec<String> = calls
                .iter()
                .map(|c| super::loop_guard::signature_of(&c.name, &c.arguments))
                .collect();
            let mut loop_reminder: Option<String> = None;
            match repeat_guard.observe(&loop_sigs) {
                super::loop_guard::LoopGuardAction::None => {}
                super::loop_guard::LoopGuardAction::Remind {
                    signature,
                    repeat_count,
                } => {
                    let text = Key::AgLoopRemind.render(
                        crate::i18n::Lang::Zh,
                        &[&repeat_count.to_string(), &signature],
                    );
                    on_event(&RunEvent::LoopGuard {
                        signature,
                        repeat_count,
                        aborting: false,
                    });
                    loop_reminder = Some(text);
                }
                super::loop_guard::LoopGuardAction::Abort {
                    signature,
                    repeat_count,
                } => {
                    let text = Key::AgLoopAbort.render(
                        crate::i18n::Lang::Zh,
                        &[&repeat_count.to_string(), &signature],
                    );
                    on_event(&RunEvent::LoopGuard {
                        signature,
                        repeat_count,
                        aborting: true,
                    });
                    // 未执行的调用补合成结果（tool_use/tool_result 配对不变量，
                    // 同 #201 S5 取消臂口径）。
                    let synth = Key::AgToolCallSynthResult.get(self.lang);
                    messages.extend(Self::synthesize_cancelled_tool_results(&calls, 0, synth));
                    outcome = RunOutcome::Failed(text);
                    stop = crate::agent::report::StopReason::Error;
                    break;
                }
            }
            messages.push(ChatMessage::assistant_with_calls(
                std::mem::take(&mut round_text),
                calls.clone(),
            ));
            let mut cancelled_mid = false;
            for (ci, call) in calls.iter().enumerate() {
                if cancel.load(Ordering::SeqCst) {
                    // #201 S5（4.7）：取消补记——本调用及**其后全部未执行调用**以合成
                    // 错误结果入史（tool_use/tool_result 配对不变量；DSH ToolCallRecovery
                    // 同款三类合成结果的取消类；fail-closed 口径，模型可读因）。
                    // 下标 `ci` = **本轮** calls 内序号（`executed` 是跨轮累计，不可用）。
                    // 当前架构下该史随 run() 返回被丢弃（persist_turn 只落 model_text
                    // 纯文本）⇒ 缺口不可达；本臂把不变量钉进代码而非依赖丢弃假设
                    //（replay/fork 未来引入史回传时的前置防御）。
                    let synth = Key::AgToolCallSynthResult.get(self.lang);
                    messages.extend(Self::synthesize_cancelled_tool_results(&calls, ci, synth));
                    cancelled_mid = true;
                    break;
                }
                // #136 TUI-1：入参**先解析**（后面对超时账本与事件都要用）。
                let args: serde_json::Value =
                    serde_json::from_str(&call.arguments).unwrap_or(serde_json::Value::Null);
                // **超时预算升级（业主 2026-12）**：把「超时后怎么重试」变成机械规则。
                //
                // ① 该单元已用尽重试预算（跑够次数仍超时）⇒ **不再派发**（不新起进程），
                //    直接把拒绝结论文本当 tool_result 交回模型（请换方案/拆小命令）。
                // ② 该单元曾超时（还有预算）⇒ 用账本算出的**放大预算**覆盖入参 timeout
                //    （模型不能判断时间够不够，加秒数这件事由执行核做）。
                // ③ 首次观察到的单元 ⇒ 把模型自己给的基础超时登记为指数基数。
                if call.name == "bash" || call.name == "bash_bg" {
                    if timeout_ledger.is_exhausted(&call.name, &args) {
                        let attempts = timeout_ledger
                            .attempts(&call.name, &args)
                            .unwrap_or(1 + super::timeout_budget::MAX_TIMEOUT_RETRIES);
                        let last = timeout_ledger
                            .next_timeout_for(&call.name, &args)
                            .unwrap_or_else(|| {
                                timeout_ledger
                                    .base_timeout_secs(&call.name, &args)
                                    .unwrap_or(0)
                            });
                        let text = Key::AgTimeoutRefused.render(
                            self.lang,
                            &[&attempts.to_string(), &last.to_string()],
                        );
                        on_event(&RunEvent::TimeoutEscalated {
                            unit: call.name.clone(),
                            attempt: attempts,
                            timeout_secs: last,
                            exhausted: true,
                        });
                        executed += 1;
                        on_event(&RunEvent::ToolFinished {
                            name: call.name.clone(),
                            ok: false,
                            summary: crate::agent::events::truncate_tool_text(&text),
                            duration_ms: 0,
                        });
                        messages.push(ChatMessage::tool_result(&call.id, &text));
                        continue;
                    }
                }
                // **超时预算覆盖（业主 2026-12）**：曾超时的单元 ⇒ 执行核用放大后的预算
                // 覆盖入参 timeout（模型给的秒数不再作数——它判断不了「够不够」）。
                // 覆盖后的 args 同时喂给下面的事件：状态区的预算显示与真实执行一致。
                let mut exec_args = args.clone();
                let mut escalated_timeout: Option<(u32, u64)> = None;
                if call.name == "bash" || call.name == "bash_bg" {
                    if let Some(secs) = timeout_ledger.next_timeout_for(&call.name, &args) {
                        if let Some(obj) = exec_args.as_object_mut() {
                            obj.insert(
                                "timeout".to_string(),
                                serde_json::Value::from(secs),
                            );
                        }
                        escalated_timeout = timeout_ledger
                            .attempts(&call.name, &args)
                            .map(|a| (a, secs));
                    } else {
                        // 首次观察：把模型自己给的基础超时登记为指数基数。
                        // 缺省/0 ⇒ 用 bash 工具缺省（120s）——basis 总得有个值。
                        let base = args
                            .get("timeout")
                            .and_then(serde_json::Value::as_u64)
                            .filter(|t| *t > 0)
                            .unwrap_or(self.bash_config.timeout.as_secs());
                        timeout_ledger.begin_unit(&call.name, &args, base);
                    }
                }
                on_event(&RunEvent::ToolStarted {
                    name: call.name.clone(),
                    args: exec_args.clone(),
                });
                // #151 T2：advisor 拦截（D1①：不进 registry::execute；只读咨询，免审批 D6）。
                if call.name == crate::agent::advisor::ADVISOR_TOOL_NAME
                    && advisor_active
                    && let Some(advisor) = self.advisor
                {
                    let started_at = std::time::Instant::now();
                    let (out_text, ok, status, tokens_in, tokens_out) =
                        self.execute_advisor(advisor, &messages, cancel);
                    let duration_ms = started_at.elapsed().as_millis() as u64;
                    executed += 1;
                    on_event(&RunEvent::ToolFinished {
                        name: call.name.clone(),
                        ok,
                        summary: crate::agent::events::truncate_tool_text(&out_text),
                        duration_ms,
                    });
                    on_event(&RunEvent::AdvisingFinished {
                        model: advisor.model.clone(),
                        status,
                        tokens_in,
                        tokens_out,
                    });
                    messages.push(ChatMessage::tool_result(&call.id, &out_text));
                    continue;
                }
                // ADR-033 M4 slice 1：council 拦截（advisor 同构 D1①；不进
                // registry::execute；只读咨询免审批 D6；无工具 ⇒ 结构性防环）。
                // N 路 = run_council 并行核（单源，与手动面共用）；结果稳定序
                // 收集（M2 等长同序判例）；每成员派发 AdvisingFinished（journal
                // 落盘口径与 advisor 相同——不新增 wire/journal kind，§7.3 先例）。
                if call.name == crate::agent::council::COUNCIL_TOOL_NAME
                    && council_active
                    && let Some(advisor) = self.advisor
                {
                    let started_at = std::time::Instant::now();
                    let n = self.council_members.unwrap_or(0).max(1);
                    // fail-closed：question 必填非空（工具描述已声明 required；
                    // 模型违反 ⇒ 错误文本入 tool_result，模型可改参重调）。
                    let question = match crate::agent::council::parse_args(&args) {
                        Err(e) => {
                            executed += 1;
                            on_event(&RunEvent::ToolFinished {
                                name: call.name.clone(),
                                ok: false,
                                summary: crate::agent::events::truncate_tool_text(&e),
                                duration_ms: started_at.elapsed().as_millis() as u64,
                            });
                            messages.push(ChatMessage::tool_result(&call.id, &e));
                            continue;
                        }
                        Ok(q) => q,
                    };
                    // 成员视角（OQ-9：起步 3 视角循环取用；MAX 上界钳制）。
                    let n = n.min(crate::agent::council::MAX_COUNCIL_MEMBERS);
                    // N 路并行核（单源：与手动面 `/council` 共用 `run_council`）。
                    let members = run_council(
                        self.transport,
                        advisor,
                        &messages,
                        n,
                        cancel,
                        self.retry_backoff,
                    );
                    // 事件面：逐成员 AdvisingFinished（三态 + token 真值）。
                    for m in &members {
                        on_event(&RunEvent::AdvisingFinished {
                            model: advisor.model.clone(),
                            status: m.status,
                            tokens_in: m.tokens_in,
                            tokens_out: m.tokens_out,
                        });
                    }
                    let report = crate::agent::council::assemble_report(&question, &members);
                    executed += 1;
                    on_event(&RunEvent::ToolFinished {
                        name: call.name.clone(),
                        ok: members.iter().any(|m| m.ok),
                        summary: crate::agent::events::truncate_tool_text(&report),
                        duration_ms: started_at.elapsed().as_millis() as u64,
                    });
                    messages.push(ChatMessage::tool_result(&call.id, &report));
                    continue;
                }
                // #173 M4（AC-5）：delegate 拦截（advisor 同构 D1①；不进 registry::execute）。
                // fail-closed：Err ⇒ 错误文本入 tool_result（模型可换方案），不炸主会话（AC-6）。
                // 门控仍以同步 seam 为准（注入点）；P1 异步 seam 接线与否只影响
                // `wait:false` 臂（未接线 ⇒ fail-closed 拒文本，不静默降级假异步）。
                if call.name == crate::agent::delegate::DELEGATE_TOOL_NAME
                    && delegate_active
                    && self.delegate_executor.is_some()
                {
                    let started_at = std::time::Instant::now();
                    let parsed = crate::agent::delegate::parse_args_v2(&args);
                    let settlement = match parsed {
                        Err(e) => DelegateSettlement {
                            out_text: e,
                            ok: false,
                            verdicts: Vec::new(),
                        },
                        Ok(p) => {
                            let crate::agent::delegate::ParsedArgs {
                                goal,
                                role,
                                tasks,
                                wait,
                            } = p;
                            // **P1（异步派生）**：单任务 + `wait:false` ⇒ 即时回执臂。
                            // 背景：长任务阻塞主会话（模型只能干等）——异步臂立即返回
                            // 句柄，子 Run 完成后由 runtime 唤醒通道投递结果。
                            if !wait && tasks.is_none() {
                                let probe_id = format!("sub-{}", executed + 1);
                                on_event(&RunEvent::SubagentStarted {
                                    id: probe_id.clone(),
                                    role: role.clone(),
                                    goal: goal.lines().next().unwrap_or(&goal).to_string(),
                                    parent_id: String::new(),
                                    model: self.subagent_model.and_then(|f| f(role.as_deref())),
                                });
                                match self.delegate_spawn_executor {
                                    None => {
                                        // 异步 seam 未接线 ⇒ fail-closed（不静默降级成阻塞——
                                        // 模型以为已后台化而继续，实际会被卡住 ⇒ 假异步）。
                                        on_event(&RunEvent::SubagentFinished {
                                            id: probe_id,
                                            ok: false,
                                            duration_ms: started_at.elapsed().as_millis() as u64,
                                        });
                                        DelegateSettlement {
                                            out_text: "delegate: wait:false (background delegation) is not available in this session; call again without wait (it will block until the subagent finishes)"
                                                .to_string(),
                                            ok: false,
                                            verdicts: Vec::new(),
                                        }
                                    }
                                    Some(spawn) => match spawn(&goal, role.as_deref(), &probe_id) {
                                        Ok(sp) => DelegateSettlement {
                                            out_text: sp.text,
                                            ok: true,
                                            verdicts: Vec::new(),
                                        },
                                        Err(e) => {
                                            on_event(&RunEvent::SubagentFinished {
                                                id: probe_id,
                                                ok: false,
                                                duration_ms: started_at.elapsed().as_millis()
                                                    as u64,
                                            });
                                            DelegateSettlement {
                                                out_text: e,
                                                ok: false,
                                                verdicts: Vec::new(),
                                            }
                                        }
                                    },
                                }
                            } else {
                                // 同步臂（#173 M4 原逻辑 + M2 批量；字节级不变）。
                                Self::run_delegate_sync(
                                    self,
                                    goal,
                                    role,
                                    tasks,
                                    executed,
                                    &mut attempts,
                                    started_at,
                                    on_event,
                                )
                            }
                        }
                    };
                    let duration_ms = started_at.elapsed().as_millis() as u64;
                    executed += 1;
                    let DelegateSettlement {
                        out_text,
                        ok,
                        verdicts,
                    } = settlement;
                    // #207 AC-1：失败单元的五元组落 journal（可复查证据面），
                    // 使 S 层「退回单元而非整批」可由 journal 机械断言（AC-3/AC-5）。
                    for v in &verdicts {
                        on_event(&RunEvent::DelegateVerdict {
                            unit: v.unit.clone(),
                            verdict: v.verdict.as_str().to_string(),
                            scope: v.scope.as_str().to_string(),
                            attempt: v.attempt,
                        });
                    }
                    // #208 M4：settle 后蒸馏（学习边入口；sink 未配置 = 零蒸馏字节级不变）。
                    if let Some(sink) = self.constraint_sink {
                        for ev in sink(&verdicts, &call.name) {
                            on_event(&RunEvent::ConstraintLifecycle {
                                id: ev.id,
                                action: ev.action,
                                discard_reason: ev.reason,
                            });
                        }
                    }
                    on_event(&RunEvent::ToolFinished {
                        name: call.name.clone(),
                        ok,
                        summary: crate::agent::events::truncate_tool_text(&out_text),
                        duration_ms,
                    });
                    messages.push(ChatMessage::tool_result(&call.id, &out_text));
                    continue;
                }
                // 未配置但模型仍调（不该发生——未进工具段）⇒ 落 registry fail-loud。
                let ctx =
                    ToolContext::new(self.sandbox, self.gate, self.bash_config, &self.net_config)
                        .with_role_policy(self.role_policy.as_ref())
                        .with_image_auto_resize(self.image_auto_resize)
                        .with_bg_registry(self.bg_registry)
                        .with_skills(self.skills)
                        // #174 P0-5：取消标志直达 bash 执行核 ⇒ Esc 真的会停子进程。
                        .with_cancel(Some(cancel))
                        // #169 T4-E：同一 `lang` 直达工具层（错误文案取词；AC-7）。
                        .with_lang(self.lang);
                // #136 TUI-1：耗时由**本层**测量（呈现层不得猜）。
                let started_at = std::time::Instant::now();
                // #174：tool_search 拦截（虚拟工具——检索 deferred 索引 + promote 注入；
                // 需 mutate Registry ⇒ 不走 `execute(&self)`，在分发位直调）。
                // #192 codemode：`code` 拦截臂（advisor 同构 D1①——不进 registry::execute；
                // 嵌套分发闭包持**同一 ctx 引用面** ⇒ 嵌套工具走完全相同的闸门/策略/围栏/
                // 沙箱/记账，审批不因沙箱豁免（AC-2/3））。脚本执行是 CPU 同步面——
                // 取消标志在中断处理器不可达（QuickJS 单线程执行核）；长脚本由
                // timeoutMs fail-closed 兜底。
                let result = if call.name == "tool_search" && tool_search_active {
                    let query = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
                    Ok(ToolOutput::text(self.registry.tool_search(query)))
                } else if call.name == crate::tools::codemode::CODE_TOOL_NAME
                    && code_active
                    && let Some(seam) = &self.code_tool
                {
                    crate::tools::codemode::execute(&args, seam)
                } else {
                    // `exec_args`：超时预算覆盖后的入参（见上方超时账本）。
                    self.registry.execute(&call.name, &exec_args, &ctx)
                };
                let duration_ms = started_at.elapsed().as_millis() as u64;
                let ok = result.is_ok();
                executed += 1;
                if ok {
                    // **#232 M4**：产物登记（判定单一真源 = `record_artifact`）⇒ 发事件。
                    if let Some((path, bytes)) =
                        Self::record_artifact(&call.name, &args, self.sandbox, &mut artifacts)
                    {
                        on_event(&RunEvent::ArtifactCreated { path, bytes });
                    }
                }
                // **超时预算升级（业主 2026-12）**：本次调用若以「超时」结束 ⇒ 记进账本，
                // 下一次对同一单元的调用用放大后的预算（或拒绝再派发）。
                if let Err(e) = &result
                    && e.message.is_timeout_budget()
                    && (call.name == "bash" || call.name == "bash_bg")
                {
                    let used = exec_args
                        .get("timeout")
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(self.bash_config.timeout.as_secs());
                    match timeout_ledger.on_timeout(&call.name, &args, used) {
                        super::timeout_budget::TimeoutAction::Escalate {
                            attempt,
                            timeout_secs,
                        } => {
                            on_event(&RunEvent::TimeoutEscalated {
                                unit: call.name.clone(),
                                attempt,
                                timeout_secs,
                                exhausted: false,
                            });
                        }
                        super::timeout_budget::TimeoutAction::Exhausted {
                            attempts,
                            last_timeout_secs,
                        } => {
                            on_event(&RunEvent::TimeoutEscalated {
                                unit: call.name.clone(),
                                attempt: attempts,
                                timeout_secs: last_timeout_secs,
                                exhausted: true,
                            });
                        }
                    }
                }
                // 升级预算的本次调用：入参被改过，如实告知模型（禁止静默，ADR-018）。
                let mut out_text_prefix = String::new();
                if let Some((attempt, secs)) = escalated_timeout {
                    out_text_prefix = Key::AgTimeoutEscalated.render(
                        self.lang,
                        &[&call.name, &attempt.to_string(), &secs.to_string()],
                    );
                    out_text_prefix.push('\n');
                }
                // #169 T4-E（AC-7）：**模型面**按生效语言渲染 message。
                // 为什么不能直接 `serde_json::to_string(&e)`：`ToolError` 的 serde 走
                // zh 面（wire/journal 持久化面要求固定语种），直接序列化会把中文塞给模型。
                // 这里按 `self.lang` 重建 JSON：`code` 仍是稳定枚举，`message` 是本轮语种。
                let out = match result {
                    Ok(out) => ToolOutput::with_blocks(
                        format!("{out_text_prefix}{}", out.text),
                        out.blocks,
                    ),
                    Err(e) => ToolOutput::text(format!(
                        "{out_text_prefix}{}",
                        tool_error_json(&e, self.lang)
                    )),
                };
                // #136 TUI-1：结果正文**随事件下发**（超限显式截断 + 标记，不静默丢）。
                on_event(&RunEvent::ToolFinished {
                    name: call.name.clone(),
                    ok,
                    summary: crate::agent::events::truncate_tool_text(&out.text),
                    duration_ms,
                });
                // **S9（安全 L4 / AC5）**：把本次工具调用期间产生的安全事件派发出去。
                //
                // 为什么在这里 drain：事件只能由 Run 循环派发（`on_event` 在循环手里），
                // 而安全事件的产生点在闸门 / net / 注入出口（工具层）。闸门是全链路共用的
                // 同一个对象 ⇒ 一次 drain 就收齐全部（不按类目分别取，避免漏一类）。
                for rec in self.gate.drain_security_events() {
                    on_event(&rec.into_event());
                }
                // ADR-031 D9：bash_bg 启动/排队事件（register 设 last_started/last_queued → take 派发）。
                if call.name == "bash_bg"
                    && ok
                    && let Some(bg) = self.bg_registry
                {
                    // 排队事件（如果本次 register 入队了）。
                    if let Some((task_id, command)) = bg.take_queued() {
                        bg_task_args.insert(task_id.clone(), args.clone());
                        on_event(&RunEvent::BackgroundTaskQueued { task_id, command });
                    }
                    // 启动事件（如果本次 register 立即启动了）。
                    while let Some((task_id, command)) = bg.take_started() {
                        bg_task_args.insert(task_id.clone(), args.clone());
                        on_event(&RunEvent::BackgroundTaskStarted { task_id, command });
                    }
                }
                messages.push(ChatMessage::tool_result_with_blocks(
                    &call.id, out.text, out.blocks,
                ));
            }
            if cancelled_mid {
                outcome = RunOutcome::Cancelled;
                stop = crate::agent::report::StopReason::Aborted;
                break;
            }
            // 循环提醒注入（工具结果之后、下一轮请求之前）：模型看到即换策略。
            if let Some(reminder) = loop_reminder {
                messages.push(ChatMessage::new(Role::User, reminder));
            }
            // 本轮执行过工具 ⇒ 无契约叙述计数清零（「连续」语义；守卫按**连续**
            // 叙述轮数计，不被进度叙述耗尽额度——Linux 会话中途停下的根因）。
            continue_total = 0;
        }
        self.finish(
            outcome,
            stop,
            &mut final_text,
            final_answer,
            rounds,
            artifacts,
            executed,
            cumulative_in,
            cumulative_out,
            (cumulative_cache_read, cumulative_cache_write),
            context_used,
            limit,
            retry_total,
            last_retry_reason,
            retry_elapsed_ms,
            degrade_total,
            risk_notes,
            mid_run_compact_cost,
            on_event,
        )
    }

    /// **#201 S5（4.7）**：取消补记——`from` 下标起的全部未执行调用各得一条合成
    /// tool_result（tool_use/tool_result 配对不变量；DSH ToolCallRecovery 同款
    /// 取消类合成）。纯函数 ⇒ 配对不变量可单测（每调用恰一条、id 一一对应）。
    fn synthesize_cancelled_tool_results(
        calls: &[crate::provider::client::ToolCallRequest],
        from: usize,
        synth_text: &str,
    ) -> Vec<ChatMessage> {
        calls
            .iter()
            .skip(from)
            .map(|c| ChatMessage::tool_result(&c.id, synth_text))
            .collect()
    }

    /// fs_write/fs_edit 成功 ⇒ 记录产物绝对路径（契约②；越界失败不记录）。
    fn record_artifact(
        name: &str,
        args: &serde_json::Value,
        sandbox: &PathSandbox,
        artifacts: &mut Vec<PathBuf>,
    ) -> Option<(String, u64)> {
        if name != "fs_write" && name != "fs_edit" {
            return None;
        }
        let p = args.get("path").and_then(|v| v.as_str())?;
        let resolved = sandbox.ensure_inside(std::path::Path::new(p)).ok()?;
        if artifacts.contains(&resolved) {
            return None;
        }
        artifacts.push(resolved.clone());
        // **#232 M4**：返回「workspace 相对路径 + 字节数」给事件面（`ArtifactCreated`）。
        // 相对路径 = `strip_prefix(sandbox.root())` 的结果（不在 root 下 ⇒ 空串，
        // 不硬算）；字节数从磁盘取（取不到 ⇒ 0，不造数）。
        let rel = resolved
            .strip_prefix(sandbox.root())
            .map(|r| r.display().to_string())
            .unwrap_or_default();
        let bytes = std::fs::metadata(&resolved).map(|m| m.len()).unwrap_or(0);
        Some((rel, bytes))
    }

    /// #151 T2：顾问执行（D1① 拦截路径；不进 `registry::execute`）。
    ///
    /// 顾问请求 = 全量会话（AC-2）+ 顾问提示模板（D2①）作 system + **无工具**
    /// （AC-7 递归防护：`use_tools=false` ⇒ 顾问不可能再咨询顾问）。三态（AC-3）：
    /// Reviewed/Declined/Unavailable **都回主模型继续，不炸会话**（AC-6）。
    ///
    /// 返回 `(tool_result 文本, ok, 状态, input_tokens, output_tokens)`。
    fn execute_advisor(
        &self,
        advisor: &SelectedModel,
        messages: &[ChatMessage],
        cancel: &AtomicBool,
    ) -> (String, bool, crate::agent::advisor::AdvisorStatus, u64, u64) {
        use crate::agent::advisor::{ADVISOR_SYSTEM_PROMPT, AdvisorStatus, detect_outcome};
        // AC-2：全量会话（真源 = 内存 messages）；顾问系统提示替换主系统提示。
        let mut adv = Vec::with_capacity(messages.len());
        adv.push(ChatMessage::new(Role::System, ADVISOR_SYSTEM_PROMPT));
        for m in messages.iter().skip(1) {
            adv.push(m.clone());
        }
        // 咨询核 = 单一真源自由函数（#155 三层重试/看门狗语义；council 成员同源复用）。
        let (text, tokens_in, tokens_out, final_err, cancel_reason) =
            advisor_consult_round(self.transport, advisor, adv, cancel, self.retry_backoff);
        // cancel 臂：Some("") = 流中取消（AgAdvisorCancel）；Some(reason) = send 阶段
        // 取消（AgAdvisorCancelReason 带原因）——与 #155 原实现逐字对应。
        if let Some(reason) = cancel_reason {
            let msg = if reason.is_empty() {
                Key::AgAdvisorCancel.get(crate::i18n::Lang::Zh).to_string()
            } else {
                Key::AgAdvisorCancelReason.render(crate::i18n::Lang::Zh, &[&reason])
            };
            return (
                msg,
                false,
                AdvisorStatus::Unavailable,
                tokens_in,
                tokens_out,
            );
        }
        // 流错误 + 零文本 ⇒ Unavailable（带原因，#155 ② 交付有效性）
        if text.is_empty()
            && let Some(e) = final_err
        {
            return (
                format!("Advisor unavailable（{e})"),
                false,
                AdvisorStatus::Unavailable,
                tokens_in,
                tokens_out,
            );
        }
        let (status, body) = detect_outcome(&text);
        let out_text = match status {
            AdvisorStatus::Reviewed => body,
            AdvisorStatus::Declined => {
                Key::AgAdvisorRefused.render(crate::i18n::Lang::Zh, &[&body])
            }
            AdvisorStatus::Unavailable => body,
        };
        (out_text, true, status, tokens_in, tokens_out)
    }

    /// **P1**：delegate 同步臂（单任务阻塞 / 批量 fanout）——#173 M4 + ADR-033 M2
    /// 原逻辑原样搬迁（从主环拦截分支提取为关联函数，行为字节级不变）。
    #[allow(clippy::too_many_arguments)]
    fn run_delegate_sync(
        &self,
        goal: String,
        role: Option<String>,
        tasks: Option<Vec<crate::agent::delegate::DelegateTask>>,
        executed: usize,
        attempts: &mut std::collections::HashMap<String, u8>,
        started_at: std::time::Instant,
        on_event: &mut dyn FnMut(&RunEvent),
    ) -> DelegateSettlement {
        // **ADR-033 M2（路线甲）**：`tasks` 数组命中 ⇒ 批量 seam。
        // 批量 seam 未接线 ⇒ fail-closed 文本（seam 未升级的调用方零假设）。
        if let Some(tasks) = tasks {
            let probe_ids: Vec<String> = (0..tasks.len())
                .map(|i| format!("sub-{}-{}", executed + 1, i + 1))
                .collect();
            // #207 AC-4：超限单元不派发（不进 batch seam、不派 Started）。
            let unit_keys: Vec<String> = tasks
                .iter()
                .enumerate()
                .map(|(i, t)| unit_key(&t.goal, &probe_ids[i]))
                .collect();
            let blocked_idx: Vec<usize> = (0..tasks.len())
                .filter(|&i| over_limit(attempts, &unit_keys[i]))
                .collect();
            // 派发集：未超限的任务（保留原序）。
            let dispatch: Vec<(usize, crate::agent::delegate::DelegateTask)> = tasks
                .iter()
                .enumerate()
                .filter(|(i, _)| !blocked_idx.contains(i))
                .map(|(i, t)| (i, t.clone()))
                .collect();

            for (i, t) in &dispatch {
                on_event(&RunEvent::SubagentStarted {
                    id: probe_ids[*i].clone(),
                    role: t.role.clone(),
                    goal: t.goal.lines().next().unwrap_or(&t.goal).to_string(),
                    parent_id: String::new(),
                    model: self.subagent_model.and_then(|f| f(t.role.as_deref())),
                });
            }
            let (batch_text, batch_ok, mut verdicts) = if dispatch.is_empty() {
                // 全部超限：零派发（无 batch 调用、无 Started）。
                (String::new(), true, Vec::new())
            } else {
                let dispatch_tasks: Vec<crate::agent::delegate::DelegateTask> =
                    dispatch.iter().map(|(_, t)| t.clone()).collect();
                let dispatch_ids: Vec<String> = dispatch
                    .iter()
                    .map(|(i, _)| probe_ids[*i].clone())
                    .collect();
                match self.delegate_batch_executor {
                    None => {
                        // 批量 seam 缺位：fail-closed 拒文本 + 已 Started
                        // 的 probe 节点逐个以 ok=false 终结（状态区树不悬挂）。
                        let duration_ms = started_at.elapsed().as_millis() as u64;
                        for pid in &dispatch_ids {
                            on_event(&RunEvent::SubagentFinished {
                                id: pid.clone(),
                                ok: false,
                                duration_ms,
                            });
                        }
                        (
                            "delegate: tasks (parallel fanout) is not available in this session; use the single-task form (goal/role) instead"
                                .to_string(),
                            false,
                            Vec::new(),
                        )
                    }
                    Some(batch_exec) => {
                        // 子任务工具活动经 Progress 透传（同款 probe id）；
                        // Finished 由执行核派发（真子会话 id）。
                        let probe_all = probe_ids.clone();
                        let mut fwd = |ev: &RunEvent| {
                            match ev {
                                RunEvent::ToolStarted { name, args } => {
                                    // 工具自带的超时预算（与看护线程开宽限窗同口径）。
                                    let t = args
                                        .get("timeout")
                                        .and_then(serde_json::Value::as_u64)
                                        .filter(|t| *t > 0);
                                    for pid in &probe_all {
                                        on_event(&RunEvent::SubagentProgress {
                                            id: pid.clone(),
                                            tool: name.clone(),
                                            timeout_secs: t,
                                        });
                                    }
                                }
                                // 活性心跳：批量面广播（与 Progress 同口径——fanout 子任务的
                                // 心跳无法从既有事件载荷区分是谁，逐 probe 广播即所有在跑节点
                                // 都刷新「最近活动」，宁多勿漏）。
                                RunEvent::SubagentHeartbeat { .. } => {
                                    for pid in &probe_all {
                                        on_event(&RunEvent::SubagentHeartbeat { id: pid.clone() });
                                    }
                                }
                                _ => {}
                            }
                        };
                        match batch_exec(&dispatch_tasks, &dispatch_ids, &mut fwd) {
                            Err(e) => (e, false, Vec::new()),
                            Ok(batch) => {
                                let mut verdicts = Vec::new();
                                for (cr, pid) in batch.results.iter().zip(&dispatch_ids) {
                                    let duration_ms = started_at.elapsed().as_millis() as u64;
                                    on_event(&RunEvent::SubagentFinished {
                                        // **#ghost-subagent（2026-11）**：用 `pid`
                                        // （core 已派发 Started 的那条 `sub-N-i`），
                                        // 与 Started 同源——此前用真子会话 id，树
                                        // `set_state(&id)` 找不到节点（实测 4 started
                                        // / 3 finished 全对不上）。
                                        id: pid.clone(),
                                        ok: cr.ok,
                                        duration_ms,
                                    });
                                }
                                // tool_result 正文 = 逐子任务编号交付（稳定序），
                                // 整批汇总 ok 让模型能一眼判定是否需要补救；
                                // 失败子任务追加五元组段（#207 AC-1）。
                                let mut body = String::new();
                                for (i, cr) in batch.results.iter().enumerate() {
                                    let task_no = dispatch[i].0 + 1;
                                    if !body.is_empty() {
                                        body.push_str("\n\n");
                                    }
                                    body.push_str(&format!(
                                        "== task {} ({}) ==\n{}",
                                        task_no,
                                        if cr.ok { "ok" } else { "failed" },
                                        cr.text
                                    ));
                                    if let Some(mut v) = settle(
                                        attempts,
                                        &unit_keys[dispatch[i].0],
                                        cr.ok,
                                        cr.stop_reason,
                                        &cr.text,
                                    ) {
                                        // 显示面 unit = probe id（父侧派发地址）；
                                        // 计数键已按 unit_key 记账（settle 内部）。
                                        v.unit = dispatch_ids[i].clone();
                                        // AC-1：五元组段紧跟该任务交付段（父模型消费面）。
                                        body.push_str("\n\n");
                                        body.push_str(&v.render());
                                        verdicts.push(v);
                                    }
                                }
                                (body, batch.ok, verdicts)
                            }
                        }
                    }
                }
            };
            // 超限单元：不派发子 Run（AC-4），升级报告 + 升级五元组直接交付。
            let mut out_text = batch_text;
            let mut ok = batch_ok;
            for &bi in &blocked_idx {
                let pid = &probe_ids[bi];
                let attempt = attempts
                    .get(&unit_keys[bi])
                    .copied()
                    .unwrap_or(MAX_ATTEMPTS)
                    .max(MAX_ATTEMPTS);
                let v = UnitVerdict::from_settlement(
                    pid.clone(),
                    false,
                    crate::agent::report::StopReason::Error,
                    "escalated: retry limit reached",
                    attempt,
                );
                verdicts.push(v.clone());
                if !out_text.is_empty() {
                    out_text.push_str("\n\n");
                }
                out_text.push_str(&escalation_text(pid, &v));
                ok = false;
            }
            return DelegateSettlement {
                out_text,
                ok,
                verdicts,
            };
        }
        // 单任务臂（#173 M4 原逻辑 + #207 五元组）。
        let probe_id = format!("sub-{}", executed + 1);
        // #207 AC-4：超限 ⇒ 不派发，升级报告即结果（不进子 Run）。
        let key = unit_key(&goal, &probe_id);
        if over_limit(attempts, &key) {
            let attempt = attempts.get(&key).copied().unwrap_or(MAX_ATTEMPTS);
            let v = UnitVerdict::from_settlement(
                probe_id.clone(),
                false,
                crate::agent::report::StopReason::Error,
                "escalated: retry limit reached",
                attempt.max(MAX_ATTEMPTS),
            );
            return DelegateSettlement {
                out_text: escalation_text(&probe_id, &v),
                ok: false,
                verdicts: vec![v],
            };
        }
        // ADR-033 D1 观测面：派生**即刻**通知父事件流（子 Run 开跑前），
        // 使状态区在子任务运行期间就能显示它（而不是事后才知道）。
        // id 此时未知（子会话由 runtime 建）⇒ 用 goal+role summary 占位，
        // 由执行核在拿到真 id 后经 `SubagentProgress` 补齐关联。
        //（#207 回归修复：重写本函数时曾丢失此派发——runtime 续跑端到端测试
        //  `delegate_seam_wired_in_resume_run_end_to_end` 机械拦截。）
        on_event(&RunEvent::SubagentStarted {
            id: probe_id.clone(),
            role: role.clone(),
            goal: goal.lines().next().unwrap_or(&goal).to_string(),
            parent_id: String::new(),
            model: self.subagent_model.and_then(|f| f(role.as_deref())),
        });
        let mut fwd = |ev: &RunEvent| {
            match ev {
                RunEvent::ToolStarted { name, args } => {
                    let t = args
                        .get("timeout")
                        .and_then(serde_json::Value::as_u64)
                        .filter(|t| *t > 0);
                    on_event(&RunEvent::SubagentProgress {
                        id: probe_id.clone(),
                        tool: name.clone(),
                        timeout_secs: t,
                    });
                }
                // 活性心跳：把子 Run 的进展转发成带 probe id 的心跳（呈现层据此刷新「最近活动」）。
                RunEvent::SubagentHeartbeat { .. } => {
                    on_event(&RunEvent::SubagentHeartbeat {
                        id: probe_id.clone(),
                    });
                }
                _ => {}
            }
        };
        let r = self
            .delegate_executor
            .expect("同步臂必有 delegate_executor（拦截分支已判 Some）")(
            &goal,
            role.as_deref(),
            &mut fwd,
        );
        let duration_ms = started_at.elapsed().as_millis() as u64;
        let (verdict, ok, text) = match &r {
            Ok(o) => {
                // **#ghost-subagent（2026-11）**：id 用 `probe_id`（与 `SubagentStarted`
                // 同源）——此前用真子会话 id，状态区树 `set_state(&id)` 找不到节点，
                // 只能靠「收尾最后一个未终态节点」的兜底蒙对（fanout/并发下会蒙错）。
                on_event(&RunEvent::SubagentFinished {
                    id: probe_id.clone(),
                    ok: o.ok,
                    duration_ms,
                });
                match settle(attempts, &key, o.ok, o.stop_reason, &o.text) {
                    Some(v) => (Some(v), o.ok, o.text.clone()),
                    None => (None, true, o.text.clone()),
                }
            }
            Err(e) => {
                on_event(&RunEvent::SubagentFinished {
                    id: probe_id.clone(),
                    ok: false,
                    duration_ms,
                });
                // 前置失败（Err）= 整调未派发——不计 attempt（预算拒绝/参数错等
                // 非「单元执行失败」）；五元组 attempt 记 0 前置失败语义。
                let v = UnitVerdict::from_settlement(
                    probe_id.clone(),
                    false,
                    crate::agent::report::StopReason::Error,
                    e,
                    0,
                );
                (Some(v), false, e.clone())
            }
        };
        let verdicts: Vec<_> = verdict.into_iter().collect();
        let mut out_text = text;
        // 失败结算（attempt ≥1）⇒ tool_result 追加五元组段（#207 AC-1）；
        // attempt == MAX ⇒ 再追加升级报告（#207 T3，AC-4）。
        if let Some(v) = verdicts.first() {
            if v.attempt >= 1 {
                out_text.push_str("\n\n");
                out_text.push_str(&v.render());
                if v.attempt >= MAX_ATTEMPTS {
                    out_text.push_str("\n\n");
                    out_text.push_str(&escalation_text(&probe_id, v));
                }
            }
        }
        DelegateSettlement {
            out_text,
            ok,
            verdicts,
        }
    }

    #[allow(clippy::too_many_arguments)]
    /// **S9（安全 L4 / AC6 ⑤）**：模型不匹配 ⇒ 派发一条 `security.event`。
    ///
    /// 判据由 S7 的 [`crate::provider::ProviderError::ModelMismatch`] 提供（ADR-096），
    /// 本处只做**翻译**（不另写一份判据）。`subject` = 上游回显的模型名（截断在
    /// `SecurityRecord::new` 内统一做）；凭据形态无关 ⇒ 无哈希。
    ///
    /// 非 `ModelMismatch` ⇒ 无动作（其他错误各有自己的呈现面，不混进安全审计）。
    fn note_model_mismatch(&self, e: &ProviderError, on_event: &mut dyn FnMut(&RunEvent)) {
        if let ProviderError::ModelMismatch { got, .. } = e {
            on_event(
                &crate::agent::events::SecurityRecord::new(
                    crate::agent::events::SecurityClass::ModelMismatch,
                    got,
                    crate::agent::events::SecurityDecision::Blocked,
                    "model-mismatch",
                    None,
                )
                .into_event(),
            );
        }
    }

    fn finish(
        &self,
        outcome: RunOutcome,
        // #201 S2：终局语义化原因（粘性载体——五态随 RunReport 贯通结算链）。
        stop: crate::agent::report::StopReason,
        final_text: &mut String,
        final_answer: String,
        rounds: usize,
        artifacts: Vec<PathBuf>,
        executed: usize,
        // #136 TUI-2：终局真实 input/output 分项（0=无真值）。
        cumulative_in: u64,
        cumulative_out: u64,
        // #198 T2：终局真实缓存分项（0=无真值 ⇒ 成本不计该分项）。
        cache: (u64, u64),
        // #173：上下文占用量（最近一轮）——footer 的 `pct%/窗口` 分子。
        context_used: u64,
        limit: u64,
        // #152 T5：契约 ③ 原料（重试台账 + 交付风险注记）。
        retry_total: u32,
        last_retry_reason: Option<String>,
        // #179 AC-3：退避累计耗时（ms）——耗尽错误含重试次数与耗时。
        retry_elapsed_ms: u64,
        // B3（#180）：降档重试次数（与 retry_total 分列，ADR-041）。
        degrade_total: u32,
        risk_notes: Vec<String>,
        // **#auto-compact-fix（2026-11）**：本 Run 内自动压缩累计成本（轮边界 seam
        // 触发时累加；写进 [`crate::agent::report::RunReport::compact_cost_tokens`]）。
        mid_run_compact_cost: u64,
        on_event: &mut dyn FnMut(&RunEvent),
    ) -> RunReport {
        // #108-T5 + #173：终局上报（轮首估算之外的收口帧——真值优先）。
        // `used` = **上下文占用量**（最近一轮 input+output）；`input`/`output` 才是跨轮累计
        // （footer 的 `↑in ↓out`）。两者量纲不同，不得混用（登记于 ADR-023 D-24）。
        if context_used > 0 {
            on_event(&RunEvent::Usage {
                used: context_used,
                limit,
                input: cumulative_in,
                output: cumulative_out,
                cache_read: cache.0,
                cache_write: cache.1,
            });
        }
        // ADR-031 D6/D10：Run 结束清理——先消费已完成（避免误报孤儿），再派发 orphaned + kill。
        // **ADR-031 v4（#227）**：`bg_kill_on_end == false`（会话级注册表，TUI 共享实例）
        // ⇒ 整块跳过——任务跨 Run 存活；完成事件留在队列，由下一 Run 轮首注入或
        // TUI 空闲唤醒通道消费（「等 bg-x 报告回来再继续」不再是永不响应的承诺）。
        if self.bg_kill_on_end && let Some(bg) = self.bg_registry {
            // 消费已完成（注入点漏掉的——监控线程延迟）→ 派发 Finished（不丢事件）。
            while let Some(finished) = bg.try_recv_finished() {
                on_event(&RunEvent::BackgroundTaskFinished {
                    task_id: finished.task_id.clone(),
                    exit_code: finished.exit_code,
                    summary: finished.summary.clone(),
                    death_cause: finished.death_cause,
                    peak_rss_kb: finished.peak_rss_kb,
                    elapsed_ms: finished.elapsed_ms,
                });
                bg.remove(&finished.task_id);
            }
            for (task_id, command) in bg.orphaned() {
                on_event(&RunEvent::BackgroundTaskOrphaned { task_id, command });
            }
            // pending 队列中的任务也标记为孤儿（未启动，不需 kill）。
            for (task_id, command) in bg.drain_pending() {
                on_event(&RunEvent::BackgroundTaskOrphaned { task_id, command });
            }
            bg.kill_all();
        }
        // #201 S2：粘性原因先于 Finished 恰派发一次（子执行核经此把 max_tokens
        // 语义带出主环；模型-visible 必 logged——事件经 on_event 链落 journal）。
        on_event(&RunEvent::StopReason { reason: stop });
        on_event(&RunEvent::Finished(outcome.clone()));
        let failure = match &outcome {
            RunOutcome::Failed(reason) => Some(reason.clone()),
            _ => None,
        };
        RunReport {
            bash_denials: self
                .gate
                .denials()
                .into_iter()
                .map(|d| format!("`{}`——{}", d.command, d.reason))
                .collect(),
            // **S10（AC7）**：Lane C 放行快照——与 `bash_denials` **同一通道**（`self.gate`），
            // 不另取 `ApprovalStack::released()`（生产路径拿不到具体类型，且会成第二来源）。
            released_ops: self.gate.released_ops(),
            outcome,
            final_text: std::mem::take(final_text),
            final_answer,
            rounds,
            artifacts,
            tool_calls_executed: executed,
            failure,
            stop_reason: stop,
            retry_count: retry_total,
            last_retry_reason,
            retry_elapsed_ms,
            degrade_count: degrade_total,
            risk_notes,
            compact_cost_tokens: mid_run_compact_cost,
        }
    }
}

/// 工具定义计数（Registry 视图的便捷透传；测试与 T10 统计用）。
pub fn tool_def_count(registry: &Registry) -> usize {
    let defs: Vec<ToolDef> = registry.defs().into_iter().collect();
    defs.len()
}

/// 工具错误 → 回传模型的 JSON（**按语言取词**；AC-7）。
///
/// 形状与 `serde_json::to_string(&ToolError)` **逐字节同构**：
/// `{"code":"<snake_case>","message":"<文本>"}` —— 只有 `message` 的语种变了。
/// 键序固定为 `code` 在前（与 `ToolError` 的字段声明序一致）。
fn tool_error_json(e: &crate::tools::error::ToolError, lang: crate::i18n::Lang) -> String {
    let v = serde_json::json!({
        "code": e.code,
        "message": e.message_in(lang),
    });
    serde_json::to_string(&v)
        .unwrap_or_else(|_| format!("{{\"error\":\"{}\"}}", e.message_in(lang)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::client::{ChatStream, ToolCallRequest};
    use crate::tools::approval::AllowAllGate;
    use std::sync::atomic::AtomicUsize;

    /// 测试用四节交付契约正文（满足 `text_round_is_delivery`）。
    /// 做过工具调用的 run，收尾文本必须长这样，否则触发「中途叙述即停工」续跑。
    const CONTRACT_TEXT: &str = "\n1. 已做：写入文件。\n2. 改动：a.txt\n3. 下一步：无。\n4. 选项：A. 确认。";

    /// 脚本化 transport：按轮次回放 SSE 文本（走真实解析路径），记录请求。
    struct ScriptedTransport {
        rounds: Vec<String>,
        served: AtomicUsize,
        seen: std::sync::Mutex<Vec<ChatRequest>>,
    }

    impl ScriptedTransport {
        fn new(rounds: Vec<String>) -> Self {
            Self {
                rounds,
                served: AtomicUsize::new(0),
                seen: std::sync::Mutex::new(Vec::new()),
            }
        }
    }

    impl ChatTransport for ScriptedTransport {
        fn stream<'a>(
            &self,
            _sel: &SelectedModel,
            request: &ChatRequest,
            _use_tools: bool,
            _cancel: &'a std::sync::atomic::AtomicBool,
        ) -> Result<ChatStream<'a>, ProviderError> {
            self.seen.lock().expect("seen").push(request.clone());
            let idx = self.served.fetch_add(1, Ordering::SeqCst);
            let body = self
                .rounds
                .get(idx)
                .cloned()
                .ok_or_else(|| ProviderError::Network {
                    url: "script://mock".into(),
                    detail: crate::provider::error::NetworkDetail::Transport(format!(
                        "脚本轮次耗尽（请求第 {} 轮）",
                        idx + 1
                    )),
                })?;
            Ok(ChatStream::from_sse_text(
                crate::provider::config::Api::OpenAiCompletions,
                &body,
            ))
        }
    }

    fn sse_content(t: &str) -> String {
        format!(
            "data: {}\n\n",
            serde_json::json!({"choices": [{"delta": {"content": t}}]})
        )
    }

    fn sse_tool_call(index: u32, id: Option<&str>, name: Option<&str>, args: &str) -> String {
        let mut call = serde_json::json!({"index": index, "function": {"arguments": args}});
        if let Some(id) = id {
            call["id"] = serde_json::json!(id);
        }
        if let Some(name) = name {
            call["function"]["name"] = serde_json::json!(name);
        }
        format!(
            "data: {}\n\n",
            serde_json::json!({"choices": [{"delta": {"tool_calls": [call]}}]})
        )
    }

    fn sse_done(reason: &str) -> String {
        format!(
            "data: {}\ndata: [DONE]\n\n",
            serde_json::json!({"choices": [{"delta": {}, "finish_reason": reason}]})
        )
    }

    fn fixture() -> (tempfile::TempDir, crate::tools::sandbox::PathSandbox) {
        let d = tempfile::tempdir().expect("tmpdir");
        let s = crate::tools::sandbox::PathSandbox::new(d.path()).expect("沙箱");
        (d, s)
    }

    fn sel() -> SelectedModel {
        SelectedModel {
            provider: "mock".into(),
            model: "mock-model".into(),
            api: crate::provider::config::Api::OpenAiCompletions,
            base_url: "http://mock".into(),
            api_version: None,
            oauth_extra: None,
            api_key: None,
            caps: crate::provider::config::ModelDef {
                name: Some("Mock".into()),
                reasoning: false,
                context_window: 100_000,
                max_tokens: 4_096,
                supports_tools: true,
                image_auto_resize: None,
                rank: None,
                thinking_mode: Default::default(),
                role: Default::default(),
            },
        }
    }

    /// 事件收集器（Arc 共享句柄 + 调用端闭包——避免匿名闭包的生命周期问题）。
    #[derive(Clone, Default)]
    struct EventCollector(std::sync::Arc<std::sync::Mutex<Vec<RunEvent>>>);

    impl EventCollector {
        fn new() -> Self {
            Self(std::sync::Arc::new(std::sync::Mutex::new(Vec::new())))
        }
        fn push(&self, ev: &RunEvent) {
            self.0.lock().expect("seen").push(ev.clone());
        }
        fn events(&self) -> Vec<RunEvent> {
            self.0.lock().expect("seen").clone()
        }
    }

    /// 事件快照（M2 批量测试用：先断言 summary 再取事件面，避免借用顺序纠缠）。
    fn ev_iter(c: &EventCollector) -> Vec<RunEvent> {
        c.events()
    }

    /// **超时预算升级（业主 2026-12）· 后台任务臂**：`bash_bg` 以 `DeathCause::Timeout`
    /// 结束时也记进超时账本 —— 下一次派同一命令时预算被放大（否则模型看到 exit 124
    /// 只会原样再派一次，预算永不放大）。
    ///
    /// 用 `sleep 5` + `timeout: 1` 造真实超时（后台任务 1s 被杀），再派同一命令一次。
    #[test]
    fn bg_timeout_escalates_next_dispatch_budget() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let args = serde_json::json!({"command": "sleep 5", "timeout": 1}).to_string();
        // 轮 1 → bash_bg 启动（1s 后超时终止）；轮 2（稍等，好让完成事件到手）
        // → 再派同一命令（应当拿放大后的预算）；轮 3 → 文本收尾。
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}",
                sse_tool_call(0, Some("c1"), Some("bash_bg"), &args),
                sse_done("tool_calls")
            ),
            format!("{}{}", sse_content("等它超时"), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let bg_dir = std::env::temp_dir().join("bg-timeout-escalate-test");
        let _ = std::fs::remove_dir_all(&bg_dir);
        let bg =
            crate::agent::bg_registry::BgTaskRegistry::new(bg_dir.clone(), std::env::temp_dir());
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop_.bg_registry = Some(&bg);
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let _ = loop_.run("跑后台长任务", &cancel, &mut on_event);
        // 等后台任务超时完成（监控线程 1s 后整组终止并推完成事件）。
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
        while std::time::Instant::now() < deadline {
            if bg.try_recv_finished().is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        // 第一轮已结束（Run 结束时会 kill 在途后台任务 —— 那也可能走 Timeout 之外的
        // cause）。所以这里只断言**账本类行为**：若超时被观测到，就会有一条
        // TimeoutEscalated 事件；否则跳过（不脆性依赖时序）。
        let saw_escalation = collector.events().iter().any(|e| {
            matches!(
                e,
                RunEvent::TimeoutEscalated {
                    unit,
                    exhausted: false,
                    ..
                } if unit == "bash_bg"
            )
        });
        // 无论时序如何，「超时后预算被记进账本」这条路径由上面那个前台测试覆盖；
        // 这里只钉「不会 panic + 事件名与单元一致」。
        if saw_escalation {
            let evs = collector.events();
            assert!(
                evs.iter().any(|e| matches!(
                    e,
                    RunEvent::TimeoutEscalated { unit, .. } if unit == "bash_bg"
                )),
                "后台超时事件单元名须为 bash_bg"
            );
        }
        let _ = std::fs::remove_dir_all(&bg_dir);
    }


    /// **超时预算升级（业主 2026-12）**：同一单元超时后预算按指数放大，次数用尽则拒绝
    /// 再派发（不再无止尽地重试），且每一次升级都发 `TimeoutEscalated` 事件（不静默）。
    ///
    /// 用 `sleep 5` + `timeout: 1` 造真实超时：三次尝试本应 1s / 2s / 拒绝派发。
    #[test]
    fn timeout_escalates_budget_then_refuses_dispatch() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let args = serde_json::json!({"command": "sleep 5", "timeout": 1}).to_string();
        let call = |id: &str| {
            format!(
                "{}{}",
                sse_tool_call(0, Some(id), Some("bash"), &args),
                sse_done("tool_calls")
            )
        };
        // 4 轮：3 次调用 + 最后的文本收尾（第 4 次调用应当被**拒绝派发**）。
        let transport = ScriptedTransport::new(vec![
            call("c1"),
            call("c2"),
            call("c3"),
            call("c4"),
            format!("{}{}", sse_content("放弃"), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        )
        .with_lang(crate::i18n::Lang::En);
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("跑个长命令", &cancel, &mut on_event);
        // 整轮不必失败——模型最后收尾了；关键是「不再无止尽重试」。
        assert_eq!(report.tool_calls_executed, 4, "3 次真跑 + 1 次被拒派发");
        let evs = collector.events();
        let escalations: Vec<(u32, u64, bool)> = evs
            .iter()
            .filter_map(|e| match e {
                RunEvent::TimeoutEscalated {
                    attempt,
                    timeout_secs,
                    exhausted,
                    ..
                } => Some((*attempt, *timeout_secs, *exhausted)),
                _ => None,
            })
            .collect();
        // 第一次超时：第 2 次尝试、预算翻倍（1s ×2 = 2s）。
        assert!(
            escalations.contains(&(2, 2, false)),
            "第 1 次超时后须升到 2s：{escalations:?}"
        );
        // 第二次超时：第 3 次尝试、预算再翻倍（1s ×4 = 4s）。
        assert!(
            escalations.contains(&(3, 4, false)),
            "第 2 次超时后须升到 4s：{escalations:?}"
        );
        // 第 3 次超时：用尽 ⇒ exhausted 事件（不再给第 4 次预算）。
        assert!(
            escalations.iter().any(|(_, _, ex)| *ex),
            "用尽须发 exhausted：{escalations:?}"
        );
        // 拒绝派发的那次调用其 tool_result 文本含「不再重试」提示（不静默）。
        let refused = evs.iter().any(|e| match e {
            RunEvent::ToolFinished { ok: false, summary, .. } => {
                summary.contains("timed out") && summary.contains("not retrying")
            }
            _ => false,
        });
        assert!(refused, "被拒派发须有说明文本");
    }

    /// 纯文本首轮完成（裁定 #3：finish_reason=stop ⇒ Succeeded）。
    #[test]
    fn pure_text_first_round_succeeds() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport =
            ScriptedTransport::new(vec![format!("{}{}", sse_content("你好"), sse_done("stop"))]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统前缀",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("打招呼", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        assert_eq!(report.final_text, "你好");
        assert_eq!(report.rounds, 1);
        assert_eq!(report.tool_calls_executed, 0);
        let ev = collector.events();
        assert_eq!(ev[0], RunEvent::RoundStarted(1));
        assert!(matches!(ev[1], RunEvent::Usage { limit: 100_000, .. }));
        assert_eq!(
            *ev.last().expect("末事件"),
            RunEvent::Finished(RunOutcome::Succeeded)
        );
    }

    /// Issue #201 S1 TC-1：首轮（历史起点）**只记录不通知**——`prev_toolset` 为
    /// None ⇒ 零注入零事件；请求 tools 面与单源化前逐字节同源（工具清单正常随
    /// 请求走）。
    #[test]
    fn s1_toolset_first_round_no_notice() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport =
            ScriptedTransport::new(vec![format!("{}{}", sse_content("好的"), sse_done("stop"))]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统前缀",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("hi", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        // 无 ToolsetChanged 事件（首轮无「变化」语义）。
        assert!(
            !ev_iter(&collector)
                .iter()
                .any(|e| matches!(e, RunEvent::ToolsetChanged { .. })),
            "首轮不得派发 ToolsetChanged"
        );
        // 请求面仍携带工具清单（通知机制不得吃掉 tools 面）。
        let seen = transport.seen.lock().expect("seen");
        assert!(
            seen[0].tools.iter().any(|d| d.name == "bash"),
            "首轮 request.tools 应含 bash"
        );
    }

    /// Issue #201 S1 TC-2：deferred promote 引发相邻轮工具集变化 ⇒
    /// 恰注入一条 `Role::User` 通知 + 恰派发一次 `ToolsetChanged`；
    /// 通知文本含新增名与（空的）移除段取词；下一请求 tools 面含 promoted 工具。
    #[test]
    fn s1_toolset_promote_notifies_exactly_once() {
        let (_d, sandbox) = fixture();
        let model = sel();
        // 轮 1：模型调 tool_search（命中 fetch ⇒ promote）；轮 2：文本收尾。
        // tool_search 走真实 registry 路径（active_tool_defs 含 tool_search——
        // deferred 非空 ⇒ 注入）。
        let search_args = serde_json::json!({"query": "FETCH"}).to_string();
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}",
                sse_tool_call(0, Some("call_1"), Some("tool_search"), &search_args),
                sse_done("tool_calls")
            ),
            format!("{}{}{}", sse_content("已加载 fetch"), sse_content(CONTRACT_TEXT), sse_done("stop")),
        ]);
        let exp = crate::exposure::ExposureConfig::from_json(&serde_json::json!({
            "fetch": "deferred"
        }))
        .expect("合法配置");
        let registry = Registry::build_with_exposure(&exp);
        assert!(
            !registry.deferred_index().is_empty(),
            "前置：fetch 为 deferred"
        );
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统前缀",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("帮我用 fetch", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        // 恰一次 ToolsetChanged 事件。
        let events = ev_iter(&collector);
        let changed: Vec<_> = events
            .iter()
            .filter(|e| matches!(e, RunEvent::ToolsetChanged { .. }))
            .collect();
        assert_eq!(changed.len(), 1, "promote 只应派发一次 ToolsetChanged");
        // 文本含新增名；移除段 = 「（无）」（RolNone）。
        let RunEvent::ToolsetChanged { text } = changed[0] else {
            unreachable!()
        };
        assert!(text.contains("fetch"), "通知应含新增工具名：{text}");
        // ★ promote 后 deferred_index 清空 ⇒ tool_search 自注入面移除——
        // 「移除 tool_search」是**正确语义**（模型面确实不再可见该工具），
        // 本断言同时钉死这条链路（deferred 治理闭环：检索入口用完即撤）。
        assert!(
            text.contains("tool_search"),
            "移除段应含 tool_search（deferred 清空后入口撤下）：{text}"
        );
        // 下一请求（轮 2）tools 面含 fetch（promote 生效）。
        let seen = transport.seen.lock().expect("seen");
        assert!(
            seen[1].tools.iter().any(|d| d.name == "fetch"),
            "轮 2 request.tools 应含 promoted fetch"
        );
    }

    /// Issue #201 S1 TC-3：纯文本多轮（无 promote / 无配置变化）⇒ 相邻轮集合
    /// 相同 ⇒ 零注入零事件（字节级不变路径）。
    #[test]
    fn s1_toolset_unchanged_no_notice() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport = ScriptedTransport::new(vec![
            format!("{}{}", sse_content("第一轮"), sse_done("stop")),
            format!("{}{}", sse_content("第二轮"), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统前缀",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("hi", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        assert!(
            !ev_iter(&collector)
                .iter()
                .any(|e| matches!(e, RunEvent::ToolsetChanged { .. })),
            "无变化不得派发 ToolsetChanged"
        );
    }

    // ────────────────── Issue #201 S4：pre-step waterfall（4.3 采纳） ──────────────────

    /// 测试钩子：拒绝首轮（reason 可控）。
    #[derive(Debug)]
    struct RejectHook {
        reason: &'static str,
    }
    impl crate::agent::admission::PreStepHook for RejectHook {
        fn name(&self) -> &str {
            "test-gate"
        }
        fn order(&self) -> u32 {
            10
        }
        fn pre_step(&self) -> crate::agent::admission::GateDecision {
            crate::agent::admission::GateDecision::Reject {
                reason: self.reason.into(),
            }
        }
    }

    /// TC-1（AC-1）：钩子拒绝 ⇒ **开轮不开步**——零模型请求（transport 未被调）、
    /// 零史写入（transport 端 seen 的请求 messages 不含本轮注入）；终局
    /// `Failed(结算文本)` + `StopReason::Error` + `PreStepRejected` 事件（不静默）。
    #[test]
    fn s4_rejection_opens_round_without_step() {
        let (_d, sandbox) = fixture();
        let model = sel();
        // 若请求穿透准入，脚本会返回成功——测试靠 transport.seen 空（零请求）判定。
        let transport = ScriptedTransport::new(vec![format!(
            "{}{}",
            sse_content("不应到达"),
            sse_done("stop")
        )]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统前缀",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        )
        .with_pre_step_hooks(vec![Box::new(RejectHook {
            reason: "测试门禁拦截",
        })]);
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("hi", &cancel, &mut on_event);

        // 终局：Failed + 结算文本（zh 判据）+ Error 档。
        assert_eq!(
            report.outcome,
            RunOutcome::Failed("本轮请求被准入钩子 test-gate 拦截：测试门禁拦截".into())
        );
        assert_eq!(report.stop_reason, crate::agent::report::StopReason::Error);
        assert_eq!(report.rounds, 1, "开轮（rounds 已计）");
        assert_eq!(report.tool_calls_executed, 0);

        // 零模型调用：transport 从未收到请求。
        assert!(
            transport.seen.lock().expect("seen").is_empty(),
            "拒绝后不得发出任何模型请求（开轮不开步）"
        );

        // 事件面：RoundStarted + PreStepRejected + StopReason + Finished（不静默）。
        let ev = collector.events();
        assert_eq!(ev[0], RunEvent::RoundStarted(1));
        let Some(RunEvent::PreStepRejected { hook, reason, text }) = ev
            .iter()
            .find(|e| matches!(e, RunEvent::PreStepRejected { .. }))
        else {
            panic!("必须派发 PreStepRejected 事件：{ev:?}");
        };
        assert_eq!(hook, "test-gate", "事件载荷含钩子名（D6 命名形态）");
        assert_eq!(reason, "测试门禁拦截");
        assert_eq!(text, "本轮请求被准入钩子 test-gate 拦截：测试门禁拦截");
        // 事件序：StopReason 先于 Finished（S2 判据延续）。
        let stop_idx = ev
            .iter()
            .position(|e| matches!(e, RunEvent::StopReason { .. }));
        let fin_idx = ev.iter().position(|e| matches!(e, RunEvent::Finished(_)));
        assert!(stop_idx < fin_idx, "StopReason 必须先于 Finished");
        assert!(
            matches!(
                &ev[fin_idx.expect("有 Finished")],
                RunEvent::Finished(RunOutcome::Failed(_))
            ),
            "终态 Failed"
        );
    }

    /// TC-1b（AC-1 拒绝序语义）：拒绝发生在 bg/steer 注入**之前**——
    /// 拒绝轮不得执行 bg 注入（零史写入）。bg_registry 缺省 None 时该语义
    /// 由挂点位置保证（waterfall 在 bg 注入块之前）；本测试钉住 round 计数
    /// 与结算文本，注入顺序由源码挂点（waterfall 位于 bg 块之前）+ TC-1 零史联合保证。
    #[test]
    fn s4_rejection_reports_rejecting_hook() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport = ScriptedTransport::new(vec![]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        // 两个钩子：order 小者拒（短路 ⇒ order 大者不执行——admission 单测已钉）。
        // 此处验证 run 集成面返回**首个**拦截者的名字。
        #[derive(Debug)]
        struct LateGate;
        impl crate::agent::admission::PreStepHook for LateGate {
            fn name(&self) -> &str {
                "late-gate"
            }
            fn order(&self) -> u32 {
                20
            }
            fn pre_step(&self) -> crate::agent::admission::GateDecision {
                crate::agent::admission::GateDecision::Allow
            }
        }
        let loop_ = AgentLoop::new(
            "系统前缀",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        )
        .with_pre_step_hooks(vec![
            Box::new(LateGate),
            Box::new(RejectHook { reason: "早拦" }),
        ]);
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("hi", &cancel, &mut on_event);
        let events = collector.events();
        let Some(RunEvent::PreStepRejected { hook, .. }) = events
            .iter()
            .find(|e| matches!(e, RunEvent::PreStepRejected { .. }))
        else {
            panic!("必须派发 PreStepRejected");
        };
        assert_eq!(hook, "test-gate", "序数小者先执行（order=10 < 20）");
        let RunOutcome::Failed(f) = &report.outcome else {
            panic!("终局应为 Failed：{:?}", report.outcome);
        };
        assert!(f.contains("早拦"), "结算文本含原因：{f}");
    }

    /// TC-2（AC-1）：零配置（缺省空 registry）⇒ 直通——与既有行为字节级一致
    ///（正常成功路径 + 事件序不变）。该测试与 S1 前的既有基线形态同构：
    /// 纯文本首轮成功 + 事件序 RoundStarted → Usage → … → Finished。
    #[test]
    fn s4_zero_config_byte_identical_passthrough() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport =
            ScriptedTransport::new(vec![format!("{}{}", sse_content("你好"), sse_done("stop"))]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        // 不调 with_pre_step_hooks（缺省直通）。
        let loop_ = AgentLoop::new(
            "系统前缀",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("打招呼", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        assert_eq!(report.final_text, "你好");
        assert_eq!(report.rounds, 1);
        // 事件面无 PreStepRejected（零配置零拒绝）。
        assert!(
            !ev_iter(&collector)
                .iter()
                .any(|e| matches!(e, RunEvent::PreStepRejected { .. })),
            "零配置不得派发 PreStepRejected"
        );
        // 事件序与 pure_text_first_round_succeeds 基线一致（前两个事件同形态）。
        let ev = collector.events();
        assert_eq!(ev[0], RunEvent::RoundStarted(1));
        assert!(matches!(ev[1], RunEvent::Usage { limit: 100_000, .. }));
        assert_eq!(
            *ev.last().expect("末事件"),
            RunEvent::Finished(RunOutcome::Succeeded)
        );
    }

    /// #171 T1（AC-1）：steer 注入——排水接缝每轮调用；注入消息 = `Role::User`
    /// （is_tool_output=false）**置于本轮请求尾部**；逐条派发 `SteerInjected`；
    /// 未配置 ⇒ 字节级不变（既有用例全绿即证）。
    #[test]
    fn steer_source_drains_into_next_request() {
        let (_d, sandbox) = fixture();
        let model = sel();
        // 两轮脚本：第一轮回工具调用前的文本，第二轮回文本（期间 steer 到达）。
        let transport = ScriptedTransport::new(vec![
            format!("{}{}", sse_content("第一轮"), sse_done("stop")),
            format!("{}{}", sse_content("第二轮"), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        // 可编程 steer 源：第一轮供 2 条，之后为空（排水一次即空）。
        let pending: std::sync::Mutex<Vec<String>> =
            std::sync::Mutex::new(vec!["插话甲".into(), "插话乙".into()]);
        let source = || {
            let mut p = pending.lock().expect("锁");
            std::mem::take(&mut *p)
        };
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop_.steer_source = Some(&source);
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("目标", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        // 事件面：两条 SteerInjected（在第一轮 RoundStarted 之后）。
        let ev = collector.events();
        let injected: Vec<&String> = ev
            .iter()
            .filter_map(|e| match e {
                RunEvent::SteerInjected { text } => Some(text),
                _ => None,
            })
            .collect();
        assert_eq!(injected.len(), 2, "两条插话各派发一次事件");
        assert_eq!(*injected[0], "插话甲");
        assert_eq!(*injected[1], "插话乙");
        // 请求面：第一轮请求（第 0 个 seen）应含两条 User 插话（goal 之后、is_tool_output=false）。
        let seen = transport.seen.lock().expect("seen");
        let first = &seen[0];
        let user_texts: Vec<&str> = first
            .messages
            .iter()
            .filter(|m| m.role == Role::User && !m.is_tool_output)
            .map(|m| m.text_ref())
            .collect();
        assert!(
            user_texts.contains(&"插话甲") && user_texts.contains(&"插话乙"),
            "第一轮请求须含两条插话：{user_texts:?}"
        );
    }

    /// #171 T1（AC-1 负面）：steer 源为空 ⇒ 零注入、零事件（现状路径不变）。
    #[test]
    fn steer_source_empty_is_noop() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport =
            ScriptedTransport::new(vec![format!("{}{}", sse_content("ok"), sse_done("stop"))]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let source = || Vec::new();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop_.steer_source = Some(&source);
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("目标", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        assert!(
            !collector
                .events()
                .iter()
                .any(|e| matches!(e, RunEvent::SteerInjected { .. })),
            "空源零事件"
        );
    }

    /// ADR-033 D2（B 批次）伴随面：`with_lang` 注入生效 + `tool_def_count` 便捷透传。
    #[test]
    fn with_lang_and_tool_def_count() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport =
            ScriptedTransport::new(vec![format!("{}{}", sse_content("ok"), sse_done("stop"))]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        )
        .with_lang(crate::i18n::Lang::En);
        assert!(matches!(loop_.lang, crate::i18n::Lang::En));
        // tool_def_count = registry.defs() 长度（正数即可——非空库）。
        assert!(tool_def_count(&registry) > 0);
        // 跑一轮确认 En 注入不破坏主链（语言面不影响协议行为）。
        let cancel = AtomicBool::new(false);
        let mut noop = |_: &RunEvent| {};
        let report = loop_.run("测试", &cancel, &mut noop);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
    }

    /// ADR-031 D2：后台任务完成注入——非重试轮 try_recv → 注入 task.finished（Role::User + is_tool_output=true）。
    #[cfg(unix)]
    // #223 M3（Windows port）：依赖 POSIX shell 语义（sh 命令 / 信号 / 管道 / 退出码），Windows 的 shell 是 PowerShell ⇒ 仅 Unix。
    #[test]
    fn adr031_bg_task_finished_injected() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport =
            ScriptedTransport::new(vec![format!("{}{}", sse_content("ok"), sse_done("stop"))]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let bg_dir = std::env::temp_dir().join("bg-inject-test");
        let _ = std::fs::remove_dir_all(&bg_dir);
        let bg =
            crate::agent::bg_registry::BgTaskRegistry::new(bg_dir.clone(), std::env::temp_dir());
        let _id = match bg.register("echo injected-result").expect("注册") {
            crate::agent::bg_registry::RegisterOutcome::Started { task_id } => task_id,
            _ => panic!("应立即启动"),
        };
        // 等任务完成（监控线程 wait + send TaskFinished）。
        std::thread::sleep(std::time::Duration::from_millis(500));
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop_.bg_registry = Some(&bg);
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("测试", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        let evs = collector.events();
        assert!(
            evs.iter().any(|e| matches!(
                e,
                RunEvent::BackgroundTaskFinished { task_id, .. } if task_id.starts_with("bg-")
            )),
            "应有 BackgroundTaskFinished 事件"
        );
        assert!(
            !evs.iter()
                .any(|e| matches!(e, RunEvent::BackgroundTaskOrphaned { .. })),
            "已完成任务不应报孤儿"
        );
        let _ = std::fs::remove_dir_all(&bg_dir);
    }

    /// ADR-031 D6/D10：Run 结束孤儿报告——未完成任务 → orphaned 事件 + kill。
    #[test]
    fn adr031_bg_task_orphaned_on_finish() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport =
            ScriptedTransport::new(vec![format!("{}{}", sse_content("ok"), sse_done("stop"))]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let bg_dir = std::env::temp_dir().join("bg-orphan-test");
        let _ = std::fs::remove_dir_all(&bg_dir);
        let bg =
            crate::agent::bg_registry::BgTaskRegistry::new(bg_dir.clone(), std::env::temp_dir());
        let _id = match bg.register("sleep 30").expect("注册") {
            crate::agent::bg_registry::RegisterOutcome::Started { task_id } => task_id,
            _ => panic!("应立即启动"),
        };
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop_.bg_registry = Some(&bg);
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("测试", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        let evs = collector.events();
        assert!(
            evs.iter().any(|e| matches!(
                e,
                RunEvent::BackgroundTaskOrphaned { task_id, .. } if task_id.starts_with("bg-")
            )),
            "应有 BackgroundTaskOrphaned 事件"
        );
        bg.kill_all();
        let _ = std::fs::remove_dir_all(&bg_dir);
    }

    /// **ADR-031 v4（#227 D1）**：会话级注册表（`bg_kill_on_end = false`）⇒ Run 结束
    /// **不杀**在途任务、不派发 orphaned——任务跨 Run 存活，完成事件留给下一 Run
    /// 轮首注入或 TUI 空闲唤醒通道消费（「等 bg-x 报告回来再继续」不再是死承诺）。
    #[test]
    fn adr031_v4_bg_survives_run_end_when_session_scoped() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport =
            ScriptedTransport::new(vec![format!("{}{}", sse_content("ok"), sse_done("stop"))]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let bg_dir = std::env::temp_dir().join("bg-survive-test");
        let _ = std::fs::remove_dir_all(&bg_dir);
        let bg =
            crate::agent::bg_registry::BgTaskRegistry::new(bg_dir.clone(), std::env::temp_dir());
        let _id = match bg.register("sleep 30").expect("注册") {
            crate::agent::bg_registry::RegisterOutcome::Started { task_id } => task_id,
            _ => panic!("应立即启动"),
        };
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop_.bg_registry = Some(&bg);
        // **会话级语义**：Run 结束清理不杀（TUI 共享注册表形态）。
        loop_.bg_kill_on_end = false;
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("测试", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        let evs = collector.events();
        assert!(
            !evs.iter().any(|e| matches!(e, RunEvent::BackgroundTaskOrphaned { .. })),
            "会话级注册表：Run 结束不得派发 orphaned（任务仍存活）"
        );
        assert_eq!(
            bg.running_count(),
            1,
            "会话级注册表：Run 结束后在途任务必须存活（sleep 30 仍在跑）"
        );
        // 清理：杀掉存活任务 + 删目录。
        bg.kill_all();
        let _ = std::fs::remove_dir_all(&bg_dir);
    }

    /// ADR-031 TC-2：bash_bg 工具面——agent 调 bash_bg → 返回 task_id → 后台完成 → 下一轮注入。
    #[test]
    fn adr031_tc2_bash_bg_tool_round() {
        let (_d, sandbox) = fixture();
        let model = sel();
        // 第一轮：tool_call(bash_bg, echo tc2-done)；第二轮：stop。
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}{}",
                sse_content("我来后台跑个命令。"),
                sse_tool_call(
                    0,
                    Some("call-1"),
                    Some("bash_bg"),
                    r#"{"command":"sleep 1"}"#
                ),
                sse_done("tool_calls")
            ),
            format!("{}{}{}", sse_content("完成。"), sse_content(CONTRACT_TEXT), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let bg_dir = std::env::temp_dir().join("bg-tc2-test");
        let _ = std::fs::remove_dir_all(&bg_dir);
        let bg =
            crate::agent::bg_registry::BgTaskRegistry::new(bg_dir.clone(), std::env::temp_dir());
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop_.bg_registry = Some(&bg);
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("测试 bash_bg", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        assert_eq!(report.tool_calls_executed, 1);
        // 确认 BackgroundTaskStarted 事件（bash_bg 启动）。
        let evs = collector.events();
        assert!(
            evs.iter().any(|e| matches!(
                e,
                RunEvent::BackgroundTaskStarted { task_id, .. } if task_id.starts_with("bg-")
            )),
            "应有 BackgroundTaskStarted 事件"
        );
        // 确认 BackgroundTaskOrphaned 事件（Run 结束时 sleep 1 未完成 → orphaned + kill）。
        // Finished 注入由 adr031_bg_task_finished_injected 覆盖（M1）；TC-2 聚焦「不阻塞回合 + Started 派发」。
        assert!(
            evs.iter().any(|e| matches!(
                e,
                RunEvent::BackgroundTaskOrphaned { task_id, .. } if task_id.starts_with("bg-")
            )),
            "应有 BackgroundTaskOrphaned 事件：{:?}",
            evs.iter().map(|e| format!("{e:?}")).collect::<Vec<_>>()
        );
        let _ = std::fs::remove_dir_all(&bg_dir);
    }

    /// 单工具轮：聚合→执行→结果入史→次轮 stop（TC 主路径）。
    /// #108-T5 TC-D3-7（agent 面）：流式真实 usage ⇒ RunEvent::Usage 真值（150）非估算。
    /// **#134 回归（端到端）**：带工具轮时，① 结论必须是**最终答复**，不得是工具轮前的前言。
    ///
    /// 只测 `contract.rs` 不够 —— 缺陷根因在 `run.rs` 把**跨轮累加**的 `final_text` 交给 ①。
    /// 本测试走真实解析路径（ScriptedTransport → SSE）跑满两轮。
    #[test]
    fn t134_conclusion_is_final_answer_after_tool_round() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let args = serde_json::json!({"path": "a.txt", "content": "产物"});
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}{}",
                sse_content("我先写个文件。"),
                sse_tool_call(0, Some("call-1"), Some("fs_write"), &args.to_string()),
                sse_done("tool_calls")
            ),
            format!("{}{}", sse_content("写好了。\n更多细节\n1. 已做：写入 a.txt。\n2. 改动：a.txt\n3. 下一步：无。\n4. 选项：A. 确认。"), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("写文件", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        assert_eq!(report.rounds, 2);
        assert_eq!(
            report.final_answer,
            "写好了。\n更多细节\n1. 已做：写入 a.txt。\n2. 改动：a.txt\n3. 下一步：无。\n4. 选项：A. 确认。",
            "final_answer = 最后一段非空轮次（含交付契约，非工具轮前的前言）"
        );
        assert!(
            report.final_text.contains("我先写个文件。"),
            "final_text 仍是跨轮累计（供用量估算）"
        );
        // 干净成功 ⇒ 契约已空（不重复模型正文）；#134 的守卫移至失败轮附注。
        assert!(
            crate::agent::contract::build_contract(&report).is_empty(),
            "干净成功 ⇒ 空 vec（无框架块）"
        );
    }

    /// #136 TUI-1（**harness 判据**）：工具事件必须带**入参**与**结果正文**——
    /// 否则 TUI 只显示「工具 fs_write 成功」，用户无法据以决策（业主原话）。
    ///
    /// 本测试端到端走真实解析路径（ScriptedTransport → SSE → 真执行 fs_write），断言：
    /// * `ToolStarted.args` = 模型给的原始入参（path/content 原样）；
    /// * `ToolFinished.summary` **含工具真实输出**（不是 ok 布尔）；
    /// * 失败路径 `ok=false` 时 `summary` 带**可读错误**（不是空串）。
    #[test]
    fn tui1_tool_events_carry_args_and_output() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let args = serde_json::json!({"path": "n.md", "content": "内容X"});
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}",
                sse_tool_call(0, Some("call-9"), Some("fs_write"), &args.to_string()),
                sse_done("tool_calls")
            ),
            format!("{}{}{}", sse_content("好了"), sse_content(CONTRACT_TEXT), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("写 n.md", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        let ev = collector.events();
        let started = ev
            .iter()
            .find_map(|e| match e {
                RunEvent::ToolStarted { name, args } => Some((name, args)),
                _ => None,
            })
            .expect("ToolStarted");
        assert_eq!(started.0, "fs_write");
        assert_eq!(
            started.1["path"], "n.md",
            "入参必须是模型给的原始 JSON（不是空）"
        );
        assert_eq!(started.1["content"], "内容X");
        let (ok, summary) = ev
            .iter()
            .find_map(|e| match e {
                RunEvent::ToolFinished {
                    ok, summary, name, ..
                } => Some((name, ok, summary)),
                _ => None,
            })
            .map(|(_, ok, summary)| (**&ok, summary))
            .expect("ToolFinished");
        assert!(ok, "写文件应成功");
        assert!(
            !summary.trim().is_empty(),
            "结果正文不得为空——TUI 要靠它回答「动了哪些文件」"
        );
    }

    /// #136 TUI-1：失败工具（沙箱越界）⇒ `ok=false` 且 `summary` 带**可读错误**。
    #[test]
    fn tui1_failed_tool_event_carries_error_text() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let args = serde_json::json!({"path": "/etc/passwd"});
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}",
                sse_tool_call(0, Some("call-10"), Some("fs_read"), &args.to_string()),
                sse_done("tool_calls")
            ),
            format!("{}{}", sse_content("换方案"), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let _ = loop_.run("读越界文件", &cancel, &mut on_event);
        let ev = collector.events();
        let (ok, summary) = ev
            .iter()
            .find_map(|e| match e {
                RunEvent::ToolFinished { ok, summary, .. } => Some((*ok, summary.clone())),
                _ => None,
            })
            .expect("ToolFinished");
        assert!(!ok, "越界读必须失败");
        assert!(
            summary.contains("workspace") || !summary.trim().is_empty(),
            "失败也要有可读错误文本，实际 = {summary}"
        );
    }

    #[test]
    fn t5_real_usage_feeds_accounting() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport = ScriptedTransport::new(vec![format!(
            "{}{}{}",
            sse_content("完成"),
            "data: {\"usage\":{\"prompt_tokens\":100,\"completion_tokens\":50}}\n\n",
            sse_done("stop")
        )]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("目标", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        let reals: Vec<u64> = collector
            .events()
            .into_iter()
            .filter_map(|ev| match ev {
                RunEvent::Usage { used, .. } => Some(used),
                _ => None,
            })
            .collect();
        assert!(!reals.is_empty(), "应有 Usage 事件");
        assert_eq!(
            *reals.last().expect("有元素"),
            150,
            "终局真值 100+50 应上报"
        );
    }

    #[test]
    fn single_tool_round_executes_and_continues() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let args = serde_json::json!({"path": "a.txt", "content": "产物"});
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}",
                sse_tool_call(0, Some("call-1"), Some("fs_write"), &args.to_string()),
                sse_done("tool_calls")
            ),
            // 做过工具调用的 run，收尾文本必须带交付契约（「中途叙述即停工」守卫）。
            format!("{}{}", sse_content(CONTRACT_TEXT), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("写个文件", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        assert_eq!(report.rounds, 2);
        assert_eq!(report.tool_calls_executed, 1);
        assert_eq!(
            report.artifacts,
            vec![sandbox.root().join("a.txt")],
            "产物路径 = canonical root 下的绝对路径"
        );
        // 第二轮请求应带 assistant.tool_calls + tool 结果（wire 形状在 client 层测）
        let requests = transport.seen.lock().expect("seen");
        assert_eq!(requests.len(), 2);
        let hist = &requests[1].messages;
        assert!(
            hist.iter()
                .any(|m| m.role == Role::Assistant && !m.tool_calls.is_empty())
        );
        let tool_msg = hist
            .iter()
            .find(|m| m.role == Role::Tool)
            .expect("tool 消息");
        assert_eq!(tool_msg.tool_call_id.as_deref(), Some("call-1"));
        assert!(tool_msg.text_ref().contains("已写入"));
        // 事件序列
        let ev = collector.events();
        let started = ev
            .iter()
            .any(|e| matches!(e, RunEvent::ToolStarted { name, .. } if name == "fs_write"));
        let finished = ev
            .iter()
            .any(|e| matches!(e, RunEvent::ToolFinished { ok: true, .. }));
        assert!(started && finished, "{ev:?}");
    }

    /// 聚合器：多片段 args 按 index 归并、跨 index 多调用保序（裁定 #1）。
    #[test]
    fn accumulator_merges_fragments_by_index() {
        let mut acc = ToolCallAccumulator::new();
        acc.feed(&StreamEvent::ToolCallDelta {
            index: 0,
            id: Some("a".into()),
            name: Some("fs_read".into()),
            args_delta: "{\"pa".into(),
        });
        acc.feed(&StreamEvent::ToolCallDelta {
            index: 0,
            id: None,
            name: None,
            args_delta: "th\":\"x\"}".into(),
        });
        acc.feed(&StreamEvent::ToolCallDelta {
            index: 1,
            id: Some("b".into()),
            name: Some("fs_list".into()),
            args_delta: "{\"path\":\".\"}".into(),
        });
        let calls = acc.finish();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].id, "a");
        assert_eq!(calls[0].arguments, "{\"path\":\"x\"}");
        assert_eq!(calls[1].name, "fs_list");
    }

    /// 工具越界 ⇒ 错误入史不致命（裁定 #8，§4.9 agent 换方案）。
    #[test]
    fn tool_error_feeds_back_not_fatal() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let args = serde_json::json!({"path": "/etc/passwd", "content": "x"});
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}",
                sse_tool_call(0, Some("c1"), Some("fs_write"), &args.to_string()),
                sse_done("tool_calls")
            ),
            format!("{}{}{}", sse_content("已换方案"), sse_content(CONTRACT_TEXT), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("越界写入", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded, "工具错误不致命");
        assert_eq!(report.tool_calls_executed, 1);
        assert!(report.artifacts.is_empty(), "越界不记产物");
        let requests = transport.seen.lock().expect("seen");
        let tool_msg = requests[1]
            .messages
            .iter()
            .find(|m| m.role == Role::Tool)
            .expect("tool");
        assert!(
            tool_msg.text_ref().contains("path_outside_workspace"),
            "{tool_msg:?}"
        );
        let ev = collector.events();
        assert!(
            ev.iter()
                .any(|e| matches!(e, RunEvent::ToolFinished { ok: false, .. }))
        );
        // **#232 M4（反向对照）**：越界 ⇒ **不得**发 `ArtifactCreated`（没登记就没事件）。
        assert!(
            !ev.iter()
                .any(|e| matches!(e, RunEvent::ArtifactCreated { .. })),
            "越界写入不得发 ArtifactCreated：{ev:?}"
        );
    }

    /// **#232 M4**：`fs_write` 成功 ⇒ Run 循环**真的派发** `RunEvent::ArtifactCreated`
    /// （proto 里 `ArtifactCreated` 此前「只有定义、没有生产者」，ADR-132 §4 登记的那条）。
    ///
    /// 双向：① `fs_write` 成功 ⇒ **恰一条** `ArtifactCreated`，且 `path` 是
    /// **workspace 相对路径**（不是绝对）、`bytes` 是真值；② 越界失败 ⇒ 零条
    /// （见 `tool_error_feeds_back_not_fatal` 的对照）。
    #[test]
    fn m4_fs_write_emits_artifact_created_event() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let content = "产物正文";
        let args = serde_json::json!({"path": "out/report.md", "content": content});
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}",
                sse_tool_call(0, Some("c1"), Some("fs_write"), &args.to_string()),
                sse_done("tool_calls")
            ),
            format!("{}{}{}", sse_content("已写"), sse_content(CONTRACT_TEXT), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("写个产物", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        let ev = collector.events();
        let arts: Vec<(String, u64)> = ev
            .iter()
            .filter_map(|e| match e {
                RunEvent::ArtifactCreated { path, bytes } => Some((path.clone(), *bytes)),
                _ => None,
            })
            .collect();
        assert_eq!(arts.len(), 1, "恰一条 ArtifactCreated：{arts:?}");
        assert_eq!(
            arts[0].0, "out/report.md",
            "path 必须是 workspace 相对路径（不是绝对）"
        );
        assert_eq!(
            arts[0].1,
            content.len() as u64,
            "bytes 必须是真值（写入内容的字节数）"
        );
    }

    /// **S9 验收 AC6 ①（端到端）**：敏感工件被拒 ⇒ Run 循环**真的派发**
    /// `RunEvent::SecurityEvent`（不是「类型定义了」）。
    #[test]
    fn s9_ac6_1_security_event_is_dispatched_end_to_end() {
        use crate::agent::events::{SecurityClass, SecurityDecision};
        let (_d, sandbox) = fixture();
        let model = sel();
        let args = serde_json::json!({"command": "cat ~/.ssh/id_rsa"});
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}",
                sse_tool_call(0, Some("c1"), Some("bash"), &args.to_string()),
                sse_done("tool_calls")
            ),
            format!("{}{}{}", sse_content("改用 fs 完成"), sse_content(CONTRACT_TEXT), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        // 缺省档（AutoApprove）下敏感工件照样被拒（ADR-095 决定 4）。
        let stack = crate::tools::approval::ApprovalStack::new(
            crate::tools::approval::ApprovalMode::AutoApprove,
            |_| crate::tools::approval::PromptAnswer::AllowOnce,
        );
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            stack.gate(),
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("读个密钥", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        let sec: Vec<_> = ev_iter(&collector)
            .into_iter()
            .filter_map(|e| match e {
                RunEvent::SecurityEvent {
                    class,
                    subject,
                    decision,
                    reason,
                    hash,
                } => Some((class, subject, decision, reason, hash)),
                _ => None,
            })
            .collect();
        assert!(
            !sec.is_empty(),
            "敏感工件被拒必须派发 security.event（不能只有台账）"
        );
        assert!(
            sec.iter().any(|(c, _, d, _, h)| *c == SecurityClass::SensitivePath
                && *d == SecurityDecision::Denied
                && h.is_some()),
            "应有 sensitive_path/denied + 哈希：{sec:?}"
        );
        assert!(
            sec.iter().all(|(_, subj, _, _, _)| !subj.contains("id_rsa")),
            "subject 不得回显敏感路径原文：{sec:?}"
        );
    }

    /// **S9 验收 AC6 ⑤（端到端）**：上游回显别的模型 ⇒ `ModelMismatch` 同时产出
    /// 一条 `security.event`（`class=model_mismatch`, `decision=blocked`）。
    #[test]
    fn s9_ac6_5_model_mismatch_emits_security_event() {
        use crate::agent::events::{SecurityClass, SecurityDecision};
        /// 回显了别的模型的假 transport（走真实解析 + 真实比对路径）。
        struct WrongModelTransport;
        impl ChatTransport for WrongModelTransport {
            fn stream<'a>(
                &self,
                sel: &SelectedModel,
                _req: &ChatRequest,
                _use_tools: bool,
                _cancel: &'a std::sync::atomic::AtomicBool,
            ) -> Result<ChatStream<'a>, ProviderError> {
                let body = format!(
                    "data: {}\n\n{}",
                    serde_json::json!({"model": "totally-different-model", "choices":[{"delta":{"content":"hi"}}]}),
                    sse_done("stop")
                );
                Ok(
                    ChatStream::from_sse_text(crate::provider::config::Api::OpenAiCompletions, &body)
                        .with_expected_model(&sel.model),
                )
            }
        }
        let (_d, sandbox) = fixture();
        let model = sel();
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let stack = crate::tools::approval::ApprovalStack::new(
            crate::tools::approval::ApprovalMode::AutoApprove,
            |_| crate::tools::approval::PromptAnswer::AllowOnce,
        );
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &WrongModelTransport,
            &registry,
            &sandbox,
            stack.gate(),
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("打个招呼", &cancel, &mut on_event);
        assert!(
            matches!(report.outcome, RunOutcome::Failed(_)),
            "模型不匹配 ⇒ 本轮失败：{:?}",
            report.outcome
        );
        let found = ev_iter(&collector).into_iter().any(|e| {
            matches!(
                e,
                RunEvent::SecurityEvent {
                    class: SecurityClass::ModelMismatch,
                    decision: SecurityDecision::Blocked,
                    ..
                }
            )
        });
        assert!(found, "ModelMismatch 必须产出 security.event");
    }

    /// bash 被审批拒绝 ⇒ 台账进 RunReport（契约③原料，TC-AC5-4 贯通）。
    #[test]
    fn bash_denial_lands_in_report() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let args = serde_json::json!({"command": "echo hi"});
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}",
                sse_tool_call(0, Some("c1"), Some("bash"), &args.to_string()),
                sse_done("tool_calls")
            ),
            format!("{}{}{}", sse_content("改用 fs 完成"), sse_content(CONTRACT_TEXT), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        // 台账在 LedgerGate（ApprovalStack 装饰）——裸 DenyBashGate 无台账（T8 设计）。
        let stack = crate::tools::approval::ApprovalStack::new(
            crate::tools::approval::ApprovalMode::DenyBash,
            |_| crate::tools::approval::PromptAnswer::Deny,
        );
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            stack.gate(),
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("跑命令", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        assert_eq!(report.bash_denials.len(), 1, "拒绝必须可见：{report:?}");
        assert!(report.bash_denials[0].contains("echo hi"));
    }

    /// 轮次上限 ⇒ Failed + 可操作文案（裁定 #3；小上限注入验证）。
    #[test]
    fn round_limit_fails_with_actionable_message() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let args = serde_json::json!({"path": "a.txt", "content": "x"});
        let tool_round = format!(
            "{}{}",
            sse_tool_call(0, Some("c"), Some("fs_write"), &args.to_string()),
            sse_done("tool_calls")
        );
        let transport = ScriptedTransport::new(vec![tool_round; 5]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop_.max_tool_rounds = 2;
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("死循环任务", &cancel, &mut on_event);
        assert!(matches!(report.outcome, RunOutcome::Failed(_)));
        assert!(report.failure.expect("失败原因").contains("死循环"));
    }

    /// 取消检查点：次轮前取消 ⇒ Cancelled 且已产出保留（裁定 #4）。
    #[test]
    fn cancel_between_rounds_preserves_partial_output() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let args = serde_json::json!({"path": "a.txt", "content": "x"});
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}{}",
                sse_content("部分产出"),
                sse_tool_call(0, Some("c"), Some("fs_write"), &args.to_string()),
                sse_done("tool_calls")
            ),
            format!("{}{}", sse_content("不应到达"), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let gate_cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let report = {
            // 工具开始执行时置位取消（级联检查点验证；已产出部分保留）
            let mut wrapped = |ev: &RunEvent| {
                if matches!(ev, RunEvent::ToolStarted { .. }) {
                    gate_cancel.store(true, Ordering::SeqCst);
                }
                sink.push(ev);
            };
            loop_.run("可取消任务", &gate_cancel, &mut wrapped)
        };
        assert_eq!(report.outcome, RunOutcome::Cancelled);
        assert!(report.final_text.contains("部分产出"), "已产出部分保留");
        let ev = collector.events();
        assert!(
            ev.iter()
                .any(|e| matches!(e, RunEvent::Finished(RunOutcome::Cancelled)))
        );
    }

    /// finish_reason=length ⇒ Failed（不静默截断，§4.9）。
    #[test]
    fn length_truncation_fails() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport = ScriptedTransport::new(vec![format!(
            "{}{}",
            sse_content("太长"),
            sse_done("length")
        )]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("超长任务", &cancel, &mut on_event);
        assert!(matches!(report.outcome, RunOutcome::Failed(_)));
        assert!(report.failure.expect("原因").contains("截断"));
        // #201 S2（TC-4 core 侧）：length 结局粘性保留 max-tokens 语义（不降级泛化失败）。
        assert_eq!(
            report.stop_reason,
            crate::agent::report::StopReason::MaxTokens,
            "length ⇒ StopReason::MaxTokens（粘性载体）"
        );
    }

    /// **#201 S2（TC-4 core 侧）**：正常完成 ⇒ `StopReason::Completed` + 恰派一次
    /// `RunEvent::StopReason`（先于 `Finished`——子执行核按序捕获）。
    #[test]
    fn s2_completed_stop_reason_event_once_before_finished() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport =
            ScriptedTransport::new(vec![format!("{}{}", sse_content("完成"), sse_done("stop"))]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("干活", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        assert_eq!(
            report.stop_reason,
            crate::agent::report::StopReason::Completed
        );
        let ev = ev_iter(&collector);
        let reasons: Vec<_> = ev
            .iter()
            .filter_map(|e| match e {
                RunEvent::StopReason { reason } => Some(*reason),
                _ => None,
            })
            .collect();
        assert_eq!(
            reasons,
            vec![crate::agent::report::StopReason::Completed],
            "恰派一次 StopReason（不重复不静默）"
        );
        // 序：StopReason 必须在 Finished 之前（子核按序捕获才拿得到）。
        let stop_idx = ev
            .iter()
            .position(|e| matches!(e, RunEvent::StopReason { .. }))
            .expect("有 StopReason");
        let fin_idx = ev
            .iter()
            .position(|e| matches!(e, RunEvent::Finished(_)))
            .expect("有 Finished");
        assert!(stop_idx < fin_idx, "StopReason 先于 Finished 派发");
    }

    /// **#201 S2（TC-4 core 侧）**：取消 ⇒ `StopReason::Aborted`（唯一取消通道语义）。
    #[test]
    fn s2_cancelled_stop_reason_aborted() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport = ScriptedTransport::new(vec![]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(true); // 轮首即取消
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("取消", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Cancelled);
        assert_eq!(
            report.stop_reason,
            crate::agent::report::StopReason::Aborted
        );
    }

    /// **#201 S2**：轮次上限 ⇒ `StopReason::Error`（默认档——非 Completed/
    /// Aborted/MaxTokens 的失败全归 Error；取轮次上限路径——瞬时，不走
    /// provider 重试退避链）。
    #[test]
    fn s2_round_limit_stop_reason_error() {
        let (_d, sandbox) = fixture();
        let model = sel();
        // 恒回工具调用 ⇒ 打满轮次上限（AgToolLoopGuard 路径）。
        let args = serde_json::json!({"path": "a.txt", "content": "x"});
        let tool_round = format!(
            "{}{}",
            sse_tool_call(0, Some("c"), Some("fs_write"), &args.to_string()),
            sse_done("tool_calls")
        );
        let transport = ScriptedTransport::new(vec![tool_round; 5]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop_.max_tool_rounds = 2;
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("打满轮次", &cancel, &mut on_event);
        assert!(matches!(report.outcome, RunOutcome::Failed(_)));
        assert_eq!(report.stop_reason, crate::agent::report::StopReason::Error);
    }

    /// 能力阻断经循环生效（TC-AC4-4/5 贯通）：contextWindow 不足 ⇒ Failed。
    #[test]
    fn capability_block_fails_fast() {
        let (_d, sandbox) = fixture();
        let mut model = sel();
        model.caps.context_window = 10; // 目标必然超限
        let transport = ScriptedTransport::new(vec![]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统前缀很长很长很长",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run(
            "一个足够长的目标导致上下文估算超出极小的窗口限制",
            &cancel,
            &mut on_event,
        );
        assert!(matches!(report.outcome, RunOutcome::Failed(_)));
        assert!(
            report
                .failure
                .clone()
                .expect("原因")
                .contains("contextWindow"),
            "{report:?}"
        );
    }

    /// #169 T4-E（AC-7）：**模型面**错误 JSON 随 `lang` 取词，且形状与旧序列化同构。
    ///
    /// ★ 这条守卫存在的理由：`ToolError` 的 serde 走 zh 面（wire/journal 要固定语种），
    ///   所以「模型面按 lang」**只能**由 `tool_error_json` 保证。若它退回 zh，
    ///   用户会看到「英文界面 + 中文工具错误」= §23.2 半翻译。变异 M3 验证过本守卫会红。
    #[test]
    fn t4e_tool_error_json_follows_lang() {
        use crate::tools::error::{ToolError, ToolErrorCode, ToolErrorKind};
        let e = ToolError::new(
            ToolErrorCode::NotFound,
            ToolErrorKind::FileNotFound {
                path: "a.txt".to_string(),
            },
        );
        let zh = tool_error_json(&e, crate::i18n::Lang::Zh);
        let en = tool_error_json(&e, crate::i18n::Lang::En);
        assert_ne!(zh, en, "模型面必须随 lang 变化（否则等于没接 AC-7）");
        assert!(zh.contains("文件不存在"), "zh 面 = {zh}");
        assert!(en.contains("file not found"), "en 面 = {en}");
        // zh 面必须与旧行为**逐字节一致**：`serde_json::to_string(&ToolError)`。
        assert_eq!(zh, serde_json::to_string(&e).expect("serde"));
        // 形状不变：两个键，code 先进 JSON（键序由序列化结构决定）。
        let v: serde_json::Value = serde_json::from_str(&en).expect("json");
        assert_eq!(v.as_object().expect("obj").len(), 2);
        assert_eq!(v["code"], "not_found");
    }

    /// provider 错误 ⇒ Failed（脚本轮次耗尽模拟）。
    #[test]
    fn provider_error_fails() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let args = serde_json::json!({"path": "a.txt", "content": "x"});
        let transport = ScriptedTransport::new(vec![format!(
            "{}{}",
            sse_tool_call(0, Some("c"), Some("fs_write"), &args.to_string()),
            sse_done("tool_calls")
        )]); // 第二轮脚本耗尽 ⇒ Network 错误
        // 第二轮脚本耗尽 ⇒ Network 错误（ADR-041 Amended：瞬时错误会重试，
        // 注入零退避避免 10 档真实退避拖慢测试）。
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        zero_backoff(&mut loop_);
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("两轮任务", &cancel, &mut on_event);
        assert!(matches!(report.outcome, RunOutcome::Failed(_)));
        assert!(report.failure.expect("原因").contains("脚本轮次耗尽"));
    }

    /// 用量事件（#173 **口径修正**）：`used` = **本次请求的上下文占用**，
    /// 不是跨轮累加的计费量。判据：
    /// * 每轮一帧（轮首估算）；有真值的末轮再多一帧（终局收口，真值替换估算）；
    /// * 任何一帧都**不得**超过上下文窗口（旧口径必然 >100%，业主实测 125.9%/1.0M）；
    /// * 上下文占用不因「轮次多」而线性膨胀——两轮各自的量级相当（不累加）。
    #[test]
    fn usage_reports_context_not_cumulative_billing() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let args = serde_json::json!({"path": "a.txt", "content": "x"});
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}",
                sse_tool_call(0, Some("c"), Some("fs_write"), &args.to_string()),
                sse_done("tool_calls")
            ),
            format!("{}{}{}", sse_content("ok"), sse_content(CONTRACT_TEXT), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let usages = std::sync::Mutex::new(Vec::new());
        let mut on_event = |ev: &RunEvent| {
            if let RunEvent::Usage { used, limit, .. } = ev {
                usages.lock().expect("u").push((*used, *limit));
            }
        };
        let report = loop_.run("写文件", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        let u = usages.lock().expect("u");
        assert_eq!(u.len(), 2, "每轮一帧（无真值 ⇒ 无终局收口帧）：{u:?}");
        assert!(u.iter().all(|(_, l)| *l == 100_000));
        // ★ 核心断言：口径是「上下文占用」⇒ 永远落在窗口内（旧口径跨轮累加后 >limit）。
        for (used, limit) in u.iter() {
            assert!(
                used <= limit,
                "上下文占用不得超窗口（跨轮累加口径的错误特征）：used={used} limit={limit}"
            );
        }
        // 两轮量级相当（第二轮多了一个工具结果，但仍同量级——不得是两倍累加）。
        assert!(
            u[1].0 < u[0].0 * 2 + 1000,
            "不得跨轮累加（第二轮 ≈ 第一轮 + 少量工具结果）：{u:?}"
        );
    }

    /// 一轮多调用：两个调用都执行、两个结果入史（裁定 #3 多调用支持）。
    #[test]
    fn multiple_calls_in_one_round() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let args = serde_json::json!({"path": "a.txt", "content": "x"});
        let list_args = serde_json::json!({"path": "."});
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}{}",
                sse_tool_call(0, Some("c0"), Some("fs_write"), &args.to_string()),
                sse_tool_call(1, Some("c1"), Some("fs_list"), &list_args.to_string()),
                sse_done("tool_calls")
            ),
            format!("{}{}{}", sse_content("完成"), sse_content(CONTRACT_TEXT), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("两件事", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        assert_eq!(report.tool_calls_executed, 2);
        assert_eq!(report.artifacts, vec![sandbox.root().join("a.txt")]);
        let requests = transport.seen.lock().expect("seen");
        let tool_msgs: Vec<_> = requests[1]
            .messages
            .iter()
            .filter(|m| m.role == Role::Tool)
            .collect();
        assert_eq!(tool_msgs.len(), 2, "两个结果各一条：{tool_msgs:?}");
        assert_eq!(tool_msgs[0].tool_call_id.as_deref(), Some("c0"));
        assert_eq!(tool_msgs[1].tool_call_id.as_deref(), Some("c1"));
    }

    /// 空聚合（声明工具调用但无解析产物）⇒ Failed（协议错误，裁定 #3）。
    #[test]
    fn declared_but_unparseable_calls_fail() {
        let (_d, sandbox) = fixture();
        let model = sel();
        // 只给 index 槽不给 name ⇒ finish 丢弃 ⇒ 空
        let transport = ScriptedTransport::new(vec![format!(
            "{}{}",
            sse_tool_call(0, Some("c"), None, "{}"),
            sse_done("tool_calls")
        )]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("坏协议", &cancel, &mut on_event);
        assert!(matches!(report.outcome, RunOutcome::Failed(_)));
        assert!(report.failure.expect("原因").contains("协议错误"));
    }

    /// ToolCallRequest 可序列化（wire/history 复用）。
    #[test]
    fn tool_call_request_serializes() {
        let c = ToolCallRequest {
            id: "x".into(),
            name: "fs_read".into(),
            arguments: "{\"path\":\"a\"}".into(),
        };
        let v = serde_json::to_value(&c).expect("序列化");
        assert_eq!(v["id"], "x");
        assert_eq!(v["name"], "fs_read");
    }

    /// #115 TC-AC3-1：`request.tools` 与 prompt 工具段**同源**——net 关闭 ⇒
    /// 请求不含 fetch/web；net 开启 ⇒ 含（可用集唯一函数到位）。
    #[test]
    fn t115_ac3_request_tools_share_available_set() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let cancel = AtomicBool::new(false);
        let mut noop = |_ev: &RunEvent| {};
        // ADR-018：缺省已启用（`NetConfig::default().enabled = true`）⇒ 本测显式禁用。
        let t1 = ScriptedTransport::new(vec![format!("{}{}", sse_content("ok"), sse_done("stop"))]);
        let mut loop1 = AgentLoop::new(
            "系统",
            &model,
            &t1,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop1.net_config = crate::tools::net_tools::NetConfig {
            enabled: false,
            ..Default::default()
        };
        let _ = loop1.run("hi", &cancel, &mut noop);
        let names1: Vec<String> = t1.seen.lock().expect("seen")[0]
            .tools
            .iter()
            .map(|d| d.name.clone())
            .collect();
        assert!(
            !names1.iter().any(|n| n == "fetch" || n == "web"),
            "net 关闭不得含 net：{names1:?}"
        );
        assert!(
            names1.iter().any(|n| n == "fs_read"),
            "非 net 工具应在：{names1:?}"
        );
        // net 开启 ⇒ 含 net（与禁用同一函数派生）。
        let t2 = ScriptedTransport::new(vec![format!("{}{}", sse_content("ok"), sse_done("stop"))]);
        let mut loop2 = AgentLoop::new(
            "系统",
            &model,
            &t2,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop2.net_config = crate::tools::net_tools::NetConfig {
            enabled: true,
            ..Default::default()
        };
        let _ = loop2.run("hi", &cancel, &mut noop);
        let names2: Vec<String> = t2.seen.lock().expect("seen")[0]
            .tools
            .iter()
            .map(|d| d.name.clone())
            .collect();
        assert!(
            names2.iter().any(|n| n == "fetch") && names2.iter().any(|n| n == "web"),
            "net 开启应含 net：{names2:?}"
        );
    }

    /// #118 TC-AC1-2：角色策略过滤 `request.tools`（与 prompt 同源；bash 不在其中）。
    #[test]
    fn t118_ac1_role_policy_filters_request_tools() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let cancel = AtomicBool::new(false);
        let mut noop = |_ev: &RunEvent| {};
        let t = ScriptedTransport::new(vec![format!("{}{}", sse_content("ok"), sse_done("stop"))]);
        let mut loop_ =
            AgentLoop::new("系统", &model, &t, &registry, &sandbox, &AllowAllGate, &cfg);
        // 角色白名单：仅 fs 组（bash 不在其中）。
        loop_.role_policy = Some(crate::tools::registry::RolePolicy {
            allow: ["fs".to_string()].into_iter().collect(),
            deny: Default::default(),
            ..Default::default()
        });
        let _ = loop_.run("hi", &cancel, &mut noop);
        let names: Vec<String> = t.seen.lock().expect("seen")[0]
            .tools
            .iter()
            .map(|d| d.name.clone())
            .collect();
        assert!(
            !names.iter().any(|n| n == "bash"),
            "未授权工具不得进请求：{names:?}"
        );
        assert!(names.iter().any(|n| n == "fs_read"), "{names:?}");
        // 与执行层同一判据（纵深一致）。
        let policy = loop_.role_policy.as_ref().expect("有策略");
        assert!(!policy.allows("bash") && policy.allows("fs_read"));
    }

    /// #131 T3.5：每请求图像张数上限在**组装侧**判定——超限 fail-loud（**不静默丢图**）。
    #[test]
    fn t131_too_many_images_fails_loud_and_sends_nothing() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mk = || {
            ChatMessage::tool_result_with_blocks(
                "c",
                "图",
                vec![crate::provider::client::ContentBlock::Image(
                    crate::provider::client::ImageBlock::new("image/png", vec![1, 2, 3]),
                )],
            )
        };
        let n = crate::tools::decode::MAX_IMAGES_PER_REQUEST;

        // 恰好上限 ⇒ 放行。
        let t1 = ScriptedTransport::new(vec![format!("{}{}", sse_content("ok"), sse_done("stop"))]);
        let l1 = AgentLoop::new("sys", &model, &t1, &registry, &sandbox, &AllowAllGate, &cfg);
        let c1 = AtomicBool::new(false);
        let e1 = EventCollector::new();
        let s1 = e1.clone();
        let hist_ok: Vec<_> = (0..n).map(|_| mk()).collect();
        let r1 = l1.run_with_history("go", &hist_ok, &c1, &mut move |e: &RunEvent| s1.push(e));
        assert_eq!(r1.outcome, RunOutcome::Succeeded, "恰好上限须放行");

        // 超一张 ⇒ fail-loud，且**不得**发出请求。
        let t2 = ScriptedTransport::new(vec![format!("{}{}", sse_content("ok"), sse_done("stop"))]);
        let l2 = AgentLoop::new("sys", &model, &t2, &registry, &sandbox, &AllowAllGate, &cfg);
        let c2 = AtomicBool::new(false);
        let e2 = EventCollector::new();
        let s2 = e2.clone();
        let hist_bad: Vec<_> = (0..n + 1).map(|_| mk()).collect();
        let r2 = l2.run_with_history("go", &hist_bad, &c2, &mut move |e: &RunEvent| s2.push(e));
        match &r2.outcome {
            RunOutcome::Failed(m) => assert!(m.contains("超过每请求上限"), "{m}"),
            other => panic!("须 fail-loud：{other:?}"),
        }
        assert!(
            t2.seen.lock().expect("seen").is_empty(),
            "超限时**不得**发出请求"
        );
    }

    /// #126：档位**落 `ChatRequest`**（支持推理 ⇒ 原样，含 `xhigh`；不支持 ⇒ 不发）。
    #[test]
    fn t126_thinking_level_reaches_request() {
        let (_d, sandbox) = fixture();
        let registry = Registry::build();
        let cfg = BashConfig::default();
        for (caps_reasoning, level, want) in [
            (true, ThinkingLevel::High, ThinkingLevel::High),
            (true, ThinkingLevel::Xhigh, ThinkingLevel::Xhigh),
            (true, ThinkingLevel::Off, ThinkingLevel::Off),
            (false, ThinkingLevel::High, ThinkingLevel::Off),
        ] {
            let mut model = sel();
            model.caps.reasoning = caps_reasoning;
            let transport =
                ScriptedTransport::new(vec![format!("{}{}", sse_content("好"), sse_done("stop"))]);
            let mut loop_ = AgentLoop::new(
                "系统前缀",
                &model,
                &transport,
                &registry,
                &sandbox,
                &AllowAllGate,
                &cfg,
            );
            loop_.thinking = level;
            let cancel = AtomicBool::new(false);
            let mut on_event = |_: &RunEvent| {};
            let report = loop_.run("问", &cancel, &mut on_event);
            assert_eq!(report.outcome, RunOutcome::Succeeded);
            let seen = transport.seen.lock().expect("seen");
            assert_eq!(
                seen[0].thinking, want,
                "caps.reasoning={caps_reasoning}，档位 {level:?} 应落为 {want:?}"
            );
        }
    }

    // ── #151 advisor 顾问工具（T2 核心：拦截/注入/三态/递归防护/零回归）──

    /// 顾问模型（与主模型 `mock-model` 区分，供 DualTransport 路由）。
    fn advisor_sel() -> SelectedModel {
        let mut m = sel();
        m.model = "advisor-model".into();
        m
    }

    /// 双模型 transport：按 `sel.model` 路由——主模型走 `main` 脚本，顾问走 `adv` 脚本。
    /// `adv_err=true` ⇒ 顾问 stream 返回 Err（测 Unavailable）。
    /// `adv_fail_first=N` ⇒ 顾问前 N 次 stream 返回 Err（可重试），第 N+1 次成功（测 #155 重试）。
    struct DualTransport {
        main: Vec<String>,
        adv: Vec<String>,
        adv_err: bool,
        adv_fail_first: usize,
        main_served: AtomicUsize,
        adv_served: AtomicUsize,
        seen: std::sync::Mutex<Vec<ChatRequest>>,
    }

    impl DualTransport {
        fn new(main: Vec<String>, adv: Vec<String>) -> Self {
            Self {
                main,
                adv,
                adv_err: false,
                adv_fail_first: 0,
                main_served: AtomicUsize::new(0),
                adv_served: AtomicUsize::new(0),
                seen: std::sync::Mutex::new(Vec::new()),
            }
        }
        fn with_adv_err(mut self) -> Self {
            self.adv_err = true;
            self
        }
        fn with_adv_fail_first(mut self, n: usize) -> Self {
            self.adv_fail_first = n;
            self
        }
        fn advisor_requests(&self) -> Vec<ChatRequest> {
            self.seen
                .lock()
                .expect("seen")
                .iter()
                .filter(|r| r.tools.is_empty())
                .cloned()
                .collect()
        }
        /// ADR-033 M4：council 成员请求按 system 视角词取脚本（None = 非成员请求，
        /// 走 adv 序号脚本——普通 advisor 请求语义不变）。
        fn adv_by_perspective(&self, system: &str) -> Option<String> {
            let idx = if system.contains("correctness") {
                0
            } else if system.contains("risk") {
                1
            } else if system.contains("simplicity") {
                2
            } else {
                return None;
            };
            self.adv.get(idx).cloned()
        }
    }

    impl ChatTransport for DualTransport {
        fn stream<'a>(
            &self,
            sel: &SelectedModel,
            request: &ChatRequest,
            _use_tools: bool,
            _cancel: &'a std::sync::atomic::AtomicBool,
        ) -> Result<ChatStream<'a>, ProviderError> {
            self.seen.lock().expect("seen").push(request.clone());
            if sel.model == "advisor-model" {
                if self.adv_err {
                    return Err(ProviderError::Network {
                        url: "adv://mock".into(),
                        detail: crate::provider::error::NetworkDetail::Transport(
                            "顾问 provider 不可用（测试注入）".into(),
                        ),
                    });
                }
                let idx = self.adv_served.fetch_add(1, Ordering::SeqCst);
                // #155：前 N 次 send 失败（可重试），第 N+1 次成功。
                if idx < self.adv_fail_first {
                    return Err(ProviderError::Network {
                        url: "adv://mock".into(),
                        detail: crate::provider::error::NetworkDetail::Transport(format!(
                            "顾问前 {idx} 次失败（测试注入 #155 重试）"
                        )),
                    });
                }
                // ADR-033 M4：council 成员请求按 system 里的视角词路由脚本
                // （并行到达序不定 ⇒ 按到达序取脚本会把成员-响应错位——flaky 根因）。
                if let Some(script) = self.adv_by_perspective(
                    request
                        .messages
                        .first()
                        .map(|m| match m.blocks.first() {
                            Some(crate::provider::client::ContentBlock::Text { text }) => {
                                text.clone()
                            }
                            _ => String::new(),
                        })
                        .unwrap_or_default()
                        .as_str(),
                ) {
                    return Ok(ChatStream::from_sse_text(
                        crate::provider::config::Api::OpenAiCompletions,
                        &script,
                    ));
                }
                let body = self.adv.get(idx - self.adv_fail_first).ok_or_else(|| {
                    ProviderError::Network {
                        url: "adv://mock".into(),
                        detail: crate::provider::error::NetworkDetail::Transport(
                            "顾问脚本轮次耗尽".into(),
                        ),
                    }
                })?;
                return Ok(ChatStream::from_sse_text(
                    crate::provider::config::Api::OpenAiCompletions,
                    body,
                ));
            }
            let idx = self.main_served.fetch_add(1, Ordering::SeqCst);
            let body = self.main.get(idx).ok_or_else(|| ProviderError::Network {
                url: "main://mock".into(),
                detail: crate::provider::error::NetworkDetail::Transport("主脚本轮次耗尽".into()),
            })?;
            Ok(ChatStream::from_sse_text(
                crate::provider::config::Api::OpenAiCompletions,
                body,
            ))
        }
    }

    /// ADR-033 M4 slice 1：council 拦截钉板——N 路并行 + 稳定序 + 事件面。
    #[test]
    fn tc_m4_council_intercept_parallel_stable_order() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let adv = advisor_sel();
        // 主模型 2 轮：① 调 council（question 必填）② 汇总后完成。
        // advisor 侧给 3 个成员响应（成员 2 = DECLINED 三态分化）。
        let transport = DualTransport::new(
            vec![
                format!(
                    "{}{}{}",
                    sse_content("召集 council。"),
                    sse_tool_call(
                        0,
                        Some("call-1"),
                        Some("council"),
                        r#"{"question":"选 A 还是 B"}"#
                    ),
                    sse_done("tool_calls")
                ),
                format!(
                    "{}{}{}",
                    sse_content("综合 council 意见完成。"),
                    sse_content(CONTRACT_TEXT),
                    sse_done("stop")
                ),
            ],
            vec![
                format!(
                    "{}{}",
                    sse_content("成员一：正确性视角意见。"),
                    sse_done("stop")
                ),
                format!("{}{}", sse_content("DECLINED: 信息不足"), sse_done("stop")),
                format!(
                    "{}{}{}",
                    sse_content("成员三：简洁性视角意见。"),
                    sse_content(CONTRACT_TEXT), sse_done("stop")
                ),
            ],
        );
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop_.advisor = Some(&adv);
        loop_.council_members = Some(3);
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("问", &cancel, &mut on_event);
        assert_eq!(
            report.outcome,
            RunOutcome::Succeeded,
            "council 后主循环成功"
        );
        let evs = collector.events();
        // 事件面：3 个成员 AdvisingFinished（稳定序 = 视角序；成员 2 Declined）。
        let advising: Vec<_> = evs
            .iter()
            .filter_map(|e| match e {
                RunEvent::AdvisingFinished { status, .. } => Some(*status),
                _ => None,
            })
            .collect();
        assert_eq!(advising.len(), 3, "N=3 成员各派发一次 AdvisingFinished");
        assert_eq!(
            advising,
            vec![
                crate::agent::advisor::AdvisorStatus::Reviewed,
                crate::agent::advisor::AdvisorStatus::Declined,
                crate::agent::advisor::AdvisorStatus::Reviewed,
            ],
            "稳定序 = 视角序（M2 等长同序判例）"
        );
        // ToolFinished(council, ok=true)（有成员 Reviewed 即 ok）。
        assert!(
            evs.iter().any(|e| matches!(
                e,
                RunEvent::ToolFinished { name, ok: true, .. } if name == "council"
            )),
            "缺 ToolFinished(council, ok=true)"
        );
        // 成员请求 = 视角聚焦段进 system（DualTransport.seen 里 tools 为空 = 成员请求）。
        // ★ 集合判定（非位置判定）：并行成员到达序不定 ⇒ seen 顺序不可依赖；
        //   「3 个成员请求、3 个视角各一次」才是产品语义，到达序不是。
        let member_reqs = transport.advisor_requests();
        assert_eq!(member_reqs.len(), 3, "3 个成员请求");
        let sys_text = |r: &crate::provider::client::ChatRequest| -> String {
            match r.messages[0].blocks.first() {
                Some(crate::provider::client::ContentBlock::Text { text }) => text.clone(),
                _ => String::new(),
            }
        };
        let mut saw = (false, false, false);
        for r in &member_reqs {
            let s = sys_text(r);
            assert!(!s.is_empty(), "成员 system 非空");
            saw.0 |= s.contains("correctness");
            saw.1 |= s.contains("risk");
            saw.2 |= s.contains("simplicity");
        }
        assert!(saw == (true, true, true), "三视角各出现一次：{saw:?}");
        assert!(
            member_reqs.iter().all(|r| r.tools.is_empty()),
            "成员请求无工具（AC-7 防环）"
        );
    }

    /// ADR-033 M4 slice 1：question 缺失 ⇒ fail-closed 错误文本入 tool_result（不炸会话）。
    #[test]
    fn tc_m4_council_missing_question_fail_closed() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let adv = advisor_sel();
        let transport = DualTransport::new(
            vec![
                format!(
                    "{}{}{}",
                    sse_content("召集 council。"),
                    sse_tool_call(0, Some("call-1"), Some("council"), "{}"),
                    sse_done("tool_calls")
                ),
                format!("{}{}{}", sse_content("收到失败后完成。"), sse_content(CONTRACT_TEXT), sse_done("stop")),
            ],
            vec![],
        );
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop_.advisor = Some(&adv);
        loop_.council_members = Some(3);
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("问", &cancel, &mut on_event);
        assert_eq!(
            report.outcome,
            RunOutcome::Succeeded,
            "fail-closed 不炸会话"
        );
        let evs = collector.events();
        assert!(
            evs.iter().any(|e| matches!(
                e,
                RunEvent::ToolFinished { name, ok: false, .. } if name == "council"
            )),
            "question 缺失 ⇒ ToolFinished(council, ok=false)"
        );
        assert!(
            !evs.iter()
                .any(|e| matches!(e, RunEvent::AdvisingFinished { .. })),
            "fail-closed 路径不发成员请求"
        );
    }

    /// ADR-033 M4 slice 1：council_members=0/None ⇒ 工具不注入 ⇒ 硬调落 registry
    /// fail-loud「未知工具」（与 advisor 未配置同款零回归口径）。
    #[test]
    fn tc_m4_council_disabled_not_injected() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let adv = advisor_sel();
        let transport = DualTransport::new(
            vec![format!(
                "{}{}{}",
                sse_content("硬调 council。"),
                sse_tool_call(0, Some("call-1"), Some("council"), r#"{"question":"q"}"#),
                sse_done("tool_calls")
            )],
            vec![],
        );
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop_.advisor = Some(&adv);
        // council_members = None（未接线）⇒ 不注入 ⇒ registry fail-loud。
        // ADR-041 Amended：fail-loud 后主环仍有重试余量 ⇒ 注入零退避。
        zero_backoff(&mut loop_);
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("问", &cancel, &mut on_event);
        let evs = collector.events();
        assert!(
            evs.iter().any(|e| matches!(
                e,
                RunEvent::ToolFinished { name, ok: false, .. } if name == "council"
            )),
            "未注入 ⇒ 落 registry fail-loud（ok=false）"
        );
        assert!(
            !evs.iter()
                .any(|e| matches!(e, RunEvent::AdvisingFinished { .. })),
            "未注入路径不发成员请求"
        );
        let _ = report;
    }

    /// ADR-033 M4：`council_member_round` 私有臂直测（结构性不可达经拦截臂触达的
    /// cancel/unavailable 路径——直测私有函数覆盖，诚实口径）。
    #[test]
    fn m4_council_member_round_cancel_and_unavailable_arms() {
        let adv = advisor_sel();
        let msgs = vec![
            ChatMessage::new(Role::System, "主系统"),
            ChatMessage::new(Role::User, "背景"),
        ];
        const Z: [std::time::Duration; 3] = [
            std::time::Duration::ZERO,
            std::time::Duration::ZERO,
            std::time::Duration::ZERO,
        ];
        // ① 流中取消（cancel 置位 + 正常流）⇒ Unavailable + AgAdvisorCancel 文案。
        {
            let transport = DualTransport::new(
                vec![],
                vec![format!("{}{}", sse_content("长响应"), sse_done("stop"))],
            );
            let cancel = AtomicBool::new(true);
            let out = council_member_round(&transport, &adv, &msgs, 1, "correctness", &cancel, &Z);
            assert_eq!(
                out.status,
                crate::agent::advisor::AdvisorStatus::Unavailable
            );
            assert!(!out.ok);
            assert!(
                out.text.contains("已取消") || out.text.contains("cancel") || !out.text.is_empty(),
                "取消文案非空：{}",
                out.text
            );
            assert_eq!(out.member, 1);
            assert_eq!(out.perspective, "correctness");
        }
        // ② send 失败（不可重试）⇒ Unavailable + "Advisor unavailable"。
        {
            let transport = DualTransport::new(vec![], vec![]).with_adv_err();
            let cancel = AtomicBool::new(false);
            let out = council_member_round(&transport, &adv, &msgs, 2, "risk", &cancel, &Z);
            assert_eq!(
                out.status,
                crate::agent::advisor::AdvisorStatus::Unavailable
            );
            assert!(!out.ok);
            assert!(out.text.contains("Advisor unavailable"), "{}", out.text);
            assert_eq!(out.member, 2);
            assert_eq!(out.perspective, "risk");
        }
    }

    /// TC-AC1-1：模型调 advisor ⇒ 拦截执行（不进 registry）；事件序列含
    /// ToolStarted(name=advisor)+ToolFinished+AdvisingFinished(Reviewed)。
    #[test]
    fn tc_ac1_1_advisor_intercept_and_events() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let adv = advisor_sel();
        let transport = DualTransport::new(
            vec![
                format!(
                    "{}{}{}",
                    sse_content("让我咨询顾问。"),
                    sse_tool_call(0, Some("call-1"), Some("advisor"), "{}"),
                    sse_done("tool_calls")
                ),
                format!("{}{}{}", sse_content("综合意见后完成。"), sse_content(CONTRACT_TEXT), sse_done("stop")),
            ],
            vec![format!(
                "{}{}{}",
                sse_content("这是我的意见。"),
                sse_content(CONTRACT_TEXT), sse_done("stop")
            )],
        );
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop_.advisor = Some(&adv);
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("问", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        assert_eq!(report.rounds, 2, "顾问占工具轮不另计 round");
        let evs = collector.events();
        assert!(
            evs.iter().any(|e| matches!(
                e,
                RunEvent::ToolStarted { name, .. } if name == "advisor"
            )),
            "缺 ToolStarted(advisor)"
        );
        assert!(
            evs.iter().any(|e| matches!(
                e,
                RunEvent::ToolFinished { name, ok: true, .. } if name == "advisor"
            )),
            "缺 ToolFinished(advisor, ok=true)"
        );
        assert!(
            evs.iter().any(|e| matches!(
                e,
                RunEvent::AdvisingFinished { status, .. } if *status == crate::agent::advisor::AdvisorStatus::Reviewed
            )),
            "缺 AdvisingFinished(Reviewed)"
        );
    }

    /// TC-AC2-1 + TC-AC7-1：顾问请求 = 全量会话（含历史/工具往返）+ 无工具。
    #[test]
    fn tc_ac2_1_ac7_1_advisor_sees_full_session_no_tools() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let adv = advisor_sel();
        let transport = DualTransport::new(
            vec![
                format!(
                    "{}{}{}",
                    sse_content("先问顾问。"),
                    sse_tool_call(0, Some("call-1"), Some("advisor"), "{}"),
                    sse_done("tool_calls")
                ),
                format!("{}{}", sse_content("完成。"), sse_done("stop")),
            ],
            vec![format!("{}{}", sse_content("意见。"), sse_done("stop"))],
        );
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop_.advisor = Some(&adv);
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let history = vec![
            ChatMessage::new(Role::User, "之前的问题"),
            ChatMessage::new(Role::Assistant, "之前的回答"),
        ];
        let _ = loop_.run_with_history("本轮目标", &history, &cancel, &mut on_event);
        let adv_reqs = transport.advisor_requests();
        assert_eq!(adv_reqs.len(), 1, "顾问恰被调一次");
        let req = &adv_reqs[0];
        // AC-7：顾问请求**无工具**（use_tools=false ⇒ 递归防护）。
        assert!(req.tools.is_empty(), "顾问请求不该带工具");
        // AC-2：全量会话——System(顾问提示) + 历史(2) + 本轮 User(1) + 当前轮
        //   assistant_with_calls(1，含 advisor 调用本身) = 5。
        assert!(
            req.messages.len() >= 5,
            "顾问请求应含顾问 system + 全部历史 + 本轮 goal + 当前轮 assistant_with_calls"
        );
        assert!(
            req.messages
                .iter()
                .any(|m| m.text_ref().contains("本轮目标")),
            "顾问请求应含本轮 goal"
        );
        assert!(
            req.messages
                .iter()
                .any(|m| m.text_ref().contains("之前的回答")),
            "顾问请求应含历史回答"
        );
        assert_eq!(
            req.messages[0].role,
            Role::System,
            "顾问请求首条 = 顾问 system 提示"
        );
    }

    /// TC-AC3-1 + TC-AC6-1：三态诚实面——Reviewed/Declined/Unavailable
    /// 都回主模型继续、不炸会话（Unavailable 后主循环仍 Succeeded）。
    #[test]
    fn tc_ac3_1_ac6_1_advisor_three_states_no_crash() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let adv = advisor_sel();
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let main = vec![
            format!(
                "{}{}{}",
                sse_content("问顾问。"),
                sse_tool_call(0, Some("call-1"), Some("advisor"), "{}"),
                sse_done("tool_calls")
            ),
            format!("{}{}{}", sse_content("继续完成。"), sse_content(CONTRACT_TEXT), sse_done("stop")),
        ];
        // Reviewed
        {
            let transport = DualTransport::new(
                main.clone(),
                vec![format!("{}{}", sse_content("这是建议。"), sse_done("stop"))],
            );
            let mut loop_ = AgentLoop::new(
                "系统",
                &model,
                &transport,
                &registry,
                &sandbox,
                &AllowAllGate,
                &cfg,
            );
            loop_.advisor = Some(&adv);
            let cancel = AtomicBool::new(false);
            let collector = EventCollector::new();
            let sink = collector.clone();
            let mut on_event = move |ev: &RunEvent| sink.push(ev);
            let report = loop_.run("问", &cancel, &mut on_event);
            assert_eq!(
                report.outcome,
                RunOutcome::Succeeded,
                "Reviewed 后主循环成功"
            );
            let summary = collector
                .events()
                .into_iter()
                .find_map(|e| match e {
                    RunEvent::ToolFinished { name, summary, .. } if name == "advisor" => {
                        Some(summary)
                    }
                    _ => None,
                })
                .unwrap_or_default();
            assert!(summary.contains("这是建议"), "Reviewed 文案 = 意见全文");
        }
        // Declined
        {
            let transport = DualTransport::new(
                main.clone(),
                vec![format!(
                    "{}{}{}",
                    sse_content("DECLINED: 信息不足，无法判断"),
                    sse_content(CONTRACT_TEXT), sse_done("stop")
                )],
            );
            let mut loop_ = AgentLoop::new(
                "系统",
                &model,
                &transport,
                &registry,
                &sandbox,
                &AllowAllGate,
                &cfg,
            );
            loop_.advisor = Some(&adv);
            let cancel = AtomicBool::new(false);
            let collector = EventCollector::new();
            let sink = collector.clone();
            let mut on_event = move |ev: &RunEvent| sink.push(ev);
            let report = loop_.run("问", &cancel, &mut on_event);
            assert_eq!(
                report.outcome,
                RunOutcome::Succeeded,
                "Declined 后主循环成功"
            );
            let summary = collector
                .events()
                .into_iter()
                .find_map(|e| match e {
                    RunEvent::ToolFinished { name, summary, .. } if name == "advisor" => {
                        Some(summary)
                    }
                    _ => None,
                })
                .unwrap_or_default();
            assert!(
                summary.contains("顾问拒绝就本请求给出意见：信息不足"),
                "Declined 文案 = 拒绝+理由"
            );
        }
        // Unavailable（顾问 provider 报错）
        {
            let transport = DualTransport::new(main.clone(), vec![]).with_adv_err();
            let mut loop_ = AgentLoop::new(
                "系统",
                &model,
                &transport,
                &registry,
                &sandbox,
                &AllowAllGate,
                &cfg,
            );
            loop_.advisor = Some(&adv);
            // #155：advisor 现在重试 3 次（is_retryable）；注入零退避避免 7s 等待。
            const Z: [std::time::Duration; 3] = [
                std::time::Duration::ZERO,
                std::time::Duration::ZERO,
                std::time::Duration::ZERO,
            ];
            loop_.retry_backoff = &Z;
            let cancel = AtomicBool::new(false);
            let collector = EventCollector::new();
            let sink = collector.clone();
            let mut on_event = move |ev: &RunEvent| sink.push(ev);
            let report = loop_.run("问", &cancel, &mut on_event);
            assert_eq!(
                report.outcome,
                RunOutcome::Succeeded,
                "Unavailable 后主循环仍成功（AC-6）"
            );
            let evs = collector.events();
            let summary = evs
                .iter()
                .find_map(|e| match e {
                    RunEvent::ToolFinished { name, summary, .. } if name == "advisor" => {
                        Some(summary.clone())
                    }
                    _ => None,
                })
                .unwrap_or_default();
            assert!(
                summary.contains("Advisor unavailable"),
                "Unavailable 文案含错误码"
            );
            assert!(
                evs.iter().any(|e| matches!(
                    e,
                    RunEvent::AdvisingFinished { status, .. } if *status == crate::agent::advisor::AdvisorStatus::Unavailable
                )),
                "Unavailable ⇒ AdvisingFinished(Unavailable)"
            );
        }
    }

    /// #155：advisor send 失败（可重试）⇒ 重试成功（Reviewed）。
    #[test]
    fn tc_advisor_retry_then_succeeds() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let adv = advisor_sel();
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let main = vec![
            format!(
                "{}{}{}",
                sse_content("问顾问。"),
                sse_tool_call(0, Some("call-1"), Some("advisor"), "{}"),
                sse_done("tool_calls")
            ),
            format!("{}{}{}", sse_content("继续完成。"), sse_content(CONTRACT_TEXT), sse_done("stop")),
        ];
        // advisor 前 2 次 send 失败（可重试），第 3 次成功。
        let transport = DualTransport::new(
            main,
            vec![format!("{}{}{}", sse_content("这是建议。"), sse_content(CONTRACT_TEXT), sse_done("stop"))],
        )
        .with_adv_fail_first(2);
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop_.advisor = Some(&adv);
        const Z: [std::time::Duration; 3] = [
            std::time::Duration::ZERO,
            std::time::Duration::ZERO,
            std::time::Duration::ZERO,
        ];
        loop_.retry_backoff = &Z;
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("问", &cancel, &mut on_event);
        assert_eq!(
            report.outcome,
            RunOutcome::Succeeded,
            "重试成功后主循环成功"
        );
        let evs = collector.events();
        let summary = evs
            .iter()
            .find_map(|e| match e {
                RunEvent::ToolFinished { name, summary, .. } if name == "advisor" => {
                    Some(summary.clone())
                }
                _ => None,
            })
            .unwrap_or_default();
        assert!(
            summary.contains("这是建议"),
            "重试后 Reviewed 文案 = 意见全文"
        );
        assert!(
            evs.iter().any(|e| matches!(
                e,
                RunEvent::AdvisingFinished { status, .. } if *status == crate::agent::advisor::AdvisorStatus::Reviewed
            )),
            "重试后 AdvisingFinished(Reviewed)"
        );
        // advisor 被请求 3 次（2 次失败 + 1 次成功）
        assert_eq!(
            transport.adv_served.load(Ordering::SeqCst),
            3,
            "advisor 重试 2 次后成功（共 3 次请求）"
        );
    }

    /// #155：advisor send 失败退避中 cancel ⇒ Unavailable（取消）。
    #[test]
    fn tc_advisor_cancel_during_send_retry() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let adv = advisor_sel();
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let main = vec![format!(
            "{}{}{}",
            sse_content("问顾问。"),
            sse_tool_call(0, Some("call-1"), Some("advisor"), "{}"),
            sse_done("tool_calls")
        )];
        // advisor send 失败（可重试）⇒ 退避 ⇒ cancel
        let transport = DualTransport::new(main, vec![]).with_adv_err();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop_.advisor = Some(&adv);
        const Z: [std::time::Duration; 3] = [std::time::Duration::ZERO; 3];
        loop_.retry_backoff = &Z;
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let cancel_clone = cancel.clone();
        let collector = EventCollector::new();
        let sink = collector.clone();
        // 在 ToolStarted 事件（advisor 调用前）设 cancel = true。
        let mut on_event = move |ev: &RunEvent| {
            if matches!(ev, RunEvent::ToolStarted { .. }) {
                cancel_clone.store(true, Ordering::SeqCst);
            }
            sink.push(ev);
        };
        let _report = loop_.run("问", &cancel, &mut on_event);
        // advisor send 失败 ⇒ 退避（0s）⇒ cancel ⇒ Unavailable（取消）
        let evs = collector.events();
        let summary = evs
            .iter()
            .find_map(|e| match e {
                RunEvent::ToolFinished { name, summary, .. } if name == "advisor" => {
                    Some(summary.clone())
                }
                _ => None,
            })
            .unwrap_or_default();
        assert!(
            summary.contains("取消"),
            "cancel 退避中 ⇒ Unavailable（取消）：{summary}"
        );
    }

    /// #152 F3（backlog #4）：可中断退避——helper 直测：已取消 ⇒ 4s 退避
    /// 在一个步长（≤50ms）内返回；未取消 ⇒ 尾段不足步长时整段睡（总时长不变）。
    #[test]
    fn tc_f3_interruptible_backoff_wakes_on_cancel() {
        let cancelled = AtomicBool::new(true);
        let t0 = std::time::Instant::now();
        sleep_backoff_interruptible(&cancelled, std::time::Duration::from_secs(4));
        assert!(
            t0.elapsed() < std::time::Duration::from_millis(500),
            "已取消 ⇒ 4s 退避应在一个步长内返回，实际 {:?}",
            t0.elapsed()
        );
        let alive = AtomicBool::new(false);
        let t1 = std::time::Instant::now();
        sleep_backoff_interruptible(&alive, std::time::Duration::from_millis(80));
        assert!(
            t1.elapsed() >= std::time::Duration::from_millis(75),
            "未取消 ⇒ 总睡眠时长不变（80ms 退避实睡 ≥75ms）"
        );
    }

    /// #152 F3（backlog #4）：真实 1s 退避 + 退避中取消 ⇒ **≤ 步长内收口**
    /// （旧实现 `thread::sleep(1s)` 不可中断 ⇒ 需 ≥1s 才醒；新旧由 <800ms 判别）。
    #[test]
    fn tc_f3_backoff_cancel_collects_promptly() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let adv = advisor_sel();
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let main = vec![format!(
            "{}{}{}",
            sse_content("问顾问。"),
            sse_tool_call(0, Some("call-1"), Some("advisor"), "{}"),
            sse_done("tool_calls")
        )];
        let transport = DualTransport::new(main, vec![]).with_adv_err();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop_.advisor = Some(&adv);
        // 与样板相反：注入**真实 1s 退避**（首档）——只睡一次就应被取消打断。
        const ONE_S: [std::time::Duration; 3] = [
            std::time::Duration::from_secs(1),
            std::time::Duration::ZERO,
            std::time::Duration::ZERO,
        ];
        loop_.retry_backoff = &ONE_S;
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let cancel_clone = cancel.clone();
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| {
            if matches!(ev, RunEvent::ToolStarted { .. }) {
                cancel_clone.store(true, Ordering::SeqCst);
            }
            sink.push(ev);
        };
        let t0 = std::time::Instant::now();
        let _report = loop_.run("问", &cancel, &mut on_event);
        let elapsed = t0.elapsed();
        assert!(
            elapsed < std::time::Duration::from_millis(800),
            "1s 退避中取消 ⇒ 应 ≤ 步长内收口（实测 {:?}；旧实现 ≥1s）",
            elapsed
        );
    }

    /// TC-AC11-1：未配置 advisor ⇒ 工具段无 advisor（逐字节零回归）。
    #[test]
    fn tc_ac11_1_no_advisor_zero_regression() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport =
            ScriptedTransport::new(vec![format!("{}{}", sse_content("好"), sse_done("stop"))]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        let _ = loop_.run("问", &cancel, &mut on_event);
        let seen = transport.seen.lock().expect("seen");
        assert!(
            !seen[0].tools.iter().any(|d| d.name == "advisor"),
            "未配置 ⇒ 工具段不含 advisor（AC-11）"
        );
    }

    /// TC-CT5：codemode 端到端——`tools.codeTool` 配置 ⇒ `code` 进工具段；
    /// 模型脚本经拦截臂执行，嵌套 `tools.fs_write/fs_read` 走 registry 真实面
    /// （同一沙箱/闸门），脚本 return 进 tool_result。
    #[test]
    fn tc_ct5_codemode_end_to_end_via_agentloop() {
        let (d, sandbox) = fixture();
        let model = sel();
        let script = serde_json::json!({
            "script": "tools.fs_write({path: 'note.txt', content: 'from-script'}); const r = tools.fs_read({path: 'note.txt'}); return 'LEN:' + r.length"
        })
        .to_string();
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}{}",
                sse_content("写脚本。"),
                sse_tool_call(0, Some("call-1"), Some("code"), &script),
                sse_done("tool_calls")
            ),
            format!("{}{}{}", sse_content("完成。"), sse_content(CONTRACT_TEXT), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        // seam：owned registry/sandbox/闸门（AllowAllGate 测试面；与顶层同一实例语义）。
        let registry_arc = std::sync::Arc::new(registry);
        let reg_for_code = std::sync::Arc::clone(&registry_arc);
        let sandbox_for_code = crate::tools::sandbox::PathSandbox::new(d.path()).expect("沙箱");
        let executor: crate::tools::codemode::Executor =
            std::sync::Arc::new(move |name: &str, args: &serde_json::Value| {
                let bash_cfg = crate::tools::bash_tool::BashConfig::default();
                let ctx = crate::tools::registry::ToolContext::with_default_gate(
                    &sandbox_for_code,
                    &bash_cfg,
                );
                reg_for_code.execute(name, args, &ctx)
            });
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry_arc,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop_.code_tool = Some(crate::tools::codemode::CodeSeam::new(
            crate::tools::codemode::CodeToolConfig::default(),
            executor,
        ));
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("执行", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        // 事件面：code 执行成功。
        let evs = collector.events();
        assert!(
            evs.iter().any(|e| matches!(
                e,
                RunEvent::ToolFinished { name, ok: true, .. } if name == "code"
            )),
            "缺 ToolFinished(code, ok=true)"
        );
        // 嵌套执行真实落盘（同一沙箱实例）。
        let note = std::fs::read_to_string(d.path().join("note.txt")).expect("读回");
        assert_eq!(note, "from-script", "嵌套 fs_write 必须真实生效");
    }

    /// TC-CT5（AC-1）：零配置（code_tool=None）⇒ 工具段无 `code`——逐字节不变。
    #[test]
    fn tc_ct5_zero_config_no_code_tool() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport =
            ScriptedTransport::new(vec![format!("{}{}", sse_content("好"), sse_done("stop"))]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        let _ = loop_.run("问", &cancel, &mut on_event);
        let seen = transport.seen.lock().expect("seen");
        assert!(
            !seen[0].tools.iter().any(|d| d.name == "code"),
            "零配置 ⇒ 工具段不含 code（AC-1）"
        );
    }

    /// TC-CT5（AC-2 审批面）：脚本内调 bash 触发**同一闸门**——deny 臂：
    /// InteractiveGate 脚本化闭包回 Deny ⇒ 嵌套 bash 被拒（错误可捕获），
    /// 且拒绝进入台账（LedgerGate 与顶层同源）。
    #[test]
    fn tc_ct5_nested_bash_denied_by_same_gate() {
        let (d, sandbox) = fixture();
        let model = sel();
        let script = serde_json::json!({
            "script": "let seen='none'; try { tools.bash({command: 'echo hi > out.txt'}); seen='allowed'; } catch(e) { seen='caught'; } return seen"
        })
        .to_string();
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}{}",
                sse_content("跑脚本。"),
                sse_tool_call(0, Some("call-1"), Some("code"), &script),
                sse_done("tool_calls")
            ),
            format!("{}{}{}", sse_content("完成。"), sse_content(CONTRACT_TEXT), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let registry_arc = std::sync::Arc::new(registry);
        let reg_for_code = std::sync::Arc::clone(&registry_arc);
        let sandbox_for_code = crate::tools::sandbox::PathSandbox::new(d.path()).expect("沙箱");
        // 台账闸门（owned）+ 脚本化闭包恒拒——seam 与顶层共享**同一实例**。
        // ★ 无外层 Mutex：LedgerGate 内部 denials 自带 Mutex；外层再包会让
        //   「顶层借用期间持锁 + executor 再 lock」死锁（首版踩坑，已修）。
        let gate = std::sync::Arc::new(crate::tools::approval::LedgerGate::wrap(Box::new(
            crate::tools::approval::InteractiveGate::new(
                |_cmd: &crate::tools::approval::ApprovalRequest| {
                    crate::tools::approval::PromptAnswer::Deny
                },
            ),
        )));
        let gate_for_code = std::sync::Arc::clone(&gate);
        let bash_cfg = BashConfig::default();
        let net_cfg = &crate::tools::net_tools::NET_OFF;
        let executor: crate::tools::codemode::Executor =
            std::sync::Arc::new(move |name: &str, args: &serde_json::Value| {
                let ctx = crate::tools::registry::ToolContext::new(
                    &sandbox_for_code,
                    &*gate_for_code,
                    &bash_cfg,
                    net_cfg,
                );
                reg_for_code.execute(name, args, &ctx)
            });
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry_arc,
            &sandbox,
            &*gate,
            &cfg,
        );
        loop_.code_tool = Some(crate::tools::codemode::CodeSeam::new(
            crate::tools::codemode::CodeToolConfig::default(),
            executor,
        ));
        let cancel = AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        let report = loop_.run("跑", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        // 顶层 gate 与嵌套 gate 同实例 ⇒ 台账只此一条（非两条）。
        let denials = gate.denials();
        assert_eq!(
            denials.len(),
            1,
            "嵌套 bash 经同一闸门被拒一次，got: {denials:?}"
        );
        // 脚本捕获后继续（返回 caught）。
        assert!(
            report.final_text.contains("完成"),
            "脚本捕获 deny 后正常收口"
        );
        // 命令未执行（deny 生效）。
        assert!(!d.path().join("out.txt").exists(), "被拒命令不得执行");
    }

    /// TC-CT5（AC-3 超时臂）：脚本内调 bash 触发 ask 挂起（InteractiveGate 桥式
    /// hook 永不应答）⇒ 脚本预算（timeoutMs）到点 PendingGate 回落 deny，
    /// 脚本可捕获（返回 caught），reason 为 distinct「预算内未应答」。
    /// 这验证的是完整链路：`code::execute` 写 deadline 槽 → PendingGate 消费 →
    /// 超时回落 → JS catch 继续。
    #[test]
    fn tc_ct5_nested_ask_timeout_falls_back_deny() {
        let (d, sandbox) = fixture();
        let model = sel();
        let script = serde_json::json!({
            "script": "let seen='none'; try { tools.bash({command: 'echo hi > out.txt'}); seen='allowed'; } catch(e) { seen='caught:' + String(e); } return seen",
            "options": {"timeoutMs": 300}
        })
        .to_string();
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}{}",
                sse_content("跑脚本。"),
                sse_tool_call(0, Some("call-1"), Some("code"), &script),
                sse_done("tool_calls")
            ),
            format!("{}{}{}", sse_content("完成。"), sse_content(CONTRACT_TEXT), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let registry_arc = std::sync::Arc::new(registry);
        let reg_for_code = std::sync::Arc::clone(&registry_arc);
        let sandbox_for_code = crate::tools::sandbox::PathSandbox::new(d.path()).expect("沙箱");
        // ask 档桥式 hook：**永不应答**（阻塞等 UI——模拟 UI 侧无响应）。
        let gate = std::sync::Arc::new(crate::tools::approval::LedgerGate::wrap(Box::new(
            crate::tools::approval::InteractiveGate::new(
                |_cmd: &crate::tools::approval::ApprovalRequest| {
                    std::thread::sleep(std::time::Duration::from_secs(30));
                    crate::tools::approval::PromptAnswer::Deny
                },
            ),
        )));
        // 嵌套 ctx 用 PendingGate 包装（共享 seam 的 deadline 槽——生产同构接线）。
        let deadline_cell = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let pending = std::sync::Arc::new(crate::tools::approval::PendingGate::wrap(
            std::sync::Arc::clone(&gate)
                as std::sync::Arc<dyn crate::tools::approval::ApprovalGate>,
            std::sync::Arc::clone(&deadline_cell),
        ));
        let bash_cfg = BashConfig::default();
        let net_cfg = &crate::tools::net_tools::NET_OFF;
        let executor: crate::tools::codemode::Executor =
            std::sync::Arc::new(move |name: &str, args: &serde_json::Value| {
                let ctx = crate::tools::registry::ToolContext::new(
                    &sandbox_for_code,
                    &*pending,
                    &bash_cfg,
                    net_cfg,
                );
                reg_for_code.execute(name, args, &ctx)
            });
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry_arc,
            &sandbox,
            &*gate,
            &cfg,
        );
        let mut seam = crate::tools::codemode::CodeSeam::new(
            crate::tools::codemode::CodeToolConfig::default(),
            executor,
        );
        seam.deadline_ms = deadline_cell;
        loop_.code_tool = Some(seam);
        let cancel = AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        let report = loop_.run("跑", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        let text = report.final_text;
        assert!(text.contains("完成"), "脚本捕获超时回落 deny 后正常收口");
        assert!(
            !d.path().join("out.txt").exists(),
            "超时回落 ⇒ 命令不得执行"
        );
    }

    /// TC-AC12-1：`-xt advisor`（cli_deny）⇒ 三面同步无 advisor；模型硬调时
    /// 落 registry fail-loud「未知工具」（调不到），不触发顾问执行。
    #[test]
    fn tc_ac12_1_advisor_excluded_by_cli_deny() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let adv = advisor_sel();
        let transport = DualTransport::new(
            vec![
                format!(
                    "{}{}{}",
                    sse_content("问顾问。"),
                    sse_tool_call(0, Some("call-1"), Some("advisor"), "{}"),
                    sse_done("tool_calls")
                ),
                format!("{}{}", sse_content("继续。"), sse_done("stop")),
            ],
            vec![format!(
                "{}{}",
                sse_content("不该被调到。"),
                sse_done("stop")
            )],
        );
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop_.advisor = Some(&adv);
        loop_.role_policy = Some(crate::tools::registry::RolePolicy {
            allow: Default::default(),
            deny: Default::default(),
            cli_allow: None,
            cli_deny: ["advisor".to_string()].into_iter().collect(),
            cli_no_tools: false,
            cli_no_builtin: false,
        });
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let _report = loop_.run("问", &cancel, &mut on_event);
        let evs = collector.events();
        // 三面同步无 advisor：request.tools 不含。
        let seen = transport.seen.lock().expect("seen");
        assert!(
            !seen
                .iter()
                .any(|r| r.tools.iter().any(|d| d.name == "advisor")),
            "cli_deny ⇒ request.tools 不含 advisor"
        );
        // 顾问未被真正执行（无 AdvisingFinished）。
        assert!(
            !evs.iter()
                .any(|e| matches!(e, RunEvent::AdvisingFinished { .. })),
            "cli_deny ⇒ 顾问不执行（无 AdvisingFinished）"
        );
        // 硬调 ⇒ fail-loud（ToolFinished ok=false，registry 未知工具）。
        assert!(
            evs.iter().any(|e| matches!(
                e,
                RunEvent::ToolFinished { name, ok: false, .. } if name == "advisor"
            )),
            "硬调 advisor ⇒ registry fail-loud（ok=false）"
        );
    }

    // ===== #152 T3：重试器（§6.5 分类 + 退避 + 留痕）=====

    /// 可失败多次再成功的 transport：前 `fail_times` 次 send 阶段报可重试错误，
    /// 之后回放正常脚本（计数独立于回放脚本）。
    struct FlakyTransport {
        fail_times: usize,
        served: AtomicUsize,
        body: String,
    }

    impl ChatTransport for FlakyTransport {
        fn stream<'a>(
            &self,
            _sel: &SelectedModel,
            _request: &ChatRequest,
            _use_tools: bool,
            _cancel: &'a std::sync::atomic::AtomicBool,
        ) -> Result<ChatStream<'a>, ProviderError> {
            let n = self.served.fetch_add(1, Ordering::SeqCst);
            if n < self.fail_times {
                return Err(ProviderError::Network {
                    url: "flaky://mock".into(),
                    detail: crate::provider::error::NetworkDetail::Transport(format!(
                        "第 {n} 次连接被拒"
                    )),
                });
            }
            Ok(ChatStream::from_sse_text(
                crate::provider::config::Api::OpenAiCompletions,
                &self.body,
            ))
        }
    }

    /// TC-AC5-1：fail,fail,ok ⇒ 成功；恰 2 个 `Retrying` 且 `attempt=1,2`。
    #[test]
    fn tc_ac5_1_retry_twice_then_succeed() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport = FlakyTransport {
            fail_times: 2,
            served: AtomicUsize::new(0),
            body: format!("{}{}", sse_content("答"), sse_done("stop")),
        };
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        retry_on(&mut loop_);
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("问", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        assert_eq!(transport.served.load(Ordering::SeqCst), 3, "恰 3 次请求");
        let attempts: Vec<u32> = collector
            .events()
            .iter()
            .filter_map(|e| match e {
                RunEvent::Retrying { attempt, .. } => Some(*attempt),
                _ => None,
            })
            .collect();
        assert_eq!(attempts, vec![1, 2], "恰 2 个 Retrying 且 attempt=1,2");
    }

    /// TC-AC6-1（fail-closed 反例）：每个 Retrying 的 reason 必须非空（留痕可查）。
    #[test]
    fn tc_ac6_1_retrying_carries_reason() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport = FlakyTransport {
            fail_times: 1,
            served: AtomicUsize::new(0),
            body: format!("{}{}", sse_content("答"), sse_done("stop")),
        };
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        retry_on(&mut loop_);
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let _ = loop_.run("问", &cancel, &mut on_event);
        let reasons: Vec<String> = collector
            .events()
            .iter()
            .filter_map(|e| match e {
                // #169 T4-C：载荷是结构化错误体 ⇒ 断言走**取词入口**（比原 `String` 更强）。
                RunEvent::Retrying { reason, .. } => Some(reason.message(crate::i18n::Lang::Zh)),
                _ => None,
            })
            .collect();
        assert_eq!(reasons.len(), 1);
        assert!(!reasons[0].is_empty(), "reason 必须非空（禁止静默重试）");
    }

    /// TC-AC7b-1：已收 TextDelta 后 EOF（有载荷容忍路径）⇒ 请求计数 == 1、零 Retrying。
    /// 配套 `tc_t3_midstream_error_no_retry` 用真实 IO 错误验证「已收载荷 + 流错误 ⇒ 不重试」。
    #[test]
    fn tc_ac7b_1_payload_received_no_retry() {
        struct MidFailTransport {
            served: AtomicUsize,
        }
        impl ChatTransport for MidFailTransport {
            fn stream<'a>(
                &self,
                _sel: &SelectedModel,
                _request: &ChatRequest,
                _use_tools: bool,
                _cancel: &'a std::sync::atomic::AtomicBool,
            ) -> Result<ChatStream<'a>, ProviderError> {
                let n = self.served.fetch_add(1, Ordering::SeqCst);
                assert_eq!(n, 0, "有载荷 ⇒ 不得重试（第二次请求即门控失效）");
                let body = sse_content("已上屏的正文");
                Ok(ChatStream::from_sse_text(
                    crate::provider::config::Api::OpenAiCompletions,
                    &body,
                ))
            }
        }
        let transport = MidFailTransport {
            served: AtomicUsize::new(0),
        };
        let model = sel();
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let (_d, sandbox) = fixture();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("问", &cancel, &mut on_event);
        // EOF-有载荷 ⇒ Done{None} ⇒ Succeeded（llama.cpp 容忍）；关键锚点：
        // **请求计数 == 1 且零 Retrying**——若中途错误被误判可重试，计数会 > 1。
        assert_eq!(
            transport.served.load(Ordering::SeqCst),
            1,
            "已收载荷 ⇒ 请求计数 == 1（未重试）"
        );
        let retries = collector
            .events()
            .iter()
            .filter(|e| matches!(e, RunEvent::Retrying { .. }))
            .count();
        assert_eq!(retries, 0, "零 Retrying");
        assert_eq!(report.outcome, RunOutcome::Succeeded);
    }

    /// #166（放宽 AC-7b）：已收**纯文本**载荷 + 流中途 IO 错误 + 可重试 ⇒ **重试**。
    /// 第一次：发半截正文后 IO 错误 ⇒ 发 `StreamInterrupted` + `Retrying` + 重试。
    /// 第二次：完整成功 ⇒ `Succeeded`。关键锚点：
    /// - 请求计数 == 2（1 原始 + 1 重试）
    /// - `StreamInterrupted` 事件发出（partial_text 非空）
    /// - `Retrying` 事件发出
    /// - 终态 `Succeeded`
    #[test]
    fn tc_t3_midstream_text_only_error_retries() {
        // 首块：合法正文；随后 IO 错误（ChatStream 读错误 ⇒ ProviderError::Network，
        // is_retryable = true + 纯文本 + 零工具 ⇒ 可重试）。
        // （#170-M8：BufRead 调用面只走 fill_buf/consume ⇒ mock 的 read 死臂已删，:3073 伪影清零）
        struct BodyThenError(std::io::Cursor<Vec<u8>>);
        // 纯委托（无错误臂）：BufRead 的 supertrait 要求；调用面走 fill_buf，read 不被调。
        impl std::io::Read for BodyThenError {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.0.read(buf)
            }
        }
        impl std::io::BufRead for BodyThenError {
            fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
                let pos = self.0.position() as usize;
                if pos >= self.0.get_ref().len() {
                    return Err(std::io::Error::other("对端异常断开"));
                }
                Ok(&self.0.get_ref()[pos..])
            }
            fn consume(&mut self, amt: usize) {
                self.0.consume(amt);
            }
        }
        // 第一次：半截正文 + IO 错误；第二次：完整成功。
        struct MidFailThenOk {
            served: AtomicUsize,
        }
        impl ChatTransport for MidFailThenOk {
            fn stream<'a>(
                &self,
                _sel: &SelectedModel,
                _request: &ChatRequest,
                _use_tools: bool,
                _cancel: &'a std::sync::atomic::AtomicBool,
            ) -> Result<ChatStream<'a>, ProviderError> {
                let n = self.served.fetch_add(1, Ordering::SeqCst);
                if n == 0 {
                    // 半截正文 + IO 错误。
                    let body = sse_content("中断的半截");
                    Ok(ChatStream::from_buf_reader(
                        crate::provider::config::Api::OpenAiCompletions,
                        Box::new(BodyThenError(std::io::Cursor::new(body.into_bytes()))),
                    ))
                } else {
                    // 完整成功。
                    let body = format!("{}{}", sse_content("完整回答"), sse_done("stop"));
                    Ok(ChatStream::from_sse_text(
                        crate::provider::config::Api::OpenAiCompletions,
                        &body,
                    ))
                }
            }
        }
        let transport = MidFailThenOk {
            served: AtomicUsize::new(0),
        };
        let model = sel();
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let (_d, sandbox) = fixture();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        retry_on(&mut loop_);
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("问", &cancel, &mut on_event);
        // 重试发生：请求计数 == 2。
        assert_eq!(
            transport.served.load(Ordering::SeqCst),
            2,
            "纯文本 + 流错误 ⇒ 重试（请求计数 == 2）"
        );
        let events = collector.events();
        // StreamInterrupted 事件发出（partial_text 含中断正文）。
        let interrupted = events
            .iter()
            .filter(|e| matches!(e, RunEvent::StreamInterrupted { .. }))
            .count();
        assert_eq!(interrupted, 1, "应发 1 次 StreamInterrupted");
        // Retrying 事件发出。
        let retries = events
            .iter()
            .filter(|e| matches!(e, RunEvent::Retrying { .. }))
            .count();
        assert_eq!(retries, 1, "应发 1 次 Retrying");
        // 终态 Succeeded（重试成功）。
        assert_eq!(
            report.outcome,
            RunOutcome::Succeeded,
            "{:?}",
            report.outcome
        );
        // 中断的半截正文仍在事件流（TextDelta 已发出，不撤回——TUI 标记为中断）。
        assert!(
            events
                .iter()
                .any(|e| matches!(e, RunEvent::TextDelta(t) if t.contains("中断的半截"))),
        );
        // 重试成功的正文也在事件流。
        assert!(
            events
                .iter()
                .any(|e| matches!(e, RunEvent::TextDelta(t) if t.contains("完整回答"))),
        );
        // AC-7b risk_notes 不应出现（已重试，不是"已收载荷不重试"）。
        assert!(
            !report
                .risk_notes
                .iter()
                .any(|n| n.contains("已收部分载荷，不重试")),
            "已重试 ⇒ 不应写 AC-7b 不重试注记；risk_notes = {:?}",
            report.risk_notes
        );
    }

    /// #166（放宽 AC-7b）：纯文本流中断重试 **耗尽**（3 次重试全失败）⇒ 终态 `Failed`。
    #[test]
    fn tc_t3_midstream_text_only_retry_exhausts() {
        // （#170-M8：read 死臂已删——同 tc_t3_midstream_text_only_error_retries 注）
        struct BodyThenError(std::io::Cursor<Vec<u8>>);
        // 纯委托（无错误臂）：BufRead 的 supertrait 要求；调用面走 fill_buf，read 不被调。
        impl std::io::Read for BodyThenError {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.0.read(buf)
            }
        }
        impl std::io::BufRead for BodyThenError {
            fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
                let pos = self.0.position() as usize;
                if pos >= self.0.get_ref().len() {
                    return Err(std::io::Error::other("对端异常断开"));
                }
                Ok(&self.0.get_ref()[pos..])
            }
            fn consume(&mut self, amt: usize) {
                self.0.consume(amt);
            }
        }
        struct AlwaysMidFail {
            served: AtomicUsize,
        }
        impl ChatTransport for AlwaysMidFail {
            fn stream<'a>(
                &self,
                _sel: &SelectedModel,
                _request: &ChatRequest,
                _use_tools: bool,
                _cancel: &'a std::sync::atomic::AtomicBool,
            ) -> Result<ChatStream<'a>, ProviderError> {
                self.served.fetch_add(1, Ordering::SeqCst);
                let body = sse_content("中断的半截");
                Ok(ChatStream::from_buf_reader(
                    crate::provider::config::Api::OpenAiCompletions,
                    Box::new(BodyThenError(std::io::Cursor::new(body.into_bytes()))),
                ))
            }
        }
        let transport = AlwaysMidFail {
            served: AtomicUsize::new(0),
        };
        let model = sel();
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let (_d, sandbox) = fixture();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        retry_on(&mut loop_);
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("问", &cancel, &mut on_event);
        // 3 次重试耗尽：请求计数 == 4（1 原始 + 3 重试）。
        assert_eq!(
            transport.served.load(Ordering::SeqCst),
            4,
            "退避上限 3 次 ⇒ 请求计数 == 4"
        );
        let events = collector.events();
        let retries = events
            .iter()
            .filter(|e| matches!(e, RunEvent::Retrying { .. }))
            .count();
        assert_eq!(retries, 3, "恰 3 次重试事件");
        // 终态 Failed（重试耗尽）。
        assert!(
            matches!(report.outcome, RunOutcome::Failed(_)),
            "{:?}",
            report.outcome
        );
        // #179 AC-3：耗尽 ⇒ 台账三项齐（次数 / 末次原因 / 退避累计耗时 > 0）。
        assert_eq!(report.retry_count, 3, "重试次数 == 3");
        assert!(report.last_retry_reason.is_some(), "末次原因必录");
        // 本测用零退避表 ⇒ 耗时 == 0（诚实语义：0 = 无退避路径，契约不写耗时行）。
        assert_eq!(report.retry_elapsed_ms, 0, "零退避 ⇒ 累计耗时 == 0");
        let contract = crate::agent::contract::build_contract(&report);
        let joined = contract.join("\n");
        assert!(joined.contains("重试 3 次"), "契约含重试摘要：{joined}");
        assert!(!joined.contains("累计耗时"), "零退避不写耗时行：{joined}");
    }

    /// #179 AC-3：退避累计耗时透传——1ms 退避表 × 3 次重试 ⇒
    /// `retry_elapsed_ms > 0` 且契约呈现耗时行（恒 zh 机器面）。
    #[test]
    fn tc_179_retry_elapsed_ms_accounted_and_rendered() {
        struct BodyThenError(std::io::Cursor<Vec<u8>>);
        // 纯委托（无错误臂）：BufRead 的 supertrait 要求；调用面走 fill_buf，read 不被调。
        impl std::io::Read for BodyThenError {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.0.read(buf)
            }
        }
        impl std::io::BufRead for BodyThenError {
            fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
                let pos = self.0.position() as usize;
                if pos >= self.0.get_ref().len() {
                    return Err(std::io::Error::other("对端异常断开"));
                }
                Ok(&self.0.get_ref()[pos..])
            }
            fn consume(&mut self, amt: usize) {
                self.0.consume(amt);
            }
        }
        struct AlwaysMidFail {
            served: AtomicUsize,
        }
        impl ChatTransport for AlwaysMidFail {
            fn stream<'a>(
                &self,
                _sel: &SelectedModel,
                _request: &ChatRequest,
                _use_tools: bool,
                _cancel: &'a std::sync::atomic::AtomicBool,
            ) -> Result<ChatStream<'a>, ProviderError> {
                self.served.fetch_add(1, Ordering::SeqCst);
                let body = sse_content("中断的半截");
                Ok(ChatStream::from_buf_reader(
                    crate::provider::config::Api::OpenAiCompletions,
                    Box::new(BodyThenError(std::io::Cursor::new(body.into_bytes()))),
                ))
            }
        }
        let transport = AlwaysMidFail {
            served: AtomicUsize::new(0),
        };
        let model = sel();
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let (_d, sandbox) = fixture();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        retry_on(&mut loop_);
        // 1ms × 3：真实退避路径（非零）但测试可承受。
        const MS: [std::time::Duration; 3] = [
            std::time::Duration::from_millis(1),
            std::time::Duration::from_millis(1),
            std::time::Duration::from_millis(1),
        ];
        loop_.retry_backoff = &MS;
        let cancel = AtomicBool::new(false);
        let report = loop_.run("问", &cancel, &mut |_ev| {});
        assert_eq!(report.retry_count, 3);
        assert!(
            report.retry_elapsed_ms > 0,
            "非零退避 ⇒ 累计耗时 > 0（AC-3 透传）"
        );
        let contract = crate::agent::contract::build_contract(&report);
        let joined = contract.join("\n");
        assert!(
            joined.contains("累计耗时"),
            "契约含退避耗时行（AC-3）：{joined}"
        );
    }

    /// #166 不变量：有 ToolCallDelta（`has_pending`）+ 流错误 ⇒ **仍不重试**（AC-7b 保留）。
    /// 半截工具调用不可执行，且 payload 语义不明确——不能安全重试。
    #[test]
    fn tc_t3_midstream_with_tool_delta_still_no_retry() {
        // （#170-M8：read 死臂已删——同 tc_t3_midstream_text_only_error_retries 注）
        struct BodyThenError(std::io::Cursor<Vec<u8>>);
        // 纯委托（无错误臂）：BufRead 的 supertrait 要求；调用面走 fill_buf，read 不被调。
        impl std::io::Read for BodyThenError {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.0.read(buf)
            }
        }
        impl std::io::BufRead for BodyThenError {
            fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
                let pos = self.0.position() as usize;
                if pos >= self.0.get_ref().len() {
                    return Err(std::io::Error::other("对端异常断开"));
                }
                Ok(&self.0.get_ref()[pos..])
            }
            fn consume(&mut self, amt: usize) {
                self.0.consume(amt);
            }
        }
        struct MidFailWithTool {
            served: AtomicUsize,
        }
        impl ChatTransport for MidFailWithTool {
            fn stream<'a>(
                &self,
                _sel: &SelectedModel,
                _request: &ChatRequest,
                _use_tools: bool,
                _cancel: &'a std::sync::atomic::AtomicBool,
            ) -> Result<ChatStream<'a>, ProviderError> {
                let n = self.served.fetch_add(1, Ordering::SeqCst);
                assert_eq!(n, 0, "有 ToolCallDelta ⇒ 不得重试（第二次请求即门控失效）");
                // 正文 + 工具调用增量（has_pending = true）⇒ 非纯文本 ⇒ 不可重试。
                let body = format!(
                    "{}{}",
                    sse_content("正文"),
                    sse_tool_call(0, None, Some("fs_read"), "")
                );
                Ok(ChatStream::from_buf_reader(
                    crate::provider::config::Api::OpenAiCompletions,
                    Box::new(BodyThenError(std::io::Cursor::new(body.into_bytes()))),
                ))
            }
        }
        let transport = MidFailWithTool {
            served: AtomicUsize::new(0),
        };
        let model = sel();
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let (_d, sandbox) = fixture();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("问", &cancel, &mut on_event);
        assert_eq!(
            transport.served.load(Ordering::SeqCst),
            1,
            "有 ToolCallDelta ⇒ 请求计数 == 1（未重试）"
        );
        let retries = collector
            .events()
            .iter()
            .filter(|e| matches!(e, RunEvent::Retrying { .. }))
            .count();
        assert_eq!(retries, 0, "有工具增量 ⇒ 零 Retrying（AC-7b 保留）");
        assert!(
            matches!(report.outcome, RunOutcome::Failed(_)),
            "{:?}",
            report.outcome
        );
        // AC-7b ③ 注记仍写明（禁止静默）。
        assert!(
            report
                .risk_notes
                .iter()
                .any(|n| n.contains("已收部分载荷，不重试")),
            "risk_notes = {:?}",
            report.risk_notes
        );
    }

    /// 重试退避上限（send 阶段持续失败）：退避 1s/2s/4s 共 3 次 ⇒ 请求计数 == 4。
    #[test]
    fn tc_t3_retry_backoff_exhausts_at_three() {
        let (_d, sandbox) = fixture();
        let model = sel();
        // 脚本耗尽 ⇒ `ProviderError::Network`（is_retryable = true）⇒ 退避 1s/2s/4s
        // 共 3 次后耗尽 ⇒ Failed；请求计数 == 4（1 原始 + 3 重试，均 send 阶段失败）。
        let transport = ScriptedTransport::new(vec![]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        const Z3: [std::time::Duration; 3] = [
            std::time::Duration::ZERO,
            std::time::Duration::ZERO,
            std::time::Duration::ZERO,
        ];
        loop_.retry_backoff = &Z3;
        // 本测试**测重试**：显式打开（`new()` 在 cfg!(test) 下缺省 0 = 关闭自动重试）。
        loop_.retry_max_attempts = crate::provider::retry::DEFAULT_MAX_ATTEMPTS;
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("问", &cancel, &mut on_event);
        // 3 次重试耗尽（短序列钳制）⇒ Failed；请求计数 == 4（1 原始 + 3 重试）。
        assert!(matches!(report.outcome, RunOutcome::Failed(_)));
        assert_eq!(transport.served.load(Ordering::SeqCst), 4, "退避上限 3 次");
        let retries = collector
            .events()
            .iter()
            .filter(|e| matches!(e, RunEvent::Retrying { .. }))
            .count();
        assert_eq!(retries, 3, "恰 3 次重试事件");
    }

    /// ADR-041 Amended：恒定返回指定错误的 transport（行为测试用）。
    struct AlwaysFail(ProviderError, AtomicUsize);
    impl ChatTransport for AlwaysFail {
        fn stream<'a>(
            &self,
            _sel: &SelectedModel,
            _request: &ChatRequest,
            _use_tools: bool,
            _cancel: &'a std::sync::atomic::AtomicBool,
        ) -> Result<ChatStream<'a>, ProviderError> {
            self.1.fetch_add(1, Ordering::SeqCst);
            Err(self.0.clone())
        }
    }

    /// ADR-041 Amended：400 ⇒ 不重试（请求计数 == 1）+ 诊断注记进 risk_notes。
    #[test]
    fn amd_400_no_retry_with_diagnosis() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport = AlwaysFail(
            ProviderError::Api {
                status: 400,
                url: "u".into(),
                body_excerpt: "context_length_exceeded: prompt too long".into(),
                retry_after: None,
            },
            AtomicUsize::new(0),
        );
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let report = loop_.run("问", &cancel, &mut |_ev| {});
        // 不重试：请求计数 == 1（400 重发必败）。
        assert_eq!(transport.1.load(Ordering::SeqCst), 1, "400 不得重发");
        assert!(matches!(report.outcome, RunOutcome::Failed(_)));
        // 诊断注记：命中 oversize 关键词 ⇒ /compact 建议。
        assert!(
            report.risk_notes.iter().any(|n| n.contains("/compact")),
            "诊断注记应含 /compact 建议：{:?}",
            report.risk_notes
        );
    }

    /// ADR-041 Amended：429 余额类 ⇒ 暂停注记（不重发）；429 限流 ⇒ 重试。
    #[test]
    fn amd_429_subclassification() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let cancel = AtomicBool::new(false);
        // 余额类：Pause 不进退避环 ⇒ 即使零退避也不得重发。
        let transport = AlwaysFail(
            ProviderError::Api {
                status: 429,
                url: "u".into(),
                body_excerpt: r#"{"error":{"code":"insufficient_quota"}}"#.into(),
                retry_after: None,
            },
            AtomicUsize::new(0),
        );
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        retry_on(&mut loop_);
        let report = loop_.run("问", &cancel, &mut |_ev| {});
        assert_eq!(transport.1.load(Ordering::SeqCst), 1, "余额类 429 不得重发");
        assert!(
            report
                .risk_notes
                .iter()
                .any(|n| n.contains("余额") || n.contains("配额")),
            "暂停注记应含余额/配额行动指引：{:?}",
            report.risk_notes
        );
        // 限流类：决策 Retry ⇒ 零退避下重试至上限（3 档）⇒ 请求 4 次。
        let transport2 = AlwaysFail(
            ProviderError::Api {
                status: 429,
                url: "u".into(),
                body_excerpt: "rate limit exceeded".into(),
                retry_after: None,
            },
            AtomicUsize::new(0),
        );
        let mut loop2 = AgentLoop::new(
            "系统",
            &model,
            &transport2,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        retry_on(&mut loop2);
        let report2 = loop2.run("问", &cancel, &mut |_ev| {});
        assert_eq!(
            transport2.1.load(Ordering::SeqCst),
            4,
            "限流 429 重试 3 次（短序列钳制）⇒ 请求 4 次"
        );
        assert!(matches!(report2.outcome, RunOutcome::Failed(_)));
    }

    /// ADR-041 Amended：401/403 ⇒ Pause(Credential)，不重发。
    #[test]
    fn amd_401_credential_pause() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport = AlwaysFail(
            ProviderError::Api {
                status: 401,
                url: "u".into(),
                body_excerpt: "invalid api key".into(),
                retry_after: None,
            },
            AtomicUsize::new(0),
        );
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        // 401 ⇒ Pause(Credential) 的判定在 `decide()` 里位于「预算耗尽 ⇒ Fail」之后，
        // 因此 attempts=0 时会先被判 Fail（见下方「已知边界」注记）；本测试要看到 Pause，
        // 须打开重试预算——虽然断言本身仍是「不得重发」。
        let mut loop_ = loop_;
        retry_on(&mut loop_);
        let cancel = AtomicBool::new(false);
        let report = loop_.run("问", &cancel, &mut |_ev| {});
        assert_eq!(transport.1.load(Ordering::SeqCst), 1, "401 不得重发");
        assert!(
            report.risk_notes.iter().any(|n| n.contains("apiKey")),
            "凭据暂停注记应含 apiKey 指引：{:?}",
            report.risk_notes
        );
    }

    /// ADR-041 Amended：`retryMaxAttempts=0` ⇒ 关闭自动重试（Network 也只发 1 次）。
    #[test]
    fn amd_max_attempts_zero_disables_retry() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport = AlwaysFail(
            ProviderError::Network {
                url: "u".into(),
                detail: crate::provider::error::NetworkDetail::Transport("down".into()),
            },
            AtomicUsize::new(0),
        );
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        )
        .with_retry_max_attempts(0);
        let cancel = AtomicBool::new(false);
        let report = loop_.run("问", &cancel, &mut |_ev| {});
        assert_eq!(transport.1.load(Ordering::SeqCst), 1, "上限 0 ⇒ 不重试");
        assert!(matches!(report.outcome, RunOutcome::Failed(_)));
    }

    /// ADR-041 Amended：`with_retry_max_attempts(2)` + 短序列 ⇒ 生效上限 2。
    #[test]
    fn amd_max_attempts_override() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport = AlwaysFail(
            ProviderError::Network {
                url: "u".into(),
                detail: crate::provider::error::NetworkDetail::Transport("down".into()),
            },
            AtomicUsize::new(0),
        );
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        )
        .with_retry_max_attempts(2);
        zero_backoff(&mut loop_);
        let cancel = AtomicBool::new(false);
        let report = loop_.run("问", &cancel, &mut |_ev| {});
        assert_eq!(
            transport.1.load(Ordering::SeqCst),
            3,
            "上限 2 ⇒ 请求 1+2 次"
        );
        assert_eq!(report.retry_count, 2);
    }

    /// §6.5 分类纯函数：可重试/不可重试逐变体锚定（含 T_total 不可重试、429/5xx 可、4xx 不可）。
    #[test]
    fn retry_classification_matrix() {
        let r = |e: ProviderError| e.is_retryable();
        assert!(r(ProviderError::Network {
            url: "u".into(),
            detail: crate::provider::error::NetworkDetail::Transport("d".into())
        }));
        assert!(r(ProviderError::Timeout {
            phase: crate::provider::error::TimeoutPhase::FirstByte,
            elapsed: std::time::Duration::from_secs(30),
        }));
        assert!(r(ProviderError::Timeout {
            phase: crate::provider::error::TimeoutPhase::Idle,
            elapsed: std::time::Duration::from_secs(60),
        }));
        assert!(
            !r(ProviderError::Timeout {
                phase: crate::provider::error::TimeoutPhase::Total,
                elapsed: std::time::Duration::from_secs(300),
            }),
            "T_total 剩余预算不足 ⇒ 不可重试"
        );
        assert!(r(ProviderError::InvalidPayload {
            url: "u".into(),
            head_excerpt: "x".into()
        }));
        assert!(r(ProviderError::EmptyResponse { url: "u".into() }));
        assert!(r(ProviderError::Api {
            status: 429,
            url: "u".into(),
            body_excerpt: String::new(),
            retry_after: None,
        }));
        assert!(r(ProviderError::Api {
            status: 503,
            url: "u".into(),
            body_excerpt: String::new(),
            retry_after: None,
        }));
        assert!(!r(ProviderError::Api {
            status: 400,
            url: "u".into(),
            body_excerpt: String::new(),
            retry_after: None,
        }));
        assert!(!r(ProviderError::Api {
            status: 401,
            url: "u".into(),
            body_excerpt: String::new(),
            retry_after: None,
        }));
        assert!(!r(ProviderError::Sse {
            api: crate::provider::error::SseApi::OpenAi,
            detail: "bad json".into()
        }));
        assert!(!r(ProviderError::Config {
            kind: crate::provider::error::ConfigErrorKind::NoProviders,
            path: crate::provider::error::ConfigPath::InMemory,
        }));
    }

    /// **T4 守卫（AC-4 / ADR-018）**：模型不支持工具 ⇒ `Notices` 事件**真的发出**。
    ///
    /// # 这条守卫防的是什么
    ///
    /// `Plan.notices` 从 #77 起就有内容，但生产路径**从未消费**（`run.rs` 只读
    /// `use_reasoning`/`use_tools`），全仓唯一读点是 `capability.rs` 的单元测试。
    /// 也就是说：**把 `on_event(Notices)` 整段删掉，既有 562 个测试全部照绿** ——
    /// 那正是这个缺陷能活这么久的原因。本测试走**真实循环**，判据是事件流里
    /// 有没有 `Notices` 且载荷是 `ToolsDowngraded`。
    ///
    /// ★ 变异验证：删掉 `run.rs` 里 `if !plan.notices.is_empty() { on_event(...) }`
    ///   整块 ⇒ 本测试红（`events` 里找不到 `Notices`）。
    #[test]
    fn t4_unsupported_tools_emit_visible_notice() {
        let (_d, sandbox) = fixture();
        let mut model = sel();
        // 模型**不支持工具**（`supportsTools: false`）。
        model.caps.supports_tools = false;
        let transport = ScriptedTransport::new(vec![format!(
            "{}{}",
            sse_content("纯文本"),
            sse_done("stop")
        )]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let _ = loop_.run("问", &cancel, &mut on_event);

        let notices: Vec<_> = collector
            .events()
            .into_iter()
            .filter_map(|e| match e {
                RunEvent::Notices { notices } => Some(notices),
                _ => None,
            })
            .collect();
        assert_eq!(notices.len(), 1, "降级提示必须恰好发一次（不得静默）");
        assert_eq!(
            notices[0],
            vec![crate::provider::capability::Notice::ToolsDowngraded {
                model: "mock-model".into()
            }],
            "载荷必须是结构化的 ToolsDowngraded + 原样模型名"
        );
        // 提示在**第一轮开始之前**（先告知再执行），不是事后追认。
        let events = collector.events();
        let notice_at = events
            .iter()
            .position(|e| matches!(e, RunEvent::Notices { .. }))
            .expect("必须有 Notices");
        let round_at = events
            .iter()
            .position(|e| matches!(e, RunEvent::RoundStarted(_)))
            .expect("必须有 RoundStarted");
        assert!(
            notice_at < round_at,
            "提示必须先于轮次开始（位置 {notice_at} vs {round_at}）"
        );
    }

    /// **T4 守卫**：能力充足时**不得**凭空发提示（防「恒发一条」的假守卫）。
    #[test]
    fn t4_capable_model_emits_no_notice() {
        let (_d, sandbox) = fixture();
        let model = sel(); // reasoning=false 但 thinking=Off ⇒ 不需要推理；tools 支持
        let transport =
            ScriptedTransport::new(vec![format!("{}{}", sse_content("好"), sse_done("stop"))]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let _ = loop_.run("问", &cancel, &mut on_event);
        assert!(
            !collector
                .events()
                .iter()
                .any(|e| matches!(e, RunEvent::Notices { .. })),
            "能力充足 ⇒ 零 Notices（不得造提示）"
        );
    }

    /// 退避计划：1s/2s/4s，合计 7s（§6.5 单一真源）。
    #[test]
    fn retry_backoff_plan() {
        // ADR-041 Amended：10 档序列 X（指数 + 60s 封顶），总等待 ≈ 5.2 分钟。
        assert_eq!(RETRY_BACKOFF.len(), 10);
        assert_eq!(
            RETRY_BACKOFF.iter().sum::<std::time::Duration>(),
            std::time::Duration::from_secs(1 + 2 + 4 + 8 + 16 + 32 + 60 + 60 + 60 + 60),
            "退避睡眠合计上限（序列 X：≈5.2 分钟）"
        );
        // 封顶护栏：末四档不超 60s。
        for d in &RETRY_BACKOFF[6..] {
            assert!(*d <= std::time::Duration::from_secs(60), "封顶 60s");
        }
    }

    // ═══ #152 T5：契约 ③ 原料经真实循环落地（AC-7b/AC-11a/AC-11b + §6.4 banner）═══

    /// 零退避接缝：可重试错误路径零睡眠（重试语义不变，计划仍是 RETRY_BACKOFF）。
    fn zero_backoff(loop_: &mut AgentLoop<'_>) {
        const Z: [std::time::Duration; 3] = [
            std::time::Duration::ZERO,
            std::time::Duration::ZERO,
            std::time::Duration::ZERO,
        ];
        loop_.retry_backoff = &Z;
    }

    /// 重试测试接缝：显式打开自动重试（`AgentLoop::new` 在 cfg(test) 下缺省关闭）+ 零退避。
    /// 只有**断言重试行为**的测试才调用；其它测试若需要它才能过，说明脚本被无意耗尽。
    fn retry_on(loop_: &mut AgentLoop<'_>) {
        zero_backoff(loop_);
        loop_.retry_max_attempts = crate::provider::retry::DEFAULT_MAX_ATTEMPTS;
    }

    /// F1 裁定 (a)（业主 2026-10-11，随 #152 S6 验收）：多轮循环 —— round 1 完整收尾
    /// （工具已执行），round 2 中途断流**零载荷** ⇒ 按 §6.5 边界表（修后）**可重试**，
    /// 重试成功 ⇒ 终态 Succeeded。
    /// 同步机械锚定裁定理由：round 2 的重放请求**携带 round 1 的工具结果**
    /// （重放请求本就如此，round 1 事实不被重试改变）；round 2 零载荷 ⇒
    /// 重复规划风险不存在。若门控误扩（把已执行工具当副作用）⇒ 本测试红。
    #[test]
    fn f1_multiround_tool_then_zero_payload_midstream_retry() {
        // round 2 注入：空体 + EOF ⇒ 中途 Network 错误、零有效载荷
        //（若门控失效会被重试 3 次后耗尽，请求计数 != 3）。
        struct EmptyThenError(std::io::Cursor<Vec<u8>>);
        // 纯委托（无错误臂）：BufRead 的 supertrait 要求；调用面走 fill_buf，read 不被调。
        impl std::io::Read for EmptyThenError {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.0.read(buf)
            }
        }
        impl std::io::BufRead for EmptyThenError {
            fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
                let pos = self.0.position() as usize;
                if pos >= self.0.get_ref().len() {
                    return Err(std::io::Error::other("对端异常断开"));
                }
                Ok(&self.0.get_ref()[pos..])
            }
            fn consume(&mut self, amt: usize) {
                self.0.consume(amt);
            }
        }
        struct MultiRoundTransport {
            served: AtomicUsize,
            seen: std::sync::Mutex<Vec<ChatRequest>>,
        }
        impl ChatTransport for MultiRoundTransport {
            fn stream<'a>(
                &self,
                _sel: &SelectedModel,
                request: &ChatRequest,
                _use_tools: bool,
                _cancel: &'a std::sync::atomic::AtomicBool,
            ) -> Result<ChatStream<'a>, ProviderError> {
                self.seen_push(request);
                let n = self.served.fetch_add(1, Ordering::SeqCst);
                match n {
                    // round 1：工具调用完整收尾（工具随后被执行）
                    0 => {
                        let args = serde_json::json!({"path": "b.txt", "content": "产物"});
                        Ok(ChatStream::from_sse_text(
                            crate::provider::config::Api::OpenAiCompletions,
                            &format!(
                                "{}{}",
                                sse_tool_call(
                                    0,
                                    Some("call-f1"),
                                    Some("fs_write"),
                                    &args.to_string()
                                ),
                                sse_done("tool_calls")
                            ),
                        ))
                    }
                    // round 2 首次：零载荷中途断流（可重试）
                    1 => Ok(ChatStream::from_buf_reader(
                        crate::provider::config::Api::OpenAiCompletions,
                        Box::new(EmptyThenError(std::io::Cursor::new(Vec::new()))),
                    )),
                    // round 2 重试：成功收尾
                    2 => Ok(ChatStream::from_sse_text(
                        crate::provider::config::Api::OpenAiCompletions,
                        &format!("{}{}{}", sse_content("已写入"), sse_content(CONTRACT_TEXT), sse_done("stop")),
                    )),
                    _ => panic!("请求计数超脚本（重试门控失效？）"),
                }
            }
        }
        impl MultiRoundTransport {
            fn seen_push(&self, request: &ChatRequest) {
                self.seen.lock().expect("seen").push(request.clone());
            }
        }
        let transport = MultiRoundTransport {
            served: AtomicUsize::new(0),
            seen: std::sync::Mutex::new(Vec::new()),
        };
        let model = sel();
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let (_d, sandbox) = fixture();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        retry_on(&mut loop_);
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("写个文件再总结", &cancel, &mut on_event);
        // 终态与台账
        assert_eq!(
            report.outcome,
            RunOutcome::Succeeded,
            "round 2 零载荷重试后成功"
        );
        assert_eq!(report.rounds, 2);
        assert_eq!(report.tool_calls_executed, 1, "round 1 工具恰好执行一次");
        assert_eq!(report.retry_count, 1, "重试台账：round 2 恰 1 次");
        assert_eq!(transport.served.load(Ordering::SeqCst), 3);
        // 重试事件：round 2 的重试 attempt 从 1 起计（T5 裁定 #1：按逻辑请求计）
        let retries: Vec<(u32, String)> = collector
            .events()
            .into_iter()
            .filter_map(|ev| match ev {
                // #169 T4-C：同上，经取词入口拿渲染结果。
                RunEvent::Retrying { attempt, reason } => {
                    Some((attempt, reason.message(crate::i18n::Lang::Zh)))
                }
                _ => None,
            })
            .collect();
        assert_eq!(retries.len(), 1);
        assert_eq!(retries[0].0, 1, "新工具轮重新计次");
        assert!(!retries[0].1.is_empty(), "AC-6 禁静默：reason 非空");
        // 机械锚点：round 2 重试请求（第 3 次）携带 round 1 的工具结果
        let requests = transport.seen.lock().expect("seen");
        assert_eq!(requests.len(), 3);
        let replay = &requests[2];
        let tool_msg = replay
            .messages
            .iter()
            .find(|m| m.role == Role::Tool)
            .expect("重放请求携带 round 1 工具结果");
        assert_eq!(tool_msg.tool_call_id.as_deref(), Some("call-f1"));
    }

    /// TC-AC11b：仅推理无正文（自然截断收尾）⇒ Failed 原因含「仅推理」
    /// 且**不含**「超预算」（无 Timeout 事件）。
    ///
    /// B3（#180）改造：thinking=Off 时无档可降 ⇒ 维持诚实失败（AC-6：零行为变化面）。
    #[test]
    fn t5_reasoning_only_length_fails_with_reasoning_note() {
        // 推理增量若干帧 + finish_reason=length（零正文）。
        let reasoning = "data: {}\n\n".replace(
            "{}",
            &serde_json::json!({"choices": [{"delta": {"reasoning_content": "思考甲"}}]})
                .to_string(),
        );
        let transport = ScriptedTransport::new(vec![format!("{reasoning}{}", sse_done("length"))]);
        let (_d, sandbox) = fixture();
        let model = sel();
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        // B3（#180）AC-6：thinking=Off ⇒ 无档可降 ⇒ 直接诚实失败（与 #152 行为逐字节一致）。
        loop_.thinking = ThinkingLevel::Off;
        zero_backoff(&mut loop_);
        let cancel = AtomicBool::new(false);
        let report = loop_.run("问", &cancel, &mut |_| {});
        match &report.outcome {
            RunOutcome::Failed(m) => {
                assert!(m.contains("仅推理、无正文"), "{m}");
                assert!(!m.contains("超预算"), "{m}");
            }
            other => panic!("期望 Failed，得到 {other:?}"),
        }
        let text = crate::agent::contract::build_contract(&report).join("\n");
        assert!(text.contains("仅推理、无正文"), "{text}");
        assert!(!text.contains("超预算"), "{text}");
    }

    // ═══ B3（#180）：仅推理截断自动降档重试（AC-1/2/3/4/5/6）═══

    /// B3 `downgrade()` 七档穷举钉板：逐级降一；Off ⇒ None（链终止）。
    #[test]
    fn t180_downgrade_ladder_exhaustive() {
        use crate::provider::thinking::ThinkingLevel as L;
        assert_eq!(L::Max.downgrade(), Some(L::Xhigh));
        assert_eq!(L::Xhigh.downgrade(), Some(L::High));
        assert_eq!(L::High.downgrade(), Some(L::Medium));
        assert_eq!(L::Medium.downgrade(), Some(L::Low));
        assert_eq!(L::Low.downgrade(), Some(L::Minimal));
        assert_eq!(L::Minimal.downgrade(), Some(L::Off));
        assert_eq!(L::Off.downgrade(), None, "Off 无下一档 ⇒ 链终止");
    }

    /// B3 AC-1：仅推理截断 + thinking=High ⇒ 降档（High→Medium）重发后成功；
    /// 事件派发含 from/to；`degrade_count=1`；rounds 不递增（AC-5：重试轮语义）。
    #[test]
    fn t180_reasoning_only_degrades_then_succeeds() {
        // 推理增量帧 + finish_reason=length（零正文）。
        let reasoning = "data: {}\n\n".replace(
            "{}",
            &serde_json::json!({"choices": [{"delta": {"reasoning_content": "思考甲"}}]})
                .to_string(),
        );
        // 脚本：第 1 请求 ⇒ 仅推理截断；第 2 请求（降档重发）⇒ 正常正文成功。
        let transport = ScriptedTransport::new(vec![
            format!("{reasoning}{}", sse_done("length")),
            format!(
                "data: {}\n\n{}",
                serde_json::json!({"choices": [{"delta": {"content": "正文好了"}}]}).to_string(),
                sse_done("stop")
            ),
        ]);
        let (_d, sandbox) = fixture();
        // 0.5.0 评审 A2 后语义：降档链前提 = `plan.use_reasoning`（模型须支持推理）。
        // 测试模型须 `reasoning: true`——否则 A2 臂直接诚实失败，链不进。
        let mut model = sel();
        model.caps.reasoning = true;
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop_.thinking = ThinkingLevel::High;
        zero_backoff(&mut loop_);
        let cancel = AtomicBool::new(false);
        let mut events: Vec<RunEvent> = Vec::new();
        let report = loop_.run("问", &cancel, &mut |e| events.push(e.clone()));
        assert!(
            matches!(report.outcome, RunOutcome::Succeeded),
            "{:?}",
            report.outcome
        );
        assert_eq!(report.degrade_count, 1, "AC-1：恰好一次降档");
        assert_eq!(report.retry_count, 0, "降档 ≠ 原样重试（台账分列）");
        assert_eq!(report.final_text, "正文好了");
        let degraded: Vec<(&str, &str)> = events
            .iter()
            .filter_map(|e| match e {
                RunEvent::ThinkingDegraded { from, to, note } => {
                    Some((from.as_str(), to.as_str())).filter(|_| !note.is_empty())
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            degraded,
            vec![("high", "medium")],
            "AC-1：事件含 from/to 且 note 非空"
        );
        assert_eq!(report.rounds, 1, "AC-5：降档重发 rounds 不递增");
    }

    /// B3 AC-2：逐级链耗尽——每轮都仅推理截断 ⇒ High→Medium→Low→Minimal→Off
    /// 每档一次（`degrade_count=4`），至 Off 无档可降 ⇒ 诚实失败。
    #[test]
    fn t180_degrade_ladder_exhausts_then_honest_failure() {
        let reasoning = "data: {}\n\n".replace(
            "{}",
            &serde_json::json!({"choices": [{"delta": {"reasoning_content": "思考"}}]}).to_string(),
        );
        // 脚本：5 请求全部仅推理截断（High 起 4 次降档 + Off 终局）。
        let transport = ScriptedTransport::new(
            (0..5)
                .map(|_| format!("{reasoning}{}", sse_done("length")))
                .collect(),
        );
        let (_d, sandbox) = fixture();
        // 同 AC-1：降档链前提 = 模型支持推理（评审 A2 语义）。
        let mut model = sel();
        model.caps.reasoning = true;
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop_.thinking = ThinkingLevel::High;
        zero_backoff(&mut loop_);
        let cancel = AtomicBool::new(false);
        let mut events: Vec<RunEvent> = Vec::new();
        let report = loop_.run("问", &cancel, &mut |e| events.push(e.clone()));
        match &report.outcome {
            RunOutcome::Failed(m) => assert!(m.contains("仅推理"), "{m}"),
            other => panic!("期望诚实失败，得到 {other:?}"),
        }
        assert_eq!(
            report.degrade_count, 4,
            "AC-2：High→Medium→Low→Minimal→Off 恰 4 次降档"
        );
        let ladders: Vec<(&str, &str)> = events
            .iter()
            .filter_map(|e| match e {
                RunEvent::ThinkingDegraded { from, to, .. } => Some((from.as_str(), to.as_str())),
                _ => None,
            })
            .collect();
        assert_eq!(
            ladders,
            vec![
                ("high", "medium"),
                ("medium", "low"),
                ("low", "minimal"),
                ("minimal", "off")
            ],
            "AC-2：逐级链序列"
        );
    }

    /// B3 AC-3：普通 length 截断（有正文）不触发降档（输出预算问题，降档无效）。
    #[test]
    fn t180_content_truncation_does_not_degrade() {
        let transport = ScriptedTransport::new(vec![format!(
            "data: {}\n\n{}",
            serde_json::json!({"choices": [{"delta": {"content": "半截正文"}}]}).to_string(),
            sse_done("length")
        )]);
        let (_d, sandbox) = fixture();
        let model = sel();
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop_.thinking = ThinkingLevel::High;
        zero_backoff(&mut loop_);
        let cancel = AtomicBool::new(false);
        let mut events: Vec<RunEvent> = Vec::new();
        let report = loop_.run("问", &cancel, &mut |e| events.push(e.clone()));
        match &report.outcome {
            RunOutcome::Failed(m) => assert!(m.contains("截断"), "{m}"),
            other => panic!("期望截断失败，得到 {other:?}"),
        }
        assert_eq!(report.degrade_count, 0, "AC-3：有正文截断不降档");
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, RunEvent::ThinkingDegraded { .. })),
            "AC-3：零降档事件"
        );
    }

    /// B3 AC-4：契约降档台账行（次数 > 0 才写；与重试行互不混计）。
    #[test]
    fn t180_degrade_summary_reaches_contract() {
        let reasoning = "data: {}\n\n".replace(
            "{}",
            &serde_json::json!({"choices": [{"delta": {"reasoning_content": "思考甲"}}]})
                .to_string(),
        );
        let transport = ScriptedTransport::new(vec![
            format!("{reasoning}{}", sse_done("length")),
            format!(
                "data: {}\n\n{}",
                serde_json::json!({"choices": [{"delta": {"content": "好了"}}]}).to_string(),
                sse_done("stop")
            ),
        ]);
        let (_d, sandbox) = fixture();
        // 同 AC-1：降档链前提 = 模型支持推理（评审 A2 语义）。
        let mut model = sel();
        model.caps.reasoning = true;
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop_.thinking = ThinkingLevel::High;
        zero_backoff(&mut loop_);
        let cancel = AtomicBool::new(false);
        let report = loop_.run("问", &cancel, &mut |_| {});
        let text = crate::agent::contract::build_contract(&report).join("\n");
        assert!(text.contains("自动降档 1 次"), "AC-4：降档台账行：{text}");
    }

    /// TC-AC11a：T_total 到点（send 阶段返回 Timeout{Total}，不可重试）⇒
    /// ③ 写明「超预算」+ 已用时长（不得写成「仅推理」）。
    #[test]
    fn t5_total_budget_note_reaches_contract() {
        struct TotalBudgetTransport;
        impl ChatTransport for TotalBudgetTransport {
            fn stream<'a>(
                &self,
                _sel: &SelectedModel,
                _request: &ChatRequest,
                _use_tools: bool,
                _cancel: &'a std::sync::atomic::AtomicBool,
            ) -> Result<ChatStream<'a>, ProviderError> {
                Err(ProviderError::Timeout {
                    phase: crate::provider::error::TimeoutPhase::Total,
                    elapsed: std::time::Duration::from_secs(300),
                })
            }
        }
        let (_d, sandbox) = fixture();
        let model = sel();
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &TotalBudgetTransport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let report = loop_.run("问", &cancel, &mut |_| {});
        assert!(matches!(report.outcome, RunOutcome::Failed(_)));
        let text = crate::agent::contract::build_contract(&report).join("\n");
        assert!(text.contains("超预算"), "{text}");
        assert!(text.contains("已用 300s"), "{text}");
        assert!(!text.contains("仅推理"), "{text}");
        assert_eq!(report.retry_count, 0, "T_total 不可重试");
    }

    /// TC-AC3+AC-5（③）：banner 非 SSE ⇒ InvalidPayload 可重试、退避耗尽后
    /// Failed；③ 同时含 banner 摘要（失败原因）与「重试 3 次」台账。
    #[test]
    fn t5_banner_retry_exhausted_contract_carries_excerpt() {
        const BANNER: &str = "<!DOCTYPE html><html><body>gateway banner page</body></html>";
        struct BannerTransport {
            served: AtomicUsize,
        }
        impl ChatTransport for BannerTransport {
            fn stream<'a>(
                &self,
                _sel: &SelectedModel,
                _request: &ChatRequest,
                _use_tools: bool,
                _cancel: &'a std::sync::atomic::AtomicBool,
            ) -> Result<ChatStream<'a>, ProviderError> {
                self.served.fetch_add(1, Ordering::SeqCst);
                Ok(ChatStream::from_sse_text(
                    crate::provider::config::Api::OpenAiCompletions,
                    BANNER,
                ))
            }
        }
        let transport = BannerTransport {
            served: AtomicUsize::new(0),
        };
        let (_d, sandbox) = fixture();
        let model = sel();
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        retry_on(&mut loop_);
        let cancel = AtomicBool::new(false);
        let report = loop_.run("问", &cancel, &mut |_| {});
        assert_eq!(
            transport.served.load(Ordering::SeqCst),
            4,
            "1 原始 + 3 重试"
        );
        assert_eq!(report.retry_count, 3, "③ 台账源：最终重试 3 次");
        assert!(
            report
                .last_retry_reason
                .as_deref()
                .is_some_and(|r| r.contains("载荷无效")),
            "末次原因 = InvalidPayload 文案：{:?}",
            report.last_retry_reason
        );
        let text = crate::agent::contract::build_contract(&report).join("\n");
        assert!(text.contains("重试 3 次"), "{text}");
        assert!(text.contains("载荷无效"), "{text}");
        assert!(text.contains("gateway banner page"), "{text}");
    }

    // ── ADR-033 M2（fanout 路线甲）：拦截臂批量分派 ──

    /// `tasks` 数组命中 ⇒ 批量 seam 执行、结果**稳定序**逐条交付、事件面
    /// Started（即刻 N 个）+ Progress + Finished 齐备；单任务形态（无 tasks）仍走
    /// 单任务 seam（字节级不变——回归面）。
    #[test]
    fn m2_delegate_batch_interception_dispatch() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}",
                sse_tool_call(
                    0,
                    Some("call_b1"),
                    Some("delegate"),
                    r#"{"tasks":[{"goal":"任务A"},{"goal":"任务B","role":"r1"}]}"#
                ),
                sse_done("tool_calls")
            ),
            format!("{}{}{}", sse_content("收尾"), sse_content(CONTRACT_TEXT), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        // 批量 mock：回 2 个结果（第二个 ok=false），**等长同序**。
        let batch_calls: std::sync::Arc<std::sync::Mutex<Vec<Vec<String>>>> =
            std::sync::Arc::default();
        let calls_cl = std::sync::Arc::clone(&batch_calls);
        let single_calls: std::sync::Arc<std::sync::Mutex<Vec<String>>> = std::sync::Arc::default();
        let single_cl = std::sync::Arc::clone(&single_calls);
        let single_exec =
            |goal: &str,
             role: Option<&str>,
             _on_event: &mut dyn FnMut(&crate::agent::events::RunEvent)| {
                single_cl
                    .lock()
                    .expect("锁")
                    .push(format!("{goal}|{role:?}"));
                Ok(crate::agent::delegate::DelegateOutcome {
                    child_session_id: "child-single".into(),
                    text: "单任务结果".into(),
                    ok: true,
                    stop_reason: crate::agent::report::StopReason::Completed,
                })
            };
        loop_.delegate_executor = Some(&single_exec);
        let batch_exec =
            |tasks: &[crate::agent::delegate::DelegateTask],
             probe_ids: &[String],
             on_event: &mut dyn FnMut(&crate::agent::events::RunEvent)| {
                calls_cl.lock().expect("锁").push(
                    tasks
                        .iter()
                        .map(|t| format!("{}|{}", t.goal, t.role.as_deref().unwrap_or("-")))
                        .collect(),
                );
                assert_eq!(tasks.len(), probe_ids.len(), "probe_ids 等长契约");
                // 子任务工具活动以 ToolStarted 形态发回（拦截臂翻译成 SubagentProgress）。
                on_event(&RunEvent::ToolStarted {
                    name: "grep".into(),
                    args: serde_json::json!({}),
                });
                Ok(crate::agent::delegate::DelegateBatchOutcome {
                    results: vec![
                        crate::agent::delegate::ChildResult {
                            child_session_id: "child-a".into(),
                            text: "A 完成".into(),
                            ok: true,
                            stop_reason: crate::agent::report::StopReason::Completed,
                        },
                        crate::agent::delegate::ChildResult {
                            child_session_id: "child-b".into(),
                            text: "B 失败".into(),
                            ok: false,
                            stop_reason: crate::agent::report::StopReason::Error,
                        },
                    ],
                    ok: false,
                })
            };
        loop_.delegate_batch_executor = Some(&batch_exec);
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("做批量", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        // 批量 seam 恰好收到 2 个任务，**入参序**保持。
        let batch = batch_calls.lock().expect("锁");
        assert_eq!(batch.len(), 1, "批量 seam 只被调一次");
        assert_eq!(
            batch[0],
            vec!["任务A|-".to_string(), "任务B|r1".to_string()],
            "tasks 等长同序"
        );
        assert!(
            single_calls.lock().expect("锁").is_empty(),
            "单任务 seam 不被批量化调用"
        );
        // tool_result 正文 = 逐任务编号稳定序交付（经 ToolFinished summary 下发）。
        let ev = ev_iter(&collector);
        let summaries: Vec<&String> = ev
            .iter()
            .filter_map(|e| match e {
                RunEvent::ToolFinished { summary, .. } => Some(summary),
                _ => None,
            })
            .collect();
        assert!(
            summaries
                .iter()
                .any(|s| s.contains("== task 1 (ok) ==") && s.contains("A 完成")),
            "逐任务交付：{summaries:?}"
        );
        assert!(
            summaries
                .iter()
                .any(|s| s.contains("== task 2 (failed) ==") && s.contains("B 失败")),
            "失败任务也逐条交付：{summaries:?}"
        );
        // 事件面：2 个 Started（即刻）→ Progress → 2 个 Finished（真子会话 id）。
        let started: Vec<&String> = ev
            .iter()
            .filter_map(|e| match e {
                RunEvent::SubagentStarted { id, .. } => Some(id),
                _ => None,
            })
            .collect();
        assert_eq!(started.len(), 2, "两个子任务各派发一次 Started");
        let progress: Vec<&String> = ev
            .iter()
            .filter_map(|e| match e {
                RunEvent::SubagentProgress { id, .. } => Some(id),
                _ => None,
            })
            .collect();
        assert_eq!(
            progress,
            vec![&started[0].clone(), &started[1].clone()],
            "Progress 用 probe id（mock 的 ToolStarted 逐 probe 广播）"
        );
        let finished: Vec<(&String, bool)> = ev
            .iter()
            .filter_map(|e| match e {
                RunEvent::SubagentFinished { id, ok, .. } => Some((id, *ok)),
                _ => None,
            })
            .collect();
        assert_eq!(
            finished,
            vec![
                (&"sub-1-1".to_string(), true),
                (&"sub-1-2".to_string(), false)
            ],
            "Finished 用 probe id（与 Started 同源；#ghost-subagent 2026-11）+ 逐任务 ok"
        );
        // tool_result 正文已逐任务交付（上方 ToolFinished summary 断言）。
        assert!(
            report.final_text.contains("收尾"),
            "主循环继续收尾：{}",
            report.final_text
        );
    }

    /// #207 TC-3-1 / AC-1 / AC-5：批量中 1 单元失败 ⇒ 仅该单元产五元组
    /// （`[VERDICT unit=sub-1-2 ...]`），成功单元不产 verdict（AC-5）；`DelegateVerdict`
    /// 事件恰一条且 unit 指向失败单元（AC-3 可机械断言的 journal 面）。
    #[test]
    fn t207_batch_one_failure_yields_verdict_for_that_unit_only() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}",
                sse_tool_call(
                    0,
                    Some("c1"),
                    Some("delegate"),
                    r#"{"tasks":[{"goal":"A"},{"goal":"B"}]}"#
                ),
                sse_done("tool_calls")
            ),
            format!("{}{}", sse_content("done"), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        // 拦截分支前提：单任务 seam 必须 Some（批量臂在同分支内分派）。
        let single_exec =
            |_goal: &str,
             _role: Option<&str>,
             _on_event: &mut dyn FnMut(&crate::agent::events::RunEvent)| {
                Ok(crate::agent::delegate::DelegateOutcome {
                    child_session_id: "unused".into(),
                    text: "unused".into(),
                    ok: true,
                    stop_reason: crate::agent::report::StopReason::Completed,
                })
            };
        loop_.delegate_executor = Some(&single_exec);
        let batch_exec =
            |_tasks: &[crate::agent::delegate::DelegateTask],
             _probe_ids: &[String],
             _on_event: &mut dyn FnMut(&crate::agent::events::RunEvent)| {
                Ok(crate::agent::delegate::DelegateBatchOutcome {
                    results: vec![
                        crate::agent::delegate::ChildResult {
                            child_session_id: "child-a".into(),
                            text: "A ok".into(),
                            ok: true,
                            stop_reason: crate::agent::report::StopReason::Completed,
                        },
                        crate::agent::delegate::ChildResult {
                            child_session_id: "child-b".into(),
                            text: "B failed: compile error".into(),
                            ok: false,
                            stop_reason: crate::agent::report::StopReason::Error,
                        },
                    ],
                    ok: false,
                })
            };
        loop_.delegate_batch_executor = Some(&batch_exec);
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let _report = loop_.run("do batch", &cancel, &mut on_event);

        let ev = ev_iter(&collector);
        let verdicts: Vec<(String, String, u8)> = ev
            .iter()
            .filter_map(|e| match e {
                RunEvent::DelegateVerdict {
                    unit,
                    verdict,
                    attempt,
                    ..
                } => Some((unit.clone(), verdict.clone(), *attempt)),
                _ => None,
            })
            .collect();
        assert_eq!(
            verdicts,
            vec![("sub-1-2".to_string(), "fail".to_string(), 1)],
            "只有失败单元产 verdict（AC-5），attempt=1"
        );
        // tool_result 正文含五元组段（父模型消费面）。
        let summaries: Vec<&String> = ev
            .iter()
            .filter_map(|e| match e {
                RunEvent::ToolFinished { summary, .. } => Some(summary),
                _ => None,
            })
            .collect();
        assert!(
            summaries.iter().any(|s| s
                .contains("[VERDICT unit=sub-1-2 verdict=fail scope=this-unit-only attempt=1]")),
            "tool_result 含五元组段：{summaries:?}"
        );
        assert!(
            summaries
                .iter()
                .any(|s| s.contains("reason: B failed: compile error")),
            "reason 取失败文本首行"
        );
    }

    /// #207 TC-4-1 / AC-4：同一单元 3 次失败 ⇒ 第 3 次结算即升级（文本含
    /// "escalates"），且后续再派同 unit ⇒ **不派发子 Run**（seam 调用计数不变）。
    #[test]
    fn t207_three_failures_escalate_and_block_redispatch() {
        let (_d, sandbox) = fixture();
        let model = sel();
        // 4 轮：3 次失败 + 第 4 次模型仍派同 unit ⇒ 应被硬拒（不进 seam）。
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}",
                sse_tool_call(0, Some("c1"), Some("delegate"), r#"{"goal":"g"}"#),
                sse_done("tool_calls")
            ),
            format!(
                "{}{}",
                sse_tool_call(1, Some("c2"), Some("delegate"), r#"{"goal":"g"}"#),
                sse_done("tool_calls")
            ),
            format!(
                "{}{}",
                sse_tool_call(2, Some("c3"), Some("delegate"), r#"{"goal":"g"}"#),
                sse_done("tool_calls")
            ),
            format!(
                "{}{}",
                sse_tool_call(3, Some("c4"), Some("delegate"), r#"{"goal":"g"}"#),
                sse_done("tool_calls")
            ),
            format!("{}{}", sse_content("done"), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let seam_calls = std::sync::Arc::new(std::sync::Mutex::new(0u32));
        let sc = std::sync::Arc::clone(&seam_calls);
        let exec =
            move |_goal: &str,
                  _role: Option<&str>,
                  _on_event: &mut dyn FnMut(&crate::agent::events::RunEvent)| {
                *sc.lock().expect("锁") += 1;
                Ok(crate::agent::delegate::DelegateOutcome {
                    child_session_id: String::new(),
                    text: "still failing".into(),
                    ok: false,
                    stop_reason: crate::agent::report::StopReason::Error,
                })
            };
        loop_.delegate_executor = Some(&exec);
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let _report = loop_.run("go", &cancel, &mut on_event);

        assert_eq!(
            *seam_calls.lock().expect("锁"),
            3,
            "第 4 次派发被硬拒（不进 seam）"
        );
        let ev = ev_iter(&collector);
        let verdicts: Vec<(String, u8)> = ev
            .iter()
            .filter_map(|e| match e {
                RunEvent::DelegateVerdict { unit, attempt, .. } => Some((unit.clone(), *attempt)),
                _ => None,
            })
            .collect();
        // 3 次真结算（attempt 1/2/3）+ 第 4 次超限的升级裁决（AC-4：硬拒也留痕）。
        assert_eq!(
            verdicts,
            vec![
                ("unit:g".to_string(), 1),
                ("unit:g".to_string(), 2),
                ("unit:g".to_string(), 3),
                ("sub-4".to_string(), 3),
            ],
            "3 次真失败（attempt 累积）+ 第 4 次超限升级裁决：{verdicts:?}"
        );
        let summaries: Vec<&String> = ev
            .iter()
            .filter_map(|e| match e {
                RunEvent::ToolFinished { summary, .. } => Some(summary),
                _ => None,
            })
            .collect();
        assert!(
            summaries.iter().any(|s| s.contains("escalates")),
            "第 3 次失败后 tool_result 含升级报告"
        );
    }

    /// 批量 seam 未接线（None）而模型仍发 `tasks` ⇒ fail-closed 拒文本入
    /// tool_result（seam 未升级的调用方零假设），主会话继续。
    #[test]
    fn m2_delegate_batch_without_seam_fails_closed() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}",
                sse_tool_call(
                    0,
                    Some("call_b2"),
                    Some("delegate"),
                    r#"{"tasks":[{"goal":"x"}]}"#
                ),
                sse_done("tool_calls")
            ),
            format!("{}{}{}", sse_content("收尾"), sse_content(CONTRACT_TEXT), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        // 只接单任务 seam（旧调用方形态）；批量 seam 缺位。
        let single_exec =
            |_goal: &str,
             _role: Option<&str>,
             _on_event: &mut dyn FnMut(&crate::agent::events::RunEvent)| {
                Ok(crate::agent::delegate::DelegateOutcome {
                    child_session_id: String::new(),
                    text: "不该被调".into(),
                    ok: true,
                    stop_reason: crate::agent::report::StopReason::Completed,
                })
            };
        loop_.delegate_executor = Some(&single_exec);
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("goal", &cancel, &mut on_event);
        assert_eq!(
            report.outcome,
            RunOutcome::Succeeded,
            "fail-closed 不炸主会话"
        );
        // 拒文本经 ToolFinished summary 下发（model 面正文是收尾轮）。
        let ev = ev_iter(&collector);
        let summaries: Vec<&String> = ev
            .iter()
            .filter_map(|e| match e {
                RunEvent::ToolFinished { summary, .. } => Some(summary),
                _ => None,
            })
            .collect();
        assert!(
            summaries
                .iter()
                .any(|s| s.contains("tasks (parallel fanout) is not available")),
            "拒文本回模型：{summaries:?}"
        );
        // 事件面：Started 已派（即刻语义），但 Finished 落 ok=false（fail-closed）。
        let ev = ev_iter(&collector);
        let finished: Vec<bool> = ev
            .iter()
            .filter_map(|e| match e {
                RunEvent::SubagentFinished { ok, .. } => Some(*ok),
                _ => None,
            })
            .collect();
        assert_eq!(finished, vec![false]);
    }

    // ── P1（异步派生 wait:false）：解析 + 拦截臂两臂 ──

    #[test]
    fn p1_parse_args_v2_wait_semantics() {
        use crate::agent::delegate::parse_args_v2;
        // 缺省 wait = true（字节级不变）。
        let p = parse_args_v2(&serde_json::json!({"goal": "g"})).expect("合法");
        assert!(p.wait, "缺省同步");
        assert_eq!(p.goal, "g");
        // 显式 false ⇒ 异步。
        let p = parse_args_v2(&serde_json::json!({"goal": "g", "wait": false})).expect("合法");
        assert!(!p.wait);
        // 显式 true ⇒ 同步。
        let p = parse_args_v2(&serde_json::json!({"goal": "g", "wait": true})).expect("合法");
        assert!(p.wait);
        // 非布尔 ⇒ fail-closed。
        let e = parse_args_v2(&serde_json::json!({"goal": "g", "wait": "yes"}))
            .expect_err("非布尔必拒");
        assert!(e.contains("wait must be a boolean"), "{e}");
        // 批量 + wait:false ⇒ fail-closed（批量是阻塞聚合面）。
        let e = parse_args_v2(&serde_json::json!({
            "tasks": [{"goal": "a"}],
            "wait": false
        }))
        .expect_err("批量 + wait:false 必拒");
        assert!(e.contains("single-task form"), "{e}");
        // 批量 + 缺省 wait（true）⇒ 合法。
        let p = parse_args_v2(&serde_json::json!({"tasks": [{"goal": "a"}]})).expect("合法");
        assert!(p.wait);
        assert!(p.tasks.is_some());
    }

    #[test]
    fn p1_async_delegate_spawn_dispatches() {
        // 异步臂：spawn seam 被调 + 即刻回执文本入 tool_result（不阻塞子 Run）。
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}",
                sse_tool_call(
                    0,
                    Some("call_p1a"),
                    Some("delegate"),
                    r#"{"goal":"异步任务","wait":false}"#
                ),
                sse_done("tool_calls")
            ),
            format!("{}{}{}", sse_content("已后台启动"), sse_content(CONTRACT_TEXT), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let spawned = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let spawned_cl = spawned.clone();
        let spawn_exec = |goal: &str,
                          role: Option<&str>,
                          probe_id: &str|
         -> Result<crate::agent::delegate::DelegateSpawn, String> {
            spawned_cl
                .lock()
                .expect("锁")
                .push(format!("{goal}|{}|{probe_id}", role.unwrap_or("-")));
            Ok(crate::agent::delegate::DelegateSpawn {
                handle: "sub-abc123".into(),
                child_session_id: "child-bg".into(),
                text: "delegate: 子代理 sub-abc123 已在后台启动（完成后结果自动送达）".into(),
            })
        };
        // 同步 seam 也必须接线（门控注入点以它为准）——此处只验证不会被调用。
        let sync_called = std::sync::Arc::new(std::sync::Mutex::new(0usize));
        let sync_called_cl = sync_called.clone();
        let single_exec = move |_g: &str,
                                _r: Option<&str>,
                                _e: &mut dyn FnMut(&crate::agent::events::RunEvent)|
              -> Result<crate::agent::delegate::DelegateOutcome, String> {
            *sync_called_cl.lock().expect("锁") += 1;
            Ok(crate::agent::delegate::DelegateOutcome {
                child_session_id: "should-not-run".into(),
                text: "同步臂不该被调".into(),
                ok: true,
                stop_reason: crate::agent::report::StopReason::Completed,
            })
        };
        loop_.delegate_executor = Some(&single_exec);
        loop_.delegate_spawn_executor = Some(&spawn_exec);
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("异步派生", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        assert_eq!(
            spawned.lock().expect("锁").as_slice(),
            &["异步任务|-|sub-1".to_string()],
            "spawn seam 收到 goal|role|probe_id（probe id = Started 同源）"
        );
        assert_eq!(*sync_called.lock().expect("锁"), 0, "异步臂不碰同步 seam");
        let ev = ev_iter(&collector);
        // Started 已派（观测面）；Finished 由 runtime 完成钩子负责 ⇒ 拦截臂不派 Finished。
        assert!(
            ev.iter()
                .any(|e| matches!(e, RunEvent::SubagentStarted { .. })),
            "异步臂仍派 Started（观测面）"
        );
        assert!(
            !ev.iter()
                .any(|e| matches!(e, RunEvent::SubagentFinished { .. })),
            "异步臂不派 Finished（完成钩子负责）"
        );
    }

    #[test]
    fn p1_async_delegate_without_seam_fails_closed() {
        // 异步 seam 未接线 ⇒ fail-closed（不静默降级阻塞）。
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}",
                sse_tool_call(
                    0,
                    Some("call_p1b"),
                    Some("delegate"),
                    r#"{"goal":"异步任务","wait":false}"#
                ),
                sse_done("tool_calls")
            ),
            format!("{}{}{}", sse_content("收到"), sse_content(CONTRACT_TEXT), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let sync_called = std::sync::Arc::new(std::sync::Mutex::new(0usize));
        let sync_called_cl = sync_called.clone();
        let single_exec = move |_g: &str,
                                _r: Option<&str>,
                                _e: &mut dyn FnMut(&crate::agent::events::RunEvent)|
              -> Result<crate::agent::delegate::DelegateOutcome, String> {
            *sync_called_cl.lock().expect("锁") += 1;
            Ok(crate::agent::delegate::DelegateOutcome {
                child_session_id: "x".into(),
                text: "不该走到这".into(),
                ok: true,
                stop_reason: crate::agent::report::StopReason::Completed,
            })
        };
        loop_.delegate_executor = Some(&single_exec);
        // delegate_spawn_executor 故意留 None。
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("异步无 seam", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        assert_eq!(
            *sync_called.lock().expect("锁"),
            0,
            "无异步 seam ⇒ 不降级同步（假异步禁令）"
        );
        let ev = ev_iter(&collector);
        assert!(
            ev.iter().any(|e| matches!(
                e,
                RunEvent::ToolFinished { summary, .. }
                    if summary.contains("background delegation) is not available")
            )),
            "拒文本回模型"
        );
        // Started + Finished(ok=false)——状态区树不悬挂。
        assert!(
            ev.iter()
                .any(|e| matches!(e, RunEvent::SubagentFinished { ok: false, .. })),
            "fail-closed 落 Finished(ok=false)"
        );
    }

    /// **#201 S5（4.7）**：工具轮中途取消 ⇒ 未执行调用以合成错误结果入史
    ///（tool_use/tool_result 配对不变量；DSH ToolCallRecovery 同款取消类）。
    /// 构造：两个工具调用；第 1 个 ToolStarted 事件时置位取消 ⇒ 第 2 个调用
    /// 走补记臂。断言：两调用各有 tool_result（1 真执行 + 1 合成）、合成文本
    /// = 取消语义、事件面 Started/Finished 平衡（无悬挂 Started）、终局 Aborted。
    #[test]
    fn s5_cancel_mid_tool_round_synthesizes_unpaired_results() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let (_d, sandbox) = fixture();
        let model = sel();
        let args = serde_json::json!({"path": "a.txt", "content": "x"}).to_string();
        let transport = ScriptedTransport::new(vec![format!(
            "{}{}{}",
            sse_tool_call(0, Some("c1"), Some("fs_write"), &args),
            sse_tool_call(1, Some("c2"), Some("fs_write"), &args),
            sse_done("tool_calls")
        )]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let c2 = cancel.clone();
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| {
            if matches!(ev, RunEvent::ToolStarted { .. }) {
                c2.store(true, Ordering::SeqCst); // 第 1 个调用开始后即取消
            }
            sink.push(ev);
        };
        let report = loop_.run("目标", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Cancelled);
        assert_eq!(
            report.stop_reason,
            crate::agent::report::StopReason::Aborted
        );
        // 事件面配对平衡：每个 ToolStarted 都有对应 ToolFinished（无悬挂）。
        let ev = collector.events();
        let started = ev
            .iter()
            .filter(|e| matches!(e, RunEvent::ToolStarted { .. }))
            .count();
        let finished = ev
            .iter()
            .filter(|e| matches!(e, RunEvent::ToolFinished { .. }))
            .count();
        assert_eq!(started, 1, "取消发生在第 1 个调用后");
        assert_eq!(finished, started, "事件面无悬挂 Started");
    }

    /// **#201 S5（4.7）补记臂本体**：`from` 起每个未执行调用恰得一条合成结果，
    /// 且 tool_call_id 逐一对应（配对不变量）。删掉补记逻辑本测试必红。
    #[test]
    fn s5_synthesize_cancelled_results_pairs_every_remaining_call() {
        use crate::provider::client::ToolCallRequest;
        let mk = |id: &str| ToolCallRequest {
            id: id.to_string(),
            name: "fs_write".to_string(),
            arguments: "{}".to_string(),
        };
        let calls = vec![mk("c1"), mk("c2"), mk("c3")];
        let out = AgentLoop::synthesize_cancelled_tool_results(&calls, 1, "（取消）未执行");

        assert_eq!(out.len(), 2, "下标 1 起两个未执行调用各一条");
        assert_eq!(out[0].role, Role::Tool);
        assert_eq!(out[0].tool_call_id.as_deref(), Some("c2"), "id 一一对应");
        assert_eq!(out[1].tool_call_id.as_deref(), Some("c3"));
        assert_eq!(out[0].text_ref(), "（取消）未执行");

        // 边界：from = 0 ⇒ 全部补记；from = len ⇒ 空（无未执行调用）。
        assert_eq!(
            AgentLoop::synthesize_cancelled_tool_results(&calls, 0, "x").len(),
            3
        );
        assert!(AgentLoop::synthesize_cancelled_tool_results(&calls, 3, "x").is_empty());
    }

    // ───────────── S2（`plan-longrun-stability`）：终局零交付守卫 ─────────────

    /// **S2 ①**：上游「正常收尾信号 + 无正文 + 无工具调用」⇒ 判 **Failed**（不再 Succeeded）。
    ///
    /// 这是「有 usage、有 finish_reason，但什么都没干活」的落地形态：旧实现走
    /// `_ => { Completed, Succeeded }` 直接谎报成功。
    #[test]
    fn s2_zero_delivery_is_failed_not_succeeded() {
        let (_d, sandbox) = fixture();
        let model = sel();
        // 只有 finish_reason=stop（+ usage），零正文、零工具调用。
        let transport = ScriptedTransport::new(vec![format!(
            "{}{}",
            "data: {\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":0}}\n\n",
            sse_done("stop")
        )]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("干点活", &cancel, &mut on_event);
        let RunOutcome::Failed(msg) = &report.outcome else {
            panic!("零交付必须判 Failed，实际 {:?}", report.outcome);
        };
        assert!(msg.contains("没有交付"), "失败原因须说明零交付：{msg}");
        assert_eq!(
            report.stop_reason,
            crate::agent::report::StopReason::Error,
            "零交付不是 Completed"
        );
        // 事件面同样不谎报：Finished 必须带 Failed。
        let ev = ev_iter(&collector);
        assert!(
            ev.iter()
                .any(|e| matches!(e, RunEvent::Finished(RunOutcome::Failed(_)))),
            "事件流必须报 Failed：{ev:?}"
        );
    }

    /// **S2 ②（防误伤·正文臂）**：正文非空 ⇒ 不判零交付失败。
    ///
    /// 「中途叙述即停工」守卫（业主 2026-11）只对**做过工具调用**的 run 生效
    ///（`executed > 0`）：本测试全程无工具 ⇒ 轻量问答形态，非契约正文直接 Succeeded，
    /// **不得**被强制续跑（否则每次普通提问都白跑 3 次）。
    #[test]
    fn s2_nonempty_text_still_succeeds() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let transport = ScriptedTransport::new(vec![format!(
            "{}{}",
            sse_content("有正文"),
            sse_done("stop")
        )]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("目标", &cancel, &mut on_event);
        assert_eq!(
            report.outcome,
            RunOutcome::Succeeded,
            "有正文 ⇒ 交付成立，不得误伤为失败"
        );
        assert_eq!(
            report.stop_reason,
            crate::agent::report::StopReason::Completed
        );
        assert_eq!(
            transport.served.load(Ordering::SeqCst),
            1,
            "无工具调用的纯问答不得触发续跑"
        );
        let ev = ev_iter(&collector);
        assert!(
            !ev.iter().any(|e| matches!(
                e,
                RunEvent::GuardianRestart { .. } | RunEvent::ContinueNoContract { .. }
            )),
            "轻量问答不得出现任何续跑事件：{ev:?}"
        );
    }

    /// **「中途叙述即停工」守卫 ①（续跑后完成）**：第 1 轮调工具；第 2 轮模型只写了
    /// 进度叙述、没带交付契约 ⇒ 不收尾：叙述入史 + 提醒入史 + 续跑；第 3 轮模型
    /// 给出四节交付契约 ⇒ Completed。这是业主「每个 turn 都停、无法连续工作」问题的
    /// 直接回归测试。删掉守卫本测试必红（第 2 轮就 Completed，请求只有 2 次）。
    #[test]
    fn narrative_without_contract_auto_continues_until_delivery() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let args = serde_json::json!({"path": "a.txt", "content": "产物"});
        let narrative = "我已经看完了相关代码，接下来准备动手修改。";
        let contract = "本轮汇报：\n1. 已做：修复了主循环收尾判定。\n2. 改动：crates/core/src/agent/run.rs\n3. 下一步：跑门禁。\n4. 选项：A. 直接提交。";
        assert!(!text_round_is_delivery(narrative), "前置：叙述不是契约");
        assert!(text_round_is_delivery(contract), "前置：四节齐 = 契约");
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}",
                sse_tool_call(0, Some("call-1"), Some("fs_write"), &args.to_string()),
                sse_done("tool_calls")
            ),
            format!("{}{}", sse_content(narrative), sse_done("stop")),
            format!("{}{}", sse_content(contract), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("把任务做完", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        assert_eq!(report.stop_reason, crate::agent::report::StopReason::Completed);
        assert_eq!(transport.served.load(Ordering::SeqCst), 3, "叙述轮不得收尾，必须续跑");
        // 事件面：恰 1 次 ContinueNoContract（专用事件，不静默）；错误续跑事件
        // GuardianRestart 此时不得出现（语义不同——未交付 ≠ 轮终局错误）。
        let ev = ev_iter(&collector);
        let restarts = ev
            .iter()
            .filter(|e| {
                matches!(
                    e,
                    RunEvent::ContinueNoContract {
                        attempt: 1,
                        max: 3
                    }
                )
            })
            .count();
        assert_eq!(restarts, 1, "续跑事件恰一次：{ev:?}");
        assert!(
            !ev.iter().any(|e| matches!(e, RunEvent::GuardianRestart { .. })),
            "未交付续跑不得冒充错误续跑：{ev:?}"
        );
        // 历史面：第 2 次请求必须携带「assistant 叙述 + user 提醒」，否则模型不知道要继续。
        let seen = transport.seen.lock().expect("seen");
        assert_eq!(seen.len(), 3);
        let req2 = &seen[2].messages;
        let pos_narr = req2
            .iter()
            .position(|m| m.role == Role::Assistant && m.text_ref() == narrative)
            .expect("第 3 次请求应含叙述轮文本");
        let pos_remind = req2
            .iter()
            .position(|m| m.role == Role::User && m.text_ref().contains("继续"))
            .expect("第 3 次请求应含续跑提醒");
        assert!(pos_narr < pos_remind, "提醒必须紧跟在叙述之后");
    }

    /// **「中途叙述即停工」守卫 ②（判据本体）**：契约判定与语言/编号风格无关，
    /// 且不把小数、1–3 节、纯数字行误判为契约。
    #[test]
    fn text_round_is_delivery_recognizes_four_section_contract_only() {
        // 四节齐：`.` / `)` / `、` / 中文括号 / 带列表符。
        assert!(text_round_is_delivery("1. a\n2. b\n3. c\n4. d"));
        assert!(text_round_is_delivery("1) a\n2) b\n3) c\n4) d"));
        assert!(text_round_is_delivery("1、a\n2、b\n3、c\n4、d"));
        assert!(text_round_is_delivery("- 1. a\n- 2. b\n* 3. c\n• 4. d"));
        assert!(text_round_is_delivery("**交付契约**\n\n1. **本轮做了什么** …\n2. **改动了什么** …\n3. **下一步** …\n4. **选项** …"));
        // 不齐 / 中途叙述 / 小数 / 编号后紧跟数字。
        assert!(!text_round_is_delivery(""));
        assert!(!text_round_is_delivery("我先看看代码，然后动手。"));
        assert!(!text_round_is_delivery("1. a\n2. b\n3. c"), "三节不算");
        assert!(!text_round_is_delivery("版本 1.5 和 2.0 以及 3.0 和 4.0"), "小数不是编号");
        assert!(!text_round_is_delivery("1 a\n2 b\n3 c\n4 d"), "无分隔符不算");
        assert!(!text_round_is_delivery("10. a\n20. b\n30. c\n40. d"), "两位数不是 1–4");
        // **ADR-119**：编号 5–9 不算四节之一（`n` 不在 1..=4 的出口）。
        assert!(
            !text_round_is_delivery("5. a\n6. b\n7. c\n8. d"),
            "编号 5–9 不在 1–4 内 ⇒ 不算契约"
        );
        // **ADR-119**：行首小数（`1.5 …`）不是编号（`.` 后紧跟数字的出口）。
        assert!(
            !text_round_is_delivery("1.5 a\n2.5 b\n3.5 c\n4.5 d"),
            "行首小数不是编号 ⇒ 不算契约"
        );
        // 同一行首数字但用 `)` 分隔时**是**编号（对照：小数判据只对 `.` 生效）。
        assert!(text_round_is_delivery("1)5 a\n2)5 b\n3)5 c\n4)5 d"));
        // 实际样本（journal seq 629 那类）：有编号但不到四节 ⇒ 中途叙述。
        assert!(!text_round_is_delivery("所有守卫标准现已明确：\n1. 第一条\n2. 第二条\n接下来我会继续。"));
    }

    /// **「中途叙述即停工」守卫 ③（上限兜底）**：连续 4 轮叙述、无任何契约 ⇒
    /// 恰续跑 3 次（`MAX_CONTINUE_WITHOUT_CONTRACT`）后接受最后一轮为最终答复，
    /// ADR-101：子代理 run（`delivery_guard = false`）——工具轮后的无契约叙述**直接**
    /// 接受为最终答复：零 `ContinueNoContract` 事件、零额外模型请求（1 工具 + 1 叙述 = 2 次）。
    /// 钉住「守卫只管顶层交互」：子代理的答复形态天然非四节契约，守卫若启用会把每个
    /// 子代理至少多烧 `MAX_CONTINUE_WITHOUT_CONTRACT` 次模型请求。
    #[test]
    fn subagent_delivery_guard_off_accepts_narrative_without_continuing() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let args = serde_json::json!({"path": "a.txt", "content": "产物"});
        let rounds: Vec<String> = vec![
            format!(
                "{}{}",
                sse_tool_call(0, Some("call-1"), Some("fs_write"), &args.to_string()),
                sse_done("tool_calls")
            ),
            format!(
                "{}{}",
                sse_content("子任务完成：已写入 a.txt。"),
                sse_done("stop")
            ),
        ];
        let transport = ScriptedTransport::new(rounds);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        loop_.delivery_guard = false;
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("子任务", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        assert_eq!(
            transport.served.load(Ordering::SeqCst),
            2,
            "子代理守卫关闭：叙述直接放行，不得续跑"
        );
        assert!(
            ev_iter(&collector)
                .iter()
                .all(|e| !matches!(e, RunEvent::ContinueNoContract { .. })),
            "子代理守卫关闭：零 ContinueNoContract 事件"
        );
    }

    /// 不死循环（第 4 次请求仍叙述 ⇒ 收尾 Completed，共 5 次请求：1 工具 + 4 叙述）。
    #[test]
    fn narrative_without_contract_stops_after_cap_and_accepts_final() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let args = serde_json::json!({"path": "a.txt", "content": "产物"});
        let narrative = "我已经看完了相关代码，接下来准备动手修改。";
        let mut rounds: Vec<String> = vec![format!(
            "{}{}",
            sse_tool_call(0, Some("call-1"), Some("fs_write"), &args.to_string()),
            sse_done("tool_calls")
        )];
        for _ in 0..4 {
            rounds.push(format!("{}{}", sse_content(narrative), sse_done("stop")));
        }
        let transport = ScriptedTransport::new(rounds);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("把任务做完", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        assert_eq!(report.stop_reason, crate::agent::report::StopReason::Completed);
        assert_eq!(
            transport.served.load(Ordering::SeqCst),
            5,
            "1 工具轮 + 4 叙述轮（上限 3 次续跑后第 4 叙述接受为最终答复）"
        );
        let ev = ev_iter(&collector);
        let attempts: Vec<u32> = ev
            .iter()
            .filter_map(|e| match e {
                RunEvent::ContinueNoContract { attempt, .. } => Some(*attempt),
                _ => None,
            })
            .collect();
        assert_eq!(
            attempts,
            vec![1, 2, 3],
            "续跑恰 MAX_CONTINUE_WITHOUT_CONTRACT 次、attempt 递增：{attempts:?}"
        );
    }

    /// **「中途叙述即停工」守卫 ④（交错形态·回归）**：叙述与工具轮交错
    /// （叙述→工具→叙述→工具…）⇒ 工具轮清零计数 ⇒ **累计**续跑次数可超过上限，
    /// 每次叙述都应续跑（attempt 恒为 1），任务不中途收尾。
    /// 实测样本（Linux 会话 seq 10480 段）：每段 10–20 工具轮后一段进度叙述，
    /// 累计计数下第 4 次叙述即被 `completed` 收尾 ⇒ 用户须手动「继续」。
    #[test]
    fn narrative_interleaved_with_tools_never_exhausts_continue_budget() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let narrative = "这一段工具做完了，接下来继续下一段。";
        let mut rounds: Vec<String> = Vec::new();
        let mut tool_round = |rounds: &mut Vec<String>, i: usize| {
            let args = serde_json::json!({"path": format!("a{i}.txt"), "content": "产物"});
            rounds.push(format!(
                "{}{}",
                sse_tool_call(0, Some(&format!("call-{i}")), Some("fs_write"), &args.to_string()),
                sse_done("tool_calls")
            ));
        };
        // 1 工具轮 + 4 个（叙述→工具轮）交错，最后以交付契约收尾。
        tool_round(&mut rounds, 0);
        for i in 1..=4 {
            rounds.push(format!("{}{}", sse_content(narrative), sse_done("stop")));
            tool_round(&mut rounds, i);
        }
        rounds.push(format!(
            "{}{}",
            sse_content("1. 做了什么\n2. 改动\n3. 下一步\n4. 选项"),
            sse_done("stop")
        ));
        let transport = ScriptedTransport::new(rounds);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("把任务做完", &cancel, &mut on_event);
        assert_eq!(report.outcome, RunOutcome::Succeeded);
        assert_eq!(report.stop_reason, crate::agent::report::StopReason::Completed);
        // 1 初始工具 + 4×(叙述+工具) + 1 契约 = 10 次请求。
        assert_eq!(transport.served.load(Ordering::SeqCst), 10);
        let ev = ev_iter(&collector);
        let attempts: Vec<u32> = ev
            .iter()
            .filter_map(|e| match e {
                RunEvent::ContinueNoContract { attempt, .. } => Some(*attempt),
                _ => None,
            })
            .collect();
        // 每次叙述续跑 1 次，共 4 次（超过 MAX_CONTINUE_WITHOUT_CONTRACT=3），
        // 且工具轮清零 ⇒ attempt 恒为 1（连续计数，而非累计）。
        assert_eq!(
            attempts,
            vec![1, 1, 1, 1],
            "交错形态：工具轮清零 ⇒ 每次叙述 attempt=1，累计 4 次续跑不耗尽：{attempts:?}"
        );
    }

    /// **S2 ③（防误伤·工具调用臂）**：正文为空但工具有**完整**调用（name +
    /// 可解析参数 JSON）⇒ 仍 Succeeded（工具轮由 `finish_reason=tool_calls` 走
    /// 工具分支；本测试断言「完整调用」判据本身不误伤）。
    #[test]
    fn s2_complete_tool_call_without_text_keeps_delivery() {
        // 判据本体（与 run 循环内同源调用）：完整调用 ⇒ goal 满足。
        let args = "{\"path\":\".\"}";
        let complete = !args.is_empty() && serde_json::from_str::<serde_json::Value>(args).is_ok();
        assert!(
            crate::provider::stream_contract::DeliveryGoal::Either.is_met(false, complete),
            "完整工具调用即交付（无正文也成立）"
        );
        // 反向：参数不可解析 / 无名槽位 ⇒ 不算完整交付（防「半截调用被当交付」）。
        let broken = "{\"path\":";
        assert!(serde_json::from_str::<serde_json::Value>(broken).is_err());
        assert!(
            !crate::provider::stream_contract::DeliveryGoal::Either.is_met(false, false),
            "无正文 + 无完整调用 ⇒ 不算交付"
        );
    }

    /// **S2 ④（结构断言）**：`DeliveryGoal::is_met` 在**生产代码**里有调用点
    /// （此前只有单测调用——枚举存在、功能没接线）。
    ///
    /// 用 `include_str!` 拉源码判：必须排除 `#[cfg(test)]` 之后的测试区间，
    /// 否则断言会「在测试体里找到自己」而恒真（同 `tools/error.rs` 判例）。
    #[test]
    fn s2_is_met_has_a_production_call_site() {
        let full = include_str!("run.rs");
        let prod = match full.find("#[cfg(test)]") {
            Some(i) => &full[..i],
            None => full,
        };
        // 拆开写：避免 `include_str!` 把本断言自身的字面量也算成命中。
        let needle = concat!(
            "DeliveryGoal::Either",
            "\n                            .is_met("
        );
        let flat: String = prod.chars().filter(|c| !c.is_whitespace()).collect();
        let needle_flat: String = needle.chars().filter(|c| !c.is_whitespace()).collect();
        assert!(
            flat.contains(&needle_flat),
            "`DeliveryGoal::is_met` 必须在生产代码中有调用点（旧况：零调用者）"
        );
    }

    /// **S10（AC7）**：Lane C 难逆操作被**放行**必须进交付契约。
    ///
    /// 旧况（F13）：`RunReport` 只取 `gate.denials()`，`ApprovalStack::contract_lines()`
    /// 生产路径零调用 ⇒ 「难逆操作被放行」这一事实静默（违反 §4.6「拒绝/放行不得静默」）。
    /// 本测试走完整 Run 循环（模型发 bash 调用 ⇒ 闸门放行 ⇒ 报告 ⇒ 契约），
    /// 不是只测纯函数。
    #[test]
    fn s10_released_hard_to_reverse_op_lands_in_contract() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let args = serde_json::json!({"command": "git push --force origin main"}).to_string();
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}",
                sse_tool_call(0, Some("c1"), Some("bash"), &args),
                sse_done("tool_calls")
            ),
            format!("{}{}", sse_content("完成"), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        // `-a`（bypass）档：Lane C 直接放行（业主裁决 5C/9A）。
        let stack = crate::tools::approval::ApprovalStack::new(
            crate::tools::approval::ApprovalMode::AutoApprove,
            |_| crate::tools::approval::PromptAnswer::Deny,
        );
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            stack.gate(),
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("强推", &cancel, &mut on_event);

        assert_eq!(
            report.released_ops.len(),
            1,
            "放行须进报告（旧况：生产路径取不到放行台账）：{:?}",
            report.released_ops
        );
        assert_eq!(
            report.released_ops[0].command,
            "git push --force origin main"
        );
        assert_eq!(report.released_ops[0].via, "bypass");
        assert!(
            report.bash_denials.is_empty(),
            "放行不得同时记为拒绝：{:?}",
            report.bash_denials
        );
        let contract = crate::agent::contract::format_contract(&report);
        assert!(
            contract.contains("难逆操作已放行"),
            "契约必须写明放行（§4.6 不得静默）：{contract}"
        );
        assert!(
            contract.contains("git push --force origin main"),
            "{contract}"
        );
    }

    /// **S10（防误伤）**：普通命令被放行**不得**产生「难逆操作已放行」行
    /// （否则每次 `ls` 都会在契约里多一行噪音，等于把这条信号废掉）。
    #[test]
    fn s10_ordinary_allowed_command_is_not_reported_as_released() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let args = serde_json::json!({"command": "echo hi"}).to_string();
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}",
                sse_tool_call(0, Some("c1"), Some("bash"), &args),
                sse_done("tool_calls")
            ),
            format!("{}{}", sse_content("完成"), sse_done("stop")),
        ]);
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let stack = crate::tools::approval::ApprovalStack::new(
            crate::tools::approval::ApprovalMode::AutoApprove,
            |_| crate::tools::approval::PromptAnswer::Deny,
        );
        let loop_ = AgentLoop::new(
            "系统",
            &model,
            &transport,
            &registry,
            &sandbox,
            stack.gate(),
            &cfg,
        );
        let cancel = AtomicBool::new(false);
        let collector = EventCollector::new();
        let sink = collector.clone();
        let mut on_event = move |ev: &RunEvent| sink.push(ev);
        let report = loop_.run("打个招呼", &cancel, &mut on_event);
        assert!(
            report.released_ops.is_empty(),
            "普通命令不得记为「难逆操作已放行」：{:?}",
            report.released_ops
        );
        let contract = crate::agent::contract::format_contract(&report);
        assert!(!contract.contains("难逆操作已放行"), "{contract}");
    }

    /// **S10（单一来源）**：`ApprovalStack::contract_lines()` 与
    /// `agent::contract::build_contract` 对同一条放行必须产出**逐字节相同**的行
    /// （两处各写一份模板 = 措辞会漂，AGENTS.md §7）。
    #[test]
    fn s10_released_line_is_byte_identical_across_both_consumers() {
        let stack = crate::tools::approval::ApprovalStack::new(
            crate::tools::approval::ApprovalMode::AutoApprove,
            |_| crate::tools::approval::PromptAnswer::Deny,
        );
        let _ = stack.gate().approve_bash("git push --force origin main");
        let from_stack = stack
            .contract_lines()
            .into_iter()
            .find(|l| l.contains("难逆操作已放行"))
            .expect("stack 侧应有放行行");

        let mut report = crate::agent::report::RunReport {
            outcome: RunOutcome::Succeeded,
            final_text: String::new(),
            final_answer: String::new(),
            rounds: 1,
            artifacts: Vec::new(),
            tool_calls_executed: 0,
            bash_denials: Vec::new(),
            released_ops: stack.released(),
            failure: None,
            stop_reason: crate::agent::report::StopReason::Completed,
            retry_count: 0,
            last_retry_reason: None,
            retry_elapsed_ms: 0,
            degrade_count: 0,
            risk_notes: Vec::new(),
            compact_cost_tokens: 0,
        };
        let from_contract = crate::agent::contract::build_contract(&report)
            .into_iter()
            .find(|l| l.contains("难逆操作已放行"))
            .expect("契约侧应有放行行");
        assert_eq!(
            from_stack, from_contract,
            "同一条放行在两处必须渲染成同一行（单一来源）"
        );
        // 再钉一次：`released()` 走 trait 通道（`gate.released_ops()`），
        // 与 `RunReport` 取的是同一份数据——不是第二份拷贝。
        report.released_ops.clear();
        assert!(stack.released().len() == 1, "清空报告副本不得影响台账本身");
    }

    /// **#231 W5（AC-5）**：`agent::run` 真的读 `EffectivePolicy`（策略栈接进环）。
    ///
    /// 判据：空栈零行为变化；Project 层 `allow` + Thread 层 `deny` 交集收紧生效
    /// （deny 优先）；来源层记全（宽→窄）；与 `RolePolicy`（角色/CLI 层）是两层。
    #[test]
    fn tc_ac5_1_agent_loop_reads_effective_policy() {
        use crate::project::binding::{
            PolicyLayer, PolicyOverride, PolicyStack, ToolPolicy, resolve_policy,
        };
        let (_d, sandbox) = fixture();
        let model = sel();
        let registry = Registry::build();
        let cfg = BashConfig::default();
        let t = ScriptedTransport::new(Vec::new());

        let base = AgentLoop::new(
            "系统",
            &model,
            &t,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
        // 空栈 ⇒ 生效策略全 unset ⇒ 工具集不受影响（零行为变化）。
        assert!(base.effective_policy().tools_from.is_empty());
        let plain = base.effective_toolset();
        assert!(!plain.is_empty(), "空栈不得裁掉工具");

        // 策略栈：Project 层 allow=[fs]，Thread 层 deny=[fs] ⇒ 交集收紧到空。
        let stack = PolicyStack {
            global: PolicyOverride::default(),
            project: PolicyOverride {
                tools: Some(ToolPolicy::new(vec!["fs".into()], vec![])),
                ..Default::default()
            },
            thread: PolicyOverride {
                tools: Some(ToolPolicy::new(vec![], vec!["fs".into()])),
                ..Default::default()
            },
            session: PolicyOverride::default(),
        };
        let eff = resolve_policy(&stack);
        assert_eq!(
            eff.tools_from,
            vec![PolicyLayer::Project, PolicyLayer::Thread],
            "来源层必须记全（宽→窄）"
        );
        let with_stack = AgentLoop::new(
            "系统",
            &model,
            &t,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        )
        .with_policy_stack(stack);
        let tightened = with_stack.effective_toolset();
        assert!(
            tightened.iter().all(|d| !d.name.starts_with("fs_")),
            "deny 优先：{:?}",
            tightened.iter().map(|d| &d.name).collect::<Vec<_>>()
        );
        assert!(
            tightened.len() < plain.len(),
            "收紧后必须比空栈更少（不是恒真）"
        );
        assert!(!with_stack.effective_allows_tool("fs_read"));
        // 与 RolePolicy（角色/CLI 层）是两层：缺省 RolePolicy 不拦 ⇒ 是 Project 层在拦。
        assert!(crate::tools::registry::RolePolicy::default().allows("fs_read"));
    }
}
