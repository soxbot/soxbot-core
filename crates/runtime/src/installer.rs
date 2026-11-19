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

use crate::error::{ConfigKind, NpmNameWhy, RuntimeError};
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
        return Err(RuntimeError::config(ConfigKind::InstallNameReserved {
            name: name.to_string(),
        }));
    }
    let ok = !name.is_empty()
        && name.len() <= 128
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if ok {
        Ok(())
    } else {
        Err(RuntimeError::config(ConfigKind::InstallNameInvalid {
            name: name.to_string(),
        }))
    }
}

/// npm 包名值域（npm 规则子集）：可选 `@scope/` 前缀 + 名段 `[a-z0-9._-]`，段不得以
/// `.` / `_` / `-` 开头，总长 ≤214（npm 上限），全 ASCII。
fn check_npm_name(pkg: &str) -> Result<(), RuntimeError> {
    let fail = |why: NpmNameWhy| {
        Err::<(), RuntimeError>(RuntimeError::config(ConfigKind::NpmNameInvalid { why }))
    };
    if pkg.is_empty() || pkg.len() > 214 || !pkg.is_ascii() {
        return fail(NpmNameWhy::EmptyLongAscii);
    }
    let parts: Vec<&str> = if let Some(rest) = pkg.strip_prefix('@') {
        let Some((scope, name)) = rest.split_once('/') else {
            return fail(NpmNameWhy::MissingNameSeg);
        };
        vec![scope, name]
    } else {
        vec![pkg]
    };
    for part in &parts {
        if part.is_empty() {
            return fail(NpmNameWhy::EmptySeg);
        }
        if part.starts_with(['.', '_', '-']) {
            return fail(NpmNameWhy::LeadingPunct((*part).to_string()));
        }
        if !part
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
        {
            return fail(NpmNameWhy::BadChar((*part).to_string()));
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
        return Err(RuntimeError::config(ConfigKind::InstallSourceNoPrefix {
            raw: raw.to_string(),
        }));
    };
    match kind {
        "path" => {
            if rest.trim().is_empty() {
                return Err(RuntimeError::config(ConfigKind::PathSourceMissingDir));
            }
            Ok(InstallSource::Path(PathBuf::from(rest)))
        }
        "git" => {
            let ok = rest.starts_with("https://")
                || rest.starts_with("git@")
                || rest.starts_with("file://");
            if !ok || rest.chars().any(|c| c.is_whitespace() || c.is_control()) {
                return Err(RuntimeError::config(ConfigKind::GitUrlNotAllowed));
            }
            Ok(InstallSource::Git(rest.to_string()))
        }
        "npm" => {
            check_npm_name(rest)?;
            Ok(InstallSource::Npm(rest.to_string()))
        }
        other => Err(RuntimeError::config(ConfigKind::UnknownSourcePrefix {
            prefix: other.to_string(),
        })),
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
            .ok_or_else(|| RuntimeError::config(ConfigKind::PathSourceNoDirName))?,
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
    let raw = std::fs::read_to_string(&path).map_err(|e| {
        RuntimeError::config(ConfigKind::ReadRegistryFailed {
            path: path.display().to_string(),
            source: e.to_string(),
        })
    })?;
    serde_json::from_str(&raw).map_err(|e| {
        RuntimeError::config(ConfigKind::RegistryBadJson {
            path: path.display().to_string(),
            source: e.to_string(),
        })
    })
}

/// registry upsert（按 name 替换或追加；读-改-写；pretty 落盘）。
fn registry_upsert(paths: &RuntimePaths, entry: Value) -> Result<(), RuntimeError> {
    let mut entries = registry_load(paths)?;
    let name = entry["name"].as_str().unwrap_or_default().to_string();
    entries.retain(|e| e["name"].as_str() != Some(name.as_str()));
    entries.push(entry);
    let path = registry_path(paths);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            RuntimeError::config(ConfigKind::DirCreateFailed {
                path: parent.display().to_string(),
                source: e.to_string(),
            })
        })?;
    }
    let raw = serde_json::to_string_pretty(&entries).map_err(|e| {
        RuntimeError::config(ConfigKind::RegistrySerialize {
            source: e.to_string(),
        })
    })?;
    std::fs::write(&path, format!("{raw}\n")).map_err(|e| {
        RuntimeError::config(ConfigKind::WriteRegistryFailed {
            path: path.display().to_string(),
            source: e.to_string(),
        })
    })?;
    Ok(())
}

