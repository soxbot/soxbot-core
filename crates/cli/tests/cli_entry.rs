//! `soxbot` 可执行入口的集成测试（T9：CLI 面）。
//!
//! 覆盖：`--version` 契约（TC-AC1-2）、`--init` 幂等（TC-AC7-1 二进制级）、
//! `-p` 装配侧诚实退出（TC-AC7-3 装配侧）、负例 fail-closed。
//! 默认 TUI 与交互循环为真机行为 → T13（无 tty 环境不可集成测试）。

use std::process::Command;

/// `runtime start` 常驻子进程的 **RAII 守卫**（ADR-213）。
///
/// 【为什么】此前各测试把 `child.kill(); child.wait();` 写在函数**末尾** —— 一旦中途
/// 某个 `assert!` panic，清理被跳过 ⇒ **daemon 变成 ppid=1 的孤儿继续空转**（实测一次
/// 清扫抓到 11 个 `runtime start` 孤儿，最长存活 4 天 5 小时，各占一批 loopback 端口）。
/// `Drop` 在 panic 展开时也会跑 ⇒ 守卫把「清理」从「末尾的语句」变成「作用域的属性」。
///
/// 同时顺手删 socket 文件（SIGKILL 无清理路径；残留 socket 会让后续 `-p` 走 attach 臂）。
struct DaemonGuard {
    child: std::process::Child,
    socket: std::path::PathBuf,
}

impl DaemonGuard {
    fn new(child: std::process::Child, socket: std::path::PathBuf) -> Self {
        Self { child, socket }
    }

    /// 供测试在收尾前显式取用（例如先 `join` 再杀）。
    fn child_mut(&mut self) -> &mut std::process::Child {
        &mut self.child
    }

    /// 显式收尾（正常路径用；`Drop` 兜底，幂等）。
    fn finish(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.socket);
    }
}

impl Drop for DaemonGuard {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// 被测二进制（**钉住语言**）。
///
/// # #169 T3：为什么必须钉 `LC_ALL`
///
/// 自 T3 起，CLI 面文案（`runtime status` / `--init` 动词 / `终端初始化失败` / 未知参数 …）
/// **按生效语言渲染** ⇒ 断言读到的语种取决于**宿主 locale**（以及用户 `config.json` 的
/// `lang`）——那是**非确定性测试**（宿主换语言即假红）。故所有二进制级调用一律经本函数，
/// 显式钉 `LC_ALL=zh_CN.UTF-8`（zh 面 = AC-10 冻结面，逐字与改动前相同）；
/// 需要验其他语言的面（AC-3/AC-4）自行再 `env("LC_ALL", …)` 覆盖。
///
/// ★ `SOXBOT_HOME` 由各调用点显式给（隔离用户配置），本函数**不**代填——
/// 免得掩盖「忘了隔离」这类缺陷。
fn bin() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_soxbot"));
    c.env("LC_ALL", "zh_CN.UTF-8");
    c
}

