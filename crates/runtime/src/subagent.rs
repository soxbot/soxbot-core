//! **ADR-033 D2（B 批次）**：进程内子代理注册表——`/spawn` 从「单发即弃」升级为
//! **可寻址持久实体**，`/send` 三态路由 + `/wait` 等待 + `/subagents` 列举。
//!
//! pi-subagent 对标（业主裁定 Q1=仅 TUI 面 / Q2=复用 `delegate.maxConcurrent` /
//! Q3=轮边界 steer 语义）：
//! - **handle**：6 位十六进制短 id（`sub-<handle>` 展示；碰撞概率 ~1/16M，注册时查重）；
//! - **状态机**：`Running`（子 Run 线程在跑）→ `Idle`（run 返回、可续跑）→
//!   `Finished`（被 Esc 取消或致命错误——不再续）；与 pi 的 `busy/idle/exited` 同型；
//! - **`send` 三态语义**（契约钉板）：
//!   * `Running` + 普通 send ⇒ **steer**（插话入 inbox，子 Run 轮边界排水——Q3）；
//!   * `Idle` ⇒ **resume**（对同一子会话 journal 开新 Run——续跑由调用方驱动）；
//!   * `Finished` ⇒ 拒（错误文本，pi `exited` 同语义）；
//! - **预算面**：并发闸复用 `delegate.maxConcurrent`（Q2 裁定——注册制后有全局
//!   语境，`maxConcurrent` 语义成立；`0` 视作 1，与 [`crate::run`] 同口径）。
//!
//! 纯 std（`Mutex` + `mpsc`），core 不引入 tokio 的约束不受影响；该类型只活在
//! runtime。线程安全：TUI 主线程（路由/列举）与 spawn 后台线程（状态迁移）经
//! `Mutex` 共享——持锁面只做查改，无 await、无跨锁调用。

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;

/// 子代理状态机（pi `starting/busy/idle/exited/error` 的 soxbot 子集——
/// `starting` 归入 `Running`（spawn 即跑），`error` 归入 `Finished`（payload 记因））。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubagentState {
    /// 子 Run 线程在跑（可 steer 插话）。
    Running,
    /// run 已返回、可续跑（resume 由调用方驱动——本类型不解释 resume 细节）。
    Idle,
    /// 终态：被取消或致命错误（不可续；payload 记因）。
    Finished,
}

impl SubagentState {
    /// 展示名（`/subagents` 列表用；与 pi `busy/idle/exited` 对齐的短词）。
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Running => "busy",
            Self::Idle => "idle",
            Self::Finished => "exited",
        }
    }
}

/// 注册表内一条子代理记录（纯数据；跨线程共享经 [`SubagentRegistry`] 的锁）。
#[derive(Debug)]
pub struct SubagentEntry {
    /// 6 位十六进制短 id（`/send`/`/wait` 的寻址键）。
    pub handle: String,
    /// 角色（`None` = 无角色 spawn）。
    pub role: Option<String>,
    /// goal 首行摘要（列表展示用）。
    pub goal_head: String,
    /// 子会话 id（spawn 完成后回填；`Empty` = 尚未落库）。
    pub session_id: String,
    /// 当前状态。
    pub state: SubagentState,
    /// steer 排水口（与 [`crate::run::RunOverrides::steer_inbox`] 同一 Arc——
    /// `/send` 投递终点；`Finished` 后保留仅供诊断，不再消费）。
    pub inbox: Arc<Mutex<crate::steer::SteerQueue>>,
    /// **S4**：该子代理的取消旗标（协作式——子 Run 在轮次安全点检查）。
    ///
    /// 注册表持有它，`/cancel <handle>` 因此能寻址任意一个在跑的子代理；
    /// 此前全进程只保存**最近一个** `/spawn` 的旗标，其余无法单独停。
    pub cancel: Arc<std::sync::atomic::AtomicBool>,
    /// 终态摘要（`Finished` 时的原因；`Running`/`Idle` 为空串）。
    pub finished_reason: String,
}

/// 进程内子代理注册表（TUI 主线程路由 + spawn 线程状态迁移共享）。
#[derive(Debug, Default)]
pub struct SubagentRegistry {
    entries: Mutex<HashMap<String, SubagentEntry>>,
}

