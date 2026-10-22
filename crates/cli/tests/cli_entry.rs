//! `soxbot` 可执行入口的集成测试（T9：CLI 面）。
//!
//! 覆盖：`--version` 契约（TC-AC1-2）、`--init` 幂等（TC-AC7-1 二进制级）、
//! `-p` 装配侧诚实退出（TC-AC7-3 装配侧）、负例 fail-closed。
//! 默认 TUI 与交互循环为真机行为 → T13（无 tty 环境不可集成测试）。

use std::process::Command;

/// TC-AC1-2：`soxbot --version` 退出码 0 且 stdout 为 `soxbot <占位版本>`。
#[test]
fn tc_ac1_2_binary_prints_placeholder_version() {
    // 版本自同步（env!）——不冻结字面量（0.2.0 抬升教训：占位版本已转正为 workspace 版本）。
    assert!(!env!("CARGO_PKG_VERSION").is_empty());
    let output = Command::new(env!("CARGO_BIN_EXE_soxbot"))
        .arg("--version")
        .output()
        .expect("运行 soxbot --version 失败");
    assert!(
        output.status.success(),
        "soxbot --version 应退出 0，实际 {:?}",
        output.status
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        format!("soxbot {}", env!("CARGO_PKG_VERSION")),
        "stdout 应为 `soxbot <占位版本>`"
    );
}

/// TC-AC7-1（二进制级）：`--init` 第一次生成两文件；第二次幂等跳过。
#[test]
fn tc_ac7_1_binary_init_creates_then_idempotent() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_soxbot"))
            .arg("--init")
            .env("SOXBOT_HOME", tmp.path())
            .output()
            .expect("运行 soxbot --init 失败")
    };
    let first = run();
    assert!(first.status.success(), "首次 init 应退出 0：{first:?}");
    assert!(
        tmp.path().join("config.json").is_file(),
        "config.json 应生成"
    );
    assert!(
        tmp.path().join("models.json").is_file(),
        "models.json 应生成"
    );

    // 预写哨兵：二次 init 不得覆盖
    std::fs::write(tmp.path().join("config.json"), "哨兵").expect("哨兵");
    let second = run();
    assert!(second.status.success(), "二次 init 应退出 0：{second:?}");
    let stdout = String::from_utf8_lossy(&second.stdout);
    assert!(stdout.contains("skipped"), "二次应逐文件 skipped：{stdout}");
    assert_eq!(
        std::fs::read_to_string(tmp.path().join("config.json")).expect("读回"),
        "哨兵",
        "幂等：不得覆盖"
    );
}

/// TC-AC7-3（二进制级）+ TC-AC8-2：「失败也要交付」——`-p` 在无 key 环境
/// 走完 config/models/select 前置链后，产出**失败契约**（exit 1，①②③ 齐全）。
#[test]
fn tc_ac7_3_binary_run_print_failure_contract() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    // 先 --init（config + models 就位；apiKey=$SOXBOT_API_KEY 引用）
    let init = Command::new(env!("CARGO_BIN_EXE_soxbot"))
        .arg("--init")
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("运行 --init 失败");
    assert!(init.status.success(), "init 应成功：{init:?}");
    // -p：env 无 SOXBOT_API_KEY ⇒ select 前置失败 ⇒ 失败契约（不触网）
    let output = Command::new(env!("CARGO_BIN_EXE_soxbot"))
        .args(["-p", "修复登录 bug"])
        .env("SOXBOT_HOME", tmp.path())
        .env_remove("SOXBOT_API_KEY")
        .output()
        .expect("运行 soxbot -p 失败");
    assert_eq!(
        output.status.code(),
        Some(1),
        "前置失败应退出 1：{output:?}"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("── 交付契约 ──"), "{stdout}");
    assert!(stdout.contains("① 结论：Run 失败："), "{stdout}");
    assert!(stdout.contains("② 产物：（无产物）"), "{stdout}");
    assert!(stdout.contains("③ 未完成/风险："), "{stdout}");
    assert!(
        stdout.contains("SOXBOT_API_KEY"),
        "应指引缺失的 env：{stdout}"
    );
    // -a 旗标同路径可用（策略装配不因 flag 改变前置失败语义）
    let with_a = Command::new(env!("CARGO_BIN_EXE_soxbot"))
        .args(["-p", "跑测试", "-a"])
        .env("SOXBOT_HOME", tmp.path())
        .env_remove("SOXBOT_API_KEY")
        .output()
        .expect("运行 soxbot -p -a 失败");
    assert_eq!(with_a.status.code(), Some(1));
}

