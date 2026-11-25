//! 文本选择（#142 DOC-4）：**照 pi `handleSelectionMouseEvent` / `applySelection`**。
//!
//! 三条 pi 口径（源码实测，见 `docs/tasks/issue-146.md` §1）：
//!
//! 1. **锚在文档坐标**（文档行号 + 可见列），不是屏坐标 ⇒ 滚动 / 换宽 / 重排后选区跟着**内容**走
//!    （pi 取文本时读 `box.scrollContentLines`）。屏坐标 → 文档坐标由调用方换算。
//! 2. **拖动 = 按下期间收到 motion**（无条件置「已拖动」）；**释放时**若从未拖动且仍在同一格 ⇒
//!    视为**点击**（不复制）。
//! 3. **高亮 = 反显**：区间前插 `ESC[7m`，区间内**每个 SGR 之后重申** `ESC[7m`（否则行内既有样式
//!    会把反显冲掉），区间末 `ESC[27m`。
//!
//! 本模块是**纯逻辑**（无 IO、无终端）：单测直接构造行与坐标推演。

use unicode_width::UnicodeWidthChar as _;

/// 文档坐标下的一个点：`line` = 文档行号（0 基），`col` = **可见列**（0 基）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spot {
    /// 文档行号（0 基）。
    pub line: usize,
    /// 可见列（0 基）——SGR / 标记不占列。
    pub col: usize,
}

impl Spot {
    /// 构造一个点。
    #[must_use]
    pub fn new(line: usize, col: usize) -> Self {
        Self { line, col }
    }
}

/// 释放鼠标时的判定结果（对应 pi：点击走点击分支，拖动过才复制）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Release {
    /// 没有按下过（忽略）。
    Idle,
    /// 点击（未拖动且回落到同一格）⇒ 不复制；调用方按 pi 清空选区。
    Click,
    /// 发生过拖动 ⇒ 这是要复制的区间（含端点的**闭**区间）。
    Selected {
        /// 靠前的端点。
        start: Spot,
        /// 靠后的端点。
        end: Spot,
    },
}

/// 选择状态机（纯逻辑）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Selection {
    anchor: Option<Spot>,
    focus: Option<Spot>,
    press_active: bool,
    dragged: bool,
}

impl Selection {
    /// 空选择。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 按下左键：起锚（并视作一次新的按下）。
    pub fn press(&mut self, spot: Spot) {
        self.anchor = Some(spot);
        self.focus = Some(spot);
        self.press_active = true;
        self.dragged = false;
    }

    /// 按下期间收到 motion：扩展焦点；**无条件**置「已拖动」（pi 同口径）。
    ///
    /// 未按下时忽略（无左键按下 ⇒ 不是选择手势）。
    pub fn drag(&mut self, spot: Spot) {
        if !self.press_active {
            return;
        }
        self.dragged = true;
        self.focus = Some(spot);
    }

    /// 释放：更新焦点 → 判定点击/区间（pi `handleSelectionMouseEvent` 的 release 分支）。
    pub fn release(&mut self, spot: Spot) -> Release {
        let was_active = self.press_active;
        self.press_active = false;
        let (Some(anchor), true) = (self.anchor, was_active) else {
            self.focus = None;
            return Release::Idle;
        };
        self.focus = Some(spot);
        let is_click = !self.dragged && anchor == spot;
        if is_click {
            return Release::Click;
        }
        match self.bounds() {
            Some((start, end)) => Release::Selected { start, end },
            None => Release::Idle,
        }
    }

    /// 当前区间（闭区间，已排序）；未按下过 ⇒ `None`。
    #[must_use]
    pub fn bounds(&self) -> Option<(Spot, Spot)> {
        let (a, f) = (self.anchor?, self.focus?);
        if (a.line, a.col) <= (f.line, f.col) {
            Some((a, f))
        } else {
            Some((f, a))
        }
    }

    /// 是否正在按下（拖动中）。
    #[must_use]
    pub fn press_active(&self) -> bool {
        self.press_active
    }

    /// 本次手势是否发生过拖动。
    #[must_use]
    pub fn dragged(&self) -> bool {
        self.dragged
    }

    /// 是否有可复制区间。
    #[must_use]
    pub fn has_selection(&self) -> bool {
        self.bounds().is_some()
    }

