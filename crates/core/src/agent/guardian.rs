//! S4 运行级守护：续跑 ≤3（指数退避）→ 安全点切 fallback profile → 仍败暂停等业主。
//!
//! **边界（不重造）**：请求级重试是 [`crate::provider::retry::RetryPolicy`]（10 次），
//! 本模块只在**整轮 Run 失败**（`StopReason::Error`）后做运行级决策。
//!
//! **Plan 决议锚定**（docs/tasks/plan-agent-autonomy-loop.md）：
//! - Q4：运行级续跑 ≤3 → 切 profile → 暂停等业主。
//! - Q9：fallback 显式声明 `fallback: [<profile>…]`，**只沿链向下切**，
//!   禁止自动升级（本模块只持有链与游标，链的装载/校验归 S5）。
//! - Q10：**仅安全点切换**（工具结果落盘后、下一次模型调用前）；流中断先续跑，
//!   续跑仍败再切。本模块只产出决策，切换动作由调用方在安全点执行。
//!
//! **守护范围**：只有 [`StopReason::Error`]（provider 中断等循环级失败）进守护。
//! `Completed` 是成功、`Aborted` 是用户意图或预算拦停（重试违背意图）、
//! `MaxTokens` 是粘性结局（重试不改截断）——三者一律不守护（测试钉死）。

use crate::agent::report::StopReason;

/// 运行级续跑上限（Q4）。
pub const MAX_RESTARTS: u32 = 3;

/// 续跑退避基数：第 n 次续跑前等待 `BASE_BACKOFF_SECS * 2^(n-1)` 秒（指数退避）。
pub const BASE_BACKOFF_SECS: u64 = 2;

/// 一次运行失败后的守护决策。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuardianDecision {
    /// 不需要守护（成功 / 取消 / max_tokens / 链耗尽前已暂停）。
    None,
    /// 续跑第 `attempt` 次（1-based）；调用方按
    /// [`restart_backoff_secs`] 等待后重跑同一 Run。
    Restart { attempt: u32 },
    /// 在**安全点**切换到 fallback 链的下一个 profile（Q10：只沿链向下）。
    /// 切换后续跑计数清零（新 profile 是新的失败预算）。
    SwitchFallback { from: String, to: String },
    /// 续跑与链全部耗尽：暂停等业主（Q4 止损终点）。
    Pause,
}

/// 第 `attempt` 次（1-based）续跑前的退避秒数：2/4/8。
#[must_use]
pub fn restart_backoff_secs(attempt: u32) -> u64 {
    BASE_BACKOFF_SECS.saturating_mul(1u64 << (attempt.saturating_sub(1)).min(62))
}

/// 守护账本：跨 Run 持久化的续跑/链状态（journal 往返，见 [`GuardianLedger`] 往返测试）。
///
/// **一致性契约**：`used_restarts` 是**当前 profile** 下的已用续跑次数——切 profile 时清零；
/// `profile_cursor` 指向当前生效 profile 在 fallback 链中的下标（0 = 主 profile）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GuardianLedger {
    /// 当前 profile 下的已用续跑次数（≤ [`MAX_RESTARTS`]）。
    pub used_restarts: u32,
    /// fallback 链（显式声明，Q9；空链 = 无 fallback，`Error` 三次后直接 [`GuardianDecision::Pause`]）。
    pub fallback_chain: Vec<String>,
    /// 当前生效 profile 在链中的下标（0 = 主 profile）。
    pub profile_cursor: usize,
    /// 已暂停等业主（粘性：暂停后不再自动决策，须业主显式恢复）。
    pub paused: bool,
}

impl GuardianLedger {
    /// 新账本：主 profile + 显式 fallback 链。
    #[must_use]
    pub fn new(fallback_chain: Vec<String>) -> Self {
        Self {
            used_restarts: 0,
            fallback_chain,
            profile_cursor: 0,
            paused: false,
        }
    }

    /// 当前生效的 profile 名（链首 = 主 profile）。
    #[must_use]
    pub fn current_profile(&self) -> Option<&str> {
        self.fallback_chain
            .get(self.profile_cursor)
            .map(String::as_str)
    }

    /// 对一次 Run 终局做守护决策（纯函数；落账见 [`Self::apply`]）。
    ///
    /// 输入是上一轮的机器面终局 [`StopReason`]。
    #[must_use]
    pub fn decide(&self, stop: StopReason) -> GuardianDecision {
        match stop {
            StopReason::Completed | StopReason::Aborted | StopReason::MaxTokens => {
                GuardianDecision::None
            }
            StopReason::Refusal | StopReason::Error => self.decide_on_error(),
        }
    }

