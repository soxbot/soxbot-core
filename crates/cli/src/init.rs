//! `--init`：生成最小可用配置（TC-AC7-1 幂等；裁定 #3/#4）。
//!
//! 两文件逐个处理：存在即**跳过**（不覆盖），不存在才写。
//! 「可用」机测代理：config.json 过 `runtime::Config::from_json_validated`；
//! models.json 结构键齐全 + R13（`apiKey` 为 `$ENV_VAR` 引用）。
//! 全 round-trip（真启动对话）→ TC-AC7-2 e2e → T13。

use soxbot_core::i18n::{Key, Lang};
use std::path::{Path, PathBuf};

use soxbot_runtime::config::Config;
use soxbot_runtime::error::RuntimeError;
use soxbot_runtime::paths::RuntimePaths;

/// `--init` 写盘错误（**唯一错误载体**，替代此前的 `Result<_, String>`）。
///
/// # 为什么分两类（本片实测发现的真缺陷）
///
/// 迁移前这 10 行 `format!(…)` 把两种**不同性质**的载荷粘在同一个 `String` 里：
///
/// 1. **写盘类**（`Backup` / `Overwrite` / `Write`）：载荷 ② = `std::io::Error`，
///    是**平台 OS 报文**（`Permission denied (os error 13)`）⇒ 翻前缀**不产生半翻译**。
/// 2. **`Runtime` 类**（`ensure_root` / 模板自校验）：载荷是
///    [`RuntimeError`] 的 `Display`，**本身就是一条完整句子**（`创建运行时目录 失败（…）`、
///    `config.json 无效：…`）⇒ 外层再套同义前缀会**重复**。
///
/// 第 2 类曾被实测复现为真缺陷（`--init` 打到不可写路径）：
///
/// ```text
/// soxbot init: 创建运行时目录失败：创建运行时目录 失败（/dev/null/x）：Not a directory
///                        ^^^^^^^^^^^^^^^^ 与载荷重复
/// ```
///
/// 故 `Runtime` 变体**不加前缀**、直出载荷（重复缺陷随之消失）。它**仍未翻译**——
/// 那些中文在 `runtime` crate 的 `Display` 里，属 **T5 面**（台账 §23.2 已立判例：
/// 只翻前缀会产出半翻译，比不翻更糟），本片**如实登记不翻**。
#[derive(Debug)]
pub enum InitError {
    /// `.bak` 备份失败（载荷 = 目标路径 + 底层 reason，原样）。
    Backup(PathBuf, String),
    /// `--force` 覆写失败（载荷 = 目标路径 + 底层 reason，原样）。
    Overwrite(PathBuf, String),
    /// 新建写入失败（载荷 = 目标路径 + 底层 reason，原样）。
    Write(PathBuf, String),
    /// `runtime` 侧错误（目录创建 / 模板自校验 / pi 规划）——**直出 `Display`，不加前缀**。
    Runtime(RuntimeError),
}

impl InitError {
    /// 按语言渲染可操作报文（**唯一渲染入口**；同 `ArgsError::message` / `ThemeError::message`）。
    ///
    /// # Panics
    /// 参数个数与键的占位符数不符时 panic（AC-6：宁可响亮失败，也不静默把 `{}` 留在界面上）。
    #[must_use]
    pub fn message(&self, lang: Lang) -> String {
        match self {
            InitError::Backup(p, why) => {
                Key::InitErrBackup.render(lang, &[&p.display().to_string(), why])
            }
            InitError::Overwrite(p, why) => {
                Key::InitErrOverwrite.render(lang, &[&p.display().to_string(), why])
            }
            InitError::Write(p, why) => {
                Key::InitErrWrite.render(lang, &[&p.display().to_string(), why])
            }
            // T5 面：`RuntimeError::Display` 的中文未迁（见类型文档第 2 类）。
            InitError::Runtime(e) => e.to_string(),
        }
    }
}

impl std::fmt::Display for InitError {
    /// zh 面（无参形态；同 [`crate::pi_theme::ThemeError`] 判例）。
    ///
    /// 调用点有 `lang` 时应用 [`InitError::message`]，本 impl 只服务不支持语言的场合。
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message(Lang::Zh))
    }
}

impl std::error::Error for InitError {}

/// 单文件结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InitFileOutcome {
    /// 不存在 ⇒ 写入。
    Created(PathBuf),
    /// 已存在 ⇒ 跳过（不覆盖）。
    Skipped(PathBuf),
    /// 已存在且 `--force` ⇒ 先存 `.bak` 再覆写模板。
    Forced(PathBuf),
}

impl InitFileOutcome {
    pub fn path(&self) -> &Path {
        match self {
            InitFileOutcome::Created(p)
            | InitFileOutcome::Skipped(p)
            | InitFileOutcome::Forced(p) => p,
        }
    }

    /// 结果动词（`created` 是**机器标识**，三种语言同形，不翻译；skipd/forced 的后半
    /// 是**人读说明** ⇒ 按语言取词）。
    ///
    /// ★ 与其余面同款：`created` / `skipped` / `forced` 三个词是脚本/测试依赖的机读字段
    /// （`cli_entry` 断言 `stdout.contains("skipped")`），故只翻括号内的说明。
    pub fn verb(&self, lang: Lang) -> String {
        match self {
            InitFileOutcome::Created(_) => "created".to_string(),
            InitFileOutcome::Skipped(_) => Key::InitVerSkipped.get(lang).to_string(),
            InitFileOutcome::Forced(_) => Key::InitVerForced.get(lang).to_string(),
        }
    }
}

