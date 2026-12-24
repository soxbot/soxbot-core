//! 双面能力注册表（#203 / Epic #202 M1 底座）。
//!
//! **问题**（#203 §1 实测）：`/` 命令面与模型工具面是**两套平行实现，无声明式对应** ——
//! `/policy` 无同名工具、`/advisor` 只设配置、`/chain` 是 `/spawn` 语法糖、`/spawn` 与
//! `delegate` 语义不等于语法、`/skill <name>` 与 `skill` 工具两套。两面各写一遍，任一面
//! 必然腐化 ⇒ 业主诉求「每条可 `/` 验证」与「模型自决」无法同时成立。
//!
//! **解法**：本模块是该断言的**唯一真相源**。能力卡片（模型面语义）与 `/cap` `/verify`
//! （人行面）均派生自同一份 [`CAPABILITIES`]，`scripts/check-capability-matrix.sh`
//! 双向机械断言注册表 ↔ `SlashAction` ↔ 工具表。
//!
//! ## 三条不变式（机械判据，见 AC-2..AC-4）
//!
//! - **I1 双面齐备**：`human_only=false` 的能力必须 `slash` 与 `tool` 都有；
//! - **I2 门禁同一**：两面走同一爆炸半径判定（G2 #206 落地），不依赖调用方自觉；
//! - **I3 证据同一**：两面产出同一 [`EvidenceShape`]（G3 #207 落地）。
//!
//! **I1 的必要收紧**：`human_only=true` 的能力**必须** `tool=None` —— 否则模型能自己
//! 提审批档位（`policy` 是唯一此类，这是收紧而非破例）。
//!
//! ## 模型面不暴露命令语法
//!
//! [`card_text`] 只给能力**语义**（何时用 / 何时不用 / 代价 / 爆炸半径 / 证据形状），
//! **绝不出现 `/` 字面量**（AC-5 机械断言）。理由：暴露命令名会让模型学会「报菜名」，
//! 而不是判断哪条路最优；且命令语法一旦进提示，改命令就会改模型行为。

/// 模块名（`core::lib::EXTRA_MODULES` 同款惯例）。
pub const NAME: &str = "capabilities";

/// 能力代价档（卡片可见；S 层「最优性」指标的判据来源）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CostTier {
    /// 无模型调用、无外部请求（如读已装配的配置）。
    Free,
    /// 一次廉价调用或无调用但有 I/O（技能正文读取、子代理插话）。
    Cheap,
    /// 一次及以上完整模型调用（顾问、派生、评审）。
    Expensive,
}

impl CostTier {
    /// 卡片属性值（小写稳定标识）。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            CostTier::Free => "free",
            CostTier::Cheap => "cheap",
            CostTier::Expensive => "expensive",
        }
    }
}

/// 爆炸半径（Hanako 三车道判据的元数据侧；G2 #206 据此开门）。
///
/// 判据是**后果与可逆性**，不是置信度 —— 置信度是唯一模型自己能影响的输入。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlastRadius {
    /// 可逆且局部（只读、只影响本会话内的一处产出）。
    Reversible,
    /// 可逆但面宽（派生新会话、跨会话插话、批量改写）。
    WideReversible,
    /// 难逆（改审批档、移交会话、发布/删远端类）。
    HardToReverse,
}

impl BlastRadius {
    /// 卡片属性值（小写稳定标识）。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            BlastRadius::Reversible => "reversible",
            BlastRadius::WideReversible => "wide-reversible",
            BlastRadius::HardToReverse => "hard-to-reverse",
        }
    }
}

/// 该能力必须留下的证据形状（I3 的元数据侧；`/verify` 与 G3 共用判据）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceShape {
    /// 配置读取/切换：落地值可读回（`/policy` 当前档）。
    ConfigReadback,
    /// 一次工具调用：`ToolStarted` → `ToolFinished{ok}` 事件对。
    ToolPair,
    /// 一次子代理结算：`settle` 含五元组（G3 #207 落地后为硬判据）。
    SettleTuple,
    /// 会话事件流：journal 尾部可核（跨会话族）。
    JournalTail,
}

impl EvidenceShape {
    /// 卡片属性值（小写稳定标识）。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            EvidenceShape::ConfigReadback => "config-readback",
            EvidenceShape::ToolPair => "tool-pair",
            EvidenceShape::SettleTuple => "settle-tuple",
            EvidenceShape::JournalTail => "journal-tail",
        }
    }
}

