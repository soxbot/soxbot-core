//! `soxbot-cli`：命令行入口。
//!
//! 依赖方向（Issue #4 §4.2）：**cli → protocol / runtime**。
//!
//! 骨架占位：T0a 只提供可执行入口与 `--version`（打印占位值 `0.1.0-dev`，
//! Issue #4 §4.1 / §9 m8）；CLI 面与 `--init` 属 T9（Epic #3 §6.1）。
#![allow(dead_code)] // TODO(remove-allow): 骨架期占位豁免，M1a 收口时必须删除本属性（Issue #4 §4.5）

/// 包名（取自 `Cargo.toml`，是依赖白名单断言的键）。
pub const CRATE_NAME: &str = env!("CARGO_PKG_NAME");

/// 占位版本号（Issue #4 §4.1：`0.1.0-dev`；正式版本号机制 → M1b）。
pub const PLACEHOLDER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 依赖方向契约（Issue #4 §4.2）：cli → protocol / runtime。
pub const ALLOWED_INTERNAL_DEPS: [&str; 2] =
    [soxbot_protocol::CRATE_NAME, soxbot_runtime::CRATE_NAME];

/// 骨架期可识别的调用意图。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Invocation {
    /// 打印版本（`--version` / `-V`）。
    Version,
    /// 骨架期未实现的调用（不得静默成功，见 Issue #4 §4.3「两侧都要防」的精神）。
    NotImplemented,
}

/// 骨架期参数分类：只识别版本旗标；其余一律 `NotImplemented`。
///
/// 纯函数，便于单测覆盖（TC-AC1-2）。
pub fn classify_args<I>(args: I) -> Invocation
where
    I: IntoIterator,
    I::Item: AsRef<str>,
{
    for arg in args {
        let arg = arg.as_ref();
        if arg == "--version" || arg == "-V" {
            return Invocation::Version;
        }
    }
    Invocation::NotImplemented
}

/// `soxbot --version` 的输出行（`soxbot <版本>`）。
pub fn version_line() -> String {
    format!("soxbot {PLACEHOLDER_VERSION}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-AC1-2：`--version` 输出占位值 `0.1.0-dev`（Issue #4 §4.1）。
    #[test]
    fn tc_ac1_2_version_line() {
        assert_eq!(version_line(), "soxbot 0.1.0-dev");
        assert_eq!(CRATE_NAME, "soxbot-cli");
    }

    /// TC-AC1-2：`--version` / `-V` 识别为 Version 意图。
    #[test]
    fn tc_ac1_2_version_flags() {
        assert_eq!(classify_args(["--version"]), Invocation::Version);
        assert_eq!(classify_args(["-V"]), Invocation::Version);
        assert_eq!(
            classify_args(["run", "--version"]),
            Invocation::Version,
            "旗标出现在任意位置都应识别"
        );
    }

    /// TC-AC1-2：无参数与其它参数一律 NotImplemented（骨架期不伪装成功）。
    #[test]
    fn tc_ac1_2_not_implemented_paths() {
        let empty: [&str; 0] = [];
        assert_eq!(classify_args(empty), Invocation::NotImplemented);
        assert_eq!(classify_args(["--help"]), Invocation::NotImplemented);
        assert_eq!(classify_args(["-v"]), Invocation::NotImplemented);
        assert_eq!(classify_args(["--Version"]), Invocation::NotImplemented);
    }

    /// TC-AC2-1：依赖方向契约——cli → protocol / runtime（排序后）。
    #[test]
    fn tc_ac2_1_cli_deps() {
        assert_eq!(ALLOWED_INTERNAL_DEPS, ["soxbot-protocol", "soxbot-runtime"]);
    }
}
