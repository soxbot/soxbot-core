//! 最小对端（`loopback-server`）—— Issue #67 · TT-4（AC-4 / AC-5 / AC-6 / AC-7 的可判定出口）。
//!
//! # 用途与边界（**只依赖协议层**）
//!
//! 本文件是 Issue §2.1 的「conformance 最小对端」：只用 `soxbot-protocol` + `std`
//! （**不依赖** `core` / `runtime`——依赖白名单见 Issue #4 §4.2），用 **UDS** 做真实 socket 往返。
//! 它**不是** T2 的 Runtime：`session.*` / `run.*` 等已定义请求在本对端**无业务语义**
//! （语义归 T2/T3/T8），本对端只实现协议层**可机械判定**的三件事：
//!
//! 1. **握手三分支**（§4.2.3 判定表 + 图 4-2）：`Accept` / `AcceptDegraded`（另发**一条** `warning`）
//!    / `Reject`（`handshake.rejected` 之后**关连接**）；
//! 2. **未知事件类型被忽略并继续**（AC-5 / C-4：`body` 未设置 ⇒ 不报错、连接不断）；
//! 3. **`Unsupported` 臂 ⇒ 结构化 `UNSUPPORTED`**（AC-6：**非致命** ⇒ 连接继续；
//!    ADR-158 起探针用**方向不符**的 `warning`，`events.resume` 已是已定义请求）。
//!
//! # 确定性（禁止 flaky）
//!
//! * **先绑定监听器，再起 `accept` 线程** ⇒ 客户端连接**无竞态**；
//! * 客户端连接用**有界重试**（[`CONNECT_DEADLINE`]，失败即重试）——**不是**"裸 `sleep` 等待就绪"；
//! * 客户端读/写均设**时限**（[`IO_DEADLINE`]）⇒ 卡住时得到的是 **`Err`**，不是"挂住不返回"；
//! * `accept` 与单连接处理均**非阻塞 + 停止位 + 最长存活**（[`SERVER_MAX_LIFETIME`]）
//!   ⇒ 测试可确定性收尾（`shutdown` 延迟 ≤ 轮询粒度），线程不泄漏；
//! * 临时 socket 路径在系统临时目录下的**唯一**子目录内，`Drop` 时**清理**（socket 文件 + 目录）。
//!
//! # 本文件同时也是 conformance 目标的 `#[path]` 模块
//!
//! `crates/protocol/tests/conformance.rs` 以
//! `#[path = "../examples/loopback-server.rs"] mod loopback;` 引入本文件 ⇒
//! **同一份对端实现**既是对端、也是被测件（**不复制**第二份实现）。
//! 因此 `main` 用 `#[cfg(not(test))]` 排除：被 include 时本文件不是 crate 根，`main` 只会成为死代码
//! （**不得**用 `#[allow(dead_code)]` 抑制）。本文件全部 API 均为 `pub`（`pub` 项在两种编译形态下
//! 都不触发 `dead_code`），仅有的私有函数都从 `pub` 函数可达。
//!
//! # 决策记录（本文件内的自主技术决定；实现者报告已登记）
//!
//! | # | 决定 | 理由 |
//! |---|------|------|
//! | P-1 | 致命帧错误（如 `FRAME_TOO_LARGE`）时**先回一帧结构化 `error`，再关连接** | §4.2.2 只要求"致命 ⇒ 必须关连接"，未禁止回执；回执使 C-6 的"给出结构化错误"可经 socket **机械判读**（备选：不回执直接关；未采用） |
//! | P-2 | 对端**串行**处理连接（同时一条），accept / 连接处理均非阻塞轮询 1ms | §4.5 明确本 Issue 无并发 / 共享状态面；串行 + 停止位 ⇒ 测试收尾确定、无线程泄漏 |
//! | P-3 | 已定义请求（`session.*` / `run.*` / `events.resume`）**不应答** | 业务语义归 T2/T3/T8（§2.2 硬边界）；本对端只保证连接不断 —— C-3 / C-4 的"连接不断"由**方向不符的 `warning` 探针**回执机械判读（ADR-158） |
//! | P-4 | 连接级 IO 错误（对端提前关闭等）**不终止**监听循环 | 监听循环的终止条件只有停止位 / 最长存活；线程 **panic** 仍经 `JoinHandle::join` 上报（测试会失败） |