    /// 清空（pi 在点击 / 滚动条按下时清）。
    pub fn clear(&mut self) {
        self.anchor = None;
        self.focus = None;
        self.press_active = false;
        self.dragged = false;
    }

    /// 取选中文本：**逐行按可见列切**（SGR 不进剪贴板；宽字符不撕裂），行间用 `\n` 连接。
    ///
    /// 与 pi 一致取**闭区间**（拖到某格即含该格）：行内范围 = `[from_col, to_col + 1)`。
    #[must_use]
    pub fn text(&self, lines: &[String]) -> Option<String> {
        let (start, end) = self.bounds()?;
        Self::text_between(start, end, lines)
    }

    /// [`Self::text_between`] 的**平移便捷形式**：选区锚是文档**绝对行号**、
    /// `lines` 是窗口切片 `lines[s0..e0]` 时，先把行号平移 `− shift`（= `s0`）再切。
    ///
    /// 平移后落在切片之前的行（`start.line < shift`）⇒ `None`（不取错内容）。
    #[must_use]
    pub fn text_shifted(&self, shift: usize, lines: &[String]) -> Option<String> {
        let (start, end) = self.bounds()?;
        if start.line < shift {
            return None;
        }
        Self::text_between(
            Spot::new(start.line - shift, start.col),
            Spot::new(end.line.saturating_sub(shift), end.col),
            lines,
        )
    }

    /// 取 `[start, end]`（闭区间、已排序）对应的文本——[`Self::text`] 的**无状态**形式。
    ///
    /// `lines` = **窗口切片**（上屏可见行）：调用方若持**文档绝对行号**（选区锚在文档
    /// 坐标、`lines` 是 `lines[s0..e0]` 视口切片），必须先把行号平移 `− s0` 再传入，
    /// 否则绝对行号直接索引窗口切片会错行 / 越界（业主实测 2026-11-04 缺陷 ②）。
    #[must_use]
    pub fn text_between(start: Spot, end: Spot, lines: &[String]) -> Option<String> {
        if start.line >= lines.len() {
            return None;
        }
        let last = end.line.min(lines.len().saturating_sub(1));
        let mut out = Vec::with_capacity(last - start.line + 1);
        for (i, line) in lines.iter().enumerate().take(last + 1).skip(start.line) {
            let from = if i == start.line { start.col } else { 0 };
            let to = if i == last { end.col + 1 } else { usize::MAX };
            out.push(slice_visible_cols(line, from, to));
        }
        Some(out.join("\n"))
    }

    /// 每行的反显高亮范围（`line` ⇒ 闭区间 `[from, to]`），供渲染时套用。
    #[must_use]
    pub fn highlight_ranges(&self) -> Option<(Spot, Spot)> {
        self.bounds()
    }
}

/// 取一行中可见列 `[from, to)` 的文本（跳过 SGR；宽字符整字包含或不含）。
#[must_use]
pub fn slice_visible_cols(line: &str, from: usize, to: usize) -> String {
    let mut out = String::new();
    let mut col = 0usize;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if sgr_seq(ch, &mut chars).is_some() {
            continue; // SGR 不占列、不进剪贴板
        }
        let w = ch.width().unwrap_or(0);
        if w == 0 {
            continue; // 组合字符跟随其基字，不单独占列
        }
        if col >= from && col + w <= to {
            out.push(ch);
        } else if col < to && col + w > from {
            // 跨边界（半格）：整字包含（不撕裂）——pi 用 grapheme cell 范围，本仓登记为 D-45。
            out.push(ch);
        }
        col += w;
        if col >= to {
            break;
        }
    }
    out
}

/// **反显高亮**（pi `applySelection`）：把行内可见列 `[from, to)` 反显。
///
/// - 进入区间插 `ESC[7m`；**区间内每个 SGR 之后重申** `ESC[7m`；离开区间插 `ESC[27m`。
/// - 区间与该行不相交 ⇒ 原样返回（**逐字节**不动）。
#[must_use]
pub fn highlight(line: &str, from: usize, to: usize) -> String {
    highlight_with(line, from, to, "\x1b[7m", "\x1b[27m")
}

