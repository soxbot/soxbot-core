//! `fs` 工具组：read / write / edit / list（§4.6：受 workspace 白名单约束，越界拒绝）。

use std::path::Path;

use serde::Deserialize;

use super::error::{ToolError, ToolErrorCode};
use super::sandbox::PathSandbox;

/// read 单次返回上限（防一击撑爆上下文；超出截断+标记）。
const READ_LIMIT: usize = 256 * 1024;

/// 定位读单次返回行数上限（#117；超出钳制并提示）。
const MAX_LINES: usize = 2000;

#[derive(Debug, Deserialize)]
pub struct ReadParams {
    pub path: String,
    /// 起始行号（0 基；#117）。缺省 ⇒ 从首行。
    #[serde(default)]
    pub offset: Option<usize>,
    /// 读取行数（#117）。缺省 ⇒ [`MAX_LINES`]。
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct WriteParams {
    pub path: String,
    pub content: String,
}

#[derive(Debug, Deserialize)]
pub struct EditParams {
    pub path: String,
    pub old_text: String,
    pub new_text: String,
}

#[derive(Debug, Deserialize)]
pub struct ListParams {
    pub path: String,
}

/// 从 LLM tool_call 参数解析（缺字段/形状不符 ⇒ 结构化 InvalidParams + 形状提示）。
pub(crate) fn parse_params<T: serde::de::DeserializeOwned>(
    tool: &str,
    shape: &str,
    args: &serde_json::Value,
) -> Result<T, ToolError> {
    serde_json::from_value(args.clone()).map_err(|e| {
        ToolError::new(
            ToolErrorCode::InvalidParams,
            format!("{tool} 参数不合法：{e}；期望形状：{shape}"),
        )
    })
}

/// fs_read：无定位参数 ⇒ 返回文件全文（UTF-8；>256KB 截断+标记）；
/// 带 `offset`/`limit` ⇒ 按行定位读（#117，0 基行号）。
pub fn read(sandbox: &PathSandbox, p: ReadParams) -> Result<String, ToolError> {
    let path = sandbox.ensure_inside(Path::new(&p.path))?;
    if path.is_dir() {
        return Err(ToolError::new(
            ToolErrorCode::InvalidParams,
            format!("{} 是目录——读取请用具体文件；列目录请用 fs_list", p.path),
        ));
    }
    let bytes = std::fs::read(&path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            ToolError::new(
                ToolErrorCode::NotFound,
                format!(
                    "文件不存在：{}（相对 workspace：{}）",
                    path.display(),
                    p.path
                ),
            )
        } else {
            ToolError::new(
                ToolErrorCode::Io,
                format!("读取失败（{}）：{e}", path.display()),
            )
        }
    })?;
    let text = std::str::from_utf8(&bytes).map_err(|_| {
        ToolError::new(
            ToolErrorCode::NotUtf8,
            format!(
                "文件不是合法 UTF-8：{}（M1a 工具只处理文本）",
                path.display()
            ),
        )
    })?;
    // 无定位参数 ⇒ 现行为（全文 ≤256KB，逐字节兼容）。
    if p.offset.is_none() && p.limit.is_none() {
        let (head, truncated) = truncate_utf8(&bytes, READ_LIMIT);
        return Ok(if truncated {
            format!("{head}\n…[已截断：文件超过 {READ_LIMIT} 字节，仅显示前 {READ_LIMIT} 字节]")
        } else {
            head
        });
    }
    Ok(read_slice(text, p.offset.unwrap_or(0), p.limit))
}

/// 定位读（0 基行号；#117）：越界诚实空面；`limit` 超上限钳制并提示；
/// 所选区间仍受 [`READ_LIMIT`] 字节上限保护。
fn read_slice(text: &str, offset: usize, limit: Option<usize>) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let total = lines.len();
    if total == 0 {
        return "（空文件）".to_string();
    }
    if offset >= total {
        return format!(
            "（offset {offset} 超出文件总行数 {total}（0 基，合法范围 0..={}）——无内容）",
            total - 1
        );
    }
    let requested = limit.unwrap_or(MAX_LINES);
    let effective = requested.min(MAX_LINES);
    let end = (offset + effective).min(total);
    let mut body = lines[offset..end].join("\n");
    if body.len() > READ_LIMIT {
        let (cut, _) = truncate_utf8(body.as_bytes(), READ_LIMIT);
        body = format!("{cut}\n…[已截断：所选区间超过 {READ_LIMIT} 字节]");
    }
    let mut notes = Vec::new();
    if requested > MAX_LINES {
        notes.push(format!("limit 已钳制到上限 {MAX_LINES}（请求 {requested}）"));
    }
    if end > offset {
        notes.push(format!(
            "共 {total} 行；本次返回第 {offset}–{} 行（0 基）",
            end - 1
        ));
    } else {
        notes.push(format!("共 {total} 行；本次返回 0 行"));
    }
    if !notes.is_empty() {
        body.push_str(&format!("\n…[{}]", notes.join("；")));
    }
    body
}