/// #106-T6/T7：--role fail-closed（TUI 入口）——未知角色 exit 2（不进 TUI）。
#[test]
fn tc_t6_role_fail_closed_tui_exit_2() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let init = Command::new(env!("CARGO_BIN_EXE_soxbot"))
        .arg("--init")
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("init");
    assert!(init.status.success());
    let out = Command::new(env!("CARGO_BIN_EXE_soxbot"))
        .arg("--role")
        .arg("nope")
        .env("SOXBOT_HOME", tmp.path())
        .stdin(std::process::Stdio::null())
        .output()
        .expect("运行 soxbot --role nope");
    assert_eq!(out.status.code(), Some(2), "未知角色须 exit 2：{out:?}");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("nope"), "stderr 须点名未知角色：{err}");
}

/// #106-T6/T7：--role 合法名通过启动校验 ⇒ 走到终端初始化（无 tty ⇒ 诚实失败 exit 1）。
#[test]
fn tc_t6_role_ok_tui_reaches_terminal_init() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let init = Command::new(env!("CARGO_BIN_EXE_soxbot"))
        .arg("--init")
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("init");
    assert!(init.status.success());
    let roles = tmp.path().join("roles");
    std::fs::create_dir_all(&roles).expect("建 roles");
    std::fs::write(roles.join("architect.md"), "你是架构师。").expect("写角色");
    let out = Command::new(env!("CARGO_BIN_EXE_soxbot"))
        .arg("--role")
        .arg("architect")
        .env("SOXBOT_HOME", tmp.path())
        .stdin(std::process::Stdio::null())
        .output()
        .expect("运行 soxbot --role architect");
    assert_eq!(
        out.status.code(),
        Some(1),
        "无 tty 终端初始化诚实失败：{out:?}"
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("终端初始化失败"),
        "须为终端初始化失败（校验已过）：{err}"
    );
}

/// #106-T6/T7：--role fail-closed（-p 入口）——未知角色 exit 2。
#[test]
fn tc_t6_role_fail_closed_print_exit_2() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let init = Command::new(env!("CARGO_BIN_EXE_soxbot"))
        .arg("--init")
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("init");
    assert!(init.status.success());
    let out = Command::new(env!("CARGO_BIN_EXE_soxbot"))
        .arg("-p")
        .arg("目标")
        .arg("--role")
        .arg("nope")
        .env("SOXBOT_HOME", tmp.path())
        .env_remove("SOXBOT_API_KEY")
        .output()
        .expect("运行 soxbot -p --role nope");
    assert_eq!(out.status.code(), Some(2), "未知角色须 exit 2：{out:?}");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("nope"), "stderr 须点名未知角色：{err}");
}

/// #106-T7：裸 TUI 无 tty ⇒ cmd_tui 接线走到终端初始化失败（诚实 exit 1，前置说明用 -p）。
#[test]
fn tc_t6_bare_tui_terminal_init_fails_honest() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let init = Command::new(env!("CARGO_BIN_EXE_soxbot"))
        .arg("--init")
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("init");
    assert!(init.status.success());
    let out = Command::new(env!("CARGO_BIN_EXE_soxbot"))
        .env("SOXBOT_HOME", tmp.path())
        .stdin(std::process::Stdio::null())
        .output()
        .expect("运行裸 soxbot（TUI）");
    assert_eq!(out.status.code(), Some(1), "无 tty 诚实失败：{out:?}");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("终端初始化失败") && err.contains("-p"),
        "失败须指路 -p：{err}"
    );
}

/// #106-T7：runtime 子命令诚实面——status 未运行 exit 0；stop/logs 未实现诚实 exit 3。
#[test]
fn tc_t6_runtime_subcommands_honest() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let init = Command::new(env!("CARGO_BIN_EXE_soxbot"))
        .arg("--init")
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("init");
    assert!(init.status.success());
    let status = Command::new(env!("CARGO_BIN_EXE_soxbot"))
        .args(["runtime", "status"])
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("runtime status");
    assert!(
        status.status.success(),
        "status 未运行应 exit 0：{status:?}"
    );
    let out = String::from_utf8_lossy(&status.stdout);
    assert!(out.contains("未运行"), "status 诚实输出：{out}");
    for sub in ["stop", "logs"] {
        let o = Command::new(env!("CARGO_BIN_EXE_soxbot"))
            .args(["runtime", sub])
            .env("SOXBOT_HOME", tmp.path())
            .output()
            .expect("runtime 子命令");
        assert_eq!(o.status.code(), Some(3), "{sub} 未实现诚实 exit 3：{o:?}");
        let oout = format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        assert!(oout.contains("未执行"), "{sub} 须诚实说明未执行：{oout}");
    }
}

/// #106-T7：--print-config-schema 输出 JSON（exit 0，首字符 `{`）。
#[test]
fn tc_t6_print_config_schema_is_json() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let out = Command::new(env!("CARGO_BIN_EXE_soxbot"))
        .arg("--print-config-schema")
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("schema");
    assert!(out.status.success(), "schema 应 exit 0：{out:?}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.trim_start().starts_with('{'), "须为 JSON：{stdout}");
    let parsed: Result<serde_json::Value, _> = serde_json::from_str(&stdout);
    assert!(parsed.is_ok(), "schema 须可解析");
}

