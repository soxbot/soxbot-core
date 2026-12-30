//! 进程树生命周期控制（#174 P0-1 / P0-2 / P0-5）：**spawn 即独立进程组 + 整组回收**。
//!
//! ## 为什么需要这个模块（事故形态，实测复现）
//!
//! 旧实现 `Command::new("sh").spawn()` + 超时 `child.kill()` **只杀 `sh` 本身**：
//! `sh -c "cargo llvm-cov …"` 被杀后，`cargo` / `rustc` **仍在运行**（挂到 PID 1），
//! 继续握着 stdout/stderr 管道写端。于是：
//!
//! - 前台路径：`read_capped` 读不到 EOF ⇒ 读线程永不返回 ⇒ `join()` 永久阻塞；
//! - 后台路径（ADR-031）：监控线程 `wait_with_output()` 等管道 EOF ⇒ `task.finished`
//!   **永远发不出去**（实测 `bg-7` / `bg-10` 从未回报）；
//! - 更糟：逃逸的 `cargo` 占着 `target/` 构建锁 ⇒ 下一次同类命令启动即静默阻塞在
//!   `Blocking waiting for file lock` 上 ⇒ 再次超时 ⇒ 再泄漏一个（雪崩）。
//!
//! ## 做法
//!
//! 1. **spawn 时自成进程组**（`process_group(0)`）：子进程与其所有后代共享 pgid =
//!    child pid，于是「整组」成为可寻址的回收单位（不需要 unsafe，也不用引 `libc`/`nix`）；
//! 2. **终止走整组信号**：`kill -s TERM -- -<pgid>` → 宽限 → `kill -s KILL -- -<pgid>`；
//! 3. **stdin 一律 `/dev/null`**：`sh -c` 里若有等输入的命令（`cat`、交互式提示），
//!    继承宿主 stdin 会永久阻塞；置 null ⇒ 立刻 EOF ⇒ 不会挂死（属同一类「卡住」）。
//!
//! ★ 诚实边界：本模块覆盖**同进程组**的后代。若命令自行 `setsid` 脱离进程组
//! （如某些守护化工具），仍会逃逸——那属于 M1b 的越界/逃逸检测范围，此处不宣称覆盖。

use std::io;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// 终止宽限：TERM 之后等这么久仍存活则 KILL。
pub const KILL_GRACE: Duration = Duration::from_secs(2);

/// 管道收尸等待上限：整组已死 ⇒ 写端必然关闭，正常在毫秒级返回；
/// 该上限只用于「极端情况（脱离进程组的后代仍握管道）」兜底，避免再次永久阻塞。
pub const DRAIN_TIMEOUT: Duration = Duration::from_secs(5);

/// 以**独立进程组**启动 shell 命令（cwd = `cwd`；stdin = null；stdout/stderr = pipe）。
///
/// **#223 M3/T3**：程序与参数由 [`crate::tools::shell::current_shell`] 判定
/// （Unix = `sh -c`，Windows = `powershell -NoProfile -Command`）——此前硬编码
/// `sh -c`，在 Windows 上必然失败（AC-5）。
///
/// 返回值与 `Command::spawn` 同形，调用方照旧 `try_wait` / `wait` / 取管道。
pub fn spawn_shell(cmd: &str, cwd: &Path) -> io::Result<Child> {
    let choice = crate::tools::shell::current_shell();
    let mut c = Command::new(&choice.program);
    c.args(&choice.args)
        .arg(cmd)
        .current_dir(cwd)
        // stdin 置空：等输入的命令立刻拿到 EOF，而不是继承宿主终端挂死。
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        // pgid = child pid ⇒ 整组可寻址（含 shell 派生的所有后代）。
        c.process_group(0);
    }
    c.spawn()
}

