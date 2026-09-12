# 任务追踪目录（tasks/）

每个 GitHub Issue 对应本目录下的一份 `issue-{ID}.md`，用于本地追踪任务拆分、依赖、门禁执行、评审与评分。

## 规则

| 项 | 说明 |
| ---- | ------ |
| 命名 | `issue-{ID}.md`，`{ID}` = GitHub Issue 编号 |
| 创建时机 | S4（测试门禁与任务拆分） |
| 更新时机 | 任务状态变化、门禁执行、评审完成、评分变化 |
| 归档 | Issue 关闭后保留，文件头标记 `状态: done` |
| 模板 | [\_TEMPLATE.md](_TEMPLATE.md) |
| 同步 | 本地文件与远端 Issue 必须一致（铁律 R5） |

## 如何知道"下一步做什么"

1. 列出未完成文件：`grep -l "状态: done" -v docs/tasks/issue-*.md`（或直接阅读各文件头部）。
2. 打开 `in_progress` / `blocked` 的文件，执行其中未完成的任务项。
3. 全部任务 `done` 但 Issue 未关闭 → 进入 S6 验收测试。
4. 无进行中文件 → 回到 S0，与业主讨论下一个 Issue。

## 相关文档

- 完整字段与状态机：[../agents/task-tracking.md](../agents/task-tracking.md)
- 阶段定义：[../agents/workflow.md](../agents/workflow.md)
- 测试与评分：[../agents/testing-gates.md](../agents/testing-gates.md)
