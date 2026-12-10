//! 系统剪贴板回退链（ADR-024 **D-43** 收口；语义照 pi 1.5.2 `clipboard.js`）。
//!
//! pi 的决策（本模块 1:1 移植）：
//!
//! 1. **原生命令优先，OSC 52 兜底**（反过来不可行——OSC 52 无法验证成败）。
//! 2. macOS → `pbcopy`；Windows → `clip.exe`。
//! 3. Linux/Termux → `termux-clipboard-set` → `wl-copy`（Wayland）→ `xclip`/`xsel`（X11）。
//! 4. WSL（无 WSLg）：Windows Terminal（`WT_SESSION`）走 OSC 52；否则 `powershell.exe
//!    Set-Clipboard` 经 UTF-8 临时文件（`clip.exe` / PowerShell stdin 按控制台代码页解码，
//!    直接管道会弄坏非 ASCII 文本）。
//! 5. 远程会话（SSH/mosh/`PI_CLIPBOARD_OSC52=1`）始终补发 OSC 52 到客户端剪贴板；
//!    headless Linux（无 DISPLAY/WAYLAND/Termux）以 OSC 52 为唯一路径。
//! 6. 超大（`MAX_OSC52_ENCODED_LENGTH`）在 OSC 52 兜底路径上报超限，在「本地已成功 +
//!    远程补发」路径上不阻断本地结果。
//!
//! 纯逻辑在 [`plan`]，生产入口 [`copy_action`] 用 thread-local 测试注入（否则单测会把
//! 文本写进真实系统剪贴板）。

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use crate::screen::{MAX_OSC52_ENCODED_LENGTH, osc52};

/// 平台（本模块只需区分 macOS / Windows / 其它）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Mac,
    Windows,
    Other,
}

impl Platform {
    /// 真实平台（编译期 `cfg!`）；测试通过 `ClipboardEnv::default()` + 字段覆盖隔离。
    #[must_use]
    pub fn current() -> Self {
        // `#[cfg]` 而非 `cfg!`：非本平台分支不参与编译 ⇒ 不产生永久未覆盖区域（coverage 门禁）。
        #[cfg(target_os = "macos")]
        {
            Self::Mac
        }
        #[cfg(target_os = "windows")]
        {
            Self::Windows
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            Self::Other
        }
    }
}

impl Default for Platform {
    fn default() -> Self {
        Self::Other
    }
}

/// 决策所需的环境快照（来自进程环境 + `/proc/version`）。
#[derive(Debug, Clone, Default)]
pub struct ClipboardEnv {
    pub platform: Platform,
    pub termux: bool,
    pub wayland: bool,
    pub display: bool,
    pub wt_session: bool,
    pub remote: bool,
    pub wsl_env_marker: bool,
    /// `/proc/version` 内容（WSL 判定用；非 Linux 为 None）。
    pub proc_version: Option<String>,
}

impl ClipboardEnv {
    #[must_use]
    pub fn detect() -> Self {
        let present = |k: &str| std::env::var(k).map(|s| !s.is_empty()).unwrap_or(false);
        let remote = present("SSH_CONNECTION")
            || present("SSH_CLIENT")
            || present("MOSH_CONNECTION")
            || std::env::var("PI_CLIPBOARD_OSC52")
                .map(|s| s == "1")
                .unwrap_or(false);
        Self {
            platform: Platform::current(),
            termux: present("TERMUX_VERSION"),
            wayland: present("WAYLAND_DISPLAY"),
            display: present("DISPLAY"),
            wt_session: present("WT_SESSION"),
            remote,
            wsl_env_marker: present("WSL_DISTRO_NAME") || present("WSLENV"),
            proc_version: std::fs::read_to_string("/proc/version").ok(),
        }
    }

    #[must_use]
    pub fn is_wsl(&self) -> bool {
        self.wsl_env_marker
            || self
                .proc_version
                .as_deref()
                .is_some_and(|s| s.contains("microsoft") || s.to_ascii_lowercase().contains("wsl"))
    }
}

/// 命令执行器（测试注入点）。
///
/// 语义同 pi `runClipboardCommand`：
/// - `None` = 失败（spawn 错 / 退出码非 0 / 超时 / 输出超限）；
/// - `Some(bytes)` = 成功（空输出也是成功）。
pub trait ClipboardRunner {
    fn run(
        &self,
        command: &str,
        args: &[&str],
        input: Option<&str>,
        timeout: Duration,
    ) -> Option<Vec<u8>>;
}

