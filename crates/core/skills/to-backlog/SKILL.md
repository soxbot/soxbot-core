---
name: to-backlog
description: "Turn a confirmed plan or spec into an executable backlog: vertical-slice (tracer-bullet) tasks, each independently verifiable, sized for one context window, wired with explicit blocking edges, plus acceptance criteria and a status board in docs/tasks/. Trigger after a plan is confirmed (usually by socratic-plan), or when the owner says 'break this into tasks', 'make a backlog', 'turn this into tickets'."
---

# To Backlog (plan → executable task board)

> **Purpose**: convert a confirmed plan into a board of vertical-slice tasks with blocking edges — so work can be picked up one slice at a time without re-reading the whole discussion.

> **Prerequisite**: a confirmed plan artifact (`docs/tasks/plan-<slug>.md`, produced by `socratic-plan`) or the owner's explicit "this spec is final". **No confirmed plan ⇒ go back to `socratic-plan`.** Do not invent scope here.

## 1. Vertical slices, not horizontal layers

Every task must cut through **all the layers it needs** to be independently demonstrable. A task that "adds a field to the model" with nothing visible is a misfire; a task that "a shell task shows up colored in the tree, with a test" is a slice.

- **Tracer bullet first**: the first task should be the thinnest end-to-end path that proves the design works (even with a stub on one end). Later tasks thicken it.
- **One context window per task**: a task a fresh agent can complete without re-deriving the whole design.
- **Independently verifiable**: each task names the observable result (test / command / screen), not "code written".
- **Wide refactors are the exception**: when a change genuinely spans every call site, don't slice it thinly — plan it as **expand → contract** (add the new form everywhere, migrate, then delete the old form), recorded as one task with a note.

## 2. Blocking edges

For each task record **`blocked_by`** explicitly, listing prerequisite task ids (`—` when it has none). Rules:

- Two tasks with no dependency between them are **parallelizable** — mark them so the owner can fan out.
- Edges must express **real prerequisites** ("needs the type to exist"), not preferences ("would be nicer after").
- **No cycles.** If you find one, the two tasks are actually one task, or a decision is still missing upstream → back to `socratic-plan`.

## 3. Task fields (all required)

| Field | Meaning |
| --- | --- |
| `id` | `S1`, `S2`, … in dependency order |
| `slice` | one-line description, phrased as an observable outcome |
| `blocked_by` | prerequisite ids, or `—` |
| `acceptance` | how it is verified (test name / command / observable behavior) |
| `touches` | files/areas it will change — evidence of scope, not a promise |
| `size` | S / M / L (L ⇒ propose a split) |
| `status` | `todo` / `doing` / `done` / `dropped` |

## 4. Board file

Write **one** board file per plan: `docs/tasks/backlog-<slug>.md` (template: `docs/agents/templates/backlog-template.md`).

- The board is the **local single source of truth** for that plan's tasks (per AGENTS.md R5: local truth lives in `docs/tasks/`).
- `docs/tasks/fastlane.md` stays the per-commit ledger — the board tracks slices, fastlane tracks commits. **Do not merge them.**
- `docs/tasks/backlog.md` is the legacy one-off list; new plans get their own `backlog-<slug>.md`.

## 5. Granularity check with the owner (gate)

Before the owner starts executing, show the task list with `blocked_by` and ask exactly one question:

"任务粒度这样可以吗？要合并/拆分哪几条？"

Adjust only what the owner asks — do not re-slice on your own initiative after confirmation.

## 6. Coupling with the project's dual-track workflow

- **Default: no GitHub Issue.** A confirmed slice is a **light-track unit** — change → `scripts/classify-change.sh` → gates → commit → one line in `fastlane.md` + tick the board.
- **Escalate to an Issue** only for a release batch, an Epic, or when the owner explicitly asks (AGENTS.md R4/R6).
- **A release batch references board ids** in its Release Note so the mapping stays traceable.
- Slices are **milestone-sized**, not commit-sized: a slice may take several commits, but it has one acceptance line.

## 7. Output

1. `docs/tasks/backlog-<slug>.md` — the board (tasks, edges, status).
2. A short chat summary: `S1…Sn`, the critical path (the longest `blocked_by` chain), and which tasks are parallelizable.
3. Explicitly state what is **not** on the board (the plan's out-of-scope section), so scope creep is visible.