//! #92 验收加强测试（S6，test-acceptor 新增）：
//! 既有回归 `openai_stream_role_only_chunk_must_not_terminate_early`（client.rs 内联）的
//! 字节序中 role-only/usage-only 块位于 Done **之后**——修复后 `finished=true` 使其后行
//! 永不被读取，故 AC-1 字面 Given（role-only 块**后随** finish_reason 块）与 AC-3 的
//! usage-only → [DONE]/EOF 收尾路径未被直接断言。本文件按真实网关顺序补齐：
//! - AC-1：tool_calls 流 → role-only → 独立 finish_reason 块 ⇒ 不提前收尾，Done 携带原因；
//! - AC-3：usage-only 块 ⇒ 跳过，[DONE]（与 EOF 两形态）收尾，中途不得冒出 Done。

use soxbot_core::provider::{Api, ChatStream, StreamEvent};

/// AC-1（真实网关顺序：role-only 在 finish_reason 块**之前**）：
/// role-only 空载荷不得制造假 Done 提前收尾——其后独立 finish_reason 块必须可达，
/// 且 Done 携带 finish_reason="tool_calls"。
#[test]
fn issue92_role_only_then_finish_reason_chunk_not_terminated_early() {
    let sse = "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"c1\",\"function\":{\"name\":\"fs_edit\",\"arguments\":\"{}\"}}]}}]}\n\n\
data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n\
data: [DONE]\n\n";
    let events: Vec<StreamEvent> = ChatStream::from_sse_text(Api::OpenAiCompletions, sse)
        .map(|ev| ev.expect("事件应成功"))
        .collect();
    // 期望恰好两个事件：tool 增量 → Done（role-only 不产生事件、不收尾）。
    // 若 role-only 制造假 Done（旧缺陷），此处会是 [tool, Done{None}] 且
    // finish_reason 块永远读不到——断言精确序列 + 原因即锁死该行为。
    assert_eq!(events.len(), 2, "role-only 不得提前收尾：{events:?}");
    match &events[0] {
        StreamEvent::ToolCallDelta { id, name, .. } => {
            assert_eq!(id.as_deref(), Some("c1"));
            assert_eq!(name.as_deref(), Some("fs_edit"));
        }
        other => panic!("首事件应为 ToolCallDelta：{other:?}"),
    }
    match &events[1] {
        StreamEvent::Done { finish_reason } => {
            assert_eq!(
                finish_reason.as_deref(),
                Some("tool_calls"),
                "Done 必须携带真实 finish_reason：{events:?}"
            );
        }
        other => panic!("第二事件应为 Done：{other:?}"),
    }
}

/// AC-3（[DONE] 形态）：usage-only 块跳过、不收尾——中途不得冒出 Done，
/// 由 [DONE] 收尾（Done{finish_reason:None}）。
#[test]
fn issue92_usage_only_chunk_skipped_until_done_marker() {
    let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n\
data: {\"usage\":{\"total_tokens\":9}}\n\n\
data: [DONE]\n\n";
    let events: Vec<StreamEvent> = ChatStream::from_sse_text(Api::OpenAiCompletions, sse)
        .map(|ev| ev.expect("事件应成功"))
        .collect();
    // usage-only 不得产生事件也不得触发假 Done（否则 events[1] 会是提前 Done）。
    assert_eq!(events.len(), 2, "usage-only 应被跳过：{events:?}");
    match &events[0] {
        StreamEvent::TextDelta(t) => assert_eq!(t, "hi"),
        other => panic!("首事件应为 TextDelta：{other:?}"),
    }
    match &events[1] {
        StreamEvent::Done { finish_reason } => assert_eq!(finish_reason, &None),
        other => panic!("第二事件应为 [DONE] 收尾 Done{{None}}：{other:?}"),
    }
}

/// AC-3（EOF 形态）：无 [DONE]、usage-only 在末尾 ⇒ EOF 兜底 Done{None}
/// （llama.cpp 行为差异容忍语义在 #92 修复后保留）。
#[test]
fn issue92_usage_only_then_eof_still_yields_done() {
    let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\n\
data: {\"usage\":{\"total_tokens\":7}}\n\n";
    let events: Vec<StreamEvent> = ChatStream::from_sse_text(Api::OpenAiCompletions, sse)
        .map(|ev| ev.expect("事件应成功"))
        .collect();
    assert_eq!(events.len(), 2, "EOF 应兜底 Done：{events:?}");
    match &events[0] {
        StreamEvent::TextDelta(t) => assert_eq!(t, "ok"),
        other => panic!("首事件应为 TextDelta：{other:?}"),
    }
    match &events[1] {
        StreamEvent::Done {
            finish_reason: None,
        } => {}
        other => panic!("EOF 兜底应为 Done{{None}}：{other:?}"),
    }
}