/// [`highlight`] 的**参数化写法**（backlog#2：搜索高亮复用同一套列区间/SGR 重申逻辑，
/// 只换进出区间的样式串）。
///
/// `enter` / `exit` 必须成对（如 `\x1b[4m`/`\x1b[24m` 下划线、`\x1b[1;7m`/`\x1b[22;27m`
/// 粗体+反显）；`exit` 的复位语义由调用方保证（pi 对每个样式各用其复位码）。
#[must_use]
pub fn highlight_with(line: &str, from: usize, to: usize, enter: &str, exit: &str) -> String {
    if from >= to {
        return line.to_string();
    }
    let mut out = String::with_capacity(line.len() + 8);
    let mut col = 0usize;
    let mut inside = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if let Some(seq) = sgr_seq(ch, &mut chars) {
            out.push_str(&seq);
            // pi：每个以 m 结尾的 SGR 之后重申样式（否则被行内样式冲掉）。
            if inside {
                out.push_str(enter);
            }
            continue;
        }
        let w = ch.width().unwrap_or(0);
        let start_here = w > 0 && !inside && col < to && col + w > from;
        let end_here = inside && col >= to;
        if end_here {
            out.push_str(exit);
            inside = false;
        }
        if start_here {
            out.push_str(enter);
            inside = true;
        }
        out.push(ch);
        col += w;
    }
    if inside {
        out.push_str(exit);
    }
    out
}

