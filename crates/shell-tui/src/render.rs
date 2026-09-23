//! 渲染模型（纯逻辑，无终端 IO）：状态行 / 排队行 / 用量行 / 流式缓冲。
//!
//! 全部函数返回文本，供 `backend`（crossterm 薄壳）画到终端——单测在此层完成
//! （TC-AC6-1 的机测代理：7 态显示正确性）。CJK 宽度用 unicode-width（裁定 #4/#7）。

use unicode_width::UnicodeWidthChar as _;
use unicode_width::UnicodeWidthStr as _;

use crate::state::TuiState;

/// 7 态状态行文案（TC-AC6-1 机测代理：每态显示正确）。
pub fn status_line(state: TuiState) -> String {
    let (marker, label) = match state {
        TuiState::Idle => ("●", "待命"),
        TuiState::Thinking => ("◐", "思考中"),
        TuiState::Tool => ("⚙", "执行工具"),
        TuiState::Approval => ("⏸", "等待审批"),
        TuiState::Producing => ("✎", "写产物"),
        TuiState::Done => ("✔", "完成"),
        TuiState::Failed => ("✖", "失败"),
    };
    format!("{marker} {label}")
}

/// 排队行（AC-11 承接，裁定 #4）：「⏳ 排队中（第 N 位）…」。
pub fn queued_line(position: usize) -> String {
    format!("⏳ 排队中（第 {position} 位）——上一任务结束后自动开始")
}

/// 用量行（AC-12，裁定 #5）：`上下文 {used}/{limit}（{pct}%）` + 阈值提示。
pub fn usage_line(used: u64, limit: u64) -> String {
    let pct = used
        .saturating_mul(100)
        .checked_div(limit)
        .unwrap_or(0)
        .min(100);
    let mut line = format!("上下文 {}/{}（{pct}%）", format_k(used), format_k(limit));
    if pct >= 95 {
        line.push_str("  ⚠⚠ 超限预警：请精简对话（压缩 → M1b）");
    } else if pct >= 80 {
        line.push_str("  ⚠ 接近上下文上限");
    }
    line
}

/// k 格式：`38.2k` / `128k`（1 位小数，整数不带小数点）。
pub fn format_k(v: u64) -> String {
    if v >= 1000 {
        let k = v as f64 / 1000.0;
        if (k - k.trunc()).abs() < f64::EPSILON {
            format!("{}k", k as u64)
        } else {
            format!("{k:.1}k")
        }
    } else {
        v.to_string()
    }
}

/// 按**显示列**截断一行（CJK=2 列；不劈字符）——#94 排版修正。
pub fn truncate_cols(line: &str, max_cols: usize) -> String {
    let mut out = String::new();
    let mut cols = 0usize;
    for ch in line.chars() {
        let w = ch.width().unwrap_or(1).max(1);
        if cols + w > max_cols {
            break;
        }
        cols += w;
        out.push(ch);
    }
    out
}

/// 截断并**补空格到整行宽**（清上一帧同位置残影；#94）。
pub fn pad_to_width(line: &str, width: usize) -> String {
    let mut s = truncate_cols(line, width);
    let cur = s.width();
    if cur < width {
        s.push_str(&" ".repeat(width - cur));
    }
    s
}

/// 组帧（#94，纯逻辑）：流式区垂直截断 + 旁路/状态/输入行 + 列补齐。
/// `queued: Option<usize>` / `usage: Option<(u64,u64)>` 为旁路行入参。
pub fn build_frame(
    text: &str,
    queued: Option<usize>,
    usage: Option<(u64, u64)>,
    state: TuiState,
    line: &str,
    width: usize,
    height: usize,
) -> String {
    let width = width.max(40);
    let height = height.max(12);
    let body_lines = height.saturating_sub(4).max(1);
    let mut lines: Vec<String> = Vec::new();
    if !text.is_empty() {
        let all: Vec<&str> = text.split('\n').collect();
        let start = all.len().saturating_sub(body_lines);
        for l in &all[start..] {
            lines.push(pad_to_width(l, width.saturating_sub(1)));
        }
    }
    if let Some(position) = queued {
        lines.push(pad_to_width(
            &queued_line(position),
            width.saturating_sub(1),
        ));
    }
    if let Some((used, limit)) = usage {
        lines.push(pad_to_width(
            &usage_line(used, limit),
            width.saturating_sub(1),
        ));
    }
    lines.push(pad_to_width(&status_line(state), width.saturating_sub(1)));
    lines.push(pad_to_width(&format!("> {line}█"), width.saturating_sub(1)));
    // ★ raw mode 下终端不做 \n→\r\n 翻译（ONLCR 关闭）——行分隔必须显式 \r\n，
    //   否则每行写完列位置不归零 ⇒ 内容沿列方向堆积成「多列马赛克」（#94 走查实证）。
    lines.join("\r\n")
}

/// 流式缓冲：token 增量累积 + 尾部跟随（裁定 #7）。
#[derive(Debug, Clone, Default)]
pub struct StreamBuffer {
    text: String,
}

impl StreamBuffer {
    pub fn new() -> Self {
        Self::default()
    }

    /// 追加增量。
    pub fn push(&mut self, delta: &str) {
        self.text.push_str(delta);
    }

    /// 全文（交付/T12 侧需要时）。
    pub fn text(&self) -> &str {
        &self.text
    }

