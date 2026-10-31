//! Issue #170 M8 · AC-11 目标 3：`FrameDecoder::feed` 协议帧解析面 no-panic。
//!
//! 判据：≥10 分钟随机字节流零 panic。面语义：任意分片 ⇒ `FrameOutcome` 列表
//! （Ok 帧 / 非致命 Err / 致命 Err 终止），**不得 panic、不得 UB**——
//! 分片策略模拟真实传输（任意切割点），同流喂给新解码器与分片解码器 ⇒
//! 帧序列一致（AC-2 的分片不变量顺带受 fuzz 持续检验）。
//!
//! **Oracle 语义注记**（fuzz 实证后修正）：致命错误后解码器毒化，`feed` 文档明言
//! 「其后任何 feed 返回同一错误」——分片喂入的毒化重发不是新帧 ⇒ oracle 在
//! **首个致命错误处截断**再比对（调用方契约 = 见致命即关连接，重发不可达）。

#![no_main]

use libfuzzer_sys::fuzz_target;
use soxbot_protocol::frame::{FrameDecoder, FrameOutcome};

fuzz_target!(|data: &[u8]| {
    // 路径 1：整流喂入。
    let mut dec = FrameDecoder::new();
    let whole = dec.feed(data);
    let _ = dec.finish();

    // 路径 2：两段任意切割喂入（分片不变量：结果帧序列必须逐条相等）。
    let cut = if data.is_empty() { 0 } else { data.len() / 2 };
    let mut dec2 = FrameDecoder::new();
    let mut split = dec2.feed(&data[..cut]);
    split.extend(dec2.feed(&data[cut..]));
    let _ = dec2.finish();

    assert_eq!(
        upto_first_fatal(&whole),
        upto_first_fatal(&split),
        "分片不变量破：同一字节流不同切割点 ⇒ 首个致命错误前的帧序列不一致"
    );
});

/// 截断到首个致命错误（含）：毒化重发不算新帧（见模块级 oracle 注记）。
fn upto_first_fatal(outcomes: &[FrameOutcome]) -> Vec<String> {
    let mut keys = Vec::new();
    for o in outcomes {
        keys.push(format!("{o:?}"));
        if let FrameOutcome::Err(e) = o
            && e.is_fatal()
        {
            break;
        }
    }
    keys
}

