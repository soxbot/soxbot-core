//! 并发 journal 竞争回归测试（`backlog-session-journal-seq-race` S1/S2）。
//!
//! 背景：`SessionStore::append_event` 等 journal 写路径是「open → 回放算 next_seq →
//! append → drop」，不持任何锁。异步 delegate 臂（run.rs W2/W3：后台 worker 写父
//! `delegate.finished`）与父 Run 主环 sink（W1）并发时，两个线程各算出同一 next_seq
//! ⇒ seq 重复 ⇒ 加载器按「seq 断裂」拒载（事故现场：会话 3d86c49c 第 4547 行）。
//!
//! 修复面：`SessionStore` 内部对 journal 写路径统一过**按文件路径全局注册的写锁**
//! （进程级路径→锁注册表；跨 `SessionStore` 实例也互斥——run.rs:721 场景 worker 会
//! 另开实例写同一 journal），并覆盖读路径 `get`/`load_*`（读回放中的撕裂尾修复会
//! 截断并发 append 的半行）。加载器校验不变（D2）；fail-open 语义不变。

use std::sync::Arc;

use soxbot_core::session::model::{JournalLine, Role};
use soxbot_core::session::SessionStore;

fn tmp() -> tempfile::TempDir {
    tempfile::tempdir().expect("tempdir")
}

/// 重放校验：journal 全部行 seq 从 1 起严格连续（加载器判据同款）。
fn assert_seq_continuous(store: &SessionStore, session_id: &str) {
    let lines = soxbot_core::session::SessionJournal::open(store.journal_path(session_id))
        .expect("重放必须通过（seq 严格连续）")
        .lines()
        .to_vec();
    let mut expect = 1u64;
    for line in lines {
        let seq = match &line {
            JournalLine::Header { .. } => continue,
            JournalLine::Message { seq, .. }
            | JournalLine::Event { seq, .. }
            | JournalLine::RunState { seq, .. }
            | JournalLine::Compact { seq, .. }
            | JournalLine::Mode { seq, .. } => *seq,
        };
        assert_eq!(seq, expect, "seq 必须严格连续");
        expect += 1;
    }
}

/// **S1 AC-①（修前必红）**：N 线程并发 `append_event` 同一会话（**两个不同
/// `SessionStore` 实例**——覆盖 run.rs:721「worker 另开实例」场景），
/// 结束后重放校验 seq 严格连续。
#[test]
fn s1_concurrent_append_event_keeps_seq_continuous() {
    let d = tmp();
    let meta = {
        let store = SessionStore::open(d.path(), None).expect("开库");
        store.create_session("并发写").expect("建会话")
    };
    let sid = Arc::new(meta.id);
    let threads: Vec<_> = (0..8)
        .map(|t| {
            let sid = Arc::clone(&sid);
            let dir = d.path().to_path_buf();
            std::thread::spawn(move || {
                // 每个线程**独立实例**：跨实例也要互斥（路径级全局锁）。
                let store = SessionStore::open(&dir, None).expect("线程内开库");
                for i in 0..16 {
                    store
                        .append_event(&sid, "test.tick", serde_json::json!({ "t": t, "i": i }))
                        .expect("并发 append 不得失败");
                }
            })
        })
        .collect();
    for h in threads {
        h.join().expect("线程不得 panic");
    }
    let store = SessionStore::open(d.path(), None).expect("重开");
    assert_seq_continuous(&store, &sid);
    let view = store.get(&sid).expect("get 必须可读");
    assert_eq!(
        view.messages.len(),
        0,
        "纯事件写入不产生消息（sanity）"
    );
}

/// **S1 AC-① 混合面**：并发消息 + 事件 + Run 状态（W4 路径同锁面），
/// 结束后重放连续 + `get` 正常（读路径与写路径互斥）。
#[test]
fn s1_concurrent_mixed_writes_replay_clean() {
    let d = tmp();
    let store = SessionStore::open(d.path(), None).expect("开库");
    let sid = Arc::new(store.create_session("混合并发").expect("建会话").id);
    let n = 6usize;
    let per = 12usize;
    let mut handles = Vec::new();
    // 事件线程（走独立 store 实例，覆盖跨实例）。
    for t in 0..n {
        let sid = Arc::clone(&sid);
        let dir = d.path().to_path_buf();
        handles.push(std::thread::spawn(move || {
            let st = SessionStore::open(&dir, None).expect("开库");
            for i in 0..per {
                st.append_event(&sid, "test.ev", serde_json::json!({ "t": t, "i": i }))
                    .expect("append_event");
            }
        }));
    }
    // 消息线程。
    for t in 0..n {
        let sid = Arc::clone(&sid);
        let dir = d.path().to_path_buf();
        handles.push(std::thread::spawn(move || {
            let st = SessionStore::open(&dir, None).expect("开库");
            for i in 0..per {
                st.append_message(&sid, Role::User, &format!("msg-{t}-{i}"))
                    .expect("append_message");
            }
        }));
    }
    // Run 状态线程（journal_run_state = W4 路径）。
    for t in 0..2 {
        let sid = Arc::clone(&sid);
        let dir = d.path().to_path_buf();
        handles.push(std::thread::spawn(move || {
            let st = SessionStore::open(&dir, None).expect("开库");
            for _ in 0..per {
                let run = st.start_run(&sid).expect("start_run");
                st.mark_run(&run.id, soxbot_core::session::model::RunState::Completed)
                    .expect("mark_run");
            }
        }));
    }
    // 并发读线程（撕裂尾修复面：读必须与写互斥）。
    for _ in 0..2 {
        let sid = Arc::clone(&sid);
        let dir = d.path().to_path_buf();
        handles.push(std::thread::spawn(move || {
            let st = SessionStore::open(&dir, None).expect("开库");
            for _ in 0..per {
                let _ = st.get(&sid).expect("并发 get 不得失败");
                let _ = st.load_messages(&sid).expect("并发读历史不得失败");
            }
        }));
    }
    for h in handles {
        h.join().expect("线程不得 panic");
    }
    let store = SessionStore::open(d.path(), None).expect("重开");
    assert_seq_continuous(&store, &sid);
}

/// **S1 AC-②（W3 批量 fanout 形态）**：模拟批量 fanout 的多 worker 同时写父会话
/// `delegate.finished`（形态复刻 run.rs:949–1060 的写法；锁面核 = 多 worker 并发
/// `append_event` 同一父 journal）。修前必红。
#[test]
fn s2_fanout_workers_write_parent_journal_seq_continuous() {
    let d = tmp();
    let store = SessionStore::open(d.path(), None).expect("开库");
    let parent = Arc::new(store.create_session("父会话").expect("建会话").id);
    let workers = 8usize;
    let mut handles = Vec::new();
    for w in 0..workers {
        let parent = Arc::clone(&parent);
        let dir = d.path().to_path_buf();
        handles.push(std::thread::spawn(move || {
            // 批量 fanout 每 worker 独立 store 实例（形态同 run.rs 批量臂）。
            let st = SessionStore::open(&dir, None).expect("开库");
            for i in 0..8 {
                st.append_event(
                    &parent,
                    "delegate.finished",
                    serde_json::json!({ "worker": w, "i": i, "async": true }),
                )
                .expect("父 journal 写不得失败");
            }
        }));
    }
    for h in handles {
        h.join().expect("线程不得 panic");
    }
    let store = SessionStore::open(d.path(), None).expect("重开");
    assert_seq_continuous(&store, &parent);
}

