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

use crate::agent::learning_edge::{CONSTRAINT_MAX, LearnedConstraint};
use std::fmt;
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
    let stream = transport.stream(sel, request, false, cancel)?;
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

// ─────────────────────────── S2：反查与写入面 ───────────────────────────
//
// 本段只做三件事（D3/D4/D5/D8/D13）：
// 1. `source_verdict` → 会话 journal（**按 `delegate.verdict` 事件筛，不按文本命中**——
//    实测同一个 `sub-10-1` 文本会出现在 4 个 journal 里，只有 1 个真的记了 verdict）；
// 2. 把该会话里 `subagent.started` + `delegate.verdict` + verdict 前后若干条消息
//    拼成 transcript 摘录（Q1=1A）；反查不到 ⇒ `NoSource`（保留、不送模型）；
// 3. `--apply` 的落盘面：写前 `constraints.json.bak-YYYYMMDD-HHMMSS` 备份 →
//    `ConstraintStore::save()` → 来源会话追加 `constraint.lifecycle{action=reviewed}`。

/// 单条消息摘录上限（字符）——避免一条长 assistant 文本吃掉整段摘录配额。
pub const MESSAGE_EXCERPT_MAX: usize = 400;


/// `delegate.verdict` 前后各取多少条消息（Q1=1A「verdict 前后若干条消息文本」）。
pub const VERDICT_NEIGHBOR_MESSAGES: usize = 3;

/// `subagent.started` 的 goal 摘录上限（字符）——goal 可能是一整段任务书。
pub const GOAL_EXCERPT_MAX: usize = 300;

/// 反查到的来源会话（一个约束可能命中多个）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSource {
    /// 命中会话 id。
    pub session_id: String,
    /// 该会话的 transcript 摘录（已含 started/verdict/相邻消息）。
    pub transcript: String,
}

/// 一个约束的来源定位结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceResolution {
    /// 命中一个或多个会话（**不任选**——Q2=2A：全部命中都送模型）。
    Found(Vec<ResolvedSource>),
    /// 反查不到 ⇒ 保留、不送模型（D3/D4）。
    Missing,
}

/// `source_verdict` 解析结果（`unit=<u> verdict=<v> attempt=<n>`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceVerdictRef {
    /// 单元 id（反查键）。
    pub unit: String,
    /// 结算判定词面（诊断用）。
    pub verdict: String,
    /// 尝试次数（缺省/不可解析 ⇒ `None`）。
    pub attempt: Option<u32>,
}

/// 解析 `source_verdict`（`distill()` 写的固定形态：`unit=… verdict=… attempt=…`）。
///
/// 键值对按空白切分；**缺 `unit` 即不可反查**（`None`）——不猜、不退化。
#[must_use]
pub fn parse_source_verdict(s: &str) -> Option<SourceVerdictRef> {
    let mut unit: Option<String> = None;
    let mut verdict = String::new();
    let mut attempt: Option<u32> = None;
    for tok in s.split_whitespace() {
        let Some((k, v)) = tok.split_once('=') else {
            continue;
        };
        match k {
            "unit" if !v.is_empty() => unit = Some(v.to_string()),
            "verdict" => verdict = v.to_string(),
            "attempt" => attempt = v.parse::<u32>().ok(),
            _ => {}
        }
    }
    unit.map(|unit| SourceVerdictRef {
        unit,
        verdict,
        attempt,
    })
}

/// 复盘准备的输入集合（送模型的 + 不送模型的）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReviewInputs {
    /// 反查命中、可送模型判定的条目（含 transcript）。
    pub items: Vec<DreamInput>,
    /// 反查不到来源的约束（保留、不送模型、报告里标 `no-source`）。
    pub no_source: Vec<NoSourceItem>,
    /// 扫描期告警（读失败等；不吞——进报告）。
    pub warnings: Vec<String>,
    /// 约束 id → 命中会话 id 列表（`reviewed` 事件的落点——D13）。
    /// 与 `items` 同一遍扫描产出，**不重复扫**。
    pub sources: std::collections::BTreeMap<String, Vec<String>>,
}

