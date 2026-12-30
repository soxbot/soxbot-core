# ADR-120：#223 M1/T1 —— daemon 端点传输抽象

- **状态**：accepted（轻轨，2026-12-30）
- **日期**：2026-12-30
- **关联**：Epic #223（native Windows port）M1 / T1

## 1. 背景

#223 的 M1/T1 是「transport 抽象 + Unix 实现，Unix 行为不变」。

移植前的形态：daemon 端点用 `std::os::unix::net::UnixStream` / `UnixListener` 直接写在
**五处**，每处各自 `connect` / `bind` / 探活：

| 位置 | 做什么 |
| --- | --- |
| `runtime::intercom::probe_peer` | 探活（connect 成功即活） |
| `runtime::intercom::tell_peer` | 同步连接 + 写帧 |
| `runtime::intercom::rpc_call` | 同步连接 + 握手 + 请求/应答 |
| `runtime::lifecycle::probe_socket` | 探活（三态 Absent/NotReady/Reachable） |
| `runtime::server::{serve_with, serve_until_shared_at}` | `UnixListener::bind` + `accept` + 端点清理守卫 |
| `cli::attach::AttachClient` | 同步连接（客户端主面） |
| `cli::spawn_daemon::spawn_and_wait` | 就绪轮询（connect 成功即就绪） |

问题不是重复本身：**这七处是 Windows 移植要换掉的同一件事**。换七处 ⇒ 漏一处就在另一个
平台上静默走错（例如探活仍用 `exists()` 判「活着」）。

## 2. 裁定

### 2.1 唯一出口 `crates/runtime/src/transport.rs`

| 能力 | Unix 实现 | 非 Unix |
| --- | --- | --- |
| `connect(&Path) -> io::Result<SyncStream>` | `UnixStream::connect` | `Err(Unsupported)` |
| `bind(&Path) -> io::Result<AsyncListener>` | `tokio::net::UnixListener::bind` | `Err(Unsupported)` |
| `endpoint_present(&Path) -> bool` | `Path::exists` | `false` |
| `probe_alive(&Path) -> bool` | `endpoint_present` + `connect` 成功 | `false` |
| `EndpointGuard::new(path)` | Drop 即 `remove_file` | 空操作（[`ENDPOINT_IS_FILE`] = false） |
| `TRANSPORT_KIND` | `"unix-socket"` | `"unsupported"` |
| `ENDPOINT_IS_FILE` | `true` | `false` |

**「端点是不是文件」被显式表达**（`ENDPOINT_IS_FILE`），而不是让调用方从「路径存不存在」
自己推断：Unix 的 socket 是文件（bind 前清残留、退出 unlink），Windows 的命名管道不是。

### 2.2 只换字节流来源，不动协议

协议面仍在 `soxbot_protocol`（帧编解码 / 握手 / envelope）。`serve_connection` 本来就是泛型
（`S: AsyncReadExt + AsyncWriteExt + Unpin`），**一行未改**——它不需要知道流从哪来。

### 2.3 非 Unix 平台「显式失败」而不是留空

M2（Windows 传输）**本轮未做**。非 Unix 分支刻意写成「返回 `Unsupported` 并指向 #223 M2」：

- 调用方无需 `cfg`（七处调用点写法不变）；
- 失败是**显式**的（不静默、不 panic）；
- 依赖本 crate 的非 Unix 构建在本模块层面能编过（其余 crate 面另属 M4）。

**诚实边界**：这不等于「Windows 能跑」。`cargo check --target x86_64-pc-windows-msvc`
仍会在别处停（`rusqlite` bundled C 需要 MSVC 工具链、`rustix` 的 unix 面、
`core::tools::proc` 的 `sh -c` 等），那些属 M3/M4。本 ADR 只交付 M1/T1 这一格。

## 3. 改法（逐处）

- `runtime::intercom::{probe_peer, tell_peer, rpc_call}` → `transport::probe_alive` / `transport::connect`。
  `probe_peer` 从「自己判 exists + connect」变薄成「问 transport 活不活」，**判据不变**。
- `runtime::lifecycle::probe_socket` → `transport::endpoint_present` + `transport::connect`（三态不变）。
- `runtime::server`：`UnixListener::bind` → `transport::bind`；自带的 `SocketFileGuard` **删除**，
  改用 `transport::EndpointGuard`（同一实现，两处守卫调用点各改一行；测试里的两处引用同步）。
- `cli::attach::AttachClient`：`UnixStream` → `transport::SyncStream`；
  `cli::spawn_daemon`：就绪轮询 → `transport::probe_alive`（与 lifecycle 探活同判据）。
- 新增 `runtime::transport` 模块（`lib.rs` 注册 + 模块文档）。

**未改**：协议、帧、`serve_connection`、错误类型、日志、`RuntimePaths`（socket 路径仍是
`<root>/runtime.sock`）、cli 的同步/线程模型。

## 4. 测试（4 条，`transport::tests`）

| 测试 | 钉住什么 |
| --- | --- |
| `t1_unix_transport_kind_and_endpoint_is_file` | 本平台是 unix-socket、端点是文件（AC-1 的 Unix 面） |
| `t1_probe_alive_tracks_listener_lifecycle` | 不存在⇒不活；bind 后⇒活；Guard drop 后⇒不活 |
| `t1_stale_file_is_not_alive` | **存在 ≠ 活着**（stale 文件必须判死——判据是 connect 不是 exists） |
| `t1_connect_absent_endpoint_is_error` | 连不存在的端点 ⇒ `NotFound`（不透传假成功） |

回归：`cargo test -p soxbot-runtime -p soxbot-cli` 全绿（既有 528 + cli 705 条不变）。

## 5. 后果

- daemon 端点的平台差异**收在一处**（`runtime::transport`）；生产路径不再有直接
  `std::os::unix::net::Unix*` 引用（剩下的全在测试代码里）。
- Windows 移植下一步是 **M2**：在 `transport` 里实现命名管道（或环回 TCP）并补对应测试。
- Unix 行为逐字不变：`probe_peer` / `probe_socket` / `AttachClient` / 就绪轮询的判据与错误
  文案都保持原样（只换了取流的那一行）。
