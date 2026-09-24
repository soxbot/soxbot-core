//! 内置装配层：基座提示（版本化）、角色与技能段（Epic #3 §4.4 层 1/3/4）。
//!
//! 层内容变更必须递增 [`BASE_PROMPT_VERSION`]，并同步更新
//! `assembly::tests` 的黄金前缀快照（TC-AC3-2 的字节钉子）。

/// 基座提示版本号（首行进入前缀字节；任何内容变更 = 缓存全失效，须显式升版）。
///
/// v2（Issue #99 决策 A-3）：层 4 skills 段由静态占位改为**发现驱动**
/// （`core::prompt::skills`），含 0 技能占位行文本变更 ⇒ 前缀字节变化 ⇒ 升版。
pub const BASE_PROMPT_VERSION: u32 = 2;

/// M1a 固定角色（§4.4 层 3；角色体系 → M1b）。
pub const ROLE: &str = "general";

/// M1a 固定工具组全集（§4.6）。
///
/// 能力段**固定列出全集**（schema 平台一致）；实际可用性属元数据，不进前缀字节。
pub const M1A_TOOL_GROUPS: [&str; 3] = ["bash", "fs", "search"];

/// 基座提示（层 1；首行带版本号）。
pub fn base_prompt() -> String {
    format!(
        "【Soxbot 基座提示 v{BASE_PROMPT_VERSION}】\n\
         你是 Soxbot——运行在用户终端里的编码助手。\n\
         职责：阅读与修改用户工作区内的代码；调用工具完成任务；无法完成时明确上报，不静默猜测。\n\
         边界：\n\
         - 文件操作受 workspace 白名单约束；bash 命令需用户逐条审批——审批是唯一防线。\n\
         - 被拒绝后必须换方案或明确上报，不得静默跳过。\n\
         - 本提示为版本化基座；项目上下文与用户输入在其后按固定层序追加。"
    )
}
