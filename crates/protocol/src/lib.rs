//! `soxbot-protocol`：Shell 契约协议（IDL / 帧编解码 / 版本协商）。
//!
//! 依赖方向（Issue #4 §4.2）：**protocol 无内部依赖**——协议层不得依赖实现层。
//!
//! 实现进度：TT-1 = `.proto` 唯一 IDL + 生成链；TT-2 = 帧层（[`frame`]）+ D-1（`optional` 错误码规则）；
//! TT-3 = 版本协商（[`negotiate`]：判定表 / `capabilities` 交集 / `degraded` 语义 / 畸形串唯一响应
//! + 事件流 `seq` 严格 +1）。`events.resume` 的路由结论自 ADR-158 起为 `Accepted`
//! （服务端实现 #193 T12-T3）；`UNSUPPORTED` 臂现在承载**方向不符 / M4 预留**的消息。
//!
//! 注：T0a 骨架期的 `#![allow(dead_code)]` 已按 Issue #4 §4.5（M1a 收口）**删除**（TT-2）。

/// 包名（取自 `Cargo.toml`，是依赖白名单断言的键）。
pub const CRATE_NAME: &str = env!("CARGO_PKG_NAME");

/// 占位版本号，须与工作区版本一致（Issue #4 §4.1：`0.1.0-dev`）。
pub const PLACEHOLDER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 依赖方向契约（Issue #4 §4.2）：本 crate 允许的内部依赖集合（空）。
pub const ALLOWED_INTERNAL_DEPS: [&str; 0] = [];

/// 帧层（编码器 / **流式**解码器 / 闭合错误码 / 4 MiB 上限拒绝）——Issue #67 · TT-2。
pub mod frame;

/// 版本协商（**判定表 + `capabilities` 交集 + `degraded` 语义 + 畸形串唯一响应**）——Issue #67 · TT-3。
///
/// 另含 AC-6 的运行时契约：事件流 `seq` **严格 +1**（缺口可机械检出）；
/// `events.resume` 为已定义请求（`Accepted`，ADR-158），`Unsupported` 臂承载
/// **方向不符 / M4 预留**的消息（非致命结构化拒绝）。
pub mod negotiate;

/// 支持语言类型 [`lang::Lang`]（`zh` / `en` / `ja` 值域与解析；**纯类型零依赖**）——Epic #169 T5-F。
///
/// 放在本 crate 是为了让 shell-tui / cli / core / runtime 共享同一语种类型：
/// `Lang` 本体无 IO、无文案表，不破坏「protocol 无内部依赖」契约（白名单仍为空集）。
pub mod lang;

/// IDL 绑定（`proto/soxbot/v1/*.proto`，**唯一真相源**）。
///
/// 生成方式（Issue #67 · TT-1）：`build.rs` 用 `prost-build =0.14.4` + `protoc`（登记版本 `libprotoc 36.0`）
/// 在构建期把全部 `.proto` 编译进 `OUT_DIR/protobuf/`（**产物不入库**）。
/// 单一 proto package（`soxbot.v1`）⇒ prost-build 把多个 `.proto` 合并为**单个** `soxbot.v1.rs`。
///
/// 注意：生成的枚举字段在 prost 中以 `i32` 承载（`enumeration` 字段的读取走 `Config`/访问器），
/// 因此「错误码闭合」的**机械证明**由 [`error_code_name`] 的穷尽 `match`（无 `_ =>` 兜底）在编译期给出。
pub mod v1 {
    include!(concat!(env!("OUT_DIR"), "/protobuf/soxbot.v1.rs"));
}

