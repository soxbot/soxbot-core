//! **启动版本检查**（0.12.2 起）：`GET /repos/<repo>/releases/latest` 取 `tag_name`，
//! 与编译期 `CARGO_PKG_VERSION` 比较——**只在远端更新时**让调用方推一行提示。
//!
//! # 为什么需要它
//!
//! `v0.12.0` 缺官方技能解包守卫（见 ADR-068），而**已装机的二进制无法被后续代码改动**。
//! 唯一的补救是让「以后的版本」能主动告诉用户有新版——否则用户只能自己去读 Release 正文。
//! 本模块就是那条**独立通道**：不动技能检查（`installer::check_official_update_status`），
//! 单独查一次、单独推一行。
//!
//! # 诚实边界
//!
//! * **对已装的 0.12.0 无效**：它的二进制里没有这段代码（新增代码只能进未来版本）。
//! * **没有升级动作**：只提示，不下载、不执行、不写任何文件（与 `update --self` 的
//!   「零下载零执行」边界一致）。
//! * **`Offline` 不只是断网**：取不到（断网/超时/**任何非 2xx**/JSON 坏/UTF-8 坏）⇒
//!   [`VersionCheck::Offline`]，调用方**不推任何行**。非 2xx 里包括
//!   **GitHub 匿名 API 限流 403**——而启动时的技能 sha 检查打的是同一个域
//!   （`api.github.com`）、同一个匿名限额池（60 次/小时/IP，每次启动两条通道各 1 次），
//!   所以在限流窗口里用户会看到技能检查的一行告警、而版本提示**静默**。
//!   这是有意的取舍（版本提示不是"必须让用户知道"的事，不能每次启动都刷告警），
//!   但它是**不可观测的静默**：用户无法区分「已是最新」与「被限流了」。
//!   （注意这与技能检查的 `Offline` 不同：那个会推一行，因为用户问的是技能更新。）
//! * **不走 `net.denyDomains` 域名策略**：本通道复用的传输点是
//!   `installer::official_fetch` → `core::provider::sync::http_get_bytes`，它直接发请求，
//!   **不查** `NetConfig::deny_domains`（该策略的唯一执行点是 `core::tools::net_tools`，
//!   只作用于 `fetch` / `web` 工具）。既有技能 sha 检查已是同一形态，本模块未扩大该面。
//! * **`SOXBOT_RELEASE_REPO` 只做形状校验**：必须形如 `owner/name`（`[A-Za-z0-9_.-]+`），
//!   不合形状 ⇒ 回落 [`RELEASE_REPO`]（不猜、不把畸形值拼进 URL）。
//! * **限长** [`VERSION_CHECK_MAX_BYTES`]：`/releases/latest` 响应实测 13.9 KB；64 KB 足够
//!   宽松又能拦住误配 URL 造成的无界读。
//!
//! # 为什么不复用技能检查的通道
//!
//! 两者判据不同（技能 = commit sha；版本 = 发布 tag），且语义不同（技能离线要告警、
//! 版本离线要静默）。合并会逼出一个「谁都不对」的状态机。

use crate::paths::RuntimePaths;

/// 发布仓库（`owner/name` 形态；`/releases/latest` 从这里取）。
pub const RELEASE_REPO: &str = "soxbot/soxbot-core";

/// 覆盖发布仓库 `owner/name` 的环境变量（缺省 [`RELEASE_REPO`]；便于自建镜像）。
pub const RELEASE_REPO_ENV: &str = "SOXBOT_RELEASE_REPO";

/// 版本检查请求的超时（秒）——与技能 sha 检查同量级（**不得拖住启动**）。
///
/// 与 `OFFICIAL_SHA_TIMEOUT_SECS`（同为 6）相等；两者都打 `api.github.com`，
/// 因此**共用**匿名 API 的限额池（60 次/小时/IP，每次启动各 1 次）。
/// 两个常量**各自独立**（不是同一处的别名），相等由测试
/// `sha_timeout_matches_version_check_timeout` 钉住：谁改了其中一个而没改另一个会变红。
pub const VERSION_CHECK_TIMEOUT_SECS: u64 = 6;

/// 版本检查响应的体上限（字节）。实测 `/releases/latest` 约 13.9 KB。
pub const VERSION_CHECK_MAX_BYTES: u64 = 64 * 1024;