/// TC-AC1-2：`soxbot --version` 退出码 0 且 stdout 为 `soxbot <占位版本>`。
#[test]
fn tc_ac1_2_binary_prints_placeholder_version() {
    // 版本自同步（env!）——不冻结字面量（0.2.0 抬升教训：占位版本已转正为 workspace 版本）。
    assert!(!env!("CARGO_PKG_VERSION").is_empty());
    let output = bin()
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
        bin()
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
    // 先 --init（config + models 就位；apiKey=$OPENAI_API_KEY 引用）
    let init = bin()
        .arg("--init")
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("运行 --init 失败");
    assert!(init.status.success(), "init 应成功：{init:?}");
    // -p：env 无 OPENAI_API_KEY ⇒ select 前置失败 ⇒ 失败契约（不触网）
    let output = bin()
        .args(["-p", "修复登录 bug"])
        .env("SOXBOT_HOME", tmp.path())
        .env_remove("OPENAI_API_KEY")
        .output()
        .expect("运行 soxbot -p 失败");
    assert_eq!(
        output.status.code(),
        Some(1),
        "前置失败应退出 1：{output:?}"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Run 失败："), "{stdout}");
    assert!(
        stdout.contains("OPENAI_API_KEY"),
        "应指引缺失的 env：{stdout}"
    );
    assert!(
        !stdout.contains("── 交付契约 ──"),
        "框架标题已移除（业主裁定 C）：{stdout}"
    );
    assert!(!stdout.contains("① "), "①②③ 标记已移除：{stdout}");
    // -a 旗标同路径可用（策略装配不因 flag 改变前置失败语义）
    let with_a = bin()
        .args(["-p", "跑测试", "-a"])
        .env("SOXBOT_HOME", tmp.path())
        .env_remove("OPENAI_API_KEY")
        .output()
        .expect("运行 soxbot -p -a 失败");
    assert_eq!(with_a.status.code(), Some(1));
}

/// #106-T6/T7：--role fail-closed（TUI 入口）——未知角色 exit 2（不进 TUI）。
#[test]
fn tc_t6_role_fail_closed_tui_exit_2() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let init = bin()
        .arg("--init")
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("init");
    assert!(init.status.success());
    let out = bin()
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
    let init = bin()
        .arg("--init")
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("init");
    assert!(init.status.success());
    let roles = tmp.path().join("roles");
    std::fs::create_dir_all(&roles).expect("建 roles");
    std::fs::write(roles.join("architect.md"), "你是架构师。").expect("写角色");
    let out = bin()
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
    let init = bin()
        .arg("--init")
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("init");
    assert!(init.status.success());
    let out = bin()
        .arg("-p")
        .arg("目标")
        .arg("--role")
        .arg("nope")
        .env("SOXBOT_HOME", tmp.path())
        .env_remove("OPENAI_API_KEY")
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
    let init = bin()
        .arg("--init")
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("init");
    assert!(init.status.success());
    let out = bin()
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
    let init = bin()
        .arg("--init")
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("init");
    assert!(init.status.success());
    let status = bin()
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
        let o = bin()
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
    let out = bin()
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
        bin()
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
    let stop = bin()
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
    let output = bin()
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
    let output = bin()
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

/// `runtime start` 的**常驻 daemon** 形态取样（#194 T1）：spawn 子进程 ⇒ 轮询 socket
/// 就绪（serve 循环真起）⇒ SIGKILL ⇒ 读 stdout+stderr（进程已死 ⇒ EOF 立即）。
///
/// 为什么不能 `.output()`：T1 起 `runtime start` 在取锁后进入 serve 循环常驻，
/// `.output()` 等进程退出必然挂死（t169 两测试曾因此永久阻塞，实测 >60s）。
/// 先跑 `--init`（真实用户路径；daemon serve_forever 要求 config.json 存在——
/// 缺失 fail-loud 是 R3 正确语义）。
/// `lc_all`：`Some("en_US.UTF-8")` 强制 en 面（t169 en 守卫）；`None` 走缺省 locale
///（zh 冻结测试语义，与原 `run` 闭包无 LC_ALL 一致）。
fn run_daemon_start_locked(home: &std::path::Path, lc_all: Option<&str>) -> String {
    let _ = bin()
        .args(["--init"])
        .env("SOXBOT_HOME", home)
        .output()
        .expect("init 失败");
    let lc_val;
    let mut binding = bin();
    binding
        .args(["runtime", "start"])
        .env("SOXBOT_HOME", home)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    if let Some(lc) = lc_all {
        lc_val = lc.to_string();
        binding.env("LC_ALL", &lc_val);
    }
    let child = binding.spawn().expect("spawn runtime start 失败");
    let socket = home.join("runtime.sock");
    let mut ready = false;
    for _ in 0..100 {
        if socket.exists() {
            ready = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    // 守卫兜底：即便下面 `assert!(ready)` panic，daemon 也会被回收（ADR-213）。
    let mut guard = DaemonGuard::new(child, socket.clone());
    guard.shutdown();
    // SIGKILL 无清理路径 ⇒ 残留 socket 文件会让后续 `-p`（Auto：socket 存在 ⇒ attach）
    // 走 attach 臂连接拒绝——测试环境清理掉（生产 stale 清理属 lifecycle::start 面）。
    // （`DaemonGuard::shutdown` 已删 socket，此处保留原注释以便追溯。）
    let mut out = String::new();
    if let Some(mut so) = guard.child_mut().stdout.take() {
        let _ = std::io::Read::read_to_string(&mut so, &mut out);
    }
    if let Some(mut se) = guard.child_mut().stderr.take() {
        let _ = std::io::Read::read_to_string(&mut se, &mut out);
    }
    assert!(
        ready,
        "daemon serve 循环应在 10s 内 bind socket；输出：{out}"
    );
    out
}

/// `runtime start`：`--init` 后 ⇒ 取得锁（BecameDaemon）⇒ 打印锁面后**常驻 serve**
///（#194 CLI-8 T1：daemon 真进 serve 循环——RunStart 执行核装配）。
/// spawn（不 `.output()` 等退出——daemon 是常驻进程）+ 轮询 socket 就绪验证 serve
/// 循环真起，SIGKILL 收尾后读 stdout 断言锁面行（进程已死 ⇒ EOF 立即）。
#[test]
fn runtime_start_becomes_daemon_and_serves() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    // 文案断言面（zh 缺省 locale；语义断言复用 helper 的 spawn/轮询/kill 流程）。
    let out = run_daemon_start_locked(tmp.path(), None);
    assert!(out.contains("锁已取得"), "start 应打印锁面行：{out}");
    assert!(
        out.contains("runtime.sock"),
        "锁面行应含 socket 路径：{out}"
    );
}

/// 默认 TUI 在无 tty 环境 ⇒ 终端初始化失败 exit 1（真机交互走查 → T13）。
#[test]
fn tui_without_tty_fails_closed() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let output = bin()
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

// ───────────────────────── #169 T3 第三片：CLI 入口/启动期诊断面守卫 ─────────────────────────

/// en 面不得含 CJK（**半翻译**机械守卫）。
///
/// 本片把 CLI 入口文案接进消息目录，最容易出的失效形态是「**只翻了前缀、正文仍中文**」
/// （或反之：前缀留中文全角标点、正文已英文）。这类**半翻译**比不翻更糟（用户看到两种
/// 语言混排且不知为何），故在此逐命令机械扫一遍。
///
/// ★ 覆盖面与**已知边界**（如实登记）：
/// - 覆盖：`runtime status|start|stop` / `--init`（含二次幂等）/ `--list-models` 无匹配 /
///   `config edit` 无 EDITOR / `-p --verbose` 的**诊断行** / TUI 无 tty 的入口提示；
/// - **不覆盖**：`runtime start` 的 `NotReady` 臂（需构造 E4 锁竞争环境，属 `RuntimeError`
///   他 crate 面）；`-p` 的**交付契约**（`runtime::run` 面，T4/T5 范围）——
///   后者是本守卫唯一允许残留 CJK 的段落，故断言只查**契约之前**的行。
#[test]
fn t169_entry_faces_have_no_cjk_in_english() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let home = tmp.path();
    let cjk = |s: &str| {
        s.chars()
            .filter(|c| {
                let u = *c as u32;
                // 汉字 / 假名（同 `messages.rs::is_cjk`）**＋** 全角与 CJK 标点
                //（U+3000–303F、U+FF00–FFEF）。
                //
                // ★ 为何必须含标点：本片实测过一个真缺陷——`runtime stop` 的 en 面
                //   曾是「`soxbot runtime：`（**中文全角冒号**）+ 英文正文」。只查汉字/
                //   假名的守卫 **抓不到它**（变异 C 实测：掐掉修复仍绿 = 假守卫）。
                //   ★ 反向也核过：全部 en 面文案（`messages.rs`）**零全角标点**，
                //   故纳入标点不会误伤（不是假守卫）；`—`/`…`/`⇒`/`→` 属通用排版符号，
                //   **不纳入**（英文文案刻意使用）。
                matches!(u,
                    0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff
                        | 0x3000..=0x303f | 0xff00..=0xffef)
            })
            .collect::<String>()
    };
    let run = |args: &[&str]| {
        let out = bin()
            .args(args)
            .env("SOXBOT_HOME", home)
            .env("LC_ALL", "en_US.UTF-8")
            .output()
            .expect("运行失败");
        (
            String::from_utf8_lossy(&out.stdout).to_string(),
            String::from_utf8_lossy(&out.stderr).to_string(),
        )
    };
    // 首轮 init（建立 config/models）。
    let _ = run(&["--init"]);
    // `runtime start` 是**常驻 daemon**（#194 T1）⇒ 不能经 `run`（`.output()` 等退出
    // 必然挂死）：spawn + 轮询 socket + SIGKILL 后读面（同 `runtime_start_becomes_daemon_and_serves`）。
    let start_out = run_daemon_start_locked(home, Some("en_US.UTF-8"));
    assert!(
        cjk(&start_out).is_empty(),
        "runtime start 的 en 面残留 CJK「{}」：{start_out}",
        cjk(&start_out)
    );
    for args in [
        vec!["runtime", "status"],
        vec!["runtime", "stop"],
        vec!["runtime", "restart"],
        vec!["--init"], // 二次幂等：走 skipped 动词 + all-skipped 行
        vec!["--list-models", "zzz"],
        vec!["update", "all"],
        vec!["update", "self"],
    ] {
        let (o, e) = run(&args);
        let out = format!("{o}{e}");
        assert!(
            cjk(&out).is_empty(),
            "{args:?} 的 en 面残留 CJK「{}」：{out}",
            cjk(&out)
        );
    }
    // `-p --verbose`：诊断行走 **stderr**（契约走 stdout）⇒ 只查 stderr
    //（契约面属 T4/T5，不在本片）。
    let (_o, verbose) = run(&["-p", "x", "--verbose"]);
    assert!(
        cjk(&verbose).is_empty(),
        "`--verbose` 诊断行的 en 面残留 CJK「{}」：{verbose}",
        cjk(&verbose)
    );
    assert!(
        verbose.contains("face=-p") && verbose.contains("render mode="),
        "en 面取词未生效：{verbose}"
    );
    // TUI 无 tty 的入口提示。
    let tui = bin()
        .env("SOXBOT_HOME", home)
        .env("LC_ALL", "en_US.UTF-8")
        .stdin(std::process::Stdio::null())
        .output()
        .expect("运行裸 soxbot");
    let err = String::from_utf8_lossy(&tui.stderr).to_string();
    assert!(
        cjk(&err).is_empty(),
        "TUI 入口提示的 en 面残留 CJK「{}」：{err}",
        cjk(&err)
    );
    assert!(err.contains("terminal initialization failed"), "{err}");
}

/// **AC-10 冻结（zh 面逐字）**：本片迁移的 CLI 入口面在 `lang=zh` 下与迁移前**同一措辞**。
///
/// 为什么用字面量而非快照文件：快照会把「任何改动」都判为漂移，包括**有意修复**；
/// 这边钉的是**确实不得变**的几句（迁移只改取值来源，不改措辞）。
/// 逐字符冻结与 A/B 实测（18 例全景、diff 0 行）互补：A/B 证明**没变**，
/// 本守卫防止**以后变**。
#[test]
fn t169_entry_faces_zh_wording_is_frozen() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let home = tmp.path();
    let run = |args: &[&str]| {
        let out = bin()
            .args(args)
            .env("SOXBOT_HOME", home)
            .output()
            .expect("运行失败");
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    };
    let first = run(&["--init"]);
    assert!(first.contains("created"), "{first}");
    let again = run(&["--init"]);
    assert!(again.contains("skipped（已存在，不覆盖）"), "{again}");
    assert!(
        again.contains("（全部已存在：幂等跳过，未覆盖任何文件）"),
        "{again}"
    );
    assert!(
        run(&["runtime", "status"]).contains("runtime：未运行"),
        "status 措辞不得变"
    );
    assert!(
        run_daemon_start_locked(&home, None).contains("runtime：锁已取得（"),
        "start 措辞不得变"
    );
    assert!(
        run(&["runtime", "stop"]).contains("的 stop/restart/logs 属 daemon 全功能任务"),
        "stop 措辞不得变"
    );
    assert!(
        run(&["--list-models", "zzz"]).contains("--list-models 无匹配：zzz"),
        "list-models 措辞不得变"
    );
    let verbose = run(&["-p", "x", "--verbose"]);
    assert!(verbose.contains("soxbot[verbose] 面=-p 根="), "{verbose}");
    assert!(
        verbose.contains("soxbot[verbose] 目标长度=1 字符"),
        "{verbose}"
    );
    assert!(
        verbose.contains("渲染模式=fullscreen（-p 面无界面 ⇒ 不生效）"),
        "{verbose}"
    );
    let tui = run(&[]);
    assert!(
        tui.contains("soxbot: 终端初始化失败（非交互环境请用 -p）：stdin/stdout 不是 tty"),
        "{tui}"
    );
}

