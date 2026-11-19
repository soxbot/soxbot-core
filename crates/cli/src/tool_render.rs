//! 工具块呈现层（#136 TUI-4）：**逐工具调用行摘要 + 结果预览 + 三态背景**。
//!
//! 口径来源 = pi（逐条对照，非自拟）：
//! - 调用行：`core/tools/renderers/*.js` 的 `renderCall`（`$ cmd` / `ls <path>` /
//!   `grep /pat/ in <path>` / `find <pat> in <path>` / `read <path>:a-b` /
//!   `write <path>` / `edit <path>`）；无专属渲染器 ⇒ `render-utils.js::formatToolCallWithArgs`
//!   （`名称` + `key=value`，折叠时整行截 100 字符、展开时每参数一行）。
//! - 结果预览行数：`tool-execution.js::FALLBACK_PREVIEW_LINES = 10`；`ls`/`find` 20、
//!   `grep` 15、`read`/`write` 10、shell **5 且保留末尾**。
//! - 溢出提示：`... (N more lines, <键> to expand)`（`muted`；键名 `dim`）。
//! - 三态背景：`toolPendingBg` / `toolSuccessBg` / `toolErrorBg`（pi `Box(1,1)` 包住 ⇒
//!   左侧 1 空格缩进、整行铺满背景）。
//! - `read` 折叠态**不显示结果**（pi `formatReadResult`：`if (!expanded && !isError) return ""`）；
//!   `write` 折叠态显示**待写入内容**（来自 args，不是结果）。
//!
//! 差异（登记于 ADR-023 D-14～D-18）：本仓工具名原样显示（`fs_list` 而非 pi 的 `ls`）；
//! 编辑类工具的差异只用 `-`/`+` 逐行呈现（pi 有独立 diff 组件）；本仓无
//! `details.truncation` 结构化截断警告（工具摘要已自带说明）。

use serde_json::Value;
use soxbot_core::i18n::Key;

/// 折叠态预览行数（pi 表）。
#[must_use]
pub fn preview_lines(name: &str) -> usize {
    match name {
        "fs_list" | "search_find" | "search_glob" => 20,
        "search_grep" => 15,
        "bash" => 5,
        "fs_read" | "fs_write" => 10,
        _ => 10,
    }
}

/// shell 类预览**保留末尾**（pi `VisualLinePreview{keep:"end"}`——命令输出最重要的是最后几行）。
#[must_use]
pub fn keeps_tail(name: &str) -> bool {
    name == "bash"
}

/// 折叠态是否显示结果（pi `read` 折叠时不显示：文件内容模型侧已有）。
#[must_use]
pub fn shows_result_when_collapsed(name: &str) -> bool {
    name != "fs_read"
}

/// 工具结局（`duration_ms = 0` ⇒ 不显示耗时段）。
#[derive(Debug, Clone, Copy)]
pub struct ToolOutcome<'a> {
    pub ok: bool,
    pub summary: &'a str,
    pub duration_ms: u64,
}

/// 耗时（pi `bash.js::formatDuration` 逐档照抄）。
#[must_use]
pub fn format_duration(ms: u64) -> String {
    let seconds = ms as f64 / 1000.0;
    if seconds < 60.0 {
        return format!("{seconds:.1}s");
    }
    let total = ms / 1000;
    let (m, s) = (total / 60, total % 60);
    if m < 60 {
        return format!("{m}m {s}s");
    }
    format!("{}h {}m {s}s", m / 60, m % 60)
}

/// **#167 S3**：执行中「已运行」时长（秒级推进；`<1s` 显示 `0s`）。
///
/// 与 [`format_duration`] 的区别：终态耗时按 pi 口径保留一位小数（`1.5s`），
/// 而执行中每帧刷新的读数用整秒（`47s` / `1m 3s`），避免小数位高频抖动。
#[must_use]
pub fn format_elapsed_secs(ms: u64) -> String {
    let total = ms / 1000;
    let (m, s) = (total / 60, total % 60);
    if m < 60 {
        return format!("{m}m {s}s").trim_start_matches("0m ").to_string();
    }
    format!("{}h {}m {s}s", m / 60, m % 60)
}

/// 取字符串参数（pi `str()`：非字符串 ⇒ `None` = 参数非法；缺省/`null` ⇒ `Some("")`）。
fn s(args: &Value, key: &str) -> Option<String> {
    match args.get(key) {
        None => Some(String::new()),
        Some(Value::Null) => Some(String::new()),
        Some(Value::String(v)) => Some(v.clone()),
        Some(_) => None,
    }
}

/// `~` 缩写（判前缀，不做子串替换）。
fn short_path(p: &str, home: Option<&str>) -> String {
    let Some(h) = home.filter(|h| !h.is_empty()) else {
        return p.to_string();
    };
    match std::path::Path::new(p).strip_prefix(std::path::Path::new(h)) {
        Ok(rel) if rel.as_os_str().is_empty() => "~".to_string(),
        Ok(rel) => format!("~/{}", rel.display()),
        Err(_) => p.to_string(),
    }
}

/// 通用兜底调用行（pi `formatToolCallWithArgs` 折叠形态：`key=value` + 100 字符截断）。
fn generic_call(name: &str, args: &Value) -> String {
    // pi `formatToolCallWithArgs`：对象 ⇒ 逐键；**空对象/`null` ⇒ 仅标题**；
    // 非对象 ⇒ 整块挂到 `args` 键。值一律走 `JSON.stringify` 等价形态
    //（serde_json 的 `Display` = 紧凑 JSON：字符串带引号、对象/数组保持结构）。
    let entries: Vec<(String, String)> = match args {
        Value::Object(m) => m.iter().map(|(k, v)| (k.clone(), v.to_string())).collect(),
        Value::Null => Vec::new(),
        other => vec![("args".to_string(), other.to_string())],
    };
    if entries.is_empty() {
        return name.to_string();
    }
    let pairs = entries
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(" ");
    const COLLAPSED_ARGS_CHARS: usize = 100;
    if pairs.chars().count() > COLLAPSED_ARGS_CHARS {
        let cut: String = pairs.chars().take(COLLAPSED_ARGS_CHARS - 3).collect();
        format!("{name} {cut}...")
    } else {
        format!("{name} {pairs}")
    }
}

