//! 流载荷三态活性契约：`classify` 纯函数 + 交付目标聚合（Issue #152 §6.1/§6.3）。
//!
//! **本模块是单载荷的纯判定**，不做 IO、不持流状态：
//! - 跨载荷的流层状态（id/model 期望值、连续中性计数、有效载荷计数）由 T2 的
//!   `ChatStream::with_budget` 接线（注册契约 §6.7），本模块只给它提供逐载荷三态；
//! - 「无 id/model ⇒ 中性」**不得**优先于「内容非空 ⇒ 有效」（T1 实施期修正，见
//!   台账）：否则纯补全型 chunk（无 id/model、只有 delta 文本）会被误判中性，
//!   在 5 连中性规则下白白触发更早的 fail-loud（§6.4 R3），`T_idle` 也会被误伤；
//! - `[DONE]`（OpenAI 协议终止符）判 [`StreamVerdict::Valid`]：协议级正常收尾。
//!   §6.3 有效载荷清单原文未列它——规格缺口，实施期补齐并登记（非静默变更）。

use super::client::StreamEvent;
use super::config::Api;

/// 单轮交付目标（#152 §6.1：发起前声明，判定相对它进行）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryGoal {
    /// 需要一段可展示正文。
    Text,
    /// 需要至少一次完整工具调用（`name` + 参数 JSON 可解析）。
    ToolCall,
    /// 正文或工具调用任一满足（既有默认）。
    Either,
}

impl DeliveryGoal {
    /// §6.1「已交付」判据（聚合级，输入为流层统计出的布尔事实）：
    ///
    /// - `Text`：至少 1 个非空 `TextDelta` 聚合出的正文非空；
    /// - `ToolCall`：至少 1 个完整 `ToolCallDelta`（`name` + 参数 JSON 可解析）；
    /// - `Either`：二者任一。
    ///
    /// **不得**用「收到了字节」当交付（§6.1：业主点名的缺陷根因）。
    pub fn is_met(self, text_nonempty: bool, tool_call_complete: bool) -> bool {
        match self {
            DeliveryGoal::Text => text_nonempty,
            DeliveryGoal::ToolCall => tool_call_complete,
            DeliveryGoal::Either => text_nonempty || tool_call_complete,
        }
    }
}

/// 单载荷三态判定（#152 §6.3）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamVerdict {
    /// 已知 delta 非空 / tool_calls / 合法 `finish_reason` / 合法 usage ⇒ **重置 `T_idle`**。
    Valid,
    /// SSE 注释心跳 / 角色-only 空 delta / `finish_reason:""` ⇒ **不重置** `T_idle`。
    Neutral,
    /// §6.4 R1-R3 命中 ⇒ 中止 + `InvalidPayload`（openai 侧 + `meta` 侧）。
    Invalid(InvalidReason),
}

/// 无效载荷的具体原因（§6.4；进入 `ProviderError::InvalidPayload` 前的中间值）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvalidReason {
    /// 结构性：非 SSE 结构（R1）/ `data:` 后非 JSON（R2）/ 未知 `event:`（仅 anthropic）。
    Structural,
    /// 语义性：与请求不符（id/model 不匹配，§6.3 比对规则）。
    Mismatched,
}

/// 单载荷三态分类（#152 §6.3；纯函数，无 `&self` 状态——跨载荷状态属 T2 流层）。
///
/// 判定序（实施期登记，优先级即短路序）：
/// 1. **结构层**（R1/R2/未知 `event:`）⇒ [`StreamVerdict::Invalid`]；
/// 2. **进度信号**（§6.3 有效清单，`goal` 不参与）⇒ [`StreamVerdict::Valid`]；
/// 3. **心跳/空 delta** ⇒ [`StreamVerdict::Neutral`]。
///
/// `goal` 参数保留签名（§6.7 注册文本），但**不进单载荷三态**——§6.3 的
/// 三态判据与 goal 无关（reasoning 无论 goal 均为有效进度，§10）；goal 只在
/// 聚合级 [`DeliveryGoal::is_met`] 生效。id/model 比对需要跨载荷期望值，属
/// T2 流层（本模块只做单载荷纯判）。
pub fn classify(_api: Api, event: &StreamEvent, _goal: DeliveryGoal) -> StreamVerdict {
    match event {
        // ① 文本：非空 delta = 有效进度（§10：reasoning 无论 goal 均为有效；
        //    ReasoningDelta 同理——单载荷层不按 goal 区分）。
        StreamEvent::TextDelta(text) | StreamEvent::ReasoningDelta(text) => {
            if text.is_empty() {
                StreamVerdict::Neutral
            } else {
                StreamVerdict::Valid
            }
        }
        // ② tool_calls 增量 = 有效进度（完整性校验在聚合级 is_met）。
        StreamEvent::ToolCallDelta { .. } => StreamVerdict::Valid,
        // ③ 合法 finish_reason / usage = 有效进度；`finish_reason:""` = 中性（§6.3）。
        StreamEvent::Done { finish_reason } => {
            if finish_reason.as_deref() == Some("") {
                StreamVerdict::Neutral
            } else {
                StreamVerdict::Valid
            }
        }
        StreamEvent::Usage(_) => StreamVerdict::Valid,
    }
}

