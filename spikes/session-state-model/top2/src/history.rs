//! 候选 A′ 的**结构共享历史链**（自研，**不引入 `im` 等新 crate**）。
//!
//! 结构：按块（chunk，`CHUNK = 64`）组织的持久化**单向链**，尾块采用 copy-on-write：
//!
//! - `push`：复制尾块（≤ `CHUNK` 个 `Arc` 指针）+ 建 1 个新块 ⇒ **O(1) 摊销**，
//!   与历史总长 **无关**；
//! - `truncate(n)`（分支/fork 的入口）：整块前缀直接**复用**（只复制 `Arc<HistoryNode>` 指针），
//!   目标落在某块内时仅复制该块的 **≤ `CHUNK` 个指针** ⇒ 与历史总长 **无关**；
//! - 消息体本身**永不深拷贝**（`Arc<MessageBody>` 指针级共享）。
//!
//! 这就是草案 A′ 的「分支/历史用结构共享快照」；代价是「两套表示需边界清晰」——
//! 边界在 `Session` 里由 `MsgRef::{Base, Arena}` 显式表达。

use crate::MessageBody;
use crate::ledger;
use core::mem::size_of;
use std::sync::Arc;

/// 块大小。选 64：fork 的最坏额外成本 = 64 个指针（常数），而链长 = n/64。
pub const CHUNK: usize = 64;

#[derive(Debug)]
enum HistoryNode {
    Empty,
    Chunk {
        bodies: Arc<[Arc<MessageBody>]>,
        parent: Arc<HistoryNode>,
        /// 本块及其所有祖先覆盖的消息总数（= 本块末元素的下一个序号）。
        len: usize,
    },
}

/// 持久化历史（值语义：`clone` 只复制 `Arc` 指针）。
#[derive(Debug)]
pub struct History {
    head: Arc<HistoryNode>,
    len: usize,
}

impl Default for History {
    fn default() -> Self {
        Self::new()
    }
}

impl Clone for History {
    fn clone(&self) -> Self {
        // 结构共享：只复制根指针
        ledger::record_arc_clone();
        Self {
            head: Arc::clone(&self.head),
            len: self.len,
        }
    }
}

