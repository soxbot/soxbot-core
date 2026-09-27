//! #107-T2：技能包安装面（三源解析 + path 源落位 + registry trace）。
//!
//! S4 定稿口径：
//! - 三源 `path:` / `git:` / `npm:`；未知前缀 fail-closed 列三源；
//! - **只拷文件不执行任何包代码**（git clone / npm pack 的执行面 T3 接线，本模块只做
//!   纯校验与 path 源落位）；
//! - 安装名（技能 id）走 F4 值域 `[A-Za-z0-9._-]{1,128}`（同 keychain 口径），另显式拒
//!   `.` / `..`（F4 字符集本可放行，但路径语义上必须封死）；
//! - 落位：`<soxbot 根>/skills/<id>/`（`SkillRoots::from_layout` 用户级根同源）；
//!   目标已存在 ⇒ **不覆写**（同 `/export` 口径）；
//! - registry trace：`<soxbot 根>/skills/.registry.json`（数组：name/kind/source/installed_at），
//!   供 `update --skills`（T3）按条重拉；
//! - 技能标记：源目录必须含 `SKILL.md`（与 discover 扫描口径同源，缺之 fail-closed）。

use crate::error::RuntimeError;
use crate::paths::RuntimePaths;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// 安装源三形（T3 起 git/npm 走执行面）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallSource {
    /// 本地目录（`path:<dir>`）。
    Path(PathBuf),
    /// git 仓库 URL（`git:<url>`；白名单前缀 https:// 或 git@）。
    Git(String),
    /// npm 包名（`npm:<pkg>`；npm 规则子集值域）。
    Npm(String),
}

/// 安装结果报告（CLI 渲染 + 测试断言两用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallReport {
    /// 技能 id（= 目标目录名）。
    pub name: String,
    /// 落位绝对路径。
    pub dest: PathBuf,
    /// 源种类（`path` / `git` / `npm`）。
    pub kind: &'static str,
    /// 拷贝文件数（含子目录内文件；不含目录本身）。
    pub files: u64,
}

/// 用户级技能根（`SkillRoots::from_layout` 用户级同源）。
#[must_use]
pub fn skills_root(paths: &RuntimePaths) -> PathBuf {
    paths.root().join("skills")
}

/// registry 文件路径（skills 根内点文件——discover 不扫描点前缀条目）。
#[must_use]
fn registry_path(paths: &RuntimePaths) -> PathBuf {
    skills_root(paths).join(".registry.json")
}

/// F4 值域（同 keychain 口径）+ `.`/`..` 显式拒绝。
fn check_install_name(name: &str) -> Result<(), RuntimeError> {
    if name == "." || name == ".." {
        return Err(RuntimeError::config(format!(
            "安装名「{name}」为路径保留段——拒绝"
        )));
    }
    let ok = !name.is_empty()
        && name.len() <= 128
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if ok {
        Ok(())
    } else {
        Err(RuntimeError::config(format!(
            "安装名「{name}」含非法字符或超长（限 [A-Za-z0-9._-]{{1,128}}，F4 同口径）"
        )))
    }
}

/// npm 包名值域（npm 规则子集）：可选 `@scope/` 前缀 + 名段 `[a-z0-9._-]`，段不得以
/// `.` / `_` / `-` 开头，总长 ≤214（npm 上限），全 ASCII。
fn check_npm_name(pkg: &str) -> Result<(), RuntimeError> {
    let fail = |why: &str| Err::<(), RuntimeError>(RuntimeError::config(format!("npm 包名非法：{why}")));
    if pkg.is_empty() || pkg.len() > 214 || !pkg.is_ascii() {
        return fail("为空/超长(>214)/含非 ASCII");
    }
    let parts: Vec<&str> = if let Some(rest) = pkg.strip_prefix('@') {
        let Some((scope, name)) = rest.split_once('/') else {
            return fail("@scope 形缺少 /name 段");
        };
        vec![scope, name]
    } else {
        vec![pkg]
    };
    for part in &parts {
        if part.is_empty() {
            return fail("存在空段");
        }
        if part.starts_with(['.', '_', '-']) {
            return fail(&format!("段「{part}」以 ./_- 开头"));
        }
        if !part
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
        {
            return fail(&format!("段「{part}」含 npm 名单之外字符（限小写字母/数字/._-）"));
        }
    }
    Ok(())
}

