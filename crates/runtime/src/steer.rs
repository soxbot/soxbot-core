//! steer / follow_up 两臂队列(#171 T1 / Epic #171 §4.2·§4.4)。
//!
//! 判据(逐条对应 AC):
//! * **两臂语义**:`steer` = 高优先级臂(下一模型请求前注入,ADR-031 `bg_registry` 同型);
//!   `follow_up` = FIFO 臂(run 结束后作为下一 run 的 goal);
//! * **回落语义(契约钉板,Issue #171 §4.4)**:`run.steer` 目标 run 不存在/已结束
//!   ⇒ **转 follow_up 臂排队**(不报错)——集成方按 `QueueUpdated` 深度判定落点;
//! * **幂等 clear**:空队列 clear 合法(两臂清空 + 回执);
//! * 线程安全:`Arc<SteerQueue>` 由连接循环与 run 驱动共享(`Mutex` 内 VecDeque,
//!   与 [`crate::queue::RunGate`] 同型——无 await 持锁、无跨锁调用)。
//!
//! # core 侧注入接缝(#171 AC-1)
//!
//! [`SteerQueue`] 本体是纯数据;core 的 [`crate::steer::SteerInjector`] 是它到
//! `AgentLoop` 的**线程安全适配层**(daemon 场景:连接循环 `Arc<Mutex<SteerQueue>>`
//! 入队,run 线程每轮开始经 [`SteerInjector::take_steer`] 排水——与 ADR-031
//! `BgTaskRegistry` 的「写侧注册 / 读侧每轮 try_recv」同型)。

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Mutex;

/// 队列回执(#171 `QueueUpdated` 的内存形态;`action` 字符串契约:`steer` / `follow_up` / `clear`)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueSnapshot {
    /// 队列归属会话(steer 回落 follow_up 臂时 = 关联会话)。
    pub session_id: String,
    /// 高优先级臂深度(steer 待注入数)。
    pub steer_depth: u32,
    /// FIFO 臂深度(follow_up 待消费数)。
    pub follow_up_depth: u32,
    /// 触发本次回执的操作。
    pub action: &'static str,
}

/// 一条排队消息(臂内元素)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedMessage {
    /// 排队时提供的会话上下文(follow_up 必填——空串由路由层拒绝)。
    pub session_id: String,
    /// 消息正文。
    pub text: String,
}

/// steer / follow_up 两臂队列。
///
/// 不含 run 存活判定:回落决策由**路由层**做出(`SteerQueue::push_follow_up`,
/// 契约钉板语义在这里只负责落臂),保持本类型纯数据可单测。
#[derive(Debug, Default)]
pub struct SteerQueue {
    steer: VecDeque<QueuedMessage>,
    follow_up: VecDeque<QueuedMessage>,
}

impl SteerQueue {
    /// 新建空队列。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// steer 入臂(高优先级;FIFO——同臂多条按到达序注入)。
    pub fn push_steer(&mut self, msg: QueuedMessage) {
        self.steer.push_back(msg);
    }

    /// follow_up 入臂(FIFO)。
    pub fn push_follow_up(&mut self, msg: QueuedMessage) {
        self.follow_up.push_back(msg);
    }

    /// 注入取数:**steer 臂优先**;steer 空 ⇒ 取 follow_up 队首(run 间排水语义)。
    #[must_use]
    pub fn pop_next(&mut self) -> Option<QueuedMessage> {
        self.steer
            .pop_front()
            .or_else(|| self.follow_up.pop_front())
    }

    /// 清空两臂(幂等;返回清掉的条数,供回执与测试断言)。
    pub fn clear(&mut self) -> usize {
        let n = self.steer.len() + self.follow_up.len();
        self.steer.clear();
        self.follow_up.clear();
        n
    }

    /// 当前快照(`action` 由调用方补——本类型不解释动作语义)。
    #[must_use]
    pub fn snapshot(&self, session_id: impl Into<String>, action: &'static str) -> QueueSnapshot {
        QueueSnapshot {
            session_id: session_id.into(),
            steer_depth: self.steer.len().min(u32::MAX as usize) as u32,
            follow_up_depth: self.follow_up.len().min(u32::MAX as usize) as u32,
            action,
        }
    }

