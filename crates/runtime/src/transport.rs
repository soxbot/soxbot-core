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
//! * **M2 未做**：Windows 传输（命名管道 / 环回 TCP）**没有实现**——非 Unix 平台
//!   走 [`Unsupported`](std::io::ErrorKind::Unsupported)，不是「假装能用」。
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

// ── 非 Unix（M2 未做）──────────────────────────────────────────────────────

/// 非 Unix 平台的传输：**M2 未实现**。
///
/// 这里刻意只提供「明确失败」的实现，而不是留空或让编译失败：
/// * 调用方（同步客户端 / 服务端 / 探活）无需 `cfg`；
/// * 失败是**显式**的（`ErrorKind::Unsupported` + 说明指向 #223 M2），不静默；
/// * 依赖本 crate 的非 Unix 构建因此在本模块层面能编过（其余 crate 面另属 M4）。
#[cfg(not(unix))]
pub const TRANSPORT_KIND: &str = "unsupported";

/// 非 Unix 平台上端点不是文件系统实体。
#[cfg(not(unix))]
pub const ENDPOINT_IS_FILE: bool = false;

/// 非 Unix 的同步流占位（M2 换成命名管道 / 环回 TCP 的流）。
#[cfg(not(unix))]
pub type SyncStream = std::io::Cursor<Vec<u8>>;

/// 非 Unix 的异步流占位。
#[cfg(not(unix))]
pub type AsyncStream = tokio::io::DuplexStream;

/// 非 Unix 的异步监听器占位。
#[cfg(not(unix))]
pub type AsyncListener = tokio::io::DuplexStream;

#[cfg(not(unix))]
fn unsupported(op: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        format!(
            "soxbot: {op} on this platform is not implemented yet (#223 M2: Windows transport)"
        ),
    )
}

#[cfg(not(unix))]
pub fn connect(_endpoint: &Path) -> io::Result<SyncStream> {
    Err(unsupported("transport connect"))
}

#[cfg(not(unix))]
pub async fn bind(_endpoint: &Path) -> io::Result<AsyncListener> {
    Err(unsupported("transport bind"))
}

#[cfg(not(unix))]
pub fn endpoint_present(_endpoint: &Path) -> bool {
    false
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
