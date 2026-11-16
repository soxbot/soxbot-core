# Intercom 会话发现面（ADR-033 M3 slice 1 + slice 2 + slice 3）

> **性质**：兼容说明（契约类不可逆面登记——cli `lib.rs` 导出面 + cli `Cargo.toml` 新增 tokio sync 依赖）。
> **slice 1 无 `.proto` 改动**（L3 字段扫描零风险）；**slice 2 新增 `.proto` 消息**（见 §5，编号分配与字段以 `.proto` 为真源）；**slice 3 零 IDL 变更**（见 §6，OQ-22/23 裁定：复用既有消息）。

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
- 进程退出 = intercom 线程终止 + 注册条目清理；跨进程 wake/wait 已由 slice 3 交付（见 §6）；**孤儿会话接管**（对端进程已死后跨进程抢 journal）**明确排除**——留给本进程 `/resume`（OQ-21 裁定）。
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

## 6. slice 3 新增面（跨进程 wake / wait；OQ-21~26 已批）

**零 IDL 变更**（OQ-22/23 裁定：wake 复用 slice 1 `RunSteer`+`autoRun`；wait 走轮询，编号段 102..119/121..149 reserved 不动，未来需秒级实时可平滑升级新消息）：

| 面 | 位置 | 语义 |
| --- | --- | --- |
| `wait_peer` | `runtime::intercom` | 跨进程 wait 客户端：握手 `scan_peers` 探活前置（对端死 ⇒ PeerExited，不假装在等）→ `GetState` 轮询（2s 固定间隔，分段睡可被取消打断）→ 终态判定 `peer_run_phase`（纯函数：running/queued ⇒ Pending，其余非空 ⇒ Settled，空 ⇒ NoRun，未知串诚实透传）→ 终态后 `fetch_last_assistant` 翻页取摘要（全量收敛，尾页 500 上限，降级臂空摘要不炸终态） |
| `rpc_call` 底座 | `runtime::intercom` | `ask_peer`/`handover_to_peer`/`wait_peer` 三客户端共用 RPC 骨架（握手 Ack/Warning 中间帧 + `RpcFailure{Rejected, Unreachable}` 两态）——单源化重构，行为不变 |
| `serve_until_shared_at` | `runtime::server` | `serve_until_shared` 的 store 根注入变体（生产方传 `RuntimePaths::resolve()` root，测试传临时根）；生产 `serve_until_shared` 委托它——accept 循环单一真源不复制 |
| `/wait <session-id>` | cli `tui_session` | 双段判别：进程内 registry handle 命中 ⇒ 子代理 wait 原语义不变；未命中查 peer 注册目录 ⇒ 跨进程 wait；两处皆未命中 ⇒ 既有未知 handle 文案。OQ-25 裁定 |
| `wait.completed` 留痕 | cli `tui_session` | 发起方 journal 事件（进程内留痕，不上 wire，§7.3 判例）：含 targetSessionId / 终态 / 结果摘要 |

**wait 行为契约**（OQ-24/26 裁定）：

- 能力面：状态/消息读取族属 `protocol.v1` 基础面，**零新能力**——旧端语义天然兼容（wait 只读对端 journal 状态，不触发对端行为）；
- 超时：固定 2s 轮询 + `delegate.timeoutSecs` 上限，超时如实报 Timeout 不静默；Esc 取消立即返回 Cancelled；
- 终态口径：`StateSnapshot.last_run_state`（succeeded/failed/cancelled/interrupted）为终态真源；成功取最后 assistant 摘要（§4.9 不静默截断），失败透传原因；
- busy 拒 / 无 intercom 拒 / 无 peer 条目拒 / 探活前置对端死拒——全部 fail-loud 三态文案（i18n 三语 8 键）。
