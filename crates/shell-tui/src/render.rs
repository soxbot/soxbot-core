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

/// 转轮帧（#112-P4d 业主实测回流：提交后零动态指示＝「像死了」）。
/// 运行态（非 Idle/Done/Failed）每帧推进一格；10 帧循环。
const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

#[must_use]
pub fn spinner_frame(tick: usize) -> &'static str {
    SPINNER[tick % SPINNER.len()]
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

/// SGR 参数字符判定（数字/分号/问号私有标记）。
fn sgr_param(c: char) -> bool {
    c.is_ascii_digit() || c == ';' || c == '?'
}

/// 剥除 ANSI CSI 序列后的**显示列宽**（CJK=2 列；转义序列零宽）——pad 补齐口径。
pub fn visible_cols(line: &str) -> usize {
    let mut cols = 0usize;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                while let Some(&c) = chars.peek() {
                    if c == 'm' || !sgr_param(c) {
                        if c == 'm' {
                            chars.next();
                        }
                        break;
                    }
                    chars.next();
                }
            } else if chars.peek() == Some(&'_') {
                // #112-P6b：APC 序列（光标标记）——ESC _ … BEL 整体零宽。
                chars.next();
                while let Some(&c) = chars.peek() {
                    chars.next();
                    if c == '\u{7}' {
                        break;
                    }
                }
            }
            continue;
        }
        cols += ch.width().unwrap_or(1).max(1);
    }
    cols
}

/// 按**显示列**截断一行（CJK=2 列；不劈字符）——#94 排版修正。
/// #112-P4a（业主实测反馈）：**SGR 感知**——转义序列零宽放行且**不劈序列**
/// （劈裂的 `\u{1b}[1;` 会让终端吞掉后续整段显示＝「屏幕无反馈」根因）；
/// 超宽丢正文时仍继续收集序列（保尾部复位码完整，防色泄漏到下一行）。
pub fn truncate_cols(line: &str, max_cols: usize) -> String {
    let mut out = String::new();
    let mut cols = 0usize;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            out.push(ch);
            if chars.peek() == Some(&'[') {
                out.push(chars.next().unwrap());
                while let Some(&c) = chars.peek() {
                    if !sgr_param(c) {
                        if c == 'm' {
                            out.push(c);
                            chars.next();
                        }
                        break;
                    }
                    out.push(c);
                    chars.next();
                }
            } else if chars.peek() == Some(&'_') {
                // #112-P6b：APC 序列整体放行（零宽，不占列）。
                out.push(chars.next().unwrap());
                while let Some(&c) = chars.peek() {
                    out.push(c);
                    chars.next();
                    if c == '\u{7}' {
                        break;
                    }
                }
            }
            continue;
        }
        let w = ch.width().unwrap_or(1).max(1);
        if cols + w > max_cols {
            continue; // 超宽：丢正文但继续扫（尾码放行）
        }
        cols += w;
        out.push(ch);
    }
    out
}

/// 截断并**补空格到整行宽**（清上一帧同位置残影；#94）。
/// 补齐数按 `visible_cols`（剥码宽）——含 SGR 行不再被转义字节虚增列数。
pub fn pad_to_width(line: &str, width: usize) -> String {
    let mut s = truncate_cols(line, width);
    let cur = visible_cols(&s);
    if cur < width {
        s.push_str(&" ".repeat(width - cur));
    }
    s
}

