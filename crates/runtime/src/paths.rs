//! 运行时目录与文件路径（T2 / Issue #74）。
//!
//! 默认根目录 `~/.soxbot/`（`config.json` 的 `sessionDir` / `logging.dir` 亦以此为基准，见 Epic #3 §4.10）。
//!
//! **可测性设计**：`SOXBOT_HOME` 可覆盖根目录（集成测用它做隔离）。
//! ⚠️ edition 2024 把 `std::env::set_var` 标记为 `unsafe`，而本工作区 `unsafe_code = "forbid"`
//! ⇒ **测试不得改环境变量**。因此环境解析被拆成纯函数 [`RuntimePaths::resolve_with`]，
//! 测试直接传值；只有 [`RuntimePaths::resolve`] 读真实环境。

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::error::{ConfigKind, IoOp, RuntimeError};

/// `SOXBOT_HOME`：覆盖运行时根目录（测试隔离 / 多实例实验）。
pub const HOME_ENV: &str = "SOXBOT_HOME";

/// 默认根目录名（相对 `$HOME`）。
pub const DEFAULT_ROOT_DIR: &str = ".soxbot";

/// 锁文件名（E1/E2）。
pub const LOCK_FILE_NAME: &str = "runtime.lock";

/// Unix domain socket 文件名（ADR-005）。
pub const SOCKET_FILE_NAME: &str = "runtime.sock";

/// 运行时相关路径集合。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimePaths {
    root: PathBuf,
}