// ───────────────────────── #176 T2：`auth list|check` 可编程凭据健康检查 ─────────────────────────

/// models.json 夹具（三类 provider：ENV 命中 / ENV 缺失 / 无鉴权）。
fn write_models(home: &std::path::Path, body: &str) {
    std::fs::write(home.join("models.json"), body).expect("写 models.json");
}

const MODELS_THREE: &str = r#"{
  "providers": {
    "envhit":  { "api": "openai-completions", "baseUrl": "https://a.example.com", "apiKey": "$SOXBOT_TEST_ENV_HIT",  "models": { "m": { "contextWindow": 1, "maxTokens": 1 } } },
    "envmiss": { "api": "anthropic-messages", "baseUrl": "https://b.example.com", "apiKey": "$SOXBOT_TEST_ENV_MISS", "models": { "m": { "contextWindow": 1, "maxTokens": 1 } } },
    "noauth":  { "api": "openai-completions", "baseUrl": "https://c.example.com", "models": { "m": { "contextWindow": 1, "maxTokens": 1 } } }
  }
}"#;

/// `auth list`：逐 provider 报形态，exit 0；**不回显值**。
#[test]
fn auth_list_reports_forms_and_exits_zero() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    write_models(tmp.path(), MODELS_THREE);
    let output = bin()
        .args(["auth", "list"])
        .env("SOXBOT_HOME", tmp.path())
        .env("SOXBOT_TEST_ENV_HIT", "dummy-value")
        .output()
        .expect("运行 auth list 失败");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("envhit\tapi=openai-completions"),
        "{stdout}"
    );
    assert!(
        stdout.contains("envmiss\tapi=anthropic-messages"),
        "{stdout}"
    );
    assert!(
        stdout.contains("credential=$SOXBOT_TEST_ENV_HIT"),
        "{stdout}"
    );
    assert!(stdout.contains("noauth\t"), "{stdout}");
    assert!(stdout.contains("credential=-"), "{stdout}");
    // 不回显密钥值：ENV 变量的**值**不得出现在输出。
    assert!(!stdout.contains("dummy-value"), "凭据值不得回显：{stdout}");
}