/// 递归拷贝目录（返回文件数；`std::fs::copy` 跟随符号链接——技能包内不应有链接，若有按文件拷）。
fn copy_dir(src: &Path, dst: &Path) -> Result<u64, RuntimeError> {
    std::fs::create_dir_all(dst).map_err(|e| {
        RuntimeError::config(ConfigKind::DirCreateFailed {
            path: dst.display().to_string(),
            source: e.to_string(),
        })
    })?;
    let mut files = 0u64;
    let entries = std::fs::read_dir(src).map_err(|e| {
        RuntimeError::config(ConfigKind::ReadPathFailed {
            path: src.display().to_string(),
            source: e.to_string(),
        })
    })?;
    for entry in entries {
        let entry = entry.map_err(|e| {
            RuntimeError::config(ConfigKind::WalkDirFailed {
                dir: format!("{:?}", src),
                source: e.to_string(),
            })
        })?;
        let to = dst.join(entry.file_name());
        let ty = entry.file_type().map_err(|e| {
            RuntimeError::config(ConfigKind::FileTypeFailed {
                path: format!("{:?}", entry.path()),
                source: e.to_string(),
            })
        })?;
        if ty.is_dir() {
            files += copy_dir(&entry.path(), &to)?;
        } else {
            std::fs::copy(entry.path(), &to).map_err(|e| {
                RuntimeError::config(ConfigKind::CopyFailed {
                    path: format!("{:?}", entry.path()),
                    source: e.to_string(),
                })
            })?;
            files += 1;
        }
    }
    Ok(files)
}

/// 统一落位引擎：SKILL.md 校验 → 目标检查 → 拷贝 → registry upsert。
fn place_skill(
    paths: &RuntimePaths,
    name: &str,
    src_dir: &Path,
    kind: &'static str,
    source: &str,
    now: u64,
    overwrite: bool,
) -> Result<InstallReport, RuntimeError> {
    let marker = src_dir.join("SKILL.md");
    if !marker.is_file() {
        return Err(RuntimeError::config(ConfigKind::SkillMdMissing {
            marker: marker.display().to_string(),
        }));
    }
    let dest = skills_root(paths).join(name);
    if dest.exists() {
        if !overwrite {
            return Err(RuntimeError::config(ConfigKind::TargetExists {
                dest: dest.display().to_string(),
            }));
        }
        std::fs::remove_dir_all(&dest).map_err(|e| {
            RuntimeError::config(ConfigKind::CleanupOldVersionFailed {
                dest: dest.display().to_string(),
                source: e.to_string(),
            })
        })?;
    }
    let files = copy_dir(src_dir, &dest)?;
    registry_upsert(
        paths,
        json!({
            "name": name,
            "kind": kind,
            "source": source,
            "installed_at": now,
        }),
    )?;
    Ok(InstallReport {
        name: name.to_string(),
        dest,
        kind,
        files,
    })
}

/// 进程内唯一临时目录（tag + pid + 原子序号——并行测试/并发安装互不碰撞）。
fn fresh_tmp(tag: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let n = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("soxbot-{tag}-{}-{n}", std::process::id()))
}

/// 二进制可用性探测（spawn `--version`；Err = PATH 中不可见——诚实拒）。
fn probe_bin(bin: &str) -> Result<(), RuntimeError> {
    match std::process::Command::new(bin).arg("--version").output() {
        Ok(_) => Ok(()),
        Err(e) => Err(RuntimeError::config(ConfigKind::BinUnavailable {
            bin: bin.to_string(),
            source: e.to_string(),
        })),
    }
}

/// `install path:<dir>`：校验→落位→registry trace（落位引擎见 [`place_skill`]）。
///
/// # Errors
/// 全部 fail-closed（源不可达/非目录/缺标记/名非法/目标已存在）。
pub fn install_path(
    paths: &RuntimePaths,
    source: &str,
    now_epoch: u64,
) -> Result<InstallReport, RuntimeError> {
    let parsed = parse_source(source)?;
    let src: &PathBuf = match &parsed {
        InstallSource::Path(p) => p,
        other => {
            return Err(RuntimeError::config(
                ConfigKind::InstallPathOnlyPathSource {
                    got: format!("{:?}", other),
                },
            ));
        }
    };
    let meta = std::fs::metadata(src).map_err(|e| {
        RuntimeError::config(ConfigKind::SourceDirUnreachable {
            src: src.display().to_string(),
            source: e.to_string(),
        })
    })?;
    if !meta.is_dir() {
        return Err(RuntimeError::config(ConfigKind::SourceNotDirectory {
            src: src.display().to_string(),
        }));
    }
    let name = derive_name(&parsed)?;
    place_skill(paths, &name, src, "path", source, now_epoch, false)
}

