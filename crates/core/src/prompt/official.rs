//! 官方技能层（`~/.soxbot/skills/official/`）的**纯逻辑**：URL 构造、sha 解析、
//! `.official.json` 元数据读写、条目计数。
//!
//! # 分层口径（为什么这里没有网络、没有子进程）
//!
//! 本模块只做**可离线测的判定**：给定输入 ⇒ 确定的字符串/文件。真实的 HTTPS 请求
//! 归 [`crate::provider::sync::http_get_bytes`]（core 唯一传输点），tarball 解包归
//! `soxbot-runtime::installer`（那里已有 `tar` 子进程口径）。
//!
//! 这样「URL 对不对、sha 认不认、元数据长什么样」全部由单元测试钉死，而网络与
//! 子进程只承担「把它们接起来」，失败面各自诚实回显。
//!
//! # 更新判据（D7）
//!
//! `.official.json` 记**拉取时解析出的 commit sha**。启动检查只需 `GET` 一个 40 字节
//! 的 sha（`Accept: application/vnd.github.sha`）与本地记录比对 ⇒ 不下载 tarball
//! 就能判定有无更新；匿名 GitHub API 限额 60 次/小时，单次 40 字节请求远在其内。
//!
//! # 为什么不调 GitHub Releases / API 列目录
//!
//! 只依赖两个稳定面：`api.github.com/repos/<repo>/commits/<ref>`（取 sha，40 字节）
//! 与 `codeload.github.com/<repo>/tar.gz/<sha>`（取归档，实测顶层目录为
//! `<repo 名>-<sha>/`）。两者都不需要 token，也不需要列出目录。

use std::path::{Path, PathBuf};

/// 官方技能仓库（`owner/name` 形态；`update skills` 拉这里，D2=2A）。
pub const OFFICIAL_REPO: &str = "soxbot/skills";

/// 官方层跟的分支（缺省 `main`；可用 `SOXBOT_SKILLS_REF` 覆盖成 tag 或 sha，便于回滚）。
pub const OFFICIAL_DEFAULT_REF: &str = "main";

/// 覆盖官方仓库 ref 的环境变量（缺省 [`OFFICIAL_DEFAULT_REF`]）。
pub const OFFICIAL_REF_ENV: &str = "SOXBOT_SKILLS_REF";

/// 覆盖官方仓库 `owner/name` 的环境变量（缺省 [`OFFICIAL_REPO`]；便于自建镜像）。
pub const OFFICIAL_REPO_ENV: &str = "SOXBOT_SKILLS_REPO";

/// 官方层元数据文件名（点前缀 ⇒ 不被技能发现扫描计入条目）。
pub const OFFICIAL_META_FILE: &str = ".official.json";

/// 归档内期望的子目录名（仓库布局 `skills/<id>/SKILL.md`）。
pub const OFFICIAL_ARCHIVE_SUBDIR: &str = "skills";

/// 归档体上限（官方技能仓库现在 < 100 KB；16 MiB 足够宽松又能拦住误配 URL）。
pub const OFFICIAL_MAX_BYTES: u64 = 16 * 1024 * 1024;

/// 可信纪元秒下限（2020-01-01T00:00:00Z）。
///
/// 用于识别**时钟不可信**：`SystemTime` 早于 UNIX_EPOCH（或系统时间被设回出厂值）时，
/// `duration_since` 会失败或给出荒谬小的值。把这种值写进 `.official.json` 的
/// `updated_at` 会让"最旧"与"从未记录"混在一起，故低于此下限一律视为"不可信"⇒
/// 不落该字段（见 [`OfficialMeta::updated_at`]）。
pub const MIN_PLAUSIBLE_EPOCH_SECS: u64 = 1_577_836_800;

/// sha 请求的超时（秒）——启动后台检查用它，**不得拖住启动**（D3）。
pub const OFFICIAL_SHA_TIMEOUT_SECS: u64 = 6;

