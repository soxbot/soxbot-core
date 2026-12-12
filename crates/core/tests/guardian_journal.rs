//! S4 守护账本 journal 往返集成测试（agent-autonomy-loop）。
//!
//! **TC（台账）**：中断注入 → 续跑恢复 → 状态与 journal 一致。
//!
//! 证明链：`GuardianLedger` 每次决策落 `SessionStore::append_event("guardian", …)`
//! → 模拟进程中断（丢弃内存账本，仅 journal 在盘）→ 从 journal 末条 `guardian`
//! 事件恢复账本 → 断言与中断前**逐字段一致**，且后续决策连续。

use soxbot_core::agent::{GuardianDecision, GuardianLedger, StopReason};
use soxbot_core::session::{SessionJournal, SessionStore};

const GUARDIAN_KIND: &str = "guardian";

fn tmp() -> tempfile::TempDir {
    tempfile::tempdir().expect("tempdir")
}

/// 从 journal 末条 `guardian` 事件恢复账本（无事件 ⇒ 全新账本，空链）。
fn restore_from_journal(journal: &SessionJournal) -> GuardianLedger {
    journal
        .events()
        .iter()
        .filter(|e| e.kind == GUARDIAN_KIND)
        .next_back()
        .map(|e| GuardianLedger::from_event_payload(&e.payload))
        .unwrap_or_default()
}

/// 模拟一个 Run 周期：决策 → 落账 → journal 追加 `guardian` 事件（生产同款入口）。
fn run_cycle(
    store: &SessionStore,
    session_id: &str,
    ledger: &mut GuardianLedger,
    stop: StopReason,
) -> GuardianDecision {
    let decision = ledger.decide(stop);
    ledger.apply(&decision);
    store
        .append_event(session_id, GUARDIAN_KIND, ledger.to_event_payload())
        .expect("guardian event 落盘");
    decision
}

#[test]
fn s4_ledger_restores_from_journal_after_interruption() {
    let dir = tmp();
    let store = SessionStore::open(dir.path(), None).expect("store");
    let session = store.create_session("s4").expect("session");

    let mut ledger = GuardianLedger::new(vec!["main".into(), "cheap".into()]);
    // 两次失败续跑（账本used_restarts=2）。
    assert_eq!(
        run_cycle(&store, &session.id, &mut ledger, StopReason::Error),
        GuardianDecision::Restart { attempt: 1 }
    );
    assert_eq!(
        run_cycle(&store, &session.id, &mut ledger, StopReason::Error),
        GuardianDecision::Restart { attempt: 2 }
    );

    // 中断注入：内存账本丢弃，只靠 journal 恢复。
    let journal = SessionJournal::open(store.journal_path(&session.id)).expect("重放");
    let restored = restore_from_journal(&journal);
    assert_eq!(restored, ledger, "恢复账本必须与中断前逐字段一致");
    // 决策连续性：恢复后是第 3 次续跑，不是从 1 重新计数。
    assert_eq!(
        restored.decide(StopReason::Error),
        GuardianDecision::Restart { attempt: 3 }
    );
    // profile 游标与链一致。
    assert_eq!(restored.current_profile(), Some("main"));
    assert_eq!(restored.profile_cursor, 0);
}

#[test]
fn s4_switch_fallback_recorded_in_journal_and_resumes_on_new_profile() {
    let dir = tmp();
    let store = SessionStore::open(dir.path(), None).expect("store");
    let session = store.create_session("s4-switch").expect("session");

    let mut ledger = GuardianLedger::new(vec!["main".into(), "cheap".into()]);
    // 走满 3 次续跑 → 第 4 次失败切 fallback。
    for _ in 0..soxbot_core::agent::MAX_RESTARTS {
        run_cycle(&store, &session.id, &mut ledger, StopReason::Error);
    }
    assert_eq!(
        run_cycle(&store, &session.id, &mut ledger, StopReason::Error),
        GuardianDecision::SwitchFallback {
            from: "main".into(),
            to: "cheap".into()
        }
    );
    assert_eq!(ledger.current_profile(), Some("cheap"));

    // 中断 → 从 journal 恢复：切到的 profile 与清零的续跑计数都在。
    let journal = SessionJournal::open(store.journal_path(&session.id)).expect("重放");
    let restored = restore_from_journal(&journal);
    assert_eq!(restored, ledger);
    assert_eq!(restored.current_profile(), Some("cheap"));
    assert_eq!(restored.used_restarts, 0);
}
