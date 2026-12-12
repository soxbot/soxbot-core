//! Kanban task model (agent-autonomy-loop S1): tri-axis vocab + frontmatter parse/serialise.
//!
//! One file per task (`T-0001.md`). Frontmatter keys: `id`, `title`, `type`,
//! `status`, `parent`, `blocks`, `acceptance`, `anchored_by` (S2). Closed
//! vocabularies (plan Q8=A): type = feature|bug|chore|spike; status =
//! backlog|todo|doing|blocked|review|done.
//! Pure functions; no disk I/O here. Errors use the i18n `Task*` family.

use std::fmt;

use crate::i18n::{Key, Lang};

/// Type axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TaskType {
    Feature,
    Bug,
    Chore,
    Spike,
}

impl TaskType {
    pub const ALL: [TaskType; 4] = [
        TaskType::Feature,
        TaskType::Bug,
        TaskType::Chore,
        TaskType::Spike,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            TaskType::Feature => "feature",
            TaskType::Bug => "bug",
            TaskType::Chore => "chore",
            TaskType::Spike => "spike",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "feature" => Some(TaskType::Feature),
            "bug" => Some(TaskType::Bug),
            "chore" => Some(TaskType::Chore),
            "spike" => Some(TaskType::Spike),
            _ => None,
        }
    }
}

impl fmt::Display for TaskType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Status axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TaskStatus {
    Backlog,
    Todo,
    Doing,
    Blocked,
    Review,
    Done,
}

impl TaskStatus {
    pub const ALL: [TaskStatus; 6] = [
        TaskStatus::Backlog,
        TaskStatus::Todo,
        TaskStatus::Doing,
        TaskStatus::Blocked,
        TaskStatus::Review,
        TaskStatus::Done,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            TaskStatus::Backlog => "backlog",
            TaskStatus::Todo => "todo",
            TaskStatus::Doing => "doing",
            TaskStatus::Blocked => "blocked",
            TaskStatus::Review => "review",
            TaskStatus::Done => "done",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "backlog" => Some(TaskStatus::Backlog),
            "todo" => Some(TaskStatus::Todo),
            "doing" => Some(TaskStatus::Doing),
            "blocked" => Some(TaskStatus::Blocked),
            "review" => Some(TaskStatus::Review),
            "done" => Some(TaskStatus::Done),
            _ => None,
        }
    }

    #[must_use]
    pub fn is_terminal(self) -> bool {
        matches!(self, TaskStatus::Done)
    }
}

impl fmt::Display for TaskStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Task file error, localised to a field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskError {
    pub field: String,
    pub reason: String,
    /// The message key and arguments `reason` was rendered from (S2). Lets the
    /// command layer re-render in the active language; `None` for errors built
    /// with a pre-rendered reason.
    pub(crate) key: Option<(Key, Vec<String>)>,
}

impl TaskError {
    fn new(field: impl Into<String>, key: Key, args: &[&str]) -> Self {
        Self {
            field: field.into(),
            reason: key.render(Lang::Zh, args),
            key: Some((key, args.iter().map(|s| s.to_string()).collect())),
        }
    }

    /// Custom field-localised error (store-level guards).
    pub(crate) fn field(field: impl Into<String>, key: Key, args: &[&str]) -> Self {
        Self::new(field, key, args)
    }

    /// Re-render the reason in `lang` (falls back to the stored zh reason).
    #[must_use]
    pub fn reason_in(&self, lang: Lang) -> String {
        match &self.key {
            Some((key, args)) => {
                let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                key.render(lang, &refs)
            }
            None => self.reason.clone(),
        }
    }

    /// I/O failure (path + OS error).
    pub fn io(path: impl fmt::Display, err: impl fmt::Display) -> Self {
        Self::new(
            "io",
            Key::TaskIoFail,
            &[&path.to_string(), &err.to_string()],
        )
    }

    /// Counter file corrupt.
    pub fn index_corrupt(path: impl fmt::Display) -> Self {
        Self::new("index", Key::TaskIndexCorrupt, &[&path.to_string()])
    }

