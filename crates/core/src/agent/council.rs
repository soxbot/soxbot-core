//! ADR-033 M4 slice 1：council 顾问团——N 个 advisor 并行评审同一决策。
//!
//! 架构（ADR-033 §5「多 advisor = council 的退化形态」+ OQ-6 业主裁定 = advisor 域）：
//! - **工具面**：与 advisor 同构——`advisor` 已配置 ⇒ `council` 工具注入工具段 +
//!   主环拦截执行，**不进 `TOOL_TABLE`**（零配置 ⇒ 工具不存在 ⇒ AC-11 逐字节不变）。
//! - **执行**：`ChatTransport: Send + Sync` ⇒ core 拦截臂内 `std::thread::scope` 起
//!   N 线程并行跑 advisor 单轮（[`super::advisor`] 的 #155 重试/看门狗语义经
//!   `advisor_stream_round` 单源复用）；每成员注入**不同评审视角**（OQ-9：单模型
//!   ×N = 采样分歧，视角集合见 [`PERSPECTIVES`]——同模型同提示 N 次大概率同答案，
//!   视角分化才让 council 有意义）。
//! - **无工具**（advisor 同款 AC-7）：成员不可能再咨询/council/delegate——结构性防环。
//! - **汇总**（OQ-8）：各成员意见按编号拼装（[`assemble_report`]）回主模型，
//!   主模型自行汇总——零新机制。
//! - **护栏**（OQ-10）：成员数 = `AgentLoop.council_members`（runtime 从
//!   `delegate.councilMembers` 注入；`0` = council 关闭不注入；超界钳制到
//!   [`MAX_COUNCIL_MEMBERS`]）；advisor rank 校验照走（同 advisor 挂载点）。

use crate::prompt::ToolDef;

/// `council` 工具名（模型可见；主环拦截键）。
pub const COUNCIL_TOOL_NAME: &str = "council";

/// 单次 council 成员数硬上界（与 `delegate.maxSubagents`/M2 `MAX_FANOUT` 同值口径；
/// 配置超过此值在使用点钳制并告警——护栏语义在 runtime，这里只挡明显滥用）。
pub const MAX_COUNCIL_MEMBERS: usize = 8;

/// 评审视角集合（OQ-9 起步 3 个，写死单一真源；配置扩展位 = 后续批次再议）。
pub const PERSPECTIVES: [&str; 3] = ["correctness", "risk", "simplicity"];

/// 成员评审视角（按序循环取用：n ≤ 3 互异；n > 3 从头循环补足）。
#[must_use]
pub fn perspectives_for(n: usize) -> Vec<&'static str> {
    (0..n)
        .map(|i| PERSPECTIVES[i % PERSPECTIVES.len()])
        .collect()
}

/// 成员 system 提示 = advisor 基础模板 + 视角聚焦段（OQ-9：同模型采样分歧的来源）。
#[must_use]
pub fn member_system_prompt(perspective: &str) -> String {
    format!(
        "{}\n\nReview perspective for this council member: **{perspective}**. \
Focus your advice through this lens; other members cover different perspectives.",
        super::advisor::ADVISOR_SYSTEM_PROMPT
    )
}

/// 单个 council 成员的评审结果（诚实交付：三态 + token 真值；`ok` = 是否拿到意见）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CouncilMemberOutcome {
    /// 成员编号（1 起，稳定序 = 视角序）。
    pub member: usize,
    /// 本成员评审视角（[`PERSPECTIVES`] 循环取用）。
    pub perspective: String,
    /// 意见正文（Reviewed = 意见；Declined = 理由；Unavailable = 错误文本）。
    pub text: String,
    /// advisor 三态（复用 [`super::advisor::AdvisorStatus`] 语义与 journal 字面量）。
    pub status: super::advisor::AdvisorStatus,
    /// 是否成功拿到意见（Reviewed = true；Declined/Unavailable = false）。
    pub ok: bool,
    /// 该成员单轮 token 真值（无真值 = 0，不造数 AC-9）。
    pub tokens_in: u64,
    pub tokens_out: u64,
}

/// `council` 工具定义（advisor `tool_def()` 同构；进 prompt 工具段由 run.rs 注入）。
///
/// `question` **必填**（与 advisor 选填不同：council 是显式召集，问题必须明确——
/// N 份成本放大，不允许「顺便问问」的模糊调用）。
#[must_use]
pub fn tool_def() -> ToolDef {
    ToolDef {
        name: COUNCIL_TOOL_NAME.to_string(),
        description: "\
Convene a council: several advisor instances review the same question in parallel, each through \
a distinct perspective (correctness, risk, simplicity), and you receive all opinions to synthesize. \
Use before high-stakes decisions where a single advisor opinion may not surface disagreements. \
Members see the full conversation, cannot run tools, and their opinions are reference only — \
surface conflicts and decide yourself. This costs N advisor calls; prefer the single `advisor` \
tool for routine questions.".to_string(),
        parameters_schema: serde_json::json!({
            "type": "object",
            "properties": {
                "question": {
                    "type": "string",
                    "description": "The decision or question for the council to review (required; the full context has already been sent with the session)"
                }
            },
            "required": ["question"]
        }),
    }
}

/// `council` 入参解析（fail-closed；`question` 必填非空）。
#[must_use]
pub fn parse_args(args: &serde_json::Value) -> Result<String, String> {
    let question = args
        .get("question")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if question.is_empty() {
        return Err("council: question is required and must be a non-empty string".to_string());
    }
    Ok(question)
}

