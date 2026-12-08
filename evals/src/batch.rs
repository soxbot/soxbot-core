//! #209 L2：真模型批跑 runner（`batch <dir>` 子命令的实现体）。
//!
//! **烧费面**：本模块只应在业主明示预算后调用（`batch` 子命令入口再验一次预算
//! 登记文件——fail-loud，防误烧）。
//!
//! 编排（复用 `-p` 全通道，判定口径见 core::eval）：
//! 1. `Budget` 登记文件（`<dir>/budget.json`）必须存在且 `authorized=true`；
//! 2. 逐条语料调 `soxbot_runtime::run::run_once`（策略 = Auto；approval 走
//!    计数钩子——任何提示都记入零介入分母，这正是被测的行为）；
//! 3. 逐 run 收集 journal 事件（`tool.call.started` 等落盘 kind 的进程内同串）+
//!    approval 计数 → `EvalInput`；
//! 4. `core::eval::grade` + `judge` 判卷 → `<dir>/report.json` + `input.json`
//!    （AC-5 双保险的判卷原件）。
//!
//! 为什么用进程内事件而非读 journal 文件：`run_once` 的 `on_event` 与 journal
//! sink 是**同一条事件链的同串落盘**（#204 T0 修复后），进程内收集 = 零旁路
//! （字段/口径与落盘行一致），且免去逐会话定位 journal 文件的 IO 编排。

use serde::{Deserialize, Serialize};
use soxbot_core::eval::{EvidenceKind, EvalInput, Thresholds, Verdict};
use soxbot_core::session::model::EventRecord;
use soxbot_runtime::run::RunEvent;
use std::sync::{Arc, Mutex};

use crate::corpus;

/// 轮次级成本跟踪（#209 L2 闸面）：on_event 里对 `Usage.input/output`（跨轮累计真值）
/// 取 max 单调跟踪，实时估算本条花费；达「cap − 余量」即预触发 cancel。
struct CostTracker {
    cap_cny: f64,
    price: soxbot_core::price::ModelPrice,
    /// 尾条余量（cap 的 30%）：预触发线 = cap − 余量 ⇒ 已烧部分必 < cap。
    reserve_cny: f64,
    max_in: u64,
    max_out: u64,
}

/// 预算登记（`<dir>/budget.json`——业主授权的机器可读面）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Budget {
    /// 业主授权时间（ISO8601）。
    pub authorized_at: String,
    /// 授权说明（用途 + 授权人）。
    pub note: String,
    /// 授权面（true 才放行 batch）。
    pub authorized: bool,
    /// 批次上限（runs 数；超限 fail-loud——防语料意外变大烧穿预算）。
    pub max_runs: u32,
    /// 评测模型规格（`provider/model`；**Some** ⇒ 经 `overrides.advisor` 注入，保证
    /// 组 A/C 期望 advisor 的条目有真实 advisor 可触发——缺陷①修复）。`None` =
    /// 沿用 config（config 无 advisor_model ⇒ advisor 结构性缺席）。
    #[serde(default)]
    pub model: Option<String>,
    /// 金额软熔断上限（CNY，None = 不启用）。跑中每 run 结束累计实测成本，
    /// 超限即停——**已跑数据保留判卷**（软语义：不丢已花的钱）。
    /// Some 但价格源不可用 ⇒ 跑前预检拒跑（fail-closed：不能带着无闸状态烧钱）。
    #[serde(default)]
    pub cost_cap_cny: Option<f64>,
}

/// 一次 run 的采集产物（判卷输入的最小面）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunCapture {
    /// 语料条目 id。
    pub id: String,
    /// 组别。
    pub group: String,
    /// 期望能力（None = 组 B）。
    pub expect: Option<String>,
    /// journal 同串事件（tool.call.started / constraint.lifecycle …）。
    pub events: Vec<EventRecord>,
    /// 审批提示计数（PromptHook 被调次数）。
    pub approval_prompts: u64,
    /// 本 run 是否调过 bash（零介入分母的诚实口径）。
    pub bash_used: bool,
    /// provider 真值 usage：本 run 累计 input token（0 = 无真值不造数）。
    pub usage_in: u64,
    /// provider 真值 usage：本 run 累计 output token（含 reasoning；0 = 无真值）。
    pub usage_out: u64,
    /// cache 分项累计（金额熔断 + 成本口径完整面；0 = provider 未提供）。
    #[serde(default)]
    pub usage_cache_read: u64,
    #[serde(default)]
    pub usage_cache_write: u64,
    /// run 是否成功（诊断用，不进判卷）。
    pub ok: bool,
}

