# ADR-132：#232 M3 事件投影补宽——子代理树 / 后台任务 / 推理流 / 压缩历史可经 wire 拿到

- **状态**：accepted（轻轨，2026-12-30）
- **日期**：2026-12-30
- **关联**：Epic #232（执行核统一）· ADR-131（M1 装配抽取）· ADR-042 理由 6（GUI 是 thin view）

## 1. 背景

`RpcProjector::project`（`crates/runtime/src/run.rs`）把 20+ 种 `RunEvent` 归到
「无对应体 ⇒ 跳过」臂。其中四组正是 GUI/远端消费者需要的：

| 事件组 | 此前 | 直接后果 |
| --- | --- | --- |
| `SubagentStarted/Progress/Finished` | 丢弃 | 看不到子代理树（只有 `delegate` 的 tool result） |
| `BackgroundTaskQueued/Started/Finished/Orphaned` | 丢弃 | 看不到后台任务生命周期 |
| `ReasoningDelta` | 丢弃 | 看不到推理流 |
| `Compacted` | 丢弃 | 看不到压缩历史 |

原注释给的理由是「wire 契约未定版」（ADR-031/032/033 的 M1 临时口径）。本批把它们定版。

## 2. 裁定

### 2.1 新增三个 proto 消息（编号自服务端扩展位 152 起；只增不改）

| 消息 | 编号 | 用途 |
| --- | --- | --- |
| `BackgroundTaskEvent` | 152 | 后台任务**四阶段共用**（`phase` 区分） |
| `ReasoningDelta` | 153 | 推理流片段（**调用方节流聚合后**喂） |
| `Compacted` | 154 | 一次压缩的诚实计量（before/after/kept/cost） |

**为什么后台任务四阶段共用一条消息**：四者字段高度重叠（`task_id`/`command`/…）。
拆四个消息会让消费方写四份 `match` 臂而语义只有一份。反过来 `NodeStarted/NodeFinished`
是两条——因为那两者载荷形状差异大（一个只有 node_id，一个带 ok/status）。这是同一个
判断标准的两个方向，不是不一致。

### 2.2 `ReasoningDelta` 上 wire，但**聚合责任在调用方**

本投影器是**纯函数**（喂什么出什么，不持有状态）。要上 wire 的调用方按自己的节流窗
聚合后再喂——不在投影器里做聚合：那会把状态藏进投影器，让「同一事实两处算」回来。
本条是 Epic #232 §8「待业主确认 #3」的默认推荐项（上 wire），此处按推荐执行并记在此。

### 2.3 子代理生命周期复用 proto 既有的 `Agent*` 三消息 → **它们不再「只定义、不产生」**

（Epic §4.3 D5 的债：`ArtifactCreated` / `Agent*` 定义了从不产生。）

| `RunEvent` | → `Body` | 映射 |
| --- | --- | --- |
| `SubagentStarted{id,role,goal,parent_id}` | `AgentSpawned` | `agent_id=id` / `parent_agent_id=parent_id` / `role` / `goal` |
| `SubagentProgress{id,tool}` | `AgentMessage` | `agent_id=id` / `text="tool:<tool>"` |
| `SubagentFinished{id,ok,duration_ms}` | `AgentCompleted` | `agent_id=id` / `ok` / `summary="duration_ms=<n>"` |

**`SubagentHeartbeat` 仍不上 wire**（它在呈现层是活性信号，`SubagentProgress` 已足够表达
「它在动」；上 wire 只会给事件流灌噪声）。这是**显式裁定**，不是漏掉——测试里有反向断言。

### 2.4 `death_cause` 的 wire 词表 = 唯一折算点

`death_cause_wire()`（`RpcProjector` 旁）是 `DeathCause → 小写串` 的**唯一**折算点：
`exit` / `signal` / `timeout` / `resource_limit` / `killed_by_us`。`match` 穷尽
（新增 `DeathCause` 变体 ⇒ 编译失败，不会悄悄多一个没人认识的字符串）。

