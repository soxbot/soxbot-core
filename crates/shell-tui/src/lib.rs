//! `soxbot-shell-tui`：终端界面（7 态状态机、流式渲染、输入）。
//!
//! 依赖方向（Issue #4 §4.2）：**shell-tui → protocol**。
//!
//! 骨架占位：实现属 T7（Epic #3 §6.1）。
#![allow(dead_code)] // TODO(remove-allow): 骨架期占位豁免，M1a 收口时必须删除本属性（Issue #4 §4.5）

/// 包名（取自 `Cargo.toml`，是依赖白名单断言的键）。
pub const CRATE_NAME: &str = env!("CARGO_PKG_NAME");

/// 占位版本号，须与工作区版本一致（Issue #4 §4.1：`0.1.0-dev`）。
pub const PLACEHOLDER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 依赖方向契约（Issue #4 §4.2）：shell-tui → protocol。
pub const ALLOWED_INTERNAL_DEPS: [&str; 1] = [soxbot_protocol::CRATE_NAME];

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-AC1-2：骨架 crate 可编译、可测试，且身份与占位版本符合 Issue #4 §4.1 约定。
    #[test]
    fn tc_ac1_2_skeleton_identity() {
        assert_eq!(CRATE_NAME, "soxbot-shell-tui");
        assert_eq!(PLACEHOLDER_VERSION, "0.1.0-dev");
    }

    /// TC-AC2-1：依赖方向契约——shell-tui 的唯一内部依赖是 protocol。
    #[test]
    fn tc_ac2_1_shell_tui_deps() {
        assert_eq!(ALLOWED_INTERNAL_DEPS, ["soxbot-protocol"]);
    }
}
