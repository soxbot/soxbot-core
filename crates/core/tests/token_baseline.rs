//! token 基线度量（agent-autonomy-loop S3；plan Q5=A「先建基线，暂不设硬阈值」）。
//!
//! 判据（backlog S3）：`perf.sh` 可跑出 token 行。本文件以**固定合成输入**算出
//! token 估算与成本，`--nocapture` 打印一行机器可解析的基线：
//!
//! ```text
//! [token] est=<u64> cost_cny=<f64> model=<id>
//! ```
//!
//! 口径复用既有实现，不另起一套：
//! - token 估算 = `provider::capability::estimate_tokens`（保守高估，contextWindow
//!   预检同款——与 agent loop 轮首上报的 `used` 同源）；
//! - 成本 = `price::ModelPrice::cost`（四分项 × 百万 token 单价，footer 成本段同款）。
//!
//! **无网络、无硬阈值**：价格用 `PriceTable` 直构（不走 `PriceService`），
//! 断言只锚定「行能产出、数可复现」，不锚定数值上界——阈值待基线积累后由业主定。
//! 真实 provider usage 的 token 基线（in/out 真值）属 L2 真云批次，不在此。

use soxbot_core::price::{Currency, ModelPrice, UsageTokens};
use soxbot_core::provider::capability::estimate_tokens;

/// 基线合成语料：中英混排 + 代码片段，覆盖 estimate_tokens 的两条计费路径
/// （`utf8_bytes/4` 与 CJK 逐字符加计）。长度固定 ⇒ 输出可复现。
const SAMPLES: &[&str] = &[
    "Review the following Rust trait and explain its safety contract in one paragraph.",
    "请审查下面这段代码的所有权语义，并指出潜在的悬垂引用风险，给出修复建议。",
    "pub trait PreStepHook { fn name(&self) -> &str; fn order(&self) -> u32; fn pre_step(&self) -> GateDecision; }",
    "fn main() { let xs: Vec<u32> = (0..100).collect(); println!(\"{}\", xs.len()); }",
    "混合 mixed 文本 text with 1234567890 digits and symbols !@#$%^&*()",
    "The quick brown fox jumps over the lazy dog. 敏捷的棕色狐狸跳过了懒狗。",
];

/// 基线模型价（pricemon 口径：百万 token 单价，CNY）。数值为合成常量，
/// 仅用于基线行可复现；不是任何真实模型的报价。
fn baseline_price() -> ModelPrice {
    ModelPrice {
        input: 8.0,
        output: 28.0,
        cache_read: Some(1.0),
        cache_write: None,
        currency: Currency::Cny,
    }
}

/// 产出基线行（纯函数：同样输入 ⇒ 同样输出；perf.sh 与单测共用）。
#[must_use]
pub fn baseline_line() -> String {
    let est = estimate_tokens(SAMPLES);
    let price = baseline_price();
    // 基线口径：合成输入全部计 input，output 记 0（无模型调用）。
    let cost = price.cost(UsageTokens {
        input: est,
        output: 0,
        cache_read: 0,
        cache_write: 0,
    });
    format!("[token] est={est} cost_cny={cost:.6} model=baseline-s3")
}

/// 基线行可产出、格式可解析、数值可复现。
///
/// `--nocapture` 下 stdout 出现 `[token]` 行即为 perf.sh 的判据；
/// `perf_guard` 以 passed 计数防呆（本文件恰 2 个用例）。
#[test]
fn token_baseline_line_is_emitted_and_reproducible() {
    let line = baseline_line();
    println!("{line}");

    assert!(line.starts_with("[token] est="), "{line}");
    assert!(line.contains("cost_cny="), "{line}");
    assert!(line.ends_with("model=baseline-s3"), "{line}");
    // 可复现：纯函数，两次调用逐字节相同。
    assert_eq!(line, baseline_line());
}

/// 成本口径锚定：`cost` 必须等于 `est × input 单价 ÷ 1e6`（output/cache 为 0）。
/// 这把「token 行里的钱」与 `ModelPrice::cost` 的定义锁在一起——价格口径变了
/// 本测试会红，防止基线行与 footer 成本段悄悄分叉。
#[test]
fn token_baseline_cost_follows_model_price() {
    let est = estimate_tokens(SAMPLES);
    let expected = est as f64 * 8.0 / 1_000_000.0;
    let line = baseline_line();
    let cost: f64 = line
        .split("cost_cny=")
        .nth(1)
        .and_then(|s| s.split(' ').next())
        .and_then(|s| s.parse().ok())
        .expect("基线行含可解析的 cost_cny");
    assert!(
        (cost - expected).abs() < 1e-6,
        "cost={cost} expected={expected}"
    );
    assert!(est > 0, "合成语料非空 ⇒ 估算 token 非零");
}

/// `PriceTable` 可离线直构（证明基线不依赖网络）：pricemon 体解析后可查回。
#[test]
fn baseline_price_table_is_offline() {
    let body = r#"{"data":[{"modelId":"baseline-s3","input":8,"output":28,"cacheRead":1,"currency":"CNY"}]}"#;
    let table = soxbot_core::price::parse_pricemon(body).expect("离线价表可解析");
    let p = table.lookup("baseline-s3").expect("登记后可查");
    assert_eq!(p.input, 8.0);
    assert_eq!(p.currency, Currency::Cny);
}
