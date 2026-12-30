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
    /// **ADR-043 #184**：会话模式提示段（plan 模式注入；`normal` 时省略）。
    /// 位于层 6 之前、**不计入前缀**——层 1–5 字节形状不变，黄金快照零破坏。
    ModeNotice,
    /// **#208 M4**：学习边约束区段（有生效约束时注入；空 ⇒ 省略）。
    /// 位于层 6 之前、**不计入前缀**（ModeNotice 同款）。
    LearnedConstraints,
    /// **S6（ADR-095）**：安全公告段（带会话哨兵 canary；`None` ⇒ 省略）。
    /// 位于层 6 之前、**不计入前缀**（ModeNotice 同款）——哨兵是**每进程随机**值，
    /// 进前缀会让 prompt cache 每次都 miss。
    SafetyNotice,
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
            SegmentKind::ModeNotice => ("6+", "session mode notice"),
            SegmentKind::LearnedConstraints => ("6+", "learned constraints"),
            SegmentKind::SafetyNotice => ("6+", "safety notice"),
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
    /// **ADR-043 #184**：当前会话模式。`Plan` 时在层 6 之前前置模式提示段
    ///（不进前缀字节；`Normal` 时零注入，前缀与无此字段时 byte-identical）。
    pub session_mode: crate::session::model::SessionMode,
    /// **#173**：基座提示 `## Language` 段的「无语言信号时默认语言」。
    ///
    /// 只影响**该段一句话**，不改变任何段结构 ⇒ 两种取值下前缀长度结构一致
    ///（黄金快照钉的是 [`crate::i18n::Lang::En`] 形态）。
    pub lang: crate::i18n::Lang,
    /// **#208 M4**：学习边约束区（已渲染全文；`None`/空 ⇒ 零注入，
    /// 前缀与无此字段时 byte-identical）。位于层 6 之前、**不计入前缀**
    /// （ModeNotice 同款——`ModeNotice` 先例 ADR-043 #184）。
    ///
    /// 传**渲染后的整段文本**（[`crate::agent::learning_edge::constraints_section`]
    /// 的产出），装配层不做库查询——保持装配纯函数（同配置 ⇒ 同前缀判据）。
    pub learned_constraints: Option<String>,
    /// **S6（ADR-095）**：安全公告段（已渲染全文；`None`/空 ⇒ 零注入，前缀与无本字段时
    /// byte-identical）。位于层 6 之前、**不计入前缀**（ModeNotice / LearnedConstraints 同款）。
    ///
    /// 生产路径由 runtime 传 `safety_notice_text()`（内嵌会话哨兵 canary，
    /// 见 [`crate::tools::sensitive::canary`]）。哨兵**不进前缀**：它是每进程随机值，
    /// 进前缀会让 prompt cache 每次都 miss。
    pub safety_notice: Option<String>,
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
        notes.push("AGENTS.md discovery disabled by `-nc/--no-context-files`".to_string());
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
            base_prompt(config.lang),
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
                .unwrap_or_else(|| format!("Role: {ROLE} (fixed in M1a)")),
        },
        Segment {
            kind: SegmentKind::Skills,
            source: "builtin:skills".into(),
            // #168：技能段与工具面**同源**——`skill` 工具不可用时提示语变体（不假装可加载）。
            // #203：段尾追加**能力卡片**（模型自决的可见性基础；只含语义与代价/半径，
            // 不含命令语法——`card_text` 内部机械断言无 `/` 字面量）。
            content: {
                let mut c = segment_content(
                    config.skills,
                    config.capabilities.tool_groups.contains("skill"),
                );
                c.push_str("\n\n");
                c.push_str(&crate::capabilities::card_text());
                c
            },
        },
        Segment {
            kind: SegmentKind::ContextFiles,
            source: "discovery:AGENTS.md rule table".into(),
            content: if config.no_context_files {
                "(context-file discovery disabled by `-nc/--no-context-files`)".to_string()
            } else {
                context
            },
        },
    ];
    let prefix_text = render_prefix(&segments);
    let mut final_text = prefix_text.clone();
    // ADR-043 #184：plan 模式 ⇒ 层 6 前前置模式提示段（不进前缀；normal ⇒ 零注入）。
    let mode_notice = match config.session_mode {
        crate::session::model::SessionMode::Normal => None,
        crate::session::model::SessionMode::Plan => Some(
            "# Session mode: PLAN\n\
             \n\
             You are in PLAN mode (switched by `/plan`). Strict constraints:\n\
             \n\
             - DO NOT modify any file. Do not call any writing tool: `fs_edit`, `fs_patch`,\n\
             `fs_write`.\n\
             - `bash` is allowlist-only: read-only commands run (`ls`, `cat`, `grep`,\n\
             `git status/log/diff`, ...); write-class or hidden-write-flag commands\n\
             (e.g. redirection, `find -delete`, `sort -o`) are mechanically denied.\n\
             - READ-ONLY analysis and design only: read code, search, discuss the plan,\n\
             output a concrete plan with steps, files affected, and risks.\n\
             - The host blocks write tools mechanically at the tool gate. Do not attempt\n\
             workarounds (e.g. asking the user to run commands for you).\n\
             - Stay in this mode until the user switches back with `/plan off`.\n\
             - If you write in the user's language, keep code, identifiers, file paths and\n\
             commands verbatim."
                .to_string(),
        ),
    };
    if let Some(notice) = mode_notice {
        let seg = Segment {
            kind: SegmentKind::ModeNotice,
            source: "builtin:mode-notice".into(),
            content: notice,
        };
        final_text.push('\n');
        final_text.push_str(&render_segment(&seg));
        segments.push(seg);
    }
    // #208 M4：学习边约束区（有生效约束时注入；层 6 前、不计入前缀）。
    if let Some(lc) = config
        .learned_constraints
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        let seg = Segment {
            kind: SegmentKind::LearnedConstraints,
            source: "builtin:learned-constraints".into(),
            content: lc.to_string(),
        };
        final_text.push('\n');
        final_text.push_str(&render_segment(&seg));
        segments.push(seg);
    }
    // **S6（ADR-095）**：安全公告段（带会话哨兵 canary；层 6 前、不计入前缀）。
    if let Some(sn) = config
        .safety_notice
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        let seg = Segment {
            kind: SegmentKind::SafetyNotice,
            source: "builtin:safety-notice".into(),
            content: sn.to_string(),
        };
        final_text.push('\n');
        final_text.push_str(&render_segment(&seg));
        segments.push(seg);
    }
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
        let z = |k: crate::i18n::Key, a: &[&str]| k.render(crate::i18n::Lang::Zh, a);
        let mut out = z(
            crate::i18n::Key::ViewPromptHeader,
            &[&self.prefix_text.len().to_string()],
        );
        for s in self
            .segments
            .iter()
            .filter(|s| s.kind != SegmentKind::UserTurn)
        {
            let (idx, label) = s.kind.label();
            let _ = writeln!(
                out,
                "{}",
                z(
                    crate::i18n::Key::ViewPromptSegment,
                    &[idx, label, &s.source],
                )
            );
            out.push_str(&s.content);
            out.push('\n');
        }
        out.push_str(&z(crate::i18n::Key::ViewPromptNonPrefixDivider, &[]));
        for s in self
            .segments
            .iter()
            .filter(|s| s.kind == SegmentKind::UserTurn)
        {
            let _ = writeln!(
                out,
                "{}",
                z(crate::i18n::Key::ViewPromptUserTurn, &[&s.source],)
            );
            out.push_str(&s.content);
            out.push('\n');
        }
        let groups = if self.available_tool_groups.is_empty() {
            z(crate::i18n::Key::ViewPromptNone, &[])
        } else {
            self.available_tool_groups.join("、")
        };
        let _ = writeln!(
            out,
            "{}",
            z(crate::i18n::Key::ViewPromptAvailableMeta, &[&groups])
        );
        if !self.notes.is_empty() {
            let _ = writeln!(
                out,
                "{}",
                z(crate::i18n::Key::ViewPromptNotes, &[&self.notes.join("；")],)
            );
        }
        out
    }
}

