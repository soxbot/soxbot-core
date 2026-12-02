# DeepSeek Harness Agent Loop 深研 + soxbot 对照（A）

> Issue #200 · 材料：@deepseek-ai/dsh-agent-loop 0.2.2-rc.3（src/agent.ts 751 行 / inbox.ts 232 行 / index.ts 838 行 / assistant-stream.ts 140 行 / runtime-context.ts 181 行）

## 1. DSH 设计（源码索引）

| 文件 | 角色 |
|---|---|
| dsh-agent-loop/src/agent.ts | ReactLoopAgent 驱动：turn/step 状态机、取消、请求冻结 |
| dsh-agent-loop/src/inbox.ts | ReactLoopInbox：durable 投影 + splice 语义 + claim |
| dsh-agent-loop/src/runtime-context.ts | SystemPromptProjection（surface node 0 + in-history 双模式）+ runtime-context reminder 快照 |
| dsh-agent-loop/src/assistant-stream.ts | AssistantStreamAttempt：流式尝试的进程内框架 + durable 结算 |
| dsh-agent-loop/src/index.ts | 插件入口：AgentLoop 服务、声明式 agents、factory 注册 |

## 2. 关键机制精读

### 2.1 turn / step 状态机
- step = 一次模型请求 + 其工具调用；turn = 0..n step。事件词汇：turn/start、step/start、user/message、assistant/message|attempt、tool/call|result、step/end、turn/end（completed/aborted/error/blocked/max-tokens）。
- `turnEnds` 一次性赋值 + **max-tokens 粘性**：一旦某 step 触顶，后续正常完成 step 不得降级 turn 结局（agent.ts turn() 内注释明确 "max-tokens is sticky"）。
- **空首批免请求**：pre-step 拒绝（blocked）或首步空批次 ⇒ 开 turn 不花模型调用（step 0 空消息特判）。
- 循环终止判定：`turnEnds && inbox.nextStep.length === 0` 前先过 serial `agent/turn-stopping` 监听器（最后一次插话机会），两段式检查避免监听器重入。

### 2.2 inbox 双队列（inbox.ts）
- 两条持久队列：`next-turn`（followup，轮间排队）与 `next-step`（steer，步间即时）。
- **claim 语义**：轮边界 claim 全部 next-step + 一条 next-turn；步边界只 claim 全部 next-step。claim 是纯删除（无 outcome，发 `agent/inbox/claimed`）；普通清除带 `outcome: 'canceled'`（发 `agent/inbox/discarded`）。
- **每次变更加一个 `agent/inbox/spliced` 事件**（target/start/removedCount/inserted），投影同步折叠、幂等重放、跨重启重建；跨队列 MessageId 唯一性在 fold 与 mutate 两处双重校验。
- cancel() 默认清两队列（keepInbox 例外）；send 时若活动已 abort，waking 消息自动改道 next-turn（分类在插入前捕获，防重入 cancel 改类）。
- **wake latch**：maintenance 或 aborted 活动期间的唤醒 → `wakeRequested` 闩住，收敛点重放；disposed 不闩（teardown 不等模型轮）。

### 2.3 pre-step waterfall
- 顺序：claim → 模型选择解析 → ctx.tools.resolve → systemPrompt.assemble → `agent/pre-step` waterfall（监听器可 reject 或重写消息批次；fallback 把 runtime-context 快照并入批次）→ reject 则 toolSet.dispose 开销为零、开 turn 不开 step。
- plan-mode / 压缩压力检查都挂此 waterfall——准入先于任何 durable 写入。

### 2.4 请求组装与冻结（"model-visible means logged"）
- `agent/request` waterfall 提议 config（adapter 派生字段先剥离，路由/effort 与 step 准备不一致即 fail-loud）→ `llm.prepareCall()` 绑定 adapter → `request/header` 按需记四类（initial/change/series/resume）+ `request/context`（contextWindow、systemPromptUpdate 模式，变更才记）。
- 工具集 diff：与上一 header 比对工具名，增删各记一条 `developer/message`（tool-registry 来源）——模型显式被告知工具面变化。
- **请求从日志 derive**：`deriveMessages()` + `toolHistory()`，每条消息身份首用时 deep-freeze（WeakSet 记账），header + 消息数组 freeze 后才发出。任何扩展都改不了已发请求。
- **重试不重做准入门**：重试复用同一渲染 assembly，不重复 pre-step / user admission；流错误经 `agent/request-error` waterfall 决定 retry（continue 内循环）或终态。

### 2.5 流式与取消
- 每次尝试一个 AssistantStreamAttempt：chunk 先入 durable 累加器，**结算（append assistant/message 或 attempt）之后**才 emit 给观察者——保证观察面 ⊆ 日志。
- 取消协作式：已流出的文本以 `interrupted: true` anchor 持久化（下轮请求包含用户已看到的）；空流出则只记 `assistant/attempt`。
- 失败 step 的未答 tool call 由 ToolCallRecovery 补记（TOOL_OUTCOME_UNKNOWN / TOOL_NOT_STARTED / ABORTED_BEFORE_DISPATCH 三类合成结果）——日志永远成对，重放请求不带悬空 tool_use。

