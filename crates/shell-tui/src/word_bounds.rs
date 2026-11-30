//! **词边界**（backlog#8/#9 共享基础，D-57 变更登记）——照 pi 1.7.0：
//!
//! - `Intl.Segmenter(word)` 的 Rust 等价：UAX#29 via [`unicode_segmentation`]
//!   **1.13.3**（ASCII 面与 pi 已实测**逐字节等价**；汉字 run：UAX#29 无 CJK
//!   词典数据 ⇒ 按字断——本仓把连续汉字归并成 han run 一词粒度，与旧
//!   `char_class` 近似兼容。「中文按词典逐词」单列后续 Issue，业主裁定 2026-12-04 A）。
//! - 选词合并（pi `utils.js` joiner 表）：`/ - + \ ~ _ .`，规则 `canJoin = 两侧可选
//!   且至少一侧 joiner` ⇒ `foo-bar` 整段选中、「3.14」按词。
//! - 编辑器按词移动（pi `word-navigation.js`）1:1 移植：跳空白 → 跳 word-like 段
//!   （**ASCII 标点边界保留**）→ 标点 run 整跳。
//!
//! 所有入口都吃**可见文本**（调用方先剥 SGR）；SGR/标记不占列 ⇒ 列 ↔ 字节换算由
//! 谁持有行文本谁负责。

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthChar as _;

/// pi `TERMINAL_WORD_SELECTION_JOINERS`：选词时两侧可选 && 至少一侧 joiner ⇒ 合并。
const JOINERS: &[char] = &['/', '-', '+', '\\', '~', '_', '.'];

/// 一段词的**字节**区间（`[start, end)`，对**原始行文本**下标）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteSpan {
    pub start: usize,
    pub end: usize,
}

/// 该字符是否参与「汉字 run 归并」（UAX#29 在 CJK 上按字断 ⇒ 归并成一词）。
fn is_han(c: char) -> bool {
    matches!(c as u32,
        0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F)
}

/// 该段是否全是汉字（UAX#29 把 `你好` 断成两段 ⇒ 两段都 han 才归并）。
fn seg_all_han(text: &str) -> bool {
    text.chars().next().is_some() && text.chars().all(is_han)
}

/// UAX#29 词段 + 汉字 run 归并：返回覆盖全行的 `[(start, end))` 字节区间表（有序、不重叠）。
///
/// 「全行文本」必须已剥 SGR（SGR 不占列、不该进词段）。
#[must_use]
pub fn word_spans(line: &str) -> Vec<ByteSpan> {
    let mut out: Vec<ByteSpan> = Vec::new();
    let mut byte_off = 0usize;
    let mut pending_han: Option<(usize, usize)> = None; // (start, end)
    for seg in line.split_word_bounds() {
        let seg_len = seg.len();
        if seg_all_han(seg) {
            pending_han = Some(match pending_han {
                Some((s, _)) => (s, byte_off + seg_len),
                None => (byte_off, byte_off + seg_len),
            });
        } else {
            if let Some((s, e)) = pending_han.take() {
                out.push(ByteSpan { start: s, end: e });
            }
            out.push(ByteSpan {
                start: byte_off,
                end: byte_off + seg_len,
            });
        }
        byte_off += seg_len;
    }
    if let Some((s, e)) = pending_han {
        out.push(ByteSpan { start: s, end: e });
    }
    out
}

/// 选词区间（pi `getWordAt`/双击）：含 `col`（**可见列**）的词；随 joiner 规则合并。
///
/// 返回**可见列**闭区间 `[start_col, end_col]`（含端点）；`col` 落在空白上 ⇒ `None`
/// （pi：空白不选）。`line` 必须已剥 SGR。
#[must_use]
pub fn word_span_at(line: &str, col: usize) -> Option<(usize, usize)> {
    // 可见列 → 字节偏移（宽度感知：CJK 占 2 列，落半格取其首列所在字）。
    let mut byte_pos = None;
    let mut c = 0usize;
    for (i, ch) in line.char_indices() {
        let w = ch.width().unwrap_or(0);
        if w > 0 && col >= c && col < c + w {
            byte_pos = Some(i);
            break;
        }
        c += w;
    }
    let byte_pos = byte_pos?;
    let spans = word_spans(line);
    let hit = spans
        .iter()
        .copied()
        .find(|s| s.start <= byte_pos && byte_pos < s.end)?;
    if line[hit.start..hit.end].chars().all(char::is_whitespace) {
        return None; // 空白段不选（pi 同：点在空白上不出词）。
    }
    // joiner 合并：向两侧吸收「joiner 相邻段」。
    let mut start = hit.start;
    let mut end = hit.end;
    loop {
        let prev = spans.iter().copied().find(|s| s.end == start);
        if let Some(p) = prev {
            let a = line[p.start..p.end].chars().next_back().unwrap_or(' ');
            let b = line[start..].chars().next().unwrap_or(' ');
            if (JOINERS.contains(&a) || JOINERS.contains(&b))
                && !a.is_whitespace()
                && !b.is_whitespace()
            {
                start = p.start;
                continue;
            }
        }
        break;
    }
    loop {
        let next = spans.iter().copied().find(|s| s.start == end);
        if let Some(n) = next {
            // 边界两字符：合并区间**末字符**（boundary 前）与相邻段**首字符**（boundary 后）。
            let a = line[..end].chars().next_back().unwrap_or(' ');
            let b = line[n.start..n.end].chars().next().unwrap_or(' ');
            if (JOINERS.contains(&a) || JOINERS.contains(&b))
                && !a.is_whitespace()
                && !b.is_whitespace()
            {
                end = n.end;
                continue;
            }
        }
        break;
    }
    // 字节 → 可见列（闭区间端点，宽度感知）。
    let col_of = |bp: usize| {
        line[..bp]
            .chars()
            .map(|ch| ch.width().unwrap_or(0))
            .sum::<usize>()
    };
    Some((col_of(start), col_of(end).saturating_sub(1)))
}

