//! **conformance 测试目标**（目标名 **必须** 为 `conformance`）—— Issue #67 · TT-4 / AC-7 / TC-T1-16。
//!
//! # 布局（T13 #85 起：**目录式集成测试**）
//!
//! 原 `tests/conformance.rs` 平铺 target + 包外 `#[path]` 会被 rust-analyzer 判 E0583
//! （其 VFS/目标模型不收录 cargo 包之外的文件；rustc 实际可编译）。改为 cargo 原生
//! **目录式 target**（`tests/conformance/main.rs`），用例文件为同目录兄弟文件——
//! rustc 与 rust-analyzer 双兼容，语义不变。
//!
//! # 门禁对接（**不改 `gate.sh`**）
//!
//! * `scripts/gate.sh` 的 `probe_conformance()` 判据 = `crates/protocol/tests/conformance/c-<n>-*.rs` 六个文件；
//! * `scripts/gate.sh` 的 `run_conformance()` 判据 = `cargo test --workspace --test conformance`（**目标名**）；
//! * 两者都**已被本交付满足**（未改动 `gate.sh`）。
//!
//! # ★ 反"假绿"（本目标**真实 include 并执行**用例文件，不是"文件存在但从未跑"）
//!
//! | 本目标 include 的东西 | 路径（相对本文件） | 谁执行 |
//! |---|---|---|
//! | C-1 用例文件 | `c-1-version-match-handshake.rs`（同目录） | `c1::tc_t1_7_*` + 汇总 `c1::run()` |
//! | C-2 用例文件 | `c-2-version-mismatch-rejected.rs`（同目录） | `c2::tc_t1_8_*` + 汇总 `c2::run()` |
//! | C-3 用例文件 | `c-3-unknown-field-ignored.rs`（同目录） | `c3::tc_t1_11_*` + 汇总 `c3::run()` |
//! | C-4 用例文件 | `c-4-unknown-event-type-ignored.rs`（同目录） | `c4::tc_t1_12_*` + 汇总 `c4::run()` |
//! | C-5 用例文件 | `c-5-frame-fragmentation-sticky.rs`（同目录） | `c5::tc_t1_3_*` + 汇总 `c5::run()` |
//! | C-6 用例文件 | `c-6-oversize-frame-rejected.rs`（同目录） | `c6::tc_t1_5_*` + 汇总 `c6::run()` |
//! | 最小对端（example） | `../../examples/loopback-server.rs` | C-1~C-6 的 UDS 往返 + `loopback::self_checks` |
//!
//! 每一行都以 `#[path]` **真实引入编译单元**（文件名含连字符，必须显式 `#[path]`）：
//! 任一路径写错 ⇒ **编译失败**（不是静默跳过）；任一条例断言被改错 ⇒ **本目标失败**
//! （`cargo test` rc≠0）。
//!
//! # 汇总行（供 S6 / TT-5 机械判读）
//!
//! `CONFORMANCE SUMMARY passed=6 failed=0`
//!
//! 该行经 `std::io::stdout()` **直写**（见 [`harness::line`]）：`println!` 会被 libtest 的
//! 线程局部输出捕获吞掉（裸跑 `cargo test` 看不到），直写则**裸跑也可见**。
//!
//! # 最小对端为何以 `#[path]` 引入（而非另起一份实现）
//!
//! C-1~C-6 需要**真实 UDS 往返** ⇒ 需要一个对端进程内实例。把 example 作为模块引入 ⇒
//! **同一份对端实现**既是对端又是被测件（不复制、不漂移）；其 `main` 以 `#[cfg(not(test))]` 排除。

#![deny(clippy::wildcard_enum_match_arm)]

/// C-1：版本**匹配**握手 ⇒ 成功（`runtime_id` + 能力清单）。
#[cfg(unix)]
#[path = "c-1-version-match-handshake.rs"]
mod c1;

/// C-2：版本**不匹配** ⇒ 显式拒绝 + 可操作提示（含双方版本）+ 关连接。
#[cfg(unix)]
#[path = "c-2-version-mismatch-rejected.rs"]
mod c2;

/// TC-F11-1（T13 #85）：协议版本不匹配 ⇒ 显式拒绝——与 C-2 同语义，经 C-2 机测覆盖。
#[cfg(unix)]
#[test]
fn tc_f11_1_version_mismatch_rejected_via_c2() {
    c2::run().expect("C-2 语义（= TC-F11-1）应通过");
}

/// C-3：未知**字段** ⇒ 不报错、字段被忽略（不保留）、已知字段正确、连接不断。
#[cfg(unix)]
#[path = "c-3-unknown-field-ignored.rs"]
mod c3;

/// C-4：未知**事件类型** ⇒ 客户端忽略并继续，连接不断，其后已知事件仍被处理。
#[cfg(unix)]
#[path = "c-4-unknown-event-type-ignored.rs"]
mod c4;

/// C-5：**帧分片与粘包** ⇒ 长度前缀正确切分、消息完整。
#[cfg(unix)]
#[path = "c-5-frame-fragmentation-sticky.rs"]
mod c5;

/// C-6：**超大帧**（> 4 MiB）⇒ 拒绝并给出结构化错误。
#[cfg(unix)]
#[path = "c-6-oversize-frame-rejected.rs"]
mod c6;

/// 最小对端（`crates/protocol/examples/loopback-server.rs`）—— 同一份实现对端 / 被测件共用。
// #223 M3：conformance 套件整体基于 Unix domain socket（loopback 对端）⇒ 仅 Unix。
#[cfg(unix)]
#[path = "../../examples/loopback-server.rs"]
mod loopback;

