---
name: subagent-orchestration
description: "Subagent orchestration and multi-agent collaboration: delegation to subagents, intercom cross-session messaging, and the orchestration principles and capability limits of swarm collaboration. Trigger when a task splits naturally into parallel subagents, or when sessions must coordinate."
---

# Subagent Orchestration and Multi-Agent Collaboration (subagent / intercom / swarm)

> **Purpose**: the prompt surface for subagent delegation, intercom cross-session messaging, and swarm multi-agent collaboration.
> **Status**: infrastructure is scheduled for v0.6 (ADR-033); this skill is a prompt-surface placeholder and will guide the main agent once the capability lands.

## Core concepts

### Subagent
- **Independent run**: a subagent has its own session / context window / optional model.
- **Context isolation**: a subagent does not inherit the main session history (unless explicitly forked).
- **Result merging**: when the sub-run finishes, its summary is injected into the main session.

### Swarm
- **council**: several advisors review the same decision in parallel; a supervisor aggregates.
- **rolling fanout**: a pool of subagents takes turns running long tasks.
- **mission**: multiple agents share a goal / budget / progress.

### Intercom (cross-session messaging)
- Message passing between soxbot processes on the same machine.
- Primitives: `send(to, msg)` / `ask(to, msg)` / `handover(to, task)`.

## When to use

- **Subagent**: subtasks are well-isolated with disjoint context (e.g. "review this file", "run this test group").
- **Swarm**: multiple perspectives needed (council review) or long tasks need sharding (rolling fanout).
- **Intercom**: cross-workspace collaboration or planner–worker setups.

## Orchestration principles

1. **Bounded handoff**: every subtask has explicit bounds (goal + acceptance criteria); never delegate unboundedly.
2. **Depth and budget limits**: subagents may delegate further, but with a depth cap and a tool-call budget.
3. **Write isolation**: concurrent subagents do not share a cwd (worktree isolation or controlled sharing).
4. **Safety governance**: subagent tool sets are restricted (no arbitrary privilege escalation); concurrency caps prevent fork bombs.

## Current status (v0.5)

soxbot today: a single agent plus a single-round advisor. Multi-agent infrastructure has not landed (ADR-033 proposed, scheduled for v0.6).
This skill is a prompt-surface placeholder; once the capability lands it should guide the main agent to:
- suggest a subagent when an independent subtask can be delegated;
- suggest council mode when multiple perspectives are needed;
- suggest intercom for cross-workspace collaboration.

## References

- ADR-033: subagent orchestration and multi-agent collaboration (design first, scheduled for v0.6).
- pi-subagents skill: reference point (bounded handoff / council / fanout).
