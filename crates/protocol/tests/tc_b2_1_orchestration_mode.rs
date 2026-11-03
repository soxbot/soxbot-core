//! TC-B2-1（#100 AC-2）：`orchestration` 语义落地——mode 值域 fail-closed + wire 向后兼容
//! + 节点生命周期事件（M1b 批次 B 扩展，append-only）编解码。

use soxbot_protocol::frame::{encode, Frame, FrameDecoder};
use soxbot_protocol::negotiate::{route_client_message, ClientRoute};
use soxbot_protocol::{parse_orchestration_mode, v1, ORCHESTRATION_MODE_SEQUENTIAL};

/// 编码 + 一次性解码往返（帧级；喂完整 wire 字节 ⇒ 恰 1 条结果）。
fn round_trip(env: &Frame) -> Frame {
    let bytes = encode(env);
    let mut decoder = FrameDecoder::new();
    let mut outcomes = decoder.feed(&bytes);
    assert_eq!(outcomes.len(), 1, "整帧输入必须恰产出 1 条结果");
    match outcomes.remove(0) {
        Ok(frame) => frame,
        Err(e) => panic!("解码失败：{e}"),
    }
}

/// AC-2：`mode=sequential` 可接受；未知值/空串 fail-closed 拒绝（**T5-G**：错误结构化，
/// `OrchestrationModeError.mode` 携带原样输入；文案渲染归消费边，本测试断言结构化字段）。
#[test]
fn tc_b2_1_mode_value_domain() {
    assert_eq!(parse_orchestration_mode("sequential"), Ok(()));
    for bad in ["parallel", "", "SEQUENTIAL", "seq", "dag"] {
        let err = parse_orchestration_mode(bad).expect_err("值域外必须拒绝");
        assert_eq!(err.mode, bad, "错误必须携带原样输入（便于定位）");
    }
    assert_eq!(ORCHESTRATION_MODE_SEQUENTIAL, "sequential");
}

/// AC-2 wire 兼容：M1a 形态（`orchestration=None`）解码不受影响；`mode` 保持 string（无 wire 迁移）。
#[test]
fn tc_b2_1_wire_back_compat() {
    let legacy = v1::RunStart {
        goal: "旧会话目标".into(),
        session_id: "s-1".into(),
        orchestration: None,
    };
    let back = round_trip(&Frame {
        seq: 1,
        body: Some(v1::envelope::Body::RunStart(legacy)),
    });
    match back.body {
        Some(v1::envelope::Body::RunStart(rs)) => {
            assert_eq!(rs.goal, "旧会话目标");
            assert!(rs.orchestration.is_none(), "M1a 形态保持 None");
        }
        other => panic!("路由错帧：{other:?}"),
    }
    // 空结构：字段在、mode 空串（proto3 默认）——解码层不炸，运行时值域校验负责拒绝。
    let empty = v1::Orchestration::default();
    assert_eq!(empty.mode, "");
    assert!(parse_orchestration_mode(&empty.mode).is_err());
}

/// §4.3 journal 扩展：NodeStarted/NodeFinished append-only 编解码往返 + 新 RunStatus 变体。
#[test]
fn tc_b2_1_node_lifecycle_events() {
    let started = v1::Envelope {
        seq: 7,
        body: Some(v1::envelope::Body::NodeStarted(v1::NodeStarted {
            run_id: "r-1".into(),
            node_id: "n-a".into(),
        })),
    };
    let finished = v1::Envelope {
        seq: 8,
        body: Some(v1::envelope::Body::NodeFinished(v1::NodeFinished {
            run_id: "r-1".into(),
            node_id: "n-a".into(),
            ok: false,
            status: v1::RunStatus::Skipped as i32,
        })),
    };
    let back_started = round_trip(&started);
    match back_started.body {
        Some(v1::envelope::Body::NodeStarted(n)) => {
            assert_eq!(n.run_id, "r-1");
            assert_eq!(n.node_id, "n-a");
        }
        other => panic!("路由错帧：{other:?}"),
    }
    let back_finished = round_trip(&finished);
    match back_finished.body {
        Some(v1::envelope::Body::NodeFinished(n)) => {
            assert_eq!(n.node_id, "n-a");
            assert!(!n.ok);
            assert_eq!(n.status, v1::RunStatus::Skipped as i32);
        }
        other => panic!("路由错帧：{other:?}"),
    }
    // 新终态变体可从 i32 往返（journal 重放器依赖；append-only 编号）。
    assert_eq!(v1::RunStatus::try_from(6), Ok(v1::RunStatus::Skipped));
    assert_eq!(v1::RunStatus::try_from(7), Ok(v1::RunStatus::Suspended));
}

/// 路由纪律（#67 穷尽 match 延续）：Node* 事件由客户端发往服务端 = 方向不符 ⇒ 结构化 UNSUPPORTED。
#[test]
fn tc_b2_1_node_events_route_unsupported_from_client() {
    let env = v1::Envelope {
        seq: 9,
        body: Some(v1::envelope::Body::NodeStarted(v1::NodeStarted::default())),
    };
    assert_eq!(
        route_client_message(&env),
        ClientRoute::Unsupported
    );
}
