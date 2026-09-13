#![forbid(unsafe_code)]
//! # T0b-3 原型 · 候选 **A（arena + 稳定索引，generation 防 ABA）**
//!
//! 证据源依据：`spikes/session-state-model/drafts.md` →「A · arena + 稳定索引」草案
//! （`dependencies: []` / `locks: none` / `non_send: no` / `fork: structural-sharing` /
//! `append: O(1)` / `persistence: sqlite-rows + jsonl-events` / 草案声明「内存安全级别 = none」）。
//!
//! 四场景（均在本 crate 的 `tests/` 内，确定性、不依赖时间推进）：
//! ① 追加消息 ② 分支（含 `fork_bytes / state_bytes` 证据）③ 持久化恢复（SQLite 行 + JSONL 事件）
//! ④ async 并发（`tokio` 多任务）。
//!
//! **范围声明（如实）**：会话被建模为「线性消息列表 + 跨会话 fork 记录」，不是完整消息树；
//! 完整树形 `/tree` 渲染属 T3。`spikes/` 原型豁免 95% 覆盖率（Issue #6 §4.3）。

pub mod arena;
pub mod ledger;
pub mod persist;

use crate::arena::{Arena, Idx, SlotStatus};
use std::fmt;
use std::sync::Arc;

/// 消息稳定索引（会话内 arena 的槽位；本原型公开 API 只追加不回收 ⇒ generation 恒为 1）。
pub type MsgId = Idx<MessageNode>;
/// 会话稳定索引（**generation 在本 arena 上被真实复用与校验**）。
pub type SessionId = Idx<SessionSlot>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::User => "user",
            Self::Assistant => "assistant",
            Self::Tool => "tool",
        }
    }
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "system" => Some(Self::System),
            "user" => Some(Self::User),
            "assistant" => Some(Self::Assistant),
            "tool" => Some(Self::Tool),
            _ => None,
        }
    }
}

/// 消息体（**结构共享的单元**：fork / 快照只复制其 `Arc` 指针）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageBody {
    pub role: Role,
    pub content: String,
}

/// 消息节点：`parent` 指向同会话内的前一条消息（线性链）。
#[derive(Debug)]
pub struct MessageNode {
    body: Arc<MessageBody>,
    parent: Option<MsgId>,
}

impl Clone for MessageNode {
    /// **真实 clone 计数**：结构共享时只复制指针，不复制消息体。
    fn clone(&self) -> Self {
        ledger::record_arc_clone();
        Self {
            body: Arc::clone(&self.body),
            parent: self.parent,
        }
    }
}

impl MessageNode {
    /// 构造节点（恢复路径使用；`Arc` 由调用方提供以复用记账逻辑）。
    pub(crate) fn new(body: Arc<MessageBody>, parent: Option<MsgId>) -> Self {
        Self { body, parent }
    }

    pub fn body(&self) -> &MessageBody {
        &self.body
    }
    pub fn shared_body(&self) -> Arc<MessageBody> {
        ledger::record_arc_clone();
        Arc::clone(&self.body)
    }
    pub fn parent(&self) -> Option<MsgId> {
        self.parent
    }
}

/// 会话：可变、原地追加（草案 A 的「single-owner」主状态）。
#[derive(Debug, Default)]
pub struct Session {
    nodes: Arena<MessageNode>,
    head: Option<MsgId>,
    /// 被哪些历史消息 `fork` 过（供 `/tree` `/clone` 记录分支点）。
    branches: Vec<MsgId>,
}

impl Session {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
    pub fn head(&self) -> Option<MsgId> {
        self.head
    }
    pub fn branches(&self) -> &[MsgId] {
        &self.branches
    }

    /// 追加一条消息：`O(1)`（arena 追加；容量翻倍时摊还）。
    pub fn append(&mut self, role: Role, content: &str) -> MsgId {
        let body = Arc::new(MessageBody {
            role,
            content: content.to_string(),
        });
        // 分配记账：ArcInner 头 + MessageBody + content 字节（content.to_string() 恰为 len 容量）
        ledger::record_alloc(
            size_of_arc_inner::<MessageBody>() + size_of::<MessageBody>() + content.len(),
        );
        let id = self.nodes.push(MessageNode {
            body,
            parent: self.head,
        });
        self.head = Some(id);
        id
    }

