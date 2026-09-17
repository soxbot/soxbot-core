//! 构建期生成 `soxbot-protocol` 的 protobuf 绑定（Issue #67 · TT-1 / ADR-005 决策 1）。
//!
//! 纪律（逐条可核）：
//! * **产物不入库**：写入 `OUT_DIR/protobuf/`（`cargo clean` 后仍可重建）。
//!   子目录名 `protobuf` 与本仓库**已登记**的覆盖率排除清单 ①（`scripts/coverage-ignore.txt` 的 `/protobuf/`）
//!   对齐 —— 生成绑定不参与 T1 的覆盖率口径，且**不新增**排除项（Issue #67 §7 / §9）。
//! * **`protoc` 是构建期硬前置**（`prost-build 0.14.4` 的实测行为）：缺失 / 不可执行 ⇒ **构建失败**，
//!   并给出安装提示（**不静默跳过**、不生成空绑定）。
//! * **不使用 `unwrap()`**：所有失败路径都给出可操作的 panic 信息。
//! * 变更检测：`.proto` 目录 / 每个文件 / `PROTOC` 环境变量任一变化 ⇒ 重新生成
//!   （否则 AC-1 的"改字段名 ⇒ hash 必变"会因增量缓存而假通过）。

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

/// 失败路径统一出口：可操作的中文 panic（**不**静默、**不**降级）。
fn fail(msg: &str) -> ! {
    panic!("soxbot-protocol build.rs：{msg}");
}

/// 仓库根（`crates/protocol` 的上两级）——IDL 位于**仓库根**的 `proto/`（Issue #67 §13）。
fn repo_root() -> PathBuf {
    let manifest_dir = match env::var_os("CARGO_MANIFEST_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => fail("环境变量 CARGO_MANIFEST_DIR 缺失（构建脚本须在 cargo 下运行）"),
    };
    manifest_dir
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| fail("无法从 CARGO_MANIFEST_DIR 推出仓库根"))
}

/// 解析 `protoc`：`PROTOC` 环境变量优先，否则走 `PATH`；**必须实测可执行且能打印版本**。
fn protoc_executable() -> PathBuf {
    match env::var_os("PROTOC") {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from("protoc"),
    }
}

/// 实测 `protoc --version`；失败即 fail（硬前置），成功返回版本串（用于证据登记）。
fn protoc_version(protoc: &Path) -> String {
    let output = match Command::new(protoc).arg("--version").output() {
        Ok(output) => output,
        // 消息刻意写长（rustfmt 不切分字符串字面量）：保证“缺失前置”的提示**可操作**且含安装命令。
        Err(err) => fail(&format!(
            "未找到可执行的 protoc（PROTOC/路径 = {}，错误 = {err}）—— protoc 是 prost-build 0.14.4 的**构建期硬前置**，缺失即构建失败（本仓库登记版本 = libprotoc 36.0）。处置：`brew install protobuf`（macOS）或用 `PROTOC=<path> cargo build -p soxbot-protocol` 指定。",
            protoc.display()
        )),
    };
    if !output.status.success() {
        fail(&format!(
            "protoc 不可用（{} --version 退出码 = {:?}）：stderr = {}",
            protoc.display(),
            output.status.code(),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let version = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if version.is_empty() {
        fail(&format!(
            "protoc 版本串为空（{} --version 无输出）——无法登记生成链前置版本",
            protoc.display()
        ));
    }
    version
}

/// 列出 `dir` 下全部 `.proto`（**排序**，保证生成顺序确定 ⇒ 产物可复现）。
fn list_protos(dir: &Path) -> Vec<PathBuf> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) => fail(&format!("无法读取 IDL 目录 {}（{err}）", dir.display())),
    };
    let mut protos: Vec<PathBuf> = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(err) => fail(&format!("遍历 IDL 目录 {} 失败（{err}）", dir.display())),
        };
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext == "proto") {
            protos.push(path);
        }
    }
    protos.sort();
    if protos.is_empty() {
        fail(&format!(
            "IDL 目录 {} 内没有任何 .proto ——拒绝生成空绑定（Issue #67 TT-1 要求 IDL 至少含 envelope）",
            dir.display()
        ));
    }
    protos
}

fn main() {
    let root = repo_root();
    let idl_dir = root.join("proto/soxbot/v1");
    let include_dir = root.join("proto");
    let protos = list_protos(&idl_dir);

    // 变更检测：目录 + 每个文件 + PROTOC（改字段名必须触发重新生成）。
    println!("cargo:rerun-if-changed={}", idl_dir.display());
    println!("cargo:rerun-if-env-changed=PROTOC");
    for proto in &protos {
        println!("cargo:rerun-if-changed={}", proto.display());
    }

    // 硬前置实测（探针 + 版本登记）。
    let protoc = protoc_executable();
    let version = protoc_version(&protoc);

    let out_dir = match env::var_os("OUT_DIR") {
        Some(dir) => PathBuf::from(dir).join("protobuf"),
        None => fail("环境变量 OUT_DIR 缺失（构建脚本须在 cargo 下运行）"),
    };
    if let Err(err) = std::fs::create_dir_all(&out_dir) {
        fail(&format!("无法创建生成目录 {}（{err}）", out_dir.display()));
    }

    let mut config = prost_build::Config::new();
    config.out_dir(&out_dir);
    // 只有**一个** protobuf package（`soxbot.v1`）⇒ prost-build 把多个 .proto 合并为
    // 单个产物 `soxbot.v1.rs`（文件名取自 package，不是文件名），`src/lib.rs` 只需 include 一次。
    // `std::slice::from_ref` 取代 `&[include_dir.clone()]`（D-3：TT-1 引入的 `cloned_ref_to_slice_refs`
    // clippy 命中 ⇒ build script 编不过 ⇒ 整个 `cargo clippy` 跑不起来；此处为**最小真实修复**，
    // 不用 `#[allow]` 抑制）。语义完全不变：仍是「单元素 include 目录切片」。
    if let Err(err) = config.compile_protos(&protos, std::slice::from_ref(&include_dir)) {
        fail(&format!(
            "prost-build 生成失败（protoc = {}，版本 = {version}）：{err}；IDL 目录 = {}；生成目录 = {}",
            protoc.display(),
            idl_dir.display(),
            out_dir.display()
        ));
    }
}
