//! SP5 cache-hit/成本探针（#100 后 M1b 批 C T6，Issue #101 AC-4/F8）——**真云门禁**。
//!
//! 量化目标（ADR-012 SP5）：M1b 只保前缀 byte-identical 命中缓存 ⇒ 量化
//! ①同前缀命中率 ②能力变体（工具段 **suffix 追加 vs prefix 前插**）的命中差异与 token 成本。
//!
//! 设计裁定：
//! - **非流式直调**（`stream:false` ⇒ usage 直接在响应体；M1a 流式裁定不解析 usage，
//!   探针不触碰生产 client——F8「前置探针」本义）。
//! - **断言机制层**（usage 字段在位 + 比率可计算）；命中数值**落档**（evidence 报告）。
//! - 执行：`cargo test -p soxbot-core --test sp5_cache_probe -- --ignored --nocapture`
//!   （前置：`JINGYUAN_API_KEY` 在 env；网关 gateway.jingyuan.ai/v1）。

use serde_json::{Value, json};
use std::time::Duration;

const BASE: &str = "https://gateway.jingyuan.ai/v1/chat/completions";
const MODEL: &str = "glm-5.3";

/// 稳定前缀（~8KB 确定性文本，远超常见缓存阈值；含 marker 便于识别）。
fn stable_prefix() -> String {
    let mut s = String::from("soxbot-sp5-probe v1 稳定前缀开始。\n");
    for i in 0..160 {
        s.push_str(&format!(
            "规则 {i:03}：工作区内所有文件操作必须经过沙箱校验；越界写命令在 auto 策略下提示后放行并留痕；拒绝后 agent 必须换方案或明确上报，不得静默跳过。\n"
        ));
    }
    s.push_str("soxbot-sp5-probe v1 稳定前缀结束。\n");
    s
}

/// 工具段文本（能力变体用：suffix 追加 / prefix 前插两种形态）。
fn tools_block() -> String {
    "可用工具：bash（审批闸门）/fs_edit/fs_read/fs_write/search_grep/fetch/web（外发审批）。\n"
        .repeat(8)
}

/// 非流式调用：返回（usage 对象，正文）。凭据缺失 ⇒ panic（真云门禁前置）。
fn call(messages: Value) -> (Value, String) {
    let key = std::env::var("JINGYUAN_API_KEY").expect("JINGYUAN_API_KEY 必须在 env（真云门禁）");
    let agent = ureq::config::Config::builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(120)))
        .build()
        .new_agent();
    let resp = agent
        .post(BASE)
        .header("Authorization", &format!("Bearer {key}"))
        .send_json(json!({
            "model": MODEL,
            "messages": messages,
            "max_tokens": 32,
            "stream": false,
        }))
        .expect("网关可达");
    assert!(resp.status().is_success(), "网关非 2xx：{}", resp.status());
    let body: Value = resp.into_body().read_json().expect("响应 JSON");
    let usage = body
        .get("usage")
        .cloned()
        .unwrap_or_else(|| json!({"missing": true}));
    let content = body["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or("")
        .to_string();
    (usage, content)
}

/// 从 usage 抽（prompt_tokens, cached_tokens）；缺失 ⇒ None（机制层失败面）。
fn tokens(usage: &Value) -> Option<(u64, u64)> {
    let prompt = usage.get("prompt_tokens")?.as_u64()?;
    let cached = usage
        .get("prompt_tokens_details")
        .and_then(|d| d.get("cached_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    Some((prompt, cached))
}

/// TC-C4-1（#101 AC-4/F8）：SP5 cache-hit/成本量化——真云探针落档。
#[test]
#[ignore = "真云门禁：JINGYUAN_API_KEY + 外网；-- --ignored --nocapture 显式执行"]
fn tc_c4_1_sp5_cache_hit_quantification() {
    // ── ① 同前缀：预热 + 复用（byte-identical）⇒ 命中预期 ──
    let p = stable_prefix();
    let msgs = |sys: String| {
        json!([
            {"role": "system", "content": sys},
            {"role": "user", "content": "用一句话回答：1+1=?"}
        ])
    };
    let (u_warm, _) = call(msgs(p.clone())); // 预热（写缓存）
    let (u_hit, _) = call(msgs(p.clone())); // byte-identical 复用
    // ── ② 能力变体：工具段 suffix 追加（前缀 P 仍 byte-identical ⇒ 预期部分命中）──
    let (u_suffix, _) = call(msgs(format!("{p}{}", tools_block())));
    // ── ③ 能力变体：工具段 prefix 前插（前缀从 token 0 改变 ⇒ 预期未命中）──
    let (u_prefix, _) = call(msgs(format!("{}{}", tools_block(), p)));

    let (pw, cw) = tokens(&u_warm).expect("usage.prompt_tokens 缺失——网关不计费字段（机制层失败）");
    let (ph, ch) = tokens(&u_hit).expect("usage 缺失（命中探针）");
    let (ps, cs) = tokens(&u_suffix).expect("usage 缺失（suffix 变体）");
    let (pp, cp) = tokens(&u_prefix).expect("usage 缺失（prefix 变体）");

    let hit_ratio = if ph > 0 { ch as f64 / ph as f64 } else { 0.0 };
    let suffix_ratio = if ps > 0 { cs as f64 / ps as f64 } else { 0.0 };
    let prefix_ratio = if pp > 0 { cp as f64 / pp as f64 } else { 0.0 };

    println!("\n═══ SP5 cache-hit 量化（evidence 落档用）═══");
    println!("模型 {MODEL} @ gateway.jingyuan.ai（非流式直调）");
    println!("① 预热      : prompt={pw} cached={cw}");
    println!(
        "② 同前缀复用: prompt={ph} cached={ch} ⇒ 命中率 {:.1}%",
        hit_ratio * 100.0
    );
    println!(
        "③ suffix 工具段: prompt={ps} cached={cs} ⇒ 命中率 {:.1}%",
        suffix_ratio * 100.0
    );
    println!(
        "④ prefix 工具段: prompt={pp} cached={cp} ⇒ 命中率 {:.1}%",
        prefix_ratio * 100.0
    );
    println!("═══ 设计含义：工具段/能力块应 **suffix 追加**（保前缀命中），前插即全量重算 ═══");

    // 机制层断言：字段在位且比率可计算（AC-4「可量化」）。
    assert!(ph > 0 && pp > 0, "prompt_tokens 必须在位");
    // 行为层断言（宽松——缓存行为属 provider，探针如实落档）：
    // 同前缀复用的 cached 应高于 prefix 前插变体（SP5 前提：byte-identical 才命中）。
    assert!(
        ch >= cp,
        "同前缀 cached({ch}) 应 ≥ prefix 前插 cached({cp})——SP5 前提不成立？"
    );
    let _ = cw; // 预热值仅落档
}
