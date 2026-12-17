//! **S5（#bg-governance）**：后台任务输出 viewer 的**分页读取**纯逻辑（不碰终端）。
//!
//! ## 为什么单开一个模块
//!
//! 后台任务把输出落在 `{output_dir}/{task_id}.out`（S1 起运行中即可 `tail -f`）。
//! 一个 `cargo test` 的输出可以是几十 MB——viewer **绝不能**把整文件读进内存：
//! 一屏只看得见几十行，整读既浪费又可能把 TUI 拖死（足够大的文件直接 OOM）。
//!
//! 本模块只做三件事，且**每一件都是有界内存**：
//!
//! 1. [`read_page`]：从字节偏移 `start` 起**最多读 `max_bytes` 字节**，切成整行；
//!    窗口末尾若落在行中间，则把半行留给下一页（不渲染、不丢、不重复）。
//! 2. [`prev_page_start`]：算上一页的起始偏移（向前读有界字节，取最后一个整行边界）。
//! 3. [`search_forward`]：从偏移起按窗口扫，返回**第一个含匹配行的页起始偏移**。
//!    逐页扫 ⇒ 内存上界 = 一个窗口；整文件只被顺序读一遍。
//!
//! ## 口径说明（诚实边界）
//!
//! * 行粒度：page 的 `end` 恒落在**行首**（除 EOF 外）⇒ 相邻页无缝、无重叠。
//! * 单行超长（> `MAX_SINGLE_LINE_BYTES`）：该行被截到上限并单独成页——文档化
//!   限制而非静默截断（首行 `…` 标记由 UI 侧负责）。
//! * 非 UTF-8 字节：`from_utf8_lossy`（终端输出的编码垃圾不该让 viewer 打不开）。

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// 一页默认窗口大小（64 KiB ⇒ 常见终端一屏 40 行远小于此，一页≈几百行）。
pub const WINDOW_BYTES: usize = 64 * 1024;

/// 单行长度上限：超过的「行」单独截到这么多字节成页（防一条无换行的海量输出）。
pub const MAX_SINGLE_LINE_BYTES: usize = 1024 * 1024;

/// 一页窗口（`lines` + 它在文件里的字节范围 + 前后是否还有内容）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    /// 本页整行（不含换行符；CRLF 的 `\r` 已剥）。
    pub lines: Vec<String>,
    /// 本页第一行的起始字节偏移。
    pub start: u64,
    /// 本页结束处的字节偏移（恒在**行首**，除非到了 EOF）。
    pub end: u64,
    /// 前面还有内容（`start > 0`）。
    pub has_prev: bool,
    /// 后面还有内容（`end < 文件长度`）。
    pub has_next: bool,
}

fn file_len(f: &File) -> std::io::Result<u64> {
    Ok(f.metadata()?.len())
}

/// 读一页：`start` 起最多 `max_bytes` 字节，按**整行**切。
///
/// 窗口末尾落在行中间时，那半行不计入本页、也不丢——`end` 指向它的行首，
/// 下一页从那里开始 ⇒ 翻页无缝、不重复。
pub fn read_page(path: &Path, start: u64, max_bytes: usize) -> std::io::Result<Page> {
    let mut f = File::open(path)?;
    let len = file_len(&f)?;
    let start = start.min(len);
    let cap = max_bytes.max(1);
    f.seek(SeekFrom::Start(start))?;

    let mut buf: Vec<u8> = Vec::with_capacity(cap.min(64 * 1024));
    let mut chunk = vec![0u8; 8192];
    while buf.len() < cap {
        let want = (cap - buf.len()).min(chunk.len());
        let n = f.read(&mut chunk[..want])?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }

    // 找最后一个换行 ⇒ 它是最后一个**整行**的边界。
    let cut = buf.iter().rposition(|&b| b == b'\n');
    let (body, end) = match cut {
        Some(i) => (&buf[..i + 1], start + i as u64 + 1),
        None => {
            // 窗口内没有换行：要么已到 EOF（尾部残行照显），要么这一行比窗口还长。
            let reached_eof = start + buf.len() as u64 >= len;
            if reached_eof {
                (&buf[..], len)
            } else {
                // 超长行：继续向后读到换行（上界 MAX_SINGLE_LINE_BYTES）⇒ 该行独占一页。
                let limit = MAX_SINGLE_LINE_BYTES.max(cap);
                let mut found = false;
                while buf.len() < limit {
                    let n = f.read(&mut chunk)?;
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    if chunk[..n].contains(&b'\n') {
                        found = true;
                        break;
                    }
                }
                match (found, buf.iter().position(|&b| b == b'\n')) {
                    // 取到**第一个**换行为止（该行独自成页）；其后读到的一律留给下一页。
                    (true, Some(i)) => (&buf[..i + 1], start + i as u64 + 1),
                    // 超上限仍未遇换行：到此为止，按「一行」显式截断。
                    _ => (&buf[..], start + buf.len() as u64),
                }
            }
        }
    };

    let text = String::from_utf8_lossy(body);
    let mut lines: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        // split 的尾元素在「以 \n 结尾」时是空串 ⇒ 不是内容。
        lines.push(raw.strip_suffix('\r').unwrap_or(raw).to_string());
    }
    if lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    if body.is_empty() {
        lines.clear();
    }

    Ok(Page {
        lines,
        start,
        end,
        has_prev: start > 0,
        has_next: end < len,
    })
}

