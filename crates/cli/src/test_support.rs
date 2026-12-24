//! 测试专用支撑：`accept()` 瞬时资源错误的有限重试（`soxbot-cli` 侧副本）。
//!
//! **为什么需要**（ADR-081，实测取证见 ADR-080）：并发跑全量测试时 fd 峰值会贴近
//! 进程软上限；此时 `listener.accept()` 返回 `EMFILE`(24) 或 `ENFILE`(23)。
//! 夹具里常见的 `listener.accept().expect("accept")` 会**直接 panic**，线程结束、
//! `listener` 随之被丢弃 ⇒ 端口关闭 ⇒ 客户端重试拿到 `ECONNREFUSED`(61)。
//! 症状于是伪装成「网络请求失败」，把一次瞬时 fd 压力记成被测逻辑的错。
//!
//! **本函数只做一件事**：对 EMFILE/ENFILE 做有上限的指数退避重试，给其它测试线程
//! 释放 fd 的窗口；**其它错误一律放弃**（与旧行为一致），重试用尽也放弃（旧行为）。
//! 也就是说：它把「瞬时资源压力」与「真正的协议错」分开，而不是把错误吞掉。
//!
//! **边界（诚实）**：这不修复 fd 压力本身——入口侧提升上限由 `scripts/gate.sh`
//! 的 `GATE_FD_MIN` 负责（ADR-080）；本函数是夹具侧的第二道缓冲。
//!
//! **为何每个 crate 各有一份**：`#[cfg(test)]` 模块在跨包时不可见（`soxbot-runtime`
//! 的测试看不到 `soxbot-core` 的 `cfg(test)` 模块，反之亦然），因此无法共享一个函数。
//! 本仓既有先例：`crates/cli/tests/rpc_mode_e2e.rs` 的 `start_mock` 与
//! `provider/client.rs` 的 `Mock` 同构而各自自足。三份（core / runtime / cli）实现的
//! **行为**由各自模块内的同一组单测钉住（EMFILE/ENFILE 重试、非瞬时错误立即放弃、
//! 有界放弃），任一份走样都会在它自己的 crate 里转红。

use std::io;

/// `EMFILE` / `ENFILE` 的可重试判定（Linux 与 macOS 上这两个 errno 数值相同）。
pub(crate) fn is_transient_fd_exhaustion(err: &io::Error) -> bool {
    matches!(err.raw_os_error(), Some(24) | Some(23))
}

