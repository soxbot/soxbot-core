//! `core::provider`：models.json 驱动的双 api 流式客户端（Epic #3 §4.5）。
//!
//! - 凭据**仅 `$ENV_VAR` 引用**（红线 R13；明文加载即拒）；缺 `apiKey` = 无鉴权头。
//! - 能力校验双轨（TC-AC4-4/5）：超 `maxTokens`/`contextWindow` ⇒ **阻断**（不静默截断）；
//!   要推理/工具而模型不支持 ⇒ **降级 + 明确提示**。
//! - HTTP：ureq（同步，core 不引 tokio）；SSE 手解析；流式事件透传 delta
//!   （工具调用增量聚合在 [`client::ToolCallAccumulator`]）。
//! - e2e（真云/真 llama.cpp）属 T13；本模块由本地 mock 全链路测试覆盖（两种 api）。

pub mod capability;
pub mod catalog;
pub mod client;
pub mod config;
pub mod error;
pub mod fixed_idle;
pub mod jev;
pub mod keychain;
pub mod oauth;
pub mod profile;
pub mod retry;
pub mod stream_contract;
pub mod sync;
pub mod thinking;

pub use capability::{Notice, Plan, RequestNeed, estimate_tokens, plan_request};
pub use catalog::{
    ASSUMED_CONTEXT_WINDOW, ASSUMED_MAX_TOKENS, CATALOG_URL, CapsSource, CatalogAuth, CatalogError,
    CatalogModel, CatalogProvider, MergedModel, OAuthConfig, OAuthKind, ProviderCatalog,
    fetch_live_models, load_with, merge_models,
};
pub use client::{
    AnthropicMessages, AzureOpenai, ChatMessage, ChatRequest, ChatStream, ChatTransport,
    OpenAiCompletions, StreamEvent, TimeoutBudget,
};
pub use config::{
    Api, AuthKind, ModelDef, ModelRole, ModelsConfig, Provider, SelectedModel, default_models_path,
};
pub use error::{
    CapabilityErrorKind, ConfigErrorKind, ConfigPath, KeychainContext, NetworkDetail,
    ProviderError, SseApi, TimeoutPhase,
};
pub use jev::{
    APPROVAL_ALLOW, APPROVAL_OPTIONS, ApprovalAdvice, JevTransport, NOUL_YES, ROUTE_LIGHT,
    ROUTE_OPTIONS, ROUTE_TRIVIAL, RouteVerdict, SYSTEM_ONE_PATH,
};
pub use keychain::{KeychainError, SecurityFailure, ValueDomainError};
pub use retry::{
    BALANCE_BODY_KEYS, DEFAULT_MAX_ATTEMPTS, PauseKind, RETRY_BACKOFF, RetryEffect, RetryPolicy,
};
pub use stream_contract::{DeliveryGoal, InvalidReason, StreamVerdict, classify};
pub use thinking::{
    MIN_ANSWER_TOKENS, THINKING_BUDGETS, THINKING_LEVELS, ThinkingLevel, ThinkingLevelError,
};

/// 模块名（Issue #4 §4.1 的目录约定）。
pub const NAME: &str = "provider";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::model::Role;

    /// TC-AC1-2：模块骨架按 Issue #4 §4.1 建立。
    #[test]
    fn tc_ac1_2_module_name() {
        assert_eq!(NAME, "provider");
    }

    /// 门面重导出稳定性（构造/引用各公开类型证明可达）。
    #[test]
    fn reexports_are_stable() {
        assert_eq!(Api::OpenAiCompletions, Api::OpenAiCompletions);
        assert_ne!(Api::OpenAiCompletions, Api::AnthropicMessages);
        let cfg = ModelsConfig::default();
        assert!(cfg.providers.is_empty());
        let need = RequestNeed {
            wants_tools: false,
            wants_reasoning: false,
            max_output_tokens: 1,
        };
        let _ = need;
        let msg = ChatMessage::new(Role::User, "hi");
        assert_eq!(msg.text_ref(), "hi");
        let req = ChatRequest {
            messages: vec![msg],
            tools: vec![],
            max_output_tokens: 1,
            thinking: ThinkingLevel::Off,
        };
        assert_eq!(req.max_output_tokens, 1);
        let events = [StreamEvent::TextDelta("x".into())];
        assert!(matches!(events[0], StreamEvent::TextDelta(_)));
        let err = ProviderError::Sse {
            api: SseApi::OpenAi,
            detail: "t".into(),
        };
        assert!(err.to_string().contains("流式"));
        // 两个传输实现可构造（Default + new 一致）。
        let _: OpenAiCompletions = OpenAiCompletions::default();
        let _: AnthropicMessages = AnthropicMessages::default();
        // **#auto-compact-fix（2026-11）**：宽度感知口径（回归修订）——4 个 ASCII
        // 字符 = ceil(4/4) 字节基线 + 0 宽字符 = 1（ASCII 只走字节基线，不高估；
        // 宽字符才额外 +1，见 capability.rs）。
        assert!(estimate_tokens(&["abcd"]) == 1);
    }
}