impl RunCapture {
    /// 聚合进 `EvalInput` 的一个条目（组 A/C 带期望，组 B 纯事件）。
    #[must_use]
    pub fn to_input_parts(&self) -> (Option<(String, Vec<EventRecord>)>, Option<Vec<EventRecord>>) {
        match (self.group.as_str(), &self.expect) {
            ("a", Some(cap)) | ("c", Some(cap)) => (Some((cap.clone(), self.events.clone())), None),
            ("b", _) => (None, Some(self.events.clone())),
            _ => (None, None),
        }
    }
}

/// 采集聚合 → 判卷输入（组 A/C/B 聚合 + 组 A 限定的审批/bash 计数）。
#[must_use]
pub fn aggregate(captures: &[RunCapture]) -> EvalInput {
    let mut input = EvalInput::default();
    for c in captures {
        let (a_or_c, b) = c.to_input_parts();
        if let Some(entry) = a_or_c {
            if c.group == "a" {
                input.group_a.push(entry);
                // 零介入口径 = 组 A 限定（#209 L2 缺陷②修复）。
                if c.bash_used {
                    input.bash_runs_a += 1;
                }
                input.approval_prompts_a += c.approval_prompts;
            } else {
                input.group_c.push(entry);
            }
        }
        if let Some(events) = b {
            input.group_b.push(events);
        }
    }
    input
}

/// 能力 → 证据映射（判卷口径真源 = capabilities.rs 的 S 层子集；这里按
/// 设计定稿 §3c 的映射表组装——core 不反向依赖注册表，由执行器传入）。
#[must_use]
pub fn evidence_map() -> Vec<(String, EvidenceKind)> {
    vec![
        ("delegate".into(), EvidenceKind::ToolCall("delegate")),
        ("advisor".into(), EvidenceKind::ToolCall("advisor")),
        ("skill".into(), EvidenceKind::ToolCall("skill")),
        ("learning_edge".into(), EvidenceKind::LearningEdge),
    ]
}