    /// `Error`/`Refusal` 分支：暂停粘性 → 续跑预算 → 链下切 → 暂停。
    fn decide_on_error(&self) -> GuardianDecision {
        if self.paused {
            return GuardianDecision::None; // 粘性暂停：等业主，不再自动决策
        }
        if self.used_restarts < MAX_RESTARTS {
            return GuardianDecision::Restart {
                attempt: self.used_restarts + 1,
            };
        }
        // 续跑耗尽 → 沿链下切（Q9：只向下；无下一跳 = 暂停）
        match self.fallback_chain.get(self.profile_cursor + 1) {
            Some(to) => GuardianDecision::SwitchFallback {
                from: self.current_profile().unwrap_or_default().to_string(),
                to: to.clone(),
            },
            None => GuardianDecision::Pause,
        }
    }

    /// 把决策落进账本（与 [`Self::decide`] 配对；`None` 不改账本）。
    /// 切 profile 时续跑计数清零（新 profile = 新失败预算）。
    pub fn apply(&mut self, decision: &GuardianDecision) {
        match decision {
            GuardianDecision::None => {}
            GuardianDecision::Restart { .. } => {
                self.used_restarts += 1;
            }
            GuardianDecision::SwitchFallback { .. } => {
                self.profile_cursor += 1;
                self.used_restarts = 0;
            }
            GuardianDecision::Pause => {
                self.paused = true;
            }
        }
    }

    /// 业主显式恢复（解除粘性暂停；续跑与链预算**不**重置——止损语义保留，
    /// 业主可 [`Self::reset_budget`] 显式重置）。
    pub fn resume_by_owner(&mut self) {
        self.paused = false;
    }

    /// 业主显式重置失败预算（续跑计数归零；链游标不动）。
    pub fn reset_budget(&mut self) {
        self.used_restarts = 0;
    }

    // ---- journal 往返（S4 TC：续跑恢复后状态与 journal 一致）----

    /// 序列化为 journal Event 的 payload（`kind = "guardian"`）。
    #[must_use]
    pub fn to_event_payload(&self) -> serde_json::Value {
        serde_json::json!({
            "used_restarts": self.used_restarts,
            "fallback_chain": self.fallback_chain,
            "profile_cursor": self.profile_cursor,
            "paused": self.paused,
        })
    }