/// 若当前位置是 CSI/SGR 序列 ⇒ 消费并返回其原文（含 `ESC`）。
fn sgr_seq(ch: char, chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<String> {
    if ch != '\u{1b}' || chars.peek() != Some(&'[') {
        return None;
    }
    let mut s = String::from("\u{1b}");
    s.push(chars.next()?); // '['
    for d in chars.by_ref() {
        s.push(d);
        if ('@'..='~').contains(&d) {
            break;
        }
    }
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 反向拖动 ⇒ 同一区间（排序稳定）；未按下 ⇒ 无区间。
    #[test]
    fn bounds_are_ordered() {
        let mut s = Selection::new();
        assert!(s.bounds().is_none(), "未按下不得有区间");
        s.press(Spot::new(5, 7));
        s.drag(Spot::new(2, 3));
        assert_eq!(
            s.bounds(),
            Some((Spot::new(2, 3), Spot::new(5, 7))),
            "反向拖动必须归一化"
        );
        s.press(Spot::new(1, 0));
        s.drag(Spot::new(4, 9));
        assert_eq!(
            s.bounds(),
            Some((Spot::new(1, 0), Spot::new(4, 9))),
            "正向拖动保持原序"
        );
    }

    /// 点击 vs 拖动：未拖动且同格 ⇒ `Click`（不复制）；拖动过 ⇒ `Selected`。
    #[test]
    fn release_distinguishes_click_from_drag() {
        let mut s = Selection::new();
        s.press(Spot::new(3, 4));
        assert_eq!(
            s.release(Spot::new(3, 4)),
            Release::Click,
            "原位释放 = 点击"
        );
        assert!(!s.press_active());

        let mut s = Selection::new();
        s.press(Spot::new(3, 4));
        s.drag(Spot::new(3, 4)); // 同一格也算拖动（pi 无条件置位）
        assert!(s.dragged());
        assert_eq!(
            s.release(Spot::new(3, 6)),
            Release::Selected {
                start: Spot::new(3, 4),
                end: Spot::new(3, 6)
            }
        );

        // 未按下就释放 ⇒ Idle（不 panic）。
        let mut s = Selection::new();
        assert_eq!(s.release(Spot::new(0, 0)), Release::Idle);
        // 未按下时的 motion 被忽略（无左键按下 ⇒ 不是选择手势）。
        s.drag(Spot::new(9, 9));
        assert!(s.bounds().is_none(), "未按下的 motion 不得建选区");
    }

    /// 取文本：闭区间、按可见列切、SGR 不进剪贴板、跨行用 `\n`。
    #[test]
    fn text_slices_visible_columns_and_drops_sgr() {
        let lines = vec![
            " abcdef".to_string(),
            "\x1b[31m红绿蓝\x1b[0m".to_string(),
            " tail".to_string(),
        ];
        let mut s = Selection::new();
        s.press(Spot::new(0, 1)); // 第 0 行第 1 列（'a'）
        s.drag(Spot::new(2, 2)); // 第 2 行第 2 列（'a'，含）
        assert_eq!(
            s.text(&lines).as_deref(),
            Some("abcdef\n红绿蓝\n ta"),
            "闭区间 + 去 SGR + 行间换行"
        );

        // 单行闭区间：末列含进来。
        let mut s2 = Selection::new();
        s2.press(Spot::new(0, 1));
        s2.drag(Spot::new(0, 2));
        assert_eq!(s2.text(&lines).as_deref(), Some("ab"));

        // 越界行号 ⇒ None（不 panic）。
        let mut s3 = Selection::new();
        s3.press(Spot::new(9, 0));
        assert!(s3.text(&lines).is_none());
    }

    /// 取文本：宽字符不撕裂（列落在字中间时整字包含）。
    #[test]
    fn text_keeps_wide_characters_whole() {
        let lines = vec![" 汉字宽".to_string()];
        let mut s = Selection::new();
        s.press(Spot::new(0, 2)); // 落在「汉」的第二格上
        s.drag(Spot::new(0, 2));
        assert_eq!(s.text(&lines).as_deref(), Some("汉"), "半格命中整字");
    }

    /// 反显高亮：进入插 `7m`、内部 SGR 后重申、结束插 `27m`；不相交的行**逐字节**不动。
    #[test]
    fn highlight_is_inverse_and_reapplied_after_sgr() {
        let line = " ab\x1b[31mcd\x1b[0mef";
        let hl = highlight(line, 1, 4); // 可见列 [1,4) = 'a','b','c'
        assert_eq!(
            hl, " \x1b[7mab\x1b[31m\x1b[7mc\x1b[27md\x1b[0mef",
            "逐字节：进入插 7m / 行内 SGR 后重申 7m / 离开插 27m / 其余原样"
        );
        // 覆盖到行尾 ⇒ 27m 收尾。
        assert_eq!(highlight("abc", 0, 3), "\x1b[7mabc\x1b[27m");
        // 只覆盖首格 ⇒ 27m 之后仍有未高亮的字符。
        assert_eq!(highlight("ccc", 0, 1), "\x1b[7mc\x1b[27mcc");
        // 区间与行不相交 ⇒ 原样。
        assert_eq!(highlight(line, 99, 120), line, "不相交不得改动（逐字节）");
        assert_eq!(highlight(line, 3, 3), line, "空区间不得改动");
        // SGR 不占列：可见文本长度不变。
        let plain: String = {
            let mut out = String::new();
            let mut it = hl.chars().peekable();
            while let Some(c) = it.next() {
                if sgr_seq(c, &mut it).is_none() {
                    out.push(c);
                }
            }
            out
        };
        assert_eq!(plain, " abcdef", "高亮不得改变可见文本");
    }

    /// 高亮跨行各自独立（区间起点/终点所在行只反显部分）。
    #[test]
    fn highlight_ranges_cover_start_and_end_lines() {
        let lines = vec!["aaa".to_string(), "bbb".to_string(), "ccc".to_string()];
        let mut s = Selection::new();
        s.press(Spot::new(0, 1));
        s.drag(Spot::new(2, 1));
        let (start, end) = s.highlight_ranges().expect("有区间");
        assert_eq!((start.line, end.line), (0, 2));
        assert_eq!(
            highlight(&lines[0], start.col, 99),
            "a\x1b[7maa\x1b[27m",
            "首行只反显起点之后"
        );
        assert_eq!(
            highlight(&lines[2], 0, end.col + 1),
            "\x1b[7mcc\x1b[27mc",
            "末行只反显到终点（含）"
        );
        assert_eq!(
            highlight(&lines[1], 0, 99),
            "\x1b[7mbbb\x1b[27m",
            "中间行整行反显"
        );
    }

    /// 空行 / 零宽行：切片与高亮都不 panic、不产内容。
    #[test]
    fn degenerate_lines_are_safe() {
        assert_eq!(slice_visible_cols("", 0, 5), "");
        assert_eq!(slice_visible_cols("abc", 5, 9), "");
        assert_eq!(highlight("", 0, 3), "");
        assert_eq!(highlight("abc", 0, 3), "\x1b[7mabc\x1b[27m");
    }

    /// `clear()` 回到空态（pi 在点击 / 滚动条按下时清选区）。
    #[test]
    fn clear_resets_state() {
        let mut s = Selection::new();
        s.press(Spot::new(1, 1));
        s.drag(Spot::new(2, 2));
        assert!(s.has_selection());
        s.clear();
        assert!(!s.has_selection() && !s.press_active() && !s.dragged());
    }
}
