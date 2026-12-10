//! #207 M3（G3）：单元退回五元组——`UnitVerdict`。
//!
//! 依据 Hanako 模式 7（退回单元不退回整批）：delegate 子任务失败回传**结构化**
//! 五元组（UNIT/VERDICT/REASON/EVIDENCE/SCOPE），父模型据此只退回失败单元，
//! 不重跑整批；同一单元 3 次不绿 ⇒ 升级（问题在计划层，循环看不见计划）。
//!
//! 设计要点（#207 §3）：
//! - **UNIT id 父侧分配**（probe id / probe_ids 索引）——子模型只回填，防失真；
//! - **schema fail-closed**：verdict 非法值 ⇒ 拒收并 fail-loud，不静默补默认；
//! - **SCOPE 默认 `ThisUnitOnly`**；扩张须说明传染路径（AC-6）；
//! - evidence/reason 截断有上限（TC-5-1）。

use crate::agent::report::StopReason;

/// 一次子代理结算的退回裁决（五元组；#207 AC-1）。
///
/// 构造经 [`UnitVerdict::from_settlement`]（fail-closed 入口：失败结算 ⇒ verdict
/// 由 `stop_reason` 映射，REASON/EVIDENCE 从子结果文本截取）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitVerdict {
    /// 哪个单元（父侧分配的稳定 id：单任务 = `sub-N`，批量 = `sub-N-M`；子只回填）。
    pub unit: String,
    /// 结算裁决（五元组之 VERDICT）。
    pub verdict: Verdict,
    /// 一句话原因（≤[`REASON_MAX`] 字符，超限截断并标注 [truncated]）。
    pub reason: String,
    /// 可复查的输出片段（≤[`EVIDENCE_MAX`] 字符，超限截断并标注）。
    pub evidence: String,
    /// 受影响范围（显式有界；默认 [`Scope::ThisUnitOnly`]）。
    pub scope: Scope,
    /// 第几次结算（1 起计数；随 run 存活——#207 风险表「计数不跨 run」）。
    pub attempt: u8,
}

/// reason 截断上限。
pub const REASON_MAX: usize = 200;
/// evidence 截断上限（TC-5-1：截断且标注）。
pub const EVIDENCE_MAX: usize = 2000;

/// 同一单元重试上限（第 [`MAX_ATTEMPTS`] 次仍失败 ⇒ 升级，不再重试——AC-4）。
pub const MAX_ATTEMPTS: u8 = 3;

/// 结算裁决值（五元组之 VERDICT；wire/journal 稳定串 snake_case）。
///
/// **只三值**。schema fail-closed：settle 侧 verdict 由 `stop_reason` **映射**而非
/// 子模型自报（#207 风险表「自报失真」的根除——映射面见 [`Verdict::from_stop_reason`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// 子任务按 brief 达成（settle `ok=true`）。
    Pass,
    /// 子任务失败（可重试——父模型带 evidence 只重试该单元）。
    Fail,
    /// 子任务被挡（不可原地重试——换法或升级）。
    Blocked,
}

impl Verdict {
    /// wire/journal 稳定串。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Pass => "pass",
            Verdict::Fail => "fail",
            Verdict::Blocked => "blocked",
        }
    }

    /// **schema 映射（单一判定源）**：`stop_reason` → VERDICT。
    ///
    /// - `Completed` ⇒ [`Verdict::Pass`]（settle `ok=true` 同义——#201 D2 不变量）；
    /// - `Aborted` ⇒ [`Verdict::Blocked`]（取消 ⇒ 别原地重试，#201 语义）；
    /// - `Refusal` ⇒ [`Verdict::Blocked`]（子模型拒绝 ⇒ 原地重试无效）；
    /// - `MaxTokens` ⇒ [`Verdict::Fail`]（可重试：缩短 brief 重派）；
    /// - `Error` ⇒ [`Verdict::Fail`]（可重试：provider/轮次上限等瞬态）。
    #[must_use]
    pub fn from_stop_reason(stop: StopReason) -> Self {
        match stop {
            StopReason::Completed => Verdict::Pass,
            StopReason::Aborted | StopReason::Refusal => Verdict::Blocked,
            StopReason::MaxTokens | StopReason::Error => Verdict::Fail,
        }
    }
}

/// 受影响范围（五元组之 SCOPE；显式有界——防失败单元连坐整批）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// 仅本单元（默认——父模型重试目标 = 该 UNIT）。
    ThisUnitOnly,
    /// 本单元 + 显式列出的下游单元（REASON 须说明传染路径）。
    PlusDownstream,
    /// 整个计划（REASON 须说明传染路径——AC-6）。
    WholePlan,
}

impl Scope {
    /// wire/journal 稳定串。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Scope::ThisUnitOnly => "this-unit-only",
            Scope::PlusDownstream => "plus-downstream",
            Scope::WholePlan => "whole-plan",
        }
    }
}

/// 截断：超 [`max`] 字符（按字符计，非字节——中文安全）⇒ 截断并标注 `[truncated]`。
#[must_use]
pub fn clamp_str(s: &str, max: usize) -> String {
    if s.chars().count() > max {
        let cut: String = s.chars().take(max).collect();
        format!("{cut} [truncated]")
    } else {
        s.to_string()
    }
}

