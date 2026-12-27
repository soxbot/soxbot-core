//! `core::prompt`：指令分层装配、上下文发现规则与 `/view-prompt` 数据侧（Epic #3 §4.4）。
//!
//! 六层顺序写死：1 基座提示 → 2 主机能力 → 3 角色 → 4 技能 → 5 项目上下文 → 6 用户/本轮。
//! 缓存前缀 = 层 1–5：同配置 byte-identical（TC-AC3-2，黄金快照钉死）；
//! 跨能力变体时工具定义段 byte-identical（TC-AC3-4，可用性标记只进元数据）。
//! 发现规则表见 [`discovery`] 模块文档（★ 写死，缺失静默、超限截断并提示）；
//! 层 4 技能段自 M1b 起为**发现驱动**（[`skills`] 模块，Issue #99 决策 A-3，`/reload` 热重载）。
//!
//! [`skills`]: self::skills

mod assembly;
mod builtin;
mod discovery;
mod official;
mod roles;
mod skills;

pub use assembly::{
    AssembledPrompt, AssemblyConfig, Capabilities, Segment, SegmentKind, ToolDef, assemble,
    safety_notice_text, tools_section_bytes,
};
pub use builtin::{BASE_PROMPT_VERSION, ROLE, base_prompt};
pub use discovery::{ContextFile, USER_AGENTS_REL, discover_context_files};
pub use official::{
    MIN_PLAUSIBLE_EPOCH_SECS, OFFICIAL_ARCHIVE_SUBDIR, OFFICIAL_DEFAULT_REF, OFFICIAL_MAX_BYTES,
    OFFICIAL_META_FILE, OFFICIAL_REF_ENV, OFFICIAL_REPO, OFFICIAL_REPO_ENV,
    OFFICIAL_SHA_TIMEOUT_SECS, OFFICIAL_TARBALL_TIMEOUT_SECS, OfficialMeta,
    count_entries as official_count_entries, git_ref as official_git_ref,
    is_git_ref as official_is_git_ref, is_repo_coord as official_is_repo_coord,
    meta_path as official_meta_path, official_dir,
    parse_sha as official_parse_sha, read_meta as official_read_meta, repo as official_repo,
    sha_url as official_sha_url, tarball_url as official_tarball_url,
    write_meta as official_write_meta,
};
pub use roles::{
    RoleError, RoleSection, list_roles, load_role, load_role_can_delegate, load_role_policy,
    load_role_preferred, load_role_thinking, role_or_global_can_delegate, roles_dir,
};
pub use skills::{
    LAYER_DIR_COMMUNITY, LAYER_DIR_OFFICIAL, LAYER_DIR_USER, LAYER_SUBDIRS, ReloadReport,
    SKILL_ALIASES, SKILL_FILE, SKILLS_DIR_REL, Scan, Skill, SkillLibrary, SkillLookupError,
    SkillRoots, SkillSource, discover as discover_skills,
    segment_content as skills_segment_content,
};

/// 模块名（Issue #4 §4.1 的目录约定）。
pub const NAME: &str = "prompt";

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-AC1-2：模块骨架按 Issue #4 §4.1 建立。
    #[test]
    fn tc_ac1_2_module_name() {
        assert_eq!(NAME, "prompt");
    }

    /// 门面重导出稳定性（下游只认此处签名；构造各公开类型证明可达）。
    #[test]
    fn reexports_are_stable() {
        assert_eq!(
            BASE_PROMPT_VERSION, 11,
            "v11：层 1 Data safety 重写为四条准则，与 tools::sensitive 闸门逐条对应（S6 / ADR-095）"
        );
        assert_eq!(ROLE, "general");
        assert_eq!(USER_AGENTS_REL, ".soxbot/AGENTS.md");
        assert_eq!(AssemblyConfig::DEFAULT_CONTEXT_LIMIT, 256 * 1024);
        let caps = Capabilities::default();
        assert!(caps.tool_groups.is_empty());
        let td = ToolDef {
            name: "x".into(),
            description: String::new(),
            parameters_schema: serde_json::Value::Null,
        };
        assert_eq!(td.name, "x");
        let seg = Segment {
            kind: SegmentKind::Role,
            source: String::new(),
            content: String::new(),
        };
        assert_eq!(seg.kind, SegmentKind::Role);
        let cf = ContextFile {
            path: std::path::PathBuf::new(),
            content: String::new(),
            user_level: false,
            note: None,
        };
        assert!(cf.note.is_none());
        assert!(base_prompt(crate::i18n::Lang::En).starts_with("[Soxbot base prompt v11]"));
        // S10：层 1 含一句英文指针指向本地用户文档目录（不内联正文）。
        let base_en = base_prompt(crate::i18n::Lang::En);
        assert!(
            base_en.contains("~/.soxbot/docs/"),
            "v10：层 1 必须有指向本地用户文档目录的英文指针"
        );
        assert!(
            base_en.contains("$SOXBOT_HOME/docs/"),
            "指针须如实给出 SOXBOT_HOME 覆盖后的路径"
        );
        assert!(
            base_en.lines().any(|l| l.starts_with("User configuration docs live in")),
            "指针须为完整英文单句"
        );
        // #173：基座提示为**英文**（中文只允许出现在 Language 段的语种名里）。
        assert!(
            base_prompt(crate::i18n::Lang::En).contains("Reply in the language the user writes in"),
            "必须含「按用户输入语言回答」指令"
        );
        // 技能面（Issue #99 A-3）：重导出可达 + 段文本与库/发现互通。
        assert_eq!(SKILL_FILE, "SKILL.md");
        assert_eq!(SKILLS_DIR_REL, ".soxbot/skills");
        let scan = discover_skills(&SkillRoots::default());
        assert!(scan.skills.is_empty(), "S3：内置层已移除，缺省根无技能");
        assert!(scan.errors.is_empty());
        let lib = SkillLibrary::discover(&SkillRoots::default());
        assert_eq!(lib.count(), 0, "S3：内置层已移除");
        let _report = ReloadReport::default();
        let _src: SkillSource = SkillSource::User;
        let skill =
            Skill::from_content("x", _src, std::path::PathBuf::from("/p/SKILL.md"), "# c\n");
        assert_eq!(skill.label(), "user/x");
        assert!(skills_segment_content(&[skill], true).starts_with("Skills: 1 total"));
        // #174 T3：AC-4 度量口径重导出可达（守卫 = 实发同源）。
        let defs = vec![ToolDef {
            name: "t".into(),
            description: "d".into(),
            parameters_schema: serde_json::json!({}),
        }];
        assert!(tools_section_bytes(&defs) > 0);
    }
}
