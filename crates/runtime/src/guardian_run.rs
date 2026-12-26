//! **S4（longrun-stability）**：运行级守护薄入口 —— TUI / `-p` / daemon **三面共用**。
//!
//! # 为什么要有这一层
//!
//! 在此之前「整轮以错误结束 ⇒ 续跑」只接在 **TUI** 一侧（`cli::tui_session`），
//! `-p` 与 daemon 直调 `run_once*`、完全没有守护；而「判死」（S3 的巡检结论）也只有
//! 告警文案、没有动作面。于是同一种「卡住」在三个入口上有三种结局。
//!
//! 本模块把两件事合成**一个入口**：
//!
//! 1. **看门狗**（每次尝试一个）：无进展（`run.idleTimeoutSecs`）或墙钟总预算
//!    （`run.maxWallSecs`）到点 ⇒ 置取消位 ⇒ 该轮以 `Aborted` 收尾；
//! 2. **守护账本**（[`soxbot_core::agent::GuardianLedger`]）：整轮失败 ⇒ 续跑 ≤3
//!    （退避 2/4/8s）⇒ 用尽 ⇒ **诚实暂停**并告知业主。
//!
//! # 取消来源为什么要分开（`CancelOrigin` 的落法）
//!
//! 核心不变式：`Aborted`（业主取消 / 预算拦停）**不续跑**——重试违背业主意图
//! （`core::agent::guardian` 有测试钉死 `decide(Aborted) == None`）。
//! 但看门狗判死也是「取消」，若直接把它当 `Aborted` 交给账本，`判死 ⇒ 续跑`
//! 就永远走不通，而且每条测试都会绿（看起来都正常）。
//!
//! 本层的落法：**core 契约一个字不改**，区分只发生在这一层——
//! * 看门狗在**置取消位之前**先抢占 `stall`/`wall` 旗标；抢占条件是「此刻取消位
//!   还没被置起」（业主先按了 Esc ⇒ 我们**不**认领这次取消）；
//! * 轮次结束后：`stall` 已认领 ⇒ 交给账本的输入映射成 `StopReason::Error`
//!   ⇒ 账本给出 `Restart{1..3}`；否则原样透传（业主取消仍是 `Aborted` ⇒ 不续跑）。
//!
//! 因此 `core::agent::guardian` 的 `non_error_stops_are_not_guarded` 测试**无需改动**，
//! 它测的是账本本身；来源区分在 runtime 这一层、可单测。
//!
//! **诚实边界**：业主按 Esc 与看门狗判死若在同一瞬间发生，可能出现「业主取消被判死
//! 认领 ⇒ 多续跑一次」。方向是安全的一侧（多跑一次，而不是该停不停），且窗口是
//! 一次 `load` 与一次 `store` 之间的纳秒级；不为此引入锁。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use soxbot_core::agent::guardian::restart_backoff_secs;
use soxbot_core::agent::{GuardianDecision, RunEvent, StopReason};

use crate::run::RunOnceOutcome;

/// 看门狗轮询间隔：既决定判死的粒度，也决定「业主 Esc 传到执行核」的延迟。
///
/// 50ms 的理由：业主按键的感知阈值远大于此（人眼 ~100ms），而 20 次/秒的唤醒
/// 对 CPU 可忽略（对比：子代理看门狗 5 次/秒，它是按 200ms 写的）。
const WATCHDOG_POLL: Duration = Duration::from_millis(50);

/// 看门狗的一次判定结果（纯函数输出，便于单测）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StallDecision {
    /// 没到任何阈值。
    None,
    /// 无进展判死（`secs` = 距上次进展的秒数）。
    Idle { secs: u64 },
    /// 墙钟总预算到点（`secs` = 已运行秒数）。
    Wall { secs: u64 },
}

