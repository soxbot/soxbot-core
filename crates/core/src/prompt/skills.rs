//! 技能发现与热重载（Issue #99 决策 A-3：最小技能发现，服务 `/reload`）。
//!
//! 发现规则表（★ 写死，Issue #99 §4.2「技能发现契约」）：
//!
//! | 位置 | 路径 | 行为 |
//! |------|------|------|
//! | 用户级 | `<soxbot 根>/skills/<id>/SKILL.md`（即 `~/.soxbot/skills/…`） | 根目录缺失 = 0 技能（**合法**，静默） |
//! | 工作区级 | `<workspace>/.soxbot/skills/<id>/SKILL.md` | 同上 |
//! | 根存在但不可读（非目录等） | — | 跳过 + 错误清单（**fail-loud**） |
//! | `<id>` 不是目录 | — | 跳过 + 错误清单 |
//! | `<id>/SKILL.md` 缺失/非常规文件 | — | 跳过 + 错误清单 |
//! | `<id>/SKILL.md` 读取失败（含非 UTF-8） | — | 跳过 + 错误清单 |
//!
//! 实现裁定（最小发现面；`--skill` 参数与技能执行面仍留 M1c，cli-surface L136）：
//! - **顺序**：用户级在前（对齐 `discovery` 的「用户级最前」口径），同级按目录名字典序（确定性）；
//! - **同 id 双层并存不合并不覆盖**：各条目独立（带 [`SkillSource`] 与路径）；
//!   diff 按 **SKILL.md 路径** 判定（路径唯一 ⇒ 无歧义）；
//! - **两根同径**（如 cwd = `$HOME` 且无 `SOXBOT_HOME` 覆盖）⇒ 只扫一次（防重复条目）；
//! - **内容按原文进入层 4 段**（不重排、不加围栏——对齐 `discovery.rs` 防前缀漂移口径）；
//! - `/reload` = 清缓存（重扫替换 [`SkillLibrary`]）→ diff 报告 → 段重建
//!   （段文本是 [`SkillLibrary::skills`] 的纯函数 [`segment_content`]——无缓存副本即无失步）。

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

/// 技能目录的相对路径形态（工作区级直接 join；用户级 = soxbot 根 + `skills`）。
pub const SKILLS_DIR_REL: &str = ".soxbot/skills";

/// 技能文件名（roles.md §3：一个技能 = 一个目录 + `SKILL.md`）。
pub const SKILL_FILE: &str = "SKILL.md";

/// 技能来源层。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillSource {
    /// 用户级 `~/.soxbot/skills/`。
    User,
    /// 工作区级 `<workspace>/.soxbot/skills/`。
    Workspace,
    /// 命令行附加根（#107-T5 `--skill <path>`；可重复，扫描于 user/workspace 之后）。
    Extra,
}

impl SkillSource {
    /// 层标签（diff 报告与段文本用）。
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            SkillSource::User => "user",
            SkillSource::Workspace => "workspace",
            SkillSource::Extra => "extra",
        }
    }
}

/// 一个已发现的技能（SKILL.md 内容已读入；读取失败者不进结果，只进错误清单）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    /// 技能 id = 目录名（非 UTF-8 目录名按 lossy 归一，路径仍保留原名）。
    pub id: String,
    pub source: SkillSource,
    /// SKILL.md 路径（diff 的判据键）。
    pub path: PathBuf,
    /// SKILL.md 原文（不重排、不加围栏）。
    pub content: String,
}

impl Skill {
    /// 报告/段文本中的条目标签：`<层>/<id>`。
    #[must_use]
    pub fn label(&self) -> String {
        format!("{}/{}", self.source.label(), self.id)
    }
}

/// 技能根目录集（发现与重载共用的注入面；测试可指向临时目录）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SkillRoots {
    /// 用户级根（生产 = `RuntimePaths::root()/skills`；`None` = 跳过用户级）。
    pub user: Option<PathBuf>,
    /// 工作区级根（生产 = `<workspace>/.soxbot/skills`；`None` = 跳过工作区级）。
    pub workspace: Option<PathBuf>,
    /// 命令行附加根（#107-T5 `--skill <path>`；Default = 空；追加于 user/workspace 之后）。
    pub extra: Vec<PathBuf>,
}