/// `no-source` 条目（保留不动，仅报告）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoSourceItem {
    /// 约束 id。
    pub id: String,
    /// 约束文本。
    pub text: String,
    /// 原 `source_verdict` 引用（报告里原样展示，便于人工追）。
    pub source_verdict: String,
    /// 为什么没反查到（机器可读短句）。
    pub reason: String,
}

/// 反查并组装出本次复核的输入集合（D3：输入 = 全部约束 + 按来源反查会话）。
///
/// `sessions_dir` 通常是 `<soxbot_home>/sessions`。扫描逐文件读 JSONL、
/// **跳过不可解析行**（断裂的 journal 不该拖垮整个扫描——这是只读查找，
/// 不是校验路径）；读失败进 `warnings`。
///
/// 附带产出 `sources`（约束 id → 命中会话 id 列表）：落盘阶段给
/// [`AppliedItem::session_id`] 用（`reviewed` 事件写来源会话——D13）。
/// **不重复扫描**：与 `items` 同一遍 `resolve_sources` 的结果。
#[must_use]
pub fn build_inputs(
    constraints: &[LearnedConstraint],
    sessions_dir: &std::path::Path,
) -> ReviewInputs {
    let mut out = ReviewInputs::default();
    // 每个单元 id 只扫一遍（两条约束可能源自同一单元的不同 attempt）。
    let mut cache: std::collections::BTreeMap<String, SourceResolution> =
        std::collections::BTreeMap::new();
    for c in constraints {
        let Some(sv) = parse_source_verdict(&c.source_verdict) else {
            out.no_source.push(NoSourceItem {
                id: c.id.clone(),
                text: c.text.clone(),
                source_verdict: c.source_verdict.clone(),
                reason: "source-verdict-unparseable".to_string(),
            });
            continue;
        };
        let res = cache
            .entry(sv.unit.clone())
            .or_insert_with(|| resolve_sources(&sv.unit, sessions_dir, &mut out.warnings))
            .clone();
        match res {
            SourceResolution::Missing => out.no_source.push(NoSourceItem {
                id: c.id.clone(),
                text: c.text.clone(),
                source_verdict: c.source_verdict.clone(),
                reason: "no-verdict-event-found".to_string(),
            }),
            SourceResolution::Found(sources) => {
                let transcript = sources
                    .iter()
                    .map(|s| s.transcript.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                out.sources.insert(
                    c.id.clone(),
                    sources.iter().map(|s| s.session_id.clone()).collect(),
                );
                out.items.push(DreamInput {
                    id: c.id.clone(),
                    tool: c.pattern.tool.clone(),
                    text: c.text.clone(),
                    source_verdict: c.source_verdict.clone(),
                    transcript,
                });
            }
        }
    }
    out
}

/// 扫 `sessions_dir` 下所有 `*.jsonl`，找 `delegate.verdict{unit}` 的会话。
///
/// **判据是事件而不是文本**：`payload.unit == unit` 且 `kind == "delegate.verdict"`。
fn resolve_sources(
    unit: &str,
    sessions_dir: &std::path::Path,
    warnings: &mut Vec<String>,
) -> SourceResolution {
    let Ok(entries) = std::fs::read_dir(sessions_dir) else {
        warnings.push(format!(
            "sessions dir unreadable: {}",
            sessions_dir.display()
        ));
        return SourceResolution::Missing;
    };
    let mut paths: Vec<std::path::PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    paths.sort(); // 稳定顺序（不任选，但要可复现）
    let mut found = Vec::new();
    for path in paths {
        let raw = match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => {
                warnings.push(format!("journal unreadable: {}: {e}", path.display()));
                continue;
            }
        };
        // 便宜预筛：没记过 verdict 的会话直接跳过（不解析 6MB JSON）。
        if !raw.contains("\"delegate.verdict\"") {
            continue;
        }
        if let Some(session) = scan_session(&raw, unit) {
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                found.push(ResolvedSource {
                    session_id: stem.to_string(),
                    transcript: session,
                });
            }
        }
    }
    if found.is_empty() {
        SourceResolution::Missing
    } else {
        SourceResolution::Found(found)
    }
}