/// `auth check`：全健康 ⇒ exit 0；任一缺失 ⇒ exit 1（脚本可判）。
#[test]
fn auth_check_exit_code_matrix() {
    // a) 全健康（envhit 命中 + noauth 无鉴权 = ok；envmiss 缺失 = missing ⇒ exit 1）。
    let tmp = tempfile::tempdir().expect("tmpdir");
    write_models(tmp.path(), MODELS_THREE);
    let output = bin()
        .args(["auth", "check"])
        .env("SOXBOT_HOME", tmp.path())
        .env("SOXBOT_TEST_ENV_HIT", "dummy-value")
        .output()
        .expect("运行 auth check 失败");
    assert_eq!(
        output.status.code(),
        Some(1),
        "envmiss 缺失 ⇒ exit 1：{output:?}"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("✔ envhit\tok"), "{stdout}");
    assert!(stdout.contains("✘ envmiss\tmissing"), "{stdout}");
    assert!(stdout.contains("✔ noauth\tok"), "{stdout}");
    assert!(!stdout.contains("dummy-value"), "凭据值不得回显：{stdout}");

    // b) 全健康（去掉 envmiss）⇒ exit 0。
    let tmp2 = tempfile::tempdir().expect("tmpdir");
    write_models(
        tmp2.path(),
        r#"{
  "providers": {
    "envhit":  { "api": "openai-completions", "baseUrl": "https://a.example.com", "apiKey": "$SOXBOT_TEST_ENV_HIT",  "models": { "m": { "contextWindow": 1, "maxTokens": 1 } } },
    "noauth":  { "api": "openai-completions", "baseUrl": "https://c.example.com", "models": { "m": { "contextWindow": 1, "maxTokens": 1 } } }
  }
}"#,
    );
    let output2 = bin()
        .args(["auth", "check"])
        .env("SOXBOT_HOME", tmp2.path())
        .env("SOXBOT_TEST_ENV_HIT", "dummy-value")
        .output()
        .expect("运行 auth check（全健康）失败");
    assert_eq!(
        output2.status.code(),
        Some(0),
        "全健康 ⇒ exit 0：{output2:?}"
    );
}

/// `auth check`：models.json 缺失/坏 ⇒ exit 2（配置加载失败，脚本可判）。
#[test]
fn auth_check_bad_models_exits_two() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    // 不写 models.json（缺失）。
    let output = bin()
        .args(["auth", "check"])
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("运行 auth check（缺 models.json）失败");
    assert_eq!(output.status.code(), Some(2), "{output:?}");

    let tmp2 = tempfile::tempdir().expect("tmpdir");
    std::fs::write(tmp2.path().join("models.json"), "{ not json").expect("写坏 models.json");
    let output2 = bin()
        .args(["auth", "check"])
        .env("SOXBOT_HOME", tmp2.path())
        .output()
        .expect("运行 auth check（坏 models.json）失败");
    assert_eq!(output2.status.code(), Some(2), "{output2:?}");
}

/// `auth` 缺子命令 / 未知子命令 ⇒ fail-loud（解析错误，与 runtime 同口径）。
#[test]
fn auth_subcommand_fail_loud() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let out1 = bin()
        .args(["auth"])
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("运行 auth（缺子命令）失败");
    assert_ne!(out1.status.code(), Some(0), "{out1:?}");
    assert!(
        String::from_utf8_lossy(&out1.stderr).contains("auth 需要子命令"),
        "{out1:?}"
    );
    let out2 = bin()
        .args(["auth", "dance"])
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("运行 auth dance 失败");
    assert_ne!(out2.status.code(), Some(0), "{out2:?}");
    assert!(
        String::from_utf8_lossy(&out2.stderr).contains("未知 auth 子命令"),
        "{out2:?}"
    );
}

// ───────────────────────── #194 T2：attach 客户端端到端钉板 ─────────────────────────
//
// 全链路：daemon 子进程（`--init` → `runtime start` 常驻）→ `AttachClient::connect`
// 真连 socket → handshake → SessionCreate → SessionGet → RunStart（缺省 provider
// 无模型 ⇒ 终态 failed，断言 fail-loud 语义）。run 臂不断言成功——那需要 mock
// provider 注入 daemon 子进程，属 T3/spawn 面；本钉板守卫的是「协议链路真通 +
// 失败诚实回流」。

#[test]
fn attach_client_end_to_end_session_and_run() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let home = tmp.path();
    let _ = bin()
        .args(["--init"])
        .env("SOXBOT_HOME", home)
        .output()
        .expect("init 失败");
    // RAII 守卫：panic 路径也会 kill+wait（ADR-213）。
    let guard = DaemonGuard::new(
        bin()
            .args(["runtime", "start"])
            .env("SOXBOT_HOME", home)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn runtime start 失败"),
        home.join("runtime.sock"),
    );
    let socket = home.join("runtime.sock");
    for _ in 0..100 {
        if socket.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(socket.exists(), "daemon 未在 10s 内 bind socket");

    // 客户端全链路（真 socket + 真协议帧）。
    let mut client = soxbot_cli::attach::AttachClient::connect(&socket)
        .expect("attach connect 应成功（socket 就绪后）");
    let session_id = client
        .session_create("e2e 钉板会话")
        .expect("session.create 应承接（#193 T1）");
    assert!(!session_id.is_empty(), "session_id 非空");

    let got = client.session_get(&session_id).expect("session.get 应承接");
    assert_eq!(got.as_deref(), Some(session_id.as_str()), "回显同一会话");

    // RunStart：缺省 config 无可用 provider ⇒ 终态 failed（诚实回流，非 UNSUPPORTED）。
    let run_result = client.run(&session_id, "端到端钉板目标");
    assert!(
        run_result.is_err(),
        "缺 provider 的 run 应以 failed 终态回流而非悬置：{run_result:?}"
    );

    // Drop 断连（AttachClient 无显式 shutdown——连接生命周期即客户端生命周期）。
    drop(client);
    guard.finish();
}

