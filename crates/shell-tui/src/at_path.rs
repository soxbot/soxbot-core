//! `@path` 附件语法（**#149 P4a**）：输入行 → 附件 token + 文本。
//!
//! 语义与 `-p` 面（#132）**同源**：`@path` ⇒ 附件；`@@x` ⇒ 字面 `@x`；孤立 `@` 不猜。
//! 差别只在**载体**：`-p` 面是裸位置参数（argv token），TUI 面是**输入行**（可能带空格）。
//! 故 TUI 侧以**空白分词**（`空-agnostic`）：`看看 @a.md 和 @img/x.png` ⇒ 两个附件
//! + 文本「看看 和」。
//!
//! ★ **单一真源**：分类口径（`@@` 转义 / 孤立 `@` 不猜 / 空路径不猜）与
//! `soxbot_cli::args::classify_positional` 必须一致——本模块是 shell-tui 侧的无 IO 副本
//! （shell-tui **不依赖 cli**，层次方向不可反），两侧行为由各自的测试钉住同一组用例。

/// 一个 token 的分类结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Token {
    /// `@path` ⇒ 附件（原样路径，未解析/未校验——沙箱与读取属组装侧）。
    Attachment(String),
    /// 普通文本（含 `@@x` 还原后的 `@x`）。
    Text(String),
}

/// 输入行的解析结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AtArgs {
    /// `@path` 附件（**按出现序**）。
    pub attachments: Vec<String>,
    /// 其余文本（按出现序拼接，单空格分隔；`@@x` 已还原为 `@x`）。
    pub text: String,
}

/// 分类**一个** token（空白分词后的单元）。
///
/// 与 `args::classify_positional` 同口径：`@@x` ⇒ 字面；`@` 或 `@` + 空 ⇒ 不猜（文本）。
#[must_use]
pub fn classify_token(token: &str) -> Token {
    if let Some(rest) = token.strip_prefix("@@") {
        return Token::Text(format!("@{rest}"));
    }
    match token.strip_prefix('@') {
        Some(p) if !p.is_empty() => Token::Attachment(p.to_string()),
        _ => Token::Text(token.to_string()),
    }
}

/// 解析整行：按**空白**分词，分离附件与文本（顺序各自保真）。
///
/// 空行 ⇒ 全空（零行为变化：无 `@` 的输入 `text` 即 trim 后的原文）。
#[must_use]
pub fn parse(line: &str) -> AtArgs {
    let mut out = AtArgs::default();
    // #166 复查：换行**不是**词界——多行输入（粘贴 / Ctrl+J / `\` 续行）的行结构必须在
    // `text` 里保真（回显与 prompt 同源）。空白折叠只发生在**行内**；
    // 行界用 `\n` 重组（`bar(Role::User, …)` 色条按行渲染，行界可见）。
    let mut lines: Vec<String> = Vec::new();
    for raw_line in line.split('\n') {
        let mut words: Vec<String> = Vec::new();
        for tok in raw_line.split_whitespace() {
            match classify_token(tok) {
                Token::Attachment(p) => out.attachments.push(p),
                Token::Text(s) => words.push(s),
            }
        }
        // 行内连续空白折叠为单空格；空行保空（连续 `\n\n` ⇒ 段落分隔保留）。
        lines.push(words.join(" "));
    }
    // 逐行 join 后整体 trim（与旧行为对齐：首尾空白仍剥）。
    out.text = lines.join("\n").trim().to_string();
    out
}

/// **#149 P4a**：`@` 前缀补全的**触发上下文**。
///
/// - `start`：`@` 在输入行里的**字节下标**（`insert` 的替换起点）；
/// - `prefix`：`@` 之后的已输入路径前缀（过滤用；可空 = 刚敲 `@`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtPrefix {
    pub start: usize,
    pub prefix: String,
}

