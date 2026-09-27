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

/// keychain 错误（fail-loud 面）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeychainError {
    /// 条目不存在（delete/显式 get 语义面）。
    NotFound,
    /// security CLI 失败（锁定/权限/IO——原样带 stderr 摘要）。
    Security(String),
    /// F4 值域白名单违规。
    ValueDomain(String),
}

impl std::fmt::Display for KeychainError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => write!(f, "keychain 条目不存在"),
            Self::Security(d) => write!(f, "keychain 操作失败（fail-loud）：{d}"),
            Self::ValueDomain(d) => write!(f, "keychain 值域违规（F4）：{d}"),
        }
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
        Err(KeychainError::ValueDomain(format!(
            "{kind} 含非法字符或超长（限 [A-Za-z0-9._-]{{1,128}}）"
        )))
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
            return Err(KeychainError::ValueDomain("password 不能为空".into()));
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
            .map_err(|e| KeychainError::Security(format!("security CLI 启动失败：{e}")))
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
            Some(c) => Err(KeychainError::Security(format!(
                "find-generic-password 退出码 {c}：{}",
                String::from_utf8_lossy(&out.stderr).trim()
            ))),
            None => Err(KeychainError::Security("security 被信号终止".into())),
        }
    }

    fn set(&self, service: &str, account: &str, password: &str) -> Result<(), KeychainError> {
        check_value_domain("service", service)?;
        check_value_domain("account", account)?;
        if password.is_empty() {
            return Err(KeychainError::ValueDomain("password 不能为空".into()));
        }
        if password.starts_with('-') {
            // security CLI 以位置参数吃 `-w` 值，前导连字符有歧义——显式拒绝（文档化限制）。
            return Err(KeychainError::ValueDomain(
                "password 不得以 '-' 开头（security CLI 限制）".into(),
            ));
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
            Some(c) => Err(KeychainError::Security(format!(
                "add-generic-password 退出码 {c}：{}",
                String::from_utf8_lossy(&out.stderr).trim()
            ))),
            None => Err(KeychainError::Security("security 被信号终止".into())),
        }
    }

    fn delete(&self, service: &str, account: &str) -> Result<(), KeychainError> {
        check_value_domain("service", service)?;
        check_value_domain("account", account)?;
        let out = Self::run(&["delete-generic-password", "-s", service, "-a", account])?;
        match out.status.code() {
            Some(0) => Ok(()),
            Some(44) => Err(KeychainError::NotFound),
            Some(c) => Err(KeychainError::Security(format!(
                "delete-generic-password 退出码 {c}：{}",
                String::from_utf8_lossy(&out.stderr).trim()
            ))),
            None => Err(KeychainError::Security("security 被信号终止".into())),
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
}
