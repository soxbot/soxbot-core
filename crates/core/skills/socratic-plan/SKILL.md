---
name: socratic-plan
description: "Planning skill to run before starting new requirements, new issues, or any work whose goal is still unclear: interview the owner with a dependency-ordered question frontier (not a one-shot checklist), separate facts (look them up yourself) from decisions (ask the owner), then converge to a confirmed plan artifact. Trigger for new features, new epics, vague requirements, or when the user says 'do not write code yet, let's discuss the approach first'; hand off to `to-backlog` once the plan is confirmed."
---

# Socratic Planning (PLAN, interview edition)

> **Purpose**: in the PLAN phase, converge on a plan through a real interview — not a one-shot questionnaire — and produce a plan artifact the owner has explicitly confirmed.

> **Anti-goal**: do not write code, do not open branches, do not self-approve decisions the owner should make.

## 0. Hard rules

1. **Never answer a decision for the owner.** Facts (what the code does, what the config says, what the API returns) are yours to find; decisions (scope, priority, trade-off, acceptable risk) are the owner's.
2. **Never start implementing at the end of the interview.** The interview ending is not consent. Only an explicit "confirmed / go ahead" unlocks implementation, and normally it unlocks `to-backlog` first.
3. **Never guess silently.** An unknown is tagged `❓ to be confirmed` and carried into the plan artifact — it does not get quietly resolved.

## 1. Fact vs decision (do this before asking anything)

Split the open questions into two piles:

- **Facts** — verifiable in the workspace or in a subagent run: "does the renderer already reserve a footer row?", "which events does core emit?", "what does the current test cover?". **Look these up yourself**, in batches (read files, grep, run read-only commands, or delegate a scoped research subtask). Never ask the owner something a `grep` would answer.
- **Decisions** — only the owner can settle: scope boundaries, priority, acceptable cost/risk, product trade-offs, naming the owner cares about. These are what the interview is for.

If the fact/decision split is itself unclear, that is the first decision to ask.

## 2. Build the decision tree and its frontier

Model the interview as a **dependency tree of decisions**, not a flat list:

```
D1 scope ──────────────┐
D2 storage location ───┼──> D5 task granularity ──> D7 milestone order
D3 template shape ─────┘
D4 migration of old data
```

Then run **rounds over the frontier** — the frontier is the set of decisions whose prerequisites are all already settled:

- **Same round, all at once**: every decision on the current frontier, so the owner answers one batch instead of being interrupted N times.
- **Next round**: only the decisions unlocked by the answers just given.
- A mid-size requirement usually converges in **2–3 rounds**; if it is taking more, the questions are probably facts you should have looked up.

## 3. Ask format (keep the owner's cost low)

Numbered, each with a recommendation, so the owner can answer in shorthand ("1 agree, 2 pick B, 3 no because…"):

```
**Q1. <decision>**
- A. <option> ← ➡️ recommended: <one-line why>
- B. <option>
- C. <option>
```

Rules:
- Always mark a **➡️ recommendation** with a one-line reason. Never leave the owner a naked open question.
- Keep one round to roughly 3–6 questions; a longer batch gets skimmed.
- Options must be **concrete enough to choose** — not "what do you think?" but "`docs/tasks/` vs a new `docs/backlog/`".
- If an answer contradicts an earlier one, say so in the next round rather than silently picking a side.

## 4. The six lenses (coverage check)

Before declaring the frontier empty, verify each lens is covered. These are **coverage dimensions, not a question order**:

1. **Goal** — the core problem in one sentence.
2. **Constraints** — hard limits (stack / deadline / budget / compatibility / red lines in AGENTS.md).
3. **Acceptance criteria** — a verifiable definition of done.
4. **Boundaries** — explicit exclusions (worth as much as inclusions).
5. **Risks** — biggest uncertainty; does it need a spike before planning?
6. **Decomposition** — can it split into independently deliverable vertical slices?

## 5. Confirmation gate

When the frontier is empty, emit the summary below and **stop**:

```
## Plan summary
- Goal: ...
- Constraints: ...
- Acceptance criteria: ...
- Out of scope: ...
- Decisions taken: D1=... / D2=...
- Open items: ❓ ... (owner to confirm)
- Slices: S1 ... / S2 ... / S3 ...
```

Then ask exactly one closing question: "这套方案可以定稿吗？定稿后我用 `to-backlog` 拆成任务台账。"

Do not proceed to `to-backlog`, and do not write any code, until the owner says yes.

## 6. Handoff

- **Confirmed** → run `to-backlog` to turn the summary into a slice DAG with blocking edges, acceptance criteria, and a board in `docs/tasks/`.
- **Owner rejects part of it** → reopen only the affected branch of the tree; do not redo the whole interview.
- **Owner wants implementation directly, without a board** → allowed (owner's call), but record the decision in the plan artifact so the trail is not lost.