/// 生产 runner：`std::process::Command`，`cwd = "/"`（WSL 驱动器根），超时 SIGKILL。
pub struct RealRunner;

impl ClipboardRunner for RealRunner {
    fn run(
        &self,
        command: &str,
        args: &[&str],
        input: Option<&str>,
        timeout: Duration,
    ) -> Option<Vec<u8>> {
        let mut cmd = std::process::Command::new(command);
        cmd.args(args).current_dir("/");
        // 有输入要喂 ⇒ stdin 必须是管道（null 会让 child.stdin.take() 得 None，
        // 文本永远喂不进去——pbcopy 会「成功退出但剪贴板为空」）。
        if input.is_some() {
            cmd.stdin(std::process::Stdio::piped());
        } else {
            cmd.stdin(std::process::Stdio::null());
        }
        cmd.stdout(std::process::Stdio::piped());
        cmd.stderr(std::process::Stdio::null());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // 与 pi `detached: true` 同义：剪贴板工具可 daemonize，离开本进程组。
            let _ = cmd.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn().ok()?;

        // 生产 runner 只用于「写剪贴板」与「WSL 路径转换」；写出命令 stdout 无关紧要。
        // 超限 ⇒ `None`（reader 以 None 信号超限，不与「空输出成功」混淆）。
        let reader = child.stdout.take().map(|out| {
            std::thread::spawn(move || {
                let bytes = read_limited(out, 50 * 1024 * 1024);
                if bytes.len() > 50 * 1024 * 1024 {
                    None
                } else {
                    Some(bytes)
                }
            })
        });
        let mut stdin = child.stdin.take();
        if let (Some(text), Some(pipe)) = (input, stdin.as_mut()) {
            use std::io::Write;
            // 剪贴板工具可能提前退出未吃满 stdin；写失败不是复制失败。
            let _ = pipe.write_all(text.as_bytes());
        }
        drop(stdin); // 关闭 stdin，让工具读到 EOF。

        let start = std::time::Instant::now();
        let code = loop {
            match child.try_wait() {
                Ok(Some(st)) => break Some(st),
                Ok(None) if start.elapsed() > timeout => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(5)),
                Err(_) => break None,
            }
        };
        let stdout = reader.and_then(|h| h.join().ok()).flatten();
        match code {
            Some(st) if st.success() => stdout,
            _ => None,
        }
    }
}

fn read_limited(out: std::process::ChildStdout, cap: usize) -> Vec<u8> {
    use std::io::Read;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let mut limited = out.take((cap as u64).saturating_add(1));
    loop {
        match limited.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.len() > cap {
                    break; // 保留原长，由调用方按 len 判超限（截空会与「空输出成功」混淆）。
                }
            }
        }
    }
    buf
}

/// 复制失败原因（供上层映射 i18n；pi 的抛错口径）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailReason {
    Termux,
    Wayland,
    X11,
    Generic,
}

/// 决策结果（[`plan`] 产出）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipboardResult {
    /// 原生/WSL 链已成功；远程会话还需补发 OSC 52（超大则为 None、不阻断本地结果）。
    Copied { osc52_seq: Option<String> },
    /// 需要通过 OSC 52 复制（调用方写出序列）。
    Osc52 { seq: String },
    /// OSC 52 兜底路径下编码超限。
    Oversized,
    /// 全部路径失败。
    Failed(FailReason),
}

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);
const WSLPATH_TIMEOUT: Duration = Duration::from_secs(1);

/// 纯决策（照 pi `copyToClipboard`）。
#[must_use]
pub fn plan(text: &str, env: &ClipboardEnv, runner: &dyn ClipboardRunner) -> ClipboardResult {
    let mut copied = false;

    // 1) 原生命令链（本仓无 NAPI 原生 API，直接走 pi 的命令回退面）。
    for (cmd, args) in platform_commands(env) {
        if runner
            .run(cmd, &args, Some(text), DEFAULT_TIMEOUT)
            .is_some()
        {
            copied = true;
            break;
        }
    }

    // 2) WSL：WT 走 OSC 52；否则 PowerShell Set-Clipboard（UTF-8 临时文件）。
    if !copied && env.platform == Platform::Other && env.is_wsl() {
        if env.wt_session {
            return match osc52(text) {
                Some(seq) => ClipboardResult::Osc52 { seq },
                None => ClipboardResult::Oversized,
            };
        }
        if copy_via_windows_clipboard(text, runner) {
            copied = true;
        }
    }

    let headless = env.platform == Platform::Other && !env.display && !env.wayland && !env.termux;
    if !copied {
        if env.remote || headless {
            return match osc52(text) {
                Some(seq) => ClipboardResult::Osc52 { seq },
                None => ClipboardResult::Oversized,
            };
        }
        return ClipboardResult::Failed(fail_reason(env));
    }

    // 本地已成功 + 远程会话 ⇒ 补发 OSC 52 到客户端（超大不阻断本地结果）。
    let osc52_seq = if env.remote { osc52(text) } else { None };
    ClipboardResult::Copied { osc52_seq }
}

