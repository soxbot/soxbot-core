---
name: socratic-plan
description: "Planning skill to run before starting new requirements, new issues, or any work whose goal is still unclear: break the task down with six questions (goal / constraints / acceptance criteria / boundaries / risks / decomposition) and produce a verifiable definition of done plus milestones. Trigger for new features, new epics, vague requirements, or when the user says 'do not write code yet, let's discuss the approach first'."
---

# Socratic Planning (PLAN)

> **Purpose**: in the PLAN phase, break down goals, constraints, and acceptance criteria through systematic questions instead of jumping into implementation.

## When to trigger

When the user raises a new task / requirement / issue, **do not write code first** — use this skill to drive clarification.

## Question framework (six questions)

1. **Goal**: what core problem are you solving? Describe it in one sentence.
2. **Constraints**: what hard constraints exist (tech stack / deadline / budget / compatibility)?
3. **Acceptance criteria**: what counts as done? List a verifiable definition of done.
4. **Boundaries**: what is out of scope here? State the exclusions explicitly.
5. **Risks**: what is the biggest uncertainty? Is a spike needed to de-risk it first?
6. **Decomposition**: can this split into independently deliverable milestones? What is each milestone's acceptance point?

## Principles

- **Do not decide for the user**: ask, offer options, do not pick (unless the owner explicitly says "go with your recommendation").
- **Mark unknowns honestly**: tag uncertain items as "to be confirmed"; never guess.
- **Acceptance criteria first**: agree on them before discussing any implementation.
- **Boundaries are value**: explicit exclusions matter as much as inclusions.

## Output format

Once clarified, emit a structured summary:

```
## Task summary
- Goal: ...
- Constraints: ...
- Acceptance criteria: ...
- Out of scope: ...
- Risks: ...
- Milestones: M1 ... / M2 ... / M3 ...
```
