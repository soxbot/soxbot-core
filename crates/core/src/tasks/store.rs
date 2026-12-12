//! Task store (agent-autonomy-loop S1): CRUD over one-file-per-task board.
//!
//! Board root: `.soxbot/tasks/` (repo-relative; the workspace root). Counter
//! file: `index` inside the root, holding the last used serial number.
//! Rule (plan Q8=A): a task without `acceptance` may not enter `todo`.
//! Rules (S2): one session anchors at most one task; one task is anchored by
//! at most one session.
//! All I/O failures are fail-closed via `TaskError`.

use std::path::{Path, PathBuf};

use crate::i18n::Key;
use crate::tasks::model::{
    Task, TaskError, TaskStatus, fm, format_id, is_valid_id, parse_task, serialise,
};

/// Counter file name inside the board root.
pub const INDEX_FILE: &str = "index";

/// Board root path (default `.soxbot/tasks` under the workspace root).
#[must_use]
pub fn default_root(workspace: &Path) -> PathBuf {
    workspace.join(".soxbot").join("tasks")
}

/// Read the counter; missing file => 0. Corrupt => fail-closed.
fn read_counter(root: &Path) -> Result<u32, TaskError> {
    let path = root.join(INDEX_FILE);
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let t = text.trim();
            t.parse::<u32>()
                .map_err(|_| TaskError::index_corrupt(path.display()))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(0),
        Err(e) => Err(TaskError::io(path.display(), e)),
    }
}

/// Write the counter.
fn write_counter(root: &Path, n: u32) -> Result<(), TaskError> {
    let path = root.join(INDEX_FILE);
    std::fs::write(&path, format!("{n}\n")).map_err(|e| TaskError::io(path.display(), e))
}

/// Task store bound to a board root directory.
#[derive(Debug, Clone)]
pub struct TaskStore {
    root: PathBuf,
}

impl TaskStore {
    /// Bind to a root (does not create it; `create`/`save` create on demand).
    #[must_use]
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// Default root under a workspace.
    #[must_use]
    pub fn at_workspace(workspace: &Path) -> Self {
        Self::new(default_root(workspace))
    }

    /// Board root.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Task file path for an id.
    #[must_use]
    pub fn path_of(&self, id: &str) -> PathBuf {
        self.root.join(format!("{id}.md"))
    }

    /// Load one task by id.
    pub fn load(&self, id: &str) -> Result<Task, TaskError> {
        if !is_valid_id(id) {
            return Err(TaskError::not_found(id));
        }
        let path = self.path_of(id);
        let text = std::fs::read_to_string(&path).map_err(|e| TaskError::io(path.display(), e))?;
        let mut task = parse_task(&text)?;
        if task.id.is_empty() {
            task.id = id.to_string();
        }
        if task.id != id {
            return Err(TaskError::field(
                "id",
                Key::TaskParseFail,
                &[&path.display().to_string(), "frontmatter id != file name"],
            ));
        }
        Ok(task)
    }

