//! **C-5**：**帧分片与粘包** ⇒ 长度前缀**正确切分**、消息**完整**（顺序一致、内容相等）。
//!
//! * 对应 AC：**AC-2**（分片 {1, 3, 7, 随机} × 100 轮 + 粘包 × 100 轮 ⇒ 每轮**恰好** K 条、顺序一致、
//!   字节相等；无 panic）/ Epic §4.2 的 C-5；
//! * 对应 TC：**TC-T1-3**（分片）+ **TC-T1-4**（粘包）/ **TC-T1-16**（整套同跑）；
//! * 两层级都测：**帧层**（`FrameDecoder` 逐字节喂入）× 100 轮；**socket 层**（真实 UDS 上一次写
//!   粘 2 帧、把一帧的长度前缀**切开**分两次写）⇒ 证明"长度前缀是唯一帧边界"在**线上**也成立。

use soxbot_protocol::frame::{self, FrameDecoder, FrameOutcome};
use soxbot_protocol::negotiate::PROTOCOL_VERSION;
use soxbot_protocol::v1;
use soxbot_protocol::v1::envelope::Body;

use crate::harness::{check, check_eq};
use crate::loopback;

/// 分片模式（与 `frame.rs` 的 TC-T1-3 口径一致）。
#[derive(Debug, Clone, Copy)]
enum ChunkPattern {
    /// 每次喂 1 字节（**最细**：长度前缀必被切开 3 次）。
    Fixed1,
    /// 每次喂 3 字节（长度前缀被切开）。
    Fixed3,
    /// 每次喂 7 字节。
    Fixed7,
    /// 每次喂 1..=11 字节（确定性 PRNG，见 [`Lcg`]）。
    Random,
}

impl ChunkPattern {
    /// 四类模式的固定清单（顺序固定 ⇒ 失败信息可复现）。
    const ALL: [Self; 4] = [Self::Fixed1, Self::Fixed3, Self::Fixed7, Self::Random];

    /// 每轮的喂入字节数（`seed` 只影响 [`ChunkPattern::Random`]）。
    fn chunk_len(self, seed: u64) -> usize {
        match self {
            Self::Fixed1 => 1,
            Self::Fixed3 => 3,
            Self::Fixed7 => 7,
            Self::Random => {
                let mut rng = Lcg::new(seed);
                1 + rng.below(11)
            }
        }
    }

    /// 可读名（失败信息用）。
    fn label(self) -> &'static str {
        match self {
            Self::Fixed1 => "1 字节",
            Self::Fixed3 => "3 字节",
            Self::Fixed7 => "7 字节",
            Self::Random => "随机 1..=11 字节",
        }
    }
}

/// 确定性 PRNG（**不新增依赖**；仅用于分片尺寸，不参与被测逻辑）。
struct Lcg(u64);

impl Lcg {
    fn new(seed: u64) -> Self {
        Self(
            seed.wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407),
        )
    }

    fn below(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % bound
    }
}

/// 样本帧集：覆盖空串字段 / 多能力 / 枚举字段 / 预留 ①（`orchestration`）/ 事件。
fn sample_frames() -> Vec<v1::Envelope> {
    vec![
        v1::Envelope {
            seq: 0,
            body: Some(Body::Handshake(v1::Handshake {
                protocol_version: PROTOCOL_VERSION.to_string(),
                capabilities: vec!["tools".to_string(), "streaming".to_string()],
                client_id: String::new(),
            })),
        },
        v1::Envelope {
            seq: 0,
            body: Some(Body::SessionList(v1::SessionList {
                include_archived: false,
            })),
        },
        v1::Envelope {
            seq: 3,
            body: Some(Body::SessionMessageDelta(v1::SessionMessageDelta {
                session_id: "会话".to_string(),
                run_id: String::new(),
                message_id: "m-1".to_string(),
                text: "é中😀 多字节边界".to_string(),
                done: true,
            })),
        },
        v1::Envelope {
            seq: 4,
            body: Some(Body::RunStart(v1::RunStart {
                goal: "做一个 😀".to_string(),
                session_id: "s-1".to_string(),
                orchestration: None,
            })),
        },
        v1::Envelope {
            seq: u64::MAX,
            body: Some(Body::RunStateChanged(v1::RunStateChanged {
                run_id: "run-1".to_string(),
                status: v1::RunStatus::Running as i32,
                detail: String::new(),
            })),
        },
        v1::Envelope {
            seq: 0,
            body: Some(Body::EventsResume(v1::EventsResume { since_seq: 9 })),
        },
    ]
}

/// 样本字节流 = 全部样本帧顺序编码（粘包 / 分片的同一输入）。
fn sample_stream(frames: &[v1::Envelope]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for envelope in frames {
        bytes.extend_from_slice(&frame::encode(envelope));
    }
    bytes
}

/// 按分片模式喂入整段字节流，返回累计结果。
fn feed_chunked(
    decoder: &mut FrameDecoder,
    bytes: &[u8],
    pattern: ChunkPattern,
    seed: u64,
) -> Vec<FrameOutcome> {
    let mut outcomes = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        let end = (index + pattern.chunk_len(seed)).min(bytes.len());
        outcomes.extend(decoder.feed(&bytes[index..end]));
        index = end;
    }
    outcomes
}

