//! 全局 panic hook：把 panic 载荷落盘到 `<soxbot_home>/panics/panics.log`。
//!
//! **为什么需要**：Rust 默认 panic hook 只往 stderr 写一行。TUI 运行在备用屏
//! 时 stderr 不可见；进程退出恢复主屏后，panic 文本已被清掉——业主实测
//! 「现场看不到报错、退出后 resume 才见」正是这条链路。落盘后，下次启动 /
//! `/logs` 能查到真实位置（文件 / 行号 / 线程），不必靠猜。
//!
//! **诚实边界**：
//! - 只追加写一行 JSON（`ts_ms` / `thread` / `location` / `payload`），
//!   不进会话 journal——panic 发生在任意线程、可能发生在会话未打开时，
//!   强行写 journal 会引入第二个失败点。现场回显仍走各面已有的
//!   `catch_unwind` 兜底（`guardian_run::contain_panic`），本模块只负责
//!   「事后可查」。
//! - 写盘失败（目录不可写等）静默吞掉：panic hook 本身绝不能二次 panic。
//! - 不掩码凭据：载荷取自 `PanicHookInfo::payload()`，不含环境变量 / 配置值。
//!   位置取自 `location()`（源码文件与行号），不含用户数据。

use std::io::Write;
use std::path::PathBuf;

/// panic 日志的落盘路径：`<soxbot_home>/panics/panics.log`。
///
/// `SOXBOT_HOME` 优先；未设 ⇒ `$HOME/.soxbot`；两者皆无 ⇒ `None`
/// （hook 退化为只写 stderr，不落盘也不 panic）。
#[must_use]
pub fn panic_log_path() -> Option<PathBuf> {
    panic_log_path_from(
        std::env::var_os("SOXBOT_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

/// 纯解析版（测试入口，不读环境变量）：`SOXBOT_HOME` 优先于 `HOME`，
/// 空串按未设处理；两者皆无/皆空 ⇒ `None`。
#[must_use]
pub fn panic_log_path_from(soxbot_home: Option<&std::ffi::OsStr>, home: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    if let Some(v) = soxbot_home.filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(v).join("panics").join("panics.log"));
    }
    home.filter(|v| !v.is_empty())
        .map(|h| PathBuf::from(h).join(".soxbot").join("panics").join("panics.log"))
}

/// 把一次 panic 以一行 JSON 追加落盘（失败静默——hook 不得二次 panic）。
pub fn record_panic(path: &std::path::Path, payload: &str, thread: &str, location: &str) {
    if let Some(parent) = path.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    else {
        return;
    };
    let line = serde_json::json!({
        "ts_ms": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64),
        "thread": thread,
        "location": location,
        "payload": payload,
    });
    let _ = writeln!(f, "{line}");
}

/// panic 载荷 → 可读文案（`&str` / `String` / 其它 ⇒ 「未知 panic 载荷」）。
/// 抽出为纯函数：`install` 的 hook 闭包只负责取 `PanicHookInfo` 字段，
/// 载荷解读在此单源测试（`&str` / `String` / 其它三臂）。
fn payload_text(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic payload".to_string()
    }
}

/// 从 `PanicHookInfo` 取落盘三元组（payload / thread 名 / location 串）。
/// 抽出为纯函数：hook 闭包只做「有路径才落盘 + 委托原 hook」，三元组
/// 组装在此单源测试（含 `location()` 为 `None` 的回落臂）。
fn panic_record_from(info: &std::panic::PanicHookInfo<'_>) -> (String, String, String) {
    let location = info
        .location()
        .map_or_else(|| "unknown location".to_string(), |l| {
            format!("{}:{}", l.file(), l.line())
        });
    (
        payload_text(info.payload()),
        std::thread::current()
            .name()
            .unwrap_or("<unnamed>")
            .to_string(),
        location,
    )
}

/// 安装全局 panic hook：先落盘，再委托原 hook（stderr 仍照常输出）。
/// 幂等性不保证——进程生命周期内只在 `main` 顶部调一次。
pub fn install() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info: &std::panic::PanicHookInfo<'_>| {
        if let Some(path) = panic_log_path() {
            let (payload, thread, location) = panic_record_from(info);
            record_panic(&path, &payload, &thread, &location);
        }
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 落盘一行 JSON 且字段齐全（ts_ms/thread/location/payload）。
    #[test]
    fn record_panic_appends_one_json_line() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("panics").join("panics.log");
        record_panic(&path, "boom", "worker-1", "crates/x.rs:42");
        let text = std::fs::read_to_string(&path).expect("读取落盘");
        assert_eq!(text.lines().count(), 1, "恰好一行：{text}");
        let v: serde_json::Value = serde_json::from_str(text.trim()).expect("合法 JSON");
        assert_eq!(v["thread"], "worker-1");
        assert_eq!(v["location"], "crates/x.rs:42");
        assert_eq!(v["payload"], "boom");
        assert!(v["ts_ms"].is_number(), "ts_ms 存在：{v}");
        // 二次调用追加而非覆盖。
        record_panic(&path, "again", "main", "crates/y.rs:7");
        let text = std::fs::read_to_string(&path).expect("再次读取");
        assert_eq!(text.lines().count(), 2, "追加不覆盖：{text}");
    }

    /// 路径不可写（父级是文件）时静默不 panic——hook 不得二次失败。
    #[test]
    fn record_panic_swallows_unwritable_path() {
        let dir = tempfile::tempdir().expect("tempdir");
        let blocker = dir.path().join("blocker");
        std::fs::write(&blocker, b"file").expect("写阻挡文件");
        let path = blocker.join("panics.log");
        record_panic(&path, "boom", "main", "x.rs:1"); // 不得 panic
    }

    /// `SOXBOT_HOME` 优先于 `HOME`；空串按未设；两者皆无 ⇒ None（不落盘也不猜）。
    #[test]
    fn panic_log_path_from_prefers_soxbot_home() {
        use std::ffi::OsStr;
        assert_eq!(
            panic_log_path_from(Some(OsStr::new("/tmp/soxbot-home-test")), Some(OsStr::new("/tmp/home-test"))),
            Some(PathBuf::from("/tmp/soxbot-home-test/panics/panics.log"))
        );
        assert_eq!(
            panic_log_path_from(None, Some(OsStr::new("/tmp/home-test"))),
            Some(PathBuf::from("/tmp/home-test/.soxbot/panics/panics.log"))
        );
        assert_eq!(
            panic_log_path_from(Some(OsStr::new("")), Some(OsStr::new("/tmp/home-test"))),
            Some(PathBuf::from("/tmp/home-test/.soxbot/panics/panics.log")),
            "空 SOXBOT_HOME 按未设处理"
        );
        assert_eq!(panic_log_path_from(None, None), None);
        assert_eq!(panic_log_path_from(Some(OsStr::new("")), Some(OsStr::new(""))), None);
    }
}
