# ADR-033：子代理编排与多 Agent 协作（subagent / intercom / 蜂群）

- **状态**：accepted（2026-10-13 proposed；业主于 2026-11-08 裁定转 accepted——#173 M4 前置）
- **关联**：[adr-031](adr-031-background-task-wake.md)（Run 终止与事件派发模式）、#162（`subagent-orchestration` 内置技能占位）、pi-subagents（对标参考）
- **定位**：soxbot 从单 agent → 多 agent 协作的能力基建。

## 1. 背景与问题

soxbot 现状：单 agent 主循环（`run_once_in_session`）+ advisor（单轮顾问调用）。业主需求：
1. **子任务委派**：主 agent 可把子任务派给子 agent（独立上下文、独立工具集、结果汇合）。
2. **跨会话通信（intercom）**：多个 pi/soxbot 进程间消息传递（planner-worker / 跨会话上下文共享）。
3. **蜂群协作**：多 agent 并行写作 / 评审 / 探索（对标 pi-subagents 的 council / fanout / rolling handoff）。

## 2. 设计（方案层面，待 v0.6 细化）

### D1：子代理抽象

- `Subagent`：独立 Run（独立 session / 独立 context window / 可选独立 model / 受限工具集）。
- 派生方式：主 agent 通过 `delegate(goal, config)` 工具调用发起；或 TUI `/spawn <agent>` 手动发起。
- 结果汇合：子 Run 结束后 `RunEvent::SubagentFinished` 携带摘要注入主会话。
- 上下文隔离：子 agent 不继承主会话历史（除非显式 fork）。

### D2：bounded handoff 模型（对标 pi-subagents）

- **单次委派**：主 agent 发一个子任务，等待结果（同步阻塞或异步回调）。
- **并行 fanout**：主 agent 发 N 个子任务并行执行，全部完成后汇合（对标 `runs.all`）。
- **流式 handoff**：子 agent 完成后可 steer / resume（对标 pi `runs.steer`）。
- **深度与预算**：子 agent 可再派子 agent（深度限制）；每层工具调用预算。

### D3：intercom（跨进程会话通信）

- 本机 Unix socket 或命名管道（soxbot 已有 server crate 基建，#108）。
- 会话发现：本机所有 soxbot 进程注册到共享目录（`~/.soxbot/sessions/active/`）。
- 消息原语：`send(to, msg)` / `ask(to, msg)` / `handover(to, task)`。
- 与 pi intercom 对齐（便于 pi/soxbot 混合协作）。

### D4：蜂群模式

- **council**：多个 advisor 并行评审同一决策，supervisor 汇总（对标 pi council-mode）。
- **rolling fanout**：一组子 agent 轮流执行长任务（前一个完成触发下一个）。
- **mission**：多 agent 共享一个 mission 状态（目标 / 预算 / 进度）。

### D5：安全与治理

- 子 agent 工具集受限（不可任意提权）。
- 并发上限（防 fork 炸弹）。
- 写操作隔离（worktree 隔离或共享 cwd 受控）。
- 预算硬上限（token / 成本 / 时长）。

## 3. 开放问题（待业主裁决）

| OQ | 问题 | 建议默认 |
| --- | --- | --- |
| OQ-1 | 子 agent 上下文继承：完全隔离 vs fork 主会话 vs 显式注入 | 完全隔离（默认）+ fork（显式） |
| OQ-2 | intercom 传输：Unix socket vs 文件信号 vs 复用 #108 server | 复用 #108 server（已有基建） |
| OQ-3 | 蜂群调度：主 agent 主动派发 vs TUI 手动 vs 两者 | 两者（工具调用 + TUI 命令） |
| OQ-4 | 子 agent model 选择：继承主 vs 独立配置 vs 专角色 | 独立配置 + 角色默认（advisor 已有先例） |
| OQ-5 | 与 pi intercom 协议对齐：完全兼容 vs soxbot 自有 | soxbot 自有（pi 协议可后续适配层） |

## 4. 里程碑（v0.6 拆分建议）

- **M1**：子代理抽象 + 单次委派（D1 + D2 单次）。
- **M2**：并行 fanout + 结果汇合（D2 fanout）。
- **M3**：intercom 本机通信（D3 + OQ-2）。
- **M4**：蜂群模式 council + rolling（D4）。
- **M5**：安全治理与预算（D5）。

## 5. 与现有架构的关系

- 复用 #108 server crate（Unix socket 基建）。
- 复用 `run_once_in_session`（子 Run 即一个 RunOnce）。
- 复用 advisor 模型（多 advisor = council 的退化形态）。
- 复用 `RunEvent`（新增 SubagentFinished / IntercomMessage 变体）。

## 6. 本批范围

**仅出方案（本 ADR）**，不实现。#162 的 `subagent-orchestration` 技能先放提示面占位（描述未来能力，引导主 agent 在能力落地后使用）。实现排 v0.6，按 M1–M5 拆分另立 Issue。

