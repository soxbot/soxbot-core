//! `soxbot-cli`：命令行入口（T9：CLI 面与 `--init`）。
//!
//! 依赖方向（Issue #4 §4.2 骨架清单 → T9 #81 实际面）：**cli → protocol / runtime /
//! shell-tui**（shell-tui 边为「默认启动 TUI」所需；core 仍不经由 cli——runtime 是组合层）。
//!
//! 命令面：`--init`（幂等）/ `-p "<goal>" [-a]`（装配侧，执行循环 → T12/T10）/
//! `runtime <start|status|stop|restart|logs>` / 默认启动 TUI / `--version` /
//! `--render-gallery`（渲染画廊：全部段落类 mock 直出，人眼验证 + 机械锚点，D-63）。

pub mod args;
// #194 CLI-8 T2：attach 客户端（`-p` 面经 daemon 跑 Run）。
pub mod attach;
/// **#232 M4**：协议 runner 的反投影面（wire → `RunEvent`）。
pub mod protocol_runner;
pub mod bootstrap;
pub mod help;
pub mod init;
pub mod intercom;
pub mod keybindings;
pub mod okhsl;
pub mod onboard;
pub mod panic_log;
pub mod project_cmd;
pub mod pi_theme;
pub mod render_gallery;
pub mod spawn_daemon;
pub mod tool_render;
pub mod tui_bridge;
pub mod tui_document;
pub mod tui_session;
pub mod tui_signal;
pub mod tui_style;
pub mod tui_theme;
pub mod user_docs;
pub mod verbose;

/// 测试专用支撑（`accept()` 瞬时 fd 耗尽的有界重试 —— 见模块文档与 ADR-081）。
/// 仅在 `cfg(test)` 下编译，不进入发布二进制、不构成公开 API。
#[cfg(test)]
mod test_support;

pub use args::{
    ArgsError, AuthSub, Command, ConfigAction, McpFlags, ModelsSub, ProjectAction, RunMode,
    RuntimeSub, SkillFlags, UpdateTarget, parse_args,
};
pub use bootstrap::{BootstrapAction, tui_bootstrap};
pub use init::{InitFileOutcome, InitReport, run_init, run_init_with};
pub use onboard::{OnboardIo, OnboardOutcome, run_onboard};
pub use project_cmd::{parse_project_action, project_diagnostics, project_diagnostics_at};

/// 包名（取自 `Cargo.toml`，是依赖白名单断言的键）。
pub const CRATE_NAME: &str = env!("CARGO_PKG_NAME");

/// 占位版本号（Issue #4 §4.1：`0.1.0-dev`；正式版本号机制 → M1b）。
pub const PLACEHOLDER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 构建 hash（构建时注入：`SOXBOT_BUILD_HASH=<short> cargo build`）。
/// 缺省（直接 `cargo build` 无注入）回落占位值——源码构建场景 hash 未知，**不伪造**。
pub const BUILD_HASH: &str = match option_env!("SOXBOT_BUILD_HASH") {
    Some(h) if !h.is_empty() => h,
    _ => PLACEHOLDER_VERSION,
};

/// 纪元秒（registry `installed_at` / 官方技能元数据用；时钟异常回落 0——仅供 trace 字段）。
///
/// **单点真源**：`main.rs`（`update` 子命令）与 `tui_session.rs`（`/update skills`）
/// 共用同一实现——两处各写一份会漂移（同一输入下两处答案必须相等）。
#[must_use]
pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 是否携带构建 hash（完整版格式 `x.y.z-{hash}` 的判定面，install.sh 正则断言同源）。
#[must_use]
pub fn has_build_hash() -> bool {
    !std::ptr::eq(BUILD_HASH.as_ptr(), PLACEHOLDER_VERSION.as_ptr())
}

/// 版本行（`--version` 输出；面向用户的是**二进制名** soxbot，非 crate 名——T0a 契约）。
/// 完整版格式 `x.y.z-{hash}`（AGENTS.md §5：构建产物/诊断信息）；无注入时回落 `x.y.z`。
#[must_use]
pub fn version_line() -> String {
    if has_build_hash() {
        format!("soxbot {PLACEHOLDER_VERSION}-{BUILD_HASH}")
    } else {
        format!("soxbot {PLACEHOLDER_VERSION}")
    }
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

    /// **S6**：`now_secs` 是 `main.rs`（update 子命令）与 `tui_session.rs`（/update skills）
    /// 的**单点真源**——断言返回合理纪元秒（> 2020-01-01，且 < 2100 年）。
    #[test]
    fn s6_now_secs_is_sane_epoch() {
        let t = now_secs();
        assert!(t > 1_577_836_800, "应晚于 2020-01-01：{t}");
        assert!(t < 4_102_444_800, "应早于 2100-01-01：{t}");
    }

    /// TC-AC1-2：crate 身份与占位版本符合 Issue #4 §4.1 约定。
    #[test]
    fn tc_ac1_2_skeleton_identity() {
        assert_eq!(CRATE_NAME, "soxbot-cli");
        // 版本自同步（env!）——测试只锚定「与编译期包版本一致」，不冻结字面量（0.2.0 抬升教训）。
        assert_eq!(PLACEHOLDER_VERSION, env!("CARGO_PKG_VERSION"));
        assert!(!PLACEHOLDER_VERSION.is_empty());
        assert_eq!(version_line(), format!("soxbot {PLACEHOLDER_VERSION}"));
        // 无注入（测试环境无 SOXBOT_BUILD_HASH）⇒ 回落形态；正则双形态（AC-1 判据同源）。
        assert!(!has_build_hash());
        assert!(
            version_line()
                .split(' ')
                .nth(1)
                .unwrap()
                .starts_with(&format!("{PLACEHOLDER_VERSION}"))
        );
        // 完整版正则：`x.y.z-{hash}`（AGENTS.md §5）。
        let full = format!("soxbot {PLACEHOLDER_VERSION}-deadbeef");
        assert!(
            full.split(' ').nth(1).unwrap().split('-').nth(1).is_some(),
            "完整版格式应含 hash 段"
        );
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
