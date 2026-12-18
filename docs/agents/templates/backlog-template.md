# Backlog — <计划名>（`plan-<slug>` 拆解）

> 产出自 `socratic-plan` 确认稿 + `to-backlog`（技能流程见 AGENTS.md §1）。
> 本文件是该计划的**本地任务唯一真相源**（R5）；提交记账仍走 `fastlane.md`，两者不合并。

- 计划文档：`docs/tasks/plan-<slug>.md`
- 确认日期：YYYY-MM-DD
- 状态：todo / in_progress / done / dropped

## 1. 范围摘要

- Goal: <一句话>
- Acceptance criteria: <可验证的完成定义>
- Out of scope: <显式排除项——防蔓延>

## 2. 任务台账（纵切片）

| id | slice（可观察成果） | blocked_by | acceptance | touches | size | status |
| --- | --- | --- | --- | --- | --- | --- |
| S1 | <最薄的端到端路径（tracer bullet）> | — | <测试名/命令/可见行为> | <文件/区域> | M | todo |
| S2 | <下一个加厚切片> | S1 | <…> | <…> | M | todo |
| S3 | <…> | S1 | <…> | <…> | S | todo |

> 纪律（to-backlog §1–§2）：
> - 每条切片独立可演示、独立可验收，大小适配单个上下文窗口；
> - `blocked_by` 只写**真实前置**，无边即并行可派（fanout 时排除有边的条目）；
> - **宽面重构例外**：无法切片的全局改动走 expand→contract，记为单条任务并注明序列。

## 3. 关键路径与并行度

- 关键路径（最长 blocked_by 链）：S1 → S2 → …
- 可并行：S3, …（与 S2 无依赖）

## 4. 执行记录

| 日期 | 任务 | commit | 门禁 | 结果 | 备注 |
| --- | --- | --- | --- | --- | --- |
| | S1 | | | | |

> 每完成一条：本表追加一行 + §2 状态改 `done` + `fastlane.md` 记一行。
> 升格 Issue 的条件（发布批次 / Epic / 业主明示）见 AGENTS.md §4 R4/R6；发布批次 Release Note 引用本表 id。
