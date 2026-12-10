//! #151 advisor 顾问工具 —— 双模型协作第一轴。
//!
//! 主模型在关键决策点显式调用 `advisor` 工具，咨询一个更强模型。执行在 agent
//! 主循环**拦截**（D1①：不进 `registry::execute`——与 Claude「server tool 在工具
//! 循环外执行」同构，`ToolContext` 零改动）；顾问请求 = **全量会话**（AC-2）+
//! 顾问提示模板（D2①）作 system + **无工具**（AC-7 递归防护：`use_tools=false`
//! ⇒ 顾问不可能再咨询顾问）。
//!
//! 三态诚实面（AC-3）：Reviewed（意见）/ Declined（拒绝+理由）/ Unavailable
//! （provider 错误码）——**三种都回主模型继续，不炸会话**（AC-6）。

use crate::prompt::ToolDef;

/// 工具名（模型可见；也是 agent 主循环的拦截判定键）。
pub const ADVISOR_TOOL_NAME: &str = "advisor";

/// 顾问提示模板（D2①：常量；含「可拒绝并给理由」「给意见但不当执行者」）。
///
/// 模板约定响应格式 ⇒ 三态可机械判定（[`detect_outcome`]）：拒绝 ⇒ 文本以
/// `DECLINED:` 起头，后接理由；否则视为已给意见（Reviewed）。
pub const ADVISOR_SYSTEM_PROMPT: &str = "\
You are an advisor, consulted explicitly by another model at a key decision point. \
Your job is to give guidance, not to act — you never change world state yourself. \
\
You may decline to advise on this request; when declining you **must** start with `DECLINED:` \
followed by a brief reason (for example \"insufficient information to judge\" or \"outside my competence\"). \
When not declining, give your analysis and recommendation directly. \
\
When advising: surface conflicts when the evidence conflicts instead of deferring to either side; \
distinguish \"confident\" from \"speculative\"; and if the main model's premise is wrong, say the \
premise is wrong instead of reasoning along a faulty premise. \
\
Reply in the language the user writes in.";

/// 顾问调用三态（AC-3 诚实面）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdvisorStatus {
    /// 已给意见。
    Reviewed,
    /// 拒绝（带理由）。
    Declined,
    /// provider 错误（不可用）。
    Unavailable,
}

impl AdvisorStatus {
    /// journal `advising.finished` 的 status 字段值（小写字面量；回放/导出口径）。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Reviewed => "reviewed",
            Self::Declined => "declined",
            Self::Unavailable => "unavailable",
        }
    }
}

/// `advisor` 工具定义（**不进 `TOOL_TABLE`** ⇒ `registry::execute` 天然不含它——D1①）。
///
/// `description` 承载 AC-10：建议时机 + 不盲从指引；无强制规则、无调用上限文案
/// （D4：模型自主触发，非规则触发）。`parameters_schema` 无必填——顾问输入 = 全量
/// 会话（问题已在上下文里），`question` 选填仅作模型自述聚焦用。
#[must_use]
pub fn tool_def() -> ToolDef {
    ToolDef {
        name: ADVISOR_TOOL_NAME.to_string(),
        description: "\
Consult a stronger advisor model at a key decision point (two-model collaboration). Use it \
whenever a task involves weighing or choosing between approaches, comparing design options, \
resolving an architectural or trade-off question, or validating a plan before you commit to \
implementation — prefer consulting over deciding silently in these situations. Also consult \
when repeatedly stuck on the same error (fresh angle) and before declaring done (reviewing \
risk and gaps). \
The advisor sees the full conversation; its opinion is **reference only** — surface conflicts when \
the evidence conflicts, and do not defer blindly; you remain the executor and decision-maker."
            .to_string(),
        parameters_schema: serde_json::json!({
            "type": "object",
            "properties": {
                "question": {
                    "type": "string",
                    "description": "Question to focus the advisor on (optional; the full context has already been sent with the session)"
                }
            },
            "required": []
        }),
    }
}

/// 三态检测（D2①：模板约定响应格式 ⇒ 机械判定）。
///
/// - 文本以 `DECLINED:` 起头 ⇒ [`AdvisorStatus::Declined`]，理由 = 去前缀后的文本。
/// - 否则 ⇒ [`AdvisorStatus::Reviewed`]，意见 = 全文。
///
/// `Unavailable` 不由此函数判定（由 `transport.stream` 的 `Err` 触发，见 `execute_advisor`）。
#[must_use]
pub fn detect_outcome(text: &str) -> (AdvisorStatus, String) {
    let trimmed = text.trim_start();
    if let Some(rest) = trimmed.strip_prefix("DECLINED:") {
        (AdvisorStatus::Declined, rest.trim().to_string())
    } else {
        (AdvisorStatus::Reviewed, text.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-AC10-1：工具描述含**建议时机**与**不盲从**指引；无规则/上限文案（D4 模型自主）。
    #[test]
    fn tc_ac10_1_description_carries_timing_and_no_blind_follow() {
        let d = tool_def();
        assert_eq!(d.name, ADVISOR_TOOL_NAME);
        // #173：工具描述属 prompt 面 ⇒ 英文（判定锚点同步为英文）。
        assert!(
            d.description
                .contains("weighing or choosing between approaches"),
            "描述须含权衡触发语义（#209 L2 第4跑：组C 0/4 未触发——'Suggested moments' 弱引导不足）：{}",
            d.description
        );
        assert!(
            d.description.contains("do not defer blindly"),
            "描述须含不盲从指引：{}",
            d.description
        );
        assert!(
            !d.description.contains("cap") && !d.description.contains("at most"),
            "D4：不得有调用上限/规则文案（模型自主触发）：{}",
            d.description
        );
        // 无必填参数（顾问输入 = 全量会话）。
        let required = d
            .parameters_schema
            .get("required")
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        assert_eq!(required, 0, "advisor 无必填参数");
    }

    /// 三态检测（D2① 模板约定 ⇒ 机械判定）。
    #[test]
    fn detect_outcome_three_states() {
        // Reviewed：普通文本 ⇒ 全文作意见。
        let (s, body) = detect_outcome("这是建议。");
        assert_eq!(s, AdvisorStatus::Reviewed);
        assert_eq!(body, "这是建议。");

        // Declined：`DECLINED:` 起头 ⇒ 理由 = 去前缀。
        let (s, body) = detect_outcome("DECLINED: 信息不足");
        assert_eq!(s, AdvisorStatus::Declined);
        assert_eq!(body, "信息不足");

        // Declined：前导空白仍识别。
        let (s, _) = detect_outcome("  DECLINED: 超出能力");
        assert_eq!(s, AdvisorStatus::Declined);

        // as_str 字面量（journal/导出口径）。
        assert_eq!(AdvisorStatus::Reviewed.as_str(), "reviewed");
        assert_eq!(AdvisorStatus::Declined.as_str(), "declined");
        assert_eq!(AdvisorStatus::Unavailable.as_str(), "unavailable");
    }
}
