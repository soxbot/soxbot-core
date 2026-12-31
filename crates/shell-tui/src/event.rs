//! TUI 事件输入（裁定 #2）：状态机的唯一驱动源。
//!
//! protocol 只有 frame/negotiate 无领域事件——**桥接（runtime/protocol 事件 →
//! `TuiEvent`）在 cli 侧 `tui_bridge::translate_run_event`**（本 crate 不依赖 core/protocol）；
//! 本枚举是 shell-tui 本地的渲染输入契约。

/// 状态机输入事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TuiEvent {
    /// 用户提交输入（Enter）：idle→thinking；done/failed 两跳回 thinking（裁定 #3）。
    UserSubmitted,
    /// 需要工具：thinking→tool。
    ToolCalled,
    /// 命中审批（bash）：tool→approval。
    ApprovalRequired,
    /// 审批允许：approval→tool。
    ApprovalAllowed,
    /// 审批拒绝（换方案）：approval→thinking。
    ApprovalDenied,
    /// 写产物：tool→producing。
    ProducingStarted,
    /// Run 完成：producing→done 或 thinking→done。
    RunCompleted,
    /// Run 失败：thinking/producing→failed。
    RunFailed,
    /// Esc 取消（级联，裁定 #2）：任何运行态→failed。
    Cancelled,
    /// 显式回 idle：done/failed→idle（T9 结果帧刷完后调用，裁定 #3）。
    AckReturn,
    /// 排队通知（T2 `RunGate::on_queued` 桥接）：**不改变状态**（裁定 #4），
    /// 渲染层显示排队行。
    Queued { position: usize },
    /// 用量上报（T12 桥接）：**不改变状态**（裁定 #5），渲染层显示用量。
    /// `input`/`output` = 累计**真实** token（#136 TUI-2：footer `↑in ↓out`；0=无真值）。
    Usage {
        used: u64,
        limit: u64,
        input: u64,
        output: u64,
        /// #198 T2：累计真实缓存分项（成本计价用；0=无真值）。
        cache_read: u64,
        cache_write: u64,
    },
    /// 节点进度（#100-T6 桥接）：**不改变状态**，渲染层显示节点计数行。
    NodeProgress { done: usize, total: usize },
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 事件枚举可用作状态机输入（Clone/PartialEq 供测试与去重）。
    #[test]
    fn event_is_comparable_and_clonable() {
        let e = TuiEvent::Queued { position: 2 };
        assert_eq!(e.clone(), TuiEvent::Queued { position: 2 });
        assert_ne!(e, TuiEvent::UserSubmitted);
    }
}
