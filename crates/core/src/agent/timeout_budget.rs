//! **超时升级账本（业主 2026-12 需求）**：把「超时之后再重试」这件事变成**有界的、
//! 指数放大的**机械规则，而不是模型自己凭感觉加秒数。
//!
//! # 业主原话（裁定的问题）
//!
//! 「现在一直有 task 尝试启动，但是会 timeout，这个我需要你修复一下，不能无止尽的重试。
//! 另外当 timeout 后，需要有退避指数啊，模型不能判断这个 timeout 不够，需要增加吗？
//! 重试第一次可以在初始的 timeout（300s）乘以 2，第三次乘以 4。」
//!
//! 拆成三条机械规则（本模块的全部职责）：
//!
//! 1. **有界**：同一个单元（工具名 + 目标签名）超时后最多再试 [`MAX_TIMEOUT_RETRIES`]（2）
//!    次 —— 加上首跑共 3 次；用尽即**拒绝再派发**，不再「无止尽地重试」。
//! 2. **指数放大**：第 `n` 次超时重试的预算 = 基础超时 × `2^(n-1)`（1-based：第 1 次 ×1、
//!    第 2 次 ×2、第 3 次 ×4 —— 与业主写的「×2 / ×4」同序，只是把「未重试的首跑」也算作
//!    第 1 次）。
//! 3. **模型不能判断时间够不够 ⇒ 由执行核给**：超时后的**下一次**调用，工具入参里的
//!    `timeout` 由本模块计算出的预算**覆盖**（不靠模型自己加），并在结果文本里如实告知
//!    （禁静默，ADR-018）。
//!
//! # 为什么是「基础超时」而不是「上一次的超时」
//!
//! 基础超时 = 该单元**首次**调用时给的 `timeout`（模型自己选的值，缺省取工具缺省）。
//! 用首次值做乘法基数，指数序列才是确定的 1×/2×/4×；若拿上一次的已放大值再乘 2，
//! 就变成 1×/2×/4×/8×… 的连续翻倍，与业主写的「第三次 ×4」不符。
//!
//! # 纯逻辑（无时钟、无 IO）
//!
//! 与 `supervisor` / `loop_guard` 同纪律：可单测、可跨 crate 复用（core 持有账本，
//! 消费方 = agent 主循环的工具分发位）。
//!
//! # 与其它两层「重试」的边界（不重造）
//!
//! - **请求级重试** = [`crate::provider::retry::RetryPolicy`]（10 次，网络/5xx/首字超时）；
//! - **运行级续跑** = [`crate::agent::guardian::GuardianLedger`]（整轮 Error 后 ≤3 次）；
//! - **本模块 = 工具级超时预算升级**（单个 bash/bash_bg/delegate 调用的 timeout 放大）。
//!
//! 三者层次不同、互不替代：眼皮子各自管一层，谁都不越界。

/// 超时后最多再试几次（不含首跑）。首跑 + 2 次重试 = 共 3 次尝试。
///
/// 与业主的「重试第一次 ×2、第三次 ×4」同序：第 1 次尝试（首跑）用基础超时，
/// 第 2 次尝试用 ×2，第 3 次尝试用 ×4；此后再失败就**拒绝再派发**。
pub const MAX_TIMEOUT_RETRIES: u32 = 2;

/// 超时预算的倍数：第 `attempt` 次尝试（**1-based**，1 = 首跑）的倍数 = `2^(attempt-1)`。
///
/// 1 ⇒ 1×、2 ⇒ 2×、3 ⇒ 4×、4 ⇒ 8× …（饱和语义，越界不 panic、不溢出）。
#[must_use]
pub fn timeout_multiplier(attempt: u32) -> u64 {
    1u64 << attempt.saturating_sub(1).min(62)
}

/// 第 `attempt` 次尝试（1-based）的有效超时（秒）= `base_secs × 2^(attempt-1)`。
///
/// 饱和乘（越界不 panic）；`attempt == 0` 按 1 处理（防御性：调用方不该传 0）。
#[must_use]
pub fn timeout_for_attempt(base_secs: u64, attempt: u32) -> u64 {
    base_secs.saturating_mul(timeout_multiplier(attempt.max(1)))
}

/// 超时升级的处置结论（调一次 [`TimeoutLedger::on_timeout`] 得一个）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimeoutAction {
    /// 还有重试预算：**下一次**对同一单元的调用用 `timeout_secs` 作为超时预算。
    Escalate { attempt: u32, timeout_secs: u64 },
    /// 预算用尽：**拒绝再派发**同一单元（调用方把该结论文本直接当 tool_result
    /// 交回模型——不是失败，而是「这个单元不该再重试了，请改方案」）。
    Exhausted { attempts: u32, last_timeout_secs: u64 },
}

