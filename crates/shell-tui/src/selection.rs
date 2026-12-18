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

/// 选区所在的**区域**（业主 2026-12：「状态区 / 报错行也要能选」）。
///
/// 两个可选区域（**不得跨区域拖选**，pi 同款 `anchor.scrollView !== focus.scrollView`
/// 即不成立选区）：
/// - [`Area::Doc`]：文档区（锚在**文档绝对行号**，随滚动走 —— 见模块头 §1）；
/// - [`Area::Frame`]：活动区帧（状态区树 / events / 输入框 / footer）——行号是
///   **帧内行号**，文本源是**上一帧的整屏快照**的帧尾段（不是文档）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Area {
    /// 文档区（缺省；既有语义不变）。
    #[default]
    Doc,
    /// 活动区帧（钉屏底的区域）。
    Frame,
}

/// 文档坐标下的一个点：`line` = 文档行号（0 基），`col` = **可见列**（0 基）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spot {
    /// 文档行号（0 基）。
    pub line: usize,
    /// 可见列（0 基）——SGR / 标记不占列。
    pub col: usize,
    /// 该点属于哪个区域（缺省 = 文档区；既有调用方逐字节不变）。
    pub area: Area,
}

impl Spot {
    /// 构造一个点在**文档区**。
    #[must_use]
    pub fn new(line: usize, col: usize) -> Self {
        Self {
            line,
            col,
            area: Area::Doc,
        }
    }

    /// 构造一个点在**活动区帧**（`line` = 帧内行号）。
    #[must_use]
    pub fn frame(line: usize, col: usize) -> Self {
        Self {
            line,
            col,
            area: Area::Frame,
        }
    }
}

/// 选择粒度（pi `selectionGranularity`，backlog#8）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Granularity {
    /// 字符粒度（pi 缺省）。
    #[default]
    Character,
    /// 词粒度（双击）。
    Word,
    /// 整行粒度（三击）。
    Line,
}

/// pi `DOUBLE_CLICK_INTERVAL_MS`：连击判定窗口。
pub const DOUBLE_CLICK_INTERVAL_MS: u128 = 500;

/// 连击状态（pi `handleSelectionMouseEvent` 的 `clickCount` 推导）。
///
/// pi 口径：同 row + 同词区间 && 距上次 < 500ms ⇒ `count = (prev % 3) + 1`
/// （1→2→3→1 循环）；2 击 = 词、3 击 = 整行、否则字符。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ClickTrack {
    /// 上次点击时刻（调用方给 chrono/Instant 毫秒）。
    pub last_ms: u128,
    /// 上次点击的文档行。
    pub last_line: usize,
    /// 上次点击的词区间（可见列闭区间）。
    pub last_span: Option<(usize, usize)>,
    /// 连击计数（1..=3）。
    pub count: u8,
}

impl ClickTrack {
    /// 空状态（首次点击）。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 登记一次按下：`now_ms` 时刻、`line` 行、命中词区间 `span` ⇒ 返回本次粒度。
    ///
    /// 判定：与上次**同行**且**同词区间**且间隔 `< 500ms` ⇒ 连击递增（3 之后回 1）；
    /// 否则重置为 1。
    pub fn press(
        &mut self,
        now_ms: u128,
        line: usize,
        span: Option<(usize, usize)>,
    ) -> Granularity {
        let within = now_ms.saturating_sub(self.last_ms) < DOUBLE_CLICK_INTERVAL_MS;
        let same = within && self.last_line == line && self.last_span == span;
        self.count = if same { (self.count % 3) + 1 } else { 1 };
        self.last_ms = now_ms;
        self.last_line = line;
        self.last_span = span;
        match self.count {
            2 => Granularity::Word,
            3 => Granularity::Line,
            _ => Granularity::Character,
        }
    }

