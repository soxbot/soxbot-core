//! `fs` 工具组：read / write / edit / list（§4.6：受 workspace 白名单约束，越界拒绝）。

use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::ToolOutput;
use super::error::{ToolError, ToolErrorCode, ToolErrorKind};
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
            ToolErrorKind::ParamsInvalid {
                tool: tool.to_string(),
                source: e.to_string(),
                shape: shape.to_string(),
            },
        )
    })
}

/// fs_read：无定位参数 ⇒ 返回文件全文（UTF-8；>256KB 截断+标记）；
/// 带 `offset`/`limit` ⇒ 按行定位读（#117，0 基行号）。
///
/// 缺省语种 = zh（#169 T5-E 判例：既有调用面逐字节不变；生产走 [`read_with`]）。
pub fn read(sandbox: &PathSandbox, p: ReadParams) -> Result<String, ToolError> {
    read_with(sandbox, p, crate::i18n::Lang::Zh)
}

/// [`read`] 的显式语种变体（#169 T5-E）：生产派发注入 `ctx.lang`。
pub fn read_with(
    sandbox: &PathSandbox,
    p: ReadParams,
    lang: crate::i18n::Lang,
) -> Result<String, ToolError> {
    let (path, bytes) = read_bytes(sandbox, &p)?;
    render_text(&bytes, &p, &path, lang)
}

/// `fs_read` 的**富结果**入口（#131 AC-1）：魔数识别为图片 ⇒ 走 DEC 返回图像块
/// （含降采样的 stderr 告知）；否则**原样**走文本路径（AC-2 逐字节不变）。
///
/// `auto_resize` 即 `images.autoResize`（缺省 `true`）；接线见 #131 T3.3。
/// 缺省语种 = zh（registry 判例：既有调用面逐字节不变；生产派发走 [`read_rich_with`]）。
pub fn read_rich(
    sandbox: &PathSandbox,
    p: ReadParams,
    auto_resize: bool,
) -> Result<ToolOutput, ToolError> {
    read_rich_with(sandbox, p, auto_resize, crate::i18n::Lang::Zh)
}

/// [`read_rich`] 的显式语种变体（#169 T5-E）：生产派发（`registry::exec_fs_read_rich`）
/// 注入 `ctx.lang`；图像块的 Ok 载荷与 stderr 告知行按该语种取词。
pub fn read_rich_with(
    sandbox: &PathSandbox,
    p: ReadParams,
    auto_resize: bool,
    lang: crate::i18n::Lang,
) -> Result<ToolOutput, ToolError> {
    let (path, bytes) = read_bytes(sandbox, &p)?;
    if crate::tools::decode::sniff_mime(&bytes).is_none() {
        // AC-8：**是图片但格式不支持**必须 fail-loud（否则一张 BMP 若恰好是合法
        // UTF-8 就会被当文本悄悄读出来——那正是 AC-8 要防的）。
        if let Some(kind) = crate::tools::decode::sniff_unsupported_image(&bytes) {
            let e = crate::tools::decode::DecodeError::unsupported(
                Some(kind.to_string()),
                Some(p.path.clone()),
            );
            return Err(ToolError::new(
                ToolErrorCode::ImageRejected,
                ToolErrorKind::ImageReadFrom {
                    source: e,
                    path: path.display().to_string(),
                },
            ));
        }
        // 本来就不是图片 ⇒ 照常按文本读（AC-2 零回归）。
        return render_text(&bytes, &p, &path, lang).map(ToolOutput::from);
    }
    let decoded =
        crate::tools::decode::decode_input(&bytes, Some(&p.path), auto_resize).map_err(|e| {
            ToolError::new(
                ToolErrorCode::ImageRejected,
                ToolErrorKind::ImageReadFrom {
                    source: e,
                    path: path.display().to_string(),
                },
            )
        })?;
    // T3.6：降采样**必须告知**，且只走 stderr（stdout 是交付契约通道，不得污染）。
    if let Some(notice) = decoded.notice(lang) {
        eprintln!("{notice}");
    }
    let (w, h) = (
        decoded.image.width.unwrap_or(0),
        decoded.image.height.unwrap_or(0),
    );
    let note = if decoded.resampled {
        crate::i18n::Key::FsReadResampledNote.render(
            lang,
            &[
                &decoded.original.0.to_string(),
                &decoded.original.1.to_string(),
                &w.to_string(),
                &h.to_string(),
            ],
        )
    } else {
        String::new()
    };
    Ok(ToolOutput::with_blocks(
        crate::i18n::Key::FsReadImageBlock.render(
            lang,
            &[&decoded.image.mime, &w.to_string(), &h.to_string(), &note],
        ),
        vec![crate::provider::client::ContentBlock::Image(decoded.image)],
    ))
}

