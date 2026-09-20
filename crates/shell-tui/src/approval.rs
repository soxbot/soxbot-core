//! 审批提示渲染与键位（§4.12 交互三选一，T8 裁定 #5/#6）。
//!
//! 三态枚举**本地定义**——shell-tui 白名单（→ protocol）不依赖 core；
//! 与 `core::tools::PromptAnswer` 的桥接属 T9/T12。真机键盘交互 → T13。

/// 审批弹窗的三选一应答（与 `core::tools::PromptAnswer` 对应，桥接属 T9/T12）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptAnswer3 {
    /// `y`：允许一次。
    AllowOnce,
    /// `a`：本会话总是允许。
    AlwaysAllow,
    /// `n`：拒绝本条。
    Deny,
}

/// 审批弹窗文案（T7 approval 态的显示行；含命令与三选项，§4.12）。
pub fn approval_prompt_line(command: &str) -> String {
    format!("⏸ bash 审批：`{command}`  [y] 允许一次  [a] 本会话总是允许  [n] 拒绝（Esc≡n）")
}

/// 键位 → 应答（裁定 #6）：`y`/`a`/`n`；其余（含 Esc 由调用方先行映射为 `n`）
/// 返回 None。
pub fn answer_from_key(key: char) -> Option<PromptAnswer3> {
    match key {
        'y' => Some(PromptAnswer3::AllowOnce),
        'a' => Some(PromptAnswer3::AlwaysAllow),
        'n' => Some(PromptAnswer3::Deny),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 提示行含命令与三选项（TC-AC5-3 弹确认的机测代理）。
    #[test]
    fn prompt_line_shows_command_and_options() {
        let l = approval_prompt_line("curl https://example.com");
        assert!(l.contains("curl https://example.com"), "{l}");
        assert!(l.contains("[y]"), "{l}");
        assert!(l.contains("[a]"), "{l}");
        assert!(l.contains("[n]"), "{l}");
        assert!(l.contains("本会话总是允许"), "{l}");
    }

    /// 键位映射：y/a/n 全覆盖 + 未知键 None（裁定 #6）。
    #[test]
    fn key_mapping_covers_three_way() {
        assert_eq!(answer_from_key('y'), Some(PromptAnswer3::AllowOnce));
        assert_eq!(answer_from_key('a'), Some(PromptAnswer3::AlwaysAllow));
        assert_eq!(answer_from_key('n'), Some(PromptAnswer3::Deny));
        assert_eq!(answer_from_key('e'), None, "M1a 不含 e 编辑（§4.12）");
        assert_eq!(answer_from_key(' '), None);
        assert_eq!(answer_from_key('q'), None);
    }
}
