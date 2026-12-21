//! 技能发现与热重载（Issue #99 决策 A-3：最小技能发现，服务 `/reload`）。
//!
//! 发现规则表（★ 写死，Issue #99 §4.2「技能发现契约」）：
//!
//! | 位置 | 路径 | 行为 |
//! |------|------|------|
//! | 官方层 | `<soxbot 根>/skills/official/<id>/SKILL.md` | 由 `soxbot update skills` 拉取（D1） |
//! | 社区层 | `<soxbot 根>/skills/community/<id>/SKILL.md` | 目录保留（O4）；缺失 = 0 技能 |
//! | 用户级 | `<soxbot 根>/skills/user/<id>/SKILL.md` | 根目录缺失 = 0 技能（**合法**，静默） |
//! | 用户级（平铺旧布局） | `<soxbot 根>/skills/<id>/SKILL.md` | 仍扫为 `user` 层（D6=A 兼容） |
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
    /// 内置只读层（#162：随版本嵌入，不可改；`/skill copy` 可复制到用户层再改）。
    ///
    /// **S3 会移除本层**（D1=1B 推翻 #162：改由 `official/` 可更新层提供）。
    Builtin,
    /// 官方层（`~/.soxbot/skills/official/`；由 `soxbot update skills` 拉取更新，D1）。
    Official,
    /// 社区层（`~/.soxbot/skills/community/`；目录结构保留，拉取暂不实现，O4）。
    Community,
    /// 用户级 `~/.soxbot/skills/`：`user/` 子目录 + 平铺旧布局 `<id>/SKILL.md`（D6=A）。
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
            SkillSource::Builtin => "builtin",
            SkillSource::Official => "official",
            SkillSource::Community => "community",
            SkillSource::User => "user",
            SkillSource::Workspace => "workspace",
            SkillSource::Extra => "extra",
        }
    }
}

/// 用户技能根下的分层子目录名（D1：`official/` 官方、`community/` 社区、`user/` 用户）。
pub const LAYER_DIR_OFFICIAL: &str = "official";
/// 用户技能根下的社区层子目录名。
pub const LAYER_DIR_COMMUNITY: &str = "community";
/// 用户技能根下的用户层子目录名。
pub const LAYER_DIR_USER: &str = "user";
/// 用户技能根下的三个保留子目录名（平铺扫描时跳过，由 [`scan_user_root`] 分层扫描）。
pub const LAYER_SUBDIRS: [&str; 3] = [LAYER_DIR_OFFICIAL, LAYER_DIR_COMMUNITY, LAYER_DIR_USER];

/// 一个已发现的技能（SKILL.md 内容已读入；读取失败者不进结果，只进错误清单）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    /// 技能 id = 目录名（非 UTF-8 目录名按 lossy 归一，路径仍保留原名）。
    ///
    /// ★ **唯一标识**：目录名是稳定键 ⇒ `skill` 工具与 `<location>` 都用它。
    pub id: String,
    pub source: SkillSource,
    /// SKILL.md 路径（diff 的判据键）。
    pub path: PathBuf,
    /// SKILL.md 原文（不重排、不加围栏）。
    pub content: String,
    /// frontmatter `name`（缺省 `None` ⇒ 展示名回落 [`Skill::display_name`]。
    /// **仅供展示**——引用一律用 [`Skill::id`]。
    pub name: Option<String>,
    /// 渐进披露索引用的**一行描述**（#168）：frontmatter `description` →
    /// `> **用途**：…` → 首个标题 → id（始终非空；已压空白、已截断）。
    pub description: String,
}

impl Skill {
    /// 报告/段文本中的条目标签：`<层>/<id>`。
    #[must_use]
    pub fn label(&self) -> String {
        format!("{}/{}", self.source.label(), self.id)
    }

    /// 展示名（frontmatter `name` 优先；缺省 = `id`）。
    #[must_use]
    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }

    /// 从 SKILL.md 原文构造（frontmatter 解析 + 描述回落的**单一入口**）。
    #[must_use]
    pub fn from_content(
        id: impl Into<String>,
        source: SkillSource,
        path: PathBuf,
        content: impl Into<String>,
    ) -> Self {
        let id = id.into();
        let content = content.into();
        let (name, description) = parse_frontmatter(&content);
        let description = match description {
            Some(d) => normalize_description(&d),
            None => derive_description(&content, &id),
        };
        Self {
            id,
            source,
            path,
            content,
            name: name.filter(|n| !n.trim().is_empty()),
            description,
        }
    }
}

/// 描述长度上限（字符数；超限截断加 `…`）——列表是索引，正文走 `skill` 工具。
pub const DESCRIPTION_MAX_CHARS: usize = 300;

// ───────────────────── 渐进披露元数据（#168）─────────────────────
//
// 层 4 只列 `name` / `description` / `location`（正文改用 `skill` 工具按需读取）⇒
// 索引质量全押在 description 上，因此这里给出「frontmatter 优先 + 旧格式回落」
// 的**单一解析入口**（[`Skill::from_content`]）。frontmatter 形状与 pi / Claude Code
// 同款（`--- name: … description: … ---`），两者都靠它做二层索引。

