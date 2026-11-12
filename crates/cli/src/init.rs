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
/// 2. **`Runtime` 类**（`ensure_root` / 模板自校验 / `plan_from_pi`）：载荷是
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
    pub outcomes: Vec<InitFileOutcome>,
}

impl InitReport {
    /// 全 skipped？（幂等二次运行）
    pub fn all_skipped(&self) -> bool {
        self.outcomes
            .iter()
            .all(|o| matches!(o, InitFileOutcome::Skipped(_)))
    }
}

/// 生成 config.json 内容（键名以 runtime::Config 的 serde 形状逐字为准：
/// `schema_version` snake_case + 其余 camelCase）。
fn config_json(paths: &RuntimePaths) -> String {
    let session_dir = paths.root().join("sessions").display().to_string();
    let log_dir = paths.root().join("logs").display().to_string();
    format!(
        r#"{{
  "schema_version": 1,
  "defaultProvider": "jingyuan",
  "defaultModel": "glm-5.3",
  "defaultThinkingLevel": "off",
  "sessionDir": "{session_dir}",
  "approval": {{ "mode": "ask" }},
  "concurrency": {{ "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" }},
  "logging": {{ "level": "info", "dir": "{log_dir}" }}
}}
"#
    )
}

/// 生成 models.json 内容（T5 schema；R13：`apiKey` 必须是 `$ENV_VAR` 引用；
/// 默认 provider=jingyuan / model=glm-5.3，端点为 jingyuan 网关（OpenAI completions 兼容；
/// 容量与 pi 实用配置对齐，#91 业主裁定「不用 bigmodel.cn，直接用 jingyuan 的」）。
fn models_json() -> String {
    r#"{
  "providers": {
    "jingyuan": {
      "api": "openai-completions",
      "baseUrl": "https://gateway.jingyuan.ai",
      "apiKey": "$SOXBOT_API_KEY",
      "models": {
        "glm-5.3": {
          "name": "GLM-5.3",
          "reasoning": true,
          "contextWindow": 1000000,
          "maxTokens": 38400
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
    // 只建目录、**不写模板**：模板会改 TC-AC7-1 冻结的「两文件」契约（见 §4 与
    // `cli_entry::tc_ac7_1_binary_init_creates_then_idempotent`），属扩张契约，不在此顺手做。
    std::fs::create_dir_all(soxbot_core::prompt::roles_dir(paths.root()))
        .map_err(|e| InitError::Write(soxbot_core::prompt::roles_dir(paths.root()), e.to_string()))?;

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
    Ok(InitReport { outcomes })
}

/// `--init --from-pi`：规划层居 `runtime::pi_migrate`（serde_json 只在 runtime——
/// cli 零新依赖纪律）；本函数持写盘语义（skip/force/`.bak`，与 init 同）。
/// sessionDir/logDir 由本侧按 paths 注入规划占位。
///
/// # Errors
/// pi 规划失败（缺失/解析/自校验）；写盘失败。
pub fn migrate_from_pi(
    paths: &RuntimePaths,
    pi_home: &Path,
    force: bool,
) -> Result<(InitReport, Vec<soxbot_runtime::error::RuntimeWarning>), InitError> {
    let plan = soxbot_runtime::pi_migrate::plan_from_pi(pi_home).map_err(InitError::Runtime)?;
    let session_dir = paths.root().join("sessions").display().to_string();
    let log_dir = paths.root().join("logs").display().to_string();
    paths.ensure_root().map_err(InitError::Runtime)?;
    let mut outcomes = Vec::new();
    for (name, content) in plan.files {
        let content = content
            .replace("__SESSION_DIR__", &session_dir)
            .replace("__LOG_DIR__", &log_dir);
        if name == "config.json" {
            Config::from_json_validated(&content).map_err(InitError::Runtime)?;
        }
        let path = paths.root().join(&name);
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
    Ok((InitReport { outcomes }, plan.warnings))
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
        let provider = &v["providers"]["jingyuan"];
        assert_eq!(provider["api"], "openai-completions");
        assert_eq!(provider["baseUrl"], "https://gateway.jingyuan.ai");
        let key = provider["apiKey"].as_str().expect("apiKey");
        assert!(key.starts_with('$'), "R13：必须是 $ENV_VAR 引用：{key}");
        let model = &provider["models"]["glm-5.3"];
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
        // 只建目录：不得凭空生成角色（空态 = 可用清单为空，--role 仍 fail-closed）。
        assert!(
            soxbot_core::prompt::list_roles(paths.root()).is_empty(),
            "不得自动生成角色文件"
        );
        // 幂等：二次 init 不报错。
        run_init(&paths).expect("二次 init");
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

    /// TC-D2-6：--from-pi——pi 形（数组 models/compat/input/\v1 尾）映射 + 不搬密钥 + 警告。
    #[test]
    fn t4_migrate_from_pi_fixture() {
        let (dir, paths) = tmp_paths();
        let pi = dir.path().join("pi-home");
        std::fs::create_dir_all(&pi).expect("建 pi home");
        std::fs::write(
            pi.join("settings.json"),
            r#"{"defaultProvider":"pi-p","defaultModel":"m1","defaultThinkingLevel":"low"}"#,
        )
        .expect("写 settings");
        std::fs::write(
            pi.join("models.json"),
            r#"{"providers":{"pi-p":{"baseUrl":"https://gw.example/v1","api":"openai-completions","compat":{"x":true},"apiKey":"$PI_VAR","models":[{"id":"m1","name":"M One","contextWindow":10,"maxTokens":2,"reasoning":true,"input":["text"]}]}}}"#,
        )
        .expect("写 pi models");
        let (report, warnings) = migrate_from_pi(&paths, &pi, false).expect("migrate");
        assert_eq!(report.outcomes.len(), 2);
        let cfg_s = std::fs::read_to_string(paths.root().join("config.json")).expect("读");
        assert!(
            cfg_s.contains("\"pi-p\"") && cfg_s.contains("\"m1\"") && cfg_s.contains("\"low\"")
        );
        let models_s = std::fs::read_to_string(paths.root().join("models.json")).expect("读");
        assert!(models_s.contains("\"https://gw.example\""), "剥 /v1 尾");
        assert!(!models_s.contains("/v1"));
        assert!(models_s.contains("\"$PI_VAR\""), "密钥引用透传");
        assert!(models_s.contains("\"M One\""), "数组→对象按 id");
        use soxbot_runtime::error::RuntimeWarning;
        assert!(warnings
            .iter()
            .any(|w| matches!(w, RuntimeWarning::PiBaseUrlStripped { .. })));
        assert!(warnings
            .iter()
            .any(|w| matches!(w, RuntimeWarning::PiCompatDropped { .. })));
        drop(dir);
    }

    /// TC-D2-6：明文 apiKey 跳过（不搬密钥）+ pi 缺失诚实拒。
    #[test]
    fn t4_migrate_rejects() {
        let (dir, paths) = tmp_paths();
        let pi = dir.path().join("pi-home");
        std::fs::create_dir_all(&pi).expect("建");
        std::fs::write(pi.join("settings.json"), "{}").expect("写 settings");
        std::fs::write(
            pi.join("models.json"),
            r#"{"providers":{"bad":{"baseUrl":"https://x","api":"a","apiKey":"sk-literal","models":[]}}}"#,
        )
        .expect("写 models");
        let (_report, warnings) = migrate_from_pi(&paths, &pi, false).expect("migrate 走通");
        use soxbot_runtime::error::RuntimeWarning;
        assert!(warnings
            .iter()
            .any(|w| matches!(w, RuntimeWarning::PiApiKeySkipped { .. })));
        let models_s = std::fs::read_to_string(paths.root().join("models.json")).expect("读");
        assert!(!models_s.contains("sk-literal"));
        // pi 缺失。
        assert!(migrate_from_pi(&paths, &dir.path().join("nope"), false).is_err());
        drop(dir);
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
