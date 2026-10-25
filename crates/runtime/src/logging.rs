//! 结构化日志（T2 / Issue #74）。
//!
//! 判据（Epic #3 §4.13 + TC-F11-5）：
//! * 格式：**JSON Lines**，每行一个对象：`ts` / `level` / `component` / `event` / 字段。
//! * 位置：`<log_dir>/runtime-<runtime_id>.jsonl`。
//! * **脱敏（红线）**：凭据/令牌/环境变量值**一律不入日志**；工具参数中的疑似密钥按模式掩码。
//! * 级别：`error` / `warn` / `info`（默认）/ `debug`。

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Value, json};

use crate::config::LogLevel;
use crate::error::{IoOp, RuntimeError};

/// 脱敏后的占位符。
pub const MASK: &str = "***";

/// **敏感键名**（大小写不敏感；JSON 对象里命中即整体掩码）。
///
/// 这是**第一道防线**（按键名）；[`redact`] 的模式掩码是**第二道**（按值形态）。
const SENSITIVE_KEYS: [&str; 6] = [
    "api_key",
    "apikey",
    "token",
    "secret",
    "password",
    "authorization",
];

/// 键名是否敏感（大小写不敏感、忽略 `-`/`_` 差异）。
#[must_use]
pub fn is_sensitive_key(key: &str) -> bool {
    let norm: String = key
        .chars()
        .filter(|c| *c != '-' && *c != '_')
        .flat_map(char::to_lowercase)
        .collect();
    SENSITIVE_KEYS.iter().any(|k| *k == norm)
}

/// 按 §4.13 的模式掩码**疑似密钥**（无 `regex` 依赖，手写扫描）。
///
/// 覆盖（按行内出现顺序逐个替换）：
/// 1. `sk-` 前缀令牌（OpenAI 风格）：`sk-` 后 ≥6 个 `[A-Za-z0-9_-]`；
/// 2. `Bearer <token>`；
/// 3. 键值对：键 ∈ {`api_key`,`apiKey`,`token`,`secret`,`password`,`authorization`}（大小写不敏感），
///    值为引号串或 `=`/`:` 后的非空白串；
/// 4. 已知平台前缀：`ghp_` / `github_pat_` / `xoxb-` / `xoxp-` / `AKIA`（AWS）。
///
/// 未知形态**不保证**被掩码（§4.13 说的是"按模式"）；因此**上游不得把凭据放进日志字段**——
/// 本函数是第二道防线（第一道 = 调用方不给）。
#[must_use]
pub fn redact(input: &str) -> String {
    let mut out = input.to_string();
    // 1) sk- 令牌
    out = mask_prefix_tokens(&out, "sk-", 6);
    // 4) 已知平台前缀
    for p in ["ghp_", "github_pat_", "xoxb-", "xoxp-", "AKIA"] {
        out = mask_prefix_tokens(&out, p, 8);
    }
    // 2) Bearer <token>
    out = mask_bearer(&out);
    // 3) 键值对
    for k in [
        "api_key",
        "apiKey",
        "API_KEY",
        "token",
        "secret",
        "password",
        "authorization",
    ] {
        out = mask_kv(&out, k);
    }
    out
}

/// 把 `prefix + ≥min 整词字符` 的令牌替换为 `prefix***`。
fn mask_prefix_tokens(input: &str, prefix: &str, min: usize) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let plen = prefix.len();
    let pb = prefix.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i..].starts_with(pb) {
            // 令牌字符集（字母/数字/_/-）。
            let mut j = i + plen;
            while j < bytes.len() {
                let b = bytes[j];
                if b.is_ascii_alphanumeric() || b == b'_' || b == b'-' {
                    j += 1;
                } else {
                    break;
                }
            }
            if j - (i + plen) >= min {
                out.push_str(prefix);
                out.push_str(MASK);
                i = j;
                continue;
            }
        }
        // 逐字符复制（按 char 边界）。
        let ch_len = input[i..].chars().next().map_or(1, char::len_utf8);
        out.push_str(&input[i..i + ch_len]);
        i += ch_len;
    }
    out
}

/// 掩码 `Bearer <token>`（token 为非空白串；保留其余内容）。
fn mask_bearer(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let lower = input.to_ascii_lowercase();
    let needle = "bearer ";
    let mut i = 0;
    while let Some(rel) = lower[i..].find(needle) {
        let start = i + rel;
        let vstart = start + needle.len();
        out.push_str(&input[i..vstart]);
        let after = &input[vstart..];
        let vlen = after.find(char::is_whitespace).unwrap_or(after.len());
        out.push_str(MASK);
        i = vstart + vlen;
    }
    out.push_str(&input[i..]);
    out
}

