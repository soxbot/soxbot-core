//! `/loop` `/goal` engine — agent-autonomy-loop S6.
//!
//! Mechanical iteration: pick → (caller executes) → verify → transition.
//! Stop is decided by **mechanical** conditions only (all tasks done, or any
//! budget axis exhausted) — never by model self-assessment.

use crate::tasks::model::{Task, TaskStatus, TaskType};
use crate::tasks::store::TaskStore;

/// Budget for one `/loop` run. Any exhausted axis stops the loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoopBudget {
    /// Maximum number of iterations.
    pub max_iters: u32,
    /// Maximum tokens spent (estimated).
    pub max_tokens: u64,
    /// Maximum wall-clock time in milliseconds.
    pub max_wall_ms: u128,
}

impl Default for LoopBudget {
    fn default() -> Self {
        Self {
            max_iters: 10,
            max_tokens: 50_000,
            max_wall_ms: 30 * 60 * 1000,
        }
    }
}

/// Usage accumulated so far in a `/loop` run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LoopUsage {
    pub iters: u32,
    pub tokens: u64,
    pub wall_ms: u128,
}

impl LoopUsage {
    /// Whether any budget axis is exhausted.
    #[must_use]
    pub fn exhausted(&self, budget: &LoopBudget) -> bool {
        self.iters >= budget.max_iters
            || self.tokens >= budget.max_tokens
            || self.wall_ms >= budget.max_wall_ms
    }
}

/// A `/goal` — an anchored set of tasks plus a budget.
#[derive(Debug, Clone)]
pub struct LoopGoal {
    /// Task ids participating in this goal.
    pub task_ids: Vec<String>,
    /// Budget for this goal.
    pub budget: LoopBudget,
}

impl LoopGoal {
    /// Create a goal from the given task ids and budget.
    #[must_use]
    pub fn new(task_ids: Vec<String>, budget: LoopBudget) -> Self {
        Self { task_ids, budget }
    }
}

/// What the loop decided for one iteration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoopDecision {
    /// Continue with this task.
    Continue {
        /// The task picked for this iteration.
        task_id: String,
    },
    /// Stop: all tasks are Done.
    AllDone,
    /// Stop: budget exhausted on this axis.
    BudgetExhausted {
        /// Which axis: `"iters"` / `"tokens"` / `"wall_ms"`.
        axis: &'static str,
    },
}

/// Pick the next task that is actionable: status Todo/Doing and every
/// task it is blocked by is Done.
///
/// Returns `None` when no task is actionable (all done, or all blocked).
pub fn pick_next(store: &TaskStore, goal: &LoopGoal) -> Option<Task> {
    let all = store.load_all().ok()?;
    let done: std::collections::HashSet<&str> = all
        .iter()
        .filter(|t| t.status == TaskStatus::Done)
        .map(|t| t.id.as_str())
        .collect();
    goal.task_ids
        .iter()
        .filter_map(|id| all.iter().find(|t| t.id == *id))
        .find(|t| {
            matches!(t.status, TaskStatus::Todo | TaskStatus::Doing)
                && t.blocks.iter().all(|b| done.contains(b.as_str()))
        })
        .cloned()
}

/// Result of verifying one task's acceptance criteria.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    /// Per-criterion results, same order as `task.acceptance`.
    pub passed: Vec<bool>,
}

impl Verdict {
    /// All criteria passed (empty acceptance counts as not-passed: a task
    /// without acceptance criteria cannot be mechanically verified).
    #[must_use]
    pub fn all_green(&self) -> bool {
        !self.passed.is_empty() && self.passed.iter().all(|p| *p)
    }
}

/// The loop engine — one `/loop` run.
#[derive(Debug)]
pub struct LoopEngine {
    goal: LoopGoal,
    usage: LoopUsage,
    ledger: super::checks::CheckLedger,
}

impl LoopEngine {
    /// Create an engine for the goal.
    #[must_use]
    pub fn new(goal: LoopGoal) -> Self {
        Self {
            goal,
            usage: LoopUsage::default(),
            ledger: super::checks::CheckLedger::new(),
        }
    }

    /// Current usage.
    #[must_use]
    pub fn usage(&self) -> &LoopUsage {
        &self.usage
    }

    /// Mutable usage (test/调度方注入用).
    pub fn usage_mut(&mut self) -> &mut LoopUsage {
        &mut self.usage
    }

    /// Current goal.
    #[must_use]
    pub fn goal(&self) -> &LoopGoal {
        &self.goal
    }

    /// L0 check ledger (debts owed from degraded iterations).
    #[must_use]
    pub fn ledger(&self) -> &super::checks::CheckLedger {
        &self.ledger
    }

    /// Decide the next action. Mechanical: budget first, then pickability.
    pub fn decide(&self, store: &TaskStore) -> LoopDecision {
        if self.usage.exhausted(&self.goal.budget) {
            let axis = if self.usage.iters >= self.goal.budget.max_iters {
                "iters"
            } else if self.usage.tokens >= self.goal.budget.max_tokens {
                "tokens"
            } else {
                "wall_ms"
            };
            return LoopDecision::BudgetExhausted { axis };
        }
        match pick_next(store, &self.goal) {
            Some(t) => LoopDecision::Continue { task_id: t.id },
            None => LoopDecision::AllDone,
        }
    }

