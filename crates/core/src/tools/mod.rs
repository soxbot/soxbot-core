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
//! | `skill` | 读技能全文（`skill { id }`） | **不经文件沙箱**（技能库已在内存/二进制，`location=skill:<id>` 不暴露宿主路径）、只读免审批（ADR-034） |
//!
//! - M1a **不做 bash 的越界检测**（→ M1b）；审批拒绝 ⇒ 命令**绝不执行**，
//!   且 agent 必须换方案或明确上报（§4.6 审批回落，写入交付契约第 3 项）。
//! - grep 默认字面子串（`regex=true` 走 `regex` 引擎，#116）；find/glob = 手写
//!   fnmatch（仅 `*` `?` `**`）。
//! - 全量工具的 `ToolDef` 实例（T4 衔接）见 [`registry::tool_defs`]（#115 起由
//!   [`registry::TOOL_TABLE`] 单一真源派生——**工具数不在此处写死**）；分发入口
//!   [`registry::execute`]（T12 agent 循环消费）。

/// 模块名（Issue #4 §4.1 的目录约定）。
pub const NAME: &str = "tools";

pub mod approval;
pub mod bash_assess;
pub mod bash_tool;
/// 爆炸半径三车道分类（Epic #202 G2 / Issue #206）：Code Node 准入门判据。
pub mod blast_radius;
/// codemode（Issue #192 / ADR-045）：QuickJS 沙箱代码执行工具（最小形态）。
pub mod codemode;
pub mod decode;
pub mod error;
pub mod fs_tools;
pub mod git_tool;
/// S8（安全 L2 / ADR-097）：上下文注入设防——聊天模板边界标记换形中和。
pub mod injection;
pub mod net_tools;
/// #174：进程树生命周期控制（spawn 自成进程组 + 整组回收 + stdin 置空）。
pub mod proc;
pub mod registry;
pub mod sandbox;
pub mod search_tools;
/// S6（安全 L1 / ADR-095）：敏感工件边界——路径判据 / bash 判据 / 出域形态 / 会话哨兵。
pub mod sensitive;
/// **#223 M3/T3**：shell 选择判定层（平台 ⇒ `sh -c` / `powershell -Command` / `cmd /C`）。
pub mod shell;
pub mod skill_tool;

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

/// ADR-032 D7：全部工具输出的**统一上限**（与 fs read 的 `READ_LIMIT` 同口径 256KB）。
///
/// 现状各工具自带防线（bash 64KB/流、fs 256KB、git 200KB），但 net fetch（2MB）、
/// search grep（行长无界）、MCP 动态工具（无 cap）存在单条输出爆炸缺口——
/// 本上限在 registry 派发层**单点收口**，与压缩（M1）正交。
pub const TOOL_OUTPUT_LIMIT: usize = 256 * 1024;

/// ADR-032 D7：统一截断（UTF-8 安全；超限 ⇒ 截断 + 尾注）。
///
/// 只作用于 `text` 投影；`blocks`（图像等二进制内容块）不适用文本截断（另有限制面）。
/// 派发层单点调用（[`crate::tools::registry`]），各工具内部防线保留（纵深防御）。
#[must_use]
pub fn cap_tool_output(out: ToolOutput) -> ToolOutput {
    cap_tool_output_with(out, crate::i18n::Lang::Zh)
}

/// [`cap_tool_output`] 的显式语种变体（#169 T5-E）：派发层注入 `ctx.lang`。
#[must_use]
pub fn cap_tool_output_with(mut out: ToolOutput, lang: crate::i18n::Lang) -> ToolOutput {
    if out.text.len() > TOOL_OUTPUT_LIMIT {
        let mut end = TOOL_OUTPUT_LIMIT;
        while end > 0 && !out.text.is_char_boundary(end) {
            end -= 1;
        }
        out.text.truncate(end);
        out.text.push_str(
            &crate::i18n::Key::TlOutputTruncated.render(lang, &[&TOOL_OUTPUT_LIMIT.to_string()]),
        );
    }
    out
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

    /// ADR-032 D7：未超限 ⇒ 原样通过（零行为变化）。
    #[test]
    fn d7_cap_under_limit_unchanged() {
        let out = ToolOutput::text("正常输出");
        let capped = cap_tool_output(out);
        assert_eq!(capped.text, "正常输出");
        assert!(!capped.has_blocks());
    }

    /// ADR-032 D7：超限 ⇒ UTF-8 安全截断 + 尾注。
    #[test]
    fn d7_cap_over_limit_truncates_with_marker() {
        let big = "a".repeat(TOOL_OUTPUT_LIMIT + 1);
        let capped = cap_tool_output(ToolOutput::text(big));
        assert!(capped.text.contains("工具输出已统一截断"), "缺尾注");
        // 截断后 = LIMIT 字节内容 + 尾注 ⇒ 必然 > LIMIT 但 ≤ LIMIT + 64。
        assert!(capped.text.len() > TOOL_OUTPUT_LIMIT);
        assert!(capped.text.len() <= TOOL_OUTPUT_LIMIT + 64, "截断过头");
        assert!(capped.text.len() < TOOL_OUTPUT_LIMIT + 100_000, "没截");
    }

    /// ADR-032 D7：多字节边界安全（不切半个字符，无 panic）。
    #[test]
    fn d7_cap_utf8_boundary_safe() {
        // 填充到 LIMIT 后接多字节字符（限值处可能落在字符中间）。
        let mut s = "a".repeat(TOOL_OUTPUT_LIMIT - 1);
        s.push_str("中文中文"); // 每字 3 字节，必然跨过 LIMIT
        let capped = cap_tool_output(ToolOutput::text(s));
        assert_eq!(capped.text.len(), capped.text.len()); // 无 panic 即证明
        assert!(capped.text.is_char_boundary(capped.text.len()));
        assert!(capped.text.contains("统一截断"));
        // 截断点落在字符边界上：截断内容 + 尾注的总长 ≤ LIMIT + 尾注长。
        assert!(capped.text.len() <= TOOL_OUTPUT_LIMIT + 64);
    }

    /// ADR-032 D7：blocks 不受文本截断影响（图像等二进制另有限制面）。
    #[test]
    fn d7_cap_preserves_blocks() {
        let block = crate::provider::client::ContentBlock::Image(
            crate::provider::client::ImageBlock::new("image/png", vec![1, 2, 3]),
        );
        let out = ToolOutput::with_blocks("x".repeat(TOOL_OUTPUT_LIMIT + 10), vec![block]);
        let capped = cap_tool_output(out);
        assert_eq!(capped.blocks.len(), 1, "blocks 必须原样保留");
        assert!(capped.has_blocks());
        assert!(capped.text.contains("统一截断"));
    }
}