/// 掩码 `<key> = 值` / `<key>: 值` / `<key>="值"`（大小写不敏感匹配键名，键名须整词）。
fn mask_kv(input: &str, key: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let lower = input.to_ascii_lowercase();
    let needle = key.to_ascii_lowercase();
    let bytes = input.as_bytes();
    let lower_bytes = lower.as_bytes();
    let nb = needle.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if lower_bytes[i..].starts_with(nb) {
            // 键名整词：前一个字符不是 [A-Za-z0-9_]。
            let prev_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric() && bytes[i - 1] != b'_';
            let after = i + nb.len();
            // 后随 `=` / `:` / 引号（允许中间空白）。
            let mut j = after;
            while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
                j += 1;
            }
            // ★分隔符只认 `=` / `:`（不认引号）：JSON 形态 `"api_key":"v"` 的键后是引号，
            //   若把引号当分隔符会把整段 JSON 掩花。JSON 场景由 `redact_value`（按键名）负责。
            let sep = bytes.get(j).copied();
            let next_ok = matches!(sep, Some(b'=') | Some(b':'));
            if prev_ok && next_ok {
                // 复制键名与分隔段。
                out.push_str(&input[i..=j]);
                match sep.expect("next_ok 已保证存在") {
                    q @ (b'"' | b'\'') => {
                        // 引号串：值到下一个同类引号。
                        let qchar = q as char;
                        let close = input[j + 1..]
                            .find(qchar)
                            .map_or(input.len(), |x| j + 1 + x);
                        out.push_str(MASK);
                        if close < input.len() {
                            out.push(qchar);
                        }
                        i = close + usize::from(close < input.len());
                        continue;
                    }
                    _ => {
                        // 裸值：先跳过空白（空白原样保留），再取非空白段。
                        let after_sep = &input[j + 1..];
                        let ws = after_sep.len() - after_sep.trim_start().len();
                        let vstart = j + 1 + ws;
                        // scheme 词（Bearer/Basic）不是秘密 ⇒ 不掩码（否则「Authorization: Bearer <tok>」
                        // 会被 kv 二次掩成不可读形态）。
                        // ★空白必须原样复制（否则「Authorization: Bearer」变成「Authorization:Bearer」）。
                        out.push_str(&input[j + 1..vstart]);
                        let after = &input[vstart..];
                        let vlen = after.find(char::is_whitespace).unwrap_or(after.len());
                        let value = &after[..vlen];
                        if value.eq_ignore_ascii_case("bearer")
                            || value.eq_ignore_ascii_case("basic")
                        {
                            out.push_str(value);
                        } else if let Some(q) =
                            value.chars().next().filter(|c| *c == '"' || *c == '\'')
                        {
                            // 值本身带引号（如 token="abcd"）⇒ 掩到闭引号。
                            let close = value[1..].find(q).map_or(value.len(), |x| 1 + x);
                            out.push(q);
                            out.push_str(MASK);
                            if close < value.len() {
                                out.push(q);
                            }
                        } else {
                            out.push_str(MASK);
                        }
                        i = vstart + vlen;
                        continue;
                    }
                }
            }
        }
        // 逐字符复制（保持 char 边界）。
        let step = input[i..].chars().next().map_or(1, char::len_utf8);
        for c in input[i..i + step].chars() {
            out.push(c);
        }
        i += step;
    }
    out
}

/// JSONL 日志器（线程安全；**Drop 即关闭**）。
#[derive(Debug)]
pub struct Logger {
    file: Mutex<Option<File>>,
    path: PathBuf,
    level: LogLevel,
    runtime_id: String,
}

