//! #161 轻量代码语法高亮（零依赖手写 tokenizer）。
//!
//! 设计：逐行扫描，按语言关键字表识别五类 token——
//! - 关键字（language-specific set）
//! - 字符串（`"..."` / `'...'` / `` `...` ``）
//! - 注释（`//` / `#` / `--` 等行注释；块注释 `/* */` 跨行状态跟踪）
//! - 数字（整数 / 浮点 / `0x` / `0b` / `0o`）
//! - 函数名（标识符后跟 `(`）
//!
//! 未知语言 fallback：原样返回（与 `code_prefix_sc` 现有行为一致）。
//! 降级态（配色全空）：原样返回。

/// 语法高亮配色（对应 pi `syntax*` token）。
#[derive(Debug, Clone, Default)]
pub struct HighlightColors {
    pub comment: String,
    pub keyword: String,
    pub string: String,
    pub number: String,
    pub function: String,
    pub type_: String,
}

impl HighlightColors {
    /// 全空 ⇒ 降级（原样输出）。
    #[must_use]
    pub fn active(&self) -> bool {
        !(self.comment.is_empty()
            && self.keyword.is_empty()
            && self.string.is_empty()
            && self.number.is_empty()
            && self.function.is_empty()
            && self.type_.is_empty())
    }
}

/// 块注释跨行状态（`/* */` / `""" """` 等）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BlockCommentState {
    /// 是否在块注释内。
    pub in_block: bool,
}

/// 对一行代码做语法高亮，返回带 SGR 码的字符串。
///
/// - `lang`：语言 id（`rust`/`python`/`js`/`ts`/`go`/`bash`/`json`/`yaml`/`sh`）；
///   未知 ⇒ fallback 原样。
/// - `colors`：配色（全空 ⇒ 原样）。
/// - `state`：块注释跨行状态（调用方持有，跨行传递）。
#[must_use]
pub fn highlight_line(
    line: &str,
    lang: &str,
    colors: &HighlightColors,
    state: &mut BlockCommentState,
) -> String {
    if !colors.active() {
        return line.to_string();
    }
    let kw = keywords_for(lang);
    let comment_token = comment_for(lang);
    let (block_start, block_end) = block_comment_for(lang);
    if kw.is_empty() && comment_token.is_none() && block_start.is_none() {
        return line.to_string();
    }
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len() * 2);
    let mut i = 0;
    while i < bytes.len() {
        // 块注释内：找结束标记
        if state.in_block {
            if let Some(be) = block_end
                && let Some(pos) = line[i..].find(be)
            {
                let end = i + pos + be.len();
                push_colored(&mut out, &line[i..end], &colors.comment);
                state.in_block = false;
                i = end;
                continue;
            }
            // 块注释续行（未找到结束标记）：整行染色
            push_colored(&mut out, &line[i..], &colors.comment);
            break;
        }
        // 块注释开始
        if let Some(bs) = block_start
            && line[i..].starts_with(bs)
        {
            // 找同行的结束标记
            if let Some(be) = block_end {
                let after_bs = i + bs.len();
                if let Some(pos) = line[after_bs..].find(be) {
                    let end = after_bs + pos + be.len();
                    push_colored(&mut out, &line[i..end], &colors.comment);
                    i = end;
                    continue;
                }
            }
            // 未结束 ⇒ 进块注释状态
            push_colored(&mut out, &line[i..], &colors.comment);
            state.in_block = true;
            break;
        }
        // 行注释
        if let Some(ct) = comment_token
            && line[i..].starts_with(ct)
        {
            push_colored(&mut out, &line[i..], &colors.comment);
            break;
        }
        let c = bytes[i];
        // 字符串（" ' `）
        if c == b'"' || c == b'\'' || c == b'`' {
            let (end, body) = collect_string(line, i, c as char);
            push_colored(&mut out, body, &colors.string);
            i = end;
            continue;
        }
        // 数字
        if c.is_ascii_digit()
            || (c == b'-'
                && i + 1 < bytes.len()
                && bytes[i + 1].is_ascii_digit()
                && is_after_operator(&out))
        {
            let (end, body) = collect_number(line, i);
            push_colored(&mut out, body, &colors.number);
            i = end;
            continue;
        }
        // 标识符（关键字 / 类型 / 函数名）——ASCII alpha/underscore
        if c == b'_' || c.is_ascii_alphabetic() {
            let (end, ident) = collect_ident(line, i);
            let is_kw = kw.iter().any(|k| *k == ident);
            // 函数名：标识符后跟 `(`（忽略空白）
            let after = &line[end..];
            let is_fn = after.trim_start().starts_with('(');
            if is_kw {
                push_colored(&mut out, &ident, &colors.keyword);
            } else if is_fn && !colors.function.is_empty() {
                push_colored(&mut out, &ident, &colors.function);
            } else if is_type_name(&ident) && !colors.type_.is_empty() {
                push_colored(&mut out, &ident, &colors.type_);
            } else {
                out.push_str(&ident);
            }
            i = end;
            continue;
        }
        // 普通字符（ASCII 原样；多字节字符原样追加）
        if c < 0x80 {
            out.push(c as char);
            i += 1;
        } else {
            // 多字节 UTF-8：追加完整字符
            let ch = line[i..].chars().next().unwrap_or('\u{fffd}');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn push_colored(out: &mut String, text: &str, sgr: &str) {
    if sgr.is_empty() {
        out.push_str(text);
    } else {
        out.push_str(&format!("\u{1b}[{sgr}m"));
        out.push_str(text);
        out.push_str("\u{1b}[0m");
    }
}

fn collect_string(line: &str, start: usize, quote: char) -> (usize, &str) {
    let bytes = line.as_bytes();
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if bytes[i] == quote as u8 {
            i += 1;
            return (i, &line[start..i]);
        }
        i += 1;
    }
    (bytes.len(), &line[start..])
}

fn collect_number(line: &str, start: usize) -> (usize, &str) {
    let bytes = line.as_bytes();
    let mut i = start;
    if bytes.get(i) == Some(&b'-') {
        i += 1;
    }
    // 0x / 0b / 0o 前缀
    if bytes.get(i) == Some(&b'0')
        && matches!(
            bytes.get(i + 1),
            Some(b'x') | Some(b'X') | Some(b'b') | Some(b'B') | Some(b'o') | Some(b'O')
        )
    {
        i += 2;
        while i < bytes.len() && (bytes[i].is_ascii_hexdigit() || bytes[i] == b'_') {
            i += 1;
        }
        return (i, &line[start..i]);
    }
    while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'_' || bytes[i] == b'.') {
        i += 1;
    }
    (i, &line[start..i])
}

