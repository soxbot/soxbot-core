//! agent 执行循环与 Run 状态机（T12 核心，裁定 #3/#4/#5/#6/#8）。
//!
//! 循环：发送 → 流式透传 + 工具调用聚合 → `finish_reason` 分流：
//! `stop` ⇒ Succeeded；`tool_calls` ⇒ 逐个执行（Registry+沙箱+审批）→
//! 结果入史 → 下一轮；`length` ⇒ Failed（截断）。**工具执行错误入史不致命**
//! （§4.9：agent 换方案）；仅循环级故障才 Failed/Cancelled。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::prompt::ToolDef;
use crate::provider::capability::{RequestNeed, estimate_tokens, plan_request};
use crate::provider::client::{
    ChatMessage, ChatRequest, ChatTransport, StreamEvent, StreamUsage, ToolCallAccumulator,
};
use crate::provider::thinking::ThinkingLevel;
use crate::provider::config::SelectedModel;
use crate::provider::error::ProviderError;
use crate::session::model::Role;
use crate::tools::approval::ApprovalGate;
use crate::tools::bash_tool::BashConfig;
use crate::tools::ToolOutput;
use crate::tools::registry::{Registry, ToolContext};
use crate::tools::sandbox::PathSandbox;

use super::events::{RunEvent, RunOutcome};
use super::report::RunReport;

