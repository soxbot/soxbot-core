//! 六层装配器（Epic #3 §4.4：顺序固定；缓存前缀 = 层 1–5）。
//!
//! 硬性要求（AC-3）：
//! 1. **TC-AC3-2**：同配置两次装配，[`AssembledPrompt::prefix_text`] byte-identical
//!    （黄金前缀快照钉死层 1–4 的字节形状）；
//! 2. **TC-AC3-4**（#115 修订，业主 2026 裁定 2）：**同一可用集 ⇒ 工具定义段 byte-identical**——
//!    可用集（角色 / net / MCP）变化 ⇒ 工具段随之裁减（「看得见调不动」退役）；
//!    [`AssembledPrompt::available_tool_groups`] 元数据同步反映可用性。
//!
//! 层 6（用户/本轮）易变，置末尾且不计入前缀。

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use super::builtin::{BASE_PROMPT_VERSION, ROLE, base_prompt};
use super::discovery::{ContextFile, discover_context_files};
use super::skills::{Skill, segment_content};

/// 主机能力（数据化，§4.4 层 2）。
///
/// M1a 只有工具组可用性。**任何会随可用性变化的信息都不得写入前缀字节**——
/// 能力段固定列出全集（schema 平台一致），可用性只进 [`AssembledPrompt`] 元数据。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Capabilities {
    /// 可用工具组名（M1a：`bash` / `fs` / `search` 的子集）。
    pub tool_groups: BTreeSet<String>,
}

/// 工具定义的数据形状（T6 由 `core::tools` 提供实例；装配侧只认本形状）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    /// JSON Schema（渲染用 serde_json 紧凑序列化，键序稳定）。
    pub parameters_schema: serde_json::Value,
}

/// 装配段（含来源，`/view-prompt` 的数据基础）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub kind: SegmentKind,
    /// 来源标注（`builtin:*` / 文件绝对路径（含注记））。
    pub source: String,
    pub content: String,
}

/// 层序（§4.4 写死；改动 = 前缀字节漂移 = 破坏黄金快照，须显式升版基座）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegmentKind {
    BaseSystemPrompt,
    Capabilities,
    Role,
    Skills,
    ContextFiles,
    UserTurn,
}

impl SegmentKind {
    /// 层号与标签（前缀段头格式的一部分）。
    pub fn label(self) -> (&'static str, &'static str) {
        match self {
            SegmentKind::BaseSystemPrompt => ("1", "base system prompt"),
            SegmentKind::Capabilities => ("2", "host capabilities"),
            SegmentKind::Role => ("3", "role"),
            SegmentKind::Skills => ("4", "skills"),
            SegmentKind::ContextFiles => ("5", "project context files"),
            SegmentKind::UserTurn => ("6", "user/turn"),
        }
    }
}

/// 装配配置（「固定配置」的形状：同配置 ⇒ 同前缀）。
#[derive(Debug, Clone)]
pub struct AssemblyConfig<'a> {
    pub capabilities: &'a Capabilities,
    pub tools: &'a [ToolDef],
    /// 项目根（发现规则的 cwd 起点）。
    pub project_root: &'a Path,
    /// home 目录（用户级 `~/.soxbot/AGENTS.md`；`None` ⇒ 跳过用户级）。
    pub home: Option<&'a Path>,
    /// 层 4 技能（发现驱动；Issue #99 决策 A-3，`/reload` 后以 [`SkillLibrary::skills`]
    /// 重入本配置即完成段重建）。
    pub skills: &'a [Skill],
    /// 层 3 角色覆盖（#111-D2：`--role`/`/role` 运行时注入；`None` ⇒ builtin ROLE 段）。
    pub role_override: Option<&'a str>,
    /// **CLI-5 / #124**：`--system-prompt` ⇒ **覆盖** base system prompt（`None` ⇒ 内置 base）。
    pub system_prompt: Option<&'a str>,
    /// **CLI-5 / #124**：`--append-system-prompt` ⇒ 追加到 base system prompt **之后**（覆盖后再追加）。
    pub append_system_prompt: Option<&'a str>,
    /// **CLI-5 / #124**：`-nc/--no-context-files` ⇒ **不发现** `AGENTS.md` 家族上下文文件。
    ///
    /// ★ 关掉**必须可见**：段仍在且写明「已禁用」（`/view-prompt` 可核），不得静默消失。
    pub no_context_files: bool,
    /// 层 6 用户输入（易变；不计入前缀）。
    pub user_turn: Option<&'a str>,
    /// net 组是否启用（ADR-018 fail-loud）：显式关闭时能力段增一行注记，
    /// 使模型知道「无联网工具」而非静默消失（与角色裁剪可区分——不得混淆原因）。
    pub net_enabled: bool,
    /// 上下文文件总长上限（字节；超限按优先级截断并提示）。
    pub context_limit: usize,
}