impl SkillRoots {
    /// 生产装配：用户级 = `<soxbot 根>/skills`（`RuntimePaths::root()` 即 `~/.soxbot`），
    /// 工作区级 = `<workspace>/.soxbot/skills`。
    #[must_use]
    pub fn from_layout(soxbot_root: &Path, workspace: &Path) -> Self {
        Self {
            user: Some(soxbot_root.join("skills")),
            workspace: Some(workspace.join(SKILLS_DIR_REL)),
            extra: Vec::new(),
        }
    }

    /// 追加命令行附加根（#107-T5；链式构造，`--skill <path>` 可重复）。
    #[must_use]
    pub fn with_extra(mut self, roots: Vec<PathBuf>) -> Self {
        self.extra = roots;
        self
    }
}

/// 一次扫描的结果（技能 + fail-loud 错误清单；缺失根目录不产生任何条目）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scan {
    pub skills: Vec<Skill>,
    /// 错误清单（坏条目逐条列出；fail-loud：`/reload` 回显可见，不中断其余）。
    pub errors: Vec<String>,
}

/// 按规则表扫描两层技能根目录（顺序：用户级在前，同级按目录名字典序）。
#[must_use]
pub fn discover(roots: &SkillRoots) -> Scan {
    let mut scan = Scan::default();
    if let Some(user) = roots.user.as_deref() {
        scan_root(user, SkillSource::User, &mut scan);
    }
    // 两根同径 ⇒ 只扫一次（防同目录双计；用户级标签在前已足够表达）。
    if let Some(ws) = roots.workspace.as_deref()
        && Some(ws) != roots.user.as_deref()
    {
        scan_root(ws, SkillSource::Workspace, &mut scan);
    }
    // 附加根（#107-T5）：与 user/workspace 同径 ⇒ 跳过（防同目录双计）。
    for r in &roots.extra {
        if Some(r.as_path()) == roots.user.as_deref()
            || Some(r.as_path()) == roots.workspace.as_deref()
        {
            continue;
        }
        scan_root(r, SkillSource::Extra, &mut scan);
    }
    scan
}

/// 扫描单个根目录：缺失 = 0 技能（合法）；坏条目跳过 + 清单（不中断其余）。
fn scan_root(root: &Path, source: SkillSource, scan: &mut Scan) {
    if !root.exists() {
        return; // 目录缺失 = 0 技能（合法，Issue #99 §4.5）
    }
    let entries = match fs::read_dir(root) {
        Ok(rd) => rd,
        Err(err) => {
            scan.errors.push(format!(
                "技能根目录不可读，已跳过：{}（{err}）",
                root.display()
            ));
            return;
        }
    };
    let mut names: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    names.sort(); // 字典序 ⇒ 确定性
    for path in names {
        let id = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !path.is_dir() {
            scan.errors
                .push(format!("技能发现：{} 不是目录，已跳过", path.display()));
            continue;
        }
        let skill_md = path.join(SKILL_FILE);
        if !skill_md.is_file() {
            scan.errors.push(format!(
                "技能发现：{} 缺失或非常规文件，已跳过",
                skill_md.display()
            ));
            continue;
        }
        match fs::read_to_string(&skill_md) {
            Ok(content) => scan.skills.push(Skill {
                id,
                source,
                path: skill_md,
                content,
            }),
            Err(err) => scan.errors.push(format!(
                "技能发现：读取失败已跳过：{}（{err}）",
                skill_md.display()
            )),
        }
    }
}

/// `/reload` 的 diff 报告（新增/修改/删除 + 错误清单 + 重载后计数）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReloadReport {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub modified: Vec<String>,
    /// 本次扫描的错误清单（fail-loud 回显）。
    pub errors: Vec<String>,
    /// 重载后的技能总数（状态栏计数联动，TC-A6-2）。
    pub count: usize,
}

