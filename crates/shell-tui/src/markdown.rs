//! Markdown → ANSI 渲染（#112-P6c，纯逻辑无 IO；对话高频面最小完备集）。
//!
//! 设计口径：
//! - **无新依赖**：手写块级解析（标题/列表/引用/代码围栏/表格最小/分段）+ 行内
//!   span（`**粗**` `*斜*` `` `码` ``，转义 `\*` 支持）——对话流的高频结构全覆盖，
//!   低频结构（嵌套列表/脚注/LaTeX）降级为普通段落（诚实降级，不吞内容）。
//! - **通用 ANSI 属性**（1 粗/3 斜/7 反显 + muted 用 2 暗色）不属角色色系统，
//!   不引入 shell-tui → cli 的反向依赖；标题角色色由 P6d 统一接主题。
//! - **行宽**：SGR 感知硬换行（复用 render::visible_cols/truncate_cols 语义），
//!   CJK 不劈字。
//! - **流式口径**：完整行块落盘时渲染（commit 前）；流中未完行仍纯文本尾随
//!   （零闪烁；增量重渲染 P6c-2 另波）。

use unicode_width::UnicodeWidthChar as _;

/// 行内 span（SGR 参数串 + 文本）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    /// SGR 参数（如 "1" 粗、"3" 斜、"7" 反显、"" 纯文本）。
    pub sgr: String,
    pub text: String,
}

impl Span {
    /// 便捷构造（`&'static str` 参数；P6j 起 sgr 可为运行时主题色）。
    #[must_use]
    pub fn new(sgr: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            sgr: sgr.into(),
            text: text.into(),
        }
    }
}

/// 语法着色配色（#112-P6l）：由 cli 侧从当前主题注入，shell-tui 只消费。
///
/// 字段为**完整 SGR 参数串**（如 `38;2;167;152;215`）；空串 = 不加码（降级）。
/// 默认全空 ⇒ 与 P6c 行为等价（纯属性渲染，测试与降级路径零回退）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyntaxColors {
    /// 行内码前景（pi `mdCode`）。
    pub code: String,
    /// 行内码底色（pi **无**此角色——本仓自有，见 ADR-023 D-4）。
    pub code_bg: String,
    /// 代码块内容（pi `mdCodeBlock`）。
    pub code_block: String,
    /// 代码块左边框（pi `mdCodeBlockBorder`）。
    pub code_block_border: String,
    /// 标题/强调（pi `mdHeading`）。
    pub heading: String,
    /// 列表符号（pi `mdListBullet`）。
    pub bullet: String,
    /// 引用内容（pi `mdQuote`）。
    pub quote: String,
    /// 引用左边框（pi `mdQuoteBorder`）。
    pub quote_border: String,
    /// 分隔线（pi `mdHr`）。
    pub hr: String,
    /// 链接文字（pi `mdLink`）。
    pub link: String,
    /// 链接地址（pi `mdLinkUrl`）。
    pub link_url: String,
    /// #161 语法高亮配色（pi `syntax*` token）。
    pub hl_comment: String,
    pub hl_keyword: String,
    pub hl_string: String,
    pub hl_number: String,
    pub hl_function: String,
    pub hl_type: String,
}

impl SyntaxColors {
    /// 该配色是否有效（任一字段非空 ⇒ 启用着色；全空 ⇒ 保持 P6c 纯属性口径）。
    #[must_use]
    pub fn active(&self) -> bool {
        !(self.code.is_empty()
            && self.code_block.is_empty()
            && self.code_block_border.is_empty()
            && self.heading.is_empty()
            && self.bullet.is_empty()
            && self.quote.is_empty()
            && self.quote_border.is_empty()
            && self.hr.is_empty()
            && self.link.is_empty()
            && self.link_url.is_empty())
    }

    /// 取字段（空串不产生码）。
    fn pick<'a>(&'a self, s: &'a str) -> Option<&'a str> {
        if s.is_empty() { None } else { Some(s) }
    }
}

/// 行内解析：`**粗**`→"1"、`*斜*`→"3"、`` `码` ``→"7"；`\*` 转义；
/// 未闭合定界符按字面处理（流式中途诚实降级）。
#[must_use]
pub fn inline_spans(line: &str) -> Vec<Span> {
    let chars: Vec<char> = line.chars().collect();
    let mut spans: Vec<Span> = Vec::new();
    let mut plain = String::new();
    let mut i = 0usize;
    let push_plain = |spans: &mut Vec<Span>, plain: &mut String| {
        if !plain.is_empty() {
            spans.push(Span {
                sgr: String::new(),
                text: std::mem::take(plain),
            });
        }
    };
    while i < chars.len() {
        let c = chars[i];
        // 转义：\* \_ \` 按字面。
        if c == '\\' && i + 1 < chars.len() && matches!(chars[i + 1], '*' | '_' | '`' | '\\') {
            plain.push(chars[i + 1]);
            i += 2;
            continue;
        }
        // 行内码：`…`（内不嵌套）。
        if c == '`'
            && let Some(close) = chars[i + 1..].iter().position(|&x| x == '`')
        {
            let body: String = chars[i + 1..i + 1 + close].iter().collect();
            if !body.is_empty() {
                push_plain(&mut spans, &mut plain);
                spans.push(Span::new("7", body));
                i += close + 2;
                continue;
            }
        }
        // 粗体 **…**。
        if c == '*'
            && i + 1 < chars.len()
            && chars[i + 1] == '*'
            && let Some(close) = find_sub(&chars[i + 2..], "**")
        {
            let body: String = chars[i + 2..i + 2 + close].iter().collect();
            if !body.trim().is_empty() {
                push_plain(&mut spans, &mut plain);
                spans.push(Span::new("1", body));
                i += close + 4;
                continue;
            }
        }
        // 斜体 *…*（非 **）。
        if c == '*'
            && let Some(close) = chars[i + 1..].iter().position(|&x| x == '*')
        {
            let body: String = chars[i + 1..i + 1 + close].iter().collect();
            if !body.trim().is_empty() && !body.contains('*') {
                push_plain(&mut spans, &mut plain);
                spans.push(Span::new("3", body));
                i += close + 2;
                continue;
            }
        }
        plain.push(c);
        i += 1;
    }
    push_plain(&mut spans, &mut plain);
    spans
}

/// 在字符片中找子序列 `"*"`×2 起始位。
fn find_sub(hay: &[char], needle: &str) -> Option<usize> {
    let n: Vec<char> = needle.chars().collect();
    if n.is_empty() || hay.len() < n.len() {
        return None;
    }
    (0..=hay.len() - n.len()).find(|&i| hay[i..i + n.len()] == n[..])
}

/// span 串 → ANSI 行（span 间复位衔接；无 span SGR 纯文本）。
#[must_use]
pub fn spans_to_ansi(spans: &[Span]) -> String {
    let mut out = String::new();
    for sp in spans {
        if sp.sgr.is_empty() {
            out.push_str(&sp.text);
        } else {
            out.push_str(&format!("\u{1b}[{}m{}\u{1b}[0m", sp.sgr, sp.text));
        }
    }
    out
}

/// 行内解析 + 语法着色（#112-P6l）：markdown 属性与主题色**层级叠加**——
/// 粗体 `**x**` ⇒ `1;<heading>`（加粗 + accent 色）、行内码 `` `x` `` ⇒
/// `<code>;<code_bg>`（accent 前景 + 面板底，形成小色块）、斜体 `*x*` ⇒ `3`。
/// 配色全空 ⇒ 退化为 [`inline_spans`] 的纯属性口径（降级零回退）。
#[must_use]
pub fn inline_spans_colored(line: &str, sc: &SyntaxColors) -> Vec<Span> {
    let spans = inline_spans(line);
    if !sc.active() {
        return spans;
    }
    spans
        .into_iter()
        .map(|sp| {
            let sgr = match sp.sgr.as_str() {
                // 粗体：属性 + heading 色。
                "1" => join_sgr(&sp.sgr, sc.pick(&sc.heading)),
                // 斜体：保持属性（不加色，thinking/正文同色阶）。
                "3" => sp.sgr.clone(),
                // 行内码：仅前景色（业主反馈「文字高亮带背景色，不需要」）。
                "7" => match sc.pick(&sc.code) {
                    Some(fg) => fg.to_string(),
                    None => sp.sgr.clone(),
                },
                _ => sp.sgr.clone(),
            };
            Span { sgr, text: sp.text }
        })
        .collect()
}

/// 拼接两段 SGR 参数（任一空则取另一；都不空则 `a;b`）。
fn join_sgr(a: &str, b: Option<&str>) -> String {
    match b {
        Some(b) if !b.is_empty() => {
            if a.is_empty() {
                b.to_string()
            } else {
                format!("{a};{b}")
            }
        }
        _ => a.to_string(),
    }
}

