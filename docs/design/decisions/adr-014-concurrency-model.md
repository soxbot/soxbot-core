# ADR-014：并发模型（多会话 / 会话内多 Run / 单 Run 内多 agent）

- 状态：`accepted`
- 日期：2026-09-12
- 关联：adr-002（进程拓扑）、adr-004（工作模型）、adr-010（attach）、adr-012（分期）

## 背景

讨论中"多 Run 并行"一词被用来表达**三种互不相同**的东西（属 `docs/design/product/glossary.md` 的「高危撞词」纪律要防的情况）：

| 概念 | 含义 |
| ------ | ------ |
| **A 多会话并存** | 一个 Runtime 同时服务**多个 Session**（多 TUI 窗口、TUI + GUI） |
| **B 会话内多 Run 并发** | **同一个 Session 内**多个 Run 同时执行 |
| **C 单 Run 内多 agent 并行** | 一个 Run 内派生子 agent 并行执行再汇总（Swarm / Agent Team） |

同时，ADR-002 已确定拓扑为 **Runtime（单进程常驻）+ 多个 Shell**，这对并发能力提出了必然要求。

## 决策

| 概念 | 期次 | 说明 |
| ------ | -------- | ------ |
| **A 多会话并存** | **M1a** ✅ **必须支持** | 架构必然（见下） |
| **B 会话内多 Run 并发** | **M1a** ⚠️ **排队不并行**（默认队列，上限可配） | 保护会话的线性叙事与验收可行性 |
| **C 单 Run 内多 agent 并行** | 📐 **设计在、实现后置到 M4** | 设计要求见 [multi-agent.md](../product/multi-agent.md) |

**并发配置（写进 `config.json`）**：**M1a 登记 `max_concurrent_runs` / `per_session_max` / `queue_policy`；`per_run_max_agents` → M4 生效**

| 键 | 默认 | 期次 | 说明 |
| ---- | ------ | ------ | ------ |
| `concurrency.max_concurrent_runs` | `1` | **M1a** | **全局**同时执行的 Run 数上限（跨会话） |
| `concurrency.per_session_max` | `1` | **M1a** | 单会话内同时执行的 Run 数（M1a 固定 1） |
| `concurrency.queue_policy` | `"fifo"` | **M1a** | 队列策略（保留 `"priority"` 口子） |
| `concurrency.per_run_max_agents` | `1` | **M4** | 单 Run 内并行 agent 数（M4 才生效） |

## 理由

### A 必须支持：架构必然，不是可选项

拓扑是 **Runtime（单进程）+ 多个 Shell**：

- 开着两个终端窗口 = 两个 TUI 客户端 → 同一 Runtime → **两个 Session**；
- M2 之后 GUI 与 TUI 同时打开，共享同一 Runtime 与同一份 `artifacts/`；
- M7 的手机 attach 本质上也是"第二个客户端"。

若 **M1a** 不支持多会话并存，**第二个窗口就会失败**——不可接受。

### B M1a 排队：保护线性叙事与验收

Session 是**线性叙事**（用户看到的是一条对话流）。同一会话内两个 Run 同时产出会造成"这条结果是哪个任务给的"的歧义；并发还会显著抬高编排、审批与产物的验证复杂度，直接伤害 **M1a** 的"单测覆盖 + 机械验收"。

因此：一个会话同一时刻只有一个 Run 在执行，其余**入队**；队列对用户可见（`/runs`），可取消、可调序。

### C 设计在、实现后置

多 agent 协作的价值与风险都很大（见 [multi-agent.md](../product/multi-agent.md) 的业界反面证据）。但它的**设计要求会反向约束 M1a 的基础结构**（Node 需为图而非线性链、Artifact 需记录产出者、审批需可追溯来源、预算需可分摊、协议需预留字段）。若 **M1a** 不预留，后期改造代价极高。故：**设计现在做，实现放 M4。**

## 关键澄清：串行 ≠ 单线程

即便 `max_concurrent_runs = 1`，**Runtime 仍必须是异步非阻塞的**：

- 多客户端同时流式输出；
- 后台产物写入与索引；
- 附件解析、MCP 连接、provider 流的并行 IO。

"串行"指的是 **agent 执行**，不是进程模型。**不允许**把它实现成"单线程 + 阻塞"。

## 后果

### 正面

- 第二窗口/GUI/attach 从第一天就能工作（不会因并发缺失而返工）。
- 会话叙事线性、可回放、可验收；审批归属清晰。
- 默认 `1` 使资源占用与成本可预测；需要时改配置即可放宽（`max_concurrent_runs: 2` = 两会话各跑一个）。

### 负面

- 需要实现**会话级队列**与**全局信号量**（而非简单的"来一个跑一个"）。
- `max_concurrent_runs = 1` 下，长任务会阻塞其他会话的 Run → 需要清晰的 **队列可见性**与"为什么我的任务在等"的提示。
- 多客户端的并发状态同步（同一 Session 被两个客户端观察）需要事件序号与断线续传（与 adr-010 的 attach 语义共用）。

## 替代方案

| 方案 | 未采纳原因 |
| ------ | ------------ |
| **M1a** 不支持多会话（强制单客户端） | 第二个窗口即失败；且 GUI/attach 全都依赖它 |
| **M1a** 即支持会话内并行 Run | 破坏线性叙事；验证复杂度陡增；与"门禁先于实现"冲突 |
| **M1a** 即实现多 agent 并行（C） | 业界反面证据明确（多数任务单 agent 更好、多数蜂群被重写）；且会拖慢 M1 收口 |
| `max_concurrent_runs` 写死为 1（不做配置） | 用户需求差异大；配置项成本极低而收益明确 |

## 待验证

- 队列可见性：**M1a：会话级队列 + 一行可见提示（不设 `queued` 状态）**；**`/runs` 与 `/cancel` → `M1c`**（M1b 不新增斜杠命令）（完整队列/进度视图归 GUI/Studio，见 [cli-surface.md §2](../product/cli-surface.md) 的 Surface 归属表）；
- 多客户端观察同一 Session 的事件序号与断线续传语义（M7 前必须定）；
- C 的落地细节（[multi-agent.md](../product/multi-agent.md) 的第 3–7 节）。