/// 把 `ErrorCode` 映射为协议名 —— **穷尽 `match`，无 `_ =>` 兜底分支**。
///
/// 这是 Issue #67 §4.2.2「错误码闭合枚举 / 无第三态」的编译期机械证明：
/// proto 侧新增或删除任一错误码，本函数都会**编译失败**（而不是悄悄穿透到兜底分支）。
pub const fn error_code_name(code: v1::ErrorCode) -> &'static str {
    match code {
        v1::ErrorCode::EmptyFrame => "EMPTY_FRAME",
        v1::ErrorCode::FrameTooLarge => "FRAME_TOO_LARGE",
        v1::ErrorCode::TruncatedFrame => "TRUNCATED_FRAME",
        v1::ErrorCode::DecodeError => "DECODE_ERROR",
        v1::ErrorCode::ProtocolVersionMalformed => "PROTOCOL_VERSION_MALFORMED",
        v1::ErrorCode::ProtocolVersionMismatch => "PROTOCOL_VERSION_MISMATCH",
        v1::ErrorCode::Unsupported => "UNSUPPORTED",
        // #171 T2：读取族 fail-closed（会话不存在；请求-响应面错误——非帧层，无 FrameError 对应）。
        v1::ErrorCode::NotFound => "NOT_FOUND",
    }
}

/// **D-1 规则**（Issue #67 v4 §4.2.3 / §4.2.2）：`optional ErrorCode` 字段的**可判定**读法。
///
/// IDL 侧已把承载错误码的字段（`Error.code` / `HandshakeRejected.code`）改为 `optional ErrorCode`
/// ⇒ 生成绑定为 `Option<i32>`（显式存在性），**必须**经本函数读取：
///
/// * `None`（线上字段**未设置**）⇒ 视为**协议错误**，语义等同 [`v1::ErrorCode::DecodeError`]；
///   **不得**按任何真实码处理 —— 特别是**不得**因 proto3 隐式 0 默认而被当作 `EMPTY_FRAME`；
/// * `Some(raw)` 但 `raw ∉ {0..=7}`（未知取值）⇒ 同为协议错误（§4.2.2「无第三态」：i32 上的未知取值
///   不给第二语义）；
/// * `Some(raw)` 合法 ⇒ 该真实码。
///
/// 枚举闭合值随 #171 T2 扩至 8（+`NOT_FOUND`——请求-响应面；帧层双射面恰 7 不动）。
#[must_use]
pub fn resolve_error_code(code: Option<i32>) -> v1::ErrorCode {
    match code {
        Some(raw) => v1::ErrorCode::try_from(raw).unwrap_or(v1::ErrorCode::DecodeError),
        None => v1::ErrorCode::DecodeError,
    }
}

/// M1b 编排模式值域（#100 D-2 业主裁定）：**仅 `sequential`**；`parallel` → M4（ADR-014 不动）。
pub const ORCHESTRATION_MODE_SEQUENTIAL: &str = "sequential";

/// 校验编排模式（**fail-closed**，#100 AC-2）：值域外（含空串）一律拒绝。
///
/// `orchestration` 字段整体未设置（`None`）= M1a 单节点默认 ⇒ 由调用方放行，
/// 本函数只裁决**已设置**的 `mode` 字符串。
///
/// **T5-G**：错误结构化（`OrchestrationModeError`，携带原样 `mode`）——协议层不持界面文案；
/// 渲染归消费边（runtime 走 `core::i18n`，测试用本地副本）。
///
/// # Errors
/// 值域外返回 [`OrchestrationModeError`]（含原样输入；调用方转为 `UNSUPPORTED`/Run 失败，不得静默降级）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrchestrationModeError {
    /// 值域外的**原样**输入（便于定位；不译）。
    pub mode: String,
}

pub fn parse_orchestration_mode(mode: &str) -> Result<(), OrchestrationModeError> {
    if mode == ORCHESTRATION_MODE_SEQUENTIAL {
        Ok(())
    } else {
        Err(OrchestrationModeError {
            mode: mode.to_string(),
        })
    }
}