/// 流式行**尾随切片**：取末尾 `max_cols` 显示列（#112-P4c，裁定 #7 尾部跟随的列方向落地）。
/// SGR 感知——转义序列零宽整体跳过（不劈序列）；切片起点含码行前置复位码防色态泄漏。
pub fn tail_slice(line: &str, max_cols: usize) -> String {
    if visible_cols(line) <= max_cols {
        return line.to_string();
    }
    let chars: Vec<char> = line.chars().collect();
    let mut cols = 0usize;
    let mut start = chars.len();
    let mut i = chars.len();
    while i > 0 {
        i -= 1;
        let c = chars[i];
        if c == 'm' {
            // 可能是 SGR 序列尾——向前找「ESC [ 参数* m」整体（零宽跳过）。
            let mut j = i;
            let mut seq_start = None;
            while j > 0 {
                j -= 1;
                if sgr_param(chars[j]) {
                    continue;
                }
                if chars[j] == '[' && j > 0 && chars[j - 1] == '\u{1b}' {
                    if chars[j + 1..i].iter().all(|&x| sgr_param(x)) {
                        seq_start = Some(j - 1);
                    }
                    break;
                }
                break;
            }
            if let Some(s0) = seq_start {
                i = s0; // 跳到 ESC——序列整体不计显示列
                start = s0;
                continue;
            }
        }
        if c == '\u{1b}' {
            // 畸形/非 CSI 转义：零宽处理，不吞显示列。
            start = i;
            continue;
        }
        let w = c.width().unwrap_or(1).max(1);
        cols += w;
        if cols > max_cols {
            start = i + 1;
            break;
        }
        start = i;
    }
    let sliced: String = chars[start..].iter().collect();
    if start > 0 && line.contains('\u{1b}') {
        // 切掉了前缀且原行含码：前置复位（切片可能落在开码区间内）。
        return format!("\u{1b}[0m{sliced}");
    }
    sliced
}

/// 组帧（#94，纯逻辑）：流式区垂直截断 + 旁路/状态/输入行 + 列补齐。
/// `queued: Option<usize>` / `usage: Option<(u64,u64)>` 为旁路行入参。
/// 帧参数上下文（#97：底部锚定布局的数据面）。
pub struct FrameCtx<'a> {
    /// 流式/对话文本（可含 \n）。
    pub text: &'a str,
    pub state: TuiState,
    /// 当前输入行缓冲。
    pub line: &'a str,
    /// 排队位（M1b 接入；None=无）。
    pub queued: Option<usize>,
    /// 用量 (used, limit)（None=未上报）。
    pub usage: Option<(u64, u64)>,
    /// 当前执行中的工具名（None=无）。
    pub current_tool: Option<&'a str>,
    /// 已装载技能数（`/reload` 计数联动，TC-A6-2；M1b 起数据化，替代 M1a 静态文案）。
    pub skill_count: usize,
    /// 节点进度（#100-T6；None = 无编排/单节点，不显示计数段）。
    pub nodes_progress: Option<(usize, usize)>,
    /// 工作目录（~ 缩写后）。
    pub cwd: &'a str,
    /// 渠道/模型（如 `jingyuan/glm-5.3`）。
    pub provider_model: &'a str,
    /// 转轮帧号（#112-P4d：调用方每帧 +1；运行态驱动动态指示）。
    pub spinner_tick: usize,
    /// 输入行光标**字节位**（#112-P6b：`line[..pos]` 前缀显示列 = 硬件光标列；
    /// None = 行尾——向后兼容）。
    pub cursor_pos: Option<usize>,
    /// 状态区着色（#112-P6d：cli 侧由 tui_theme role_sgr 填入 SGR 参数串；
    /// None 段 = 降级裸文本）。字段序对应：状态行/标签/次要值/警示。
    pub colors: StatusColors,
    pub width: usize,
    pub height: usize,
}

/// 状态区 4 色（#112-P6d）：SGR 参数串直通（None=裸文本降级）。
/// - `state`：状态行整行（tool_ok/tool_err 按态）
/// - `label`：标签段（●/📁/上下文 前缀，muted）
/// - `value`：值段（skill/目录/模型/用量值，text）
/// - `warn`：用量阈值警示段（warning）
#[derive(Debug, Clone, Default)]
pub struct StatusColors {
    pub state: Option<String>,
    pub label: Option<String>,
    pub value: Option<String>,
    pub warn: Option<String>,
}

impl StatusColors {
    /// 包一段（有色：`ESC[{sgr}m{text}ESC[0m`；无色：原样）。
    fn paint(&self, c: &Option<String>, text: &str) -> String {
        match c {
            Some(sgr) if !sgr.is_empty() => format!("\u{1b}[{sgr}m{text}\u{1b}[0m"),
            _ => text.to_string(),
        }
    }
}

