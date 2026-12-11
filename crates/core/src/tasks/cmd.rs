//! `/task` command argument parsing (agent-autonomy-loop S1 increment; S2 adds
//! `anchor` / `unanchor` / `handoff` / `resume`).
//!
//! Pure logic, no I/O: turns the raw argument string of `/task ...` into a
//! typed request. The store stays the only I/O surface.
//!
//! Shapes:
//! - `/task new <title> [--type feature|bug|chore|spike] [--parent T-0001]
//!   [--acceptance a, b]`
//! - `/task status <id> <status>`
//! - `/task anchor <id>` / `/task unanchor <id>` (S2; the acting session is
//!   supplied by the caller at run time, not parsed from the text)
//! - `/task handoff` (S2; model-written summary for the session's anchored task)
//! - `/task resume` (S2; continue the latest anchored task from the board)
//!
//! The title is the free text before the first option token. Option values
//! are comma-separated inline lists, mirroring the frontmatter format, so an
//! acceptance item can not itself contain an ASCII comma.

use crate::tasks::model::{TaskStatus, TaskType};

/// A parsed `/task` request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskRequest {
    /// Create a task.
    New {
        title: String,
        task_type: TaskType,
        parent: Option<String>,
        acceptance: Vec<String>,
    },
    /// Move a task to a new status.
    Status { id: String, to: TaskStatus },
    /// Anchor a task to the acting session (S2).
    Anchor { id: String },
    /// Remove the anchoring of a task (S2; only the anchoring session may).
    Unanchor { id: String },
    /// Write a model-generated handoff summary for the anchored task (S2).
    Handoff,
    /// Continue the latest anchored task from the board (S2).
    Resume,
    /// Render the whole board.
    List,
}

/// A parse failure, localised to the offending token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CmdError {
    pub message: String,
}

impl CmdError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::error::Error for CmdError {}

impl std::fmt::Display for CmdError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// Split a comma-separated list; empty segments dropped.
fn split_list(v: &str) -> Vec<String> {
    v.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// True for tokens that introduce an option in `new`.
fn is_option(tok: &str) -> bool {
    matches!(tok, "--type" | "--parent" | "--acceptance")
}

/// Parse the raw argument string (text after the command word `/task`).
pub fn parse_task_request(raw: &str) -> Result<TaskRequest, CmdError> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(TaskRequest::List);
    }
    let (sub, rest) = raw.split_once(char::is_whitespace).unwrap_or((raw, ""));
    match sub {
        "new" => parse_new(rest),
        "status" => parse_status(rest),
        "anchor" => parse_id_only("anchor", rest),
        "unanchor" => parse_id_only("unanchor", rest),
        "handoff" => {
            if rest.trim().is_empty() {
                Ok(TaskRequest::Handoff)
            } else {
                Err(CmdError::new("handoff takes no arguments"))
            }
        }
        "resume" => {
            if rest.trim().is_empty() {
                Ok(TaskRequest::Resume)
            } else {
                Err(CmdError::new("resume takes no arguments"))
            }
        }
        "list" => Ok(TaskRequest::List),
        other => Err(CmdError::new(format!("unknown subcommand: {other}"))),
    }
}

/// `<sub> <id>` and nothing else.
fn parse_id_only(sub: &str, rest: &str) -> Result<TaskRequest, CmdError> {
    let mut toks = rest.split_whitespace();
    let id = toks
        .next()
        .ok_or_else(|| CmdError::new(format!("{sub}: missing id")))?;
    if toks.next().is_some() {
        return Err(CmdError::new(format!("{sub}: too many arguments")));
    }
    Ok(if sub == "anchor" {
        TaskRequest::Anchor { id: id.to_string() }
    } else {
        TaskRequest::Unanchor { id: id.to_string() }
    })
}

