//! 场景④：**async 并发** —— `tokio` 多线程 runtime 上多个任务**并发读写同一会话**。
//!
//! - 状态所有权模型：单一所有者任务持有 `SessionStore`（草案 A 的 single-owner），
//!   其它任务经 `mpsc` 通道请求 —— **取消锁**，因此 `clippy -- -D await_holding_lock` 零告警（S2 判 2 的唯一依据）。
//! - 同步点全部由通道应答构成（确定性）：不依赖时间推进，也不做重试。
//! - `SessionStore` / `SessionSnapshot` 的 `Send + Sync` 由 `util::assert_send_sync` **编译期**断言。

mod util;

use spike_top1_arena::arena::Idx;
use spike_top1_arena::{MessageNode, Role, SessionSnapshot, SessionStore};
use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::ThreadId;
use tokio::sync::{mpsc, oneshot};

const PRELUDE: u32 = 8;
const WRITERS: usize = 8;
const APPENDS_PER_WRITER: u32 = 32;
const READERS: usize = 4;
const VIEWS_PER_READER: usize = 48;
const SNAPSHOT_READERS: usize = 6;

enum Request {
    Append {
        content: String,
        reply: oneshot::Sender<(u32, usize)>,
    },
    View {
        reply: oneshot::Sender<(usize, Option<String>)>,
    },
    Fork {
        from: u32,
        reply: oneshot::Sender<Result<(u32, usize), String>>,
    },
    Snapshot {
        reply: oneshot::Sender<Arc<SessionSnapshot>>,
    },
}

/// **确定性**多线程执行证明（不依赖调度运气，也不使用计时等待）。
///
/// `tasks` 个任务各自**同步自旋**（`spin_loop` 不会被 tokio 调度器抢占）直到观察到
/// 「同时处于自旋段的任务数 ≥ 2」或耗尽自旋预算，返回观察到的**峰值并发任务数**。
///
/// - runtime 有 ≥2 个工作线程 ⇒ 另有任务的 worker 会取走队列中的任务并**在不同线程上同时自旋** ⇒ 立即观察到 ≥2；
/// - runtime 只有 1 个工作线程 ⇒ 首个任务在自旋期间独占线程，其余任务无法运行 ⇒ 观察值恒为 1。
///
/// 因此「返回值 ≥ 2」是**多线程实际并行执行**的充分证明（单线程不可能达成）。
async fn prove_parallel_execution(tasks: usize) -> usize {
    const SPIN_BUDGET: usize = 200_000_000;
    let running = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let mut handles = Vec::with_capacity(tasks);
    for _ in 0..tasks {
        let running = Arc::clone(&running);
        let peak = Arc::clone(&peak);
        handles.push(tokio::spawn(async move {
            let observed = running.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(observed, Ordering::SeqCst);
            let mut spins = 0usize;
            while running.load(Ordering::SeqCst) < 2 && spins < SPIN_BUDGET {
                core::hint::spin_loop();
                spins += 1;
            }
            peak.fetch_max(running.load(Ordering::SeqCst), Ordering::SeqCst);
            running.fetch_sub(1, Ordering::SeqCst);
        }));
    }
    for handle in handles {
        handle.await.expect("并行证明任务");
    }
    peak.load(Ordering::SeqCst)
}