#![deny(clippy::wildcard_enum_match_arm)] // 闭合枚举：禁 `_ =>` 兜底（Issue §4.2.2）

use std::collections::VecDeque;
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Read, Write};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use soxbot_protocol::frame::{self, FrameDecoder, FrameError, MAX_FRAME_BYTES};
use soxbot_protocol::negotiate::{self, ClientRoute, EventSeq, PROTOCOL_VERSION, ServerEndpoint};
use soxbot_protocol::v1;
use soxbot_protocol::v1::envelope::Body;

// ───────────────────────────────────────────────────────────── 对端规格（定值）

/// 可执行文件名（用法提示用；`env!("CARGO_BIN_NAME")` 对 example 目标不可用）。
pub const BINARY_NAME: &str = "loopback-server";

/// 对端**发布**的运行时标识（T2 起换真实值；本 Issue 用固定测试值，§4.2.3）。
pub const RUNTIME_ID: &str = "loopback-runtime-1";

/// 对端**支持**的能力清单（协商时与客户端声明取交集；§4.2.3）。
pub const SERVER_CAPABILITIES: [&str; 2] = ["streaming", "tools"];

/// 客户端连接对端的**总时限**（有界重试；失败即重试，超出即 `Err`）。
pub const CONNECT_DEADLINE: Duration = Duration::from_secs(10);

/// 单次 socket 读 / 写的**时限**（超时 ⇒ `Err` ⇒ 测试失败而非挂起）。
pub const IO_DEADLINE: Duration = Duration::from_secs(10);

/// accept / 单连接处理的**轮询粒度**（⇒ 停止位生效延迟 ≤ 1ms，测试收尾确定）。
const POLL_INTERVAL: Duration = Duration::from_millis(1);

/// 对端线程的**最长存活**（安全网：即使停止位永不置起，线程也不会永久泄漏）。
const SERVER_MAX_LIFETIME: Duration = Duration::from_secs(30);

/// 临时 socket 路径序号（同进程内多次启动 ⇒ 路径唯一，避免碰撞）。
static SOCKET_SEQ: AtomicU32 = AtomicU32::new(0);

/// 对端规格（`ServerEndpoint::released` ⇒ 版本 = 本 Issue 发布值 [`PROTOCOL_VERSION`]）。
#[must_use]
pub fn server_endpoint() -> ServerEndpoint {
    ServerEndpoint::released(
        RUNTIME_ID,
        SERVER_CAPABILITIES
            .iter()
            .map(|capability| (*capability).to_string())
            .collect(),
    )
}

/// 握手帧（驱动侧构造；`seq = 0`：客户端请求不占事件流序号）。
#[must_use]
pub fn handshake_envelope(
    protocol_version: &str,
    capabilities: &[&str],
    client_id: &str,
) -> v1::Envelope {
    v1::Envelope {
        seq: 0,
        body: Some(Body::Handshake(v1::Handshake {
            protocol_version: protocol_version.to_string(),
            capabilities: capabilities
                .iter()
                .map(|capability| (*capability).to_string())
                .collect(),
            client_id: client_id.to_string(),
        })),
    }
}

/// **`Unsupported` 臂的活性探针**（ADR-158 起）：`warning` 是**服务端 → 客户端**方向的消息，
/// 客户端发来即「方向不符」⇒ 对端回**结构化 `UNSUPPORTED`**（非致命，连接继续）。
///
/// 为什么不是 `events.resume`：自 ADR-158 起它是**已定义请求**（`Accepted`），对端 P-3
/// 「已定义请求不应答」⇒ 它不再能当探针。`tag` 会进回执 `detail`，用于断言
/// 「应答必须对应**它自己**那帧」（C-4 / C-5 的粘包与自对应判据）。
#[must_use]
pub fn unsupported_probe_envelope(tag: u64) -> v1::Envelope {
    v1::Envelope {
        seq: 0,
        body: Some(Body::Warning(v1::Warning {
            message: format!("probe-{tag}"),
        })),
    }
}

// ───────────────────────────────────────────────────────────── 临时 socket 路径

/// 临时 UDS 路径守卫：`Drop` ⇒ 删除 socket 文件与临时目录（**不留残留**）。
pub struct SocketPath {
    path: PathBuf,
    dir: PathBuf,
}

