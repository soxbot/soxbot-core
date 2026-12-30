//! #194 CLI-8 T3：`--runtime spawn` 子进程 daemon 管理。
//!
//! 纪律（Epic 草案 T3 口径）：
//! 1. spawn 前以 `current_exe` 守卫——找不到自身二进制 ⇒ fail-loud，不猜测路径；
//! 2. 子进程 stdout piped（防 serve 面行污染父终端）、stderr 继承（fail-loud 可见）；
//! 3. run 结束后 kill 子进程并回收（非 detach——spawn 模式 daemon 生命周期跟随客户端）；
//! 4. `auto` 永不 spawn（草案 AC-1：`spawn` 是显式选择才起子进程，避免意外挂后台进程）。
//!
//! socket 就绪判定 = 轮询端点 + 真连成功（**#223 M1/T1**：经
//! [`soxbot_runtime::transport::probe_alive`]，与 lifecycle probe 同判据——
//! 文件存在可能是 stale 残留，connect 才是判据）。

use std::io::Read as _;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// spawn 守卫失败（i18n 键经调用方渲染；此处承 e.1 的原始载荷）。
#[derive(Debug)]
pub struct SpawnError(pub String);

impl std::fmt::Display for SpawnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// spawn 后的子进程句柄（Drop 即 kill+wait 守卫——任何提前返回路径都不孤儿）。
pub struct SpawnedDaemon {
    child: Child,
}

impl Drop for SpawnedDaemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl SpawnedDaemon {
    /// 显式终止（等同 Drop，供在attach 成功后主动收尾的调用点）。
    pub fn shutdown(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// 以自身二进制 spawn `runtime start` 子进程 daemon，并等待 socket 真连就绪。
///
/// `project` 透传 `-p`（daemon 工作区根）。stdout piped 吞（轮询靠 socket 真连，
/// 不依赖输出行）；stderr 继承（daemon 启动失败时 fail-loud 信息可见）。
pub fn spawn_and_wait(
    socket: &Path,
    project: &Path,
    ready_timeout: Duration,
) -> Result<SpawnedDaemon, SpawnError> {
    let exe = std::env::current_exe().map_err(|e| SpawnError(format!("current_exe: {e}")))?;
    let mut child = Command::new(exe)
        .arg("runtime")
        .arg("start")
        .arg("-p")
        .arg(project)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| SpawnError(format!("spawn runtime start: {e}")))?;

    let deadline = Instant::now() + ready_timeout;
    let mut stdout_buf = Vec::new();
    let mut owned = String::new();
    loop {
        if Instant::now() >= deadline {
            // 就绪超时：吞掉的 stdout 里的启动报错是唯一诊断线索，读出后随错误上抛。
            if let Some(mut out) = child.stdout.take() {
                let _ = out.read_to_end(&mut stdout_buf);
                owned = String::from_utf8_lossy(&stdout_buf).into_owned();
            }
            let mut guard = SpawnedDaemon { child };
            guard.shutdown();
            // wire 恒 zh（对齐 intercom 错误面判例——SpawnError 无 lang 通道）。
            return Err(SpawnError(soxbot_core::i18n::Key::CliSpawnNotReady.render(
                soxbot_core::i18n::Lang::Zh,
                &[&format!("{ready_timeout:?}"), &owned],
            )));
        }
        // socket 真连成功 ⇒ 就绪（stale 文件冒充会在 connect 失败时继续轮询）。
        if soxbot_runtime::transport::probe_alive(socket) {
            return Ok(SpawnedDaemon { child });
        }
        // 子进程提前死亡（如 config 缺失 fail-loud）⇒ 立即报错不空等。
        if let Ok(Some(status)) = child.try_wait() {
            if let Some(mut out) = child.stdout.take() {
                let _ = out.read_to_end(&mut stdout_buf);
                owned = String::from_utf8_lossy(&stdout_buf).into_owned();
            }
            return Err(SpawnError(
                soxbot_core::i18n::Key::CliSpawnEarlyExit
                    .render(soxbot_core::i18n::Lang::Zh, &[&format!("{status}"), &owned]),
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-DRC-AC1-2 臂1：daemon 提前退出（socket 永不出现）⇒ 立即报错（< ready_timeout）
    /// 且诊断信息非空——不空等。
    #[test]
    fn daemon_early_exit_reports_loud() {
        let start = Instant::now();
        // `-p /nonexistent-project` ⇒ daemon `RuntimePaths::resolve` 失败 fail-loud
        // 早退；socket 父目录不存在 ⇒ 永不就绪。守卫必须在 1s 内报错。
        let err = spawn_and_wait(
            Path::new("/nonexistent-dir/runtime.sock"),
            Path::new("/nonexistent-project"),
            Duration::from_secs(1),
        )
        .err()
        .expect("daemon 早退应报错");
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "应立即失败而非空等"
        );
        assert!(!err.0.is_empty(), "诊断信息不应为空");
        assert!(
            err.0.contains("提前退出") || err.0.contains("未在"),
            "诊断应说明退出原因：{}",
            err.0
        );
    }

    /// TC-DRC-AC1-2 臂2：Drop 守卫——句柄丢弃 ⇒ 子进程被 kill+wait 回收（无孤儿）。
    #[test]
    fn drop_guard_reaps_child() {
        let child = Command::new("sleep")
            .arg("30")
            .stdout(Stdio::piped())
            .spawn()
            .expect("spawn sleep");
        let pid = child.id();
        {
            let _guard = SpawnedDaemon { child };
        } // Drop ⇒ kill + wait
        // 进程应已不在（kill 后 wait 回收）。
        std::thread::sleep(Duration::from_millis(150));
        assert!(
            !std::path::Path::new(&format!("/proc/{pid}")).exists(),
            "Drop 守卫应终止子进程（pid {pid}）"
        );
    }
}
