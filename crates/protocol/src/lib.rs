//! `soxbot-protocol`：Shell 契约协议（IDL / 帧编解码 / 版本协商）。
//!
//! 依赖方向（Issue #4 §4.2）：**protocol 无内部依赖**——协议层不得依赖实现层。
//!
//! 骨架占位：协议实现属 T1（Epic #3 §6.1），本 crate 在 T0a 只建立结构。
#![allow(dead_code)] // TODO(remove-allow): 骨架期占位豁免，M1a 收口时必须删除本属性（Issue #4 §4.5）

/// 包名（取自 `Cargo.toml`，是依赖白名单断言的键）。
pub const CRATE_NAME: &str = env!("CARGO_PKG_NAME");

/// 占位版本号，须与工作区版本一致（Issue #4 §4.1：`0.1.0-dev`）。
pub const PLACEHOLDER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 依赖方向契约（Issue #4 §4.2）：本 crate 允许的内部依赖集合（空）。
pub const ALLOWED_INTERNAL_DEPS: [&str; 0] = [];

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-AC1-2：骨架 crate 可编译、可测试，且身份与占位版本符合 Issue #4 §4.1 约定。
    #[test]
    fn tc_ac1_2_skeleton_identity() {
        assert_eq!(CRATE_NAME, "soxbot-protocol");
        assert_eq!(PLACEHOLDER_VERSION, "0.1.0-dev");
    }

    /// TC-AC2-1：依赖方向契约——protocol 不依赖任何内部 crate。
    #[test]
    fn tc_ac2_1_protocol_is_leaf() {
        assert!(ALLOWED_INTERNAL_DEPS.is_empty());
    }
}