/// 值域外错误的 zh 渲染参照（**T5-G**：消费端复刻对照；runtime 走
/// `Key::OrchestrationModeInvalid` catalog 键，测试用本地副本逐字节同形）。
pub const ORCHESTRATION_MODE_INVALID_ZH: &str =
    "未知编排模式 {:?}（M1b 值域：sequential；parallel → M4，ADR-014）";

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-AC1-2：骨架 crate 可编译、可测试，且身份与占位版本符合 Issue #4 §4.1 约定。
    #[test]
    fn tc_ac1_2_skeleton_identity() {
        assert_eq!(CRATE_NAME, "soxbot-protocol");
        // 版本自同步（env!）——不冻结字面量（0.2.0 抬升教训，五 crate 同批解冻）。
        assert_eq!(PLACEHOLDER_VERSION, env!("CARGO_PKG_VERSION"));
    }

    /// TC-AC2-1：依赖方向契约——protocol 不依赖任何内部 crate。
    #[test]
    fn tc_ac2_1_protocol_is_leaf() {
        assert!(ALLOWED_INTERNAL_DEPS.is_empty());
    }

    /// TC-T1-15（AC-6）：**Epic §4.2 预留 5 项**在 IDL 层成立（编译期 + 运行时机械断言）。
    ///
    /// 覆盖：①`orchestration`（`run.start` 与 `Run` **各一**）②`agent.*` 三类事件
    /// ③未知 `oneof` 成员的「不留 unknown 陷阱」语义 ④`events.resume { since_seq }`
    /// ⑤`Run`/`Node`/`Edge` 图结构（单节点 + 边 + 父子可往返）。
    ///
    /// 边界（如实登记）：本用例只断言 **IDL（prost 编解码）** 层；C-3 未知**字段** / C-4 未知**事件类型**的
    /// 完整 conformance 属 TT-4（TC-T1-11 / TC-T1-12），帧层往返属 TT-2。
    #[test]
    fn tc_t1_15_reserved_idl_contract() {
        use prost::Message;
        use v1::envelope::Body;

        // ① `orchestration`：`run.start` 与 `Run` 各一个可选字段。
        let orchestration = v1::Orchestration {
            mode: "single".to_string(),
        };
        let run_start = v1::RunStart {
            goal: "g".to_string(),
            session_id: "s".to_string(),
            orchestration: Some(orchestration.clone()),
        };
        let run = v1::Run {
            id: "r1".to_string(),
            goal: "g".to_string(),
            status: v1::RunStatus::Running as i32,
            nodes: Vec::new(),
            edges: Vec::new(),
            orchestration: Some(orchestration),
        };
        assert!(run_start.orchestration.is_some(), "run.start 缺预留 ①");
        assert!(run.orchestration.is_some(), "Run 缺预留 ①");

        // ② `agent.*` 三类事件：可构造、可经 Envelope 往返。
        let agent_bodies = [
            Body::AgentSpawned(v1::AgentSpawned {
                agent_id: "a1".to_string(),
                parent_agent_id: String::new(),
                role: "root".to_string(),
                goal: "g".to_string(),
            }),
            Body::AgentMessage(v1::AgentMessage {
                agent_id: "a1".to_string(),
                text: "hi".to_string(),
            }),
            Body::AgentCompleted(v1::AgentCompleted {
                agent_id: "a1".to_string(),
                ok: true,
                summary: "done".to_string(),
            }),
        ];
        for (i, body) in agent_bodies.into_iter().enumerate() {
            let envelope = v1::Envelope {
                seq: i as u64 + 1,
                body: Some(body),
            };
            let bytes = envelope.encode_to_vec();
            let decoded = v1::Envelope::decode(bytes.as_slice()).expect("agent.* 往返失败");
            assert_eq!(decoded, envelope, "预留 ② 第 {i} 项往返不一致");
        }

        // ③ 未知 oneof 成员：**不报错**，`body` 为 `None`（客户端忽略该帧并继续），`seq` 保留。
        //    手工构造 `seq=7` + 未知 oneof 成员（字段号 99，varint 1）。
        let unknown_member = [0x08u8, 0x07, 0x98, 0x06, 0x01];
        let decoded = v1::Envelope::decode(unknown_member.as_slice())
            .expect("未知 oneof 成员不应导致解码错误");
        assert_eq!(decoded.seq, 7, "已知字段 seq 丢失");
        assert!(decoded.body.is_none(), "未知成员不应落入任何已定义分支");

        // ④ `events.resume { since_seq }`（已定义请求；路由结论见 negotiate::tests::tc_t1_14_*）。
        let resume = v1::Envelope {
            seq: 0,
            body: Some(Body::EventsResume(v1::EventsResume { since_seq: 42 })),
        };
        let bytes = resume.encode_to_vec();
        let decoded = v1::Envelope::decode(bytes.as_slice()).expect("events.resume 往返失败");
        match decoded.body {
            Some(Body::EventsResume(inner)) => assert_eq!(inner.since_seq, 42),
            other => panic!("预留 ④ 往返后 body 形态错误：{other:?}"),
        }

        // ⑤ 图结构：M1a 的**单节点**图（1 节点 / 0 边 / 无父子）可往返。
        let single_node_run = v1::Run {
            id: "r1".to_string(),
            goal: "g".to_string(),
            status: v1::RunStatus::Pending as i32,
            nodes: vec![v1::Node {
                id: "n1".to_string(),
                parent_id: String::new(),
                child_ids: Vec::new(),
                kind: v1::NodeKind::Run as i32,
                goal: "g".to_string(),
            }],
            edges: Vec::new(),
            orchestration: None,
        };
        let bytes = single_node_run.encode_to_vec();
        let decoded = v1::Run::decode(bytes.as_slice()).expect("单节点 Run 往返失败");
        assert_eq!(decoded, single_node_run, "单节点图往返不一致");
        assert_eq!(decoded.nodes.len(), 1);
        assert!(decoded.edges.is_empty());

        // ⑤ 图结构：**1 条边 + 父子**（根 + 子）可往返（M1b 无需改协议即可挂边）。
        let parent_child_run = v1::Run {
            id: "r2".to_string(),
            goal: "g".to_string(),
            status: v1::RunStatus::Running as i32,
            nodes: vec![
                v1::Node {
                    id: "root".to_string(),
                    parent_id: String::new(),
                    child_ids: vec!["leaf".to_string()],
                    kind: v1::NodeKind::Run as i32,
                    goal: "g".to_string(),
                },
                v1::Node {
                    id: "leaf".to_string(),
                    parent_id: "root".to_string(),
                    child_ids: Vec::new(),
                    kind: v1::NodeKind::Agent as i32,
                    goal: "g".to_string(),
                },
            ],
            edges: vec![v1::Edge {
                from: "root".to_string(),
                to: "leaf".to_string(),
            }],
            orchestration: None,
        };
        let bytes = parent_child_run.encode_to_vec();
        let decoded = v1::Run::decode(bytes.as_slice()).expect("父子图往返失败");
        assert_eq!(decoded, parent_child_run, "父子图往返不一致");
        assert_eq!(decoded.nodes.len(), 2);
        assert_eq!(decoded.edges.len(), 1, "预留 ⑤ 缺 edge");
        assert_eq!(decoded.edges[0].from, "root");
        assert_eq!(decoded.edges[0].to, "leaf");
        assert_eq!(decoded.nodes[0].child_ids, vec!["leaf".to_string()]);
        assert_eq!(decoded.nodes[1].parent_id, "root");
    }

    /// **D-1（AC-2 / AC-3 前置，TT-2）**：`optional ErrorCode` 的**存在性**语义 ——
    /// “字段未设置”与“真实码 `EMPTY_FRAME`(=0)”在线上**可区分**，且 `None` ⇒ 协议错误（`DECODE_ERROR` 语义）。
    ///
    /// 依据：Issue #67 v4 §4.2.3（D-1 裁定）；本用例是该判定的**机械证明**（无独立 TC 编号，属 TT-2 新增）。
    #[test]
    fn d1_optional_error_code_presence_rule() {
        use prost::Message;

        // ① 线上存在性：`None` 往返后仍为 `None`（**不得**被解码成 `Some(0)` / `EMPTY_FRAME`）
        let unset = v1::Error {
            code: None,
            message: "m".to_string(),
            detail: String::new(),
        };
        let bytes = unset.encode_to_vec();
        let decoded = v1::Error::decode(bytes.as_slice()).expect("Error 往返失败");
        assert_eq!(decoded, unset);
        assert_eq!(decoded.code, None, "未设置的 code 不得被别名成 Some(0)");

        // ② 真实码 `EMPTY_FRAME`（= 0）**显式设置**时仍是 `Some(0)` ⇒ 与 ① 可区分（D-1 的核心）
        let explicit_zero = v1::Error {
            code: Some(v1::ErrorCode::EmptyFrame as i32),
            message: "m".to_string(),
            detail: String::new(),
        };
        let decoded =
            v1::Error::decode(explicit_zero.encode_to_vec().as_slice()).expect("Error 往返失败");
        assert_eq!(decoded.code, Some(0));
        assert_ne!(
            decoded.code, unset.code,
            "“未设置”与“EMPTY_FRAME”必须可区分"
        );

        // ③ `HandshakeRejected.code` 同构（同一 D-1 修正覆盖两处承载字段）
        let rejected = v1::HandshakeRejected {
            code: Some(v1::ErrorCode::ProtocolVersionMismatch as i32),
            client_version: "2.0".to_string(),
            server_version: "1.0".to_string(),
            hint: "h".to_string(),
        };
        let decoded = v1::HandshakeRejected::decode(rejected.encode_to_vec().as_slice())
            .expect("HandshakeRejected 往返失败");
        assert_eq!(decoded.code, Some(5));
        let missing = v1::HandshakeRejected {
            code: None,
            client_version: "2.0".to_string(),
            server_version: "1.0".to_string(),
            hint: "h".to_string(),
        };
        let decoded = v1::HandshakeRejected::decode(missing.encode_to_vec().as_slice())
            .expect("HandshakeRejected 往返失败");
        assert_eq!(decoded.code, None);

        // ④ 可判定规则：`None` ⇒ 协议错误（DECODE_ERROR 语义），不得按任何真实码处理
        assert_eq!(resolve_error_code(None), v1::ErrorCode::DecodeError);
        //    显式设置的真实码 ⇒ 原样（含首值 0）
        assert_eq!(
            resolve_error_code(Some(v1::ErrorCode::EmptyFrame as i32)),
            v1::ErrorCode::EmptyFrame
        );
        assert_eq!(
            resolve_error_code(Some(v1::ErrorCode::Unsupported as i32)),
            v1::ErrorCode::Unsupported
        );
        //    未知取值（枚举外）⇒ 同样为协议错误，不给第二语义（§4.2.2「无第三态」）
        //    （#171 T2 后枚举闭合值 0..=7；7 = NOT_FOUND 是**真实码**，8 起才算未知）
        assert_eq!(resolve_error_code(Some(7)), v1::ErrorCode::NotFound);
        assert_eq!(resolve_error_code(Some(8)), v1::ErrorCode::DecodeError);
        assert_eq!(resolve_error_code(Some(-1)), v1::ErrorCode::DecodeError);
        assert_eq!(
            resolve_error_code(Some(i32::MIN)),
            v1::ErrorCode::DecodeError
        );

        // ⑤ 枚举闭合值（D-1 未新增 `UNSPECIFIED`；#171 T2 扩至 8：+NOT_FOUND=7）
        assert!(!v1::ErrorCode::is_valid(8));
        for raw in 0..=7 {
            assert!(v1::ErrorCode::is_valid(raw), "{raw} 应为合法错误码");
        }
    }

    /// TC-T1-15（AC-6 配套，编译期）：错误码枚举**闭合**——名称映射穷尽、无兜底分支。
    #[test]
    fn tc_t1_15_error_code_enum_is_closed() {
        let codes = [
            v1::ErrorCode::EmptyFrame,
            v1::ErrorCode::FrameTooLarge,
            v1::ErrorCode::TruncatedFrame,
            v1::ErrorCode::DecodeError,
            v1::ErrorCode::ProtocolVersionMalformed,
            v1::ErrorCode::ProtocolVersionMismatch,
            v1::ErrorCode::Unsupported,
        ];
        assert_eq!(
            codes.len(),
            7,
            "§4.2.2 错误码恰为 7 个（无 UNSPECIFIED 第三态）"
        );
        assert_eq!(
            error_code_name(codes[0]),
            "EMPTY_FRAME",
            "proto3 首值必须为 0 ⇒ EMPTY_FRAME = 0"
        );
        assert_eq!(error_code_name(codes[6]), "UNSUPPORTED");
        // 枚举值 = 0..6（闭合且连续，无空洞）。
        for (index, code) in codes.iter().enumerate() {
            assert_eq!(
                *code as i32, index as i32,
                "错误码 {index} 的编号应为 {index}"
            );
        }
    }
}
