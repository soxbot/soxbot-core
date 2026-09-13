//! 分配 / 克隆记账（场景② `fork_bytes / state_bytes` 的证据来源）。
//!
//! **口径声明（诚实性要求，勿含混）**：本模块是**测量用插桩**，不属于状态模型本体。
//! 它**不是**全局分配器 —— Rust 的 `#[global_allocator]` 只能由 `GlobalAlloc` 的**非安全实现**
//! 提供，而本 crate 在 `Cargo.toml` 与 `src/lib.rs` 双重声明 `unsafe_code = "forbid"`
//! （Issue #6 §4.3），二者不可兼得。故采用：
//!
//! | 指标 | 口径 | 强度 |
//! |------|------|------|
//! | `arc_clones` | **真实计数**：在每个 `Arc::clone` 调用点逐次自增 | 实测 |
//! | `payload_bytes_copied` | **真实计数**：消息体深拷贝点按字节自增（结构共享时应恒为 0） | 实测 |
//! | `alloc_bytes` / `alloc_count` | **分配点自记**：分配处按「实得容量 × 元素大小」记账；测试用 `Vec::capacity()` / `Arc` 长度交叉核验 | 自记 + 核验 |
//!
//! 计数器为**线程本地**（thread-local `AtomicUsize`）：并行测试互不干扰、测量窗口内无跨线程噪声，
//! 且原子计数在跨线程下依然正确（**状态模型本体不含任何内部可变性与锁**）。

use core::sync::atomic::{AtomicUsize, Ordering};

thread_local! {
    static ALLOC_BYTES: AtomicUsize = const { AtomicUsize::new(0) };
    static ALLOC_COUNT: AtomicUsize = const { AtomicUsize::new(0) };
    static ARC_CLONES: AtomicUsize = const { AtomicUsize::new(0) };
    static PAYLOAD_BYTES: AtomicUsize = const { AtomicUsize::new(0) };
}

/// 记账快照。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub alloc_bytes: usize,
    pub alloc_count: usize,
    pub arc_clones: usize,
    pub payload_bytes_copied: usize,
}

impl Snapshot {
    /// 相对另一个（更早的）快照的增量。
    pub fn since(self, base: Self) -> Self {
        Self {
            alloc_bytes: self.alloc_bytes - base.alloc_bytes,
            alloc_count: self.alloc_count - base.alloc_count,
            arc_clones: self.arc_clones - base.arc_clones,
            payload_bytes_copied: self.payload_bytes_copied - base.payload_bytes_copied,
        }
    }

    /// `alloc_bytes / denom`（场景②的机械判据 `fork_bytes / state_bytes`）。
    pub fn ratio(self, denom: usize) -> f64 {
        if denom == 0 {
            f64::NAN
        } else {
            self.alloc_bytes as f64 / denom as f64
        }
    }
}

/// 分配点记账（见模块级口径声明）。
pub fn record_alloc(bytes: usize) {
    ALLOC_COUNT.with(|c| c.fetch_add(1, Ordering::Relaxed));
    ALLOC_BYTES.with(|c| c.fetch_add(bytes, Ordering::Relaxed));
}

/// 真实 `Arc::clone` 计数。
pub fn record_arc_clone() {
    ARC_CLONES.with(|c| c.fetch_add(1, Ordering::Relaxed));
}

/// 消息体深拷贝记账（结构共享时应恒为 0）。
pub fn record_payload_copy(bytes: usize) {
    PAYLOAD_BYTES.with(|c| c.fetch_add(bytes, Ordering::Relaxed));
}

pub fn snapshot() -> Snapshot {
    Snapshot {
        alloc_bytes: ALLOC_BYTES.with(|c| c.load(Ordering::Relaxed)),
        alloc_count: ALLOC_COUNT.with(|c| c.load(Ordering::Relaxed)),
        arc_clones: ARC_CLONES.with(|c| c.load(Ordering::Relaxed)),
        payload_bytes_copied: PAYLOAD_BYTES.with(|c| c.load(Ordering::Relaxed)),
    }
}

pub fn reset() {
    ALLOC_BYTES.with(|c| c.store(0, Ordering::Relaxed));
    ALLOC_COUNT.with(|c| c.store(0, Ordering::Relaxed));
    ARC_CLONES.with(|c| c.store(0, Ordering::Relaxed));
    PAYLOAD_BYTES.with(|c| c.store(0, Ordering::Relaxed));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_delta_and_ratio() {
        reset();
        let base = snapshot();
        record_alloc(100);
        record_alloc(24);
        record_arc_clone();
        let now = snapshot().since(base);
        assert_eq!(now.alloc_bytes, 124);
        assert_eq!(now.alloc_count, 2);
        assert_eq!(now.arc_clones, 1);
        assert_eq!(now.payload_bytes_copied, 0);
        assert!((now.ratio(248) - 0.5).abs() < f64::EPSILON);
        assert!(now.ratio(0).is_nan());
        reset();
        assert_eq!(snapshot(), Snapshot::default());
    }
}
