//! `soxbot` 可执行入口（T9 dispatch）。
//!
//! 行为矩阵（裁定 #5/#6/#7）：`--init` 幂等生成；`-p` 装配后明确「执行循环未接线
//! （T12）」exit 3（不伪造 3 项契约、不静默成功）；`runtime start/status` 接 T2
//! lifecycle、`stop/restart/logs` 报「daemon 全功能任务」exit 3；默认进入 TUI（自动拉起
//! Runtime）；`--version` 打印占位值。

use soxbot_cli::{
    BootstrapAction, Command, EXIT_RUNTIME_NOT_WIRED, RuntimeSub, parse_args, run_init,
    tui_bootstrap, version_line,
};
use soxbot_runtime::lifecycle::{self, SocketProbe, StartOutcome};
use soxbot_runtime::paths::RuntimePaths;
use soxbot_shell_tui::backend::{Key, Terminal};
use soxbot_shell_tui::render::StreamBuffer;
use soxbot_shell_tui::state::StateMachine;

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let command = match parse_args(&argv) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("soxbot: {e}");
            std::process::exit(2);
        }
    };
    match command {
        Command::Version => println!("{}", version_line()),
        Command::Init => cmd_init(),
        Command::RunPrint { goal, auto_approve } => cmd_run_print(&goal, auto_approve),
        Command::Runtime(sub) => cmd_runtime(sub),
        Command::Tui => cmd_tui(),
    }
}

/// `--init`：幂等生成，逐文件打印结果。
fn cmd_init() {
    let paths = match RuntimePaths::resolve() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("soxbot init: {e}");
            std::process::exit(1);
        }
    };
    match run_init(&paths) {
        Ok(report) => {
            println!("soxbot init @ {}", paths.root().display());
            for o in &report.outcomes {
                println!("  {:<28} {}", o.verb(), o.path().display());
            }
            if report.all_skipped() {
                println!("（全部已存在：幂等跳过，未覆盖任何文件）");
            }
            println!("下一步：export SOXBOT_API_KEY=<你的密钥> 后运行 `soxbot`");
        }
        Err(e) => {
            eprintln!("soxbot init: {e}");
            std::process::exit(1);
        }
    }
}

/// `-p`：真执行（进程内单次 Run，#83 裁定 #3）——流式透传 + 契约输出。
/// 成功 exit 0；失败/取消/前置错误 exit 1（**失败也要交付**：两种路径都打印契约）。
fn cmd_run_print(goal: &str, auto_approve: bool) {
    let paths = match RuntimePaths::resolve() {
        Ok(p) => p,
        Err(e) => {
            let out = soxbot_runtime::run::failure_contract(&e.to_string());
            println!("{}", out.contract);
            std::process::exit(1);
        }
    };
    let config = match soxbot_runtime::config::Config::load(&paths.root().join("config.json")) {
        Ok(c) => c,
        Err(e) => {
            let out = soxbot_runtime::run::failure_contract(&format!(
                "config.json 加载失败：{e}（先运行 soxbot --init）"
            ));
            println!("{}", out.contract);
            std::process::exit(1);
        }
    };
    let workspace = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let mut on_event = |ev: &soxbot_runtime::run::RunEvent| {
        if let soxbot_runtime::run::RunEvent::TextDelta(t) = ev {
            print!("{t}");
            let _ = std::io::Write::flush(&mut std::io::stdout());
        }
    };
    match soxbot_runtime::run::run_once(
        &config,
        &paths,
        &workspace,
        goal,
        auto_approve,
        &cancel,
        &mut on_event,
        None,
    ) {
        Ok(outcome) => {
            println!("\n{}", outcome.contract);
            std::process::exit(if outcome.ok { 0 } else { 1 });
        }
        Err(e) => {
            let out = soxbot_runtime::run::failure_contract(&e);
            println!("\n{}", out.contract);
            std::process::exit(1);
        }
    }
}

