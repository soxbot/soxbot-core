//! 约束库离线复核（dream）—— S1 复核内核。
//!
//! 依据（见 `docs/tasks/plan-memory-dream.md`）：`distill()` 是机械抽取，**源无结构
//! 即丢弃不猜**，但机械抽取无法判断「抽出来的这句是否真是指令」——现场证据是
//! `~/.soxbot/constraints.json` 里有两条文本均为 `Run 已取消（已产出部分保留）`
//! 的约束（取消文案被当成了教训）。本模块补的是**离线复核回路**：
//!
//! 读约束库 → 逐条带其来源会话 transcript → 由模型给出「保留 / 改写 / 淘汰」三态
//! 建议 → 校验后返回给调用方（S2 才落盘，本模块不碰存储）。
//!
//! 纪律（与 `classifier` 同判例）：
//! - **无工具**（`tools: []`，递归/副作用防护）；
//! - **fail-closed**：模型不可用 / 输出不可解析 / 缺条目 / 越界改写 ⇒ `Err` 语义
//!   （`DreamOutcome::Unavailable` / `Malformed`），**绝不猜**、绝不默认淘汰；
//! - **改写受既有 [`CONSTRAINT_MAX`] 约束**：超限视为不可解析（不截断——截断后的
//!   约束是模型没说过的话）；
//! - 重试 2 次（共 3 次尝试），仍失败 ⇒ Unavailable。

use std::sync::atomic::{AtomicBool, Ordering};

use crate::agent::learning_edge::CONSTRAINT_MAX;
use crate::provider::client::StreamUsage;
use crate::provider::config::SelectedModel;
use crate::provider::retry::{RetryEffect, RetryPolicy};
use crate::provider::{
    ChatMessage, ChatRequest, ChatTransport, ProviderError, StreamEvent, ThinkingLevel,
};
use crate::session::model::Role;

/// 单次复核的条目上限（超出截断并明示——D12）。
pub const DREAM_MAX_ITEMS: usize = 16;

/// 瞬时失败重试次数（共 `1 + DREAM_MAX_RETRIES` 次尝试——D12）。
pub const DREAM_MAX_RETRIES: u32 = 2;

/// 每条约束送模型时的 transcript 摘录上限（字符）。
pub const TRANSCRIPT_EXCERPT_MAX: usize = 2000;

/// 复核输出上限（token）——一份 JSON 数组，按条目数留足余量。
const DREAM_MAX_OUTPUT_TOKENS: u64 = 2048;

/// 复核系统提示（**模型面**英文常量——与 `CLASSIFIER_SYSTEM_PROMPT` 同判例）。
pub const DREAM_SYSTEM_PROMPT: &str = "\
You are reviewing a store of learned constraints. Each constraint was distilled \
mechanically from a past run and may be wrong: it may be a meaningless fragment, a \
fixed error message captured as if it were advice, a duplicate of another constraint, \
or advice that the source transcript does not support.

For EACH item you are given its id, the tool it applies to, its current text, and an \
excerpt of the source transcript. Decide ONE of three actions:

- `keep` — the text is a valid, actionable instruction still supported by the source.
- `rewrite` — the intent is right but the wording is unusable; supply a better text.
- `drop` — the text is not an actionable instruction, or the source contradicts it.

Rules for a rewrite: ONE sentence, at most 200 characters, no newline, and only say \
what the source transcript supports. Do not invent rules the transcript does not show.

Reply with a JSON array and nothing else — no prose, no code fence. Every item must \
appear exactly once, in the same order:

[{\"id\":\"<id>\",\"action\":\"keep|rewrite|drop\",\"text\":\"<only for rewrite>\",\"reason\":\"<short>\"}]";

/// 三态动作（journal/报告稳定串）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DreamAction {
    /// 保留（文本有效，来源支持）。
    Keep,
    /// 改写（意图对、措辞不可用；须给新文本）。
    Rewrite,
    /// 淘汰（不是可行动指令，或来源否证）。
    Drop,
}

impl DreamAction {
    /// 稳定字面量（报告与 journal 用）。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Keep => "keep",
            Self::Rewrite => "rewrite",
            Self::Drop => "drop",
        }
    }

    /// 解析模型词面（**精确匹配**，不猜归一化——与 classifier 同判例）。
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "keep" => Some(Self::Keep),
            "rewrite" => Some(Self::Rewrite),
            "drop" => Some(Self::Drop),
            _ => None,
        }
    }
}