impl SocketPath {
    /// 在系统临时目录下建**唯一**子目录，并给出其中的 socket 路径。
    ///
    /// 优先用 `/tmp`（路径短 ⇒ 远离 `sun_path` 104 字节上限）；不可用时退回 `env::temp_dir()`。
    pub fn new(tag: &str) -> io::Result<Self> {
        let name = format!(
            "soxbot-tt4-{tag}-{}-{}",
            std::process::id(),
            SOCKET_SEQ.fetch_add(1, Ordering::Relaxed)
        );
        let base = if Path::new("/tmp").is_dir() {
            PathBuf::from("/tmp")
        } else {
            env::temp_dir()
        };
        let dir = base.join(name);
        fs::create_dir_all(&dir)?;
        Ok(Self {
            path: dir.join("s.sock"),
            dir,
        })
    }

    /// socket 文件路径。
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for SocketPath {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        let _ = fs::remove_dir(&self.dir);
    }
}

// ───────────────────────────────────────────────────────────── 服务端

/// 最小对端实例：临时 UDS 路径 + 后台 `accept` 线程（**先绑定再起线程**）。
pub struct LoopbackServer {
    socket: SocketPath,
    stop: Arc<AtomicBool>,
    serving: Option<JoinHandle<io::Result<()>>>,
}

#[cfg(unix)]
impl LoopbackServer {
    /// 启动对端（绑定监听器 ⇒ 起后台线程）。
    pub fn start(tag: &str) -> io::Result<Self> {
        let socket = SocketPath::new(tag)?;
        let listener = UnixListener::bind(socket.path())?;
        let stop = Arc::new(AtomicBool::new(false));
        let serving = thread::spawn({
            let stop = Arc::clone(&stop);
            move || serve_on(listener, &stop)
        });
        Ok(Self {
            socket,
            stop,
            serving: Some(serving),
        })
    }

    /// socket 路径。
    #[must_use]
    pub fn path(&self) -> &Path {
        self.socket.path()
    }

    /// 连接对端（**有界重试**，总时限 [`CONNECT_DEADLINE`]）。
    pub fn connect(&self) -> io::Result<PeerClient> {
        PeerClient::connect(self.path(), CONNECT_DEADLINE)
    }

    /// 停止后台线程并 `join`；返回线程结论（`Err` ⇒ 对端线程异常 / panic ⇒ 测试必须失败）。
    pub fn shutdown(&mut self) -> io::Result<()> {
        self.stop.store(true, Ordering::Relaxed);
        match self.serving.take() {
            Some(serving) => match serving.join() {
                Ok(result) => result,
                Err(_) => Err(io::Error::other("对端线程 panic")),
            },
            None => Ok(()),
        }
    }
}

impl Drop for LoopbackServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(serving) = self.serving.take() {
            let _ = serving.join();
        }
    }
}

/// 在**已绑定**的监听器上 accept（非阻塞 + 停止位 + 最长存活 ⇒ 无挂起、无泄漏）。
///
/// "先绑定后起线程"是本结构的确定性来源：客户端 `connect` 时监听器**已在 listen**，
/// 不存在"路径已存在但尚未 listen"的竞态窗口（连接不会被拒，也就无需以 `sleep` 兜底）。
/// `EMFILE` / `ENFILE` 的可重试判定（Linux 与 macOS 上这两个 errno 数值相同）。
///
/// 本文件是 conformance 最小对端（只依赖 `soxbot-protocol` + `std`，依赖白名单见
/// Issue #4 §4.2），看不到任何 crate 的 `#[cfg(test)]` 模块 ⇒ 判据在此留一份自足副本。
/// 与 `crates/{core,runtime,cli}/src/test_support.rs` 的判据**必须相等**（由
/// `crates/cli/src/test_support.rs` 的相等断言机械钉住）。
fn is_transient_fd_exhaustion(err: &io::Error) -> bool {
    matches!(err.raw_os_error(), Some(24) | Some(23))
}

