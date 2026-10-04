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
    /// 代码/行内码：前景色（accent）。
    pub code: String,
    /// 代码/行内码：背景色（面板底色，形成色块）。
    pub code_bg: String,
    /// 标题/强调：accent 色。
    pub heading: String,
    /// 列表符号：ok 绿。
    pub bullet: String,
    /// 引用/表格前缀线与内容：dim。
    pub quote: String,
}

impl SyntaxColors {
    /// 该配色是否有效（任一字段非空 ⇒ 启用着色；全空 ⇒ 保持 P6c 纯属性口径）。
    #[must_use]
    pub fn active(&self) -> bool {
        !(self.code.is_empty()
            && self.heading.is_empty()
            && self.bullet.is_empty()
            && self.quote.is_empty())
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
                // 行内码：前景 + 背景（真色块，比反显可控）。
                "7" => match (sc.pick(&sc.code), sc.pick(&sc.code_bg)) {
                    (Some(fg), Some(bg)) => format!("{fg};{bg}"),
                    (Some(fg), None) => fg.to_string(),
                    (None, Some(bg)) => format!("7;{bg}"),
                    (None, None) => sp.sgr.clone(),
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
    for line in text.split('\n') {
        let trimmed = line.trim_end();
        // 代码围栏开合（``` 或 ~~~）。
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_code = !in_code;
            if !in_code {
                continue; // 收尾栏不产出
            }
            out.push(dim_prefix_sc("", width, sc));
            continue;
        }
        if in_code {
            out.push(dim_prefix_sc(trimmed, width, sc));
            continue;
        }
        if trimmed.is_empty() {
            out.push(String::new());
            continue;
        }
        // 标题（#112-P6l：heading 色加粗）。
        if let Some(rest) = trimmed.strip_prefix("### ") {
            out.extend(wrap_ansi(
                &spans_to_ansi(&[Span::new(
                    join_sgr("1", sc.pick(&sc.heading)),
                    format!("   {rest}"),
                )]),
                width,
            ));
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("## ") {
            out.extend(wrap_ansi(
                &spans_to_ansi(&[Span::new(
                    join_sgr("1", sc.pick(&sc.heading)),
                    format!("  {rest}"),
                )]),
                width,
            ));
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("# ") {
            out.extend(wrap_ansi(
                &spans_to_ansi(&[Span::new(
                    join_sgr("1", sc.pick(&sc.heading)),
                    format!(" {rest}"),
                )]),
                width,
            ));
            continue;
        }
        // 引用。
        if let Some(rest) = trimmed.strip_prefix("> ") {
            for r in wrap_ansi(&dim_prefix_sc(rest, width, sc), width) {
                out.push(r);
            }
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
        // 表格行（| …）：保原样对齐降级（列对齐美化另波）。
        if trimmed.starts_with('|') && trimmed.ends_with('|') {
            if trimmed.contains("---") {
                continue; // 分隔行不显示
            }
            out.push(dim_prefix_sc(trimmed, width, sc));
            continue;
        }
        // 普通段落：行内 span + 硬换行。
        let ansi = spans_to_ansi(&inline_spans_colored(trimmed, sc));
        out.extend(wrap_ansi(&ansi, width));
    }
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
    t.starts_with("### ")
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
    for line in block.split('\n') {
        let (params, body) = split_leading_sgr(line);
        if let Some(p) = params {
            role = Some(p.to_string());
        }
        // 行内有非行首色码（工具成败整行等）：原样保真（不重排）。
        if body.contains('\u{1b}') && split_leading_sgr(body).0.is_none() {
            out.push(line.to_string());
            continue;
        }
        if is_markdown_line(body) || has_inline_marker(body) {
            let rendered = render_markdown_colored(body, width, sc);
            match role.as_deref() {
                Some(r) => out.push(recolor_by_role(r, &rendered)),
                None => out.push(rendered),
            }
        } else {
            out.push(line.to_string());
        }
    }
    out.join("\n")
}

/// 暗色前缀行（代码块/引用/表格共用）：│ 前缀 + 暗色整体；带配色时用 quote 色。
fn dim_prefix_sc(line: &str, width: usize, sc: &SyntaxColors) -> String {
    let content = format!("│ {line}");
    let _ = width;
    if line.is_empty() {
        "│".to_string()
    } else {
        match sc.pick(&sc.quote) {
            Some(c) => format!("\u{1b}[{c}m{content}\u{1b}[0m"),
            None => format!("\u{1b}[2m{content}\u{1b}[0m"),
        }
    }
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
        };
        // 粗体：属性 1 + heading 色。
        assert_eq!(
            inline_spans_colored("a **b** c", &sc)[1],
            Span::new("1;38;2;167;152;215", "b")
        );
        // 行内码：前景 + 背景（真色块，不再用反显）。
        assert_eq!(
            inline_spans_colored("`x`", &sc)[0],
            Span::new("38;2;167;152;215;48;2;30;58;77", "x")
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

    /// #112-P6l：块级着色——标题/列表符号/引用前缀取主题色，配色空则退化。
    #[test]
    fn render_markdown_colored_headings_lists_quotes() {
        let sc = SyntaxColors {
            heading: "38;2;167;152;215".into(),
            bullet: "38;2;104;183;141".into(),
            quote: "38;2;126;136;142".into(),
            ..Default::default()
        };
        let out = render_markdown_colored("# 标题\n- 项\n> 引用", 40, &sc);
        assert!(
            out.contains("1;38;2;167;152;215"),
            "标题带 heading 色：{out}"
        );
        assert!(
            out.contains("38;2;104;183;141m•"),
            "列表符带 bullet 色：{out}"
        );
        assert!(
            out.contains("38;2;126;136;142m│"),
            "引用前缀带 quote 色：{out}"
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

    /// 块级：标题/列表/引用/围栏/表格/分段全结构。
    #[test]
    fn render_markdown_blocks() {
        let md = "# 标题\n\n- 甲\n- 乙\n\n> 引用句\n\n```rust\nfn x() {}\n```\n\n正文 **粗** 尾。\n| a | b |\n| --- | --- |\n| 1 | 2 |\n";
        let out = render_markdown(md, 80);
        let lines: Vec<&str> = out.split('\n').collect();
        assert!(
            lines[0].contains("\u{1b}[1m 标题\u{1b}[0m"),
            "标题加粗：{out}"
        );
        assert!(out.contains("• 甲"), "无序列表：{out}");
        assert!(out.contains("│ 引用句"), "引用前缀：{out}");
        assert!(out.contains("│ fn x() {}"), "围栏内容：{out}");
        // 收尾栏不产出第三条 │ 空行——围栏后直接空行+正文。
        assert!(
            out.contains("正文 \u{1b}[1m粗\u{1b}[0m 尾。"),
            "行内粗体：{out}"
        );
        assert!(out.contains("│ | a | b |"), "表格保样：{out}");
        assert!(!out.contains("---"), "表格分隔行不显示：{out}");
    }

    /// 有序列表数字保持 + 多级标题缩进。
    #[test]
    fn render_markdown_ordered_and_headings() {
        let md = "## 二级\n### 三级\n1. 第一\n2. 第二\n";
        let out = render_markdown(md, 60);
        assert!(out.contains("\u{1b}[1m  二级"), "## 两空格缩进：{out}");
        assert!(out.contains("   三级"), "### 三空格：{out}");
        assert!(out.contains("1. 第一"), "数字保持：{out}");
        assert!(out.contains("2. 第二"));
    }

    /// #112-P6d 覆盖面收口：转义/未闭合/APC 行跟随/空文本/有序缩进/判定边界。
    #[test]
    fn markdown_edge_paths() {
        // 转义反引号与反斜杠。
        assert_eq!(inline_spans("\\`x\\`")[(0)].text, "`x`");
        assert_eq!(inline_spans("\\\\")[(0)].text, "\\");
        // 未闭合行内码：字面。
        assert_eq!(inline_spans("`未闭合")[(0)].text, "`未闭合");
        // 粗体空体不命中（** ** 之间纯空白）。
        assert_eq!(inline_spans("** **")[(0)].sgr, "");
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
        assert!(o3.contains("\u{1b}[1m 标题"), "{o3}");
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
        assert!(b.contains("\u{1b}[1m 标题"), "{b}");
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
}
