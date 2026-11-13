//! 思考档位（Issue #126）：七档全集 + **两 API 的编码口径**。
//!
//! ## 口径来源（**抄自 pi，不是本仓拟定**）
//!
//! 业主裁定「这种事参考 pi」⇒ 本模块的每个数字与分支都能指到 pi 源码行：
//!
//! | 事实 | pi 出处 |
//! | --- | --- |
//! | 档位全集与顺序 `off/minimal/low/medium/high/xhigh/max` | `pi-ai/dist/models.js:677`（`EXTENDED_THINKING_LEVELS`） |
//! | 模型不支持推理 ⇒ **只剩 `off`** | `pi-ai/dist/models.js:679-680`（`getSupportedThinkingLevels`） |
//! | openai 面 `reasoning_effort` = **原样透传**（含 `xhigh`/`max`） | `pi-ai/dist/api/openai-completions.js:716` |
//! | `off` ⇒ **不发**该字段 | 同上区间的 `else if (!reasoningEffort)` 臂（只有 `thinkingLevelMap.off` 为字符串才发） |
//! | anthropic 预算表 `1024/2048/8192/16384` | `pi-ai/dist/api/simple-options.js:56-61`（`DEFAULT_THINKING_BUDGETS`） |
//! | `xhigh`/`max` 在**预算面** clamp 到 `high` | `simple-options.js:57-59`（`clampReasoning`） |
//! | 预算须给正文留 `MIN_ANSWER_TOKENS=1024` | `simple-options.js:55/63-72` |
//!
//! ## 与本仓的差异（有意登记，非疏漏）
//!
//! 1. **`thinkingLevelMap` 未实现**（本仓 `models.json` 无该字段）⇒ 不做 per-model 档位裁剪；
//!    `xhigh`/`max` **原样透传**（业主裁定：「透传」）。
//! 2. **预算装不下 ⇒ fail-loud**（`Err`），而 pi 是「clamp 到 0 后 `|| 1024` 兜底」。
//!    本仓口径：**不静默越界**——`max_tokens` 连「最小预算 + 正文留白」都装不下就直接失败。
//!
//! ## 返回 `Option` 的语义
//!
//! `None` = **不发任何思考字段**（= 内置档 = `off`）。这不是「假 off」：wire 上确实没有该字段。

use crate::i18n::{Key, Lang};
use crate::provider::error::CapabilityErrorKind;

/// 档位全集（**强度递增**；顺序与 pi `EXTENDED_THINKING_LEVELS` 一致）。
pub const THINKING_LEVELS: [&str; 7] = ["off", "minimal", "low", "medium", "high", "xhigh", "max"];

/// 思考档位（七档）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, PartialOrd, Ord)]
pub enum ThinkingLevel {
    /// 不发任何思考字段（内置档）。
    #[default]
    Off,
    Minimal,
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

/// pi 的 anthropic 预算表（`simple-options.js:56-61`）。
///
/// ★ 只在 `anthropic-messages` 面使用；`xhigh`/`max` **不在表中** ⇒ 按 pi `clampReasoning` 取 `high`。
pub const THINKING_BUDGETS: [(&str, u64); 4] = [
    ("minimal", 1024),
    ("low", 2048),
    ("medium", 8192),
    ("high", 16384),
];

/// 思考预算与正文共享 `max_tokens` 时，**正文至少留的 token 数**（pi `MIN_ANSWER_TOKENS`）。
pub const MIN_ANSWER_TOKENS: u64 = 1024;

/// anthropic 面的思考协议（**模型声明**，本仓不按模型名猜）。
///
/// - `Budget`（默认）：`thinking: {type: "enabled", budget_tokens}`（老模型行为，零变化）。
/// - `Adaptive`：`thinking: {type: "adaptive"}` + `output_config.effort`；
///   只支持 adaptive 的模型上 `enabled` 会直接 400。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThinkingMode {
    #[default]
    Budget,
    Adaptive,
}

impl ThinkingMode {
    /// 解析 models.json 的 `thinkingMode`（值域 = `budget` | `adaptive`；非法 ⇒ `None`）。
    pub fn parse(raw: &str) -> Option<ThinkingMode> {
        match raw {
            "budget" => Some(ThinkingMode::Budget),
            "adaptive" => Some(ThinkingMode::Adaptive),
            _ => None,
        }
    }
}