/// **看门狗的判据（纯函数、单一真源）**。
///
/// * `idle` = 无进展阈值（`Duration::ZERO` = 关闭）；
/// * `wall` = 墙钟总预算（`Duration::ZERO` = 关闭）；
/// * `in_tool_grace` = 工具宽限窗内（长工具在跑 ⇒ 等它是正常现象，不判无进展）。
///
/// 顺序：**墙钟优先**（更硬的原因先讲——预算耗尽不可恢复，无进展可以再来一次）。
/// 无进展判据复用 [`crate::run::idle_predicate`]（与子代理看门狗、TUI 巡检同一份文本）。
#[must_use]
pub fn watchdog_decision(
    now: Instant,
    run_start: Instant,
    last_activity: Instant,
    idle: Duration,
    wall: Duration,
    in_tool_grace: bool,
) -> StallDecision {
    if !wall.is_zero() {
        let elapsed = now.saturating_duration_since(run_start);
        if elapsed >= wall {
            return StallDecision::Wall {
                secs: elapsed.as_secs(),
            };
        }
    }
    let idle_secs = idle.as_secs();
    if !idle.is_zero() && crate::run::idle_predicate(now, last_activity, idle_secs, in_tool_grace) {
        return StallDecision::Idle {
            secs: now.saturating_duration_since(last_activity).as_secs(),
        };
    }
    StallDecision::None
}

/// **一次尝试的出口兜底**：跟踪 `Finished`、捕获 panic、出口按 [`finished_backfill`]
/// 补发终态帧，并按 `effective_model` 恰派发一次 `EffectiveModel`。
///
/// 从 `cli::tui_session` **下沉**而来（S4）：三面共用同一个入口后，`-p` 与 daemon
/// 也获得「runner 线程 panic 不得让 `Finished` 永远不到达」这条兜底
/// （旧实现只有 TUI 有；`-p` 的 panic 会静默退出、无终态帧）。
pub fn run_round_with_backfill(
    round: impl FnOnce(&mut dyn FnMut(&RunEvent)) -> Result<RunOnceOutcome, String>,
    on_event_raw: &mut dyn FnMut(&RunEvent),
) -> Result<RunOnceOutcome, String> {
    use std::cell::Cell;
    let got_finished = Cell::new(false);
    let mut wrapped = |ev: &RunEvent| {
        if matches!(ev, RunEvent::Finished(_)) {
            got_finished.set(true);
        }
        on_event_raw(ev);
    };
    // `AssertUnwindSafe`：被捕获的 `&mut wrapped` 与 `Cell` 在 panic 跨越点无别名/毒化风险，
    // 且出口只读 `got_finished`、随后仍按原顺序调用 `wrapped`。
    let r = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| round(&mut wrapped))) {
        Ok(r) => r,
        Err(p) => Err(soxbot_core::i18n::Key::TuiPanicContained
            .render(soxbot_core::i18n::Lang::Zh, &[&panic_text(&*p)])),
    };
    if let Some(ev) = finished_backfill(got_finished.get(), &r) {
        wrapped(&ev);
    }
    // `intent-cache-echo` S2：生效模型回显恰一次（三终态都派；`Err`/空串 ⇒ 不派）。
    if let Ok(o) = &r
        && !o.effective_model.is_empty()
    {
        wrapped(&RunEvent::EffectiveModel {
            model: o.effective_model.clone(),
        });
    }
    r
}

/// panic 载荷 → 可读文案（`&str` / `String` / 其它）。
fn panic_text(p: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = p.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = p.downcast_ref::<String>() {
        s.clone()
    } else {
        soxbot_core::i18n::Key::TuiPanicUnknown
            .get(soxbot_core::i18n::Lang::Zh)
            .to_string()
    }
}

/// `Finished` 兜底：返回应补发的终态帧（`None` = 已有 `Finished` 不补）。
///
/// 规则：`Ok(ok)` = 不补（正常链已发 `Succeeded`）；`Ok(!ok)` = 补 `Failed`；
/// `Err` = 补 `Failed(reason)`。
#[must_use]
pub fn finished_backfill(
    got_finished: bool,
    r: &Result<RunOnceOutcome, String>,
) -> Option<RunEvent> {
    use soxbot_core::agent::RunOutcome;
    if got_finished {
        return None;
    }
    let outcome = match r {
        Ok(o) if o.ok => RunOutcome::Succeeded,
        Ok(_) => RunOutcome::Failed(
            soxbot_core::i18n::Key::TuiPreFail
                .get(soxbot_core::i18n::Lang::Zh)
                .into(),
        ),
        Err(e) => RunOutcome::Failed(e.clone()),
    };
    Some(RunEvent::Finished(outcome))
}

