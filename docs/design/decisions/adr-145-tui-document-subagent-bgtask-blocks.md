# ADR-145：#232 M4——`TuiDocument` 增 `Subagent` / `BgTask` 块类型（回放能力对等）

- **状态**：accepted（轻轨）
- **日期**：2026-12-31
- **关联**：Epic #232 · ADR-143（协议回放走 `TuiDocument` 两段式）· ADR-142（文本行版）

## 1. 背景

ADR-143 §4 登记的边界：

> **子代理 / 后台任务在协议回放里仍不显示**（`from_run_events` 不建块，与 `from_journal`
> 同口径）——要在历史里显示得另立块类型（`TuiDocument` 无 `Subagent`/`BgTask` 块）。
> ADR-142 的**文本行版**（`replay_text_lines`）**有**这些行。

⇒ 同一批回放事件，**文本行版能看到、富块版看不到**。两块能力不对等。

## 2. 裁定

### 2.1 `Block` 新增两个变体

```rust
Subagent {
    id: String,
    role: Option<String>,
    goal: String,
    /// 三态：`None` = 运行中；`Some(None)` = 未收尾（回放里未配对 ⇒ **已中断**）；
    /// `Some(Some(ok))` = 已收尾。
    done: Option<Option<bool>>,
    last_tool: Option<String>,   // SubagentProgress 的最近工具
}
BgTask {
    task_id: String,
    command: String,
    /// `None` = 运行中；`Some(Ok(exit))` = 正常结束；`Some(Err(why))` = 失败/孤儿/已中断。
    done: Option<Result<i32, String>>,
}
```

**为什么 `Subagent.done` 是**三态**（`Option<Option<bool>>`）**：二态（`Option<bool>`）里
「未收尾」与「失败」都是 `Some(false)` ⇒ 渲染上一律 `failed`，会把**已中断**说成
**失败**（实测踩到：`m4_subagent_and_bgtask_blocks_render_their_state` 第一版红在这）。
三态区分：`None` 运行中 / `Some(None)` 已中断 / `Some(Some(ok))` 收尾。

### 2.2 渲染（单块摘要，不是状态区树）

- `Subagent`：`↳ subagent {id} [{role}] — {goal}` + `  ↳ {last_tool}`（有进度时）
  + 尾行 `  ↳ ok` / `  ↳ failed` / `  ↳ 已中断`（未收尾）/ `  ↳ 运行中`（`None`）。
- `BgTask`：`⏵ bg {task_id}: {command}` + 尾行 `⏹ exit {n}` / `⏹ {why}` / `⏹ 已中断`。

**与状态区树的区别（如实）**：状态区树是**实时**的（拖拽/巡检/计时）；这里是**历史块**
（回放用，单块摘要）——两者不是同一件事，本轮不改状态区。

### 2.3 `from_run_events` 扩到 5 个新臂 + 收尾

- `SubagentStarted` → `push_subagent(id, role, goal)`
- `SubagentProgress` → `note_subagent_tool(id, tool)`（**只更新最后一个同 id 块**）
- `SubagentFinished` → `finish_subagent(id, ok)`
- `BackgroundTaskQueued|Started` → `push_bgtask(task_id, command)`
- `BackgroundTaskFinished` → `finish_bgtask(task_id, Ok(exit_code))`
- `BackgroundTaskOrphaned` → `finish_bgtask(task_id, Err("orphaned"))`

**收尾**：新增 `mark_unfinished_subagents_and_tasks_interrupted()`（`from_run_events`
末尾调）——回放里**未收尾**的子代理/后台任务标「已中断」（与 `mark_unfinished_tools_interrupted`
同一收尾口径：回放里它们永远不会再完成，不标会误导为「还在跑」）。

## 3. 结果

- **协议回放（富块版）与文本行版的能力对等**：子代理/后台任务在两边都可见。
- 判据 2 条：
  - `m4_from_run_events_builds_the_same_block_model`（更新：子代理**也建块** ⇒
    `block_count() == 4`；终态仍不建块）；
  - `m4_subagent_and_bgtask_blocks_render_their_state`（四组：① 完整生命周期
    `Some(Some(true))` + 渲染含 `↳ subagent a1 [worker] — 查一下` / `  ↳ bash` / `  ↳ ok`；
    ② 未收尾 ⇒ `Some(None)` + 「已中断」；③ 后台任务 `⏹ exit 0` / 未收尾 `⏹ 已中断`；
    ④ 孤儿化 ⇒ `orphaned`）。
- 实测：`soxbot-cli` lib **724 passed**。

## 4. 不做 / 边界（如实记）

- **`from_journal` 不加这两个块**：journal 里**没有** subagent/bg 的事件种类
  （全仓 grep 确认只有 `tool.call.*`）⇒ 本地 journal 回放拿不到这些事件，不假装有。
- **`BackgroundTaskQueued` 与 `Started` 同 task_id ⇒ 会建两个块**：`push_bgtask` 不去重。
  这是**已知形态**（真实事件流里 Queued 只在并发满时出现；正常路径只有 Started）。
  要合并需要按 task_id 找块，本轮不做（登记）。
- 其余 #232 剩余：`run_once_in_session(` 仍 5 处（棘轮 ≤5，ADR-138）· `session.delete`
  仍 `UNSUPPORTED` · `ArtifactCreated` 缺产物登记能力 · `SessionCreate` 无法指定 cwd。
