//! `soxbot-runtime`：daemon 生命周期（自动拉起 / 单实例互斥 / 崩溃恢复）。
//!
//! 依赖方向（Issue #4 §4.2）：**runtime → core / protocol / host**。
//!
//! T2（Epic #3 / Issue #74）交付：单机单实例（`flock` + socket 双保险）、生命周期状态机、
//! IPC 服务端与事件分发、会话级队列与全局信号量（`concurrency.*`）、`runtime status`、
//! 日志（脱敏）与崩溃恢复语义。判据来源 = Epic #3 §4.3「边缘语义（必须写死）」。

// `config::json_schema` 的 `json!` 面很大（#178 补键后越限）。
#![recursion_limit = "256"]

/// **#232 M1**：TUI 与 daemon 共用的装配函数（role / skills / MCP）。
pub mod assembly;
pub mod cancel;
pub mod config;
pub mod config_ops;
pub mod daemon;
pub mod dispatch;
pub mod doctor;
pub mod error;
pub mod graph;
/// **S4（longrun-stability）**：运行级守护薄入口（看门狗 + 账本续跑，三面共用）。
pub mod guardian_run;
pub mod installer;
pub mod intercom;
pub mod lifecycle;
pub mod lock;
pub mod logging;
pub mod paths;
pub mod queue;
/// `intent-cache-echo` S1：意图路由判定缓存（配置未变 = 跳过判定；journal 载体）。
pub mod route_cache;
pub mod router;
/// `-p` 单次 Run 组合层（T10）：config→models→沙箱→审批→循环→交付契约。
pub mod run;
/// #193 T12-T2：daemon Run 执行核（RunStart 承接 / 审批闭环 / 事件回流）。
pub mod run_driver;
pub use graph::{GraphError, RunGraph};
pub use run::ApprovalPolicy;
pub mod server;
/// #171 T2:状态读取族(GetState / GetMessages 分页;游标 = journal seq)。
pub mod state;
/// #171 T1:steer / follow_up 两臂队列(高优先级臂 + FIFO 臂;契约钉板见模块文档)。
pub mod steer;
/// **ADR-033 D2（B 批次）**:进程内子代理注册表(`/send` 三态路由 / `/wait` / `/subagents`)。
pub mod subagent;
/// **ADR-033 T3**：模型 / 思考级热切换(config_ops::set 单一真源;失败不变)。
pub mod switch;
/// **#223 M1/T1**：daemon 端点传输抽象（连 / 听 / 探活 / 端点清理的**唯一出口**）。
///
/// Unix 实现 = 既有的 `UnixStream` / `UnixListener`（行为逐字不变）；非 Unix 平台走
/// **回环 TCP**（`127.0.0.1:0` + 端点端口文件，**M2 已做**，ADR-123）。
pub mod transport;
/// 启动版本检查（`/releases/latest` 只读比对 —— 见模块文档）。
pub mod version_check;

/// 测试专用支撑（`accept()` 瞬时 fd 耗尽的有界重试 —— 见模块文档与 ADR-081）。
/// 仅在 `cfg(test)` 下编译，不进入发布二进制、不构成公开 API。
#[cfg(test)]
mod test_support;

/// 包名（取自 `Cargo.toml`，是依赖白名单断言的键）。
pub const CRATE_NAME: &str = env!("CARGO_PKG_NAME");

/// 占位版本号，须与工作区版本一致（Issue #4 §4.1：`0.1.0-dev`）。
pub const PLACEHOLDER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 依赖方向契约（Issue #4 §4.2）：runtime → core / protocol / host。
pub const ALLOWED_INTERNAL_DEPS: [&str; 3] = [
    soxbot_core::CRATE_NAME,
    soxbot_host::CRATE_NAME,
    soxbot_protocol::CRATE_NAME,
];

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-AC1-2：骨架 crate 可编译、可测试，且身份与占位版本符合 Issue #4 §4.1 约定。
    #[test]
    fn tc_ac1_2_skeleton_identity() {
        assert_eq!(CRATE_NAME, "soxbot-runtime");
        // 版本自同步（env!）——不冻结字面量（0.2.0 抬升教训，五 crate 同批解冻）。
        assert_eq!(PLACEHOLDER_VERSION, env!("CARGO_PKG_VERSION"));
    }

    /// TC-AC2-1：依赖方向契约——runtime 允许的内部依赖为 core / host / protocol（排序后）。
    #[test]
    fn tc_ac2_1_runtime_deps() {
        assert_eq!(
            ALLOWED_INTERNAL_DEPS,
            ["soxbot-core", "soxbot-host", "soxbot-protocol"]
        );
    }
}
