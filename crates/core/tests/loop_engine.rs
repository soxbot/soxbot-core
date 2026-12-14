//! `/loop` engine integration tests (agent-autonomy-loop S6).
//!
//! Verifies the mechanical stop conditions and the acceptance-gated
//! transition rules end to end, against a real `TaskStore`.

use soxbot_core::agent::loop_engine::{LoopDecision, LoopEngine, Verdict, parse_goal_args};
use soxbot_core::tasks::model::{Task, TaskStatus, TaskType};
use soxbot_core::tasks::store::TaskStore;

fn make_task(
    store: &TaskStore,
    id: &str,
    status: TaskStatus,
    blocks: Vec<&str>,
    acceptance: Vec<&str>,
) {
    let t = Task {
        id: id.to_string(),
        title: format!("task {id}"),
        task_type: TaskType::Feature,
        status,
        parent: None,
        blocks: blocks.into_iter().map(String::from).collect(),
        acceptance: acceptance.into_iter().map(String::from).collect(),
        anchored_by: None,
        profile: None,
        body: String::new(),
    };
    store.save(&t).unwrap();
}

#[test]
fn s6_goal_args_accepts_ids_and_iters() {
    let g = parse_goal_args("T-0001 --iters 2").unwrap();
    assert_eq!(g.task_ids, ["T-0001"]);
    assert_eq!(g.budget.max_iters, 2);
}

#[test]
fn s6_goal_args_rejects_empty() {
    assert!(parse_goal_args("").is_err());
}

#[test]
fn s6_loop_picks_blocked_task_only_after_blocker_done() {
    let dir = tempfile::tempdir().unwrap();
    let store = TaskStore::new(dir.path().to_path_buf());
    make_task(&store, "T-0001", TaskStatus::Todo, vec![], vec!["acc"]);
    make_task(
        &store,
        "T-0002",
        TaskStatus::Todo,
        vec!["T-0001"],
        vec!["acc"],
    );
    let goal = parse_goal_args("T-0001 T-0002").unwrap();
    let mut engine = LoopEngine::new(goal);

    // Iteration 1: T-0001 (T-0002 blocked by it).
    assert_eq!(
        engine.decide(&store),
        LoopDecision::Continue {
            task_id: "T-0001".into()
        }
    );
    engine
        .settle(
            &store,
            "T-0001",
            10,
            10,
            &Verdict { passed: vec![true] },
            None,
        )
        .unwrap();

    // Iteration 2: T-0002 unblocked now.
    assert_eq!(
        engine.decide(&store),
        LoopDecision::Continue {
            task_id: "T-0002".into()
        }
    );
    engine
        .settle(
            &store,
            "T-0002",
            10,
            10,
            &Verdict { passed: vec![true] },
            None,
        )
        .unwrap();

    // All done — mechanical stop.
    assert_eq!(engine.decide(&store), LoopDecision::AllDone);
}

#[test]
fn s6_loop_stops_on_iters_budget() {
    let dir = tempfile::tempdir().unwrap();
    let store = TaskStore::new(dir.path().to_path_buf());
    make_task(&store, "T-0001", TaskStatus::Todo, vec![], vec!["acc"]);
    let mut engine = LoopEngine::new(parse_goal_args("T-0001 --iters 1").unwrap());

    assert_eq!(
        engine.decide(&store),
        LoopDecision::Continue {
            task_id: "T-0001".into()
        }
    );
    engine
        .settle(
            &store,
            "T-0001",
            10,
            10,
            &Verdict { passed: vec![true] },
            None,
        )
        .unwrap();
    // T-0001 done, but a second pick would exceed max_iters=1... actually
    // AllDone wins because nothing remains; verify budget axis directly.
    make_task(&store, "T-0002", TaskStatus::Todo, vec![], vec!["acc"]);
    engine.usage_mut().iters = 1;
    assert_eq!(
        engine.decide(&store),
        LoopDecision::BudgetExhausted { axis: "iters" }
    );
}

#[test]
fn s6_acceptance_red_never_marks_done() {
    let dir = tempfile::tempdir().unwrap();
    let store = TaskStore::new(dir.path().to_path_buf());
    make_task(&store, "T-0001", TaskStatus::Todo, vec![], vec!["acc"]);
    let mut engine = LoopEngine::new(parse_goal_args("T-0001").unwrap());
    // Red verdict ⇒ task goes to Review, never Done.
    engine
        .settle(
            &store,
            "T-0001",
            10,
            10,
            &Verdict {
                passed: vec![false],
            },
            None,
        )
        .unwrap();
    assert_eq!(store.load("T-0001").unwrap().status, TaskStatus::Review);
}