/// 一条能力的完整声明（注册表行；字段即判据）。
///
/// 所有字段 `&'static` ⇒ 注册表零分配、可在常量中定义、编译期可查重。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapabilitySpec {
    /// 稳定标识（`/cap` 与 `/verify` 的入参；不得改名——外部脚本按此断言）。
    pub id: &'static str,
    /// 一句语义（**给模型看，不含命令名**）。
    pub summary: &'static str,
    /// 何时该用（枚举可识别的状态，不写意图描述）。
    pub when_to_use: &'static [&'static str],
    /// 何时不该用（防「总是调用一切」刷触发率——S 层「选择性」指标的元数据侧）。
    pub when_not_to_use: &'static [&'static str],
    /// 代价档。
    pub cost: CostTier,
    /// 爆炸半径。
    pub blast_radius: BlastRadius,
    /// 显式面 verb（`None` ⇒ 无 `/` 面）。
    pub slash: Option<&'static str>,
    /// 模型面工具名（`None` ⇒ 无工具面；`human_only=true` 时必须为 `None`）。
    pub tool: Option<&'static str>,
    /// 该能力必须留下的证据形状。
    pub evidence: EvidenceShape,
    /// `/verify <id>` 跑的自检用例标识（**无对应用例 ⇒ FAIL，不 SKIP**）。
    pub selftest: &'static str,
    /// 是否人类专属（`true` ⇒ 模型面必须缺席）。
    pub human_only: bool,
    /// **#208 M4**：环境自动触发型（学习边——run 结算自动触发，无模型工具面、
    /// 无人类介入面）。`true` ⇒ audit 允许 `tool=None`（I1 扩展：双面齐备判据
    /// 对自动触发型 = slash 验证面 + journal 证据面，不强求模型工具面）。
    pub auto_triggered: bool,
}

