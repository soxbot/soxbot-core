//! **ADR-032**：上下文压缩（compaction）——长会话不弃。
//!
//! 触发：会话层装配后估算 ≥ `compact_threshold × context_window` ⇒ 先压缩再进 Run。
//! 压缩器：self-summarization（六段式模板，禁工具有界输出）。
//! 持久化：journal `Compact` 标记（append-only 不改写）。
//! 失败 ⇒ fail-closed（`CompactFailed`），不降级为静默截断（R3）。

use std::sync::atomic::{AtomicBool, Ordering};

use crate::provider::capability::estimate_tokens;
use crate::provider::client::{ChatMessage, ChatRequest, ChatTransport, StreamEvent, StreamUsage};
use crate::provider::config::SelectedModel;
use crate::provider::thinking::ThinkingLevel;
use crate::session::model::{MessageRecord, Role};
use crate::session::store::SessionStore;

/// 压缩配置（runtime 层 `CompactConfig` 的 core 侧投影）。
///
/// **#175**：`reserve_tokens` / `keep_recent_tokens` 为**绝对 token 数**（与
/// `threshold` / `keep_ratio` 的比例口径并存，二者叠加——先比例、再扣预留、再满足
/// 下限）。缺省均为 0 ⇒ 与 #175 之前行为逐字节一致（AC-3）。
#[derive(Debug, Clone, Copy)]
pub struct CompactParams {
    /// 自动触发阈值（占 `context_window` 比例；`0.0` = 关闭自动压缩）。
    pub threshold: f64,
    /// 尾部保留比例（占 `context_window`）。
    pub keep_ratio: f64,
    /// 压缩摘要请求的 `max_tokens` 上限。
    pub max_summary_tokens: u64,
    /// 保留段最少消息条数。
    pub min_keep_messages: usize,
    /// **#175**：为压缩预留的 tokens（从触发阈值/保留预算中扣除；0 = 不预留）。
    ///
    /// 口径：触发线 = `threshold × window − reserve`；保留段预算 =
    /// `keep_ratio × window − reserve`。语义与 pi `reserveTokens` 对齐（见
    /// `should_compact` / `compute_cut_seq`）。
    pub reserve_tokens: u64,
    /// **#175**：压缩时保留的最近消息 tokens **下限**（0 = 无下限约束）。
    ///
    /// 语义与 pi `keepRecentTokens` 对齐：保留段至少装这么多 tokens 的最近消息
    /// （受消息总条数自然上界，不凭空造消息）。
    pub keep_recent_tokens: u64,
    /// **#175 T3**：摘要生成请求独立参数（对齐 pi `branchSummary`：摘要过程与
    /// 会话参数解耦）。`None` 字段落回主参数对应值；缺省结构体（全 `None`）
    /// ⇒ 行为与 #175 之前逐字节一致。
    pub summary: SummaryParams,
}

/// **#175 T3**：摘要生成请求独立参数（`branchSummary` 投影）。
///
/// `None` = 落回 [`CompactParams`] 主参数对应值。
#[derive(Debug, Clone, Copy, Default)]
pub struct SummaryParams {
    /// 摘要请求的 `max_tokens` 上限（`None` = 落回 `max_summary_tokens`）。
    pub max_summary_tokens: Option<u64>,
    /// 摘要请求思考档位（`None` = `Off`——与 #175 之前一致；摘要正文进会话
    /// 历史，思考不落盘，高成本档位仅作摘要质量换取）。
    pub thinking: Option<ThinkingLevel>,
}

impl CompactParams {
    /// **#175**：reserve 后的自动触发线（token 数）。
    ///
    /// `est_tokens >= line` 即触发；`threshold <= 0` ⇒ 返回 `u64::MAX`
    /// （永不触发，与 [`should_compact`] 的关闭语义一致）。
    #[must_use]
    pub fn trigger_line(&self, context_window: u64) -> u64 {
        if self.threshold <= 0.0 || context_window == 0 {
            return u64::MAX;
        }
        ((self.threshold * context_window as f64) as u64)
            .saturating_sub(self.reserve_tokens)
            .max(1)
    }

    /// **#175**：reserve 后的保留段预算（token 数）。
    #[must_use]
    pub fn keep_budget(&self, context_window: u64) -> u64 {
        ((self.keep_ratio * context_window as f64) as u64).saturating_sub(self.reserve_tokens)
    }
}

/// 压缩结果（落盘 + 事件派发用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompactResult {
    /// 压缩点（`seq < cut_seq` 的 Message 被摘要覆盖）。
    pub cut_seq: u64,
    /// 保留段起点（= `cut_seq`）。
    pub kept_from_seq: u64,
    /// 六段式摘要全文。
    pub summary: String,
    /// 压缩前装配估算。
    pub est_tokens_before: u64,
    /// 压缩后装配估算（含摘要）。
    pub est_tokens_after: u64,
    /// 压缩请求自身消耗（诚实计量）。
    pub compact_cost_tokens: u64,
    /// 保留段消息条数。
    pub kept_messages: usize,
}

/// 压缩失败（fail-closed；不降级为静默截断）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompactError {
    /// provider 报错（含超时）。
    ProviderError(String),
    /// 空输出（模型返回空摘要）。
    EmptyOutput,
    /// 小窗口回退后仍超窗。
    StillOverLimit { est_after: u64, context_window: u64 },
}