#[cfg(unix)]
pub fn serve_on(listener: UnixListener, stop: &AtomicBool) -> io::Result<()> {
    listener.set_nonblocking(true)?;
    let deadline = Instant::now() + SERVER_MAX_LIFETIME;
    while !stop.load(Ordering::Relaxed) && Instant::now() < deadline {
        match listener.accept() {
            // P-4：连接级错误不终止监听循环（线程 panic 仍经 join 上报）。
            Ok((stream, _peer)) => {
                let _connection_result = handle_connection(stream, stop);
            }
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => thread::sleep(POLL_INTERVAL),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            // ADR-084：瞬时 fd 耗尽（EMFILE/ENFILE）不得终止监听循环。
            Err(ref err) if is_transient_fd_exhaustion(err) => thread::sleep(POLL_INTERVAL),
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

/// 单连接处理：**每连接一个解码器**（§4.5：解码器非共享；本 Issue 无跨线程共享状态）。
///
/// 行为（逐条对应 AC）：握手三分支（§4.2.3）；未知事件 / 未知字段 ⇒ 忽略并继续（AC-5）；
/// `Unsupported` 臂（方向不符 / M4 预留）⇒ `UNSUPPORTED`（非致命，AC-6）；
/// 致命帧错误 ⇒ 结构化回执后**关连接**（§4.2.2）。
#[cfg(unix)]
pub fn handle_connection(mut stream: UnixStream, stop: &AtomicBool) -> io::Result<()> {
    let mut decoder = FrameDecoder::new();
    let mut events = EventSeq::new();
    let mut buf = [0u8; 8192];
    stream.set_nonblocking(true)?;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        match stream.read(&mut buf) {
            Ok(0) => return Ok(()), // EOF：客户端已关连接
            Ok(received) => {
                for outcome in decoder.feed(&buf[..received]) {
                    match outcome {
                        Ok(envelope) => {
                            if !respond(&stream, &mut events, &envelope)? {
                                return Ok(()); // 致命（Reject）⇒ 关闭连接（§4.2.2 / 图 4-2）
                            }
                        }
                        Err(err) if err.is_fatal() => {
                            // P-1：先给出**结构化错误**，再关连接。
                            let reply = frame_error_envelope(
                                &mut events,
                                err,
                                &format!(
                                    "致命：本端随即关闭连接（帧上限 = {MAX_FRAME_BYTES} 字节，§4.2.1 定值）"
                                ),
                            );
                            write_all_bounded(&stream, &frame::encode(&reply))?;
                            return Ok(());
                        }
                        Err(err) => {
                            // 非致命（DECODE_ERROR / UNSUPPORTED）：发 error 事件后**继续**（§4.2.2）。
                            let reply = frame_error_envelope(
                                &mut events,
                                err,
                                "非致命：连接继续（§4.2.2）",
                            );
                            write_all_bounded(&stream, &frame::encode(&reply))?;
                        }
                    }
                }
            }
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => thread::sleep(POLL_INTERVAL),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
}

/// **T5-G 本地副本**：降级 reason（与 `Key::RpcDetailDegradedReason` zh 面逐字节同形）。
fn local_degraded_reason(client_version: &str, server_version: &str) -> String {
    format!(
        "版本降级接受：客户端 = {client_version}，服务端 = {server_version}；major 相同而 minor 不同 ⇒ 能力取交集，连接继续（本提示不得静默）。"
    )
}

/// **T5-G 本地副本**：Reject hint（两种形态，与迁移前 `mismatch_hint`/`malformed_hint` 逐字节一致）。
fn local_reject_hint(error: FrameError, client_version: &str, server_version: &str) -> String {
    match error {
        FrameError::ProtocolVersionMalformed => format!(
            "版本串 {client_version:?} 不匹配 ^\\d+\\.\\d+$（须为两段十进制 major.minor）；服务端 = {server_version}；请以 <major>.<minor> 形式（例如 \"1.0\"）重发握手（本连接将被服务端关闭）。"
        ),
        FrameError::EmptyFrame
        | FrameError::FrameTooLarge
        | FrameError::TruncatedFrame
        | FrameError::DecodeError
        | FrameError::ProtocolVersionMismatch
        | FrameError::Unsupported => format!(
            "协议版本不兼容：客户端 = {client_version}，服务端 = {server_version}；major 必须相等（本连接将被服务端关闭）。请改用 major 与服务端一致的客户端后重连。"
        ),
    }
}

/// 单帧应答：`Ok(true)` = 连接继续；`Ok(false)` = 本端应关闭连接。
#[cfg(unix)]
fn respond(
    stream: &UnixStream,
    events: &mut EventSeq,
    envelope: &v1::Envelope,
) -> io::Result<bool> {
    match negotiate::route_client_message(envelope) {
        ClientRoute::Handshake => {
            let Some(Body::Handshake(handshake)) = &envelope.body else {
                return Ok(true); // 路由已判为握手 ⇒ 本臂不可达（保持无 panic 的闭合 match）
            };
            let negotiation = negotiate::negotiate(handshake, &server_endpoint());
            // 应答 `seq = 0`：应答不是事件流成员（见 `Negotiation::response` 的文档）。
            // **T5-G**：文案面由对端自持（examples 在棘轮扫描面外；与迁移前逐字节一致）。
            write_all_bounded(
                stream,
                &frame::encode(&negotiation.response(local_degraded_reason, local_reject_hint)),
            )?;
            if let Some(mut warning) = negotiation.warning_event(local_degraded_reason) {
                // AcceptDegraded 必发**一条** `warning`（不静默；它占事件流序号 ⇒ 用 `EventSeq` 盖章）。
                events.stamp(&mut warning);
                write_all_bounded(stream, &frame::encode(&warning))?;
            }
            Ok(!negotiation.must_close_connection())
        }
        ClientRoute::Unsupported => {
            // **ADR-158**：`events.resume` 已是已定义请求（`Accepted`，对端 P-3 不应答），
            // 所以探针改用方向不符的 `warning`；`message` 里带 `tag`（`probe-<tag>`）⇒
            // 回执 `detail` 能对应**它自己**那帧（C-4 / C-5 的自对应与粘包判据依靠它）。
            let detail = match &envelope.body {
                Some(Body::Warning(warning)) => {
                    format!("方向不符：该消息属服务端 → 客户端方向（tag = {}）。", warning.message)
                }
                _ => "Issue #67 §4.2.2：UNSUPPORTED 非致命 ⇒ 连接继续".to_string(),
            };
            let mut reply = negotiate::unsupported_error_envelope(
                0,
                "该消息不能由客户端发送（显式结构化拒绝，非致命）",
                detail,
            );
            events.stamp(&mut reply);
            write_all_bounded(stream, &frame::encode(&reply))?;
            Ok(true)
        }
        ClientRoute::Ignored => Ok(true), // 未知 oneof 成员 ⇒ 忽略并继续（AC-5 / C-4）
        ClientRoute::Accepted => Ok(true), // P-3：M1a 无业务语义 ⇒ 只保持连接
    }
}

/// 帧层错误的**结构化**回执（`Envelope.error`；`code` 经 D-1 的 `optional` 规则可机械判读）。
fn frame_error_envelope(events: &mut EventSeq, err: FrameError, detail: &str) -> v1::Envelope {
    let mut envelope = v1::Envelope {
        seq: 0,
        body: Some(Body::Error(v1::Error {
            code: Some(err.error_code() as i32),
            message: format!(
                "帧层错误 {err}（{}）",
                if err.is_fatal() {
                    "致命"
                } else {
                    "非致命"
                }
            ),
            detail: detail.to_string(),
        })),
    };
    events.stamp(&mut envelope);
    envelope
}

// ───────────────────────────────────────────────────────────── 驱动侧客户端

/// conformance 驱动侧客户端（长度前缀帧读写；读 / 写均**有界**）。
#[cfg(unix)]
pub struct PeerClient {
    stream: UnixStream,
    decoder: FrameDecoder,
    pending: VecDeque<v1::Envelope>,
}

#[cfg(unix)]
impl PeerClient {
    /// 连接（**有界重试**：`connect` 失败即重试，超时 ⇒ `Err`；不使用"裸 `sleep` 等待就绪"）。
    pub fn connect(path: &Path, deadline: Duration) -> io::Result<Self> {
        let started = Instant::now();
        loop {
            match UnixStream::connect(path) {
                Ok(stream) => {
                    stream.set_read_timeout(Some(IO_DEADLINE))?;
                    stream.set_write_timeout(Some(IO_DEADLINE))?;
                    return Ok(Self {
                        stream,
                        decoder: FrameDecoder::new(),
                        pending: VecDeque::new(),
                    });
                }
                Err(err) => {
                    if started.elapsed() >= deadline {
                        return Err(io::Error::new(
                            err.kind(),
                            format!("对端 socket {path:?} 在 {deadline:?} 内未就绪：{err}"),
                        ));
                    }
                    thread::sleep(POLL_INTERVAL);
                }
            }
        }
    }

    /// 送一帧（长度前缀 + payload）。
    pub fn send(&mut self, envelope: &v1::Envelope) -> io::Result<()> {
        self.send_bytes(&frame::encode(envelope))
    }

    /// 直接送字节（分片 / 粘包 / 超限前缀用例用：可把一帧拆成多次写、或把多帧并成一次写）。
    pub fn send_bytes(&mut self, bytes: &[u8]) -> io::Result<()> {
        write_all_bounded(&self.stream, bytes)?;
        self.stream.flush()
    }

    /// 读下一帧：`Ok(Some)` = 一帧；`Ok(None)` = 对端已关连接（EOF）；读超时 ⇒ `Err`（不挂起）。
    pub fn next_frame(&mut self) -> io::Result<Option<v1::Envelope>> {
        if let Some(envelope) = self.pending.pop_front() {
            return Ok(Some(envelope));
        }
        let mut buf = [0u8; 8192];
        loop {
            match self.stream.read(&mut buf) {
                Ok(0) => return Ok(None),
                Ok(received) => {
                    for outcome in self.decoder.feed(&buf[..received]) {
                        match outcome {
                            Ok(envelope) => self.pending.push_back(envelope),
                            Err(err) => {
                                return Err(io::Error::new(
                                    io::ErrorKind::InvalidData,
                                    format!("对端帧非法：{err}"),
                                ));
                            }
                        }
                    }
                    if let Some(envelope) = self.pending.pop_front() {
                        return Ok(Some(envelope));
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) => return Err(err),
            }
        }
    }
}

/// 带**总时限**的写：非阻塞 socket 的 `WouldBlock` 即重试；超时 ⇒ `Err`（不挂起）。
#[cfg(unix)]
pub fn write_all_bounded(stream: &UnixStream, mut bytes: &[u8]) -> io::Result<()> {
    let deadline = Instant::now() + IO_DEADLINE;
    let mut writer: &UnixStream = stream;
    while !bytes.is_empty() {
        match writer.write(bytes) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "写操作返回 0 字节",
                ));
            }
            Ok(written) => bytes = &bytes[written..],
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        format!("写超时（{IO_DEADLINE:?}）"),
                    ));
                }
                thread::sleep(POLL_INTERVAL);
            }
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