/// tarball 请求的超时（秒）——显式 `update skills` 用的耐心值。
pub const OFFICIAL_TARBALL_TIMEOUT_SECS: u64 = 120;

/// 解析实际使用的仓库坐标（`SOXBOT_SKILLS_REPO` 优先，缺省官方仓库）。
///
/// **形状校验**（评审卫生项 ①）：值必须经 [`is_repo_coord`]——不合形状 ⇒ 回落
/// [`OFFICIAL_REPO`]（不猜、不把畸形值拼进 URL）。与 `runtime::version_check::release_repo`
/// 共用同一判据函数（原先是两处各写一份、口径分叉）。
#[must_use]
pub fn repo(env: impl Fn(&str) -> Option<String>) -> String {
    env(OFFICIAL_REPO_ENV)
        .map(|v| v.trim().to_string())
        .filter(|v| is_repo_coord(v))
        .unwrap_or_else(|| OFFICIAL_REPO.to_string())
}

/// `owner/name` 形状判据：恰好两段，每段非空、只含 ASCII 字母数字与 `_ . -`。
///
/// 排除 `.` / `..` 段（它们在 URL 里会被归一化 ⇒ 路径穿越的原料）。
///
/// 这是**全仓唯一**的仓库坐标判据：`prompt::official::repo`（`SOXBOT_SKILLS_REPO`）与
/// `runtime::version_check::release_repo`（`SOXBOT_RELEASE_REPO`）都走它。两者读的
/// 环境变量不同（是两件事），但「什么算合法的 `owner/name`」是同一件事 ⇒ 只留一个算点。
#[must_use]
pub fn is_repo_coord(v: &str) -> bool {
    let mut it = v.split('/');
    let (Some(owner), Some(name), None) = (it.next(), it.next(), it.next()) else {
        return false;
    };
    let ok = |s: &str| {
        !s.is_empty()
            && s != "."
            && s != ".."
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-')
    };
    ok(owner) && ok(name)
}

/// 解析实际使用的 ref（`SOXBOT_SKILLS_REF` 优先，缺省 `main`）。
///
/// **形状校验**：值必须经 [`is_git_ref`]——不合形状 ⇒ 回落 [`OFFICIAL_DEFAULT_REF`]
/// （不猜、不把畸形值拼进 `https://api.github.com/repos/{repo}/commits/{ref}`）。
/// 此前这里只做 `trim()` 与非空，`?`/`#`/`%`/跨段 `..` 这类值会被原样拼进 URL。
#[must_use]
pub fn git_ref(env: impl Fn(&str) -> Option<String>) -> String {
    env(OFFICIAL_REF_ENV)
        .map(|v| v.trim().to_string())
        .filter(|v| is_git_ref(v))
        .unwrap_or_else(|| OFFICIAL_DEFAULT_REF.to_string())
}

/// ref 形状判据（分支名 / tag / 短或全 sha 都合法）。
///
/// 规则：`/` 分隔的每一段都非空、不是 `.` 或 `..`、只含 ASCII 字母数字与 `_ . -`；
/// 整串长度 1..=255。据此排除：
///
/// * 跨段 `..`（路径穿越原料）与首尾 `/`（空段）；
/// * URL 控制字符 `?` `#` `%` `@` `:` 空白等（会把 commit sha 请求改写或截断）；
/// * 非 ASCII（GitHub ref 规范本身也不允许）。
///
/// **与 [`is_repo_coord`] 不是同一判据**：`owner/name` 恰两段，ref 可以多段
/// （`release/0.12`、`refs/tags/v1`）。两者共用的只是「每段字符集 + 排除 `.`/`..`」这条子规则。
#[must_use]
pub fn is_git_ref(v: &str) -> bool {
    if v.is_empty() || v.len() > 255 {
        return false;
    }
    v.split('/').all(|seg| {
        !seg.is_empty()
            && seg != "."
            && seg != ".."
            && seg
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-')
    })
}

