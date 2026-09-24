//! `bash` 工具：shell 执行（§4.6 ★ **不受路径沙箱约束**，审批是唯一闸门）。
//!
//! 安全边界（§4.6 显式声明，防虚假安全感）：
//! - bash 可经 `cd`、重定向、子 shell 读写 workspace 之外——**M1a 不做越界检测**；
//! - 每次执行前必须经 `ApprovalGate` 审批；拒绝 ⇒ **绝不执行**（审批回落：换方案或上报）；
//! - bash 越界检测/告警 → M1b。
//!
//! 执行语义（裁定 #4）：`sh -c`，cwd = workspace root；捕获 stdout/stderr/exit code；
//! 超时（默认 120s，try_wait 轮询 + kill）；单流输出限长 64KB 截断+标记。

use std::io::Read;
use std::process::{Command, Stdio};
// `signal()` 是 Unix 专属（M1a 只服务类 Unix；Windows 走 code 分支）。
#[cfg(unix)]
use std::os::unix::process::ExitStatusExt as _;
use std::time::{Duration, Instant};

use serde::Deserialize;

use super::approval::ApprovalGate;
use super::error::{ToolError, ToolErrorCode};
use super::sandbox::PathSandbox;

/// 默认超时（裁定 #4）。
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);
/// 单流（stdout/stderr）输出上限。
const STREAM_LIMIT: usize = 64 * 1024;

#[derive(Debug, Deserialize)]
pub struct BashParams {
    pub command: String,
}

/// bash 执行配置（M1a：仅超时可配）。
#[derive(Debug, Clone, Copy)]
pub struct BashConfig {
    pub timeout: Duration,
}

impl Default for BashConfig {
    fn default() -> Self {
        Self {
            timeout: DEFAULT_TIMEOUT,
        }
    }
}

/// 执行 bash：审批 → spawn → 超时轮询 → 收集输出。
pub fn execute(
    sandbox: &PathSandbox,
    gate: &dyn ApprovalGate,
    p: BashParams,
    cfg: &BashConfig,
) -> Result<String, ToolError> {
    let cmd = p.command.trim();
    if cmd.is_empty() {
        return Err(ToolError::new(
            ToolErrorCode::InvalidParams,
            "command 不能为空",
        ));
    }

    // ★ §4.6：bash 不做路径沙箱校验（可越界）；审批是唯一闸门。
    // #99-T3：附读写/越界评估（策略闸门据此放行/拒绝/提示留痕）。
    let assessment = crate::tools::bash_assess::assess_bash(cmd);
    match gate.approve_bash_assessed(cmd, &assessment) {
        crate::tools::approval::Decision::Deny { reason } => {
            return Err(ToolError::new(
                ToolErrorCode::BashDenied,
                format!("bash 执行被审批拒绝：{reason}"),
            ));
        }
        crate::tools::approval::Decision::Allow => {}
    }

    let mut child = Command::new("sh")
        .arg("-c")
        .arg(cmd)
        .current_dir(sandbox.root())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            ToolError::new(
                ToolErrorCode::BashFailed,
                format!("无法启动 sh（cwd={}）：{e}", sandbox.root().display()),
            )
        })?;

    // 管道读取放独立线程——防子进程写满管道而父进程只顾轮询造成的死锁。
    let mut stdout_pipe = child.stdout.take().expect("stdout 已 piped");
    let mut stderr_pipe = child.stderr.take().expect("stderr 已 piped");
    let stdout_handle = std::thread::spawn(move || read_capped(&mut stdout_pipe));
    let stderr_handle = std::thread::spawn(move || read_capped(&mut stderr_pipe));

    let deadline = Instant::now() + cfg.timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(ToolError::new(
                        ToolErrorCode::BashFailed,
                        format!(
                            "bash 超时被终止（>{}s）：请拆小命令或加超时参数",
                            cfg.timeout.as_secs()
                        ),
                    ));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => {
                return Err(ToolError::new(
                    ToolErrorCode::BashFailed,
                    format!("bash 等待失败：{e}"),
                ));
            }
        }
    };

    let stdout = stdout_handle.join().unwrap_or_default();
    let stderr = stderr_handle.join().unwrap_or_default();

    #[cfg(unix)]
    if let Some(sig) = status.signal() {
        return Err(ToolError::new(
            ToolErrorCode::BashFailed,
            format!("bash 被信号 {sig} 终止"),
        ));
    }
    let code = status.code().unwrap_or(-1);
    Ok(format!(
        "exit: {code}\n--- stdout ---\n{stdout}--- stderr ---\n{stderr}"
    ))
}

