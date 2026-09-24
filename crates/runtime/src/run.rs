//! `-p` 单次 Run 组合层（T10，裁定 #3/#4/#5）：config → models → 沙箱 →
//! 审批 → agent 循环 → 交付契约。
//!
//! runtime 是组合层（cli → runtime → core）：cli 不直接依赖 core（白名单），
//! 本模块把 T12 的 `AgentLoop` 与 T10 的契约格式化组装为单一入口。
//!
//! **拓扑裁定（#83 裁定 #3）**：M1a 的 `-p` 单次 Run **进程内执行**，不经
//! daemon serve loop（daemon 全功能属后续；§4.3 attach 语义保留于 TUI 启动
//! 序列）。workspace root 由调用方传入（cli = 进程 cwd，裁定 #6）。

use std::path::Path;
use std::sync::atomic::AtomicBool;

use soxbot_core::agent::contract::format_contract;
use soxbot_core::agent::{AgentLoop, RunOutcome};
use soxbot_core::prompt::base_prompt;
use soxbot_core::provider::client::{AnthropicMessages, ChatTransport, OpenAiCompletions};
use soxbot_core::provider::config::{ModelsConfig, SelectedModel};
use soxbot_core::tools::approval::ApprovalStack;
use soxbot_core::tools::bash_tool::BashConfig;
use soxbot_core::tools::registry::Registry;
use soxbot_core::tools::sandbox::PathSandbox;

use crate::config::Config;
use crate::paths::RuntimePaths;

/// 事件类型重导出（cli 白名单内消费——不直接依赖 core）。
pub use soxbot_core::agent::RunEvent;

/// 一次 `-p` 执行的结果：契约文本 + 是否成功（cli 据此定退出码）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOnceOutcome {
    /// 交付契约全文（含 ①②③；失败/取消同样完整——"失败也要交付"）。
    pub contract: String,
    /// Run 是否成功（失败/取消 ⇒ false）。
    pub ok: bool,
}

/// 生产入口：按 config/models 真实加载并分派 transport（裁定 #5）。
///
/// workspace = 进程 cwd（裁定 #6）。
///
/// # Errors
/// 前置失败（models.json 加载、select、env key 缺失等）——**调用方应把错误
/// #99-T2：四值审批策略（CLI 面词汇；映射到 core [`ApprovalMode`]）。
///
/// S3 决策 A（级联定序）：显式 `--approval-policy` > `-a` > `--no-approve`；
/// TUI 交互默认 `Ask`（决策 ③）。经 runtime 白名单重导出，cli 不直依赖 core。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalPolicy {
    /// bash 全自动允许（≡ M1a `-a`）。
    Auto,
    /// 交互内联审批（TUI 默认）。
    Ask,
    /// bash 一律拒绝（≡ M1a `-p` 默认）。
    Deny,
    /// 只读放行、写类拒绝（T3 判定表；落地前 fail-closed 全拒）。
    DenyReadonly,
}

impl ApprovalPolicy {
    /// 映射到 core 审批模式。
    #[must_use]
    pub fn to_mode(self) -> soxbot_core::tools::approval::ApprovalMode {
        match self {
            Self::Auto => soxbot_core::tools::approval::ApprovalMode::AutoApprove,
            Self::Ask => soxbot_core::tools::approval::ApprovalMode::Interactive,
            Self::Deny => soxbot_core::tools::approval::ApprovalMode::DenyBash,
            Self::DenyReadonly => soxbot_core::tools::approval::ApprovalMode::DenyReadonly,
        }
    }

    /// 由 core 模式回映射（args 解析经 `policy_from_flags` 后回填）。
    #[must_use]
    pub fn from_mode(mode: soxbot_core::tools::approval::ApprovalMode) -> Self {
        match mode {
            soxbot_core::tools::approval::ApprovalMode::AutoApprove => Self::Auto,
            soxbot_core::tools::approval::ApprovalMode::Interactive => Self::Ask,
            soxbot_core::tools::approval::ApprovalMode::DenyBash => Self::Deny,
            soxbot_core::tools::approval::ApprovalMode::DenyReadonly => Self::DenyReadonly,
        }
    }

    /// 解析字面值（`--approval-policy <v>`；未知值 ⇒ None ⇒ args 层报错）。
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "auto" => Some(Self::Auto),
            "ask" => Some(Self::Ask),
            "deny" => Some(Self::Deny),
            "deny-readonly" => Some(Self::DenyReadonly),
            _ => None,
        }
    }
}

