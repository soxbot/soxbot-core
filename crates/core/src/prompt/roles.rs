//! 角色文件面（#106-T6）：`<home>/roles/<name>.md` 追加式 system 段。
//!
//! 值域同 F4 口径（`[A-Za-z0-9._-]{1,64}`）——防 `..`/分隔符路径穿越；
//! 未知角色 fail-closed 并列可用清单（管理=直接编辑 roles/ 目录，cli-surface 裁定）。
//!
//! # 角色 = 两文件（职责不同，不可只建其一）
//!
//! * `<name>.md` —— 角色提示词全文（[`load_role`]）；**存在性锚点**，决定 [`list_roles`] 的
//!   「可用」清单与 `--role` 是否被接受。
//! * `<name>.toml` —— 可选 sidecar：工具白名单（#118）、`[model]`（#126）、
//!   派生开关 `can_delegate`（#173 M4，[`load_role_can_delegate`]）。
//!
//! 只建 `.md` ⇒ 角色可用但**不可被派生**（`delegate` 工具不注入）；只建 `.toml` ⇒
//! 角色**不存在**（`.md` 缺失 ⇒ `NotFound`）。本条曾被实测踩中，已写入 `RolNotFound`。
//!
//! # 内置角色（C 项，业主裁定命名：researcher / planner / worker / reviewer）
//!
//! 4 个只读/执行子代理角色经 `include_str!` 编入二进制（与内置技能同款手法，
//! `builtin_skills.rs` 判例）：**开箱即用、零配置可 `--role` / 可被 `delegate` 派生**。
//! 合并规则（单一真源，[`list_roles`] / [`load_role`] 两处共用）：
//! - **用户同名文件优先**（`<home>/roles/<name>.md` 存在 ⇒ 完全取代内置，不做拼接）；
//! - 内置仅补空位 ⇒ 用户删除体验不受影响，`list_roles` 纯函数可测；
//! - sidecar 同理：`load_role_policy` / `load_role_can_delegate` 先读用户文件，
//!   缺文件再落内置 sidecar（下沉读文件的私有助手 [`read_sidecar_text`]）。
//! - 用户**覆盖**内置角色时建议连 sidecar 一起复制（`/skill copy` 面暂不含角色；
//!   手工复制 `<home>/roles/` 即可）。
//!
//! # M1a 固定角色 `general`（#210 方案 A）
//!
//! 主会话固定角色（`builtin::ROLE`）**恒可装载**：用户同名 `.md` 优先，缺文件回落
//! 空串（= 无角色提示词，与无角色子代理同款）——派生链对它不再启动即死。
//! 它同样并入 [`list_roles`] 清单（含 `NotFound` 的 available 提示）。
//! 无 sidecar ⇒ 派生门控跟随全局 `delegate.enabled`（不因回落越权）。

use std::path::Path;

/// 角色名值域校验（F4 口径）。
#[must_use]
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && name != "."
        && name != ".."
}

/// 角色目录：`<home>/roles`。
#[must_use]
pub fn roles_dir(home: &Path) -> std::path::PathBuf {
    home.join("roles")
}

/// 内置角色注册表（业主裁定命名：与工作内容强绑定的直白名，不用行话）。
///
/// `.md` = 角色提示词（存在性锚点）；`.toml` = sidecar（工具白名单 + `can_delegate` +
/// `[model]` 档位）。全部 `can_delegate = false`：**内置角色是「干活的」不是「派活的」**——
/// 派生深度=1 结构性防环之外再收一道角色面（子代理不再生子代理）。
const BUILTIN_ROLES: &[(&str, &str, &str)] = &[
    (
        "researcher",
        include_str!("../../roles/researcher.md"),
        include_str!("../../roles/researcher.toml"),
    ),
    (
        "planner",
        include_str!("../../roles/planner.md"),
        include_str!("../../roles/planner.toml"),
    ),
    (
        "worker",
        include_str!("../../roles/worker.md"),
        include_str!("../../roles/worker.toml"),
    ),
    (
        "reviewer",
        include_str!("../../roles/reviewer.md"),
        include_str!("../../roles/reviewer.toml"),
    ),
];

/// 内置角色是否有同名**用户文件**（存在性判定只认 `.md`——角色 = 两文件，但
/// 存在性锚点是 `.md`，与用户角色的判定口径完全一致）。
///
/// 消费面 = [`list_roles`]（去重）与 [`load_role`]（用户优先判定）的共同口径说明；
/// 判定本身在两处内联（避免为一次 `is_file` 多一层间接）。
#[cfg(test)]
#[must_use]
fn user_role_exists(home: &Path, name: &str) -> bool {
    roles_dir(home).join(format!("{name}.md")).is_file()
}

/// #210 方案 A：M1a 固定角色回落（**恒可装载**，独立于 `BUILTIN_ROLES`）。
///
/// `general` 是主会话的固定角色（`builtin::ROLE`，模型面 `Role: general (fixed in M1a)`），
/// 模型极易把它当 delegate 的 role 参数带出来。派生臂若 fail-closed 拒绝它 ⇒
/// `delegate` 启动即失败（journal 实证：`childSessionId:""` + `stopReason:"error"`，
/// 9ms fail-fast，两次独立会话复现）。回落语义 = 与**无角色子代理同款**：
/// 不注入角色提示词（返回空串，`child_role_prompt` 侧 `Some("")` 经 `as_deref()`
/// 与 `None` 同样不追加层 3 内容）——子代理拿基座提示正常干活，而不是启动即死。
///
/// 用户可用同名 `<home>/roles/general.md` **完全取代**该回落（与内置角色同款
/// 「用户文件优先」口径，不做拼接）；sidecar 四 loader 不在回落面（`general` 无
/// 内置 sidecar ⇒ `load_role_policy` 等自然落 `Ok(None)` / `DelegateUndeclared`，
/// 派生门控跟随全局 `delegate.enabled`，不因回落而越权）。
const FALLBACK_ROLE_GENERAL: &str = "general";

