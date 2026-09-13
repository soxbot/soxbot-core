//! 场景①：**追加消息**（基本写入 + 读取一致）。
//!
//! 附加证据：S7「追加 N 条消息的分配次数与 N 无关」（以 `ledger` 的分配计数为证）。

mod util;

use spike_top2_history::arena::{Idx, SlotStatus};
use spike_top2_history::{MsgRef, Role, SessionId, SessionSlot, SessionStore, StoreError, ledger};

/// 场景①主用例：写入 → 读取（视图 / 快照）逐字段一致；边界与异常路径。
#[test]
fn scenario1_append_then_read_is_consistent() {
    let mut store = SessionStore::new();
    assert_eq!(store.session_count(), 0);

    let sid = store.create("s1");
    assert!(store.view(sid).expect("view").is_empty());

    let m0 = store.append(sid, Role::System, "sys").expect("append");
    let m1 = store.append(sid, Role::User, "hi").expect("append");
    let m2 = store.append(sid, Role::Assistant, "yo").expect("append");
    let m3 = store
        .append(sid, Role::Tool, "tool-result")
        .expect("append");

    // 稳定索引 = 追加次序（0 起）；A′ 的自有消息编码为 `Arena(Idx(slot, 1))`
    assert_eq!(
        [m0, m1, m2, m3],
        [
            MsgRef::Arena(Idx::from_parts(0, 1)),
            MsgRef::Arena(Idx::from_parts(1, 1)),
            MsgRef::Arena(Idx::from_parts(2, 1)),
            MsgRef::Arena(Idx::from_parts(3, 1)),
        ]
    );
    assert_eq!(
        [
            m0.raw_index(),
            m1.raw_index(),
            m2.raw_index(),
            m3.raw_index()
        ],
        [0, 1, 2, 3]
    );

    let view = store.view(sid).expect("view");
    assert_eq!(view.len(), 4);
    assert_eq!(view.head(), Some(m3));
    assert_eq!(view.label(), "s1");
    assert_eq!(view.content(m0).as_deref(), Some("sys"));
    assert_eq!(view.content(m3).as_deref(), Some("tool-result"));
    assert_eq!(view.body(m0).map(|b| b.role), Some(Role::System));
    assert_eq!(view.body(m3).map(|b| b.role), Some(Role::Tool));

    // 读取一致：迭代顺序 = 追加顺序；parent 链 = 前一条
    let collected: Vec<(String, Role)> = view
        .iter()
        .map(|(_, body)| (body.content.clone(), body.role))
        .collect();
    assert_eq!(
        collected,
        vec![
            ("sys".to_string(), Role::System),
            ("hi".to_string(), Role::User),
            ("yo".to_string(), Role::Assistant),
            ("tool-result".to_string(), Role::Tool),
        ]
    );
    let parents: Vec<Option<MsgRef>> = view
        .iter()
        .map(|(id, _)| view_parent(&store, sid, id))
        .collect();
    assert_eq!(parents, vec![None, Some(m0), Some(m1), Some(m2)]);

    // 装配前快照（操作 6）：与只读视图逐字段一致，且消息体 Arc 共享
    let snapshot = store.snapshot(sid).expect("snapshot");
    assert_eq!(snapshot.id, sid);
    assert_eq!(snapshot.label, "s1");
    assert_eq!(snapshot.head, Some(m3));
    assert_eq!(snapshot.messages.len(), 4);
    assert_eq!(snapshot.messages[3].body.content, "tool-result");
    let shared = view.body(m3).expect("body");
    assert!(
        std::sync::Arc::ptr_eq(&snapshot.messages[3].body, &shared),
        "快照与视图共享同一消息体"
    );
    assert!(
        std::sync::Arc::strong_count(&snapshot.messages[3].body) >= 2,
        "快照与容器共享同一 Arc ⇒ strong_count ≥ 2"
    );

    // 异常路径：越界消息句柄
    let missing = MsgRef::Arena(Idx::from_parts(99, 1));
    assert_eq!(view.content(missing), None);
    assert_eq!(view.body(missing), None);

    // 异常路径：过期**会话**句柄（generation 不匹配）
    let stale_sid = Idx::<SessionSlot>::from_parts(sid.slot(), 99);
    assert_eq!(store.status(stale_sid), SlotStatus::Stale);
    let rejected = store.append(stale_sid, Role::User, "x");
    assert!(
        matches!(rejected, Err(StoreError::NoSuchSession(_))),
        "过期句柄必须被**拒绝**（不是 panic、也不是写成功）: {rejected:?}"
    );
    let viewed = store.view(stale_sid);
    assert!(
        matches!(viewed, Err(StoreError::NoSuchSession(_))),
        "过期句柄的读取必须被拒绝: {viewed:?}"
    );
}

