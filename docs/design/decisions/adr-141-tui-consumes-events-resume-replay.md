# ADR-141：#232 M4 主体——TUI 协议模式下**消费 `EventsResume` 回放批次**

- **状态**：accepted（轻轨）
- **日期**：2026-12-31
- **关联**：Epic #232（执行核统一）· ADR-136（`EventsResume` 客户端）· ADR-140（重开 TUI 的 e2e）

## 1. 背景

ADR-136 §4 与 ADR-140 §4 都登记着同一块剩余：

> 协议模式下重开 TUI 时，屏上的历史来自**本地 journal 回放**（`replay_session` 读
> `<sessions>/<id>.jsonl`），**不消费** `EventsResume` 的回放批次。

而执行核在 daemon 内（ADR-135）——历史也在那一侧。不改的话，协议模式的 TUI 只是在
读本地文件，`EventsResume` 的客户端消费只活在 `run_via_protocol` 的断线重连路径里。

## 2. 裁定

### 2.1 `replay_text_lines`（纯函数，可判）

把 `EventsResume` 的回放批次折成**可显示文本行**：

| wire body | → 文本行 |
| --- | --- |
| `SessionMessageDelta{t}`（`t` 非空） | 一行 `t` |
| `SessionMessageDelta{t}`（`t` 空） | **跳过**（不产空行噪声） |
| `RunStateChanged{…}`（终态） | **跳过**（语义属 outcome，不是正文） |
| 其余（工具/审批/推理/子代理/后台任务） | 跳过（**只还原能还原的**，与 `decode` 的 `Option` 同一诚实口径） |

**非恒真**：反向对照断言（空批次 ⇒ 空表；只有终态帧 ⇒ 空表——不能把终态当正文）。

### 2.2 `fetch_replay_lines`（取回放，缺口不吞）

- `since_seq = 0`：重开 TUI 时本端**没有**任何已收序号（新进程）⇒ 从 0 起请求全部历史窗口
  （与 `run_via_protocol` 的断线重连不同——那里有 `last_seq` 只补缺的）。
- 返回 `(lines, gap_from)`；`gap_from != 0` ⇒ **lines 为空 + gap 透出**——调用方必须
  显式提示（不能把半段历史当完整语义）。

### 2.3 TUI 启动回放：协议模式下**优先**协议回放，取不到**回落**本地 journal

`run_tui` 的「启动即回放」段改成：

1. `info.protocol_mode == true` 且 `session_cell` 有 id ⇒ 调 `fetch_replay_lines(socket)`；
   - `Ok((lines, 0))` 且 `lines` 非空 ⇒ **用它**（打 `TuiRestoredHdr` + 逐行 push）；
   - `Ok((_, gap))` 且 `gap != 0` ⇒ 打 `TuiReplayFailWarn`（**显式提示**，不静默），
     且**不再回落**本地（避免两段历史混在一起）；
   - 连不上 / 空批次 ⇒ **回落**本地 journal 回放（既有行为不变）。
2. 非协议模式（缺省）⇒ 逐字节不变。

新增 `TuiInfo.protocol_mode: bool`（缺省 `false`；`main.rs` 用
`runtime_mode == TuiRuntimeMode::Protocol` 填）。选 `TuiInfo` 而非改 `run_tui` 签名：
`run_tui` 有 104 个调用点，`TuiInfo` 只有 5 处（改造成本差 20 倍）。

## 3. 结果

- **协议模式下重开 TUI 走 `EventsResume` 回放批次**（不再是本地 journal）。
- e2e 用例 `case-tc-ac7-4-reopen-tui-shows-history.sh` 新增**断言③**（反例钉死）：
  **删掉本地 journal 后**重开仍见 `E2E-VT100-OK` ⇒ 走的是协议回放，不是本地文件。
  实测：`nojournal_bytes=1291 found=True` ✓ PASS。
- 单元判据 2 条：`replay_text_lines_takes_only_non_empty_text_deltas` +
  `fetch_replay_lines_returns_lines_or_reports_gap`（假 daemon，双向：无缺口/有缺口）。
- 实测：`soxbot-cli` lib **721 passed**；protocol_runner **11 passed**。

## 4. 不做 / 边界（如实记）

- **回放只折正文 delta**：工具块/推理/子代理/后台任务在协议回放的屏上历史里**不显示**
  （`replay_text_lines` 只取 `SessionMessageDelta`）。本地 journal 回放（`replay_session`）
  能显示更多结构 —— 这是本轮的**能力差**，不是 bug；要补齐得让 `decode` 的 M3 投影也
  参与历史渲染。
- **回落路径仍在**：连不上 daemon / 空批次 ⇒ 本地 journal 回放（既有行为）。
- **`-c/--continue` 对 daemon 侧会话找不到**（scope 过滤 + `cwd=NULL`，ADR-140 §2.2）——
  本轮未改，仍要裁定语义。
- 其余 #232 剩余：`run_once_in_session(` 仍 5 处（棘轮 ≤5，ADR-138）· `session.delete`
  仍 `UNSUPPORTED` · `ArtifactCreated` 缺产物登记能力。