fn platform_commands(env: &ClipboardEnv) -> Vec<(&'static str, Vec<&'static str>)> {
    match env.platform {
        Platform::Mac => vec![("pbcopy", vec![])],
        Platform::Windows => vec![("clip", vec![])],
        Platform::Other => {
            let mut out = Vec::new();
            if env.termux {
                out.push(("termux-clipboard-set", vec![]));
            }
            if env.wayland {
                out.push(("wl-copy", vec![]));
            }
            if env.display {
                out.push(("xclip", vec!["-selection", "clipboard"]));
                out.push(("xsel", vec!["--clipboard", "--input"]));
            }
            out
        }
    }
}

fn fail_reason(env: &ClipboardEnv) -> FailReason {
    if env.termux {
        FailReason::Termux
    } else if env.wayland {
        FailReason::Wayland
    } else if env.display {
        FailReason::X11
    } else {
        FailReason::Generic
    }
}

/// WSL 经 PowerShell `Set-Clipboard` 写 Windows 剪贴板（照 pi：UTF-8 临时文件 + `wslpath`）。
fn copy_via_windows_clipboard(text: &str, runner: &dyn ClipboardRunner) -> bool {
    let tmp = std::env::temp_dir().join(format!("soxbot-wsl-clip-{}.txt", unique_id()));
    let written = {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        use std::io::Write;
        match opts.open(&tmp) {
            Ok(mut f) => f.write_all(text.as_bytes()).is_ok(),
            Err(_) => return false,
        }
    };
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let _cleanup = Cleanup(tmp.clone());

    if !written {
        return false;
    }
    let raw = runner.run(
        "wslpath",
        &["-w", tmp.to_str().unwrap_or_default()],
        None,
        WSLPATH_TIMEOUT,
    );
    let win_path = match raw {
        Some(bytes) => String::from_utf8(bytes).unwrap_or_default(),
        None => return false,
    };
    let win_path = win_path.trim();
    if win_path.is_empty() {
        return false;
    }
    let script = format!(
        "Set-Clipboard -Value ([System.IO.File]::ReadAllText('{}', [System.Text.Encoding]::UTF8))",
        win_path.replace('\'', "''")
    );
    runner
        .run(
            "powershell.exe",
            &["-NoProfile", "-Command", &script],
            None,
            DEFAULT_TIMEOUT,
        )
        .is_some()
}

