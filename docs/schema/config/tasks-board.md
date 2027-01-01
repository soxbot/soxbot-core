# 看板 task 文件 Schema（`.soxbot/tasks/T-xxxx.md`）

> 真相源：`crates/core/src/tasks/model.rs`（词表 + frontmatter 解析/序列化）与
> `crates/core/src/tasks/store.rs`（CRUD + 计数器 + 锚定）。本文档是**可读镜像**；不一致时以代码为准。
> 来源：`docs/tasks/plan-agent-autonomy-loop.md`（agent-autonomy-loop S1，Q6/Q7/Q8=A；S2 锚定/交接）。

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
| `anchored_by` | 否 | 会话 id（非空、无空白、≤128 字节） | **S2 锚定轴**：锚定本 task 的会话；未锚定时不写出该键（S1 文件字节不变） |
| `profile` | 否 | 非空单行（空值 fail-closed） | **S5 任务级 profile 覆盖**：缺省 = 走全局默认链；未声明时不写出该键 |

未知键 ⇒ 拒绝（fail-closed：防拼写错误被静默吞掉）。

## 锚定规则（S2）

两条机械规则，由 `TaskStore::anchor` 执行（`/task anchor <id>`）：

1. **一个会话只能锚定一个 task**：会话 `S` 已锚定 `A` 时再锚定 `B` ⇒ 拒绝（提示先 `/task unanchor A`）；
2. **一个 task 只能被一个会话锚定**：`A` 已被 `S1` 锚定时 `S2` 再锚定 ⇒ 拒绝。

- 同一 `(task, 会话)` 重复锚定幂等；`done` 的 task 不可锚定。
- 解除（`/task unanchor <id>`）：仅锚定会话本人可解除；未锚定的 task 解除为无操作。
- 会话 id 来源：TUI = 当前活跃会话；`-p` 面 = `--session <id>` 旗标。

## 交接摘要（S2）

- `/task handoff`：由**模型**生成交接摘要（四段：`## Anchored` / `## Done` / `## Remaining` / `## Next`），写入 task 文件**正文**（frontmatter 之下）。
- 材料 = task 元数据（含上一次交接摘要）+ 本会话转写尾部（仅 user/assistant 正文）。
- **fail-closed**：模型输出缺段/为空/请求失败 ⇒ 报错，task 文件不变（不写占位摘要）。
- 接续（`/task resume`）：优先返回本会话锚定的 task，否则返回看板上最近修改的已锚定 task，连同其最近交接摘要。
- 看板视图（`/tasks`、`/task list`）：已锚定的 task 行首标 `*`。

## 流转守卫

- `set_status(id, Todo)` 且 `acceptance` 为空 ⇒ 拒绝，盘上状态不变。
- 其余状态间转换不设额外守卫（`blocked` 可自任意未完成态进出）。

## `/tasks` / `/task` 命令

- 解析层：`crates/shell-tui/src/slash.rs`（`SlashAction::Tasks` / `Task`，`/tasks`、`/task`）。
- 执行层：`crates/cli/src/tui_session.rs`（`/tasks` 按状态分栏渲染；`/task` 经 core `tasks::cmd` 解析与执行）。
- 子命令：`new` / `status` / `list`（S1）；`anchor` / `unanchor` / `handoff` / `resume`（S2）。
- 交接摘要生成：core `tasks::handoff`（prompt / 校验 / 流收集）+ runtime `run::handoff_now`（模型与 transport 装配）。

## 兼容性

- 纯增量：新增 `pub mod tasks`；不触及既有 API、配置键或磁盘格式。
- S2：`anchored_by` 为可选键，仅锚定时写出 ⇒ 未锚定的 S1 文件字节不变；`run_request` 新增 `session` 参数（crate 内部 API）。
- 回滚：删除 `.soxbot/tasks/` 目录即可，无其他副作用。
