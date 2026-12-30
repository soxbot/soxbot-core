//! `search` 工具组：grep / find / glob（§4.6：只读，受同一 workspace 白名单）。
//!
//! 裁定 #2（#116 修订）：grep = **字面子串**（`case_insensitive` 开关）为默认；
//! `regex=true` 时走 `regex` 引擎（业主 2026 批准新依赖；线性时间、无回溯）；
//! find/glob 共用**手写 fnmatch 引擎**（仅 `*` `?` `**`，字符类不做），零新依赖。

use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::error::{ToolError, ToolErrorCode, ToolErrorKind};
use super::sandbox::PathSandbox;

/// 目录递归结果上限（防巨型仓库刷屏；超出截断+标记）。
const RESULTS_LIMIT: usize = 200;

#[derive(Debug, Deserialize)]
pub struct GrepParams {
    pub path: String,
    pub pattern: String,
    #[serde(default)]
    pub case_insensitive: bool,
    /// 正则模式（#116）：默认 `false` = 字面子串（向后兼容）。
    #[serde(default)]
    pub regex: bool,
}

/// 行匹配器（字面 / 正则；正则预编译一次，不逐行编译）。
enum Matcher {
    Literal { needle: String, ci: bool },
    Regex(Box<regex::Regex>),
}

impl Matcher {
    /// 编译（正则非法 ⇒ `InvalidParams` fail-loud，**不**静默降级为字面）。
    fn compile(pattern: &str, regex: bool, ci: bool) -> Result<Self, ToolError> {
        if regex {
            let pat = if ci {
                format!("(?i){pattern}")
            } else {
                pattern.to_string()
            };
            let re = regex::Regex::new(&pat).map_err(|e| {
                ToolError::new(
                    ToolErrorCode::InvalidParams,
                    ToolErrorKind::RegexInvalid {
                        source: e.to_string(),
                    },
                )
            })?;
            Ok(Self::Regex(Box::new(re)))
        } else {
            Ok(Self::Literal {
                needle: if ci {
                    pattern.to_lowercase()
                } else {
                    pattern.to_string()
                },
                ci,
            })
        }
    }

