//! 工具错误：结构化（稳定 code + 可操作文案），JSON 序列化回传 LLM（裁定 #8）。
//!
//! 设计纪律（对齐 `core::provider::error`）：
//! - code 是稳定枚举（agent 循环可编程分流）；
//! - message 面向 LLM/用户，给「下一步怎么办」而非只报错。

use serde::Serialize;

/// 错误码（结构化回传给 LLM 的稳定枚举）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolErrorCode {
    /// fs/search 越出 workspace 白名单（§4.6 沙箱拒绝）。
    PathOutsideWorkspace,
    /// 目标不存在（文件/目录）。
    NotFound,
    /// 参数缺失/形状不符/未知工具名。
    InvalidParams,
    /// 文件系统 IO 失败（权限/磁盘满等）。
    Io,
    /// 目标文件不是合法 UTF-8（M1a 工具只处理文本）。
    NotUtf8,
    /// fs_edit 的 old_text 匹配到多处（要求唯一）。
    EditNotUnique,
    /// fs_edit 的 old_text 无匹配。
    EditNotFound,
    /// bash 被审批拒绝（§4.6 审批回落：换方案或上报）。
    BashDenied,
    /// bash 执行失败（spawn 失败/超时被杀/信号终止）。
    BashFailed,
    /// net 外发被审批闸门拒绝（#101 C-2 fail-closed）。
    NetDenied,
    /// net 域名策略第二层拒绝（#101 AC-1 deny_domains）。
    DomainDenied,
    /// net 请求失败（超时/网络/状态异常/超限——AC-7 降级语义）。
    NetFailed,
    /// MCP 桥接执行失败（#108-T2：对端 error/isError/协议违规/进程不可用）。
    McpFailed,
    /// 角色策略未授权该工具（#118：`tools_allow`/`tools_deny` 纵深拦截至）。
    ToolNotAllowed,
    /// 图像被 DEC 层拒绝（#131：类型不支持 / 超上限 / 损坏 / 降采样失败）。
    ImageRejected,
}

/// 工具错误：`code` 稳定 + `message` 可操作。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToolError {
    pub code: ToolErrorCode,
    pub message: String,
}

impl ToolError {
    pub fn new(code: ToolErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "工具错误 [{:?}] {}", self.code, self.message)
    }
}

impl std::error::Error for ToolError {}

#[cfg(test)]
mod tests {
    use super::*;

    /// 错误显示含 code 与 message（可操作文案纪律）。
    #[test]
    fn display_contains_code_and_message() {
        let e = ToolError::new(
            ToolErrorCode::PathOutsideWorkspace,
            "路径越界：请改用 workspace 内路径",
        );
        let s = e.to_string();
        assert!(s.contains("PathOutsideWorkspace"), "{s}");
        assert!(s.contains("请改用 workspace 内路径"), "{s}");
    }

    /// JSON 序列化回传 LLM：code 为 snake_case 稳定键。
    #[test]
    fn serializes_snake_case_code() {
        let e = ToolError::new(ToolErrorCode::BashDenied, "拒绝");
        let v = serde_json::to_value(&e).expect("序列化");
        assert_eq!(v["code"], "bash_denied");
        assert_eq!(v["message"], "拒绝");
    }
}
