//! #162 内置只读技能层（随版本嵌入，不可改）。
//!
//! 7 项默认技能通过 `include_str!` 编入二进制：
//! - `socratic-plan`：苏格拉底提问式规划（访谈制：决策树前沿轮次 + 事实/决策二分）
//! - `to-backlog`：确认后的方案 → 纵切片任务台账（backlog-<slug>.md）
//! - `code-review`：代码评审
//! - `pr-review`：PR 评审
//! - `git-skillset`：Git 技能集
//! - `systematic-debug`：系统性排查
//! - `subagent-orchestration`：子代理编排（ADR-033 占位）
//!
//! `/skill copy <id>` 可复制到用户层（`~/.soxbot/skills/<id>/`）变为可改。

use super::skills::{Scan, Skill, SkillSource};
use std::path::PathBuf;

/// 内置技能 id → SKILL.md 原文。
#[must_use]
pub fn builtin_skills() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            "socratic-plan",
            include_str!("../../skills/socratic-plan/SKILL.md"),
        ),
        (
            "code-review",
            include_str!("../../skills/code-review/SKILL.md"),
        ),
        ("pr-review", include_str!("../../skills/pr-review/SKILL.md")),
        (
            "git-skillset",
            include_str!("../../skills/git-skillset/SKILL.md"),
        ),
        (
            "systematic-debug",
            include_str!("../../skills/systematic-debug/SKILL.md"),
        ),
        (
            "subagent-orchestration",
            include_str!("../../skills/subagent-orchestration/SKILL.md"),
        ),
        (
            "to-backlog",
            include_str!("../../skills/to-backlog/SKILL.md"),
        ),
    ]
}

/// 把内置技能注入扫描结果（排在最前——先于 user/workspace）。
pub fn inject(scan: &mut Scan) {
    for (id, content) in builtin_skills() {
        scan.skills.push(Skill::from_content(
            id,
            SkillSource::Builtin,
            // 合成路径（非真实文件系统路径；`/skill edit builtin/xxx` 拒绝或引导 copy）。
            PathBuf::from(format!("builtin/{id}/SKILL.md")),
            content,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_skills_count_and_ids() {
        let skills = builtin_skills();
        assert_eq!(skills.len(), 7, "内置技能应 7 项");
        let ids: Vec<_> = skills.iter().map(|(id, _)| *id).collect();
        assert!(ids.contains(&"socratic-plan"));
        assert!(ids.contains(&"code-review"));
        assert!(ids.contains(&"pr-review"));
        assert!(ids.contains(&"git-skillset"));
        assert!(ids.contains(&"systematic-debug"));
        assert!(ids.contains(&"subagent-orchestration"));
        assert!(ids.contains(&"to-backlog"));
    }

    #[test]
    fn builtin_skills_non_empty() {
        for (id, content) in builtin_skills() {
            assert!(!content.is_empty(), "内置技能 {id} 内容不应为空");
            assert!(content.contains("# "), "内置技能 {id} 应含标题");
        }
    }

    #[test]
    fn inject_adds_builtin_first() {
        let mut scan = Scan::default();
        inject(&mut scan);
        assert_eq!(scan.skills.len(), 7);
        assert_eq!(scan.skills[0].source, SkillSource::Builtin);
        assert_eq!(scan.skills[0].id, "socratic-plan");
        assert_eq!(scan.skills[0].label(), "builtin/socratic-plan");
    }
}