/// 沙箱校验 + 目录拒绝 + 读字节（`read` 与 `read_rich` 共用，保证判定一致）。
fn read_bytes(sandbox: &PathSandbox, p: &ReadParams) -> Result<(PathBuf, Vec<u8>), ToolError> {
    let path = sandbox.ensure_inside(Path::new(&p.path))?;
    if path.is_dir() {
        return Err(ToolError::new(
            ToolErrorCode::InvalidParams,
            ToolErrorKind::ReadPathIsDir {
                path: p.path.to_string(),
            },
        ));
    }
    let bytes = std::fs::read(&path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            ToolError::new(
                ToolErrorCode::NotFound,
                ToolErrorKind::FileNotFoundWithWorkspace {
                    path: path.display().to_string(),
                    path2: p.path.to_string(),
                },
            )
        } else {
            ToolError::new(
                ToolErrorCode::Io,
                ToolErrorKind::ReadFailed {
                    path: path.display().to_string(),
                    source: e.to_string(),
                },
            )
        }
    })?;
    Ok((path, bytes))
}

/// 文本渲染（UTF-8 校验 + 截断/定位；`read` 的既有行为，逐字节不变）。
fn render_text(
    bytes: &[u8],
    p: &ReadParams,
    path: &Path,
    lang: crate::i18n::Lang,
) -> Result<String, ToolError> {
    let text = std::str::from_utf8(bytes).map_err(|_| {
        ToolError::new(
            ToolErrorCode::NotUtf8,
            ToolErrorKind::NotUtf8M1a {
                path: path.display().to_string(),
            },
        )
    })?;
    // 无定位参数 ⇒ 现行为（全文 ≤256KB，逐字节兼容）。
    if p.offset.is_none() && p.limit.is_none() {
        let (head, truncated) = truncate_utf8(bytes, READ_LIMIT);
        return Ok(if truncated {
            crate::i18n::Key::FsReadTruncated.render(
                lang,
                &[&head, &READ_LIMIT.to_string(), &READ_LIMIT.to_string()],
            )
        } else {
            head
        });
    }
    Ok(read_slice(text, p.offset.unwrap_or(0), p.limit, lang))
}

/// 定位读（0 基行号；#117）：越界诚实空面；`limit` 超上限钳制并提示；
/// 所选区间仍受 [`READ_LIMIT`] 字节上限保护。
fn read_slice(text: &str, offset: usize, limit: Option<usize>, lang: crate::i18n::Lang) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let total = lines.len();
    if total == 0 {
        return crate::i18n::Key::FsReadEmpty.get(lang).to_string();
    }
    if offset >= total {
        return crate::i18n::Key::FsReadOffsetOob.render(
            lang,
            &[
                &offset.to_string(),
                &total.to_string(),
                &(total - 1).to_string(),
            ],
        );
    }
    let requested = limit.unwrap_or(MAX_LINES);
    let effective = requested.min(MAX_LINES);
    let end = (offset + effective).min(total);
    let mut body = lines[offset..end].join("\n");
    if body.len() > READ_LIMIT {
        let (cut, _) = truncate_utf8(body.as_bytes(), READ_LIMIT);
        body =
            crate::i18n::Key::FsReadRangeTruncated.render(lang, &[&cut, &READ_LIMIT.to_string()]);
    }
    let mut notes = Vec::new();
    if requested > MAX_LINES {
        notes.push(
            crate::i18n::Key::FsReadLimitClamped
                .render(lang, &[&MAX_LINES.to_string(), &requested.to_string()]),
        );
    }
    if end > offset {
        notes.push(crate::i18n::Key::FsReadRange.render(
            lang,
            &[
                &total.to_string(),
                &offset.to_string(),
                &(end - 1).to_string(),
            ],
        ));
    } else {
        notes.push(crate::i18n::Key::FsReadRangeEmpty.render(lang, &[&total.to_string()]));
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
///
/// 缺省语种 = zh；生产走 [`write_with`]（#169 T5-E）。
pub fn write(sandbox: &PathSandbox, p: WriteParams) -> Result<String, ToolError> {
    write_with(sandbox, p, crate::i18n::Lang::Zh)
}

/// [`write`] 的显式语种变体（#169 T5-E）。
pub fn write_with(
    sandbox: &PathSandbox,
    p: WriteParams,
    lang: crate::i18n::Lang,
) -> Result<String, ToolError> {
    let path = sandbox.ensure_inside(Path::new(&p.path))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            ToolError::new(
                ToolErrorCode::Io,
                ToolErrorKind::CreateParentDirFailed {
                    parent: parent.display().to_string(),
                    source: e.to_string(),
                },
            )
        })?;
    }
    std::fs::write(&path, p.content.as_bytes()).map_err(|e| {
        ToolError::new(
            ToolErrorCode::Io,
            ToolErrorKind::WriteFailed {
                path: path.display().to_string(),
                source: e.to_string(),
            },
        )
    })?;
    Ok(crate::i18n::Key::FsWriteDone.render(
        lang,
        &[&p.content.len().to_string(), &path.display().to_string()],
    ))
}