impl TimeoutAction {
    /// 是否还有下一次机会（Escalate）。
    #[must_use]
    pub fn is_escalate(&self) -> bool {
        matches!(self, Self::Escalate { .. })
    }
}

/// 一个超时单元的身份：**工具名 + 参数签名**（同一命令/同一目标才算同一单元）。
///
/// 签名口径与 [`crate::agent::loop_guard::signature_of`] 同款（工具名 + 参数原文），
/// 但**不含 `timeout` 字段**——否则模型每次改 timeout 就换了一个单元，预算永远不耗尽
/// （这正是「无止尽重试」的成因：旧行为下每次调用都是一次新尝试）。
#[must_use]
pub fn unit_signature(tool: &str, args: &serde_json::Value) -> String {
    let mut args = args.clone();
    if let Some(obj) = args.as_object_mut() {
        obj.remove("timeout");
    }
    format!(
        "{tool}\u{1}{}",
        serde_json::to_string(&args).unwrap_or_default()
    )
}

/// 单元的超时账本记录。
#[derive(Debug, Clone, PartialEq, Eq)]
struct UnitRecord {
    /// 已发生的尝试次数（1 = 只跑过首跑）。
    attempts: u32,
    /// 基础超时（秒，首次调用时给的；指数序列的基数）。
    base_secs: u64,
    /// 当前应当使用的超时（秒）——由 [`TimeoutLedger::on_timeout`] 推进。
    next_timeout_secs: u64,
    /// **已判用尽**（[`TimeoutAction::Exhausted`] 已经给出一次）⇒ 拒绝再派发。
    ///
    /// 必须是独立标志而不是「`attempts >= 1 + MAX`」：后者会让**最后一次放大后的尝试**
    /// 在派发前就被挡住（×4 的预算永远跑不到）——实测踩过。
    exhausted: bool,
}

/// **超时升级账本**：按单元记「超时过几次、下一次给多少秒」。
///
/// 生命周期 = 一次 Run（`run_with_history` 的局部变量）——重跑一轮新的用户消息时
/// 重新计数（业主可重新给机会）。这与 `GuardianLedger`/`RepeatDetector` 同款。
#[derive(Debug, Default)]
pub struct TimeoutLedger {
    units: std::collections::HashMap<String, UnitRecord>,
}

impl TimeoutLedger {
    /// 新建空账本。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 工具分发位：取本次调用应当使用的超时预算（秒）。
    ///
    /// - 从未超时过该单元（`attempts < 2`）⇒ `None`（用模型给的原值，不干预）；
    /// - 该单元曾超时 ⇒ `Some(已放大的预算)`；调用方**必须用它覆盖**入参的 timeout
    ///   （模型不能判断时间够不够，加秒数这件事由执行核做）。
    ///
    /// 注意：首次调用时要先用 [`Self::begin_unit`] 登记「模型自己选的基础超时」。
    #[must_use]
    pub fn next_timeout_for(&self, tool: &str, args: &serde_json::Value) -> Option<u64> {
        let sig = unit_signature(tool, args);
        self.units
            .get(&sig)
            .filter(|r| r.attempts >= 2)
            .map(|r| r.next_timeout_secs)
    }

    /// 首次观察到一个单元（还没超时过）——把「模型自己选的基础超时」登记为基数。
    ///
    /// 幂等：已登记的单元不覆盖基数（否则每次调用都重置指数）。
    /// `base_secs == 0` ⇒ 不登记（0 表示「没设超时」这条路径不参与本账本）。
    pub fn begin_unit(&mut self, tool: &str, args: &serde_json::Value, base_secs: u64) {
        if base_secs == 0 {
            return;
        }
        let sig = unit_signature(tool, args);
        self.units.entry(sig).or_insert(UnitRecord {
            attempts: 1,
            base_secs,
            next_timeout_secs: base_secs,
            exhausted: false,
        });
    }