/// 取 commit sha 的 URL（`Accept: application/vnd.github.sha` ⇒ 纯 40 字节响应）。
///
/// 实测：`GET https://api.github.com/repos/soxbot/skills/commits/main` +
/// `Accept: application/vnd.github.sha` ⇒ `200`，体长 40 字节，无 JSON 包装。
#[must_use]
pub fn sha_url(repo: &str, git_ref: &str) -> String {
    format!("https://api.github.com/repos/{repo}/commits/{git_ref}")
}

/// 取归档的 URL（按 sha 固定内容；按 ref 会随上游漂移，故拉取一律用 sha）。
///
/// 实测顶层目录命名：`<repo 名>-<sha>/`（如 `skills-dc1bb2d/`）。
#[must_use]
pub fn tarball_url(repo: &str, sha: &str) -> String {
    format!("https://codeload.github.com/{repo}/tar.gz/{sha}")
}

/// 校验并规范化 sha 文本（去空白、小写、必须 7–40 位十六进制）。
///
/// GitHub 的 `Accept: sha` 面返回**完整 40 位**；短 sha 也接受（便于测试与手工指定）。
///
/// # Errors
/// 空、含非十六进制字符、长度不在 7..=40 ⇒ `Err(原因)`。
pub fn parse_sha(body: &str) -> Result<String, String> {
    let s = body.trim().to_ascii_lowercase();
    if s.is_empty() {
        return Err("empty sha response".to_string());
    }
    if !(7..=40).contains(&s.len()) {
        return Err(format!("sha length {} outside 7..=40", s.len()));
    }
    if !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("sha contains non-hex characters".to_string());
    }
    Ok(s)
}

/// 官方层元数据（`.official.json` 的内容）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfficialMeta {
    /// 拉取时解析出的 commit sha。
    pub sha: String,
    /// 拉取时使用的仓库坐标（镜像/自建时与 [`OFFICIAL_REPO`] 不同）。
    pub repo: String,
    /// 拉取时刻（纪元秒；仅 trace 用途，不参与判据）。
    ///
    /// `None` = 时钟不可信（系统时间早于 2020-01-01，见 [`crate::prompt::MIN_PLAUSIBLE_EPOCH_SECS`]）。
    /// 此时 `to_json` **省略**该键，而不是写 `0`：盘上的"0"会被将来任何按时间排序的
    /// 消费者读成"最旧"，而"字段缺失"至少能如实表达"这件事还没被可靠记录过"。
    pub updated_at: Option<u64>,
    /// 落位后的技能条目数（目录数）。
    pub skills: u64,
}

impl OfficialMeta {
    /// 序列化为 JSON 文本（键序固定 ⇒ 同内容同字节，便于比对与快照）。
    ///
    /// `updated_at` 为 `None` 时整行省略（不留 `null`）——见字段注释的理由。
    #[must_use]
    pub fn to_json(&self) -> String {
        let updated_line = match self.updated_at {
            Some(t) => format!(",\n  \"updated_at\": {t}"),
            None => String::new(),
        };
        format!(
            "{{\n  \"sha\": {},\n  \"repo\": {}{},\n  \"skills\": {}\n}}\n",
            json_str(&self.sha),
            json_str(&self.repo),
            updated_line,
            self.skills
        )
    }

    /// 从 JSON 文本解析（缺字段 ⇒ `None`，**不 panic**：元数据坏等同"无记录"）。
    #[must_use]
    pub fn from_json(raw: &str) -> Option<Self> {
        let v: serde_json::Value = serde_json::from_str(raw).ok()?;
        let sha = v.get("sha")?.as_str()?.to_string();
        // sha 必须仍是合法十六进制（防手工改坏后误判"已是最新"）。
        let sha = parse_sha(&sha).ok()?;
        Some(Self {
            sha,
            repo: v
                .get("repo")
                .and_then(|x| x.as_str())
                .unwrap_or(OFFICIAL_REPO)
                .to_string(),
            updated_at: v
                .get("updated_at")
                .and_then(|x| x.as_u64())
                .filter(|&t| t >= MIN_PLAUSIBLE_EPOCH_SECS),
            skills: v.get("skills").and_then(|x| x.as_u64()).unwrap_or(0),
        })
    }
}

