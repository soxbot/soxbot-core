//! #229 T11：Epic 收口负例面（AC-7 / AC-9 / AC-10）。
//!
//! 集中钉住五类**负例**（每条都断言「拒绝」而不是「通过」）：
//!
//! 1. **跨 Project 泄漏**：知识路径、记忆主题、Session 归属三者各一条；
//! 2. **越权策略**：具体层不能放宽全局的严（审批取最严）；工具 deny 并集、allow 交集；
//!    Child Session 不能改 Thread 主状态；
//! 3. **坏迁移**：旧会话迁移失败项不吞掉（`requires_rollback`）、空 id 被拒；
//! 4. **孤儿任务**：等待无超时 ⇒ 孤儿；超时 ⇒ FailThread / Escalate；
//! 5. **重复 Wake**：同 id 重复注册被拒；事件重复投递只唤醒一次。
//!
//! 这些判据在各模块的单元测试里也有；本文件把它们**集中**在一处，作为 Epic 收口时
//! 一眼可读的负例清单（T11 的验收口径）。

use soxbot_core::project::*;

// ── 1. 跨 Project 泄漏 ──────────────────────────────────────────────────────

/// 知识边界：别家声明的路径 ⇒ CrossProject 指名归属；未声明 ⇒ NotDeclared。
#[test]
fn tc_ac9_cross_project_knowledge_leak_is_denied() {
    let mut reg = ProjectRegistry::new();
    reg.register(
        ProjectSpec::new(
            "proj-a",
            "/w/a",
            vec!["AGENTS.md".into()],
            vec!["docs/only-a.md".into()],
        )
        .expect("spec a"),
    )
    .expect("register a");
    reg.register(ProjectSpec::new("proj-b", "/w/b", vec![], vec![]).expect("spec b"))
        .expect("register b");

    // 别家声明过的知识 ⇒ 指名归属（不泄漏内容）。
    assert_eq!(
        reg.resolve("proj-b", ContextSourceKind::ProjectKnowledge, "docs/only-a.md"),
        Err(KnowledgeDenial::CrossProject {
            owner: "proj-a".into()
        })
    );
    // 没声明的路径（哪怕在 Workspace 里）⇒ NotDeclared。
    assert_eq!(
        reg.resolve("proj-b", ContextSourceKind::ProjectKnowledge, "README.md"),
        Err(KnowledgeDenial::NotDeclared)
    );
}

/// 记忆边界：读别家主题 ⇒ CrossProject 指名归属；列目录只列本 Project。
#[test]
fn tc_ac9_cross_project_memory_leak_is_denied() {
    let limits = MemoryLimits::default();
    let mut store = MemoryStore::new();
    // 两个 Project 各有自己的主题（两边都存在 ⇒ 「看不到别家」不是恒真断言）。
    for (project, topic, body) in [
        ("proj-a", "system/secret.md", "secret body"),
        ("proj-b", "system/own.md", "own body"),
    ] {
        let mut w = MemoryWrite::new(
            project,
            topic,
            "Note",
            "read when auditing",
            body,
            MemoryOrigin::UserStatement,
        );
        w.if_version = IfVersion::New;
        store.write(&w, &limits).expect("write");
    }

    // b 读只有 a 有的主题 ⇒ CrossProject 指名 a。
    assert_eq!(
        store.read("proj-b", "system/secret.md"),
        Err(MemoryError::CrossProject {
            owner: "proj-a".into()
        })
    );
    // b 读自己的 ⇒ 正常返回（隔离不是「谁都读不到」）。
    assert_eq!(
        store.read("proj-b", "system/own.md").expect("own").content,
        "own body"
    );
    // 列目录：b 只看到自己的（`topics` 里没有 a 的主题）。
    assert_eq!(store.topics("proj-b"), vec!["system/own.md"]);
    let b_items = store.list("proj-b", None, true);
    assert_eq!(b_items.len(), 1, "只列本 Project");
    assert_eq!(b_items[0].topic, "system/own.md");
    assert!(!store.topics("proj-b").contains(&"system/secret.md"), "看不到别家");
}

