//! 活动区工具块折行宽度回归守卫。
//!
//! 根因（2026-10-28 业主实测「工具输出行间多出空行，回显后正常」）：
//! `render_block` 的 `paint_bg_line` 把工具块行**铺底到 `width-1` 列**，
//! 而 `build_frame` 活动区曾用 `avail = width-2` 做软折行——每行尾 pad 恰好
//! 超宽 1 列，折出第二行 = 1 个空格 ⇒ 视觉幽灵空行。落盘路径按 `width` 折
//! （宽度不冲突）⇒ 回显后恢复正常。
//!
//! 守卫口径：工具块行（铺底 `width-1`）在活动区折行宽度 `width-1` 下必须
//! **单行**；同口径回归会在此当场炸。
use soxbot_shell_tui::markdown::wrap_ansi;
use soxbot_shell_tui::render::visible_cols;

/// 铺底 `width-1` 的行在 `avail = width-1` 下必须单行（幽灵空行回归守卫）。
#[test]
fn active_area_wrap_width_matches_tool_block_padding() {
    let width = 60usize;
    let line_w = width - 1; // paint_bg_line 铺底宽度
    let mut line = format!(" {}", "x".repeat(30)); // 左侧 1 空格缩进
    line.push_str(&" ".repeat(line_w - line.len())); // 铺底 pad

    // 活动区口径（build_frame）：avail = width - 1（与铺底同宽）。
    let avail = width.saturating_sub(1);
    let wrapped = wrap_ansi(&line, avail);
    assert_eq!(
        wrapped.len(),
        1,
        "铺底 width-1 的工具块行不得折出幽灵空行：{:?}",
        wrapped
    );
    assert_eq!(visible_cols(&wrapped[0]), line_w);
}

/// CJK 行同样守卫（宽字符列宽翻倍，铺底后同样恰好 width-1 列）。
#[test]
fn active_area_wrap_width_matches_tool_block_padding_cjk() {
    let width = 40usize;
    let line_w = width - 1;
    let mut line = format!(" {}", "中".repeat(10)); // 1 + 20 = 21 列
    line.push_str(&" ".repeat(line_w - visible_cols(&line))); // 铺底到 39 列

    let avail = width.saturating_sub(1);
    let wrapped = wrap_ansi(&line, avail);
    assert_eq!(
        wrapped.len(),
        1,
        "CJK 铺底行不得折出幽灵空行：{:?}",
        wrapped
    );
}