/// 可用角色清单（stem 排序；用户文件 ∪ 内置角色 ∪ M1a 固定角色，同名去重）。
///
/// 内置角色**并入**清单（用户同名角色优先时两者同名只出现一次——名字本身相同）；
/// M1a 固定角色 `general` 同理并入（#210：它是模型面的恒定角色名，派生可装载，
/// 必须出现在可用清单与 `NotFound` 的 available 提示里——否则错误文案自相矛盾）。
/// 用户文件不做过滤：哪怕是 `EXAMPLE.toml` 这类孤儿 sidecar 也进不了清单（只认 `.md`）。
#[must_use]
pub fn list_roles(home: &Path) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(roles_dir(home)) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "md")
                && let Some(stem) = p.file_stem().and_then(|s| s.to_str())
            {
                out.push(stem.to_string());
            }
        }
    }
    // 内置补空位：用户已建同名 ⇒ 不重复（名字相同，清单去重即可）。
    for (name, _, _) in BUILTIN_ROLES {
        if !out.iter().any(|x| x == name) {
            out.push((*name).to_string());
        }
    }
    // M1a 固定角色补空位（#210 方案 A：恒可装载 ⇒ 恒在清单）。
    if !out.iter().any(|x| x == FALLBACK_ROLE_GENERAL) {
        out.push(FALLBACK_ROLE_GENERAL.to_string());
    }
    out.sort();
    out
}

/// 角色装载错误（**结构化**：载荷原样、模板入表——同 `ArgsError` 判例）。
///
/// #169 T5-D：原是 `Result<_, String>`（错误在构造点即定型中文，调用点无法按语言渲染）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoleError {
    /// 角色名不合法。
    NameInvalid { name: String },
    /// 角色不存在（附可用清单）。
    NotFound {
        name: String,
        available: Vec<String>,
        home: String,
    },
    /// **门控翻转（T1）**：角色派生开关**未表态**——sidecar 缺文件 / `can_delegate`
    /// 字段缺省。非错误态（调用方按全局开关合并）；单独成体例防与「角色不存在」
    /// 文案混淆（模型/用户面必须区分「无此角色」与「角色未说可否派生」）。
    DelegateUndeclared { name: String },
    /// 读取 .toml 失败。
    ReadFailed {
        root: String,
        source: String,
        section: RoleSection,
    },
    /// .toml 解析失败。
    ParseFailed {
        root: String,
        source: String,
        section: RoleSection,
    },
    /// 能力组名不在白名单。
    UnknownCapGroup {
        name: String,
        group: String,
        available: String,
    },
    /// thinking 值非法。
    ThinkingInvalid { name: String, source: String },
}

/// 解析失败发生在哪一段（决定「期望形状」提示）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoleSection {
    Policy,
    Model,
}

impl RoleError {
    /// 按语言渲染（唯一取词入口；zh 面与迁移前逐字节一致）。
    #[must_use]
    pub fn message(&self, lang: crate::i18n::Lang) -> String {
        use crate::i18n::Key;
        match self {
            Self::NameInvalid { name } => Key::RolNameInvalid.render(lang, &[name]),
            Self::DelegateUndeclared { name } => Key::RolDelegateUndeclared.render(lang, &[name]),
            Self::NotFound {
                name,
                available,
                home,
            } => {
                let avail = if available.is_empty() {
                    Key::RolNone.get(lang).to_string()
                } else {
                    available.join(" ")
                };
                Key::RolNotFound.render(lang, &[name, &avail, home])
            }
            Self::ReadFailed {
                root,
                source,
                section,
            } => match section {
                RoleSection::Policy => Key::RolPolicyReadFailed.render(lang, &[root, source]),
                RoleSection::Model => Key::RolModelReadFailed.render(lang, &[root, source]),
            },
            Self::ParseFailed {
                root,
                source,
                section,
            } => match section {
                RoleSection::Policy => Key::RolPolicyParseFailed.render(lang, &[root, source]),
                RoleSection::Model => Key::RolModelParseFailed.render(lang, &[root, source]),
            },
            Self::UnknownCapGroup {
                name,
                group,
                available,
            } => Key::RolUnknownCapGroup.render(lang, &[name, group, available]),
            Self::ThinkingInvalid { name, source } => {
                Key::RolThinkingInvalid.render(lang, &[name, source])
            }
        }
    }
}

impl std::fmt::Display for RoleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // 恒 zh（既有消费面：`/role` TUI 回显暂未接 lang；多语言走 [`Self::message`]）。
        f.write_str(&self.message(crate::i18n::Lang::Zh))
    }
}

impl std::error::Error for RoleError {}

/// 载入角色内容（追加式 system 段全文）；未知/非法 fail-closed + 可用清单。
///
/// **用户文件优先**：`<home>/roles/<name>.md` 存在 ⇒ 用它的内容（完全取代内置）；
/// 否则回退内置角色（若有）；两者都无 ⇒ `NotFound` 并列清单。
///
/// ★ #210 方案 A：M1a 固定角色 [`FALLBACK_ROLE_GENERAL`] **恒可装载**——用户文件
///   优先，缺文件时回落为空串（= 无角色提示词，与「无角色子代理」同款语义），
///   而不是 `NotFound`。派生臂（delegate）因此不再对主会话固定角色启动即死。
pub fn load_role(home: &Path, name: &str) -> Result<String, RoleError> {
    if !valid_name(name) {
        return Err(RoleError::NameInvalid {
            name: name.to_string(),
        });
    }
    let path = roles_dir(home).join(format!("{name}.md"));
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // M1a 固定角色回落（#210）：先于内置回退判定——它不在 BUILTIN_ROLES
            // 里，但恒可装载（空串 = 不注入角色提示词）。
            if name == FALLBACK_ROLE_GENERAL {
                return Ok(String::new());
            }
            BUILTIN_ROLES
                .iter()
                .find(|(n, _, _)| *n == name)
                .map(|(_, prompt, _)| (*prompt).to_string())
                .ok_or_else(|| RoleError::NotFound {
                    name: name.to_string(),
                    available: list_roles(home),
                    home: home.display().to_string(),
                })
        }
        // 存在但读不了（权限/是目录）⇒ 如实报错，不静默回退内置（掩盖真实故障）。
        Err(_) => Err(RoleError::NotFound {
            name: name.to_string(),
            available: list_roles(home),
            home: home.display().to_string(),
        }),
    }
}