/// SGR 感知硬换行（行宽内尽量填，CJK 不劈字；返回多行）。
#[must_use]
pub fn wrap_ansi(line: &str, width: usize) -> Vec<String> {
    if width == 0 || crate::render::visible_cols(line) <= width {
        return vec![line.to_string()];
    }
    // 逐字符贪心填列；遇转义序列整体跟随（沿用 truncate 的扫描形态）。
    let chars: Vec<char> = line.chars().collect();
    let mut rows: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut cols = 0usize;
    let mut i = 0usize;
    let sgr_param = |c: char| c.is_ascii_digit() || c == ';';
    while i < chars.len() {
        let c = chars[i];
        if c == '\u{1b}' {
            // 序列整体跟随当前行（不劈、不计列）。
            let start = i;
            i += 1;
            if i < chars.len() && chars[i] == '_' {
                i += 1;
                while i < chars.len() && chars[i] != '\u{7}' {
                    i += 1;
                }
                if i < chars.len() {
                    i += 1;
                }
            } else {
                if i < chars.len() && chars[i] == '[' {
                    i += 1;
                }
                while i < chars.len() && sgr_param(chars[i]) {
                    i += 1;
                }
                if i < chars.len() {
                    i += 1;
                }
            }
            cur.extend(&chars[start..i]);
            continue;
        }
        let w = c.width().unwrap_or(1).max(1);
        if cols + w > width {
            rows.push(std::mem::take(&mut cur));
            cols = 0;
        }
        cur.push(c);
        cols += w;
        i += 1;
    }
    if !cur.is_empty() {
        rows.push(cur);
    }
    if rows.is_empty() {
        rows.push(String::new());
    }
    rows
}

/// 块级渲染：markdown 文本 → ANSI 行串（\n 分隔，无尾 \n）。
///
/// 支持：`#`~`###` 标题（粗+缩进层级）、`-`/`*`/`1.` 列表（• / 数字保持）、
/// `>` 引用（│ 前缀暗色）、``` 围栏（│ 前缀暗色）、`|` 表格（保对齐降级）、
/// 空行分段；其余段落行内 span 解析 + 硬换行。
#[must_use]
pub fn render_markdown(text: &str, width: usize) -> String {
    render_markdown_colored(text, width, &SyntaxColors::default())
}

/// 块级渲染（带语法着色，#112-P6l）：markdown 文本 → ANSI 行串（\n 分隔，无尾 \n）。
///
/// 支持：`#`~`###` 标题（heading 色加粗 + 缩进层级）、`-`/`*`/`1.` 列表
/// （bullet 色符号 + 项内行内 span）、`>` 引用（quote 色 │ 前缀）、``` 围栏
/// （quote 色 │ 前缀）、`|` 表格（保对齐降级）、空行分段；其余段落行内 span
/// 解析 + 硬换行。配色全空 ⇒ 与 [`render_markdown`] 等价。
#[must_use]
pub fn render_markdown_colored(text: &str, width: usize, sc: &SyntaxColors) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut in_code = false;
    // **块间距**：结构块后待补空行（见循环头注释；pi `renderToken` 口径）。
    let mut pending_blank = false;
    // 表格行缓冲：连续 `| … |` 行收集后批量渲染（列宽对齐 + 边框）。
    let mut table_rows: Vec<&str> = Vec::new();
    // flush 表格缓冲：把收集到的表格行渲染成对齐表格并推入 out。
    let flush_table = |rows: &mut Vec<&str>, out: &mut Vec<String>| {
        if rows.is_empty() {
            return;
        }
        out.extend(render_table_rows(rows, width, sc));
        rows.clear();
    };
    for line in text.split('\n') {
        let trimmed = line.trim_end();
        // **块间距（pi `renderToken` 口径）**：`heading`/`code`/`blockquote`/`hr` 之后补一个
        // 空行——但「下一个 token 是 `space`」时不补（源文本已有空行 ⇒ 由源承担，不叠双空行）。
        // 逐行渲染的等价实现：结构块后置位 `pending_blank`，遇到下一个非空行时才真正落一行空。
        if !trimmed.is_empty() && pending_blank {
            pending_blank = false;
            if out.last().is_some_and(|l| !l.is_empty()) {
                out.push(String::new());
            }
        }
        // 代码围栏开合（``` 或 ~~~）。
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            flush_table(&mut table_rows, &mut out);
            in_code = !in_code;
            if !in_code {
                pending_blank = true; // pi：闭合围栏后留空行
                continue; // 收尾栏不产出
            }
            out.push(code_prefix_sc("", width, sc));
            continue;
        }
        if in_code {
            out.push(code_prefix_sc(trimmed, width, sc));
            continue;
        }
        if trimmed.is_empty() {
            // 源文本自带空行 ⇒ 它就是 pi 的 `space` token，不需要补（清标志防叠双空行）。
            pending_blank = false;
            // 表格收集中的空行：容忍（LLM 有时在表格行间插空行）。
            if !table_rows.is_empty() {
                continue;
            }
            out.push(String::new());
            continue;
        }
        // 表格行（| … |）：收集到缓冲，遇到非表格行时批量渲染。
        // 必须在所有其他分支之前——否则表格行被 flush 拆散成独立表格。
        if trimmed.starts_with('|') && trimmed.ends_with('|') {
            table_rows.push(trimmed);
            continue;
        }
        // 非表格行：先 flush 残留的表格缓冲。
        if !table_rows.is_empty() {
            flush_table(&mut table_rows, &mut out);
        }
        // 分隔线（#136 TUI-5；必须先于列表判定——`---` 以 `-` 开头）。
        if is_hr(trimmed) {
            out.push(hr_line(width, sc));
            pending_blank = true;
            continue;
        }
        // 标题（pi `renderToken` 的 `heading` 分支）：
        //   H1 = `mdHeading` + **粗 + 下划线**、**无前缀**；
        //   H2 = `mdHeading` + 粗、无前缀；
        //   H3+ = `mdHeading` + 粗 + **保留 `### ` 前缀**（pi：`level >= 3` 才带 `#` 前缀）。
        // 旧实现按层级缩进 1/2/3 空格（本仓自有视觉），与 pi 的 `#` 前缀口径不同。
        if let Some(rest) = trimmed.strip_prefix("### ") {
            out.extend(wrap_ansi(
                &spans_to_ansi(&[Span::new(
                    join_sgr("1", sc.pick(&sc.heading)),
                    format!("### {rest}"),
                )]),
                width,
            ));
            pending_blank = true;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("## ") {
            out.extend(wrap_ansi(
                &spans_to_ansi(&[Span::new(join_sgr("1", sc.pick(&sc.heading)), rest)]),
                width,
            ));
            pending_blank = true;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("# ") {
            out.extend(wrap_ansi(
                &spans_to_ansi(&[Span::new(join_sgr("1;4", sc.pick(&sc.heading)), rest)]),
                width,
            ));
            pending_blank = true;
            continue;
        }
        // 引用（pi：`mdQuote` 色 + **斜体** + `│ ` 边框）。
        if let Some(rest) = trimmed.strip_prefix("> ") {
            for r in wrap_ansi(&dim_prefix_sc(rest, width, sc), width) {
                out.push(r);
            }
            pending_blank = true;
            continue;
        }
        // 无序列表（P6e 补：列表项过行内 span；P6l 补：符号 bullet 色）。
        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            let bullet = match sc.pick(&sc.bullet) {
                Some(c) => format!("\u{1b}[{c}m•\u{1b}[0m"),
                None => "•".to_string(),
            };
            let rendered = format!(
                "{bullet} {}",
                spans_to_ansi(&inline_spans_colored(rest, sc))
            );
            for (ri, r) in wrap_ansi(&rendered, width.saturating_sub(2))
                .into_iter()
                .enumerate()
            {
                out.push(if ri == 0 { r } else { format!("  {r}") });
            }
            continue;
        }
        // 有序列表（保持数字；P6e 补：项过行内 span；P6l 补：序号 bullet 色）。
        let digits: String = trimmed.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() && trimmed[digits.len()..].starts_with(". ") {
            let rest = &trimmed[digits.len() + 2..];
            let num = match sc.pick(&sc.bullet) {
                Some(c) => format!("\u{1b}[{c}m{digits}.\u{1b}[0m"),
                None => format!("{digits}."),
            };
            let rendered = format!("{num} {}", spans_to_ansi(&inline_spans_colored(rest, sc)));
            for (ri, r) in wrap_ansi(&rendered, width.saturating_sub(2))
                .into_iter()
                .enumerate()
            {
                out.push(if ri == 0 {
                    r
                } else {
                    format!("{}  {}", " ".repeat(digits.len() + 1), r)
                });
            }
            continue;
        }
        // 普通段落：链接分段 + 行内 span + 硬换行。
        let ansi = link_aware_ansi(trimmed, sc);
        out.extend(wrap_ansi(&ansi, width));
    }
    // 循环结束：flush 残留表格。
    flush_table(&mut table_rows, &mut out);
    // 去尾空行。
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out.join("\n")
}

/// 行级判定：该行是否 markdown 高频结构（commit 渲染过滤口径——
/// 普通 prose 不重排（防与流式尾随语义打架），仅结构行渲染）。
#[must_use]
pub fn is_markdown_line(line: &str) -> bool {
    let t = line.trim_start();
    is_hr(t)
        || t.starts_with("### ")
        || t.starts_with("## ")
        || t.starts_with("# ")
        || t.starts_with("- ")
        || t.starts_with("* ")
        || t.starts_with("> ")
        || t.starts_with("```")
        || (t.starts_with('|') && t.ends_with('|'))
        || t.chars().take_while(|c| c.is_ascii_digit()).count() > 0
            && t.chars()
                .nth(t.chars().take_while(|c| c.is_ascii_digit()).count())
                == Some('.')
            && t.chars()
                .nth(t.chars().take_while(|c| c.is_ascii_digit()).count() + 1)
                == Some(' ')
}

