//! 候选 A 的 arena + **稳定索引**（`slot` + `generation`，generation 防 ABA）。
//!
//! 依据 `spikes/session-state-model/drafts.md` 的 A 草案：
//! `SlotIdx = { slot: u32, generation: u32 }`；`Arena { slots, free }`。

use crate::ledger;
use core::fmt;
use core::marker::PhantomData;
use core::mem::size_of;

/// 句柄状态：用于把「不存在」与「被复用后的过期句柄（ABA）」区分开。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotStatus {
    /// 句柄有效且槽位存活。
    Live,
    /// 槽位已回收并复用 ⇒ 该句柄是过期句柄（generation 不匹配）。
    Stale,
    /// 槽位从未分配（越界）。
    Vacant,
}

/// 稳定索引：`slot` + `generation`。`PhantomData<fn() -> T>` 保证 `Send + Sync` 与 `T` 无关。
pub struct Idx<T> {
    slot: u32,
    generation: u32,
    _t: PhantomData<fn() -> T>,
}

impl<T> Idx<T> {
    pub fn from_parts(slot: u32, generation: u32) -> Self {
        Self {
            slot,
            generation,
            _t: PhantomData,
        }
    }
    pub fn slot(self) -> u32 {
        self.slot
    }
    pub fn generation(self) -> u32 {
        self.generation
    }
    /// 槽位序号（= 该 arena 内的插入次序，0 起）。
    pub fn index(self) -> usize {
        self.slot as usize
    }
}

impl<T> Clone for Idx<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Idx<T> {}
impl<T> PartialEq for Idx<T> {
    fn eq(&self, other: &Self) -> bool {
        self.slot == other.slot && self.generation == other.generation
    }
}
impl<T> Eq for Idx<T> {}
impl<T> core::hash::Hash for Idx<T> {
    fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
        self.slot.hash(state);
        self.generation.hash(state);
    }
}
impl<T> fmt::Debug for Idx<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Idx({}g{})", self.slot, self.generation)
    }
}
impl<T> fmt::Display for Idx<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}g{}", self.slot, self.generation)
    }
}

#[derive(Debug)]
struct Slot<T> {
    generation: u32,
    value: Option<T>,
}

/// 追加为主的 arena：`push` 顺序即插入次序；`remove` 回收槽位并**递增 generation**。
#[derive(Debug)]
pub struct Arena<T> {
    slots: Vec<Slot<T>>,
    free: Vec<u32>,
    live: usize,
}

impl<T> Default for Arena<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Arena<T> {
    pub fn new() -> Self {
        Self {
            slots: Vec::new(),
            free: Vec::new(),
            live: 0,
        }
    }

