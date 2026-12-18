#![forbid(unsafe_code)]
//! # T0b-3 原型 · 候选 **A′（A + C 混合：主状态可变、历史结构共享）**
//!
//! 证据源依据：`spikes/session-state-model/drafts.md` →「A′ · A + C 混合」草案
//! （`dependencies: []` / `locks: none` / `non_send: no` / `fork: structural-sharing` /
//! `append: O(1)` / `persistence: sqlite-rows + jsonl-events` / 草案声明「内存安全级别 = none」）。
//!
//! ## 两套表示的边界（草案写的"代价"，本原型把它显式化）
//!
//! | 表示 | 承载 | 访问方式 |
//! |------|------|----------|
//! | `Arena<MessageNode>`（A 部分） | 本会话**自有**的追加（原地可变） | `MsgRef::Arena(idx)` |
//! | `History`（C 部分，`src/history.rs`） | **fork 继承的结构共享前缀** + 自有追加的镜像 | `MsgRef::Base(i)` |
//!
//! `fork` 走 `History::truncate` ⇒ **成本与历史总长无关**（整块复用 + 至多 1 个部分块复制 ≤ 64 个指针），
//! 这正是 A′ 相对 A 的差异点（A 的 fork 复制整个索引，O(前 缀长)）。
//!
//! 四场景（`tests/`，确定性、不依赖时间推进）：① 追加 ② 分支（含 `fork_bytes/state_bytes`）③ 持久化恢复
//! （SQLite 行 + JSONL 事件）④ async 并发。`spikes/` 原型豁免 95% 覆盖率（Issue #6 §4.3）。

pub mod arena;
pub mod history;
pub mod ledger;
pub mod persist;

use crate::arena::{Arena, Idx, SlotStatus};
use crate::history::History;
use std::fmt;
use std::sync::Arc;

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

/// 消息体（结构共享单元：fork / 快照只复制 `Arc` 指针）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageBody {
    pub role: Role,
    pub content: String,
}

/// 会话内消息引用的**边界枚举**：区分「继承的共享历史」与「自有可变状态」。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MsgRef {
    /// 第 `i` 条来自结构共享历史（`i < inherited`）。
    Base(u32),
    /// 自有可变 arena 中的节点。
    Arena(Idx<MessageNode>),
}

impl MsgRef {
    /// 持久化 key：`h{i}` / `a{slot}g{generation}`。
    pub fn to_key(self) -> String {
        match self {
            Self::Base(index) => format!("h{index}"),
            Self::Arena(idx) => format!("a{idx}"),
        }
    }

    pub fn parse_key(key: &str) -> Option<Self> {
        if let Some(rest) = key.strip_prefix('h') {
            return rest.parse::<u32>().ok().map(Self::Base);
        }
        let rest = key.strip_prefix('a')?;
        let (slot, generation) = rest.split_once('g')?;
        Some(Self::Arena(Idx::from_parts(
            slot.parse().ok()?,
            generation.parse().ok()?,
        )))
    }

    /// `Base` 的直接下标；`Arena` 返回槽位号（需会话上下文才是会话内序号）。
    pub fn raw_index(self) -> u32 {
        match self {
            Self::Base(index) => index,
            Self::Arena(idx) => idx.slot(),
        }
    }
}

impl fmt::Display for MsgRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_key())
    }
}

/// 可变主状态中的消息节点；`parent` 可跨表示（指向共享前缀或本 arena）。
#[derive(Debug)]
pub struct MessageNode {
    body: Arc<MessageBody>,
    parent: Option<MsgRef>,
}

impl Clone for MessageNode {
    /// 真实 clone 计数：只复制指针，不复制消息体。
    fn clone(&self) -> Self {
        ledger::record_arc_clone();
        Self {
            body: Arc::clone(&self.body),
            parent: self.parent,
        }
    }
}

impl MessageNode {
    /// 构造节点（恢复路径使用；`parent` 可跨表示）。
    pub(crate) fn new(body: Arc<MessageBody>, parent: Option<MsgRef>) -> Self {
        Self { body, parent }
    }