/// 三源解析（纯校验，零 IO）。
///
/// # Errors
/// 空串 / 未知前缀 / git URL 白名单外 / npm 包名值域外——全部 fail-closed 列合法形态。
pub fn parse_source(raw: &str) -> Result<InstallSource, RuntimeError> {
    let Some((kind, rest)) = raw.split_once(':') else {
        return Err(RuntimeError::config(format!(
            "安装源「{raw}」缺少前缀——三源：path:<本地目录> | git:<https://…|git@…> | npm:<包名>"
        )));
    };
    match kind {
        "path" => {
            if rest.trim().is_empty() {
                return Err(RuntimeError::config("path 源缺目录"));
            }
            Ok(InstallSource::Path(PathBuf::from(rest)))
        }
        "git" => {
            let ok = rest.starts_with("https://") || rest.starts_with("git@");
            if !ok || rest.chars().any(|c| c.is_whitespace() || c.is_control()) {
                return Err(RuntimeError::config(
                    "git URL 白名单外（允许 https://… 或 git@…，且不得含空白/控制字符）",
                ));
            }
            Ok(InstallSource::Git(rest.to_string()))
        }
        "npm" => {
            check_npm_name(rest)?;
            Ok(InstallSource::Npm(rest.to_string()))
        }
        other => Err(RuntimeError::config(format!(
            "未知源前缀「{other}:」——三源：path: | git: | npm:"
        ))),
    }
}

/// 从源推导安装名（path=目录名 / git=URL 末段去 .git / npm=包名去 @scope/），
/// 统一过 F4 + 保留段校验。
fn derive_name(src: &InstallSource) -> Result<String, RuntimeError> {
    let raw = match src {
        InstallSource::Path(p) => p
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_string())
            .ok_or_else(|| RuntimeError::config("path 源无法推导目录名（路径以 .. 或 / 结尾？）"))?,
        InstallSource::Git(url) => url
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("")
            .trim_end_matches(".git")
            .to_string(),
        InstallSource::Npm(pkg) => pkg.rsplit('/').next().unwrap_or("").to_string(),
    };
    check_install_name(&raw)?;
    Ok(raw)
}

/// registry 读取（缺失/空 = 空表；坏 JSON = fail-closed——registry 是我们写的一手数据）。
fn registry_load(paths: &RuntimePaths) -> Result<Vec<Value>, RuntimeError> {
    let path = registry_path(paths);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = std::fs::read_to_string(&path)
        .map_err(|e| RuntimeError::config(format!("读 registry {} 失败：{e}", path.display())))?;
    serde_json::from_str(&raw)
        .map_err(|e| RuntimeError::config(format!("registry 坏 JSON（{}）：{e}", path.display())))
}

/// registry 追加一条（读-改-写；pretty 落盘）。
fn registry_append(
    paths: &RuntimePaths,
    entry: Value,
) -> Result<(), RuntimeError> {
    let mut entries = registry_load(paths)?;
    entries.push(entry);
    let path = registry_path(paths);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| RuntimeError::config(format!("建 {} 失败：{e}", parent.display())))?;
    }
    let raw = serde_json::to_string_pretty(&entries)
        .map_err(|e| RuntimeError::config(format!("registry 序列化失败：{e}")))?;
    std::fs::write(&path, format!("{raw}\n"))
        .map_err(|e| RuntimeError::config(format!("写 registry {} 失败：{e}", path.display())))?;
    Ok(())
}