// ───────────────────────────────────────────────────────────── CLI / 自检

/// `--self-test`：**真实 UDS 往返**（同进程起对端 + 客户端），覆盖
/// 「握手 `Accept`（`runtime_id` + 能力清单）」与「Unsupported 探针 ⇒ `UNSUPPORTED`（非致命）」。
#[cfg(unix)]
pub fn self_test() -> io::Result<()> {
    let mut server = LoopbackServer::start("self-test")?;
    let mut client = server.connect()?;
    client.send(&handshake_envelope(
        PROTOCOL_VERSION,
        &["tools", "streaming", "unknown-capability"],
        "loopback-self-test",
    ))?;
    let ack = client
        .next_frame()?
        .ok_or_else(|| io::Error::other("自检：对端未应答握手（连接被关闭）"))?;
    let (runtime_id, degraded, capabilities) = match &ack.body {
        Some(Body::HandshakeAck(ack)) => (
            ack.runtime_id.clone(),
            ack.degraded,
            ack.capabilities.join(","),
        ),
        other => {
            return Err(io::Error::other(format!(
                "自检：期望 handshake.ack，实际 = {other:?}"
            )));
        }
    };
    if degraded {
        return Err(io::Error::other("自检：版本完全匹配，不得降级"));
    }
    client.send(&unsupported_probe_envelope(42))?;
    let reply = client
        .next_frame()?
        .ok_or_else(|| io::Error::other("自检：对端未应答 Unsupported 探针"))?;
    let code = match &reply.body {
        Some(Body::Error(error)) => soxbot_protocol::resolve_error_code(error.code),
        other => {
            return Err(io::Error::other(format!(
                "自检：探针应回结构化 error，实际 = {other:?}"
            )));
        }
    };
    if code != v1::ErrorCode::Unsupported {
        return Err(io::Error::other(format!(
            "自检：探针应回 UNSUPPORTED，实际 = {code:?}"
        )));
    }
    let mut lines = String::new();
    let _ = writeln!(
        lines,
        "[self-test] 对端 socket = {}",
        server.path().display()
    );
    let _ = writeln!(
        lines,
        "[self-test] 握手 ⇒ handshake.ack{{runtime_id={runtime_id}, degraded=false, capabilities=[{capabilities}]}}"
    );
    let _ = writeln!(
        lines,
        "[self-test] Unsupported 探针（warning, tag=42）⇒ UNSUPPORTED（非致命，连接继续）"
    );
    let _ = writeln!(lines, "[self-test] LOOPBACK SELF-TEST passed=1 failed=0");
    print!("{lines}");
    drop(client);
    server.shutdown()?;
    Ok(())
}

