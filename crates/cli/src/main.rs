//! `soxbot` 可执行入口（T9 dispatch）。
//!
//! 行为矩阵（裁定 #5/#6/#7）：`--init` 幂等生成；`-p` 装配后明确「执行循环未接线
//! （T12）」exit 3（不伪造 3 项契约、不静默成功）；`runtime start/status` 接 T2
//! lifecycle、`stop/restart/logs` 报「daemon 全功能任务」exit 3；默认进入 TUI（自动拉起
//! Runtime）；`--version` 打印占位值。

use soxbot_cli::{
    BootstrapAction, Command, ConfigAction, EXIT_RUNTIME_NOT_WIRED, InitReport, RuntimeSub,
    UpdateTarget, migrate_from_pi, parse_args, run_init_with, tui_bootstrap, version_line,
};
use soxbot_runtime::config_ops;
use soxbot_runtime::lifecycle::{self, SocketProbe, StartOutcome};
use soxbot_runtime::paths::RuntimePaths;
use soxbot_shell_tui::backend::Terminal;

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
        Command::Help { topic } => cmd_help(topic),
        Command::Init { force, from_pi } => cmd_init(force, from_pi),
        Command::Doctor { export } => cmd_doctor(export),
        Command::PrintConfigSchema => cmd_print_config_schema(),
        Command::RunPrint {
            goal,
            policy,
            role,
            skills,
            mcp,
            mode,
            models,
            session,
        } => cmd_run_print(&goal, policy, role, skills, mcp, mode, models, session),
        Command::Runtime(sub) => cmd_runtime(sub),
        Command::Config(action) => cmd_config(action),
        Command::Install { source } => cmd_install(&source),
        Command::Update { target } => cmd_update(target),
        Command::Tui {
            role,
            skills,
            mcp,
            models,
            session,
        } => cmd_tui(role, skills, mcp, models, session),
        Command::ListModels { search } => cmd_list_models(search),
    }
}

/// `-h` / `--help`（#124 CLI-2）：帮助文本由 `help.rs` 的表派生（单一真源，AC-9 机械断言）。
/// 未知 topic ⇒ 退总览（`parse_args` 只会产出已知 topic，此分支实际不可达）。
fn cmd_help(topic: Option<String>) {
    let text = topic
        .as_deref()
        .and_then(soxbot_cli::help::subcommand)
        .unwrap_or_else(soxbot_cli::help::top_level);
    println!("{text}");
}

/// #124 CLI-3 / Issue #126：推理档位**尚未接到 provider 请求**（`wants_reasoning` 硬编码 false、
/// 请求体无 `reasoning_effort`）⇒ 给出旗标时**打 stderr 告警**。
///
/// fail-loud 纪律（ADR-018 教训）：宁可吵，不可静默假装已生效。
fn warn_thinking_not_wired(level: Option<&str>) {
    if let Some(level) = level {
        eprintln!(
            "⚠ --thinking {level}（或 --model ..:{level}）已记录，但推理档位**尚未接到 provider \
             请求**——本次不生效；见 Issue #126（不静默：ADR-018 教训）"
        );
    }
}

/// `--list-models [search]`（#124 CLI-3）：列出 models.json 可用模型（可选子串过滤）。
fn cmd_list_models(search: Option<String>) {
    let paths = match RuntimePaths::resolve() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("soxbot: {e}");
            std::process::exit(2);
        }
    };
    let models = match soxbot_core::provider::config::ModelsConfig::load(
        &paths.root().join("models.json"),
    ) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("soxbot: models.json 加载失败：{e}（先运行 soxbot --init）");
            std::process::exit(1);
        }
    };
    let needle = search.as_deref().map(str::to_ascii_lowercase);
    let mut hits = 0usize;
    for (provider, p) in &models.providers {
        for (id, def) in &p.models {
            let full = format!("{provider}/{id}");
            if let Some(n) = &needle
                && !full.to_ascii_lowercase().contains(n.as_str())
            {
                continue;
            }
            hits += 1;
            let flags = if def.reasoning { " reasoning" } else { "" };
            println!(
                "{full}  (ctx {} / max out {}{flags})",
                def.context_window, def.max_tokens
            );
        }
    }
    if hits == 0 {
        match &search {
            Some(s) => {
                eprintln!("soxbot: --list-models 无匹配：{s}");
                std::process::exit(1);
            }
            None => {
                eprintln!("soxbot: models.json 中没有任何模型（先运行 soxbot --init）");
                std::process::exit(1);
            }
        }
    }
}

/// `--print-config-schema`（#101-T4）：导出 config.json 全量 schema（文档回写消费）。
fn cmd_print_config_schema() {
    println!("{}", soxbot_runtime::config::Config::json_schema_pretty());
}

/// `--init`：幂等生成，逐文件打印结果。
fn cmd_init(force: bool, from_pi: bool) {
    let paths = match RuntimePaths::resolve() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("soxbot init: {e}");
            std::process::exit(1);
        }
    };
    let print_report = |report: &InitReport| {
        println!("soxbot init @ {}", paths.root().display());
        for o in &report.outcomes {
            println!("  {:<36} {}", o.verb(), o.path().display());
        }
        if report.all_skipped() {
            println!("（全部已存在：幂等跳过，未覆盖任何文件）");
        }
    };
    if from_pi {
        let pi_home = match std::env::var("HOME") {
            Ok(h) => std::path::PathBuf::from(h).join(".pi/agent"),
            Err(_) => {
                eprintln!("soxbot init: HOME 未设置——无法定位 pi 配置（~/.pi/agent）");
                std::process::exit(1);
            }
        };
        match migrate_from_pi(&paths, &pi_home, force) {
            Ok((report, warnings)) => {
                print_report(&report);
                for w in &warnings {
                    eprintln!("警告：{w}");
                }
            }
            Err(e) => {
                eprintln!("soxbot --init --from-pi: {e}");
                std::process::exit(1);
            }
        }
        return;
    }
    match run_init_with(&paths, force) {
        Ok(report) => print_report(&report),
        Err(e) => {
            eprintln!("soxbot init: {e}");
            std::process::exit(1);
        }
    }
}

