//! `core::provider`：模型 Provider（`models.json`、`openai-completions`、`anthropic-messages`）。
//!
//! 骨架占位：实现属 T5（Epic #3 §6.1）。
#![allow(dead_code)] // TODO(remove-allow): 骨架期占位豁免，M1a 收口时必须删除本属性（Issue #4 §4.5）

/// 模块名（Issue #4 §4.1 的目录约定）。
pub const NAME: &str = "provider";

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-AC1-2：模块骨架按 Issue #4 §4.1 建立。
    #[test]
    fn tc_ac1_2_module_name() {
        assert_eq!(NAME, "provider");
    }
}