/// 送模型的单条输入（S2 负责组装：反查 transcript、截摘录）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DreamInput {
    /// 约束 id。
    pub id: String,
    /// 约束适用工具（`pattern.tool`；空 = 任意）。
    pub tool: String,
    /// 约束当前文本。
    pub text: String,
    /// 源五元组引用原文（`source_verdict`）。
    pub source_verdict: String,
    /// 来源会话 transcript 摘录（空 = 无来源可引，S2 不送这类条目）。
    pub transcript: String,
}

/// 单条复核结论（已校验：rewrite 必有合规文本）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DreamVerdict {
    /// 约束 id（与输入一一对应）。
    pub id: String,
    /// 三态动作。
    pub action: DreamAction,
    /// 改写文本（仅 `Rewrite` 有值；≤ [`CONSTRAINT_MAX`] 字符、单行）。
    pub text: Option<String>,
    /// 模型给的理由（诊断/报告用；不落 journal——D14）。
    pub reason: String,
}

/// 复核结果（三态诚实面）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DreamOutcome {
    /// 复核成立（条目与输入一一对应）。
    Reviewed(Vec<DreamVerdict>),
    /// provider 不可用（重试耗尽 / 取消）——调用方按 fail-closed 处理。
    Unavailable(String),
    /// 模型输出不可解析/不合规（缺条目、动作非法、改写越界）——fail-closed。
    Malformed(String),
}

/// 复核一次（生产入口：缺省重试计划）。
///
/// `items` 为空 ⇒ `Reviewed(vec![])`（不调模型）。
pub fn review(
    transport: &dyn ChatTransport,
    sel: &SelectedModel,
    items: &[DreamInput],
    cancel: &AtomicBool,
) -> DreamOutcome {
    review_with_policy(transport, sel, items, cancel, RetryPolicy::default())
}

/// 同 [`review`]，注入 [`RetryPolicy`]（测试接缝：零退避——与 `classify_with_policy`
/// 同款；生产入口走缺省）。
///
/// 重试次数受 [`DREAM_MAX_RETRIES`] 钳制（D12：共 3 次尝试），**不**沿用分类器的
/// 10 次预算——复核是批量调用，与其在失败上空转 5 分钟，不如 fail-closed 报错。
pub fn review_with_policy(
    transport: &dyn ChatTransport,
    sel: &SelectedModel,
    items: &[DreamInput],
    cancel: &AtomicBool,
    policy: RetryPolicy,
) -> DreamOutcome {
    if items.is_empty() {
        return DreamOutcome::Reviewed(Vec::new());
    }
    let request = build_request(sel, items);
    let mut attempt = 0u32;
    loop {
        if cancel.load(Ordering::SeqCst) {
            return DreamOutcome::Unavailable("dream review cancelled".to_string());
        }
        match stream_text(transport, sel, &request, cancel) {
            Ok(text) => {
                let ids: Vec<String> = items.iter().map(|i| i.id.clone()).collect();
                return match parse_verdicts(&text, &ids) {
                    Ok(v) => DreamOutcome::Reviewed(v),
                    Err(e) => DreamOutcome::Malformed(e),
                };
            }
            Err(err) => {
                if cancel.load(Ordering::SeqCst) {
                    return DreamOutcome::Unavailable("dream review cancelled".to_string());
                }
                match policy.decide(&err, attempt, false) {
                    RetryEffect::Retry { delay } if attempt < DREAM_MAX_RETRIES => {
                        attempt += 1;
                        std::thread::sleep(delay);
                        continue;
                    }
                    _ => return DreamOutcome::Unavailable(err.to_string()),
                }
            }
        }
    }
}

/// 组装请求（单次批量调用——D6）。
fn build_request(sel: &SelectedModel, items: &[DreamInput]) -> ChatRequest {
    let payload = build_payload(items);
    ChatRequest {
        messages: vec![
            ChatMessage::new(Role::System, DREAM_SYSTEM_PROMPT),
            ChatMessage::new(Role::User, payload),
        ],
        tools: Vec::new(), // 递归/副作用防护：复核恒无工具
        max_output_tokens: sel.caps.max_tokens.min(DREAM_MAX_OUTPUT_TOKENS),
        thinking: ThinkingLevel::Off,
    }
}

