//! TUI 样式系统基建（#112-P0，业主实测 F4 立案）：五类角色 → ANSI 映射 + 色块标识。
//!
//! 业主缺陷 F4：全界面纯 ASCII，提示词 / LLM 输出 / thinking / 工具成败无法区分。
//! 本模块 = 角色 → ANSI SGR 映射 + 色块 badge + 块级流式开码注入。
//! **非 TTY / `NO_COLOR` / 测试环境降级纯文本**（红线：降级零回退——默认关闭，
//! 生产入口按 TTY 探测开启；降级时 badge 字符仍在、仅无色，与现有 ⚠/✔ 字符风格一致）。

use soxbot_core::agent::RunEvent;
use std::sync::atomic::{AtomicBool, Ordering};

/// 五类对话角色（业主 F4 呈现分类；P2 用户回显 / P3 排队预览复用同管线）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// 用户提示词（P2 接入输入回显）。
    User,
    /// 助手输出（LLM 正文流式块）。
    Assistant,
    /// 思考内容（reasoning/thinking 流式块）。
    Thinking,
    /// 工具调用成功。
    ToolOk,
    /// 工具调用失败。
    ToolErr,
}

impl Role {
    /// ANSI SGR 参数（五类可区分：粗青 / 粗绿 / 暗紫 / 粗蓝 / 粗红）。
    pub fn sgr(self) -> &'static str {
        match self {
            Role::User => "1;36",
            Role::Assistant => "1;32",
            Role::Thinking => "2;35",
            Role::ToolOk => "1;34",
            Role::ToolErr => "1;31",
        }
    }

    /// 色块 badge（块首/行首标识；降级时字符仍在、仅无色）。
    pub fn badge(self) -> &'static str {
        match self {
            Role::User => "❯",
            Role::Assistant => "▍",
            Role::Thinking => "…",
            Role::ToolOk => "✔",
            Role::ToolErr => "✘",
        }
    }
}

static ENABLED: AtomicBool = AtomicBool::new(false);

/// 样式开关（生产入口按 `IsTerminal(stdout)` + `NO_COLOR` 探测；测试可显式置位）。
/// 默认 **关闭**：非 TTY / 测试环境零回退（红线：降级纯文本）。
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::SeqCst);
}

/// 当前是否启用（测试断言与降级探测用）。
pub fn enabled() -> bool {
    ENABLED.load(Ordering::SeqCst)
}

/// 按角色着色整段（降级 = 原样）。
pub fn paint(role: Role, text: &str) -> String {
    if enabled() {
        format!("\x1b[{}m{}\x1b[0m", role.sgr(), text)
    } else {
        text.to_string()
    }
}

/// 角色 badge + 着色整行（行级渲染入口：`✔ 工具 x 成功`）。
pub fn line(role: Role, text: &str) -> String {
    paint(role, &format!("{} {}", role.badge(), text))
}

/// 块级流式开码（块首注入一次；降级 = badge + 首段，无码）。
pub fn open_block(role: Role, first: &str) -> String {
    if enabled() {
        format!("\x1b[{}m{} {}\x1b[0m", role.sgr(), role.badge(), first)
    } else {
        format!("{} {}", role.badge(), first)
    }
}

/// 块复位码（降级 = 空串——push 空串无害）。
pub fn close() -> String {
    if enabled() {
        "\x1b[0m".to_string()
    } else {
        String::new()
    }
}

