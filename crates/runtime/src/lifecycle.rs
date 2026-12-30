//! 生命周期状态机（T2 / Issue #74）。
//!
//! 判据（Epic #3 §4.3 状态机 + 边缘语义表）：
//!
//! ```text
//! stopped → starting        soxbot / runtime start
//! starting → running        锁获取成功 + socket 就绪
//! starting → attaching      锁被占用且 socket 可达（本进程转为客户端）
//! starting → stopped        锁被占用但 socket 未就绪（重试窗口 3s / 间隔 100ms 后报错）
//! running → draining        runtime stop / SIGTERM
//! draining → stopped        会话落盘 + 事件流关闭
//! running → broken          崩溃
//! broken → starting         下次启动（会话可恢复，Run 不自动续跑）
//! ```
//!
//! **E5（崩溃恢复，写死）**：`start` 时把上次未完成的 Run 标记 `interrupted`；
//! **Run 不自动续跑**（避免副作用重复执行）；会话本身可恢复（落盘实现属 T3）。

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::error::RuntimeError;
use crate::lock::{self, ExclusiveLock, LockOutcome};

/// E4 写死参数：socket 未就绪时的重试**窗口**。
pub const ATTACH_RETRY_WINDOW: Duration = Duration::from_secs(3);
/// E4 写死参数：重试**间隔**。
pub const ATTACH_RETRY_INTERVAL: Duration = Duration::from_millis(100);

/// 生命周期状态（Epic §4.3 状态机节点）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LifecycleState {
    /// 未运行。
    Stopped,
    /// 正在启动（锁 + socket）。
    Starting,
    /// 正在转为客户端（锁被占且 socket 可达）。
    Attaching,
    /// daemon 运行中（或客户端就绪）。
    Running,
    /// 正在排空（SIGTERM / stop：先落盘再关事件流）。
    Draining,
    /// 崩溃。
    Broken,
}

impl LifecycleState {
    /// 便于日志/`runtime status` 输出的名字。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Starting => "starting",
            Self::Attaching => "attaching",
            Self::Running => "running",
            Self::Draining => "draining",
            Self::Broken => "broken",
        }
    }
}

impl fmt::Display for LifecycleState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// socket 探测结果（E3/E4 的判据来源）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SocketProbe {
    /// socket 存在且可建立连接 ⇒ 对方 daemon 存活。
    Reachable,
    /// socket 文件不存在。
    Absent,
    /// socket 文件存在但**无法建立连接**（对方正在 starting，或已死未清理）。
    NotReady,
}

/// 启动结果（`starting` 的三种去向）。
#[derive(Debug)]
pub enum StartOutcome {
    /// 取得锁并成为 daemon（E1 干净启动 / E2 stale 接管）。
    BecameDaemon {
        /// 持有的锁（Drop 即释放）。
        lock: ExclusiveLock,
        /// 是否为 stale 接管（E2 ⇒ 调用方记 warning）。
        stale: bool,
        /// socket 路径。
        socket: PathBuf,
    },
    /// 锁被占**且** socket 可达 ⇒ **转为客户端**（E3）。
    Attach {
        /// socket 路径。
        socket: PathBuf,
    },
    /// 锁被占**但** socket 未就绪 ⇒ 重试窗口耗尽（E4）。
    NotReady {
        /// 错误（含等待时长与建议动作）。
        error: RuntimeError,
    },
}

impl StartOutcome {
    /// 是否成为 daemon。
    #[must_use]
    pub const fn became_daemon(&self) -> bool {
        matches!(self, Self::BecameDaemon { .. })
    }
}

/// 探测 socket 是否可达（E3/E4 判据）。
///
/// 用 **connect**（而非 `exists()`）：socket 文件残留但无人监听 ⇒ `NotReady`；
/// 这正是「对方仍在 `starting`」的形态（ADR-005 / Epic §4.3）。
#[must_use]
pub fn probe_socket(socket: &Path) -> SocketProbe {
    if !crate::transport::endpoint_present(socket) {
        return SocketProbe::Absent;
    }
    // **#223 M1/T1**：连接走 [`crate::transport`]（平台抽象的唯一出口）。
    match crate::transport::connect(socket) {
        Ok(stream) => drop(stream),
        // 对方在监听队列满/权限问题 ⇒ 仍视为不可达（保守：不接管）。
        Err(_) => return SocketProbe::NotReady,
    }
    SocketProbe::Reachable
}