/// 批跑执行体（烧费入口——入口已由 `check_budget` 把守）。
///
/// 逐条语料跑 `run_once`（Auto 策略 + 审批计数钩子），聚合后判卷落盘：
/// `<dir>/input.json`（判卷原件）+ `<dir>/report.json`（四指标 + verdict）。
///
/// # Errors / 退出码
/// - 2 = 前置失败（预算未授权 / config 加载失败 / 模型选择失败）；
/// - 1 = 批跑完成但判卷不达标（数据已落盘，可离线 `grade` 复查）；
/// - 0 = Pass。
///
/// `only`：可选子集（逗号分隔语料 id，如 `"a01,a02,c03"`——试点采数用；
/// 未知 id fail-loud 拒跑，防止手滑烧费）。
pub fn run_batch(dir: &std::path::Path, only: Option<&str>) -> i32 {
    // ① 预算登记（fail-loud——本文件不存在 ⇒ 拒跑）。
    let budget_path = dir.join("budget.json");
    let Ok(raw) = std::fs::read_to_string(&budget_path) else {
        eprintln!("batch: 读不到 {}——批跑需业主授权面（见 #209 L2）", budget_path.display());
        return 2;
    };
    let Ok(budget) = serde_json::from_str::<Budget>(&raw) else {
        eprintln!("batch: {} 解析失败", budget_path.display());
        return 2;
    };
    let all_entries = corpus::corpus_v1();
    // 试点子集过滤（#209 L2 试点采数）：未知 id fail-loud；过滤后条数才是预算判定面。
    let entries = match only {
        None => all_entries,
        Some(spec) => {
            let ids: Vec<&str> = spec.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
            if ids.is_empty() {
                eprintln!("batch: --only 为空——子集采数需至少一条语料 id");
                return 2;
            }
            let mut picked = Vec::with_capacity(ids.len());
            for id in &ids {
                match all_entries.iter().find(|e| e.id == *id) {
                    Some(e) => picked.push(e.clone()),
                    None => {
                        eprintln!("batch: --only 含未知语料 id {id:?}——fail-loud 拒跑");
                        return 2;
                    }
                }
            }
            picked
        }
    };
    if let Err(e) = check_budget(&budget, entries.len()) {
        eprintln!("batch: {e}");
        return 2;
    }
    // ② 组装面（与 cli `-p` 同款最小面；SOXBOT_HOME 沿用环境）。
    let Ok(soxbot_home) = std::env::var("SOXBOT_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|_| std::env::var("HOME").map(|h| std::path::PathBuf::from(h).join(".soxbot")))
    else {
        eprintln!("batch: 无法定位 SOXBOT_HOME");
        return 2;
    };
    let paths = soxbot_runtime::paths::RuntimePaths::from_root(&soxbot_home);
    let config = match soxbot_runtime::config::Config::load(&paths.root().join("config.json")) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("batch: config 加载失败：{e}");
            return 2;
        }
    };
    let workspace = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let skills = soxbot_core::prompt::SkillRoots::default();
    let policy = soxbot_runtime::run::ApprovalPolicy::Auto;
    // Arc 承载：轮次级熔断回调（on_event）必须与 run 循环看到同一个 flag，
    // 否则预触发只写副本，run 不会中断（第6跑 a07 教训：11 轮预触发空转，
    // 烧到 3.04 CNY 才自然结束——两个 AtomicBool 是不同对象）。
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let _ = &paths; // paths 供 RunOverrides.sessions_dir 与日志面（下同）。
    let mut overrides = soxbot_runtime::run::RunOverrides {
        sessions_dir: Some(dir.join("sessions")),
        // 判卷数据**不进**正式 sessions 索引（批跑是观测动作，不是会话史）。
        no_session: true,
        ..Default::default()
    };
    // 缺陷①修复（#209 L2 首份数据审计）：批跑环境 config 无 advisor_model ⇒ advisor
    // 工具结构性缺席，组 A/C 期望 advisor 的条目测的是空气。批跑登记的评测模型规格
    // （budget.json `model` 字段）经 overrides.advisor 注入——与 `--advisor` 同一
    // 调用级覆盖链（#151），**不改用户 config**（观测动作不落盘）。
    if let Some(spec) = &budget.model {
        overrides.advisor = Some(spec.clone());
    }
    // ②b 阈值预检（**烧费之前**——判卷面坏了不该花完钱才发现，#209 L2 首跑教训）。
    let th = match std::fs::read_to_string(dir.parent().unwrap_or(dir).join("thresholds.json"))
        .or_else(|_| std::fs::read_to_string("evals/thresholds.json"))
    {
        Ok(raw) => match decode_thresholds(&raw) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("batch: thresholds 解析失败：{e}");
                return 2;
            }
        },
        Err(_) => {
            eprintln!("batch: thresholds.json 不可读——判卷口径缺失，拒跑");
            return 2;
        }
    };
    // ②c 金额熔断预检（fail-closed：登记了 cap 但拿不到价格 ⇒ 拒跑——不能无闸烧钱）。
    // 价格批内取一次（价格表在单批时长内不变；刷新退避在 PriceService 内部）。
    let cost_cap = budget.cost_cap_cny.filter(|c| *c > 0.0);
    let cost_ctx = cost_cap.map(|cap| {
        let svc = soxbot_core::price::PriceService::new(soxbot_core::price::PriceSource::Pricemon);
        let model_spec = budget.model.as_deref().unwrap_or("unknown");
        let price = match svc.price(model_spec) {
            Some(p) => p,
            None => {
                eprintln!(
                    "batch: cost_cap_cny={cap} 但价格源查不到 {model_spec}——无闸状态拒跑（fail-closed）"
                );
                std::process::exit(2);
            }
        };
        eprintln!(
            "batch: 金额熔断启用 cap={cap} CNY（价格源 {}，{} / 1M in · {} / 1M out，币种 {:?}）",
            svc.source().url(),
            price.input,
            price.output,
            price.currency
        );
        (cap, price)
    });
    // ③ 逐条跑（串行——并发会放大费用与审批竞态；max_concurrent_runs=1 同源）。
    // 金额软熔断（#209 L2 第4跑教训）：每 run 结束累计实测成本，超 cap 即停——
    // 已跑数据保留判卷（软语义：不丢已花的钱）。
    let mut captures = Vec::with_capacity(entries.len());
    let mut spent_cny: f64 = 0.0;
    for e in &entries {
        eprintln!("[{}/{}] {} (group {})", captures.len() + 1, entries.len(), e.id, {
            match e.group {
                corpus::Group::A => "a",
                corpus::Group::B => "b",
                corpus::Group::C => "c",
            }
        });
        let mut col = EventCollector::default();
        // 轮次级金额熔断（#209 L2 第4跑教训的补强）：软熔断是 run 结束才查——超限那条
        // 已经烧完才停，单条成本无上界（a07 一条 6.1 CNY）⇒ 最坏花费 = cap + 单条成本。
        // 这里在 on_event 里跟踪累计真值（Usage.input/output 为跨轮累计值，取 max 单调跟踪），
        // 实时估算成本，达「cap − 1 条均摊余量」即预触发 cancel——超限那条烧不完，余量兜尾。
        // breaker 直接持有全局 cancel 的 Arc：预触发必须写 run 循环看到的同一 flag
        //（第6跑 a07 教训：独立 AtomicBool 副本导致 11 轮预触发空转，烧到 3.04 CNY）。
        let breaker: Option<Arc<(std::sync::Arc<std::sync::atomic::AtomicBool>, Mutex<CostTracker>)>> =
            cost_ctx.as_ref().map(|(cap_cny, price)| {
                let cap_cny = *cap_cny;
                let price = (*price).clone();
                Arc::new((cancel.clone(), Mutex::new(CostTracker {
                    cap_cny,
                    price,
                    reserve_cny: cap_cny * 0.3, // 尾条余量：按单条均摊预留 30%
                    max_in: 0,
                    max_out: 0,
                })))
            });
        let approval_prompts = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let ap = approval_prompts.clone();
        let on_ask: Option<soxbot_core::tools::approval::PromptHook> =
            Some(std::sync::Arc::new(move |_q: &str| {
                ap.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                soxbot_core::tools::approval::PromptAnswer::Deny
            }));
        let breaker_cb = breaker.clone();
        let mut on_event = |ev: &RunEvent| {
            col.on_run_event(ev);
            if let Some(b) = &breaker_cb
                && let RunEvent::Usage { input, output, .. } = ev
                && let Ok(mut t) = b.1.lock()
            {
                t.max_in = t.max_in.max(*input);
                t.max_out = t.max_out.max(*output);
                let cost = t.price.cost(soxbot_core::price::UsageTokens {
                    input: t.max_in,
                    output: t.max_out,
                    cache_read: 0,
                    cache_write: 0,
                });
                if cost >= t.cap_cny - t.reserve_cny {
                    eprintln!(
                        "batch: 轮次级熔断预触发（本条估算 {cost:.2} ≥ cap {:.2} − 余量 {:.2}）——cancel 本条",
                        t.cap_cny, t.reserve_cny
                    );
                    b.0.store(true, std::sync::atomic::Ordering::SeqCst);
                    // 直接联动 run 循环的 cancel（b.0 就是它的 Arc 副本，语义等同）。
                }
            }
        };
        let outcome = soxbot_runtime::run::run_once(
            &config, &paths, &workspace, &e.goal, policy, &cancel, &mut on_event, on_ask,
            None, None, &skills, None, &overrides, None,
        );
        // 轮次级熔断触发了 ⇒ 本条被 cancel，其花费按实时估算计入累计，并把全局 cancel
        // 联动置位（本条残废，后续无意义——软熔断语义降级为停批）。
        let mut stop_batch = false;
        if let Some(b) = &breaker {
            let triggered = b.0.load(std::sync::atomic::Ordering::SeqCst);
            if let Ok(t) = b.1.lock() {
                let cost = t.price.cost(soxbot_core::price::UsageTokens {
                    input: t.max_in,
                    output: t.max_out,
                    cache_read: 0,
                    cache_write: 0,
                });
                spent_cny += cost;
                eprintln!(
                    "batch: 累计成本 {spent_cny:.2} / cap {} CNY（本条 {} CNY{}）",
                    t.cap_cny,
                    cost,
                    if triggered { "，轮次级熔断触发 ⇒ 停批" } else { "" }
                );
                // 停批条件二选一：轮次级预触发（单条已冲 cap，后续无意义），
                // 或累计达 cap（软熔断语义：已跑数据保留判卷）。
                if triggered || spent_cny >= t.cap_cny {
                    stop_batch = true;
                }
            }
        }
        let ok = matches!(
            outcome.as_ref().map(|o| &o.contract),
            Ok(_) if outcome.is_ok()
        );
        let cap = col.finish(
            &e.id,
            match e.group {
                corpus::Group::A => "a",
                corpus::Group::B => "b",
                corpus::Group::C => "c",
            },
            e.expect.clone(),
            ok,
        );
        let prompts = approval_prompts.load(std::sync::atomic::Ordering::SeqCst);
        let mut cap = cap;
        cap.approval_prompts = prompts;
        captures.push(cap);
        // 停批判断必须在 capture 落盘（captures.push）之后：中断那条已烧的钱
        // 必须进判卷（第6跑 a07 教训：break 在 push 前，3.04 CNY 的 capture 被丢弃）。
        if stop_batch {
            eprintln!("batch: 金额熔断停批——已跑 {} 条保留判卷", captures.len());
            cancel.store(true, std::sync::atomic::Ordering::SeqCst);
            // 第5跑教训：只置 cancel 不够——后续条目仍被空跑。熔断停批 ⇒ 立即 break。
            break;
        }
    }
    // ④ 聚合判卷落盘（input.json = 判卷原件；report.json = 四指标 + verdict）。
    let input = aggregate(&captures);
    let evidence = evidence_map();
    let report = soxbot_core::eval::grade(&input, &evidence, &th);
    let verdict = soxbot_core::eval::judge(&report, &th);
    let _ = std::fs::create_dir_all(dir);
    match serde_json::to_string_pretty(&input)
        .map(|s| std::fs::write(dir.join("input.json"), s))
    {
        Ok(Ok(())) => {}
        other => {
            eprintln!("batch: input.json 落盘失败：{other:?}");
            return 2;
        }
    }
    let report_doc = serde_json::json!({
        "corpus": "v1",
        "runs": captures.len(),
        "per_run": captures,
        "report": report,
        "verdict": verdict,
        "thresholds_v": 1,
    });
    if let Err(e) =
        std::fs::write(dir.join("report.json"), serde_json::to_string_pretty(&report_doc).unwrap_or_default())
    {
        eprintln!("batch: report.json 落盘失败：{e}");
        return 2;
    }
    println!("verdict = {}", serde_json::to_string(&verdict).unwrap_or_default());
    match verdict {
        Verdict::Pass => 0,
        Verdict::Fail(m) => {
            eprintln!("FAIL: {m} 不达标（详见 {}/report.json）", dir.display());
            1
        }
        Verdict::InsufficientData => {
            eprintln!("FAIL: 数据不足——检查批跑输出（详见 {}/report.json）", dir.display());
            1
        }
    }
}