/// `runtime <sub>`：start/status 接 T2 lifecycle；stop/restart/logs → T10。
fn cmd_runtime(sub: RuntimeSub) {
    let paths = match RuntimePaths::resolve() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("soxbot runtime: {e}");
            std::process::exit(1);
        }
    };
    match sub {
        RuntimeSub::Status => {
            let probe = lifecycle::probe_socket(&paths.socket());
            match probe {
                SocketProbe::Reachable => {
                    println!("runtime：运行中（{}）", paths.socket().display())
                }
                SocketProbe::Absent => println!("runtime：未运行"),
                SocketProbe::NotReady => {
                    println!("runtime：socket 残留但不可达（starting 或已崩溃未清理）");
                    std::process::exit(1);
                }
            }
        }
        RuntimeSub::Start => match lifecycle::start(
            &paths.lock_file(),
            &paths.socket(),
            lifecycle::probe_socket,
            std::thread::sleep,
        ) {
            Ok(StartOutcome::BecameDaemon { stale, socket, .. }) => {
                if stale {
                    eprintln!("警告：接管了 stale 锁（上次运行未正常退出）");
                }
                println!(
                    "runtime：锁已取得（{}）。服务循环属 T10——本进程即将退出并释放锁。",
                    socket.display()
                );
            }
            Ok(StartOutcome::Attach { socket }) => {
                println!("runtime：已在运行（attach：{}）", socket.display());
            }
            Ok(StartOutcome::NotReady { error }) => {
                eprintln!("soxbot runtime start: {error}");
                std::process::exit(1);
            }
            Err(e) => {
                eprintln!("soxbot runtime start: {e}");
                std::process::exit(1);
            }
        },
        RuntimeSub::Stop | RuntimeSub::Restart | RuntimeSub::Logs => {
            eprintln!(
                "soxbot runtime：`{}` 的 stop/restart/logs 属 daemon 全功能任务（lifecycle 尚无对应 API）——本次未执行。",
                match sub {
                    RuntimeSub::Stop => "stop",
                    RuntimeSub::Restart => "restart",
                    _ => "logs",
                }
            );
            std::process::exit(EXIT_RUNTIME_NOT_WIRED);
        }
    }
}