/// 用例体（**不 panic**：失败以 `Err` 返回 ⇒ 汇总器可统计失败数、`#[test]` 包装器据此失败）。
pub fn run() -> Result<(), String> {
    let frames = sample_frames();
    let bytes = sample_stream(&frames);
    let expected: Vec<FrameOutcome> = frames.iter().cloned().map(Ok).collect();

    // ── ① 分片：{1, 3, 7, 随机} 字节 × **100 轮** ─────────────────────────────────────
    for pattern in ChunkPattern::ALL {
        for round in 0..100u64 {
            let mut decoder = FrameDecoder::new();
            let outcomes = feed_chunked(&mut decoder, &bytes, pattern, round);
            check_eq(
                &outcomes.len(),
                &frames.len(),
                &format!(
                    "C-5：分片 {} 第 {round} 轮应**恰好**解出 {} 条",
                    pattern.label(),
                    frames.len()
                ),
            )?;
            check_eq(
                &outcomes,
                &expected,
                &format!(
                    "C-5：分片 {} 第 {round} 轮帧顺序 / 内容不符",
                    pattern.label()
                ),
            )?;
            check(
                decoder.finish().is_ok() && decoder.is_idle(),
                format!(
                    "C-5：分片 {} 第 {round} 轮收口应为 Ok 且空闲（长度前缀切分正确）",
                    pattern.label()
                ),
            )?;
        }
    }

    // ── ② 粘包：整段**一次**喂入 × **100 轮** ─────────────────────────────────────────
    for round in 0..100u64 {
        let mut decoder = FrameDecoder::new();
        let outcomes = decoder.feed(&bytes);
        check_eq(
            &outcomes.len(),
            &frames.len(),
            &format!("C-5：粘包第 {round} 轮应**恰好**解出 {} 条", frames.len()),
        )?;
        check_eq(
            &outcomes,
            &expected,
            &format!("C-5：粘包第 {round} 轮帧顺序 / 内容不符"),
        )?;
        check(
            decoder.finish().is_ok(),
            format!("C-5：粘包第 {round} 轮收口应为 Ok"),
        )?;
    }

    // ── ③ socket 层：真实 UDS 上一次写粘 2 帧、把一帧长度前缀**切开**分两次写 ────────────
    let mut server = loopback::LoopbackServer::start("c5")
        .map_err(|err| format!("C-5：启动最小对端失败：{err}"))?;
    let mut client = server
        .connect()
        .map_err(|err| format!("C-5：连接最小对端失败：{err}"))?;

    // ③-a 分片写：握手帧的**长度前缀被切成 3 + 1 字节**（第 4 字节单独写）
    let handshake = frame::encode(&loopback::handshake_envelope(
        PROTOCOL_VERSION,
        &["tools"],
        "conformance-c5",
    ));
    check(
        handshake.len() > 4,
        "C-5：握手帧必须长于长度前缀（否则构造不出「前缀被切开」的样本）",
    )?;
    client
        .send_bytes(&handshake[..3])
        .map_err(|err| format!("C-5：写第一段失败：{err}"))?;
    client
        .send_bytes(&handshake[3..])
        .map_err(|err| format!("C-5：写第二段失败：{err}"))?;
    let ack = client
        .next_frame()
        .map_err(|err| format!("C-5：读握手应答失败：{err}"))?
        .ok_or_else(|| "C-5：长度前缀跨写未被正确重组（对端未应答）".to_string())?;
    match ack.body {
        Some(Body::HandshakeAck(ack)) => check(
            !ack.degraded,
            "C-5：分片写之后握手仍应正常 Accept（degraded=false）",
        )?,
        other => {
            return Err(format!(
                "C-5：分片写之后期望 handshake.ack，实际 = {other:?}"
            ));
        }
    }

    // ③-b 粘包写：一次写 2 帧 ⇒ 对端必须解出 2 条并按**事件流**序号严格 +1 应答
    let mut sticky = frame::encode(&loopback::events_resume_envelope(5));
    sticky.extend_from_slice(&frame::encode(&loopback::events_resume_envelope(6)));
    client
        .send_bytes(&sticky)
        .map_err(|err| format!("C-5：粘包写失败：{err}"))?;
    for (index, since_seq) in [(0usize, 5u64), (1, 6)] {
        let reply = client
            .next_frame()
            .map_err(|err| format!("C-5：读粘包第 {} 条应答失败：{err}", index + 1))?
            .ok_or_else(|| format!("C-5：粘包第 {} 帧丢失（对端只解出部分帧）", index + 1))?;
        check_eq(
            &reply.seq,
            &(index as u64 + 1),
            "C-5：两条应答的**事件流** `seq` 必须严格 +1（AC-6 序号契约）",
        )?;
        let error = match &reply.body {
            Some(Body::Error(error)) => error,
            other => {
                return Err(format!(
                    "C-5：粘包第 {} 条应得结构化应答，实际 = {other:?}",
                    index + 1
                ));
            }
        };
        check_eq(
            &soxbot_protocol::resolve_error_code(error.code),
            &v1::ErrorCode::Unsupported,
            "C-5：粘包的两帧分别被处理（各回 UNSUPPORTED）",
        )?;
        check(
            error.detail.contains(&since_seq.to_string()),
            format!(
                "C-5：第 {} 条应答必须对应**它自己**那帧（since_seq = {since_seq}），实际 detail = {:?}",
                index + 1,
                error.detail
            ),
        )?;
    }

    drop(client);
    server
        .shutdown()
        .map_err(|err| format!("C-5：对端线程异常：{err}"))?;
    Ok(())
}

/// **TC-T1-3 / TC-T1-4（AC-2 · C-5）**：分片 {1,3,7,随机} × 100 轮 + 粘包 × 100 轮 + 线上跨写 / 粘包。
#[test]
fn tc_t1_3_c5_frame_fragmentation_and_sticky_packets() {
    if let Err(err) = run() {
        crate::harness::line(&format!("[conformance] C-5 FAIL：{err}"));
        panic!("C-5 失败：{err}");
    }
    crate::harness::line("[conformance] C-5 PASS");
}
