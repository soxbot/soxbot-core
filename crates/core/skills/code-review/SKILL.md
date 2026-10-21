---
name: code-review
description: "Code-change review: check each change against a four-dimension checklist (correctness / security / testability / style) and report traceable findings with blockers called out. Trigger when reviewing a change, a commit, or a diff."
---

# Code Review

> **Purpose**: review a code change systematically across correctness, security, testability, and style.

## Review checklist

### 1. Correctness
- Does the logic match the stated intent? Are edge cases covered?
- Are error paths handled (fail-closed vs fail-open)?
- Are concurrency and ordering races considered?
- Any resource leaks (file handles / connections / memory)?

### 2. Security
- Input validation (injection / path traversal / integer overflow)?
- Any privilege-escalation path?
- Does sensitive data get written to disk or into logs?
- Do dependencies introduce known vulnerabilities?

### 3. Testability
- Is there a corresponding test? Does the test verify behavior (not implementation details)?
- Does coverage meet the project gate threshold?
- Are tests deterministic (no flakiness, no external dependencies)?

### 4. Style and maintainability
- Do names convey intent? Are functions a reasonable length?
- Any over-engineering or YAGNI violations?
- Do comments explain *why* rather than *what*?

## Review discipline

- **Verify against the code, line by line**: no opinion without reading the code; cite concrete line numbers.
- **Grade findings**: B (blocker) / M (major) / m (minor) / n (nit).
- **Stay in scope**: review only this change; raise pre-existing problems as separate issues.
- **Make suggestions actionable**: not "this is wrong" but "change it to X, because Y".