/// `doctor [--export]`（#107-T4）：只读逐项自检；任一 ✘ ⇒ exit 1（机器可用）。
fn cmd_doctor(export: bool) {
    let paths = match RuntimePaths::resolve() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("soxbot doctor: {e}");
            std::process::exit(1);
        }
    };
    let cwd = std::env::current_dir().unwrap_or_else(|_| paths.root().to_path_buf());
    let lines = soxbot_runtime::doctor::run(&paths, &version_line(), &cwd);
    println!("{}", soxbot_runtime::doctor::render(&lines));
    if export {
        match soxbot_runtime::doctor::export(&paths, &version_line(), &cwd) {
            Ok(dir) => println!("诊断包已落盘：{}", dir.display()),
            Err(e) => {
                eprintln!("soxbot doctor: {e}");
                std::process::exit(1);
            }
        }
    }
    if lines.iter().any(|l| !l.ok) {
        std::process::exit(1);
    }
}

/// #108-T3：旗面 → MCP 池（None=禁用/未给；spawn/握手失败 ⇒ 诚实 Err——fail-closed）。
fn build_mcp_pool(
    flags: &soxbot_cli::McpFlags,
) -> Result<Option<std::sync::Arc<soxbot_core::mcp::McpPool>>, String> {
    if flags.no_mcp || flags.servers.is_empty() {
        return Ok(None);
    }
    let mut specs = Vec::new();
    for s in &flags.servers {
        let Some((name, path)) = s.split_once('=') else {
            return Err(format!("--mcp 需要 name=path 形：{s}"));
        };
        specs.push(soxbot_core::mcp::McpServerSpec {
            name: name.to_string(),
            path: path.to_string(),
            args: Vec::new(),
        });
    }
    let (pool, warnings) =
        soxbot_core::mcp::McpPool::spawn_all(&specs).map_err(|e| format!("MCP 连接失败：{e}"))?;
    for w in &warnings {
        eprintln!("[mcp] 警告：{w}");
    }
    Ok(Some(std::sync::Arc::new(pool)))
}

/// `-p`：真执行（进程内单次 Run，#83 裁定 #3）——流式透传 + 契约输出。
/// 成功 exit 0；失败/取消/前置错误 exit 1（**失败也要交付**：两种路径都打印契约）。
/// #124 CLI-4：会话目标解析——`Ok(None)` = 新建 / 不落盘；`Ok(Some(id))` = 续跑该会话。
///
/// fail-loud（**不静默挑一个**）：`-c` 无活跃会话 / `-p` 面的裸 `-r` / 未知会话（由
/// `run_once_in_session` 报）⇒ `Err`。
fn resolve_session_target(
    plan: &soxbot_cli::args::SessionPlan,
    sessions_dir: &std::path::Path,
) -> Result<Option<String>, String> {
    use soxbot_cli::args::SessionChoice as C;
    let open = || {
        soxbot_core::session::SessionStore::open(sessions_dir, None)
            .map_err(|e| format!("会话索引打开失败：{e}"))
    };
    match &plan.choice {
        C::Auto | C::New | C::NoSession => Ok(None),
        C::Picker => Err(
            "`-r/--resume` 裸形式需要交互选择，而本模式无交互——\
请给出会话 ID（`--session <id>`），或用 `-c/--continue` 续最近会话"
                .to_string(),
        ),
        C::Continue => {
            let store = open()?;
            match store
                .latest()
                .map_err(|e| format!("会话列表读取失败：{e}"))?
            {
                Some(m) => Ok(Some(m.id)),
                None => Err(
                    "`-c/--continue`：没有可续的活跃会话（先跑一次，或用 `--new`）".to_string(),
                ),
            }
        }
        C::Resume(r) => Ok(Some(r.id.clone())),
        C::Fork(r) => {
            let store = open()?;
            let meta = store
                .fork_session(&r.id, None)
                .map_err(|e| format!("从会话 {} 分叉失败：{e}", r.id))?;
            Ok(Some(meta.id))
        }
    }
}

/// 会话引用自带目录（`--session <dir>/<id>.jsonl` 形）；其余 `None`。
///
/// 优先级：自带目录 > `--session-dir` > 缺省（最具体者优先）。
fn session_ref_dir(choice: &soxbot_cli::args::SessionChoice) -> Option<std::path::PathBuf> {
    use soxbot_cli::args::SessionChoice as C;
    match choice {
        C::Resume(r) | C::Fork(r) => r.dir.as_ref().map(std::path::PathBuf::from),
        _ => None,
    }
}

