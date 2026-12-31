//! 帧层：`[u32 BE length][payload]` 的**编码器**与**流式解码器**（Issue #67 · TT-2 / Epic #3 §4.2）。
//!
//! **定值口径（Issue §4.2.1，不得改、不得引入可配置开关）**：
//!
//! ```text
//! +------------------+------------------------------+
//! | u32 BE length    | payload（protobuf 编码）      |
//! | （不含自身 4 字节）| length 字节                   |
//! +------------------+------------------------------+
//! ```
//!
//! * [`MAX_FRAME_BYTES`] = `4 * 1024 * 1024`（4 MiB，**定值**）；
//! * 长度前缀大端、语义为 **payload 字节数（不含前缀自身 4 字节）**；
//! * 一帧 = 一个 [`Frame`]（= `Envelope`）；M1a 不做压缩、不做多路复用。
//!
//! **纪律（逐条对应 AC）**：
//!
//! 1. **不得假设一次 `feed` = 一帧**：状态机 = 收 length（4 字节）→ 校验上限 → 精确收 length 字节 → 解 protobuf；
//!    任何"数据未到齐"都由调用方**再次喂入**（AC-2 / TC-T1-3）。
//! 2. **上限拒绝在读 payload 之前**：不得先按**不可信** length 分配缓冲（AC-3 / TC-T1-5）。
//! 3. 错误码为**闭合枚举**（恰 7 变体、穷尽 `match`、**无 `_ =>` 兜底**，见 [`FrameError`]）。
//! 4. **无 `unsafe`**（workspace `unsafe_code = "forbid"`）；不新增任何依赖。
//!
//! # ★ 分配证据口径（TC-T1-5 的可复跑口径，**如实登记**）
//!
//! Issue 的 TC-T1-5 原始口径是「`#[global_allocator]` 计数分配器 + 线程局部累加」。该口径与本仓库
//! 的硬约束**不可兼得**：`#[global_allocator]` 只能由 `unsafe impl GlobalAlloc` 提供，而 workspace
//! `[workspace.lints.rust] unsafe_code = "forbid"`（`forbid` **不可**被 `#[allow]` 覆盖；实测
//! `cargo test -p soxbot-protocol --no-run` ⇒ `error: implementation of an unsafe method` /
//! `error: usage of an unsafe block`）。
//!
//! 故沿用本仓库**既有先例**（`spikes/session-state-model/top1/src/ledger.rs` 的模块级口径声明，
//! Issue #6 §4.3）：**分配点自记 + `Vec::capacity()` 交叉核验**。本模块的口径如下：
//!
//! | 项 | 口径 |
//! |------|------|
//! | **测量窗口** | 自「读满 4 字节 length」之后 → 到「返回 `Err`」之前，本线程为 **payload 缓冲**申请的字节数 |
//! | 实测手段 | [`FrameDecoder::payload_allocated_bytes`]（**分配点自记**：每处 `reserve_exact` 造成容量增长即累加；单调不减） |
//! | 差分窗口 | 测试取「喂入前 baseline → 喂入后」的**差分**；窗口 ⊆ 差分区间 |
//! | 交叉核验 | [`FrameDecoder::payload_capacity`]（`Vec::capacity()`，拒绝路径必须仍为 0） |
//! | 反空断言 | 合法帧（`length == MAX`）必须**发生**分配（计数器增 ≥ `MAX`）⇒ 排除「计数器恒 0」的假通过 |
//! | 窗口起点对照 | 只喂 3 字节（半 length）⇒ 差分为 0 ⇒ 窗口起点之前那一段（定长 4 字节头拷贝、无堆分配）不污染窗口 |
//!
//! **残留差异（不得读作"等价于全局分配器"）**：本计数器覆盖的是**由不可信 length 决定的 payload 缓冲**
//! （即内存滥用风险的那块内存），**不含**进程全局其它分配（prost 解码内部 / 返回容器自身）——
//! 后者在"超限拒绝"路径上**根本不会发生**（超限时未进入解码分支，见 `feed` 的控制流），
//! 但没有全局分配器那样的"旁路"证明强度。此外返回容器 [`Vec`] 的容量预留发生在**窗口起点之前**
//! （见 `feed` 内的 `OUTCOME_RESERVE` 注释），使窗口内不含该容器的分配。
//!
//! 另一处与 TC 原文的差异：本计数为**每解码器**（非线程局部）⇒ 测试之间天然隔离，
//! **无需** `--test-threads=1` 串行（比原口径更强）。

#![deny(clippy::wildcard_enum_match_arm)] // 闭合枚举：禁 `_ =>` 兜底（Issue §4.2.2）

use prost::Message;

use crate::v1;

/// 长度前缀字节数（定值 4）。
pub const LENGTH_PREFIX_BYTES: usize = 4;

/// 帧上限（定值 4 MiB = 4,194,304；Issue §4.2.1 / §4.2.2 的 `FRAME_TOO_LARGE` 判据）。
pub const MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;

/// 一帧 = 一个 [`v1::Envelope`]（ADR-005 决策 1：IDL 是唯一真相源，不再引入平行结构）。
pub type Frame = v1::Envelope;

/// 单帧解码结果（Issue §4.2.2：解码函数返回类型即 `Result<Frame, FrameError>`）。
pub type FrameOutcome = Result<Frame, FrameError>;

/// 结果容器预留容量（**窗口外**分配，见模块级"分配证据口径"）。
const OUTCOME_RESERVE: usize = 8;

