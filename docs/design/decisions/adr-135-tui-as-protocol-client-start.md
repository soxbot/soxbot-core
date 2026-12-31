# ADR-135：#232 M4 起点——TUI 可作为协议客户端（`--runtime-mode protocol` + 反投影面）

- **状态**：accepted（轻轨，2026-12-31）
- **日期**：2026-12-31
- **关联**：Epic #232（执行核统一）· ADR-131（M1）· ADR-134（M2）

## 1. 背景

Epic #232 的 M4「TUI 迁为协议客户端」是全 Epic 最大的一格：把 33k 行的
`tui_session.rs` 主循环从「进程内直调 `run_once_in_session`」改成「经协议发 `RunStart`
+ 收事件流」，并要求「杀 TUI 后 run 继续到终态」的 e2e。

本轮做的是这一格的**起点**——把**能独立成立且可判**的部分落地，而不是半途停在一个
改了一半的 `tui_session.rs` 上（那种状态比不做更糟：两套路径都不完整）。

## 2. 裁定

### 2.1 新增 `crates/cli/src/protocol_runner.rs`——**反投影面**（wire → `RunEvent`）

`RunFn` 的契约是「喂 goal → 收 `RunEvent` 流」。协议模式要复用它，必须先有
**envelope → `RunEvent` 的反投影**（此前只有正向的 `RpcProjector`，没有反向）。

`decode(&Envelope) -> Option<RunEvent>`：

| wire body | → `RunEvent` |
| --- | --- |
| `SessionMessageDelta` | `TextDelta` |
| `ReasoningDelta` | `ReasoningDelta` |
| `ToolCallStarted` / `ToolCallFinished` | `ToolStarted` / `ToolFinished` |
| `AgentSpawned` / `AgentMessage` / `AgentCompleted` | `SubagentStarted` / `SubagentProgress` / `SubagentFinished`（**M3 新投影的回报**） |
| `BackgroundTaskEvent`（四 phase） | `BackgroundTask*`（未知 phase ⇒ `None`） |
| `RunStateChanged`（Succeeded/Failed/Cancelled） | `Finished(outcome)`（Running ⇒ `None`） |

**诚实边界（写死不撒谎）**：`RunEvent` 有 **40 个变体**，wire 只承载其中一部分。
**反投影只还原「能还原的那些」**——`RoundStarted` / `Retrying` / `Notices` / `LoopGuard` /
`SecurityEvent` 等在协议模式下**不会到达 TUI**。`decode` 的 `Option` 就是这一类的诚实表达。

### 2.2 `run_via_protocol`——协议版 `RunFn` 实现

连 daemon（复用 `attach::AttachClient`）→ 发 `RunStart` → 泵下行事件 → `decode` 喂
`on_event` → `ApprovalRequested` 走 `on_ask` 钩子回 `ApprovalAnswer` → `RunStateChanged`
终态 ⇒ `outcome_of`。

为它给 `AttachClient` 加了两个方法：`send_run_start`（只发不等，泵由调用方掌管）与
`send_approval_answer`。

### 2.3 `--runtime-mode <in-process|protocol>`（**Issue §4.6 的回退口**）

- **`InProcess`（缺省）**——今天的行为，**逐字节不变**（Issue §8 待确认 #1 的默认推荐：保留回退口）。
- **`Protocol`**——TUI 作为协议客户端（执行核在 daemon 进程内）。

解析面：`TuiFlags` / `Command::Tui` 新字段 + `parse_tui_flags` 两形（空格 / 等号）+
分派白名单 + 帮助表登记（三语 key + `help-zh.golden` 加一行，AC-10 先例同 project 子命令）。
未知值 / 缺值 ⇒ **fail-loud**（不静默回落 in-process）。

### 2.4 `RunOnceOutcome` 在协议面**没有** contract 载体

`contract` / `model_text` / `effective_model` 在 wire 上没有对应字段
（`RunStateChanged.detail` 只有终态原因）。协议 runner 返回**诚实** outcome：
`ok` / `session_id` 来自协议，`contract` 写明「协议模式：run 已在 daemon 内完成；
交付契约正文不经 wire 回传」（文案走 i18n 表 `ProtocolRunContractUnavailable`），
`model_text` / `effective_model` 空串。**不伪造**。

## 3. 判据

| TC | 断言 |
| --- | --- |
| TC-AC7-1 | `tc_ac7_1_runtime_mode_parses_and_defaults_to_in_process`：缺省 `InProcess`；`protocol` 两形（空格/等号）都认；`in-process` 显式回退；未知值/缺值 ⇒ `Err` |
| — | `protocol_runner::tests` 5 条：`decode` 正文/推理；终态三态 + Running 非终态；M3 四组反投影（含未知 phase ⇒ `None`）；无 wire 对应 ⇒ `None`；`outcome_of` 三态 + 不伪造契约 |