    /// 记录一次**超时**，返回该怎么处置（放大 / 用尽）。
    ///
    /// `current_timeout_secs` = 本次实际用的超时（仅在首次登记基数时用得上——若调用方
    /// 之前没调 [`Self::begin_unit`]，这里以它补登记，base = 本次实际值）。
    pub fn on_timeout(
        &mut self,
        tool: &str,
        args: &serde_json::Value,
        current_timeout_secs: u64,
    ) -> TimeoutAction {
        let sig = unit_signature(tool, args);
        let rec = self.units.entry(sig).or_insert(UnitRecord {
            attempts: 1,
            base_secs: current_timeout_secs.max(1),
            next_timeout_secs: current_timeout_secs.max(1),
            exhausted: false,
        });
        // **已判用尽** ⇒ 再报一次用尽（调用方本就不该再派发，这里是防篡口）。
        if rec.exhausted {
            return TimeoutAction::Exhausted {
                attempts: rec.attempts,
                last_timeout_secs: rec.next_timeout_secs,
            };
        }
        // 已有 `attempts` 次尝试都超时了 ⇒ 还能不能再给一次？
        // 预算 = 1 + MAX_TIMEOUT_RETRIES 次尝试（1 首跑 + 2 次重试：×1 / ×2 / ×4）。
        if rec.attempts >= 1 + MAX_TIMEOUT_RETRIES {
            rec.exhausted = true;
            return TimeoutAction::Exhausted {
                attempts: rec.attempts,
                last_timeout_secs: rec.next_timeout_secs,
            };
        }
        rec.attempts += 1;
        rec.next_timeout_secs = timeout_for_attempt(rec.base_secs, rec.attempts);
        TimeoutAction::Escalate {
            attempt: rec.attempts,
            timeout_secs: rec.next_timeout_secs,
        }
    }

    /// 该单元是否已经被判「用尽」（调用方据此**拒绝派发**，不再新起进程）。
    #[must_use]
    pub fn is_exhausted(&self, tool: &str, args: &serde_json::Value) -> bool {
        let sig = unit_signature(tool, args);
        self.units.get(&sig).is_some_and(|r| r.exhausted)
    }

    /// 已登记单元数（诊断/测试用）。
    #[must_use]
    pub fn len(&self) -> usize {
        self.units.len()
    }

