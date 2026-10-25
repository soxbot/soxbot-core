//! E1/E2：`runtime.lock` 的 **`flock` 独占锁**（T2 / Issue #74）。
//!
//! 判据（Epic #3 §4.3「边缘语义」）：
//! * **E1**：`flock` 独占锁（随进程退出自动释放）**+ socket 探测双保险**（socket 探测在 `lifecycle`）。
//! * **E2**：锁文件**残留**但 `flock` 可获取 ⇒ 视为 **stale**，**直接接管**并记录一条 warning。
//!
//! 实现约束：工作区 `unsafe_code = "forbid"` ⇒ 不得直接调 `libc::flock`，用 `rustix::fs::flock`。
//!
//! **语义细节（写死）**：`flock` 锁的是**打开的文件描述**，不是文件名 —— 因此持锁者必须**持有
//! 文件句柄直到退出**（本类型 Drop 前不释放）；而“锁文件是否为残留”用**创建时刻的既有性**判定：
//! 打开前文件已存在且本次成功取得锁 ⇒ 上一个持有者已死 ⇒ stale。

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

use rustix::fs::FlockOperation;

use crate::error::{IoOp, RuntimeError};

/// 锁的获取结果。
#[derive(Debug)]
pub enum LockOutcome {
    /// 取得独占锁，且锁文件是本次**新建**的（干净启动）。
    Acquired(ExclusiveLock),
    /// 取得独占锁，但锁文件是**残留**的 ⇒ **stale，直接接管**（E2，调用方须记 warning）。
    StaleTakenOver(ExclusiveLock),
    /// 锁被**其他存活进程**占用（E3/E4 的前提；由 `lifecycle` 继续区分 socket 可达与否）。
    Held,
}

impl LockOutcome {
    /// 是否取得了锁（`Acquired` / `StaleTakenOver`）。
    #[must_use]
    pub const fn acquired(&self) -> bool {
        !matches!(self, Self::Held)
    }

    /// 若为 stale 接管，给出锁路径（供调用方记 warning）。
    #[must_use]
    pub fn stale_path(&self) -> Option<&Path> {
        match self {
            Self::StaleTakenOver(l) => Some(l.path()),
            _ => None,
        }
    }
}

/// 独占锁句柄：**Drop 即释放**（`flock` 随文件描述关闭自动释放，进程退出亦然 —— E1）。
#[derive(Debug)]
pub struct ExclusiveLock {
    file: File,
    path: PathBuf,
}

impl ExclusiveLock {
    /// 锁文件路径。
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 显式释放（通常不需要：Drop 即释放；测试里用于验证“释放后可再取”）。
    pub fn release(self) -> Result<(), RuntimeError> {
        drop(self.file);
        Ok(())
    }
}

