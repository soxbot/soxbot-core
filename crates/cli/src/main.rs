//! `soxbot` 可执行入口（骨架占位）。
//!
//! 骨架期行为：`soxbot --version` 打印占位值 `0.1.0-dev`（Issue #4 §4.1）；
//! 其余调用一律以非零退出并说明"未实现"——**不伪装成功**。
#![allow(dead_code)] // TODO(remove-allow): 骨架期占位豁免，M1a 收口时必须删除本属性（Issue #4 §4.5）

use soxbot_cli::{Invocation, classify_args, version_line};

fn main() {
    match classify_args(std::env::args().skip(1)) {
        Invocation::Version => println!("{}", version_line()),
        Invocation::NotImplemented => {
            eprintln!("soxbot: 骨架占位（Issue #4 · T0a），功能尚未实现。");
            eprintln!("用法: soxbot [--version]");
            std::process::exit(2);
        }
    }
}
