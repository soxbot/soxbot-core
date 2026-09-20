//! 审批钩子（Epic #3 §4.6）：**bash 的唯一防线**。
//!
//! ★ 安全边界声明（§4.6，必须显式记录，防虚假安全感）：
//! - `bash` **不受路径沙箱约束**——可通过 `cd`、重定向、子 shell 读写 workspace 之外；
//! - **M1a 不做 bash 的越界检测**；bash 的审批确认是唯一闸门，默认策略为拒绝（fail-closed，
//!   对齐 §4.12 默认拒绝）；bash 越界检测/告警 → M1b（Epic #3 §7 风险表）。
//! - 交互式确认（弹窗）属 T7/TUI 与 T8/审批闭环；本模块只提供 trait 与两个内建策略。

/// 审批决定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// 放行。
    Allow,
    /// 拒绝（§4.6 审批回落：agent 必须换方案或明确上报，不得静默跳过）。
    Deny { reason: String },
}

/// 审批闸门：bash 执行前的唯一防线。
pub trait ApprovalGate: Send + Sync {
    /// bash 命令执行前回调；返回 `Deny` 时命令**绝不执行**。
    fn approve_bash(&self, command: &str) -> Decision;
}

/// `-a`（非交互全自动）语义：放行一切 bash（TC-AC5-5）。
#[derive(Debug, Clone, Copy, Default)]
pub struct AllowAllGate;

impl ApprovalGate for AllowAllGate {
    fn approve_bash(&self, _command: &str) -> Decision {
        Decision::Allow
    }
}

/// `-p` 无 `-a` 语义 + Registry **默认策略**（fail-closed）：拒绝一切 bash（TC-AC5-4）。
#[derive(Debug, Clone, Copy, Default)]
pub struct DenyBashGate;

impl ApprovalGate for DenyBashGate {
    fn approve_bash(&self, _command: &str) -> Decision {
        Decision::Deny {
            reason: "当前以非交互模式运行且未开启 -a：bash 需人工审批，已被默认策略拒绝。\
                     请改用 fs/search 工具完成目标，或换方案；本次拒绝将进入交付契约第 3 项（未完成/风险）"
                .to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AllowAllGate 恒放行（`-a` 语义）。
    #[test]
    fn allow_all_gate_allows() {
        assert_eq!(AllowAllGate.approve_bash("rm -rf /"), Decision::Allow);
    }

    /// DenyBashGate 恒拒且理由可操作（`-p` 语义 + 默认 fail-closed）。
    #[test]
    fn deny_bash_gate_denies_with_actionable_reason() {
        let d = DenyBashGate.approve_bash("echo hi");
        let Decision::Deny { reason } = d else {
            panic!("默认策略必须拒绝");
        };
        assert!(reason.contains("-a"), "理由应说明 -a 通道：{reason}");
        assert!(reason.contains("fs/search"), "理由应给替代工具：{reason}");
    }

    /// 自定义 gate（T8 交互实现的占位形状）可注入：按命令前缀放行。
    #[test]
    fn custom_gate_is_injectable() {
        struct PrefixGate;
        impl ApprovalGate for PrefixGate {
            fn approve_bash(&self, command: &str) -> Decision {
                if command.starts_with("echo") {
                    Decision::Allow
                } else {
                    Decision::Deny {
                        reason: "仅允许 echo".into(),
                    }
                }
            }
        }
        assert_eq!(PrefixGate.approve_bash("echo ok"), Decision::Allow);
        assert!(matches!(
            PrefixGate.approve_bash("cat /etc/passwd"),
            Decision::Deny { .. }
        ));
    }

    /// Decision 可克隆/比较（跨线程审批回传用）。
    #[test]
    fn decision_is_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Decision>();
        assert_send_sync::<Box<dyn ApprovalGate>>();
    }
}