/// 调用 `accept`（由调用方给出闭包）并在瞬时 fd 耗尽时做有上限重试。
///
/// - 成功 ⇒ `Some(value)`
/// - 非瞬时错误（如 `EBADF`/`EINVAL`）⇒ `None`（立即放弃，不掩盖真实错误）
/// - 重试用尽 ⇒ `None`（总等待约 1s 后放弃，与旧行为一致）
pub(crate) fn accept_with_retry<T>(mut accept: impl FnMut() -> io::Result<T>) -> Option<T> {
    /// 重试次数上限（10ms 起翻倍，累计等待约 1s）。
    const MAX_ATTEMPTS: u32 = 12;
    let mut delay = std::time::Duration::from_millis(10);
    for attempt in 0..MAX_ATTEMPTS {
        match accept() {
            Ok(v) => return Some(v),
            Err(e) => {
                if !is_transient_fd_exhaustion(&e) {
                    return None;
                }
                if attempt + 1 < MAX_ATTEMPTS {
                    std::thread::sleep(delay);
                    delay = (delay * 2).min(std::time::Duration::from_millis(250));
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 瞬时错误后成功 ⇒ 必须重试拿到 Some（非恒真：不重试则此断言失败）。
    #[test]
    fn retries_through_emfile_and_succeeds() {
        let mut calls = 0u32;
        let got = accept_with_retry(|| {
            calls += 1;
            if calls < 3 {
                Err(io::Error::from_raw_os_error(24)) // EMFILE
            } else {
                Ok("conn")
            }
        });
        assert_eq!(got, Some("conn"), "EMFILE 后必须重试到成功");
        assert_eq!(calls, 3, "前两次 EMFILE 各重试一次后才成功");
    }

    /// `ENFILE`(23) 与 `EMFILE`(24) 同等对待。
    #[test]
    fn treats_enfile_same_as_emfile() {
        let mut calls = 0u32;
        let got = accept_with_retry(|| {
            calls += 1;
            if calls == 1 {
                Err(io::Error::from_raw_os_error(23)) // ENFILE
            } else {
                Ok(7)
            }
        });
        assert_eq!(got, Some(7));
    }

    /// 非瞬时错误（EBADF=9）⇒ 立即放弃且只调一次：不得把真错掩盖成慢重试。
    #[test]
    fn non_transient_error_fails_fast() {
        let mut calls = 0u32;
        let got: Option<u32> = accept_with_retry(|| {
            calls += 1;
            Err(io::Error::from_raw_os_error(9)) // EBADF
        });
        assert_eq!(got, None);
        assert_eq!(calls, 1, "非瞬时错误必须第一次就放弃");
    }

    /// 始终 EMFILE ⇒ 重试用尽返回 None（有上限，不无限等）。
    #[test]
    fn persistent_exhaustion_gives_up_after_bounded_retries() {
        let mut calls = 0u32;
        let got: Option<u32> = accept_with_retry(|| {
            calls += 1;
            Err(io::Error::from_raw_os_error(24))
        });
        assert_eq!(got, None);
        assert_eq!(calls, MAX_ATTEMPTS_CALLS, "重试次数必须等于上限（有界）");
    }

    /// 与函数内 `MAX_ATTEMPTS` 同步的可见常量（避免测试断言与实现漂移）。
    const MAX_ATTEMPTS_CALLS: u32 = 12;

    /// **同一事实多处计算 ⇒ 必须相等**（本仓纪律：`docs/agents/AGENTS.md` §7）。
    ///
    /// `accept_with_retry` / `is_transient_fd_exhaustion` 在六处各有一份：
    /// `#[cfg(test)]` 模块跨包不可见（core / runtime / cli 三个 crate 的
    /// `test_support.rs`），集成测试更看不到库的 `cfg(test)` 模块
    /// （`tests/rpc_mode_e2e.rs`、`tests/cli_entry.rs`），而 conformance 对端
    /// `protocol/examples/loopback-server.rs` 只依赖 `soxbot-protocol` + `std`。
    /// 每份自己的单测只能保证「本份内部自洽」——若某份把 errno 集合改歪，它自己的
    /// 单测**照样全绿**（因为它测的就是它自己），接缝处才会互相抬杠。
    /// 故此处直接把六份源码的判据字面量拉出来比。
    ///
    /// 其中四份带 `accept_with_retry`（有重试上限）；另两份只用到判据函数本身。
    ///
    /// 非恒真：把任一份的 `Some(24) | Some(23)` 改成别的、或把某份的
    /// `MAX_ATTEMPTS` 改成其它数字 ⇒ 本断言红（已实测）。
    #[test]
    fn all_copies_agree_on_errno_set_and_attempt_cap() {
        let core = include_str!("../../core/src/test_support.rs");
        let runtime = include_str!("../../runtime/src/test_support.rs");
        let cli = include_str!("test_support.rs");
        let e2e = include_str!("../tests/rpc_mode_e2e.rs");
        let cli_entry = include_str!("../tests/cli_entry.rs");
        let loopback = include_str!("../../protocol/examples/loopback-server.rs");
        for (name, src) in [
            ("core", core),
            ("runtime", runtime),
            ("cli", cli),
            ("rpc_mode_e2e", e2e),
            ("cli_entry", cli_entry),
            ("loopback_server", loopback),
        ] {
            assert!(
                src.contains("Some(24) | Some(23)"),
                "{name} 的 errno 集合必须仍是 EMFILE(24)/ENFILE(23)：{src:.200}"
            );
        }
        for (name, src) in [
            ("core", core),
            ("runtime", runtime),
            ("cli", cli),
            ("rpc_mode_e2e", e2e),
        ] {
            assert!(
                src.contains("const MAX_ATTEMPTS: u32 = 12;"),
                "{name} 的重试上限必须仍是 12（有界，约 1s）"
            );
        }
    }
}