/// init 报告（逐文件结果；供 main 打印）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitReport {
    /// 两个**受契约保护**的配置文件（`config.json` / `models.json`）。
    ///
    /// ★ TC-AC7-1 **冻结**：本向量恒为 2 项（`created`/`skipped`/`forced` 各 ×2），
    ///   `cli_entry` 与 i18n 键都依赖它 ⇒ **任何新增生成物都不得塞进这里**。
    pub outcomes: Vec<InitFileOutcome>,
    /// `--init` 附带的 `roles/EXAMPLE.toml` 结果（**不进 `outcomes`**，见上）。
    ///
    /// 为什么单独一个字段而不是塞进 `outcomes`：塞进去会改 TC-AC7-1 冻结的两文件契约
    /// （属扩张契约）；而不汇报又违反「不静默写盘」⇒ 单列一格，既守契约又如实记账。
    ///
    /// 为什么只写 `.toml` 不写 `.md`：`list_roles` 只认 `.md` ⇒ 纯 `.toml` 示例
    /// **不构成任何角色**（`--role` 仍 fail-closed，工具表仍是 14 个），不会凭空
    /// 多出一个假角色。
    pub role_example: Option<InitFileOutcome>,
    /// 本次是否**实际写入了**用户文档（S9 / D10=A）。
    ///
    /// 只在本次确有写入时为真（`UpToDate` ⇒ false）——调用方据此**只提示一次**文档位置，
    /// 避免每次 `--init` 都重复打印一行。
    pub docs_written: bool,
}

impl InitReport {
    /// 全 skipped？（幂等二次运行）
    ///
    /// ★ 必须**连示例一起**判定：否则「两文件都 skipped、示例刚 created」会误报
    ///   「全部已存在、未覆盖任何文件」，与紧接着打印的 `created roles/EXAMPLE.toml` 矛盾。
    pub fn all_skipped(&self) -> bool {
        self.outcomes
            .iter()
            .all(|o| matches!(o, InitFileOutcome::Skipped(_)))
            && self
                .role_example
                .as_ref()
                .is_none_or(|o| matches!(o, InitFileOutcome::Skipped(_)))
    }
}

/// `roles/EXAMPLE.toml` 示例内容（**纯注释** ⇒ 解析后全取默认值）。
///
/// # 为什么全是注释
///
/// 1. **不能含中文**：`scripts/check-i18n-hardcoded.py` 对 `crates/*/src/**/*.rs` 的裸 CJK
///    字面量做**只降不升**的棘轮（`scripts/i18n-baseline.txt` 现为 `cli=0`）⇒ 这里写中文
///    会直接把门禁顶红。
/// 2. **不能真生效**：全注释 ⇒ `toml::from_str` 得到空表 ⇒ `can_delegate` 缺省「未表态」
///    （派生门控跟随全局 `delegate.enabled`，见 roles.rs `load_role_can_delegate`）、
///    工具策略缺省「全允许」、`[model]` 缺省「不覆盖」⇒ 即使用户把文件名改成
///    `<name>.toml` 也不会意外改变行为。
/// 3. 示例值必须是**真实合法值**（组名取自 `TOOL_GROUP_NAMES`，档位取自
///    `THINKING_LEVELS`）——照抄会报错的示例比没有示例更糟。
const ROLE_EXAMPLE_TOML: &str = r#"# soxbot role sidecar example (this file is inert: every line is a comment).
#
# A working role needs TWO files, both named after the role:
#   <name>.md    role prompt -- its presence is what makes the role exist
#   <name>.toml  this sidecar (optional; absent = all tools allowed, no delegate)
#
# Uncomment what you need, then copy/rename to <name>.toml next to <name>.md.

# Spawn permission for the `delegate` tool (TOP-LEVEL field, not inside [model]).
# Three-state gate: absent/undeclared = follow the global delegate.enabled switch;
# `false` = this role can never spawn subagents; `true` = this role can.
# can_delegate = true

# Tool policy by GROUP. Group names: bash fs git search net skill mcp.
# tools_allow = ["fs", "search"]
# tools_deny = ["net"]

# [model]
# preferred = "openai/gpt-4o"        # "provider/model", or a short model name
# thinking = "medium"              # off minimal low medium high xhigh max
"#;

/// `roles/EXAMPLE.toml` 文件名。
///
/// 用全大写 + `EXAMPLE` 而非 `example`：一眼可辨是模板；且它**没有同名 `.md`** ⇒
/// `list_roles` 不收录（不构成角色）。用户改名为 `<name>.toml` 配上 `<name>.md` 即生效。
const ROLE_EXAMPLE_NAME: &str = "EXAMPLE.toml";

/// 生成 config.json 内容（键名以 runtime::Config 的 serde 形状逐字为准：
/// `schema_version` snake_case + 其余 camelCase）。
///
/// **#223 M3（Windows port）**：路径必须按 JSON 字符串规则转义——Windows 路径
/// 含反斜杠（`C:\Users\…`），直接插入会形成非法转义（`\U`）⇒ `--init` 写出的
/// config.json 自己解析失败（实测于 Windows 主机：`invalid escape at line 6
/// column 21`）。转义走 `serde_json::to_string`，不手写转义表。
fn config_json(paths: &RuntimePaths) -> String {
    let session_dir = paths.root().join("sessions").display().to_string();
    let log_dir = paths.root().join("logs").display().to_string();
    // JSON 字符串转义：加引号后直接作为 JSON 字面量插入（`serde_json` 是既有依赖）。
    let quote = |s: &str| serde_json::Value::String(s.to_string()).to_string();
    format!(
        r#"{{
  "schema_version": 1,
  "defaultProvider": "openai",
  "defaultModel": "gpt-4o",
  "defaultThinkingLevel": "off",
  "sessionDir": {},
  "approval": {{ "mode": "ask" }},
  "concurrency": {{ "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" }},
  "logging": {{ "level": "info", "dir": {} }}
}}
"#,
        quote(&session_dir),
        quote(&log_dir)
    )
}

/// 生成 models.json 内容（T5 schema；R13：`apiKey` 必须是 `$ENV_VAR` 引用；
/// 默认 provider=openai / model=gpt-4o，端点为 OpenAI 官方 API（OpenAI completions 兼容）。
/// 开源占位：用户拿到后改成自己的网关/本地算力即可；不指向任何私有网关。
fn models_json() -> String {
    r#"{
  "providers": {
    "openai": {
      "api": "openai-completions",
      "baseUrl": "https://api.openai.com",
      "apiKey": "$OPENAI_API_KEY",
      "models": {
        "gpt-4o": {
          "name": "GPT-4o",
          "reasoning": false,
          "contextWindow": 128000,
          "maxTokens": 16384
        }
      }
    }
  }
}
"#
    .to_string()
}