/// 上一页的起始偏移：向前退一窗，再按**与 [`read_page`] 相同的分页规则**走下去，
/// 返回最后一个「起点 < `start`」的页起点。
///
/// 之所以不能只取「窗口里最后一个换行的后一位」：窗口起点可能刚好落在某页起点上
/// 而前一个换行就是它，那样会原地打转（返回到同一个 `start`）。
///
/// `start == 0` ⇒ 0（无上一页）。
pub fn prev_page_start(path: &Path, start: u64, max_bytes: usize) -> std::io::Result<u64> {
    if start == 0 {
        return Ok(0);
    }
    let mut f = File::open(path)?;
    let len = file_len(&f)?;
    let start = start.min(len);
    let window = max_bytes.max(1);
    let raw_from = start.saturating_sub(window as u64);
    // 窗口起点落在行中间 ⇒ 先对齐到下一个行首（否则会造出一个半行页）。
    let from = if raw_from == 0 {
        0
    } else {
        f.seek(SeekFrom::Start(raw_from))?;
        let mut buf = vec![0u8; (start - raw_from) as usize];
        let mut got = 0usize;
        while got < buf.len() {
            let n = f.read(&mut buf[got..])?;
            if n == 0 {
                break;
            }
            got += n;
        }
        buf.truncate(got);
        match buf.iter().position(|&b| b == b'\n') {
            Some(i) => raw_from + i as u64 + 1,
            // 这一窗全是同一超长行 ⇒ 退回窗口起点（该页可能以半行开头，固有限制）。
            None => raw_from,
        }
    };
    let mut off = from;
    let mut best = from;
    // 按与 read_page 相同的切法一路推进，取最后一个起点 < start 的页起点。
    while off < start {
        let page = read_page(path, off, window)?;
        if page.start >= start {
            break;
        }
        best = page.start;
        if page.end <= off {
            break; // 未推进 ⇒ 防死循环
        }
        off = page.end;
    }
    Ok(best)
}

/// 从 `from` 起按页扫描，返回**第一个含 `query` 匹配的页的起始偏移**。
///
/// `None` = 从 `from` 到文件尾都没有匹配（调用方决定要不要回绕到 0 再试一次）。
/// 匹配口径：大小写不敏感（逐行 lowercase 比较）+ 空白折叠（与转录内搜索同口径，
/// 复用 [`soxbot_shell_tui::search::normalize_query`] 的空白折叠语义——这里只做
/// 简单的「查询去首尾空白后按小写匹配」以保持有界扫描的简单性）。
pub fn search_forward(
    path: &Path,
    from: u64,
    query: &str,
    window: usize,
) -> std::io::Result<Option<u64>> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Ok(None);
    }
    let mut off = from;
    loop {
        let page = read_page(path, off, window)?;
        if page
            .lines
            .iter()
            .any(|l| l.to_lowercase().contains(&needle))
        {
            return Ok(Some(page.start));
        }
        if !page.has_next || page.end <= page.start {
            return Ok(None);
        }
        off = page.end;
    }
}

