# 看板 task 文件 Schema（`.soxbot/tasks/T-xxxx.md`）

> 真相源：`crates/core/src/tasks/model.rs`（词表 + frontmatter 解析/序列化）与
> `crates/core/src/tasks/store.rs`（CRUD + 计数器）。本文档是**可读镜像**；不一致时以代码为准。
> 来源：`docs/tasks/plan-agent-autonomy-loop.md`（agent-autonomy-loop S1，Q6/Q7/Q8=A）。

## 目录布局

- 默认根：`<workspace>/.soxbot/tasks/`（仓库内；可按项目配置覆盖到 `~/.soxbot/workspaces/<proj>/tasks/`——S2 接）。
- 一任务一文件：`<id>.md`，`id` 形状 `T-` + 四位数字（`T-0001` 起），每项目独立计数。
- 计数器：`<root>/index`，内容为最后使用的序号（十进制，可带尾随换行）；缺失视为 0；非法内容 ⇒ fail-closed（不静默归零）。
- 创建序：读计数器 → +1 → 建目录 → 写计数器 → 写文件。中途崩溃只会留**空洞**，不会重号。

## frontmatter 键

| 键 | 必填 | 词表 / 形状 | 说明 |
| --- | --- | --- | --- |
| `id` | 否（可由文件名承担） | `T-\d{4}` | 给出时须与文件名一致 |
| `title` | 是 | 非空单行 | — |
| `type` | 是 | `feature` \| `bug` \| `chore` \| `spike` | 类型轴（大小写不敏感） |
| `status` | 是 | `backlog` \| `todo` \| `doing` \| `blocked` \| `review` \| `done` | 状态轴 |
| `parent` | 否 | task id | 层级轴：roadmap → epic → task 以 parent 链表达 |
| `blocks` | 否 | `[a, b]` 内联列表 | 依赖轴 |
| `acceptance` | 否 | `[a, b]` 内联列表 | 验收轴；**缺省不许进 `todo`** |

未知键 ⇒ 拒绝（fail-closed：防拼写错误被静默吞掉）。

## 流转守卫

- `set_status(id, Todo)` 且 `acceptance` 为空 ⇒ 拒绝，盘上状态不变。
- 其余状态间转换不设额外守卫（`blocked` 可自任意未完成态进出）。

## `/tasks` 命令

- 解析层：`crates/shell-tui/src/slash.rs`（`SlashAction::Tasks`，`/tasks`）。
- 执行层：`crates/cli/src/tui_session.rs`（按状态分栏渲染；空看板提示创建）。
- 创建/流转命令（`/task new|status`）属 S1 后续增量，当前先以库 API + 单测闭环。

## 兼容性

- 纯增量：新增 `pub mod tasks`；不触及既有 API、配置键或磁盘格式。
- 回滚：删除 `.soxbot/tasks/` 目录即可，无其他副作用。