impl CompactError {
    /// 按语言渲染（唯一取词入口；zh 面与迁移前逐字节一致）。
    #[must_use]
    pub fn message(&self, lang: crate::i18n::Lang) -> String {
        use crate::i18n::Key;
        match self {
            Self::ProviderError(e) => Key::AgCompactProviderErr.render(lang, &[&e.to_string()]),
            Self::EmptyOutput => Key::AgCompactEmptySummary.get(lang).to_string(),
            Self::StillOverLimit {
                est_after,
                context_window,
            } => Key::AgCompactStillOver
                .render(lang, &[&est_after.to_string(), &context_window.to_string()]),
        }
    }
}

impl std::fmt::Display for CompactError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // 恒 zh（契约/日志面）；多语言走 [`Self::message`]。
        f.write_str(&self.message(crate::i18n::Lang::Zh))
    }
}

impl std::error::Error for CompactError {}

/// 判定是否需要自动压缩（D1 触发策略）。
///
/// 触发判定：`est_tokens`（含 system + history + first_msg + goal 全量口径）
/// ≥ 触发线即压缩。
///
/// **#175**：触发线 = `threshold × context_window − reserve_tokens`（下限 1；
/// `threshold <= 0` 或窗口 0 ⇒ 永不触发）。
#[must_use]
pub fn should_compact(est_tokens: u64, context_window: u64, params: &CompactParams) -> bool {
    if params.threshold <= 0.0 || context_window == 0 {
        return false;
    }
    est_tokens >= params.trigger_line(context_window)
}

/// 计算保留段切割点（D4：从最新往回取整条 Message，按 token 预算）。
///
/// 返回 `(cut_seq, kept_from_seq, kept_messages)`。`cut_seq = kept_from_seq`（当前合并方案恒等）。
/// 保留段预算 = `keep_ratio × context_window`（**#175**：再扣 `reserve_tokens`）；
/// 受 `min_keep_messages` 下限约束；**#175**：另受 `keep_recent_tokens` 下限约束
/// （保留段至少装这么多 tokens 的最近消息——受消息总条数自然上界，不凭空造消息）。
#[must_use]
pub fn compute_cut_seq(
    messages: &[MessageRecord],
    keep_ratio: f64,
    context_window: u64,
    min_keep_messages: usize,
) -> (u64, u64, usize) {
    let params = CompactParams {
        threshold: 1.0,
        keep_ratio,
        max_summary_tokens: 0,
        min_keep_messages,
        reserve_tokens: 0,
        keep_recent_tokens: 0,
        summary: SummaryParams::default(),
    };
    compute_cut_seq_params(messages, context_window, &params)
}

/// **#175**：`compute_cut_seq` 的参数化版本（单测可断言 reserve / keepRecent 边界）。
#[must_use]
pub fn compute_cut_seq_params(
    messages: &[MessageRecord],
    context_window: u64,
    params: &CompactParams,
) -> (u64, u64, usize) {
    if messages.is_empty() {
        return (1, 1, 0);
    }
    let keep_budget = params.keep_budget(context_window);
    // 从最新往回累积，直到超出预算（保守：取不超预算的最大前缀）。
    let mut acc = 0u64;
    let mut keep_start = messages.len(); // 保留段起点 index（不含）
    for (i, m) in messages.iter().enumerate().rev() {
        let t = estimate_tokens(&[m.text.as_str()]);
        if acc + t > keep_budget && (messages.len() - keep_start) >= params.min_keep_messages {
            break;
        }
        acc += t;
        keep_start = i;
    }
    // **#175 AC-1**：keepRecentTokens 下限——保留段已累积 tokens < 下限时，
    // 从切割点继续向旧扩展整条消息直到满足（不越过首条；不凭空造消息）。
    if params.keep_recent_tokens > 0 {
        while acc < params.keep_recent_tokens && keep_start > 0 {
            let prev = &messages[keep_start - 1];
            acc += estimate_tokens(&[prev.text.as_str()]);
            keep_start -= 1;
        }
    }
    // 全部消息都在预算内 ⇒ 不压缩（cut_seq 指向末尾之后）。
    if keep_start == 0 {
        let last_seq = messages.last().unwrap().seq;
        return (last_seq + 1, last_seq + 1, messages.len());
    }
    // 预算太小（首条就超）且 min_keep=0 ⇒ keep_start 仍在 len：强制保留末尾 1 条。
    if keep_start >= messages.len() {
        let last = messages.last().unwrap();
        return (last.seq, last.seq, 1);
    }
    let cut_seq = messages[keep_start].seq;
    let kept_messages = messages.len() - keep_start;
    (cut_seq, cut_seq, kept_messages)
}

/// 压缩摘要的固定段标记（正文进入会话历史，故用英文；见 [`SUMMARY_MARKER`]）。
///
/// ★ #173：摘要正文会被模型在**后续轮次**读到，属于 prompt 面 ⇒ 模板与段头统一英文。
pub const SUMMARY_MARKER: &str = "[conversation summary]";

/// 六段式压缩 prompt 模板（附录 A；#173 起为英文）。
///
/// 六段标题**固定**（下游按标题切片/人读），不得随语言变——故恒英文。
#[must_use]
pub fn compact_prompt(history_text: &str) -> String {
    format!(
        "You are a conversation compactor. Compress the conversation history below into one \
         structured summary that a later conversation can continue from.\n\
\n\
Requirements:\n\
- Keep every actionable detail: file paths, commands, commit hashes, issue numbers, owner rulings, gate results.\n\
- A message block in the input that starts with `{SUMMARY_MARKER}` is the previous summary; \
merge it with the new history into a single new summary (do not stack summaries).\n\
- Exactly these six sections, with these exact headings (write `None` for an empty section):\n\
  ## Goal\n\
  ## Constraints and preferences\n\
  ## Progress (done)\n\
  ## Key decisions\n\
  ## Next steps\n\
  ## Key context\n\
- Do not restate long passages; keep only facts and conclusions.\n\
- Output the summary only — no preamble, no closing remarks.\n\
\n\
[history begins]\n\
{history_text}\n\
[history ends]"
    )
}