/// 组帧（#97，#112-P6a **inline 重锚**）：输出「活动区」——未提交流式块尾行 + 状态区
/// （横线/输入/横线/状态/目录渠道/用量）。完整历史行由会话层经 `commit` 落终端原生
/// scrollback（天然可滚轮回看/终端搜索）；屏上只画底部活动区，每行按显示列截断+补齐
/// （清残影，CJK 不劈字）；行分隔显式 \r\n（raw mode 无 ONLCR，#94 走查实证）。
/// #112-P4c：流式行**水平尾随**保留——进行中单行尾随切片，新内容可见。
pub fn build_frame(ctx: &FrameCtx) -> String {
    let width = ctx.width.max(40);
    let height = ctx.height.max(12);
    // 底部保留行：横线/输入/横线/状态 skill/目录渠道/用量 = 6
    let reserved = 6usize;
    let sep: String = "─".repeat(width.saturating_sub(1));
    // #97 补全清单：输入以 / 开头 ⇒ 前缀过滤 12 命令（插在输入行上方）
    let completions: Vec<String> = if ctx.line.starts_with('/') && !ctx.line.is_empty() {
        crate::slash::COMMANDS
            .iter()
            .filter(|c| c.starts_with(ctx.line))
            .map(|c| format!("  {c}"))
            .collect()
    } else {
        Vec::new()
    };
    let reserved_total = reserved + completions.len();
    let body_lines = height.saturating_sub(reserved_total).max(1);
    // 未提交流式块（ctx.text = pending，会话层按行水位切分后的尾部）：取尾 body_lines 行。
    // 行数可变（draw 从 height-n 起画 ⇒ 状态区恒钉屏底）；无 pending ⇒ 活动区=状态区。
    let mut lines: Vec<String> = Vec::new();
    if !ctx.text.is_empty() {
        let mut all: Vec<&str> = ctx.text.split('\n').collect();
        if all.last() == Some(&"") {
            all.pop(); // 尾 \n 的空尾巴不占活动区行（内容已完整，等下一块）
        }
        // #112-P6f：**按显示宽度软折行**再取尾部 body_lines 行——进行中的长
        // 流式行不再被水平裁剪成「永远一行」（业主实测：流式只在一行里堆字、
        // 不换行）；折行后活动区随内容长高，最新内容恒在最后一行可见。
        // 折行是 SGR-aware（wrap_ansi：CJK 不劈字、色码整体跟随、APC 零宽）。
        let mut wrapped: Vec<String> = Vec::new();
        for l in &all {
            let mut ws = crate::markdown::wrap_ansi(l, width.saturating_sub(1));
            if ws.is_empty() {
                ws.push(String::new());
            }
            wrapped.extend(ws);
        }
        let start = wrapped.len().saturating_sub(body_lines);
        for l in &wrapped[start..] {
            lines.push(pad_to_width(l, width.saturating_sub(1)));
        }
    }
    if let Some(position) = ctx.queued {
        lines.push(pad_to_width(
            &queued_line(position),
            width.saturating_sub(1),
        ));
    }
    lines.push(pad_to_width(&sep, width));
    for c in &completions {
        lines.push(pad_to_width(c, width.saturating_sub(1)));
    }
    // #112-P6b：输入行 = `> ` + 前缀 + [MARKER] + 后缀（假块光标退役）——
    // MARKER 埋在光标插入位，backend 剥除并定位硬件光标到该显示列；
    // IME 候选窗随之跟随。pad 前埋（MARKER 零宽，visible_cols 天然忽略非 SGR
    // ESC——见 lone-ESC 分支），pad_to_width 保行宽清残影。
    let cpos = ctx.cursor_pos.unwrap_or(ctx.line.len());
    let cpos = cpos.min(ctx.line.len());
    let input = format!(
        "> {}{}{}",
        &ctx.line[..cpos],
        crate::backend::MARKER,
        &ctx.line[cpos..]
    );
    lines.push(pad_to_width(&input, width.saturating_sub(1)));
    lines.push(pad_to_width(&sep, width));
    // #112-P4d/#112-P6d：状态行 + 运行态转轮；状态区四段经 StatusColors 着色
    // （cli 侧 tui_theme role_sgr 注入；测试 None = 裸文本降级）。
    let c = &ctx.colors;
    let busy = !matches!(
        ctx.state,
        TuiState::Idle | TuiState::Done | TuiState::Failed
    );
    let spinner = if busy {
        spinner_frame(ctx.spinner_tick)
    } else {
        " "
    };
    // 状态行色按态分派（失败红/完成绿/其余 label 色）。
    let state_color = match ctx.state {
        TuiState::Failed => c.state.clone(),
        TuiState::Done => c.state.clone(),
        _ => c.label.clone(),
    };
    let status_painted = c.paint(&state_color, &status_line(ctx.state));
    let tool_seg = ctx
        .current_tool
        .map(|t| format!(" · {}", c.paint(&c.state, &format!("⚙ {t}"))))
        .unwrap_or_default();
    let nodes_seg = match ctx.nodes_progress {
        Some((done, total)) => format!(
            "  · {}",
            c.paint(&c.value, &format!("nodes {done}/{total}"))
        ),
        None => String::new(),
    };
    lines.push(pad_to_width(
        &format!(
            "{spinner} {}{}  · {}{nodes_seg}",
            status_painted,
            tool_seg,
            c.paint(&c.value, &format!("skill: {}", ctx.skill_count)),
        ),
        width.saturating_sub(1),
    ));
    lines.push(pad_to_width(
        &format!(
            "{} {}  ·  {}",
            c.paint(&c.label, "📁"),
            c.paint(&c.value, ctx.cwd),
            c.paint(&c.value, ctx.provider_model),
        ),
        width.saturating_sub(1),
    ));
    let usage_row = match ctx.usage {
        Some((used, limit)) => {
            let pct = used
                .saturating_mul(100)
                .checked_div(limit)
                .unwrap_or(0)
                .min(100);
            let base = format!(
                "{} {}",
                c.paint(&c.label, "上下文"),
                c.paint(&c.value, &usage_line(used, limit)),
            );
            // 阈值警示段独立着色（usage_line 尾巴含 ⚠ 文案）。
            if pct >= 80 {
                let warn_note = if pct >= 95 {
                    "  ⚠⚠ 超限预警：请精简对话"
                } else {
                    "  ⚠ 接近上下文上限"
                };
                let _ = &base;
                format!(
                    "{} {}",
                    c.paint(&c.label, "上下文"),
                    c.paint(
                        &c.value,
                        &format!("上下文 {}/{}（{pct}%）", format_k(used), format_k(limit))
                    ),
                ) + &c.paint(&c.warn, warn_note)
            } else {
                base
            }
        }
        None => format!(
            "{} {}",
            c.paint(&c.label, "⏳ 上下文"),
            c.paint(&c.value, "—/—（—%）")
        ),
    };
    lines.push(pad_to_width(&usage_row, width.saturating_sub(1)));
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

    /// #112-P4a（业主实测反馈·真 TTY 维度）：SGR 感知截断/补齐——
    /// 序列零宽、不劈序列（劈裂 `\u{1b}[1;` ⇒ 终端吞后续显示＝「无反馈」根因）、
    /// 超宽保尾码防色泄漏、残缺序列不吞正文、pad 按剥码宽。
    #[test]
    fn sgr_aware_truncate_pad() {
        let styled = "\u{1b}[1;36m❯ 你好\u{1b}[0m";
        assert_eq!(visible_cols(styled), 6); // ❯1 空1 你2 好2
        // pad：补齐按剥码宽（10 列 → 补 4 空格）；序列完整保留。
        let padded = pad_to_width(styled, 10);
        assert_eq!(visible_cols(&padded), 10);
        assert!(padded.starts_with("\u{1b}[1;36m"));
        assert!(padded.ends_with("\u{1b}[0m    "));
        // 截断：序列整体保留（不劈）、正文按列丢、尾码保留（防色泄漏）。
        assert_eq!(truncate_cols(styled, 4), "\u{1b}[1;36m❯ 你\u{1b}[0m");
        assert_eq!(truncate_cols(styled, 1), "\u{1b}[1;36m❯\u{1b}[0m");
        // 残缺序列（无 m）：终止于非参数字符，正文不吞。
        assert_eq!(truncate_cols("\u{1b}[1;3你好", 10), "\u{1b}[1;3你好");
        // ESC 后非 [（非 CSI 序列）：不进入序列收集，逐字按正文处理。
        assert_eq!(truncate_cols("\u{1b}M你好", 10), "\u{1b}M你好");
        assert_eq!(visible_cols("\u{1b}M你好"), 5);
        // #112-P6b：APC 序列（光标标记）零宽——不计列、不劈裂。
        let apc = "> \u{1b}_pi:c\u{7}";
        assert_eq!(visible_cols(apc), 2, "APC 零宽");
        assert_eq!(truncate_cols(apc, 4), apc);
        // 无 ANSI 行为与旧版一致（回归）。
        assert_eq!(truncate_cols("中文abc", 4), "中文");
        assert_eq!(pad_to_width("ab", 4), "ab  ");
    }

    /// #112-P4c（业主实测回流）：流式行尾随切片——新内容可见（旧行为截头会
    /// 让追加在超宽单行尾部的 delta 永远不可见）；SGR 感知：序列不劈、越界前置复位。
    #[test]
    fn tail_slice_follows_tail_and_respects_sgr() {
        // 纯文本长行：尾部保留（CJK 不劈）。
        let long = format!("{}END", "甲".repeat(60));
        let t = tail_slice(&long, 10);
        assert!(t.ends_with("END"), "{t:?}");
        assert_eq!(t.chars().filter(|&c| c == '甲').count(), 3, "{t:?}");
        // 短行原样返回。
        assert_eq!(tail_slice("短行", 10), "短行");
        // 块首开码在头部（流式块形态）：切片前置复位防色泄漏，尾部完整。
        let styled = format!("\u{1b}[1;32m{}END", "甲".repeat(60));
        let t2 = tail_slice(&styled, 10);
        assert!(t2.starts_with("\u{1b}[0m"), "{t2:?}");
        assert!(t2.ends_with("END"), "{t2:?}");
        // 开码落在尾随窗内：序列整体保留（不劈）。
        let mid = format!("{}\u{1b}[1;32m{}END", "甲".repeat(60), "乙".repeat(40));
        let t3 = tail_slice(&mid, 10);
        assert!(t3.ends_with("END"), "{t3:?}");
        assert!(!t3.contains("\u{1b}[1;"), "{t3:?}");
        // 开码紧贴尾随窗边界：扫描分支覆盖（序列向前收集到 ESC 整体零宽）。
        let edge = format!("{}\u{1b}[1;32m尾", "甲".repeat(58));
        let t4 = tail_slice(&edge, 10);
        assert!(t4.contains("尾"), "{t4:?}");
        // lone ESC（畸形）：零宽不吞显示列。
        assert_eq!(tail_slice("A\u{1b}B", 10), "A\u{1b}B");
        assert_eq!(visible_cols("A\u{1b}B"), 2);
    }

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

    fn ctx(text: &str, width: usize, height: usize) -> FrameCtx<'_> {
        FrameCtx {
            text,
            state: TuiState::Idle,
            line: "",
            queued: None,
            usage: Some((291, 1000)),
            current_tool: None,
            skill_count: 0,
            nodes_progress: None,
            cwd: "~/soxbot",
            provider_model: "jingyuan/glm-5.3",
            spinner_tick: 0,
            cursor_pos: None,
            colors: Default::default(),
            width,
            height,
        }
    }

    /// #112-P6f：活动区**按宽度软折行**——长 pending 行不再被水平裁成「永远一行」
    ///（业主实测「流式只在一行里堆字、不换行」）；折行后活动区随内容长高，
    /// 取尾部 body_lines 行（最新内容恒可见）。
    #[test]
    fn pending_wraps_instead_of_single_line() {
        // 单条超长逻辑行（无 \n）：宽 60 ⇒ 折成多行，帧行数 > 1+6。
        //（注：build_frame 对宽度有 40 的下限夹紧——测试须用 > 40 的宽度。）
        let long = "甲".repeat(80);
        let f = build_frame(&ctx(&long, 60, 24));
        let lines: Vec<&str> = f.split("\r\n").collect();
        assert!(
            lines.len() > 7,
            "长行应折成多行（>1 pending 行）：{} 行 {lines:?}",
            lines.len()
        );
        // 尾部内容可见（最后一行含末尾内容）。
        assert!(f.contains('甲'), "内容可见");
        // 折行不劈字：每行可见列 ≤ width-1（20-1=19）。
        for l in &lines[..lines.len() - 6] {
            assert!(
                visible_cols(l) <= 59,
                "折行超宽：{} 列 {l:?}",
                visible_cols(l)
            );
        }
        // 多逻辑行 + 长行混合：行数 ≥ 逻辑行数。
        let mixed = "短\n".to_string() + &"乙".repeat(60);
        let f2 = build_frame(&ctx(&mixed, 60, 24));
        assert!(f2.split("\r\n").count() > 8, "混合折行");
    }

    /// TC-B10-1（#100 §4.6）：节点计数行——Some 显示 nodes {done}/{total}；None 不显示。
    #[test]
    fn tc_b10_1_nodes_progress_line() {
        let mut c = ctx("流", 80, 24);
        c.nodes_progress = Some((2, 4));
        let f = build_frame(&c);
        assert!(f.contains("nodes 2/4"), "计数段缺失：{f}");
        // None（单节点/M1a 形态）⇒ 无计数段。
        let f2 = build_frame(&ctx("流", 80, 24));
        assert!(!f2.contains("nodes "), "无编排不得显示计数段：{f2}");
    }

    /// #97 AC-1 / #112-P6a：帧=活动区（pending 尾部 + 状态区）——横线/输入/横线/三状态行
    /// 恒在帧尾；行数 = pending 行数 + 6（不再恒等于终端 height，历史行走 commit→scrollback）。
    #[test]
    fn bottom_status_block_always_present() {
        let f = build_frame(&ctx("l1\nl2\nl3", 80, 24));
        let lines: Vec<&str> = f.split("\r\n").collect();
        // pending 3 行 + 状态区 6 行（横线/输入/横线/状态/目录渠道/用量）。
        assert_eq!(lines.len(), 9, "帧行数 = pending+6：{lines:?}");
        assert!(lines[3].starts_with("─"), "上横线");
        assert!(lines[4].starts_with("> "), "输入行");
        assert!(lines[5].starts_with("─"), "下横线");
        assert!(
            lines[6].contains("待命") && lines[6].contains("skill"),
            "状态1 状态行+skill（#112-P4d 改版：状态行入状态区）"
        );
        assert!(
            lines[7].contains("~/soxbot") && lines[7].contains("jingyuan/glm-5.3"),
            "状态2 目录+渠道模型"
        );
        assert!(lines[8].contains("上下文"), "状态3 用量");
        // pending 3 行保头（完整历史行不尾随）；第三行「l3」在帧内。
        assert!(f.contains("l1") && f.contains("l3"), "完整行保头：{f}");
        // 无 pending ⇒ 纯状态区 6 行。
        let f2 = build_frame(&ctx("", 80, 24));
        assert_eq!(f2.split("\r\n").count(), 6, "无 pending=6 行状态区");
    }

    /// #97 AC-2/AC-3：垂直截断不顶飞状态区（CJK 不劈字）；工具名实时显示。
    #[test]
    fn vertical_truncation_and_tool_display() {
        let text = format!(
            "头部丢弃\n{}",
            (2..=30)
                .map(|i| format!("标记{i}"))
                .collect::<Vec<_>>()
                .join("\n")
        );
        let mut c = ctx(&text, 80, 24);
        c.current_tool = Some("bash");
        let f = build_frame(&c);
        assert!(!f.contains("头部丢弃"), "头部应被垂直截断");
        assert!(f.contains("标记30"), "尾部保留");
        assert!(f.contains("⚙ bash"), "当前工具段（新形态 · ⚙ 工具名）");
        let mut c2 = ctx("", 80, 24);
        c2.current_tool = None;
        assert!(build_frame(&c2).contains("● 待命"));
        // #112-P4d：运行态转轮——tick 推进换帧字符。
        let mut c3 = ctx("", 80, 24);
        c3.state = TuiState::Thinking;
        c3.spinner_tick = 0;
        let f0 = build_frame(&c3);
        c3.spinner_tick = 3;
        let f3 = build_frame(&c3);
        assert!(
            f0.contains("◐ 思考中") && f0.contains("⠋"),
            "运行态行含状态+转轮"
        );
        assert!(f3.contains("⠸"), "tick 推进转轮字符变化");
    }

    /// #97：宽度/高度异常兑底（小窗仍产出完整状态区）。
    /// #112-P6b：假块光标退役——输入行含 MARKER（硬件光标锚），不再有 █。
    #[test]
    fn build_frame_guards_degenerate_size() {
        let f = build_frame(&ctx("x", 5, 3));
        // ctx 助手 line=""（空行）：输入行 = "> " + MARKER（硬件光标锚）。
        assert!(f.contains("> "), "{f}");
        assert!(f.contains(crate::backend::MARKER), "输入行埋光标标记：{f}");
        assert!(!f.contains('█'), "假块光标已退役：{f}");
        // MARKER 零宽：pad 后整行剥码宽 = pad 目标宽（40-1=39）——若 APC 被
        // 计列，宽度会虚增 5（_pi:c）。零宽语义 = 行宽不因标记虚增。
        let input_row = f
            .split("\r\n")
            .find(|l| l.contains("\u{1b}_pi:c"))
            .expect("MARKER 行");
        assert_eq!(
            visible_cols(input_row),
            39,
            "APC 零宽不虚增行宽：{input_row:?}"
        );
        // 纯内容（无 pad）："> " + MARKER 剥码宽 = 2。
        assert_eq!(visible_cols("> \u{1b}_pi:c\u{7}"), 2);
        assert!(f.contains("待命"));
        assert!(f.contains("上下文"));
    }

    /// #97 补全清单：`/` 列全部 12 命令；前缀过滤；非 / 不出现。
    #[test]
    fn slash_completion_listing() {
        let mut c = ctx("", 80, 24);
        c.line = "/";
        let f = build_frame(&c);
        for cmd in crate::slash::COMMANDS {
            assert!(f.contains(cmd), "应列出 {cmd}");
        }
        let mut c2 = ctx("", 80, 24);
        c2.line = "/mo";
        let f2 = build_frame(&c2);
        assert!(f2.contains("/model"), "前缀命中 /model");
        assert!(!f2.contains("/quit"), "非前缀不出现");
        let f3 = build_frame(&ctx("", 80, 24));
        assert!(!f3.contains("/model"), "非 / 输入不出现清单");
    }

    /// TC-A6-2：状态栏 skill 计数联动——计数变化 ⇒ 帧文案变化（render 纯逻辑断言）。
    #[test]
    fn tc_a6_2_status_bar_skill_count_linkage() {
        let mut c0 = ctx("", 80, 24);
        c0.skill_count = 0;
        let f0 = build_frame(&c0);
        assert!(f0.contains("skill: 0"), "0 技能也显式计数：{f0}");
        let mut c3 = ctx("", 80, 24);
        c3.skill_count = 3;
        let f3 = build_frame(&c3);
        assert!(f3.contains("skill: 3"), "计数入帧：{f3}");
        assert!(!f3.contains("skill: 0"), "旧计数不得残留：{f3}");
        assert_ne!(f0, f3, "计数变化必须联动到帧（防静态文案回潮）");
    }
}
/// RGB 通道（#112-P5c：OSC 配色响应/主题色通用载体）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}