    /// 从历史消息 `from` 分叉：**结构共享（复用消息体 `Arc`，仅复制索引）**。
    pub fn fork_from(&self, from: MsgId) -> Option<Self> {
        if self.nodes.status(from) != SlotStatus::Live {
            return None;
        }
        let cutoff = from.index();
        let mut nodes = Arena::with_capacity(cutoff + 1);
        for (idx, node) in self.nodes.iter() {
            if idx.index() > cutoff {
                break;
            }
            // 沿用原句柄（generation 一并保持）⇒ fork 后稳定索引不变
            nodes.push_like(node.clone(), idx);
        }
        Some(Self {
            nodes,
            head: Some(from),
            branches: Vec::new(),
        })
    }

    pub fn body(&self, id: MsgId) -> Option<&Arc<MessageBody>> {
        self.nodes.get(id).map(|node| &node.body)
    }

    /// 追加已构造好的节点并**指定 generation**（恢复持久化行时保持原稳定索引）。
    pub(crate) fn push_node(&mut self, node: MessageNode, generation: u32) -> MsgId {
        self.nodes.push_with_generation(node, generation)
    }

    pub(crate) fn set_head(&mut self, head: Option<MsgId>) {
        self.head = head;
    }
    pub fn parent_of(&self, id: MsgId) -> Option<Option<MsgId>> {
        self.nodes.get(id).map(|node| node.parent)
    }
    pub(crate) fn iter(&self) -> impl Iterator<Item = (MsgId, &MessageNode)> {
        self.nodes.iter()
    }
    pub(crate) fn record_branch(&mut self, from: MsgId) {
        if !self.branches.contains(&from) {
            self.branches.push(from);
        }
    }
}

/// 会话槽位（放在 `Arena<SessionSlot>` 里；`generation` 由 arena 维护）。
#[derive(Debug)]
pub struct SessionSlot {
    pub label: String,
    pub session: Session,
    /// fork 来源：`(父会话 key, 分叉点消息 key)`。
    pub origin: Option<(SessionId, MsgId)>,
}

impl SessionSlot {
    fn new(label: String, session: Session, origin: Option<(SessionId, MsgId)>) -> Self {
        Self {
            label,
            session,
            origin,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    NoSuchSession(SessionId),
    NoSuchMessage(MsgId),
    Persist(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSuchSession(id) => write!(f, "会话不存在或句柄过期: {id}"),
            Self::NoSuchMessage(id) => write!(f, "消息不存在: {id}"),
            Self::Persist(msg) => write!(f, "持久化失败: {msg}"),
        }
    }
}

impl std::error::Error for StoreError {}

/// 会话容器（草案 A 的「状态集中于 Arena」；单一所有者，无锁、无内部可变性）。
#[derive(Debug, Default)]
pub struct SessionStore {
    sessions: Arena<SessionSlot>,
}

impl SessionStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// 操作 1：创建会话。
    pub fn create(&mut self, label: &str) -> SessionId {
        self.sessions
            .insert(SessionSlot::new(label.to_string(), Session::new(), None))
    }

    /// 操作 1：关闭会话（槽位回收；generation 递增 ⇒ 旧句柄立即失效）。
    pub fn close(&mut self, id: SessionId) -> bool {
        self.sessions.remove(id).is_some()
    }

    /// 操作 2：追加消息。
    pub fn append(
        &mut self,
        id: SessionId,
        role: Role,
        content: &str,
    ) -> Result<MsgId, StoreError> {
        let slot = self
            .sessions
            .get_mut(id)
            .ok_or(StoreError::NoSuchSession(id))?;
        Ok(slot.session.append(role, content))
    }