/// 执行 init（裁定 #3：逐文件幂等；裁定 #4：写后自校验，模板本身非法即 fail-closed）。
///
/// # Errors
/// 目录创建/写入失败；自校验失败（模板 bug ⇒ 立即暴露）。
pub fn run_init(paths: &RuntimePaths) -> Result<InitReport, InitError> {
    run_init_with(paths, false)
}

/// init 执行（`--force`：已存在文件先存 `.bak` 再覆写模板——显式告知，不静默）。
///
/// # Errors
/// 目录创建/写盘失败；模板自校验失败。
pub fn run_init_with(paths: &RuntimePaths, force: bool) -> Result<InitReport, InitError> {
    paths.ensure_root().map_err(InitError::Runtime)?;

    // cli-surface.md §4 step 1 承诺「创建 ~/.soxbot/ 目录骨架（sessions / artifacts /
    // roles / skills / logs）」，但 `ensure_root` 只建根目录本身 ⇒ `roles/` 此前**不存在**。
    // 后果实测（#173 M4 落地后）：用户拿到「角色不存在」的提示后去 `roles/` 放文件，
    // 目录都不存在；`<name>.toml` 更无处可放。
    // 只建目录、**不写角色模板**：写 `<name>.md`/`<name>.toml` 会改 TC-AC7-1 冻结的
    // 「两文件」契约（见 `cli_entry::tc_ac7_1_binary_init_creates_then_idempotent`），
    // 属扩张契约。示例以**纯注释** `EXAMPLE.toml` 交付（见 [`ROLE_EXAMPLE_TOML`]）。
    let roles_dir = soxbot_core::prompt::roles_dir(paths.root());
    std::fs::create_dir_all(&roles_dir)
        .map_err(|e| InitError::Write(roles_dir.clone(), e.to_string()))?;

    // 自校验先行：模板必须能通过 runtime 配置校验（fail-closed）。
    let cfg = config_json(paths);
    Config::from_json_validated(&cfg).map_err(InitError::Runtime)?;

    let mut outcomes = Vec::new();
    for (path, content) in [
        (paths.root().join("config.json"), cfg),
        (paths.root().join("models.json"), models_json()),
    ] {
        if path.exists() {
            if force {
                let bak = path.with_extension("json.bak");
                std::fs::copy(&path, &bak)
                    .map_err(|e| InitError::Backup(path.clone(), e.to_string()))?;
                std::fs::write(&path, content)
                    .map_err(|e| InitError::Overwrite(path.clone(), e.to_string()))?;
                outcomes.push(InitFileOutcome::Forced(path));
            } else {
                outcomes.push(InitFileOutcome::Skipped(path));
            }
        } else {
            std::fs::write(&path, content)
                .map_err(|e| InitError::Write(path.clone(), e.to_string()))?;
            outcomes.push(InitFileOutcome::Created(path));
        }
    }

    // 示例 sidecar：**不进 `outcomes`**（守住 TC-AC7-1 的两文件契约）。
    // 幂等口径与两文件一致：存在即跳过，`--force` 时先 `.bak` 再覆盖。
    let example_path = roles_dir.join(ROLE_EXAMPLE_NAME);
    let role_example = if example_path.exists() {
        if force {
            let bak = example_path.with_extension("toml.bak");
            std::fs::copy(&example_path, &bak)
                .map_err(|e| InitError::Backup(example_path.clone(), e.to_string()))?;
            std::fs::write(&example_path, ROLE_EXAMPLE_TOML)
                .map_err(|e| InitError::Overwrite(example_path.clone(), e.to_string()))?;
            InitFileOutcome::Forced(example_path)
        } else {
            InitFileOutcome::Skipped(example_path)
        }
    } else {
        std::fs::write(&example_path, ROLE_EXAMPLE_TOML)
            .map_err(|e| InitError::Write(example_path.clone(), e.to_string()))?;
        InitFileOutcome::Created(example_path)
    };

    // S9 / D10=A：`--init` 同样落盘用户文档（幂等；版本一致不写）。
    // 失败只告警不阻断——文档是辅助资产。
    let docs_written = match crate::user_docs::sync_docs(paths.root()) {
        Ok(crate::user_docs::DocsSync::Written { .. }) => true,
        Ok(crate::user_docs::DocsSync::UpToDate) => false,
        Err(_) => false,
    };

    Ok(InitReport {
        outcomes,
        role_example: Some(role_example),
        docs_written,
    })
}

/// 同步用户文档（S9 / D10=A）：`--init` 与每次启动都调，幂等（版本一致不写）。
///
/// 为什么**不**放进 [`InitReport`]：`outcomes` 是 TC-AC7-1 冻结的两文件契约（恒 2 项），
/// 文档是 6 篇 + 一个版本标记 ⇒ 单列调用，既守契约又不静默。
///
/// 失败 ⇒ 只回一行告警（**不阻断**调用方）——文档是辅助资产，用户没它也能干活。
pub fn sync_user_docs(paths: &RuntimePaths) -> Option<String> {
    match crate::user_docs::sync_docs(paths.root()) {
        Ok(_) => None,
        Err(why) => Some(why),
    }
}

/// 默认配置里**缺失**的文件（`config.json` / `models.json`）。
///
/// 空表 = 已初始化（无需询问）。顺序固定（`config.json` 在前），供提示文案稳定引用。
/// 只判「文件不存在」——存在但损坏属另一件事，仍由 `Config::load` fail-closed 报出。
/// 用 `symlink_metadata` 而非 `exists()`：**悬空符号链接**算「存在」（否则会提示
/// 「缺失」并穿过链接写盘），此时由 `Config::load` 的 fail-loud 收尾。
#[must_use]
pub fn missing_defaults(paths: &RuntimePaths) -> Vec<PathBuf> {
    ["config.json", "models.json"]
        .into_iter()
        .map(|name| paths.root().join(name))
        .filter(|path| std::fs::symlink_metadata(path).is_err())
        .collect()
}