impl UnitVerdict {
    /// 从一次子代理结算构造五元组（fail-closed 入口）。
    ///
    /// - VERDICT 由 `stop_reason` 映射（不从子文本猜——schema 单一判定源）；
    /// - REASON/EVIDENCE 从子结果文本截取（截断上限见常量）；
    /// - SCOPE 恒 [`Scope::ThisUnitOnly`]（默认；扩张须父模型在**决策面**显式说明，
    ///   本结构不收模型自报的 scope——防「失败单元自证影响面小/大」失真）。
    #[must_use]
    pub fn from_settlement(
        unit: String,
        ok: bool,
        stop: StopReason,
        result_text: &str,
        attempt: u8,
    ) -> Self {
        let verdict = if ok {
            Verdict::Pass
        } else {
            Verdict::from_stop_reason(stop)
        };
        let first_line = result_text.lines().next().unwrap_or("").trim();
        let reason = if first_line.is_empty() {
            format!("subagent settlement failed (stop_reason={})", stop.as_str())
        } else {
            clamp_str(first_line, REASON_MAX)
        };
        Self {
            unit,
            verdict,
            reason,
            evidence: clamp_str(result_text, EVIDENCE_MAX),
            scope: Scope::ThisUnitOnly,
            attempt,
        }
    }

    /// 父模型面渲染（tool_result 正文追加段；稳定格式供模型与测试双消费）。
    ///
    /// 格式（D 层测试钉死）：
    /// ```text
    /// [VERDICT unit=<id> verdict=<v> scope=<s> attempt=<n>]
    /// reason: <reason>
    /// evidence:
    /// <evidence>
    /// ```
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = format!(
            "[VERDICT unit={} verdict={} scope={} attempt={}]",
            self.unit,
            self.verdict.as_str(),
            self.scope.as_str(),
            self.attempt
        );
        if self.scope != Scope::ThisUnitOnly {
            out.push_str(&format!(
                "\nscope note: non-default scope requires an explanation of how the failure propagates in the reason"
            ));
        }
        out.push_str(&format!(
            "\nreason: {}\nevidence:\n{}",
            self.reason, self.evidence
        ));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t1_pass_settlement_maps_to_pass() {
        let v = UnitVerdict::from_settlement(
            "sub-1".into(),
            true,
            StopReason::Completed,
            "done, files written",
            1,
        );
        assert_eq!(v.verdict, Verdict::Pass);
        assert_eq!(v.scope, Scope::ThisUnitOnly);
        assert_eq!(v.attempt, 1);
    }

    #[test]
    fn t2_stop_reason_mapping_fail_closed() {
        // #201 D2 不变量：ok ⇔ Completed。五态映射全钉死（TC-2-1 同族）。
        assert_eq!(
            Verdict::from_stop_reason(StopReason::Completed),
            Verdict::Pass
        );
        assert_eq!(
            Verdict::from_stop_reason(StopReason::Aborted),
            Verdict::Blocked
        );
        assert_eq!(
            Verdict::from_stop_reason(StopReason::Refusal),
            Verdict::Blocked
        );
        assert_eq!(
            Verdict::from_stop_reason(StopReason::MaxTokens),
            Verdict::Fail
        );
        assert_eq!(Verdict::from_stop_reason(StopReason::Error), Verdict::Fail);
    }

    #[test]
    fn t3_evidence_truncated_and_marked() {
        let long = "x".repeat(EVIDENCE_MAX + 500);
        let v = UnitVerdict::from_settlement("sub-1".into(), false, StopReason::Error, &long, 1);
        assert!(v.evidence.ends_with("[truncated]"));
        assert!(v.evidence.chars().count() <= EVIDENCE_MAX + " [truncated]".len());
        assert!(v.evidence.chars().count() > EVIDENCE_MAX);
    }

    #[test]
    fn t4_render_format_stable() {
        let v = UnitVerdict::from_settlement(
            "sub-1-2".into(),
            false,
            StopReason::Error,
            "boom at line 3",
            2,
        );
        let r = v.render();
        assert!(
            r.starts_with("[VERDICT unit=sub-1-2 verdict=fail scope=this-unit-only attempt=2]")
        );
        assert!(r.contains("reason: boom at line 3"));
        assert!(r.contains("evidence:\nboom at line 3"));
    }

    #[test]
    fn t5_scope_as_str_stable_wire() {
        assert_eq!(Scope::ThisUnitOnly.as_str(), "this-unit-only");
        assert_eq!(Scope::PlusDownstream.as_str(), "plus-downstream");
        assert_eq!(Scope::WholePlan.as_str(), "whole-plan");
        assert_eq!(Verdict::Pass.as_str(), "pass");
        assert_eq!(Verdict::Fail.as_str(), "fail");
        assert_eq!(Verdict::Blocked.as_str(), "blocked");
    }

    #[test]
    fn t6_empty_text_synthesizes_reason() {
        let v = UnitVerdict::from_settlement("sub-9".into(), false, StopReason::Aborted, "", 1);
        assert!(v.reason.contains("stop_reason=aborted"));
    }

    #[test]
    fn t7_multiline_reason_takes_first_line_only() {
        let v = UnitVerdict::from_settlement(
            "sub-1".into(),
            false,
            StopReason::Error,
            "first line\nsecond line\nthird",
            1,
        );
        assert_eq!(v.reason, "first line");
        assert!(v.evidence.contains("second line"));
    }

    #[test]
    fn t8_cjk_reason_no_panics_byte_safe() {
        let zh = "证".repeat(REASON_MAX + 10);
        let v = UnitVerdict::from_settlement("sub-1".into(), false, StopReason::Error, &zh, 1);
        assert!(v.reason.ends_with("[truncated]"));
        assert!(v.reason.chars().count() <= REASON_MAX + " [truncated]".len());
    }
}
