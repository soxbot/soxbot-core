---
name: git-skillset
description: git 操作流技能集：分支模型、提交/合并/rebase/cherry-pick/冲突解决、撤销回退与版本号规则。当需要执行非平凡的 git 操作（rebase、解冲突、cherry-pick、回退）或需要确认提交与分支约定时触发。
---

# Git 技能集

> **用途**：常用 git 操作流（分支 / rebase / 冲突 / cherry-pick / 版本号）。

## 分支模型

- `main`：唯一长期分支，禁直推（R2）。
- `feat/<scope>` / `fix/<scope>` / `docs/<scope>`：轻轨分支，`--no-ff` 合并后删。
- `release/*`：发布门分支。

## 常用操作

### 提交
```bash
git add <files>
git commit -m "feat(scope): 中文简述 (#id)"
```

### 合并（--no-ff 保留分支拓扑）
```bash
git checkout main
git merge --no-ff feat/<scope> -m "merge: feat/<scope> → main（简述）"
git branch -d feat/<scope>
```

### Rebase（整理提交历史）
```bash
git rebase -i HEAD~3  # 交互式 rebase 最近 3 个提交
```

### 冲突解决
```bash
git status              # 看冲突文件
# 手动编辑冲突文件，解决 <<<<<<< ======= >>>>>>>
git add <resolved-file>
git rebase --continue   # 或 git merge --continue
```

### Cherry-pick（跨分支移植提交）
```bash
git cherry-pick <commit-hash>
# 注意：macOS 不支持 cherry-pick -q
```

### 撤销与回退
```bash
git checkout -- <file>              # 撤销工作树改动
git reset --soft HEAD~1             # 撤销最近提交（保留改动）
git revert <commit>                 # 安全回退已推送提交（不改写历史）
```

## 版本号规则

| 形态 | 格式 | 示例 | 用途 |
| --- | --- | --- | --- |
| 完整版 | `x.y.z-{commit-short}` | `1.4.0-9f2c1ab` | 构建、日志、诊断 |
| 友好版 | `x-y-z` | `1-4-0` | 界面展示 |
| 简化版 | `V{x}.{y}` | `V1.4` | 宣传、文档 |

递增：`x` 不兼容 / `y` Epic 批次 / `z` 单 Feature 或 Bug。

## 红线

- **禁止 `push --force`**（R2：不改写已发布历史）。
- **禁止 `--no-verify`**（R3：不绕门禁）。
- **禁止 Co-authored-by**（R4：提交身份一致）。
