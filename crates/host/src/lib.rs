//! `soxbot-host`：主机能力层（与协议、业务无关的 OS 能力）。
//!
//! 依赖方向（Issue #4 §4.2）：**host 无内部依赖**，是依赖图的叶节点。
//!
//! 骨架占位：M1a T0a 只建立「能放代码、能跑门禁」的结构，不实现任何业务逻辑。
#![allow(dead_code)] // TODO(remove-allow): 骨架期占位豁免，M1a 收口时必须删除本属性（Issue #4 §4.5）

/// 包名（取自 `Cargo.toml`，是依赖白名单断言的键）。
pub const CRATE_NAME: &str = env!("CARGO_PKG_NAME");

/// 占位版本号，须与工作区版本一致（Issue #4 §4.1：`0.1.0-dev`）。
pub const PLACEHOLDER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 依赖方向契约（Issue #4 §4.2 / §4.3）：本 crate 允许的内部依赖集合。
pub const ALLOWED_INTERNAL_DEPS: [&str; 0] = [];

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-AC1-2：骨架 crate 可编译、可测试，且身份与占位版本符合 Issue #4 §4.1 约定。
    #[test]
    fn tc_ac1_2_skeleton_identity() {
        assert_eq!(CRATE_NAME, "soxbot-host");
        // 版本自同步（env!）——不冻结字面量（0.2.0 抬升教训，五 crate 同批解冻）。
        assert_eq!(PLACEHOLDER_VERSION, env!("CARGO_PKG_VERSION"));
    }

    /// TC-AC2-1：依赖方向契约——host 为叶节点，无内部依赖。
    #[test]
    fn tc_ac2_1_host_is_leaf() {
        assert!(ALLOWED_INTERNAL_DEPS.is_empty());
    }
}
