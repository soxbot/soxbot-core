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

/// 递归拷贝目录（返回文件数）。
///
/// **拒绝符号链接**：`std::fs::copy` 会**跟随**链接，若技能包内含
/// `SKILL.md -> /etc/passwd` 形态的条目，链接目标的内容会被当作技能正文拷进
/// `official/`（进而进 system prompt）。技能包按约定只含普通文件与目录，
/// 故遇链接、设备、FIFO、socket 一律 fail-closed 报错——不猜、不"按文件拷"。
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
        } else if ty.is_file() {
            std::fs::copy(entry.path(), &to).map_err(|e| {
                RuntimeError::config(ConfigKind::CopyFailed {
                    path: format!("{:?}", entry.path()),
                    source: e.to_string(),
                })
            })?;
            files += 1;
        } else {
            // 符号链接 / FIFO / socket / 设备：技能包内不应存在（见函数注释）。
            return Err(RuntimeError::config(ConfigKind::UnsupportedEntryType {
                path: entry.path().display().to_string(),
                kind: if ty.is_symlink() {
                    "symlink".to_string()
                } else {
                    "special file".to_string()
                },
            }));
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

/// 生产传输面：官方技能拉取的唯一网络入口（复用 core 的唯一传输点）。
///
/// 签名与 [`update_official_skills`] 的 `fetch` 参数一致，便于测试注入假数据。
///
/// # Errors
/// 传输失败 / 非 2xx / 体超限 ⇒ `Err(原样 reason)`。
pub fn official_fetch(
    url: &str,
    headers: &[(&str, String)],
    timeout_secs: u64,
    max_bytes: u64,
) -> Result<Vec<u8>, String> {
    soxbot_core::provider::sync::http_get_bytes(url, headers, timeout_secs, max_bytes)
}

/// 生产环境读取面（`SOXBOT_SKILLS_REPO` / `SOXBOT_SKILLS_REF`）。
#[must_use]
pub fn official_env(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

/// 建目录（统一 `DirCreateFailed` 的构造——本模块多处需要，收敛为一个点）。
fn ensure_dir(dir: &Path) -> Result<(), RuntimeError> {
    std::fs::create_dir_all(dir).map_err(|e| {
        RuntimeError::config(ConfigKind::DirCreateFailed {
            path: dir.display().to_string(),
            source: e.to_string(),
        })
    })
}

/// 写官方层元数据（统一 `DirCreateFailed` 构造 ⇒ 可单独测失败路径）。
fn persist_official_meta(
    skills_root: &Path,
    sha: &str,
    repo: &str,
    now: u64,
    count: u64,
) -> Result<(), RuntimeError> {
    soxbot_core::prompt::official_write_meta(
        skills_root,
        &soxbot_core::prompt::OfficialMeta {
            sha: sha.to_string(),
            repo: repo.to_string(),
            // n3：时钟不可信（早于 2020-01-01 ⇒ 疑似回拨/出厂时间）时不落该字段。
            updated_at: (now >= soxbot_core::prompt::MIN_PLAUSIBLE_EPOCH_SECS).then_some(now),
            skills: count,
        },
    )
    .map_err(|reason| {
        RuntimeError::config(ConfigKind::DirCreateFailed {
            path: soxbot_core::prompt::official_meta_path(skills_root)
                .display()
                .to_string(),
            source: reason,
        })
    })
}

/// 解包 tar.gz（统一 `StartTarFailed` 构造 + 二进制名可注入 ⇒ 可测"tar 不存在"）。
fn run_tar_with(bin: &str, tgz: &Path, dest: &Path) -> Result<std::process::Output, RuntimeError> {
    std::process::Command::new(bin)
        .arg("-xzf")
        .arg(tgz)
        .arg("-C")
        .arg(dest)
        .output()
        .map_err(|e| {
            RuntimeError::config(ConfigKind::StartTarFailed {
                source: e.to_string(),
            })
        })
}

/// 生产口径：用 PATH 里的 `tar`。
fn run_tar(tgz: &Path, dest: &Path) -> Result<std::process::Output, RuntimeError> {
    run_tar_with("tar", tgz, dest)
}

/// 列出归档内条目名（`tar -tzf`，**不解包**）。
///
/// 先列后解：条目名可在写任何字节之前被判定。`-tzf` 的输出是每行一个条目名
/// （归档内带 `\n` 的文件名会被 tar 转义，故按行解析对本用途足够）。
fn tar_list_entries(tgz: &Path) -> Result<Vec<String>, RuntimeError> {
    let out = std::process::Command::new("tar")
        .arg("-tzf")
        .arg(tgz)
        .output()
        .map_err(|e| {
            RuntimeError::config(ConfigKind::StartTarFailed {
                source: e.to_string(),
            })
        })?;
    if !out.status.success() {
        return Err(RuntimeError::config(ConfigKind::OfficialUnpackFailed {
            source: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        }));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim_end_matches('/').to_string())
        .filter(|l| !l.is_empty())
        .collect())
}

/// 判定归档条目名是否安全（**fail-closed**：不认识就当不安全）。
///
/// 拒：绝对路径（`/x`、`C:\x`）、任一路径段为 `..`、空名。
/// 这两类逃逸靠 tar 自身实现的口径并不可靠（GNU tar 拒 `..`、bsdtar 报错退出，
/// 但两者对绝对路径的处理不同，且都可能随版本变化），故在调用侧自己判一遍：
/// 归档内容的形状由生产者决定，不该把安全边界寄托在解包器的默认行为上。
fn check_tar_entry_names(entries: &[String]) -> Result<(), RuntimeError> {
    for name in entries {
        let unsafe_reason = if name.starts_with('/')
            || name.starts_with('\\')
            || (name.len() > 1 && name.as_bytes()[1] == b':')
        {
            Some("absolute")
        } else if name.split(['/', '\\']).any(|seg| seg == "..") {
            Some("parent-dir")
        } else {
            None
        };
        if let Some(kind) = unsafe_reason {
            return Err(RuntimeError::config(ConfigKind::UnsupportedEntryType {
                path: name.clone(),
                kind: kind.to_string(),
            }));
        }
    }
    Ok(())
}

/// 写文件（统一 `DirCreateFailed` 构造——同 [`ensure_dir`] 的收敛口径）。
fn write_file(path: &Path, bytes: &[u8]) -> Result<(), RuntimeError> {
    std::fs::write(path, bytes).map_err(|e| {
        RuntimeError::config(ConfigKind::DirCreateFailed {
            path: path.display().to_string(),
            source: e.to_string(),
        })
    })
}

/// 读目录条目（统一 `WalkDirFailed` 构造）。
fn read_dir_entries(dir: &Path) -> Result<Vec<std::path::PathBuf>, RuntimeError> {
    let rd = std::fs::read_dir(dir).map_err(|e| {
        RuntimeError::config(ConfigKind::WalkDirFailed {
            dir: dir.display().to_string(),
            source: e.to_string(),
        })
    })?;
    Ok(rd.flatten().map(|e| e.path()).collect())
}

/// `update skills`（S5，D8=B）：拉官方技能到 `<soxbot 根>/skills/official/`。
///
/// # 与 [`update_skills`] 的分工（**两个函数，语义不同**）
///
/// - [`update_skills`]：按 `.registry.json` 逐条重拉**用户自己装的**技能；
/// - 本函数：拉**官方仓库**到 `official/`，**不碰 registry**（官方层归 `.official.json`）。
///
/// 分开的理由是**可观察行为不同**：registry 空是合法状态（回一行「registry 为空」），
/// 而官方层空则要真去下载。合并会让「空 registry」从"合法空"变成"要联网"，语义漂移。
///
/// # 参数
///
/// - `fetch`：注入的传输面（生产 = [`crate::official::http_fetch`]，测试 = 假数据）；
/// - `env`：注入的环境读取面（`SOXBOT_SKILLS_REPO` / `SOXBOT_SKILLS_REF` 覆盖）。
///
/// # Errors
/// 只有**结构性**失败（解包后的 `skills/` 子树找不到、目录建不出来）才 `Err`；
/// 网络失败按「未安装 / 拉取失败」如实入报告行（一行告警，不 panic）。
pub fn update_official_skills(
    paths: &RuntimePaths,
    now: u64,
    fetch: impl Fn(&str, &[(&str, String)], u64, u64) -> Result<Vec<u8>, String>,
    env: impl Fn(&str) -> Option<String>,
) -> Result<Vec<String>, RuntimeError> {
    let repo = soxbot_core::prompt::official_repo(&env);
    let git_ref = soxbot_core::prompt::official_git_ref(&env);
    let skills_root = skills_root(paths);

    // ① 取 sha（40 字节；`Accept: application/vnd.github.sha` 免 JSON 包装）。
    let sha = fetch(
        &soxbot_core::prompt::official_sha_url(&repo, &git_ref),
        &[("Accept", "application/vnd.github.sha".to_string())],
        soxbot_core::prompt::OFFICIAL_SHA_TIMEOUT_SECS,
        4096,
    )
    .and_then(|b| String::from_utf8(b).map_err(|e| format!("sha response not utf-8: {e}")))
    .and_then(|s| soxbot_core::prompt::official_parse_sha(&s));
    let sha = match sha {
        Ok(s) => s,
        Err(reason) => {
            // 网络不可用：**区分**「从未装过」（必须显式告警，否则用户以为有官方技能）
            // 与「已装过」（只是这次没更新，一行提示即可，已装条目仍可用）。
            let had = soxbot_core::prompt::official_count_entries(&skills_root) > 0;
            let key = if had {
                soxbot_core::i18n::Key::RtInstOfficialFetchFailed
            } else {
                soxbot_core::i18n::Key::RtInstOfficialUnavailable
            };
            return Ok(vec![crate::error::doc_fixed_zh(key, &[&reason])]);
        }
    };

    // ② 已是最新？（`SOXBOT_SKILLS_REF` 指向固定 sha 时同理——比对的是解析后的 sha）。
    let prev = soxbot_core::prompt::official_read_meta(&skills_root);
    if let Some(p) = &prev
        && p.sha == sha
    {
        let n = soxbot_core::prompt::official_count_entries(&skills_root);
        return Ok(vec![crate::error::doc_fixed_zh(
            soxbot_core::i18n::Key::RtInstOfficialUpToDate,
            &[&n.to_string(), &sha],
        )]);
    }

    // ③ 取归档（按 sha 固定内容）→ 解包 → 找 `<顶层>/skills/`。
    let tarball = fetch(
        &soxbot_core::prompt::official_tarball_url(&repo, &sha),
        &[],
        soxbot_core::prompt::OFFICIAL_TARBALL_TIMEOUT_SECS,
        soxbot_core::prompt::OFFICIAL_MAX_BYTES,
    )
    .map_err(|reason| {
        RuntimeError::config(ConfigKind::OfficialFetchFailed {
            url: soxbot_core::prompt::official_tarball_url(&repo, &sha),
            source: reason,
        })
    })?;

    let tmp = fresh_tmp("official-{}-{}");
    let _ = std::fs::remove_dir_all(&tmp);
    ensure_dir(&tmp)?;
    let tgz = tmp.join("official.tar.gz");
    write_file(&tgz, &tarball)?;
    // **解包前**先列条目：绝对路径 / `..` 段一律 fail-closed，不写任何字节出去。
    check_tar_entry_names(&tar_list_entries(&tgz)?)?;
    let extract = tmp.join("x");
    ensure_dir(&extract)?;
    let unpacked = run_tar(&tgz, &extract)?;
    if !unpacked.status.success() {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(RuntimeError::config(ConfigKind::OfficialUnpackFailed {
            source: String::from_utf8_lossy(&unpacked.stderr).trim().to_string(),
        }));
    }

    // 归档顶层恒为单目录（实测 `skills-<sha>/`）⇒ 取它下面的 `skills/`。
    let inner = read_dir_entries(&extract)?
        .into_iter()
        .find(|p| p.is_dir())
        .ok_or_else(|| {
            RuntimeError::config(ConfigKind::OfficialLayoutUnexpected {
                root: extract.display().to_string(),
            })
        })?;
    let src = inner.join(soxbot_core::prompt::OFFICIAL_ARCHIVE_SUBDIR);
    if !src.is_dir() {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(RuntimeError::config(ConfigKind::OfficialLayoutUnexpected {
            root: inner.display().to_string(),
        }));
    }

    // ④ 覆盖官方层（**只替换 official/**；平铺 `user/` 与 `.registry.json` 不动）。
    let dest = soxbot_core::prompt::official_dir(&skills_root);
    if dest.exists() {
        std::fs::remove_dir_all(&dest).map_err(|e| {
            RuntimeError::config(ConfigKind::CleanupOldVersionFailed {
                dest: dest.display().to_string(),
                source: e.to_string(),
            })
        })?;
    }
    ensure_dir(&dest)?;
    // 逐条拷（每条必须含 SKILL.md 才算技能；其余文件照拷，支持技能带附件）。
    //
    // 拷贝失败时**清掉 dest**：`official/` 是"整体替换"语义的一层，留下半成品会让
    // 用户看到一部分技能、且 `.official.json` 没写（下次仍判"有更新"）——
    // 半成品比空目录更难诊断。整层原子替换（先拷临时目录再换名）是更大的改动，
    // 当前只在失败时回滚，不改变成功路径。
    let mut files = 0u64;
    let mut count = 0u64;
    for sub in read_dir_entries(&src)? {
        let id = sub
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if id.starts_with('.') {
            continue;
        }
        if !sub.is_dir() || !sub.join(soxbot_core::prompt::SKILL_FILE).is_file() {
            continue;
        }
        match copy_dir(&sub, &dest.join(&id)) {
            Ok(n) => {
                files += n;
                count += 1;
            }
            Err(e) => {
                let _ = std::fs::remove_dir_all(&dest);
                let _ = std::fs::remove_dir_all(&tmp);
                return Err(e);
            }
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);

    if count == 0 {
        return Ok(vec![crate::error::doc_fixed_zh(
            soxbot_core::i18n::Key::RtInstOfficialNoEntry,
            &[],
        )]);
    }

    // ⑤ 写元数据（`.official.json` 是**唯一**更新判据）。
    persist_official_meta(&skills_root, &sha, &repo, now, count)?;

    Ok(vec![crate::error::doc_fixed_zh(
        soxbot_core::i18n::Key::RtInstOfficialUpdated,
        &[&count.to_string(), &sha],
    )])
}

/// S7 启动检查的三态结果——**关键**：`None` 无法区分「无更新」与「网络失败」，
/// 而 S7 验收要求「离线时有一行告警」。故显式区分三态：
/// - `Update { from, to }`：有更新（`from` 本地 sha / `to` 远端 sha）；
/// - `UpToDate`：有本地记录且远端 sha 相同（静默，不打扰）；
/// - `Offline`：取远端 sha 失败（网络/超时/解析）——调用方据此回一行告警；
/// - `NotInstalled`：无本地记录（从未装过）——**静默**：这不是"有更新"，是该先装一次。
///
/// 只查、不写（调用方不得据此改文件，应用更新只走 [`update_official_skills`]）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OfficialCheck {
    /// 有更新（本地 sha, 远端 sha）。
    Update {
        /// 本地 `.official.json` 记录的 sha。
        from: String,
        /// 远端当前 sha。
        to: String,
    },
    /// 已有本地记录且与远端一致（静默）。
    UpToDate,
    /// 取远端 sha 失败（网络/超时/解析）；回一行告警。
    Offline,
    /// 无本地记录，从未装过（静默：不算"有更新"）。
    NotInstalled,
}

/// 只查更新的**三态原语**（S7 启动后台检查 + 测试用）。
///
/// 与 [`check_official_update`] 的差别：**区分 `Offline` 与 `UpToDate`**（后者 `None` 兼容两义）。
/// 网络层失败在这里被显式建模为 `Offline`，而不是被折叠成 `None`——否则调用方无法分辨
/// 「已是最新」与「连不上」，S7 的"离线一行告警"就兑现不了。
#[must_use]
pub fn check_official_update_status(
    paths: &RuntimePaths,
    fetch: impl Fn(&str, &[(&str, String)], u64, u64) -> Result<Vec<u8>, String>,
    env: impl Fn(&str) -> Option<String>,
) -> OfficialCheck {
    let skills_root = skills_root(paths);
    // 无本地记录（从未装过）⇒ NotInstalled（静默）。
    let Some(prev) = soxbot_core::prompt::official_read_meta(&skills_root) else {
        return OfficialCheck::NotInstalled;
    };
    let repo = soxbot_core::prompt::official_repo(&env);
    let git_ref = soxbot_core::prompt::official_git_ref(&env);
    let remote = fetch(
        &soxbot_core::prompt::official_sha_url(&repo, &git_ref),
        &[("Accept", "application/vnd.github.sha".to_string())],
        soxbot_core::prompt::OFFICIAL_SHA_TIMEOUT_SECS,
        4096,
    )
    .ok()
    .and_then(|b| String::from_utf8(b).ok())
    .and_then(|s| soxbot_core::prompt::official_parse_sha(&s).ok());
    match remote {
        None => OfficialCheck::Offline,
        Some(remote) if remote == prev.sha => OfficialCheck::UpToDate,
        Some(remote) => OfficialCheck::Update {
            from: prev.sha,
            to: remote,
        },
    }
}

/// 只查更新、**不写任何文件**（`Option` 兼容包装；S7 用 [`check_official_update_status`]）。
///
/// 返回 `Some((本地 sha, 远端 sha))` = 有更新；`None` = 无更新 / 无本地记录 / 网络失败。
/// **调用方不得据此改文件**——应用更新只走 [`update_official_skills`]。
#[must_use]
pub fn check_official_update(
    paths: &RuntimePaths,
    fetch: impl Fn(&str, &[(&str, String)], u64, u64) -> Result<Vec<u8>, String>,
    env: impl Fn(&str) -> Option<String>,
) -> Option<(String, String)> {
    match check_official_update_status(paths, fetch, env) {
        OfficialCheck::Update { from, to } => Some((from, to)),
        OfficialCheck::UpToDate | OfficialCheck::Offline | OfficialCheck::NotInstalled => None,
    }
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

    /// S5：构造一个 `<top>/skills/<id>/SKILL.md` 形态的 tar.gz（离线夹具）。
    fn make_official_tgz(top: &str, ids: &[&str]) -> Vec<u8> {
        let dir = tempfile::tempdir().expect("tmpdir");
        let root = dir.path().join(top);
        let skills = root.join("skills");
        std::fs::create_dir_all(&skills).expect("建 skills");
        std::fs::write(root.join("README.md"), "# official\n").expect("写 README");
        for id in ids {
            let d = skills.join(id);
            std::fs::create_dir_all(&d).expect("建技能目录");
            std::fs::write(
                d.join("SKILL.md"),
                format!("---\nname: {id}\n---\n# {id}\n"),
            )
            .expect("写 SKILL.md");
        }
        let out = dir.path().join("a.tar.gz");
        let st = std::process::Command::new("tar")
            .arg("-czf")
            .arg(&out)
            .arg("-C")
            .arg(dir.path())
            .arg(top)
            .status()
            .expect("tar");
        assert!(st.success(), "tar 打包成功");
        std::fs::read(&out).expect("读 tgz")
    }

    /// 构造一个把任意条目塞进 `skills/<top>/skills/` 的 tar.gz（离线夹具）。
    ///
    /// 用**真实 symlink** 打包（`tar` 保留链接类型），不靠 Python——测试不引入新依赖。
    /// `rel` 是要额外塞进去的**相对**路径（如 `x/passwd`）。
    fn make_official_tgz_with_symlink(top: &str, id: &str, rel: &str, target: &str) -> Vec<u8> {
        let dir = tempfile::tempdir().expect("tmpdir");
        let skills = dir.path().join(top).join("skills");
        let d = skills.join(id);
        std::fs::create_dir_all(&d).expect("建技能目录");
        std::fs::write(d.join("SKILL.md"), format!("---\nname: {id}\n---\n")).expect("写");
        let link_path = d.join(rel);
        if let Some(parent) = link_path.parent() {
            std::fs::create_dir_all(parent).expect("建链接父目录");
        }
        std::os::unix::fs::symlink(target, &link_path).expect("建符号链接");
        let out = dir.path().join("a.tar.gz");
        let st = std::process::Command::new("tar")
            .arg("-czf")
            .arg(&out)
            .arg("-C")
            .arg(dir.path())
            .arg(top)
            .status()
            .expect("tar");
        assert!(st.success(), "tar 打包成功");
        std::fs::read(&out).expect("读 tgz")
    }

    /// m1：**包内符号链接** ⇒ 拒绝（不把链接目标内容当技能正文拷进 official/）。
    ///
    /// 这是评审 m1 的核心面：`std::fs::copy` 会跟随链接，若放行，
    /// `~/.soxbot/skills/official/<id>/passwd` 就是 `/etc/passwd` 的副本，
    /// 并可经 `/skill` 工具进入 system prompt。
    #[test]
    fn m1_symlink_entry_is_rejected() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let tgz = make_official_tgz_with_symlink("skills-abc1234", "alpha", "passwd", "/etc/passwd");
        let e = update_official_skills(
            &paths,
            1,
            move |url, _h, _t, _m| {
                if url.contains("/commits/") {
                    Ok(b"abc1234\n".to_vec())
                } else {
                    Ok(tgz.clone())
                }
            },
            |_| None,
        )
        .expect_err("含符号链接的包必拒");
        let msg = format!("{e}");
        assert!(msg.contains("symlink"), "错误须点名链接类型：{msg}");
        // 且**没有**任何内容被落下（失败不写半成品）。
        assert!(
            !soxbot_core::prompt::official_dir(&skills_root(&paths)).exists()
                || soxbot_core::prompt::official_count_entries(&skills_root(&paths)) == 0,
            "失败不得留下已落盘条目"
        );
    }

    /// m1：归档条目含 `..` 段 ⇒ **解包前**就拒（不依赖 tar 自身对 `..` 的口径）。
    #[test]
    fn m1_parent_dir_entry_is_rejected_by_name_check() {
        assert!(check_tar_entry_names(&["skills-abc/../../escape.txt".to_string()]).is_err());
        assert!(check_tar_entry_names(&["skills-abc/skills/x/SKILL.md".to_string()]).is_ok());
        // 绝对路径同样拒（`/x`、`C:\x`）。
        assert!(check_tar_entry_names(&["/etc/passwd".to_string()]).is_err());
        assert!(check_tar_entry_names(&["C:\\Windows\\x".to_string()]).is_err());
        // 名字里含 `..` 但不作为独立段的**不**误伤（`a..b` 是合法文件名）。
        assert!(check_tar_entry_names(&["skills-abc/a..b.md".to_string()]).is_ok());
    }

    /// m1：真实归档里带 `..` 的条目 ⇒ `update_official_skills` 返回点名错误的 fail-closed。
    #[test]
    fn m1_parent_dir_archive_fails_closed_end_to_end() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        // 用 `tar -s` 造一条带 `..` 的条目名（`-s` 在 bsdtar 与 GNU tar 上都支持，
        // `--transform` 是 GNU 专有，macOS 的 bsdtar 会直接拒绝）。
        let tgz = {
            let d = tempfile::tempdir().expect("tmpdir");
            let skills = d.path().join("skills-abc1234").join("skills");
            std::fs::create_dir_all(skills.join("alpha")).expect("建");
            std::fs::write(skills.join("alpha").join("SKILL.md"), "---\nname: alpha\n---\n")
                .expect("写");
            let out = d.path().join("a.tar.gz");
            let st = std::process::Command::new("tar")
                .arg("-czf")
                .arg(&out)
                .arg("-s")
                .arg("|^skills-abc1234/skills/alpha/SKILL.md|skills-abc1234/../escape.txt|")
                .arg("-C")
                .arg(d.path())
                .arg("skills-abc1234")
                .status()
                .expect("tar");
            assert!(st.success(), "tar 打包成功");
            std::fs::read(&out).expect("读")
        };
        let e = update_official_skills(
            &paths,
            1,
            move |url, _h, _t, _m| {
                if url.contains("/commits/") {
                    Ok(b"abc1234\n".to_vec())
                } else {
                    Ok(tgz.clone())
                }
            },
            |_| None,
        )
        .expect_err("含 .. 条目的包必拒");
        let msg = format!("{e}");
        assert!(msg.contains("parent-dir"), "错误须点名原因：{msg}");
    }

    /// S5：拉取成功——`official/<id>/SKILL.md` 落盘 + `.official.json` 记 sha 与条目数。
    #[test]
    fn s5_update_official_skills_installs_and_writes_meta() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let tgz = make_official_tgz("skills-abc1234", &["alpha", "beta"]);
        let sha = "abc1234".to_string();
        let tgz2 = tgz.clone();
        let sha2 = sha.clone();
        let lines = update_official_skills(
            &paths,
            1_700_000_000,
            move |url, _h, _t, _m| {
                if url.contains("/commits/") {
                    Ok(format!("{sha2}\n").into_bytes())
                } else {
                    Ok(tgz2.clone())
                }
            },
            |_| None,
        )
        .expect("拉取");
        assert!(lines[0].contains("官方技能已更新"), "{lines:?}");
        let off = soxbot_core::prompt::official_dir(&skills_root(&paths));
        assert!(off.join("alpha").join("SKILL.md").is_file(), "alpha 落盘");
        assert!(off.join("beta").join("SKILL.md").is_file(), "beta 落盘");
        let meta = soxbot_core::prompt::official_read_meta(&skills_root(&paths)).expect("元数据");
        assert_eq!(meta.sha, sha);
        assert_eq!(meta.skills, 2);
        assert_eq!(meta.updated_at, Some(1_700_000_000));
        // registry 不被官方拉取污染（两个函数语义分离）。
        assert!(registry_load(&paths).expect("registry").is_empty());
    }

    /// S5：同 sha 再拉 ⇒ 走「已是最新」分支，**不重写文件**。
    #[test]
    fn s5_second_run_with_same_sha_is_up_to_date() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let tgz = make_official_tgz("skills-abc1234", &["alpha"]);
        let sha = "abc1234".to_string();
        let called_tarball = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let tgz2 = tgz.clone();
        let sha2 = sha.clone();
        let _ = update_official_skills(
            &paths,
            1,
            {
                let tgz3 = tgz2.clone();
                let sha3 = sha2.clone();
                move |url, _h, _t, _m| {
                    if url.contains("/commits/") {
                        Ok(format!("{sha3}\n").into_bytes())
                    } else {
                        Ok(tgz3.clone())
                    }
                }
            },
            |_| None,
        )
        .expect("首次");
        // 第二次：同 sha ⇒ 不应下载 tarball。
        let lines = update_official_skills(
            &paths,
            2,
            {
                let sha4 = sha.clone();
                let flag = called_tarball.clone();
                move |url, _h, _t, _m| {
                    if url.contains("/commits/") {
                        Ok(format!("{sha4}\n").into_bytes())
                    } else {
                        flag.store(true, std::sync::atomic::Ordering::Relaxed);
                        Ok(Vec::new())
                    }
                }
            },
            |_| None,
        )
        .expect("二次");
        assert!(lines[0].contains("已是最新"), "{lines:?}");
        assert!(
            !called_tarball.load(std::sync::atomic::Ordering::Relaxed),
            "已是最新不得再下载归档"
        );
    }

    /// S5：网络失败——**不 panic**，给一行明确告警；官方层保持不变。
    #[test]
    fn s5_network_failure_is_one_line_not_panic() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let lines = update_official_skills(
            &paths,
            1,
            |_u, _h, _t, _m| Err("connection refused".to_string()),
            |_| None,
        )
        .expect("不得 panic");
        assert!(lines.len() == 1, "只一行：{lines:?}");
        assert!(
            lines[0].contains("未安装"),
            "**从未装过**时必须明说未安装：{lines:?}"
        );
    }

    /// S5：**已装过**但本次网络失败 ⇒ 措辞必须是「检查失败、已装仍可用」，
    /// **不得**再说「未安装」（否则用户以为技能没了）。
    #[test]
    fn s5_network_failure_after_install_says_still_usable() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let tgz = make_official_tgz("skills-abc1234", &["alpha"]);
        let _ = update_official_skills(
            &paths,
            1,
            move |url, _h, _t, _m| {
                if url.contains("/commits/") {
                    Ok(b"abc1234\n".to_vec())
                } else {
                    Ok(tgz.clone())
                }
            },
            |_| None,
        )
        .expect("先装好");
        let lines = update_official_skills(
            &paths,
            2,
            |_u, _h, _t, _m| Err("network down".to_string()),
            |_| None,
        )
        .expect("不得 panic");
        assert!(lines.len() == 1, "只一行：{lines:?}");
        assert!(
            lines[0].contains("仍可用"),
            "已装过时必须说明仍可用：{lines:?}"
        );
        assert!(
            !lines[0].contains("未安装"),
            "已装过时**不得**说未安装：{lines:?}"
        );
    }

    /// S5：归档缺 `skills/` 子树 ⇒ 结构性失败（不是静默装成空）。
    #[test]
    fn s5_archive_without_skills_subtree_fails_closed() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        // 顶层目录里只有 README（没有 skills/）。
        let tgz = {
            let d = tempfile::tempdir().expect("tmpdir");
            let root = d.path().join("skills-abc1234");
            std::fs::create_dir_all(&root).expect("建顶层");
            std::fs::write(root.join("README.md"), "x").expect("写");
            let out = d.path().join("a.tar.gz");
            let st = std::process::Command::new("tar")
                .arg("-czf")
                .arg(&out)
                .arg("-C")
                .arg(d.path())
                .arg("skills-abc1234")
                .status()
                .expect("tar");
            assert!(st.success());
            std::fs::read(&out).expect("读")
        };
        let e = update_official_skills(
            &paths,
            1,
            move |url, _h, _t, _m| {
                if url.contains("/commits/") {
                    Ok(b"abc1234\n".to_vec())
                } else {
                    Ok(tgz.clone())
                }
            },
            |_| None,
        )
        .expect_err("缺 skills/ 必拒");
        assert!(format!("{e}").contains("布局"), "{e}");
    }

    /// S5：`SOXBOT_SKILLS_REPO` 覆盖——请求打到镜像仓库，元数据记镜像坐标。
    #[test]
    fn s5_env_repo_override_is_used_in_urls_and_meta() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let tgz = make_official_tgz("skills-abc1234", &["alpha"]);
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen2 = seen.clone();
        let lines = update_official_skills(
            &paths,
            1,
            {
                let tgz2 = tgz.clone();
                move |url, _h, _t, _m| {
                    seen2.lock().expect("锁").push(url.to_string());
                    if url.contains("/commits/") {
                        Ok(b"abc1234\n".to_vec())
                    } else {
                        Ok(tgz2.clone())
                    }
                }
            },
            |k| {
                if k == soxbot_core::prompt::OFFICIAL_REPO_ENV {
                    Some("me/mirror".to_string())
                } else {
                    None
                }
            },
        )
        .expect("拉取");
        assert!(!lines.is_empty());
        let urls = seen.lock().expect("锁").clone();
        assert!(
            urls.iter().all(|u| u.contains("me/mirror")),
            "全部请求走镜像：{urls:?}"
        );
        let meta = soxbot_core::prompt::official_read_meta(&skills_root(&paths)).expect("元数据");
        assert_eq!(meta.repo, "me/mirror");
    }

    /// S7：只查更新不改文件——远端 sha 不同 ⇒ `Some((旧,新))`，official/ 字节不变。
    #[test]
    fn s7_check_only_never_writes() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let tgz = make_official_tgz("skills-abc1234", &["alpha"]);
        let _ = update_official_skills(
            &paths,
            1,
            move |url, _h, _t, _m| {
                if url.contains("/commits/") {
                    Ok(b"abc1234\n".to_vec())
                } else {
                    Ok(tgz.clone())
                }
            },
            |_| None,
        )
        .expect("首次");
        let off = soxbot_core::prompt::official_dir(&skills_root(&paths));
        let before = std::fs::read(off.join("alpha").join("SKILL.md")).expect("读前");
        let got =
            check_official_update(&paths, |_u, _h, _t, _m| Ok(b"def5678\n".to_vec()), |_| None);
        assert_eq!(
            got,
            Some(("abc1234".to_string(), "def5678".to_string())),
            "应报告有更新"
        );
        let after = std::fs::read(off.join("alpha").join("SKILL.md")).expect("读后");
        assert_eq!(before, after, "只查更新不得改字节");
    }

    /// S7：从未装过 ⇒ `None`（不是"有更新"；避免启动时对空环境乱提示）。
    #[test]
    fn s7_check_without_local_meta_is_none() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        assert_eq!(
            check_official_update(&paths, |_u, _h, _t, _m| Ok(b"def5678\n".to_vec()), |_| None),
            None
        );
    }

    /// S7 核心：三态 `check_official_update_status` 必须把 `Offline` 与 `UpToDate` 分开。
    /// 存在理由：`Option` 包装把这两义都压成 `None`，S7 的"离线一行告警"就无从兑现。
    #[test]
    fn s7_status_distinguishes_offline_from_up_to_date() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        // 先装一次（写 .official.json，sha=abc1234）。
        let tgz = make_official_tgz("skills-abc1234", &["alpha"]);
        let _ = update_official_skills(
            &paths,
            1,
            move |url, _h, _t, _m| {
                if url.contains("/commits/") {
                    Ok(b"abc1234\n".to_vec())
                } else {
                    Ok(tgz.clone())
                }
            },
            |_| None,
        )
        .expect("首次装");

        // ① 网络失败 ⇒ Offline（不是 UpToDate）。
        assert_eq!(
            check_official_update_status(&paths, |_u, _h, _t, _m| Err("down".into()), |_| None),
            OfficialCheck::Offline
        );
        // ② 远端同 sha ⇒ UpToDate（静默）。
        assert_eq!(
            check_official_update_status(
                &paths,
                |_u, _h, _t, _m| Ok(b"abc1234\n".to_vec()),
                |_| None
            ),
            OfficialCheck::UpToDate
        );
        // ③ 远端新 sha ⇒ Update{from,to}。
        assert_eq!(
            check_official_update_status(
                &paths,
                |_u, _h, _t, _m| Ok(b"def5678\n".to_vec()),
                |_| None
            ),
            OfficialCheck::Update {
                from: "abc1234".to_string(),
                to: "def5678".to_string(),
            }
        );
    }

    /// S7：从未装过 ⇒ 三态原语返回 `NotInstalled`（静默，不是"离线"也非"有更新"）。
    #[test]
    fn s7_status_without_local_meta_is_not_installed() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        assert_eq!(
            check_official_update_status(
                &paths,
                |_u, _h, _t, _m| Ok(b"def5678\n".to_vec()),
                |_| None
            ),
            OfficialCheck::NotInstalled
        );
    }

    /// S7 契约：三态原语**只查不写**——查前后 `official/` 下字节完全不变。
    #[test]
    fn s7_status_reads_do_not_mutate_files() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let tgz = make_official_tgz("skills-abc1234", &["alpha"]);
        let _ = update_official_skills(
            &paths,
            1,
            move |url, _h, _t, _m| {
                if url.contains("/commits/") {
                    Ok(b"abc1234\n".to_vec())
                } else {
                    Ok(tgz.clone())
                }
            },
            |_| None,
        )
        .expect("首次装");
        let off = soxbot_core::prompt::official_dir(&skills_root(&paths));
        let before_skill = std::fs::read(off.join("alpha").join("SKILL.md")).expect("读前");
        let before_meta = std::fs::read(soxbot_core::prompt::official_meta_path(&skills_root(&paths)))
            .expect("读 meta 前");
        // 查一次"有更新"（最坏情形：最容易被误写成落盘）。
        let _ = check_official_update_status(
            &paths,
            |_u, _h, _t, _m| Ok(b"def5678\n".to_vec()),
            |_| None,
        );
        assert_eq!(
            std::fs::read(off.join("alpha").join("SKILL.md")).expect("读后"),
            before_skill,
            "查更新不得改技能字节"
        );
        assert_eq!(
            std::fs::read(soxbot_core::prompt::official_meta_path(&skills_root(&paths))).expect("读 meta 后"),
            before_meta,
            "查更新不得改元数据"
        );
    }

    /// S5：**归档下载**失败 ⇒ `OfficialFetchFailed`（sha 拿到了，tarball 挂了）。
    #[test]
    fn s5_tarball_fetch_failure_is_structured() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let e = update_official_skills(
            &paths,
            1,
            |url, _h, _t, _m| {
                if url.contains("/commits/") {
                    Ok(b"abc1234\n".to_vec())
                } else {
                    Err("HTTP 500".to_string())
                }
            },
            |_| None,
        )
        .expect_err("归档失败必拒");
        assert!(format!("{e}").contains("拉取官方技能失败"), "{e}");
    }

    /// S5：**归档不是 gzip** ⇒ `OfficialUnpackFailed`（不静默装成空）。
    #[test]
    fn s5_corrupt_tarball_is_unpack_failure() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let e = update_official_skills(
            &paths,
            1,
            |url, _h, _t, _m| {
                if url.contains("/commits/") {
                    Ok(b"abc1234\n".to_vec())
                } else {
                    Ok(b"not-a-gzip".to_vec())
                }
            },
            |_| None,
        )
        .expect_err("坏包必拒");
        assert!(format!("{e}").contains("解包失败"), "{e}");
    }

    /// S5：归档解包后**顶层无目录** ⇒ `OfficialLayoutUnexpected`。
    #[test]
    fn s5_archive_without_top_dir_fails_closed() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        // 只含一个文件、不含任何目录的合法 tar.gz。
        let tgz = {
            let d = tempfile::tempdir().expect("tmpdir");
            std::fs::write(d.path().join("lonely.txt"), "x").expect("写");
            let out = d.path().join("a.tar.gz");
            let st = std::process::Command::new("tar")
                .arg("-czf")
                .arg(&out)
                .arg("-C")
                .arg(d.path())
                .arg("lonely.txt")
                .status()
                .expect("tar");
            assert!(st.success());
            std::fs::read(&out).expect("读")
        };
        let e = update_official_skills(
            &paths,
            1,
            move |url, _h, _t, _m| {
                if url.contains("/commits/") {
                    Ok(b"abc1234\n".to_vec())
                } else {
                    Ok(tgz.clone())
                }
            },
            |_| None,
        )
        .expect_err("无顶层目录必拒");
        assert!(format!("{e}").contains("布局"), "{e}");
    }

    /// S5：`skills/` 里的**点前缀条目**与**无 SKILL.md 的目录**都不计入条目数。
    #[test]
    fn s5_skips_dot_entries_and_dirs_without_skill_md() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let tgz = {
            let d = tempfile::tempdir().expect("tmpdir");
            let skills = d.path().join("skills-abc1234").join("skills");
            std::fs::create_dir_all(&skills).expect("建");
            // 合法技能。
            std::fs::create_dir_all(skills.join("good")).expect("建 good");
            std::fs::write(
                skills.join("good").join("SKILL.md"),
                "---\nname: good\n---\n",
            )
            .expect("写");
            // 无 SKILL.md 的目录：不计。
            std::fs::create_dir_all(skills.join("no-marker")).expect("建 no-marker");
            // 点前缀目录：不计。
            std::fs::create_dir_all(skills.join(".hidden")).expect("建 .hidden");
            std::fs::write(skills.join(".hidden").join("SKILL.md"), "x").expect("写");
            let out = d.path().join("a.tar.gz");
            let st = std::process::Command::new("tar")
                .arg("-czf")
                .arg(&out)
                .arg("-C")
                .arg(d.path())
                .arg("skills-abc1234")
                .status()
                .expect("tar");
            assert!(st.success());
            std::fs::read(&out).expect("读")
        };
        let lines = update_official_skills(
            &paths,
            1,
            move |url, _h, _t, _m| {
                if url.contains("/commits/") {
                    Ok(b"abc1234\n".to_vec())
                } else {
                    Ok(tgz.clone())
                }
            },
            |_| None,
        )
        .expect("拉取");
        assert!(lines[0].contains("1 个条目"), "只应计 1 条：{lines:?}");
        let off = soxbot_core::prompt::official_dir(&skills_root(&paths));
        assert!(off.join("good").join("SKILL.md").is_file());
        assert!(!off.join("no-marker").exists(), "无标记的目录不得落盘");
        assert!(!off.join(".hidden").exists(), "点前缀条目不得落盘");
    }

    /// S5：归档里**一个合法条目都没有** ⇒ 明确报告（不是静默的成功）。
    #[test]
    fn s5_archive_with_no_valid_entries_reports_clearly() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let tgz = {
            let d = tempfile::tempdir().expect("tmpdir");
            let skills = d.path().join("skills-abc1234").join("skills");
            std::fs::create_dir_all(&skills).expect("建");
            let out = d.path().join("a.tar.gz");
            let st = std::process::Command::new("tar")
                .arg("-czf")
                .arg(&out)
                .arg("-C")
                .arg(d.path())
                .arg("skills-abc1234")
                .status()
                .expect("tar");
            assert!(st.success());
            std::fs::read(&out).expect("读")
        };
        let lines = update_official_skills(
            &paths,
            1,
            move |url, _h, _t, _m| {
                if url.contains("/commits/") {
                    Ok(b"abc1234\n".to_vec())
                } else {
                    Ok(tgz.clone())
                }
            },
            |_| None,
        )
        .expect("不 panic");
        assert!(lines[0].contains("没有找到"), "{lines:?}");
        // 无条目 ⇒ 不写元数据（否则下次会误判"已最新"）。
        assert!(
            soxbot_core::prompt::official_read_meta(&skills_root(&paths)).is_none(),
            "0 条目不得留下元数据"
        );
    }

    /// S5：`SOXBOT_SKILLS_REF` 覆盖——sha 请求打到固定 ref。
    #[test]
    fn s5_env_ref_override_is_used() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen2 = seen.clone();
        let _ = update_official_skills(
            &paths,
            1,
            move |url, _h, _t, _m| {
                seen2.lock().expect("锁").push(url.to_string());
                Err("stop".to_string())
            },
            |k| {
                if k == soxbot_core::prompt::OFFICIAL_REF_ENV {
                    Some("v9.9.9".to_string())
                } else {
                    None
                }
            },
        );
        let urls = seen.lock().expect("锁").clone();
        assert!(
            urls.iter().any(|u| u.ends_with("/commits/v9.9.9")),
            "sha 请求应打到固定 ref：{urls:?}"
        );
    }

    /// S7：远端 sha 与本地相同 ⇒ `None`（无更新不提示）。
    #[test]
    fn s7_check_same_sha_is_none() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let tgz = make_official_tgz("skills-abc1234", &["alpha"]);
        let _ = update_official_skills(
            &paths,
            1,
            move |url, _h, _t, _m| {
                if url.contains("/commits/") {
                    Ok(b"abc1234\n".to_vec())
                } else {
                    Ok(tgz.clone())
                }
            },
            |_| None,
        )
        .expect("首次");
        assert_eq!(
            check_official_update(&paths, |_u, _h, _t, _m| Ok(b"abc1234\n".to_vec()), |_| None),
            None,
            "同 sha 不得报有更新"
        );
    }

    /// 既有代码补齐：`update` 的 npm 源在临时目录建不出来时的结构化失败路径。
    /// （898/816 段此前未覆盖；补测是为了区域覆盖率不再被新增代码撑大的分母拖累。）
    #[test]
    fn s5_update_npm_tmp_failure_is_structured() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        // registry 指向一个非法 npm 包名 ⇒ 走 npm 分支后在 parse 阶段失败（不 spawn npm）。
        let reg = r#"[{"name":"n","kind":"npm","source":"npm:@/bad"}]"#;
        std::fs::create_dir_all(registry_path(&paths).parent().expect("父"))
            .expect("建 registry 目录");
        std::fs::write(registry_path(&paths), reg).expect("写 registry");
        let lines = update_skills(&paths, 1).expect("update 不炸");
        assert!(lines.iter().any(|l| l.starts_with("✘ n")), "{lines:?}");
    }

    /// 既有代码补齐：`models_summary` 的 `providers` 缺段 + 模型段缺失两条臂。
    #[test]
    fn s5_models_summary_covers_missing_sections() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        std::fs::create_dir_all(paths.root()).expect("建根");
        // 无 providers 段 ⇒ 明确一行。
        std::fs::write(paths.root().join("models.json"), r#"{"x":1}"#).expect("写");
        let out = models_summary(&paths).expect("回显");
        assert!(out.contains("providers 段缺失"), "{out}");
        // 有 provider 但无 models 段 ⇒ 走 `RtInstNoModels` 占位臂。
        std::fs::write(
            paths.root().join("models.json"),
            r#"{"providers":{"p":{"api":"openai-completions"}}}"#,
        )
        .expect("写");
        let out = models_summary(&paths).expect("回显");
        assert!(out.contains("provider p"), "{out}");
    }

    /// 既有代码补齐：`models.json` 坏 JSON ⇒ 结构化失败。
    #[test]
    fn s5_models_summary_bad_json_is_structured() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        std::fs::create_dir_all(paths.root()).expect("建根");
        std::fs::write(paths.root().join("models.json"), "{").expect("写坏 JSON");
        let e = models_summary(&paths).expect_err("坏 JSON 必拒");
        assert!(format!("{e}").contains("models.json"), "{e}");
    }

    /// S5：`persist_official_meta` 失败路径——skills 根被占成文件时写不进 `official/`。
    #[test]
    fn s5_persist_official_meta_failure_is_structured() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let sk = dir.path().join("skills");
        std::fs::write(&sk, "blocker").expect("占位成文件");
        let e = persist_official_meta(&sk, "abc1234", "soxbot/skills", 0, 1)
            .expect_err("skills 是文件时必拒");
        assert!(format!("{e}").contains("skills"), "{e}");
        // 正常路径：可写时必须写成功。
        // n3：这里必须用**可信**的纪元秒——旧的 `7`（1970-01-01 后 7 秒）按新判据属
        // "时钟不可信"，会被有意省略；本测试要验的是"可写时写得进去"，不是退化值。
        let sk2 = dir.path().join("skills2");
        std::fs::create_dir_all(&sk2).expect("建");
        let trusted = soxbot_core::prompt::MIN_PLAUSIBLE_EPOCH_SECS + 7;
        persist_official_meta(&sk2, "abc1234", "soxbot/skills", trusted, 3).expect("可写时必成功");
        let m = soxbot_core::prompt::official_read_meta(&sk2).expect("读回");
        assert_eq!(m.sha, "abc1234");
        assert_eq!(m.skills, 3);
        assert_eq!(m.updated_at, Some(trusted));

        // n3 反向对照：不可信时钟 ⇒ 键被省略（读回 None），但**写入本身仍成功**
        // ——退化时间不是失败理由，只是"这条记录不可作为时间依据"。
        let sk3 = dir.path().join("skills3");
        std::fs::create_dir_all(&sk3).expect("建");
        persist_official_meta(&sk3, "def5678", "soxbot/skills", 7, 1).expect("不可信时钟仍应写成功");
        let m3 = soxbot_core::prompt::official_read_meta(&sk3).expect("读回");
        assert_eq!(m3.updated_at, None, "不可信时钟不得落成时间值");
    }

    /// S5：元数据写入失败 ⇒ 结构化错误（在 `write_meta` 这一层触发，稳定可测）。
    #[test]
    fn s5_meta_write_failure_is_structured() {
        let dir = tempfile::tempdir().expect("tmpdir");
        // 把 skills 根占成**文件**：`write_meta` 建不了 official/ 子目录 ⇒ 必失败。
        let sk = dir.path().join("skills");
        std::fs::write(&sk, "blocker").expect("占位成文件");
        let e = soxbot_core::prompt::official_write_meta(
            &sk,
            &soxbot_core::prompt::OfficialMeta {
                sha: "abc1234".to_string(),
                repo: "soxbot/skills".to_string(),
                updated_at: None,
                skills: 1,
            },
        )
        .expect_err("skills 是文件时必拒");
        assert!(e.contains("skills"), "{e}");
    }

    /// S5：`tar` 不存在 ⇒ `StartTarFailed`（不是静默失败）。
    #[test]
    fn s5_missing_tar_binary_is_structured() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let tgz = dir.path().join("a.tar.gz");
        std::fs::write(&tgz, "x").expect("占位");
        let e = run_tar_with("soxbot-no-such-tar-xyz", &tgz, dir.path())
            .expect_err("不存在的 tar 必拒");
        assert!(format!("{e}").contains("tar"), "{e}");
    }

    /// S5：`ensure_dir` 失败路径——用「路径已存在且是文件」稳定触发。
    #[test]
    fn s5_ensure_dir_reports_create_failure() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let blocked = dir.path().join("not-a-dir");
        std::fs::write(&blocked, "x").expect("先占位成文件");
        let e = ensure_dir(&blocked).expect_err("已存在同名文件必拒");
        assert!(format!("{e}").contains("not-a-dir"), "{e}");
    }

    /// S5：`write_file` / `read_dir_entries` 的失败路径（同一构造点，稳定触发）。
    #[test]
    fn s5_write_and_read_dir_report_failures() {
        let dir = tempfile::tempdir().expect("tmpdir");
        // 写到「父路径是文件」的位置 ⇒ 必失败。
        let blocked = dir.path().join("blocker");
        std::fs::write(&blocked, "x").expect("占位");
        let e = write_file(&blocked.join("child.txt"), b"data").expect_err("父为文件必拒");
        assert!(format!("{e}").contains("blocker"), "{e}");
        // 读一个不存在的目录 ⇒ 必失败。
        let e = read_dir_entries(&dir.path().join("no-such-dir")).expect_err("不存在必拒");
        assert!(format!("{e}").contains("no-such-dir"), "{e}");
    }

    /// S5：官方层**旧版本清理失败**路径——official 被占位成文件时无法替换。
    #[test]
    fn s5_official_dest_blocked_by_file_fails_closed() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let tgz = make_official_tgz("skills-abc1234", &["alpha"]);
        // 把 official 位置先占成一个**文件**（不是目录）⇒ 清不掉、也建不出。
        let sk = skills_root(&paths);
        std::fs::create_dir_all(&sk).expect("建 skills");
        std::fs::write(soxbot_core::prompt::official_dir(&sk), "blocker").expect("占位");
        let e = update_official_skills(
            &paths,
            1,
            move |url, _h, _t, _m| {
                if url.contains("/commits/") {
                    Ok(b"abc1234\n".to_vec())
                } else {
                    Ok(tgz.clone())
                }
            },
            |_| None,
        )
        .expect_err("official 被文件占用必拒");
        let msg = format!("{e}");
        assert!(msg.contains("official") || msg.contains("清理"), "{msg}");
    }

    /// S7：sha 请求失败 ⇒ `None`（网络坏不得冒充"有更新"）。
    #[test]
    fn s7_check_network_error_is_none() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let tgz = make_official_tgz("skills-abc1234", &["alpha"]);
        let _ = update_official_skills(
            &paths,
            1,
            move |url, _h, _t, _m| {
                if url.contains("/commits/") {
                    Ok(b"abc1234\n".to_vec())
                } else {
                    Ok(tgz.clone())
                }
            },
            |_| None,
        )
        .expect("首次");
        assert_eq!(
            check_official_update(&paths, |_u, _h, _t, _m| Err("down".to_string()), |_| None),
            None,
            "网络失败不得报有更新"
        );
    }

    /// S5：生产传输封装 `official_fetch` 必须真的打到 `http_get_bytes`
    /// （用本地桩服务验证，不打真实网络）。
    ///
    /// 存在的理由：`update_official_skills` 的测试全部注入假 fetch，
    /// 若只测注入点，生产传输封装会零覆盖——「测试掩护下的生产缺口」。
    #[test]
    fn s5_official_fetch_hits_real_transport() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let h = std::thread::spawn(move || {
            if let Ok((mut s, _)) = listener.accept() {
                let mut b = [0u8; 1024];
                let _ = s.read(&mut b);
                // 断言调用方确实把自定义头传了下来（sha 请求靠 Accept 头）。
                let req = String::from_utf8_lossy(&b).to_string();
                assert!(
                    req.to_lowercase().contains("accept: application/vnd.github.sha"),
                    "自定义头须透传：{req}"
                );
                let body = b"deadbeef";
                let mut resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .into_bytes();
                resp.extend_from_slice(body);
                let _ = s.write_all(&resp);
            }
        });
        let url = format!("http://{addr}/commits/main");
        let out = official_fetch(
            &url,
            &[("Accept", "application/vnd.github.sha".to_string())],
            5,
            1024,
        )
        .expect("200 应成功");
        assert_eq!(out, b"deadbeef", "须逐字节返回");
        let _ = h.join();
    }

    /// S5：`official_env` 读真实环境变量；**未设置的键必须返回 None**
    /// （调用方据此回落缺省仓库/分支，不得把空串当有效值）。
    #[test]
    fn s5_official_env_reads_process_env() {
        // 用一个几乎不可能存在的键断言 None 分支。
        assert!(
            official_env("SOXBOT_SKILLS_TEST_KEY_DOES_NOT_EXIST_9F3A").is_none(),
            "未设置的键须返回 None"
        );
        // 用 PATH（必然存在且非空）断言 Some 分支——避免 set_var（unsafe，禁用于本仓）。
        let path = official_env("PATH").expect("PATH 必然存在");
        assert!(!path.is_empty(), "已设置的键须返回非空值");
    }

    /// S5：sha 响应**非 UTF-8** ⇒ 中止本次更新并回一行告警（含编码原因）。
    ///
    /// 触发的现实形态：中间人/镜像返回二进制错误页。此处断言「不进解包、原因可读」——
    /// 按设计网络类失败**不**让 `update` 整体失败（用户已装技能仍有效），
    /// 因此正确形态是 `Ok(告警行)` 而非 `Err`。
    #[test]
    fn s5_sha_response_not_utf8_reports_reason() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        let lines = update_official_skills(
            &paths,
            1_700_000_000,
            |url, _h, _t, _m| {
                if url.contains("/commits/") {
                    // 非法 UTF-8 字节序列。
                    Ok(vec![0xff, 0xfe, 0x00, 0x80])
                } else {
                    // 若实现继续去取归档，这里会暴露「不该走到」——直接给空体。
                    Ok(Vec::new())
                }
            },
            |_| None,
        )
        .expect("网络类失败按设计不返回 Err");
        assert_eq!(lines.len(), 1, "只回一行告警：{lines:?}");
        assert!(
            lines[0].contains("utf-8"),
            "告警须点明编码问题：{lines:?}"
        );
        // 未落盘任何官方条目（失败不得留半成品）。
        let off = soxbot_core::prompt::official_dir(&skills_root(&paths));
        assert!(
            !off.exists() || soxbot_core::prompt::official_count_entries(&skills_root(&paths)) == 0,
            "失败不得留下官方条目"
        );
    }
}
