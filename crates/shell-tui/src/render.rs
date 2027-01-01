//! 渲染模型（纯逻辑，无终端 IO）：状态行 / 排队行 / 用量行 / 流式缓冲。
//!
//! 全部函数返回文本，供 `backend`（crossterm 薄壳）画到终端——单测在此层完成
//! （TC-AC6-1 的机测代理：7 态显示正确性）。CJK 宽度用 unicode-width（裁定 #4/#7）。

use unicode_width::UnicodeWidthChar as _;
use unicode_width::UnicodeWidthStr as _;

use crate::state::TuiState;

/// 7 态状态行文案（TC-AC6-1 机测代理：每态显示正确）。
///
/// **Epic #169 T6-1**：文案取自 [`crate::strs`]（三语；生效语言由 cli 在
/// `tui_theme::init` / `/settings set lang` 同步到 [`crate::strs::set_lang`]）。
pub fn status_line(state: TuiState) -> String {
    use crate::strs::{
        STATE_APPROVAL, STATE_DONE, STATE_FAILED, STATE_IDLE, STATE_PRODUCING, STATE_THINKING,
        STATE_TOOL,
    };
    let (marker, label) = match state {
        TuiState::Idle => ("●", STATE_IDLE),
        TuiState::Thinking => ("◐", STATE_THINKING),
        TuiState::Tool => ("⚙", STATE_TOOL),
        TuiState::Approval => ("⏸", STATE_APPROVAL),
        TuiState::Producing => ("✎", STATE_PRODUCING),
        TuiState::Done => ("✔", STATE_DONE),
        TuiState::Failed => ("✖", STATE_FAILED),
    };
    format!("{marker} {}", label.current())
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
    crate::strs::QUEUED_LINE
        .current()
        .replace("{p}", &position.to_string())
}

/// 用量行（AC-12，裁定 #5）：`上下文 {used}/{limit}（{pct}%）` + 阈值提示。
///
/// ★ #173 口径：`used` = **上下文占用量**（最近一轮的 input+output），不是跨轮计费累计量。
///   旧实现拿计费累计量除以窗口 ⇒ 恒 >100%（业主实测 125.9%/1.0M）且 80%/95% 告警恒亮。
///   这里保留 `min(100)` 仅作呈现侧防御（真值 >100% 已属上游 bug，不应把界面撑坏）。
pub fn usage_line(used: u64, limit: u64) -> String {
    let pct = used
        .saturating_mul(100)
        .checked_div(limit)
        .unwrap_or(0)
        .min(100);
    let mut line = crate::strs::USAGE_LINE
        .current()
        .replace("{u}", &format_k(used))
        .replace("{l}", &format_k(limit))
        .replace("{pct}", &pct.to_string());
    if pct >= 95 {
        line.push_str(crate::strs::USAGE_OVER_LIMIT.current());
    } else if pct >= 80 {
        line.push_str(crate::strs::USAGE_NEAR_LIMIT.current());
    }
    line
}

/// 紧凑 token 计数（#136 TUI-2，**逐字照抄** pi `formatTokens`）：
/// `<1000` 原样 / `<10k` 一位小数 `k` / `<1M` 取整 `k` / `<10M` 一位小数 `M` / 否则取整 `M`。
#[must_use]
pub fn format_tokens(count: u64) -> String {
    if count < 1000 {
        count.to_string()
    } else if count < 10_000 {
        format!("{:.1}k", count as f64 / 1000.0)
    } else if count < 1_000_000 {
        format!("{}k", (count as f64 / 1000.0).round() as u64)
    } else if count < 10_000_000 {
        format!("{:.1}M", count as f64 / 1_000_000.0)
    } else {
        format!("{}M", (count as f64 / 1_000_000.0).round() as u64)
    }
}

/// cwd 的 `~` 缩写（#136 TUI-2，**照抄** pi `formatCwdForFooter`）：
/// home 之下 ⇒ `~` / `~/子路径`；否则原样。**词法**前缀判定（不做符号链接解析，与 pi 同）。
#[must_use]
pub fn format_cwd_for_footer(cwd: &str, home: Option<&str>) -> String {
    let Some(home) = home.filter(|h| !h.is_empty()) else {
        return cwd.to_string();
    };
    match std::path::Path::new(cwd).strip_prefix(std::path::Path::new(home)) {
        Ok(rel) if rel.as_os_str().is_empty() => "~".to_string(),
        Ok(rel) => format!("~/{}", rel.display()),
        Err(_) => cwd.to_string(),
    }
}

/// footer 第一行（pi `FooterComponent.render` 第 1 行）：`cwd (分支) • 会话名`（缺段即省）。
#[must_use]
pub fn footer_pwd_line(cwd: &str, branch: Option<&str>, session: Option<&str>) -> String {
    let mut s = cwd.to_string();
    if let Some(b) = branch.filter(|b| !b.is_empty()) {
        s.push_str(&format!(" ({b})"));
    }
    if let Some(n) = session.filter(|n| !n.is_empty()) {
        s.push_str(&format!(" • {n}"));
    }
    s
}

/// footer 第二行（pi 同款）：左 = 计数段 + 上下文用量，右 = `[裁断模型 (intent) → ]模型[ • 档位]`（#218 前缀段仅路由生效时出现），右对齐。
///
/// ★**本仓差异（不造数）**：pi 还有 `R缓存读 / W缓存写 / CH命中% / $成本` 与 `(auto)`——
/// 本仓**无这些数据源**（provider 只给 input/output/context），故**不显示**（登记于 ADR-023）。
/// ★`↑in ↓out` 仅在**有真值**（>0）时出现；无真值 ⇒ 整段省略（不显示 0，不造数）。
/// 上下文段着色与 pi 同阈值：`>90%` 红 / `>70%` 黄 / 其余不额外着色。
/// #218：`intent_model=Some(m)` ⇒ 右段前缀 `m (intent) → `；`None` ⇒ 与引入前逐字节相同。
#[must_use]
pub fn footer_stats_line(
    usage: Option<(u64, u64)>,
    tokens: (u64, u64),
    model: &str,
    intent_model: Option<&str>,
    thinking: Option<&str>,
    cost: Option<&str>,
    width: usize,
    c: &StatusColors,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    if tokens.0 > 0 {
        parts.push(format!("↑{}", format_tokens(tokens.0)));
    }
    if tokens.1 > 0 {
        parts.push(format!("↓{}", format_tokens(tokens.1)));
    }
    // #198 T4：成本段（pi 同款 `$…`）——由调用方（cli）计价并格式化后传入；
    // None ⇒ 整段省略（无价格源 / 无真值 ⇒ 不造数，与 `↑↓` 同口径）。
    if let Some(seg) = cost {
        parts.push(seg.to_string());
    }
    let (ctx_seg, ctx_sgr) = match usage {
        Some((used, limit)) if limit > 0 => {
            let pct = used as f64 * 100.0 / limit as f64;
            let sgr = if pct > 90.0 {
                c.err.clone()
            } else if pct > 70.0 {
                c.warn.clone()
            } else {
                None
            };
            (format!("{pct:.1}%/{}", format_tokens(limit)), sgr)
        }
        // 未上报（或窗口未知）⇒ pi 的 `?/<窗口>`；窗口未知时以 `—` 明示（不编数字）。
        _ => ("?/—".to_string(), None),
    };
    let mut left = parts.join(" ");
    if !left.is_empty() {
        left.push(' ');
    }
    left.push_str(&c.paint(&ctx_sgr, &ctx_seg));
    let left_w = visible_cols(&left);

    // pi：`model` + （模型支持推理时）` • <档位>`；`off` 显式写作 `thinking off`。
    // #218：路由生效时前置裁断段（D2：provider 写全；档位只属于执行模型）。
    let right = match (intent_model, thinking) {
        (None, Some("off")) => format!("{model} • thinking off"),
        (None, Some(l)) => format!("{model} • {l}"),
        (None, None) => model.to_string(),
        (Some(j), Some("off")) => format!("{j} (intent) → {model} • thinking off"),
        (Some(j), Some(l)) => format!("{j} (intent) → {model} • {l}"),
        (Some(j), None) => format!("{j} (intent) → {model}"),
    };

    if left_w > width {
        // 左侧独自超宽 ⇒ 截断左侧（pi 用 "..." 尾标）。
        let cut = truncate_cols(&left, width.saturating_sub(3));
        return format!("{}...", c.paint(&c.dim, &cut));
    }
    let painted_left = c.paint(&c.dim, &left);
    let min_pad = 2usize;
    let right_w = visible_cols(&right);
    if left_w + min_pad + right_w <= width {
        let pad = width - left_w - right_w;
        return format!(
            "{painted_left}{}{}",
            " ".repeat(pad),
            c.paint(&c.dim, &right)
        );
    }
    let avail = width.saturating_sub(left_w + min_pad);
    if avail == 0 {
        return painted_left;
    }
    let trunc = truncate_cols(&right, avail);
    let tw = visible_cols(&trunc);
    format!(
        "{painted_left}{}{}",
        " ".repeat(width.saturating_sub(left_w + tw)),
        c.paint(&c.dim, &trunc)
    )
}

/// 滚动指示边框（**逐字移植** pi `pi-tui/components/editor.js::createScrollBorder`）：
/// `↑ N more` 标签居中嵌横线；装不下则退成 `─── ↑ N more ───`；再装不下则切标签 + `...`。
fn create_scroll_border(dir: char, hidden: usize, width: usize, c: &StatusColors) -> String {
    let label = format!(" {dir} {hidden} more ");
    let label_w = visible_cols(&label);
    if label_w + 2 <= width {
        let left = (width - label_w) / 2;
        return c.paint(
            &c.border,
            &format!(
                "{}{label}{}",
                "─".repeat(left),
                "─".repeat(width - left - label_w)
            ),
        );
    }
    let indicator = format!("─── {dir} {hidden} more ");
    let ind_w = visible_cols(&indicator);
    if ind_w <= width {
        return c.paint(
            &c.border,
            &format!("{indicator}{}", "─".repeat(width - ind_w)),
        );
    }
    let ellipsis = &"..."[..width.min(3)];
    let keep = width.saturating_sub(visible_cols(ellipsis));
    c.paint(
        &c.border,
        &format!("{}{ellipsis}", truncate_cols(&indicator, keep)),
    )
}

/// 输入框**上边框**（**逐字移植** pi `CustomEditor.renderTopBorder`）：
/// 运行态把 `── {spinner} {状态} ────` 嵌进边框；空闲态回落纯横线（pi 无 working
/// 指示时回落 `super.renderTopBorder`）。`hidden > 0` 时按 pi 把 `↑ N more` 居中嵌线，
/// 并为「放不下」定义四级降级（顺序与 pi 一致：先降状态为只用 spinner，再退纯横线）。
///
/// `status` = `"{spinner} {文案}"`；`spinner` = 单帧字符（降级用）。
pub fn top_border_line(
    width: usize,
    status: Option<&str>,
    spinner: &str,
    hidden: usize,
    c: &StatusColors,
) -> String {
    if width == 0 {
        return String::new();
    }
    let plain = |w: usize| {
        if hidden > 0 {
            create_scroll_border('↑', hidden, w, c)
        } else {
            c.paint(&c.border, &"─".repeat(w))
        }
    };
    let (Some(st), width) = (status, width) else {
        return plain(width);
    };
    if width <= 5 {
        return plain(width);
    }
    let mut status = truncate_cols(st, width - 5);
    let mut status_w = visible_cols(&status);
    if status_w == 0 {
        return plain(width);
    }
    let label = (hidden > 0).then(|| format!(" ↑ {hidden} more "));
    let label_w = label.as_ref().map_or(0, |l| visible_cols(l));
    let overflow_start = (width.saturating_sub(label_w)) / 2;
    // pi：溢出标签放不下 ⇒ 状态**降级为只用 spinner**（然后按新宽度重新判定）。
    let fits = |status_w: usize| {
        label.is_some() && label_w + 2 <= width && overflow_start > 3 + status_w + 1
    };
    if label.is_some() && !fits(status_w) {
        status = truncate_cols(spinner, width);
        status_w = visible_cols(&status);
    }
    if fits(status_w) {
        let label = label.unwrap_or_default();
        let tail = overflow_start.saturating_sub(3 + status_w + 1);
        return format!(
            "{}{}{}",
            c.paint(&c.border, "── "),
            status,
            c.paint(
                &c.border,
                &format!(
                    " {}{label}{}",
                    "─".repeat(tail),
                    "─".repeat(width.saturating_sub(overflow_start + label_w))
                )
            )
        );
    }
    if width >= status_w + 5 {
        return format!(
            "{}{}{}",
            c.paint(&c.border, "── "),
            status,
            c.paint(&c.border, &format!(" {}", "─".repeat(width - status_w - 4)))
        );
    }
    // 最后一级：只剩 spinner（pi 在此再取一次 spinner 文本）。
    let status = truncate_cols(spinner, width);
    let status_w = visible_cols(&status);
    let prefix = 3.min(width.saturating_sub(status_w));
    format!(
        "{}{}{}",
        c.paint(&c.border, &"─".repeat(prefix)),
        status,
        c.paint(
            &c.border,
            &"─".repeat(width.saturating_sub(prefix + status_w))
        )
    )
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

/// 制表位宽度（终端缺省 tab stop）：`\t` 推进到下一个 8 的整数倍列。
pub const TAB_STOP: usize = 8;

/// 把 `\t` 展开成空格（制表位 [`TAB_STOP`]，`start_col` = 该行第一个字符所在显示列）。
///
/// 背景铺满类渲染（[`pad_bg_to_width`] / `tool_render::paint_bg_line`）靠
/// [`visible_cols`] 算尾部空格数——它把 `\t` 当 1 列，而终端把 `\t` 展开到制表位，
/// 于是背景在行尾**短一截**（业主反馈「有 tab 的地方背景缺一块」）。渲染前先展开
/// `\t`，列宽计算与终端所见即一致。
///
/// SGR / APC 序列零宽原样放行（不参与列推进）。
#[must_use]
pub fn expand_tabs(line: &str, start_col: usize) -> String {
    if !line.contains('\t') {
        return line.to_string();
    }
    let mut out = String::with_capacity(line.len() + TAB_STOP);
    let mut cols = start_col;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            // 转义序列整体放行（零宽，不改 cols）。
            out.push(ch);
            if chars.peek() == Some(&'[') {
                out.push(chars.next().unwrap());
                while let Some(c) = chars.next() {
                    out.push(c);
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            } else if chars.peek() == Some(&'_') {
                out.push(chars.next().unwrap());
                while let Some(c) = chars.next() {
                    out.push(c);
                    if c == '\u{7}' {
                        break;
                    }
                }
            }
            continue;
        }
        if ch == '\t' {
            let next = (cols / TAB_STOP + 1) * TAB_STOP;
            out.push_str(&" ".repeat(next - cols));
            cols = next;
            continue;
        }
        out.push(ch);
        cols += ch.width().unwrap_or(1).max(1);
    }
    out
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

/// #160 块体背景铺满宽（shell-tui 侧）：检测行首是否含 bg SGR（`48;` 前缀），
/// 有则把空格补到 `width` 显示列（bg 延伸到行尾）；无 bg 的行原样返回。
///
/// 与 cli `tui_style::pad_bg_to_width` 同语义——该函数逐行委托此处实现。
#[must_use]
pub fn pad_bg_to_width(text: &str, width: usize) -> String {
    if !text.contains("\u{1b}[") && !text.contains('\t') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        // `\t` 先展开（终端按制表位渲染，`visible_cols` 只当 1 列 ⇒ 不展开则尾部短一截）。
        out.push_str(&pad_bg_line(&expand_tabs(line, 0), width));
    }
    out
}

/// 单行 bg 铺满：行首 SGR 含 `48;`（truecolor/256 bg）⇒ 块体行，铺满；否则原样。
fn pad_bg_line(line: &str, width: usize) -> String {
    let Some(rest) = line.strip_prefix("\u{1b}[") else {
        return line.to_string();
    };
    let Some(mi) = rest.find('m') else {
        return line.to_string();
    };
    let params = &rest[..mi];
    if !params.contains("48;") {
        return line.to_string();
    }
    let cols = visible_cols(line);
    if cols >= width {
        return line.to_string();
    }
    let pad = " ".repeat(width - cols);
    if let Some(ri) = line.rfind("\u{1b}[0m") {
        let (before, tail) = line.split_at(ri);
        format!("{before}{pad}{tail}")
    } else {
        format!("{line}{pad}\u{1b}[0m")
    }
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

/// **#149 P3**：`/` 命令补全菜单的**呈现态**（一个入参收口，避免两个 bool 互相打架）。
///
/// 缺省 = 不隐藏、不高亮 ⇒ 菜单照旧随 `/` 前缀自动弹出（与 #97 行为一致）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CompletionView<'a> {
    /// 选中项（`None` = 无高亮；越界忽略）。
    pub sel: Option<usize>,
    /// 用户显式关掉（`Esc`）⇒ 本轮不弹；**输入一变由调用方重置**（`tui_session::sync_completion`）。
    pub hidden: bool,
    /// 选中行的 SGR（pi `selectedBg` 底色；空串 ⇒ 回落反显 `7`）。
    pub sel_sgr: &'a str,
    /// 候选**说明**的 SGR（pi 菜单里的 description 用 muted；空串 ⇒ 不带色）。
    ///
    /// **#149 P4-1**：候选从「只有名字」升级为「名字 + 说明」。
    pub desc_sgr: &'a str,
    /// **#149 P4a**：菜单的候选**由调用方给**（会话层有 IO：`@path` 要读目录）。
    ///
    /// ★ 为何不能像以前那样在此处调 `slash::complete(ctx.line)`：`build_frame` 必须
    /// 是**纯函数**，而 `@path` 候选依赖文件系统；更重要的是——会话层的 `candidates`
    /// 决定 `Tab` 接受哪个，若此处自己再算一遍，前后两者不同源（`Tab` 补的和看到的
    /// 不是同一个）。空 ⇒ 无菜单（缺省，与既有帧测试兼容）。
    pub candidates: &'a [crate::slash::Candidate],
}