/// 解析 YAML frontmatter 的 `name` / `description`（只认这两个键，其余忽略）。
///
/// 支持：单行值、引号值、`>` / `|` 块标量（含 `>-` / `|-`）。
/// 无 frontmatter / 无这两个键 ⇒ `None`。
fn parse_frontmatter(content: &str) -> (Option<String>, Option<String>) {
    let rest: Vec<&str> = content.lines().skip(1).collect();
    if content.lines().next().map(str::trim) != Some("---") {
        return (None, None);
    }
    let mut name = None;
    let mut description = None;
    let mut i = 0;
    while i < rest.len() {
        let line = rest[i];
        if line.trim() == "---" {
            break; // 闭合
        }
        // 顶层键（无前导空白）；缩进行属于上一键的块标量。
        if line.starts_with([' ', '\t']) {
            i += 1;
            continue;
        }
        let Some((key, raw)) = line.split_once(':') else {
            i += 1;
            continue;
        };
        let key = key.trim();
        if key != "name" && key != "description" {
            i += 1;
            continue;
        }
        let raw = raw.trim();
        let value = if matches!(raw, ">" | ">-" | "|" | "|-") {
            let literal = raw.starts_with('|');
            let mut block = String::new();
            let mut j = i + 1;
            while j < rest.len() {
                let l = rest[j];
                if l.trim() == "---" || (!l.is_empty() && !l.starts_with([' ', '\t'])) {
                    break;
                }
                let s = l.trim();
                if literal {
                    block.push_str(s);
                    block.push('\n');
                } else {
                    if !block.is_empty() {
                        block.push(' ');
                    }
                    block.push_str(s);
                }
                j += 1;
            }
            i = j; // 已消费到块尾
            block
        } else {
            i += 1;
            strip_quotes(raw).to_string()
        };
        if key == "name" {
            name = Some(value);
        } else {
            description = Some(value);
        }
    }
    (name, description)
}

