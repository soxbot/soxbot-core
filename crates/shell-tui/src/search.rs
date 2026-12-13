//! 备用屏**转录内搜索**（backlog#2；照 pi `pi-tui/dist/alt-screen-search.js` 移植语义）。
//!
//! pi 的三条关键口径（真源实测）：
//!
//! 1. **语料是跨行的**：每行剥掉终端序列后，把**非空白连续段**用**单个空格**接起来
//!    （`buildSearchCorpus`）⇒ 短语被软折行拆开、或行内有多余空白时**仍能命中**。
//!    每段都带 `(row, startCol, endCol)` 映射，命中区间据此还原回「行 + 可见列」。
//! 2. **查询归一化**：空白折叠成单空格 + trim（`normalizeQuery`），**大小写不敏感**。
//! 3. **跨行命中** ⇒ 一条匹配是**多段**（每行一段），同行相邻段**合并**。
//!
//! 本模块是**纯逻辑**（无 IO、无终端）：单测直接构造行与查询推演。
//! 高亮复用 [`crate::selection::highlight_with`]（SGR 感知的列区间样式）。

use unicode_width::UnicodeWidthChar as _;

/// 语料里的一段连续非空白文本，带它到「文档行 + 可见列」的映射。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    /// 段在语料字符流里的起（含）。
    pub text_start: usize,
    /// 段在语料字符流里的止（不含）。
    pub text_end: usize,
    /// 文档行号（0 基）。
    pub row: usize,
    /// 该段在行内的起始**可见列**（0 基）。
    pub start_col: usize,
    /// 该段在行内的结束可见列（不含）。
    pub end_col: usize,
    /// 非 ASCII（列宽 ≠ 1）段的**逐字符宽度**——段内部分命中时精确换算列。
    ///
    /// 纯 ASCII 段为 `None`（线性：字符偏移 = 列偏移，零额外分配）。
    /// ⚠️ pi 对非 ASCII 段**直接返回整段**（`linearColumns: false`）⇒ 搜一个汉字会高亮整段；
    /// 本仓按宽度精确换算（**优于 pi**，登记 ADR-024 **D-56**）。
    pub widths: Option<Vec<u8>>,
}

impl Span {
    /// 段内字符偏移 `k` 处的可见列（`k` 夹在 `0..=段长`）。
    fn col_at(&self, k: usize) -> usize {
        match &self.widths {
            Some(ws) => {
                let k = k.min(ws.len());
                self.start_col + ws[..k].iter().map(|w| usize::from(*w)).sum::<usize>()
            }
            None => self.start_col + k,
        }
    }
}

/// 跨行语料（字符索引，非字节——避免 lowercase 的字节位移）。
#[derive(Debug, Clone, Default)]
pub struct Corpus {
    /// **小写化**后的语料字符流（匹配用；与 `spans` 的索引同尺度）。
    pub chars: Vec<char>,
    /// 段映射（按语料顺序）。
    pub spans: Vec<Span>,
}

/// 一条匹配在某一行的区间。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    /// 文档行号（0 基）。
    pub row: usize,
    /// 起始可见列（0 基）。
    pub start: usize,
    /// 结束可见列（不含）。
    pub end: usize,
}

/// 一条匹配（跨行 ⇒ 多段）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    /// 按行升序的段列表。
    pub segments: Vec<Segment>,
}

/// 小写化的**保序**版本：`to_lowercase()` 恰好产出 1 个字符时用它，否则原样返回
/// （罕见展开如 `İ` 保持 1:1，保证 `chars` 索引与原文一致——**已知限制**，pi 用正则 `i`
/// 无此限制）。
fn lower1(ch: char) -> char {
    let mut it = ch.to_lowercase();
    match (it.next(), it.next()) {
        (Some(c), None) => c,
        _ => ch,
    }
}

/// 剥掉 SGR（颜色）序列——语料只要可见文本（仅供测试断言用）。
#[cfg(test)]
fn strip_sgr(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next(); // '['
            for d in chars.by_ref() {
                if ('@'..='~').contains(&d) {
                    break;
                }
            }
            continue;
        }
        out.push(ch);
    }
    out
}

