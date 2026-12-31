//! **C-3**：**未知字段** ⇒ **不报错**、字段**被忽略**（不保留），且**已知字段全部正确**、**连接不断**。
//!
//! * 对应 AC：**AC-5**（未知**字段**：不报错 + 已知字段正确 + 连接不断；语义 =「被忽略」，**不保留**）/
//!   Epic §4.2 的 C-3；
//! * 对应 TC：**TC-T1-11**（机械断言 `UNKNOWN_SURVIVED = false`：解码 → 再编码后**字节回到已知字段长度**）
//!   / **TC-T1-16**（整套同跑）；
//! * 口径出处：Issue §4.3 兼容性（prost 0.14.4 **丢弃**未知字段，实测 `UNKNOWN_SURVIVED=false`）。

use prost::Message;
use soxbot_protocol::frame::FrameDecoder;
use soxbot_protocol::negotiate::{ClientRoute, route_client_message};
use soxbot_protocol::v1;
use soxbot_protocol::v1::envelope::Body;

use crate::harness::{check, check_eq};
use crate::loopback;

/// 给 payload 加长度前缀（构成合法一帧）。
fn framed(payload: &[u8]) -> Result<Vec<u8>, String> {
    let length =
        u32::try_from(payload.len()).map_err(|err| format!("C-3：payload 过长（{err}）"))?;
    let mut bytes = Vec::with_capacity(4 + payload.len());
    bytes.extend_from_slice(&length.to_be_bytes());
    bytes.extend_from_slice(payload);
    Ok(bytes)
}

/// 用例体（**不 panic**：失败以 `Err` 返回 ⇒ 汇总器可统计失败数、`#[test]` 包装器据此失败）。
pub fn run() -> Result<(), String> {
    // ── ① 帧层：已知字段正确 + 未知字段被**丢弃**（不报错）────────────────────────
    let known = v1::Envelope {
        seq: 11,
        body: Some(Body::SessionGet(v1::SessionGet {
            session_id: "s-1".to_string(),
        })),
    };
    let known_payload = known.encode_to_vec();

    // 两个未知字段样本（**都必须是 IDL 未定义**的字段号）：
    //  * TC-T1-11 口径：`tag = 2`（wire type 0）⇒ `0x10` + varint `42` = `0x2A`；
    //  * "未来字段"口径：`tag = 70`（位于 `reserved 60 to 99` **之内**——分配图原文
    //    「永不复用」⇒ 任何版本都不会定义它；wire 层按未知字段跳过）⇒
    //    `(70 << 3) | 0 = 560` 的 varint = `0xB0 0x04` + varint `42`。
    //  ★ 历史教训（M3 slice 2 实测）：旧样本曾用 `tag = 100`（当时在分配图之外），
    //    该编号后被 `RunAsk` 真实分配（wire type 2）⇒ varint 注入即 DECODE_ERROR、
    //    用例假红——「未定义」样本必须落在**reserved 区间**才有「永不复用」保证。
    //  反例（**不是**未知字段，故不用）：字段 16 = `run_cancel`（消息类型，wire type 2）
    //  ⇒ 按 varint 编写会成 `DECODE_ERROR`（实测）——这说明本用例的断言确实在校验真实边界。
    let cases: [(&str, &[u8]); 2] = [
        ("tag=2 varint 42", &[0x10, 0x2A]),
        ("tag=70 varint 42", &[0xB0, 0x04, 0x2A]),
    ];
    for (tag, unknown) in cases {
        let mut payload = known_payload.clone();
        payload.extend_from_slice(unknown);
        let bytes = framed(&payload)?;

        let mut decoder = FrameDecoder::new();
        let outcomes = decoder.feed(&bytes);
        check_eq(
            &outcomes.len(),
            &1usize,
            &format!("C-3（{tag}）：一帧恰一条结果"),
        )?;
        let decoded = match &outcomes[0] {
            Ok(envelope) => envelope,
            Err(err) => {
                return Err(format!(
                    "C-3（{tag}）：未知字段**不得**导致解码错误（实际 {err:?}）"
                ));
            }
        };
        check_eq(
            decoded,
            &known,
            &format!("C-3（{tag}）：已知字段（`seq` + `session_id`）必须全部正确、未知字段被忽略"),
        )?;
        check(
            decoder.finish().is_ok(),
            format!("C-3（{tag}）：未知字段不破坏帧边界（收口应为 Ok）"),
        )?;
        check(
            decoder.is_idle(),
            format!("C-3（{tag}）：解完后解码器应空闲"),
        )?;

        // **UNKNOWN_SURVIVED = false**：再编码后**字节回到已知字段长度**（未知字段不保留、不转发）
        let reencoded = decoded.encode_to_vec();
        check_eq(
            &reencoded,
            &known_payload,
            &format!("C-3（{tag}）：未知字段**被丢弃**（不保留）⇒ 再编码字节 = 已知字段字节"),
        )?;
        check_eq(
            &route_client_message(decoded),
            &ClientRoute::Accepted,
            &format!("C-3（{tag}）：已知字段正确 ⇒ 路由结论不受未知字段影响"),
        )?;

        // ── ② socket 层：未知字段帧 + 其后一条已知消息 ⇒ **连接不断**（C-3 的"连接不断"判据）──
        let mut server = loopback::LoopbackServer::start("c3")
            .map_err(|err| format!("C-3（{tag}）：启动最小对端失败：{err}"))?;
        let mut client = server
            .connect()
            .map_err(|err| format!("C-3（{tag}）：连接最小对端失败：{err}"))?;
        client
            .send_bytes(&bytes)
            .map_err(|err| format!("C-3（{tag}）：发送未知字段帧失败：{err}"))?;
        client
            .send(&loopback::unsupported_probe_envelope(3))
            .map_err(|err| format!("C-3（{tag}）：发送后继消息失败：{err}"))?;
        let reply = client
            .next_frame()
            .map_err(|err| format!("C-3（{tag}）：读后继应答失败：{err}"))?
            .ok_or_else(|| {
                format!("C-3（{tag}）：未知字段**不得**导致断连（后继消息必须仍被处理）")
            })?;
        let code = match &reply.body {
            Some(Body::Error(error)) => soxbot_protocol::resolve_error_code(error.code),
            other => {
                return Err(format!(
                    "C-3（{tag}）：后继消息应得结构化应答，实际 = {other:?}"
                ));
            }
        };
        check_eq(
            &code,
            &v1::ErrorCode::Unsupported,
            &format!("C-3（{tag}）：连接未断 ⇒ 后继 Unsupported 探针仍被处理（回 UNSUPPORTED）"),
        )?;
        drop(client);
        server
            .shutdown()
            .map_err(|err| format!("C-3（{tag}）：对端线程异常：{err}"))?;
    }
    Ok(())
}

/// **TC-T1-11（AC-5 · C-3）**：未知字段不报错、已知字段正确、**被丢弃**（`UNKNOWN_SURVIVED=false`）、连接不断。
#[test]
fn tc_t1_11_c3_unknown_field_is_ignored_over_uds() {
    if let Err(err) = run() {
        crate::harness::line(&format!("[conformance] C-3 FAIL：{err}"));
        panic!("C-3 失败：{err}");
    }
    crate::harness::line("[conformance] C-3 PASS");
}
