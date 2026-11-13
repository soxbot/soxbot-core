# Intercom 会话发现面（ADR-033 M3 slice 1）

> **性质**：兼容说明（契约类不可逆面登记——cli `lib.rs` 导出面 + cli `Cargo.toml` 新增 tokio sync 依赖）。
> **无 `.proto` 改动**（L3 字段扫描零风险）；本文档登记的是**新增进程间面的语义与兼容承诺**。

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
- 进程退出 = intercom 线程终止 + 注册条目清理；跨进程复活是 M3 slice 2（ask/handover）范畴。
- 注册条目探活 = socket connect 判定；`pid` 字段未入条目（探活已足够，避免僵尸 pid 误判）。