/// 归属边界：读别家 Session ⇒ CrossProject；未归属 Session 不属于任何 Project。
#[test]
fn tc_ac9_cross_project_session_binding_leak_is_denied() {
    let mut reg = BindingRegistry::new();
    reg.bind(
        SessionBinding::bound("s-a", "proj-a", Some("t1"), SessionRole::Primary).expect("bind a"),
    )
    .expect("bind");
    // 别家也有一条（否则「看不到别家」是恒真断言）。
    reg.bind(
        SessionBinding::bound("s-b", "proj-b", Some("t2"), SessionRole::Primary).expect("bind b"),
    )
    .expect("bind b");
    reg.bind(
        SessionBinding::unassigned("legacy-1", SessionRole::Primary).expect("unassigned"),
    )
    .expect("bind legacy");

    assert_eq!(
        reg.read_for_project("s-a", "proj-b"),
        Err(BindingError::CrossProject {
            owner: "proj-a".into()
        })
    );
    assert_eq!(
        reg.read_for_project("legacy-1", "proj-a"),
        Err(BindingError::UnassignedSession("legacy-1".into()))
    );
    // 作用域：各看各的（两边都有条目 ⇒ 非恒真）。
    assert_eq!(reg.sessions_of("proj-a"), vec!["s-a"]);
    assert_eq!(reg.sessions_of("proj-b"), vec!["s-b"]);
    assert!(!reg.sessions_of("proj-a").contains(&"s-b"), "看不到别家");
    assert_eq!(reg.unassigned(), vec!["legacy-1"]);
    // 跨 Project 改绑被拒（不静默改归属）。
    assert_eq!(
        reg.bind(
            SessionBinding::bound("s-a", "proj-b", None, SessionRole::Primary).expect("bind b")
        ),
        Err(BindingError::CrossProject {
            owner: "proj-a".into()
        })
    );
}

// ── 2. 越权策略 ─────────────────────────────────────────────────────────────

/// 具体层不能放宽全局的严：Session 想 Interactive ⇒ 仍 Strict。
#[test]
fn tc_ac9_policy_override_cannot_loosen_approval() {
    let stack = PolicyStack {
        global: PolicyOverride {
            approval: Some(ApprovalPolicy::Strict),
            ..PolicyOverride::default()
        },
        session: PolicyOverride {
            approval: Some(ApprovalPolicy::Interactive),
            ..PolicyOverride::default()
        },
        ..PolicyStack::default()
    };
    let eff = resolve_policy(&stack);
    let (approval, layer) = eff.approval.expect("approval");
    assert_eq!(approval, ApprovalPolicy::Strict, "放宽被拒");
    assert_eq!(layer, PolicyLayer::Global, "来源仍是设下最严的层");
}

/// 工具策略：任何一层的 deny 都生效；两层 allow 取交集（更窄）。
#[test]
fn tc_ac9_tool_policy_deny_wins_and_allow_intersects() {
    let stack = PolicyStack {
        global: PolicyOverride {
            tools: Some(ToolPolicy::new(
                vec!["bash".into(), "fs_read".into(), "fs_write".into()],
                vec![],
            )),
            ..PolicyOverride::default()
        },
        project: PolicyOverride {
            tools: Some(ToolPolicy::new(vec![], vec!["bash".into()])),
            ..PolicyOverride::default()
        },
        thread: PolicyOverride {
            tools: Some(ToolPolicy::new(vec!["fs_read".into()], vec![])),
            ..PolicyOverride::default()
        },
        ..PolicyStack::default()
    };
    let eff = resolve_policy(&stack);
    assert!(!eff.tools.is_allowed("bash"), "project 层 deny 生效");
    assert!(!eff.tools.is_allowed("fs_write"), "thread 层 allow 交集排除");
    assert!(eff.tools.is_allowed("fs_read"));
    assert_eq!(
        eff.tools_from,
        vec![PolicyLayer::Global, PolicyLayer::Project, PolicyLayer::Thread]
    );
}

/// Child Session 不能改 Thread 主状态；同一 Thread 至多一个 active Primary。
#[test]
fn tc_ac9_child_cannot_mutate_and_primary_is_exclusive() {
    let mut reg = BindingRegistry::new();
    reg.bind(
        SessionBinding::bound("s-primary", "proj-a", Some("t1"), SessionRole::Primary)
            .expect("primary"),
    )
    .expect("bind");
    reg.bind(
        SessionBinding::bound("s-child", "proj-a", Some("t1"), SessionRole::Child).expect("child"),
    )
    .expect("bind child");

    assert_eq!(
        reg.assert_can_mutate_thread("s-child", "complete thread"),
        Err(BindingError::ChildCannotMutate("complete thread".into()))
    );
    assert_eq!(
        reg.bind(
            SessionBinding::bound("s-primary-2", "proj-a", Some("t1"), SessionRole::Primary)
                .expect("primary 2")
        ),
        Err(BindingError::PrimaryAlreadyActive {
            thread_id: "t1".into(),
            holder: "s-primary".into()
        })
    );
    // Child 不能 fork 出 Primary（只有 Primary 能开启新世代）。
    assert_eq!(
        reg.fork("s-child", "s-grand", SessionRole::Primary),
        Err(BindingError::RoleNotAllowed(
            "fork a primary session from a child".into()
        ))
    );
}

