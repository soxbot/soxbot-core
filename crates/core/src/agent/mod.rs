//! `core::agent`：agent 执行循环与 Run 状态机（T12，Epic #3 §4.4/§4.9）。
//!
//! 循环：发送 → 流式透传 + 工具调用聚合（provider 层 `ToolCallAccumulator`）→
//! `finish_reason` 分流（stop ⇒ 完成 / tool_calls ⇒ 执行工具入史续轮 /
//! length ⇒ 截断失败）。**工具执行错误入史不致命**（§4.9：agent 换方案）；
//! 仅循环级故障（provider/轮次上限/取消）才 Failed/Cancelled。
//!
//! - Run 状态机：`Running → Succeeded | Failed | Cancelled`（AtomicBool 取消
//!   检查点：每轮开始 + 每个工具执行前——§4.9 级联取消、已产出部分保留）；
//! - `RunEvent` 回调流：T7 TUI 与 T10 契约消费；`Usage` 事件为 AC-12 数据源；
//! - `RunReport`：T10 最小交付契约 3 项的原料（结论/产物/风险）。

/// 模块名（Issue #4 §4.1 的目录约定）。
pub const NAME: &str = "agent";

/// #201 S4（4.3）：pre-step 准入 waterfall（钩子面 registry + 双词决策）。
pub mod admission;
pub mod advisor;
pub mod bg_registry;
/// agent-autonomy-loop S3：检查分级（L0/L1/L2 选择 + L0 超限降级台账）。
pub mod checks;
pub mod classifier;
pub mod compact;
pub mod contract;
/// ADR-033 M4 slice 1：council 顾问团（`council` 工具 + N 路 advisor 并行）。
pub mod council;
/// #173 M4：子 agent 委派（`delegate` 工具 + 交接 seam）。
pub mod delegate;
pub mod events;
pub mod guardian;
pub mod learning_edge;
/// 约束库离线复核（dream）—— P1 / plan-memory-dream。
pub mod memory_dream;
/// 模型循环检测（业主 2026-11 Q7A：先提醒、再中止）。
pub mod loop_guard;
/// `/loop` 引擎（S6）。文件名 `loop.rs` 是关键字，用 path 属性注册。
#[path = "loop.rs"]
pub mod loop_engine;
pub mod report;
pub mod run;
/// 统一任务巡检（业主 2026-11：卡住探测 + 超时判定，纯逻辑可单测）。
pub mod supervisor;
/// 超时预算升级账本（业主 2026-12：超时后指数放大超时、次数有界，纯逻辑可单测）。
pub mod timeout_budget;
pub mod verdict;

pub use admission::{GateDecision, PreStepHook, PreStepRegistry};
pub use contract::{build_contract, format_contract};
pub use events::{RunEvent, RunOutcome, SecurityClass, SecurityDecision, StallAxis};
pub use guardian::{
    BASE_BACKOFF_SECS, GuardianDecision, GuardianLedger, MAX_RESTARTS, restart_backoff_secs,
};
pub use report::{RunReport, StopReason};
pub use run::{
    AgentLoop, MAX_CONTINUE_WITHOUT_CONTRACT, MAX_TOOL_ROUNDS, RETRY_BACKOFF, run_council,
};
pub use supervisor::{IDLE_FAIL_SECS, IDLE_WARN_SECS, SupervisorVerdict, TaskSupervisor, TrackedKind};

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-AC1-2：模块骨架按 Issue #4 §4.1 建立。
    #[test]
    fn tc_ac1_2_module_name() {
        assert_eq!(NAME, "agent");
    }

    /// 常量口径：轮次上限 10000（业主指示取消限制，保留极端防失控兜底）。
    #[test]
    fn tc_f11_2_max_tool_rounds_is_10000() {
        assert_eq!(MAX_TOOL_ROUNDS, 10000);
    }
}