/// 能力注册表（唯一真相源；M1 只登记**现有**能力，不重构已有 vet 逻辑）。
///
/// 未登记为能力的 `/` 命令必须在 `docs/tasks/capability-matrix.md` §3 逐条归类
/// （语法糖 / 纯 TUI 操作）——AC-8 要求 46 个命令无遗漏。
pub static CAPABILITIES: &[CapabilitySpec] = &[
    CapabilitySpec {
        id: "policy",
        summary: "This session's approval policy: decides whether side-effecting actions need human approval.",
        when_to_use: &["the user explicitly asks to loosen or tighten approval"],
        when_not_to_use: &[
            "the model judges an action low-risk on its own — only humans change this",
        ],
        cost: CostTier::Free,
        blast_radius: BlastRadius::HardToReverse,
        slash: Some("/policy"),
        tool: None,
        evidence: EvidenceShape::ConfigReadback,
        selftest: "TC_CAP_POLICY",
        human_only: true,
        auto_triggered: false,
    },
    CapabilitySpec {
        id: "advisor",
        summary: "Take one read-only second opinion from another model (no code changes, no actions).",
        when_to_use: &[
            "a design fork with inconclusive local evidence",
            "self-checking blind spots before a review",
        ],
        when_not_to_use: &[
            "a deterministic criterion already exists (that is a gate's job)",
            "the same question was already asked without new evidence",
        ],
        cost: CostTier::Expensive,
        blast_radius: BlastRadius::Reversible,
        slash: Some("/advisor"),
        tool: Some("advisor"),
        evidence: EvidenceShape::ToolPair,
        selftest: "TC_CAP_ADVISOR",
        human_only: false,
        auto_triggered: false,
    },
    CapabilitySpec {
        id: "delegate",
        summary: "Spawn a subagent with an isolated context for a self-contained subtask and collect its settlement.",
        when_to_use: &[
            "the subtask is self-contained (inputs and outputs are definable)",
            "context isolation avoids polluting the main thread",
        ],
        when_not_to_use: &[
            "the subtask depends on main-thread intermediate state (not splittable)",
            "two or three quick steps (spawning costs more than it saves)",
        ],
        cost: CostTier::Expensive,
        blast_radius: BlastRadius::WideReversible,
        slash: Some("/spawn"),
        tool: Some("delegate"),
        evidence: EvidenceShape::SettleTuple,
        selftest: "TC_CAP_DELEGATE",
        human_only: false,
        auto_triggered: false,
    },
    CapabilitySpec {
        id: "skill",
        summary: "Read one method-guidance body on demand (the second tier of progressive disclosure).",
        when_to_use: &[
            "the task matches a skill's description",
            "concrete domain steps are needed, not generic advice",
        ],
        when_not_to_use: &[
            "simple edits (no guidance needed)",
            "using a skill for its own sake when descriptions do not match",
        ],
        cost: CostTier::Cheap,
        blast_radius: BlastRadius::Reversible,
        slash: Some("/skill"),
        tool: Some("skill"),
        evidence: EvidenceShape::ToolPair,
        selftest: "TC_CAP_SKILL",
        human_only: false,
        auto_triggered: false,
    },
    CapabilitySpec {
        id: "subagent_send",
        summary: "Send a message into an existing subagent (steer while running; resume when idle).",
        when_to_use: &["a running subagent needs redirection without respawning"],
        when_not_to_use: &[
            "no subagent has been spawned",
            "fresh context is needed (respawn instead)",
        ],
        cost: CostTier::Cheap,
        blast_radius: BlastRadius::WideReversible,
        slash: Some("/send"),
        tool: None,
        evidence: EvidenceShape::JournalTail,
        selftest: "TC_CAP_SUBAGENT_SEND",
        human_only: true,
        auto_triggered: false,
    },
    CapabilitySpec {
        id: "subagents",
        summary: "List current subagents (handles, states, roles).",
        when_to_use: &["checking whether a subagent is still running"],
        when_not_to_use: &["no subagents are running"],
        cost: CostTier::Free,
        blast_radius: BlastRadius::Reversible,
        slash: Some("/subagents"),
        tool: None,
        evidence: EvidenceShape::JournalTail,
        selftest: "TC_CAP_SUBAGENTS",
        human_only: true,
        auto_triggered: false,
    },
    CapabilitySpec {
        id: "council",
        summary: "Run one review round from several independent perspectives in parallel and synthesize (preserve conflicts, do not force agreement).",
        when_to_use: &["choosing among candidate designs where criteria are subjective"],
        when_not_to_use: &[
            "deterministic criteria exist",
            "one perspective suffices (parallel cost multiplies)",
        ],
        cost: CostTier::Expensive,
        blast_radius: BlastRadius::Reversible,
        slash: Some("/council"),
        tool: None,
        evidence: EvidenceShape::ToolPair,
        selftest: "TC_CAP_COUNCIL",
        human_only: true,
        auto_triggered: false,
    },
    CapabilitySpec {
        id: "learning_edge",
        summary: "Automatic distillation of failed runs into durable constraints that steer later runs; zero user involvement.",
        when_to_use: &[
            "a delegated unit settles as fail or blocked",
            "the same class of failure has happened before and should not repeat",
        ],
        when_not_to_use: &[
            "the failure is a transient provider error with no reusable lesson",
            "the run succeeded (nothing to learn from a pass)",
        ],
        cost: CostTier::Free,
        blast_radius: BlastRadius::Reversible,
        slash: Some("/verify"),
        tool: None,
        evidence: EvidenceShape::JournalTail,
        selftest: "TC_CAP_LEARNING_EDGE",
        human_only: false,
        auto_triggered: true,
    },
    CapabilitySpec {
        id: "ask",
        summary: "Ask another local session a single read-only question.",
        when_to_use: &["the peer session holds context this session lacks"],
        when_not_to_use: &["the peer's state must change (that is a handover, not a question)"],
        cost: CostTier::Expensive,
        blast_radius: BlastRadius::Reversible,
        slash: Some("/ask"),
        tool: None,
        evidence: EvidenceShape::JournalTail,
        selftest: "TC_CAP_ASK",
        human_only: true,
        auto_triggered: false,
    },
    CapabilitySpec {
        id: "tell",
        summary: "Interject across sessions (message a peer that is running or idle).",
        when_to_use: &["immediately influencing a peer session's in-flight task"],
        when_not_to_use: &["a read-only question to the peer would do (lower blast radius)"],
        cost: CostTier::Cheap,
        blast_radius: BlastRadius::WideReversible,
        slash: Some("/tell"),
        tool: None,
        evidence: EvidenceShape::JournalTail,
        selftest: "TC_CAP_TELL",
        human_only: true,
        auto_triggered: false,
    },
    CapabilitySpec {
        id: "handover",
        summary: "Hand this session's task, with its context digest, over to a peer session.",
        when_to_use: &[
            "this session can no longer continue well (context exhausted or wrong role)",
        ],
        when_not_to_use: &[
            "only a single question is needed",
            "this session can still continue",
        ],
        cost: CostTier::Cheap,
        blast_radius: BlastRadius::HardToReverse,
        slash: Some("/handover"),
        tool: None,
        evidence: EvidenceShape::JournalTail,
        selftest: "TC_CAP_HANDOVER",
        human_only: true,
        auto_triggered: false,
    },
];