/// `install <source>` 统一入口：按源种类分发（path 落位 / git clone / npm pack）。
///
/// # Errors
/// 解析/探测/执行/落位错误全部 fail-closed 透传。
pub fn install_from(
    paths: &RuntimePaths,
    source: &str,
    now_epoch: u64,
) -> Result<InstallReport, RuntimeError> {
    match parse_source(source)? {
        InstallSource::Path(_) => install_path(paths, source, now_epoch),
        InstallSource::Git(url) => {
            probe_bin("git")?;
            let name = derive_name(&InstallSource::Git(url.clone()))?;
            let tmp = fresh_tmp("clone-{}-{}");
            let pull = pull_git_to(&url, &tmp);
            let rep = pull
                .and_then(|()| place_skill(paths, &name, &tmp, "git", source, now_epoch, false));
            let _ = std::fs::remove_dir_all(&tmp);
            rep
        }
        InstallSource::Npm(pkg) => install_npm_with(paths, source, &pkg, "npm", now_epoch),
    }
}

/// git 拉取到临时目录（`clone --depth 1`；直 exec 无 shell 解释层——防注入）。
fn pull_git_to(url: &str, tmp: &Path) -> Result<(), RuntimeError> {
    probe_bin("git")?;
    let _ = std::fs::remove_dir_all(tmp);
    let out = std::process::Command::new("git")
        .args(["clone", "--depth", "1", url])
        .arg(tmp)
        .output()
        .map_err(|e| {
            RuntimeError::config(ConfigKind::StartGitFailed {
                source: e.to_string(),
            })
        })?;
    if !out.status.success() {
        let _ = std::fs::remove_dir_all(tmp);
        return Err(RuntimeError::config(ConfigKind::GitCloneFailed {
            stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        }));
    }
    Ok(())
}

/// npm 拉取到临时目录（`npm pack` + 系统 `tar -xzf` 解包；返回 package 根）。
fn pull_npm_to(npm_bin: &str, pkg: &str, tmp: &Path) -> Result<PathBuf, RuntimeError> {
    probe_bin(npm_bin)?;
    probe_bin("tar")?;
    let out = std::process::Command::new(npm_bin)
        .args(["pack", pkg, "--pack-destination"])
        .arg(tmp)
        .output()
        .map_err(|e| {
            RuntimeError::config(ConfigKind::StartNpmFailed {
                bin: npm_bin.to_string(),
                source: e.to_string(),
            })
        })?;
    if !out.status.success() {
        return Err(RuntimeError::config(ConfigKind::NpmPackFailed {
            stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        }));
    }
    let tgz = std::fs::read_dir(tmp)
        .map_err(|e| {
            RuntimeError::config(ConfigKind::ReadPathFailed {
                path: tmp.display().to_string(),
                source: e.to_string(),
            })
        })?
        .find_map(|e| {
            let p = e.ok()?.path();
            (p.extension().and_then(|x| x.to_str()) == Some("tgz")).then_some(p)
        })
        .ok_or_else(|| RuntimeError::config(ConfigKind::NpmPackNoTgz))?;
    let extract = tmp.join("x");
    std::fs::create_dir_all(&extract).map_err(|e| {
        RuntimeError::config(ConfigKind::DirCreateFailed {
            path: extract.display().to_string(),
            source: e.to_string(),
        })
    })?;
    let out2 = std::process::Command::new("tar")
        .arg("-xzf")
        .arg(&tgz)
        .arg("-C")
        .arg(&extract)
        .output()
        .map_err(|e| {
            RuntimeError::config(ConfigKind::StartTarFailed {
                source: e.to_string(),
            })
        })?;
    if !out2.status.success() {
        return Err(RuntimeError::config(ConfigKind::TarUnpackFailed {
            stderr: String::from_utf8_lossy(&out2.stderr).trim().to_string(),
        }));
    }
    Ok(extract.join("package"))
}