/// **#149 P4-1**：补全菜单的一行 = 标记 + 名字 + 说明（pi 菜单同形）。
///
/// 选中行前加 `▸`，未选中行缩进对齐（`▸ ` 占 2 列）；说明为空 ⇒ 只画名字。
fn completion_row(c: &crate::slash::Candidate, selected: bool, desc_sgr: &str) -> String {
    let mut s = if selected {
        format!("  ▸ {}", c.label)
    } else {
        format!("    {}", c.label)
    };
    let Some(desc) = c.desc.as_deref() else {
        return s;
    };
    if desc.is_empty() {
        return s;
    }
    if desc_sgr.is_empty() {
        s.push_str("  ");
        s.push_str(desc);
    } else {
        s.push_str(&format!("  \u{1b}[{desc_sgr}m{desc}\u{1b}[0m"));
    }
    s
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
    /// 累计**真实** input/output token（#136 TUI-2：footer `↑in ↓out`；0=无真值 ⇒ 不显示）。
    pub usage_tokens: (u64, u64),
    /// 累计**真实**缓存分项 token（#198 T2：footer 成本段计价用；`(0,0)`=无真值 ⇒ 不计）。
    pub usage_cache_tokens: (u64, u64),
    /// 成本段（#198 T4：cli 侧计价格式化后的 `$…` 串；None=无价格源/无真值 ⇒ 不显示）。
    pub usage_cost: Option<&'a str>,
    /// home 目录（footer 的 `~` 缩写；None ⇒ 不缩写）。
    pub home: Option<&'a str>,
    /// git 分支（None = 非仓库/未知 ⇒ 不显示）。
    pub git_branch: Option<&'a str>,
    /// 会话名（None = 未命名 ⇒ 不显示）。
    pub session_name: Option<&'a str>,
    /// 思考档位（`off`/`high`/…；None = 模型不支持推理 ⇒ 不显示 `• …` 段）。
    pub thinking: Option<&'a str>,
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
    /// **#218**：intent 路由的**裁断模型**（`config.decision.model`，如 `jingyuan/jev-latest`）。
    ///
    /// `Some` ⇒ 路由已装配生效，统计行右段写作 `{{裁断}} (intent) → {{执行}}`；
    /// `None` ⇒ 路由未启用 / 装配失败 ⇒ 右段与引入本字段前**逐字节相同**
    ///（配置态显示，D1；不造数，ADR-023）。由 cli 侧的 `intent_active` 标志驱动，
    /// 收到 `IntentRoutedDisabled` 即转 `None`。
    pub intent_model: Option<&'a str>,
    /// 转轮帧号（#112-P4d：调用方每帧 +1；运行态驱动动态指示）。
    pub spinner_tick: usize,
    /// 输入行光标**字节位**（#112-P6b：`line[..pos]` 前缀显示列 = 硬件光标列；
    /// None = 行尾——向后兼容）。
    pub cursor_pos: Option<usize>,
    /// **#149 P3**：`/` 命令补全菜单的呈现态（选中项 + 是否被 Esc 关掉）。
    pub completion: CompletionView<'a>,
    /// 状态区着色（#112-P6d：cli 侧由 tui_theme role_sgr 填入 SGR 参数串；
    /// None 段 = 降级裸文本）。字段序对应：状态行/标签/次要值/警示。
    pub colors: StatusColors,
    /// **ADR-033 D1**：subagent / 后台任务的**树形状态区**（None = 无任务 ⇒ 不占行）。
    ///
    /// TUI-layout M2：旧 `bg_task_line` 摘要行**删除**——「有多少在跑」的一眼结论
    /// 并入本树（折叠单行摘要见 M4），消除两源并存重复。
    pub status_area: Option<&'a crate::status_area::StatusArea>,
    /// **#167 S2**：运行期阶段提示行（None = 无提示，不占行）。
    ///
    /// **只渲活动区**——不得经 `sb.push` 进会话流：`sb` 是追加式缓冲，一旦入流
    /// 就随块落盘成为 transcript 的永久一部分（Issue #167 E5）。
    pub activity_hint: Option<&'a str>,
    /// current events 行（最多 3 行彩色瞬时事件文本，如 `ⓘ Copied N chars`）。
    ///
    /// 渲染位置：**输入框下方**（下边框 → events → token 统计行 → footer）。
    /// 业主 2026-11 澄清后，状态区树已单独移到输入框上方；下方区只剩本段、
    /// 统计行与 footer 三段（三段顺序由 `m2_below_input_order_stats_footer` 钉板）。
    /// 与 `activity_hint` 同纪律：**只渲活动区，不入 `sb`**（不进 transcript）。
    /// 每项 = (SGR 参数串, 文本)；SGR 为空 ⇒ 裸文本。空切片 ⇒ 不占行。
    pub events: &'a [(String, String)],
    /// **审批面板**（`None` = 无待批请求 ⇒ 不占行）。
    ///
    /// 业主 2026-12 需求：「当执行命令需要用户审批的时候，回显不明显……需要在输入框
    /// 上方显示审批的几个选项，横排」。改造前的唯一呈现是 `sb.push` 进 transcript 的
    /// 两行文本——它随内容增长被顶走，且与普通输出无视觉区隔，用户会漏看。
    ///
    /// 本面板**只渲活动区**（每帧重画、钉在输入框上方、**不入 `sb`**），与
    /// `activity_hint` / `status_area` 同纪律。位置：状态区树之后、补全菜单之前
    ///（紧邻输入框 ⇒ 眼睛不用跑）。
    pub approval: Option<&'a ApprovalPanel<'a>>,
    /// 警告区域（输入框**下方**，events 之前）：最多 [`WARNING_MAX`] 条，
    /// 每条只显示一行 summary；选中条展开时多出 detail 行。
    ///
    /// 与 `events` 同纪律：**只渲活动区，不入 `sb`**（不进 transcript）。
    /// `selected` = 当前上下键选中的条目下标（None = 无选中）。
    pub warnings: &'a [WarningEntry<'a>],
    pub warning_selected: Option<usize>,
    pub width: usize,
    pub height: usize,
}

/// warning 区域的单条：`summary` 一行常驻，`detail` 展开时逐行显示。
#[derive(Debug, Clone, Copy)]
pub struct WarningEntry<'a> {
    pub summary: &'a str,
    pub detail: &'a str,
    pub selected: bool,
    pub expanded: bool,
}

/// warning 区域条数上限（与状态树 `MAX_LINES=5` 同口径）。
pub const WARNING_MAX: usize = 5;

/// warning 区域实际占行数：每条 1 行 summary；选中且展开时 + detail 折行数。
pub fn warning_lines(warnings: &[WarningEntry<'_>], width: usize) -> usize {
    let row_w = width.saturating_sub(1);
    warnings
        .iter()
        .map(|w| {
            let mut n = 1;
            if w.selected && w.expanded && !w.detail.trim().is_empty() {
                n += crate::markdown::wrap_ansi(w.detail, row_w).len().max(1);
            }
            n
        })
        .sum()
}

/// 审批面板的呈现态（输入框上方的常驻选择块）。
///
/// 由 cli 侧从 `ApprovalRequest`（core）派生——本 crate 不依赖 core，故在此定义
/// 同构的呈现结构（判例同 [`crate::approval::PromptAnswer3`]）。
#[derive(Debug, Clone, Copy)]
pub struct ApprovalPanel<'a> {
    /// 已截断的题面命令文本（渲染层不再截断，由调用方给短形态）。
    pub command: &'a str,
    /// 附加提示（`ApprovalRequest::note`；None = 不画该行）。
    pub note: Option<&'a str>,
    /// 标题行（**按操作类型出词**——本通道也收 fs 写/网络外发，不能固定写 bash）。
    ///
    /// 由 cli 按 `ApprovalKind` 选用 [`crate::strs`] 里的四条标题之一。
    pub title: &'static str,
    /// 面板三色（缺省降级裸文本）。
    pub colors: ApprovalColors<'a>,
}

/// 审批面板用色：标题警示 / 命令 dim / 按钮高亮边框。
#[derive(Debug, Clone, Copy, Default)]
pub struct ApprovalColors<'a> {
    /// 标题（警示色，`Str::warn` 同源 token）。
    pub warn: Option<&'a str>,
    /// 命令文本（muted）。
    pub dim: Option<&'a str>,
    /// 按钮外框（`Str::border` 同源）。
    pub border: Option<&'a str>,
    /// 第一个按钮的高亮（告诉用户「按 y 是最常见的选择」）。
    pub accent: Option<&'a str>,
}

/// 审批面板的实际占行数（无 note = 3 行基；按钮行按宽度可能折行）。
///
/// 供 [`crate::layout::FrameBudget`] 的 reserved 预算用（唯一真源在此——渲染段与
/// 预算段必须同源，否则面板会盖掉正文或留下空行）。
#[must_use]
pub fn approval_panel_lines(panel: Option<&ApprovalPanel<'_>>, width: usize) -> usize {
    match panel {
        None => 0,
        Some(p) => {
            let btn_rows = crate::approval::approval_buttons_rows(width.saturating_sub(1)).len();
            let note = if p.note.is_some() { 1 } else { 0 };
            // 标题 + 命令 + (note) + 按钮行
            2 + note + btn_rows
        }
    }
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
    /// footer 次要文本（#136 TUI-2：pi `dim`）——两种 dim 之一，pi 的 footer 整行 dim。
    pub dim: Option<String>,
    /// footer 上下文超限（#136 TUI-2：pi `error`，>90% 用）。
    pub err: Option<String>,
    /// 输入框上下边框（#136 TUI-3：pi 的 `borderColor`——缺省 `borderMuted`，
    /// 思考档位生效时改 `thinking<Level>`，见 `theme.getThinkingBorderColor`）。
    pub border: Option<String>,
    /// Timeline 竖线/分隔线颜色（业主需求 #167：与块内容不同色）。
    /// 取 pi `borderMuted`；空串/None = 降级纯文本。
    pub timeline: Option<String>,
    /// **彩色任务态（业主需求）**：运行中 = 蓝（pi `userMessage` 蓝系）。
    /// 空/None = 降级纯文本。
    pub info: Option<String>,
    /// **彩色任务态（业主需求）**：成功 = 绿（pi `success`/`toolSuccessBg`）。
    ///
    /// 与 [`Self::state`] 的分工：`state` 是**主 Run 状态行**用色，`ok` 是
    /// **状态区任务节点**用色——两者语义不同（主 Run Done ≠ 某任务 Succeeded）。
    pub ok: Option<String>,
    /// **彩色任务态（业主需求）**：临近超时 = 橙（任务已用时长 ≥ 预算的
    /// [`crate::status_area::URGENT_PCT`]%）。theme 无橙 token ⇒ 由 cli 侧
    /// 现算（`tui_theme::urgency_sgr`，walk 降级链），空/None = 降级纯文本。
    pub hot: Option<String>,
}

impl StatusColors {
    /// 包一段（有色：`ESC[{sgr}m{text}ESC[0m`；无色：原样）。
    pub(crate) fn paint(&self, c: &Option<String>, text: &str) -> String {
        match c {
            Some(sgr) if !sgr.is_empty() => format!("\u{1b}[{sgr}m{text}\u{1b}[0m"),
            _ => text.to_string(),
        }
    }
}

/// #149 P4a：从 ctx + 帧算硬件光标位——输入行（`> ` 起首）里光标字节位所在列。
///
/// 返回 `(col, line_index)`；`line_index` = 输入行在帧中的 0 基行号，调用方加
/// 屏起始行得屏行。无输入行 ⇒ `None`。`ctx.cursor_pos` = 输入文本内字节偏移
/// （None ⇒ 行尾）；输入行 = `> <line>`（无可见标记，硬件光标直接定位）。
/// #112-P7：输入行可能软折行——逻辑行偏移 + 行内列转换为物理帧行/列。
#[must_use]
pub fn frame_input_cursor(ctx: &FrameCtx, frame: &str) -> Option<(u16, u16)> {
    let cpos = ctx.cursor_pos.unwrap_or(ctx.line.len()).min(ctx.line.len());
    // #156：多行输入——cpos 是字节偏移，按 \n 找光标所在输入行 + 该行内列。
    let before = &ctx.line[..cpos];
    let lines_before: Vec<&str> = before.split('\n').collect();
    let logical_row = lines_before.len() - 1;
    let col_text = lines_before[logical_row];
    // #112-P7：输入行可能软折行——将逻辑行偏移 + 行内列转换为物理帧行/列。
    let width = ctx.width.max(40);
    let input_avail = width.saturating_sub(3); // 与 build_frame 一致
    let all_logical: Vec<&str> = ctx.line.split('\n').collect();
    // 前序逻辑行的物理行数累加（折行后 1 逻辑行 → 多物理行）。
    let mut physical_offset = 0usize;
    for (i, l) in all_logical.iter().enumerate() {
        if i >= logical_row {
            break;
        }
        physical_offset += crate::markdown::wrap_ansi(l, input_avail).len().max(1);
    }
    // 当前逻辑行折行后，光标落在第几个物理行、该行内列偏移。
    let cursor_col_logical = visible_cols(col_text);
    let wrapped_current = crate::markdown::wrap_ansi(all_logical[logical_row], input_avail);
    let (cursor_wrap_row, cursor_col_segment) = if wrapped_current.len() <= 1 {
        (0, cursor_col_logical)
    } else {
        let mut acc = 0usize;
        let mut found = (wrapped_current.len() - 1, cursor_col_logical);
        for (wi, w) in wrapped_current.iter().enumerate() {
            let w_cols = visible_cols(w);
            if cursor_col_logical < acc + w_cols {
                found = (wi, cursor_col_logical - acc);
                break;
            }
            if cursor_col_logical == acc + w_cols {
                if wi + 1 < wrapped_current.len() {
                    found = (wi + 1, 0);
                } else {
                    found = (wi, w_cols);
                }
                break;
            }
            acc += w_cols;
        }
        found
    };
    let frame_lines: Vec<&str> = frame.split("\r\n").collect();
    for (i, l) in frame_lines.iter().enumerate() {
        if l.starts_with("> ") {
            let target = i + physical_offset + cursor_wrap_row;
            if target < frame_lines.len() {
                let col = (2 + cursor_col_segment).min(1000) as u16;
                return Some((col, target as u16));
            }
        }
    }
    None
}

