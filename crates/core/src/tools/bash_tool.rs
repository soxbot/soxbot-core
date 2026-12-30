//! `bash` 工具：shell 执行（§4.6 ★ **不受路径沙箱约束**，审批是唯一闸门）。
//!
//! 安全边界（§4.6 显式声明，防虚假安全感）：
//! - bash 可经 `cd`、重定向、子 shell 读写 workspace 之外——**M1a 不做越界检测**；
//! - 每次执行前必须经 `ApprovalGate` 审批；拒绝 ⇒ **绝不执行**（审批回落：换方案或上报）；
//! - bash 越界检测/告警 → M1b。
//!
//! 执行语义（裁定 #4）：`sh -c`，cwd = workspace root；捕获 stdout/stderr/exit code；
//! 超时（默认 120s，try_wait 轮询 + **整组**终止）；单流输出限长 64KB 截断+标记。
//!
//! **#174 修正（业主实测「gate.sh coverage 卡住」事故）**：
//! - P0-1：spawn 走 [`super::proc::spawn_shell`]（自成进程组）⇒ 超时/取消**杀整组**，
//!   不再只杀 `sh` 而让 `cargo`/`rustc` 逃逸占住管道与构建锁；
//! - P0-2：超时分支**不再丢弃已捕获输出**——带上限收尸读线程，把「已运行 Ns +
//!   已产生的 stdout/stderr」交回模型（旧实现先 `return Err` 再 join，日志全丢）；
//! - P0-5：`cancel: &AtomicBool` 接入既有 20ms 轮询节拍 ⇒ 取消**真的会停子进程**
//!   （旧实现 `cancel_running` 只把 UI 脱离 running 态，子进程照跑）。

use std::io::Read;
// `signal()` 是 Unix 专属（M1a 只服务类 Unix；Windows 走 code 分支）。
#[cfg(unix)]
use std::os::unix::process::ExitStatusExt as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::Deserialize;

use super::approval::ApprovalGate;
use super::error::{ToolError, ToolErrorCode, ToolErrorKind};
use super::proc::{DRAIN_TIMEOUT, KILL_GRACE, spawn_shell, terminate_group};
use super::sandbox::PathSandbox;

/// 默认超时（裁定 #4）。
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);
/// 单流（stdout/stderr）输出上限。
const STREAM_LIMIT: usize = 64 * 1024;

#[derive(Debug, Deserialize)]
pub struct BashParams {
    pub command: String,
    /// #174 P0-4：单次执行超时（秒，选填）。
    ///
    /// 旧实现**只有 `command` 一个参数**，但超时文案却写「加超时参数」——模型会去传一个
    /// 不存在的参数，白白浪费一轮（宣称与实现漂移）。此处补齐参数，并让文案与实现一致。
    /// 缺省 ⇒ 用 [`BashConfig::timeout`]；上限 [`MAX_TIMEOUT_SECS`]（防「一个命令挂一天」）。
    #[serde(default)]
    pub timeout: Option<u64>,
}

/// #174 P0-4：`timeout` 参数上限（秒）。超出即**收紧**到该值（并在输出里如实告知）。
pub const MAX_TIMEOUT_SECS: u64 = 3600;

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