/// 帧层错误码 —— **闭合枚举：恰 7 变体**，与 IDL `soxbot.v1.ErrorCode` **一一对应**（无双射即编译失败）。
///
/// 穷尽 `match`、**无 `_ =>` 兜底**（模块级 `#![deny(clippy::wildcard_enum_match_arm)]`）
/// ⇒ 增删任一码都会在**编译期**失败，而不是悄悄穿透到兜底分支（Issue §4.2.2「无第三态」）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FrameError {
    /// `length == 0`（**致命**）。
    EmptyFrame,
    /// `length > MAX_FRAME_BYTES`（**致命**；**读 payload 前即拒绝**）。
    FrameTooLarge,
    /// EOF 落在 length 或 payload 中途（**致命**）。
    TruncatedFrame,
    /// payload 非合法 protobuf（**非致命**：帧边界由 length 决定 ⇒ 不错位，连接可继续）。
    DecodeError,
    /// 版本串非 `major.minor`（**致命**；由协商层产生 → TT-3）。
    ProtocolVersionMalformed,
    /// `major` 不等（**致命**；由协商层产生 → TT-3）。
    ProtocolVersionMismatch,
    /// 收到**不能由客户端发送**的消息（方向不符 / 未实现；**非致命**：显式拒绝，不静默忽略）。
    Unsupported,
}

impl FrameError {
    /// 全部 7 个变体，顺序 = IDL 枚举值 `0..=6`（用于穷尽性 / 双射的机械断言）。
    pub const ALL: [Self; 7] = [
        Self::EmptyFrame,
        Self::FrameTooLarge,
        Self::TruncatedFrame,
        Self::DecodeError,
        Self::ProtocolVersionMalformed,
        Self::ProtocolVersionMismatch,
        Self::Unsupported,
    ];

    /// 协议名（`SCREAMING_SNAKE`），与 IDL 枚举名逐一相等。穷尽 `match`，无兜底分支。
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::EmptyFrame => "EMPTY_FRAME",
            Self::FrameTooLarge => "FRAME_TOO_LARGE",
            Self::TruncatedFrame => "TRUNCATED_FRAME",
            Self::DecodeError => "DECODE_ERROR",
            Self::ProtocolVersionMalformed => "PROTOCOL_VERSION_MALFORMED",
            Self::ProtocolVersionMismatch => "PROTOCOL_VERSION_MISMATCH",
            Self::Unsupported => "UNSUPPORTED",
        }
    }

    /// 对应的 IDL 错误码（7 ↔ 7 双射）。穷尽 `match`，无兜底分支。
    #[must_use]
    pub const fn error_code(&self) -> v1::ErrorCode {
        match self {
            Self::EmptyFrame => v1::ErrorCode::EmptyFrame,
            Self::FrameTooLarge => v1::ErrorCode::FrameTooLarge,
            Self::TruncatedFrame => v1::ErrorCode::TruncatedFrame,
            Self::DecodeError => v1::ErrorCode::DecodeError,
            Self::ProtocolVersionMalformed => v1::ErrorCode::ProtocolVersionMalformed,
            Self::ProtocolVersionMismatch => v1::ErrorCode::ProtocolVersionMismatch,
            Self::Unsupported => v1::ErrorCode::Unsupported,
        }
    }

    /// **致命？** —— Issue §4.2.2 的「致命」列，**枚举上的一个布尔方法**（不引入独立状态机）。
    ///
    /// * **致命**：`EMPTY_FRAME` / `FRAME_TOO_LARGE` / `TRUNCATED_FRAME` /
    ///   `PROTOCOL_VERSION_MALFORMED` / `PROTOCOL_VERSION_MISMATCH` ⇒ 必须关连接；
    /// * **非致命**：`DECODE_ERROR` / `UNSUPPORTED` ⇒ 发 `error` 事件后**连接可继续**。
    #[must_use]
    pub const fn is_fatal(&self) -> bool {
        match self {
            Self::EmptyFrame
            | Self::FrameTooLarge
            | Self::TruncatedFrame
            | Self::ProtocolVersionMalformed
            | Self::ProtocolVersionMismatch => true,
            Self::DecodeError | Self::Unsupported => false,
        }
    }
}

impl core::fmt::Display for FrameError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::error::Error for FrameError {}

/// 编码器（Issue §4.2.1 定值格式）：`[u32 BE length][payload]`，`length` = payload 字节数。
///
/// **不做上限校验**（上限是**解码侧**的拒绝判据，Issue §4.2.2）；需要"编码侧对称拒绝"时用
/// [`try_encode`]。两者产出的字节流**逐字节相同**（仅错误处理策略不同）。
#[must_use]
pub fn encode(envelope: &Frame) -> Vec<u8> {
    prefixed(&envelope.encode_to_vec())
}

/// 编码器（**带上限校验**）：payload > [`MAX_FRAME_BYTES`] ⇒ `Err(FRAME_TOO_LARGE)`。
///
/// 与解码侧同界 ⇒ **编码器不可能产出解码器拒收的帧**（对称性；TC-T1-5 断言）。
pub fn try_encode(envelope: &Frame) -> Result<Vec<u8>, FrameError> {
    let payload = envelope.encode_to_vec();
    if payload.len() > MAX_FRAME_BYTES {
        return Err(FrameError::FrameTooLarge);
    }
    Ok(prefixed(&payload))
}

/// 加长度前缀（唯一实现点：两个公开编码器共用，避免两份口径）。
fn prefixed(payload: &[u8]) -> Vec<u8> {
    // payload 长度必然 < 2^32（编码器侧无 4 GiB 级消息；`try_encode` 另设 4 MiB 上限）。
    let length = u32::try_from(payload.len()).unwrap_or(u32::MAX);
    let mut out = Vec::with_capacity(LENGTH_PREFIX_BYTES + payload.len());
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(payload);
    out
}

