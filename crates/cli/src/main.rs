//! `soxbot` 可执行入口（T9 dispatch）。
//!
//! 行为矩阵（裁定 #5/#6/#7）：`--init` 幂等生成；`-p` 装配后明确「执行循环未接线
//! （T12）」exit 3（不伪造 3 项契约、不静默成功）；`runtime start/status` 接 T2
//! lifecycle、`stop/restart/logs` 报「T10 接线」exit 3；默认进入 TUI（自动拉起
//! Runtime）；`--version` 打印占位值。

use soxbot_cli::{
    BootstrapAction, Command, EXIT_RUN_NOT_WIRED, EXIT_RUNTIME_NOT_WIRED, RuntimeSub, parse_args,
    run_init, tui_bootstrap, version_line,
};
use soxbot_runtime::lifecycle::{self, SocketProbe, StartOutcome};
use soxbot_runtime::paths::RuntimePaths;
use soxbot_shell_tui::backend::{InputOutcome, Terminal};
use soxbot_shell_tui::render::StreamBuffer;
use soxbot_shell_tui::slash::ParsedInput;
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

/// `-p`：装配侧完成（策略/配置），执行循环属 T12/T10——明确告知，exit 3。
fn cmd_run_print(goal: &str, auto_approve: bool) {
    let mode = soxbot_cli::args::parse_args(["-p", goal, if auto_approve { "-a" } else { "--" }])
        .ok()
        .map(|_| ());
    let _ = mode; // 解析层已验证；此处 goal/auto_approve 已就绪
    let label = if auto_approve {
        "以 -a 运行（bash 自动允许）"
    } else {
        "非交互模式（bash 默认拒绝）"
    };
    eprintln!("soxbot -p：目标「{goal}」");
    eprintln!("  审批策略：{label}");
    eprintln!("  执行循环未接线（agent 循环属 T12、runtime 接线属 T10）——本次未调用任何模型。");
    eprintln!("  完成接线后此处将执行并输出 3 项交付契约（TC-AC7-3 e2e → T13）。");
    std::process::exit(EXIT_RUN_NOT_WIRED);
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
                "soxbot runtime：`{}` 的 stop/restart/logs 语义属 T10（lifecycle 尚无对应 API）——本次未执行。",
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
    // 最小 TUI 循环：7 态渲染 + 输入解析（对话执行属 T12——在帧内明确提示）。
    let mut term = match Terminal::enter() {
        Ok(t) => t,
        Err(e) => {
            eprintln!("soxbot: 终端初始化失败（非交互环境请用 -p）：{e}");
            std::process::exit(1);
        }
    };
    let m = StateMachine::new();
    let mut sb = StreamBuffer::new();
    let _ = term.draw(&m, &sb);
    loop {
        match term.read_input() {
            Ok(InputOutcome::Quit | InputOutcome::Cancel) => break,
            Ok(InputOutcome::Resize) => {
                let _ = term.draw(&m, &sb);
            }
            Ok(InputOutcome::Submitted(parsed)) => {
                if parsed == ParsedInput::Command(soxbot_shell_tui::slash::SlashAction::Quit) {
                    break;
                }
                sb.push("（对话执行循环属 T12——当前版本仅骨架 UI）\n");
                let _ = term.draw(&m, &sb);
            }
            Ok(InputOutcome::None) => {}
            Err(e) => {
                let _ = term.leave();
                eprintln!("soxbot: 终端读取失败：{e}");
                std::process::exit(1);
            }
        }
    }
    let _ = term.leave();
}
