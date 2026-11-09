//! `soxbot-cli`：命令行入口（T9：CLI 面与 `--init`）。
//!
//! 依赖方向（Issue #4 §4.2 骨架清单 → T9 #81 实际面）：**cli → protocol / runtime /
//! shell-tui**（shell-tui 边为「默认启动 TUI」所需；core 仍不经由 cli——runtime 是组合层）。
//!
//! 命令面：`--init`（幂等）/ `-p "<goal>" [-a]`（装配侧，执行循环 → T12/T10）/
//! `runtime <start|status|stop|restart|logs>` / 默认启动 TUI / `--version` /
//! `--render-gallery`（渲染画廊：全部段落类 mock 直出，人眼验证 + 机械锚点，D-63）。

pub mod args;
pub mod bootstrap;
pub mod help;
pub mod init;
pub mod keybindings;
pub mod okhsl;
pub mod pi_theme;
pub mod render_gallery;
pub mod tool_render;
pub mod tui_bridge;
pub mod tui_document;
pub mod tui_session;
pub mod tui_style;
pub mod tui_theme;
pub mod verbose;

pub use args::{
    ArgsError, AuthSub, Command, ConfigAction, McpFlags, RunMode, RuntimeSub, SkillFlags,
    UpdateTarget, parse_args,
};
pub use bootstrap::{BootstrapAction, tui_bootstrap};
pub use init::{InitFileOutcome, InitReport, migrate_from_pi, run_init, run_init_with};

/// 包名（取自 `Cargo.toml`，是依赖白名单断言的键）。
pub const CRATE_NAME: &str = env!("CARGO_PKG_NAME");

/// 占位版本号（Issue #4 §4.1：`0.1.0-dev`；正式版本号机制 → M1b）。
pub const PLACEHOLDER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 版本行（`--version` 输出；面向用户的是**二进制名** soxbot，非 crate 名——T0a 契约）。
#[must_use]
pub fn version_line() -> String {
    format!("soxbot {PLACEHOLDER_VERSION}")
}

/// 依赖方向契约（Issue #4 §4.2 骨架清单 → T9 #81 实际面）。
/// cli=组合根：core 边自 M1a #94 即存在，0.2.0 发布门登记入白名单（check-deps.sh 同源）。
pub const ALLOWED_INTERNAL_DEPS: [&str; 4] = [
    soxbot_protocol::CRATE_NAME,
    soxbot_runtime::CRATE_NAME,
    soxbot_shell_tui::CRATE_NAME,
    soxbot_core::CRATE_NAME,
];

/// `-p` 的退出码：装配完成但执行循环未接线（T12/T10）——不静默成功（裁定 #5）。
pub const EXIT_RUN_NOT_WIRED: i32 = 3;

/// `runtime stop/restart/logs` 的退出码：子命令语义归 T10——不静默成功（裁定 #6）。
pub const EXIT_RUNTIME_NOT_WIRED: i32 = 3;

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-AC1-2：crate 身份与占位版本符合 Issue #4 §4.1 约定。
    #[test]
    fn tc_ac1_2_skeleton_identity() {
        assert_eq!(CRATE_NAME, "soxbot-cli");
        // 版本自同步（env!）——测试只锚定「与编译期包版本一致」，不冻结字面量（0.2.0 抬升教训）。
        assert_eq!(PLACEHOLDER_VERSION, env!("CARGO_PKG_VERSION"));
        assert!(!PLACEHOLDER_VERSION.is_empty());
        assert_eq!(version_line(), format!("soxbot {PLACEHOLDER_VERSION}"));
    }

    /// TC-AC2-1：依赖方向契约——cli = [protocol, runtime, shell-tui, core]
    ///（T9 #81 三元 + 0.2.0 发布门登记 core 组合根边，与 check-deps.sh 白名单同源）。
    #[test]
    fn tc_ac2_1_cli_deps() {
        assert_eq!(
            ALLOWED_INTERNAL_DEPS,
            [
                "soxbot-protocol",
                "soxbot-runtime",
                "soxbot-shell-tui",
                "soxbot-core"
            ]
        );
    }
}
