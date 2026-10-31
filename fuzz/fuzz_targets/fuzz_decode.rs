//! Issue #170 M8 · AC-11 目标 1：`decode_input` 图像解析面 no-panic。
//!
//! 判据（issue-170 §AC-11）：≥10 分钟随机输入零 panic（crash ⇒ libFuzzer 工件 + 非零退出）。
//! 面语义：任意字节 ⇒ `Err(_)` 或 `Ok(_)`，**不得 panic**（含 UTF-8 边界 / 整数溢出 / 切片越界）。

#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // auto_resize=false ⇒ 纯解析面（降采样路径由带真实尺寸的输入另行驱动，同面同判）。
    let _ = soxbot_core::tools::decode::decode_input(data, None, false);
});