/// `start` 语义（E1–E4）。
///
/// 步骤：
/// 1. `flock` 非阻塞独占（E1）；
/// 2. `Held` ⇒ 探测 socket：`Reachable` ⇒ **attach**（E3）；否则进入 E4 重试窗口；
/// 3. E4：每 [`ATTACH_RETRY_INTERVAL`] 重试「锁 + socket」组合，窗口耗尽 ⇒ 报错（**不接管**）；
/// 4. 取得锁 ⇒ 若 socket 文件残留（上次崩溃未清理）⇒ 先清理再由调用方 bind。
///
/// `probe` / `sleep` 注入便于测试（真实实现传 `probe_socket` / `std::thread::sleep`）。
///
/// # Errors
/// E4 窗口耗尽 ⇒ [`RuntimeError::LockHeldSocketNotReady`]；I/O ⇒ [`RuntimeError::Io`]。
pub fn start(
    lock_path: &Path,
    socket_path: &Path,
    probe: impl Fn(&Path) -> SocketProbe,
    sleep: impl Fn(Duration),
) -> Result<StartOutcome, RuntimeError> {
    let deadline = ATTACH_RETRY_WINDOW;
    let mut waited = Duration::ZERO;

    loop {
        match lock::try_acquire(lock_path)? {
            LockOutcome::Acquired(l) => {
                return Ok(finish_daemon_start(l, socket_path, false));
            }
            LockOutcome::StaleTakenOver(l) => {
                // E2：stale 接管 —— stale 标志随结果返回，**由调用方记 warning**。
                return Ok(finish_daemon_start(l, socket_path, true));
            }
            LockOutcome::Held => {}
        }

        match probe(socket_path) {
            // E3：锁被占且 socket 可达 ⇒ 本进程转为客户端。
            SocketProbe::Reachable => {
                return Ok(StartOutcome::Attach {
                    socket: socket_path.to_path_buf(),
                });
            }
            // E4：锁被占但 socket 未就绪（对方仍在 starting）⇒ 在窗口内重试。
            SocketProbe::NotReady | SocketProbe::Absent => {}
        }

        if waited + ATTACH_RETRY_INTERVAL > deadline {
            return Err(RuntimeError::LockHeldSocketNotReady {
                waited_ms: u64::try_from(waited.as_millis()).unwrap_or(u64::MAX),
                lock: lock_path.to_path_buf(),
                socket: socket_path.to_path_buf(),
            });
        }
        sleep(ATTACH_RETRY_INTERVAL);
        waited += ATTACH_RETRY_INTERVAL;
    }
}