#[cfg(test)]
mod policy_tests {
    use super::ApprovalPolicy;

    /// #99-T2：parse / to_mode / from_mode 往返与非法值。
    #[test]
    fn approval_policy_round_trip() {
        for (s, p) in [
            ("auto", ApprovalPolicy::Auto),
            ("ask", ApprovalPolicy::Ask),
            ("deny", ApprovalPolicy::Deny),
            ("deny-readonly", ApprovalPolicy::DenyReadonly),
        ] {
            assert_eq!(ApprovalPolicy::parse(s), Some(p));
            assert_eq!(ApprovalPolicy::from_mode(p.to_mode()), p);
        }
        assert_eq!(ApprovalPolicy::parse("yolo"), None);
        // M1a 语义锚：Ask↔Interactive、Auto↔AutoApprove、Deny↔DenyBash。
        assert_eq!(
            ApprovalPolicy::Ask.to_mode(),
            soxbot_core::tools::approval::ApprovalMode::Interactive
        );
        assert_eq!(
            ApprovalPolicy::Auto.to_mode(),
            soxbot_core::tools::approval::ApprovalMode::AutoApprove
        );
        assert_eq!(
            ApprovalPolicy::Deny.to_mode(),
            soxbot_core::tools::approval::ApprovalMode::DenyBash
        );
        assert_eq!(
            ApprovalPolicy::DenyReadonly.to_mode(),
            soxbot_core::tools::approval::ApprovalMode::DenyReadonly
        );
    }
}

/// 交给 [`failure_contract`] 格式化**，不失约（"失败也要交付"）。
#[allow(clippy::too_many_arguments)]
pub fn run_once(
    config: &Config,
    paths: &RuntimePaths,
    workspace: &Path,
    goal: &str,
    policy: ApprovalPolicy,
    cancel: &AtomicBool,
    on_event: &mut dyn FnMut(&RunEvent),
    on_ask: Option<soxbot_core::tools::approval::PromptHook>,
) -> Result<RunOnceOutcome, String> {
    // models.json 与 --init 同源：SOXBOT_HOME（T5 裁定 #8），非 workspace 本地。
    let models = ModelsConfig::load(&paths.root().join("models.json"))
        .map_err(|e| format!("models.json 加载失败：{e}"))?;
    let env = |name: &str| std::env::var(name).ok();
    let sel = models
        .select(&config.default_provider, &config.default_model, &env)
        .map_err(|e| format!("模型选择失败：{e}"))?;
    let transport: Box<dyn ChatTransport> = match sel.api {
        soxbot_core::provider::config::Api::OpenAiCompletions => Box::new(OpenAiCompletions::new()),
        soxbot_core::provider::config::Api::AnthropicMessages => Box::new(AnthropicMessages::new()),
    };
    Ok(run_once_with_selected(
        config,
        workspace,
        goal,
        policy,
        cancel,
        &sel,
        transport.as_ref(),
        on_event,
        on_ask,
    ))
}

/// models.json 路径（`<SOXBOT_HOME>/models.json`——T5 裁定 #8，与 `--init` 同源）。
#[must_use]
pub fn models_path(home_root: &Path) -> std::path::PathBuf {
    home_root.join("models.json")
}

/// 注入入口（测试/mock；生产走 [`run_once`]）：调用方提供 SelectedModel 与
/// transport，workspace 显式传入。
#[allow(clippy::too_many_arguments)]
pub fn run_once_with_selected(
    _config: &Config,
    workspace: &Path,
    goal: &str,
    policy: ApprovalPolicy,
    cancel: &AtomicBool,
    sel: &SelectedModel,
    transport: &dyn ChatTransport,
    on_event: &mut dyn FnMut(&RunEvent),
    on_ask: Option<soxbot_core::tools::approval::PromptHook>,
) -> RunOnceOutcome {
    let sandbox = match PathSandbox::new(workspace) {
        Ok(s) => s,
        Err(e) => return failure_contract(&e.to_string()),
    };
    let registry = Registry::build();
    // 钩子语义（#94）：有 on_ask ⇒ Interactive 模式（TUI y/a/n 桥接；决策 ③：
    // TUI 交互默认 Ask，旗标族仅接 -p 面）；无 ⇒ 四值 policy 决定（#99-T2）。
    let stack = match on_ask {
        Some(hook) => ApprovalStack::new(
            soxbot_core::tools::approval::ApprovalMode::Interactive,
            move |cmd: &str| hook(cmd),
        ),
        None => ApprovalStack::new(policy.to_mode(), |_| {
            soxbot_core::tools::approval::PromptAnswer::Deny
        }),
    };
    let bash_config = BashConfig::default();
    let prefix = base_prompt(); // 先绑定再借用（临时值生命周期）
    let loop_ = AgentLoop::new(
        &prefix,
        sel,
        transport,
        &registry,
        &sandbox,
        stack.gate(),
        &bash_config,
    );
    let report = loop_.run(goal, cancel, on_event);
    let ok = report.outcome == RunOutcome::Succeeded;
    RunOnceOutcome {
        contract: format_contract(&report),
        ok,
    }
}