    pub fn with_capacity(capacity: usize) -> Self {
        let slots = Vec::with_capacity(capacity);
        ledger::record_alloc(slots.capacity() * size_of::<Slot<T>>());
        Self {
            slots,
            free: Vec::new(),
            live: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.live
    }

    pub fn is_empty(&self) -> bool {
        self.live == 0
    }

    pub fn status(&self, idx: Idx<T>) -> SlotStatus {
        match self.slots.get(idx.index()) {
            None => SlotStatus::Vacant,
            Some(slot) if slot.generation != idx.generation => SlotStatus::Stale,
            Some(slot) if slot.value.is_some() => SlotStatus::Live,
            Some(_) => SlotStatus::Vacant,
        }
    }

    pub fn get(&self, idx: Idx<T>) -> Option<&T> {
        let slot = self.slots.get(idx.index())?;
        if slot.generation != idx.generation {
            return None;
        }
        slot.value.as_ref()
    }

    pub fn get_mut(&mut self, idx: Idx<T>) -> Option<&mut T> {
        let slot = self.slots.get_mut(idx.index())?;
        if slot.generation != idx.generation {
            return None;
        }
        slot.value.as_mut()
    }

    /// 按槽位序号取值（不校验 generation；仅用于本 crate 的追加型 arena）。
    pub fn value_at(&self, position: usize) -> Option<&T> {
        self.slots.get(position)?.value.as_ref()
    }

    /// 按槽位序号取句柄。
    pub fn idx_at(&self, position: usize) -> Option<Idx<T>> {
        let slot = self.slots.get(position)?;
        slot.value.as_ref()?;
        Some(Idx::from_parts(position as u32, slot.generation))
    }

    /// 追加（新槽位 generation 从 1 起）。
    pub fn push(&mut self, value: T) -> Idx<T> {
        self.push_with_generation(value, 1)
    }

    /// 追加并**沿用** `like` 的 generation —— fork 时保持稳定索引不变（见 `Session::fork_from`）。
    pub fn push_like(&mut self, value: T, like: Idx<T>) -> Idx<T> {
        self.push_with_generation(value, like.generation)
    }

    pub fn push_with_generation(&mut self, value: T, generation: u32) -> Idx<T> {
        let position = self.slots.len() as u32;
        let before = self.slots.capacity();
        self.slots.push(Slot {
            generation,
            value: Some(value),
        });
        let after = self.slots.capacity();
        if after != before {
            ledger::record_alloc(after * size_of::<Slot<T>>());
        }
        self.live += 1;
        Idx::from_parts(position, generation)
    }

    /// 优先复用空闲槽位（generation 已在 `remove` 时递增 ⇒ 旧句柄自动失效）。
    pub fn insert(&mut self, value: T) -> Idx<T> {
        match self.free.pop() {
            Some(slot) => {
                let position = slot as usize;
                let generation = self.slots[position].generation;
                self.slots[position].value = Some(value);
                self.live += 1;
                Idx::from_parts(slot, generation)
            }
            None => self.push(value),
        }
    }

    /// 回收槽位；generation 递增使旧句柄变 `Stale`（防 ABA）。
    pub fn remove(&mut self, idx: Idx<T>) -> Option<T> {
        let position = idx.index();
        let slot = self.slots.get_mut(position)?;
        if slot.generation != idx.generation {
            return None;
        }
        let value = slot.value.take()?;
        self.live -= 1;
        if let Some(next) = slot.generation.checked_add(1) {
            slot.generation = next;
            self.free.push(idx.slot);
        }
        // generation 溢出（u32::MAX）⇒ 该槽位永久退役，不再复用（不 push 到 free）。
        Some(value)
    }

    /// 按槽位序号迭代存活元素。
    pub fn iter(&self) -> impl Iterator<Item = (Idx<T>, &T)> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(position, slot)| {
                slot.value
                    .as_ref()
                    .map(|value| (Idx::from_parts(position as u32, slot.generation), value))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_get_iter_and_status() {
        let mut arena: Arena<u32> = Arena::new();
        assert!(arena.is_empty());
        let a = arena.push(10);
        let b = arena.push(20);
        assert_eq!(a.slot(), 0);
        assert_eq!(a.generation(), 1);
        assert_eq!(arena.get(a), Some(&10));
        assert_eq!(arena.get(b), Some(&20));
        assert_eq!(arena.len(), 2);
        assert_eq!(arena.status(a), SlotStatus::Live);
        assert_eq!(arena.status(Idx::from_parts(9, 1)), SlotStatus::Vacant);
        let collected: Vec<u32> = arena.iter().map(|(_, v)| *v).collect();
        assert_eq!(collected, vec![10, 20]);
        *arena.get_mut(b).expect("live") = 21;
        assert_eq!(arena.get(b), Some(&21));
        assert_eq!(arena.idx_at(1), Some(b));
    }

    #[test]
    fn remove_then_aba_generation_rejects_stale_handle() {
        let mut arena: Arena<&str> = Arena::new();
        let old = arena.push("first");
        assert_eq!(arena.remove(old), Some("first"));
        assert_eq!(arena.status(old), SlotStatus::Stale);
        assert_eq!(arena.get(old), None);
        // 复用同一槽位 ⇒ 句柄 generation 不同，旧句柄依然失效
        let new = arena.insert("second");
        assert_eq!(new.slot(), old.slot());
        assert_ne!(new.generation(), old.generation());
        assert_eq!(arena.status(old), SlotStatus::Stale);
        assert_eq!(arena.status(new), SlotStatus::Live);
        assert_eq!(arena.get(new), Some(&"second"));
        assert_eq!(arena.get(old), None);
        assert_eq!(arena.remove(old), None);
        assert_eq!(arena.len(), 1);
    }

    #[test]
    fn push_like_keeps_stable_index() {
        let mut src: Arena<u32> = Arena::new();
        let ids: Vec<_> = (0..3).map(|i| src.push(i)).collect();
        let mut dst: Arena<u32> = Arena::with_capacity(3);
        for (idx, value) in src.iter() {
            assert_eq!(dst.push_like(*value, idx), idx);
        }
        for idx in &ids {
            assert_eq!(src.get(*idx), dst.get(*idx));
        }
        assert_eq!(dst.value_at(2), Some(&2));
    }
}