/// #124 CLI-4：TUI 面裸 `-r/--resume` 的终端选择器（编号 + stdin 读一行）。
///
/// 非 TTY / EOF / 越界 / 非数字 ⇒ **fail-loud**，**不静默挑一个**。
fn pick_session_interactive(sessions_dir: &std::path::Path) -> Result<String, String> {
    use std::io::BufRead as _;
    let store = soxbot_core::session::SessionStore::open(sessions_dir, None)
        .map_err(|e| format!("会话索引打开失败：{e}"))?;
    let list = store
        .list()
        .map_err(|e| format!("会话列表读取失败：{e}"))?;
    if list.is_empty() {
        return Err("没有可恢复的会话（先跑一次，或用 --new）".to_string());
    }
    let n = list.len().min(20);
    eprintln!("选择要恢复的会话（输入编号，回车确认）：");
    for (i, m) in list.iter().take(n).enumerate() {
        eprintln!(
            "  [{}] {}  （{} 条消息）",
            i + 1,
            m.title,
            m.message_count
        );
    }
    eprint!("编号> ");
    let mut line = String::new();
    let read = std::io::stdin().lock().read_line(&mut line).unwrap_or(0);
    if read == 0 {
        return Err("选择器：stdin 已关闭（非交互环境请用 --session <id>）".to_string());
    }
    let idx: usize = line
        .trim()
        .parse()
        .map_err(|_| format!("选择器：无法解析编号「{}」（请用 --session <id>）", line.trim()))?;
    if idx == 0 || idx > n {
        return Err(format!("选择器：编号越界（1–{n}）"));
    }
    Ok(list[idx - 1].id.clone())
}

fn cmd_run_print(
    goal: &str,
    policy: soxbot_runtime::ApprovalPolicy,
    role: Option<String>,
    skills: soxbot_cli::SkillFlags,
    mcp: soxbot_cli::McpFlags,
    mode: soxbot_cli::RunMode,
    models: soxbot_cli::args::ModelFlags,
    session: soxbot_cli::args::SessionFlags,
) {
    let paths = match RuntimePaths::resolve() {
        Ok(p) => p,
        Err(e) => {
            let out = soxbot_runtime::run::failure_contract(&e.to_string());
            println!("{}", out.contract);
            std::process::exit(1);
        }
    };
    let mut config = match soxbot_runtime::config::Config::load(&paths.root().join("config.json")) {
        Ok(c) => c,
        Err(e) => {
            let out = soxbot_runtime::run::failure_contract(&format!(
                "config.json 加载失败：{e}（先运行 soxbot --init）"
            ));
            println!("{}", out.contract);
            std::process::exit(1);
        }
    };
    // #124 CLI-3：模型面覆盖（**仅内存**——-p 面为一次性进程，不写盘上 config.json）。
    let target = match models.target() {
        Ok(t) => t,
        Err(e) => {
            eprintln!("soxbot: {e}");
            std::process::exit(2);
        }
    };
    warn_thinking_not_wired(target.thinking.as_deref());
    if let Some(p) = &target.provider {
        config.default_provider = p.clone();
    }
    if !target.model.is_empty() {
        config.default_model = target.model.clone();
    }
    if let Some(t) = &target.thinking {
        config.default_thinking_level = t.clone();
    }
    // ── #124 CLI-4：会话面旗消费 ────────────────────────────────────────────
    // 冲突/值形已在解析期校验（`parse_args` 内已跑 `session.plan()`）；此处只做消费。
    let plan = match session.plan() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("soxbot: {e}");
            std::process::exit(2);
        }
    };
    // 目录优先级：`--session <dir>/<id>.jsonl` 自带 > `--session-dir` > 缺省。
    let sessions_dir = session_ref_dir(&plan.choice)
        .or_else(|| plan.dir.clone().map(std::path::PathBuf::from))
        .unwrap_or_else(|| paths.root().join("sessions"));
    // 本次要跑的**既有**会话（`None` = 新建 / `--no-session` 不落盘）。
    let resume_id = match resolve_session_target(&plan, &sessions_dir) {
        Ok(v) => v,
        Err(e) => {
            // S7-F3：rpc 面 stdout=帧流契约——前置失败走 Error 帧（契约行仅供人读面）。
            if mode == soxbot_cli::RunMode::Rpc {
                use std::io::Write as _;
                let bytes = soxbot_runtime::run::RpcProjector::new().error(&e);
                let mut stdout = std::io::stdout();
                let _ = stdout.write_all(&bytes);
                let _ = stdout.flush();
            } else {
                let out = soxbot_runtime::run::failure_contract(&e);
                println!("{}", out.contract);
            }
            std::process::exit(1);
        }
    };
    let overrides = soxbot_runtime::run::RunOverrides {
        api_key: models.api_key.clone(),
        sessions_dir: Some(sessions_dir),
        no_session: matches!(plan.choice, soxbot_cli::args::SessionChoice::NoSession),
        session_title: plan.name.clone(),
    };
    let workspace = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    // #107-T5：技能根构造受旗治理（--no-skills 全空；--skill 附加根）。
    let skill_roots = soxbot_cli::tui_session::build_skill_roots(&paths, &workspace, &skills);
    // #108-T3：MCP 池（--no-mcp/未给 ⇒ None；连接失败 ⇒ 契约+exit 1——fail-closed）。
    let mcp_pool = match build_mcp_pool(&mcp) {
        Ok(p) => p,
        Err(e) => {
            // S7-F3：rpc 面 stdout=帧流契约——前置失败走 Error 帧（契约行仅供人读面）。
            if mode == soxbot_cli::RunMode::Rpc {
                use std::io::Write as _;
                let bytes = soxbot_runtime::run::RpcProjector::new().error(&e);
                let mut stdout = std::io::stdout();
                let _ = stdout.write_all(&bytes);
                let _ = stdout.flush();
            } else {
                let out = soxbot_runtime::run::failure_contract(&e);
                println!("{}", out.contract);
            }
            std::process::exit(1);
        }
    };
    let cancel = std::sync::atomic::AtomicBool::new(false);
    // #108-T4：输出面——json=事件流+契约（锁定）；rpc=envelope 帧（daemon 同源·机器可读）。
    let rpc = mode == soxbot_cli::RunMode::Rpc;
    let mut projector = soxbot_runtime::run::RpcProjector::new();
    let mut on_event = |ev: &soxbot_runtime::run::RunEvent| {
        if rpc {
            let bytes = projector.push(ev);
            if !bytes.is_empty() {
                use std::io::Write as _;
                let mut out = std::io::stdout();
                let _ = out.write_all(&bytes);
                let _ = out.flush();
            }
        } else if let soxbot_runtime::run::RunEvent::TextDelta(t) = ev {
            print!("{t}");
            let _ = std::io::Write::flush(&mut std::io::stdout());
        }
    };
    // #106-T6：--role fail-closed（未知角色 ⇒ 退出 2 + 可用清单）。
    let role_prompt = match &role {
        Some(name) => match soxbot_core::prompt::load_role(paths.root(), name) {
            Ok(c) => Some(c),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(2);
            }
        },
        None => None,
    };
    // #118：角色工具策略 sidecar（未知组/语法错 ⇒ 退出 2，fail-closed）。
    let role_policy = match &role {
        Some(name) => match soxbot_core::prompt::load_role_policy(paths.root(), name) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(2);
            }
        },
        None => None,
    };
    let run_result = match &resume_id {
        Some(id) => soxbot_runtime::run::run_once_in_session(
            &config,
            &paths,
            &workspace,
            goal,
            policy,
            &cancel,
            id,
            &mut on_event,
            None,
            role_prompt.as_deref(),
            role_policy.as_ref(),
            &skill_roots,
            mcp_pool.as_ref(),
            &overrides,
        ),
        None => soxbot_runtime::run::run_once(
            &config,
            &paths,
            &workspace,
            goal,
            policy,
            &cancel,
            &mut on_event,
            None,
            role_prompt.as_deref(),
            role_policy.as_ref(),
            &skill_roots,
            mcp_pool.as_ref(),
            &overrides,
        ),
    };
    match run_result {
        Ok(outcome) => {
            // S7-F2：终态唯一源=事件流 Finished 帧（含 Failed detail）——不再补空 detail 双帧。
            if !rpc {
                println!("\n{}", outcome.contract);
            }
            std::process::exit(if outcome.ok { 0 } else { 1 });
        }
        Err(e) => {
            if rpc {
                use std::io::Write as _;
                let bytes = projector.error(&e);
                let mut out = std::io::stdout();
                let _ = out.write_all(&bytes);
                let _ = out.flush();
            } else {
                let out = soxbot_runtime::run::failure_contract(&e);
                println!("\n{}", out.contract);
            }
            std::process::exit(1);
        }
    }
}