/// 单次 Run 的工具轮次上限（M1a 裁定 #3：防失控；超出 ⇒ 可操作失败）。
pub const MAX_TOOL_ROUNDS: usize = 25;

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
    /// 是否允许自动降采样（#131 T3.3；来源 = `images.autoResize`，每模型可覆盖）。
    pub image_auto_resize: bool,
    /// 工具轮次上限（默认 [`MAX_TOOL_ROUNDS`]；测试可调小）。
    pub max_tool_rounds: usize,
    /// 思考档位（#126；`Off` = **不发任何思考字段**）。来源 = `config.default_thinking_level`
    /// （CLI 与角色段已在 CLI 侧归并——单一真源）。模型不支持推理 ⇒ 经 [`plan_request`] 降级为
    /// 不发送（并在 runtime 侧**显式告警**，不静默）。
    pub thinking: ThinkingLevel,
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
        Self {
            system,
            model,
            transport,
            registry,
            sandbox,
            gate,
            bash_config,
            net_config: crate::tools::net_tools::NetConfig::default(),
            role_policy: None,
            image_auto_resize: true,
            max_tool_rounds: MAX_TOOL_ROUNDS,
            thinking: ThinkingLevel::Off,
        }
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
        // #108-T5：跨轮真实用量累计（provider 真值优先；无 ⇒ 估算诚实回落）。
        let mut cumulative_real: u64 = 0;
        // #136 TUI-2：累计真实 input/output（footer 的 `↑in ↓out`；0 = 本次无真值）。
        let mut cumulative_in: u64 = 0;
        let mut cumulative_out: u64 = 0;
        let mut rounds = 0usize;
        let mut artifacts: Vec<PathBuf> = Vec::new();
        let mut executed = 0usize;
        let limit = self.model.caps.context_window;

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
                    &mut final_text,
                    String::new(),
                    rounds,
                    artifacts,
                    executed,
                    cumulative_real,
                    cumulative_in,
                    cumulative_out,
                    limit,
                    on_event,
                );
            }
        };

        let outcome;
        loop {
            // 取消检查点（裁定 #4：每轮开始）。
            if cancel.load(Ordering::SeqCst) {
                outcome = RunOutcome::Cancelled;
                break;
            }
            rounds += 1;
            if rounds > self.max_tool_rounds {
                outcome = RunOutcome::Failed(format!(
                    "工具轮次超出上限（{}）——任务超出单轮工具预算，请拆分目标后重试",
                    self.max_tool_rounds
                ));
                break;
            }
            on_event(&RunEvent::RoundStarted(rounds));
            // 用量上报（裁定 #6：AC-12 数据源；used 随轮次增长）。
            let input_est = estimate_tokens(
                &messages
                    .iter()
                    .map(|m| m.text_ref())
                    .collect::<Vec<_>>(),
            );
            // #108-T5：计费面收口——provider 真实 usage 优先（input+output）；无 ⇒ 估算诚实回落。
            // provider 真实累计优先；无 ⇒ 估算诚实回落（不混算防重复计）。
            let used = if cumulative_real > 0 {
                cumulative_real
            } else {
                input_est + estimate_tokens(&[final_text.as_str()])
            };
            on_event(&RunEvent::Usage {
                used,
                limit,
                input: cumulative_in,
                output: cumulative_out,
            });

            // #131 T3.5：张数上限在**组装侧**判定——超限 fail-loud。
            // ★ 不得静默丢图：丢图 = 静默降级，用户会以为模型「看见了」。
            let image_count = crate::provider::client::total_images(&messages);
            if image_count > crate::tools::decode::MAX_IMAGES_PER_REQUEST {
                outcome = RunOutcome::Failed(format!(
                    "本次请求携带 {image_count} 张图像，超过每请求上限 {}——请减少图片后重试",
                    crate::tools::decode::MAX_IMAGES_PER_REQUEST
                ));
                break;
            }
            let request = ChatRequest {
                messages: messages.clone(),
                // #115：可用集唯一函数——prompt 工具段与 request.tools 同源
                //（禁用/角色裁减一处生效，杜绝「看得见调不动」）。
                tools: crate::tools::registry::active_tool_defs(
                    self.registry.defs().into_iter().cloned().collect(),
                    &self.net_config,
                    self.role_policy.as_ref(),
                ),
                max_output_tokens: self.model.caps.max_tokens,
                // #126：档位落请求（plan 已按模型能力降级 ⇒ 不支持时这里为 Off）。
                thinking: if plan.use_reasoning {
                    self.thinking
                } else {
                    ThinkingLevel::Off
                },
            };
            let mut stream = match self.transport.stream(self.model, &request, plan.use_tools) {
                Ok(s) => s,
                Err(e) => {
                    outcome = RunOutcome::Failed(e.to_string());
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
            if let Some(u) = stream_usage.take() {
                cumulative_real += u.total();
                cumulative_in += u.input_tokens;
                cumulative_out += u.output_tokens;
            }
            if let Some(e) = stream_error {
                // 流中途错误（每个事件单独判错——T5 设计）：循环级故障。
                outcome = RunOutcome::Failed(e.to_string());
                break;
            }

            let is_tool_round = finish_reason.as_deref() == Some("tool_calls");
            if !is_tool_round {
                // stop / 未知原因 ⇒ 完成；length ⇒ 截断失败（不静默截断，§4.9）。
                outcome = match finish_reason.as_deref() {
                    Some("length") => RunOutcome::Failed(
                        "输出达到 max_tokens 上限被截断——请缩小目标或调大模型 maxTokens"
                            .to_string(),
                    ),
                    _ => RunOutcome::Succeeded,
                };
                break;
            }

            // 工具轮：聚合 → 执行 → 结果入史（裁定 #8：工具错误入史不致命）。
            let calls = acc.finish();
            if calls.is_empty() {
                outcome = RunOutcome::Failed(
                    "模型声明工具调用但未产出可解析的调用（协议错误）".to_string(),
                );
                break;
            }
            messages.push(ChatMessage::assistant_with_calls(
                std::mem::take(&mut round_text),
                calls.clone(),
            ));
            let mut cancelled_mid = false;
            for call in &calls {
                if cancel.load(Ordering::SeqCst) {
                    cancelled_mid = true;
                    break;
                }
                // #136 TUI-1：入参**先解析再发事件**（否则事件面拿不到 args）。
                let args: serde_json::Value =
                    serde_json::from_str(&call.arguments).unwrap_or(serde_json::Value::Null);
                on_event(&RunEvent::ToolStarted {
                    name: call.name.clone(),
                    args: args.clone(),
                });
                let ctx = ToolContext::new(
                    self.sandbox,
                    self.gate,
                    self.bash_config,
                    &self.net_config,
                )
                .with_role_policy(self.role_policy.as_ref())
                .with_image_auto_resize(self.image_auto_resize);
                // #136 TUI-1：耗时由**本层**测量（呈现层不得猜）。
                let started_at = std::time::Instant::now();
                let result = self.registry.execute(&call.name, &args, &ctx);
                let duration_ms = started_at.elapsed().as_millis() as u64;
                let ok = result.is_ok();
                executed += 1;
                if ok {
                    Self::record_artifact(&call.name, &args, self.sandbox, &mut artifacts);
                }
                let out = match result {
                    Ok(out) => out,
                    Err(e) => ToolOutput::text(
                        serde_json::to_string(&e)
                            .unwrap_or_else(|_| format!("{{\"error\":\"{e}\"}}")),
                    ),
                };
                // #136 TUI-1：结果正文**随事件下发**（超限显式截断 + 标记，不静默丢）。
                on_event(&RunEvent::ToolFinished {
                    name: call.name.clone(),
                    ok,
                    summary: crate::agent::events::truncate_tool_text(&out.text),
                    duration_ms,
                });
                messages.push(ChatMessage::tool_result_with_blocks(
                    &call.id,
                    out.text,
                    out.blocks,
                ));
            }
            if cancelled_mid {
                outcome = RunOutcome::Cancelled;
                break;
            }
        }
        self.finish(
            outcome,
            &mut final_text,
            final_answer,
            rounds,
            artifacts,
            executed,
            cumulative_real,
            cumulative_in,
            cumulative_out,
            limit,
            on_event,
        )
    }

    /// fs_write/fs_edit 成功 ⇒ 记录产物绝对路径（契约②；越界失败不记录）。
    fn record_artifact(
        name: &str,
        args: &serde_json::Value,
        sandbox: &PathSandbox,
        artifacts: &mut Vec<PathBuf>,
    ) {
        if name != "fs_write" && name != "fs_edit" {
            return;
        }
        if let Some(p) = args.get("path").and_then(|v| v.as_str())
            && let Ok(resolved) = sandbox.ensure_inside(std::path::Path::new(p))
            && !artifacts.contains(&resolved)
        {
            artifacts.push(resolved);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn finish(
        &self,
        outcome: RunOutcome,
        final_text: &mut String,
        final_answer: String,
        rounds: usize,
        artifacts: Vec<PathBuf>,
        executed: usize,
        // #108-T5：终局真实用量（0=无真值——不发帧）。
        cumulative_real: u64,
        // #136 TUI-2：终局真实 input/output 分项（0=无真值）。
        cumulative_in: u64,
        cumulative_out: u64,
        limit: u64,
        on_event: &mut dyn FnMut(&RunEvent),
    ) -> RunReport {
        // #108-T5：终局真实用量上报（轮首估算之外的收口帧——真值优先）。
        if cumulative_real > 0 {
            on_event(&RunEvent::Usage {
                used: cumulative_real,
                limit,
                input: cumulative_in,
                output: cumulative_out,
            });
        }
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
            outcome,
            final_text: std::mem::take(final_text),
            final_answer,
            rounds,
            artifacts,
            tool_calls_executed: executed,
            failure,
        }
    }
}

/// 工具定义计数（Registry 视图的便捷透传；测试与 T10 统计用）。
pub fn tool_def_count(registry: &Registry) -> usize {
    let defs: Vec<ToolDef> = registry.defs().into_iter().cloned().collect();
    defs.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::client::{ChatStream, ToolCallRequest};
    use crate::tools::approval::AllowAllGate;
    use std::sync::atomic::AtomicUsize;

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
        fn stream(
            &self,
            _sel: &SelectedModel,
            request: &ChatRequest,
            _use_tools: bool,
        ) -> Result<ChatStream, ProviderError> {
            self.seen.lock().expect("seen").push(request.clone());
            let idx = self.served.fetch_add(1, Ordering::SeqCst);
            let body = self
                .rounds
                .get(idx)
                .cloned()
                .ok_or_else(|| ProviderError::Network {
                    url: "script://mock".into(),
                    detail: format!("脚本轮次耗尽（请求第 {} 轮）", idx + 1),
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
            api_key: None,
            caps: crate::provider::config::ModelDef {
                name: Some("Mock".into()),
                reasoning: false,
                context_window: 100_000,
                max_tokens: 4_096,
                supports_tools: true,
                image_auto_resize: None,
                rank: None,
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
        assert!(matches!(
            ev[1],
            RunEvent::Usage {
                limit: 100_000,
                ..
            }
        ));
        assert_eq!(
            *ev.last().expect("末事件"),
            RunEvent::Finished(RunOutcome::Succeeded)
        );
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
            format!("{}{}", sse_content("写好了。\n更多细节"), sse_done("stop")),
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
            report.final_answer, "写好了。\n更多细节",
            "① 原料 = 最后一段非空轮次"
        );
        assert!(
            report.final_text.contains("我先写个文件。"),
            "final_text 仍是跨轮累计（供用量估算）"
        );
        assert_eq!(
            crate::agent::contract::build_contract(&report)[0],
            "① 结论：写好了。",
            "有工具轮时 ① 不得取前言"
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
            format!("{}{}", sse_content("好了"), sse_done("stop")),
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
            format!("{}{}", sse_content("已写入"), sse_done("stop")),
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
            format!("{}{}", sse_content("已换方案"), sse_done("stop")),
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
            format!("{}{}", sse_content("改用 fs 完成"), sse_done("stop")),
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
        assert!(report.failure.expect("失败原因").contains("拆分目标"));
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
        let report = loop_.run("两轮任务", &cancel, &mut on_event);
        assert!(matches!(report.outcome, RunOutcome::Failed(_)));
        assert!(report.failure.expect("原因").contains("脚本轮次耗尽"));
    }

    /// 用量事件：used 随轮次单调不减（裁定 #6，AC-12 数据源）。
    #[test]
    fn usage_is_monotonic_and_limited() {
        let (_d, sandbox) = fixture();
        let model = sel();
        let args = serde_json::json!({"path": "a.txt", "content": "x"});
        let transport = ScriptedTransport::new(vec![
            format!(
                "{}{}",
                sse_tool_call(0, Some("c"), Some("fs_write"), &args.to_string()),
                sse_done("tool_calls")
            ),
            format!("{}{}", sse_content("ok"), sse_done("stop")),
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
        assert_eq!(u.len(), 2, "每轮一次用量");
        assert!(u[0].0 <= u[1].0, "单调不减：{u:?}");
        assert!(u.iter().all(|(_, l)| *l == 100_000));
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
            format!("{}{}", sse_content("完成"), sse_done("stop")),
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
        let mut loop1 =
            AgentLoop::new("系统", &model, &t1, &registry, &sandbox, &AllowAllGate, &cfg);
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
        assert!(names1.iter().any(|n| n == "fs_read"), "非 net 工具应在：{names1:?}");
        // net 开启 ⇒ 含 net（与禁用同一函数派生）。
        let t2 = ScriptedTransport::new(vec![format!("{}{}", sse_content("ok"), sse_done("stop"))]);
        let mut loop2 = AgentLoop::new("系统", &model, &t2, &registry, &sandbox, &AllowAllGate, &cfg);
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
        let mut loop_ = AgentLoop::new(
            "系统",
            &model,
            &t,
            &registry,
            &sandbox,
            &AllowAllGate,
            &cfg,
        );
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
            let transport = ScriptedTransport::new(vec![format!(
                "{}{}",
                sse_content("好"),
                sse_done("stop")
            )]);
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
}