    /// 两臂是否全空(空闲判定)。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.steer.is_empty() && self.follow_up.is_empty()
    }

    /// 高优先级臂深度(只读——GetState 快照用,#171 T2)。
    #[must_use]
    pub fn steer_len(&self) -> u32 {
        self.steer.len().min(u32::MAX as usize) as u32
    }

    /// FIFO 臂深度(只读——GetState 快照用,#171 T2)。
    #[must_use]
    pub fn follow_up_len(&self) -> u32 {
        self.follow_up.len().min(u32::MAX as usize) as u32
    }
}

/// core 侧注入接缝(#171 AC-1):`AgentLoop` 可持的**steer 排水口**。
///
/// 双后端与 ADR-031 `BgTaskRegistry` 判例同向:
/// * 单线程(进程内 TUI/CLI):`Rc<RefCell<SteerQueue>>` 直排;
/// * daemon(`Arc<Mutex<SteerQueue>>`):锁内排水——持锁面只做 `pop`,无重入。
#[derive(Clone)]
pub enum SteerInjector {
    /// 单线程后端(进程内调用方直排)。
    Local(Rc<RefCell<SteerQueue>>),
    /// daemon 后端(跨线程共享;`Arc<Mutex<…>>`——与 serve 循环同型)。
    Shared(std::sync::Arc<Mutex<SteerQueue>>),
}