impl RuntimePaths {
    /// 用显式根目录构造（测试/调用方自定）。
    pub fn from_root(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// 读**真实环境**解析根目录：`SOXBOT_HOME` > `$HOME/.soxbot`。
    ///
    /// # Errors
    /// 两者都缺失/为空 ⇒ [`RuntimeError::Config`]（不猜、不落当前目录）。
    pub fn resolve() -> Result<Self, RuntimeError> {
        let soxbot_home = std::env::var_os(HOME_ENV);
        let home = std::env::var_os("HOME");
        Self::resolve_with(soxbot_home.as_deref(), home.as_deref())
    }

    /// 纯函数版环境解析（**测试入口**，不改环境变量）。
    ///
    /// # Errors
    /// `soxbot_home` 与 `home` 均为 `None`/空串 ⇒ [`RuntimeError::Config`]。
    pub fn resolve_with(
        soxbot_home: Option<&OsStr>,
        home: Option<&OsStr>,
    ) -> Result<Self, RuntimeError> {
        if let Some(v) = soxbot_home.filter(|v| !v.is_empty()) {
            return Ok(Self::from_root(PathBuf::from(v)));
        }
        match home.filter(|v| !v.is_empty()) {
            Some(h) => Ok(Self::from_root(PathBuf::from(h).join(DEFAULT_ROOT_DIR))),
            None => Err(RuntimeError::config(ConfigKind::HomeMissing {
                env: HOME_ENV.to_string(),
            })),
        }
    }

    /// 根目录。
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 锁文件（E1：`flock` 独占锁的载体）。
    #[must_use]
    pub fn lock_file(&self) -> PathBuf {
        self.root.join(LOCK_FILE_NAME)
    }

    /// Unix domain socket（ADR-005 桌面 daemon 形态）。
    #[must_use]
    pub fn socket(&self) -> PathBuf {
        self.root.join(SOCKET_FILE_NAME)
    }

    /// 会话目录（`config.json:sessionDir` 的默认值基准）。
    #[must_use]
    pub fn sessions_dir(&self) -> PathBuf {
        self.root.join("sessions")
    }

    /// 日志目录（`config.json:logging.dir` 的默认值基准）。
    #[must_use]
    pub fn log_dir(&self) -> PathBuf {
        self.root.join("logs")
    }

    /// **#234**：产物索引文件（`<sessions_dir>/artifacts.json`，单文件 JSON）。
    ///
    /// 落 `sessions/` 下（与 `index.db` 同级）——它按 session 归属组织（`ArtifactStore::by_session`），
    /// 天然是会话资产的邻接物。**不动 `index.db` schema**（ADR-156 §3：不进 DB）。
    #[must_use]
    pub fn artifacts_file(&self) -> PathBuf {
        self.sessions_dir().join("artifacts.json")
    }

    /// 确保根目录存在。
    ///
    /// # Errors
    /// 创建失败 ⇒ [`RuntimeError::Io`]。
    pub fn ensure_root(&self) -> Result<(), RuntimeError> {
        std::fs::create_dir_all(&self.root)
            .map_err(|e| RuntimeError::io(IoOp::CreateRuntimeDir, &self.root, e))?;
        harden_root_permissions(&self.root);
        Ok(())
    }

    /// 把配置里的路径展开为绝对路径（支持前导 `~`）。
    ///
    /// `raw` 为绝对路径 ⇒ 原样；以 `~/` 开头 ⇒ 以 `home` 替换；其余 ⇒ 相对**根目录**。
    #[must_use]
    pub fn expand(&self, raw: &str, home: Option<&OsStr>) -> PathBuf {
        // edition 2024 let-chains（clippy::collapsible_if）：同一层表达「有 ~ 前缀 且 有 home」。
        if let Some(rest) = raw.strip_prefix("~/")
            && let Some(h) = home.filter(|v| !v.is_empty())
        {
            return PathBuf::from(h).join(rest);
        }
        let p = PathBuf::from(raw);
        if p.is_absolute() {
            p
        } else {
            self.root.join(p)
        }
    }
}

/// 把运行时根目录收紧到 **仅属主可访问**（Unix：`0700`）。
///
/// ## 为什么需要（#223 收尾，ADR-129）
///
/// daemon 端点（Unix socket / Windows 端口文件）都在 `<root>/runtime/` 下。
/// 此前 `<root>` 与 `runtime/` 都是 `0755`（实测）⇒ **同机其他用户能连上 daemon**
/// （Unix socket 没有鉴权、Windows 回环 TCP 也没有）——这是「同一用户信任模型」
/// 假设被打破的地方。收成 `0700` 后，非属主连目录都进不去 ⇒ socket / 端口文件
/// 都不可达（Unix 靠目录权限、Windows 靠目录 ACL 的等价物）。
///
/// ## 边界
///
/// - 只在 **Unix** 设 mode（`std::os::unix::fs::PermissionsExt`）；Windows 上没有
///   POSIX mode 概念（ACL 由系统默认继承父目录，`%USERPROFILE%` 本就是用户私有）
///   ⇒ 那边不做，也不假装做了。
/// - **失败不阻断启动**（`let _ =`）：某些文件系统（FAT/网络盘）不支持 chmod，
///   把启动搞崩比「权限没收紧」更糟。**但会留痕**：失败时 stderr 打一行。
/// - 这是「加固」不是「鉴权」：同机同用户仍可连（那本来就是允许的）。
fn harden_root_permissions(root: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let wanted = std::fs::Permissions::from_mode(0o700);
        if let Err(e) = std::fs::set_permissions(root, wanted) {
            let lang = soxbot_core::i18n::resolve_lang(None).lang;
            eprintln!(
                "{}",
                soxbot_core::i18n::Key::RuntimeRootChmodFailed.render(
                    lang,
                    &[&root.display().to_string(), &e.to_string()]
                )
            );
        }
    }
    #[cfg(not(unix))]
    {
        let _ = root;
    }
}

