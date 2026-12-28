# ADR-031：后台任务句柄与唤醒——`wake=task_result`（长工具不锁回合）

- **状态**：accepted（2026-10-12，业主批准；S2 终评干净 0B+0M+3m+1n，3m 已修订 1n 留实现）
- **参考**：[从请求-响应到事件驱动：长周期 Agent 系统的内核设计](https://holon.run/zh-CN/blog/event-driven-kernel) §`wake=task_result` 分类
- **关联**：[#154](https://github.com/soxbot/soxbot-core/issues/154)（实现载体）、[adr-029](adr-029-interrupt-blocking-read.md)（T_idle 超时包装层——后台任务期间回合仍受 T_idle 兜底）、[adr-030](adr-030-context-provenance.md)（`task.finished` 载荷适用 provenance 边界）、[adr-014](adr-014-concurrency-model.md)（Run 级串行——后台任务并行在工具执行层，不违反 Run 级串行）、[adr-015](adr-015-session-state-memory-model.md)（无锁约束——完成队列用 `std::sync::mpsc`，不引 Mutex）
- **S2 评审**：issue-reviewer（glm-5.3），v1 报告见 `/tmp/adr031-review.md`；v2 修订回应全部 findings

> **v2 修订摘要**（2026-10-12，回应 S2 评审）：
> - **B1**：`task.finished` 注入角色 `Role::Tool` → **`Role::User`**（OpenAI `Role::Tool` 需 `tool_call_id` 匹配，bash_bg 无待匹配 tool_call）
> - **B2**：新增 **D6 Run 终止策略**（Run 自然结束 ⇒ 立即返回 + 析构孤儿报告）
> - **B3**：新增 **D7 BgTaskRegistry 所有权**（AgentLoop 持有 + ToolContext 扩展 + mpsc 完成队列）
> - **M1**：注入须在 **非重试轮**（`is_retry_pass == false`）
> - **M2**：新增 **D9 RunEvent 变体**（BackgroundTaskStarted/Finished/Orphaned）
> - **M3**：完成队列 = **`std::sync::mpsc`**（无锁，不跨 await）
> - **M4**：bash_bg schema **对齐 bash**（去掉 `cwd?`/`timeout?`，超时走 BashConfig）
> - **M5**：AC-3 并发上限默认 **4**（M1 实测后可调）
> - **M6**：析构 **kill + report**（不静默杀）
> - **M7**：补 **TC-6**（T_idle 回归）+ **TC-7**（provenance 边界）
> - **m1-m5 / n1-n2**：行号修正 / task_id 格式 `bg-{seq}` / 超时行为 / 工件存储 / advisor Out of scope / schema 类型 / ADR-014 关系
>
> **v3 修订摘要**（2026-10-12，回应 S2 复评 0B + 3M + 2m）：
> - **New-M1**：D5 provenance 边界扩展——`ChatMessage` 加 `is_tool_output: bool` 标记，wire 据此包裹（非依赖 Role）；ADR-030 amended 同步
> - **New-M2**：D6/D10 孤儿事件派发改 run() 清理阶段（Finished 之前）+ Drop 只 kill
> - **New-M3**：D8 澄清 ADR-015 RefCell 禁令仅限 session state（BgTaskRegistry per-Run 可用 RefCell）
> - **New-m1/m2**：D7 Receiver 归属 BgTaskRegistry + output_dir 由 runtime 传入
>
> **v4 修订摘要**（2026-12-28，#227，业主批准 D1-D4）：D6/D10 收窄至**私有注册表**
> （Run 级生命周期）；**会话级注册表**（TUI 共享实例）⇒ 任务跨 Run 存活 + 空闲完成唤醒（§9）。

## 1. 背景

sox.bot 的回合执行模型是**同步回路**：

```text
Agent 发起 bash 工具 → 回合阻塞等结果 → 拿到结果才继续下一轮推理
```

对秒级命令没问题，但真实工作流里已有**分钟~十分钟级**的等待（`cargo test` 全量 ~7min、
`release-gate.sh` ~40min、`negative-tests` ~18min）。当前回合在工具执行期间**完全阻塞**——
Agent 无法并行做其他事，操作者也无法在等待期间继续对话。

Holon 文章的判定：长周期 Agent 系统必须支持**任务异步化 + 完成唤醒**（`wake=task_result`），
否则要么锁回合（当前）、要么轮询（浪费）。pi 的对应物 = `bg_wait` / async subagent 的
原生完成通知（session-scoped，完成时唤醒会话）。

本 ADR 决定 sox.bot 引入后台任务句柄与完成唤醒的**第一步形态**。

### 与 ADR-014 的关系

ADR-014 规定「会话内串行」（Run 级不并行）。本 ADR 的后台任务并行性在**工具执行层**
（一个 Run 内 agent loop 同步推进，后台进程异步执行），**不违反** ADR-014 的 Run 级串行——
Run 仍然是一个接一个跑，只是工具执行不再阻塞 agent loop 的下一轮推理。

## 2. 选项（4 个开放问题，业主已裁决）

### 问题 1：工具命名与形态

| # | 方案 | 说明 | 判定 |
| --- | --- | --- | --- |
| A | **独立 `bash_bg` 工具** | 新工具，返回 `task_id`；复用 bash 执行核（spawn/审批/超时）但返回值语义不同 | **采纳** |
| B | `bash` 加 `background: bool` 参数 | 单工具分支，`true` 返回 `task_id`、`false` 返回 `stdout` | 否（返回值类型分支会让契约复杂） |

### 问题 2：完成注入时机

| # | 方案 | 说明 | 判定 |
| --- | --- | --- | --- |
| A | **下一轮开始时注入** | 任务完成事件入队列，下一轮 round 开始时注入 messages（不打断当前推理） | **采纳（M1 先做）** |
| B | 可选即时打断 | 任务完成时中断当前推理（pi 的 `command.status/yield` 类能力） | 延后（需事件驱动内核基建） |

### 问题 3：句柄落 journal vs 纯内存

| # | 方案 | 说明 | 判定 |
| --- | --- | --- | --- |
| A | 落 journal | task_id/exit_code 写入会话史，崩溃重启后可见 | 否（混淆会话史与运行时态） |
| B | **纯内存** | 句柄只在运行时注册表，崩溃 = 如实报孤儿（AC-4） | **采纳** |

### 问题 4：输出工件截断口径

| # | 方案 | 说明 | 判定 |
| --- | --- | --- | --- |
| A | **复用 bash 既有截断** | 同上限 + 同截断标记格式 | **采纳** |
| B | 后台任务更大上限 | 后台任务输出量可能更大，单独放宽 | 否（口径不一致会让模型困惑） |

## 3. 决策

**采纳 1A + 2A + 3B + 4A，分 M1/M2/M3 三里程碑落地。S2 评审后补充 D6-D9。**

### D1：独立 `bash_bg` 工具（问题 1 → A）

- 新工具 `bash_bg`，注册到 `tools/registry.rs`，工具面独立。
- **复用 bash 执行核**：spawn 进程 / 超时 / 审批 / 截断逻辑走 bash 工具既有路径，
  但**返回值不同**——`bash_bg` 立即返回 `task_id`（字符串句柄），不等进程退出。
- **schema 对齐 bash**（M4 修订）：`{ command: string }`——**去掉 `cwd?`/`timeout?`**
  （既有 bash 无此参数，同能力组内参数形态一致；超时走 `BashConfig.timeout` config 级）。
- **task_id 格式**（m2 修订）：`bg-{seq}` 递增（seq 由 BgTaskRegistry 分配），便于日志/测试定位。
- **超时行为**（m3 修订）：超时 ⇒ kill 子进程 ⇒ `task.finished`（exit_code = 124/超时标记），
  与 bash 工具超时即 kill 行为一致（`bash_tool.rs:101-107`）。
  > **#174 兑现记录（2026-10-22，见 [adr-036](adr-036-process-tree-lifecycle.md)）**：本条此前是
  > **纸面承诺**——`BgTaskRegistry::new` 只收 `output_dir`/`sandbox_root`，**完全没接 `BashConfig`**
  > （`grep timeout` 在本文件对应实现 `bg_registry.rs` 中 0 命中），后台任务**永不超时、永不回报**。
  > 现由 `BgTaskRegistry::from_bash_config` + 20ms `try_wait` 轮询 + 整组终止实装；
  > 且旧监控线程 `wait_with_output()` 等的是**管道 EOF**，孙进程逃逸时 `task.finished` 永不发出 ——
  > 一并改为「独立读线程 + 上限收尸」。
  >
  > **M4 部分废止**：本条上文「schema 对齐 bash（去掉 `cwd?`/`timeout?`）」中关于 `timeout?` 的部分
  > 已被 adr-036 P0-4 取代——`bash` 补了 `timeout?`（旧文案声称有此参数但 schema 没有，属漂移），
  > 故 `bash_bg` 同步补 `timeout?`，「同能力组参数形态一致」的**原意**得以保留。`cwd?` 仍不提供。

### D2：下一轮开始注入（问题 2 → A，M1）

- 任务完成事件 `task.finished`（含 task_id / exit_code / 输出工件指针）入**完成队列**。
- **注入角色**（B1 修订）：`Role::User`（**非** `Role::Tool`）——OpenAI wire 侧 `Role::Tool`
  要求 `tool_call_id` 匹配前序 `tool_calls`，bash_bg 已在当轮返回 task_id，无待匹配 tool_call；
  `Role::User` 在双 provider 协议合法，内容为结构化文本：
  ```text
  [后台任务 bg-3 完成] exit: 0
  {输出工件截断后的内容}
  ```
- **注入点**（M1 + m1 修订）：`agent/run.rs` 主循环 round 开始处——cancel 检查块（约 line 185-189）
  **之后**、`is_retry_pass` 消费**之后**——**仅在非重试轮**（`is_retry_pass == false`）注入；
  重试轮（`is_retry_pass == true`）跳过注入（避免篡改被重试的 messages，违反 #152 T5 重发语义）。
- **不打断当前推理**：任务完成不中断进行中的 round；最迟下一轮开始时模型可见。
- M3 评估是否需要 B（即时打断）——需要事件驱动内核，非本 ADR 范围。

### D3：纯内存句柄（问题 3 → B）

- 后台任务句柄（task_id → 进程 handle + exit_code + 输出工件）只在**运行时注册表**
 （`BgTaskRegistry`，见 D7），不落 journal。
- journal 落盘的只有**完成载荷**（`task.finished` 作为 `Role::User` 消息）——
  那是会话史的一部分，不是运行时态。
- **崩溃/会话退出**：AC-4 要求如实报孤儿——注册表析构时未完成的任务 kill + 报孤儿
  （见 D6 Run 终止策略）。

### D4：复用 bash 截断（问题 4 → A）

- `bash_bg` 的输出工件（stdout/stderr）截断口径与 bash 工具**完全一致**
  （同上限、同截断标记格式）。
- **输出工件存储**（m4 修订）：`RuntimePaths` 下的 `bg-tasks/` 子目录（每个任务一个文件
  `{task_id}.out`）；会话结束（AgentLoop drop）时清理（孤儿任务先 kill+report 再清理）。

### D5：provenance 边界（对齐 ADR-030 amended）

- `task.finished` 载荷作为 `Role::User` 消息注入时，**适用 ADR-030 的 provenance 边界标注**
  （工具输出是数据/证据，非指令）——后台任务输出同样是外部数据，不因异步而获豁免。
- **New-M1 修订**：ADR-030 v1 wire 层（`client.rs:931`/`1259`）仅包裹 `Role::Tool`，
  `Role::User` 的 task.finished 不被包裹 ⇒ 注入缺口。**ADR-030 amended**（见下）扩展边界机制：
  - `ChatMessage` 新增 `is_tool_output: bool` 标记（非依赖 Role 类型）；
  - wire 层检测 `is_tool_output` 标记包裹 provenance 边界（`Role::Tool` 消息自动 `is_tool_output=true`，
    task.finished 的 `Role::User` 消息显式设 `is_tool_output=true`）。
- 这落地了 ADR-030 option C（协议层 provenance 字段）的提前形态——`is_tool_output` 是 `origin` 枚举的简化首版。

### D6：Run 终止策略（B2 + New-M2 修订）

- **Run 自然结束**（`finish_reason=stop`，agent loop 退出）时，若仍有后台任务在跑：
  - **立即返回**（不阻塞等待后台任务完成——与「不锁回合」原则一致）。
  - **孤儿报告派发**（New-M2 修订）：**在 `run()` 清理阶段**（`RunEvent::Finished` 派发**之前**），
    agent loop 检查 BgTaskRegistry 未完成任务，逐个派发 `RunEvent::BackgroundTaskOrphaned`
    （含 task_id + command）+ kill 子进程。
  - **Drop 只 kill**：`AgentLoop`/`BgTaskRegistry` 的 Drop 只负责 kill 残留进程（不派发事件——
    `on_event` 借用在 `run()` 返回时已释放，Drop 中不可用）。
- **结果丢失诚实记录**：未完成任务的输出不会进会话史（纯内存 D3），只通过 orphaned 事件
  告知操作者「这些任务没跑完就被终止了」。
- **不选 B（等待完成）**：违背后台初衷（锁回合）。**不选 C（可配超时）**：增复杂度，M1 先做 A。

### D7：BgTaskRegistry 所有权与数据流（B3 修订，新增）

```text
runtime 构造 BgTaskRegistry
  ├→ AgentLoop 新增 &BgTaskRegistry 引用字段（run.rs AgentLoop struct）
  ├→ ToolContext 新增 bg_registry: Option<&BgTaskRegistry>（构建式，不扰动既有调用点）
  │    └→ bash_bg exec 时通过 ToolContext 拿 registry.register(command) → task_id
  └→ 完成队列 = std::sync::mpsc::Receiver<TaskFinished>
       ├→ Sender 由监控线程持有（每个后台任务 spawn 一个轻量监控线程 waitpid）
       └→ Receiver 由 AgentLoop 持有，round 开始时 try_recv() 非阻塞消费
```

- **BgTaskRegistry 归属**：`AgentLoop` 新增 `&BgTaskRegistry` 引用字段，由 runtime 构造并传入。
- **ToolContext 扩展**：新增 `bg_registry: Option<&BgTaskRegistry>`（构建式——既有调用点
  传 `None`，bash_bg 工具的 exec 函数断言 `Some`）。
- **完成队列**：`std::sync::mpsc::Sender/Receiver<TaskFinished>`——写端由监控线程持有
 （`Sender` Clone），读端 agent loop 用 `try_recv()` 非阻塞消费。
- **Receiver 归属**（New-m1 修订）：BgTaskRegistry 内部创建 channel 并持有 `Receiver`，
  AgentLoop 经 `&BgTaskRegistry` 调 `bg_registry.try_recv_finished()`——只需传一个参数
  （`&BgTaskRegistry`）给 AgentLoop。
- **工件存储路径**（New-m2 修订）：BgTaskRegistry 存储 `output_dir: PathBuf`（由 runtime
  从 `RuntimePaths.bg-tasks/` 构造时传入），bash_bg exec 经 `ctx.bg_registry.output_dir()`
  获取——core 不依赖 runtime，路径经 registry 传入。

### D8：完成队列并发模型（M3 + New-M3 修订，对齐 ADR-015）

- **`std::sync::mpsc`**（非 Mutex、非 tokio channel）：
  - ADR-015 要求无锁、单属主——`mpsc` 是单读多写无锁队列，符合约束。
  - agent loop 是同步函数（`run.rs:111`，非 async），不能用 tokio channel。
  - `Sender::clone()` 让每个监控线程持有一端，`Receiver::try_recv()` 不阻塞 agent loop。
- **不跨 await**：agent loop 全程同步，`try_recv()` 不涉及 async，不触发 `clippy::await_holding_lock`。
- **RefCell 范围澄清**（New-M3 修订）：ADR-015 的 RefCell 禁令仅限 **session state**（A′ arena）；
  BgTaskRegistry 是 **per-Run 运行时设施**（单线程、不需 Send），`register()` 用 `RefCell`
  实现内部可变性——不违反 ADR-015（禁令范围是 session state，不是 per-Run 设施）。

### D9：RunEvent 后台任务变体（M2 修订，新增）

`events.rs` 新增三个变体（TUI 消费，不依赖 messages）：

```rust
RunEvent::BackgroundTaskStarted { task_id: String, command: String }
RunEvent::BackgroundTaskFinished { task_id: String, exit_code: i32, summary: String }
RunEvent::BackgroundTaskOrphaned { task_id: String, command: String }
```

- **TUI 消费**：M2 的 TUI 工具块通过 RunEvent 呈现后台任务状态（运行中/完成/孤儿），
  不需要解析 messages（messages 是给模型的，RunEvent 是给 TUI 的）。
- **summary**：输出工件的截断摘要（D4 口径），供 TUI 工具块预览。

### D10：析构行为（M6 + New-M2 修订）

- **run() 清理阶段 = kill + report**（不「静默」杀）：
  - agent loop 在 `RunEvent::Finished` 派发**之前**，检查 BgTaskRegistry 未完成任务：
    1. 派发 `RunEvent::BackgroundTaskOrphaned`（含 task_id + command）——report；
    2. kill 子进程（SIGTERM）。
  - kill + report = 操作者可见任务被终止（非静默），符合 AC-4「不静默杀」。
- **Drop = 只 kill**（New-M2 修订）：`AgentLoop`/`BgTaskRegistry` 的 Drop 只 kill 残留进程
  （`on_event` 借用已释放，无法派发事件）——Drop 是 run() 清理的兜底（防 run() 异常退出漏 kill）。
- **AC-4 措辞调和**：「不静默杀」= 不 silent kill（kill 但不告知）；D10 是 kill + 告知（report）。

## 4. 后果

- **代价**：
  - 新增 `bash_bg` 工具 + `BgTaskRegistry`（runtime 侧）+ 完成队列（mpsc）+ 注入点改动 + 3 RunEvent 变体。
  - `ToolContext` 新增 `bg_registry` 字段（构建式，既有调用点传 `None`，不扰动）。
  - TUI 面：工具块需呈现后台任务状态（运行中/完成/孤儿）+ task_id 关联（M2）。
  - 测试：TC-1~TC-7（注册表生命周期 / 回合可交互 / 并发上限 / 孤儿报告 / e2e 唤醒 / T_idle 回归 / provenance）。
- **收益**：
  - 长工具不再锁回合——操作者可在 `cargo test` 跑期间继续对话。
  - 为 negative-tests 全量转后台「吃自己的狗粮」铺路（M3）。
  - 与 pi 的 `bg_wait` / async subagent 对齐（session-scoped 纯内存 + 完成唤醒）。
- **风险/限制**：
  - **同步回路限制**：M1 只做「下一轮注入」，任务完成到模型可见有最坏一轮延迟
    （当前 round 必须先结束）——诚实记录，不假装即时。
  - **Run 自然结束丢结果**：Run 结束时未完成任务的结果不进会话史（D6），只报孤儿——
    这是「不阻塞」的代价，诚实记录。
  - **纯内存 = 崩溃丢句柄**：崩溃后无法恢复后台任务状态，只能报孤儿——这是 D3 的设计意图
    （诚实优于假恢复），不是缺陷。
  - **并发上限**：AC-3 默认上限 4（M5），M1 实测后可调。

## 5. 待验证事项

1. **B（即时打断）的必要性**：M1 上线后，实测「下一轮注入」的延迟是否可接受；
   若操作者频繁需要即时打断，进事件驱动内核 spike（可能催生 ADR-032）。
2. **并发上限实测**：M1 默认 4，实测后调整（AC-3）。
3. **`max_output` 可选参数**：M2 评估后台任务是否需要更大输出上限（D4 默认复用 bash 截断）。
4. **TUI 呈现细节**：后台任务状态栏 / 工具块 task_id 关联 / 完成通知交互——M2 TUI 设计时细化。
5. **advisor 后台化**（m5）：advisor 调用可慢（跨 provider 咨询），是后台化的潜在受益者；
   **本 ADR Out of scope**——advisor 后台化属未来方向，不涉及。

## 6. 替代方案

- **2B（即时打断）**：需要事件驱动内核（Agent 推理可被外部事件中断）——sox.bot 当前是
  同步回路，改造量大；M1 先做 2A，B 延后评估。
- **3A（落 journal）**：崩溃后可恢复——但 journal 是会话史（messages），混入运行时态
  （PID/exit_code）会让 journal 语义膨胀、回放复杂化；pi 的 `bg_wait` 也是纯内存。
- **4B（更大上限）**：口径不一致会让模型看到不同格式的输出，困惑；复用 bash 截断更稳。
- **B1-B（合成 Assistant+Tool 对）**：保 `Role::Tool` 语义但需伪造 tool_call_id——
  污染会话史、回放复杂化；`Role::User` 注入更协议安全。

## 7. 验证方法（M1 范围）

| TC | 用例 | 门禁 | 对应 AC | 回应 |
| --- | --- | --- | --- | --- |
| TC-1 | 注册表生命周期（启动→句柄→完成→派发 task.finished） | unit | AC-1 | — |
| TC-2 | 后台任务期间回合可交互（TUI 夹具） | unit/e2e | AC-2 | M2 |
| TC-3 | 并发上限（默认 4）拒绝 | unit | AC-3 | M5 默认值 |
| TC-4 | 会话退出孤儿报告（kill + report） | unit | AC-4 | M6 析构行为 |
| TC-5 | e2e：真实 sleep 命令端到端唤醒（mock 提供方驱动两轮 round） | e2e | AC-1/AC-2 | M3 ✅ |
| TC-6 | **T_idle 回归**：后台任务期间回合仍受 T_idle 兜底（ADR-029） | unit | 回归 | M7 补 |
| TC-7 | **provenance 边界回归**：`task.finished` 载荷（Role::User）带 ADR-030 边界（**双 provider wire 路径**：OpenAI `openai_content` + Anthropic `anthropic_content` 均断言边界哨兵） | unit/e2e | 回归 | M7 补 |

- **回归断言**：
  - TC-6：后台任务执行期间，agent loop 的 FixedIdle 包装层（ADR-029）仍生效——
    若 agent 无响应，T_idle 超时仍触发（后台任务不改变 T_idle 语义）。
  - TC-7：`task.finished` 作为 `Role::User` 注入时，内容被 ADR-030 provenance 边界包裹
    （测试断言边界文本出现在线上载荷、不出现在 journal/TUI）。

## 8. 里程碑视图（对齐 #154 §6）

| 里程碑 | 范围 | 门禁 |
| --- | --- | --- |
| **M1** | `runtime` 注册表 + 事件模型（RunEvent 3 变体）+ mpsc 完成队列 + 注入点（Role::User，非重试轮）+ 析构孤儿（无 TUI 面，纯 core/runtime 单测） | unit TC-1/TC-3/TC-4/TC-6/TC-7 |
| **M2** | `bash_bg` 工具面 + TUI 呈现 + 完成注入 | unit TC-2 + TUI 夹具 |
| **M3** | e2e + 门禁接入（negative 全量转后台——吃自己的狗粮） | e2e TC-5 ✅ |

> **本 ADR 覆盖 M1 决策骨架（含 S2 修订）；M2/M3 的 TUI 与门禁接入细节在实现前细化。**

## 9. v4 修订（2026-12-28，#227）：会话级生命周期 + 完成唤醒

> 状态：accepted（业主批准 D1-D4；载体 Issue #227，拆分自实测反馈）。
> 本节修订 **D6/D10** 的适用范围，并新增 **D11 空闲唤醒**；其余决策（D1-D5、D7-D9）不变。

### 9.1 背景（业主实测事故）

模型在回合内派发 `bash_bg` 并声明「等 bg-x 报告回来再继续」⇒ Run 自然结束 ⇒
D6/D10 清理阶段把在途任务**全部杀死**；或任务在 idle 期间自行完成/报错退出——
会话都永远不会继续：完成事件只在 Run 存活期间的轮首注入，idle 后无任何唤醒路径。
「完成唤醒」（本 ADR 标题承诺）在 TUI 主会话场景失效。

### 9.2 决策（按注册表归属分叉）

| 注册表形态 | 使用方 | Run 结束清理（D6/D10） | 完成事件消费 |
| --- | --- | --- | --- |
| **私有实例**（`RunOverrides.bg_kill = None`） | CLI `-p` / 派生链 / 测试面 | 照旧：orphaned + kill_all（Run 级生命周期） | Run 轮首注入 |
| **会话级共享**（`bg_kill = Some(Arc<…>)`） | TUI 主会话 | **跳过**（`AgentLoop.bg_kill_on_end = false`）：任务跨 Run 存活 | 下一 Run 轮首注入；或 **D11 空闲唤醒** |

判据 = 「注册表是否由调用方携带共享」——与 `bg_kill` seam 的既有语义（#esc-stop-all）
同源，不新增配置项；runtime 侧 `loop_.bg_kill_on_end = bg_kill.is_none()` 一行接线。
Drop 兕底不变：退出 TUI ⇒ Arc 析构 ⇒ 杀残留进程（进程级清理语义保留）。

### 9.3 D11：空闲完成唤醒（TUI）

会话**完全空闲**（无 Run / 无 ack 展示窗 / 无契约在途 / 无审批等待）时，每帧消费完成队列：

1. **呈现同链**：`TaskFinished` 重注入正常事件管线（状态区收口/告警行——与 Run 线程派发同链，不另造呈现面）；
2. **合成唤醒**：死因 ≠ `KilledByUs` 的报告聚合为一条合成消息（task_id + 死因 + exit code + 耗时 + 摘要截断 400 字符）入 `run_queue`，经出队门起新 Run——模型看到死因并继续处理；
3. **防风暴**：每任务恰消费一次（`try_recv` 移除）⇒ 每任务至多唤醒一次；同 tick 多完成批量合并为一条消息；
4. **`KilledByUs` 不唤醒**：我方终止（Esc 全停）是预期终态（#224 语义），notice tap 已有黄行；
5. **slot 提升**：唤醒消费后 `try_promote()`（pending 队首自动启动，与 Run 线程注入点同口径）。

配套（同轮落地）：出队门从「ack 窗口到期帧」放宽为「完全空闲」（否则 idle 入队的唤醒消息无人消费）；
Esc 取消/全停清空 `run_queue` + 全停排空 steer 队列（#226 F1，取消后不再自动起新 Run）。

### 9.4 D6/D10 的 Esc 全停修订（#227 D3）

全停对后台任务的终止从「旗标式」（`request_kill()` 置位、Run 线程轮边界 drain）改为
**即时杀**：TUI 派后台线程调 `kill_all_external()`（跨线程安全；`terminate_group` 每任务
最长阻塞 KILL_GRACE=2s，不得冻结主线程）。旧形态的前提「registry 随 Run 析构、旗标
无人消费则无副作用」在会话级注册表下已失效——无活动 Run 时旗标永远无人消费。

### 9.5 后果

- **收益**：`bash_bg` 的核心承诺（完成唤醒）在 TUI 主会话真正成立；「等报告再继续」
  成为可兑现的工作流；死因（正常/报错/超时/信号）如实回报给模型。
- **代价**：idle 期间任务完成会自动起新 Run（消耗 token）——这是 `wake=task_result`
  分类的定义行为（pi 同款），且每任务至多一次、批量合并。
- **风险**：唤醒 Run 与用户手动输入可能交错——出队门保序（FIFO），且唤醒消息带
  明确系统前缀（不冒充用户输入）。
- **验证**：`adr031_v4_bg_survives_run_end_when_session_scoped`（core）+
  `esc_stop_all_cancels_everything`（D3 即时杀断言）+ `bg_wake_line_*`（唤醒文案）。
