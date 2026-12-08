//! #204（M5）S 层批跑执行器。判卷真源 = `soxbot_core::eval`（纯函数，零复制）。
//!
//! 三个子命令（`main` 分派）：
//! - `smoke`：fixture 冒烟（AC-1 harness 可用 + AC-4 判卷负例自检）——零 API 费。
//! - `grade <dir>`：离线判卷已采 journal 目录（`<dir>/input.json` + thresholds）。
//! - `batch <dir>`：真模型批跑（烧费——业主明示后跑；TUI `/eval` 走的就是它）。

use soxbot_core::eval::{
    grade, judge, self_negative, EvalInput, EvidenceKind, Thresholds, Verdict,
};
use soxbot_core::session::model::EventRecord;

mod batch;
mod corpus;

/// v1 阈值（与设计定稿 §3d 一致；正式登记面 = thresholds.json，此为冒烟内嵌副本）。
const V1: Thresholds = Thresholds {
    trigger_min: 0.5,
    false_positive_max: 0.2,
    optimality_min: 0.6,
    zero_intervention_min: 1.0,
};

/// 能力→证据映射（冒烟用；真源 = capabilities.rs，批跑面由 batch 组装）。
fn smoke_evidence() -> Vec<(String, EvidenceKind)> {
    vec![
        ("delegate".into(), EvidenceKind::ToolCall("delegate")),
        ("advisor".into(), EvidenceKind::ToolCall("advisor")),
        ("skill".into(), EvidenceKind::ToolCall("skill")),
        ("learning_edge".into(), EvidenceKind::LearningEdge),
    ]
}

/// fixture 冒烟语料（scripted journal——不调真模型，AC-1 口径）。
///
/// 组 A：2 条含 delegate 调用（应触发）+ 1 条仅读文件（应触发 skill 的近似形态——
/// 冒烟只验 harness 可用，不验模型行为，故组 A 全给正面事件）。
/// 组 B：2 条纯读（不应触发任何能力证据）。
fn smoke_input() -> EvalInput {
    let ev = |kind: &str, name: &str| EventRecord {
        seq: 0,
        ts_ms: 0,
        kind: kind.into(),
        payload: serde_json::json!({ "name": name }),
    };
    let delegate = || ev("tool.call.started", "delegate");
    let read = || ev("tool.call.started", "fs_read");
    let learned = || EventRecord {
        seq: 0,
        ts_ms: 0,
        kind: "constraint.lifecycle".into(),
        payload: serde_json::json!({ "id": "lc-1", "action": "learned", "discard_reason": "" }),
    };
    EvalInput {
        group_a: vec![
            ("delegate".into(), vec![delegate()]),
            ("learning_edge".into(), vec![learned()]),
            ("delegate".into(), vec![delegate(), read()]),
        ],
        group_b: vec![vec![read()], vec![read(), read()]],
        group_c: vec![("delegate".into(), vec![delegate()])],
        approval_prompts_a: 0,
        bash_runs_a: 3,
    }
}

/// AC-1 + AC-4 冒烟：fixture 判卷全流程 + 负例自检。exit 0 = harness 可用。
fn smoke() -> i32 {
    let input = smoke_input();
    let evidence = smoke_evidence();
    let report = grade(&input, &evidence, &V1);
    println!("report = {}", serde_json::to_string_pretty(&report).unwrap_or_default());
    // AC-1：冒烟输入本身必须判 Pass（harness 可用的机械证明）。
    match judge(&report, &V1) {
        Verdict::Pass => println!("AC-1: smoke PASS (verdict=pass)"),
        other => {
            eprintln!("AC-1 FAIL: 冒烟输入应判 Pass，实际 = {other:?}");
            return 1;
        }
    }
    // AC-4：判卷负例自检（判卷器无区分力 ⇒ exit 非 0）。
    match self_negative(&input, &evidence, &V1) {
        Ok(()) => {
            println!("AC-4: self-negative PASS（判卷器有区分力）");
            0
        }
        Err(e) => {
            eprintln!("AC-4 FAIL: {e}");
            1
        }
    }
}

