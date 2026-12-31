# 协议消息与事件 Schema（v1）

> **Issue**：[#67](https://github.com/soxbot/soxbot-core/issues/67)（T1 / Epic #3）｜**ADR**：[ADR-005](../../design/decisions/adr-005-shell-contract-protocol.md)（语言中立 IDL + 版本协商 + IPC）
> **真相源**：**`.proto` 文件本身**（`proto/soxbot/v1/*.proto`）。本文件是**可读镜像**，用于评审、客户端实现与兼容性讨论；**两者不一致时以 `.proto` 为准**，并须修复本文件。
> **同步纪律**：改动 `.proto` **必须**同步本文件（含编号分配图与消息表），且按 [`docs/schema/README.md`](../README.md) 的硬性要求走 `issue-reviewer` 评审。

## 1. 传输与帧格式（定值）

| 项 | 定值 | 依据 |
|---|---|---|
| 帧格式 | `[u32 大端 length][protobuf payload]` | Issue #67 §4.2.1 |
| `length` 语义 | payload 字节数，**不含**自身 4 字节前缀 | 同上（消解"含头/不含头"歧义） |
| 帧上限 | `MAX_FRAME_BYTES = 4 * 1024 * 1024`（**4 MiB 定值**，不设可配置开关） | Epic §4.2 C-6；Issue #67 §4.2.1 |
| 一帧一消息 | **M1a 不做压缩、不做多路复用** | Issue #67 §4.2.1（消解第三态） |
| 传输矩阵 | **stdio（默认）+ UDS**（判定用）；named pipe → **M6** | Epic §4.11 |
| 超限语义 | `length > MAX` ⇒ `FRAME_TOO_LARGE`，**读 payload 前即拒绝**（载荷分配 = 0） | Issue #67 §4.2.2 / AC-3 |

> **内容大于 4 MiB 的业务数据**（如超大工具输出）须由**上层**（T2/T6）切分；帧层只负责**拒绝**并给结构化错误（Issue #67 §10 已登记边界）。

## 2. 信封（`Envelope`）与编号分配图

**一帧 = 一个 `Envelope`**；所有两侧消息都经 `oneof body` 承载。

| 字段 | 编号 | 语义 |
|---|---|---|
| `seq` | 1 | 服务端**事件流**单调序号（严格 +1；缺口可机械检出）；**客户端请求可为 0**（请求不参与事件流序号空间）；**起始值 = 1**（`EventSeq::FIRST = 1`）；**所有服务端事件（含 `Error` / `Warning`）均占用 `seq`** ⇒ 事件流连续，不因错误而跳号；**但握手应答（`HandshakeAck` 30 / `HandshakeRejected` 31）为 `seq = 0`，不参与事件流序号空间**（`negotiate.rs` 应答构造与 `loopback-server.rs` 均如此，实测） |
| `oneof body` | 10–19 / 30–40 / 50–52 | 见下节消息表 |

**编号分配图（只增不改；下列区间永不复用）**

| 区间 | 归属 | 说明 |
|---|---|---|
| `2 to 9` | 预留 | `seq` 之后、请求区之前 |
| `10 to 19` | 客户端 → 服务端 | 见 §3.1 |
| `20 to 29` | 预留（客户端方向） | 未来请求 |
| `30 to 40` | 服务端 → 客户端 | 见 §3.2 |
| `41 to 49` | 预留（服务端方向） | 未来事件 |
| `50 to 52` | `agent.*`（预留 ②） | M4；M1a **只定义不产生** |
| `53 to 59` / `60 to 99` | 预留 | `agent.*` 之后 / 未来事件 |

> **★刻意不设兜底成员**：IDL **没有** `unknown` / `bytes` / `Any` 成员。未来版本新增的 `oneof` 成员在旧版解码后表现为 `body` **未设置**（`None`）⇒ **不报错**，客户端**忽略该帧并继续**（Epic §4.2 预留 ③；ADR-005 决策 6）。兜底成员会把"未知"变成**第三态**，并使实现倾向写 `_ =>` 兜底分支（Issue #67 立案自查 #4 禁止）。

## 3. 消息表

> **字段要点为摘要**：下表用于评审与客户端实现的快速对照；**完整字段与编号一律以 `.proto` 为准**（§4 的核对表给出可验证引用）。

### 3.1 客户端 → 服务端

| 编号 | 消息 | 字段要点 | 语义实现于 |
|---|---|---|---|
| 10 | `Handshake` | `protocol_version`、`client_id`、`capabilities` | T1（协商）/ T2 |
| 11 | `SessionCreate` | `session_id`、`title` | T3 |
| 12 | `SessionList` | `include_archived` | T3 |
| 13 | `SessionGet` | `session_id` | T3 |
| 14 | `SessionResume` | `session_id` | T3 |
| 15 | `RunStart` | **`session_id`**、`goal`、**`orchestration`（预留 ①）** | T12 |
| 16 | `RunCancel` | `run_id` | T12（级联） |
| 17 | `ApprovalAnswer` | `approval_id`、`decision` ∈ {ALLOW, DENY, ALLOW_SESSION} | T8 |
| 18 | `DebugTasks` | `run_id` | T2（**活动任务计数** = AC-2/AC-11 的机械判定依据） |
| 19 | `EventsResume` | `since_seq`（**预留 ④**） | M7；**M1a 收到即回 `UNSUPPORTED`**（非致命） |

### 3.2 服务端 → 客户端

| 编号 | 消息 | 字段要点 | 语义实现于 |
|---|---|---|---|
| 30 | `HandshakeAck` | `degraded`、`reason`、`runtime_id`、`capabilities` | T1 / T2 |
| 31 | `HandshakeRejected` | **`optional ErrorCode code`**、`client_version`、`server_version`、`hint` | T1 |
| 32 | `SessionMessageDelta` | `session_id` / `run_id` / `message_id` / `text` / `done` | T2 / T7 |
| 33 | `ToolCallStarted` | 工具名 + 参数（**可能含路径/命令 ⇒ 日志脱敏**） | T6 |
| 34 | `ToolCallFinished` | 结果/错误 | T6 |
| 35 | `ApprovalRequested` | 待批动作 | T8 |
| 36 | `RunStateChanged` | `RunStatus` | T12 |
| 37 | `ArtifactCreated` | 产物路径 | T10 |
| 38 | `BudgetUpdated` | 上下文用量（**AC-12 用量一行**的数据源） | T7 |
| 39 | `Error` | **`optional ErrorCode code`**、`message`、`detail` | T2 |
| 40 | **`Warning`** | `message` | **§4.2.3 / 图 4-2 要求 AcceptDegraded 必发**；Epic §4.2 消息集**漏列** ⇒ 见 §4 差异 D-1 |

### 3.3 预留（`agent.*`，M4）

| 编号 | 消息 | M1a 行为 |
|---|---|---|
| 50 | `AgentSpawned` | **只定义不产生**（M1a 只会出现单个 agent） |
| 51 | `AgentMessage` | 同上 |
| 52 | `AgentCompleted` | 同上 |

## 4. 与 Epic §4.2 的**一致性核对记录**（交 `issue-reviewer` 验）

| 核对项 | 结果 |
|---|---|
| Epic §4.2 客户端→服务端 9 类（`handshake` / `session.*`×4 / `run.start` / `run.cancel` / `approval.answer` / `debug.tasks`） | ✅ **全部落地**（编号 10–18；`session.*` 拆为 4 条独立消息） |
| Epic §4.2 服务端→客户端 9 类（`session.message.delta` / `tool.call.*`×2 / `approval.requested` / `run.state.changed` / `artifact.created` / `budget.updated` / `error` + 握手应答） | ✅ **全部落地**（编号 30–39；**其中「握手应答」= `HandshakeAck`(30) + `HandshakeRejected`(31) 两条**，客户端侧 `session.*` 已注拆 4 条） |
| **预留 5 项** | ✅ ①`orchestration`（`RunStart.orchestration` + `Run.orchestration`）②`agent.*`（50–52）③未知事件语义（§2 兜底成员说明 + conformance C-4；**注**：Epic 原文字面为「忽略并**透传**」——本协议语义是**忽略且不保留**，「透传」一词**只用于已定义事件**，见 §7）④`events.resume`（19）+ 事件 `seq`（1）⑤`Run`/`Node`/`Edge` 图结构（§6） |
| **差异 D-1（新增消息）** | ➕ `Warning`（编号 40）：**必需的补充** —— Epic §4.2.3 与图 4-2 要求 `AcceptDegraded` 必发一条 `warning` 事件，而 §4.2.4 的消息表**未列**。已在 Issue #67 正文 **v4** 显式补列并登记。 |
| **差异 D-2（枚举风格不对称）** | `ErrorCode` **无 `UNSPECIFIED`**（0 = `EMPTY_FRAME`），而 `RunStatus` / `NodeKind` / `ApprovalDecision` **均有 `*_UNSPECIFIED = 0`**。**理由**：`ErrorCode` 的"**闭合 7 值**"是 Issue #67 §4.2.2 的成文契约（且其"未设置"语义由 **`optional` 显式存在性**承担，避免引入第 8 个值）；其余三者为 proto3 惯例。**属有意不对称，已登记备评审挑战。** |
| **差异 D-3（字段重定位）** | Epic §4.2「握手（**必含**）：`protocol_version`、`runtime_id`、`capabilities`」，而 IDL 的 `Handshake` 为 `protocol_version` / `capabilities` / **`client_id`**（**无 `runtime_id`**）—— **`runtime_id` 移至 `HandshakeAck.runtime_id`**。**属有意的重定位，非遗漏**：客户端在握手前**无法预知**服务端 id，须由服务端在同一应答中给出；客户端以 `client_id` 自标识（Issue #67 §4.2.3 裁定）。 |
| 行为侧一致性 | ✅ C-1~C-6 六条 conformance 全绿（含 C-3 未知字段被忽略、C-4 未知事件被忽略且连接不断）；`Probe` 判据与执行集合一致（TT-4/AC-7） |

## 4.1 工具消息字段口径（[#136](https://github.com/soxbot/soxbot-core/issues/136) TUI-1）

`ToolCallStarted` / `ToolCallFinished` 的字段**此前有定义无数据**（`args_json` 恒空串、
`result_json` 恒空串、`error` 为「详情见 journal」占位）⇒ 消费端（`--mode rpc` 客户端、
未来 GUI）只能知道「调用过 fs_list 且成功」，**无法据以决策**。现口径：

| 消息 | 字段 | 口径 |
| --- | --- | --- |
| `ToolCallStarted` | `args_json` | **模型给的原始入参** JSON 字符串（`serde_json::to_string`；不可解析 ⇒ `null`） |
| `ToolCallFinished` | `result_json` | **成功**时的结果正文（`ok=true`）；失败时为空串 |
| `ToolCallFinished` | `error` | **失败**时的错误文本（`ok=false`）；成功时为空串。**与 `result_json` 互斥**，不同时重复同一段文本 |
| `ToolCallFinished` | `duration_ms` | 工具执行墙钟毫秒（**核心测量**；proto 字段号 **5**，2026-10-05 新增） |

正文长度上限 **1 MiB**（`TOOL_EVENT_TEXT_LIMIT_BYTES`，超限显式截断并标注）。
**兼容性**：新增字段号 5（原 `reserved 5..15` 的首槽）⇒ **纯增量**，旧消费端忽略即可（conformance C-3/C-4 语义不变）。

## 4.2 用量消息字段口径（[#136](https://github.com/soxbot/soxbot-core/issues/136) TUI-2）

`BudgetUpdated` 增两个**纯增量**字段，供客户端呈现「累计 **真实** input/output token」
（pi footer 的 `↑in ↓out`）：

| 消息 | 字段 | 字段号 | 口径 |
| --- | --- | --- | --- |
| `BudgetUpdated` | `input_tokens` | **5** | 累计真实 input token（provider 的 usage 真值求和）。**0 = 无真值**（provider 不给 usage）⇒ 客户端**不显示该段**（不造数） |
| `BudgetUpdated` | `output_tokens` | **6** | 累计真实 output token（同上） |

`tokens_used` = **provider 真值优先、无真值回落估算**的累计用量（与 `input+output` 的
关系：有真值时二者相等；无真值时 `tokens_used` 为估算而 `input_tokens=output_tokens=0`）。
**兼容性**：字段号 5/6 原属 `reserved 5 to 15`（现改 `reserved 7 to 15`）⇒ 旧消费端忽略即可。
**计费/缓存**（`cost_micros` 之外的 `R/W/CH`）本仓**无数据源** ⇒ 不发、不显示。

## 5. 枚举

| 枚举 | 值 | 备注 |
|---|---|---|
| `ErrorCode` | **闭合 7 值**：`EMPTY_FRAME=0` / `FRAME_TOO_LARGE=1` / `TRUNCATED_FRAME=2` / `DECODE_ERROR=3` / `PROTOCOL_VERSION_MALFORMED=4` / `PROTOCOL_VERSION_MISMATCH=5` / `UNSUPPORTED=6` | **致命性**由 Rust 侧 `FrameError::is_fatal()` 判定：`EMPTY_FRAME` / `FRAME_TOO_LARGE` / `TRUNCATED_FRAME` / `PROTOCOL_VERSION_MALFORMED` / `PROTOCOL_VERSION_MISMATCH` = **致命**；`DECODE_ERROR` / `UNSUPPORTED` = **非致命**（错误后连接可继续）。**无 `_ =>` 兜底分支**（`deny(clippy::wildcard_enum_match_arm)`） |
| `RunStatus` | `*_UNSPECIFIED=0` … `*_CANCELLED=5` | M1a 只产生单节点 Run |
| `NodeKind` | `*_UNSPECIFIED=0` / `RUN` / `AGENT` / `TOOL` | 同上 |
| `ApprovalDecision` | `*_UNSPECIFIED=0` / `ALLOW` / `DENY` / `ALLOW_SESSION` | M1a **不含** `e`（编辑命令）→ M1b |

> **`optional` 存在性规则（D-1 裁定）**：`Error.code` 与 `HandshakeRejected.code` 均为 **`optional`**。`None`（未设置）⇒ 视为**协议错误**（语义等同 `DECODE_ERROR`），**不得**按任何真实码处理。理由：proto3 的隐式 0 默认会把"缺失"**静默**别名成 `EMPTY_FRAME`（违反"不静默"）；`optional` 既给出存在性，又不新增枚举值（"闭合 7 值"与"无第三态"同时成立）。

## 6. 任务图结构（预留 ⑤；M1a 只产生单节点）

```mermaid
erDiagram
    Run ||--o{ Node : "nodes"
    Run ||--o{ Edge : "edges"
    Node ||--o{ Node : "parent_id / child_ids"
    Run ||--o| Orchestration : "orchestration?"
```

| 结构 | 字段 |
|---|---|
| `Run` | `id` / `goal` / `status`（`RunStatus`）/ `nodes` / `edges` / `orchestration`（可选） |
| `Node` | `id` / `parent_id` / `child_ids` / `kind`（`NodeKind`） |
| `Edge` | `from` / `to` |
| `Orchestration` | `mode`（M4 扩展位 `2 to 15`） |

> **M1a 只产生单节点**，但结构**可挂边与父子**（避免 M1b 重写任务模型）。

## 7. 版本与兼容策略

**协商判定表（三行穷尽互斥，无第三态）**

| `client.major` vs `server.major` | `client.minor` vs `server.minor` | 结果 | 应答 |
|---|---|---|---|
| 不等 | （任意） | **Reject** | `HandshakeRejected{code=PROTOCOL_VERSION_MISMATCH, client_version, server_version, hint}` 后**关连接** |
| 相等 | 相等 | **Accept** | `HandshakeAck{degraded=false, runtime_id, capabilities}` |
| 相等 | 不等 | **AcceptDegraded** | `HandshakeAck{degraded=true, reason, …}` + **一条 `Warning` 事件（该 `Warning` 必为该连接 `HandshakeAck` 之后的下一事件）** |

- 版本串解析规则：**`^\d+\.\d+$`**（两段十进制）；**畸形** ⇒ `PROTOCOL_VERSION_MALFORMED`，其响应**与 Reject 结构同构**（仅 `code` 不同）⇒ 响应形态唯一。
- **已知宽松边界**：规则字面**允许前导零** ⇒ `"01.0"` 与 `"1.0"` **数值等价** ⇒ 判为 **Accept**（**不是**畸形、**不是** Reject）。理由：避免"字符串不等但语义相等"的**假拒绝**；结果仍**确定唯一**。若 M2+ 跨语言客户端需要严格口径（拒绝前导零）⇒ **另立 Issue 收紧**。
- `capabilities`：字符串集合；有效能力 = 客户端声明 **∩** 服务端支持（**排序去重**后进应答）；**未知/缺失能力不导致拒绝**（M1a 无"必需能力"概念）。**M1a 不固定能力名集合**（客户端可声明任意字符串，服务端以自身支持清单作答）⇒ 规范化能力名与清单登记 **归 T2/M2**（本 Issue 只定义**协商语义**，不定义清单）。

**演进规则（proto3）**

| 规则 | 内容 |
|---|---|
| 字段编号 | **只增不改**；删除的编号/名字必须 `reserved`（防止旧客户端误读） |
| 未知**字段** | **不报错、已知字段正确、连接不断**；语义 = **被忽略（不保留）** —— `prost` **丢弃**未知字段（实测 `UNKNOWN_SURVIVED=false`）。**注意："忽略 ≠ 保留"**，故**不保证**"转发不丢失"（若 M4/M7 需要 relay/mixer 语义，须引入 `prost-reflect` 或手写 raw 解码，**届时另立 Issue**） |
| 未知**事件类型** | 客户端**忽略并继续**，连接不断（conformance C-4） |
| 破坏性变更 | **仅 `major` 变更时允许**（ADR-005：移动端不可强推升级） |
| JSON 可读回退 | **不在 M1a**（ADR-005 决策 5；`--mode json` 属 **M1c**，Epic §2.3） |
| 事件流落盘/回放 | 事件带单调序号（§2）；落盘（`logs/events-<runtime_id>.jsonl`，脱敏）与 `events.resume` **断线续传**（**已实现**，ADR-047：EventBus 历史环形缓冲 + `EventsResumed` 扩帧 + 缺口 fail-closed；路由结论 `Accepted`，ADR-158） |

## 8. 敏感字段与日志（与 Epic §4.13 联动）

| 要求 | 内容 |
|---|---|
| 协议**不承载**凭据明文 | M1a 凭据仅经 `$ENV_VAR`（**禁明文**，R13）；协议字段中**不得**出现 keychain/令牌值 |
| 可含敏感内容的字段 | `ToolCallStarted`（命令/路径）、`ToolCallFinished`（输出）、`ApprovalRequested`（待批动作）⇒ **日志按 §4.13 脱敏**：疑似密钥按模式掩码、路径仅记 workspace 相对路径 |
| 日志红线 | 凭据/令牌/环境变量值**一律不得入日志**（Epic §4.13；`TC-F11-5` 注入假密钥断言不出现） |

## 9. 兼容性矩阵与分期

| 客户端 | M1a | 备注 |
|---|---|---|
| Rust TUI（参考实现） | ✅ Rust↔Rust 实测（Epic §9 SP1 口径） | M1a 判定用 |
| 其他语言（Kotlin / Swift / C# / C） | — | **M2 前**（ADR-005 决策 1；跨语言生成与一致性 → M2） |
| 旧版客户端共存 | 由未知字段/未知事件语义 + `major` 协商保障 | ADR-005 决策 4 |

## 10. 变更流程

1. **改 `.proto`** ⇒ 同步本文件（编号分配图 + 消息表 + 一致性核对表）；
2. **Schema 变更**（含新增消息/字段/枚举值）**必须**在对应 Issue 中声明并经 `issue-reviewer` 评审（[`docs/schema/README.md`](../README.md) 硬性要求 2）；
3. **破坏性变更**（删字段、改类型/语义）**必须**提供迁移与回滚说明（本条同 2；M1a 尚无持久化数据，等效迁移 = `PROTOCOL_VERSION` 与 `.proto` 包名同步推进）；
4. 生成绑定**不入库**（`build.rs` + `prost` 写入 `OUT_DIR`）；构建前置 **`protoc`**（本机 `libprotoc 36.0`）与依赖版本 **精确锁定**（`prost`/`prost-build` `=0.14.4`）——三者（`.proto` 内容 hash + prost 版 + `protoc --version`）须随生成证据落盘（Issue #67 AC-1）。
5. **硬性要求 ⑤（索引/约束变更的性能影响）对本 Schema 判定为 N/A**：消息 Schema 不涉及数据库索引/约束；其性能面由**帧上限（4 MiB 定值）+ conformance C-5/C-6 + 性能证据**（Issue #67 §4.6-B）覆盖。