impl ReloadReport {
    /// diff 摘要（`/reload` 回显；无变化也有明确一行，不静默；无尾随换行）。
    #[must_use]
    pub fn summary(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if !self.added.is_empty() {
            parts.push(format!("新增 {}", self.added.len()));
        }
        if !self.removed.is_empty() {
            parts.push(format!("删除 {}", self.removed.len()));
        }
        if !self.modified.is_empty() {
            parts.push(format!("修改 {}", self.modified.len()));
        }
        let head = if parts.is_empty() {
            format!("⟳ 技能热重载：无变化（共 {} 个）", self.count)
        } else {
            format!("⟳ 技能热重载：{}（共 {} 个）", parts.join("、"), self.count)
        };
        let mut lines = vec![head];
        for a in &self.added {
            lines.push(format!("  + {a}"));
        }
        for r in &self.removed {
            lines.push(format!("  - {r}"));
        }
        for m in &self.modified {
            lines.push(format!("  ~ {m}"));
        }
        for e in &self.errors {
            lines.push(format!("  ⚠ {e}"));
        }
        lines.join("\n")
    }
}

/// 技能库（装载缓存持有者）：`/reload` = 清缓存 → 重扫 → diff 报告（库被整体替换）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SkillLibrary {
    skills: Vec<Skill>,
    errors: Vec<String>,
}

impl SkillLibrary {
    /// 初始装载（= 清缓存 + 首扫；顺序与错误清单同 [`discover`]）。
    #[must_use]
    pub fn discover(roots: &SkillRoots) -> Self {
        let scan = discover(roots);
        Self {
            skills: scan.skills,
            errors: scan.errors,
        }
    }

    /// 热重载：重扫并与旧集按 SKILL.md 路径 diff ⇒ 报告；库与错误清单被替换。
    pub fn reload(&mut self, roots: &SkillRoots) -> ReloadReport {
        let fresh = discover(roots);
        let (added, removed, modified) = diff_skills(&self.skills, &fresh.skills);
        let report = ReloadReport {
            count: fresh.skills.len(),
            errors: fresh.errors.clone(),
            added,
            removed,
            modified,
        };
        self.skills = fresh.skills;
        self.errors = fresh.errors;
        report
    }

    /// 当前技能列表（层 4 段重建的数据源）。
    #[must_use]
    pub fn skills(&self) -> &[Skill] {
        &self.skills
    }

    /// 当前错误清单（初扫失败面；fail-loud：调用方应回显）。
    #[must_use]
    pub fn errors(&self) -> &[String] {
        &self.errors
    }

    /// 当前技能总数（状态栏计数）。
    #[must_use]
    pub fn count(&self) -> usize {
        self.skills.len()
    }
}

/// 按 SKILL.md 路径 diff 旧/新两集（新增/删除/修改；路径为键 ⇒ 跨层同 id 不混淆）。
fn diff_skills(old: &[Skill], fresh: &[Skill]) -> (Vec<String>, Vec<String>, Vec<String>) {
    let old_map: BTreeMap<&Path, &Skill> = old.iter().map(|s| (s.path.as_path(), s)).collect();
    let new_map: BTreeMap<&Path, &Skill> = fresh.iter().map(|s| (s.path.as_path(), s)).collect();
    let added = new_map
        .iter()
        .filter(|(p, _)| !old_map.contains_key(*p))
        .map(|(_, s)| s.label())
        .collect();
    let removed = old_map
        .iter()
        .filter(|(p, _)| !new_map.contains_key(*p))
        .map(|(_, s)| s.label())
        .collect();
    let modified = new_map
        .iter()
        .filter_map(|(p, s)| match old_map.get(*p) {
            Some(o) if o.content != s.content => Some(s.label()),
            _ => None,
        })
        .collect();
    (added, removed, modified)
}