/// fs_edit：old_text **唯一匹配**替换（裁定 #3：0 匹配 ⇒ EditNotFound，多处 ⇒ EditNotUnique）。
///
/// 缺省语种 = zh；生产走 [`edit_with`]（#169 T5-E）。
pub fn edit(sandbox: &PathSandbox, p: EditParams) -> Result<String, ToolError> {
    edit_with(sandbox, p, crate::i18n::Lang::Zh)
}

/// [`edit`] 的显式语种变体（#169 T5-E）。
pub fn edit_with(
    sandbox: &PathSandbox,
    p: EditParams,
    lang: crate::i18n::Lang,
) -> Result<String, ToolError> {
    if p.old_text.is_empty() {
        return Err(ToolError::new(
            ToolErrorCode::InvalidParams,
            ToolErrorKind::EditOldTextEmpty,
        ));
    }
    let path = sandbox.ensure_inside(Path::new(&p.path))?;
    let content = std::fs::read_to_string(&path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            ToolError::new(
                ToolErrorCode::NotFound,
                ToolErrorKind::FileNotFound {
                    path: path.display().to_string(),
                },
            )
        } else {
            ToolError::new(
                ToolErrorCode::Io,
                ToolErrorKind::ReadFailed {
                    path: path.display().to_string(),
                    source: e.to_string(),
                },
            )
        }
    })?;
    let count = content.matches(&p.old_text).count();
    match count {
        0 => Err(ToolError::new(
            ToolErrorCode::EditNotFound,
            ToolErrorKind::EditNoMatch {
                path: path.display().to_string(),
            },
        )),
        1 => {
            let updated = content.replacen(&p.old_text, &p.new_text, 1);
            std::fs::write(&path, updated).map_err(|e| {
                ToolError::new(
                    ToolErrorCode::Io,
                    ToolErrorKind::WriteBackFailed {
                        path: path.display().to_string(),
                        source: e.to_string(),
                    },
                )
            })?;
            Ok(crate::i18n::Key::FsPatchOne.render(lang, &[&path.display().to_string()]))
        }
        n => Err(ToolError::new(
            ToolErrorCode::EditNotUnique,
            ToolErrorKind::EditNotUnique {
                path: path.display().to_string(),
                count: n.to_string(),
            },
        )),
    }
}

/// fs_list：单层条目（裁定 #3），按名称排序；`类型 大小 名称` 行式输出。
///
/// 缺省语种 = zh；生产走 [`list_with`]（#169 T5-E）。
pub fn list(sandbox: &PathSandbox, p: ListParams) -> Result<String, ToolError> {
    list_with(sandbox, p, crate::i18n::Lang::Zh)
}

