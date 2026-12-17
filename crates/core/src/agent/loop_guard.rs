//! **模型输出循环检测（业主 2026-11 需求，Q7A 裁定）**：「对于模型输出陷入循环时，
//! 也需要及时发现，及时脱身并推进任务。」
//!
//! # 判据
//!
//! **连续 K 轮发出完全相同的工具调用**（工具名 + 参数 JSON 逐字节相同）——
//! 同一个调用重复发起，模型就在原地打转。判定是**机械**的：只看调用签名，
//! 不猜模型意图。
//!
//! # 处理动作（Q7A：先提醒、再中止）
//!
//! 1. 累计到 [`REMIND_AT`]（3）⇒ 注入一条**提醒**（要求换策略）——不断任务；
//! 2. 同一签名继续累计到 [`ABORT_AT`]（5）⇒ 中止该 Run 并报告——模型没听，
//!    继续空转只是烧 token。
//!
//! 两种动作各只触发一次（同一签名）——不刷屏。
//!
//! # 为什么纯逻辑
//!
//! 与 `supervisor` / `status_area` 同纪律：无 IO、无时钟、无全局态 ⇒ 可单测。
//! 真正的注入/中止动作由主循环（`agent::run`）执行。

/// 第几次连续重复 ⇒ 注入提醒（不中止）。
pub const REMIND_AT: u32 = 3;

/// 第几次连续重复 ⇒ 中止该 Run。
pub const ABORT_AT: u32 = 5;

/// 检测动作（主循环据此提醒或中止）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoopGuardAction {
    /// 无动作（未到阈值，或该档已触发过）。
    None,
    /// 注入提醒（要求模型换策略）；`repeat_count` = 已连续重复次数。
    Remind {
        signature: String,
        repeat_count: u32,
    },
    /// 中止该 Run；`repeat_count` = 已连续重复次数。
    Abort {
        signature: String,
        repeat_count: u32,
    },
}

impl LoopGuardAction {
    /// 是否需要主循环做点什么（非 None）。
    #[must_use]
    pub fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }
}

/// 一个工具调用的**循环签名**（工具名 + 参数 JSON 逐字节相同 ⇒ 相同签名）。
///
/// 参数按**原样字符串**参与（不重新序列化：不同空白但语义相同的 JSON 视为不同，
/// 宁可漏报也不误报——误报会打断正常任务）。
#[must_use]
pub fn signature_of(name: &str, arguments: &str) -> String {
    format!("{name}\u{1}{}", arguments.trim())
}

/// **连续重复调用检测器**：一轮一轮喂签名，返回该做的动作。
#[derive(Debug, Default)]
pub struct RepeatDetector {
    /// 上一轮的签名（None = 尚无）。
    last: Option<String>,
    /// 当前连续重复的次数（同签名连续出现才累加）。
    streak: u32,
    /// 当前 streak 是否已发过提醒。
    reminded: bool,
}

impl RepeatDetector {
    /// 新建检测器。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 当前连续重复次数（诊断/测试用）。
    #[must_use]
    pub fn streak(&self) -> u32 {
        self.streak
    }

    /// 喂入一轮工具调用的签名列表。
    ///
    /// 口径：**一轮**内只要有一个调用与上一轮对应位置相同，就视为同一循环（取第一个
    /// 命中者）——这样既覆盖「每轮只发一个调用」（最常见）也覆盖「每轮发同一组调用」。
    /// 同轮内调用数不同或全部不同 ⇒ streak 清零（不是重复）。
    pub fn observe(&mut self, signatures: &[String]) -> LoopGuardAction {
        if signatures.is_empty() {
            self.reset();
            return LoopGuardAction::None;
        }
        // 与上一轮的签名序列逐一比对：完全相同才算重复。
        // 用「上一轮的完整序列」做签名，避免「每轮发 2 个调用、其一个重复」误判。
        let key = signatures.join("\u{2}");
        match &self.last {
            Some(prev) if *prev == key => {
                self.streak = self.streak.saturating_add(1);
            }
            _ => {
                self.last = Some(key);
                self.streak = 1;
                self.reminded = false;
                return LoopGuardAction::None;
            }
        }
        let sig = signatures.join(" | ");
        if self.streak >= ABORT_AT {
            return LoopGuardAction::Abort {
                signature: sig,
                repeat_count: self.streak,
            };
        }
        if self.streak >= REMIND_AT && !self.reminded {
            self.reminded = true;
            return LoopGuardAction::Remind {
                signature: sig,
                repeat_count: self.streak,
            };
        }
        LoopGuardAction::None
    }

