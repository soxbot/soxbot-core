//! 状态读取族(#171 T2 / Epic #171 §4.2 / AC-3)。
//!
//! 判据(逐条对应 AC):
//! * `GetState` ⇒ [`state_snapshot_for`]:会话元数据 + 最近 run 状态 + 两臂深度;
//! * `GetMessages` ⇒ [`message_page_for`]:journal 消息分页——游标 = journal seq
//!   (`after_seq` 之后升序、至多 `limit`),`next_cursor` = 本页末条 seq,
//!   `has_more` 收敛判定;
//! * 会话不存在 ⇒ `None`(路由层转 `Error(NOT_FOUND)` fail-closed——读取无排队语义)。
//!
//! 本模块是**纯读面**(不写任何状态),直接消费
//! [`soxbot_core::session::SessionStore`] 既有读取 API
//! (`get` / `load_raw_messages_with_seq`),单一真源不复制。

use soxbot_core::session::SessionStore;
use soxbot_core::session::model::Role;
use soxbot_protocol::v1;

/// 分页默认页大小(`limit=0` 时;契约钉板见 client.proto)。
pub const DEFAULT_PAGE_LIMIT: usize = 100;
/// 分页上限(超出按此截断;防一次拉爆内存——journal 行含全文)。
pub const MAX_PAGE_LIMIT: usize = 500;

/// `Role` → wire 小写串(与 journal 序列化面同源——`serde(rename_all)` 判例)。
#[must_use]
pub fn role_to_wire(role: &Role) -> &'static str {
    match role {
        Role::User => "user",
        Role::Assistant => "assistant",
        Role::Tool => "tool",
        Role::System => "system",
    }
}

/// `RunState` → wire 小写串(**复用** `RunState::as_str` 单一真源——不复制映射)。
#[must_use]
pub fn run_state_to_wire(state: &soxbot_core::session::model::RunState) -> &'static str {
    state.as_str()
}

/// 构造 `StateSnapshot`(会话不存在 ⇒ `None`);两臂深度由调用方注入(队列在 runtime 层)。
#[must_use]
pub fn state_snapshot_for(
    store: &SessionStore,
    session_id: &str,
    steer_depth: u32,
    follow_up_depth: u32,
) -> Option<v1::StateSnapshot> {
    let view = store.get(session_id).ok()?;
    let last_run = view.runs.last();
    Some(v1::StateSnapshot {
        session_id: view.meta.id,
        title: view.meta.title,
        session_status: match view.meta.status {
            soxbot_core::session::model::SessionStatus::Active => "active".into(),
            soxbot_core::session::model::SessionStatus::Archived => "archived".into(),
        },
        message_count: view.meta.message_count,
        last_run_state: last_run
            .map(|r| run_state_to_wire(&r.state).to_string())
            .unwrap_or_default(),
        last_run_id: last_run.map(|r| r.id.clone()).unwrap_or_default(),
        steer_depth,
        follow_up_depth,
        updated_at_ms: view.meta.updated_at_ms,
    })
}

/// 构造 `MessagePage`(会话不存在 ⇒ `None`;游标语义见模块文档)。
#[must_use]
pub fn message_page_for(
    store: &SessionStore,
    session_id: &str,
    after_seq: u64,
    limit: u32,
) -> Option<v1::MessagePage> {
    // 会话存在性校验(fail-closed;load_raw 对不存在会话会建空 journal ⇒ 先显式 get)。
    store.get(session_id).ok()?;
    let limit_usize = match limit {
        0 => DEFAULT_PAGE_LIMIT,
        n => (n as usize).min(MAX_PAGE_LIMIT),
    };
    let all = store
        .load_raw_messages_with_seq(session_id)
        .ok()?
        .into_iter()
        .filter(|m| m.seq > after_seq)
        .collect::<Vec<_>>();
    let has_more = all.len() > limit_usize;
    let page: Vec<v1::JournalMessage> = all
        .into_iter()
        .take(limit_usize)
        .map(|m| v1::JournalMessage {
            seq: m.seq,
            ts_ms: m.ts_ms,
            role: role_to_wire(&m.role).to_string(),
            text: m.text,
            is_tool_output: m.is_tool_output,
        })
        .collect();
    let next_cursor = page.last().map_or(after_seq, |m| m.seq);
    Some(v1::MessagePage {
        session_id: session_id.to_string(),
        messages: page,
        next_cursor,
        has_more,
    })
}