/// 剥内部标记（APC 光标锚点 `ESC _ … BEL`、块标记 `\u{1}`、工具块标记 `\u{2}`）与
/// SGR/CSI **一遍过**（不经过中间字符串）。
///
/// 为何不直接调 `screen::strip_marks` + [`strip_sgr`]：那两个各扫一遍且各分配一个 String，
/// 16075 行的转录实测 ≈ 3 万次分配 ⇒ 首个查询字符 724ms（2026-10-20 实测）。
fn skip_mark(ch: char, it: &mut std::iter::Peekable<std::str::Chars<'_>>) -> bool {
    match ch {
        '\u{1}' | '\u{2}' => true,
        '\u{1b}' => {
            match it.peek() {
                Some('[') => {
                    it.next();
                    for d in it.by_ref() {
                        if ('@'..='~').contains(&d) {
                            break;
                        }
                    }
                }
                Some('_') => {
                    it.next();
                    for d in it.by_ref() {
                        if d == '\u{7}' {
                            break;
                        }
                    }
                }
                _ => {}
            }
            true
        }
        _ => false,
    }
}

/// 构建跨行语料（pi `buildSearchCorpus` 同口径）。
///
/// 规则：逐行取可见文本 → 逐字符累积；**空白**（含全角空格）置「待补分隔符」；
/// 遇非空白字符时若已在文本中途 ⇒ 先补一个空格再接字符（这样「行尾 + 行首」
/// 「行内多空格」都折叠成单空格）。每段末尾列用**可见列**（宽字符按 2 列）。
#[must_use]
pub fn build_corpus(lines: &[String]) -> Corpus {
    let mut chars: Vec<char> = Vec::new();
    let mut spans: Vec<Span> = Vec::new();
    // 预留容量：转录字符量级 uring 可见文本（避免反复扩容拷贝）。
    let est: usize = lines.iter().map(|l| l.len()).sum::<usize>() + lines.len();
    chars.reserve(est);
    spans.reserve(lines.len());
    let mut pending_sep = false;
    for (row, raw) in lines.iter().enumerate() {
        let mut col = 0usize;
        let mut run_start_text: Option<usize> = None;
        let mut run_start_col = 0usize;
        let mut run_widths: Vec<u8> = Vec::new();
        let mut run_wide = false;
        let mut it = raw.chars().peekable();
        while let Some(ch) = it.next() {
            if skip_mark(ch, &mut it) {
                continue;
            }
            // **ASCII 快路径**（转录绝大头是 ASCII）：跳开 `unicode_width` 与 Unicode
            // 小写表（两者都是每字符一次查表）——16k 行语料构建实测从秒级降到可接受。
            let (w, lc) = if ch.is_ascii() {
                (
                    1usize,
                    if ch.is_ascii_uppercase() {
                        ch.to_ascii_lowercase()
                    } else {
                        ch
                    },
                )
            } else {
                (ch.width().unwrap_or(0), lower1(ch))
            };
            if ch.is_whitespace() || w == 0 {
                if let Some(s) = run_start_text.take() {
                    spans.push(Span {
                        text_start: s,
                        text_end: chars.len(),
                        row,
                        start_col: run_start_col,
                        end_col: col,
                        widths: run_wide.then(|| std::mem::take(&mut run_widths)),
                    });
                    run_wide = false;
                    pending_sep = true;
                }
                col += w;
                continue;
            }
            if run_start_text.is_none() {
                if pending_sep && !chars.is_empty() {
                    chars.push(' ');
                }
                pending_sep = false;
                run_start_text = Some(chars.len());
                run_start_col = col;
                run_widths.clear();
                run_wide = false;
            }
            if w != 1 {
                run_wide = true;
            }
            run_widths.push(u8::try_from(w).unwrap_or(2));
            chars.push(lc);
            col += w;
        }
        if let Some(s) = run_start_text {
            spans.push(Span {
                text_start: s,
                text_end: chars.len(),
                row,
                start_col: run_start_col,
                end_col: col,
                widths: run_wide.then(|| std::mem::take(&mut run_widths)),
            });
            pending_sep = true;
        }
    }
    Corpus { chars, spans }
}

/// 查询归一化（pi `normalizeQuery`）：空白折叠成单空格 + trim + 小写化。
#[must_use]
pub fn normalize_query(query: &str) -> Vec<char> {
    let mut out: Vec<char> = Vec::new();
    let mut pending_sep = false;
    for ch in query.chars() {
        if ch.is_whitespace() {
            if !out.is_empty() {
                pending_sep = true;
            }
            continue;
        }
        if pending_sep {
            out.push(' ');
            pending_sep = false;
        }
        out.push(lower1(ch));
    }
    out
}

