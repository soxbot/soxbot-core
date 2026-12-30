//! 路径沙箱：workspace 白名单（Epic #3 §4.6）。
//!
//! 判定流程（裁定 #1）：
//! 1. 相对路径以 workspace root 为基，**先做词法规范化**（消 `.`/`..`；规范后越过根
//!    即越界，无需碰盘）；
//! 2. **再按「最近存在祖先」canonicalize**（symlink 一律解析后判定——防符号链接逃逸；
//!    write 目标尚不存在 ⇒ 校验其父目录链）；
//! 3. 解析结果必须 `starts_with(root_canonical)`，否则报结构化 `PathOutsideWorkspace`。
//!
//! ★ 范围声明：沙箱只约束 `fs`/`search` 两组；**`bash` 不做路径校验**（§4.6 安全边界
//! 声明——bash 可经 cd/重定向/子 shell 越界，审批是唯一闸门，见 `approval` 模块）。

use std::path::{Path, PathBuf};

use super::error::{ToolError, ToolErrorCode, ToolErrorKind};

/// workspace 路径沙箱（root 以 canonicalize 后形态保存）。
///
/// `relaxed`（#196 M3）：`--dangerously-bypass` 显式启用后，`ensure_inside` 放行
/// 任意路径（fs/search/git 三组；bash 本就不校验——裁定 C）。**默认 `false`**，
/// 所有既有调用点零变化。
#[derive(Debug, Clone)]
pub struct PathSandbox {
    root: PathBuf,
    relaxed: bool,
}

impl PathSandbox {
    /// root 必须真实存在且为目录，否则 `InvalidParams`。默认**严格态**。
    pub fn new(root: &Path) -> Result<Self, ToolError> {
        Self::build(root, false)
    }

    /// #196 M3：`--dangerously-bypass` 面——放宽到全文件系统（业主裁定 Q3A）。
    ///
    /// root 校验语义保留（root 仍须真实存在），但 `ensure_inside` 不再约束范围。
    pub fn new_relaxed(root: &Path) -> Result<Self, ToolError> {
        Self::build(root, true)
    }

    fn build(root: &Path, relaxed: bool) -> Result<Self, ToolError> {
        let canon = std::fs::canonicalize(root).map_err(|e| {
            ToolError::new(
                ToolErrorCode::InvalidParams,
                ToolErrorKind::WorkspaceRootUnresolved {
                    root: root.display().to_string(),
                    source: e.to_string(),
                },
            )
        })?;
        if !canon.is_dir() {
            return Err(ToolError::new(
                ToolErrorCode::InvalidParams,
                ToolErrorKind::WorkspaceRootNotDir {
                    root: root.display().to_string(),
                },
            ));
        }
        Ok(Self {
            root: canon,
            relaxed,
        })
    }

    /// #196 M3：是否处于放宽态（`--dangerously-bypass`）。
    #[must_use]
    pub fn is_relaxed(&self) -> bool {
        self.relaxed
    }

    /// workspace 根（canonicalize 后）。
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 越界判定入口：返回**规范化后的绝对路径**（供工具直接使用）。
    ///
    /// #196 M3：relaxed 态放行任意路径（仍走 canonicalize 解析 symlink，
    /// 返回值形态与严格态一致——只是不再做 `starts_with(root)` 拒绝）。
    pub fn ensure_inside(&self, path: &Path) -> Result<PathBuf, ToolError> {
        let abs = self.lexically_absolute(path)?;
        if self.relaxed {
            return self.resolve_through_existing_ancestors(&abs);
        }
        let resolved = self.resolve_through_existing_ancestors(&abs)?;
        if !resolved.starts_with(&self.root) {
            return Err(ToolError::new(
                ToolErrorCode::PathOutsideWorkspace,
                ToolErrorKind::PathOutsideWorkspace {
                    path: path.display().to_string(),
                    root: self.root.display().to_string(),
                },
            ));
        }
        Ok(resolved)
    }