/// 去掉包裹的成对单/双引号（YAML 标量）。
fn strip_quotes(s: &str) -> &str {
    let b = s.as_bytes();
    if b.len() >= 2
        && ((b[0] == b'"' && b[b.len() - 1] == b'"') || (b[0] == b'\'' && b[b.len() - 1] == b'\''))
    {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

/// 压空白 + 截断（列表是索引；正文走 `skill` 工具）。
fn normalize_description(raw: &str) -> String {
    let flat = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= DESCRIPTION_MAX_CHARS {
        return flat;
    }
    let mut out: String = flat.chars().take(DESCRIPTION_MAX_CHARS).collect();
    out.push('…');
    out
}

/// frontmatter 用途标记（**机器解析协议**，非 UI 文案 —— 不入文案表；
/// 改它 = 改 SKILL.md 格式契约）。
const PURPOSE_MARKER: &str = "**用途**：";

/// 无 frontmatter 时的描述回落：首个标题 + `> **用途**：…` → 首个标题 → id。
///
/// 兼容 #162 时期的内置技能写法（当时靠标题 + 引用行表达用途），不强迫迁移。
fn derive_description(content: &str, id: &str) -> String {
    let body = strip_frontmatter(content);
    let mut title = None;
    let mut purpose = None;
    for line in body.lines() {
        let t = line.trim();
        if title.is_none() && t.starts_with('#') {
            title = Some(t.trim_start_matches('#').trim().to_string());
        } else if purpose.is_none()
            && let Some((_, rest)) = t.split_once(PURPOSE_MARKER)
        {
            purpose = Some(rest.trim().trim_end_matches(['。', '.']).to_string());
        }
        if title.is_some() && purpose.is_some() {
            break;
        }
    }
    let derived = match (title, purpose) {
        (Some(t), Some(p)) => format!("{t}：{p}。"),
        (Some(t), None) => t,
        (None, Some(p)) => format!("{p}。"),
        (None, None) => id.to_string(),
    };
    normalize_description(&derived)
}

/// 剥掉 frontmatter 块（无则原文返回）。
fn strip_frontmatter(content: &str) -> &str {
    if content.lines().next().map(str::trim) != Some("---") {
        return content;
    }
    // 偏移 = 已跳过行的累计长度；闭合 `---` 行**自身**也须跳过（T5-D 实测：
    // 旧实现把闭合行留在正文里——消费方恰好不匹配 `#`/`**用途**` 才未暴露）。
    let mut offset = content.lines().next().map_or(0, |l| l.len() + 1); // 跳过首行 `---`
    for line in content.lines().skip(1) {
        let hit = line.trim() == "---";
        offset += line.len() + 1; // 行 + '\n'
        if hit {
            return content.get(offset..).unwrap_or("");
        }
    }
    content
}

/// 文本 → XML 文本节点逸出（`<description>` 里可能出现 `<`/`&`）。
#[must_use]
pub fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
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

/// 按规则表扫描技能根目录。
///
/// 层序（确定性）：内置（#162）→ official → community → user（`user/` 子目录 + 平铺旧布局）
/// → workspace → extra；同级按目录名字典序。
#[must_use]
pub fn discover(roots: &SkillRoots) -> Scan {
    let mut scan = Scan::default();
    // #162：内置只读层最前（随版本嵌入，不可改；S3 移除）。
    super::builtin_skills::inject(&mut scan);
    if let Some(user) = roots.user.as_deref() {
        scan_user_root(user, &mut scan);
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

/// 扫描用户级技能根：三个保留子目录各自成层 + 平铺旧布局仍扫为 `user`（D1/D6=A）。
///
/// - `<user>/official/<id>/SKILL.md` ⇒ [`SkillSource::Official`]
/// - `<user>/community/<id>/SKILL.md` ⇒ [`SkillSource::Community`]
/// - `<user>/user/<id>/SKILL.md` ⇒ [`SkillSource::User`]
/// - `<user>/<id>/SKILL.md`（平铺旧布局，D6=A 兼容）⇒ [`SkillSource::User`]
///
/// 子目录缺失 = 0 技能（合法，静默）；平铺扫描跳过三个保留子目录与点前缀条目
/// （`.registry.json` / `.official.json` 等元数据文件不进错误清单）。
fn scan_user_root(user: &Path, scan: &mut Scan) {
    scan_root(&user.join(LAYER_DIR_OFFICIAL), SkillSource::Official, scan);
    scan_root(&user.join(LAYER_DIR_COMMUNITY), SkillSource::Community, scan);
    scan_root(&user.join(LAYER_DIR_USER), SkillSource::User, scan);
    // 平铺旧布局：跳过保留子目录与点前缀条目（元数据文件）。
    scan_root_filtered(
        user,
        SkillSource::User,
        scan,
        |name| !LAYER_SUBDIRS.contains(&name) && !name.starts_with('.'),
    );
}

/// 扫描单个根目录：缺失 = 0 技能（合法）；坏条目跳过 + 清单（不中断其余）。
fn scan_root(root: &Path, source: SkillSource, scan: &mut Scan) {
    scan_root_filtered(root, source, scan, |_| true);
}

/// 带条目名过滤的扫描（`keep` = 该条目名是否参与扫描；不通过者静默跳过）。
fn scan_root_filtered(
    root: &Path,
    source: SkillSource,
    scan: &mut Scan,
    keep: impl Fn(&str) -> bool,
) {
    if !root.exists() {
        return; // 目录缺失 = 0 技能（合法，Issue #99 §4.5）
    }
    let entries = match fs::read_dir(root) {
        Ok(rd) => rd,
        Err(err) => {
            scan.errors.push(crate::i18n::Key::SklRootUnreadable.render(
                crate::i18n::Lang::Zh,
                &[&root.display().to_string(), &err.to_string()],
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
        if !keep(&id) {
            continue;
        }
        if !path.is_dir() {
            scan.errors.push(
                crate::i18n::Key::SklNotDir
                    .render(crate::i18n::Lang::Zh, &[&path.display().to_string()]),
            );
            continue;
        }
        let skill_md = path.join(SKILL_FILE);
        if !skill_md.is_file() {
            scan.errors.push(
                crate::i18n::Key::SklNotFile
                    .render(crate::i18n::Lang::Zh, &[&skill_md.display().to_string()]),
            );
            continue;
        }
        match fs::read_to_string(&skill_md) {
            Ok(content) => scan
                .skills
                .push(Skill::from_content(id, source, skill_md, content)),
            Err(err) => scan.errors.push(crate::i18n::Key::SklReadSkipped.render(
                crate::i18n::Lang::Zh,
                &[&skill_md.display().to_string(), &err.to_string()],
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
    pub fn summary(&self, lang: crate::i18n::Lang) -> String {
        use crate::i18n::Key;
        let mut parts: Vec<String> = Vec::new();
        if !self.added.is_empty() {
            parts.push(Key::SklReloadAdded.render(lang, &[&self.added.len().to_string()]));
        }
        if !self.removed.is_empty() {
            parts.push(Key::SklReloadRemoved.render(lang, &[&self.removed.len().to_string()]));
        }
        if !self.modified.is_empty() {
            parts.push(Key::SklReloadModified.render(lang, &[&self.modified.len().to_string()]));
        }
        let count = self.count.to_string();
        let head = if parts.is_empty() {
            Key::SklReloadNoChange.render(lang, &[&count])
        } else {
            Key::SklReloadSummary.render(lang, &[&parts.join("、"), &count])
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

    /// **#150**：指令名精确查找（显式调用 `/<name>` 的真源）。
    ///
    /// **内置别名（ADR-043 起）**：短命令 → 全名的一层**单向**映射
    /// （`debug → systematic-debug`）。裁定要点：
    ///
    /// - `review` **不**进别名表——`code-review` / `pr-review` 一对二，按业主裁定 C
    ///   保持 fail-loud 报 NotFound（可用清单自带全名，用户点名消除歧义）；
    /// - `plan` **不**进别名表——ADR-043 将 `/plan` 收归会话模式命令（内置命令
    ///   优先于技能降级）；规划技能仍可 `/socratic-plan` 点名直达；
    /// - **精确 id 优先**：若存在 id 恰为别名名的技能（如用户自建 `debug.md`），
    ///   精确命中胜出，别名**不**生效——自定义技能不被内置别名静默遮蔽；
    /// - 别名解析只发生在**精确未命中**之后：`/debug` ⇒ 转查 `systematic-debug`；
    ///   目标歧义（同 id 跨层）仍按原样报 `Ambiguous`，不静默取第一个。
    ///
    /// 判定（与 #150 §4.2 完全一致——**不猜、不静默取第一个**）：
    ///
    /// - **1 命中** ⇒ `Ok(&Skill)`（可注入）；
    /// - **0 命中** ⇒ `Err(NotFound)`，`available` = 全部技能标签（fail-loud：AC-3）；
    /// - **≥2 命中**（同 id 跨层并存，**合法**且不合并不覆盖——见模块头注）⇒
    ///   `Err(Ambiguous)`，`candidates` = **带来源**的 [`Skill::label`]（AC-11）。
    ///
    /// 同 id 并存时**不**按「user 在前」静默取第一个：显式调用是用户点名，
    /// 取错技能会真发错内容 ⇒ fail-loud 让用户用 `--skill` 或改名消除歧义。
    pub fn find(&self, id: &str) -> Result<&Skill, SkillLookupError> {
        let hits: Vec<&Skill> = self.skills.iter().filter(|s| s.id == id).collect();
        let hits = match hits.as_slice() {
            // 精确未命中 ⇒ 尝试别名（只认内置表；见上注）。
            [] => {
                let resolved = SKILL_ALIASES
                    .iter()
                    .find(|(alias, _)| *alias == id)
                    .map(|(_, target)| *target);
                match resolved {
                    Some(target) => self.skills.iter().filter(|s| s.id == target).collect(),
                    None => hits,
                }
            }
            _ => hits,
        };
        match hits.as_slice() {
            [one] => Ok(one),
            [] => Err(SkillLookupError::NotFound {
                id: id.to_string(),
                available: self.skills.iter().map(Skill::label).collect(),
            }),
            many => Err(SkillLookupError::Ambiguous {
                id: id.to_string(),
                candidates: many.iter().map(|s| s.label()).collect(),
            }),
        }
    }
}

/// **内置技能短名别名表**（业主裁定：core 层单点真源；`/debug` 直达）。
///
/// - 只列**一对一**映射；`review`（一对二歧义）按裁定**不**入表；
/// - `plan` **不入表**（ADR-043：`/plan` 收归会话模式命令，内置命令优先于
///   技能降级——否则技能注入面会遮蔽模式切换）；
/// - 仅内置技能参与；用户/工作区自定义技能不受别名影响（精确 id 优先，
///   见 [`SkillLibrary::find`]）；
/// - 补全面（cli 侧 `TuiCommandCompletions`）**同源**读本表——不另抄一份；
/// - `plan` **不入表**（ADR-043 #186：`/plan` 收归会话模式命令——内置命令优先
///   于技能降级；技能直达用 `/socratic-plan`）。
pub const SKILL_ALIASES: &[(&str, &str)] = &[("debug", "systematic-debug")];

/// **#150**：技能查找失败面（fail-loud 的载体；调用方应回显给用户）。
///
/// 两个变体都**携带可用信息**：`NotFound.available` 供「未命中」时列出可选项，
/// `Ambiguous.candidates` 供「同 id 跨层」时列出**带来源**候选（AC-3 / AC-11）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillLookupError {
    /// 无同名技能。`available` = 全部技能标签（`<层>/<id>`；可为空 = 无任何技能）。
    NotFound {
        /// 用户输入的技能名（回显用）。
        id: String,
        /// 可用技能标签清单（[`Skill::label`] 口径：`user/demo`）。
        available: Vec<String>,
    },
    /// 同名技能并存（同 id 跨层，**合法**）——不猜，让用户消除歧义。
    Ambiguous {
        /// 用户输入的技能名（回显用）。
        id: String,
        /// 带来源的候选（`user/dup` / `workspace/dup`）。
        candidates: Vec<String>,
    },
}

impl SkillLookupError {
    /// 面向用户的 fail-loud 文案（AC-3 / AC-10 / AC-11 的载体）。
    ///
    /// `extra` = 调用方追加的提示（如 #150 要求的**内置命令清单**——防「打错内置
    /// 命令被带到技能目录」，AC-10）；空则不加尾注。
    #[must_use]
    pub fn message(&self, lang: crate::i18n::Lang, extra: &str) -> String {
        use crate::i18n::Key;
        let tail = if extra.is_empty() {
            String::new()
        } else {
            Key::SklLookupTail.render(lang, &[extra])
        };
        match self {
            SkillLookupError::NotFound { id, available } if available.is_empty() => {
                Key::SklNotFoundEmpty.render(lang, &[id, &tail])
            }
            SkillLookupError::NotFound { id, available } => {
                Key::SklNotFound.render(lang, &[id, &available.join(" "), &tail])
            }
            SkillLookupError::Ambiguous { id, candidates } => {
                Key::SklAmbiguous.render(lang, &[id, &candidates.join(" "), &tail])
            }
        }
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
/// 层 4 技能段（#168 渐进披露）：**只列索引**（name / description / location），
/// 正文改用 `skill` 工具按需读取——不再把 SKILL.md 全文内联进前缀。
///
/// - 0 技能 = 显式占位行（目录缺失或无有效技能均落到此行——不静默成空段）；
/// - `skill_tool_available=false`（角色策略/CLI 关了该组）⇒ 提示语变体，**并如实说明
///   无加载手段**（不得让模型假装按技能执行）；
/// - `location` = `skill:<id>`（**不暴露宿主绝对路径**；内置技能根本没在磁盘上）。
#[must_use]
pub fn segment_content(skills: &[Skill], skill_tool_available: bool) -> String {
    if skills.is_empty() {
        return "Skills: (none — no valid skills discovered; drop an <id>/SKILL.md then run /reload)"
            .into();
    }
    // #162 + D1：各层计数（official/community/user/workspace+extra）。
    let builtin = skills
        .iter()
        .filter(|s| s.source == SkillSource::Builtin)
        .count();
    let official = skills
        .iter()
        .filter(|s| s.source == SkillSource::Official)
        .count();
    let community = skills
        .iter()
        .filter(|s| s.source == SkillSource::Community)
        .count();
    let user = skills
        .iter()
        .filter(|s| s.source == SkillSource::User)
        .count();
    let other = skills.len() - builtin - official - community - user;
    let mut out = format!(
        "Skills: {} total (builtin {builtin} + official {official} + community {community} + user {user} + workspace/extra {other}; /reload hot-reloads)",
        skills.len()
    );
    out.push_str("\n\nThe following skills provide task-specific guidance.");
    if skill_tool_available {
        out.push_str(concat!(
            "\nWhen a task matches a skill's description, read that skill in full with the `skill` tool first, ",
            "then follow its instructions (simple edits need no skill — never use a skill just to use one)."
        ));
    } else {
        out.push_str(concat!(
            "\n★ The `skill` tool is **not available** in this session (disabled by role policy or CLI flag) ",
            "— you cannot read skill bodies; this list is reference only, never claim to have followed a skill."
        ));
    }
    out.push_str("\nRelative paths inside a skill file resolve against that SKILL.md's directory.");
    out.push_str(
        "\nSkills provide method guidance only and **do not override** the priority of the base prompt \
         or project context files.",
    );
    out.push_str("\n\n<available_skills>");
    for s in skills {
        let _ = write!(
            out,
            "\n  <skill>\n    <name>{}</name>\n    <description>{}</description>\n    <location>skill:{}</location>\n  </skill>",
            escape_xml(s.display_name()),
            escape_xml(&s.description),
            escape_xml(&s.id)
        );
    }
    out.push_str("\n</available_skills>");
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
            vec![
                "builtin/socratic-plan",
                "builtin/code-review",
                "builtin/pr-review",
                "builtin/git-skillset",
                "builtin/systematic-debug",
                "builtin/subagent-orchestration",
                "builtin/to-backlog",
                "user/askill",
                "user/zskill",
                "workspace/mskill",
            ],
            "内置在前 + 用户级在前 + 同级字典序：{ids:?}"
        );
        // #162：内置 7 项在最前，user/workspace 从 index 7 起。
        assert_eq!(scan.skills[7].source, SkillSource::User);
        assert_eq!(scan.skills[9].source, SkillSource::Workspace);
        assert!(scan.skills[2].path.ends_with(SKILL_FILE));
    }

    /// 规则表：目录缺失 = 0 技能（合法，无错误清单——Issue #99 §4.5）。
    #[test]
    fn missing_dirs_are_zero_skills_and_legal() {
        let scan = discover(&SkillRoots::default());
        // #162：内置层始终存在（7 项）；只检查无 user/workspace/extra 技能。
        assert!(scan.skills.iter().all(|s| s.source == SkillSource::Builtin));
        assert_eq!(scan.skills.len(), 7, "内置 7 项");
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
        assert!(
            scan2
                .skills
                .iter()
                .all(|s| s.source == SkillSource::Builtin)
        );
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
        assert!(scan.skills.iter().all(|s| s.source == SkillSource::Builtin));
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
        // #162：7 内置 + 1 好技能 = 8。
        assert_eq!(scan.skills.len(), 8, "好技能不受影响 + 7 内置");
        assert_eq!(scan.skills[7].id, "good");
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
        assert_eq!(
            scan.skills.len(),
            8,
            "只收合法技能 + 7 内置：{:?}",
            scan.skills
        );
        assert_eq!(scan.skills[7].id, "good");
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
        assert_eq!(
            scan.skills.len(),
            8,
            "同径只扫一次 + 7 内置：{:?}",
            scan.skills
        );
        assert_eq!(scan.skills[7].source, SkillSource::User);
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
        assert_eq!(lib.count(), 10); // #162: 3 用户 + 7 内置

        // 循环中变更：修改 edit、删 gone、增 fresh。
        fs::write(root.join("edit").join(SKILL_FILE), "新内容\n").expect("修改");
        fs::remove_dir_all(root.join("gone")).expect("删除");
        make_skill(&root, "fresh", "新技能\n");
        let report = lib.reload(&roots);

        assert_eq!(report.count, 10, "重载后 10 个：keep/edit/fresh + 7 内置");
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
        let s = report.summary(crate::i18n::Lang::Zh);
        assert!(
            s.contains("⟳ 技能热重载：新增 1、删除 1、修改 1（共 10 个）"),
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
        assert_eq!(lib.count(), 8); // #162: 1 用户 + 7 内置
        assert_eq!(lib.errors().len(), 1, "初扫错误：{:?}", lib.errors());

        // 无变化重载：diff 空、错误清单原样保留。
        let report = lib.reload(&roots);
        assert_eq!(
            report.summary(crate::i18n::Lang::Zh),
            format!("⟳ 技能热重载：无变化（共 8 个）\n  ⚠ {}", lib.errors()[0]),
            "无变化行 + 错误回显：{}",
            report.summary(crate::i18n::Lang::Zh)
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
        assert_eq!(
            lib.count(),
            9,
            "同 id 双层并存 + 7 内置：{:?}",
            lib.skills()
        );
        let labels: Vec<String> = lib.skills().iter().map(Skill::label).collect();
        assert_eq!(
            labels,
            vec![
                "builtin/socratic-plan",
                "builtin/code-review",
                "builtin/pr-review",
                "builtin/git-skillset",
                "builtin/systematic-debug",
                "builtin/subagent-orchestration",
                "builtin/to-backlog",
                "user/dup",
                "workspace/dup",
            ]
        );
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

    /// **#150 TC-AC1-1 / TC-AC3-1（宿主迁移自 `slash::unknown_command_is_actionable`）/ TC-AC11-1**：
    /// `find` 三种命中面——唯一命中 / 未命中（fail-loud 列可用）/ 同 id 跨层（**不猜**）。
    #[test]
    fn find_unique_missing_and_ambiguous() {
        let home = tempfile::tempdir().expect("home");
        let ws = tempfile::tempdir().expect("ws");
        make_skill(&home.path().join("skills"), "demo", "甲\n");
        make_skill(&ws.path().join(SKILLS_DIR_REL), "dup", "乙\n");
        make_skill(&home.path().join("skills"), "dup", "丙\n");
        let roots = SkillRoots {
            user: Some(home.path().join("skills")),
            workspace: Some(ws.path().join(SKILLS_DIR_REL)),
            extra: Vec::new(),
        };
        let lib = SkillLibrary::discover(&roots);

        // 唯一命中 ⇒ Ok，内容与来源都对。
        let s = lib.find("demo").expect("唯一命中");
        assert_eq!(s.id, "demo");
        assert_eq!(s.source, SkillSource::User);
        assert_eq!(s.content, "甲\n");

        // 未命中 ⇒ NotFound + 可用清单（fail-loud，AC-3）。
        // #162：available 含 6 内置 + 3 用户/工作区。
        let err = lib.find("nope").expect_err("未命中");
        match &err {
            SkillLookupError::NotFound { id, available } => {
                assert_eq!(id, "nope");
                assert!(available.contains(&"user/demo".to_string()));
                assert!(available.contains(&"user/dup".to_string()));
                assert!(available.contains(&"workspace/dup".to_string()));
                assert!(available.iter().any(|a| a.starts_with("builtin/")));
            }
            SkillLookupError::Ambiguous { .. } => panic!("nope 不应歧义"),
        }
        let msg = err.message(crate::i18n::Lang::Zh, "可用命令：/model /skills");
        assert!(msg.contains("无此技能：nope"), "{msg}");
        assert!(msg.contains("user/demo"), "{msg}");
        // **AC-10**：调用方追加的内置命令清单进错误文案（防拼错被带偏）。
        assert!(msg.contains("/model") && msg.contains("/skills"), "{msg}");

        // 同 id 跨层 ⇒ Ambiguous（**不猜**、**不静默取第一个**，AC-11）。
        let err = lib.find("dup").expect_err("同名并存");
        assert_eq!(
            err,
            SkillLookupError::Ambiguous {
                id: "dup".into(),
                candidates: vec!["user/dup".into(), "workspace/dup".into()],
            }
        );
        let msg = err.message(crate::i18n::Lang::Zh, "");
        assert!(
            msg.contains("有歧义：dup")
                && msg.contains("user/dup")
                && msg.contains("workspace/dup"),
            "{msg}"
        );
    }

    /// **#150 AC-7**：无 user/workspace 技能 ⇒ `find` 一律 NotFound（#162：内置层存在于 available 但 demo 不匹配）。
    #[test]
    fn find_with_no_skills_is_empty_not_found() {
        let lib = SkillLibrary::discover(&SkillRoots::default());
        let err = lib.find("demo").expect_err("无技能 demo");
        // #162：available 含 6 内置技能，但 demo 不在其中。
        match &err {
            SkillLookupError::NotFound { id, available } => {
                assert_eq!(id, "demo");
                assert!(!available.is_empty(), "内置技能应在 available 里");
                assert!(available.iter().all(|a| a.starts_with("builtin/")));
            }
            SkillLookupError::Ambiguous { .. } => panic!("demo 不应歧义"),
        }
        let msg = err.message(crate::i18n::Lang::Zh, "");
        assert!(msg.contains("无此技能：demo"), "{msg}");
    }

    /// **内置别名（ADR-043 起：`plan` 收归模式命令；`debug` 直达；review 不入表）**：`find` 别名解析面。
    ///
    /// 覆盖四臂：① 别名命中 → 目标技能；② 精确 id 优先（自建 `debug` 遮蔽别名）；
    /// ③ `plan` 按裁定不入表（收归 ADR-043 模式命令）⇒ NotFound；④ 目标歧义（同 id 跨层）仍报 Ambiguous。
    #[test]
    fn find_resolves_builtin_aliases_with_exact_id_priority() {
        let home = tempfile::tempdir().expect("home");
        let ws = tempfile::tempdir().expect("ws");
        let roots = SkillRoots {
            user: Some(home.path().join("skills")),
            workspace: Some(ws.path().join(SKILLS_DIR_REL)),
            extra: Vec::new(),
        };
        let lib = SkillLibrary::discover(&roots); // #162：内置层已带 6 技能

        // ① 别名命中：`debug` ⇒ `systematic-debug`（内容/来源都是目标技能的）。
        let s = lib.find("debug").expect("别名 debug");
        assert_eq!(s.id, "systematic-debug");
        // 同一技能全名直呼与别名等价。
        assert_eq!(lib.find("debug"), lib.find("systematic-debug"));

        // ② 精确 id 优先：用户自建名为 `debug` 的技能 ⇒ 遮蔽别名（不被静默替换）。
        make_skill(&home.path().join("skills"), "debug", "用户自建\n");
        let lib2 = SkillLibrary::discover(&roots);
        let s = lib2.find("debug").expect("精确 id");
        assert_eq!(s.id, "debug");
        assert_eq!(s.content, "用户自建\n");
        let s = lib2.find("systematic-debug").expect("全名仍可达");
        assert_eq!(s.id, "systematic-debug");

        // ③ `plan` 按裁定**不**入别名表（ADR-043：`/plan` 收归会话模式命令）⇒ NotFound。
        let err = lib.find("plan").expect_err("plan 不别名");
        assert!(
            matches!(err, SkillLookupError::NotFound { ref id, .. } if id == "plan"),
            "{err:?}"
        );
        // fail-loud 文案自带全名，用户可点名直达：/socratic-plan。
        let msg = err.message(crate::i18n::Lang::Zh, "");
        assert!(msg.contains("socratic-plan"), "{msg}");

        // ④ 目标歧义仍如实报 Ambiguous（别名只做转发，不做消歧决策）：
        // 独立目录——工作区自建同名 `systematic-debug` 与内置并存 ⇒ `/debug` 转查后 Ambiguous。
        let home2 = tempfile::tempdir().expect("home2");
        let ws2 = tempfile::tempdir().expect("ws2");
        make_skill(
            &ws2.path().join(SKILLS_DIR_REL),
            "systematic-debug",
            "工作区版\n",
        );
        let lib3 = SkillLibrary::discover(&SkillRoots {
            user: Some(home2.path().join("skills")),
            workspace: Some(ws2.path().join(SKILLS_DIR_REL)),
            extra: Vec::new(),
        });
        let err = lib3.find("debug").expect_err("目标歧义");
        assert!(
            matches!(err, SkillLookupError::Ambiguous { ref candidates, .. }
                if candidates.iter().any(|c| c.contains("systematic-debug"))),
            "{err:?}"
        );
    }

    /// segment_content（#168 渐进披露形态）：0 技能占位行；N 技能 = 索引块，
    /// **不含正文**；工具不可用 ⇒ 提示语变体且如实说明无加载手段。
    #[test]
    fn segment_content_is_index_only_and_tool_availability_aware() {
        let empty = segment_content(&[], true);
        assert!(
            empty.contains("(none — no valid skills discovered") && empty.contains("/reload"),
            "0 技能 = 显式占位（不静默成空段）：{empty}"
        );
        let user_skill = Skill::from_content(
            "docx",
            SkillSource::User,
            PathBuf::from("/h/.soxbot/skills/docx/SKILL.md"),
            "---\nname: 文档处理\ndescription: 读写 .docx\n---\n\n# 文档技能\n\n正文秘密\n",
        );
        let ws_skill = Skill::from_content(
            "repo",
            SkillSource::Workspace,
            PathBuf::from("/w/.soxbot/skills/repo/SKILL.md"),
            "# 仓库技能\n\n> **用途**：改仓库规范的活儿。\n\n正文秘密\n",
        );
        let text = segment_content(&[user_skill, ws_skill], true);
        assert!(
            text.starts_with(
                "Skills: 2 total (builtin 0 + official 0 + community 0 + user 1 + workspace/extra 1; /reload hot-reloads)"
            ),
            "{text}"
        );
        // 索引三件套：frontmatter name/description + `skill:<id>` 位置。
        assert!(
            text.contains("<name>文档处理</name>\n    <description>读写 .docx</description>\n    <location>skill:docx</location>"),
            "{text}"
        );
        // 无 frontmatter ⇒ 描述由标题 + `> **用途**：` 回落（旧写法不强迫迁移）。
        assert!(
            text.contains(
                "<name>repo</name>\n    <description>仓库技能：改仓库规范的活儿。</description>"
            ),
            "{text}"
        );
        // ★ 渐进披露的核心断言：正文**不得**进前缀。
        assert!(!text.contains("正文秘密"), "SKILL.md 正文不得内联：{text}");
        assert!(!text.contains("### skill"), "旧的内联形态应退役：{text}");
        // 工具可用 ⇒ 提示读全文；不可用 ⇒ 变体 + 如实说明（不得假装执行）。
        assert!(
            text.contains("read that skill in full with the `skill` tool"),
            "{text}"
        );
        let no_tool = segment_content(
            &[Skill::from_content(
                "repo",
                SkillSource::Workspace,
                PathBuf::from("/p/SKILL.md"),
                "# 仓库技能\n",
            )],
            false,
        );
        assert!(
            no_tool.contains("`skill` tool is **not available**"),
            "{no_tool}"
        );
        assert!(
            !no_tool.contains("read that skill in full with the `skill` tool"),
            "{no_tool}"
        );
    }

    /// frontmatter 解析面（#168）：块标量 / 引号 / 未知键 / 未闭合 / 描述回落 / 截断 / XML 逸出。
    #[test]
    fn frontmatter_and_description_parsing_surface() {
        // `>` 折叠块（多行 join 空格）+ 后续未知键被忽略。
        let folded = Skill::from_content(
            "a",
            SkillSource::User,
            PathBuf::from("/p/SKILL.md"),
            "---\nname: A\ndescription: >\n  第一行\n  第二行\nmodel: x\n---\n\n# 题目\n",
        );
        assert_eq!(folded.description, "第一行 第二行");
        // `|` 字面块（保留换行）⇒ 压空白后等价于单行。
        let literal = Skill::from_content(
            "b",
            SkillSource::User,
            PathBuf::from("/p/SKILL.md"),
            "---\ndescription: |\n  甲\n  乙\n---\n\n# 题\n",
        );
        assert_eq!(literal.description, "甲 乙");
        // 引号值 + `>-` 去尾换行 + 只有 `> **用途**：`（无标题 ⇒ 描述 = 用途）。
        let quoted = Skill::from_content(
            "c",
            SkillSource::User,
            PathBuf::from("/p/SKILL.md"),
            "---\nname: \"C 名\"\ndescription: >-\n  带引号\n---\n\n正文\n",
        );
        assert_eq!(quoted.display_name(), "C 名");
        assert_eq!(quoted.description, "带引号");
        let purpose_only = Skill::from_content(
            "d",
            SkillSource::User,
            PathBuf::from("/p/SKILL.md"),
            "无标题\n\n> **用途**：只有用途行。\n",
        );
        assert_eq!(purpose_only.description, "只有用途行。");
        // 未闭合 frontmatter ⇒ 不吞正文（回落取标题）。
        let unterminated = Skill::from_content(
            "e",
            SkillSource::User,
            PathBuf::from("/p/SKILL.md"),
            "---\nname: E\n\n# 正题\n",
        );
        assert_eq!(unterminated.description, "正题");
        // 超长描述 ⇒ 截断 + `…`（列表是索引，正文走工具）。
        let long = Skill::from_content(
            "f",
            SkillSource::User,
            PathBuf::from("/p/SKILL.md"),
            &format!(
                "---\ndescription: {}\n---\n",
                "长".repeat(DESCRIPTION_MAX_CHARS + 50)
            ),
        );
        assert_eq!(long.description.chars().count(), DESCRIPTION_MAX_CHARS + 1);
        assert!(long.description.ends_with('…'));
        // XML 逸出：描述里的 `<`/`&` 不得破坏清单结构。
        let esc = segment_content(
            &[Skill::from_content(
                "g",
                SkillSource::User,
                PathBuf::from("/p/SKILL.md"),
                "---\ndescription: a & b <c>\n---\n",
            )],
            true,
        );
        assert!(esc.contains("a &amp; b &lt;c&gt;"), "{esc}");
    }

    /// SkillSource/Skill 标签与访问器（构造面完整可达）。
    #[test]
    fn source_labels_and_skill_label() {
        assert_eq!(SkillSource::User.label(), "user");
        assert_eq!(SkillSource::Workspace.label(), "workspace");
        let s = Skill::from_content(
            "x",
            SkillSource::Workspace,
            PathBuf::from("/p/SKILL.md"),
            String::new(),
        );
        assert_eq!(s.label(), "workspace/x");
        // 描述永不为空（回落链兜到 id）+ 展示名回落。
        assert_eq!(s.description, "x");
        assert_eq!(s.display_name(), "x");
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
            8,
            "{:?} / {:?}",
            scan.skills,
            scan.errors
        );
        // #162：内置 7 项在前，bad- 在 index 7。
        assert_eq!(scan.skills[7].id, "bad-\u{fffd}-id", "lossy 替换无效字节");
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

    /// **S2 验收**（D1/D6=A）：用户技能根三子目录 `official/` `community/` `user/` 各自成层，
    /// 平铺旧布局 `<id>/SKILL.md` 仍扫为 `user`；层标签字面量正确。
    #[test]
    fn s2_layer_subdirectories_scan_into_their_own_sources() {
        let d = tempfile::tempdir().expect("tmp");
        let user_root = d.path().join("skills");
        make_skill(&user_root.join("official"), "socratic-plan", "官方技能\n");
        make_skill(&user_root.join("community"), "community-skill", "社区技能\n");
        make_skill(&user_root.join("user"), "user-skill", "用户技能\n");
        // 平铺旧布局（D6=A 兼容）：`<user>/<id>/SKILL.md` 仍扫为 user。
        make_skill(&user_root, "flat-skill", "平铺旧布局\n");
        // 点文件元数据（.registry.json / .official.json）不得进错误清单。
        fs::write(user_root.join(".registry.json"), "[]").expect("registry");
        fs::write(user_root.join(".official.json"), "{}").expect("official meta");
        let roots = SkillRoots {
            user: Some(user_root),
            workspace: None,
            extra: Vec::new(),
        };
        let scan = discover(&roots);
        assert!(scan.errors.is_empty(), "点文件不得报错：{:?}", scan.errors);
        // 内置 7 项在前，随后 official → community → user → 平铺 user。
        let labels: Vec<String> = scan.skills.iter().map(Skill::label).collect();
        assert_eq!(
            labels,
            vec![
                "builtin/socratic-plan",
                "builtin/code-review",
                "builtin/pr-review",
                "builtin/git-skillset",
                "builtin/systematic-debug",
                "builtin/subagent-orchestration",
                "builtin/to-backlog",
                "official/socratic-plan",
                "community/community-skill",
                "user/user-skill",
                "user/flat-skill",
            ],
            "三子目录各自成层 + 平铺仍为 user：{labels:?}"
        );
        let src = |id: &str, layer: &str| {
            scan.skills
                .iter()
                .find(|s| s.id == id && s.source.label() == layer)
                .map_or_else(|| panic!("未找到 {layer}/{id}"), |s| s.source)
        };
        assert_eq!(src("socratic-plan", "official"), SkillSource::Official);
        assert_eq!(src("community-skill", "community"), SkillSource::Community);
        assert_eq!(src("user-skill", "user"), SkillSource::User);
        assert_eq!(src("flat-skill", "user"), SkillSource::User);
        // 平铺条目路径仍在 `skills/<id>/SKILL.md`，子目录条目在对应层目录下。
        let official = scan
            .skills
            .iter()
            .find(|s| s.id == "socratic-plan" && s.source == SkillSource::Official)
            .expect("official 层");
        assert!(
            official
                .path
                .ends_with(Path::new("skills/official/socratic-plan/SKILL.md")),
            "{:?}",
            official.path
        );
        let flat = scan
            .skills
            .iter()
            .find(|s| s.id == "flat-skill")
            .expect("平铺");
        assert!(
            flat.path.ends_with(Path::new("skills/flat-skill/SKILL.md")),
            "{:?}",
            flat.path
        );
    }

    /// **S2 验收**：`SkillSource` 层标签字面量（含 official/community）。
    #[test]
    fn s2_source_labels_include_official_and_community() {
        assert_eq!(SkillSource::Official.label(), "official");
        assert_eq!(SkillSource::Community.label(), "community");
        assert_eq!(SkillSource::User.label(), "user");
        assert_eq!(SkillSource::Workspace.label(), "workspace");
        assert_eq!(SkillSource::Extra.label(), "extra");
        assert_eq!(SkillSource::Builtin.label(), "builtin");
        // 保留子目录常量与扫描口径一致。
        assert_eq!(LAYER_SUBDIRS, ["official", "community", "user"]);
    }

    /// #169 T5-D：frontmatter 解析的边缘分支（缩进块标量跳过 / 引号剥离 /
    /// 闭合 `---` 截断 / 无闭合兜底）与 workspace 去重（338 行）。
    #[test]
    fn t5d_frontmatter_edges_and_root_dedup() {
        // 缩进行（块标量）必须被跳过且不污染键值（块标量原文带换行，压平由 normalize_description 做）
        let fm = "---\nname: alpha\ndescription: |\n  indented line\n  second\n---\nbody";
        let (name, desc) = parse_frontmatter(fm);
        assert_eq!(name.as_deref(), Some("alpha"));
        assert_eq!(desc.as_deref(), Some("indented line\nsecond\n"));
        // 引号剥离（strip_quotes：单/双/不包裹）
        assert_eq!(strip_quotes("\"q\""), "q");
        assert_eq!(strip_quotes("'q'"), "q");
        assert_eq!(strip_quotes("plain"), "plain");
        assert_eq!(strip_quotes("\"unclosed"), "\"unclosed");
        // strip_frontmatter：闭合截断 / 无闭合兜底 / 无 frontmatter 原样
        assert_eq!(strip_frontmatter("---\nx: 1\n---\nBODY"), "BODY");
        assert_eq!(
            strip_frontmatter("---\nx: 1\nnever-closed"),
            "---\nx: 1\nnever-closed"
        );
        assert_eq!(strip_frontmatter("plain text"), "plain text");
        // workspace 根与 user 同径 ⇒ 去重（338 行分支）
        let same = Path::new("/same/.soxbot/skills");
        let roots = SkillRoots {
            user: Some(same.to_path_buf()),
            workspace: Some(same.to_path_buf()),
            extra: vec![same.to_path_buf()],
        };
        let scan = discover(&roots);
        let user_hits = scan.skills.iter().filter(|s| s.path == same).count();
        assert_eq!(user_hits, 0, "同径根不得重复扫描：{:?}", scan.skills);
    }
}