/// 执行压缩（核心编排：读历史 → 切割 → 摘要 → 校验 → 回退 → 返回结果）。
///
/// **不在本函数落盘**——调用方（runtime 层）负责 `store.append_compact()` + 派发事件。
/// 本函数只返回 `CompactResult`，由调用方决定持久化时机。
///
/// # Errors
/// - `CompactError::ProviderError`：provider 报错或超时。
/// - `CompactError::EmptyOutput`：模型返回空摘要。
/// - `CompactError::StillOverLimit`：小窗口回退（keep_ratio 减半）后仍超窗。
pub fn compact(
    transport: &dyn ChatTransport,
    sel: &SelectedModel,
    store: &SessionStore,
    session_id: &str,
    system_prompt: &str,
    goal: &str,
    params: &CompactParams,
    cancel: &AtomicBool,
) -> Result<CompactResult, CompactError> {
    let context_window = sel.caps.context_window;
    let messages = store.load_raw_messages_with_seq(session_id).map_err(|e| {
        CompactError::ProviderError(
            crate::i18n::Key::AgCompactHistoryRead.render(crate::i18n::Lang::Zh, &[&e.to_string()]),
        )
    })?;

    // 全量装配估算（system + history + goal，与 plan_request 口径一致）。
    let est_texts: Vec<&str> = std::iter::once(system_prompt)
        .chain(messages.iter().map(|m| m.text.as_str()))
        .chain(std::iter::once(goal))
        .collect();
    let est_tokens_before = estimate_tokens(&est_texts);

    // 切割点计算（第一次）。
    let (mut cut_seq, mut kept_from_seq, mut kept_messages) =
        compute_cut_seq_params(&messages, context_window, params);

    // 待压缩段（seq < cut_seq）。
    let to_summarize: Vec<&MessageRecord> = messages.iter().filter(|m| m.seq < cut_seq).collect();
    if to_summarize.is_empty() {
        // 无可压缩内容（保留段已覆盖全部）⇒ 不压缩。
        return Ok(CompactResult {
            cut_seq,
            kept_from_seq,
            summary: String::new(),
            est_tokens_before,
            est_tokens_after: est_tokens_before,
            compact_cost_tokens: 0,
            kept_messages,
        });
    }

    let history_text: String = to_summarize
        .iter()
        .map(|m| format!("[{}]\n{}", m.role.as_str(), m.text))
        .collect::<Vec<_>>()
        .join("\n\n");

    // 发送摘要请求。
    let (summary, compact_cost_tokens) = send_summarize(
        transport,
        sel,
        &history_text,
        params.max_summary_tokens,
        &params.summary,
        cancel,
    )?;

    // 估算压缩后（system + summary + 保留段 + goal）。
    let kept_texts: Vec<&str> = messages
        .iter()
        .filter(|m| m.seq >= kept_from_seq)
        .map(|m| m.text.as_str())
        .collect();
    let est_after_texts: Vec<&str> = std::iter::once(system_prompt)
        .chain(std::iter::once(summary.as_str()))
        .chain(kept_texts.iter().copied())
        .chain(std::iter::once(goal))
        .collect();
    let mut est_tokens_after = estimate_tokens(&est_after_texts);

    // 小窗口回退（D4/M7）：压缩后仍超窗 ⇒ keep_ratio 减半重试一次（reserve 沿用同值）。
    if est_tokens_after > context_window {
        let halved = CompactParams {
            keep_ratio: params.keep_ratio / 2.0,
            ..*params
        };
        let (cut2, kept2, n2) = compute_cut_seq_params(&messages, context_window, &halved);
        if cut2 != cut_seq {
            cut_seq = cut2;
            kept_from_seq = kept2;
            kept_messages = n2;
            let to_summarize2: Vec<&MessageRecord> =
                messages.iter().filter(|m| m.seq < cut2).collect();
            let history_text2: String = to_summarize2
                .iter()
                .map(|m| format!("[{}]\n{}", m.role.as_str(), m.text))
                .collect::<Vec<_>>()
                .join("\n\n");
            let (summary2, cost2) = send_summarize(
                transport,
                sel,
                &history_text2,
                params.max_summary_tokens,
                &params.summary,
                cancel,
            )?;
            let kept_texts2: Vec<&str> = messages
                .iter()
                .filter(|m| m.seq >= kept_from_seq)
                .map(|m| m.text.as_str())
                .collect();
            let est_after2: Vec<&str> = std::iter::once(system_prompt)
                .chain(std::iter::once(summary2.as_str()))
                .chain(kept_texts2.iter().copied())
                .chain(std::iter::once(goal))
                .collect();
            est_tokens_after = estimate_tokens(&est_after2);
            if est_tokens_after > context_window {
                return Err(CompactError::StillOverLimit {
                    est_after: est_tokens_after,
                    context_window,
                });
            }
            return Ok(CompactResult {
                cut_seq,
                kept_from_seq,
                summary: summary2,
                est_tokens_before,
                est_tokens_after,
                compact_cost_tokens: compact_cost_tokens + cost2,
                kept_messages,
            });
        }
        // keep_ratio 减半未改变切割点（消息太少）⇒ 无法回退。
        return Err(CompactError::StillOverLimit {
            est_after: est_tokens_after,
            context_window,
        });
    }

    Ok(CompactResult {
        cut_seq,
        kept_from_seq,
        summary,
        est_tokens_before,
        est_tokens_after,
        compact_cost_tokens,
        kept_messages,
    })
}

