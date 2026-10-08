//! `core::tools`：工具与路径沙箱 + 审批钩子（Epic #3 §4.6 / T6）。
//!
//! **★ 安全边界声明（§4.6，必须显式记录，防虚假安全感）**
//!
//! | 工具组 | 工具 | 沙箱/审批 |
//! |---|---|---|
//! | `fs` | read / write / edit / list / **patch** | **workspace 白名单**；越界**拒绝并报结构化错误** |
//! | `search` | grep / find / glob | 只读，受同一白名单 |
//! | `git` | status / diff / log / show / blame / branch（**只读**） | 只读免审批；路径受白名单；写操作走 `bash` + 审批（#120） |
//! | `bash` | shell 执行 | **不受路径沙箱约束**（可经 cd/重定向/子 shell 越界）；**审批是唯一闸门**——缺省 `auto`＝放行（ADR-027 对齐 pi），`deny-bash` 档才 fail-closed |
//!
//! - M1a **不做 bash 的越界检测**（→ M1b）；审批拒绝 ⇒ 命令**绝不执行**，
//!   且 agent 必须换方案或明确上报（§4.6 审批回落，写入交付契约第 3 项）。
//! - grep 默认字面子串（`regex=true` 走 `regex` 引擎，#116）；find/glob = 手写
//!   fnmatch（仅 `*` `?` `**`）。
//! - 11 工具的 `ToolDef` 实例（T4 衔接）见 [`registry::tool_defs`]（#115 起由
//!   [`registry::TOOL_TABLE`] 单一真源派生）；分发入口
//!   [`registry::execute`]（T12 agent 循环消费）。

/// 模块名（Issue #4 §4.1 的目录约定）。
pub const NAME: &str = "tools";

pub mod approval;
pub mod bash_assess;
pub mod bash_tool;
pub mod decode;
pub mod error;
pub mod fs_tools;
pub mod git_tool;
pub mod net_tools;
pub mod registry;
pub mod sandbox;
pub mod search_tools;

/// 工具执行结果（#131 / #125 MM-3）：**文本 + 追加内容块**。
///
/// - `text`：**必填的纯文本投影**——展示、旧读者、以及模型的文本块都用它；
/// - `blocks`：**追加在 `text` 之后**的内容块（目前只有图像），使 `read` 读图时
///   图像能真正进上下文（否则「认出图片却交不出去」）。
///
/// ★ `blocks` 里**不应**再放文本块（会与 `text` 重复）。
/// ★ 纯文本工具一律用 [`ToolOutput::from`] / [`ToolOutput::text`]，行为与直接返回
///   `String` **逐字节相同**（`text` 即原字符串，`blocks` 为空）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    /// 纯文本投影。
    pub text: String,
    /// 追加内容块（顺序在 `text` 之后）。
    pub blocks: Vec<crate::provider::client::ContentBlock>,
}

impl ToolOutput {
    /// 纯文本结果。
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            blocks: Vec::new(),
        }
    }

    /// 文本 + 追加块。
    #[must_use]
    pub fn with_blocks(
        text: impl Into<String>,
        blocks: Vec<crate::provider::client::ContentBlock>,
    ) -> Self {
        Self {
            text: text.into(),
            blocks,
        }
    }

    /// 是否携带内容块（如图像）。
    #[must_use]
    pub fn has_blocks(&self) -> bool {
        !self.blocks.is_empty()
    }
}

impl From<String> for ToolOutput {
    fn from(s: String) -> Self {
        Self::text(s)
    }
}

impl From<&str> for ToolOutput {
    fn from(s: &str) -> Self {
        Self::text(s)
    }
}

impl std::fmt::Display for ToolOutput {
    /// 展示用 = **文本投影**（内容块不参与文本展示；TUI 侧自行以摘要行呈现）。
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-AC1-2：模块骨架按 Issue #4 §4.1 建立。
    #[test]
    fn tc_ac1_2_module_name() {
        assert_eq!(NAME, "tools");
    }

    /// §4.6 声明测试（裁定 #7）：安全边界声明钉在文档与代码双落点——
    /// 模块文档包含「bash 不受路径沙箱约束」与「审批是唯一闸门」两个关键短语。
    #[test]
    fn module_doc_carries_s4_6_declaration() {
        let doc = include_str!("mod.rs");
        assert!(
            doc.contains("不受路径沙箱约束"),
            "§4.6 声明缺失：bash 沙箱边界"
        );
        assert!(doc.contains("审批是唯一闸门"), "§4.6 声明缺失：审批防线");
        assert!(
            doc.contains("M1a **不做 bash 的越界检测**"),
            "§4.6 声明缺失：M1b 边界"
        );
    }

    /// #131：`ToolOutput` 的构造 / 转换 / 展示——纯文本工具**零行为变化**的基础。
    #[test]
    fn t131_tool_output_text_and_conversions() {
        let a = ToolOutput::text("hello");
        assert_eq!(a.text, "hello");
        assert!(!a.has_blocks());
        assert_eq!(ToolOutput::from("hi".to_string()).text, "hi");
        assert_eq!(ToolOutput::from("hi").text, "hi");
        assert_eq!(format!("{a}"), "hello", "Display = 文本投影");
        let b = ToolOutput::with_blocks("看图", Vec::new());
        assert!(!b.has_blocks());
        assert_eq!(b.text, "看图");
    }
}
