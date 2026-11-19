//! `skill` 工具（#168 渐进披露的**二层加载手段**）：按 id 读取技能全文。
//!
//! ## 为什么不是 `fs_read`（即：为什么不照抄 pi）
//!
//! pi 的技能清单给绝对路径，靠**无限制的 `read`** 加载；本仓 `fs` 是**单根白名单
//! 沙箱**（Epic #3 §4.6，`PathSandbox` 严格 `starts_with(root)`），而技能根在 workspace
//! 之外（`~/.soxbot/skills`），且 6 个内置技能**根本没落盘**（`include_str!` 编进二进制）
//! ⇒ 照抄 pi 等于要拆安全边界 + 加物化落盘。Claude Code 用**专用 `Skill` 工具**，
//! 本仓采纳同路线：
//!
//! - 工具按 id 查**会话内的技能库**（[`crate::prompt::SkillLibrary`] 的切片）；
//! - 内置技能从二进制直接返回，用户/工作区技能由库在发现阶段已读入内存 ⇒ 零新 IO；
//! - **不暴露宿主绝对路径**：清单里的 `<location>` 是 `skill:<id>`（可移植、不泄露 home）。

use serde_json::Value;

use super::error::{ToolError, ToolErrorCode, ToolErrorKind};
use super::registry::ToolContext;

/// 取技能全文（剥离 frontmatter；清单里已有 name/description）。
///
/// 未找到 ⇒ `NotFound` + 可用 id 清单（fail-loud：模型可自我纠正，不静默空手）。
pub fn exec(args: &Value, ctx: &ToolContext<'_>) -> Result<String, ToolError> {
    let id = args
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            ToolError::new(ToolErrorCode::InvalidParams, ToolErrorKind::SkillIdMissing)
        })?;
    let Some(skills) = ctx.skills else {
        return Err(ToolError::new(
            ToolErrorCode::ToolNotAllowed,
            ToolErrorKind::SkillNotWired,
        ));
    };
    // id 优先；再容忍 frontmatter `name`（防「看得到调不动」：清单显示的是 name）。
    let found = skills
        .iter()
        .find(|s| s.id == id)
        .or_else(|| skills.iter().find(|s| s.display_name() == id));
    let Some(skill) = found else {
        return Err(ToolError::new(
            ToolErrorCode::NotFound,
            ToolErrorKind::SkillNotFound {
                id: id.to_string(),
                available: skills
                    .iter()
                    .map(|s| s.id.as_str())
                    .collect::<Vec<_>>()
                    .join(" / ")
                    .to_string(),
            },
        ));
    };
    Ok(crate::i18n::Key::TlSkillHeader.render(
        ctx.lang,
        &[
            &skill.id,
            skill.source.label(),
            strip_frontmatter(&skill.content),
        ],
    ))
}

/// 剥掉 frontmatter 块（描述已在清单里，正文无需再吃一遍 YAML）。
fn strip_frontmatter(content: &str) -> &str {
    if content.lines().next().map(str::trim) != Some("---") {
        return content.trim_start_matches('\n');
    }
    let mut offset = 0usize;
    for line in content.lines().skip(1) {
        offset += line.len() + 1;
        if line.trim() == "---" {
            return content.get(offset..).unwrap_or("").trim_start_matches('\n');
        }
    }
    content
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prompt::{Skill, SkillSource};
    use crate::tools::net_tools::NET_OFF;
    use crate::tools::registry::ToolContext;
    use crate::tools::sandbox::PathSandbox;

    fn skill(id: &str, content: &str) -> Skill {
        Skill::from_content(
            id,
            SkillSource::Builtin,
            std::path::PathBuf::from(format!("builtin/{id}/SKILL.md")),
            content,
        )
    }

    /// 正常路径：按 id 取全文；frontmatter 被剥掉；带来源头。
    #[test]
    fn reads_by_id_and_strips_frontmatter() {
        let dir = tempfile::tempdir().expect("tmp");
        let sb = PathSandbox::new(dir.path()).expect("sandbox");
        let cfg = crate::tools::bash_tool::BashConfig::default();
        let lib = [skill(
            "demo",
            "---\nname: 演示\ndescription: 演示用\n---\n\n# 演示\n\n正文\n",
        )];
        let ctx = ToolContext::with_default_gate(&sb, &cfg).with_skills(Some(&lib));
        let out = exec(&serde_json::json!({"id": "demo"}), &ctx).expect("应能读到");
        assert!(out.starts_with("[技能 demo（builtin）]"), "{out}");
        assert!(out.contains("# 演示"), "{out}");
        assert!(!out.contains("description:"), "frontmatter 应剥掉：{out}");
        // 容忍 frontmatter `name`（清单显示名）作为查询键。
        let by_name = exec(&serde_json::json!({"id": "演示"}), &ctx).expect("按 name 也应可读");
        assert_eq!(by_name, out);
    }

    /// 无 frontmatter / 未闭合 frontmatter：正文照常返回（不吞内容）。
    #[test]
    fn reads_bodies_without_wellformed_frontmatter() {
        let dir = tempfile::tempdir().expect("tmp");
        let sb = PathSandbox::new(dir.path()).expect("sandbox");
        let cfg = crate::tools::bash_tool::BashConfig::default();
        let lib = [
            skill("plain", "# 素身\n正文甲\n"),
            skill("broken", "---\nname: X\n\n# 正文乙\n"),
        ];
        let ctx = ToolContext::with_default_gate(&sb, &cfg).with_skills(Some(&lib));
        let plain = exec(&serde_json::json!({"id": "plain"}), &ctx).expect("无 frontmatter 应可读");
        assert!(plain.contains("正文甲"), "{plain}");
        let broken = exec(&serde_json::json!({"id": "broken"}), &ctx).expect("未闭合应可读");
        assert!(broken.contains("正文乙"), "{broken}");
    }

    /// 失败面：缺参 / 无此技能（fail-loud + 可用清单）/ 未接线（不静默）。
    #[test]
    fn fail_loud_paths() {
        let dir = tempfile::tempdir().expect("tmp");
        let sb = PathSandbox::new(dir.path()).expect("sandbox");
        let cfg = crate::tools::bash_tool::BashConfig::default();
        let lib = [skill("demo", "# 演示\n")];
        let ctx = ToolContext::with_default_gate(&sb, &cfg).with_skills(Some(&lib));

        let e = exec(&serde_json::json!({}), &ctx).expect_err("缺参应报错");
        assert_eq!(e.code, ToolErrorCode::InvalidParams);

        let e = exec(&serde_json::json!({"id": "nope"}), &ctx).expect_err("无此技能应报错");
        assert_eq!(e.code, ToolErrorCode::NotFound);
        assert!(
            e.message.message(crate::i18n::Lang::Zh).contains("demo"),
            "应列出可用 id：{e}"
        );

        let bare = ToolContext::with_default_gate(&sb, &cfg);
        assert!(bare.skills.is_none(), "默认无技能库");
        let e = exec(&serde_json::json!({"id": "demo"}), &bare).expect_err("未接线应报错");
        assert_eq!(e.code, ToolErrorCode::ToolNotAllowed);
        let _ = NET_OFF;
    }
}
