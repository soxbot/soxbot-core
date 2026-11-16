# Intercom 会话发现面（ADR-033 M3 slice 1 + slice 2）

> **性质**：兼容说明（契约类不可逆面登记——cli `lib.rs` 导出面 + cli `Cargo.toml` 新增 tokio sync 依赖）。
> **slice 1 无 `.proto` 改动**（L3 字段扫描零风险）；**slice 2 新增 `.proto` 消息**（见 §5，编号分配与字段以 `.proto` 为真源）。

## 1. 新增面

| 面 | 位置 | 语义 |
| --- | --- | --- |
| `serve_until_shared` | `runtime::server` | `serve_until` 的共享队列变体：调用方持有 `Arc<Mutex<SteerQueue>>`（与主 Run 的 `RunOverrides.steer_inbox` 同一实例），`RunSteer` 插话直达 TUI 主对话轮边界。既有 `serve_until` 签名与行为**不变**（内部自建队列），二进制与集成方零影响 |
| `intercom` 模块 | `runtime::intercom` | peer 注册目录 `<root>/sessions/active/<session_id>.json`（原子写 tmp+rename）+ `scan_peers`（socket 探活剔除 stale）+ `tell_peer`（同步客户端：握手 → `RunSteer`（空 `run_id`）→ 收 `HandshakeAck`（必经中间帧，可带 `Warning`）→ `QueueUpdated`/`Error` 应答） |
| `IntercomRuntime` | `cli::intercom` | TUI 宿主：独立线程 + current_thread tokio runtime 跑 `serve_until_shared`；socket = `<root>/runtime/tui-<pid>.sock`（每会话一 socket，Q2 裁定）；注册/注销与 TUI 生命周期绑定 |
| `delegate.intercom.autoRun` | `runtime::config` | 空闲会话收到 follow_up 类插话时自动开新 run（缺省 `true`）。**新增配置键，缺省开启**——不写即旧行为的增强面，无破坏 |

## 2. 协议复用承诺（零新增消息）

intercom 的线上帧**全部复用 protocol v1 既有消息**：`Handshake`/`HandshakeAck`/`HandshakeRejected`/`Warning`/`RunSteer`/`QueueUpdated`/`Error`。字段与编号以 `.proto` 为真源；本批**不改 `.proto`**。

## 3. 客户端行为契约（`tell_peer`）

1. 握手 `Ack` 是**必经中间帧**：客户端收 Ack 后继续等业务应答，不把它当终帧（旧实现缺陷已修，见 fastlane）。
2. 服务端降级（minor 不匹配）⇒ Ack 后可跟一帧 `Warning`，客户端跳过不误判。
3. 应答三态：`QueueUpdated` ⇒ `Queued`；`Error` ⇒ `Rejected`（code/detail 透传）；其他 body ⇒ `Rejected{code:-1}`（「意外应答」，不 panic）。
4. 连接异常（写失败 / EOF / ECONNRESET / 5s 读超时）⇒ `Unreachable{reason}`，调用方 fail-open 回显。

## 4. 已知边界

- **粘包**：服务端 `read_frame` 一次 feed 解出的多帧全部入 pending 队列（不丢帧）——修复前同 read 粘包的第二帧会被静默丢弃（生产 bug，本批修复并加回归测试）。
- 进程退出 = intercom 线程终止 + 注册条目清理；跨进程复活（resume/wait）是 M3 slice 3 范畴。
- 注册条目探活 = socket connect 判定；`pid` 字段未入条目（探活已足够，避免僵尸 pid 误判）。

## 5. slice 2 新增协议面（跨进程 ask / handover；OQ-16~20 已批）

**IDL 变更**（唯一真相源 = `proto/soxbot/v1/*.proto`）：

| 消息 | 方向 | 编号 | 语义 |
| --- | --- | --- | --- |
| `RunAsk` | C→H | **100** | 单轮咨询：`peer_session_id`（= 发起方会话 id，对端据此装载发起方历史）+ `question` |
| `RunHandover` | C→H | **101** | 移交：`target_session_id` + `payload`（发起方装配：journal 尾部 50 条 + 任务摘要） |
| `AskReply` | H→C(resp) | **120** | ask 成功 ⇔ 答复正文；handover 成功 ⇔ 对端回执摘要；`ok=false` ⇔ 拒绝/失败（`answer` 带原因，非 `Error` 帧） |

编号分配图同步修订：客户端新批 **102..119 reserved**、服务端新批 **121..149 reserved**（只增不改）。

**能力协商**（语义防呆——协议兼容性不因此改变）：

- 新能力名 `intercom.ask` / `intercom.handover`（`soxbot_protocol::negotiate::{CAP_INTERCOM_ASK, CAP_INTERCOM_HANDOVER}`）；
- **旧端兼容事实**：oneof 新成员在旧端解码为 `body=None` 静默忽略（fail-open，不炸）——但旧端不会应答 ⇒ 发起方白等；
  故 `ask_peer`/`handover_to_peer` 握手声明对应能力，发起方以**能力交集**判定：交集为空（对端旧版）⇒ **拒发**（调用方显式报错）；
- 对端为本批版本但未注入跨进程面（serve 侧无执行核）⇒ `Error(UNSUPPORTED)`（显式拒绝，不静默、不排队）。

**服务臂语义**（`runtime::server::IntercomExecutor` + `runtime::run::{run_intercom_ask, run_intercom_handover}`）：

- `Ask`（OQ-16）：advisor 式单轮——对端只读回答；**不落对端 journal、不耗 delegate 预算**；advisor 未配置 / rank 拒绝 / 发起方会话不存在或无历史 ⇒ `AskReply{ok:false}`；
- `Handover`（OQ-17/20）：对端按 payload **开新 run**（新会话，普通用户消息承接，不装角色/delegate seam）；对端 journal 留痕 `handover.received`；发起方留痕 `handover.sent`；**发起方会话挂起不归档**（/resume 可续——TUI 侧语义，协议不携带状态指令）；
- 超时（OQ-19）：服务臂沿用 `delegate.timeoutSecs` 语义链（advisor 单轮走 provider 流层预算）；客户端 5s 读超时为底线兜底。

**TUI 面**：`/ask <session-id> <question>`（同步等待，Esc 取消等待）、`/handover <session-id>`（二段式破坏性确认：无 `confirm` 后缀只显示确认提示）；与 `/council` 同纪律（独立 done 通道 + busy 拒 + 三态文案）。

**客户端行为契约（`ask_peer` / `handover_to_peer`，与 `tell_peer` 同骨架）**：Ack/Warning 为必经中间帧；应答三态 `AskReply ⇒ Answered{ok,answer}` / `Error ⇒ Rejected` / 其他 ⇒ `Rejected{code:-1}`；连接异常 ⇒ `Unreachable`。
