//! 能力校验（Issue #77 立案裁定 #2/#4：阻断 vs 降级双轨；TC-AC4-4/5 语义）。

use super::config::{ModelDef, SelectedModel};
use super::error::ProviderError;

/// 请求侧需求（校验输入）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestNeed {
    /// 是否需要工具调用（T12 按装配的 ToolDef 判定）。
    pub wants_tools: bool,
    /// 是否希望推理输出。
    pub wants_reasoning: bool,
    /// 请求的最大输出 token。
    pub max_output_tokens: u64,
}

/// 校验/降级后的请求计划。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// 实际启用推理（模型不支持 ⇒ false + 提示）。
    pub use_reasoning: bool,
    /// 实际启用工具（模型不支持 ⇒ false + 提示）。
    pub use_tools: bool,
    /// 降级提示（明确、可操作；**不静默**）。
    pub notices: Vec<String>,
}

/// 阻断校验 + 降级规划（TC-AC4-4/5）。
///
/// 阻断：`max_output_tokens > maxTokens`、`估算输入 + max_output_tokens > contextWindow`。
/// 降级：`wants_reasoning` 遇 `reasoning=false`；`wants_tools` 遇 `supportsTools=false`。
pub fn plan_request(
    sel: &SelectedModel,
    input_tokens_est: u64,
    need: RequestNeed,
) -> Result<Plan, ProviderError> {
    let caps: &ModelDef = &sel.caps;
    if need.max_output_tokens > caps.max_tokens {
        return Err(ProviderError::Capability {
            model: sel.model.clone(),
            detail: format!(
                "请求输出 {} token 超过模型上限 {}——请调小输出或换模型",
                need.max_output_tokens, caps.max_tokens
            ),
        });
    }
    let total = input_tokens_est.saturating_add(need.max_output_tokens);
    if total > caps.context_window {
        return Err(ProviderError::Capability {
            model: sel.model.clone(),
            detail: format!(
                "预计上下文 {input_tokens_est}（输入估算）+ {total2}（输出）超过 contextWindow {}——M1a 不做静默截断，请精简输入或换模型（压缩 → M1b）",
                caps.context_window,
                total2 = need.max_output_tokens
            ),
        });
    }
    let mut notices = Vec::new();
    let use_reasoning = if need.wants_reasoning && !caps.reasoning {
        notices.push(format!(
            "模型「{}」不支持推理输出，本次已降级为普通生成",
            sel.model
        ));
        false
    } else {
        need.wants_reasoning
    };
    let use_tools = if need.wants_tools && !caps.supports_tools {
        notices.push(format!(
            "模型「{}」不支持工具调用，本次已降级为纯文本对话（需要工具请换模型）",
            sel.model
        ));
        false
    } else {
        need.wants_tools
    };
    Ok(Plan {
        use_reasoning,
        use_tools,
        notices,
    })
}

/// Token 粗估（立案裁定 #4：`ceil(utf8_bytes/4) + CJK 字符数`——**保守高估**）。
///
/// 只用于 contextWindow 预检：宁可提前报错，不可漏报（不承诺精确分词）。
pub fn estimate_tokens(texts: &[&str]) -> u64 {
    let mut tokens = 0u64;
    for t in texts {
        let bytes = t.len() as u64;
        let cjk = t.chars().filter(|c| is_cjk(*c)).count() as u64;
        tokens += bytes.div_ceil(4) + cjk;
    }
    tokens
}