/// **S5**：viewer 的交互状态（纯逻辑 + 有界 IO；不碰终端 ⇒ 可单测）。
///
/// 状态 = 一个**窗口偏移** `off` + 当前页 + 是否在搜索输入态。
/// 「页」不是从 0 编号的固定页——`off` 是文件字节偏移，翻页就是 `read_page` /
/// `prev_page_start`；因此文件在跑（S1 增量落盘）时 **新写入随时可见**，
/// 不必等任务结束，也不需要预先知道总页数。
pub struct Viewer {
    /// 正在看的任务 id。
    pub task_id: String,
    /// 输出文件路径。
    pub path: std::path::PathBuf,
    /// 当前窗口起点的字节偏移。
    pub off: u64,
    /// 当前页。
    pub page: Page,
    /// 搜索输入态（`Some` = 正在输入查询串；`None` = 普通浏览态）。
    pub query: Option<soxbot_shell_tui::input::LineEditor>,
    /// 上一次搜索的提示（命中/未命中）；`None` = 无提示。
    pub notice: Option<String>,
    /// 窗口大小（字节）。
    pub window: usize,
}

impl Viewer {
    /// 打开一个任务的输出（从文件开头读第一页）。
    pub fn open(
        task_id: impl Into<String>,
        path: std::path::PathBuf,
        window: usize,
    ) -> std::io::Result<Self> {
        let page = read_page(&path, 0, window)?;
        Ok(Self {
            task_id: task_id.into(),
            path,
            off: page.start,
            page,
            query: None,
            notice: None,
            window,
        })
    }

    /// 重读当前页（任务还在写 ⇒ 刷新能看到新内容；EOF 未到则页尾增长）。
    pub fn refresh(&mut self) -> std::io::Result<()> {
        self.page = read_page(&self.path, self.off, self.window)?;
        self.off = self.page.start;
        Ok(())
    }

    /// 下一页（无下一页 ⇒ 原地不动，返回 false）。
    pub fn next_page(&mut self) -> std::io::Result<bool> {
        if !self.page.has_next {
            return Ok(false);
        }
        self.off = self.page.end;
        self.refresh()?;
        Ok(true)
    }

    /// 上一页（无上一页 ⇒ 原地不动，返回 false）。
    pub fn prev_page(&mut self) -> std::io::Result<bool> {
        if !self.page.has_prev {
            return Ok(false);
        }
        let prev = prev_page_start(&self.path, self.off, self.window)?;
        if prev == self.off {
            return Ok(false);
        }
        self.off = prev;
        self.refresh()?;
        Ok(true)
    }

    /// 跳到文件头。
    pub fn to_top(&mut self) -> std::io::Result<()> {
        self.off = 0;
        self.refresh()
    }

    /// 跳到文件尾：向前一窗，取最后一页（用反向退页 + read_page 的语义算出末页起点）。
    pub fn to_bottom(&mut self) -> std::io::Result<()> {
        let len = self.path.metadata().map(|m| m.len()).unwrap_or(0);
        if len == 0 {
            return self.refresh();
        }
        // 从 len 向前退一窗再按页推进，走到最后一个页起点。
        let from = prev_page_start(&self.path, len, self.window)?;
        self.off = from;
        self.refresh()
    }

    /// 从当前页之后搜索 `q`；命中 ⇒ 跳到该页并返回 `Ok(true)`。
    ///
    /// 先搜当前页剩余（含当前页），再向后；到文件尾没命中 ⇒ **回绕**到 0 再搜一次
    ///（覆盖到 0 为止），仍无 ⇒ `Ok(false)`（提示由调用方渲染）。
    pub fn search(&mut self, q: &str) -> std::io::Result<bool> {
        if q.trim().is_empty() {
            return Ok(false);
        }
        if let Some(hit) = search_forward(&self.path, self.off, q, self.window)? {
            self.off = hit;
            self.refresh()?;
            return Ok(true);
        }
        if self.off > 0
            && let Some(hit) = search_forward(&self.path, 0, q, self.window)?
            && hit < self.off
        {
            self.off = hit;
            self.refresh()?;
            return Ok(true);
        }
        Ok(false)
    }