/// 剥一行内的 SGR/CSI 序列（可见文本；backlog#8 选词与 #142 DOC-4 选区共用口径）。
///
/// 口径：`ESC` 后若有 `[`（CSI）⇒ 一直丢弃到**终止字节**（`0x40..=0x7E`）为止；
/// `ESC` 后非 `[` ⇒ 只丢该 `ESC`（其余字符原样保留——保守，不猜多字节序列）。
#[must_use]
pub fn plain_of(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut it = line.chars();
    while let Some(ch) = it.next() {
        if ch != '\u{1b}' {
            out.push(ch);
            continue;
        }
        // CSI：`ESC [` … 终止字节（0x40..=0x7E）
        if it.next() == Some('[') {
            for d in it.by_ref() {
                if ('@'..='~').contains(&d) {
                    break;
                }
            }
        }
    }
    out
}

/// **按词左移目标偏移**（pi `findWordBackward` 1:1，UAX#29 版）：
/// 跳尾部空白 → 跳一个 word-like 段（ASCII 标点边界保留）→ 若落在标点 run 上整跳。
///
/// 汉字 run 按 [`word_spans`] 归并为一词。返回字节偏移。
#[must_use]
pub fn word_left_offset(text: &str, pos: usize) -> usize {
    // 1) 跳尾部空白。
    let mut p = pos;
    while let Some(c) = text[..p].chars().next_back() {
        if !c.is_whitespace() {
            break;
        }
        p -= c.len_utf8();
    }
    if p == 0 {
        return 0;
    }
    // 2) 当前段（含 pos 前一个字符的段）。
    let spans = word_spans(text);
    let cur = spans
        .iter()
        .rev()
        .find(|s| s.start < p && p <= s.end)
        .copied();
    let Some(seg) = cur else { return p };
    // 3) word-like（非空白非纯标点）段整跳；纯标点段只跳**一个字符**（pi：标点边界保留），
    //    但**连续标点 run** 整跳（pi `isPunctuation` run 语义）。
    p = seg.start;
    if is_punct_seg(&text[seg.start..seg.end]) {
        // 若前一段也是标点 ⇒ 连续 run 继续整跳。
        while let Some(prev) = spans.iter().rev().find(|s| s.end == p).copied() {
            if !is_punct_seg(&text[prev.start..prev.end]) {
                break;
            }
            p = prev.start;
        }
    }
    p
}

/// [`word_left_offset`] 的镜像（pi `findWordForward` 1:1）。返回字节偏移。
#[must_use]
pub fn word_right_offset(text: &str, pos: usize) -> usize {
    let mut p = pos;
    while let Some(c) = text[p..].chars().next() {
        if !c.is_whitespace() {
            break;
        }
        p += c.len_utf8();
    }
    if p >= text.len() {
        return text.len();
    }
    let spans = word_spans(text);
    let Some(seg) = spans.iter().copied().find(|s| s.start <= p && p < s.end) else {
        return p;
    };
    p = seg.end;
    if is_punct_seg(&text[seg.start..seg.end]) {
        while let Some(next) = spans.iter().find(|s| s.start == p).copied() {
            if !is_punct_seg(&text[next.start..next.end]) {
                break;
            }
            p = next.end;
        }
    }
    p
}