/// 负例 fail-closed：未知 flag → 2；runtime stop（未接线）→ 3 + T10 指引。
///
/// # #169 T3：语言必须**显式钉住**
///
/// 解析错误文案自本片起按生效语言渲染 ⇒ 断言读到的语种取决于**宿主 locale**
/// （以及用户 `config.json` 的 `lang`）——那是**非确定性测试**（宿主换语言即假红）。
/// 故这里显式钉 `LC_ALL` + 用临时 `SOXBOT_HOME` 隔离用户配置，并**顺带**把
/// AC-3（判定链驱动取词）钉在这一层（原断言只覆盖中文一种）。
#[test]
fn binary_negatives_fail_closed() {
    let home = tempfile::tempdir().expect("tmpdir");
    let run = |lang: &str| {
        Command::new(env!("CARGO_BIN_EXE_soxbot"))
            .arg("--wat")
            .env("SOXBOT_HOME", home.path())
            .env("LC_ALL", lang)
            .output()
            .expect("运行 --wat 失败")
    };
    // zh 面：中文（AC-10：与改动前同措辞）。
    let unknown = run("zh_CN.UTF-8");
    assert_eq!(unknown.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&unknown.stderr).contains("未知参数"),
        "{unknown:?}"
    );
    // en 面：英文（**AC-3**：判定链真的接到了取词；宿主 locale 不影响结果）。
    let en = run("en_US.UTF-8");
    assert_eq!(en.status.code(), Some(2));
    let en_err = String::from_utf8_lossy(&en.stderr);
    assert!(
        en_err.contains("unknown argument") && !en_err.contains("未知参数"),
        "en 面须为英文：{en_err}"
    );
    // 列表外语言 ⇒ 回落 en（**AC-4**）。
    let fr = run("fr_FR.UTF-8");
    assert!(
        String::from_utf8_lossy(&fr.stderr).contains("unknown argument"),
        "列表外语言须回落 en：{fr:?}"
    );
    let stop = Command::new(env!("CARGO_BIN_EXE_soxbot"))
        .args(["runtime", "stop"])
        .env("SOXBOT_HOME", home.path())
        .env("LC_ALL", "zh_CN.UTF-8")
        .output()
        .expect("运行 runtime stop 失败");
    assert_eq!(stop.status.code(), Some(3), "未接线子命令应退出 3");
    assert!(
        String::from_utf8_lossy(&stop.stderr).contains("daemon 全功能任务"),
        "{stop:?}"
    );
}

/// `runtime status`：socket 不存在 ⇒ exit 0「未运行」（T2 probe 语义经 CLI）。
#[test]
fn runtime_status_absent_reports_not_running() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let output = Command::new(env!("CARGO_BIN_EXE_soxbot"))
        .args(["runtime", "status"])
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("运行 runtime status 失败");
    assert!(output.status.success(), "status 未运行应退出 0：{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("未运行"),
        "{output:?}"
    );
}

/// `runtime status`：socket 残留不可达（普通文件冒充）⇒ exit 1 NotReady（不接管）。
#[test]
fn runtime_status_not_ready_fails() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    std::fs::write(tmp.path().join("runtime.sock"), b"not-a-socket").expect("冒充 socket");
    let output = Command::new(env!("CARGO_BIN_EXE_soxbot"))
        .args(["runtime", "status"])
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("运行 runtime status 失败");
    assert_eq!(
        output.status.code(),
        Some(1),
        "NotReady 应退出 1：{output:?}"
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("不可达"),
        "{output:?}"
    );
}

/// `runtime start`：干净目录 ⇒ 取得锁（BecameDaemon）⇒ exit 0 + T10 指引。
#[test]
fn runtime_start_becomes_daemon_and_exits_honestly() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let output = Command::new(env!("CARGO_BIN_EXE_soxbot"))
        .args(["runtime", "start"])
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("运行 runtime start 失败");
    assert!(output.status.success(), "start 取锁应退出 0：{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("锁已取得"), "{stdout}");
    assert!(stdout.contains("T10"), "应声明服务循环属 T10：{stdout}");
}

/// 默认 TUI 在无 tty 环境 ⇒ 终端初始化失败 exit 1（真机交互走查 → T13）。
#[test]
fn tui_without_tty_fails_closed() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let output = Command::new(env!("CARGO_BIN_EXE_soxbot"))
        .env("SOXBOT_HOME", tmp.path())
        .stdin(std::process::Stdio::null())
        .output()
        .expect("运行 soxbot（无参）失败");
    assert_eq!(output.status.code(), Some(1), "无 tty 应退出 1：{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("终端初始化失败"),
        "{output:?}"
    );
}