/// 组帧（#97，#112-P6a **inline 重锚**）：输出「活动区」——未提交流式块尾行 + 状态区
/// （横线/输入/横线/状态/目录渠道/用量）。完整历史行由会话层经 `commit` 落终端原生
/// scrollback（天然可滚轮回看/终端搜索）；屏上只画底部活动区，每行按显示列截断+补齐
/// （清残影，CJK 不劈字）；行分隔显式 \r\n（raw mode 无 ONLCR，#94 走查实证）。
/// #112-P4c：流式行**水平尾随**保留——进行中单行尾随切片，新内容可见。
pub fn build_frame(ctx: &FrameCtx) -> String {
    let width = ctx.width.max(40);
    let height = ctx.height.max(12);
    // #156：输入行可能含 \n（Ctrl+J 换行）⇒ 多行 ⇒ reserved 随输入行数动态调整。
    // 基础 = FRAME_BASE_LINES（上边框 + 下边框 + token 统计行 + footer 1 行）+ 输入行数
    //（单行=1 ⇒ 与旧 reserved=5 逐字节一致）。
    // #112-P7：超宽输入行软折行 ⇒ input_rows 按折行后物理行数计（非逻辑行数）。
    let input_avail = width.saturating_sub(3); // 2 列前缀 + 1 列右留白
    let input_rows: usize = ctx
        .line
        .split('\n')
        .map(|l| crate::markdown::wrap_ansi(l, input_avail).len().max(1))
        .sum();
    let input_rows = input_rows.max(1);
    // TUI-layout M1：reserved 基数收口到 layout::FRAME_BASE_LINES（数值 4，逐字节等价）。
    let reserved = crate::layout::FRAME_BASE_LINES + input_rows;
    let sep: String = "─".repeat(width.saturating_sub(1));
    // #97 补全清单 / **#149 P3/P4a**：候选**由调用方给**（`CompletionView::candidates`）
    //——`/` 命令与参数在 cli 侧算，`@path` 文件候选要读目录（会话层有 IO），此处
    // 只负责画（保持 `build_frame` 纯函数）；两者同源 ⇒ Tab 补的与看到的一致。
    let completions: Vec<String> = if ctx.completion.hidden {
        Vec::new() // 用户按 Esc 关掉 ⇒ 不弹（输入被改动时由调用方重置）
    } else {
        // **业主需求（2026-11-06）**：候选全量给出（cli 层不截断），渲染层**滑窗**只画
        // `COMPLETION_VISIBLE` 行——以 `sel` 为锚的**无状态**滑窗：选中项恒在窗内，
        // ↑/↓ 移到窗缘时视口随动（pi 同款行为：菜单 5 行 + 随选中滚动）。
        // 无状态 ⇒ `build_frame` 保持纯函数，跨帧不携带滚动位置（sel 即位置真源）。
        let cands = ctx.completion.candidates;
        let vis = crate::slash::COMPLETION_VISIBLE.max(1);
        let total = cands.len();
        let sel = ctx.completion.sel.unwrap_or(0).min(total.saturating_sub(1));
        let start = if sel >= vis { sel + 1 - vis } else { 0 };
        cands
            .iter()
            .enumerate()
            .skip(start)
            .take(vis)
            .map(|(i, c)| completion_row(c, ctx.completion.sel == Some(i), ctx.completion.desc_sgr))
            .collect()
    };
    // #112-P5b spacer 行无条件插入（业主实测：运行结束后 ctx.text 为空但输入框
    // 横线仍需与上方 scrollback 内容留一空行间隔）。始终占 1 行预留。
    let spacer = 1;
    // ADR-033 D1：状态区树（subagent / 后台任务 / shell 命令任务）——**替代**旧的
    // 单行摘要（TUI-layout M2 删 `bg_task_line`，信息全在树里）。
    // 行数由树自己封顶（`status_area::MAX_LINES`），故 reserved 必须按它实际画出的
    // 行数算，否则正文可见区会与状态区重叠（钉屏底的块互相挤）。
    // **业主 2026-11 澄清**：绘制位置在**输入框上方**（推翻 TUI-layout M2 的
    // 「下方区」裁定）——「固定在输入框上面这个位置；不管是执行命令、还是后台
    // 进程，纳管后都显示在上面。subagent 也是」。绘制点见下方「状态区树（进程
    // 管理）」段，紧接 spacer 行之后。
    // **TUI-layout M4**：小屏规则——高度 < 10 行时只留「统计行 + 输入框」（+
    // footer，共 base 4 行）；状态树/events/hint 全部让位（正文与输入是底线功能）。
    let small_screen = height < crate::layout::LayoutSpec::SMALL_SCREEN_MIN;
    let mut tree_lines: Vec<String> = match ctx.status_area {
        Some(area) if !area.is_empty() && !small_screen => {
            area.render(width.saturating_sub(1), &ctx.colors)
        }
        _ => Vec::new(),
    };
    let mut tree_reserved = tree_lines.len();
    // **#167 S2**：阶段提示行（有提示时占 1 行；仍留在输入框上方，与树分居两侧）。
    let hint_line = if small_screen {
        None
    } else {
        ctx.activity_hint
    };
    let hint_reserved = if hint_line.is_some() { 1 } else { 0 };
    // **审批面板（业主 2026-12）**：输入框上方的常驻选择块。
    //
    // 改造前审批提示只有 `sb.push` 进 transcript 的两行文本——它会随内容增长被顶走、
    // 且与普通输出无区隔。本面板钉在输入框上方、每帧重画、**不入 `sb`**。
    // 预算走 `bg` 槽位（TUI-layout M2 起恒 0 的保留槽——语义同为「输入框上方的
    // 常驻块」，复用可维持七项预算面稳定、不动既有钉死测试）。
    // 小屏（< SMALL_SCREEN_MIN）时让位：正文与输入是底线功能（M4 口径），且审批
    // 态下键位不看面板也能作答。
    let approval_panel = if small_screen { None } else { ctx.approval };
    let approval_reserved = approval_panel_lines(approval_panel, width);
    // current events 行（最多 3 行；在输入框下方，紧随下边框之后）。
    let mut events_lines: &[(String, String)] = if small_screen { &[] } else { ctx.events };
    let mut events_reserved = events_lines.len();
    // warning 区域（输入框下方，events 之前；小屏让位）。
    let warning_entries: &[WarningEntry<'_>] = if small_screen { &[] } else { ctx.warnings };
    let warning_reserved = warning_lines(warning_entries, width);
    // **TUI-layout M4**：正文保底折叠——若 reserved 挤掉正文到 < BODY_MIN_LINES，
    // 状态区折叠为单行摘要（events/hint 保留——它们各只 1 行且是瞬时信息）。
    // 折叠后仍不足 ⇒ 再砍 events（保留 hint），再不足 ⇒ 只留输入框区。
    {
        let body_min = crate::layout::LayoutSpec::BODY_MIN_LINES;
        let probe = crate::layout::FrameBudget {
            base: reserved,
            completions: completions.len(),
            spacer,
            bg: approval_reserved,
            tree: tree_reserved,
            hint: hint_reserved,
            events: events_reserved,
            warnings: warning_reserved,
        };
        let mut body = height.saturating_sub(probe.reserved_total());
        if body < body_min && tree_reserved > 1 {
            // 折叠状态区：树形（>1 行）→ 单行摘要。
            tree_lines = vec![collapsed_summary_line(ctx, width)];
            tree_reserved = tree_lines.len();
            body = height.saturating_sub(
                reserved
                    + completions.len()
                    + spacer
                    + approval_reserved
                    + tree_reserved
                    + hint_reserved
                    + events_reserved
                    + warning_reserved,
            );
        }
        if body < body_min && events_reserved > 0 {
            events_lines = &[];
            events_reserved = 0;
            body = height.saturating_sub(
                reserved
                    + completions.len()
                    + spacer
                    + approval_reserved
                    + tree_reserved
                    + hint_reserved
                    + warning_reserved,
            );
        }
        let _ = body; // 最终 body_lines 由下方 budget 统一算
    }
    // TUI-layout M1/M2：reserved 求和收口到 `layout::FrameBudget`（唯一入口）。
    let budget = crate::layout::FrameBudget {
        base: reserved,
        completions: completions.len(),
        spacer,
        bg: approval_reserved,
        tree: tree_reserved,
        hint: hint_reserved,
        events: events_reserved,
        warnings: warning_reserved,
    };
    let reserved_total = budget.reserved_total();
    let body_lines = height.saturating_sub(reserved_total).max(1);
    // 未提交流式块（ctx.text = pending，会话层按行水位切分后的尾部）：取尾 body_lines 行。
    // 行数可变（draw 从 height-n 起画 ⇒ 状态区恒钉屏底）；无 pending ⇒ 活动区=状态区。
    let mut lines: Vec<String> = Vec::new();
    let mut hidden = 0usize;
    if !ctx.text.is_empty() {
        let mut all: Vec<&str> = ctx.text.split('\n').collect();
        if all.last() == Some(&"") {
            all.pop(); // 尾 \n 的空尾巴不占活动区行（内容已完整，等下一块）
        }
        let avail = width.saturating_sub(1);
        // 工具块行铺底到 width-1（paint_bg_line）⇒ 折行宽度必须同为 width-1——
        // 若取 width-2，每行尾 pad 恰好多 1 列，折出第二行=1 空格 ⇒ 视觉幽灵空行
        //（落盘路径按 width 折无此问题 ⇒ 「回显后正常」。2026-10-28 业主实测）。
        // #166：先预估每逻辑行的折行后行数，只对尾部可见行做实际 wrap_ansi。
        // 旧路径对全部 pending 行做 wrap_ansi（逐字符 SGR 解析 + 软折行），即使
        // 最终只显示尾部 body_lines 行——pending 行数随会话增长时，build_frame
        // 从 O(尾部) 退化为 O(全部 pending)，每次按键都全量处理。
        // 预估用 visible_cols（只计列不分配字符串），折行行数 = max(1, ceil(cols/avail))。
        let estimate_wrapped_rows = |line: &str| -> usize {
            let body = match line.strip_prefix(TOOL_MARK) {
                Some(rest) => rest,
                None => line,
            };
            let cols = visible_cols(body);
            (cols.div_ceil(avail.max(1))).max(1)
        };
        // 从尾往前预估，直到覆盖 body_lines 行（多取 1 行做安全边际）。
        let mut estimated_tail_start = all.len();
        let mut estimated_rows = 0usize;
        while estimated_tail_start > 0 && estimated_rows < body_lines + 1 {
            estimated_tail_start -= 1;
            estimated_rows += estimate_wrapped_rows(all[estimated_tail_start]);
        }
        // 对尾部行做实际折行；对其余行（头部）只预估行数用于 hidden 计数。
        let mut wrapped: Vec<String> = Vec::new();
        let mut head_estimated_rows = 0usize;
        for (i, l) in all.iter().enumerate() {
            if i < estimated_tail_start {
                // #166：头部行只预估行数，不做实际 wrap_ansi（省逐字符 SGR 解析）。
                head_estimated_rows += estimate_wrapped_rows(l);
                continue;
            }
            // #112-P6f：**按显示宽度软折行**再取尾部 body_lines 行——进行中的长
            // 流式行不再被水平裁剪成「永远一行」（业主实测：流式只在一行里堆字、
            // 不换行）；折行后活动区随内容长高，最新内容恒在最后一行可见。
            // 折行是 SGR-aware（wrap_ansi：CJK 不劈字、色码整体跟随、APC 零宽）。
            let body = match l.strip_prefix(TOOL_MARK) {
                Some(rest) => rest,
                None => *l,
            };
            let mut ws = crate::markdown::wrap_ansi(body, avail);
            if ws.is_empty() {
                ws.push(String::new());
            }
            // 去竖线重构：活动区不再加 timeline 前缀。
            // 块间分隔靠空行 + badge 标题行。
            for w in ws.iter_mut() {
                // SEP_MARK 行 → 空行（块间留白）。
                if w.starts_with(SEP_MARK) {
                    w.clear();
                    continue;
                }
                // 工具块行：去 TOOL_MARK 标记后原样输出。
                if let Some(rest) = w.strip_prefix(TOOL_MARK) {
                    let owned = rest.to_string();
                    *w = owned;
                }
            }
            wrapped.extend(ws);
        }
        // #136 TUI-3：被活动区裁掉的行数 ⇒ 上边框内嵌 `↑ N more`（pi `createScrollBorder`
        // 的视觉语言；pi 用于输入框滚动，本仓输入为单行 ⇒ 用于活动区裁剪——见 ADR-023 D-9）。
        // #166：hidden = 头部预估行数 + 尾部实际行数 - body_lines。
        let total_estimated = head_estimated_rows + wrapped.len();
        hidden = total_estimated.saturating_sub(body_lines);
        let start = wrapped.len().saturating_sub(body_lines);
        for l in &wrapped[start..] {
            // 活动区行只用 pad_to_width（补空格对齐，不扩展 bg）。
            // 工具块行自带满宽 bg（paint_bg_line）⇒ 不需要 pad_bg_to_width；
            // 正文行不应有 bg（业主反馈「文字带背景，乱七八糟」）。
            // pad_bg_to_width 只在 commit 路径（落盘）调用。
            lines.push(pad_to_width(l, width.saturating_sub(1)));
        }
    }
    if let Some(position) = ctx.queued {
        lines.push(pad_to_width(
            &queued_line(position),
            width.saturating_sub(1),
        ));
    }
    // **#167 S2**：阶段提示行——渲在后台任务行之前（内容区紧邻处），
    // 只活在活动区（每帧重画），**不入 `sb`** ⇒ 不进 transcript。
    if let Some(hint) = hint_line {
        let painted = match &ctx.colors.dim {
            Some(sgr) if !sgr.is_empty() => {
                format!("\u{1b}[{sgr}m{hint}\u{1b}[0m")
            }
            _ => hint.to_string(),
        };
        lines.push(pad_to_width(&painted, width.saturating_sub(1)));
    }
    // #112-P5b spacer 行（无条件）：始终在内容区与输入框之间留一空行。
    lines.push(pad_to_width("", width.saturating_sub(1)));
    // ── 状态区树（进程管理）：**固定在输入框上方**（业主 2026-11 澄清）──
    // 业主口径：「我看进程管理还是在输入框的下面，我希望移到输入框的上面，
    // 固定在输入框上面这个位置。不管是执行命令、还是后台进程，纳管后都显示在上面。
    // subagent 也是。」——推翻 TUI-layout M2 的「下方区」裁定（下方只留 events /
    // 统计行 / footer 三段）。树行数已由 reserved 精确计入，位置移动不改预算口径。
    // 顺序：正文 → 阶段提示 → spacer → **状态区树** → 补全菜单 → 上边框 → 输入 →
    // 下边框 → events → token 统计行 → footer。树紧邻输入框（补全菜单打开时
    // 位于树与上边框之间；未打开时树的下沿就是上边框）。
    for row in &tree_lines {
        lines.push(pad_to_width(row, width.saturating_sub(1)));
    }
    // ── 审批面板：**钉在输入框上方**（业主 2026-12：「在输入框上方，显示审批的
    // 几个选项，横排……一定要明确显示出来让用户选」）──
    //
    // 顺序：正文 → 阶段提示 → spacer → 状态区树 → **审批面板** → 补全菜单 →
    // 上边框 → 输入 → 下边框 → events → 统计行 → footer。
    //
    // 为什么放在补全菜单**之前**：菜单是「用户正在打字的辅助」，审批是「用户必须
    // 先处理的阻塞」——阻塞项要紧贴输入框、在辅助之下更靠近眼睛。
    if let Some(p) = approval_panel {
        let row_w = width.saturating_sub(1);
        let paint = |sgr: Option<&str>, text: &str| -> String {
            match sgr {
                Some(s) if !s.is_empty() => format!("\u{1b}[{s}m{text}\u{1b}[0m"),
                _ => text.to_string(),
            }
        };
        let ac = p.colors;
        // 1) 标题行（警示色；按操作类型出词，由调用方选）
        lines.push(pad_to_width(&paint(ac.warn, p.title), row_w));
        // 2) 命令行（dim；已由调用方预截断，这里再兜一层防溢出）
        let cmd_line = crate::strs::APPROVAL_PANEL_COMMAND
            .current()
            .replace("{c}", &crate::approval::truncate_to_cols(p.command, row_w));
        lines.push(pad_to_width(&paint(ac.dim, &cmd_line), row_w));
        // 3) 附加提示行（Lane C 替换体等；无则整行省略）
        if let Some(note) = p.note.map(str::trim).filter(|n| !n.is_empty()) {
            let note_line = crate::strs::APPROVAL_PANEL_NOTE
                .current()
                .replace("{n}", &crate::approval::truncate_to_cols(note, row_w));
            lines.push(pad_to_width(&paint(ac.warn, &note_line), row_w));
        }
        // 4) 横排三按钮（窄屏按按钮边界折行，不劈按钮）
        let btn_rows = crate::approval::approval_buttons_rows(row_w);
        for (i, b) in btn_rows.iter().enumerate() {
            // 第一行按钮用 accent（最常见的 y 最显眼）；其余用 border 降级。
            let sgr = if i == 0 { ac.accent } else { ac.border };
            lines.push(pad_to_width(&paint(sgr, b), row_w));
        }
    }
    // #112-P4d/#112-P6d/#136 TUI-3：状态段（转轮 + 7 态标签 + 当前工具 + nodes + skill）
    // 从独立行搬进**输入框上边框**（pi `embedWorkingStatus`）。pi 只在「运行中」挂
    // working 指示（空闲回落纯横线）⇒ 本仓同步：非运行态不嵌状态段。
    let c = &ctx.colors;
    let busy = !matches!(
        ctx.state,
        TuiState::Idle | TuiState::Done | TuiState::Failed
    );
    let spinner = if busy {
        spinner_frame(ctx.spinner_tick)
    } else {
        ""
    };
    let status_in_border = if busy {
        let state_color = match ctx.state {
            TuiState::Failed => c.state.clone(),
            TuiState::Done => c.state.clone(),
            _ => c.label.clone(),
        };
        let mut parts = vec![c.paint(&state_color, &status_line(ctx.state))];
        if let Some(t) = ctx.current_tool {
            parts.push(c.paint(&c.state, &format!("⚙ {t}")));
        }
        parts.push(c.paint(&c.value, &format!("skill: {}", ctx.skill_count)));
        if let Some((done, total)) = ctx.nodes_progress {
            parts.push(c.paint(&c.value, &format!("nodes {done}/{total}")));
        }
        Some(format!("{spinner} {}", parts.join(" · ")))
    } else {
        None
    };
    // **#149 P3（业主实测）**：补全菜单画在**输入框之外**（上边框之上）——业主口径：
    // 「命令列表要在输入框外，不受输入框高度限制」。顺序 = 正文 → 菜单 → 上边框 → 输入行。
    for (i, c) in completions.iter().enumerate() {
        let row = pad_to_width(c, width.saturating_sub(1));
        if ctx.completion.sel == Some(i) {
            // 选中项铺满整行；底色取 pi `selectedBg`（调用方给），无则回落反显。
            let sgr = if ctx.completion.sel_sgr.is_empty() {
                "7"
            } else {
                ctx.completion.sel_sgr
            };
            lines.push(format!("\u{1b}[{sgr}m{row}\u{1b}[0m"));
        } else {
            lines.push(row);
        }
    }
    // 顶边框与下边框 sep / 其余活动区行同口径：右留 1 列（满宽行在 raw mode
    // 最后一列有自动换行风险，#94 同源）；否则顶线比底线长一列。
    lines.push(top_border_line(
        width.saturating_sub(1),
        status_in_border.as_deref(),
        spinner,
        hidden,
        c,
    ));
    // #112-P6b：输入行 = `> ` + 文本（无可见标记）——硬件光标经 `frame_input_cursor`
    // 从 `ctx.cursor_pos` + 帧反查输入行列，直接 `MoveTo` 定位（业主 2026-10-08 曾用
    // 可见 `^` 保底，现硬件光标已可靠定位 ⇒ 移除 `^`，光标本身即插入位指示）。
    // #156：多行输入——首行 `> `，续行 `  `（对齐前缀，ASCII 2 列，光标定位一致）。
    // #112-P7：超宽输入行软折行（wrap_ansi：CJK 不劈字），不再截断丢字。
    let input_parts: Vec<&str> = ctx.line.split('\n').collect();
    for (i, l) in input_parts.iter().enumerate() {
        let first_prefix = if i == 0 { "> " } else { "  " };
        let wrapped = crate::markdown::wrap_ansi(l, input_avail);
        for (wi, w) in wrapped.iter().enumerate() {
            let prefix = if wi == 0 { first_prefix } else { "  " };
            lines.push(pad_to_width(
                &format!("{}{}", prefix, w),
                width.saturating_sub(1),
            ));
        }
    }
    // #136 TUI-3：下边框 = pi 编辑器下边框（纯横线；`↑ N more` 属上边框语义）。
    lines.push(c.paint(&c.border, &sep));
    // ── 输入框**下方**区：warning 区域 → current events → token 统计行 → footer ──
    // warning 区域：只显示 summary 一行；选中且展开时追加 detail 折行（cli 侧持有状态）。
    for (idx, w) in warning_entries.iter().enumerate() {
        let mark = if Some(idx) == ctx.warning_selected { "▸" } else { " " };
        let caret = if w.selected && w.expanded { "▾" } else { "▸" };
        let row = format!("{mark} ⚠ {caret} {}", w.summary);
        let painted = match &c.warn {
            Some(sgr) if !sgr.is_empty() => format!("\u{1b}[{sgr}m{row}\u{1b}[0m"),
            _ => row,
        };
        lines.push(pad_to_width(&painted, width.saturating_sub(1)));
        if w.selected && w.expanded && !w.detail.trim().is_empty() {
            for d in crate::markdown::wrap_ansi(w.detail, width.saturating_sub(1)) {
                lines.push(pad_to_width(&format!("  {d}"), width.saturating_sub(1)));
            }
        }
    }
    // current events：最多 3 行彩色瞬时事件（色由调用方按事件类型给）。
    // 只渲活动区（每帧重画、不进 transcript）；行宽同 footer 口径（右留 1 列）。
    for (sgr, text) in events_lines {
        let painted = if sgr.is_empty() {
            text.clone()
        } else {
            format!("\u{1b}[{sgr}m{text}\u{1b}[0m")
        };
        lines.push(pad_to_width(&painted, width.saturating_sub(1)));
    }
    // token 统计行（原 footer 第二行上移）：左=计数+上下文% / 右=`模型 • 档位`。
    lines.push(pad_to_width(
        &footer_stats_line(
            ctx.usage,
            ctx.usage_tokens,
            ctx.provider_model,
            ctx.intent_model,
            ctx.thinking,
            ctx.usage_cost,
            width.saturating_sub(1),
            c,
        ),
        width.saturating_sub(1),
    ));
    // footer（瘦身为 1 行，pi `cwd (分支) • 会话名` dim；M2 起最后一行）。
    let cwd_home = format_cwd_for_footer(ctx.cwd, ctx.home);
    lines.push(pad_to_width(
        &c.paint(
            &c.dim,
            &footer_pwd_line(&cwd_home, ctx.git_branch, ctx.session_name),
        ),
        width.saturating_sub(1),
    ));
    // ★ raw mode 下终端不做 \n→\r\n 翻译（ONLCR 关闭）——行分隔必须显式 \r\n，
    //   否则每行写完列位置不归零 ⇒ 内容沿列方向堆积成「多列马赛克」（#94 走查实证）。
    lines.join("\r\n")
}

/// **TUI-layout M4**：折叠状态区单行摘要（正文被挤到 < `BODY_MIN_LINES` 时）。
///
/// 由 `StatusArea::collapse_summary` 出字形串（纯逻辑），这里包一层着色 +
/// 宽度截断——与树行同色系（dim），保证折叠前后视觉连续。
fn collapsed_summary_line(ctx: &FrameCtx, width: usize) -> String {
    let Some(area) = ctx.status_area else {
        return String::new();
    };
    let Some(summary) = area.collapse_summary() else {
        return String::new();
    };
    let painted = match &ctx.colors.dim {
        Some(sgr) if !sgr.is_empty() => format!("\u{1b}[{sgr}m{summary}\u{1b}[0m"),
        _ => summary,
    };
    pad_to_width(&painted, width.saturating_sub(1))
}

/// 工具块行标记（不可见 SOT）：工具块**整行铺背景**、左缩进已含在块内
///（pi `Box(1,1)`），故不再套输出缩进（#136 TUI-5）。标记在 `indent_output`
/// 与组帧处剥除，绝不落到终端。
pub const TOOL_MARK: char = '\u{2}';

/// 块间分隔标记（不可见 STX+DEL）：`indent_output` 遇到此标记行时替换成空行（块间留白）。
/// 由历史 `wrap_stream_push` 注入；新路径已改用 `\n` 空行分隔，此常量仅用于兼容清理。
pub const SEP_MARK: &str = "\u{2}\u{7f}";

/// 输出归一化（去竖线重构）：逐行处理——
///
/// 设计变更（去 timeline 竖线）：不再给每行加 `│`/`●` 前缀。
/// 块间分隔靠空行 + badge 标题行（与 Claude Code / OpenCode 一致）。
///
/// 本函数仅做**标记清理**：
/// - **工具块行**（[`TOOL_MARK`] 开头）：去标记后原样输出（背景已由 `paint_bg_line` 铺满）；
/// - **分隔标记行**（[`SEP_MARK`]）：替换成一个空行（块间留白）；
/// - 其余行原样输出。
///
/// `width` 和 `tl_sgr` 参数保留以兼容调用方签名，但不再使用。
#[must_use]
pub fn indent_output(text: &str, _width: usize, _tl_sgr: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        // SEP_MARK 行 → 空行（块间留白分隔）。
        if line.starts_with(SEP_MARK) {
            continue;
        }
        // 工具块行：去 TOOL_MARK 标记后原样输出。
        let effective_line = match line.strip_prefix(TOOL_MARK) {
            Some(rest) => rest,
            None => line,
        };
        out.push_str(effective_line);
    }
    out
}

