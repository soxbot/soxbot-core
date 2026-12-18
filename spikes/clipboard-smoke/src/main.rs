//! spike：D-43 剪贴板回退链真机冒烟（一次性验证，不入 workspace）。
//!
//! 验证点（生产入口 [`copy_action`]，真实 pbcopy）：
//! S1 环境快照：platform=Mac、remote=false（本机 ghostty 直连）；
//! S2 pbcopy 往返：写入含中文/emoji 的测试串 → pbpaste 读回逐字节一致
//!    （同时实证 stdin 管道修复——null stdin 会得到空剪贴板）；
//! S3 pbcopy 失败 + remote ⇒ 决策树落 OSC 52（只验序列产出；终端是否接受无法程序化验证）；
//! S4 pbcopy 失败 + 非 remote ⇒ 如实 `Failed(Generic)`（旧路径谎报 Ok(true) 的缺陷已修）。
//!
//! 注意：S2 会覆盖真实系统剪贴板。

use std::rc::Rc;
use std::time::Duration;

use soxbot_shell_tui::clipboard::{
    clear_for_test, copy_action, inject_for_test, ClipboardEnv, ClipboardResult, ClipboardRunner,
    FailReason, Platform,
};

struct Never;

impl ClipboardRunner for Never {
    fn run(&self, _: &str, _: &[&str], _: Option<&str>, _: Duration) -> Option<Vec<u8>> {
        None
    }
}

fn main() {
    let mut failed = 0usize;

    // S1 环境快照
    let env = ClipboardEnv::detect();
    println!(
        "S1 env: platform={:?} remote={} wayland={} display={} termux={} wsl={} wt={}",
        env.platform, env.remote, env.wayland, env.display, env.termux, env.is_wsl(), env.wt_session
    );
    if env.platform != Platform::Mac {
        println!("S1 FAIL: 本 spike 仅在 macOS 上跑（当前 {:?}）", env.platform);
        std::process::exit(2);
    }

    // S2 pbcopy 往返（生产路径，无注入）
    clear_for_test();
    let payload = "soxbot-smoke-D43-中文-🎉-20260207";
    let res = copy_action(payload);
    println!("S2 copy_action → {res:?}");
    let roundtrip_ok = match &res {
        ClipboardResult::Copied { osc52_seq: None } if !env.remote => true,
        ClipboardResult::Copied { osc52_seq: Some(_) } if env.remote => true,
        other => {
            println!("S2 FAIL: 意外结果 {other:?}");
            false
        }
    };
    if roundtrip_ok {
        let pasted = std::process::Command::new("pbpaste").output().expect("pbpaste");
        let got = String::from_utf8_lossy(&pasted.stdout).to_string();
        if got == payload {
            println!("S2 PASS: pbpaste 往返一致（{} 字节，stdin 管道实证）", payload.len());
        } else {
            println!("S2 FAIL: 剪贴板内容不符 got={got:?}");
            failed += 1;
        }
    } else {
        failed += 1;
    }

    // S3 模拟 pbcopy 失败 + remote ⇒ OSC 52
    let remote_env = ClipboardEnv { platform: Platform::Mac, remote: true, ..Default::default() };
    inject_for_test(remote_env, Rc::new(Never));
    match copy_action("osc52-smoke") {
        ClipboardResult::Osc52 { seq } => {
            assert!(seq.starts_with("\x1b]52;c;") && seq.ends_with('\x07'));
            println!("S3 PASS: 失败+remote 落 OSC 52（seq {} 字节）", seq.len());
        }
        other => {
            println!("S3 FAIL: {other:?}");
            failed += 1;
        }
    }

    // S4 模拟 pbcopy 失败 + 非 remote ⇒ 如实失败
    let local_env = ClipboardEnv { platform: Platform::Mac, remote: false, ..Default::default() };
    inject_for_test(local_env, Rc::new(Never));
    match copy_action("fail-smoke") {
        ClipboardResult::Failed(FailReason::Generic) => {
            println!("S4 PASS: 如实 Failed(Generic)（不再谎报已复制）");
        }
        other => {
            println!("S4 FAIL: {other:?}");
            failed += 1;
        }
    }
    clear_for_test();

    if failed == 0 {
        println!("SMOKE PASS: 4/4");
    } else {
        println!("SMOKE FAIL: {failed} 项失败");
        std::process::exit(1);
    }
}