**实测**：`soxbot-cli` **712 passed**（原 706）；`soxbot-core` i18n 23 passed；i18n 棘轮 0 行。

**e2e（新增 `tests/e2e/case-tc-ac7-1-daemon-core.sh`，已登记 `scripts/e2e.sh` self-check）**：
真实 daemon + mock provider，三步断言——① attach 路径的 run 成功（rc=0 + `E2E-VT100-OK`）；
② **客户端 SIGKILL 后 daemon 仍活**（`kill -0`）；③ 再 attach 仍跑通。
**诚实边界**：该用例**没有**断言「被杀客户端那一轮的 run 跑到了终态」（要读 daemon 侧终态，
需 `GetState`/journal 落盘面）——它证明的是「执行核在 daemon 内 + 客户端死不影响它」。

**`tests/e2e/case-tc-ac7-2-tui-protocol-mode.sh`（本轮新增，已登记 `e2e.sh`）**：
PTY 里起 TUI 带 `--runtime-mode protocol` + 真 daemon + mock provider ⇒
① 屏上出现正文哨兵（= 经 daemon 跑通一轮）；② **daemon 侧 `sessions/index.db` 有消息**
（`message_count=2` 实测）——执行核真在 daemon 进程内。

**本轮补的三处（commit `56a2f613`）**：
1. `session_id` 空 ⇒ 协议路径**先 `SessionCreate`**（daemon 的 `RunStart` 要求会话存在；
   进程内模式下是 `run_once_in_session` 自己建，协议模式没那条路）。
2. `--runtime-mode protocol` 但 daemon 不可达 ⇒ **fail-loud**（`TuiProtocolNeedsDaemon`，
   rc=1）——**不静默回落 in-process**（那会让用户以为走了协议）。
3. 判据 7 条（新增 `run_via_protocol_creates_session_when_id_is_empty`）。

**`tests/e2e/case-tc-ac7-3-kill-tui-run-continues.sh`（AC-7 的另一半，已登记 `e2e.sh`）**：
PTY 起 TUI（protocol）→ 发一句 → **等 daemon 侧会话行出现**（= RunStart 已发出）→
**SIGKILL 整个 TUI 进程组** → 等 daemon 跑完 ⇒ **daemon 侧 `message_count=2`**（实测），
daemon 仍活。
**为什么必须「等会话行出现再杀」**：杀早了 RunStart 还没发出（实测 sessions 表为空）——
那不是「run 被中断」而是「run 还没开始」，会把假阴当证据。
**仍未证明**：重开 TUI 能 `EventsResume` 补齐（要再起一个 TUI 并断言回放）；被杀那一轮的
TUI 屏上显示。

## 4. AC-7 达成状态（三条 e2e 实测）

| 判据 | 用例 | 结果 |
| --- | --- | --- |
| 执行核在 daemon 内（客户端死不影响） | `case-tc-ac7-1-daemon-core.sh` | ✅ |
| `--runtime-mode protocol` 下 TUI 经 daemon 跑通一轮 | `case-tc-ac7-2-tui-protocol-mode.sh` | ✅（`message_count=2`） |
| **杀 TUI 后 run 在 daemon 内继续到终态** | `case-tc-ac7-3-kill-tui-run-continues.sh` | ✅（`message_count=2`） |

**AC-7 的「杀 TUI 后 run 继续到终态」—— 达成**（`case-tc-ac7-3` 实测）。
**客户端侧的 `EventsResume` 消费 —— 已接**（见 §4.1）：协议 runner 在读端断线时
重连 + `EventsResume{since_seq: last_seq}` 回放补齐，**不重发 `RunStart`**（执行核在
daemon 内、该 run 已被受理）；回放有缺口（`gap_from != 0`）⇒ fail-closed 报错。
**仍未证明**（AC-7 那一句的 **e2e** 形态）：**再起一个 TUI 进程**并断言它把回放显示出来
—— 本轮只做到单元判据（假 daemon 驱动 `run_via_protocol` 的重连路径）。
**另**：被杀那一轮在 TUI 屏上显示未断言。