/// 行内标记检测（P6e 补）：`**…**` 成对或 `` ` `` 出现 ≥2 次非围栏——prose 行
/// 含粗体/行内码时也过渲染（业主实测：普通句里的 ** 字面裸奔）。
#[must_use]
pub fn has_inline_marker(line: &str) -> bool {
    let t = line.trim_start();
    if t.contains('\u{1b}') {
        return false; // 已着色行跳过（同 commit 口径）
    }
    if let Some(i) = t.find("**") {
        return t[i + 2..].contains("**");
    }
    t.matches('`').count() >= 2 && !t.contains("```")
}

fn wrap_if_overwide(line: &str, width: usize) -> Vec<String> {
    if crate::render::visible_cols(line) <= width {
        vec![line.to_string()]
    } else {
        wrap_ansi(line, width)
    }
}

/// 链式剥行首 SGR：返回 (`最后一个非裸复位色码`, 余下正文)。
///
/// 块首行前面可能黏着 `close()` 的 `ESC[0m`（#136 TUI-5 真机实测：
/// 只见裸复位 ⇒ 旧实现把 `0` 记成角色色，块首行整个跳过 markdown 渲染）。
fn split_leading_sgr_chain(line: &str) -> (Option<String>, &str) {
    let mut body = line;
    let mut role: Option<String> = None;
    loop {
        match split_leading_sgr(body) {
            (Some(p), rest) => {
                if p != "0" {
                    role = Some(p.to_string());
                }
                body = rest;
            }
            (None, _) => break,
        }
    }
    (role, body)
}

/// 剥行首角色色码：返回 (色码参数串, 余下正文)。流式块每行自带
/// `ESC[<params>m` 前缀（#112-P6f 行内色态自包含），markdown 渲染前须剥离。
fn split_leading_sgr(line: &str) -> (Option<&str>, &str) {
    let Some(rest) = line.strip_prefix('\u{1b}') else {
        return (None, line);
    };
    let Some(rest) = rest.strip_prefix('[') else {
        return (None, line);
    };
    let Some(mi) = rest.find('m') else {
        return (None, line);
    };
    let params = &rest[..mi];
    if params.is_empty() || !params.chars().all(|c| c.is_ascii_digit() || c == ';') {
        return (None, line);
    }
    (Some(params), &rest[mi + 1..])
}

/// 把角色色码套回 markdown 渲染结果：每个 SGR 段前置 `ESC[<role>;<attr>m`，
/// 段的 `ESC[0m` 复位后补 `ESC[<role>m` 复原角色色（属性不丢、底色不串）。
fn recolor_by_role(role: &str, rendered: &str) -> String {
    // 通式：每个「文本段」前发 `ESC[<role>;<attr>m`（attr 空则仅角色色），
    // 段的复位后补发角色色——纯文本段也获得角色色，属性段与角色色叠加。
    let mut out = format!("\u{1b}[{role}m");
    let mut rest = rendered;
    while let Some(bi) = rest.find('\u{1b}') {
        let (before, from_esc) = rest.split_at(bi);
        if !before.is_empty() {
            out.push_str(before);
        }
        let Some(close) = from_esc.find('m') else {
            out.push_str(from_esc);
            return out;
        };
        let params = &from_esc[2..close];
        let after_open = &from_esc[close + 1..];
        let (seg, tail) = match after_open.find("\u{1b}[0m") {
            Some(ri) => (&after_open[..ri], &after_open[ri + 4..]),
            None => (after_open, ""),
        };
        if params.is_empty() {
            // 裸复位：段文本已含，之后补角色色续接。
            out.push_str(seg);
            out.push_str(&format!("\u{1b}[{role}m"));
        } else {
            out.push_str(&format!(
                "\u{1b}[{role};{params}m{seg}\u{1b}[0m\u{1b}[{role}m"
            ));
        }
        rest = tail;
    }
    out.push_str(rest);
    out
}

/// commit 渲染入口：完整行块逐行判定——结构行与含行内标记的行过
/// render_markdown（保 SGR 前缀衔接），其余普通行原样（流式语义不变）。
/// #112-P6f：剥行首角色色码再渲染、渲染后套回（markdown 属性与角色色叠加，
/// 结构行不再因「带 ESC 即跳过」而丢失渲染）。
#[must_use]
pub fn render_committed_block(block: &str, width: usize) -> String {
    render_committed_block_colored(block, width, &SyntaxColors::default())
}

/// commit 渲染入口（带语法着色，#112-P6l）：完整行块逐行判定——结构行与含行内
/// 标记的行过 [`render_markdown_colored`]（保 SGR 前缀衔接），其余普通行原样
/// （流式语义不变）。#112-P6f：剥行首角色色码再渲染、渲染后套回（markdown 属性与
/// 角色色叠加，结构行不再因「带 ESC 即跳过」而丢失渲染）。配色全空 ⇒ 与
/// [`render_committed_block`] 等价。
#[must_use]
pub fn render_committed_block_colored(block: &str, width: usize, sc: &SyntaxColors) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut role: Option<String> = None;
    // #136 TUI-5：围栏状态**跨行**（旧实现逐行独立渲染 ⇒ 代码块内容不成块、`mdCodeBlock`
    // 永不生效——真机实测暴露）。围栏内逐行过 [`code_prefix_sc`]（内容 mdCodeBlock + 边框
    // mdCodeBlockBorder），围栏行本身仍走 `render_markdown_colored` 产出开场 `│`。
    let mut in_code = false;
    // #161：代码块语言（围栏首行 ``` 后的 token）+ 块注释跨行状态。
    let mut code_lang: String = String::new();
    let mut hl_state = crate::highlight::BlockCommentState::default();
    // 表格行缓冲：连续表格行批量渲染（与 render_markdown_colored 同策略）。
    let mut table_rows: Vec<String> = Vec::new();
    // flush 表格缓冲：把收集到的表格行渲染成对齐表格并推入 out。
    let flush_table = |rows: &mut Vec<String>, out: &mut Vec<String>| {
        if rows.is_empty() {
            return;
        }
        let refs: Vec<&str> = rows.iter().map(|s| s.as_str()).collect();
        out.extend(render_table_rows(&refs, width, sc));
        rows.clear();
    };
    for line in block.split('\n') {
        // 链式剥离前导 SGR（块首行常以 `close()` 的裸复位 `ESC[0m` 开头，其后才是角色色；
        // 旧实现把 `0` 当角色色 ⇒ 首行永远进不了 markdown 分支——真机实测暴露）。
        let (params, body) = split_leading_sgr_chain(line);
        if let Some(p) = params {
            role = Some(p);
        }
        // 行内有非行首色码（工具成败整行等）：原样保真（不重排）。
        if body.contains('\u{1b}') && split_leading_sgr(body).0.is_none() {
            flush_table(&mut table_rows, &mut out);
            out.push(line.to_string());
            continue;
        }
        // 块首的 badge（`▍ ` / `… ` / `✔ ` / `✘ `）不参与结构判定：块首行若是
        // 标题/列表，仍须渲染（真机实测：`▍ ## 示例` 因 badge 前缀被当普通行）。
        let detect = strip_block_badge(body);
        // 表格行（| … |）：收集到缓冲，遇到非表格行时批量渲染。
        // 必须在所有其他分支之前——否则表格行被 flush 拆散。
        let trimmed_detect = detect.trim();
        if trimmed_detect.is_empty() && !table_rows.is_empty() {
            // 表格收集中的空行：容忍（LLM 有时在表格行间插空行）。
            continue;
        }
        if trimmed_detect.starts_with('|') && trimmed_detect.ends_with('|') {
            table_rows.push(trimmed_detect.to_string());
            continue;
        }
        if !table_rows.is_empty() {
            flush_table(&mut table_rows, &mut out);
        }
        let is_fence =
            detect.trim_start().starts_with("```") || detect.trim_start().starts_with("~~~");
        if is_fence {
            in_code = !in_code;
            if !in_code {
                // 收尾栏：重置语言 + 块注释状态。
                code_lang.clear();
                hl_state = crate::highlight::BlockCommentState::default();
                continue;
            }
            // #161：解析围栏语言（``` 后的 token，去掉 ~~~ 变体）。
            code_lang = parse_fence_lang(detect);
            hl_state = crate::highlight::BlockCommentState::default();
            out.extend(
                render_markdown_colored(detect, width, sc)
                    .split('\n')
                    .map(str::to_string),
            );
            continue;
        }
        if in_code {
            let row = code_prefix_highlighted(detect, width, sc, &code_lang, &mut hl_state);
            out.extend(wrap_if_overwide(&row, width));
            continue;
        }
        if is_markdown_line(detect) || has_inline_marker(detect) {
            let rendered = render_markdown_colored(detect, width, sc);
            match role.as_deref() {
                Some(r) => out.push(recolor_by_role(r, &rendered)),
                None => out.push(rendered),
            }
        } else {
            // **兜底分支必须折行**：`is_markdown_line`/`has_inline_marker` 对「前导空格的
            // 普通文本行」均为 false（无结构前缀、无 `**`/反引号）⇒ 走这里。旧实现原样
            // `push` ⇒ 超宽行在 **regular 模式（autowrap 开）由终端自己折行**：行尾多出
            // 换行、内容错位、块间出现幻影行（业主实测「前面有空格的输出 ⇒ 行尾多一个
            // 空格并换行 / 有背景显错位 / 行间有空行」）。行宽已合规时**逐字节保持原样**
            // （不改既有输出）。
            let _ = sc;
            out.extend(wrap_if_overwide(line, width));
        }
    }
    // 循环结束：flush 残留表格。
    flush_table(&mut table_rows, &mut out);
    out.join("\n")
}