/// 取得锁之后的 daemon 侧收尾：清理残留 socket 文件（E5：上次崩溃可能未清理）。
fn finish_daemon_start(lock: ExclusiveLock, socket_path: &Path, stale: bool) -> StartOutcome {
    // 残留 socket 文件会阻碍 bind（`AddrInUse`）⇒ 取得锁后由本进程清理是安全的：
    // 持有锁 ⇒ 没有其他 daemon 会 bind 这个 socket。
    if socket_path.exists() {
        // best-effort：删不掉会在 bind 时报错（不吞错，但也不在这里失败两次）。
        let _ = std::fs::remove_file(socket_path);
    }
    StartOutcome::BecameDaemon {
        lock,
        stale,
        socket: socket_path.to_path_buf(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_paths() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let lock = dir.path().join("runtime.lock");
        let sock = dir.path().join("runtime.sock");
        (dir, lock, sock)
    }

    /// E1：干净启动 ⇒ BecameDaemon。
    #[test]
    fn clean_start_becomes_daemon() {
        let (_d, lock, sock) = temp_paths();
        let out = start(&lock, &sock, |_| SocketProbe::Absent, |_| {}).expect("应当成功");
        assert!(out.became_daemon());
        match out {
            StartOutcome::BecameDaemon { stale, socket, .. } => {
                assert!(!stale);
                assert_eq!(socket, sock);
            }
            _ => unreachable!(),
        }
    }

    /// E3：锁被占 + socket 可达 ⇒ attach（**不产生第二实例**）。
    #[test]
    fn held_and_reachable_becomes_attach() {
        let (_d, lock, sock) = temp_paths();
        let _guard = lock::try_acquire(&lock).expect("占用锁");
        let out = start(&lock, &sock, |_| SocketProbe::Reachable, |_| {}).expect("应当成功");
        match out {
            StartOutcome::Attach { socket } => assert_eq!(socket, sock),
            other => panic!("期望 Attach，得到 {other:?}"),
        }
    }

    /// E4：锁被占 + socket 始终未就绪 ⇒ 重试窗口耗尽后报错（不自杀式接管）。
    #[test]
    fn held_and_never_ready_times_out_with_actionable_error() {
        let (_d, lock, sock) = temp_paths();
        let _guard = lock::try_acquire(&lock).expect("占用锁");
        let sleeps = Arc::new(AtomicUsize::new(0));
        let s2 = Arc::clone(&sleeps);
        let err = start(
            &lock,
            &sock,
            |_| SocketProbe::NotReady,
            move |d| {
                assert_eq!(d, ATTACH_RETRY_INTERVAL, "间隔必须写死为 100ms");
                s2.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect_err("窗口耗尽必须报错");
        assert!(matches!(err, RuntimeError::LockHeldSocketNotReady { .. }));
        let msg = err.to_string();
        assert!(msg.contains("runtime status"), "{msg}");
        assert!(msg.contains("不接管"), "{msg}");
        // 窗口 3s / 间隔 100ms ⇒ 30 次重试。
        assert_eq!(sleeps.load(Ordering::SeqCst), 30);
    }

    /// E4 期间对方变为可达 ⇒ attach（重试不是死循环）。
    #[test]
    fn becomes_attach_once_socket_turns_reachable() {
        let (_d, lock, sock) = temp_paths();
        let _guard = lock::try_acquire(&lock).expect("占用锁");
        let hits = Arc::new(AtomicUsize::new(0));
        let h2 = Arc::clone(&hits);
        let out = start(
            &lock,
            &sock,
            move |_| {
                // 前 2 次未就绪，第 3 次可达（对方 starting 完成）。
                if h2.fetch_add(1, Ordering::SeqCst) < 2 {
                    SocketProbe::NotReady
                } else {
                    SocketProbe::Reachable
                }
            },
            |_| {},
        )
        .expect("应当成功");
        assert!(matches!(out, StartOutcome::Attach { .. }));
        assert_eq!(hits.load(Ordering::SeqCst), 3);
    }

    /// E2：stale 接管走 `BecameDaemon` 且 stale=true（调用方须记 warning）。
    #[test]
    fn stale_lock_taken_over_reports_stale() {
        let (_d, lock, sock) = temp_paths();
        std::fs::write(&lock, b"leftover").expect("制造残留锁文件");
        let out = start(&lock, &sock, |_| SocketProbe::Absent, |_| {}).expect("应当成功");
        match out {
            StartOutcome::BecameDaemon { stale, .. } => {
                assert!(stale, "stale 必须上报给调用方记 warning")
            }
            other => panic!("期望 BecameDaemon，得到 {other:?}"),
        }
    }

    /// E5：daemon 启动时清理残留 socket 文件（上次崩溃未清理 ⇒ 否则 bind 会 `AddrInUse`）。
    #[test]
    fn daemon_start_removes_stale_socket_file() {
        let (_d, lock, sock) = temp_paths();
        std::fs::write(&sock, b"stale socket").expect("制造残留 socket");
        let out = start(&lock, &sock, |_| SocketProbe::Absent, |_| {}).expect("应当成功");
        assert!(out.became_daemon());
        assert!(
            !sock.exists(),
            "残留 socket 必须被清理（否则 bind AddrInUse）"
        );
    }

    /// 状态名覆盖（`runtime status` 输出用）。
    #[test]
    fn state_names_are_stable() {
        assert_eq!(LifecycleState::Stopped.as_str(), "stopped");
        assert_eq!(LifecycleState::Starting.as_str(), "starting");
        assert_eq!(LifecycleState::Attaching.as_str(), "attaching");
        assert_eq!(LifecycleState::Running.as_str(), "running");
        assert_eq!(LifecycleState::Draining.as_str(), "draining");
        assert_eq!(LifecycleState::Broken.as_str(), "broken");
        assert_eq!(LifecycleState::Running.to_string(), "running");
    }

    /// 写死参数不被悄悄改动（E4：窗口 3s / 间隔 100ms）。
    #[test]
    fn retry_constants_are_pinned() {
        assert_eq!(ATTACH_RETRY_WINDOW, Duration::from_secs(3));
        assert_eq!(ATTACH_RETRY_INTERVAL, Duration::from_millis(100));
    }

    /// probe 的三态语义：socket 文件残留但无人监听 ⇒ NotReady（不得视为 Reachable）。
    #[test]
    fn probe_socket_absent_and_not_ready() {
        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("runtime.sock");
        assert_eq!(probe_socket(&sock), SocketProbe::Absent);
        std::fs::write(&sock, b"not a socket").expect("制造普通文件冒充 socket");
        assert_eq!(probe_socket(&sock), SocketProbe::NotReady);
    }
}