/// 在语料里找全部匹配（大小写不敏感子串；命中跨段 ⇒ 多段、同行相邻 ⇒ 合并）。
#[must_use]
pub fn find_in_corpus(corpus: &Corpus, query: &[char]) -> Vec<Match> {
    if query.is_empty() || query.len() > corpus.chars.len() {
        return Vec::new();
    }
    let mut out: Vec<Match> = Vec::new();
    let n = corpus.chars.len();
    let m = query.len();
    let mut i = 0usize;
    // **span 游标必须单调推进**（pi `spanIndex` 同构）：
    // 早先每遇到一个匹配就从头扫一遍 `spans` ⇒ `O(匹配数 × 段数)`（单字符 `o` 在 16k 行
    // 文档里 8 万匹配 × 10 万段 ⇒ release 实测 **4.6s**，`e` 7.4s）。单调推进后是 `O(段数+匹配数)`。
    let mut span_i = 0usize;
    'outer: while i + m <= n {
        if corpus.chars[i] != query[0] {
            i += 1;
            continue;
        }
        for k in 1..m {
            if corpus.chars[i + k] != query[k] {
                i += 1;
                continue 'outer;
            }
        }
        let start = i;
        let end = i + m;
        while span_i < corpus.spans.len() && corpus.spans[span_i].text_end <= start {
            span_i += 1;
        }
        // 语料索引 → 段区间（pi `findSearchCorpusMatches` 同法）。
        let mut segments: Vec<Segment> = Vec::new();
        let mut k = span_i;
        while k < corpus.spans.len() {
            let span = &corpus.spans[k];
            if span.text_start >= end {
                break;
            }
            let s = span.col_at(start.max(span.text_start) - span.text_start);
            let e = span.col_at(end.min(span.text_end) - span.text_start);
            match segments.last_mut() {
                // 同行且相接/重叠 ⇒ 合并（跨空格的命中在语料里被单空格接起来，
                // 还原到行内时可能落在同一行相邻列）。
                Some(prev) if prev.row == span.row && s <= prev.end => {
                    prev.end = prev.end.max(e);
                }
                _ => segments.push(Segment {
                    row: span.row,
                    start: s,
                    end: e,
                }),
            }
            k += 1;
        }
        while span_i < corpus.spans.len() && corpus.spans[span_i].text_end <= end {
            span_i += 1;
        }
        if !segments.is_empty() {
            out.push(Match { segments });
        }
        // pi 用正则 `g`：**非重叠**推进（早先写成 `i += 1` 会重复计重叠命中）。
        i += m;
    }
    out
}

/// 便利入口：直接从渲染行找匹配。
#[must_use]
pub fn find_in_lines(lines: &[String], query: &str) -> Vec<Match> {
    find_in_corpus(&build_corpus(lines), &normalize_query(query))
}

/// 匹配索引缓存（pi `AltScreenSearchIndex`）：行未变 + 查询未变 ⇒ 不重算。
#[derive(Debug, Default)]
pub struct SearchIndex {
    source: Vec<String>,
    /// 语料**只在行变化时**重建（pi 同口径：`sourceChanged || !corpus`）——
    /// 查询每敲一个字符都重建语料是错的（16k 行实测 770ms/键，见 2026-10-20 台账）。
    corpus: Option<Corpus>,
    query: Vec<char>,
    matches: Vec<Match>,
    primed: bool,
}

impl SearchIndex {
    /// 重算（或命中缓存）并返回 `(匹配集, 是否发生了变化)`。
    ///
    /// `changed` 语义照 pi：**行或查询变了** ⇒ `true`（调用方据此决定要不要重选/重绘）。
    pub fn search(&mut self, lines: &[String], query: &str) -> (Vec<Match>, bool) {
        let query = normalize_query(query);
        let source_changed = !self.primed
            || self.source.len() != lines.len()
            || self.source.iter().zip(lines).any(|(a, b)| a != b);
        if source_changed {
            self.source = lines.to_vec();
            self.corpus = Some(build_corpus(lines));
        }
        let changed = source_changed || query != self.query;
        if changed {
            self.primed = true;
            self.query = query.clone();
            self.matches = match (&self.corpus, query.is_empty()) {
                (Some(corpus), false) => find_in_corpus(corpus, &query),
                _ => Vec::new(),
            };
        }
        (self.matches.clone(), changed)
    }
}

