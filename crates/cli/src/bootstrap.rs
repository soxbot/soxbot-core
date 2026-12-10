//! 默认 TUI 启动决策（TC-AC7-4 机测代理，裁定 #7）。
//!
//! 纯函数：socket 探测结果 → 启动动作。交互循环本体（Terminal enter/read/draw）
//! 真机 → T13。

use soxbot_runtime::lifecycle::SocketProbe;

/// 启动动作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BootstrapAction {
    /// socket 不存在**或残留不可达** ⇒ 走 `lifecycle::start` 自动拉起。
    StartThenEnter,
    /// socket 可达 ⇒ Runtime 已运行（attach 语义），直接进入 TUI。
    Enter,
}

/// 探测结果 → 动作（原裁定 #7 + 2026-12-10 业主裁定「stale 自愈」修订）。
///
/// NotReady（socket 文件残留但连不上）**不再硬报错**——两种成因由
/// [`soxbot_runtime::lifecycle::start`] 统一裁决：
///
/// - **上次崩溃未清理**：锁空闲 ⇒ 取锁 + 清残留 socket 文件 + bind（自愈，
///   即 lifecycle E5 既有语义）；
/// - **对方 daemon 正在 starting**：锁被占 ⇒ E4 重试窗口（3s/100ms）内
///   对方就绪 ⇒ attach；窗口耗尽 ⇒ `LockHeldSocketNotReady`（不接管，
///   与旧硬报错同结论但多了重试语义）。
///
/// 原 `NotReady` 硬报错臂是「残留 socket 拒人于门外」的欠账——daemon 侧
/// 早已自愈（`finish_daemon_start`），客户端却 fail-fast，本次对齐。
#[must_use]
pub fn tui_bootstrap(probe: SocketProbe) -> BootstrapAction {
    match probe {
        SocketProbe::Absent | SocketProbe::NotReady => BootstrapAction::StartThenEnter,
        SocketProbe::Reachable => BootstrapAction::Enter,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-AC7-4 机测代理（2026-12-10 业主裁定「stale 自愈」修订）：三态映射——
    /// 自动拉起 / 直接进入 / **残留不可达也走自动拉起**（由 lifecycle::start
    /// 裁决：锁空闲自愈 bind；锁被占走 E4 重试窗口后报错不接管）。
    #[test]
    fn tc_ac7_4_three_states_map_to_actions() {
        assert_eq!(
            tui_bootstrap(SocketProbe::Absent),
            BootstrapAction::StartThenEnter,
            "未运行 ⇒ 自动拉起"
        );
        assert_eq!(
            tui_bootstrap(SocketProbe::Reachable),
            BootstrapAction::Enter,
            "已运行 ⇒ 直接进入（attach）"
        );
        assert_eq!(
            tui_bootstrap(SocketProbe::NotReady),
            BootstrapAction::StartThenEnter,
            "残留 socket 不可达 ⇒ 不再硬报错，交 lifecycle::start 自愈/E4 裁决"
        );
    }
}
