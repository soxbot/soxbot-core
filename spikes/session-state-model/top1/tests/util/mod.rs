// TODO(remove-allow): 本模块被多个 test binary 共享，每个 binary 只用到其中一部分，
// 故各编译单元都会把其余辅助函数判为 dead_code。待 M1a 收口时改为按需导入后移除该 allow。
#![allow(dead_code)]
//! 测试共用工具：产物目录、`sqlite3` CLI 调用（**不引入 `rusqlite`**，见 EVIDENCE.md 的口径说明）。
//!
//! 场景③要求产出**真实 SQLite 行**：本原型用标准 SQL（`CREATE TABLE` / `INSERT`）经 `sqlite3` CLI
//! 落成数据库文件，再用 `sqlite3` 查询回读。测试因此需要 PATH 中存在 `sqlite3`（可用 `SQLITE3_BIN` 覆盖）；
//! 缺失时**直接失败**（不跳过、不弱化断言）。

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub fn artifacts_dir(scenario: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target/spike-artifacts")
        .join(scenario);
    std::fs::create_dir_all(&dir).expect("创建产物目录");
    dir
}

pub fn sqlite3_bin() -> String {
    std::env::var("SQLITE3_BIN").unwrap_or_else(|_| "sqlite3".to_string())
}

/// 执行 SQL 脚本（经 stdin）并返回 stdout。
///
/// 统一使用 `sqlite3 -json`：查询结果按 JSON 数组输出（含引号 / 反斜杠 / 换行的内容会被正规转义），
/// 因此**不依赖**「内容不含分隔符」这一脆弱前提。写库脚本无输出。
pub fn sqlite3_run(db: &Path, script: &str) -> String {
    let mut child = Command::new(sqlite3_bin())
        .args(["-batch", "-json"])
        .arg(db)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("无法启动 sqlite3 CLI（场景③需要 PATH 中的 sqlite3）: {e}"));
    {
        use std::io::Write;
        child
            .stdin
            .as_mut()
            .expect("stdin 管道")
            .write_all(script.as_bytes())
            .expect("写入 SQL");
    }
    let output = child.wait_with_output().expect("等待 sqlite3 退出");
    assert!(
        output.status.success(),
        "sqlite3 执行失败（exit={:?}）: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("sqlite3 stdout 不是 UTF-8")
}

/// 干净重建一个 SQLite 数据库文件并执行 `script`。
pub fn sqlite3_fresh(db: &Path, script: &str) -> String {
    if db.exists() {
        std::fs::remove_file(db).expect("删除旧数据库");
    }
    sqlite3_run(db, script)
}

pub fn run_sqlite_available() -> bool {
    Command::new(sqlite3_bin()).arg("-version").output().is_ok()
}

/// 静态断言：类型必须 `Send + Sync`（场景④的编译期证据）。
pub fn assert_send_sync<T: Send + Sync>() {}

pub fn truncate_for_display(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let head: String = text.chars().take(max).collect();
        format!("{head}…(共 {} 字符)", text.chars().count())
    }
}