/// 一行的匹配区间（供窗口高亮）：`(start_col, end_col, is_current)`，按 `start` 降序
/// （从右往左套样式，列号不会因插入 SGR 而漂移——pi `applySearchHighlights` 同法）。
#[must_use]
pub fn row_ranges(matches: &[Match], selected: usize, row: usize) -> Vec<(usize, usize, bool)> {
    let mut out: Vec<(usize, usize, bool)> = Vec::new();
    for (idx, m) in matches.iter().enumerate() {
        for seg in &m.segments {
            if seg.row == row && seg.end > seg.start {
                out.push((seg.start, seg.end, idx == selected));
            }
        }
    }
    out.sort_by(|a, b| b.0.cmp(&a.0));
    out
}

/// 把该行的匹配区间按 pi 两种样式套上（全部匹配 = `sgr_match`，当前匹配 = `sgr_current`）。
#[must_use]
pub fn highlight_row(
    line: &str,
    ranges: &[(usize, usize, bool)],
    sgr_match: &str,
    sgr_current: &str,
) -> String {
    let mut out = line.to_string();
    for &(start, end, current) in ranges {
        let (enter, exit) = if current {
            (sgr_current, "\x1b[22;27;39;49m")
        } else {
            (sgr_match, "\x1b[24;39;49m")
        };
        out = crate::selection::highlight_with(&out, start, end, enter, exit);
    }
    out
}

/// 搜索框**布局参数**（D-56）。
///
/// 把「查询/计数/键位提示/hover」打包成一个视图结构（避免参数过长）；更重要的是：
/// **按钮列区间与渲染由同一函数产出**（[`BoxSpans`]）⇒ 不可能出现「看得到点不到」。
pub struct BoxView<'a> {
    /// 框宽（外框总宽，含左右边框）。
    pub width: usize,
    /// 查询串（左对齐）。
    pub query: &'a str,
    /// M2/F3：框内光标列（可见列，0 基，相对查询串起点；`None` = 不画光标）。
    pub cursor: Option<usize>,
    /// 当前匹配索引（0 基）。
    pub selected: usize,
    /// 匹配总数。
    pub total: usize,
    /// 「上一个」的键位提示（pi 取 `searchPrevious` 的首个键）。
    pub prev_label: &'a str,
    /// 「下一个」的键位提示（pi 取 `searchNext` 的首个键）。
    pub next_label: &'a str,
    /// hover 中的方向（`-1` = 上一个、`1` = 下一个、`None` = 无）。
    pub hover: Option<i8>,
    /// hover 样式（SGR；空串 = 不套）。
    pub hover_sgr: &'a str,
}

/// 底部按钮的**列区间**（全行坐标 0 基，`[start, end)`）——渲染与命中同一真源。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BoxSpans {
    /// 「上一个」按钮列区间。
    pub prev: Option<(usize, usize)>,
    /// 「下一个」按钮列区间。
    pub next: Option<(usize, usize)>,
}

/// 命中判定：底部行第 `x` 列落在哪个按钮上（`-1` / `1` / `None`）。
#[must_use]
pub fn box_hit(spans: &BoxSpans, x: usize) -> Option<i8> {
    if spans.prev.is_some_and(|(s, e)| x >= s && x < e) {
        return Some(-1);
    }
    if spans.next.is_some_and(|(s, e)| x >= s && x < e) {
        return Some(1);
    }
    None
}