/// 流式缓冲：token 增量累积 + 尾部跟随（裁定 #7）。
///
/// # CPU 优化（#161）：增量追踪 `\n` 偏移量，使行水位操作从 O(n) 降为 O(1)。
/// 旧路径每帧对全缓冲区做 `text.matches('\n').count()` + `nth_newline_pos` 线性扫描，
/// 会话越长缓冲区越大，CPU 持续升高（本机开发环境 40%+）。
/// 现改为 `push` 时增量记录每个 `\n` 的字节偏移，行计数与切片均为 O(1) 索引。
#[derive(Debug, Clone, Default)]
pub struct StreamBuffer {
    text: String,
    /// 所有 `\n` 的字节偏移量（push 时增量追加）。
    newline_offsets: Vec<usize>,
}

impl StreamBuffer {
    pub fn new() -> Self {
        Self::default()
    }

    /// 追加增量。#160：空缓冲区剥首 `\n`（块首 top padding 在空缓冲区不产生顶部留白）。
    pub fn push(&mut self, delta: &str) {
        let effective: &str = if self.text.is_empty() && delta.starts_with('\n') {
            // #160：剥首 `\n`——注意剥掉的字节不计入偏移量。
            &delta[1..]
        } else {
            delta
        };
        // #161：增量记录新 `\n` 的绝对字节偏移（= 已有 text 长度 + delta 内相对偏移）。
        let base = self.text.len();
        for (rel, b) in effective.bytes().enumerate() {
            if b == b'\n' {
                self.newline_offsets.push(base + rel);
            }
        }
        self.text.push_str(effective);
    }

    /// 全文（交付/T12 侧需要时）。
    pub fn text(&self) -> &str {
        &self.text
    }

    /// **业主诉求①（2026-10-28，方案 A）**：块边界「恰好一个空行」——在推送新块前调用。
    ///
    /// sb 尾非空（已有内容且不以空行收尾）⇒ 先补 `\n\n`（上块收尾换行 + 空行）；
    /// sb 尾已是空行 ⇒ 不动（**不叠双空行**——「输出之间都有空行」的历史根因就是
    /// 块边界各自补、叠成两行）；sb 为空 ⇒ 不动（首个块不产生顶部留白，#160 同口径）。
    pub fn push_block_separator(&mut self) {
        if self.text.is_empty() {
            return;
        }
        if self.text.ends_with("\n\n") {
            return; // 已有空行收尾
        }
        if self.text.ends_with('\n') {
            self.push("\n"); // 上块收尾但无空行 ⇒ 补一个空行
        } else {
            self.push("\n\n"); // 上块连收尾换行都没有 ⇒ 收尾 + 空行
        }
    }

    /// #161：完整行数 = `\n` 个数（O(1)，替代 `text.matches('\n').count()`）。
    pub fn newline_count(&self) -> usize {
        self.newline_offsets.len()
    }

    /// #161：第 `n` 个（0 起）`\n` 的字节偏移量；不足 ⇒ text.len()。
    /// 与 `nth_newline_pos` 语义一致，但 O(1) 索引而非 O(n) 扫描。
    pub fn newline_offset(&self, n: usize) -> usize {
        self.newline_offsets
            .get(n)
            .copied()
            .unwrap_or(self.text.len())
    }

    /// #161：O(1) 行水位切片——完整行 `[committed, total)` 整段。
    /// 与 `committed_slice(text, committed)` 语义完全一致。
    pub fn committed_slice_fast(&self, committed: usize) -> String {
        let total = self.newline_count();
        if committed >= total {
            return String::new();
        }
        let start = if committed == 0 {
            0
        } else {
            self.newline_offset(committed - 1) + 1
        };
        let end = self.newline_offset(total - 1) + 1;
        self.text[start..end].to_string()
    }

    /// #161：O(1) 行水位——未 commit 的 pending 尾部。
    /// 与 `pending_tail(text, committed)` 语义完全一致。
    pub fn pending_tail_fast(&self, committed: usize) -> String {
        if committed == 0 {
            return self.text.clone();
        }
        if committed > self.newline_count() {
            return String::new();
        }
        let start = self.newline_offset(committed - 1) + 1;
        self.text.get(start..).unwrap_or("").to_string()
    }

    /// #166-probe-v3：O(1) 有界 pending 尾部——只取尾部 `max_lines` 行。
    /// `pending_tail_fast` 返回全部 pending（可能上千行），每帧 clone + build_frame
    /// 的 split/visible_cols 随 pending 线性退化。本方法只取尾部可见行数，
    /// 保证 clone + 后续处理量有界（与会话长度无关）。
    /// `max_lines` 应 >= 屏高（活动区最多显示屏高行）。
    pub fn pending_tail_bounded_fast(&self, committed: usize, max_lines: usize) -> String {
        let total = self.newline_count();
        if committed >= total || max_lines == 0 {
            // committed >= total：pending 只有不完整尾部（无 \n 结尾的残余）或为空。
            // 残余可能跨越多个逻辑行但 newline_count 不计——直接返回残余。
            if committed >= total {
                return self.pending_tail_fast(committed);
            }
            return String::new();
        }
        let pending_lines = total - committed;
        if pending_lines <= max_lines {
            // pending 行数不多 ⇒ 全量返回（等价于 pending_tail_fast）。
            return self.pending_tail_fast(committed);
        }
        // 只取尾部 max_lines 行：从第 (total - max_lines) 行的 \n 之后开始。
        let start_line = total - max_lines;
        let start = self.newline_offset(start_line - 1) + 1;
        self.text.get(start..).unwrap_or("").to_string()
    }

    /// #161：O(1) resize 重放——已提交的最后一屏完整行。
    /// 与 `committed_screenful(text, committed, max_lines)` 语义完全一致。
    pub fn committed_screenful_fast(&self, committed: usize, max_lines: usize) -> String {
        if committed == 0 || max_lines == 0 {
            return String::new();
        }
        let total = self.newline_count();
        if total == 0 {
            return String::new();
        }
        let committed = committed.min(total);
        let take = max_lines.min(committed);
        let start_line = committed - take;
        let start = if start_line == 0 {
            0
        } else {
            self.newline_offset(start_line - 1) + 1
        };
        let end = self.newline_offset(committed - 1) + 1;
        self.text[start..end].to_string()
    }

    /// #166：有界截断——丢弃头部 `drop_lines` 行（已 commit 进终端 scrollback 的远古
    /// 历史不需要留在内存里）。返回实际丢弃的行数（可能 < 请求值如果缓冲区行数不足）。
    ///
    /// 调用方必须同步调整 `committed_lines`：`committed_lines -= returned`。
    /// **安全条件**：只能在 `committed_lines == newline_count()`（pending 为空）时调用——
    /// 否则 pending 尾部会丢失。
    pub fn trim_head(&mut self, drop_lines: usize) -> usize {
        if drop_lines == 0 || self.newline_offsets.is_empty() {
            return 0;
        }
        let total = self.newline_count();
        let drop = drop_lines.min(total);
        if drop == 0 {
            return 0;
        }
        // 保留从第 `drop` 行开始的内容（即第 drop-1 个 \n 之后的部分）。
        let cut_byte = self.newline_offsets[drop - 1] + 1; // \n 的下一字节
        self.text = self.text.split_off(cut_byte);
        // 移除被丢弃行对应的偏移量；剩余偏移量减去 cut_byte。
        self.newline_offsets.drain(0..drop);
        for off in &mut self.newline_offsets {
            *off -= cut_byte;
        }
        drop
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

    /// **业主诉求①（2026-10-28，方案 A）**：块边界「恰好一个空行」。
    /// 四态：空缓冲不动 / 尾无换行补 `\n\n` / 尾单换行补 `\n`（共 1 空行）/
    /// 尾已空行不动（**不叠双**——「输出之间都有空行」的历史根因）。
    /// 变异验证：去掉 `ends_with("\n\n")` 早退 ⇒ 第三条断言红（3 连换行）。
    #[test]
    fn block_separator_exactly_one_blank_line() {
        // 空缓冲 ⇒ 不动（首块无顶部留白，#160 同口径）。
        let mut sb = StreamBuffer::new();
        sb.push_block_separator();
        assert_eq!(sb.text(), "");

        // 尾无换行（流式中断的活文本）⇒ 收尾 + 空行。
        let mut sb = StreamBuffer::new();
        sb.push("上块正文");
        sb.push_block_separator();
        assert_eq!(sb.text(), "上块正文\n\n");
        sb.push("下块");
        assert_eq!(sb.text(), "上块正文\n\n下块");

        // 尾单换行（上块已收尾）⇒ 只补 1 个空行。
        let mut sb = StreamBuffer::new();
        sb.push("上块正文\n");
        sb.push_block_separator();
        assert_eq!(sb.text(), "上块正文\n\n");
        sb.push_block_separator(); // 再调一次必须幂等（不叠双）
        assert_eq!(sb.text(), "上块正文\n\n");

        // 尾已空行（close_block 产出的 `\n\x1b[0m\n` 处理后常为 `\n\n`）⇒ 不动。
        let mut sb = StreamBuffer::new();
        sb.push("上块正文\n\n");
        sb.push_block_separator();
        assert_eq!(sb.text(), "上块正文\n\n");
    }

    /// #161：StreamBuffer 增量换行追踪——push 后 newline_count / newline_offset 正确。
    /// 含 #160 剥首 `\n` 边界（剥掉的 `\n` 不计入偏移量）。
    #[test]
    fn stream_buffer_newline_tracking() {
        let mut sb = StreamBuffer::new();
        // 空缓冲区剥首 `\n`（#160）⇒ 这个 `\n` 不进偏移量。
        sb.push("\nhello\nworld\n");
        assert_eq!(sb.newline_count(), 2); // hello\n world\n（首 \n 被剥）
        assert_eq!(sb.newline_offset(0), 5); // "hello" 后的 \n（字节 5）
        assert_eq!(sb.newline_offset(1), 11); // "world" 后的 \n（字节 11）
        assert_eq!(sb.newline_offset(2), sb.text().len()); // 越界 ⇒ text.len()

        // 非空缓冲区不剥首 `\n`。
        sb.push("\n尾行"); // 追加 "\n尾行"
        assert_eq!(sb.newline_count(), 3);
        assert_eq!(sb.newline_offset(2), 12); // 上一段末尾后的 \n（字节 12）

        // 空 delta 不影响计数。
        sb.push("");
        assert_eq!(sb.newline_count(), 3);

        // 纯 \n delta。
        sb.push("\n");
        assert_eq!(sb.newline_count(), 4);
    }

    /// #161：StreamBuffer fast path 与旧函数语义一致（预期值对照）。
    #[test]
    fn stream_buffer_fast_matches_legacy() {
        let mut sb = StreamBuffer::new();
        // 模拟流式推送：多块含 CJK + 未完尾行。
        sb.push("a\nbc\n中\n"); // 3 个完整行
        sb.push("尾"); // 未完行
        // text = "a\nbc\n中\n尾"

        // committed_slice：完整行 [committed, total) 整段。
        assert_eq!(sb.committed_slice_fast(0), "a\nbc\n中\n");
        assert_eq!(sb.committed_slice_fast(1), "bc\n中\n");
        assert_eq!(sb.committed_slice_fast(2), "中\n");
        assert_eq!(sb.committed_slice_fast(3), ""); // committed >= total
        assert_eq!(sb.committed_slice_fast(9), ""); // 越界

        // pending_tail：committed 之后的全部内容。
        assert_eq!(sb.pending_tail_fast(0), "a\nbc\n中\n尾");
        assert_eq!(sb.pending_tail_fast(1), "bc\n中\n尾");
        assert_eq!(sb.pending_tail_fast(2), "中\n尾");
        assert_eq!(sb.pending_tail_fast(3), "尾");

        // #166-probe-v3：pending_tail_bounded_fast——有界尾部。
        // pending 行数 <= max_lines ⇒ 全量返回（等价于 pending_tail_fast）。
        assert_eq!(sb.pending_tail_bounded_fast(0, 72), "a\nbc\n中\n尾");
        assert_eq!(sb.pending_tail_bounded_fast(2, 72), "中\n尾");
        // pending 行数 > max_lines ⇒ 只取尾部 max_lines 个完整行 + 不完整残余。
        // total=3（\n 数），committed=0 ⇒ pending=3 行（a/bc/中）+ 残余"尾"。
        // max_lines=2 ⇒ 取后 2 个完整行（bc/中）+ 残余 = "bc\n中\n尾"。
        assert_eq!(sb.pending_tail_bounded_fast(0, 2), "bc\n中\n尾");
        // max_lines=1 ⇒ 取后 1 个完整行（中）+ 残余 = "中\n尾"。
        assert_eq!(sb.pending_tail_bounded_fast(0, 1), "中\n尾");
        assert_eq!(sb.pending_tail_bounded_fast(1, 1), "中\n尾"); // committed=1, pending=2行, 取后1行+残余
        // 边界：max_lines=0 ⇒ 空。
        assert_eq!(sb.pending_tail_bounded_fast(0, 0), "");
        assert_eq!(sb.pending_tail_bounded_fast(99, 72), ""); // committed >= total
        assert_eq!(sb.pending_tail_fast(9), ""); // 越界

        // committed_screenful：已提交的最后一屏完整行 [committed-max_lines, committed)。
        assert_eq!(sb.committed_screenful_fast(3, 2), "bc\n中\n"); // 后 2 行
        assert_eq!(sb.committed_screenful_fast(3, 10), "a\nbc\n中\n"); // 全部（take=3）
        assert_eq!(sb.committed_screenful_fast(0, 5), ""); // committed=0
        assert_eq!(sb.committed_screenful_fast(99, 2), "bc\n中\n"); // clamp to 3, 后 2 行

        // 空缓冲区
        let empty = StreamBuffer::new();
        assert_eq!(empty.newline_count(), 0);
        assert_eq!(empty.committed_slice_fast(0), "");
        assert_eq!(empty.pending_tail_fast(0), "");
        assert_eq!(empty.committed_screenful_fast(0, 5), "");

        // #160 剥首 `\n` 边界
        let mut sb2 = StreamBuffer::new();
        sb2.push("\n你\n好\n"); // 剥首 \n ⇒ "你\n好\n"
        assert_eq!(sb2.newline_count(), 2);
        assert_eq!(sb2.pending_tail_fast(1), "好\n");
        assert_eq!(sb2.committed_slice_fast(0), "你\n好\n");
    }

    /// #166：trim_head 有界截断——丢弃头部行，剩余偏移量正确调整。
    #[test]
    fn stream_buffer_trim_head() {
        let mut sb = StreamBuffer::new();
        sb.push("L0\nL1\nL2\nL3\nL4\n");
        assert_eq!(sb.newline_count(), 5);
        assert_eq!(sb.text(), "L0\nL1\nL2\nL3\nL4\n");

        // 截掉前 2 行
        let dropped = sb.trim_head(2);
        assert_eq!(dropped, 2);
        assert_eq!(sb.newline_count(), 3);
        assert_eq!(sb.text(), "L2\nL3\nL4\n");
        // 偏移量正确（L2 的 \n 在位置 2）
        assert_eq!(sb.newline_offset(0), 2);
        assert_eq!(sb.newline_offset(1), 5);
        assert_eq!(sb.newline_offset(2), 8);

        // 截掉超过剩余行数 ⇒ 只截剩余
        let dropped2 = sb.trim_head(99);
        assert_eq!(dropped2, 3);
        assert_eq!(sb.newline_count(), 0);
        assert_eq!(sb.text(), "");

        // 空缓冲区截断
        let mut empty = StreamBuffer::new();
        assert_eq!(empty.trim_head(10), 0);

        // drop=0 无操作
        let mut sb3 = StreamBuffer::new();
        sb3.push("x\n");
        assert_eq!(sb3.trim_head(0), 0);
        assert_eq!(sb3.text(), "x\n");

        // 截断后 pending_tail_fast / committed_slice_fast 索引正确
        let mut sb4 = StreamBuffer::new();
        sb4.push("A\nB\nC\nD\n");
        // 模拟全部 commit（committed_lines = 4），截掉 2 行后 committed_lines 应 -= 2
        sb4.trim_head(2);
        // 现在 text = "C\nD\n"，newline_count = 2
        // committed_lines 调用方应已调整为 2（== newline_count）
        assert_eq!(sb4.pending_tail_fast(2), ""); // committed == total ⇒ 空 pending
        assert_eq!(sb4.committed_slice_fast(0), "C\nD\n");
        assert_eq!(sb4.committed_screenful_fast(2, 1), "D\n"); // 最后 1 行
    }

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
        let _lock = crate::strs::test_lock_lang();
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
        let _lock = crate::strs::test_lock_lang();
        let l = queued_line(2);
        assert!(l.contains("第 2 位"), "{l}");
        assert!(l.contains("排队"), "{l}");
    }