/// CJK 统合表意文字区间（粗判即可：估算只求保守）。
fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::config::{Api, ModelDef};

    fn sel(reasoning: bool, tools: bool, ctx: u64, max_out: u64) -> SelectedModel {
        SelectedModel {
            provider: "p".into(),
            model: "m".into(),
            api: Api::OpenAiCompletions,
            base_url: "http://127.0.0.1:1".into(),
            api_key: None,
            caps: ModelDef {
                name: None,
                reasoning,
                context_window: ctx,
                max_tokens: max_out,
                supports_tools: tools,
                image_auto_resize: None,
                rank: None,
            },
        }
    }

    fn need(tools: bool, reasoning: bool, out: u64) -> RequestNeed {
        RequestNeed {
            wants_tools: tools,
            wants_reasoning: reasoning,
            max_output_tokens: out,
        }
    }

    /// 阻断其一：maxOutput > maxTokens ⇒ Capability 错误（TC-AC4-5 的输出侧）。
    #[test]
    fn max_tokens_exceeded_is_blocking() {
        let s = sel(true, true, 100_000, 4_096);
        let err = plan_request(&s, 100, need(false, false, 4_097)).expect_err("必须阻断");
        let msg = err.to_string();
        assert!(msg.contains("4,097") || msg.contains("4097"), "{msg}");
        assert!(
            msg.contains("调小") || msg.contains("换模型"),
            "必须给下一步：{msg}"
        );
    }

    /// 阻断其二：输入估算 + 输出 > contextWindow ⇒ Capability 错误，不静默截断（TC-AC4-5）。
    #[test]
    fn tc_ac4_5_context_window_exceeded_is_blocking_not_silent() {
        let s = sel(true, true, 1_000, 1_000); // maxTokens 抬高，隔离 contextWindow 维度
        // 输入估算 900 + 输出 200 = 1100 > 1000。
        let err = plan_request(&s, 900, need(false, false, 200)).expect_err("必须阻断");
        let msg = err.to_string();
        assert!(
            msg.contains("contextWindow") && msg.contains("不做静默截断"),
            "{msg}"
        );
        assert!(msg.contains("M1b"), "必须写明压缩在哪个期次：{msg}");
        // 恰好等于上限 = 通过（边界）。
        let plan = plan_request(&s, 900, need(false, false, 100)).expect("边界应通过");
        assert!(plan.notices.is_empty());
    }

    /// 降级其一：要推理但模型 reasoning=false ⇒ 降级 + 明确提示（TC-AC4-4 同型）。
    #[test]
    fn reasoning_want_degrades_with_notice() {
        let s = sel(false, true, 100_000, 4_096);
        let plan = plan_request(&s, 10, need(false, true, 100)).expect("降级不是错误");
        assert!(!plan.use_reasoning);
        assert!(!plan.notices.is_empty(), "必须提示（不静默）");
        assert!(
            plan.notices[0].contains("不支持推理"),
            "{}",
            plan.notices[0]
        );
    }

    /// 降级其二：要工具但模型 supportsTools=false ⇒ 降级 + 明确提示（TC-AC4-4）。
    #[test]
    fn tc_ac4_4_tools_want_degrades_with_notice() {
        let s = sel(true, false, 100_000, 4_096);
        let plan = plan_request(&s, 10, need(true, false, 100)).expect("降级不是错误");
        assert!(!plan.use_tools);
        assert!(
            plan.notices[0].contains("不支持工具"),
            "{}",
            plan.notices[0]
        );
    }

    /// 全满足 ⇒ 零提示零降级。
    #[test]
    fn fully_capable_plan_has_no_notices() {
        let s = sel(true, true, 100_000, 4_096);
        let plan = plan_request(&s, 10, need(true, true, 1_000)).expect("应通过");
        assert!(plan.use_tools && plan.use_reasoning);
        assert!(plan.notices.is_empty());
    }

    /// 估算函数：保守高估方向正确；CJK 加权生效；空输入为零。
    #[test]
    fn estimate_is_conservative_and_cjk_aware() {
        assert_eq!(estimate_tokens(&[]), 0);
        assert_eq!(estimate_tokens(&[""]), 0);
        // 8 字节 ASCII ⇒ 2 token。
        assert_eq!(estimate_tokens(&["abcdefgh"]), 2);
        // 7 字节 ASCII ⇒ ceil = 2（向上取整）。
        assert_eq!(estimate_tokens(&["abcdefg"]), 2);
        // 3 个汉字 = 9 字节 ⇒ 3（bytes/4 上取整）+ 3（CJK 加权）= 6。
        assert_eq!(estimate_tokens(&["你好吗"]), 6);
        // 混合：2 汉字(6B) + 4 ASCII ⇒ 3（ceil 10/4）+ 2 = 5。
        assert_eq!(estimate_tokens(&["你好abcd"]), 5);
        // 高估方向：估算 ≥ 真实（GLM 分词下汉字通常 1–2 token，我们按 ≥3 计）。
        let est = estimate_tokens(&["这是一段中文测试文本"]);
        assert!(est >= 10, "必须保守：{est}");
    }

    /// saturating：u64::MAX 等值不 panic、不越界（饱和加法 + 等值放行——与边界语义一致）。
    #[test]
    fn saturating_math_never_panics() {
        let s = sel(true, true, u64::MAX, u64::MAX);
        let plan = plan_request(&s, u64::MAX, need(true, true, u64::MAX)).expect("等值应放行");
        assert!(plan.notices.is_empty());
    }
}
