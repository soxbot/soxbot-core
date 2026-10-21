---
name: pr-review
description: "GitHub pull-request review: focus on the semantic content of the diff, regression risk, compliance checks, and a merge recommendation (three-part output: findings / regression assessment / recommendation). Trigger for a final review of a PR or when deciding whether it can be merged."
---

# PR Review

> **Purpose**: review a GitHub pull request — focus on the semantic content of the diff, regression risk, and a merge recommendation.

## Review flow

### 1. Focus on the diff
- Read the whole diff (not just additions — read the surrounding context).
- Separate semantic changes (behavior) from mechanical ones (formatting / renaming / moving).
- Label each file's change type: `feat` / `fix` / `refactor` / `docs` / `test`.

### 2. Regression risk
- Does the change touch public APIs or contract surfaces? Any breaking change?
- Does it affect existing tests? Have the tests been updated?
- Does it affect performance (hot paths / memory / I/O)?

### 3. Compliance
- Commit convention followed (`<type>(<scope>): short summary (#id)`)?
- Are all gates green (unit / coverage / ci-check / contract)?
- Does it cross any safety red line (R1–R6)?
- Is a release note required (before the release gate)?

### 4. Merge recommendation
- **Approve**: no B/M findings; mergeable.
- **Request changes**: has B/M findings; must be fixed.
- **Comment**: only m/n findings; mergeable with suggested improvements.

## Review output format

```markdown
## PR review conclusion

**Verdict**: Approve / Request changes / Comment

### Findings
| Severity | file:line | Description | Suggestion |
| --- | --- | --- | --- |
| B | src/x.rs:42 | ... | ... |

### Regression assessment
- ...

### Merge recommendation
- ...
```