/// 汇总拼装（OQ-8）：各成员意见按编号稳定序拼装，回主模型自行汇总。
///
/// 脚手架为英文（模型面文本，prompt 约定与工具描述同口径）；成员正文原样透传
/// （advisor 响应语言由成员模板的 language 规则决定）。
#[must_use]
pub fn assemble_report(question: &str, members: &[CouncilMemberOutcome]) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "Council of {} advisor(s) on: \"{question}\"\n",
        members.len()
    ));
    for m in members {
        let state = match m.status {
            super::advisor::AdvisorStatus::Reviewed => "reviewed".to_string(),
            super::advisor::AdvisorStatus::Declined => "declined".to_string(),
            super::advisor::AdvisorStatus::Unavailable => "unavailable".to_string(),
        };
        out.push_str(&format!(
            "\n[member {} | perspective: {} | {state}]\n{}\n",
            m.member, m.perspective, m.text
        ));
    }
    out.push_str(
        "\nSynthesize the council: note agreements, disagreements, and challenged premises; \
you remain the decision-maker.",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::advisor::AdvisorStatus;

    #[test]
    fn tool_def_shape() {
        let d = tool_def();
        assert_eq!(d.name, COUNCIL_TOOL_NAME);
        assert!(d.description.contains("council"));
        assert!(d.description.contains("perspective"), "视角面进描述");
        assert!(
            d.description.contains("costs N advisor calls"),
            "成本提示（风险 2：N 路成本放大显式告知）"
        );
        assert!(
            d.description.contains("reference only"),
            "不盲从指引（advisor 同款）"
        );
        // question 必填（council 与 advisor 的差异点）。
        assert_eq!(d.parameters_schema["required"][0], "question");
    }

    #[test]
    fn parse_args_question_required() {
        let e = parse_args(&serde_json::json!({})).expect_err("缺 question 必拒");
        assert!(e.contains("question is required"), "{e}");
        let e = parse_args(&serde_json::json!({"question": "   "})).expect_err("纯空白必拒");
        assert!(e.contains("question is required"), "{e}");
        let q = parse_args(&serde_json::json!({"question": "选 A 还是 B"})).expect("合法");
        assert_eq!(q, "选 A 还是 B");
    }

    #[test]
    fn perspectives_for_cycles() {
        assert_eq!(perspectives_for(0), Vec::<&str>::new());
        assert_eq!(perspectives_for(1), vec!["correctness"]);
        assert_eq!(
            perspectives_for(3),
            vec!["correctness", "risk", "simplicity"]
        );
        // >3 循环补足（视角互异不保证，但 >3 本就要 MAX 钳制 + 成本自担）。
        assert_eq!(perspectives_for(4)[3], "correctness");
    }

    #[test]
    fn member_system_prompt_carries_lens() {
        let p = member_system_prompt("risk");
        assert!(p.contains(super::super::advisor::ADVISOR_SYSTEM_PROMPT));
        assert!(p.contains("risk"));
        assert!(
            p.contains("DECLINED:"),
            "保留 advisor 三态约定（机械判定依赖）"
        );
    }

    #[test]
    fn assemble_report_stable_order_and_labels() {
        let members = vec![
            CouncilMemberOutcome {
                member: 1,
                perspective: "correctness".into(),
                text: "成员一意见".into(),
                status: AdvisorStatus::Reviewed,
                ok: true,
                tokens_in: 10,
                tokens_out: 5,
            },
            CouncilMemberOutcome {
                member: 2,
                perspective: "risk".into(),
                text: "信息不足".into(),
                status: AdvisorStatus::Declined,
                ok: false,
                tokens_in: 8,
                tokens_out: 2,
            },
        ];
        let r = assemble_report("选型", &members);
        assert!(r.contains("Council of 2 advisor(s)"));
        assert!(r.contains("\"选型\""));
        // 稳定序：member 1 在 member 2 前。
        let i1 = r
            .find("[member 1 | perspective: correctness | reviewed]")
            .expect("m1 标签");
        let i2 = r
            .find("[member 2 | perspective: risk | declined]")
            .expect("m2 标签");
        assert!(i1 < i2, "拼装必须稳定序（M2 等长同序判例）");
        assert!(r.contains("成员一意见"));
        assert!(r.contains("信息不足"));
        assert!(r.contains("Synthesize"));
    }

    /// `Unavailable` 状态标签臂（advisor 网络不可达 ⇒ 三态透传进拼装报告）。
    #[test]
    fn assemble_report_unavailable_label() {
        let members = vec![CouncilMemberOutcome {
            member: 3,
            perspective: "simplicity".into(),
            text: "advisor unreachable".into(),
            status: AdvisorStatus::Unavailable,
            ok: false,
            tokens_in: 0,
            tokens_out: 0,
        }];
        let r = assemble_report("q", &members);
        assert!(
            r.contains("[member 3 | perspective: simplicity | unavailable]"),
            "unavailable 标签：{r}"
        );
    }

    #[test]
    fn assemble_report_single_member() {
        let members = vec![CouncilMemberOutcome {
            member: 1,
            perspective: "correctness".into(),
            text: "ok".into(),
            status: AdvisorStatus::Reviewed,
            ok: true,
            tokens_in: 0,
            tokens_out: 0,
        }];
        let r = assemble_report("q", &members);
        assert!(r.contains("Council of 1 advisor(s)"));
    }
}
