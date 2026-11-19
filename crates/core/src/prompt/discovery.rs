//! 上下文文件发现规则（Epic #3 §4.4 发现规则表——★ 写死，AC-3 判据）。
//!
//! | 文件 | 搜索范围 | 行为 |
//! |------|----------|------|
//! | `AGENTS.md` | cwd 向上到 git root（**含**） | 逐层收集；**由外向内**追加（最内层最后） |
//! | `AGENTS.override.md` | 同上 | 存在即**替代**同目录 `AGENTS.md` |
//! | `~/.soxbot/AGENTS.md` | 固定路径 | 用户级，优先级最低（最前） |
//! | 缺失 | — | **静默跳过**，不报错 |
//! | 已存在但读取失败 | — | 跳过 + 注记（不进前缀字节，`/view-prompt` 可见） |
//!
//! 本实现裁定（Issue #76 立案时写死）：
//! - **无 git root** ⇒ 向上走**停于 cwd 自身**（保守：不越出无边界目录树捡父级上下文）；
//! - **git root 判定** = 自下而上首个含 `.git`（目录或 worktree 文件）的祖先目录，**含**该目录；
//! - 上下文文件内容按原文进入前缀（不重排、不加围栏）——任何重排都是前缀漂移。

use std::fs;
use std::path::{Path, PathBuf};

/// 用户级上下文文件的固定相对路径（相对 home）。
pub const USER_AGENTS_REL: &str = ".soxbot/AGENTS.md";

const PROJECT_FILE: &str = "AGENTS.md";
const OVERRIDE_FILE: &str = "AGENTS.override.md";

/// 一个已发现的上下文文件（内容已读入；读取失败者不进结果，只留注记）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextFile {
    pub path: PathBuf,
    pub content: String,
    /// `true` = 用户级（最前、最低优先级）；`false` = 项目级（由外向内）。
    pub user_level: bool,
    /// 来源注记（如「替代同目录 AGENTS.md」；进 `/view-prompt`，不进前缀）。
    pub note: Option<String>,
}

/// 按规则表发现并读取上下文文件。
///
/// 返回顺序 = 装配追加顺序：用户级最前，其后项目级由外向内。
/// `notes` 接收非致命注记（读取失败）；缺失文件完全静默。
pub fn discover_context_files(
    project_root: &Path,
    home: Option<&Path>,
    notes: &mut Vec<String>,
) -> Vec<ContextFile> {
    let mut found = Vec::new();
    // 用户级：~/.soxbot/AGENTS.md（固定路径；缺失静默）。
    if let Some(home) = home {
        read_if_exists(&home.join(USER_AGENTS_REL), true, None, &mut found, notes);
    }
    // 项目级：cwd → git root（含），由外向内追加。
    for dir in walk_up_to_git_root(project_root).into_iter().rev() {
        let override_path = dir.join(OVERRIDE_FILE);
        if override_path.is_file() {
            read_if_exists(
                &override_path,
                false,
                Some(&*crate::i18n::Key::DiscoveryOverrideNote.render(crate::i18n::Lang::Zh, &[])),
                &mut found,
                notes,
            );
        } else {
            read_if_exists(&dir.join(PROJECT_FILE), false, None, &mut found, notes);
        }
    }
    found
}

/// cwd → git root（含）的目录链；**无 git root ⇒ 仅 cwd**（Issue #76 裁定）。
fn walk_up_to_git_root(start: &Path) -> Vec<PathBuf> {
    let mut chain = Vec::new();
    let mut cur = Some(start);
    while let Some(dir) = cur {
        chain.push(dir.to_path_buf());
        if dir.join(".git").exists() {
            return chain; // git root（含）——停
        }
        cur = dir.parent();
    }
    vec![start.to_path_buf()]
}