/// `config <sub>`（#107-T1）：操作逻辑居 `runtime::config_ops`（cli 不引 serde_json）。
fn cmd_config(action: ConfigAction) {
    let paths = match RuntimePaths::resolve() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("soxbot config: {e}");
            std::process::exit(1);
        }
    };
    match action {
        ConfigAction::Get(key) => match config_ops::get(&paths, &key) {
            Ok(s) => println!("{s}"),
            Err(e) => {
                eprintln!("soxbot config get: {e}");
                std::process::exit(1);
            }
        },
        ConfigAction::Set(key, value) => match config_ops::set(&paths, &key, &value) {
            Ok(s) => println!("{s}"),
            Err(e) => {
                eprintln!("soxbot config set: {e}");
                std::process::exit(1);
            }
        },
        ConfigAction::List => match config_ops::list(&paths) {
            Ok(s) => println!("{s}"),
            Err(e) => {
                eprintln!("soxbot config list: {e}");
                std::process::exit(1);
            }
        },
        ConfigAction::Path => println!("{}", config_ops::config_path(&paths).display()),
        ConfigAction::Edit => cmd_config_edit(&paths),
    }
}

/// `config edit`：`$EDITOR` 编辑后全量复验（未设 EDITOR 诚实拒——S4 定稿）。
fn cmd_config_edit(paths: &RuntimePaths) {
    let editor = std::env::var("EDITOR")
        .ok()
        .filter(|s| !s.trim().is_empty());
    let Some(editor) = editor else {
        eprintln!(
            "soxbot config edit: 未设置 EDITOR——请 export EDITOR=<编辑器>，或改用 config set"
        );
        std::process::exit(1);
    };
    let path = config_ops::config_path(paths);
    let status = std::process::Command::new(&editor).arg(&path).status();
    match status {
        Ok(st) if st.success() => match config_ops::validate_file(paths) {
            Ok(warnings) => {
                for w in warnings {
                    eprintln!("警告：{w}");
                }
                println!("config edit：编辑完成，复验通过");
            }
            Err(e) => {
                eprintln!("soxbot config edit: 编辑后复验失败：{e}");
                std::process::exit(1);
            }
        },
        Ok(st) => {
            eprintln!(
                "soxbot config edit: 编辑器 {editor} 非零退出（{}）",
                st.code().unwrap_or(1)
            );
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("soxbot config edit: 启动 {editor} 失败：{e}");
            std::process::exit(1);
        }
    }
}

/// `install <source>`（#107-T2/T3）：统一走 `install_from`（path 落位 / git clone / npm pack）。
fn cmd_install(source: &str) {
    let paths = match RuntimePaths::resolve() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("soxbot install: {e}");
            std::process::exit(1);
        }
    };
    match soxbot_runtime::installer::install_from(&paths, source, now_secs()) {
        Ok(rep) => println!(
            "安装完成：{name} → {dest}（{kind} 源，{files} 个文件；已入 registry）",
            name = rep.name,
            dest = rep.dest.display(),
            kind = rep.kind,
            files = rep.files
        ),
        Err(e) => {
            eprintln!("soxbot install: {e}");
            std::process::exit(1);
        }
    }
}

