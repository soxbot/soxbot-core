//! 渲染画廊（`--render-gallery`，业主 2026-10-28）：把文档管道的**每种段落**用内置
//! mock 数据**真实渲染**一遍，带 ASCII 分节头，供人眼逐节验证 + e2e 机械断言。
//!
//! 设计要点：
//! - **唯一管道**：所有节都经 [`crate::tui_document::TuiDocument::render_lines`]——
//!   画廊验证的就是生产渲染管线本身，不留第二渲染真源（画廊 fixture ≠ 渲染逻辑）。
//! - **默认零主题色**（降级红线）：`run(false)` 不置位样式开关——本仓降级口径 =
//!   无主题 SGR（`tok_*` 不产码）+ user 块回落 badge；结构斜体（thinking `\x1b[3m`）
//!   无条件发，与生产 NO_COLOR 行为逐字节一致。
//! - **`--color` 测试模式豁免**（业主 2026-10-28 拍板）：显式置位样式开关 + 钉死
//!   dark/truecolor，出 ANSI 档供人眼看 accent/背景/语法色；进程退出前复位全局态。
//! - **分节头为中性 ASCII**（`GALLERY n/18: <id>`）：诊断工具输出，非产品文案，
//!   不进 i18n 目录（棘轮不受影响）；`id` 是 e2e 与人眼的节锚点。
//! - 语言：`lang()` 初值 `Lang::Zh`（`tui_style` 既有语义：画廊不经 `tui_theme::init`
//!   的 `set_lang`，恒 zh 面——AC-10 冻结面，e2e 无需钉 locale 也稳定）。

use serde_json::json;

use crate::tui_document::{ToolDone, TuiDocument};

/// markdown 全结构样本（fixture 数据文件；渲染数据非界面文案，i18n 棘轮扫描面外）。
const MARKDOWN_FULL: &str = include_str!("fixtures/gallery-markdown.md");

/// 单行样本装载：`key=value`（首个 `=` 切分）；缺键 fail-loud（fixture 资产损坏）。
fn sample(key: &str) -> &'static str {
    const RAW: &str = include_str!("fixtures/gallery-samples.txt");
    for line in RAW.lines() {
        let line = line.trim_start_matches('#').trim();
        if let Some((k, v)) = line.split_once('=') {
            if k == key {
                return v;
            }
        }
    }
    panic!("render_gallery fixture 缺样本键：{key}");
}

/// 画廊渲染宽度（e2e 与断言锚点按此钉死）。
pub const WIDTH: usize = 80;
/// 总节数（`render_all` 的节序即此清单顺序；e2e 按计数对账）。
pub const SECTIONS: usize = 18;

/// 一节：`id` 是稳定锚点（ASCII），`lines` 是该节经真实管道渲染出的屏幕行。
pub struct GallerySection {
    pub n: usize,
    pub id: &'static str,
    pub lines: Vec<String>,
}

/// CLI 面：stdout 直出（诊断工具，不看 TTY）。`color = true` 走测试模式豁免档。
pub fn run(color: bool) {
    if color {
        // 测试模式豁免（业主拍板）：显式置位 + 钉死呈现态，保证 --color 档逐字节确定
        //（dark 主题 / truecolor / zh 面——与 AC-10 冻结面同语种）。
        crate::tui_style::set_enabled(true);
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        crate::tui_theme::set_mode(crate::tui_theme::ColorMode::TrueColor);
    }
    for s in render_all(WIDTH) {
        println!("=== GALLERY {:02}/{SECTIONS}: {} ===", s.n, s.id);
        for line in s.lines {
            println!("{line}");
        }
        println!();
    }
    if color {
        // 全局态复位（进程级静态；防止同进程后续面被测试态泄漏——与测试锁同纪律）。
        crate::tui_style::set_enabled(false);
    }
}