    /// Task does not exist.
    pub fn not_found(id: &str) -> Self {
        Self::new("id", Key::TaskNotFound, &[id])
    }
}

impl std::error::Error for TaskError {}

impl fmt::Display for TaskError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.field, self.reason)
    }
}

/// One task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    /// Stable id (`T-0001`); file path = `<id>.md`.
    pub id: String,
    pub title: String,
    pub task_type: TaskType,
    pub status: TaskStatus,
    /// Hierarchy axis: parent task id (roadmap -> epic -> task via parent chain).
    pub parent: Option<String>,
    /// Dependency axis: tasks that block this one.
    pub blocks: Vec<String>,
    /// Acceptance criteria (empty = may not enter `todo`).
    pub acceptance: Vec<String>,
    /// Session anchoring (S2): the id of the session that anchored this task.
    /// At most one session per task and at most one task per session.
    pub anchored_by: Option<String>,
    /// S5: task-level profile override (empty = use global default chain).
    pub profile: Option<String>,
    /// Markdown body after the frontmatter.
    pub body: String,
}

/// Frontmatter key names (single source).
pub mod fm {
    pub const DELIM: &str = "---";
    pub const ID: &str = "id";
    pub const TITLE: &str = "title";
    pub const TYPE: &str = "type";
    pub const STATUS: &str = "status";
    pub const PARENT: &str = "parent";
    pub const BLOCKS: &str = "blocks";
    pub const ACCEPTANCE: &str = "acceptance";
    /// S2: anchoring session id (empty = unanchored).
    pub const ANCHORED_BY: &str = "anchored_by";
    /// S5: task-level profile override (empty = global default).
    pub const PROFILE: &str = "profile";
}

/// Valid session id for anchoring: non-empty, no whitespace, no control chars,
/// at most 128 bytes (a line-safe token; the frontmatter value is single-line).
#[must_use]
pub fn is_valid_session_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && s.chars().all(|c| !c.is_whitespace() && !c.is_control())
}

/// Valid task id shape: `T-` + 4 digits.
pub const ID_PREFIX: &str = "T-";
pub const ID_DIGITS: usize = 4;

#[must_use]
pub fn is_valid_id(s: &str) -> bool {
    let Some(rest) = s.strip_prefix(ID_PREFIX) else {
        return false;
    };
    rest.len() == ID_DIGITS && rest.bytes().all(|b| b.is_ascii_digit())
}

/// Serial number -> id (`1` => `T-0001`).
#[must_use]
pub fn format_id(n: u32) -> String {
    format!("{ID_PREFIX}{n:04}")
}

/// Id -> serial number.
#[must_use]
pub fn id_number(s: &str) -> Option<u32> {
    if !is_valid_id(s) {
        return None;
    }
    s[ID_PREFIX.len()..].parse().ok()
}

impl Task {
    /// Single-line form for board rendering.
    #[must_use]
    pub fn headline(&self) -> String {
        format!("{} [{}] {}", self.id, self.task_type, self.title)
    }
}

/// Split frontmatter from body. Returns `(fm_text, body)`; malformed => `None`.
fn split_frontmatter(text: &str) -> Option<(&str, &str)> {
    let text = text.trim_start_matches('\u{feff}');
    // Find the opening delimiter line.
    let after_open = text.strip_prefix(fm::DELIM)?;
    let after_open = after_open.strip_prefix('\n')?;
    // Find the closing delimiter as a whole line.
    let mut offset = 0usize;
    for line in after_open.split_inclusive('\n') {
        if line.trim_end() == fm::DELIM {
            let fm_text = &after_open[..offset];
            let body = &after_open[offset + line.len()..];
            return Some((fm_text, body));
        }
        offset += line.len();
    }
    None
}