impl AssemblyConfig<'_> {
    /// 上下文总长默认上限 256 KiB（Issue #76 裁定 #3）。
    pub const DEFAULT_CONTEXT_LIMIT: usize = 256 * 1024;
}

/// 装配结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssembledPrompt {
    /// 全部段（层 1–5，层 6 若有）。
    pub segments: Vec<Segment>,
    /// **缓存前缀**（层 1–5 文本；同配置 byte-identical 的判据对象）。
    pub prefix_text: String,
    /// 最终文本（前缀 + 层 6）。
    pub final_text: String,
    /// 可用性元数据（**不进前缀字节**；`/view-prompt` 标注；按名排序）。
    pub available_tool_groups: Vec<String>,
    /// 发现注记（读取失败、截断摘要；不进前缀字节）。
    pub notes: Vec<String>,
}

/// 按固定六层装配。同配置 ⇒ 同前缀（TC-AC3-2）。
pub fn assemble(config: &AssemblyConfig<'_>) -> AssembledPrompt {
    let mut notes = Vec::new();
    // CLI-5 / #124：`-nc/--no-context-files` ⇒ **不发现**（省掉无谓 IO）。留痕进 notes。
    let files = if config.no_context_files {
        notes.push("已按 `-nc/--no-context-files` 禁用 AGENTS.md 家族发现".to_string());
        Vec::new()
    } else {
        discover_context_files(config.project_root, config.home, &mut notes)
    };
    let context = render_context_files(&files, config.context_limit, &mut notes);

    // CLI-5 / #124：`--system-prompt` 覆盖 base 段；`--append-system-prompt` 追加在**覆盖之后**。
    let (base_source, mut base_content) = match config.system_prompt {
        Some(text) => ("cli:--system-prompt".to_string(), text.to_string()),
        None => (
            format!("builtin:base@v{BASE_PROMPT_VERSION}"),
            base_prompt(),
        ),
    };
    if let Some(extra) = config.append_system_prompt {
        base_content.push_str("\n\n");
        base_content.push_str(extra);
    }

    let mut segments = vec![
        Segment {
            kind: SegmentKind::BaseSystemPrompt,
            source: base_source,
            content: base_content,
        },
        Segment {
            kind: SegmentKind::Capabilities,
            source: "builtin:host-capabilities".into(),
            content: capabilities_content(config.tools, config.net_enabled),
        },
        Segment {
            kind: SegmentKind::Role,
            // #111-D2：role_override（--role//role 运行时注入）优先；None ⇒ M1a 固定段。
            source: if config.role_override.is_some() {
                "role:override"
            } else {
                "builtin:role"
            }
            .into(),
            content: config
                .role_override
                .map(str::to_string)
                .unwrap_or_else(|| format!("角色：{ROLE}（M1a 固定）")),
        },
        Segment {
            kind: SegmentKind::Skills,
            source: "builtin:skills".into(),
            // #168：技能段与工具面**同源**——`skill` 工具不可用时提示语变体（不假装可加载）。
            content: segment_content(
                config.skills,
                config.capabilities.tool_groups.contains("skill"),
            ),
        },
        Segment {
            kind: SegmentKind::ContextFiles,
            source: "discovery:AGENTS.md 规则表".into(),
            content: if config.no_context_files {
                "（已按 `-nc/--no-context-files` 禁用上下文文件发现）".to_string()
            } else {
                context
            },
        },
    ];
    let prefix_text = render_prefix(&segments);
    let mut final_text = prefix_text.clone();
    if let Some(turn) = config.user_turn {
        let seg = Segment {
            kind: SegmentKind::UserTurn,
            source: "builtin:user-turn".into(),
            content: turn.to_string(),
        };
        final_text.push('\n');
        final_text.push_str(&render_segment(&seg));
        segments.push(seg);
    }
    AssembledPrompt {
        available_tool_groups: config.capabilities.tool_groups.iter().cloned().collect(),
        segments,
        prefix_text,
        final_text,
        notes,
    }
}