/// **#195 M7 T1**：`session_list` 真实往返——连接验证不只握手成功，
/// 服务端 SessionList 路由面也要应答；且新建会话必出现在列表中。
#[test]
fn attach_client_session_list_roundtrip() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let home = tmp.path();
    let _ = bin()
        .args(["--init"])
        .env("SOXBOT_HOME", home)
        .output()
        .expect("init 失败");
    // RAII 守卫：panic 路径也会 kill+wait（ADR-213）。
    let guard = DaemonGuard::new(
        bin()
            .args(["runtime", "start"])
            .env("SOXBOT_HOME", home)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn runtime start 失败"),
        home.join("runtime.sock"),
    );
    let socket = home.join("runtime.sock");
    for _ in 0..100 {
        if socket.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(socket.exists(), "daemon 未在 10s 内 bind socket");

    let mut client =
        soxbot_cli::attach::AttachClient::connect(&socket).expect("attach connect 应成功");
    let before = client.session_list().expect("session.list 应承接");
    assert!(
        !before.iter().any(|s| s == "e2e-list 会话"),
        "空 store 初始列表不应含目标：{before:?}"
    );

    let id = client
        .session_create("e2e-list 会话")
        .expect("session.create 应承接");
    let after = client.session_list().expect("session.list 应承接");
    assert!(
        after.iter().any(|s| s == &id),
        "新建会话必在列表中：before={before:?} after={after:?}"
    );

    drop(client);
    guard.finish();
}

// ───────────────────────── #194 T3：spawn 模式端到端钉板 ─────────────────────────
//
// `--runtime spawn` 全链路：CLI 进程经 spawn_daemon::spawn_and_wait 起子进程 daemon
// → 真连 socket → attach 面（SessionCreate → RunStart）→ 守卫 Drop 终止子进程。
// 客户端侧跑子二进制（`soxbot -p 目标 --runtime spawn`），断言退出码与守卫语义。