/// `install npm:<pkg>`（npm_bin 可注入——测试用假 npm，生产 "npm"）。
fn install_npm_with(
    paths: &RuntimePaths,
    source: &str,
    pkg: &str,
    npm_bin: &str,
    now: u64,
) -> Result<InstallReport, RuntimeError> {
    let name = derive_name(&InstallSource::Npm(pkg.to_string()))?;
    let tmp = fresh_tmp("npm-{}-{}");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| {
        RuntimeError::config(ConfigKind::DirCreateFailed {
            path: tmp.display().to_string(),
            source: e.to_string(),
        })
    })?;
    let pull = pull_npm_to(npm_bin, pkg, &tmp);
    let rep =
        pull.and_then(|pkgroot| place_skill(paths, &name, &pkgroot, "npm", source, now, false));
    let _ = std::fs::remove_dir_all(&tmp);
    rep
}

/// `update --skills`：按 registry 逐条重拉（覆盖式 upsert）；逐条报告行，
/// 单条失败不中断其余（fail-loud 回显——同 discover errors 口径）。
///
/// # Errors
/// registry 读取/写入失败（结构性）——逐条失败只入报告行。
pub fn update_skills(paths: &RuntimePaths, now: u64) -> Result<Vec<String>, RuntimeError> {
    let entries = registry_load(paths)?;
    if entries.is_empty() {
        return Ok(vec![crate::error::doc_fixed_zh(
            soxbot_core::i18n::Key::RtInstRegistryEmpty,
            &[],
        )]);
    }
    let mut lines = Vec::new();
    for e in entries {
        let (Some(name), Some(_kind), Some(src)) =
            (e["name"].as_str(), e["kind"].as_str(), e["source"].as_str())
        else {
            lines.push(crate::error::doc_fixed_zh(
                soxbot_core::i18n::Key::RtInstEntryMissingFields,
                &[],
            ));
            continue;
        };
        let r: Result<InstallReport, RuntimeError> = match parse_source(src) {
            Err(err) => Err(err),
            Ok(InstallSource::Path(p)) => place_skill(paths, name, &p, "path", src, now, true),
            Ok(InstallSource::Git(url)) => {
                let tmp = fresh_tmp("up-{}-{}");
                let pull = pull_git_to(&url, &tmp);
                let rep = pull.and_then(|()| place_skill(paths, name, &tmp, "git", src, now, true));
                let _ = std::fs::remove_dir_all(&tmp);
                rep
            }
            Ok(InstallSource::Npm(pkg)) => {
                let tmp = fresh_tmp("upn-{}-{}");
                let _ = std::fs::remove_dir_all(&tmp);
                std::fs::create_dir_all(&tmp).map_err(|er| {
                    RuntimeError::config(ConfigKind::DirCreateFailed {
                        path: tmp.display().to_string(),
                        source: er.to_string(),
                    })
                })?;
                let pull = pull_npm_to("npm", &pkg, &tmp);
                let rep = pull
                    .and_then(|pkgroot| place_skill(paths, name, &pkgroot, "npm", src, now, true));
                let _ = std::fs::remove_dir_all(&tmp);
                rep
            }
        };
        match r {
            Ok(rep) => lines.push(crate::error::doc_fixed_zh(
                soxbot_core::i18n::Key::RtInstUpdated,
                &[name, rep.kind, &rep.files.to_string()],
            )),
            Err(err) => lines.push(format!("✘ {name}：{err}")),
        }
    }
    Ok(lines)
}