impl AssembledPrompt {
    /// `/view-prompt` 导出：装配结果 + 各段来源 + 可用性/注记标注。
    ///
    /// 层 6 与元数据明确分隔在「不计入缓存前缀」区（TC-AC3 判据的可判定出口）。
    pub fn view(&self) -> String {
        let mut out = format!(
            "== soxbot 指令装配视图 ==\n前缀 {} 字节（层 1–5；缓存判据：同配置 byte-identical）\n",
            self.prefix_text.len()
        );
        for s in self
            .segments
            .iter()
            .filter(|s| s.kind != SegmentKind::UserTurn)
        {
            let (idx, label) = s.kind.label();
            let _ = writeln!(out, "\n[{idx}/6] {label} ← 来源: {}", s.source);
            out.push_str(&s.content);
            out.push('\n');
        }
        out.push_str("\n── 以下不计入缓存前缀 ──\n");
        for s in self
            .segments
            .iter()
            .filter(|s| s.kind == SegmentKind::UserTurn)
        {
            let _ = writeln!(out, "[6/6] user/turn ← 来源: {}", s.source);
            out.push_str(&s.content);
            out.push('\n');
        }
        let groups = if self.available_tool_groups.is_empty() {
            "（无）".to_string()
        } else {
            self.available_tool_groups.join("、")
        };
        let _ = writeln!(out, "可用性元数据: {groups}");
        if !self.notes.is_empty() {
            let _ = writeln!(out, "发现注记: {}", self.notes.join("；"));
        }
        out
    }
}

/// 前缀渲染：层 1–5 依序，段头 `== [n/6] label ==`。
fn render_prefix(segments: &[Segment]) -> String {
    segments
        .iter()
        .filter(|s| s.kind != SegmentKind::UserTurn)
        .map(render_segment)
        .collect::<Vec<_>>()
        .join("\n")
}

fn render_segment(s: &Segment) -> String {
    let (idx, label) = s.kind.label();
    format!("== [{idx}/6] {label} ==\n{}", s.content)
}

/// 能力段：工具组词表（唯一真源 `TOOL_GROUP_NAMES`）+ 工具定义段（随可用集裁减）。
fn capabilities_content(tools: &[ToolDef], net_enabled: bool) -> String {
    // ADR-018 fail-loud：net 显式关闭时给出可感知注记（模型据此如实回答「无联网工具」），
    // 而不是让工具静默消失（「看不见 ⇒ 只能硬答」）。仅由配置开关决定——
    // 角色裁剪导致的缺网不写本注记（避免归因不实）。
    let net_note = if net_enabled {
        String::new()
    } else {
        "\n注记：net 组已禁用（config `net.enabled=false` 或 `SOXBOT_NET_ENABLED=0`）——\
         本回合无联网工具（web/fetch），涉及实时信息须如实说明无法联网。"
            .to_string()
    };
    format!(
        "工具组：{}（可用性随角色/配置裁减；未列出的工具不可调用）{net_note}\n{}",
        crate::tools::registry::TOOL_GROUP_NAMES.join("、"),
        tools_section(tools)
    )
}

/// 工具定义段：按 `name` 字典序排序（与注册顺序无关，防装配漂移；Issue #76 裁定 #5）。
fn tools_section(tools: &[ToolDef]) -> String {
    let mut sorted: Vec<&ToolDef> = tools.iter().collect();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    if sorted.is_empty() {
        return "工具定义：（无）".into();
    }
    let mut out = String::from("工具定义（schema 平台一致；按名称排序；可用性不在此段）：");
    for t in sorted {
        let schema = serde_json::to_string(&t.parameters_schema).unwrap_or_else(|_| "{}".into());
        let _ = write!(
            out,
            "\n### tool {}\n{}\n参数：{schema}",
            t.name, t.description
        );
    }
    out
}

