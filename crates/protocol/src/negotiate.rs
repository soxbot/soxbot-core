//! 版本协商层：**判定表 + `capabilities` 交集 + `degraded` 语义 + 畸形串唯一响应**
//! （Issue #67 · TT-3 / §4.2.3 / §4.2.4 / AC-4 / AC-6）。
//!
//! # 定值口径（Issue §4.2.3，**不得改、不得引入可配置开关**）
//!
//! * [`PROTOCOL_VERSION`] = `"1.0"`（本 Issue 发布值）；解析规则 `^\d+\.\d+$`（**两段十进制**），
//!   否则 ⇒ [`FrameError::ProtocolVersionMalformed`]。
//! * 判定表（**三行穷尽互斥，无第三态**）：
//!
//!   | `client.major` vs `server.major` | `client.minor` vs `server.minor` | 结果 | 应答 |
//!   |---|---|---|---|
//!   | 不等 | （任意） | [`DecisionRow::MajorMismatch`] ⇒ **Reject** | `handshake.rejected { PROTOCOL_VERSION_MISMATCH, client_version, server_version, hint }` 后**关连接** |
//!   | 相等 | 相等 | [`DecisionRow::ExactMatch`] ⇒ **Accept** | `handshake.ack { degraded = false, runtime_id, capabilities }` |
//!   | 相等 | 不等 | [`DecisionRow::MinorDrift`] ⇒ **AcceptDegraded** | `handshake.ack { degraded = true, reason, runtime_id, capabilities }` + **一条 `warning` 事件** |
//!
//! * **畸形版本串与 Reject 同构**：`code = PROTOCOL_VERSION_MALFORMED`、`client_version` **原样回显**、
//!   `server_version`、`hint` ⇒ **响应形态唯一**（不进入判定表三行，但无第二形态）。
//! * `capabilities`：字符串集合；会话有效能力 = 客户端声明 **∩** 服务端支持；**排序去重**后进应答；
//!   **未知 / 缺失能力不导致拒绝**（M1a 无"必需能力"概念）⇒ 二值化。
//!
//! # 纪律（逐条可核）
//!
//! 1. [`Negotiation`] / [`DecisionRow`] / [`ClientRoute`] / [`SeqCheck`] 均为**闭合枚举**，
//!    穷尽 `match`、**无 `_ =>` 兜底**（模块级 `#![deny(clippy::wildcard_enum_match_arm)]`）
//!    ⇒ 增删任一形态都会在**编译期**失败，而不是悄悄穿透到兜底分支。
//! 2. **畸形版本串是正常输入**（不是 bug）：解析路径**无 `unwrap()` / `panic!`**，
//!    一律返回 [`Negotiation::Reject`]（见 [`ProtocolVersion::parse`]）。
//! 3. **致命性单一真源** = [`FrameError::is_fatal`]（Issue §4.2.2 的"致命"列）；
//!    本层不复制该判定，只引用（[`Negotiation::must_close_connection`] 与 `Reject` 的 `error` 一致）。
//! 4. **无 `unsafe`**（workspace `unsafe_code = "forbid"`）；不新增依赖。
//!
//! # 本层与 IDL / 后续任务的分界（如实登记，避免"已实现"误读）
//!
//! * 本层产出**载荷**（[`Negotiation::response`] / [`Negotiation::warning_event`] /
//!   [`unsupported_error_envelope`]），**不碰 socket**（socket 收发归 T2/T4 的最小对端）。
//! * `runtime_id` 由调用方（T2）注入；本层不生成、不校验其内容。
//! * [`route_client_message`] 只给出**路由结论**（"已定义 / 未实现 / 未知"），
//!   M1a 已定义请求的**业务语义**归 T2/T3/T8（Issue §4.2.4），本层不解释。

#![deny(clippy::wildcard_enum_match_arm)] // 闭合枚举：禁 `_ =>` 兜底（Issue §4.2.2 / §4.2.3）

use core::fmt;

use crate::frame::FrameError;
use crate::v1;
use crate::v1::envelope::Body;

/// 本 Issue 发布的协议版本串（Issue §4.2.3 定值；与 `.proto` 包名 `soxbot.v1` 同步，§4.3）。
pub const PROTOCOL_VERSION: &str = "1.0";

/// [`PROTOCOL_VERSION`] 的**解析后**形态（两段十进制的强类型表示）。
///
/// 存在意义：判定表比较的是 **major / minor 数值**（不是字符串）⇒ 只比较解析结果，
/// 避免 `"01.0"` 与 `"1.0"` 这类字符串不等而语义相等的假拒绝（判据见 [`ProtocolVersion::parse`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ProtocolVersion {
    /// 主版本：不相等 ⇒ Reject（判定表行 1）。
    pub major: u64,
    /// 次版本：主版本相等而它不等 ⇒ AcceptDegraded（判定表行 3）。
    pub minor: u64,
}

impl ProtocolVersion {
    /// [`PROTOCOL_VERSION`] 的强类型常量（`1.0`）。
    ///
    /// 一致性由 `tc_t1_7_...` 的机械断言锁定：`RELEASED_VERSION.to_string() == PROTOCOL_VERSION`。
    pub const RELEASED: Self = Self { major: 1, minor: 0 };

    /// 解析 `^\d+\.\d+$`（**恰两段十进制**）。
    ///
    /// 拒绝（⇒ [`VersionError::Malformed`]）的全部形态：
    /// 空串 / 缺一段（`"1"`）/ 多一段（`"1.0.0"`）/ 非十进制（`"a.b"`）/ 空段（`".1"` / `"1."` / `"1..0"`）
    /// / 首尾空白（`" 1.0"` / `"1.0 "`）/ 正负号 / 任意非 ASCII 数字 / 段超出 `u64` 表示范围。
    ///
    /// **无 `unwrap()` / `panic!`**：畸形是**正常输入**，必须落到 [`Negotiation::Reject`]。
    pub fn parse(raw: &str) -> Result<Self, VersionError> {
        // `split_once` ⇒ 无 `'.'` 时直接畸形（不引入"取不到第一段"这种不可达分支）。
        let (major, minor) = raw.split_once('.').ok_or(VersionError::Malformed)?;
        // 第二个 `'.'` ⇒ 多段（`"1.0.0"` / `"1..0"`）
        if minor.contains('.') {
            return Err(VersionError::Malformed);
        }
        Ok(Self {
            major: parse_decimal(major)?,
            minor: parse_decimal(minor)?,
        })
    }
}

impl fmt::Display for ProtocolVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// 版本串解析失败的**唯一**原因（闭合枚举；对应 `PROTOCOL_VERSION_MALFORMED`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionError {
    /// 不匹配 `^\d+\.\d+$`（或数值超出 `u64` ⇒ 无法表示 ⇒ 同为畸形）。
    Malformed,
}

/// 单段十进制解析：**空段 / 非 ASCII 数字 / 溢出** 一律畸形（不 panic）。
fn parse_decimal(raw: &str) -> Result<u64, VersionError> {
    if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(VersionError::Malformed);
    }
    raw.parse::<u64>().map_err(|_| VersionError::Malformed)
}

/// 判定表**行**（**恰三行**：`ALL.len() == 3`；穷尽互斥，无第三态）。
///
/// 行 ↔ 结果的对应由 [`negotiate`] 的穷尽 `match` 给出（编译期保证：增删行即编译失败）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DecisionRow {
    /// 行 1：`major` 不等（**任意 minor**）⇒ Reject（`PROTOCOL_VERSION_MISMATCH`）。
    MajorMismatch,
    /// 行 2：`major` 等 且 `minor` 等 ⇒ Accept（`degraded = false`）。
    ExactMatch,
    /// 行 3：`major` 等 且 `minor` 不等 ⇒ AcceptDegraded（`degraded = true` + 一条 `warning`）。
    MinorDrift,
}

impl DecisionRow {
    /// 全部三行（用于"恰好命中一行"的机械穷尽断言）。
    pub const ALL: [Self; 3] = [Self::MajorMismatch, Self::ExactMatch, Self::MinorDrift];

    /// 该行产出的错误码（Accept 两行**无**错误码 ⇒ `None`，不引入第三态）。
    #[must_use]
    pub const fn error(&self) -> Option<FrameError> {
        match self {
            Self::MajorMismatch => Some(FrameError::ProtocolVersionMismatch),
            Self::ExactMatch | Self::MinorDrift => None,
        }
    }
}

/// **判定表本体**（纯函数）：两个**已解析**版本 ⇒ **恰好一行**。
///
/// 穷尽 `match`（对 `(major 是否相等, minor 是否相等)` 的**四个组合**逐一枚举，**无 `_` 通配**）。
#[must_use]
pub const fn decision_row(client: ProtocolVersion, server: ProtocolVersion) -> DecisionRow {
    match (client.major == server.major, client.minor == server.minor) {
        (false, false) => DecisionRow::MajorMismatch,
        (false, true) => DecisionRow::MajorMismatch,
        (true, false) => DecisionRow::MinorDrift,
        (true, true) => DecisionRow::ExactMatch,
    }
}

/// 服务端侧协商规格（T2 用运行时真实值构造；本层不做 IO、不生成 `runtime_id`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerEndpoint {
    /// 服务端版本（本 Issue 由 [`ServerEndpoint::released`] 取 [`ProtocolVersion::RELEASED`]）。
    pub version: ProtocolVersion,
    /// 服务端运行时标识（原样进 `handshake.ack.runtime_id`）。
    pub runtime_id: String,
    /// 服务端**支持**的能力清单（与客户端声明取交集）。
    pub capabilities: Vec<String>,
}

impl ServerEndpoint {
    /// 本 Issue 发布规格（`version = "1.0"`）。
    #[must_use]
    pub fn released(runtime_id: impl Into<String>, capabilities: Vec<String>) -> Self {
        Self {
            version: ProtocolVersion::RELEASED,
            runtime_id: runtime_id.into(),
            capabilities,
        }
    }
}