/// 剥块首 badge（`▍`/`…`/`✔`/`✘` + 空格）：仅用于**结构判定**，不改写非结构行
///（普通 prose 仍原样保真——badge 在输出里保留）。#136 TUI-5。
fn strip_block_badge(body: &str) -> &str {
    let mut it = body.char_indices();
    let Some((_, c)) = it.next() else {
        return body;
    };
    if !matches!(c, '▍' | '…' | '✔' | '✘' | '•') {
        return body;
    }
    match it.next() {
        Some((i, ' ')) => &body[i + 1..],
        _ => body,
    }
}

/// 渲染 markdown 表格：解析 `|` 分隔行 → 算列宽 → 对齐 → 画边框线。
///
/// 输入 = 连续的 `| a | b |` 行（含分隔行 `| --- | --- |`）。
/// 输出 = 对齐后的表格行列表（不带 `\n` 结尾）。
///
/// 策略：
/// - 第 1 行 = 表头，第 2 行（含 `---`）= 对齐指示（左/中/右），其余 = 数据行。
/// - 每列取最大内容宽度，padding 对齐。
/// - 边框：顶部 `┌─┬─┐`、表头/数据分隔 `├─┼─┤`、底部 `└─┴─┘`；列分隔 `│`。
/// - 配色：边框用 `quote_border`，内容用 `quote`（与代码块/引用同系）。
fn render_table_rows(rows: &[&str], width: usize, sc: &SyntaxColors) -> Vec<String> {
    if rows.is_empty() {
        return Vec::new();
    }
    // 解析每行为单元格（strip 首尾 `|`，按 `|` 分割，trim 空白）。
    let parse_row = |line: &str| -> Vec<String> {
        let inner = line.trim_matches('|');
        inner.split('|').map(|c| c.trim().to_string()).collect()
    };
    // 分离表头、对齐行、数据行。
    let mut parsed: Vec<Vec<String>> = rows.iter().map(|r| parse_row(r)).collect();
    // 对齐行（含 `---`）：提取对齐方向后移除。
    let mut aligns: Vec<char> = Vec::new();
    if parsed.len() >= 2 {
        let second = &parsed[1];
        let is_sep = second.iter().all(|c| {
            let t = c.trim();
            t.is_empty()
                || t.matches('-').count() == t.chars().filter(|&ch| ch == '-' || ch == ':').count()
                    && t.contains('-')
        });
        if is_sep {
            aligns = second
                .iter()
                .map(|c| {
                    let t = c.trim();
                    if t.starts_with(':') && t.ends_with(':') {
                        'c'
                    } else if t.ends_with(':') {
                        'r'
                    } else {
                        'l'
                    }
                })
                .collect();
            parsed.remove(1);
        }
    }
    if parsed.is_empty() {
        return Vec::new();
    }
    let n_cols = parsed.iter().map(|r| r.len()).max().unwrap_or(0);
    if n_cols == 0 {
        return Vec::new();
    }
    // 对齐方向补齐。
    while aligns.len() < n_cols {
        aligns.push('l');
    }
    // 每列最大宽度。
    let mut col_widths = vec![0usize; n_cols];
    for row in &parsed {
        for (i, cell) in row.iter().enumerate() {
            if i < n_cols {
                col_widths[i] = col_widths[i].max(crate::render::visible_cols(cell));
            }
        }
    }
    // 可用宽度限制：表格总宽 = 列宽和 + 边框（n_cols*3+1）；超宽则按比例缩减。
    let avail = width.saturating_sub(1);
    let total: usize = col_widths.iter().sum::<usize>() + n_cols * 3 + 1;
    if total > avail {
        // 缩减：按比例分配，每列至少 3 字符。
        let overhead = n_cols * 3 + 1;
        let content_avail = avail.saturating_sub(overhead);
        let scale = content_avail as f64 / col_widths.iter().sum::<usize>() as f64;
        col_widths = col_widths
            .iter()
            .map(|&w| (w as f64 * scale).round().max(3.0) as usize)
            .collect();
    }
    // padding 函数：按对齐方向补空格。
    let pad_cell = |cell: &str, col_idx: usize| -> String {
        let w = col_widths.get(col_idx).copied().unwrap_or(0);
        let cols = crate::render::visible_cols(cell);
        if cols >= w {
            return crate::render::truncate_cols(cell, w);
        }
        let pad = w - cols;
        match aligns.get(col_idx).copied().unwrap_or('l') {
            'r' => format!("{}{}", " ".repeat(pad), cell),
            'c' => {
                let left = pad / 2;
                let right = pad - left;
                format!("{}{}{}", " ".repeat(left), cell, " ".repeat(right))
            }
            _ => format!("{}{}", cell, " ".repeat(pad)),
        }
    };
    // 边框色 / 内容色。
    let border_sgr = match sc.pick(&sc.quote_border) {
        Some(c) => format!("\u{1b}[{c}m"),
        None => String::new(),
    };
    let body_sgr = match sc.pick(&sc.quote) {
        Some(c) => format!("\u{1b}[{c}m"),
        None => String::new(),
    };
    let paint_border = |s: &str| -> String {
        if border_sgr.is_empty() {
            s.to_string()
        } else {
            format!("{border_sgr}{s}\u{1b}[0m")
        }
    };
    let paint_body = |s: &str| -> String {
        if body_sgr.is_empty() {
            s.to_string()
        } else {
            format!("{body_sgr}{s}\u{1b}[0m")
        }
    };
    // 构造边框行。
    let border_line = |left: &str, mid: &str, right: &str| -> String {
        let mut s = String::from(left);
        for (i, &w) in col_widths.iter().enumerate() {
            if i > 0 {
                s.push_str(mid);
            }
            s.push_str(&"─".repeat(w + 2));
        }
        s.push_str(right);
        paint_border(&s)
    };
    let mut out: Vec<String> = Vec::new();
    // 顶部边框。
    out.push(border_line("┌", "┬", "┐"));
    // 表头（第 0 行）。
    let header = &parsed[0];
    let mut hdr = String::from("│");
    for i in 0..n_cols {
        let cell = header.get(i).map(|s| s.as_str()).unwrap_or("");
        hdr.push_str(&format!(" {} │", pad_cell(cell, i)));
    }
    out.push(paint_body(&hdr));
    // 表头/数据分隔线。
    out.push(border_line("├", "┼", "┤"));
    // 数据行。
    for row in &parsed[1..] {
        let mut line = String::from("│");
        for i in 0..n_cols {
            let cell = row.get(i).map(|s| s.as_str()).unwrap_or("");
            line.push_str(&format!(" {} │", pad_cell(cell, i)));
        }
        out.push(paint_body(&line));
    }
    // 底部边框。
    out.push(border_line("└", "┴", "┘"));
    out
}

/// 暗色前缀行（代码块/引用/表格共用）：│ 前缀 + 暗色整体；带配色时用 quote 色。
/// 引用块前缀：**斜体** + `mdQuote` 色 + `mdQuoteBorder` 边框（pi 口径
/// `theme.quote(theme.italic(text))`）。无 `mdQuote` 色时保持旧口径（`prefix_sc`
/// 的 `2` 降级分支），不给 16 色档强加斜体。
fn dim_prefix_sc(line: &str, width: usize, sc: &SyntaxColors) -> String {
    let body = sc.pick(&sc.quote).map(|c| join_sgr("3", Some(c)));
    prefix_sc(line, width, sc.pick(&sc.quote_border), body.as_deref())
}

/// 代码块前缀（#136 TUI-5）：`│` 用 `mdCodeBlockBorder`，内容用 `mdCodeBlock`
///（pi `mdCodeBlock` 是**绿**、`mdQuote` 是 muted ⇒ 旧实现把代码块当引用上色）。
fn code_prefix_sc(line: &str, width: usize, sc: &SyntaxColors) -> String {
    prefix_sc(
        line,
        width,
        sc.pick(&sc.code_block_border),
        sc.pick(&sc.code_block),
    )
}

/// #161：解析围栏语言（```rust / ```python / ~~~go 等）。
fn parse_fence_lang(fence_line: &str) -> String {
    let trimmed = fence_line.trim_start();
    let after = if let Some(rest) = trimmed.strip_prefix("```") {
        rest
    } else if let Some(rest) = trimmed.strip_prefix("~~~") {
        rest
    } else {
        return String::new();
    };
    // 取首个 token（语言 id），去掉尾部属性（如 ```rust,hl_lines=1）。
    after
        .split(|c: char| c == ',' || c.is_whitespace())
        .find(|s| !s.is_empty())
        .unwrap_or("")
        .to_string()
}

/// #161 代码块高亮前缀：边框色 + 语法高亮内容（+ #160 left=2）。
/// 高亮配色非空且语言已知 ⇒ 逐行 `highlight_line`；否则 fallback 到 [`code_prefix_sc`]。
fn code_prefix_highlighted(
    line: &str,
    width: usize,
    sc: &SyntaxColors,
    lang: &str,
    state: &mut crate::highlight::BlockCommentState,
) -> String {
    let hl = crate::highlight::HighlightColors {
        comment: sc.hl_comment.clone(),
        keyword: sc.hl_keyword.clone(),
        string: sc.hl_string.clone(),
        number: sc.hl_number.clone(),
        function: sc.hl_function.clone(),
        type_: sc.hl_type.clone(),
    };
    if lang.is_empty() || !hl.active() {
        return code_prefix_sc(line, width, sc);
    }
    let border = sc.pick(&sc.code_block_border);
    if line.is_empty() {
        return match border {
            Some(c) => format!("\u{1b}[{c}m│\u{1b}[0m"),
            None => "│".to_string(),
        };
    }
    let bar = match border {
        Some(c) => format!("\u{1b}[{c}m│\u{1b}[0m"),
        None => "│".to_string(),
    };
    let highlighted = crate::highlight::highlight_line(line, lang, &hl, state);
    // #160：代码块 left=2（│ + 2 空格）。
    format!("{bar}  {highlighted}")
}

