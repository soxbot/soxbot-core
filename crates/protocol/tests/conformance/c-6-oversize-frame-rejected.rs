//! **C-6**：**超大帧**（`length > MAX_FRAME_BYTES` = 4 MiB）⇒ **拒绝**并给出**结构化错误**。
//!
//! * 对应 AC：**AC-3**（`length > MAX` ⇒ `FRAME_TOO_LARGE`，且**读 payload 前即拒绝**）/
//!   Epic §4.2 的 C-6（帧上限 = 4 MiB **定值**）；
//! * 对应 TC：**TC-T1-5**（含**分配窗口 = 0** 的判据 ① 结构性 + 判据 ② 分配点自记 / 容量交叉核验）
//!   / **TC-T1-16**（整套同跑）；
//! * **结构化错误**两层都核：帧层 = `FrameError::FrameTooLarge`（↔ IDL `ErrorCode::FRAME_TOO_LARGE`）；
//!   线上 = 对端回一帧 `Envelope.error { code = FRAME_TOO_LARGE }` 后**关连接**（§4.2.2「致命」）。

use soxbot_protocol::frame::{self, FrameDecoder, FrameError, MAX_FRAME_BYTES};
use soxbot_protocol::v1;
use soxbot_protocol::v1::envelope::Body;

use crate::harness::{check, check_eq};
use crate::loopback;

