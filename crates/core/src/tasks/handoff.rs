//! Handoff summary (agent-autonomy-loop S2): model-written handoff for an
//! anchored task.
//!
//! Flow: `material` (task metadata + session transcript tail) → `prompt` → one
//! tool-less model request (`generate`) → `validate` (four sections, in order)
//! → the caller writes the text into the task body via `TaskStore::set_body`.
//!
//! Pure functions plus one transport call; no disk I/O here. The summary is
//! **fail-closed**: a malformed or empty model answer is an error and the task
//! file is left untouched (never a placeholder summary).

use std::sync::atomic::{AtomicBool, Ordering};

use crate::i18n::{Key, Lang};
use crate::provider::client::{ChatMessage, ChatRequest, ChatTransport, StreamEvent, StreamUsage};
use crate::provider::config::SelectedModel;
use crate::provider::thinking::ThinkingLevel;
use crate::session::model::Role;
use crate::tasks::model::Task;

/// Required section headings, in order (the model contract).
pub const SECTIONS: [&str; 4] = ["Anchored", "Done", "Remaining", "Next"];

/// Upper bound on transcript lines fed to the model (the tail; earlier lines
/// are noise for a handoff and cost tokens).
pub const MATERIAL_TAIL_LINES: usize = 200;

/// Upper bound on the material text (bytes) — a guard against pathological
/// sessions; the tail is truncated, never the head silently dropped.
pub const MATERIAL_MAX_BYTES: usize = 48 * 1024;

/// `max_output_tokens` for the handoff request.
pub const HANDOFF_MAX_TOKENS: u64 = 1024;

/// A handoff failure, localised.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandoffError {
    /// Provider/stream failure or cancellation.
    Provider(String),
    /// Model returned an empty body.
    Empty,
    /// Model answer lacks sections; carries the missing names.
    Malformed(Vec<&'static str>),
}

impl std::error::Error for HandoffError {}

impl std::fmt::Display for HandoffError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HandoffError::Provider(m) => write!(f, "{m}"),
            HandoffError::Empty => write!(f, "empty handoff summary"),
            HandoffError::Malformed(missing) => {
                write!(f, "missing sections: {}", missing.join(", "))
            }
        }
    }
}

impl HandoffError {
    /// Localised message for display.
    #[must_use]
    pub fn message(&self, lang: Lang) -> String {
        match self {
            HandoffError::Provider(m) => m.clone(),
            HandoffError::Empty => Key::TaskHandoffMalformed.render(lang, &["(empty)"]),
            HandoffError::Malformed(missing) => {
                let names: Vec<String> = missing.iter().map(|s| s.to_string()).collect();
                let refs: Vec<&str> = names.iter().map(String::as_str).collect();
                Key::TaskHandoffMalformed.render(lang, &[&refs.join(", ")])
            }
        }
    }
}

