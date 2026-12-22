//! 用户向配置文档（S9 / D5 + D10=10A）：**随二进制编译**，首启/`--init` 落盘到 `<root>/docs/`。
//!
//! # 为什么随二进制编译而不是从远程拉
//!
//! D10=A：文档必须**离线可用**，且与二进制同版本——`include_str!` 把它编进来，
//! 用户拿到的那一刻就有，不依赖网络，也不会出现「装的二进制旧、拉的文档新」的错配。
//!
//! # 落盘与重写判据
//!
//! * 目录：`<root>/docs`（`SOXBOT_HOME` 覆盖根时同样跟随——路径由 `RuntimePaths` 给）。
//! * 版本标记：`<root>/docs/.version`（内容 = [`DOCS_VERSION`] 的十进制 + 换行）。
//! * **版本一致且 6 篇都在 ⇒ 一个字节都不写**（用户改过的文档不会被静默覆盖——这是
//!   「不得静默写盘」的正面要求；也避免每次启动都刷 mtime）。
//! * 版本不同、缺文件、或没有标记 ⇒ 全部重写 + 更新标记。
//!
//! 因此：**改了任何一篇文档的内容，必须递增 [`DOCS_VERSION`]**——否则老用户永远
//! 看不到新内容（这是本判据的已知边界，由测试 `docs_version_bump_rewrites` 钉住语义）。
//!
//! # 失败处理
//!
//! 文档是**辅助资产**：写盘失败不得阻断启动（`main` 打印一行告警即继续）。这与配置类
//! 文件的 fail-closed 语义刻意不同，理由：用户没它还照样能干活。

use std::path::{Path, PathBuf};

/// 文档内容版本。**改任何一篇内容都要递增**（见模块文档「落盘与重写判据」）。
///
/// v1 → v2（0.12.2）：`README.md` 增「升级」节（`update --self` 与 `sox.bot/install.sh`
/// 渠道）——旧用户磁盘上已有 v1 标记，不递增就永远看不到这一节。
pub const DOCS_VERSION: u32 = 2;

/// 版本标记文件名（点前缀 ⇒ 不会被当作文档条目）。
pub const VERSION_FILE_NAME: &str = ".version";

/// 6 篇用户文档：`(文件名, 正文)`。顺序即落盘顺序。
///
/// `include_str!` 相对**本文件**解析：`crates/cli/src/../../..` = 仓库根。
pub const DOCS: [(&str, &str); 6] = [
    ("README.md", include_str!("../../../docs/user/README.md")),
    ("config.md", include_str!("../../../docs/user/config.md")),
    ("models.md", include_str!("../../../docs/user/models.md")),
    ("skills.md", include_str!("../../../docs/user/skills.md")),
    ("mcp.md", include_str!("../../../docs/user/mcp.md")),
    (
        "troubleshooting.md",
        include_str!("../../../docs/user/troubleshooting.md"),
    ),
];

/// 文档目录：`<root>/docs`。
#[must_use]
pub fn docs_dir(root: &Path) -> PathBuf {
    root.join("docs")
}

/// 版本标记文件：`<root>/docs/.version`。
#[must_use]
pub fn version_file(root: &Path) -> PathBuf {
    docs_dir(root).join(VERSION_FILE_NAME)
}

/// 一次同步的结果（调用方据此决定是否提示——两者都不需要提示，留给测试与诊断）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocsSync {
    /// 版本一致且 6 篇齐全 ⇒ **未写任何字节**。
    UpToDate,
    /// 首次写入，或因版本变化/缺文件而重写。
    Written {
        /// 写入的版本号。
        version: u32,
        /// 写入的篇数。
        files: usize,
    },
}

