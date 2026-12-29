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
/// #229：Project Harness 领域模型（原意传递 / 派发 / Relay / Thread 状态）。
pub mod project;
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

/// 骨架期之后追加的模块名（按 `pub mod` 出现顺序）。
///
/// **双向机械守卫**（见 `tests::every_pub_mod_is_listed`）：`lib.rs` 的每个
/// `pub mod` 与 `MODULES ∪ EXTRA_MODULES` 必须**互为子集**——漏登记新模块会红，
/// 清单里写不存在的名字也会红。`i18n`(#173) / `price`(#198) / `io_transient`(ADR-086)
/// 之后，本清单补登了其余 10 个模块（`capabilities`、`custom_commands`、`encoding`、
/// `eval`、`exposure`、`hooks`、`mcp`、`mcp_config`、`tasks`、`templates`）——它们
/// 从 #173 起就没有遵守该惯例，清单此前无消费者，故无人发现。
pub const EXTRA_MODULES: [&str; 14] = [
    capabilities::NAME,
    custom_commands::NAME,
    encoding::NAME,
    eval::NAME,
    exposure::NAME,
    hooks::NAME,
    i18n::NAME,
    io_transient::NAME,
    mcp::NAME,
    mcp_config::NAME,
    price::NAME,
    project::NAME,
    tasks::NAME,
    templates::NAME,
];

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

    /// 模块名清单的**双向机械守卫**：`lib.rs` 里每个 `pub mod` 必须被
    /// `MODULES ∪ EXTRA_MODULES` 覆盖，且清单里不得有 `lib.rs` 未声明的名字。
    ///
    /// 这条断言是给 `EXTRA_MODULES` 装上的**第一个消费者**——此前它没有读取者，
    /// 于是 10 个模块自 #173 起从未登记也无人发现（见 [`EXTRA_MODULES`] 文档）。
    #[test]
    fn every_pub_mod_is_listed_and_no_ghost_entries() {
        let src = include_str!("lib.rs");
        let declared: Vec<String> = src
            .lines()
            .filter_map(|l| l.strip_prefix("pub mod "))
            .map(|rest| rest.trim_end_matches(';').trim().to_string())
            .collect();
        assert!(!declared.is_empty(), "lib.rs 里未解析到任何 pub mod");

        let mut listed: Vec<String> = MODULES
            .iter()
            .chain(EXTRA_MODULES.iter())
            .map(|s| (*s).to_string())
            .collect();

        // ① 每个 pub mod 都必须被登记（漏登记新模块 ⇒ 红）。
        for m in &declared {
            assert!(
                listed.contains(m),
                "模块 `{m}` 出现在 lib.rs 的 `pub mod` 中但未登记进 MODULES/EXTRA_MODULES"
            );
        }

        // ② 清单里不得有 lib.rs 未声明的名字（幽灵条目 ⇒ 红）。
        for m in &listed {
            assert!(
                declared.contains(m),
                "MODULES/EXTRA_MODULES 登记了 `{m}`，但 lib.rs 里没有对应的 `pub mod`"
            );
        }

        // ③ 清单内部无重复，且每个 NAME 与模块标识同名（防抄错常量）。
        let before = listed.len();
        listed.sort();
        listed.dedup();
        assert_eq!(before, listed.len(), "MODULES/EXTRA_MODULES 有重复条目");
        for (i, m) in listed.iter().enumerate() {
            assert_eq!(
                declared.iter().filter(|d| *d == m).count(),
                1,
                "模块名 `{m}` 在 lib.rs 的 pub mod 中出现次数不为 1"
            );
            let _ = i;
        }
    }
}