// ── 3. 坏迁移 ───────────────────────────────────────────────────────────────

/// 旧会话迁移：失败项不吞掉 ⇒ requires_rollback；空 id 是失败项；不猜 Project。
#[test]
fn tc_ac9_bad_migration_requires_rollback_and_never_guesses_project() {
    let batch = migrate_legacy_batch(&[
        LegacySession {
            session_id: "sess-ok".into(),
            cwd: Some("/w/a".into()),
            model_provider: Some("anthropic".into()),
            model_name: Some("opus".into()),
        },
        LegacySession {
            session_id: "  ".into(),
            cwd: None,
            model_provider: None,
            model_name: None,
        },
    ]);
    assert!(!batch.all_ok());
    assert!(batch.requires_rollback(), "有失败项 ⇒ 调用方须保留原数据");
    assert_eq!(batch.migrated.len(), 1);
    assert_eq!(batch.failed.len(), 1);
    assert_eq!(batch.failed[0].1, BindingError::EmptyField("session_id"));

    // 迁移成功的那条：project_id 必须是 None（cwd 存在也不据此猜 Project）。
    let migrated = &batch.migrated[0];
    assert_eq!(migrated.binding.project_id, None);
    assert_eq!(migrated.binding.thread_id, None);
    // 模型选择不丢。
    assert_eq!(
        migrated.session_policy.model.as_ref().map(|m| m.model.as_str()),
        Some("opus")
    );
}

// ── 4. 孤儿任务 ─────────────────────────────────────────────────────────────

/// 等待守卫：无超时 ⇒ 孤儿；超时按等待条件分派（等用户 ⇒ Escalate，等 Wake ⇒ FailThread）。
#[test]
fn tc_ac4_orphan_and_expired_waits_are_never_silent() {
    use soxbot_core::project::WaitCondition;

    // 无等待记录 ⇒ 孤儿（不允许静默停留）。
    assert_eq!(
        sweep_wait(None, 1_000),
        SweepAction::Orphaned("<unknown>".into())
    );

    // 等用户超时 ⇒ Escalate（升级通知，不直接 fail）。
    let user_wait = ThreadWait::new(
        "t-user",
        WaitCondition::User {
            question: "which model?".into(),
        },
        1_000,
        500,
    )
    .expect("wait");
    assert_eq!(
        sweep_wait(Some(&user_wait), 2_000),
        SweepAction::Escalate("t-user".into())
    );

    // 等 Wake 超时 ⇒ FailThread（不得静默停留）。
    let wake_wait = ThreadWait::new(
        "t-wake",
        WaitCondition::Wake(WakeKind::TimeLimit),
        1_000,
        500,
    )
    .expect("wait");
    assert_eq!(
        sweep_wait(Some(&wake_wait), 2_000),
        SweepAction::FailThread("t-wake".into())
    );

    // 未到期的等待 ⇒ Healthy。
    let healthy = ThreadWait::new(
        "t-ok",
        WaitCondition::Wake(WakeKind::CatchUp),
        10_000,
        500,
    )
    .expect("wait");
    assert_eq!(sweep_wait(Some(&healthy), 2_000), SweepAction::Healthy);
}

// ── 5. 重复 Wake ────────────────────────────────────────────────────────────