/// 调用行（pi 每工具 `renderCall` 的文本骨架，无色）。
#[must_use]
pub fn call_text(name: &str, args: &Value, home: Option<&str>) -> String {
    let path_at = |key: &str| -> String {
        match s(args, key) {
            Some(p) if p.is_empty() => ".".to_string(),
            Some(p) => short_path(&p, home),
            None => "[invalid arg]".to_string(),
        }
    };
    match name {
        "bash" => match s(args, "command") {
            Some(c) if c.is_empty() => "$ ...".to_string(),
            Some(c) => format!("$ {c}"),
            None => "$ [invalid arg]".to_string(),
        },
        "fetch" => match s(args, "url") {
            Some(u) if u.is_empty() => "fetch ...".to_string(),
            Some(u) => format!("fetch {u}"),
            None => "fetch [invalid arg]".to_string(),
        },
        "fs_read" => {
            let mut line = format!("fs_read {}", path_at("path"));
            let off = args.get("offset").and_then(Value::as_u64);
            let lim = args.get("limit").and_then(Value::as_u64);
            if off.is_some() || lim.is_some() {
                let start = off.unwrap_or(0) + 1;
                match lim {
                    Some(l) => line.push_str(&format!(":{start}-{}", start + l - 1)),
                    None => line.push_str(&format!(":{start}")),
                }
            }
            line
        }
        "fs_write" => format!("fs_write {}", path_at("path")),
        "fs_edit" => format!("fs_edit {}", path_at("path")),
        "fs_patch" => {
            let n = args
                .get("edits")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            Key::ToolFsPatchCount.render(crate::tui_style::lang(), &[&n.to_string()])
        }
        "fs_list" => format!("fs_list {}", path_at("path")),
        "search_find" => format!("search_find {} in {}", pattern_at(args), path_at("path")),
        "search_glob" => format!("search_glob {} in {}", pattern_at(args), path_at("path")),
        "search_grep" => {
            // pi `grep`：模式包在 `/…/` 里（`pattern === null` ⇔ 参数非法 ⇒ `[invalid arg]`）。
            let pat = match s(args, "pattern") {
                Some(p) => format!("/{p}/"),
                None => "[invalid arg]".to_string(),
            };
            let mut line = format!("search_grep {pat} in {}", path_at("path"));
            let lang = crate::tui_style::lang();
            if args.get("case_insensitive").and_then(Value::as_bool) == Some(true) {
                line.push_str(Key::ToolGrepIgnoreCase.get(lang));
            }
            if args.get("regex").and_then(Value::as_bool) == Some(true) {
                line.push_str(Key::ToolGrepRegex.get(lang));
            }
            line
        }
        "git" => {
            let sub = s(args, "subcommand").unwrap_or_else(|| "[invalid arg]".to_string());
            let extra = args
                .get("args")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str())
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default();
            let base = format!("git {sub} {extra}");
            let base = base.trim_end().to_string();
            match s(args, "path") {
                Some(p) if !p.is_empty() => format!("{base} ({})", short_path(&p, home)),
                _ => base,
            }
        }
        "web" => match s(args, "query") {
            Some(q) if q.is_empty() => "web ...".to_string(),
            Some(q) => format!("web {q}"),
            None => "web [invalid arg]".to_string(),
        },
        _ => generic_call(name, args),
    }
}

fn pattern_at(args: &Value) -> String {
    match s(args, "pattern") {
        Some(p) if p.is_empty() => "\"\"".to_string(),
        Some(p) => p,
        None => "[invalid arg]".to_string(),
    }
}

/// 调用行下方的**附加** args 预览（pi `write` 展示待写入内容、`edit` 展示差异）。
/// 返回 (行, 语义标记)——标记用于给每行选前景色。
fn args_extra(name: &str, args: &Value) -> Vec<(String, ExtraKind)> {
    match name {
        "fs_write" => match s(args, "content") {
            Some(c) if !c.is_empty() => c
                .lines()
                .map(|l| (l.to_string(), ExtraKind::Output))
                .collect(),
            _ => Vec::new(),
        },
        "fs_edit" => diff_of(
            s(args, "old_text").as_deref().unwrap_or(""),
            s(args, "new_text").as_deref().unwrap_or(""),
        ),
        "fs_patch" => {
            let mut out = Vec::new();
            if let Some(edits) = args.get("edits").and_then(Value::as_array) {
                for e in edits {
                    let p = e.get("path").and_then(Value::as_str).unwrap_or("");
                    if !p.is_empty() {
                        out.push((format!("{p}:"), ExtraKind::Output));
                    }
                    out.extend(diff_of(
                        e.get("old_text").and_then(Value::as_str).unwrap_or(""),
                        e.get("new_text").and_then(Value::as_str).unwrap_or(""),
                    ));
                }
            }
            out
        }
        _ => Vec::new(),
    }
}

