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
                errors.push(format!("commands({label}) 读取失败"));
                continue;
            };
            let mut names: Vec<String> = entries
                .filter_map(|e| e.ok())
                .filter(|e| e.path().extension().is_some_and(|x| x == "md"))
                .filter_map(|e| e.file_name().to_str().map(str::to_string))
                .collect();
            names.sort(); // 确定性
            for fname in names {
                let stem = match fname.strip_suffix(".md") {
                    Some(s) if !s.is_empty() => s.to_string(),
                    _ => continue, // `.md` 裸文件——不可达（extension 校验），防御跳过
                };
                if !valid_command_name(&stem) {
                    errors.push(format!("commands/{fname}: 名称不符值域 [a-z0-9._-]（lowercase）"));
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
                            name: stem,
                            content,
                            desc,
                            source: root.join(&fname),
                        });
                    }
                    Err(e) => errors.push(format!("commands/{fname}: 读取失败：{e}")),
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
                candidates: hits.iter().map(|c| c.source.display().to_string()).collect(),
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
        assert!(lib.errors()[0].contains("值域"));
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
        match lib.find("dup") {
            Err(CustomLookupError::Ambiguous { candidates }) => assert_eq!(candidates.len(), 2),
            other => panic!("期望歧义，得到 {other:?}"),
        }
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