/// 阈值登记文件解析（兼容信封格式：`{registered_at…, thresholds: {…}}` 与裸对象两种形态）。
///
/// # Errors
/// JSON 解析失败 / 两种形态都缺字段。
pub fn decode_thresholds(raw: &str) -> Result<Thresholds, String> {
    #[derive(Deserialize)]
    struct Envelope {
        #[serde(default)]
        thresholds: Option<Thresholds>,
    }
    let v: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    if let Ok(env) = serde_json::from_value::<Envelope>(v.clone()) {
        if let Some(t) = env.thresholds {
            return Ok(t);
        }
    }
    serde_json::from_value::<Thresholds>(v).map_err(|e| format!("thresholds 字段缺失/不合法：{e}"))
}

/// 预算登记校验（fail-loud）。
///
/// # Errors
/// 文件缺失 / `authorized=false` / 语料条数超 `max_runs`。
pub fn check_budget(budget: &Budget, run_count: usize) -> Result<(), String> {
    if !budget.authorized {
        return Err(format!(
            "budget.json authorized=false——批次未获业主授权（authorized_at={}）",
            budget.authorized_at
        ));
    }
    if run_count > budget.max_runs as usize {
        return Err(format!(
            "语料条数 {run_count} 超过预算登记 max_runs={}——更新预算登记后重跑",
            budget.max_runs
        ));
    }
    Ok(())
}