/// Wake 去重：同 id 重复注册被拒；事件重复投递只唤醒一次。
#[test]
fn tc_ac5_duplicate_wake_and_event_delivery_are_deduplicated() {
    // Wake 记录：同 id 注册两次 ⇒ DuplicateWake。
    let mut registry = WakeRegistry::new();
    let wake = WakeRecord::new(
        "w-1",
        "t-1",
        WakeKind::TimeLimit,
        10_000,
        1_000,
        None,
        3,
    )
    .expect("wake");
    registry.insert(wake.clone()).expect("first");
    assert_eq!(
        registry.insert(wake),
        Err(WakeError::DuplicateWake("w-1".into()))
    );

    // 事件投递：同一 (event_id, thread_id) 第二次 ⇒ 不再唤醒。
    let mut dispatcher = EventDispatcher::new();
    dispatcher.subscribe(
        EventSubscription::new("t-1", "pr.activity", 100_000, 1_000).expect("sub"),
    );
    let event = ProjectEvent {
        event_id: "ev-1".into(),
        topic: "pr.activity".into(),
        provenance: Provenance {
            source_kind: SourceKind::ToolOutput,
            source_id: "ci-run-1".into(),
            source_version: None,
            captured_at_ms: 2_000,
        },
        occurred_at_ms: 2_000,
    };
    let first = dispatcher.dispatch(&event);
    assert_eq!(
        first,
        vec![EventDelivery::Wake {
            thread_id: "t-1".into(),
            topic: "pr.activity".into()
        }],
        "首次投递唤醒"
    );
    // 第二次同 (event_id, thread_id) ⇒ Duplicate（不重复唤醒）。
    let second = dispatcher.dispatch(&event);
    assert_eq!(
        second,
        vec![EventDelivery::Duplicate],
        "同 (event_id, thread_id) 不重复唤醒"
    );
}

/// 通知去重：同一个 (thread, kind) 不重复汇报（AC-6「不重复已报」）。
#[test]
fn tc_ac6_notification_is_not_repeated() {
    let mut ledger = ReportLedger::new();
    assert!(ledger.record("t-1", NotificationKind::Finished));
    assert!(!ledger.record("t-1", NotificationKind::Finished), "同一事实不重复报");
    assert!(ledger.contains("t-1", NotificationKind::Finished));
    // 不同 kind 是不同事实 ⇒ 各自可报。
    assert!(ledger.record("t-1", NotificationKind::Failed));
}

/// 记忆 OCC：版本冲突不静默覆盖（AC-7）；冲突后按三岔决定重试 / 已应用 / disputed。
#[test]
fn tc_ac7_memory_occ_never_silently_overwrites() {
    let limits = MemoryLimits::default();
    let mut store = MemoryStore::new();
    let mut w = MemoryWrite::new(
        "proj-a",
        "system/retry.md",
        "Retry",
        "read when touching retry",
        "v1",
        MemoryOrigin::UserStatement,
    );
    w.if_version = IfVersion::New;
    let created = store.write(&w, &limits).expect("create");

    // 用错令牌写 ⇒ VersionConflict，原内容不动。
    let mut stale = w.clone();
    stale.content = "v2-attempt".into();
    stale.if_version = IfVersion::Token("000000000000".into());
    assert_eq!(
        store.write(&stale, &limits),
        Err(MemoryError::VersionConflict {
            expected: "000000000000".into(),
            actual: created.version.clone()
        })
    );
    assert_eq!(
        store.read("proj-a", "system/retry.md").expect("read").content,
        "v1",
        "冲突不得静默覆盖"
    );

    // 语义冲突 ⇒ Disputed（交 Coordinator / 用户，不静默合并）。
    let latest = store.read("proj-a", "system/retry.md").expect("read").clone();
    assert_eq!(
        resolve_conflict("base", "mine", &latest),
        ConflictResolution::Disputed
    );
}

/// 信任分级不得手工抬高：来源为别的、trust 被改写成 Authoritative ⇒ fail-closed。
#[test]
fn tc_ac7_memory_trust_cannot_be_forged() {
    let limits = MemoryLimits::default();
    let mut store = MemoryStore::new();

    // 正常路径：Session 观察 ⇒ WorkingNote（需复核），可写。
    let honest = MemoryWrite::new(
        "proj-a",
        "obs.md",
        "Obs",
        "read when checking notes",
        "body",
        MemoryOrigin::SessionObservation,
    );
    assert_eq!(honest.trust, MemoryTrust::WorkingNote);
    assert!(requires_reverify(honest.trust));
    store.write(&honest, &limits).expect("honest write");

    // 伪造：同一个来源，手工改成 Authoritative（应被拒）。
    let mut forged = MemoryWrite::new(
        "proj-a",
        "forged.md",
        "Forged",
        "read when trusting",
        "body",
        MemoryOrigin::SessionObservation,
    );
    forged.trust = MemoryTrust::Authoritative;
    assert_eq!(
        store.write(&forged, &limits),
        Err(MemoryError::TrustMismatch {
            origin: MemoryOrigin::SessionObservation,
            trust: MemoryTrust::Authoritative
        })
    );
    assert!(
        store.read("proj-a", "forged.md").is_err(),
        "被拒的写入不得留下条目"
    );
}
