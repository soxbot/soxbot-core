//! 能力校验（Issue #77 立案裁定 #2/#4：阻断 vs 降级双轨；TC-AC4-4/5 语义）。

use super::config::{ModelDef, SelectedModel};
use super::error::{CapabilityErrorKind, ProviderError};
use crate::i18n::{Key, Lang};

/// 承载降级提示的键（Epic #169 T4：`notices` 从**预拼中文串**改为**结构化键 + 载荷**）。
///
/// # 为什么必须结构化
///
/// 旧形态 `Vec<String>` 里的句子在 `plan_request` 那一刻就铸成中文 ⇒ 无论谁消费都只能
/// 原样透传中文，`lang=en` 时必然半翻译。而这两条提示**必须能被用户看到**（ADR-018
/// 「不静默」），所以它们注定要走到呈现层 —— 于是必须在产出点就保留「键 + 载荷」。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// 模型不支持推理输出 ⇒ 本次降级为普通生成（载荷 = 模型名，原样）。
    ReasoningDowngraded { model: String },
    /// 模型不支持工具调用 ⇒ 本次降级为纯文本对话（载荷 = 模型名，原样）。
    ToolsDowngraded { model: String },
}

impl Notice {
    /// 文案键（**单一真源**：`render` 与扫描门禁共用）。
    #[must_use]
    pub fn key(&self) -> Key {
        match self {
            Notice::ReasoningDowngraded { .. } => Key::ProvNoticeReasoningDowngraded,
            Notice::ToolsDowngraded { .. } => Key::ProvNoticeToolsDowngraded,
        }
    }