/// 递归拷贝目录（返回文件数；`std::fs::copy` 跟随符号链接——技能包内不应有链接，若有按文件拷）。
fn copy_dir(src: &Path, dst: &Path) -> Result<u64, RuntimeError> {
    std::fs::create_dir_all(dst)
        .map_err(|e| RuntimeError::config(format!("建 {} 失败：{e}", dst.display())))?;
    let mut files = 0u64;
    let entries = std::fs::read_dir(src)
        .map_err(|e| RuntimeError::config(format!("读 {} 失败：{e}", src.display())))?;
    for entry in entries {
        let entry = entry.map_err(|e| RuntimeError::config(format!("遍历 {src:?} 失败：{e}")))?;
        let to = dst.join(entry.file_name());
        let ty = entry
            .file_type()
            .map_err(|e| RuntimeError::config(format!("取类型 {:?} 失败：{e}", entry.path())))?;
        if ty.is_dir() {
            files += copy_dir(&entry.path(), &to)?;
        } else {
            std::fs::copy(entry.path(), &to)
                .map_err(|e| RuntimeError::config(format!("拷 {:?} 失败：{e}", entry.path())))?;
            files += 1;
        }
    }
    Ok(files)
}

/// `install path:<dir>`：校验→落位→registry trace。
///
/// 步骤：源存在且为目录 → 含 `SKILL.md` → 名推导 + F4 → 目标不存在（不覆写）→
/// 递归拷贝 → registry 追加。任一步失败即返回错误，**不产生半成品**（拷贝前先建
/// 目标失败可残留空目录——create_dir_all 失败即返错；拷贝中途失败残留部分文件，
/// 下次重装因目标存在被拒，诚实可见——登记为已知边界，T3 e2e 复核）。
///
/// # Errors
/// 全部 fail-closed（见上）。
pub fn install_path(
    paths: &RuntimePaths,
    source: &str,
    now_epoch: u64,
) -> Result<InstallReport, RuntimeError> {
    let parsed = parse_source(source)?;
    let src: &PathBuf = match &parsed {
        InstallSource::Path(p) => p,
        other => {
            return Err(RuntimeError::config(format!(
                "install_path 只接受 path: 源（实得 {other:?}）"
            )))
        }
    };
    let meta = std::fs::metadata(src)
        .map_err(|e| RuntimeError::config(format!("源目录 {} 不可达：{e}", src.display())))?;
    if !meta.is_dir() {
        return Err(RuntimeError::config(format!(
            "源 {} 不是目录（path: 源必须是技能目录）",
            src.display()
        )));
    }
    let marker = src.join("SKILL.md");
    if !marker.is_file() {
        return Err(RuntimeError::config(format!(
            "源目录缺 SKILL.md（{}）——不是技能目录（discover 同源口径）",
            marker.display()
        )));
    }
    let name = derive_name(&parsed)?;
    let dest = skills_root(paths).join(&name);
    if dest.exists() {
        return Err(RuntimeError::config(format!(
            "目标 {} 已存在——不覆写（先删除或换名）",
            dest.display()
        )));
    }
    let files = copy_dir(src, &dest)?;
    registry_append(
        paths,
        json!({
            "name": name,
            "kind": "path",
            "source": source,
            "installed_at": now_epoch,
        }),
    )?;
    Ok(InstallReport {
        name,
        dest,
        kind: "path",
        files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_skill_fixture(root: &Path, name: &str) -> PathBuf {
        let dir = root.join(name);
        std::fs::create_dir_all(dir.join("sub")).expect("建 fixture");
        std::fs::write(dir.join("SKILL.md"), "---\nname: t\n---\n# t\n").expect("写标记");
        std::fs::write(dir.join("sub").join("a.txt"), "x").expect("写子文件");
        dir
    }

    /// TC-D2-2：path 源 e2e——落位 + registry trace + 重装拒（不覆写）。
    #[test]
    fn t2_install_path_source_e2e() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let fixture = write_skill_fixture(dir.path(), "my-skill");
        let rep = install_path(&paths, &format!("path:{}", fixture.display()), 1_700_000_000)
            .expect("安装");
        assert_eq!(rep.name, "my-skill");
        assert_eq!(rep.kind, "path");
        assert_eq!(rep.files, 2, "SKILL.md + sub/a.txt");
        assert!(rep.dest.join("SKILL.md").is_file());
        assert!(rep.dest.join("sub/a.txt").is_file());
        // registry trace 落档。
        let reg = registry_load(&paths).expect("读 registry");
        assert_eq!(reg.len(), 1);
        assert_eq!(reg[0]["name"], "my-skill");
        assert_eq!(reg[0]["installed_at"], 1_700_000_000);
        // 重装同名 ⇒ 拒且 registry 不变。
        assert!(install_path(&paths, &format!("path:{}", fixture.display()), 1).is_err());
        assert_eq!(registry_load(&paths).expect("再读").len(), 1);
    }

    /// TC-D2-2：三源解析矩阵——合法形态 + 负例全 fail-closed。
    #[test]
    fn t2_parse_source_matrix() {
        assert!(matches!(
            parse_source("path:/tmp/x"),
            Ok(InstallSource::Path(ref p)) if p == &PathBuf::from("/tmp/x")
        ));
        assert!(matches!(
            parse_source("git:https://github.com/a/b.git"),
            Ok(InstallSource::Git(ref u)) if u == "https://github.com/a/b.git"
        ));
        assert!(matches!(
            parse_source("git:git@github.com:a/b.git"),
            Ok(InstallSource::Git(ref u)) if u == "git@github.com:a/b.git"
        ));
        assert!(matches!(
            parse_source("npm:lodash"),
            Ok(InstallSource::Npm(ref p)) if p == "lodash"
        ));
        assert!(matches!(
            parse_source("npm:@scope/pkg.name"),
            Ok(InstallSource::Npm(ref p)) if p == "@scope/pkg.name"
        ));
        // 负例。
        assert!(parse_source("").is_err(), "空串拒");
        assert!(parse_source("foo:x").is_err(), "未知前缀拒");
        assert!(parse_source("git:ftp://x").is_err(), "git 白名单外拒");
        assert!(parse_source("git:https://a b").is_err(), "URL 含空白拒");
        assert!(parse_source("npm:Bad_Name").is_err(), "npm 大写拒");
        assert!(parse_source("npm:_lead").is_err(), "npm 下划线开头拒");
        assert!(parse_source("npm:@scope").is_err(), "@scope 缺 /name 拒");
    }

    /// TC-D2-2：落位 fail-closed——缺目录/缺标记/保留名与非法名/越权名。
    #[test]
    fn t2_install_path_fails_closed() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        // 源不存在。
        assert!(install_path(&paths, "path:/nonexistent-dir-xyz", 1).is_err());
        // 源是文件不是目录。
        let file = dir.path().join("plain.txt");
        std::fs::write(&file, "x").expect("写文件");
        assert!(install_path(&paths, &format!("path:{}", file.display()), 1).is_err());
        // 缺 SKILL.md。
        let bare = dir.path().join("bare");
        std::fs::create_dir_all(&bare).expect("建空目录");
        assert!(install_path(&paths, &format!("path:{}", bare.display()), 1).is_err());
        // 非法名（含空格 → F4 拒）。
        let bad = write_skill_fixture(dir.path(), "bad name");
        assert!(install_path(&paths, &format!("path:{}", bad.display()), 1).is_err());
        // registry 应零写入（全部失败路径）。
        assert!(registry_load(&paths).expect("registry").is_empty());
    }

    /// TC-D2-2：名推导边界——git 末段去 .git、npm 去 @scope/、F4 与保留段拒。
    #[test]
    fn t2_derive_name_edges() {
        assert_eq!(
            derive_name(&InstallSource::Git("https://github.com/a/my-pkg.git".into()))
                .expect("git 名"),
            "my-pkg"
        );
        assert_eq!(
            derive_name(&InstallSource::Npm("@scope/tool".into())).expect("npm 名"),
            "tool"
        );
        // npm 源边界：parse_source 层拒 "../evil"（段以 . 开头）——derive_name 的 rsplit
        // 只产生**单一路径分量**（"../evil" → "evil"），落位永不越根（组件化保证）。
        assert!(parse_source("npm:../evil").is_err(), "源边界拒点段");
        assert_eq!(
            derive_name(&InstallSource::Npm("../evil".into())).expect("归一为单分量"),
            "evil"
        );
        // 保留段封死（直接测校验层）。
        assert!(check_install_name(".").is_err());
        assert!(check_install_name("..").is_err());
        assert!(check_install_name("").is_err());
    }
}