    /// 取尾部 `max_cols` **显示列**的内容（CJK=2 列；不劈字符）。
    pub fn tail_by_width(&self, max_cols: usize) -> String {
        if self.text.width() <= max_cols {
            return self.text.clone();
        }
        let mut start = 0;
        for (i, _) in self.text.char_indices() {
            if self.text[i..].width() <= max_cols {
                start = i;
                break;
            }
        }
        self.text[start..].to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-AC6-1 机测代理：7 态状态行文案互异且非空。
    #[test]
    fn tc_ac6_1_status_lines_distinct_and_labeled() {
        let states = [
            TuiState::Idle,
            TuiState::Thinking,
            TuiState::Tool,
            TuiState::Approval,
            TuiState::Producing,
            TuiState::Done,
            TuiState::Failed,
        ];
        let lines: Vec<String> = states.iter().map(|s| status_line(*s)).collect();
        for l in &lines {
            assert!(!l.is_empty(), "状态行不得为空");
        }
        let mut uniq = lines.clone();
        uniq.sort();
        uniq.dedup();
        assert_eq!(uniq.len(), 7, "7 态文案必须互异：{lines:?}");
        assert!(lines[0].contains("待命"));
        assert!(lines[1].contains("思考中"));
        assert!(lines[3].contains("等待审批"));
        assert!(lines[6].contains("失败"));
    }

    /// TC-AC11-2 承接：排队行含位置与「不静默」语义。
    #[test]
    fn tc_ac11_2_queued_line_shows_position() {
        let l = queued_line(2);
        assert!(l.contains("第 2 位"), "{l}");
        assert!(l.contains("排队"), "{l}");
    }

    /// TC-AC12-1：用量行格式 + 阈值提示（80/95 边界逐值验证）。
    #[test]
    fn tc_ac12_1_usage_line_format_and_thresholds() {
        // 规格 shape：38.2k/128k
        let l = usage_line(38_200, 128_000);
        assert!(l.contains("上下文 38.2k/128k"), "{l}");
        assert!(l.contains("29%"), "{l}"); // 29.84% 整除截断
        assert!(!l.contains("⚠"), "29% 无提示：{l}");
        // 阈值边界：79.9% 无提示，80% 提示，94.9% 仍一级，95% 二级
        assert!(!usage_line(79_900, 100_000).contains("⚠"));
        assert!(usage_line(80_000, 100_000).contains("接近上下文上限"));
        let mid = usage_line(94_900, 100_000);
        assert!(mid.contains("接近上下文上限"), "{mid}");
        assert!(!mid.contains("超限预警"), "{mid}");
        let high = usage_line(95_000, 100_000);
        assert!(high.contains("超限预警"), "{high}");
        assert!(high.contains("M1b"), "{high}");
    }

    /// format_k：整数不带小数点、1 位小数、千以下原样。
    #[test]
    fn format_k_shapes() {
        assert_eq!(format_k(128_000), "128k");
        assert_eq!(format_k(38_200), "38.2k");
        assert_eq!(format_k(999), "999");
        assert_eq!(format_k(0), "0");
    }

    /// StreamBuffer：增量累积 + 尾部跟随（CJK 不劈字）。
    #[test]
    fn stream_buffer_tail_follows_and_keeps_cjk_chars() {
        let mut b = StreamBuffer::new();
        b.push("你好");
        b.push("，世界");
        assert_eq!(b.text(), "你好，世界");
        // 显示宽度：CJK 每 char 2 列；取 6 列 ⇒ 尾部 3 个 CJK 字符
        let tail = b.tail_by_width(6);
        assert_eq!(tail, "，世界", "不劈字：{tail}");
        // 宽度足够 ⇒ 全文
        assert_eq!(b.tail_by_width(100), "你好，世界");
    }

    /// StreamBuffer：ASCII 尾部取列。
    #[test]
    fn stream_buffer_tail_ascii() {
        let mut b = StreamBuffer::new();
        b.push("0123456789");
        assert_eq!(b.tail_by_width(4), "6789");
    }
}

#[cfg(test)]
mod frame_tests {
    use super::*;

    /// #94：垂直截断——流式区只保留尾部 body_lines 行，状态/输入行恒在末尾。
    #[test]
    fn build_frame_truncates_vertically_and_keeps_status_input() {
        let text = "l1\nl2\nl3\nl4\nl5\nl6";
        let f = build_frame(text, None, None, TuiState::Idle, "abc", 40, 10);
        let lines: Vec<&str> = f.split('\n').collect();
        // height=10 ⇒ body_lines=6 ⇒ 全部 6 行都在；状态行/输入行在最后
        assert_eq!(lines.len(), 8, "{lines:?}");
        assert!(lines[6].contains("待命"));
        assert!(lines[7].contains("> abc█"));
    }

    /// #94：超高流式内容裁掉头部，尾部保留（含 CJK 不劈字）。
    #[test]
    fn build_frame_keeps_tail_and_cjk_intact() {
        let text = "头部丢弃\nl2\nl3\nl4\nl5\nl6\nl7\nl8\nl9\nl10\nl11\nl12";
        let f = build_frame(text, None, None, TuiState::Producing, "", 40, 10);
        assert!(!f.contains("头部丢弃"), "头部必须被垂直截断");
        assert!(f.contains("l12"));
        for l in f.split('\n') {
            assert!(l.chars().count() <= 40, "行不得超宽：{l:?}");
        }
    }

    /// #94：宽度异常兜底（width<40/height<12 仍产出可用帧）。
    #[test]
    fn build_frame_guards_degenerate_size() {
        let f = build_frame("x", None, None, TuiState::Idle, "", 5, 3);
        assert!(f.contains("> █"));
        assert!(f.contains("待命"));
    }
}