/// 用例体（**不 panic**：失败以 `Err` 返回 ⇒ 汇总器可统计失败数、`#[test]` 包装器据此失败）。
pub fn run() -> Result<(), String> {
    // ── ① 帧层：只喂 **4 字节长度前缀**（length > MAX）⇒ 立即拒绝，且**未按不可信 length 分配** ───
    // 判据 ①（结构性）：只喂 4 字节就得 `FRAME_TOO_LARGE` ⇒ 校验先于 payload 收集。
    // 判据 ②（分配点自记 + 容量交叉核验）：窗口内 payload 分配 = 0 且缓冲容量 = 0。
    let oversize: [(u32, &str); 3] = [
        (MAX_FRAME_BYTES as u32 + 1, "MAX + 1（最小越界）"),
        ((MAX_FRAME_BYTES as u32) * 2, "2 × MAX"),
        (0xFFFF_FFFF, "u32 上界"),
    ];
    for (length, label) in oversize {
        let mut decoder = FrameDecoder::new();
        let baseline = decoder.payload_allocated_bytes();
        let outcomes = decoder.feed(&length.to_be_bytes());
        let allocated = decoder.payload_allocated_bytes() - baseline;

        check_eq(
            &outcomes.len(),
            &1usize,
            &format!("C-6（{label}）：恰一条结果"),
        )?;
        let err = match &outcomes[0] {
            Err(err) => *err,
            Ok(envelope) => {
                return Err(format!(
                    "C-6（{label}）：超限帧必须被拒绝，实际解出 {envelope:?}"
                ));
            }
        };
        check_eq(
            &err,
            &FrameError::FrameTooLarge,
            &format!("C-6（{label}）：错误码必须为 FRAME_TOO_LARGE"),
        )?;
        check_eq(
            &err.error_code(),
            &v1::ErrorCode::FrameTooLarge,
            &format!("C-6（{label}）：**结构化**错误码 = IDL `FRAME_TOO_LARGE`"),
        )?;
        check(
            err.is_fatal(),
            format!("C-6（{label}）：FRAME_TOO_LARGE 为致命（§4.2.2 ⇒ 必须关连接）"),
        )?;
        check_eq(
            &allocated,
            &0usize,
            &format!("C-6（{label}）：读 payload 前即拒绝 ⇒ 窗口内 payload 分配必须为 0"),
        )?;
        check_eq(
            &decoder.payload_capacity(),
            &0usize,
            &format!("C-6（{label}）：payload 缓冲容量必须仍为 0（未按不可信 length 分配）"),
        )?;
        check_eq(
            &decoder.finish(),
            &Err(FrameError::FrameTooLarge),
            &format!("C-6（{label}）：致命 ⇒ 终止后收口返回**同一**错误"),
        )?;
    }

    // ── ② **正对照（反空断言）**：`length` 恰为 MAX（4 MiB，**合法**）⇒ 必须**发生**分配 ──────────
    let mut decoder = FrameDecoder::new();
    let baseline = decoder.payload_allocated_bytes();
    let outcomes = decoder.feed(&(MAX_FRAME_BYTES as u32).to_be_bytes());
    let allocated = decoder.payload_allocated_bytes() - baseline;
    check(
        outcomes.is_empty(),
        "C-6：只喂长度前缀（合法 MAX）⇒ 尚不能产出帧",
    )?;
    check(
        allocated >= MAX_FRAME_BYTES,
        format!(
            "C-6 正对照：合法 MAX 帧必须按 length 申请 payload（实测 {allocated} 字节，须 ≥ {MAX_FRAME_BYTES}）\
             —— 该正对照排除「计数器恒 0」的假通过"
        ),
    )?;

    // ── ③ socket 层：只发 4 字节超限前缀 ⇒ 对端回**结构化错误**并**关连接** ─────────────────
    let mut server = loopback::LoopbackServer::start("c6")
        .map_err(|err| format!("C-6：启动最小对端失败：{err}"))?;
    let mut client = server
        .connect()
        .map_err(|err| format!("C-6：连接最小对端失败：{err}"))?;
    client
        .send_bytes(&(MAX_FRAME_BYTES as u32 + 1).to_be_bytes())
        .map_err(|err| format!("C-6：发送超限长度前缀失败：{err}"))?;
    let reply = client
        .next_frame()
        .map_err(|err| format!("C-6：读超限拒绝应答失败：{err}"))?
        .ok_or_else(|| "C-6：对端必须给出**结构化错误**（不得静默丢弃 / 直接断连）".to_string())?;
    let error = match &reply.body {
        Some(Body::Error(error)) => error,
        other => {
            return Err(format!(
                "C-6：超限拒绝应为 `Envelope.error`，实际 = {other:?}"
            ));
        }
    };
    check_eq(
        &soxbot_protocol::resolve_error_code(error.code),
        &v1::ErrorCode::FrameTooLarge,
        "C-6：线上结构化错误码 = FRAME_TOO_LARGE",
    )?;
    check(
        !error.message.is_empty() && error.detail.contains(&MAX_FRAME_BYTES.to_string()),
        format!(
            "C-6：结构化错误须可操作（message 非空 + detail 含上限 {MAX_FRAME_BYTES}），实际 = {error:?}"
        ),
    )?;
    // 致命 ⇒ 关连接：对端已关 ⇒ 读到 EOF。
    let closed = client
        .next_frame()
        .map_err(|err| format!("C-6：探测连接关闭失败：{err}"))?
        .is_none();
    check(closed, "C-6：FRAME_TOO_LARGE 为致命 ⇒ 对端必须关闭连接")?;

    drop(client);
    server
        .shutdown()
        .map_err(|err| format!("C-6：对端线程异常：{err}"))?;

    // 供读者核对本用例依赖的**定值**（4 MiB，不得被改成可配置开关）。
    check(
        MAX_FRAME_BYTES == 4 * 1024 * 1024,
        format!("C-6：帧上限必须为定值 4 MiB，实际 = {MAX_FRAME_BYTES}"),
    )?;
    check(
        frame::LENGTH_PREFIX_BYTES == 4,
        "C-6：长度前缀字节数必须为定值 4",
    )?;
    Ok(())
}

/// **TC-T1-5（AC-3 · C-6）**：超大帧被拒绝（含"读 payload 前即拒绝"与"结构化错误"两层判据）。
#[test]
fn tc_t1_5_c6_oversize_frame_rejected_over_uds() {
    if let Err(err) = run() {
        crate::harness::line(&format!("[conformance] C-6 FAIL：{err}"));
        panic!("C-6 失败：{err}");
    }
    crate::harness::line("[conformance] C-6 PASS");
}
