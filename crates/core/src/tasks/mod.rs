//! Kanban board (agent-autonomy-loop S1): the task tree is the single source
//! of truth (plan Q6=A: default `.soxbot/tasks/` in-repo, configurable).
//!
//! Layout: `model.rs` (vocab + frontmatter parse/serialise, pure),
//! `store.rs` (CRUD + counter + anchoring, the only I/O surface),
//! `cmd.rs` (`/task` request parsing + orchestration, pure) and
//! `handoff.rs` (S2 model-written handoff summary, pure + one transport call).

/// 模块名（`core::lib::EXTRA_MODULES` 同款惯例）。
pub const NAME: &str = "tasks";

pub mod cmd;
pub mod handoff;
pub mod model;
pub mod store;

pub use cmd::{CmdError, TaskOutcome, TaskRequest, parse_task_request, run_request, write_handoff};
pub use model::{Task, TaskError, TaskStatus, TaskType, is_valid_id, serialise};
pub use store::{TaskStore, default_root};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::model::{TaskType, fm};
    use std::fs;

    fn tmp_root() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("tasks");
        (dir, root)
    }

    /// TC-S1-1: create assigns T-0001, T-0002...; counter file increments.
    #[test]
    fn tc_s1_create_ids_increment() {
        let (_d, root) = tmp_root();
        let s = TaskStore::new(root.clone());
        let a = s
            .create(
                "first",
                TaskType::Feature,
                vec!["done when x".to_string()],
                None,
                vec![],
            )
            .expect("create");
        let b = s
            .create("second", TaskType::Bug, vec![], None, vec![])
            .expect("create");
        assert_eq!(a.id, "T-0001");
        assert_eq!(b.id, "T-0002");
        assert_eq!(
            fs::read_to_string(root.join("index"))
                .expect("index")
                .trim(),
            "2"
        );
    }

    /// TC-S1-2: load round-trips a saved task (id from file name).
    #[test]
    fn tc_s1_load_roundtrip() {
        let (_d, root) = tmp_root();
        let s = TaskStore::new(root.clone());
        let t = s
            .create(
                "anchored",
                TaskType::Chore,
                vec!["a1".to_string(), "a2".to_string()],
                Some("T-0001".into()),
                vec!["T-0009".into()],
            )
            .expect("create");
        let loaded = s.load(&t.id).expect("load");
        assert_eq!(loaded.title, "anchored");
        assert_eq!(loaded.task_type, TaskType::Chore);
        assert_eq!(loaded.parent.as_deref(), Some("T-0001"));
        assert_eq!(loaded.blocks, vec!["T-0009"]);
        assert_eq!(loaded.acceptance, vec!["a1".to_string(), "a2".to_string()]);
    }

    /// TC-S1-3: empty acceptance may not enter todo (fail-closed, board intact).
    #[test]
    fn tc_s1_no_acceptance_blocked_from_todo() {
        let (_d, root) = tmp_root();
        let s = TaskStore::new(root.clone());
        let t = s
            .create("no acc", TaskType::Spike, vec![], None, vec![])
            .expect("create");
        let err = s
            .set_status(&t.id, TaskStatus::Todo)
            .expect_err("must refuse");
        assert!(err.reason.contains("acceptance"), "{err}");
        // Board untouched: still backlog on disk.
        assert_eq!(s.load(&t.id).expect("load").status, TaskStatus::Backlog);
    }

    /// TC-S1-4: with acceptance, todo transition works and persists.
    #[test]
    fn tc_s1_status_flow_persists() {
        let (_d, root) = tmp_root();
        let s = TaskStore::new(root.clone());
        let t = s
            .create(
                "flow",
                TaskType::Feature,
                vec!["acc".to_string()],
                None,
                vec![],
            )
            .expect("create");
        s.set_status(&t.id, TaskStatus::Todo).expect("todo");
        assert_eq!(s.load(&t.id).expect("load").status, TaskStatus::Todo);
    }

    /// TC-S1-5: invalid id / missing file => not_found, no panic.
    #[test]
    fn tc_s1_bad_id_fail_closed() {
        let (_d, root) = tmp_root();
        let s = TaskStore::new(root);
        assert!(s.load("../escape").is_err());
        assert!(s.load("T-9999").is_err());
    }

    /// TC-S1-6: load_all sorts by id; missing dir => empty board.
    #[test]
    fn tc_s1_load_all_sorted_empty_ok() {
        let (_d, root) = tmp_root();
        let s = TaskStore::new(root.clone());
        assert!(s.load_all().expect("empty").is_empty());
        s.create("b", TaskType::Bug, vec![], None, vec![])
            .expect("c1");
        s.create("a", TaskType::Bug, vec![], None, vec![])
            .expect("c2");
        let all = s.load_all().expect("all");
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].id, "T-0001");
    }

    /// TC-S1-7: corrupt counter => fail-closed (no silent reset).
    #[test]
    fn tc_s1_corrupt_counter_fails() {
        let (_d, root) = tmp_root();
        fs::create_dir_all(&root).expect("dir");
        fs::write(root.join("index"), "not-a-number").expect("write");
        let s = TaskStore::new(root);
        let err = s
            .create("x", TaskType::Chore, vec![], None, vec![])
            .expect_err("must fail");
        assert_eq!(err.field, "index", "{err}");
    }

    /// TC-S1-8: frontmatter file format matches the documented key names.
    #[test]
    fn tc_s1_file_shape_matches_keys() {
        let (_d, root) = tmp_root();
        let s = TaskStore::new(root);
        let t = s
            .create(
                "shape",
                TaskType::Feature,
                vec!["ok".to_string()],
                None,
                vec![],
            )
            .expect("c");
        let text = fs::read_to_string(s.path_of(&t.id)).expect("read");
        for key in [
            fm::ID,
            fm::TITLE,
            fm::TYPE,
            fm::STATUS,
            fm::PARENT,
            fm::BLOCKS,
            fm::ACCEPTANCE,
        ] {
            assert!(
                text.contains(&format!("{key}:")),
                "missing {key} in:\n{text}"
            );
        }
        assert!(text.starts_with(fm::DELIM));
    }

    /// TC-S1-9: frontmatter id must agree with the file name (fail-closed).
    #[test]
    fn tc_s1_frontmatter_id_mismatch_rejected() {
        let (_d, root) = tmp_root();
        let s = TaskStore::new(root.clone());
        s.create("x", TaskType::Bug, vec![], None, vec![])
            .expect("c");
        let p = s.path_of("T-0001");
        let text = fs::read_to_string(&p)
            .expect("read")
            .replace("id: T-0001", "id: T-0007");
        fs::write(&p, text).expect("write");
        let err = s.load("T-0001").expect_err("mismatch");
        assert_eq!(err.field, "id");
    }

    /// TC-S1-10: board root is a file (not a dir) => I/O error, no panic.
    #[test]
    fn tc_s1_root_is_file_fails_closed() {
        let (d, _root) = tmp_root();
        let blocker = d.path().join("blocker");
        fs::write(&blocker, "not a dir").expect("write");
        let s = TaskStore::new(blocker.clone());
        assert!(s.load_all().is_err());
        let probe = Task {
            id: "T-0001".into(),
            title: "t".into(),
            task_type: TaskType::Chore,
            status: TaskStatus::Backlog,
            parent: None,
            blocks: vec![],
            acceptance: vec![],
            anchored_by: None,
            profile: None,
            body: String::new(),
        };
        assert!(s.save(&probe).is_err());
    }

    /// TC-S1-11: counter path is a directory => I/O error (not NotFound).
    #[test]
    fn tc_s1_counter_is_dir_fails_closed() {
        let (_d, root) = tmp_root();
        fs::create_dir_all(root.join("index")).expect("mkdir");
        let s = TaskStore::new(root.clone());
        let err = s
            .create("x", TaskType::Chore, vec![], None, vec![])
            .expect_err("must fail");
        assert_eq!(err.field, "io", "{err}");
    }

    /// TC-S1-12: load_all surfaces a corrupt task file instead of skipping it.
    #[test]
    fn tc_s1_load_all_fails_on_corrupt_file() {
        let (_d, root) = tmp_root();
        let s = TaskStore::new(root.clone());
        s.create("good", TaskType::Bug, vec![], None, vec![])
            .expect("c");
        fs::write(s.path_of("T-0002"), "no frontmatter here").expect("write");
        assert!(s.load_all().is_err());
    }

    /// TC-S2-1: anchor write → reload round-trips through the frontmatter
    /// (`anchored_by` persisted; file name and id untouched).
    #[test]
    fn tc_s2_anchor_roundtrip() {
        let (_d, root) = tmp_root();
        let s = TaskStore::new(root);
        let t = s
            .create("s2", TaskType::Feature, vec!["a".into()], None, vec![])
            .expect("c");
        let anchored = s.anchor(&t.id, "sess-1").expect("anchor");
        assert_eq!(anchored.anchored_by.as_deref(), Some("sess-1"));
        let text = fs::read_to_string(s.path_of(&t.id)).expect("read");
        assert!(text.contains("anchored_by: sess-1\n"), "{text}");
        let loaded = s.load(&t.id).expect("load");
        assert_eq!(loaded.anchored_by.as_deref(), Some("sess-1"));
        assert_eq!(
            s.anchored_of("sess-1").expect("query").map(|t| t.id),
            Some(t.id.clone())
        );
        s.unanchor(&t.id, "sess-1").expect("unanchor");
        assert!(
            !fs::read_to_string(s.path_of(&t.id))
                .expect("read")
                .contains("anchored_by")
        );
        assert!(s.anchored_of("sess-1").expect("query").is_none());
    }

    /// TC-S2-2: a new store instance (fresh session) reads the anchoring and
    /// the handoff body written by the previous session.
    #[test]
    fn tc_s2_resume_reads_previous_session_state() {
        let (_d, root) = tmp_root();
        let first = TaskStore::new(root.clone());
        let t = first
            .create("s2", TaskType::Feature, vec![], None, vec![])
            .expect("c");
        first.anchor(&t.id, "sess-old").expect("anchor");
        first
            .set_body(&t.id, "## Anchored\n- T-0001")
            .expect("body");
        let fresh = TaskStore::new(root);
        let got = fresh
            .anchored_of("sess-old")
            .expect("query")
            .expect("anchored");
        assert_eq!(got.id, t.id);
        assert_eq!(got.body, "## Anchored\n- T-0001");
    }
}