impl Logger {
    /// 创建日志器（目录不存在则创建；追加写）。
    ///
    /// # Errors
    /// 目录创建 / 文件打开失败 ⇒ [`RuntimeError::Io`]。
    pub fn new(log_dir: &Path, runtime_id: &str, level: LogLevel) -> Result<Self, RuntimeError> {
        std::fs::create_dir_all(log_dir)
            .map_err(|e| RuntimeError::io(IoOp::CreateLogDir, log_dir, e))?;
        let path = log_dir.join(format!("runtime-{runtime_id}.jsonl"));
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|e| RuntimeError::io(IoOp::OpenLogFile, &path, e))?;
        Ok(Self {
            file: Mutex::new(Some(file)),
            path,
            level,
            runtime_id: runtime_id.to_string(),
        })
    }

    /// 日志文件路径。
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// runtime_id（文件名的一部分）。
    #[must_use]
    pub fn runtime_id(&self) -> &str {
        &self.runtime_id
    }

    /// 写一条日志（**先脱敏再落盘**；级别低于阈值则丢弃）。
    ///
    /// # Errors
    /// 写盘失败 ⇒ [`RuntimeError::Io`]（不静默：日志写不下去属于必须暴露的故障）。
    pub fn log(
        &self,
        level: LogLevel,
        component: &str,
        event: &str,
        fields: &[(&str, Value)],
    ) -> Result<(), RuntimeError> {
        if (level as u32) < (self.level as u32) {
            return Ok(());
        }
        let mut record = json!({
            "ts": unix_millis(),
            "level": level.as_str(),
            "component": component,
            "event": event,
        });
        if let Some(obj) = record.as_object_mut() {
            for (k, v) in fields {
                // ★第一道防线：键名敏感 ⇒ 整值掩码；否则值走递归脱敏（第二道）。
                if is_sensitive_key(k) {
                    obj.insert((*k).to_string(), Value::String(MASK.to_string()));
                } else {
                    obj.insert((*k).to_string(), redact_value(v));
                }
            }
        }
        let line = record.to_string();
        let mut guard = self
            .file
            .lock()
            .map_err(|_| RuntimeError::io_bare(IoOp::LogLockPoisoned, std::io::Error::other("poisoned")))?;
        if let Some(f) = guard.as_mut() {
            f.write_all(line.as_bytes())
                .and_then(|_| f.write_all(b"\n"))
                .map_err(|e| RuntimeError::io(IoOp::WriteLog, &self.path, e))?;
        }
        Ok(())
    }

    /// `info` 级别便捷方法。
    ///
    /// # Errors
    /// 同 [`Logger::log`]。
    pub fn info(
        &self,
        component: &str,
        event: &str,
        fields: &[(&str, Value)],
    ) -> Result<(), RuntimeError> {
        self.log(LogLevel::Info, component, event, fields)
    }

    /// `warn` 级别便捷方法。
    ///
    /// # Errors
    /// 同 [`Logger::log`]。
    pub fn warn(
        &self,
        component: &str,
        event: &str,
        fields: &[(&str, Value)],
    ) -> Result<(), RuntimeError> {
        self.log(LogLevel::Warn, component, event, fields)
    }

    /// `error` 级别便捷方法。
    ///
    /// # Errors
    /// 同 [`Logger::log`]。
    pub fn error(
        &self,
        component: &str,
        event: &str,
        fields: &[(&str, Value)],
    ) -> Result<(), RuntimeError> {
        self.log(LogLevel::Error, component, event, fields)
    }
}

/// 对 JSON 值做**递归**脱敏（字符串值按 [`redact`]；对象/数组下钻）。
#[must_use]
pub fn redact_value(v: &Value) -> Value {
    match v {
        Value::String(s) => Value::String(redact(s)),
        Value::Array(a) => Value::Array(a.iter().map(redact_value).collect()),
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, val)| {
                    // ★第一道防线：键名敏感 ⇒ 整值掩码（值即使是普通字符串也不入日志）。
                    if is_sensitive_key(k) {
                        (k.clone(), Value::String(MASK.to_string()))
                    } else {
                        (k.clone(), redact_value(val))
                    }
                })
                .collect(),
        ),
        other => other.clone(),
    }
}

