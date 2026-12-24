//! `soxbot-core`：会话、指令装配、Provider、工具与 agent 执行循环。
//!
//! 依赖方向（Issue #4 §4.2）：**core → host**。
//!
//! 骨架占位：五个模块目录按 Issue #4 §4.1 建立（`session/ prompt/ provider/ tools/ agent/`），
//! 具体实现属 T3/T4/T5/T6/T12（Epic #3 §6.1），T0a 只建立结构与依赖方向。
#![allow(dead_code)] // TODO(remove-allow): 骨架期占位豁免，M1a 收口时必须删除本属性（Issue #4 §4.5）

pub mod agent;
/// #173 多语言：语言判定链与 prompt 语种指令。
/// 双面能力注册表（#203 / Epic #202 M1 底座）。
pub mod capabilities;
pub mod custom_commands;
pub mod encoding;
pub mod eval;
pub mod exposure;
pub mod hooks;
pub mod i18n;
/// 瞬时资源错误判据（`accept()` 的 `EMFILE`/`ENFILE` —— 见模块文档与 ADR-086）。
pub mod io_transient;
pub mod mcp;
pub mod mcp_config;
/// #198 T3：价格源客户端（footer token 成本的数据层）。
pub mod price;
pub mod prompt;
pub mod provider;
pub mod session;
pub mod tasks;
pub mod templates;
pub mod tools;

/// 测试专用支撑（`accept()` 瞬时 fd 耗尽的有界重试 —— 见模块文档与 ADR-081）。
/// 仅在 `cfg(test)` 下编译，不进入发布二进制、不构成公开 API。
#[cfg(test)]
mod test_support;

/// 包名（取自 `Cargo.toml`，是依赖白名单断言的键）。
pub const CRATE_NAME: &str = env!("CARGO_PKG_NAME");

/// 占位版本号，须与工作区版本一致（Issue #4 §4.1：`0.1.0-dev`）。
pub const PLACEHOLDER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 依赖方向契约（Issue #4 §4.2）：本 crate 允许的内部依赖集合（core → host, protocol；T5-F #169）。
pub const ALLOWED_INTERNAL_DEPS: [&str; 2] = [soxbot_host::CRATE_NAME, soxbot_protocol::CRATE_NAME];

/// 骨架期模块清单（Issue #4 §4.1：`session/ prompt/ provider/ tools/ agent/`）。
///
/// #173 追加 `i18n`（语言判定）——它不属骨架五模块，故单列在 [`EXTRA_MODULES`]。
pub const MODULES: [&str; 5] = [
    session::NAME,
    prompt::NAME,
    provider::NAME,
    tools::NAME,
    agent::NAME,
];

/// 骨架期之后追加的模块名（#173：`i18n` 语言判定与 prompt 语种指令；
/// #198 T3：`price` 价格源客户端；ADR-086：`io_transient` 瞬时 fd 耗尽判据）。
pub const EXTRA_MODULES: [&str; 3] = [i18n::NAME, price::NAME, io_transient::NAME];

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-AC1-2：骨架 crate 可编译、可测试，且身份与占位版本符合 Issue #4 §4.1 约定。
    #[test]
    fn tc_ac1_2_skeleton_identity() {
        assert_eq!(CRATE_NAME, "soxbot-core");
        // 版本自同步（env!）——不冻结字面量（0.2.0 抬升教训，五 crate 同批解冻）。
        assert_eq!(PLACEHOLDER_VERSION, env!("CARGO_PKG_VERSION"));
    }

    /// TC-AC2-1：依赖方向契约——core 的内部依赖是 host（实现层基座）+ protocol（T5-F：Lang 类型）。
    #[test]
    fn tc_ac2_1_core_deps_are_host_only() {
        assert_eq!(ALLOWED_INTERNAL_DEPS, ["soxbot-host", "soxbot-protocol"]);
    }

    /// TC-AC1-2：Issue #4 §4.1 要求的五个模块目录均已建立且可达。
    #[test]
    fn tc_ac1_2_core_module_layout() {
        assert_eq!(MODULES, ["session", "prompt", "provider", "tools", "agent"]);
    }
}