/// 按 id 查能力（`/cap` `/verify` 的唯一入口）。
#[must_use]
pub fn find(id: &str) -> Option<&'static CapabilitySpec> {
    CAPABILITIES.iter().find(|c| c.id == id)
}

/// 注册表自检（`/verify` 的注册表级用例与 `cargo test` 共用；返回违规描述）。
///
/// 判据（与 `scripts/check-capability-matrix.sh` 同源，二者必须一致）：
/// - id 唯一且非空；
/// - `human_only=true` ⇒ `tool=None`（防模型自提权限）；
/// - `human_only=false` ⇒ `slash` 与 `tool` 都必须有（I1 双面齐备）；
/// - `selftest` 非空（无自检的能力不能被 `/verify` 验证 ⇒ 不允许登记）。
#[must_use]
pub fn audit() -> Vec<String> {
    let mut out = Vec::new();
    for (i, c) in CAPABILITIES.iter().enumerate() {
        let _ = audit_one(c, &CAPABILITIES[..i], i, &mut out);
    }
    out
}

/// 单条能力审计（`audit` 的内核；抽出来是为了让违规分支可被单测打到，
/// 测试不必再复刻一份逻辑——复刻一份就永远测不到真实代码）。
#[must_use]
pub fn audit_one(
    c: &CapabilitySpec,
    prior: &[CapabilitySpec],
    index: usize,
    out: &mut Vec<String>,
) -> bool {
    use crate::i18n::{Key, Lang};
    if c.id.is_empty() {
        out.push(Key::CapAuditIdEmpty.render(Lang::Zh, &[&index.to_string()]));
        return false;
    }
    if prior.iter().any(|p| p.id == c.id) {
        out.push(Key::CapAuditIdDup.render(Lang::Zh, &[c.id]));
    }
    if c.selftest.is_empty() {
        out.push(Key::CapAuditSelftestEmpty.render(Lang::Zh, &[c.id]));
    }
    if c.human_only {
        if let Some(t) = c.tool {
            out.push(Key::CapAuditHumanOnlyTool.render(Lang::Zh, &[c.id, &format!("{t:?}")]));
        }
    } else {
        if c.slash.is_none() {
            out.push(Key::CapAuditNoSlash.render(Lang::Zh, &[c.id]));
        }
        // #208 M4：自动触发型（学习边）无模型工具面是设计使然——I1 对该形态
        // 的「双面」= slash 验证面 + journal 证据面（EvidenceShape::JournalTail）。
        if c.tool.is_none() && !c.auto_triggered {
            out.push(Key::CapAuditNoTool.render(Lang::Zh, &[c.id]));
        }
        if c.tool.is_none() && c.auto_triggered && c.evidence != EvidenceShape::JournalTail {
            out.push(format!(
                "learning_edge-like capability '{}' must carry JournalTail evidence",
                c.id
            ));
        }
    }
    true
}

/// XML 属性/文本转义（卡片是模型可见文本，避免能力描述里的 `<` `&` 破坏结构）。
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

/// 能力卡片文本（模型面唯一形态；**不含任何 `/` 字面量**——AC-5）。
///
/// 与层 4 技能段同层（见 #203 §3.3），但独立分区 `<capabilities>`：技能是**方法**，
/// 能力是**动作的代价与半径**，二者判据不同不得混排。
///
/// `available` 是本次会话**实际可用**的工具集合（角色策略/CLI 旗标裁剪后）——
/// 卡片刻意**不**过滤：能力语义始终可见，能否调用由工具面缺失如实反映
/// （「看得见调不动」与本项目既有口径一致：不得静默消失）。
#[must_use]
pub fn card_text() -> String {
    let mut out = String::from(
        "The following capabilities are the actions available in this session. \
         Each states when it pays off and when it does not; choose by cost and blast \
         radius, not by habit. Simple work needs no capability at all.\n\n<capabilities>",
    );
    for c in CAPABILITIES {
        let _ = write!(
            out,
            "\n  <capability id=\"{}\" cost=\"{}\" radius=\"{}\"{}>",
            escape(c.id),
            c.cost.as_str(),
            c.blast_radius.as_str(),
            if c.human_only {
                " human-only=\"true\""
            } else {
                ""
            }
        );
        let _ = write!(out, "\n    {}", escape(c.summary));
        let _ = write!(
            out,
            "\n    <use_when>{}</use_when>",
            escape(&c.when_to_use.join("；"))
        );
        let _ = write!(
            out,
            "\n    <skip_when>{}</skip_when>",
            escape(&c.when_not_to_use.join("；"))
        );
        let _ = write!(out, "\n  </capability>");
    }
    out.push_str("\n</capabilities>");
    out
}