### 2.6 system prompt 投影（runtime-context.ts）
- 双模式：node-0 替换 vs `in-history` 追加（provider 能力 `systemPromptUpdate: 'in-history'`）——追加保前缀，KV cache 友好。
- 空提示逐节点记空替换（dormant tail 不重复记）；series 起点若最新存活节点已持同文本则零事件——避免无意义改写前缀。
- runtime-context reminder：结构化 sections 比较（不比措辞），未变不发；compaction 清除后自动重发。

## 3. soxbot 对照（差距表）

| 机制 | DSH 做法 | soxbot 现状（run.rs） | 差距 | 影响 |
|---|---|---|---|---|
| 轮内插话 | next-step 队列 + 步边界 claim（inbox.ts） | steer_source 排水接缝，每轮首注入全部（run.rs:645） | 中 | 插话只能在轮首生效，无步级粒度 |
| 轮间排队 | next-turn 队列，轮边界取一条 | 无显式排队（SteerQueue push_follow_up 但排水一次全清） | 中 | 多条 followup 语义未分 |
| 准入 waterfall | pre-step 可拒/重写，durable 写入前 | 无（steer/bg 注入直接进 messages） | 中 | plan-mode 类门禁无处挂 |
| 事件溯源 | 每变更 = 事件，投影折叠重放 | journal 有 provenance 留痕，但 inbox/steer 不入日志 | 中 | 重启后 pending 插话丢失 |
| 请求冻结 | derive + deep-freeze，改写不可能 | messages.clone() 每轮重建 | 小 | Rust 所有权天然隔离，风险更低 |
| 工具集 diff 通知 | developer/message 显式告知增删 | 未见 | 小 | 模型对工具面变化无感知 |
| max-tokens 粘性 | turnEnds 不降级 | 未见对应语义 | 小 | 多步 turn 结局可能被覆盖 |
| 工具结果补记 | ToolCallRecovery 三类合成结果 | 中断处理存在（需核对 tool_use/result 配对） | 待核 | 悬空 tool_use 会炸后续请求 |
| KV 意识 | systemPromptUpdate in-history + 零事件优化 | prompt 每轮全量重建（roles.rs 段落拼接） | 中 | 前缀缓存命中率受损 |

## 4. 引入建议

| 建议 | 结论 | 理由 | 前置条件 | 预估改动面 |
|---|---|---|---|---|
| 4.1 步级 steer（步边界排水） | 改造（把排水点从轮首移到每步请求组装前） | 单点改动即可让插话在工具轮间生效；soxbot 已有 SteerQueue 基建 | 无 | core/run.rs 排水点，~50 行 |
| 4.2 steer/followup 双队列语义 | 改造（SteerQueue 区分 followup/steer 两槽） | 与 4.1 协同；多条插话不再一次性全灌 | 4.1 | runtime/steer.rs，~100 行 |
| 4.3 pre-step 准入 waterfall（可拒/可重写） | 采纳（轻量版：trait 钩子数组） | plan-mode、预算压力门禁的挂点；当前无法实现"拒绝开轮不花调用" | AgentLoop 钩子面 | core/run.rs，~200 行 |
| 4.4 inbox durable 投影 | 不采纳（暂） | 收益依赖多步长 turn + 频繁插话场景；当前 journal 已记 SteerInjected 历史 | 场景实证 | — |
| 4.5 工具集变化 developer/message 通知 | 采纳（小改动高收益） | 模型对工具面变化有感知，减少幽灵调用 | 无 | core/run.rs，~40 行 |
| 4.6 max-tokens 粘性 | 采纳 | 一行语义修正，防 turn 结局降级 | 无 | core/run.rs，~20 行 |
| 4.7 工具结果补记（断点续传安全） | 待核后采纳 | 需先核对中断路径是否已保证 tool_use/result 配对 | 核对 run.rs 中断路径 | ~100 行 |
| 4.8 systemPromptUpdate in-history | 不采纳（暂） | 依赖 provider 能力声明与 prompt 投影框架；soxbot prompt 重建轻量，先测前缀缓存命中再议 | 前缀缓存实测 | — |

差距决议：采纳 4.3(轻量)/4.5/4.6/4.7(核后)；改造 4.1/4.2；不采纳 4.4/4.8。

## 5. 决议索引（AC-2 机械判据；来源=§4 表格，逐条对应）

| # | 建议 | 结论： | 前置条件 |
|---|---|---|---|
| 4.1 | 步级 steer（排水点移到每步请求组装前） | 结论：改造（单点 ~50 行，收益立现） | 无（SteerQueue 基建已有） |
| 4.2 | steer/followup 双队列语义 | 结论：改造（依赖 4.1） | 建议 4.1 |
| 4.3 | pre-step 准入 waterfall（轻量 trait 钩子数组） | 结论：采纳 | AgentLoop 钩子面 |
| 4.4 | inbox durable 投影 | 结论：不采纳（暂；场景实证后再议） | 多步长 turn + 频繁插话场景 |
| 4.5 | 工具集变化 developer/message 通知 | 结论：采纳（~40 行小改动高收益） | 无 |
| 4.6 | max-tokens 粘性（turn 结局不降级） | 结论：采纳（~20 行语义修正） | 无 |
| 4.7 | 工具结果补记（断点续传安全） | 结论：待核后采纳（先核对中断路径配对） | 核对 run.rs 中断路径 |
| 4.8 | systemPromptUpdate in-history | 结论：不采纳（暂；前缀缓存实测后再议） | 前缀缓存命中率实测 |
