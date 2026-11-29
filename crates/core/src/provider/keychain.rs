//! keychain 凭据源（#100 后 M1b 批 C T3，Issue #101）：macOS keychain provider。
//!
//! 设计裁定（#101 S4 定稿）：
//! - **C-1 解析顺序终局**：`$NAME` 引用解析 **ENV > keychain**（M1a 语义不回退）；
//!   cli-surface §8 措辞=「存储引导优先 keychain；解析顺序 ENV > keychain」。
//! - **F4/R13 值域白名单**：`service`/`account` 限 `[A-Za-z0-9._-]{1,128}`（同 artifact
//!   段值口径）；密钥值本身不进日志（R13 脱敏沿用）。
//! - **fail-loud**：keychain 不可用（锁定/IO）⇒ 显式错误（不静默回退为缺凭据）；
//!   条目缺失 ⇒ `Ok(None)`（回退链语义）。
//! - 实现：macOS `security` CLI 封装（零新依赖；无 shell、直传 args）。

use std::collections::HashMap;
use std::process::Command;
use std::sync::Mutex;

use crate::i18n::{Key, Lang};

/// keychain 错误（fail-loud 面）。
///
/// # Epic #169 T4：`Display` → `message(lang)`
///
/// 旧实现的 `Display` 直接写中文，于是它在 `ProviderError::Keychain { detail }` 里被预拼后
/// 无法再翻译。现在载荷与模板分开（同 `ThemeError` / `InitError` 判例），`Display` 作为
/// zh 面无参形态保留（不打断既有调用点）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeychainError {
    /// 条目不存在（delete/显式 get 语义面）。
    NotFound,
    /// security CLI 失败（锁定/权限/IO——原样带 stderr 摘要）。
    Security(SecurityFailure),
    /// F4 值域白名单违规。
    ValueDomain(ValueDomainError),
}

/// `security` CLI 失败的 3 类形态（旧实现把子命令名与退出码预拼进 `String`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecurityFailure {
    /// `security` 无法启动（`{}` = 底层 `io::Error` 的 reason，原样）。
    Spawn(String),
    /// 子命令非零退出（子命令名 + 退出码 + stderr 摘要，均原样）。
    Exit {
        subcommand: String,
        code: i32,
        stderr: String,
    },
    /// 被信号终止（无退出码）。
    Signaled,
}

/// 值域白名单违规的 3 类语义（旧实现把前缀与原因预拼成一个 `String`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValueDomainError {
    /// `service`/`account` 含非法字符或超长（`{}` = 字段名，原样）。
    Charset { field: String },
    /// 密码为空。
    EmptyPassword,
    /// 密码以 `-` 开头（`security` CLI 位置参数歧义）。
    LeadingDash,
}

impl KeychainError {
    /// 按语言渲染（**唯一渲染入口**）。
    #[must_use]
    pub fn message(&self, lang: Lang) -> String {
        match self {
            KeychainError::NotFound => Key::KcErrNotFound.get(lang).to_string(),
            KeychainError::Security(f) => Key::KcErrPrefix.render(lang, &[&f.message(lang)]),
            KeychainError::ValueDomain(v) => {
                Key::KcErrValuePrefix.render(lang, &[&v.message(lang)])
            }
        }
    }
}

impl SecurityFailure {
    /// 按语言渲染（**唯一渲染入口**）。
    #[must_use]
    pub fn message(&self, lang: Lang) -> String {
        match self {
            SecurityFailure::Spawn(why) => Key::KcErrSpawn.render(lang, &[why]),
            SecurityFailure::Exit {
                subcommand,
                code,
                stderr,
            } => Key::KcErrCommand.render(lang, &[subcommand, &code.to_string(), stderr]),
            SecurityFailure::Signaled => Key::KcErrSignaled.get(lang).to_string(),
        }
    }
}

impl ValueDomainError {
    /// 按语言渲染（**唯一渲染入口**）。
    #[must_use]
    pub fn message(&self, lang: Lang) -> String {
        match self {
            ValueDomainError::Charset { field } => Key::KcErrCharset.render(lang, &[field]),
            ValueDomainError::EmptyPassword => Key::KcErrEmptyPassword.get(lang).to_string(),
            ValueDomainError::LeadingDash => Key::KcErrLeadingDash.get(lang).to_string(),
        }
    }
}