/// 流式推送包裹（#112-P0）：块首开码 + badge、块间切换闭旧开新、工具成败整行。
///
/// 跨 delta 块态由调用方持有（`thinking_open` / `producing_open`）——纯函数可测；
/// delta 正文不加码（防色码雨），角色可区分靠块首开码延续到块尾复位。
pub fn wrap_stream_push(
    t: String,
    ev: &RunEvent,
    thinking_open: &mut bool,
    producing_open: &mut bool,
) -> String {
    match ev {
        RunEvent::ReasoningDelta(_) => {
            if *producing_open {
                *producing_open = false;
                if !*thinking_open {
                    *thinking_open = true;
                    return format!("{}{}", close(), open_block(Role::Thinking, &t));
                }
            }
            if *thinking_open {
                t
            } else {
                *thinking_open = true;
                open_block(Role::Thinking, &t)
            }
        }
        RunEvent::TextDelta(_) => {
            if *thinking_open {
                *thinking_open = false;
                *producing_open = true;
                format!("{}{}", close(), open_block(Role::Assistant, &t))
            } else if *producing_open {
                t
            } else {
                *producing_open = true;
                open_block(Role::Assistant, &t)
            }
        }
        RunEvent::ToolFinished { ok, .. } => format!(
            "{}\n",
            line(
                if *ok { Role::ToolOk } else { Role::ToolErr },
                t.trim_end_matches('\n')
            )
        ),
        _ => t,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #112-P0 快照：五角色 SGR 精确值 + badge + 降级纯文本（单测试函数串行——
    /// 全局开关防并行测试互踩；降级断言在前、启用快照在中、还原在后）。
    #[test]
    fn role_sgr_badge_paint_and_degrade_snapshot() {
        // 降级（默认）：paint 原样、open_block 带 badge 无码、close 空——红线：非 TTY 零回退。
        assert!(!enabled());
        assert_eq!(paint(Role::User, "hi"), "hi");
        assert_eq!(open_block(Role::Thinking, "想"), "… 想");
        assert_eq!(close(), "");
        assert_eq!(line(Role::ToolOk, "工具 x 成功"), "✔ 工具 x 成功");

        // 启用：精确转义序列快照（业主五类可区分的色值锚点）。
        set_enabled(true);
        assert!(enabled());
        assert_eq!(paint(Role::User, "hi"), "\x1b[1;36mhi\x1b[0m");
        assert_eq!(paint(Role::Assistant, "答"), "\x1b[1;32m答\x1b[0m");
        assert_eq!(paint(Role::Thinking, "思"), "\x1b[2;35m思\x1b[0m");
        assert_eq!(paint(Role::ToolOk, "成"), "\x1b[1;34m成\x1b[0m");
        assert_eq!(paint(Role::ToolErr, "败"), "\x1b[1;31m败\x1b[0m");
        assert_eq!(open_block(Role::Assistant, "你"), "\x1b[1;32m▍ 你\x1b[0m");
        assert_eq!(close(), "\x1b[0m");
        assert_eq!(
            line(Role::ToolErr, "工具 x 失败"),
            "\x1b[1;31m✘ 工具 x 失败\x1b[0m"
        );

        // 还原降级（防影响并行其他测试的帧形状）。
        set_enabled(false);
        assert_eq!(paint(Role::ToolOk, "成"), "成");
    }

    /// #112-P0 流式包裹：块首开码 → 续 delta 原文 → thinking→正文块切换闭旧开新 →
    /// 工具成败整行（降级态形状，零码）；启用态块切换含复位码。
    #[test]
    fn wrap_stream_push_block_lifecycle() {
        let mut th = false;
        let mut pr = false;
        // thinking 块首：badge+首段（降级无码）。
        assert_eq!(
            wrap_stream_push(
                "先想".into(),
                &RunEvent::ReasoningDelta("先想".into()),
                &mut th,
                &mut pr
            ),
            "… 先想"
        );
        assert!(th && !pr);
        // thinking 续 delta：原文（已在块内）。
        assert_eq!(
            wrap_stream_push(
                "接着".into(),
                &RunEvent::ReasoningDelta("接着".into()),
                &mut th,
                &mut pr
            ),
            "接着"
        );
        // thinking → 正文切换：闭 thinking 开 assistant。
        assert_eq!(
            wrap_stream_push(
                "答案".into(),
                &RunEvent::TextDelta("答案".into()),
                &mut th,
                &mut pr
            ),
            "▍ 答案"
        );
        assert!(!th && pr);
        // 正文续 delta：原文。
        assert_eq!(
            wrap_stream_push(
                "！".into(),
                &RunEvent::TextDelta("！".into()),
                &mut th,
                &mut pr
            ),
            "！"
        );
        // 工具成败整行（badge 语义）。
        assert_eq!(
            wrap_stream_push(
                "工具 bash 成功".into(),
                &RunEvent::ToolFinished {
                    name: "bash".into(),
                    ok: true
                },
                &mut th,
                &mut pr
            ),
            "✔ 工具 bash 成功\n"
        );
        assert_eq!(
            wrap_stream_push(
                "工具 fs 失败".into(),
                &RunEvent::ToolFinished {
                    name: "fs".into(),
                    ok: false
                },
                &mut th,
                &mut pr
            ),
            "✘ 工具 fs 失败\n"
        );

        // 启用态：块切换含复位码（闭旧码再开新码）。
        set_enabled(true);
        let mut th = false;
        let mut pr = false;
        assert_eq!(
            wrap_stream_push(
                "想".into(),
                &RunEvent::ReasoningDelta("想".into()),
                &mut th,
                &mut pr
            ),
            "\x1b[2;35m… 想\x1b[0m"
        );
        assert_eq!(
            wrap_stream_push(
                "答".into(),
                &RunEvent::TextDelta("答".into()),
                &mut th,
                &mut pr
            ),
            "\x1b[0m\x1b[1;32m▍ 答\x1b[0m"
        );
        set_enabled(false);
    }
}
