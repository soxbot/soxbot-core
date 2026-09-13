//! 场景③：**从持久化恢复** —— **同时**产出 **SQLite 行**与 **JSONL 事件**，并从中恢复；
//! 恢复后的状态与预期**逐字段相等**（含 `MsgRef` 稳定索引、`inherited` 计数、label、head、parent、role、content）。
//!
//! 候选 A′ 的差异：消息 key 编码为 `h{i}`（继承的共享前缀）/ `a{slot}g{gen}`（自有 arena），
//! 因此恢复端能机械校验「key 形状 ↔ inherited 计数」的一致性（见 `reject` 用例）。
//!
//! 产物（`target/spike-artifacts/scenario3/`）：`session.db`（真实 SQLite 库）、
//! `schema_and_inserts.sql`（真实 SQL）、`events.jsonl`（事件流）。

mod util;

use spike_top2_history::persist::{self, Event, SqliteRows};
use spike_top2_history::{MsgRef, Role, SessionId, SessionStore, StoreError};

/// 确定性脚本：含**引号 / 反斜杠 / 真实换行 / 单引号**（转义路径必须被真实覆盖）。
const SCRIPT: &[(Role, &str)] = &[
    (Role::System, "sys prompt"),
    (Role::User, "hello \"world\""),
    (Role::Assistant, "back\\slash literal"),
    (Role::User, "line1\nline2"),
    (Role::Tool, "tool: ok; it's fine"),
];
const FORK_INDEX: usize = 2;

struct Fixture {
    store: SessionStore,
    events: Vec<Event>,
    child: SessionId,
}

fn build_fixture() -> Fixture {
    let mut store = SessionStore::new();
    let mut events = Vec::new();

    let base = store.create("base");
    events.push(Event::SessionCreated {
        session: persist::session_key(base),
        label: "base".to_string(),
    });
    let mut ids = Vec::new();
    for (ordinal, (role, text)) in SCRIPT.iter().enumerate() {
        let id = store.append(base, *role, text).expect("append");
        events.push(Event::MessageAppended {
            session: persist::session_key(base),
            message: persist::message_key(id),
            parent: ids
                .last()
                .map(|parent: &MsgRef| persist::message_key(*parent)),
            ordinal: ordinal as u32,
            role: role.as_str().to_string(),
            content: (*text).to_string(),
        });
        ids.push(id);
    }

    // 从第 FORK_INDEX 条历史消息 fork，再在子会话追加 2 条
    let fork_point = ids[FORK_INDEX];
    let child = store.fork(base, fork_point).expect("fork");
    events.push(Event::SessionForked {
        session: persist::session_key(child),
        origin: persist::session_key(base),
        origin_message: persist::message_key(fork_point),
        label: store.view(child).expect("view").label().to_string(),
    });
    // 子会话自身事件的序号从**继承前缀之后**开始
    let child_base_ordinal = store.view(child).expect("view").len() as u32;
    // A′：fork 后 head 落在**共享前缀**上（`Base` 引用）⇒ 第一条自有消息的 parent 编码为 `h{fork_index}`
    let mut parent = MsgRef::Base(fork_point.raw_index());
    for (offset, text) in ["child-1", "child-2"].iter().enumerate() {
        let id = store.append(child, Role::User, text).expect("append");
        events.push(Event::MessageAppended {
            session: persist::session_key(child),
            message: persist::message_key(id),
            parent: Some(persist::message_key(parent)),
            ordinal: child_base_ordinal + offset as u32,
            role: Role::User.as_str().to_string(),
            content: (*text).to_string(),
        });
        parent = id;
    }

    Fixture {
        store,
        events,
        child,
    }
}