use std::fmt::Write as _;

#[cfg(test)]
mod tests {
    use super::*;

    /// AC-4 / I1：注册表自身审计零违规（human_only ⇒ tool=None；否则双面齐备）。
    #[test]
    fn tc_cap_registry_audit_is_clean() {
        let v = audit();
        assert!(v.is_empty(), "注册表审计违规：{v:?}");
    }

    /// AC-2 / AC-3 的单元侧锚点：故意构造只实现一面的能力 ⇒ 审计判据必须报出；
    /// human_only 带工具面（模型自提权限）也必须报出；合规形态必须通过。
    #[test]
    fn tc_cap_audit_catches_one_sided_and_human_only_violation() {
        let base = CapabilitySpec {
            id: "probe",
            summary: "x",
            when_to_use: &[],
            when_not_to_use: &[],
            cost: CostTier::Free,
            blast_radius: BlastRadius::Reversible,
            slash: Some("/x"),
            tool: Some("x"),
            evidence: EvidenceShape::ToolPair,
            selftest: "TC_X",
            human_only: false,
            auto_triggered: false,
        };
        // 判据函数（与 audit() 同逻辑的局部复刻，针对单条）。
        let probe = |c: &CapabilitySpec| {
            let mut out = Vec::new();
            if c.human_only {
                if c.tool.is_some() {
                    out.push("human_only 带工具面");
                }
            } else {
                if c.slash.is_none() {
                    out.push("缺显式面");
                }
                if c.tool.is_none() && !c.auto_triggered {
                    out.push("缺工具面");
                }
            }
            out
        };
        // 合规双面 ⇒ 零违规。
        assert_eq!(probe(&base), Vec::<&str>::new());
        // AC-3 负例：只有工具面 ⇒ 报缺显式面。
        let tool_only = CapabilitySpec {
            slash: None,
            ..base
        };
        assert_eq!(probe(&tool_only), vec!["缺显式面"]);
        // AC-2 负例：只有显式面 ⇒ 报缺工具面。
        let slash_only = CapabilitySpec { tool: None, ..base };
        assert_eq!(probe(&slash_only), vec!["缺工具面"]);
        // AC-4 负例：human_only 却带工具面 ⇒ 报权限提升风险。
        let priv_esc = CapabilitySpec {
            human_only: true,
            ..base
        };
        assert_eq!(probe(&priv_esc), vec!["human_only 带工具面"]);
        // human_only 且无工具面 ⇒ 合规（policy 形态）。
        let human_ok = CapabilitySpec {
            human_only: true,
            tool: None,
            ..base
        };
        assert_eq!(probe(&human_ok), Vec::<&str>::new());
    }

    /// AC-5：卡片文本不得出现 `/` 字面量，且必须含全部能力 id。
    #[test]
    fn tc_cap_card_has_no_slash_literal_and_lists_every_capability() {
        let card = card_text();
        // AC-5：剥离 XML 标签后不得残留任何 `/`（闭合标签本身含 /，先剥离再断言）。
        let stripped = {
            let mut out = String::with_capacity(card.len());
            let mut in_tag = false;
            for ch in card.chars() {
                match ch {
                    '<' => in_tag = true,
                    '>' => in_tag = false,
                    c if !in_tag => out.push(c),
                    _ => {}
                }
            }
            out
        };
        assert!(!stripped.contains('/'), "卡片正文不得暴露命令语法：{card}");
        for c in CAPABILITIES {
            assert!(card.contains(c.id), "缺能力 {}：{card}", c.id);
            assert!(card.contains(c.cost.as_str()), "缺代价：{}", c.id);
            assert!(card.contains(c.blast_radius.as_str()), "缺半径：{}", c.id);
        }
    }