放在 runtime 而不是 core：`DeathCause` 是内部类型，wire 词表是**对外契约面**，
折算属协议适配而非领域逻辑。

### 2.5 方向守卫：客户端不得发送这三个新消息

`negotiate::route_client_message` 与 `server.rs` 的 `ServerFrameAsRequest` 臂都要覆盖
新 body（两个 `match` 都是穷尽的 ⇒ 加 proto 消息时**编译期**就会逼着填）。

## 3. 判据

| TC | 断言 |
| --- | --- |
| TC-AC4-1 | `m3_rpc_projector_projects_agent_bg_reasoning_and_compaction`：六组逐一**解回具体 body**并逐字段断言（不是 `!is_empty()`） |
| TC-AC4-1 | 反向对照：`SubagentHeartbeat` 仍返回空帧（显式裁定） |
| TC-AC4-1 | `m3_death_cause_wire_vocabulary`：五个词逐一比对（穷尽 `match` 保证新增变体编译失败） |
| — | 既有 `t4_rpc_projector_maps_and_frames` 的 `ReasoningDelta` 断言更新（此前断它被丢弃 ⇒ 现在断出帧且解回 `ReasoningDelta`） |

**实测**：`cargo test -p soxbot-runtime --lib` **550 passed / 0 failed**（原 548，新增 2）；
`cargo test -p soxbot-protocol` **50 passed / 0 failed**。

## 4. 不做 / 边界（诚实登记）

- **`ArtifactCreated` 仍未产生**（Epic §4.3 D5 的另一半）：待查 `session::artifact::register`
  的落盘调用点——本轮**未接**（没有产物写盘的真实路径可挂；不能挂在一个不存在的调用点上装样子）。
  > **ADR-137 §2.3 查明**：`register` **全仓无生产调用点**、`ArtifactIndex` 在
  > `run.rs` / `run_driver.rs` **从未被构造** ⇒ 缺的是**产物登记能力**（谁产生产物、
  > 判定标准），不是协议补宽 ⇒ 维持不接。
- **`ReasoningDelta` 无聚合器**：投影器不出帧之前不做聚合（§2.2），调用方要上 wire 需自备
  节流窗——本批未提供（`dispatch` 的容量/策略也仍未接 `config`）。
- **事件容量未接 config**（Epic §4.3 D6 的另一半）：`EventBus::with_backpressure` 存在，
  但 `EventBus::new()` 在 daemon 里仍用 `DEFAULT_EVENT_CAPACITY = 256` + `DropOldest`；
  `dropped_events()` / `disconnect_count()` 可读但**未接 `DebugTasks`**（AC-5 未做）。
  > **ADR-137 §2.1 已做**：容量接 `run.eventCapacity`（缺省 256，`<1` fail-closed）；
  > `dropped` 已进 `DebugTasks`（ADR-133）。~~**`BackpressurePolicy` 仍固定 DropOldest**~~
  > → **已做（ADR-139）**：`run.eventBackpressure`（`drop-oldest` / `disconnect`，非法值
  > fail-closed）；config→总线的端到端判据见 ADR-151。
- **`SubagentStarted.model` 未进 wire**（`AgentSpawned` 无该字段；要加得取新编号 + 改消息）。
- ~~**M2（协议补宽 6 类请求面）未做**~~ → **已做（ADR-134）**：8 类请求面里 6 实现
  （`ConfigGet/ConfigSet/ModelsList/SkillsList/RolesList/SessionRename/DoctorGet`），
  两项显式未达已拆出：`SessionDelete` → **#233**、`ArtifactsList` → **#234**。
- ~~**M4/M5 未做**~~ → **已做**（ADR-135–148：TUI 迁协议客户端、`EventsResume` 补齐、
  `TuiDocument` 富块、守卫入 CI）。

## 5. 结果

事件面可观测性达成（AC-4 的 wire 投影部分）：子代理树、后台任务、推理流、压缩历史
现在能经事件流拿到。`ArtifactCreated` 与 `DebugTasks` 真值仍欠（记在 §4）。