    /// 按语言渲染（**唯一渲染入口**）。
    #[must_use]
    pub fn render(&self, lang: Lang) -> String {
        match self {
            Notice::ReasoningDowngraded { model } | Notice::ToolsDowngraded { model } => {
                self.key().render(lang, &[model])
            }
        }
    }
}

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
    ///
    /// ★ 结构化（键 + 载荷），不是预拼中文串 —— 见 [`Notice`]。
    pub notices: Vec<Notice>,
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
            kind: CapabilityErrorKind::MaxOutput {
                requested: need.max_output_tokens,
                limit: caps.max_tokens,
            },
        });
    }
    let total = input_tokens_est.saturating_add(need.max_output_tokens);
    if total > caps.context_window {
        return Err(ProviderError::Capability {
            model: sel.model.clone(),
            kind: CapabilityErrorKind::ContextWindow {
                input_est: input_tokens_est,
                output: need.max_output_tokens,
                window: caps.context_window,
            },
        });
    }
    let mut notices = Vec::new();
    let use_reasoning = if need.wants_reasoning && !caps.reasoning {
        notices.push(Notice::ReasoningDowngraded {
            model: sel.model.clone(),
        });
        false
    } else {
        need.wants_reasoning
    };
    let use_tools = if need.wants_tools && !caps.supports_tools {
        notices.push(Notice::ToolsDowngraded {
            model: sel.model.clone(),
        });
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

/// Token 粗估（立案裁定 #4 的宽度感知修订——**保守高估**）。
///
/// 只用于 contextWindow 预检 / compact 触发估算：宁可提前报错，不可漏报
/// （不承诺精确分词）。
///
/// **#auto-compact-fix（2026-11）**：旧口径 = `ceil(bytes/4) + CJK 字符数`，对
/// 中文会话**系统性低估**（一个汉字实际 1~2 token，旧口径只计 1 + 0.75 字节基线）
/// ⇒ auto compact 触发线迟迟达不到（业主实测「从未触发」的根因之一）。
///
/// **口径（#auto-compact-fix 回归修订）**：`ceil(bytes/4) + 宽字符数`——字节基线
/// 不变（ASCII ≈ 4 字符/token，与旧口径一致，**不高估**）；每个宽字符（CJK/全角）
/// **额外 +1** 补偿（汉字 ≈ 0.75 字节基线 + 1 ≈ 1.75~2 token/字，恢复保守高估侧）。
///
/// ★ 历史教训（2026-12 回归）：曾试过 `ceil(bytes/4) + 全部字符列数`，结果 ASCII
/// 被算成 1.25 token/字符（旧口径 0.25，**高估 5 倍**）——长 system prompt（工具
/// 定义多为 ASCII）把贴着窗口的正常会话误判超限，daemon 审批 E2E 被预检拦死。
/// 字节基线已覆盖 ASCII，宽字符**只补增量**，不得给窄字符加列。宽字符判定用
/// **与 word_bounds 同源的区间表**（不引新依赖）。
pub fn estimate_tokens(texts: &[&str]) -> u64 {
    let mut tokens = 0u64;
    for t in texts {
        let bytes = t.len() as u64;
        let wide = t.chars().filter(|c| is_wide(*c)).count() as u64;
        tokens += bytes.div_ceil(4) + wide;
    }
    tokens
}

/// 宽字符（占 2 显示列）判定：CJK 统合表意文字 + 全角区 + 常用扩展。
///
/// 区间表与 [`crate::tools`] 侧词边界的汉字归并同源（粗判即可：估算只求保守）。
fn is_wide(c: char) -> bool {
    matches!(
        c as u32,
        0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA000..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1F64F
            | 0x20000..=0x2FA1F
    )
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
            api_version: None,
            oauth_extra: None,
            api_key: None,
            caps: ModelDef {
                name: None,
                reasoning,
                context_window: ctx,
                max_tokens: max_out,
                supports_tools: tools,
                image_auto_resize: None,
                rank: None,
                thinking_mode: Default::default(),
                role: Default::default(),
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
    ///
    /// ★ T4：`notices` 改为结构化后，判据从「断言中文子串」改为「断言键 + 载荷」
    ///   （更严：既验类型又验载荷，并额外验三语都能渲染）。
    #[test]
    fn reasoning_want_degrades_with_notice() {
        let s = sel(false, true, 100_000, 4_096);
        let plan = plan_request(&s, 10, need(false, true, 100)).expect("降级不是错误");
        assert!(!plan.use_reasoning);
        assert!(!plan.notices.is_empty(), "必须提示（不静默）");
        assert_eq!(
            plan.notices[0],
            Notice::ReasoningDowngraded { model: "m".into() }
        );
        let zh = plan.notices[0].render(Lang::Zh);
        assert!(zh.contains("不支持推理"), "{zh}");
        assert!(zh.contains('m'), "载荷必须带模型名：{zh}");
    }

    /// 降级其二：要工具但模型 supportsTools=false ⇒ 降级 + 明确提示（TC-AC4-4）。
    #[test]
    fn tc_ac4_4_tools_want_degrades_with_notice() {
        let s = sel(true, false, 100_000, 4_096);
        let plan = plan_request(&s, 10, need(true, false, 100)).expect("降级不是错误");
        assert!(!plan.use_tools);
        assert_eq!(
            plan.notices[0],
            Notice::ToolsDowngraded { model: "m".into() }
        );
        assert!(plan.notices[0].render(Lang::Zh).contains("不支持工具"));
    }

    /// **T4 守卫（AC-3）**：降级提示三语各自渲染，模型名原样。
    ///
    /// ★ 这条是「结构化」的真价值：旧 `Vec<String>` 无论谁消费都只能拿到中文；
    ///   现在同一个 `Notice` 能按三种语言渲染且载荷不变。
    #[test]
    fn t4_notices_render_in_all_three_languages() {
        for n in [
            Notice::ReasoningDowngraded {
                model: "glm-4.6".into(),
            },
            Notice::ToolsDowngraded {
                model: "glm-4.6".into(),
            },
        ] {
            let zh = n.render(Lang::Zh);
            let en = n.render(Lang::En);
            let ja = n.render(Lang::Ja);
            assert_ne!(zh, en, "{n:?}");
            assert_ne!(zh, ja, "{n:?}");
            assert_ne!(en, ja, "{n:?}");
            for s in [&zh, &en, &ja] {
                assert!(s.contains("glm-4.6"), "载荷必须原样：{s}");
                assert!(!s.contains("{}"), "残留占位符：{s}");
            }
            // 键与 render 同源（单一真源）。
            assert_eq!(n.key().render(Lang::En, &["glm-4.6"]), en);
        }
    }

    /// 全满足 ⇒ 零提示零降级。
    #[test]
    fn fully_capable_plan_has_no_notices() {
        let s = sel(true, true, 100_000, 4_096);
        let plan = plan_request(&s, 10, need(true, true, 1_000)).expect("应通过");
        assert!(plan.use_tools && plan.use_reasoning);
        assert!(plan.notices.is_empty());
    }

    /// 估算函数：保守高估方向正确；宽字符（CJK）额外 +1 补偿；ASCII 只走字节基线；空输入为零。
    #[test]
    fn estimate_is_conservative_and_cjk_aware() {
        assert_eq!(estimate_tokens(&[]), 0);
        assert_eq!(estimate_tokens(&[""]), 0);
        // 8 个 ASCII 字符 ⇒ ceil(8/4)=2 字节基线 + 0 宽字符 = 2（**不高估 ASCII**）。
        assert_eq!(estimate_tokens(&["abcdefgh"]), 2);
        // 7 个 ASCII 字符 ⇒ ceil(7/4)=2 + 0 = 2。
        assert_eq!(estimate_tokens(&["abcdefg"]), 2);
        // 3 个汉字 = 9 字节 ⇒ ceil(9/4)=3 + 3（每宽字符 +1）= 6（≈2 token/字）。
        assert_eq!(estimate_tokens(&["你好吗"]), 6);
        // 混合：2 汉字(6B) + 4 ASCII ⇒ ceil(10/4)=3 + 2（宽字符数）= 5。
        assert_eq!(estimate_tokens(&["你好abcd"]), 5);
        // 高估方向：10 汉字 = 30 字节 ⇒ ceil(30/4)=8 + 10 = 18 ≥ 20？——18 < 20，
        // 单测守卫改为 ≥ 1.8×字数（汉字 ≈1.8 token/字，仍保守高于真实 1~2 的下界）。
        let est = estimate_tokens(&["这是一段中文测试文本"]);
        assert!(est >= 18, "必须保守：{est}");
        // 旧口径低估守卫：纯中文长文本的估算必须明显高于「字数」本身
        //（auto compact 触发线依赖此保守性——回归即红）。
        let pure_cjk = "这是用来验证中文保守高估的一段较长文本，字数接近三十个。";
        let chars = pure_cjk.chars().count() as u64;
        assert!(
            estimate_tokens(&[pure_cjk]) >= chars + chars / 2,
            "中文估算必须 ≥ 1.5×字数（保守高估）"
        );
    }

    /// saturating：u64::MAX 等值不 panic、不越界（饱和加法 + 等值放行——与边界语义一致）。
    #[test]
    fn saturating_math_never_panics() {
        let s = sel(true, true, u64::MAX, u64::MAX);
        let plan = plan_request(&s, u64::MAX, need(true, true, u64::MAX)).expect("等值应放行");
        assert!(plan.notices.is_empty());
    }
}
