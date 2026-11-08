# RPC 契约规格（agent core 集成面）

> **Issue**：[#172](https://github.com/soxbot/soxbot-core/issues/172)｜**真相源**：`.proto`（`proto/soxbot/v1/*.proto`，ADR-005 决策 1）
> 本目录是 RPC 面（`serve_until` 的 socket 契约）的**集成方文档**：生命周期、消息/事件逐一语义、错误与审批时序、版本兼容策略。
> 与 [`docs/schema/messages/protocol-v1.md`](../messages/protocol-v1.md)（#67 消息 Schema 镜像）的关系：那份管**消息结构与编号**，本目录管**交互语义与集成时序**；结构冲突时以 `.proto` 为准。

## 文件

| 文件 | 内容 |
|---|---|
| [README.md](README.md) | 传输与生命周期、两面语义、版本与兼容策略、接入 quickstart |
| [messages.md](messages.md) | **全部 `Envelope.body` 成员逐条语义**（锚点 `### <MsgName>`，校验脚本判定面） |
| [errors.md](errors.md) | `ErrorCode` 闭合枚举逐值语义、致命性、审批时序、队列回落语义 |

## 1. 传输与帧（定值）

| 项 | 定值 |
|---|---|
| 传输 | Unix domain socket（`$SOXBOT_HOME/runtime.sock`，`RuntimePaths::socket`） |
| 帧格式 | `[u32 大端 length][protobuf payload]`（`soxbot_protocol::frame`）；`length` = payload 字节数，不含自身 4 字节 |
| 帧上限 | 4 MiB（`MAX_FRAME_BYTES`）；超限 ⇒ `FRAME_TOO_LARGE`，读 payload 前即拒绝 |
| 一帧一消息 | 一帧一个 `Envelope`；不压缩、不多路复用 |
| 字符编码 | UTF-8；`seq` 为 `uint64` |

## 2. 连接生命周期

```mermaid
sequenceDiagram
    participant C as 客户端
    participant H as Runtime daemon
    C->>H: TCP/UDS connect
    C->>H: Handshake (seq=0)
    H->>C: HandshakeAck (seq=0)  [Accept / AcceptDegraded]
    H-->>C: Warning (仅 degraded 时，必为 Ack 后下一事件)
    Note over C,H: 此后进入会话循环（请求-响应 + 事件流双面）
    C->>H: SessionCreate / SessionList / GetState / ...
    H->>C: 对应应答（seq=0）或 Error（seq=0?）
    C->>H: RunStart / RunSteer / ...
    H-->>C: 事件流帧（seq 严格 +1，起于 1）
    C->>H: （任意时刻）RunCancel
    C->>H: EOF / close
    H->>H: 连接任务自然收尾
```

- **握手是唯一前置**：未握手即发其他请求 ⇒ 服务端按协议错误处理（`DECODE_ERROR`）后关连接。
- **握手应答占 `seq = 0`**，不参与事件流序号空间；此后所有服务端帧（含 `Error`/`Warning`）占单调 `seq`，严格 +1，起点 1。
- 版本协商三行判定表（Accept / AcceptDegraded / Reject）见 [`messages.md` Handshake](messages.md#handshake) 与 [protocol-v1.md §7](../messages/protocol-v1.md#7-版本与兼容策略)；Reject 后服务端**关连接**。

## 3. 两面语义（请求-响应 vs 事件流）

RPC 连接上有**两类**服务端应答，客户端必须区分消费：

| 面 | 触发 | `seq` | 形态 |
|---|---|---|---|
| **请求-响应面** | `SessionCreate` / `SessionList` / `SessionGet` / `SessionResume` / `DebugTasks` / `GetState` / `GetMessages` / `SessionFork` / `SessionTree` / `SessionImport` / `ModelSwitch` / `ThinkingSwitch` / `QueueClear` / `EventsResume` | 应答帧 `seq = 0` | 每请求**恰好一条**应答（成功 = 对应应答体；失败 = `Error`） |
| **事件流面** | run 生命周期（`RunStart` 驱动后）、`RunSteer` / `RunFollowUp` 的队列回执、审批请求、降级警告 | 应答帧 `seq ≥ 1` 单调 | 广播语义：`SessionMessageDelta` / `ToolCallStarted|Finished` / `ApprovalRequested` / `RunStateChanged` / `BudgetUpdated` / `QueueUpdated` / `NodeStarted|Finished` / `ArtifactCreated` |

- 请求-响应面的应答**无事件流序号**（`seq=0`）；客户端按「发出请求 ⇒ 等下一条 `seq=0` 帧」配对（一请求一应答，无多路复用）。
- 事件流面与请求-响应面**共享同一条连接**；客户端解码后按 `seq` 分流：`seq==0` ⇒ 配对请求应答，`seq>0` ⇒ 事件流消费。
- **当前版本边界（如实登记，T12 欠账）**：`RunStart` / `RunCancel` / `ApprovalAnswer` / `SessionCreate` / `SessionList` / `SessionGet` / `SessionResume` / `DebugTasks` 当前返回结构化 `Error(UNSUPPORTED)`（run 驱动与会话命令面未接线——#172 冒烟实证并修正文档过报）；`EventsResume` 同（事件流落盘/回放 → M7）。**steer / follow_up / queue_clear 的队列语义已可用**（回执 `QueueUpdated`）；**状态读取族可用**（`GetState` / `GetMessages` / `SessionFork` / `SessionTree` / `SessionImport` / `ModelSwitch` / `ThinkingSwitch`）——run 驱动落地前，集成方可先以「队列深度回执 + get_state 轮询」验证集成面。此边界随 T12 消除，届时本表更新，消息结构不变。

## 4. 会话与 journal 的关系

- daemon 消费 `SessionStore`（`$SOXBOT_HOME/sessions/` 下的 journal + 索引库）为**唯一真源**：状态读取族（`GetState` / `GetMessages` / `SessionTree`）全部回读真值；树操作族（`SessionFork` / `SessionImport`）与 TUI 斜杠命令**同库同语义**。
- `GetMessages` 的游标 = **journal seq**（严格大于 `after_seq`，升序，至多 `limit` 条；`limit=0` ⇒ 服务端默认 100，上限 500）。
- steer 插话与 follow_up 排队**落 journal**（来源标注 = provenance 面，ADR-030）。

## 5. 版本与兼容策略

- **协商**：`major` 不等 ⇒ Reject 关连接；`minor` 不等 ⇒ AcceptDegraded（功能面按客户端声明 ∩ 服务端支持求交，未知能力名不拒绝）。
- **新增消息 = 非破坏性**：`Envelope.body` 是 `oneof`；旧客户端解码未知成员得到 `body` 未设置（`None`）⇒ **忽略该帧并继续**（刻意不设 `unknown` 兜底成员——会把「未知」变成「已知的第三态」）。`#171` 新增消息全部走此路径（客户端预留位 20~29、服务端预留位 43~48 均为从未上过 wire 的重分配，wire 兼容）。
- **字段新增 = 非破坏性**：proto3 字段编号只增不改；旧端忽略未知字段（不保留）。
- **破坏性变更仅 `major` 升位时允许**（ADR-005：移动端不可强推升级）：删字段、改字段编号、改语义、改枚举闭合集合（`ErrorCode` 增值属破坏性——旧端会把新值映为 `DECODE_ERROR`）。
- 变更流程：改 `.proto` ⇒ 同步 `docs/schema/messages/protocol-v1.md`（镜像）⇒ 同步本目录语义文档 ⇒ `scripts/check-protocol-docs.sh` exit 0（缺章节即 fail，见 T2）。

## 6. 接入 quickstart（TypeScript 参考客户端）

最小参考客户端在 [`sdk/typescript/`](../../../sdk/typescript/)（`connect / onEvent / request / steer / abort` 最小面；动态加载 `.proto`，零生成物）：

```ts
import { SoxBotClient } from "./src/client";

const c = await SoxBotClient.connect("/path/to/runtime.sock");
const events: string[] = [];
c.onEvent((env) => events.push(env.kind));       // 事件流消费（seq 单调自校验）
let unsupported = false;
try {
  await c.request("sessionCreate", { title: "hello" }); // 当前 ⇒ Error(UNSUPPORTED)（§7 状态矩阵）
} catch (e) {
  unsupported = e instanceof SoxBotRpcError && e.codeName === "UNSUPPORTED";
}
const snap = await c.getState("some-session-id"); // 可用（fail-closed：不存在 ⇒ NOT_FOUND）
await c.steer("", "插话");                        // ⇒ QueueUpdated 回执
c.close();
```

冒烟脚本：`cd sdk/typescript && npm run smoke`（自带隔离 `SOXBOT_HOME` 与临时 socket，不碰真实 `~/.soxbot`）。

## 7. 当前实现状态矩阵（诚实登记）

| 消息族 | daemon 状态 | 备注 |
|---|---|---|
| 握手（Handshake/Ack/Rejected） | ✅ 全量 | 三分支 + 降级必发 Warning |
| 会话管理（Create/List/Get/Resume） | ❌ UNSUPPORTED | **Create/List/Get ⇒ 结构化 UNSUPPORTED**（#172 冒烟实证——T1 曾过报已修正）；Resume 同（TUI 进程内语义，T12 一并复裁） |
| 状态读取（GetState/GetMessages） | ✅ 全量 | NOT_FOUND fail-closed |
| 队列族（Steer/FollowUp/QueueClear） | ✅ 全量 | 队列语义可用；消费侧（run 驱动排水）随 T12 |
| 树操作（Fork/Tree/Import） | ✅ 全量 | 与 TUI 同库同语义 |
| 热切换（ModelSwitch/ThinkingSwitch） | ✅ 全量 | 持久化即生效；失败原配置不变 |
| run 驱动（RunStart/RunCancel/ApprovalAnswer） | ❌ UNSUPPORTED | **T12 欠账**；结构化错误不挂连接 |
| 事件流（Delta/ToolCall/Approval/RunState/Budget/Node/Artifact） | ❌ 无生产者 | 由 run 驱动产生（`-p --mode rpc` 投影面已有独立实现） |
| 预留（Agent* 50~52、EventsResume 19） | 只定义不产生 / UNSUPPORTED | M4 / M7 |