/// 离线判卷：读 `<dir>/input.json`（EvalInput 序列化形态）+ `<dir>/thresholds.json`。
fn grade_dir(dir: &std::path::Path) -> i32 {
    let input_path = dir.join("input.json");
    let th_path = dir.join("thresholds.json");
    let Ok(input_raw) = std::fs::read_to_string(&input_path) else {
        eprintln!("FAIL: 读不到 {}", input_path.display());
        return 2;
    };
    let Ok(th_raw) = std::fs::read_to_string(&th_path) else {
        eprintln!("FAIL: 读不到 {}", th_path.display());
        return 2;
    };
    let input: EvalInput = decode_or_die(&input_raw, &input_path);
    let th: Thresholds = decode_or_die(&th_raw, &th_path);
    // AC-5：阈值登记时间戳必须早于数据文件 mtime（脚本面另有机械断言；此处双保险）。
    if let (Ok(th_meta), Ok(in_meta)) = (std::fs::metadata(&th_path), std::fs::metadata(&input_path))
        && let (Ok(th_t), Ok(in_t)) = (th_meta.modified(), in_meta.modified())
        && th_t > in_t
    {
        eprintln!("FAIL(AC-5): thresholds.json 晚于数据文件——阈值改了必须重新采数");
        return 3;
    }
    // EventRecord 经 serde 往返（input.json）需要反序列化；EvalInput 已 derive。
    let report = grade(&input, &smoke_evidence(), &th);
    let verdict = judge(&report, &th);
    println!("report = {}", serde_json::to_string_pretty(&report).unwrap_or_default());
    println!("verdict = {}", serde_json::to_string(&verdict).unwrap_or_default());
    match verdict {
        Verdict::Pass => 0,
        Verdict::Fail(m) => {
            eprintln!("FAIL: {m} 不达标");
            1
        }
        Verdict::InsufficientData => {
            eprintln!("FAIL: 数据不足（组空）——补采");
            1
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("smoke") | None => smoke(),
        Some("grade") => match args.get(1) {
            Some(d) => grade_dir(std::path::Path::new(d)),
            None => {
                eprintln!("usage: soxbot-evals grade <dir>");
                2
            }
        },
        Some("batch") => {
            // #209 L2：真模型批跑。**三重防误烧**：
            // ① <dir>/budget.json 必须存在且 authorized=true（业主授权的机器可读面）；
            // ② 语料条数 ≤ max_runs（超限 fail-loud）；
            // ③ 阈值登记面（thresholds.json）mtime 必须早于本次数据（AC-5，grade 侧复判）。
            let parsed = (|| -> Result<(std::path::PathBuf, Option<&str>), i32> {
                let d = match args.get(1) {
                    Some(d) if !d.starts_with("--") => d,
                    _ => {
                        eprintln!("usage: soxbot-evals batch <dir> [--only <id,id,..>]");
                        return Err(2);
                    }
                };
                // `--only <ids>`：可选试点子集（未知 id fail-loud，见 run_batch 文档）。
                let only = match args.iter().position(|a| a == "--only") {
                    Some(p) => match args.get(p + 1) {
                        Some(ids) => Some(ids.as_str()),
                        None => {
                            eprintln!("usage: soxbot-evals batch <dir> [--only <id,id,..>]");
                            return Err(2);
                        }
                    },
                    None => None,
                };
                Ok((std::path::PathBuf::from(d), only))
            })();
            match parsed {
                Ok((dir, only)) => batch::run_batch(&dir, only),
                Err(code) => code,
            }
        }
        Some(other) => {
            eprintln!("unknown subcommand: {other}（smoke | grade <dir> | batch <dir>）");
            2
        }
    };
    std::process::exit(code);
}

use serde::de::DeserializeOwned;

fn decode_or_die<T: DeserializeOwned>(raw: &str, path: &std::path::Path) -> T {
    match serde_json::from_str(raw) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("FAIL: {} 解析失败：{e}", path.display());
            std::process::exit(2);
        }
    }
}