/// 向整组发信号（Unix）；非 Unix 返回 false（调用方回落 `Child::kill`）。
///
/// `sig` 形如 `TERM` / `KILL`；`pgid` = 组长 pid（[`spawn_shell`] 保证）。
/// 用 `/bin/kill` 而非 `kill` 内置（无 shell 时内置不可用）；`--` 防负号被当选项。
#[cfg(unix)]
#[must_use]
pub fn signal_group(pgid: u32, sig: &str) -> bool {
    Command::new("kill")
        .arg("-s")
        .arg(sig)
        .arg("--")
        .arg(format!("-{pgid}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// 非 Unix：无进程组语义（Windows 需 Job Object，属 M1b）。
#[cfg(not(unix))]
#[must_use]
pub fn signal_group(_pgid: u32, _sig: &str) -> bool {
    false
}

/// 整组是否仍有存活成员（`kill -0 -<pgid>`）。
#[cfg(unix)]
#[must_use]
pub fn group_alive(pgid: u32) -> bool {
    Command::new("kill")
        .arg("-0")
        .arg("--")
        .arg(format!("-{pgid}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// 非 Unix：无从判定 ⇒ 报「不存活」，让调用方直接走 `Child::kill`。
#[cfg(not(unix))]
#[must_use]
pub fn group_alive(_pgid: u32) -> bool {
    false
}

/// **整组**终止：TERM → 宽限轮询 → KILL。返回是否曾发出过信号。
///
/// 语义保证（#174 P0-1 的判据）：
/// - 返回后**该进程组的存活成员应为 0**（除非有成员 `setsid` 逃逸，见模块级边界声明）；
/// - 即便组长已退出（zombie），仍会向 pgid 发信号（后代可能还在跑）。
pub fn terminate_group(pgid: u32, grace: Duration) -> bool {
    let mut sent = signal_group(pgid, "TERM");
    if !sent {
        // 组已不存在（或非 Unix）——没有可回收的东西。
        return false;
    }
    let deadline = Instant::now() + grace;
    while Instant::now() < deadline {
        if !group_alive(pgid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    // 宽限到期仍存活 ⇒ KILL 兜底（不留残余进程）。
    let _ = signal_group(pgid, "KILL");
    sent = true;
    sent
}

/// 从 reader 线程收结果，**带上限**等待（`DRAIN_TIMEOUT`）——永不永久阻塞。
///
/// 这是 P0-2 的关键：超时分支也必须能拿到「已经产生的输出」，否则模型只看到
/// 一句「超时」，97KB 日志被丢掉（事故里正是这种形态）。
pub fn recv_with_deadline<T>(rx: &std::sync::mpsc::Receiver<T>, timeout: Duration) -> Option<T> {
    rx.recv_timeout(timeout).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn tmp() -> tempfile::TempDir {
        tempfile::tempdir().expect("tmpdir")
    }

    /// #174 P0-1：spawn 出来的进程 **pgid = child pid**（自成一组 ⇒ 整组可寻址）。
    #[cfg(unix)]
    #[test]
    fn p0_1_child_leads_own_process_group() {
        let d = tmp();
        let mut child = spawn_shell("sleep 30", d.path()).expect("spawn");
        let pid = child.id();
        // ps -o pgid= -p <pid> ⇒ 进程组 id 必须等于 pid 本身。
        let out = Command::new("ps")
            .arg("-o")
            .arg("pgid=")
            .arg("-p")
            .arg(pid.to_string())
            .output()
            .expect("ps");
        let pgid = String::from_utf8_lossy(&out.stdout).trim().to_string();
        assert_eq!(pgid, pid.to_string(), "子进程必须是自己的进程组组长");
        terminate_group(pid, KILL_GRACE);
        let _ = child.wait();
    }

    /// #174 P0-1（核心回归）：超时杀**整组**——孙进程不得逃逸。
    ///
    /// 旧行为：`child.kill()` 只杀 `sh`，`sleep` 变孤儿并继续握着管道 ⇒ 读线程卡死。
    /// 新行为：整组 TERM ⇒ 组长与后代全部终止，管道立即 EOF。
    #[cfg(unix)]
    #[test]
    fn p0_1_kills_grandchildren_not_just_shell() {
        let d = tmp();
        // `sh` 派生一个后台 sleep（孙进程）后自己也在等 ⇒ 组内 2 个进程。
        let mut child = spawn_shell("sleep 300 & sleep 300", d.path()).expect("spawn");
        let pid = child.id();
        // 确认组内确实有后代（否则本用例没有验证力）。
        // ★ 必须**轮询**：`ps` 采样可能早于 `sh` fork 出后代（首版直接采样 ⇒ 实测只有 1 个成员）。
        let mut count = 0usize;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            let ps = Command::new("ps")
                .arg("-o")
                .arg("pid=")
                .arg("-g")
                .arg(pid.to_string())
                .output()
                .expect("ps");
            count = String::from_utf8_lossy(&ps.stdout)
                .lines()
                .filter(|l| !l.trim().is_empty())
                .count();
            if count >= 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(count >= 2, "应至少 2 个组成员，实际 {count}");

        terminate_group(pid, KILL_GRACE);
        let _ = child.wait();

        // 组内应无存活成员（zombie 由 init 回收，kill -0 对 zombie 仍成功 ⇒ 允许残留）。
        let ps = Command::new("ps")
            .arg("-o")
            .arg("stat=")
            .arg("-g")
            .arg(pid.to_string())
            .output()
            .expect("ps");
        let stats = String::from_utf8_lossy(&ps.stdout);
        let alive = stats
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with('Z'))
            .count();
        assert_eq!(alive, 0, "整组必须无存活进程，实际：{stats}");
    }

    /// #174 P0-2：整组死后管道立即 EOF —— 读线程不再永久阻塞。
    #[cfg(unix)]
    #[test]
    fn p0_2_pipe_eof_after_group_kill() {
        let d = tmp();
        let mut child = spawn_shell("sleep 300 & sleep 300", d.path()).expect("spawn");
        let pid = child.id();
        let mut stdout = child.stdout.take().expect("piped");
        let reader = std::thread::spawn(move || {
            let mut buf = [0u8; 256];
            let mut total = 0usize;
            loop {
                match stdout.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => total += n,
                }
            }
            total
        });
        terminate_group(pid, KILL_GRACE);
        let _ = child.wait();
        // 若仍卡在 EOF，join 会永久阻塞 ⇒ 用 channel 加超时判定。
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(reader.join().is_ok());
        });
        let done = rx.recv_timeout(Duration::from_secs(10));
        assert!(
            done.is_ok(),
            "读线程在整组回收后必须立即 EOF 返回（P0-2 核心）"
        );
    }

    /// stdin 置 null：等输入的命令立刻 EOF，不会挂死（同一类「卡住」）。
    #[cfg(unix)]
    #[test]
    fn stdin_is_null_so_reading_commands_do_not_hang() {
        let d = tmp();
        let mut child = spawn_shell("cat", d.path()).expect("spawn");
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut exited = false;
        while Instant::now() < deadline {
            if child.try_wait().expect("try_wait").is_some() {
                exited = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if !exited {
            terminate_group(child.id(), KILL_GRACE);
        }
        let _ = child.wait();
        assert!(
            exited,
            "stdin 应为 /dev/null ⇒ cat 立即 EOF 退出，而不是等输入"
        );
    }

    /// 非 Unix 回落：`signal_group` 恒 false（不伪装成成功）。
    #[cfg(not(unix))]
    #[test]
    fn non_unix_signal_group_is_false() {
        assert!(!signal_group(1, "TERM"));
    }

    /// `recv_with_deadline`：有值立刻取；无值到点返回 None（不永久阻塞）。
    #[test]
    fn recv_with_deadline_bounds_wait() {
        let (tx, rx) = std::sync::mpsc::channel::<u8>();
        tx.send(7).expect("send");
        assert_eq!(recv_with_deadline(&rx, Duration::from_millis(50)), Some(7));
        let start = Instant::now();
        assert_eq!(recv_with_deadline(&rx, Duration::from_millis(60)), None);
        assert!(
            start.elapsed() >= Duration::from_millis(50),
            "应真的等到超时"
        );
    }
}
