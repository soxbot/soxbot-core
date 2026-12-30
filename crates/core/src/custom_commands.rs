//! 自定义斜杠命令（#173 M2 / F-3——ADR-020 声明式 + 既有原子操作）。
//!
//! 声明形态：`<根>/commands/<name>.md`——**markdown 即命令**。正文 = prompt 模板
//! （调用时按形状=甲注入用户消息，与技能同路径）；首个非空行 = 描述（补全展示）。
//! 根（与 [`crate::prompt::skills`] 同布局）：
//! * 用户级：`$SOXBOT_HOME/commands/`
//! * 工作区级：`<workspace>/.soxbot/commands/`
//!
//! 优先级（AC-3「内建优先」的展开）：**内建 `COMMANDS` > 技能（SkillLibrary）> 自定义命令**。
//! 前两级在解析/执行路径已成立；本层只承担「技能未命中后的第三级候选」+ 补全数据源。
//! 与技能同 id 并存时自定义命令**不可见**（技能胜出——不静默合并，冲突面由调用方告警）。
//!
//! 解析**纯逻辑不读盘**（`parse` 同款纪律）：`discover` 读盘但零解释执行——文件内容
//! 只在调用时作为模板文本注入，不存在命令「执行任意代码」面（安全边界，与 hooks M3 分界）。

/// 模块名（`core::lib::EXTRA_MODULES` 同款惯例）。
pub const NAME: &str = "custom_commands";

use std::path::{Path, PathBuf};

/// 单个自定义命令（发现产物）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomCommand {
    /// 命令名（文件名 stem；`/<name>` 调用）。
    pub name: String,
    /// 模板正文（md 全文；调用时注入）。
    pub content: String,
    /// 描述（首个非空行；补全/台账展示）。
    pub desc: String,
    /// 来源根（诊断/台账）。
    pub source: PathBuf,
}

/// 发现错误清单（fail-loud 逐条回显；不中断其余命令——与技能扫描同宽容度）。
#[derive(Debug, Default, Clone)]
pub struct CustomCommands {
    commands: Vec<CustomCommand>,
    errors: Vec<String>,
}

impl CustomCommands {
    /// 扫描两级根（user 先于 workspace——与技能层序一致；同 id **用户级胜出**
    /// 并产告警？否——同 id 并存 = **歧义**，与技能 `find` 同口径：报错让用户改名。
    /// 但那是 `find` 的职责；discover 层保留两者、按序排列）。
    #[must_use]
    pub fn discover(user: Option<&Path>, workspace: Option<&Path>) -> Self {
        let mut commands = Vec::new();
        let mut errors = Vec::new();
        for (label, root) in [("user", user), ("workspace", workspace)] {
            let Some(root) = root else { continue };
            if !root.is_dir() {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(root) else {
                errors.push(
                    crate::i18n::Key::CcmdReadDirFail.render(crate::i18n::Lang::Zh, &[label]),
                );
                continue;
            };
            let mut names: Vec<String> = entries
                .filter_map(|e| e.ok())
                .filter(|e| e.path().extension().is_some_and(|x| x == "md"))
                .filter_map(|e| e.file_name().to_str().map(str::to_string))
                .collect();
            names.sort(); // 确定性
            for fname in names {
                let Some(stem) = fname.strip_suffix(".md").filter(|s| !s.is_empty()) else {
                    // 防御臂：`x.md` 命中 extension 但 stem 空——dotfile `.md` 的
                    // `extension()` 返回 `None`（Rust 语义），实际到不了这里；
                    // 保留守卫防未来 filter 改动（诚实注记：防御性不可达）。
                    continue;
                };
                if !valid_command_name(&stem) {
                    errors.push(
                        crate::i18n::Key::CcmdNameDomain.render(crate::i18n::Lang::Zh, &[&fname]),
                    );
                    continue;
                }
                match std::fs::read_to_string(root.join(&fname)) {
                    Ok(content) => {
                        let desc = content
                            .lines()
                            .map(str::trim)
                            .find(|l| !l.is_empty())
                            .unwrap_or("")
                            .to_string();
                        commands.push(CustomCommand {
                            name: stem.to_string(),
                            content,
                            desc,
                            source: root.join(&fname),
                        });
                    }
                    Err(e) => errors.push(
                        crate::i18n::Key::CcmdReadFail
                            .render(crate::i18n::Lang::Zh, &[&fname, &e.to_string()]),
                    ),
                }
            }
        }
        Self { commands, errors }
    }

    /// 全部命令（发现序：user 层在前、层内字典序——补全数据源直接消费）。
    #[must_use]
    pub fn commands(&self) -> &[CustomCommand] {
        &self.commands
    }

    /// 错误清单（fail-loud 回显面）。
    #[must_use]
    pub fn errors(&self) -> &[String] {
        &self.errors
    }

    /// 命令名精确查找（技能未命中后的第三级；同 id 跨层并存 ⇒ 歧义报错——
    /// 与 `SkillLibrary::find` 同口径：不猜、不静默取第一个）。
    pub fn find(&self, name: &str) -> Result<&CustomCommand, CustomLookupError> {
        let hits: Vec<&CustomCommand> = self.commands.iter().filter(|c| c.name == name).collect();
        match hits.as_slice() {
            [one] => Ok(one),
            [] => Err(CustomLookupError::NotFound),
            _ => Err(CustomLookupError::Ambiguous {
                candidates: hits
                    .iter()
                    .map(|c| c.source.display().to_string())
                    .collect(),
            }),
        }
    }
}

/// 查找错误（与 `SkillLookupError` 同构语义）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CustomLookupError {
    NotFound,
    Ambiguous { candidates: Vec<String> },
}

