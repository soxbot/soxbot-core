# RPC 错误码、致命性与审批/队列时序

> **真相源**：`proto/soxbot/v1/common.proto`（`ErrorCode` 闭合枚举）+ `crates/protocol/src/frame.rs`（`FrameError::is_fatal`）。
> `Error.code` 与 `HandshakeRejected.code` 均为 `optional`（显式存在性，D-1 裁定）：**`None` ⇒ 协议错误**（语义等同 `DECODE_ERROR`），不得按任何真实码处理。

## ErrorCode 逐值语义（闭合 8 值）

| 值 | 码 | 致命性 | 语义 | 典型场景 |
|---|---|---|---|---|
| 0 | `EMPTY_FRAME` | **致命**（关连接） | 空帧（payload 0 字节） | 帧层解码失败 |
| 1 | `FRAME_TOO_LARGE` | **致命** | 超过 4 MiB 上限，读 payload 前即拒绝 | 恶意/异常客户端 |
| 2 | `TRUNCATED_FRAME` | **致命** | 帧不完整（length 与实际字节不符） | 半写/连接中断 |
| 3 | `DECODE_ERROR` | 非致命（连接继续） | protobuf 解码失败；i32 上未知 `ErrorCode` 取值也映为此 | 畸形 payload、未知枚举值 |
| 4 | `PROTOCOL_VERSION_MALFORMED` | **致命**（Reject 关连接） | 版本串不匹配 `^\d+\.\d+$` | 客户端 bug |
| 5 | `PROTOCOL_VERSION_MISMATCH` | **致命**（Reject 关连接） | `major` 不等 | 跨大版本客户端 |
| 6 | `UNSUPPORTED` | 非致命（连接继续） | 已定义但本版本未承接（fail-loud 显式拒绝，不静默忽略） | ①**服务端未装配执行核**（`serve` 时 `run_driver=None`）：`RunStart`/`ApprovalAnswer`；②`SessionDelete` 的 `confirm` 缺失/有活动 run；③`RunCancel` 的 `run_id` 不匹配活动 run；④intercom 不可用 |
| 7 | `NOT_FOUND` | 非致命（连接继续） | 请求-响应面目标不存在（fail-closed） | `GetState`/`GetMessages`/`SessionFork`/`SessionTree` 的目标会话；`SessionImport` 路径缺失；`RunCancel` 无此活动 run |

> **帧层 vs 请求-响应面**：`FrameError`（帧层）双射恰 7 值（0~6）；`NOT_FOUND`(7) **只出现在** `Error.code`（请求-响应面）——两侧枚举闭合集合各自独立，不互相挤占。

## 请求-响应面失败语义（fail-closed 判据）

- 读取族（`GetState`/`GetMessages`）与树操作族目标会话不存在 ⇒ `Error(NOT_FOUND)`——**读取没有「排队」语义**，与 steer 的回落形成对比。
- 热切换族复验失败（模型不可选 / 档位值域外）⇒ `Error` + **原配置不变**（复验先行 + `config_ops::set` 原子写的结构保证——AC-4 失败不变）。
- `SessionImport`：路径不存在 ⇒ `NOT_FOUND`；journal 解析失败 ⇒ `DECODE_ERROR`（文件级校验 fail-closed）。
- `RunSteer` **空正文 / `RunFollowUp` 空 `session_id`** ⇒ `Error`（不静默入队）。

## 队列时序（steer / follow_up 两臂）

```mermaid
sequenceDiagram
    participant C as 客户端
    participant H as daemon
    Note over H: run 进行中
    C->>H: RunSteer(text)
    H-->>C: QueueUpdated(steer_depth=1)（事件流面）
    Note over H: 模型下一请求前注入（Role::User + SteerInjected 事件）
    C->>H: RunFollowUp(text)
    H-->>C: QueueUpdated(follow_up_depth=1)
    Note over H: run 结束 ⇒ follow_up 队首开启下一 run
    C->>H: QueueClear
    H-->>C: QueueUpdated(steer_depth=0, follow_up_depth=0)
```

- **回落语义（契约钉死）**：`RunSteer` 指定了 `run_id` 且不匹配活动 run ⇒ **转 follow_up 排队，不报错**；空 `run_id` ⇒ 视为对当前活动 run 插话（无活动 run 时同样回落排队）。
- 两臂全部落 journal（steer 来源标注 = provenance 面，ADR-030）。
- 集成方以 `QueueUpdated` 的两深度为机器判定真值；`action` 字段仅诊断。

## 审批时序

```mermaid
sequenceDiagram
    participant C as 客户端
    participant H as daemon
    H-->>C: ApprovalRequested(approval_id, tool, summary)
    C->>H: ApprovalAnswer(approval_id, decision)
    Note over C,H: decision ∈ ALLOW | DENY | ALLOW_SESSION
    H-->>C: （工具继续或拒绝的后续事件流）
```

- **首值危险默认防护**：`ApprovalDecision` 的 0 = `UNSPECIFIED`（不是 `ALLOW`）——「客户端忘了填」不等价于「批准」。
- `ALLOW_SESSION` = 本会话内同类动作不再询问（scope 语义与 TUI 一致）。
- 审批超时/断线语义：引用 [ADR-029](../../design/decisions/)（审批策略与超时预算）。**`ApprovalRequested` 已有生产者**——daemon 路径 `run_driver::rpc_approval_hook`（ask 档才挂；`ApprovalAnswer` 上行经 `ApprovalPending::answer` 投递，未知 `approval_id` ⇒ 结构化 `UNSUPPORTED`）；TUI 路径同构（mpsc 阻塞桥）。本节为**生效契约**，不是前瞻。
- 超时：由 `answerTimeoutMs` 控制——**缺省（`None`）⇒ 不超时**（与 TUI 同语义，单一键同源）；显式配置才 `recv_timeout`。到点 ⇒ `PromptAnswer::Timeout`，闸门给 **distinct reason**（`APPROVAL_TIMEOUT_REASON`），**不冒充「业主拒绝」**。
- 断线 / 停机 / 取消：`ApprovalPending::deny_all()` 把全部 pending 置 `Deny`（fail-closed，解除 hook 阻塞）。

## 客户端实现清单（Do / Don't）

**必须**：
1. 握手前置；按 `seq` 分流（0 ⇒ 配对请求应答，>0 ⇒ 事件流，单调校验）。
2. `body` 未设置（`None`）⇒ 忽略该帧并继续（未知消息兼容语义）。
3. `Error.code` 为 `None` ⇒ 按协议错误处理，不按真实码处理。
4. `BudgetUpdated` 的 `input_tokens/output_tokens == 0` ⇒ 不显示（不造数）。

**禁止**：
1. 对 `UNSUPPORTED` 断连（非致命——连接继续）。
2. 把 `tokens_used/tokens_limit` 当计费累计（量纲不同，见 messages.md BudgetUpdated）。
3. 解析失败静默重试 `DECODE_ERROR` 面（先查客户端 payload 构造）。