/// 该段是否「纯 ASCII 标点」（pi `isPunctuation` 段级近似：段内全为 ASCII 标点）。
fn is_punct_seg(seg: &str) -> bool {
    seg.chars().next().is_some() && seg.chars().all(|c| c.is_ascii_punctuation())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// UAX#29 分段 + 汉字 run 归并（ASCII 面与 pi 逐段等价）。
    #[test]
    fn spans_split_ascii_and_merge_han() {
        fn segs(t: &str) -> Vec<&str> {
            word_spans(t)
                .into_iter()
                .map(|s| &t[s.start..s.end])
                .collect()
        }
        assert_eq!(segs("foo bar"), vec!["foo", " ", "bar"]);
        // UAX#29 词内连接符：数字栫点 / 撇号在**词内** ⇒ 整词（与 pi/ICU 等价，实测）。
        assert_eq!(segs("3.14"), vec!["3.14"]);
        assert_eq!(segs("don't"), vec!["don't"]);
        // 段间连接符（`-` 非 UAX#29 词内字符）⇒ 断开，选词时由 joiner 规则合并。
        assert_eq!(segs("foo-bar"), vec!["foo", "-", "bar"]);
        // 汉字 run 归并成一词（UAX#29 每字一断 ⇒ 本仓归并）。
        assert_eq!(segs("你好世界"), vec!["你好世界"]);
        assert_eq!(segs("中文abc"), vec!["中文", "abc"]);
        assert_eq!(segs(""), Vec::<&str>::new());
    }
}

#[cfg(test)]
mod tests2 {
    use super::*;

    /// 双击选词：joiner 合并（`foo-bar` 整段）、点空白不出词、宽度感知列。
    #[test]
    fn word_span_merges_joiners_and_skips_whitespace() {
        // foo-bar：三段 foo/-/bar 经 joiner 合并 ⇒ 整段 [0,6]。
        assert_eq!(word_span_at("foo-bar baz", 0), Some((0, 6)));
        assert_eq!(
            word_span_at("foo-bar baz", 3),
            Some((0, 6)),
            "落 - 上也整段"
        );
        assert_eq!(word_span_at("foo-bar baz", 5), Some((0, 6)), "落 bar 内侧");
        // 空白 ⇒ None（pi 同：点在空白不出词）。
        assert_eq!(word_span_at("foo-bar baz", 7), None);
        // 汉字 run 归并成一词：可见列 0..3（3 个字 ×2 列 ⇒ 列 0..5）。
        assert_eq!(word_span_at("你好世界 x", 0), Some((0, 7)));
        assert_eq!(word_span_at("你好世界 x", 2), Some((0, 7)), "第二字仍同词");
        // 越界列 ⇒ None。
        assert_eq!(word_span_at("ab", 99), None);
        assert_eq!(word_span_at("", 0), None);
    }
}

#[cfg(test)]
mod tests3 {
    use super::*;

    /// 按词移动（pi `word-navigation.js` 三段式）：空白跳过、词整跳、标点 run 整跳。
    #[test]
    fn word_offsets_follow_pi_navigation() {
        let t = "foo bar-baz";
        // 左移：从尾先跳 baz，再跳 -（标点 run 一段），再跳 bar。
        assert_eq!(&t[..word_left_offset(t, t.len())], "foo bar-", "先跳 baz");
        assert_eq!(&t[..word_left_offset(t, 7)], "foo ", "再跳 bar");
        assert_eq!(&t[..word_left_offset(t, 3)], "", "空白 + foo 一起跳");
        // 右移镜像。
        assert_eq!(&t[word_right_offset(t, 0)..], " bar-baz", "先跳 foo");
        assert_eq!(&t[word_right_offset(t, 3)..], "-baz", "空格 + bar 一起跳");
        assert_eq!(&t[word_right_offset(t, 7)..], "baz", "从 - 起整跳标点");
        // 端点安全。
        assert_eq!(word_left_offset(t, 0), 0);
        assert_eq!(word_right_offset(t, t.len()), t.len());
        assert_eq!(word_left_offset("", 0), 0);
        // 汉字 run 一词（UAX#29 按字断 ⇒ 归并）。
        let cjk = "中文 abc";
        assert_eq!(&cjk[..word_left_offset(cjk, cjk.len())], "中文 ");
        assert_eq!(&cjk[..word_left_offset(cjk, 7)], "");
    }
}

#[cfg(test)]
mod tests4 {
    use super::*;

    /// plain_of：剥 SGR/CSI，保留可见文本。
    #[test]
    fn plain_of_strips_csi() {
        assert_eq!(plain_of("ab"), "ab");
        assert_eq!(plain_of("\u{1b}[31mred\u{1b}[0m"), "red");
        assert_eq!(plain_of("a\u{1b}[1mb"), "ab");
        assert_eq!(plain_of(""), "");
    }
}
