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
