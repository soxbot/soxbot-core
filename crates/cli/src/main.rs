//! `soxbot` 可执行入口（T9 dispatch）。
//!
//! 行为矩阵（裁定 #5/#6/#7）：`--init` 幂等生成；`-p` 装配后明确「执行循环未接线
//! （T12）」exit 3（不伪造 3 项契约、不静默成功）；`runtime start/status` 接 T2
//! lifecycle、`stop/restart/logs` 报「daemon 全功能任务」exit 3；默认进入 TUI（自动拉起
//! Runtime）；`--version` 打印占位值。

use soxbot_cli::tui_session::{
    TuiSessionArgs, pick_session_interactive, resolve_session_target, session_ref_dir,
};
use soxbot_cli::{
    AuthSub, BootstrapAction, Command, ConfigAction, EXIT_RUNTIME_NOT_WIRED, InitReport, ModelsSub,
    RuntimeSub, UpdateTarget, parse_args, run_init_with, tui_bootstrap, version_line,
};
use soxbot_core::i18n::{Key, Lang};
use soxbot_runtime::config_ops;
use soxbot_runtime::lifecycle::{self, SocketProbe, StartOutcome};
use soxbot_runtime::paths::RuntimePaths;
use soxbot_shell_tui::backend::{Terminal, TuiMode};

fn main() {
    // panic 落盘：备用屏内 stderr 不可见、退出后被清掉——hook 把载荷
    // 落 `<soxbot_home>/panics/panics.log`，事后可查（见 `panic_log` 模块）。
    soxbot_cli::panic_log::install();
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let command = match parse_args(&argv) {
        Ok(c) => c,
        Err(e) => {
            // #169：解析错误**按语言**渲染。语言取**轻量窥视**（与告警路径同口径，
            // 见 `emit_warnings`）——窥视读不到（无 config.json / 坏 JSON / HOME 未设）
            // ⇒ 回落 locale 判定链，故 `--init` 前的首次运行照常可用。
            eprintln!("soxbot: {}", e.message(config_lang_probe()));
            std::process::exit(2);
        }
    };
    match command {
        Command::Version => println!("{}", version_line()),
        Command::RenderGallery { color } => cmd_render_gallery(color),
        Command::Help { topic } => cmd_help(topic),
        Command::Init { force } => cmd_init(force),
        Command::Onboard => cmd_onboard(),
        Command::Doctor { export } => cmd_doctor(export),
        Command::Project(action) => cmd_project(&action),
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
            prompt,
            tools,
            ui,
            runtime,
            first,
            warnings,
        } => cmd_run_print(
            &goal, policy, role, skills, mcp, mode, models, session, first, prompt, tools, ui,
            runtime, warnings,
        ),
        Command::Runtime(sub) => cmd_runtime(sub),
        Command::Auth(sub) => cmd_auth(sub),
        Command::Config(action) => cmd_config(action),
        Command::Install { source } => cmd_install(&source),
        Command::Update { target } => cmd_update(target),
        Command::Models(sub) => cmd_models(sub),
        Command::Tui {
            role,
            skills,
            mcp,
            models,
            session,
            prompt,
            tools,
            ui,
            warnings,
        } => cmd_tui(
            role, skills, mcp, models, session, prompt, tools, ui, warnings,
        ),
        Command::ListModels { search } => cmd_list_models(search),
    }
}

/// [`ensure_initialized`] 的结果——**三态**，不是 bool。
///
/// 为什么必须区分 `Skipped` 与 `Cancelled`：非交互环境（无 tty）是**既有契约**的一部分
/// ——空目录跑裸 `soxbot` 必须仍然报「终端初始化失败（非交互环境请用 -p）」（`cli_entry`
/// 的 `tui_without_tty_fails_closed` 等 6 条测试钉着它），未知角色的 `exit 2` 也必须先
/// 于一切终端动作。若在非交互时也早退，就把这些既有契约抢掉了。
///
/// 只有**用户明确交互取消**（在向导里按回车/答 n）才早退——那种情况下继续走下去会先
/// 进备用屏再失败，用户会看到一次 TUI 闪退。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InitOutcome {
    /// 配置齐且可用（或本次引导成功）⇒ 继续原启动路径。
    Ready,
    /// 非交互环境：不引导、不写盘，**继续**走既有 fail-loud 路径（契约不变）。
    Skipped,
    /// 交互中用户取消，或向导失败 ⇒ 调用方早退，不进备用屏。
    Cancelled,
}

/// 首次运行自检：`~/.soxbot/` 缺 `config.json` 或 `models.json` 时，**交互终端**下
/// 直接进入 onboard 引导向导（选供应商 → 登录/填 key → 默认模型），不再问 `[y/N]`。
///
/// 非交互环境（stdin 或 stderr 不是 TTY）**不引导、不写盘**——保持既有 fail-loud 语义
/// （`Config::load` 报错并提示 `soxbot --init`）。
///
/// **本函数不 `exit`**，但**返回值区分「已完成引导」与「没有」**：调用方据此决定是否
/// 继续启动（TUI 面拿到 `false` ⇒ 直接 fail-loud 退出，**不进备用屏**，避免用户取消后
/// 看到一次 TUI 闪退）。
///
/// 引导成功写盘 ⇒ [`InitOutcome::Ready`]，由调用方走原启动路径（配置已齐 ⇒
/// `Config::load` 通过 ⇒ TUI 面直接进 TUI，`-p` 面直接跑）；非交互 ⇒
/// [`InitOutcome::Skipped`]（**继续**走既有 fail-loud 路径，保住无 tty / 未知角色等
/// 既有契约）；交互中取消或向导失败 ⇒ [`InitOutcome::Cancelled`]（调用方早退）。
///
/// 触发面有两类：
/// 1. `config.json` / `models.json` **缺失**（首次运行）；
/// 2. 两文件都在、但**默认 provider/model 选不出凭据**（用户改坏了 `apiKey` 的 `$ENV`、
///    或换机器后 ENV 没带过来）——旧行为是启动后一发请求就失败，对首次用户极不友好，
///    故也引导一次。判据与运行时同源（[`soxbot_cli::init::default_config_unusable`]）；
///    有显式 `--provider` / `--model` / `--api-key` 覆写时**不判定**（用户已自己指定）。
///
/// 所有人类可读输出一律写 **stderr**——`-p` 的 stdout 是机器可读面（json 事件流 /
/// rpc 帧），不得混入（`StderrIo` 即为此）。
fn ensure_initialized(paths: &RuntimePaths, has_explicit_override: bool) -> InitOutcome {
    // S9 / D10=A：每次启动都同步用户文档（幂等：版本一致时一个字节都不写）。
    // 放这里是因为它是 **TUI 与 `-p` 两条启动路径的共同入口**，不必给 `run_tui`
    // （90+ 测试调用点）加参数。失败只打一行告警，绝不阻断启动。
    if let Some(why) = soxbot_cli::init::sync_user_docs(paths) {
        eprintln!("{}", Key::DocsSyncWarn.render(config_lang_probe(), &[&why]));
    }
    let missing = soxbot_cli::init::missing_defaults(paths);
    // 触发面：文件缺失（reason = None），或文件齐但默认配置不可用（reason = Some(报文)）。
    let reason: Option<Option<String>> = if !missing.is_empty() {
        Some(None)
    } else {
        soxbot_cli::init::default_config_unusable(paths, has_explicit_override).map(Some)
    };
    let Some(reason) = reason else {
        // 无需引导（文件齐且可用，或有显式覆写）：就绪。
        return InitOutcome::Ready;
    };
    if !std::io::IsTerminal::is_terminal(&std::io::stdin())
        || !std::io::IsTerminal::is_terminal(&std::io::stderr())
    {
        // 非交互：不引导、不写盘。**继续**走既有 fail-loud 路径——无 tty 的 TUI 报
        // 「终端初始化失败」、未知角色报 exit 2 等既有契约都排在它后面，不得抢掉。
        return InitOutcome::Skipped;
    }
    let lang = config_lang_probe();
    if let Some(cause) = &reason {
        // 「配置在但不可用」：先问一句（`[Y/n]`，缺省同意——用户的目标就是能用起来）。
        // 明确拒答 ⇒ 不写盘、回落 fail-loud，让用户自己修配置。
        eprint!(
            "{}",
            Key::AutoInitProviderUnusable.render(lang, &[cause.as_str()])
        );
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line).is_ok()
            && matches!(line.trim().to_ascii_lowercase().as_str(), "n" | "no")
        {
            eprintln!("{}", Key::AutoInitDeclined.get(lang));
            return InitOutcome::Cancelled;
        }
    } else {
        eprintln!(
            "{}",
            Key::AutoInitEnterOnboard.render(lang, &[&missing_names(paths)])
        );
    }
    let store = onboard_credential_store(paths);
    let catalog = soxbot_core::provider::ProviderCatalog::builtin();
    let mut io = StderrIo;
    match soxbot_cli::onboard::run_onboard_with_live(
        paths,
        lang,
        &mut io,
        Some(&store),
        &catalog,
        &soxbot_cli::onboard::RealOAuth,
        Some(&soxbot_cli::onboard::RealLiveModels),
    ) {
        Ok(Some(_)) => {
            // 写盘成功 ⇒ true，让原启动路径继续（TUI 直接进 TUI）；报告走 stderr。
            eprintln!(
                "{}",
                Key::AutoInitCreated.render(lang, &[&paths.root().display().to_string()])
            );
            InitOutcome::Ready
        }
        Ok(None) => {
            // 用户取消：**不写盘**，调用方早退（不进备用屏，避免闪一次 TUI）。
            eprintln!("{}", Key::AutoInitDeclined.get(lang));
            InitOutcome::Cancelled
        }
        Err(e) => {
            // 向导失败（catalog 为空 / 写盘失败）同上早退。
            eprintln!("soxbot onboard: {e}");
            InitOutcome::Cancelled
        }
    }
}

/// 缺失文件的名字串（提示文案用；与 [`soxbot_cli::init::missing_defaults`] 同序）。
fn missing_names(paths: &RuntimePaths) -> String {
    soxbot_cli::init::missing_defaults(paths)
        .iter()
        .map(|p| p.display().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// `onboard` 的 **stderr 版** IO：`say` 写 stderr，读行同 [`TermIo`]。
///
/// 用于首次运行自动引导——`-p` 面的 stdout 是机器可读面（json 事件流 / rpc 帧），
/// 向导的人类可读提示不得混入。
struct StderrIo;

impl soxbot_cli::OnboardIo for StderrIo {
    fn say(&mut self, line: &str) {
        eprintln!("{line}");
    }
    fn read_line(&mut self, echo: bool) -> Option<String> {
        use std::io::{BufRead as _, Write as _};
        let mut line = String::new();
        if !echo {
            let _guard = soxbot_shell_tui::secret::EchoGuard::new().ok();
            let _ = std::io::stderr().flush();
            let n = std::io::stdin().lock().read_line(&mut line).ok()?;
            if n == 0 {
                return None;
            }
            eprintln!();
            return Some(line);
        }
        let _ = std::io::stderr().flush();
        let n = std::io::stdin().lock().read_line(&mut line).ok()?;
        if n == 0 { None } else { Some(line) }
    }
    fn open_browser(&mut self, url: &str) -> bool {
        TermIo.open_browser(url)
    }
}

/// #169 T3：按语言渲染解析期告警（`soxbot: ` 前缀由这里拼，与其余面同款）。
///
/// 语言取**轻量窥视**（`peek_lang`）而非完整 `Config::load`：告警必须在 config 的
/// 完整校验**之前**打印（配置缺失/损坏时不得被静默吞掉——本轮 A/B 实测过该回归）。
fn emit_warnings(warnings: &[soxbot_cli::args::ParseWarning], root: &std::path::Path) {
    if warnings.is_empty() {
        return;
    }
    let lang = soxbot_core::i18n::resolve_lang(soxbot_cli::args::peek_lang(root).as_deref()).lang;
    for w in warnings {
        eprintln!("{}", w.message(lang));
    }
}

/// #169 T3：**解析失败路径**的生效语言（config 尚未加载 ⇒ 只能轻量窥视）。
///
/// 窥视失败（无 `SOXBOT_HOME`/`HOME`、无 `config.json`、坏 JSON）⇒ `None` ⇒ 回落
/// locale 判定链。**不得 fail-loud**：这是「打印一条错误」的辅助，不能在错误路径上再造错误。
fn config_lang_probe() -> Lang {
    let peeked = soxbot_runtime::paths::RuntimePaths::resolve()
        .ok()
        .and_then(|p| soxbot_cli::args::peek_lang(p.root()));
    soxbot_core::i18n::resolve_lang(peeked.as_deref()).lang
}

/// 读首轮 stdin（#132 T4.3）：**非 TTY**时才读；TTY ⇒ `None`（不阻塞交互，AC-8）。
///
/// 上限 [`soxbot_runtime::run::STDIN_LIMIT_BYTES`]；超限或非 UTF-8 ⇒ fail-loud（exit 2）。
/// 判定与限流逻辑在 runtime（可测、计入覆盖率）；此处只做「取流 + 报错退出」。
fn read_stdin_or_exit() -> Option<String> {
    let mut h = std::io::stdin();
    let is_tty = std::io::IsTerminal::is_terminal(&h);
    match soxbot_runtime::run::read_stdin_capped(
        &mut h,
        is_tty,
        soxbot_runtime::run::STDIN_LIMIT_BYTES,
    ) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("soxbot: {e}");
            std::process::exit(2);
        }
    }
}

/// `-h` / `--help`（#124 CLI-2）：帮助文本由 `help.rs` 的表派生（单一真源，AC-9 机械断言）。
/// 未知 topic ⇒ 退总览（`parse_args` 只会产出已知 topic，此分支实际不可达）。
/// `--help` / `<子命令> --help`：按**生效语言**渲染（#169 T3：`lang` 决定界面语种）。
///
/// ★ 语言判定**不读 config**：`--help` 必须在**没有** `config.json` 时也可用
///   （首次安装用户靠它自助），故只走 locale 判定链（`config.lang` 缺省即"未覆盖"）。
fn cmd_help(topic: Option<String>) {
    let lang = soxbot_core::i18n::resolve_lang(None).lang;
    let text = topic
        .as_deref()
        .and_then(|t| soxbot_cli::help::subcommand(t, lang))
        .unwrap_or_else(|| soxbot_cli::help::top_level(lang));
    println!("{text}");
}