/// 求「光标处是否正在补 `@path`」（pi `extractAtPrefix` 同口径）。
///
/// 规则：取光标所在 token 的起点到光标之间的文本；必须以 `@` 开头且**尚未闭合**
/// （剩余部分不含空白）；`@@`（转义字面量）**不触发**补全（它永远不是路径）。
/// 不满足 ⇒ `None`（不弹菜单）。
#[must_use]
pub fn at_prefix(line: &str, cursor: usize) -> Option<AtPrefix> {
    // `cursor` 以**字节**计（调用方口径）；非 char 边界 ⇒ 不猜（不 panic）。
    if cursor > line.len() || !line.is_char_boundary(cursor) {
        return None;
    }
    let before = &line[..cursor];
    // token 起点：自光标向前找到首个空白（含行首）。
    let start = before
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_whitespace())
        .map_or(0, |(i, c)| i + c.len_utf8());
    let tok = &line[start..cursor];
    let rest = tok.strip_prefix('@')?;
    // `@@` ⇒ 字面量，不补；空 token（行首非 @）已由 strip_prefix 排除。
    if rest.starts_with('@') {
        return None;
    }
    Some(AtPrefix {
        start,
        prefix: rest.to_string(),
    })
}

/// 补全候选的一个**路径条目**（由 cli 侧读盘后喂入；本模块不做 IO）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathEntry {
    /// 相对/绝对路径文本（用于匹配与插入）。
    pub path: String,
    /// 目录 ⇒ 插入时补尾 `/`（继续下一级）。
    pub is_dir: bool,
}