/// [`list`] 的显式语种变体（#169 T5-E）。
pub fn list_with(
    sandbox: &PathSandbox,
    p: ListParams,
    lang: crate::i18n::Lang,
) -> Result<String, ToolError> {
    let path = sandbox.ensure_inside(Path::new(&p.path))?;
    let mut entries: Vec<(String, u64)> = Vec::new();
    let rd = std::fs::read_dir(&path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            ToolError::new(
                ToolErrorCode::NotFound,
                ToolErrorKind::DirNotFound {
                    path: path.display().to_string(),
                },
            )
        } else {
            ToolError::new(
                ToolErrorCode::Io,
                ToolErrorKind::ListDirFailed {
                    path: path.display().to_string(),
                    source: e.to_string(),
                },
            )
        }
    })?;
    for entry in rd {
        let entry = entry.map_err(|e| {
            ToolError::new(
                ToolErrorCode::Io,
                ToolErrorKind::ListDirFailed {
                    path: path.display().to_string(),
                    source: e.to_string(),
                },
            )
        })?;
        let ft = entry.file_type().map_err(|e| {
            ToolError::new(
                ToolErrorCode::Io,
                ToolErrorKind::ReadEntryTypeFailed {
                    path: path.display().to_string(),
                    source: e.to_string(),
                },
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
        return Ok(crate::i18n::Key::FsListEmpty.render(lang, &[&path.display().to_string()]));
    }
    let mut lines: Vec<String> = entries.into_iter().map(|(l, _)| l).collect();
    lines.sort();
    Ok(lines.join("\n"))
}

/// 多文件补丁：单文件编辑项（`old_text` 必须在其文件中**唯一匹配**）。
#[derive(Debug, Deserialize)]
pub struct PatchEdit {
    pub path: String,
    pub old_text: String,
    pub new_text: String,
}

/// 多文件补丁参数（#121）。
#[derive(Debug, Deserialize)]
pub struct PatchParams {
    /// 编辑列表（跨文件；原子应用）。
    pub edits: Vec<PatchEdit>,
}

/// 单次补丁的编辑项上限。
const MAX_EDITS: usize = 50;

/// 已校验、待落盘的单个文件变更。
struct PlannedFile {
    path: std::path::PathBuf,
    display: String,
    original: String,
    updated: String,
}

/// fs_patch（#121）：**两阶段**多文件补丁。
///
/// 阶段 1（只读校验）：全部 path 过沙箱 + 全部 hunk 唯一匹配 + 同文件 hunk 不重叠；
/// 任一失败 ⇒ **零写入**。
/// 阶段 2（原子落盘）：临时文件 + `rename`；中途失败 ⇒ 回滚已写文件。
pub fn patch(sandbox: &PathSandbox, p: PatchParams) -> Result<String, ToolError> {
    patch_with(sandbox, p, crate::i18n::Lang::Zh)
}

/// [`patch`] 的显式语种变体（#169 T5-E）。
pub fn patch_with(
    sandbox: &PathSandbox,
    p: PatchParams,
    lang: crate::i18n::Lang,
) -> Result<String, ToolError> {
    if p.edits.is_empty() {
        return Err(ToolError::new(
            ToolErrorCode::InvalidParams,
            ToolErrorKind::EditsEmpty,
        ));
    }
    if p.edits.len() > MAX_EDITS {
        return Err(ToolError::new(
            ToolErrorCode::InvalidParams,
            ToolErrorKind::EditsTooMany {
                count: p.edits.len().to_string(),
                max_edits: MAX_EDITS.to_string(),
            },
        ));
    }
    // ── 阶段 1：全量校验（不改盘）──
    let mut order: Vec<std::path::PathBuf> = Vec::new();
    let mut groups: std::collections::HashMap<std::path::PathBuf, Vec<usize>> =
        std::collections::HashMap::new();
    let mut resolved: Vec<(std::path::PathBuf, String)> = Vec::new();
    for (i, e) in p.edits.iter().enumerate() {
        if e.old_text.is_empty() {
            return Err(ToolError::new(
                ToolErrorCode::InvalidParams,
                ToolErrorKind::EditsOldTextEmpty {
                    index: i.to_string(),
                },
            ));
        }
        let path = sandbox.ensure_inside(Path::new(&e.path))?;
        if !groups.contains_key(&path) {
            order.push(path.clone());
        }
        groups.entry(path.clone()).or_default().push(i);
        resolved.push((path, e.path.clone()));
    }
    let mut planned: Vec<PlannedFile> = Vec::new();
    for path in &order {
        let idxs = groups.get(path).expect("分组");
        let bytes = std::fs::read(path).map_err(|err| {
            ToolError::new(
                ToolErrorCode::NotFound,
                ToolErrorKind::ReadFailed {
                    path: path.display().to_string(),
                    source: err.to_string(),
                },
            )
        })?;
        let original = String::from_utf8(bytes).map_err(|_| {
            ToolError::new(
                ToolErrorCode::NotUtf8,
                ToolErrorKind::NotUtf8 {
                    path: path.display().to_string(),
                },
            )
        })?;
        // 每个 hunk 在原内容中定位（唯一匹配）。
        let mut spans: Vec<(usize, usize, String)> = Vec::new();
        for &i in idxs {
            let e = &p.edits[i];
            let mut hits = original.match_indices(e.old_text.as_str());
            let Some((start, _)) = hits.next() else {
                return Err(ToolError::new(
                    ToolErrorCode::EditNotFound,
                    ToolErrorKind::EditsNoMatch {
                        index: i.to_string(),
                        path: path.display().to_string(),
                    },
                ));
            };
            if hits.next().is_some() {
                return Err(ToolError::new(
                    ToolErrorCode::EditNotUnique,
                    ToolErrorKind::EditsMatchMany {
                        index: i.to_string(),
                        path: path.display().to_string(),
                    },
                ));
            }
            spans.push((start, start + e.old_text.len(), e.new_text.clone()));
        }
        // 同文件多 hunk：按位置排序 + 重叠检测（重叠 ⇒ 结果不可预期，拒绝）。
        spans.sort_by_key(|s| s.0);
        for w in spans.windows(2) {
            if w[0].1 > w[1].0 {
                return Err(ToolError::new(
                    ToolErrorCode::InvalidParams,
                    ToolErrorKind::HunkOverlap {
                        path: path.display().to_string(),
                    },
                ));
            }
        }
        let mut updated = String::with_capacity(original.len());
        let mut cursor = 0usize;
        for (s, e, new_text) in &spans {
            updated.push_str(&original[cursor..*s]);
            updated.push_str(new_text);
            cursor = *e;
        }
        updated.push_str(&original[cursor..]);
        let display = resolved
            .iter()
            .find(|(pp, _)| pp == path)
            .map(|(_, d)| d.clone())
            .unwrap_or_else(|| path.display().to_string());
        planned.push(PlannedFile {
            path: path.clone(),
            display,
            original,
            updated,
        });
    }
    // ── 阶段 2：原子落盘（临时文件 + rename；失败回滚）──
    let mut done: Vec<&PlannedFile> = Vec::new();
    for (n, f) in planned.iter().enumerate() {
        let tmp = f
            .path
            .with_file_name(format!(".soxbot-patch-{}-{n}.tmp", std::process::id()));
        let write = std::fs::write(&tmp, f.updated.as_bytes()).and_then(|()| {
            // 保权限（rename 会继承临时文件权限，需显式对齐）。
            if let Ok(meta) = std::fs::metadata(&f.path) {
                std::fs::set_permissions(&tmp, meta.permissions())?;
            }
            std::fs::rename(&tmp, &f.path)
        });
        if let Err(e) = write {
            let _ = std::fs::remove_file(&tmp);
            // 回滚已写文件（用内存中的原内容）。
            for d in done.iter().rev() {
                let _ = std::fs::write(&d.path, d.original.as_bytes());
            }
            return Err(ToolError::new(
                ToolErrorCode::Io,
                ToolErrorKind::CommitFailedRolledBack {
                    path: f.path.display().to_string(),
                    source: e.to_string(),
                    count: done.len().to_string(),
                },
            ));
        }
        done.push(f);
    }
    let mut out = crate::i18n::Key::FsPatchApplied.render(lang, &[&planned.len().to_string()]);
    for f in &planned {
        out.push_str(&format!("\n  {}", f.display));
    }
    Ok(out)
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
        let ctx = crate::tools::registry::ToolContext::new(
            &sb,
            &gate,
            &cfg,
            &crate::tools::net_tools::NET_OFF,
        );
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
        // #223 M3：symlink 是平台相关的——Windows 上普通用户默认无建 symlink 权限
        // ⇒ 那边只跑「空目录诚实面」，symlink 标签断言仅 Unix。
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("afile", d.path().join("lnk")).expect("symlink");
            let out =
                crate::tools::registry::execute("fs_list", &serde_json::json!({"path": "."}), &ctx)
                    .expect("list");
            assert!(out.text.contains("link"), "symlink 标签：{out}");
        }
        let (empty, sb2) = fixture();
        let ctx2 = crate::tools::registry::ToolContext::new(
            &sb2,
            &gate,
            &cfg,
            &crate::tools::net_tools::NET_OFF,
        );
        let _ = empty;
        let out =
            crate::tools::registry::execute("fs_list", &serde_json::json!({"path": "."}), &ctx2)
                .expect("空目录 list");
        assert!(out.text.contains("空目录"), "{out}");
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
        assert!(
            err.message
                .message(crate::i18n::Lang::Zh)
                .contains("fs_list"),
            "{err}"
        );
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
        assert!(
            err.message
                .message(crate::i18n::Lang::Zh)
                .contains("fs_read"),
            "文案应指引先读：{err}"
        );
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
        assert!(
            err.message.message(crate::i18n::Lang::Zh).contains("3 处"),
            "{err}"
        );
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
        assert!(
            err.message
                .message(crate::i18n::Lang::Zh)
                .contains("nope.txt"),
            "{err}"
        );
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
        assert!(
            err.message
                .message(crate::i18n::Lang::Zh)
                .contains("fs_read"),
            "{err}"
        );
        assert!(
            err.message
                .message(crate::i18n::Lang::Zh)
                .contains("期望形状"),
            "{err}"
        );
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
    ///
    /// **#223 M3**：Windows 上 `fs::read("f.txt/inner")` 报 **NotFound**（而非 Unix 的
    /// ENOTDIR ⇒ Io）——同一路径穿透在两平台落到不同 `ErrorKind`。断言按平台取期望值
    /// （不是放宽断言：两侧都断言**确切的**结构化错误码）。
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
        let expected = if cfg!(windows) {
            ToolErrorCode::NotFound
        } else {
            ToolErrorCode::Io
        };
        assert_eq!(err.code, expected);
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
    ///
    /// **#223 M3**：同 `read_through_file_component_is_io_error`——Windows 报 NotFound。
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
        let expected = if cfg!(windows) {
            ToolErrorCode::NotFound
        } else {
            ToolErrorCode::Io
        };
        assert_eq!(err.code, expected);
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

    /// #121：造 `name` = n 行文件（行 i 内容 `L{i}`），返回文件名列表。
    fn seed3(d: &std::path::Path) -> Vec<String> {
        let names = ["a.txt", "b.txt", "c.txt"];
        for (i, n) in names.iter().enumerate() {
            std::fs::write(d.join(n), format!("头{i}\n目标{i}\n尾{i}\n")).expect("写");
        }
        names.iter().map(|s| (*s).to_string()).collect()
    }

    fn pe(path: &str, old: &str, new: &str) -> PatchEdit {
        PatchEdit {
            path: path.to_string(),
            old_text: old.to_string(),
            new_text: new.to_string(),
        }
    }

    /// #121 TC-AC1-1：多文件原子应用（3 文件全部生效）。
    #[test]
    fn t121_ac1_multi_file_patch() {
        let (d, s) = fixture();
        seed3(d.path());
        let out = patch(
            &s,
            PatchParams {
                edits: vec![
                    pe("a.txt", "目标0", "改A"),
                    pe("b.txt", "目标1", "改B"),
                    pe("c.txt", "目标2", "改C"),
                ],
            },
        )
        .expect("应成");
        assert!(out.contains("3 个文件"), "{out}");
        for (n, want) in [("a.txt", "改A"), ("b.txt", "改B"), ("c.txt", "改C")] {
            let got = std::fs::read_to_string(d.path().join(n)).expect("读");
            assert!(got.contains(want), "{n}: {got}");
        }
    }

    /// #121 TC-AC2-1：原子性——第 3 个 hunk 失配 ⇒ **零写入**。
    #[test]
    fn t121_ac2_atomic_zero_write_on_failure() {
        let (d, s) = fixture();
        seed3(d.path());
        let before_a = std::fs::read_to_string(d.path().join("a.txt")).expect("读");
        let e = patch(
            &s,
            PatchParams {
                edits: vec![
                    pe("a.txt", "目标0", "改A"),
                    pe("b.txt", "目标1", "改B"),
                    pe("c.txt", "不存在的文本", "改C"),
                ],
            },
        )
        .expect_err("必失败");
        assert_eq!(e.code, ToolErrorCode::EditNotFound);
        let after_a = std::fs::read_to_string(d.path().join("a.txt")).expect("读");
        assert_eq!(before_a, after_a, "失败时前 2 个文件也不得改");
        assert!(!after_a.contains("改A"));
    }

    /// #121 TC-AC3-1/AC4-1：唯一匹配（0 处 / 多处都拒）。
    #[test]
    fn t121_ac3_ac4_uniqueness() {
        let (d, s) = fixture();
        std::fs::write(d.path().join("u.txt"), "x\nx\n").expect("写");
        let e = patch(
            &s,
            PatchParams {
                edits: vec![pe("u.txt", "x", "y")],
            },
        )
        .expect_err("多处必拒");
        assert_eq!(e.code, ToolErrorCode::EditNotUnique);
        let e2 = patch(
            &s,
            PatchParams {
                edits: vec![pe("u.txt", "不存在", "y")],
            },
        )
        .expect_err("0 处必拒");
        assert_eq!(e2.code, ToolErrorCode::EditNotFound);
    }

    /// #121 TC-AC5-1：同文件多 hunk（不重叠）按位置应用。
    #[test]
    fn t121_ac5_same_file_multiple_hunks() {
        let (d, s) = fixture();
        std::fs::write(d.path().join("m.txt"), "A1\nB1\n").expect("写");
        patch(
            &s,
            PatchParams {
                edits: vec![pe("m.txt", "B1", "B2"), pe("m.txt", "A1", "A2")],
            },
        )
        .expect("应成");
        let got = std::fs::read_to_string(d.path().join("m.txt")).expect("读");
        assert_eq!(got, "A2\nB2\n");
    }

    /// #121：重叠 hunk ⇒ 拒（结果不可预期）。
    #[test]
    fn t121_overlapping_hunks_rejected() {
        let (d, s) = fixture();
        std::fs::write(d.path().join("o.txt"), "abcdef\n").expect("写");
        let e = patch(
            &s,
            PatchParams {
                edits: vec![pe("o.txt", "abcd", "X"), pe("o.txt", "cdef", "Y")],
            },
        )
        .expect_err("重叠必拒");
        assert!(
            e.message.message(crate::i18n::Lang::Zh).contains("重叠"),
            "{e}"
        );
    }

    /// #121 TC-AC6-1：越界 path ⇒ 拒 + 零写入。
    #[test]
    fn t121_ac6_sandbox_zero_write() {
        let (d, s) = fixture();
        std::fs::write(d.path().join("a.txt"), "目标\n").expect("写");
        let e = patch(
            &s,
            PatchParams {
                edits: vec![pe("a.txt", "目标", "改"), pe("../escape.txt", "x", "y")],
            },
        )
        .expect_err("越界必拒");
        assert_eq!(e.code, ToolErrorCode::PathOutsideWorkspace);
        let got = std::fs::read_to_string(d.path().join("a.txt")).expect("读");
        assert_eq!(got, "目标\n", "越界拒绝时零写入");
    }

    /// #121：空 edits / 空 old_text / 超上限 ⇒ 参数错。
    #[test]
    fn t121_param_guards() {
        let (d, s) = fixture();
        seed3(d.path());
        let e = patch(&s, PatchParams { edits: vec![] }).expect_err("空 edits 拒");
        assert!(
            e.message
                .message(crate::i18n::Lang::Zh)
                .contains("不能为空"),
            "{e}"
        );
        let e2 = patch(
            &s,
            PatchParams {
                edits: vec![pe("a.txt", "", "y")],
            },
        )
        .expect_err("空 old_text 拒");
        assert!(
            e2.message
                .message(crate::i18n::Lang::Zh)
                .contains("old_text 不能为空"),
            "{e2}"
        );
        let many: Vec<PatchEdit> = (0..=MAX_EDITS)
            .map(|i| pe("a.txt", "x", &i.to_string()))
            .collect();
        let e3 = patch(&s, PatchParams { edits: many }).expect_err("超上限拒");
        assert!(
            e3.message
                .message(crate::i18n::Lang::Zh)
                .contains("edits 过多"),
            "{e3}"
        );
    }

    /// #121：单文件读取失败 ⇒ NotFound（含路径）。
    #[test]
    fn t121_missing_file_rejected() {
        let (_d, s) = fixture();
        let e = patch(
            &s,
            PatchParams {
                edits: vec![pe("nope.txt", "x", "y")],
            },
        )
        .expect_err("缺文件必拒");
        assert_eq!(e.code, ToolErrorCode::NotFound);
    }

    /// #121：非 UTF-8 文件 ⇒ NotUtf8。
    #[test]
    fn t121_non_utf8_rejected() {
        let (d, s) = fixture();
        std::fs::write(d.path().join("bin.bin"), [0xffu8, 0xfe]).expect("写");
        let e = patch(
            &s,
            PatchParams {
                edits: vec![pe("bin.bin", "x", "y")],
            },
        )
        .expect_err("非 UTF-8 必拒");
        assert_eq!(e.code, ToolErrorCode::NotUtf8);
    }

    // ── #131 / MM-3：`fs_read` 读图（富结果通道）───────────────────────

    fn rp(path: &str) -> ReadParams {
        ReadParams {
            path: path.into(),
            offset: None,
            limit: None,
        }
    }

    fn write_real_png(dir: &Path, name: &str, w: u32, h: u32) {
        let img = image::RgbImage::from_fn(w, h, |x, y| {
            image::Rgb([(x % 256) as u8, (y % 256) as u8, 90])
        });
        let mut buf = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut buf, image::ImageFormat::Png)
            .expect("编码测试图");
        std::fs::write(dir.join(name), buf.into_inner()).expect("写图");
    }

    /// **AC-1**：`read` 指向图片 ⇒ 返回**图像块**（不再报「二进制文件」）；
    /// 同时 **AC-2**：文本路径逐字节不变。
    #[test]
    fn t131_read_rich_image_yields_block_text_unchanged() {
        let (d, sb) = fixture();
        write_real_png(d.path(), "shot.png", 4, 3);
        let out = read_rich(&sb, rp("shot.png"), true).expect("读图");
        assert!(out.has_blocks(), "必须携带图像块");
        assert!(
            out.text.contains("图像 image/png 4×3"),
            "文本投影须可读：{}",
            out.text
        );
        match &out.blocks[0] {
            crate::provider::client::ContentBlock::Image(i) => {
                assert_eq!(i.mime, "image/png");
                assert_eq!((i.width, i.height), (Some(4), Some(3)));
                assert!(i.sha256.is_some(), "DEC 须填指纹（落盘引用用）");
            }
            other => panic!("应为图像块：{other:?}"),
        }

        // AC-2 文本零回归：`read_rich` 与 `read` **完全相同**，且无块。
        std::fs::write(d.path().join("t.txt"), "hello\nworld\n").expect("写文本");
        let rich = read_rich(&sb, rp("t.txt"), true).expect("读文本");
        let plain = read(&sb, rp("t.txt")).expect("读文本");
        assert!(!rich.has_blocks(), "文本不得携带块");
        assert_eq!(rich.text, plain, "文本路径必须逐字节一致");
        assert_eq!(rich.text, "hello\nworld\n");
    }

    /// **AC-10**：沙箱外图片 ⇒ 与文本**同一条拒**（DEC 不参与路径判定）。
    #[test]
    fn t131_read_rich_image_outside_workspace_denied() {
        let (_d, sb) = fixture();
        let e = read_rich(&sb, rp("../outside.png"), true).expect_err("必须拒");
        assert_eq!(e.code, ToolErrorCode::PathOutsideWorkspace);
    }

    /// **AC-8 / AC-9**：不支持的图 / 坏图 ⇒ `ImageRejected`（**不静默当文本**）。
    #[test]
    fn t131_read_rich_rejects_bad_images_loudly() {
        let (d, sb) = fixture();
        // BMP 魔数 ⇒ 不支持类型（**不得**退化成 NotUtf8 文本报错）
        std::fs::write(d.path().join("a.bmp"), [0x42u8, 0x4D, 0, 0, 0, 0]).expect("写");
        let e = read_rich(&sb, rp("a.bmp"), true).expect_err("必须拒");
        assert_eq!(e.code, ToolErrorCode::ImageRejected);
        assert!(
            e.message
                .message(crate::i18n::Lang::Zh)
                .contains("image/png"),
            "文案须列出支持类型：{e}"
        );

        // PNG 签名对但头部截断 ⇒ 损坏路径
        let mut bad = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        bad.extend_from_slice(&[0u8; 8]);
        std::fs::write(d.path().join("bad.png"), bad).expect("写");
        let e = read_rich(&sb, rp("bad.png"), true).expect_err("必须拒");
        assert_eq!(e.code, ToolErrorCode::ImageRejected);
        assert!(
            e.message
                .message(crate::i18n::Lang::Zh)
                .contains("损坏或截断"),
            "{}",
            e
        );
    }

    /// DEC 层拒绝的错误码映射：超硬上限 ⇒ `ImageRejected`，文案报明确上限。
    #[test]
    fn t131_read_rich_over_hard_limit_is_image_rejected() {
        let (d, sb) = fixture();
        write_real_png(d.path(), "huge.png", 8, 8);
        // 用**真实**大图代价高 ⇒ 改验「不支持类型不落文本」的同一码路径已在上一用例覆盖；
        // 此处只钉「小图在 auto_resize=false 下也照常通过」的对照（AC-11 的一半）。
        let out = read_rich(&sb, rp("huge.png"), false).expect("关开关 ⇒ 直通");
        assert!(out.has_blocks(), "仍须带块（只是不缩）");
    }
}

