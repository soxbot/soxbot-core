//! Project Harness 诊断端口（#229 T10 的 `soxbot project status|policy`，
//! 与 #231 W4 的 TUI `/project` **同一份**文本）。
//!
//! 为什么抽到 lib：TUI 的 `/project` 要「打印诊断视图（同 `soxbot project status`）」
//! （AC-4）。若 TUI 另写一份渲染，就是同一份诊断两个计算点——改一处另一处漂。
//! 这里只有一个 `project_diagnostics(action) -> String`，CLI 与 TUI 都调它。
//!
//! 只读：不落盘、不改状态。**库面**（`project_memory` / `session_bindings` 的行数）
//! 经 [`project_diagnostics_at`] 以**只读连接**读——库不存在时报「未初始化」，
//! **绝不**建目录/建库/跑迁移（那是启动路径的事）。

use crate::ProjectAction;

/// 诊断文本（**只读**；`status` 与 `policy` 两个动作）。
///
/// 不读库（无 `sessions_dir` 上下文时用它：文本与 [`project_diagnostics_at`] 的
/// 库面分节无关）。带库面的版本见 [`project_diagnostics_at`]。
#[must_use]
pub fn project_diagnostics(action: &ProjectAction) -> String {
    render(action, None)
}

/// 诊断文本 + **落盘面快照**（只读；库不存在 ⇒ 报「未初始化」，不报错）。
///
/// `sessions_dir` = 会话索引库所在目录（`<sessions_dir>/index.db`）。
#[must_use]
pub fn project_diagnostics_at(
    action: &ProjectAction,
    sessions_dir: &std::path::Path,
) -> String {
    render(action, Some(sessions_dir))
}

fn render(action: &ProjectAction, sessions_dir: Option<&std::path::Path>) -> String {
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
            // **落盘面**（#230 的 memory/bindings 两表；schema 现为 v5，#233 加 tombstone 表）：
            // 只读快照——不建库、不迁移、不写。
            match sessions_dir {
                Some(dir) => match p::ProjectStore::read_snapshot(dir) {
                    Ok(snap) if !snap.has_db => {
                        out.push_str("[store] not initialized (no index.db yet)\n");
                    }
                    Ok(snap) => {
                        out.push_str(&format!(
                            "[store] schema v{} | memory {} row(s) across {} project(s) | bindings {} row(s) ({} assigned, {} unassigned)\n",
                            snap.schema_version
                                .map_or_else(|| "?".to_string(), |v| v.to_string()),
                            snap.memory_rows,
                            snap.memory_projects,
                            snap.binding_rows,
                            snap.assigned_rows,
                            snap.unassigned_rows,
                        ));
                    }
                    // 只读失败（库损坏 / 版本超前 / 锁）⇒ 如实打印，不假装有数据。
                    Err(e) => out.push_str(&format!("[store] unreadable: {e}\n")),
                },
                None => out.push_str("[store] (not inspected: no sessions dir)\n"),
            }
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

    /// `project_diagnostics_at` 的落盘面分节：未初始化 / 有数据 / 无自检上下文三态。
    #[test]
    fn store_section_reports_uninitialized_and_counts() {
        // 1) 没有 sessions_dir 上下文 ⇒ 明确说「没查」，不是假装 0。
        let bare = project_diagnostics(&ProjectAction::Status);
        assert!(
            bare.contains("[store] (not inspected: no sessions dir)"),
            "{bare}"
        );

        // 2) 空目录 ⇒ 未初始化（且不创建任何东西）。
        let d = tempfile::tempdir().expect("tmp");
        let dir = d.path().join("sessions");
        let text = project_diagnostics_at(&ProjectAction::Status, &dir);
        assert!(
            text.contains("[store] not initialized (no index.db yet)"),
            "{text}"
        );
        assert!(!dir.exists(), "只读诊断不得创建 sessions 目录");

        // 3) 有数据 ⇒ 计数行（memory / bindings / assigned / unassigned）。
        let store = soxbot_core::project::ProjectStore::open(&dir, None).expect("open");
        let w = soxbot_core::project::MemoryWrite::new(
            "proj-a",
            "t.md",
            "n",
            "d",
            "body",
            soxbot_core::project::MemoryOrigin::UserStatement,
        );
        store
            .memory_write(&w, &soxbot_core::project::MemoryLimits::default())
            .expect("write");
        store
            .bind(
                soxbot_core::project::SessionBinding::bound(
                    "s-1",
                    "proj-a",
                    Some("t1"),
                    soxbot_core::project::SessionRole::Primary,
                )
                .expect("b"),
            )
            .expect("bind");
        store
            .bind(
                soxbot_core::project::SessionBinding::unassigned(
                    "legacy-1",
                    soxbot_core::project::SessionRole::Primary,
                )
                .expect("u"),
            )
            .expect("bind unassigned");
        drop(store);
        let text = project_diagnostics_at(&ProjectAction::Status, &dir);
        assert!(text.contains("[store] schema v5 |"), "{text}");
        assert!(text.contains("memory 1 row(s) across 1 project(s)"), "{text}");
        assert!(
            text.contains("bindings 2 row(s) (1 assigned, 1 unassigned)"),
            "{text}"
        );
        // `policy` 不读库（无 store 分节）——口径保持：只有 status 报库面。
        let policy = project_diagnostics_at(&ProjectAction::Policy, &dir);
        assert!(!policy.contains("[store]"), "{policy}");
    }
}
