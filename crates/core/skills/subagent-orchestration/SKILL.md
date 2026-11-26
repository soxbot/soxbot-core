---
name: subagent-orchestration
description: "Subagent delegation and parallel fanout via the `delegate` tool: when to delegate (self-contained or independently-splittable subtasks), how to write delegation briefs, and how to fan out independent subtasks in parallel. Trigger when a task can run as isolated subtasks or splits into independent parts — delegate proactively rather than doing everything in the main session."
---

# Subagent Delegation and Parallel Fanout (delegate)

> **Purpose**: guide the main agent to use the `delegate` tool **proactively** ("该用就用") —
> delegate self-contained subtasks, and fan out independently-splittable work via the
> `tasks` array — without being asked.
> **授权口径**: this project authorizes proactive delegation (owner ruling); complexity
> alone is not a reason to delegate, but isolation or independent splittability is.

## When to delegate (decision rules)

Delegate (single `delegate(goal)` call) when **all** of:
1. The subtask is **self-contained**: it can be fully described without referencing
   the main conversation (research, broad searches, bulk checks, independent review,
   drafting).
2. Doing it inline would flood the main context (large tool outputs, many files).

Fan out (`delegate(tasks=[{goal}, {goal}, ...])`) when the work splits into **≥2
mutually independent** subtasks — different files, different topics, no data flow
between them. They run concurrently; results return in input order.

Do **NOT** delegate when:
- Subtasks depend on each other's outputs (delegate sequentially, one per call).
- Subtasks write to the **same files** (parallel writers race — keep them in the
  main session or serialize).
- The task is trivial (a single tool call answers it).
- You need the intermediate reasoning in the main context.

If a `delegate` call is rejected (tool absent = session gate; error text = budget or
role problem), **explain the constraint and continue in the main session** — never
silently skip the work.

## How to write a delegation brief

Each `goal` is executed by a fresh session with **no visibility into this
conversation**. A good brief states:
- **Objective**: what to accomplish (one sentence).
- **Scope/boundaries**: which files, directories, or services it may touch (read-only
  vs. write).
- **Success criteria**: what a correct result looks like.
- **Output shape**: what to return (summary? file path? list of findings?) — keep
  results compact; the text comes back into the main context.

Bad: `"查一下测试"` · Good: `"运行 crates/core 的全部单元测试（cargo test -p soxbot-core），
返回失败用例名 + 失败断言行，不超过 20 行；只读，不修改任何文件"`

## Parallel patterns

- **Scout / worker split**: one subagent gathers facts read-only; main session acts.
- **Bulk fanout**: N independent checks/tests/reviews as a `tasks` array (cap 8 per
  call; larger batches → multiple calls).
- **Review isolation**: delegate a code review of files the main session just wrote —
  fresh context catches what the author is blind to.

## Guardrails (what the runtime enforces)

- **Depth = 1**: subagents cannot spawn further subagents (structurally prevented).
- **Budgets** (`config.json` `delegate`): `maxSubagents` (cumulative per run, default 8),
  `maxConcurrent` (default 4), per-child wall-clock (`timeoutSecs`, default 600s) and
  token caps. Rejections are fail-closed with actionable text — follow its guidance
  (wait, merge into a batch, or finish inline).
- **Roles** (optional): pass `role` to give a subagent a role prompt and model override
  from `~/.soxbot/roles/<name>.md|.toml`. A role that forbids delegation
  (`can_delegate = false`) is rejected; unknown role names are rejected — retry without
  `role`. A missing sidecar falls back to the global `delegate.enabled` gate.
- **Cross-process messaging** (`/tell`, intercom) and swarm modes (council / rolling
  fanout chains) exist for long-running coordination; prefer plain `delegate` for
  in-task parallelism.

## References

- ADR-033: subagent orchestration (M1 delegation + M2 fanout + M4 gates landed).
- pi-subagents: reference design (skill-driven triggering; async runners + native
  wake-up are on the soxbot roadmap, not yet implemented).