/// **流式**解码器：可反复喂入**任意分片**（不得假设一次 `feed` = 一帧）。
///
/// 状态机（Issue §4.2.1）：收 length（4 字节）→ **校验上限** → 精确收 length 字节 → 解 protobuf。
/// 未收满的尾巴**留在解码器内**，由下一次 [`FrameDecoder::feed`] 续上。
#[derive(Debug, Default)]
pub struct FrameDecoder {
    /// 长度前缀缓冲（定长 4 字节 ⇒ 收 length 阶段**不分配堆内存**）。
    header: [u8; LENGTH_PREFIX_BYTES],
    /// 已收 length 字节数（`0..=4`；`== LENGTH_PREFIX_BYTES` ⇒ 状态为"收 payload 中"）。
    header_len: usize,
    /// 当前帧 payload 缓冲（**仅在通过上限校验后**才 `reserve_exact`）。
    payload: Vec<u8>,
    /// 当前帧 payload 目标字节数（= 已校验的 length；空闲时为 0）。
    payload_target: usize,
    /// **分配点自记**：payload 缓冲的累计容量增长字节数（见模块级"分配证据口径"）。
    payload_allocated: usize,
    /// 致命错误后的终止位（见 [`FrameDecoder::feed`] 的致命分支）。
    poisoned: Option<FrameError>,
}

