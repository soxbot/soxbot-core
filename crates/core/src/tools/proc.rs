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

/// 非 Unix：**Windows 用 `taskkill /T /F /PID <pid>` 杀进程树**（#223 M3 收尾，ADR-127）。
///
/// 为什么不是 Job Object：workspace 是 `unsafe_code = "forbid"`，Job Object 需要
/// `unsafe` 的 Win32 调用（或新增 `windows-sys` 依赖）；`taskkill` 是 Windows 自带的
/// 进程树终止命令（`/T` = 连同子进程树，`/F` = 强杀），零依赖、零 unsafe。
///
/// 语义差异（诚实边界）：Unix 的 `TERM`→宽限→`KILL` 两段式在 Windows 上没有等价物
/// （`taskkill` 没有「先礼后兵」）⇒ **一律强杀**。`sig` 参数在 Windows 上被忽略。
#[cfg(not(unix))]
#[must_use]
pub fn signal_group(pgid: u32, _sig: &str) -> bool {
    Command::new("taskkill")
        .arg("/T")
        .arg("/F")
        .arg("/PID")
        .arg(pgid.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// 整组是否仍有存活成员（Unix 用 `kill -0 -<pgid>`）。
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

/// 非 Unix（Windows）：用 `tasklist /FI "PID eq <pgid>"` 判断该 pid 是否还活着。
///
/// 判据：`tasklist` 输出里含该 pid 的数字（无匹配时会打印 `INFO: No tasks…`，
/// 那行不含 pid ⇒ 判 false）。**只判组长 pid 本身**——Windows 没有进程组概念，
/// 子孙由 `taskkill /T` 一次带走，这里只用于「宽限期内是否已退出」的轮询。
#[cfg(not(unix))]
#[must_use]
pub fn group_alive(pgid: u32) -> bool {
    let out = Command::new("tasklist")
        .arg("/FI")
        .arg(format!("PID eq {pgid}"))
        .arg("/NH")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output();
    match out {
        Ok(o) => {
            let text = String::from_utf8_lossy(&o.stdout);
            // 匹配「行里出现该 pid 作为独立字段」——避免 pid=12 命中 pid=123。
            text.lines().any(|l| {
                l.split_whitespace()
                    .any(|f| f.trim() == pgid.to_string())
            })
        }
        Err(_) => false,
    }
}

/// **整组**终止：TERM → 宽限轮询 → KILL。返回是否曾发出过信号。
///
/// 语义保证（#174 P0-1 的判据）：
/// - 返回后**该进程组的存活成员应为 0**（除非有成员 `setsid` 逃逸，见模块级边界声明）；
/// - 即便组长已退出（zombie），仍会向 pgid 发信号（后代可能还在跑）。
///
/// **Windows（#223 M3 收尾，ADR-127）**：没有「先礼后兵」的两段式信号 ⇒
/// `signal_group` 就是 `taskkill /T /F`（一次强杀整棵进程树）。因此本函数在
/// Windows 上**不做宽限轮询**（第一次调用已强杀完），直接返回；`grace` 参数被忽略。
/// 语义差异写在这里而不是藏在调用方：调用方（`bash_tool` / `git_tool` /
/// `bg_registry`）一行都不用改。
pub fn terminate_group(pgid: u32, grace: Duration) -> bool {
    #[cfg(not(unix))]
    {
        let _ = grace;
        return signal_group(pgid, "KILL");
    }
    #[cfg(unix)]
    {
        let mut sent = signal_group(pgid, "TERM");
        if !sent {
            // 组已不存在 —— 没有可回收的东西。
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

    /// 非 Unix（Windows）：`signal_group` 走 `taskkill /T /F`（ADR-127）。
    ///
    /// 判据：给一个**不存在的 pid** ⇒ `taskkill` 非零 ⇒ 返回 false（不伪装成功）。
    /// 真杀进程树的判据在 Windows 主机上另有实测（见 ADR-127 §3）。
    #[cfg(not(unix))]
    #[test]
    fn non_unix_signal_group_uses_taskkill_and_fails_on_missing_pid() {
        // 不存在的 pid：taskkill 会报「找不到进程」并返回非零 ⇒ false。
        assert!(
            !signal_group(u32::MAX, "KILL"),
            "不存在的 pid 不得伪装成「杀成功」"
        );
    }

    /// 非 Unix（Windows）：`group_alive` 对不存在的 pid 报「不存活」。
    #[cfg(not(unix))]
    #[test]
    fn non_unix_group_alive_false_for_missing_pid() {
        assert!(!group_alive(u32::MAX), "不存在的 pid 应判不存活");
    }

    /// 非 Unix（Windows）**真判据**：`terminate_group` 能杀掉整棵进程树。
    ///
    /// 用 PowerShell 派生一个子进程（`Start-Process … -PassThru` 后自己等着），
    /// 然后 `terminate_group(pid)` ⇒ 组长与子进程都应消失（`taskkill /T` 的语义）。
    /// 这条是「`u32::MAX` 只证明不假阳性」的补足——必须有**真杀得掉**的证据。
    #[cfg(not(unix))]
    #[test]
    fn non_unix_terminate_group_kills_child_tree() {
        let d = tmp();
        // PowerShell：派生一个长时间 sleep 的子进程，把它的 pid 写到文件，然后自己也睡。
        let pid_file = d.path().join("child.pid");
        let script = format!(
            "$c = Start-Process -FilePath powershell -ArgumentList '-NoProfile','-Command','Start-Sleep -Seconds 120' -PassThru; \
             Set-Content -Path '{}' -Value $c.Id; Start-Sleep -Seconds 120",
            pid_file.display()
        );
        let mut child = spawn_shell(&script, d.path()).expect("spawn");
        let pid = child.id();
        // 等子进程 pid 落盘（最多 10s）。
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut child_pid = String::new();
        while Instant::now() < deadline {
            if let Ok(s) = std::fs::read_to_string(&pid_file) {
                if !s.trim().is_empty() {
                    child_pid = s.trim().to_string();
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(!child_pid.is_empty(), "子进程 pid 未落盘 ⇒ 夹具不成立");

        terminate_group(pid, KILL_GRACE);
        let _ = child.wait();

        // 组长与子进程都应消失（轮询一下，杀进程是异步的）。
        let child_pid_num: u32 = child_pid.parse().unwrap_or(0);
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut child_alive = true;
        while Instant::now() < deadline {
            child_alive = group_alive(child_pid_num);
            if !child_alive {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(
            !child_alive,
            "taskkill /T 应把子进程也带走（child pid {child_pid} 仍存活）"
        );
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
