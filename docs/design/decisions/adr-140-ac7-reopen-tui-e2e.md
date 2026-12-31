# ADR-140：#232 AC-7 第三句的 e2e 形态——杀 TUI 后重开 TUI，屏上能看到那一轮

- **状态**：accepted（轻轨）
- **日期**：2026-12-31
- **关联**：Epic #232（执行核统一）· ADR-135（M4 起点）· ADR-136（`EventsResume` 客户端）

## 1. 背景

AC-7 的第三句「重开 TUI 能 `EventsResume` 补齐」此前有**两条证据**，但都不是「屏上看到」：

- **单元判据**：`protocol_runner.rs` 的 `events_resume_reconnects_and_backfills_after_disconnect`
  （假 daemon 驱动重连补齐）；
- **集成判据**（ADR-136）：`crates/cli/tests/ac7_events_resume_backfill.rs`
  —— 真 daemon + 真 `AttachClient`，断言 `EventsResume{0}` 回放含终态与正文。

缺的是**真 TUI 进程**这一侧：杀 TUI 后重开，屏上到底看不看得到那一轮？

## 2. 裁定

### 2.1 新增 e2e 用例 `tests/e2e/case-tc-ac7-4-reopen-tui-shows-history.sh`

真 daemon + mock provider（canned SSE，哨兵 `E2E-VT100-OK`）+ PTY 驱动 TUI：

1. 起 TUI（`--runtime-mode protocol`）→ 发一句 → **等 daemon 侧会话库 `message_count > 0`**
   （= run 已在 daemon 内跑完并落盘）→ **SIGKILL 整个进程组**；
2. **重开 TUI**（`--runtime-mode protocol --session <id>`）→ 断言**屏上出现
   `E2E-VT100-OK`**（那一轮的正文）。

已登记 `scripts/e2e.sh --self-check`（缺文件即 fail）。实测输出：
```
ac7-4: 断言① 杀 TUI 前 daemon 侧已落盘（message_count=2）✓
ac7-4: 重开会话 id=a0aae7c6-…
reopen_bytes=1291 found=True
ac7-4: 断言② 重开 TUI 屏上见到那一轮正文（E2E-VT100-OK）✓
ac7-4: PASS（杀 TUI 后重开 TUI，屏上能看到那一轮）
```

### 2.2 写这条用例时查到的**两个事实**（都不是 bug，但会坑人）

| 事实 | 现象（实测） | 处置 |
| --- | --- | --- |
| **`-c/--continue` 按工作区 scope 过滤** | `-c` 报「本工作区没有可续的活跃会话（全局上共 1 个…）」。因为 daemon 侧建的会话 `cwd` 是 **NULL**（`select id, cwd from sessions` 实测 `('9c65ea6f-…', None, 2)`）——daemon 的 workspace 是**它自己的 cwd**，不是 TUI 的 | 用例改用 **`--session <id>`**（直指会话，不受 scope 过滤） |
| **重开走的是本地 journal 回放** | 屏上内容来自 `replay_session` 读 `<sessions>/<id>.jsonl`，**不是** `EventsResume` 的回放批次（TUI 主循环消费回放批次仍未接） | 在用例头部**写死诚实边界**；`EventsResume` 服务端回放面的真证据仍由 `ac7_events_resume_backfill.rs` 承担 |

**两条证据合起来**才构成 AC-7 的「重开能补齐」：**协议面能补**
（`ac7_events_resume_backfill.rs`）+ **屏上能看到**（本用例）。

## 3. 结果

- AC-7 第三句现在有 **e2e 形态**的证据（真 TUI + 真 daemon + 真重开）。
- 登记 `scripts/e2e.sh --self-check` ✓。
- 顺带记下 `-c` 的 scope 过滤事实（对用户面也有意义：daemon 侧会话不在 TUI 的工作区
  作用域内，要用 `--session <id>` 或 `/resume --all`）。

## 4. 不做 / 边界（如实记）

- ~~TUI 主循环仍未消费 `EventsResume` 的回放批次~~（**ADR-141 已做**：协议模式下启动回放改走
  `fetch_replay_lines` → `replay_text_lines`，取不到才回落本地 journal）。
- ~~`-c/--continue` 对 daemon 侧会话找不到~~（**ADR-144 已修**：daemon 的 `SessionCreate`
  记 `cwd = scope_key(workspace)`；前提是 daemon 与 TUI 同 cwd）。
- 其余 #232 剩余：`run_once_in_session(` 仍 5 处（棘轮锁 ≤5，ADR-138）· `session.delete`
  仍 `UNSUPPORTED` · `ArtifactCreated` 缺产物登记能力（ADR-137）。