/// 用户载荷：逐条列出 id / tool / 当前文本 / 源五元组 / transcript 摘录。
///
/// **摘录超 [`TRANSCRIPT_EXCERPT_MAX`] 字符即截断并标注**——不改写、不摘要
/// （摘要会引入模型未见的事实）。
#[must_use]
pub fn build_payload(items: &[DreamInput]) -> String {
    let mut out = String::from("Items to review:\n");
    for (i, it) in items.iter().enumerate() {
        out.push_str(&format!("\n--- item {} ---\n", i + 1));
        out.push_str(&format!("id: {}\n", it.id));
        out.push_str(&format!("tool: {}\n", it.tool));
        out.push_str(&format!("text: {}\n", it.text));
        out.push_str(&format!("source: {}\n", it.source_verdict));
        out.push_str("transcript excerpt:\n");
        out.push_str(&excerpt(&it.transcript));
        out.push('\n');
    }
    out
}

fn excerpt(s: &str) -> String {
    if s.chars().count() <= TRANSCRIPT_EXCERPT_MAX {
        return s.to_string();
    }
    let cut: String = s.chars().take(TRANSCRIPT_EXCERPT_MAX).collect();
    format!("{cut}\n[excerpt truncated]")
}

/// 流式收文本；任何 provider 错误原文返回（供重试判定）。
fn stream_text(
    transport: &dyn ChatTransport,
    sel: &SelectedModel,
    request: &ChatRequest,
    cancel: &AtomicBool,
) -> Result<String, ProviderError> {
    let stream = transport.stream(sel, request, false)?;
    let mut text = String::new();
    let mut usage: Option<StreamUsage> = None;
    for ev in stream {
        if cancel.load(Ordering::SeqCst) {
            return Err(ProviderError::Network {
                url: "dream://".into(),
                detail: crate::provider::error::NetworkDetail::Transport("cancelled".into()),
            });
        }
        match ev {
            Ok(StreamEvent::TextDelta(t)) => text.push_str(&t),
            Ok(StreamEvent::Usage(u)) => {
                usage = Some(match usage.take() {
                    Some(prev) => prev.merge(u),
                    None => u,
                });
            }
            Ok(_) => {}
            Err(e) => return Err(e),
        }
    }
    let _ = usage;
    Ok(text)
}

/// 解析并校验模型输出（[`DreamOutcome`] 的 `Malformed` 面全在这里）。
///
/// 判据（任一不满足 ⇒ `Err`，**不猜、不修**）：
/// 1. 输出必须是 JSON 数组（容忍 ``` 围栏包裹——模型习惯，不是语义猜测）；
/// 2. 每个输入的 id 恰好出现一次（缺条目 / 多余 id / 重复 id ⇒ Err）；
/// 3. `action` ∈ {keep, rewrite, drop}；
/// 4. `rewrite` ⇒ `text` 非空、**单行**、≤ [`CONSTRAINT_MAX`] 字符；其它动作不收 text。
///
/// # Errors
/// 返回人类可读的拒绝原因（调用方按 fail-closed 处理）。
pub fn parse_verdicts(raw: &str, ids: &[String]) -> Result<Vec<DreamVerdict>, String> {
    let body = strip_fence(raw.trim());
    if body.is_empty() {
        return Err("model returned no content".to_string());
    }
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("output is not valid JSON: {e}"))?;
    let arr = value
        .as_array()
        .ok_or_else(|| "output is not a JSON array".to_string())?;
    let mut out: Vec<DreamVerdict> = Vec::with_capacity(arr.len());
    for (i, entry) in arr.iter().enumerate() {
        let obj = entry
            .as_object()
            .ok_or_else(|| format!("entry {i} is not an object"))?;
        let id = obj
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("entry {i} has no string id"))?
            .trim()
            .to_string();
        let action_raw = obj
            .get("action")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("entry {i} ({id}) has no string action"))?;
        let action = DreamAction::parse(action_raw)
            .ok_or_else(|| format!("entry {i} ({id}) has unknown action {action_raw:?}"))?;
        let reason = obj
            .get("reason")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let text = match action {
            DreamAction::Rewrite => {
                let t = obj
                    .get("text")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| format!("entry {i} ({id}) rewrites without text"))?
                    .trim()
                    .to_string();
                validate_rewrite_text(&t)
                    .map_err(|e| format!("entry {i} ({id}) rewrite rejected: {e}"))?;
                Some(t)
            }
            _ => None,
        };
        if out.iter().any(|v: &DreamVerdict| v.id == id) {
            return Err(format!("id {id} appears more than once"));
        }
        out.push(DreamVerdict {
            id,
            action,
            text,
            reason,
        });
    }
    for id in ids {
        if !out.iter().any(|v| &v.id == id) {
            return Err(format!("id {id} is missing from the review output"));
        }
    }
    for v in &out {
        if !ids.iter().any(|id| id == &v.id) {
            return Err(format!("id {} was not part of the input", v.id));
        }
    }
    // 按输入序重排（模型顺序不作为契约）。
    let mut ordered: Vec<DreamVerdict> = Vec::with_capacity(out.len());
    for id in ids {
        if let Some(v) = out.iter().find(|v| &v.id == id) {
            ordered.push(v.clone());
        }
    }
    Ok(ordered)
}

