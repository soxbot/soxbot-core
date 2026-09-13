//! `soxbot-runtime`：daemon 生命周期（自动拉起 / 单实例互斥 / 崩溃恢复）。
//!
//! 依赖方向（Issue #4 §4.2）：**runtime → core / protocol / host**。
//!
//! 骨架占位：实现属 T2（Epic #3 §6.1）。
#![allow(dead_code)] // TODO(remove-allow): 骨架期占位豁免，M1a 收口时必须删除本属性（Issue #4 §4.5）

/// 包名（取自 `Cargo.toml`，是依赖白名单断言的键）。
pub const CRATE_NAME: &str = env!("CARGO_PKG_NAME");

/// 占位版本号，须与工作区版本一致（Issue #4 §4.1：`0.1.0-dev`）。
pub const PLACEHOLDER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 依赖方向契约（Issue #4 §4.2）：runtime → core / protocol / host。
pub const ALLOWED_INTERNAL_DEPS: [&str; 3] = [
    soxbot_core::CRATE_NAME,
    soxbot_host::CRATE_NAME,
    soxbot_protocol::CRATE_NAME,
];

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-AC1-2：骨架 crate 可编译、可测试，且身份与占位版本符合 Issue #4 §4.1 约定。
    #[test]
    fn tc_ac1_2_skeleton_identity() {
        assert_eq!(CRATE_NAME, "soxbot-runtime");
        assert_eq!(PLACEHOLDER_VERSION, "0.1.0-dev");
    }

    /// TC-AC2-1：依赖方向契约——runtime 允许的内部依赖为 core / host / protocol（排序后）。
    #[test]
    fn tc_ac2_1_runtime_deps() {
        assert_eq!(
            ALLOWED_INTERNAL_DEPS,
            ["soxbot-core", "soxbot-host", "soxbot-protocol"]
        );
    }
}