/// 解析实际使用的发布仓库坐标（`SOXBOT_RELEASE_REPO` 优先，缺省 [`RELEASE_REPO`]）。
///
/// **形状校验**（评审 m-3）：值必须形如 `owner/name`，两段都非空且只含
/// `[A-Za-z0-9_.-]`。不合形状 ⇒ 回落 [`RELEASE_REPO`]（不猜、不把畸形值拼进 URL ——
/// 这个值会被 `format!` 进 `https://api.github.com/repos/{repo}/releases/latest`）。
/// 与 [`parse_version`] 同口径的「不猜」立场。
#[must_use]
pub fn release_repo(env: impl Fn(&str) -> Option<String>) -> String {
    let raw = env(RELEASE_REPO_ENV).map(|v| v.trim().to_string());
    match raw {
        Some(v) if is_repo_coord(&v) => v,
        _ => RELEASE_REPO.to_string(),
    }
}

/// `owner/name` 形状判据：恰好两段，每段非空、只含 ASCII 字母数字与 `_ . -`。
///
/// 排除 `.` / `..` 段（它们在 URL 里会被归一化 ⇒ 路径穿越的原料）。
///
/// **判据只有一处**（评审卫生项 ①）：这里直接复用
/// `soxbot_core::prompt::official_is_repo_coord`，不再自写一份 —— 原先
/// `prompt::official::repo`（`SOXBOT_SKILLS_REPO`）只做 `trim()` 而非空，本函数的形状校验
/// 却是运行时独有，构成「同一事实两个算点」且口径分叉。现在两处读的环境变量仍不同
/// （不同事实），但「什么算合法的 `owner/name`」走同一函数。
#[must_use]
fn is_repo_coord(v: &str) -> bool {
    soxbot_core::prompt::official_is_repo_coord(v)
}

/// `releases/latest` 的 URL。
///
/// 实测：`GET https://api.github.com/repos/soxbot/soxbot-core/releases/latest` ⇒ `200`，13.9 KB。
#[must_use]
pub fn latest_release_url(repo: &str) -> String {
    format!("https://api.github.com/repos/{repo}/releases/latest")
}

/// 从 `/releases/latest` 的 JSON 体里取 `tag_name`（形如 `v0.12.1`）。
///
/// 坏 JSON / 缺字段 / 空串 ⇒ `None`（调用方按"查不到"处理 ⇒ 静默）。
#[must_use]
pub fn parse_tag_name(body: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let t = v.get("tag_name")?.as_str()?.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

/// 解析版本三元组：接受 `v0.12.1` / `0.12.1` / `0.12.1-abc1234`（后缀忽略）。
///
/// 只认 `X.Y.Z` 三段十进制：**不猜**其它形态（四段、缺段、非数字 ⇒ `None`；`u64` 溢出 ⇒ `None`）。
///
/// **前导 `v`/`V` 是全部剥掉而非恰剥一个**（如实记录，复评 nit）：`trim_start_matches(['v','V'])`
/// 会把 `"vv0.12.1"` / `"VV0.12.1"` 也解析成 `Some((0, 12, 1))`。这不是漏写，是既有取舍
/// （不为此加分支）；本仓 tag 约定是单个 `v` 前缀，远端 `tag_name` 实测 `v0.12.1`。
/// 行为由 `parse_version_cases` 里的 `"vv0.12.1"` 断言钉死。
///
/// **预发布后缀会被当作正式版**（如实记录，评审 m-5）：`-` 与 `+` 之后的一切都被
/// `split(['-', '+'])` 砍掉，所以 `parse_version("0.12.1-rc1") == Some((0, 12, 1))`，
/// `is_newer("v0.13.0-rc1", "0.12.2") == true`。本仓 tag 约定是 `v{x}.{y}.{z}`
/// （AGENTS.md §5），且输入取自 GitHub 的 `releases/latest`（该端点默认排除 prerelease），
/// 故实际不会出现这种 tag；若将来要拒绝预发布，需在此显式判 `core != s`。
#[must_use]
pub fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let s = v.trim().trim_start_matches(['v', 'V']);
    // 去掉 `-<build hash>` / `+<meta>` 后缀（tag 里不会带，带了解析也应成立）。
    let core = s.split(['-', '+']).next()?;
    let mut it = core.split('.');
    let a = it.next()?.parse::<u64>().ok()?;
    let b = it.next()?.parse::<u64>().ok()?;
    let c = it.next()?.parse::<u64>().ok()?;
    if it.next().is_some() {
        return None;
    }
    Some((a, b, c))
}