/// #126：档位归并（`--thinking` > 角色 `[model].thinking` > `config.default_thinking_level`）
/// ——**判定在 lib 侧**（[`soxbot_runtime::run::resolve_thinking_level`]）；
/// CLI 只负责把**生效值**写回 `config.default_thinking_level`（下游唯一读点）。
/// 角色段非法 / 值非法 ⇒ 退出 2（fail-loud）。
fn apply_thinking_or_exit(
    cli: Option<&str>,
    role_name: Option<&str>,
    home: &std::path::Path,
    config: &mut soxbot_runtime::config::Config,
) {
    let role_level = match role_name {
        Some(name) => match soxbot_core::prompt::load_role_thinking(home, name) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("soxbot: {e}");
                std::process::exit(2);
            }
        },
        None => None,
    };
    match soxbot_runtime::run::resolve_thinking_level(
        cli,
        role_level,
        &config.default_thinking_level,
    ) {
        Ok(level) => config.default_thinking_level = level.as_str().to_string(),
        Err(e) => {
            eprintln!("soxbot: {e}");
            std::process::exit(2);
        }
    }
}

/// **backlog-model-auto-toggle S5（D10/D12）**：`--model auto` 的应用点（**只在启动时调用**）。
///
/// 语义：`--model auto` 不是模型名——不写 `defaultModel`，只把 `decision.enabled` 翻成
/// `true`（`defaultModel` 不动，留作关路由时的回落基准）。
///
/// **只启动时应用一次，不每轮重放**（D12）：TUI 里之后 `/model <具体模型>` 写盘
/// `decision.enabled=false` ⇒ 下一轮热读后路由真的关掉，旗标不抢回。
/// （与 `--offline` 的「每轮重放」不同款：那是一个会话级意图，而 auto 是用户可随时
/// 在 TUI 里推翻的开关。）
///
/// decision 未齐备（缺段 / 缺 `model` / 缺 `low`）⇒ **exit 2 + 指名缺失项**（TC-MAT-5-2）；
/// 齐备 ⇒ 写盘 `decision.enabled=true`（已开则不写）；写盘后以内存复核，失败即退 2。
fn apply_model_auto_or_exit(
    target: &soxbot_cli::args::ModelTarget,
    paths: &RuntimePaths,
    config: &mut soxbot_runtime::config::Config,
    lang: Lang,
) {
    use soxbot_core::i18n::Key;
    if !target.auto {
        return;
    }
    let missing = match config.decision.as_ref() {
        None => Some("decision"),
        Some(d) if d.model.as_deref().is_none_or(|s| s.trim().is_empty()) => Some("decision.model"),
        Some(d) if d.low.as_deref().is_none_or(|s| s.trim().is_empty()) => Some("decision.low"),
        _ => None,
    };
    if let Some(m) = missing {
        eprintln!(
            "soxbot: {}",
            Key::ErrModelAutoNeedsDecision.render(lang, &[m])
        );
        std::process::exit(2);
    }
    if config.decision.as_ref().is_some_and(|d| d.enabled) {
        return; // 已开：幂等，不重写盘。
    }
    if let Err(e) = soxbot_runtime::config_ops::set(paths, "decision.enabled", "true") {
        eprintln!(
            "soxbot: {}",
            soxbot_core::i18n::Key::ErrModelAutoWriteFailed.render(lang, &[&e.message(lang)])
        );
        std::process::exit(2);
    }
    // 写盘后重读，确认内存态真的翻了（不谎报已开启）。
    match soxbot_runtime::config::Config::load(&paths.root().join("config.json")) {
        Ok(c) if c.decision.as_ref().is_some_and(|d| d.enabled) => *config = c,
        Ok(_) => {
            eprintln!(
                "soxbot: {}",
                Key::CliConfigReloadFailed.render(lang, &["decision.enabled"])
            );
            std::process::exit(2);
        }
        Err(e) => {
            eprintln!(
                "soxbot: {}",
                Key::CliConfigReloadFailed.render(lang, &[&e.message(lang)])
            );
            std::process::exit(2);
        }
    }
}

/// `--list-models [search]`（#124 CLI-3）：列出 models.json 可用模型（可选子串过滤）。
/// 渲染画廊（诊断工具面；`--color` = 测试模式豁免，见 `render_gallery::run`）。
fn cmd_render_gallery(color: bool) {
    soxbot_cli::render_gallery::run(color);
}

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
            let lang = soxbot_core::i18n::resolve_lang(
                soxbot_cli::args::peek_lang(paths.root()).as_deref(),
            )
            .lang;
            eprintln!(
                "soxbot: {}",
                soxbot_core::i18n::Key::ErrModelsLoadFailed.render(lang, &[&e.message(lang)])
            );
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
        // #169 T3：`--list-models` 是纯 CLI 面（不加载 config）⇒ 与解析错误同口径：
        // 轻量窥视 `config.lang`，读不到则回落 locale 判定链。
        let lang = config_lang_probe();
        match &search {
            Some(s) => {
                eprintln!("soxbot: {}", Key::ModelsNoMatch.render(lang, &[s]));
                std::process::exit(1);
            }
            None => {
                eprintln!("soxbot: {}", Key::ModelsEmptyList.get(lang));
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
fn cmd_init(force: bool) {
    // #169 T3：`--init` 必须在**没有** `config.json` 时可用（首次安装用户靠它自助）
    // ⇒ 语言只走 locale 判定链（不读 config；与 `cmd_help` 同口径）。
    let lang = soxbot_core::i18n::resolve_lang(None).lang;
    let paths = match RuntimePaths::resolve() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("soxbot init: {e}");
            std::process::exit(1);
        }
    };
    // S9 / D10=A：文档同步在 `run_init_with` 内完成，`docs_written` 回报本次是否真写了。
    let print_report = |report: &InitReport| {
        println!("soxbot init @ {}", paths.root().display());
        for o in &report.outcomes {
            println!("  {:<36} {}", o.verb(lang), o.path().display());
        }
        if let Some(ex) = &report.role_example {
            println!("  {:<36} {}", ex.verb(lang), ex.path().display());
        }
        if report.all_skipped() {
            println!("{}", Key::InitAllSkipped.get(lang));
        }
        if report.role_example.is_some() {
            println!("{}", Key::InitRoleExampleHint.get(lang));
        }
        // S9 / D10=A：文档已同步 ⇒ 告诉用户它在哪（只在本次确有写入时才说，
        // 避免每次 `--init` 都重复一行——`UpToDate` 时静默）。
        if report.docs_written {
            println!(
                "{}",
                Key::InitDocsHint.render(
                    lang,
                    &[&soxbot_cli::user_docs::docs_dir(paths.root())
                        .display()
                        .to_string()]
                )
            );
        }
    };
    match run_init_with(&paths, force) {
        Ok(report) => print_report(&report),
        Err(e) => {
            eprintln!("soxbot init: {}", e.message(lang));
            std::process::exit(1);
        }
    }
}

/// `onboard` 的终端 IO：`say` 写 stdout；`read_line(echo)` 从 stdin 读一行
/// （`echo=false` 时经 `EchoGuard` 关回显，读完恢复）。
struct TermIo;

impl soxbot_cli::OnboardIo for TermIo {
    fn say(&mut self, line: &str) {
        println!("{line}");
    }
    fn read_line(&mut self, echo: bool) -> Option<String> {
        use std::io::{BufRead as _, Write as _};
        let mut line = String::new();
        if !echo {
            // 掩码输入：关回显（非 tty ⇒ Err ⇒ 退回普通读取，不硬错）。
            let _guard = soxbot_shell_tui::secret::EchoGuard::new().ok();
            let _ = std::io::stdout().flush();
            let n = std::io::stdin().lock().read_line(&mut line).ok()?;
            if n == 0 {
                return None;
            }
            println!();
            return Some(line);
        }
        let _ = std::io::stdout().flush();
        let n = std::io::stdin().lock().read_line(&mut line).ok()?;
        if n == 0 { None } else { Some(line) }
    }
    /// 用系统默认浏览器打开 URL（macOS `open` / Linux `xdg-open`）。
    ///
    /// 返回 `true` 表示「已派发」（不是「成功」）；无命令可用 ⇒ `false`（调用方打印 URL）。
    fn open_browser(&mut self, url: &str) -> bool {
        let cmd = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        std::process::Command::new(cmd)
            .arg(url)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .is_ok()
    }
}

/// 交互环境下的凭据存储：跨平台单一真源（macOS 系统 keychain；其余平台 auth.json 0600）。
fn onboard_credential_store(
    paths: &RuntimePaths,
) -> Box<dyn soxbot_core::provider::keychain::CredentialStore> {
    soxbot_core::provider::keychain::default_store(paths.root())
}

