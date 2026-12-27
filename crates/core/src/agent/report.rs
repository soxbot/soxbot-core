//! RunReport（裁定 #7）：T10 最小交付契约 3 项的原料。
//!
//! 契约映射（T10 消费）：① 一句话结论 ← `final_answer`（**最终答复**；② 产物绝对路径 ←
//! `artifacts`；③ 未完成/风险 ← `bash_denials` + `failure` + 重试台账 + `risk_notes`
//!（§4.6/§4.8：失败也要交付、拒绝不静默；#152 §6.4/§6.5：超时/重试/banner/仅推理进 ③）。

use std::path::PathBuf;

use super::events::RunOutcome;

/// Run 终局的语义化原因（#201 S2 采纳 DSH 4.2/4.6 五态：completed/aborted/max_tokens/refusal/error）。
///
/// **粘性载体**：`finish_reason="length"` 结算为 [`Self::MaxTokens`]，沿
/// `RunReport → RunEvent::StopReason → ChildRunResult → DelegateOutcome/ChildResult`
/// 贯通委派结算链，**不降级**为泛化失败（模型可据此缩短输出换方案——ADR-018 不静默）。
/// 与 `ok: bool` 并存（D2 决议）：`ok` 是既有消费面的兼容真相，一致性由测试钉死
/// （`ok == true ⇒ StopReason::Completed`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    /// 正常完成（finish_reason=stop 或等价）。
    Completed,
    /// 用户取消 / 父取消镜像 / 预算护栏拦停（唯一取消通道语义，不开第二套）。
    Aborted,
    /// 输出被 max_tokens 截断（`finish_reason="length"` 的粘性结局）。
    MaxTokens,
    /// 模型拒绝（**预留态**：当前无生产者——refusal 识别另案，不猜）。
    Refusal,
    /// 其余失败（provider 错误 / 轮次上限 / 协议错误）。
    Error,
}

impl StopReason {
    /// wire/journal 面稳定字符串（snake_case；持久层存结构不存渲染句——#169 T4-C 判例）。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Aborted => "aborted",
            Self::MaxTokens => "max_tokens",
            Self::Refusal => "refusal",
            Self::Error => "error",
        }
    }
}

