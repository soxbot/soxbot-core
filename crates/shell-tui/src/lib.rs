//! `soxbot-shell-tui`：终端界面（7 态状态机、流式渲染、排队/用量一行，T7）。
//!
//! 分层（裁定 #1）：`state`/`render`/`slash` 全为**纯逻辑**（单测在此层）；
//! `backend` 是 crossterm 薄壳（不单测，真机走查 TC-AC6-1/2 属 T13 批次）。
//!
//! - 7 态严格按 §4.7 图（12 条边）+ Esc 级联取消补边（裁定 #2/#3）；
//! - 排队一行提示（AC-11 承接）与用量一行（AC-12）走**旁路事件**，不设独立状态；
//! - 斜杠命令全表 `COMMANDS`（53 个，§4.7 子集 + 后续批次）全解析；TUI 内建 `/quit`，
//!   其余交上层（cli 侧）接线。

/// 模块名（Issue #4 §4.1 的目录约定）。
pub const NAME: &str = "tui";

pub mod approval;
// #149 P4a：`@path` 附件语法与 `@` 前缀补全（纯逻辑；与 `-p` 面同口径）
pub mod at_path;
pub mod backend;
// ADR-024 D-43：剪贴板回退链（pi `clipboard.js` 1:1 移植——原生优先、OSC 52 兜底）。
pub mod clipboard;
pub mod event;
pub mod highlight;
pub mod input;
pub mod keymap;
// TUI-layout M1：声明式行数预算表（帧 reserved 求和的唯一真源；M2/M4 调整只动这里）。
pub mod layout;
pub mod markdown;
pub mod render;
pub mod screen;
pub mod scroll;
/// 转录内搜索（backlog#2，backlog 语义照 pi `alt-screen-search.js`）。
pub mod search;
/// 掩码输入（onboard 向导用）：关终端回显 + RAII 恢复。
pub mod secret;
pub mod slash;
// ADR-033 D1 呈现面：subagent / 后台任务的树形状态区（纯逻辑，可单测）。
pub mod status_area;
// Epic #169 T6-1：本 crate 的界面文案微目录 + 生效语言（自带，不依赖 core::i18n）。
pub mod strs;
// #149 P2：键盘选择器（纯逻辑；`/resume` 与 `/model` 共用）
pub mod picker;
// #142 DOC-4：文本选择（纯逻辑；锚在文档坐标 + 反显高亮）
pub mod selection;
pub mod state;
pub mod viewport;
/// **词边界**（backlog#8/#9 共享基础）。
pub mod word_bounds;

/// 包名（取自 `Cargo.toml`，是依赖白名单断言的键）。
pub const CRATE_NAME: &str = env!("CARGO_PKG_NAME");

/// 占位版本号，须与工作区版本一致（Issue #4 §4.1：`0.1.0-dev`）。
pub const PLACEHOLDER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 依赖方向契约（Issue #4 §4.2）：shell-tui → protocol。
pub const ALLOWED_INTERNAL_DEPS: [&str; 1] = [soxbot_protocol::CRATE_NAME];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::TuiEvent;
    use crate::state::{StateMachine, TuiState};

    /// TC-AC1-2：骨架 crate 可编译、可测试，且身份与占位版本符合 Issue #4 §4.1 约定。
    #[test]
    fn tc_ac1_2_skeleton_identity() {
        assert_eq!(CRATE_NAME, "soxbot-shell-tui");
        // 版本自同步（env!）——不冻结字面量（0.2.0 抬升教训，五 crate 同批解冻）。
        assert_eq!(PLACEHOLDER_VERSION, env!("CARGO_PKG_VERSION"));
    }

    /// TC-AC2-1：依赖方向契约——shell-tui 的唯一内部依赖是 protocol。
    #[test]
    fn tc_ac2_1_shell_tui_deps() {
        assert_eq!(ALLOWED_INTERNAL_DEPS, ["soxbot-protocol"]);
    }

    /// TC-AC1-2：模块名按 Issue #4 §4.1 登记。
    #[test]
    fn tc_ac1_2_module_name() {
        assert_eq!(NAME, "tui");
    }

    /// 分层冒烟：状态机 + 渲染 + 解析协同（一次完整对话帧内容）。
    #[test]
    fn facade_smoke_full_turn() {
        let _lock = crate::strs::test_lock_lang();
        let mut m = StateMachine::new();
        m.handle(TuiEvent::Queued { position: 1 }).expect("排队");
        m.handle(TuiEvent::UserSubmitted).expect("开跑");
        m.handle(TuiEvent::Usage {
            used: 110_000,
            limit: 128_000,
            input: 100_000,
            output: 10_000,
            cache_read: 0,
            cache_write: 0,
        })
        .expect("用量");
        m.handle(TuiEvent::RunCompleted).expect("完成");
        // 排队行只在排队时出现；开跑后消失（裁定 #4）
        assert!(m.queued_notice.is_none());
        assert_eq!(m.state(), TuiState::Done);
        assert!(render::status_line(TuiState::Done).contains("完成"));
        assert!(render::usage_line(110_000, 128_000).contains("⚠ 接近上下文上限"));
        assert_eq!(
            slash::parse("/quit").expect("解析"),
            slash::ParsedInput::Command(slash::SlashAction::Quit, String::new())
        );
    }
}