fn collect_ident(line: &str, start: usize) -> (usize, String) {
    let bytes = line.as_bytes();
    let mut i = start;
    while i < bytes.len() && (bytes[i] == b'_' || bytes[i].is_ascii_alphanumeric()) {
        i += 1;
    }
    (i, line[start..i].to_string())
}

fn is_after_operator(out: &str) -> bool {
    let last = out.chars().last();
    matches!(
        last,
        Some('=') | Some('(') | Some(',') | Some('[') | Some('{') | None | Some(' ')
    )
}

fn is_type_name(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_uppercase())
}

/// 语言 → 关键字表（高频语言覆盖）。
fn keywords_for(lang: &str) -> &'static [&'static str] {
    match lang {
        "rust" | "rs" => &[
            "fn", "let", "mut", "if", "else", "match", "for", "while", "loop", "struct", "enum",
            "impl", "trait", "pub", "use", "mod", "return", "as", "where", "async", "await",
            "move", "ref", "self", "Self", "crate", "super", "const", "static", "type", "unsafe",
            "extern", "dyn", "box", "break", "continue", "in",
        ],
        "python" | "py" => &[
            "def", "class", "if", "else", "elif", "for", "while", "return", "import", "from", "as",
            "try", "except", "finally", "with", "lambda", "None", "True", "False", "and", "or",
            "not", "in", "is", "yield", "global", "nonlocal", "pass", "break", "continue", "raise",
            "assert", "del", "async", "await",
        ],
        "javascript" | "js" | "typescript" | "ts" => &[
            "function",
            "const",
            "let",
            "var",
            "if",
            "else",
            "for",
            "while",
            "return",
            "class",
            "extends",
            "new",
            "this",
            "typeof",
            "instanceof",
            "async",
            "await",
            "import",
            "export",
            "from",
            "default",
            "try",
            "catch",
            "finally",
            "throw",
            "switch",
            "case",
            "break",
            "continue",
            "null",
            "undefined",
            "true",
            "false",
            "void",
            "delete",
            "in",
            "of",
            "yield",
            "static",
            "public",
            "private",
        ],
        "go" | "golang" => &[
            "func",
            "var",
            "const",
            "type",
            "struct",
            "interface",
            "if",
            "else",
            "for",
            "range",
            "return",
            "package",
            "import",
            "go",
            "defer",
            "chan",
            "select",
            "case",
            "switch",
            "break",
            "continue",
            "map",
            "nil",
            "true",
            "false",
        ],
        "bash" | "sh" | "shell" | "zsh" => &[
            "if", "then", "else", "elif", "fi", "for", "do", "done", "while", "case", "esac",
            "function", "return", "local", "export", "echo", "read", "in", "break", "continue",
            "exit", "source",
        ],
        "json" => &["true", "false", "null"],
        "yaml" | "yml" => &["true", "false", "null", "yes", "no"],
        _ => &[],
    }
}