/// 执行 bash：审批 → spawn → 超时/取消轮询 → 收集输出。
///
/// `cancel` = 会话取消标志（#174 P0-5）；取消 ⇒ 整组终止 + `BashFailed`（可操作文案）。
pub fn execute(
    sandbox: &PathSandbox,
    gate: &dyn ApprovalGate,
    p: BashParams,
    cfg: &BashConfig,
    cancel: &AtomicBool,
    // #169 T4-E：生效语言（错误文案取词；AC-7）。
    lang: crate::i18n::Lang,
) -> Result<String, ToolError> {
    let cmd = p.command.trim();
    if cmd.is_empty() {
        return Err(ToolError::new(
            ToolErrorCode::InvalidParams,
            ToolErrorKind::CommandEmpty,
        ));
    }

    // ★ §4.6：bash 不做路径沙箱校验（可越界）；审批是唯一闸门。
    // #99-T3：附读写/越界评估（策略闸门据此放行/拒绝/提示留痕）。
    let assessment = crate::tools::bash_assess::assess_bash(cmd);
    match gate.approve_bash_assessed(cmd, &assessment) {
        crate::tools::approval::Decision::Deny { reason } => {
            return Err(ToolError::new(
                ToolErrorCode::BashDenied,
                ToolErrorKind::BashDenied {
                    reason: reason.to_string(),
                },
            ));
        }
        crate::tools::approval::Decision::Allow => {}
    }

    // #174 P0-1：自成进程组 + stdin 置空（详见 [`super::proc`]）。
    let mut child = spawn_shell(cmd, sandbox.root()).map_err(|e| {
        ToolError::new(
            ToolErrorCode::BashFailed,
            ToolErrorKind::SpawnShFailed {
                arg: sandbox.root().display().to_string(),
                source: e.to_string(),
            },
        )
    })?;
    // 组长 pid = pgid（spawn_shell 保证）——超时/取消时的回收单位。
    let pgid = child.id();

    // 管道读取放独立线程——防子进程写满管道而父进程只顾轮询造成的死锁。
    let mut stdout_pipe = child.stdout.take().expect("stdout 已 piped");
    let mut stderr_pipe = child.stderr.take().expect("stderr 已 piped");
    let stdout_handle = std::thread::spawn(move || read_capped(&mut stdout_pipe, lang));
    let stderr_handle = std::thread::spawn(move || read_capped(&mut stderr_pipe, lang));

    let started = Instant::now();
    // #174 P0-4：单次调用可覆盖超时（缺省 = config）；上限收紧并留痕。
    let mut effective_timeout = cfg.timeout;
    let mut timeout_note = String::new();
    if let Some(secs) = p.timeout {
        let capped = secs.min(MAX_TIMEOUT_SECS);
        if capped != secs {
            // T4-E：提示语入表（zh 面逐字节不变：AC-10）。
            timeout_note = crate::i18n::Key::TeMsgTimeoutCapped
                .render(lang, &[&secs.to_string(), &capped.to_string()]);
        }
        effective_timeout = Duration::from_secs(capped);
    }
    let deadline = started + effective_timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                // #174 P0-5：取消检查与 20ms 轮询同拍（零额外开销）。
                if cancel.load(Ordering::SeqCst) {
                    return Err(abort_with_output(
                        ToolErrorKind::BashCancelled,
                        lang,
                        pgid,
                        &mut child,
                        stdout_handle,
                        stderr_handle,
                        started.elapsed(),
                    ));
                }
                if Instant::now() >= deadline {
                    // #174 P0-2：先整组收尸、再**带输出**返回（旧实现把日志全丢了）。
                    return Err(abort_with_output(
                        ToolErrorKind::BashTimedOut {
                            secs: effective_timeout.as_secs().to_string(),
                        },
                        lang,
                        pgid,
                        &mut child,
                        stdout_handle,
                        stderr_handle,
                        started.elapsed(),
                    ));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => {
                let _ = terminate_group(pgid, KILL_GRACE);
                return Err(ToolError::new(
                    ToolErrorCode::BashFailed,
                    ToolErrorKind::BashWaitFailed {
                        source: e.to_string(),
                    },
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
            ToolErrorKind::BashSignaled {
                timeout_note: timeout_note.to_string(),
                signal: sig.to_string(),
                stdout,
                stderr,
            },
        ));
    }
    let code = status.code().unwrap_or(-1);
    Ok(format!(
        "{timeout_note}exit: {code}\n--- stdout ---\n{stdout}--- stderr ---\n{stderr}"
    ))
}

/// #174 P0-2：整组终止 + **带上限收尸** + 把已产生输出并入错误文案。
///
/// 为何必须带输出：旧超时分支在 `join()` 之前 `return Err`，97KB 已捕获日志被丢弃，
/// 模型只看到「超时被终止」——这正是「一直等不到结果」最直接的来源（结果产生了但被丢）。
fn abort_with_output(
    reason: ToolErrorKind,
    lang: crate::i18n::Lang,
    pgid: u32,
    child: &mut std::process::Child,
    stdout_handle: std::thread::JoinHandle<String>,
    stderr_handle: std::thread::JoinHandle<String>,
    elapsed: Duration,
) -> ToolError {
    // ① 整组 TERM → 宽限 → KILL（后代一并回收，管道写端随之关闭）。
    terminate_group(pgid, KILL_GRACE);
    // ② 组长回收（避免 zombie）；组已死 ⇒ 立即返回。
    let _ = child.wait();
    // ③ 带上限收尸：正常情况下管道已 EOF，join 毫秒级返回；
    //    极端情况（有后代脱离进程组仍握管道）在此走 deadline，**绝不永久阻塞**。
    let stdout = join_with_deadline(stdout_handle, DRAIN_TIMEOUT, lang);
    let stderr = join_with_deadline(stderr_handle, DRAIN_TIMEOUT, lang);
    // T4-E：三段载荷（reason / 时长 / 输出）交给 `ToolErrorKind` 渲染——
    // 旧实现在**这里**拼串，语种一换就是「英文模板 + 中文拼接」（§23.2）。
    let outputs = if stdout.is_empty() && stderr.is_empty() {
        None
    } else {
        Some((stdout, stderr))
    };
    ToolError::new(
        ToolErrorCode::BashFailed,
        ToolErrorKind::BashAbort {
            reason: reason.message(lang),
            elapsed: format!("{:.1}", elapsed.as_secs_f64()),
            outputs,
        },
    )
}

/// 收尸线程：带上限等待；超时则该流以「未取到」标记返回（不 panic、不永久阻塞）。
fn join_with_deadline(
    handle: std::thread::JoinHandle<String>,
    timeout: Duration,
    lang: crate::i18n::Lang,
) -> String {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(handle.join().unwrap_or_default());
    });
    match super::proc::recv_with_deadline(&rx, timeout) {
        Some(s) => s,
        None => crate::i18n::Key::TlBashStreamHang
            .render(lang, &[&format!("{timeout:?}", timeout = timeout)]),
    }
}