/// S6：判断**已存在**的默认配置能否真正拿来跑（配置在、但选不出默认 provider/model 的凭据）。
///
/// 返回 `Some(原因)` = 不可用；`None` = 可用（或判断本身不适用，见下）。
///
/// 判据与运行时**同源**：`config.json` 能加载 + `models.json` 能加载 +
/// `ModelsConfig::select_with_store`（`config.useKeychain` 决定带不带 store）能解析出
/// 默认 provider/model 的凭据。运行时发请求走的就是这条链，两处不会各说各话。
///
/// **只在「无显式模型覆写」时调用**：用户给了 `--provider` / `--model` / `--api-key`
/// 就是自己绕开默认配置，这是合法用法，不该被判成「不可用」而拉去重引导。
///
/// 注意 `select_with_store` 的既有语义：provider 段**完全没有鉴权**（既无 `apiKey`
/// 也无 `auth`）⇒ `Ok`（本地 mock / 无需鉴权的端点合法）；`apiKey` 存在但解析不出
/// 值 ⇒ `Err`。所以本判据不会误伤无鉴权的 mock 用例。
#[must_use]
pub fn default_config_unusable(
    paths: &RuntimePaths,
    has_explicit_override: bool,
) -> Option<String> {
    if has_explicit_override {
        return None;
    }
    let config = match Config::load(&paths.root().join("config.json")) {
        Ok(c) => c,
        // 配置本身坏了/读不了：那是另一类故障，交给既有 `Config::load` fail-loud 报出，
        // 不要在这里判成「重新引导」——重引导会掩盖真正的错误。
        Err(_) => return None,
    };
    let models = match soxbot_core::provider::ModelsConfig::load(&paths.root().join("models.json"))
    {
        Ok(m) => m,
        Err(_) => return None,
    };
    let env = |name: &str| std::env::var(name).ok();
    let result = if config.use_keychain {
        let store = soxbot_core::provider::keychain::default_store(paths.root());
        models.select_with_store(
            &config.default_provider,
            &config.default_model,
            &env,
            Some(&store),
        )
    } else {
        models.select(&config.default_provider, &config.default_model, &env)
    };
    result.err().map(|e| e.to_string())
}

