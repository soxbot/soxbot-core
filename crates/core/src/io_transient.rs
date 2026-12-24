//! 瞬时资源错误判据：`accept()` 的 `EMFILE`(24) / `ENFILE`(23)（ADR-086）。
//!
//! **为什么单独成模块**：同一个事实（「这个 `accept()` 错误是瞬时 fd 耗尽，不是真错」）
//! 曾有多处各自计算——生产代码 2 处（`runtime::server` 的 daemon accept 循环、
//! `core::provider::oauth::LoopbackServer::wait_for_callback`）与测试夹具若干份。
//! 各抄一份 errno 字面量 ⇒ 改一处漏一处。本模块是**唯一真源**：
//!
//! * `runtime` / `cli` 直接 `use soxbot_core::io_transient::is_transient_fd_exhaustion`；
//! * `protocol` 是叶节点 crate（无内部依赖）⇒ 其 conformance 对端示例仍留一份内联副本，
//!   由 `crates/cli/src/test_support.rs` 的相等断言机械钉住「字面量只允许出现两处」。
//!
//! **判据**：`raw_os_error()` ∈ {`EMFILE`=24, `ENFILE`=23}。两个 errno 在 Linux 与
//! macOS 上数值相同（本仓只在 Unix 上跑 daemon / 回环回调）。其它错误（`EBADF`、
//! `EINVAL`、`EADDRINUSE` …）一律**不是**瞬时——不得被重试掩盖。

use std::io;

/// 模块名（`core::lib::EXTRA_MODULES` 同款惯例）。
pub const NAME: &str = "io_transient";

/// `EMFILE` / `ENFILE` 的可重试判定（Linux 与 macOS 上这两个 errno 数值相同）。
///
/// `true` = 瞬时 fd 耗尽：调用方应退避重试或继续等待，**不得**当作致命错误上抛
/// 或终止监听循环（否则一次瞬时 fd 峰值会变成「服务消失」）。
#[must_use]
pub fn is_transient_fd_exhaustion(err: &io::Error) -> bool {
    matches!(err.raw_os_error(), Some(24) | Some(23))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `EMFILE`(24) 是瞬时 fd 耗尽（非恒真：把集合改空 ⇒ 本断言红）。
    #[test]
    fn emfile_is_transient() {
        assert!(is_transient_fd_exhaustion(&io::Error::from_raw_os_error(24)));
    }

    /// `ENFILE`(23) 与 `EMFILE` 同等对待（系统级 fd 表耗尽）。
    #[test]
    fn enfile_is_transient() {
        assert!(is_transient_fd_exhaustion(&io::Error::from_raw_os_error(23)));
    }

    /// 其它错误一律**不是**瞬时：不得被重试掩盖（`EBADF`=9 / `EINVAL`=22 /
    /// `ECONNREFUSED`=61，以及无 errno 的 `io::Error`）。
    #[test]
    fn other_errors_are_not_transient() {
        for code in [9, 22, 61] {
            assert!(
                !is_transient_fd_exhaustion(&io::Error::from_raw_os_error(code)),
                "errno {code} 不得被判为瞬时"
            );
        }
        assert!(!is_transient_fd_exhaustion(&io::Error::other("x")));
    }
}