/// 在一个 journal 的原文里找 `unit` 的 verdict 事件并拼出摘录。
///
/// 摘录构成（Q1=1A）：`subagent.started`（goal/role）+ `delegate.verdict`
/// + verdict 前后各 [`VERDICT_NEIGHBOR_MESSAGES`] 条消息文本。
fn scan_session(raw: &str, unit: &str) -> Option<String> {
    let mut messages: Vec<(u64, String, String)> = Vec::new();
    let mut verdicts: Vec<(u64, serde_json::Value)> = Vec::new();
    let mut starteds: Vec<serde_json::Value> = Vec::new();
    for line in raw.lines() {
        if line.is_empty() {
            continue;
        }
        // 只读查找：坏行跳过（不拖垮扫描）；真正的 journal 校验走 `SessionJournal::open`。
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        match v.get("type").and_then(|t| t.as_str()) {
            Some("message") => {
                let seq = v.get("seq").and_then(|s| s.as_u64()).unwrap_or(0);
                let role = v
                    .get("role")
                    .and_then(|r| r.as_str())
                    .unwrap_or("?")
                    .to_string();
                let text = v
                    .get("text")
                    .and_then(|t| t.as_str())
                    .unwrap_or("")
                    .to_string();
                messages.push((seq, role, text));
            }
            Some("event") => {
                let kind = v.get("kind").and_then(|k| k.as_str()).unwrap_or("");
                let payload = v.get("payload").cloned().unwrap_or(serde_json::Value::Null);
                match kind {
                    "delegate.verdict" => {
                        if payload.get("unit").and_then(|u| u.as_str()) == Some(unit) {
                            let seq = v.get("seq").and_then(|s| s.as_u64()).unwrap_or(0);
                            verdicts.push((seq, payload));
                        }
                    }
                    "subagent.started" => {
                        if payload.get("id").and_then(|u| u.as_str()) == Some(unit) {
                            starteds.push(payload);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if verdicts.is_empty() {
        return None;
    }
    let mut out = String::new();
    for s in &starteds {
        let id = s.get("id").and_then(|x| x.as_str()).unwrap_or("");
        let role = s.get("role").and_then(|x| x.as_str()).unwrap_or("");
        let goal = s.get("goal").and_then(|x| x.as_str()).unwrap_or("");
        out.push_str(&format!(
            "subagent.started id={id} role={role} goal={}\n",
            trim_chars(goal, GOAL_EXCERPT_MAX)
        ));
    }
    let first_seq = verdicts.first().map_or(0, |(seq, _)| *seq);
    for (seq, payload) in &verdicts {
        let unit = payload.get("unit").and_then(|x| x.as_str()).unwrap_or("");
        let verdict = payload.get("verdict").and_then(|x| x.as_str()).unwrap_or("");
        let attempt = payload.get("attempt").map(|x| x.to_string()).unwrap_or_default();
        out.push_str(&format!(
            "delegate.verdict seq={seq} unit={unit} verdict={verdict} attempt={attempt}\n"
        ));
    }
    // verdict 前后各 N 条消息（以第一条 verdict 的 seq 为锚）。
    let idx = messages
        .iter()
        .position(|(seq, _, _)| *seq > first_seq)
        .unwrap_or(messages.len());
    let lo = idx.saturating_sub(VERDICT_NEIGHBOR_MESSAGES);
    let hi = (idx + VERDICT_NEIGHBOR_MESSAGES).min(messages.len());
    for (seq, role, text) in &messages[lo..hi] {
        let t = text.trim();
        if t.is_empty() {
            continue;
        }
        out.push_str(&format!(
            "message seq={seq} role={role}: {}\n",
            trim_chars(t, MESSAGE_EXCERPT_MAX)
        ));
    }
    Some(out)
}

fn trim_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max).collect();
    format!("{cut}…")
}

/// 复核落地后的单条结果（报告面）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedItem {
    /// 约束 id。
    pub id: String,
    /// 三态动作。
    pub action: DreamAction,
    /// 复核前文本。
    pub before: String,
    /// 复核后文本（`keep`/`drop` 时 = `before`）。
    pub after: String,
    /// 来源会话（`reviewed` 事件写这里——D13；`None` = 无来源/未落事件）。
    pub session_id: Option<String>,
}

/// 按三态判据算出**将要**发生的变化（不改库——`--dry-run` 的报告数据源）。
#[must_use]
pub fn plan_apply(
    constraints: &[LearnedConstraint],
    verdicts: &[DreamVerdict],
    sources: &std::collections::BTreeMap<String, Vec<String>>,
) -> Vec<AppliedItem> {
    let mut out = Vec::new();
    for v in verdicts {
        let Some(c) = constraints.iter().find(|c| c.id == v.id) else {
            continue; // 模型说了个不存在的 id：已由 parse_verdicts 拦，这里防御
        };
        let (before, after) = match v.action {
            DreamAction::Rewrite => (
                c.text.clone(),
                v.text.clone().unwrap_or_else(|| c.text.clone()),
            ),
            _ => (c.text.clone(), c.text.clone()),
        };
        out.push(AppliedItem {
            id: c.id.clone(),
            action: v.action,
            before,
            after,
            session_id: sources.get(&c.id).and_then(|s| s.first().cloned()),
        });
    }
    out
}

/// 把计划写进约束库（内存态；`keep` 不动、`rewrite` 改文本、`drop` 移除）。
///
/// 返回实际发生变化的条数。**保留原 id**（D11/决策 3A）。
pub fn commit_plan(store: &mut crate::agent::learning_edge::ConstraintStore, plan: &[AppliedItem]) -> usize {
    let mut changed = 0;
    for it in plan {
        match it.action {
            DreamAction::Keep => {}
            DreamAction::Rewrite => {
                if store.rewrite_text(&it.id, &it.after) {
                    changed += 1;
                }
            }
            DreamAction::Drop => {
                if store.remove(&it.id) {
                    changed += 1;
                }
            }
        }
    }
    changed
}

/// 落盘错误（fail-loud 家族）。
#[derive(Debug)]
pub enum DreamPersistError {
    /// 约束库是内存库（无路径）⇒ 不能备份/写盘。
    NoStorePath,
    /// 备份失败（备份必须先于写入——基础没立住就不写）。
    Backup {
        /// 备份目标路径。
        path: std::path::PathBuf,
        /// 底层错误原文。
        source: String,
    },
    /// 约束库自身写入失败。
    Save(crate::agent::learning_edge::ConstraintError),
}

impl fmt::Display for DreamPersistError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoStorePath => write!(f, "constraint store has no path (in-memory store)"),
            Self::Backup { path, source } => {
                write!(f, "constraint backup failed at {}: {source}", path.display())
            }
            Self::Save(e) => write!(f, "constraint save failed: {e}"),
        }
    }
}