#[test]
fn spawn_mode_e2e_attaches_and_reaps_daemon() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let home = tmp.path();
    let _ = bin()
        .args(["--init"])
        .env("SOXBOT_HOME", home)
        .output()
        .expect("init 失败");

    // 客户端进程：--runtime spawn ⇒ spawn daemon → attach → run（缺 provider ⇒ failed）。
    // 客户端 run 失败 ⇒ exit 1（fail-loud 契约），这是预期退出码。
    let out = bin()
        .args(["-p", "端到端目标", "--runtime", "spawn"])
        .env("SOXBOT_HOME", home)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .output()
        .expect("spawn 模式客户端应能运行");
    assert_eq!(
        out.status.code(),
        Some(1),
        "缺 provider 的 run 应 fail-loud exit 1：{out:?}"
    );

    // 守卫语义：客户端退出后 daemon 子进程必须已被回收——socket 文件消失
    // （daemon kill 后 flock 释放；socket 文件由 daemon 清理或进程死亡不复可用）。
    // 轮询一小段（kill+wait 是异步收尾）。
    let socket = home.join("runtime.sock");
    let mut reaped = false;
    for _ in 0..30 {
        // 进程回收判定：端口/连接已不可用（真连失败）⇒ daemon 已死。
        // #223 M3：走 `transport::probe_alive`（跨平台——Unix 是 UnixStream::connect，
        // Windows 是回环 TCP），不直接引 UnixStream。
        if !soxbot_runtime::transport::probe_alive(&socket) {
            reaped = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    assert!(
        reaped,
        "客户端退出后 daemon 子进程应已被守卫终止（socket 不可连）"
    );
}

// ───────────────────────── #195 M7 T2：AttachWatch 端到端钉板 ─────────────────────────
//
// AC-2：enter → daemon 侧 run → 事件流经 drain 投影为 [attach] 前缀行；
// AC-5：daemon 死亡 ⇒ drain 返回 Err（收口路径，不悬挂）。
// 缺 provider ⇒ run 终态 failed——但 RunStateChanged 事件流必然经 bus 下行，
// 足以验证投影链路（事件族无关 provider 响应体）。

#[test]
fn attach_watch_e2e_streams_and_reports_eof() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let home = tmp.path();
    let _ = bin()
        .args(["--init"])
        .env("SOXBOT_HOME", home)
        .output()
        .expect("init 失败");
    // RAII 守卫：panic 路径也会 kill+wait（ADR-213）。
    let guard = DaemonGuard::new(
        bin()
            .args(["runtime", "start"])
            .env("SOXBOT_HOME", home)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn runtime start 失败"),
        home.join("runtime.sock"),
    );
    let socket = home.join("runtime.sock");
    for _ in 0..100 {
        if socket.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(socket.exists(), "daemon 未在 10s 内 bind socket");

    // AC-2：enter（连接 + 路由面验证）成功。
    let mut watch =
        soxbot_cli::attach::AttachWatch::enter(&socket).expect("AttachWatch::enter 应成功");
    let mut client = soxbot_cli::attach::AttachClient::connect(&socket)
        .expect("第二连接（发起 run 的客户端）应成功");
    let sid = client
        .session_create("watch-e2e")
        .expect("session.create 应承接");
    let _ = client.run(&sid, "触发事件流的目标");

    // 事件流轮询（≤10s）：run 状态变化必然经 bus 下行（T12-T2 语义）。
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut saw_state = false;
    while std::time::Instant::now() < deadline {
        match watch.drain() {
            Ok(events) => {
                if events.iter().any(|ev| {
                    matches!(
                        ev,
                        soxbot_cli::attach::WatchEvent::Line(l) if l.contains("[attach] ▶ run")
                    )
                }) {
                    saw_state = true;
                    break;
                }
            }
            Err(e) => panic!("监看 drain 不应提前断开：{e}"),
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(saw_state, "10s 内应收到 RunStateChanged 投影行（AC-2）");

    // AC-5：daemon 死亡 ⇒ drain Err（收口路径可见，不悬挂）。
    guard.finish();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        match watch.drain() {
            Err(_) => break, // EOF 收口 ✓
            Ok(_) => {
                assert!(
                    std::time::Instant::now() < deadline,
                    "daemon 死后 5s 内 drain 应报 Err（AC-5 收口）"
                );
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
    }
    drop(client);
}

/// `EMFILE` / `ENFILE` 的可重试判定 —— **委托给生产代码的单一真源**
/// （`crates/core/src/io_transient.rs`，ADR-086）。
///
/// 本文件是**集成测试**（链接已编译的库，看不到 `soxbot-cli` 的 `#[cfg(test)]`
/// 模块）——但 `soxbot_core` 是 cli 的直接依赖，生产判据可达 ⇒ 不再抄 errno 字面量。
use soxbot_core::io_transient::is_transient_fd_exhaustion;

/// SSE mock：单轮 tool_call（bash 越界写）→ 每连接回同 canned 流（重试面口径）。
fn spawn_mock_provider() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("mock bind");
    let port = listener.local_addr().expect("addr").port();
    let sse = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"id\":\"c1\",\"function\":{\"name\":\"bash\",\"arguments\":\"{\\\"command\\\":\\\"echo probe > /tmp/soxbot-approval-e2e-probe.txt\\\"}\"}}]},\"finish_reason\":\"\"}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n\
data: [DONE]\n\n";
    std::thread::spawn(move || {
        listener.set_nonblocking(true).expect("非阻塞");
        for _ in 0..6000 {
            match listener.accept() {
                Ok((mut sock, _)) => {
                    sock.set_nonblocking(false).ok();
                    // keep-alive：同一连接可能承载多轮请求（provider 连接池复用）——
                    // 每轮读到请求头结束（\r\n\r\n）回同 canned SSE，对端关闭才收线。
                    loop {
                        let mut req = Vec::new();
                        let mut chunk = [0u8; 4096];
                        // 读循环只在"拿到完整请求头"后跳出内层去应答；
                        // 对端关闭（Ok(0)）或读错误只 break 内层（收线当前连接），
                        // accept 线程必须存活继续接下一轮请求——此前 return
                        // 会杀掉整个 accept 线程，导致后续轮次 Connection refused。
                        let header_complete = loop {
                            match std::io::Read::read(&mut sock, &mut chunk) {
                                Ok(0) => break false,
                                Err(_) => break false,
                                Ok(n) => {
                                    req.extend_from_slice(&chunk[..n]);
                                    if req.windows(4).any(|w| w == b"\r\n\r\n") {
                                        break true;
                                    }
                                }
                            }
                        };
                        if !header_complete {
                            break;
                        }
                        if std::io::Write::write_all(&mut sock, sse.as_bytes()).is_err() {
                            break;
                        }
                        let _ = std::io::Write::flush(&mut sock);
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    continue;
                }
                // ADR-084：瞬时 fd 耗尽（EMFILE/ENFILE）不得让 accept 线程退出——
                // 否则监听端口关闭，后续轮次拿到 ECONNREFUSED（症状伪装成网络错）。
                Err(ref e) if is_transient_fd_exhaustion(e) => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    continue;
                }
                Err(e) => {
                    eprintln!("[mock] accept error: {e}（exit loop）");
                    break;
                }
            }
        }
    });
    port
}

// ───────────────────────── S2 终局零交付守卫：`-p` 退出码 ─────────────────────────

/// 起一个只回**固定 SSE 体**的本地 mock provider（keep-alive，每请求回同一 canned 流）。
///
/// 与 `spawn_mock_provider` 的差别：body 由调用方给（本测要造「有 usage + stop、
/// 零正文」的假交付），且不关心请求内容。
fn spawn_canned_sse_provider(body: &'static str) -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("mock bind");
    let port = listener.local_addr().expect("addr").port();
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{body}"
    );
    std::thread::spawn(move || {
        // **阻塞 accept**（不设 nonblocking ⇒ 无线程空转）。本 mock 只需服务
        // 少量请求：测试进程结束后线程随进程消失，不需要自行退出条件。
        // （旧版用 nonblocking + 20ms 轮询 ×6000 ⇒ 最多空转 120s，会把
        // 计时敏感的既有测试拖进超时——实测 coverage 门禁里
        // `attach_watch_approval_answer_roundtrip` 因此 20s 超时假红。）
        for _ in 0..64 {
            let Ok((mut sock, _)) = listener.accept() else {
                break;
            };
            sock.set_nonblocking(false).ok();
            let mut req = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                match std::io::Read::read(&mut sock, &mut chunk) {
                    Ok(0) => break,
                    Err(_) => break,
                    Ok(n) => {
                        req.extend_from_slice(&chunk[..n]);
                        if req.windows(4).any(|w| w == b"\r\n\r\n") {
                            break;
                        }
                    }
                }
            }
            let _ = std::io::Write::write_all(&mut sock, response.as_bytes());
            let _ = std::io::Write::flush(&mut sock);
            // 一次性响应：对端读到 EOF（Connection: close）即收尾。
            let _ = sock.shutdown(std::net::Shutdown::Write);
        }
    });
    port
}

/// 写一套指向本地 mock 的最小 home（config.json + models.json）。
fn write_mock_home(home: &std::path::Path, port: u16) -> String {
    let _ = bin()
        .args(["--init"])
        .env("SOXBOT_HOME", home)
        .output()
        .expect("init 失败");
    let models = format!(
        r#"{{ "providers": {{ "mock": {{ "api": "openai-completions", "baseUrl": "http://127.0.0.1:{port}", "models": {{ "m": {{ "contextWindow": 32768, "maxTokens": 1024, "supportsTools": true }} }} }} }} }}"#
    );
    std::fs::write(home.join("models.json"), models).expect("写 models.json");
    let cfg = home.join("config.json");
    let mut doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&cfg).expect("read config")).expect("parse");
    doc["defaultProvider"] = serde_json::json!("mock");
    doc["defaultModel"] = serde_json::json!("m");
    // 关自动重试：本测断言的是「零交付 ⇒ 非零退出」，不是重试预算。
    doc["retryMaxAttempts"] = serde_json::json!(0);
    std::fs::write(&cfg, serde_json::to_string(&doc).expect("serialize")).expect("write config");
    format!("http://127.0.0.1:{port}")
}

/// **S2 ⑤**：`-p` 面在「有 usage + finish_reason=stop、零正文、零工具调用」时
/// **exit code ≠ 0**（旧实现 exit 0 —— CI 会把空回答当成功）。
#[test]
fn s2_print_face_exits_nonzero_on_zero_delivery() {
    const EMPTY_DELIVERY: &str = "data: {\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":0}}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n";
    let tmp = tempfile::tempdir().expect("tmpdir");
    let port = spawn_canned_sse_provider(EMPTY_DELIVERY);
    let _ = write_mock_home(tmp.path(), port);
    let out = bin()
        .args(["-p", "目标"])
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("运行 soxbot -p 失败");
    assert_eq!(
        out.status.code(),
        Some(1),
        "零交付必须 exit 1（不得把空回答当成功）：{out:?}"
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("没有交付"),
        "契约文本须说明零交付（不静默）：{stdout}"
    );
}

