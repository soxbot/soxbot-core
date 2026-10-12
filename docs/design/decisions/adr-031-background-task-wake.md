# ADR-031：后台任务句柄与唤醒——`wake=task_result`（长工具不锁回合）

- **状态**：proposed（2026-10-12，4 个开放问题已业主裁决，待 S2 评审 + 业主批准 ADR 后进实现）
- **参考**：[从请求-响应到事件驱动：长周期 Agent 系统的内核设计](https://holon.run/zh-CN/blog/event-driven-kernel) §`wake=task_result` 分类
- **关联**：[#154](https://github.com/soxbot/soxbot-core/issues/154)（实现载体）、[adr-029](adr-029-interrupt-blocking-read.md)（T_idle 超时包装层——后台任务期间回合仍受 T_idle 兜底）、[adr-030](adr-030-context-provenance.md)（`task.finished` 载荷同样适用 provenance 边界标注）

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
| B | 后台任务更大上限 | 后台任务输出量可能更大，单独放宽 | 否（口径不一致会让模型困惑）；如需可在 `bash_bg` 加可选 `max_output`（M2 评估） |

## 3. 决策

**采纳 1A + 2A + 3B + 4A，分 M1/M2/M3 三里程碑落地：**

### D1：独立 `bash_bg` 工具（问题 1 → A）

- 新工具 `bash_bg`，注册到 `tools/registry.rs`，工具面独立。
- **复用 bash 执行核**：spawn 进程 / 超时 / 审批 / 截断逻辑走 bash 工具既有路径，
  但**返回值不同**——`bash_bg` 立即返回 `task_id`（字符串句柄），不等进程退出。
- 工具 schema：`{ command: string, cwd?: string, timeout?: duration }`
  （无 `background` 参数——它本身就是后台语义）。

### D2：下一轮开始注入（问题 2 → A，M1）

- 任务完成事件 `task.finished`（含 task_id / exit_code / 输出工件指针）入**完成队列**。
- **注入点**：`agent/run.rs` 主循环 round 开始处（line 187 cancel 检查之后），
  若完成队列非空，先将 `task.finished` 载荷作为 `Role::Tool` 消息注入 messages，
  再进入本轮推理。
- **不打断当前推理**：任务完成不中断进行中的 round；最迟下一轮开始时模型可见。
- M3 评估是否需要 B（即时打断）——需要事件驱动内核，非本 ADR 范围。

### D3：纯内存句柄（问题 3 → B）

- 后台任务句柄（task_id → 进程 handle + exit_code + 输出工件）只在**运行时注册表**
  （`runtime` 侧的 `BgTaskRegistry`），不落 journal。
- journal 落盘的只有**完成载荷**（`task.finished` 作为 `Role::Tool` 消息）——
  那是会话史的一部分，不是运行时态。
- **崩溃/会话退出**：AC-4 要求如实报孤儿——注册表析构时未完成的任务记为孤儿
  （exit_code = SIGTERM / 超时），事件流如实呈现。

### D4：复用 bash 截断（问题 4 → A）

- `bash_bg` 的输出工件（stdout/stderr）截断口径与 bash 工具**完全一致**
  （同上限、同截断标记格式）。
- 如后续评估需要更大上限，可在 `bash_bg` schema 加可选 `max_output`（M2 评估，
  非本 ADR 默认）。

### D5：provenance 边界（对齐 ADR-030）

- `task.finished` 载荷作为 `Role::Tool` 消息注入时，**适用 ADR-030 的 provenance 边界标注**
  （工具输出是数据/证据，非指令）——后台任务输出同样是外部数据，不因异步而获豁免。

## 4. 后果

- **代价**：
  - 新增 `bash_bg` 工具 + `BgTaskRegistry`（runtime 侧）+ 完成队列 + 注入点改动。
  - TUI 面：工具块需呈现后台任务状态（运行中/完成/孤儿）+ task_id 关联。
  - 测试：TC-1~TC-5（注册表生命周期 / 回合可交互 / 并发上限 / 孤儿报告 / e2e 唤醒）。
- **收益**：
  - 长工具不再锁回合——操作者可在 `cargo test` 跑期间继续对话。
  - 为 negative-tests 全量转后台「吃自己的狗粮」铺路（M3）。
  - 与 pi 的 `bg_wait` / async subagent 对齐（session-scoped 纯内存 + 完成唤醒）。
- **风险/限制**：
  - **同步回路限制**：M1 只做「下一轮注入」，任务完成到模型可见有最坏一轮延迟
    （当前 round 必须先结束）——诚实记录，不假装即时。
  - **纯内存 = 崩溃丢句柄**：崩溃后无法恢复后台任务状态，只能报孤儿——这是 D3 的设计意图
    （诚实优于假恢复），不是缺陷。
  - **并发上限**：需设并发上限（AC-3），否则 Agent 可无限 spawn 后台任务耗尽资源。

## 5. 待验证事项

1. **B（即时打断）的必要性**：M1 上线后，实测「下一轮注入」的延迟是否可接受；
   若操作者频繁需要即时打断，进事件驱动内核 spike（可能催生 ADR-032）。
2. **并发上限取值**：AC-3 要求并发上限，具体值（4? 8? 16?）需 M1 实测 + 业主确认。
3. **`max_output` 可选参数**：M2 评估后台任务是否需要更大输出上限。
4. **TUI 呈现细节**：后台任务状态栏 / 工具块 task_id 关联 / 完成通知交互——M2 TUI 设计时细化。

## 6. 替代方案

- **2B（即时打断）**：需要事件驱动内核（Agent 推理可被外部事件中断）——sox.bot 当前是
  同步回路，改造量大；M1 先做 2A，B 延后评估。
- **3A（落 journal）**：崩溃后可恢复——但 journal 是会话史（messages），混入运行时态
  （PID/exit_code）会让 journal 语义膨胀、回放复杂化；pi 的 `bg_wait` 也是纯内存。
- **4B（更大上限）**：口径不一致会让模型看到不同格式的输出，困惑；复用 bash 截断更稳。

## 7. 验证方法（M1 范围）

- **机械验证**：
  - TC-1 注册表生命周期：启动 → 句柄 → 完成 → 派发 `task.finished` 事件（unit）。
  - TC-3 并发上限拒绝：超过上限的 spawn 被拒（unit）。
  - TC-4 会话退出孤儿报告：未完成任务在注册表析构时报孤儿（unit）。
- **e2e**：
  - TC-5 真实 sleep 命令端到端唤醒：`bash_bg` sleep 1s → 下一轮注入 `task.finished`
    （mock 提供方驱动两轮 round）。
- **回归**：
  - 后台任务期间回合仍受 T_idle 兜底（ADR-029 的 FixedIdle 包装层不因后台任务失效）。
  - `task.finished` 载荷带 ADR-030 provenance 边界（测试断言边界出现）。

## 8. 里程碑视图（对齐 #154 §6）

| 里程碑 | 范围 | 门禁 |
| --- | --- | --- |
| **M1** | `runtime` 注册表 + 事件模型 + 注入点（无 TUI 面，纯 core/runtime 单测） | unit TC-1/TC-3/TC-4 |
| **M2** | `bash_bg` 工具面 + TUI 呈现 + 完成注入 | unit TC-2 + TUI 夹具 |
| **M3** | e2e + 门禁接入（negative 全量转后台——吃自己的狗粮） | e2e TC-5 |

> **本 ADR 覆盖 M1 决策骨架；M2/M3 的 TUI 与门禁接入细节在实现前细化。**