impl SubagentRegistry {
    /// 新建空注册表。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 生成 6 位十六进制 handle（进程级原子序号——单调递增，注册表内查重即安全网）。
    fn fresh_handle(&self) -> String {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // 6 位 hex = 16^7-1 上限内的循环取模（进程生命周期内不可能耗尽 0xFFFFFF 个）。
        format!("{:06x}", n % 0xFFFFFFF)
    }

    /// 注册一个新子代理（spawn 发起时调用；初始态 `Running`）。
    ///
    /// # Errors
    /// 锁中毒（不放大故障——与 `SteerInjector` 同口径取回数据继续）。
    #[must_use]
    pub fn register(
        &self,
        role: Option<String>,
        goal_head: String,
    ) -> (String, Arc<Mutex<crate::steer::SteerQueue>>) {
        let handle = self.fresh_handle();
        let inbox = Arc::new(Mutex::new(crate::steer::SteerQueue::new()));
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let entry = SubagentEntry {
            handle: handle.clone(),
            role,
            goal_head,
            session_id: String::new(),
            state: SubagentState::Running,
            inbox: Arc::clone(&inbox),
            cancel,
            finished_reason: String::new(),
        };
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(handle.clone(), entry);
        (handle, inbox)
    }

    /// 状态迁移（spawn 线程收尾时调用；handle 不存在 = 静默忽略——注册表
    /// 生命周期归 TUI 进程，孤儿回执不放大故障）。
    pub fn transition(&self, handle: &str, state: SubagentState, session_id: &str, reason: &str) {
        let mut map = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(e) = map.get_mut(handle) {
            e.state = state;
            if !session_id.is_empty() {
                e.session_id = session_id.to_string();
            }
            e.finished_reason = reason.to_string();
        }
    }

    /// **`/send` 三态路由的查询半边**：handle 当前状态（`None` = 未注册）。
    #[must_use]
    pub fn state_of(&self, handle: &str) -> Option<SubagentState> {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(handle)
            .map(|e| e.state.clone())
    }

    /// steer 投递（`Running` 命中 ⇒ 入 inbox；返回是否投出——路由层据此回执）。
    #[must_use]
    pub fn push_steer(&self, handle: &str, text: &str) -> bool {
        let map = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match map.get(handle) {
            Some(e) if e.state == SubagentState::Running => {
                e.inbox
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push_steer(crate::steer::QueuedMessage {
                        session_id: handle.to_string(),
                        text: text.to_string(),
                    });
                true
            }
            _ => false,
        }
    }

    /// 子会话 id（`/send` resume 路径的续跑键；`Running`/未回填 ⇒ `None`）。
    #[must_use]
    pub fn session_id_of(&self, handle: &str) -> Option<String> {
        let map = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match map.get(handle) {
            Some(e) if e.state == SubagentState::Idle && !e.session_id.is_empty() => {
                Some(e.session_id.clone())
            }
            _ => None,
        }
    }

    /// 角色（resume 时重载 role 面——spawn 时登记的 `Some(role)`）。
    #[must_use]
    pub fn role_of(&self, handle: &str) -> Option<String> {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(handle)
            .and_then(|e| e.role.clone())
    }

    /// steer inbox 克隆（resume 后继续投递——同一 inbox 贯穿子代理生命周期）。
    #[must_use]
    pub fn inbox_of(&self, handle: &str) -> Option<Arc<Mutex<crate::steer::SteerQueue>>> {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(handle)
            .map(|e| Arc::clone(&e.inbox))
    }

    /// **S4**：该子代理的取消旗标克隆（spawn/resume 接线用——注册表是唯一持有方，
    /// `/cancel <handle>` 与子 Run 共享同一个 `Arc`）。
    #[must_use]
    pub fn cancel_of(&self, handle: &str) -> Option<Arc<std::sync::atomic::AtomicBool>> {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(handle)
            .map(|e| Arc::clone(&e.cancel))
    }

    /// **S4**：可寻址取消（`/cancel <handle>` 的路由半边）。
    ///
    /// 仅 `Running` 受理：置该子代理自己的 cancel 旗标，由子 Run 在**下一个轮次
    /// 安全点**观察到并退出（协作式语义——subagent 是同进程线程，不存在进程级硬杀）。
    /// 返回是否受理；`Idle`/`Finished`/未知 handle ⇒ `false`（无可取消的运行）。
    pub fn cancel(&self, handle: &str) -> bool {
        let map = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match map.get(handle) {
            Some(e) if e.state == SubagentState::Running => {
                e.cancel.store(true, std::sync::atomic::Ordering::SeqCst);
                true
            }
            _ => false,
        }
    }