## 7. 附录（2026-11 补记）：D1 观测面落地与契约兼容说明

> 本节为**实现期补记**，不改变 §1–§6 的裁定；记录 M1 观测面（TUI 树形状态区）
> 落地时对公共 API 的**新增**改动，供 `check-contract-compat.sh` L2 判定。

### 7.1 为什么先做观测面

§2 D1 原本只要求「子 Run 结束 ⇒ 结果汇合」。落地时发现一个结构缺口：子 Run 的事件在
`execute_delegate_subagent` 内被 `|_| {}` **整条丢弃**，父 TUI 只看得见一条 `delegate`
工具的 `ToolStarted/ToolFinished`。这意味着即便 M2 的 fanout 做出来，用户也**无从知道**
有几个子代理在跑、各自在干什么、谁派的——「多 agent 协作」在黑箱里无法运维。
故先补观测面（本附录），fanout 语义留 M2。

### 7.2 新增的公共面（**纯增量，无破坏**）

| 载体 | 改动 | 兼容性 |
| --- | --- | --- |
| `RunEvent` | 新增 `SubagentStarted` / `SubagentProgress` / `SubagentFinished` 三变体 | **纯增量**。`RunEvent` 是 `pub enum`，下游 `match` 需补 arm——本仓内 4 处（`tui_bridge` / `runtime` wire 路由 / journal sink 兜底 / 各测试）已同批补齐；仓外无消费者（`RunEvent` 未上 wire，见 7.3） |
| `DelegateExecutor` | 闭包签名 `Fn(&str, Option<&str>)` → `Fn(&str, Option<&str>, &mut dyn FnMut(&RunEvent))` | **破坏性类型变更**，但该 alias 只有一个构造点（`runtime::run_once`）与一个调用点（`core` 主环拦截臂），二者同批改动；无仓外实现者 |
| `StatusArea` / `TaskNode` / `TaskKind` / `TaskState` | **新增**模块 `shell-tui::status_area` | 纯新增 |
| `FrameCtx` | 新增字段 `status_area: Option<&StatusArea>` | `FrameCtx` 是 `pub struct` 且**字段全 pub、无 `..Default::default()` 构造**，故加字段对仓外构造者是破坏性的。仓内 8 处构造点已同批补齐（全部传 `None` 或 `Some(&status_area)`） |
| `strs` | 新增 `STATUS_ROOT` / `STATUS_MORE` / `STATUS_DETAIL_SEP` | 纯新增 |

**判定**：以上均未触及 `proto/`、`docs/schema/`、wire 字段 ⇒ L3/L4 无字段级风险；
L2 要求的「兼容说明」即本节。

### 7.3 为什么三个新事件**不上 wire**

与 `BackgroundTask*` 同组（见 `runtime::run_once_with_prompt` 的跳过臂）：它们是
**进程内呈现事件**，只喂本进程 TUI 的状态区树。RPC 消费方对子代理的观测口径是
`delegate` 工具自身的 `ToolStarted` / `ToolFinished`（子代理结果就是一条 tool_result）。
把它们上 wire 就要把「子会话 id / 角色 / 耗时」固化成对外契约，而该形状尚未定版
（M2 fanout 会再动一次）⇒ 现在冻结是过早承诺。

### 7.4 呈现层口径

- **一行摘要 + 一棵树**并存，不互相替代：`bg_task_line` 回答「有多少在跑」（一眼），
  树回答「是哪些、谁派的、在跑什么」（层级）。
- **硬行数上界** `status_area::MAX_LINES = 6`：状态区钉屏底，每多一行正文就少一行；
  fanout 一次能派出 N 个，无上界会吃光屏幕。超界时显式画 `… 还有 N 项`（ADR-018 不静默）。
- **终态即移除**（`retain_active`）：状态区是活状态，历史在 transcript 的 `delegate`
  工具块里；终态项滞留会让状态区变成第二份历史。
- **子代理正文不倒灌**：只转发子 Run 的 `ToolStarted`（→ 更新「在跑什么」），
  `TextDelta` 等正文一律留在子会话（§2 D1「上下文隔离」）。

### 7.5 D5 预算护栏前移（2026-11 补记；业主裁定 B→A）

> M5（§4 安全治理与预算）在 M1 fanout **之前**落地——护栏先于能力，
> 不给 fanout 留「先放闸后装闸」的风险窗口（C6：现状无任何 token/成本/总数预算）。

**配置面**（`config.json` 新增 `delegate` 段，camelCase；缺省 = 保守护栏开）：