    /// TC-AC12-1：用量行格式 + 阈值提示（80/95 边界逐值验证）。
    #[test]
    fn tc_ac12_1_usage_line_format_and_thresholds() {
        let _lock = crate::strs::test_lock_lang();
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

    /// format_k 边界。
    #[test]
    fn format_k_boundaries() {
        assert_eq!(format_k(0), "0");
        assert_eq!(format_k(999), "999");
        assert_eq!(format_k(1000), "1k");
        assert_eq!(format_k(1500), "1.5k");
        assert_eq!(format_k(128000), "128k");
    }

    /// `\t` 展开到 8 列制表位（终端口径）；SGR 零宽不推进列。
    #[test]
    fn expand_tabs_to_tab_stops() {
        // 起始列 0：`a` 占 1 列，`\t` 推进到 8 ⇒ 补 7 空格。
        assert_eq!(expand_tabs("a\tb", 0), "a       b");
        // 起始列 1（工具块左侧 1 空格缩进）：`a` 到第 2 列，`\t` 仍推进到 8 ⇒ 补 6 空格。
        assert_eq!(expand_tabs("a\tb", 1), "a      b");
        // 行首直接 tab ⇒ 补到第 8 列。
        assert_eq!(expand_tabs("\tx", 0), "        x");
        // 连续 tab 各自推进到下一个制表位。
        assert_eq!(expand_tabs("\t\tx", 0), "                x");
        // 无 tab：原样（含 SGR）。
        assert_eq!(
            expand_tabs("\u{1b}[1mab\u{1b}[0m", 0),
            "\u{1b}[1mab\u{1b}[0m"
        );
        // SGR 零宽：不参与列推进（`\u{1b}[1m` 后 a 仍在第 0 列起算）。
        assert_eq!(
            expand_tabs("\u{1b}[1ma\tb\u{1b}[0m", 0),
            "\u{1b}[1ma       b\u{1b}[0m"
        );
        // CJK 占 2 列：`中` 到第 2 列，tab 推进到 8 ⇒ 补 6 空格。
        assert_eq!(expand_tabs("中\t", 0), "中      ");
        // APC（ESC _ … BEL）零宽整体放行，不参与列推进。
        assert_eq!(
            expand_tabs("\u{1b}_x\u{7}a\tb", 0),
            "\u{1b}_x\u{7}a       b"
        );
    }

    /// `pad_bg_to_width` 对含 tab 的块行同样铺满（业主反馈「tab 处背景缺一块」）。
    #[test]
    fn pad_bg_with_tab_fills_to_width() {
        let s = "\u{1b}[48;2;1;2;3m \u{1b}[38;2;9;9;9ma\tb\u{1b}[0m";
        let out = pad_bg_to_width(s, 40);
        assert!(!out.contains('\t'), "输出不得残留 tab：{out:?}");
        assert_eq!(visible_cols(&out), 40, "含 tab 的块行必须铺满：{out:?}");
    }

    /// visible_cols 剥除 SGR + CJK 双宽。
    #[test]
    fn visible_cols_sgr_and_cjk() {
        assert_eq!(visible_cols("hello"), 5);
        assert_eq!(visible_cols("\u{1b}[1;31mred\u{1b}[0m"), 3);
        assert_eq!(visible_cols("你好"), 4);
        assert_eq!(visible_cols("\u{1b}[1m你好\u{1b}[0m"), 4);
        assert_eq!(visible_cols(""), 0);
    }

    /// visible_cols APC 序列零宽。
    #[test]
    fn visible_cols_apc_sequence() {
        assert_eq!(visible_cols("\u{1b}_some_marker\u{7}text"), 4);
    }

    /// truncate_cols 超宽丢弃但保留尾部 SGR。
    #[test]
    fn truncate_cols_overflow_keeps_sgr() {
        let s = "\u{1b}[1mhello world\u{1b}[0m";
        let t = truncate_cols(s, 5);
        assert!(t.contains("\u{1b}[0m"), "应保留尾部复位: {t:?}");
        assert_eq!(visible_cols(&t), 5);
    }

    /// truncate_cols APC 序列整体放行。
    #[test]
    fn truncate_cols_apc_kept() {
        let s = "\u{1b}_marker\u{7}abc";
        let t = truncate_cols(s, 3);
        assert!(t.contains("\u{1b}_marker\u{7}"), "APC 应完整保留: {t:?}");
    }

    /// pad_to_width 补空格到整行宽。
    #[test]
    fn pad_to_width_fills() {
        assert_eq!(pad_to_width("hi", 5), "hi   ");
        assert_eq!(pad_to_width("hello", 3), "hel");
        assert_eq!(pad_to_width("exact", 5), "exact");
    }

    /// pad_bg_to_width 无 SGR 原样返回。
    #[test]
    fn pad_bg_no_sgr_passthrough() {
        assert_eq!(pad_bg_to_width("plain text", 20), "plain text");
    }

    /// pad_bg_to_width 有 bg SGR 补满。
    #[test]
    fn pad_bg_with_sgr_fills() {
        let s = "\u{1b}[48;2;1;2;3mhi\u{1b}[0m";
        let out = pad_bg_to_width(s, 10);
        assert!(visible_cols(&out) == 10, "应补到 10 列: {out:?}");
        assert!(out.contains("\u{1b}[0m"), "应保留复位");
    }

    /// pad_bg_to_width 无 48; 前缀的 SGR 不铺满。
    #[test]
    fn pad_bg_fg_only_no_fill() {
        let s = "\u{1b}[31mred\u{1b}[0m";
        assert_eq!(pad_bg_to_width(s, 10), s, "纯前景色不铺满");
    }

    /// tail_slice 短行原样返回。
    #[test]
    fn tail_slice_short_line() {
        assert_eq!(tail_slice("hi", 10), "hi");
    }

    /// tail_slice 长行取尾部。
    #[test]
    fn tail_slice_long_line() {
        let s = "0123456789ABCDEF";
        let t = tail_slice(s, 5);
        assert_eq!(visible_cols(&t), 5);
        assert!(t.contains("CDEF") || t.ends_with("CDEF"));
    }

    /// tail_slice 含 SGR 前置复位。
    #[test]
    fn tail_slice_sgr_reset_prefix() {
        let s = "\u{1b}[1mhello world\u{1b}[0m";
        let t = tail_slice(s, 5);
        assert!(t.contains("\u{1b}[0m"), "应含尾部复位: {t:?}");
    }

    /// sgr_param 判定。
    #[test]
    fn sgr_param_matrix() {
        assert!(sgr_param('0'));
        assert!(sgr_param('9'));
        assert!(sgr_param(';'));
        assert!(sgr_param('?'));
        assert!(!sgr_param('m'));
        assert!(!sgr_param('a'));
    }

    /// format_cwd_for_footer 缩写。
    #[test]
    fn format_cwd_abbrev() {
        assert_eq!(
            format_cwd_for_footer("/home/user/proj", Some("/home/user")),
            "~/proj"
        );
        assert_eq!(
            format_cwd_for_footer("/home/user/proj", None),
            "/home/user/proj"
        );
        assert_eq!(
            format_cwd_for_footer("/other/path", Some("/home")),
            "/other/path"
        );
    }

    /// footer_pwd_line 各段组合。
    #[test]
    fn footer_pwd_line_segments() {
        let line = footer_pwd_line("~/proj", Some("main"), Some("session1"));
        assert!(line.contains("~/proj"));
        assert!(line.contains("main"));
        assert!(line.contains("session1"));
    }

    /// footer_pwd_line 缺省段不出现。
    #[test]
    fn footer_pwd_line_missing_parts() {
        let line = footer_pwd_line("~/proj", None, None);
        assert!(line.contains("~/proj"));
        assert!(!line.contains("main"));
    }

    /// status_line 各状态。
    #[test]
    fn status_line_states() {
        let _lock = crate::strs::test_lock_lang();
        assert!(!status_line(TuiState::Thinking).is_empty());
        assert!(!status_line(TuiState::Tool).is_empty());
        assert!(!status_line(TuiState::Idle).is_empty());
    }

    /// spinner_frame 循环。
    #[test]
    fn spinner_frame_cycles() {
        let f0 = spinner_frame(0);
        let f1 = spinner_frame(1);
        assert!(!f0.is_empty());
        assert!(!f1.is_empty());
    }

    /// queued_line 格式。
    #[test]
    fn queued_line_format() {
        let _lock = crate::strs::test_lock_lang();
        let l = queued_line(3);
        assert!(l.contains("3"));
    }

    /// usage_line 阈值变色。
    #[test]
    fn usage_line_thresholds() {
        let _lock = crate::strs::test_lock_lang();
        let l = usage_line(50, 100);
        assert!(l.contains("50%"), "50 of 100 应含 50%: {l:?}");
        let l2 = usage_line(95, 100);
        assert!(l2.contains("95%"));
        assert!(l2.contains("⚠⚠"), "95% 应含超限预警: {l2:?}");
    }

    /// completion_row 选中与未选中。
    #[test]
    fn completion_row_selected_and_unselected() {
        use crate::slash::Candidate;
        let c = Candidate {
            insert: "test".into(),
            label: "test".into(),
            desc: Some("desc".into()),
        };
        let sel = completion_row(&c, true, "90");
        assert!(sel.contains("▸"), "选中行含 ▸: {sel:?}");
        assert!(sel.contains("desc"));
        let unsel = completion_row(&c, false, "90");
        assert!(!unsel.contains("▸"));
        assert!(unsel.contains("desc"));
    }

    /// completion_row 无描述。
    #[test]
    fn completion_row_no_desc() {
        use crate::slash::Candidate;
        let c = Candidate {
            insert: "test".into(),
            label: "test".into(),
            desc: None,
        };
        let row = completion_row(&c, false, "");
        assert!(row.contains("test"));
        assert!(!row.contains("desc"));
    }

    /// completion_row 空 desc_sgr 降级。
    #[test]
    fn completion_row_empty_desc_sgr() {
        use crate::slash::Candidate;
        let c = Candidate {
            insert: "test".into(),
            label: "test".into(),
            desc: Some("desc".into()),
        };
        let row = completion_row(&c, false, "");
        assert!(row.contains("desc"));
        assert!(!row.contains("\u{1b}["));
    }
}

#[cfg(test)]
mod frame_tests {
    use super::*;

    /// **#149 P4a**：`/` 命令候选（真源 = `slash::complete`）——帧测试里代表
    /// 「调用方给的候选」（以前由 `build_frame` 自己算，现改为入参）。
    pub(super) fn slash_cands(line: &str) -> Vec<crate::slash::Candidate> {
        crate::slash::complete(line, crate::slash::COMPLETION_MAX)
    }

    pub(super) fn ctx(text: &str, width: usize, height: usize) -> FrameCtx<'_> {
        FrameCtx {
            text,
            state: TuiState::Idle,
            line: "",
            queued: None,
            usage: Some((291, 1000)),
            usage_tokens: (0, 0),
            usage_cache_tokens: (0, 0),
            usage_cost: None,
            home: Some("~"),
            git_branch: Some("main"),
            session_name: None,
            thinking: Some("high"),
            current_tool: None,
            skill_count: 0,
            nodes_progress: None,
            cwd: "~/soxbot",
            provider_model: "jingyuan/glm-5.3",
            intent_model: None,
            spinner_tick: 0,
            cursor_pos: None,
            completion: CompletionView::default(),
            colors: Default::default(),
            status_area: None,
            activity_hint: None,
            approval: None,
            warnings: &[],
        warning_selected: None,
        events: &[],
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
        let _lock = crate::strs::test_lock_lang();
        let mut c = ctx("流", 80, 24);
        c.state = TuiState::Tool;
        c.nodes_progress = Some((2, 4));
        let f = build_frame(&c);
        assert!(f.contains("nodes 2/4"), "计数段缺失：{f}");
        // None（单节点/M1a 形态）⇒ 无计数段。
        let f2 = build_frame(&ctx("流", 80, 24));
        assert!(!f2.contains("nodes "), "无编排不得显示计数段：{f2}");
    }

    /// #97 AC-1 / #112-P6a：帧=活动区（pending 尾部 + 状态区）——上边框/输入/下边框/footer
    /// 恒在帧尾；行数 = pending 行数 + **5**（#136 TUI-3 起；旧第 4 行状态已并入上边框）。
    #[test]
    fn bottom_status_block_always_present() {
        let f = build_frame(&ctx("l1\nl2\nl3", 80, 24));
        let lines: Vec<&str> = f.split("\r\n").collect();
        // #112-P5b spacer 行无条件插入：pending 3 + spacer 1 + 底部 5 = 9 行。
        assert_eq!(lines.len(), 9, "帧行数 = pending+1+5：{lines:?}");
        assert!(lines[4].starts_with("─"), "上边框");
        assert!(lines[5].starts_with("> "), "输入行");
        assert!(lines[6].starts_with("─"), "下边框");
        // **TUI-layout M2**（业主 Q2 裁定）：末两行顺序反转——
        // 第一行 = token 统计（计数+上下文 / `模型 • 档位`），第二行 = footer
        // `cwd (分支) • 会话名`（瘦身为 1 行）。
        assert!(
            lines[7].contains("jingyuan/glm-5.3") && lines[7].contains("29.1%/1.0k"),
            "统计行 模型 + 上下文用量：{lines:?}"
        );
        assert!(
            lines[8].contains("~/soxbot (main)"),
            "footer cwd+分支：{lines:?}"
        );
        // pending 3 行保头（完整历史行不尾随）；第三行「l3」在帧内。
        assert!(f.contains("l1") && f.contains("l3"), "完整行保头：{f}");
        // #112-P5b spacer 无条件插入：空内容也有一行 spacer + 状态区 5 = 6 行。
        let f2 = build_frame(&ctx("", 80, 24));
        assert_eq!(
            f2.split("\r\n").count(),
            6,
            "无 pending = spacer 1 + 底部 5 行"
        );
    }

