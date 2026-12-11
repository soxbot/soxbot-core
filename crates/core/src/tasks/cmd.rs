//! `/task` command argument parsing (agent-autonomy-loop S1 increment).
//!
//! Pure logic, no I/O: turns the raw argument string of `/task ...` into a
//! typed request. The store stays the only I/O surface.
//!
//! Shapes:
//! - `/task new <title> [--type feature|bug|chore|spike] [--parent T-0001]
//!   [--acceptance a, b]`
//! - `/task status <id> <status>`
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
        "list" => Ok(TaskRequest::List),
        other => Err(CmdError::new(format!("unknown subcommand: {other}"))),
    }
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
}

/// Execute a parsed `/task` request against `store`.
///
/// Pure orchestration: I/O goes only through `TaskStore`; output is localised
/// lines rather than prints, so both the TUI branch and the `-p` surface share
/// this one implementation. `parse` failures are not handled here; callers
/// render `CmdError` themselves so they can append the usage line.
pub fn run_request(
    store: &crate::tasks::store::TaskStore,
    request: TaskRequest,
    lang: crate::i18n::Lang,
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
                lines.extend(
                    tasks
                        .iter()
                        .map(|t| Key::TaskBoardRow.render(lang, &[&t.headline()])),
                );
                TaskOutcome::Done(lines)
            }
            Err(e) => TaskOutcome::Failed(vec![
                Key::TaskParseFail.render(lang, &["board", &e.to_string()]),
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
                Err(e) => TaskOutcome::Failed(vec![e.to_string()]),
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
                Err(e) => TaskOutcome::Failed(vec![e.to_string()]),
            }
        }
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
        }
    }

    #[test]
    fn tc_run_list_empty_and_populated() {
        let (_d, store) = temp_store();
        let o = run_request(&store, TaskRequest::List, Lang::En);
        assert!(matches!(o, TaskOutcome::Done(_)));
        assert!(lines(&o)[0].contains("empty"), "{o:?}");

        store
            .create("t", TaskType::Feature, vec![], None, vec![])
            .expect("create");
        let o = run_request(&store, TaskRequest::List, Lang::En);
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
        let o = run_request(&store, bad, Lang::En);
        assert!(matches!(o, TaskOutcome::Failed(_)));

        let missing = TaskRequest::New {
            title: "x".into(),
            task_type: TaskType::Feature,
            parent: Some("T-0007".into()),
            acceptance: vec![],
        };
        let o = run_request(&store, missing, Lang::En);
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
            run_request(&store, bad_id, Lang::En),
            TaskOutcome::Failed(_)
        ));

        let missing = TaskRequest::Status {
            id: "T-0009".into(),
            to: TaskStatus::Done,
        };
        assert!(matches!(
            run_request(&store, missing, Lang::En),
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
            run_request(&store, no_acc, Lang::En),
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
        let o = run_request(&store, TaskRequest::List, Lang::En);
        assert!(matches!(o, TaskOutcome::Failed(_)), "{o:?}");
    }
}