> **后续（ADR-136）**：真 daemon 侧的「重开客户端经 `EventsResume` 补齐」已由
> `crates/cli/tests/ac7_events_resume_backfill.rs` 实测（真 daemon + 真 `AttachClient`）；
> ~~仍未做的是**真 TUI 进程**消费回放批次并显示（M4 主体）。~~
> → **已做**：真 TUI 进程重开显示回放的 e2e 见 ADR-140（`case-tc-ac7-4`），
> 协议模式下 TUI 消费 `EventsResume` 回放批次见 ADR-141（删本地 journal 仍见正文的断言）。

### 4.1 `EventsResume` 客户端消费（AC-7 的另一句）

`run_via_protocol` 的泵循环里：

- 维护 `last_seq`（已收到的最大服务端事件序号；RPC 应答帧 `seq=0` 不参与序号空间）；
- `try_recv_event()` 返回 `Err`（读端 EOF / 连接断）⇒ 重连 + `events_resume(last_seq)`
  —— **重连上限 `MAX_RECONNECTS = 3`**（daemon 真死了不能无限自旋，到限返回原错误）；
- 回放的帧进 `replayed` 队列，**优先于**实时流消费（同一 seq 序）；
- `gap_from != 0` ⇒ **fail-closed**（返回错误并点明 gap）：把半段历史当完整语义比报错更危险
  （与 `EventBus::replay_since` 的判例同一口径）。

**为什么「不重发 `RunStart`」是硬要求**：执行核在 daemon 内，该 run 已被受理；再发一次会被
拒（单槽 `ActiveRuns`）或起第二个 run。本端只是**重新挂上事件流**。

判据 2 条（`crates/cli/src/protocol_runner.rs`）：
`events_resume_reconnects_and_backfills_after_disconnect`（断言假 daemon 收到的
`since_seq == 1`、断线前后两条正文都到达 `on_event`、outcome ok）与
`events_resume_gap_is_fail_closed`（`gap_from=9` ⇒ `Err` 且文案点明 gap）。

> 修测试时发现的一类**测试夹具缺陷**（四处 `read_one` 都中）：客户端握手后紧接
> `RunStart`/`EventsResume`，两帧在 Unix socket 上常被合并成**一次 read**；夹具只取
> `dec.feed()` 的第一个帧就返回 ⇒ 后续帧被丢 ⇒ 假 daemon 永久挂等（实测挂起 >60s）。
> 四处统一改为**带帧队列**的读取器后，9 条判据 0.08s 全过。

## 5. 不做 / 边界（如实记）

- **`tui_session.rs` 主循环未改**：`runner` 现在按 `runtime_mode` 分派（Protocol 走
  `run_via_protocol`、InProcess 走原路径）。**协议模式能跑通一轮 + 杀 TUI 后 run 继续**已实测
  （§4）。但主循环的其余部分（会话 cell 回写、事件呈现的完整映射、审批面板接协议、
  `/new` 的代次作废）仍按「进程内」假设写——协议模式下这些**未必**都对。
- **取消不发 `RunCancel`**：`RunStart` 的 ack 不带 `run_id`（协议面拿不到），所以协议模式
  的取消只停本端泵（`cancel` 旗标），daemon 侧该 run 会跑到终态——**这正是 M4 想要的语义**
  （执行核在 daemon），但「真取消」需要先在协议面拿到 run_id。
- **`policy` / `attachments` 参数在协议实现里未使用**（策略在 daemon 侧定；附件属
  `RunStart` 未承载的面）——签名照收是为了与 `RunFn` 同型。
- ~~**M5（守卫入 CI）未做**：AC-2「`run_once_in_session(` 调用点唯一」仍未达
  （`run_driver.rs` 1 + `run.rs` 2 + `cli/main.rs` 2）~~ → **已达成**：M5 结构断言入
  `unit` 门禁（ADR-138，棘轮形态）；AC-2 终态 **5 → 1**（`run_once_dispatch` 唯一分派入口，
  ADR-148，断言改为 `assert_eq!(total, 1)`）。
- ~~旧账未清：`ArtifactCreated` 未接发布点 · 事件容量未接 config~~ → **已清**：
  `ArtifactCreated` 有真生产者（ADR-147）；容量接 `run.eventCapacity`（ADR-137）、
  策略接 `run.eventBackpressure`（ADR-139）。

## 6. 结果

M4：**AC-7 的「杀 TUI 后 run 继续到终态」达成**（三条 e2e 实测 + 7 条单元判据）。
~~**仍未做**~~ → **后续已做**：AC-7 的 e2e 形态（重开 TUI 显示回放，ADR-140/141）·
协议回放走 `TuiDocument` 富块（ADR-142/143/145）· M5（ADR-138）· AC-2 终态 5→1（ADR-148）。
**#232 已于 2026-12-31 关闭**（AC-3 6/8，两项拆出 #233/#234）。