/// 改写文本校验：非空、单行、≤ [`CONSTRAINT_MAX`] 字符（**不截断**——截断后的
/// 约束是模型没说过的话，按不可解析处理）。
fn validate_rewrite_text(t: &str) -> Result<(), String> {
    if t.is_empty() {
        return Err("text is empty".to_string());
    }
    if t.contains('\n') || t.contains('\r') {
        return Err("text spans multiple lines".to_string());
    }
    let n = t.chars().count();
    if n > CONSTRAINT_MAX {
        return Err(format!("text is {n} chars, limit is {CONSTRAINT_MAX}"));
    }
    Ok(())
}

/// 去掉 ``` 围栏（模型习惯包裹；纯形式剥离，不做内容猜测）。
fn strip_fence(s: &str) -> &str {
    let Some(rest) = s.strip_prefix("```") else {
        return s;
    };
    // 跳过语言标注行（```json\n）
    let body = match rest.find('\n') {
        Some(idx) => &rest[idx + 1..],
        None => rest,
    };
    body.trim_end()
        .strip_suffix("```")
        .map_or(body, str::trim_end)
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
            model: "dream".into(),
            api: Api::OpenAiCompletions,
            base_url: "http://mock".into(),
            api_version: None,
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

    /// 回固定文本的 transport（与 classifier 测试同款 canned SSE）。
    struct FixedTransport {
        text: Mutex<String>,
        seen: Mutex<Vec<ChatRequest>>,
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
        fn stream(
            &self,
            _sel: &SelectedModel,
            request: &ChatRequest,
            _use_tools: bool,
        ) -> Result<ChatStream, ProviderError> {
            self.seen.lock().expect("锁").push(request.clone());
            if self.fail_first.load(Ordering::SeqCst) > 0 {
                self.fail_first.fetch_sub(1, Ordering::SeqCst);
                return Err(ProviderError::Network {
                    url: "mock://".into(),
                    detail: NetworkDetail::Transport("注入失败（可重试）".into()),
                });
            }
            let text = self.text.lock().expect("锁").clone();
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

    const Z3: [std::time::Duration; 3] = [
        std::time::Duration::ZERO,
        std::time::Duration::ZERO,
        std::time::Duration::ZERO,
    ];

    fn zero_policy() -> RetryPolicy {
        RetryPolicy {
            max_attempts: crate::provider::retry::DEFAULT_MAX_ATTEMPTS,
            backoff: &Z3,
        }
    }

    fn item(id: &str) -> DreamInput {
        DreamInput {
            id: id.to_string(),
            tool: "delegate".into(),
            text: "Run 已取消（已产出部分保留）".into(),
            source_verdict: "unit=sub-10-1 verdict=blocked attempt=1".into(),
            transcript: "the subagent was cancelled mid-way".into(),
        }
    }

    #[test]
    fn s1_parse_three_states_ok() {
        let ids = vec!["lc-a".to_string(), "lc-b".to_string()];
        let raw = r#"[
            {"id":"lc-a","action":"drop","reason":"error text, not advice"},
            {"id":"lc-b","action":"rewrite","text":"keep subagent partial output before cancelling","reason":"intent right"}
        ]"#;
        let v = parse_verdicts(raw, &ids).expect("应可解析");
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].id, "lc-a");
        assert_eq!(v[0].action, DreamAction::Drop);
        assert!(v[0].text.is_none());
        assert_eq!(v[1].action, DreamAction::Rewrite);
        assert_eq!(
            v[1].text.as_deref(),
            Some("keep subagent partial output before cancelling")
        );
    }

    #[test]
    fn s1_parse_keep_and_fence_tolerated() {
        let ids = vec!["lc-a".to_string()];
        let raw = "```json\n[{\"id\":\"lc-a\",\"action\":\"keep\",\"reason\":\"ok\"}]\n```";
        let v = parse_verdicts(raw, &ids).expect("围栏应被剥离");
        assert_eq!(v[0].action, DreamAction::Keep);
    }

    #[test]
    fn s1_parse_reorders_to_input_order() {
        let ids = vec!["lc-a".to_string(), "lc-b".to_string()];
        let raw = r#"[
            {"id":"lc-b","action":"keep"},
            {"id":"lc-a","action":"drop"}
        ]"#;
        let v = parse_verdicts(raw, &ids).expect("应可解析");
        assert_eq!(v[0].id, "lc-a");
        assert_eq!(v[1].id, "lc-b");
    }

    #[test]
    fn s1_rewrite_boundary_200_ok_and_201_rejected() {
        let ids = vec!["lc-a".to_string()];
        let ok_text = "x".repeat(CONSTRAINT_MAX);
        let raw = format!(r#"[{{"id":"lc-a","action":"rewrite","text":"{ok_text}"}}]"#);
        assert!(parse_verdicts(&raw, &ids).is_ok(), "200 字符应通过");

        let too_long = "x".repeat(CONSTRAINT_MAX + 1);
        let raw = format!(r#"[{{"id":"lc-a","action":"rewrite","text":"{too_long}"}}]"#);
        let err = parse_verdicts(&raw, &ids).expect_err("201 字符须拒");
        assert!(err.contains("limit is 200"), "{err}");
    }

    #[test]
    fn s1_rewrite_rejects_multiline_and_empty() {
        let ids = vec!["lc-a".to_string()];
        let raw = r#"[{"id":"lc-a","action":"rewrite","text":"line1\nline2"}]"#;
        assert!(parse_verdicts(raw, &ids).is_err(), "多行须拒");
        let raw = r#"[{"id":"lc-a","action":"rewrite","text":"  "}]"#;
        assert!(parse_verdicts(raw, &ids).is_err(), "空文本须拒");
        let raw = r#"[{"id":"lc-a","action":"rewrite"}]"#;
        assert!(parse_verdicts(raw, &ids).is_err(), "rewrite 无 text 须拒");
    }

    #[test]
    fn s1_malformed_on_bad_json_bad_action_missing_and_extra() {
        let ids = vec!["lc-a".to_string(), "lc-b".to_string()];
        assert!(parse_verdicts("not json", &ids).is_err(), "非 JSON 须拒");
        assert!(
            parse_verdicts(r#"{"id":"lc-a"}"#, &ids).is_err(),
            "非数组须拒"
        );
        assert!(
            parse_verdicts(r#"[{"id":"lc-a","action":"destroy"}]"#, &ids).is_err(),
            "非法动作须拒"
        );
        // 缺条目
        let raw = r#"[{"id":"lc-a","action":"keep"}]"#;
        let err = parse_verdicts(raw, &ids).expect_err("缺条目须拒");
        assert!(err.contains("lc-b"), "{err}");
        // 多余 id
        let raw = r#"[
            {"id":"lc-a","action":"keep"},
            {"id":"lc-b","action":"keep"},
            {"id":"lc-z","action":"keep"}
        ]"#;
        let err = parse_verdicts(raw, &ids).expect_err("多余 id 须拒");
        assert!(err.contains("lc-z"), "{err}");
        // 重复 id
        let raw = r#"[
            {"id":"lc-a","action":"keep"},
            {"id":"lc-a","action":"drop"},
            {"id":"lc-b","action":"keep"}
        ]"#;
        assert!(parse_verdicts(raw, &ids).is_err(), "重复 id 须拒");
    }

    #[test]
    fn s1_review_ok_batches_single_call_no_tools() {
        let t = FixedTransport::new(r#"[{"id":"lc-a","action":"drop","reason":"not advice"}]"#);
        let out = review(&t, &sel(), &[item("lc-a")], &AtomicBool::new(false));
        let DreamOutcome::Reviewed(v) = out else {
            panic!("应 Reviewed：{out:?}");
        };
        assert_eq!(v[0].action, DreamAction::Drop);
        let seen = t.seen.lock().expect("锁");
        assert_eq!(seen.len(), 1, "一批一次调用");
        assert!(seen[0].tools.is_empty(), "复核恒无工具");
        assert_eq!(seen[0].max_output_tokens, DREAM_MAX_OUTPUT_TOKENS);
        assert_eq!(seen[0].max_output_tokens, 2048);
        assert!(seen[0].messages[0].text_cow().contains("JSON array"));
        assert!(seen[0].messages[1].text_cow().contains("id: lc-a"));
        assert!(
            seen[0].messages[1]
                .text_cow()
                .contains("source: unit=sub-10-1")
        );
    }

    #[test]
    fn s1_review_empty_items_no_model_call() {
        let t = FixedTransport::new("[]");
        let out = review(&t, &sel(), &[], &AtomicBool::new(false));
        assert_eq!(out, DreamOutcome::Reviewed(Vec::new()));
        assert!(t.seen.lock().expect("锁").is_empty(), "空输入不调模型");
    }

    #[test]
    fn s1_review_unavailable_after_retries_fail_closed() {
        // 3 次都失败（DREAM_MAX_RETRIES=2 ⇒ 共 3 次尝试）⇒ Unavailable。
        let t = FixedTransport::new(r#"[{"id":"lc-a","action":"keep"}]"#);
        t.fail_first.store(4, Ordering::SeqCst);
        let out = review_with_policy(
            &t,
            &sel(),
            &[item("lc-a")],
            &AtomicBool::new(false),
            zero_policy(),
        );
        let DreamOutcome::Unavailable(e) = out else {
            panic!("应 Unavailable：{out:?}");
        };
        assert!(e.contains("注入失败"), "{e}");
        assert_eq!(
            t.seen.lock().expect("锁").len(),
            1 + DREAM_MAX_RETRIES as usize,
            "共 3 次尝试"
        );
    }

    #[test]
    fn s1_review_recovers_after_two_failures() {
        let t = FixedTransport::new(r#"[{"id":"lc-a","action":"keep"}]"#);
        t.fail_first.store(2, Ordering::SeqCst);
        let out = review_with_policy(
            &t,
            &sel(),
            &[item("lc-a")],
            &AtomicBool::new(false),
            zero_policy(),
        );
        assert!(matches!(out, DreamOutcome::Reviewed(_)), "{out:?}");
        assert_eq!(t.seen.lock().expect("锁").len(), 3);
    }

    #[test]
    fn s1_review_malformed_is_distinct_from_unavailable() {
        let t = FixedTransport::new("I think you should keep them all.");
        let out = review(&t, &sel(), &[item("lc-a")], &AtomicBool::new(false));
        assert!(matches!(out, DreamOutcome::Malformed(_)), "{out:?}");
        // 不可解析**不重试**（重试同一段坏输出无意义）。
        assert_eq!(t.seen.lock().expect("锁").len(), 1);
    }

    #[test]
    fn s1_review_cancelled_is_unavailable() {
        let t = FixedTransport::new(r#"[{"id":"lc-a","action":"keep"}]"#);
        let cancel = AtomicBool::new(true);
        let out = review(&t, &sel(), &[item("lc-a")], &cancel);
        assert!(matches!(out, DreamOutcome::Unavailable(_)), "{out:?}");
    }

    #[test]
    fn s1_payload_truncates_long_transcript() {
        let mut it = item("lc-a");
        it.transcript = "z".repeat(TRANSCRIPT_EXCERPT_MAX + 100);
        let payload = build_payload(&[it]);
        assert!(payload.contains("[excerpt truncated]"));
        let it = item("lc-b");
        let payload = build_payload(&[it]);
        assert!(!payload.contains("[excerpt truncated]"));
    }

    #[test]
    fn s1_action_str_and_parse_roundtrip() {
        for a in [DreamAction::Keep, DreamAction::Rewrite, DreamAction::Drop] {
            assert_eq!(DreamAction::parse(a.as_str()), Some(a));
        }
        assert_eq!(DreamAction::parse("Keep"), None, "精确匹配不猜大小写");
        assert_eq!(DreamAction::parse("destroy"), None);
    }
}