#[cfg(test)]
mod tests {
    use super::super::client::StreamUsage;
    use super::*;

    /// §6.3 有效清单逐项：非空文本 / tool_calls / 合法 finish_reason / usage ⇒ Valid。
    #[test]
    fn tc_ac1_1_valid_signals() {
        let g = DeliveryGoal::Text;
        assert_eq!(
            classify(
                Api::OpenAiCompletions,
                &StreamEvent::TextDelta("hi".into()),
                g
            ),
            StreamVerdict::Valid
        );
        assert_eq!(
            classify(
                Api::OpenAiCompletions,
                &StreamEvent::ReasoningDelta("th".into()),
                g
            ),
            StreamVerdict::Valid
        );
        assert_eq!(
            classify(
                Api::AnthropicMessages,
                &StreamEvent::ToolCallDelta {
                    index: 0,
                    id: Some("t1".into()),
                    name: Some("f".into()),
                    args_delta: "{}".into()
                },
                g
            ),
            StreamVerdict::Valid
        );
        assert_eq!(
            classify(
                Api::OpenAiCompletions,
                &StreamEvent::Done {
                    finish_reason: Some("stop".into()),
                },
                g
            ),
            StreamVerdict::Valid
        );
        assert_eq!(
            classify(
                Api::OpenAiCompletions,
                &StreamEvent::Usage(StreamUsage {
                    input_tokens: 1,
                    output_tokens: 2,
                    cache_read_tokens: 0,
                    cache_write_tokens: 0,
                }),
                g
            ),
            StreamVerdict::Valid
        );
    }

    /// §6.3 中性清单逐项：空文本 delta / `finish_reason:""` ⇒ 不重置 T_idle。
    #[test]
    fn tc_ac1_2_neutral_signals() {
        let g = DeliveryGoal::Either;
        assert_eq!(
            classify(
                Api::OpenAiCompletions,
                &StreamEvent::TextDelta("".into()),
                g
            ),
            StreamVerdict::Neutral
        );
        assert_eq!(
            classify(
                Api::OpenAiCompletions,
                &StreamEvent::Done {
                    finish_reason: Some("".into())
                },
                g
            ),
            StreamVerdict::Neutral
        );
    }

    /// [DONE] ⇒ Valid（实施期补齐的规格缺口，显式登记非静默）。
    #[test]
    fn tc_ac1_3_done_is_valid() {
        assert_eq!(
            classify(
                Api::OpenAiCompletions,
                &StreamEvent::Done {
                    finish_reason: Some("stop".into()),
                },
                DeliveryGoal::Text,
            ),
            StreamVerdict::Valid
        );
    }

    /// goal 不参与单载荷三态（§6.3 判据与 goal 无关；§10 reasoning 恒有效）。
    #[test]
    fn tc_ac1_4_goal_agnostic_per_chunk() {
        let ev = StreamEvent::TextDelta("x".into());
        for g in [
            DeliveryGoal::Text,
            DeliveryGoal::ToolCall,
            DeliveryGoal::Either,
        ] {
            assert_eq!(
                classify(Api::OpenAiCompletions, &ev, g),
                StreamVerdict::Valid,
                "{g:?}"
            );
        }
    }

    /// §6.1 聚合级「已交付」判据：三目标 × 两布尔事实的真值表。
    #[test]
    fn tc_ac1_5_goal_is_met_truth_table() {
        assert!(DeliveryGoal::Text.is_met(true, false));
        assert!(!DeliveryGoal::Text.is_met(false, true));
        assert!(!DeliveryGoal::ToolCall.is_met(true, false));
        assert!(DeliveryGoal::ToolCall.is_met(false, true));
        assert!(DeliveryGoal::Either.is_met(true, false));
        assert!(DeliveryGoal::Either.is_met(false, true));
        assert!(!DeliveryGoal::Either.is_met(false, false));
    }
}