impl ThinkingLevel {
    /// 解析档位（值域 = [`THINKING_LEVELS`]；非法值 ⇒ 可操作错误）。
    pub fn parse(raw: &str) -> Result<ThinkingLevel, ThinkingLevelError> {
        match raw {
            "off" => Ok(ThinkingLevel::Off),
            "minimal" => Ok(ThinkingLevel::Minimal),
            "low" => Ok(ThinkingLevel::Low),
            "medium" => Ok(ThinkingLevel::Medium),
            "high" => Ok(ThinkingLevel::High),
            "xhigh" => Ok(ThinkingLevel::Xhigh),
            "max" => Ok(ThinkingLevel::Max),
            other => Err(ThinkingLevelError {
                raw: other.to_string(),
            }),
        }
    }

    /// 档位的 wire 名（与 [`THINKING_LEVELS`] 同源）。
    pub fn as_str(self) -> &'static str {
        match self {
            ThinkingLevel::Off => "off",
            ThinkingLevel::Minimal => "minimal",
            ThinkingLevel::Low => "low",
            ThinkingLevel::Medium => "medium",
            ThinkingLevel::High => "high",
            ThinkingLevel::Xhigh => "xhigh",
            ThinkingLevel::Max => "max",
        }
    }

    /// 是否「不发思考字段」的档位。
    pub fn is_off(self) -> bool {
        matches!(self, ThinkingLevel::Off)
    }

    /// B3（#180）：**降一档**（仅推理截断自动降档重试的取档函数）。
    ///
    /// 序 = [`THINKING_LEVELS`] 强度序**逐级降一**：`Max→Xhigh→High→Medium→Low→Minimal→Off`；
    /// `Off` 无下一档 ⇒ `None`（调用方据此终止降档链，维持诚实失败）。
    pub fn downgrade(self) -> Option<ThinkingLevel> {
        Some(match self {
            ThinkingLevel::Max => ThinkingLevel::Xhigh,
            ThinkingLevel::Xhigh => ThinkingLevel::High,
            ThinkingLevel::High => ThinkingLevel::Medium,
            ThinkingLevel::Medium => ThinkingLevel::Low,
            ThinkingLevel::Low => ThinkingLevel::Minimal,
            ThinkingLevel::Minimal => ThinkingLevel::Off,
            ThinkingLevel::Off => return None,
        })
    }

    /// anthropic **adaptive** 面的 `output_config.effort`（模型自决思考长度，我们只给强度）。
    ///
    /// 映射（有意登记，非 pi 口径——pi 无此面）：
    /// `off` ⇒ `None`（不发 `thinking`，也不发 effort）；
    /// `minimal`/`low` ⇒ `low`（effort 无 minimal 档，向下取最近档）；
    /// `medium` ⇒ `medium`；`high` ⇒ `high`；`xhigh` ⇒ `xhigh`；`max` ⇒ `max`。
    pub fn anthropic_effort(self) -> Option<&'static str> {
        match self {
            ThinkingLevel::Off => None,
            ThinkingLevel::Minimal | ThinkingLevel::Low => Some("low"),
            ThinkingLevel::Medium => Some("medium"),
            ThinkingLevel::High => Some("high"),
            ThinkingLevel::Xhigh => Some("xhigh"),
            ThinkingLevel::Max => Some("max"),
        }
    }

    /// 按模型能力裁剪档位（pi `clampThinkingLevel` 的**无 level map** 情形）：
    /// 模型不支持推理 ⇒ **只能 `off`**（pi `models.js:679-680`）。
    ///
    /// 本仓无 `thinkingLevelMap` ⇒ 其余档位**一律原样保留**（含 `xhigh`/`max`，业主裁定「透传」）。
    pub fn clamp_to_model(self, reasoning_capable: bool) -> ThinkingLevel {
        if reasoning_capable {
            self
        } else {
            ThinkingLevel::Off
        }
    }

    /// `openai-completions` 的 `reasoning_effort`：**原样透传**；`off` ⇒ `None`（不发字段）。
    pub fn openai_effort(self) -> Option<&'static str> {
        if self.is_off() {
            None
        } else {
            Some(self.as_str())
        }
    }

    /// `anthropic-messages` 的 `budget_tokens`（预算表 + `clampReasoning`）；`off` ⇒ `None`。
    ///
    /// ⚠️ 本函数**不含**「给正文留白」的护栏——那一步需要 `max_tokens`，见
    /// [`ThinkingLevel::anthropic_budget_for`]。
    pub fn anthropic_budget(self) -> Option<u64> {
        // pi `clampReasoning`：xhigh/max ⇒ high（预算面**不透传**）。
        let key = match self {
            ThinkingLevel::Off => return None,
            ThinkingLevel::Minimal => "minimal",
            ThinkingLevel::Low => "low",
            ThinkingLevel::Medium => "medium",
            ThinkingLevel::High | ThinkingLevel::Xhigh | ThinkingLevel::Max => "high",
        };
        THINKING_BUDGETS
            .iter()
            .find(|(name, _)| *name == key)
            .map(|(_, budget)| *budget)
    }

    /// anthropic 面的**最终**预算：`min(表值, max_tokens - MIN_ANSWER_TOKENS)`。
    ///
    /// - `off` ⇒ `Ok(None)`（不发 `thinking`）。
    /// - **装不下 ⇒ `Err`**（fail-loud，不静默越界）：`max_tokens` 必须 >
    ///   `MIN_ANSWER_TOKENS`，且余量必须 ≥ `MIN_ANSWER_TOKENS`（否则连最小预算 1024 都摆不下）。
    pub fn anthropic_budget_for(
        self,
        max_tokens: u64,
    ) -> Result<Option<u64>, CapabilityErrorKind> {
        let Some(table) = self.anthropic_budget() else {
            return Ok(None);
        };
        let room = max_tokens.saturating_sub(MIN_ANSWER_TOKENS);
        let floor = THINKING_BUDGETS[0].1; // minimal = 1024（api 侧硬下限）
        if room < floor {
            return Err(CapabilityErrorKind::ThinkingBudget {
                max_tokens,
                needed: floor + MIN_ANSWER_TOKENS,
                budget: floor,
                headroom: MIN_ANSWER_TOKENS,
            });
        }
        Ok(Some(table.min(room)))
    }
}

