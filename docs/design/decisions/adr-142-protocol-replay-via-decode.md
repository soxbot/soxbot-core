# ADR-142：#232 M4 延伸——协议回放经 `decode` 反投影，M3 投影也进历史渲染

- **状态**：accepted（轻轨）
- **日期**：2026-12-31
- **关联**：Epic #232 · ADR-141（TUI 消费 `EventsResume`）· ADR-132（M3 投影补宽）

## 1. 背景

ADR-141 §4 登记的能力差：

> 回放只折正文 delta：工具块 / 推理 / 子代理 / 后台任务在协议回放的屏上历史里
> **不显示**（`replay_text_lines` 只取 `SessionMessageDelta`）。本地 journal 回放
> （`replay_session`）能显示更多结构 —— 这是本轮的能力差。

根因：`replay_text_lines` 手写了一个只认 `SessionMessageDelta` 的匹配，**绕过了 `decode`**。
而 `decode` 早已把 M3 投影（工具/推理/子代理/后台任务）反投影成 `RunEvent` ——
**同一个 wire body 在两处被各自解读**（正是「同一事实两个计算点」的形态）。

## 2. 裁定

### 2.1 `replay_text_lines` 改为**经 `decode` 反投影**（一条管线）

不再手写匹配；逐帧调 `decode(env)`，把得到的 `RunEvent` 折成文本行：

| `RunEvent` | → 文本行 |
| --- | --- |
| `TextDelta(t)`（非空） | 一行 `t` |
| `ReasoningDelta(t)`（非空） | `· {t}` |
| `ToolStarted{name,args}` | `▸ {name}({args})` |
| `ToolFinished{name,ok,summary,..}` | `✓ {name}: {summary}` / `✗ {name}: {summary}` |
| `SubagentStarted{id,role,goal,..}` | `↳ subagent {id} [{role}] — {goal}` |
| `SubagentProgress{id,tool,..}` | `  ↳ {id}: {tool}` |
| `SubagentFinished{id,ok,..}` | `  ↳ {id} ok` / `  ↳ {id} failed` |
| `BackgroundTaskQueued/Started{task_id,command}` | `⏵ bg {task_id}: {command}` |
| `BackgroundTaskFinished{task_id,exit_code,..}` | `⏹ bg {task_id} (exit {exit_code})` |
| `BackgroundTaskOrphaned{task_id}` | `⏹ bg {task_id} (orphaned)` |
| `Finished(_)` 与其余 | **跳过**（终态属 outcome，不是正文） |

**为什么改走 `decode`**：① `decode` 是 wire→`RunEvent` 的**唯一**反投影点（ADR-135 §2.1）；
② 手写匹配会在 wire 增减字段时**静默漂移**（`decode` 有判据钉着，手写那份没有）；
③ 顺带拿到 `decode` 的诚实边界——**wire 不承载的 run 事件**
（`RoundStarted` / `Retrying` / `Notices` / `LoopGuard` / `SecurityEvent` …）在协议回放里
**不出现**（`Option` 就是这一类的表达），不必另写一遍「跳过哪些」。

### 2.2 判据（双向，非恒真）

- **既有**：`replay_text_lines_takes_only_non_empty_text_deltas`
  （正文 delta / 空正文跳过 / 终态不进 / 空批次⇒空表）；
- **新增**：`replay_text_lines_projects_m3_events_in_order`
  - ① **顺序保持**（正文 → 工具开始 → 工具结束 → 推理 → 子代理开始/结束 → 后台任务）
    —— 回放是**历史**，顺序错了就是假历史；
  - ② `Finished` **不进**结果；
  - ③ **未知 `phase`** 的 `BackgroundTaskEvent` 被 `decode` 拒掉 ⇒ **也不产行**（不猜）。

## 3. 结果

- 协议回放的屏上历史现在**也含工具/推理/子代理/后台任务**（不再是纯正文）。
- 单元判据 **12 passed**（protocol_runner，含新增 1 条）；
  `soxbot-cli` lib **722 passed**；e2e `case-tc-ac7-4` 三断言 PASS。

## 4. 不做 / 边界（如实记）

- **协议回放是「文本行」形态**，**不是** `TuiDocument` 富块（工具块可折叠、thinking
  背景块等）——本地 journal 回放仍走 `replay_session` → `TuiDocument`。要完全对齐需
  把 `replay_text_lines` 换成「`RunEvent` → `TuiDocument`」的两段式（本轮未做）。
- **回落路径仍在**：连不上 daemon / 空批次 ⇒ 本地 journal 回放（ADR-141 §2.3）。
- **`-c/--continue` 对 daemon 侧会话找不到**（scope 过滤 + `cwd=NULL`，ADR-140 §2.2）未改。
- 其余 #232 剩余：`run_once_in_session(` 仍 5 处（棘轮 ≤5，ADR-138）· `session.delete`
  仍 `UNSUPPORTED` · `ArtifactCreated` 缺产物登记能力。