impl FrameDecoder {
    /// 新建解码器（空闲、未终止、payload 缓冲未分配）。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            header: [0; LENGTH_PREFIX_BYTES],
            header_len: 0,
            payload: Vec::new(),
            payload_target: 0,
            payload_allocated: 0,
            poisoned: None,
        }
    }

    /// 喂入任意分片，返回**本次可判定**的全部帧结果（`0..=K` 条，与线上顺序一致）。
    ///
    /// 每条结果恰对应一帧：
    ///
    /// * `Ok(frame)` —— 完整一帧（AC-2）。
    /// * `Err(e)` 且 `e.is_fatal()` —— **致命**：`feed` 立即停止处理剩余输入，并**终止**本解码器
    ///   （其后任何 `feed` / `finish` 返回**同一错误**，不产生第二态、不进入半状态）；
    ///   调用方**必须**关连接（Issue §4.2.2）。
    /// * `Err(e)` 且 `!e.is_fatal()`（`DECODE_ERROR` / `UNSUPPORTED`）—— **非致命**：只影响**该帧**；
    ///   帧边界由 length 决定 ⇒ 字节流不错位，**其后帧在同一次调用内继续解出**，连接可继续。
    ///
    /// 数据未到齐（length 或 payload 只收了一半）**不是**错误：本次返回 0 条，尾巴留待下次续；
    /// "EOF 收口"由 [`FrameDecoder::finish`] 判定为 `TRUNCATED_FRAME`。
    pub fn feed(&mut self, mut rest: &[u8]) -> Vec<FrameOutcome> {
        let mut outcomes: Vec<FrameOutcome> = Vec::new();

        // 已终止（此前出过致命错误）：不再消费输入、不再分配 payload，返回同一错误。
        if let Some(err) = self.poisoned {
            outcomes.reserve(1);
            outcomes.push(Err(err));
            return outcomes;
        }

        loop {
            // ① 收 length（4 字节，定长数组 ⇒ 无堆分配；可跨任意多次 feed）
            if self.header_len < LENGTH_PREFIX_BYTES {
                let need = LENGTH_PREFIX_BYTES - self.header_len;
                let take = need.min(rest.len());
                if take == need {
                    // ★ 分配窗口：本次调用将**读满** length ⇒ 在窗口开始**之前**把结果容器容量备好，
                    //   使「读满 length → 校验 → 返回 Err」窗口内**零分配**（含下面那次 `push`）。
                    outcomes.reserve(OUTCOME_RESERVE);
                }
                self.header[self.header_len..self.header_len + take].copy_from_slice(&rest[..take]);
                self.header_len += take;
                rest = &rest[take..];
                if self.header_len < LENGTH_PREFIX_BYTES {
                    return outcomes; // 数据未到齐：尾巴留在解码器内
                }

                // ② 校验上限（★ **在任何 payload 分配之前**：拒绝时不得按不可信 length 申请内存）
                let length = u32::from_be_bytes(self.header);
                if length == 0 {
                    return self.fatal(outcomes, FrameError::EmptyFrame);
                }
                if length as usize > MAX_FRAME_BYTES {
                    return self.fatal(outcomes, FrameError::FrameTooLarge);
                }

                // ③ 通过校验后**才**按 length 预留 payload 缓冲（分配点自记）
                self.payload_target = length as usize;
                let before = self.payload.capacity();
                self.payload
                    .reserve_exact(self.payload_target - self.payload.len());
                self.payload_allocated += self.payload.capacity() - before;
            }

            // ④ 精确收 length 字节（容量已备好 ⇒ `extend_from_slice` 不会再分配）
            let need = self.payload_target - self.payload.len();
            let take = need.min(rest.len());
            self.payload.extend_from_slice(&rest[..take]);
            rest = &rest[take..];
            if self.payload.len() < self.payload_target {
                return outcomes; // 数据未到齐
            }

            // ⑤ 解 protobuf（帧边界由 length 决定 ⇒ 失败**不错位**：非致命）
            let decoded = Frame::decode(self.payload.as_slice());
            outcomes.push(decoded.map_err(|_| FrameError::DecodeError));

            // 复位到"收 length"状态（payload 缓冲**保留容量**以复用，不再申请）
            self.header_len = 0;
            self.payload.clear();
            self.payload_target = 0;
            if rest.is_empty() {
                return outcomes;
            }
        }
    }

    /// EOF 收口：把"数据未到齐"判定为 `TRUNCATED_FRAME`（**致命**）。
    ///
    /// * 空闲（无半帧）⇒ `Ok(())`；
    /// * EOF 落在 length 中途 **或** payload 中途 ⇒ `Err(TRUNCATED_FRAME)` 并**终止**解码器；
    /// * 已终止 ⇒ 返回**同一**错误。
    ///
    /// 判据与"数据未到齐"严格区分：**只有**调用方宣告 EOF（不再喂入）时才算截断。
    pub fn finish(&mut self) -> Result<(), FrameError> {
        if let Some(err) = self.poisoned {
            return Err(err);
        }
        if self.header_len == 0 && self.payload.len() == self.payload_target {
            return Ok(());
        }
        self.poisoned = Some(FrameError::TruncatedFrame);
        Err(FrameError::TruncatedFrame)
    }

    /// 是否空闲（无半帧残留）。
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.header_len == 0 && self.payload.len() == self.payload_target
    }

    /// payload 缓冲**当前容量**（`Vec::capacity()`；分配证据的交叉核验项）。
    ///
    /// 拒绝路径必须仍为 `0` ⇒ 机器可判「未按不可信 length 分配」。
    #[must_use]
    pub fn payload_capacity(&self) -> usize {
        self.payload.capacity()
    }

    /// **分配点自记**：payload 缓冲的累计容量增长字节数（单调不减；见模块级口径）。
    ///
    /// 测试用**差分**（喂入前 baseline → 喂入后）表达 Issue AC-3 的测量窗口。
    #[must_use]
    pub const fn payload_allocated_bytes(&self) -> usize {
        self.payload_allocated
    }

    /// 致命错误出口：置终止位 + 记满长度字节数，并追加该错误（容器容量已在窗口外备好）。
    fn fatal(&mut self, mut outcomes: Vec<FrameOutcome>, err: FrameError) -> Vec<FrameOutcome> {
        debug_assert!(err.is_fatal());
        self.poisoned = Some(err);
        outcomes.push(Err(err));
        outcomes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v1;
    use crate::v1::envelope::Body;

    /// 分片模式（TC-T1-3 的四种）。
    #[derive(Debug, Clone, Copy)]
    enum ChunkPattern {
        /// 每次喂 1 字节。
        Fixed1,
        /// 每次喂 3 字节。
        Fixed3,
        /// 每次喂 7 字节。
        Fixed7,
        /// 每次喂 1..=11 随机字节。
        Random,
    }

    /// 确定性 PRNG（**不新增依赖**；仅用于分片尺寸，不用于被测逻辑）。
    struct Lcg(u64);

    impl Lcg {
        fn new(seed: u64) -> Self {
            Self(
                seed.wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407),
            )
        }

        fn next_u32(&mut self) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) as u32
        }

        fn below(&mut self, bound: usize) -> usize {
            self.next_u32() as usize % bound
        }
    }

    /// AC-2 的样本消息集：含**空字符串字段**、**全空内层消息**、**UTF-8 边界**（2/3/4 字节字符）、
    /// D-1 的 `optional` 错误码、`seq` 上界、预留项消息。
    fn sample_frames() -> Vec<Frame> {
        vec![
            // 空字符串字段（proto3 默认值不落线）+ 多能力列表
            Frame {
                seq: 0,
                body: Some(Body::Handshake(v1::Handshake {
                    protocol_version: "1.0".to_string(),
                    capabilities: vec!["stream".to_string(), "approval".to_string()],
                    client_id: String::new(),
                })),
            },
            // 内层消息字段全为空 ⇒ payload 极短（非 0：oneof 标签 + 空消息仍需 2 字节）
            Frame {
                seq: 0,
                body: Some(Body::SessionGet(v1::SessionGet {
                    session_id: String::new(),
                })),
            },
            // UTF-8 边界：2 字节（é）+ 3 字节（中）+ 4 字节（😀）+ ASCII
            Frame {
                seq: 3,
                body: Some(Body::SessionMessageDelta(v1::SessionMessageDelta {
                    session_id: "会话".to_string(),
                    run_id: String::new(),
                    message_id: "m-1".to_string(),
                    text: "é中😀 多字节边界".to_string(),
                    done: true,
                })),
            },
            // D-1：`optional code` 显式设置（`Some`）
            Frame {
                seq: 0,
                body: Some(Body::Error(v1::Error {
                    code: Some(v1::ErrorCode::DecodeError as i32),
                    message: "结构化错误".to_string(),
                    detail: String::new(),
                })),
            },
            // D-1：`optional code` **未设置**（`None`）——往返后必须仍为 `None`（不得别名成 EMPTY_FRAME）
            Frame {
                seq: 0,
                body: Some(Body::HandshakeRejected(v1::HandshakeRejected {
                    code: None,
                    client_version: "2.9".to_string(),
                    server_version: "1.0".to_string(),
                    hint: String::new(),
                })),
            },
            // 服务端事件 + 枚举字段 + 空串
            Frame {
                seq: u64::MAX,
                body: Some(Body::RunStateChanged(v1::RunStateChanged {
                    run_id: "run-1".to_string(),
                    status: v1::RunStatus::Running as i32,
                    detail: String::new(),
                })),
            },
            // 预留 ①（`orchestration` 未设）+ 非 ASCII goal
            Frame {
                seq: 7,
                body: Some(Body::RunStart(v1::RunStart {
                    goal: "做一个 😀".to_string(),
                    session_id: String::new(),
                    orchestration: None,
                })),
            },
        ]
    }

    /// 样本字节流 = 全部样本帧顺序编码（用于 TC-T1-3/4）。
    fn sample_stream() -> Vec<u8> {
        let mut bytes = Vec::new();
        for frame in sample_frames() {
            bytes.extend_from_slice(&encode(&frame));
        }
        bytes
    }

    /// 按给定分片模式喂入整段字节流，返回累计结果（TC-T1-3 的驱动）。
    fn feed_split(
        decoder: &mut FrameDecoder,
        bytes: &[u8],
        pattern: ChunkPattern,
        seed: u64,
    ) -> Vec<FrameOutcome> {
        let mut outcomes = Vec::new();
        let mut rng = Lcg::new(seed ^ 0x9e37_79b9_7f4a_7c15);
        let mut index = 0;
        while index < bytes.len() {
            let chunk = match pattern {
                ChunkPattern::Fixed1 => 1,
                ChunkPattern::Fixed3 => 3,
                ChunkPattern::Fixed7 => 7,
                ChunkPattern::Random => 1 + rng.below(11),
            };
            let end = (index + chunk).min(bytes.len());
            outcomes.extend(decoder.feed(&bytes[index..end]));
            index = end;
        }
        outcomes
    }

    /// 断言 `outcomes` 与期望帧序列逐条相等（顺序 + 内容）。
    fn assert_frames(outcomes: &[FrameOutcome], expected: &[Frame], context: &str) {
        assert_eq!(
            outcomes.len(),
            expected.len(),
            "{context}：帧数不符（应恰好 {} 条）",
            expected.len()
        );
        let want: Vec<FrameOutcome> = expected.iter().cloned().map(Ok).collect();
        assert_eq!(outcomes, want.as_slice(), "{context}：帧顺序或内容不符");
    }

    /// 构造 `warning` 消息帧（`Warning.message` 是唯一变长字段 ⇒ payload 长度可控）。
    fn warning_frame(message_len: usize) -> Frame {
        Frame {
            seq: 0,
            body: Some(Body::Warning(v1::Warning {
                message: "x".repeat(message_len),
            })),
        }
    }

    /// 构造 payload（protobuf 编码）字节数**恰为** `target` 的帧（"最大帧"边界用）。
    ///
    /// 做法：`payload = tag(2 字节) + tag(1) + varint(n) + n`；先用 ≥ 2^21 的样本测出固定开销
    /// （该量级下 varint 宽度恒为 4 字节），再按差值调整 `n`，最后**实测断言**长度相等。
    fn frame_with_exact_payload_len(target: usize) -> Frame {
        let seed_len = 2 * 1024 * 1024;
        let overhead = warning_frame(seed_len).encode_to_vec().len() - seed_len;
        assert!(target > overhead, "target 过小，构造不出精确长度");
        let frame = warning_frame(target - overhead);
        assert_eq!(
            frame.encode_to_vec().len(),
            target,
            "精确 payload 长度构造失败"
        );
        frame
    }

    /// **TC-T1-2（AC-2）**：往返（encode → decode）——含空字符串字段 / 最大帧 / UTF-8 边界；
    /// 无 panic；定值帧格式自检（前 4 字节 = payload 长度，总长 = 4 + length）。
    #[test]
    fn tc_t1_2_roundtrip_including_boundaries() {
        let mut cases = sample_frames();
        // 最大帧：payload **恰为** MAX_FRAME_BYTES（length == MAX 合法）
        cases.push(frame_with_exact_payload_len(MAX_FRAME_BYTES));

        for (index, frame) in cases.iter().enumerate() {
            let bytes = encode(frame);
            // 定值格式自检
            assert!(bytes.len() > LENGTH_PREFIX_BYTES, "第 {index} 例帧过短");
            let length =
                u32::from_be_bytes(bytes[..LENGTH_PREFIX_BYTES].try_into().expect("4 字节前缀"))
                    as usize;
            assert_eq!(
                length,
                bytes.len() - LENGTH_PREFIX_BYTES,
                "第 {index} 例：length 必须 = payload 字节数（不含前缀自身）"
            );
            // 往返
            let mut decoder = FrameDecoder::new();
            let outcomes = decoder.feed(&bytes);
            assert_eq!(outcomes.len(), 1, "第 {index} 例：一个 encode 恰对应一帧");
            assert_eq!(
                outcomes[0].as_ref().ok(),
                Some(frame),
                "第 {index} 例：往返内容不相等"
            );
            assert!(decoder.is_idle(), "第 {index} 例：解完后应空闲");
            assert_eq!(decoder.finish(), Ok(()), "第 {index} 例：收口应为 Ok");
        }

        // 边界（如实登记）：**空 Envelope**（`body` 未设置）编码后 payload = 0 字节
        // ⇒ 解码侧按定值语义判 `EMPTY_FRAME`（致命）。M1a 的合法 Envelope 必设 `body`，
        // 该组合不是合法消息，故"0 字节 payload"不可能由合法消息产生。
        let empty = Frame { seq: 0, body: None };
        assert_eq!(
            empty.encode_to_vec().len(),
            0,
            "空 Envelope 应为 0 字节 payload"
        );
        let bytes = encode(&empty);
        assert_eq!(bytes, vec![0, 0, 0, 0], "空 Envelope 的帧 = 4 字节零长前缀");
        let mut decoder = FrameDecoder::new();
        let expected: Vec<FrameOutcome> = vec![Err(FrameError::EmptyFrame)];
        assert_eq!(decoder.feed(&bytes), expected);
    }

    /// 四种分片模式 × 100 轮的共同驱动：每轮**恰好** K 条、顺序一致、内容相等、收口 Ok。
    fn fragmentation_rounds(pattern: ChunkPattern, rounds: u64) {
        let expected = sample_frames();
        let bytes = sample_stream();
        for round in 0..rounds {
            let mut decoder = FrameDecoder::new();
            let outcomes = feed_split(&mut decoder, &bytes, pattern, round);
            assert_frames(
                &outcomes,
                &expected,
                &format!("分片 {pattern:?} 第 {round} 轮"),
            );
            assert_eq!(
                decoder.finish(),
                Ok(()),
                "分片 {pattern:?} 第 {round} 轮收口失败"
            );
            assert!(decoder.is_idle());
        }
    }

    /// **TC-T1-3（AC-2）**：同一字节流按 **1 字节**分片 × 100 轮。
    #[test]
    fn tc_t1_3_fragmentation_1_byte_100_rounds() {
        fragmentation_rounds(ChunkPattern::Fixed1, 100);
    }

    /// **TC-T1-3（AC-2）**：同一字节流按 **3 字节**分片 × 100 轮。
    #[test]
    fn tc_t1_3_fragmentation_3_bytes_100_rounds() {
        fragmentation_rounds(ChunkPattern::Fixed3, 100);
    }

    /// **TC-T1-3（AC-2）**：同一字节流按 **7 字节**分片 × 100 轮。
    #[test]
    fn tc_t1_3_fragmentation_7_bytes_100_rounds() {
        fragmentation_rounds(ChunkPattern::Fixed7, 100);
    }

    /// **TC-T1-3（AC-2）**：同一字节流按 **随机**分片（1..=11 字节）× 100 轮。
    #[test]
    fn tc_t1_3_fragmentation_random_100_rounds() {
        fragmentation_rounds(ChunkPattern::Random, 100);
    }

    /// **TC-T1-4（AC-2）**：粘包（K 帧**一次**喂入）× 100 轮 ⇒ 恰好 K 条、顺序一致。
    #[test]
    fn tc_t1_4_sticky_packets_100_rounds() {
        let expected = sample_frames();
        let bytes = sample_stream();
        for round in 0..100 {
            let mut decoder = FrameDecoder::new();
            let outcomes = decoder.feed(&bytes);
            assert_frames(&outcomes, &expected, &format!("粘包第 {round} 轮"));
            assert_eq!(decoder.finish(), Ok(()), "粘包第 {round} 轮收口失败");
        }
    }

    /// **TC-T1-5（AC-3）**：零长与上限拒绝 —— 依次 `EMPTY_FRAME` / `FRAME_TOO_LARGE`×3，
    /// 且**超限时 payload 分配字节数 = 0**。
    ///
    /// 测量窗口（写死，见模块级口径）：自「读满 4 字节 length」之后 → 到「返回 `Err`」之前，
    /// 本线程为 **payload 缓冲**申请的字节数；实测 = 自记计数器差分（baseline 取自喂入前）。
    /// 控制流保证超限时**未进入**解码分支、**未调用** `reserve_exact`。
    #[test]
    fn tc_t1_5_zero_length_and_frame_too_large() {
        let cases: [(u32, FrameError); 4] = [
            (0, FrameError::EmptyFrame),
            (MAX_FRAME_BYTES as u32 + 1, FrameError::FrameTooLarge),
            (0x7fff_ffff, FrameError::FrameTooLarge),
            (0xffff_ffff, FrameError::FrameTooLarge),
        ];

        for (length, expected) in cases {
            let mut decoder = FrameDecoder::new();
            let baseline = decoder.payload_allocated_bytes();
            let outcomes = decoder.feed(&length.to_be_bytes());
            let delta = decoder.payload_allocated_bytes() - baseline;

            let want: Vec<FrameOutcome> = vec![Err(expected)];
            assert_eq!(outcomes, want, "length={length} 的错误码不符");
            assert!(expected.is_fatal(), "length={length} 必须致命");
            assert_eq!(
                delta, 0,
                "length={length}：**必须在分配 payload 之前拒绝**（实测分配 {delta} 字节）"
            );
            assert_eq!(
                decoder.payload_capacity(),
                0,
                "length={length}：payload 缓冲容量必须仍为 0（未按不可信 length 分配）"
            );
            // 致命 ⇒ 终止：不再消费输入、返回同一错误
            let repeated: Vec<FrameOutcome> = vec![Err(expected)];
            assert_eq!(decoder.feed(&length.to_be_bytes()), repeated);
            assert_eq!(decoder.finish(), Err(expected));
            println!(
                "[TC-T1-5] length={length:#010x} ⇒ {expected:?}（致命）；窗口内 payload 分配 = {delta} 字节；payload 缓冲容量 = {}",
                decoder.payload_capacity()
            );
        }

        // 对照 A（**反空断言**）：length 恰好 = MAX ⇒ 通过校验 ⇒ 必须**发生**分配（计数器非恒 0）
        let mut decoder = FrameDecoder::new();
        let baseline = decoder.payload_allocated_bytes();
        let outcomes = decoder.feed(&(MAX_FRAME_BYTES as u32).to_be_bytes());
        let delta = decoder.payload_allocated_bytes() - baseline;
        assert!(outcomes.is_empty(), "只喂 4 字节头 ⇒ 不应产出帧");
        assert!(
            delta >= MAX_FRAME_BYTES,
            "length=MAX 通过校验后必须按 length 申请 payload（实测 {delta}）"
        );
        assert!(decoder.payload_capacity() >= MAX_FRAME_BYTES);
        println!(
            "[TC-T1-5] 对照 A（反空断言）：length=MAX（恰好合法）⇒ payload 分配 = {delta} 字节（≥ MAX={MAX_FRAME_BYTES}）"
        );

        // 对照 B：只喂 3 字节（半 length）⇒ 差分为 0 ⇒ 窗口起点之前亦无 payload 分配
        let mut decoder = FrameDecoder::new();
        let baseline = decoder.payload_allocated_bytes();
        let outcomes = decoder.feed(&[0, 0, 0]);
        let delta = decoder.payload_allocated_bytes() - baseline;
        assert!(outcomes.is_empty(), "半 length ⇒ 不应产出帧");
        assert_eq!(delta, 0, "窗口起点之前不得有 payload 分配");
        println!("[TC-T1-5] 对照 B：半 length（3 字节）⇒ payload 分配 = {delta} 字节");

        // 对照 C：合法小帧（payload = 32 字节）⇒ 分配 ≥ 32（弱上界，仅证明"有分配且与 length 同量级"）
        let frame = warning_frame(32);
        let bytes = encode(&frame);
        let payload_len = bytes.len() - LENGTH_PREFIX_BYTES;
        let mut decoder = FrameDecoder::new();
        let baseline = decoder.payload_allocated_bytes();
        let outcomes = decoder.feed(&bytes);
        let delta = decoder.payload_allocated_bytes() - baseline;
        assert_eq!(outcomes.len(), 1);
        assert!(outcomes[0].is_ok());
        assert!(delta >= payload_len, "合法帧必须发生分配（实测 {delta}）");
        println!(
            "[TC-T1-5] 对照 C：合法帧 payload={payload_len} 字节 ⇒ payload 分配 = {delta} 字节"
        );
    }

    /// **TC-T1-5（AC-3 配套）**：编码器/解码器**同界**（对称性）——`try_encode` 拒绝 > MAX；
    /// `encode`（定值格式、无校验）产出的超限帧必被解码侧拒绝。
    #[test]
    fn tc_t1_5_encoder_decoder_limit_symmetry() {
        let at_max = frame_with_exact_payload_len(MAX_FRAME_BYTES);
        let bytes = try_encode(&at_max).expect("payload 恰为 MAX ⇒ 必须编码成功");
        assert_eq!(bytes.len(), LENGTH_PREFIX_BYTES + MAX_FRAME_BYTES);
        assert_eq!(encode(&at_max), bytes, "两个编码器对同一帧必须逐字节相同");
        let mut decoder = FrameDecoder::new();
        assert_frames(&decoder.feed(&bytes), &[at_max], "MAX 帧往返");

        let over = frame_with_exact_payload_len(MAX_FRAME_BYTES + 1);
        assert_eq!(try_encode(&over), Err(FrameError::FrameTooLarge));
        // 如实登记的不对称面：`encode` 不校验上限 ⇒ 其产物被解码侧拒绝（`try_encode` 是给调用方的安全入口）
        let mut decoder = FrameDecoder::new();
        let expected: Vec<FrameOutcome> = vec![Err(FrameError::FrameTooLarge)];
        assert_eq!(decoder.feed(&encode(&over)), expected);
    }

    /// **TC-T1-6（AC-3）**：EOF 落在 length 中途 / payload 中途 ⇒ `TRUNCATED_FRAME`；
    /// 无 panic、**不挂起**（纯定长输入，无 sleep）。
    #[test]
    fn tc_t1_6_truncated_frame() {
        // ① EOF **零字节**（什么都没读到）：不是"中途" ⇒ 空闲 ⇒ `Ok(())`（边界如实登记）
        let mut decoder = FrameDecoder::new();
        assert!(decoder.feed(&[]).is_empty());
        assert!(decoder.is_idle());
        assert_eq!(decoder.finish(), Ok(()), "零字节不是截断");

        // ② EOF 落在 length 中途（1/2/3 字节）
        for received in 1..LENGTH_PREFIX_BYTES {
            let mut decoder = FrameDecoder::new();
            let outcomes = decoder.feed(&[0x00, 0x00, 0x00, 0x00][..received]);
            assert!(
                outcomes.is_empty(),
                "半 length（{received} 字节）不应产出任何结果"
            );
            assert_eq!(
                decoder.finish(),
                Err(FrameError::TruncatedFrame),
                "半 length（{received} 字节）应收口为 TRUNCATED_FRAME"
            );
            assert!(FrameError::TruncatedFrame.is_fatal());
            assert!(!decoder.is_idle());
            // 终止后：返回同一错误（不挂起、不 panic、无第二态）
            let repeated: Vec<FrameOutcome> = vec![Err(FrameError::TruncatedFrame)];
            assert_eq!(decoder.feed(&[0x00, 0x00, 0x00, 0x01]), repeated);
            assert_eq!(decoder.finish(), Err(FrameError::TruncatedFrame));
        }

        // ③ EOF 落在 payload 中途（length=10，只给 4 字节 payload）
        let mut decoder = FrameDecoder::new();
        let mut input = Vec::new();
        input.extend_from_slice(&10u32.to_be_bytes());
        input.extend_from_slice(&[0x08, 0x01, 0x02, 0x03]);
        assert!(
            decoder.feed(&input).is_empty(),
            "payload 未到齐不应产出结果"
        );
        assert_eq!(decoder.finish(), Err(FrameError::TruncatedFrame));
        assert!(!decoder.is_idle());

        // ④ 对照：数据未到齐 ≠ 截断 —— 补上剩余字节即可正常解出
        let bytes = encode(&sample_frames()[1]);
        let half = bytes.len() / 2;
        let mut decoder = FrameDecoder::new();
        assert!(decoder.feed(&bytes[..half]).is_empty());
        let outcomes = decoder.feed(&bytes[half..]);
        assert_eq!(outcomes.len(), 1);
        assert!(outcomes[0].is_ok());
        assert_eq!(decoder.finish(), Ok(()));

        // ⑤ 对照：空输入 / 完整帧后收口 ⇒ Ok（不误报截断）
        let mut decoder = FrameDecoder::new();
        assert!(decoder.feed(&[]).is_empty());
        assert_eq!(decoder.finish(), Ok(()));
        assert!(decoder.is_idle());
    }

    /// **TC-T1-6 补充（TT-7b / AC-8 分支项）**：`finish()` 的**防御性合取项**
    /// `self.payload.len() == self.payload_target` 的 **False 侧**（`header_len == 0` 但 payload 未齐）
    /// 必须**机械可判**：收口为 `TRUNCATED_FRAME`（**不得**静默 `Ok(())`、**不得** panic）。
    ///
    /// **口径注（TT-7b 实测结论，见 `docs/tasks/issue-67.md` §10.6-51）**：该内部状态**不可由公共 API
    /// 构造** —— `feed` 的不变式是「`header_len == 0` ⟹ `payload_target == 0` 且 payload 为空」，
    /// 故合取项第二侧在公共路径上恒真（其 False 侧计数值实测恒为 `0`，证据见 §5.8-B-⑧）。
    /// 本用例因此是**白盒**防御性守卫测试（直接构造内部状态）；公共路径侧的等价断言见
    /// `tc_t1_6_truncated_frame`（半 length / 半 payload / 补齐后正常解出三向对照）。
    #[test]
    fn tc_t1_6_finish_guard_is_decisive_for_inconsistent_internal_state() {
        // ① 内部状态不一致（表象"空闲"但 payload 未齐）⇒ 合取项第二侧为 false ⇒ 必须判截断
        let mut inconsistent = FrameDecoder::new();
        inconsistent.header_len = 0;
        inconsistent.payload = vec![0x08, 0x01];
        inconsistent.payload_target = 4;
        assert!(
            !inconsistent.is_idle(),
            "内部状态不一致（header_len=0 而 payload 未齐）⇒ is_idle() 必须为 false"
        );
        assert_eq!(
            inconsistent.finish(),
            Err(FrameError::TruncatedFrame),
            "防御性守卫必须收口为 TRUNCATED_FRAME"
        );
        assert!(
            inconsistent.poisoned.is_some(),
            "守卫命中 ⇒ 解码器必须终止（其后不再有第二态）"
        );
        assert_eq!(
            inconsistent.finish(),
            Err(FrameError::TruncatedFrame),
            "终止后返回同一错误"
        );

        // ② 对照：真正空闲（header_len == 0 且 payload.len() == payload_target）⇒ `Ok(())`
        let mut idle = FrameDecoder::new();
        idle.header_len = 0;
        idle.payload_target = 0;
        assert!(idle.is_idle(), "空闲态 ⇒ is_idle() 必须为 true");
        assert_eq!(idle.finish(), Ok(()), "空闲不是截断");
    }

    /// **§4.2.2 闭合枚举（AC-3 配套）**：恰 7 变体、名称/IDL 码双射、致命列逐条；
    /// 穷尽 `match` 由模块级 `#![deny(clippy::wildcard_enum_match_arm)]` 在编译期保证。
    #[test]
    fn tc_t1_5_closed_error_code_enum_and_fatality() {
        // 7 变体 = 全集（无 UNSPECIFIED 第三态）
        assert_eq!(FrameError::ALL.len(), 7, "§4.2.2 错误码恰 7 个");
        assert_eq!(
            FrameError::ALL.map(|err| err.as_str()),
            [
                "EMPTY_FRAME",
                "FRAME_TOO_LARGE",
                "TRUNCATED_FRAME",
                "DECODE_ERROR",
                "PROTOCOL_VERSION_MALFORMED",
                "PROTOCOL_VERSION_MISMATCH",
                "UNSUPPORTED",
            ]
        );
        // 与 IDL `ErrorCode` 双射：编号 0..=6 逐一相等、名称逐一相等
        for (index, err) in FrameError::ALL.iter().enumerate() {
            assert_eq!(err.error_code() as i32, index as i32, "{err:?} 编号错位");
            assert_eq!(
                crate::error_code_name(err.error_code()),
                err.as_str(),
                "{err:?} 与 IDL 名称不一致"
            );
            assert_eq!(err.to_string(), err.as_str(), "Display 应为协议名");
        }
        // §4.2.2「致命」列：致命 5 / 非致命 2（非致命 ⇒ 连接可继续）
        let fatal: Vec<&str> = FrameError::ALL
            .iter()
            .filter(|err| err.is_fatal())
            .map(FrameError::as_str)
            .collect();
        assert_eq!(
            fatal,
            [
                "EMPTY_FRAME",
                "FRAME_TOO_LARGE",
                "TRUNCATED_FRAME",
                "PROTOCOL_VERSION_MALFORMED",
                "PROTOCOL_VERSION_MISMATCH",
            ]
        );
        let non_fatal: Vec<&str> = FrameError::ALL
            .iter()
            .filter(|err| !err.is_fatal())
            .map(FrameError::as_str)
            .collect();
        assert_eq!(non_fatal, ["DECODE_ERROR", "UNSUPPORTED"]);
    }

    /// **§4.2.2「非致命」语义（AC-3 配套）**：`DECODE_ERROR` 只影响该帧 ⇒ 字节流不错位，
    /// 其后帧继续解出、连接可继续（含逐字节分片路径）。
    #[test]
    fn tc_t1_3_decode_error_is_non_fatal_and_stream_stays_aligned() {
        let frames = sample_frames();
        let (first, second) = (&frames[0], &frames[2]);
        // 非法 payload（length=2，内容 `0xff 0xff` = 非法 tag/varint 截断）
        let bad_frame = [0x00, 0x00, 0x00, 0x02, 0xff, 0xff];
        let mut stream = Vec::new();
        stream.extend_from_slice(&encode(first));
        stream.extend_from_slice(&bad_frame);
        stream.extend_from_slice(&encode(second));

        let expected: Vec<FrameOutcome> = vec![
            Ok(first.clone()),
            Err(FrameError::DecodeError),
            Ok(second.clone()),
        ];

        // 一次性喂入（粘包 + 中间一帧坏载荷）
        let mut decoder = FrameDecoder::new();
        assert_eq!(decoder.feed(&stream), expected, "非致命错误不得中断其后帧");
        assert_eq!(decoder.finish(), Ok(()), "非致命错误不得终止解码器");
        assert!(!FrameError::DecodeError.is_fatal());

        // 逐字节喂入：同一结论（对齐性质与分片无关）
        let mut decoder = FrameDecoder::new();
        let mut outcomes = Vec::new();
        for byte in &stream {
            outcomes.extend(decoder.feed(std::slice::from_ref(byte)));
        }
        assert_eq!(outcomes, expected);
        assert_eq!(decoder.finish(), Ok(()));
    }

    /// **§4.2.2 致命语义（AC-3 配套）**：致命错误**终止**解码器；此前的帧结果仍按期返回。
    #[test]
    fn tc_t1_5_fatal_error_is_terminal() {
        let frame = &sample_frames()[0];
        let mut stream = Vec::new();
        stream.extend_from_slice(&encode(frame));
        stream.extend_from_slice(&0u32.to_be_bytes()); // 零长帧 ⇒ 致命

        let mut decoder = FrameDecoder::new();
        let expected: Vec<FrameOutcome> = vec![Ok(frame.clone()), Err(FrameError::EmptyFrame)];
        assert_eq!(
            decoder.feed(&stream),
            expected,
            "致命前的帧结果必须按期返回"
        );
        // 终止：同一错误、不再消费输入
        let repeated: Vec<FrameOutcome> = vec![Err(FrameError::EmptyFrame)];
        assert_eq!(decoder.feed(&encode(frame)), repeated);
        assert_eq!(decoder.finish(), Err(FrameError::EmptyFrame));
    }
}