/// 档位解析失败（Epic #169 T4：`Result<_, String>` → 结构化错误体）。
///
/// 载荷 = **原样输入串**（不翻译：那是用户敲进来的东西）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThinkingLevelError {
    /// 原样输入（不翻译）。
    pub raw: String,
}

impl ThinkingLevelError {
    /// 按语言渲染（**唯一多语言渲染入口**）。
    #[must_use]
    pub fn message(&self, lang: Lang) -> String {
        let levels = THINKING_LEVELS.join("|");
        Key::ProvErrThinkingLevelInvalid.render(lang, &[&self.raw, &levels])
    }
}

impl std::fmt::Display for ThinkingLevelError {
    /// zh 面（无参形态；同 `ThemeError` / `InitError` / `ProviderError` 判例）。
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message(Lang::Zh))
    }
}

impl std::error::Error for ThinkingLevelError {}

#[cfg(test)]
mod tests {
    use super::*;

    /// #126：七档**全部**可解析，且 `as_str` 与全集同源（防两处名单漂移）。
    #[test]
    fn t126_all_levels_round_trip() {
        for name in THINKING_LEVELS {
            let lvl = ThinkingLevel::parse(name)
                .unwrap_or_else(|_| panic!("{name} 应可解析"));
            assert_eq!(lvl.as_str(), name, "wire 名必须与全集一致");
        }
        // 顺序 = 强度递增（pi `EXTENDED_THINKING_LEVELS` 同序）。
        let parsed: Vec<ThinkingLevel> = THINKING_LEVELS
            .iter()
            .map(|n| ThinkingLevel::parse(n).expect("可解析"))
            .collect();
        assert!(parsed.windows(2).all(|w| w[0] < w[1]), "档位须严格递增");
    }

    /// #126：非法档位 fail-loud（不静默落 `off`）。
    #[test]
    fn t126_bad_level_is_an_error() {
        let e = ThinkingLevel::parse("HIGH").expect_err("大小写敏感：HIGH 非法");
        let zh = e.message(Lang::Zh);
        assert!(zh.contains("HIGH") && zh.contains("off"), "{zh}");
        assert_eq!(e.raw, "HIGH", "载荷 = 原样输入串");
        assert!(ThinkingLevel::parse("").is_err());
        assert!(ThinkingLevel::parse("ultra").is_err());
    }

    /// #126：`off` = **不发字段**（wire 上确实没有，不是「假 off」）。
    #[test]
    fn t126_off_sends_nothing() {
        assert!(ThinkingLevel::Off.is_off());
        assert_eq!(ThinkingLevel::Off.openai_effort(), None);
        assert_eq!(ThinkingLevel::Off.anthropic_budget(), None);
        assert_eq!(ThinkingLevel::Off.anthropic_budget_for(9000), Ok(None));
        assert!(!ThinkingLevel::High.is_off());
    }

    /// #126：openai 面 `reasoning_effort` **原样透传**（含 `xhigh`/`max`）——pi `openai-completions.js:716`。
    #[test]
    fn t126_openai_effort_is_passthrough() {
        for (name, want) in [
            ("minimal", "minimal"),
            ("low", "low"),
            ("medium", "medium"),
            ("high", "high"),
            ("xhigh", "xhigh"),
            ("max", "max"),
        ] {
            let lvl = ThinkingLevel::parse(name).expect("可解析");
            assert_eq!(lvl.openai_effort(), Some(want), "{name} 应原样透传");
        }
    }