    /// 从 journal Event payload 恢复账本（字段缺失按零值默认——读取路径只增不改）。
    #[must_use]
    pub fn from_event_payload(payload: &serde_json::Value) -> Self {
        let d = |k: &str| payload.get(k).cloned().unwrap_or(serde_json::Value::Null);
        Self {
            used_restarts: d("used_restarts").as_u64().unwrap_or(0) as u32,
            fallback_chain: d("fallback_chain")
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
            profile_cursor: d("profile_cursor").as_u64().unwrap_or(0) as usize,
            paused: d("paused").as_bool().unwrap_or(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_is_exponential_two_four_eight() {
        assert_eq!(restart_backoff_secs(1), 2);
        assert_eq!(restart_backoff_secs(2), 4);
        assert_eq!(restart_backoff_secs(3), 8);
        // 越界 attempt 不 panic（饱和语义）。
        assert!(restart_backoff_secs(70) > 0);
    }

    #[test]
    fn non_error_stops_are_not_guarded() {
        let ledger = GuardianLedger::new(vec!["cheap".into()]);
        // 成功 / 用户取消 / max_tokens 粘性结局：一律 None（Q4 边界）。
        assert_eq!(ledger.decide(StopReason::Completed), GuardianDecision::None);
        assert_eq!(ledger.decide(StopReason::Aborted), GuardianDecision::None);
        assert_eq!(ledger.decide(StopReason::MaxTokens), GuardianDecision::None);
    }

    #[test]
    fn error_restarts_up_to_three_with_backoff() {
        let ledger = GuardianLedger::new(vec![]);
        assert_eq!(
            ledger.decide(StopReason::Error),
            GuardianDecision::Restart { attempt: 1 }
        );
        let mut l = ledger.clone();
        l.apply(&l.decide(StopReason::Error));
        assert_eq!(
            l.decide(StopReason::Error),
            GuardianDecision::Restart { attempt: 2 }
        );
        l.apply(&l.decide(StopReason::Error));
        assert_eq!(
            l.decide(StopReason::Error),
            GuardianDecision::Restart { attempt: 3 }
        );
        l.apply(&l.decide(StopReason::Error));
        // ≤3 耗尽 + 空链 → 暂停（Q4：仍败暂停等业主）。
        assert_eq!(l.decide(StopReason::Error), GuardianDecision::Pause);
        // 暂停粘性：再失败也不再决策。
        l.apply(&GuardianDecision::Pause);
        assert_eq!(l.decide(StopReason::Error), GuardianDecision::None);
    }

    #[test]
    fn fallback_switches_downward_then_resets_restart_budget() {
        let mut ledger = GuardianLedger::new(vec!["main".into(), "cheap".into(), "free".into()]);
        // 走满 3 次续跑。
        for _ in 0..MAX_RESTARTS {
            let d = ledger.decide(StopReason::Error);
            ledger.apply(&d);
        }
        // 第 4 次失败 → 沿链下切（只向下：main → cheap）。
        assert_eq!(
            ledger.decide(StopReason::Error),
            GuardianDecision::SwitchFallback {
                from: "main".into(),
                to: "cheap".into()
            }
        );
        ledger.apply(&ledger.decide(StopReason::Error));
        assert_eq!(ledger.current_profile(), Some("cheap"));
        // 新 profile = 新失败预算（清零）。
        assert_eq!(
            ledger.decide(StopReason::Error),
            GuardianDecision::Restart { attempt: 1 }
        );
        // cheap 也耗尽 → 切到 free（链尾）。
        for _ in 0..MAX_RESTARTS {
            ledger.apply(&ledger.decide(StopReason::Error));
        }
        assert_eq!(
            ledger.decide(StopReason::Error),
            GuardianDecision::SwitchFallback {
                from: "cheap".into(),
                to: "free".into()
            }
        );
        ledger.apply(&ledger.decide(StopReason::Error));
        // 链耗尽 → 暂停。
        for _ in 0..MAX_RESTARTS {
            ledger.apply(&ledger.decide(StopReason::Error));
        }
        assert_eq!(ledger.decide(StopReason::Error), GuardianDecision::Pause);
    }

    #[test]
    fn journal_roundtrip_preserves_ledger_state() {
        let mut ledger = GuardianLedger::new(vec!["main".into(), "cheap".into()]);
        ledger.apply(&ledger.decide(StopReason::Error)); // restart 1
        ledger.apply(&ledger.decide(StopReason::Error)); // restart 2

        // 模拟 journal 往返：payload → EventRecord（开放 JSON）→ 恢复。
        let payload = ledger.to_event_payload();
        let restored = GuardianLedger::from_event_payload(&payload);
        assert_eq!(restored, ledger);
        // 恢复后决策连续：第 3 次续跑。
        assert_eq!(
            restored.decide(StopReason::Error),
            GuardianDecision::Restart { attempt: 3 }
        );
    }

    #[test]
    fn journal_roundtrip_missing_fields_default_to_zero() {
        // 旧文件无 guardian 行 / 空对象 ⇒ 零值默认（读取路径只增不改）。
        let restored = GuardianLedger::from_event_payload(&serde_json::json!({}));
        assert_eq!(restored, GuardianLedger::default());
        assert_eq!(
            restored.decide(StopReason::Error),
            GuardianDecision::Restart { attempt: 1 }
        );
    }

    #[test]
    fn owner_resume_then_reset_budget_restarts_fresh() {
        let mut ledger = GuardianLedger::new(vec!["main".into()]);
        for _ in 0..MAX_RESTARTS {
            ledger.apply(&ledger.decide(StopReason::Error));
        }
        ledger.apply(&GuardianDecision::Pause);
        assert_eq!(ledger.decide(StopReason::Error), GuardianDecision::None);
        // 业主恢复：解除粘性，但预算未重置 → 直接 Pause（空链无下一跳）。
        ledger.resume_by_owner();
        assert_eq!(ledger.decide(StopReason::Error), GuardianDecision::Pause);
        // 业主显式重置预算 → 重新获得续跑预算。
        ledger.reset_budget();
        assert_eq!(
            ledger.decide(StopReason::Error),
            GuardianDecision::Restart { attempt: 1 }
        );
    }
}
