//! 默认 TUI 启动决策（TC-AC7-4 机测代理，裁定 #7）。
//!
//! 纯函数：socket 探测结果 → 启动动作。交互循环本体（Terminal enter/read/draw）
//! 真机 → T13。

use soxbot_core::i18n::Key;
use soxbot_runtime::lifecycle::SocketProbe;

/// 启动动作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BootstrapAction {
    /// socket 不存在 ⇒ 先自动拉起 Runtime，再进入 TUI。
    StartThenEnter,
    /// socket 可达 ⇒ Runtime 已运行（attach 语义），直接进入 TUI。
    Enter,
    /// socket 残留但不可达 ⇒ 报错（对方 starting 或已死未清理；不接管）。
    ///
    /// # i18n（Epic #169 T3）
    ///
    /// 载荷是**目录键**而非预拼句子——文案按生效语言渲染（调用点 `key.get(lang)`）。
    /// ★ 修结构而非只改字面量的理由：与 `args.rs` 同类（载荷与渲染分离），
    /// 这样「此处漏接目录、退回硬编码中文」在类型层面就不可能出现。
    NotReady(Key),
}

/// 探测结果 → 动作（裁定 #7）。
#[must_use]
pub fn tui_bootstrap(probe: SocketProbe) -> BootstrapAction {
    match probe {
        SocketProbe::Absent => BootstrapAction::StartThenEnter,
        SocketProbe::Reachable => BootstrapAction::Enter,
        SocketProbe::NotReady => BootstrapAction::NotReady(Key::BootstrapSocketNotReady),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-AC7-4 机测代理：三态映射（自动拉起 / 直接进入 / 报错不接管）。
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
        let a = tui_bootstrap(SocketProbe::NotReady);
        let BootstrapAction::NotReady(key) = a else {
            panic!("NotReady 必须报错");
        };
        // #169 T3：载荷是**目录键**（文案按语言渲染）。
        assert_eq!(key, Key::BootstrapSocketNotReady);
        let msg = key.get(soxbot_core::i18n::Lang::Zh);
        assert!(msg.contains("socket"), "{msg}");
        assert!(msg.contains("重试") || msg.contains("删除"), "{msg}");
    }
}