/// `soxbot onboard`：首次引导（行式 CLI）。
///
/// 非交互终端（stdin 或 stdout 非 TTY）⇒ 报错退出 1，**不写盘**。
fn cmd_onboard() {
    let lang = soxbot_core::i18n::resolve_lang(None).lang;
    if !std::io::IsTerminal::is_terminal(&std::io::stdin())
        || !std::io::IsTerminal::is_terminal(&std::io::stdout())
    {
        eprintln!("soxbot onboard: {}", Key::OnboardNoTty.get(lang));
        std::process::exit(1);
    }
    let paths = match RuntimePaths::resolve() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("soxbot onboard: {e}");
            std::process::exit(1);
        }
    };
    let store = onboard_credential_store(&paths);
    let catalog = soxbot_core::provider::ProviderCatalog::builtin();
    let mut io = TermIo;
    // **S5**：生产入口显式注入 live `/v1/models` 拉取（库的默认入口不联网）。
    match soxbot_cli::onboard::run_onboard_with_live(
        &paths,
        lang,
        &mut io,
        Some(&store),
        &catalog,
        &soxbot_cli::onboard::RealOAuth,
        Some(&soxbot_cli::onboard::RealLiveModels),
    ) {
        Ok(Some(_)) => {
            println!("{}", Key::OnboardNextHint.get(lang).to_string());
        }
        Ok(None) => std::process::exit(1),
        Err(e) => {
            eprintln!("soxbot onboard: {e}");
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
        // #169 T3：`doctor` 亦须在无 `config.json` 时可用 ⇒ 同 `--init`/`--help` 走 locale 链。
        let lang = soxbot_core::i18n::resolve_lang(None).lang;
        match soxbot_runtime::doctor::export(&paths, &version_line(), &cwd) {
            Ok(dir) => println!(
                "{}",
                Key::DoctorExportDone.render(lang, &[&dir.display().to_string()])
            ),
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
///
/// ★ **T4 裁定 A**：错误体与警告在此**按生效语言就地渲染**（签名不变）。后果已登记：
/// `-p` 面的 rpc Error 帧文本会随 `lang` 变（机器可读面的 `code` 不受影响）。
fn build_mcp_pool(
    flags: &soxbot_cli::McpFlags,
    lang: soxbot_core::i18n::Lang,
    root: &std::path::Path,
) -> Result<Option<std::sync::Arc<soxbot_core::mcp::McpPool>>, String> {
    if flags.no_mcp {
        return Ok(None);
    }
    // #173 M1（F-1）：mcp.json 文件基线（存在才读；解析 fail-closed 定位字段）。
    let mcp_path = root.join("mcp.json");
    let mut specs: Vec<soxbot_core::mcp::McpServerSpec> = Vec::new();
    if mcp_path.exists() {
        let raw = std::fs::read_to_string(&mcp_path).map_err(|e| {
            soxbot_core::i18n::Key::ErrMcpConfigRead
                .render(lang, &[&mcp_path.display().to_string(), &e.to_string()])
        })?;
        let file_specs =
            soxbot_core::mcp_config::parse_mcp_json(&raw).map_err(|e| e.to_string())?;
        for s in file_specs {
            specs.push(s.into_pool_spec());
        }
    }
    // 旗标解析（既有 `--mcp name=path`；S4 口径不变）。
    let mut flag_specs = Vec::new();
    for s in &flags.servers {
        let Some((name, path)) = s.split_once('=') else {
            return Err(soxbot_core::i18n::Key::ErrMcpNeedsNamePath.render(lang, &[s]));
        };
        flag_specs.push(soxbot_core::mcp_config::McpFileSpec {
            name: name.to_string(),
            path: path.to_string(),
            args: Vec::new(),
        });
    }
    // 合并语义（AC-2）：文件基线 + 旗标同名覆盖 + 告警。文件空且旗标空 ⇒ None（零变化）。
    let (merged, merge_warnings) = soxbot_core::mcp_config::merge_specs(
        specs
            .into_iter()
            .map(|s| soxbot_core::mcp_config::McpFileSpec {
                name: s.name,
                path: s.path,
                args: s.args,
            })
            .collect(),
        flag_specs,
    );
    if merged.is_empty() {
        return Ok(None);
    }
    for w in &merge_warnings {
        eprintln!("{}", soxbot_core::i18n::Key::McpWarnLine.render(lang, &[w]));
    }
    let pool_specs: Vec<soxbot_core::mcp::McpServerSpec> = merged
        .into_iter()
        .map(soxbot_core::mcp_config::McpFileSpec::into_pool_spec)
        .collect();
    let (pool, warnings) = soxbot_core::mcp::McpPool::spawn_all(&pool_specs).map_err(|e| {
        soxbot_core::i18n::Key::ErrMcpConnectFailed.render(lang, &[&e.message(lang)])
    })?;
    for w in &warnings {
        eprintln!(
            "{}",
            soxbot_core::i18n::Key::McpWarnLine.render(lang, &[&w.render(lang)])
        );
    }
    Ok(Some(std::sync::Arc::new(pool)))
}

/// `-p`：真执行（进程内单次 Run，#83 裁定 #3）——流式透传 + 契约输出。
/// 成功 exit 0；失败/取消/前置错误 exit 1（**失败也要交付**：两种路径都打印契约）。
/// **#124 CLI-5**：CLI 侧原样值 ⇒ 运行时覆盖（**`text|path` 的 IO 在 CLI 侧**，解析器不读文件）。
///
/// 失败（`@路径` 缺失 / 文件不可读 / 非 UTF-8）⇒ **fail-loud**：stderr + `exit 2`。
/// ★ 绝不静默降级成字面文本——那会把「路径」当提示词发给模型，且用户毫不知情。
fn resolve_prompt_overrides_or_exit(
    p: &soxbot_cli::args::PromptFlags,
) -> soxbot_runtime::run::PromptOverrides {
    let res = (|| -> Result<soxbot_runtime::run::PromptOverrides, String> {
        Ok(soxbot_runtime::run::PromptOverrides {
            system_prompt: p
                .system_prompt
                .as_deref()
                .map(|v| soxbot_runtime::run::resolve_prompt_value("--system-prompt", v))
                .transpose()?,
            append_system_prompt: p
                .append_system_prompt
                .as_deref()
                .map(|v| soxbot_runtime::run::resolve_prompt_value("--append-system-prompt", v))
                .transpose()?,
            no_context_files: p.no_context_files,
        })
    })();
    match res {
        Ok(v) => v,
        Err(e) => {
            eprintln!("soxbot: {e}");
            std::process::exit(2);
        }
    }
}

/// **#124 CLI-6**：CLI 旗值 ⇒ 核心选择面（**纯映射**，判定在 `RolePolicy::allows`）。
fn tool_selection(
    f: &soxbot_cli::args::ToolFlags,
) -> soxbot_core::tools::registry::CliToolSelection {
    soxbot_core::tools::registry::CliToolSelection {
        tools: f.tools.as_ref().map(|v| v.iter().cloned().collect()),
        exclude: f.exclude.iter().cloned().collect(),
        no_tools: f.no_tools,
        no_builtin: f.no_builtin,
    }
}

/// **#124 CLI-7** `--verbose`：启动期把**解析后的关键状态**打到 stderr（人读；**不改行为**）。
///
/// 与 pi 的差异：pi 是「覆盖 `quietStartup`」；本仓**没有** startup 静默机制 ⇒ 本旗**只增不减**。
fn verbose_dump(
    face: &str,
    config: &soxbot_runtime::config::Config,
    paths: &RuntimePaths,
    theme: Option<&str>,
    offline: bool,
    extra: &[(&str, String)],
    lang: Lang,
) {
    // 口径（算什么）在 lib 侧单点：`cli::verbose::startup_lines`（可测）；本函数只管写。
    for line in
        soxbot_cli::verbose::startup_lines(face, config, paths.root(), theme, offline, extra, lang)
    {
        eprintln!("{line}");
    }
}

/// #194 CLI-8 T2：attach 会话循环（握手 → SessionCreate/Resume → RunStart → 事件泵 → 终态退出）。
fn cmd_run_attach(
    paths: &RuntimePaths,
    goal: &str,
    runtime: &soxbot_cli::args::RuntimeFlags,
    session: &soxbot_cli::args::SessionFlags,
) {
    let _ = runtime; // AttachUrl 面在 T3 细化；缺省 socket 路径当前已覆盖
    if let Err(e) = cmd_run_attach_inner(paths, goal, session) {
        // AC-1：attach 显式失败 ⇒ fail-loud，不静默回落本地模式。
        eprintln!("soxbot attach: {e}");
        std::process::exit(1);
    }
}

/// attach 会话主体（供 attach 直连与 spawn 转接两个入口共用）。
fn cmd_run_attach_inner(
    paths: &RuntimePaths,
    goal: &str,
    session: &soxbot_cli::args::SessionFlags,
) -> Result<(), String> {
    let mut client = soxbot_cli::attach::AttachClient::connect(&paths.socket())?;
    // 会话旗对齐（AC-2）：Auto/New ⇒ 新建；Resume(显式 id) ⇒ 服务端查存在即恢复；
    // Continue/Picker/Fork/无 id 形态 ⇒ 首版 fail-loud（daemon 面未接选择器/fork 语义，诚实降级）。
    let session_id = match session.plan() {
        Ok(p) => match &p.choice {
            soxbot_cli::args::SessionChoice::Auto | soxbot_cli::args::SessionChoice::New => {
                client.session_create(p.name.as_deref().unwrap_or("cli attach"))
            }
            soxbot_cli::args::SessionChoice::Resume(r) => client
                .session_get(&r.id)
                .and_then(|found| found.ok_or_else(|| format!("session not found: {}", r.id))),
            other => {
                // wire 恒 zh（attach inner 无 lang 通道；原文案本就是中文，行为不变）。
                return Err(soxbot_core::i18n::Key::CliAttachShapeUnsupported
                    .render(soxbot_core::i18n::Lang::Zh, &[&format!("{other:?}")]));
            }
        },
        Err(e) => {
            return Err(e.message(soxbot_core::i18n::Lang::Zh));
        }
    };
    let session_id = session_id?;
    client.run(&session_id, goal).map(|_| ())
}

/// True when `goal` is a task-board command that the `-p` surface runs locally.
///
/// Scope 1 (owner decision): only `/tasks` and `/task`. The first whitespace-delimited
/// word must be exactly one of those two, so `/tasksx` and `/tasklist` are not matched.
/// Returns the argument text that follows the command word (empty for a bare command).
fn local_task_request(goal: &str) -> Option<String> {
    let trimmed = goal.trim_start();
    let (word, rest) = trimmed
        .split_once(char::is_whitespace)
        .unwrap_or((trimmed, ""));
    if word == "/tasks" || word == "/task" {
        Some(rest.trim().to_string())
    } else {
        None
    }
}

/// Local `/tasks` and `/task` handling for the `-p` surface (no model, no network).
///
/// Mirrors the TUI branch in `tui_session.rs`: parsing lives in `soxbot_core::tasks`
/// (pure logic), I/O goes only through `TaskStore`. Output is printed to stdout.
/// Returns the process exit code: 0 on success, 1 on any failure.
///
/// `session` (S2): the id of the session the `-p` run belongs to, taken from
/// `--session <id>`; `None` without that flag. `anchor` / `unanchor` need it;
/// `handoff` is refused here (it needs the session transcript and a model call —
/// run it in the TUI); `resume` works without it.
fn cmd_task_local(raw: &str, session: Option<&str>) -> i32 {
    let lang = config_lang_probe();
    let workspace = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let store = soxbot_core::tasks::TaskStore::at_workspace(&workspace);
    let request = match soxbot_core::tasks::parse_task_request(raw) {
        Ok(r) => r,
        Err(e) => {
            println!("{}", Key::TaskCmdBad.render(lang, &[&e.to_string()]));
            println!("{}", Key::TaskCmdUsage.render(lang, &[]));
            return 1;
        }
    };
    if matches!(request, soxbot_core::tasks::TaskRequest::Handoff) {
        println!("{}", Key::TaskHandoffNoSession.get(lang));
        return 1;
    }
    match soxbot_core::tasks::run_request(&store, request, lang, session) {
        soxbot_core::tasks::TaskOutcome::Done(lines) => {
            for line in lines {
                println!("{line}");
            }
            0
        }
        soxbot_core::tasks::TaskOutcome::Failed(lines) => {
            for line in lines {
                println!("{line}");
            }
            1
        }
        // Unreachable: `Handoff` is refused above; kept exhaustive on purpose.
        soxbot_core::tasks::TaskOutcome::NeedsHandoff { .. } => 1,
    }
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
    first: soxbot_cli::args::FirstArgs,
    prompt: soxbot_cli::args::PromptFlags,
    tools: soxbot_cli::args::ToolFlags,
    ui: soxbot_cli::args::UiFlags,
    runtime: soxbot_cli::args::RuntimeFlags,
    warnings: Vec<soxbot_cli::args::ParseWarning>,
) {
    // agent-autonomy-loop S1 增量：`-p` 面对 `/tasks` 与 `/task` 本地分流（范围 1）。
    // 仅这两条命令在本地执行：不读 stdin、不装配 runtime、不加载模型、不联网。
    // 其余输入（含其它 `/` 开头者）行为不变，照旧交给模型。
    // 放在一切副作用之前：早于 prompt 覆盖解析、stdin 读取与 RuntimePaths 解析。
    // S2：锚定类子命令的会话 id 取自 `--session <id>`（`session.plan()` 是纯解析，
    // 无副作用，可在此提前调用；无该旗标 ⇒ `None`）。
    if let Some(rest) = local_task_request(goal) {
        let sid = session.plan().ok().and_then(|p| match p.choice {
            soxbot_cli::args::SessionChoice::Resume(r)
            | soxbot_cli::args::SessionChoice::Fork(r) => Some(r.id),
            _ => None,
        });
        let code = cmd_task_local(&rest, sid.as_deref());
        if code != 0 {
            std::process::exit(code);
        }
        return;
    }
    // #124 CLI-5：系统提示面覆盖（text|path 的 IO 在 CLI 侧；失败 fail-loud）。
    let prompt_ov = resolve_prompt_overrides_or_exit(&prompt);
    // #132 T4.3：stdin 只在**非 TTY**时读（TTY ⇒ 不读，绝不阻塞交互——AC-8）。
    // 超限/非 UTF-8 ⇒ fail-loud（不静默截断）。
    let stdin_text = read_stdin_or_exit();
    let paths = match RuntimePaths::resolve() {
        Ok(p) => p,
        Err(e) => {
            let out = soxbot_runtime::run::failure_contract(&e.to_string());
            println!("{}", out.contract);
            std::process::exit(1);
        }
    };
    // #194 CLI-8 T2：`--runtime` 分派（AC-1 旗面语义）。attach ⇒ 全链路走 daemon；
    // local（auto 且 socket 不可达）⇒ 原有本地路径零变化（AC-4）。
    // 首次运行：缺 config.json / models.json（或默认配置不可用）⇒ 交互终端下进
    // onboard 向导（非交互保持 fail-loud）。`-p` 面忽略返回值：引导未完成时由下面
    // 既有的失败契约自然收尾（不需要也不会提前 exit）。
    let explicit_override =
        models.provider.is_some() || models.model.is_some() || models.api_key.is_some();
    // `-p` 面**忽略结果**：引导未完成时由下面既有的失败契约自然收尾（不提前 exit）。
    let _ = ensure_initialized(&paths, explicit_override);
    match soxbot_cli::attach::decide(
        paths.socket().exists(),
        runtime.mode,
        runtime.url.as_deref(),
    ) {
        soxbot_cli::attach::AttachDecision::Local => {}
        soxbot_cli::attach::AttachDecision::AttachDefault => {
            cmd_run_attach(&paths, goal, &runtime, &session);
            return;
        }
        soxbot_cli::attach::AttachDecision::AttachUrl(_) => {
            // T3：显式 url（含 host:port）——首版只支持 unix socket 路径，缺省 socket 已由 AttachDefault 覆盖。
            cmd_run_attach(&paths, goal, &runtime, &session);
            return;
        }
        soxbot_cli::attach::AttachDecision::SpawnDaemon => {
            // #194 T3：显式 spawn 子进程 daemon ⇒ 等 socket 就绪后转 attach；
            // run 结束（或失败）后守卫句柄 Drop 终止子进程（生命周期跟随客户端）。
            // `auto` 永不走到这里（避免意外挂后台进程——草案 AC-1）。
            let spawned = match soxbot_cli::spawn_daemon::spawn_and_wait(
                &paths.socket(),
                &paths.root(),
                std::time::Duration::from_secs(30),
            ) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("soxbot runtime spawn: {e}");
                    std::process::exit(1);
                }
            };
            let result = cmd_run_attach_inner(&paths, goal, &session);
            drop(spawned); // Drop ⇒ kill + wait（非 detach）
            match result {
                Ok(()) => {}
                Err(e) => {
                    eprintln!("soxbot attach: {e}");
                    std::process::exit(1);
                }
            }
            return;
        }
    }
    // #169 T3：解析期告警**在 config 完整校验之前**打印——配置缺失/损坏时它们
    // 不得被静默吞掉（旧实现在解析期打印，正是这个语义）。语言用轻量窥视取
    // （`peek_lang`：读不到 ⇒ 走 locale 判定链），因为它必须在 `Config::load` 之前。
    emit_warnings(&warnings, paths.root());
    // #169 T4-D：`e` 是 `RuntimeError`（**已整链入表**）⇒ 按生效语言取词，不再恒中文。
    let lang =
        soxbot_core::i18n::resolve_lang(soxbot_cli::args::peek_lang(paths.root()).as_deref()).lang;
    let mut config = match soxbot_runtime::config::Config::load(&paths.root().join("config.json")) {
        Ok(c) => c,
        Err(e) => {
            let out = soxbot_runtime::run::failure_contract(
                &soxbot_core::i18n::Key::CliConfigLoadFailed.render(lang, &[&e.message(lang)]),
            );
            println!("{}", out.contract);
            std::process::exit(1);
        }
    };
    // #124 CLI-3：模型面覆盖（**仅内存**——-p 面为一次性进程，不写盘上 config.json）。
    let lang = soxbot_core::i18n::resolve_lang(config.lang.as_deref()).lang;
    let target = match models.target() {
        Ok(t) => t,
        Err(e) => {
            eprintln!("soxbot: {}", e.message(lang));
            std::process::exit(2);
        }
    };
    if let Some(p) = &target.provider {
        config.default_provider = p.clone();
    }
    if !target.model.is_empty() {
        config.default_model = target.model.clone();
    }
    // **backlog-model-auto-toggle S5（D10）**：`--model auto` = 开路由旗标（不是模型名）。
    apply_model_auto_or_exit(&target, &paths, &mut config, lang);
    // #126：档位（CLI > 角色段 > config）归并后写回 config（单一真源）。
    apply_thinking_or_exit(
        target.thinking.as_deref(),
        role.as_deref(),
        paths.root(),
        &mut config,
    );
    // ── #124 CLI-4：会话面旗消费 ────────────────────────────────────────────
    // 冲突/值形已在解析期校验（`parse_args` 内已跑 `session.plan()`）；此处只做消费。
    let plan = match session.plan() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("soxbot: {}", e.message(lang));
            std::process::exit(2);
        }
    };
    // 目录优先级：`--session <dir>/<id>.jsonl` 自带 > `--session-dir` > 缺省。
    let sessions_dir = session_ref_dir(&plan.choice)
        .or_else(|| plan.dir.clone().map(std::path::PathBuf::from))
        .unwrap_or_else(|| paths.root().join("sessions"));
    // #149 P1：本工作区作用域键（会话归属/过滤同源；`-c` 与 `-r` 都用它）。
    let workspace = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let scope = soxbot_core::session::scope_key(&workspace);
    // 本次要跑的**既有**会话（`None` = 新建 / `--no-session` 不落盘）。
    let resume_id = match resolve_session_target(&plan, &sessions_dir, &scope) {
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
        // #132 T4.2：首轮消息的非 `-p` 输入。**裁定 (b)** ⇒ 附件只来自裸位置参数；
        // `-p` 的值始终是字面文本，此处**不**对它做任何识别。
        first: soxbot_runtime::run::FirstInputs {
            stdin_text,
            attachments: first.attachments.iter().map(|a| a.path.clone()).collect(),
            literals: first.literals.clone(),
        },
        prompt: prompt_ov,
        // #151：--advisor 旗标（单会话；优先于 config.advisorModel）。
        // #173 M4（AC-5）：模型覆盖仅派生链使用；CLI 主面恒 None（现状零变化）。
        advisor: models.advisor.clone(),
        model_spec: None,
        // **会话模型隔离**：CLI 主面不显式注入——`run_once_in_session` 按会话 DB 行
        // 自读兜底（`/model` 写进行 ⇒ 下一轮即用；未自选 ⇒ 跟随全局默认，语义不变）。
        session_model: None,
        // ADR-033 M2：CLI 主面恒 false（缺省 ⇒ 现状字节级不变；派生链经 clone 后置 true）。
        skip_recover: false,
        subagent: false, // ADR-101：CLI 主面恒顶层（守卫启用）
        // **#esc-stop-all（2026-11）**：-p 面无 TUI 跨线程取消需求 ⇒ 不接 kill 通道。
        bg_kill: None,
        steer_inbox: None,  // CLI 主面：无 /send 排水口（TUI 派生链专属）
        origin_label: None, // CLI 主面 origin 如实为 spawn/send 语义；chain 标签由 /chain 入口自带
        // ADR-043 #186：新建会话缺省 Normal（会话内 `/plan` 切换在 TUI 面）。
        session_mode: soxbot_core::session::model::SessionMode::Normal,
        // #196 M3（Q3A）：`--dangerously-bypass` 沙盒放宽（仅显式旗标；缺省 false 零变化）。
        dangerously_bypass: ui.dangerously_bypass,
        // `-p` 单轮面：无会话级 Lane C 记忆（每轮单次调用，无跨轮语义）。
        lane_c_allowed: None,
    };
    // #107-T5：技能根构造受旗治理（--no-skills 全空；--skill 附加根）。
    let skill_roots = soxbot_cli::tui_session::build_skill_roots(&paths, &workspace, &skills);
    // #108-T3：MCP 池（--no-mcp/未给 ⇒ None；连接失败 ⇒ 契约+exit 1——fail-closed）。
    let mcp_pool = match build_mcp_pool(&mcp, lang, paths.root()) {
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
    // #173 M3：hooks 声明层（$SOXBOT_HOME/hooks.json 存在才装配；解析 fail-closed）。
    let hooks_runner: Option<soxbot_core::hooks::HookRunner> = {
        let hooks_path = paths.root().join("hooks.json");
        if hooks_path.exists() {
            match std::fs::read_to_string(&hooks_path)
                .map_err(|e| e.to_string())
                .and_then(|raw| {
                    soxbot_core::hooks::parse_hooks_json(&raw).map_err(|e| e.to_string())
                }) {
                Ok(specs) if !specs.is_empty() => {
                    let sink: soxbot_core::hooks::InjectSink =
                        std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
                    let lang_lang = lang;
                    Some(soxbot_core::hooks::HookRunner::new(
                        specs,
                        sink,
                        std::sync::Arc::new(move |line: String| {
                            eprintln!("{line}");
                            let _ = lang_lang;
                        }),
                    ))
                }
                Ok(_) => None, // 空声明
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(1);
                }
            }
        } else {
            None
        }
    };
    let mut on_event = |ev: &soxbot_runtime::run::RunEvent| {
        // #173 M3：hooks 派发（异步 spawn——不阻塞事件链；delta/usage 类不订阅）。
        if let Some(hr) = &hooks_runner {
            match ev {
                soxbot_runtime::run::RunEvent::RoundStarted(n) => {
                    hr.dispatch_async(
                        soxbot_core::hooks::HookEventName::RoundStarted,
                        serde_json::json!({ "round": n }),
                    );
                }
                soxbot_runtime::run::RunEvent::ToolStarted { name, args } => {
                    hr.dispatch_async(
                        soxbot_core::hooks::HookEventName::ToolStarted,
                        serde_json::json!({ "name": name, "args": args }),
                    );
                }
                soxbot_runtime::run::RunEvent::ToolFinished {
                    name,
                    ok,
                    summary,
                    duration_ms,
                } => {
                    hr.dispatch_async(soxbot_core::hooks::HookEventName::ToolFinished, serde_json::json!({ "name": name, "ok": ok, "duration_ms": duration_ms, "summary_len": summary.len() }));
                }
                soxbot_runtime::run::RunEvent::NodeStarted {
                    node_id,
                    done,
                    total,
                } => {
                    hr.dispatch_async(
                        soxbot_core::hooks::HookEventName::NodeStarted,
                        serde_json::json!({ "node_id": node_id, "done": done, "total": total }),
                    );
                }
                soxbot_runtime::run::RunEvent::NodeFinished {
                    node_id,
                    ok,
                    done,
                    total,
                } => {
                    hr.dispatch_async(soxbot_core::hooks::HookEventName::NodeFinished, serde_json::json!({ "node_id": node_id, "ok": ok, "done": done, "total": total }));
                }
                soxbot_runtime::run::RunEvent::Finished(o) => {
                    let (ok, detail) = match o {
                        soxbot_core::agent::RunOutcome::Succeeded => {
                            (true, "succeeded".to_string())
                        }
                        soxbot_core::agent::RunOutcome::Cancelled => {
                            (false, "cancelled".to_string())
                        }
                        soxbot_core::agent::RunOutcome::Failed(d) => {
                            (false, format!("failed: {d}"))
                        }
                    };
                    hr.dispatch_async(
                        soxbot_core::hooks::HookEventName::RunFinished,
                        serde_json::json!({ "ok": ok, "outcome": detail }),
                    );
                }
                _ => {}
            }
        }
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
    // #124 CLI-6：CLI 工具面选择与角色策略**合流**（交集语义）——prompt 工具段 /
    // request.tools / 执行层纵深拒绝三处因此共用一个判定点。
    let role_policy = soxbot_core::tools::registry::merge_cli_selection(
        role_policy.as_ref(),
        &tool_selection(&tools),
    );
    // #124 CLI-7：`--offline` ⇒ 本进程强制关 net 组（口径 = 真的没有外发能力，不静默假装联网可用）。
    soxbot_cli::verbose::apply_offline(&mut config, ui.offline);
    // #124 CLI-7 ②(a)：`--theme` / `--use-theme` 同一槽——同给且不一致 ⇒ fail-loud（exit 2）。
    if let Err(e) = ui.theme_name() {
        eprintln!("soxbot: {}", e.message(lang));
        std::process::exit(2);
    }
    // `-p` 面没有界面 ⇒ 如实提示「只影响 TUI」（不静默）。
    if let Some(n) = soxbot_cli::verbose::ui_only_note(&ui, lang) {
        eprintln!("soxbot: {n}");
    }
    if ui.verbose {
        verbose_dump(
            "-p",
            &config,
            &paths,
            None,
            ui.offline,
            &[
                (
                    Key::VerboseKeyGoalChars.get(lang),
                    Key::VerboseGoalCharsValue.render(lang, &[&goal.chars().count().to_string()]),
                ),
                (
                    Key::VerboseKeyRenderMode.get(lang),
                    Key::VerboseRenderModePrintFace.render(lang, &[ui.tui_mode_name()]),
                ),
            ],
            lang,
        );
    }
    // **S4（longrun-stability）**：三面共用同一个运行级守护入口。
    //
    // 此前 `-p` 直调 `run_once*`：没有看门狗（卡住不判死）、没有账本续跑
    // （整轮 Error 就停在那里）——与 TUI 的待遇不同源。
    // 现在 `run_with_guardian` 一次给两样：看门狗（无进展 / 墙钟）+ 账本续跑 ≤3。
    //
    // `idle` / `wall` 都从配置折算（`run.idleTimeoutSecs` / `run.maxWallSecs`）——
    // 与 TUI 巡检、子代理看护同一个真源（唯一折算点 `resolved_*`）。
    let mut guardian = soxbot_core::agent::GuardianLedger::new(Vec::new());
    let run_result = soxbot_runtime::guardian_run::run_with_guardian(
        config.run.resolved_idle_timeout_secs(),
        config.run.resolved_max_wall_secs(),
        &cancel,
        &mut guardian,
        |on_ev, attempt_cancel| match &resume_id {
            Some(id) => soxbot_runtime::run::run_once_in_session(
                &config,
                &paths,
                &workspace,
                goal,
                policy,
                attempt_cancel,
                id,
                on_ev,
                None,
                role_prompt.as_deref(),
                role_policy.as_ref(),
                &skill_roots,
                mcp_pool.as_ref(),
                &overrides,
                role.as_deref(), // #173 M4：can_delegate 门控（续跑面同源）
            ),
            None => soxbot_runtime::run::run_once(
                &config,
                &paths,
                &workspace,
                goal,
                policy,
                attempt_cancel,
                on_ev,
                None,
                role_prompt.as_deref(),
                role_policy.as_ref(),
                &skill_roots,
                mcp_pool.as_ref(),
                &overrides,
                role.as_deref(), // #173 M4（AC-5）：can_delegate 门控与派生链用
            ),
        },
        &mut on_event,
    );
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
    let lang = soxbot_core::i18n::resolve_lang(None).lang;
    let editor = std::env::var("EDITOR")
        .ok()
        .filter(|s| !s.trim().is_empty());
    let Some(editor) = editor else {
        eprintln!("soxbot config edit: {}", Key::ConfigEditNoEditor.get(lang));
        std::process::exit(1);
    };
    let path = config_ops::config_path(paths);
    let status = std::process::Command::new(&editor).arg(&path).status();
    match status {
        Ok(st) if st.success() => match config_ops::validate_file(paths) {
            Ok(warnings) => {
                for w in warnings {
                    // #169 T4-B：同上，结构化警告按生效语言渲染。
                    eprintln!("{}", w.render_line(lang));
                }
                println!("{}", Key::ConfigEditDone.get(lang));
            }
            Err(e) => {
                // `e` 是 `RuntimeError`（他 crate 中文）⇒ 保留原文（同上）。
                eprintln!("soxbot config edit: {e}");
                std::process::exit(1);
            }
        },
        Ok(st) => {
            eprintln!(
                "soxbot config edit: {}",
                Key::ConfigEditEditorExit
                    .render(lang, &[&editor, &st.code().unwrap_or(1).to_string()])
            );
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!(
                "soxbot config edit: {}",
                Key::ConfigEditSpawnFailed.render(lang, &[&editor, &e.to_string()])
            );
            std::process::exit(1);
        }
    }
}