/// 读管道至流上限（超出丢弃后续，附截断标记）。
fn read_capped(pipe: &mut impl Read) -> String {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        match pipe.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                if buf.len() < STREAM_LIMIT {
                    let take = n.min(STREAM_LIMIT - buf.len());
                    buf.extend_from_slice(&chunk[..take]);
                }
            }
            Err(_) => break,
        }
    }
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    if buf.len() >= STREAM_LIMIT {
        text.push_str(&format!("\n…[已截断：超过 {STREAM_LIMIT} 字节]"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::approval::{AllowAllGate, Decision, DenyBashGate};

    fn fixture() -> (tempfile::TempDir, PathSandbox) {
        let d = tempfile::tempdir().expect("tmpdir");
        let s = PathSandbox::new(d.path()).expect("沙箱");
        (d, s)
    }

    fn run(s: &PathSandbox, gate: &dyn ApprovalGate, cmd: &str) -> Result<String, ToolError> {
        execute(
            s,
            gate,
            BashParams {
                command: cmd.into(),
            },
            &BashConfig::default(),
        )
    }

    /// TC-AC5-5（`-a` 语义）：AllowAll ⇒ 执行 + stdout/exit code 捕获。
    #[test]
    fn tc_ac5_5_allow_all_executes_and_captures() {
        let (_d, s) = fixture();
        let out = run(&s, &AllowAllGate, "echo hello-bash").expect("应执行");
        assert!(out.contains("exit: 0"), "{out}");
        assert!(out.contains("hello-bash"), "{out}");
    }

    /// TC-AC5-4（`-p` 语义）：DenyBash ⇒ 拒绝且不执行（无副作用）。
    #[test]
    fn tc_ac5_4_deny_bash_never_executes() {
        let (d, s) = fixture();
        let err = run(
            &s,
            &DenyBashGate,
            &format!("echo x > {}", d.path().join("side-effect.txt").display()),
        )
        .expect_err("默认策略必拒");
        assert_eq!(err.code, ToolErrorCode::BashDenied);
        assert!(
            !d.path().join("side-effect.txt").exists(),
            "拒绝后绝不能执行（副作用必须为零）"
        );
    }

    /// TC-AC5-3（交互态拒绝语义）：自定义 gate Deny ⇒ 不执行 + 理由透传。
    #[test]
    fn tc_ac5_3_interactive_deny_blocks_execution() {
        let (d, s) = fixture();
        struct InteractiveDeny;
        impl ApprovalGate for InteractiveDeny {
            fn approve_bash(&self, _c: &str) -> Decision {
                Decision::Deny {
                    reason: "用户在弹窗中点击了拒绝".into(),
                }
            }
        }
        let target = d.path().join("denied.txt");
        let err = run(
            &s,
            &InteractiveDeny,
            &format!("echo no > {}", target.display()),
        )
        .expect_err("拒绝必达");
        assert_eq!(err.code, ToolErrorCode::BashDenied);
        assert!(err.message.contains("用户在弹窗中点击了拒绝"), "{err}");
        assert!(!target.exists(), "拒绝后未执行");
    }

    /// TC-AC5-1（bash）：stderr 与非零 exit code 捕获（结果可见，不算硬错误）。
    #[test]
    fn tc_ac5_1_stderr_and_exit_code_captured() {
        let (_d, s) = fixture();
        let out = run(&s, &AllowAllGate, "echo oops >&2; exit 3").expect("应执行");
        assert!(out.contains("exit: 3"), "{out}");
        assert!(out.contains("oops"), "{out}");
    }

    /// bash 不受沙箱约束（§4.6 ★ 声明测试）：读 workspace 外文件畅通且不经沙箱。
    #[test]
    fn bash_is_not_path_sandboxed_by_declaration() {
        let (_d, s) = fixture();
        let outside = tempfile::tempdir().expect("外部 tmpdir");
        std::fs::write(outside.path().join("outside.txt"), "OUTSIDE-CONTENT").expect("外部文件");
        let out = run(
            &s,
            &AllowAllGate,
            &format!("cat {}", outside.path().join("outside.txt").display()),
        )
        .expect("bash 可越界（声明测试——审批是唯一防线）");
        assert!(out.contains("OUTSIDE-CONTENT"), "{out}");
    }

    /// 超时 kill：sleep 超过 1s 上限 ⇒ BashFailed + 超时文案（裁定 #4）。
    #[test]
    fn timeout_kills_process() {
        let (_d, s) = fixture();
        let err = execute(
            &s,
            &AllowAllGate,
            BashParams {
                command: "sleep 30".into(),
            },
            &BashConfig {
                timeout: Duration::from_millis(500),
            },
        )
        .expect_err("超时必杀");
        assert_eq!(err.code, ToolErrorCode::BashFailed);
        assert!(err.message.contains("超时"), "{err}");
    }

    /// 空命令 ⇒ InvalidParams（审批前即拒）。
    #[test]
    fn empty_command_rejected() {
        let (_d, s) = fixture();
        let err = run(&s, &DenyBashGate, "   ").expect_err("空命令");
        assert_eq!(err.code, ToolErrorCode::InvalidParams);
    }

    /// 输出限长：单流超 64KB ⇒ 截断 + 标记（裁定 #4）。
    #[test]
    fn output_truncated_at_limit() {
        let (_d, s) = fixture();
        let out = run(&s, &AllowAllGate, "yes soxbot | head -c 200000").expect("应执行");
        assert!(out.contains("已截断"), "{out}");
        assert!(out.len() < 200_000, "输出必须被限长");
    }

    /// cwd = workspace root（裁定 #4）：pwd 指向沙箱根。
    #[test]
    fn cwd_is_workspace_root() {
        let (d, s) = fixture();
        let out = run(&s, &AllowAllGate, "pwd").expect("应执行");
        let root = std::fs::canonicalize(d.path()).expect("canonicalize");
        assert!(out.contains(&root.display().to_string()), "{out}");
    }

    /// DenyBashGate 的 reason 在错误里可读（审批回落语义，裁定 #6）。
    #[test]
    fn deny_reason_is_actionable() {
        let (_d, s) = fixture();
        let err = run(&s, &DenyBashGate, "ls").expect_err("必拒");
        assert!(err.message.contains("fs/search"), "{err}");
        assert!(err.message.contains("交付契约"), "{err}");
    }

    /// 信号终止分支：kill -9 $$ ⇒ BashFailed（Unix 专属分支，kill 由自身发出的可测路径）。
    #[test]
    #[cfg(unix)]
    fn signal_termination_is_bash_failed() {
        let (_d, s) = fixture();
        let err = run(&s, &AllowAllGate, "kill -9 $$").expect_err("信号终止");
        assert_eq!(err.code, ToolErrorCode::BashFailed);
        assert!(err.message.contains("信号"), "{err}");
    }
}