/// 层 4（skills）段文本：发现驱动（[`crate::prompt::assemble`] 与调用方重建共用，
/// 保证 byte-identical）。
///
/// 0 技能 = 显式占位行（目录缺失或无有效技能均落到此行——不静默成空段）。
#[must_use]
pub fn segment_content(skills: &[Skill]) -> String {
    if skills.is_empty() {
        return "技能：（无——未发现有效技能；放置 <id>/SKILL.md 后 /reload 生效）".into();
    }
    let user = skills
        .iter()
        .filter(|s| s.source == SkillSource::User)
        .count();
    let workspace = skills.len() - user;
    let mut out = format!(
        "技能：共 {} 个（user {user} + workspace {workspace}；/reload 热重载）",
        skills.len()
    );
    for s in skills {
        let _ = write!(
            out,
            "\n### skill {}（{}）\n{}",
            s.id,
            s.source.label(),
            s.content
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 在技能根下建一个合法技能。
    fn make_skill(root: &Path, id: &str, content: &str) -> PathBuf {
        let dir = root.join(id);
        fs::create_dir_all(&dir).expect("建技能目录");
        fs::write(dir.join(SKILL_FILE), content).expect("写 SKILL.md");
        dir
    }

    /// 规则表：两层扫描、用户级在前、同级按字典序（确定性）。
    #[test]
    fn discover_scans_user_then_workspace_sorted() {
        let home = tempfile::tempdir().expect("home");
        let ws = tempfile::tempdir().expect("ws");
        let user_root = home.path().join("skills");
        let ws_root = ws.path().join(SKILLS_DIR_REL);
        make_skill(&user_root, "zskill", "用户级\n");
        make_skill(&user_root, "askill", "用户级 A\n");
        make_skill(&ws_root, "mskill", "工作区级\n");
        let roots = SkillRoots {
            user: Some(user_root),
            workspace: Some(ws_root),
            extra: Vec::new(),
        };
        let scan = discover(&roots);
        assert!(scan.errors.is_empty(), "{:?}", scan.errors);
        let ids: Vec<String> = scan.skills.iter().map(|s| s.label()).collect();
        assert_eq!(
            ids,
            vec!["user/askill", "user/zskill", "workspace/mskill"],
            "用户级在前 + 同级字典序：{ids:?}"
        );
        assert_eq!(scan.skills[0].source, SkillSource::User);
        assert_eq!(scan.skills[2].source, SkillSource::Workspace);
        assert!(scan.skills[2].path.ends_with(SKILL_FILE));
    }

    /// 规则表：目录缺失 = 0 技能（合法，无错误清单——Issue #99 §4.5）。
    #[test]
    fn missing_dirs_are_zero_skills_and_legal() {
        let scan = discover(&SkillRoots::default());
        assert!(scan.skills.is_empty());
        assert!(
            scan.errors.is_empty(),
            "缺失不得进错误清单：{:?}",
            scan.errors
        );
        let ws = tempfile::tempdir().expect("ws");
        let scan2 = discover(&SkillRoots {
            user: None,
            workspace: Some(ws.path().join(SKILLS_DIR_REL)),
            extra: Vec::new(),
        });
        assert!(scan2.skills.is_empty());
        assert!(scan2.errors.is_empty());
    }

    /// 规则表：根存在但不可读（文件冒充目录 ⇒ ENOTDIR）⇒ 跳过 + 清单（fail-loud）。
    #[test]
    fn unreadable_root_is_listed_fail_loud() {
        let d = tempfile::tempdir().expect("tmp");
        let root = d.path().join("skills");
        fs::write(&root, "不是目录").expect("用文件冒充技能根");
        let scan = discover(&SkillRoots {
            user: Some(root.clone()),
            workspace: None,
            extra: Vec::new(),
        });
        assert!(scan.skills.is_empty());
        assert_eq!(scan.errors.len(), 1);
        assert!(
            scan.errors[0].contains("技能根目录不可读"),
            "{}",
            scan.errors[0]
        );
        assert!(
            scan.errors[0].contains(&root.display().to_string()),
            "{}",
            scan.errors[0]
        );
    }

    /// 规则表：`<id>` 不是目录 ⇒ 跳过 + 清单；其余技能不中断（fail-loud 不 fail-all）。
    #[test]
    fn stray_entry_skipped_without_interrupting_others() {
        let root = tempfile::tempdir().expect("root");
        fs::write(root.path().join("stray.md"), "野文件").expect("野文件");
        make_skill(root.path(), "good", "好技能\n");
        let scan = discover(&SkillRoots {
            user: Some(root.path().to_path_buf()),
            workspace: None,
            extra: Vec::new(),
        });
        assert_eq!(scan.skills.len(), 1, "好技能不受影响");
        assert_eq!(scan.skills[0].id, "good");
        assert_eq!(scan.errors.len(), 1);
        assert!(
            scan.errors[0].contains("不是目录，已跳过") && scan.errors[0].contains("stray.md"),
            "{}",
            scan.errors[0]
        );
    }

    /// 规则表：缺 SKILL.md / 非常规 SKILL.md / 读取失败（非 UTF-8）逐类进清单。
    #[test]
    fn missing_and_unreadable_skill_files_are_listed() {
        let root = tempfile::tempdir().expect("root");
        // ① 目录无 SKILL.md
        fs::create_dir_all(root.path().join("empty-skill")).expect("空目录");
        // ② SKILL.md 是目录（非常规文件）
        let fake = root.path().join("fake-skill");
        fs::create_dir_all(fake.join(SKILL_FILE)).expect("SKILL.md 为目录");
        // ③ SKILL.md 非 UTF-8（读取失败 InvalidData）
        let bin = make_skill(root.path(), "bin-skill", "");
        fs::write(bin.join(SKILL_FILE), [0xff, 0xfe, 0x01]).expect("写非 UTF-8 字节");
        // ④ 合法技能做对照
        make_skill(root.path(), "good", "ok\n");
        let scan = discover(&SkillRoots {
            user: Some(root.path().to_path_buf()),
            workspace: None,
            extra: Vec::new(),
        });
        assert_eq!(scan.skills.len(), 1, "只收合法技能：{:?}", scan.skills);
        assert_eq!(scan.skills[0].id, "good");
        assert_eq!(scan.errors.len(), 3, "{:?}", scan.errors);
        assert!(
            scan.errors
                .iter()
                .any(|e| e.contains("缺失或非常规文件") && e.contains("empty-skill")),
            "{:?}",
            scan.errors
        );
        assert!(
            scan.errors
                .iter()
                .any(|e| e.contains("缺失或非常规文件") && e.contains("fake-skill")),
            "{:?}",
            scan.errors
        );
        assert!(
            scan.errors
                .iter()
                .any(|e| e.contains("读取失败已跳过") && e.contains("bin-skill")),
            "{:?}",
            scan.errors
        );
    }

    /// 裁定：两根同径 ⇒ 只扫一次（防同目录双计）。
    #[test]
    fn identical_roots_are_scanned_once() {
        let d = tempfile::tempdir().expect("tmp");
        let root = d.path().join("skills");
        make_skill(&root, "only", "内容\n");
        let same = root.clone();
        let scan = discover(&SkillRoots {
            user: Some(root.clone()),
            workspace: Some(same),
            extra: Vec::new(),
        });
        assert_eq!(scan.skills.len(), 1, "同径只扫一次：{:?}", scan.skills);
        assert_eq!(scan.skills[0].source, SkillSource::User);
    }

    /// TC-A6-1：reload diff——新增/删除/修改三类逐项判定（按 SKILL.md 路径为键）。
    #[test]
    fn tc_a6_1_reload_diff_added_removed_modified() {
        let d = tempfile::tempdir().expect("tmp");
        let root = d.path().join("skills");
        make_skill(&root, "keep", "不变\n");
        make_skill(&root, "edit", "旧内容\n");
        make_skill(&root, "gone", "将被删除\n");
        let roots = SkillRoots {
            user: Some(root.clone()),
            workspace: None,
            extra: Vec::new(),
        };
        let mut lib = SkillLibrary::discover(&roots);
        assert_eq!(lib.count(), 3);

        // 循环中变更：修改 edit、删 gone、增 fresh。
        fs::write(root.join("edit").join(SKILL_FILE), "新内容\n").expect("修改");
        fs::remove_dir_all(root.join("gone")).expect("删除");
        make_skill(&root, "fresh", "新技能\n");
        let report = lib.reload(&roots);

        assert_eq!(report.count, 3, "重载后 3 个：keep/edit/fresh");
        assert_eq!(report.added, vec!["user/fresh".to_string()]);
        assert_eq!(report.removed, vec!["user/gone".to_string()]);
        assert_eq!(report.modified, vec!["user/edit".to_string()]);
        assert!(report.errors.is_empty());
        // 库被替换为新集（清缓存语义）。
        assert_eq!(lib.count(), report.count);
        assert!(lib.skills().iter().any(|s| s.id == "fresh"));
        assert!(!lib.skills().iter().any(|s| s.id == "gone"));
        assert!(
            lib.skills()
                .iter()
                .any(|s| s.id == "edit" && s.content == "新内容\n"),
            "修改后的内容进入库"
        );
        // 摘要含三类与逐条目。
        let s = report.summary();
        assert!(
            s.contains("⟳ 技能热重载：新增 1、删除 1、修改 1（共 3 个）"),
            "{s}"
        );
        assert!(s.contains("+ user/fresh"), "{s}");
        assert!(s.contains("- user/gone"), "{s}");
        assert!(s.contains("~ user/edit"), "{s}");
    }

    /// TC-A6-1（负向面）：reload 无变化 ⇒ 明确「无变化」行（不静默）；错误清单随 reload 刷新。
    #[test]
    fn reload_no_change_and_error_refresh() {
        let d = tempfile::tempdir().expect("tmp");
        let root = d.path().join("skills");
        make_skill(&root, "a", "甲\n");
        fs::write(root.join("bad.txt"), "野文件").expect("野文件");
        let roots = SkillRoots {
            user: Some(root.clone()),
            workspace: None,
            extra: Vec::new(),
        };
        let mut lib = SkillLibrary::discover(&roots);
        assert_eq!(lib.count(), 1);
        assert_eq!(lib.errors().len(), 1, "初扫错误：{:?}", lib.errors());

        // 无变化重载：diff 空、错误清单原样保留。
        let report = lib.reload(&roots);
        assert_eq!(
            report.summary(),
            format!("⟳ 技能热重载：无变化（共 1 个）\n  ⚠ {}", lib.errors()[0]),
            "无变化行 + 错误回显：{}",
            report.summary()
        );
        assert!(report.added.is_empty() && report.removed.is_empty() && report.modified.is_empty());
        assert_eq!(report.errors, lib.errors());

        // 修好野文件后重载：错误清单清空（刷新语义，不残留）。
        fs::remove_file(root.join("bad.txt")).expect("清理野文件");
        let report2 = lib.reload(&roots);
        assert!(
            report2.errors.is_empty(),
            "修好后清单清空：{:?}",
            report2.errors
        );
        assert!(lib.errors().is_empty());
    }

    /// 跨层同 id：两条目独立（路径为键），diff 不互混。
    #[test]
    fn same_id_across_layers_are_distinct_entries() {
        let home = tempfile::tempdir().expect("home");
        let ws = tempfile::tempdir().expect("ws");
        make_skill(&home.path().join("skills"), "dup", "用户级\n");
        make_skill(&ws.path().join(SKILLS_DIR_REL), "dup", "工作区级\n");
        let roots = SkillRoots {
            user: Some(home.path().join("skills")),
            workspace: Some(ws.path().join(SKILLS_DIR_REL)),
            extra: Vec::new(),
        };
        let mut lib = SkillLibrary::discover(&roots);
        assert_eq!(lib.count(), 2, "同 id 双层并存：{:?}", lib.skills());
        let labels: Vec<String> = lib.skills().iter().map(Skill::label).collect();
        assert_eq!(labels, vec!["user/dup", "workspace/dup"]);
        // 只改用户级内容 ⇒ 修改只报 user/dup。
        fs::write(
            home.path().join("skills").join("dup").join(SKILL_FILE),
            "用户级改\n",
        )
        .expect("修改用户级");
        let report = lib.reload(&roots);
        assert_eq!(report.modified, vec!["user/dup".to_string()]);
        assert!(report.added.is_empty() && report.removed.is_empty());
    }

    /// segment_content：0 技能占位行；N 技能头行 + 逐条原文（TC-A6-2 数据侧）。
    #[test]
    fn segment_content_empty_and_populated() {
        let empty = segment_content(&[]);
        assert!(
            empty.contains("（无——未发现有效技能") && empty.contains("/reload 生效"),
            "0 技能 = 显式占位（不静默成空段）：{empty}"
        );
        let user_skill = Skill {
            id: "docx".into(),
            source: SkillSource::User,
            path: PathBuf::from("/h/.soxbot/skills/docx/SKILL.md"),
            content: "文档技能\n".into(),
        };
        let ws_skill = Skill {
            id: "repo".into(),
            source: SkillSource::Workspace,
            path: PathBuf::from("/w/.soxbot/skills/repo/SKILL.md"),
            content: "仓库技能\n".into(),
        };
        let text = segment_content(&[user_skill, ws_skill]);
        assert!(
            text.starts_with("技能：共 2 个（user 1 + workspace 1；/reload 热重载）"),
            "{text}"
        );
        assert!(
            text.contains("### skill docx（user）\n文档技能\n"),
            "{text}"
        );
        assert!(
            text.contains("### skill repo（workspace）\n仓库技能\n"),
            "{text}"
        );
    }

    /// SkillSource/Skill 标签与访问器（构造面完整可达）。
    #[test]
    fn source_labels_and_skill_label() {
        assert_eq!(SkillSource::User.label(), "user");
        assert_eq!(SkillSource::Workspace.label(), "workspace");
        let s = Skill {
            id: "x".into(),
            source: SkillSource::Workspace,
            path: PathBuf::from("/p/SKILL.md"),
            content: String::new(),
        };
        assert_eq!(s.label(), "workspace/x");
    }

    /// 裁定：非 UTF-8 目录名按 lossy 归一（id 可显示；路径保留原名）。
    /// ⚠ macOS APFS 拒绝非 UTF-8 文件名（errno 92）——本用例仅 Linux 可建夹具。
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn non_utf8_dir_name_is_lossy_but_kept() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt as _;
        let root = tempfile::tempdir().expect("root");
        let dir = root.path().join(OsStr::from_bytes(b"bad-\xff-id"));
        fs::create_dir_all(&dir).expect("建非 UTF-8 目录");
        fs::write(dir.join(SKILL_FILE), "内容\n").expect("写 SKILL.md");
        let scan = discover(&SkillRoots {
            user: Some(root.path().to_path_buf()),
            workspace: None,
            extra: Vec::new(),
        });
        assert_eq!(
            scan.skills.len(),
            1,
            "{:?} / {:?}",
            scan.skills,
            scan.errors
        );
        assert_eq!(scan.skills[0].id, "bad-\u{fffd}-id", "lossy 替换无效字节");
        assert!(scan.errors.is_empty(), "{:?}", scan.errors);
    }

    /// SkillRoots::from_layout：生产装配形状（soxbot 根 + workspace 两级）。
    #[test]
    fn from_layout_shapes() {
        let roots = SkillRoots::from_layout(Path::new("/h/.soxbot"), Path::new("/w"));
        assert_eq!(roots.user.as_deref(), Some(Path::new("/h/.soxbot/skills")));
        assert_eq!(
            roots.workspace.as_deref(),
            Some(Path::new("/w/.soxbot/skills"))
        );
        assert_eq!(SKILLS_DIR_REL, ".soxbot/skills");
        assert_eq!(SKILL_FILE, "SKILL.md");
    }
}
