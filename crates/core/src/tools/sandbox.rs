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
#[derive(Debug, Clone)]
pub struct PathSandbox {
    root: PathBuf,
}

impl PathSandbox {
    /// root 必须真实存在且为目录，否则 `InvalidParams`。
    pub fn new(root: &Path) -> Result<Self, ToolError> {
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
        Ok(Self { root: canon })
    }

    /// workspace 根（canonicalize 后）。
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 越界判定入口：返回**规范化后的绝对路径**（供工具直接使用）。
    pub fn ensure_inside(&self, path: &Path) -> Result<PathBuf, ToolError> {
        let abs = self.lexically_absolute(path)?;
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
    fn lexically_absolute(&self, path: &Path) -> Result<PathBuf, ToolError> {
        let raw = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.root.join(path)
        };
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
                std::path::Component::RootDir | std::path::Component::Prefix(_) => {
                    // 绝对路径自带根；Windows 前缀原样跳过（M1a 只服务类 Unix）。
                }
            }
        }
        let mut abs = PathBuf::from("/");
        for c in stack {
            abs.push(c);
        }
        Ok(abs)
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
    #[test]
    fn symlink_escape_rejected() {
        let (d, s) = fixture();
        let outside = tempfile::tempdir().expect("外部 tmpdir");
        std::fs::write(outside.path().join("secret.txt"), "x").expect("外部文件");
        #[cfg(unix)]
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
}
