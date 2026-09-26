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

/// 负例 fail-closed：未知 flag → 2；runtime stop（未接线）→ 3 + T10 指引。
#[test]
fn binary_negatives_fail_closed() {
    let unknown = Command::new(env!("CARGO_BIN_EXE_soxbot"))
        .arg("--wat")
        .output()
        .expect("运行 --wat 失败");
    assert_eq!(unknown.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&unknown.stderr).contains("未知参数"),
        "{unknown:?}"
    );
    let stop = Command::new(env!("CARGO_BIN_EXE_soxbot"))
        .args(["runtime", "stop"])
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