/// 按 UTF-8 字符边界截断（避免切断多字节字符产生替代垃圾）。
fn truncate_utf8(bytes: &[u8], limit: usize) -> (String, bool) {
    if bytes.len() <= limit {
        return (String::from_utf8_lossy(bytes).into_owned(), false);
    }
    let mut end = limit;
    while end > 0 && (bytes[end] & 0b1100_0000) == 0b1000_0000 {
        end -= 1; // 回退到 UTF-8 首字节
    }
    (String::from_utf8_lossy(&bytes[..end]).into_owned(), true)
}

/// fs_write：全量写入（父目录自动创建——裁定 #3；越界判定先行）。
pub fn write(sandbox: &PathSandbox, p: WriteParams) -> Result<String, ToolError> {
    let path = sandbox.ensure_inside(Path::new(&p.path))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            ToolError::new(
                ToolErrorCode::Io,
                format!("创建父目录失败（{}）：{e}", parent.display()),
            )
        })?;
    }
    std::fs::write(&path, p.content.as_bytes()).map_err(|e| {
        ToolError::new(
            ToolErrorCode::Io,
            format!("写入失败（{}）：{e}", path.display()),
        )
    })?;
    Ok(format!(
        "已写入 {} 字节 → {}",
        p.content.len(),
        path.display()
    ))
}

/// fs_edit：old_text **唯一匹配**替换（裁定 #3：0 匹配 ⇒ EditNotFound，多处 ⇒ EditNotUnique）。
pub fn edit(sandbox: &PathSandbox, p: EditParams) -> Result<String, ToolError> {
    if p.old_text.is_empty() {
        return Err(ToolError::new(
            ToolErrorCode::InvalidParams,
            "old_text 不能为空（避免误替换全文）",
        ));
    }
    let path = sandbox.ensure_inside(Path::new(&p.path))?;
    let content = std::fs::read_to_string(&path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            ToolError::new(
                ToolErrorCode::NotFound,
                format!("文件不存在：{}", path.display()),
            )
        } else {
            ToolError::new(
                ToolErrorCode::Io,
                format!("读取失败（{}）：{e}", path.display()),
            )
        }
    })?;
    let count = content.matches(&p.old_text).count();
    match count {
        0 => Err(ToolError::new(
            ToolErrorCode::EditNotFound,
            format!(
                "old_text 在 {} 中无匹配——请先 fs_read 确认精确文本（含缩进/换行）",
                path.display()
            ),
        )),
        1 => {
            let updated = content.replacen(&p.old_text, &p.new_text, 1);
            std::fs::write(&path, updated).map_err(|e| {
                ToolError::new(
                    ToolErrorCode::Io,
                    format!("回写失败（{}）：{e}", path.display()),
                )
            })?;
            Ok(format!("已替换 1 处 → {}", path.display()))
        }
        n => Err(ToolError::new(
            ToolErrorCode::EditNotUnique,
            format!(
                "old_text 在 {} 中匹配 {n} 处——要求唯一匹配，请扩大上下文使其唯一",
                path.display()
            ),
        )),
    }
}

