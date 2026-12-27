//! **Issue #167**（T1/T2/T3）：门禁脚本的可观测性与单遍化契约。
//!
//! 本文件钉住**脚本面**的机械判据（TC-OBS-1/2/4/5）。这些断言此前完全缺失——
//! `gate.sh` 吞 stderr、coverage 跑两遍测试都是「改 → 提交 → 复跑」漂移出来的
//! （Issue #167 §10 逃逸分析：脚本的 stderr 丢弃无任何断言）。

use std::process::Command;

fn script(name: &str) -> String {
    let p = format!("{}/../../scripts/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("读 {p} 失败：{e}"))
}

fn run_sh(args: &[&str]) -> (i32, String) {
    let script_dir = format!("{}/../../scripts", env!("CARGO_MANIFEST_DIR"));
    let out = Command::new("bash")
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .env("SCRIPT_DIR_OVERRIDE", &script_dir)
        .output()
        .expect("脚本执行失败");
    let code = out.status.code().unwrap_or(-1);
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    (code, text)
}

/// **TC-OBS-2**（AC-1，静态守卫）：`gate.sh` 不得再对 cargo / rustc / llvm-cov
/// 使用 `2>/dev/null` 吞掉诊断。
///
/// 事故形态：`Blocking waiting for file lock on build directory` 走 stderr，
/// 被 `2>/dev/null` 丢弃 ⇒ 卡住时「什么都没发生」（Issue #167 E3）。
#[test]
fn tc_obs_2_no_stderr_swallowed_for_build_tools() {
    let gate = script("gate.sh");
    let mut offenders: Vec<String> = Vec::new();
    for (i, line) in gate.lines().enumerate() {
        let t = line.trim_start();
        // 注释里**提到**该模式是合法的（本 Issue 的说明文字）。
        if t.starts_with('#') {
            continue;
        }
        if !line.contains("2>/dev/null") {
            continue;
        }
        // 只关心构建/覆盖率工具的诊断；`find`/`git ls-files` 之类的探测不受此约束。
        if line.contains("cargo") || line.contains("rustc") || line.contains("llvm-cov") {
            offenders.push(format!("{}:{}", i + 1, line.trim()));
        }
    }
    assert!(
        offenders.is_empty(),
        "以下行仍在吞 cargo/rustc/llvm-cov 的 stderr（#167 S1）：\n{}",
        offenders.join("\n")
    );
}

/// **TC-OBS-1**（AC-1）：stderr 必须**落日志**，且失败时打印末尾。
///
/// 断言 `gate.sh` 提供日志留痕机制（`gate_log` / `gate_log_tail`）并在 coverage
/// 的测试步骤上真正使用它。
#[test]
fn tc_obs_1_stderr_goes_to_log_and_tail_is_printed() {
    let gate = script("gate.sh");
    assert!(
        gate.contains("gate_log()") && gate.contains("gate_log_tail()"),
        "必须提供 stderr 留痕 + 末尾打印机制（#167 S1/AC-1）"
    );
    assert!(
        gate.contains("gate_log_tail \"$run_log\"") || gate.contains("gate_log_tail \"$html_log\""),
        "失败臂必须打印日志末尾（AC-1：失败时可见诊断）"
    );
    // 日志目录落在 target/（不进 git）。
    assert!(
        gate.contains("target/gate-logs"),
        "日志目录应在 target/gate-logs（可清理、不入库）"
    );
}

/// **TC-OBS-3**（AC-2，静态）：coverage **只跑一遍**全量测试。
///
/// 旧实现：`--html` 跑一遍 + 阈值判定 `--json` 再跑一遍（实测 110–115s，紧贴
/// `bash` 120s 上限）。新实现：`--no-report` 跑一遍，随后两次 `report` 复用 profdata。
#[test]
fn tc_obs_3_coverage_runs_tests_once() {
    let gate = script("gate.sh");
    // 提取 run_coverage 函数体（到下一个顶层函数定义为止）。
    let body = gate
        .split("run_coverage() {")
        .nth(1)
        .expect("run_coverage 必须存在");
    let body = body.split("\nprobe_conformance()").next().unwrap_or(body);
    // 触发「跑测试」的调用：带 --no-report 的 llvm-cov 主命令。
    // 只数**非注释**行（注释里会提到该旗标；数注释会把「提到」当成「调用」）。
    let test_runs = body
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#'))
        .filter(|l| l.contains("--no-report"))
        .count();
    assert_eq!(
        test_runs, 2,
        "run_coverage 内应恰好 2 处 `--no-report`（带/不带排除正则两臂，互斥），实际 {test_runs}"
    );
    // 不得再有「带 --json 直接跑测试」的第二次全量测试。
    assert!(
        !body.contains("--json --summary-only --ignore-filename-regex \"$regex\"")
            && !body.contains("--tests --json"),
        "coverage 不得再跑第二遍测试出数（#167 S4）：应改用 report 复用 profdata"
    );
    // 必须用 report 出数（复用同一 profdata ⇒ 口径同源）。
    assert!(
        body.matches("llvm-cov report").count() >= 2,
        "应通过 `llvm-cov report` 分别产出 JSON 与 HTML（同源 profdata）"
    );
}

/// **TC-OBS-4**（AC-3）：`run-with-timeout.sh` 语义 = 超时 exit 124。
#[test]
fn tc_obs_4_run_with_timeout_exits_124() {
    let script_dir = format!("{}/../../scripts", env!("CARGO_MANIFEST_DIR"));
    let rwt = format!("{script_dir}/run-with-timeout.sh");
    let (code, _) = run_sh(&[&rwt, "1", "sleep", "5"]);
    assert_eq!(code, 124, "超时必须 exit 124（与 GNU timeout 约定一致）");
    // 反向对照：不超时则透传被包装命令的退出码（证明判据非恒真）。
    let (code2, _) = run_sh(&[&rwt, "5", "true"]);
    assert_eq!(code2, 0, "未超时应原样透传退出码");
    let (code3, _) = run_sh(&[&rwt, "5", "sh", "-c", "exit 7"]);
    assert_eq!(code3, 7, "未超时必须透传非零退出码（不得一律归零）");
}

/// **TC-OBS-5**（AC-3，静态）：门禁命令经 `run-with-timeout.sh` 包装（不再裸跑）。
#[test]
fn tc_obs_5_gate_commands_are_timeout_wrapped() {
    let gate = script("gate.sh");
    assert!(
        gate.contains("run-with-timeout.sh"),
        "gate.sh 必须使用既有超时包装（#167 S5）"
    );
    assert!(
        gate.contains("gate_run()"),
        "应提供统一的超时包装入口 gate_run"
    );
    // coverage 的三条 cargo 命令都必须经 gate_run（不裸跑）。
    let body = gate
        .split("run_coverage() {")
        .nth(1)
        .expect("run_coverage 必须存在");
    let body = body.split("\nprobe_conformance()").next().unwrap_or(body);
    let bare: Vec<&str> = body
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#'))
        .filter(|l| l.starts_with("cargo llvm-cov") || l.starts_with("cargo test"))
        .collect();
    assert!(
        bare.is_empty(),
        "run_coverage 内不得有裸跑的 cargo 命令（应经 gate_run）：{bare:?}"
    );
    assert!(
        body.matches("gate_run ").count() >= 3,
        "coverage 的测试 + 两次 report 都应经 gate_run 包装"
    );
}

/// **TC-OBS-11**（AC-3 / S5，静态）：`release-gate.sh` 的三步外层调用
/// （gate.sh all / check-contract-compat.sh / negative-tests.sh）也必须经
/// `run-with-timeout.sh` 包装，且超时（124）与「被测命令自身失败」必须可区分。
///
/// 为何单独一条：T3 首版只改了 `gate.sh`，Issue #167 §1 S5 明确点名
/// `gate.sh` **与** `release-gate.sh` 两者。发布门跑的是三个整体脚本，各步
/// 动辄 10 分钟以上（negative 回放实测 ~18 分钟），裸跑时一旦挂住，发布门
/// 同样表现为「一直等不到结果」——与 S1 是同一失效形态。
#[test]
fn tc_obs_11_release_gate_commands_are_timeout_wrapped() {
    let rg = script("release-gate.sh");
    assert!(
        rg.contains("run-with-timeout.sh"),
        "release-gate.sh 必须使用既有超时包装（#167 S5 点名 gate.sh 与 release-gate.sh 两者）"
    );
    assert!(rg.contains("rg_run()"), "应提供统一的超时包装入口 rg_run");
    assert!(
        rg.contains("rg_is_timeout"),
        "必须有超时（124）与普通失败的区分逻辑"
    );

    // 三步都必须经 rg_run 包装，不得裸跑。
    for needle in [
        "rg_run \"${RG_TIMEOUT_GATE_ALL}\" bash \"${ROOT_DIR}/scripts/gate.sh\" all",
        "rg_run \"${RG_TIMEOUT_CONTRACT}\" bash \"${ROOT_DIR}/scripts/check-contract-compat.sh\"",
        "rg_run \"${RG_TIMEOUT_NEGATIVE}\" bash \"${ROOT_DIR}/scripts/negative-tests.sh\"",
    ] {
        assert!(
            rg.contains(needle),
            "该步必须经 rg_run 包装（不得裸跑）：{needle}"
        );
    }

    // 反向对照：不得残留裸跑的整脚本调用（`$(bash "${ROOT_DIR}/scripts/...`）。
    let bare: Vec<&str> = rg
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#'))
        .filter(|l| l.contains("$(bash \"${ROOT_DIR}/scripts/"))
        .collect();
    assert!(
        bare.is_empty(),
        "release-gate.sh 不得裸跑整脚本调用（应经 rg_run）：{bare:?}"
    );
}

/// **TC-OBS-12**（静态守卫）：coverage 必须带**插桩产物新鲜度守卫**。
///
/// 事故形态（本仓库实测）：`target/llvm-cov-target/debug/` 沉积跨源码版本的插桩二进制
/// （实测 1.7G）。`cargo llvm-cov report` 把它们纳入映射面 ⇒ 用旧源码行表映射新源码：
/// 分母按并集膨胀、改动文件可执行行翻倍、新增行全显示未覆盖。
/// 实测对照：**同一份源码** `84.31%`（旧产物在场）↔ `95.02%`（clean 后重建）。
///
/// 该症状与**真实覆盖率回归完全一致**，靠人记得手清必然复发 ⇒ 必须机械守卫。
/// 本用例钉三件事：① 判定函数存在；② `clean --workspace` 实际被调用；③ 成功路径落指纹。
#[test]
fn tc_obs_12_coverage_has_artifacts_freshness_guard() {
    let gate = script("gate.sh");
    for needle in [
        "coverage_artifacts_fresh()",
        "coverage_artifacts_stamp_path()",
        "coverage_source_sha()",
        "coverage_write_artifacts_stamp()",
    ] {
        assert!(
            gate.contains(needle),
            "缺插桩产物新鲜度守卫的组成部分：{needle}"
        );
    }

    // 判定为陈旧时必须**真正执行**清理（不是只在 printf 文案里提到）。
    // ★ 变异验证抓到的陷阱：`printf '...cargo llvm-cov clean --workspace...'` 文案里
    //   同样含该子串 ⇒ 纯 `contains` 断言在真实调用被删掉时**仍然通过**（虚设断言）。
    //   因此必须逐行判定「非注释行 + 实际作为命令调用」。
    let real_clean_invocations = gate
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#'))
        .filter(|l| !l.starts_with("printf") && !l.starts_with("echo"))
        .filter(|l| {
            l.contains("cargo llvm-cov clean --workspace")
                && ["gate_run", "bash", "cargo"]
                    .iter()
                    .any(|cmd| l.starts_with(cmd) || l.starts_with(&format!("if ! {cmd}")))
        })
        .count();
    assert!(
        real_clean_invocations >= 1,
        "判陈旧后必须真正调用 `cargo llvm-cov clean --workspace`（非仅在文案中提及），实际 {real_clean_invocations} 处"
    );

    // 成功路径必须落指纹——否则新鲜度永远判不出「一致」，每次都会重建。
    let body = gate
        .split("run_coverage() {")
        .nth(1)
        .expect("run_coverage 必须存在");
    let body = body.split("\nprobe_conformance()").next().unwrap_or(body);
    assert!(
        body.contains("coverage_write_artifacts_stamp"),
        "run_coverage 必须在插桩测试成功后写入产物指纹标记"
    );

    // 反向对照：profraw 清理**不能**被当作本守卫的替代（两者解决不同问题）。
    // #225：清理逻辑提取为 coverage_reset_profraw()（唯一构造点，主路径与 flaky 重试共用）
    //   ⇒ 钉板改为「run_coverage 真实接线 + helper 体内含真 find」。意图不变（清理必须在场、
    //   必须被调用），仍抓「清理被整体删除」的原始失效形态；非注释行判定防文案虚设断言。
    let real_reset_calls = body
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#'))
        .filter(|l| l.contains("coverage_reset_profraw"))
        .count();
    assert!(
        real_reset_calls >= 1,
        "既有的 profraw 清理必须保留（治多次运行的计数累积，与新鲜度守卫互补）：run_coverage 应真实接线 coverage_reset_profraw，实际非注释调用处 {real_reset_calls}"
    );
    let helper = gate
        .split("coverage_reset_profraw() {")
        .nth(1)
        .expect("coverage_reset_profraw 必须存在（#225 唯一构造点）");
    let helper = helper.split("\n}\n").next().unwrap_or(helper);
    assert!(
        helper.contains("-maxdepth 1") && helper.contains("*.profraw"),
        "profraw 清理 helper 体内必须含真 find（-maxdepth 1 / *.profraw），实际：{helper}"
    );
}

/// **TC-OBS-13**（行为负例）：新鲜度判定必须 fail-closed。
///
/// 三种异常状态都**必须**判「陈旧」（rc=1）——方向是「宁可多重建一次」：
/// ① 指纹标记缺失；② 标记内容非法；③ 标记与当前源码面指纹不一致。
/// 反向对照：标记与当前指纹一致 ⇒ rc=0（复用）。
#[test]
fn tc_obs_13_freshness_guard_is_fail_closed() {
    // 抽取三个函数体，在受控 ROOT_DIR 下驱动（同 negative-tests.sh 的 #170 M2 手法）。
    let gate_dir = format!("{}/../../scripts", env!("CARGO_MANIFEST_DIR"));
    let repo_root = format!("{}/../..", env!("CARGO_MANIFEST_DIR"));
    let repo_root = std::fs::canonicalize(repo_root).expect("解析仓库根");
    // 运行前先存下真实标记，用例结束时原样恢复（见末尾说明）。
    let stamp_orig_path = repo_root.join("target/llvm-cov-target/.soxbot-coverage.src.sha");
    let original_stamp = std::fs::read_to_string(&stamp_orig_path).ok();
    let fns = format!(
        "ROOT_DIR='{}'; source <(sed -n \
           '/^coverage_artifacts_stamp_path()/,/^}}/p;\
            /^coverage_source_sha()/,/^}}/p;\
            /^coverage_artifacts_fresh()/,/^}}/p' '{}/gate.sh')",
        repo_root.display(),
        gate_dir
    );
    let call = |stamp: Option<&str>| -> (i32, String) {
        let stamp_path = repo_root.join("target/llvm-cov-target/.soxbot-coverage.src.sha");
        let _ = std::fs::remove_file(&stamp_path);
        if let Some(seed) = stamp {
            if let Some(p) = stamp_path.parent() {
                let _ = std::fs::create_dir_all(p);
            }
            std::fs::write(&stamp_path, seed).expect("写入夹具标记");
        }
        let out = Command::new("bash")
            .arg("-c")
            .arg(format!("{fns}; coverage_artifacts_fresh; echo \"RC=$?\""))
            .output()
            .expect("执行判定函数失败");
        let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&out.stderr));
        let rc = out.status.code().unwrap_or(-1);
        (rc, text)
    };

    // ① 标记缺失 ⇒ 陈旧
    let (_, out) = call(None);
    assert!(
        out.contains("RC=1"),
        "标记缺失必须判陈旧（fail-closed），实际输出：{out}"
    );

    // ② 标记内容非法 ⇒ 陈旧
    let (_, out) = call(Some("not-a-sha256\n"));
    assert!(
        out.contains("RC=1") && out.contains("非法"),
        "标记内容非法必须判陈旧并点名原因，实际输出：{out}"
    );

    // ③ 指纹不一致 ⇒ 陈旧
    let (_, out) = call(Some(&format!("{}\n", "a".repeat(64))));
    assert!(
        out.contains("RC=1") && out.contains("不一致"),
        "指纹不一致必须判陈旧，实际输出：{out}"
    );

    // 反向对照：写入**当前真实指纹** ⇒ 新鲜（复用），证明判据不是恒假。
    let real = Command::new("bash")
        .arg("-c")
        .arg(format!("{fns}; coverage_source_sha; echo"))
        .output()
        .expect("取当前指纹失败");
    let real_sha = String::from_utf8_lossy(&real.stdout)
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    assert_eq!(
        real_sha.len(),
        64,
        "当前源码面指纹应为 64 位 sha256：{real_sha:?}"
    );
    let (_, out) = call(Some(&format!("{real_sha}\n")));
    assert!(
        out.contains("RC=0"),
        "指纹一致必须判新鲜（否则判据恒假、守卫退化为「每次重建」）：{out}"
    );

    // 清掉夹具，并**恢复**运行前的标记（否则本用例会把真实产物判陈旧，
    //   让后续每次 coverage 都白重建一遍 1.7G 插桩产物——测试不应制造这种副作用）。
    let stamp_final = repo_root.join("target/llvm-cov-target/.soxbot-coverage.src.sha");
    match original_stamp {
        Some(prev) => {
            let _ = std::fs::write(&stamp_final, prev);
        }
        None => {
            let _ = std::fs::remove_file(&stamp_final);
        }
    }
}