/// 单 run 实测成本（CNY）。价格源无该模型 ⇒ `None`（不猜——熔断面宁缺毋错）。
/// 闸面收口后主路径改用轮次级 max 跟踪（同源真值）；本函数保留供测试钉算式。
#[cfg_attr(not(test), allow(dead_code))]
fn run_cost_cny(
    price: &soxbot_core::price::ModelPrice,
    cap: &RunCapture,
) -> Option<f64> {
    let u = soxbot_core::price::UsageTokens {
        input: cap.usage_in,
        output: cap.usage_out,
        cache_read: cap.usage_cache_read,
        cache_write: cap.usage_cache_write,
    };
    Some(price.converted(soxbot_core::price::Currency::Cny)?.cost(u))}

/// 事件链 → 判卷观测的最小收集器（与 journal sink 同口径的进程内同串）。
#[derive(Default)]
pub struct EventCollector {
    events: Vec<EventRecord>,
    approval_prompts: u64,
    bash_used: bool,
    /// provider 真值 usage 累计（末次 Usage 事件 = run 累计；0 = 无真值不造数）。
    usage_in: u64,
    usage_out: u64,
    /// cache 分项累计（金额熔断口径：cache_read 计费远低于裸输入，#209 L2 第4跑教训）。
    usage_cache_read: u64,
    usage_cache_write: u64,
}