fn unique_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    format!(
        "{}-{}",
        std::process::id(),
        nanos ^ COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

// ─── 生产入口 + 测试注入（thread-local；缺省 = 环境检测 + RealRunner） ───

thread_local! {
    static INJECT: RefCell<Option<Inject>> = const { RefCell::new(None) };
}

struct Inject {
    env: ClipboardEnv,
    runner: Rc<dyn ClipboardRunner>,
}

/// 生产入口：读 thread-local 注入（测试）或环境检测。
#[must_use]
pub fn copy_action(text: &str) -> ClipboardResult {
    INJECT.with(|slot| match &*slot.borrow() {
        Some(inj) => plan(text, &inj.env, inj.runner.as_ref()),
        None => {
            let env = ClipboardEnv::detect();
            let runner = RealRunner;
            plan(text, &env, &runner)
        }
    })
}

/// 注入测试环境与 runner（仅测试用；生产路径不调用）。
#[doc(hidden)]
pub fn inject_for_test(env: ClipboardEnv, runner: Rc<dyn ClipboardRunner>) {
    INJECT.with(|slot| *slot.borrow_mut() = Some(Inject { env, runner }));
}

/// 清除测试注入（回生产路径）。
#[doc(hidden)]
pub fn clear_for_test() {
    INJECT.with(|slot| *slot.borrow_mut() = None);
}

#[allow(dead_code)]
const _MAX: usize = MAX_OSC52_ENCODED_LENGTH;

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct RecordingRunner {
        calls: RefCell<Vec<(String, Vec<String>, Option<String>)>>,
        outputs: RefCell<Vec<Option<Vec<u8>>>>,
    }

    impl RecordingRunner {
        fn new(results: Vec<Option<Vec<u8>>>) -> Self {
            Self {
                calls: RefCell::new(Vec::new()),
                outputs: RefCell::new(results),
            }
        }
        fn calls(&self) -> Vec<(String, Vec<String>, Option<String>)> {
            self.calls.borrow().clone()
        }
    }

    impl ClipboardRunner for RecordingRunner {
        fn run(
            &self,
            command: &str,
            args: &[&str],
            input: Option<&str>,
            _timeout: Duration,
        ) -> Option<Vec<u8>> {
            self.calls.borrow_mut().push((
                command.to_string(),
                args.iter().map(|s| (*s).to_string()).collect(),
                input.map(str::to_string),
            ));
            self.outputs.borrow_mut().remove(0)
        }
    }

    fn env_mac(remote: bool) -> ClipboardEnv {
        ClipboardEnv {
            platform: Platform::Mac,
            remote,
            ..ClipboardEnv::default()
        }
    }

    fn env_linux(display: bool, wayland: bool) -> ClipboardEnv {
        ClipboardEnv {
            platform: Platform::Other,
            display,
            wayland,
            ..ClipboardEnv::default()
        }
    }

    #[test]
    fn mac_pbcopy_success_no_remote() {
        let r = Rc::new(RecordingRunner::new(vec![Some(vec![])]));
        let res = plan("文本", &env_mac(false), r.as_ref());
        assert_eq!(res, ClipboardResult::Copied { osc52_seq: None });
        let calls = r.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "pbcopy");
        assert_eq!(calls[0].2.as_deref(), Some("文本"));
    }

    #[test]
    fn mac_pbcopy_fail_remote_emits_osc52() {
        let r = Rc::new(RecordingRunner::new(vec![None]));
        let res = plan("hello", &env_mac(true), r.as_ref());
        match res {
            ClipboardResult::Osc52 { seq } => {
                assert!(seq.starts_with("\u{1b}]52;c;"));
                assert!(seq.ends_with('\u{7}'));
            }
            other => panic!("expected Osc52, got {other:?}"),
        }
    }

    #[test]
    fn mac_pbcopy_fail_not_remote_reports_failure() {
        let r = Rc::new(RecordingRunner::new(vec![None]));
        let res = plan("hello", &env_mac(false), r.as_ref());
        assert_eq!(res, ClipboardResult::Failed(FailReason::Generic));
    }

    #[test]
    fn mac_success_remote_supplements_osc52() {
        let r = Rc::new(RecordingRunner::new(vec![Some(vec![])]));
        let res = plan("文本", &env_mac(true), r.as_ref());
        match res {
            ClipboardResult::Copied {
                osc52_seq: Some(seq),
            } => assert!(seq.starts_with("\u{1b}]52;c;")),
            other => panic!("expected Copied{{Some}}, got {other:?}"),
        }
    }

    #[test]
    fn linux_x11_uses_xclip_then_xsel() {
        let r = Rc::new(RecordingRunner::new(vec![None, Some(vec![])]));
        let res = plan("text", &env_linux(true, false), r.as_ref());
        assert_eq!(res, ClipboardResult::Copied { osc52_seq: None });
        let calls = r.calls();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].0, "xclip");
        assert_eq!(calls[1].0, "xsel");
    }

    #[test]
    fn linux_x11_all_fail_reports_x11() {
        let r = Rc::new(RecordingRunner::new(vec![None, None]));
        let res = plan("text", &env_linux(true, false), r.as_ref());
        assert_eq!(res, ClipboardResult::Failed(FailReason::X11));
    }

    #[test]
    fn linux_headless_falls_back_to_osc52() {
        let r = Rc::new(RecordingRunner::new(vec![]));
        let res = plan("text", &env_linux(false, false), r.as_ref());
        match res {
            ClipboardResult::Osc52 { seq } => assert!(seq.starts_with("\u{1b}]52;c;")),
            other => panic!("expected Osc52, got {other:?}"),
        }
    }

    #[test]
    fn linux_wayland_prefers_wl_copy() {
        let r = Rc::new(RecordingRunner::new(vec![Some(vec![])]));
        let res = plan("text", &env_linux(false, true), r.as_ref());
        assert_eq!(res, ClipboardResult::Copied { osc52_seq: None });
        assert_eq!(r.calls()[0].0, "wl-copy");
    }

    #[test]
    fn wsl_with_wt_session_uses_osc52() {
        let env = ClipboardEnv {
            platform: Platform::Other,
            wt_session: true,
            wsl_env_marker: true,
            ..ClipboardEnv::default()
        };
        let r = Rc::new(RecordingRunner::new(vec![]));
        let res = plan("text", &env, r.as_ref());
        match res {
            ClipboardResult::Osc52 { seq } => assert!(seq.starts_with("\u{1b}]52;c;")),
            other => panic!("expected Osc52, got {other:?}"),
        }
        assert!(r.calls().is_empty(), "WT 分支不得 spawn 命令");
    }

    #[test]
    fn oversized_headless_osc52() {
        let big = "x".repeat(80_000); // base64 > 100_000
        let r = Rc::new(RecordingRunner::new(vec![]));
        let res = plan(&big, &env_linux(false, false), r.as_ref());
        assert_eq!(res, ClipboardResult::Oversized);
    }

    // ─── RealRunner 机械测试（无害命令，不碰剪贴板；拉回 coverage 门禁区域覆盖） ───

    /// spawn 成功 + stdin 喂入 + stdout 收集（`cat` 回显）。
    #[test]
    fn real_runner_spawn_success_captures_stdout() {
        let out = RealRunner.run("cat", &[], Some("你好"), Duration::from_secs(5));
        assert_eq!(out.as_deref(), Some("你好".as_bytes()));
    }

    /// 退出码非 0 ⇒ `None`（pi：非 0 = 失败）。
    #[test]
    fn real_runner_nonzero_exit_is_none() {
        let out = RealRunner.run("false", &[], None, Duration::from_secs(5));
        assert_eq!(out, None);
    }

    /// 命令不存在 ⇒ `None`（spawn 错误吞掉为失败，不 panic）。
    #[test]
    fn real_runner_spawn_error_is_none() {
        let out = RealRunner.run(
            "soxbot-no-such-binary-xyz",
            &[],
            None,
            Duration::from_secs(5),
        );
        assert_eq!(out, None);
    }

    /// 超时 ⇒ SIGKILL + `None`（50 ms 超时杀 10 s sleep；不等待满 10 s）。
    #[test]
    fn real_runner_timeout_kills() {
        let start = std::time::Instant::now();
        let out = RealRunner.run("sleep", &["10"], None, Duration::from_millis(50));
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "超时杀不得等满命令时长"
        );
        assert_eq!(out, None);
    }

    /// stdout 超限 ⇒ 截断为失败 `None`（cap 后 1 字节即触发）。
    #[test]
    fn real_runner_oversized_stdout_is_none() {
        // `head -c` 产生 51 MiB 流，cap=50 MiB ⇒ 超限 ⇒ None（约 1 s，机械可控）。
        let out = RealRunner.run(
            "head",
            &["-c", "52428801", "/dev/zero"],
            None,
            Duration::from_secs(30),
        );
        assert_eq!(out, None);
    }

    /// WSL 分支：PowerShell 失败 ⇒ headless 落 OSC 52 兜底（决策树第三层）。
    #[test]
    fn wsl_powershell_fail_falls_back_to_osc52() {
        let env = ClipboardEnv {
            platform: Platform::Other,
            wsl_env_marker: true,
            ..ClipboardEnv::default()
        };
        let r = Rc::new(RecordingRunner::new(vec![
            Some(b"C:\\tmp\\x.txt\n".to_vec()),
            None,
        ]));
        let res = plan("text", &env, r.as_ref());
        match res {
            ClipboardResult::Osc52 { seq } => assert!(seq.starts_with("\u{1b}]52;c;")),
            other => panic!("expected Osc52 fallback, got {other:?}"),
        }
        let calls = r.calls();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].0, "wslpath");
        assert_eq!(calls[0].1.first().map(String::as_str), Some("-w"));
        assert!(calls[0].1[1].contains("soxbot-wsl-clip-"));
        assert!(calls[0].2.is_none(), "wslpath 走参数不走 stdin");
        assert_eq!(calls[1].0, "powershell.exe");
        assert!(calls[1].1.contains(&"-NoProfile".to_string()));
    }
}