/// `install <source>`（#107-T2/T3）：统一走 `install_from`（path 落位 / git clone / npm pack）。
fn cmd_install(source: &str) {
    let lang = soxbot_core::i18n::resolve_lang(None).lang;
    let paths = match RuntimePaths::resolve() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("soxbot install: {e}");
            std::process::exit(1);
        }
    };
    match soxbot_runtime::installer::install_from(&paths, source, now_secs()) {
        Ok(rep) => println!(
            "{}",
            Key::InstallDone.render(
                lang,
                &[
                    &rep.name,
                    &rep.dest.display().to_string(),
                    rep.kind,
                    &rep.files.to_string()
                ]
            )
        ),
        Err(e) => {
            eprintln!("soxbot install: {e}");
            std::process::exit(1);
        }
    }
}

/// `update <target>`（#107-T3）：skills 重拉 / models 诚实回显 / self 零执行。
/// `models sync`（S5/Q15）：拉聚合平台目录 → 生成 models.json 候选片段。
///
/// fail-closed 语义：网络失败 / 非法响应 / 空目录 ⇒ stderr + exit 1，**不产出文件**；
/// `--out` 只写候选片段路径，**永不写 models.json**（唯一真源不可被工具静默改写）。
fn cmd_models(sub: ModelsSub) {
    let ModelsSub::Sync { url, out } = sub;
    let paths = match RuntimePaths::resolve() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("soxbot models sync: {e}");
            std::process::exit(2);
        }
    };
    // 目录地址：显式 --url > models.json 单 provider 的 baseUrl。
    let dir_url = match url {
        Some(u) => u,
        None => {
            let cfg = match soxbot_core::provider::config::ModelsConfig::load(
                &paths.root().join("models.json"),
            ) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!(
                        "{}",
                        Key::SyncErrCannotReadModels.render(Lang::Zh, &[&e.to_string()])
                    );
                    std::process::exit(2);
                }
            };
            if cfg.providers.len() != 1 {
                eprintln!(
                    "{}",
                    soxbot_core::i18n::Key::SyncErrAmbiguousProvider.render(
                        soxbot_core::i18n::Lang::Zh,
                        &[&cfg.providers.len().to_string()],
                    )
                );
                std::process::exit(2);
            }
            let base = cfg.providers.values().next().map(|p| p.base_url.clone());
            match base {
                Some(b) if !b.is_empty() => soxbot_core::provider::sync::catalog_url(&b),
                _ => {
                    eprintln!(
                        "{}",
                        soxbot_core::i18n::Key::SyncErrMissingBaseUrl
                            .render(soxbot_core::i18n::Lang::Zh, &[])
                    );
                    std::process::exit(2);
                }
            }
        }
    };
    // 真网络 fetch：传输层错误重试 0 次（目录拉取幂等但贵；fail-closed 快败）。
    let fetch = |u: &str| -> Result<String, String> {
        // 复用 core 的依赖面：真实 fetch 居 core（cli 不新增依赖）。
        soxbot_core::provider::sync::http_fetch_catalog(u)
    };
    let result = soxbot_core::provider::sync::generate_fragment(move |_| fetch(&dir_url));
    let fragment = match result {
        Ok(f) => f,
        Err(e) => {
            eprintln!("soxbot models sync: {e}");
            std::process::exit(1);
        }
    };
    match out {
        Some(path) => {
            if std::fs::write(&path, &fragment).is_err() {
                eprintln!("{}", Key::SyncErrWriteFailed.render(Lang::Zh, &[&path]));
                std::process::exit(1);
            }
            println!("{}", Key::SyncDoneWritten.render(Lang::Zh, &[&path]));
        }
        None => print!("{fragment}"),
    }
}