    /// 词法规范化：相对路径以 root 为基；消 `.`；`..` 弹栈，弹空（越过根）即越界。
    ///
    /// **#223 M3/T3**：拼回绝对路径时**保留根前缀**（[`Self::lexical_root_of`]）——
    /// 此前一律 `PathBuf::from("/")`，在 Windows 上会把 `C:\proj` 压成 `\proj`（**盘符
    /// 被丢掉** ⇒ 之后的 `starts_with(root)` 与 `canonicalize` 全部对不上）。
    /// Unix 上 `lexical_root_of` 就是 `/`，行为逐字不变。
    fn lexically_absolute(&self, path: &Path) -> Result<PathBuf, ToolError> {
        let raw = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.root.join(path)
        };
        let mut root_prefix: Option<PathBuf> = None;
        let mut stack: Vec<std::ffi::OsString> = Vec::new();
        for comp in raw.components() {
            match comp {
                std::path::Component::CurDir => {}
                std::path::Component::ParentDir => {
                    if stack.pop().is_none() {
                        return Err(ToolError::new(
                            ToolErrorCode::PathOutsideWorkspace,
                            ToolErrorKind::PathDotDotEscapes {
                                path: path.display().to_string(),
                                root: self.root.display().to_string(),
                            },
                        ));
                    }
                }
                std::path::Component::Normal(c) => stack.push(c.to_os_string()),
                // 根前缀（Unix `/`，Windows `C:\` / `\\?\C:\`）**保留**而不是跳过。
                std::path::Component::RootDir | std::path::Component::Prefix(_) => {
                    let mut p = root_prefix.take().unwrap_or_default();
                    p.push(comp.as_os_str());
                    root_prefix = Some(p);
                }
            }
        }
        let mut abs = match root_prefix {
            Some(p) => p,
            // 没有根前缀（纯相对）⇒ 用 root 自己的词法根（Unix `/`，Windows 盘符根）。
            None => Self::lexical_root_of(&self.root),
        };
        for c in stack {
            abs.push(c);
        }
        Ok(abs)
    }

    /// 取一个绝对路径的**词法根**（Unix `/`；Windows `C:\`）。
    ///
    /// 只剥到第一个非根组件为止：不 canonicalize（那要碰盘），只做词法。
    fn lexical_root_of(abs: &Path) -> PathBuf {
        let mut root = PathBuf::new();
        for comp in abs.components() {
            match comp {
                std::path::Component::RootDir | std::path::Component::Prefix(_) => {
                    root.push(comp.as_os_str());
                }
                _ => break,
            }
        }
        if root.as_os_str().is_empty() {
            root.push("/");
        }
        root
    }

    /// 沿「最近存在祖先」canonicalize：把不存在的尾部组件按词法拼回，
    /// 存在部分经 canonicalize 解析（symlink 逃逸在此被还原）。
    fn resolve_through_existing_ancestors(&self, abs: &Path) -> Result<PathBuf, ToolError> {
        let mut tail: Vec<std::ffi::OsString> = Vec::new();
        let mut probe = abs.to_path_buf();
        loop {
            match std::fs::canonicalize(&probe) {
                Ok(canon) => {
                    let mut resolved = canon;
                    for c in tail.iter().rev() {
                        resolved.push(c);
                    }
                    return Ok(resolved);
                }
                Err(_) => {
                    let last = probe.file_name().ok_or_else(|| {
                        ToolError::new(
                            ToolErrorCode::NotFound,
                            ToolErrorKind::PathUnresolved {
                                abs: abs.display().to_string(),
                            },
                        )
                    })?;
                    tail.push(last.to_os_string());
                    probe = probe
                        .parent()
                        .map(Path::to_path_buf)
                        .unwrap_or_else(|| PathBuf::from("/"));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 临时 workspace fixture：返回 (TempDir, 沙箱)。
    fn fixture() -> (tempfile::TempDir, PathSandbox) {
        let d = tempfile::tempdir().expect("tmpdir");
        let s = PathSandbox::new(d.path()).expect("沙箱");
        (d, s)
    }

    /// #196 M3 fixture：relaxed 态沙箱（`--dangerously-bypass` 面）。
    fn fixture_relaxed() -> (tempfile::TempDir, PathSandbox) {
        let d = tempfile::tempdir().expect("tmpdir");
        let s = PathSandbox::new_relaxed(d.path()).expect(" relaxed ");
        (d, s)
    }

    /// #196 M3（Q3A）：relaxed 态放行 workspace 外绝对路径（缺省态同路恒拒——对照）。
    #[test]
    fn relaxed_allows_outside_absolute() {
        let (_d, s) = fixture_relaxed();
        assert!(s.is_relaxed(), "构造即放宽态");
        let p = s
            .ensure_inside(Path::new("/etc/hostname"))
            .expect("relaxed 必放行");
        // macOS /etc → /private/etc（canonicalize 链生效）；断言只看「已解析且放行」。
        assert!(p.ends_with("etc/hostname"), "已解析：{p:?}");
    }

    /// #196 M3：relaxed 态拒绝语义消失——`..` 词法逃逸与 symlink 逃逸均放行。
    #[test]
    fn relaxed_allows_parent_escape_and_symlink() {
        let (d, s) = fixture_relaxed();
        // `..` 词法逃逸（目标不必真实存在也放行——放宽面不做范围判定）
        let _ = s
            .ensure_inside(Path::new("sub/../../etc/passwd"))
            .expect("relaxed 放行词法逃逸");
        // symlink 指向 workspace 外 ⇒ 放行（解析链保持：不存在祖先生效）。
        let outside = tempfile::tempdir().expect("外部 tmpdir");
        std::fs::write(outside.path().join("secret.txt"), "x").expect("外部文件");
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside.path(), d.path().join("link")).expect("symlink");
        let p = s
            .ensure_inside(Path::new("link/secret.txt"))
            .expect("relaxed 放行 symlink 逃逸");
        // macOS tmpdir 也在 /private/var 下（canonicalize 链）——只断言「已解析指向外部实体」。
        assert!(p.ends_with("secret.txt"), "解析后仍指向外部实体：{p:?}");
        let _ = d;
    }

    /// #196 M3：relaxed 态**不改变** root 语义——不存在的 root 仍 `InvalidParams`。
    #[test]
    fn relaxed_still_validates_root_exists() {
        let err = PathSandbox::new_relaxed(Path::new("/nonexistent-sandbox-root-#196"))
            .expect_err("root 校验保留");
        assert_eq!(err.code, ToolErrorCode::InvalidParams);
    }

    /// #196 M3：缺省态（`new`）的 `is_relaxed()==false`——防默认放宽回归。
    #[test]
    fn default_sandbox_is_not_relaxed() {
        let (_d, s) = fixture();
        assert!(!s.is_relaxed(), "缺省必须是严格态");
    }

    /// workspace 内相对路径通过，且返回绝对化结果。
    #[test]
    fn inside_relative_path_passes() {
        let (_d, s) = fixture();
        let p = s.ensure_inside(Path::new("a/b.txt")).expect("应放行");
        assert_eq!(p, s.root().join("a/b.txt"));
    }

    /// workspace 内绝对路径通过。
    #[test]
    fn inside_absolute_path_passes() {
        let (_d, s) = fixture();
        let p = s.ensure_inside(&s.root().join("x.txt")).expect("应放行");
        assert!(p.starts_with(s.root()));
    }

    /// TC-AC5-2（前半）：绝对路径越界被拒。
    #[test]
    fn outside_absolute_rejected() {
        let (_d, s) = fixture();
        let err = s
            .ensure_inside(Path::new("/etc/passwd"))
            .expect_err("越界必拒");
        assert_eq!(err.code, ToolErrorCode::PathOutsideWorkspace);
        assert!(
            err.message.message(crate::i18n::Lang::Zh).contains("bash"),
            "文案应指引 bash 通道：{err}"
        );
    }

    /// TC-AC5-2：`..` 词法逃逸被拒（无需碰盘）。
    #[test]
    fn parent_escape_rejected() {
        let (_d, s) = fixture();
        let err = s
            .ensure_inside(Path::new("sub/../../etc/passwd"))
            .expect_err("词法越界必拒");
        assert_eq!(err.code, ToolErrorCode::PathOutsideWorkspace);
    }

    /// symlink 指向 workspace 外 ⇒ 解析后判定拒绝（裁定 #1：防符号链接逃逸）。
    ///
    /// **#223 M3**：仅 Unix —— Windows 建 symlink 需管理员权限或开发者模式
    /// （`symlink_dir` 会 `PermissionDenied`），而本测试的要件就是「真的建出符号链接」。
    /// Windows 侧该语义由 `ensure_inside` 的 `canonicalize` 路径同样覆盖，但无法在此
    /// 无特权地造出夹具 ⇒ 标 `cfg(unix)` 而不是静默跳过。
    #[cfg(unix)]
    #[test]
    fn symlink_escape_rejected() {
        let (d, s) = fixture();
        let outside = tempfile::tempdir().expect("外部 tmpdir");
        std::fs::write(outside.path().join("secret.txt"), "x").expect("外部文件");
        std::os::unix::fs::symlink(outside.path(), d.path().join("link")).expect("symlink");
        let err = s
            .ensure_inside(Path::new("link/secret.txt"))
            .expect_err("symlink 逃逸必拒");
        assert_eq!(err.code, ToolErrorCode::PathOutsideWorkspace);
    }

    /// write 目标不存在 ⇒ 校验其存在父目录链（裁定 #1）。
    #[test]
    fn nonexistent_leaf_under_root_passes() {
        let (d, s) = fixture();
        std::fs::create_dir_all(d.path().join("exists")).expect("父目录");
        let p = s
            .ensure_inside(Path::new("exists/child/new.txt"))
            .expect("存在祖先 + 不存在叶子应放行");
        assert!(p.starts_with(s.root()));
    }

    /// symlink 指向 workspace 内 ⇒ 放行（解析后在界内）。
    #[test]
    fn symlink_inside_passes() {
        let (d, s) = fixture();
        std::fs::create_dir_all(d.path().join("real")).expect("目录");
        #[cfg(unix)]
        std::os::unix::fs::symlink(d.path().join("real"), d.path().join("alias")).expect("symlink");
        let p = s
            .ensure_inside(Path::new("alias/file.txt"))
            .expect("界内 symlink 应放行");
        assert!(p.starts_with(s.root()));
    }

    /// root 不存在 / root 是文件 ⇒ InvalidParams。
    #[test]
    fn bad_root_rejected() {
        let err = PathSandbox::new(Path::new("/nonexistent-root-xyz")).expect_err("root 必须存在");
        assert_eq!(err.code, ToolErrorCode::InvalidParams);
        let f = tempfile::tempdir().expect("tmpdir");
        std::fs::write(f.path().join("file"), "x").expect("文件");
        let err = PathSandbox::new(&f.path().join("file")).expect_err("root 必须是目录");
        assert_eq!(err.code, ToolErrorCode::InvalidParams);
    }

    /// **#223 M3/T3**：词法规范化**保留根前缀**（不把 `C:\proj` 压成 `\proj`）。
    ///
    /// 此前 `lexically_absolute` 一律 `PathBuf::from("/")` ⇒ Windows 上盘符被丢掉，
    /// 之后的 `starts_with(root)` 与 `canonicalize` 全部对不上。判据取**词法根**函数
    /// （纯词法、不碰盘）在 Unix 上的形态：`/` 必须保得住，且相对路径仍以 root 为基。
    #[test]
    fn lexical_root_prefix_is_preserved() {
        // Unix 上 root 的词法根是 `/`。
        assert_eq!(PathSandbox::lexical_root_of(Path::new("/a/b/c")), PathBuf::from("/"));
        // 空路径/纯相对 ⇒ 兜底 `/`（不返回空串，否则拼出来的路径是相对的）。
        assert_eq!(PathSandbox::lexical_root_of(Path::new("")), PathBuf::from("/"));
        assert_eq!(PathSandbox::lexical_root_of(Path::new("rel/x")), PathBuf::from("/"));

        // 端到端：相对路径仍以 root 为基（`..` 弹空仍算越界）。
        let (d, s) = fixture();
        let p = s.ensure_inside(Path::new("sub/x.txt")).expect("相对路径放行");
        assert!(p.starts_with(s.root()), "相对路径必须落在 root 下：{p:?}");
        let err = s
            .ensure_inside(Path::new("../outside"))
            .expect_err("`..` 弹出 root 必越界");
        assert_eq!(err.code, ToolErrorCode::PathOutsideWorkspace);
        drop(d);
    }
}