/// 上下文段渲染（含截断；规则表：超限截断并提示，不静默）。
///
/// 裁定 #3：按优先级**先丢最前**（用户级 → 最外层）整文件丢弃；
/// 最高优先级单文件独超 ⇒ 就地截断 + 显式标记；摘要行进装配文本。
fn render_context_files(files: &[ContextFile], limit: usize, notes: &mut Vec<String>) -> String {
    if files.is_empty() {
        return "（无上下文文件）".into();
    }
    // 自最高优先级（最内层）向低整文件保留；装不下的低优先级文件按原顺序丢弃最前。
    enum Piece<'a> {
        Whole(&'a ContextFile),
        Cut(&'a ContextFile, usize, usize), // (文件, 保留字节, 原字节)
    }
    let mut kept: Vec<Piece<'_>> = Vec::new();
    let mut budget = limit;
    let mut truncated = 0usize;
    for f in files.iter().rev() {
        let size = f.content.len();
        if size <= budget {
            budget -= size;
            kept.push(Piece::Whole(f));
        } else if kept.is_empty() {
            // 最高优先级单文件独超 ⇒ 就地截断（提示）。
            let mut cut = limit.min(size);
            while cut > 0 && !f.content.is_char_boundary(cut) {
                cut -= 1;
            }
            kept.push(Piece::Cut(f, cut, size));
            truncated = 1;
            break;
        } else {
            break;
        }
    }
    kept.reverse(); // 恢复原顺序：用户级最前、外→内
    let skipped = files.len() - kept.len();

    let mut out = String::new();
    for (i, piece) in kept.iter().enumerate() {
        match piece {
            Piece::Whole(f) => {
                let _ = write!(out, "### 上下文文件 {}：{}", i + 1, f.path.display());
                if let Some(note) = &f.note {
                    let _ = write!(out, "（{note}）");
                }
                out.push('\n');
                out.push_str(&f.content);
            }
            Piece::Cut(f, cut, orig) => {
                let _ = writeln!(
                    out,
                    "### 上下文文件 {}：{}（已截断）",
                    i + 1,
                    f.path.display()
                );
                out.push_str(&f.content[..*cut]);
                let _ = writeln!(
                    out,
                    "\n…[soxbot] 已截断（原 {orig} 字节，上限 {limit} 字节）"
                );
            }
        }
    }
    if skipped > 0 || truncated > 0 {
        let _ = write!(
            out,
            "\n> [soxbot] 上下文超限（上限 {limit} 字节）：跳过 {skipped} 个文件"
        );
        if truncated > 0 {
            out.push_str("；就地截断 1 个");
        }
        out.push('\n');
        notes.push(format!(
            "上下文文件超限：跳过 {skipped} 个，截断 {truncated} 个（上限 {limit} 字节）"
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    /// 固定项目布局：git root + 一层子目录，cwd = 子目录。
    fn fixture(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().expect("tempdir");
        fs::create_dir(d.path().join(".git")).expect("git root");
        for (rel, content) in files {
            let p = d.path().join(rel);
            if let Some(parent) = p.parent() {
                fs::create_dir_all(parent).expect("父目录");
            }
            fs::write(p, content).expect("写文件");
        }
        let root = d.path().to_path_buf();
        (d, root)
    }

    fn config<'a>(
        root: &'a Path,
        caps: &'a Capabilities,
        tools: &'a [ToolDef],
        turn: Option<&'a str>,
    ) -> AssemblyConfig<'a> {
        AssemblyConfig {
            capabilities: caps,
            tools,
            project_root: root,
            home: None,
            skills: &[],
            user_turn: turn,
            context_limit: AssemblyConfig::DEFAULT_CONTEXT_LIMIT,
            role_override: None,
            system_prompt: None,
            append_system_prompt: None,
            no_context_files: false,
            net_enabled: true,
        }
    }

    /// **CLI-5 / #124**：`--system-prompt` 覆盖 base system prompt，`--append-system-prompt` 追加其后。
    #[test]
    fn cli5_system_prompt_override_and_append() {
        let (_d, root) = fixture(&[]);
        let caps = Capabilities::default();
        let mut c = config(&root, &caps, &[], None);
        c.system_prompt = Some("自定义系统提示");
        c.append_system_prompt = Some("附录");
        let a = assemble(&c);
        let base = a
            .segments
            .iter()
            .find(|s| s.kind == SegmentKind::BaseSystemPrompt)
            .expect("base 段");
        assert_eq!(base.content, "自定义系统提示\n\n附录");
        assert_eq!(
            base.source, "cli:--system-prompt",
            "覆盖须可辨识（/view-prompt 能看出是 CLI 覆盖）"
        );
    }

    /// **CLI-5 / #124**：`-nc/--no-context-files` ⇒ **不发现**上下文文件，且**不得静默**。
    #[test]
    fn cli5_no_context_files_disables_discovery_visibly() {
        let (_d, root) = fixture(&[("AGENTS.md", "项目规则甲\n")]);
        let caps = Capabilities::default();
        // 基线：文件被发现并进入前缀。
        let a = assemble(&config(&root, &caps, &[], None));
        assert!(
            a.prefix_text.contains("项目规则甲"),
            "基线应加载上下文文件：{}",
            a.prefix_text
        );
        // -nc：不加载，但**可见**（段内说明 + notes 留痕）。
        let mut c = config(&root, &caps, &[], None);
        c.no_context_files = true;
        let b = assemble(&c);
        assert!(
            !b.prefix_text.contains("项目规则甲"),
            "-nc 不得加载上下文文件：{}",
            b.prefix_text
        );
        let seg = b
            .segments
            .iter()
            .find(|s| s.kind == SegmentKind::ContextFiles)
            .expect("context 段仍在（可见，不得静默消失）");
        assert!(
            seg.content.contains("禁用"),
            "须显式说明被禁用：{}",
            seg.content
        );
        assert!(
            b.notes.iter().any(|n| n.contains("-nc")),
            "notes 须留痕：{:?}",
            b.notes
        );
    }

    /// ADR-018 fail-loud：net **显式关闭** ⇒ 能力段带显式注记（模型据此如实回答
    /// 「无联网工具」，而不是静默消失后硬答）；启用 ⇒ 无注记。
    /// 注记**仅由配置开关决定**（与角色裁剪可区分，不得归因不实）。
    #[test]
    fn adr018_capabilities_net_disabled_makes_fail_loud_note() {
        let (_d, root) = fixture(&[("AGENTS.md", "规则\n")]);
        let caps = Capabilities::default();
        let tools = vec![tool("fs"), tool("bash")];
        let cap_seg = |net_enabled: bool| {
            let mut cfg = config(&root, &caps, &tools, None);
            cfg.net_enabled = net_enabled;
            assemble(&cfg).segments[1].content.clone()
        };
        let off = cap_seg(false);
        assert!(off.contains("注记：net 组已禁用"), "{off}");
        assert!(off.contains("web/fetch"), "{off}");
        assert!(off.contains("SOXBOT_NET_ENABLED=0"), "{off}");
        let on = cap_seg(true);
        assert!(!on.contains("注记：net 组已禁用"), "{on}");
        // 注记只增一行说明，不改工具列（工具定义段与开关无耦合）。
        let tools_of = |s: &str| s.split("工具定义").nth(1).unwrap_or("").to_string();
        assert_eq!(tools_of(&off), tools_of(&on), "工具列不得随开关变化");
    }

    /// TC-AC3-2（其一）：同配置两次装配，前缀 byte-identical。
    #[test]
    fn tc_ac3_2_same_config_assembles_byte_identical_prefix() {
        let (_d, root) = fixture(&[("AGENTS.md", "项目规则甲\n")]);
        let caps = Capabilities::default();
        let tools = vec![tool("fs"), tool("bash")];
        let cfg = config(&root, &caps, &tools, Some("本轮输入"));
        let a = assemble(&cfg);
        let b = assemble(&cfg);
        assert_eq!(a, b, "同配置两次装配必须全等（含前缀与段列表）");
        assert!(a.prefix_text.contains("项目规则甲"));
    }

    /// TC-AC3-2（其二）：黄金前缀快照——层 1–4 的字节形状被字面量钉死。
    /// ⚠ 改 `base_prompt` / 段头格式 / 常量渲染，必须同步更新本快照并升 `BASE_PROMPT_VERSION`。
    #[test]
    fn golden_prefix_literal_snapshot() {
        let (_d, root) = fixture(&[]); // 无上下文文件 ⇒ 层 5 为占位
        let caps = Capabilities::default();
        let cfg = config(&root, &caps, &[], None);
        let p = assemble(&cfg);
        let expected = "\
== [1/6] base system prompt ==
【Soxbot 基座提示 v5】
你是 Soxbot——运行在用户终端里的编码助手。
职责：阅读与修改用户工作区内的代码；调用工具完成任务；无法完成时明确上报，不静默猜测。

## 执行节奏
理解意图 → 必要时规划 → 用工具收集信息 → 执行改动 → 验证结果。
复杂任务先简述方案再动手；不确定时主动澄清，不臆测。

## 工具使用
- 无依赖的工具调用放在同一批次并行发出，减少往返。
- 修改文件前先读取确切内容（含缩进/换行），确保精确匹配。
- 优先用精确工具：定位用 search_grep/glob → 确认用 fs_read(offset/limit) → 修改用 fs_edit/fs_patch。
- 大文件用 offset+limit 定位读取，避免一次读全文消耗上下文。
- bash 仅在 fs/git/search 不足以完成任务时使用；大输出通过参数控制（如 --max-count）而非管道。
- 工具返回若被截断（含截断标记），换用更精确参数重新获取所需片段，不基于残缺内容作答。

## 边界
- 文件操作受 workspace 白名单约束；bash 命令可能被运行时的审批策略拦下（被拦下≠可重试）。
- 被拒绝后换方案或明确上报，不得静默跳过。
- 本提示为版本化基座；项目上下文与用户输入在其后按固定层序追加。
== [2/6] host capabilities ==
工具组：bash、fs、git、search、net、skill、mcp（可用性随角色/配置裁减；未列出的工具不可调用）
工具定义：（无）
== [3/6] role ==
角色：general（M1a 固定）
== [4/6] skills ==
技能：（无——未发现有效技能；放置 <id>/SKILL.md 后 /reload 生效）
== [5/6] project context files ==
（无上下文文件）";
        assert_eq!(p.prefix_text, expected, "黄金前缀漂移——升版或修正");
    }

    /// §4.4：六层顺序固定；层 6 仅在提供用户输入时出现且居末。
    #[test]
    fn layer_order_is_fixed() {
        let (_d, root) = fixture(&[("AGENTS.md", "规则\n")]);
        let caps = Capabilities::default();
        let cfg = config(&root, &caps, &[], Some("你好"));
        let p = assemble(&cfg);
        let kinds: Vec<SegmentKind> = p.segments.iter().map(|s| s.kind).collect();
        assert_eq!(
            kinds,
            vec![
                SegmentKind::BaseSystemPrompt,
                SegmentKind::Capabilities,
                SegmentKind::Role,
                SegmentKind::Skills,
                SegmentKind::ContextFiles,
                SegmentKind::UserTurn,
            ]
        );
    }

    /// 发现规则经装配落位：外→内、用户级最前（经 prefix 顺序断言）。
    #[test]
    fn discovery_order_reflected_in_prefix() {
        let home = tempfile::tempdir().expect("home");
        fs::create_dir_all(home.path().join(".soxbot")).expect("soxbot");
        fs::write(home.path().join(".soxbot/AGENTS.md"), "用户级\n").expect("用户级");
        let (_d, root) = fixture(&[("AGENTS.md", "外层\n"), ("sub/AGENTS.md", "内层\n")]);
        let caps = Capabilities::default();
        let cfg = AssemblyConfig {
            capabilities: &caps,
            tools: &[],
            project_root: &root.join("sub"),
            home: Some(home.path()),
            skills: &[],
            user_turn: None,
            context_limit: AssemblyConfig::DEFAULT_CONTEXT_LIMIT,
            role_override: None,
            system_prompt: None,
            append_system_prompt: None,
            no_context_files: false,
            net_enabled: true,
        };
        let p = assemble(&cfg);
        let (u, o, i) = (
            p.prefix_text.find("用户级").expect("用户级"),
            p.prefix_text.find("外层").expect("外层"),
            p.prefix_text.find("内层").expect("内层"),
        );
        assert!(u < o && o < i, "用户级最前，其后由外向内（{u}<{o}<{i}）");
    }

    /// 裁定 #3（其一）：超限按优先级先丢最前，整文件丢弃 + 摘要提示行。
    #[test]
    fn tc_f11_3_over_limit_drops_lowest_priority_and_notifies() {
        let (_d, root) = fixture(&[
            ("AGENTS.md", "AAAAA\n"),          // 6 字节，最外层
            ("sub/AGENTS.md", "BBBBB\n"),      // 6 字节
            ("sub/deep/AGENTS.md", "CCCCC\n"), // 6 字节，最内层（最高优先级）
        ]);
        let caps = Capabilities::default();
        let cfg = AssemblyConfig {
            capabilities: &caps,
            tools: &[],
            project_root: &root.join("sub/deep"),
            home: None,
            skills: &[],
            user_turn: None,
            context_limit: 12, // 只装得下两个 6 字节文件
            role_override: None,
            system_prompt: None,
            append_system_prompt: None,
            no_context_files: false,
            net_enabled: true,
        };
        let p = assemble(&cfg);
        let ctx = &p.segments[4].content;
        assert!(!ctx.contains("AAAAA"), "最低优先级（最外层）先丢：{ctx}");
        assert!(ctx.contains("BBBBB") && ctx.contains("CCCCC"), "{ctx}");
        assert!(ctx.contains("跳过 1 个文件"), "摘要提示行：{ctx}");
        assert!(
            p.notes.iter().any(|n| n.contains("超限")),
            "元数据注记：{:?}",
            p.notes
        );
    }

    /// 裁定 #3（其二）：最高优先级单文件独超 ⇒ 就地截断 + 显式标记。
    #[test]
    fn single_oversized_file_is_truncated_in_place() {
        let (_d, root) = fixture(&[("AGENTS.md", "甲乙丙丁戊己庚辛")]); // 24 字节（8 汉字 × 3B，无尾换行）
        let caps = Capabilities::default();
        let cfg = AssemblyConfig {
            capabilities: &caps,
            tools: &[],
            project_root: &root,
            home: None,
            skills: &[],
            user_turn: None,
            context_limit: 9, // 3 个汉字（9 字节）后截断
            role_override: None,
            system_prompt: None,
            append_system_prompt: None,
            no_context_files: false,
            net_enabled: true,
        };
        let p = assemble(&cfg);
        let ctx = &p.segments[4].content;
        assert!(ctx.contains("甲乙丙"), "截断点前内容保留：{ctx}");
        assert!(!ctx.contains("己庚辛"), "截断点后内容丢弃：{ctx}");
        assert!(
            ctx.contains("已截断（原 24 字节，上限 9 字节）"),
            "显式标记：{ctx}"
        );
        assert!(ctx.contains("就地截断 1 个"), "{ctx}");
    }

    /// 层 6：易变，置末尾，不计入前缀。
    #[test]
    fn user_turn_is_outside_prefix() {
        let (_d, root) = fixture(&[]);
        let caps = Capabilities::default();
        let without = assemble(&config(&root, &caps, &[], None));
        let with = assemble(&config(&root, &caps, &[], Some("帮我修 bug")));
        assert_eq!(with.prefix_text, without.prefix_text, "层 6 不进前缀");
        assert!(with.final_text.ends_with("帮我修 bug"), "层 6 置末尾");
        assert_eq!(
            with.segments.last().expect("有层 6").kind,
            SegmentKind::UserTurn
        );
    }

    /// TC-AC3-4（#115 修订）：**同一可用集 ⇒ 前缀 byte-identical**（缓存判据）；
    /// 可用集裁减 ⇒ 工具定义段随之变化（「看得见调不动」退役）；元数据同步。
    #[test]
    fn tc_ac3_4_same_available_set_identical_and_trimming_visible() {
        let (_d, root) = fixture(&[]);
        let caps = Capabilities {
            tool_groups: ["fs".to_string(), "search".to_string()]
                .into_iter()
                .collect(),
        };
        // 同一可用集两次装配 ⇒ byte-identical（缓存判据）。
        let tools = vec![tool("fs"), tool("bash")]; // 故意乱序：fs 在前
        let a = assemble(&config(&root, &caps, &tools, None));
        let b = assemble(&config(&root, &caps, &tools, None));
        assert_eq!(
            a.prefix_text, b.prefix_text,
            "同一可用集必须 byte-identical"
        );
        // 工具定义段按名称排序（与传入顺序无关）。
        let (bash, fs) = (
            a.prefix_text.find("### tool bash").expect("bash"),
            a.prefix_text.find("### tool fs").expect("fs"),
        );
        assert!(bash < fs, "工具定义段按名称排序（{bash}<{fs}）");
        // 可用集裁减（去掉 bash）⇒ 前缀变化：工具段随之裁减（言行一致）。
        let trimmed = vec![tool("fs")];
        let c = assemble(&config(&root, &caps, &trimmed, None));
        assert_ne!(a.prefix_text, c.prefix_text, "可用集变化必须反映到前缀");
        assert!(
            !c.prefix_text.contains("### tool bash"),
            "被裁减的工具不得出现"
        );
        assert!(c.prefix_text.contains("### tool fs"), "保留的工具必须在");
        // 元数据同步反映可用性。
        assert_eq!(
            a.available_tool_groups,
            vec!["fs".to_string(), "search".to_string()]
        );
    }

    /// `/view-prompt` 导出：各段来源齐全；层 6 与元数据在「不计入前缀」区。
    #[test]
    fn view_export_lists_sources_and_excludes_turn_from_prefix_section() {
        let (_d, root) = fixture(&[("AGENTS.md", "规则\n")]);
        let caps = Capabilities {
            tool_groups: ["bash".to_string()].into_iter().collect(),
        };
        let p = assemble(&config(&root, &caps, &[], Some("本轮")));
        let v = p.view();
        assert!(
            v.contains("[1/6] base system prompt ← 来源: builtin:base@v5"),
            "{v}"
        );
        assert!(
            v.contains("[2/6] host capabilities ← 来源: builtin:host-capabilities"),
            "{v}"
        );
        assert!(v.contains("[3/6] role ← 来源: builtin:role"), "{v}");
        assert!(v.contains("[4/6] skills ← 来源: builtin:skills"), "{v}");
        assert!(
            v.contains("[5/6] project context files ← 来源: discovery:AGENTS.md 规则表"),
            "{v}"
        );
        let sep = v.find("── 以下不计入缓存前缀 ──").expect("分隔线");
        let turn = v.find("[6/6] user/turn").expect("层 6");
        let meta = v.find("可用性元数据: bash").expect("可用性");
        assert!(sep < turn && turn < meta, "层 6 与元数据都在分隔线之后");
        assert!(v.contains("前缀 "), "含前缀字节数：{v}");
    }

    /// 读取失败注记经装配透出（不算静默：/view-prompt 可见，前缀不含该文件）。
    #[test]
    fn unreadable_context_surfaces_note_not_prefix() {
        let (_d, root) = fixture(&[]);
        fs::create_dir(root.join("AGENTS.md")).expect("目录冒充文件");
        let caps = Capabilities::default();
        let p = assemble(&config(&root, &caps, &[], None));
        assert!(
            p.notes.iter().any(|n| n.contains("读取失败")),
            "{:?}",
            p.notes
        );
        assert!(p.prefix_text.contains("（无上下文文件）"), "坏文件不进前缀");
    }

    /// Issue #99 A-3：层 4 技能段由发现驱动——给定列表逐条进入前缀（含层标签）。
    #[test]
    fn skills_segment_is_discovery_driven() {
        let (_d, root) = fixture(&[]);
        let caps = Capabilities::default();
        let skills = vec![
            Skill::from_content(
                "docx",
                crate::prompt::skills::SkillSource::User,
                std::path::PathBuf::from("/h/.soxbot/skills/docx/SKILL.md"),
                "# 文档技能\n\n> **用途**：生成与改写文档。\n",
            ),
            Skill::from_content(
                "repo",
                crate::prompt::skills::SkillSource::Workspace,
                std::path::PathBuf::from("/w/.soxbot/skills/repo/SKILL.md"),
                "# 仓库技能\n",
            ),
        ];
        let cfg = AssemblyConfig {
            capabilities: &caps,
            tools: &[],
            project_root: &root,
            home: None,
            skills: &skills,
            user_turn: None,
            context_limit: AssemblyConfig::DEFAULT_CONTEXT_LIMIT,
            role_override: None,
            system_prompt: None,
            append_system_prompt: None,
            no_context_files: false,
            net_enabled: true,
        };
        let p = assemble(&cfg);
        assert!(
            p.prefix_text.contains(
                "== [4/6] skills ==\n技能：共 2 个（builtin 0 + user 1 + workspace/extra 1；/reload 热重载）"
            ),
            "{}",
            p.prefix_text
        );
        assert!(
            p.prefix_text.contains(
                "<name>docx</name>\n    <description>文档技能：生成与改写文档。</description>\n    <location>skill:docx</location>"
            ),
            "{}",
            p.prefix_text
        );
        assert!(
            p.prefix_text.contains(
                "<name>repo</name>\n    <description>仓库技能</description>\n    <location>skill:repo</location>"
            ),
            "{}",
            p.prefix_text
        );
        assert_eq!(
            p.segments[3].source, "builtin:skills",
            "段身份不变（重建的是内容，不是来源标注）"
        );
    }

    /// 重建一致性：以 SkillLibrary 重扫结果重入装配 ⇒ 层 4 段与 segment_content
    /// byte-identical（/reload 后段重建的判据；TC-A6-1 数据侧闭环）。
    #[test]
    fn tc_a6_1_reload_then_assemble_matches_segment_content() {
        let d = tempfile::tempdir().expect("tmp");
        let ws_root = d.path().join(".soxbot/skills");
        let dir = ws_root.join("deploy");
        std::fs::create_dir_all(&dir).expect("技能目录");
        std::fs::write(dir.join("SKILL.md"), "发布说明怎么写\n").expect("SKILL.md");
        let roots = crate::prompt::skills::SkillRoots {
            user: None,
            workspace: Some(ws_root),
            extra: Vec::new(),
        };
        let mut lib = crate::prompt::skills::SkillLibrary::discover(&roots);
        assert_eq!(lib.count(), 7); // #162: 1 用户 + 6 内置
        let report = lib.reload(&roots); // 无变化重载：库仍可用
        assert_eq!(report.count, 7);
        let (_d2, root) = fixture(&[]);
        let caps = Capabilities::default();
        let cfg = AssemblyConfig {
            capabilities: &caps,
            tools: &[],
            project_root: &root,
            home: None,
            skills: lib.skills(),
            user_turn: None,
            context_limit: AssemblyConfig::DEFAULT_CONTEXT_LIMIT,
            role_override: None,
            system_prompt: None,
            append_system_prompt: None,
            no_context_files: false,
            net_enabled: true,
        };
        let p = assemble(&cfg);
        assert_eq!(
            p.segments[3].content,
            super::super::skills::segment_content(lib.skills(), caps.tool_groups.contains("skill")),
            "层 4 段 = segment_content（无缓存副本，重载即重建）"
        );
        assert!(p.prefix_text.contains("<name>deploy</name>"));
    }

    fn tool(name: &str) -> ToolDef {
        ToolDef {
            name: name.to_string(),
            description: format!("{name} 的描述"),
            parameters_schema: serde_json::json!({
                "type": "object",
                "properties": { "path": { "type": "string" } }
            }),
        }
    }
}