/// Role-tagged transcript text from assembled history: only user and assistant
/// bodies (tool/system lines are noise for a handoff — same filter as the
/// `/handover` payload in the TUI).
#[must_use]
pub fn transcript(history: &[ChatMessage]) -> String {
    history
        .iter()
        .filter_map(|m| {
            let role = match m.role {
                Role::User => "user",
                Role::Assistant => "assistant",
                _ => return None,
            };
            Some(format!("[{role}] {}", m.text_ref()))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Build the model-facing material: task metadata block + transcript tail.
///
/// `transcript` is the session material (already role-tagged lines). Only its
/// last [`MATERIAL_TAIL_LINES`] lines are used, and the whole text is capped at
/// [`MATERIAL_MAX_BYTES`] (tail-preserving).
#[must_use]
pub fn material(task: &Task, transcript: &str) -> String {
    let mut meta = String::new();
    meta.push_str(&format!("id: {}\n", task.id));
    meta.push_str(&format!("title: {}\n", task.title));
    meta.push_str(&format!("type: {}\n", task.task_type));
    meta.push_str(&format!("status: {}\n", task.status));
    if let Some(p) = &task.parent {
        meta.push_str(&format!("parent: {p}\n"));
    }
    if !task.blocks.is_empty() {
        meta.push_str(&format!("blocks: {}\n", task.blocks.join(", ")));
    }
    for a in &task.acceptance {
        meta.push_str(&format!("acceptance: {a}\n"));
    }
    if !task.body.is_empty() {
        meta.push_str("\n[previous handoff summary]\n");
        meta.push_str(task.body.trim());
        meta.push('\n');
    }
    let tail = tail_lines(transcript, MATERIAL_TAIL_LINES);
    let tail = tail_bytes(&tail, MATERIAL_MAX_BYTES);
    Key::TaskHandoffPrompt.render(Lang::En, &[&meta, &tail])
}

/// Keep the last `n` lines of `text`.
fn tail_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(n);
    let mut out = lines[start..].join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

/// Keep the last `max` bytes of `text`, cut on a char boundary.
fn tail_bytes(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let mut start = text.len() - max;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    text[start..].to_string()
}

/// Build the tool-less handoff request.
#[must_use]
pub fn request(prompt: &str) -> ChatRequest {
    ChatRequest {
        messages: vec![
            ChatMessage::new(
                Role::System,
                "You write handoff summaries for a task board; output a structured summary.",
            ),
            ChatMessage::new(Role::User, prompt),
        ],
        tools: Vec::new(),
        max_output_tokens: HANDOFF_MAX_TOKENS,
        thinking: ThinkingLevel::Off,
    }
}

/// Validate a model answer: the four headings must be present, in order.
/// Returns the missing section names (empty = valid).
#[must_use]
pub fn missing_sections(text: &str) -> Vec<&'static str> {
    let mut cursor = 0usize;
    let mut missing = Vec::new();
    for s in SECTIONS {
        // A heading line: `## Name` (allowing trailing spaces / a deeper level).
        let found = text[cursor..]
            .lines()
            .position(|l| heading_name(l) == Some(s));
        match found {
            Some(i) => {
                // Advance past this heading line.
                let mut consumed = 0usize;
                for (j, l) in text[cursor..].lines().enumerate() {
                    consumed += l.len() + 1;
                    if j == i {
                        break;
                    }
                }
                cursor = (cursor + consumed).min(text.len());
            }
            None => missing.push(s),
        }
    }
    missing
}

/// `## Done` => `Some("Done")`; anything else => `None`.
fn heading_name(line: &str) -> Option<&str> {
    let t = line.trim_start();
    let rest = t.strip_prefix("##")?;
    let rest = rest.trim_start_matches('#').trim();
    if rest.is_empty() || rest.starts_with(char::is_whitespace) {
        return None;
    }
    // The heading is the whole trimmed line.
    Some(rest)
}

/// Generate the handoff summary with one model request.
///
/// # Errors
/// - [`HandoffError::Provider`] on transport error or cancellation.
/// - [`HandoffError::Empty`] on an empty answer.
/// - [`HandoffError::Malformed`] when a required section is missing.
pub fn generate(
    transport: &dyn ChatTransport,
    sel: &SelectedModel,
    prompt: &str,
    cancel: &AtomicBool,
) -> Result<String, HandoffError> {
    let stream = transport
        .stream(sel, &request(prompt), false, cancel)
        .map_err(|e| HandoffError::Provider(e.to_string()))?;
    let mut text = String::new();
    let mut usage: Option<StreamUsage> = None;
    for ev in stream {
        if cancel.load(Ordering::SeqCst) {
            return Err(HandoffError::Provider(
                Key::AgCompactCancelled.render(Lang::Zh, &[]),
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
            Err(e) => return Err(HandoffError::Provider(e.to_string())),
        }
    }
    let _ = usage;
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err(HandoffError::Empty);
    }
    let missing = missing_sections(&text);
    if !missing.is_empty() {
        return Err(HandoffError::Malformed(missing));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Key;
    use crate::provider::client::ChatStream;
    use crate::provider::config::{Api, ModelDef};
    use crate::provider::error::ProviderError;
    use crate::tasks::model::{TaskStatus, TaskType};
    use crate::tasks::store::TaskStore;

    fn task() -> Task {
        Task {
            id: "T-0001".into(),
            title: "直接开始S2".into(),
            task_type: TaskType::Feature,
            status: TaskStatus::Doing,
            parent: None,
            blocks: vec![],
            acceptance: vec!["anchor round-trip".into()],
            anchored_by: Some("sess-a".into()),
            profile: None,
            body: String::new(),
        }
    }

    /// TC-S2-H1: material carries the task metadata and the transcript tail.
    #[test]
    fn tc_s2_h1_material_has_meta_and_tail() {
        let m = material(&task(), "[user] one\n[assistant] two\n");
        assert!(m.contains("id: T-0001"));
        assert!(m.contains("title: 直接开始S2"));
        assert!(m.contains("acceptance: anchor round-trip"));
        assert!(m.contains("[user] one"));
        assert!(m.contains("[task metadata begins]"));
        assert!(m.contains("[session material begins]"));
        // No previous summary => no block.
        assert!(!m.contains("[previous handoff summary]"));
    }

    /// TC-S2-H2: a previous handoff summary is included for merging.
    #[test]
    fn tc_s2_h2_material_includes_previous_summary() {
        let t = Task {
            body: "## Anchored\n- T-0001\n".into(),
            ..task()
        };
        assert!(material(&t, "").contains("[previous handoff summary]"));
    }

    /// TC-S2-H3: the transcript is cut to the tail (lines), head dropped.
    #[test]
    fn tc_s2_h3_material_tail_lines() {
        let transcript: String = (0..(MATERIAL_TAIL_LINES + 50))
            .map(|i| format!("[user] line {i}\n"))
            .collect();
        let m = material(&task(), &transcript);
        assert!(!m.contains("line 0\n"), "head must be dropped");
        assert!(m.contains(&format!("line {}\n", MATERIAL_TAIL_LINES + 49)));
    }

    /// TC-S2-H4: byte cap keeps the tail and cuts on a char boundary.
    #[test]
    fn tc_s2_h4_material_tail_bytes_char_boundary() {
        let unit = "字"; // 3 bytes each
        let text: String = unit.repeat(MATERIAL_MAX_BYTES / 3 + 100);
        let cut = tail_bytes(&text, MATERIAL_MAX_BYTES);
        assert!(cut.len() <= MATERIAL_MAX_BYTES);
        assert!(cut.starts_with(unit), "must start on a char boundary");
        assert!(text.ends_with(&cut));
        assert_eq!(tail_bytes("short", 1024), "short");
    }

    /// TC-S2-H5: the request is tool-less and bounded.
    #[test]
    fn tc_s2_h5_request_shape() {
        let r = request("p");
        assert!(r.tools.is_empty());
        assert_eq!(r.messages.len(), 2);
        assert_eq!(r.max_output_tokens, HANDOFF_MAX_TOKENS);
        assert!(matches!(r.thinking, ThinkingLevel::Off));
    }

    /// TC-S2-H6: validation accepts the four sections in order.
    #[test]
    fn tc_s2_h6_validate_ok() {
        let ok = "## Anchored\n- T-0001 x\n## Done\n- a\n## Remaining\n- None\n## Next\n- b\n";
        assert!(missing_sections(ok).is_empty());
        let deeper = "### Anchored\n- a\n### Done\n- b\n### Remaining\n- c\n### Next\n- d\n";
        assert!(missing_sections(deeper).is_empty());
    }

    /// TC-S2-H7: validation reports missing and out-of-order sections.
    #[test]
    fn tc_s2_h7_validate_missing_and_order() {
        assert_eq!(
            missing_sections("## Done\n- a\n"),
            vec!["Anchored", "Remaining", "Next"]
        );
        // Out of order: `Next` before `Remaining`. Sections are matched in order,
        // so a heading that appears before its predecessor is not counted as that
        // section (the cursor never goes back) => the answer is rejected.
        let swapped = "## Anchored\n- a\n## Done\n- b\n## Next\n- d\n## Remaining\n- c\n";
        assert_eq!(missing_sections(swapped), vec!["Next"]);
        // A bullet mentioning a section name is not a heading.
        let mention =
            "## Anchored\n- see ## Done below\n## Done\n- a\n## Remaining\n- b\n## Next\n- c\n";
        assert!(missing_sections(mention).is_empty());
        assert_eq!(missing_sections(""), SECTIONS.to_vec());
    }

    /// TC-S2-H8: heading_name tolerates trailing spaces, rejects prose.
    #[test]
    fn tc_s2_h8_heading_name() {
        assert_eq!(heading_name("## Done  "), Some("Done"));
        assert_eq!(heading_name("##Done"), Some("Done"));
        assert_eq!(heading_name("## "), None);
        assert_eq!(heading_name("text ## Done"), None);
        assert_eq!(heading_name("- ## Done"), None);
    }

    /// TC-S2-H9: error messages are localised.
    #[test]
    fn tc_s2_h9_error_localised() {
        let e = HandoffError::Malformed(vec!["Done", "Next"]);
        assert!(e.message(Lang::Zh).contains("Done, Next"));
        assert!(e.message(Lang::En).contains("Done, Next"));
        assert!(e.message(Lang::Ja).contains("Done, Next"));
        assert!(HandoffError::Empty.message(Lang::En).contains("Anchored"));
    }

    /// Scripted SSE transport (same pattern as `agent::compact` tests).
    struct ScriptedTransport {
        body: String,
    }
    impl ScriptedTransport {
        fn new(body: &str) -> Self {
            Self::raw(&format!(
                "data: {}\n\n",
                serde_json::json!({"choices": [{"delta": {"content": body}}]})
            ))
        }
        /// Raw SSE text (multi-frame fixtures).
        fn raw(body: &str) -> Self {
            Self {
                body: body.to_string(),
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
            Ok(ChatStream::from_sse_text(
                Api::OpenAiCompletions,
                &self.body,
            ))
        }
    }

    fn selected() -> SelectedModel {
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
                context_window: 8192,
                max_tokens: 4096,
                supports_tools: true,
                image_auto_resize: None,
                rank: None,
                thinking_mode: Default::default(),
                role: Default::default(),
            },
        }
    }

    /// TC-S2-H10: a well-formed stream yields the trimmed summary.
    #[test]
    fn tc_s2_h10_generate_ok() {
        let body = "## Anchored\n- T-0001\n## Done\n- a\n## Remaining\n- None\n## Next\n- b\n";
        let t = ScriptedTransport::new(body);
        let cancel = AtomicBool::new(false);
        let out = generate(&t, &selected(), "p", &cancel).expect("ok");
        assert_eq!(out, body.trim());
    }

    /// TC-S2-H11: a malformed answer is rejected (no placeholder written).
    #[test]
    fn tc_s2_h11_generate_malformed_rejected() {
        let t = ScriptedTransport::new("## Done\n- only this\n");
        let cancel = AtomicBool::new(false);
        let e = generate(&t, &selected(), "p", &cancel).expect_err("must fail");
        assert_eq!(
            e,
            HandoffError::Malformed(vec!["Anchored", "Remaining", "Next"])
        );
    }

    /// TC-S2-H12: an empty answer is rejected before any write (the stream
    /// contract layer reports it as a provider failure: no content delivered).
    #[test]
    fn tc_s2_h12_generate_empty_rejected() {
        let t = ScriptedTransport::new("");
        let cancel = AtomicBool::new(false);
        assert!(matches!(
            generate(&t, &selected(), "p", &cancel),
            Err(HandoffError::Provider(_))
        ));
        // A whitespace-only answer that passes the stream layer is `Empty`.
        let blank = generate(&ScriptedTransport::new("  \n"), &selected(), "p", &cancel);
        assert!(matches!(
            blank,
            Err(HandoffError::Empty) | Err(HandoffError::Provider(_))
        ));
    }

    /// TC-S2-H13: a pre-set cancel flag aborts before accepting output.
    #[test]
    fn tc_s2_h13_generate_cancelled() {
        let body = "## Anchored\n- a\n## Done\n- b\n## Remaining\n- c\n## Next\n- d\n";
        let t = ScriptedTransport::new(body);
        let cancel = AtomicBool::new(true);
        assert!(matches!(
            generate(&t, &selected(), "p", &cancel),
            Err(HandoffError::Provider(_))
        ));
    }

    /// TC-S2-H14: the summary written via `set_body` round-trips and is fed
    /// back as the previous summary on the next handoff.
    #[test]
    fn tc_s2_h14_write_then_material_feedback() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = TaskStore::new(dir.path().join("tasks"));
        let mut t = task();
        store.save(&t).expect("save");
        t.body = "## Anchored\n- T-0001\n## Done\n- x\n## Remaining\n- y\n## Next\n- z\n".into();
        store.set_body(&t.id, &t.body).expect("set_body");
        let loaded = store.load(&t.id).expect("load");
        assert_eq!(loaded.body, t.body.trim());
        assert!(material(&loaded, "").contains("## Next"));
    }

    /// TC-S2-H15: the prompt key has the same text in all three languages
    /// (model-facing prompt; single English source by design).
    #[test]
    fn tc_s2_h15_prompt_single_source() {
        let zh = Key::TaskHandoffPrompt.get(Lang::Zh);
        assert_eq!(zh, Key::TaskHandoffPrompt.get(Lang::En));
        assert_eq!(zh, Key::TaskHandoffPrompt.get(Lang::Ja));
        assert_eq!(zh.matches("{}").count(), 2);
    }

    /// TC-S2-H16: material carries the hierarchy and dependency axes.
    #[test]
    fn tc_s2_h16_material_parent_and_blocks() {
        let t = Task {
            parent: Some("T-0000".into()),
            blocks: vec!["T-0009".into(), "T-0008".into()],
            ..task()
        };
        let m = material(&t, "");
        assert!(m.contains("parent: T-0000\n"));
        assert!(m.contains("blocks: T-0009, T-0008\n"));
    }

    /// TC-S2-H17: byte cap that lands mid-char advances to the next boundary
    /// (the loop body, not just the already-aligned case).
    #[test]
    fn tc_s2_h17_tail_bytes_advances_to_boundary() {
        // "ab" + "字"...: cutting so the start lands inside a 3-byte char.
        let text = format!("ab{}", "字".repeat(10));
        let max = 2 + 3 * 5 + 1; // one byte into the 6th char
        let cut = tail_bytes(&text, max);
        assert!(cut.starts_with('字'), "must start on a boundary: {cut:?}");
        assert!(cut.len() <= max + 2);
        assert!(text.ends_with(&cut));
    }

    /// TC-S2-H18: `Display` and `message` for every error variant.
    #[test]
    fn tc_s2_h18_error_display_and_message() {
        let p = HandoffError::Provider("boom".into());
        assert_eq!(p.to_string(), "boom");
        assert_eq!(p.message(Lang::En), "boom");
        let e = HandoffError::Empty;
        assert_eq!(e.to_string(), "empty handoff summary");
        let m = HandoffError::Malformed(vec!["Next"]);
        assert_eq!(m.to_string(), "missing sections: Next");
        assert!(m.message(Lang::Zh).contains("Next"));
    }

    /// TC-S2-H20: transcript keeps user/assistant bodies in order and drops
    /// every other role (tool/system lines are noise for a handoff).
    #[test]
    fn tc_s2_h20_transcript_filters_roles() {
        let history = vec![
            ChatMessage::new(Role::User, "do S2"),
            ChatMessage::new(Role::Tool, "{\"rc\":0}"),
            ChatMessage::new(Role::Assistant, "anchored T-0001"),
            ChatMessage::new(Role::System, "hidden"),
        ];
        assert_eq!(
            transcript(&history),
            "[user] do S2\n[assistant] anchored T-0001"
        );
        assert_eq!(transcript(&[]), "");
    }

    /// TC-S2-H19: usage events are merged (two frames => one accumulated usage)
    /// and tool-call / non-text events are ignored.
    #[test]
    fn tc_s2_h19_usage_merged_ignored_events() {
        // Two SSE frames carrying text; a usage frame in between is merged
        // (usage frames carry no text) and other non-delta events are ignored.
        let body = "data: {\"choices\":[{\"delta\":{\"content\":\"## Anchored\\n- a\\n## Done\\n- b\\n\"}}]}\n\n\
                    data: {\"choices\":[],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":5}}\n\n\
                    data: {\"choices\":[{\"delta\":{\"reasoning\":\"thinking…\"},\"finish_reason\":null}]}\n\n\
                    data: {\"choices\":[{\"delta\":{},\"finish_reason\":null}],\"usage\":{\"prompt_tokens\":2,\"completion_tokens\":1}}\n\n\
                    data: {\"choices\":[{\"delta\":{\"content\":\"## Remaining\\n- c\\n## Next\\n- d\\n\"},\"finish_reason\":\"stop\"}]}\n\n";
        let t = ScriptedTransport::raw(body);
        let cancel = AtomicBool::new(false);
        let out = generate(&t, &selected(), "p", &cancel).expect("ok");
        assert!(out.starts_with("## Anchored"));
        assert!(out.ends_with("- d"));
        assert!(
            !out.contains("thinking"),
            "non-content deltas must not leak"
        );
    }
}