    /// Settle one iteration: record usage, verify acceptance, transition the
    /// task on the board, record L0 debt.
    ///
    /// Returns the new status of the task.
    pub fn settle(
        &mut self,
        store: &TaskStore,
        task_id: &str,
        tokens_used: u64,
        wall_ms: u128,
        verdict: &Verdict,
        l0_debt: Option<super::checks::CheckDebt>,
    ) -> Result<TaskStatus, crate::tasks::model::TaskError> {
        self.usage.iters += 1;
        self.usage.tokens += tokens_used;
        self.usage.wall_ms += wall_ms;
        if let Some(d) = l0_debt {
            self.ledger.record_debt(d);
        }
        let to = if verdict.all_green() {
            TaskStatus::Done
        } else {
            TaskStatus::Review
        };
        store.set_status(task_id, to)?;
        Ok(to)
    }
}

/// Whether a task type is loop-eligible (only feature/bug/chore tasks — not
/// epic-level containers).
#[must_use]
pub fn is_loop_eligible(t: &Task) -> bool {
    matches!(
        t.task_type,
        TaskType::Feature | TaskType::Bug | TaskType::Chore
    )
}

/// Parse `/goal` arguments: `<task-id...> [--iters N]`.
///
/// Pure logic — ids are not validated against the store here (the caller
/// resolves them via `TaskStore::load`, fail-loud on unknown ids).
pub fn parse_goal_args(raw: &str) -> Result<LoopGoal, String> {
    let mut ids = Vec::new();
    let mut iters: Option<u32> = None;
    let mut toks = raw.split_whitespace().peekable();
    while let Some(tok) = toks.next() {
        match tok {
            "--iters" => match toks.next() {
                Some(v) => match v.parse::<u32>() {
                    Ok(n) => iters = Some(n),
                    Err(_) => return Err(format!("--iters expects a number, got '{v}'")),
                },
                None => return Err("--iters requires a value".into()),
            },
            other => ids.push(other.to_string()),
        }
    }
    if ids.is_empty() {
        return Err("/goal requires at least one task id".into());
    }
    let mut budget = LoopBudget::default();
    if let Some(n) = iters {
        budget.max_iters = n;
    }
    Ok(LoopGoal::new(ids, budget))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::model::TaskStatus;

    fn store_with_tasks(
        root: &std::path::Path,
        specs: &[(&str, TaskStatus, Vec<&str>, Vec<&str>)],
    ) -> TaskStore {
        let store = TaskStore::new(root.to_path_buf());
        for (id, status, blocks, acceptance) in specs {
            let mut t = Task {
                id: (*id).to_string(),
                title: format!("task {id}"),
                task_type: TaskType::Feature,
                status: *status,
                parent: None,
                blocks: blocks.iter().map(|s| (*s).to_string()).collect(),
                acceptance: acceptance.iter().map(|s| (*s).to_string()).collect(),
                anchored_by: None,
                profile: None,
                body: String::new(),
            };
            t.status = *status;
            let _ = store.save(&t);
        }
        store
    }

    #[test]
    fn s6_pick_next_skips_blocked_until_done() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_with_tasks(
            dir.path(),
            &[
                ("T-0001", TaskStatus::Done, vec![], vec!["a"]),
                ("T-0002", TaskStatus::Todo, vec!["T-0001"], vec!["b"]),
                ("T-0003", TaskStatus::Todo, vec!["T-0002"], vec![]),
            ],
        );
        let goal = LoopGoal::new(
            vec!["T-0001".into(), "T-0002".into(), "T-0003".into()],
            LoopBudget::default(),
        );
        let picked = pick_next(&store, &goal).unwrap();
        assert_eq!(
            picked.id, "T-0002",
            "T-0003 is blocked by T-0002, T-0001 is done"
        );
    }

    #[test]
    fn s6_pick_next_none_when_all_done() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_with_tasks(
            dir.path(),
            &[("T-0001", TaskStatus::Done, vec![], vec!["a"])],
        );
        let goal = LoopGoal::new(vec!["T-0001".into()], LoopBudget::default());
        assert!(pick_next(&store, &goal).is_none());
    }

    #[test]
    fn s6_verdict_empty_acceptance_is_not_green() {
        assert!(!Verdict { passed: vec![] }.all_green());
    }

    #[test]
    fn s6_verdict_any_fail_is_not_green() {
        assert!(
            !Verdict {
                passed: vec![true, false]
            }
            .all_green()
        );
    }

    #[test]
    fn s6_budget_exhausted_stops_mechanically() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_with_tasks(
            dir.path(),
            &[("T-0001", TaskStatus::Todo, vec![], vec!["a"])],
        );
        let goal = LoopGoal::new(
            vec!["T-0001".into()],
            LoopBudget {
                max_iters: 0,
                ..LoopBudget::default()
            },
        );
        let engine = LoopEngine::new(goal);
        assert_eq!(
            engine.decide(&store),
            LoopDecision::BudgetExhausted { axis: "iters" }
        );
    }

    #[test]
    fn s6_settle_all_green_moves_to_done() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_with_tasks(
            dir.path(),
            &[("T-0001", TaskStatus::Todo, vec![], vec!["a"])],
        );
        let mut engine =
            LoopEngine::new(LoopGoal::new(vec!["T-0001".into()], LoopBudget::default()));
        let status = engine
            .settle(
                &store,
                "T-0001",
                100,
                1000,
                &Verdict { passed: vec![true] },
                None,
            )
            .unwrap();
        assert_eq!(status, TaskStatus::Done);
        assert_eq!(store.load("T-0001").unwrap().status, TaskStatus::Done);
    }

    #[test]
    fn s6_settle_any_red_moves_to_review_not_done() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_with_tasks(
            dir.path(),
            &[("T-0001", TaskStatus::Todo, vec![], vec!["a", "b"])],
        );
        let mut engine =
            LoopEngine::new(LoopGoal::new(vec!["T-0001".into()], LoopBudget::default()));
        let status = engine
            .settle(
                &store,
                "T-0001",
                100,
                1000,
                &Verdict {
                    passed: vec![true, false],
                },
                None,
            )
            .unwrap();
        assert_eq!(status, TaskStatus::Review);
    }

    #[test]
    fn s6_full_chain_pick_settle_until_all_done() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_with_tasks(
            dir.path(),
            &[
                ("T-0001", TaskStatus::Todo, vec![], vec!["a"]),
                ("T-0002", TaskStatus::Todo, vec!["T-0001"], vec!["b"]),
            ],
        );
        let mut engine = LoopEngine::new(LoopGoal::new(
            vec!["T-0001".into(), "T-0002".into()],
            LoopBudget::default(),
        ));
        // Iteration 1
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
                50,
                10,
                &Verdict { passed: vec![true] },
                None,
            )
            .unwrap();
        // Iteration 2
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
                50,
                10,
                &Verdict { passed: vec![true] },
                None,
            )
            .unwrap();
        // Stop
        assert_eq!(engine.decide(&store), LoopDecision::AllDone);
    }

    #[test]
    fn s6_token_budget_exhaustion_axis() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_with_tasks(
            dir.path(),
            &[("T-0001", TaskStatus::Todo, vec![], vec!["a"])],
        );
        let mut engine = LoopEngine::new(LoopGoal::new(
            vec!["T-0001".into()],
            LoopBudget {
                max_tokens: 100,
                ..LoopBudget::default()
            },
        ));
        engine
            .settle(
                &store,
                "T-0001",
                150,
                10,
                &Verdict { passed: vec![true] },
                None,
            )
            .unwrap();
        // T-0001 is now Done, so a fresh decide would be AllDone; force a
        // second undone task to prove the budget check precedes pick.
        let t2 = Task {
            id: "T-0002".into(),
            title: "t2".into(),
            task_type: TaskType::Feature,
            status: TaskStatus::Todo,
            parent: None,
            blocks: vec![],
            acceptance: vec!["x".into()],
            anchored_by: None,
            profile: None,
            body: String::new(),
        };
        store.save(&t2).unwrap();
        engine.goal.task_ids.push("T-0002".into());
        assert_eq!(
            engine.decide(&store),
            LoopDecision::BudgetExhausted { axis: "tokens" }
        );
    }

    #[test]
    fn s6_parse_goal_args_basic_and_iters() {
        let g = parse_goal_args("T-0001 T-0002 --iters 5").unwrap();
        assert_eq!(g.task_ids, ["T-0001", "T-0002"]);
        assert_eq!(g.budget.max_iters, 5);
        let g = parse_goal_args("T-0001").unwrap();
        assert_eq!(g.budget, LoopBudget::default());
    }

    #[test]
    fn s6_parse_goal_args_errors() {
        assert!(parse_goal_args("").is_err());
        assert!(parse_goal_args("--iters 3").is_err());
        assert!(parse_goal_args("T-0001 --iters").is_err());
        assert!(parse_goal_args("T-0001 --iters abc").is_err());
    }

    #[test]
    fn s6_settle_records_l0_debt() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_with_tasks(
            dir.path(),
            &[("T-0001", TaskStatus::Todo, vec![], vec!["a"])],
        );
        let mut engine =
            LoopEngine::new(LoopGoal::new(vec!["T-0001".into()], LoopBudget::default()));
        engine
            .settle(
                &store,
                "T-0001",
                10,
                10,
                &Verdict { passed: vec![true] },
                Some(super::super::checks::CheckDebt {
                    iteration: 1,
                    reason: "L0 budget exceeded".into(),
                    owed_gates: ["unit"].into_iter().collect(),
                }),
            )
            .unwrap();
        assert!(!engine.ledger().is_clear());
        assert_eq!(engine.ledger().owed_gates(), ["unit"].into_iter().collect());
    }
}