    /// 操作 3：从历史消息 fork（结构共享）。
    pub fn fork(&mut self, id: SessionId, from: MsgId) -> Result<SessionId, StoreError> {
        let (label, child) = {
            let slot = self.sessions.get(id).ok_or(StoreError::NoSuchSession(id))?;
            let child = slot
                .session
                .fork_from(from)
                .ok_or(StoreError::NoSuchMessage(from))?;
            (format!("{}/fork@{}", slot.label, from), child)
        };
        self.sessions
            .get_mut(id)
            .ok_or(StoreError::NoSuchSession(id))?
            .session
            .record_branch(from);
        Ok(self
            .sessions
            .insert(SessionSlot::new(label, child, Some((id, from)))))
    }

    /// 操作 5：只读视图（供 TUI 渲染）；不暴露可变引用。
    pub fn view(&self, id: SessionId) -> Result<SessionView<'_>, StoreError> {
        let slot = self.sessions.get(id).ok_or(StoreError::NoSuchSession(id))?;
        Ok(SessionView {
            id,
            label: &slot.label,
            session: &slot.session,
        })
    }

    /// 操作 6：装配前的会话快照（不暴露可变引用；消息体 `Arc` 共享）。
    pub fn snapshot(&self, id: SessionId) -> Result<Arc<SessionSnapshot>, StoreError> {
        let slot = self.sessions.get(id).ok_or(StoreError::NoSuchSession(id))?;
        let messages = slot
            .session
            .iter()
            .map(|(mid, node)| SnapMessage {
                id: mid,
                parent: node.parent(),
                body: node.shared_body(),
            })
            .collect();
        Ok(Arc::new(SessionSnapshot {
            id,
            label: slot.label.clone(),
            head: slot.session.head(),
            branches: slot.session.branches().to_vec(),
            messages,
        }))
    }

    pub fn session_count(&self) -> usize {
        self.sessions.len()
    }

    pub fn status(&self, id: SessionId) -> SlotStatus {
        self.sessions.status(id)
    }

    /// 操作 4：从持久化行恢复（SQLite 行 → 内存模型）。见 `persist`。
    pub fn from_rows(rows: &persist::SqliteRows) -> Result<Self, StoreError> {
        persist::restore_from_rows(rows)
    }

    /// 操作 4：从 JSONL 事件流恢复。见 `persist`。
    pub fn from_events(events: &[persist::Event]) -> Result<Self, StoreError> {
        persist::restore_from_events(events)
    }

    /// 操作 4：**同时**使用 SQLite 行与 JSONL 事件恢复，并交叉校验两者一致。
    pub fn restore(
        rows: &persist::SqliteRows,
        events: &[persist::Event],
    ) -> Result<Self, StoreError> {
        let by_rows = persist::restore_from_rows(rows)?;
        let by_events = persist::restore_from_events(events)?;
        let report = persist::compare(&by_rows, &by_events);
        if report.is_equal() {
            Ok(by_rows)
        } else {
            Err(StoreError::Persist(format!(
                "SQLite 行与 JSONL 事件恢复结果不一致（比对 {} 个字段）: {:?}",
                report.fields_compared, report.mismatches
            )))
        }
    }
}

/// 只读会话视图（操作 5）。
#[derive(Debug)]
pub struct SessionView<'a> {
    id: SessionId,
    label: &'a str,
    session: &'a Session,
}

impl<'a> SessionView<'a> {
    pub fn id(&self) -> SessionId {
        self.id
    }
    pub fn label(&self) -> &'a str {
        self.label
    }
    pub fn len(&self) -> usize {
        self.session.len()
    }
    pub fn is_empty(&self) -> bool {
        self.session.is_empty()
    }
    pub fn head(&self) -> Option<MsgId> {
        self.session.head()
    }
    pub fn branches(&self) -> &'a [MsgId] {
        self.session.branches()
    }
    pub fn body(&self, id: MsgId) -> Option<&'a Arc<MessageBody>> {
        self.session.body(id)
    }
    pub fn content(&self, id: MsgId) -> Option<&'a str> {
        self.session.body(id).map(|body| body.content.as_str())
    }
    pub fn iter(&self) -> impl Iterator<Item = (MsgId, &'a Arc<MessageBody>)> + 'a {
        self.session.iter().map(|(id, node)| (id, &node.body))
    }
}