| 键 | 缺省 | 语义 |
| --- | --- | --- |
| `delegate.maxSubagents` | 8 | 单次主 Run 累计派生上限；超限 fail-closed（错误文本入 tool_result）；`0` = 关闭（启动 stderr 告警） |
| `delegate.maxConcurrent` | 4 | 并发上限（fanout worker 池大小）；T2 起**缺省 4**（旧缺省 1 使 fanout 实际串行，业主裁定「该用就用」）；`0` 视作 1 |
| `delegate.timeoutSecs` | 3600 | 单子 Run 墙钟上限；超时经**子 Run 专属 cancel 通道**收口（父通道不动——取消子代理不连坐父 Run）；`0` = 关闭（告警）。**2026-12-18 起缺省 3600**（`9fb8e8ad`：原 600s 对长任务是假护栏，卡住改由 `idleTimeoutSecs` 300s 判死） |
| `delegate.maxTokens` | 0 | 单子 Run input+output 累计上限（经 `Usage` 事件聚合）；`0` = 关闭 |

**实现落点**：`runtime::run::DelegateBudgetState`（`Mutex` 计数，父 Run 级共享；
RAII guard 保证失败路径释放并发计数）+ `budget_exceeded` 判定。看护线程用
`std::thread::scope`（无 unsafe；core 保持 tokio-free）。超限交付口径：`ok=false`
+ 原因文本（诚实交付，ADR-018 不静默）。

**观测/文案面**：i18n 新增 5 键（`RtRunDelegateBudgetCountExceeded` /
`Concurrency` / `Timeout` / `Tokens` / `BudgetDisabled`），走既有 `Key::render`
三语面，无裸字面量（i18n 基线不放松）。

### 7.6 M2 并行 fanout 落地（2026-11 补记；业主裁定 B→A 的 A 步）

> 护栏（§7.5）先于本节能力落地；C4（§7.5 留下的并行 open 风险）随本节一并修复。

**工具面（路线甲，`tasks` 数组）**：`delegate` 新增可选 `tasks` 参数——
`[{goal, role?}, ...]`，单次调用 ≤ [`MAX_FANOUT = 8`] 项；`tasks` 存在即走批量
语义，缺失回退单任务形态（**单 delegate 调用字节级不变**——AC-6 口径）。
批量结果**等长同序**回传（`DelegateBatchOutcome.results[i]` 对应 `tasks[i]`），
tool_result 正文逐任务编号交付（`== task N (ok|failed) ==`），整批汇总 `ok`
（任一失败 ⇒ false）。单任务臂 / 批量臂由 `parse_args` 按形状分派（返回三元组）。

**执行核（runtime）**：`execute_delegate_batch`——`std::thread::scope` 派
`min(maxConcurrent, tasks.len())` 个 worker；任务索引队列（`Mutex` 计数器）+
结果槽（`Mutex<Vec<Option<_>>>`）保证稳定序合并；每子任务独立 `try_acquire`
（D5 护栏逐个放行，拒绝 ⇒ 槽位 fail-closed 文本，不整批连坐）；事件经
`mpsc` 归并回主线程父回调（`&mut dyn FnMut` 不跨线程——与 D5 看护同纪律）；
无 unsafe、无新依赖、core 保持 tokio-free。实测真并发：两子任务各延迟 1.5s、
`maxConcurrent=2` ⇒ 总耗时 1.8s（串行下限 3s）。

**C4 修复（并行 open 误杀）**：`SessionStore::open_skip_recover`（跳过 E5
`recover_unfinished`）+ `RunOverrides.skip_recover`（派生链恒 true）。E5 的
「`queued|running ⇒ Interrupted`」是**进程启动**时清理崩溃残留的语义；并行
fanout 下子 Run 与父 Run 同时 open 同一 index.db，先到者的 recover 会把仍在
运行的兄弟 Run 误标 Interrupted。子 Run 由活着的父进程派生 ⇒ 崩溃恢复语义不
适用。CLI/TUI 主面恒 false（缺省字节级不变）。

**事件/观测面**：批量臂 `SubagentStarted` 即刻逐个派发（probe id = `sub-N-M`）；
worker `ToolStarted` 经 channel 归并为 `SubagentProgress`（同款 probe id）；
`SubagentFinished` 带真子会话 id。批量 seam 未接线而模型发 `tasks` ⇒ fail-closed
拒文本 + 已 Started 节点以 ok=false 终结（状态区树不悬挂）。

**留痕面**：每子会话 `delegate.spawned` + 父会话逐子任务 `delegate.finished`
（payload 带 `fanoutIndex`）；复用父 Run 共享 store（不二次 open）。留痕职责
收在单任务核 / 批量核（`run_delegate_child` 不落痕——它不知 parent id）。

**实测撞出的真缺陷（已修）**：worker `move` 闭包持有 `tx` 克隆但原始 `tx`
活到 scope 结束 ⇒ 主线程 `rx.recv()` 永不返回（死锁，测试挂满 150s）；
修：scope 内 spawn 完立即 `drop(tx)`。

**兼容判据**：`AgentLoop` 新增 `delegate_batch_executor` 字段（`None` = 缺省
= 现状）；`run_once_with_prompt` 末尾追加参数（既有调用点补 `None`）；
`parse_args` 返回三元组（core 内部 seam，无外部消费者）。均未触及 `proto/`、
`docs/schema/`、wire 字段 ⇒ L3/L4 无风险。