#[test]
fn scenario3_restore_from_sqlite_rows_and_jsonl_events() {
    let dir = util::artifacts_dir("scenario3");
    let db = dir.join("session.db");
    let jsonl = dir.join("events.jsonl");

    let fixture = build_fixture();
    let rows = persist::export_rows(&fixture.store);

    // ── ① 真实 SQLite 库：标准 SQL 经 sqlite3 CLI 落盘 ──
    let sql = rows.to_sql();
    std::fs::write(dir.join("schema_and_inserts.sql"), &sql).expect("写 SQL 产物");
    util::sqlite3_fresh(&db, &sql);

    // ── ② JSONL 事件流 ──
    let jsonl_text: String = fixture
        .events
        .iter()
        .map(|event| format!("{}\n", event.to_json()))
        .collect();
    std::fs::write(&jsonl, &jsonl_text).expect("写 JSONL 产物");

    // ── ③ 回读：SQLite → 行；JSONL → 事件 ──
    let sessions_json = util::sqlite3_run(
        &db,
        "SELECT key,label,head,msg_len FROM sessions ORDER BY key;",
    );
    let messages_json = util::sqlite3_run(
        &db,
        "SELECT session_key,ordinal,key,parent,role,content FROM messages ORDER BY session_key,ordinal;",
    );
    let forks_json = util::sqlite3_run(
        &db,
        "SELECT session_key,origin_session,origin_message,label FROM forks ORDER BY session_key;",
    );
    let read_back = SqliteRows::from_json(&sessions_json, &messages_json, &forks_json)
        .expect("解析 sqlite3 -json 输出");
    assert_eq!(read_back, rows, "SQLite 回读的行必须与导出的行逐字段相等");

    let replayed: Vec<Event> = jsonl_text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| Event::parse_json(line).expect("解析 JSONL 事件行"))
        .collect();
    assert_eq!(
        replayed, fixture.events,
        "JSONL 回读的事件必须与写出的事件逐字段相等"
    );

    // ── ④ 三条独立恢复路径 ──
    let from_rows = SessionStore::from_rows(&read_back).expect("从 SQLite 行恢复");
    let from_events = SessionStore::from_events(&replayed).expect("从 JSONL 事件恢复");
    let restored =
        SessionStore::restore(&read_back, &replayed).expect("同时从行与事件恢复（并交叉校验）");

    // ── ⑤ 逐字段比对 ──
    let checks = [
        (
            "原始 vs 行恢复",
            persist::compare(&fixture.store, &from_rows),
        ),
        (
            "原始 vs 事件恢复",
            persist::compare(&fixture.store, &from_events),
        ),
        (
            "原始 vs 行+事件恢复",
            persist::compare(&fixture.store, &restored),
        ),
    ];
    println!("场景③ 逐字段比对（候选 A′）：");
    for (name, report) in &checks {
        println!(
            "  {name}: 比对 {} 个字段, 不一致 {} 处",
            report.fields_compared,
            report.mismatches.len()
        );
        assert!(
            report.is_equal(),
            "{name} 存在差异: {:?}",
            report.mismatches
        );
        assert!(
            report.fields_compared >= 40,
            "{name} 比对字段数过少（{})",
            report.fields_compared
        );
    }
    // 继承计数被持久化并恢复（A′ 的 inherited 语义）
    assert_eq!(
        from_rows.view(fixture.child).expect("view").inherited(),
        FORK_INDEX + 1
    );
    assert_eq!(
        from_events.view(fixture.child).expect("view").inherited(),
        FORK_INDEX + 1
    );

    println!("场景③ SQLite 产物: {}", db.display());
    println!(
        "  数据库行 —— sessions 查询原始输出: {}",
        util::truncate_for_display(&sessions_json, 400)
    );
    println!(
        "  数据库行 —— messages 查询原始输出: {}",
        util::truncate_for_display(&messages_json, 700)
    );
    println!(
        "  数据库行 —— forks 查询原始输出: {}",
        util::truncate_for_display(&forks_json, 300)
    );
    println!(
        "  行数: sessions={} messages={} forks={}",
        read_back.sessions.len(),
        read_back.messages.len(),
        read_back.forks.len()
    );
    println!(
        "  行数核验（独立 COUNT 查询）: {}",
        util::sqlite3_run(&db, "SELECT count(*) FROM messages;").trim()
    );
    println!(
        "场景③ SQL 产物首 3 行: {}",
        util::truncate_for_display(&sql.lines().take(3).collect::<Vec<_>>().join(" | "), 300)
    );
    println!("场景③ JSONL 产物（逐行）:");
    for line in jsonl_text.lines() {
        println!("  {line}");
    }
}