/// 去掉路径前导的 `~/`（供 [`RuntimePaths::expand`] 与 `config` 共用）。
///
/// 返回 `None` 表示 `raw` 不带 `~/` 前缀（调用方按绝对/相对语义自行处理）。
#[must_use]
pub fn strip_tilde_prefix(raw: &str) -> Option<&str> {
    raw.strip_prefix("~/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soxbot_home_wins_over_home() {
        let p =
            RuntimePaths::resolve_with(Some(OsStr::new("/tmp/iso")), Some(OsStr::new("/Users/x")))
                .expect("应当解析成功");
        assert_eq!(p.root(), Path::new("/tmp/iso"));
    }

    #[test]
    fn falls_back_to_home_dot_soxbot() {
        let p =
            RuntimePaths::resolve_with(None, Some(OsStr::new("/Users/x"))).expect("应当解析成功");
        assert_eq!(p.root(), Path::new("/Users/x/.soxbot"));
    }

    #[test]
    fn empty_values_are_treated_as_absent() {
        let p = RuntimePaths::resolve_with(Some(OsStr::new("")), Some(OsStr::new("/Users/x")))
            .expect("空串应视为缺失");
        assert_eq!(p.root(), Path::new("/Users/x/.soxbot"));
    }

    /// fail-closed：既不猜 `$HOME` 也不落当前目录。
    #[test]
    fn missing_both_is_config_error() {
        let err = RuntimePaths::resolve_with(None, None).expect_err("必须报错");
        assert!(matches!(err, RuntimeError::Config { .. }));
        assert!(err.to_string().contains(HOME_ENV));
        assert!(RuntimePaths::resolve_with(Some(OsStr::new("")), Some(OsStr::new(""))).is_err());
    }

    #[test]
    fn derives_lock_socket_dirs_from_root() {
        let p = RuntimePaths::from_root("/tmp/iso");
        assert_eq!(p.lock_file(), Path::new("/tmp/iso/runtime.lock"));
        assert_eq!(p.socket(), Path::new("/tmp/iso/runtime.sock"));
        assert_eq!(p.sessions_dir(), Path::new("/tmp/iso/sessions"));
        assert_eq!(p.log_dir(), Path::new("/tmp/iso/logs"));
    }

    #[test]
    fn ensure_root_creates_directory() {
        let dir = tempfile::tempdir().expect("tempdir");
        let p = RuntimePaths::from_root(dir.path().join("nested/soxbot"));
        p.ensure_root().expect("应当创建成功");
        assert!(p.root().is_dir());
        // 幂等：再调一次不失败。
        p.ensure_root().expect("幂等");
        // Err 臂：根路径是既有**文件** ⇒ create_dir_all 失败 ⇒ RuntimeError::Io。
        let file_path = dir.path().join("a-file");
        std::fs::write(&file_path, "x").expect("写文件");
        let p2 = RuntimePaths::from_root(&file_path);
        assert!(p2.ensure_root().is_err(), "文件占位根必失败");
    }

    /// #223 收尾（ADR-129）：`ensure_root` 把根目录收紧到 **0700**（仅属主可访问）。
    ///
    /// 判据：`ensure_root` 后 `mode & 0o777 == 0o700`（**不是**只看「有没有设」——
    /// 直接比对最终 mode，否则「设了个 0755」也会过）。仅 Unix：Windows 无 POSIX mode。
    #[cfg(unix)]
    #[test]
    fn ensure_root_hardens_permissions_to_0700() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("hardened");
        let p = RuntimePaths::from_root(&root);
        p.ensure_root().expect("ensure_root");
        let mode = std::fs::metadata(&root).expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode, 0o700, "根目录应收紧到 0700（仅属主），实际 {:o}", mode);
    }

    #[test]
    fn expand_handles_tilde_absolute_and_relative() {
        let p = RuntimePaths::from_root("/tmp/iso");
        let home = OsStr::new("/Users/x");
        assert_eq!(
            p.expand("~/.soxbot/sessions", Some(home)),
            Path::new("/Users/x/.soxbot/sessions")
        );
        assert_eq!(p.expand("/abs/path", Some(home)), Path::new("/abs/path"));
        assert_eq!(
            p.expand("rel/path", Some(home)),
            Path::new("/tmp/iso/rel/path")
        );
    }

    /// 无 HOME 时 `~/x` 不得静默变成相对路径 —— 落回根目录下的 `~` 目录（可判定、不猜）。
    #[test]
    fn expand_without_home_does_not_silently_guess() {
        let p = RuntimePaths::from_root("/tmp/iso");
        let got = p.expand("~/x", None);
        assert_eq!(got, Path::new("/tmp/iso/~/x"));
    }
}