/// 同步用户文档到 `<root>/docs/`。
///
/// # Errors
/// 建目录 / 写文件失败 ⇒ `Err(说明)`，其中说明含**路径 + 底层原因**（供告警行原样打印）。
/// 调用方**不得**因此阻断启动（见模块文档「失败处理」）。
pub fn sync_docs(root: &Path) -> Result<DocsSync, String> {
    let dir = docs_dir(root);
    let marker = version_file(root);
    if docs_are_current(&dir, &marker) {
        return Ok(DocsSync::UpToDate);
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for (name, body) in DOCS {
        let path = dir.join(name);
        std::fs::write(&path, body).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    std::fs::write(&marker, format!("{DOCS_VERSION}\n"))
        .map_err(|e| format!("{}: {e}", marker.display()))?;
    Ok(DocsSync::Written {
        version: DOCS_VERSION,
        files: DOCS.len(),
    })
}

/// 判据：标记里的版本 == [`DOCS_VERSION`] **且** 6 篇都在。
fn docs_are_current(dir: &Path, marker: &Path) -> bool {
    let Ok(raw) = std::fs::read_to_string(marker) else {
        return false;
    };
    if raw.trim().parse::<u32>().ok() != Some(DOCS_VERSION) {
        return false;
    }
    DOCS.iter().all(|(name, _)| dir.join(name).is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_root() -> tempfile::TempDir {
        tempfile::tempdir().expect("tmpdir")
    }

    /// **S9 验收①**：首启落盘 6 篇，内容与编译进来的正文逐字一致；返回 `Written{6}`。
    #[test]
    fn s9_first_sync_writes_six_files() {
        let d = tmp_root();
        let got = sync_docs(d.path()).expect("首启应成功");
        assert_eq!(
            got,
            DocsSync::Written {
                version: DOCS_VERSION,
                files: 6
            },
            "首启应写 6 篇"
        );
        let dir = docs_dir(d.path());
        for (name, body) in DOCS {
            let p = dir.join(name);
            assert!(p.is_file(), "应落盘：{}", p.display());
            assert_eq!(
                std::fs::read_to_string(&p).expect("读回"),
                body,
                "{name} 内容应与编译进来的正文逐字一致"
            );
        }
        // 版本标记也在。
        assert_eq!(
            std::fs::read_to_string(version_file(d.path())).expect("标记"),
            format!("{DOCS_VERSION}\n")
        );
    }

    /// **S9 验收②**：二次调用不重写——用「写入哨兵」证明，而不是靠 mtime 精度。
    #[test]
    fn s9_second_sync_does_not_rewrite() {
        let d = tmp_root();
        sync_docs(d.path()).expect("首启");
        let target = docs_dir(d.path()).join("README.md");
        std::fs::write(&target, "USER-EDIT-SENTINEL").expect("改哨兵");
        let got = sync_docs(d.path()).expect("二次");
        assert_eq!(got, DocsSync::UpToDate, "版本一致 ⇒ 应判已最新");
        assert_eq!(
            std::fs::read_to_string(&target).expect("读回"),
            "USER-EDIT-SENTINEL",
            "不得覆盖用户改过的文档"
        );
    }

    /// **S9 验收③**：版本号变化 ⇒ 重写（模拟旧版本标记）。
    #[test]
    fn s9_version_bump_rewrites() {
        let d = tmp_root();
        sync_docs(d.path()).expect("首启");
        let target = docs_dir(d.path()).join("README.md");
        std::fs::write(&target, "STALE").expect("写哨兵");
        // 把标记改成旧版本（真实场景 = 装了新版二进制，标记还是上一版写的）。
        let stale = DOCS_VERSION.saturating_sub(1);
        let stale = if stale == DOCS_VERSION { 0 } else { stale };
        std::fs::write(version_file(d.path()), format!("{stale}\n")).expect("写旧标记");
        let got = sync_docs(d.path()).expect("版本变化应重写");
        assert_eq!(
            got,
            DocsSync::Written {
                version: DOCS_VERSION,
                files: 6
            }
        );
        assert_eq!(
            std::fs::read_to_string(&target).expect("读回"),
            DOCS[0].1,
            "版本变化 ⇒ 重写回最新正文"
        );
    }

    /// 缺一篇也算「不齐」⇒ 重写全部（自愈）。
    #[test]
    fn s9_missing_file_triggers_rewrite() {
        let d = tmp_root();
        sync_docs(d.path()).expect("首启");
        std::fs::remove_file(docs_dir(d.path()).join("mcp.md")).expect("删一篇");
        let got = sync_docs(d.path()).expect("应自愈");
        assert!(matches!(got, DocsSync::Written { .. }), "{got:?}");
        assert!(docs_dir(d.path()).join("mcp.md").is_file(), "应补回");
    }

    /// 版本标记损坏（非数字）⇒ 重写而不是崩。
    #[test]
    fn s9_corrupt_marker_rewrites() {
        let d = tmp_root();
        sync_docs(d.path()).expect("首启");
        std::fs::write(version_file(d.path()), "not-a-number\n").expect("坏标记");
        let got = sync_docs(d.path()).expect("应重写");
        assert!(matches!(got, DocsSync::Written { .. }), "{got:?}");
    }

    /// 根目录不可用（路径被既有**文件**占住）⇒ `Err` 含路径（调用方打一行告警，不阻塞启动）。
    #[test]
    fn s9_error_carries_path_and_does_not_panic() {
        let d = tmp_root();
        let blocker = d.path().join("docs");
        std::fs::write(&blocker, "x").expect("文件占位");
        let err = sync_docs(d.path()).expect_err("docs 是文件 ⇒ 建目录必失败");
        assert!(
            err.contains("docs"),
            "错误说明应含路径，便于告警行定位：{err}"
        );
    }

    /// 文档正文不得为空、且每篇都要有标题（首字符 `#`）——防止 `include_str!` 抓错文件。
    #[test]
    fn s9_each_doc_is_non_empty_and_has_heading() {
        for (name, body) in DOCS {
            assert!(body.len() > 200, "{name} 过短（疑似抓错文件）");
            let first = body.lines().next().unwrap_or("");
            assert!(first.starts_with("# "), "{name} 首行应为一级标题：{first:?}");
        }
    }

    /// `docs_dir` / `version_file` 形状（供 `main` 的告警与测试共用）。
    #[test]
    fn s9_paths_are_under_root_docs() {
        let root = Path::new("/tmp/iso");
        assert_eq!(docs_dir(root), Path::new("/tmp/iso/docs"));
        assert_eq!(
            version_file(root),
            Path::new("/tmp/iso/docs/.version"),
            "标记是点文件，不进 6 篇清单"
        );
        assert!(
            !DOCS.iter().any(|(n, _)| *n == VERSION_FILE_NAME),
            "标记不得混进 DOCS 清单"
        );
    }
}