/// `-旧` / `+新`（pi 用独立 diff 组件；本仓简化为逐行对照，见 ADR-023 D-16）。
fn diff_of(old: &str, new: &str) -> Vec<(String, ExtraKind)> {
    let mut out = Vec::new();
    for l in old.lines() {
        out.push((format!("-{l}"), ExtraKind::DiffDel));
    }
    for l in new.lines() {
        out.push((format!("+{l}"), ExtraKind::DiffAdd));
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExtraKind {
    /// 调用行（pi `toolTitle` + 粗体）。
    Title,
    Output,
    DiffDel,
    DiffAdd,
    /// 溢出提示（pi `muted`）。
    Muted,
}

/// 结果预览 ⇒ (显示行, 被隐藏行数)。
#[must_use]
pub fn preview_text(name: &str, summary: &str, expanded: bool, ok: bool) -> (Vec<String>, usize) {
    let body = summary.trim_end_matches('\n');
    if body.is_empty() {
        return (Vec::new(), 0);
    }
    // pi：`read` 折叠且非错误 ⇒ 不显示结果（错误必须可见——本仓验收口径）。
    if !ok && !shows_result_when_collapsed(name) {
        let lines: Vec<&str> = body.lines().collect();
        let cap = preview_lines(name).min(lines.len());
        return (
            lines[..cap].iter().map(|l| (*l).to_string()).collect(),
            lines.len() - cap,
        );
    }
    if !expanded && !shows_result_when_collapsed(name) {
        return (Vec::new(), 0);
    }
    let lines: Vec<&str> = body.lines().collect();
    if expanded {
        return (lines.iter().map(|l| (*l).to_string()).collect(), 0);
    }
    let cap = preview_lines(name);
    if lines.len() <= cap {
        return (lines.iter().map(|l| (*l).to_string()).collect(), 0);
    }
    if keeps_tail(name) {
        let start = lines.len() - cap;
        return (
            lines[start..].iter().map(|l| (*l).to_string()).collect(),
            start,
        );
    }
    (
        lines[..cap].iter().map(|l| (*l).to_string()).collect(),
        lines.len() - cap,
    )
}

/// 单段前景色 token（pi：标题 `toolTitle`、参数 `muted`、输出 `toolOutput`、
/// 差异 `toolDiffAdded`/`toolDiffRemoved`、提示 `muted`）。
fn fg_of(kind: ExtraKind) -> &'static str {
    match kind {
        ExtraKind::Title => "toolTitle",
        ExtraKind::Output => "toolOutput",
        // pi `components/diff.js`：`toolDiffRemoved` / `toolDiffAdded`（**无** `Fg` 后缀——
        // 字面有实测为准，不臆造 token 名）。
        ExtraKind::DiffDel => "toolDiffRemoved",
        ExtraKind::DiffAdd => "toolDiffAdded",
        ExtraKind::Muted => "muted",
    }
}

/// 段前景 SGR 参数（标题行叠粗体——pi `theme.bold(title)`）。
fn seg_sgr(kind: ExtraKind) -> String {
    let sgr = crate::tui_style::tok_fg(fg_of(kind));
    match (kind, sgr.is_empty()) {
        (ExtraKind::Title, false) => format!("1;{sgr}"),
        _ => sgr,
    }
}

/// 给调用行首的**工具名 token** 上 **accent** 色（业主诉求③）：`fs_read`、`search_grep`
/// 这些名字从参数文本里挑出来，扫一眼就知道**调了什么**。
///
/// `call_text` 骨架保证「名称在首」（pi `renderCall` 同构）；`bash` 的首 token 是
/// `$`（pi `$ cmd`）——一并高亮，`$` 就是 shell 调用的身份标识。
///
/// 实现 = **内嵌**转义序列（不是拆段）：`wrap_ansi` 对序列整体跟随、不占列（见
/// `markdown.rs`），同行双色不会破坏折行与列宽计算。收尾补发 Title SGR
/// （`\u{1b}[39m` 会把前景一并掐掉，必须回发 Title 色而非默认色）。
/// 禁色/缺 token 档 `tok_fg` 返回空 ⇒ 原样返回（NO_COLOR 零回退红线）。
#[must_use]
fn accent_tool_name(head: &str, title_sgr: &str) -> String {
    let accent = crate::tui_style::tok_fg("accent");
    if accent.is_empty() || title_sgr.is_empty() {
        return head.to_string();
    }
    // 首个空格前 = 工具名 token（`call_text` 骨架保证名称在前）。
    let cut = head.find(' ').unwrap_or(head.len());
    if cut == 0 {
        return head.to_string();
    }
    format!(
        "\u{1b}[{accent}m{}\u{1b}[{title_sgr}m{}",
        &head[..cut],
        &head[cut..]
    )
}

/// 渲染完整工具块（多行，行级背景铺满 + 左侧 1 空格缩进）。
///
/// `out = None` ⇒ 执行中（`toolPendingBg`）。`width` = 终端列；每行可见宽度
/// 收敛到 `width - 1`（与活动区/commit 约定一致，避免终端自动折行产生空行）。
#[must_use]
pub fn render_block(
    name: &str,
    args: &Value,
    out: Option<&ToolOutcome<'_>>,
    width: usize,
    expanded: bool,
    home: Option<&str>,
    running_for_ms: Option<u64>,
) -> String {
    let bg_token = match out {
        None => "toolPendingBg",
        Some(o) if o.ok => "toolSuccessBg",
        Some(_) => "toolErrorBg",
    };
    let width = width.max(4);
    let line_w = width - 1;
    let cap = line_w.saturating_sub(2);
    // 降级档（无色态 / 主题无块背景）：不铺 bg，也不加块体空行（纯文本无需块边界）。
    let bg_empty = crate::tui_style::tok_bg(bg_token).is_empty();

    // 1) 调用行 + 耗时（pi 只在 shell 显示 `Took`；本仓统一挂在调用行尾，`dim`）。
    //    **#167 S3**：执行中（`out = None`）显示「已运行 Xs」——此前运行中无任何时间信息，
    //    长命令（cargo test / gate.sh）看起来像卡死。终态仍只认 `duration_ms`（>0 才显示）。
    let mut head = call_text(name, args, home);
    if let Some(o) = out.filter(|o| o.duration_ms > 0) {
        head.push_str(&format!(" · {}", format_duration(o.duration_ms)));
    } else if let Some(ms) = running_for_ms {
        head.push_str(&format!(
            " · {}",
            Key::ToolRunningFor.render(crate::tui_style::lang(), &[&format_elapsed_secs(ms)])
        ));
    }
    let mut segs: Vec<(ExtraKind, String)> = vec![(ExtraKind::Title, head)];
    // 业主诉求③：调用行首 token（工具名 / `$`）用 accent 挑出来；仅启用色态时生效。
    if crate::tui_style::enabled() {
        let title_sgr = seg_sgr(ExtraKind::Title);
        segs[0].1 = accent_tool_name(&segs[0].1, &title_sgr);
    }
    for (l, k) in args_extra(name, args) {
        segs.push((k, l));
    }
    // 2) 结果预览（+ 溢出提示）。
    let hidden = match out {
        None => 0,
        Some(o) => {
            let (lines, hidden) = preview_text(name, o.summary, expanded, o.ok);
            for l in lines {
                segs.push((ExtraKind::Output, l));
            }
            hidden
        }
    };
    // 3) 溢出提示（pi `... (N more lines, ctrl+o to expand)`；shell 保留末尾 ⇒ `earlier`）。
    if hidden > 0 {
        let word = if keeps_tail(name) { "earlier" } else { "more" };
        segs.push((
            ExtraKind::Muted,
            format!("... ({hidden} {word} lines, ctrl+o to expand)"),
        ));
    }
    let mut rows: Vec<String> = segs
        .iter()
        .flat_map(|(k, text)| {
            let sgr = seg_sgr(*k);
            soxbot_shell_tui::markdown::wrap_ansi(text, cap)
                .into_iter()
                .map(move |seg| (sgr.clone(), seg))
        })
        .map(|(sgr, seg)| {
            // #136 TUI-5：工具块行带标记 ⇒ 缩进层不重复缩进（背景已从第 0 列铺满）。
            format!(
                "{}{}",
                soxbot_shell_tui::render::TOOL_MARK,
                paint_bg_line(bg_token, &sgr, &seg, line_w)
            )
        })
        .collect();
    // **业主诉求（2026-10-29）**：工具块上下各留一行块体空行——pi `Box(1,1)` 的
    // padY=1（此前只做了 padX=1 的横向缩进，纵向零留白 ⇒ 背景块与相邻正文贴死，
    // 与用户回显块的上下留白不对称）。
    if !bg_empty {
        let blank = format!(
            "{}{}",
            soxbot_shell_tui::render::TOOL_MARK,
            paint_bg_line(bg_token, "", "", line_w)
        );
        rows.insert(0, blank.clone());
        rows.push(blank);
    }
    rows.join("\n")
}

/// 净化一段将被铺底的文本：剔除 `\r` 等控制字符（保留 ESC 序列），并在每个会清掉背景的
/// SGR（`0m` / 空参 `m` / `49m`）之后补发背景 `bg` 与段前景 `fg_sgr`。
///
/// `bg` 为空（降级档 / 无块背景）⇒ 只做控制字符剔除，不补发。
fn keep_bg_through_resets(text: &str, bg: &str, fg_sgr: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\u{1b}' {
            if !c.is_control() {
                out.push(c);
            }
            continue;
        }
        out.push(c);
        if it.peek() != Some(&'[') {
            continue; // 非 CSI（如 APC）：ESC 原样放行，其后内容按普通字符走
        }
        let mut params = String::new();
        out.push(it.next().unwrap_or('['));
        let mut fin = None;
        for d in it.by_ref() {
            out.push(d);
            if ('@'..='~').contains(&d) {
                fin = Some(d);
                break;
            }
            params.push(d);
        }
        let clears_bg = fin == Some('m')
            && (params.is_empty()
                || params.split(';').all(|p| p == "0" || p.is_empty())
                || params.split(';').any(|p| p == "49"));
        if clears_bg && !bg.is_empty() {
            out.push_str(&format!("\u{1b}[{bg}m"));
            if !fg_sgr.is_empty() {
                out.push_str(&format!("\u{1b}[{fg_sgr}m"));
            }
        }
    }
    out
}