fn parse_new(rest: &str) -> Result<TaskRequest, CmdError> {
    // Walk tokens; the title is everything before the first option token.
    let mut title_parts: Vec<&str> = Vec::new();
    let mut task_type: Option<TaskType> = None;
    let mut parent: Option<Option<String>> = None;
    let mut acceptance: Option<Vec<String>> = None;
    // Option values extend up to the next option token (decided rule:
    // comma-separated, identical to the frontmatter format).
    let mut toks = rest.split_whitespace().peekable();
    while let Some(tok) = toks.next() {
        if !is_option(tok) {
            title_parts.push(tok);
            continue;
        }
        let mut values: Vec<&str> = Vec::new();
        while let Some(next) = toks.peek() {
            if is_option(next) {
                break;
            }
            values.push(toks.next().expect("peeked"));
        }
        if values.is_empty() {
            return Err(CmdError::new(format!("dangling option: {tok}")));
        }
        match tok {
            "--type" => {
                let value = values.join(" ");
                match TaskType::parse(&value) {
                    Some(t) => task_type = Some(t),
                    None => return Err(CmdError::new(format!("bad --type: {value}"))),
                }
            }
            "--parent" => parent = Some(Some(values.join(" "))),
            "--acceptance" => acceptance = Some(split_list(&values.join(" "))),
            _ => unreachable!("guarded by is_option"),
        }
    }
    if title_parts.is_empty() {
        return Err(CmdError::new("missing title"));
    }
    Ok(TaskRequest::New {
        title: title_parts.join(" "),
        task_type: task_type.unwrap_or(TaskType::Feature),
        parent: parent.flatten(),
        acceptance: acceptance.unwrap_or_default(),
    })
}

fn parse_status(rest: &str) -> Result<TaskRequest, CmdError> {
    let mut toks = rest.split_whitespace();
    let id = toks.next().ok_or_else(|| CmdError::new("missing id"))?;
    let status = toks.next().ok_or_else(|| CmdError::new("missing status"))?;
    if toks.next().is_some() {
        return Err(CmdError::new("too many arguments"));
    }
    let to =
        TaskStatus::parse(status).ok_or_else(|| CmdError::new(format!("bad status: {status}")))?;
    Ok(TaskRequest::Status {
        id: id.to_string(),
        to,
    })
}

/// What a `/task` request produced. `Lines` are ready-to-print, already
/// localised; the caller only prints them and maps the variant to an exit code.
#[derive(Debug, PartialEq, Eq)]
pub enum TaskOutcome {
    /// Success. The request was applied to the board.
    Done(Vec<String>),
    /// Failure. Nothing was written. The last line is the error; earlier
    /// lines (if any) are usage hints.
    Failed(Vec<String>),
    /// `handoff` passed its pre-checks: the caller must now generate the
    /// summary (model call) and write it with `write_handoff` (S2). The
    /// acting session is the anchoring session of `id`.
    NeedsHandoff { id: String },
}

