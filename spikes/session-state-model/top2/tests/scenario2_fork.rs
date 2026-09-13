//! 场景②：**分支**（从历史消息 fork）—— 候选 A′ 版。
//!
//! 核心证据（Issue #6 §4.2.0 的 S4 `[原型]` 锚点）：`fork_bytes / state_bytes` **不随状态规模增长**，
//! 且 A′ 更强的性质成立：**`fork_bytes` 与状态规模无关（常数量级）** —— 因为 fork 走
//! `History::truncate`（整块复用 + 至多 1 个部分块复制 ≤ `CHUNK` 个指针）。
//!
//! 为使机械判据无噪声，fork 点**对齐到块内固定偏移**（`CHUNK/2`），
//! 使各规模的「复制指针数」完全相同 ⇒ `fork_bytes` 应**逐字节相等**。

mod util;

use spike_top2_history::arena::Idx;
use spike_top2_history::history::CHUNK;
use spike_top2_history::{MsgRef, Role, SessionId, SessionStore, ledger};

fn build_store(n: usize) -> (SessionStore, SessionId, Vec<MsgRef>) {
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

/// 块内固定偏移的 fork 点（使不同规模的「部分块复制指针数」完全一致）。
fn aligned_fork_index(n: usize) -> usize {
    (n / CHUNK) * CHUNK / 2 + CHUNK / 2
}

/// 场景②语义：fork 走**结构共享**；父子写隔离；A′ 的引用边界（`Base` vs `Arena`）可观察。
#[test]
fn scenario2_fork_semantics_are_isolated() {
    let _guard = CompletionGuard {
        name: "scenario2_fork_semantics_are_isolated",
    };
    let (mut store, base, ids) = build_store(10);
    let child = store.fork(base, ids[4]).expect("fork");
    let grandchild = store.fork(child, MsgRef::Base(1)).expect("fork");

    assert_eq!(store.view(base).expect("view").len(), 10);
    assert_eq!(store.view(child).expect("view").len(), 5);
    assert_eq!(store.view(grandchild).expect("view").len(), 2);

    // A′ 引用边界：子会话**继承的前缀**用 `MsgRef::Base(i)` 寻址，其 head 也落在共享前缀上
    let child_view = store.view(child).expect("view");
    assert_eq!(child_view.inherited(), 5);
    assert_eq!(child_view.head(), Some(MsgRef::Base(4)));
    for i in 0..5u32 {
        assert_eq!(
            child_view.content(MsgRef::Base(i)).as_deref(),
            Some(format!("payload-{i:06}").as_str()),
            "继承前缀第 {i} 条"
        );
    }
    // 结构共享的直接证据：继承前缀与父会话**共享同一 `Arc` 消息体**（无内容拷贝）
    assert!(
        std::sync::Arc::ptr_eq(
            &child_view.body(MsgRef::Base(4)).expect("子会话继承前缀"),
            &store
                .view(base)
                .expect("view")
                .body(ids[4])
                .expect("父会话消息"),
        ),
        "结构共享：子会话继承前缀与父会话指向同一消息体"
    );

    // 写隔离：子会话追加进入**自有 arena**，不污染父会话
    let child_only = store
        .append(child, Role::Assistant, "child-only")
        .expect("append");
    assert_eq!(
        child_only,
        MsgRef::Arena(Idx::from_parts(0, 1)),
        "子会话自有消息落在自己的 arena"
    );
    assert_eq!(store.view(child).expect("view").len(), 6);
    assert_eq!(
        store.view(child).expect("view").inherited(),
        5,
        "继承计数不变"
    );
    assert_eq!(store.view(base).expect("view").len(), 10);
    assert!(!contents(&store, base).contains(&"child-only".to_string()));
    assert_eq!(store.view(grandchild).expect("view").len(), 2);

    // 语义边界（可观察、如实断言）：A′ 的 `MsgRef` 是**会话内**引用
    //   - `Base(i)` = 该会话**继承的共享前缀**第 i 条；`Arena(idx)` = 该会话**自有 arena** 槽位。
    // 因此同一句柄换一个会话（几乎总是）解析到**不同消息** —— 会话身份由 `SessionId` 提供。
    assert_eq!(
        store
            .view(base)
            .expect("view")
            .content(child_only)
            .as_deref(),
        Some("payload-000000"),
        "子会话的 Arena(0) 在父会话里解析到父会话自己的槽位 0（不同消息）"
    );
    assert!(
        !std::sync::Arc::ptr_eq(
            &store
                .view(base)
                .expect("view")
                .body(child_only)
                .expect("父会话槽位 0"),
            &store
                .view(child)
                .expect("view")
                .body(child_only)
                .expect("子会话槽位 0"),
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
    assert_eq!(
        store.view(child).expect("view").branches(),
        &[MsgRef::Base(1)]
    );
    assert!(store.view(grandchild).expect("view").branches().is_empty());

    // 异常路径：分叉点必须是本会话内的存活消息（用 `matches!` 断言**错误种类**）
    let foreign = MsgRef::Arena(Idx::from_parts(99, 1));
    let rejected = store.fork(base, foreign);
    assert!(
        matches!(rejected, Err(spike_top2_history::StoreError::NoSuchMessage(id)) if id == foreign),
        "越界分叉点必须以 NoSuchMessage 被拒绝: {rejected:?}"
    );
    let out_of_prefix = store.fork(child, MsgRef::Base(5));
    assert!(
        matches!(out_of_prefix, Err(spike_top2_history::StoreError::NoSuchMessage(id)) if id == MsgRef::Base(5)),
        "超出继承前缀的 Base 句柄必须以 NoSuchMessage 被拒绝: {out_of_prefix:?}"
    );
    assert!(store.close(base));
    let closed = store.fork(base, ids[0]);
    assert!(
        matches!(closed, Err(spike_top2_history::StoreError::NoSuchSession(id)) if id == base),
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

/// 一行的测量结果（用具名结构而非长元组：可读 + 避开 `clippy::type_complexity`）。
struct Row {
    n: usize,
    state_bytes: usize,
    state_allocs: usize,
    fork_bytes: usize,
    fork_allocs: usize,
    fork_clones: usize,
    ratio: f64,
    prefix_len: usize,
}

/// 场景②核心证据：`fork_bytes` **与状态规模无关**；消息体零深拷贝。
#[test]
fn scenario2_fork_bytes_is_scale_invariant() {
    let _guard = CompletionGuard {
        name: "scenario2_fork_bytes_is_scale_invariant",
    };
    let sizes = [CHUNK * 8, CHUNK * 64, CHUNK * 256, CHUNK * 1024];
    let mut table: Vec<Row> = Vec::new();

    for n in sizes {
        // —— 建整状态（含共享历史链）——
        ledger::reset();
        let (mut store, sid, ids) = build_store(n);
        let state = ledger::snapshot();

        // —— fork（对齐到块内固定偏移，消除“部分块复制”的长度噪声）——
        let fork_index = aligned_fork_index(n);
        ledger::reset();
        let child = store.fork(sid, ids[fork_index]).expect("fork");
        let fork = ledger::snapshot();

        let child_view = store.view(child).expect("view");
        assert_eq!(child_view.len(), fork_index + 1);
        assert_eq!(
            child_view.inherited(),
            fork_index + 1,
            "子会话整体继承共享前缀"
        );
        assert_eq!(
            fork.payload_bytes_copied, 0,
            "结构共享：fork 不得深拷贝消息体（n={n}）"
        );
        table.push(Row {
            n,
            state_bytes: state.alloc_bytes,
            state_allocs: state.alloc_count,
            fork_bytes: fork.alloc_bytes,
            fork_allocs: fork.alloc_count,
            fork_clones: fork.arc_clones,
            ratio: fork.ratio(state.alloc_bytes),
            prefix_len: fork_index + 1,
        });
    }

    println!("场景② fork_bytes / state_bytes 实测（候选 A′ · A + 历史结构共享）：");
    println!(
        "  {:>7}  {:>12}  {:>11}  {:>11}  {:>10}  {:>10}  {:>12}  {:>10}",
        "N",
        "state_bytes",
        "state_allocs",
        "fork_bytes",
        "fork_allocs",
        "fork_clones",
        "ratio",
        "prefix_len"
    );
    for row in &table {
        println!(
            "  {:>7}  {:>12}  {:>11}  {:>11}  {:>10}  {:>10}  {:>12.8}  {:>10}",
            row.n,
            row.state_bytes,
            row.state_allocs,
            row.fork_bytes,
            row.fork_allocs,
            row.fork_clones,
            row.ratio,
            row.prefix_len
        );
    }

    // 判据 1（Issue §4.2.0 S4 的机械判据）：ratio 不随状态规模增长
    let first_ratio = table[0].ratio;
    for row in &table {
        assert!(
            row.ratio <= first_ratio * 1.10 + 1e-12,
            "fork_bytes/state_bytes 随状态规模增长：N={} ratio={} > 首项 {first_ratio}",
            row.n,
            row.ratio
        );
    }
    // 判据 2（A′ 更强、且是本候选的关键差异点）：fork 的**分配字节数/次数与 clone 计数**与 N 无关
    let (first_bytes, first_allocs, first_clones) = (
        table[0].fork_bytes,
        table[0].fork_allocs,
        table[0].fork_clones,
    );
    for row in &table {
        assert_eq!(
            row.fork_bytes, first_bytes,
            "A′ 的 fork 分配字节数必须与状态规模无关：N={} 得 {}，期望 {first_bytes}",
            row.n, row.fork_bytes
        );
        assert_eq!(
            row.fork_allocs, first_allocs,
            "fork 分配次数必须与状态规模无关（N={}）",
            row.n
        );
        assert_eq!(
            row.fork_clones, first_clones,
            "fork 的 Arc clone 计数必须与状态规模无关（N={}）",
            row.n
        );
        assert!(
            row.fork_clones <= CHUNK + 2,
            "fork 只应复制 ≤ CHUNK 个指针：N={} 得 {}",
            row.n,
            row.fork_clones
        );
    }
    // 反向核验：state_bytes 必须随 N 增长（否则“恒定”是分母也恒定的假象）
    assert!(
        table[3].state_bytes > table[0].state_bytes * 8,
        "state_bytes 未随规模增长: {}",
        table[0].state_bytes
    );
    assert!(
        table
            .iter()
            .all(|row| row.fork_bytes > 0 && row.state_bytes > 0)
    );
}