/// 读管道至流上限（超出丢弃后续，附截断标记）。
fn read_capped(pipe: &mut impl Read, lang: crate::i18n::Lang) -> String {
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
        text.push_str(
            &crate::i18n::Key::TlBashStreamTrunc.render(lang, &[&STREAM_LIMIT.to_string()]),
        );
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

    /// 未取消的 `cancel`（既有用例统一用它——P0-5 接缝不改变旧语义）。
    fn not_cancelled() -> AtomicBool {
        AtomicBool::new(false)
    }

    fn run(s: &PathSandbox, gate: &dyn ApprovalGate, cmd: &str) -> Result<String, ToolError> {
        execute(
            s,
            gate,
            BashParams {
                command: cmd.into(),
                timeout: None,
            },
            &BashConfig::default(),
            &not_cancelled(),
            crate::i18n::Lang::Zh,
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
        assert!(
            err.message
                .message(crate::i18n::Lang::Zh)
                .contains("用户在弹窗中点击了拒绝"),
            "{err}"
        );
        assert!(!target.exists(), "拒绝后未执行");
    }

    /// TC-AC5-1（bash）：stderr 与非零 exit code 捕获（结果可见，不算硬错误）。
    #[cfg(unix)]
    // #223 M3（Windows port）：依赖 POSIX shell 语义（sh 命令 / 信号 / 管道 / 退出码），Windows 的 shell 是 PowerShell ⇒ 仅 Unix。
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
                timeout: None,
            },
            &BashConfig {
                timeout: Duration::from_millis(500),
            },
            &not_cancelled(),
            crate::i18n::Lang::Zh,
        )
        .expect_err("超时必杀");
        assert_eq!(err.code, ToolErrorCode::BashFailed);
        assert!(
            err.message.message(crate::i18n::Lang::Zh).contains("超时"),
            "{err}"
        );
    }

    /// #174 P0-2（核心回归）：超时**不得丢弃已产生的输出**。
    ///
    /// 旧实现在 `join()` 之前 `return Err` ⇒ 已捕获的 stdout/stderr 全丢，模型只看到
    /// 一句「超时被终止」（事故里 97KB 日志就是这么丢的）。
    #[test]
    fn p0_2_timeout_preserves_captured_output() {
        let (_d, s) = fixture();
        let err = execute(
            &s,
            &AllowAllGate,
            BashParams {
                // 先吐一行再挂住 ⇒ 超时前已有输出。
                command: "echo BEFORE-TIMEOUT; sleep 30".into(),
                timeout: None,
            },
            &BashConfig {
                timeout: Duration::from_millis(700),
            },
            &not_cancelled(),
            crate::i18n::Lang::Zh,
        )
        .expect_err("超时必杀");
        assert_eq!(err.code, ToolErrorCode::BashFailed);
        assert!(
            err.message
                .message(crate::i18n::Lang::Zh)
                .contains("BEFORE-TIMEOUT"),
            "超时错误必须带回已产生的输出：{err}"
        );
        assert!(
            err.message
                .message(crate::i18n::Lang::Zh)
                .contains("终止前已产生的输出"),
            "应有明确的输出段标记：{err}"
        );
        assert!(
            err.message
                .message(crate::i18n::Lang::Zh)
                .contains("已运行"),
            "应说明已运行时长（可诊断性）：{err}"
        );
    }

    /// #174 P0-1（回归）：超时后**孙进程不得存活**（旧实现只杀 `sh`）。
    #[cfg(unix)]
    #[test]
    fn p0_1_timeout_leaves_no_orphan_children() {
        let (d, s) = fixture();
        let marker = d.path().join("grandchild.pid");
        // sh 派生一个后代并把它的 pid 写盘；sh 自己被超时杀掉后，后代必须也已死。
        let err = execute(
            &s,
            &AllowAllGate,
            BashParams {
                command: format!("sh -c 'echo $$ > {}; sleep 60' & wait", marker.display()),
                timeout: None,
            },
            &BashConfig {
                timeout: Duration::from_millis(700),
            },
            &not_cancelled(),
            crate::i18n::Lang::Zh,
        )
        .expect_err("超时必杀");
        assert_eq!(err.code, ToolErrorCode::BashFailed);
        // 读后代 pid，并断言它已不存在（kill -0 失败）。
        let pid_text = std::fs::read_to_string(&marker).expect("后代应已写下 pid");
        let pid: u32 = pid_text.trim().parse().expect("pid 应为数字");
        // 允许极短竞态：轮询至最多 3s 确认死亡。
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let alive = std::process::Command::new("kill")
                .arg("-0")
                .arg(pid.to_string())
                .output()
                .expect("kill -0")
                .status
                .success();
            if !alive {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "孙进程 {pid} 在超时后仍存活（P0-1 回归：必须整组终止）"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// #174 P0-5：`cancel` 置位 ⇒ 子进程被终止并返回「已被取消」。
    #[cfg(unix)]
    // #223 M3（Windows port）：依赖 POSIX shell 语义（sh 命令 / 信号 / 管道 / 退出码），Windows 的 shell 是 PowerShell ⇒ 仅 Unix。
    #[test]
    fn p0_5_cancel_terminates_child() {
        let (_d, s) = fixture();
        let cancel = AtomicBool::new(false);
        // 另一个线程在 300ms 后置位取消。
        let flag = &cancel;
        std::thread::scope(|scope| {
            scope.spawn(move || {
                std::thread::sleep(Duration::from_millis(300));
                flag.store(true, Ordering::SeqCst);
            });
            let started = Instant::now();
            let err = execute(
                &s,
                &AllowAllGate,
                BashParams {
                    command: "echo STARTED; sleep 60".into(),
                    timeout: None,
                },
                &BashConfig::default(),
                &cancel,
                crate::i18n::Lang::Zh,
            )
            .expect_err("取消必终止");
            assert_eq!(err.code, ToolErrorCode::BashFailed);
            assert!(
                err.message
                    .message(crate::i18n::Lang::Zh)
                    .contains("已被取消"),
                "{err}"
            );
            assert!(
                err.message
                    .message(crate::i18n::Lang::Zh)
                    .contains("STARTED"),
                "取消时也应带回已产生的输出：{err}"
            );
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "取消必须在超时之前生效（否则等于没接 cancel）"
            );
        });
    }

    /// #174 P0-4：`timeout` 参数生效（覆盖 config 缺省值）。
    #[cfg(unix)]
    // #223 M3（Windows port）：依赖 POSIX shell 语义（sh 命令 / 信号 / 管道 / 退出码），Windows 的 shell 是 PowerShell ⇒ 仅 Unix。
    #[test]
    fn p0_4_per_call_timeout_overrides_config() {
        let (_d, s) = fixture();
        let started = Instant::now();
        let err = execute(
            &s,
            &AllowAllGate,
            BashParams {
                command: "sleep 60".into(),
                // 显式 1s（config 缺省是 120s ⇒ 若不是参数生效，本用例会挂 60s）。
                timeout: Some(1),
            },
            &BashConfig::default(),
            &not_cancelled(),
            crate::i18n::Lang::Zh,
        )
        .expect_err("应超时");
        assert_eq!(err.code, ToolErrorCode::BashFailed);
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "timeout 参数必须真正生效，实际耗时 {:?}",
            started.elapsed()
        );
    }

    /// #174 P0-4：`timeout` 超上限 ⇒ 收紧到 `MAX_TIMEOUT_SECS` 并在输出里如实告知。
    #[test]
    fn p0_4_timeout_above_cap_is_clamped_and_disclosed() {
        let (_d, s) = fixture();
        let out = execute(
            &s,
            &AllowAllGate,
            BashParams {
                command: "echo ok".into(),
                timeout: Some(MAX_TIMEOUT_SECS + 1),
            },
            &BashConfig::default(),
            &not_cancelled(),
            crate::i18n::Lang::Zh,
        )
        .expect("echo 应立即完成");
        assert!(out.contains("收紧"), "超上限必须留痕：{out}");
        assert!(out.contains("exit: 0"), "{out}");
    }

    /// #174 P0-4（schema 一致性）：`timeout` 参数在 schema 里真实存在——
    /// 旧超时文案说「加超时参数」但 schema 没有该参数（宣称与实现漂移）。
    ///
    /// 业主 2026-11：`timeout` 在 schema 里升为 **required**（提示模型必须给出超时秒数），
    /// 解析层仍保持 `Option`——行为是「提示优先、缺省兑底」（不能因模型漏传参数
    /// 让整轮报错中断）。
    #[test]
    fn p0_4_schema_declares_timeout_param() {
        let def = crate::tools::registry::tool_defs()
            .into_iter()
            .find(|d| d.name == "bash")
            .expect("bash 工具应在表中");
        assert!(
            def.parameters_schema["properties"]["timeout"].is_object(),
            "schema 必须声明 timeout 参数：{}",
            def.parameters_schema
        );
        let req = def.parameters_schema["required"]
            .as_array()
            .expect("required 必须是数组");
        assert!(
            req.iter().any(|v| v == "command") && req.iter().any(|v| v == "timeout"),
            "required 必须同时包含 command 与 timeout：{}",
            def.parameters_schema
        );
    }

    /// 空命令 ⇒ InvalidParams（审批前即拒）。
    #[test]
    fn empty_command_rejected() {
        let (_d, s) = fixture();
        let err = run(&s, &DenyBashGate, "   ").expect_err("空命令");
        assert_eq!(err.code, ToolErrorCode::InvalidParams);
    }

    /// 输出限长：单流超 64KB ⇒ 截断 + 标记（裁定 #4）。
    #[cfg(unix)]
    // #223 M3（Windows port）：依赖 POSIX shell 语义（sh 命令 / 信号 / 管道 / 退出码），Windows 的 shell 是 PowerShell ⇒ 仅 Unix。
    #[test]
    fn output_truncated_at_limit() {
        let (_d, s) = fixture();
        let out = run(&s, &AllowAllGate, "yes soxbot | head -c 200000").expect("应执行");
        assert!(out.contains("已截断"), "{out}");
        assert!(out.len() < 200_000, "输出必须被限长");
    }

    /// cwd = workspace root（裁定 #4）：pwd 指向沙箱根。
    #[cfg(unix)]
    // #223 M3（Windows port）：依赖 POSIX shell 语义（sh 命令 / 信号 / 管道 / 退出码），Windows 的 shell 是 PowerShell ⇒ 仅 Unix。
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
        assert!(
            err.message
                .message(crate::i18n::Lang::Zh)
                .contains("fs/search"),
            "{err}"
        );
        assert!(
            err.message
                .message(crate::i18n::Lang::Zh)
                .contains("交付契约"),
            "{err}"
        );
    }

    /// 信号终止分支：kill -9 $$ ⇒ BashFailed（Unix 专属分支，kill 由自身发出的可测路径）。
    #[test]
    #[cfg(unix)]
    fn signal_termination_is_bash_failed() {
        let (_d, s) = fixture();
        let err = run(&s, &AllowAllGate, "kill -9 $$").expect_err("信号终止");
        assert_eq!(err.code, ToolErrorCode::BashFailed);
        assert!(
            err.message.message(crate::i18n::Lang::Zh).contains("信号"),
            "{err}"
        );
    }
}
