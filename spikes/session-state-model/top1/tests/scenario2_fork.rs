//! 场景②：**分支**（从历史消息 fork）。
//!
//! 核心证据：`fork_bytes / state_bytes` **不随状态规模增长**（Issue #6 §4.2.0 的 S4 `[原型]` 锚点）。
//! 同时给出**真实 clone 计数**（`Arc::clone` 在调用点逐次自增）与**消息体深拷贝字节数**（结构共享时应为 0）。

mod util;

use spike_top1_arena::arena::Idx;
use spike_top1_arena::{MessageNode, Role, SessionId, SessionStore, ledger};

fn build_store(
    n: usize,
) -> (
    SessionStore,
    spike_top1_arena::SessionId,
    Vec<Idx<MessageNode>>,
) {
    let mut store = SessionStore::new();
    let sid = store.create("base");
    let mut ids = Vec::with_capacity(n);
    for i in 0..n {
        ids.push(
            store
                .append(sid, Role::User, &format!("payload-{i:06}"))
                .expect("append"),
        );
    }
    (store, sid, ids)
}

/// 场景②语义：fork 后父子互不影响；子会话是「分叉点前缀」的独立副本；稳定索引保持不变。
#[test]
fn scenario2_fork_semantics_are_isolated() {
    // 完成守卫：若本测试以 panic 退出，显式打印"非通过"标记（panic 绝不能被误读为通过）
    let _guard = CompletionGuard {
        name: "scenario2_fork_semantics_are_isolated",
    };

    let (mut store, base, ids) = build_store(10);
    let child = store.fork(base, ids[4]).expect("fork");
    let grandchild = store.fork(child, ids[1]).expect("fork");

    assert_eq!(store.view(base).expect("view").len(), 10);
    assert_eq!(store.view(child).expect("view").len(), 5);
    assert_eq!(store.view(grandchild).expect("view").len(), 2);

    // 稳定索引保持不变（fork 复用未改动子树）
    let child_view = store.view(child).expect("view");
    assert_eq!(child_view.head(), Some(ids[4]));
    for (i, id) in ids.iter().take(5).enumerate() {
        assert_eq!(
            child_view.content(*id),
            Some(format!("payload-{i:06}").as_str())
        );
    }

    // 写隔离：子会话追加不污染父会话（按**内容集合**判定）
    let child_only = store
        .append(child, Role::Assistant, "child-only")
        .expect("append");
    assert_eq!(store.view(child).expect("view").len(), 6);
    assert_eq!(store.view(base).expect("view").len(), 10);
    assert!(!contents(&store, base).contains(&"child-only".to_string()));
    assert_eq!(store.view(grandchild).expect("view").len(), 2);

    // 语义边界（可观察、如实断言）：`MsgId` 是**会话内**稳定索引
    // （草案 A：`SessionSlot { messages: Arena<MessageSlot>, .. }`，消息 arena 归属会话）。
    // 因此子会话的新消息句柄（slot 5）在父会话上会解析到父会话自己的 slot 5 —— 但两者是**不同对象**。
    assert_eq!(
        store.view(base).expect("view").content(child_only),
        Some("payload-000005")
    );
    assert!(
        !std::sync::Arc::ptr_eq(
            store
                .view(base)
                .expect("view")
                .body(child_only)
                .expect("父会话 slot 5"),
            store
                .view(child)
                .expect("view")
                .body(child_only)
                .expect("子会话 slot 5"),
        ),
        "同号句柄在两个会话中是不同消息体（会话内索引，非全局索引）"
    );

    // 写隔离：父会话追加不污染子会话
    store.append(base, Role::User, "base-only").expect("append");
    assert_eq!(store.view(base).expect("view").len(), 11);
    assert_eq!(store.view(child).expect("view").len(), 6);
    assert!(!contents(&store, child).contains(&"base-only".to_string()));

    // 分支点记录（供 /tree）
    assert_eq!(store.view(base).expect("view").branches(), &[ids[4]]);
    assert_eq!(store.view(child).expect("view").branches(), &[ids[1]]);
    assert!(store.view(grandchild).expect("view").branches().is_empty());

    // 异常路径：分叉点必须是本会话内的存活消息
    // （用 `matches!` 断言**错误种类**，不要用 is_err：种类是判定的关键部分）
    let foreign = Idx::<MessageNode>::from_parts(99, 1);
    let rejected = store.fork(base, foreign);
    assert!(
        matches!(rejected, Err(spike_top1_arena::StoreError::NoSuchMessage(id)) if id == foreign),
        "越界分叉点必须以 NoSuchMessage 被拒绝: {rejected:?}"
    );
    assert!(store.close(base));
    let closed = store.fork(base, ids[0]);
    assert!(
        matches!(closed, Err(spike_top1_arena::StoreError::NoSuchSession(id)) if id == base),
        "已关闭会话的分叉必须以 NoSuchSession 被拒绝: {closed:?}"
    );
}