    /// #97 AC-2/AC-3：垂直截断不顶飞状态区（CJK 不劈字）；工具名实时显示。
    #[test]
    fn vertical_truncation_and_tool_display() {
        let _lock = crate::strs::test_lock_lang();
        let text = format!(
            "头部丢弃\n{}",
            (2..=30)
                .map(|i| format!("标记{i}"))
                .collect::<Vec<_>>()
                .join("\n")
        );
        let mut c = ctx(&text, 80, 24);
        // #136 TUI-3：工具段只嵌在**运行态**上边框（pi 口径）。
        c.state = TuiState::Tool;
        c.current_tool = Some("bash");
        let f = build_frame(&c);
        assert!(!f.contains("头部丢弃"), "头部应被垂直截断");
        assert!(f.contains("标记30"), "尾部保留");
        // #136 TUI-3：活动区被裁剪（hidden>0）时，pi 会把状态段**降级为只用 spinner**
        // 优先显示 `↑ N more`（`canFitOverflow` 判定）⇒ 长文本帧里工具段不在边框内。
        assert!(
            f.contains("↑ 12 more"),
            "裁剪行数入上边框（含 spacer 行）：{f}"
        );
        // 无裁剪时状态段完整（含当前工具）。
        let mut c_short = ctx("短", 80, 24);
        c_short.state = TuiState::Tool;
        c_short.current_tool = Some("bash");
        assert!(
            build_frame(&c_short).contains("⚙ bash"),
            "当前工具段（新形态 · ⚙ 工具名）"
        );
        let c2 = ctx("", 80, 24);
        assert!(
            !build_frame(&c2).contains("待命"),
            "空闲态上边框不带状态段（pi 口径）"
        );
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
    /// #149 P4a：输入行 = `> <文本>`（无可见标记；硬件光标经 frame_input_cursor 定位）。
    #[test]
    fn build_frame_guards_degenerate_size() {
        let _lock = crate::strs::test_lock_lang();
        let f = build_frame(&ctx("x", 5, 3));
        // ctx 助手 line=""（空行）：输入行 = "> "。
        assert!(f.contains("> "), "{f}");
        assert!(!f.contains('^'), "输入行不再含 ^ 标记：{f}");
        assert!(!f.contains('█'), "假块光标已退役：{f}");
        // 零宽 APC 标记不用于输入行。
        assert!(!f.contains("\u{1b}_pi:c"), "输入行不得埋零宽 APC：{f}");
        // pad 到 width-1（40-1=39）：输入行剥码宽 = 39。
        let input_row = f.split("\r\n").find(|l| l.contains("> ")).expect("输入行");
        assert_eq!(visible_cols(input_row), 39, "pad 到 width-1：{input_row:?}");
        // #136 TUI-3：空闲态**不嵌状态段**（pi：无 working 指示 ⇒ 纯横线边框）。
        assert!(!f.contains("待命"), "空闲态边框不带状态段（pi 口径）：{f}");
        // #136 TUI-2：上下文用量改由 footer 第二行承载（`used%/limit`，不再有「上下文」字样）。
        assert!(f.contains("29.1%/1.0k"), "footer 用量段：{f}");
    }

    /// #149 P4a：`frame_input_cursor` 从 ctx.cursor_pos + 帧算硬件光标列（无可见标记）。
    #[test]
    fn frame_input_cursor_locates_cursor_col() {
        let mut c = ctx("", 40, 12);
        c.line = "hello";
        // cpos=4（光标在 "hell" 之后）⇒ col = visible_cols("> hell") = 6；行号 1。
        c.cursor_pos = Some(4);
        assert_eq!(
            frame_input_cursor(&c, "body\r\n> hello\r\n───"),
            Some((6, 1))
        );
        // cpos=0（行首）⇒ col = visible_cols("> ") = 2。
        c.cursor_pos = Some(0);
        assert_eq!(frame_input_cursor(&c, "> hello\r\n───"), Some((2, 0)));
        // cursor_pos=None ⇒ 行尾 ⇒ col = visible_cols("> hello") = 7。
        c.cursor_pos = None;
        assert_eq!(frame_input_cursor(&c, "> hello\r\n───"), Some((7, 0)));
        // 无输入行 ⇒ None。
        assert_eq!(frame_input_cursor(&c, "body\r\n───"), None);
    }

    /// #97 补全清单：`/` 列全部 12 命令；前缀过滤；非 / 不出现。
    #[test]
    fn slash_completion_listing() {
        let _lock = crate::strs::test_lock_lang();
        let mut c = ctx("", 80, 24);
        c.line = "/";
        let cands = slash_cands("/");
        c.completion = CompletionView {
            candidates: &cands,
            ..CompletionView::default()
        };
        // **业主需求（2026-11-06）**：候选层全量，渲染层滑窗 `COMPLETION_VISIBLE` 行
        //——无选中（sel=None 视 0）⇒ 窗口在顶部，只列前 5 条；后面命令不画。
        let f = build_frame(&c);
        for cmd in &crate::slash::COMMANDS[..crate::slash::COMPLETION_VISIBLE] {
            assert!(f.contains(cmd), "应列出 {cmd}");
            // **#149 P4-1**：候选带说明（pi 菜单 description）——说明也须上屏。
            // **T6-1**：描述不再内联在 COMMANDS 里，从文案表取（缺省语种）。
            let desc = crate::strs::command_desc(cmd, crate::strs::lang());
            assert!(!desc.is_empty() && f.contains(desc), "应列出说明 {desc}");
        }
        // 窗外（第 6 条起）不画——滚动由滑窗测试覆盖（见下）。
        assert!(
            !f.contains(&crate::slash::COMMANDS[crate::slash::COMPLETION_VISIBLE]),
            "窗外命令不画（滑窗 {} 行）",
            crate::slash::COMPLETION_VISIBLE
        );
        let mut c2 = ctx("", 80, 24);
        c2.line = "/mo";
        let cands2 = slash_cands("/mo");
        c2.completion = CompletionView {
            candidates: &cands2,
            ..CompletionView::default()
        };
        let f2 = build_frame(&c2);
        assert!(f2.contains("/model"), "前缀命中 /model");
        assert!(!f2.contains("/quit"), "非前缀不出现");
        // 非 `/` 输入 / 无匹配 ⇒ 调用方给空候选 ⇒ 不列（不硬塞）。
        let f3 = build_frame(&ctx("", 80, 24));
        assert!(!f3.contains("/model"), "非 / 输入不出现清单");
        let mut c3 = ctx("", 80, 24);
        c3.line = "/zzz";
        let cands3 = slash_cands("/zzz");
        c3.completion = CompletionView {
            candidates: &cands3,
            ..CompletionView::default()
        };
        assert!(!build_frame(&c3).contains("/new"), "无匹配不列");
        // **#149 P3**：`completion_sel` 命中项 ⇒ `▸` 标记 + **整行反显**。
        // **#149 P3（业主实测）**：候选画在**输入框之外**（上边框之上），不受框高限制。
        let lines: Vec<&str> = f.split("\r\n").collect();
        let cand = lines
            .iter()
            .position(|l| l.contains("/new"))
            .expect("候选行存在");
        // 上边框 = 第一条**只由 `─` 组成**的行（候选行含 `▸`/命令名，不会误判）。
        let border = lines
            .iter()
            .position(|l| {
                let t = l.trim();
                !t.is_empty() && t.chars().all(|ch| ch == '─')
            })
            .expect("上边框（横线）");
        assert!(
            cand < border,
            "候选必须在输入框外（上边框之上）：\n{}",
            lines.join("\n")
        );
        let mut c4 = ctx("", 80, 24);
        c4.line = "/";
        let cands4 = slash_cands("/");
        c4.completion = CompletionView {
            sel: Some(1),
            hidden: false,
            sel_sgr: "",
            desc_sgr: "",
            candidates: &cands4,
        };
        let f4 = build_frame(&c4);
        assert!(f4.contains("▸ /policy"), "第 1 项带选中标记：{f4:?}");
        assert!(f4.contains("\u{1b}[7m"), "选中项反显：{f4:?}");
        let mut c5 = ctx("", 80, 24);
        c5.line = "/";
        let cands5 = slash_cands("/");
        c5.completion = CompletionView {
            sel: None,
            hidden: false,
            sel_sgr: "",
            desc_sgr: "",
            candidates: &cands5,
        };
        let f5 = build_frame(&c5);
        assert!(!f5.contains("\u{1b}[7m"), "无选中 ⇒ 不反显");
        // **业主实测**：选中底色可由调用方给（pi `selectedBg`）——给了就不再用反显。
        let mut c6 = ctx("", 80, 24);
        c6.line = "/";
        let cands6 = slash_cands("/");
        c6.completion = CompletionView {
            sel: Some(0),
            hidden: false,
            sel_sgr: "48;2;33;59;73;38;2;222;224;225",
            desc_sgr: "",
            candidates: &cands6,
        };
        let f6 = build_frame(&c6);
        assert!(
            f6.contains("\u{1b}[48;2;33;59;73;38;2;222;224;225m"),
            "选中行用 selectedBg 底色：{f6:?}"
        );
        assert!(!f6.contains("\u{1b}[7m"), "给了底色就不反显");
        assert!(!f5.contains("▸"), "无选中 ⇒ 无标记");
    }

    /// **业主需求（2026-11-06）**：滑窗滚动——候选层全量，渲染只画
    /// `COMPLETION_VISIBLE` 行；`sel` 移出窗缘 ⇒ 视口随动（选中项恒在窗内）。
    #[test]
    fn completion_viewport_scrolls_with_selection() {
        let _lock = crate::strs::test_lock_lang();
        let cands = slash_cands("/"); // 全量 40 条（cli 层不再截 5）
        assert_eq!(cands.len(), crate::slash::COMMANDS.len());
        // sel = 6（第 7 条）⇒ 窗口 [2..7)，窗底贴住选中项，首条滑出窗外。
        let mut c = ctx("", 80, 24);
        c.line = "/";
        c.completion = CompletionView {
            sel: Some(6),
            hidden: false,
            sel_sgr: "",
            desc_sgr: "",
            candidates: &cands,
        };
        let f = build_frame(&c);
        assert!(f.contains(&cands[6].insert), "选中项在窗内：{f:?}");
        assert!(!f.contains(&cands[0].insert), "窗外首条不画");
        // sel = 最后一条 ⇒ 窗口贴底，末条可见、顶部不画。
        let mut c2 = ctx("", 80, 24);
        c2.line = "/";
        c2.completion = CompletionView {
            sel: Some(cands.len() - 1),
            hidden: false,
            sel_sgr: "",
            desc_sgr: "",
            candidates: &cands,
        };
        let f2 = build_frame(&c2);
        assert!(
            f2.contains(&cands[cands.len() - 1].insert),
            "末条选中可见：{f2:?}"
        );
        assert!(!f2.contains(&cands[0].insert), "顶部不再画");
        // 候选少于窗 ⇒ 全画（参数阶段候选通常短）。
        let short = &cands[..3];
        let mut c3 = ctx("", 80, 24);
        c3.line = "/";
        c3.completion = CompletionView {
            sel: Some(2),
            hidden: false,
            sel_sgr: "",
            desc_sgr: "",
            candidates: short,
        };
        let f3 = build_frame(&c3);
        for cand in short {
            assert!(f3.contains(&cand.insert), "短清单全画：{cand:?}");
        }
    }

    /// TC-A6-2：状态栏 skill 计数联动——计数变化 ⇒ 帧文案变化（render 纯逻辑断言）。
    #[test]
    fn tc_a6_2_status_bar_skill_count_linkage() {
        let _lock = crate::strs::test_lock_lang();
        // #136 TUI-3：状态段只嵌在**运行态**上边框（pi 口径）⇒ 取运行态断言。
        let mut c0 = ctx("", 80, 24);
        c0.state = TuiState::Thinking;
        c0.skill_count = 0;
        let f0 = build_frame(&c0);
        assert!(f0.contains("skill: 0"), "0 技能也显式计数：{f0}");
        let mut c3 = ctx("", 80, 24);
        c3.state = TuiState::Thinking;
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

#[cfg(test)]
mod tui5_indent_tests {
    use super::frame_tests::ctx;
    use super::*;

    /// 去竖线重构：indent_output 不再加 timeline 前缀，仅清理标记。
    #[test]
    fn tui5_indent_output_rules() {
        let raw = format!(
            "正文甲\n{TOOL_MARK}{}\n\u{1}条\n\n尾",
            "\u{1b}[48;2;1;2;3m 工具行"
        );
        let out = indent_output(&raw, 80, "");
        let lines: Vec<&str> = out.split('\n').collect();
        // 普通行原样输出（不加前缀）。
        assert_eq!(lines[0], "正文甲", "普通行原样");
        // 工具行去标记后原样输出（不加前缀）。
        assert!(
            lines[1].starts_with("\u{1b}[48;2;1;2;3m"),
            "工具行去标记原样：{:?}",
            lines[1]
        );
        // 色条行原样输出（不加前缀）。
        assert_eq!(lines[2], "\u{1}条", "色条行原样");
        // 空行保持真空行。
        assert_eq!(lines[3], "", "空行保持");
        assert_eq!(lines[4], "尾");
        // 两行文本 → 每行原样。
        assert_eq!(indent_output("a\nb", 80, ""), "a\nb");
        // 标记不会残留。
        assert!(!indent_output(&raw, 80, "").contains(TOOL_MARK));
    }

    /// 组帧：活动区正文原样（无 timeline 前缀）；工具块行去标记后原样。
    #[test]
    fn tui5_frame_indents_body_but_not_tool_block() {
        let body_ctx = ctx("正文一\n正文二", 40, 24);
        let f = build_frame(&body_ctx);
        let lines: Vec<&str> = f.split("\r\n").collect();
        let body: Vec<&&str> = lines
            .iter()
            .filter(|l| l.contains("正文一") || l.contains("正文二"))
            .collect();
        assert_eq!(body.len(), 2, "两行正文：{lines:?}");
        // 正文行无 timeline 前缀（直接以内容开头）。
        assert!(body[0].starts_with("正文一"), "{:?}", body[0]);
        assert!(body[1].starts_with("正文二"), "{:?}", body[1]);
        // 工具块行（带标记）在帧里既无标记也无 timeline 前缀。
        let tool = format!("{TOOL_MARK}\u{1b}[48;2;1;2;3m 工具行");
        let mut tool_ctx = ctx("", 40, 24);
        tool_ctx.text = &tool;
        let f2 = build_frame(&tool_ctx);
        assert!(f2.contains("\u{1b}[48;2;1;2;3m 工具行"), "{f2:?}");
        assert!(!f2.contains(TOOL_MARK), "标记不得进帧");
    }
}

#[cfg(test)]
mod footer_tests {
    use super::*;

    /// 与 `frame_tests::ctx` 同形的最小帧上下文（footer 测试自备，避免跨模块取私有 helper）。
    pub(super) fn ctx(text: &str, width: usize, height: usize) -> FrameCtx<'_> {
        FrameCtx {
            text,
            state: TuiState::Idle,
            line: "",
            queued: None,
            usage: Some((291, 1000)),
            usage_tokens: (0, 0),
            usage_cache_tokens: (0, 0),
            usage_cost: None,
            home: Some("~"),
            git_branch: Some("main"),
            session_name: None,
            thinking: Some("high"),
            current_tool: None,
            skill_count: 0,
            nodes_progress: None,
            cwd: "~/soxbot",
            provider_model: "jingyuan/glm-5.3",
            intent_model: None,
            spinner_tick: 0,
            cursor_pos: None,
            completion: CompletionView::default(),
            colors: Default::default(),
            status_area: None,
            activity_hint: None,
            approval: None,
            warnings: &[],
        warning_selected: None,
        events: &[],
            width,
            height,
        }
    }

    /// #136 TUI-2：`format_tokens` 逐值锚定 pi `formatTokens`（金标由 node 现算得出，
    /// 含 1000/10k/1M/10M 四个阶跃与 9.95k 这类「浮点表示不稳」的边界）。
    #[test]
    fn tui2_format_tokens_matches_pi() {
        let golden: [(u64, &str); 19] = [
            (0, "0"),
            (1, "1"),
            (999, "999"),
            (1000, "1.0k"),
            (1050, "1.1k"),
            (1550, "1.6k"),
            (9949, "9.9k"),
            (9950, "9.9k"),
            (10_000, "10k"),
            (10_500, "11k"),
            (99_999, "100k"),
            (125_000, "125k"),
            (999_999, "1000k"),
            (1_000_000, "1.0M"),
            (1_050_000, "1.1M"),
            (9_950_000, "9.9M"),
            (10_000_000, "10M"),
            (15_000_000, "15M"),
            (123_456_789, "123M"),
        ];
        for (n, want) in golden {
            assert_eq!(format_tokens(n), want, "format_tokens({n})");
        }
    }

    /// #136 TUI-2：`~` 缩写**判前缀**（pi 口径）——`/home/ux` 不得被缩成 `~x`
    ///（旧口径 `replacen(home, "~")` 是子串替换，会在这里出错）。
    #[test]
    fn tui2_cwd_abbrev_judges_prefix_not_substring() {
        assert_eq!(
            format_cwd_for_footer("/home/u/proj", Some("/home/u")),
            "~/proj"
        );
        assert_eq!(format_cwd_for_footer("/home/u", Some("/home/u")), "~");
        assert_eq!(
            format_cwd_for_footer("/home/ux/x", Some("/home/u")),
            "/home/ux/x",
            "同前缀但不同目录 ⇒ 不缩写"
        );
        assert_eq!(
            format_cwd_for_footer("/other/x", Some("/home/u")),
            "/other/x"
        );
        assert_eq!(format_cwd_for_footer("/w", None), "/w");
        assert_eq!(format_cwd_for_footer("/w", Some("")), "/w");
        let cwd = ctx("", 80, 24);
        assert_eq!(format_cwd_for_footer(cwd.cwd, cwd.home), "~/soxbot");
    }

    /// #136 TUI-2：第一行 `cwd (分支) • 会话名`——缺段即省（不显示空括号/空点号）。
    #[test]
    fn tui2_pwd_line_omits_missing_parts() {
        assert_eq!(
            footer_pwd_line("~/p", Some("main"), Some("s1")),
            "~/p (main) • s1"
        );
        assert_eq!(footer_pwd_line("~/p", None, None), "~/p");
        assert_eq!(footer_pwd_line("~/p", Some(""), Some("")), "~/p");
        assert_eq!(footer_pwd_line("~/p", Some("main"), None), "~/p (main)");
        assert_eq!(footer_pwd_line("~/p", None, Some("s1")), "~/p • s1");
    }

    /// #136 TUI-2：第二行布局——右对齐、阈值着色、`↑↓` **仅在有真值**时出现
    ///（本仓无缓存/计费数据源 ⇒ `R/W/CH/$/(auto)` 一律不显示：**不造数**）。
    #[test]
    fn tui2_stats_line_layout_colors_and_no_fabrication() {
        let c = StatusColors {
            dim: Some("2".to_string()),
            warn: Some("1;33".to_string()),
            err: Some("1;31".to_string()),
            ..Default::default()
        };
        let l = footer_stats_line(
            Some((116_600, 200_000)),
            (0, 0),
            "glm-5.3",
            None,
            Some("high"),
            None,
            60,
            &c,
        );
        assert!(l.contains("58.3%/200k"), "{l:?}");
        assert!(
            !l.contains('↑') && !l.contains('↓'),
            "无真值不得显示计数段：{l:?}"
        );
        assert!(
            !l.contains(" (auto)"),
            "本仓无自动压缩 ⇒ 不得显示 (auto)：{l:?}"
        );
        assert!(l.contains("glm-5.3 • high"), "{l:?}");
        assert_eq!(visible_cols(&l), 60, "右段右对齐到整宽：{l:?}");

        let l2 = footer_stats_line(None, (1_234, 5_678), "m", None, None, None, 40, &c);
        assert!(
            l2.contains("↑1.2k") && l2.contains("↓5.7k"),
            "pi 顺序 ↑ 前 ↓ 后：{l2:?}"
        );
        assert!(
            l2.contains("?/—"),
            "窗口未知 ⇒ 明示未知（不编数字）：{l2:?}"
        );
        assert!(!l2.contains('•'), "模型不支持推理 ⇒ 无档位段：{l2:?}");

        let l3 = footer_stats_line(None, (0, 0), "m", None, Some("off"), None, 40, &c);
        assert!(
            l3.contains("m • thinking off"),
            "pi 口径 off 写作 thinking off：{l3:?}"
        );

        let warn = footer_stats_line(
            Some((80_000, 100_000)),
            (0, 0),
            "m",
            None,
            None,
            None,
            40,
            &c,
        );
        assert!(warn.contains("1;33"), ">70% ⇒ warning：{warn:?}");
        let err = footer_stats_line(
            Some((95_000, 100_000)),
            (0, 0),
            "m",
            None,
            None,
            None,
            40,
            &c,
        );
        assert!(err.contains("1;31"), ">90% ⇒ error：{err:?}");
        let plain = footer_stats_line(
            Some((10_000, 100_000)),
            (0, 0),
            "m",
            None,
            None,
            None,
            40,
            &c,
        );
        assert!(
            !plain.contains("1;33") && !plain.contains("1;31"),
            "{plain:?}"
        );

        let narrow = footer_stats_line(
            Some((10_000, 100_000)),
            (0, 0),
            "m",
            None,
            Some("xhigh"),
            None,
            20,
            &c,
        );
        assert!(visible_cols(&narrow) <= 20, "窄屏不得溢出：{narrow:?}");
        let too_left = footer_stats_line(
            Some((10_000, 100_000)),
            (0, 0),
            "m",
            None,
            None,
            None,
            3,
            &c,
        );
        assert!(
            too_left.ends_with("..."),
            "左侧独宽 ⇒ 截断 + 尾标：{too_left:?}"
        );
    }

    /// #198 T4：成本段两态——有串即显（原样透传，计价在 cli 侧）；None ⇒ 整段省略。
    #[test]
    fn t198_cost_segment_display_and_omit() {
        let c = StatusColors::default();
        let with_cost = footer_stats_line(
            None,
            (1_234, 5_678),
            "m",
            None,
            None,
            Some("$0.089"),
            60,
            &c,
        );
        assert!(with_cost.contains("$0.089"), "{with_cost:?}");
        assert!(
            with_cost.contains("↑1.2k") && with_cost.contains("↓5.7k"),
            "计数段在前、成本段随后：{with_cost:?}"
        );
        // 顺序钉板：↑in ↓out $cost —— 成本段必须在左组末尾（模型段在右）。
        let cost_pos = with_cost.find("$0.089").expect("成本段在");
        let model_pos = with_cost.rfind('m').expect("模型段在");
        assert!(cost_pos < model_pos, "成本段在左组末尾：{with_cost:?}");

        let no_cost = footer_stats_line(None, (1_234, 5_678), "m", None, None, None, 60, &c);
        assert!(
            !no_cost.contains('$'),
            "无价格源 ⇒ 不造数，整段省略：{no_cost:?}"
        );
    }

    /// #218 S1（TC-ISB-1-1）：路由生效 ⇒ 右段 = `裁断 (intent) → 执行`，provider 写全（D2）。
    #[test]
    fn t_isb_s1_shows_when_active() {
        let c = StatusColors::default();
        let l = footer_stats_line(None, (0, 0), "p/m", Some("jev/x"), None, None, 60, &c);
        assert!(
            l.ends_with("jev/x (intent) → p/m"),
            "右段应以裁断段开头、执行模型结尾：{l:?}"
        );
        assert_eq!(visible_cols(&l), 60, "右对齐到整宽：{l:?}");
    }

    /// #218 S1（TC-ISB-1-2）：档位后缀只在执行模型之后出现一次；`off` 写作 `thinking off`。
    #[test]
    fn t_isb_s1_thinking_suffix_after_executor() {
        let c = StatusColors::default();
        let hi = footer_stats_line(
            None,
            (0, 0),
            "p/m",
            Some("jev/x"),
            Some("high"),
            None,
            60,
            &c,
        );
        assert!(hi.ends_with("jev/x (intent) → p/m • high"), "{hi:?}");
        assert_eq!(hi.matches(" • ").count(), 1, "档位段恰一次：{hi:?}");

        let off = footer_stats_line(
            None,
            (0, 0),
            "p/m",
            Some("jev/x"),
            Some("off"),
            None,
            60,
            &c,
        );
        assert!(
            off.ends_with("jev/x (intent) → p/m • thinking off"),
            "{off:?}"
        );

        // 既有钉板测试的右段形态在新前缀下保持不变。
        let legacy = footer_stats_line(
            None,
            (0, 0),
            "glm-5.3",
            Some("jev/x"),
            Some("high"),
            None,
            60,
            &c,
        );
        assert!(legacy.contains("glm-5.3 • high"), "{legacy:?}");
    }

    /// #218 S1（TC-ISB-1-3）：`intent_model=None` ⇒ 右段与引入前**逐字节相同**（三个 thinking 分支）。
    ///
    /// 判据：既不得出现 intent 段的任何字样，右段又必须以引入前的原文结尾
    ///（`m` / `m • thinking off` / `m • <档位>`）——两条合起来即「未多出任何字符」。
    #[test]
    fn t_isb_s1_default_hidden() {
        let c = StatusColors::default();
        for (thinking, legacy_tail) in [
            (None, "m"),
            (Some("off"), "m • thinking off"),
            (Some("high"), "m • high"),
        ] {
            let got = footer_stats_line(None, (0, 0), "m", None, thinking, None, 40, &c);
            assert!(
                !got.contains("(intent)") && !got.contains('→'),
                "thinking={thinking:?} ⇒ 路由未生效不得显示 intent 段：{got:?}"
            );
            assert!(
                got.ends_with(legacy_tail),
                "thinking={thinking:?} ⇒ 右段须与引入前逐字节相同：{got:?}"
            );
            assert_eq!(visible_cols(&got), 40, "右对齐到整宽：{got:?}");
        }
    }

    /// #218 S1（TC-ISB-1-4）：窄屏 ⇒ 走既有 `truncate_cols`，行宽不溢出。
    #[test]
    fn t_isb_s1_narrow_truncates() {
        let c = StatusColors::default();
        let l = footer_stats_line(
            Some((10_000, 100_000)),
            (0, 0),
            "provider/model",
            Some("jingyuan/jev-latest"),
            Some("high"),
            None,
            24,
            &c,
        );
        assert!(visible_cols(&l) <= 24, "窄屏不得溢出：{l:?}");
    }

    /// #218 S3（TC-ISB-3-1）：画廊宽度（80）下的「intent 生效」渲染样例 + 机械锚点。
    ///
    /// 背景：`render_gallery` 的 18 节全部走 `TuiDocument::render_lines`（文档管道），
    /// **不含**统计行 ⇒ 计划 AC-5「若含 stats 行样例则加一帧」的前提不成立，不新增节
    ///（`SECTIONS=18` 被 e2e A1 与单测三处钉死）。此处以固定宽度直出真实
    /// `footer_stats_line`，承担同一职责：人眼可读的样例 + `(intent) →` 哨兵。
    ///
    /// 两条路径都钉：① 左右两段能并存时完整显示；② 左段再长一点（叠加成本段）⇒ 右段
    /// 走既有 `truncate_cols`（AC-4 / D3），行宽不溢出——截断是设计行为，不是缺陷。
    #[test]
    fn t_isb_s3_gallery_width_sample() {
        let c = StatusColors::default();
        // 与 `cli::render_gallery::WIDTH` 同值（跨 crate 不可引用；该值由画廊 e2e 钉死）。
        let w = 80usize;
        // ① 完整形态：裁断模型 (intent) → 执行模型 • 档位（provider 写全，D2）。
        let full = footer_stats_line(
            Some((116_600, 200_000)),
            (12_345, 6_789),
            "jingyuan/glm-5.3",
            Some("jingyuan/jev-latest"),
            Some("high"),
            None,
            w,
            &c,
        );
        assert!(
            full.contains("(intent) →"),
            "样例须含 intent 哨兵：{full:?}"
        );
        assert!(
            full.ends_with("jingyuan/jev-latest (intent) → jingyuan/glm-5.3 • high"),
            "provider 写全 + 档位在执行模型之后：{full:?}"
        );
        assert_eq!(visible_cols(&full), w, "右对齐到画廊宽度：{full:?}");
        // ② 超宽：再叠加成本段 ⇒ 右段被截断（档位后缀最先丢失），整行不溢出。
        let over = footer_stats_line(
            Some((116_600, 200_000)),
            (12_345, 6_789),
            "jingyuan/glm-5.3",
            Some("jingyuan/jev-latest"),
            Some("high"),
            Some("$0.089"),
            w,
            &c,
        );
        assert!(visible_cols(&over) <= w, "超宽不得溢出：{over:?}");
        assert!(
            over.contains("jingyuan/jev-latest (intent) →"),
            "截断保右段开头：裁断模型名与 (intent) 哨兵仍在：{over:?}"
        );
        assert!(
            !over.ends_with("• high"),
            "超宽时档位后缀被截去（走既有截断，不换行不溢出）：{over:?}"
        );
    }

    /// #136 TUI-2：帧里 footer 两行**真的在**（且旧的「📁 目录 · 模型」行已退役）。
    #[test]
    fn tui2_frame_contains_footer_two_lines() {
        let f = build_frame(&ctx("流", 80, 24));
        let lines: Vec<&str> = f.split("\r\n").collect();
        // #112-P5b spacer 无条件插入：pending 1 + spacer 1 + 状态区 5 = 7 行。
        assert_eq!(lines.len(), 7, "pending 1 + spacer 1 + 状态区 5：{lines:?}");
        // **TUI-layout M2**（业主 Q2 裁定）：统计行在上、footer（cwd）在下。
        assert!(
            lines[5].contains("jingyuan/glm-5.3 • high"),
            "统计行（模型 • 档位）：{lines:?}"
        );
        assert!(
            lines[6].contains("~/soxbot (main)"),
            "footer cwd：{lines:?}"
        );
        assert!(
            lines[5].contains("29.1%/1.0k"),
            "上下文段（统计行）：{lines:?}"
        );
        assert!(!f.contains("📁"), "旧目录行退役：{f:?}");
    }

    /// **业主 2026-11 澄清**：状态区树（进程管理）**固定在输入框上方**——
    /// 顺序：正文 → spacer → 状态区树 → 上边框 → 输入行 → 下边框 →
    /// events → token 统计行 → footer（最后一行）。
    #[test]
    fn status_tree_above_input_below_events_stats_footer() {
        use crate::status_area::{StatusArea, TaskKind, TaskNode, TaskState};
        let area = StatusArea {
            root_label: None,
            nodes: vec![TaskNode {
                state: TaskState::Running,
                ..TaskNode::new("bash-1", TaskKind::Background, "cargo test")
            }],
            anim_tick: 0,
            ..Default::default()
        };
        let events = vec![(String::new(), "ⓘ Copied 12 chars to clipboard".to_string())];
        let mut c = ctx("流", 80, 24);
        c.status_area = Some(&area);
        c.events = &events;
        let f = build_frame(&c);
        let lines: Vec<&str> = f.split("\r\n").collect();
        // 定位上/下边框（两个纯横线行）。
        let borders: Vec<usize> = lines
            .iter()
            .enumerate()
            .filter(|(_, l)| l.starts_with('─'))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(borders.len(), 2, "上下边框：{lines:?}");
        let (top, bottom) = (borders[0], borders[1]);
        // 树在**上边框之上**：组表头紧邻上边框前两行（组表头 + 节点行各自成行）。
        assert!(
            lines[top - 2].contains(crate::strs::STATUS_GROUP_PROCESS.current()),
            "上边框上方第 2 行 = 状态区组表头：{lines:?}"
        );
        assert!(
            lines[top - 1].contains("cargo test"),
            "紧邻上边框的一行 = 状态区节点行：{lines:?}"
        );
        // 下边框之后只剩三段：events → 统计行 → footer。
        assert!(
            lines[bottom + 1].contains("Copied 12 chars"),
            "下边框下一行 = events：{lines:?}"
        );
        assert!(
            lines[bottom + 2].contains("29.1%/1.0k"),
            "events 之后 = token 统计行：{lines:?}"
        );
        assert!(
            lines[bottom + 3].contains("~/soxbot (main)"),
            "最后一行 = footer cwd：{lines:?}"
        );
        assert_eq!(
            lines.len(),
            bottom + 4,
            "下边框下方恰 3 行（events + 统计 + footer）：{lines:?}"
        );
    }

    /// **TUI-layout M2**：`bg_task_line` 摘要行已退役——帧内不再出现
    /// `⚙ 后台任务：` 摘要文案（信息全在状态区树里）。
    #[test]
    fn m2_bg_summary_line_retired() {
        let f = build_frame(&ctx("流", 80, 24));
        assert!(!f.contains("⚙ 后台任务"), "摘要行退役：{f:?}");
        assert!(!f.contains("Background tasks"), "摘要行退役（en）：{f:?}");
    }

    /// **TUI-layout M4**：正文被挤到 < 保底 4 行 ⇒ 状态区折叠单行摘要
    ///（字形 = `图标 总数 · ◐N …`），树形多行不出现。
    #[test]
    fn m4_body_squeeze_collapses_tree_to_summary() {
        use crate::status_area::{StatusArea, TaskKind, TaskNode, TaskState};
        let mut area = StatusArea::default();
        for i in 0..4 {
            area.nodes.push(TaskNode {
                state: if i == 0 {
                    TaskState::Running
                } else {
                    TaskState::Succeeded
                },
                ..TaskNode::new(format!("t{i}"), TaskKind::Background, format!("task-{i}"))
            });
        }
        // 高度正好让树（5 行）挤掉正文：base4 + spacer1 + tree5 = 10 ⇒ body=4 恰好；
        // 高度 16：base4 + spacer1 + tree5 + events1 = 11 ⇒ body=5 ≥ 4 不折叠；
        // 改 15：body=4 恰好；用 14：body=3 < 4 ⇒ 折叠（但 14 已是小屏！）。
        // 折叠规则覆盖面 = [SMALL_SCREEN_MIN, ...)——用 15 + events 2 行挤：
        // base4+spacer1+tree5+events2=12 ⇒ body=3 < 4 ⇒ 折叠 tree 5→1 ⇒ body=7。
        let events = vec![
            (String::new(), "ⓘ event-a".to_string()),
            (String::new(), "ⓘ event-b".to_string()),
        ];
        let mut c = ctx("", 80, 15);
        c.status_area = Some(&area);
        c.events = &events;
        let f = build_frame(&c);
        let lines: Vec<&str> = f.split("\r\n").collect();
        // 折叠后树区只 1 行：含图标 + 总数 4，不含单个 task label。
        let summary_rows: Vec<&&str> = lines.iter().filter(|l| l.contains("◐1")).collect();
        assert_eq!(summary_rows.len(), 1, "折叠单行恰一：{lines:?}");
        assert!(
            summary_rows[0].contains("4"),
            "总数在摘要里：{summary_rows:?}"
        );
        for i in 0..4 {
            assert!(
                !lines.iter().any(|l| l.contains(&format!("task-{i}"))),
                "树形行不出现：{lines:?}"
            );
        }
    }

    /// **TUI-layout M4**：正文充裕时状态区**保持树形**（折叠不误伤）。
    #[test]
    fn m4_body_plenty_keeps_tree() {
        use crate::status_area::{StatusArea, TaskKind, TaskNode, TaskState};
        let mut area = StatusArea::default();
        area.nodes.push(TaskNode {
            state: TaskState::Running,
            ..TaskNode::new("t0", TaskKind::Background, "visible-task")
        });
        let mut c = ctx("", 80, 24);
        c.status_area = Some(&area);
        let f = build_frame(&c);
        assert!(f.contains("visible-task"), "树形行保留：{f:?}");
        // 不含折叠摘要（总数行）——树形与摘要不并存。
        let lines: Vec<&str> = f.split("\r\n").collect();
        assert!(
            !lines
                .iter()
                .any(|l| l.contains("◐1 · ") || l.trim().ends_with("◐1")),
            "无摘要行：{lines:?}"
        );
    }

    /// **TUI-layout M4**：小屏（< 14 行；`build_frame` 自身 clamp ≥12 ⇒ 覆盖
    /// 12/13 行极小终端）⇒ 状态树/events/hint 全让位，只留统计行 + 输入框
    /// + footer（+ 正文）。
    #[test]
    fn m4_small_screen_drops_aux_areas() {
        use crate::status_area::{StatusArea, TaskKind, TaskNode};
        let mut area = StatusArea::default();
        area.nodes
            .push(TaskNode::new("t0", TaskKind::Background, "tiny-task"));
        let events = vec![(String::new(), "ⓘ ev".to_string())];
        let mut c = ctx("line1", 80, 13);
        c.status_area = Some(&area);
        c.events = &events;
        c.activity_hint = Some("hint-row");
        let f = build_frame(&c);
        assert!(!f.contains("tiny-task"), "树让位：{f:?}");
        assert!(!f.contains("ev"), "events 让位：{f:?}");
        assert!(!f.contains("hint-row"), "hint 让位：{f:?}");
        assert!(f.contains("29.1%/1.0k"), "统计行保留：{f:?}");
        assert!(f.contains("~/soxbot (main)"), "footer 保留：{f:?}");
        assert!(f.contains("line1"), "正文保留：{f:?}");
    }

    /// **TUI-layout M4**：空树折叠不出摘要行（collapse_summary None ⇒ 不占行）。
    #[test]
    fn m4_collapse_summary_none_when_empty() {
        use crate::status_area::StatusArea;
        let area = StatusArea::default();
        assert!(area.collapse_summary().is_none());
    }

    /// **TUI-layout M2**：reserved 基数口径——统计行与 footer 均在输入框下方，
    /// 4 行基数（上边框 1 + 下边框 1 + 统计 1 + footer 1）钉死。
    #[test]
    fn m2_base_lines_unchanged_at_four() {
        assert_eq!(crate::layout::FRAME_BASE_LINES, 4);
        // 无 pending / 无状态区 / 无 events ⇒ spacer 1 + 基数 4 + 1 行
        //（空内容时 body_lines 保底 1，但无 pending 行可画 ⇒ 实际为
        // spacer + 上边框 + 输入 + 下边框 + 统计 + footer = 6）。
        let f = build_frame(&ctx("", 80, 24));
        assert_eq!(f.split("\r\n").count(), 6, "空内容 6 行：{f:?}");
    }
}

#[cfg(test)]
mod tui3_border_tests {
    use super::frame_tests::ctx;
    use super::*;

    fn colors() -> StatusColors {
        StatusColors {
            border: Some("34".to_string()),
            label: Some("32".to_string()),
            value: Some("37".to_string()),
            state: Some("31".to_string()),
            warn: None,
            dim: None,
            err: None,
            timeline: None,
            info: None,
            ok: None,
            hot: None,
        }
    }

    /// pi `CustomEditor.renderTopBorder`：运行态嵌 `── {spinner} {状态} ────`；宽度恒等于 width。
    #[test]
    fn tui3_busy_border_embeds_status_and_keeps_width() {
        let c = colors();
        let line = top_border_line(40, Some("⠋ 思考中"), "⠋", 0, &c);
        assert!(line.starts_with("\u{1b}[34m── "), "{line:?}");
        assert!(line.contains("⠋ 思考中"), "{line:?}");
        assert_eq!(visible_cols(&line), 40, "{line:?}");
        // 状态段由**调用方**着色（本函数只负责嵌入与宽度），故此处状态未被 paint。
        assert!(!line.contains("\u{1b}[32m"), "本函数不重复着色：{line:?}");
    }

    /// 空闲态（pi：无 working 指示 ⇒ 回落 `super.renderTopBorder`）= 纯横线。
    #[test]
    fn tui3_idle_border_is_plain() {
        let c = colors();
        let line = top_border_line(20, None, "", 0, &c);
        assert_eq!(visible_cols(&line), 20);
        assert!(!line.contains("more") && !line.contains("待命"), "{line:?}");
        assert!(line.contains('─'), "{line:?}");
    }

    /// 裁剪（hidden>0）⇒ `↑ N more` 居中嵌入（pi `createScrollBorder`），不溢出。
    #[test]
    fn tui3_hidden_shows_centered_more_label() {
        let c = colors();
        let line = top_border_line(40, None, "", 7, &c);
        assert!(line.contains(" ↑ 7 more "), "{line:?}");
        assert_eq!(visible_cols(&line), 40, "{line:?}");
        let stripped = line.replace("\u{1b}[34m", "");
        assert!(stripped.starts_with(&"─".repeat(15)), "标签居中：{line:?}");
    }

    /// pi 降级链：状态段太长 ⇒ 让位给 `↑ N more`（状态降级为**只用 spinner**）。
    #[test]
    fn tui3_long_status_downgrades_to_spinner_for_overflow_label() {
        let c = colors();
        let long = format!("⠋ 思考中{}", "· 很长的段".repeat(3));
        let line = top_border_line(40, Some(&long), "⠋", 3, &c);
        assert!(line.contains("↑ 3 more"), "溢出标签优先：{line:?}");
        assert!(line.contains("⠋"), "降级后仍显示 spinner：{line:?}");
        assert!(!line.contains("思考中"), "长状态被降级掉：{line:?}");
        assert_eq!(visible_cols(&line), 40, "{line:?}");
    }

    /// 极窄宽度四级兜底：**任何宽度/状态/裁剪组合都不得溢出**（帧完整性红线）。
    #[test]
    fn tui3_narrow_widths_never_overflow() {
        let c = colors();
        for w in [1usize, 3, 5, 6, 8, 12, 20] {
            for (st, sp) in [
                (Some("⠋ 思考中"), "⠋"),
                (None, ""),
                (Some("⠋"), "⠋"),
                (Some(""), "⠋"),
            ] {
                for h in [0usize, 1, 99] {
                    let line = top_border_line(w, st, sp, h, &c);
                    assert!(
                        visible_cols(&line) <= w,
                        "w={w} st={st:?} h={h} 溢出：{line:?}"
                    );
                }
            }
        }
        // w<=5：状态段放不下 ⇒ 纯横线（pi：statusWidth==0 ⇒ 回落 super）。
        let tiny = top_border_line(5, Some("⠋ 很长的状态"), "⠋", 0, &c);
        assert!(!tiny.contains(' '), "无状态段：{tiny:?}");
    }

    /// 帧集成：运行态帧的上边框含 spinner + 状态；底部恰好 5 行（pi 五行形态）。
    #[test]
    fn tui3_frame_top_border_carries_live_status() {
        let _lock = crate::strs::test_lock_lang();
        let mut ctx = ctx("", 80, 24);
        ctx.state = TuiState::Thinking;
        ctx.spinner_tick = 2;
        ctx.colors = colors();
        let f = build_frame(&ctx);
        let lines: Vec<&str> = f.split("\r\n").collect();
        // #112-P5b spacer 无条件插入：spacer 1 + 状态区 5 = 6 行。
        assert_eq!(lines.len(), 6, "无 pending ⇒ spacer 1 + 5 行：{lines:?}");
        assert!(
            lines[1].contains("⠹"),
            "帧第二行 = 上边框（含 spinner）：{lines:?}"
        );
        assert!(lines[1].contains("思考中"), "{lines:?}");
        assert!(
            lines[1].contains("\u{1b}[32m"),
            "状态段 label 色：{lines:?}"
        );
        assert!(
            lines[1].starts_with("\u{1b}[34m── "),
            "边框色（pi borderColor）：{lines:?}"
        );
        assert!(lines[2].starts_with("> "), "第三行 = 输入：{lines:?}");
        assert!(
            lines[3].contains('─') && !lines[3].contains("思考中"),
            "第四行 = 下边框"
        );
        assert!(lines[3].contains("\u{1b}[34m"), "下边框同色：{lines:?}");
    }

    /// 顶/底边框宽度一致（右留 1 列同口径）：否则顶线比底线长一列（业主实测）。
    #[test]
    fn frame_top_and_bottom_border_same_visible_width() {
        let f = build_frame(&ctx("", 80, 24));
        let lines: Vec<&str> = f.split("\r\n").collect();
        let top = lines.iter().find(|l| l.contains('─')).expect("上边框存在");
        // 下边框 = 倒数第 3 行（footer 2 行之前）；直接按位置取更稳。
        let bottom = &lines[lines.len() - 3];
        assert_eq!(
            visible_cols(top),
            visible_cols(bottom),
            "顶/底边框可见宽度必须相等：top={top:?} bottom={bottom:?}"
        );
        assert_eq!(
            visible_cols(bottom),
            79,
            "下边框 = width-1（右留 1 列）：{bottom:?}"
        );
    }

    /// #156：多行输入行渲染——首行 `> `，续行 `  `（两空格对齐）。
    #[test]
    fn build_frame_multiline_input() {
        let mut ctx = ctx("", 40, 20);
        ctx.line = "第一行\n第二行";
        ctx.colors = colors();
        let frame = build_frame(&ctx);
        let rows: Vec<&str> = frame.split("\r\n").collect();
        // 首行 `> 第一行`
        assert!(
            rows.iter().any(|r| r.starts_with("> 第一行")),
            "首行有 > 前缀：{rows:?}"
        );
        // 续行 `  第二行`（两空格）
        assert!(
            rows.iter().any(|r| r.starts_with("  第二行")),
            "续行有两空格前缀：{rows:?}"
        );
    }

    /// #156：多行输入光标定位——光标在续行时正确定位到续行。
    #[test]
    fn frame_input_cursor_multiline() {
        let mut ctx = ctx("", 40, 20);
        ctx.line = "aa\nbb";
        // 光标在第二行的第一个 'b' 之后（pos = 4 = "aa\nb".len()）
        ctx.cursor_pos = Some(4);
        ctx.colors = colors();
        let frame = build_frame(&ctx);
        let (col, row) = frame_input_cursor(&ctx, &frame).expect("光标定位");
        let rows: Vec<&str> = frame.split("\r\n").collect();
        let target_line = rows[row as usize];
        // 光标应在续行（`  bb` 的第一个 b 之后 = prefix 2 + 'b' 1 = col 3）
        assert!(target_line.starts_with("  bb"), "光标在续行：{target_line}");
        assert_eq!(col, 3, "光标列 = prefix(2) + 'b'(1) = 3");
    }

    /// #156：单行输入零回归——reserved 仍 = 5（4 + 1），光标定位不变。
    #[test]
    fn build_frame_single_line_input_zero_regression() {
        let mut ctx = ctx("", 80, 24);
        ctx.line = "hello";
        ctx.colors = colors();
        let frame = build_frame(&ctx);
        let rows: Vec<&str> = frame.split("\r\n").collect();
        // #112-P5b spacer 无条件插入：spacer 1 + 状态区 5 = 6 行。
        assert_eq!(rows.len(), 6, "单行 ⇒ spacer 1 + 5 行：{rows:?}");
        assert!(rows.iter().any(|r| r.starts_with("> hello")), "首行 hello");
        // 光标定位在首行
        ctx.cursor_pos = Some(5);
        let (col, _) = frame_input_cursor(&ctx, &frame).expect("光标");
        assert_eq!(col, 7, "光标列 = prefix(2) + hello(5) = 7");
    }

    /// #112-P7：超宽输入行软折行——不再截断丢字。
    #[test]
    fn build_frame_wraps_long_input() {
        let mut ctx = ctx("", 40, 12);
        // 40 宽屏 ⇒ width=40, input_avail=37。41 ASCII 字符应折成 37+4 两行。
        ctx.line = "abcdefghijklmnopqrstuvwxyz0123456789abcde"; // 41 chars
        ctx.colors = colors();
        let frame = build_frame(&ctx);
        let rows: Vec<&str> = frame.split("\r\n").collect();
        // 首行 `> ` + 前 37 字符
        assert!(
            rows.iter()
                .any(|r| r.starts_with("> abcdefghijklmnopqrstuvwxyz0123456789a")),
            "首行含前 37 字符：{rows:?}"
        );
        // 续行 `  ` + 剩余 4 字符（折行续行用两空格前缀）
        assert!(
            rows.iter().any(|r| r.starts_with("  bcde")),
            "续行含溢出字符（两空格前缀）：{rows:?}"
        );
    }

    /// #112-P7：超宽输入行折行后光标定位正确。
    #[test]
    fn frame_input_cursor_wrapped_line() {
        let mut ctx = ctx("", 40, 12);
        // 41 ASCII 字符，input_avail=37 ⇒ 折成 37+4。
        let text = "abcdefghijklmnopqrstuvwxyz0123456789abcde"; // 41 chars
        ctx.line = text;
        ctx.colors = colors();
        let frame = build_frame(&ctx);
        let rows: Vec<&str> = frame.split("\r\n").collect();

        // 光标在第 41 字符之后（pos = 41 = 行尾）⇒ 续行第 4 字符之后
        ctx.cursor_pos = Some(41);
        let (col, row) = frame_input_cursor(&ctx, &frame).expect("光标定位");
        let target_line = rows[row as usize];
        // 续行 `  bcde`，光标在 'e' 之后 = prefix(2) + 4 = col 6
        assert!(
            target_line.starts_with("  bcde"),
            "光标在折行续行：{target_line}"
        );
        assert_eq!(col, 6, "光标列 = prefix(2) + bcde(4) = 6");

        // 光标在首折行末尾（pos = 37）⇒ 续行行首
        ctx.cursor_pos = Some(37);
        let (col2, row2) = frame_input_cursor(&ctx, &frame).expect("光标定位");
        assert_eq!(col2, 2, "光标列 = prefix(2) + 0 = 2（续行行首）");
        let target2 = rows[row2 as usize];
        assert!(target2.starts_with("  bcde"), "光标在续行行首：{target2}");
    }

    /// #112-P7：CJK 输入行折行不劈字。
    #[test]
    fn build_frame_wraps_cjk_input_no_split() {
        let mut ctx = ctx("", 40, 12);
        // 40 宽屏 ⇒ input_avail=37。19 CJK = 38 列 > 37 ⇒ 折成 18+1。
        ctx.line = "一二三四五六七八九十一二三四五六七八九"; // 19 CJK
        ctx.colors = colors();
        let frame = build_frame(&ctx);
        let rows: Vec<&str> = frame.split("\r\n").collect();
        // 首行 `> ` + 前 18 CJK（36 列 ≤ 37）
        assert!(
            rows.iter()
                .any(|r| r.starts_with("> 一二三四五六七八九十一二三四五六七八")),
            "首行含前 18 CJK 不劈字：{rows:?}"
        );
        // 续行 `  ` + 第 19 字
        assert!(
            rows.iter().any(|r| r.starts_with("  九")),
            "续行含第 19 字：{rows:?}"
        );
    }
}

#[cfg(test)]
mod approval_panel_tests {
    use super::*;

    fn panel_ctx<'a>(p: &'a ApprovalPanel<'a>, width: usize, height: usize) -> FrameCtx<'a> {
        FrameCtx {
            text: "some transcript",
            state: TuiState::Tool,
            line: "",
            queued: None,
            usage: None,
            usage_tokens: (0, 0),
            usage_cache_tokens: (0, 0),
            usage_cost: None,
            home: None,
            git_branch: None,
            session_name: None,
            thinking: None,
            current_tool: Some("bash"),
            skill_count: 0,
            nodes_progress: None,
            cwd: "~/w",
            provider_model: "p/m",
            intent_model: None,
            spinner_tick: 0,
            cursor_pos: None,
            completion: CompletionView::default(),
            colors: StatusColors::default(),
            status_area: None,
            activity_hint: None,
            approval: Some(p),
            warnings: &[],
        warning_selected: None,
        events: &[],
            width,
            height,
        }
    }

    /// 业主需求（2026-12）：审批面板必须画在**输入框上方**。
    ///
    /// 判据：面板的按钮行出现在输入框上边框（`────`）**之前**（行号更小）。
    #[test]
    fn approval_panel_renders_above_the_input_box() {
        let p = ApprovalPanel {
            command: "rm -rf /tmp/x",
            note: None,
            title: "⚠ this bash command needs your approval",
            colors: ApprovalColors::default(),
        };
        let frame = build_frame(&panel_ctx(&p, 100, 30));
        let rows: Vec<&str> = frame.split("\r\n").collect();
        let btn = rows
            .iter()
            .position(|r| r.contains("[ y ]"))
            .expect("面板按钮行应出现在帧里");
        // 输入框上边框 = 第一行只由 ─ 组成（且够长）的行。
        let border = rows
            .iter()
            .position(|r| {
                let t = r.trim_end();
                t.len() > 10 && t.chars().all(|c| c == '─')
            })
            .expect("应有输入框横线");
        assert!(btn < border, "按钮行({btn})必须在上边框({border})之前");
        assert!(frame.contains("rm -rf /tmp/x"), "命令原文应在面板里");
    }

    /// 有 note 时多占一行，且 note 也在上边框之上。
    #[test]
    fn approval_panel_note_adds_a_row_above_border() {
        let p = ApprovalPanel {
            command: "echo $(rm -rf /)",
            note: Some("命令替换体内含难逆操作"),
            title: "⚠ this bash command needs your approval",
            colors: ApprovalColors::default(),
        };
        let frame = build_frame(&panel_ctx(&p, 100, 30));
        let rows: Vec<&str> = frame.split("\r\n").collect();
        let note_row = rows
            .iter()
            .position(|r| r.contains("命令替换体内含难逆操作"))
            .expect("note 行应出现");
        let border = rows
            .iter()
            .position(|r| {
                let t = r.trim_end();
                t.len() > 10 && t.chars().all(|c| c == '─')
            })
            .expect("应有输入框横线");
        assert!(
            note_row < border,
            "note({note_row})须在上边框({border})之前"
        );
        assert_eq!(
            approval_panel_lines(Some(&p), 100),
            2 + 1 + 1,
            "标题 + 命令 + note + 1 行按钮"
        );
    }

    /// 没有审批请求 ⇒ 面板不占行（帧与旧行为一致，不凭空多出空行）。
    #[test]
    fn no_approval_panel_means_no_extra_rows() {
        let p = ApprovalPanel {
            command: "ls",
            note: None,
            title: "⚠ this bash command needs your approval",
            colors: ApprovalColors::default(),
        };
        let with = build_frame(&panel_ctx(&p, 100, 30)).split("\r\n").count();
        let mut c = panel_ctx(&p, 100, 30);
        c.approval = None;
        let without = build_frame(&c).split("\r\n").count();
        assert!(
            with > without,
            "有面板({with} 行)应比无面板({without} 行)多出面板行"
        );
        assert_eq!(approval_panel_lines(None, 100), 0);
    }

    /// 小屏（< SMALL_SCREEN_MIN）时面板让位（正文与输入是底线功能）。
    #[test]
    fn approval_panel_yields_on_small_screen() {
        let p = ApprovalPanel {
            command: "ls",
            note: None,
            title: "⚠ this bash command needs your approval",
            colors: ApprovalColors::default(),
        };
        let frame = build_frame(&panel_ctx(&p, 100, 13)); // < 14
        assert!(
            !frame.contains("[ y ]"),
            "小屏不应画面板（M4 让位口径）: {frame}"
        );
    }
}