/// 一致性套件的公共断言助手（**不 panic 的断言** ⇒ 汇总器可统计失败数）。
mod harness {
    use std::fmt::Debug;
    use std::io::Write;

    /// 条件断言：不成立 ⇒ `Err`（**不 panic**）。
    pub fn check(condition: bool, what: impl Into<String>) -> Result<(), String> {
        if condition { Ok(()) } else { Err(what.into()) }
    }

    /// 相等断言：不成立 ⇒ `Err`（含实际值 / 期望值的 `Debug` 形式）。
    pub fn check_eq<T: PartialEq + Debug>(
        actual: &T,
        expected: &T,
        what: &str,
    ) -> Result<(), String> {
        if actual == expected {
            Ok(())
        } else {
            Err(format!("{what}：实际 = {actual:?}，期望 = {expected:?}"))
        }
    }

    /// 直写 `stdout` 一行（**绕过 libtest 的线程局部输出捕获** ⇒ 裸跑 `cargo test` 也可见）。
    ///
    /// 行首 / 行尾各带一个换行 ⇒ 即使与测试框架的 `test … ok` 交错，本行仍**整行可解析**。
    pub fn line(text: &str) {
        let mut stdout = std::io::stdout();
        let _ = stdout.write_all(format!("\n{text}\n").as_bytes());
        let _ = stdout.flush();
    }
}

/// 一致性用例体签名（`Err` ⇒ 失败；**不 panic** ⇒ 汇总器可统计失败数）。
type ConformanceCase = fn() -> Result<(), String>;

/// **TC-T1-16（AC-7）**：C-1~C-6 **同跑**（六条用例体逐个执行）⇒ 输出可机械判读的汇总行；
/// 任一条失败 ⇒ 本用例失败（`cargo test` rc≠0），汇总行同时给出 `failed=N`（**不吞失败**）。
///
/// 六条用例**各自**也有 `#[test]`（名字见各用例文件的 `tc_t1_*` 函数）⇒ 单独失败也可见；
/// 本用例是**门禁入口**（`CONFORMANCE SUMMARY` 的产出点）。
#[cfg(unix)]
#[test]
fn tc_t1_16_conformance_summary() {
    let cases: [(&str, ConformanceCase); 6] = [
        ("C-1", c1::run),
        ("C-2", c2::run),
        ("C-3", c3::run),
        ("C-4", c4::run),
        ("C-5", c5::run),
        ("C-6", c6::run),
    ];
    let mut passed = 0usize;
    let mut failures: Vec<String> = Vec::new();
    for (name, case) in cases {
        match case() {
            Ok(()) => {
                passed += 1;
                harness::line(&format!("[conformance] {name} PASS"));
            }
            Err(err) => {
                harness::line(&format!("[conformance] {name} FAIL：{err}"));
                failures.push(format!("{name}: {err}"));
            }
        }
    }
    harness::line(&format!(
        "CONFORMANCE SUMMARY passed={passed} failed={}",
        failures.len()
    ));
    assert!(
        failures.is_empty(),
        "一致性用例失败（{} 条）：{failures:#?}",
        failures.len()
    );
    assert_eq!(passed, 6, "C-1~C-6 必须全部通过（passed = {passed}）");
}

/// **TC-T1-16 配套（AC-7）**：最小对端 CLI 的三个分支（`--self-test` / `<socket-path>` 服务模式 /
/// 缺参数的用法错误）—— 证明"最小对端"不是只被编译、而是被**真实执行**（真实 UDS 往返）。
#[cfg(unix)]
#[test]
fn tc_t1_16_minimal_peer_cli_branches_over_uds() {
    let idle = std::sync::atomic::AtomicBool::new(false);
    // ① 自检模式（含 `events.resume ⇒ UNSUPPORTED`）
    loopback::run_cli(&["--self-test".to_string()], &idle)
        .expect("--self-test 必须在真实 UDS 往返上通过");
    // ② 服务模式（路径分支）：独立线程起对端 ⇒ 本进程作为**客户端**往返
    let socket = loopback::SocketPath::new("cli").expect("临时 socket 路径");
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let serving = std::thread::spawn({
        let stop = std::sync::Arc::clone(&stop);
        let path = socket.path().display().to_string();
        move || loopback::run_cli(&[path], &stop)
    });
    let mut client = loopback::PeerClient::connect(socket.path(), loopback::CONNECT_DEADLINE)
        .expect("连接最小对端（有界重试）");
    client
        .send(&loopback::handshake_envelope(
            soxbot_protocol::negotiate::PROTOCOL_VERSION,
            &["tools"],
            "cli-branch",
        ))
        .expect("发送握手");
    let ack = client
        .next_frame()
        .expect("读握手应答")
        .expect("对端必须应答（不得关连接）");
    match ack.body {
        Some(soxbot_protocol::v1::envelope::Body::HandshakeAck(ack)) => {
            assert_eq!(ack.runtime_id, loopback::RUNTIME_ID);
            assert!(!ack.degraded);
        }
        other => panic!("服务模式应回 handshake.ack，实际 = {other:?}"),
    }
    drop(client);
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    serving
        .join()
        .expect("对端线程 panic")
        .expect("服务模式应正常收尾");
    // ③ 缺参数 ⇒ 可操作的用法错误
    let err = loopback::run_cli(&[], &idle).expect_err("缺参数必须返回用法错误");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
    assert!(
        err.to_string().contains("<socket-path>"),
        "用法信息必须可操作：{err}"
    );
}