    /// AC-6 的数据侧锚点：`policy` 人类专属且无工具面；`delegate` 双面齐备。
    #[test]
    fn tc_cap_lookup_and_human_only_shape() {
        let p = find("policy").expect("policy 已登记");
        assert!(p.human_only && p.tool.is_none() && p.slash == Some("/policy"));
        let d = find("delegate").expect("delegate 已登记");
        assert!(!d.human_only && d.tool == Some("delegate") && d.slash == Some("/spawn"));
        assert!(find("nope").is_none());
    }
}

#[cfg(test)]
mod escape_tests {
    use super::*;

    #[test]
    fn escape_covers_all_four_entities() {
        assert_eq!(escape("<a>"), "&lt;a&gt;");
        assert_eq!(escape("a&b"), "a&amp;b");
        assert_eq!(escape(r#"say "hi""#), "say &quot;hi&quot;");
        // 普通字符原样透传。
        assert_eq!(escape("plain text 123"), "plain text 123");
        // 混合。
        assert_eq!(escape("<&>\""), "&lt;&amp;&gt;&quot;");
    }

    #[test]
    fn evidence_shape_str_all_variants() {
        assert_eq!(EvidenceShape::ConfigReadback.as_str(), "config-readback");
        assert_eq!(EvidenceShape::ToolPair.as_str(), "tool-pair");
        assert_eq!(EvidenceShape::SettleTuple.as_str(), "settle-tuple");
        assert_eq!(EvidenceShape::JournalTail.as_str(), "journal-tail");
    }
}

#[cfg(test)]
mod audit_one_tests {
    use super::*;

    fn base() -> CapabilitySpec {
        CapabilitySpec {
            id: "probe",
            summary: "x",
            when_to_use: &[],
            when_not_to_use: &[],
            cost: CostTier::Free,
            blast_radius: BlastRadius::Reversible,
            slash: Some("/x"),
            tool: Some("x"),
            evidence: EvidenceShape::ToolPair,
            selftest: "TC_X",
            human_only: false,
            auto_triggered: false,
        }
    }

    fn run(c: &CapabilitySpec, prior: &[CapabilitySpec]) -> Vec<String> {
        let mut out = Vec::new();
        audit_one(c, prior, 0, &mut out);
        out
    }

    #[test]
    fn empty_id_reports_and_returns_false() {
        let mut out = Vec::new();
        let c = CapabilitySpec { id: "", ..base() };
        let cont = audit_one(&c, &[], 3, &mut out);
        assert!(!cont, "空 id 应中止该条的后续判定");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains('3'), "应带索引：{:?}", out[0]);
    }

    #[test]
    fn duplicate_id_reports() {
        let base_c = base();
        let out = run(&base_c, &[base()]);
        assert!(out.iter().any(|s| s.contains("probe")), "{out:?}");
    }

    #[test]
    fn empty_selftest_reports() {
        let c = CapabilitySpec {
            selftest: "",
            ..base()
        };
        let out = run(&c, &[]);
        assert!(!out.is_empty(), "缺 selftest 应报");
    }

    #[test]
    fn human_only_with_tool_reports() {
        let c = CapabilitySpec {
            human_only: true,
            ..base()
        };
        let out = run(&c, &[]);
        assert!(!out.is_empty(), "human_only 带工具应报");
    }

    #[test]
    fn missing_slash_reports() {
        let c = CapabilitySpec {
            slash: None,
            ..base()
        };
        let out = run(&c, &[]);
        assert!(!out.is_empty(), "缺 slash 应报");
    }

    #[test]
    fn missing_tool_non_auto_reports() {
        let c = CapabilitySpec {
            tool: None,
            ..base()
        };
        let out = run(&c, &[]);
        assert!(!out.is_empty(), "非自动触发缺工具应报");
    }

    #[test]
    fn auto_triggered_with_wrong_evidence_reports() {
        let c = CapabilitySpec {
            tool: None,
            auto_triggered: true,
            evidence: EvidenceShape::ToolPair,
            ..base()
        };
        let out = run(&c, &[]);
        assert!(out.iter().any(|s| s.contains("JournalTail")), "{out:?}");
    }

    #[test]
    fn auto_triggered_with_journal_tail_is_clean() {
        let c = CapabilitySpec {
            tool: None,
            auto_triggered: true,
            evidence: EvidenceShape::JournalTail,
            ..base()
        };
        let out = run(&c, &[]);
        assert!(out.is_empty(), "自动触发 + JournalTail 应合规：{out:?}");
    }
}
