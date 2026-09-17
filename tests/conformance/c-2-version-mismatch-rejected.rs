//! **C-2**：版本**不匹配**（`major` 不等）⇒ **显式拒绝** + **可操作提示**（提示含**双方**版本串）。
//!
//! * 对应 AC：**AC-4**（§4.2.3 判定表行 1 = `Reject`；且 **Reject 后关连接**）/ Epic §4.2 的 C-2；
//! * 对应 TC：**TC-T1-8**（协议一致性侧：经**真实 UDS**）/ **TC-T1-16**（整套同跑）；
//! * 同一条用例内另核 §4.2.3 的「**畸形版本串与 Reject 同构**」（图 4-2 的第 4 支）：
//!   响应形态**唯一**（同一 `handshake.rejected`，仅 `code` 不同）、`client_version` **原样回显**。

use soxbot_protocol::frame::FrameError;
use soxbot_protocol::negotiate::PROTOCOL_VERSION;
use soxbot_protocol::v1;
use soxbot_protocol::v1::envelope::Body;

use crate::harness::{check, check_eq};
use crate::loopback;

/// 在一个**新连接**上发一次握手，返回（拒绝载荷, 对端是否在应答后关闭连接）。
fn reject(
    server: &loopback::LoopbackServer,
    client_version: &str,
    tag: &str,
) -> Result<(v1::HandshakeRejected, bool), String> {
    let mut client = server
        .connect()
        .map_err(|err| format!("C-2（{tag}）：连接最小对端失败：{err}"))?;
    client
        .send(&loopback::handshake_envelope(
            client_version,
            &["tools"],
            tag,
        ))
        .map_err(|err| format!("C-2（{tag}）：发送握手失败：{err}"))?;
    let reply = client
        .next_frame()
        .map_err(|err| format!("C-2（{tag}）：读拒绝应答失败：{err}"))?
        .ok_or_else(|| format!("C-2（{tag}）：对端未应答（C-2 要求**显式**拒绝，不得静默关闭）"))?;
    let rejected = match reply.body {
        Some(Body::HandshakeRejected(rejected)) => rejected,
        Some(other) => {
            return Err(format!(
                "C-2（{tag}）：期望 handshake.rejected，实际 = {other:?}"
            ));
        }
        None => return Err(format!("C-2（{tag}）：应答 body 未设置")),
    };
    // 致命 ⇒ 关连接：对端已关 ⇒ 客户端随后读到 EOF（`Ok(None)`）。
    let closed = client
        .next_frame()
        .map_err(|err| format!("C-2（{tag}）：探测连接关闭失败：{err}"))?
        .is_none();
    drop(client);
    Ok((rejected, closed))
}

/// 用例体（**不 panic**：失败以 `Err` 返回 ⇒ 汇总器可统计失败数、`#[test]` 包装器据此失败）。
pub fn run() -> Result<(), String> {
    let mut server = loopback::LoopbackServer::start("c2")
        .map_err(|err| format!("C-2：启动最小对端失败：{err}"))?;

    // ① 行 1：`major` 不等（客户端 9.9 vs 服务端 1.0）
    let (rejected, closed) = reject(&server, "9.9", "major-mismatch")?;
    check_eq(
        &soxbot_protocol::resolve_error_code(rejected.code),
        &v1::ErrorCode::ProtocolVersionMismatch,
        "C-2：码必须为 PROTOCOL_VERSION_MISMATCH",
    )?;
    check_eq(
        &rejected.client_version,
        &"9.9".to_string(),
        "C-2：客户端版本串原样回显",
    )?;
    check_eq(
        &rejected.server_version,
        &PROTOCOL_VERSION.to_string(),
        "C-2：服务端版本串",
    )?;
    check(!rejected.hint.is_empty(), "C-2：提示必须非空（**可操作**）")?;
    check(
        rejected.hint.contains(&rejected.client_version),
        format!(
            "C-2：提示必须含**客户端**版本串（实际 {:?}）",
            rejected.hint
        ),
    )?;
    check(
        rejected.hint.contains(&rejected.server_version),
        format!(
            "C-2：提示必须含**服务端**版本串（实际 {:?}）",
            rejected.hint
        ),
    )?;
    check(
        FrameError::ProtocolVersionMismatch.is_fatal(),
        "C-2：§4.2.2 ⇒ MISMATCH 为致命（必须关连接）",
    )?;
    check(closed, "C-2：Reject 之后对端**必须**关闭连接（应读到 EOF）")?;

    // ② `major` 不等且 `minor` 不等 ⇒ 同一形态（行 1 覆盖"任意 minor"）
    let (rejected, closed) = reject(&server, "0.0", "lower-major")?;
    check_eq(
        &soxbot_protocol::resolve_error_code(rejected.code),
        &v1::ErrorCode::ProtocolVersionMismatch,
        "C-2：更低 major 同为 MISMATCH（不是「降级」）",
    )?;
    check(closed, "C-2：更低 major 的 Reject 同样关连接")?;

    // ③ 畸形版本串：**与 Reject 同构**（形态唯一）、码 = PROTOCOL_VERSION_MALFORMED、原样回显
    let (malformed, closed) = reject(&server, "1.x", "malformed")?;
    check_eq(
        &soxbot_protocol::resolve_error_code(malformed.code),
        &v1::ErrorCode::ProtocolVersionMalformed,
        "C-2：畸形版本串 ⇒ PROTOCOL_VERSION_MALFORMED",
    )?;
    check_eq(
        &malformed.client_version,
        &"1.x".to_string(),
        "C-2：畸形串必须**原样回显**（便于定位）",
    )?;
    check_eq(
        &malformed.server_version,
        &PROTOCOL_VERSION.to_string(),
        "C-2：畸形支的 server_version 字段与行 1 同构",
    )?;
    check(
        malformed.hint.contains(&PROTOCOL_VERSION.to_string()),
        format!(
            "C-2：畸形支的提示亦须可操作（含服务端版本）：{:?}",
            malformed.hint
        ),
    )?;
    check(closed, "C-2：畸形支（致命）必须关闭连接")?;

    server
        .shutdown()
        .map_err(|err| format!("C-2：对端线程异常：{err}"))?;
    Ok(())
}

/// **TC-T1-8（AC-4 · C-2）**：`major` 不等经真实 UDS ⇒ `handshake.rejected` + 提示含双方版本 + 关连接。
#[test]
fn tc_t1_8_c2_version_mismatch_rejected_over_uds() {
    if let Err(err) = run() {
        crate::harness::line(&format!("[conformance] C-2 FAIL：{err}"));
        panic!("C-2 失败：{err}");
    }
    crate::harness::line("[conformance] C-2 PASS");
}