/// 毫秒级 Unix 时间戳（`ts` 字段）。
#[must_use]
pub fn unix_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(0))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn redacts_sk_tokens() {
        assert_eq!(redact("key=sk-abc123XYZ_-99 tail"), "key=sk-*** tail");
        assert_eq!(redact("sk-123456"), "sk-***");
        // 不足 6 位不算令牌（避免误伤 `sk-1` 这类短串）。
        assert_eq!(redact("sk-123"), "sk-123");
    }

    #[test]
    fn redacts_bearer_tokens() {
        assert_eq!(
            redact("Authorization: Bearer abc.def ghi"),
            "Authorization: Bearer *** ghi"
        );
        assert_eq!(redact("bearer x1y2z3"), "bearer ***");
    }

    #[test]
    fn redacts_kv_pairs() {
        assert_eq!(redact("api_key=abcd1234"), "api_key=***");
        assert_eq!(redact("apiKey: supersecret"), "apiKey: ***");
        assert_eq!(redact("token=\"abcd\""), "token=\"***\"");
        assert_eq!(redact("password = hunter2"), "password = ***");
        // JSON 形态由 redact_value（按键名递归）负责；字符串级 kv 只匹配 =/: 形态。
        let v = redact_value(&json!({"api_key": "abcd"}));
        assert_eq!(v["api_key"], json!("***"));
    }

    /// 键名必须整词：不得误伤 `monkey` / `tokensmith`。
    #[test]
    fn kv_matching_requires_word_boundaries() {
        assert_eq!(redact("monkey=1234"), "monkey=1234");
        assert_eq!(redact("tokensmith: 1234"), "tokensmith: 1234");
    }

    #[test]
    fn redacts_known_platform_prefixes() {
        assert_eq!(redact("ghp_0123456789abcdef"), "ghp_***");
        assert_eq!(redact("github_pat_0123456789"), "github_pat_***");
        assert_eq!(redact("xoxb-123456789012"), "xoxb-***");
        // ★间接构造（§9.2 教训）：完整字面量会被密钥扫描器当成真实凭据，故拼接产生。
        let fake_aws = format!("AKIA{prefix}{rest}", prefix = "01234567", rest = "89ABCDEF");
        assert_eq!(redact(&fake_aws), "AKIA***");
        assert!(!redact(&fake_aws).contains("0123456789ABCDEF"));
    }

    /// F11-5：注入假密钥 ⇒ 输出中不得出现明文。
    #[test]
    fn tc_f11_5_injected_key_never_appears_in_output() {
        let injected = "sk-JINGYUANFAKEKEY123456";
        let line = format!("provider.request {{\"api_key\":\"{injected}\"}} body");
        let out = redact(&line);
        assert!(!out.contains(injected), "明文泄漏：{out}");
        assert!(out.contains("sk-***"));
    }

    #[test]
    fn redact_value_recurses_into_json() {
        let v = json!({
            "cmd": "curl -H \"Authorization: Bearer abc123\" https://x",
            "nested": { "api_key": "sk-1234567890" },
            "list": ["plain", "sk-9999999999"],
            "n": 5,
        });
        let out = redact_value(&v);
        let s = out.to_string();
        assert!(!s.contains("abc123"), "{s}");
        assert!(!s.contains("sk-1234567890"), "{s}");
        assert!(!s.contains("sk-9999999999"), "{s}");
        assert!(s.contains("plain"));
        assert_eq!(out["n"], json!(5));
    }

    #[test]
    fn logger_writes_jsonl_with_required_fields() {
        let dir = tempfile::tempdir().expect("tempdir");
        let log_dir = dir.path().join("logs");
        let logger = Logger::new(&log_dir, "rid-1", LogLevel::Debug).expect("logger");
        logger
            .info("lifecycle", "daemon.started", &[("pid", json!(42))])
            .expect("写日志");
        logger
            .warn(
                "queue",
                "run.queued",
                &[
                    ("api_key", json!("sk-1234567890")),
                    ("reason", json!("全局许可被占")),
                ],
            )
            .expect("写日志");
        let raw = std::fs::read_to_string(logger.path()).expect("读日志");
        let lines: Vec<&str> = raw.lines().collect();
        assert_eq!(lines.len(), 2);
        let first: Value = serde_json::from_str(lines[0]).expect("每行必须是一个 JSON 对象");
        for key in ["ts", "level", "component", "event"] {
            assert!(first.get(key).is_some(), "§4.13 必需字段缺失：{key}");
        }
        assert_eq!(first["level"], json!("info"));
        assert_eq!(first["component"], json!("lifecycle"));
        assert_eq!(first["event"], json!("daemon.started"));
        assert_eq!(first["pid"], json!(42));
        // 第二条：warn 级别 + api_key 已脱敏（F11-5）。
        let second: Value = serde_json::from_str(lines[1]).expect("JSONL");
        assert_eq!(second["level"], json!("warn"));
        assert_eq!(
            second["api_key"],
            json!("***"),
            "敏感键必须整体掩码（第一道防线）"
        );
        assert!(!raw.contains("sk-1234567890"), "明文不得出现在日志文件");
        assert!(!raw.contains("JINGYUAN"), "任何形迹不得残留");
    }

    #[test]
    fn level_threshold_filters_lower_levels() {
        let dir = tempfile::tempdir().expect("tempdir");
        let logger = Logger::new(dir.path(), "rid-2", LogLevel::Warn).expect("logger");
        logger.info("c", "e", &[]).expect("info 被过滤（不报错）");
        logger.error("c", "e2", &[]).expect("error 应写入");
        let raw = std::fs::read_to_string(logger.path()).expect("读日志");
        assert_eq!(raw.lines().count(), 1);
        assert!(raw.contains("\"error\""));
    }

    #[test]
    fn filename_follows_spec() {
        let dir = tempfile::tempdir().expect("tempdir");
        let logger = Logger::new(dir.path(), "abc123", LogLevel::Info).expect("logger");
        assert_eq!(
            logger.path(),
            dir.path().join("runtime-abc123.jsonl"),
            "§4.13：runtime-<runtime_id>.jsonl"
        );
        assert_eq!(logger.runtime_id(), "abc123");
    }
}