/// 语言 → 行注释前缀。
fn comment_for(lang: &str) -> Option<&'static str> {
    match lang {
        "rust" | "rs" | "js" | "typescript" | "ts" | "javascript" | "go" | "golang" => Some("//"),
        "python" | "py" | "bash" | "sh" | "shell" | "zsh" | "yaml" | "yml" | "toml" => Some("#"),
        _ => None,
    }
}

/// 语言 → 块注释（开始, 结束）。
fn block_comment_for(lang: &str) -> (Option<&'static str>, Option<&'static str>) {
    match lang {
        "rust" | "rs" | "js" | "javascript" | "ts" | "typescript" | "go" | "golang" => {
            (Some("/*"), Some("*/"))
        }
        "python" | "py" => (Some("\"\"\""), Some("\"\"\"")),
        _ => (None, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colors() -> HighlightColors {
        HighlightColors {
            comment: "38;2;150;160;164".to_string(),
            keyword: "38;2;105;173;208".to_string(),
            string: "38;2;229;196;122".to_string(),
            number: "38;2;104;183;141".to_string(),
            function: "38;2;229;197;120".to_string(),
            type_: "38;2;180;160;220".to_string(),
        }
    }

    #[test]
    fn rust_keyword_string_comment() {
        let c = colors();
        let mut st = BlockCommentState::default();
        let out = highlight_line("let x = \"hi\"; // comment", "rust", &c, &mut st);
        assert!(
            out.contains("\u{1b}[38;2;105;173;208mlet\u{1b}[0m"),
            "关键字着色: {out:?}"
        );
        assert!(
            out.contains("\u{1b}[38;2;229;196;122m\"hi\"\u{1b}[0m"),
            "字符串着色: {out:?}"
        );
        assert!(
            out.contains("\u{1b}[38;2;150;160;164m// comment\u{1b}[0m"),
            "注释着色: {out:?}"
        );
        assert!(!st.in_block);
    }

    #[test]
    fn rust_block_comment_multiline() {
        let c = colors();
        let mut st = BlockCommentState::default();
        let _l1 = highlight_line("/* start", "rust", &c, &mut st);
        assert!(st.in_block, "块注释应进入跨行状态");
        let l2 = highlight_line("still inside */ end", "rust", &c, &mut st);
        assert!(
            l2.contains("\u{1b}[38;2;150;160;164m"),
            "续行注释染色: {l2:?}"
        );
        assert!(!st.in_block, "块注释应结束");
    }

    #[test]
    fn python_hash_comment_and_string() {
        let c = colors();
        let mut st = BlockCommentState::default();
        let out = highlight_line("x = 'hello' # py", "python", &c, &mut st);
        assert!(
            out.contains("\u{1b}[38;2;229;196;122m'hello'\u{1b}[0m"),
            "字符串着色: {out:?}"
        );
        assert!(
            out.contains("\u{1b}[38;2;150;160;164m# py\u{1b}[0m"),
            "注释着色: {out:?}"
        );
    }

    #[test]
    fn function_name_detected() {
        let c = colors();
        let mut st = BlockCommentState::default();
        let out = highlight_line("fn main()", "rust", &c, &mut st);
        assert!(
            out.contains("\u{1b}[38;2;105;173;208mfn\u{1b}[0m"),
            "关键字 fn: {out:?}"
        );
        assert!(
            out.contains("\u{1b}[38;2;229;197;120mmain\u{1b}[0m"),
            "函数名 main: {out:?}"
        );
    }

    #[test]
    fn number_highlighted() {
        let c = colors();
        let mut st = BlockCommentState::default();
        let out = highlight_line("let x = 42;", "rust", &c, &mut st);
        assert!(
            out.contains("\u{1b}[38;2;104;183;141m42\u{1b}[0m"),
            "数字着色: {out:?}"
        );
    }

    #[test]
    fn unknown_language_fallback() {
        let c = colors();
        let mut st = BlockCommentState::default();
        let out = highlight_line("some unknown code", "brainfuck", &c, &mut st);
        assert_eq!(out, "some unknown code", "未知语言原样返回");
    }

    #[test]
    fn empty_colors_fallback() {
        let c = HighlightColors::default();
        let mut st = BlockCommentState::default();
        let out = highlight_line("let x = 1;", "rust", &c, &mut st);
        assert_eq!(out, "let x = 1;", "空配色原样返回");
    }

    #[test]
    fn hex_number() {
        let c = colors();
        let mut st = BlockCommentState::default();
        let out = highlight_line("let x = 0xFF;", "rust", &c, &mut st);
        assert!(
            out.contains("\u{1b}[38;2;104;183;141m0xFF\u{1b}[0m"),
            "十六进制着色: {out:?}"
        );
    }

    #[test]
    fn type_name_detected() {
        let c = colors();
        let mut st = BlockCommentState::default();
        let out = highlight_line("let x = MyType;", "rust", &c, &mut st);
        assert!(
            out.contains("\u{1b}[38;2;180;160;220mMyType\u{1b}[0m"),
            "类型名着色: {out:?}"
        );
    }

    /// #161 覆盖：各语言关键字表。
    #[test]
    fn all_languages_keyword_coverage() {
        let c = colors();
        let cases = [
            ("python", "def main():", "def"),
            ("py", "import os", "import"),
            ("javascript", "function foo()", "function"),
            ("js", "const x = 1", "const"),
            ("typescript", "class Foo", "class"),
            ("ts", "let x = null", "let"),
            ("go", "func main()", "func"),
            ("golang", "package main", "package"),
            ("bash", "if true; then fi", "if"),
            ("sh", "echo hello", "echo"),
            ("shell", "local x=1", "local"),
            ("zsh", "export PATH", "export"),
            ("json", "true", "true"),
            ("yaml", "key: null", "null"),
            ("yml", "yes: no", "yes"),
        ];
        for (lang, line, kw) in cases {
            let mut st = BlockCommentState::default();
            let out = highlight_line(line, lang, &c, &mut st);
            assert!(
                out.contains(&format!("38;2;105;173;208m{kw}")),
                "{lang} 关键字 {kw} 未着色: {out:?}"
            );
        }
    }

    /// #161 覆盖：各语言行注释前缀。
    #[test]
    fn all_languages_comment_prefix() {
        let c = colors();
        let cases = [
            ("rust", "// c"),
            ("rs", "// c"),
            ("python", "# c"),
            ("py", "# c"),
            ("js", "// c"),
            ("javascript", "// c"),
            ("ts", "// c"),
            ("typescript", "// c"),
            ("go", "// c"),
            ("golang", "// c"),
            ("bash", "# c"),
            ("sh", "# c"),
            ("shell", "# c"),
            ("zsh", "# c"),
            ("yaml", "# c"),
            ("yml", "# c"),
            ("toml", "# c"),
        ];
        for (lang, line) in cases {
            let mut st = BlockCommentState::default();
            let out = highlight_line(line, lang, &c, &mut st);
            assert!(
                out.contains("38;2;150;160;164m"),
                "{lang} 注释未着色: {out:?}"
            );
        }
    }

    /// #161 覆盖：块注释（rust/python/js/go）。
    #[test]
    fn block_comment_languages() {
        let c = colors();
        for lang in [
            "rust",
            "js",
            "javascript",
            "go",
            "golang",
            "ts",
            "typescript",
        ] {
            let mut st = BlockCommentState::default();
            let _l1 = highlight_line("/* start", lang, &c, &mut st);
            assert!(st.in_block, "{lang} 块注释应进入");
            let l2 = highlight_line("end */ x", lang, &c, &mut st);
            assert!(!st.in_block, "{lang} 块注释应结束: {l2:?}");
        }
        let mut st = BlockCommentState::default();
        let _l1 = highlight_line("\"\"\" start", "python", &c, &mut st);
        assert!(st.in_block, "python 块注释应进入");
        let l2 = highlight_line("end \"\"\"", "python", &c, &mut st);
        assert!(!st.in_block, "python 块注释应结束: {l2:?}");
    }

    /// #161 覆盖：字符串（单引号 + 反引号）+ 负数 + 多字节。
    #[test]
    fn string_and_edge_cases() {
        let c = colors();
        let mut st = BlockCommentState::default();
        let out = highlight_line("x = 'single'", "python", &c, &mut st);
        assert!(
            out.contains("38;2;229;196;122m'single'"),
            "单引号字符串: {out:?}"
        );
        let out2 = highlight_line("const t = `back`;", "js", &c, &mut st);
        assert!(
            out2.contains("38;2;229;196;122m`back`"),
            "反引号字符串: {out2:?}"
        );
        let out3 = highlight_line("let x = -42;", "rust", &c, &mut st);
        assert!(out3.contains("38;2;104;183;141m-42"), "负数着色: {out3:?}");
        let out4 = highlight_line("let 中文 = 1;", "rust", &c, &mut st);
        assert!(out4.contains("中文"), "多字节字符保留: {out4:?}");
    }

    /// 转义字符串内引号不提前闭合。
    #[test]
    fn escaped_quote_in_string() {
        let c = colors();
        let mut st = BlockCommentState::default();
        let out = highlight_line(r#"let s = "a\"b";"#, "rust", &c, &mut st);
        assert!(
            out.contains(r#"38;2;229;196;122m"a\"b""#),
            "转义引号应保持在字符串内: {out:?}"
        );
    }

    /// 浮点数 + 下划线分隔数字。
    #[test]
    fn float_and_underscore_numbers() {
        let c = colors();
        let mut st = BlockCommentState::default();
        let out = highlight_line("let x = 3.14;", "rust", &c, &mut st);
        assert!(out.contains("38;2;104;183;141m3.14"), "浮点: {out:?}");
        let out2 = highlight_line("let n = 1_000_000;", "rust", &c, &mut st);
        assert!(
            out2.contains("38;2;104;183;141m1_000_000"),
            "下划线数字: {out2:?}"
        );
    }

    /// 二进制和八进制前缀。
    #[test]
    fn binary_and_octal_prefix() {
        let c = colors();
        let mut st = BlockCommentState::default();
        let out = highlight_line("let b = 0b1010;", "rust", &c, &mut st);
        assert!(out.contains("38;2;104;183;141m0b1010"), "二进制: {out:?}");
        let out2 = highlight_line("let o = 0o777;", "rust", &c, &mut st);
        assert!(out2.contains("38;2;104;183;141m0o777"), "八进制: {out2:?}");
    }

    /// 函数调用（标识符后紧跟括号）。
    #[test]
    fn function_call_detected() {
        let c = colors();
        let mut st = BlockCommentState::default();
        let out = highlight_line("foo(x, y)", "rust", &c, &mut st);
        assert!(
            out.contains("38;2;229;197;120mfoo"),
            "函数调用应着色: {out:?}"
        );
    }

    /// 块注释未闭合时持续到下一行。
    #[test]
    fn unclosed_block_comment_spans_lines() {
        let c = colors();
        let mut st = BlockCommentState::default();
        let _l1 = highlight_line("/* start", "rust", &c, &mut st);
        assert!(st.in_block);
        let l2 = highlight_line("still in block", "rust", &c, &mut st);
        assert!(
            l2.contains("38;2;150;160;164m"),
            "块注释续行应染色: {l2:?}"
        );
        assert!(st.in_block, "仍未闭合");
        let l3 = highlight_line("end */ code", "rust", &c, &mut st);
        assert!(!st.in_block, "闭合后退出");
        assert!(
            l3.contains("38;2;150;160;164m"),
            "闭合行仍含注释色: {l3:?}"
        );
    }

    /// Python 三引号块注释跨行。
    #[test]
    fn python_triple_quote_block_comment() {
        let c = colors();
        let mut st = BlockCommentState::default();
        let _l1 = highlight_line(r#"x = """ doc"#, "python", &c, &mut st);
        assert!(st.in_block, "三引号应进入块注释");
        let l2 = highlight_line("inside", "python", &c, &mut st);
        assert!(
            l2.contains("38;2;150;160;164m"),
            "三引号内行应染色: {l2:?}"
        );
        let l3 = highlight_line(r#"end """ "#, "python", &c, &mut st);
        let _ = l3;
        assert!(!st.in_block, "三引号应闭合");
    }

    /// `push_colored` 空色降级——原样输出。
    #[test]
    fn push_colored_empty_sgr_passthrough() {
        let mut out = String::new();
        push_colored(&mut out, "hello", "");
        assert_eq!(out, "hello");
        push_colored(&mut out, "world", "1;31");
        assert!(out.contains("\u{1b}[1;31mworld\u{1b}[0m"));
    }

    /// `collect_string` 到行尾未闭合。
    #[test]
    fn collect_string_unclosed_to_eol() {
        let (end, body) = collect_string(r#""unterminated"#, 0, '"');
        assert_eq!(end, 13);
        assert_eq!(body, r#""unterminated"#);
    }

    /// `collect_ident` 含下划线和数字。
    #[test]
    fn collect_ident_with_underscore_and_digits() {
        let (end, ident) = collect_ident("foo_bar123 rest", 0);
        assert_eq!(ident, "foo_bar123");
        assert_eq!(end, 10);
    }

    /// `is_after_operator` 各分支。
    #[test]
    fn is_after_operator_matrix() {
        assert!(is_after_operator("= "));
        assert!(is_after_operator("("));
        assert!(is_after_operator(","));
        assert!(is_after_operator("["));
        assert!(is_after_operator("{"));
        assert!(is_after_operator(""));
        assert!(!is_after_operator("x"));
    }

    /// `is_type_name` 判断。
    #[test]
    fn is_type_name_matrix() {
        assert!(is_type_name("MyType"));
        assert!(is_type_name("Vec"));
        assert!(!is_type_name("lowercase"));
        assert!(!is_type_name(""));
    }

    /// `HighlightColors::active` 判断。
    #[test]
    fn active_when_any_color_set() {
        assert!(!HighlightColors::default().active(), "全空 ⇒ 不激活");
        let mut c = HighlightColors::default();
        c.comment = "1".into();
        assert!(c.active(), "有 comment ⇒ 激活");
    }

    /// `keywords_for` 各语言返回非空（json/yaml 也覆盖）。
    #[test]
    fn keywords_for_known_languages() {
        assert!(!keywords_for("rust").is_empty());
        assert!(!keywords_for("python").is_empty());
        assert!(!keywords_for("js").is_empty());
        assert!(!keywords_for("go").is_empty());
        assert!(!keywords_for("bash").is_empty());
        assert!(!keywords_for("json").is_empty());
        assert!(!keywords_for("yaml").is_empty());
        assert!(keywords_for("brainfuck").is_empty(), "未知语言返回空");
    }

    /// `comment_for` 各语言。
    #[test]
    fn comment_for_matrix() {
        assert_eq!(comment_for("rust"), Some("//"));
        assert_eq!(comment_for("python"), Some("#"));
        assert_eq!(comment_for("bash"), Some("#"));
        assert_eq!(comment_for("toml"), Some("#"));
        assert_eq!(comment_for("brainfuck"), None);
    }

    /// `block_comment_for` 各语言。
    #[test]
    fn block_comment_for_matrix() {
        assert_eq!(block_comment_for("rust"), (Some("/*"), Some("*/")));
        assert_eq!(block_comment_for("python"), (Some("\"\"\""), Some("\"\"\"")));
        assert_eq!(block_comment_for("bash"), (None, None));
    }

    /// 行内块注释（同行开始和结束）。
    #[test]
    fn inline_block_comment() {
        let c = colors();
        let mut st = BlockCommentState::default();
        let out = highlight_line("let x = 1; /* inline */ y", "rust", &c, &mut st);
        assert!(
            out.contains("38;2;150;160;164m/* inline */"),
            "行内块注释染色: {out:?}"
        );
        assert!(!st.in_block, "行内块注释不跨行");
    }

    /// 空行原样返回。
    #[test]
    fn empty_line() {
        let c = colors();
        let mut st = BlockCommentState::default();
        let out = highlight_line("", "rust", &c, &mut st);
        assert_eq!(out, "");
    }

    /// 运算符后的负数不被误识别为标识符。
    #[test]
    fn negative_after_operator() {
        let c = colors();
        let mut st = BlockCommentState::default();
        let out = highlight_line("let x = -5;", "rust", &c, &mut st);
        assert!(
            out.contains("38;2;104;183;141m-5"),
            "运算符后负数: {out:?}"
        );
    }

    /// 字符串后紧跟标识符不混淆。
    #[test]
    fn string_followed_by_identifier() {
        let c = colors();
        let mut st = BlockCommentState::default();
        let out = highlight_line(r#"let s = "hi" + x;"#, "rust", &c, &mut st);
        assert!(out.contains(r#"38;2;229;196;122m"hi""#), "字符串: {out:?}");
        assert!(out.contains("38;2;105;173;208mlet"), "关键字: {out:?}");
    }

    /// `collect_number` 从负号开始。
    #[test]
    fn collect_number_from_minus() {
        let (end, body) = collect_number("-42abc", 0);
        assert_eq!(body, "-42");
        assert_eq!(end, 3);
    }
}
