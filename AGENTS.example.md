# AGENTS.md — project working spec (template)

> **This file is a template, not an active spec.** The repository does not track a
> root `AGENTS.md` (it is git-ignored). Copy this file to `AGENTS.md` in your working
> tree to activate project-level agent rules, then edit it for your team.
>
> soxbot discovers context files at runtime (see `crates/core/src/prompt/discovery.rs`):
>
> | File | Scope | Behavior |
> | ---- | ----- | -------- |
> | `~/.soxbot/AGENTS.md` | user level, fixed path | lowest priority (prepended first) |
> | `AGENTS.md` | cwd up to git root (inclusive) | collected outer→inner; innermost last |
> | `AGENTS.override.md` | same walk | if present, **replaces** `AGENTS.md` in that directory |
>
> So a local `AGENTS.md` you create here is read by the agent but never committed.
> Use `-nc` / `--no-context-files` to skip discovery entirely.

## Purpose

This template defines a lightweight, dual-track workflow for a software project. It is
deliberately generic: no private infrastructure, no vendor endpoints, no personal
identities. Fill in the project-specific values marked `TODO`.

## 0. Session mode (highest priority)

- Default mode is **design discussion**: discuss rules, design and options only; do not
  write code or implement.
- Enter **implementation mode** only after the owner explicitly says "start iterating /
  start implementing".
- Always start a session by checking open issues and scanning for unfinished branches /
  stale worktrees; report findings instead of silently accumulating them.

## 1. Workflow (dual track)

| Track | Applies to | Flow | Owner approval |
| ----- | ---------- | ---- | -------------- |
| **A. Fast lane** (default) | all day-to-day changes | change → run affected gates → commit | no |
| **B. Release gate** (pre-deploy) | release batch / deploy / tag | run the release gate suite | **yes** (the only approval point) |

- The fast lane does not add new gates; it only selects a subset of existing ones.
- Coverage policy: fast lane requires "tests exist + coverage must not drop"; the release
  gate restores the hard thresholds (`TODO`: set your numbers).
- Periodic full gate run is mandatory (`TODO`: define cadence, e.g. per epic or daily).

## 2. Git identity and remote

```text
remote : TODO (git@github.com:<org>/<repo>.git)
user   : TODO
email  : TODO
```

Set per repository before committing:

```bash
git config user.name "<your name>"
git config user.email "<your email>"
```

## 3. Version numbers

| Form | Format | Example | Used for |
| ---- | ------ | ------- | -------- |
| Full | `x.y.z-{commit-short-hash}` | `1.4.0-9f2c1ab` | build artifacts, logs, diagnostics |
| Friendly | `x-y-z` | `1-4-0` | UI display (About / settings) |
| Simplified | `V{x}.{y}` | `V1.4` | marketing, demos, doc titles |

Increment: `x` for incompatible changes; `y` per epic / release batch; `z` per feature or
bug fix. Version numbers move at the **release gate** only; fast-lane commits do not bump
them.

## 4. Red lines (safety rules, enforced)

| # | Rule |
| - | ---- |
| R1 | **No hosted CI** (no GitHub Actions / any pipeline); `.github/workflows/` must not exist |
| R2 | **No co-authors**; commit identity = the `user.name` / `user.email` above |
| R3 | **Never skip, weaken or fake gates / tests / reviews** to close quickly |
| R4 | A release note must exist before a release gate; day-to-day changes are recorded in a fast-lane ledger (`TODO`: path) |
| R5 | Remote truth = issues / PRs; local truth = the task ledger; keep both in sync |
| R6 | An issue with work done must be closed; no orphan or half-finished issues |

## 5. Local vs tracked

- **Tracked**: `AGENTS.example.md` (this template), `docs/`, `crates/`, `scripts/`,
  `LICENSE`, `README.md`.
- **Never tracked** (git-ignored): `AGENTS.md`, `.agents/`, `.codex/`, `.pi/`,
  `.pi-lens.json`, `.env*`. These are local or global agent specs and personal tooling.
- If you need a project-specific agent spec, copy this template to `AGENTS.md` and edit;
  it stays out of git.

## 6. Checklist (before each fast-lane commit)

- Affected gates selected and all green.
- Fast-lane ledger appended (one line: commit + affected gates).
- No direct push to `main` (work on a non-`main` branch).
- **Changing how a fact is computed? Grep for every other place that computes the
  same fact first.** A "fact" is anything two layers both derive: an effective model
  name, an idle/no-progress verdict, "is this child still alive", an error
  classification. If a second site exists, either route both through one function or
  add a test asserting the two answers are equal for the same input.
  (Rationale: the expensive bugs are not wrong lines inside a function — those the
  unit tests catch — but two functions that each pass their own tests and disagree at
  the seam. Coverage cannot see that; only an equality assertion can.)
- **Claiming a capability in docs, UI copy or a helper script? Verify the code can
  actually do it.** Example: docs naming a CLI flag that no longer parses, or an
  installer line for a platform with no release asset. `scripts/check-doc-flags.sh`
  mechanically checks the CLI-flag case; everything else you verify by running it.
- **Adding a new state to a state machine? Give it an exit.** Every non-terminal
  state needs a reachable transition to a terminal state, and a test asserting that
  the exit exists. A "missing" branch has no line for coverage to hit.

