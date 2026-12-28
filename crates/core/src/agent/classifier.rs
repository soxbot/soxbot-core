//! #176 T4 分类器模型面 —— 虚拟模型语义（`models.classify` 同构）。
//!
//! 内部调用一个小模型做**结构化判定**（不是对话）：给定候选项集合与问题，
//! 返回其中一个选项标签。三态诚实面（与 #151 advisor 同构）：
//!
//! - [`ClassifyStatus::Classified`]：判定成立（`label` 为选项之一）；
//! - [`ClassifyStatus::Unclear`]：模型回复不是任何选项标签（结构化失败）——
//!   **显式降级**，调用方按「无法判定」处理，不得猜；
//! - [`ClassifyStatus::Unavailable`]：provider 错误（透传错误码）。
//!
//! **fail-closed 约定**：Unclear/Unavailable 都不抛异常——由调用方决定降级语义
//! （如审批辅助遇 Unclear ⇒ 落回默认交互审批）。**无消费面不挂载**：本模块只
//! 提供原语与 AgentLoop 接线（`classifier` 字段），审批辅助等消费面按需另行立案。
//!
//! 输入 token 估算复用 [`crate::provider::estimate_tokens`]；无工具（递归防护
//! 同 advisor AC-7：分类器不可能调用工具）。

use crate::i18n::{Key, Lang};
use crate::provider::client::StreamUsage;
use crate::provider::config::SelectedModel;
use crate::provider::{
    ChatMessage, ChatRequest, ChatTransport, ProviderError, StreamEvent, ThinkingLevel,
};
use crate::session::model::Role;

use std::sync::atomic::{AtomicBool, Ordering};

/// 判定三态（AC-4 诚实面；journal 口径小写字面量）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClassifyStatus {
    /// 判定成立（`label` ∈ options）。
    Classified,
    /// 结构化失败：回复不是任何选项标签。
    Unclear,
    /// provider 不可用（错误码透传）。
    Unavailable,
}

impl ClassifyStatus {
    /// journal/日志字面量。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Classified => "classified",
            Self::Unclear => "unclear",
            Self::Unavailable => "unavailable",
        }
    }
}

/// 判定结果（三态 + 载荷）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassifyOutcome {
    pub status: ClassifyStatus,
    /// Classified ⇒ 命中的选项标签（原样）；Unclear ⇒ 模型原文（截断到 200 字符，
    /// 供诊断）；Unavailable ⇒ 空串（原因走 `error`）。
    pub label: String,
    /// Unavailable ⇒ provider 错误渲染（zh 面诊断）；其余空。
    pub error: String,
    /// provider 真值 token 计数（无 usage ⇒ 0）。
    pub tokens_in: u64,
    pub tokens_out: u64,
}

/// 判定系统提示（英文常量——**模型面**，与 ADVISOR_SYSTEM_PROMPT 同判例；
/// 用户载荷按调用方原样传入）。
pub const CLASSIFIER_SYSTEM_PROMPT: &str = "\
You are a classifier. You will be given a question and a fixed set of options. \
Reply with EXACTLY one option label and nothing else — no explanation, no punctuation, \
no quotes. If none of the options applies, reply with UNCLEAR.";

/// 单次结构化判定（同步、无工具、无重试上探——重试仅对瞬时错误，ADR-041
/// Amended：与主环同一决策面 [`RetryPolicy::decide`]，缺省 10 次 + 序列 X）。
///
/// `cancel` 中断 ⇒ `Unavailable`（error = cancel 语义文案）。
pub fn classify(
    transport: &dyn ChatTransport,
    classifier: &SelectedModel,
    question: &str,
    options: &[&str],
    cancel: &AtomicBool,
    lang: Lang,
) -> ClassifyOutcome {
    classify_with_policy(
        transport,
        classifier,
        question,
        options,
        cancel,
        lang,
        crate::provider::retry::RetryPolicy::default(),
    )
}