#[test]
fn scenario4_async_concurrent_read_write_same_session() {
    util::assert_send_sync::<SessionStore>();
    util::assert_send_sync::<SessionSnapshot>();
    util::assert_send_sync::<Arc<SessionSnapshot>>();

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .build()
        .expect("构建多线程 tokio runtime");

    let report = runtime.block_on(async {
        // 先做**确定性**的多线程执行证明（单线程 runtime 不可能通过）
        let max_concurrent = prove_parallel_execution(8).await;
        let (tx, mut rx) = mpsc::channel::<Request>(256);

        // 单一所有者任务：唯一持有可变状态（无锁、无内部可变性）
        let owner = tokio::spawn(async move {
            let mut store = SessionStore::new();
            let sid = store.create("async");
            let mut applied = 0usize;
            let mut child_lengths = Vec::new();
            while let Some(request) = rx.recv().await {
                match request {
                    Request::Append { content, reply } => {
                        let id = store.append(sid, Role::User, &content).expect("追加失败");
                        applied += 1;
                        let _ = reply.send((id.slot(), applied));
                    }
                    Request::View { reply } => {
                        let view = store.view(sid).expect("视图失败");
                        let head = view
                            .head()
                            .and_then(|id| view.content(id))
                            .map(str::to_string);
                        let _ = reply.send((view.len(), head));
                    }
                    Request::Fork { from, reply } => {
                        let point = Idx::<MessageNode>::from_parts(from, 1);
                        let outcome = match store.fork(sid, point) {
                            Ok(child) => {
                                let len = store.view(child).expect("子视图失败").len();
                                child_lengths.push((from, len));
                                Ok((from, len))
                            }
                            Err(error) => Err(error.to_string()),
                        };
                        let _ = reply.send(outcome);
                    }
                    Request::Snapshot { reply } => {
                        let _ = reply.send(store.snapshot(sid).expect("快照失败"));
                    }
                }
            }
            (
                applied,
                store.view(sid).expect("最终视图失败").len(),
                child_lengths,
            )
        });

        // 前置阶段（确定性）：主任务顺序追加 PRELUDE 条
        for i in 0..PRELUDE {
            let (reply, wait) = oneshot::channel();
            tx.send(Request::Append {
                content: format!("prelude-{i}"),
                reply,
            })
            .await
            .expect("发送");
            assert_eq!(wait.await.expect("接收"), (i, i as usize + 1));
        }

        // 并发写：每个 writer 串行追加，但多个 writer 之间并发
        let mut writers = Vec::new();
        for writer in 0..WRITERS {
            let tx = tx.clone();
            writers.push(tokio::spawn(async move {
                let thread = std::thread::current().id();
                let mut slots = Vec::new();
                let mut last_applied = 0usize;
                for i in 0..APPENDS_PER_WRITER {
                    let (reply, wait) = oneshot::channel();
                    tx.send(Request::Append {
                        content: format!("w{writer}-{i}"),
                        reply,
                    })
                    .await
                    .expect("发送");
                    let (slot, applied) = wait.await.expect("接收");
                    // 不变量：槽位与全局追加计数自洽，且对同一 writer 单调递增（无丢更新 / 无重复计数）
                    assert_eq!(slot as usize + 1, applied, "slot 与 applied 必须自洽");
                    assert!(
                        applied > last_applied,
                        "同一 writer 的 applied 必须递增: {last_applied} → {applied}"
                    );
                    last_applied = applied;
                    slots.push(slot);
                }
                (thread, slots)
            }));
        }

        // 并发读：只读视图；观察到的长度必须单调不减
        let mut readers = Vec::new();
        for _ in 0..READERS {
            let tx = tx.clone();
            readers.push(tokio::spawn(async move {
                let thread = std::thread::current().id();
                let mut observed = Vec::new();
                for _ in 0..VIEWS_PER_READER {
                    let (reply, wait) = oneshot::channel();
                    tx.send(Request::View { reply }).await.expect("发送");
                    let (len, head) = wait.await.expect("接收");
                    assert_eq!(head.is_some(), len > 0, "只读视图自洽：head ⇔ len>0");
                    if let Some(previous) = observed.last() {
                        assert!(*previous <= len, "视图长度回退: {previous} → {len}");
                    }
                    observed.push(len);
                }
                (thread, observed)
            }));
        }

        // 并发分支：在确定存在的前置消息上 fork（前置阶段已保证其存在）
        let mut forkers = Vec::new();
        for from in [0u32, 3, 7] {
            let tx = tx.clone();
            forkers.push(tokio::spawn(async move {
                let (reply, wait) = oneshot::channel();
                tx.send(Request::Fork { from, reply }).await.expect("发送");
                let (from, len) = wait.await.expect("接收").expect("fork 应成功");
                assert_eq!(len as u32, from + 1, "子会话长度 = 分叉点 + 1");
                len
            }));
        }

        let writer_results: Vec<(ThreadId, Vec<u32>)> = {
            let mut out = Vec::new();
            for handle in writers {
                out.push(handle.await.expect("writer 任务"));
            }
            out
        };
        let fork_lengths: Vec<usize> = {
            let mut out = Vec::new();
            for handle in forkers {
                out.push(handle.await.expect("forker 任务"));
            }
            out
        };

        // 写者全部结束 ⇒ 主会话长度确定
        let (reply, wait) = oneshot::channel();
        tx.send(Request::View { reply }).await.expect("发送");
        let (len_after_writers, _) = wait.await.expect("接收");
        let expected = PRELUDE as usize + WRITERS * APPENDS_PER_WRITER as usize;
        assert_eq!(
            len_after_writers, expected,
            "无丢更新：所有写者追加都被接受"
        );

        // 并发快照读：多个任务共享同一 `Arc<SessionSnapshot>`（只读、无锁）
        let (reply, wait) = oneshot::channel();
        tx.send(Request::Snapshot { reply }).await.expect("发送");
        let snapshot = wait.await.expect("接收");
        assert_eq!(snapshot.messages.len(), expected);
        let mut snapshot_readers = Vec::new();
        for _ in 0..SNAPSHOT_READERS {
            let snapshot = Arc::clone(&snapshot);
            snapshot_readers.push(tokio::spawn(async move {
                let mut count = 0usize;
                let mut last = None;
                for message in &snapshot.messages {
                    let id = message.id.slot();
                    assert!(
                        last.is_none_or(|previous| previous < id),
                        "快照内稳定索引严格递增"
                    );
                    last = Some(id);
                    assert!(!message.body.content.is_empty());
                    count += 1;
                }
                (std::thread::current().id(), count)
            }));
        }
        let mut snapshot_counts = Vec::new();
        for handle in snapshot_readers {
            snapshot_counts.push(handle.await.expect("快照读者任务"));
        }
        assert!(snapshot_counts.iter().all(|(_, count)| *count == expected));

        // 读者全部结束
        let mut reader_results = Vec::new();
        for handle in readers {
            reader_results.push(handle.await.expect("reader 任务"));
        }

        // 所有写者结束后的确定性 fork（在最后一条消息上）
        let (reply, wait) = oneshot::channel();
        tx.send(Request::Fork {
            from: (expected - 1) as u32,
            reply,
        })
        .await
        .expect("发送");
        let (from, len) = wait.await.expect("接收").expect("fork 应成功");
        assert_eq!(len, expected);
        assert_eq!(from as usize, expected - 1);

        drop(tx); // 关闭通道 ⇒ 所有者任务退出
        let (applied, final_len, child_lengths) = owner.await.expect("所有者任务");
        assert_eq!(final_len, expected);
        assert_eq!(
            applied, expected,
            "追加计数与长度一致（无丢更新、无重复计数）"
        );
        assert_eq!(child_lengths.len(), 4, "3 个并发 fork + 1 个写毕后 fork");
        let mut concurrent: Vec<(u32, usize)> = child_lengths[..3].to_vec();
        concurrent.sort_unstable();
        assert_eq!(
            concurrent,
            vec![(0, 1), (3, 4), (7, 8)],
            "并发 fork 的子会话长度 = 分叉点 + 1"
        );
        assert_eq!(
            child_lengths[3],
            ((expected - 1) as u32, expected),
            "写毕后 fork ⇒ 子会话长度 = 全量"
        );

        (
            max_concurrent,
            writer_results,
            reader_results,
            snapshot_counts,
            fork_lengths,
            child_lengths,
            final_len,
        )
    });

    let (
        max_concurrent,
        writer_results,
        reader_results,
        snapshot_counts,
        fork_lengths,
        child_lengths,
        final_len,
    ) = report;

    // 所有写者的槽位互不重复，且正好覆盖前置之后的全部槽位区间
    let mut slots = BTreeSet::new();
    for (_, writer_slots) in &writer_results {
        for slot in writer_slots {
            assert!(slots.insert(*slot), "槽位重复 {slot} ⇒ 写冲突/丢更新");
        }
    }
    assert_eq!(slots.len(), WRITERS * APPENDS_PER_WRITER as usize);
    assert_eq!(*slots.iter().next().expect("非空"), PRELUDE);
    assert_eq!(
        *slots.iter().next_back().expect("非空"),
        final_len as u32 - 1
    );

    // 并发证据：任务确实分布在多个 OS 线程上（多线程 runtime）
    let writer_threads: HashSet<ThreadId> =
        writer_results.iter().map(|(thread, _)| *thread).collect();
    let reader_threads: HashSet<ThreadId> =
        reader_results.iter().map(|(thread, _)| *thread).collect();
    let snapshot_threads: HashSet<ThreadId> =
        snapshot_counts.iter().map(|(thread, _)| *thread).collect();
    println!("场景④ 并发观测（候选 A · 单一所有者 + 通道）：");
    println!(
        "  确定性多线程证明：同时并行执行的任务数峰值 = {max_concurrent}（单线程 runtime 不可能 ≥ 2）"
    );
    println!("  写者任务数={WRITERS} 读者任务数={READERS} 快照读者数={SNAPSHOT_READERS}");
    println!(
        "  写者所在 OS 线程数={} 读者所在线程数={} 快照读者所在线程数={}",
        writer_threads.len(),
        reader_threads.len(),
        snapshot_threads.len()
    );
    println!("  fork 子会话长度（并发）: {fork_lengths:?}；全部子会话: {child_lengths:?}");
    println!(
        "  前置 {PRELUDE} + 并发追加 {} = 最终长度 {final_len}",
        WRITERS * APPENDS_PER_WRITER as usize
    );
    for (thread, observed) in &reader_results {
        println!(
            "  读者线程 {thread:?} 观测到的长度序列（首/末）: {:?} / {:?}",
            observed.first(),
            observed.last()
        );
    }
    // 多线程实际并行执行的**确定性**证明（不依赖调度运气：同步自旋必须在 ≥2 个线程上重叠）
    assert!(
        max_concurrent >= 2,
        "多线程并行执行证明失败：峰值并发任务数 = {max_concurrent}（runtime 实际单线程？）"
    );
    // 下列线程分布仅作为**观测证据**打印，不断言其数量（调度分布与机器/负载相关，断言会造成 flake）
    let _ = (&writer_threads, &reader_threads, &snapshot_threads);
}