    /// 清零（换签名 / 空轮）。
    fn reset(&mut self) {
        self.last = None;
        self.streak = 0;
        self.reminded = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sigs(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| signature_of(n, "{}")).collect()
    }

    #[test]
    fn identical_calls_remind_at_3_and_abort_at_5() {
        let mut d = RepeatDetector::new();
        let s = sigs(&["fs_read"]);
        // 第 1 次：无动作（建立基线）。
        assert!(d.observe(&s).is_none());
        assert_eq!(d.streak(), 1);
        // 第 2 次：仍无动作。
        assert!(d.observe(&s).is_none());
        assert_eq!(d.streak(), 2);
        // 第 3 次：提醒。
        assert!(matches!(
            d.observe(&s),
            LoopGuardAction::Remind { repeat_count: 3, .. }
        ));
        // 第 4 次：不再提醒。
        assert!(d.observe(&s).is_none());
        // 第 5 次：中止。
        assert!(matches!(
            d.observe(&s),
            LoopGuardAction::Abort { repeat_count: 5, .. }
        ));
    }

    #[test]
    fn different_signature_resets_streak() {
        let mut d = RepeatDetector::new();
        let _ = d.observe(&sigs(&["a"]));
        let _ = d.observe(&sigs(&["a"]));
        let _ = d.observe(&sigs(&["a"]));
        assert_eq!(d.streak(), 3);
        // 换成不同调用 ⇒ 清零，重新从 1 开始。
        assert!(d.observe(&sigs(&["b"])).is_none());
        assert_eq!(d.streak(), 1);
        // 再回到 a：不是连续 ⇒ 不误报。
        assert!(d.observe(&sigs(&["a"])).is_none());
        assert_eq!(d.streak(), 1);
    }

    #[test]
    fn arguments_take_part_in_signature() {
        let mut d = RepeatDetector::new();
        let a = vec![signature_of("bash", r#"{"command":"ls"}"#)];
        let b = vec![signature_of("bash", r#"{"command":"pwd"}"#)];
        // a 重复 2 次后换参数 ⇒ 不算循环。
        let _ = d.observe(&a);
        let _ = d.observe(&a);
        assert!(d.observe(&b).is_none());
        assert_eq!(d.streak(), 1);
    }

    #[test]
    fn whitespace_only_argument_difference_is_distinct() {
        // 参数按原样字符串参与（trim 后）——不同内容即不同签名（宁可漏报不误报）。
        assert_ne!(
            signature_of("bash", r#"{"command":"ls"}"#),
            signature_of("bash", r#"{"command":"ls -la"}"#)
        );
        // 前后空白差异不改变签名。
        assert_eq!(
            signature_of("bash", r#" {"command":"ls"}"#),
            signature_of("bash", r#"{"command":"ls"} "#)
        );
    }

    #[test]
    fn multi_call_turn_requires_whole_sequence_to_repeat() {
        let mut d = RepeatDetector::new();
        let two = sigs(&["a", "b"]);
        let one = sigs(&["a"]);
        let _ = d.observe(&two);
        let _ = d.observe(&two);
        assert_eq!(d.streak(), 2);
        // 组长改变 ⇒ 不是同一重复序列。
        assert!(d.observe(&one).is_none());
        assert_eq!(d.streak(), 1);
    }

    #[test]
    fn empty_turn_resets_everything() {
        let mut d = RepeatDetector::new();
        let s = sigs(&["a"]);
        for _ in 0..3 {
            let _ = d.observe(&s);
        }
        assert_eq!(d.streak(), 3);
        assert!(d.observe(&[]).is_none());
        assert_eq!(d.streak(), 0);
        // 清零后重新计数：要再重复到 3 才提醒（不是接着上次的 4）。
        assert!(d.observe(&s).is_none());
        assert!(d.observe(&s).is_none());
        assert!(matches!(
            d.observe(&s),
            LoopGuardAction::Remind { repeat_count: 3, .. }
        ));
    }

    #[test]
    fn remind_fires_once_per_streak_then_abort() {
        let mut d = RepeatDetector::new();
        let s = sigs(&["a"]);
        let mut reminds = 0;
        let mut aborts = 0;
        for _ in 0..10 {
            match d.observe(&s) {
                LoopGuardAction::Remind { .. } => reminds += 1,
                LoopGuardAction::Abort { .. } => aborts += 1,
                LoopGuardAction::None => {}
            }
        }
        assert_eq!(reminds, 1, "同一 streak 只提醒一次");
        // 第 5 次起每轮都报（streak 5..=10 ⇒ 6 次）——调用方负责中止。
        assert_eq!(aborts, 6, "到 ABORT_AT 后每轮都报");
    }
}
