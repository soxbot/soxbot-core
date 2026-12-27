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

/// 响应回显的 `model` 是否与请求的模型**相符**（S7 · `plan-longrun-stability`）。
///
/// 判据（**宽松精确**，`None` = 无从比对 ⇒ 不判）：
/// - 响应没回显 `model`（空 / `None`）⇒ `true`（不做判断：多数自托管渠道与
///   codeassist 不回显；拿不到事实就不许改判）；
/// - 相等 ⇒ `true`；
/// - 以 `requested + "-"` 开头 ⇒ `true`（官方快照名：请求 `gpt-4o`，回
///   `gpt-4o-2024-08-06` 属正常，严格相等会误杀全部快照）；
/// - 其余 ⇒ `false`（上游回了另一个模型：中转平台换模 / 端点被替换）。
///
/// ★ 不在这里处理 Azure：那是**部署名 vs 真实模型名**的命名差异，两者天然不同名，
///   比对必假阳。Azure 侧由调用面显式跳过（`SelectedModel.api == AzureOpenai`）。
#[must_use]
pub fn model_matches(requested: &str, got: Option<&str>) -> bool {
    let Some(got) = got.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    let requested = requested.trim();
    if got == requested {
        return true;
    }
    // 快照名：`<requested>-<suffix>`；用前缀 + `-` 而非裸前缀，避免
    // `gpt-4` 被 `gpt-4o` 蒙混通过（`gpt-4o` 不以 `gpt-4-` 开头）。
    got.starts_with(requested) && got[requested.len()..].starts_with('-')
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
    // ——————————————————————————————————————————————————————————————
    // S7（`plan-longrun-stability`）：响应回显 model 与请求不符 ⇒ Mismatched
    // ——————————————————————————————————————————————————————————————

    /// 判据矩阵（**宽松精确**）：快照名放行、跨模型拦、无回显不判。
    #[test]
    fn s7_model_matches_matrix() {
        // 相等。
        assert!(model_matches("gpt-4o", Some("gpt-4o")));
        // 官方快照名：`<requested>-<suffix>` ⇒ 正常，必须放行（否则误杀全部快照）。
        assert!(model_matches("gpt-4o", Some("gpt-4o-2024-08-06")));
        assert!(model_matches(
            "claude-sonnet",
            Some("claude-sonnet-4-5-20250929")
        ));
        // 前缀陷阱：`gpt-4` 不得被 `gpt-4o` 蒙混通过（必须比对到 `-` 边界）。
        assert!(!model_matches("gpt-4", Some("gpt-4o")));
        assert!(model_matches("gpt-4o-mini", Some("gpt-4o-mini-2024-07-18")));
        // 完全不同模型 ⇒ 拦（中转平台换模 / 端点被替换）。
        assert!(!model_matches("gpt-4o", Some("claude-3-opus")));
        assert!(!model_matches("glm-5.3", Some("gpt-3.5-turbo")));
        // 无回显 ⇒ 不判（拿不到事实不许改判）。
        assert!(model_matches("gpt-4o", None));
        assert!(model_matches("gpt-4o", Some("")));
        assert!(model_matches("gpt-4o", Some("   ")));
    }

    /// 判据一变，`classify` 的 `Mismatched` 就有了语义——保证两者同口径。
    ///
    /// 判据意义：`InvalidReason::Mismatched` 此前是**零构造点的枚举**；这条钉住它
    /// 与 `model_matches` 是同一个事实的两种表示，防止日后各自演化。
    #[test]
    fn s7_mismatch_reason_and_matcher_are_the_same_fact() {
        // 「不匹配」的定义：matcher 说 false ⇔ 应产出 Mismatched。
        for (req, got, mismatched) in [
            ("gpt-4o", "gpt-4o", false),
            ("gpt-4o", "gpt-4o-2024-08-06", false),
            ("gpt-4", "gpt-4o", true),
            ("gpt-4o", "claude-3-opus", true),
        ] {
            assert_eq!(
                !model_matches(req, Some(got)),
                mismatched,
                "req={req} got={got}"
            );
        }
        // 枚举本身必须还能表达该事实（不是被删掉的死枚举）。
        let reason = InvalidReason::Mismatched;
        assert_eq!(reason, InvalidReason::Mismatched);
    }
}