/// CLI 入口（**可被测试直接调用** ⇒ 三个分支都在一致性套件里被执行，无"只在真实命令行下才走"的死路）。
///
/// * `--self-test`：[`self_test`]（同进程真实 UDS 往返）；
/// * `<socket-path>`：以该路径起真实对端（服务模式，`stop` 置起即收尾）；
/// * 缺参数：返回**可操作**的用法错误（**不**直接 `exit` ⇒ 可被测试覆盖）。
#[cfg(unix)]
pub fn run_cli(args: &[String], stop: &AtomicBool) -> io::Result<()> {
    match args.first().map(String::as_str) {
        Some("--self-test") => self_test(),
        Some(path) => {
            let listener = UnixListener::bind(path)?;
            serve_on(listener, stop)
        }
        None => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("用法: {BINARY_NAME} (<socket-path> | --self-test)"),
        )),
    }
}

#[cfg(all(unix, not(test)))]
fn main() {
    let stop = AtomicBool::new(false);
    if let Err(err) = run_cli(&env::args().skip(1).collect::<Vec<String>>(), &stop) {
        eprintln!("{BINARY_NAME}: {err}");
        std::process::exit(1);
    }
}


/// #223 M3（Windows port）：本 example 的 Unix 分支在 Windows 上不编译（`UnixListener`
/// 不存在）⇒ 留一个明确的 stub，而不是让「cargo build --examples」失败。
#[cfg(all(not(unix), not(test)))]
fn main() {
    eprintln!("{BINARY_NAME}: loopback-server is Unix-only (Unix domain socket)");
    std::process::exit(2);
}