fn cmd_update(target: UpdateTarget) {
    let paths = match RuntimePaths::resolve() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("soxbot update: {e}");
            std::process::exit(1);
        }
    };
    let self_lines = || {
        let lang = soxbot_core::i18n::resolve_lang(None).lang;
        println!("{}", version_line());
        println!("{}", Key::UpdateSelfManager.get(lang));
        println!("{}", Key::UpdateSelfNoExec.get(lang));
    };
    match target {
        UpdateTarget::Skills | UpdateTarget::All => {
            // S5：官方层先拉（`soxbot/skills` → `~/.soxbot/skills/official/`）。
            // 网络失败只回一行告警，不让 `update` 整体失败——用户装过的技能仍然有效。
            match soxbot_runtime::installer::update_official_skills(
                &paths,
                now_secs(),
                soxbot_runtime::installer::official_fetch,
                soxbot_runtime::installer::official_env,
            ) {
                Ok(lines) => {
                    for l in lines {
                        println!("{l}");
                    }
                }
                Err(e) => {
                    // 结构性失败（解包布局不对等）才在这里报错退出。
                    eprintln!("soxbot update skills: {e}");
                    std::process::exit(1);
                }
            }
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
///
/// **S6**：实现已上移到 `soxbot_cli::now_secs`（`tui_session` 的 `/update skills` 共用，
/// 单一真源）；此处保留薄转发，`main.rs` 内部调用点无需改动。
fn now_secs() -> u64 {
    soxbot_cli::now_secs()
}

/// `auth <list|check>`（#176 T2）：凭据面查看与健康检查——**纯读**，不改任何状态。
///
/// 口径（对齐 `doctor` 凭据链只读探测，同源解析链）：
/// - `list`：逐 provider 报 `api / baseUrl / 凭据形态`（`$ENV` 引用 / 无鉴权）；exit 0。
/// - `check`：逐 provider **实际解析**凭据（ENV 非空命中 → keychain 回退，macOS 生产装配同源）；
///   健康 ⇒ `ok`，缺 ⇒ `missing`；**任一缺失 exit 1**，全健康 exit 0；models.json 坏 ⇒ exit 2。
/// - 任何路径**都不输出密钥值**（R13：doctor 同款）。
/// - 文案固定中文（机器可读面，`doc_fixed_zh` 判例 §26.4）；✔/✘ 前缀与 doctor 一致。
fn cmd_auth(sub: AuthSub) {
    use soxbot_core::i18n::Key;
    let doc = |key: Key, args: &[&str]| soxbot_runtime::error::doc_fixed_zh(key, args);
    let paths = match RuntimePaths::resolve() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("soxbot auth: {e}");
            std::process::exit(2);
        }
    };
    let models = match soxbot_core::provider::config::ModelsConfig::load(
        &paths.root().join("models.json"),
    ) {
        Ok(m) => m,
        Err(e) => {
            let lang = soxbot_core::i18n::resolve_lang(
                soxbot_cli::args::peek_lang(paths.root()).as_deref(),
            )
            .lang;
            eprintln!(
                "soxbot: {}",
                Key::ErrModelsLoadFailed.render(lang, &[&e.message(lang)])
            );
            std::process::exit(2);
        }
    };
    let api_name = |api: soxbot_core::provider::config::Api| match api {
        soxbot_core::provider::config::Api::OpenAiCompletions => "openai-completions",
        soxbot_core::provider::config::Api::AnthropicMessages => "anthropic-messages",
        soxbot_core::provider::config::Api::AzureOpenai => "azure-openai",
        soxbot_core::provider::config::Api::Bedrock => "bedrock",
        soxbot_core::provider::config::Api::Vertex => "vertex",
        soxbot_core::provider::config::Api::OpenAiResponses => "openai-responses",
        soxbot_core::provider::config::Api::GeminiCodeAssist => "gemini-code-assist",
    };
    // 凭据形态（原样引用，不回显值）：$ENV 引用 / keychain:// 引用 / 无鉴权（None）。
    let cred_form = |api_key_ref: Option<&String>| match api_key_ref {
        Some(r) if r.starts_with("keychain://") => "keychain".to_string(),
        Some(r) => r.clone(), // `$ENV_VAR` 原样；明文已在 load 阶段被拒
        None => "-".to_string(),
    };
    if models.providers.is_empty() {
        eprintln!("{}", doc(Key::ModelsEmptyList, &[]));
        std::process::exit(2);
    }
    let mut missing = 0usize;
    for (name, p) in &models.providers {
        match sub {
            AuthSub::List => {
                println!(
                    "{name}\tapi={}\tbaseUrl={}\tcredential={}",
                    api_name(p.api),
                    p.base_url,
                    cred_form(p.api_key_ref.as_ref()),
                );
            }
            AuthSub::Check => {
                // 实际解析（doctor `probe_credential` 同源）：$VAR → ENV 非空命中？→ keychain 回退。
                let (state, detail) = match p.api_key_ref.as_deref() {
                    None => ("ok", doc(Key::DocCredNoAuth, &[])),
                    Some(r) if r.starts_with("keychain://") => {
                        // keychain:// 引用面（net.search 判例）：不在此展开解析——只报形态可查。
                        ("ok", doc(Key::DocCredKeychainRef, &[r]))
                    }
                    Some(var) if var.len() > 1 => {
                        let v = &var[1..];
                        let env_hit = std::env::var(v).ok().filter(|s| !s.is_empty()).is_some();
                        if env_hit {
                            ("ok", doc(Key::DocCredEnvHit, &[v]))
                        } else {
                            // S2：跨平台凭据存储（macOS keychain；其余 auth.json）——单一真源。
                            use soxbot_core::provider::keychain::CredentialStore;
                            let store =
                                soxbot_core::provider::keychain::default_store(paths.root());
                            match store.get(soxbot_core::provider::keychain::SERVICE_DEFAULT, v) {
                                Ok(Some(_)) => ("ok", doc(Key::DocCredKeychainHit, &[v])),
                                Ok(None) => {
                                    missing += 1;
                                    ("missing", doc(Key::DocCredBothMiss, &[v]))
                                }
                                Err(e) => {
                                    // fail-loud 面不静默判死：报告为 missing（脚本可判）。
                                    missing += 1;
                                    let reason = e.to_string();
                                    ("missing", doc(Key::DocCredKeychainErr, &[v, &reason]))
                                }
                            }
                        }
                    }
                    Some(_) => {
                        missing += 1;
                        ("missing", doc(Key::DocCredR13EmptyVar, &[]))
                    }
                };
                let mark = if state == "ok" { "✔" } else { "✘" };
                println!(
                    "{mark} {name}\t{state}\t{detail}\tapi={}\tcredential={}",
                    api_name(p.api),
                    cred_form(p.api_key_ref.as_ref()),
                );
            }
        }
    }
    if let AuthSub::Check = sub {
        if missing > 0 {
            eprintln!(
                "{}",
                doc(Key::DocCredMissingSummary, &[&missing.to_string()])
            );
            std::process::exit(1);
        }
    }
}

/// `runtime <sub>`：start/status 接 T2 lifecycle；stop/restart/logs → T10。
fn cmd_runtime(sub: RuntimeSub) {
    let lang = soxbot_core::i18n::resolve_lang(None).lang;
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
                SocketProbe::Reachable => println!(
                    "{}",
                    Key::RuntimeRunning.render(lang, &[&paths.socket().display().to_string()])
                ),
                SocketProbe::Absent => println!("{}", Key::RuntimeNotRunning.get(lang)),
                SocketProbe::NotReady => {
                    println!("{}", Key::RuntimeSocketStale.get(lang));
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
            Ok(StartOutcome::BecameDaemon {
                stale,
                lock,
                socket,
            }) => {
                if stale {
                    eprintln!("{}", Key::RuntimeStaleLockTaken.get(lang));
                }
                println!(
                    "{}",
                    Key::RuntimeLockAcquired.render(lang, &[&socket.display().to_string()])
                );
                // CLI-8 T1（#194）：daemon 进入 serve 循环（RunStart 执行核装配；
                // 锁保活 = daemon 存活；SIGTERM / ctrl_c 停机）。此前「取锁即返回」
                // 是 T12 侦察确认的欠账——daemon 起了却不能跑 Run。
                match soxbot_runtime::daemon::serve_forever(lock) {
                    Ok(()) => {}
                    Err(e) => {
                        eprintln!("soxbot runtime start: {e}");
                        std::process::exit(1);
                    }
                }
            }
            Ok(StartOutcome::Attach { socket }) => {
                println!(
                    "{}",
                    Key::RuntimeAttachExisting.render(lang, &[&socket.display().to_string()])
                );
            }
            Ok(StartOutcome::NotReady { error }) => {
                // `error` 是 `RuntimeError`（他 crate 中文）⇒ 只拼前缀会成半翻译，
                // 与 `--list-models` 同类：保留原文，见台账 §24.2。
                eprintln!("soxbot runtime start: {error}");
                std::process::exit(1);
            }
            Err(e) => {
                eprintln!("soxbot runtime start: {e}");
                std::process::exit(1);
            }
        },
        RuntimeSub::Stop | RuntimeSub::Restart | RuntimeSub::Logs => {
            // ★ 前缀含二进制名 + 面名（机器标识，不翻译），但**分隔冒号随语言**：
            //   中文面用全角「：」（AC-10 冻结形态），en/ja 用半角「: 」
            //   ——否则 en 面会留下中文标点（半翻译）。
            let prefix = if lang == Lang::Zh {
                "soxbot runtime："
            } else {
                "soxbot runtime: "
            };
            eprintln!(
                "{prefix}{}",
                Key::RuntimeNotWired.render(
                    lang,
                    &[match sub {
                        RuntimeSub::Stop => "stop",
                        RuntimeSub::Restart => "restart",
                        _ => "logs",
                    }]
                )
            );
            std::process::exit(EXIT_RUNTIME_NOT_WIRED);
        }
        // P1 / plan-memory-dream：约束库离线复核（默认 dry-run；--apply 才写库）。
        RuntimeSub::Dream { apply, max_items } => cmd_runtime_dream(apply, max_items),
    }
}

/// `runtime dream [--apply] [--max-items N]`（P1 / plan-memory-dream S3）。
///
/// fail-closed（D9/3C）：模型不可用/输出不合规/库损坏 ⇒ `eprintln` + **exit 1**
/// （库不变）；成功 ⇒ 报告到 stdout + exit 0。取消（Ctrl+C）不特判——dream 是
/// 一次性同步调用，进程退出即取消。
fn cmd_runtime_dream(apply: bool, max_items: Option<usize>) {
    let paths = match RuntimePaths::resolve() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("soxbot runtime: {e}");
            std::process::exit(1);
        }
    };
    let config = match soxbot_runtime::config::Config::load(&paths.root().join("config.json")) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("soxbot runtime: {e}");
            std::process::exit(1);
        }
    };
    let cancel = std::sync::atomic::AtomicBool::new(false);
    match soxbot_runtime::run::dream_now(&config, &paths, apply, max_items, &cancel) {
        Ok(report) => print!("{report}"),
        Err(e) => {
            eprintln!("soxbot runtime dream: {e}");
            std::process::exit(1);
        }
    }
}

/// 默认：进入 TUI（TC-AC7-4——自动拉起 Runtime；交互循环真机走查 → T13）。