/// `update --models` 诚实回显：models.json **属用户所有——不覆写**；列 provider/model 清单。
///
/// # Errors
/// 文件缺失/JSON 坏——fail-closed。
pub fn models_summary(paths: &RuntimePaths) -> Result<String, RuntimeError> {
    let path = paths.root().join("models.json");
    let raw = std::fs::read_to_string(&path).map_err(|e| {
        RuntimeError::config(ConfigKind::ReadFileMissingInit {
            path: path.display().to_string(),
            source: e.to_string(),
        })
    })?;
    let v: Value = serde_json::from_str(&raw).map_err(|e| {
        RuntimeError::config(ConfigKind::ModelsJsonParse {
            source: e.to_string(),
        })
    })?;
    let mut lines = vec![crate::error::doc_fixed_zh(
        soxbot_core::i18n::Key::RtInstModelsUntouched,
        &[&path.display().to_string()],
    )];
    match v["providers"].as_object() {
        Some(providers) => {
            for (name, p) in providers {
                let api = p["api"].as_str().unwrap_or("?");
                let models = p["models"]
                    .as_object()
                    .map(|m| m.keys().cloned().collect::<Vec<_>>().join(" "))
                    .unwrap_or_else(|| {
                        soxbot_core::i18n::Key::RtInstNoModels
                            .get(soxbot_core::i18n::Lang::Zh)
                            .to_string()
                    });
                lines.push(format!("provider {name}（api={api}）：models {models}"));
            }
        }
        None => lines.push(crate::error::doc_fixed_zh(
            soxbot_core::i18n::Key::RtInstNoProvidersSection,
            &[],
        )),
    }
    Ok(lines.join("\n"))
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
        let rep = install_path(
            &paths,
            &format!("path:{}", fixture.display()),
            1_700_000_000,
        )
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
        // #108-T8 波7：path 源边界 + npm 值域三臂。
        assert!(parse_source("path:").is_err(), "path 源缺目录拒");
        // 名推导在 derive_name：尾随 / 归一放行；.. 无文件名 ⇒ 推导败臂。
        let src = parse_source("path:..").expect("parse 放行 ..");
        assert!(derive_name(&src).is_err(), ".. 无法推导名拒");
        assert!(parse_source("npm:a//b").is_err(), "npm 空段拒");
        assert!(parse_source("npm:有中文").is_err(), "npm 非 ASCII 拒");
        assert!(
            parse_source(&format!("npm:{}", "x".repeat(215))).is_err(),
            "npm 超长拒"
        );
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
        // #108-T8 波7：install_path 只收 path 源——Git 源拒。
        assert!(install_path(&paths, "git:https://github.com/a/b.git", 1).is_err());
        // registry 应零写入（全部失败路径）。
        assert!(registry_load(&paths).expect("registry").is_empty());
    }

    /// TC-D2-2：名推导边界——git 末段去 .git、npm 去 @scope/、F4 与保留段拒。
    #[test]
    fn t2_derive_name_edges() {
        assert_eq!(
            derive_name(&InstallSource::Git(
                "https://github.com/a/my-pkg.git".into()
            ))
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

    // ===== T3：执行面（git clone / npm pack 直 exec）与 update 三面 =====

    /// 建 git fixture 仓（init -b main + 提交；author 走 per-command env）。
    fn git_fixture(dir: &Path) -> PathBuf {
        let repo = dir.join("git-skill");
        std::fs::create_dir_all(repo.join("sub")).expect("建仓");
        std::fs::write(repo.join("SKILL.md"), "---\nname: g\n---\n# g\n").expect("写标记");
        std::fs::write(repo.join("sub").join("b.txt"), "b").expect("写子文件");
        let run = |args: &[&str]| {
            let st = std::process::Command::new("git")
                .args(args)
                .current_dir(&repo)
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@t")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@t")
                .status()
                .expect("启动 git");
            assert!(st.success(), "git {args:?} 失败");
        };
        run(&["init", "-b", "main"]);
        run(&["add", "-A"]);
        run(&["commit", "-m", "init"]);
        repo
    }

    /// TC-D2-3：git 源 e2e——本地 fixture file:// 克隆（白名单扩 file:// 属前提修正，
    /// 已登记 #107：clone 不执行任何代码，安全面与 https 同构）。
    #[test]
    fn t3_install_git_local_fixture() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let repo = git_fixture(dir.path());
        let src = format!("git:file://{}", repo.display());
        let rep = install_from(&paths, &src, 42).expect("git 安装");
        assert_eq!(rep.name, "git-skill");
        assert_eq!(rep.kind, "git");
        assert!(rep.dest.join("SKILL.md").is_file());
        assert!(rep.dest.join("sub/b.txt").is_file());
        assert_eq!(registry_load(&paths).expect("registry")[0]["kind"], "git");
        // 重装同名 ⇒ 不覆写拒。
        assert!(install_from(&paths, &src, 43).is_err());
    }

    /// TC-D2-3：npm 源 e2e——假 npm 脚本（fixture 根**烤进脚本**，不动进程 env）+
    /// 真 tar 解包；验证 pack→tgz→package/SKILL.md 全链。
    #[test]
    fn t3_install_npm_fake_pack() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let pkgroot = dir.path().join("npmroot/package");
        std::fs::create_dir_all(&pkgroot).expect("建 package");
        std::fs::write(pkgroot.join("SKILL.md"), "---\nname: n\n---\n# n\n").expect("写标记");
        let fakebin = dir.path().join("fakebin");
        std::fs::create_dir_all(&fakebin).expect("建 fakebin");
        let script = format!(
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 1.0.0-fake; exit 0; fi\n# 用法：npm pack <pkg> --pack-destination <dir>\ndest=\"\"\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = \"--pack-destination\" ]; then dest=\"$2\"; shift 2; else shift; fi\ndone\ntar -czf \"$dest/fake-1.0.0.tgz\" -C {} package\n",
            dir.path().join("npmroot").display()
        );
        let npm = fakebin.join("npm");
        std::fs::write(&npm, script).expect("写假 npm");
        #[allow(clippy::permissions_set_readonly_false)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&npm, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        }
        let rep = install_npm_with(
            &paths,
            "npm:fake-pkg",
            "fake-pkg",
            &npm.display().to_string(),
            7,
        )
        .expect("npm 安装");
        assert_eq!(rep.name, "fake-pkg");
        assert_eq!(rep.kind, "npm");
        assert!(rep.dest.join("SKILL.md").is_file());
        assert_eq!(registry_load(&paths).expect("registry")[0]["kind"], "npm");
    }

    /// TC-D2-3：npm 包缺 SKILL.md——诚实拒（npm 面同样走技能标记口径）。
    #[test]
    fn t3_install_npm_missing_marker() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let pkgroot = dir.path().join("npmroot/package");
        std::fs::create_dir_all(&pkgroot).expect("建 package");
        std::fs::write(pkgroot.join("README.md"), "no skill here").expect("写干扰");
        let fakebin = dir.path().join("fakebin");
        std::fs::create_dir_all(&fakebin).expect("建 fakebin");
        let script = format!(
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 1.0.0-fake; exit 0; fi\ndest=\"\"\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = \"--pack-destination\" ]; then dest=\"$2\"; shift 2; else shift; fi\ndone\ntar -czf \"$dest/fake-1.0.0.tgz\" -C {} package\n",
            dir.path().join("npmroot").display()
        );
        let npm = fakebin.join("npm");
        std::fs::write(&npm, script).expect("写假 npm");
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&npm, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        }
        assert!(
            install_npm_with(
                &paths,
                "npm:fake-pkg",
                "fake-pkg",
                &npm.display().to_string(),
                7
            )
            .is_err()
        );
        assert!(registry_load(&paths).expect("registry").is_empty());
    }

    /// TC-D2-4：update --skills 重拉（覆盖式）——fixture 改动落到已装技能 + registry upsert 不重复。
    #[test]
    fn t3_update_skills_roundtrip() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let fixture = dir.path().join("my-skill");
        std::fs::create_dir_all(&fixture).expect("建 fixture");
        std::fs::write(fixture.join("SKILL.md"), "v1").expect("v1");
        install_path(&paths, &format!("path:{}", fixture.display()), 1).expect("装");
        // 空 registry 外的情况：改 fixture 再 update。
        std::fs::write(fixture.join("SKILL.md"), "v2").expect("v2");
        let lines = update_skills(&paths, 2).expect("update");
        assert!(
            lines.iter().any(|l| l.starts_with("✔ my-skill")),
            "{lines:?}"
        );
        let dest = skills_root(&paths).join("my-skill/SKILL.md");
        assert_eq!(std::fs::read_to_string(dest).expect("读已装"), "v2");
        assert_eq!(
            registry_load(&paths).expect("registry").len(),
            1,
            "upsert 不重复"
        );
    }

    /// #108-T8 波7：update 循环坏条目臂——缺 name/kind/source 跳过 + 坏源 parse Err 落 ✘。
    #[test]
    fn t8_update_registry_bad_entries() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let reg = r#"[{"name":"缺段者"},{"name":"坏源","kind":"path","source":"foo:bar"}]"#;
        std::fs::create_dir_all(registry_path(&paths).parent().expect("父目录"))
            .expect("建 registry 目录");
        std::fs::write(registry_path(&paths), reg).expect("写坏 registry");
        let lines = update_skills(&paths, 1).expect("update 本身不炸");
        assert!(
            lines.iter().any(|l| l.contains("缺 name/kind/source")),
            "{lines:?}"
        );
        assert!(lines.iter().any(|l| l.starts_with("✘ 坏源")), "{lines:?}");
    }

    /// #108-T8 波15：registry 名空段校验臂 + models_summary providers 缺失臂。
    #[test]
    fn t8_name_empty_seg_and_models_no_providers() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        // npm @ 形空 scope ⇒ parse_source 内 check_npm_name fail-fast（无需真 npm）。
        let reg = r#"[{"name":"n","kind":"npm","source":"npm:@/name"}]"#;
        std::fs::create_dir_all(registry_path(&paths).parent().expect("父目录")).expect("建目录");
        std::fs::write(registry_path(&paths), reg).expect("写 registry");
        let lines = update_skills(&paths, 1).expect("update 不炸");
        assert!(lines.iter().any(|l| l.contains("存在空段")), "{lines:?}");
        // providers 段缺失 ⇒ models_summary 诚实行（models.json 存在但无 providers 段）。
        std::fs::write(paths.root().join("models.json"), r#"{"foo":1}"#).expect("写 models");
        let out = models_summary(&paths).expect("summary 不炸");
        assert!(out.contains("providers 段缺失"), "{out}");
    }

    /// #108-T8 波14：update Git/npm 源失败臂（clone 失败/pack 失败 ⇒ ✘ 行带对端 stderr）。
    #[test]
    fn t8_update_git_and_npm_failure_lines() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let reg = r#"[
            {"name":"g","kind":"git","source":"git:https://invalid.invalid/x.git"},
            {"name":"n","kind":"npm","source":"npm:zzz-nonexistent-pkg-xyz-99"}
        ]"#;
        std::fs::create_dir_all(registry_path(&paths).parent().expect("父目录"))
            .expect("建 registry 目录");
        std::fs::write(registry_path(&paths), reg).expect("写 registry");
        let lines = update_skills(&paths, 1).expect("update 本身不炸");
        assert!(
            lines.iter().any(|l| l.contains("git clone 失败")),
            "{lines:?}"
        );
        assert!(
            lines.iter().any(|l| l.contains("npm pack 失败")),
            "{lines:?}"
        );
    }

    /// #108-T8 波14：npm pack 产出坏 tgz ⇒ tar 解包失败臂。
    #[test]
    fn t8_npm_corrupt_tar() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let fakebin = dir.path().join("fakebin");
        std::fs::create_dir_all(&fakebin).expect("建 fakebin");
        let script = "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 1.0.0-fake; exit 0; fi\ndest=\"\"\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = \"--pack-destination\" ]; then dest=\"$2\"; shift 2; else shift; fi\ndone\nprintf 'not-a-gzip' > \"$dest/fake-1.0.0.tgz\"\n";
        let npm = fakebin.join("npm");
        std::fs::write(&npm, script).expect("写假 npm");
        #[allow(clippy::permissions_set_readonly_false)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&npm, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        }
        let e = install_npm_with(
            &paths,
            "npm:fake-pkg",
            "fake-pkg",
            &npm.display().to_string(),
            7,
        )
        .expect_err("坏 tgz 必拒");
        assert!(format!("{e}").contains("tar 解包失败"), "{e}");
    }

    /// TC-D2-4/5：models 诚实回显（不覆写语义）+ 二进制缺失探测 + update 空 registry。
    #[test]
    fn t3_models_echo_and_probe() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        // 空 registry 诚实行。
        let lines = update_skills(&paths, 1).expect("空 registry");
        assert!(lines[0].contains("registry 为空"));
        // models 缺失拒。
        assert!(models_summary(&paths).is_err());
        std::fs::create_dir_all(dir.path().join("soxbot")).expect("建根");
        std::fs::write(
            paths.root().join("models.json"),
            r#"{"providers":{"jingyuan":{"api":"openai-completions","models":{"glm-5.3":{"name":"GLM-5.3"}}}}}"#,
        )
        .expect("写 models");
        let s = models_summary(&paths).expect("回显");
        assert!(
            s.contains("不覆写") && s.contains("jingyuan") && s.contains("glm-5.3"),
            "{s}"
        );
        // 探测：不存在的二进制诚实拒。
        assert!(probe_bin("soxbot-nonexistent-cmd-xyz").is_err());
    }
}