/// `update <target>`（#107-T3）：skills 重拉 / models 诚实回显 / self 零执行。
fn cmd_update(target: UpdateTarget) {
    let paths = match RuntimePaths::resolve() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("soxbot update: {e}");
            std::process::exit(1);
        }
    };
    let self_lines = || {
        println!("{}", version_line());
        println!("self 更新属包管理器职责：brew upgrade soxbot / cargo install soxbot-cli");
        println!("（本命令零下载、零执行——S4 定稿边界）");
    };
    match target {
        UpdateTarget::Skills | UpdateTarget::All => {
            match soxbot_runtime::installer::update_skills(&paths, now_secs()) {
                Ok(lines) => {
                    for l in lines {
                        println!("{l}");
                    }
                }
                Err(e) => {
                    eprintln!("soxbot update: {e}");
                    std::process::exit(1);
                }
            }
            if target == UpdateTarget::All {
                match soxbot_runtime::installer::models_summary(&paths) {
                    Ok(s) => println!("{s}"),
                    Err(e) => {
                        eprintln!("soxbot update: {e}");
                        std::process::exit(1);
                    }
                }
                self_lines();
            }
        }
        UpdateTarget::Models => match soxbot_runtime::installer::models_summary(&paths) {
            Ok(s) => println!("{s}"),
            Err(e) => {
                eprintln!("soxbot update: {e}");
                std::process::exit(1);
            }
        },
        UpdateTarget::SelfUp => self_lines(),
    }
}

/// 纪元秒（registry installed_at 用；时钟异常回退 0——仅 trace 字段）。
fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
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

/// TUI 单轮运行体（#112-P4e 从 runner 闭包抽出：便于在出口统一兜底 Finished 帧）。
#[allow(clippy::too_many_arguments)]
/// #124 CLI-4：TUI 面的会话面覆盖（随 runner 闭包入，**每轮重放**）。
#[derive(Debug, Clone, Default)]
struct TuiSessionArgs {
    /// 会话目录（`--session-dir` / 会话引用自带 / 缺省）。
    sessions_dir: Option<std::path::PathBuf>,
    /// `--no-session`：不落盘。
    no_session: bool,
    /// `-n/--name`：新建会话标题。
    session_title: Option<String>,
}

fn run_tui_round(
    goal: &str,
    policy: soxbot_runtime::ApprovalPolicy,
    cancel: &std::sync::atomic::AtomicBool,
    on_event: &mut dyn FnMut(&soxbot_core::agent::RunEvent),
    on_ask: Option<soxbot_core::tools::approval::PromptHook>,
    cell_r: &std::sync::Arc<std::sync::Mutex<Option<String>>>,
    role_r: &std::sync::Arc<std::sync::Mutex<Option<String>>>,
    paths_r: &std::sync::Arc<RuntimePaths>,
    workspace_r: &std::sync::Arc<std::path::Path>,
    skill_roots_r: &soxbot_core::prompt::SkillRoots,
    mcp_pool_r: Option<&std::sync::Arc<soxbot_core::mcp::McpPool>>,
    models: &soxbot_cli::args::ModelFlags,
    session_args: &TuiSessionArgs,
) -> Result<soxbot_runtime::run::RunOnceOutcome, String> {
    use soxbot_core::prompt::load_role;
    // #112-P1：配置热生效——每轮重读盘上 config.json（单一真源；与 role 每轮重载同构）。
    let mut loaded = soxbot_runtime::config::Config::load(&paths_r.root().join("config.json"))
        .map_err(|e| {
            format!("配置重读失败：{e}（config.json 损坏或被外部修改？修复后重试）")
        })?;
    // #124 CLI-3：CLI 面模型覆盖**每轮重放**——TUI 每轮重读盘上配置（#112-P1 热生效），
    // 覆盖须与之同生命周期；否则第二轮起静默失效（fail-silent 陷阱）。
    let target = models.target().map_err(|e| e.to_string())?;
    if let Some(p) = &target.provider {
        loaded.default_provider = p.clone();
    }
    if !target.model.is_empty() {
        loaded.default_model = target.model.clone();
    }
    if let Some(t) = &target.thinking {
        loaded.default_thinking_level = t.clone();
    }
    let config_r = std::sync::Arc::new(loaded);
    // #124 CLI-3：`--api-key` 覆盖随每轮下达（含续跑面）；#124 CLI-4：会话面同源。
    let overrides = soxbot_runtime::run::RunOverrides {
        api_key: models.api_key.clone(),
        sessions_dir: session_args.sessions_dir.clone(),
        no_session: session_args.no_session,
        session_title: session_args.session_title.clone(),
    };
    let cur = cell_r.lock().expect("会话 cell").clone();
    // /role 运行时切换 = 每轮按 cell 里的名字重载（fail-loud：文件没了就报前置失败）。
    let role_name = role_r.lock().expect("角色 cell").clone();
    let role_prompt = match &role_name {
        Some(name) => Some(load_role(paths_r.root(), name)?),
        None => None,
    };
    // #118：角色工具策略 sidecar（每轮重载；未知组/语法错 ⇒ 前置失败）。
    let role_policy = match &role_name {
        Some(name) => soxbot_core::prompt::load_role_policy(paths_r.root(), name)?,
        None => None,
    };
    let out = match cur {
        Some(id) => soxbot_runtime::run::run_once_in_session(
            &config_r,
            paths_r,
            workspace_r,
            goal,
            policy,
            cancel,
            &id,
            on_event,
            on_ask,
            role_prompt.as_deref(),
            role_policy.as_ref(),
            skill_roots_r,
            mcp_pool_r,
            &overrides,
        ),
        None => soxbot_runtime::run::run_once(
            &config_r,
            paths_r,
            workspace_r,
            goal,
            policy,
            cancel,
            on_event,
            on_ask,
            role_prompt.as_deref(),
            role_policy.as_ref(),
            skill_roots_r,
            mcp_pool_r,
            &overrides,
        ),
    }?;
    if !out.session_id.is_empty() {
        *cell_r.lock().expect("会话 cell") = Some(out.session_id.clone());
    }
    Ok(out)
}