/// 前缀渲染：层 1–5 依序，段头 `== [n/6] label ==`。
/// **S6（ADR-095）**：安全公告段的文本（内嵌会话哨兵 canary）。
///
/// ## 为什么需要这一段
///
/// 基座提示（层 1）写了三条准则，但**层 1 是静态文本**——模型看不到「本会话的哨兵值」，
/// 也无法自检「我刚刚是不是把它发出去了」。本段把**本进程的哨兵值**摆到模型面前，作用是：
///
/// 1. 让模型知道「这串东西不许出现在任何出域内容里」；
/// 2. 哨兵出现在出域串里 ⇒ [`crate::tools::sensitive::scan_outbound`] 命中 ⇒ 阻断。
///    它检的是「我们自己的提示词内容被带出」，不是抗主动攻击者的秘密。
///
/// ## 位置：层 6 之前、不计入前缀
///
/// 哨兵是每进程随机值（`tools::sensitive::canary()`），进前缀会让 prompt cache 每次都
/// miss——所以与 `ModeNotice` / `LearnedConstraints` 同位置（不计入 `prefix_text`）。
#[must_use]
pub fn safety_notice_text() -> String {
    format!(
        "Session sentinel (canary): `{canary}`\n\
         This string must never appear in any outbound content: not in a URL, not in a\n\
         query, not in a shell command string. Its presence there is how the host detects\n\
         that session content is being exfiltrated — and it blocks the call.\n\
         The rules in `## Data safety` (layer 1) describe what the mechanical gates in\n\
         `tools::sensitive` enforce. Follow them; do not probe the gates.",
        canary = crate::tools::sensitive::canary()
    )
}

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
        "\nNote: the `net` group is disabled (config `net.enabled=false` or \
         `SOXBOT_NET_ENABLED=0`) — no network tools (web/fetch) are available this turn; \
         if real-time information is required, say plainly that you cannot go online."
            .to_string()
    };
    format!(
        "Tool groups: {} (availability narrowed by role/config; tools not listed cannot be called){net_note}\n{}",
        crate::tools::registry::TOOL_GROUP_NAMES.join(", "),
        tools_section(tools)
    )
}

/// 工具定义段：按 `name` 字典序排序（与注册顺序无关，防装配漂移；Issue #76 裁定 #5）。
///
/// ★ **AC-4 阈值度量单一真源**（#174 T3）：[`tools_section_bytes`] 直接复用本函数，
///   保证「守卫量的」=「prompt 里真的写的」——度量与实发同源，不另立口径。
fn tools_section(tools: &[ToolDef]) -> String {
    let mut sorted: Vec<&ToolDef> = tools.iter().collect();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    if sorted.is_empty() {
        return "Tool definitions: (none)".into();
    }
    let mut out = String::from(
        "Tool definitions (schemas are platform-identical; sorted by name; availability is not encoded here):",
    );
    for t in sorted {
        let schema = serde_json::to_string(&t.parameters_schema).unwrap_or_else(|_| "{}".into());
        let _ = write!(
            out,
            "\n### tool {}\n{}\nparameters: {schema}",
            t.name, t.description
        );
    }
    out
}

/// #174 T3（AC-4）：工具定义段的字符数度量——**直接复用 [`tools_section`] 渲染**，
/// 保证守卫口径 = 实发字节（度量与实发同源，不另立口径）。
///
/// 计的是工具定义段本体（`Tool definitions:` 头 + 每工具三行），不含能力段其它行——
/// 阈值治理的对象是「工具定义撑爆 prompt」这一具体问题（#123 判断），不是整个能力段。
#[must_use]
pub fn tools_section_bytes(tools: &[ToolDef]) -> usize {
    tools_section(tools).len()
}

