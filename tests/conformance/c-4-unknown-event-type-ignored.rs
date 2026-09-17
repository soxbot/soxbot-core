//! **C-4**：**未知事件类型** ⇒ 客户端**忽略并继续**，**连接不断**，其后**已知事件仍被处理**。
//!
//! * 对应 AC：**AC-5**（未知**事件类型**：客户端忽略该事件、连接不断，其后已知事件仍被处理）/
//!   Epic §4.2 的 C-4；亦对应 §4.2.5 预留 ③（未知事件类型语义）；
//! * 对应 TC：**TC-T1-12** / **TC-T1-16**（整套同跑）；
//! * 构造口径：未知 `oneof` 成员 = 字段号 99（`(99 << 3) | 0 = 792` ⇒ varint `0x98 0x06`），
//!   **payload** 与 `crates/protocol/src/lib.rs::tc_t1_15_reserved_idl_contract` 的预留 ③ 逐字节一致
//!   —— 解码后 `body` 为 `None`（**不留 unknown 陷阱**）、已知字段 `seq` 保留；
//!   成帧时另加 4 字节长度前缀（`length = 5`），否则会被当成另一个东西（本用例早期版本正是在
//!   此处漏加前缀、被用例自己检出 ⇒ 保留说明以留痕）。

use soxbot_protocol::frame::{self, FrameDecoder};
use soxbot_protocol::negotiate::{ClientRoute, route_client_message};
use soxbot_protocol::v1;
use soxbot_protocol::v1::envelope::Body;

use crate::harness::{check, check_eq};
use crate::loopback;

/// 未知 `oneof` 成员的 payload 字节：`seq = 7` + 未知成员（字段号 99，varint 1）⇒ 合法 protobuf、`body = None`。
const UNKNOWN_EVENT_PAYLOAD: [u8; 5] = [0x08, 0x07, 0x98, 0x06, 0x01];

/// 未知事件类型的**成帧**字节 = 长度前缀（`length = 5`）+ [`UNKNOWN_EVENT_PAYLOAD`]。
fn unknown_event_frame() -> Vec<u8> {
    let mut bytes = vec![0x00, 0x00, 0x00, UNKNOWN_EVENT_PAYLOAD.len() as u8];
    bytes.extend_from_slice(&UNKNOWN_EVENT_PAYLOAD);
    bytes
}

/// 用例体（**不 panic**：失败以 `Err` 返回 ⇒ 汇总器可统计失败数、`#[test]` 包装器据此失败）。
pub fn run() -> Result<(), String> {
    // ── ① 客户端侧：未知事件类型**其后紧跟一条已知事件** ⇒ 忽略并继续、已知事件仍被处理 ──────
    let known_event = v1::Envelope {
        seq: 8,
        body: Some(Body::RunStateChanged(v1::RunStateChanged {
            run_id: "run-1".to_string(),
            status: v1::RunStatus::Running as i32,
            detail: String::new(),
        })),
    };
    let mut stream = unknown_event_frame();
    stream.extend_from_slice(&frame::encode(&known_event));

    let mut decoder = FrameDecoder::new();
    let outcomes = decoder.feed(&stream);
    check_eq(
        &outcomes.len(),
        &2usize,
        "C-4：未知事件被忽略但**不得丢帧**（该帧 + 其后已知事件 = 恰 2 条结果）",
    )?;
    let unknown = match &outcomes[0] {
        Ok(envelope) => envelope,
        Err(err) => {
            return Err(format!(
                "C-4：未知事件类型**不得**报错（应被忽略并继续，实际 {err:?}）"
            ));
        }
    };
    check(
        unknown.body.is_none(),
        format!(
            "C-4：未知成员 ⇒ body 未设置（不落任何已定义分支），实际 = {:?}",
            unknown.body
        ),
    )?;
    check_eq(
        &unknown.seq,
        &7u64,
        "C-4：未知事件帧的**已知字段** `seq` 必须保留（客户端据此忽略后可继续）",
    )?;
    check_eq(
        &route_client_message(unknown),
        &ClientRoute::Ignored,
        "C-4：`body` 未设置 ⇒ 路由结论 = **忽略并继续**（不报错、不断连）",
    )?;
    let following = match &outcomes[1] {
        Ok(envelope) => envelope,
        Err(err) => {
            return Err(format!(
                "C-4：未知事件之后**不能**影响其后帧（字节流不得错位，实际 {err:?}）"
            ));
        }
    };
    check_eq(
        following,
        &known_event,
        "C-4：其后**已知事件仍被处理**（内容与顺序均正确）",
    )?;
    check(
        decoder.finish().is_ok() && decoder.is_idle(),
        "C-4：未知事件不破坏帧边界（收口 Ok 且空闲）",
    )?;

    // ── ② socket 层：未知事件帧 + 其后一条已知消息 ⇒ 连接不断、后继被处理 ─────────────────
    let mut server = loopback::LoopbackServer::start("c4")
        .map_err(|err| format!("C-4：启动最小对端失败：{err}"))?;
    let mut client = server
        .connect()
        .map_err(|err| format!("C-4：连接最小对端失败：{err}"))?;
    // 未知事件类型帧（对端必须忽略、**不得**报错、**不得**断连）
    client
        .send_bytes(&unknown_event_frame())
        .map_err(|err| format!("C-4：发送未知事件帧失败：{err}"))?;
    client
        .send(&loopback::events_resume_envelope(42))
        .map_err(|err| format!("C-4：发送后继消息失败：{err}"))?;
    let reply = client
        .next_frame()
        .map_err(|err| format!("C-4：读后继应答失败：{err}"))?
        .ok_or_else(|| "C-4：未知事件**不得**导致断连（后继消息必须仍被处理）".to_string())?;
    let error = match &reply.body {
        Some(Body::Error(error)) => error,
        other => return Err(format!("C-4：后继消息应得结构化应答，实际 = {other:?}")),
    };
    check_eq(
        &soxbot_protocol::resolve_error_code(error.code),
        &v1::ErrorCode::Unsupported,
        "C-4：连接未断 ⇒ 后继 `events.resume` 仍被处理（非致命 UNSUPPORTED）",
    )?;
    check(
        error.detail.contains("42"),
        format!(
            "C-4：后继消息的应答必须对应**它自己**（`since_seq = 42`），实际 detail = {:?}",
            error.detail
        ),
    )?;

    drop(client);
    server
        .shutdown()
        .map_err(|err| format!("C-4：对端线程异常：{err}"))?;
    Ok(())
}

/// **TC-T1-12（AC-5 · C-4）**：未知事件类型被忽略、连接不断、其后已知事件仍被处理。
#[test]
fn tc_t1_12_c4_unknown_event_type_is_ignored_over_uds() {
    if let Err(err) = run() {
        crate::harness::line(&format!("[conformance] C-4 FAIL：{err}"));
        panic!("C-4 失败：{err}");
    }
    crate::harness::line("[conformance] C-4 PASS");
}