/// 解析首次运行询问的回答：仅 `y` / `yes`（忽略大小写与首尾空白）视为同意。
///
/// 缺省（空行、EOF、任何其它输入）一律**不同意**——默认安全，不静默写盘。
#[must_use]
pub fn prompt_accepts(answer: &str) -> bool {
    matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn tmp_paths() -> (tempfile::TempDir, RuntimePaths) {
        let d = tempfile::tempdir().expect("tmpdir");
        let root = d.path().to_path_buf(); // 先算 root 再返回（E0382 move-then-borrow，T3/T4 教训）
        (d, RuntimePaths::from_root(root))
    }

    /// `missing_defaults`：空目录认两个文件为缺失；`run_init` 之后为空表。
    #[test]
    fn missing_defaults_reports_both_then_none_after_init() {
        let (_d, paths) = tmp_paths();
        let before = missing_defaults(&paths);
        assert_eq!(before.len(), 2, "空目录应认两文件都缺失：{before:?}");
        assert!(before[0].ends_with("config.json"), "顺序固定：{before:?}");
        assert!(before[1].ends_with("models.json"), "顺序固定：{before:?}");

        run_init(&paths).expect("init");
        assert!(
            missing_defaults(&paths).is_empty(),
            "init 后两文件都在，不应再报缺失"
        );
    }

    /// `missing_defaults`：只有一个文件缺失时，只报那一个（不误报已存在的）。
    #[test]
    fn missing_defaults_reports_only_the_absent_one() {
        let (_d, paths) = tmp_paths();
        run_init(&paths).expect("init");
        std::fs::remove_file(paths.root().join("models.json")).expect("删 models.json");
        let missing = missing_defaults(&paths);
        assert_eq!(missing.len(), 1);
        assert!(missing[0].ends_with("models.json"), "{missing:?}");
    }

    /// `missing_defaults`：**悬空符号链接**算「存在」（不得判缺失、不得穿过链接写盘）。
    ///
    /// 这是复评 m-R2-2 要求钉住的行为：曾用 `Path::exists()`（跟随链接）⇒ 悬空链接被判
    /// 缺失，`run_init_with` 的 `fs::write` 会穿过链接写到 `~/.soxbot/` 之外的任意路径。
    #[test]
    fn missing_defaults_treats_dangling_symlink_as_present() {
        let (_d, paths) = tmp_paths();
        run_init(&paths).expect("init");
        let cfg = paths.root().join("config.json");
        std::fs::remove_file(&cfg).expect("删 config.json");
        #[cfg(unix)]
        {
            let target = _d.path().join("outside-target.json");
            std::os::unix::fs::symlink(&target, &cfg).expect("建悬空符号链接");
            let missing = missing_defaults(&paths);
            assert!(
                !missing.iter().any(|p| p.ends_with("config.json")),
                "悬空符号链接必须算存在（否则会穿过链接写盘）：{missing:?}"
            );
            assert!(!target.exists(), "判缺失检查本身不得写盘：{target:?}");
        }
        #[cfg(not(unix))]
        let _ = cfg;
    }

    /// `prompt_accepts`：只有 y/yes（忽略大小写与首尾空白）算同意；缺省拒绝。
    #[test]
    fn prompt_accepts_only_explicit_yes() {
        for yes in ["y", "Y", "yes", "YES", "  y  ", "Yes\n"] {
            assert!(prompt_accepts(yes), "{yes:?} 应视为同意");
        }
        for no in ["", "\n", "n", "N", "no", "maybe", "yep", "1", "\u{4e00}"] {
            assert!(!prompt_accepts(no), "{no:?} 不得视为同意");
        }
    }

    /// `default_config_unusable`（S6）：三种判据状态 + 显式覆写跳过。
    ///
    /// 这条断的是「**与运行时同源**」这个契约——它调的就是运行时发请求用的
    /// `ModelsConfig::select*`。若两处口径将来分叉，本测试会先红。
    #[test]
    fn default_config_unusable_matches_runtime_selection() {
        let (_d, paths) = tmp_paths();
        // 手写一对配置（不用 run_init 的模板，才能精确控制 apiKey 形态）。
        let cfg = |provider: &str, model: &str| {
            serde_json::json!({
                "schema_version": 1,
                "defaultProvider": provider,
                "defaultModel": model,
                "defaultThinkingLevel": "off",
                "sessionDir": paths.root().join("sessions").display().to_string(),
                "approval": {"mode": "ask"},
                "concurrency": {"max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo"},
                "logging": {"level": "info", "dir": paths.root().join("logs").display().to_string()}
            })
        };
        let write_models = |body: serde_json::Value| {
            std::fs::write(
                paths.root().join("models.json"),
                serde_json::to_string(&body).expect("序列化"),
            )
            .expect("写 models.json");
        };

        // ① apiKey 引用一个**不存在**的 ENV ⇒ 不可用，原因点名该变量。
        std::fs::write(
            paths.root().join("config.json"),
            serde_json::to_string(&cfg("p", "m")).expect("序列化"),
        )
        .expect("写 config.json");
        write_models(serde_json::json!({"providers": {"p": {
            "api": "openai-completions",
            "baseUrl": "http://127.0.0.1:1",
            "apiKey": "$SOXBOT_S6_UNSET_ENV_FOR_TEST",
            "models": {"m": {"contextWindow": 1000, "maxTokens": 100}}
        }}}));
        let why = default_config_unusable(&paths, false).expect("应判为不可用");
        assert!(
            why.contains("SOXBOT_S6_UNSET_ENV_FOR_TEST"),
            "原因应点名缺失的 ENV：{why}"
        );

        // ② 显式覆写（`--provider`/`--model`/`--api-key`）⇒ **不判定**（用户已自己指定）。
        assert_eq!(
            default_config_unusable(&paths, true),
            None,
            "有显式覆写时不得判为不可用"
        );

        // ③ provider 段**完全没有鉴权**（无 apiKey / 无 auth）⇒ 可用。
        //    这正是既有 mock e2e（baseUrl 指本地端口、不写 apiKey）的形态——不得误伤。
        write_models(serde_json::json!({"providers": {"p": {
            "api": "openai-completions",
            "baseUrl": "http://127.0.0.1:1",
            "models": {"m": {"contextWindow": 1000, "maxTokens": 100}}
        }}}));
        assert_eq!(
            default_config_unusable(&paths, false),
            None,
            "无鉴权 provider 是合法形态（本地 mock），不得判为不可用"
        );

        // ④ provider / model 名对不上 ⇒ 不可用。
        std::fs::write(
            paths.root().join("config.json"),
            serde_json::to_string(&cfg("nosuch", "m")).expect("序列化"),
        )
        .expect("写 config.json");
        assert!(
            default_config_unusable(&paths, false).is_some(),
            "未知 provider 名应判为不可用"
        );
    }

    /// TC-AC7-1（第一次）：created×2 + config 过 runtime 校验 + models 结构键 + R13。
    #[test]
    fn tc_ac7_1_first_init_creates_both_files() {
        let (_d, paths) = tmp_paths();
        let report = run_init(&paths).expect("首次 init");
        assert_eq!(report.outcomes.len(), 2);
        assert!(
            report
                .outcomes
                .iter()
                .all(|o| matches!(o, InitFileOutcome::Created(_)))
        );
        // config.json：能通过 runtime 全校验（「可用」机测代理）
        let cfg_text = std::fs::read_to_string(paths.root().join("config.json")).expect("读回");
        Config::from_json_validated(&cfg_text).expect("生成配置必须可用");
        // models.json：结构键齐全 + R13
        let models_text = std::fs::read_to_string(paths.root().join("models.json")).expect("读回");
        let v: Value = serde_json::from_str(&models_text).expect("合法 JSON");
        let provider = &v["providers"]["openai"];
        assert_eq!(provider["api"], "openai-completions");
        assert_eq!(provider["baseUrl"], "https://api.openai.com");
        let key = provider["apiKey"].as_str().expect("apiKey");
        assert!(key.starts_with('$'), "R13：必须是 $ENV_VAR 引用：{key}");
        let model = &provider["models"]["gpt-4o"];
        assert!(model["contextWindow"].as_u64().expect("contextWindow") > 0);
        assert!(model["maxTokens"].as_u64().expect("maxTokens") > 0);
    }

    /// TC-AC7-1（第二次）：skipped×2 且**哨兵内容不被覆盖**（幂等）。
    #[test]
    fn tc_ac7_1_second_init_is_idempotent() {
        let (_d, paths) = tmp_paths();
        run_init(&paths).expect("首次");
        let sentinel = "{/* 哨兵：二次 init 不得覆盖 */}";
        std::fs::write(paths.root().join("config.json"), sentinel).expect("预写哨兵");
        std::fs::write(paths.root().join("models.json"), sentinel).expect("预写哨兵");

        let report = run_init(&paths).expect("二次 init");
        assert!(report.all_skipped(), "二次必须全 skipped：{report:?}");
        assert_eq!(
            std::fs::read_to_string(paths.root().join("config.json")).expect("读回"),
            sentinel,
            "已存在文件不得覆盖"
        );
        assert_eq!(
            std::fs::read_to_string(paths.root().join("models.json")).expect("读回"),
            sentinel
        );
    }

    /// 生成路径落点 = paths.root()（SOXBOT_HOME 语义随 runtime）。
    #[test]
    fn report_paths_are_under_root() {
        let (_d, paths) = tmp_paths();
        let report = run_init(&paths).expect("init");
        for o in &report.outcomes {
            assert!(o.path().starts_with(paths.root()), "{}", o.path().display());
        }
    }

    /// 回归守卫：`--init` 必须创建 `roles/` 目录骨架。
    ///
    /// 失效形态（实测踩中过）：`cli-surface.md` §4 step 1 承诺建 sessions/artifacts/
    /// roles/skills/logs 骨架，但 `ensure_root` **只建根目录** ⇒ 用户按提示去
    /// `roles/` 放 `<name>.md` / `<name>.toml` 时**目录都不存在**，派生开关无处落。
    /// 本测试只钉「目录存在」，**不钉角色模板文件**（那会改 TC-AC7-1 的两文件契约）。
    #[test]
    fn init_creates_roles_dir_skeleton() {
        let (_d, paths) = tmp_paths();
        run_init(&paths).expect("init");
        let roles = soxbot_core::prompt::roles_dir(paths.root());
        assert!(roles.is_dir(), "roles/ 骨架必须存在：{}", roles.display());
        // 只建目录：不得凭空生成角色**文件**（`roles/` 盘上仍只有 EXAMPLE.toml）。
        // C 项起内置角色恒在清单里（编入二进制，非盘上文件）——这不是「自动生成」，
        // 所以断言口径改为「盘上无用户角色文件」而非「清单为空」。
        let on_disk: Vec<_> = std::fs::read_dir(&roles)
            .expect("roles/")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(
            on_disk,
            vec![
                soxbot_core::prompt::roles_dir(paths.root())
                    .join(ROLE_EXAMPLE_NAME)
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .to_string()
            ],
            "盘上不得生成角色文件（只有 EXAMPLE.toml 示例）：{on_disk:?}"
        );
        // 内置角色恒可用（C 项承诺：开箱即用）。
        assert!(
            soxbot_core::prompt::list_roles(paths.root())
                .iter()
                .any(|r| r == "reviewer"),
            "内置角色应在清单里"
        );
        // 幂等：二次 init 不报错。
        run_init(&paths).expect("二次 init");
    }

    /// A（发现性收尾）：`--init` 交付 `roles/EXAMPLE.toml` 示例，且它**不构成角色**。
    ///
    /// 三条不变量（任一条破 ⇒ 本测试红）：
    /// 1. **不进 `outcomes`**：TC-AC7-1 冻结的「两文件」契约不得被撑破；
    /// 2. **不构成角色**：`list_roles` 只认 `.md` ⇒ `--role` 仍 fail-closed（否则零配置
    ///    基线上凭空多出一个假角色，直接违反 AC-6）；
    /// 3. **示例内容可解析且全默认**：纯注释 ⇒ `can_delegate=false`、策略全允许、
    ///    不覆盖模型（照抄示例不会意外改变行为）。
    #[test]
    fn init_writes_role_example_without_breaking_two_file_contract() {
        let (_d, paths) = tmp_paths();
        let report = run_init(&paths).expect("init");

        // 1) 契约不破：仍恒为 2 项。
        assert_eq!(
            report.outcomes.len(),
            2,
            "TC-AC7-1 两文件契约不得被示例撑破：{:?}",
            report.outcomes
        );
        let ex = report.role_example.as_ref().expect("应产出示例结果");
        assert!(
            matches!(ex, InitFileOutcome::Created(_)),
            "首次应 created：{ex:?}"
        );
        let ex_path = ex.path();
        assert_eq!(
            ex_path,
            soxbot_core::prompt::roles_dir(paths.root()).join(ROLE_EXAMPLE_NAME)
        );
        assert!(ex_path.is_file(), "示例文件应落盘：{}", ex_path.display());

        // 2) 不构成角色：`--role EXAMPLE` 仍走 NotFound 分支（内置清单里也没这个名字）。
        assert!(
            !soxbot_core::prompt::list_roles(paths.root())
                .iter()
                .any(|r| r == "EXAMPLE"),
            "示例不得出现在角色清单里"
        );
        let err =
            soxbot_core::prompt::load_role(paths.root(), "EXAMPLE").expect_err("示例不得冒充角色");
        assert!(
            matches!(err, soxbot_core::prompt::RoleError::NotFound { .. }),
            "应为 NotFound：{err:?}"
        );

        // 3) 内容口径：纯注释 ⇒ 解析后全默认（真生效的示例比没有更糟）。
        let text = std::fs::read_to_string(ex_path).expect("读回");
        assert_eq!(text, ROLE_EXAMPLE_TOML, "落盘内容应与常量逐字一致");
        for line in text.lines() {
            let t = line.trim();
            assert!(
                t.is_empty() || t.starts_with('#'),
                "示例必须**每行**都是注释（否则会真生效）：{line}"
            );
        }
        // 无裸 CJK：i18n 裸字面量棘轮（scripts/i18n-baseline.txt 现为 cli=0）。
        assert!(
            !ROLE_EXAMPLE_TOML
                .chars()
                .any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c)
                    || ('\u{3040}'..='\u{30FF}').contains(&c)),
            "示例不得含 CJK（会把 i18n 棘轮顶红）"
        );
        // 示例里出现的组名/档位必须是**真实合法值**（照抄会报错的示例更糟）。
        for g in ["fs", "search", "net"] {
            assert!(
                soxbot_core::tools::registry::TOOL_GROUP_NAMES.contains(&g),
                "示例组名 {g} 不在 TOOL_GROUP_NAMES"
            );
        }
        assert!(
            soxbot_core::provider::thinking::THINKING_LEVELS.contains(&"medium"),
            "示例档位 medium 不合法"
        );

        // 幂等：二次 skipped，且 all_skipped 必须**连示例一起**判定。
        let second = run_init(&paths).expect("二次 init");
        assert!(
            matches!(second.role_example, Some(InitFileOutcome::Skipped(_))),
            "二次应 skipped：{:?}",
            second.role_example
        );
        assert!(second.all_skipped(), "两文件 + 示例全 skipped 才算全跳过");
    }

    /// **S9 验收**：`--init` 同样落盘用户文档；首次 `docs_written=true`、二次 `false`，
    /// 且**两文件契约不变**（文档不得塞进 `outcomes`）。
    #[test]
    fn s9_init_writes_docs_and_reports_once() {
        let (_d, paths) = tmp_paths();
        let first = run_init_with(&paths, false).expect("首次");
        assert!(first.docs_written, "首次应写入文档");
        assert_eq!(first.outcomes.len(), 2, "两文件契约不得被文档撑破");
        let dir = crate::user_docs::docs_dir(paths.root());
        for (name, _) in crate::user_docs::DOCS {
            assert!(dir.join(name).is_file(), "{name} 应落盘");
        }
        let second = run_init(&paths).expect("二次");
        assert!(!second.docs_written, "二次应判已最新（不重写）");
        assert!(
            second.outcomes.iter().all(|o| matches!(
                o,
                InitFileOutcome::Skipped(_)
            )),
            "二次两文件仍 skipped"
        );
    }

    /// `all_skipped` 的**反向**守卫：两文件 skipped 但示例 newly created ⇒ 不得报
    /// 「全部已存在、未覆盖任何文件」（那会与紧接着打印的 `created roles/EXAMPLE.toml`
    /// 自相矛盾）。
    #[test]
    fn all_skipped_is_false_when_only_example_is_created() {
        let (_d, paths) = tmp_paths();
        let report = run_init(&paths).expect("首次");
        // 手工构造「两文件 skipped + 示例 created」形态（真实二次运行不会同时出现，
        // 但该组合是本函数的语义边界）。
        let mut probe = InitReport {
            outcomes: report
                .outcomes
                .iter()
                .map(|o| InitFileOutcome::Skipped(o.path().to_path_buf()))
                .collect(),
            role_example: Some(InitFileOutcome::Created(
                soxbot_core::prompt::roles_dir(paths.root()).join(ROLE_EXAMPLE_NAME),
            )),
            docs_written: false,
        };
        assert!(!probe.all_skipped(), "示例 created ⇒ 不得报全 skipped");
        probe.role_example = Some(InitFileOutcome::Skipped(
            soxbot_core::prompt::roles_dir(paths.root()).join(ROLE_EXAMPLE_NAME),
        ));
        assert!(probe.all_skipped(), "三者全 skipped ⇒ 才报全跳过");
        probe.role_example = None;
        assert!(probe.all_skipped(), "无示例时只看两文件");
    }

    /// TC-D2-6：--force——.bak 备份 + Forced 结果 + 模板回填。
    #[test]
    fn t4_init_force_backup() {
        let (dir, paths) = tmp_paths();
        run_init(&paths).expect("首次");
        let cfg_path = paths.root().join("config.json");
        std::fs::write(&cfg_path, "{ \"user-edit\": true }").expect("用户改");
        let report = run_init_with(&paths, true).expect("force");
        assert!(
            report
                .outcomes
                .iter()
                .all(|o| matches!(o, InitFileOutcome::Forced(_)))
        );
        let bak = cfg_path.with_extension("json.bak");
        assert!(bak.exists());
        assert!(
            std::fs::read_to_string(bak)
                .expect("bak")
                .contains("user-edit")
        );
        // 回填后仍是合法模板。
        assert!(
            Config::from_json_validated(&std::fs::read_to_string(&cfg_path).expect("读")).is_ok()
        );
        drop(dir);
    }

    /// **#223 M3 回归守卫**：路径含反斜杠（Windows 形 `C:\Users\…`）时生成的
    /// config.json 必须仍是合法 JSON。
    ///
    /// 修前：`format!` 把路径直接插进 JSON 字符串 ⇒ `\U` 非法转义 ⇒ `--init`
    /// 自己写出的 config.json 解析失败（Windows 主机实测：`invalid escape at
    /// line 6 column 21`）。修后：路径经 JSON 字符串转义插入。
    ///
    /// 判据对象是**解析结果**（不是字符串包含）：只要还能 parse 成 Config，
    /// 任何转义写法都算过；写成非法 JSON 立刻失败。
    #[test]
    fn config_json_escapes_backslash_paths() {
        // 在 Unix 上造不出 `C:\` 根，但 `config_json` 只读 `paths.root()` 的
        // display 字符串 ⇒ 用一个含反斜杠的临时根即可复现同一形状。
        let dir = tempfile::tempdir().expect("tmpdir");
        let weird = dir.path().join("a\\b");
        let paths = RuntimePaths::from_root(weird.clone());
        let json = config_json(&paths);
        assert!(
            json.contains("a\\\\b"),
            "反斜杠必须被转义成 `\\\\`，实得：{json}"
        );
        // 解析成功即判据达成（修前这里 Err: invalid escape）。
        let parsed: serde_json::Value =
            serde_json::from_str(&json).expect("生成的 config.json 必须是合法 JSON");
        assert_eq!(
            parsed["sessionDir"].as_str().expect("sessionDir"),
            weird.join("sessions").display().to_string(),
            "转义后解析回来的路径必须与原路径逐字相同"
        );
    }

    // ────────────── #169 T3 第五片：`--init` 错误体入表（AC-3 / AC-5 / AC-10） ──────────────

    /// 错误样本（三语守卫共用；覆盖全部变体，新增变体不加样本 ⇒ 守卫覆盖面会缩水，
    /// 故另有 `t169_init_error_variants_are_all_covered` 用 `match` 穷尽钉住）。
    fn init_error_samples() -> Vec<InitError> {
        vec![
            InitError::Backup(PathBuf::from("/h/config.json.bak"), "denied".to_string()),
            InitError::Overwrite(PathBuf::from("/h/config.json"), "denied".to_string()),
            InitError::Write(PathBuf::from("/h/models.json"), "denied".to_string()),
        ]
    }

    /// **穷尽性绊线**：新增 `InitError` 变体而不进 `init_error_samples` ⇒ 编译失败。
    ///
    /// 没有这条，「新变体没人测三语」会静默发生（样本表是手写的第二份清单）。
    #[test]
    fn t169_init_error_variants_are_all_covered() {
        let classify = |e: &InitError| match e {
            InitError::Backup(..) => "Backup",
            InitError::Overwrite(..) => "Overwrite",
            InitError::Write(..) => "Write",
            InitError::Runtime(_) => "Runtime",
        };
        let mut seen: Vec<&str> = init_error_samples().iter().map(classify).collect();
        seen.sort_unstable();
        seen.dedup();
        // `Runtime` 不取词（直出 `Display`，属 T5 面）⇒ 只要求其余三类齐备。
        assert_eq!(seen, vec!["Backup", "Overwrite", "Write"]);
    }

    /// en 面不得含 **CJK 或全角标点**（**半翻译**机械守卫，口径同 `pi_theme` 第四片）。
    ///
    /// ★ 含全角标点：只查汉字/假名的守卫**抓不到**「英文正文 + 中文全角冒号」这类半翻译
    ///   （T3 第三片实测过的真缺陷，见台账 §24.6）。`—`/`…`/`⇒`/`→` 不在判定区间内。
    #[test]
    fn t169_init_errors_have_no_cjk_in_english() {
        let cjk_or_fullwidth = |s: &str| {
            s.chars().find(|c| {
                let u = *c as u32;
                matches!(u,
                    0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff
                        | 0x3000..=0x303f | 0xff00..=0xffef)
            })
        };
        for e in init_error_samples() {
            let en = e.message(Lang::En);
            assert!(
                cjk_or_fullwidth(&en).is_none(),
                "InitError::{e:?} 的 en 面残留 CJK/全角「{:?}」：{en}",
                cjk_or_fullwidth(&en)
            );
        }
    }

    /// 三语**互不相同**（防「复制中文当译文」）+ 三面均非空。
    #[test]
    fn t169_init_errors_differ_across_languages() {
        for e in init_error_samples() {
            let (zh, en, ja) = (
                e.message(Lang::Zh),
                e.message(Lang::En),
                e.message(Lang::Ja),
            );
            assert_ne!(zh, en, "InitError::{e:?} 的 zh 与 en 相同（疑似漏译）");
            assert_ne!(zh, ja, "InitError::{e:?} 的 zh 与 ja 相同（疑似漏译）");
            assert_ne!(en, ja, "InitError::{e:?} 的 en 与 ja 相同（疑似漏译）");
            for (lang, v) in [(Lang::Zh, &zh), (Lang::En, &en), (Lang::Ja, &ja)] {
                assert!(!v.trim().is_empty(), "InitError::{e:?} 的 {lang} 面为空");
            }
        }
    }

    /// **载荷三语不丢**（路径与底层 reason 原样出现在每一面里）。
    ///
    /// ★ 这与 `render` 的 arity 断言**互补而非重复**：arity 只保证「占位符个数对」，
    ///   抓不到「模板写对但把 `{}` 换成固定字面量」之外的丢载荷形态；
    ///   本守卫直接检查载荷**内容**在三个语言面里都在。
    #[test]
    fn t169_init_error_payload_survives_all_languages() {
        for e in init_error_samples() {
            let (path, why) = match &e {
                InitError::Backup(p, w) | InitError::Overwrite(p, w) | InitError::Write(p, w) => {
                    (p.display().to_string(), w.clone())
                }
                InitError::Runtime(_) => continue,
            };
            for lang in Lang::ALL {
                let s = e.message(lang);
                assert!(
                    s.contains(&path),
                    "InitError::{e:?} 的 {lang} 面丢了路径：{s}"
                );
                assert!(
                    s.contains(&why),
                    "InitError::{e:?} 的 {lang} 面丢了 reason：{s}"
                );
            }
        }
    }

    /// **AC-10 冻结**：zh 面与迁移前的 `format!` 原文逐字相同。
    ///
    /// ★ 只钉「不得变」的三句，不用整段快照 —— 快照会把**有意的修复**也判为漂移。
    #[test]
    fn t169_init_error_zh_wording_is_frozen() {
        let p = PathBuf::from("/h/x.json");
        let cases = [
            (
                InitError::Backup(p.clone(), "denied".to_string()),
                "备份 /h/x.json 失败：denied",
            ),
            (
                InitError::Overwrite(p.clone(), "denied".to_string()),
                "覆写 /h/x.json 失败：denied",
            ),
            (
                InitError::Write(p, "denied".to_string()),
                "写入 /h/x.json 失败：denied",
            ),
        ];
        for (e, want) in cases {
            assert_eq!(e.message(Lang::Zh), want, "zh 面措辞漂移：{e:?}");
        }
    }

    /// `Display` == zh 面（服务不支持语言的场合；同 `ThemeError` 判例）。
    ///
    /// 变异：另写一条字面量而非委托 `message(Lang::Zh)` ⇒ 本测试红。
    #[test]
    fn t169_init_error_display_equals_zh_face() {
        for e in init_error_samples() {
            assert_eq!(e.to_string(), e.message(Lang::Zh), "Display 与 zh 面不一致");
        }
    }

    /// **本片核心（真缺陷回归守卫）**：`Runtime` 类错误**不得**再被套同义前缀。
    ///
    /// 迁移前实测复现的畸形报文（真机，`SOXBOT_HOME=/dev/null/x`）：
    ///
    /// ```text
    /// soxbot init: 创建运行时目录失败：创建运行时目录 失败（/dev/null/x）：Not a directory
    ///                        ^^^^^^^^^^^^^^^^ 与载荷重复
    /// ```
    ///
    /// 判据：`RuntimeError::Display` 会自带「`{op} 失败`」句式，故渲染结果里
    /// **`创建运行时目录` 只应出现一次**（前缀式会变成两次）。
    #[test]
    fn t169_runtime_init_error_is_not_double_prefixed() {
        use soxbot_runtime::error::IoOp;
        let e = InitError::Runtime(RuntimeError::io(
            IoOp::CreateRuntimeDir,
            PathBuf::from("/dev/null/x"),
            std::io::Error::new(std::io::ErrorKind::NotADirectory, "Not a directory"),
        ));
        for lang in Lang::ALL {
            let s = e.message(lang);
            assert_eq!(
                s.matches("创建运行时目录").count(),
                1,
                "{lang} 面出现重复前缀（本片修掉的真缺陷）：{s}"
            );
        }
    }
}
