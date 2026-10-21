---
name: pr-review
description: GitHub Pull Request 评审：聚焦 diff 的语义改动、回归风险、合规检查与合并建议（Findings/回归评估/合并建议三段式输出）。当要对一个 PR 做终审、判断能否合并时触发。
---

# PR 评审（Pull Request Review）

> **用途**：评审 GitHub Pull Request——聚焦 diff 语义改动、回归风险、合并建议。

## 评审流程

### 1. Diff 聚焦
- 读完整 diff（不只看新增，看上下文）。
- 区分「语义改动」（改行为）与「机械改动」（格式 / 重命名 / 移动）。
- 标注每个文件的改动类型：`feat` / `fix` / `refactor` / `docs` / `test`。

### 2. 回归风险
- 改动是否影响公共 API / 契约面？有无 breaking change？
- 改动是否影响既有测试？测试是否已更新？
- 改动是否影响性能（热路径 / 内存 / I/O）？

### 3. 合规检查
- 提交规范（`<type>(<scope>): 中文简述 (#id)`）？
- 门禁是否全绿（unit / coverage / ci-check / contract）？
- 安全类红线（R1–R6）是否触碰？
- Release Note 是否需要（发布门前）？

### 4. 合并建议
- **Approve**：无 B/M findings，可合并。
- **Request changes**：有 B/M findings，必须修改。
- **Comment**：只有 m/n findings，可合并但建议修改。

## 评审输出格式

```markdown
## PR 评审结论

**评级**：Approve / Request changes / Comment

### Findings
| 级别 | 文件:行 | 描述 | 建议 |
| --- | --- | --- | --- |
| B | src/x.rs:42 | ... | ... |

### 回归风险评估
- ...

### 合并建议
- ...
```