/// TUI 单轮运行体（#112-P4e 从 runner 闭包抽出：便于在出口统一兜底 Finished 帧）。
#[allow(clippy::too_many_arguments)]
fn run_tui_round(
    goal: &str,
    // **#149 P4a**：本轮 `@path` 附件（出现序；空 = 无附件 ⇒ 与既有行为逐字节一致）。
    attachments: &[String],
    policy: soxbot_runtime::ApprovalPolicy,
    cancel: &std::sync::atomic::AtomicBool,
    on_event: &mut dyn FnMut(&soxbot_core::agent::RunEvent),
    on_ask: Option<soxbot_core::tools::approval::PromptHook>,
    cell_r: &std::sync::Arc<std::sync::Mutex<Option<String>>>,
    role_r: &std::sync::Arc<std::sync::Mutex<Option<String>>>,
    // **ADR-043 #186**：会话模式 cell（每轮重放；`/plan` 切换面）。
    mode_r: &std::sync::Arc<std::sync::Mutex<soxbot_core::session::model::SessionMode>>,
    paths_r: &std::sync::Arc<RuntimePaths>,
    workspace_r: &std::sync::Arc<std::path::Path>,
    skill_roots_r: &soxbot_core::prompt::SkillRoots,
    mcp_pool_r: Option<&std::sync::Arc<soxbot_core::mcp::McpPool>>,
    models: &soxbot_cli::args::ModelFlags,
    session_args: &TuiSessionArgs,
    // #124 CLI-5：系统提示面覆盖（每轮重放，与 models 同生命周期——否则第二轮起静默失效）。
    prompt_ov: &soxbot_runtime::run::PromptOverrides,
    // #124 CLI-6：工具面选择（同理由每轮合流——角色策略每轮重载，选择须跟着重放）。
    tool_sel: &soxbot_core::tools::registry::CliToolSelection,
    // #124 CLI-7：`--offline`（同样每轮重放：TUI 每轮重读 config.json）。
    offline: bool,
    // #196 M3（Q3A）：`--dangerously-bypass`（同 offline 每轮重放纪律）。
    dangerously_bypass: bool,
    // **ADR-033 M3（D3 传送）**：intercom 共享 steer 队列（本会话 serve 线程入队 ⇒
    // 远端 `/tell` 的 RunSteer 在主 Run 轮边界排水）。`None` = intercom 未启用。
    steer: Option<std::sync::Arc<std::sync::Mutex<soxbot_runtime::steer::SteerQueue>>>,
    // **#esc-stop-all（2026-11）**：后台任务 kill 通道（cmd_tui 构造、TUI 主线程
    // 与 Run 线程共享同一 `Arc<BgTaskRegistry>`；每轮重放——与 steer 同款纪律）。
    bg_kill: Option<std::sync::Arc<soxbot_core::agent::bg_registry::BgTaskRegistry>>,
    // **会话级 Lane C 记忆（`lane-c-session-memory`）**：业主按 `a` 记住的难逆命令文本，
    // 由 TUI 会话持有、每轮传入同一 `Arc` ⇒ `a` 对 Lane C 也真的跨轮生效
    //（旧实现这份表建在每轮新建的 `ApprovalStack` 里 ⇒ 只在本轮内有效）。
    lane_c_allowed: &std::sync::Arc<
        std::sync::Mutex<std::collections::HashSet<String>>,
    >,
) -> Result<soxbot_runtime::run::RunOnceOutcome, String> {
    use soxbot_core::prompt::load_role;
    // #112-P1：配置热生效——每轮重读盘上 config.json（单一真源；与 role 每轮重载同构）。
    let reload_lang =
        soxbot_core::i18n::resolve_lang(soxbot_cli::args::peek_lang(paths_r.root()).as_deref())
            .lang;
    let mut loaded = soxbot_runtime::config::Config::load(&paths_r.root().join("config.json"))
        .map_err(|e| {
            soxbot_core::i18n::Key::CliConfigReloadFailed
                .render(reload_lang, &[&e.message(reload_lang)])
        })?;
    // #124 CLI-3：CLI 面模型覆盖**每轮重放**——TUI 每轮重读盘上配置（#112-P1 热生效），
    // 覆盖须与之同生命周期；否则第二轮起静默失效（fail-silent 陷阱）。
    // #124 CLI-7：`--offline` 每轮强制关 net（覆盖盘上配置，不静默放行外发）。
    soxbot_cli::verbose::apply_offline(&mut loaded, offline);
    let target = models
        .target()
        .map_err(|e| e.message(soxbot_core::i18n::resolve_lang(loaded.lang.as_deref()).lang))?;
    if let Some(p) = &target.provider {
        loaded.default_provider = p.clone();
    }
    if !target.model.is_empty() {
        loaded.default_model = target.model.clone();
    }
    // **backlog-model-auto-toggle S5（D12）**：`--model auto` **故意不在这里重放**——
    // 它在 `cmd_tui` 启动时已落盘一次（`decision.enabled=true`）；每轮重放会让 TUI 里
    // `/model <具体模型>` 写入的 `decision.enabled=false` 被旗标抢回。盘上配置是真源。
    // #126：档位**每轮重放**（TUI 每轮重读 config.json ⇒ 不重放会从第二轮起静默失效）。
    // 角色名在此单独取一次（与本轮 role_prompt / role_policy 同源；下方再用一次）。
    let round_role = role_r.lock().expect("角色 cell").clone();
    apply_thinking_or_exit(
        target.thinking.as_deref(),
        round_role.as_deref(),
        paths_r.root(),
        &mut loaded,
    );
    let config_r = std::sync::Arc::new(loaded);
    // #124 CLI-3：`--api-key` 覆盖随每轮下达（含续跑面）；#124 CLI-4：会话面同源。
    let overrides = soxbot_runtime::run::RunOverrides {
        api_key: models.api_key.clone(),
        sessions_dir: session_args.sessions_dir.clone(),
        no_session: session_args.no_session,
        session_title: session_args.session_title.clone(),
        // #132 T4.2/T4.4：`-p` 面首轮输入（stdin/位置文本）TUI 面不适用（交互终端不读
        // stdin）；**#149 P4a**：TUI 输入行的 `@path` 附件由此进——语义与 `-p` 面同源
        //（`assemble_first_message` 的沙箱/魔数/DEC 单一真源），只是载体不同。
        first: soxbot_runtime::run::FirstInputs {
            stdin_text: None,
            attachments: attachments.to_vec(),
            literals: Vec::new(),
        },
        prompt: prompt_ov.clone(),
        // #151：--advisor 旗标（单会话；优先于 config.advisorModel）。
        // #173 M4（AC-5）：模型覆盖仅派生链使用；CLI 主面恒 None（现状零变化）。
        advisor: models.advisor.clone(),
        model_spec: None,
        // **会话模型隔离**：TUI 主面同样靠 `run_once_in_session` 的会话行自读兜底
        // （`/model` 写进行 ⇒ 下一轮即用；每轮重读 = 切换即时生效）。
        session_model: None,
        // ADR-033 M2：TUI 主面恒 false（同 CLI 主面口径）。
        skip_recover: false,
        subagent: false, // ADR-101：CLI 主面恒顶层（守卫启用）
        // **ADR-033 M3**：intercom 共享 steer 队列（远端 /tell ⇒ 主 Run 轮边界排水；
        // None = intercom 未启用 ⇒ 既有行为）。
        steer_inbox: steer,
        origin_label: None, // 主面标签由入口语义决定（spawn/send/chain 各自自带）
        // **ADR-043 #186**：TUI 每轮重放会话模式——`mode_cell`（`/plan` 切换面）
        // 是单一真源，与 role/thinking 每轮重放同款纪律。
        session_mode: mode_r.lock().expect("模式 cell").clone(),
        // #196 M3（Q3A）：`--dangerously-bypass` 每轮重放（与 models/session_mode 同款
        // 纪律——TUI 每轮重读 config ⇒ 旗面覆盖须随每轮下达，否则第二轮起静默失效）。
        dangerously_bypass,
        // **#esc-stop-all（2026-11）**：后台任务 kill 通道（TUI 主线程跨线程共享；
        // 由 cmd_tui 构造经 run_tui_round 传入——None = 未接线）。
        bg_kill: bg_kill.clone(),
        // **会话级 Lane C 记忆**：同一 `Arc` 每轮传下（会话存活期内不换）。
        lane_c_allowed: Some(std::sync::Arc::clone(lane_c_allowed)),
    };
    let cur = cell_r.lock().expect("会话 cell").clone();
    // /role 运行时切换 = 每轮按 cell 里的名字重载（fail-loud：文件没了就报前置失败）。
    let role_name = role_r.lock().expect("角色 cell").clone();
    let role_prompt = match &role_name {
        Some(name) => Some(load_role(paths_r.root(), name).map_err(|e| e.message(reload_lang))?),
        None => None,
    };
    // #118：角色工具策略 sidecar（每轮重载；未知组/语法错 ⇒ 前置失败）。
    let role_policy = match &role_name {
        Some(name) => soxbot_core::prompt::load_role_policy(paths_r.root(), name)
            .map_err(|e| e.message(reload_lang))?,
        None => None,
    };
    // #124 CLI-6：每轮与 CLI 选择合流（否则角色策略重载会把 CLI 选择**冲掉**）。
    let role_policy =
        soxbot_core::tools::registry::merge_cli_selection(role_policy.as_ref(), tool_sel);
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
            role_name.as_deref(), // #173 M4：can_delegate 门控（续跑面同源）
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
            role_name.as_deref(), // #173 M4（AC-5）：can_delegate 门控与派生链用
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
    prompt: soxbot_cli::args::PromptFlags,
    tools: soxbot_cli::args::ToolFlags,
    ui: soxbot_cli::args::UiFlags,
    warnings: Vec<soxbot_cli::args::ParseWarning>,
) {
    // #124 CLI-5：同 `-p` 面；TUI 下还要把它交给 `TuiInfo`，让 `/view-prompt` **展示即实发**。
    let prompt_ov = resolve_prompt_overrides_or_exit(&prompt);
    let paths = match RuntimePaths::resolve() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("soxbot: {e}");
            std::process::exit(1);
        }
    };
    let action = tui_bootstrap(lifecycle::probe_socket(&paths.socket()));
    // 首次运行：缺 config.json / models.json（或默认配置不可用）⇒ 交互终端下进
    // onboard 向导。置于终端初始化之前（不进备用屏，提示与行为都在主屏可见可读）。
    // 拿到 `false`（用户取消 / 向导失败 / 非交互）⇒ **直接 fail-loud 退出**，不进
    // 备用屏——避免先拉起 daemon、进全屏、再退出的闪烁。
    let explicit_override =
        models.provider.is_some() || models.model.is_some() || models.api_key.is_some();
    // 只有**交互中取消**才早退；非交互（Skipped）继续往下，让「无 tty」「未知角色
    // exit 2」等既有 fail-loud 契约照旧生效（`cli_entry` 多测试钉着它们）。
    if ensure_initialized(&paths, explicit_override) == InitOutcome::Cancelled {
        let boot_lang =
            soxbot_core::i18n::resolve_lang(soxbot_cli::args::peek_lang(paths.root()).as_deref())
                .lang;
        eprintln!("{}", Key::AutoInitAbortedTui.get(boot_lang));
        std::process::exit(1);
    }
    // #169 T3：config 尚未加载（它在终端之后）⇒ 与 `--init`/`--help` 同口径：轻量窥视
    // `config.lang`，读不到则回落 locale 判定链。这几行都是「启动前的诚实提示」，
    // 必须在同一时刻可打印。
    let lang =
        soxbot_core::i18n::resolve_lang(soxbot_cli::args::peek_lang(paths.root()).as_deref()).lang;
    match action {
        BootstrapAction::StartThenEnter => {
            match lifecycle::start(
                &paths.lock_file(),
                &paths.socket(),
                lifecycle::probe_socket,
                std::thread::sleep,
            ) {
                Ok(StartOutcome::BecameDaemon { .. }) => {
                    eprintln!("{}", Key::TuiRuntimeStartedLocal.get(lang));
                    // **启动清扫（SIGTERM 孤儿 socket 的兜底）**：TUI 被 kill / 关终端标签页
                    // 时 `Drop` 不运行 ⇒ `runtime/tui-<pid>.sock` 残留。daemon 启动路径
                    // （`serve_forever_at`）本来就有这一步清扫，但 TUI 永远不进那条路径
                    //（`TuiRuntimeStartedLocal` 就是在说 service loop 还没接）⇒ 只用 TUI 的
                    // 机器上一次都没执行过。放在这里正合适：本进程此时持锁（唯一正当清扫者），
                    // 且自己的 socket 还没 bind（`IntercomRuntime::start` 在下方）⇒ 不会误删自己。
                    // **探活即真相**：刚 bind 未 accept 的 socket 在 macOS 上 connect 仍成功
                    //（实测），所以并行 TUI 的活 socket 不会被误判成 stale。
                    let swept = soxbot_runtime::intercom::cleanup_stale_peer_sockets(
                        &paths.root().join("runtime"),
                    );
                    if swept > 0 {
                        eprintln!(
                            "{}",
                            Key::RuntimeStalePeerSwept.render(lang, &[&swept.to_string()])
                        );
                    }
                }
                Ok(StartOutcome::Attach { .. }) => {
                    eprintln!("{}", Key::TuiRuntimeAttached.get(lang));
                }
                Ok(StartOutcome::NotReady { error }) | Err(error) => {
                    // `error` 是 `RuntimeError`（他 crate 中文）⇒ 保留原文，见台账 §24.2。
                    eprintln!("soxbot: {error}");
                    std::process::exit(1);
                }
            }
        }
        BootstrapAction::Enter => {
            eprintln!("{}", Key::TuiRuntimeAttached.get(lang));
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
    // **缺省 = fullscreen（备用屏）**：与 pi / codex 缺省一致（ADR-024 **D-60**，业主 2026-10-21
    // 裁定）；当年的两条否决理由均已消解——①屏内搜索 `ctrl+shift+f` 已落地（D-31/D-56）；
    // ②滚轮每事件 0.5–2.5 ms（P1，原 164 ms）；另选中即复制（OSC 52）已对齐。
    // `regular`（inline 主屏 + 终端原生 scrollback）降为**显式 opt-in**：`--tui-mode regular` /
    // `config.tuiMode`；两种模式均走块驱动文档管线，fullscreen 退出走 `leave_dump` 把 transcript
    // 打回主屏。**回退**：`args.rs::TUI_MODE_DEFAULT` 改回一行。
    let mode_from_config = soxbot_cli::args::peek_tui_mode(paths.root());
    let tui_mode = match ui.tui_mode_effective(mode_from_config.as_deref()) {
        "fullscreen" => TuiMode::Fullscreen,
        _ => TuiMode::Regular,
    };
    // 无 tty fail-closed（#166 发布门阻塞项）：crossterm 的 enable_raw_mode 在 stdin
    // 非 tty 时会回落打开 /dev/tty（只要进程有控制终端就成功），于是 TUI 照常进主循环、
    // 输入线程从 /dev/tty 读事件——在测试/CI 等无交互环境永久挂起（cli_entry 三测
    // 挂起 + 僵尸进程的根因）。进终端初始化前先验证 stdin/stdout 均为 tty，否则诚实
    // 退出；置于 role 校验之后（未知角色须先 exit 2，不被本检查抢先）。
    if !std::io::IsTerminal::is_terminal(&std::io::stdin())
        || !std::io::IsTerminal::is_terminal(&std::io::stdout())
    {
        eprintln!("soxbot: {}", Key::TuiTermInitNoTty.get(lang));
        std::process::exit(1);
    }
    // #177 T2：键位覆盖表（$SOXBOT_HOME/keybindings.json 存在才装配；解析 fail-closed）。
    let keymap: Option<std::sync::Arc<soxbot_shell_tui::keymap::Keymap>> = {
        let kb_path = paths.root().join("keybindings.json");
        if kb_path.exists() {
            match soxbot_cli::keybindings::load_keybindings(&kb_path, lang) {
                Ok(km) if km.is_empty() => None,
                Ok(km) => Some(std::sync::Arc::new(km)),
                Err(errors) => {
                    for e in errors {
                        eprintln!("soxbot: keybindings.json: {e}");
                    }
                    std::process::exit(1);
                }
            }
        } else {
            None
        }
    };
    let mut term = match Terminal::enter_mode_with(tui_mode, keymap) {
        Ok(t) => t,
        Err(e) => {
            eprintln!(
                "soxbot: {}",
                Key::TuiTermInitFailed.render(lang, &[&e.to_string()])
            );
            std::process::exit(1);
        }
    };
    // #169 T3：解析期告警**在 config 校验之前**打印（配置缺失时不得被静默吞掉）。
    // 语言用轻量窥视取；stderr 在备用屏前后均可见（既有约定）。
    emit_warnings(&warnings, paths.root());
    // config 校验（与 -p 同源）：失败 ⇒ 还原终端后早退（fail-closed）。
    // #169 T4-D：`e` 是 `RuntimeError`（已整链入表）⇒ 按生效语言取词。
    let boot_lang =
        soxbot_core::i18n::resolve_lang(soxbot_cli::args::peek_lang(paths.root()).as_deref()).lang;
    let mut config = match soxbot_runtime::config::Config::load(&paths.root().join("config.json")) {
        Ok(c) => c,
        Err(e) => {
            let _ = term.leave();
            eprintln!(
                "{}",
                soxbot_core::i18n::Key::CliConfigLoadFailedTui
                    .render(boot_lang, &[&e.message(boot_lang)])
            );
            std::process::exit(1);
        }
    };
    let lang = soxbot_core::i18n::resolve_lang(config.lang.as_deref()).lang;
    // #124 CLI-3：模型面覆盖（仅内存；TUI 每轮重读盘上配置的重放见 run_tui_round）。
    let target = match models.target() {
        Ok(t) => t,
        Err(e) => {
            let _ = term.leave();
            eprintln!("soxbot: {}", e.message(lang));
            std::process::exit(2);
        }
    };
    if let Some(p) = &target.provider {
        config.default_provider = p.clone();
    }
    if !target.model.is_empty() {
        config.default_model = target.model.clone();
    }
    // **backlog-model-auto-toggle S5（D10/D12）**：`--model auto` 只在启动这里应用一次
    //（`run_tui_round` 不重放——TUI 里之后选具体模型写盘关路由，旗标不得抢回）。
    apply_model_auto_or_exit(&target, &paths, &mut config, lang);
    // #136 TUI-2：档位用**与每轮同一个解析函数**（`apply_thinking_or_exit`）——否则
    // 角色段 `[model].thinking` 的角色会与 CLI 旗/配置不一致，而 footer 显示的是解析值
    // ⇒ 首帧就可能「显示的档位 ≠ 实发档位」。非法值照旧 fail-loud（exit 2）。
    apply_thinking_or_exit(
        target.thinking.as_deref(),
        role.as_deref(),
        paths.root(),
        &mut config,
    );
    // ── #124 CLI-4：会话面旗消费（TUI 面）──────────────────────────────────
    // 冲突/值形解析期已校验；此处只做消费。
    let plan = match session.plan() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("soxbot: {}", e.message(lang));
            std::process::exit(2);
        }
    };
    // 目录优先级：自带 > `--session-dir` > 缺省（与 `-p` 面同口径）。
    let sessions_dir = session_ref_dir(&plan.choice)
        .or_else(|| plan.dir.clone().map(std::path::PathBuf::from))
        .unwrap_or_else(|| paths.root().join("sessions"));
    // #149 P1：本工作区作用域键（与 TUI 内 `/resume`、runner 建会话同源）。
    let workspace_cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let scope = soxbot_core::session::scope_key(&workspace_cwd);
    // 裸 `-r`（Picker）：TUI 面弹终端选择器；其余走同一解析函数。
    let seeded: Option<String> = if matches!(plan.choice, soxbot_cli::args::SessionChoice::Picker) {
        match pick_session_interactive(&sessions_dir, &scope) {
            Ok(id) => Some(id),
            Err(e) => {
                eprintln!("soxbot: {e}");
                std::process::exit(1);
            }
        }
    } else {
        match resolve_session_target(&plan, &sessions_dir, &scope) {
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
    // **ADR-043 #186**：resume 面从 journal `last_mode` 恢复模式（与 seeded 同源判定）。
    // **#209 S1 顺带修复**：journal 路径改用 store 真实布局 `<dir>/<id>.jsonl`
    // （此前 `<dir>/<sid>/journal.jsonl` ⇒ open 永远失败，模式恢复永远缺省 Normal）。
    let seeded_mode = match &seeded {
        Some(id) => {
            let p = sessions_dir.join(format!("{id}.jsonl"));
            soxbot_core::session::SessionJournal::open(&p)
                .ok()
                .and_then(|j| j.last_mode())
                .unwrap_or(soxbot_core::session::model::SessionMode::Normal)
        }
        None => soxbot_core::session::model::SessionMode::Normal,
    };
    let (mut config, paths, workspace) = (
        std::sync::Arc::new(config),
        std::sync::Arc::new(paths),
        std::sync::Arc::<std::path::Path>::from(workspace_cwd),
    );
    // cwd / home 与渠道/模型静态信息（#136 TUI-2：`~` 缩写**不在拼串处做**——
    // 交给 `render::format_cwd_for_footer`（pi 的 `formatCwdForFooter` 口径：
    // 判前缀而非子串替换）；这里只把原始路径与 home 传下去）。
    let home = std::env::var("HOME").ok().filter(|h| !h.is_empty());
    // #107-T5：技能根旗治理构造（--no-skills 全空；--skill 附加根）；计数/同源同一根。
    let skill_roots = soxbot_cli::tui_session::build_skill_roots(&paths, &workspace, &skills);
    let skill_count = soxbot_core::prompt::discover_skills(&skill_roots)
        .skills
        .len();
    // #136 TUI-2：footer 档位段只在**模型支持推理**时显示（pi `state.model?.reasoning`）——
    // 只读 models.json 的能力位（不解析凭据：缺 key 不该让档位段消失）；读不到 ⇒ 不显示。
    let thinking_label = soxbot_cli::tui_session::model_supports_reasoning(
        &paths.root().join("models.json"),
        &config.default_provider,
        &config.default_model,
    )
    .then(|| config.default_thinking_level.clone());
    // ADR-027（业主裁定「对齐 pi」）：审批策略**从 config 来**（`approval.mode`，缺省 `auto`）。
    // 只有显式 `ask` 才装 `on_ask` 桥——否则 `auto`/`deny-bash` 由策略本身决定闸门
    //（pi 不对每次工具调用征求批准；本仓缺省同款）。
    let approval_policy = config.approval.mode.to_policy();
    let info = soxbot_cli::tui_session::TuiInfo {
        cwd: workspace.display().to_string(),
        home: home.clone(),
        thinking: thinking_label,
        session_name: session_args.session_title.clone(),
        provider_model: format!("{}/{}", config.default_provider, config.default_model),
        skill_count,
        // #124 CLI-5：`/view-prompt` 的「展示即实发」靠它（与 runner 同一份覆盖）。
        prompt_ov: prompt_ov.clone(),
        // #151 F-1：`--advisor` 旗标（与 runner 同一份；顾问段展示即实发）。
        advisor_flag: models.advisor.clone(),
        approval_policy,
        // #218 → backlog-model-auto-toggle S4：状态栏 intent 段改为每帧从 `config.decision`
        // 派生（`/model auto` 热切换后下一帧即生效），本字段退役、恒填 None。
        intent_model: None,
    };
    // 审批桥（生产）：hook 发问 → UI 状态栏显示 → y/a/n 应答。
    let (ask_tx, ask_rx) = std::sync::mpsc::channel::<soxbot_cli::tui_session::ApprovalAsk>();
    let (ans_tx, ans_rx) = std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
    // ⚠ 应答通道**必须常驻**：旧实现把 `Some(ans_rx)` 用 `take()` 一次性取走 ⇒ 第 2 次提问
    // 永远拿不到应答、静默按 Deny 处理（模型于是报「用户拒绝」，而用户根本没被问）。
    // `Receiver: !Sync` ⇒ 用 `Mutex` 包住以满足 hook 的 `Send + Sync`；`recv()` 持锁即可
    //（应答从另一头的 `ans_tx` 进，不经本锁）。
    let ans_rx_bridge = std::sync::Arc::new(std::sync::Mutex::new(ans_rx));
    // `a`（本会话总是允许）**跨轮保持**：置位后 hook 直接短路，不再打扰 UI（见 `ApprovalBridge`）。
    // **#221 收口（业主裁决 8B/11B）**：走 `decide_lane_c_aware`——Lane C（难逆操作）
    // 确认**不受**会话级短路影响，始终逐条弹 UI、由 core 按完整命令文本记忆；
    // 普通 bash / fs 写 / 网络外发维持原「置位后不再问」语义。
    let bridge = std::sync::Arc::new(soxbot_cli::tui_session::ApprovalBridge::new());
    let bridge_h = std::sync::Arc::clone(&bridge);
    let hook: soxbot_core::tools::approval::PromptHook =
        std::sync::Arc::new(move |cmd: &soxbot_core::tools::approval::ApprovalRequest| {
            bridge_h.decide_lane_c_aware(cmd, || {
                let _ = ask_tx.send(soxbot_cli::tui_session::ApprovalAsk::from_request(cmd));
                ans_rx_bridge
                    .lock()
                    .map(|rx| {
                        rx.recv()
                            .unwrap_or(soxbot_core::tools::approval::PromptAnswer::Deny)
                    })
                    .unwrap_or(soxbot_core::tools::approval::PromptAnswer::Deny)
            })
        });
    // 会话级「总是允许」的只读句柄（TUI 退出前可回显；当前无消费者 ⇒ 显式忽略）。
    let _approval_bridge = bridge;
    // **#221 收口（遗留②，业主选 C）**：交互三档（`ask` / `auto-mode` / `strict`）都接桥。
    // 旧门控只给 `ask` 接桥 ⇒ `auto-mode` / `strict` 在 TUI 里命中 Lane C 时弹不了确认、
    // 落到哑 `Deny` 硬拒（与 7A「三档全弹确认」矛盾）。现在三档都接桥，`auto`（bypass）
    // 与 `deny*` 维持无桥（前者 9A 直接放行、后者非交互面硬拒——见 `ApprovalStack::new`）。
    //
    // **行为变化如实登记**（ADR-060）：接桥后 `auto-mode` / `strict` 档的 fs 写也会弹确认
    // ——这**正是这两档的设计语义**（`AutoFsGate` / `StrictGate` 本就要求 fs 写同意），
    // 旧接桥门控让它们在 TUI 里静默放行，属接线缺口而非设计。
    let on_ask = match approval_policy {
        soxbot_runtime::ApprovalPolicy::Ask
        | soxbot_runtime::ApprovalPolicy::AutoFs
        | soxbot_runtime::ApprovalPolicy::Strict => Some(hook),
        // `auto`（bypass）/ `deny` / `deny-readonly`：无桥——闸门由策略决定
        //（bypass 含 Lane C 在内直接放行，deny 面硬拒）。
        soxbot_runtime::ApprovalPolicy::Auto
        | soxbot_runtime::ApprovalPolicy::Deny
        | soxbot_runtime::ApprovalPolicy::DenyReadonly => None,
    };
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
    // **ADR-043 #186**：会话模式 cell（`/plan` `/plan off` 切换；每轮重放给 runner）。
    // resume 面：journal `last_mode` 恢复（无 Mode 行 = Normal，Task A 回放语义）。
    let mode_cell: std::sync::Arc<std::sync::Mutex<soxbot_core::session::model::SessionMode>> =
        std::sync::Arc::new(std::sync::Mutex::new(seeded_mode));
    let mode_r = std::sync::Arc::clone(&mode_cell);
    let skill_roots_r = skill_roots.clone();
    // #108-T3：MCP 池（旗面构造一次；整个 TUI 会话存活——Drop reap）。
    //
    // **TUI 面对 MCP 起不来改为降级**（业主实测回流 2026-12，`startup-mcp-degrade`）：
    // 旧实现这里 `std::process::exit(1)` ⇒ 只要**任一** MCP server 握手失败
    // （典型：`uvx mcp-for-blender` 首次要现拉包、10s 内没握完手）用户就**进不去 TUI**，
    // 只看到一行 `soxbot: MCP 连接失败：…` 然后程序退出；第二次启动 uvx 有缓存就进了
    // ——这正是「更新版本后第一次进不去、第二次可以」那个现象。
    //
    // 判据取「降级 + 诚实回显」：TUI 是交互入口，一个可选工具组起不来不该让人进不去；
    // 但也不能静默——把原因打一行到 stderr（可见）并继续进 TUI（该组工具本次不可用）。
    // **`-p` 面保持 fail-closed 不变**（那里没有界面，失败必须是明确退出码）。
    let mcp_pool = match build_mcp_pool(&mcp, lang, paths.root()) {
        Ok(p) => p,
        Err(e) => {
            eprintln!(
                "{}",
                soxbot_core::i18n::Key::McpStartupDegraded
                    .render(lang, &[&e])
            );
            None
        }
    };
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
    // #124 CLI-5：覆盖随 runner 进闭包（clone 一份；TuiInfo 用的是另一份）。
    let prompt_ov_r = prompt_ov.clone();
    // #124 CLI-6：工具面选择同样是**每轮**合流进角色策略 ⇒ 随 runner 进闭包。
    let tool_sel_r = tool_selection(&tools);
    // #124 CLI-7：`--offline` ⇒ 本进程强制关 net 组（TUI 每轮重读配置 ⇒ 需随 runner 重放）。
    // `config` 是 `Arc<Config>`（run_tui 的入参）⇒ 改字段须克隆-替换（不搞内部可变性）。
    if ui.offline {
        config = std::sync::Arc::new(soxbot_cli::verbose::offline_config(&config, true));
    }
    let offline_r = ui.offline;
    let bypass_r = ui.dangerously_bypass;
    // **ADR-033 M3（业主需求 2026-11-06）**：intercom 宿主——serve 后台线程 + 每 TUI 会话一 socket
    //（Q2）。失败 fail-loud 提示但不阻塞 TUI（发现面缺失 = 单机降级，如实回显）。
    // 置于 runner 构造**之前**：共享 steer 队列须经 runner 闭包穿进 `run_tui_round`
    // 的 overrides（远端 /tell 的 RunSteer ⇒ 主 Run 轮边界排水）。
    // i18n（Epic #169 AC-5）：提示文案出表（wire 恒 zh，对齐 `RpcDetail*` 判例）。
    let mut intercom = match soxbot_cli::intercom::IntercomRuntime::start(
        paths.root().to_path_buf(),
        soxbot_cli::intercom::peer_socket_path(paths.root()),
        Some(soxbot_cli::intercom::intercom_executor(
            &config, &paths, &workspace,
        )),
    ) {
        Ok(ic) => Some(ic),
        Err(e) => {
            eprintln!(
                "{}",
                soxbot_core::i18n::Key::CliIntercomDisabled
                    .render(soxbot_core::i18n::Lang::Zh, &[&e])
            );
            None
        }
    };
    let intercom_steer_r = intercom.as_ref().map(|ic| std::sync::Arc::clone(&ic.steer));
    // **#esc-stop-all（2026-11）**：后台任务 kill 通道——本会话级共享注册表句柄。
    // TUI 主线程（Esc 连按全停）与 Run 线程（agent loop 轮边界 drain）共享同一实例；
    // runtime 侧 `run_once_with_prompt` 检测到 `overrides.bg_kill` 非空 ⇒ 直接复用
    // 该实例（不再私有新建）——kill 旗标跨线程可见，无镜像。
    let bg_kill_r: Option<std::sync::Arc<soxbot_core::agent::bg_registry::BgTaskRegistry>> =
        Some(std::sync::Arc::new(
            // **S3（#bg-governance）**：资源上限从 `config.bgTasks` 折算注入
            // （缺省全 None ⇒ 守卫旁路，与 S3 之前逐字节一致）。
            soxbot_core::agent::bg_registry::BgTaskRegistry::with_limits(
                paths.root().join("bg-tasks"),
                workspace.to_path_buf(),
                4,
                soxbot_core::tools::bash_tool::DEFAULT_TIMEOUT,
                config.bg_tasks.limits(),
            ),
        ));
    // **会话级 Lane C 记忆（`lane-c-session-memory`）**：本 TUI 会话存活期内持有同一份
    // 「业主按 `a` 记住的难逆命令文本」表；每轮 `run_tui_round` 把它传进 `RunOverrides`
    // ⇒ core 的 `BlastRadiusGate` 命中同一命令时不再追问（跨轮生效）。
    // 旧实现该表建在每轮新建的 `ApprovalStack` 内 ⇒ `a` 只在本轮内有效（按钮自称
    // 「本会话总是允许」却不跨轮 = 缺陷）。
    let lane_c_allowed = std::sync::Arc::new(std::sync::Mutex::new(
        std::collections::HashSet::<String>::new(),
    ));
    let runner: std::sync::Arc<soxbot_cli::tui_session::RunFn> = {
        let cell_r = std::sync::Arc::clone(&cell_r);
        let intercom_steer = intercom_steer_r.clone();
        let bg_kill = bg_kill_r.clone();
        let lane_c_allowed = std::sync::Arc::clone(&lane_c_allowed);
        // **S4**：看门狗阈值每轮从配置读（`Arc<Config>` 便宜 clone）。
        let config_r = std::sync::Arc::clone(&config);
        std::sync::Arc::new(
            move |goal,
                  attachments,
                  policy,
                  cancel,
                  on_event_raw: &mut dyn FnMut(&soxbot_core::agent::RunEvent),
                  on_ask| {
                let steer = intercom_steer.clone();
                let bg_kill = bg_kill.clone();
                // **运行级自动续跑（业主 2026-11，Q6A）**：整轮以错误结束时最多再跑 3 次
                // （退避 2/4/8s），耗尽则停下等业主。账本每轮新建（一次用户消息 = 一局）。
                // **未接 fallback 链**：当前没有 profile 切换的生产通道 ⇒ 链为空 ⇒
                // 三次续跑后直接 Pause（honest：不假装切了模型）。
                //
                // **S4（longrun-stability）**：改走 runtime 的**三面共用**入口
                // `run_with_guardian`——它比原来的 cli 版本多两样：
                //   ① 看门狗（无进展 `run.idleTimeoutSecs` / 墙钟 `run.maxWallSecs`）
                //      ⇒ 卡住的轮次会被判死并取消（旧实现只告警、没有动作面）；
                //   ② 判死认领后把终局映射成 `Error` 交给账本 ⇒ 真能续跑
                //      （业主 Esc 仍是 `Aborted` ⇒ 不续跑，不变式保留）。
                // `idle` / `wall` 每轮从配置读（热生效：TUI 每轮重读 config.json）。
                let mut guardian = soxbot_core::agent::GuardianLedger::new(Vec::new());
                // **S5（longrun-stability）**：等审批不算「无进展」。
                //
                // 落法：hook 在发问前后登记同一个 `AwaitWindow`（`wrap_hook_awaits`），
                // 看门狗读它。**两者必须是同一个 `Arc`**，否则修复不生效——这是本批唯一
                // 容易接错的缝（`s5_await_window_is_shared_with_hook` 钉死这一点）。
                //
                // 为何必须显式：审批阻塞在 `registry.execute` 内部，期间执行核不发任何
                // `RunEvent` ⇒ S4 的看门狗会把「业主在思考」判成「卡住」，然后取消、
                // 续跑、再问同一个问题（三轮后「如实暂停」）——错误方向不诚实。
                let await_window = std::sync::Arc::new(soxbot_runtime::guardian_run::AwaitWindow::new());
                let on_ask = on_ask
                    .clone()
                    .map(|h| soxbot_runtime::guardian_run::wrap_hook_awaits(h, &await_window));
                let aw = std::sync::Arc::clone(&await_window);
                soxbot_runtime::guardian_run::run_with_guardian_awaiting(
                    config_r.run.resolved_idle_timeout_secs(),
                    config_r.run.resolved_max_wall_secs(),
                    cancel,
                    &mut guardian,
                    |on_event, attempt_cancel| {
                        run_tui_round(
                            goal,
                            attachments,
                            policy,
                            attempt_cancel,
                            on_event,
                            on_ask.clone(),
                            &cell_r,
                            &role_r,
                            &mode_r,
                            &paths_r,
                            &workspace_r,
                            &skill_roots_r,
                            mcp_pool_r.as_ref(),
                            &models_r,
                            &session_args_r,
                            &prompt_ov_r,
                            &tool_sel_r,
                            offline_r,
                            bypass_r,
                            steer.clone(),
                            bg_kill.clone(),
                            &lane_c_allowed,
                        )
                    },
                    on_event_raw,
                    &aw,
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
    // #124 CLI-7：`--theme` 覆盖 `config.theme`；`--no-themes` ⇒ **不问** `config.theme`
    //（显式 `--theme` 仍生效——与 pi 的 `--no-themes` 口径一致：禁的是「自动/配置来的」主题）。
    // #124 CLI-7 ②(a)：`--theme` / `--use-theme` 同一槽（不一致 ⇒ fail-loud；口径在 lib 侧单点）。
    let theme_name = match ui.effective_theme(config.theme.as_deref()) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("soxbot: {}", e.message(lang));
            std::process::exit(2);
        }
    };
    if theme_name == "system" {
        // 输入门（启动 OSC 查询竞争根治）：发查询前暂停输入线程——crossterm 的 kqueue 监听 fd 0、
        // drain_osc 用 ioctl_fionbio 直读同一个 fd 0，两者并发抢 stdin 会让
        // crossterm 抢到应答头字节吐回 Alt+']' 武装吞咽状态机，随后 drain_osc
        // 又把终止符抢走丢弃 ⇒ 吞咽状态机永远等不到终止符 ⇒ 之后所有按键被吞。
        // pause 后睡 60ms (> poll 上限 50ms) 确保线程已停在循环顶，stdin 归主线程。
        term.pause_input_for_osc();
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
    // 输入门：迟到应答也排干完了——放行输入线程，stdin 交还 crossterm。
    if theme_name == "system" {
        term.resume_input();
    }
    soxbot_cli::tui_theme::init(
        Some(&theme_name),
        &paths.root().join("themes"),
        ui.no_themes,
        lang,
    );
    if ui.verbose {
        verbose_dump(
            "tui",
            &config,
            &paths,
            Some(&theme_name),
            ui.offline,
            &[
                (Key::VerboseKeySkillCount.get(lang), skill_count.to_string()),
                (
                    Key::VerboseKeyRenderMode.get(lang),
                    ui.tui_mode_effective(config.tui_mode.as_deref())
                        .to_string(),
                ),
            ],
            lang,
        );
    }
    // 退出信号（SIGTERM / SIGHUP）：安装旗标监听线程——进程被 kill 或被关终端时，
    // TUI 主循环照常走正常收尾（删 socket + 注销注册条目）。**幂等**，重复调用无副作用。
    let _ = soxbot_cli::tui_signal::install();
    let exit = soxbot_cli::tui_session::run_tui(
        &mut term as &mut dyn soxbot_cli::tui_session::TermBackend,
        config,
        paths,
        std::sync::Arc::clone(&session_cell),
        std::sync::Arc::clone(&role_cell),
        std::sync::Arc::clone(&mode_cell),
        workspace,
        info,
        runner,
        on_ask,
        &ask_rx,
        &ans_tx,
        mcp_pool.as_ref(),
        skill_roots,
        Some(&sessions_dir),
        intercom.as_mut(),
        // **#esc-stop-all（2026-11）**：后台任务 kill 通道（TUI 主线程 Esc 全停用）。
        bg_kill_r.clone(),
    );
    if let Some(ic) = intercom.as_mut() {
        let _ = ic.stop();
    }
    if let soxbot_cli::tui_session::TuiExit::Error(e) = exit {
        eprintln!("soxbot: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #124 CLI-2：帮助面全 topic（总览 + 6 个子命令 + 未知 topic 退总览）。
    #[test]
    fn cli2_help_topics_all() {
        cmd_help(None);
        for t in [
            "runtime",
            "doctor",
            "config",
            "install",
            "update",
            "init",
            "no-such-topic",
        ] {
            cmd_help(Some(t.to_string()));
        }
    }

    /// `--print-config-schema`：全量 schema 可渲染（纯函数，无 IO）。
    #[test]
    fn print_config_schema_runs() {
        cmd_print_config_schema();
    }

    /// 按花括号配平从 `src` 里抽出 `fn <name>(` 的函数体（含起止花括号）。
    ///
    /// 结构断言用（行为测试抓不到「每轮重放」这类只有时序差异的缺陷——D12）。
    fn fn_body(src: &str, name: &str) -> String {
        let needle = format!("fn {name}(");
        let start = src
            .find(&needle)
            .unwrap_or_else(|| panic!("找不到 {needle}"));
        let open = src[start..]
            .find('{')
            .map(|i| start + i)
            .unwrap_or_else(|| panic!("{name} 无函数体"));
        let mut depth = 0usize;
        let mut end = open;
        for (i, ch) in src[open..].char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = open + i;
                        break;
                    }
                }
                _ => {}
            }
        }
        src[open..=end].to_string()
    }

    /// **TC-MAT-5-5**：`--model auto` 只在启动应用一次（D12）——
    /// 源码结构断言：`cmd_tui` 调 `apply_model_auto_or_exit`；`run_tui_round` **不**调。
    ///
    /// 为什么必须是结构断言：「每轮重放」与「只启动一次」在单轮行为上完全相同，
    /// 只有跨轮（旗标重放 vs 盘上真源）才能区分——行为测试要驱动整段 TUI 主循环。
    /// 结构断言把「`run_tui_round` 里不得出现这个调用」钉死，改回去即红。
    /// **ADR-063 注**：旧注释的前提「TUI 里选具体模型写 `decision.enabled=false`」
    /// 已随会话隔离退役（选具体模型只写会话 DB 行）；本断言守护的是「旗标不抢盘上
    /// 真源」这一仍然成立的口径——`/model auto`（唯一全局路由开关入口）落盘后
    /// 同样不得被每轮重放覆盖。
    #[test]
    fn mat_5_5_model_auto_applied_once_at_boot_not_every_round() {
        let src = include_str!("main.rs");
        let boot = fn_body(src, "cmd_tui");
        assert!(
            boot.contains("apply_model_auto_or_exit("),
            "cmd_tui（启动面）必须应用 --model auto"
        );
        let round = fn_body(src, "run_tui_round");
        assert!(
            !round.contains("apply_model_auto_or_exit("),
            "run_tui_round 不得重放 --model auto（D12：否则 TUI 里选具体模型关路由会被旗标抢回）"
        );
    }
}

/// `project [status|policy]`（#229 T10）：Project Harness **只读**诊断面。
///
/// 只打印 T3–T9 判定层的现状（判据与默认阈值），**不落盘、不改状态、不创建任何东西**。
/// 输出用稳定的机器可读英文键（诊断面，不做 i18n——与 `doctor` 的检查行同口径）。
fn cmd_project(action: &soxbot_cli::ProjectAction) {
    use soxbot_core::project as p;
    match action {
        soxbot_cli::ProjectAction::Status => {
            println!("project harness diagnostics (read-only)");
            println!();
            // 六终态从枚举派生（不手写副本：改 `TurnOutcome` 时这里跟着变）。
            let outcomes: Vec<&str> = [
                p::TurnOutcome::Continue,
                p::TurnOutcome::WaitForWake {
                    kind: p::WakeKind::TimeLimit,
                    deadline_ms: 0,
                },
                p::TurnOutcome::WaitForUser {
                    question: String::new(),
                    deadline_ms: 0,
                },
                p::TurnOutcome::Completed {
                    result: String::new(),
                    artifacts: Vec::new(),
                    requires_followup: false,
                },
                p::TurnOutcome::Failed {
                    reason: String::new(),
                    recoverable: false,
                },
                p::TurnOutcome::Cancelled,
            ]
            .iter()
            .map(|o| o.wire_name())
            .collect();
            println!("[turn] six terminal outcomes: {}", outcomes.join(" | "));
            println!("[wake] kinds: time_limit | quiet | catch_up; min time-limit wake {} ms", p::MIN_TIME_LIMIT_WAKE_MS);
            println!(
                "[notify] kinds: needs_you | finished | failed; thresholds: active <= {} ms, away > {} ms (defaults)",
                p::ACTIVE_CONVERSATION_WINDOW_MS,
                p::AWAY_AFTER_MS
            );
            println!("[context] source kinds (injection order):");
            for kind in p::ContextSourceKind::ALL {
                println!("  {}. {}", kind.rank(), kind.label());
            }
            println!(
                "[memory] limits: doc <= {} bytes, description < {} chars (defaults, injectable)",
                p::MEMORY_DOC_MAX_BYTES,
                p::MEMORY_DESCRIPTION_MAX_CHARS
            );
            println!(
                "[memory] statuses: {}",
                p::MemoryStatus::ALL
                    .iter()
                    .map(|s| s.wire_name())
                    .collect::<Vec<_>>()
                    .join(" | ")
            );
            println!("[binding] roles: primary | child (only primary may mutate thread state)");
            // 策略层序从枚举派生。
            let layers: Vec<&str> = p::PolicyLayer::ALL.iter().map(|l| l.label()).collect();
            println!("[binding] policy layers: {}", layers.join(" < "));
        }
        soxbot_cli::ProjectAction::Policy => {
            // 默认空栈的生效策略（每项来源层可诊断 —— AC-8）。
            let stack = p::PolicyStack::default();
            let eff = p::resolve_policy(&stack);
            print!("{}", eff.view());
            println!();
            println!("approval strictness order (high = stricter):");
            for a in [
                p::ApprovalPolicy::Interactive,
                p::ApprovalPolicy::AutoApprove,
                p::ApprovalPolicy::Auto,
                p::ApprovalPolicy::Strict,
                p::ApprovalPolicy::DenyReadonly,
                p::ApprovalPolicy::DenyBash,
            ] {
                println!("  {} ({})", a.label(), a.strictness());
            }
        }
    }
}