/// Execute a parsed `/task` request against `store`.
///
/// Pure orchestration: I/O goes only through `TaskStore`; output is localised
/// lines rather than prints, so both the TUI branch and the `-p` surface share
/// this one implementation. `parse` failures are not handled here; callers
/// render `CmdError` themselves so they can append the usage line.
/// `session` is the acting session id (`None` = no active session). S2
/// requests (`anchor` / `unanchor` / `handoff` / `resume`) need it: `anchor`
/// and `handoff` refuse without one.
pub fn run_request(
    store: &crate::tasks::store::TaskStore,
    request: TaskRequest,
    lang: crate::i18n::Lang,
    session: Option<&str>,
) -> TaskOutcome {
    use crate::i18n::Key;
    match request {
        TaskRequest::List => match store.load_all() {
            Ok(tasks) if tasks.is_empty() => TaskOutcome::Done(vec![
                Key::TaskBoardEmpty.render(lang, &[&store.root().display().to_string()]),
            ]),
            Ok(tasks) => {
                let mut lines = vec![Key::TaskBoardHeader.render(
                    lang,
                    &[
                        &tasks.len().to_string(),
                        &store.root().display().to_string(),
                    ],
                )];
                lines.extend(tasks.iter().map(|t| board_row(t, lang)));
                TaskOutcome::Done(lines)
            }
            Err(e) => TaskOutcome::Failed(vec![
                Key::TaskParseFail.render(lang, &["board", &e.reason_in(lang)]),
            ]),
        },
        TaskRequest::New {
            title,
            task_type,
            parent,
            acceptance,
        } => {
            if let Some(p) = &parent {
                if !crate::tasks::model::is_valid_id(p) {
                    return TaskOutcome::Failed(vec![Key::TaskCmdBadId.render(lang, &[p])]);
                }
                if store.load(p).is_err() {
                    return TaskOutcome::Failed(vec![Key::TaskParentNotFound.render(lang, &[p])]);
                }
            }
            match store.create(&title, task_type, acceptance, parent, Vec::new()) {
                Ok(t) => TaskOutcome::Done(vec![Key::TaskCreated.render(lang, &[&t.id])]),
                Err(e) => TaskOutcome::Failed(vec![e.reason_in(lang)]),
            }
        }
        TaskRequest::Status { id, to } => {
            if !crate::tasks::model::is_valid_id(&id) {
                return TaskOutcome::Failed(vec![Key::TaskCmdBadId.render(lang, &[&id])]);
            }
            match store.set_status(&id, to) {
                Ok(t) => TaskOutcome::Done(vec![
                    Key::TaskStatusSet.render(lang, &[&id, t.status.as_str(), to.as_str()]),
                ]),
                Err(e) => TaskOutcome::Failed(vec![e.reason_in(lang)]),
            }
        }
        TaskRequest::Anchor { id } => {
            if !crate::tasks::model::is_valid_id(&id) {
                return TaskOutcome::Failed(vec![Key::TaskCmdBadId.render(lang, &[&id])]);
            }
            let Some(sid) = session else {
                return TaskOutcome::Failed(vec![Key::TuiNoActive.get(lang).to_string()]);
            };
            match store.anchor(&id, sid) {
                Ok(_) => TaskOutcome::Done(vec![Key::TaskAnchored.render(lang, &[&id, sid])]),
                Err(e) => TaskOutcome::Failed(vec![e.reason_in(lang)]),
            }
        }
        TaskRequest::Unanchor { id } => {
            if !crate::tasks::model::is_valid_id(&id) {
                return TaskOutcome::Failed(vec![Key::TaskCmdBadId.render(lang, &[&id])]);
            }
            let Some(sid) = session else {
                return TaskOutcome::Failed(vec![Key::TuiNoActive.get(lang).to_string()]);
            };
            match store.unanchor(&id, sid) {
                Ok(_) => TaskOutcome::Done(vec![Key::TaskUnanchored.render(lang, &[&id])]),
                Err(e) => TaskOutcome::Failed(vec![e.reason_in(lang)]),
            }
        }
        TaskRequest::Handoff => {
            let Some(sid) = session else {
                return TaskOutcome::Failed(vec![Key::TaskHandoffNoSession.get(lang).to_string()]);
            };
            match store.anchored_of(sid) {
                Ok(Some(t)) => TaskOutcome::NeedsHandoff { id: t.id },
                Ok(None) => TaskOutcome::Failed(vec![Key::TaskNoAnchor.get(lang).to_string()]),
                Err(e) => TaskOutcome::Failed(vec![e.reason_in(lang)]),
            }
        }
        TaskRequest::Resume => {
            let pick = match session {
                // The session's own anchored task first; else the most recently
                // updated anchored task on the board (a fresh session picks up
                // the work another session left behind).
                Some(sid) => store
                    .anchored_of(sid)
                    .ok()
                    .flatten()
                    .or_else(|| latest_anchored(store)),
                None => latest_anchored(store),
            };
            match pick {
                Some(t) => {
                    let mut lines = vec![
                        Key::TaskResumeHeader
                            .render(lang, &[&t.id, t.anchored_by.as_deref().unwrap_or("")]),
                        t.headline(),
                    ];
                    if t.body.is_empty() {
                        lines.push(Key::TaskResumeNoBody.render(lang, &[&t.id]));
                    } else {
                        lines.push(Key::TaskResumeBodyHead.get(lang).to_string());
                        lines.push(t.body.clone());
                    }
                    TaskOutcome::Done(lines)
                }
                None => TaskOutcome::Failed(vec![Key::TaskResumeNone.get(lang).to_string()]),
            }
        }
    }
}

/// One board row: an anchored task gets a `*` marker before its headline
/// (same two-space indent as [`crate::i18n::Key::TaskBoardRow`]).
fn board_row(t: &crate::tasks::model::Task, lang: crate::i18n::Lang) -> String {
    use crate::i18n::Key;
    if t.anchored_by.is_some() {
        Key::TaskBoardRow.render(lang, &[&format!("* {}", t.headline())])
    } else {
        Key::TaskBoardRow.render(lang, &[&t.headline()])
    }
}

/// The anchored, non-terminal task whose file was modified most recently
/// (S2 `resume` for a session that anchors nothing itself).
fn latest_anchored(store: &crate::tasks::store::TaskStore) -> Option<crate::tasks::model::Task> {
    let mut anchored: Vec<(std::time::SystemTime, crate::tasks::model::Task)> = store
        .load_all()
        .ok()?
        .into_iter()
        .filter(|t| t.anchored_by.is_some() && !t.status.is_terminal())
        .filter_map(|t| {
            let modified = std::fs::metadata(store.path_of(&t.id))
                .ok()?
                .modified()
                .ok()?;
            Some((modified, t))
        })
        .collect();
    anchored.sort_by(|a, b| b.0.cmp(&a.0));
    anchored.into_iter().next().map(|(_, t)| t)
}

