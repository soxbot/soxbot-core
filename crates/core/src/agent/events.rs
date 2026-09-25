//! Run 事件流（裁定 #5）：回调注入，T7 TUI 与 T10 契约消费。

/// Run 终态（"失败也要交付"——失败/取消同样进事件流与 RunReport）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunOutcome {
    /// 正常完成（finish_reason=stop 或等价）。
    Succeeded,
    /// 循环级失败（provider 错误 / 轮次上限 / 输出截断 / 协议错误）。
    Failed(String),
    /// 用户取消（§4.9：已产出部分保留）。
    Cancelled,
}

/// Run 事件（循环过程与终态的统一流）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunEvent {
    /// 轮次开始（1-based）。
    RoundStarted(usize),
    /// 正文增量（透传）。
    TextDelta(String),
    /// 推理增量（透传）。
    ReasoningDelta(String),
    /// 工具开始执行。
    ToolStarted { name: String },
    /// 工具执行结束（ok=false ⇒ 错误已入史，模型可换方案）。
    ToolFinished { name: String, ok: bool },
    /// 用量上报（AC-12 数据源；used 为累计估算）。
    Usage { used: u64, limit: u64 },
    /// 节点开始执行（#100-T3 拓扑驱动；多节点编排）。done/total 供 TUI 计数（T6）。
    NodeStarted {
        node_id: String,
        done: usize,
        total: usize,
    },
    /// 节点执行结束（ok=false ⇒ 失败或被传播跳过；无 NodeStarted 的 NodeFinished = 跳过语义）。
    NodeFinished {
        node_id: String,
        ok: bool,
        done: usize,
        total: usize,
    },
    /// Run 结束（每次 Run 恰好一次）。
    Finished(RunOutcome),
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 事件可比较/克隆（测试断言与回调分发用）。
    #[test]
    fn events_are_comparable() {
        let e = RunEvent::ToolStarted {
            name: "fs_read".into(),
        };
        assert_eq!(e.clone(), e);
        assert_ne!(RunOutcome::Succeeded, RunOutcome::Cancelled);
        assert_ne!(
            RunEvent::Finished(RunOutcome::Succeeded),
            RunEvent::Finished(RunOutcome::Cancelled)
        );
    }
}