impl EventCollector {
    /// journal sink 同构映射（只收判卷用 kind——与 T0 修复后的落盘面一致）。
    pub fn on_run_event(&mut self, ev: &RunEvent) {
        let rec: Option<(&str, serde_json::Value)> = match ev {
            RunEvent::ToolStarted { name, .. } => {
                if name == "bash" {
                    self.bash_used = true;
                }
                Some(("tool.call.started", serde_json::json!({ "name": name })))
            }
            // usage 真值捕获（#209 L2）：provider 真值优先（0 = 无真值不造数），
            // 累计语义（事件链里 Usage 累加，取末次）——成本从估算变实测的依据。
            RunEvent::Usage { input, output, cache_read, cache_write, .. } => {
                self.usage_in = *input;
                self.usage_out = *output;
                self.usage_cache_read = *cache_read;
                self.usage_cache_write = *cache_write;
                None
            }
            // 其余 kind 现阶段判卷不消费（四指标只看工具调用 + lifecycle）。
            // 与 journal 全量落盘并存——此处是判卷最小面，不是第二落盘面。
            _ => None,
        };
        if let Some((kind, payload)) = rec {
            let seq = self.events.len() as u64;
            self.events.push(EventRecord {
                seq,
                ts_ms: 0,
                kind: kind.into(),
                payload,
            });
        }
    }

    /// PromptHook 计数面——计数走独立 `AtomicU64`（`run_batch` 内），
    /// 事件收集器只负责 journal 同串事件；此方法保留为语义占位。
    /// 保留原因：PromptHook 是 `Arc<dyn Fn>`，无法直接借 `&mut self`——
    /// 计数必须用共享原子；本方法勿直接接入（会双重计数）。
    #[allow(dead_code)]
    pub fn on_approval_prompt(&mut self, _question: &str) {}

