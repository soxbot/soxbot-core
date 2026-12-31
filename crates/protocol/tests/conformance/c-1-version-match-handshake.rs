//! **C-1**：版本**匹配**握手 ⇒ **成功**（返回 `runtime_id` + 能力清单）。
//!
//! * 对应 AC：**AC-4**（§4.2.3 判定表行 2 = `Accept`）/ Epic §4.2 的 C-1；
//! * 对应 TC：**TC-T1-7**（协议一致性侧：经**真实 UDS** 往返）/ **TC-T1-16**（整套同跑）；
//! * **真实执行**：本文件由 `crates/protocol/tests/conformance.rs` 以 `#[path]` 真实 include 并执行
//!   （不是"文件存在但从未跑"的假绿）。

use soxbot_protocol::negotiate::PROTOCOL_VERSION;
use soxbot_protocol::v1;
use soxbot_protocol::v1::envelope::Body;

use crate::harness::{check, check_eq};
use crate::loopback;

/// 用例体（**不 panic**：失败以 `Err` 返回 ⇒ 汇总器可统计失败数、`#[test]` 包装器据此失败）。
pub fn run() -> Result<(), String> {
    let mut server = loopback::LoopbackServer::start("c1")
        .map_err(|err| format!("C-1：启动最小对端失败：{err}"))?;
    let mut client = server
        .connect()
        .map_err(|err| format!("C-1：连接最小对端失败：{err}"))?;

    // 客户端声明：乱序 + 重复 + **客户端独有的未知能力**（不得导致拒绝，见 §4.2.3）。
    let handshake = loopback::handshake_envelope(
        PROTOCOL_VERSION,
        &["tools", "streaming", "tools", "unknown-capability"],
        "conformance-c1",
    );
    client
        .send(&handshake)
        .map_err(|err| format!("C-1：发送握手失败：{err}"))?;

    let reply = client
        .next_frame()
        .map_err(|err| format!("C-1：读握手应答失败：{err}"))?
        .ok_or_else(|| "C-1：对端未应答握手（连接被关闭）".to_string())?;
    let ack = match reply.body {
        Some(Body::HandshakeAck(ack)) => ack,
        Some(other) => return Err(format!("C-1：期望 handshake.ack，实际 = {other:?}")),
        None => return Err("C-1：应答 body 未设置".to_string()),
    };

    check(
        !ack.degraded,
        format!(
            "C-1：版本完全匹配 ⇒ degraded 必须为 false（实际 {}）",
            ack.degraded
        ),
    )?;
    check(
        ack.reason.is_empty(),
        format!(
            "C-1：degraded=false ⇒ reason 必须为空串（实际 {:?}）",
            ack.reason
        ),
    )?;
    check_eq(
        &ack.runtime_id,
        &loopback::RUNTIME_ID.to_string(),
        "C-1：必须返回对端 runtime_id",
    )?;
    check_eq(
        &ack.capabilities,
        &vec!["streaming".to_string(), "tools".to_string()],
        "C-1：能力清单 = 客户端声明 ∩ 服务端支持（排序去重）",
    )?;

    // `Accept` **非致命** ⇒ 连接仍可用：用**方向不符**的消息作活性探针（ADR-158：`events.resume`
    // 已是已定义请求、对端不应答，不再能当探针）。
    client
        .send(&loopback::unsupported_probe_envelope(7))
        .map_err(|err| format!("C-1：发送活性探针失败：{err}"))?;
    let probe = client
        .next_frame()
        .map_err(|err| format!("C-1：读活性探针应答失败：{err}"))?
        .ok_or_else(|| "C-1：Accept 之后连接不得被关闭（活性探针无应答）".to_string())?;
    let code = match &probe.body {
        Some(Body::Error(error)) => soxbot_protocol::resolve_error_code(error.code),
        other => return Err(format!("C-1：活性探针应得结构化 error，实际 = {other:?}")),
    };
    check_eq(
        &code,
        &v1::ErrorCode::Unsupported,
        "C-1：活性探针（方向不符的 warning）⇒ UNSUPPORTED（非致命 ⇒ 连接未断）",
    )?;

    drop(client);
    server
        .shutdown()
        .map_err(|err| format!("C-1：对端线程异常：{err}"))?;
    Ok(())
}

/// **TC-T1-7（AC-4 · C-1）**：版本匹配握手经真实 UDS ⇒ `handshake.ack`（`runtime_id` + 能力清单）。
#[test]
fn tc_t1_7_c1_version_match_handshake_over_uds() {
    if let Err(err) = run() {
        crate::harness::line(&format!("[conformance] C-1 FAIL：{err}"));
        panic!("C-1 失败：{err}");
    }
    crate::harness::line("[conformance] C-1 PASS");
}