/// **S2 ⑥（回归保护）**：同一 `-p` 面、正文非空 ⇒ 仍 exit 0（新守卫不误伤）。
#[test]
fn s2_print_face_exits_zero_when_text_delivered() {
    const TEXT_DELIVERY: &str = "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n";
    let tmp = tempfile::tempdir().expect("tmpdir");
    let port = spawn_canned_sse_provider(TEXT_DELIVERY);
    let _ = write_mock_home(tmp.path(), port);
    let out = bin()
        .args(["-p", "目标"])
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("运行 soxbot -p 失败");
    assert_eq!(
        out.status.code(),
        Some(0),
        "有正文 ⇒ 成功（不得误伤）：{out:?}"
    );
}

// ───────────────────────── #195 M7 T3：审批应答回流端到端钉板 ─────────────────────────
//
// AC-4：daemon（ask 策略 + mock provider 回 bash 越界写 tool_call）触发
// ApprovalRequested 下行 → watch.drain 分流 WatchEvent::Approval →
// AttachWatch::answer 上行 Deny → run 发起方收到非成功终态（fail-closed）。

#[test]
fn attach_watch_approval_answer_roundtrip() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let home = tmp.path();
    let _ = bin()
        .args(["--init"])
        .env("SOXBOT_HOME", home)
        .output()
        .expect("init 失败");

    let port = spawn_mock_provider();
    let models = format!(
        r#"{{ "providers": {{ "mock": {{ "api": "openai-completions", "baseUrl": "http://127.0.0.1:{port}", "models": {{ "m": {{ "contextWindow": 32768, "maxTokens": 1024, "supportsTools": true }} }} }} }} }}"#
    );
    std::fs::write(home.join("models.json"), models).expect("写 models.json");
    let cfg = home.join("config.json");
    let mut doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&cfg).expect("read config")).expect("parse");
    doc["approval"] = serde_json::json!({ "mode": "ask", "answerTimeoutMs": 30000 });
    // provider 指向 mock（init 模板的 defaultProvider=openai 在测试环境无对应
    // models.json 条目 ⇒ provider 解析失败 ⇒ run 立刻 failed ⇒ 审批问询永不产生）。
    doc["defaultProvider"] = serde_json::json!("mock");
    doc["defaultModel"] = serde_json::json!("m");
    std::fs::write(&cfg, serde_json::to_string(&doc).expect("serialize")).expect("write config");

    // RAII 守卫：panic 路径也会 kill+wait（ADR-213）。
    let mut guard = DaemonGuard::new(
        bin()
            .args(["runtime", "start"])
            .env("SOXBOT_HOME", home)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn runtime start 失败"),
        home.join("runtime.sock"),
    );
    let socket = home.join("runtime.sock");
    for _ in 0..100 {
        if socket.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(socket.exists(), "daemon 未在 10s 内 bind socket");

    let mut watch =
        soxbot_cli::attach::AttachWatch::enter(&socket).expect("AttachWatch::enter 应成功");
    let mut client = soxbot_cli::attach::AttachClient::connect(&socket).expect("第二连接应成功");
    let sid = client
        .session_create("approval-e2e")
        .expect("session.create 应承接");

    // run 发起：mock provider 回 bash tool_call ⇒ ask 策略 ⇒ 审批问询真挂起。
    let run_handle = std::thread::spawn(move || client.run(&sid, "执行文件写入探针"));

    // AC-4 前半：30s 内收到结构化 Approval 事件（drain 分流）。
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut approval_id = None;
    while std::time::Instant::now() < deadline {
        match watch.drain() {
            Ok(events) => {
                for ev in &events {
                    if let soxbot_cli::attach::WatchEvent::Approval {
                        approval_id: id, ..
                    } = ev
                    {
                        approval_id = Some(id.clone());
                    }
                }
                if approval_id.is_some() {
                    break;
                }
            }
            Err(e) => panic!("审批问询等待中不应断线：{e}"),
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let aid = approval_id.expect("30s 内应收到 ApprovalRequested（AC-4 下行）");

    // AC-4 后半：deny 回流 → daemon 执行核消费 verdict（工具被拒）→ run 继续
    // （mock canned 流固定回 bash tool_call ⇒ 第二次问询 = verdict 生效的直接证据），
    // 或 run 自然收尾。**不悬挂**是 AC-4 的核心断言。
    watch
        .answer(&aid, soxbot_protocol::v1::ApprovalDecision::Deny)
        .expect("answer 上行应成功");
    // 第二次问询或 run 终态——二者任一出现即 verdict 生效（拒绝语义不吞、不悬挂）。
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut verdict_effective = false;
    while std::time::Instant::now() < deadline {
        match watch.drain() {
            Ok(events) => {
                // 第二次问询 ⇒ 执行核已消费第一次的 Deny verdict 并继续 run。
                verdict_effective = verdict_effective
                    || events
                        .iter()
                        .any(|ev| matches!(ev, soxbot_cli::attach::WatchEvent::Approval { .. }));
                if verdict_effective {
                    break;
                }
            }
            // 断线 = run 已收尾（daemon 停止广播）——同样是非悬挂证据。
            Err(_) => {
                verdict_effective = true;
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(
        verdict_effective,
        "deny verdict 应被执行核消费（第二次问询或 run 收尾，不悬挂）"
    );
    // 先收 daemon 再 join：canned 流恒回 bash tool_call + run 发起方 stdin EOF
    // 自动 deny ⇒ run 是"请求→拒绝→再请求"的活环（本测试刻意形态），
    // 不先断 provider 则 join 永不返回。daemon 死 ⇒ run 以连接错误诚实收尾。
    guard.shutdown();
    let _ = run_handle.join();
}

// ══════════════════ backlog-model-auto-toggle S5：`--model auto` 旗标 ══════════════════

/// `--init` 生成一份带 decision 段的 config（齐备：model + low），返回 tmpdir。
///
/// 齐备判据 = `decision.model` 与 `decision.low` 都非空（`Config::decision_ready`）。
fn init_home_with_decision(enabled: bool) -> tempfile::TempDir {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let init = bin()
        .arg("--init")
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("init 失败");
    assert!(init.status.success(), "init 应成功：{init:?}");
    let cfg = tmp.path().join("config.json");
    let mut doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&cfg).expect("读 config")).expect("parse");
    doc["decision"] = serde_json::json!({
        "model": "jingyuan/jev-latest",
        "low": "jingyuan/glm-4.7",
        "enabled": enabled
    });
    std::fs::write(&cfg, serde_json::to_string_pretty(&doc).expect("serialize"))
        .expect("写 config");
    tmp
}

/// **TC-MAT-5-1**：`--model auto`（decision 齐备）⇒ 启动后 `decision.enabled=true`、
/// `defaultModel` 未改。
///
/// 用 `-p` 面验证（它是 `--model auto` 的消费点之一，且不触网：装配前置失败即可
/// 观察落盘结果——本测试不关心 run 是否成功，只关心旗标是否把 config 写对了）。
#[test]
fn mat_5_1_model_auto_flag_enables_routing_and_keeps_default_model() {
    let tmp = init_home_with_decision(false);
    let before = std::fs::read_to_string(tmp.path().join("config.json")).expect("读");
    let default_model_before: serde_json::Value =
        serde_json::from_str::<serde_json::Value>(&before).expect("parse")["defaultModel"].clone();

    let output = bin()
        .args(["-p", "目标", "--model", "auto"])
        .env("SOXBOT_HOME", tmp.path())
        .env_remove("OPENAI_API_KEY")
        .output()
        .expect("运行 soxbot -p --model auto 失败");
    // 不关心 run 的成败（无凭据 ⇒ 前置失败 exit 1 属正常），只关心 config 落盘。
    let after = std::fs::read_to_string(tmp.path().join("config.json")).expect("读");
    let doc: serde_json::Value = serde_json::from_str(&after).expect("parse");
    assert_eq!(
        doc["decision"]["enabled"],
        true,
        "decision.enabled 必须被翻成 true：{after}\nstderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        doc["defaultModel"], default_model_before,
        "auto 不是模型名：defaultModel 不得被改写：{after}"
    );
}

/// **TC-MAT-5-2**：`--model auto`（decision 缺段 / 不齐备）⇒ exit 2 +
/// `ErrModelAutoNeedsDecision`（指名缺失项）。
#[test]
fn mat_5_2_model_auto_flag_without_decision_exits_2() {
    // ① 缺 decision 段（--init 模板本身无 decision 段）。
    let tmp = tempfile::tempdir().expect("tmpdir");
    let init = bin()
        .arg("--init")
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("init 失败");
    assert!(init.status.success(), "{init:?}");
    let cfg = tmp.path().join("config.json");
    let before = std::fs::read_to_string(&cfg).expect("读");
    assert!(
        !before.contains("\"decision\""),
        "前置：模板无 decision 段：{before}"
    );
    let output = bin()
        .args(["-p", "目标", "--model", "auto"])
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("运行失败");
    assert_eq!(output.status.code(), Some(2), "未齐备应 exit 2：{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("--model auto 不可用"), "{stderr}");
    assert!(stderr.contains("缺少 decision（"), "应指名缺失项：{stderr}");
    assert_eq!(
        std::fs::read_to_string(&cfg).expect("读"),
        before,
        "拒绝时不得改盘"
    );

    // ② 有 decision 但缺 low（enabled=false 时 validate 跳过 —— 仍按未齐备拒绝）。
    let tmp = init_home_with_decision(false);
    let cfg = tmp.path().join("config.json");
    let mut doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&cfg).expect("读")).expect("parse");
    doc["decision"]["low"] = serde_json::json!("  ");
    std::fs::write(&cfg, serde_json::to_string_pretty(&doc).expect("ser")).expect("写");
    let before = std::fs::read_to_string(&cfg).expect("读");
    let output = bin()
        .args(["-p", "目标", "--model", "auto"])
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("运行失败");
    assert_eq!(
        output.status.code(),
        Some(2),
        "缺 low 应 exit 2：{output:?}"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("decision.low"),
        "应指名 decision.low：{stderr}"
    );
    assert_eq!(
        std::fs::read_to_string(&cfg).expect("读"),
        before,
        "拒绝时不得改盘"
    );
}

/// 首次运行自检的**非交互**回归：缺 `config.json` 且 stdin/stderr 非 TTY ⇒
/// **不询问、不写盘**，仍由 `Config::load` fail-closed 报错（既有契约逐字不变）。
///
/// 这条锁住 0.11.1 新增的交互提示不会污染脚本/CI：`Command::output()` 的 stdin 是
/// null（非 TTY）⇒ `ensure_initialized` 直接返回，`~/.soxbot/` 必须保持空。
#[test]
fn first_run_noninteractive_stays_fail_loud_and_writes_nothing() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    let out = bin()
        .args(["-p", "hello"])
        .env("SOXBOT_HOME", tmp.path())
        .output()
        .expect("运行 soxbot -p 失败");
    assert_eq!(out.status.code(), Some(1), "缺配置应退出 1：{out:?}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("config.json"),
        "应走 Config::load 的 fail-loud 契约：{stdout}"
    );
    assert!(
        !tmp.path().join("config.json").exists(),
        "非交互环境不得写盘（config.json 不应被创建）"
    );
    assert!(
        !tmp.path().join("models.json").exists(),
        "非交互环境不得写盘（models.json 不应被创建）"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !stderr.contains("[y/N]"),
        "非交互环境不得出现询问提示：{stderr}"
    );
}

/// **S4 验收①（`-p` 面）**：`-p` 必须走 runtime 的**三面共用**守护入口
/// （`soxbot_runtime::guardian_run::run_with_guardian`），不得直调 `run_once*`。
///
/// 此前 `-p` 直调 `run_once`：没有看门狗（卡住不判死）、没有账本续跑。
/// 断言形态 = 源码结构断言（同 S2/S3 的 ADR-087 双向守卫）——`include_str!` 取
/// 生产源码，截掉测试段后断言。
#[test]
fn s4_print_face_uses_the_shared_guardian_entry() {
    let full = include_str!("../src/main.rs");
    let prod = match full.rfind("\n#[cfg(test)]") {
        Some(i) => &full[..i],
        None => full,
    };
    let flat: String = prod.chars().filter(|c| !c.is_whitespace()).collect();
    assert!(
        flat.contains("guardian_run::run_with_guardian("),
        "`-p` 必须走三面共用的守护入口（否则卡住不判死、Error 不续跑）"
    );
    assert!(
        flat.contains("resolved_idle_timeout_secs()"),
        "看门狗阈值必须从配置折算（单一真源 run.idleTimeoutSecs）"
    );
    assert!(
        flat.contains("resolved_max_wall_secs()"),
        "墙钟预算必须从配置折算（run.maxWallSecs）"
    );
}