impl std::error::Error for DreamPersistError {}

/// 时间戳（`YYYYMMDD-HHMMSS`，UTC）——与 `~/.soxbot/` 既有备份命名同形。
///
/// 纯函数（不引 chrono：core 依赖白名单里没有它）。`ms` 用 `u64` 的 UNIX 毫秒。
#[must_use]
pub fn compact_timestamp_utc(ms: u64) -> String {
    let secs = (ms / 1000) as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// 天数 → (年, 月, 日)（Howard Hinnant 的 civil_from_days；无分支日期库依赖）。
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_095 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

/// 备份路径：`<constraints.json>.bak-<YYYYMMDD-HHMMSS>`（沿用既有命名）。
#[must_use]
pub fn backup_path(path: &std::path::Path, ts: &str) -> std::path::PathBuf {
    let mut s = path.as_os_str().to_os_string();
    s.push(format!(".bak-{ts}"));
    std::path::PathBuf::from(s)
}

/// 落盘（**先备份、再写、后留痕**）。
///
/// 顺序纪律：备份失败 ⇒ 不写（`Backup` 错误向上抛）；写盘失败 ⇒ 不追加 journal
/// 事件（库没变，不该有「已复核」的痕迹）。返回备份路径（`None` = 原文件不存在，
/// 无可备份）。
pub fn persist(
    store: &mut crate::agent::learning_edge::ConstraintStore,
    plan: &[AppliedItem],
    sessions_dir: &std::path::Path,
    now_ms: u64,
) -> Result<(Option<std::path::PathBuf>, Vec<String>), DreamPersistError> {
    let path = store.path().to_path_buf();
    if path.as_os_str().is_empty() {
        return Err(DreamPersistError::NoStorePath);
    }
    let backup = if path.exists() {
        let bp = backup_path(&path, &compact_timestamp_utc(now_ms));
        std::fs::copy(&path, &bp).map_err(|e| DreamPersistError::Backup {
            path: bp.clone(),
            source: e.to_string(),
        })?;
        Some(bp)
    } else {
        None
    };
    commit_plan(store, plan);
    store.save().map_err(DreamPersistError::Save)?;
    let warnings = append_reviewed_events(sessions_dir, plan);
    Ok((backup, warnings))
}

/// 给来源会话追加 `constraint.lifecycle{action=reviewed}`（D13/D14：不动 payload 结构）。
///
/// 返回告警列表（事件追加失败**不**回滚已落盘的约束库——库是真相，
/// 事件是痕；失败要写在报告里，不静默）。
fn append_reviewed_events(
    sessions_dir: &std::path::Path,
    plan: &[AppliedItem],
) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut by_session: std::collections::BTreeMap<&str, Vec<&AppliedItem>> =
        std::collections::BTreeMap::new();
    for it in plan {
        if let Some(sid) = it.session_id.as_deref() {
            by_session.entry(sid).or_default().push(it);
        }
    }
    if by_session.is_empty() {
        return warnings;
    }
    // `open_skip_recover`：不做 E5 崩溃恢复（dream 不在会话里跑，不该替别人改 Run 状态）。
    let store = match crate::session::SessionStore::open_skip_recover(sessions_dir, None) {
        Ok(s) => s,
        Err(e) => {
            warnings.push(format!("reviewed events skipped (session store open failed): {e}"));
            return warnings;
        }
    };
    for (sid, items) in by_session {
        for it in items {
            let payload = serde_json::json!({
                "id": it.id,
                "action": "reviewed",
                "discard_reason": "",
            });
            if let Err(e) = store.append_event(sid, "constraint.lifecycle", payload) {
                warnings.push(format!("reviewed event failed for {}: {e}", it.id));
            }
        }
    }
    warnings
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

    // ───────────────────────── S2 反查与写入面 ─────────────────────────

    fn lc(id: &str, text: &str, unit: &str) -> LearnedConstraint {
        LearnedConstraint {
            id: id.to_string(),
            pattern: crate::agent::learning_edge::TaskPattern {
                tool: "delegate".into(),
            },
            text: text.to_string(),
            source_verdict: format!("unit={unit} verdict=blocked attempt=1"),
            consecutive_misses: 0,
            hits: 0,
            born_ms: 1_700_000_000_000,
        }
    }

    /// 建一个临时会话：带 `delegate.verdict{unit}` + `subagent.started` + 消息。
    fn session_with_verdict(dir: &std::path::Path, session_id: &str, unit: &str) {
        let store = crate::session::SessionStore::open(dir, None).expect("开库");
        store.create_session_with_id(session_id, "t").expect("建会话");
        store
            .append_message(session_id, Role::User, "先做这个单元")
            .expect("msg");
        store
            .append_event(
                session_id,
                "subagent.started",
                serde_json::json!({"id": unit, "role": "worker", "goal": "完成国际化"}),
            )
            .expect("ev");
        store
            .append_event(
                session_id,
                "delegate.verdict",
                serde_json::json!({"unit": unit, "verdict": "blocked", "attempt": 1}),
            )
            .expect("ev");
        store
            .append_message(session_id, Role::Assistant, "结果：blocked")
            .expect("msg");
    }

    #[test]
    fn s2_parse_source_verdict_ok_and_missing_unit() {
        let v = parse_source_verdict("unit=sub-10-1 verdict=blocked attempt=1").expect("可解析");
        assert_eq!(v.unit, "sub-10-1");
        assert_eq!(v.verdict, "blocked");
        assert_eq!(v.attempt, Some(1));
        // 缺 unit ⇒ 不可反查（不猜）
        assert!(parse_source_verdict("verdict=blocked attempt=1").is_none());
        assert!(parse_source_verdict("").is_none());
        // attempt 不可解析 ⇒ None，不影响 unit 反查
        let v = parse_source_verdict("unit=u verdict=blocked attempt=x").expect("可解析");
        assert_eq!(v.unit, "u");
        assert_eq!(v.attempt, None);
    }

    #[test]
    fn s2_build_inputs_resolves_verdict_session_and_excerpt() {
        let dir = tempfile::tempdir().expect("tmp");
        session_with_verdict(dir.path(), "s-1", "sub-10-1");
        let cs = vec![lc("lc-a", "Run 已取消（已产出部分保留）", "sub-10-1")];
        let got = build_inputs(&cs, dir.path());
        assert_eq!(got.items.len(), 1, "反查命中 ⇒ 送模型");
        assert!(got.no_source.is_empty());
        let it = &got.items[0];
        assert!(it.transcript.contains("delegate.verdict"), "{}", it.transcript);
        assert!(it.transcript.contains("subagent.started"));
        assert!(it.transcript.contains("完成国际化"), "goal 进摘录");
        assert!(it.transcript.contains("先做这个单元"), "相邻消息进摘录");
        assert!(got.warnings.is_empty());
    }

    #[test]
    fn s2_build_inputs_no_source_is_kept_and_not_sent() {
        let dir = tempfile::tempdir().expect("tmp");
        session_with_verdict(dir.path(), "s-1", "sub-10-1");
        // 约束指向一个不存在的单元
        let cs = vec![lc("lc-b", "某条教训", "sub-9999")];
        let got = build_inputs(&cs, dir.path());
        assert!(got.items.is_empty(), "no-source 不送模型");
        assert_eq!(got.no_source.len(), 1);
        assert_eq!(got.no_source[0].id, "lc-b");
        assert_eq!(got.no_source[0].reason, "no-verdict-event-found");
    }

    #[test]
    fn s2_build_inputs_unparseable_source_verdict_is_no_source() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut c = lc("lc-c", "文本", "u");
        c.source_verdict = "garbage".into();
        let got = build_inputs(&[c], dir.path());
        assert!(got.items.is_empty());
        assert_eq!(got.no_source.len(), 1);
        assert_eq!(got.no_source[0].reason, "source-verdict-unparseable");
    }

    #[test]
    fn s2_build_inputs_text_mention_is_not_a_hit() {
        // 反查按 delegate.verdict 事件筛，**不按文本命中**：会话里只有文本提到 unit。
        let dir = tempfile::tempdir().expect("tmp");
        let store = crate::session::SessionStore::open(dir.path(), None).expect("开库");
        store.create_session_with_id("s-2", "t").expect("建会话");
        store
            .append_message("s-2", Role::User, "sub-10-1 这个单元失败了")
            .expect("msg");
        let cs = vec![lc("lc-d", "文本", "sub-10-1")];
        let got = build_inputs(&cs, dir.path());
        assert!(got.items.is_empty(), "文本命中不算，必须 verdict 事件");
        assert_eq!(got.no_source.len(), 1);
    }

    #[test]
    fn s2_build_inputs_multiple_sessions_all_sent() {
        // Q2=2A：命中多个会话 ⇒ 全部送模型（不任选）
        let dir = tempfile::tempdir().expect("tmp");
        session_with_verdict(dir.path(), "s-a", "sub-7");
        session_with_verdict(dir.path(), "s-b", "sub-7");
        let cs = vec![lc("lc-e", "文本", "sub-7")];
        let got = build_inputs(&cs, dir.path());
        assert_eq!(got.items.len(), 1);
        let t = &got.items[0].transcript;
        assert_eq!(t.matches("delegate.verdict").count(), 2, "两个会话的 verdict 都进摘录");
    }

    #[test]
    fn s2_plan_and_commit_keep_rewrite_drop() {
        let cs = vec![
            lc("lc-1", "旧文本", "u1"),
            lc("lc-2", "要删的", "u2"),
            lc("lc-3", "原样保留", "u3"),
        ];
        let verdicts = vec![
            DreamVerdict {
                id: "lc-1".into(),
                action: DreamAction::Rewrite,
                text: Some("新文本".into()),
                reason: "r".into(),
            },
            DreamVerdict {
                id: "lc-2".into(),
                action: DreamAction::Drop,
                text: None,
                reason: "r".into(),
            },
            DreamVerdict {
                id: "lc-3".into(),
                action: DreamAction::Keep,
                text: None,
                reason: "r".into(),
            },
        ];
        let mut srcs = std::collections::BTreeMap::new();
        srcs.insert("lc-1".to_string(), vec!["s-1".to_string()]);
        let plan = plan_apply(&cs, &verdicts, &srcs);
        assert_eq!(plan.len(), 3);
        assert_eq!(plan[0].before, "旧文本");
        assert_eq!(plan[0].after, "新文本");
        assert_eq!(plan[0].session_id.as_deref(), Some("s-1"));
        assert_eq!(plan[1].after, "要删的", "drop 不改文本（after = before）");
        assert!(plan[2].session_id.is_none());

        let mut store = crate::agent::learning_edge::ConstraintStore::in_memory();
        for c in &cs {
            store.learn(c.clone()).expect("learn");
        }
        assert_eq!(commit_plan(&mut store, &plan), 2, "rewrite + drop 计数");
        assert_eq!(store.len(), 2);
        assert_eq!(store.get("lc-1").expect("在").text, "新文本");
        assert!(store.get("lc-2").is_none());
        assert_eq!(store.get("lc-3").expect("在").text, "原样保留");
        // 改写保留原 id（D11/决策 3A）
        assert!(store.get("lc-1").is_some(), "id 不变");
    }

    #[test]
    fn s2_compact_timestamp_matches_known_values() {
        assert_eq!(compact_timestamp_utc(0), "19700101-000000");
        assert_eq!(compact_timestamp_utc(1_797_474_466_385), "20261217-022746");
        assert_eq!(
            compact_timestamp_utc(1_797_474_466_385).len(),
            15,
            "YYYYMMDD-HHMMSS 定长"
        );
    }

    #[test]
    fn s2_persist_backs_up_before_write_and_applies() {
        let dir = tempfile::tempdir().expect("tmp");
        let sessions = dir.path().join("sessions");
        std::fs::create_dir_all(&sessions).expect("mkdir");
        session_with_verdict(&sessions, "s-1", "sub-10-1");

        let store_path = dir.path().join("constraints.json");
        let mut store = crate::agent::learning_edge::ConstraintStore::open(store_path.clone())
            .expect("open");
        store
            .learn(lc("lc-1", "旧文本", "sub-10-1"))
            .expect("learn");
        store.save().expect("save");
        let before_bytes = std::fs::read(&store_path).expect("read");

        let plan = vec![AppliedItem {
            id: "lc-1".into(),
            action: DreamAction::Rewrite,
            before: "旧文本".into(),
            after: "新文本".into(),
            session_id: Some("s-1".into()),
        }];
        let (bak, warnings) = persist(&mut store, &plan, &sessions, 1_700_000_000_000).expect("persist");
        assert!(warnings.is_empty(), "{warnings:?}");
        let bak = bak.expect("应有备份");
        assert!(bak.exists(), "备份必须存在");
        assert!(
            bak.to_string_lossy()
                .ends_with(&format!(".bak-{}", compact_timestamp_utc(1_700_000_000_000))),
            "{bak:?}"
        );
        assert_eq!(
            std::fs::read(&bak).expect("read bak"),
            before_bytes,
            "备份 = 写前内容"
        );
        let after = std::fs::read_to_string(&store_path).expect("read");
        assert!(after.contains("新文本"));
        assert!(!after.contains("旧文本"));
        assert_ne!(std::fs::read(&store_path).expect("read"), before_bytes);

        // reviewed 事件落到了来源会话
        let j = crate::session::SessionJournal::open(sessions.join("s-1.jsonl")).expect("开 journal");
        let reviewed = j
            .events()
            .into_iter()
            .filter(|e| e.kind == "constraint.lifecycle" && e.payload["action"] == "reviewed")
            .count();
        assert_eq!(reviewed, 1, "来源会话应有 reviewed 事件");
        assert_eq!(
            j.events()
                .iter()
                .find(|e| e.kind == "constraint.lifecycle")
                .expect("event")
                .payload["id"],
            "lc-1"
        );
    }

    #[test]
    fn s2_persist_in_memory_store_is_error() {
        let mut store = crate::agent::learning_edge::ConstraintStore::in_memory();
        let err = persist(&mut store, &[], std::path::Path::new("."), 1).expect_err("应报错");
        assert!(matches!(err, DreamPersistError::NoStorePath));
    }

    #[test]
    fn s2_persist_without_apply_leaves_file_untouched() {
        // 「不 apply 时文件字节级不变」——由调用方不调 persist 保证；
        // 这里验证 plan_apply 本身不改库（只读）。
        let cs = vec![lc("lc-1", "旧文本", "u1")];
        let verdicts = vec![DreamVerdict {
            id: "lc-1".into(),
            action: DreamAction::Drop,
            text: None,
            reason: "r".into(),
        }];
        let _ = plan_apply(&cs, &verdicts, &std::collections::BTreeMap::new());
        assert_eq!(cs.len(), 1, "plan 不改输入");
        assert_eq!(cs[0].text, "旧文本");
    }

    #[test]
    fn s2_persist_no_source_item_gets_no_event() {
        let dir = tempfile::tempdir().expect("tmp");
        let sessions = dir.path().join("sessions");
        std::fs::create_dir_all(&sessions).expect("mkdir");
        session_with_verdict(&sessions, "s-1", "sub-10-1");
        let store_path = dir.path().join("constraints.json");
        let mut store = crate::agent::learning_edge::ConstraintStore::open(store_path).expect("open");
        store.learn(lc("lc-1", "旧文本", "sub-10-1")).expect("learn");
        store.save().expect("save");
        let plan = vec![AppliedItem {
            id: "lc-1".into(),
            action: DreamAction::Keep,
            before: "旧文本".into(),
            after: "旧文本".into(),
            session_id: None,
        }];
        let (_bak, warnings) = persist(&mut store, &plan, &sessions, 1).expect("persist");
        assert!(warnings.is_empty());
        let j = crate::session::SessionJournal::open(sessions.join("s-1.jsonl")).expect("开 journal");
        assert!(
            j.events().iter().all(|e| e.kind != "constraint.lifecycle"),
            "无来源 ⇒ 不写 reviewed 事件"
        );
    }
}