/// 搜索框渲染（3 行；pi `AltScreenSearchComponent.render` 同构）。
///
/// 行 0 = 上边框；行 1 = `<空格>查询…<填充><计数>`；行 2 = 下边框 + **`↑/↓` 键位提示按钮**
/// （宽不够时退化为裸 `↑`/`↓`，再不够就不画按钮）。hover 中的按钮套 [`BoxView::hover_sgr`]，
/// 并回传列区间供鼠标命中（[`box_hit`]）。
#[must_use]
pub fn render_box(v: &BoxView<'_>) -> (Vec<String>, BoxSpans) {
    use crate::render::{truncate_cols, visible_cols};
    let inner = v.width.saturating_sub(2).max(1);
    // ── 行 1：查询 + 计数（右对齐）──
    let counter = if v.query.is_empty() {
        String::new()
    } else if v.total == 0 {
        crate::strs::SEARCH_NO_MATCH.current().to_string()
    } else {
        format!("{}/{}", v.selected + 1, v.total)
    };
    let cw = visible_cols(&counter);
    let sep = usize::from(!counter.is_empty());
    let qmax = inner.saturating_sub(1 + sep + cw).max(1);
    let mut body = String::from(" ");
    if v.query.is_empty() {
        // M2/F3：空查询 = 占位提示（暗色不反显，仅提示语义；计数区保持空）。
        body.push_str(&truncate_cols(
            crate::strs::SEARCH_PLACEHOLDER.current(),
            qmax,
        ));
    } else {
        // M2/F3：框内光标。光标可见列 → 字符边界，拆前缀/光标字符/后缀三段；
        // 光标字符反显（pi 搜索框同款）。前缀超宽（光标被截掉）⇒ 退化整段截断。
        let cur_col = v.cursor.unwrap_or(0);
        let mut acc = 0usize;
        let mut at = v.query.len();
        for (i, ch) in v.query.char_indices() {
            if acc >= cur_col {
                at = i;
                break;
            }
            acc += usize::from(ch.width().unwrap_or(0));
        }
        let pre = &v.query[..at];
        let pre_w = visible_cols(pre);
        if v.cursor.is_some() && pre_w < qmax {
            let cch_len = v.query[at..].chars().next().map_or(0, char::len_utf8);
            body.push_str(pre);
            body.push_str("\u{1b}[7m");
            body.push_str(&v.query[at..at + cch_len]);
            body.push_str("\u{1b}[0m");
            body.push_str(&v.query[at + cch_len..]);
        } else {
            body.push_str(&truncate_cols(v.query, qmax));
        }
    }
    let shown_w = visible_cols(&body) - 1; // 去掉行首空格
    let used = 1 + shown_w + sep + cw;
    body.push_str(&" ".repeat(inner.saturating_sub(used)));
    body.push_str(&counter);
    if visible_cols(&body) > inner {
        body = truncate_cols(&body, inner);
    }
    while visible_cols(&body) < inner {
        body.push(' ');
    }
    // ── 行 2：下边框 + 键位提示按钮（pi 同布局公式）──
    const OUTER_GAP: usize = 1;
    let style = |text: &str, on: bool| -> String {
        if on && !v.hover_sgr.is_empty() {
            format!("{}{text}\x1b[0m", v.hover_sgr)
        } else {
            text.to_string()
        }
    };
    let mut prev_label = format!("↑ {}", v.prev_label);
    let mut next_label = format!("↓ {}", v.next_label);
    let mut separator = " · ";
    let avail = inner.saturating_sub(OUTER_GAP * 2 + 1);
    let mut controls_w =
        visible_cols(&prev_label) + visible_cols(separator) + visible_cols(&next_label);
    if controls_w > avail {
        prev_label = "↑".to_string();
        next_label = "↓".to_string();
        separator = " ";
        controls_w =
            visible_cols(&prev_label) + visible_cols(separator) + visible_cols(&next_label);
    }
    let show = controls_w <= avail;
    let buttons = if show {
        format!(
            "{}{}{}",
            style(&prev_label, v.hover == Some(-1)),
            separator,
            style(&next_label, v.hover == Some(1))
        )
    } else {
        String::new()
    };
    let outer_gaps = if show { OUTER_GAP * 2 } else { 0 };
    let right_rule = usize::from(!buttons.is_empty() && inner > controls_w + outer_gaps);
    let left_rule =
        inner.saturating_sub(if show { controls_w } else { 0 } + outer_gaps + right_rule);
    let bottom = format!(
        "└{}{}{}{}{}┘",
        "─".repeat(left_rule),
        if show { " " } else { "" },
        buttons,
        if show { " " } else { "" },
        "─".repeat(right_rule)
    );
    let prev_start = 1 + left_rule + if show { OUTER_GAP } else { 0 };
    let spans = if show {
        let prev_end = prev_start + visible_cols(&prev_label);
        let next_start = prev_end + visible_cols(separator);
        BoxSpans {
            prev: Some((prev_start, prev_end)),
            next: Some((next_start, next_start + visible_cols(&next_label))),
        }
    } else {
        BoxSpans::default()
    };
    (
        vec![
            format!("┌{}┐", "─".repeat(inner)),
            format!("│{body}│"),
            bottom,
        ],
        spans,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_string()).collect()
    }

    /// 语料跨行 + 空白折叠：行尾/行首被接成单空格，段映射回正确的行与可见列。
    #[test]
    fn corpus_joins_rows_with_single_space() {
        let c = build_corpus(&lines(&["foo   bar", "baz"]));
        let text: String = c.chars.iter().collect();
        assert_eq!(text, "foo bar baz", "行内多空格折叠 + 行间补单空格");
        assert_eq!(c.spans.len(), 3);
        assert_eq!(
            (c.spans[0].row, c.spans[0].start_col, c.spans[0].end_col),
            (0, 0, 3),
            "foo 在第 0 行 0..3 列"
        );
        assert_eq!(
            (c.spans[1].row, c.spans[1].start_col, c.spans[1].end_col),
            (0, 6, 9),
            "bar 在第 0 行 6..9 列（前 3 个空格占列）"
        );
        assert_eq!(
            (c.spans[2].row, c.spans[2].start_col),
            (1, 0),
            "baz 在第 1 行"
        );
    }

    /// **跨行命中**：pi 的口径是「行间补**单空格**」⇒ 短语被软折行拆开时，
    /// 用**带空格的查询**仍能命中（`wor ld`）；而把拆开的单词当整体（`world`）**不该**命中
    /// （两个非空白连续段之间确实插了空格——这是 pi 的设计，不是缺陷）。
    #[test]
    fn matches_across_rows_via_whitespace() {
        let ls = lines(&["hello wor", "ld end"]);
        assert!(
            find_in_lines(&ls, "world").is_empty(),
            "行间插了单空格 ⇒ 拆开的单词不得当整体命中（pi 同口径）"
        );
        let ms = find_in_lines(&ls, "wor ld");
        assert_eq!(ms.len(), 1, "带空格的查询必须跨行命中");
        let segs = &ms[0].segments;
        assert_eq!(segs.len(), 2, "命中落在两行 ⇒ 两段");
        assert_eq!((segs[0].row, segs[0].start, segs[0].end), (0, 6, 9));
        assert_eq!((segs[1].row, segs[1].start, segs[1].end), (1, 0, 2));
    }

    /// 大小写不敏感 + 同行多处命中 + 中文（可见列按 2 列算）。
    #[test]
    fn matches_case_insensitive_and_cjk() {
        let ms = find_in_lines(&lines(&["Foo foo FOO"]), "foo");
        assert_eq!(ms.len(), 3, "三处大小写变体都命中");
        let cjk = find_in_lines(&lines(&["中文测试"]), "试");
        assert_eq!(cjk.len(), 1);
        assert_eq!(
            (cjk[0].segments[0].start, cjk[0].segments[0].end),
            (6, 8),
            "第 3 个字（宽 2）= 列 6..8"
        );
    }

    /// 空查询 / 无命中 / 超长查询 ⇒ 空集（不得 panic）。
    #[test]
    fn degenerate_queries() {
        let ls = lines(&["abc"]);
        assert!(find_in_lines(&ls, "").is_empty());
        assert!(find_in_lines(&ls, "   ").is_empty());
        assert!(find_in_lines(&ls, "zzz").is_empty());
        assert!(find_in_lines(&ls, "abcdef").is_empty());
        assert!(find_in_lines(&[], "a").is_empty());
    }

    /// 查询空白折叠：`"foo   bar"` 等价 `"foo bar"`。
    #[test]
    fn query_whitespace_is_normalized() {
        assert_eq!(
            normalize_query("  Foo   BAR  "),
            "foo bar".chars().collect::<Vec<_>>()
        );
        let ls = lines(&["foo bar"]);
        assert_eq!(find_in_lines(&ls, "foo    bar").len(), 1);
    }

    /// 索引缓存：行与查询都没变 ⇒ `changed == false`（不重算）；任一变化 ⇒ `true`。
    #[test]
    fn index_caches_until_lines_or_query_change() {
        let mut idx = SearchIndex::default();
        let ls = lines(&["alpha", "beta"]);
        let (m1, c1) = idx.search(&ls, "a");
        assert!(c1, "首查必须算");
        assert_eq!(m1.len(), 3);
        let (m2, c2) = idx.search(&ls, "a");
        assert!(!c2, "同输入不得重算");
        assert_eq!(m2.len(), 3);
        let (_, c3) = idx.search(&ls, "al");
        assert!(c3, "换查询必须重算");
        let ls2 = lines(&["alpha", "gamma"]);
        let (_, c4) = idx.search(&ls2, "al");
        assert!(c4, "换行必须重算");
    }

    /// 高亮：套样式不改变可见文本（剥 SGR 后与原文一致），且只标命中区间。
    #[test]
    fn highlight_preserves_visible_text() {
        let ls = lines(&["foo bar foo"]);
        let ms = find_in_lines(&ls, "foo");
        let row0 = row_ranges(&ms, 0, 0);
        assert_eq!(row0.len(), 2);
        assert_eq!(row0[0], (8, 11, false), "匹配索引 1（更靠右）不是当前项");
        assert_eq!(row0[1], (0, 3, true), "匹配索引 0 ⇒ 当前项");
        let out = highlight_row(&ls[0], &row0, "\x1b[4m", "\x1b[1;7m");
        assert!(out.contains("\x1b[4m"), "普通匹配：下划线");
        assert!(out.contains("\x1b[1;7m"), "当前匹配：粗体+反显");
        assert_eq!(strip_sgr(&out), "foo bar foo", "可见文本不得被样式改变");
    }

    /// 搜索框：空查询无计数；有查询显示 `i/n`；无命中显示「未找到」；行宽严格 = 外框宽。
    #[test]
    fn box_renders_counter_and_width() {
        let _lock = crate::strs::test_lock_lang();
        let mk = |w: usize, q: &str, sel: usize, tot: usize| -> (Vec<String>, BoxSpans) {
            render_box(&BoxView {
                width: w,
                query: q,
                cursor: None,
                selected: sel,
                total: tot,
                prev_label: "shift+enter",
                next_label: "enter",
                hover: None,
                hover_sgr: "",
            })
        };
        let (empty, _) = mk(20, "", 0, 0);
        assert_eq!(empty.len(), 3);
        assert!(!empty[1].contains('/'), "空查询不显示计数");
        let (hit, _) = mk(20, "abc", 1, 5);
        assert!(hit[1].contains("2/5"), "显示 i/n：{}", hit[1]);
        let (miss, _) = mk(20, "abc", 0, 0);
        assert!(miss[1].contains("未找到"));
        for l in mk(30, "查询内容", 0, 3).0 {
            assert_eq!(crate::render::visible_cols(&l), 30, "行宽必须铺满：{l:?}");
        }
    }

    /// **D-56**：底部键位提示按钮——渲染与命中**同源**；窄框退化；hover 只给对应按钮上色。
    #[test]
    fn box_bottom_hints_hit_test_and_degrade() {
        let mk = |w: usize, hover: Option<i8>| -> (Vec<String>, BoxSpans) {
            render_box(&BoxView {
                width: w,
                query: "q",
                cursor: None,
                selected: 0,
                total: 1,
                prev_label: "shift+enter",
                next_label: "enter",
                hover,
                hover_sgr: "\x1b[44;37m",
            })
        };
        // 宽框：完整提示 + 命中判定。
        let (lines, spans) = mk(60, None);
        assert!(
            lines[2].contains("↑ shift+enter"),
            "下边框应带键位提示：{}",
            lines[2]
        );
        assert!(lines[2].contains("↓ enter"));
        assert_eq!(
            crate::render::visible_cols(&lines[2]),
            60,
            "下边框宽度必须铺满"
        );
        let (ps, pe) = spans.prev.expect("上一个按钮应有列区间");
        let (ns, ne) = spans.next.expect("下一个按钮应有列区间");
        assert_eq!(box_hit(&spans, ps), Some(-1));
        assert_eq!(box_hit(&spans, pe - 1), Some(-1));
        assert_eq!(box_hit(&spans, ns), Some(1));
        assert_eq!(box_hit(&spans, ne), None, "右端不包含");
        assert_eq!(box_hit(&spans, 1), None, "左边框不是按钮");
        // hover 只给对应按钮上色。
        let (hovered, _) = mk(60, Some(-1));
        assert!(
            hovered[2].contains("\x1b[44;37m↑ shift+enter"),
            "hover 必须给上一个按钮上色"
        );
        assert!(
            !hovered[2].contains("\x1b[44;37m↓"),
            "未 hover 的按钮不上色"
        );
        // 窄框：退化为裸箭头，仍可点。
        let (narrow, nspans) = mk(24, None);
        assert!(narrow[2].contains("↑") && narrow[2].contains("↓"));
        assert!(
            !narrow[2].contains("shift+enter"),
            "窄框不得显示长标签：{}",
            narrow[2]
        );
        assert!(nspans.prev.is_some(), "退化后仍可点击");
        assert_eq!(crate::render::visible_cols(&narrow[2]), 24);
        // 极窄：不画按钮（但不 panic、不越宽）。
        let (tiny, tspans) = mk(4, None);
        assert_eq!(crate::render::visible_cols(&tiny[2]), 4);
        assert_eq!(tspans.prev, None);
    }

    /// **M2/F3**：框内光标与 placeholder。
    ///
    /// 判据：① `cursor` 位置画反显字符（SGR 7），行宽不变；② 光标列按 CJK 宽 2 换算；
    /// ③ 空查询画占位提示（i18n）且无计数。
    #[test]
    fn f3_box_cursor_and_placeholder() {
        let _lock = crate::strs::test_lock_lang();
        let mk = |q: &str, cursor: Option<usize>| -> Vec<String> {
            render_box(&BoxView {
                width: 40,
                query: q,
                cursor,
                selected: 0,
                total: 0,
                prev_label: "shift+enter",
                next_label: "enter",
                hover: None,
                hover_sgr: "",
            })
            .0
        };
        // ① ASCII 光标落在 'c' 上（"abc"，列 2）⇒ 反显段出现且含 'c'。
        let lines = mk("abc", Some(2));
        assert!(
            lines[1].contains("\u{1b}[7mc\u{1b}[0m"),
            "光标字符应反显：{:?}",
            lines[1]
        );
        assert_eq!(crate::render::visible_cols(&lines[1]), 40, "行宽不变");
        // ② CJK：查询「你好」光标列 2 = 「你」之后 ⇒ 反显的是「好」。
        let lines = mk("你好", Some(2));
        assert!(
            lines[1].contains("\u{1b}[7m好\u{1b}[0m"),
            "CJK 光标列应按宽 2 换算：{:?}",
            lines[1]
        );
        // ③ 空查询 + 无光标 ⇒ 占位提示，无计数。
        let lines = mk("", None);
        assert!(
            lines[1].contains(crate::strs::SEARCH_PLACEHOLDER.current()),
            "空查询应画占位提示：{:?}",
            lines[1]
        );
        assert!(!lines[1].contains('/'), "空查询不得有 i/n 计数");
    }

    /// **性能回归守卫（backlog#2）**：命中数极多时不得退化为 `O(匹配数 × 段数)`。
    ///
    /// 早先每个匹配都从头扫一遍 `spans` ⇒ 单字符查询在 16k 行文档上 **release 实测 4.6s**
    /// （`e` 7.4s）；改为单调 span 游标后同规模 **1.8ms**。
    /// 本测用 2000 行（足以撑开二次复杂度）+ **极宽松** 的 2s 上限：旧实现（debug 下数十秒）
    /// 必红，新实现（debug 毫秒级）稳绿 ⇒ 不是脆弱的时限断言。
    #[test]
    fn many_matches_stay_linear() {
        let lines: Vec<String> = (0..2000)
            .map(|i| format!("{i:04} abcdefghijklmnopqrstuvwxyz ooo 0123456789 tail-{i}"))
            .collect();
        let t = std::time::Instant::now();
        let ms = find_in_lines(&lines, "o");
        let dt = t.elapsed();
        assert!(ms.len() > 5000, "本条必须制造大量命中，实得 {}", ms.len());
        assert!(
            dt.as_millis() < 2000,
            "匹配退化（疑似回到 O(匹配数 × 段数)）：{} 条命中耗时 {dt:?}",
            ms.len()
        );
    }

    /// 带 SGR 的渲染行：语料取可见文本（样式码不得进语料、不得影响列号）。
    #[test]
    fn corpus_skips_sgr_and_internal_marks() {
        let ls = lines(&["\u{1b}[31mred\u{1b}[0m \u{1}block"]);
        let c = build_corpus(&ls);
        let text: String = c.chars.iter().collect();
        assert_eq!(text, "red block", "SGR 与内部块标记不进语料");
        assert_eq!(find_in_lines(&ls, "red block").len(), 1);
    }
}