/// 生成 `@path` 候选的显示名 + 插入文本（**纯函数**，可测）。
///
/// - `insert` 用**补全后的路径**替换 `@` 之后的整段前缀（调用方负责按 [`AtPrefix::start`]
///   拼接，保持 `@` 本身不动）；
/// - 目录 ⇒ 插入文本补尾 `/`（插入后继续补下一级；**不**自动列出子项）；
/// - 显示名 = 路径本身（pi 菜单也是路径）。
#[must_use]
pub fn path_candidates(
    entries: &[PathEntry],
    prefix: &str,
    max: usize,
) -> Vec<crate::slash::Candidate> {
    entries
        .iter()
        .filter(|e| prefix.is_empty() || e.path.starts_with(prefix))
        .take(max)
        .map(|e| {
            let mut insert = e.path.clone();
            if e.is_dir && !insert.ends_with('/') {
                insert.push('/');
            }
            // **T6-1**：附属说明三语化（目录/文件）。
            let desc = if e.is_dir {
                crate::strs::PATH_DIR.current()
            } else {
                crate::strs::PATH_FILE.current()
            };
            crate::slash::Candidate {
                insert,
                label: e.path.clone(),
                desc: Some(desc.to_string()),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 分类口径与 `args::classify_positional` **逐例对齐**（#132 T4.1 同一组用例）。
    #[test]
    fn classify_matches_args_face() {
        assert_eq!(classify_token("@a.md"), Token::Attachment("a.md".into()));
        assert_eq!(
            classify_token("@../x.png"),
            Token::Attachment("../x.png".into())
        );
        assert_eq!(classify_token("@@a.md"), Token::Text("@a.md".into()));
        assert_eq!(
            classify_token("@"),
            Token::Text("@".into()),
            "孤立 @ 不猜路径"
        );
        assert_eq!(classify_token("plain"), Token::Text("plain".into()));
    }

    /// 整行解析：附件与文本**各自保真**（顺序、单空格规整）。
    #[test]
    fn parse_splits_attachments_from_text() {
        let a = parse("看看 @a.md 和 @docs/img/x.png 再说");
        assert_eq!(a.attachments, ["a.md", "docs/img/x.png"]);
        assert_eq!(a.text, "看看 和 再说");
        // `@@` 还原成字面 `@`，**不进附件**。
        let b = parse("正文 @@not-a-file");
        assert!(b.attachments.is_empty(), "{b:?}");
        assert_eq!(b.text, "正文 @not-a-file");
        // 无 `@` ⇒ 文本 = trim 后原文（零行为变化）。
        let c = parse("  纯粹的 对话文本  ");
        assert!(c.attachments.is_empty());
        assert_eq!(c.text, "纯粹的 对话文本");
        // 空行。
        assert_eq!(parse("   "), AtArgs::default());
    }

    /// #166 复查（用户实测报告「输入回显丢换行」）：多行输入的行结构必须保真。
    /// 旧行为（`split_whitespace` 全行分词）把 `\n` 当空白吃掉 → 回显压成一行。
    #[test]
    fn parse_preserves_newline_structure_in_text() {
        // 两行文本（粘贴 / Ctrl+J / `\` 续行产物）——换行保留。
        let a = parse("第一行\n第二行");
        assert_eq!(a.text, "第一行\n第二行");
        // 多行 + 附件混排：附件照提，行界保真。
        let b = parse("看这个 @a.md\n再看 @b.png\n谢谢");
        assert_eq!(b.attachments, ["a.md", "b.png"]);
        assert_eq!(b.text, "看这个\n再看\n谢谢");
        // 行内空白仍折叠（既有口径不变）。
        let c = parse("行内   连续\t空白");
        assert_eq!(c.text, "行内 连续 空白");
        // 空行保留为段落分隔（连续 `\n\n`）。
        let d = parse("段落一\n\n段落二");
        assert_eq!(d.text, "段落一\n\n段落二");
        // 首尾空白仍 trim（既有口径不变）。
        let e = parse("  首尾\n换行  ");
        assert_eq!(e.text, "首尾\n换行");
    }

    /// 触发上下文：光标处 token 以 `@` 开头 ⇒ 给出替换起点与前缀（pi `extractAtPrefix`）。
    #[test]
    fn at_prefix_detects_the_token_under_cursor() {
        // 行尾（最常见）。
        assert_eq!(
            at_prefix("@", 1),
            Some(AtPrefix {
                start: 0,
                prefix: String::new()
            })
        );
        assert_eq!(
            at_prefix("@doc", 4),
            Some(AtPrefix {
                start: 0,
                prefix: "doc".into()
            })
        );
        // 第二个 token ⇒ 起点在空格之后（`看` 占 3 字节 ⇒ `@` 在字节 4）。
        assert_eq!(
            at_prefix("看 @docs/cr", 12),
            Some(AtPrefix {
                start: 4,
                prefix: "docs/cr".into()
            })
        );
        // `@@`（转义字面量）不触发；非 `@` token 不触发；空白后（token 之外）不触发。
        assert_eq!(at_prefix("@@a", 3), None);
        assert_eq!(at_prefix("plain", 5), None);
        assert_eq!(at_prefix("@a ", 3), None, "空格已闭合 token");
        // 光标越界 / 非 char 边界 ⇒ **不猜**（不 panic——字节下标来自渲染层，必须防御）。
        assert_eq!(at_prefix("@a", 99), None);
        assert_eq!(at_prefix("看 @a", 1), None, "落在宽字符中间");
    }

    /// 候选：前缀过滤 + 目录补尾 `/` + 上限（**纯函数**）。
    #[test]
    fn path_candidates_filter_and_mark_dirs() {
        let _lock = crate::strs::test_lock_lang();
        let entries = vec![
            PathEntry {
                path: "docs/".into(),
                is_dir: true,
            },
            PathEntry {
                path: "README.md".into(),
                is_dir: false,
            },
            PathEntry {
                path: "docs-guide.md".into(),
                is_dir: false,
            },
        ];
        // 空前缀 ⇒ 全给（`@` 刚敲下）。
        let all = path_candidates(&entries, "", 5);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].insert, "docs/", "目录补尾斜杠");
        assert_eq!(all[0].desc.as_deref(), Some("目录"));
        assert_eq!(all[1].insert, "README.md", "文件原样");
        assert_eq!(all[1].desc.as_deref(), Some("文件"));
        // 前缀过滤 + 上限。
        let d = path_candidates(&entries, "docs", 5);
        assert_eq!(d.len(), 2, "docs/ 与 docs-guide.md：{d:?}");
        assert_eq!(path_candidates(&entries, "", 1).len(), 1, "上限截断");
        assert!(path_candidates(&entries, "nope", 5).is_empty());
    }
}
