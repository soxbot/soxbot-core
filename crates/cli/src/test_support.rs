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

/// `EMFILE` / `ENFILE` 的可重试判定 —— **委托给生产代码的单一真源**
/// （`crates/core/src/io_transient.rs`，ADR-086）。测试副本不再各自抄 errno 字面量。
pub(crate) use soxbot_core::io_transient::is_transient_fd_exhaustion;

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
    /// **ADR-086 起**：`is_transient_fd_exhaustion` 的判据收归单一真源
    /// （`crates/core/src/io_transient.rs`）；三个 crate 的 `test_support.rs` 与两份
    /// 集成测试均改为 `use` 它，不再各自抄 errno 字面量。仅剩 protocol 的 conformance
    /// 对端示例（`protocol/examples/loopback-server.rs`，叶节点 crate 只依赖
    /// `soxbot-protocol` + `std`）**不得不**留一份内联副本。
    ///
    /// 所以本断言钉三件事：
    /// ① 生产真源仍是 EMFILE(24)/ENFILE(23) 判据；
    /// ② 留副本的那一处与生产真源**逐字相同**；
    /// ③ 其余五份**不得**再出现内联判据（防有人改回「各抄一份」）。
    ///
    /// 判据形态取 `raw_os_error(), Some(24)`（实现语句）而非裸 `Some(24) | Some(23)`
    /// ——后者会被本断言自身的注释命中（首版实测踩到）。
    ///
    /// 非恒真（已实测）：改 `io_transient.rs` 的 errno 集合、或改 `loopback-server.rs`
    /// 的实现、或把任一份 `use` 改回内联 `matches!` ⇒ 本断言红。
    #[test]
    fn single_source_errno_set_and_attempt_cap() {
        // 判据字符串拼接构造，避免本断言自身的源码命中下方 `!src.contains(...)`
        // （首版实测：`include_str!("test_support.rs")` 把本测试的判据字面量算进来）。
        let criterion = concat!("raw_os_error(), ", "Some(24) | Some(23)");
        let prod = include_str!("../../core/src/io_transient.rs");
        assert!(
            prod.contains(criterion),
            "生产真源 crates/core/src/io_transient.rs 的 errno 集合必须仍是 EMFILE(24)/ENFILE(23)"
        );
        let loopback = include_str!("../../protocol/examples/loopback-server.rs");
        assert!(
            loopback.contains(criterion),
            "protocol 对端示例的内联副本必须与生产真源逐字相同"
        );
        for (name, src) in [
            ("core", include_str!("../../core/src/test_support.rs")),
            ("runtime", include_str!("../../runtime/src/test_support.rs")),
            ("cli", include_str!("test_support.rs")),
            ("rpc_mode_e2e", include_str!("../tests/rpc_mode_e2e.rs")),
            ("cli_entry", include_str!("../tests/cli_entry.rs")),
        ] {
            assert!(
                src.contains("is_transient_fd_exhaustion") && !src.contains(criterion),
                "{name} 必须 `use` 生产真源，不得再内联 errno 判据"
            );
        }
        // 重试上限仍未合并成同一条路径（四份 `accept_with_retry` 各自实现，
        // 由各自单测钉行为）⇒ 字面量必须仍一致。
        for (name, src) in [
            ("core", include_str!("../../core/src/test_support.rs")),
            ("runtime", include_str!("../../runtime/src/test_support.rs")),
            ("cli", include_str!("test_support.rs")),
            ("rpc_mode_e2e", include_str!("../tests/rpc_mode_e2e.rs")),
        ] {
            assert!(
                src.contains("const MAX_ATTEMPTS: u32 = 12;"),
                "{name} 的重试上限必须仍是 12（有界，约 1s）"
            );
        }
    }
}