    pub fn body(&self) -> &MessageBody {
        &self.body
    }
    pub fn shared_body(&self) -> Arc<MessageBody> {
        ledger::record_arc_clone();
        Arc::clone(&self.body)
    }
    pub fn parent(&self) -> Option<MsgRef> {
        self.parent
    }
}

/// 会话：A（可变 arena） + C（结构共享历史）混合。
#[derive(Debug, Default)]
pub struct Session {
    /// A 部分：本会话自有追加（原地可变）。
    arena: Arena<MessageNode>,
    /// C 部分：继承前缀 + 自有追加的镜像。
    base: History,
    /// fork 时继承的消息数（`base[0..inherited]` 即共享前缀）。
    inherited: usize,
    head: Option<MsgRef>,
    branches: Vec<MsgRef>,
}

impl Session {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.base.len()
    }
    pub fn is_empty(&self) -> bool {
        self.base.is_empty()
    }
    pub fn head(&self) -> Option<MsgRef> {
        self.head
    }
    pub fn branches(&self) -> &[MsgRef] {
        &self.branches
    }
    pub fn inherited(&self) -> usize {
        self.inherited
    }
    /// 共享历史的链上块数（证据用；**不参与 `persist::compare`** —— 分块拓扑是实现细节）。
    pub fn chunk_count(&self) -> usize {
        self.base.chunk_count()
    }

    /// 会话内序号 → 引用。
    pub fn index_to_ref(&self, index: usize) -> Option<MsgRef> {
        if index >= self.len() {
            return None;
        }
        if index < self.inherited {
            return Some(MsgRef::Base(index as u32));
        }
        self.arena.idx_at(index - self.inherited).map(MsgRef::Arena)
    }

    /// 引用 → 会话内序号（校验存活）。
    pub fn index_of(&self, id: MsgRef) -> Option<usize> {
        match id {
            MsgRef::Base(index) => {
                let index = index as usize;
                (index < self.inherited && index < self.len()).then_some(index)
            }
            MsgRef::Arena(idx) => self.arena.get(idx).map(|_| self.inherited + idx.index()),
        }
    }

    /// 读取消息体（结构共享 ⇒ 交付 `Arc` 指针）。
    pub fn body(&self, id: MsgRef) -> Option<Arc<MessageBody>> {
        match id {
            MsgRef::Base(index) => {
                let index = index as usize;
                if index < self.inherited {
                    self.base.get(index)
                } else {
                    None
                }
            }
            MsgRef::Arena(idx) => self.arena.get(idx).map(MessageNode::shared_body),
        }
    }

    pub fn parent_of(&self, id: MsgRef) -> Option<Option<MsgRef>> {
        match id {
            MsgRef::Base(index) => {
                self.index_of(id)?;
                Some(if index == 0 {
                    None
                } else {
                    Some(MsgRef::Base(index - 1))
                })
            }
            MsgRef::Arena(idx) => self.arena.get(idx).map(|node| node.parent),
        }
    }

    /// 追加：A 部分原地 push + C 部分尾块 copy-on-write（两者皆 O(1)）。
    pub fn append(&mut self, role: Role, content: &str) -> MsgRef {
        let body = Arc::new(MessageBody {
            role,
            content: content.to_string(),
        });
        ledger::record_alloc(
            2 * std::mem::size_of::<usize>() + std::mem::size_of::<MessageBody>() + content.len(),
        );
        let parent = self.head;
        ledger::record_arc_clone(); // arena 节点与历史链共享同一 body
        let node = MessageNode {
            body: Arc::clone(&body),
            parent,
        };
        let idx = self.arena.push(node);
        self.base.push(body);
        let id = MsgRef::Arena(idx);
        self.head = Some(id);
        id
    }

    /// 从历史消息 fork：**整块结构共享**（`History::truncate`），成本与历史总长无关。
    pub fn fork_from(&self, from: MsgRef) -> Option<Self> {
        let index = self.index_of(from)?;
        let base = self.base.truncate(index + 1);
        Some(Self {
            arena: Arena::new(),
            base,
            inherited: index + 1,
            head: Some(MsgRef::Base(index as u32)),
            branches: Vec::new(),
        })
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (MsgRef, Arc<MessageBody>)> + '_ {
        (0..self.len()).filter_map(|index| {
            Some((
                self.index_to_ref(index)?,
                self.body(self.index_to_ref(index)?)?,
            ))
        })
    }

    pub(crate) fn record_branch(&mut self, from: MsgRef) {
        if !self.branches.contains(&from) {
            self.branches.push(from);
        }
    }

    // —— 恢复路径原语（persist 使用）——

    /// 恢复：把前缀消息推入共享历史（不建 arena 节点）。
    pub(crate) fn restore_base(&mut self, inherited: usize, bodies: &[Arc<MessageBody>]) {
        self.inherited = inherited;
        for body in bodies {
            self.base.push(Arc::clone(body));
        }
    }

    /// 恢复：把自有消息推入 arena，并同步镜像到共享历史。
    pub(crate) fn restore_arena(&mut self, node: MessageNode, generation: u32) -> MsgRef {
        let body = node.shared_body();
        let idx = self.arena.push_with_generation(node, generation);
        self.base.push(body);
        MsgRef::Arena(idx)
    }

    pub(crate) fn set_head(&mut self, head: Option<MsgRef>) {
        self.head = head;
    }
}