// ───────────────────────────────────────────────────────────── 自检（`cargo test --examples`）

#[cfg(all(test, unix))]
mod self_checks {
    use super::*;

    /// 最小对端**自身**的冒烟用例（`cargo test -p soxbot-protocol --examples` 会跑它）：
    /// 覆盖 CLI 的三个分支 —— ① `--self-test` 同进程往返；② `<socket-path>` 服务模式
    /// （后台线程起对端 + 本进程作为客户端真实往返）；③ 缺参数 ⇒ 可操作用法错误。
    #[test]
    fn loopback_server_cli_branches_are_green() {
        let idle = AtomicBool::new(false);

        // ① 自检模式（含 Unsupported 探针 ⇒ UNSUPPORTED）
        self_test().expect("--self-test 必须在真实 UDS 往返上通过");

        // ② 服务模式：以路径起对端（独立线程），客户端在**同一进程**真实往返
        let socket = SocketPath::new("cli").expect("临时 socket 路径");
        let stop = Arc::new(AtomicBool::new(false));
        let serving = thread::spawn({
            let stop = Arc::clone(&stop);
            let path = socket.path().display().to_string();
            move || run_cli(&[path], &stop)
        });
        let mut client = PeerClient::connect(socket.path(), CONNECT_DEADLINE).expect("连接对端");
        client
            .send(&handshake_envelope(
                PROTOCOL_VERSION,
                &["tools"],
                "cli-branch",
            ))
            .expect("发送握手");
        let ack = client
            .next_frame()
            .expect("读应答")
            .expect("对端必须应答（不得关连接）");
        match &ack.body {
            Some(Body::HandshakeAck(ack)) => assert_eq!(ack.runtime_id, RUNTIME_ID),
            other => panic!("服务模式应回 handshake.ack，实际 = {other:?}"),
        }
        drop(client);
        stop.store(true, Ordering::Relaxed);
        serving
            .join()
            .expect("对端线程 panic")
            .expect("服务模式应正常收尾");

        // ③ 缺参数 ⇒ 可操作的用法错误
        let err = run_cli(&[], &idle).expect_err("缺参数必须返回用法错误");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(
            err.to_string().contains("<socket-path>"),
            "用法信息必须可操作：{err}"
        );
    }
}