impl std::fmt::Display for KeychainError {
    /// zh 面（无参形态；同 `ThemeError` / `InitError` 判例）。
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message(Lang::Zh))
    }
}

impl std::error::Error for KeychainError {}

/// 凭据存取 trait（AC-2：存→读→删闭环）。
pub trait CredentialStore: Send + Sync {
    /// 读取（None = 条目缺失——回退链语义）；Err = 存储不可用（fail-loud）。
    fn get(&self, service: &str, account: &str) -> Result<Option<String>, KeychainError>;
    /// 写入/更新。
    fn set(&self, service: &str, account: &str, password: &str) -> Result<(), KeychainError>;
    /// 删除（缺失 ⇒ Err NotFound——显式语义）。
    fn delete(&self, service: &str, account: &str) -> Result<(), KeychainError>;
}

/// 默认 service 名（models.json `$NAME` 回退查找用；C-1 同名解析）。
pub const SERVICE_DEFAULT: &str = "soxbot";

/// F4 值域预检（#107-T6 斜杠凭据面：set/delete 前置回显；store 侧仍复验——双保险）。
#[must_use]
pub fn valid_credential_part(part: &str) -> bool {
    !part.is_empty()
        && part.len() <= 128
        && part
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// F4 值域白名单：`[A-Za-z0-9._-]{1,128}`（同 artifact 段值口径）。
fn check_value_domain(kind: &str, part: &str) -> Result<(), KeychainError> {
    let ok = valid_credential_part(part);
    if ok {
        Ok(())
    } else {
        Err(KeychainError::ValueDomain(ValueDomainError::Charset {
            field: kind.to_string(),
        }))
    }
}

/// 内存实现（测试/无 macOS 环境）。
#[derive(Default)]
pub struct MemoryKeychain {
    map: Mutex<HashMap<(String, String), String>>,
}

impl MemoryKeychain {
    pub fn new() -> Self {
        Self::default()
    }
}

impl CredentialStore for MemoryKeychain {
    fn get(&self, service: &str, account: &str) -> Result<Option<String>, KeychainError> {
        check_value_domain("service", service)?;
        check_value_domain("account", account)?;
        Ok(self
            .map
            .lock()
            .expect("keychain 锁")
            .get(&(service.to_string(), account.to_string()))
            .cloned())
    }

    fn set(&self, service: &str, account: &str, password: &str) -> Result<(), KeychainError> {
        check_value_domain("service", service)?;
        check_value_domain("account", account)?;
        if password.is_empty() {
            return Err(KeychainError::ValueDomain(ValueDomainError::EmptyPassword));
        }
        self.map.lock().expect("keychain 锁").insert(
            (service.to_string(), account.to_string()),
            password.to_string(),
        );
        Ok(())
    }

    fn delete(&self, service: &str, account: &str) -> Result<(), KeychainError> {
        check_value_domain("service", service)?;
        check_value_domain("account", account)?;
        self.map
            .lock()
            .expect("keychain 锁")
            .remove(&(service.to_string(), account.to_string()))
            .map(|_| ())
            .ok_or(KeychainError::NotFound)
    }
}

/// macOS keychain（`security` CLI 封装；真机门禁）。
pub struct MacKeychain;

impl MacKeychain {
    fn run(args: &[&str]) -> Result<std::process::Output, KeychainError> {
        Command::new("security")
            .args(args)
            .output()
            .map_err(|e| KeychainError::Security(SecurityFailure::Spawn(e.to_string())))
    }
}

impl CredentialStore for MacKeychain {
    fn get(&self, service: &str, account: &str) -> Result<Option<String>, KeychainError> {
        check_value_domain("service", service)?;
        check_value_domain("account", account)?;
        let out = Self::run(&["find-generic-password", "-s", service, "-a", account, "-w"])?;
        match out.status.code() {
            Some(0) => {
                let pw = String::from_utf8_lossy(&out.stdout).trim_end().to_string();
                Ok(Some(pw))
            }
            // 44 = item not found（security CLI 约定）；45/51 等 = 锁定/交互受限 ⇒ fail-loud。
            Some(44) => Ok(None),
            Some(c) => Err(KeychainError::Security(SecurityFailure::Exit {
                subcommand: "find-generic-password".into(),
                code: c,
                stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
            })),
            None => Err(KeychainError::Security(SecurityFailure::Signaled)),
        }
    }

    fn set(&self, service: &str, account: &str, password: &str) -> Result<(), KeychainError> {
        check_value_domain("service", service)?;
        check_value_domain("account", account)?;
        if password.is_empty() {
            return Err(KeychainError::ValueDomain(ValueDomainError::EmptyPassword));
        }
        if password.starts_with('-') {
            // security CLI 以位置参数吃 `-w` 值，前导连字符有歧义——显式拒绝（文档化限制）。
            return Err(KeychainError::ValueDomain(ValueDomainError::LeadingDash));
        }
        let out = Self::run(&[
            "add-generic-password",
            "-U",
            "-s",
            service,
            "-a",
            account,
            "-w",
            password,
        ])?;
        match out.status.code() {
            Some(0) => Ok(()),
            Some(c) => Err(KeychainError::Security(SecurityFailure::Exit {
                subcommand: "add-generic-password".into(),
                code: c,
                stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
            })),
            None => Err(KeychainError::Security(SecurityFailure::Signaled)),
        }
    }

    fn delete(&self, service: &str, account: &str) -> Result<(), KeychainError> {
        check_value_domain("service", service)?;
        check_value_domain("account", account)?;
        let out = Self::run(&["delete-generic-password", "-s", service, "-a", account])?;
        match out.status.code() {
            Some(0) => Ok(()),
            Some(44) => Err(KeychainError::NotFound),
            Some(c) => Err(KeychainError::Security(SecurityFailure::Exit {
                subcommand: "delete-generic-password".into(),
                code: c,
                stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
            })),
            None => Err(KeychainError::Security(SecurityFailure::Signaled)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-C2-1（#101 AC-2）：存→读→删闭环 + 更新语义 + 删除缺失 fail-loud。
    #[test]
    fn tc_c2_1_memory_roundtrip() {
        let kc = MemoryKeychain::new();
        assert_eq!(kc.get("soxbot", "K").unwrap(), None);
        kc.set("soxbot", "K", "v1").unwrap();
        assert_eq!(kc.get("soxbot", "K").unwrap(), Some("v1".into()));
        kc.set("soxbot", "K", "v2").unwrap(); // 更新
        assert_eq!(kc.get("soxbot", "K").unwrap(), Some("v2".into()));
        kc.delete("soxbot", "K").unwrap();
        assert_eq!(kc.get("soxbot", "K").unwrap(), None);
        let e = kc.delete("soxbot", "K").unwrap_err();
        assert!(matches!(e, KeychainError::NotFound));
    }

    /// F4 值域白名单逐格（同 artifact 段值口径）。
    #[test]
    fn tc_c2_1_value_domain() {
        let kc = MemoryKeychain::new();
        for bad in ["", "sox bot", "a/b", "a;b", "$(x)", &"x".repeat(129)] {
            assert!(kc.set(bad, "a", "v").is_err(), "service「{bad}」必须被拒");
            assert!(
                kc.set("soxbot", bad, "v").is_err(),
                "account「{bad}」必须被拒"
            );
        }
        assert!(kc.set("soxbot.v1", "API_KEY_X-y.z", "pw").is_ok());
        assert!(kc.set("soxbot", "a", "").is_err(), "空密码必须被拒");
    }

    /// 真机 keychain 门禁（`-- --ignored tc_c2_1_mac` 显式执行；macOS 真机）。
    /// T7 补盖：Mac `get` NotFound 路径**实跑**（随机服务名 ⇒ security 退出码 44 ⇒ Ok(None)；
    /// 零写入——find-generic-password 只读，故无需 #[ignore]；非 macOS 跳过）。
    #[test]
    #[cfg(target_os = "macos")]
    fn tc_c2_2_mac_get_notfound_reads_only() {
        use crate::provider::keychain::{CredentialStore, MacKeychain};
        let svc = format!("soxbot-cov-probe-{}", std::process::id());
        let k = MacKeychain;
        let got = k.get(&svc, "acc").expect("NotFound 必须映射 Ok(None)");
        assert!(got.is_none(), "不存在的条目 ⇒ None");
    }

    /// 真机 keychain 门禁（`-- --ignored tc_c2_1_mac` 显式执行；macOS 真机）。
    #[test]
    #[ignore = "真机门禁：写真实用户 keychain（唯一测试条目，跑后清理）"]
    #[cfg(target_os = "macos")]
    fn tc_c2_1_mac_keychain_real() {
        let kc = MacKeychain;
        let service = "soxbot-selftest";
        let account = format!("tc-c2-1-{}", std::process::id());
        let _ = kc.delete(service, &account); // 残留清理
        kc.set(service, &account, "pw-secret-123").unwrap();
        assert_eq!(
            kc.get(service, &account).unwrap(),
            Some("pw-secret-123".into())
        );
        kc.set(service, &account, "pw-updated").unwrap(); // -U 更新
        assert_eq!(
            kc.get(service, &account).unwrap(),
            Some("pw-updated".into())
        );
        kc.delete(service, &account).unwrap();
        assert_eq!(kc.get(service, &account).unwrap(), None);
        assert!(matches!(
            kc.delete(service, &account).unwrap_err(),
            KeychainError::NotFound
        ));
    }

    /// 覆盖加固（#197 发布门 T5 缓冲）：错误渲染面——三枚 enum 全变体 × 三语。
    /// 载荷与模板分离（Epic #169 T4 判例），渲染不触真实 keychain。
    #[test]
    fn keychain_error_message_all_variants_all_langs() {
        let all = [
            KeychainError::NotFound,
            KeychainError::Security(SecurityFailure::Spawn("io boom".into())),
            KeychainError::Security(SecurityFailure::Exit {
                subcommand: "find-generic-password".into(),
                code: 51,
                stderr: "locked".into(),
            }),
            KeychainError::Security(SecurityFailure::Signaled),
            KeychainError::ValueDomain(ValueDomainError::Charset {
                field: "service".into(),
            }),
            KeychainError::ValueDomain(ValueDomainError::EmptyPassword),
            KeychainError::ValueDomain(ValueDomainError::LeadingDash),
        ];
        for e in &all {
            for lang in [Lang::Zh, Lang::En, Lang::Ja] {
                let s = e.message(lang);
                assert!(!s.is_empty(), "{e:?} × {lang:?} 渲染不得为空");
            }
            // Display = zh 面无参形态（判例）。
            assert_eq!(e.to_string(), e.message(Lang::Zh));
        }
        // 措辞钉板（含参数注入位置）：子命令名与退出码必须原样进消息。
        let exit = KeychainError::Security(SecurityFailure::Exit {
            subcommand: "add-generic-password".into(),
            code: 45,
            stderr: "interaction not allowed".into(),
        });
        let zh = exit.message(Lang::Zh);
        assert!(zh.contains("add-generic-password") && zh.contains("45"));
        let en = exit.message(Lang::En);
        assert!(en.contains("interaction not allowed"));
    }

    /// 覆盖加固（#197 发布门 T5 缓冲）：`valid_credential_part` 值域边界逐格。
    #[test]
    fn valid_credential_part_boundaries() {
        assert!(valid_credential_part("a"));
        assert!(valid_credential_part(&"x".repeat(128))); // 上界含
        assert!(!valid_credential_part(&"x".repeat(129))); // 上界外
        assert!(!valid_credential_part("")); // 空
        assert!(valid_credential_part("A9._-"));
        assert!(!valid_credential_part("a b")); // 空格
        assert!(!valid_credential_part("一")); // 非 ASCII
    }

    /// 覆盖加固（#197 发布门 T5 缓冲）：Mac 侧 set 的值域前置守卫——
    /// 空 / 前导 `-` / 非法字符都在触 `security` CLI **之前**拒绝（零系统调用）。
    #[test]
    #[cfg(target_os = "macos")]
    fn mac_set_value_domain_guards_reject_before_cli() {
        let k = MacKeychain;
        assert!(matches!(
            k.set("soxbot", "cov-guard", "").unwrap_err(),
            KeychainError::ValueDomain(ValueDomainError::EmptyPassword)
        ));
        assert!(matches!(
            k.set("soxbot", "cov-guard", "-dash").unwrap_err(),
            KeychainError::ValueDomain(ValueDomainError::LeadingDash)
        ));
        assert!(matches!(
            k.set("bad svc", "cov-guard", "v").unwrap_err(),
            KeychainError::ValueDomain(ValueDomainError::Charset { .. })
        ));
        assert!(matches!(
            k.get("bad svc", "cov-guard").unwrap_err(),
            KeychainError::ValueDomain(ValueDomainError::Charset { .. })
        ));
        assert!(matches!(
            k.delete("soxbot", "bad/account").unwrap_err(),
            KeychainError::ValueDomain(ValueDomainError::Charset { .. })
        ));
    }
}