/// 默认：进入 TUI（TC-AC7-4——自动拉起 Runtime；交互循环真机走查 → T13）。
fn cmd_tui() {
    let paths = match RuntimePaths::resolve() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("soxbot: {e}");
            std::process::exit(1);
        }
    };
    let action = tui_bootstrap(lifecycle::probe_socket(&paths.socket()));
    match action {
        BootstrapAction::StartThenEnter => {
            match lifecycle::start(
                &paths.lock_file(),
                &paths.socket(),
                lifecycle::probe_socket,
                std::thread::sleep,
            ) {
                Ok(StartOutcome::BecameDaemon { .. }) => {
                    eprintln!(
                        "（runtime 已自动拉起：锁已取得；服务循环属 T10，当前 TUI 以本地模式运行）"
                    );
                }
                Ok(StartOutcome::Attach { .. }) => {
                    eprintln!("（runtime 已在运行：attach）");
                }
                Ok(StartOutcome::NotReady { error }) | Err(error) => {
                    eprintln!("soxbot: 自动拉起失败：{error}");
                    std::process::exit(1);
                }
            }
        }
        BootstrapAction::Enter => {
            eprintln!("（runtime 已在运行：attach）");
        }
        BootstrapAction::NotReady(msg) => {
            eprintln!("soxbot: {msg}");
            std::process::exit(1);
        }
    }
    // TUI 循环（#94）：行编辑 + run_once 对话驱动 + 7 态点亮。
    let mut term = match Terminal::enter() {
        Ok(t) => t,
        Err(e) => {
            eprintln!("soxbot: 终端初始化失败（非交互环境请用 -p）：{e}");
            std::process::exit(1);
        }
    };
    // config 校验（与 -p 同源）：失败 ⇒ 还原终端后早退（fail-closed）。
    let config = match soxbot_runtime::config::Config::load(&paths.root().join("config.json")) {
        Ok(c) => c,
        Err(e) => {
            let _ = term.leave();
            eprintln!("soxbot: config.json 加载失败：{e}（先运行 soxbot --init）");
            std::process::exit(1);
        }
    };
    let workspace = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let config = std::sync::Arc::new(config);
    let paths = std::sync::Arc::new(paths);
    let workspace = std::sync::Arc::new(workspace);
    let mut m = StateMachine::new();
    let mut sb = StreamBuffer::new();
    let mut line = String::new();
    let _ = term.draw(&m, &sb, &line);

    let (ev_tx, ev_rx) = std::sync::mpsc::channel::<soxbot_runtime::run::RunEvent>();
    let (outcome_tx, outcome_rx) = std::sync::mpsc::channel::<Option<String>>();
    let (ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
    let (ans_tx, ans_rx) = std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
    // 审批应答桥（#94）：run 线程闭包经 Arc<Mutex<Option<Receiver>>> 单次取应答通道。
    let ans_rx_bridge: std::sync::Arc<
        std::sync::Mutex<
            Option<std::sync::mpsc::Receiver<soxbot_core::tools::approval::PromptAnswer>>,
        >,
    > = std::sync::Arc::new(std::sync::Mutex::new(Some(ans_rx)));

    let mut running: Option<(
        std::sync::Arc<std::sync::atomic::AtomicBool>,
        std::thread::JoinHandle<()>,
    )> = None;
    let mut approval_wait: Option<
        std::sync::mpsc::Sender<soxbot_core::tools::approval::PromptAnswer>,
    > = None;
    let mut pending_ack: Option<std::time::Instant> = None;
    let mut awaiting_contract = false;

    'outer: loop {
        // 1) 运行事件 → 7 态机
        while let Ok(ev) = ev_rx.try_recv() {
            match ev {
                soxbot_runtime::run::RunEvent::TextDelta(t) => {
                    if m.state() == soxbot_shell_tui::state::TuiState::Tool {
                        let _ = m.handle(soxbot_shell_tui::event::TuiEvent::ProducingStarted);
                    }
                    sb.push(&t);
                }
                soxbot_runtime::run::RunEvent::ToolStarted { .. } => {
                    let _ = m.handle(soxbot_shell_tui::event::TuiEvent::ToolCalled);
                }
                soxbot_runtime::run::RunEvent::Usage { used, limit } => {
                    let _ = m.handle(soxbot_shell_tui::event::TuiEvent::Usage { used, limit });
                }
                soxbot_runtime::run::RunEvent::Finished(outcome) => {
                    let _ = m.handle(match outcome {
                        soxbot_core::agent::RunOutcome::Succeeded => {
                            soxbot_shell_tui::event::TuiEvent::RunCompleted
                        }
                        soxbot_core::agent::RunOutcome::Failed(_)
                        | soxbot_core::agent::RunOutcome::Cancelled => {
                            soxbot_shell_tui::event::TuiEvent::RunFailed
                        }
                    });
                    eprintln!("[diag] finished seen");
                    // running 保留（含线程句柄）：#94 契约送达判定用 is_finished。
                    awaiting_contract = true;
                }
                _ => {} // RoundStarted/ReasoningDelta/ToolFinished：不改 7 态
            }
        }
        // 2) 审批提问 → approval 态
        while let Ok(q) = ask_rx.try_recv() {
            sb.push(&format!(
                "⚠ bash 审批：{q}\n  y=允许一次  a=本会话允许  n=拒绝\n"
            ));
            let _ = m.handle(soxbot_shell_tui::event::TuiEvent::ApprovalRequired);
            approval_wait = Some(ans_tx.clone());
        }
        // 3) 键盘
        let key = match term.poll_key(std::time::Duration::from_millis(30)) {
            Ok(Some(k)) => k,
            Ok(None) => Key::Other, // 无键：直接走帧重绘
            Err(e) => {
                let _ = term.leave();
                eprintln!("soxbot: 终端读取失败：{e}");
                std::process::exit(1);
            }
        };
        match key {
            Key::CtrlC => break 'outer,
            Key::Esc => {
                if approval_wait.take().is_some() {
                    let _ = ans_tx.send(soxbot_core::tools::approval::PromptAnswer::Deny);
                    let _ = m.handle(soxbot_shell_tui::event::TuiEvent::Cancelled);
                } else if let Some((c, _)) = &running {
                    c.store(true, std::sync::atomic::Ordering::SeqCst);
                    let _ = m.handle(soxbot_shell_tui::event::TuiEvent::Cancelled);
                } else {
                    line.clear();
                }
            }
            Key::Enter => {
                if approval_wait.is_some() {
                    continue; // 审批态：仅 y/a/n 作答
                }
                if running.is_some() {
                    continue; // 运行中不接受新提交（queued 属 M1b）
                }
                let parsed = match soxbot_shell_tui::input::apply_key(&mut line, Key::Enter) {
                    soxbot_shell_tui::input::EditOutcome::Submitted(p) => p,
                    _ => continue,
                };
                match parsed {
                    Ok(soxbot_shell_tui::slash::ParsedInput::Empty) => {}
                    Ok(soxbot_shell_tui::slash::ParsedInput::Command(
                        soxbot_shell_tui::slash::SlashAction::Quit,
                    )) => break 'outer,
                    Ok(soxbot_shell_tui::slash::ParsedInput::Command(other)) => {
                        sb.push(&format!("（/{other:?} M1b 起可用；/quit 退出）\n"));
                    }
                    Ok(soxbot_shell_tui::slash::ParsedInput::Text(goal)) => {
                        let _ = m.handle(soxbot_shell_tui::event::TuiEvent::UserSubmitted);
                        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                        let cancel_thread = std::sync::Arc::clone(&cancel);
                        let tx = ev_tx.clone();
                        let outcome_tx = outcome_tx.clone();
                        let atx = ask_tx.clone();
                        let bridge = std::sync::Arc::clone(&ans_rx_bridge);
                        let config = std::sync::Arc::clone(&config);
                        let paths = std::sync::Arc::clone(&paths);
                        let workspace = std::sync::Arc::clone(&workspace);
                        let handle = std::thread::spawn(move || {
                            let mut on_event = |ev: &soxbot_runtime::run::RunEvent| {
                                let _ = tx.send(ev.clone());
                            };
                            let ask = move |cmd: &str| {
                                let _ = atx.send(cmd.to_string());
                                let rx = bridge.lock().ok().and_then(|mut g| g.take());
                                match rx {
                                    Some(rx) => rx.recv().unwrap_or(
                                        soxbot_core::tools::approval::PromptAnswer::Deny,
                                    ),
                                    None => soxbot_core::tools::approval::PromptAnswer::Deny,
                                }
                            };
                            let r = soxbot_runtime::run::run_once(
                                &config,
                                &paths,
                                &workspace,
                                &goal,
                                false,
                                &cancel_thread,
                                &mut on_event,
                                Some(std::sync::Arc::new(ask)),
                            );
                            // 交付契约（①②③）走专用 outcome 通道（#94：与 RunEvent
                            // 队列解耦——Finished 后 UI 主动拉取，杜绝时序竞态）。
                            let _ = outcome_tx.send(match r {
                                Ok(o) => Some(o.contract),
                                Err(e) => Some(format!("Run 前置失败：{e}")),
                            });
                        });
                        running = Some((cancel, handle));
                    }
                    Err(e) => sb.push(&format!("输入解析失败：{e}\n")),
                }
            }
            Key::Char(c) => {
                if let Some(atx) = approval_wait.take() {
                    match c {
                        'y' | 'Y' => {
                            let _ = atx.send(soxbot_core::tools::approval::PromptAnswer::AllowOnce);
                            let _ = m.handle(soxbot_shell_tui::event::TuiEvent::ApprovalAllowed);
                        }
                        'a' | 'A' => {
                            let _ =
                                atx.send(soxbot_core::tools::approval::PromptAnswer::AlwaysAllow);
                            let _ = m.handle(soxbot_shell_tui::event::TuiEvent::ApprovalAllowed);
                        }
                        'n' | 'N' => {
                            let _ = atx.send(soxbot_core::tools::approval::PromptAnswer::Deny);
                            let _ = m.handle(soxbot_shell_tui::event::TuiEvent::ApprovalDenied);
                        }
                        _ => approval_wait = Some(atx), // 非 y/a/n 不消费
                    }
                } else {
                    // 行编辑委托纯逻辑层（#94）
                    if soxbot_shell_tui::input::apply_key(&mut line, Key::Char(c))
                        == soxbot_shell_tui::input::EditOutcome::Quit
                    {
                        break 'outer;
                    }
                }
            }
            Key::Backspace => {
                let _ = soxbot_shell_tui::input::apply_key(&mut line, Key::Backspace);
            }
            Key::Other | Key::Resize => {}
        }
        // 4.5) 契约拉取（#94）： Finished 后持续拉取 outcome 通道直至收到（10s 兑底）。
        if awaiting_contract {
            let mut got = false;
            eprintln!("[diag] pull tick");
            while let Ok(Some(contract)) = outcome_rx.try_recv() {
                eprintln!("[diag] contract pulled");
                sb.push(&format!("\n{contract}"));
                got = true;
            }
            // 兜底 = run 线程已退出（线程 send 契约后才返回，退出 ⇒ 必已送达）。
            let thread_done = running.as_ref().is_none_or(|(_, h)| h.is_finished());
            if got || thread_done {
                awaiting_contract = false;
                pending_ack = Some(std::time::Instant::now());
                running = None;
            }
        }
        // 5) done/failed 展示后回 idle（1.2s 短暂展示，裁定 #3 双通道）
        if let Some(t) = pending_ack
            && t.elapsed() >= std::time::Duration::from_millis(1200)
        {
            let _ = m.handle(soxbot_shell_tui::event::TuiEvent::AckReturn);
            pending_ack = None;
        }
        let _ = term.draw(&m, &sb, &line);
    }
    let _ = term.leave();
}