#[test]
fn scenario3_rejects_tampered_or_malformed_sources() {
    let fixture = build_fixture();

    // (a) 篡改 SQLite 行 ⇒ 与事件不一致 ⇒ `restore` 必须失败（证明交叉校验是真的）
    let mut tampered = persist::export_rows(&fixture.store);
    tampered.messages[1].content.push_str(" (tampered)");
    let outcome = SessionStore::restore(&tampered, &fixture.events);
    let rendered = match &outcome {
        Err(error) => error.to_string(),
        Ok(_) => String::new(),
    };
    assert!(
        matches!(&outcome, Err(StoreError::Persist(_))),
        "行与事件不一致必须被拒绝: {outcome:?}"
    );
    assert!(
        rendered.contains("不一致"),
        "错误信息未点明原因: {rendered}"
    );

    // (b) 单源仍可用，且两源一致
    let by_rows = SessionStore::from_rows(&persist::export_rows(&fixture.store)).expect("行恢复");
    let by_events = SessionStore::from_events(&fixture.events).expect("事件恢复");
    assert!(persist::compare(&by_rows, &by_events).is_equal());

    // (c) 破损 JSONL 行必须显式报错（不静默跳过）
    assert!(Event::parse_json("{not json").is_err());
    assert!(Event::parse_json("{\"type\":\"session_created\",\"session\":\"s0g1\"}").is_err());

    // (d) 事件顺序错乱（丢一条消息事件 ⇒ ordinal 不连续）必须报错
    let mut broken = fixture.events.clone();
    broken.remove(1);
    let replayed = SessionStore::from_events(&broken);
    assert!(
        matches!(replayed, Err(StoreError::Persist(_))),
        "ordinal 不连续必须被拒绝: {replayed:?}"
    );

    // (e) 破损的 SQLite 查询输出必须显式报错
    let malformed = SqliteRows::from_json("{\"key\":\"s0g1\"}", "[]", "[]");
    assert!(
        matches!(malformed, Err(StoreError::Persist(_))),
        "非数组必须被拒绝: {malformed:?}"
    );
    let missing_field = SqliteRows::from_json("[{\"key\":\"s0g1\"}]", "[]", "[]");
    assert!(
        matches!(missing_field, Err(StoreError::Persist(_))),
        "缺字段必须被拒绝: {missing_field:?}"
    );

    // (f) 消息 key 非法前缀必须报错
    let mut bad_prefix = persist::export_rows(&fixture.store);
    bad_prefix.messages[0].key = "mXg9".to_string();
    let rejected = SessionStore::from_rows(&bad_prefix);
    assert!(
        matches!(rejected, Err(StoreError::Persist(_))),
        "非法 key 前缀必须被拒绝: {rejected:?}"
    );

    // (g) A′ 特有：key **形状**与 `inherited` 不一致必须报错
    //     （子会话的第 0 条属于继承前缀 ⇒ 必须编码为 `h0`，写成 `a0g1` 必须被拒绝）
    let mut bad_shape = persist::export_rows(&fixture.store);
    let child_key = bad_shape
        .sessions
        .iter()
        .find(|row| row.key == persist::session_key(fixture.child))
        .expect("子会话行存在")
        .key
        .clone();
    let row = bad_shape
        .messages
        .iter_mut()
        .find(|message| message.session_key == child_key)
        .expect("子会话第 0 条");
    assert_eq!(row.key, "h0");
    row.key = "a0g1".to_string();
    let rejected_shape = SessionStore::from_rows(&bad_shape);
    assert!(
        matches!(rejected_shape, Err(StoreError::Persist(_))),
        "继承前缀被编码为 arena key 必须被拒绝: {rejected_shape:?}"
    );
}