impl SteerInjector {
    /// 排水 steer 臂(下一模型请求前;每次调用排空——本轮内全部插话一次性注入,
    /// 保持同轮多条 steer 的到达序)。
    #[must_use]
    pub fn take_steer(&self) -> Vec<QueuedMessage> {
        match self {
            Self::Local(q) => {
                let mut q = q.borrow_mut();
                let mut out = Vec::new();
                while let Some(m) = q.steer.pop_front() {
                    out.push(m);
                }
                out
            }
            Self::Shared(q) => {
                let mut q = match q.lock() {
                    Ok(g) => g,
                    Err(poisoned) => poisoned.into_inner(), // 锁毒:取回数据不放大故障。
                };
                let mut out = Vec::new();
                while let Some(m) = q.steer.pop_front() {
                    out.push(m);
                }
                out
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(session: &str, text: &str) -> QueuedMessage {
        QueuedMessage {
            session_id: session.to_string(),
            text: text.to_string(),
        }
    }
    /// AC-2:follow_up FIFO——多条按到达序出队。
    #[test]
    fn tc_ac2_1_follow_up_fifo() {
        let mut q = SteerQueue::new();
        q.push_follow_up(msg("s1", "first"));
        q.push_follow_up(msg("s1", "second"));
        q.push_follow_up(msg("s1", "third"));
        assert_eq!(q.pop_next(), Some(msg("s1", "first")));
        assert_eq!(q.pop_next(), Some(msg("s1", "second")));
        assert_eq!(q.pop_next(), Some(msg("s1", "third")));
        assert!(q.is_empty());
    }

    /// AC-1:steer 臂**优先于** follow_up(高优先级语义)。
    #[test]
    fn tc_ac1_1_steer_priority_over_follow_up() {
        let mut q = SteerQueue::new();
        q.push_follow_up(msg("s1", "queued-earlier"));
        q.push_steer(msg("s1", "steer-now"));
        // steer 后到但先出(下一模型请求前注入)。
        assert_eq!(q.pop_next(), Some(msg("s1", "steer-now")));
        assert_eq!(q.pop_next(), Some(msg("s1", "queued-earlier")));
    }

    /// AC-1:同臂内保持 FIFO(steer 多条不倒序)。
    #[test]
    fn tc_ac1_2_steer_fifo_within_arm() {
        let mut q = SteerQueue::new();
        q.push_steer(msg("s1", "s-1"));
        q.push_steer(msg("s1", "s-2"));
        assert_eq!(q.pop_next(), Some(msg("s1", "s-1")));
        assert_eq!(q.pop_next(), Some(msg("s1", "s-2")));
    }

    /// AC-2:clear 幂等——空队列 clear 合法,返回 0。
    #[test]
    fn tc_ac2_2_clear_empty_is_idempotent() {
        let mut q = SteerQueue::new();
        assert_eq!(q.clear(), 0, "空队列 clear 幂等(契约钉板)");
        q.push_steer(msg("s1", "a"));
        q.push_follow_up(msg("s1", "b"));
        assert_eq!(q.clear(), 2, "清掉两臂全部条数");
        assert!(q.is_empty());
        assert_eq!(q.clear(), 0);
    }

    /// 快照深度与 action 透传(回执契约)。
    #[test]
    fn tc_ac2_3_snapshot_depths() {
        let mut q = SteerQueue::new();
        q.push_steer(msg("s1", "a"));
        q.push_follow_up(msg("s1", "b"));
        q.push_follow_up(msg("s1", "c"));
        let snap = q.snapshot("s1", "follow_up");
        assert_eq!(snap.session_id, "s1");
        assert_eq!(snap.steer_depth, 1);
        assert_eq!(snap.follow_up_depth, 2);
        assert_eq!(snap.action, "follow_up");
        q.clear();
        let after = q.snapshot("s1", "clear");
        assert_eq!(after.steer_depth, 0);
        assert_eq!(after.follow_up_depth, 0);
    }

    /// steer 回落语义的**落臂**半边:路由层判 run 已结束 ⇒ 调 push_follow_up。
    /// (本测试锁 `push_follow_up` 与回落调用形态一致——完整回落链在 server 侧。)
    #[test]
    fn tc_ac1_3_steer_falls_back_to_follow_up_arm() {
        let mut q = SteerQueue::new();
        // 路由层决策:run 已结束 ⇒ push_follow_up(不报错)。
        q.push_follow_up(msg("s1", "steer-after-run-ended"));
        let snap = q.snapshot("s1", "steer");
        assert_eq!(snap.steer_depth, 0, "steer 臂空——已回落");
        assert_eq!(snap.follow_up_depth, 1, "落 follow_up 臂");
        assert_eq!(q.pop_next(), Some(msg("s1", "steer-after-run-ended")));
    }

    /// AC-1:`SteerInjector` 两后端排水语义——排空 steer 臂、**不动** follow_up 臂。
    #[test]
    fn tc_ac1_4_injector_drains_steer_only() {
        // Local 后端。
        let local = Rc::new(RefCell::new(SteerQueue::new()));
        local.borrow_mut().push_steer(msg("s1", "st-1"));
        local.borrow_mut().push_steer(msg("s1", "st-2"));
        local.borrow_mut().push_follow_up(msg("s1", "fu-1"));
        let inj = SteerInjector::Local(Rc::clone(&local));
        let drained = inj.take_steer();
        assert_eq!(drained.len(), 2, "steer 臂一次排空");
        assert_eq!(drained[0].text, "st-1", "保持到达序");
        assert_eq!(drained[1].text, "st-2");
        assert!(inj.take_steer().is_empty(), "再排为空");
        assert_eq!(
            local.borrow().follow_up.len(),
            1,
            "follow_up 臂不受排水影响"
        );
        // Shared 后端(daemon 形态)。
        let shared = std::sync::Arc::new(std::sync::Mutex::new(SteerQueue::new()));
        shared.lock().expect("锁").push_steer(msg("s2", "sh-1"));
        let inj2 = SteerInjector::Shared(std::sync::Arc::clone(&shared));
        let drained2 = inj2.take_steer();
        assert_eq!(drained2.len(), 1);
        assert_eq!(drained2[0].text, "sh-1");
        // 锁毒臂：持锁 panic 污染 Mutex ⇒ take_steer 取回数据不放大故障（147 行）。
        let poisoned = std::sync::Arc::new(std::sync::Mutex::new(SteerQueue::new()));
        poisoned
            .lock()
            .expect("锁")
            .push_steer(msg("s2", "poisoned-1"));
        {
            let p2 = std::sync::Arc::clone(&poisoned);
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                let _guard = p2.lock().expect("毒化");
                panic!("毒化 Mutex（测试专用）");
            }));
        }
        // 锁已毒：take_steer 必须取回（into_inner）而非 panic，数据不丢。
        let inj3 = SteerInjector::Shared(poisoned);
        let drained3 = inj3.take_steer();
        assert_eq!(drained3.len(), 1, "锁毒 ⇒ 数据仍可取回");
        assert_eq!(drained3[0].text, "poisoned-1");
    }

    /// AC-1:空臂排水返回空 Vec(零分配语义面——调用方零注入)。
    #[test]
    fn tc_ac1_5_injector_empty_is_empty() {
        let inj = SteerInjector::Local(Rc::new(RefCell::new(SteerQueue::new())));
        assert!(inj.take_steer().is_empty());
    }
}
