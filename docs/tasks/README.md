# 任务追踪目录（tasks/）

> 载体随**轨道**走（见 [task-tracking.md](../agents/templates/task-tracking.md)）：
> **轻轨 → 流水账；发布门 → Release Note**；有 Issue 流程的项目可另加 Issue 台账。

## 载体

| 文件 | 轨道 | 用途 | 模板 |
| --- | --- | --- | --- |
| [fastlane.md](fastlane.md) | A 轻轨 | 日常改动逐条记账（日期 / commit / 说明 / 受影响门禁 / 结果） | 文件自带表头，直接追加 |
| `release-<版本>.md` | B 发布门 | 发布批次的唯一文档产出（范围 / 防漂移证据 / 发布门结果 / 独立评审 / 评分） | [_TEMPLATE-release.md](_TEMPLATE-release.md) |
| `issue-{ID}.md` | 可选 | 复杂 Issue / Epic 的任务拆分与 AC↔TC 映射 | [_TEMPLATE.md](_TEMPLATE.md) |

## 规则

| 项 | 说明 |
| --- | --- |
| 轻轨记账 | **每次轻轨提交追加一行**到 `fastlane.md`；一行说明不得为空；结果只写 `绿` / `红`，**不得留红行** |
| Release Note | 进入发布门时从模板复制为 `release-<版本>.md`；发布通过后保留作历史 |
| Issue 台账 | 仅 Issue 流程项目使用；Issue 关闭后保留，文件头标记 `状态: done` |
| 同步 | 有 Issue 流程时，本地文件与远端 Issue 必须一致（项目铁律 R5） |

## 如何知道"下一步做什么"

1. 读 `fastlane.md` 末尾若干行 → 了解最近改动与门禁状态。
2. 若存在未归档的 `release-*.md`（无对应 tag）→ **发布门进行中**，优先推进它。
3. 有 Issue 流程的项目：列出 `状态 != done` 的 `issue-*.md`，执行其中未完成项。
4. 无事可做 → 回到方案讨论模式，与业主讨论下一步。

## 相关文档

- 完整字段与载体规则：[../agents/templates/task-tracking.md](../agents/templates/task-tracking.md)
- 双轨工作流：[../agents/templates/workflow.md](../agents/templates/workflow.md)
- 测试与评分：[../agents/templates/testing-gates.md](../agents/templates/testing-gates.md)