/// 最小 JSON 字符串转义（只处理 `"` `\` 与控制字符——仓库坐标/sha 用不到更多）。
fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// 官方层根（`<skills 根>/official`）。
#[must_use]
pub fn official_dir(skills_root: &Path) -> PathBuf {
    skills_root.join(super::skills::LAYER_DIR_OFFICIAL)
}

/// 元数据文件路径（`<skills 根>/official/.official.json`）。
#[must_use]
pub fn meta_path(skills_root: &Path) -> PathBuf {
    official_dir(skills_root).join(OFFICIAL_META_FILE)
}

/// 读元数据（缺失/坏 JSON/坏 sha ⇒ `None`——"无记录"与"无更新"必须可区分）。
#[must_use]
pub fn read_meta(skills_root: &Path) -> Option<OfficialMeta> {
    let raw = std::fs::read_to_string(meta_path(skills_root)).ok()?;
    OfficialMeta::from_json(&raw)
}

/// 写元数据（先建目录；原子性由内容小 + 单次 write 保证，失败如实返回）。
///
/// # Errors
/// 建目录/写文件失败 ⇒ `Err(原样 reason)`。
pub fn write_meta(skills_root: &Path, meta: &OfficialMeta) -> Result<(), String> {
    let dir = official_dir(skills_root);
    std::fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let path = meta_path(skills_root);
    std::fs::write(&path, meta.to_json()).map_err(|e| format!("write {}: {e}", path.display()))
}