    /// **S5**：提交搜索查询串——`Ok(true)` 命中并给出提示，`Ok(false)` 未命中提示，
    /// `Err` 把错误原文作提示。提示文案按 `lang` 渲染。
    ///
    /// 抽成方法（而非留在主循环）是为了**可单测**：主循环里的 `match key` 分支
    /// 天然难以覆盖，把这部分语义搬到这里就能钉住。
    pub fn submit_query(
        &mut self,
        q: &str,
        lang: soxbot_core::i18n::Lang,
    ) -> std::io::Result<bool> {
        let hit = self.search(q)?;
        self.notice = Some(if hit {
            soxbot_core::i18n::Key::BgViewerSearchHit.render(lang, &[q, &self.off.to_string()])
        } else {
            soxbot_core::i18n::Key::BgViewerSearchNoMatch.render(lang, &[q])
        });
        Ok(hit)
    }

    /// **S5**：`submit_query` 的 `Err` 面——把错误转成提示（同样可单测）。
    pub fn submit_query_or_report(&mut self, q: &str, lang: soxbot_core::i18n::Lang) {
        if let Err(e) = self.submit_query(q, lang) {
            self.notice = Some(format!("{e}"));
        }
    }

    /// **S5**：把当前页渲染成整屏行（文档窗口内容）。
    ///
    /// 布局：第 1 行 = 标题（任务 id / 当前页字节范围），中间 = 当前页整行，
    /// 末尾 1 行 = 搜索输入态查询串 / 提示 notice / 缺省提示；整体补足 `doc_rows` 行
    /// （补空行在**尾部**——`paint_document` 贴活动区之上，补足整屏高才能让 viewer
    /// 顶对齐）。每行按 `inner_w` 列截断。
    ///
    /// 抽成方法的原因与 `submit_query` 同：主循环里的渲染分支难以单测。
    #[must_use]
    pub fn render_lines(
        &self,
        doc_rows: usize,
        inner_w: usize,
        lang: soxbot_core::i18n::Lang,
    ) -> Vec<String> {
        let inner_w = inner_w.max(20);
        let title = soxbot_core::i18n::Key::BgViewerTitle.render(
            lang,
            &[
                &self.task_id,
                &self.off.to_string(),
                &self.page.end.to_string(),
            ],
        );
        let mut vw: Vec<String> = vec![soxbot_shell_tui::render::truncate_cols(&title, inner_w)];
        // 头部 1 行 + 尾部 1 行（提示/搜索框）留白 ⇒ 正文行数 = doc_rows - 3（至少 1）。
        let body_cap = doc_rows.saturating_sub(3).max(1);
        for line in self.page.lines.iter().take(body_cap) {
            vw.push(soxbot_shell_tui::render::truncate_cols(line, inner_w));
        }
        if self.page.lines.is_empty() {
            vw.push(soxbot_core::i18n::Key::BgViewerEmpty.render(lang, &[&self.task_id]));
        }
        if let Some(q) = self.query.as_ref() {
            vw.push(soxbot_shell_tui::render::truncate_cols(
                &soxbot_core::i18n::Key::BgViewerSearchHead.render(lang, &[q.text()]),
                inner_w,
            ));
        } else if let Some(n) = self.notice.as_ref() {
            vw.push(soxbot_shell_tui::render::truncate_cols(n, inner_w));
        } else {
            vw.push(soxbot_shell_tui::render::truncate_cols(
                soxbot_core::i18n::Key::BgViewerHint.get(lang),
                inner_w,
            ));
        }
        vw.truncate(doc_rows.max(1));
        while vw.len() < doc_rows.max(1) {
            vw.push(String::new());
        }
        vw
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tmp(name: &str, body: &[u8]) -> std::path::PathBuf {
        let p =
            std::env::temp_dir().join(format!("soxbot-viewer-{name}-{}.out", std::process::id()));
        let mut f = File::create(&p).expect("create");
        f.write_all(body).expect("write");
        p
    }

    #[test]
    fn read_page_splits_on_line_boundaries() {
        let p = tmp("lines", b"a\nbb\nccc\n");
        let page = read_page(&p, 0, 16).expect("page");
        assert_eq!(page.lines, vec!["a", "bb", "ccc"]);
        assert_eq!(page.start, 0);
        assert_eq!(page.end, 9);
        assert!(!page.has_prev);
        assert!(!page.has_next, "已到文件尾");
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn partial_line_stays_for_next_page() {
        // 窗口 4 字节：读到 "aa\nb"（b 是半行）⇒ 本页只有 "aa"，end 指到半行行首。
        let p = tmp("partial", b"aa\nbb\ncc\n");
        let page = read_page(&p, 0, 4).expect("page");
        assert_eq!(page.lines, vec!["aa"]);
        assert_eq!(page.end, 3, "end 落在半行行首");
        assert!(page.has_next);

        let next = read_page(&p, page.end, 4).expect("next page");
        assert_eq!(next.lines, vec!["bb"]);
        assert!(next.has_prev);
        // 两页无缝：第二页从第一页的 end 开始。
        assert_eq!(next.start, page.end);
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn prev_page_start_returns_line_boundary() {
        let p = tmp("prev", b"aa\nbb\ncc\n");
        let page = read_page(&p, 0, 4).expect("first");
        let next = read_page(&p, page.end, 4).expect("second");
        let back = prev_page_start(&p, next.start, 4).expect("prev");
        assert_eq!(back, page.start, "回退回到上一页起点");
        assert_eq!(prev_page_start(&p, 0, 4).expect("zero"), 0, "0 无上一页");
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn pages_cover_large_file_in_bounded_windows() {
        // 5 MiB 文件，窗口 4 KiB ⇒ 每页 ≤ 4 KiB 且行数有界；全程不整读。
        let mut body = Vec::with_capacity(5 * 1024 * 1024);
        let mut i = 0u32;
        while body.len() < 5 * 1024 * 1024 {
            body.extend_from_slice(
                format!("line-{i}-xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\n").as_bytes(),
            );
            i += 1;
        }
        let p = tmp("large", &body);
        let total_lines = i as usize;
        let mut seen = 0usize;
        let mut off = 0u64;
        let mut pages = 0usize;
        loop {
            let page = read_page(&p, off, 4096).expect("page");
            pages += 1;
            // 每页字节跨度有界（窗口 + 单行余量）。
            assert!(
                page.end - page.start <= 4096 + 128,
                "page span bounded: {}",
                page.end - page.start
            );
            assert!(!page.lines.is_empty(), "非空页");
            seen += page.lines.len();
            if !page.has_next {
                break;
            }
            assert!(page.end > off, "必须推进（防死循环）");
            off = page.end;
            assert!(pages < 10_000, "页数异常");
        }
        assert_eq!(seen, total_lines, "翻页覆盖全文且不重不漏");
        assert!(pages > 100, "5MiB/4KiB 至少 >100 页（确实是分页读）");
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn search_forward_finds_and_skips() {
        let p = tmp("search", b"alpha\nbeta\ngamma\ndelta\n");
        // 从 0 找 gamma（第 3 行）：返回含它的页起始偏移。
        let hit = search_forward(&p, 0, "gAmMa", 64).expect("search");
        assert!(hit.is_some(), "大小写不敏感命中");
        let page = read_page(&p, hit.unwrap(), 64).expect("page");
        assert!(page.lines.iter().any(|l| l == "gamma"));
        // 从「gamma 页之后」找不存在的串 ⇒ None。
        let miss = search_forward(&p, page.end, "nope", 64).expect("search miss");
        assert_eq!(miss, None);
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn search_forward_bounded_over_many_pages() {
        let mut body = String::new();
        for i in 0..2000 {
            body.push_str(&format!("row-{i}\n"));
        }
        body.push_str("needle-here\n");
        let p = tmp("search-many", body.as_bytes());
        let hit = search_forward(&p, 0, "needle-here", 256).expect("search");
        assert!(hit.is_some(), "跨页也能命中");
        let page = read_page(&p, hit.unwrap(), 256).expect("page");
        assert!(page.lines.iter().any(|l| l.contains("needle-here")));
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn empty_file_and_crlf() {
        let p = tmp("empty", b"");
        let page = read_page(&p, 0, 1024).expect("empty page");
        assert!(page.lines.is_empty());
        assert!(!page.has_next && !page.has_prev);
        let _ = std::fs::remove_file(&p);

        let p = tmp("crlf", b"a\r\nb\r\n");
        let page = read_page(&p, 0, 1024).expect("crlf page");
        assert_eq!(page.lines, vec!["a", "b"], "CRLF 的 \\r 已剥");
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn viewer_pages_scroll_and_search() {
        let mut body = String::new();
        for i in 0..500 {
            body.push_str(&format!("row-{i:04}\n"));
        }
        body.push_str("needle-target\n");
        let p = tmp("viewer", body.as_bytes());
        // 窗口 200 字节 ⇒ 每页约 25 行（12 字节/行）。
        let mut v = Viewer::open("bg-1", p.clone(), 200).expect("open");
        assert!(v.page.lines[0].starts_with("row-0000"), "首页从文件头开始");

        assert!(v.next_page().expect("next"), "有下一页");
        assert!(v.page.has_prev, "第二页有上一页");
        assert!(!v.page.lines[0].starts_with("row-0000"), "已翻走");
        assert!(v.prev_page().expect("prev"), "能回上一页");
        assert!(v.page.lines[0].starts_with("row-0000"), "回到首页");

        // 搜索跨页命中 needle-target（在文件尾部）。
        assert!(v.search("Needle-Target").expect("search"), "跨页搜索命中");
        assert!(
            v.page.lines.iter().any(|l| l.contains("needle-target")),
            "跳到命中所在页"
        );
        // 再搜同一个（已在命中页、其后无匹配、回绕也无更早）⇒ 仍能命中一次（回绕）。
        assert!(v.search("needle-target").expect("search again"));
        // 搜不存在的 ⇒ false，且不挪页。
        let before = v.off;
        assert!(!v.search("definitely-absent").expect("miss"));
        assert_eq!(v.off, before, "未命中不挪动视口");

        // 跳到文件尾 ⇒ 末页含 needle-target（它是最后一行）。
        v.to_bottom().expect("bottom");
        assert!(v.page.lines.iter().any(|l| l.contains("needle-target")));
        assert!(!v.page.has_next, "末页无下一页");

        // 跳到文件头 ⇒ 回到第一页。
        v.to_top().expect("top");
        assert!(v.page.lines[0].starts_with("row-0000"));
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn viewer_sees_growing_file() {
        use std::fs::OpenOptions;
        let p = tmp("grow", b"one\n");
        let mut v = Viewer::open("bg-2", p.clone(), 1024).expect("open");
        assert_eq!(v.page.lines, vec!["one"]);
        assert!(!v.page.has_next);

        // 运行中的任务继续写（S1 增量落盘）⇒ refresh 能看到新内容。
        let mut f = OpenOptions::new().append(true).open(&p).expect("append");
        f.write_all(b"two\nthree\n").expect("write");
        drop(f);
        v.refresh().expect("refresh");
        assert_eq!(v.page.lines, vec!["one", "two", "three"], "新输出立即可见");
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn single_overlong_line_is_isolated_page() {
        // 一行 10 KiB + 换行 + 下一行；窗口 1 KiB ⇒ 超长行独占一页（不越界死循环）。
        let mut body = vec![b'x'; 10 * 1024];
        body.push(b'\n');
        body.extend_from_slice(b"tail\n");
        let p = tmp("longline", &body);
        let page = read_page(&p, 0, 1024).expect("page");
        assert_eq!(page.lines.len(), 1, "超长行单独成页");
        assert!(page.lines[0].len() >= 10 * 1024, "整行都在（上限内）");
        assert!(page.has_next);
        let next = read_page(&p, page.end, 1024).expect("next");
        assert_eq!(next.lines, vec!["tail"], "下一页从下一行开始");
        let _ = std::fs::remove_file(p);
    }

    /// `submit_query`：命中 ⇒ 提示含查询串、返回 true 且视口跳到命中页。
    #[test]
    fn submit_query_hit_sets_notice_and_moves() {
        use soxbot_core::i18n::Lang;
        let body = b"alpha\nbeta\ngamma\n";
        let p = tmp("sq-hit", body);
        let mut v = Viewer::open("t", p.clone(), 8).expect("open");
        let hit = v.submit_query("gamma", Lang::Zh).expect("query");
        assert!(hit, "应命中 gamma");
        assert!(v.notice.as_deref().unwrap_or("").contains("gamma"));
        let _ = std::fs::remove_file(p);
    }

    /// `submit_query`：未命中 ⇒ 提示、返回 false、视口不动。
    #[test]
    fn submit_query_miss_sets_notice_keeps_offset() {
        use soxbot_core::i18n::Lang;
        let p = tmp("sq-miss", b"alpha\nbeta\n");
        let mut v = Viewer::open("t", p.clone(), 8).expect("open");
        let before = v.off;
        let hit = v.submit_query("zzz-not-there", Lang::Zh).expect("query");
        assert!(!hit, "不应命中");
        assert_eq!(v.off, before, "未命中视口不动");
        assert!(v.notice.is_some(), "未命中应有提示");
        let _ = std::fs::remove_file(p);
    }

    /// `submit_query_or_report`：空查询 ⇒ 仍置提示（走 no-match 分支不 panic）。
    #[test]
    fn submit_query_empty_is_handled() {
        use soxbot_core::i18n::Lang;
        let p = tmp("sq-empty", b"only\n");
        let mut v = Viewer::open("t", p.clone(), 8).expect("open");
        v.submit_query_or_report("   ", Lang::Zh);
        // 空串 ⇒ search 返回 false ⇒ no-match 提示（有值即可，不 panic）。
        assert!(v.notice.is_some());
        let _ = std::fs::remove_file(p);
    }

    /// `render_lines`：标题行 + 正文 + 缺省提示，且总行数恰为 `doc_rows`。
    #[test]
    fn render_lines_pads_to_doc_rows() {
        use soxbot_core::i18n::Lang;
        let p = tmp("rl-pad", b"one\ntwo\n");
        let v = Viewer::open("bg-9", p.clone(), 64).expect("open");
        let rows = v.render_lines(10, 80, Lang::Zh);
        assert_eq!(rows.len(), 10, "必须补足 doc_rows 行");
        assert!(rows[0].contains("bg-9"), "标题含任务 id：{}", rows[0]);
        assert!(rows[1].contains("one"), "正文首行：{}", rows[1]);
        // 末尾应有缺省提示（无 notice、无 query）。
        let nonempty: Vec<_> = rows.iter().filter(|r| !r.is_empty()).collect();
        assert!(nonempty.len() >= 3);
        let _ = std::fs::remove_file(p);
    }

    /// `render_lines`：空文件 ⇒ 空态文案出现在正文位置。
    #[test]
    fn render_lines_empty_file_shows_empty_notice() {
        use soxbot_core::i18n::Lang;
        let p = tmp("rl-empty", b"");
        let v = Viewer::open("bg-empty", p.clone(), 64).expect("open");
        let rows = v.render_lines(6, 80, Lang::Zh);
        assert_eq!(rows.len(), 6);
        assert!(
            rows.iter().any(|r| r.contains("bg-empty")),
            "空态文案应含任务 id"
        );
        let _ = std::fs::remove_file(p);
    }

    /// `render_lines`：notice 与 query 两种尾部形态各覆盖一次。
    #[test]
    fn render_lines_tail_states() {
        use soxbot_core::i18n::Lang;
        let p = tmp("rl-tail", b"alpha\n");
        let mut v = Viewer::open("t", p.clone(), 64).expect("open");
        v.notice = Some("HITMARKER".into());
        let rows = v.render_lines(8, 80, Lang::Zh);
        assert!(
            rows.iter().any(|r| r.contains("HITMARKER")),
            "notice 应出现在尾部"
        );

        v.query = Some(soxbot_shell_tui::input::LineEditor::new());
        v.query.as_mut().unwrap().insert('k');
        let rows2 = v.render_lines(8, 80, Lang::Zh);
        // 查询输入态：应出现搜索标题（含查询串字符）。
        assert!(rows2.iter().any(|r| r.contains('k')), "查询串应出现在尾部");
        let _ = std::fs::remove_file(p);
    }
}