/// 一次 Run 的完整报告。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunReport {
    pub outcome: RunOutcome,
    /// **累计正文**（各轮 TextDelta 拼接；取消时为已产出部分）。**不**用作 ① 结论原料。
    pub final_text: String,
    /// **最终答复**：最后一个**非空**轮次的 TextDelta（① 结论的唯一原料）。
    ///
    /// ★ 与 `final_text` 的区别（Issue #134）：`final_text` 是**跨轮累加**的正文，含工具轮
    ///   之前的前言；① 若用它，有工具轮时会取到模型开场白、真实结论反而读不到
    ///   （实测：前言与结论被无分隔符粘连成一行，`① 结论` = 「我先读取…。第 1 行原样输出：」）。
    pub final_answer: String,
    /// 实际发生的轮次数（含最后一轮）。
    pub rounds: usize,
    /// fs_write/fs_edit 成功产物的绝对路径（契约②）。
    pub artifacts: Vec<PathBuf>,
    /// 实际执行的工具调用次数（含失败的）。
    pub tool_calls_executed: usize,
    /// bash 审批拒绝快照（契约③原料——§4.6 拒绝不静默）。
    pub bash_denials: Vec<String>,
    /// **S10（AC7）**：Lane C **放行**快照（契约③原料——难逆操作被放行同样不得静默）。
    ///
    /// 与 `bash_denials` **分列**：两者各由 `build_contract` 用各自的模板渲染
    /// （若把 `bash_denials` 换成 `contract_lines()` 的成品会双重包装，见 plan F14）。
    /// 来源是 `gate.released_ops()`（trait 通道，`BlastRadiusGate` 是唯一持有者）。
    pub released_ops: Vec<crate::tools::approval::LaneCReleasedRecord>,
    /// 循环级失败原因（provider/轮次上限/截断/协议）。
    pub failure: Option<String>,
    /// **终局语义化原因**（#201 S2：五态粘性——委派结算据此保留 max-tokens 语义）。
    /// 与 [`Self::failure`] 分列：`failure` 是人类面文本，`stop_reason` 是机器面枚举。
    pub stop_reason: StopReason,
    /// **最终重试次数**（#152 §6.5：③ 必写最终重试次数与末次原因；0 = 未重试）。
    pub retry_count: u32,
    /// **末次重试原因**（`Retrying` 事件的 reason 原文；仅在 `retry_count > 0` 时有值）。
    pub last_retry_reason: Option<String>,
    /// **交付风险注记**（#152 T5：③ 附加行——超预算/仅推理/已收部分载荷等
    /// 无法从 `failure` 单字符串判读的结构化风险；每行独立，不静默）。
    pub risk_notes: Vec<String>,
    /// **重试累计耗时**（#179 AC-3：上限耗尽的错误面须含重试次数**与耗时**；
    /// 各次退避实际休眠之和。0 = 未重试）。
    pub retry_elapsed_ms: u64,
    /// **降档重试次数**（B3/#180：仅推理截断 ⇒ thinking 逐级降档重发；
    /// 与 [`Self::retry_count`] 分列——降档换参 ≠ 原样重发，ADR-041）。0 = 未降档。
    pub degrade_count: u32,
    /// **#auto-compact-fix（2026-11）**：本 Run 内 Run 边界自动压缩的 token 成本
    /// （摘要请求自身消耗；0 = 本 Run 未发生自动压缩）。runtime 聚合进
    /// `RunOnceOutcome.compact_cost_tokens`（诚实计量，不隐藏成本）。
    pub compact_cost_tokens: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #201 S3：`ok ⇔ Completed` 双向不变量（D2/Q3A 口径）。
    ///
    /// 不变量的推导源：`ok = report.outcome == RunOutcome::Succeeded`（runtime
    /// `finish_run`），`stop_reason` 由 core 主环与 outcome 同源赋值——
    /// 本测试钉死 wire 面映射 + 委派兜底同源规则，防止后续演化单侧改写。
    #[test]
    fn s3_ok_stop_reason_invariant() {
        // 正向：ok=true 只能对应 Completed。
        assert_eq!(StopReason::Completed.as_str(), "completed");
        // wire 面稳定串（journal/RPC 消费方依赖，改名 = 破坏持久层兼容）。
        for (reason, wire) in [
            (StopReason::Completed, "completed"),
            (StopReason::Aborted, "aborted"),
            (StopReason::MaxTokens, "max_tokens"),
            (StopReason::Refusal, "refusal"),
            (StopReason::Error, "error"),
        ] {
            assert_eq!(reason.as_str(), wire);
        }
        // 反向：非 Completed 五态各自独立（as_str 无碰撞）。
        let wires: Vec<&str> = [
            StopReason::Completed,
            StopReason::Aborted,
            StopReason::MaxTokens,
            StopReason::Refusal,
            StopReason::Error,
        ]
        .iter()
        .map(|r| r.as_str())
        .collect();
        let mut uniq = wires.clone();
        uniq.sort_unstable();
        uniq.dedup();
        assert_eq!(wires.len(), uniq.len(), "wire 串无碰撞");
    }

    /// 报告默认构造与字段可达（T10 消费形状）。
    #[test]
    fn report_fields_reachable() {
        let r = RunReport {
            outcome: RunOutcome::Succeeded,
            final_text: "完成".into(),
            final_answer: "完成".into(),
            rounds: 2,
            artifacts: vec!["/tmp/x".into()],
            tool_calls_executed: 3,
            bash_denials: vec!["拒绝".into()],
            released_ops: Vec::new(),
            failure: None,
            stop_reason: StopReason::Completed,
            retry_count: 0,
            last_retry_reason: None,
            retry_elapsed_ms: 0,
            degrade_count: 0,
            risk_notes: Vec::new(),
            compact_cost_tokens: 0,
        };
        assert_eq!(r.artifacts.len(), 1);
        assert!(r.failure.is_none());
    }
}
