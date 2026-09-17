//! `soxbot-protocol`：Shell 契约协议（IDL / 帧编解码 / 版本协商）。
//!
//! 依赖方向（Issue #4 §4.2）：**protocol 无内部依赖**——协议层不得依赖实现层。
//!
//! 骨架占位：协议实现属 T1（Epic #3 §6.1），本 crate 在 T0a 只建立结构。
#![allow(dead_code)] // TODO(remove-allow): 骨架期占位豁免，M1a 收口时必须删除本属性（Issue #4 §4.5）

/// 包名（取自 `Cargo.toml`，是依赖白名单断言的键）。
pub const CRATE_NAME: &str = env!("CARGO_PKG_NAME");

/// 占位版本号，须与工作区版本一致（Issue #4 §4.1：`0.1.0-dev`）。
pub const PLACEHOLDER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 依赖方向契约（Issue #4 §4.2）：本 crate 允许的内部依赖集合（空）。
pub const ALLOWED_INTERNAL_DEPS: [&str; 0] = [];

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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-AC1-2：骨架 crate 可编译、可测试，且身份与占位版本符合 Issue #4 §4.1 约定。
    #[test]
    fn tc_ac1_2_skeleton_identity() {
        assert_eq!(CRATE_NAME, "soxbot-protocol");
        assert_eq!(PLACEHOLDER_VERSION, "0.1.0-dev");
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

        // ④ `events.resume { since_seq }`（M1a 收到即回 UNSUPPORTED —— 语义在 TT-3/TT-4）。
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
                },
                v1::Node {
                    id: "leaf".to_string(),
                    parent_id: "root".to_string(),
                    child_ids: Vec::new(),
                    kind: v1::NodeKind::Agent as i32,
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
