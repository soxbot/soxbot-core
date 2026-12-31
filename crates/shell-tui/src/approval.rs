//! 审批提示渲染与键位（§4.12 交互三选一，T8 裁定 #5/#6）。
//!
//! 三态枚举**本地定义**——shell-tui 白名单（→ protocol）不依赖 core；
//! 与 `core::tools::PromptAnswer` 的桥接在 cli 侧（`tui_session` / `attach` 各自做）。
//! 真机键盘交互 → T13。

/// 审批弹窗的三选一应答（与 `core::tools::PromptAnswer` 同构；桥接在 cli 侧）。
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

/// 把题面命令裁成能放下的短形态（超宽加 `…`）。
///
/// 判据用**显示列**（CJK 占 2 列，逐字符预算）——按字节截会把多字节字符劈开。
#[must_use]
pub fn truncate_to_cols(text: &str, max_cols: usize) -> String {
    if max_cols == 0 {
        return String::new();
    }
    // 控制字符先压成空格（`\n` / `\r` / 制表）——否则题面会被撑成多行，
    // 面板的固定行数预算立刻算错。**必须在短文本快速返回之前做**。
    let flat: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if crate::render::visible_cols(&flat) <= max_cols {
        return flat;
    }
    let budget = max_cols.saturating_sub(1); // 留 1 列给省略号
    let mut out = String::new();
    let mut cols = 0usize;
    for ch in flat.chars() {
        let w = crate::render::visible_cols(&ch.to_string());
        if cols + w > budget {
            break;
        }
        out.push(ch);
        cols += w;
    }
    out.push('…');
    out
}

/// 审批面板的**横排三按钮行**（业主 2026-12 需求：横排显示几个选项）。
///
/// 返回若干行：一行放得下就是 1 行；终端太窄时按按钮边界折成多行（绝不把一个
/// 按钮劈两半——用户会读不清按什么键）。每行前缀 2 空格缩进。
#[must_use]
pub fn approval_buttons_rows(max_cols: usize) -> Vec<String> {
    use crate::strs::{APPROVAL_BTN_DENY, APPROVAL_BTN_ONCE, APPROVAL_BTN_SESSION};
    let buttons = [
        APPROVAL_BTN_ONCE.current(),
        APPROVAL_BTN_SESSION.current(),
        APPROVAL_BTN_DENY.current(),
    ];
    let total: usize = buttons.iter().map(|b| crate::render::visible_cols(b)).sum();
    if total <= max_cols {
        return vec![format!("  {}", buttons.concat())];
    }
    // 太窄：逐按钮装行（保持按钮完整）。
    let mut rows: Vec<String> = Vec::new();
    let mut cur = String::from("  ");
    let mut cur_cols = 2usize;
    for b in buttons {
        let w = crate::render::visible_cols(b);
        if cur_cols > 2 && cur_cols + w > max_cols {
            rows.push(cur.clone());
            cur = String::from("  ");
            cur_cols = 2;
        }
        cur.push_str(b);
        cur_cols += w;
    }
    if cur_cols > 2 {
        rows.push(cur);
    }
    rows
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

#[cfg(test)]
mod panel_tests {
    use super::*;

    /// 横排三按钮：足够宽的终端下必须**一行**放下（业主需求「横排」）。
    #[test]
    fn buttons_are_horizontal_on_normal_terminal() {
        let _lock = crate::strs::test_lock_lang();
        let rows = approval_buttons_rows(120);
        assert_eq!(rows.len(), 1, "正常宽度下三按钮应横排一行: {rows:?}");
        let row = &rows[0];
        assert!(row.contains("[ y ]"), "缺 y 按钮: {row}");
        assert!(row.contains("[ a ]"), "缺 a 按钮: {row}");
        assert!(row.contains("[ n ]"), "缺 n 按钮: {row}");
        // 顺序必须是 y → a → n（与 PromptAnswer 的自然顺序一致）。
        let (iy, ia, iny) = (
            row.find("[ y ]").unwrap(),
            row.find("[ a ]").unwrap(),
            row.find("[ n ]").unwrap(),
        );
        assert!(iy < ia && ia < iny, "按钮顺序应为 y、a、n: {row}");
    }

    /// 窄终端：按**按钮边界**折行，绝不把一个按钮劈成两半。
    #[test]
    fn buttons_wrap_on_boundaries_when_narrow() {
        let _lock = crate::strs::test_lock_lang();
        let rows = approval_buttons_rows(40);
        assert!(rows.len() >= 2, "窄屏应折行: {rows:?}");
        // 每个按钮的 `[` 与 `]` 必须落在同一行（未被劈开）。
        for b in ["[ y ]", "[ a ]", "[ n ]"] {
            assert!(
                rows.iter().any(|r| r.contains(b)),
                "按钮 {b} 被劈开或是消失了: {rows:?}"
            );
        }
    }

    /// 截断按**显示列**（CJK 占 2 列）：不能超出预算，且必须带省略号。
    #[test]
    fn truncate_respects_display_columns() {
        let s = "甲".repeat(50); // 100 列
        let out = truncate_to_cols(&s, 20);
        assert!(
            crate::render::visible_cols(&out) <= 20,
            "截断后超宽: {} 列 {out}",
            crate::render::visible_cols(&out)
        );
        assert!(out.ends_with('…'), "应有省略号: {out}");
        // 短文本原样返回（不加省略号）。
        assert_eq!(truncate_to_cols("ls -la", 40), "ls -la");
        // 控制字符被压平（不能把面板撑成多行）。
        let with_nl = truncate_to_cols("a\nb", 40);
        assert!(!with_nl.contains('\n'), "换行须被压平: {with_nl:?}");
        // 预算 0 ⇒ 空（不 panic）。
        assert_eq!(truncate_to_cols("abc", 0), "");
    }
}