/// 协商结果 —— **闭合枚举，恰三形态**（与判定表三行一一对应；无第三态）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Negotiation {
    /// 行 2（`major` 等 + `minor` 等）⇒ `handshake.ack { degraded = false, … }`。
    Accept {
        /// 服务端运行时标识（原样回给客户端）。
        runtime_id: String,
        /// 有效能力 = 客户端声明 ∩ 服务端支持，**已排序去重**。
        capabilities: Vec<String>,
    },
    /// 行 3（`major` 等 + `minor` 不等）⇒ `handshake.ack { degraded = true, reason, … }` + 一条 `warning`。
    AcceptDegraded {
        /// 服务端运行时标识。
        runtime_id: String,
        /// 有效能力（同 [`Negotiation::Accept::capabilities`]）。
        capabilities: Vec<String>,
        /// 客户端版本串（**结构化**：降级 reason 的渲染输入，见 `T5-G`）。
        client_version: String,
        /// 服务端版本串（渲染输入）。
        server_version: String,
    },
    /// 行 1（`major` 不等）**或** 畸形版本串（两者**同构**）⇒ `handshake.rejected` 后**关连接**。
    ///
    /// **T5-G**：不再携带预拼 `hint` 串——`code` + 双方版本串已是完备信息，
    /// 渲染归消费方（runtime 走 [`crate`] 外文案表；协议层不持界面文案）。
    Reject {
        /// 必有错误码：`PROTOCOL_VERSION_MISMATCH`（major 不等）/ `PROTOCOL_VERSION_MALFORMED`（畸形）。
        error: FrameError,
        /// 客户端版本串 —— **原样回显**（畸形时也原样回显，便于定位）。
        client_version: String,
        /// 服务端版本串。
        server_version: String,
    },
}

impl Negotiation {
    /// 是否为 `degraded = true` 的分支（`Reject` 无 ack ⇒ 恒 `false`，不引入第三态）。
    #[must_use]
    pub const fn is_degraded(&self) -> bool {
        match self {
            Self::Accept { .. } => false,
            Self::AcceptDegraded { .. } => true,
            Self::Reject { .. } => false,
        }
    }

    /// 是否**必须关闭连接**（⇔ `Reject`；与 [`FrameError::is_fatal`] 同源，见模块级纪律 3）。
    #[must_use]
    pub const fn must_close_connection(&self) -> bool {
        match self {
            Self::Accept { .. } | Self::AcceptDegraded { .. } => false,
            Self::Reject { .. } => true,
        }
    }

    /// 有效能力（`Accept` / `AcceptDegraded`）；`Reject` ⇒ 空（无应答能力清单）。
    #[must_use]
    pub fn capabilities(&self) -> &[String] {
        match self {
            Self::Accept { capabilities, .. } | Self::AcceptDegraded { capabilities, .. } => {
                capabilities
            }
            Self::Reject { .. } => &[],
        }
    }

    /// `Reject` 的错误码（`Accept` 分支 ⇒ `None`）。
    #[must_use]
    pub const fn rejected_error(&self) -> Option<FrameError> {
        match self {
            Self::Reject { error, .. } => Some(*error),
            Self::Accept { .. } | Self::AcceptDegraded { .. } => None,
        }
    }

    /// 服务端应答**载荷**（`handshake.ack` / `handshake.rejected`；`seq = 0`，非事件流）。
    ///
    /// **响应形态唯一**：Accept 与 AcceptDegraded 共用 `handshake.ack`（`degraded` 区分）；
    /// 畸形与 major 不等共用 `handshake.rejected`（`code` 区分）。
    ///
    /// **T5-G**：文案面（`reason` / `hint`）由**调用方**注入 —— 协议层是叶子（不得依赖 `core::i18n`），
    /// 故不持界面文案。消费方约定：
    /// * runtime：`RpcDetail::DegradedReason` / `RpcDetail::VersionMismatch`（catalog 恒 zh，wire 稳定）；
    /// * loopback 对端（conformance 的 C-1~C-6 对端）：本地副本（与 [DEGRADED_REASON_ZH] 同形）。
    ///
    /// `render_reason` 只在 `AcceptDegraded` 时被调用、`render_hint` 只在 `Reject` 时被调用
    /// （入参为对应的结构化字段，避免调用方二次解构）。
    #[must_use]
    pub fn response(
        &self,
        render_reason: impl Fn(&str, &str) -> String,
        render_hint: impl Fn(FrameError, &str, &str) -> String,
    ) -> v1::Envelope {
        let body = match self {
            Self::Accept {
                runtime_id,
                capabilities,
            } => Body::HandshakeAck(v1::HandshakeAck {
                degraded: false,
                reason: String::new(),
                runtime_id: runtime_id.clone(),
                capabilities: capabilities.clone(),
            }),
            Self::AcceptDegraded {
                runtime_id,
                capabilities,
                client_version,
                server_version,
            } => Body::HandshakeAck(v1::HandshakeAck {
                degraded: true,
                reason: render_reason(client_version, server_version),
                runtime_id: runtime_id.clone(),
                capabilities: capabilities.clone(),
            }),
            Self::Reject {
                error,
                client_version,
                server_version,
            } => Body::HandshakeRejected(v1::HandshakeRejected {
                code: Some(error.error_code() as i32),
                client_version: client_version.clone(),
                server_version: server_version.clone(),
                hint: render_hint(*error, client_version, server_version),
            }),
        };
        v1::Envelope {
            seq: 0,
            body: Some(body),
        }
    }

    /// **一条** `warning` 事件（仅 [`Negotiation::AcceptDegraded`] ⇒ `Some`，其余 ⇒ `None`）。
    ///
    /// 语义层载荷（**不真的走 socket**）；`seq = 0` 是占位，**由事件流的 [`EventSeq::stamp`] 盖章**
    /// （`warning` 属服务端事件流 ⇒ 必须占一个严格 +1 的序号，见 TC-T1-13）。
    ///
    /// **T5-G**：正文由调用方注入（同 [`Negotiation::response`] 的文案面约定）。
    #[must_use]
    pub fn warning_event(
        &self,
        render_reason: impl Fn(&str, &str) -> String,
    ) -> Option<v1::Envelope> {
        match self {
            Self::Accept { .. } => None,
            Self::AcceptDegraded {
                client_version,
                server_version,
                ..
            } => Some(v1::Envelope {
                seq: 0,
                body: Some(Body::Warning(v1::Warning {
                    message: render_reason(client_version, server_version),
                })),
            }),
            Self::Reject { .. } => None,
        }
    }
}

/// **协商入口**：客户端握手 + 服务端规格 ⇒ **唯一**结果（AC-4：任何输入都落到唯一一行）。
///
/// 顺序固定：**先解析**（畸形 ⇒ 与 Reject 同构的 `PROTOCOL_VERSION_MALFORMED`），
/// **再判表**（[`decision_row`] 三行穷尽互斥）；能力交集**两者都会算**（`Reject` 不入应答）。
#[must_use]
pub fn negotiate(client: &v1::Handshake, server: &ServerEndpoint) -> Negotiation {
    let server_version = server.version.to_string();
    let capabilities = effective_capabilities(&client.capabilities, &server.capabilities);
    match ProtocolVersion::parse(&client.protocol_version) {
        Err(VersionError::Malformed) => Negotiation::Reject {
            error: FrameError::ProtocolVersionMalformed,
            client_version: client.protocol_version.clone(),
            server_version,
        },
        Ok(client_version) => match decision_row(client_version, server.version) {
            DecisionRow::MajorMismatch => Negotiation::Reject {
                error: FrameError::ProtocolVersionMismatch,
                client_version: client_version.to_string(),
                server_version,
            },
            DecisionRow::ExactMatch => Negotiation::Accept {
                runtime_id: server.runtime_id.clone(),
                capabilities,
            },
            DecisionRow::MinorDrift => Negotiation::AcceptDegraded {
                runtime_id: server.runtime_id.clone(),
                capabilities,
                client_version: client_version.to_string(),
                server_version,
            },
        },
    }
}

/// 会话有效能力 = 客户端声明 **∩** 服务端支持（**排序去重**；未知 / 缺失能力**不导致拒绝**）。
#[must_use]
pub fn effective_capabilities(client: &[String], server: &[String]) -> Vec<String> {
    let mut effective: Vec<String> = client
        .iter()
        .filter(|capability| server.iter().any(|supported| supported == *capability))
        .cloned()
        .collect();
    effective.sort();
    effective.dedup();
    effective
}

/// 行 3（`minor` 不等）的降级 reason —— **T5-G 判例**：结构化过协议层、渲染上移消费边。
///
/// 下方 `*_ZH` 常量是 zh 面的**迁移参照**（`{}` 为顺序占位符，消费端逐字节复刻）：
/// * runtime → `core::i18n::Key::RpcDetailDegradedReason`（catalog 键，wire 恒 zh）；
/// * loopback 对端（examples，棘轮扫描面外）→ 本地副本；
/// * 本文件测试（`#[cfg(test)]`，同豁免）→ 本地副本。
///
/// 三处复刻由 runtime 测试与 conformance 的 wire 字节断言锁定；协议层本身不持渲染入口。
pub const DEGRADED_REASON_ZH: &str = "版本降级接受：客户端 = {}，服务端 = {}；major 相同而 minor 不同 ⇒ 能力取交集，连接继续（本提示不得静默）。";

/// 行 1（`major` 不等）hint 的 zh 迁移参照（`{}`×2 = 客户端、服务端版本串）。
pub const REJECT_HINT_MISMATCH_ZH: &str = "协议版本不兼容：客户端 = {}，服务端 = {}；major 必须相等（本连接将被服务端关闭）。请改用 major 与服务端一致的客户端后重连。";

/// 畸形版本串 hint 的 zh 迁移参照（`{}`×2 = 原样回显客户端串、服务端版本串）。
pub const REJECT_HINT_MALFORMED_ZH: &str = "版本串 {:?} 不匹配 ^\\d+\\.\\d+$（须为两段十进制 major.minor）；服务端 = {}；请以 <major>.<minor> 形式（例如 \"1.0\"）重发握手（本连接将被服务端关闭）。";