/// **三面共用的运行级守护薄入口**。
///
/// `round` 的签名是 `FnMut(&mut dyn FnMut(&RunEvent), &AtomicBool)`：第二个参数是
/// **本次尝试的取消位**（看门狗与业主取消都汇聚到它）——调用方必须把它透传给
/// 执行核（`run_once*` 的 `cancel` 参数），否则看门狗判死不会生效。
///
/// `user_cancel` 是调用方持有的业主取消位（Esc / `/cancel` / RPC cancel）。
///
/// 返回最后一次尝试的结果（成功即成功；耗尽 ⇒ 诚实失败/取消的原始结果）。
pub fn run_with_guardian<F>(
    idle_timeout_secs: u64,
    max_wall_secs: u64,
    user_cancel: &AtomicBool,
    ledger: &mut soxbot_core::agent::GuardianLedger,
    round: F,
    on_event: &mut dyn FnMut(&RunEvent),
) -> Result<RunOnceOutcome, String>
where
    F: FnMut(&mut dyn FnMut(&RunEvent), &AtomicBool) -> Result<RunOnceOutcome, String>,
{
    run_with_guardian_sleep(
        idle_timeout_secs,
        max_wall_secs,
        user_cancel,
        ledger,
        round,
        on_event,
        &|secs| std::thread::sleep(Duration::from_secs(secs)),
    )
}