/// fs_list：单层条目（裁定 #3），按名称排序；`类型 大小 名称` 行式输出。
pub fn list(sandbox: &PathSandbox, p: ListParams) -> Result<String, ToolError> {
    let path = sandbox.ensure_inside(Path::new(&p.path))?;
    let mut entries: Vec<(String, u64)> = Vec::new();
    let rd = std::fs::read_dir(&path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            ToolError::new(
                ToolErrorCode::NotFound,
                format!("目录不存在：{}", path.display()),
            )
        } else {
            ToolError::new(
                ToolErrorCode::Io,
                format!("列目录失败（{}）：{e}", path.display()),
            )
        }
    })?;
    for entry in rd {
        let entry = entry.map_err(|e| {
            ToolError::new(
                ToolErrorCode::Io,
                format!("列目录失败（{}）：{e}", path.display()),
            )
        })?;
        let ft = entry.file_type().map_err(|e| {
            ToolError::new(
                ToolErrorCode::Io,
                format!("读取条目类型失败（{}）：{e}", path.display()),
            )
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let kind = if ft.is_dir() {
            "dir "
        } else if ft.is_symlink() {
            "link"
        } else {
            "file"
        };
        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        entries.push((format!("{kind} {size:>10} {name}"), 0));
    }
    if entries.is_empty() {
        return Ok(format!("（空目录）{}", path.display()));
    }
    let mut lines: Vec<String> = entries.into_iter().map(|(l, _)| l).collect();
    lines.sort();
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, PathSandbox) {
        let d = tempfile::tempdir().expect("tmpdir");
        let s = PathSandbox::new(d.path()).expect("沙箱");
        (d, s)
    }

    /// #108-T8·S7：fs_write 失败双臂（父目录为文件/写目标是目录）+ list symlink 标签 + 空目录。
    #[test]
    fn t8_fs_write_fail_arms_and_list_edge() {
        let (d, sb) = fixture();
        let gate = crate::tools::approval::AllowAllGate;
        let cfg = crate::tools::bash_tool::BashConfig::default();
        let ctx = crate::tools::registry::ToolContext::new(&sb, &gate, &cfg, &crate::tools::net_tools::NET_OFF);
        // 父目录是既有文件 ⇒ create_dir_all 失败（fail-closed Io）。
        std::fs::write(d.path().join("afile"), "x").expect("写文件");
        let e = crate::tools::registry::execute(
            "fs_write",
            &serde_json::json!({"path": "afile/sub.txt", "content": "y"}),
            &ctx,
        )
        .expect_err("父目录为文件应拒");
        assert!(format!("{e}").contains("父目录"), "{e}");
        // 写入目标本身是目录 ⇒ write 失败。
        std::fs::create_dir(d.path().join("d")).expect("建目录");
        let e = crate::tools::registry::execute(
            "fs_write",
            &serde_json::json!({"path": "d", "content": "y"}),
            &ctx,
        )
        .expect_err("目录目标应拒");
        assert!(format!("{e}").contains("失败"), "{e}");
        // symlink 条目标签 + 空目录诚实面。
        std::os::unix::fs::symlink("afile", d.path().join("lnk")).expect("symlink");
        let out =
            crate::tools::registry::execute("fs_list", &serde_json::json!({"path": "."}), &ctx)
                .expect("list");
        assert!(out.contains("link"), "symlink 标签：{out}");
        let (empty, sb2) = fixture();
        let ctx2 = crate::tools::registry::ToolContext::new(&sb2, &gate, &cfg, &crate::tools::net_tools::NET_OFF);
        let _ = empty;
        let out =
            crate::tools::registry::execute("fs_list", &serde_json::json!({"path": "."}), &ctx2)
                .expect("空目录 list");
        assert!(out.contains("空目录"), "{out}");
    }

    /// TC-AC5-1（fs 组）：write → read → list 基本回路。
    #[test]
    fn tc_ac5_1_write_read_list_roundtrip() {
        let (d, s) = fixture();
        let out = write(
            &s,
            WriteParams {
                path: "sub/a.txt".into(),
                content: "你好\nworld".into(),
            },
        )
        .expect("写入");
        assert!(out.contains("已写入"), "{out}");
        let content = read(
            &s,
            ReadParams {
                path: "sub/a.txt".into(),
                offset: None,
                limit: None,
            },
        )
        .expect("读取");
        assert_eq!(content, "你好\nworld");
        let listing = list(&s, ListParams { path: ".".into() }).expect("列目录");
        assert!(listing.contains("dir"), "{listing}");
        assert!(listing.contains("sub"), "{listing}");
        assert!(d.path().join("sub/a.txt").is_file());
    }

    /// TC-AC5-1：read 目录 ⇒ InvalidParams（指向 fs_list）。
    #[test]
    fn read_directory_rejected_with_hint() {
        let (_d, s) = fixture();
        let err = read(
            &s,
            ReadParams {
                path: ".".into(),
                offset: None,
                limit: None,
            },
        )
        .expect_err("目录不可读");
        assert_eq!(err.code, ToolErrorCode::InvalidParams);
        assert!(err.message.contains("fs_list"), "{err}");
    }

    /// TC-AC5-2：fs_write 越界（绝对路径逃逸）⇒ 结构化拒绝。
    #[test]
    fn tc_ac5_2_write_outside_rejected() {
        let (_d, s) = fixture();
        let err = write(
            &s,
            WriteParams {
                path: "/tmp/soxbot-escape-test.txt".into(),
                content: "x".into(),
            },
        )
        .expect_err("越界必拒");
        assert_eq!(err.code, ToolErrorCode::PathOutsideWorkspace);
        assert!(!std::path::Path::new("/tmp/soxbot-escape-test.txt").exists());
    }

    /// edit：唯一匹配替换成功。
    #[test]
    fn edit_unique_replaces() {
        let (_d, s) = fixture();
        write(
            &s,
            WriteParams {
                path: "a.txt".into(),
                content: "alpha beta gamma".into(),
            },
        )
        .expect("写入");
        let out = edit(
            &s,
            EditParams {
                path: "a.txt".into(),
                old_text: "beta".into(),
                new_text: "BETA".into(),
            },
        )
        .expect("替换");
        assert!(out.contains("已替换 1 处"), "{out}");
        let content = read(
            &s,
            ReadParams {
                path: "a.txt".into(),
                offset: None,
                limit: None,
            },
        )
        .expect("读取");
        assert_eq!(content, "alpha BETA gamma");
    }

    /// edit：0 匹配 ⇒ EditNotFound；多处 ⇒ EditNotUnique；空 old_text ⇒ InvalidParams。
    #[test]
    fn edit_uniqueness_negative_paths() {
        let (_d, s) = fixture();
        write(
            &s,
            WriteParams {
                path: "a.txt".into(),
                content: "x x x".into(),
            },
        )
        .expect("写入");
        let err = edit(
            &s,
            EditParams {
                path: "a.txt".into(),
                old_text: "missing".into(),
                new_text: "y".into(),
            },
        )
        .expect_err("无匹配");
        assert_eq!(err.code, ToolErrorCode::EditNotFound);
        assert!(err.message.contains("fs_read"), "文案应指引先读：{err}");
        let err = edit(
            &s,
            EditParams {
                path: "a.txt".into(),
                old_text: "x".into(),
                new_text: "y".into(),
            },
        )
        .expect_err("多处匹配");
        assert_eq!(err.code, ToolErrorCode::EditNotUnique);
        assert!(err.message.contains("3 处"), "{err}");
        let err = edit(
            &s,
            EditParams {
                path: "a.txt".into(),
                old_text: String::new(),
                new_text: "y".into(),
            },
        )
        .expect_err("空 old_text");
        assert_eq!(err.code, ToolErrorCode::InvalidParams);
    }

    /// read：>256KB 截断 + 标记；UTF-8 多字节边界不切断。
    #[test]
    fn read_truncates_on_char_boundary() {
        let (_d, s) = fixture();
        let big = "汉".repeat(200_000); // 600KB，全多字节
        write(
            &s,
            WriteParams {
                path: "big.txt".into(),
                content: big.clone(),
            },
        )
        .expect("写入");
        let content = read(
            &s,
            ReadParams {
                path: "big.txt".into(),
                offset: None,
                limit: None,
            },
        )
        .expect("读取");
        assert!(content.contains("已截断"), "应含截断标记");
        assert!(content.contains("汉"), "不应出现替代垃圾");
    }

    /// read：非 UTF-8 ⇒ NotUtf8 结构化错误。
    #[test]
    fn read_non_utf8_rejected() {
        let (d, s) = fixture();
        std::fs::write(d.path().join("bin.bin"), [0xff, 0xfe, 0x00]).expect("二进制");
        let err = read(
            &s,
            ReadParams {
                path: "bin.bin".into(),
                offset: None,
                limit: None,
            },
        )
        .expect_err("非 UTF-8");
        assert_eq!(err.code, ToolErrorCode::NotUtf8);
    }

    /// read：不存在 ⇒ NotFound（文案含绝对与相对路径）。
    #[test]
    fn read_missing_is_not_found() {
        let (_d, s) = fixture();
        let err = read(
            &s,
            ReadParams {
                path: "nope.txt".into(),
                offset: None,
                limit: None,
            },
        )
        .expect_err("不存在");
        assert_eq!(err.code, ToolErrorCode::NotFound);
        assert!(err.message.contains("nope.txt"), "{err}");
    }

    /// parse_params：缺字段 ⇒ InvalidParams + 形状提示。
    #[test]
    fn parse_params_reports_shape() {
        let err = parse_params::<ReadParams>(
            "fs_read",
            r#"{"path": "…"}"#,
            &serde_json::json!({ "p": 1 }),
        )
        .expect_err("缺 path");
        assert_eq!(err.code, ToolErrorCode::InvalidParams);
        assert!(err.message.contains("fs_read"), "{err}");
        assert!(err.message.contains("期望形状"), "{err}");
    }

    /// Io 分支（EISDIR）：fs_write 目标是已存在目录 ⇒ Io 结构化错误。
    #[test]
    fn write_to_directory_is_io_error() {
        let (d, s) = fixture();
        std::fs::create_dir_all(d.path().join("adir")).expect("目录");
        let err = write(
            &s,
            WriteParams {
                path: "adir".into(),
                content: "x".into(),
            },
        )
        .expect_err("目录不可写");
        assert_eq!(err.code, ToolErrorCode::Io);
    }

    /// Io 分支（ENOTDIR）：以文件为路径组件穿透 ⇒ Io 结构化错误。
    #[test]
    fn read_through_file_component_is_io_error() {
        let (_d, s) = fixture();
        write(
            &s,
            WriteParams {
                path: "f.txt".into(),
                content: "x".into(),
            },
        )
        .expect("文件");
        let err = read(
            &s,
            ReadParams {
                path: "f.txt/inner".into(),
                offset: None,
                limit: None,
            },
        )
        .expect_err("ENOTDIR");
        assert_eq!(err.code, ToolErrorCode::Io);
    }

    /// edit：目标文件不存在 ⇒ NotFound（区别于 old_text 无匹配的 EditNotFound）。
    #[test]
    fn edit_missing_file_is_not_found() {
        let (_d, s) = fixture();
        let err = edit(
            &s,
            EditParams {
                path: "nope.txt".into(),
                old_text: "a".into(),
                new_text: "b".into(),
            },
        )
        .expect_err("文件不存在");
        assert_eq!(err.code, ToolErrorCode::NotFound);
    }

    /// edit：以文件为路径组件穿透 ⇒ Io（read_to_string 的非 NotFound 分支）。
    #[test]
    fn edit_through_file_component_is_io_error() {
        let (_d, s) = fixture();
        write(
            &s,
            WriteParams {
                path: "f.txt".into(),
                content: "x".into(),
            },
        )
        .expect("文件");
        let err = edit(
            &s,
            EditParams {
                path: "f.txt/inner".into(),
                old_text: "a".into(),
                new_text: "b".into(),
            },
        )
        .expect_err("ENOTDIR");
        assert_eq!(err.code, ToolErrorCode::Io);
    }

    /// list：目录不存在 ⇒ NotFound；路径是文件 ⇒ Io（read_dir ENOTDIR）。
    #[test]
    fn list_missing_and_file_paths() {
        let (_d, s) = fixture();
        let err = list(
            &s,
            ListParams {
                path: "nope-dir".into(),
            },
        )
        .expect_err("不存在");
        assert_eq!(err.code, ToolErrorCode::NotFound);
        write(
            &s,
            WriteParams {
                path: "f.txt".into(),
                content: "x".into(),
            },
        )
        .expect("文件");
        let err = list(
            &s,
            ListParams {
                path: "f.txt".into(),
            },
        )
        .expect_err("文件不可列");
        assert_eq!(err.code, ToolErrorCode::Io);
    }

    /// 定位读帮助：造 n 行文件（行 i 内容为 `L{i}`）。
    fn seed_lines(d: &std::path::Path, name: &str, n: usize) {
        let body: String = (0..n).map(|i| format!("L{i}\n")).collect();
        std::fs::write(d.join(name), body).expect("写行文件");
    }

    /// #117 TC-AC1-1：offset/limit 定位读（0 基）。
    #[test]
    fn t117_ac1_offset_limit_slice() {
        let (d, s) = fixture();
        seed_lines(d.path(), "big.txt", 5000);
        let out = read(
            &s,
            ReadParams {
                path: "big.txt".into(),
                offset: Some(1000),
                limit: Some(50),
            },
        )
        .expect("定位读");
        assert!(out.starts_with("L1000\n"), "应从 L1000 开始：{out:.40}");
        assert!(out.contains("L1049\n"), "应含 L1049：{out:.80}");
        assert!(!out.contains("L1050\n"), "不应越界：{out:.80}");
        let data: Vec<&str> = out.lines().take_while(|l| !l.starts_with('…')).collect();
        assert_eq!(data.len(), 50, "恰 50 行");
    }

    /// #117 TC-AC2-1：不传参数 ⇒ 与旧行为逐字节相同（全文）。
    #[test]
    fn t117_ac2_no_params_unchanged() {
        let (d, s) = fixture();
        std::fs::write(d.path().join("a.txt"), "hello\nworld\n").expect("写");
        let out = read(
            &s,
            ReadParams {
                path: "a.txt".into(),
                offset: None,
                limit: None,
            },
        )
        .expect("读");
        assert_eq!(out, "hello\nworld\n", "无参数必须原样返回（含尾随换行）");
    }

    /// #117 TC-AC3-1：offset 越界 ⇒ 诚实空面 + 总行数提示。
    #[test]
    fn t117_ac3_offset_out_of_range() {
        let (d, s) = fixture();
        seed_lines(d.path(), "s.txt", 100);
        let out = read(
            &s,
            ReadParams {
                path: "s.txt".into(),
                offset: Some(500),
                limit: Some(10),
            },
        )
        .expect("越界读非错误");
        assert!(out.contains("超出文件总行数 100"), "{out}");
        assert!(out.contains("0..=99"), "应给合法范围：{out}");
    }

    /// #117 TC-AC4-1：limit 超上限 ⇒ 钳制 + 提示。
    #[test]
    fn t117_ac4_limit_clamped_with_note() {
        let (d, s) = fixture();
        seed_lines(d.path(), "big.txt", 3000);
        let out = read(
            &s,
            ReadParams {
                path: "big.txt".into(),
                offset: Some(0),
                limit: Some(999_999),
            },
        )
        .expect("读");
        assert!(out.contains("limit 已钳制到上限 2000"), "{out:.80}");
        let data: Vec<&str> = out.lines().take_while(|l| !l.starts_with('…')).collect();
        assert_eq!(data.len(), 2000, "钳制后恰 2000 行");
    }

    /// #117 TC-AC5-1：定位区间仍受 256KB 字节上限保护。
    #[test]
    fn t117_ac5_byte_cap_still_applies() {
        let (d, s) = fixture();
        let huge = "x".repeat(300 * 1024);
        std::fs::write(d.path().join("one.txt"), format!("{huge}\n")).expect("写单行");
        let out = read(
            &s,
            ReadParams {
                path: "one.txt".into(),
                offset: Some(0),
                limit: Some(10),
            },
        )
        .expect("读");
        assert!(out.contains("已截断：所选区间超过"), "{out:.80}");
    }

    /// #117 TC-AC6-1：空文件定位读 ⇒ 诚实空面（非报错）。
    #[test]
    fn t117_ac6_empty_file_slice() {
        let (d, s) = fixture();
        std::fs::write(d.path().join("empty.txt"), "").expect("写空");
        let out = read(
            &s,
            ReadParams {
                path: "empty.txt".into(),
                offset: Some(0),
                limit: Some(5),
            },
        )
        .expect("空文件非错误");
        assert!(out.contains("空文件"), "{out}");
    }

    /// #117 TC-AC1-2：尾段读（offset 靠后）带「共 N 行」注记。
    #[test]
    fn t117_ac1_tail_has_note() {
        let (d, s) = fixture();
        seed_lines(d.path(), "s.txt", 10);
        let out = read(
            &s,
            ReadParams {
                path: "s.txt".into(),
                offset: Some(8),
                limit: Some(50),
            },
        )
        .expect("读");
        assert!(out.starts_with("L8\nL9"), "{out}");
        assert!(out.contains("共 10 行；本次返回第 8–9 行"), "{out}");
    }
}