/// `SessionMeta` → wire 投影(fork / import 应答体;#171 T4)。
///
/// ★ fork / import 返回的 `dest_meta` 是 create_session 时的快照(message_count=0,
/// 复制计数在之后的 DB UPDATE 里)——本投影**按 id 回读 DB 真值**,计数/时间不撒谎;
/// 回读失败(理论不可达——刚创建)⇒ 退回传入 meta(不放大故障)。
#[must_use]
pub fn meta_to_wire(
    store: &SessionStore,
    meta: &soxbot_core::session::model::SessionMeta,
) -> v1::SessionMetaInfo {
    let meta = store
        .get(&meta.id)
        .map(|v| v.meta)
        .unwrap_or_else(|_| meta.clone());
    v1::SessionMetaInfo {
        session_id: meta.id.clone(),
        title: meta.title.clone(),
        session_status: match meta.status {
            soxbot_core::session::model::SessionStatus::Active => "active".into(),
            soxbot_core::session::model::SessionStatus::Archived => "archived".into(),
        },
        created_at_ms: meta.created_at_ms,
        updated_at_ms: meta.updated_at_ms,
        message_count: meta.message_count,
    }
}

/// `session.tree` 投影(会话不存在 ⇒ `None`;journal 打不开 ⇒ 同——读取面 fail-closed)。
///
/// 与 TUI `/tree` **同源同构**:node.finished 终态行 + 最近 run 终态
///(`run.finished` / `run.failed` / `run.cancelled`)。
#[must_use]
pub fn tree_graph_for(store: &SessionStore, session_id: &str) -> Option<v1::TreeGraph> {
    store.get(session_id).ok()?;
    let j = soxbot_core::session::SessionJournal::open(store.journal_path(session_id)).ok()?;
    let evs = j.events();
    let nodes = evs
        .iter()
        .filter(|e| e.kind == "node.finished")
        .map(|e| v1::TreeNode {
            node_id: e
                .payload
                .get("node_id")
                .and_then(|v| v.as_str())
                .unwrap_or("?")
                .to_string(),
            ok: e
                .payload
                .get("ok")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
        })
        .collect();
    let last_run_event = evs
        .iter()
        .rev()
        .find(|e| {
            matches!(
                e.kind.as_str(),
                "run.finished" | "run.failed" | "run.cancelled"
            )
        })
        .map(|e| e.kind.clone())
        .unwrap_or_default();
    Some(v1::TreeGraph {
        session_id: session_id.to_string(),
        nodes,
        last_run_event,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (std::path::PathBuf, SessionStore) {
        let dir = tempfile();
        let s = SessionStore::open(&dir, None).expect("open");
        (dir, s)
    }

    fn tempfile() -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let d = std::env::temp_dir().join(format!(
            "steer-state-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("mkdir");
        d
    }

    #[allow(dead_code)]
    fn tempdir() -> std::path::PathBuf {
        tempfile()
    }

    /// AC-3:GetState——元数据 + 最近 run + 队列深度透传。
    #[test]
    fn tc_ac3_1_state_snapshot() {
        let (_d, s) = store();
        let meta = s.create_session("测试会话").expect("create");
        let snap = state_snapshot_for(&s, &meta.id, 2, 1).expect("快照");
        assert_eq!(snap.session_id, meta.id);
        assert_eq!(snap.title, "测试会话");
        assert_eq!(snap.session_status, "active");
        assert_eq!(snap.message_count, 0);
        assert_eq!(snap.last_run_state, "", "无 run ⇒ 空串");
        assert_eq!(snap.steer_depth, 2);
        assert_eq!(snap.follow_up_depth, 1);
        // 起一个 run 后:最近 run 状态可见。
        let run = s.start_run(&meta.id).expect("run");
        s.mark_run(&run.id, soxbot_core::session::model::RunState::Running)
            .expect("mark");
        let snap2 = state_snapshot_for(&s, &meta.id, 0, 0).expect("快照2");
        assert_eq!(snap2.last_run_state, "running");
        assert_eq!(snap2.last_run_id, run.id);
        // 完成态。
        s.mark_run(&run.id, soxbot_core::session::model::RunState::Completed)
            .expect("mark2");
        let snap3 = state_snapshot_for(&s, &meta.id, 0, 0).expect("快照3");
        assert_eq!(snap3.last_run_state, "completed");
    }

    /// AC-3:会话不存在 ⇒ None(路由层转 NOT_FOUND)。
    #[test]
    fn tc_ac3_2_missing_session_is_none() {
        let (_d, s) = store();
        assert!(state_snapshot_for(&s, "ghost", 0, 0).is_none());
        assert!(message_page_for(&s, "ghost", 0, 100).is_none());
    }

    /// AC-3:GetMessages 分页——游标推进、升序、limit 截断、has_more、空页收敛。
    #[test]
    fn tc_ac3_3_message_pagination() {
        let (_d, s) = store();
        let meta = s.create_session("分页").expect("create");
        for i in 0..7 {
            s.append_message(
                &meta.id,
                soxbot_core::session::model::Role::User,
                &format!("消息{i}"),
            )
            .expect("append");
        }
        // 第一页:limit 3 ⇒ seq 1..3,has_more。
        let p1 = message_page_for(&s, &meta.id, 0, 3).expect("p1");
        assert_eq!(p1.messages.len(), 3);
        assert_eq!(p1.messages[0].seq, 1);
        assert_eq!(p1.messages[2].seq, 3);
        assert_eq!(p1.messages[2].text, "消息2");
        assert_eq!(p1.next_cursor, 3);
        assert!(p1.has_more);
        // 第二页:after_seq=3 ⇒ 4..6。
        let p2 = message_page_for(&s, &meta.id, 3, 3).expect("p2");
        assert_eq!(p2.messages.len(), 3);
        assert_eq!(p2.next_cursor, 6);
        assert!(p2.has_more);
        // 第三页:剩 1 条 ⇒ has_more=false。
        let p3 = message_page_for(&s, &meta.id, 6, 3).expect("p3");
        assert_eq!(p3.messages.len(), 1);
        assert_eq!(p3.messages[0].seq, 7);
        assert!(!p3.has_more);
        // 空页:next_cursor 回带请求游标、has_more=false(收敛)。
        let p4 = message_page_for(&s, &meta.id, 7, 3).expect("p4");
        assert!(p4.messages.is_empty());
        assert_eq!(p4.next_cursor, 7);
        assert!(!p4.has_more);
    }

    /// AC-3:limit=0 ⇒ 默认 100;limit>500 ⇒ 截 500(契约钉板)。
    #[test]
    fn tc_ac3_4_limit_clamping() {
        let (_d, s) = store();
        let meta = s.create_session("上限").expect("create");
        for i in 0..120 {
            s.append_message(
                &meta.id,
                soxbot_core::session::model::Role::User,
                &format!("m{i}"),
            )
            .expect("append");
        }
        let def = message_page_for(&s, &meta.id, 0, 0).expect("默认页");
        assert_eq!(def.messages.len(), DEFAULT_PAGE_LIMIT, "limit=0 ⇒ 100");
        assert!(def.has_more);
        let big = message_page_for(&s, &meta.id, 0, 10_000).expect("大页");
        assert_eq!(big.messages.len(), 120, "未到上限 ⇒ 全量");
        assert!(!big.has_more);
    }

    /// wire 投影:角色串与 provenance 透传。
    #[test]
    fn tc_ac3_5_role_and_provenance_projection() {
        assert_eq!(role_to_wire(&Role::User), "user");
        assert_eq!(role_to_wire(&Role::Assistant), "assistant");
        assert_eq!(role_to_wire(&Role::Tool), "tool");
        assert_eq!(role_to_wire(&Role::System), "system");
    }

    /// AC-5:tree 投影——node.finished 行 + 最近 run 终态(与 TUI /tree 同源)。
    #[test]
    fn tc_ac5_1_tree_graph_projection() {
        let (_d, s) = store();
        let meta = s.create_session("树").expect("create");
        // 无事件 ⇒ 空树(非 None——会话存在)。
        let empty = tree_graph_for(&s, &meta.id).expect("空树");
        assert!(empty.nodes.is_empty());
        assert_eq!(empty.last_run_event, "");
        // 派发 node.finished ×2 + run 终态(经 append_event——journal 真值)。
        s.append_event(
            &meta.id,
            "node.finished",
            serde_json::json!({"node_id": "n1", "ok": true}),
        )
        .expect("ev1");
        s.append_event(
            &meta.id,
            "node.finished",
            serde_json::json!({"node_id": "n2", "ok": false}),
        )
        .expect("ev2");
        s.append_event(&meta.id, "run.failed", serde_json::json!({"reason": "x"}))
            .expect("ev3");
        let g = tree_graph_for(&s, &meta.id).expect("树");
        assert_eq!(g.nodes.len(), 2);
        assert_eq!(g.nodes[0].node_id, "n1");
        assert!(g.nodes[0].ok);
        assert_eq!(g.nodes[1].node_id, "n2");
        assert!(!g.nodes[1].ok);
        assert_eq!(g.last_run_event, "run.failed");
    }

    /// AC-5:tree 目标会话不存在 ⇒ None(路由层转 NOT_FOUND)。
    #[test]
    fn tc_ac5_2_tree_missing_session_is_none() {
        let (_d, s) = store();
        assert!(tree_graph_for(&s, "ghost").is_none());
    }

    /// AC-5:meta_to_wire 投影字段逐一对齐(按 id 回读 DB 真值)。
    #[test]
    fn tc_ac5_3_meta_projection() {
        let (_d, s) = store();
        let meta = s.create_session("元数据").expect("create");
        s.append_message(&meta.id, Role::User, "一条")
            .expect("append");
        let w = meta_to_wire(&s, &meta);
        assert_eq!(w.session_id, meta.id);
        assert_eq!(w.title, "元数据");
        assert_eq!(w.session_status, "active");
        assert_eq!(w.created_at_ms, meta.created_at_ms);
        assert_eq!(w.message_count, 1, "回读 DB 真值(非快照 0)");
    }
}
