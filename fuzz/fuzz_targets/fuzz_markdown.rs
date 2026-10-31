//! Issue #170 M8 · AC-11 目标 2：`render_markdown` no-panic。
//!
//! 判据：≥10 分钟随机输入零 panic。宽度夹取到合理域（渲染面对任意 `&str` × 宽度
//! 只允许 `String` 输出或 panic-free 错误——本面无 Err 通道 ⇒ 纯 no-panic 判据）。

#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // 文本面：UTF-8 合法性由 `from_utf8` 把关（非法字节跳过——不是 panic 面）；
    // 宽度：两字节决定，夹取 1..=256（0 宽度不在生产域，width==0 行为由单测钉死）。
    if let Ok(text) = std::str::from_utf8(data) {
        let width = 1 + (data.len() % 256);
        let _ = soxbot_shell_tui::markdown::render_markdown(text, width);
    }
});