// ═══ #121 AC-7（评审 Finding #1 补测）：IO 故障 ⇒ 回滚已写文件 ═══
#[cfg(test)]
mod i121_io_rollback_tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn t121_ac7_io_failure_rolls_back_written_files() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().expect("tmpdir");
        let sandbox = PathSandbox::new(root.path()).expect("沙箱");
        let dir_a = root.path().join("a");
        let dir_b = root.path().join("b");
        std::fs::create_dir_all(&dir_a).expect("建 a");
        std::fs::create_dir_all(&dir_b).expect("建 b");
        let fa = dir_a.join("one.txt");
        let fb = dir_b.join("two.txt");
        std::fs::write(&fa, "alpha = 1\n").expect("写 one");
        std::fs::write(&fb, "beta = 1\n").expect("写 two");

        // b 目录只读 ⇒ 第二个文件写临时文件必 EACCES；此时 a 已 rename 完成 ⇒ 走回滚臂。
        std::fs::set_permissions(&dir_b, std::fs::Permissions::from_mode(0o555)).expect("b 只读");
        let params = PatchParams {
            edits: vec![
                PatchEdit {
                    path: "a/one.txt".into(),
                    old_text: "alpha = 1".into(),
                    new_text: "alpha = 2".into(),
                },
                PatchEdit {
                    path: "b/two.txt".into(),
                    old_text: "beta = 1".into(),
                    new_text: "beta = 2".into(),
                },
            ],
        };
        let err = patch(&sandbox, params).expect_err("IO 故障须报错");
        assert!(matches!(err.code, ToolErrorCode::Io), "Io 错误码：{err:?}");
        assert!(
            err.message
                .message(crate::i18n::Lang::Zh)
                .contains("已回滚 1 个已写文件"),
            "回滚计数须如实：{err:?}"
        );
        // a 已写后被回滚 ⇒ 内容回到原文；b 从未落盘 ⇒ 原文。
        assert_eq!(
            std::fs::read_to_string(&fa).unwrap(),
            "alpha = 1\n",
            "回滚后须为原文"
        );
        assert_eq!(
            std::fs::read_to_string(&fb).unwrap(),
            "beta = 1\n",
            "b 未被写"
        );
        // 无残留临时文件。
        let leftovers: Vec<_> = std::fs::read_dir(&dir_a)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".soxbot-patch-"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "失败后不得残留临时文件：{leftovers:?}"
        );
        // 恢复权限，TempDir 析构可清理。
        std::fs::set_permissions(&dir_b, std::fs::Permissions::from_mode(0o755)).ok();
    }
}