/// 尝试以**非阻塞**方式取得独占锁。
///
/// # Errors
/// 打开/创建锁文件失败 ⇒ [`RuntimeError::Io`]。
pub fn try_acquire(lock_path: &Path) -> Result<LockOutcome, RuntimeError> {
    if let Some(parent) = lock_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| RuntimeError::io(IoOp::CreateLockDir, parent, e))?;
    }
    // 先探测“打开前是否已存在”（E2 的 stale 判据），再用 O_CREAT 打开。
    let existed_before = lock_path.exists();
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)
        .map_err(|e| RuntimeError::io(IoOp::OpenLockFile, lock_path, e))?;

    match rustix::fs::flock(&file, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => {
            let lock = ExclusiveLock {
                file,
                path: lock_path.to_path_buf(),
            };
            if existed_before {
                // 锁文件残留 + 锁可获取 ⇒ 上一个持有者已死 ⇒ stale，直接接管（E2）。
                Ok(LockOutcome::StaleTakenOver(lock))
            } else {
                Ok(LockOutcome::Acquired(lock))
            }
        }
        // EWOULDBLOCK/EAGAIN：锁被其他存活进程持有（rustix 的 Errno 转成了 std::io::Error）。
        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => Ok(LockOutcome::Held),
        Err(err) => Err(RuntimeError::io(
            IoOp::AcquireFlock,
            lock_path,
            std::io::Error::other(err),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::Duration;

    /// #112-P4c 门禁修复：macOS 下 release（close fd）→ 立即重取偶现**瞬时 Held**
    /// （flock 经 close 的内核释放传播与重取竞争；llvm-cov 仪表化下实测 ~1/6）。
    /// 有界重试容忍瞬时态；持续 Held（真持有者未退）仍判失败——语义不弱化。
    fn acquire_until_not_held(path: &Path) -> LockOutcome {
        for _ in 0..10 {
            match try_acquire(path).expect("acquire") {
                LockOutcome::Held => std::thread::sleep(Duration::from_millis(10)),
                ok => return ok,
            }
        }
        panic!("重试 10 次后仍 Held——非瞬时态，判失败");
    }

    fn temp_lock() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("runtime.lock");
        (dir, path)
    }

    /// E1：干净启动（锁文件不存在）⇒ `Acquired`。
    #[test]
    fn clean_start_acquires_lock() {
        let (_d, path) = temp_lock();
        assert!(!path.exists(), "前置：锁文件不应存在");
        match try_acquire(&path).expect("应当成功") {
            LockOutcome::Acquired(l) => assert_eq!(l.path(), path),
            other => panic!("期望 Acquired，得到 {other:?}"),
        }
    }

    /// E1：`flock` 随进程/句柄退出自动释放 —— 释放后可再次取得。
    #[test]
    fn lock_is_released_after_drop() {
        let (_d, path) = temp_lock();
        {
            let l = try_acquire(&path).expect("第一次应成功");
            assert!(l.acquired());
            // 显式释放（等价 Drop）。
        }
        // 上面的锁还在作用域外……为确定性这里用子作用域：
        // #117 门禁修复：改用既有有界重试助手（macOS close→重取瞬时 Held 竞争，语义不弱化）。
        let second = acquire_until_not_held(&path);
        assert!(second.acquired());
        drop(second);
    }

    /// E1：同一进程内第二个句柄**不能**再次取得（独占）。
    #[test]
    fn second_acquire_within_process_is_held() {
        let (_d, path) = temp_lock();
        let _first = try_acquire(&path).expect("第一次应成功");
        match try_acquire(&path).expect("探测不报错") {
            LockOutcome::Held => {}
            other => panic!("期望 Held，得到 {other:?}"),
        }
    }

    /// E2：锁文件**残留**（无持有者）⇒ stale 接管 + 给出路径供记 warning。
    #[test]
    fn stale_lock_file_is_taken_over_with_warning_path() {
        let (_d, path) = temp_lock();
        fs::write(&path, b"leftover").expect("制造残留锁文件");
        assert!(path.exists(), "前置：锁文件已残留");
        match try_acquire(&path).expect("应当成功") {
            LockOutcome::StaleTakenOver(l) => assert_eq!(l.path(), path),
            other => panic!("期望 StaleTakenOver，得到 {other:?}"),
        }
    }

    /// E2 的反面：**有存活持有者**时，残留与否无关紧要 ⇒ Held（不接管）。
    #[test]
    fn held_lock_is_never_reported_as_stale() {
        let (_d, path) = temp_lock();
        let _guard = try_acquire(&path).expect("第一次应成功");
        assert!(matches!(try_acquire(&path), Ok(LockOutcome::Held)));
    }

    /// 嵌套目录自动创建（`~/.soxbot/` 可能不存在）。
    #[test]
    fn creates_parent_directories() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("a/b/runtime.lock");
        assert!(try_acquire(&path).expect("应当成功").acquired());
        assert!(path.exists());
    }

    /// #106-T7 补盖：三态——Held（占用中再取）/ StaleTakenOver（残留接管）/ release 幂等错误面。
    #[test]
    fn lock_three_states_and_release() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let path = dir.path().join("runtime.lock");
        // 1) 干净取得。
        let first = match try_acquire(&path).expect("首取") {
            LockOutcome::Acquired(lock) => lock,
            other => panic!("干净启动 ⇒ Acquired，实得 {other:?}"),
        };
        // 2) 持有中再取 ⇒ Held（不阻塞、fail-fast）。
        assert!(matches!(try_acquire(&path), Ok(LockOutcome::Held)));
        // 3) 释放后重取 ⇒ 取得。
        first.release().expect("释放");
        // release 只解 flock 不删文件 ⇒ 重取=残留接管（StaleTakenOver）——E2 设计语义，合法取得。
        let second = match acquire_until_not_held(&path) {
            LockOutcome::Acquired(lock) | LockOutcome::StaleTakenOver(lock) => lock,
            LockOutcome::Held => panic!("释放后不得 Held"),
        };
        second.release().expect("再释放");
        // 4) 残留锁文件（无存活进程语义的文件内容）⇒ StaleTakenOver 直接接管。
        std::fs::write(&path, b"999999\n").expect("写残留");
        match acquire_until_not_held(&path) {
            LockOutcome::StaleTakenOver(lock) => lock.release().ok(),
            LockOutcome::Acquired(lock) => lock.release().ok(),
            LockOutcome::Held => panic!("无存活进程不得 Held"),
        };
    }
}
