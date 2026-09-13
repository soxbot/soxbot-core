//! `soxbot` 可执行入口的集成测试（骨架期）。
//!
//! 覆盖 Issue #4 §4.1 的可执行入口约定：`soxbot --version` 打印占位值 `0.1.0-dev`；
//! 其余调用**不得伪装成功**（骨架期以非零退出并说明未实现）。
#![allow(dead_code)] // TODO(remove-allow): 骨架期占位豁免，M1a 收口时必须删除本属性（Issue #4 §4.5）

use std::process::Command;

/// TC-AC1-2：`soxbot --version` 退出码 0 且 stdout 为 `soxbot <占位版本>`。
#[test]
fn tc_ac1_2_binary_prints_placeholder_version() {
    // 占位版本号（Issue #4 §4.1 / §9 m8）；正式版本号机制 → M1b。
    // 版本 bump 时本断言随之更新（单一来源：Cargo.toml）。
    assert_eq!(env!("CARGO_PKG_VERSION"), "0.1.0-dev");

    let output = Command::new(env!("CARGO_BIN_EXE_soxbot"))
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

/// TC-AC1-2：骨架期未实现的调用必须 fail-closed（非零退出 + 明确提示）。
#[test]
fn tc_ac1_2_binary_fails_closed_when_not_implemented() {
    let output = Command::new(env!("CARGO_BIN_EXE_soxbot"))
        .output()
        .expect("运行 soxbot（无参数）失败");

    assert_eq!(
        output.status.code(),
        Some(2),
        "骨架期无参数调用应退出 2（不得伪装成功）"
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("尚未实现"),
        "stderr 应说明功能尚未实现"
    );
}