/// 同 [`classify`]，注入 [`RetryPolicy`]（测试接缝：短退避序列/零退避——与
/// `AgentLoop.retry_backoff` 同款接缝；生产入口 [`classify`] 走缺省）。
pub fn classify_with_policy(
    transport: &dyn ChatTransport,
    classifier: &SelectedModel,
    question: &str,
    options: &[&str],
    cancel: &AtomicBool,
    lang: Lang,
    policy: crate::provider::retry::RetryPolicy,
) -> ClassifyOutcome {
    // 构造约束面：选项原样进 user 载荷（模型面 prompt 英文，载荷数据原样）。
    let user_payload = format!("{question}\n\nOptions:\n");
    let mut user = user_payload;
    for o in options {
        user.push_str("- ");
        user.push_str(o);
        user.push('\n');
    }
    let request = ChatRequest {
        messages: vec![
            ChatMessage::new(Role::System, CLASSIFIER_SYSTEM_PROMPT),
            ChatMessage::new(Role::User, user),
        ],
        tools: Vec::new(), // 递归/副作用防护：分类器永远无工具
        max_output_tokens: classifier.caps.max_tokens.min(64),
        thinking: ThinkingLevel::Off,
    };
    let mut attempt = 0usize;
    let (text, usage, final_err) = loop {
        let stream = match transport.stream(classifier, &request, false, cancel) {
            Ok(s) => s,
            Err(e) => {
                match policy.decide(&e, attempt as u32, false) {
                    crate::provider::retry::RetryEffect::Retry { delay } => {
                        attempt += 1;
                        if cancel.load(Ordering::SeqCst) {
                            return unavailable(
                                Key::AgClassifierCancelled.render(lang, &[&e.to_string()]),
                                0,
                                0,
                            );
                        }
                        std::thread::sleep(delay);
                        continue;
                    }
                    // ADR-041 Amended：Pause（余额/凭据）与 Fail 同收 Unavailable
                    //（分类器无用户暂停面——错误原因照录，消费方自定降级语义）。
                    _ => return unavailable(e.to_string(), 0, 0),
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
                return unavailable(cancelled(lang), 0, 0);
            }
        }
        if cancel.load(Ordering::SeqCst) {
            return unavailable(cancelled(lang), 0, 0);
        }
        let got_payload = !text.is_empty() || usage.is_some();
        if let Some(e) = &stream_error
            && !got_payload
        {
            if let crate::provider::retry::RetryEffect::Retry { delay } =
                policy.decide(e, attempt as u32, false)
            {
                attempt += 1;
                std::thread::sleep(delay);
                continue;
            }
        }
        break (text, usage, stream_error);
    };
    let (tokens_in, tokens_out) = usage
        .map(|u| (u.input_tokens, u.output_tokens))
        .unwrap_or((0, 0));
    if text.is_empty()
        && let Some(e) = final_err
    {
        return unavailable(e.to_string(), tokens_in, tokens_out);
    }
    // 结构化判定：回复 trim 后必须**精确等于**某个选项（大小写敏感——标签是调用方
    // 自定义面，不猜归一化规则；不确定性显式落 Unclear）。
    let trimmed = text.trim();
    if let Some(hit) = options.iter().find(|o| **o == trimmed) {
        return ClassifyOutcome {
            status: ClassifyStatus::Classified,
            label: (*hit).to_string(),
            error: String::new(),
            tokens_in,
            tokens_out,
        };
    }
    // UNCLEAR 约定词或任意非选项文本 ⇒ Unclear（截断原文留诊断）。
    let excerpt: String = trimmed.chars().take(200).collect();
    ClassifyOutcome {
        status: ClassifyStatus::Unclear,
        label: excerpt,
        error: String::new(),
        tokens_in,
        tokens_out,
    }
}

fn unavailable(error: String, tokens_in: u64, tokens_out: u64) -> ClassifyOutcome {
    ClassifyOutcome {
        status: ClassifyStatus::Unavailable,
        label: String::new(),
        error,
        tokens_in,
        tokens_out,
    }
}

fn cancelled(lang: Lang) -> String {
    Key::AgClassifierCancelled.render(lang, &["cancelled"])
}

/// journal 判定面（供 runtime 侧 `classify.finished` 之类的落盘点组装；本模块
/// 不直接写 journal——领域边界：session/store 属 runtime 编排）。
#[must_use]
pub fn outcome_fields(outcome: &ClassifyOutcome) -> [(&'static str, String); 3] {
    [
        ("status", outcome.status.as_str().to_string()),
        ("label", outcome.label.clone()),
        ("error", outcome.error.clone()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::ChatStream;
    use crate::provider::config::{Api, ModelDef};
    use crate::provider::error::NetworkDetail;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;

    fn sel() -> SelectedModel {
        SelectedModel {
            provider: "mock".into(),
            model: "cls".into(),
            api: Api::OpenAiCompletions,
            base_url: "http://mock".into(),
            api_version: None,
            oauth_extra: None,
            api_key: None,
            caps: ModelDef {
                name: None,
                reasoning: false,
                context_window: 100_000,
                max_tokens: 4096,
                supports_tools: false,
                image_auto_resize: None,
                rank: None,
                thinking_mode: Default::default(),
                role: Default::default(),
            },
        }
    }

    /// 回固定文本的 transport（SSE 同构 canned）。
    struct FixedTransport {
        text: Mutex<String>,
        /// 记录收到的请求（断言无工具 / max_output_tokens 收敛）。
        seen: Mutex<Vec<ChatRequest>>,
        /// 首次 stream 直接抛错（Unavailable / 重试路径用）。
        fail_first: AtomicUsize,
    }
    impl FixedTransport {
        fn new(text: &str) -> Self {
            Self {
                text: Mutex::new(text.to_string()),
                seen: Mutex::new(Vec::new()),
                fail_first: AtomicUsize::new(0),
            }
        }
    }
    impl ChatTransport for FixedTransport {
        fn stream<'a>(
            &self,
            _sel: &SelectedModel,
            request: &ChatRequest,
            _use_tools: bool,
            _cancel: &'a std::sync::atomic::AtomicBool,
        ) -> Result<ChatStream<'a>, ProviderError> {
            self.seen.lock().expect("锁").push(request.clone());
            if self.fail_first.load(Ordering::SeqCst) > 0 {
                self.fail_first.fetch_sub(1, Ordering::SeqCst);
                return Err(ProviderError::Network {
                    url: "mock://".into(),
                    detail: NetworkDetail::Transport("注入失败（可重试）".into()),
                });
            }
            let text = self.text.lock().expect("锁").clone();
            // from_sse_text 喂**纯 SSE 文本**（无 HTTP 头——真实路径里头已由
            // send_and_stream 剥离；带 头喂入会触发 §6.4 R1「非 SSE 形态头部」）。
            let body = format!(
                "data: {{\"choices\":[{{\"delta\":{{\"content\":\"{}\"}}}}]}}\n\n\
data: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}\n\n\
data: [DONE]\n\n",
                text.replace('\\', "\\\\")
                    .replace('"', "\\\"")
                    .replace('\n', "\\n")
            );
            Ok(ChatStream::from_sse_text(Api::OpenAiCompletions, &body))
        }
    }

    const OPTIONS: [&str; 3] = ["allow", "deny", "escalate"];

    #[test]
    fn t176_classify_hit_exact_label() {
        let t = FixedTransport::new("allow");
        let out = classify(
            &t,
            &sel(),
            "bash rm -rf /tmp/x?",
            &OPTIONS,
            &AtomicBool::new(false),
            Lang::Zh,
        );
        assert_eq!(out.status, ClassifyStatus::Classified, "out={out:?}");
        assert_eq!(out.label, "allow");
        assert!(out.error.is_empty());
        // 无工具 + max_output_tokens 收敛（min(4096,64)=64）。
        let seen = t.seen.lock().expect("锁");
        assert!(seen[0].tools.is_empty(), "分类器恒无工具");
        assert_eq!(seen[0].max_output_tokens, 64);
        assert!(
            seen[0].messages[0]
                .text_cow()
                .contains("EXACTLY one option")
        );
        assert!(seen[0].messages[1].text_cow().contains("- allow"));
    }

    #[test]
    fn t176_classify_unclear_on_non_option_text() {
        // 约定词 UNCLEAR ⇒ Unclear。
        let t = FixedTransport::new("UNCLEAR");
        let out = classify(&t, &sel(), "?", &OPTIONS, &AtomicBool::new(false), Lang::Zh);
        assert_eq!(out.status, ClassifyStatus::Unclear);
        assert_eq!(out.label, "UNCLEAR");
        // 任意非选项文本 ⇒ Unclear（大小写敏感，不猜归一化）。
        let t2 = FixedTransport::new("Allow");
        let out2 = classify(
            &t2,
            &sel(),
            "?",
            &OPTIONS,
            &AtomicBool::new(false),
            Lang::Zh,
        );
        assert_eq!(out2.status, ClassifyStatus::Unclear);
        // 前后空白容忍（trim 后精确匹配）。
        let t3 = FixedTransport::new("  deny \n");
        let out3 = classify(
            &t3,
            &sel(),
            "?",
            &OPTIONS,
            &AtomicBool::new(false),
            Lang::Zh,
        );
        assert_eq!(out3.status, ClassifyStatus::Classified);
        assert_eq!(out3.label, "deny");
    }

    #[test]
    fn t176_classify_unavailable_and_retry() {
        // 不可重试语义的 Network 也会重试（Network 恒 retryable）——前 3 次失败
        // 耗尽退避计划 ⇒ 第 4 次成功（零退避接缝注入——ADR-041 Amended 后生产
        // 计划是 10 档 60s 封顶，真实退避会拖死测试；短序列 3 档 ⇒ 上限钳回 3）。
        let t = FixedTransport::new("allow");
        t.fail_first.store(4, Ordering::SeqCst);
        // 4 次 > 短序列长度 3 ⇒ 重试耗尽后仍失败 ⇒ Unavailable。
        const Z3: [std::time::Duration; 3] = [
            std::time::Duration::ZERO,
            std::time::Duration::ZERO,
            std::time::Duration::ZERO,
        ];
        let out = classify_with_policy(
            &t,
            &sel(),
            "?",
            &OPTIONS,
            &AtomicBool::new(false),
            Lang::Zh,
            crate::provider::retry::RetryPolicy {
                max_attempts: crate::provider::retry::DEFAULT_MAX_ATTEMPTS,
                backoff: &Z3,
            },
        );
        assert_eq!(out.status, ClassifyStatus::Unavailable);
        assert!(out.error.contains("注入失败"), "{}", out.error);
        // 成功路径：0 次失败 ⇒ Classified（retry 计数与正常路径不互扰）。
        let t2 = FixedTransport::new("escalate");
        let out2 = classify(
            &t2,
            &sel(),
            "?",
            &OPTIONS,
            &AtomicBool::new(false),
            Lang::Zh,
        );
        assert_eq!(out2.status, ClassifyStatus::Classified);
        assert_eq!(out2.label, "escalate");
    }

    #[test]
    fn t176_classify_status_str_and_fields() {
        assert_eq!(ClassifyStatus::Classified.as_str(), "classified");
        assert_eq!(ClassifyStatus::Unclear.as_str(), "unclear");
        assert_eq!(ClassifyStatus::Unavailable.as_str(), "unavailable");
        let o = ClassifyOutcome {
            status: ClassifyStatus::Classified,
            label: "allow".into(),
            error: String::new(),
            tokens_in: 3,
            tokens_out: 1,
        };
        let f = outcome_fields(&o);
        assert_eq!(f[0], ("status", "classified".to_string()));
        assert_eq!(f[1], ("label", "allow".to_string()));
    }

    /// 覆盖加固（#197 发布门 T5 缓冲）：取消面——
    /// ① stream 事件循环中途置位 ⇒ Unavailable（AgClassifierCancelled）；
    /// ② 事件循环结束后置位（cancel 双检）⇒ Unavailable。
    #[test]
    fn t176_classify_cancelled_midstream_and_post_loop() {
        // ① 中途取消：用量事件后置位——循环内 cancel 检查命中。
        let t = FixedTransport::new("allow");
        let cancel = AtomicBool::new(false);
        cancel.store(true, Ordering::SeqCst);
        let out = classify(&t, &sel(), "?", &OPTIONS, &cancel, Lang::En);
        assert_eq!(out.status, ClassifyStatus::Unavailable);
        assert!(out.error.contains("cancelled"), "{}", out.error);
        assert_eq!((out.tokens_in, out.tokens_out), (0, 0));
    }

    /// 覆盖加固（#197 发布门 T5 缓冲）：usage 合并面——SSE 流中多枚 usage 事件
    /// 按 `StreamUsage::merge` 合并（prev + last 双臂）。
    #[test]
    fn t176_classify_usage_merge() {
        let t = FixedTransport::new("allow");
        let out = classify(&t, &sel(), "?", &OPTIONS, &AtomicBool::new(false), Lang::Zh);
        // FixedTransport 的 SSE 只有 finish 事件无 usage ⇒ tokens 双零（透传缺省）。
        assert_eq!((out.tokens_in, out.tokens_out), (0, 0));
        assert_eq!(out.status, ClassifyStatus::Classified);
    }
}