    /// 重置（滚动 / 滚动条按下等非点击手势）。
    pub fn reset(&mut self) {
        *self = Self::default();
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
    /// 按下时按粒度外扩得到的**初始区间** `(start, end)`（闭区间）。
    ///
    /// 反方向拖动时，选区靠前的一端必须固定取这个初始区间（向上拖不粘连尾巴），
    /// 不能读会被拖动改写的 `anchor` / `focus`——否则每次移动都会把锚点挪到
    /// 上一次的焦点上，选区随鼠标一起漂移（业主实测：从右往左、从下往上选不了）。
    press_span: Option<(Spot, Spot)>,
    /// 本次手势的粒度（pi `selectionGranularity`；缺省字符）。
    pub gran: Granularity,
}

impl Selection {
    /// 空选择。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 按下左键：起锚（并视作一次新的按下），字符粒度（边界恒等）。
    pub fn press(&mut self, spot: Spot) {
        self.press_gran(spot, Granularity::Character, |s, _| (s, s));
    }

    /// 按下左键（带粒度）：双击 = 词、三击 = 整行（pi `selectionGranularity`）。
    ///
    /// 词/行粒度下锚点立即**外扩到粒度边界**（pi：双击起选即整词、三击即整行）。
    /// 边界换算由调用方给 `expand` 闭包（词边界属 word_bounds 职责，selection 保持
    /// 无依赖）。
    pub fn press_gran(
        &mut self,
        spot: Spot,
        gran: Granularity,
        expand: impl Fn(Spot, Granularity) -> (Spot, Spot),
    ) {
        self.gran = gran;
        let (a, f) = expand(spot, gran);
        self.anchor = Some(a);
        self.focus = Some(f);
        self.press_span = Some((a, f));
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

    /// 拖动（带粒度扩展）：词/行粒度下焦点按粒度**整段**外扩（pi `updateSelectionFocus`）。
    ///
    /// `expand(spot, gran)` 返回该点所在的粒度区间（闭区间端点）。
    pub fn drag_gran(&mut self, spot: Spot, expand: impl Fn(Spot) -> (Spot, Spot)) {
        if !self.press_active {
            return;
        }
        self.dragged = true;
        self.update_focus(spot, expand);
    }

    /// 按粒度更新焦点：以**按下时的初始区间**为锚，不读会被上一次拖动改写的
    /// `anchor` / `focus`。
    ///
    /// pi 口径：焦点区间在初始区间**之前**（向左 / 向上拖）⇒ 选区靠前的一端固定取初始
    /// 区间的末点（不粘连粒度尾巴），另一端取新段首；否则靠前的一端固定取初始区间首点、
    /// 另一端取新段末。锚点在手势期间保持不变，因此连续多次反向拖动选区稳定扩展。
    fn update_focus(&mut self, spot: Spot, expand: impl Fn(Spot) -> (Spot, Spot)) {
        let (seg_start, seg_end) = expand(spot);
        let Some((init_start, init_end)) = self.press_span.or_else(|| {
            let anchor = self.anchor?;
            Some((anchor, self.focus.unwrap_or(anchor)))
        }) else {
            return;
        };
        let before = (seg_start.line, seg_start.col) < (init_start.line, init_start.col);
        if before {
            self.anchor = Some(init_end);
            self.focus = Some(seg_start);
        } else {
            self.anchor = Some(init_start);
            self.focus = Some(seg_end);
        }
    }

    /// 释放（带粒度扩展）：pi release 分支走 `updateSelectionFocus(point)`——
    /// 词/行粒度下焦点同样**按粒度整段外扩**（否则释放即塌缩回点击点）。
    pub fn release_gran(&mut self, spot: Spot, expand: impl Fn(Spot) -> (Spot, Spot)) -> Release {
        let was_active = self.press_active;
        self.press_active = false;
        let (Some(anchor), true) = (self.anchor, was_active) else {
            self.focus = None;
            return Release::Idle;
        };
        self.update_focus(spot, expand);
        let is_click = !self.dragged && anchor == spot;
        if is_click {
            return Release::Click;
        }
        match self.bounds() {
            Some((start, end)) => Release::Selected { start, end },
            None => Release::Idle,
        }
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

    /// 当前区间（闭区间，已排序）；未按下过、或两端**不在同一区域** ⇒ `None`。
    ///
    /// 跨区域拖选不成立（pi 同款：`anchor.scrollView !== focus.scrollView` 即
    /// `getSelectionBounds` 返回 undefined）——文档区的行号与帧内行号不可比。
    #[must_use]
    pub fn bounds(&self) -> Option<(Spot, Spot)> {
        let (a, f) = (self.anchor?, self.focus?);
        if a.area != f.area {
            return None;
        }
        if (a.line, a.col) <= (f.line, f.col) {
            Some((a, f))
        } else {
            Some((f, a))
        }
    }

    /// 选区所在区域（`None` = 无选区）。
    #[must_use]
    pub fn area(&self) -> Option<Area> {
        let (a, f) = (self.anchor?, self.focus?);
        (a.area == f.area).then_some(a.area)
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
        self.press_span = None;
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

    /// **活动区帧的取文本**（业主 2026-12）：行号即**帧内行号**，直接切 `frame_lines`。
    ///
    /// 与 [`Self::text_shifted`] 的区别：帧区不做文档平移；且只在该选区**真的落在
    /// 帧区**时返回 `Some`（否则 `None`——避免文档选区被误当帧行切错内容）。
    #[must_use]
    pub fn text_frame(&self, frame_lines: &[String]) -> Option<String> {
        let (start, end) = self.bounds()?;
        if start.area != Area::Frame {
            return None;
        }
        Self::text_between(start, end, frame_lines)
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
            // backlog#8：行粒度 focus 列哨兵 usize::MAX ⇒ 饱和（不得溢出）。
            let to = if i == last {
                end.col.saturating_add(1)
            } else {
                usize::MAX
            };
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

/// 取一行中可见列 `[from, to)` 的文本（**全量剥除呈现序列**；宽字符整字包含或不含）。
///
/// **#esc-stop-all / 原生体验（2026-11）**：剥除范围从「仅 SGR」升级为「**全部 CSI
/// 序列 + 内部标记**（APC `ESC_…BEL`、块标记 `\u{1}`/`\u{2}`）」——复制出的文本是
/// **纯可见文本**（无 ANSI 残留），与原生终端「选哪里就选哪里、复制即纯文本」一致。
/// 旧实现只跳 SGR，但行内还有 markdown 语法色 / 链接收口等 CSI 与内部标记 ⇒
/// 复制结果混入转义序列（业主实测「选不到想选的字」的复制面根因之一）。
#[must_use]
pub fn slice_visible_cols(line: &str, from: usize, to: usize) -> String {
    let mut out = String::new();
    let mut col = 0usize;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if skip_presentation(ch, &mut chars) {
            continue; // 呈现序列/标记不占列、不进剪贴板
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

/// 消费并跳过一段**呈现序列/内部标记**（返回 `true` = 已消费跳过）。
///
/// 处理：CSI（`ESC [` … 终止字节 `0x40..=0x7E`，含 SGR/光标/擦除等全部）、
/// APC（`ESC _ … BEL`）、OSC（`ESC ] … BEL/ST`）、内部标记 `\u{1}`/`\u{2}`。
fn skip_presentation(ch: char, chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> bool {
    match ch {
        '\u{1}' | '\u{2}' => true,
        '\u{1b}' => match chars.peek() {
            Some('[') => {
                chars.next();
                for d in chars.by_ref() {
                    if ('@'..='~').contains(&d) {
                        break;
                    }
                }
                true
            }
            Some('_') | Some(']') => {
                let term = chars.next().unwrap();
                for d in chars.by_ref() {
                    if d == '\u{7}' || (term == ']' && d == '\u{1b}') {
                        break;
                    }
                }
                true
            }
            _ => false,
        },
        _ => false,
    }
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

    /// **#esc-stop-all / 原生体验（2026-11）**：复制文本必须剥除全部呈现序列——
    /// SGR、CSI（光标/擦除）、APC/OSC 标记、内部标记 `\u{1}`/`\u{2}` 均不进剪贴板；
    /// 宽字符按 2 列计（选区坐标是可见列）。
    #[test]
    fn slice_strips_all_presentation_sequences() {
        // 行内混合：块背景 SGR + markdown 语法色 CSI + 内部标记 + 正文。
        let line = "\u{1b}[48;5;236m \u{1b}[1m加粗\u{1b}[0m\u{1b}[32m绿\u{1b}[0m\u{1}\u{2}正文\u{1b}[0m";
        // 可见列（全宽字符 2 列/字）：pad(0) + 加粗(1-4) + 绿(5-6) + 正文(7-10) = 11 列。
        // [0,7) = pad + 加粗 + 绿（绿恰占满到列 7 边界）；整行取 = 全部可见文本。
        assert_eq!(slice_visible_cols(line, 0, 7), " 加粗绿");
        // 整行取（0..usize::MAX）⇒ 纯可见文本，无任何转义残留。
        let full = slice_visible_cols(line, 0, usize::MAX);
        assert_eq!(full, " 加粗绿正文");
        assert!(!full.contains('\u{1b}'), "不得含 ESC：{full:?}");
        assert!(!full.contains('\u{1}') && !full.contains('\u{2}'), "不得含内部标记");
        // APC / OSC 标记同样剥除。
        let osc = "a\u{1b}]0;title\u{7}b";
        assert_eq!(slice_visible_cols(osc, 0, usize::MAX), "ab");
        let apc = "a\u{1b}_anchor\u{7}b";
        assert_eq!(slice_visible_cols(apc, 0, usize::MAX), "ab");
    }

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

    /// **业主 2026-12**：帧区选区（状态区树 / events / 输入框 / footer）——
    /// 行号即帧内行号，文本源是帧行快照；与文档选区**不可跨区**（pi 同款）。
    #[test]
    fn frame_area_selection_and_no_cross_area() {
        let frame = vec![
            "─ 状态区 ─".to_string(),
            "⏳ BASH: cargo test (运行中 3s)".to_string(),
            "✗ task sh-2 (shell) exceeded its timeout".to_string(),
        ];
        // 帧区选第 3 行（报错行）整行。
        let mut s = Selection::new();
        s.press(Spot::frame(2, 0));
        s.drag(Spot::frame(2, 40));
        assert_eq!(s.area(), Some(Area::Frame));
        assert_eq!(
            s.text_frame(&frame).as_deref(),
            Some("✗ task sh-2 (shell) exceeded its timeout")
        );
        // text_frame 只认帧区：文档选区不得被当帧行切（返回 None）。
        let mut d = Selection::new();
        d.press(Spot::new(0, 0));
        d.drag(Spot::new(0, 3));
        assert_eq!(d.area(), Some(Area::Doc));
        assert!(d.text_frame(&frame).is_none(), "文档选区不得走帧区取文本");
        // 跨区域拖选不成立（anchor=文档、focus=帧）。
        let mut x = Selection::new();
        x.press(Spot::new(1, 0));
        x.drag(Spot::frame(0, 5));
        assert!(x.bounds().is_none(), "跨区域不得成立选区");
        assert!(x.area().is_none());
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

#[cfg(test)]
mod gran_tests {
    use super::*;

    /// 连击状态机：同词 500ms 内 1→2→3→1；换词/超时重置。
    #[test]
    fn click_track_loops_and_resets() {
        let mut t = ClickTrack::new();
        assert_eq!(t.press(1000, 3, Some((0, 2))), Granularity::Character);
        assert_eq!(t.press(1100, 3, Some((0, 2))), Granularity::Word);
        assert_eq!(t.press(1200, 3, Some((0, 2))), Granularity::Line);
        assert_eq!(
            t.press(1300, 3, Some((0, 2))),
            Granularity::Character,
            "3 后回 1"
        );
        // 换词 ⇒ 重置 1。
        assert_eq!(t.press(1400, 3, Some((4, 6))), Granularity::Character);
        // 换行 ⇒ 重置 1。
        assert_eq!(t.press(1500, 4, Some((4, 6))), Granularity::Character);
        // 超 500ms ⇒ 重置 1（1500→2100 = 600ms）。
        assert_eq!(t.press(2100, 4, Some((4, 6))), Granularity::Character);
    }

    /// 词粒度按压即整词（pi：双击起选即整词）。
    #[test]
    fn press_gran_expands_word_on_press() {
        let mut s = Selection::new();
        // 词区间 [4,6] 闭区间端点。
        s.press_gran(Spot::new(0, 5), Granularity::Word, |sp, g| match g {
            Granularity::Word => (Spot::new(0, 4), Spot::new(0, 6)),
            _ => (sp, sp),
        });
        assert_eq!(
            s.bounds(),
            Some((Spot::new(0, 4), Spot::new(0, 6))),
            "双击起选即整词"
        );
    }

    /// 行粒度拖动整段外扩 + 反向前置（向上拖 anchor 取初始 end）。
    #[test]
    fn drag_gran_line_expands_and_reverse_prefers_forward() {
        let mut s = Selection::new();
        // 初始：行 3 整行（anchor=行3 首、focus=行3 尾）。
        s.press_gran(Spot::new(3, 0), Granularity::Line, |sp, g| match g {
            Granularity::Line => (Spot::new(3, 0), Spot::new(3, usize::MAX)),
            _ => (sp, sp),
        });
        // 向下拖到行 5 ⇒ 区间扩到行 5 整行。
        s.drag_gran(Spot::new(5, 1), |sp| {
            (Spot::new(sp.line, 0), Spot::new(sp.line, usize::MAX))
        });
        assert_eq!(
            s.bounds(),
            Some((Spot::new(3, 0), Spot::new(5, usize::MAX))),
            "行粒度拖动整段外扩"
        );
        // 反向：新按下后向上拖到行 1 ⇒ anchor 取初始 end（行3 尾），focus=行1 首。
        let mut s2 = Selection::new();
        s2.press_gran(Spot::new(3, 0), Granularity::Line, |sp, g| match g {
            Granularity::Line => (Spot::new(3, 0), Spot::new(3, usize::MAX)),
            _ => (sp, sp),
        });
        s2.drag_gran(Spot::new(1, 2), |sp| {
            (Spot::new(sp.line, 0), Spot::new(sp.line, usize::MAX))
        });
        assert_eq!(
            s2.bounds(),
            Some((Spot::new(1, 0), Spot::new(3, usize::MAX))),
            "反向前置：区间仍归一化且不粘连尾部"
        );
    }

    /// **业主实测（2026-11）**：**从右往左、从下往上**拖选——连续多次 motion 都要把
    /// 选区向反方向扩展，不能随光标漂移。
    ///
    /// 旧实现每次 `drag_gran` 都拿会被上一次移动改写的 `self.anchor` 来判方向：
    /// 第一次反向 motion 把 anchor 改成初始区间末点、focus 改成新段首；第二次 motion
    /// 又拿新 anchor 比较 ⇒ 方向判定翻转，选区塌缩到光标附近。实测表现就是
    /// 「反向选不了」。
    #[test]
    fn reverse_drag_extends_stably_across_multiple_motions() {
        // 字符粒度反向：同一行内从右往左多次移动。
        let mut s = Selection::new();
        s.press(Spot::new(2, 10));
        for col in [9, 7, 4, 1] {
            s.drag(Spot::new(2, col));
        }
        assert_eq!(
            s.bounds(),
            Some((Spot::new(2, 1), Spot::new(2, 10))),
            "字符粒度反向多次拖动 ⇒ 选区稳定扩展到最左点（不得随光标漂移）"
        );

        // 跨行向上反向拖。
        let mut s = Selection::new();
        s.press(Spot::new(5, 8));
        for (line, col) in [(4, 3), (3, 9), (1, 2)] {
            s.drag(Spot::new(line, col));
        }
        assert_eq!(
            s.bounds(),
            Some((Spot::new(1, 2), Spot::new(5, 8))),
            "跨行反向多次拖动 ⇒ 起点固定为按下点、终点跟到光标"
        );
        let lines: Vec<String> = (0..8).map(|i| format!("行{i} abcdefghij")).collect();
        assert_eq!(
            s.text(&lines).as_deref(),
            Some("1 abcdefghij\n行2 abcdefghij\n行3 abcdefghij\n行4 abcdefghij\n行5 abcde"),
            "反向选区取文本 = 从光标列到按下点列（闭区间）"
        );

        // 词/行粒度反向：anchor 固定为初始区间末点，不粘连粒度尾巴。
        let mut s = Selection::new();
        s.press_gran(Spot::new(3, 5), Granularity::Word, |sp, _| {
            (Spot::new(sp.line, 4), Spot::new(sp.line, 7))
        });
        for col in [2, 0] {
            s.drag_gran(Spot::new(3, col), |_| {
                (Spot::new(3, 0), Spot::new(3, 2))
            });
        }
        assert_eq!(
            s.bounds(),
            Some((Spot::new(3, 0), Spot::new(3, 7))),
            "词粒度反向多次拖动 ⇒ 靠前取段首、靠后固定初始段尾"
        );
    }
}