/// 命令名值域：小写字母/数字/`.`/`_`/`-`，1..=64 字节（内建/技能名目测同域；
/// 大写禁用——`/Name` 与 `/name` 在文件系统大小写不敏感平台上是同一个文件，禁大写消歧）。
#[must_use]
pub fn valid_command_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(root: &Path, name: &str, body: &str) {
        std::fs::create_dir_all(root).unwrap();
        std::fs::write(root.join(name), body).unwrap();
    }

    #[test]
    fn tc_ac3_1_discover_user_and_workspace_sorted() {
        let dir = tempfile::tempdir().unwrap();
        let u = dir.path().join("u");
        let w = dir.path().join("w");
        mk(&u, "review.md", "# 代码评审模板\n正文");
        mk(&w, "deploy.md", "部署步骤");
        let lib = CustomCommands::discover(Some(&u), Some(&w));
        assert_eq!(lib.commands().len(), 2);
        assert_eq!(lib.commands()[0].name, "review"); // user 层在前
        assert_eq!(lib.commands()[0].desc, "# 代码评审模板");
        assert_eq!(lib.commands()[1].name, "deploy");
    }

    #[test]
    fn tc_ac3_2_missing_roots_empty_no_error() {
        let dir = tempfile::tempdir().unwrap();
        let lib = CustomCommands::discover(Some(&dir.path().join("nope")), None);
        assert!(lib.commands().is_empty());
        assert!(lib.errors().is_empty()); // 根不存在 = 零声明（非错误，与 mcp.json 同口径）
    }

    #[test]
    fn tc_ac3_3_bad_name_reported() {
        let dir = tempfile::tempdir().unwrap();
        let u = dir.path().join("u");
        mk(&u, "Bad Name.md", "x");
        let lib = CustomCommands::discover(Some(&u), None);
        assert!(lib.commands().is_empty());
        assert_eq!(lib.errors().len(), 1);
        assert!(!lib.errors()[0].is_empty());
    }

    #[test]
    fn tc_ac3_4_same_id_across_layers_is_ambiguous() {
        let dir = tempfile::tempdir().unwrap();
        let u = dir.path().join("u");
        let w = dir.path().join("w");
        mk(&u, "dup.md", "user 版");
        mk(&w, "dup.md", "workspace 版");
        let lib = CustomCommands::discover(Some(&u), Some(&w));
        assert_eq!(lib.commands().len(), 2);
        let Err(CustomLookupError::Ambiguous { candidates }) = lib.find("dup") else {
            panic!("期望歧义");
        };
        assert_eq!(candidates.len(), 2);
    }

    #[test]
    fn tc_ac3_5_find_hit_and_miss() {
        let dir = tempfile::tempdir().unwrap();
        let u = dir.path().join("u");
        mk(&u, "review.md", "# 评审\n正文");
        let lib = CustomCommands::discover(Some(&u), None);
        assert_eq!(lib.find("review").unwrap().content, "# 评审\n正文");
        assert_eq!(lib.find("nope"), Err(CustomLookupError::NotFound));
    }

    #[test]
    fn tc_ac3_6_name_domain() {
        assert!(valid_command_name("review-pr"));
        assert!(valid_command_name("deploy.v2"));
        assert!(!valid_command_name("Bad"));
        assert!(!valid_command_name(""));
        assert!(!valid_command_name("空 格"));
        assert!(!valid_command_name(&"a".repeat(65)));
    }

    #[test]
    fn tc_ac3_8_root_is_file_is_silent_skip_not_error() {
        // 根是**文件**而非目录 ⇒ 与「根不存在」同口径：静默跳过（零声明，非错误）——
        // read_dir 守卫在 is_dir 之后，此形态不产错误清单。
        let dir = tempfile::tempdir().unwrap();
        let u = dir.path().join("commands");
        std::fs::write(&u, "不是目录").unwrap();
        let lib = CustomCommands::discover(Some(&u), None);
        assert!(lib.commands().is_empty());
        assert!(lib.errors().is_empty());
    }

    #[test]
    fn tc_ac3_9_dotfile_is_filtered_before_stem() {
        // dotfile `.md`：Rust `extension()` 对以 `.` 开头的文件名返回 `None`
        // ⇒ 在 extension 过滤层即被剔除（不到 stem 判定）。
        let dir = tempfile::tempdir().unwrap();
        let u = dir.path().join("u");
        mk(&u, ".md", "裸文件");
        let lib = CustomCommands::discover(Some(&u), None);
        assert!(lib.commands().is_empty());
        assert!(lib.errors().is_empty());
    }

    // #223 M3（Windows port）：`chmod 000` 造不可读目录是 POSIX 语义（Windows 上
    // 不生效）⇒ 该测试仅 Unix 跑；Windows 上无对应等价手段，属已知平台差异。
    #[cfg(unix)]
    #[test]
    fn tc_ac3_11_readdir_denied_reported() {
        // is_dir 通过但 read_dir 权限拒绝（chmod 000）⇒ 错误清单 fail-loud（不崩溃）。
        // macOS/Linux 同构；root 下权限不生效 ⇒ 跳过（CI 以非 root 跑）。
        if std::env::var("USER").map(|u| u == "root").unwrap_or(false) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let u = dir.path().join("u");
        mk(&u, "hidden.md", "内容");
        let mode = {
            use std::os::unix::fs::PermissionsExt;
            std::fs::Permissions::from_mode(0o000)
        };
        std::fs::set_permissions(&u, mode).unwrap();
        let lib = CustomCommands::discover(Some(&u), None);
        // 恢复权限让 tempdir 能清场。
        let restore = {
            use std::os::unix::fs::PermissionsExt;
            std::fs::Permissions::from_mode(0o755)
        };
        let _ = std::fs::set_permissions(&u, restore);
        assert!(lib.commands().is_empty());
        assert_eq!(lib.errors().len(), 1);
    }

    #[test]
    fn tc_ac3_10_find_ambiguous_display_has_sources() {
        let dir = tempfile::tempdir().unwrap();
        let u = dir.path().join("u");
        let w = dir.path().join("w");
        mk(&u, "dup.md", "user 版");
        mk(&w, "dup.md", "workspace 版");
        let lib = CustomCommands::discover(Some(&u), Some(&w));
        match lib.find("dup") {
            Err(CustomLookupError::Ambiguous { candidates }) => {
                assert_eq!(candidates.len(), 2);
                assert!(
                    candidates
                        .iter()
                        .any(|c| c.contains("u/dup.md") || c.ends_with("dup.md"))
                );
            }
            Err(CustomLookupError::NotFound) | Ok(_) => panic!("期望歧义"),
        }
    }

    #[test]
    fn tc_ac3_7_broken_symlink_reported_not_fatal() {
        let dir = tempfile::tempdir().unwrap();
        let u = dir.path().join("u");
        mk(&u, "ok.md", "正文");
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.path().join("gone.md"), u.join("broken.md")).unwrap();
        let lib = CustomCommands::discover(Some(&u), None);
        assert_eq!(lib.commands().len(), 1);
        #[cfg(unix)]
        assert_eq!(lib.errors().len(), 1);
    }
}
