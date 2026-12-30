//! #223 M3/T3：**shell 选择判定层**（平台 ⇒ 用哪个 shell、怎么把命令串交进去）。
//!
//! ## 为什么单独一个模块
//!
//! `tools::proc::spawn_shell` 此前硬编码 `Command::new("sh").arg("-c")`。
//! `sh` 在 Windows 上不存在 ⇒ AC-5（「agent 跑 shell 工具时用 Windows 的 shell，
//! 不是 sh」）在那边当场失败。
//!
//! 但「该用哪个 shell」是**纯判定**：给定平台与（可选）用户覆盖，答案是确定的。
//! 把它抽出来做成**可注入平台参数**的函数，就能在本机（Linux/macOS）把 Windows
//! 的判定**测出来**——否则这段逻辑要等到有 Windows 主机才第一次被执行。
//!
//! ## 边界（诚实）
//!
//! 本模块只回答「用什么程序、什么参数把命令串交进去」。
//! **不**实现 Windows 的进程组 / Job Object 回收（`proc.rs` 的 `terminate_group`
//! 在非 Unix 已经返回 `false`，那属另一格）；也不承诺 `powershell` 的引号规则
//! 与 `sh` 等价（见 §引号）。

use std::path::Path;

/// 平台（注入用——让 Windows 分支能在任意主机上被测）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellPlatform {
    /// POSIX：`sh -c "<cmd>"`。
    Unix,
    /// Windows：`powershell -NoProfile -Command "<cmd>"`（缺省），或 `cmd /C`。
    Windows,
}

impl ShellPlatform {
    /// 本进程所在平台。
    #[must_use]
    pub const fn current() -> Self {
        #[cfg(unix)]
        {
            Self::Unix
        }
        #[cfg(not(unix))]
        {
            Self::Windows
        }
    }

    /// 诊断名（日志 / `soxbot project` 之外的面用）。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Unix => "unix",
            Self::Windows => "windows",
        }
    }
}

/// Windows 上可选的 shell 家族。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsShell {
    /// `powershell -NoProfile -Command`（**缺省**：Win10+ 自带，语法接近 POSIX 管道）。
    PowerShell,
    /// `cmd /C`（老环境 / 只装了 cmd 的最小镜像）。
    Cmd,
}

impl WindowsShell {
    /// 程序名。
    #[must_use]
    pub const fn program(self) -> &'static str {
        match self {
            Self::PowerShell => "powershell",
            Self::Cmd => "cmd",
        }
    }
}

/// 选中的 shell：要 spawn 的程序 + 把命令串交进去的固定前缀参数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellChoice {
    /// 要 `Command::new(...)` 的程序名。
    pub program: String,
    /// 程序参数（**不含**命令串本身；命令串追加在其后）。
    pub args: Vec<String>,
    /// 本选择来自哪个平台（诊断）。
    pub platform: ShellPlatform,
}

impl ShellChoice {
    /// 把命令串拼成完整 argv（程序 + 固定前缀 + 命令串）——供诊断与测试断言。
    #[must_use]
    pub fn argv(&self, command: &str) -> Vec<String> {
        let mut v = Vec::with_capacity(self.args.len() + 2);
        v.push(self.program.clone());
        v.extend(self.args.iter().cloned());
        v.push(command.to_string());
        v
    }
}

/// 判定：给定平台（+ Windows 家族选择）该用哪个 shell。
///
/// * **Unix**：`sh -c`（既有行为，一字不改）。
/// * **Windows**：`powershell -NoProfile -Command` 或 `cmd /C`。
///
/// `-NoProfile` 不是装饰：不加载用户 profile ⇒ 启动快、行为可预测（不依赖用户环境）。
#[must_use]
pub fn choose_shell(platform: ShellPlatform, windows: WindowsShell) -> ShellChoice {
    match platform {
        ShellPlatform::Unix => ShellChoice {
            program: "sh".to_string(),
            args: vec!["-c".to_string()],
            platform,
        },
        ShellPlatform::Windows => match windows {
            WindowsShell::PowerShell => ShellChoice {
                program: "powershell".to_string(),
                args: vec![
                    "-NoProfile".to_string(),
                    "-Command".to_string(),
                ],
                platform,
            },
            WindowsShell::Cmd => ShellChoice {
                program: "cmd".to_string(),
                args: vec!["/C".to_string()],
                platform,
            },
        },
    }
}