/// 会话快照（操作 6；`Send + Sync`，可跨任务共享，无需锁）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSnapshot {
    pub id: SessionId,
    pub label: String,
    pub head: Option<MsgId>,
    pub branches: Vec<MsgId>,
    pub messages: Vec<SnapMessage>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapMessage {
    pub id: MsgId,
    pub parent: Option<MsgId>,
    pub body: Arc<MessageBody>,
}

/// `Arc<T>` 的分配量（头 + 载荷），用于分配记账口径的可读表达。
fn size_of_arc_inner<T>() -> usize {
    2 * std::mem::size_of::<usize>() + std::mem::size_of::<T>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_view_snapshot_and_close() {
        let mut store = SessionStore::new();
        let sid = store.create("s");
        let a = store.append(sid, Role::User, "hi").expect("append");
        let b = store.append(sid, Role::Assistant, "yo").expect("append");
        assert_eq!(a.slot(), 0);
        assert_eq!(b.slot(), 1);
        let view = store.view(sid).expect("view");
        assert_eq!(view.len(), 2);
        assert_eq!(view.content(a), Some("hi"));
        assert_eq!(view.content(b), Some("yo"));
        assert_eq!(view.head(), Some(b));
        let snapshot = store.snapshot(sid).expect("snapshot");
        assert_eq!(snapshot.messages.len(), 2);
        assert_eq!(snapshot.messages[1].parent, Some(a));
        assert_eq!(snapshot.messages[0].body.content, "hi");
        assert!(store.close(sid));
        assert_eq!(store.view(sid).unwrap_err(), StoreError::NoSuchSession(sid));
    }

    #[test]
    fn fork_shares_body_but_copies_index() {
        let mut store = SessionStore::new();
        let sid = store.create("s");
        let mut ids = Vec::new();
        for i in 0..8 {
            ids.push(
                store
                    .append(sid, Role::User, &format!("m{i}"))
                    .expect("append"),
            );
        }
        let child = store.fork(sid, ids[3]).expect("fork");
        let child_view = store.view(child).expect("view");
        assert_eq!(child_view.len(), 4);
        assert_eq!(child_view.head(), Some(ids[3]));
        assert_eq!(child_view.content(ids[0]), Some("m0"));
        assert_eq!(store.view(sid).expect("view").len(), 8);
        assert_eq!(store.view(sid).expect("view").branches(), &[ids[3]]);
        assert_eq!(store.status(child), SlotStatus::Live);
        // 合法分叉点（末条消息）必须成功，且子会话长度 = 全量
        let last = store.fork(sid, ids[7]).expect("末条消息可作分叉点");
        assert_eq!(store.view(last).expect("view").len(), 8);
        // 越界消息句柄 → 明确错误
        let missing = Idx::<MessageNode>::from_parts(99, 1);
        assert_eq!(
            store.fork(sid, missing).unwrap_err(),
            StoreError::NoSuchMessage(missing)
        );
    }

    #[test]
    fn aborted_slot_reuse_is_rejected_and_reported_stale() {
        let mut store = SessionStore::new();
        let old = store.create("old");
        assert!(store.close(old));
        let new = store.create("new");
        assert_eq!(new.slot(), old.slot());
        assert_ne!(new.generation(), old.generation());
        assert_eq!(store.status(old), SlotStatus::Stale);
        assert_eq!(store.status(new), SlotStatus::Live);
        assert_eq!(
            store.append(old, Role::User, "x").unwrap_err(),
            StoreError::NoSuchSession(old)
        );
        assert_eq!(store.view(old).unwrap_err(), StoreError::NoSuchSession(old));
        assert_eq!(store.session_count(), 1);
    }
}
