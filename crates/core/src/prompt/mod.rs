//! `core::prompt`：指令分层装配、上下文发现规则与 `/view-prompt` 数据侧（Epic #3 §4.4）。
//!
//! 六层顺序写死：1 基座提示 → 2 主机能力 → 3 角色 → 4 技能占位 → 5 项目上下文 → 6 用户/本轮。
//! 缓存前缀 = 层 1–5：同配置 byte-identical（TC-AC3-2，黄金快照钉死）；
//! 跨能力变体时工具定义段 byte-identical（TC-AC3-4，可用性标记只进元数据）。
//! 发现规则表见 [`discovery`] 模块文档（★ 写死，缺失静默、超限截断并提示）。

mod assembly;
mod builtin;
mod discovery;

pub use assembly::{
    AssembledPrompt, AssemblyConfig, Capabilities, Segment, SegmentKind, ToolDef, assemble,
};
pub use builtin::{BASE_PROMPT_VERSION, M1A_TOOL_GROUPS, ROLE, base_prompt};
pub use discovery::{ContextFile, USER_AGENTS_REL, discover_context_files};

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
        assert_eq!(BASE_PROMPT_VERSION, 1);
        assert_eq!(ROLE, "general");
        assert_eq!(M1A_TOOL_GROUPS, ["bash", "fs", "search"]);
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
        assert!(base_prompt().starts_with("【Soxbot 基座提示 v1】"));
    }
}