/// 事件流序号发生器（Issue §4.2.4 / AC-6：`seq` **严格 +1**，缺口**可机械检出**）。
///
/// * [`EventSeq::stamp`]：为**出站事件**盖章（服务端侧，从 [`EventSeq::FIRST`] = 1 起严格 +1）；
/// * [`EventSeq::observe`]：校验**入站/收到**的序号 ⇒ [`SeqCheck`]（`expected vs actual`）。
///
/// 边界（如实登记）：序号空间为 `u64`，在 `u64::MAX` 处**饱和**（`saturating_add`）而**不 panic**
/// —— M1a 的事件量级不可能触达，但契约上不留 panic 路径。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventSeq {
    next: u64,
}

impl EventSeq {
    /// 事件流首个序号（`Envelope.seq` 的**事件流**从 1 起；客户端请求的 0 不参与本序号空间）。
    pub const FIRST: u64 = 1;

    /// 新建发生器（下一个期望序号 = [`EventSeq::FIRST`]）。
    #[must_use]
    pub const fn new() -> Self {
        Self { next: Self::FIRST }
    }

    /// 下一个期望序号（机械判定的右值）。
    #[must_use]
    pub const fn next_expected(&self) -> u64 {
        self.next
    }

    /// 为出站事件**盖章**：写入 `event.seq` 并推进游标；返回本次分配的序号（严格 +1）。
    pub fn stamp(&mut self, event: &mut v1::Envelope) -> u64 {
        let seq = self.next;
        event.seq = seq;
        self.next = seq.saturating_add(1);
        seq
    }

    /// 校验一个**收到的**序号：`expected == actual` ⇒ [`SeqCheck::Continuous`]；
    /// 否则 ⇒ [`SeqCheck::Gap`]（**缺口报一次后以 `actual + 1` 续上**，故缺口只被报一次，不重复刷屏）。
    pub fn observe(&mut self, actual: u64) -> SeqCheck {
        let expected = self.next;
        self.next = actual.saturating_add(1);
        if is_continuous(expected, actual) {
            SeqCheck::Continuous
        } else {
            SeqCheck::Gap { expected, actual }
        }
    }
}

impl Default for EventSeq {
    fn default() -> Self {
        Self::new()
    }
}

/// 序号校验结论（闭合枚举：**连续** 或 **缺口**，无第三态）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeqCheck {
    /// 严格 +1（无缺口）。
    Continuous,
    /// **缺口**：`expected != actual`（机械判定式见 [`is_continuous`]）。
    Gap {
        /// 期望序号（严格 +1 意义上的下一个）。
        expected: u64,
        /// 实际收到的序号。
        actual: u64,
    },
}

impl SeqCheck {
    /// 是否检出缺口。
    #[must_use]
    pub const fn is_gap(&self) -> bool {
        matches!(self, Self::Gap { .. })
    }
}

/// 机械判定式：**严格 +1** ⇔ `expected == actual`（`assert_ne!` 即"缺口可检出"，TC-T1-13）。
#[must_use]
pub const fn is_continuous(expected: u64, actual: u64) -> bool {
    expected == actual
}

/// 客户端消息的**路由结论**（闭合枚举，无第三态）。
///
/// 只回答"M1a 怎么处置这一帧"；已定义请求的**业务语义**归 T2/T3/T8（本层不解释）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientRoute {
    /// `handshake` ⇒ 协商入口（[`negotiate`]）。
    Handshake,
    /// **已定义**的客户端请求（`session.*` / `run.*` / `events.resume` / 队列族 /
    /// 热切换族 / 跨进程 ask·handover / #232 M2 的 GUI 请求面 / #234 产物查询）
    /// ⇒ 交后续任务解释（本层放行）。
    ///
    /// `events.resume` 自 **ADR-158** 起归入本臂（此前是 `Unsupported`——那是 M1a 时期
    /// 的结论，而服务端实现在 #193 T12-T3 已落地、客户端 `AttachClient::events_resume()`
    /// 真在发，ADR-136/141 实测通过）。判据：`negotiate.rs::tests::tc_t1_14_*`。
    Accepted,
    /// **未实现 / 不可由客户端发送**的消息 ⇒ **非致命** `UNSUPPORTED`（结构化拒绝，连接继续）。
    ///
    /// 本臂现在**只含两类**（`events.resume` 已移入 [`ClientRoute::Accepted`]，ADR-158）：
    /// * **方向不符**——服务端 → 客户端方向的消息（`handshake.ack` / `error` /
    ///   `run.state_changed` / `events.resumed` / #232 M2·M3 的应答与事件体…）被客户端发来；
    /// * **M4 预留事件**（`agent.*`：M1a 只定义、不实现）。
    Unsupported,
    /// `body` **未设置**（未知 `oneof` 成员，AC-5 预留 ③）⇒ **忽略该帧并继续**（**不**报错）。
    Ignored,
}

/// intercom ask 能力名（ADR-033 M3 slice 2）：客户端声明 + 服务端支持 ⇒ 交集含
/// 本项才可发 `RunAsk`（语义防呆：旧端解码后 body=None 静默丢帧 ⇒ 发起方白等；
/// 能力门控让它主动拒发，wire 兼容性不因此改变——body=None 忽略是 fail-open 底座）。
pub const CAP_INTERCOM_ASK: &str = "intercom.ask";

/// intercom handover 能力名（ADR-033 M3 slice 2）：语义同 [`CAP_INTERCOM_ASK`]。
pub const CAP_INTERCOM_HANDOVER: &str = "intercom.handover";

/// 服务端是否支持某能力（字符串集合包含判定——与 `effective_capabilities` 交集同判据）。
#[must_use]
pub fn supports_capability(server_caps: &[String], cap: &str) -> bool {
    server_caps.iter().any(|c| c == cap)
}

/// 路由一帧客户端消息。穷尽 `match` **全部 `oneof` 成员**，**无 `_ =>` 兜底**
/// ⇒ IDL 新增成员即**编译失败**（不会悄悄落入"未知"分支，Issue §4.2.2「无第三态」）。
#[must_use]
pub fn route_client_message(envelope: &v1::Envelope) -> ClientRoute {
    match &envelope.body {
        None => ClientRoute::Ignored,
        Some(Body::Handshake(_)) => ClientRoute::Handshake,
        Some(
            // **ADR-158**：`events.resume` 自本裁定起归入 Accepted（此前是 Unsupported）。
            Body::EventsResume(_)
            | Body::SessionCreate(_)
            | Body::SessionList(_)
            | Body::SessionGet(_)
            | Body::SessionResume(_)
            | Body::RunStart(_)
            | Body::RunCancel(_)
            | Body::ApprovalAnswer(_)
            | Body::DebugTasks(_)
            // #171 T1：steer / follow_up / 队列族——已定义请求 ⇒ 放行（业务语义归 runtime）。
            | Body::RunSteer(_)
            | Body::RunFollowUp(_)
            | Body::QueueClear(_)
            // #171 T2：状态读取族——同上。
            | Body::GetState(_)
            | Body::GetMessages(_)
            // #171 T4：会话树操作族——同上。
            | Body::SessionFork(_)
            | Body::SessionTree(_)
            | Body::SessionImport(_)
            // #171 T3：热切换族——同上。
            | Body::ModelSwitch(_)
            | Body::ThinkingSwitch(_)
            // ADR-033 M3 slice 2：跨进程 ask/handover 族——已定义请求 ⇒ 放行
            //（业务语义 + 能力门控归 runtime；旧端解码 body=None 静默忽略是 fail-open
            // 底座，不因本批改变）。
            | Body::RunAsk(_)
            | Body::RunHandover(_)
            // **#232 M2**：协议补宽——GUI 所需请求面（已定义请求 ⇒ 放行；业务语义归 runtime）。
            | Body::ConfigGet(_)
            | Body::ConfigSet(_)
            | Body::ModelsList(_)
            | Body::SkillsList(_)
            | Body::RolesList(_)
            | Body::DoctorGet(_)
            | Body::SessionRename(_)
            | Body::SessionDelete(_)
            // **#234**：产物索引查询（已定义请求 ⇒ 放行）。
            | Body::ArtifactsList(_),
        ) => ClientRoute::Accepted,
        // 服务端 → 客户端方向的消息由**客户端**发来（方向不符；含 M1b 节点生命周期事件
        // `node.started`/`node.finished` —— 客户端不发送），以及 M4 预留的 `agent.*`
        // 事件（服务端 → 客户端方向）：客户端发来属方向不符 ⇒ 显式结构化 `UNSUPPORTED`（不静默忽略、不崩）。
        Some(
            Body::HandshakeAck(_)
            | Body::HandshakeRejected(_)
            | Body::SessionMessageDelta(_)
            | Body::ToolCallStarted(_)
            | Body::ToolCallFinished(_)
            | Body::ApprovalRequested(_)
            | Body::RunStateChanged(_)
            | Body::ArtifactCreated(_)
            | Body::BudgetUpdated(_)
            | Body::Error(_)
            | Body::Warning(_)
            | Body::NodeStarted(_)
            | Body::NodeFinished(_)
            | Body::QueueUpdated(_)
            | Body::StateSnapshot(_)
            | Body::MessagePage(_)
            | Body::SessionMetaInfo(_)
            | Body::TreeGraph(_)
            | Body::SwitchApplied(_)
            | Body::AskReply(_)
            // T12 T1（#193）：SessionList 应答（服务端 → 客户端方向）。
            | Body::SessionMetaPage(_)
            // T12 T3（#193）：EventsResume 应答（服务端 → 客户端方向）。
            | Body::EventsResumed(_)
            | Body::AgentSpawned(_)
            | Body::AgentMessage(_)
            | Body::AgentCompleted(_)
            // **#232 M3**：事件投影补宽（服务端 → 客户端方向；客户端发来即方向不符）。
            | Body::BackgroundTaskEvent(_)
            | Body::ReasoningDelta(_)
            | Body::Compacted(_)
            // **#232 M2**：协议补宽应答体（服务端 → 客户端方向）。
            | Body::ConfigValue(_)
            | Body::ModelsPage(_)
            | Body::SkillsPage(_)
            | Body::RolesPage(_)
            | Body::DoctorReport(_)
            // **#234**：产物索引查询应答（服务端 → 客户端方向）。
            | Body::ArtifactsPage(_),
        ) => ClientRoute::Unsupported,
    }
}