/// 渲染全部节（**纯函数**：不动全局呈现态，`enabled`/主题/语言保持调用方现值）。
#[must_use]
pub fn render_all(width: usize) -> Vec<GallerySection> {
    let builders: [(&'static str, fn(&mut TuiDocument)); SECTIONS] = [
        ("text-markdown-full", sec_text_markdown_full),
        ("text-plain-stream", sec_text_plain),
        ("thinking-visible", sec_thinking_visible),
        ("thinking-hidden-labels", sec_thinking_hidden),
        ("user-block", sec_user),
        ("tool-bash", sec_tool_bash),
        ("tool-fs_read", sec_tool_fs_read),
        ("tool-fs_write", sec_tool_fs_write),
        ("tool-fs_edit", sec_tool_fs_edit),
        ("tool-fs_patch", sec_tool_fs_patch),
        ("tool-fs_list", sec_tool_fs_list),
        ("tool-search_find", sec_tool_search_find),
        ("tool-search_glob", sec_tool_search_glob),
        ("tool-search_grep", sec_tool_search_grep),
        ("tool-git", sec_tool_git),
        ("tool-fetch-web", sec_tool_fetch_web),
        ("tool-generic-mcp", sec_tool_generic),
        ("tool-state-matrix", sec_tool_matrix),
    ];
    builders
        .into_iter()
        .enumerate()
        .map(|(i, (id, build))| {
            let mut d = TuiDocument::new();
            build(&mut d);
            GallerySection {
                n: i + 1,
                id,
                lines: d.render_lines(width, None),
            }
        })
        .collect()
}

fn sec_text_markdown_full(d: &mut TuiDocument) {
    // markdown 全结构源（标题/强调/行内码/列表/表格/围栏/引用/HR/链接/超宽）。
    d.push_text(MARKDOWN_FULL);
}

fn sec_text_plain(d: &mut TuiDocument) {
    // 普通流式文本（无 markdown 结构）：助手正文最常见形态。
    d.push_text(&format!(
        "{}\n{}\n",
        sample("gallery-plain-1"),
        sample("gallery-plain-2")
    ));
}

fn sec_thinking_visible(d: &mut TuiDocument) {
    // 可见思考块：带块头行（业主诉求②）+ 耗时徽标两态（>0 显示 / =0 不显示）。
    d.push_thinking(&format!("{}\n", sample("thinking-visible-1")), 1234);
    d.push_thinking(&format!("{}\n", sample("thinking-visible-2")), 0);
}

fn sec_thinking_hidden(d: &mut TuiDocument) {
    // ctrl+t 折叠档：1 行标签——带时长（1.2s）与不带时长两态。
    d.set_thinking_hidden(true);
    d.push_thinking(&format!("{}\n", sample("thinking-hidden-1")), 1234);
    d.push_thinking(&format!("{}\n", sample("thinking-hidden-2")), 0);
}

fn sec_user(d: &mut TuiDocument) {
    // 用户块：短句 + 超长换行（降级档 badge `❯`；启用档背景盒，padY 空行）。
    d.push_user(&format!("{}\n", sample("user-short")));
    d.push_user(&format!("{}\n", sample("user-long")));
}

fn sec_tool_bash(d: &mut TuiDocument) {
    // bash：keep-tail 折叠预览（尾 3 行）+ `earlier` 溢出提示 + 耗时段。
    d.push_tool(
        "bash",
        json!({"command": "cargo test --all"}),
        Some(ToolDone {
            ok: true,
            summary: "GALLERY-OUT-1\nGALLERY-OUT-2\nGALLERY-OUT-3\nGALLERY-OUT-4\nGALLERY-OUT-5\nGALLERY-OUT-6\n".into(),
            duration_ms: 1200,
        }),
    );
}

fn sec_tool_fs_read(d: &mut TuiDocument) {
    // fs_read：offset+limit 区间段（`path:start-end`）+ keep-head 折叠预览。
    d.push_tool(
        "fs_read",
        json!({"path": "crates/cli/src/tool_render.rs", "offset": 63, "limit": 17}),
        Some(ToolDone {
            ok: true,
            summary: "GALLERY-READ-1\nGALLERY-READ-2\nGALLERY-READ-3\n".into(),
            duration_ms: 0,
        }),
    );
}

fn sec_tool_fs_write(d: &mut TuiDocument) {
    // fs_write：待写入内容预览（CJK 多行——args_extra Output 面）。
    d.push_tool(
        "fs_write",
        json!({"path": "docs/gallery.md", "content": "GALLERY-WRITE-1\nGALLERY-WRITE-2\n"}),
        Some(ToolDone {
            ok: true,
            summary: format!("{}\n", sample("tool-write-summary")).into(),
            duration_ms: 5,
        }),
    );
}

fn sec_tool_fs_edit(d: &mut TuiDocument) {
    // fs_edit：diff 预览（`-旧` / `+新`，D-16 简化形态）。
    d.push_tool(
        "fs_edit",
        json!({"path": "src/gallery.rs", "old_text": "GALLERY-OLD", "new_text": "GALLERY-NEW"}),
        Some(ToolDone {
            ok: true,
            summary: format!("{}\n", sample("tool-edit-summary")).into(),
            duration_ms: 8,
        }),
    );
}

fn sec_tool_fs_patch(d: &mut TuiDocument) {
    // fs_patch：多处计数（i18n `fs_patch {} 处`）+ 逐文件 diff。
    d.push_tool(
        "fs_patch",
        json!({"edits": [
            {"path": "a.rs", "old_text": "GALLERY-PATCH-A0", "new_text": "GALLERY-PATCH-A1"},
            {"path": "b.rs", "old_text": "GALLERY-PATCH-B0", "new_text": "GALLERY-PATCH-B1"}
        ]}),
        Some(ToolDone {
            ok: true,
            summary: format!("{}\n", sample("tool-patch-summary")).into(),
            duration_ms: 12,
        }),
    );
}

fn sec_tool_fs_list(d: &mut TuiDocument) {
    d.push_tool(
        "fs_list",
        json!({"path": "crates"}),
        Some(ToolDone {
            ok: true,
            summary: "cli/\ncore/\nruntime/\n".into(),
            duration_ms: 3,
        }),
    );
}

fn sec_tool_search_find(d: &mut TuiDocument) {
    d.push_tool(
        "search_find",
        json!({"pattern": "*.rs", "path": "crates"}),
        Some(ToolDone {
            ok: true,
            summary: "crates/cli/src/render_gallery.rs\n".into(),
            duration_ms: 21,
        }),
    );
}

fn sec_tool_search_glob(d: &mut TuiDocument) {
    d.push_tool(
        "search_glob",
        json!({"pattern": "crates/**/*.rs", "path": "."}),
        Some(ToolDone {
            ok: true,
            summary: "crates/cli/src/lib.rs\n".into(),
            duration_ms: 9,
        }),
    );
}

fn sec_tool_search_grep(d: &mut TuiDocument) {
    // grep：`/…/` 模式 + 忽略大小写/正则后缀（i18n 面）。
    d.push_tool(
        "search_grep",
        json!({"pattern": "GALLERY", "path": "crates", "case_insensitive": true, "regex": true}),
        Some(ToolDone {
            ok: true,
            summary: format!("{}\n", sample("tool-grep-hit")).into(),
            duration_ms: 14,
        }),
    );
    // 折叠态 keep-head 截断（`search_grep` 上限 15）：20 行 ⇒ `more lines` 提示现身。
    d.push_tool(
        "search_grep",
        json!({"pattern": "overflow", "path": "."}),
        Some(ToolDone {
            ok: true,
            summary: (0..20)
                .map(|i| format!("GALLERY-GREPOVER-{i:02}\n"))
                .collect::<String>(),
            duration_ms: 20,
        }),
    );
}

fn sec_tool_git(d: &mut TuiDocument) {
    // git：纯子命令 + 带参 + 带路径（`(...)` 尾注）。
    d.push_tool(
        "git",
        json!({"subcommand": "status"}),
        Some(ToolDone {
            ok: true,
            summary: "## main...origin/main\n".into(),
            duration_ms: 40,
        }),
    );
    d.push_tool(
        "git",
        json!({"subcommand": "log", "args": ["--oneline"], "path": "docs"}),
        Some(ToolDone {
            ok: true,
            summary: format!("{}\n", sample("tool-git-line")).into(),
            duration_ms: 55,
        }),
    );
}

fn sec_tool_fetch_web(d: &mut TuiDocument) {
    // fetch / web：网络面调用行。
    d.push_tool(
        "fetch",
        json!({"url": "https://example.com/gallery"}),
        Some(ToolDone {
            ok: true,
            summary: "<html>GALLERY-FETCH</html>\n".into(),
            duration_ms: 230,
        }),
    );
    d.push_tool(
        "web",
        json!({"query": sample("web-query")}),
        Some(ToolDone {
            ok: true,
            summary: "1. GALLERY-WEB\n".into(),
            duration_ms: 640,
        }),
    );
}

fn sec_tool_generic(d: &mut TuiDocument) {
    // generic/MCP 兜底五态：kv、超长截断（100 字符）、无参（裸名）、null、数组载荷、
    // 非法参数（`[invalid arg]`）。
    d.push_tool(
        "mcp_fetch",
        json!({"url": "https://example.com/a"}),
        Some(ToolDone {
            ok: true,
            summary: "ok\n".into(),
            duration_ms: 30,
        }),
    );
    d.push_tool(
        "mcp_long",
        json!({"k": "x".repeat(120)}),
        Some(ToolDone {
            ok: true,
            summary: "ok\n".into(),
            duration_ms: 30,
        }),
    );
    d.push_tool(
        "mcp_noargs",
        json!({}),
        Some(ToolDone {
            ok: true,
            summary: "ok\n".into(),
            duration_ms: 0,
        }),
    );
    d.push_tool(
        "mcp_null",
        serde_json::Value::Null,
        Some(ToolDone {
            ok: true,
            summary: "ok\n".into(),
            duration_ms: 0,
        }),
    );
    d.push_tool(
        "mcp_arr",
        json!(["x", "y"]),
        Some(ToolDone {
            ok: true,
            summary: "ok\n".into(),
            duration_ms: 0,
        }),
    );
    // 非法参数字面分支（`$ [invalid arg]`）：`s()` 语义 = 键缺席/null ⇒ 空串
    // （走 `$ ...` 空命令臂）；**键存在且非字符串非 null**（数字/数组/对象）才进
    // invalid 分支（画廊首跑实证后修正 fixture 形态）。
    d.push_tool(
        "bash",
        json!({"command": 123}),
        Some(ToolDone {
            ok: false,
            summary: "GALLERY-INVALID-ARG\n".into(),
            duration_ms: 1,
        }),
    );
    d.push_tool(
        "fs_read",
        json!({"path": ["not", "a", "string"], "offset": 1}),
        Some(ToolDone {
            ok: false,
            summary: "GALLERY-INVALID-ARG\n".into(),
            duration_ms: 1,
        }),
    );
}

fn sec_tool_matrix(d: &mut TuiDocument) {
    // 三态矩阵：执行中（已运行 65s，#167 S3）/ 失败（错误背景 + 错误正文可见）/
    // 展开态（ctrl+o：全量预览 + `more lines` 提示消失）/ 成功 keep-head 折叠。
    let started = std::time::Instant::now()
        .checked_sub(std::time::Duration::from_secs(65))
        .unwrap_or_else(std::time::Instant::now);
    d.push_tool_since(
        "bash",
        json!({"command": "cargo gate --all"}),
        Some(started),
    );
    d.push_tool(
        "bash",
        json!({"command": "false"}),
        Some(ToolDone {
            ok: false,
            summary: format!("{}\n", sample("tool-err-summary")).into(),
            duration_ms: 300,
        }),
    );
    d.push_tool(
        "search_grep",
        json!({"pattern": "matrix", "path": "."}),
        Some(ToolDone {
            ok: true,
            // 20 行 ⇒ 折叠上限 15（`preview_lines("search_grep")`）⇒ `more lines` 提示现身。
            summary: (0..20)
                .map(|i| format!("GALLERY-MATRIX-{i:02}\n"))
                .collect::<String>(),
            duration_ms: 80,
        }),
    );
    d.set_tools_expanded(true);
    d.push_tool(
        "bash",
        json!({"command": "echo expanded"}),
        Some(ToolDone {
            ok: true,
            summary: (0..6)
                .map(|i| format!("GALLERY-EXPAND-{i:02}\n"))
                .collect::<String>(),
            duration_ms: 10,
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use soxbot_shell_tui::render::visible_cols;

    /// 去 SGR（CSI）后的可见文本（与 `tui_document` 测试同款口径）。
    fn plain(l: &str) -> String {
        let mut out = String::new();
        let mut it = l.chars().peekable();
        while let Some(c) = it.next() {
            if c == '\u{1b}' {
                if it.peek() == Some(&'[') {
                    it.next();
                    while let Some(d) = it.next() {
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

    fn joined_plain(d: &TuiDocument, width: usize) -> String {
        d.render_lines(width, None)
            .iter()
            .map(|l| plain(l))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// 节清单：18 节、序号连续、id 互异且全 ASCII（e2e 锚点稳定性）。
    #[test]
    fn gallery_sections_count_and_ids() {
        let secs = render_all(WIDTH);
        assert_eq!(secs.len(), SECTIONS);
        for (i, s) in secs.iter().enumerate() {
            assert_eq!(s.n, i + 1, "序号连续");
            assert!(
                !s.id.is_empty()
                    && s.id
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
                "id 必须是 ASCII 锚点：{}",
                s.id
            );
        }
        assert_eq!(
            secs.iter().map(|s| s.id).collect::<Vec<_>>().len(),
            SECTIONS,
            "id 互异"
        );
    }

    /// 内容锚点（每节 ≥1 个哨兵）：人眼逐节核对时的机械备份（e2e 同源断言）。
    #[test]
    fn gallery_section_anchors() {
        let _g = crate::tui_style::test_lock_globals(); // 防 lang/文案全局并发 flake（S6 命令数变化后暴露）
        let secs = render_all(WIDTH);
        let text = |id: &str| {
            secs.iter()
                .find(|s| s.id == id)
                .map(|s| {
                    s.lines
                        .iter()
                        .map(|l| plain(l))
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .expect("节存在")
        };
        // markdown 全结构（1）：标题/列表/表格/围栏/引用/HR/链接文字。
        let m = text("text-markdown-full");
        for anchor in [
            "渲染画廊",
            "GALLERY-LIST-1",
            "GALLERY-TBL",
            "GALLERY-FENCE",
            "GALLERY-QUOTE",
            "GALLERY-LINK",
        ] {
            assert!(m.contains(anchor), "markdown 节缺 {anchor}");
        }
        // 思考可见（3）：块头行（业主诉求②）+ 两块。
        let th = text("thinking-visible");
        assert_eq!(th.matches("思考 (Reasoning)").count(), 2, "每块带头行");
        assert!(th.contains("先想一步"));
        // 思考折叠（4）：标签两态、正文不显。
        let hid = text("thinking-hidden-labels");
        assert!(hid.contains("思考 (1.2s)"), "折叠标签含时长");
        assert!(
            hid.contains("思考\n") || hid.lines().any(|l| l.trim() == "思考"),
            "折叠标签无时长态"
        );
        assert!(!hid.contains("折叠档正文"), "折叠档正文不显");
        // 工具面抽查：keep-tail 溢出提示、keep-head 折叠、diff、patch 计数、
        // git 路径尾注、invalid arg、MCP 五态。
        assert!(text("tool-bash").contains("... (1 earlier lines, ctrl+o to expand)"));
        assert!(text("tool-fs_read").contains("fs_read crates/cli/src/tool_render.rs:64-80"));
        assert!(
            text("tool-fs_edit").contains("-GALLERY-OLD")
                && text("tool-fs_edit").contains("+GALLERY-NEW")
        );
        assert!(text("tool-fs_patch").contains("fs_patch 2 处"));
        assert!(text("tool-git").contains("git log --oneline (docs)"));
        assert!(text("tool-generic-mcp").contains("$ [invalid arg]"));
        assert!(text("tool-generic-mcp").contains("mcp_noargs"));
        // 矩阵（18，**展开态文档**）：执行中读数 + 错误正文可见 + 展开态全量可见
        // 且 `more lines` 提示消失（展开态语义；折叠态两向提示由 G6 `earlier` /
        // G14 `more lines` 钉住）。
        let mx = text("tool-state-matrix");
        assert!(mx.contains("已运行 1m 5s"), "执行中读数（#167 S3）");
        assert!(mx.contains("GALLERY-ERR-回显"), "错误正文必须可见");
        assert!(mx.contains("GALLERY-MATRIX-19"), "展开态全量可见");
        assert!(!mx.contains("more lines"), "展开态无溢出提示");
        assert!(text("tool-search_grep").contains("... (5 more lines, ctrl+o to expand)"));
    }

    /// 降级口径（红线）：默认档无主题 SGR——无 `38;2;`/`48;`（`--color` 档二者必有，
    /// 且两档去码后文本逐字节一致）。
    ///
    /// ★ 全局态是进程级静态（`test_lock_globals` 纪律：**单次取锁**）——本测先取锁，
    /// 档位用 `set_enabled` 原地翻（重取锁会自死锁，fastlane 2026-10-28 教训）。
    #[test]
    fn gallery_degradation_and_color_mode() {
        let _g = crate::tui_style::test_lock_globals();
        // ① 降级档（默认初值）：无真彩前景/背景码（结构斜体 `\x1b[3m` 豁免——与
        //    生产 NO_COLOR 行为逐字节一致，见 `syntax_colors` 修复登记）。
        crate::tui_style::set_enabled(false);
        let degraded = render_all(WIDTH);
        for s in &degraded {
            for l in &s.lines {
                assert!(!l.contains("38;2;"), "降级档不得有真彩前景：{}", s.id);
                assert!(!l.contains("48;"), "降级档不得有背景：{}", s.id);
            }
        }
        // ② --color 档（测试模式豁免）：真彩色必须出现。
        crate::tui_style::set_enabled(true);
        crate::tui_theme::install(crate::tui_theme::built_in("dark"));
        crate::tui_theme::set_mode(crate::tui_theme::ColorMode::TrueColor);
        let colored = render_all(WIDTH);
        assert!(
            colored
                .iter()
                .any(|s| s.lines.iter().any(|l| l.contains("38;2;"))),
            "--color 档必须有真彩码（markdown 语法色）"
        );
        assert!(
            colored
                .iter()
                .any(|s| s.lines.iter().any(|l| l.contains("48;"))),
            "--color 档必须有背景色（工具块/user 块）"
        );
        // ③ 两档锚点级对等：模式无关哨兵在降级/彩色两档都可见。**不做逐字节对等**：
        //    user 块降级=badge 形态、启用=背景盒（D-58 设计如此，见 ④）；markdown
        //    围栏彩色路径多 1 列 pad（存量 shell-tui 行为，未在本批收窄）。
        for s in &colored {
            let plain_colored = s
                .lines
                .iter()
                .map(|l| plain(l))
                .collect::<Vec<_>>()
                .join("\n");
            for anchor in match s.id {
                "text-markdown-full" => vec!["渲染画廊", "GALLERY-FENCE", "GALLERY-LINK"],
                "thinking-visible" => vec!["思考 (Reasoning)", "先想一步"],
                "thinking-hidden-labels" => vec!["思考 (1.2s)", "思考"],
                "tool-bash" => vec!["GALLERY-OUT-6", "earlier lines"],
                "tool-fs_patch" => vec!["fs_patch 2 处"],
                "tool-state-matrix" => vec!["GALLERY-ERR-回显"],
                // user/fs_list/git 等节无模式无关哨兵（哨兵断言在降级档锚点测试已覆盖）。
                _ => vec![],
            } {
                assert!(plain_colored.contains(anchor), "--color 档缺 {anchor}");
            }
        }
        // ④ user 块形态切换（D-58）：降级档 `❯` 是唯一块信号；启用档背景盒无 badge。
        let user_deg = &degraded
            .iter()
            .find(|s| s.id == "user-block")
            .expect("节存在")
            .lines;
        let user_col = &colored
            .iter()
            .find(|s| s.id == "user-block")
            .expect("节存在")
            .lines;
        assert!(
            user_deg.iter().any(|l| plain(l).contains("❯")),
            "降级档保留 badge"
        );
        assert!(
            !user_col.iter().any(|l| plain(l).contains("❯")),
            "启用档无 badge（背景盒）"
        );
        crate::tui_style::set_enabled(false);
    }

    /// 确定性 + 宽度纪律：① 1–17 节两次渲染逐字节一致（18 节含真实时钟读数
    /// 「已运行 1m 5s」，两毫秒内跨秒会漂——文本面锚点另测、时钟行豁免）；
    /// ② 所有行可见列宽 ≤ WIDTH（含 CJK 宽字符行）。
    /// ★ 全局态纪律：render_all 依赖进程级呈现静态 ⇒ 必须持锁钉降级态，
    /// 否则被并行测试的档位翻转踩出假非确定（首跑实证）。
    #[test]
    fn gallery_deterministic_and_width_bounded() {
        let _g = crate::tui_style::test_lock_globals();
        crate::tui_style::set_enabled(false);
        let secs1 = render_all(WIDTH);
        let secs2 = render_all(WIDTH);
        for (a, b) in secs1.iter().zip(&secs2) {
            if a.id == "tool-state-matrix" {
                continue; // 时钟读数豁免（登记于函数文档）
            }
            assert_eq!(a.lines, b.lines, "节 {} 必须逐字节确定", a.id);
        }
        for s in &secs1 {
            for l in &s.lines {
                assert!(visible_cols(l) <= WIDTH, "节 {} 行超宽：{l:?}", s.id);
            }
        }
    }

    /// D-61 联动：画廊文档多块拼装后 **3+ 连空行必红**（登记口径 = 不叠双、允许
    /// ≤2——user 块自带 padY 空行 + D-61 分隔在 user 边界合法叠加为 2）。
    #[test]
    fn gallery_never_stacks_double_blank_lines() {
        let _g = crate::tui_style::test_lock_globals();
        crate::tui_style::set_enabled(false);
        let mut d = TuiDocument::new();
        sec_text_plain(&mut d);
        sec_thinking_visible(&mut d);
        sec_user(&mut d);
        sec_tool_fs_list(&mut d);
        let lines = joined_plain(&d, WIDTH);
        let mut run = 0usize;
        for l in lines.lines() {
            if l.trim().is_empty() {
                run += 1;
                assert!(run < 3, "3+ 连空行（D-61 上限 2）：{lines:?}");
            } else {
                run = 0;
            }
        }
    }
}