/// 发送摘要请求并收集结果（禁工具、有界输出）。
fn send_summarize(
    transport: &dyn ChatTransport,
    sel: &SelectedModel,
    history_text: &str,
    max_tokens: u64,
    summary_params: &SummaryParams,
    cancel: &AtomicBool,
) -> Result<(String, u64), CompactError> {
    let prompt = compact_prompt(history_text);
    let request = ChatRequest {
        messages: vec![
            ChatMessage::new(
                Role::System,
                "You are a conversation compactor; output a structured summary.",
            ),
            ChatMessage::new(Role::User, prompt),
        ],
        tools: Vec::new(),
        max_output_tokens: summary_params.max_summary_tokens.unwrap_or(max_tokens),
        thinking: summary_params.thinking.unwrap_or(ThinkingLevel::Off),
    };
    let stream = transport
        .stream(sel, &request, false, cancel)
        .map_err(|e| CompactError::ProviderError(e.to_string()))?;
    let mut text = String::new();
    let mut usage: Option<StreamUsage> = None;
    for ev in stream {
        if cancel.load(Ordering::SeqCst) {
            return Err(CompactError::ProviderError(
                crate::i18n::Key::AgCompactCancelled
                    .get(crate::i18n::Lang::Zh)
                    .to_string(),
            ));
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
            Err(e) => return Err(CompactError::ProviderError(e.to_string())),
        }
    }
    if text.trim().is_empty() {
        return Err(CompactError::EmptyOutput);
    }
    let cost = usage
        .map(|u| u.input_tokens.saturating_add(u.output_tokens))
        .unwrap_or(0);
    Ok((text, cost))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::client::ChatStream;
    use crate::provider::config::{Api, ModelDef, SelectedModel};
    use crate::provider::error::ProviderError;

    /// 测试用 ScriptedTransport（与 run.rs 同模式；SSE 模拟摘要响应）。
    struct ScriptedTransport {
        body: String,
        served: std::sync::atomic::AtomicUsize,
    }
    impl ScriptedTransport {
        fn new(body: &str) -> Self {
            Self {
                body: format!(
                    "data: {}\n\n",
                    serde_json::json!({"choices": [{"delta": {"content": body}}]})
                ),
                served: std::sync::atomic::AtomicUsize::new(0),
            }
        }
    }
    impl ChatTransport for ScriptedTransport {
        fn stream<'a>(
            &self,
            _sel: &SelectedModel,
            _request: &ChatRequest,
            _use_tools: bool,
            _cancel: &'a std::sync::atomic::AtomicBool,
        ) -> Result<ChatStream<'a>, ProviderError> {
            self.served.fetch_add(1, Ordering::SeqCst);
            Ok(ChatStream::from_sse_text(
                Api::OpenAiCompletions,
                &self.body,
            ))
        }
    }

    fn test_sel(ctx: u64) -> SelectedModel {
        SelectedModel {
            provider: "mock".into(),
            model: "mock".into(),
            api: Api::OpenAiCompletions,
            base_url: "http://mock".into(),
            api_version: None,
            oauth_extra: None,
            api_key: None,
            caps: ModelDef {
                name: None,
                reasoning: false,
                context_window: ctx,
                max_tokens: 4096,
                supports_tools: true,
                image_auto_resize: None,
                rank: None,
                thinking_mode: Default::default(),
                role: Default::default(),
            },
        }
    }

    fn open_store() -> (tempfile::TempDir, crate::session::SessionStore) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = crate::session::SessionStore::open(dir.path(), None).expect("开库");
        (dir, store)
    }

    #[test]
    fn tc1_compact_orchestrates_summary_and_cut() {
        // TC-1：mock 灌超阈值历史 → compact 编排（发摘要请求 + 返回切割点 + 保留段）。
        let (_dir, store) = open_store();
        let meta = store.create_session("TC-1").expect("建会话");
        // 灌 4 条消息（seq 1-4）。
        for i in 1..=4 {
            store
                .append_message(
                    &meta.id,
                    if i % 2 == 1 {
                        Role::User
                    } else {
                        Role::Assistant
                    },
                    &format!("消息{i}占位占位占位占位"),
                )
                .expect("写");
        }
        // 小窗口（200 token）+ keep_ratio 0.25 ⇒ 保留预算 50 token ≈ 2 条。
        let sel = test_sel(200);
        let transport = ScriptedTransport::new("## 目标\n测试\n## 约束与偏好\n无");
        let cancel = AtomicBool::new(false);
        let params = CompactParams {
            threshold: 0.8,
            keep_ratio: 0.25,
            max_summary_tokens: 4096,
            min_keep_messages: 0,
            reserve_tokens: 0,
            keep_recent_tokens: 0,
            summary: SummaryParams::default(),
        };
        let result = compact(
            &transport, &sel, &store, &meta.id, "", "goal", &params, &cancel,
        )
        .expect("压缩成功");
        // 断言：摘要非空 + 切割点合理 + 压缩后 < 压缩前。
        assert!(!result.summary.is_empty(), "TC-1：摘要非空");
        assert!(
            result.est_tokens_after < result.est_tokens_before,
            "TC-1：压缩后 < 压缩前"
        );
        assert!(result.kept_messages >= 1, "TC-1：保留段非空");
        // transport 被调用一次（发了一次摘要请求）。
        assert_eq!(
            transport.served.load(Ordering::SeqCst),
            1,
            "TC-1：发了一次摘要请求"
        );
    }

    #[test]
    fn tc5_compact_failed_on_empty_output() {
        // TC-5：provider 返回空输出 ⇒ CompactFailed（不静默截断）。
        let (_dir, store) = open_store();
        let meta = store.create_session("TC-5").expect("建会话");
        store
            .append_message(&meta.id, Role::User, "占位占位占位")
            .expect("写");
        store
            .append_message(&meta.id, Role::Assistant, "占位占位占位")
            .expect("写");
        let sel = test_sel(100);
        // SSE 空内容 ⇒ provider 报错或空输出（均为 fail-closed，不静默截断）。
        let transport = ScriptedTransport::new("   ");
        let cancel = AtomicBool::new(false);
        let params = CompactParams {
            threshold: 0.8,
            keep_ratio: 0.25,
            max_summary_tokens: 4096,
            min_keep_messages: 0,
            reserve_tokens: 0,
            keep_recent_tokens: 0,
            summary: SummaryParams::default(),
        };
        let err = compact(
            &transport, &sel, &store, &meta.id, "", "goal", &params, &cancel,
        )
        .expect_err("TC-5：空/空白输出失败");
        // 空白输出 ⇒ EmptyOutput 或 ProviderError（均为 fail-closed，不静默截断）。
        assert!(
            matches!(
                err,
                CompactError::EmptyOutput | CompactError::ProviderError(_)
            ),
            "TC-5：空白输出应 fail-closed，实际：{err}"
        );
    }

    #[test]
    fn tc5_compact_failed_on_provider_error() {
        // TC-5 变体：provider 报错 ⇒ CompactFailed。
        struct ErrorTransport;
        impl ChatTransport for ErrorTransport {
            fn stream<'a>(
                &self,
                _sel: &SelectedModel,
                _request: &ChatRequest,
                _use_tools: bool,
                _cancel: &'a std::sync::atomic::AtomicBool,
            ) -> Result<ChatStream<'a>, ProviderError> {
                Err(ProviderError::Network {
                    url: "mock".into(),
                    detail: crate::provider::error::NetworkDetail::Transport("模拟错误".into()),
                })
            }
        }
        let (_dir, store) = open_store();
        let meta = store.create_session("TC-5b").expect("建会话");
        store
            .append_message(&meta.id, Role::User, "占位")
            .expect("写");
        store
            .append_message(&meta.id, Role::Assistant, "占位")
            .expect("写");
        let sel = test_sel(100);
        let transport = ErrorTransport;
        let cancel = AtomicBool::new(false);
        let params = CompactParams {
            threshold: 0.8,
            keep_ratio: 0.25,
            max_summary_tokens: 4096,
            min_keep_messages: 0,
            reserve_tokens: 0,
            keep_recent_tokens: 0,
            summary: SummaryParams::default(),
        };
        let err = compact(
            &transport, &sel, &store, &meta.id, "", "goal", &params, &cancel,
        )
        .expect_err("TC-5b：provider 错误失败");
        assert!(matches!(err, CompactError::ProviderError(_)));
    }

    #[test]
    fn compact_no_content_to_summarize_returns_empty() {
        // 无消息 ⇒ to_summarize 空 ⇒ 不压缩，返回空摘要。
        let (_dir, store) = open_store();
        let meta = store.create_session("空会话").expect("建会话");
        // 不灌任何消息。
        let sel = test_sel(100_000);
        let transport = ScriptedTransport::new("不应被调用");
        let cancel = AtomicBool::new(false);
        let params = CompactParams {
            threshold: 0.8,
            keep_ratio: 0.25,
            max_summary_tokens: 4096,
            min_keep_messages: 0,
            reserve_tokens: 0,
            keep_recent_tokens: 0,
            summary: SummaryParams::default(),
        };
        let result = compact(
            &transport, &sel, &store, &meta.id, "", "g", &params, &cancel,
        )
        .expect("应成功");
        assert!(result.summary.is_empty(), "无内容 ⇒ 空摘要");
        assert_eq!(
            result.est_tokens_after, result.est_tokens_before,
            "无压缩 ⇒ 前后相等"
        );
        assert_eq!(
            transport.served.load(Ordering::SeqCst),
            0,
            "transport 不应被调用"
        );
    }

    #[test]
    fn compact_cancelled_during_summarize() {
        // 取消中断 ⇒ CompactError::ProviderError。
        let (_dir, store) = open_store();
        let meta = store.create_session("取消").expect("建会话");
        store
            .append_message(&meta.id, Role::User, "占位占位占位")
            .expect("写");
        store
            .append_message(&meta.id, Role::Assistant, "占位占位占位")
            .expect("写");
        let sel = test_sel(100);
        let transport = ScriptedTransport::new("## 目标\n测试");
        let cancel = AtomicBool::new(true); // 已取消
        let params = CompactParams {
            threshold: 0.8,
            keep_ratio: 0.25,
            max_summary_tokens: 4096,
            min_keep_messages: 0,
            reserve_tokens: 0,
            keep_recent_tokens: 0,
            summary: SummaryParams::default(),
        };
        let err = compact(
            &transport, &sel, &store, &meta.id, "", "g", &params, &cancel,
        )
        .expect_err("取消应失败");
        assert!(
            matches!(err, CompactError::ProviderError(_)),
            "取消 ⇒ ProviderError: {err}"
        );
    }

    #[test]
    fn compact_tracks_usage_cost() {
        // 摘要带 usage ⇒ compact_cost_tokens 非零（诚实计量）。
        let (_dir, store) = open_store();
        let meta = store.create_session("usage").expect("建会话");
        store
            .append_message(&meta.id, Role::User, "占位占位占位")
            .expect("写");
        store
            .append_message(&meta.id, Role::Assistant, "占位占位占位")
            .expect("写");
        let sel = test_sel(200);
        // SSE 含 usage 的最终帧。
        let body = format!(
            "data: {}\n\ndata: {}\n\n",
            serde_json::json!({"choices": [{"delta": {"content": "## 目标\n测试"}}]}),
            serde_json::json!({"choices": [{"delta": {}, "finish_reason": "stop"}], "usage": {"prompt_tokens": 50, "completion_tokens": 10}})
        );
        struct UsageTransport(String);
        impl ChatTransport for UsageTransport {
            fn stream<'a>(
                &self,
                _sel: &SelectedModel,
                _request: &ChatRequest,
                _use_tools: bool,
                _cancel: &'a std::sync::atomic::AtomicBool,
            ) -> Result<ChatStream<'a>, ProviderError> {
                Ok(ChatStream::from_sse_text(Api::OpenAiCompletions, &self.0))
            }
        }
        let transport = UsageTransport(body);
        let cancel = AtomicBool::new(false);
        let params = CompactParams {
            threshold: 0.8,
            keep_ratio: 0.25,
            max_summary_tokens: 4096,
            min_keep_messages: 0,
            reserve_tokens: 0,
            keep_recent_tokens: 0,
            summary: SummaryParams::default(),
        };
        let result = compact(
            &transport, &sel, &store, &meta.id, "", "goal", &params, &cancel,
        )
        .expect("应成功");
        assert_eq!(
            result.compact_cost_tokens, 60,
            "usage 真值 ⇒ cost = 50 + 10 = 60（诚实计量）"
        );
    }

    #[test]
    fn tc11_small_window_fallback() {
        // TC-11：小窗口 + 超长摘要 ⇒ 第一次压缩后超窗 ⇒ 减半重试。
        let (_dir, store) = open_store();
        let meta = store.create_session("TC-11").expect("建会话");
        // 灌 8 条消息。
        for i in 1..=8 {
            let text = format!("消息{i}占位占位占位占位");
            store
                .append_message(
                    &meta.id,
                    if i % 2 == 1 {
                        Role::User
                    } else {
                        Role::Assistant
                    },
                    &text,
                )
                .expect("写");
        }
        // 极小窗口 + 超长摘要（300 字符 ≈ 75 token > 50 窗口）。
        let sel = test_sel(50);
        let long_summary = "a".repeat(300);
        let transport = ScriptedTransport::new(&long_summary);
        let cancel = AtomicBool::new(false);
        let params = CompactParams {
            threshold: 0.8,
            keep_ratio: 0.5,
            max_summary_tokens: 4096,
            min_keep_messages: 0,
            reserve_tokens: 0,
            keep_recent_tokens: 0,
            summary: SummaryParams::default(),
        };
        // 超长摘要 + 小窗口 ⇒ 压缩后仍超窗。
        let result = compact(
            &transport, &sel, &store, &meta.id, "", "goal", &params, &cancel,
        );
        match result {
            Ok(r) => {
                assert!(
                    r.est_tokens_after <= sel.caps.context_window,
                    "压缩后不超窗"
                );
            }
            Err(CompactError::StillOverLimit { .. }) => {
                // 减半后仍超窗 ⇒ fail-closed（合理结果）。
            }
            Err(e) => panic!("TC-11：不应出现其他错误：{e}"),
        }
        // transport 至少被调用 1 次（可能 2 次：原始 + 回退重试）。
        assert!(
            transport.served.load(Ordering::SeqCst) >= 1,
            "TC-11：至少发了一次摘要请求"
        );
    }

    #[test]
    fn tc11b_fallback_retry_succeeds() {
        // 回退成功路径：第一次超窗 ⇒ 减半重试 ⇒ 第二次不超窗。
        // 参数按**估算口径（回归修订：bytes/4 + 宽字符数，见 capability.rs）**精确构造：
        // 6 条消息(各 8 token：13B ⇒ ceil(13/4)=4 + 4 宽) + ctx=60 + keep_ratio=0.5
        // + 摘要 160 字符 ASCII(=40 token) + goal(2 token)。
        // 第一次：budget=30 ⇒ kept=3(24t) + summary(40t) + goal(2t) = 66 > 60 ⇒ 超窗。
        // 减半：budget=15 ⇒ kept=1(8t) + 40 + 2 = 50 ≤ 60 ⇒ 成功。
        let (_dir, store) = open_store();
        let meta = store.create_session("TC-11b").expect("建会话");
        for i in 1..=6 {
            store
                .append_message(
                    &meta.id,
                    if i % 2 == 1 {
                        Role::User
                    } else {
                        Role::Assistant
                    },
                    &format!("消息{i}占位"),
                )
                .expect("写");
        }
        let sel = test_sel(60);
        // 摘要 = 160 字符 ASCII ⇒ ceil(160/4)=40 字节基线 + 0 宽 = 40 token。
        let transport = ScriptedTransport::new(&"a".repeat(160));
        let cancel = AtomicBool::new(false);
        let params = CompactParams {
            threshold: 0.8,
            keep_ratio: 0.5,
            max_summary_tokens: 4096,
            min_keep_messages: 0,
            reserve_tokens: 0,
            keep_recent_tokens: 0,
            summary: SummaryParams::default(),
        };
        let result = compact(
            &transport, &sel, &store, &meta.id, "", "goal", &params, &cancel,
        )
        .expect("TC-11b：回退成功");
        assert!(
            result.est_tokens_after <= sel.caps.context_window,
            "回退后不超窗"
        );
        assert_eq!(
            transport.served.load(Ordering::SeqCst),
            2,
            "TC-11b：发了两次摘要请求（原始 + 回退）"
        );
    }

    #[test]
    fn tc11c_fallback_cut_unchanged_still_over_limit() {
        // 减半未改变切割点 ⇒ StillOverLimit（cut2 == cut_seq 路径）。
        // 2 条消息(各 ~15 token) + ctx=50 + keep_ratio=0.5 + 摘要 75 token(300 字符)。
        // 第一次：kept=1(15t) + summary(75t) + goal(5t) = 95 > 50 ⇒ 超窗。
        // 减半：budget 12.5 < 15（首条就超）⇒ keep_start=len ⇒ 强制保留末尾 1 条 ⇒ cut2 == cut_seq。
        let (_dir, store) = open_store();
        let meta = store.create_session("TC-11c").expect("建会话");
        store
            .append_message(&meta.id, Role::User, "消息1占位占位占位")
            .expect("写");
        store
            .append_message(&meta.id, Role::Assistant, "消息2占位占位占位")
            .expect("写");
        let sel = test_sel(50);
        let transport = ScriptedTransport::new(&"a".repeat(300));
        let cancel = AtomicBool::new(false);
        let params = CompactParams {
            threshold: 0.8,
            keep_ratio: 0.5,
            max_summary_tokens: 4096,
            min_keep_messages: 0,
            reserve_tokens: 0,
            keep_recent_tokens: 0,
            summary: SummaryParams::default(),
        };
        let err = compact(
            &transport, &sel, &store, &meta.id, "", "goal", &params, &cancel,
        )
        .expect_err("TC-11c：减半未改变切割点 ⇒ StillOverLimit");
        assert!(
            matches!(err, CompactError::StillOverLimit { .. }),
            "应 StillOverLimit: {err}"
        );
    }

    #[test]
    fn tc13_compact_result_fields() {
        // TC-13：CompactResult 字段完整性（est_after < est_before + summary 非空 + cost 记录）。
        let (_dir, store) = open_store();
        let meta = store.create_session("TC-13").expect("建会话");
        for i in 1..=4 {
            store
                .append_message(
                    &meta.id,
                    if i % 2 == 1 {
                        Role::User
                    } else {
                        Role::Assistant
                    },
                    &format!("消息{i}占位占位占位占位"),
                )
                .expect("写");
        }
        let sel = test_sel(200);
        let transport = ScriptedTransport::new("## 目标\n测试\n## 约束与偏好\n无");
        let cancel = AtomicBool::new(false);
        let params = CompactParams {
            threshold: 0.8,
            keep_ratio: 0.25,
            max_summary_tokens: 4096,
            min_keep_messages: 0,
            reserve_tokens: 0,
            keep_recent_tokens: 0,
            summary: SummaryParams::default(),
        };
        let result = compact(
            &transport, &sel, &store, &meta.id, "", "goal", &params, &cancel,
        )
        .expect("TC-13：成功");
        assert!(
            result.est_tokens_after < result.est_tokens_before,
            "est_after < est_before"
        );
        assert!(!result.summary.is_empty(), "summary 非空");
        assert!(result.kept_messages >= 1, "kept_messages >= 1");
        assert_eq!(
            result.cut_seq, result.kept_from_seq,
            "cut_seq = kept_from_seq"
        );
        // compact_cost_tokens = 0（mock transport 无 usage 真值 ⇒ 诚实回落）。
        assert_eq!(
            result.compact_cost_tokens, 0,
            "mock 无 usage ⇒ cost = 0（诚实）"
        );
    }

    #[test]
    fn should_compact_threshold_logic() {
        let params = CompactParams {
            threshold: 0.8,
            keep_ratio: 0.25,
            max_summary_tokens: 4096,
            min_keep_messages: 0,
            reserve_tokens: 0,
            keep_recent_tokens: 0,
            summary: SummaryParams::default(),
        };
        // 8000 < 8000（阈值 0.8 × 10000）⇒ 不触发。
        assert!(!should_compact(7999, 10000, &params));
        // 8000 ≥ 8000 ⇒ 触发。
        assert!(should_compact(8000, 10000, &params));
        // threshold = 0.0 ⇒ 关闭。
        let off = CompactParams {
            threshold: 0.0,
            ..params
        };
        assert!(!should_compact(99999, 10000, &off));
    }

    /// **#175 T2**：reserve 扣减触发线与保留预算。
    #[test]
    fn reserve_tokens_shift_trigger_and_budget() {
        let base = CompactParams {
            threshold: 0.8,
            keep_ratio: 0.25,
            max_summary_tokens: 4096,
            min_keep_messages: 0,
            reserve_tokens: 0,
            keep_recent_tokens: 0,
            summary: SummaryParams::default(),
        };
        // 无 reserve：线 = 8000 / 预算 = 2500。
        assert_eq!(base.trigger_line(10_000), 8000);
        assert_eq!(base.keep_budget(10_000), 2500);
        // reserve = 1000：线 = 7000 / 预算 = 1500。
        let with_reserve = CompactParams {
            reserve_tokens: 1000,
            ..base.clone()
        };
        assert_eq!(with_reserve.trigger_line(10_000), 7000);
        assert_eq!(with_reserve.keep_budget(10_000), 1500);
        // 7999 < 7000+1000? 不对——判定基于 trigger_line：7999 ≥ 7000 ⇒ 触发。
        assert!(should_compact(7999, 10_000, &with_reserve));
        // reserve 吃光预算（> threshold×window）⇒ 线地板到 1（仍可触发，但一跑即压）。
        let huge = CompactParams {
            reserve_tokens: 20_000,
            ..base
        };
        assert_eq!(huge.trigger_line(10_000), 1);
    }

    /// **#175 T2**：keepRecentTokens 为保留段 tokens 下限。
    #[test]
    fn keep_recent_tokens_floor_respects_message_bound() {
        // 5 条消息各 ~10 token，窗口 100。
        let msgs: Vec<MessageRecord> = (1..=5)
            .map(|i| MessageRecord {
                seq: i,
                ts_ms: 0,
                role: Role::User,
                text: format!("消息内容{i}占位占位占位"),
                blocks: Vec::new(),
                is_tool_output: false,
            })
            .collect();
        let params_floor = CompactParams {
            threshold: 0.8,
            keep_ratio: 0.05,
            max_summary_tokens: 4096,
            min_keep_messages: 0,
            reserve_tokens: 0,
            keep_recent_tokens: 50,
            summary: SummaryParams::default(),
        };
        // keep_ratio 预算只有 25 token（0.25×100），但 keepRecent 下限 50 ⇒ 从末尾
        // 扩展至 ≥50（估算口径每条 ~18 token ⇒ 3 条即满足，54 ≥ 50）。
        let (_, kept_from, n) = compute_cut_seq_params(&msgs, 100, &params_floor);
        assert_eq!(n, 3, "keepRecent=50 ⇒ 扩展到 3 条（54≥50）");
        assert_eq!(kept_from, msgs.last().unwrap().seq - (n as u64) + 1);
        // 全部消息 tokens < 下限 ⇒ 全保留（不凭空造消息）。
        let params_all = CompactParams {
            keep_recent_tokens: 5000,
            ..params_floor
        };
        let (_, _, n_all) = compute_cut_seq_params(&msgs, 100, &params_all);
        assert_eq!(n_all, 5, "消息总量 < keepRecent ⇒ 全保留");
    }

    #[test]
    fn compute_cut_seq_basic() {
        // 5 条消息，每条约 10 token；context_window=100，keep_ratio=0.25 ⇒ 保留预算 25 token。
        let msgs: Vec<MessageRecord> = (1..=5)
            .map(|i| MessageRecord {
                seq: i,
                ts_ms: 0,
                role: Role::User,
                text: format!("消息内容{i}占位占位占位"), // ~10 token
                blocks: Vec::new(),
                is_tool_output: false,
            })
            .collect();
        let (cut, kept, n) = compute_cut_seq(&msgs, 0.25, 100, 0);
        // 保留预算 25 ⇒ 从末尾往回取 ~2 条（各 ~10 token）。
        assert!(n >= 1 && n <= 3, "保留段条数应合理：{n}");
        assert_eq!(cut, kept, "cut_seq = kept_from_seq（当前恒等）");
    }

    #[test]
    fn compute_cut_seq_empty_messages() {
        let (cut, kept, n) = compute_cut_seq(&[], 0.25, 100, 0);
        assert_eq!((cut, kept, n), (1, 1, 0));
    }

    #[test]
    fn compute_cut_seq_all_within_budget() {
        // 消息总 token < 保留预算 ⇒ 全部保留（cut_seq 指向末尾之后）。
        let msgs: Vec<MessageRecord> = vec![MessageRecord {
            seq: 1,
            ts_ms: 0,
            role: Role::User,
            text: "短".into(),
            blocks: Vec::new(),
            is_tool_output: false,
        }];
        let (cut, _kept, n) = compute_cut_seq(&msgs, 0.25, 10000, 0);
        assert_eq!(cut, 2, "全部在预算内 ⇒ cut_seq = 末尾 seq + 1");
        assert_eq!(n, 1);
    }

    #[test]
    fn compact_prompt_contains_six_sections() {
        let p = compact_prompt("test history");
        for section in [
            "## Goal",
            "## Constraints and preferences",
            "## Progress (done)",
            "## Key decisions",
            "## Next steps",
            "## Key context",
        ] {
            assert!(p.contains(section), "prompt 缺少段落：{section}");
        }
        assert!(p.contains("test history"));
        // #173：模板英文；摘要标记与 store 侧识别标记同源（单一真源）。
        assert!(p.contains(SUMMARY_MARKER));
        assert_eq!(SUMMARY_MARKER, "[conversation summary]");
        assert_eq!(
            p.matches(SUMMARY_MARKER).count(),
            1,
            "标记只出现一次（避免误判嵌套）"
        );
        assert!(
            !p.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
            "压缩 prompt 必须全英文（prompt 面统一英文）：{p}"
        );
    }

    #[test]
    fn compact_error_display() {
        let e = CompactError::EmptyOutput;
        assert!(e.to_string().contains("空摘要"));
        let e2 = CompactError::StillOverLimit {
            est_after: 5000,
            context_window: 4000,
        };
        assert!(e2.to_string().contains("5000"));
        let e3 = CompactError::ProviderError("模拟错误".into());
        assert!(e3.to_string().contains("模拟错误"));
    }
}