fn view_parent(store: &SessionStore, sid: SessionId, id: MsgRef) -> Option<MsgRef> {
    let mut parent = None;
    for (cursor, _) in store.view(sid).expect("view").iter() {
        if cursor == id {
            return parent;
        }
        parent = Some(cursor);
    }
    None
}

/// 场景①的规模变体：500 条消息的读取一致（含内容与顺序）。
#[test]
fn scenario1_large_append_read_consistency() {
    let mut store = SessionStore::new();
    let sid = store.create("bulk");
    for i in 0..500u32 {
        store
            .append(sid, Role::User, &format!("m{i:04}"))
            .expect("append");
    }
    let view = store.view(sid).expect("view");
    assert_eq!(view.len(), 500);
    let contents: Vec<String> = view.iter().map(|(_, body)| body.content.clone()).collect();
    let expected: Vec<String> = (0..500u32).map(|i| format!("m{i:04}")).collect();
    assert_eq!(contents, expected);
}

/// S7 证据：**追加 N 条消息的分配次数与 N 无关**（摊还 O(1)）。
#[test]
fn scenario1_append_allocation_count_is_independent_of_n() {
    let mut rows: Vec<(usize, usize, f64)> = Vec::new();
    for n in [250usize, 2_000, 16_000] {
        ledger::reset();
        let mut store = SessionStore::new();
        let sid = store.create("s");
        for i in 0..n {
            store
                .append(sid, Role::User, &format!("m{i}"))
                .expect("append");
        }
        let stats = ledger::snapshot();
        rows.push((n, stats.alloc_count, stats.alloc_count as f64 / n as f64));
    }
    println!("场景① S7 分配计数（消息追加）：");
    println!(
        "  {:>7}  {:>10}  {:>12}",
        "N", "alloc_count", "alloc/append"
    );
    for (n, count, per) in &rows {
        println!("  {n:>7}  {count:>10}  {per:>12.5}");
    }
    // 机械判据：摊还分配次数 **不随 N 增长**（允许浮点噪声）
    let (small, large) = (rows[0].2, rows[rows.len() - 1].2);
    assert!(
        large <= small + 1e-9,
        "摊还分配次数随 N 增长（{small} → {large}）⇒ 追加非 O(1)"
    );
    // 上界为**常数**（与 N 无关）：A′ 维护**两套表示** ⇒ 每次追加约 2 次分配
    //   （1 次消息体 String + 1 次 `Arc` 节点；arena/链的增长为摊还项），
    //   这是 A′ 相对 A 的**写放大代价**（每次追加 2x），也是本候选的已知取舍。
    assert!(large < 3.0, "摊还分配次数上界失控: {large}");
    // 对照 A（top1）：同一测试测得每次追加 ≈ 1.0 次分配 ⇒ A′ 的写放大确实存在且可量化
    assert!(
        large > 1.5,
        "A′ 应维护两套表示，摊还分配次数应显著高于 A 的 1.0: {large}"
    );
    // 反向核验：N 变大 ⇒ 分配**总数**必须变大（只有摊还值不增）
    assert!(
        rows[1].1 > rows[0].1 && rows[2].1 > rows[1].1,
        "分配总数未随 N 增长（测量不成立）: {rows:?}"
    );
}