/// Inline list: `[a, b]` => ["a", "b"]; empty => empty; bare scalar => single item.
fn inline_list(v: &str) -> Vec<String> {
    let v = v.trim();
    if v.is_empty() {
        return Vec::new();
    }
    let inner = v
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(v);
    inner
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Parse a task file (frontmatter + body). Fail-closed: unknown keys rejected.
pub fn parse_task(text: &str) -> Result<Task, TaskError> {
    let (fm_text, body) = split_frontmatter(text).ok_or_else(|| {
        TaskError::new(
            "frontmatter",
            Key::TaskParseFail,
            &["<file>", "missing --- delimiters"],
        )
    })?;
    let mut id: Option<String> = None;
    let mut title: Option<String> = None;
    let mut task_type: Option<TaskType> = None;
    let mut status: Option<TaskStatus> = None;
    let mut parent: Option<String> = None;
    let mut blocks: Vec<String> = Vec::new();
    let mut acceptance: Vec<String> = Vec::new();
    let mut anchored_by: Option<String> = None;
    let mut profile: Option<String> = None;
    for raw in fm_text.lines() {
        let line = raw.trim_end();
        if line.trim().is_empty() {
            continue;
        }
        let (k, v) = line.split_once(':').ok_or_else(|| {
            TaskError::new(
                "frontmatter",
                Key::TaskParseFail,
                &["<file>", "expected key: value"],
            )
        })?;
        let k = k.trim();
        let v = v.trim();
        match k {
            fm::ID => {
                if !is_valid_id(v) {
                    return Err(TaskError::new(
                        "id",
                        Key::TaskParseFail,
                        &["<file>", "bad id shape"],
                    ));
                }
                id = Some(v.to_string());
            }
            fm::TITLE => {
                if v.is_empty() {
                    return Err(TaskError::new(
                        fm::TITLE,
                        Key::TaskParseFail,
                        &["<file>", "empty title"],
                    ));
                }
                title = Some(v.to_string());
            }
            fm::TYPE => {
                let t = TaskType::parse(v)
                    .ok_or_else(|| TaskError::new(fm::TYPE, Key::TaskBadType, &[v]))?;
                task_type = Some(t);
            }
            fm::STATUS => {
                let s = TaskStatus::parse(v)
                    .ok_or_else(|| TaskError::new(fm::STATUS, Key::TaskBadStatus, &[v]))?;
                status = Some(s);
            }
            fm::PARENT => {
                parent = if v.is_empty() {
                    None
                } else {
                    Some(v.to_string())
                };
            }
            fm::BLOCKS => blocks.extend(inline_list(v)),
            fm::ACCEPTANCE => acceptance.extend(inline_list(v)),
            fm::ANCHORED_BY => {
                if !is_valid_session_id(v) {
                    return Err(TaskError::new(
                        fm::ANCHORED_BY,
                        Key::TaskParseFail,
                        &["<file>", "bad session id"],
                    ));
                }
                anchored_by = Some(v.to_string());
            }
            fm::PROFILE => {
                if v.is_empty() {
                    return Err(TaskError::new(
                        fm::PROFILE,
                        Key::TaskParseFail,
                        &["<file>", "empty profile"],
                    ));
                }
                profile = Some(v.to_string());
            }
            other => {
                return Err(TaskError::new(
                    "frontmatter",
                    Key::TaskParseFail,
                    &["<file>", &format!("unknown key {other}")],
                ));
            }
        }
    }
    let title = title.ok_or_else(|| {
        TaskError::new(fm::TITLE, Key::TaskParseFail, &["<file>", "missing title"])
    })?;
    let task_type = task_type
        .ok_or_else(|| TaskError::new(fm::TYPE, Key::TaskParseFail, &["<file>", "missing type"]))?;
    let status = status.ok_or_else(|| {
        TaskError::new(
            fm::STATUS,
            Key::TaskParseFail,
            &["<file>", "missing status"],
        )
    })?;
    Ok(Task {
        id: id.unwrap_or_default(),
        title,
        task_type,
        status,
        parent,
        blocks,
        acceptance,
        anchored_by,
        profile,
        body: body.trim().to_string(),
    })
}

/// Serialise (inverse of `parse_task`; fixed field order for diff stability).
#[must_use]
pub fn serialise(task: &Task) -> String {
    let mut out = String::new();
    out.push_str(fm::DELIM);
    out.push('\n');
    out.push_str(&format!("{}: {}\n", fm::ID, task.id));
    out.push_str(&format!("{}: {}\n", fm::TITLE, task.title));
    out.push_str(&format!("{}: {}\n", fm::TYPE, task.task_type));
    out.push_str(&format!("{}: {}\n", fm::STATUS, task.status));
    out.push_str(&format!(
        "{}: {}\n",
        fm::PARENT,
        task.parent.as_deref().unwrap_or("")
    ));
    out.push_str(&format!("{}: [{}]\n", fm::BLOCKS, task.blocks.join(", ")));
    out.push_str(&format!(
        "{}: [{}]\n",
        fm::ACCEPTANCE,
        task.acceptance.join(", ")
    ));
    // S2: written only when anchored, so S1-era files stay byte-identical
    // unless a session has anchored the task.
    if let Some(sid) = &task.anchored_by {
        out.push_str(&format!("{}: {}\n", fm::ANCHORED_BY, sid));
    }
    if let Some(p) = &task.profile {
        out.push_str(&format!("{}: {}\n", fm::PROFILE, p));
    }
    out.push_str(fm::DELIM);
    out.push('\n');
    if !task.body.is_empty() {
        out.push('\n');
        out.push_str(task.body.trim());
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "---\nid: T-0001\ntitle: sample\ntype: feature\nstatus: todo\nparent: \nblocks: []\nacceptance: [a, b]\n---\n\nbody text\n";

    #[test]
    fn tc_roundtrip() {
        let t = parse_task(SAMPLE).expect("parse");
        assert_eq!(t.id, "T-0001");
        assert_eq!(t.task_type, TaskType::Feature);
        assert_eq!(t.status, TaskStatus::Todo);
        assert_eq!(t.acceptance, vec!["a", "b"]);
        assert_eq!(serialise(&t), SAMPLE);
    }

    #[test]
    fn tc_bad_type_rejected() {
        let bad = SAMPLE.replace("type: feature", "type: epic");
        let e = parse_task(&bad).expect_err("must fail");
        assert!(e.reason.contains("feature"));
    }

    #[test]
    fn tc_bad_status_rejected() {
        let bad = SAMPLE.replace("status: todo", "status: open");
        assert!(parse_task(&bad).is_err());
    }

    #[test]
    fn tc_unknown_key_rejected() {
        let bad = SAMPLE.replace("blocks: []", "prio: high\nblocks: []");
        assert!(parse_task(&bad).is_err());
    }

    #[test]
    fn tc_missing_delimiters_rejected() {
        assert!(parse_task("id: T-0001\n").is_err());
    }

    #[test]
    fn tc_acceptance_parsed() {
        let t = parse_task(SAMPLE).expect("parse");
        assert_eq!(t.acceptance, vec!["a", "b"]);
    }

    #[test]
    fn tc_empty_lists_roundtrip() {
        let text = "---\nid: T-0002\ntitle: t\ntype: chore\nstatus: backlog\nparent: T-0001\nblocks: []\nacceptance: []\n---\n";
        let t = parse_task(text).expect("parse");
        assert!(t.acceptance.is_empty());
        assert!(t.blocks.is_empty());
        assert_eq!(t.parent.as_deref(), Some("T-0001"));
        assert_eq!(serialise(&t), text);
    }

    #[test]
    fn tc_id_shapes() {
        assert!(is_valid_id("T-0001"));
        assert!(!is_valid_id("T-01"));
        assert!(!is_valid_id("X-0001"));
        assert_eq!(format_id(42), "T-0042");
        assert_eq!(id_number("T-0042"), Some(42));
        assert_eq!(id_number("bad"), None);
    }

    #[test]
    fn tc_missing_required_keys_rejected() {
        for key in ["title", "type", "status"] {
            let bad = SAMPLE
                .lines()
                .filter(|l| !l.starts_with(&format!("{key}:")))
                .collect::<Vec<_>>()
                .join("\n");
            let e = parse_task(&bad).expect_err("must fail");
            assert_eq!(e.field, key, "{key}");
        }
    }

    #[test]
    fn tc_malformed_line_rejected() {
        let bad = SAMPLE.replace("title: sample", "title sample");
        let e = parse_task(&bad).expect_err("must fail");
        assert_eq!(e.field, "frontmatter");
    }

    #[test]
    fn tc_bad_id_shape_rejected() {
        let bad = SAMPLE.replace("id: T-0001", "id: 1");
        let e = parse_task(&bad).expect_err("must fail");
        assert_eq!(e.field, "id");
    }

    #[test]
    fn tc_bare_scalar_list() {
        let bad = SAMPLE.replace("acceptance: [a, b]", "acceptance: only-one");
        let t = parse_task(&bad).expect("parse");
        assert_eq!(t.acceptance, vec!["only-one"]);
    }

    #[test]
    fn tc_body_absent_roundtrips() {
        let text = "---\nid: T-0003\ntitle: t\ntype: bug\nstatus: done\nparent: \nblocks: []\nacceptance: []\n---\n";
        let t = parse_task(text).expect("parse");
        assert!(t.body.is_empty());
        assert_eq!(serialise(&t), text);
    }

    /// S5: task-level `profile` override round-trips; absent key = byte-identical (zero migration).
    #[test]
    fn tc_s5_profile_override_roundtrip() {
        let text = "---\nid: T-0005\ntitle: t\ntype: feature\nstatus: todo\nparent: \nblocks: []\nacceptance: [a]\nprofile: vision\n---\n\nbody\n";
        let t = parse_task(text).expect("parse");
        assert_eq!(t.profile.as_deref(), Some("vision"));
        assert_eq!(serialise(&t), text);
        // No profile declared ⇒ key not emitted (S1/S2 files stay byte-identical).
        let plain = Task {
            profile: None,
            ..t.clone()
        };
        assert!(!serialise(&plain).contains("profile:"));
    }

    /// S5: empty `profile:` value is rejected (fail-closed, same as anchored_by).
    #[test]
    fn tc_s5_empty_profile_rejected() {
        let bad = "---\nid: T-0006\ntitle: t\ntype: chore\nstatus: backlog\nparent: \nblocks: []\nacceptance: []\nprofile: \n---\n";
        assert!(parse_task(bad).is_err());
    }

    /// S2: `anchored_by` round-trips; S1 files (no key) stay byte-identical.
    #[test]
    fn tc_s2_anchored_by_roundtrip() {
        let text = "---\nid: T-0004\ntitle: t\ntype: chore\nstatus: doing\nparent: \nblocks: []\nacceptance: [a]\nanchored_by: sess-abc\n---\n\nbody\n";
        let t = parse_task(text).expect("parse");
        assert_eq!(t.anchored_by.as_deref(), Some("sess-abc"));
        assert_eq!(serialise(&t), text);
        // Unanchored task: no key emitted.
        let un = Task {
            anchored_by: None,
            ..t.clone()
        };
        assert!(!serialise(&un).contains("anchored_by"));
    }

    /// S2: malformed anchoring session id is rejected (fail-closed).
    #[test]
    fn tc_s2_bad_session_id_rejected() {
        for bad in [
            "anchored_by: ",
            "anchored_by: two words",
            "anchored_by: x\ty",
        ] {
            let text = format!(
                "---\nid: T-0005\ntitle: t\ntype: chore\nstatus: backlog\nparent: \nblocks: []\nacceptance: []\n{bad}\n---\n"
            );
            let e = parse_task(&text).expect_err("must fail");
            assert_eq!(e.field, "anchored_by", "{bad}");
        }
        assert!(is_valid_session_id("sess-1234_ab"));
        assert!(!is_valid_session_id(""));
        assert!(!is_valid_session_id(&"x".repeat(129)));
    }
}