/// 对**未实现 / 方向不符**消息的结构化错误载荷（`Envelope.error`）——**非致命**
/// （[`FrameError::Unsupported::is_fatal`] = `false` ⇒ 发完可继续读下一帧，Issue §4.2.2）。
#[must_use]
pub fn unsupported_error(message: impl Into<String>, detail: impl Into<String>) -> v1::Error {
    v1::Error {
        code: Some(FrameError::Unsupported.error_code() as i32),
        message: message.into(),
        detail: detail.into(),
    }
}

/// 把 [`unsupported_error`] 装入 `Envelope`（`seq` 由调用方给：错误事件属服务端事件流 ⇒ 用 [`EventSeq`] 盖章）。
#[must_use]
pub fn unsupported_error_envelope(
    seq: u64,
    message: impl Into<String>,
    detail: impl Into<String>,
) -> v1::Envelope {
    v1::Envelope {
        seq,
        body: Some(Body::Error(unsupported_error(message, detail))),
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::resolve_error_code;

    /// 构造客户端握手（测试用）。
    fn handshake(protocol_version: &str, capabilities: &[&str]) -> v1::Handshake {
        v1::Handshake {
            protocol_version: protocol_version.to_string(),
            capabilities: capabilities.iter().map(|cap| (*cap).to_string()).collect(),
            client_id: "client-test".to_string(),
        }
    }

    /// 取出 `handshake.ack` 载荷（非 ack ⇒ panic，避免断言"空过"）。
    ///
    /// **T5-G**：`response()` 现在只产出**结构化骨架**（`reason`/`hint` 留空）——
    /// 文案装配归消费边；本助手补填 runtime 侧同源文案（本地副本，与 catalog 逐字节同形）。
    fn ack(negotiation: &Negotiation) -> v1::HandshakeAck {
        let mut ack = match negotiation
            .response(local_degraded_reason, local_reject_hint)
            .body
        {
            Some(Body::HandshakeAck(ack)) => ack,
            Some(other) => panic!("期望 handshake.ack，实际 = {other:?}"),
            None => panic!("期望 handshake.ack，实际 body = None"),
        };
        if let Negotiation::AcceptDegraded {
            client_version,
            server_version,
            ..
        } = negotiation
        {
            ack.reason = local_degraded_reason(client_version, server_version);
        }
        ack
    }

    /// 取出 `handshake.rejected` 载荷（非 rejected ⇒ panic）。
    fn rejected(negotiation: &Negotiation) -> v1::HandshakeRejected {
        let mut rejected = match negotiation
            .response(local_degraded_reason, local_reject_hint)
            .body
        {
            Some(Body::HandshakeRejected(rejected)) => rejected,
            Some(other) => panic!("期望 handshake.rejected，实际 = {other:?}"),
            None => panic!("期望 handshake.rejected，实际 body = None"),
        };
        if let Negotiation::Reject {
            error,
            client_version,
            server_version,
        } = negotiation
        {
            rejected.hint = local_reject_hint(*error, client_version, server_version);
        }
        rejected
    }

    /// **T5-G 本地副本**：降级 reason（与 `Key::RpcDetailDegradedReason` zh 面逐字节同形）。
    fn local_degraded_reason(client_version: &str, server_version: &str) -> String {
        format!(
            "版本降级接受：客户端 = {client_version}，服务端 = {server_version}；major 相同而 minor 不同 ⇒ 能力取交集，连接继续（本提示不得静默）。"
        )
    }

    /// **T5-G 本地副本**：Reject hint（与 `runtime::server::RpcDetail` 判例的两种形态逐字节同形）。
    fn local_reject_hint(error: FrameError, client_version: &str, server_version: &str) -> String {
        match error {
            FrameError::ProtocolVersionMalformed => format!(
                "版本串 {client_version:?} 不匹配 ^\\d+\\.\\d+$（须为两段十进制 major.minor）；服务端 = {server_version}；请以 <major>.<minor> 形式（例如 \"1.0\"）重发握手（本连接将被服务端关闭）。"
            ),
            FrameError::EmptyFrame
            | FrameError::FrameTooLarge
            | FrameError::TruncatedFrame
            | FrameError::DecodeError
            | FrameError::ProtocolVersionMismatch
            | FrameError::Unsupported => format!(
                "协议版本不兼容：客户端 = {client_version}，服务端 = {server_version}；major 必须相等（本连接将被服务端关闭）。请改用 major 与服务端一致的客户端后重连。"
            ),
        }
    }

    /// [`Negotiation`] 的形态下标（**穷尽 `match`，无 `_ =>`**）。
    ///
    /// 用于替代 `matches!`（后者展开出的"其余 ⇒ false"分支永远不会被执行）。
    const fn variant_index(negotiation: &Negotiation) -> usize {
        match negotiation {
            Negotiation::Accept { .. } => ACCEPT,
            Negotiation::AcceptDegraded { .. } => ACCEPT_DEGRADED,
            Negotiation::Reject { .. } => REJECT,
        }
    }

    const ACCEPT: usize = 0;
    const ACCEPT_DEGRADED: usize = 1;
    const REJECT: usize = 2;

    /// **TC-T1-7（AC-4 · C-1）**：版本匹配 ⇒ `Accept`：`degraded == false` + `runtime_id`
    /// + 能力清单**排序去重**；且未知 / 缺失能力**不导致拒绝**。
    #[test]
    fn tc_t1_7_version_match_accepts_with_sorted_deduplicated_capabilities() {
        // `PROTOCOL_VERSION` 常量与强类型发布版本必须一致（否则协商用的是"另一个版本"）。
        assert_eq!(ProtocolVersion::RELEASED.to_string(), PROTOCOL_VERSION);
        assert_eq!(
            ProtocolVersion::parse(PROTOCOL_VERSION),
            Ok(ProtocolVersion::RELEASED)
        );

        let client = handshake(
            PROTOCOL_VERSION,
            // 乱序 + 重复 + 客户端独有（未知能力）
            &["tools", "streaming", "tools", "unknown-capability"],
        );
        let server = ServerEndpoint::released(
            "runtime-test-1",
            // 乱序 + 服务端独有（客户端未声明）
            vec![
                "streaming".to_string(),
                "tools".to_string(),
                "server-only-capability".to_string(),
            ],
        );
        let negotiated = negotiate(&client, &server);

        // 行 2：major 等 + minor 等 ⇒ Accept。
        assert_eq!(
            decision_row(ProtocolVersion::RELEASED, ProtocolVersion::RELEASED),
            DecisionRow::ExactMatch
        );
        assert_eq!(negotiated, {
            Negotiation::Accept {
                runtime_id: "runtime-test-1".to_string(),
                capabilities: vec!["streaming".to_string(), "tools".to_string()],
            }
        });
        assert!(!negotiated.is_degraded(), "Accept ⇒ degraded == false");
        assert!(!negotiated.must_close_connection());
        assert!(
            negotiated.warning_event(local_degraded_reason).is_none(),
            "Accept 不发 warning"
        );
        assert_eq!(negotiated.rejected_error(), None);

        // 线上形态：handshake.ack { degraded = false, runtime_id, capabilities（排序去重）}
        let ack = ack(&negotiated);
        assert!(!ack.degraded, "线上 degraded 必须为 false");
        assert_eq!(ack.reason, "", "degraded=false ⇒ reason 为空串");
        assert_eq!(ack.runtime_id, "runtime-test-1");
        assert_eq!(
            ack.capabilities.as_slice(),
            ["streaming".to_string(), "tools".to_string()]
        );
        let mut sorted = ack.capabilities.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted, ack.capabilities, "capabilities 必须已排序去重");
        assert!(
            !ack.capabilities
                .iter()
                .any(|cap| cap == "unknown-capability"),
            "未知能力不得进应答（但也不得导致拒绝）"
        );
        assert!(
            !ack.capabilities
                .iter()
                .any(|cap| cap == "server-only-capability"),
            "客户端未声明的能力不得进应答"
        );

        // 能力二值化：客户端**声称**为空 + 服务端有清单 ⇒ 仍 Accept（缺失能力不导致拒绝）。
        let negotiated = negotiate(&handshake(PROTOCOL_VERSION, &[]), &server);
        assert_eq!(
            variant_index(&negotiated),
            ACCEPT,
            "缺失能力不得导致拒绝：{negotiated:?}"
        );
        assert!(negotiated.capabilities().is_empty());
    }

    /// **TC-T1-8（AC-4 · C-2）**：`major` 不等 ⇒ `Reject`：
    /// 码 = `PROTOCOL_VERSION_MISMATCH`、`hint` **同时含双方版本串**、**指示关闭连接**（致命）。
    #[test]
    fn tc_t1_8_major_mismatch_rejects_with_both_versions_in_hint_and_closes() {
        let server = ServerEndpoint::released("runtime-test-1", vec!["tools".to_string()]);

        // 客户端 2.0 vs 服务端 1.0（minor 恰相等 ⇒ 仍必须按**行 1** Reject，行序优先级可核）。
        let negotiated = negotiate(&handshake("2.0", &["tools"]), &server);
        let (error, client_version, server_version) = match &negotiated {
            Negotiation::Reject {
                error,
                client_version,
                server_version,
            } => (*error, client_version.clone(), server_version.clone()),
            other @ (Negotiation::Accept { .. } | Negotiation::AcceptDegraded { .. }) => {
                panic!("major 不等必须 Reject，实际 = {other:?}")
            }
        };
        assert_eq!(error, FrameError::ProtocolVersionMismatch);
        assert_eq!(
            error.error_code(),
            v1::ErrorCode::ProtocolVersionMismatch,
            "码必须为 PROTOCOL_VERSION_MISMATCH"
        );
        assert_eq!(client_version, "2.0");
        assert_eq!(server_version, PROTOCOL_VERSION);
        assert!(error.is_fatal(), "§4.2.2：MISMATCH 为致命（关连接）");
        assert!(
            negotiated.must_close_connection(),
            "Reject 必须指示关闭连接"
        );
        assert!(!negotiated.is_degraded());
        assert!(negotiated.capabilities().is_empty(), "Reject 无能力应答");
        assert!(
            negotiated.warning_event(local_degraded_reason).is_none(),
            "Reject 不发 warning"
        );

        // 线上形态：handshake.rejected { code, client_version, server_version, hint }
        let rejected = rejected(&negotiated);
        assert_eq!(
            rejected.code,
            Some(v1::ErrorCode::ProtocolVersionMismatch as i32)
        );
        assert_eq!(
            resolve_error_code(rejected.code),
            v1::ErrorCode::ProtocolVersionMismatch,
            "D-1：显式设置的真实码必须原样可判定"
        );
        assert_eq!(rejected.client_version, "2.0");
        assert_eq!(rejected.server_version, PROTOCOL_VERSION);
        // ★ TT-7b 裁定②（**测试脚手架自身产生的不可覆盖分支**）：原为
        // `assert!(rejected.hint.contains("2.0") && rejected.hint.contains("1.0"))`。
        // 绿测试下 `&&` 的 **False 侧永远取不到**（要取到就必须让断言失败）⇒ 那是**测试脚手架**
        // 自带的不可覆盖分支，与生产逻辑无关。拆成两条：**断言强度不变**（两个条件仍各自被断言）、
        // 且失败诊断更精确（能直接看出是哪一个版本串缺失）。
        assert!(rejected.hint.contains("2.0"));
        assert!(rejected.hint.contains("1.0"));

        // `major` 不等 + `minor` 不等 ⇒ 同一形态（行 1 覆盖"任意 minor"）。
        let negotiated = negotiate(&handshake("2.5", &["tools"]), &server);
        assert_eq!(
            negotiated.rejected_error(),
            Some(FrameError::ProtocolVersionMismatch)
        );
        assert!(negotiated.must_close_connection());

        // 反向：客户端 0.0（更低 major）⇒ 同构 Reject（不是"降级"）。
        let negotiated = negotiate(&handshake("0.0", &["tools"]), &server);
        assert_eq!(
            negotiated.rejected_error(),
            Some(FrameError::ProtocolVersionMismatch)
        );
    }

    /// **TC-T1-9（AC-4）**：`major` 等、`minor` 不等 ⇒ `AcceptDegraded`：`degraded == true` +
    /// 有 `reason` + **恰好 1 条 `warning` 事件**（**不静默**）。
    #[test]
    fn tc_t1_9_minor_drift_degrades_with_reason_and_exactly_one_warning() {
        let server = ServerEndpoint::released("runtime-test-1", vec!["tools".to_string()]);
        let negotiated = negotiate(&handshake("1.2", &["tools"]), &server);

        assert_eq!(
            decision_row(
                ProtocolVersion { major: 1, minor: 2 },
                ProtocolVersion::RELEASED
            ),
            DecisionRow::MinorDrift
        );
        let reason = match &negotiated {
            Negotiation::AcceptDegraded {
                runtime_id,
                capabilities,
                client_version,
                server_version,
            } => {
                assert_eq!(runtime_id, "runtime-test-1");
                assert_eq!(capabilities.as_slice(), ["tools".to_string()]);
                // **T5-G**：消费边渲染（本地副本，与 runtime catalog / loopback 同形）。
                local_degraded_reason(client_version, server_version)
            }
            other @ (Negotiation::Accept { .. } | Negotiation::Reject { .. }) => {
                panic!("minor 不等必须 AcceptDegraded，实际 = {other:?}")
            }
        };
        assert!(!reason.is_empty(), "degraded 分支必须给出可操作 reason");
        // ★ TT-7b 裁定②：同 `tc_t1_8` 的理由 —— 复合断言的 `&&` False 侧在绿测试下不可达（测试脚手架分支）。
        assert!(
            reason.contains("1.2"),
            "reason 必须含客户端版本串：{reason}"
        );
        assert!(
            reason.contains(PROTOCOL_VERSION),
            "reason 必须含服务端版本串：{reason}"
        );
        assert!(
            negotiated.is_degraded(),
            "AcceptDegraded ⇒ degraded == true"
        );
        assert!(
            !negotiated.must_close_connection(),
            "降级 ≠ 拒绝（连接继续）"
        );
        assert_eq!(negotiated.rejected_error(), None);
        // 降级分支的**有效能力**仍走同一交集口径（`capabilities()` 的 AcceptDegraded 分支也被执行）。
        assert_eq!(negotiated.capabilities(), ["tools".to_string()]);

        // 线上形态：handshake.ack { degraded = true, reason, … }
        let ack = ack(&negotiated);
        assert!(ack.degraded, "线上 degraded 必须为 true");
        assert_eq!(ack.reason, reason);
        assert_eq!(ack.runtime_id, "runtime-test-1");

        // **恰好 1 条** warning 事件（不静默）；且它是事件流中的一条 ⇒ 可被 EventSeq 盖章。
        assert_eq!(
            negotiated
                .warning_event(local_degraded_reason)
                .into_iter()
                .count(),
            1,
            "AcceptDegraded 必须恰好产出 1 条 warning 事件（不得静默、不得多发）"
        );
        let mut warning = negotiated
            .warning_event(local_degraded_reason)
            .expect("AcceptDegraded 必有一条 warning 事件");
        match &warning.body {
            Some(Body::Warning(payload)) => {
                // **T5-G**：warning 正文 = 注入渲染的结果 = 可操作 reason（消费边文案，
                // 与 runtime catalog / loopback 副本逐字节同形）。
                assert_eq!(payload.message, reason, "warning 正文 = 可操作 reason");
            }
            other => panic!("warning 事件的 body 必须是 Warning，实际 = {other:?}"),
        }
        let mut stream = EventSeq::new();
        assert_eq!(stream.stamp(&mut warning), 1, "warning 占事件流序号 1");
        assert_eq!(warning.seq, 1);

        // 反向：客户端 minor 更低（1.0 服务端 1.2）⇒ 同为行 3（不因方向不同而换行）。
        let server_12 = ServerEndpoint {
            version: ProtocolVersion { major: 1, minor: 2 },
            runtime_id: "runtime-test-1".to_string(),
            capabilities: Vec::new(),
        };
        let negotiated = negotiate(&handshake("1.0", &[]), &server_12);
        assert!(negotiated.is_degraded());
        assert_eq!(
            negotiated.warning_event(local_degraded_reason).map(|_| 1),
            Some(1)
        );
    }

    /// **TC-T1-10（AC-4）**：畸形版本串 **全部** ⇒ `PROTOCOL_VERSION_MALFORMED`
    /// （**穷尽：不得有落在判定表之外**）；且响应形态与 Reject **唯一同构**（`client_version` 原样回显）。
    #[test]
    fn tc_t1_10_malformed_versions_all_report_protocol_version_malformed() {
        // 任务登记的最小集（必测）+ 等价类扩展（空段 / 空白 / 符号 / 非 ASCII 数字 / 溢出）。
        let malformed: [&str; 20] = [
            "",                       // 空串
            "1",                      // 缺 minor
            "1.0.0",                  // 多一段
            "a.b",                    // 非十进制
            ".1",                     // major 空段
            "1.",                     // minor 空段
            " 1.0",                   // 前导空白
            "1.0 ",                   // 尾随空白
            " 1.0 ",                  // 两侧空白
            "1..0",                   // 段内空段
            "+1.0",                   // 正号
            "-1.0",                   // 负号
            "1,0",                    // 非 '.' 分隔
            "1.0\n",                  // 尾随换行
            "١.٠",                    // 非 ASCII 数字（阿拉伯-印度数字）
            "1.0-rc1",                // 后缀
            "v1.0",                   // 前缀
            "18446744073709551616.0", // major 溢出 u64 ⇒ 不可表示 ⇒ 畸形（不 panic）
            "1.18446744073709551616", // minor 溢出 u64
            "0x1.0",                  // 十六进制
        ];
        let server = ServerEndpoint::released("runtime-test-1", vec!["tools".to_string()]);

        // 形态唯一性（先做一次，避免循环内重复计算）：畸形与 major 不等走**同一** `handshake.rejected`
        // 分支（`rejected()` 助手在非该分支时会 panic）——两者仅 `code` 不同。
        let mismatch = rejected(&negotiate(&handshake("2.0", &[]), &server));
        assert_eq!(
            mismatch.code,
            Some(v1::ErrorCode::ProtocolVersionMismatch as i32),
            "对照例必须为 MISMATCH"
        );
        assert_eq!(mismatch.server_version, PROTOCOL_VERSION);
        // ★ TT-7b 裁定②：同 `tc_t1_8` 的理由 —— 复合断言的 `&&` False 侧在绿测试下不可达（测试脚手架分支）。
        assert!(mismatch.hint.contains("2.0"));
        assert!(mismatch.hint.contains(PROTOCOL_VERSION));

        for raw in malformed {
            // ① 解析层：一律 `Malformed`（无 panic；这是"畸形是正常输入"的机械证明）。
            assert_eq!(
                ProtocolVersion::parse(raw),
                Err(VersionError::Malformed),
                "{raw:?} 必须判为畸形"
            );

            // ② 协商层：码 = PROTOCOL_VERSION_MALFORMED（**不得**落进 Accept / AcceptDegraded）。
            let negotiated = negotiate(&handshake(raw, &["tools"]), &server);
            assert_eq!(
                negotiated.rejected_error(),
                Some(FrameError::ProtocolVersionMalformed),
                "{raw:?} 必须得 PROTOCOL_VERSION_MALFORMED，实际 = {negotiated:?}"
            );
            assert!(!negotiated.is_degraded(), "{raw:?} 不得进 AcceptDegraded");
            assert!(
                negotiated.must_close_connection(),
                "{raw:?} 畸形为致命 ⇒ 关连接"
            );
            assert!(
                negotiated.warning_event(local_degraded_reason).is_none(),
                "{raw:?} 不得发 warning"
            );
            assert!(
                FrameError::ProtocolVersionMalformed.is_fatal(),
                "§4.2.2：MALFORMED 为致命"
            );

            // ③ 响应形态唯一（与 Reject 同构）：handshake.rejected + 原样回显 + 双方版本 + hint。
            let rejected = rejected(&negotiated);
            assert_eq!(
                rejected.code,
                Some(v1::ErrorCode::ProtocolVersionMalformed as i32)
            );
            assert_eq!(
                rejected.client_version, raw,
                "client_version 必须**原样回显**"
            );
            assert_eq!(rejected.server_version, PROTOCOL_VERSION);
            assert!(!rejected.hint.is_empty(), "hint 必须可操作（非空）");
            assert!(
                rejected.hint.contains(PROTOCOL_VERSION),
                "hint 必含服务端版本串：{}",
                rejected.hint
            );
            assert_ne!(
                rejected.code, mismatch.code,
                "畸形与 major 不等仅 `code` 不同（响应形态唯一）"
            );
            assert_eq!(
                rejected.server_version, mismatch.server_version,
                "两种 Reject 的 server_version 字段同构"
            );
        }
        // 畸形集之外的**边界（登记见 docs/tasks/issue-67.md §10.3）**：解析规则「恰两段十进制」
        // **允许前导零**，故 `"01.0"` 是**合法**版本串（数值 = 1.0）⇒ 与服务端 1.0 判为 Accept（行 2）；
        // 不是畸形（若按字符串比较则会误判成不匹配）。
        assert_eq!(
            ProtocolVersion::parse("01.0"),
            Ok(ProtocolVersion { major: 1, minor: 0 })
        );
        assert_eq!(
            ProtocolVersion::parse("1.00"),
            Ok(ProtocolVersion { major: 1, minor: 0 })
        );
        assert_eq!(
            variant_index(&negotiate(&handshake("01.0", &[]), &server)),
            ACCEPT,
            "前导零版本串按**数值**判定 ⇒ Accept（不是畸形、也不是 Reject）"
        );
        assert_eq!(
            ProtocolVersion::parse("0.0"),
            Ok(ProtocolVersion { major: 0, minor: 0 })
        );
    }

    /// **TC-T1-10 补充（TT-7b / AC-8 分支项）**：版本串解析的**三条生产分支位置**
    /// （`parse` 的 `if minor.contains('.')` / `parse_decimal` 的
    /// `if raw.is_empty() \|\| !raw.bytes().all(..is_ascii_digit())`）**两侧都要取到**，
    /// 且结果在**公共 API 层面可判定**（`Reject { code = PROTOCOL_VERSION_MALFORMED }`，
    /// `client_version` 原样回显）—— 不只停在 `parse` 的内部返回值上。
    ///
    /// **分支归属（逐条）**：
    ///
    /// | 入参 | 取到的侧 | 分支位置 |
    /// |---|---|---|
    /// | `"1.2.3"` / `"1.2.3.4"` / `"1.0.0.0"` | True | `parse` 的 `minor.contains('.')` |
    /// | `"1.2"` / `"1.0"`（合法） | **False** | 同上（多段判定为假 ⇒ 继续解析） |
    /// | `""` / `"."` | True | `parse_decimal` 的 `raw.is_empty()`（`\|\|` **左侧**） |
    /// | `"1.x"` / `"x.1"` / `"1. "` | True | `parse_decimal` 的 `!all(is_ascii_digit)`（`\|\|` **右侧**） |
    /// | `"1.0"`（合法） | **False** | 同上（`\|\|` 两侧同时为假 ⇒ 走解析成功路径） |
    ///
    /// **口径注（TT-7b 实测结论，见 `docs/tasks/issue-67.md` §5.8-B-⑧ / §10.6-50）**：这三条生产分支
    /// 在本次补齐**之前**即已两两侧覆盖（`git` 基线状态实测 `True/False` 计数均 > 0：`:80` = 4/138、
    /// `:105` 左 = 4/252、`:105` 右 = 24/228）⇒ 本用例的分支覆盖 **delta = 0**；它的价值是**层间可观测性
    /// 回归**（畸形串在协商层必须同构 Reject）+ **分支归属的显式证明**（把"哪侧由哪类入参取到"写成表）。
    #[test]
    fn tc_t1_10_malformed_forms_beyond_the_20_form_list_are_rejected() {
        let extra: [&str; 8] = [
            "1.2.3",   // 多段（3 段；与清单内 "1.0.0" 同族、值不同）
            "1.2.3.4", // 多段（4 段）
            "1.0.0.0", // 多段（4 段，minor 含多个 '.'）
            "1.x",     // minor 非数字（major 合法）
            "x.1",     // major 非数字（minor 合法）
            ".",       // 只有一个分隔符（两段皆空段 ⇒ `is_empty()` 侧）
            "1. ",     // major 合法 + minor 空白（⇒ `!all(is_ascii_digit)` 侧）
            "1..",     // 段内空段 + minor 空段
        ];
        for raw in extra {
            assert_eq!(
                ProtocolVersion::parse(raw),
                Err(VersionError::Malformed),
                "{raw:?} 必须判为畸形（解析规则：恰两段十进制）"
            );
        }

        // ① 协商层（**公共 API 可观测**）：畸形串 ⇒ `Reject { code = PROTOCOL_VERSION_MALFORMED }`，
        //    且 `client_version` **原样回显** —— 逐条标注它取到哪条生产分支的哪一侧。
        let server = ServerEndpoint::released("runtime-1", vec!["tools".to_string()]);
        let by_branch: [(&str, &str); 5] = [
            ("1.2.3", ":80 minor.contains('.') 的 **True** 侧（多段）"),
            (
                "1.2.3.4",
                ":80 minor.contains('.') 的 **True** 侧（多段，4 段）",
            ),
            (
                "",
                ":105 的 `||` **左侧** raw.is_empty() 的 True 侧（空串）",
            ),
            (
                ".",
                ":105 的 `||` **左侧** raw.is_empty() 的 True 侧（双空段）",
            ),
            (
                "1.x",
                ":105 的 `||` **右侧** !all(is_ascii_digit) 的 True 侧（非数字）",
            ),
        ];
        for (raw, branch) in by_branch {
            let rejection = rejected(&negotiate(&handshake(raw, &["tools"]), &server));
            assert_eq!(
                rejection.code,
                Some(v1::ErrorCode::ProtocolVersionMalformed as i32),
                "{raw:?}（{branch}）必须 Reject 且码为 PROTOCOL_VERSION_MALFORMED"
            );
            assert_eq!(
                rejection.client_version, raw,
                "{branch}：畸形串必须原样回显"
            );
            assert_eq!(
                rejection.server_version, PROTOCOL_VERSION,
                "{branch}：服务端版本串必须原样给出"
            );
            assert_eq!(
                variant_index(&negotiate(&handshake(raw, &["tools"]), &server)),
                REJECT,
                "{branch}：响应形态必须唯一（Reject）"
            );
        }

        // ② 对照（反退化 / **False 侧**）：合法两段串必须**走判定表**（`minor.contains('.')` 为假、
        //    `is_empty() \|\| !all(is_ascii_digit)` 两侧同时为假）⇒ 不是"一律拒绝"的空断言。
        assert_eq!(
            ProtocolVersion::parse("1.2"),
            Ok(ProtocolVersion { major: 1, minor: 2 })
        );
        assert_eq!(ProtocolVersion::parse("1.0"), Ok(ProtocolVersion::RELEASED));
        assert_eq!(
            variant_index(&negotiate(&handshake("1.0", &["tools"]), &server)),
            ACCEPT,
            "合法串必须走判定表行 2（Accept），而不是畸形路径"
        );
    }

    /// **TC-T1-13 补充（TT-7b / AC-8 分支项）**：`is_continuous` 的真值表**两侧**
    /// （True = 连续 / False = 缺口）在**可观测层面**逐条覆盖，并与调用点
    /// `EventSeq::observe` 的 `if is_continuous(expected, actual)`（= 生产分支位置 `:419`）的结论同源对照。
    ///
    /// **分支归属（逐条）**：
    ///
    /// | 输入 | 取到 `:419` 的哪一侧 | 可观测结果 |
    /// |---|---|---|
    /// | `observe(FIRST)` / `observe(FIRST + 1)`（严格 +1） | **True** | `SeqCheck::Continuous` |
    /// | `observe(FIRST + 1)`（越过一个序号，模拟丢帧） | **False** | `SeqCheck::Gap { expected, actual }` |
    /// | `is_continuous` 真值表（含 `0 == 0` / `u64::MAX` 边界） | 两侧 | `bool` |
    ///
    /// **口径注（TT-7b 实测结论，见 §5.8-B-⑧ / §10.6-50）**：`:419` 两侧在补齐前即已覆盖
    /// （`True = 4` / `False = 2`）⇒ 本用例分支 **delta = 0**；价值是**边界真值表 + 同源一致性**回归。
    #[test]
    fn tc_t1_13_is_continuous_truth_table_and_observe_are_consistent() {
        let cases: [(u64, u64, bool); 6] = [
            (EventSeq::FIRST, EventSeq::FIRST, true), // 首个序号恰好到达
            (0, 0, true),                             // 0 == 0（判定式只比数值）
            (u64::MAX, u64::MAX, true),               // 上界：饱和域内仍严格判定
            (1, 2, false),                            // 正向缺口（丢帧）
            (2, 1, false),                            // 反向跳号（乱序 / 重放）
            (0, u64::MAX, false),                     // 极端不匹配
        ];
        for (expected, actual, want) in cases {
            assert_eq!(
                is_continuous(expected, actual),
                want,
                "is_continuous({expected}, {actual}) 必须为 {want}"
            );
        }

        // 同源一致性：`EventSeq::new()` 的 next = FIRST ⇒ observe(FIRST) 连续、observe(FIRST + 1) 为缺口。
        // 分支归属：`:419` 的 **True 侧**（连续）—— 两次严格 +1。
        let mut fresh = EventSeq::new();
        assert_eq!(fresh.observe(EventSeq::FIRST), SeqCheck::Continuous);
        assert_eq!(
            fresh.observe(EventSeq::FIRST + 1),
            SeqCheck::Continuous,
            "严格 +1 必须连续（:419 True 侧）"
        );
        // 分支归属：`:419` 的 **False 侧**（缺口）—— 越过一个序号（模拟丢帧），并断言 `Gap` 的
        // `expected/actual` 可判定（不是只看 `is_gap()` 的布尔）。
        let mut gapped = EventSeq::new();
        assert_eq!(
            gapped.observe(EventSeq::FIRST + 1),
            SeqCheck::Gap {
                expected: EventSeq::FIRST,
                actual: EventSeq::FIRST + 1
            },
            "越过一个序号必须检出缺口（:419 False 侧）且给出 expected vs actual"
        );
        // 附带：缺口**只报一次**（以 `actual + 1` 续上）⇒ 紧接着的自增序号必须连续（防重复刷屏）。
        assert_eq!(
            gapped.observe(EventSeq::FIRST + 2),
            SeqCheck::Continuous,
            "缺口报过一次后必须续上（不是连续报同一缺口）"
        );
    }

    /// **★ 判定表穷尽性证明（AC-4）**：`major ∈ {0,1,2} × minor ∈ {0,1,2}` × 双方 的**网格**（3⁴ = 81 组合）
    /// 断言**恰好命中判定表的一行**（无第三态、无未覆盖组合），且与判定表的**独立重述**一致。
    #[test]
    fn decision_table_is_exhaustive_and_mutually_exclusive() {
        /// 行 → 下标（**穷尽 `match`，无 `_ =>`**：判定表增行 ⇒ 编译失败）。
        const fn row_index(row: DecisionRow) -> usize {
            match row {
                DecisionRow::MajorMismatch => 0,
                DecisionRow::ExactMatch => 1,
                DecisionRow::MinorDrift => 2,
            }
        }

        assert_eq!(DecisionRow::ALL.len(), 3, "判定表**恰三行**（无第三态）");
        assert_eq!(
            DecisionRow::ALL,
            [
                DecisionRow::MajorMismatch,
                DecisionRow::ExactMatch,
                DecisionRow::MinorDrift
            ]
        );

        let mut counts = [0usize; 3];
        for client_major in 0..3u64 {
            for client_minor in 0..3u64 {
                for server_major in 0..3u64 {
                    for server_minor in 0..3u64 {
                        let client = ProtocolVersion {
                            major: client_major,
                            minor: client_minor,
                        };
                        let server = ProtocolVersion {
                            major: server_major,
                            minor: server_minor,
                        };
                        let row = decision_row(client, server);

                        // ① **恰好**命中一行：三行互斥 ⇒ 匹配行的计数恰为 1（无未覆盖、无重复命中）。
                        let hits = DecisionRow::ALL
                            .iter()
                            .filter(|candidate| **candidate == row)
                            .count();
                        assert_eq!(
                            hits, 1,
                            "{client} vs {server} 必须恰好命中一行，实际 {row:?}"
                        );

                        // ② 与判定表的**独立重述**一致（§4.2.3 表格逐格重译）。
                        let expected = if client_major != server_major {
                            DecisionRow::MajorMismatch
                        } else if client_minor == server_minor {
                            DecisionRow::ExactMatch
                        } else {
                            DecisionRow::MinorDrift
                        };
                        assert_eq!(row, expected, "{client} vs {server} 判定行错误");

                        // ③ 行 ⇒ 错误码（Accept 两行 ⇒ None，无第三态）。
                        let expected_error = match row {
                            DecisionRow::MajorMismatch => Some(FrameError::ProtocolVersionMismatch),
                            DecisionRow::ExactMatch | DecisionRow::MinorDrift => None,
                        };
                        assert_eq!(row.error(), expected_error);

                        // ④ 端到端：`negotiate` 的结论与行一一对应（穷尽 match ⇒ 三行全覆盖）。
                        let client_handshake = handshake(&client.to_string(), &[]);
                        let server_endpoint = ServerEndpoint {
                            version: server,
                            runtime_id: "runtime-grid".to_string(),
                            capabilities: Vec::new(),
                        };
                        let negotiated = negotiate(&client_handshake, &server_endpoint);
                        match row {
                            DecisionRow::MajorMismatch => {
                                assert_eq!(variant_index(&negotiated), REJECT);
                                assert_eq!(
                                    negotiated.rejected_error(),
                                    Some(FrameError::ProtocolVersionMismatch)
                                );
                                assert!(negotiated.must_close_connection());
                                assert!(!negotiated.is_degraded());
                            }
                            DecisionRow::ExactMatch => {
                                assert_eq!(variant_index(&negotiated), ACCEPT);
                                assert!(!negotiated.is_degraded());
                                assert!(negotiated.warning_event(local_degraded_reason).is_none());
                            }
                            DecisionRow::MinorDrift => {
                                assert_eq!(variant_index(&negotiated), ACCEPT_DEGRADED);
                                assert!(negotiated.is_degraded());
                                assert_eq!(
                                    negotiated.warning_event(local_degraded_reason).map(|_| 1),
                                    Some(1)
                                );
                            }
                        }

                        counts[row_index(row)] += 1;
                    }
                }
            }
        }
        // 81 组合的**精确**分布（独立算术核对：major 不等 81−27 = 54；major 等 27；其中 minor 等 9 ⇒ 行 3 = 18）。
        assert_eq!(
            counts,
            [54, 9, 18],
            "网格分布必须为 [MajorMismatch, ExactMatch, MinorDrift]"
        );
        assert_eq!(counts.iter().sum::<usize>(), 81, "网格无未覆盖组合");
        assert!(counts.iter().all(|count| *count > 0), "三行均须被命中");
    }

    /// **TC-T1-13（AC-6）**：事件 `seq` **严格 +1**；**人为跳号（丢弃一帧）⇒ 缺口可机械检出**
    /// （给出 `expected vs actual` 判定表达式）。
    #[test]
    fn tc_t1_13_event_seq_is_strictly_increasing_and_gaps_are_detectable() {
        assert_eq!(EventSeq::FIRST, 1, "事件流自 1 起（客户端请求的 0 不参与）");
        assert_eq!(
            EventSeq::default(),
            EventSeq::new(),
            "Default 必须等价于 new（首个期望序号 = 1）"
        );
        assert_eq!(EventSeq::default().next_expected(), EventSeq::FIRST);

        // ① 出站盖章：连续 5 条 ⇒ 1,2,3,4,5（**严格 +1**）。
        let mut stream = EventSeq::new();
        assert_eq!(stream.next_expected(), 1);
        let mut stamped = Vec::new();
        for index in 0..5u64 {
            let mut event = v1::Envelope {
                seq: 0,
                body: Some(Body::Warning(v1::Warning {
                    message: format!("w{index}"),
                })),
            };
            let assigned = stream.stamp(&mut event);
            assert_eq!(event.seq, assigned, "盖章结果必须写回 Envelope.seq");
            stamped.push(assigned);
        }
        assert_eq!(stamped, vec![1, 2, 3, 4, 5], "seq 必须严格 +1");
        for pair in stamped.windows(2) {
            assert_eq!(pair[1], pair[0] + 1, "逐对差值必须恰为 1");
            assert!(is_continuous(pair[0] + 1, pair[1]));
        }
        assert_eq!(stream.next_expected(), 6);

        // ② 人为丢一帧（丢弃 seq = 3）⇒ 缺口**可机械检出**：expected = 3 vs actual = 4。
        let mut receiver = EventSeq::new();
        assert_eq!(receiver.observe(1), SeqCheck::Continuous);
        assert_eq!(receiver.observe(2), SeqCheck::Continuous);
        let gap = receiver.observe(4); // 第 3 帧被丢弃
        match gap {
            SeqCheck::Gap { expected, actual } => {
                assert_eq!(
                    (expected, actual),
                    (3, 4),
                    "缺口必须给出 expected vs actual"
                );
                assert_ne!(expected, actual, "机械判定式：expected != actual ⇔ 缺口");
                assert!(!is_continuous(expected, actual), "判定式必须与 Gap 一致");
            }
            SeqCheck::Continuous => panic!("丢帧必须被检出：expected=3 vs actual=4"),
        }
        assert!(gap.is_gap());
        assert!(!SeqCheck::Continuous.is_gap());

        // ③ 缺口**只报一次**（以 actual + 1 续上）：第 4 帧已被消费 ⇒ 下一个期望 5。
        assert_eq!(receiver.next_expected(), 5);
        assert_eq!(receiver.observe(5), SeqCheck::Continuous);
        assert_eq!(receiver.next_expected(), 6);

        // ④ 反向跳号（乱序/重放）同样检出：期望 6 但收到 3。
        let replay = receiver.observe(3);
        assert_eq!(
            replay,
            SeqCheck::Gap {
                expected: 6,
                actual: 3
            }
        );
        assert!(!is_continuous(6, 3));

        // ⑤ 不 panic：`u64::MAX` 处饱和（不留 panic 路径）。
        let mut saturated = EventSeq { next: u64::MAX };
        let mut event = v1::Envelope { seq: 0, body: None };
        assert_eq!(saturated.stamp(&mut event), u64::MAX);
        assert_eq!(saturated.next_expected(), u64::MAX, "饱和而不溢出 panic");
        let mut max_receiver = EventSeq { next: u64::MAX };
        assert_eq!(max_receiver.observe(u64::MAX), SeqCheck::Continuous);
        assert_eq!(max_receiver.next_expected(), u64::MAX);
    }

    /// **TC-T1-14（AC-6，ADR-158 修订）**：`events.resume` 现为**已定义请求**（`Accepted`）；
    /// 「`Unsupported` 臂」由**方向不符 / M4 预留**的消息承载（`UNSUPPORTED` 结构化错误，非致命、连接可继续）。
    ///
    /// 修订来历（ADR-158）：TC-T1-14 原判据是「`events.resume` ⇒ `Unsupported`」——那是 M1a 时期的
    /// 结论（当时协议层无实现）；#193 T12-T3 之后服务端实现已落地、客户端真在发（ADR-136/141 实测），
    /// 路由表却仍判 `Unsupported` ⇒ 判据与代码现状相反。业主裁定 `§5=A`：改 `Accepted` + 同步判据。
    #[test]
    fn tc_t1_14_events_resume_is_accepted_and_unsupported_family_rejects_non_fatally() {
        // ① 路由：`events.resume` 现在是**已定义请求** ⇒ `Accepted`（不再是 Unsupported）。
        let resume = v1::Envelope {
            seq: 0,
            body: Some(Body::EventsResume(v1::EventsResume { since_seq: 42 })),
        };
        assert_eq!(
            route_client_message(&resume),
            ClientRoute::Accepted,
            "events.resume 已是已定义请求（ADR-158）：必须放行，不得再判 Unsupported"
        );

        // ② `Unsupported` 臂仍存在，由**方向不符**的消息承载：`warning`（服务端 → 客户端）。
        let wrong_direction = v1::Envelope {
            seq: 0,
            body: Some(Body::Warning(v1::Warning {
                message: "w".to_string(),
            })),
        };
        assert_eq!(
            route_client_message(&wrong_direction),
            ClientRoute::Unsupported,
            "方向不符的消息必须显式拒绝（不静默忽略）"
        );

        // ③ 结构化错误载荷：code = UNSUPPORTED（经 D-1 的 `resolve_error_code` 可判定）。
        // **T5-G**：文案面由调用方给（协议层不持界面文案）；本测试传本地副本。
        let reply = unsupported_error_envelope(
            7,
            "该消息不能由客户端发送（显式结构化拒绝，非致命，连接继续）",
            "方向不符：warning 属服务端 → 客户端方向。",
        );
        assert_eq!(reply.seq, 7, "错误事件占事件流序号（由调用方盖章）");
        let error = match &reply.body {
            Some(Body::Error(error)) => error,
            other => panic!("期望 Envelope.error，实际 = {other:?}"),
        };
        assert_eq!(
            resolve_error_code(error.code),
            v1::ErrorCode::Unsupported,
            "码必须为 UNSUPPORTED"
        );
        assert!(!error.message.is_empty(), "message 必须可读（非空）");
        assert!(
            error.detail.contains("warning"),
            "detail 必须点明是哪条消息（便于客户端定位）：{}",
            error.detail
        );
        assert_eq!(
            resolve_error_code(error.code),
            FrameError::Unsupported.error_code(),
            "载荷码必须与本层 FrameError 单一真源一致"
        );

        // ④ **非致命**：`UNSUPPORTED` 非致命 ⇒ 连接可继续。
        assert!(
            !FrameError::Unsupported.is_fatal(),
            "§4.2.2：UNSUPPORTED 非致命"
        );
        let following = v1::Envelope {
            seq: 0,
            body: Some(Body::SessionList(v1::SessionList {
                include_archived: false,
            })),
        };
        assert_eq!(
            route_client_message(&following),
            ClientRoute::Accepted,
            "错误事件之后连接必须可继续处理后继消息"
        );

        // ⑤ **不崩**：`body` 未设置的帧（未知 oneof 成员）⇒ 忽略并继续（不 panic、不报错）。
        let unknown = v1::Envelope { seq: 9, body: None };
        assert_eq!(route_client_message(&unknown), ClientRoute::Ignored);

        // ⑤ 路由表与 IDL 的覆盖关系（抽样核验各方向）：握手 / 已定义请求 / 未实现预留。
        assert_eq!(
            route_client_message(&v1::Envelope {
                seq: 0,
                body: Some(Body::Handshake(handshake(PROTOCOL_VERSION, &[]))),
            }),
            ClientRoute::Handshake
        );
        for body in [
            Body::SessionCreate(v1::SessionCreate {
                session_id: String::new(),
                title: String::new(),
                cwd: String::new(),
            }),
            Body::SessionList(v1::SessionList {
                include_archived: false,
            }),
            Body::SessionGet(v1::SessionGet {
                session_id: "s".to_string(),
            }),
            Body::SessionResume(v1::SessionResume {
                session_id: "s".to_string(),
            }),
            // **ADR-158**：`events.resume` 已是已定义请求（服务端实现 #193 T12-T3）。
            Body::EventsResume(v1::EventsResume { since_seq: 42 }),
            Body::RunStart(v1::RunStart {
                goal: "g".to_string(),
                session_id: "s".to_string(),
                orchestration: None,
            }),
            Body::RunCancel(v1::RunCancel {
                run_id: "r".to_string(),
            }),
            Body::ApprovalAnswer(v1::ApprovalAnswer {
                approval_id: "a".to_string(),
                decision: v1::ApprovalDecision::Allow as i32,
            }),
            Body::DebugTasks(v1::DebugTasks {
                run_id: String::new(),
                // #232 AC-5：请求方向三个计数字段留空（应答方向由服务端填真值）。
                active: 0,
                queued: 0,
                dropped: 0,
            }),
            // ADR-033 M3 slice 2：跨进程 ask/handover 族（已定义请求 ⇒ 放行；能力门控
            // 语义在 runtime）。
            Body::RunAsk(v1::RunAsk {
                peer_session_id: "p".to_string(),
                question: "q".to_string(),
            }),
            Body::RunHandover(v1::RunHandover {
                target_session_id: "p".to_string(),
                payload: "payload".to_string(),
            }),
        ] {
            assert_eq!(
                route_client_message(&v1::Envelope {
                    seq: 0,
                    body: Some(body),
                }),
                ClientRoute::Accepted
            );
        }
        for body in [
            // M4 预留事件（M1a 只定义、不实现 ⇒ 显式拒绝）
            Body::AgentSpawned(v1::AgentSpawned {
                agent_id: "a".to_string(),
                parent_agent_id: String::new(),
                role: "root".to_string(),
                goal: "g".to_string(),
            }),
            Body::AgentMessage(v1::AgentMessage {
                agent_id: "a".to_string(),
                text: "t".to_string(),
            }),
            Body::AgentCompleted(v1::AgentCompleted {
                agent_id: "a".to_string(),
                ok: true,
                summary: "s".to_string(),
            }),
            // 方向不符（服务端 → 客户端）⇒ 同样未实现
            Body::Warning(v1::Warning {
                message: "w".to_string(),
            }),
        ] {
            assert_eq!(
                route_client_message(&v1::Envelope {
                    seq: 0,
                    body: Some(body),
                }),
                ClientRoute::Unsupported
            );
        }
    }

    /// `capabilities` 交集的性质（**排序去重**、幂等、空集边界）—— AC-4 的 `capabilities` 规则配套。
    #[test]
    fn effective_capabilities_is_sorted_deduplicated_intersection_and_idempotent() {
        let client = vec![
            "zeta".to_string(),
            "alpha".to_string(),
            "zeta".to_string(),
            "only-client".to_string(),
        ];
        let server = vec![
            "zeta".to_string(),
            "only-server".to_string(),
            "alpha".to_string(),
        ];
        let effective = effective_capabilities(&client, &server);
        assert_eq!(effective, vec!["alpha".to_string(), "zeta".to_string()]);

        // 幂等（交集已排序去重 ⇒ 再取交集不变）
        assert_eq!(effective_capabilities(&effective, &server), effective);
        // 空集边界
        assert!(effective_capabilities(&[], &server).is_empty());
        assert!(effective_capabilities(&client, &[]).is_empty());
        assert!(effective_capabilities(&[], &[]).is_empty());
        // 未知 / 缺失能力**不导致拒绝**（本函数只做交集，不做校验 ⇒ 无第三态）
        assert!(effective_capabilities(&["unknown".to_string()], &server).is_empty());
    }

    /// **ADR-033 M3 slice 2**：跨进程能力常量与交集判定钉板——能力名取值固定
    /// （wire 契约面），`supports_capability` 与 `effective_capabilities` 同判据。
    #[test]
    fn m3s2_intercom_capability_names_and_support() {
        assert_eq!(CAP_INTERCOM_ASK, "intercom.ask");
        assert_eq!(CAP_INTERCOM_HANDOVER, "intercom.handover");
        let caps = vec![
            "protocol.v1".to_string(),
            CAP_INTERCOM_ASK.to_string(),
            CAP_INTERCOM_HANDOVER.to_string(),
        ];
        assert!(supports_capability(&caps, CAP_INTERCOM_ASK));
        assert!(supports_capability(&caps, CAP_INTERCOM_HANDOVER));
        assert!(!supports_capability(&caps, "intercom.unknown"));
        assert!(
            !supports_capability(&[], CAP_INTERCOM_ASK),
            "空清单 ⇒ 不支持"
        );
        // 交集口径：客户端声明 ∩ 服务端支持（旧服务端无 intercom.* ⇒ 交集为空 ⇒ 发起方拒发）。
        let client_decl = vec![CAP_INTERCOM_ASK.to_string()];
        let old_server = vec!["protocol.v1".to_string()];
        assert!(effective_capabilities(&client_decl, &old_server).is_empty());
    }
}