impl History {
    pub fn new() -> Self {
        Self {
            head: Arc::new(HistoryNode::Empty),
            len: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// 链上块数（= ⌈n / CHUNK⌉ 量级；用于证据表）。
    pub fn chunk_count(&self) -> usize {
        let mut count = 0;
        let mut node = &self.head;
        loop {
            match &**node {
                HistoryNode::Empty => return count,
                HistoryNode::Chunk { parent, .. } => {
                    count += 1;
                    node = parent;
                }
            }
        }
    }

    /// 追加一条：尾块 copy-on-write。**分配/拷贝量与历史总长无关**。
    pub fn push(&mut self, body: Arc<MessageBody>) {
        let (mut bodies, parent, prefix_len) = match &*self.head {
            HistoryNode::Empty => (Vec::new(), Arc::clone(&self.head), 0),
            HistoryNode::Chunk {
                bodies,
                parent,
                len,
            } if bodies.len() < CHUNK => {
                // 尾块未满 ⇒ 复制该块（≤ CHUNK 个指针）后追加
                (bodies.to_vec(), Arc::clone(parent), len - bodies.len())
            }
            HistoryNode::Chunk { len, .. } => {
                // 尾块已满 ⇒ 开新块
                (Vec::new(), Arc::clone(&self.head), *len)
            }
        };
        let copied = bodies.len();
        for _ in 0..copied {
            ledger::record_arc_clone();
        }
        bodies.push(body);
        let bodies: Arc<[Arc<MessageBody>]> = bodies.into();
        ledger::record_alloc(
            bodies.len() * size_of::<Arc<MessageBody>>() + size_of::<HistoryNode>(),
        );
        self.head = Arc::new(HistoryNode::Chunk {
            bodies,
            parent,
            len: prefix_len + copied + 1,
        });
        self.len += 1;
    }

    /// 取第 `index` 条（0 起）。O(块数)。
    pub fn get(&self, index: usize) -> Option<Arc<MessageBody>> {
        let mut node = &self.head;
        loop {
            match &**node {
                HistoryNode::Empty => return None,
                HistoryNode::Chunk {
                    bodies,
                    parent,
                    len,
                } => {
                    let start = len - bodies.len();
                    if index >= start && index < *len {
                        ledger::record_arc_clone();
                        return Some(Arc::clone(&bodies[index - start]));
                    }
                    if index >= *len {
                        return None;
                    }
                    node = parent;
                }
            }
        }
    }

    /// 截取前 `len` 条：**结构共享**（整块复用 + 至多 1 个部分块复制 ≤ CHUNK 个指针）。
    pub fn truncate(&self, len: usize) -> Self {
        if len == 0 {
            return Self::new();
        }
        if len >= self.len {
            return self.clone();
        }
        let mut node = &self.head;
        loop {
            match &**node {
                HistoryNode::Empty => return Self::new(),
                HistoryNode::Chunk {
                    bodies,
                    parent,
                    len: covered,
                } => {
                    let start = covered - bodies.len();
                    if len > start {
                        // 目标落在本块内 ⇒ 只复制本块的前 (len - start) 个指针
                        let keep = len - start;
                        let mut partial: Vec<Arc<MessageBody>> = Vec::with_capacity(keep);
                        for body in &bodies[..keep] {
                            ledger::record_arc_clone();
                            partial.push(Arc::clone(body));
                        }
                        let partial: Arc<[Arc<MessageBody>]> = partial.into();
                        ledger::record_alloc(
                            partial.len() * size_of::<Arc<MessageBody>>()
                                + size_of::<HistoryNode>(),
                        );
                        ledger::record_arc_clone(); // parent 指针
                        return Self {
                            head: Arc::new(HistoryNode::Chunk {
                                bodies: partial,
                                parent: Arc::clone(parent),
                                len,
                            }),
                            len,
                        };
                    }
                    node = parent;
                }
            }
        }
    }

    /// 展开为 `Vec`（用于导出 / 比对；O(n) 指针复制，不复制消息体）。
    pub fn to_vec(&self) -> Vec<Arc<MessageBody>> {
        let mut out = Vec::with_capacity(self.len);
        for index in 0..self.len {
            if let Some(body) = self.get(index) {
                out.push(body);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(text: &str) -> Arc<MessageBody> {
        Arc::new(MessageBody {
            role: crate::Role::User,
            content: text.to_string(),
        })
    }

    #[test]
    fn push_get_and_chunking() {
        let mut history = History::new();
        assert!(history.is_empty());
        assert_eq!(history.get(0), None);
        for i in 0..(CHUNK * 2 + 5) {
            history.push(body(&format!("m{i}")));
        }
        assert_eq!(history.len(), CHUNK * 2 + 5);
        assert_eq!(history.chunk_count(), 3);
        for i in 0..history.len() {
            assert_eq!(history.get(i).expect("取到").content, format!("m{i}"));
        }
        assert_eq!(history.get(history.len()), None);
        assert_eq!(history.to_vec().len(), CHUNK * 2 + 5);
    }

    #[test]
    fn truncate_shares_prefix_and_costs_constant() {
        let mut history = History::new();
        for i in 0..(CHUNK * 4) {
            history.push(body(&format!("m{i}")));
        }
        // 块边界处截断：整块复用（0 个元素指针复制）
        let aligned = history.truncate(CHUNK * 2);
        assert_eq!(aligned.len(), CHUNK * 2);
        assert_eq!(aligned.chunk_count(), 2);
        // 块内截断：仅复制 ≤ CHUNK 个指针
        let unaligned = history.truncate(CHUNK * 2 + 3);
        assert_eq!(unaligned.len(), CHUNK * 2 + 3);
        assert_eq!(unaligned.chunk_count(), 3);
        for i in 0..unaligned.len() {
            assert_eq!(unaligned.get(i).expect("取到").content, format!("m{i}"));
        }
        // 边界
        assert_eq!(history.truncate(0).len(), 0);
        assert_eq!(history.truncate(history.len()).len(), history.len());
        assert_eq!(history.truncate(history.len() + 10).len(), history.len());
    }

    #[test]
    fn truncate_cost_does_not_grow_with_history_size() {
        let mut small = History::new();
        for i in 0..(CHUNK * 2) {
            small.push(body(&format!("m{i}")));
        }
        let mut large = History::new();
        for i in 0..(CHUNK * 32) {
            large.push(body(&format!("m{i}")));
        }
        // 同样的"块内偏移"下，截断成本必须与总长无关
        let offset = 7;
        ledger::reset();
        let cut_small = small.truncate(CHUNK + offset);
        let small_cost = ledger::snapshot();
        ledger::reset();
        let cut_large = large.truncate(CHUNK * 16 + offset);
        let large_cost = ledger::snapshot();
        assert_eq!(cut_small.len(), CHUNK + offset);
        assert_eq!(cut_large.len(), CHUNK * 16 + offset);
        assert_eq!(
            small_cost.alloc_bytes, large_cost.alloc_bytes,
            "截断成本必须与历史总长无关: {small_cost:?} vs {large_cost:?}"
        );
        assert_eq!(small_cost.arc_clones, large_cost.arc_clones);
        assert!(
            large_cost.arc_clones <= CHUNK + 2,
            "截断只应复制 ≤ CHUNK 个指针: {large_cost:?}"
        );
        assert_eq!(large_cost.payload_bytes_copied, 0, "消息体绝不深拷贝");
    }

    #[test]
    fn clone_is_pointer_level() {
        let mut history = History::new();
        for i in 0..(CHUNK * 3) {
            history.push(body(&format!("m{i}")));
        }
        ledger::reset();
        let copy = history.clone();
        let cost = ledger::snapshot();
        assert_eq!(copy.len(), history.len());
        assert_eq!(cost.arc_clones, 1, "clone 只复制根指针");
        assert_eq!(cost.alloc_bytes, 0);
        assert_eq!(cost.payload_bytes_copied, 0);
    }
}