fn contents(store: &SessionStore, sid: SessionId) -> Vec<String> {
    store
        .view(sid)
        .expect("view")
        .iter()
        .map(|(_, body)| body.content.clone())
        .collect()
}

/// 完成守卫：panic 退出时打印显式的"非通过"标记，避免被误读为通过。
struct CompletionGuard {
    name: &'static str,
}

impl Drop for CompletionGuard {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("!! {} 未完成（测试在 panic 中退出）⇒ 非通过", self.name);
        }
    }
}

/// 场景②核心证据：`fork_bytes / state_bytes` 随状态规模**不增长**；消息体零深拷贝。
#[test]
fn scenario2_fork_bytes_ratio_is_scale_invariant() {
    let _guard = CompletionGuard {
        name: "scenario2_fork_bytes_ratio_is_scale_invariant",
    };
    let sizes = [500usize, 2_000, 8_000, 16_000];
    let mut table: Vec<(usize, usize, usize, usize, usize, f64)> = Vec::new();

    for n in sizes {
        // —— 建整状态：分配记账 ——
        ledger::reset();
        let (mut store, sid, ids) = build_store(n);
        let state = ledger::snapshot();

        // —— fork（取中间点，避免只测"从头分叉"）——
        let fork_point = ids[n / 2];
        ledger::reset();
        let child = store.fork(sid, fork_point).expect("fork");
        let fork = ledger::snapshot();

        assert_eq!(store.view(child).expect("view").len(), n / 2 + 1);
        assert_eq!(
            fork.payload_bytes_copied, 0,
            "结构共享：fork 不得深拷贝消息体（n={n}）"
        );
        table.push((
            n,
            state.alloc_bytes,
            state.alloc_count,
            fork.alloc_bytes,
            fork.arc_clones,
            fork.ratio(state.alloc_bytes),
        ));
    }

    println!("场景② fork_bytes / state_bytes 实测（候选 A · arena + 稳定索引）：");
    println!(
        "  {:>7}  {:>12}  {:>11}  {:>11}  {:>10}  {:>10}",
        "N", "state_bytes", "state_allocs", "fork_bytes", "fork_arcclones", "ratio"
    );
    for (n, state_bytes, state_allocs, fork_bytes, fork_clones, ratio) in &table {
        println!(
            "  {n:>7}  {state_bytes:>12}  {state_allocs:>11}  {fork_bytes:>11}  {fork_clones:>10}  {ratio:>10.6}"
        );
    }

    // 机械判据（Issue §4.2.0 S4）：ratio 不随 N 增长（容忍浮点统计噪声）
    let first = table[0].5;
    for (n, _, _, _, _, ratio) in &table {
        assert!(
            *ratio <= first * 1.10 + 1e-9,
            "fork_bytes/state_bytes 随状态规模增长：N={n} ratio={ratio} > 首项 {first}"
        );
    }
    // 反向核验：state_bytes 必须随 N 增长（否则比值恒定是"分母也恒定"的假象）
    assert!(
        table[3].1 > table[0].1 * 8,
        "state_bytes 未随规模增长: {:?}",
        table[0].1
    );
    // 分配字节数为真实非零量
    assert!(table.iter().all(|row| row.3 > 0 && row.2 > 0));
}