/// 数官方层里含 `SKILL.md` 的条目数（与技能发现同口径：`<id>/SKILL.md` 才算一条）。
#[must_use]
pub fn count_entries(skills_root: &Path) -> u64 {
    let dir = official_dir(skills_root);
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return 0;
    };
    let mut n = 0u64;
    for e in rd.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        let p = e.path();
        if p.is_dir() && p.join(super::skills::SKILL_FILE).is_file() {
            n += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    /// S5：URL 形态钉死（取 sha / 取归档两条通道）。
    #[test]
    fn s5_urls_are_pinned() {
        assert_eq!(
            sha_url("soxbot/skills", "main"),
            "https://api.github.com/repos/soxbot/skills/commits/main"
        );
        assert_eq!(
            tarball_url("soxbot/skills", "dc1bb2d87dc965763a735e94436aaf5efa2fdb20"),
            "https://codeload.github.com/soxbot/skills/tar.gz/dc1bb2d87dc965763a735e94436aaf5efa2fdb20"
        );
    }

    /// S5：sha 解析——带空白/大写接受；非法形态拒。
    #[test]
    fn s5_parse_sha_accepts_and_rejects() {
        let full = "dc1bb2d87dc965763a735e94436aaf5efa2fdb20";
        assert_eq!(parse_sha(&format!("  {full}\n")).expect("接受"), full);
        assert_eq!(parse_sha("DC1BB2D").expect("大写转小写"), "dc1bb2d");
        assert!(parse_sha("").is_err(), "空必拒");
        assert!(parse_sha("   ").is_err(), "全空白必拒");
        assert!(parse_sha("abc").is_err(), "过短必拒");
        assert!(parse_sha(&"g".repeat(40)).is_err(), "非十六进制必拒");
        assert!(parse_sha(&"a".repeat(41)).is_err(), "过长必拒");
    }

    /// S5：元数据往返——同内容同字节（键序固定）。
    #[test]
    fn s5_meta_roundtrip_is_byte_stable() {
        let m = OfficialMeta {
            sha: "dc1bb2d87dc965763a735e94436aaf5efa2fdb20".into(),
            repo: "soxbot/skills".into(),
            updated_at: Some(1_700_000_000),
            skills: 7,
        };
        let a = m.to_json();
        let b = m.to_json();
        assert_eq!(a, b, "同内容必须同字节");
        assert_eq!(OfficialMeta::from_json(&a).expect("可解析"), m);
    }

    /// **n3**：时钟不可信 ⇒ `updated_at` 为 `None`，序列化时**整行省略**（不写 0、不写 null）。
    ///
    /// 为什么落 0 是错的：盘上的 `0` 会被任何按时间排序的消费者读成"最旧"，
    /// 与"从未可靠记录"混为一谈；省略则让"这段历史缺失"成为可区分的事实。
    #[test]
    fn n3_absent_updated_at_omits_the_key_entirely() {
        let m = OfficialMeta {
            sha: "dc1bb2d87dc965763a735e94436aaf5efa2fdb20".into(),
            repo: "soxbot/skills".into(),
            updated_at: None,
            skills: 3,
        };
        let json = m.to_json();
        assert!(
            !json.contains("updated_at"),
            "不可信时钟不得落该键（也不得落 null）：{json}"
        );
        assert!(json.contains("\"skills\": 3"), "其它键不受影响：{json}");
        assert!(!json.contains("null"), "不写 null，直接省略：{json}");
        // 往返：省略后的 JSON 仍可解析，且读回仍是 None。
        assert_eq!(OfficialMeta::from_json(&json).expect("可解析"), m);

        // 旧文件里写死的 `0`（本字段曾是 u64）同样视为"未记录"——不冒充 1970 年。
        let legacy = OfficialMeta::from_json(
            r#"{"sha":"dc1bb2d","repo":"soxbot/skills","updated_at":0,"skills":1}"#,
        )
        .expect("可解析");
        assert_eq!(legacy.updated_at, None, "盘上的 0 不得冒充可信时间");
    }

    /// S5：坏元数据等同"无记录"（不得 panic，也不得冒充"已是最新"）。
    #[test]
    fn s5_bad_meta_is_none_not_panic() {
        assert!(OfficialMeta::from_json("").is_none());
        assert!(OfficialMeta::from_json("{").is_none());
        assert!(OfficialMeta::from_json("{}").is_none(), "缺 sha");
        assert!(
            OfficialMeta::from_json(r#"{"sha":"zzz","repo":"a/b"}"#).is_none(),
            "坏 sha 不得通过（否则永远判为已最新）"
        );
    }

    /// S5：条目计数与技能发现同口径（`<id>/SKILL.md` 才算；点文件不计）。
    #[test]
    fn s5_count_entries_matches_discovery_rule() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let root = dir.path();
        // 空 ⇒ 0（未安装是合法状态）。
        assert_eq!(count_entries(root), 0);
        write_meta(
            root,
            &OfficialMeta {
                sha: "dc1bb2d".into(),
                repo: OFFICIAL_REPO.into(),
                updated_at: None,
                skills: 0,
            },
        )
        .expect("写元数据");
        let off = official_dir(root);
        // 有 SKILL.md ⇒ 计一条。
        std::fs::create_dir_all(off.join("alpha")).expect("建 alpha");
        std::fs::write(
            off.join("alpha").join("SKILL.md"),
            "---\nname: alpha\n---\n",
        )
        .expect("写");
        assert_eq!(count_entries(root), 1);
        // 无 SKILL.md 的目录不计（与 discover 同口径）。
        std::fs::create_dir_all(off.join("beta")).expect("建 beta");
        assert_eq!(count_entries(root), 1);
        // 点前缀（元数据文件）不计。
        assert!(
            off.join(OFFICIAL_META_FILE).is_file(),
            "元数据应已落盘（且不被计入）"
        );
        assert_eq!(count_entries(root), 1);
    }

    /// S5：env 覆盖——镜像仓库与固定 ref 可配；空值回落缺省。
    #[test]
    fn s5_env_overrides_fall_back_to_defaults() {
        let none = |_: &str| None::<String>;
        assert_eq!(repo(none), OFFICIAL_REPO);
        assert_eq!(git_ref(none), OFFICIAL_DEFAULT_REF);
        let empty = |_: &str| Some("  ".to_string());
        assert_eq!(repo(empty), OFFICIAL_REPO, "空白回落缺省");
        assert_eq!(git_ref(empty), OFFICIAL_DEFAULT_REF);
        let custom = |k: &str| match k {
            OFFICIAL_REPO_ENV => Some("me/mirror".to_string()),
            OFFICIAL_REF_ENV => Some("v1.2.3".to_string()),
            _ => None,
        };
        assert_eq!(repo(custom), "me/mirror");
        assert_eq!(git_ref(custom), "v1.2.3");
    }

    /// 卫生项 ①（评审 round-2 备注）：`SOXBOT_SKILLS_REPO` 也走 `owner/name` 形状校验 ——
    /// 与 `runtime::version_check::release_repo` 共用同一判据（原先这里只 `trim()`）。
    #[test]
    fn s5_repo_env_shape_validation() {
        let with = |v: &str| {
            let s = v.to_string();
            repo(move |k| (k == OFFICIAL_REPO_ENV).then(|| s.clone()))
        };
        // 合法 ⇒ 采用。
        assert_eq!(with("me/mirror"), "me/mirror");
        assert_eq!(with("  a.b-c_d/e.f-g_h  "), "a.b-c_d/e.f-g_h");
        // 畸形 ⇒ 回落缺省（不把畸形值拼进 URL）。
        for bad in [
            "noslash",
            "a/b/c",
            "/name",
            "owner/",
            "owner/na me",
            "owner/na@me",
            "owner/na?me",
            "../etc",
            "owner/..",
            "./x",
            "owner/na#me",
        ] {
            assert_eq!(with(bad), OFFICIAL_REPO, "畸形坐标 {bad:?} 必须回落缺省");
        }
        // 与运行时的判据是同一函数（相等断言，防两处各写一份漂移）。
        for probe in ["me/mirror", "a/b/c", "../etc", "owner/..", "  "] {
            assert_eq!(
                is_repo_coord(probe),
                crate::prompt::official_is_repo_coord(probe)
            );
        }
    }

    /// 卫生项 ③（0.12.2 后处置）：`SOXBOT_SKILLS_REF` 走 ref 形状校验 ——
    /// 此前只 `trim()` + 非空，`?`/`#`/跨段 `..` 会被原样拼进
    /// `https://api.github.com/repos/{repo}/commits/{ref}`。
    #[test]
    fn s5_ref_env_shape_validation() {
        let with = |v: &str| {
            let s = v.to_string();
            git_ref(move |k| (k == OFFICIAL_REF_ENV).then(|| s.clone()))
        };
        // 合法 ref 形态：分支名、多段、tag、短/全 sha 都必须仍被采用。
        for good in [
            "main",
            "release/0.12",
            "refs/tags/v1",
            "v0.12.2",
            "dc1bb2d",
            "0123456789abcdef0123456789abcdef01234567",
            "feat/tool-surface_defaults",
            "  main  ",
        ] {
            assert_eq!(with(good), good.trim(), "合法 ref 必须被采用（{good:?}）");
        }
        // 畸形 ⇒ 回落缺省（不把畸形值拼进 URL）。
        for bad in [
            "",
            "   ",
            "a?b",
            "a#b",
            "a%2Fb",
            "owner@evil.com:443/x",
            "a b",
            ".",
            "..",
            "../main",
            "main/..",
            "a//b",
            "/main",
            "main/",
            "feat\\x",
            "分支名",
            "a\u{0000}b",
        ] {
            assert_eq!(
                with(bad),
                OFFICIAL_DEFAULT_REF,
                "畸形 ref {bad:?} 必须回落缺省"
            );
        }
        // 长度边界：255 合法、256 不合法（GitHub ref 上限 255）。
        assert_eq!(with(&"a".repeat(255)), "a".repeat(255));
        assert_eq!(
            with(&"a".repeat(256)),
            OFFICIAL_DEFAULT_REF,
            "超长 ref 必须回落"
        );
        // 与公开重导出的判据是同一函数（相等断言，防两处漂移）。
        for probe in ["main", "release/0.12", "a?b", "../main", "   "] {
            assert_eq!(is_git_ref(probe), crate::prompt::official_is_git_ref(probe));
        }
    }

    /// S5：JSON 转义——引号/反斜杠/控制字符必须转义（否则元数据写坏后静默失效）。
    #[test]
    fn s5_json_escape_covers_specials() {
        assert_eq!(json_str("plain"), "\"plain\"");
        assert_eq!(json_str("a\"b"), "\"a\\\"b\"");
        assert_eq!(json_str("a\\b"), "\"a\\\\b\"");
        assert_eq!(json_str("a\nb"), "\"a\\nb\"");
        assert_eq!(json_str("a\rb"), "\"a\\rb\"");
        assert_eq!(json_str("a\tb"), "\"a\\tb\"");
        assert_eq!(json_str("\u{1}"), "\"\\u0001\"");
        // 转义后的串必须是合法 JSON 值（可被 serde 解析回原串）。
        let raw = format!("{{\"x\": {}}}", json_str("tricky \" \\ \n"));
        let v: serde_json::Value = serde_json::from_str(&raw).expect("合法 JSON");
        assert_eq!(v["x"].as_str().expect("串"), "tricky \" \\ \n");
    }

    /// S5：元数据坏形态必须**回落为"无记录"**（`None`），不得 panic、不得误判"已是最新"。
    ///
    /// 覆盖 `from_json` 的缺字段臂（尤其缺 `sha`）——元数据被手工改坏后，
    /// 最坏结果是重下一次归档，绝不是"以为已最新而永不更新"。
    #[test]
    fn s5_meta_from_json_bad_shapes_are_none() {
        // 缺 sha 键（其余字段齐全）⇒ None。
        assert!(OfficialMeta::from_json("{\"repo\":\"a/b\",\"skills\":7}").is_none());
        // sha 不是字符串 ⇒ None（类型不符不得被容忍）。
        assert!(OfficialMeta::from_json("{\"sha\":123}").is_none());
        // sha 不是合法十六进制 ⇒ None（防手工改坏后误判已是最新）。
        assert!(OfficialMeta::from_json("{\"sha\":\"zzzz\"}").is_none());
        // 非 JSON ⇒ None。
        assert!(OfficialMeta::from_json("not json").is_none());
        // 合法最小体 ⇒ Some（反向对照：证明上面不是恒 None）。
        let good = "{\"sha\":\"dc1bb2d87d8f3a52a1b0c9e4d5f60718293a4b5c\"}";
        assert!(OfficialMeta::from_json(good).is_some(), "合法元数据须可解析");
    }

    /// S5：`write_meta` 写失败必须**如实返回 Err 并点名路径**（不静默成功）。
    ///
    /// 触发方式：把元数据文件位置预先占成**目录** ⇒ `fs::write` 必失败。
    #[test]
    fn s5_write_meta_failure_is_reported() {
        let d = tempfile::tempdir().expect("tmp");
        let root = d.path();
        // 先建出 official/ 目录，再把 meta 路径占成同名目录。
        std::fs::create_dir_all(official_dir(root)).expect("official dir");
        std::fs::create_dir_all(meta_path(root)).expect("占位目录");
        let meta = OfficialMeta {
            sha: "dc1bb2d87d8f3a52a1b0c9e4d5f60718293a4b5c".to_string(),
            repo: OFFICIAL_REPO.to_string(),
            updated_at: None,
            skills: 0,
        };
        let err = write_meta(root, &meta).expect_err("写目录必失败");
        assert!(
            err.contains("write") && err.contains(".official.json"),
            "错误须点名失败路径：{err}"
        );
    }
}