/// sidecar 文本的双源读取（**用户文件优先、内置回退**；单一真源，四个 loader 共用）。
///
/// 返回值 `(文本, 来源标签)`：来源标签用于解析错误文案（`ParseFailed.root`）——
/// 用户文件报真实路径，内置文件报 `builtin/<name>.toml`，避免把内置语法错误
/// 误指到用户目录下的不存在的路径。
///
/// - 用户 `<home>/roles/<name>.toml` 可读 ⇒ 用它的文本；
/// - 用户文件**不存在** 且内置角色有 sidecar ⇒ 用内置文本；
/// - 两者都无 ⇒ `Ok(None)`（= 调用方的「未表态 / 不干预」语义）；
/// - 用户文件存在但读失败 ⇒ `Err(ReadFailed)`（不静默回退内置，掩盖真实故障）。
fn read_sidecar_text(
    home: &Path,
    name: &str,
    section: RoleSection,
) -> Result<Option<(String, String)>, RoleError> {
    let path = roles_dir(home).join(format!("{name}.toml"));
    match std::fs::read_to_string(&path) {
        Ok(t) => Ok(Some((t, path.display().to_string()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BUILTIN_ROLES
            .iter()
            .find(|(n, _, _)| *n == name)
            .map(|(n, _, sidecar)| ((*sidecar).to_string(), format!("builtin/{n}.toml")))),
        Err(e) => Err(RoleError::ReadFailed {
            root: path.display().to_string(),
            source: e.to_string(),
            section,
        }),
    }
}

/// 角色工具策略 sidecar（#118）：`<home>/roles/<name>.toml`（**可选**）。
///
/// - 文件不存在 ⇒ `Ok(None)`（= 全允许，= 既有行为，向后兼容）；
/// - 语法错 / 未知能力组 ⇒ `Err`（fail-loud，字段路径进文案）；
/// - 组名值域 = [`crate::tools::registry::TOOL_GROUP_NAMES`]（唯一真源）。
pub fn load_role_policy(
    home: &Path,
    name: &str,
) -> Result<Option<crate::tools::registry::RolePolicy>, RoleError> {
    if !valid_name(name) {
        return Err(RoleError::NameInvalid {
            name: name.to_string(),
        });
    }
    let Some((text, root)) = read_sidecar_text(home, name, RoleSection::Policy)? else {
        return Ok(None);
    };
    #[derive(serde::Deserialize)]
    struct Raw {
        #[serde(default)]
        tools_allow: Vec<String>,
        #[serde(default)]
        tools_deny: Vec<String>,
    }
    let raw: Raw = toml::from_str(&text).map_err(|e| RoleError::ParseFailed {
        root,
        source: e.to_string(),
        section: RoleSection::Policy,
    })?;
    for g in raw.tools_allow.iter().chain(raw.tools_deny.iter()) {
        if !crate::tools::registry::TOOL_GROUP_NAMES.contains(&g.as_str()) {
            return Err(RoleError::UnknownCapGroup {
                name: name.to_string(),
                group: g.clone(),
                available: crate::tools::registry::TOOL_GROUP_NAMES.join(" "),
            });
        }
    }
    Ok(Some(crate::tools::registry::RolePolicy {
        allow: raw.tools_allow.into_iter().collect(),
        deny: raw.tools_deny.into_iter().collect(),
        ..Default::default()
    }))
}

/// 角色**模型段**（#126）：`<home>/roles/<name>.toml` 的
/// `[model]` 段 `thinking = "high"`（形状见 `docs/design/product/roles.md`；本函数只读 `thinking`）。
///
/// - 文件不存在 / 字段缺省 ⇒ `Ok(None)`（= 不干预，落回 `config.default_thinking_level`）；
/// - 值非法 ⇒ `Err`（fail-loud；值域 = [`crate::provider::thinking::THINKING_LEVELS`]）。
///
/// ★ 与 [`load_role_policy`] **读同一文件**（同一 sidecar 的模型段与工具段）：两函数各自解析、
///   字段互不依赖（`serde` 默认忽略未知字段）⇒ 只写工具段或只写模型段都合法。
pub fn load_role_thinking(
    home: &Path,
    name: &str,
) -> Result<Option<crate::provider::thinking::ThinkingLevel>, RoleError> {
    if !valid_name(name) {
        return Err(RoleError::NameInvalid {
            name: name.to_string(),
        });
    }
    let Some((text, root)) = read_sidecar_text(home, name, RoleSection::Model)? else {
        return Ok(None);
    };
    #[derive(serde::Deserialize)]
    struct ModelSection {
        #[serde(default)]
        thinking: Option<String>,
    }
    #[derive(serde::Deserialize)]
    struct Raw {
        #[serde(default)]
        model: Option<ModelSection>,
    }
    let raw: Raw = toml::from_str(&text).map_err(|e| RoleError::ParseFailed {
        root,
        source: e.to_string(),
        section: RoleSection::Model,
    })?;
    match raw.model.and_then(|m| m.thinking) {
        None => Ok(None),
        Some(v) => crate::provider::thinking::ThinkingLevel::parse(&v)
            .map(Some)
            .map_err(|e| RoleError::ThinkingInvalid {
                name: name.to_string(),
                source: e.to_string(),
            }),
    }
}

/// #173 M4（AC-5）：角色**模型覆盖**——sidecar `[model] preferred = "provider/model"`
/// （形状见 `docs/design/product/roles.md` §2 草案，本函数将其落地）。
///
/// - 文件不存在 / 字段缺省 ⇒ `Ok(None)`（= 不覆盖，落回 `config.defaultProvider/Model`）；
/// - `preferred` 非法形状（无 `/` 或空段）⇒ `Err`（fail-loud，定位字段）。
///
/// ★ 与 [`load_role_thinking`] **读同一 sidecar 文件**、各自解析（字段互不依赖）。
///   派生链消费：`RunOverrides.model_spec`（runtime 侧）→ models.json 同一 select 链。
pub fn load_role_preferred(home: &Path, name: &str) -> Result<Option<String>, RoleError> {
    if !valid_name(name) {
        return Err(RoleError::NameInvalid {
            name: name.to_string(),
        });
    }
    let Some((text, root)) = read_sidecar_text(home, name, RoleSection::Model)? else {
        return Ok(None);
    };
    #[derive(serde::Deserialize)]
    struct ModelSection {
        #[serde(default)]
        preferred: Option<String>,
    }
    #[derive(serde::Deserialize)]
    struct Raw {
        #[serde(default)]
        model: Option<ModelSection>,
    }
    let raw: Raw = toml::from_str(&text).map_err(|e| RoleError::ParseFailed {
        root: root.clone(),
        source: e.to_string(),
        section: RoleSection::Model,
    })?;
    match raw.model.and_then(|m| m.preferred) {
        None => Ok(None),
        Some(v) if v.is_empty() => Err(RoleError::ParseFailed {
            root: root.clone(),
            source: "model.preferred is empty".to_string(),
            section: RoleSection::Model,
        }),
        // 形状 = "provider/model" 或短名（短名 = 主 provider 上选——与 advisor 同构）。
        // 非法形状（"/m" / "p/"）⇒ fail-loud；短名合法（select 侧解释）。
        Some(v)
            if v.starts_with('/')
                || v.ends_with('/')
                || v.contains('/') && v.split('/').count() != 2 =>
        {
            Err(RoleError::ParseFailed {
                root,
                source: format!(
                    "model.preferred must be \"provider/model\" or a short model name, got \"{v}\""
                ),
                section: RoleSection::Model,
            })
        }
        Some(v) => Ok(Some(v)),
    }
}

/// #173 M4 / 门控翻转（T1，业主裁定「该用就用」）：角色**派生开关**——sidecar 顶层
/// `can_delegate`（设计文档 §2 草案字段）。
///
/// 语义（三态，供调用方合并全局开关）：
/// - `Ok(true)`  = sidecar **显式** `can_delegate = true`（含字段缺省? 否 ⇒ 见下）；
/// - `Ok(false)` = sidecar **显式** `can_delegate = false` ⇒ 禁派生（唯一否定面——
///   角色方明示「此角色不派生」是更近的意图，任何全局开关都不翻真）；
/// - `Err(DelegateUndeclared)` = **sidecar 缺文件 / 字段缺省** ⇒ 未表态（调用方按
///   全局 `delegate.enabled` 合并；角色未表态时不替角色方收权）。
///
/// 顶层字段（非 `[model]` 段内）；与工具段/模型段共读同一文件，互不干扰。
pub fn load_role_can_delegate(home: &Path, name: &str) -> Result<bool, RoleError> {
    if !valid_name(name) {
        return Err(RoleError::NameInvalid {
            name: name.to_string(),
        });
    }
    let Some((text, root)) = read_sidecar_text(home, name, RoleSection::Policy)? else {
        return Err(RoleError::DelegateUndeclared {
            name: name.to_string(),
        });
    };
    #[derive(serde::Deserialize)]
    struct Raw {
        #[serde(default)]
        can_delegate: Option<bool>,
    }
    let raw: Raw = toml::from_str(&text).map_err(|e| RoleError::ParseFailed {
        root,
        source: e.to_string(),
        section: RoleSection::Policy,
    })?;
    // 字段缺省 ⇒ 未表态（与「显式 false」严格区分——前者可被全局开关放行）。
    match raw.can_delegate {
        Some(v) => Ok(v),
        None => Err(RoleError::DelegateUndeclared {
            name: name.to_string(),
        }),
    }
}

/// **门控合并（T1 单一真相源）**：主会话派生门控 = 角色侧三态 × 全局开关。
///
/// - 角色显式 `can_delegate = true` ⇒ 开（角色点头的最短路径）；
/// - 角色显式 `can_delegate = false` ⇒ 关（唯一否定面，全局开关不翻真）；
/// - 角色未表态（sidecar 缺文件 / 字段缺省）⇒ 跟随全局 `delegate.enabled`。
pub fn role_or_global_can_delegate(
    home: &Path,
    role_name: Option<&str>,
    global_enabled: bool,
) -> Result<bool, RoleError> {
    match role_name {
        None => Ok(global_enabled),
        Some(rn) => match load_role_can_delegate(home, rn) {
            Ok(v) => Ok(v),
            Err(RoleError::DelegateUndeclared { .. }) => Ok(global_enabled),
            Err(e) => Err(e),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_roundtrip_and_missing_lists_available() {
        let home = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(roles_dir(home.path())).expect("建 roles");
        std::fs::write(roles_dir(home.path()).join("architect.md"), "你是架构师。")
            .expect("写角色");
        let c = load_role(home.path(), "architect").expect("载入");
        assert_eq!(c, "你是架构师。");
        let e = load_role(home.path(), "nope").expect_err("未知角色");
        let RoleError::NotFound {
            name, available, ..
        } = &e
        else {
            panic!("应为 NotFound：{e:?}");
        };
        assert_eq!(name, "nope");
        assert!(
            available.contains(&"architect".to_string()),
            "应列可用角色：{available:?}"
        );
    }

    /// #210 TC-REG-1（core 侧）：原复现场景——`roles/` 目录不存在 + role=`general`
    /// ⇒ 恒可装载（回落空串），不再 NotFound 启动即死。
    ///
    /// 空串语义 = 无角色提示词（与无角色子代理同款）：runtime 侧
    /// `child_role_prompt.as_deref()` 为 `Some("")`，层 3 角色段不追加实际内容。
    #[test]
    fn t210_general_fallback_loadable_without_roles_dir() {
        let home = tempfile::tempdir().expect("tempdir");
        // roles/ 目录整个不存在（本缺陷的原复现环境）。
        assert!(
            !roles_dir(home.path()).exists(),
            "前置：roles 目录不存在（原复现场景）"
        );
        let prompt = load_role(home.path(), "general").expect("M1a 固定角色恒可装载");
        assert_eq!(prompt, "", "回落 = 空串（无角色提示词，非角色文件内容）");
        // 清单含 general（available 提示与清单同源，不自相矛盾）。
        assert!(
            list_roles(home.path()).contains(&"general".to_string()),
            "可用清单恒含 general"
        );
    }

    /// #210：用户同名 `general.md` **完全取代**回落（与内置角色同款用户优先口径）；
    /// sidecar 面不受回落影响——`general` 无内置 sidecar ⇒ 未表态（派生门控跟随
    /// 全局开关），不因回落越权放行。
    #[test]
    fn t210_general_user_file_overrides_fallback_and_sidecar_undeclared() {
        let home = tempfile::tempdir().expect("tempdir");
        // 1) 无用户文件：can_delegate 未表态（跟随全局 delegate.enabled）。
        assert!(
            matches!(
                load_role_can_delegate(home.path(), "general"),
                Err(RoleError::DelegateUndeclared { .. })
            ),
            "回落不产生 sidecar ⇒ 门控未表态，不越权"
        );
        // 2) 用户覆盖 .md ⇒ 提示词用用户的（回落不生效）。
        std::fs::create_dir_all(roles_dir(home.path())).expect("建 roles");
        std::fs::write(roles_dir(home.path()).join("general.md"), "自定义通用角色").expect("写");
        assert_eq!(
            load_role(home.path(), "general").expect("用户优先"),
            "自定义通用角色"
        );
        // 3) 删用户文件 ⇒ 回落重新生效（空串）。
        std::fs::remove_file(roles_dir(home.path()).join("general.md")).expect("删");
        assert_eq!(
            load_role(home.path(), "general").expect("回落"),
            "",
            "删用户文件后回落空串"
        );
    }

    /// #210 TC-REG-2（core 侧）：未知角色错误文案的 available 清单**恒含 `general`**
    /// （模型面把它当可用角色带出 ⇒ 提示文案必须承认这一点，不得自相矛盾）。
    #[test]
    fn t210_notfound_available_lists_general() {
        let home = tempfile::tempdir().expect("tempdir");
        let e = load_role(home.path(), "ghost").expect_err("未知角色");
        let RoleError::NotFound { available, .. } = &e else {
            panic!("应为 NotFound：{e:?}");
        };
        assert!(
            available.contains(&"general".to_string()),
            "available 必须列 general（模型面恒定角色名）：{available:?}"
        );
    }

    #[test]
    fn name_validation_rejects_traversal() {
        let home = tempfile::tempdir().expect("tempdir");
        for bad in ["..", "a/b", "a\\b", "", ".hidden/.md", &"x".repeat(65)] {
            assert!(load_role(home.path(), bad).is_err(), "必须拒绝：{bad}");
        }
        // 合法形态放行（文件不存在 → NotFound 类错误而非值域错）。
        let e = load_role(home.path(), "ok-name_1.md").expect_err("不存在但值域合法");
        assert!(
            matches!(e, RoleError::NotFound { .. }),
            "文件不存在 ⇒ NotFound 类（非值域错）：{e:?}"
        );
    }

    /// 清单 = 用户文件 ∪ 内置 ∪ M1a 固定角色（排序去重）；目录缺失 ⇒ 内置 4 + `general`。
    ///
    /// 旧断言「目录缺失 = 空」随内置角色并入而失效——`list_roles` 现在恒含
    /// researcher/planner/worker/reviewer（业主裁定命名）+ `general`（#210 方案 A：
    /// 模型面恒定角色名，派生可装载，必须出现在清单与 available 提示里）。
    #[test]
    fn list_roles_sorted_and_builtin_merged() {
        let home = tempfile::tempdir().expect("tempdir");
        // 目录缺失：内置 4 角色 + M1a 固定角色（内置并入是 C 项的核心承诺；
        // `general` 并入是 #210 方案 A 的承诺——清单即「派生可装载」真源）。
        assert_eq!(
            list_roles(home.path()),
            vec![
                "general".to_string(),
                "planner".to_string(),
                "researcher".to_string(),
                "reviewer".to_string(),
                "worker".to_string()
            ]
        );
        std::fs::create_dir_all(roles_dir(home.path())).expect("建 roles");
        std::fs::write(roles_dir(home.path()).join("b.md"), "").expect("写");
        std::fs::write(roles_dir(home.path()).join("a.md"), "").expect("写");
        std::fs::write(roles_dir(home.path()).join("c.txt"), "").expect("非 md 忽略");
        assert_eq!(
            list_roles(home.path()),
            vec![
                "a".to_string(),
                "b".to_string(),
                "general".to_string(),
                "planner".to_string(),
                "researcher".to_string(),
                "reviewer".to_string(),
                "worker".to_string()
            ]
        );
        // 用户同名角色 ⇒ 不重复出现（去重按名字本身）。
        std::fs::write(roles_dir(home.path()).join("worker.md"), "自定义 worker").expect("写");
        let all = list_roles(home.path());
        assert_eq!(
            all.iter().filter(|n| n.as_str() == "worker").count(),
            1,
            "同名只出现一次：{all:?}"
        );
        // #210：用户覆盖 `general` 也只出现一次（同名去重口径与内置一致）。
        std::fs::write(roles_dir(home.path()).join("general.md"), "自定义 general").expect("写");
        let all = list_roles(home.path());
        assert_eq!(
            all.iter().filter(|n| n.as_str() == "general").count(),
            1,
            "general 同名只出现一次：{all:?}"
        );
    }

    /// **内置角色（C 项）钉板**：存在、内容非空、sidecar 全部 `can_delegate = false`
    /// （内置角色是「干活的」不是「派活的」——子代理不再派生子代理）、
    /// sidecar 的工具组名全部真实合法（照抄即生效，示例非法比没有更糟）。
    #[test]
    fn builtin_roles_exist_with_valid_sidecars() {
        let home = tempfile::tempdir().expect("tempdir");
        let names = list_roles(home.path());
        for expected in ["researcher", "planner", "worker", "reviewer"] {
            assert!(
                names.contains(&expected.to_string()),
                "缺内置角色 {expected}"
            );
            // 提示词：非空且可载入（用户目录为空 ⇒ 命中内置回退臂）。
            let prompt = load_role(home.path(), expected).expect("内置角色可载入");
            assert!(
                prompt.len() > 100,
                "{expected} 提示词过短（占位实现？）：{}",
                prompt.len()
            );
            assert!(prompt.contains(expected), "{expected} 提示词应自报家门");
            // sidecar：can_delegate 显式 false（派生链角色面防线）。
            assert!(
                !load_role_can_delegate(home.path(), expected).expect("显式 false"),
                "{expected} 必须显式 can_delegate = false"
            );
            // sidecar：工具策略可解析且组名全部合法（toml 解析在 loader 内已 fail-loud）。
            assert!(
                load_role_policy(home.path(), expected)
                    .expect("sidecar 可解析")
                    .is_some(),
                "{expected} 应有工具策略"
            );
            // 档位段可解析（不钉具体档位——调优不动测试）。
            let _ = load_role_thinking(home.path(), expected).expect("thinking 段可解析");
        }
    }

    /// **用户覆盖优先**：同名用户 `.md` 完全取代内置（内容逐字，不做拼接）；
    /// sidecar 同理（用户 sidecar 优先，删除用户 sidecar 回落内置）。
    #[test]
    fn user_files_override_builtin() {
        let home = tempfile::tempdir().expect("tempdir");
        let dir = roles_dir(home.path());
        std::fs::create_dir_all(&dir).expect("建 roles");
        // 1) 只覆盖 .md ⇒ 提示词用用户的，sidecar 仍回落内置。
        std::fs::write(dir.join("worker.md"), "CUSTOM WORKER PROMPT").expect("写");
        assert_eq!(
            load_role(home.path(), "worker").expect("用户优先"),
            "CUSTOM WORKER PROMPT"
        );
        assert!(
            !load_role_can_delegate(home.path(), "worker").expect("sidecar 回落内置显式 false")
        );
        // 2) 覆盖 .toml ⇒ 用户 sidecar 完全取代内置（显式 true 生效）。
        std::fs::write(dir.join("worker.toml"), "can_delegate = true\n").expect("写");
        assert!(load_role_can_delegate(home.path(), "worker").expect("用户 sidecar 优先"));
        // 3) 删用户 sidecar ⇒ 回落内置（显式 false）。
        std::fs::remove_file(dir.join("worker.toml")).expect("删");
        assert!(
            !load_role_can_delegate(home.path(), "worker").expect("回落内置"),
            "删用户 sidecar 后必须回落内置的显式 false，不得残留用户值"
        );
        // 4) 普通用户角色（非内置名）不受影响：无 sidecar ⇒ 未表态。
        std::fs::write(dir.join("mine.md"), "我的角色").expect("写");
        assert!(matches!(
            load_role_can_delegate(home.path(), "mine"),
            Err(RoleError::DelegateUndeclared { .. })
        ));
    }

    /// #118 TC-AC5-1：无 sidecar ⇒ `Ok(None)`（= 全允许，向后兼容）。
    #[test]
    fn t118_ac5_missing_sidecar_is_none() {
        let home = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(roles_dir(home.path())).expect("建 roles");
        std::fs::write(roles_dir(home.path()).join("plain.md"), "你是助手。").expect("写");
        assert!(
            load_role_policy(home.path(), "plain")
                .expect("缺 sidecar 非错")
                .is_none()
        );
    }

    /// #118 TC-AC1-1：sidecar 解析为 `RolePolicy`（allow/deny）。
    #[test]
    fn t118_ac1_sidecar_parses_policy() {
        let home = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(roles_dir(home.path())).expect("建 roles");
        std::fs::write(
            roles_dir(home.path()).join("coding.toml"),
            "tools_allow = [\"fs\", \"search\"]\ntools_deny = [\"net\"]\n",
        )
        .expect("写 sidecar");
        let p = load_role_policy(home.path(), "coding")
            .expect("解析应成")
            .expect("应有策略");
        assert!(p.allows("fs_read"));
        assert!(p.allows("search_grep"));
        assert!(!p.allows("bash"), "白名单外必拒");
        assert!(!p.allows("fetch"), "deny 必生效");
    }

    /// #118 TC-AC4-1：未知能力组 ⇒ fail-loud（列出可用组）。
    #[test]
    fn t118_ac4_unknown_group_fails_loud() {
        let home = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(roles_dir(home.path())).expect("建 roles");
        std::fs::write(
            roles_dir(home.path()).join("ops.toml"),
            "tools_allow = [\"net-remote\"]\n",
        )
        .expect("写");
        let e = load_role_policy(home.path(), "ops").expect_err("未知组必拒");
        let RoleError::UnknownCapGroup {
            group, available, ..
        } = &e
        else {
            panic!("应为 UnknownCapGroup：{e:?}");
        };
        assert_eq!(group, "net-remote");
        assert!(
            available.contains("fs") && available.contains("bash"),
            "应列可用组：{available}"
        );
    }

    /// #118 TC-AC6-1：sidecar 语法错 ⇒ 字段/形状进文案（fail-loud）。
    #[test]
    fn t118_ac6_bad_toml_fails_loud() {
        let home = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(roles_dir(home.path())).expect("建 roles");
        std::fs::write(
            roles_dir(home.path()).join("broken.toml"),
            "tools_allow = [\n",
        )
        .expect("写");
        let e = load_role_policy(home.path(), "broken").expect_err("语法错必拒");
        assert!(
            matches!(
                e,
                RoleError::ParseFailed {
                    section: RoleSection::Policy,
                    ..
                }
            ),
            "应为 Policy 解析失败：{e:?}"
        );
        assert!(
            e.message(crate::i18n::Lang::Zh).contains("tools_allow"),
            "应给形状提示：{e}"
        );
    }

    /// #118：角色名非法 ⇒ 与 `load_role` 同口径 fail-closed。
    #[test]
    fn t118_policy_name_validation() {
        let home = tempfile::tempdir().expect("tempdir");
        for bad in ["..", "a/b", ""] {
            assert!(load_role_policy(home.path(), bad).is_err(), "必拒：{bad}");
        }
    }

    /// #126：角色**模型段**（同 sidecar 文件）——缺文件 / 缺字段 ⇒ `None`；非法 ⇒ fail-loud；
    /// 与 `load_role_policy` 共读同一文件而互不影响。
    #[test]
    fn t126_role_thinking_section() {
        use crate::provider::thinking::ThinkingLevel;
        let home = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(roles_dir(home.path())).expect("建 roles");
        // 无 sidecar ⇒ None
        assert_eq!(
            load_role_thinking(home.path(), "arch").expect("缺文件 ⇒ Ok(None)"),
            None
        );
        // 只有工具段 ⇒ None（同文件不同字段互不干扰）
        std::fs::write(
            roles_dir(home.path()).join("arch.toml"),
            "tools_allow = [\"fs\"]\n",
        )
        .expect("写");
        assert_eq!(
            load_role_thinking(home.path(), "arch").expect("工具段文件 ⇒ Ok(None)"),
            None
        );
        // 模型段可解析
        std::fs::write(
            roles_dir(home.path()).join("arch.toml"),
            "[model]\nthinking = \"high\"\n",
        )
        .expect("写");
        assert_eq!(
            load_role_thinking(home.path(), "arch").expect("可解析"),
            Some(ThinkingLevel::High)
        );
        // 值与角色名非法 ⇒ fail-loud
        std::fs::write(
            roles_dir(home.path()).join("arch.toml"),
            "[model]\nthinking = \"HIGH\"\n",
        )
        .expect("写");
        let e = load_role_thinking(home.path(), "arch").expect_err("必须 fail-loud");
        assert!(
            matches!(e, RoleError::ThinkingInvalid { .. }),
            "应为 thinking 非法：{e:?}"
        );
        assert!(
            load_role_thinking(home.path(), "../x").is_err(),
            "角色名非法"
        );
        // 两段同文件共存（工具段仍可读）
        std::fs::write(
            roles_dir(home.path()).join("arch.toml"),
            "tools_allow = [\"fs\"]\n\n[model]\npreferred = \"jingyuan/glm-5.3\"\nthinking = \"low\"\n",
        )
        .expect("写");
        assert_eq!(
            load_role_thinking(home.path(), "arch").expect("可解析"),
            Some(ThinkingLevel::Low)
        );
        assert!(
            load_role_policy(home.path(), "arch")
                .expect("工具段仍可读")
                .is_some()
        );
    }

    /// #169 T5-D：`RoleError` 全部渲染分支 + `ReadFailed`（Policy/Model）/`ParseFailed`（Model）
    /// 真实文件路径驱动（此前仅 Policy-ParseFailed 有测试路径）。
    #[test]
    fn t5d_role_error_all_branches_real_files() {
        use crate::i18n::Lang;
        let home = tempfile::tempdir().expect("tempdir");
        let dir = roles_dir(home.path());
        std::fs::create_dir_all(&dir).expect("建 roles");

        // ReadFailed(Policy)：sidecar 存在但不可读（建目录同名 ⇒ read_to_string 报非 NotFound 错）
        std::fs::create_dir_all(dir.join("blocked.toml")).expect("目录占位");
        let e = load_role_policy(home.path(), "blocked").expect_err("目录占位 ⇒ 读失败");
        assert!(
            matches!(
                e,
                RoleError::ReadFailed {
                    section: RoleSection::Policy,
                    ..
                }
            ),
            "应为 Policy ReadFailed：{e:?}"
        );
        // ReadFailed(Model)：同一文件、另一函数
        let e = load_role_thinking(home.path(), "blocked").expect_err("同上");
        assert!(
            matches!(
                e,
                RoleError::ReadFailed {
                    section: RoleSection::Model,
                    ..
                }
            ),
            "应为 Model ReadFailed：{e:?}"
        );
        std::fs::remove_dir_all(dir.join("blocked.toml")).expect("清占位");

        // ParseFailed(Model)：合法读取、坏 TOML（Policy 侧已由 #118 覆盖）
        std::fs::write(dir.join("badm.toml"), "[model\nthinking = ").expect("写坏 TOML");
        let e = load_role_thinking(home.path(), "badm").expect_err("语法错必拒");
        assert!(
            matches!(
                e,
                RoleError::ParseFailed {
                    section: RoleSection::Model,
                    ..
                }
            ),
            "应为 Model ParseFailed：{e:?}"
        );

        // ThinkingInvalid：合法 TOML、thinking 值非法
        std::fs::write(dir.join("badt.toml"), "[model]\nthinking = \"ultra\"\n").expect("写");
        let e = load_role_thinking(home.path(), "badt").expect_err("值非法必拒");
        let RoleError::ThinkingInvalid { name, source } = &e else {
            panic!("应为 ThinkingInvalid：{e:?}");
        };
        assert_eq!(name, "badt");
        assert!(!source.is_empty());

        // NameInvalid：空名（241/256 行的值域分支）
        assert!(matches!(
            load_role_policy(home.path(), ""),
            Err(RoleError::NameInvalid { .. })
        ));
        assert!(matches!(
            load_role_thinking(home.path(), ""),
            Err(RoleError::NameInvalid { .. })
        ));

        // 渲染面：全部 6 个错误分支三语非空 + en 零 CJK（85-97 行的 match 逐臂）。
        let sources = [
            RoleError::NotFound {
                name: "x".into(),
                available: vec!["a".to_string()],
                home: home.path().display().to_string(),
            },
            RoleError::ReadFailed {
                root: "/r".into(),
                source: "io".into(),
                section: RoleSection::Policy,
            },
            RoleError::ReadFailed {
                root: "/r".into(),
                source: "io".into(),
                section: RoleSection::Model,
            },
            RoleError::ParseFailed {
                root: "/r".into(),
                source: "toml".into(),
                section: RoleSection::Policy,
            },
            RoleError::ParseFailed {
                root: "/r".into(),
                source: "toml".into(),
                section: RoleSection::Model,
            },
            RoleError::UnknownCapGroup {
                name: "x".into(),
                group: "zz".into(),
                available: "fs".into(),
            },
            RoleError::ThinkingInvalid {
                name: "x".into(),
                source: "bad".into(),
            },
        ];
        let cjk = |s: &str| s.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c));
        for e in &sources {
            let zh = e.message(Lang::Zh);
            let en = e.message(Lang::En);
            let ja = e.message(Lang::Ja);
            assert!(!zh.is_empty() && !en.is_empty() && !ja.is_empty(), "{e:?}");
            assert!(!cjk(&en), "{e:?} en 面含 CJK（半翻译）：{en}");
            assert_ne!(zh, en, "{e:?} zh==en");
            assert_ne!(ja, en, "{e:?} ja==en");
        }
    }
}

#[cfg(test)]
mod t173_m4_tests {
    use super::*;

    /// #173 M4（AC-5）：preferred + can_delegate 共读同一 sidecar（正式钉板——
    /// 顶层开关与 `[model]` 段互不干扰，e2e 同构形状）。
    #[test]
    fn t173_m4_preferred_and_can_delegate_same_sidecar() {
        let home = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(roles_dir(home.path())).expect("建 roles");
        std::fs::write(
            roles_dir(home.path()).join("x.toml"),
            "can_delegate = true\n\n[model]\npreferred = \"mock/m2\"\n",
        )
        .expect("写 sidecar");
        assert!(load_role_can_delegate(home.path(), "x").expect("can_delegate"));
        assert_eq!(
            load_role_preferred(home.path(), "x")
                .expect("preferred")
                .as_deref(),
            Some("mock/m2")
        );
        // 缺文件：preferred ⇒ Ok(None)（不覆盖）；can_delegate ⇒ Err(DelegateUndeclared)
        // （门控翻转 T1：未表态 ⇒ 调用方按全局 delegate.enabled 合并，不再硬编码 false）。
        assert_eq!(
            load_role_preferred(home.path(), "none").expect("缺文件 ⇒ None"),
            None
        );
        assert!(matches!(
            load_role_can_delegate(home.path(), "none"),
            Err(RoleError::DelegateUndeclared { .. })
        ));
        // 字段缺省（有文件无字段）⇒ 同上（未表态 ≠ 显式 false）。
        std::fs::write(
            roles_dir(home.path()).join("y.toml"),
            "tools_allow = [\"fs\"]\n",
        )
        .expect("写");
        assert_eq!(
            load_role_preferred(home.path(), "y").expect("无字段 ⇒ None"),
            None
        );
        assert!(matches!(
            load_role_can_delegate(home.path(), "y"),
            Err(RoleError::DelegateUndeclared { .. })
        ));
        // 显式 false ⇒ Ok(false)（唯一否定面，全局开关不可翻真）。
        std::fs::write(
            roles_dir(home.path()).join("n.toml"),
            "can_delegate = false\n",
        )
        .expect("写");
        assert!(!load_role_can_delegate(home.path(), "n").expect("显式 false ⇒ Ok(false)"));
        // NameInvalid：非法角色名（与 load_role 同口径 fail-closed）。
        assert!(matches!(
            load_role_preferred(home.path(), ""),
            Err(RoleError::NameInvalid { .. })
        ));
        assert!(matches!(
            load_role_can_delegate(home.path(), "../x"),
            Err(RoleError::NameInvalid { .. })
        ));
        // ReadFailed：目录占位（preferred=Model / can_delegate=Policy 两个 section 臂）。
        std::fs::create_dir_all(roles_dir(home.path()).join("blocked.toml")).expect("目录占位");
        assert!(matches!(
            load_role_preferred(home.path(), "blocked"),
            Err(RoleError::ReadFailed {
                section: RoleSection::Model,
                ..
            })
        ));
        assert!(matches!(
            load_role_can_delegate(home.path(), "blocked"),
            Err(RoleError::ReadFailed {
                section: RoleSection::Policy,
                ..
            })
        ));
        std::fs::remove_dir_all(roles_dir(home.path()).join("blocked.toml")).expect("清占位");
        // ParseFailed：坏 TOML（两侧）+ preferred 形状非法（空 / 无 `/` 双段）。
        std::fs::write(
            roles_dir(home.path()).join("bad.toml"),
            "[model\npreferred = ",
        )
        .expect("写坏 TOML");
        assert!(matches!(
            load_role_preferred(home.path(), "bad"),
            Err(RoleError::ParseFailed {
                section: RoleSection::Model,
                ..
            })
        ));
        assert!(matches!(
            load_role_can_delegate(home.path(), "bad"),
            Err(RoleError::ParseFailed {
                section: RoleSection::Policy,
                ..
            })
        ));
        for bad in ["", "/m", "p/", "a/b/c"] {
            std::fs::write(
                roles_dir(home.path()).join("shape.toml"),
                format!("[model]\npreferred = \"{bad}\"\n"),
            )
            .expect("写形状非法");
            assert!(
                load_role_preferred(home.path(), "shape").is_err(),
                "形状非法必拒：{bad}"
            );
        }
        // 短名合法（无 `/`，select 侧解释）。
        std::fs::write(
            roles_dir(home.path()).join("short.toml"),
            "[model]\npreferred = \"m2\"\n",
        )
        .expect("写短名");
        assert_eq!(
            load_role_preferred(home.path(), "short")
                .expect("短名合法")
                .as_deref(),
            Some("m2")
        );
    }

    /// 回归守卫：`RolNotFound` 必须**同时**给出两文件职责，且点出 `can_delegate`。
    /// 失效形态（本测试防的就是它，实测踩中过）：原文案只写「编辑 `<name>.md`」，而
    /// `can_delegate` 实际读 `<name>.toml` ⇒ 严格照提示操作的用户**永远打不开**
    /// `delegate`（工具表恒 14 个）。文案与实现脱节不会有编译错、不会有其它测试红，
    /// 只能靠这条钉住。
    #[test]
    fn rolnfotfound_message_names_both_files_and_switch() {
        let home = tempfile::tempdir().expect("tempdir");
        let e = load_role(home.path(), "nope").expect_err("未知角色");
        for lang in crate::i18n::Lang::ALL {
            let m = e.message(lang);
            assert!(m.contains(".md"), "{lang} 面必须提 <name>.md：{m}");
            assert!(
                m.contains(".toml"),
                "{lang} 面必须提 <name>.toml（can_delegate 所在文件）：{m}"
            );
            assert!(
                m.contains("can_delegate"),
                "{lang} 面必须点出开关名 can_delegate（否则用户不知如何开启派生）：{m}"
            );
            assert!(m.contains("true"), "{lang} 面必须给出取值 true：{m}");
        }
    }

    /// **门控翻转（T1）钉板**：`role_or_global_can_delegate` 三态合并判据。
    ///
    /// 失效形态（本条防的就是它）：旧实现「sidecar 缺文件 ⇒ false」且无角色侧全局
    /// 合流 ⇒ 业主设了 `delegate.enabled = true` 并挂了角色后，`delegate` 工具直接
    /// 从工具段消失，模型只能反复「不会触发」（会话日志实证：`roles/` 不存在时
    /// 零 delegate 工具）。
    #[test]
    fn t1_role_or_global_can_delegate_three_state() {
        let home = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(roles_dir(home.path())).expect("建 roles");
        // 无角色 ⇒ 全局开关直通（两向）。
        assert!(role_or_global_can_delegate(home.path(), None, true).expect("无角色 + 全局开"));
        assert!(!role_or_global_can_delegate(home.path(), None, false).expect("无角色 + 全局关"));
        // 未表态（sidecar 缺文件）⇒ 跟随全局（T1 的核心翻转点）。
        assert!(
            role_or_global_can_delegate(home.path(), Some("ghost"), true)
                .expect("缺 sidecar + 全局开 ⇒ 放行"),
            "缺 sidecar 不得再一票否决全局开关"
        );
        assert!(
            !role_or_global_can_delegate(home.path(), Some("ghost"), false)
                .expect("缺 sidecar + 全局关 ⇒ 关")
        );
        // 未表态（sidecar 有文件无字段）⇒ 同样跟随全局。
        std::fs::write(
            roles_dir(home.path()).join("quiet.toml"),
            "tools_allow = [\"fs\"]\n",
        )
        .expect("写");
        assert!(
            role_or_global_can_delegate(home.path(), Some("quiet"), true).expect("无字段 + 开")
        );
        // 显式 true ⇒ 开（即便全局关——角色点头的最短路径）。
        std::fs::write(
            roles_dir(home.path()).join("yes.toml"),
            "can_delegate = true\n",
        )
        .expect("写");
        assert!(role_or_global_can_delegate(home.path(), Some("yes"), false).expect("显式 true"));
        // 显式 false ⇒ 关（唯一否定面，全局开也不翻真）。
        std::fs::write(
            roles_dir(home.path()).join("no.toml"),
            "can_delegate = false\n",
        )
        .expect("写");
        assert!(
            !role_or_global_can_delegate(home.path(), Some("no"), true).expect("显式 false"),
            "显式否定 > 全局便利"
        );
        // 坏 sidecar ⇒ 仍 fail-loud（不吞错）。
        std::fs::write(roles_dir(home.path()).join("bad.toml"), "[oops\n").expect("写坏");
        assert!(role_or_global_can_delegate(home.path(), Some("bad"), true).is_err());
    }
}