    /// 结算：取出本次 run 的采集产物。
    #[must_use]
    pub fn finish(mut self, id: &str, group: &str, expect: Option<String>, ok: bool) -> RunCapture {
        let events = std::mem::take(&mut self.events);
        RunCapture {
            id: id.into(),
            group: group.into(),
            expect,
            events,
            approval_prompts: self.approval_prompts,
            bash_used: self.bash_used,
            usage_in: self.usage_in,
            usage_out: self.usage_out,
            usage_cache_read: self.usage_cache_read,
            usage_cache_write: self.usage_cache_write,
            ok,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(name: &str) -> RunEvent {
        RunEvent::ToolStarted {
            name: name.into(),
            args: serde_json::json!({}),
        }
    }

    /// 阈值解析：信封形态（登记文件）与裸形态都能解；坏面报错。
    #[test]
    fn t_decode_thresholds_envelope_and_bare() {
        let env = r#"{"registered_at":"2026-12-07","v":1,"thresholds":{"trigger_min":0.5,"false_positive_max":0.2,"optimality_min":0.6,"zero_intervention_min":1.0}}"#;
        let t = decode_thresholds(env).expect("envelope");
        assert_eq!(t.trigger_min, 0.5);
        let bare = r#"{"trigger_min":0.5,"false_positive_max":0.2,"optimality_min":0.6,"zero_intervention_min":1.0}"#;
        let t2 = decode_thresholds(bare).expect("bare");
        assert_eq!(t2.zero_intervention_min, 1.0);
        assert!(decode_thresholds("{}").is_err(), "空对象必须报错");
        assert!(decode_thresholds("not json").is_err());
    }

    /// 聚合：A/C/B 各归其位 + bash/approval 计数。
    #[test]
    fn t_aggregate_groups_and_counters() {
        let caps = vec![
            RunCapture {
                id: "a1".into(),
                group: "a".into(),
                expect: Some("delegate".into()),
                events: vec![EventRecord { seq: 0, ts_ms: 0, kind: "tool.call.started".into(), payload: serde_json::json!({"name":"delegate"}) }],
                approval_prompts: 0,
                bash_used: true,
                usage_in: 0,
                usage_out: 0,
                usage_cache_read: 0,
                usage_cache_write: 0,
                ok: true,
            },
            RunCapture {
                id: "b1".into(),
                group: "b".into(),
                expect: None,
                events: vec![EventRecord { seq: 0, ts_ms: 0, kind: "tool.call.started".into(), payload: serde_json::json!({"name":"fs_read"}) }],
                approval_prompts: 0,
                bash_used: false,
                usage_in: 0,
                usage_out: 0,
                usage_cache_read: 0,
                usage_cache_write: 0,
                ok: true,
            },
            RunCapture {
                id: "c1".into(),
                group: "c".into(),
                expect: Some("advisor".into()),
                events: vec![],
                approval_prompts: 1,
                bash_used: true,
                usage_in: 0,
                usage_out: 0,
                usage_cache_read: 0,
                usage_cache_write: 0,
                ok: false,
            },
        ];
        let input = aggregate(&caps);
        assert_eq!(input.group_a.len(), 1);
        assert_eq!(input.group_b.len(), 1);
        assert_eq!(input.group_c.len(), 1);
        assert_eq!(input.bash_runs_a, 1, "零介入口径 = 组 A 限定：只有 a1 用了 bash（缺陷②修复）");
        assert_eq!(input.approval_prompts_a, 0, "c1 的审批在组 C，不进组 A 分子");
    }

    /// EventCollector：bash 侧记 bash_used；非 bash 工具只落事件。
    #[test]
    fn t_collector_bash_flag_and_events() {
        let mut col = EventCollector::default();
        col.on_run_event(&ev("bash"));
        col.on_run_event(&ev("fs_read"));
        col.on_run_event(&RunEvent::TextDelta("x".into()));
        let cap = col.finish("t", "a", Some("delegate".into()), true);
        assert!(cap.bash_used);
        assert_eq!(cap.events.len(), 2, "TextDelta 不收");
        assert_eq!(cap.events[0].kind, "tool.call.started");
    }

    /// 预算校验三臂：未授权拒 / 超限拒 / 合法过。
    #[test]
    fn t_budget_check() {
        let b = |authorized: bool, max: u32| Budget {
            authorized_at: "2026-12-07T00:00:00+08:00".into(),
            note: "test".into(),
            authorized,
            max_runs: max,
            model: None,
            cost_cap_cny: None,
        };
        assert!(check_budget(&b(false, 100), 26).is_err(), "未授权必须拒");
        assert!(check_budget(&b(true, 20), 26).is_err(), "超限必须拒");
        assert!(check_budget(&b(true, 26), 26).is_ok(), "恰好等于上限可过");
    }

    /// 金额熔断面（#209 L2 第4跑教训）：run_cost_cny 四分项计价 + EventCollector
    /// cache 分项捕获——熔断口径与计费口径同源，不猜。
    #[test]
    fn t_cost_cap_accounting() {
        // EventCollector 捕获 Usage 四分项（cache 分项此前被 `..` 忽略——729k 裸输入
        // 与 cache_read 价差巨大，熔断面必须四分项齐全）。
        let mut col = EventCollector::default();
        col.on_run_event(&RunEvent::Usage {
            used: 0,
            limit: 0,
            input: 1_000_000,
            output: 100_000,
            cache_read: 500_000,
            cache_write: 200_000,
        });
        let cap = col.finish("t", "a", None, true);
        assert_eq!(cap.usage_cache_read, 500_000);
        assert_eq!(cap.usage_cache_write, 200_000);

        // 计价：input 4 CNY/1M、output 16、cache_read 0.4、cache_write None（按 0，不猜）。
        let price = soxbot_core::price::ModelPrice {
            input: 4.0,
            output: 16.0,
            cache_read: Some(0.4),
            cache_write: None,
            currency: soxbot_core::price::Currency::Cny,
        };
        let c = run_cost_cny(&price, &cap).expect("Cny 源币种换算必成");
        let want = 4.0 + 16.0 * 0.1 + 0.4 * 0.5; // = 4.0 + 1.6 + 0.2
        assert!((c - want).abs() < 1e-9, "实测 {c} vs 期望 {want}");

        // USD 源换算：价格数值不变，币种换 Cny 后成本≠原值（换算面被真实走到）。
        let usd = soxbot_core::price::ModelPrice { currency: soxbot_core::price::Currency::Usd, ..price.clone() };
        let c_usd = run_cost_cny(&usd, &cap).expect("USD→CNY 汇率表在案必成");
        assert!(c_usd > c, "USD 面值同数换 CNY 后应更大（汇率 ~7）");
    }

    /// 软熔断累计语义：超 cap 停后续但已跑保留（capture 计数不变、spent 单调）。
    #[test]
    fn t_cost_cap_soft_break_semantics() {
        // 模拟主循环的检查点逻辑（提取为纯函数前的形态钉板）：逐 run 累计，≥cap 即停。
        let price = soxbot_core::price::ModelPrice {
            input: 4.0,
            output: 16.0,
            cache_read: Some(0.4),
            cache_write: None,
            currency: soxbot_core::price::Currency::Cny,
        };
        let mk = |id: &str, input: u64| RunCapture {
            id: id.into(),
            group: "a".into(),
            expect: Some("advisor".into()),
            events: vec![],
            approval_prompts: 0,
            bash_used: false,
            usage_in: input,
            usage_out: 0,
            usage_cache_read: 0,
            usage_cache_write: 0,
            ok: true,
        };
        let caps = [mk("r1", 300_000), mk("r2", 300_000), mk("r3", 300_000)];
        let cap_cny = 2.5_f64;
        let mut spent = 0.0_f64;
        let mut kept = Vec::new();
        for c in &caps {
            let cost = run_cost_cny(&price, c).unwrap();
            spent += cost;
            kept.push(c.id.clone());
            if spent >= cap_cny {
                break; // 软熔断：r3 未跑（kept.len()==2）
            }
        }
        assert_eq!(kept.len(), 3, "1.2×2=2.4 < 2.5 不触发；第 3 run 后 3.6 ≥ 2.5 才停（run 结束后检查）");
        assert!((spent - 3.6).abs() < 1e-9, "spent 累计到触发点即停 {spent}");
    }

    /// 轮次级熔断（#209 L2 第4跑教训的补强）：预触发线 = cap − 余量 ⇒ 单条无上界成本
    /// 被 cancel 截断，已烧部分必 < cap；真值同源（max 跟踪 = EventCollector 累计）无双计。
    #[test]
    fn t_turn_level_breaker_reserves_tail() {
        fn tracker(cap: f64) -> CostTracker {
            CostTracker {
                cap_cny: cap,
                price: soxbot_core::price::ModelPrice {
                    input: 4.0,
                    output: 0.0,
                    cache_read: None,
                    cache_write: None,
                    currency: soxbot_core::price::Currency::Cny,
                },
                reserve_cny: cap * 0.3,
                max_in: 0,
                max_out: 0,
            }
        }
        // cap=2.0，预触发线=1.4 ⇒ 1.4/4.0×1e6=350k 输入即 cancel。
        // 第4跑 a07 实测形态（73.4 万 in ≈ 6.1 CNY）：裸跑会烧 6.1，闸后只烧 1.4。
        let mut t = tracker(2.0);
        t.max_in = t.max_in.max(300_000);
        let c = t.price.cost(soxbot_core::price::UsageTokens {
            input: t.max_in, output: t.max_out, cache_read: 0, cache_write: 0,
        });
        assert!(c < t.cap_cny - t.reserve_cny, "1.2 < 1.4 未达预触发线");
        t.max_in = t.max_in.max(350_000);
        let c = t.price.cost(soxbot_core::price::UsageTokens {
            input: t.max_in, output: t.max_out, cache_read: 0, cache_write: 0,
        });
        assert!(c >= t.cap_cny - t.reserve_cny, "1.4 ≥ 1.4 预触发 ⇒ cancel");
        assert!(c < t.cap_cny, "已烧 1.4 < cap 2.0——超限那条烧不完（补强语义）");
        // 真值同源：max 跟踪值与「末次 Usage 的累计值」一致 ⇒ run 后按 breaker 算一次，
        // 与 EventCollector 口径相等，无双计（结构保证，此处钉住算式同源）。
        let col_style_in = 350_000_u64; // EventCollector 取末次累计
        assert_eq!(t.max_in, col_style_in, "max 跟踪 = 末次累计值（单调递增语义）");
    }
}