    /// #126：anthropic 预算 = pi 表值；`xhigh`/`max` **clamp 到 high**（预算面不透传）。
    #[test]
    fn t126_anthropic_budget_table_and_clamp() {
        assert_eq!(THINKING_BUDGETS.len(), 4);
        assert_eq!(ThinkingLevel::Minimal.anthropic_budget(), Some(1024));
        assert_eq!(ThinkingLevel::Low.anthropic_budget(), Some(2048));
        assert_eq!(ThinkingLevel::Medium.anthropic_budget(), Some(8192));
        assert_eq!(ThinkingLevel::High.anthropic_budget(), Some(16384));
        assert_eq!(
            ThinkingLevel::Xhigh.anthropic_budget(),
            Some(16384),
            "clamp→high"
        );
        assert_eq!(
            ThinkingLevel::Max.anthropic_budget(),
            Some(16384),
            "clamp→high"
        );
    }

    /// #126：预算护栏——`max_tokens` 够大 ⇒ 表值；不够 ⇒ 压到「留白 1024」；太小 ⇒ fail-loud。
    #[test]
    fn t126_anthropic_budget_respects_answer_room() {
        // 充足：表值原样（high=16384，max_tokens 很大）。
        assert_eq!(
            ThinkingLevel::High.anthropic_budget_for(200_000),
            Ok(Some(16_384))
        );
        // 紧：max_tokens=5000 ⇒ room=3976 < 8192 ⇒ 压到 3976（正文仍留 1024）。
        assert_eq!(
            ThinkingLevel::Medium.anthropic_budget_for(5_000),
            Ok(Some(3_976))
        );
        // 装不下：max_tokens=1500 ⇒ room=476 < 最小预算 1024 ⇒ fail-loud（不静默越界）。
        let e = ThinkingLevel::High
            .anthropic_budget_for(1_500)
            .expect_err("必须 fail-loud");
        // T4：错误体结构化 ⇒ 断言载荷（数字）而非中文串；三语都能渲染。
        let err = crate::provider::error::ProviderError::Capability {
            model: "m".into(),
            kind: e.clone(),
        };
        for lang in Lang::ALL {
            let s = err.message(lang);
            assert!(s.contains("1500") && s.contains("2048"), "{lang}: {s}");
            assert!(!s.contains("{}"), "残留占位符：{s}");
        }
        // 边界：正好 2048 ⇒ room=1024 = 最小预算 ⇒ 可发。
        assert_eq!(
            ThinkingLevel::High.anthropic_budget_for(2_048),
            Ok(Some(1024))
        );
        assert!(ThinkingLevel::Low.anthropic_budget_for(2_047).is_err());
    }

    /// adaptive effort 映射：minimal/low 合并为 low；off ⇒ None；xhigh/max 原样（不压到 high）。
    #[test]
    fn t_anthropic_effort_mapping() {
        assert_eq!(ThinkingLevel::Off.anthropic_effort(), None);
        assert_eq!(ThinkingLevel::Minimal.anthropic_effort(), Some("low"));
        assert_eq!(ThinkingLevel::Low.anthropic_effort(), Some("low"));
        assert_eq!(ThinkingLevel::Medium.anthropic_effort(), Some("medium"));
        assert_eq!(ThinkingLevel::High.anthropic_effort(), Some("high"));
        assert_eq!(ThinkingLevel::Xhigh.anthropic_effort(), Some("xhigh"));
        assert_eq!(ThinkingLevel::Max.anthropic_effort(), Some("max"));
    }

    /// `thinkingMode` 值域：budget | adaptive；其余 ⇒ None。
    #[test]
    fn t_thinking_mode_parse() {
        assert_eq!(ThinkingMode::parse("budget"), Some(ThinkingMode::Budget));
        assert_eq!(ThinkingMode::parse("adaptive"), Some(ThinkingMode::Adaptive));
        assert_eq!(ThinkingMode::parse("Adaptive"), None);
        assert_eq!(ThinkingMode::parse(""), None);
        assert_eq!(ThinkingMode::default(), ThinkingMode::Budget);
    }

    /// #126：模型不支持推理 ⇒ 只剩 `off`（pi `models.js:679-680`）；支持 ⇒ 原样（含 xhigh/max 透传）。
    #[test]
    fn t126_clamp_to_model_capability() {
        assert_eq!(
            ThinkingLevel::High.clamp_to_model(false),
            ThinkingLevel::Off,
            "不支持推理 ⇒ 不发"
        );
        assert_eq!(ThinkingLevel::Max.clamp_to_model(true), ThinkingLevel::Max);
        assert_eq!(ThinkingLevel::Off.clamp_to_model(true), ThinkingLevel::Off);
    }
}
