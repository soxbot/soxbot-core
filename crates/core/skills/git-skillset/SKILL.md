---
name: git-skillset
description: "Git workflow skill set: branch model, commit/merge/rebase/cherry-pick/conflict resolution, undo and rollback, and version-number rules. Trigger for non-trivial git operations (rebase, resolving conflicts, cherry-pick, reverting) or when you need to confirm commit and branch conventions."
---

# Git Skill Set

> **Purpose**: common git workflows (branches / rebase / conflicts / cherry-pick / versioning).

## Branch model

- `main`: the only long-lived branch; never push to it directly (R2).
- `feat/<scope>` / `fix/<scope>` / `docs/<scope>`: fast-lane branches, deleted after a `--no-ff` merge.
- `release/*`: release-gate branches.

## Common operations

### Commit
```bash
git add <files>
git commit -m "feat(scope): short summary (#id)"
```

### Merge (`--no-ff` preserves branch topology)
```bash
git checkout main
git merge --no-ff feat/<scope> -m "merge: feat/<scope> → main (short summary)"
git branch -d feat/<scope>
```

### Rebase (clean up commit history)
```bash
git rebase -i HEAD~3  # interactively rebase the last 3 commits
```

### Resolving conflicts
```bash
git status              # list conflicted files
# edit the conflict markers <<<<<<< ======= >>>>>>>
git add <resolved-file>
git rebase --continue   # or: git merge --continue
```

### Cherry-pick (port a commit across branches)
```bash
git cherry-pick <commit-hash>
# note: macOS does not support cherry-pick -q
```

### Undo and rollback
```bash
git checkout -- <file>              # discard working-tree changes
git reset --soft HEAD~1             # undo the last commit (keep changes staged)
git revert <commit>                 # safely undo a pushed commit (no history rewrite)
```

## Versioning rules

| Form | Format | Example | Use |
| --- | --- | --- | --- |
| Full | `x.y.z-{commit-short}` | `1.4.0-9f2c1ab` | builds, logs, diagnostics |
| Friendly | `x-y-z` | `1-4-0` | UI display |
| Short | `V{x}.{y}` | `V1.4` | marketing, docs |

Increment: `x` for incompatible changes / `y` per epic or release batch / `z` per feature or bug.

## Red lines

- **Never `push --force`** (R2: do not rewrite published history).
- **Never `--no-verify`** (R3: do not bypass gates).
- **Never add Co-authored-by** (R4: commit identity must be consistent).