/// Write a generated handoff summary into the task body and build the
/// success line (S2; called by the TUI / `-p` layers after the model call).
pub fn write_handoff(
    store: &crate::tasks::store::TaskStore,
    id: &str,
    summary: &str,
    lang: crate::i18n::Lang,
) -> TaskOutcome {
    use crate::i18n::Key;
    match store.set_body(id, summary) {
        Ok(t) => TaskOutcome::Done(vec![
            Key::TaskHandoffWritten.render(lang, &[&t.id, &summary.chars().count().to_string()]),
        ]),
        Err(e) => TaskOutcome::Failed(vec![
            Key::TaskHandoffFail.render(lang, &[id, &e.reason_in(lang)]),
        ]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;

    #[test]
    fn tc_new_title_only_defaults() {
        let r = parse_task_request("new add login").expect("parse");
        assert_eq!(
            r,
            TaskRequest::New {
                title: "add login".to_string(),
                task_type: TaskType::Feature,
                parent: None,
                acceptance: vec![],
            }
        );
    }

    #[test]
    fn tc_new_all_options() {
        let r = parse_task_request("new add login --type bug --parent T-0001 --acceptance a, b")
            .expect("parse");
        assert_eq!(
            r,
            TaskRequest::New {
                title: "add login".to_string(),
                task_type: TaskType::Bug,
                parent: Some("T-0001".to_string()),
                acceptance: vec!["a".to_string(), "b".to_string()],
            }
        );
    }

    #[test]
    fn tc_new_bad_type_rejected() {
        let e = parse_task_request("new t --type epic").expect_err("must fail");
        assert!(e.message.contains("epic"), "{e}");
    }

    #[test]
    fn tc_new_missing_title_rejected() {
        assert!(parse_task_request("new").is_err());
        assert!(parse_task_request("new --type bug").is_err());
    }

    #[test]
    fn tc_new_dangling_option_rejected() {
        assert!(parse_task_request("new t --type").is_err());
    }

    #[test]
    fn tc_status_ok() {
        let r = parse_task_request("status T-0001 doing").expect("parse");
        assert_eq!(
            r,
            TaskRequest::Status {
                id: "T-0001".to_string(),
                to: TaskStatus::Doing,
            }
        );
    }

    #[test]
    fn tc_status_bad_inputs() {
        assert!(parse_task_request("status").is_err());
        assert!(parse_task_request("status T-0001").is_err());
        assert!(parse_task_request("status T-0001 open").is_err());
        assert!(parse_task_request("status T-0001 todo extra").is_err());
    }

    #[test]
    fn tc_list_variants() {
        assert_eq!(parse_task_request(""), Ok(TaskRequest::List));
        assert_eq!(parse_task_request("list"), Ok(TaskRequest::List));
    }

    #[test]
    fn tc_new_acceptance_spans_words_until_next_option() {
        let r =
            parse_task_request("new add login --acceptance a, b --parent T-0002").expect("parse");
        assert_eq!(
            r,
            TaskRequest::New {
                title: "add login".to_string(),
                task_type: TaskType::Feature,
                parent: Some("T-0002".to_string()),
                acceptance: vec!["a".to_string(), "b".to_string()],
            }
        );
    }

    #[test]
    fn tc_new_option_last_without_value_rejected() {
        for raw in [
            "new t --type",
            "new t --parent",
            "new t --acceptance",
            "new t --acceptance --type bug",
        ] {
            assert!(parse_task_request(raw).is_err(), "must fail: {raw}");
        }
    }

    #[test]
    fn tc_new_option_before_title_rejected() {
        // The title is the text before the first option token; an option
        // first means there is no title.
        assert!(parse_task_request("new --type bug add login").is_err());
    }

    #[test]
    fn tc_unknown_subcommand_rejected() {
        let e = parse_task_request("delete T-0001").expect_err("must fail");
        assert!(e.message.contains("delete"), "{e}");
    }

    // ---- run_request ----

    fn temp_store() -> (tempfile::TempDir, crate::tasks::store::TaskStore) {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("tasks");
        let store = crate::tasks::store::TaskStore::new(root);
        (dir, store)
    }

    fn lines(o: &TaskOutcome) -> &[String] {
        match o {
            TaskOutcome::Done(l) | TaskOutcome::Failed(l) => l,
            // S2: a pre-check result carries no printable lines.
            TaskOutcome::NeedsHandoff { .. } => &[],
        }
    }

    #[test]
    fn tc_run_list_empty_and_populated() {
        let (_d, store) = temp_store();
        let o = run_request(&store, TaskRequest::List, Lang::En, None);
        assert!(matches!(o, TaskOutcome::Done(_)));
        assert!(lines(&o)[0].contains("empty"), "{o:?}");

        store
            .create("t", TaskType::Feature, vec![], None, vec![])
            .expect("create");
        let o = run_request(&store, TaskRequest::List, Lang::En, None);
        assert!(matches!(o, TaskOutcome::Done(_)));
        assert_eq!(lines(&o).len(), 2, "header + one row");
        assert!(lines(&o)[1].contains("T-0001"), "{o:?}");
    }

    #[test]
    fn tc_run_new_and_status_ok() {
        let (_d, store) = temp_store();
        let o = run_request(
            &store,
            TaskRequest::New {
                title: "add login".into(),
                task_type: TaskType::Bug,
                parent: None,
                acceptance: vec!["works".into()],
            },
            Lang::En,
            None,
        );
        assert!(matches!(o, TaskOutcome::Done(_)));
        assert!(lines(&o)[0].contains("T-0001"), "{o:?}");

        let o = run_request(
            &store,
            TaskRequest::Status {
                id: "T-0001".into(),
                to: TaskStatus::Todo,
            },
            Lang::En,
            None,
        );
        assert!(matches!(o, TaskOutcome::Done(_)), "{o:?}");
    }

    #[test]
    fn tc_run_new_parent_checks() {
        let (_d, store) = temp_store();
        let bad = TaskRequest::New {
            title: "x".into(),
            task_type: TaskType::Feature,
            parent: Some("nope".into()),
            acceptance: vec![],
        };
        let o = run_request(&store, bad, Lang::En, None);
        assert!(matches!(o, TaskOutcome::Failed(_)));

        let missing = TaskRequest::New {
            title: "x".into(),
            task_type: TaskType::Feature,
            parent: Some("T-0007".into()),
            acceptance: vec![],
        };
        let o = run_request(&store, missing, Lang::En, None);
        assert!(matches!(o, TaskOutcome::Failed(_)));
    }

    #[test]
    fn tc_run_status_failures() {
        let (_d, store) = temp_store();
        let bad_id = TaskRequest::Status {
            id: "1".into(),
            to: TaskStatus::Done,
        };
        assert!(matches!(
            run_request(&store, bad_id, Lang::En, None),
            TaskOutcome::Failed(_)
        ));

        let missing = TaskRequest::Status {
            id: "T-0009".into(),
            to: TaskStatus::Done,
        };
        assert!(matches!(
            run_request(&store, missing, Lang::En, None),
            TaskOutcome::Failed(_)
        ));

        store
            .create("t", TaskType::Feature, vec![], None, vec![])
            .expect("create");
        let no_acc = TaskRequest::Status {
            id: "T-0001".into(),
            to: TaskStatus::Todo,
        };
        assert!(matches!(
            run_request(&store, no_acc, Lang::En, None),
            TaskOutcome::Failed(_)
        ));
    }

    #[test]
    fn tc_run_list_board_io_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        // `tasks` exists as a plain file, so reading the board fails.
        let root = dir.path().join("tasks");
        std::fs::write(&root, b"not a dir").expect("write");
        let store = crate::tasks::store::TaskStore::new(root);
        let o = run_request(&store, TaskRequest::List, Lang::En, None);
        assert!(matches!(o, TaskOutcome::Failed(_)), "{o:?}");
    }

    // ---- S2: anchor / unanchor / handoff / resume ----

    /// TC-S2-C1: `anchor` / `unanchor` / `handoff` / `resume` parse; arity enforced.
    #[test]
    fn tc_s2_c1_parse_anchor_family() {
        assert_eq!(
            parse_task_request("anchor T-0001").expect("parse"),
            TaskRequest::Anchor {
                id: "T-0001".into()
            }
        );
        assert_eq!(
            parse_task_request("unanchor T-0002").expect("parse"),
            TaskRequest::Unanchor {
                id: "T-0002".into()
            }
        );
        assert_eq!(
            parse_task_request("handoff").expect("parse"),
            TaskRequest::Handoff
        );
        assert_eq!(
            parse_task_request("resume").expect("parse"),
            TaskRequest::Resume
        );
        for bad in [
            "anchor",
            "anchor T-0001 extra",
            "unanchor",
            "handoff T-0001",
            "resume now",
        ] {
            assert!(parse_task_request(bad).is_err(), "must fail: {bad}");
        }
    }

    /// TC-S2-C2: anchoring writes `anchored_by`; the board row shows the marker.
    #[test]
    fn tc_s2_c2_anchor_writes_and_marks_row() {
        let (_d, store) = temp_store();
        store
            .create("s2", TaskType::Feature, vec!["acc".into()], None, vec![])
            .expect("create");
        let o = run_request(
            &store,
            TaskRequest::Anchor {
                id: "T-0001".into(),
            },
            Lang::En,
            Some("sess-a"),
        );
        assert!(matches!(o, TaskOutcome::Done(_)), "{o:?}");
        assert_eq!(
            store.load("T-0001").expect("load").anchored_by.as_deref(),
            Some("sess-a")
        );
        let o = run_request(&store, TaskRequest::List, Lang::En, None);
        let TaskOutcome::Done(lines) = o else {
            panic!("must succeed")
        };
        assert!(lines[1].contains("* T-0001"), "{lines:?}");
    }

    /// TC-S2-C3 (rule 1): one session anchors at most one task; refuse and
    /// leave the board untouched; unanchor then re-anchor works.
    #[test]
    fn tc_s2_c3_one_task_per_session() {
        let (_d, store) = temp_store();
        store
            .create("a", TaskType::Feature, vec![], None, vec![])
            .expect("c1");
        store
            .create("b", TaskType::Feature, vec![], None, vec![])
            .expect("c2");
        run_request(
            &store,
            TaskRequest::Anchor {
                id: "T-0001".into(),
            },
            Lang::En,
            Some("sess-a"),
        );
        let o = run_request(
            &store,
            TaskRequest::Anchor {
                id: "T-0002".into(),
            },
            Lang::En,
            Some("sess-a"),
        );
        let TaskOutcome::Failed(lines) = o else {
            panic!("must refuse")
        };
        assert!(
            lines[0].contains("T-0001"),
            "names the busy task: {lines:?}"
        );
        assert!(store.load("T-0002").expect("load").anchored_by.is_none());
        // Same pair again is idempotent.
        assert!(matches!(
            run_request(
                &store,
                TaskRequest::Anchor {
                    id: "T-0001".into()
                },
                Lang::En,
                Some("sess-a")
            ),
            TaskOutcome::Done(_)
        ));
        // Unanchor frees the session for the other task.
        assert!(matches!(
            run_request(
                &store,
                TaskRequest::Unanchor {
                    id: "T-0001".into()
                },
                Lang::En,
                Some("sess-a")
            ),
            TaskOutcome::Done(_)
        ));
        assert!(store.load("T-0001").expect("load").anchored_by.is_none());
        assert!(matches!(
            run_request(
                &store,
                TaskRequest::Anchor {
                    id: "T-0002".into()
                },
                Lang::En,
                Some("sess-a")
            ),
            TaskOutcome::Done(_)
        ));
    }

    /// TC-S2-C4 (rule 2): one task is anchored by at most one session; a
    /// stranger can not unanchor it; failures are localised per language.
    #[test]
    fn tc_s2_c4_one_session_per_task() {
        let (_d, store) = temp_store();
        store
            .create("a", TaskType::Feature, vec![], None, vec![])
            .expect("c");
        run_request(
            &store,
            TaskRequest::Anchor {
                id: "T-0001".into(),
            },
            Lang::En,
            Some("sess-a"),
        );
        let o = run_request(
            &store,
            TaskRequest::Anchor {
                id: "T-0001".into(),
            },
            Lang::En,
            Some("sess-b"),
        );
        let TaskOutcome::Failed(en) = o else {
            panic!("must refuse")
        };
        assert!(en[0].contains("sess-a"), "{en:?}");
        let TaskOutcome::Failed(zh) = run_request(
            &store,
            TaskRequest::Anchor {
                id: "T-0001".into(),
            },
            Lang::Zh,
            Some("sess-b"),
        ) else {
            panic!("must refuse")
        };
        assert_ne!(en[0], zh[0], "error must follow the active language");
        // Stranger unanchor refused; owner unanchor succeeds.
        assert!(matches!(
            run_request(
                &store,
                TaskRequest::Unanchor {
                    id: "T-0001".into()
                },
                Lang::En,
                Some("sess-b")
            ),
            TaskOutcome::Failed(_)
        ));
        assert!(matches!(
            run_request(
                &store,
                TaskRequest::Unanchor {
                    id: "T-0001".into()
                },
                Lang::En,
                Some("sess-a")
            ),
            TaskOutcome::Done(_)
        ));
    }

    /// TC-S2-C5: no active session ⇒ anchor / handoff refuse; a `done` task
    /// can not be anchored.
    #[test]
    fn tc_s2_c5_no_session_and_done_task_refused() {
        let (_d, store) = temp_store();
        store
            .create("a", TaskType::Feature, vec!["x".into()], None, vec![])
            .expect("c");
        assert!(matches!(
            run_request(
                &store,
                TaskRequest::Anchor {
                    id: "T-0001".into()
                },
                Lang::En,
                None
            ),
            TaskOutcome::Failed(_)
        ));
        assert!(matches!(
            run_request(&store, TaskRequest::Handoff, Lang::En, None),
            TaskOutcome::Failed(_)
        ));
        store.set_status("T-0001", TaskStatus::Done).expect("done");
        let TaskOutcome::Failed(lines) = run_request(
            &store,
            TaskRequest::Anchor {
                id: "T-0001".into(),
            },
            Lang::En,
            Some("sess-a"),
        ) else {
            panic!("must refuse")
        };
        assert!(lines[0].contains("T-0001"), "{lines:?}");
    }

    /// TC-S2-C6: handoff pre-check yields `NeedsHandoff` for the anchored
    /// task only; `write_handoff` persists the summary into the body.
    #[test]
    fn tc_s2_c6_handoff_precheck_and_write() {
        let (_d, store) = temp_store();
        store
            .create("a", TaskType::Feature, vec![], None, vec![])
            .expect("c");
        assert!(matches!(
            run_request(&store, TaskRequest::Handoff, Lang::En, Some("sess-a")),
            TaskOutcome::Failed(_)
        ));
        run_request(
            &store,
            TaskRequest::Anchor {
                id: "T-0001".into(),
            },
            Lang::En,
            Some("sess-a"),
        );
        assert_eq!(
            run_request(&store, TaskRequest::Handoff, Lang::En, Some("sess-a")),
            TaskOutcome::NeedsHandoff {
                id: "T-0001".into()
            }
        );
        let summary = "## Anchored\n- T-0001 a\n## Done\n- x\n## Remaining\n- y\n## Next\n- z";
        let o = write_handoff(&store, "T-0001", summary, Lang::En);
        assert!(matches!(o, TaskOutcome::Done(_)), "{o:?}");
        assert_eq!(store.load("T-0001").expect("load").body, summary);
        // Missing task: failure names the task, nothing is written.
        assert!(matches!(
            write_handoff(&store, "T-9999", summary, Lang::En),
            TaskOutcome::Failed(_)
        ));
    }

    /// TC-S2-C7: `resume` returns the latest anchored task and its summary;
    /// an unanchored board has nothing to resume.
    #[test]
    fn tc_s2_c7_resume_reads_summary() {
        let (_d, store) = temp_store();
        assert!(matches!(
            run_request(&store, TaskRequest::Resume, Lang::En, None),
            TaskOutcome::Failed(_)
        ));
        store
            .create("a", TaskType::Feature, vec![], None, vec![])
            .expect("c1");
        store
            .create("b", TaskType::Feature, vec![], None, vec![])
            .expect("c2");
        run_request(
            &store,
            TaskRequest::Anchor {
                id: "T-0002".into(),
            },
            Lang::En,
            Some("sess-old"),
        );
        let summary = "## Anchored\n- T-0002 b\n## Done\n- d\n## Remaining\n- r\n## Next\n- n";
        write_handoff(&store, "T-0002", summary, Lang::En);
        // A fresh session (no anchor of its own) resumes the latest anchored task.
        let TaskOutcome::Done(lines) =
            run_request(&store, TaskRequest::Resume, Lang::En, Some("sess-new"))
        else {
            panic!("must succeed")
        };
        assert!(lines[0].contains("T-0002"), "{lines:?}");
        assert!(lines[0].contains("sess-old"), "{lines:?}");
        assert!(lines.contains(&summary.to_string()), "{lines:?}");
        // A session with its own anchor resumes that task (even without a summary).
        store.anchor("T-0001", "sess-mine").expect("anchor");
        let TaskOutcome::Done(lines) =
            run_request(&store, TaskRequest::Resume, Lang::En, Some("sess-mine"))
        else {
            panic!("must succeed")
        };
        assert!(lines[0].contains("T-0001"), "{lines:?}");
        assert!(
            lines.iter().any(|l| l.contains("no handoff summary")),
            "{lines:?}"
        );
    }

    /// TC-S2-C8: S2 error arms — malformed id, anchor failure (stranger),
    /// unanchor failure, handoff board read error; `CmdError` renders.
    #[test]
    fn tc_s2_c8_error_arms() {
        let (_d, store) = temp_store();
        store
            .create("a", TaskType::Feature, vec![], None, vec![])
            .expect("c");
        let bad = |r: TaskRequest| {
            matches!(
                run_request(&store, r, Lang::En, Some("sess-x")),
                TaskOutcome::Failed(_)
            )
        };
        assert!(bad(TaskRequest::Anchor { id: "x".into() }));
        assert!(bad(TaskRequest::Unanchor { id: "x".into() }));
        assert!(bad(TaskRequest::Anchor {
            id: "T-9999".into()
        }));
        assert!(bad(TaskRequest::Unanchor {
            id: "T-9999".into()
        }));
        // Unanchor of an unanchored task succeeds (no-op write).
        assert!(matches!(
            run_request(
                &store,
                TaskRequest::Unanchor {
                    id: "T-0001".into()
                },
                Lang::En,
                Some("sess-x")
            ),
            TaskOutcome::Done(_)
        ));
        let e = CmdError::new("oops");
        assert_eq!(e.to_string(), "oops");
        // `lines()` helper exposes no lines for a pre-check result.
        let nh = TaskOutcome::NeedsHandoff {
            id: "T-0001".into(),
        };
        assert!(lines(&nh).is_empty());
    }

    /// TC-S2-C9: handoff pre-check surfaces a board read error; a store-level
    /// anchor error (bad session id) is localised.
    #[test]
    fn tc_s2_c9_handoff_board_error_and_bad_session() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("tasks");
        std::fs::write(&root, b"not a dir").expect("write");
        let store = crate::tasks::store::TaskStore::new(root);
        assert!(matches!(
            run_request(&store, TaskRequest::Handoff, Lang::En, Some("s")),
            TaskOutcome::Failed(_)
        ));
        // `resume` with an unreadable board reports nothing to resume.
        assert!(matches!(
            run_request(&store, TaskRequest::Resume, Lang::En, Some("s")),
            TaskOutcome::Failed(_)
        ));
        let (_d2, store2) = temp_store();
        store2
            .create("a", TaskType::Feature, vec![], None, vec![])
            .expect("c");
        let e = store2.anchor("T-0001", "has space").expect_err("must fail");
        assert_eq!(e.field, "session");
        assert_ne!(e.reason_in(Lang::Zh), e.reason_in(Lang::En));
    }

    /// TC-S2-C10: residual error arms — `unanchor` without a session, `anchor`
    /// on a missing task, `status` on a missing task (store error surfaced via
    /// `reason_in`), and the two terminal-status names.
    #[test]
    fn tc_s2_c10_residual_error_arms() {
        let (_d, store) = temp_store();
        let failed = |r: TaskRequest, s: Option<&str>| {
            matches!(run_request(&store, r, Lang::En, s), TaskOutcome::Failed(_))
        };
        assert!(failed(
            TaskRequest::Unanchor {
                id: "T-0001".into()
            },
            None
        ));
        assert!(failed(
            TaskRequest::Anchor {
                id: "T-0007".into()
            },
            Some("s")
        ));
        assert!(failed(
            TaskRequest::Status {
                id: "T-0007".into(),
                to: crate::tasks::model::TaskStatus::Doing,
            },
            None
        ));
        assert_eq!(crate::tasks::model::TaskStatus::Blocked.as_str(), "blocked");
        assert_eq!(crate::tasks::model::TaskStatus::Review.as_str(), "review");
        // `Display` of a store error carries `field: reason`.
        let e = store.load("T-0007").expect_err("missing");
        let shown = e.to_string();
        assert!(shown.contains(": "), "field: reason 形态：{shown}");
        assert!(shown.contains("T-0007"), "{shown}");
    }
}
