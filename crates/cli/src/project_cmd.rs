//! Project Harness 诊断端口（#229 T10 的 `soxbot project status|policy`，
//! 与 #231 W4 的 TUI `/project` **同一份**文本）。
//!
//! 为什么抽到 lib：TUI 的 `/project` 要「打印诊断视图（同 `soxbot project status`）」
//! （AC-4）。若 TUI 另写一份渲染，就是同一份诊断两个计算点——改一处另一处漂。
//! 这里只有一个 `project_diagnostics(action) -> String`，CLI 与 TUI 都调它。
//!
//! 只读：不落盘、不改状态、不读库（阈值从 `project` 模块的常量派生）。

use crate::ProjectAction;

/// 诊断文本（**只读**；`status` 与 `policy` 两个动作）。
#[must_use]
pub fn project_diagnostics(action: &ProjectAction) -> String {
    use soxbot_core::project as p;
    let mut out = String::new();
    match action {
        ProjectAction::Status => {
            out.push_str("project harness diagnostics (read-only)\n");
            out.push('\n');
            // 六终态从枚举派生（不手写副本：改 `TurnOutcome` 时这里跟着变）。
            let outcomes: Vec<&str> = [
                p::TurnOutcome::Continue,
                p::TurnOutcome::WaitForWake {
                    kind: p::WakeKind::TimeLimit,
                    deadline_ms: 0,
                },
                p::TurnOutcome::WaitForUser {
                    question: String::new(),
                    deadline_ms: 0,
                },
                p::TurnOutcome::Completed {
                    result: String::new(),
                    artifacts: Vec::new(),
                    requires_followup: false,
                },
                p::TurnOutcome::Failed {
                    reason: String::new(),
                    recoverable: false,
                },
                p::TurnOutcome::Cancelled,
            ]
            .iter()
            .map(|o| o.wire_name())
            .collect();
            out.push_str(&format!(
                "[turn] six terminal outcomes: {}\n",
                outcomes.join(" | ")
            ));
            out.push_str(&format!(
                "[wake] kinds: time_limit | quiet | catch_up; min time-limit wake {} ms\n",
                p::MIN_TIME_LIMIT_WAKE_MS
            ));
            out.push_str(&format!(
                "[notify] kinds: needs_you | finished | failed; thresholds: active <= {} ms, away > {} ms (defaults)\n",
                p::ACTIVE_CONVERSATION_WINDOW_MS,
                p::AWAY_AFTER_MS
            ));
            out.push_str("[context] source kinds (injection order):\n");
            for kind in p::ContextSourceKind::ALL {
                out.push_str(&format!("  {}. {}\n", kind.rank(), kind.label()));
            }
            out.push_str(&format!(
                "[memory] limits: doc <= {} bytes, description < {} chars (defaults, injectable)\n",
                p::MEMORY_DOC_MAX_BYTES,
                p::MEMORY_DESCRIPTION_MAX_CHARS
            ));
            out.push_str(&format!(
                "[memory] statuses: {}\n",
                p::MemoryStatus::ALL
                    .iter()
                    .map(|s| s.wire_name())
                    .collect::<Vec<_>>()
                    .join(" | ")
            ));
            out.push_str("[binding] roles: primary | child (only primary may mutate thread state)\n");
            // 策略层序从枚举派生。
            let layers: Vec<&str> = p::PolicyLayer::ALL.iter().map(|l| l.label()).collect();
            out.push_str(&format!(
                "[binding] policy layers: {}\n",
                layers.join(" < ")
            ));
        }
        ProjectAction::Policy => {
            // 默认空栈的生效策略（每项来源层可诊断 —— AC-8）。
            let stack = p::PolicyStack::default();
            let eff = p::resolve_policy(&stack);
            out.push_str(&eff.view());
            out.push('\n');
            out.push_str("approval strictness order (high = stricter):\n");
            for a in [
                p::ApprovalPolicy::Interactive,
                p::ApprovalPolicy::AutoApprove,
                p::ApprovalPolicy::Auto,
                p::ApprovalPolicy::Strict,
                p::ApprovalPolicy::DenyReadonly,
                p::ApprovalPolicy::DenyBash,
            ] {
                out.push_str(&format!("  {} ({})\n", a.label(), a.strictness()));
            }
        }
    }
    out
}

/// `/project [status|policy]` 的参数解析（TUI 与 CLI 同口径：空 ⇒ status）。
///
/// 未识别的子动作 ⇒ `Err(原串)`（fail-loud：调用方回显用法，不静默当 status）。
pub fn parse_project_action(args: &str) -> Result<ProjectAction, String> {
    match args.trim() {
        "" | "status" => Ok(ProjectAction::Status),
        "policy" => Ok(ProjectAction::Policy),
        other => Err(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `status` 文本含六终态 / 阈值 / 六类来源 / 层序（与既有 T10 输出同形）。
    #[test]
    fn tc_ac4_1_status_diagnostics_are_stable() {
        let text = project_diagnostics(&ProjectAction::Status);
        assert!(text.starts_with("project harness diagnostics (read-only)"));
        for needle in [
            "[turn] six terminal outcomes:",
            "continue |",
            "[wake] kinds:",
            "[notify] kinds: needs_you | finished | failed;",
            "[context] source kinds (injection order):",
            "[memory] limits:",
            "[memory] statuses: candidate |",
            "[binding] roles: primary | child",
            "[binding] policy layers: global < project < thread < session",
        ] {
            assert!(text.contains(needle), "缺 {needle:?}：\n{text}");
        }
    }

    /// `policy` 文本含四类来源层与审批严格度全序。
    #[test]
    fn tc_ac4_1_policy_diagnostics_are_stable() {
        let text = project_diagnostics(&ProjectAction::Policy);
        for needle in [
            "model:",
            "role:",
            "tools:",
            "approval:",
            "approval strictness order (high = stricter):",
            "interactive",
            "deny_bash",
        ] {
            assert!(text.contains(needle), "缺 {needle:?}：\n{text}");
        }
    }

    /// 参数解析：空 ⇒ status；未知 ⇒ Err（fail-loud，不静默当 status）。
    #[test]
    fn parse_project_action_is_fail_loud() {
        assert_eq!(parse_project_action("").expect("empty"), ProjectAction::Status);
        assert_eq!(
            parse_project_action("  status ").expect("status"),
            ProjectAction::Status
        );
        assert_eq!(
            parse_project_action("policy").expect("policy"),
            ProjectAction::Policy
        );
        assert_eq!(
            parse_project_action("bogus").expect_err("unknown"),
            "bogus".to_string()
        );
    }
}
