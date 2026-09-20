//! 最小交付契约（Epic #3 §4.8，T10）：① 一句话结论 ② 产物绝对路径
//! ③ 未完成/风险——**每次 Run 结束（含失败）必然输出**（"失败也要交付"）。
//!
//! 纯格式化：消费 T12 的 [`RunReport`]，零 IO；打印由调用方（cli/TUI）完成。

use super::events::RunOutcome;
use super::report::RunReport;

/// 单条契约行前缀（§4.8 逐字 3 项）。
pub const MARKERS: [&str; 3] = ["① 结论：", "② 产物：", "③ 未完成/风险："];

/// 从 RunReport 构建契约行（每行一条；②③ 可多行，空 ⇒ 占位符）。
#[must_use]
pub fn build_contract(report: &RunReport) -> Vec<String> {
    // ① 一句话结论：成功=final_text 首行；失败=失败原因；取消=已取消说明。
    let conclusion = match &report.outcome {
        RunOutcome::Succeeded => {
            let first = report.final_text.lines().next().unwrap_or("").trim();
            if first.is_empty() {
                "（无文本输出）".to_string()
            } else {
                first.to_string()
            }
        }
        RunOutcome::Failed(reason) => format!("Run 失败：{reason}"),
        RunOutcome::Cancelled => "Run 已取消（已产出部分保留）".to_string(),
    };
    let mut lines = vec![format!("{}{}", MARKERS[0], conclusion)];

    // ② 产物绝对路径（失败/取消同样保留——已产出部分不丢）。
    if report.artifacts.is_empty() {
        lines.push(format!("{}（无产物）", MARKERS[1]));
    } else {
        for a in &report.artifacts {
            lines.push(format!("{}{}", MARKERS[1], a.display()));
        }
    }

    // ③ 未完成/风险：机械风险（审批拒绝/失败原因/取消）——不静默（§4.6）。
    let mut risks: Vec<String> = Vec::new();
    if let Some(f) = &report.failure {
        risks.push(format!("失败原因：{f}"));
    }
    for d in &report.bash_denials {
        risks.push(format!("bash 审批被拒：{d}"));
    }
    if matches!(report.outcome, RunOutcome::Cancelled) {
        risks.push("本次 Run 被用户取消".to_string());
    }
    if risks.is_empty() {
        lines.push(format!("{}（无）", MARKERS[2]));
    } else {
        for r in &risks {
            lines.push(format!("{}{}", MARKERS[2], r));
        }
    }
    lines
}

/// 契约文本（行拼接；cli `-p` 与 TUI 的最终输出形状）。
#[must_use]
pub fn format_contract(report: &RunReport) -> String {
    let mut out = String::from("── 交付契约 ──\n");
    for line in build_contract(report) {
        out.push_str(&line);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn report(
        outcome: RunOutcome,
        final_text: &str,
        artifacts: Vec<&str>,
        denials: Vec<&str>,
        failure: Option<&str>,
    ) -> RunReport {
        RunReport {
            outcome,
            final_text: final_text.to_string(),
            rounds: 1,
            artifacts: artifacts.into_iter().map(PathBuf::from).collect(),
            tool_calls_executed: 0,
            bash_denials: denials.into_iter().map(String::from).collect(),
            failure: failure.map(String::from),
        }
    }

    /// TC-AC8-1：成功 Run ⇒ 3 项齐全（①=首行、②=路径逐行、③=（无））。
    #[test]
    fn tc_ac8_1_success_contract_complete() {
        let r = report(
            RunOutcome::Succeeded,
            "已修复登录 bug\n更多细节……",
            vec!["/tmp/proj/src/login.rs"],
            vec![],
            None,
        );
        let lines = build_contract(&r);
        assert_eq!(lines[0], "① 结论：已修复登录 bug", "一句话=首行");
        assert_eq!(lines[1], "② 产物：/tmp/proj/src/login.rs");
        assert_eq!(lines[2], "③ 未完成/风险：（无）");
    }

    /// TC-AC8-2（失败）：3 项齐全 + 失败原因在 ①③、产物保留。
    #[test]
    fn tc_ac8_2_failed_contract_still_delivers() {
        let r = report(
            RunOutcome::Failed("模型超时".into()),
            "部分产出",
            vec!["/tmp/a.txt"],
            vec!["`curl x`——被拒绝"],
            Some("模型超时"),
        );
        let lines = build_contract(&r);
        assert_eq!(lines[0], "① 结论：Run 失败：模型超时");
        assert_eq!(lines[1], "② 产物：/tmp/a.txt", "已产出产物保留");
        assert_eq!(lines[2], "③ 未完成/风险：失败原因：模型超时");
        assert_eq!(lines[3], "③ 未完成/风险：bash 审批被拒：`curl x`——被拒绝");
    }

    /// TC-AC8-2（取消）：3 项齐全 + 取消说明 + 部分产物保留。
    #[test]
    fn tc_ac8_2_cancelled_contract_complete() {
        let r = report(
            RunOutcome::Cancelled,
            "部分产出",
            vec!["/tmp/b.txt", "/tmp/c.txt"],
            vec![],
            None,
        );
        let lines = build_contract(&r);
        assert_eq!(lines[0], "① 结论：Run 已取消（已产出部分保留）");
        assert_eq!(lines[1], "② 产物：/tmp/b.txt");
        assert_eq!(lines[2], "② 产物：/tmp/c.txt");
        assert!(lines.iter().any(|l| l.contains("被用户取消")));
    }

    /// 边界：空文本/无产物/无风险 ⇒ 占位符（不静默缺项）。
    #[test]
    fn empty_slots_get_placeholders() {
        let r = report(RunOutcome::Succeeded, "", vec![], vec![], None);
        let lines = build_contract(&r);
        assert_eq!(lines[0], "① 结论：（无文本输出）");
        assert_eq!(lines[1], "② 产物：（无产物）");
        assert_eq!(lines[2], "③ 未完成/风险：（无）");
    }

    /// 多行 final_text 只取首行（"一句话"纪律）。
    #[test]
    fn conclusion_takes_first_line_only() {
        let r = report(
            RunOutcome::Succeeded,
            "第一行\n第二行\n第三行",
            vec![],
            vec![],
            None,
        );
        assert_eq!(build_contract(&r)[0], "① 结论：第一行");
    }

    /// format_contract：标题 + 行拼接（cli 输出形状）。
    #[test]
    fn format_contract_shape() {
        let r = report(RunOutcome::Succeeded, "完成", vec![], vec![], None);
        let text = format_contract(&r);
        assert!(text.starts_with("── 交付契约 ──\n"), "{text}");
        assert!(text.contains("① 结论：完成"));
        assert!(text.ends_with('\n'));
    }
}