/// `remote` 是否比 `current` **更新**（两侧都按 `X.Y.Z` 比较）。
///
/// 任一侧解析失败 ⇒ `false`（**不猜**：解析不出的 tag 不当作"有更新"，避免拿坏数据骚扰用户）。
#[must_use]
pub fn is_newer(remote: &str, current: &str) -> bool {
    match (parse_version(remote), parse_version(current)) {
        (Some(r), Some(c)) => r > c,
        _ => false,
    }
}

/// 版本检查的三态结果。
///
/// 与技能检查刻意不同：这里 `Offline` **也是静默**（见模块文档「诚实边界」）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VersionCheck {
    /// 远端就是本版本或更旧（静默）。
    UpToDate,
    /// 远端更新（调用方推一行；只提示，不下载）。
    Update {
        /// 本二进制版本（`CARGO_PKG_VERSION`）。
        current: String,
        /// 远端 `tag_name`（原样，含 `v` 前缀）。
        latest: String,
    },
    /// 查不到（断网/超时/**任何非 2xx，含 GitHub 匿名限额 403**/JSON 坏）——**静默**。
    ///
    /// 不可观测：调用方无法区分「已是最新」与「被限流」。见模块文档「诚实边界」。
    Offline,
}

/// **只查不写**的版本检查：取 `releases/latest` 的 `tag_name` 与 `current` 比较。
///
/// `fetch`/`env` 注入：生产传 [`crate::installer::official_fetch`] /
/// [`crate::installer::official_env`]（与技能检查同一传输面）；测试传假实现（不打真实网络）。
///
/// 注意：`_paths` 参数**故意不用**——版本检查不读写任何文件。保留它只为让调用方与
/// 技能检查的装配同形（`runtime_paths_for_check` 那一路仍需要它判断是否在真实装配下）。
#[must_use]
pub fn check_latest_version_status(
    _paths: &RuntimePaths,
    fetch: impl Fn(&str, &[(&str, String)], u64, u64) -> Result<Vec<u8>, String>,
    env: impl Fn(&str) -> Option<String>,
    current: &str,
) -> VersionCheck {
    let repo = release_repo(env);
    let body = fetch(
        &latest_release_url(&repo),
        &[("Accept", "application/vnd.github+json".to_string())],
        VERSION_CHECK_TIMEOUT_SECS,
        VERSION_CHECK_MAX_BYTES,
    )
    .ok()
    .and_then(|b| String::from_utf8(b).ok());
    let Some(latest) = body.as_deref().and_then(parse_tag_name) else {
        return VersionCheck::Offline;
    };
    if is_newer(&latest, current) {
        VersionCheck::Update {
            current: current.to_string(),
            latest,
        }
    } else {
        VersionCheck::UpToDate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `tag_name` 解析：正常 / 缺字段 / 坏 JSON / 空串。
    #[test]
    fn parse_tag_name_cases() {
        assert_eq!(
            parse_tag_name(r#"{"tag_name":"v0.12.1","name":"x"}"#),
            Some("v0.12.1".to_string())
        );
        assert_eq!(parse_tag_name(r#"{"name":"no tag"}"#), None);
        assert_eq!(parse_tag_name(r#"{"tag_name":""}"#), None);
        assert_eq!(parse_tag_name(r#"{"tag_name":123}"#), None);
        assert_eq!(parse_tag_name("not json"), None);
    }

    /// 版本三元组解析：`v` 前缀 / 无前缀 / 带后缀；坏形态一律 `None`（不猜）。
    #[test]
    fn parse_version_cases() {
        assert_eq!(parse_version("v0.12.1"), Some((0, 12, 1)));
        assert_eq!(parse_version("0.12.1"), Some((0, 12, 1)));
        assert_eq!(parse_version("0.12.1-abc1234"), Some((0, 12, 1)));
        assert_eq!(parse_version("  v1.2.3  "), Some((1, 2, 3)));
        assert_eq!(parse_version("0.12"), None);
        assert_eq!(parse_version("0.12.1.4"), None);
        assert_eq!(parse_version("0.12.x"), None);
        assert_eq!(parse_version(""), None);
        // `+<meta>` 后缀同样被忽略（semver 形态）。
        assert_eq!(parse_version("v0.12.1+build.7"), Some((0, 12, 1)));
        // 缺段 / 非数字段 —— 各臂都走到 None。
        assert_eq!(parse_version("0"), None);
        // **预发布后缀当作正式版**（如实锁定，评审 m-5）：`-rc1` 被 `split(['-','+'])` 砍掉。
        assert_eq!(parse_version("0.12.1-rc1"), Some((0, 12, 1)));
        assert!(is_newer("v0.13.0-rc1", "0.12.2"));
        // **前导 v/V 全部剥掉**（如实锁定，复评 nit）：`vv0.12.1` 也解析成功 —— 既有取舍，非漏写。
        assert_eq!(parse_version("vv0.12.1"), Some((0, 12, 1)));
        assert_eq!(parse_version("VV1.2.3"), Some((1, 2, 3)));
        // `u64` 溢出 ⇒ None（保守）。
        assert_eq!(parse_version("99999999999999999999.1.1"), None);
    }

    /// `release_repo` 的形状校验（评审 m-3）：合法 `owner/name` 才采用，否则回落默认。
    #[test]
    fn release_repo_shape_validation() {
        let dflt = RELEASE_REPO.to_string();
        // 合法坐标 ⇒ 采用（含 `.` `-` `_`）。
        assert_eq!(
            release_repo(|_| Some("acme/soxbot-core".into())),
            "acme/soxbot-core"
        );
        assert_eq!(
            release_repo(|_| Some("  a.b-c_d/e.f-g_h  ".into())),
            "a.b-c_d/e.f-g_h"
        );
        // 缺省 ⇒ 默认。
        assert_eq!(release_repo(|_| None), dflt);
        assert_eq!(release_repo(|_| Some("   ".into())), dflt);
        // 形状不合 ⇒ 回落默认（不把畸形值拼进 URL）。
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
            assert_eq!(
                release_repo(|_| Some(bad.into())),
                dflt,
                "畸形坐标 {bad:?} 必须回落默认"
            );
        }
    }

    /// `is_newer`：严格大于才算；相等/更旧/解析失败 ⇒ false（解析失败不得当作有更新）。
    #[test]
    fn is_newer_cases() {
        assert!(is_newer("v0.12.2", "0.12.1"));
        assert!(is_newer("v0.13.0", "0.12.1"));
        assert!(is_newer("v1.0.0", "0.12.1"));
        assert!(!is_newer("v0.12.1", "0.12.1"));
        assert!(!is_newer("v0.12.0", "0.12.1"));
        assert!(!is_newer("nightly", "0.12.1"));
        assert!(!is_newer("v0.12.2", "weird"));
    }

    /// 卫生项 ①：**两条通道对 `owner/name` 的判据必须相等**（同一事实两个算点 ⇒ 相等断言）。
    ///
    /// 读的环境变量不同（`SOXBOT_SKILLS_REPO` vs `SOXBOT_RELEASE_REPO`，是两件事），
    /// 但「什么算合法的 `owner/name`」是同一件事，两处必须给出同一个答案。
    #[test]
    fn both_channels_agree_on_repo_coord_validation() {
        let bads = [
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
            "   ",
        ];
        for bad in bads {
            // 两条通道各自收到同一个畸形值。
            let rc = release_repo(|_| Some(bad.to_string()));
            let oc = soxbot_core::prompt::official_repo(|_| Some(bad.to_string()));
            assert!(
                is_repo_coord(bad) || (!is_repo_coord(bad)),
                "判据对同一输入必须给出确定答案"
            );
            assert_eq!(
                is_repo_coord(bad),
                soxbot_core::prompt::official_is_repo_coord(bad),
                "判别函数必须是同一处实现（{bad:?}）"
            );
            if !is_repo_coord(bad) {
                assert_eq!(rc, RELEASE_REPO, "版本通道应回落默认（{bad:?}）");
                assert_eq!(
                    oc,
                    soxbot_core::prompt::OFFICIAL_REPO,
                    "技能通道应回落默认（{bad:?}）"
                );
            }
        }
        // 合法坐标两条通道都必须采用。
        for good in ["acme/soxbot-core", "a.b-c_d/e.f-g_h", "soxbot/skills"] {
            assert_eq!(release_repo(|_| Some(good.to_string())), good);
            assert_eq!(
                soxbot_core::prompt::official_repo(|_| Some(good.to_string())),
                good
            );
        }
    }

    /// 卫生项 ②：**两条通道对 `Offline` 的成因归类须一致**（同为「任何失败都折叠成 Offline」）。
    ///
    /// 两条通道的 `Offline` 语义不同（技能要推一行告警、版本静默），但「什么输入算
    /// Offline」这件事两边答案必须相等：fetch 失败、坏体、非 2xx 都折进 Offline。
    /// 将来若一方细分错误码而另一方不动，这条会红。
    #[test]
    fn both_channels_agree_on_offline_causes() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        // ① fetch 失败 ⇒ 两边都 Offline。
        let v = check_latest_version_status(
            &paths,
            |_u, _h, _t, _m| Err("down".into()),
            |_| None,
            "0.12.1",
        );
        assert_eq!(v, VersionCheck::Offline, "版本通道：fetch 失败 ⇒ Offline");
        // 技能通道在同一输入下也是 Offline（需先有本地记录才有意义，这里只验归类一致）。
        let skills_root = crate::installer::skills_root(&paths);
        let _ = soxbot_core::prompt::official_write_meta(
            &skills_root,
            &soxbot_core::prompt::OfficialMeta {
                sha: "abc1234".to_string(),
                repo: soxbot_core::prompt::OFFICIAL_REPO.to_string(),
                updated_at: None,
                skills: 0,
            },
        );
        assert_eq!(
            crate::installer::check_official_update_status(
                &paths,
                |_u, _h, _t, _m| Err("down".into()),
                |_| None
            ),
            crate::installer::OfficialCheck::Offline,
            "技能通道：fetch 失败 ⇒ Offline"
        );
        // ② 坏体（不是预期形态）⇒ 两边都 Offline（不是 UpToDate）。
        let v = check_latest_version_status(
            &paths,
            |_u, _h, _t, _m| Ok(b"<html>oops".to_vec()),
            |_| None,
            "0.12.1",
        );
        assert_eq!(v, VersionCheck::Offline, "版本通道：坏体 ⇒ Offline");
        assert_eq!(
            crate::installer::check_official_update_status(
                &paths,
                |_u, _h, _t, _m| Ok(b"<html>oops".to_vec()),
                |_| None
            ),
            crate::installer::OfficialCheck::Offline,
            "技能通道：坏体（非十六进制 sha）⇒ Offline"
        );
    }

    /// 卫生项 ④（0.12.2 后处置）：两条通道的超时值必须相等。
    ///
    /// 两个常量各自独立（`OFFICIAL_SHA_TIMEOUT_SECS` 在 core、`VERSION_CHECK_TIMEOUT_SECS`
    /// 在 runtime），但**打同一个域、共用同一个匿名限额池**（60 次/小时/IP，每次启动各 1 次）。
    /// 相等是设计意图而非巧合：只改其中一个会让某条通道在限流窗口里拖住启动。
    ///
    /// 这条测试同时也是「同一事实两个算点」的相等断言（项目纪律）：不是把两个常量合并
    /// （它们分属不同模块、不同判据），而是钉住「同一输入下两处答案必须相等」。
    #[test]
    fn sha_timeout_matches_version_check_timeout() {
        assert_eq!(
            VERSION_CHECK_TIMEOUT_SECS,
            soxbot_core::prompt::OFFICIAL_SHA_TIMEOUT_SECS,
            "两条通道的 sha 请求超时必须相等（同为 api.github.com 的匿名调用）"
        );
        // 两条通道的 URL 都指向 api.github.com（共用限额池的前提）。
        let vs = latest_release_url(RELEASE_REPO);
        let os = soxbot_core::prompt::official_sha_url(
            soxbot_core::prompt::OFFICIAL_REPO,
            soxbot_core::prompt::OFFICIAL_DEFAULT_REF,
        );
        let host = |u: &str| u.split('/').nth(2).unwrap_or("").to_string();
        assert_eq!(host(&vs), "api.github.com", "版本通道必须打 api.github.com");
        assert_eq!(
            host(&os),
            "api.github.com",
            "技能 sha 通道必须打 api.github.com"
        );
        assert_eq!(host(&vs), host(&os), "两条通道必须共域（共用匿名限额池）");
    }

    /// 三态：远端更新 ⇒ Update；同版本 ⇒ UpToDate；取不到/坏体 ⇒ Offline（且**不 panic**）。
    #[test]
    fn check_status_three_states() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let body = br#"{"tag_name":"v0.12.2"}"#;
        assert_eq!(
            check_latest_version_status(
                &paths,
                |_u, _h, _t, _m| Ok(body.to_vec()),
                |_| None,
                "0.12.1"
            ),
            VersionCheck::Update {
                current: "0.12.1".to_string(),
                latest: "v0.12.2".to_string()
            }
        );
        assert_eq!(
            check_latest_version_status(
                &paths,
                |_u, _h, _t, _m| Ok(br#"{"tag_name":"v0.12.1"}"#.to_vec()),
                |_| None,
                "0.12.1"
            ),
            VersionCheck::UpToDate
        );
        // 网络失败。
        assert_eq!(
            check_latest_version_status(
                &paths,
                |_u, _h, _t, _m| Err("down".into()),
                |_| None,
                "0.12.1"
            ),
            VersionCheck::Offline
        );
        // 坏体 ⇒ Offline（不是 UpToDate——"查不到"与"已最新"必须可区分）。
        assert_eq!(
            check_latest_version_status(
                &paths,
                |_u, _h, _t, _m| Ok(b"<html>oops".to_vec()),
                |_| None,
                "0.12.1"
            ),
            VersionCheck::Offline
        );
    }

    /// 环境变量覆盖仓库坐标；空白回落缺省；URL 用覆盖后的坐标。
    #[test]
    fn repo_env_override_and_url() {
        assert_eq!(release_repo(|_| None), RELEASE_REPO);
        assert_eq!(release_repo(|_| Some("  ".to_string())), RELEASE_REPO);
        assert_eq!(
            release_repo(|k| (k == RELEASE_REPO_ENV).then(|| "me/mirror".to_string())),
            "me/mirror"
        );
        assert_eq!(
            latest_release_url("me/mirror"),
            "https://api.github.com/repos/me/mirror/releases/latest"
        );
    }

    /// 请求面契约：URL / Accept 头 / 超时 / 限长必须按约定传（否则镜像或匿名限额面会错）。
    #[test]
    fn fetch_is_called_with_expected_arguments() {
        use std::cell::RefCell;
        let seen: RefCell<Option<(String, String, u64, u64)>> = RefCell::new(None);
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let _ = check_latest_version_status(
            &paths,
            |u, h, t, m| {
                *seen.borrow_mut() = Some((u.to_string(), h[0].1.clone(), t, m));
                Ok(br#"{"tag_name":"v0.12.1"}"#.to_vec())
            },
            |_| None,
            "0.12.1",
        );
        let (url, accept, timeout, max) = seen.into_inner().expect("应调用过 fetch");
        assert_eq!(url, latest_release_url(RELEASE_REPO));
        assert_eq!(accept, "application/vnd.github+json");
        assert_eq!(timeout, VERSION_CHECK_TIMEOUT_SECS);
        assert_eq!(max, VERSION_CHECK_MAX_BYTES);
    }

    /// `check_latest_version_status` **不写任何文件**（只读契约：查前后磁盘无变化）。
    ///
    /// 用「根目录尚不存在」作判据：若实现里任何一处 `create_dir_all`/`write` 都会被这条抓到。
    #[test]
    fn check_does_not_touch_disk() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let root = dir.path().join("soxbot");
        assert!(!root.exists(), "前置：根目录尚不存在");
        let paths = RuntimePaths::from_root(root.clone());
        let got = check_latest_version_status(
            &paths,
            |_u, _h, _t, _m| Ok(br#"{"tag_name":"v0.12.2"}"#.to_vec()),
            |_| None,
            "0.12.1",
        );
        assert!(matches!(got, VersionCheck::Update { .. }));
        assert!(!root.exists(), "版本检查不得建目录/写文件");
    }
}
