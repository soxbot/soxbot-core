//! `runtime` 的错误类型（T2 / Issue #74）。
//!
//! 契约（Epic #3 §4.9）：**不静默吞错**。每个变体都能映射到
//! [`soxbot_protocol::v1::ErrorCode`]（或明确登记为"仅本地、不上线"）。

use std::fmt;
use std::io;
use std::path::PathBuf;

/// `runtime` 操作错误。
#[derive(Debug)]
pub enum RuntimeError {
    /// 本地 I/O 失败（创建目录 / 打开锁文件 / bind socket / 写日志）。
    Io {
        /// 出错的操作（人类可读）。
        op: &'static str,
        /// 相关路径（若有）。
        path: Option<PathBuf>,
        /// 底层错误。
        source: io::Error,
    },
    /// E4：锁被占用**且** socket 未就绪（对方仍在 `starting`）⇒ 重试窗口耗尽后报错，**不自杀式接管**。
    LockHeldSocketNotReady {
        /// 已重试的毫秒数。
        waited_ms: u64,
        /// 锁文件路径。
        lock: PathBuf,
        /// socket 路径。
        socket: PathBuf,
    },
    /// E2：检测到 stale lock 并接管 —— 这是**警告**而非错误（语义见 §4.3）。
    ///
    /// 保留为变体是为了让调用方能把它记成日志 warning 后再继续。
    StaleLockTakenOver {
        /// 锁文件路径。
        lock: PathBuf,
    },
    /// 配置解析/校验失败（`config.json`，Epic #3 §4.10）。
    Config {
        /// 人类可读的原因。
        reason: String,
    },
    /// 协议层错误（帧编解码 / 版本协商）—— 直接携带协议错误码。
    Protocol {
        /// 协议错误码。
        code: soxbot_protocol::v1::ErrorCode,
        /// 人类可读的补充说明。
        detail: String,
    },
}

impl RuntimeError {
    /// 构造一个带路径的 I/O 错误。
    pub fn io(op: &'static str, path: impl Into<PathBuf>, source: io::Error) -> Self {
        Self::Io {
            op,
            path: Some(path.into()),
            source,
        }
    }

    /// 构造一个不带路径的 I/O 错误。
    pub fn io_bare(op: &'static str, source: io::Error) -> Self {
        Self::Io {
            op,
            path: None,
            source,
        }
    }

    /// 构造配置错误。
    pub fn config(reason: impl Into<String>) -> Self {
        Self::Config {
            reason: reason.into(),
        }
    }

    /// 映射到**线上**协议错误码。
    ///
    /// `StaleLockTakenOver` 是本地警告，不上线；调用方应先将其转成日志再继续，
    /// 因此这里给它 `DecodeError`（协议侧"不应出现"的兜底码）并在文档中登记。
    #[must_use]
    pub fn protocol_code(&self) -> soxbot_protocol::v1::ErrorCode {
        use soxbot_protocol::v1::ErrorCode;
        match self {
            Self::Io { .. }
            | Self::LockHeldSocketNotReady { .. }
            | Self::Config { .. }
            | Self::StaleLockTakenOver { .. } => ErrorCode::DecodeError,
            Self::Protocol { code, .. } => *code,
        }
    }
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { op, path, source } => match path {
                Some(p) => write!(f, "{op} 失败（{}）：{source}", p.display()),
                None => write!(f, "{op} 失败：{source}"),
            },
            Self::LockHeldSocketNotReady {
                waited_ms,
                lock,
                socket,
            } => write!(
                f,
                "锁被占用但 socket 未就绪（等待 {waited_ms}ms）：{} / {}；建议 `soxbot runtime status`（不接管）",
                lock.display(),
                socket.display()
            ),
            Self::StaleLockTakenOver { lock } => {
                write!(f, "stale lock 已接管：{}", lock.display())
            }
            Self::Config { reason } => write!(f, "config.json 无效：{reason}"),
            Self::Protocol { code, detail } => {
                write!(
                    f,
                    "协议错误 {}：{detail}",
                    soxbot_protocol::error_code_name(*code)
                )
            }
        }
    }
}

impl std::error::Error for RuntimeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soxbot_protocol::v1::ErrorCode;

    #[test]
    fn io_error_carries_path_and_source() {
        let e = RuntimeError::io(
            "打开锁文件",
            "/tmp/x/runtime.lock",
            io::Error::new(io::ErrorKind::PermissionDenied, "denied"),
        );
        let s = e.to_string();
        assert!(s.contains("打开锁文件"), "{s}");
        assert!(s.contains("runtime.lock"), "{s}");
        assert!(s.contains("denied"), "{s}");
        assert!(std::error::Error::source(&e).is_some());
        assert_eq!(e.protocol_code(), ErrorCode::DecodeError);
    }

    #[test]
    fn io_error_without_path_renders() {
        let e = RuntimeError::io_bare("bind", io::Error::other("boom"));
        assert!(e.to_string().contains("bind"));
    }

    /// E4 的错误消息必须给出**下一步动作**（不得只说"失败"）。
    #[test]
    fn lock_held_socket_not_ready_is_actionable() {
        let e = RuntimeError::LockHeldSocketNotReady {
            waited_ms: 3000,
            lock: PathBuf::from("/tmp/.soxbot/runtime.lock"),
            socket: PathBuf::from("/tmp/.soxbot/runtime.sock"),
        };
        let s = e.to_string();
        assert!(s.contains("3000ms"), "{s}");
        assert!(s.contains("runtime status"), "{s}");
        assert!(s.contains("不接管"), "{s}");
    }

    #[test]
    fn stale_lock_is_local_warning_not_online_code() {
        let e = RuntimeError::StaleLockTakenOver {
            lock: PathBuf::from("/tmp/.soxbot/runtime.lock"),
        };
        assert!(e.to_string().contains("stale lock"));
        assert_eq!(e.protocol_code(), ErrorCode::DecodeError);
        assert!(std::error::Error::source(&e).is_none());
    }

    #[test]
    fn protocol_variant_preserves_code() {
        let e = RuntimeError::Protocol {
            code: ErrorCode::ProtocolVersionMismatch,
            detail: "client=2.0 server=1.0".into(),
        };
        assert_eq!(e.protocol_code(), ErrorCode::ProtocolVersionMismatch);
        assert!(e.to_string().contains("PROTOCOL_VERSION_MISMATCH"));
        assert!(!e.to_string().is_empty());
    }

    #[test]
    fn config_error_display() {
        let e = RuntimeError::config("max_concurrent_runs 必须 ≥ 1");
        assert!(e.to_string().contains("max_concurrent_runs"));
    }
}