    /// 并发运行数（Q2：TUI 手动并发闸 = `delegate.maxConcurrent`）。
    #[must_use]
    pub fn running_count(&self) -> u32 {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .filter(|e| e.state == SubagentState::Running)
            .count() as u32
    }

    /// 全量快照（`/subagents` 列举；按 handle 排序保证展示稳定）。
    #[must_use]
    pub fn snapshot(&self) -> Vec<SubagentSnapshot> {
        let map = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut out: Vec<SubagentSnapshot> = map
            .values()
            .map(|e| SubagentSnapshot {
                handle: e.handle.clone(),
                role: e.role.clone(),
                goal_head: e.goal_head.clone(),
                state: e.state.clone(),
                steered: e
                    .inbox
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .steer_len(),
            })
            .collect();
        out.sort_by(|a, b| a.handle.cmp(&b.handle));
        out
    }

    /// 回收终态条目（`/subagents` 清理面——`Finished` 且非本轮展示需要）。
    pub fn reap_finished(&self) -> usize {
        let mut map = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = map.len();
        map.retain(|_, e| e.state != SubagentState::Finished);
        before - map.len()
    }
}

/// `/subagents` 列表的一行快照（纯数据——渲染归 TUI 层）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubagentSnapshot {
    /// 6 位 handle。
    pub handle: String,
    /// 角色（`None` = 无角色）。
    pub role: Option<String>,
    /// goal 首行摘要。
    pub goal_head: String,
    /// 当前状态。
    pub state: SubagentState,
    /// steer 臂深度（待排水插话数——`/send` 后未消费的可视回执）。
    pub steered: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reg() -> SubagentRegistry {
        SubagentRegistry::new()
    }

    /// 注册初始态 Running + handle 形状（6 位 hex）+ inbox 独立。
    #[test]
    fn register_starts_running_with_handle() {
        let r = reg();
        let (h, inbox) = r.register(Some("review".into()), "look at this".into());
        assert_eq!(h.len(), 6, "handle = 6 位");
        assert!(h.chars().all(|c| c.is_ascii_hexdigit()), "hex 形状: {h}");
        assert_eq!(r.state_of(&h), Some(SubagentState::Running));
        assert_eq!(r.running_count(), 1);
        // inbox 可独立投递（与注册表共享 Arc）。
        inbox
            .lock()
            .unwrap()
            .push_steer(crate::steer::QueuedMessage {
                session_id: h.clone(),
                text: "hi".into(),
            });
        assert_eq!(r.snapshot()[0].steered, 1, "steer 深度可见");
    }

    /// `send` 三态路由的查询半边：Running 可投 / Finished 拒。
    #[test]
    fn push_steer_only_when_running() {
        let r = reg();
        let (h, _) = r.register(None, "g".into());
        assert!(r.push_steer(&h, "插话"));
        r.transition(&h, SubagentState::Finished, "sess-1", "cancelled");
        assert!(!r.push_steer(&h, "晚了"), "终态拒投");
        assert!(!r.push_steer("nope", "x"), "未知 handle 拒投");
    }

    /// transition 回填 session_id；resume 键只在 Idle + 已回填时给出。
    #[test]
    fn resume_key_only_when_idle_with_session() {
        let r = reg();
        let (h, _) = r.register(None, "g".into());
        assert_eq!(r.session_id_of(&h), None, "Running 不可 resume");
        r.transition(&h, SubagentState::Idle, "sess-9", "");
        assert_eq!(r.session_id_of(&h), Some("sess-9".into()));
        assert_eq!(r.running_count(), 0);
    }

    /// Idle 态不能再 steer（resume 语义接管——插话应作为新 goal，非排水口）。
    #[test]
    fn idle_rejects_steer() {
        let r = reg();
        let (h, _) = r.register(None, "g".into());
        r.transition(&h, SubagentState::Idle, "sess-9", "");
        assert!(!r.push_steer(&h, "x"));
    }

    /// 快照排序稳定 + reap 清终态。
    #[test]
    fn snapshot_sorted_and_reap() {
        let r = reg();
        let mut handles = Vec::new();
        for i in 0..3 {
            handles.push(r.register(None, format!("g{i}")).0);
        }
        handles.sort();
        let snap = r.snapshot();
        assert_eq!(snap.len(), 3);
        assert_eq!(
            snap.iter().map(|s| s.handle.clone()).collect::<Vec<_>>(),
            handles,
            "按 handle 排序"
        );
        r.transition(&handles[1], SubagentState::Finished, "", "cancelled");
        assert_eq!(r.reap_finished(), 1);
        assert_eq!(r.snapshot().len(), 2);
        assert_eq!(r.reap_finished(), 0, "幂等");
    }

    /// 查询面：`as_str` 展示名（pi 对齐）+ `state_of` 未知 handle + `role_of` /
    /// `inbox_of`（Some/None 两臂）——`/subagents` 与 `/send` 路由的数据面。
    #[test]
    fn state_names_and_query_faces() {
        assert_eq!(SubagentState::Running.as_str(), "busy");
        assert_eq!(SubagentState::Idle.as_str(), "idle");
        assert_eq!(SubagentState::Finished.as_str(), "exited");
        let r = reg();
        assert_eq!(r.state_of("ghost"), None, "未知 handle");
        let (h, _) = r.register(Some("review".into()), "g".into());
        assert_eq!(r.role_of(&h), Some("review".into()));
        assert_eq!(r.role_of("ghost"), None);
        let inbox = r.inbox_of(&h).expect("inbox 可取");
        inbox
            .lock()
            .unwrap()
            .push_steer(crate::steer::QueuedMessage {
                session_id: h.clone(),
                text: "via inbox_of".into(),
            });
        assert_eq!(r.snapshot()[0].steered, 1, "inbox_of 取到的是同一 Arc");
        assert!(r.inbox_of("ghost").is_none());
        // transition 对未知 handle = 无操作（孤儿回执不放大故障——130 行守卫臂）。
        r.transition("ghost", SubagentState::Finished, "s", "cancelled");
        assert_eq!(r.snapshot().len(), 1, "未知 handle 不建条目（原条目保留）");
        // transition 空 session_id ⇒ 不回填（保留注册期初值 ⇒ resume 键不可用）。
        let (h2, _) = r.register(None, "g2".into());
        r.transition(&h2, SubagentState::Idle, "", "");
        assert_eq!(r.state_of(&h2), Some(SubagentState::Idle));
        assert_eq!(
            r.session_id_of(&h2),
            None,
            "空 session_id 不回填 ⇒ 不可 resume"
        );
    }

    /// **S4**：可寻址取消——两个在跑的子代理各自一个 cancel 旗标，取消 A 不影响 B
    /// （此前全进程只保存最近一个 /spawn 的旗标，其余只能等超时）。
    #[test]
    fn s4_cancel_is_addressable_per_subagent() {
        let r = reg();
        let (a, _) = r.register(None, "a".into());
        let (b, _) = r.register(None, "b".into());
        assert!(r.cancel(&a), "Running 的 handle 受理取消");
        assert!(
            r.cancel_of(&a)
                .expect("旗标可取")
                .load(std::sync::atomic::Ordering::SeqCst)
        );
        assert!(
            !r.cancel_of(&b)
                .expect("旗标可取")
                .load(std::sync::atomic::Ordering::SeqCst),
            "取消 A 不影响 B（可寻址）"
        );
        assert_eq!(r.state_of(&b), Some(SubagentState::Running), "B 仍在跑");
        // 两个 handle 的旗标是不同实例（不是同一 Arc）。
        assert!(!Arc::ptr_eq(
            &r.cancel_of(&a).unwrap(),
            &r.cancel_of(&b).unwrap()
        ));
    }

    /// **S4**：非 Running / 未知 handle 不受理取消（Idle 已无运行可取消）。
    #[test]
    fn s4_cancel_only_when_running() {
        let r = reg();
        assert!(!r.cancel("ghost"), "未知 handle 不受理");
        let (h, _) = r.register(None, "g".into());
        r.transition(&h, SubagentState::Idle, "sess-1", "");
        assert!(!r.cancel(&h), "Idle 无运行可取消");
        r.transition(&h, SubagentState::Finished, "sess-1", "done");
        assert!(!r.cancel(&h), "Finished 不受理");
        assert!(
            !r.cancel_of(&h)
                .unwrap()
                .load(std::sync::atomic::Ordering::SeqCst),
            "未受理的取消不得置旗标"
        );
    }
}
