//! #223 M1/T1：**daemon 端点传输抽象**（连 / 听 / 探活 / 端点清理）。
//!
//! ## 为什么有这个模块
//!
//! 运行时的 daemon 端点此前是「五处各写一遍 `std::os::unix::net::UnixStream`」：
//! `intercom`（探活 / tell / rpc）、`lifecycle`（`probe_socket`）、`server`（`UnixListener::bind`
//! + `accept`）、`cli::attach`（客户端连接）、`cli::spawn_daemon`（就绪轮询）。
//! 这不只是重复：**它们是 Windows 移植（#223）要换掉的同一件事**。换五处 ⇒ 漏一处就
//! 在另一个平台上静默走错；换一处 ⇒ 一个实现。
//!
//! ## 边界（M1 / T1 的交付面）
//!
//! * **只换字节流来源与端点生命周期**，不改协议、不改帧、不改语义（Unix 行为逐字不变）。
//! * **协议面仍在 `soxbot_protocol`**：帧编解码、握手、envelope 与传输无关。
//! * **M2 已做（ADR-123）**：非 Unix 平台走**回环 TCP**（`127.0.0.1:0` 临时端口，
//!   端口号写入端点文件；`TRANSPORT_KIND = "loopback-tcp"`）。Windows 11 x64 上
//!   `runtime start` + `runtime status` 实测可达（ADR-123 AC-6）。
//!   （M1/T1 当时只做抽象、非 Unix 返回 `Unsupported`；那段历史已由 M2 取代。）
//!
//! ## 端点语义（`ENDPOINT_IS_FILE`）
//!
//! Unix 的 socket 是**文件**：bind 前要清残留、退出要 unlink（[`EndpointGuard`]）。
//! Windows 的命名管道不是文件 ⇒ 那两个动作在那边是空操作。用 [`ENDPOINT_IS_FILE`]
//! 把这条差异**显式表达**，而不是让调用方自己推断路径存不存在。

use std::io;
use std::path::{Path, PathBuf};

/// 当前平台的传输种类（诊断 / 日志用；`soxbot project` 之外的诊断面可打印）。
#[cfg(unix)]
pub const TRANSPORT_KIND: &str = "unix-socket";

/// 端点是不是**文件系统实体**（决定「清残留 / 退出 unlink」是否有意义）。
#[cfg(unix)]
pub const ENDPOINT_IS_FILE: bool = true;

/// 同步（阻塞）连接流：`intercom` / `lifecycle` / `cli` 三个同步客户端面用。
#[cfg(unix)]
pub type SyncStream = std::os::unix::net::UnixStream;

/// 异步连接流（服务端 `accept` 的产出）。
#[cfg(unix)]
pub type AsyncStream = tokio::net::UnixStream;

/// 异步监听器（服务端 `accept` 循环用）。
#[cfg(unix)]
pub type AsyncListener = tokio::net::UnixListener;

/// 同步连接端点（Unix：`UnixStream::connect`）。
///
/// # Errors
/// 端点不存在 / 无监听 / 权限不足 ⇒ 透传 `std::io::Error`（调用方按既有口径渲染）。
#[cfg(unix)]
pub fn connect(endpoint: &Path) -> io::Result<SyncStream> {
    SyncStream::connect(endpoint)
}

/// 异步绑定监听器（Unix：`tokio::net::UnixListener::bind`）。
///
/// # Errors
/// 路径不可写 / 已被占用 / 路径过长 ⇒ 透传 `std::io::Error`。
#[cfg(unix)]
pub async fn bind(endpoint: &Path) -> io::Result<AsyncListener> {
    AsyncListener::bind(endpoint)
}

/// 端点是否**存在**（Unix：socket 文件存在）。
///
/// 注意：**存在 ≠ 可用**（stale 文件也会存在）。要判「能不能连上」用 [`probe_alive`]。
#[cfg(unix)]
pub fn endpoint_present(endpoint: &Path) -> bool {
    endpoint.exists()
}

/// 端点清理守卫：**Drop 即 unlink 端点文件**（serve 的停机 / panic 臂共用）。
///
/// 只在 [`ENDPOINT_IS_FILE`] 为真时删；非文件端点（Windows 命名管道）是空操作。
///
/// # 为什么用 Drop 而不是显式 unlink
/// bind 成功后**每个提前返回路径**都要清理——panic 也要。Drop 是唯一能同时覆盖
/// 两条路径的机制（既有 `SocketFileGuard` 的口径，原样迁来）。
#[derive(Debug)]
pub struct EndpointGuard(PathBuf);

impl EndpointGuard {
    /// 挂守卫（bind 成功后立即调用）。
    #[must_use]
    pub fn new(endpoint: impl Into<PathBuf>) -> Self {
        Self(endpoint.into())
    }
}

impl Drop for EndpointGuard {
    fn drop(&mut self) {
        if ENDPOINT_IS_FILE {
            let _ = std::fs::remove_file(&self.0);
        }
    }
}

/// 探活：端点在且**真连得上**（Unix：`connect` 成功 ⇒ alive）。
///
/// 判据与既有 `probe_peer` / `probe_socket` 完全一致：`connect` 而非 `exists()`
/// —— 文件残留但无人监听（stale）必须判死。本地 socket 无监听 ⇒ `ECONNREFUSED`
/// 立即返回，不需额外超时。
#[must_use]
pub fn probe_alive(endpoint: &Path) -> bool {
    if !endpoint_present(endpoint) {
        return false;
    }
    connect(endpoint).is_ok()
}

// ── 非 Unix（#223 M2：回环 TCP + 端点端口文件）───────────────────────────────