/// 在给定**当前平台**下执行某个命令串要用的 shell（生产入口）。
///
/// 判据在 [`choose_shell`]；这里只把平台钉成 [`ShellPlatform::current`]，
/// Windows 缺省用 PowerShell。
#[must_use]
pub fn current_shell() -> ShellChoice {
    choose_shell(ShellPlatform::current(), WindowsShell::PowerShell)
}

/// 以**给定平台**的 shell 启动命令（同 `spawn_shell` 的语义，但平台可注入 ⇒ 可测）。
///
/// 注：真正的进程组回收仍由 `proc.rs` 负责（Unix `process_group(0)`）；
/// 本函数只保证「用对程序、用对参数」。
///
/// # Errors
/// 程序不存在 / cwd 不可用 ⇒ 透传 `std::io::Error`。
pub fn spawn_with_choice(
    choice: &ShellChoice,
    cmd: &str,
    cwd: &Path,
) -> std::io::Result<std::process::Child> {
    let mut c = std::process::Command::new(&choice.program);
    c.args(&choice.args)
        .arg(cmd)
        .current_dir(cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    c.spawn()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **AC-5 判定面**：Unix ⇒ `sh -c`；Windows ⇒ PowerShell（缺省）或 `cmd /C`。
    /// 这条在任意主机上都跑，所以 Windows 的选择不会等到有 Windows 主机才被验证。
    #[test]
    fn t3_choose_shell_per_platform() {
        let u = choose_shell(ShellPlatform::Unix, WindowsShell::PowerShell);
        assert_eq!(u.program, "sh");
        assert_eq!(u.args, vec!["-c".to_string()]);
        assert_eq!(u.argv("echo hi"), vec!["sh", "-c", "echo hi"]);

        let p = choose_shell(ShellPlatform::Windows, WindowsShell::PowerShell);
        assert_eq!(p.program, "powershell");
        assert_eq!(p.args, vec!["-NoProfile".to_string(), "-Command".to_string()]);
        assert_eq!(p.argv("echo hi"), vec!["powershell", "-NoProfile", "-Command", "echo hi"]);

        let c = choose_shell(ShellPlatform::Windows, WindowsShell::Cmd);
        assert_eq!(c.program, "cmd");
        assert_eq!(c.args, vec!["/C".to_string()]);
        assert_eq!(c.argv("echo hi"), vec!["cmd", "/C", "echo hi"]);
    }

    /// **AC-5 反向**：Windows 上**不得**选 `sh`（这条是 AC-5 的字面判据）。
    #[test]
    fn t3_windows_never_uses_sh() {
        for w in [WindowsShell::PowerShell, WindowsShell::Cmd] {
            let c = choose_shell(ShellPlatform::Windows, w);
            assert_ne!(c.program, "sh", "AC-5：Windows 不得用 sh");
            assert!(!c.args.iter().any(|a| a == "-c"), "不得带 sh 的 -c");
        }
    }

    /// `current_shell` 与所在平台一致（本机是 Unix ⇒ `sh -c`，与改造前一致）。
    #[test]
    fn t3_current_shell_matches_host_platform() {
        let cur = current_shell();
        assert_eq!(cur.platform, ShellPlatform::current());
        #[cfg(unix)]
        {
            assert_eq!(cur.program, "sh", "Unix 行为逐字不变");
            assert_eq!(cur.args, vec!["-c".to_string()]);
        }
        #[cfg(not(unix))]
        {
            assert_eq!(cur.program, "powershell");
        }
    }

    /// `spawn_with_choice` 在 Unix 上真的能跑（用 `sh -c` 的真进程）。
    #[test]
    fn t3_spawn_with_choice_runs_on_unix() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let choice = choose_shell(ShellPlatform::Unix, WindowsShell::PowerShell);
        let child = spawn_with_choice(&choice, "exit 0", dir.path()).expect("spawn");
        let out = child.wait_with_output().expect("wait");
        assert!(out.status.success(), "sh -c exit 0 必须成功");
    }

    /// 平台诊断名。
    #[test]
    fn t3_labels_are_stable() {
        assert_eq!(ShellPlatform::Unix.label(), "unix");
        assert_eq!(ShellPlatform::Windows.label(), "windows");
        assert_eq!(WindowsShell::PowerShell.program(), "powershell");
        assert_eq!(WindowsShell::Cmd.program(), "cmd");
    }
}