    /// Load all tasks (sorted by id). Missing dir => empty board.
    pub fn load_all(&self) -> Result<Vec<Task>, TaskError> {
        let dir = match std::fs::read_dir(&self.root) {
            Ok(d) => d,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(TaskError::io(self.root.display(), e)),
        };
        let mut tasks = Vec::new();
        for entry in dir {
            let entry = entry.map_err(|e| TaskError::io(self.root.display(), e))?;
            let p = entry.path();
            if p.extension().is_some_and(|x| x == "md") {
                let text =
                    std::fs::read_to_string(&p).map_err(|e| TaskError::io(p.display(), e))?;
                let mut task = parse_task(&text)?;
                if task.id.is_empty() {
                    if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                        task.id = stem.to_string();
                    }
                }
                tasks.push(task);
            }
        }
        tasks.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(tasks)
    }

    /// Persist a task (creates the root on demand).
    pub fn save(&self, task: &Task) -> Result<(), TaskError> {
        std::fs::create_dir_all(&self.root).map_err(|e| TaskError::io(self.root.display(), e))?;
        let path = self.path_of(&task.id);
        std::fs::write(&path, serialise(task)).map_err(|e| TaskError::io(path.display(), e))
    }

    /// Create a task with the next serial id; returns the new task.
    ///
    /// Counter semantics: read counter -> +1 -> write counter -> write file.
    /// A crash between the two writes leaves the counter ahead of the file,
    /// which is safe (a gap, never a duplicate).
    pub fn create(
        &self,
        title: &str,
        task_type: crate::tasks::model::TaskType,
        acceptance: Vec<String>,
        parent: Option<String>,
        blocks: Vec<String>,
    ) -> Result<Task, TaskError> {
        let next = read_counter(&self.root)? + 1;
        let task = Task {
            id: format_id(next),
            title: title.to_string(),
            task_type,
            status: TaskStatus::Backlog,
            parent,
            blocks,
            acceptance,
            anchored_by: None,
            profile: None,
            body: String::new(),
        };
        std::fs::create_dir_all(&self.root).map_err(|e| TaskError::io(self.root.display(), e))?;
        write_counter(&self.root, next)?;
        self.save(&task)?;
        Ok(task)
    }

    /// Move a task to a new status. Guard: empty `acceptance` may not enter
    /// `todo` (plan Q8=A / acceptance criteria 1).
    pub fn set_status(&self, id: &str, to: TaskStatus) -> Result<Task, TaskError> {
        let mut task = self.load(id)?;
        if to == TaskStatus::Todo && task.acceptance.is_empty() {
            return Err(TaskError::field(
                "acceptance",
                Key::TaskAcceptanceMissing,
                &[id],
            ));
        }
        let from = task.status;
        task.status = to;
        self.save(&task)?;
        task.status = from; // caller-facing: report transition
        Ok(task)
    }

    /// Anchor `id` to session `session_id` (S2). Two mechanical rules:
    ///
    /// 1. One session anchors at most one task: if `session_id` already anchors
    ///    another task, the request is refused (unanchor first).
    /// 2. One task is anchored by at most one session: if `id` is anchored by a
    ///    different session, the request is refused.
    ///
    /// Re-anchoring the same (task, session) pair is idempotent. A `done` task
    /// can not be anchored. Errors use the i18n `Task*` family (zh rendering;
    /// the command layer re-renders by lang).
    pub fn anchor(&self, id: &str, session_id: &str) -> Result<Task, TaskError> {
        if !is_valid_id(id) {
            return Err(TaskError::not_found(id));
        }
        if !crate::tasks::model::is_valid_session_id(session_id) {
            return Err(TaskError::field(
                "session",
                Key::TaskAnchorBadSession,
                &[session_id],
            ));
        }
        let mut task = self.load(id)?;
        if task.status.is_terminal() {
            return Err(TaskError::field("status", Key::TaskAnchorDoneTask, &[id]));
        }
        if let Some(other) = self.anchored_of(session_id)? {
            if other.id != task.id {
                return Err(TaskError::field(
                    "session",
                    Key::TaskAnchorSessionBusy,
                    &[session_id, &other.id],
                ));
            }
        }
        if let Some(owner) = &task.anchored_by {
            if owner != session_id {
                return Err(TaskError::field(
                    fm::ANCHORED_BY,
                    Key::TaskAnchorBusy,
                    &[id, owner],
                ));
            }
            return Ok(task); // idempotent
        }
        task.anchored_by = Some(session_id.to_string());
        self.save(&task)?;
        Ok(task)
    }

    /// Remove the anchoring of `id`. Only the anchoring session (or an unanchored
    /// task) may do this; `session_id` must be the current owner otherwise.
    pub fn unanchor(&self, id: &str, session_id: &str) -> Result<Task, TaskError> {
        let task = self.load(id)?;
        match &task.anchored_by {
            Some(owner) if owner != session_id => Err(TaskError::field(
                fm::ANCHORED_BY,
                Key::TaskAnchorBusy,
                &[id, owner],
            )),
            _ => {
                let mut task = task;
                task.anchored_by = None;
                self.save(&task)?;
                Ok(task)
            }
        }
    }

    /// The task anchored by `session_id`, if any (rule 1 lookup).
    pub fn anchored_of(&self, session_id: &str) -> Result<Option<Task>, TaskError> {
        Ok(self
            .load_all()?
            .into_iter()
            .find(|t| t.anchored_by.as_deref() == Some(session_id)))
    }

    /// Replace a task's body (S2: handoff summary is written into the body).
    pub fn set_body(&self, id: &str, body: &str) -> Result<Task, TaskError> {
        let mut task = self.load(id)?;
        task.body = body.trim().to_string();
        self.save(&task)?;
        Ok(task)
    }
}