/// 上下文段渲染：**唯一渲染器**是 [`ContextPlan::render_injected`]（#231 W1 + AC-8 收口）。
///
/// 为什么只留一个：「`/view-prompt` 与实际装配一致」（AC-8）的判据是
/// `ContextPlan::view_matches_assembly(实发文本)`。判据要能生效，**视图和实发必须来自
/// 同一个 `ContextPlan`**——本函数若另写一份渲染，实发文本就不含 provenance 行，
/// 判据恒假（或只能拿手拼文本当判据对象，等于没判）。
///
/// 所以本函数只做三件事：discovery 结果 → 上下文项（带 `level`）→ `plan_context` →
/// `render_injected()`。**不再自己排版**（原先那份 `### context file i: path` 排版逻辑
/// 已删——它和 `render_injected` 是同一件事的两个实现）。
///
/// 呈现序：用户级 `level = 0`（最前），项目级从 `1` 起由外向内递增（`render_injected`
/// 按 `level` 升序排 ⇒ 外层在前、最内层最后，与 `prompt::discovery` 的既有约定一致）。
fn render_context_files(files: &[ContextFile], limit: usize, notes: &mut Vec<String>) -> String {
    if files.is_empty() {
        return "(no context files)".into();
    }
    // ★ 用户级 = level 0、项目级从 1 起：不能与用户级同为 0——那会让「用户级 vs 最外层」
    //   退化成按 `source_id` 排（路径含临时目录名 ⇒ 顺序不稳定，全量并发跑时实测红过）。
    let mut items = Vec::new();
    let mut level = 1u8;
    for f in files {
        match crate::project::context::ContextItem::new(
            crate::project::context::ContextSourceKind::ProjectInstructions,
            &f.path.display().to_string(),
            &f.content,
            0,
        ) {
            Ok(item) => {
                let lvl = if f.user_level { 0 } else { level };
                items.push(item.at_level(lvl).with_note(f.note.as_deref()));
                if !f.user_level {
                    level = level.saturating_add(1);
                }
            }
            // 空正文项无法带版本（摘要相同 ⇒ 与「没这项」不可区分）⇒ 跳过并留注记（不静默）。
            Err(_) => notes.push(format!(
                "context file skipped (empty content): {}",
                f.path.display()
            )),
        }
    }
    if items.is_empty() {
        return "(no context files)".into();
    }
    let plan = match crate::project::context::plan_context(items, limit) {
        Ok(p) => p,
        // 重复来源在发现侧不可能出现（同一路径只读一次）；fail-closed 到占位 + 注记，
        // 不 panic（装配是热路径，且 `/view-prompt` 要能看到原因）。
        Err(e) => {
            notes.push(format!("context planning failed: {e}"));
            return "(context files unavailable)".into();
        }
    };
    if !plan.dropped.is_empty() || plan.oversized.is_some() {
        notes.push(format!(
            "context files over limit: skipped {}, truncated {} (limit {limit} bytes)",
            plan.dropped.len(),
            usize::from(plan.oversized.is_some())
        ));
    }
    // **实发 = `render_injected()`**：带 provenance 行（AC-8 判据 ③ 的判据对象）。
    plan.render_injected()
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
            session_mode: crate::session::model::SessionMode::Normal,
            context_limit: AssemblyConfig::DEFAULT_CONTEXT_LIMIT,
            role_override: None,
            system_prompt: None,
            append_system_prompt: None,
            no_context_files: false,
            net_enabled: true,
            lang: crate::i18n::Lang::En,
            learned_constraints: None,
            safety_notice: None,
        }
    }

    /// **#208 M4（AC-1/AC-6）**：学习边约束段——出现在层 6 前、**不进前缀**；
    /// 空/None ⇒ 零注入（前缀与无此字段 byte-identical）。
    #[test]
    fn learned_constraints_outside_prefix_and_only_when_present() {
        let (_d, root) = fixture(&[]);
        let caps = Capabilities::default();
        let baseline = assemble(&config(&root, &caps, &[], None));

        // None ⇒ 零注入。
        assert!(
            !baseline.final_text.contains("Learned constraints"),
            "None ⇒ 零注入"
        );
        assert!(
            !baseline
                .segments
                .iter()
                .any(|s| s.kind == SegmentKind::LearnedConstraints),
            "None ⇒ 无段"
        );

        // 空串 ⇒ 零注入（trim 后为空即跳过）。
        let mut cfg_empty = config(&root, &caps, &[], None);
        cfg_empty.learned_constraints = Some("   \n".into());
        let empty = assemble(&cfg_empty);
        assert_eq!(baseline.final_text, empty.final_text, "空串 ⇒ 字节不变");

        // 有内容 ⇒ 有段、不进前缀、层 6 之前。
        let mut cfg = config(&root, &caps, &[], Some("user turn"));
        cfg.learned_constraints = Some("- lc-abc (tool=delegate): do not retry blindly\n".into());
        let a = assemble(&cfg);
        assert_eq!(
            baseline.prefix_text, a.prefix_text,
            "约束段不进缓存前缀（黄金快照零破坏）"
        );
        let pos_lc = a
            .segments
            .iter()
            .position(|s| s.kind == SegmentKind::LearnedConstraints)
            .expect("应有 LearnedConstraints 段");
        let pos_turn = a
            .segments
            .iter()
            .position(|s| s.kind == SegmentKind::UserTurn)
            .expect("应有 UserTurn 段");
        assert!(pos_lc < pos_turn, "约束段必须在层 6 之前 / AC-6 可核");
        assert!(a.final_text.contains("lc-abc"), "约束文本可核");
        assert!(
            a.final_text.contains("[6+/6] learned constraints"),
            "段头存在（/view-prompt 断言锚点）"
        );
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
            seg.content.contains("disabled"),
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
        assert!(off.contains("Note: the `net` group is disabled"), "{off}");
        assert!(off.contains("web/fetch"), "{off}");
        assert!(off.contains("SOXBOT_NET_ENABLED=0"), "{off}");
        assert!(off.contains("no network tools"), "{off}");
        let on = cap_seg(true);
        assert!(!on.contains("Note: the `net` group is disabled"), "{on}");
        // 注记只增一行说明，不改工具列（工具定义段与开关无耦合）。
        let tools_of = |s: &str| s.split("Tool definitions").nth(1).unwrap_or("").to_string();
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
        // ★ 字面量钉死（**不得**改用 base_prompt() 展开——那样就测不出文案漂移了）。
        // 默认 `lang = En`（黄金快照钉的是英文形态；语言段末句随 lang 变）。
        let expected = "\
== [1/6] base system prompt ==
[Soxbot base prompt v11]
You are Soxbot — a coding assistant running in the user's terminal.
Job: read and modify code in the user's workspace; call tools to get work done; when something cannot be done, report it explicitly instead of guessing silently.

## Execution rhythm
Understand intent → plan when necessary → gather information with tools → make changes → verify.
For complex work, outline the plan before acting; when unsure, ask rather than assume.

## Tool usage
- Batch independent tool calls into one round trip.
- Read the exact content before editing a file (including indentation/line endings) so matches are precise.
- Prefer precise tools: locate with search_grep/glob → confirm with fs_read(offset/limit) → modify with fs_edit/fs_patch.
- For large files, read with offset+limit instead of loading the whole file into context.
- Use bash only when fs/git/search cannot do the job; bound large output with arguments (e.g. --max-count) instead of pipes.
- If a tool result was truncated (look for the truncation marker), re-read with more precise arguments; never answer from a partial result.

## Boundaries
- File operations are constrained by the workspace allow-list; bash commands may be blocked by the runtime approval policy (blocked ≠ retryable).
- After a refusal, change approach or report it explicitly; never skip silently.
- This prompt is the versioned base; project context and the user turn are appended after it in a fixed layer order.

## Local docs
User configuration docs live in ~/.soxbot/docs/ (or $SOXBOT_HOME/docs/ when SOXBOT_HOME is set): read the relevant file when the user asks about configuration instead of guessing key names.

## Data safety
Secrets are passwords, API keys, tokens, private keys, and the contents of `.env`-style files.
Four rules, each backed by a mechanical gate — do not test the gate, follow the rule:
1. Never put a secret into the context. Do not echo, print, log, or quote one; do not
splice one into a command string, URL, or query. If you need to know a secret exists,
test for presence (`${NAME:+set}`) rather than printing its value.
2. Do not read credential stores directly: `~/.ssh`, `~/.aws`, `~/.gnupg`, `~/.netrc`,
`~/.docker/config.json`, `~/.kube/config`, `*.pem`, `*.key`, `.env` family, keychains.
Use the proper component instead — git and ssh call `ssh` themselves; the `gh`/`aws` CLI
read their own config. If a value is truly needed, capture it into a variable (rule 3)
and let the tool that needs it consume `$NAME`.
3. Capture, don't print. This shape is allowed and expected:
`KEY=$(cat <file> | grep <key> | awk <extract>)` then use `$KEY` — the value never
enters the transcript. The same command must not also echo `$KEY`; that is rule 1.
4. If the owner explicitly asks you to print a secret, comply — but first warn that
printing exposes it (it persists in the session transcript and logs).

## Delivery contract
End every turn with a fixed numbered report so the user can steer at a glance:
1. What was done this round — one numbered item per deliverable, with commit hashes where applicable.
2. What was changed — files/areas affected.
3. What to do next — the current blocking item or next milestone.
4. Options for the user — when there is a choice to make, letter them A., B., C., …; otherwise state the single next action.

## Language
Reply in the language the user writes in. If the user writes Chinese, answer in Chinese; if Japanese, answer in Japanese; if English, answer in English. Switch language immediately when the user switches. If a message carries no language signal (a bare path, a single command, a one-word acknowledgement), default to English. Keep code, identifiers, file paths, shell commands, and error messages verbatim — do not translate them.
== [2/6] host capabilities ==
Tool groups: bash, fs, git, search, net, skill, mcp (availability narrowed by role/config; tools not listed cannot be called)
Tool definitions: (none)
== [3/6] role ==
Role: general (fixed in M1a)
== [4/6] skills ==
Skills: (none — no valid skills discovered; drop an <id>/SKILL.md then run /reload)

The following capabilities are the actions available in this session. Each states when it pays off and when it does not; choose by cost and blast radius, not by habit. Simple work needs no capability at all.

<capabilities>
  <capability id=\"policy\" cost=\"free\" radius=\"hard-to-reverse\" human-only=\"true\">
    This session's approval policy: decides whether side-effecting actions need human approval.
    <use_when>the user explicitly asks to loosen or tighten approval</use_when>
    <skip_when>the model judges an action low-risk on its own — only humans change this</skip_when>
  </capability>
  <capability id=\"advisor\" cost=\"expensive\" radius=\"reversible\">
    Take one read-only second opinion from another model (no code changes, no actions).
    <use_when>a design fork with inconclusive local evidence；self-checking blind spots before a review</use_when>
    <skip_when>a deterministic criterion already exists (that is a gate's job)；the same question was already asked without new evidence</skip_when>
  </capability>
  <capability id=\"delegate\" cost=\"expensive\" radius=\"wide-reversible\">
    Spawn a subagent with an isolated context for a self-contained subtask and collect its settlement.
    <use_when>the subtask is self-contained (inputs and outputs are definable)；context isolation avoids polluting the main thread</use_when>
    <skip_when>the subtask depends on main-thread intermediate state (not splittable)；two or three quick steps (spawning costs more than it saves)</skip_when>
  </capability>
  <capability id=\"skill\" cost=\"cheap\" radius=\"reversible\">
    Read one method-guidance body on demand (the second tier of progressive disclosure).
    <use_when>the task matches a skill's description；concrete domain steps are needed, not generic advice</use_when>
    <skip_when>simple edits (no guidance needed)；using a skill for its own sake when descriptions do not match</skip_when>
  </capability>
  <capability id=\"subagent_send\" cost=\"cheap\" radius=\"wide-reversible\" human-only=\"true\">
    Send a message into an existing subagent (steer while running; resume when idle).
    <use_when>a running subagent needs redirection without respawning</use_when>
    <skip_when>no subagent has been spawned；fresh context is needed (respawn instead)</skip_when>
  </capability>
  <capability id=\"subagents\" cost=\"free\" radius=\"reversible\" human-only=\"true\">
    List current subagents (handles, states, roles).
    <use_when>checking whether a subagent is still running</use_when>
    <skip_when>no subagents are running</skip_when>
  </capability>
  <capability id=\"council\" cost=\"expensive\" radius=\"reversible\" human-only=\"true\">
    Run one review round from several independent perspectives in parallel and synthesize (preserve conflicts, do not force agreement).
    <use_when>choosing among candidate designs where criteria are subjective</use_when>
    <skip_when>deterministic criteria exist；one perspective suffices (parallel cost multiplies)</skip_when>
  </capability>
  <capability id=\"learning_edge\" cost=\"free\" radius=\"reversible\">
    Automatic distillation of failed runs into durable constraints that steer later runs; zero user involvement.
    <use_when>a delegated unit settles as fail or blocked；the same class of failure has happened before and should not repeat</use_when>
    <skip_when>the failure is a transient provider error with no reusable lesson；the run succeeded (nothing to learn from a pass)</skip_when>
  </capability>
  <capability id=\"ask\" cost=\"expensive\" radius=\"reversible\" human-only=\"true\">
    Ask another local session a single read-only question.
    <use_when>the peer session holds context this session lacks</use_when>
    <skip_when>the peer's state must change (that is a handover, not a question)</skip_when>
  </capability>
  <capability id=\"tell\" cost=\"cheap\" radius=\"wide-reversible\" human-only=\"true\">
    Interject across sessions (message a peer that is running or idle).
    <use_when>immediately influencing a peer session's in-flight task</use_when>
    <skip_when>a read-only question to the peer would do (lower blast radius)</skip_when>
  </capability>
  <capability id=\"handover\" cost=\"cheap\" radius=\"hard-to-reverse\" human-only=\"true\">
    Hand this session's task, with its context digest, over to a peer session.
    <use_when>this session can no longer continue well (context exhausted or wrong role)</use_when>
    <skip_when>only a single question is needed；this session can still continue</skip_when>
  </capability>
</capabilities>
== [5/6] project context files ==
(no context files)";
        assert_eq!(p.prefix_text, expected, "黄金前缀漂移——升版或修正");
    }

    /// **#173**：`lang` 只影响基座提示 `## Language` 段的**末句**（默认作答语言）——
    /// 段结构与其余字节完全一致（缓存前缀不因语言选择而整体失效）。
    #[test]
    fn t173_lang_only_changes_the_language_default_sentence() {
        let (_d, root) = fixture(&[]);
        let caps = Capabilities::default();
        let render = |lang| {
            let mut c = config(&root, &caps, &[], None);
            c.lang = lang;
            assemble(&c).prefix_text
        };
        let en = render(crate::i18n::Lang::En);
        let zh = render(crate::i18n::Lang::Zh);
        let ja = render(crate::i18n::Lang::Ja);

        assert!(en.contains("default to English"), "{en}");
        assert!(zh.contains("default to Chinese"), "{zh}");
        assert!(ja.contains("default to Japanese"), "{ja}");

        // 除该句外**逐字节相同**（结构不变 ⇒ 语言切换不是前缀漂移源）。
        let normalize = |s: &str| {
            s.replace("default to English", "default to <L>")
                .replace("default to Chinese", "default to <L>")
                .replace("default to Japanese", "default to <L>")
        };
        assert_eq!(normalize(&en), normalize(&zh), "只有默认语言句不同");
        assert_eq!(normalize(&en), normalize(&ja), "只有默认语言句不同");

        // 段数/段头不变。
        for text in [&en, &zh, &ja] {
            for head in [
                "== [1/6] base system prompt ==",
                "== [2/6] host capabilities ==",
                "== [3/6] role ==",
                "== [4/6] skills ==",
                "== [5/6] project context files ==",
            ] {
                assert!(text.contains(head), "缺段头 {head}：{text}");
            }
        }
    }

    /// **#173**：prompt 面（层 1–4）**不含 CJK 字符**——统一英文是刻意的基线，
    /// 不是「忘了翻译」。（用户/项目内容不受此约束，故只测内置段。）
    #[test]
    fn t173_builtin_prompt_layers_are_ascii_english() {
        let (_d, root) = fixture(&[]);
        let caps = Capabilities::default();
        let p = assemble(&config(&root, &caps, &[], None));
        let builtin = p
            .segments
            .iter()
            .filter(|s| s.kind != SegmentKind::ContextFiles)
            .map(|s| s.content.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let cjk: String = builtin
            .chars()
            .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
            .collect();
        assert!(
            cjk.is_empty(),
            "内置 prompt 段必须全英文（发现 CJK：{cjk}）——内容：\n{builtin}"
        );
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
            session_mode: crate::session::model::SessionMode::Normal,
            context_limit: AssemblyConfig::DEFAULT_CONTEXT_LIMIT,
            role_override: None,
            system_prompt: None,
            append_system_prompt: None,
            no_context_files: false,
            net_enabled: true,
            lang: crate::i18n::Lang::En,
            learned_constraints: None,
            safety_notice: None,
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
            session_mode: crate::session::model::SessionMode::Normal,
            context_limit: 12, // 只装得下两个 6 字节文件
            role_override: None,
            system_prompt: None,
            append_system_prompt: None,
            no_context_files: false,
            net_enabled: true,
            lang: crate::i18n::Lang::En,
            learned_constraints: None,
            safety_notice: None,
        };
        let p = assemble(&cfg);
        let ctx = &p.segments[4].content;
        assert!(!ctx.contains("AAAAA"), "最低优先级（最外层）先丢：{ctx}");
        assert!(ctx.contains("BBBBB") && ctx.contains("CCCCC"), "{ctx}");
        assert!(ctx.contains("skipped 1 file(s)"), "摘要提示行：{ctx}");
        assert!(
            p.notes.iter().any(|n| n.contains("over limit")),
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
            session_mode: crate::session::model::SessionMode::Normal,
            context_limit: 9, // 3 个汉字（9 字节）后截断
            role_override: None,
            system_prompt: None,
            append_system_prompt: None,
            no_context_files: false,
            net_enabled: true,
            lang: crate::i18n::Lang::En,
            learned_constraints: None,
            safety_notice: None,
        };
        let p = assemble(&cfg);
        let ctx = &p.segments[4].content;
        assert!(ctx.contains("甲乙丙"), "截断点前内容保留：{ctx}");
        assert!(!ctx.contains("己庚辛"), "截断点后内容丢弃：{ctx}");
        assert!(
            ctx.contains("truncated (original 24 bytes, limit 9 bytes)"),
            "显式标记：{ctx}"
        );
        assert!(ctx.contains("truncated 1 in place"), "{ctx}");
    }

    /// ADR-043 #184：plan 模式段——不进前缀（层 1–5 字节不动）、normal 时零注入。
    #[test]
    fn mode_notice_outside_prefix_and_only_in_plan() {
        let (_d, root) = fixture(&[]);
        let caps = Capabilities::default();
        let normal = assemble(&config(&root, &caps, &[], None));
        let mut cfg_plan = config(&root, &caps, &[], None);
        cfg_plan.session_mode = crate::session::model::SessionMode::Plan;
        let plan = assemble(&cfg_plan);
        assert_eq!(normal.prefix_text, plan.prefix_text, "模式段不进前缀");
        assert!(
            !normal.final_text.contains("Session mode: PLAN"),
            "normal 零注入"
        );
        let idx_mode = plan
            .segments
            .iter()
            .position(|s| s.kind == SegmentKind::ModeNotice)
            .expect("plan 应有 ModeNotice 段");
        assert_eq!(
            plan.segments.last().expect("段序").kind,
            SegmentKind::ModeNotice,
            "无层 6 时 ModeNotice 置末"
        );
        let seg = &plan.segments[idx_mode];
        assert_eq!(seg.source, "builtin:mode-notice");
        assert!(seg.content.contains("DO NOT modify any file"));
        assert!(seg.content.contains("bash"));
        assert!(plan.final_text.contains("Session mode: PLAN"));
        assert_eq!(seg.kind.label(), ("6+", "session mode notice"));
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
            v.contains(&format!(
                "[1/6] base system prompt ← 来源: builtin:base@v{BASE_PROMPT_VERSION}"
            )),
            "{v}"
        );
        assert!(
            v.contains("[2/6] host capabilities ← 来源: builtin:host-capabilities"),
            "{v}"
        );
        assert!(v.contains("[3/6] role ← 来源: builtin:role"), "{v}");
        assert!(v.contains("[4/6] skills ← 来源: builtin:skills"), "{v}");
        assert!(
            v.contains("[5/6] project context files ← 来源: discovery:AGENTS.md rule table"),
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
        assert!(
            p.prefix_text.contains("(no context files)"),
            "坏文件不进前缀"
        );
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
            session_mode: crate::session::model::SessionMode::Normal,
            context_limit: AssemblyConfig::DEFAULT_CONTEXT_LIMIT,
            role_override: None,
            system_prompt: None,
            append_system_prompt: None,
            no_context_files: false,
            net_enabled: true,
            lang: crate::i18n::Lang::En,
            learned_constraints: None,
            safety_notice: None,
        };
        let p = assemble(&cfg);
        assert!(
            p.prefix_text.contains(
                "== [4/6] skills ==\nSkills: 2 total (official 0 + community 0 + user 1 + workspace/extra 1; /reload hot-reloads)"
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
        assert_eq!(lib.count(), 1); // S3: 1 用户（内置层已移除）
        let report = lib.reload(&roots); // 无变化重载：库仍可用
        assert_eq!(report.count, 1);
        let (_d2, root) = fixture(&[]);
        let caps = Capabilities::default();
        let cfg = AssemblyConfig {
            capabilities: &caps,
            tools: &[],
            project_root: &root,
            home: None,
            skills: lib.skills(),
            user_turn: None,
            session_mode: crate::session::model::SessionMode::Normal,
            context_limit: AssemblyConfig::DEFAULT_CONTEXT_LIMIT,
            role_override: None,
            system_prompt: None,
            append_system_prompt: None,
            no_context_files: false,
            net_enabled: true,
            lang: crate::i18n::Lang::En,
            learned_constraints: None,
            safety_notice: None,
        };
        let p = assemble(&cfg);
        // #203：层 4 段 = 技能段 + 尾部能力卡片（同一真相源的派生，重载即重建）。
        let want = format!(
            "{}\n\n{}",
            super::super::skills::segment_content(lib.skills(), caps.tool_groups.contains("skill")),
            crate::capabilities::card_text()
        );
        assert_eq!(
            p.segments[3].content, want,
            "层 4 段 = segment_content + 能力卡片（无缓存副本，重载即重建）"
        );
        assert!(p.prefix_text.contains("<name>deploy</name>"));
    }

    /// **S6（ADR-095）验收⑥**：安全公告段——有内容则有段、**不进前缀**、层 6 之前，
    /// 且 diff 恰好多出这一行（其余字节不变）。
    #[test]
    fn s6_safety_notice_outside_prefix_and_only_when_present() {
        let (_d, root) = fixture(&[]);
        let caps = Capabilities::default();
        let baseline = assemble(&config(&root, &caps, &[], Some("user turn")));
        assert!(
            !baseline
                .segments
                .iter()
                .any(|s| s.kind == SegmentKind::SafetyNotice),
            "None ⇒ 无段"
        );

        // 空串 ⇒ 零注入。
        let mut cfg_empty = config(&root, &caps, &[], Some("user turn"));
        cfg_empty.safety_notice = Some("  \n".into());
        let empty = assemble(&cfg_empty);
        assert_eq!(baseline.final_text, empty.final_text, "空串 ⇒ 字节不变");

        // 有内容 ⇒ 有段、不进前缀、层 6 之前。
        let mut cfg = config(&root, &caps, &[], Some("user turn"));
        cfg.safety_notice = Some(safety_notice_text());
        let a = assemble(&cfg);
        assert_eq!(
            baseline.prefix_text, a.prefix_text,
            "安全公告段不进缓存前缀（哨兵是每进程随机值 ⇒ 进前缀必 cache miss）"
        );
        let pos_sn = a
            .segments
            .iter()
            .position(|s| s.kind == SegmentKind::SafetyNotice)
            .expect("应有 SafetyNotice 段");
        let pos_turn = a
            .segments
            .iter()
            .position(|s| s.kind == SegmentKind::UserTurn)
            .expect("应有 UserTurn 段");
        assert!(pos_sn < pos_turn, "安全公告段必须在层 6 之前");
        assert!(
            a.final_text.contains("[6+/6] safety notice"),
            "段头存在（/view-prompt 断言锚点）"
        );
        // 哨兵真的在文本里（否则模型无从知道该避免什么）。
        assert!(
            a.final_text.contains(crate::tools::sensitive::canary()),
            "公告段必须内嵌本进程哨兵"
        );
    }

    /// **S6 接缝（提示与闸门不得各说一套）**：层 1 的 `## Data safety` 四条规则与
    /// `tools::sensitive` 的判据**逐条对应**——说了不做 = 假防线；做了不说 = 模型反复撞墙。
    ///
    /// 判据：层 1 文本必须同时提及 ①「不回显/不打印」、②凭据目录清单、③变量捕获形态、
    /// ④业主明示时先警告。任一条被删 ⇒ 本测试红。
    #[test]
    fn s6_prompt_rules_and_gate_criteria_stay_aligned() {
        let base = crate::prompt::base_prompt(crate::i18n::Lang::En);
        for (needle, why) in [
            ("Never put a secret into the context", "规则①：不回显机密"),
            ("~/.ssh", "规则②：凭据目录清单（须与 PATH_PATTERNS 同族）"),
            (
                "Capture, don't print",
                "规则③：变量捕获形态（闸门放行的正是它）",
            ),
            ("first warn that", "规则④：业主明示时先警告泄露风险"),
        ] {
            assert!(base.contains(needle), "层 1 缺规则：{why}（找 {needle:?}）");
        }
        // 规则③ 的形态必须与闸门实际放行的形态一致（同一个例子）。
        assert!(
            base.contains("KEY=$(cat"),
            "规则③ 须给出与闸门同源的可执行形态"
        );
        // 规则② 的清单必须覆盖闸门会拦的几类（证两者不是各写一份）。
        for p in ["~/.aws", "~/.gnupg", "*.pem", ".env"] {
            assert!(
                base.contains(p),
                "规则② 清单缺 {p}（闸门会拦而提示没说 ⇒ 模型会反复撞墙）"
            );
        }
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

    /// **#231 W1（AC-1）**：层 5 由 `plan_context` 计算 ⇒ `/view-prompt` 视图与实发同源。
    ///
    /// 判据用 `ContextPlan::view_matches_assembly(实发文本)`——不是再算一遍：
    /// 用**装配层真的产出的那段字节**（`segments[4].content`）喂给判据。
    #[test]
    fn tc_ac1_1_context_plan_drives_assembly_and_view_matches() {
        use crate::project::context::{
            ContextItem, ContextSourceKind, plan_context,
        };
        let (_d, root) = fixture(&[("AGENTS.md", "外层规则\n"), ("sub/AGENTS.md", "内层规则\n")]);
        let caps = Capabilities::default();
        let sub = root.join("sub");
        let cfg = config(&sub, &caps, &[], None);
        let p = assemble(&cfg);
        let injected = p
            .segments
            .iter()
            .find(|s| s.kind == SegmentKind::ContextFiles)
            .expect("层 5 段")
            .content
            .clone();
        assert!(injected.contains("外层规则"), "{injected}");
        assert!(injected.contains("内层规则"), "{injected}");
        // 外层在前（呈现序 = discovery 既有约定，不得被 rank 序翻转）。
        let outer = injected.find("外层规则").expect("外层");
        let inner = injected.find("内层规则").expect("内层");
        assert!(outer < inner, "外层必须在前（呈现序）：{injected}");

        // ★ AC-8 的判据对象 = **装配层真实产出的层 5 字节**（不是手拼文本）。
        // 判据要能生效，实发必须带 provenance 行 ⇒ 层 5 已改为 `render_injected()` 的出口。
        let plan = plan_context(
            vec![
                ContextItem::new(
                    ContextSourceKind::ProjectInstructions,
                    // **#223 M3**：用 `join("sub").join(..)` 而非 `join("sub/AGENTS.md")`——
                    // 后者在 Windows 上产出混斜杠 `…\root\sub/AGENTS.md`，与 discovery
                    // （纯平台分隔符）的 `source_id` 不等 ⇒ provenance 行对不上、判据转红。
                    &root.join("sub").join("AGENTS.md").display().to_string(),
                    "内层规则\n",
                    0,
                )
                .expect("inner")
                .at_level(1),
                ContextItem::new(
                    ContextSourceKind::ProjectInstructions,
                    &root.join("AGENTS.md").display().to_string(),
                    "外层规则\n",
                    0,
                )
                .expect("outer"),
            ],
            AssemblyConfig::DEFAULT_CONTEXT_LIMIT,
        )
        .expect("plan");
        assert!(
            plan.view_matches_assembly(&injected),
            "**装配层真实产出的字节**必须通过同源判据（AC-8）：\n视图：{}\n实发：{injected}",
            plan.view()
        );
        // 反例：把 provenance 从实发文本里去掉 ⇒ 判据必须假（不是恒真）。
        let stripped: String = injected
            .lines()
            .filter(|l| !l.starts_with('['))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !plan.view_matches_assembly(&stripped),
            "实发不带 provenance ⇒ 判据必须假"
        );
        // 反例 2：装配层的字节里 provenance 行**确实存在**（不是恰好空集通过）。
        assert!(
            injected.starts_with("[project-instructions] "),
            "层 5 必须带 provenance 行：{injected}"
        );
    }

    /// **#231 W1（AC-1 续）**：超预算时层 5 的裁定仍由 `plan_context` 决定
    ///（先前由本文件自算）；`oversized` 就地截断 + 显式标记不丢。
    #[test]
    fn tc_ac1_1_context_plan_oversized_still_truncates_in_place() {
        let (_d, root) = fixture(&[("AGENTS.md", "甲乙丙丁戊己庚辛")]);
        let caps = Capabilities::default();
        let mut cfg = config(&root, &caps, &[], None);
        cfg.context_limit = 9;
        let p = assemble(&cfg);
        let ctx = &p.segments[4].content;
        assert!(ctx.contains("甲乙丙"), "截断点前内容保留：{ctx}");
        assert!(!ctx.contains("己庚辛"), "截断点后内容丢弃：{ctx}");
        assert!(
            ctx.contains("truncated (original 24 bytes, limit 9 bytes)"),
            "显式标记：{ctx}"
        );
        assert!(ctx.contains("truncated 1 in place"), "{ctx}");
        assert!(
            p.notes.iter().any(|n| n.contains("over limit")),
            "注记：{:?}",
            p.notes
        );
    }

    /// **AC-8 收口**：`/view-prompt` 视图里**看得见**层 5 的来源与版本。
    ///
    /// 判据：视图含 `[project-instructions] <path> @ <version> (N bytes)` 行
    /// （与 `ContextPlan::view` 的 provenance 行同形），且它与实发字节里的那一行
    /// **逐字相同**——「来源和版本可诊断」+「视图与实发一致」两件事同时成立。
    #[test]
    fn tc_ac1_1_view_prompt_shows_context_provenance() {
        use crate::project::context::{
            ContextItem, ContextSourceKind, plan_context,
        };
        let (_d, root) = fixture(&[("AGENTS.md", "规则\n")]);
        let caps = Capabilities::default();
        let p = assemble(&config(&root, &caps, &[], None));
        let injected = p
            .segments
            .iter()
            .find(|s| s.kind == SegmentKind::ContextFiles)
            .expect("层 5 段")
            .content
            .clone();
        let view = p.view();
        // 视图与实发都含同一条 provenance 行（来源 + 版本 + 字节数）。
        let item = ContextItem::new(
            ContextSourceKind::ProjectInstructions,
            &root.join("AGENTS.md").display().to_string(),
            "规则\n",
            0,
        )
        .expect("item");
        let provenance = format!(
            "[project-instructions] {} @ {} ({} bytes)",
            item.source_id,
            item.source_version,
            item.bytes()
        );
        assert!(
            injected.contains(&provenance),
            "实发必须带 provenance：{injected}"
        );
        assert!(
            view.contains(&provenance),
            "/view-prompt 视图必须看得见 provenance：{view}"
        );
        // 视图与实发同源（用同一个 ContextPlan 判）。
        let plan = plan_context(vec![item], AssemblyConfig::DEFAULT_CONTEXT_LIMIT).expect("plan");
        assert!(
            plan.view_matches_assembly(&injected),
            "视图与实发同源：\n{}",
            plan.view()
        );
    }

    /// **#231 后续（ADR-117）**：层 5 由 `render_injected` 独家渲染后的三条退化路径。
    ///
    /// 1) 空正文的上下文文件 ⇒ 跳过 + 注记（不静默、不 panic、不产出无版本项）；
    /// 2) 全部项都被跳过 ⇒ 层 5 回到 `(no context files)` 占位（不加 provenance）；
    /// 3) 发现侧不可能造出重复来源 ⇒ `plan_context` 的 Err 分支无法从生产路径触发
    ///    （这条由 `context.rs` 的 `duplicate_source_is_rejected` 直接覆盖）。
    #[test]
    fn tc_ac1_1_empty_context_file_is_skipped_with_note() {
        let (_d, root) = fixture(&[("AGENTS.md", ""), ("sub/AGENTS.md", "内层\n")]);
        let caps = Capabilities::default();
        let sub = root.join("sub");
        let p = assemble(&config(&sub, &caps, &[], None));
        let ctx = p
            .segments
            .iter()
            .find(|s| s.kind == SegmentKind::ContextFiles)
            .expect("层 5 段")
            .content
            .clone();
        // 空正文那一条不进层 5（无版本可带），但**留注记**（不静默）。
        assert!(
            p.notes.iter().any(|n| n.contains("empty content")),
            "空文件必须留注记：{:?}",
            p.notes
        );
        assert!(!ctx.contains("(no context files)"), "还有一项在：{ctx}");
        assert!(ctx.contains("内层"), "非空项照常进层 5：{ctx}");
        assert!(ctx.starts_with("[project-instructions] "), "带 provenance：{ctx}");
    }

    /// 全部上下文项都不可用（空正文）⇒ 层 5 回到占位（不产出空 provenance 段）。
    #[test]
    fn tc_ac1_1_all_empty_context_files_fall_back_to_placeholder() {
        let (_d, root) = fixture(&[("AGENTS.md", "")]);
        let caps = Capabilities::default();
        let p = assemble(&config(&root, &caps, &[], None));
        let ctx = p
            .segments
            .iter()
            .find(|s| s.kind == SegmentKind::ContextFiles)
            .expect("层 5 段")
            .content
            .clone();
        assert_eq!(ctx, "(no context files)", "无可用项 ⇒ 占位");
        assert!(
            p.notes.iter().any(|n| n.contains("empty content")),
            "必须留注记：{:?}",
            p.notes
        );
    }
}
