//! `core::session`：会话存储层（SQLite 索引 + JSONL 会话文件，T3 / Epic #3 §4.10）。
//!
//! 结构：
//! - [`model`]：数据模型与 JSONL 行型（`CURRENT_SCHEMA_VERSION`）；
//! - [`error`]：`SessionError`（可操作文案）；
//! - [`journal`]：会话文件（append-only，撕裂尾修复）；
//! - [`store`]：`SessionStore`（WAL 索引 / create/list/get/resume/latest / Run 状态机 / E5 recover）；
//! - [`migrate`]：schema 版本检测、备份、迁移、回滚记录。
//!
//! 语义锚点：**E5** 崩溃恢复（Run 不自动续跑，interrupted 可见）；**E7** 落盘时机
//! （增量 append + `flush_for_drain`）。

pub mod artifact;
pub mod error;
pub mod journal;
pub mod migrate;
pub mod model;
pub mod resume;
pub mod store;

pub use error::SessionError;
pub use journal::SessionJournal;
pub use migrate::MigrationStep;
pub use model::{
    CURRENT_DB_SCHEMA_VERSION, CURRENT_SCHEMA_VERSION, EventRecord, ImageRef, JournalLine,
    MessageBlock, MessageRecord, Role, RunRecord, RunState, SessionMeta, SessionStatus,
    SessionView, TombstoneRecord, run_state_names,
};
pub use store::{CompactInfo, SessionStore, scope_key};

/// 模块名（Issue #4 §4.1 的目录约定）。
pub const NAME: &str = "session";

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-AC1-2：模块骨架按 Issue #4 §4.1 建立。
    #[test]
    fn tc_ac1_2_module_name() {
        assert_eq!(NAME, "session");
    }

    /// 版本常量与再导出一致（防两处定义漂移）。
    #[test]
    fn reexports_are_stable() {
        assert_eq!(CURRENT_SCHEMA_VERSION, 4);
        assert_eq!(CURRENT_DB_SCHEMA_VERSION, 5);
        assert_eq!(
            run_state_names(),
            [
                "queued",
                "running",
                "completed",
                "cancelled",
                "failed",
                "interrupted"
            ]
        );
    }
}