/// 通用前缀块渲染：边框色 + 内容色（任一缺省 ⇒ 该段退回 dim/裸文本）。
fn prefix_sc(line: &str, width: usize, border: Option<&str>, body: Option<&str>) -> String {
    let _ = width;
    // 降级（两角色都缺 ⇒ 旧口径）：整段 dim，保持 `--no-themes` 与 16 色档观感不变。
    if border.is_none() && body.is_none() {
        return if line.is_empty() {
            "│".to_string()
        } else {
            format!("\u{1b}[2m│ {line}\u{1b}[0m")
        };
    }
    if line.is_empty() {
        // 只画边框（空行也保留竖线，块形不断）。
        return match border {
            Some(c) => format!("\u{1b}[{c}m│\u{1b}[0m"),
            None => "│".to_string(),
        };
    }
    let bar = match border {
        Some(c) => format!("\u{1b}[{c}m│\u{1b}[0m"),
        None => "│".to_string(),
    };
    match body {
        Some(c) => format!("{bar} \u{1b}[{c}m{line}\u{1b}[0m"),
        None => format!("{bar} \u{1b}[2m{line}\u{1b}[0m"),
    }
}

/// 分隔线（`---` / `***` / `___`，≥3 个）：以 `mdHr` 色画满宽横线（#136 TUI-5）。
fn is_hr(line: &str) -> bool {
    let t = line.trim();
    [('-', "---"), ('*', "***"), ('_', "___")]
        .iter()
        .any(|(c, p)| t.starts_with(*p) && t.chars().all(|x| x == *c))
}

/// 分隔线：pi 口径 **封顶 80 列**（`"─".repeat(Math.min(width, 80))`）——非常宽
/// 的终端里满宽横线视觉过重，pi 有意封顶。
fn hr_line(width: usize, sc: &SyntaxColors) -> String {
    let bar = "─".repeat(width.clamp(1, 80));
    match sc.pick(&sc.hr) {
        Some(c) => format!("\u{1b}[{c}m{bar}\u{1b}[0m"),
        None => bar,
    }
}