    fn is_match(&self, line: &str) -> bool {
        match self {
            Self::Literal { needle, ci } => {
                if *ci {
                    line.to_lowercase().contains(needle.as_str())
                } else {
                    line.contains(needle.as_str())
                }
            }
            Self::Regex(re) => re.is_match(line),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct FindParams {
    pub path: String,
    /// 文件/目录名模式（fnmatch：`*` `?`，不跨 `/`）。
    pub pattern: String,
}

#[derive(Debug, Deserialize)]
pub struct GlobParams {
    pub path: String,
    /// 相对 path 的 glob 模式（fnmatch + `**` 跨段）。
    pub pattern: String,
}

/// fnmatch 单段匹配：`*` 段内任意、`?` 恰一字符（字节级；模式约定为 glob 常用 ASCII）。
fn seg_match(pat: &[u8], s: &[u8]) -> bool {
    let (mut pi, mut si) = (0usize, 0usize);
    let (mut star, mut mark) = (usize::MAX, 0usize);
    while si < s.len() {
        if pi < pat.len() && (pat[pi] == b'?' || pat[pi] == s[si]) {
            pi += 1;
            si += 1;
        } else if pi < pat.len() && pat[pi] == b'*' {
            star = pi;
            mark = si;
            pi += 1;
        } else if star != usize::MAX {
            pi = star + 1;
            mark += 1;
            si = mark;
        } else {
            return false;
        }
    }
    while pi < pat.len() && pat[pi] == b'*' {
        pi += 1;
    }
    pi == pat.len()
}

/// 多段匹配：`**` 跨任意段（含零段）。
fn match_segments(pat: &[&str], path: &[&str]) -> bool {
    match pat.first() {
        None => path.is_empty(),
        Some(&"**") => {
            if match_segments(&pat[1..], path) {
                return true;
            }
            (1..=path.len()).any(|i| match_segments(&pat[1..], &path[i..]))
        }
        Some(p) => {
            !path.is_empty()
                && seg_match(p.as_bytes(), path[0].as_bytes())
                && match_segments(&pat[1..], &path[1..])
        }
    }
}

/// glob 整体匹配（模式与路径都按 `/` 切段）。
pub(crate) fn glob_match(pattern: &str, rel_path: &str) -> bool {
    let pat: Vec<&str> = pattern
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    let segs: Vec<&str> = rel_path.split('/').filter(|s| !s.is_empty()).collect();
    match_segments(&pat, &segs)
}

/// workspace 内递归收集（不进沙箱校验——入口已 ensure_inside）。
fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), ToolError> {
    let rd = std::fs::read_dir(dir).map_err(|e| {
        ToolError::new(
            ToolErrorCode::Io,
            ToolErrorKind::WalkFailed {
                dir: dir.display().to_string(),
                source: e.to_string(),
            },
        )
    })?;
    for entry in rd {
        let entry = entry.map_err(|e| {
            ToolError::new(
                ToolErrorCode::Io,
                ToolErrorKind::WalkFailed {
                    dir: dir.display().to_string(),
                    source: e.to_string(),
                },
            )
        })?;
        let p = entry.path();
        let ft = entry.file_type().map_err(|e| {
            ToolError::new(
                ToolErrorCode::Io,
                ToolErrorKind::WalkFailed {
                    dir: dir.display().to_string(),
                    source: e.to_string(),
                },
            )
        })?;
        if ft.is_dir() {
            walk(&p, out)?;
        } else {
            out.push(p);
        }
        if out.len() >= RESULTS_LIMIT * 10 {
            return Ok(()); // 防失控：候选上限 2000 个文件
        }
    }
    Ok(())
}

/// search_grep：行扫描（文件或目录递归；二进制文件在目录扫描中跳过）。
/// 默认字面子串；`regex=true` 走正则（#116）。
pub fn grep(
    sandbox: &PathSandbox,
    p: GrepParams,
    lang: crate::i18n::Lang,
) -> Result<String, ToolError> {
    if p.pattern.is_empty() {
        return Err(ToolError::new(
            ToolErrorCode::InvalidParams,
            ToolErrorKind::PatternEmpty,
        ));
    }
    let matcher = Matcher::compile(&p.pattern, p.regex, p.case_insensitive)?;
    let base = sandbox.ensure_inside(Path::new(&p.path))?;
    let mut files: Vec<PathBuf> = Vec::new();
    if base.is_dir() {
        walk(&base, &mut files)?;
    } else {
        files.push(base.clone());
    }
    let mut hits: Vec<String> = Vec::new();
    let mut truncated = false;
    for f in files {
        if hits.len() >= RESULTS_LIMIT {
            truncated = true;
            break;
        }
        let Ok(bytes) = std::fs::read(&f) else {
            continue;
        };
        let Ok(text) = std::str::from_utf8(&bytes) else {
            if base.is_dir() {
                continue; // 目录扫描跳过二进制
            }
            return Err(ToolError::new(
                ToolErrorCode::NotUtf8,
                ToolErrorKind::NotUtf8M1a {
                    path: f.display().to_string(),
                },
            ));
        };
        for (i, line) in text.lines().enumerate() {
            if matcher.is_match(line) {
                hits.push(format!("{}:{}:{}", f.display(), i + 1, line));
                if hits.len() >= RESULTS_LIMIT {
                    truncated = true;
                    break;
                }
            }
        }
    }
    if hits.is_empty() {
        let mode = if p.regex {
            crate::i18n::Key::TlSearchModeRegex.get(lang)
        } else {
            crate::i18n::Key::TlSearchModeLiteral.get(lang)
        };
        return Ok(crate::i18n::Key::TlSearchNoMatch
            .render(lang, &[&p.pattern, &base.display().to_string(), mode]));
    }
    let mut out = hits.join("\n");
    if truncated {
        out.push_str(
            &crate::i18n::Key::TlSearchTruncated.render(lang, &[&RESULTS_LIMIT.to_string()]),
        );
    }
    Ok(out)
}

/// search_find：按**文件名** fnmatch 递归查找。
pub fn find(
    sandbox: &PathSandbox,
    p: FindParams,
    lang: crate::i18n::Lang,
) -> Result<String, ToolError> {
    if p.pattern.is_empty() || p.pattern.contains('/') {
        return Err(ToolError::new(
            ToolErrorCode::InvalidParams,
            ToolErrorKind::FindPatternHint,
        ));
    }
    let base = sandbox.ensure_inside(Path::new(&p.path))?;
    let mut files: Vec<PathBuf> = Vec::new();
    if base.is_dir() {
        walk(&base, &mut files)?;
    } else {
        files.push(base.clone());
    }
    let mut hits: Vec<String> = Vec::new();
    let mut truncated = false;
    for f in files {
        let name = f
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if seg_match(p.pattern.as_bytes(), name.as_bytes()) {
            hits.push(f.display().to_string());
            if hits.len() >= RESULTS_LIMIT {
                truncated = true;
                break;
            }
        }
    }
    finish_list(hits, truncated, &p.pattern, &base, lang)
}

/// search_glob：相对 path 的 glob（`**` 跨段）。
pub fn glob(
    sandbox: &PathSandbox,
    p: GlobParams,
    lang: crate::i18n::Lang,
) -> Result<String, ToolError> {
    let base = sandbox.ensure_inside(Path::new(&p.path))?;
    let mut files: Vec<PathBuf> = Vec::new();
    if base.is_dir() {
        walk(&base, &mut files)?;
    } else {
        return Err(ToolError::new(
            ToolErrorCode::InvalidParams,
            ToolErrorKind::GlobPathNotDir,
        ));
    }
    let mut hits: Vec<String> = Vec::new();
    let mut truncated = false;
    for f in files {
        let rel = f
            .strip_prefix(&base)
            .map(|r| r.to_string_lossy().into_owned())
            .unwrap_or_default();
        // **#223 M3**：`glob_match` 按 `/` 切段，而 `to_string_lossy()` 给的是**平台**
        // 分隔符（Windows 为 `\`）⇒ 不归一化则 Windows 上恒不匹配（实测
        // `sub/**/*.txt` 零命中）。只归一化「喂给匹配器的相对路径」，`hits` 里仍是
        // 平台路径（用户要能直接复制）。
        let rel_for_match = rel.replace('\\', "/");
        if glob_match(&p.pattern, &rel_for_match) {
            hits.push(f.display().to_string());
            if hits.len() >= RESULTS_LIMIT {
                truncated = true;
                break;
            }
        }
    }
    finish_list(hits, truncated, &p.pattern, &base, lang)
}

fn finish_list(
    hits: Vec<String>,
    truncated: bool,
    pattern: &str,
    base: &Path,
    lang: crate::i18n::Lang,
) -> Result<String, ToolError> {
    if hits.is_empty() {
        return Ok(crate::i18n::Key::TlSearchNoMatch2
            .render(lang, &[pattern, &base.display().to_string()]));
    }
    let mut out = hits.join("\n");
    if truncated {
        out.push_str(
            &crate::i18n::Key::TlSearchTruncated.render(lang, &[&RESULTS_LIMIT.to_string()]),
        );
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #108-T8 波6：walk 不存在目录 ⇒ read_dir 失败臂（遍历失败 fail-closed）。
    #[test]
    fn t8_walk_missing_dir_errors() {
        let mut out = Vec::new();
        let e = walk(std::path::Path::new("/nonexistent-soxbot-t8-zz"), &mut out)
            .expect_err("不存在目录必须拒");
        assert!(
            e.message
                .message(crate::i18n::Lang::Zh)
                .contains("遍历失败"),
            "{}",
            e
        );
    }

    /// #108-T8 波10：walk 候选上限早停（防失控：候选 >= 2000 即返）。
    #[test]
    fn t8_walk_results_limit_early_stop() {
        let dir = tempfile::tempdir().expect("tmpdir");
        for i in 0..(RESULTS_LIMIT * 10 + 50) {
            std::fs::write(dir.path().join(format!("f{i}.txt")), "x").expect("写候选");
        }
        let mut out = Vec::new();
        walk(dir.path(), &mut out).expect("早停仍 Ok");
        assert_eq!(out.len(), RESULTS_LIMIT * 10, "恰在上限停");
    }

    /// #108-T8 波15：grep 防御矩阵（空 pattern/单文件二进制 NotUtf8/目录二进制跳过/
    /// 不可读跳过/200 截断）+ glob 尾星匹配 + walk 子目录递归。
    ///
    /// #223 M3：含 `chmod 000` 造不可读文件（POSIX 语义）⇒ 仅 Unix。
    #[cfg(unix)]
    #[test]
    fn t8_grep_defense_and_glob_walk_arms() {
        let d = tempfile::tempdir().expect("tmpdir");
        let sb = PathSandbox::new(d.path()).expect("沙箱");
        // 空 pattern ⇒ InvalidParams。
        let e = grep(
            &sb,
            GrepParams {
                path: ".".into(),
                pattern: String::new(),
                case_insensitive: false,
                regex: false,
            },
            crate::i18n::Lang::Zh,
        )
        .expect_err("空 pattern 拒");
        assert!(format!("{e}").contains("pattern 不能为空"), "{e}");
        // 单文件二进制 ⇒ NotUtf8；目录扫描二进制 ⇒ 跳过。
        std::fs::write(d.path().join("bin.dat"), [0xFFu8, 0xFE, 0x00]).expect("写二进制");
        std::fs::write(d.path().join("t.txt"), "hello world\n").expect("写文本");
        let e = grep(
            &sb,
            GrepParams {
                path: "bin.dat".into(),
                pattern: "x".into(),
                case_insensitive: false,
                regex: false,
            },
            crate::i18n::Lang::Zh,
        )
        .expect_err("二进制拒");
        assert!(format!("{e}").contains("UTF-8"), "{e}");
        let out = grep(
            &sb,
            GrepParams {
                path: ".".into(),
                pattern: "hello".into(),
                case_insensitive: false,
                regex: false,
            },
            crate::i18n::Lang::Zh,
        )
        .expect("目录扫描应成");
        assert!(out.contains("t.txt"), "{out}");
        assert!(!out.contains("bin.dat"), "二进制应跳过：{out}");
        // 不可读文件 ⇒ fs::read Err continue。
        let secret = d.path().join("secret.txt");
        std::fs::write(&secret, "needle hidden\n").expect("写");
        #[allow(clippy::permissions_set_readonly_false)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o000))
                .expect("chmod");
        }
        let out = grep(
            &sb,
            GrepParams {
                path: ".".into(),
                pattern: "needle".into(),
                case_insensitive: false,
                regex: false,
            },
            crate::i18n::Lang::Zh,
        )
        .expect("含不可读文件扫描应成");
        assert!(!out.contains("secret"), "不可读应跳过：{out}");
        // 200 截断：205 文件各含 needle。
        for i in 0..205 {
            std::fs::write(
                d.path().join(format!("f{i:03}.txt")),
                format!("needle {i}\n"),
            )
            .expect("写");
        }
        let out = grep(
            &sb,
            GrepParams {
                path: ".".into(),
                pattern: "needle".into(),
                case_insensitive: false,
                regex: false,
            },
            crate::i18n::Lang::Zh,
        )
        .expect("截断扫描应成");
        assert!(
            out.contains("已截断") || out.matches("needle").count() >= 200,
            "{out}"
        );
        // glob 尾星：SKILL* 命中 SKILL.md（尾 * 空匹配臂）。
        std::fs::write(d.path().join("SKILL.md"), "x\n").expect("写");
        let out = glob(
            &sb,
            GlobParams {
                path: ".".into(),
                pattern: "SKILL*".into(),
            },
            crate::i18n::Lang::Zh,
        )
        .expect("glob 应成");
        assert!(out.contains("SKILL.md"), "{out}");
        let out = glob(
            &sb,
            GlobParams {
                path: ".".into(),
                pattern: "SKILL.md*".into(),
            },
            crate::i18n::Lang::Zh,
        )
        .expect("尾星应成");
        assert!(out.contains("SKILL.md"), "{out}");
        // walk 子目录递归。
        std::fs::create_dir_all(d.path().join("nested")).expect("建子目录");
        std::fs::write(d.path().join("nested/a.txt"), "deep needle\n").expect("写");
        let out = grep(
            &sb,
            GrepParams {
                path: ".".into(),
                pattern: "deep".into(),
                case_insensitive: false,
                regex: false,
            },
            crate::i18n::Lang::Zh,
        )
        .expect("递归应成");
        assert!(out.contains("nested"), "{out}");
    }

    /// #108-T8 波12：find/glob 截断旗（200 上限）+ 无匹配诚实面。
    #[test]
    fn t8_find_glob_truncate_and_empty() {
        let dir = tempfile::tempdir().expect("tmpdir");
        for i in 0..(RESULTS_LIMIT + 5) {
            std::fs::write(dir.path().join(format!("f{i}.txt")), "x").expect("写候选");
        }
        let sandbox = crate::tools::sandbox::PathSandbox::new(dir.path()).expect("沙箱");
        // find 截断旗（hits 达上限）。
        let out = find(
            &sandbox,
            FindParams {
                path: ".".into(),
                pattern: "*.txt".into(),
            },
            crate::i18n::Lang::Zh,
        )
        .expect("find 应成");
        assert!(out.contains("已截断"), "{out}");
        // glob 截断旗。
        let out = glob(
            &sandbox,
            GlobParams {
                path: ".".into(),
                pattern: "*.txt".into(),
            },
            crate::i18n::Lang::Zh,
        )
        .expect("glob 应成");
        assert!(out.contains("已截断"), "{out}");
        // 无匹配 ⇒ 诚实空面。
        let out = find(
            &sandbox,
            FindParams {
                path: ".".into(),
                pattern: "*.nomatch".into(),
            },
            crate::i18n::Lang::Zh,
        )
        .expect("find 应成");
        assert!(out.contains("无匹配"), "{out}");
    }

    fn fixture() -> (tempfile::TempDir, PathSandbox) {
        let d = tempfile::tempdir().expect("tmpdir");
        let s = PathSandbox::new(d.path()).expect("沙箱");
        (d, s)
    }

    /// 种一个三文件树：a.rs、sub/b.rs、sub/deep/c.txt。
    fn seed(d: &Path) {
        std::fs::create_dir_all(d.join("sub/deep")).expect("目录");
        std::fs::write(d.join("a.rs"), "fn main() {}\n// TODO x\n").expect("a.rs");
        std::fs::write(d.join("sub/b.rs"), "let y = 1;\n").expect("b.rs");
        std::fs::write(d.join("sub/deep/c.txt"), "hello 你好\nworld\n").expect("c.txt");
    }

    /// TC-AC5-1（search 组）：grep 命中并带 文件:行号:行。
    #[test]
    fn tc_ac5_1_grep_hits_with_location() {
        let (d, s) = fixture();
        seed(d.path());
        let out = grep(
            &s,
            GrepParams {
                path: ".".into(),
                pattern: "TODO".into(),
                case_insensitive: false,
                regex: false,
            },
            crate::i18n::Lang::Zh,
        )
        .expect("grep");
        assert!(out.contains("a.rs:2:"), "{out}");
        assert!(out.contains("// TODO x"), "{out}");
    }

    /// grep：大小写开关（裁定 #2 字面子串）。
    #[test]
    fn grep_case_flag() {
        let (d, s) = fixture();
        seed(d.path());
        let sensitive = grep(
            &s,
            GrepParams {
                path: ".".into(),
                pattern: "todo".into(),
                case_insensitive: false,
                regex: false,
            },
            crate::i18n::Lang::Zh,
        )
        .expect("grep");
        assert!(sensitive.contains("无匹配"), "{sensitive}");
        let loose = grep(
            &s,
            GrepParams {
                path: ".".into(),
                pattern: "todo".into(),
                case_insensitive: true,
                regex: false,
            },
            crate::i18n::Lang::Zh,
        )
        .expect("grep");
        assert!(loose.contains("a.rs:2"), "{loose}");
    }

    /// grep：目录中二进制文件跳过；显式指到二进制文件 ⇒ NotUtf8。
    #[test]
    fn grep_skips_binary_in_dir_but_reports_on_direct_hit() {
        let (d, s) = fixture();
        seed(d.path());
        std::fs::write(d.path().join("bin.bin"), [0xff, 0xfe]).expect("二进制");
        let out = grep(
            &s,
            GrepParams {
                path: ".".into(),
                pattern: "main".into(),
                case_insensitive: false,
                regex: false,
            },
            crate::i18n::Lang::Zh,
        )
        .expect("目录扫描跳过二进制");
        assert!(out.contains("a.rs:1"), "{out}");
        let err = grep(
            &s,
            GrepParams {
                path: "bin.bin".into(),
                pattern: "x".into(),
                case_insensitive: false,
                regex: false,
            },
            crate::i18n::Lang::Zh,
        )
        .expect_err("显式二进制必报");
        assert_eq!(err.code, ToolErrorCode::NotUtf8);
    }

    /// TC-AC5-1：find 按名匹配（`*.rs` 命中两个，不含 .txt）。
    #[test]
    fn tc_ac5_1_find_by_name() {
        let (d, s) = fixture();
        seed(d.path());
        let out = find(
            &s,
            FindParams {
                path: ".".into(),
                pattern: "*.rs".into(),
            },
            crate::i18n::Lang::Zh,
        )
        .expect("find");
        assert!(out.contains("a.rs"), "{out}");
        assert!(out.contains("b.rs"), "{out}");
        assert!(!out.contains("c.txt"), "{out}");
    }

    /// TC-AC5-1：glob `**` 跨段递归（裁定 #2 fnmatch 引擎）。
    #[test]
    fn tc_ac5_1_glob_double_star() {
        let (d, s) = fixture();
        seed(d.path());
        let out = glob(
            &s,
            GlobParams {
                path: ".".into(),
                pattern: "**/*.rs".into(),
            },
            crate::i18n::Lang::Zh,
        )
        .expect("glob");
        assert!(out.contains("a.rs"), "{out}");
        assert!(out.contains("b.rs"), "{out}");
        let deep = glob(
            &s,
            GlobParams {
                path: ".".into(),
                pattern: "sub/**/*.txt".into(),
            },
            crate::i18n::Lang::Zh,
        )
        .expect("glob");
        assert!(deep.contains("c.txt"), "{deep}");
        assert!(!deep.contains("a.rs"), "{deep}");
    }

    /// fnmatch 引擎单测：`?` 单字符、`*` 不跨段、`**` 跨段。
    #[test]
    fn fnmatch_engine_semantics() {
        assert!(glob_match("a?c", "abc"));
        assert!(!glob_match("a?c", "abbc"));
        assert!(glob_match("*.rs", "a.rs"));
        assert!(!glob_match("*.rs", "sub/b.rs"), "* 不跨段");
        assert!(glob_match("**/*.rs", "sub/b.rs"));
        assert!(glob_match("**/*.rs", "a.rs"), "** 可匹配零段");
        assert!(glob_match("sub/**/*.txt", "sub/deep/c.txt"));
        assert!(!glob_match("sub/*", "sub/deep/c.txt"), "单 * 不跨段");
    }

    /// search 工具同样受沙箱约束（§4.6：search 受同一白名单）。
    #[test]
    fn search_outside_rejected() {
        let (_d, s) = fixture();
        let err = grep(
            &s,
            GrepParams {
                path: "/etc".into(),
                pattern: "x".into(),
                case_insensitive: false,
                regex: false,
            },
            crate::i18n::Lang::Zh,
        )
        .expect_err("search 越界必拒");
        assert_eq!(err.code, ToolErrorCode::PathOutsideWorkspace);
    }

    /// grep/find 负例：空 pattern / find 带 `/` ⇒ InvalidParams。
    #[test]
    fn param_validation() {
        let (d, s) = fixture();
        seed(d.path());
        let err = grep(
            &s,
            GrepParams {
                path: ".".into(),
                pattern: String::new(),
                case_insensitive: false,
                regex: false,
            },
            crate::i18n::Lang::Zh,
        )
        .expect_err("空 pattern");
        assert_eq!(err.code, ToolErrorCode::InvalidParams);
        let err = find(
            &s,
            FindParams {
                path: ".".into(),
                pattern: "a/b".into(),
            },
            crate::i18n::Lang::Zh,
        )
        .expect_err("find 带 /");
        assert_eq!(err.code, ToolErrorCode::InvalidParams);
    }

    /// glob：path 是文件 ⇒ InvalidParams（模式相对目录匹配）。
    #[test]
    fn glob_on_file_rejected() {
        let (d, s) = fixture();
        seed(d.path());
        let err = glob(
            &s,
            GlobParams {
                path: "a.rs".into(),
                pattern: "**".into(),
            },
            crate::i18n::Lang::Zh,
        )
        .expect_err("path 必须是目录");
        assert_eq!(err.code, ToolErrorCode::InvalidParams);
    }

    /// find：path 指向单文件 ⇒ 按该文件名匹配（非目录入口分支）。
    #[test]
    fn find_on_single_file() {
        let (d, s) = fixture();
        seed(d.path());
        let out = find(
            &s,
            FindParams {
                path: "a.rs".into(),
                pattern: "a.*".into(),
            },
            crate::i18n::Lang::Zh,
        )
        .expect("单文件入口");
        assert!(out.contains("a.rs"), "{out}");
    }

    /// grep：>200 命中 ⇒ 截断标记（结果上限防线）。
    #[test]
    fn grep_truncates_at_limit() {
        let (d, s) = fixture();
        let body: String = (0..300).map(|i| format!("hit{i}\n")).collect();
        std::fs::write(d.path().join("many.txt"), body).expect("写");
        let out = grep(
            &s,
            GrepParams {
                path: "many.txt".into(),
                pattern: "hit".into(),
                case_insensitive: false,
                regex: false,
            },
            crate::i18n::Lang::Zh,
        )
        .expect("grep");
        assert!(out.contains("已截断"), "{out}");
    }

    /// #116 TC-AC1-1：正则命中（`fn \w+_`）。
    #[test]
    fn t116_ac1_regex_hit() {
        let (d, s) = fixture();
        std::fs::write(d.path().join("a.rs"), "fn foo_bar() {}\nfn baz() {}\n").expect("写");
        let out = grep(
            &s,
            GrepParams {
                path: ".".into(),
                pattern: r"fn \w+_".into(),
                case_insensitive: false,
                regex: true,
            },
            crate::i18n::Lang::Zh,
        )
        .expect("正则应成");
        assert!(out.contains("a.rs:1:"), "{out}");
        assert!(!out.contains("a.rs:2:"), "baz 不应命中：{out}");
    }

    /// #116 TC-AC2-1：向后兼容——不带 `regex`（字面）与旧实现等同。
    #[test]
    fn t116_ac2_literal_default_unchanged() {
        let (d, s) = fixture();
        seed(d.path());
        let out = grep(
            &s,
            GrepParams {
                path: ".".into(),
                pattern: "TODO".into(),
                case_insensitive: false,
                regex: false,
            },
            crate::i18n::Lang::Zh,
        )
        .expect("字面应成");
        assert!(out.contains("a.rs:2:"), "{out}");
        // 字面模式下正则元字符不生效（`\w` 当普通字符找）。
        let none = grep(
            &s,
            GrepParams {
                path: ".".into(),
                pattern: r"\w+".into(),
                case_insensitive: false,
                regex: false,
            },
            crate::i18n::Lang::Zh,
        )
        .expect("字面应成");
        assert!(none.contains("无匹配"), "元字符应被当作字面：{none}");
    }

    /// #116 TC-AC3-1：正则 + 忽略大小写。
    #[test]
    fn t116_ac3_regex_case_insensitive() {
        let (d, s) = fixture();
        std::fs::write(d.path().join("a.txt"), "FooBar\n").expect("写");
        let out = grep(
            &s,
            GrepParams {
                path: ".".into(),
                pattern: "foobar".into(),
                case_insensitive: true,
                regex: true,
            },
            crate::i18n::Lang::Zh,
        )
        .expect("应成");
        assert!(out.contains("a.txt:1:"), "{out}");
    }

    /// #116 TC-AC4-1/2：非法正则 ⇒ InvalidParams fail-loud（**不**降级为字面）。
    #[test]
    fn t116_ac4_invalid_regex_fails_loud() {
        let (d, s) = fixture();
        seed(d.path());
        let e = grep(
            &s,
            GrepParams {
                path: ".".into(),
                pattern: "(".into(),
                case_insensitive: false,
                regex: true,
            },
            crate::i18n::Lang::Zh,
        )
        .expect_err("非法正则必拒");
        assert_eq!(e.code, ToolErrorCode::InvalidParams);
        assert!(format!("{e}").contains("正则非法"), "{e}");
    }

    /// #116 TC-AC5-1：锚点/字符类（`^\s*use .*;`）。
    #[test]
    fn t116_ac5_anchors_and_classes() {
        let (d, s) = fixture();
        std::fs::write(d.path().join("a.rs"), "  use std::fmt;\nlet x = 1;\n").expect("写");
        let out = grep(
            &s,
            GrepParams {
                path: ".".into(),
                pattern: r"^\s*use .*;".into(),
                case_insensitive: false,
                regex: true,
            },
            crate::i18n::Lang::Zh,
        )
        .expect("应成");
        assert!(out.contains("a.rs:1:"), "{out}");
        assert!(!out.contains("a.rs:2:"), "{out}");
    }
}