/// 前置失败的契约输出（裁定 #5：前置失败同样不失约）。
#[must_use]
pub fn failure_contract(reason: &str) -> RunOnceOutcome {
    let report = soxbot_core::agent::RunReport {
        outcome: RunOutcome::Failed(reason.to_string()),
        final_text: String::new(),
        rounds: 0,
        artifacts: Vec::new(),
        tool_calls_executed: 0,
        bash_denials: Vec::new(),
        failure: Some(reason.to_string()),
    };
    RunOnceOutcome {
        contract: format_contract(&report),
        ok: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soxbot_core::provider::client::ChatStream;
    use soxbot_core::provider::config::{Api, ModelDef};
    use std::sync::atomic::AtomicUsize;

    fn config() -> Config {
        Config::from_json_validated(
            r#"{
                "schema_version": 1,
                "defaultProvider": "mock",
                "defaultModel": "m1",
                "defaultThinkingLevel": "off",
                "sessionDir": "~/.soxbot/sessions",
                "approval": { "mode": "ask" },
                "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
                "logging": { "level": "info", "dir": "~/.soxbot/logs" }
            }"#,
        )
        .expect("黄金形状配置")
    }

    /// #99-T2：run_once_with_selected 失败路径——沙箱不可用 ⇒ 失败契约（不失约）。
    #[test]
    fn sandbox_failure_yields_failure_contract() {
        let cfg = config();
        let model = sel();
        let transport = Scripted {
            rounds: vec![],
            served: AtomicUsize::new(0),
        };
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        let out = run_once_with_selected(
            &cfg,
            std::path::Path::new("/nonexistent-ws-99"),
            "目标",
            ApprovalPolicy::Ask,
            &cancel,
            &model,
            &transport,
            &mut on_event,
            None,
        );
        assert!(!out.ok, "沙箱不可用应产出失败契约");
        assert!(out.contract.contains("① 结论"), "失败契约形态：{}", out.contract);
    }

    /// #99-T2/T6：run_once 主体——models 加载/选择/transport 构造/转发全链。
    #[test]
    fn run_once_loads_models_and_forwards() {
        let root = std::env::temp_dir().join(format!("soxbot-n99-runonce-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            r#"{"providers":{"llamacpp":{"api":"openai-completions","baseUrl":"http://127.0.0.1:9","models":{"local":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}"#,
        )
        .expect("写 models.json");
        let paths = RuntimePaths::from_root(&root);
        let cfg = config();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        let r = run_once(
            &cfg,
            &paths,
            std::env::temp_dir().join("soxbot-n99-ws").as_path(),
            "目标",
            ApprovalPolicy::Deny,
            &cancel,
            &mut on_event,
            None,
        );
        // 死端口 ⇒ 循环失败 ⇒ Err（前置失败契约由调用方兜底）。
        assert!(r.is_err(), "死端口应失败：{:?}", r);
        std::fs::remove_dir_all(&root).ok();
    }

    fn sel() -> SelectedModel {
        SelectedModel {
            provider: "mock".into(),
            model: "m1".into(),
            api: Api::OpenAiCompletions,
            base_url: "http://mock".into(),
            api_key: None,
            caps: ModelDef {
                name: None,
                reasoning: false,
                context_window: 100_000,
                max_tokens: 4_096,
                supports_tools: true,
            },
        }
    }

    /// 脚本化 transport（同 T12 测试形状——真实 SSE 解析路径）。
    struct Scripted {
        rounds: Vec<String>,
        served: AtomicUsize,
    }

    impl ChatTransport for Scripted {
        fn stream(
            &self,
            _sel: &SelectedModel,
            _request: &soxbot_core::provider::client::ChatRequest,
            _use_tools: bool,
        ) -> Result<ChatStream, soxbot_core::provider::error::ProviderError> {
            let idx = self
                .served
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let body = self.rounds.get(idx).cloned().ok_or_else(|| {
                soxbot_core::provider::error::ProviderError::Network {
                    url: "script://mock".into(),
                    detail: "脚本轮次耗尽".into(),
                }
            })?;
            Ok(ChatStream::from_sse_text(Api::OpenAiCompletions, &body))
        }
    }

    fn sse_content(t: &str) -> String {
        format!(
            "data: {}\n\n",
            serde_json::json!({"choices": [{"delta": {"content": t}}]})
        )
    }

    fn sse_done(reason: &str) -> String {
        format!(
            "data: {}\ndata: [DONE]\n\n",
            serde_json::json!({"choices": [{"delta": {}, "finish_reason": reason}]})
        )
    }

    /// TC-AC8-1（经组合层）：成功 Run ⇒ ok=true + 契约 3 项齐全。
    #[test]
    fn tc_ac8_1_run_once_success_contract() {
        let cfg = config();
        let model = sel();
        let transport = Scripted {
            rounds: vec![format!(
                "{}{}",
                sse_content("已修复登录 bug"),
                sse_done("stop")
            )],
            served: AtomicUsize::new(0),
        };
        let ws = tempfile::tempdir().expect("tmpdir");
        let cancel = AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        let out = run_once_with_selected(
            &cfg,
            ws.path(),
            "修复登录 bug",
            ApprovalPolicy::Deny,
            &cancel,
            &model,
            &transport,
            &mut on_event,
            None,
        );
        assert!(out.ok);
        assert!(out.contract.contains("① 结论：已修复登录 bug"), "{out:?}");
        assert!(out.contract.contains("② 产物：（无产物）"));
        assert!(out.contract.contains("③ 未完成/风险：（无）"));
    }

    /// TC-AC8-2（经组合层）：失败 Run ⇒ ok=false + 契约完整（失败也要交付）。
    #[test]
    fn tc_ac8_2_run_once_failure_contract() {
        let cfg = config();
        let model = sel();
        // 脚本耗尽 ⇒ 第 1 轮后 provider 错误 ⇒ Failed
        let transport = Scripted {
            rounds: vec![],
            served: AtomicUsize::new(0),
        };
        let ws = tempfile::tempdir().expect("tmpdir");
        let cancel = AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        let out = run_once_with_selected(
            &cfg,
            ws.path(),
            "必然失败",
            ApprovalPolicy::Deny,
            &cancel,
            &model,
            &transport,
            &mut on_event,
            None,
        );
        assert!(!out.ok);
        assert!(out.contract.contains("① 结论：Run 失败："), "{out:?}");
        assert!(out.contract.contains("② 产物：（无产物）"));
        assert!(
            out.contract.contains("③ 未完成/风险：失败原因："),
            "{out:?}"
        );
    }

    /// 前置失败契约：env key 缺失等 ⇒ 失败契约（不触网、不失约）。
    #[test]
    fn preflight_failure_contract() {
        let out = failure_contract("模型选择失败：$SOXBOT_API_KEY 未设置");
        assert!(!out.ok);
        assert!(out.contract.contains("① 结论：Run 失败："));
        assert!(out.contract.contains("SOXBOT_API_KEY"));
    }

    /// 取消经组合层：Cancelled ⇒ ok=false + 取消说明。
    #[test]
    fn cancelled_via_composition() {
        let cfg = config();
        let model = sel();
        let transport = Scripted {
            rounds: vec![format!("{}{}", sse_content("部分"), sse_done("stop"))],
            served: AtomicUsize::new(0),
        };
        let ws = tempfile::tempdir().expect("tmpdir");
        let cancel = AtomicBool::new(true); // 预先置位
        let mut on_event = |_: &RunEvent| {};
        let out = run_once_with_selected(
            &cfg,
            ws.path(),
            "任务",
            ApprovalPolicy::Deny,
            &cancel,
            &model,
            &transport,
            &mut on_event,
            None,
        );
        assert!(!out.ok);
        assert!(out.contract.contains("Run 已取消"), "{out:?}");
        assert!(out.contract.contains("② 产物：（无产物）"));
    }

    /// models_path：SOXBOT_HOME/models.json（T5 裁定 #8，与 --init 同源）。
    #[test]
    fn models_path_layout() {
        assert_eq!(models_path(Path::new("/h")), Path::new("/h/models.json"));
    }
}