/// 非 Unix 平台的传输：**回环 TCP**（`127.0.0.1:0` 临时端口），端口号写入端点文件。
///
/// ## 为什么是回环 TCP 而不是命名管道
///
/// 服务端 `accept` 循环与客户端要的都是「字节流 + `set_read_timeout`」——
/// `TcpStream` 两者天然具备，且 `tokio::net::TcpListener::accept` 的产出形状
/// （`(stream, addr)`）与 Unix 一致，调用方一行不用改。命名管道要另写客户端
/// 打开路径与超时语义，收益不抵复杂度。
///
/// ## 端点文件的角色
///
/// 端点路径（`<sessions_dir>/runtime.sock`）在 Windows 上**不再是 socket**，而是一个
/// **文本文件**，内容 = `127.0.0.1:<port>`。`ENDPOINT_IS_FILE` 仍为真 —— 端口文件
/// 同样是文件系统实体，因此「清残留 / 退出删除」的语义与 Unix 同形，
/// `lifecycle` / `EndpointGuard` 无需分平台。
#[cfg(not(unix))]
pub const TRANSPORT_KIND: &str = "loopback-tcp";

/// 非 Unix 平台的端点也是文件（端口记录文件）。
#[cfg(not(unix))]
pub const ENDPOINT_IS_FILE: bool = true;

/// 非 Unix 的同步流：回环 TCP 流（具备 `set_read_timeout`，与 `UnixStream` 同形）。
#[cfg(not(unix))]
pub type SyncStream = std::net::TcpStream;

/// 非 Unix 的异步流。
#[cfg(not(unix))]
pub type AsyncStream = tokio::net::TcpStream;

/// 非 Unix 的异步监听器。
#[cfg(not(unix))]
pub type AsyncListener = tokio::net::TcpListener;

/// 读端点文件（`127.0.0.1:<port>`）并解析出端口。
///
/// 文件缺失 ⇒ `NotFound`（与 Unix 上 `connect` 不存在的 socket 同一错误种类，
/// 调用方的错误渲染不变）；内容不可解析 ⇒ `InvalidData`。
#[cfg(not(unix))]
fn read_port_file(endpoint: &Path) -> io::Result<u16> {
    let text = std::fs::read_to_string(endpoint)?;
    text.trim()
        .rsplit_once(':')
        .and_then(|(_, port)| port.parse::<u16>().ok())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "soxbot: endpoint file {} is not a `127.0.0.1:<port>` record",
                    endpoint.display()
                ),
            )
        })
}

/// 同步连接端点（Windows：读端口文件 → `TcpStream::connect`）。
///
/// # Errors
/// 端点文件不存在 ⇒ `NotFound`；端口连不上 ⇒ 透传 `TcpStream::connect` 的错误。
#[cfg(not(unix))]
pub fn connect(endpoint: &Path) -> io::Result<SyncStream> {
    let port = read_port_file(endpoint)?;
    SyncStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
}

/// 异步绑定监听器（Windows：`TcpListener::bind(127.0.0.1:0)` → 端口写入端点文件）。
///
/// # Errors
/// 端点文件写不了 ⇒ 透传 `std::fs::write` 的错误。
#[cfg(not(unix))]
pub async fn bind(endpoint: &Path) -> io::Result<AsyncListener> {
    let listener = AsyncListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
    let port = listener.local_addr()?.port();
    std::fs::write(endpoint, format!("127.0.0.1:{port}\n"))?;
    Ok(listener)
}

/// 端点是否**存在**（Windows：端口文件在）。
#[cfg(not(unix))]
pub fn endpoint_present(endpoint: &Path) -> bool {
    endpoint.exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **AC-1（Unix 行为不变）**：本平台是 unix-socket，端点是文件。
    #[test]
    fn t1_unix_transport_kind_and_endpoint_is_file() {
        assert_eq!(TRANSPORT_KIND, "unix-socket");
        assert!(ENDPOINT_IS_FILE, "Unix socket 是文件系统实体");
    }

    /// 探活三态：不存在 ⇒ false；已 bind 无 accept ⇒ true；Guard drop 后 ⇒ false。
    #[test]
    fn t1_probe_alive_tracks_listener_lifecycle() {
        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("probe.sock");
        assert!(!endpoint_present(&sock), "bind 前不存在");
        assert!(!probe_alive(&sock), "不存在 ⇒ 不活");

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt");
        let listener = rt.block_on(bind(&sock)).expect("bind");
        assert!(endpoint_present(&sock));
        assert!(probe_alive(&sock), "已 bind ⇒ 可连 ⇒ 活");

        // Guard 只删文件（不关监听器）⇒ 文件没了 ⇒ 判定为不活。
        drop(EndpointGuard::new(&sock));
        assert!(!endpoint_present(&sock), "Guard drop 必须 unlink 端点");
        assert!(!probe_alive(&sock));
        drop(listener);
    }

    /// 探活不是「文件存在就算活」：stale 文件（无监听）必须判死。
    #[test]
    fn t1_stale_file_is_not_alive() {
        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("stale.sock");
        std::fs::write(&sock, b"").expect("写一个假 socket 文件");
        assert!(endpoint_present(&sock), "文件在");
        assert!(!probe_alive(&sock), "但没人监听 ⇒ 不活（判据是 connect）");
    }

    /// 连接不存在的端点 ⇒ 错误（不透传假成功）。
    #[test]
    fn t1_connect_absent_endpoint_is_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("nobody.sock");
        let err = connect(&sock).expect_err("不存在必须 Err");
        assert_eq!(
            err.kind(),
            io::ErrorKind::NotFound,
            "Unix：connect 不存在的 socket ⇒ NotFound"
        );
    }
}