#[derive(Debug)]
pub struct SessionSlot {
    pub label: String,
    pub session: Session,
    /// fork 来源：`(父会话, 分叉点)`。
    pub origin: Option<(SessionId, MsgRef)>,
}

impl SessionSlot {
    fn new(label: String, session: Session, origin: Option<(SessionId, MsgRef)>) -> Self {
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
    NoSuchMessage(MsgRef),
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

/// 会话容器（单一所有者；无锁、无内部可变性）。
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

    /// 操作 1：关闭会话（generation 递增 ⇒ 旧句柄失效）。
    pub fn close(&mut self, id: SessionId) -> bool {
        self.sessions.remove(id).is_some()
    }

    /// 操作 2：追加消息。
    pub fn append(
        &mut self,
        id: SessionId,
        role: Role,
        content: &str,
    ) -> Result<MsgRef, StoreError> {
        let slot = self
            .sessions
            .get_mut(id)
            .ok_or(StoreError::NoSuchSession(id))?;
        Ok(slot.session.append(role, content))
    }

    /// 操作 3：从历史消息 fork（结构共享）。
    pub fn fork(&mut self, id: SessionId, from: MsgRef) -> Result<SessionId, StoreError> {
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

    /// 操作 5：只读视图。
    pub fn view(&self, id: SessionId) -> Result<SessionView<'_>, StoreError> {
        let slot = self.sessions.get(id).ok_or(StoreError::NoSuchSession(id))?;
        Ok(SessionView {
            id,
            label: &slot.label,
            session: &slot.session,
        })
    }

    /// 操作 6：装配前的会话快照（`Arc` 可跨任务共享；不暴露可变引用）。
    pub fn snapshot(&self, id: SessionId) -> Result<Arc<SessionSnapshot>, StoreError> {
        let slot = self.sessions.get(id).ok_or(StoreError::NoSuchSession(id))?;
        let messages = slot
            .session
            .iter()
            .map(|(mid, body)| SnapMessage {
                id: mid,
                parent: slot.session.parent_of(mid).flatten(),
                body,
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

    pub fn label_of(&self, id: SessionId) -> Option<&str> {
        self.sessions.get(id).map(|slot| slot.label.as_str())
    }

    /// 操作 4：从持久化行恢复。
    pub fn from_rows(rows: &persist::SqliteRows) -> Result<Self, StoreError> {
        persist::restore_from_rows(rows)
    }

    /// 操作 4：从 JSONL 事件流恢复。
    pub fn from_events(events: &[persist::Event]) -> Result<Self, StoreError> {
        persist::restore_from_events(events)
    }

    /// 操作 4：**同时**用行与事件恢复并交叉校验。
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

/// 只读会话视图（操作 5）。结构共享 ⇒ 消息体以 `Arc` 交付。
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
    pub fn head(&self) -> Option<MsgRef> {
        self.session.head()
    }
    pub fn branches(&self) -> &'a [MsgRef] {
        self.session.branches()
    }
    pub fn inherited(&self) -> usize {
        self.session.inherited()
    }
    pub fn body(&self, id: MsgRef) -> Option<Arc<MessageBody>> {
        self.session.body(id)
    }
    pub fn content(&self, id: MsgRef) -> Option<String> {
        self.session.body(id).map(|body| body.content.clone())
    }
    pub fn iter(&self) -> impl Iterator<Item = (MsgRef, Arc<MessageBody>)> + 'a {
        self.session.iter()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSnapshot {
    pub id: SessionId,
    pub label: String,
    pub head: Option<MsgRef>,
    pub branches: Vec<MsgRef>,
    pub messages: Vec<SnapMessage>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapMessage {
    pub id: MsgRef,
    pub parent: Option<MsgRef>,
    pub body: Arc<MessageBody>,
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
        let view = store.view(sid).expect("view");
        assert_eq!(view.len(), 2);
        assert_eq!(view.inherited(), 0);
        assert_eq!(view.content(a).as_deref(), Some("hi"));
        assert_eq!(view.content(b).as_deref(), Some("yo"));
        let snapshot = store.snapshot(sid).expect("snapshot");
        assert_eq!(snapshot.messages.len(), 2);
        assert_eq!(snapshot.messages[1].parent, Some(a));
        assert_eq!(snapshot.messages[0].body.content, "hi");
        assert!(store.close(sid));
        let gone = store.view(sid);
        assert!(
            matches!(gone, Err(StoreError::NoSuchSession(_))),
            "{gone:?}"
        );
    }

    #[test]
    fn fork_shares_prefix_and_keeps_stable_refs() {
        let mut store = SessionStore::new();
        let sid = store.create("s");
        let mut ids = Vec::new();
        for i in 0..(crate::history::CHUNK * 2 + 3) {
            ids.push(
                store
                    .append(sid, Role::User, &format!("m{i}"))
                    .expect("append"),
            );
        }
        let fork_point = ids[70];
        let child = store.fork(sid, fork_point).expect("fork");
        let view = store.view(child).expect("view");
        assert_eq!(view.len(), 71);
        assert_eq!(
            view.inherited(),
            71,
            "子会话整体继承共享前缀（0 个自有节点）"
        );
        assert_eq!(view.head(), Some(MsgRef::Base(70)));
        assert_eq!(view.content(MsgRef::Base(0)).as_deref(), Some("m0"));
        assert_eq!(view.content(MsgRef::Base(70)).as_deref(), Some("m70"));
        assert_eq!(
            store.view(sid).expect("view").len(),
            crate::history::CHUNK * 2 + 3
        );
        // 子会话追加 ⇒ 进入自有 arena，序号继续
        let appended = store
            .append(child, Role::Assistant, "child")
            .expect("append");
        assert_eq!(appended, MsgRef::Arena(Idx::from_parts(0, 1)));
        let view = store.view(child).expect("view");
        assert_eq!(view.len(), 72);
        assert_eq!(view.inherited(), 71);
        assert_eq!(view.content(appended).as_deref(), Some("child"));
        assert_eq!(
            store.view(sid).expect("view").len(),
            crate::history::CHUNK * 2 + 3
        );
    }

    #[test]
    fn msg_ref_key_roundtrip() {
        let arena_idx = Idx::<MessageNode>::from_parts(3, 1);
        assert_eq!(MsgRef::Base(7).to_key(), "h7");
        assert_eq!(MsgRef::Arena(arena_idx).to_key(), "a3g1");
        assert_eq!(MsgRef::parse_key("h7"), Some(MsgRef::Base(7)));
        assert_eq!(MsgRef::parse_key("a3g1"), Some(MsgRef::Arena(arena_idx)));
        assert_eq!(MsgRef::parse_key("3g1"), None);
        assert_eq!(MsgRef::parse_key("hx"), None);
        assert_eq!(MsgRef::parse_key("a3"), None);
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
        let rejected = store.append(old, Role::User, "x");
        assert!(
            matches!(rejected, Err(StoreError::NoSuchSession(_))),
            "过期句柄必须被拒绝: {rejected:?}"
        );
    }
}
