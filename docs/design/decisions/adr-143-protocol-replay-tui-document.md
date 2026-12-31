# ADR-143：#232 M4 收口——协议回放走 `TuiDocument` 两段式（与本地 journal 回放同一套块模型）

- **状态**：accepted（轻轨）
- **日期**：2026-12-31
- **关联**：Epic #232 · ADR-141（TUI 消费 `EventsResume`）· ADR-142（回放走 `decode` 反投影）

## 1. 背景

ADR-142 §4 登记的边界：

> 协议回放是「文本行」形态，**不是** `TuiDocument` 富块（工具块可折叠、thinking
> 背景块等）——本地 journal 回放仍走 `replay_session` → `TuiDocument`。要完全对齐需
> 把 `replay_text_lines` 换成「`RunEvent` → `TuiDocument`」的两段式。

两条回放路径**渲染形态不一致**：本地 journal 回放能折叠工具块、thinking 有背景块；
协议回放是一行行纯文本。

## 2. 裁定

### 2.1 `TuiDocument::from_run_events(&[RunEvent]) -> TuiDocument`（两段式第一段）

与 `from_journal` 的 `Item::Ev` 分支**同一套调用**：

| `RunEvent` | → 块 |
| --- | --- |
| `TextDelta(t)` | `push_text(t)`（**并入末尾文本块**，与流式增量同语义） |
| `ReasoningDelta(t)` | `push_thinking(t, 0)`（耗时 wire 不承载 ⇒ 0 = 不显示） |
| `ToolStarted{name,args}` | `push_tool(name, args, None)` |
| `ToolFinished{name,ok,summary,duration_ms}` | `finish_tool(name, ToolDone{…})` |
| `Subagent*` / `BackgroundTask*` | **不建块**（不是历史正文块，`from_journal` 也不建） |
| 其余（`Finished` / `RoundStarted` / `Usage` …） | 跳过 |

收尾调 `mark_unfinished_tools_interrupted()` —— 回放里未配对的 `ToolStarted`
永远不会再完成（与 `from_journal` 同一收尾口径，不误标「执行中」）。

### 2.2 `fetch_replay_document` + `replay_events`

- `replay_events(&[Envelope]) -> Vec<RunEvent>`：逐帧 `decode`（两段式的第一段，不猜）；
- `fetch_replay_document(socket) -> Result<(TuiDocument, u64), String>`：`EventsResume{0}`
  → `replay_events` → `from_run_events`；缺口非 0 ⇒ 空文档 + gap 透出（沿用 ADR-141 §2.2）。

### 2.3 TUI 协议回放的启动路径改走它

`run_tui` 的「协议模式优先协议回放」分支从 `fetch_replay_lines` 换成 `fetch_replay_document`：

- **fullscreen** ⇒ `doc = replayed`（**与 `--resume` 本地 journal 回放同一形态**）+ `TuiReplayOk`；
- **regular** ⇒ `sb.push(TuiRestoredHdr)` + `replayed.render_lines(width, home)` 逐行 push；
- 缺口 / 连不上 / 空文档 ⇒ 既有语义不变（缺口显式提示且不回落；连不上/空 ⇒ 回落本地 journal）。

`fetch_replay_lines` / `replay_text_lines` **保留**（ADR-142 的纯文本行版，供不持
`TuiDocument` 的调用面用；两者共用 `decode` 同一反投影点）。

## 3. 结果

- 协议回放与本地 journal 回放**同一套 `TuiDocument` 块模型**（工具块可折叠、thinking
  背景块）；§1 的能力差收敛。
- 判据 1 条：`m4_from_run_events_builds_the_same_block_model`（双向：正文→Text /
  推理→Thinking / 工具对→已收尾 Tool 块；未配对 `ToolStarted` ⇒ 已中断，展开后显示
  「已中断」；子代理/终态**不建块**，`block_count() == 3`）。
- 实测：`soxbot-cli` lib **723 passed**；e2e `case-tc-ac7-4` 三断言 PASS。

## 4. 不做 / 边界（如实记）

- **子代理 / 后台任务在协议回放里仍不显示**（`from_run_events` 不建块，与 `from_journal`
  同口径）——要在历史里显示得另立块类型（`TuiDocument` 无 `Subagent`/`BgTask` 块）。
  ADR-142 的**文本行版**（`replay_text_lines`）**有**这些行 —— 两条路径的取舍已登记。
- **`-c/--continue` 对 daemon 侧会话找不到**（scope 过滤 + `cwd=NULL`，ADR-140 §2.2）未改。
- 其余 #232 剩余：`run_once_in_session(` 仍 5 处（棘轮 ≤5，ADR-138）·
  `session.delete` 仍 `UNSUPPORTED` · `ArtifactCreated` 缺产物登记能力。