/// 存在才读；缺失静默；读取失败 → 注记并跳过。
fn read_if_exists(
    path: &Path,
    user_level: bool,
    note: Option<&str>,
    found: &mut Vec<ContextFile>,
    notes: &mut Vec<String>,
) {
    if !path.exists() {
        return; // 缺失 ⇒ 静默跳过（规则表原文）
    }
    match fs::read_to_string(path) {
        Ok(content) => found.push(ContextFile {
            path: path.to_path_buf(),
            content,
            user_level,
            note: note.map(str::to_string),
        }),
        Err(err) => notes.push(crate::i18n::Key::DscReadSkipped.render(
            crate::i18n::Lang::Zh,
            &[&path.display().to_string(), &err.to_string()],
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// 规则表：逐层收集，由外向内追加（最内层最后）；git root 含在内。
    #[test]
    fn walk_collects_outer_to_inner_up_to_git_root_inclusive() {
        let d = tempfile::tempdir().expect("tempdir");
        let base = d.path();
        fs::create_dir(base.join(".git")).expect("git root");
        fs::write(base.join("AGENTS.md"), "外层规则\n").expect("外层");
        fs::create_dir_all(base.join("sub")).expect("sub 目录");
        fs::write(base.join("sub").join("AGENTS.md"), "内层规则\n").expect("内层");
        let mut notes = Vec::new();
        let found = discover_context_files(&base.join("sub"), None, &mut notes);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].content, "外层规则\n", "由外向内：外层在前");
        assert_eq!(found[1].content, "内层规则\n", "最内层最后");
        assert!(notes.is_empty());
    }

    /// 规则表：git root 是边界——root 之上的文件不收。
    #[test]
    fn files_above_git_root_are_not_collected() {
        let d = tempfile::tempdir().expect("tempdir");
        let base = d.path();
        fs::write(base.join("AGENTS.md"), "repo 之外\n").expect("外");
        let repo = base.join("repo");
        fs::create_dir_all(repo.join(".git")).expect("git root");
        fs::write(repo.join("AGENTS.md"), "repo 之内\n").expect("内");
        let mut notes = Vec::new();
        let found = discover_context_files(&repo, None, &mut notes);
        assert_eq!(found.len(), 1, "只收 repo 内");
        assert_eq!(found[0].content, "repo 之内\n");
    }

    /// 规则表：`AGENTS.override.md` 存在即替代同目录 `AGENTS.md`，并留注记。
    #[test]
    fn override_replaces_same_dir_agents_md() {
        let d = tempfile::tempdir().expect("tempdir");
        let dir = d.path();
        fs::create_dir(dir.join(".git")).expect("git root");
        fs::write(dir.join(PROJECT_FILE), "普通内容\n").expect("普通");
        fs::write(dir.join(OVERRIDE_FILE), "覆盖内容\n").expect("覆盖");
        let mut notes = Vec::new();
        let found = discover_context_files(dir, None, &mut notes);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].content, "覆盖内容\n");
        assert_eq!(found[0].note.as_deref(), Some("替代同目录 AGENTS.md"));
    }

    /// 规则表：缺失 ⇒ 静默跳过，不报错、无注记。
    #[test]
    fn missing_files_are_silently_skipped() {
        let d = tempfile::tempdir().expect("tempdir");
        let mut notes = Vec::new();
        let found = discover_context_files(d.path(), None, &mut notes);
        assert!(found.is_empty());
        assert!(notes.is_empty(), "静默 = 零注记");
    }

    /// 规则表：用户级固定路径，最前（优先级最低）。
    #[test]
    fn user_level_comes_first() {
        let home = tempfile::tempdir().expect("home");
        let proj = tempfile::tempdir().expect("proj");
        fs::create_dir_all(home.path().join(".soxbot")).expect("soxbot 目录");
        fs::write(home.path().join(USER_AGENTS_REL), "用户级\n").expect("用户级");
        fs::create_dir(proj.path().join(".git")).expect("git root");
        fs::write(proj.path().join(PROJECT_FILE), "项目级\n").expect("项目级");
        let mut notes = Vec::new();
        let found = discover_context_files(proj.path(), Some(home.path()), &mut notes);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].content, "用户级\n", "用户级最前");
        assert!(found[0].user_level);
        assert_eq!(found[1].content, "项目级\n");
        assert!(!found[1].user_level);
    }

    /// 裁定 #4：已存在但读取失败 ⇒ 跳过 + 注记（不算静默——/view-prompt 可见）。
    /// 用「目录冒充文件」制造读取失败（EISDIR），避免权限位在 root 环境失效。
    #[test]
    fn unreadable_file_is_skipped_with_note() {
        let d = tempfile::tempdir().expect("tempdir");
        fs::create_dir(d.path().join(PROJECT_FILE)).expect("用目录冒充文件");
        let mut notes = Vec::new();
        let found = discover_context_files(d.path(), None, &mut notes);
        assert!(found.is_empty(), "读取失败者不进结果");
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("读取失败"), "{}", notes[0]);
    }

    /// 裁定 #1：无 git root ⇒ 仅 cwd 自身，不向父级捡上下文。
    #[test]
    fn no_git_root_stops_at_cwd() {
        let d = tempfile::tempdir().expect("tempdir");
        let outer = d.path();
        fs::write(outer.join(PROJECT_FILE), "父级（不收）\n").expect("父级");
        let cwd = outer.join("inner");
        fs::create_dir_all(&cwd).expect("inner");
        fs::write(cwd.join(PROJECT_FILE), "cwd 自身\n").expect("cwd");
        let mut notes = Vec::new();
        let found = discover_context_files(&cwd, None, &mut notes);
        assert_eq!(found.len(), 1, "无 git root 不向上走");
        assert_eq!(found[0].content, "cwd 自身\n");
    }

    /// 裁定 #2：worktree 式 `.git` 文件同样算 git root。
    #[test]
    fn git_file_counts_as_git_root() {
        let d = tempfile::tempdir().expect("tempdir");
        let base = d.path();
        fs::write(base.join(".git"), "gitdir: /somewhere\n").expect("worktree .git 文件");
        fs::write(base.join(PROJECT_FILE), "内层规则\n").expect("内层");
        let cwd = base.join("sub");
        fs::create_dir_all(&cwd).expect("sub");
        let mut notes = Vec::new();
        let found = discover_context_files(&cwd, None, &mut notes);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].content, "内层规则\n");
    }
}