/// 整行铺背景 + 左侧 1 空格缩进 + 收敛到 `line_w` 列（`sgr` 为空 ⇒ 降级纯文本）。
fn paint_bg_line(bg_token: &str, sgr: &str, text: &str, line_w: usize) -> String {
    // `\t` 先展开到制表位（`visible_cols` 把 `\t` 当 1 列，终端展开到 8 列制表位
    // ⇒ 不展开则铺底短一截，业主反馈「有 tab 的地方背景缺一块」）。
    let expanded = soxbot_shell_tui::render::expand_tabs(text, 1);
    // 工具输出可能自带 `\x1b[0m` / `\x1b[49m`（彩色命令输出）或裸 `\r`：前者会把行级背景
    // 提前掐断（该行后半段变黑），后者把光标拉回行首覆盖缩进。铺底前统一净化：
    // 控制字符剔除、复位码之后补发背景与段前景。
    let bg = crate::tui_style::tok_bg(bg_token);
    let cleaned = keep_bg_through_resets(&expanded, &bg, sgr);
    let text = cleaned.as_str();
    let body = if sgr.is_empty() {
        text.to_string()
    } else {
        format!("\u{1b}[{sgr}m{text}\u{1b}[39m")
    };
    let cols = soxbot_shell_tui::render::visible_cols(&body);
    let pad = line_w.saturating_sub(1 + cols);
    let line = format!(" {body}{}", " ".repeat(pad));
    let bg = crate::tui_style::tok_bg(bg_token);
    if bg.is_empty() {
        line
    } else {
        format!("\u{1b}[{bg}m{line}\u{1b}[0m")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// 参数取值四臂（缺省/null ⇒ Some("")、字符串 ⇒ Some、其它类型 ⇒ None）。
    #[test]
    fn str_arg_four_arms() {
        assert_eq!(s(&json!({}), "k"), Some(String::new()), "缺省 ⇒ 空串");
        assert_eq!(
            s(&json!({"k": serde_json::Value::Null}), "k"),
            Some(String::new()),
            "null ⇒ 空串"
        );
        assert_eq!(s(&json!({"k": "v"}), "k"), Some("v".into()), "字符串直取");
        assert_eq!(
            s(&json!({"k": 42}), "k"),
            None,
            "非字符串 ⇒ None（参数非法）"
        );
    }

    /// 去工具块标记（#136 TUI-5：标记只供缩进层识别，不进终端也不计列）。
    fn unmark(l: &str) -> &str {
        l.strip_prefix(soxbot_shell_tui::render::TOOL_MARK)
            .unwrap_or(l)
    }

    /// **业主诉求③（2026-10-28）**：调用行首 token（工具名）用 `accent` 高亮；
    /// NO_COLOR 降级原样（零回退红线）；accent 内嵌不破坏列宽收敛。
    #[test]
    fn tui4_tool_name_accent_highlight() {
        let _g = crate::tui_style::test_lock_globals();
        // 降级态（默认）：无任何转义码。
        crate::tui_style::set_enabled(false);
        let plain = render_block(
            "fs_read",
            &json!({"path": "a"}),
            None,
            40,
            false,
            None,
            None,
        );
        assert!(!plain.contains('\u{1b}'), "NO_COLOR 零回退：{plain:?}");

        // 启用 + truecolor：`fs_read` 段用 accent、参数段回 Title 色。
        crate::tui_style::set_enabled(true);
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        crate::tui_theme::set_mode(crate::tui_theme::ColorMode::TrueColor);
        let accent = crate::tui_style::tok_fg("accent");
        assert!(!accent.is_empty(), "dark 主题必须有 accent token");
        let colored = render_block(
            "fs_read",
            &json!({"path": "src/a.rs"}),
            None,
            40,
            false,
            None,
            None,
        );
        let title_sgr = format!("1;{}", crate::tui_style::tok_fg("toolTitle"));
        assert!(
            colored.contains(&format!(
                "\u{1b}[{accent}mfs_read\u{1b}[{title_sgr}m src/a.rs"
            )),
            "工具名 accent + 参数回 Title：{colored:?}"
        );
        // `$ cmd`（bash）同样高亮首 token `$`。
        let bash = render_block(
            "bash",
            &json!({"command": "pwd"}),
            None,
            40,
            false,
            None,
            None,
        );
        assert!(
            bash.contains(&format!("\u{1b}[{accent}m$\u{1b}[{title_sgr}m pwd")),
            "$ 前缀 accent：{bash:?}"
        );
        // 列宽收敛不被内嵌码破坏（折行按可见列）。
        for l in bash.split('\n') {
            assert!(
                soxbot_shell_tui::render::visible_cols(unmark(l)) <= 39,
                "{l:?}"
            );
        }
        crate::tui_style::set_enabled(false);
    }

    /// 调用行：逐工具摘要照 pi 表（表驱动）。
    ///
    /// ★ **必须持全局锁**（本片补）：`call_text` 的 `fs_patch` 分支经
    ///   `Key::ToolFsPatchCount.render(tui_style::lang(), …)` 读**全局语言态**。
    ///   旧版不持锁 ⇒ 与任何 `set_lang(En/Ja)` 的测试并发时随机构红。
    ///
    /// 实证（本片确定性验证，非概率推断）：临时探针在 `set_lang(Lang::En)` 后调用
    /// `call_text("fs_patch", {edits:[{path:"a"}]})`，输出 `"fs_patch 1 edits"`；
    /// 而本测试期望 zh 面 `"fs_patch 1 处"` ⇒ 一旦被污染**必然**红。
    /// `t_i18n_render_running_suffix_follows_lang_switch` 就是持锁置 `En` 的那个测试。
    #[test]
    fn tui4_call_text_per_tool() {
        let _g = crate::tui_style::test_lock_globals();
        let home = Some("/home/ux");
        let cases: Vec<(&str, Value, &str)> = vec![
            ("bash", json!({"command": "pwd"}), "$ pwd"),
            (
                "fetch",
                json!({"url": "https://a.io"}),
                "fetch https://a.io",
            ),
            ("fs_read", json!({"path": "src/a.rs"}), "fs_read src/a.rs"),
            (
                "fs_read",
                json!({"path": "src/a.rs", "offset": 9, "limit": 10}),
                "fs_read src/a.rs:10-19",
            ),
            (
                "fs_read",
                json!({"path": "src/a.rs", "offset": 4}),
                "fs_read src/a.rs:5",
            ),
            ("fs_write", json!({"path": "/home/ux/x"}), "fs_write ~/x"),
            ("fs_edit", json!({"path": "a"}), "fs_edit a"),
            (
                "fs_patch",
                json!({"edits": [{"path": "a"}]}),
                "fs_patch 1 处",
            ),
            (
                "fs_list",
                json!({"path": "/home/ux/Development"}),
                "fs_list ~/Development",
            ),
            ("fs_list", json!({}), "fs_list ."),
            (
                "search_grep",
                json!({"path": "src", "pattern": "fn foo", "case_insensitive": true, "regex": true}),
                "search_grep /fn foo/ in src (忽略大小写) (正则)",
            ),
            (
                "search_find",
                json!({"path": "src", "pattern": "*.rs"}),
                "search_find *.rs in src",
            ),
            (
                "search_glob",
                json!({"path": "src", "pattern": "**/*.rs"}),
                "search_glob **/*.rs in src",
            ),
            (
                "git",
                json!({"subcommand": "status", "args": ["--short"]}),
                "git status --short",
            ),
            (
                "git",
                json!({"subcommand": "log", "args": ["-5"], "path": "/home/ux/r"}),
                "git log -5 (~/r)",
            ),
            ("web", json!({"query": "rust tui"}), "web rust tui"),
            // 动态工具（mcp_*）走通用兜底：`key=value`。
            ("mcp_echo", json!({"text": "hi"}), "mcp_echo text=\"hi\""),
            ("mcp_bare", json!({}), "mcp_bare"),
            ("mcp_bare", json!(null), "mcp_bare"),
            // 非对象 ⇒ 挂到 `args` 键（pi 同款）。
            ("mcp_arr", json!([1, 2]), "mcp_arr args=[1,2]"),
            // 非法参数（pi `invalidArgText`）。
            ("bash", json!({"command": 1}), "$ [invalid arg]"),
            ("search_grep", json!({"path": "s"}), "search_grep // in s"),
            (
                "search_grep",
                json!({"path": "s", "pattern": 5}),
                "search_grep [invalid arg] in s",
            ),
        ];
        for (name, args, want) in cases {
            assert_eq!(call_text(name, &args, home), want, "{name} {args}");
        }
    }

    /// 通用兜底超长参数截到 100 字符（pi `COLLAPSED_ARGS_CHARS`）。
    #[test]
    fn tui4_generic_call_truncates_at_100_chars() {
        let long = "x".repeat(300);
        let line = call_text("mcp_t", &json!({"a": long}), None);
        assert!(line.starts_with("mcp_t a=\""), "{line}");
        assert!(line.ends_with("..."), "{line}");
        assert!(line.chars().count() <= 6 + 100, "{}", line.chars().count());
    }

    /// 预览行数表 + 溢出计数 + shell 保留末尾（表驱动）。
    #[test]
    fn tui4_preview_limits_and_tail_keep() {
        assert_eq!(preview_lines("fs_list"), 20);
        assert_eq!(preview_lines("search_find"), 20);
        assert_eq!(preview_lines("search_glob"), 20);
        assert_eq!(preview_lines("search_grep"), 15);
        assert_eq!(preview_lines("fs_read"), 10);
        assert_eq!(preview_lines("fs_write"), 10);
        assert_eq!(preview_lines("bash"), 5);
        assert_eq!(preview_lines("mcp_x"), 10);

        let body: String = (1..=30)
            .map(|i| format!("行{i}\n"))
            .collect::<String>()
            .trim_end()
            .to_string();
        // ls：留前 20 + 隐藏 10。
        let (disp, hidden) = preview_text("fs_list", &body, false, true);
        assert_eq!((disp.len(), hidden), (20, 10));
        assert_eq!(disp[0], "行1");
        // bash：**留末尾** 5 行。
        let (disp, hidden) = preview_text("bash", &body, false, true);
        assert_eq!((disp.len(), hidden), (5, 25));
        assert_eq!(disp[4], "行30");
        // 展开 = 全量、无隐藏。
        let (disp, hidden) = preview_text("bash", &body, true, true);
        assert_eq!((disp.len(), hidden), (30, 0));
        // 短输出不隐藏。
        let (disp, hidden) = preview_text("fs_list", "a\nb", false, true);
        assert_eq!((disp.len(), hidden), (2, 0));
        // 空输出。
        assert_eq!(preview_text("fs_list", "\n", false, true), (vec![], 0));
    }

    /// `fs_read` 折叠态不显示结果（pi `formatReadResult`）；**失败必须可见**。
    #[test]
    fn tui4_read_result_hidden_when_collapsed_but_visible_on_error() {
        assert!(!shows_result_when_collapsed("fs_read"));
        assert_eq!(
            preview_text("fs_read", "文件内容", false, true),
            (vec![], 0)
        );
        let (disp, _) = preview_text("fs_read", "读取失败：ENOENT", false, false);
        assert_eq!(disp, vec!["读取失败：ENOENT".to_string()]);
        // 展开 ⇒ 可见。
        let (disp, _) = preview_text("fs_read", "文件内容", true, true);
        assert_eq!(disp, vec!["文件内容".to_string()]);
    }

    /// 耗时逐档（pi `formatDuration`）。
    #[test]
    fn tui4_duration_format_ladder() {
        assert_eq!(format_duration(0), "0.0s");
        assert_eq!(format_duration(1234), "1.2s");
        assert_eq!(format_duration(59_900), "59.9s");
        assert_eq!(format_duration(60_000), "1m 0s");
        assert_eq!(format_duration(125_000), "2m 5s");
        assert_eq!(format_duration(3_600_000), "1h 0m 0s");
    }

    /// 三态背景 + 标题/输出着色 + 整行铺满（宽度收敛）。
    #[test]
    fn tui4_block_three_state_backgrounds_and_padding() {
        let _g = crate::tui_style::test_lock_globals();
        crate::tui_style::set_enabled(true);
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        crate::tui_theme::set_mode(crate::tui_theme::ColorMode::TrueColor);
        let args = json!({"path": "src"});
        let w = 40;
        let pending = render_block("fs_list", &args, None, w, false, None, None);
        let ok = ToolOutcome {
            ok: true,
            summary: "a\nb",
            duration_ms: 1500,
        };
        let done = render_block("fs_list", &args, Some(&ok), w, false, None, None);
        let err = ToolOutcome {
            ok: false,
            summary: "失败正文",
            duration_ms: 0,
        };
        let failed = render_block("fs_list", &args, Some(&err), w, false, None, None);
        // 三态背景 token 各异（pi updateDisplay 三臂）。
        // 锚定真机实测字节（pty 捕获，见 #140 评论）：三态底色 = pi dark.json 的
        // `okhsl(229 5% 24%)` / `okhsl(158 46% 25%)` / `okhsl(19 54% 25%)` 经本仓
        // okhsl 现算的 sRGB。数值写死 ⇒ token 表或换算漂移时当场炸。
        assert_eq!(crate::tui_style::tok_bg("toolPendingBg"), "48;2;52;56;58");
        assert_eq!(crate::tui_style::tok_bg("toolSuccessBg"), "48;2;37;65;49");
        assert_eq!(crate::tui_style::tok_bg("toolErrorBg"), "48;2;91;40;42");
        let starts = |s: &str, token: &str| {
            unmark(s).starts_with(&format!("\u{1b}[{}m", crate::tui_style::tok_bg(token)))
        };
        assert!(starts(&pending, "toolPendingBg"), "{pending:?}");
        assert!(starts(&done, "toolSuccessBg"), "{done:?}");
        assert!(starts(&failed, "toolErrorBg"), "{failed:?}");
        // 每行可见宽度 ≤ width-1（不触发终端自动折行）。
        for block in [&pending, &done, &failed] {
            for l in block.split('\n') {
                assert!(
                    l.starts_with(soxbot_shell_tui::render::TOOL_MARK),
                    "块行带标记"
                );
                assert!(
                    soxbot_shell_tui::render::visible_cols(unmark(l)) <= w - 1,
                    "行宽溢出：{:?}",
                    l
                );
            }
        }
        // 耗时进调用行（dim 段）+ 结果预览在块内。
        assert!(done.contains("1.5s"), "{done:?}");
        // 标记只出现在行首（缩进层按行剥除）。
        assert!(
            done.split('\n').all(|l| l
                .strip_prefix(soxbot_shell_tui::render::TOOL_MARK)
                .is_some_and(|r| !r.contains(soxbot_shell_tui::render::TOOL_MARK))),
            "标记只在行首：{done:?}"
        );
        assert!(
            soxbot_shell_tui::render::indent_output(&done, 80, "")
                .lines()
                .all(|l| !l.starts_with(soxbot_shell_tui::render::TOOL_MARK)),
            "indent_output 必须剥掉工具标记"
        );
        assert!(done.contains('a') && done.contains('b'), "{done:?}");
        assert!(failed.contains("失败正文"), "{failed:?}");
        // 标题/输出前景色来自主题表（不是默认色）。
        assert!(done.contains(&format!(
            "\u{1b}[{}m",
            crate::tui_style::tok_fg("toolOutput")
        )));
        crate::tui_style::set_enabled(false);
    }

    /// 溢出提示措辞：普通 `more`、shell `earlier`；展开后消失。
    #[test]
    fn tui4_overflow_hint_wording() {
        let _g = crate::tui_style::test_lock_globals();
        crate::tui_style::set_enabled(false);
        let body: String = (1..=30).map(|i| format!("行{i}\n")).collect();
        let o = ToolOutcome {
            ok: true,
            summary: &body,
            duration_ms: 0,
        };
        let ls = render_block(
            "fs_list",
            &json!({"path": "."}),
            Some(&o),
            60,
            false,
            None,
            None,
        );
        assert!(ls.contains("... (10 more lines, ctrl+o to expand)"), "{ls}");
        let sh = render_block(
            "bash",
            &json!({"command": "x"}),
            Some(&o),
            60,
            false,
            None,
            None,
        );
        assert!(
            sh.contains("... (25 earlier lines, ctrl+o to expand)"),
            "{sh}"
        );
        let ex = render_block(
            "bash",
            &json!({"command": "x"}),
            Some(&o),
            60,
            true,
            None,
            None,
        );
        assert!(!ex.contains("more lines"), "{ex}");
        assert!(ex.contains("行30"), "{ex}");
    }

    /// 编辑类工具：`-旧`/`+新` 差异列（pi 有独立 diff 组件——差异登记 D-16）。
    #[test]
    fn tui4_edit_and_write_show_args_preview() {
        let _g = crate::tui_style::test_lock_globals();
        crate::tui_style::set_enabled(false);
        let e = render_block(
            "fs_edit",
            &json!({"path": "a.rs", "old_text": "old1\nold2", "new_text": "new1"}),
            None,
            60,
            false,
            None,
            None,
        );
        assert!(e.contains("-old1") && e.contains("-old2"), "{e}");
        assert!(e.contains("+new1"), "{e}");
        let w = render_block(
            "fs_write",
            &json!({"path": "a.rs", "content": "第一行\n第二行"}),
            None,
            60,
            false,
            None,
            None,
        );
        assert!(w.contains("第一行") && w.contains("第二行"), "{w}");
        let p = render_block(
            "fs_patch",
            &json!({"edits": [{"path": "a", "old_text": "x", "new_text": "y"}]}),
            None,
            60,
            false,
            None,
            None,
        );
        assert!(
            p.contains("a:") && p.contains("-x") && p.contains("+y"),
            "{p}"
        );
        // 差异色必须命中 pi 主题表（token 名写错 ⇒ 退化成 muted，这里当场炸）。
        // 复用本测试已持有的全局锁（同线程二次取锁 = 死锁）。
        crate::tui_style::set_enabled(true);
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        crate::tui_theme::set_mode(crate::tui_theme::ColorMode::TrueColor);
        assert_eq!(
            crate::tui_style::tok_fg("toolDiffRemoved"),
            crate::tui_theme::token_sgr("toolDiffRemoved"),
            "差异删除色命中主题表"
        );
        assert_ne!(
            crate::tui_style::tok_fg("toolDiffRemoved"),
            crate::tui_style::tok_fg("muted"),
            "差异删除色 ≠ muted（token 名不得写错）"
        );
        assert_ne!(
            crate::tui_style::tok_fg("toolDiffAdded"),
            crate::tui_style::tok_fg("muted")
        );
        let colored = render_block(
            "fs_edit",
            &json!({"path": "a.rs", "old_text": "old1", "new_text": "new1"}),
            None,
            60,
            false,
            None,
            None,
        );
        assert!(
            colored.contains(&format!(
                "\u{1b}[{}m-old1",
                crate::tui_style::tok_fg("toolDiffRemoved")
            )),
            "删除行用差异色：{colored:?}"
        );
        crate::tui_style::set_enabled(false);
    }

    /// CJK 长行按显示宽度折行（不劈字），行数 ≥ 2 且每行不超宽。
    #[test]
    fn tui4_cjk_wraps_without_splitting() {
        let _g = crate::tui_style::test_lock_globals();
        crate::tui_style::set_enabled(false);
        let long = "中文".repeat(40);
        let o = ToolOutcome {
            ok: true,
            summary: &long,
            duration_ms: 0,
        };
        let block = render_block(
            "web",
            &json!({"query": "q"}),
            Some(&o),
            30,
            false,
            None,
            None,
        );
        let lines: Vec<&str> = block.split('\n').collect();
        assert!(lines.len() >= 3, "{block}");
        for l in &lines {
            assert!(
                soxbot_shell_tui::render::visible_cols(unmark(l)) <= 29,
                "{l:?}"
            );
        }
        assert!(!block.contains('\u{fffd}'), "不劈字：{block}");
    }

    /// 非法/缺失参数不得 panic（fail-soft 呈现）。
    #[test]
    fn tui4_malformed_args_fail_soft() {
        let _g = crate::tui_style::test_lock_globals();
        crate::tui_style::set_enabled(false);
        for (n, a) in [
            ("bash", json!(null)),
            ("fs_read", json!({"path": 7})),
            ("fs_patch", json!({"edits": "nope"})),
            ("git", json!({"subcommand": 3, "args": "x"})),
            ("search_grep", json!([1, 2])),
        ] {
            let s = render_block(n, &a, None, 30, false, None, None);
            assert!(!s.is_empty(), "{n}");
        }
    }
}

#[cfg(test)]
mod tc_obs_tests {
    //! **#167 TC-OBS-6/7**：运行中耗时（S3）与终态口径不变量。
    use super::*;
    use serde_json::json;

    fn unmark(l: &str) -> &str {
        l.strip_prefix(soxbot_shell_tui::render::TOOL_MARK)
            .unwrap_or(l)
    }

    /// 工具块上下各留一行块体空行（pi `Box(1,1)` padY=1）——与用户回显块对称。
    #[test]
    fn t_tool_block_has_pad_y_blank_lines() {
        let _g = crate::tui_style::test_lock_globals();
        crate::tui_style::set_enabled(true);
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        crate::tui_theme::set_mode(crate::tui_theme::ColorMode::TrueColor);
        let w = 40;
        let ok = ToolOutcome {
            ok: true,
            summary: "a".into(),
            duration_ms: 0,
        };
        let block = render_block(
            "fs_list",
            &json!({"path": "x"}),
            Some(&ok),
            w,
            false,
            None,
            None,
        );
        let rows: Vec<&str> = block.split('\n').collect();
        assert!(rows.len() >= 3, "至少 上pad + 内容 + 下pad：{block:?}");
        let bg = crate::tui_style::tok_bg("toolSuccessBg");
        // 剥掉 CSI 序列（零宽）；其余全空白 ⇒ 视觉空行。
        // 工具块行不含 APC（光标标记只出现在流式区）⇒ 此处不处理，免留死分支。
        fn strip_sgr(s: &str) -> String {
            let mut out = String::new();
            let mut it = s.chars().peekable();
            while let Some(c) = it.next() {
                if c == '\u{1b}' {
                    if it.peek() == Some(&'[') {
                        it.next();
                        for d in it.by_ref() {
                            if ('@'..='~').contains(&d) {
                                break;
                            }
                        }
                    }
                    continue;
                }
                out.push(c);
            }
            out
        }
        // 视觉空行 = 满宽背景 + 无可见正文。
        let blank_like = |l: &str| {
            let s = unmark(l);
            s.starts_with(&format!("\u{1b}[{bg}m"))
                && soxbot_shell_tui::render::visible_cols(s) == w - 1
                && strip_sgr(s).trim().is_empty()
        };
        assert!(blank_like(rows[0]), "首行须是满宽背景空行：{:?}", rows[0]);
        assert!(
            blank_like(rows[rows.len() - 1]),
            "末行须是满宽背景空行：{:?}",
            rows[rows.len() - 1]
        );
        assert!(
            !blank_like(rows[1]),
            "第二行须是内容行（不是空行）：{:?}",
            rows[1]
        );
        // 上下两行 pad 与内容行同底色、同宽（不出现「缺一块」）。
        assert_eq!(
            soxbot_shell_tui::render::visible_cols(unmark(rows[0])),
            soxbot_shell_tui::render::visible_cols(unmark(rows[1])),
            "pad 行与内容行同宽"
        );
    }

    /// 降级档（无色态）不加块体空行（纯文本无块边界）。
    #[test]
    fn t_tool_block_no_pad_y_when_colors_off() {
        let _g = crate::tui_style::test_lock_globals();
        crate::tui_style::set_enabled(false);
        let ok = ToolOutcome {
            ok: true,
            summary: "a".into(),
            duration_ms: 0,
        };
        let block = render_block(
            "fs_list",
            &json!({"path": "x"}),
            Some(&ok),
            40,
            false,
            None,
            None,
        );
        assert!(!block.contains("\u{1b}["), "无色态不得含 SGR：{block:?}");
        assert_eq!(
            block.split('\n').count(),
            2,
            "无色态：调用行 + 1 行结果，无块体空行：{block:?}"
        );
    }

    /// `\t` 展开到制表位后铺底——不展开则行尾背景短一截（业主反馈 2026-10-29）。
    #[test]
    fn t_tool_block_tab_pads_to_full_width() {
        let _g = crate::tui_style::test_lock_globals();
        crate::tui_style::set_enabled(true);
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        crate::tui_theme::set_mode(crate::tui_theme::ColorMode::TrueColor);
        let w = 40;
        let ok = ToolOutcome {
            ok: true,
            summary: "a\tb".into(),
            duration_ms: 0,
        };
        let block = render_block(
            "fs_list",
            &json!({"path": "x"}),
            Some(&ok),
            w,
            false,
            None,
            None,
        );
        for l in block.split('\n') {
            let s = unmark(l);
            assert!(!s.contains('\t'), "渲染输出不得残留 tab：{s:?}");
            assert_eq!(
                soxbot_shell_tui::render::visible_cols(s),
                w - 1,
                "含 tab 的行也必须铺满 w-1：{s:?}"
            );
        }
        assert!(block.contains("a      b"), "tab 须展开到制表位：{block:?}");
    }

    /// TC-OBS-6：执行中（`out = None`）渲染「已运行 Xs」，且随读数推进而变。
    #[test]
    fn tc_obs_6_running_shows_elapsed() {
        let _g = crate::tui_style::test_lock_globals();
        crate::tui_style::set_enabled(false);
        let args = json!({"command": "cargo test"});
        let a = render_block("bash", &args, None, 60, false, None, Some(1_000));
        let plain = unmark(&a);
        assert!(plain.contains("已运行 1s"), "应显示已运行时长：{plain:?}");
        // 读数推进 ⇒ 渲染随之变化（否则用户看不到秒数在走）。
        let b = render_block("bash", &args, None, 60, false, None, Some(47_000));
        assert!(unmark(&b).contains("已运行 47s"), "{b:?}");
        assert_ne!(a, b, "不同读数必须产不同渲染（秒级推进）");
        // 分档：63s ⇒ 1m 3s
        let c = render_block("bash", &args, None, 60, false, None, Some(63_000));
        assert!(unmark(&c).contains("已运行 1m 3s"), "{c:?}");
    }

    /// TC-OBS-7（既有不变量）：`duration_ms=0` 的终态**不**显示耗时段——
    /// 运行中耗时不得破坏这条口径。
    #[test]
    fn tc_obs_7_terminal_zero_duration_shows_no_elapsed() {
        let _g = crate::tui_style::test_lock_globals();
        crate::tui_style::set_enabled(false);
        let o = ToolOutcome {
            ok: true,
            summary: "ok",
            duration_ms: 0,
        };
        let done = render_block(
            "bash",
            &json!({"command": "x"}),
            Some(&o),
            60,
            false,
            None,
            None,
        );
        let plain = unmark(&done);
        assert!(
            !plain.contains("已运行"),
            "终态不得残留运行中读数：{plain:?}"
        );
        assert!(
            !plain.contains("0.0s"),
            "duration_ms=0 ⇒ 不显示耗时：{plain:?}"
        );
        // 终态有值时用 pi 口径（一位小数），不是整秒读数。
        let o2 = ToolOutcome {
            ok: true,
            summary: "ok",
            duration_ms: 1500,
        };
        let done2 = render_block(
            "bash",
            &json!({"command": "x"}),
            Some(&o2),
            60,
            false,
            None,
            None,
        );
        let p2 = unmark(&done2);
        assert!(p2.contains("1.5s"), "终态耗时口径不变：{p2:?}");
        assert!(!p2.contains("已运行"), "终态不用运行中措辞：{p2:?}");
    }

    /// 已运行读数格式：整秒推进，分钟档不带前导 `0m`。
    #[test]
    fn tc_obs_6_elapsed_format_table() {
        assert_eq!(format_elapsed_secs(0), "0s");
        assert_eq!(format_elapsed_secs(999), "0s");
        assert_eq!(format_elapsed_secs(1_000), "1s");
        assert_eq!(format_elapsed_secs(59_999), "59s");
        assert_eq!(format_elapsed_secs(60_000), "1m 0s");
        assert_eq!(format_elapsed_secs(3_723_000), "1h 2m 3s");
    }

    // ─────────── 渲染层三语（T3 第六片 / Epic #169 AC-3、AC-10） ───────────

    /// TC-I18N-RENDER-1：`tool_render` 的 4 条文案**真的按语种出词**。
    ///
    /// 判据结构（三层，缺一即假守卫）：
    /// 1. **zh 面逐字冻结**（AC-10：`lang=zh` 用户看到的一字未变）；
    /// 2. **三面互不相同**（防「复制中文当译文」）；
    /// 3. **en/ja 面零 CJK**（防「英文正文 + 中文残留」的半翻译）。
    ///
    /// ★ 只测 ① 是假守卫（改了词也能过）；只测 ② 也假（`已运行`→`已运行 ` 亦不同）。
    #[test]
    fn t_i18n_render_tool_texts_three_langs() {
        use soxbot_core::i18n::Lang;
        let _g = crate::tui_style::test_lock_globals();

        // 收集三语下的真实渲染结果（不经 `Key` 直取——必须是**渲染函数**产出）。
        let mut seen: Vec<(Lang, Vec<String>)> = Vec::new();
        for lang in [Lang::Zh, Lang::En, Lang::Ja] {
            crate::tui_style::set_lang(lang);
            let mut outs = Vec::new();
            // ① `ToolRunningFor`：运行中（out=None + running_for 有值）。
            outs.push(call_text("fs_list", &json!({"path": "."}), None) + "|");
            outs.push(
                render_block(
                    "fs_list",
                    &json!({"path": "."}),
                    None,
                    40,
                    false,
                    None,
                    Some(65_000),
                )
                .clone(),
            );
            // ② `ToolFsPatchCount`。
            outs.push(call_text("fs_patch", &json!({"edits": [{}, {}, {}]}), None));
            // ③④ `ToolGrepIgnoreCase` / `ToolGrepRegex`（两者同时置位，一次覆盖两键）。
            outs.push(call_text(
                "search_grep",
                &json!({"pattern": "x", "path": ".", "case_insensitive": true, "regex": true}),
                None,
            ));
            seen.push((lang, outs));
        }
        crate::tui_style::set_lang(Lang::Zh);

        let cjk = |s: &str| {
            s.chars().find(|c| {
                matches!(*c as u32, 0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff)
            })
        };

        // ① zh 面逐字冻结（AC-10）——与迁移前的字面量逐条对照。
        let zh = &seen[0].1;
        assert!(zh[1].contains("已运行 1m 5s"), "zh 运行中冻结：{:?}", zh[1]);
        assert!(
            zh[2].contains("fs_patch 3 处"),
            "zh patch 数冻结：{:?}",
            zh[2]
        );
        assert!(
            zh[3].contains(" (忽略大小写)"),
            "zh 忽略大小写冻结：{:?}",
            zh[3]
        );
        assert!(zh[3].contains(" (正则)"), "zh 正则冻结：{:?}", zh[3]);

        // ② 三面互不相同 + ③ en 面零 CJK。
        //
        // ★ ja 面**不能**用「零 CJK」判定：日文正文本来就含汉字（`実行中` 的 `実` 是
        //   U+5B9F，稳定处于 CJK 统一表意区）。要求 ja 面零 CJK = 要求日语不写汉字，
        //   那是**假守卫**（会把合法日文判红）。ja 面的漏译由两条覆盖：
        //   · 与 zh 面**逐字不同**（下列断言）—— 防「照抄中文」；
        //   · 下方「ja 面确实用了日文特征词」—— 防「英文照抄」。
        //   这是 `core::i18n::messages` 的 `english_face_has_no_cjk` 同一登记口径
        //   （ja 面**只**靠三面互异 + 人工评审），本处如实沿用、不另造弱化判据。
        for i in 1..4 {
            let (z, e, j) = (&zh[i], &seen[1].1[i], &seen[2].1[i]);
            assert_ne!(z, e, "第 {i} 条 zh==en（疑似未译）：{z:?}");
            assert_ne!(z, j, "第 {i} 条 zh==ja（疑似未译）：{z:?}");
            assert_ne!(e, j, "第 {i} 条 en==ja（疑似未译）：{e:?}");
            if let Some(c) = cjk(e) {
                panic!("第 {i} 条 en 面含 CJK {c:?}（半翻译）：{e:?}");
            }
        }

        // ja 面确实用了日文（不是英文照抄）：`実行中` / `箇所` / `無視` / `正規表現`。
        let ja = &seen[2].1;
        assert!(ja[1].contains("実行中"), "ja 运行中应为日文：{:?}", ja[1]);
        assert!(ja[2].contains("箇所"), "ja patch 数应为日文：{:?}", ja[2]);
        assert!(
            ja[3].contains("大文字小文字を無視"),
            "ja 忽略大小写应为日文：{:?}",
            ja[3]
        );
        assert!(ja[3].contains("正規表現"), "ja 正则应为日文：{:?}", ja[3]);
    }

    /// TC-I18N-RENDER-2：`render_block` 的运行中后缀**不经缓存**，换语言即变。
    ///
    /// 与 `tui_document` 的缓存失效守卫互补：那条测「文档缓存会失效」，
    /// 这条测「`tool_render` 本身无内部缓存」（若将来有人给 `call_text` 加 memo，
    /// 本测会变红——那正是会漏掉热切换的实现）。
    #[test]
    fn t_i18n_render_running_suffix_follows_lang_switch() {
        use soxbot_core::i18n::Lang;
        let _g = crate::tui_style::test_lock_globals();
        let args = json!({"path": "."});

        crate::tui_style::set_lang(Lang::Zh);
        let zh = render_block("fs_list", &args, None, 40, false, None, Some(65_000));
        assert!(zh.contains("已运行"), "zh 面：{zh:?}");

        crate::tui_style::set_lang(Lang::En);
        let en = render_block("fs_list", &args, None, 40, false, None, Some(65_000));
        assert!(en.contains("running"), "en 面：{en:?}");
        assert!(!en.contains("已运行"), "en 面不得残留中文：{en:?}");

        crate::tui_style::set_lang(Lang::Zh);
    }

    /// **AC-10 逐字节冻结**（T3 第六片）：zh 面输出与 **`git HEAD` 的字面量**逐字节相同。
    ///
    /// # 为什么这条比「三面互异」更硬
    ///
    /// `t_i18n_render_tool_texts_three_langs` 里的 zh 断言是我**手抄**的期望值——
    /// 手抄可能抄错，于是「实现和期望一起错」也能过。本测试的期望值全部**照抄
    /// `git show HEAD:` 的原始源码行**（下方注释标出出处行号），是改动前的真值。
    ///
    /// 独立 A/B 的抓屏方案在本片**不可行**（渲染层无 headless 入口，pty 驱动 TUI
    /// 拿不到稳定输出，实测已放弃并如实登记）。本条用**同构更强**的方式替代：
    /// 直接对被测函数喂与生产相同的输入，比对旧字面量的逐字节结果。
    #[test]
    fn t_ac10_zh_face_is_byte_identical_to_head() {
        use soxbot_core::i18n::Lang;
        let _g = crate::tui_style::test_lock_globals();
        crate::tui_style::set_lang(Lang::Zh);

        // ① `fs_patch {n} 处`（HEAD `tool_render.rs:173`）
        assert_eq!(
            call_text("fs_patch", &json!({"edits": [{}, {}, {}]}), None),
            "fs_patch 3 处"
        );

        // ②③ `search_grep` 的两个括注（HEAD `tool_render.rs:186/189`）——
        //     HEAD 上有一条现成断言（`tool_render.rs:491`）给出了完整期望行：
        //     `search_grep /fn foo/ in src (忽略大小写) (正则)`
        assert_eq!(
            call_text(
                "search_grep",
                &json!({"pattern": "fn foo", "path": "src", "case_insensitive": true, "regex": true}),
                None
            ),
            "search_grep /fn foo/ in src (忽略大小写) (正则)"
        );

        // ④ ` · 已运行 {elapsed}`（HEAD `tool_render.rs:380`）——整行冻结。
        let running = render_block(
            "fs_list",
            &json!({"path": "src"}),
            None,
            60,
            false,
            None,
            Some(65_000),
        );
        assert!(
            running.contains("· 已运行 1m 5s"),
            "zh 面运行中后缀须与 HEAD 逐字节一致：{running:?}"
        );
        assert!(
            !running.contains("running"),
            "zh 面不得混入英文：{running:?}"
        );
    }
}