    /// 是否空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.units.is_empty()
    }

    /// 某单元已发生的尝试次数（诊断/测试用；未登记 ⇒ None）。
    #[must_use]
    pub fn attempts(&self, tool: &str, args: &serde_json::Value) -> Option<u32> {
        let sig = unit_signature(tool, args);
        self.units.get(&sig).map(|r| r.attempts)
    }

    /// 某单元的基础超时（诊断/测试用；未登记 ⇒ None）。
    #[must_use]
    pub fn base_timeout_secs(&self, tool: &str, args: &serde_json::Value) -> Option<u64> {
        let sig = unit_signature(tool, args);
        self.units.get(&sig).map(|r| r.base_secs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn args() -> serde_json::Value {
        json!({"command": "cargo test"})
    }

    #[test]
    fn multiplier_is_powers_of_two() {
        assert_eq!(timeout_multiplier(1), 1, "首跑 = 1×");
        assert_eq!(timeout_multiplier(2), 2, "第 1 次重试 = 2×");
        assert_eq!(timeout_multiplier(3), 4, "第 2 次重试 = 4×");
        assert_eq!(timeout_multiplier(4), 8);
        // 越界不 panic（饱和）。
        assert!(timeout_multiplier(70) > 0);
        assert_eq!(timeout_multiplier(0), 1, "防御性：0 按 1 处理");
    }

    #[test]
    fn timeout_for_attempt_uses_base_times_power_of_two() {
        // 业主口径：初始 300s ⇒ 尝试 300 / 600 / 1200。
        assert_eq!(timeout_for_attempt(300, 1), 300);
        assert_eq!(timeout_for_attempt(300, 2), 600);
        assert_eq!(timeout_for_attempt(300, 3), 1200);
        // 饱和不溢出。
        assert_eq!(timeout_for_attempt(u64::MAX, 3), u64::MAX);
    }

    #[test]
    fn first_timeout_escalates_twice_then_exhausts() {
        let mut l = TimeoutLedger::new();
        l.begin_unit("bash", &args(), 300);
        // 首跑超时 ⇒ 第 2 次尝试 600s（×2）。
        let a1 = l.on_timeout("bash", &args(), 300);
        assert_eq!(
            a1,
            TimeoutAction::Escalate {
                attempt: 2,
                timeout_secs: 600
            }
        );
        assert!(a1.is_escalate());
        // 第 2 次又超时 ⇒ 第 3 次尝试 1200s（×4）。
        let a2 = l.on_timeout("bash", &args(), 600);
        assert_eq!(
            a2,
            TimeoutAction::Escalate {
                attempt: 3,
                timeout_secs: 1200
            }
        );
        // 第 3 次仍超时 ⇒ 用尽（不再给第 4 次）。
        let a3 = l.on_timeout("bash", &args(), 1200);
        assert_eq!(
            a3,
            TimeoutAction::Exhausted {
                attempts: 3,
                last_timeout_secs: 1200
            }
        );
        assert!(!a3.is_escalate());
        assert!(l.is_exhausted("bash", &args()));
    }

    #[test]
    fn next_timeout_is_visible_to_dispatch() {
        let mut l = TimeoutLedger::new();
        // 未登记 ⇒ None（不干预模型给的值）。
        assert_eq!(l.next_timeout_for("bash", &args()), None);
        l.begin_unit("bash", &args(), 60);
        // 登记后、尚未超时 ⇒ None（首跑用模型自己给的值，执行核不干预）。
        assert_eq!(l.next_timeout_for("bash", &args()), None);
        l.on_timeout("bash", &args(), 60);
        assert_eq!(l.next_timeout_for("bash", &args()), Some(120), "×2");
    }

    #[test]
    fn begin_unit_is_idempotent_and_keeps_first_base() {
        let mut l = TimeoutLedger::new();
        l.begin_unit("bash", &args(), 300);
        // 第二次登记同一单元：基数不重置（否则指数永远停在 ×1）。
        l.begin_unit("bash", &args(), 9999);
        assert_eq!(l.base_timeout_secs("bash", &args()), Some(300));
        assert_eq!(l.attempts("bash", &args()), Some(1));
    }

    #[test]
    fn signature_ignores_timeout_field() {
        // 关键：模型改 timeout 不能算「换了一个单元」——否则预算永不耗尽。
        let a = json!({"command": "cargo test", "timeout": 60});
        let b = json!({"command": "cargo test", "timeout": 600});
        assert_eq!(unit_signature("bash", &a), unit_signature("bash", &b));
        // 命令不同 ⇒ 不同单元。
        let c = json!({"command": "ls"});
        assert_ne!(unit_signature("bash", &a), unit_signature("bash", &c));
        // 工具名不同 ⇒ 不同单元。
        assert_ne!(
            unit_signature("bash", &c),
            unit_signature("bash_bg", &c)
        );
    }

    #[test]
    fn exhaustion_blocks_the_same_unit_but_not_others() {
        let mut l = TimeoutLedger::new();
        l.begin_unit("bash", &args(), 10);
        let _ = l.on_timeout("bash", &args(), 10);
        let _ = l.on_timeout("bash", &args(), 20);
        let _ = l.on_timeout("bash", &args(), 40);
        assert!(l.is_exhausted("bash", &args()));
        // 另一个单元不受牵连。
        let other = json!({"command": "ls"});
        assert!(!l.is_exhausted("bash", &other));
        l.begin_unit("bash", &other, 10);
        assert!(l.on_timeout("bash", &other, 10).is_escalate());
    }

    #[test]
    fn on_timeout_without_begin_registers_base_from_current() {
        // 调用方忘了 begin_unit：以本次实际值补登记（防御，不 panich）。
        let mut l = TimeoutLedger::new();
        let a = l.on_timeout("bash", &args(), 300);
        assert_eq!(
            a,
            TimeoutAction::Escalate {
                attempt: 2,
                timeout_secs: 600
            }
        );
        assert_eq!(l.base_timeout_secs("bash", &args()), Some(300));
    }

    #[test]
    fn zero_base_is_not_tracked() {
        let mut l = TimeoutLedger::new();
        l.begin_unit("bash", &args(), 0);
        assert!(l.is_empty(), "0 = 没设超时 ⇒ 不参与账本");
        assert_eq!(l.next_timeout_for("bash", &args()), None);
    }

    #[test]
    fn len_tracks_registered_units() {
        let mut l = TimeoutLedger::new();
        assert!(l.is_empty());
        assert_eq!(l.len(), 0);
        l.begin_unit("bash", &args(), 60);
        assert_eq!(l.len(), 1);
        assert!(!l.is_empty());
        // 再次登记同一单元：不新增。
        l.begin_unit("bash", &args(), 60);
        assert_eq!(l.len(), 1);
        // 另一个单元：+1。
        l.begin_unit("bash", &args(), 60);
        l.begin_unit("bash_bg", &args(), 60);
        assert_eq!(l.len(), 2);
    }
}