fn cmd_tui(
    role: Option<String>,
    skills: soxbot_cli::SkillFlags,
    mcp: soxbot_cli::McpFlags,
    models: soxbot_cli::args::ModelFlags,
    session: soxbot_cli::args::SessionFlags,
) {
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
    // #106-T6：--role 启动校验 fail-closed（未知角色不进 TUI）——置于终端初始化**之前**（fail-fast：不开 raw mode 就拒绝）。
    if let Some(name) = &role
        && let Err(e) = soxbot_core::prompt::load_role(paths.root(), name)
    {
        eprintln!("{e}");
        std::process::exit(2);
    }
    // TUI 会话（#94/#97）：终端 IO 薄壳 + 注入式回环（状态区/横线/输入框布局见 render::build_frame）。
    let mut term = match Terminal::enter() {
        Ok(t) => t,
        Err(e) => {
            eprintln!("soxbot: 终端初始化失败（非交互环境请用 -p）：{e}");
            std::process::exit(1);
        }
    };
    // config 校验（与 -p 同源）：失败 ⇒ 还原终端后早退（fail-closed）。
    let mut config = match soxbot_runtime::config::Config::load(&paths.root().join("config.json")) {
        Ok(c) => c,
        Err(e) => {
            let _ = term.leave();
            eprintln!("soxbot: config.json 加载失败：{e}（先运行 soxbot --init）");
            std::process::exit(1);
        }
    };
    // #124 CLI-3：模型面覆盖（仅内存；TUI 每轮重读盘上配置的重放见 run_tui_round）。
    let target = match models.target() {
        Ok(t) => t,
        Err(e) => {
            let _ = term.leave();
            eprintln!("soxbot: {e}");
            std::process::exit(2);
        }
    };
    warn_thinking_not_wired(target.thinking.as_deref());
    if let Some(p) = &target.provider {
        config.default_provider = p.clone();
    }
    if !target.model.is_empty() {
        config.default_model = target.model.clone();
    }
    if let Some(t) = &target.thinking {
        config.default_thinking_level = t.clone();
    }
    // ── #124 CLI-4：会话面旗消费（TUI 面）──────────────────────────────────
    // 冲突/值形解析期已校验；此处只做消费。
    let plan = match session.plan() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("soxbot: {e}");
            std::process::exit(2);
        }
    };
    // 目录优先级：自带 > `--session-dir` > 缺省（与 `-p` 面同口径）。
    let sessions_dir = session_ref_dir(&plan.choice)
        .or_else(|| plan.dir.clone().map(std::path::PathBuf::from))
        .unwrap_or_else(|| paths.root().join("sessions"));
    // 裸 `-r`（Picker）：TUI 面弹终端选择器；其余走同一解析函数。
    let seeded: Option<String> =
        if matches!(plan.choice, soxbot_cli::args::SessionChoice::Picker) {
            match pick_session_interactive(&sessions_dir) {
                Ok(id) => Some(id),
                Err(e) => {
                    eprintln!("soxbot: {e}");
                    std::process::exit(1);
                }
            }
        } else {
            match resolve_session_target(&plan, &sessions_dir) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("soxbot: {e}");
                    std::process::exit(1);
                }
            }
        };
    let session_args = TuiSessionArgs {
        sessions_dir: Some(sessions_dir.clone()),
        no_session: matches!(plan.choice, soxbot_cli::args::SessionChoice::NoSession),
        session_title: plan.name.clone(),
    };
    let workspace = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let (config, paths, workspace) = (
        std::sync::Arc::new(config),
        std::sync::Arc::new(paths),
        std::sync::Arc::<std::path::Path>::from(workspace),
    );
    // cwd 显示（~ 缩写）与渠道/模型静态信息。
    let home = std::env::var("HOME").unwrap_or_default();
    let cwd_disp = workspace.display().to_string().replacen(&home, "~", 1);
    // #107-T5：技能根旗治理构造（--no-skills 全空；--skill 附加根）；计数/同源同一根。
    let skill_roots = soxbot_cli::tui_session::build_skill_roots(&paths, &workspace, &skills);
    let skill_count = soxbot_core::prompt::discover_skills(&skill_roots)
        .skills
        .len();
    let info = soxbot_cli::tui_session::TuiInfo {
        cwd: cwd_disp,
        provider_model: format!("{}/{}", config.default_provider, config.default_model),
        skill_count,
    };
    // 审批桥（生产）：hook 发问 → UI 状态栏显示 → y/a/n 应答。
    let (ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
    let (ans_tx, ans_rx) = std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
    let ans_rx_bridge = std::sync::Arc::new(std::sync::Mutex::new(Some(ans_rx)));
    let hook: soxbot_core::tools::approval::PromptHook = std::sync::Arc::new(move |cmd: &str| {
        let _ = ask_tx.send(cmd.to_string());
        let rx = ans_rx_bridge.lock().ok().and_then(|mut g| g.take());
        match rx {
            Some(rx) => rx
                .recv()
                .unwrap_or(soxbot_core::tools::approval::PromptAnswer::Deny),
            None => soxbot_core::tools::approval::PromptAnswer::Deny,
        }
    });
    let on_ask = Some(hook);
    let (paths_r, workspace_r) = (
        std::sync::Arc::clone(&paths),
        std::sync::Arc::clone(&workspace),
    );
    // #106-T2：会话 cell——首轮 fresh（T0 建会话），后续轮在既会话续（连续性）。
    // #124 CLI-4：CLI 旗可**预置**首轮会话（`-c`/`-r`/`--session`/`--fork`）。
    let session_cell: std::sync::Arc<std::sync::Mutex<Option<String>>> =
        std::sync::Arc::new(std::sync::Mutex::new(seeded));
    let cell_r = std::sync::Arc::clone(&session_cell);
    let role_cell: std::sync::Arc<std::sync::Mutex<Option<String>>> =
        std::sync::Arc::new(std::sync::Mutex::new(role));
    let role_r = std::sync::Arc::clone(&role_cell);
    let skill_roots_r = skill_roots.clone();
    // #108-T3：MCP 池（旗面构造一次；整个 TUI 会话存活——Drop reap）。
    let mcp_pool = build_mcp_pool(&mcp).unwrap_or_else(|e| {
        eprintln!("soxbot: {e}");
        std::process::exit(1);
    });
    let mcp_pool_r = mcp_pool.clone();
    // #124 CLI-3：模型面旗随 runner 闭包入（每轮重放）；#124 CLI-4：会话面同样。
    let models_r = models.clone();
    let session_args_r = session_args.clone();
    // #112-P4e（业主实测回流）：前置失败兜底——run_once 的 Err 路径（模型选择失败/
    // models.json 加载失败等）从不发 Finished ⇒ TUI 状态机永远停在 Thinking（存量
    // 挂死缺陷）。统一兜底：runner 出口保证**恰一次** Finished（fail-loud：失败原因
    // 仍经交付契约完整入流，本兜底只补状态机终止帧）。
    // #112-P4e（业主实测回流）：前置失败兜底——run_once 的 Err 路径从不发 Finished ⇒
    // TUI 状态机永远停在 Thinking（存量挂死缺陷）。run_round_with_backfill（lib 纯逻辑）
    // 统一兜底：runner 出口保证**恰一次** Finished；失败原因仍经交付契约完整入流。
    let runner: std::sync::Arc<soxbot_cli::tui_session::RunFn> = {
        let cell_r = std::sync::Arc::clone(&cell_r);
        std::sync::Arc::new(
            move |goal,
                  policy,
                  cancel,
                  on_event_raw: &mut dyn FnMut(&soxbot_core::agent::RunEvent),
                  on_ask| {
                soxbot_cli::tui_session::run_round_with_backfill(
                    |on_event| {
                        run_tui_round(
                            goal,
                            policy,
                            cancel,
                            on_event,
                            on_ask,
                            &cell_r,
                            &role_r,
                            &paths_r,
                            &workspace_r,
                            &skill_roots_r,
                            mcp_pool_r.as_ref(),
                            &models_r,
                            &session_args_r,
                        )
                    },
                    on_event_raw,
                )
            },
        )
    };
    // #112-P5a：pi-agent 配色初始化（红线探测 → COLORTERM/TERM 降级链 → 主题装配）。
    // —— P0 在此处加的 set_enabled 生产接线在 P4e runner 瘦身时被锚点区间替换误删
    //（TUI 自 054f040 起一直降级纯文本，fastlane 教训在案），本调用恢复并升级为
    // 主题 init（P5b 接 config.theme 持久化；P5c 接 system 主题 OSC 查询）。
    // #112-P5c：theme=system（或缺省）时先查终端配色——pi 同口径：100ms 窗口内
    // OSC 11 背景 + DA1 终点到达 ⇒ 按报告色生成 system 主题；超时/不答 ⇒ 探针暗底
    // 生成（保可用，fail-soft）。非 system 主题跳过查询（dark/light/自定义不依赖）。
    let theme_name = config.theme.clone().unwrap_or_else(|| "system".to_string());
    if theme_name == "system" {
        let _ = term.send_color_query();
        let mut acc = soxbot_shell_tui::backend::OscAccumulator::default();
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(100);
        let reported = loop {
            match term.drain_osc(&mut acc) {
                Ok(Some(colors)) => break colors,
                Ok(None) => {
                    if std::time::Instant::now() >= deadline {
                        break soxbot_shell_tui::backend::OscColors::default();
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Err(_) => break soxbot_shell_tui::backend::OscColors::default(),
            }
        };
        // shell-tui Rgb → cli Srgb 转换（依赖方向 cli→shell-tui 单向，桥接在调用点）。
        let to_srgb = |c: soxbot_shell_tui::render::Rgb| soxbot_cli::okhsl::Srgb {
            r: c.r,
            g: c.g,
            b: c.b,
        };
        let theme = soxbot_cli::tui_theme::system_from_report(
            reported.background.map(to_srgb),
            reported.foreground.map(to_srgb),
        );
        soxbot_cli::tui_theme::install(theme);
    }
    // #112-P6f：OSC 查询的**迟到应答**清理——100ms 窗口后终端仍可能回吐应答
    //（业主实测：应答被 crossterm 当按键写进输入行，屏上出现 `> ]10;rgb:` 一串）。
    // 再给 20ms 宽限排干（drain_osc 已是非阻塞，安全），把残留字节吞掉再进主循环。
    {
        let mut acc = soxbot_shell_tui::backend::OscAccumulator::default();
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(20);
        while std::time::Instant::now() < deadline {
            if term.drain_osc(&mut acc).is_err() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    soxbot_cli::tui_theme::init(Some(&theme_name), &paths.root().join("themes"));
    let exit = soxbot_cli::tui_session::run_tui(
        &mut term as &mut dyn soxbot_cli::tui_session::TermBackend,
        config,
        paths,
        std::sync::Arc::clone(&session_cell),
        std::sync::Arc::clone(&role_cell),
        workspace,
        info,
        runner,
        on_ask,
        &ask_rx,
        &ans_tx,
        mcp_pool.as_ref(),
        skill_roots,
        Some(&sessions_dir),
    );
    if let soxbot_cli::tui_session::TuiExit::Error(e) = exit {
        eprintln!("soxbot: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soxbot_cli::args::{SessionChoice, SessionPlan, SessionRef};

    /// 独立临时会话目录（含唯一后缀，避免并行用例互踩）。
    fn tmp_dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!(
            "soxbot-cli4-{tag}-{}-{}",
            std::process::id(),
            std::thread::current().name().unwrap_or("t").replace("::", "_")
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("建临时目录");
        d
    }

    fn plan(choice: SessionChoice) -> SessionPlan {
        SessionPlan {
            choice,
            dir: None,
            name: None,
        }
    }

    /// #124 CLI-4：`session_ref_dir` 只认 Resume/Fork 的自带目录。
    #[test]
    fn cli4_session_ref_dir_only_for_refs() {
        let r = |id: &str, dir: Option<&str>| SessionRef {
            id: id.into(),
            dir: dir.map(str::to_string),
        };
        assert_eq!(
            session_ref_dir(&SessionChoice::Resume(r("a", Some("/x")))),
            Some(std::path::PathBuf::from("/x"))
        );
        assert_eq!(
            session_ref_dir(&SessionChoice::Fork(r("a", Some("/y")))),
            Some(std::path::PathBuf::from("/y"))
        );
        assert_eq!(session_ref_dir(&SessionChoice::Resume(r("a", None))), None);
        assert_eq!(session_ref_dir(&SessionChoice::New), None);
        assert_eq!(session_ref_dir(&SessionChoice::Auto), None);
        assert_eq!(session_ref_dir(&SessionChoice::NoSession), None);
        assert_eq!(session_ref_dir(&SessionChoice::Continue), None);
        assert_eq!(session_ref_dir(&SessionChoice::Picker), None);
    }

    /// #124 CLI-4：`resolve_session_target` 三分支——新建类 / 报错类 / 查库类。
    #[test]
    fn cli4_resolve_session_target_branches() {
        let dir = tmp_dir("resolve");
        // Auto / New / NoSession ⇒ 不续跑（None）。
        for c in [
            SessionChoice::Auto,
            SessionChoice::New,
            SessionChoice::NoSession,
        ] {
            assert_eq!(
                resolve_session_target(&plan(c), &dir).unwrap(),
                None,
                "新建类应返 None"
            );
        }
        // 裸 `-r`（Picker）⇒ fail-loud（无交互）。
        let e = resolve_session_target(&plan(SessionChoice::Picker), &dir).unwrap_err();
        assert!(e.contains("交互选择"), "{e}");
        // Resume 直接透传 ID（存在性由 run_once_in_session 判）。
        assert_eq!(
            resolve_session_target(
                &plan(SessionChoice::Resume(SessionRef {
                    id: "abc".into(),
                    dir: None
                })),
                &dir
            )
            .unwrap()
            .as_deref(),
            Some("abc")
        );

        // 空库：`-c` ⇒ fail-loud（**不静默新建**）；Fork/Resume 未知 id 由 store 报错。
        let e = resolve_session_target(&plan(SessionChoice::Continue), &dir).unwrap_err();
        assert!(e.contains("没有可续的活跃会话"), "{e}");
        let e = resolve_session_target(
            &plan(SessionChoice::Fork(SessionRef {
                id: "no-such".into(),
                dir: None,
            })),
            &dir,
        )
        .unwrap_err();
        assert!(e.contains("分叉失败"), "{e}");

        // 有会话：`-c` 取最近活跃；`--fork` 产出**新**会话（标题带「（fork）」）。
        let store = soxbot_core::session::SessionStore::open(&dir, None).expect("开库");
        let m = store.create_session("原始").expect("建会话");
        assert_eq!(
            resolve_session_target(&plan(SessionChoice::Continue), &dir)
                .unwrap()
                .as_deref(),
            Some(m.id.as_str())
        );
        let forked = resolve_session_target(
            &plan(SessionChoice::Fork(SessionRef {
                id: m.id.clone(),
                dir: None,
            })),
            &dir,
        )
        .unwrap()
        .expect("fork 应给新 id");
        assert_ne!(forked, m.id, "fork 必须是新会话");
        let titles: Vec<String> = store.list().unwrap().into_iter().map(|s| s.title).collect();
        assert!(titles.iter().any(|t| t.contains("（fork）")), "{titles:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #124 CLI-4：TUI 选择器空库 ⇒ fail-loud（不静默挑一个）；不触 stdin。
    #[test]
    fn cli4_picker_empty_store_fails_loud() {
        let dir = tmp_dir("picker");
        let e = pick_session_interactive(&dir).unwrap_err();
        assert!(e.contains("没有可恢复的会话"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #124 CLI-3：`--thinking` 未接线告警**两分支**（有值告警 / 无值静默；不静默假装生效）。
    #[test]
    fn cli3_thinking_warning_branches() {
        warn_thinking_not_wired(None);
        warn_thinking_not_wired(Some("high"));
    }

    /// #124 CLI-2：帮助面全 topic（总览 + 6 个子命令 + 未知 topic 退总览）。
    #[test]
    fn cli2_help_topics_all() {
        cmd_help(None);
        for t in [
            "runtime", "doctor", "config", "install", "update", "init", "no-such-topic",
        ] {
            cmd_help(Some(t.to_string()));
        }
    }

    /// `--print-config-schema`：全量 schema 可渲染（纯函数，无 IO）。
    #[test]
    fn print_config_schema_runs() {
        cmd_print_config_schema();
    }
}