/// 行内链接分段（#136 TUI-5）：`[文字](地址)` ⇒ 文字用 `mdLink`、地址用
/// `mdLinkUrl`（pi 的 `mdLink`/`mdLinkUrl` 两角色）。
///
/// 语义登记（ADR-023 D-21）：只处理**成对**的 `[..](..)`；未闭合/嵌套按字面，
/// 与流式中途诚实降级一致；被链接切开的粗体/行内码在该段内不再解析（pi 走完整
/// markdown 解析器，本仓是轻量渲染器）。
fn link_aware_ansi(line: &str, sc: &SyntaxColors) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open + 1..].find("](").map(|i| open + 1 + i) else {
            break;
        };
        let Some(end) = rest[close + 2..].find(')').map(|i| close + 2 + i) else {
            break;
        };
        let text = &rest[open + 1..close];
        let url = &rest[close + 2..end];
        out.push_str(&spans_to_ansi(&inline_spans_colored(&rest[..open], sc)));
        out.push_str(&spans_to_ansi(&[Span::new(
            sc.pick(&sc.link).unwrap_or("").to_string(),
            text.to_string(),
        )]));
        out.push('(');
        out.push_str(&spans_to_ansi(&[Span::new(
            sc.pick(&sc.link_url).unwrap_or("").to_string(),
            url.to_string(),
        )]));
        out.push(')');
        rest = &rest[end + 1..];
    }
    out.push_str(&spans_to_ansi(&inline_spans_colored(rest, sc)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 行内 span：粗/斜/码/转义/未闭合降级。

    #[test]
    fn inline_spans_basics() {
        assert_eq!(
            inline_spans("a **b** c"),
            vec![
                Span::new("", "a "),
                Span::new("1", "b"),
                Span::new("", " c"),
            ]
        );
        assert_eq!(inline_spans("*i*")[0], Span::new("3", "i"));
        assert_eq!(inline_spans("`c`")[0], Span::new("7", "c"));
        // 转义字面。
        assert_eq!(inline_spans("\\*not\\*")[0].text, "*not*");
        // 未闭合：字面降级（不吞内容）。
        assert_eq!(inline_spans("**未闭合")[0].text, "**未闭合");
        // 粗体优先于斜体（** 先于 * 命中）。
        assert_eq!(inline_spans("**b** *i*")[0].sgr, "1");
        assert_eq!(inline_spans("**b** *i*")[2].sgr, "3");
    }

    /// spans_to_ansi：SGR 包裹 + 复位；空 SGR 纯文本。
    #[test]
    fn spans_to_ansi_shapes() {
        assert_eq!(spans_to_ansi(&[Span::new("", "a")]), "a");
        assert_eq!(spans_to_ansi(&[Span::new("1", "b")]), "\u{1b}[1mb\u{1b}[0m");
    }

    /// **业主实测对齐**（「怎么都是黑白的」）：已提交块渲染必须把标题/代码块/列表符
    /// 各自的 `md*` 色**留在输出里**——角色色（assistant 正文）不得吃掉它们。
    #[test]
    fn committed_block_keeps_md_colors_under_role_color() {
        let sc = SyntaxColors {
            code: "38;2;167;152;215".into(),
            code_bg: String::new(),
            code_block: "38;2;100;190;150".into(),
            code_block_border: "38;2;157;165;169".into(),
            heading: "38;2;205;154;34".into(),
            bullet: "38;2;167;152;215".into(),
            quote: "38;2;157;165;169".into(),
            quote_border: "38;2;157;165;169".into(),
            hr: "38;2;157;165;169".into(),
            link: "38;2;79;142;179".into(),
            link_url: "38;2;157;165;169".into(),
            hl_comment: String::new(),
            hl_keyword: String::new(),
            hl_string: String::new(),
            hl_number: String::new(),
            hl_function: String::new(),
            hl_type: String::new(),
        };
        // 与业主真实会话同形：角色色开头的 badge + 标题 + 列表 + 代码块 + 引用。
        let block = "\u{1b}[38;2;222;224;225m\u{258d} ## 标题\n\n- 第一项\n- 第二项\n\n```bash\ngit status --short\n```\n\n> 引用一句话。\n";
        let out = render_committed_block_colored(block, 60, &sc);
        assert!(
            out.contains("205;154;34"),
            "标题必须留 mdHeading 黄：{out:?}"
        );
        assert!(
            out.contains("100;190;150"),
            "代码块必须留 mdCodeBlock 绿：{out:?}"
        );
        assert!(
            out.contains("167;152;215"),
            "列表符必须留 mdListBullet 紫：{out:?}"
        );
    }

    /// #112-P6l：语法着色——粗体叠 heading 色、行内码真色块（前景+背景）、
    /// 斜体保持属性、配色全空退化纯属性口径。
    #[test]
    fn inline_spans_colored_layers_attrs_and_theme() {
        let sc = SyntaxColors {
            code: "38;2;167;152;215".into(),
            code_bg: "48;2;30;58;77".into(),
            heading: "38;2;167;152;215".into(),
            bullet: "38;2;104;183;141".into(),
            quote: "38;2;126;136;142".into(),
            ..Default::default()
        };
        // 粗体：属性 1 + heading 色。
        assert_eq!(
            inline_spans_colored("a **b** c", &sc)[1],
            Span::new("1;38;2;167;152;215", "b")
        );
        // 行内码：仅前景色（#167 业主反馈「文字高亮带背景色，不需要」）。
        assert_eq!(
            inline_spans_colored("`x`", &sc)[0],
            Span::new("38;2;167;152;215", "x")
        );
        // 斜体保持属性（不加色）。
        assert_eq!(inline_spans_colored("*i*", &sc)[0], Span::new("3", "i"));
        // 配色全空 ⇒ 与 inline_spans 完全等价（降级零回退）。
        let empty = SyntaxColors::default();
        assert_eq!(
            inline_spans_colored("a **b** `c`", &empty),
            inline_spans("a **b** `c`")
        );
    }

    /// #136 TUI-5：md\* 全角色逐项断言（分隔线/代码块/引用/链接各自颜色，不互相串色）。
    #[test]
    fn tui5_md_roles_per_element() {
        let sc = SyntaxColors {
            heading: "38;2;205;154;34".into(),
            bullet: "38;2;167;152;215".into(),
            quote: "38;2;157;165;169".into(),
            quote_border: "38;2;126;136;142".into(),
            code_block: "38;2;104;183;141".into(),
            code_block_border: "38;2;126;136;142".into(),
            hr: "38;2;126;136;142".into(),
            link: "38;2;105;173;208".into(),
            link_url: "38;2;126;136;142".into(),
            code: "38;2;167;152;215".into(),
            code_bg: "48;2;30;58;77".into(),
            hl_comment: String::new(),
            hl_keyword: String::new(),
            hl_string: String::new(),
            hl_number: String::new(),
            hl_function: String::new(),
            hl_type: String::new(),
        };
        let w = 30;
        // 分隔线：mdHr 色 + 满宽 `─`（`---` 不得被列表判定吞掉）。
        let hr = render_markdown_colored("---", w, &sc);
        assert!(hr.contains("38;2;126;136;142m"), "{hr:?}");
        assert!(
            hr.contains('─') && !hr.contains('•'),
            "分隔线不是列表：{hr:?}"
        );
        assert!(
            is_markdown_line("---") && is_markdown_line("***"),
            "分隔线属结构行"
        );
        // 代码块：内容用 mdCodeBlock（绿）、左边框用 mdCodeBlockBorder —— 与引用（muted）区分。
        let code = render_markdown_colored("```\nlet a = 1;\n```", w, &sc);
        assert!(
            code.contains("38;2;104;183;141mlet a = 1;"),
            "代码块内容取 mdCodeBlock：{code:?}"
        );
        assert!(
            code.contains("38;2;126;136;142m│"),
            "代码块边框取 mdCodeBlockBorder：{code:?}"
        );
        assert!(
            !code.contains("38;2;157;165;169mlet"),
            "内容不得用引用色：{code:?}"
        );
        // 引用：内容 mdQuote、边框 mdQuoteBorder。
        let quote = render_markdown_colored("> 引用正文", w, &sc);
        assert!(
            quote.contains("38;2;157;165;169m引用正文"),
            "引用内容取 mdQuote：{quote:?}"
        );
        assert!(
            quote.contains("38;2;126;136;142m│"),
            "引用边框取 mdQuoteBorder：{quote:?}"
        );
        // 链接：文字 mdLink、地址 mdLinkUrl（两角色分开着色）。
        let link = render_markdown_colored("见 [文档](https://x.io)", w, &sc);
        assert!(
            link.contains("38;2;105;173;208m文档"),
            "链接文字取 mdLink：{link:?}"
        );
        assert!(
            link.contains("38;2;126;136;142mhttps://x.io"),
            "链接地址取 mdLinkUrl：{link:?}"
        );
        // 未闭合链接按字面（流式中途诚实降级，不吞文本）。
        let broken = render_markdown_colored("见 [半截", w, &sc);
        assert!(broken.contains("[半截"), "{broken:?}");
        // 标题仍取 mdHeading（回归守卫：新分支不得抢走标题）。
        let h = render_markdown_colored("# 标题", w, &sc);
        assert!(h.contains("38;2;205;154;34m"), "{h:?}");
        // 列表符仍取 mdListBullet。
        let li = render_markdown_colored("- 项", w, &sc);
        assert!(li.contains("38;2;167;152;215m•"), "{li:?}");
        // 配色全空 ⇒ 不产生色码（降级零回退）。
        let plain = render_markdown_colored(
            "---\n```\ncode\n```\n> q\n[t](u)",
            w,
            &SyntaxColors::default(),
        );
        assert!(
            !plain.contains("\u{1b}[38;2;"),
            "配色空 ⇒ 无色码：{plain:?}"
        );
    }

    /// #112-P6l：块级着色——标题/列表符号/引用前缀取主题色，配色空则退化。
    #[test]
    fn render_markdown_colored_headings_lists_quotes() {
        let sc = SyntaxColors {
            heading: "38;2;167;152;215".into(),
            bullet: "38;2;104;183;141".into(),
            quote: "38;2;126;136;142".into(),
            quote_border: "38;2;126;136;142".into(),
            code_block: "38;2;104;183;141".into(),
            code_block_border: "38;2;126;136;142".into(),
            ..Default::default()
        };
        let out = render_markdown_colored("# 标题\n- 项\n> 引用", 40, &sc);
        // pi 口径：H1 = heading 色 + **粗 + 下划线**（`1;4`），无 `#` 前缀。
        assert!(
            out.contains("1;4;38;2;167;152;215"),
            "H1 应 heading 色 + 粗 + 下划线：{out}"
        );
        assert!(
            !out.contains("# 标题"),
            "H1 不带 `#` 前缀（pi 口径）：{out}"
        );
        // 引用 = `mdQuote` 色 + **斜体**（pi `quote(italic(…))`）。
        assert!(out.contains("3;38;2;126;136;142"), "引用应加斜体：{out}");
        assert!(
            out.contains("38;2;104;183;141m•"),
            "列表符带 bullet 色：{out}"
        );
        // #136 TUI-5：边框与内容各自角色（`mdQuoteBorder` / `mdQuote`）。
        assert!(
            out.contains("38;2;126;136;142m│"),
            "引用边框带 quote_border 色：{out}"
        );
        assert!(
            out.contains("38;2;126;136;142m引用"),
            "引用内容带 quote 色：{out}"
        );
        // 配色全空：等价于旧 render_markdown（用 2 暗色）。
        let plain = render_markdown_colored("# 标题\n> 引用", 40, &SyntaxColors::default());
        assert_eq!(plain, render_markdown("# 标题\n> 引用", 40));
    }

    /// wrap_ansi：超宽硬换行（CJK 不劈、SGR 整体跟随、窄内不换）。
    #[test]
    fn wrap_ansi_width_semantics() {
        assert_eq!(wrap_ansi("短", 10), vec!["短".to_string()]);
        // CJK 5 列宽 2：1 行放 2 字，第 3 字换行。
        let rows = wrap_ansi("甲乙丙", 5);
        assert_eq!(rows, vec!["甲乙".to_string(), "丙".to_string()]);
        // SGR 序列不劈、不占列。
        let styled = "\u{1b}[1m甲乙\u{1b}[0m";
        let rows2 = wrap_ansi(styled, 4);
        assert!(rows2[0].starts_with("\u{1b}[1m"), "序列在行首整体跟随");
        assert_eq!(rows2.len(), 1, "SGR 不计列：4 列内容放 4 列宽");
        assert_eq!(
            crate::render::visible_cols(&rows2[0]),
            4,
            "可见列=甲乙 4 列"
        );
        // 5 列内容 + 4 列宽 ⇒ 换行且行首序列整体跟随。
        let rows3 = wrap_ansi("\u{1b}[1m甲乙丙\u{1b}[0m", 4);
        assert_eq!(rows3.len(), 2, "超宽换行");
        assert!(rows3[0].starts_with("\u{1b}[1m") && rows3[1].ends_with("\u{1b}[0m"));
        // APC 零宽。
        let apc = "甲\u{1b}_pi:c\u{7}乙";
        assert_eq!(wrap_ansi(apc, 10), vec![apc.to_string()]);
    }

    /// **回归守卫（业主体测）**：非 markdown 行与代码块行也必须折行。
    ///
    /// 反例（修复前）：`is_markdown_line("  前面有空格的普通文本…")` = false ⇒ 兜底分支
    /// 原样 push ⇒ 超宽行交给终端自己折行（regular 模式 autowrap 开）⇒
    /// 「行尾多一个空格并换行 / 内容错位 / 行间空行」。
    #[test]
    fn committed_block_wraps_plain_and_code_lines() {
        let width = 20;
        // ① 前导空格 + 无任何 markdown 标记的普通行（业主报告的形状）。
        let plain = "  两行开头各 2 个半角空格，已按原样保留。需要我把这段内容写进某个文件";
        assert!(
            !is_markdown_line(plain) && !has_inline_marker(plain),
            "前提：该行确实走兜底分支"
        );
        let out = render_committed_block_colored(plain, width, &SyntaxColors::default());
        for row in out.split('\n') {
            assert!(
                crate::render::visible_cols(row) <= width,
                "普通行不得超宽（否则终端自动折行）: {row:?}"
            );
        }
        assert!(
            out.split('\n').next().is_some_and(|r| r.starts_with("  ")),
            "折行后前导空格保留：{out:?}"
        );
        // ② 围栏代码块里的超长缩进行（`│ ` 前缀也占列）。
        let code = format!("```text\n    {}\n```\n", "code".repeat(20));
        let out2 = render_committed_block_colored(&code, width, &SyntaxColors::default());
        for row in out2.split('\n') {
            assert!(
                crate::render::visible_cols(row) <= width,
                "代码块行不得超宽: {row:?}"
            );
        }
        // ③ 合规行逐字节不变（不引入既有输出漂移）。
        let short = "  短行";
        assert_eq!(
            render_committed_block_colored(short, width, &SyntaxColors::default()),
            short
        );
    }

    /// 块级：标题/列表/引用/围栏/表格/分段全结构。
    #[test]
    fn render_markdown_blocks() {
        let md = "# 标题\n\n- 甲\n- 乙\n\n> 引用句\n\n```rust\nfn x() {}\n```\n\n正文 **粗** 尾。\n| a | b |\n| --- | --- |\n| 1 | 2 |\n";
        let out = render_markdown(md, 80);
        let lines: Vec<&str> = out.split('\n').collect();
        assert!(
            lines[0].contains("\u{1b}[1;4m标题\u{1b}[0m"),
            "H1 = 粗 + 下划线 + 无前缀（pi 口径）：{out}"
        );
        assert!(out.contains("• 甲"), "无序列表：{out}");
        assert!(out.contains("│ 引用句"), "引用前缀：{out}");
        assert!(out.contains("│ fn x() {}"), "围栏内容：{out}");
        // 收尾栏不产出第三条 │ 空行——围栏后直接空行+正文。
        assert!(
            out.contains("正文 \u{1b}[1m粗\u{1b}[0m 尾。"),
            "行内粗体：{out}"
        );
        // 表格：对齐渲染（边框 + 列分隔），不再保样降级。
        assert!(out.contains("┌"), "表格顶部边框：{out}");
        assert!(out.contains("┬"), "表格列分隔顶：{out}");
        assert!(out.contains("│ a │"), "表格表头内容：{out}");
        assert!(out.contains("│ 1 │"), "表格数据行：{out}");
        assert!(!out.contains("---"), "表格分隔行不显示：{out}");
    }

    /// **pi 块间距口径**（对齐守卫）：`heading`/`code`/`blockquote`/`hr` 之后补一个空行；
    /// 源文本已有空行（= pi 的 `space` token）时**不叠双空行**；`hr` **封顶 80 列**。
    /// 依据：pi `Markdown.renderToken` 每个分支的 `if (nextTokenType && nextTokenType !== "space") lines.push("")`。
    #[test]
    fn pi_block_spacing_and_hr_cap() {
        let sc = SyntaxColors::default();
        // ① 标题后紧跟正文 ⇒ 必须补空行（pi 会补）。
        let tight = render_markdown_colored("# 标题\n正文", 40, &sc);
        let tl: Vec<&str> = tight.split('\n').collect();
        assert_eq!(tl.len(), 3, "标题后应补一个空行：{tight:?}");
        assert!(tl[1].is_empty(), "补的必须是空行：{tight:?}");
        // ② 源里已有空行 ⇒ 不得叠成双空行。
        let loose = render_markdown_colored("# 标题\n\n正文", 40, &sc);
        assert!(
            !loose.contains("\n\n\n"),
            "源自带空行时不得叠双空行：{loose:?}"
        );
        // ③ 闭合围栏后补空行。
        let code = render_markdown_colored("```rust\nfn x() {}\n```\n尾", 40, &sc);
        let cl: Vec<&str> = code.split('\n').collect();
        assert!(
            cl.windows(2).any(|w| w[1] == "尾" && w[0].is_empty()),
            "围栏闭合后应补空行：{code:?}"
        );
        // ④ 引用后补空行。
        let quote = render_markdown_colored("> 引用\n尾", 40, &sc);
        assert!(
            quote.contains("│ ") && quote.contains("\n\n尾"),
            "引用后应补空行：{quote:?}"
        );
        // ⑤ hr 封顶 80（pi `Math.min(width, 80)`），窄终端仍满宽。
        let wide = hr_line(200, &sc);
        assert_eq!(
            wide.chars().count(),
            80,
            "非常宽终端里 hr 必须封顶 80 列（pi 口径）"
        );
        assert_eq!(hr_line(40, &sc).chars().count(), 40, "窄于 80 时满宽");
    }

    /// 有序列表数字保持 + 多级标题缩进。
    #[test]
    fn render_markdown_ordered_and_headings() {
        let md = "## 二级\n### 三级\n1. 第一\n2. 第二\n";
        let out = render_markdown(md, 60);
        // pi 口径：H2 = 粗 + 无前缀；H3+ = 粗 + **保留 `### ` 前缀**。
        assert!(out.contains("\u{1b}[1m二级"), "H2 加粗无前缀：{out}");
        assert!(out.contains("### 三级"), "H3 保留 `### ` 前缀：{out}");
        assert!(out.contains("1. 第一"), "数字保持：{out}");
        assert!(out.contains("2. 第二"));
    }

    /// #112-P6d 覆盖面收口：转义/未闭合/APC 行跟随/空文本/有序缩进/判定边界。
    #[test]
    fn markdown_edge_paths() {
        // 转义反引号与反斜杠。
        assert_eq!(inline_spans("\\`x\\`")[0].text, "`x`");
        assert_eq!(inline_spans("\\\\")[0].text, "\\");
        // 未闭合行内码：字面。
        assert_eq!(inline_spans("`未闭合")[0].text, "`未闭合");
        // 粗体空体不命中（** ** 之间纯空白）。
        assert_eq!(inline_spans("** **")[0].sgr, "");
        // wrap_ansi：APC 在超宽行中段整体跟随不占列。
        let rows = wrap_ansi(&format!("甲乙丙\u{1b}_pi:c\u{7}丁"), 5);
        assert_eq!(rows.len(), 2, "APC 零宽不计列：{rows:?}");
        // 空文本 wrap：单空行。
        assert_eq!(wrap_ansi("", 10), vec![String::new()]);
        // 宽度 0 兜底：不换行原样。
        assert_eq!(wrap_ansi("长长长", 0), vec!["长长长".to_string()]);
        // 有序列表两位数换行缩进对齐（10. 的续行缩进 3 空格）。
        let out = render_markdown(
            "10. 长长长长长长长长长长长长长长长长长长长长长长长长长长长长长长长长长长长长长长",
            20,
        );
        assert!(out.contains("\n    "), "续行按数字宽缩进：{out:?}");
        // 无序列表长项续行缩进 2 空格。
        let out2 = render_markdown(
            "- 长长长长长长长长长长长长长长长长长长长长长长长长长长长长长长长长长长长长长长",
            20,
        );
        assert!(out2.contains("\n  "), "续行缩进 2 空格：{out2:?}");
        // is_markdown_line：数字后非 ". " 不算列表；空行不算。
        assert!(!is_markdown_line("5 点"));
        assert!(!is_markdown_line(""));
        assert!(is_markdown_line("5. 点"));
        assert!(is_markdown_line("> 引用"));
        assert!(is_markdown_line("```"));
        assert!(!is_markdown_line("普通句子 # 不是标题"));
        // 围栏内空行 → dim 前缀空行。
        let fence = render_markdown("```\n\n```", 40);
        assert!(fence.contains('\n'), "围栏空行保留：{fence:?}");
    }

    /// P6e 补：列表项内粗体渲染 + prose 行内标记渲染 + 未闭合降级。
    #[test]
    fn markdown_inline_in_lists_and_prose() {
        // 列表项：- 开头带 **粗体** → • 前缀 + 加粗。
        let out = render_markdown("- 这是 **重点** 内容", 80);
        assert!(out.contains("• "), "{out}");
        assert!(out.contains("\u{1b}[1m重点\u{1b}[0m"), "列表项粗体：{out}");
        // 有序列表同理。
        let out2 = render_markdown("1. 甲 **乙**", 80);
        assert!(out2.contains("1. 甲 \u{1b}[1m乙\u{1b}[0m"), "{out2}");
        // prose 行（非结构行）含 **…** → commit 渲染为加粗。
        let b = render_committed_block("没有任何**模型标识**在后", 80);
        assert!(b.contains("\u{1b}[1m模型标识\u{1b}[0m"), "prose 粗体：{b}");
        // 行内码成对渲染。
        let b2 = render_committed_block("看 `config.json` 文件", 80);
        assert!(b2.contains("\u{1b}[7mconfig.json\u{1b}[0m"), "行内码：{b2}");
        // 未闭合 ** 不渲染（has_inline_marker false → 原样）。
        let b3 = render_committed_block("有个**未闭合的标记", 80);
        assert_eq!(b3, "有个**未闭合的标记");
        // has_inline_marker 边界：``` 围栏不算行内码成对。
        assert!(!has_inline_marker("```rust"));
        assert!(has_inline_marker("用 `x` 试试"));
        assert!(!has_inline_marker("无标记行"));
    }

    /// #136 TUI-5（真机实测暴露的落盘路径缺陷）：块首 badge **不挡**结构判定；
    /// 围栏状态**跨行**（代码块内容成块着色，旧实现逐行独立 ⇒ 内容裸奔）。
    #[test]
    fn tui5_committed_block_badge_and_fence_state() {
        let sc = SyntaxColors {
            heading: "38;2;205;154;34".into(),
            code_block: "38;2;104;183;141".into(),
            code_block_border: "38;2;126;136;142".into(),
            bullet: "38;2;167;152;215".into(),
            ..Default::default()
        };
        // 块首带 badge 的标题：仍渲染成标题（badge 不参与判定）。
        let head = format!("\u{1b}[38;2;222;224;225m▍ ## 示例");
        let out = render_committed_block_colored(&head, 40, &sc);
        assert!(
            out.contains("38;2;205;154;34m"),
            "badge 后的标题要上色：{out:?}"
        );
        assert!(out.contains("示例"));
        // 块首带 badge 的普通行：原样保真（badge 保留、不加色码）。
        let prose = format!("\u{1b}[38;2;222;224;225m▍ 普通一句话");
        assert_eq!(render_committed_block_colored(&prose, 40, &sc), prose);
        // 围栏跨行：内容与边框各自角色（此前内容行 `[plain]` 裸奔）。
        let code = format!("\u{1b}[38;2;222;224;225m▍ ```bash\nbash scripts/gate.sh all\n```",);
        let rendered = render_committed_block_colored(&code, 40, &sc);
        assert!(
            rendered.contains("38;2;104;183;141mbash scripts/gate.sh all"),
            "代码块内容取 mdCodeBlock：{rendered:?}"
        );
        assert!(
            rendered.contains("38;2;126;136;142m│"),
            "代码块边框取 mdCodeBlockBorder：{rendered:?}"
        );
        assert!(!rendered.contains("```"), "围栏不落盘：{rendered:?}");
        // 未闭合围栏：后续行仍按代码块（不吞不崩）。
        let unclosed = render_committed_block_colored("```py\nprint(1)\n更多", 40, &sc);
        assert!(
            unclosed.contains("38;2;104;183;141mprint(1)"),
            "{unclosed:?}"
        );
        assert!(unclosed.contains("更多"), "{unclosed:?}");
        // 块首行黏 `close()` 裸复位：仍要能渲染（真机实测：只见 `ESC[0m` ⇒ 首行裸奔）。
        let closed = "\u{1b}[0m\u{1b}[38;2;222;224;225m▍ ## 输出示例";
        let o2 = render_committed_block_colored(closed, 40, &sc);
        assert!(
            o2.contains("38;2;205;154;34m"),
            "裸复位后仍渲染标题：{o2:?}"
        );
        assert!(!o2.contains("##"), "标题标记已消化：{o2:?}");
        // strip_block_badge 边界。
        assert_eq!(strip_block_badge("▍ 正文"), "正文");
        assert_eq!(strip_block_badge("▍"), "▍");
        assert_eq!(strip_block_badge("正文"), "正文");
        assert_eq!(strip_block_badge(""), "");
    }

    /// #112-P6f：行首角色色码剥离 → 结构行仍渲染 → 套回角色色（属性叠加）。
    #[test]
    fn committed_block_recolors_role_lines() {
        let w = 80;
        let role = "38;2;222;224;225";
        // 列表行带角色色前缀：仍渲染 • 前缀，且 • 与正文都带角色色。
        let block = format!("\u{1b}[{role}m- 我的系统提示里只定义了身份");
        let out = render_committed_block(&block, w);
        assert!(out.contains("• "), "结构行仍渲染：{out}");
        assert!(
            out.contains(&format!("\u{1b}[{role}m")),
            "角色色套回：{out}"
        );
        // 粗体属性与角色色叠加（不是覆盖）。
        let b2 = format!("\u{1b}[{role}m这是 **重点** 内容");
        let o2 = render_committed_block(&b2, w);
        assert!(
            o2.contains(&format!("\u{1b}[{role};1m重点")),
            "粗体叠加角色色：{o2}"
        );
        // 行首无色码：不套色（纯 markdown 路径不变）。
        let o3 = render_committed_block("# 标题", w);
        assert!(o3.contains("\u{1b}[1;4m标题"), "{o3}");
        assert!(
            !o3.contains(&format!("\u{1b}[{role}")),
            "无角色色不应凭空加：{o3}"
        );
        // 行内非行首色码（工具整行）：原样保真不重排。
        let tool = "\u{1b}[38;2;104;183;141m✔ 工具 x 成功\u{1b}[0m";
        assert_eq!(render_committed_block(tool, w), tool);
        // split_leading_sgr 边界。
        assert_eq!(split_leading_sgr("\u{1b}[1;36mabc"), (Some("1;36"), "abc"));
        assert_eq!(split_leading_sgr("无色码"), (None, "无色码"));
        assert_eq!(
            split_leading_sgr("\u{1b}[m裸复位"),
            (None, "\u{1b}[m裸复位")
        );
        assert_eq!(split_leading_sgr("\u{1b}Xbad"), (None, "\u{1b}Xbad"));
        assert_eq!(split_leading_sgr("\u{1b}[1;x m"), (None, "\u{1b}[1;x m"));
        // recolor_by_role 边界：无 ESC 纯文本整段套色 + 裸复位段续接角色色。
        assert_eq!(recolor_by_role("31", "纯文本"), "\u{1b}[31m纯文本");
        let bare = recolor_by_role("31", "\u{1b}[m前\u{1b}[0m后");
        assert!(bare.contains("\u{1b}[31m"), "角色色续接：{bare:?}");
    }

    /// commit 渲染：结构行渲染/普通行原样/带 SGR 行跳过。
    #[test]
    fn render_committed_block_filter() {
        let w = 80;
        // 结构行（标题/列表/围栏）渲染。
        let b = render_committed_block("# 标题\n- 甲\n普通行**不动**结构", w);
        assert!(b.contains("\u{1b}[1;4m标题"), "{b}");
        assert!(b.contains("• 甲"), "{b}");
        // P6e 新口径：非结构行但含成对 ** → 行内渲染为加粗。
        assert!(
            b.contains("普通行\u{1b}[1m不动\u{1b}[0m结构"),
            "prose 行内粗体：{b}"
        );
        // 带 SGR 行跳过（防双包裹）。
        let styled = "\u{1b}[1;36m❯ 已着色\u{1b}[0m";
        assert_eq!(render_committed_block(styled, w), styled);
        // ## 无尾空格非标题（口径：必须空格）。
        assert!(!is_markdown_line("##无空格"));
        assert!(is_markdown_line("## 有"));
        assert!(is_markdown_line("```rust"));
        assert!(is_markdown_line("| a | b |"));
        assert!(!is_markdown_line("| 无尾竖线"));
    }

    /// 未闭合围栏：后续全按代码块降级（不吞不崩）。
    #[test]
    fn render_markdown_unclosed_fence() {
        let out = render_markdown("```py\nprint(1)\n更多", 40);
        assert!(out.contains("│ print(1)"));
        assert!(out.contains("│ 更多"));
    }

    /// #161：代码块语法高亮——rust 关键字/字符串/注释/数字着色。
    #[test]
    fn i161_code_block_syntax_highlight_rust() {
        let sc = SyntaxColors {
            code_block: "38;2;100;190;150".into(),
            code_block_border: "38;2;126;136;142".into(),
            hl_comment: "38;2;150;160;164".into(),
            hl_keyword: "38;2;105;173;208".into(),
            hl_string: "38;2;229;196;122".into(),
            hl_number: "38;2;104;183;141".into(),
            hl_function: "38;2;229;197;120".into(),
            hl_type: "38;2;180;160;220".into(),
            ..SyntaxColors::default()
        };
        let block = "```rust\nlet x = 42; // num\n```\n";
        let out = render_committed_block_colored(block, 60, &sc);
        assert!(
            out.contains("38;2;105;173;208mlet"),
            "关键字 let 着色: {out:?}"
        );
        assert!(out.contains("38;2;104;183;141m42"), "数字 42 着色: {out:?}");
        assert!(out.contains("38;2;150;160;164m// num"), "注释着色: {out:?}");
        // #160：代码块 left=2（│ + 复位 + 2 空格）。
        assert!(out.contains("│\u{1b}[0m  "), "代码块 left=2: {out:?}");
    }

    /// #161：未知语言 fallback（走 code_prefix_sc，无高亮）。
    #[test]
    fn i161_unknown_lang_fallback_no_highlight() {
        let sc = SyntaxColors {
            code_block: "38;2;100;190;150".into(),
            code_block_border: "38;2;126;136;142".into(),
            hl_keyword: "38;2;105;173;208".into(),
            ..SyntaxColors::default()
        };
        let block = "```brainfuck\n+++\n```\n";
        let out = render_committed_block_colored(block, 60, &sc);
        // 未知语言 ⇒ fallback code_prefix_sc（left=1，无关键字着色）。
        assert!(out.contains("│\u{1b}[0m "), "fallback left=1: {out:?}");
        assert!(
            !out.contains("38;2;105;173;208m"),
            "未知语言不高亮: {out:?}"
        );
    }

    /// #161：空高亮配色 fallback（走 code_prefix_sc）。
    #[test]
    fn i161_empty_highlight_colors_fallback() {
        let sc = SyntaxColors {
            code_block: "38;2;100;190;150".into(),
            code_block_border: "38;2;126;136;142".into(),
            ..SyntaxColors::default()
        };
        let block = "```rust\nlet x = 1;\n```\n";
        let out = render_committed_block_colored(block, 60, &sc);
        assert!(
            out.contains("38;2;100;190;150mlet"),
            "fallback code_block 色: {out:?}"
        );
    }

    /// #161：块注释跨行状态（rust /* */ 多行）。
    #[test]
    fn i161_block_comment_multiline_through_render() {
        let sc = SyntaxColors {
            code_block: "38;2;100;190;150".into(),
            code_block_border: "38;2;126;136;142".into(),
            hl_comment: "38;2;150;160;164".into(),
            hl_keyword: "38;2;105;173;208".into(),
            ..SyntaxColors::default()
        };
        let block = "```rust\n/* start\nstill in */\nlet x = 1;\n```\n";
        let out = render_committed_block_colored(block, 60, &sc);
        // 续行 "still in" 应被注释色覆盖。
        assert!(
            out.contains("38;2;150;160;164mstill in"),
            "块注释续行染色: {out:?}"
        );
    }

    /// 表格行间有空行时不应被拆散成独立小表格（LLM 有时在表格行间插空行）。
    #[test]
    fn table_with_blank_lines_between_rows() {
        // 标准 markdown 表格，行间有空行。
        let md = "| 文件 | 改动 |\n\n| --- | --- |\n\n| a.rs | v3→v4 |\n\n| b.rs | 修复 |";
        let out = render_markdown(md, 40);
        // 应只有一个表格（一组边框），不是 4 个独立小表格。
        let top_count = out.matches('┌').count();
        assert_eq!(
            top_count, 1,
            "应只有一个表格顶部边框，实际 {top_count}：{out:?}"
        );
        let bottom_count = out.matches('└').count();
        assert_eq!(
            bottom_count, 1,
            "应只有一个表格底部边框，实际 {bottom_count}：{out:?}"
        );
        // 数据行应在同一表格内。
        assert!(out.contains("a.rs"), "内容保留：{out:?}");
        assert!(out.contains("b.rs"), "内容保留：{out:?}");
    }

    /// committed_block 路径同样不应被空行拆散。
    #[test]
    fn committed_table_with_blank_lines_between_rows() {
        let md = "| 文件 | 改动 |\n\n| --- | --- |\n\n| a.rs | v3→v4 |";
        let out = render_committed_block_colored(md, 40, &SyntaxColors::default());
        let top_count = out.matches('┌').count();
        assert_eq!(top_count, 1, "committed 应只有一个表格：{out:?}");
    }
}