/// [`run_with_guardian`] 的退避休眠注入版（可测性：单测传 no-op 避免真睡 2/4/8s）。
pub fn run_with_guardian_sleep<F>(
    idle_timeout_secs: u64,
    max_wall_secs: u64,
    user_cancel: &AtomicBool,
    ledger: &mut soxbot_core::agent::GuardianLedger,
    mut round: F,
    on_event: &mut dyn FnMut(&RunEvent),
    sleep: &dyn Fn(u64),
) -> Result<RunOnceOutcome, String>
where
    F: FnMut(&mut dyn FnMut(&RunEvent), &AtomicBool) -> Result<RunOnceOutcome, String>,
{
    let idle = Duration::from_secs(idle_timeout_secs);
    let wall = Duration::from_secs(max_wall_secs);
    let run_start = Instant::now();
    loop {
        // ── 每次尝试一份看门狗状态 ──
        let attempt_cancel = Arc::new(AtomicBool::new(false));
        let stall = Arc::new(AtomicBool::new(false));
        let wall_hit = Arc::new(AtomicBool::new(false));
        let activity = Arc::new(Mutex::new(Instant::now()));
        let grace = Arc::new(Mutex::new(Option::<Instant>::None));
        let done = Arc::new(AtomicBool::new(false));
        let mut captured: Option<StopReason> = None;

        let r = {
            let wd_cancel = Arc::clone(&attempt_cancel);
            let wd_stall = Arc::clone(&stall);
            let wd_wall = Arc::clone(&wall_hit);
            let wd_activity = Arc::clone(&activity);
            let wd_grace = Arc::clone(&grace);
            let wd_done = Arc::clone(&done);
            std::thread::scope(|s| {
                s.spawn(move || {
                    while !wd_done.load(Ordering::Relaxed) {
                        // ① 业主取消镜像（低延迟；业主按 Esc 必须能立刻传到执行核）。
                        if user_cancel.load(Ordering::SeqCst) {
                            wd_cancel.store(true, Ordering::SeqCst);
                        }
                        let now = Instant::now();
                        let in_grace = wd_grace
                            .lock()
                            .ok()
                            .and_then(|g| *g)
                            .is_some_and(|until| now < until);
                        let last = wd_activity
                            .lock()
                            .map(|t| *t)
                            .unwrap_or_else(|_| Instant::now());
                        match watchdog_decision(now, run_start, last, idle, wall, in_grace) {
                            StallDecision::None => {}
                            StallDecision::Idle { .. } => {
                                // **认领条件**：取消位此刻还没被置起（业主先按 Esc ⇒
                                // 我们不认领，那次取消仍按 `Aborted` 处理、不续跑）。
                                if !wd_cancel.load(Ordering::SeqCst) {
                                    wd_stall.store(true, Ordering::SeqCst);
                                    wd_cancel.store(true, Ordering::SeqCst);
                                }
                            }
                            StallDecision::Wall { .. } => {
                                if !wd_cancel.load(Ordering::SeqCst) {
                                    wd_wall.store(true, Ordering::SeqCst);
                                    wd_cancel.store(true, Ordering::SeqCst);
                                }
                            }
                        }
                        std::thread::sleep(WATCHDOG_POLL);
                    }
                });
                // 事件旁路：任意事件 = 有进展；长工具开/关宽限窗（与子代理看门狗同口径）。
                let ev_activity = Arc::clone(&activity);
                let ev_grace = Arc::clone(&grace);
                let mut spy = |ev: &RunEvent| {
                    if let Ok(mut t) = ev_activity.lock() {
                        *t = Instant::now();
                    }
                    match ev {
                        RunEvent::ToolStarted { args, .. } => {
                            if let Some(secs) = crate::run::tool_timeout_secs(args)
                                && let Ok(mut g) = ev_grace.lock()
                            {
                                *g = Some(Instant::now() + Duration::from_secs(secs));
                            }
                        }
                        RunEvent::ToolFinished { .. } => {
                            if let Ok(mut g) = ev_grace.lock() {
                                *g = None;
                            }
                        }
                        RunEvent::StopReason { reason } => captured = Some(*reason),
                        _ => {}
                    }
                    on_event(ev);
                };
                let r = run_round_with_backfill(|ev_cb| round(ev_cb, &attempt_cancel), &mut spy);
                done.store(true, Ordering::Relaxed);
                r
            })
        };

        // ── 判死结论的呈现（先告知，再决策——禁止静默，ADR-018）──
        let wall_claimed = wall_hit.load(Ordering::SeqCst);
        let stall_claimed = stall.load(Ordering::SeqCst);
        if wall_claimed {
            on_event(&RunEvent::RunStallDetected {
                axis: soxbot_core::agent::StallAxis::Wall,
                secs: run_start.elapsed().as_secs(),
            });
            // 墙钟预算耗尽 ⇒ **不续跑**（预算已用完，续跑必然立刻再超）⇒ 诚实返回。
            return r;
        }
        if stall_claimed {
            on_event(&RunEvent::RunStallDetected {
                axis: soxbot_core::agent::StallAxis::Idle,
                secs: idle.as_secs(),
            });
        }

        // ── 交给守护账本的终局：判死认领过 ⇒ 映射成 Error（可续跑）──
        let raw = captured.unwrap_or(match &r {
            Ok(o) if o.ok => StopReason::Completed,
            _ => StopReason::Error,
        });
        let stop = if stall_claimed {
            StopReason::Error
        } else {
            raw
        };

        match ledger.decide(stop) {
            GuardianDecision::None => return r,
            GuardianDecision::Restart { attempt } => {
                let backoff = restart_backoff_secs(attempt);
                ledger.apply(&GuardianDecision::Restart { attempt });
                on_event(&RunEvent::GuardianRestart {
                    attempt,
                    backoff_secs: backoff,
                });
                sleep(backoff);
            }
            GuardianDecision::SwitchFallback { from, to } => {
                // fallback 链切换由调用方在安全点执行（本层只持账本、不碰模型配置）——
                // 无链可切 ⇒ 记一次「当作已切」推进游标，让下一次决策落到 Pause。
                ledger.apply(&GuardianDecision::SwitchFallback { from, to });
                on_event(&RunEvent::GuardianRestart {
                    attempt: 0,
                    backoff_secs: 0,
                });
            }
            GuardianDecision::Pause => {
                ledger.apply(&GuardianDecision::Pause);
                // **S4**：旧实现这里只是 `return`——事件流里什么都没有，业主看到的是
                // 「跑着跑着停了」，分不清是暂停还是挂死。现在如实告知。
                on_event(&RunEvent::GuardianPaused {
                    attempts: ledger.used_restarts,
                });
                return r;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soxbot_core::agent::{GuardianLedger, MAX_RESTARTS, RunOutcome};

    fn outcome(ok: bool) -> RunOnceOutcome {
        RunOnceOutcome {
            contract: String::new(),
            model_text: String::new(),
            ok,
            session_id: String::new(),
            compact_cost_tokens: 0,
            effective_model: String::new(),
        }
    }

    /// **S4 验收①**：看门狗判据矩阵——无进展 / 墙钟 / 宽限窗 / 两轴都关。
    #[test]
    fn watchdog_decision_matrix() {
        let base = Instant::now();
        let idle = Duration::from_secs(300);
        let wall = Duration::from_secs(3600);
        let at = |secs: u64| base + Duration::from_secs(secs);

        // 未到阈值 ⇒ None
        assert_eq!(
            watchdog_decision(at(299), base, base, idle, wall, false),
            StallDecision::None
        );
        // 到无进展阈值 ⇒ Idle
        assert_eq!(
            watchdog_decision(at(300), base, base, idle, wall, false),
            StallDecision::Idle { secs: 300 }
        );
        // 宽限窗内（长工具在跑）⇒ 不判无进展
        assert_eq!(
            watchdog_decision(at(300), base, base, idle, wall, true),
            StallDecision::None
        );
        // 墙钟到点 ⇒ Wall（且优先于 idle：更硬的原因先讲）
        assert_eq!(
            watchdog_decision(at(3600), base, base, idle, wall, false),
            StallDecision::Wall { secs: 3600 }
        );
        // 两轴都关（0）⇒ 永不判死
        assert_eq!(
            watchdog_decision(
                at(999_999),
                base,
                base,
                Duration::ZERO,
                Duration::ZERO,
                false
            ),
            StallDecision::None
        );
    }

    /// 一个「一直卡着直到被取消」的 round：模拟流不结束的模型调用。
    fn stalling_round(
        calls: &std::cell::Cell<u32>,
        emit: bool,
    ) -> impl FnMut(&mut dyn FnMut(&RunEvent), &AtomicBool) -> Result<RunOnceOutcome, String> + '_
    {
        move |on_event, cancel| {
            calls.set(calls.get() + 1);
            let t0 = Instant::now();
            while !cancel.load(Ordering::SeqCst) && t0.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(5));
            }
            if emit {
                on_event(&RunEvent::StopReason {
                    reason: StopReason::Aborted,
                });
                on_event(&RunEvent::Finished(RunOutcome::Cancelled));
            }
            Ok(outcome(false))
        }
    }

    /// **S4 验收②**：卡住 → 判死 → 取消 → 续跑（事件序列证明可达）。
    #[test]
    fn stall_is_detected_cancelled_and_restarted() {
        let calls = std::cell::Cell::new(0u32);
        let seen: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
        let mut ledger = GuardianLedger::new(Vec::new());
        let user_cancel = AtomicBool::new(false);

        // 第 1 次尝试：卡住（不响应，靠看门狗取消）；第 2 次：直接成功。
        let mut round = |on_event: &mut dyn FnMut(&RunEvent), cancel: &AtomicBool| {
            calls.set(calls.get() + 1);
            if calls.get() == 1 {
                let t0 = Instant::now();
                while !cancel.load(Ordering::SeqCst) && t0.elapsed() < Duration::from_secs(10) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                on_event(&RunEvent::StopReason {
                    reason: StopReason::Aborted,
                });
                on_event(&RunEvent::Finished(RunOutcome::Cancelled));
                Ok(outcome(false))
            } else {
                on_event(&RunEvent::StopReason {
                    reason: StopReason::Completed,
                });
                on_event(&RunEvent::Finished(RunOutcome::Succeeded));
                Ok(outcome(true))
            }
        };

        let r = run_with_guardian_sleep(
            // 无进展阈值压到「毫秒级可测」——用 1s 会真的睡 1s。
            1,
            0,
            &user_cancel,
            &mut ledger,
            &mut round,
            &mut |ev| seen.borrow_mut().push(format!("{ev:?}")),
            &|_| {},
        );
        assert!(r.is_ok(), "第二轮成功 ⇒ 结果 ok");
        assert_eq!(calls.get(), 2, "判死 ⇒ 取消 ⇒ 续跑一次");
        let evs = seen.borrow();
        assert!(
            evs.iter().any(|s| s.contains("RunStallDetected")),
            "判死必须派事件（禁止静默）：{evs:?}"
        );
        assert!(
            evs.iter().any(|s| s.contains("GuardianRestart")),
            "续跑必须派事件（禁止静默）：{evs:?}"
        );
        assert_eq!(ledger.used_restarts, 1, "账本记 1 次续跑");
    }

    /// **S4 验收②b**：墙钟预算到点 ⇒ 取消且**不续跑**（预算已耗尽）。
    #[test]
    fn wall_budget_cancels_without_restart() {
        let calls = std::cell::Cell::new(0u32);
        let seen: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
        let mut ledger = GuardianLedger::new(Vec::new());
        let user_cancel = AtomicBool::new(false);
        let mut round = stalling_round(&calls, true);

        let _ = run_with_guardian_sleep(
            0, // idle 关
            1, // 墙钟 1s
            &user_cancel,
            &mut ledger,
            &mut round,
            &mut |ev| seen.borrow_mut().push(format!("{ev:?}")),
            &|_| {},
        );
        assert_eq!(calls.get(), 1, "墙钟到点不得续跑");
        assert_eq!(ledger.used_restarts, 0, "账本未记续跑");
        let evs = seen.borrow();
        assert!(
            evs.iter().any(|s| s.contains("Wall")),
            "须告知是墙钟轴判死：{evs:?}"
        );
        assert!(
            !evs.iter().any(|s| s.contains("GuardianRestart")),
            "不得派续跑事件：{evs:?}"
        );
    }

    /// **S4 验收③**：续跑用尽 ⇒ **诚实暂停**（派 `GuardianPaused`，不是静默 return）。
    #[test]
    fn exhausted_restarts_pause_loudly() {
        let calls = std::cell::Cell::new(0u32);
        let seen: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
        let mut ledger = GuardianLedger::new(Vec::new());
        let user_cancel = AtomicBool::new(false);
        let mut round = stalling_round(&calls, true);

        let _ = run_with_guardian_sleep(
            1,
            0,
            &user_cancel,
            &mut ledger,
            &mut round,
            &mut |ev| seen.borrow_mut().push(format!("{ev:?}")),
            &|_| {},
        );
        assert_eq!(
            calls.get(),
            MAX_RESTARTS + 1,
            "首次 + {} 次续跑",
            MAX_RESTARTS
        );
        let evs = seen.borrow();
        assert!(
            evs.iter().any(|s| s.contains("GuardianPaused")),
            "耗尽必须诚实告知（旧实现静默 return）：{evs:?}"
        );
    }

    /// 业主取消（`user_cancel`）⇒ **不得续跑**（重试违背意图）。
    #[test]
    fn user_cancel_is_not_restarted() {
        let calls = std::cell::Cell::new(0u32);
        let seen: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
        let mut ledger = GuardianLedger::new(Vec::new());
        let user_cancel = AtomicBool::new(true); // 业主已按 Esc
        let mut round = |on_event: &mut dyn FnMut(&RunEvent), cancel: &AtomicBool| {
            calls.set(calls.get() + 1);
            let t0 = Instant::now();
            while !cancel.load(Ordering::SeqCst) && t0.elapsed() < Duration::from_secs(2) {
                std::thread::sleep(Duration::from_millis(5));
            }
            on_event(&RunEvent::StopReason {
                reason: StopReason::Aborted,
            });
            on_event(&RunEvent::Finished(RunOutcome::Cancelled));
            Ok(outcome(false))
        };
        let _ = run_with_guardian_sleep(
            0,
            0,
            &user_cancel,
            &mut ledger,
            &mut round,
            &mut |ev| seen.borrow_mut().push(format!("{ev:?}")),
            &|_| {},
        );
        assert_eq!(calls.get(), 1, "业主取消不得续跑");
        assert_eq!(ledger.used_restarts, 0);
    }
}
