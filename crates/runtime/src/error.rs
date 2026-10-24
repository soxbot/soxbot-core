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

/// 运行时**警告**（非错误：不阻断流程，但**必须可见**——ADR-018「不静默」）。
///
/// # 为什么必须结构化（Epic #169 T4-B）
///
/// 旧形态是 `Vec<String>`：句子在**产出点**（`pi_migrate` / `Config::from_json_with_warnings`）
/// 就被铸成中文 ⇒ 消费点（`main.rs` 的两处 `警告：{w}`）只能原样透传，`lang=en` 时
/// 必然产出「英文前缀 + 中文正文」的半翻译（§23.2 明禁）。
///
/// 现在载荷与模板**分开**：变体只持有**原样 token**（provider 名 / 配置键名），
/// 取词与拼装统一走 [`RuntimeWarning::message`]。与 `provider::Notice`、
/// `ArgsError::Invalid(Key, Vec<String>)` 同款判例（台账 §23.1）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeWarning {
    /// pi 迁移：`providers` 为空（doctor 将报 ✘）。
    PiProvidersEmpty,
    /// pi 迁移：apiKey 非 `$ENV` 引用 ⇒ 跳过（不搬密钥；载荷 = provider 名，原样）。
    PiApiKeySkipped {
        /// provider 名（原样，不译）。
        provider: String,
    },
    /// pi 迁移：baseUrl 剥 `/v1` 尾（载荷 = provider 名，原样）。
    PiBaseUrlStripped {
        /// provider 名（原样，不译）。
        provider: String,
    },
    /// pi 迁移：pi 专有段（compat/input）已丢弃（载荷 = provider 名，原样）。
    PiCompatDropped {
        /// provider 名（原样，不译）。
        provider: String,
    },
    /// config.json 含未知顶层键——容忍不拒启（前向兼容，载荷 = 键名，原样）。
    ConfigUnknownKey {
        /// 未知键名（原样，不译）。
        key: String,
    },
}

impl RuntimeWarning {
    /// 文案键（**单一真源**：`message` 与扫描门禁共用）。
    #[must_use]
    pub fn key(&self) -> soxbot_core::i18n::Key {
        use soxbot_core::i18n::Key;
        match self {
            Self::PiProvidersEmpty => Key::PiWarnProvidersEmpty,
            Self::PiApiKeySkipped { .. } => Key::PiWarnApiKeySkipped,
            Self::PiBaseUrlStripped { .. } => Key::PiWarnBaseUrlStripped,
            Self::PiCompatDropped { .. } => Key::PiWarnCompatDropped,
            Self::ConfigUnknownKey { .. } => Key::CfgWarnUnknownKey,
        }
    }

    /// 载荷（**原样 token**，顺序与模板占位符一致）。
    #[must_use]
    pub fn args(&self) -> Vec<&str> {
        match self {
            Self::PiProvidersEmpty => Vec::new(),
            Self::PiApiKeySkipped { provider }
            | Self::PiBaseUrlStripped { provider }
            | Self::PiCompatDropped { provider } => vec![provider.as_str()],
            Self::ConfigUnknownKey { key } => vec![key.as_str()],
        }
    }

    /// 按语言渲染（**唯一渲染入口**）。
    #[must_use]
    pub fn message(&self, lang: soxbot_core::i18n::Lang) -> String {
        self.key().render(lang, &self.args())
    }

    /// 按语言渲染**带前缀的完整警告行**（`警告：…` / `warning: …`）。
    ///
    /// ★ 消费点（CLI 的 `eprintln!`）只准用本方法，不得自己拼前缀：
    ///   旧形态 `eprintln!("警告：{w}")` 把前缀写死在**中文**里 —— 正文可译、
    ///   前缀不可译，正是 §23.2 的半翻译。前缀与正文必须同源取词。
    #[must_use]
    pub fn render_line(&self, lang: soxbot_core::i18n::Lang) -> String {
        soxbot_core::i18n::Key::WarnPrefix.render(lang, &[&self.message(lang)])
    }
}

/// 按语言渲染一组警告（**唯一批量入口**；消费点不得自行拼前缀，见 §23.2）。
#[must_use]
pub fn render_warnings(warnings: &[RuntimeWarning], lang: soxbot_core::i18n::Lang) -> Vec<String> {
    warnings.iter().map(|w| w.message(lang)).collect()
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

    /// #169 T4-B：`RuntimeWarning` 的每个变体三语可取词，且 **en 面不含 CJK**。
    ///
    /// # 本条为什么必须存在
    ///
    /// 旧形态 `Vec<String>` 在**产出点**就铸成中文，消费点只能原样透传 ⇒
    /// `lang=en` 时必然「英文前缀 + 中文正文」（§23.2 半翻译）。结构化之后，
    /// 若新增变体时把半句中文写进模板/载荷，本条当场变红。
    ///
    /// ★ 变异验证：把任一 `en` 面写成中文 ⇒ 本条红并点出变体名。
    #[test]
    fn t4b_every_runtime_warning_renders_cjk_free_english() {
        let all = [
            RuntimeWarning::PiProvidersEmpty,
            RuntimeWarning::PiApiKeySkipped {
                provider: "p".into(),
            },
            RuntimeWarning::PiBaseUrlStripped {
                provider: "p".into(),
            },
            RuntimeWarning::PiCompatDropped {
                provider: "p".into(),
            },
            RuntimeWarning::ConfigUnknownKey {
                key: "futureSection".into(),
            },
        ];
        for w in &all {
            for lang in soxbot_core::i18n::Lang::ALL {
                let text = w.message(lang);
                assert!(!text.is_empty(), "{w:?} 在 {lang} 面为空");
            }
            let en = w.message(soxbot_core::i18n::Lang::En);
            assert!(
                !en.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                "en 面不得含汉字（半翻译）：{w:?} ⇒ {en}"
            );
            // 载荷原样出现在三语渲染里（不译）。
            for arg in w.args() {
                assert!(
                    en.contains(arg),
                    "{w:?} 的载荷 {arg} 未原样出现：{en}"
                );
            }
        }
    }

    /// #169 T4-B：`render_warnings` 批量入口按语言渲染（消费点不得自行拼前缀）。
    #[test]
    fn t4b_render_warnings_batch_follows_lang() {
        let ws = [
            RuntimeWarning::PiProvidersEmpty,
            RuntimeWarning::ConfigUnknownKey { key: "x".into() },
        ];
        let en = render_warnings(&ws, soxbot_core::i18n::Lang::En);
        assert_eq!(en.len(), 2);
        assert!(en[0].contains("empty"), "{en:?}");
        assert!(en[1].contains("unknown"), "{en:?}");
        let zh = render_warnings(&ws, soxbot_core::i18n::Lang::Zh);
        assert!(zh[0].contains("为空"), "{zh:?}");
        assert!(zh[1].contains("未知"), "{zh:?}");
    }
}
