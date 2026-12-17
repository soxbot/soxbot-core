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

/// 审批弹窗文案（§4.12 交互三选一）——**单一真源**：TUI 呈现与测试都取它。
///
/// 两行式：第 1 行 = 标题 + 命令，第 2 行 = 三选项。**选项独占一行**是有意的：
/// 命令可能极长（业主实测 SSH 一行几百字符）⇒ 若把 `y/a/n` 排在命令之后，
/// 窄终端/长命令会把选项挤出屏幕（用户看不到 `a`，于是「每条都要审」的体感
/// 就是从这里来的）。
///
/// **Epic #169 T6-1**：文案迁 [`crate::strs::APPROVAL_TITLE`] / [`crate::strs::APPROVAL_OPTIONS`]。
pub fn approval_prompt_line(command: &str) -> String {
    approval_prompt_line_with_note(command, None)
}

/// **#221 复审 F2（blocker）**：带**附加提示行**的审批题面。
///
/// `note` 来自 [`soxbot_core::tools::approval::ApprovalRequest::note`]——Lane C 的命令
/// 替换体（`echo $(rm -rf /)`）必须明示「框里的命令文本不等于执行结果」（ADR-060 §4）。
/// 此前生产链路只把 `text` 送进 TUI 通道、`note` 无任何消费点，提示行从未上屏。
/// 提示行插在题面之后、选项之前（选项必须独占最后一行，长命令不挤掉 `y/a/n`）。
pub fn approval_prompt_line_with_note(command: &str, note: Option<&str>) -> String {
    use crate::strs::{APPROVAL_OPTIONS, APPROVAL_TITLE};
    let title = APPROVAL_TITLE.current().replace("{c}", command);
    match note.map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => format!("{}\n{}\n{}\n", title, n, APPROVAL_OPTIONS.current()),
        None => format!("{}\n{}\n", title, APPROVAL_OPTIONS.current()),
    }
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
        let _lock = crate::strs::test_lock_lang();
        let l = approval_prompt_line("curl https://example.com");
        assert!(l.contains("curl https://example.com"), "{l}");
        let lines: Vec<&str> = l.lines().collect();
        assert_eq!(lines.len(), 2, "两行式：标题+命令 / 三选项（{l}）");
        // 选项在**独立一行** ⇒ 长命令不会把 y/a/n 挤出屏幕（业主实测回流）。
        assert!(lines[1].contains("y="), "{l}");
        assert!(lines[1].contains("a="), "{l}");
        assert!(lines[1].contains("n="), "{l}");
        assert!(lines[1].contains("Esc≡n"), "Esc 等价键要写出来（{l}）");
        // 超长命令：三选项仍完整可见。
        let long = approval_prompt_line(&"X".repeat(400));
        assert!(
            long.lines().nth(1).expect("第二行").contains("a="),
            "{long}"
        );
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

#[cfg(test)]
mod t_f2_note_line {
    use super::*;

    /// #221 复审 F2（blocker）：带 note 的题面必须把提示行渲染出来，
    /// 且选项仍独占最后一行（长命令不挤掉 y/a/n）。
    #[test]
    fn t_f2_note_is_rendered_between_title_and_options() {
        let _lock = crate::strs::test_lock_lang();
        let with =
            approval_prompt_line_with_note("echo $(rm -rf /)", Some("命令替换体内含难逆操作"));
        let lines: Vec<&str> = with.lines().collect();
        assert!(
            lines.iter().any(|l| l.contains("命令替换体内含难逆操作")),
            "提示行必须出现在题面里: {with:?}"
        );
        assert!(
            lines[0].contains("echo $(rm -rf /)"),
            "首行仍是命令: {with:?}"
        );
        assert_eq!(
            *lines.last().unwrap(),
            approval_prompt_line("echo $(rm -rf /)")
                .lines()
                .last()
                .unwrap(),
            "选项必须独占最后一行"
        );
    }

    /// 反向：无 note / 空白 note ⇒ 与旧题面逐字节一致（不改普通命令的呈现）。
    #[test]
    fn t_f2_no_note_is_byte_identical_to_legacy() {
        let _lock = crate::strs::test_lock_lang();
        assert_eq!(
            approval_prompt_line_with_note("ls", None),
            approval_prompt_line("ls")
        );
        assert_eq!(
            approval_prompt_line_with_note("ls", Some("   ")),
            approval_prompt_line("ls")
        );
    }
}
