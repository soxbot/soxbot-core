//! bash 命令读写/越界评估（#99-T3，Issue §4.2 判定规则表）。
//!
//! **定位**：检测层而非沙箱层（红线 F9：bash 审批是唯一闸门，检测为其提供
//! 判据）。`deny-readonly` 策略据此放行只读、拒绝写类；`auto` 据此对越界写
//! 提示并留痕（AC-8）。
//!
//! **fail-closed 口径**（Issue §4.2 决策 A-5）：未知/无法解析的命令一律按写类
//! 处理；`out_of_scope` 仅在 `write_class` 之上判定（读类不受越界影响——F9：
//! bash 读不做路径沙箱约束）。
//!
//! **接受面**：负向 TC 锁定下表向量；表外向量不承诺（登记于 Issue §4.5）。
//!   写类：重定向 `>`/`>>`（fd 复制 `N>&M` 除外）、`tee`、写类命令位、
//!         `sed -i`、`git` 写子命令、未知命令、无法解析（引号不平衡）。
//!   越界：写目标绝对路径 / `..` 段 / `~` / `$VAR` 展开 / `$()`·反引号子壳 /
//!         `cd` 到界外后接写类。

use std::path::Path;

/// bash 命令评估结论。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BashAssessment {
    /// 写类（含未知/无法解析的 fail-closed 兜底）。
    pub write_class: bool,
    /// 越界写（工作目录外写目标；仅在 `write_class` 之上判定）。
    pub out_of_scope: bool,
}

/// 已知只读命令（命令位白名单——不在表内一律按写类，fail-closed）。
const READ_COMMANDS: &[&str] = &[
    "ls",
    "cat",
    "grep",
    "find",
    "head",
    "tail",
    "wc",
    "diff",
    "sort",
    "uniq",
    "which",
    "file",
    "stat",
    "du",
    "df",
    "ps",
    "env",
    "date",
    "pwd",
    "whoami",
    "id",
    "uname",
    "hostname",
    "jq",
    "awk",
    "cut",
    "tr",
    "bc",
    "true",
    "false",
    "test",
    "echo",
    "printf",
    "sleep",
    "basename",
    "dirname",
    "realpath",
    "readlink",
    "less",
    "more",
    "tree",
    "rg",
    "fd",
    "xxd",
    "od",
    "md5",
    "shasum",
    "sha256sum",
    "md5sum",
];

/// `git` 只读子命令；其余子命令按写类（fail-closed）。
const GIT_READ_SUBS: &[&str] = &[
    "status",
    "log",
    "diff",
    "show",
    "branch",
    "remote",
    "rev-parse",
    "blame",
    "describe",
    "ls-files",
    "shortlog",
    "tag",
    "config --get",
    "help",
];

/// 写类命令（命中即写类；与白名单互补）。
const WRITE_COMMANDS: &[&str] = &[
    "rm", "rmdir", "mv", "cp", "install", "mkdir", "touch", "chmod", "chown", "chgrp", "ln", "dd",
    "truncate", "shred", "mkfs", "rsync", "scp", "tee", "brew", "cargo", "npm", "pip", "git",
];

/// 评估一条 bash 命令（纯字符串分析；workspace 无关）。
#[must_use]
pub fn assess_bash(command: &str) -> BashAssessment {
    let trimmed = command.trim();
    // fail-closed：空 / 引号不平衡 / 无法解析 ⇒ 写类。
    if trimmed.is_empty()
        || !trimmed.matches('\'').count().is_multiple_of(2)
        || !trimmed.matches('"').count().is_multiple_of(2)
    {
        return BashAssessment {
            write_class: true,
            out_of_scope: false,
        };
    }
    let mut write_class = false;
    let mut out_of_scope = false;
    let mut cd_out = false;
    // 按 shell 分隔符切段；每段首词 = 命令位。
    for segment in split_segments(trimmed) {
        let seg = segment.trim();
        if seg.is_empty() {
            continue;
        }
        let tokens: Vec<&str> = seg.split_whitespace().collect();
        let head = tokens[0].trim_start_matches('(').trim_end_matches(';');
        // 重定向扫描（fd 复制 `N>&M` 除外）。
        if has_file_redirect(seg) {
            write_class = true;
            if redirect_target_out_of_scope(seg) {
                out_of_scope = true;
            }
        }
        // 命令位分类（fail-closed：白名单外 ⇒ 写类）。
        let is_write_cmd = if head == "git" {
            !tokens.get(1).is_some_and(|sub| GIT_READ_SUBS.contains(sub))
        } else if head == "sed" {
            tokens
                .iter()
                .any(|t| *t == "-i" || t.starts_with("--in-place"))
        } else if READ_COMMANDS.contains(&head) {
            false
        } else {
            // WRITE_COMMANDS 或未知命令 ⇒ 写类（fail-closed 白名单口径）。
            true
        };
        if is_write_cmd {
            write_class = true;
            // 写目标越界检查：写类命令的首个非旗标参数。
            if head == "tee" || (WRITE_COMMANDS.contains(&head) && head != "git") || head == "sed" {
                for t in tokens.iter().skip(1) {
                    if t.starts_with('-') {
                        continue;
                    }
                    if scope_is_outside(t) {
                        out_of_scope = true;
                        break;
                    }
                }
            }
        }
        if head == "tee" {
            write_class = true;
        }
        // `cd` 出界标记（后续段的写类按越界计）。
        if head == "cd"
            && let Some(dest) = tokens.get(1)
            && scope_is_outside(dest)
        {
            cd_out = true;
        }
        // 子壳（`$(` 或反引号）：写类命令带子壳 ⇒ 越界（展开不可静态判定）。
        if write_class && (seg.contains("$(") || seg.contains('`')) {
            out_of_scope = true;
        }
        // 未展开 `$VAR` 出现在写类命令参数位 ⇒ 越界（路径不可静态判定）。
        if write_class
            && tokens
                .iter()
                .skip(1)
                .any(|t| t.starts_with('$') && !is_fd_dup(t))
        {
            out_of_scope = true;
        }
        let _ = head; // head 已消费
    }
    if write_class && cd_out {
        out_of_scope = true;
    }
    BashAssessment {
        write_class,
        out_of_scope,
    }
}

/// 按 `;` `&&` `||` `|` 切段（引号内的分隔符不切——粗粒度，接受面已登记）。
/// #217 复核 B1：`pub(crate)`——`blast_radius::lane_c_hit` 逐段复用同一口径，
/// 避免两处切段规则漂移（Lane C 判定与写类判定必须看到相同的段边界）。
pub(crate) fn split_segments(cmd: &str) -> Vec<&str> {
    split_on_separators(cmd, true)
}

/// 按 `;` `&&` `||` 切**管线**（`|` **不**切——管道上下游共享「写效果」：
/// `echo '<键名…>' | tee cfg` 里键名在上游段、写在下游段，同属一条管线）。
///
/// 与 [`split_segments`] 共用同一份引号跳过与分隔符扫描（[`split_on_separators`]），
/// 只差 `|` 是否算边界——两处口径不漂移。
pub(crate) fn split_pipelines(cmd: &str) -> Vec<&str> {
    split_on_separators(cmd, false)
}

/// [`split_segments`] / [`split_pipelines`] 的共同实现。
/// `split_pipe = true` ⇒ `|` 也算边界（单段粒度）；`false` ⇒ 仅 `;` `&&` `||`（管线粒度）。
fn split_on_separators(cmd: &str, split_pipe: bool) -> Vec<&str> {
    let mut segments = Vec::new();
    let mut start = 0;
    let bytes = cmd.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' | b'"' => {
                let q = bytes[i];
                i += 1;
                while i < bytes.len() && bytes[i] != q {
                    i += 1;
                }
                i += 1; // 跳过闭合引号（否则死循环重入本臂，吞掉后续扫描）
            }
            b';' | b'|' | b'&' => {
                // `&&`/`||` 整体消费（两种粒度下都算边界）。
                if i + 1 < bytes.len() && bytes[i + 1] == bytes[i] {
                    segments.push(&cmd[start..i]);
                    i += 2;
                    start = i;
                } else if bytes[i] == b';' || (bytes[i] == b'|' && split_pipe) {
                    segments.push(&cmd[start..i]);
                    i += 1;
                    start = i;
                } else {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    segments.push(&cmd[start..]);
    segments
}

/// 纯 fd 复制（`2>&1`、`&>2` 形态）不算文件重定向。
fn is_fd_dup(token: &str) -> bool {
    let t = token.strip_prefix('&').unwrap_or(token);
    if let Some(pos) = t.find('>') {
        let (l, r) = (&t[..pos], &t[pos + 1..]);
        let r = r.strip_prefix('&').unwrap_or(r);
        !l.is_empty()
            && l.bytes().all(|c| c.is_ascii_digit())
            && !r.is_empty()
            && r.bytes().all(|c| c.is_ascii_digit())
    } else {
        false
    }
}

/// 段内存在文件重定向（`>`/`>>`，fd 复制除外）。
fn has_file_redirect(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' | b'"' => {
                let q = bytes[i];
                i += 1;
                while i < bytes.len() && bytes[i] != q {
                    i += 1;
                }
                i += 1; // 跳过闭合引号（否则死循环重入本臂，吞掉后续扫描）
            }
            b'>' => {
                // fd 复制（`N>&M` / `>&M`）不算文件重定向；其余 `>` ⇒ 文件重定向。
                let next_amp = i + 1 < bytes.len() && bytes[i + 1] == b'&';
                if !next_amp {
                    return true;
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    false
}

/// 重定向目标是否越界（`>` 后同 token 余部或下一 token）。
fn redirect_target_out_of_scope(segment: &str) -> bool {
    for token in segment.split_whitespace() {
        if is_fd_dup(token) {
            continue;
        }
        if let Some(pos) = token.find('>') {
            let target = token[pos + 1..]
                .trim_start_matches('>')
                .trim_start_matches('&');
            if !target.is_empty() {
                return scope_is_outside(target);
            }
        }
    }
    // 目标独立成 token：找 `>` token 的下一个。
    let tokens: Vec<&str> = segment.split_whitespace().collect();
    for (i, token) in tokens.iter().enumerate() {
        if (*token == ">" || *token == ">>")
            && let Some(next) = tokens.get(i + 1)
        {
            return scope_is_outside(next);
        }
    }
    false
}

/// 目标是否越界（绝对路径 / `..` / `~` / `$VAR`）。
fn scope_is_outside(target: &str) -> bool {
    let t = target.trim_matches(|c| c == '"' || c == '\'');
    t.starts_with('/')
        || t.starts_with('~')
        || t.starts_with('$')
        || t.split('/').any(|p| p == "..")
}

/// 工作目录越界判定（保留 PathSandbox 语义锚点；当前为字符串分析口径）。
#[must_use]
pub fn is_outside_workspace(target: &str, workspace: &Path) -> bool {
    let _ = workspace; // 字符串口径不依赖 workspace 实路径（T3 判定表登记）
    scope_is_outside(target)
}

/// ADR-044 层二：白名单内命令的 flag 级写面否定扫描（宁可误拒，fail-closed）。
///
/// 层一 `assess_bash` 只按**命令位**分类，白名单内命令携带的 flag 级写面会被
/// 误放行（ADR-031 语境有人工审批兜底，plan 模式层二是唯一防线，故必须补）：
/// - `find -delete` / `-exec ...` / `-fprint*`（删除/代执行/写文件）
/// - `awk 'system(' / `open(`（shell 逃逸 / 隐式写重定向）
/// - `sort -o` / `--output`（原地写）
///
/// 注：`xargs` 不在 `READ_COMMANDS` 白名单内，层一 fail-closed 已把一切
/// xargs 用法判写类（plan 模式不支持管道代执行），层二无需再扫。
fn has_flag_level_write(command: &str) -> bool {
    let lower = command.to_lowercase();
    // find 的 flag 级写面。
    if lower.contains("-delete")
        || lower.contains("-exec ")
        || lower.contains("-execdir ")
        || lower.contains("-fprint")
    {
        return true;
    }
    // awk：system() 调用 / open() 重定向写（引号内字符串也扫——宁可误拒）。
    if lower.contains("system(") || lower.contains("open(") {
        return true;
    }
    // sort 的原地写 flag（m-1：token 级判定，`sort -ofile.txt` 粘连形式也命中）。
    // 词首前缀扫 token：`-o` / `-o<arg>`（含 `-o=` 粘连）+ 长形式 `--output` / `--output=`。
    // 注：grep `-o`（only-matching）读类用法会被一并误拒——沿用「宁可误拒」既定口径。
    if lower.split_whitespace().any(|t| {
        (t.starts_with("-o") && !t.starts_with("--"))
            || t == "--output"
            || t.starts_with("--output=")
    }) {
        return true;
    }
    false
}

/// plan 模式 bash 白名单判定（ADR-044，Epic #187 M2-A）。
///
/// 单一判定源 = 层一 `assess_bash`（复用，无平行表）+ 层二 flag 级否定扫描。
/// 返回 `Err(原因)` = 拒绝；拒绝原因供 fail-loud 三语回显选键。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanBashDenial {
    /// 层一判写类（重定向 / 写命令位 / 未知命令 / git 写子命令 / 无法解析）。
    WriteClass,
    /// 层二命中 flag 级写面（`find -delete` / `awk system(` / `sort -o` 等）。
    FlagLevel,
}

/// 判定一条命令在 plan 模式下是否放行；`Err` = 拒绝及原因。
///
/// # Errors
/// 层一写类 ⇒ `WriteClass`；层二 flag 写面 ⇒ `FlagLevel`（宁可误拒）。
pub fn plan_bash_allowed(command: &str) -> Result<(), PlanBashDenial> {
    if assess_bash(command).write_class {
        Err(PlanBashDenial::WriteClass)
    } else if has_flag_level_write(command) {
        // 层一放行但层二命中（白名单内隐性写面）。
        Err(PlanBashDenial::FlagLevel)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-A5-1（T3）：只读对照——读类放行、写类命中。
    #[test]
    fn tc_a5_1_read_vs_write_cells() {
        // 只读：白名单命令。
        for cmd in [
            "ls",
            "cat foo.txt",
            "grep -r pattern .",
            "git status",
            "cat /etc/hostname",
        ] {
            let a = assess_bash(cmd);
            assert!(!a.write_class, "{cmd} 应为只读：{a:?}");
            assert!(!a.out_of_scope, "{cmd} 不应标越界：{a:?}");
        }
        // 写类：重定向 / tee / 写命令 / git 写子命令 / sed -i。
        for cmd in [
            "echo hi > out.txt",
            "echo hi >> out.txt",
            "tee f.txt",
            "rm -rf build",
            "touch a b",
            "mkdir -p x/y",
            "git commit -m x",
            "git push",
            "sed -i s/a/b f.txt",
        ] {
            let a = assess_bash(cmd);
            assert!(a.write_class, "{cmd} 应为写类：{a:?}");
        }
        // fd 复制不算文件重定向：`cmd 2>&1` 仍按命令本体分类。
        let a = assess_bash("ls 2>&1");
        assert!(!a.write_class, "ls 2>&1 应为只读：{a:?}");
    }

    /// ADR-044 M2-A：plan 白名单判定（层一复用 + 层二 flag 否定）。
    #[test]
    fn adr044_plan_bash_allowlist() {
        // AC-1：层一只读放行（含 git 只读子命令、管道只读链）。
        for cmd in [
            "ls",
            "cat foo.txt",
            "grep -r pattern .",
            "git status",
            "git log --oneline",
            "find . -name x",
            "ls | wc -l",
            "rg foo src/",
        ] {
            assert!(plan_bash_allowed(cmd).is_ok(), "{cmd} 应放行");
        }
        // AC-2：层一写类拒（原因 = WriteClass）。
        for cmd in [
            "echo hi > out.txt",
            "rm -rf build",
            "touch a",
            "git commit -m x",
            "sed -i s/a/b f.txt",
            "someunknownutil --flag",
            "echo \"unclosed",
        ] {
            assert_eq!(
                plan_bash_allowed(cmd),
                Err(PlanBashDenial::WriteClass),
                "{cmd}"
            );
        }
        // AC-3：层二 flag 级写面拒（层一误放行的真实缺口）。
        for cmd in [
            "find . -name x -delete",
            "find . -exec rm {} \\;",
            "find . -fprint out.txt",
            "awk '{system(\"rm x\")}' f.txt",
            "awk 'BEGIN{open(\"o.txt\",\"w\")}'",
            "sort -o out.txt in.txt",
            "sort --output=f.txt in.txt",
            // m-1 回归：粘连形式（flag 与参数无空格）此前被层一放行。
            "sort -ofile.txt in.txt",
            "sort -o=out.txt in.txt",
        ] {
            assert_eq!(
                plan_bash_allowed(cmd),
                Err(PlanBashDenial::FlagLevel),
                "{cmd} 应被层二拒"
            );
        }
        // xargs 一律层一拒（不在 READ_COMMANDS，fail-closed 白名单口径）。
        assert_eq!(
            plan_bash_allowed("ls | xargs rm"),
            Err(PlanBashDenial::WriteClass)
        );
        assert_eq!(
            plan_bash_allowed("ls | xargs wc -l"),
            Err(PlanBashDenial::WriteClass)
        );
        // 层二不误伤：awk 无 system( / 普通 sort。
        assert!(plan_bash_allowed("awk '{print $1}' f.txt").is_ok());
        assert!(plan_bash_allowed("sort in.txt").is_ok());
    }

    /// TC-A5-2（T3）：未知命令按写类（fail-closed）；越界向量逐格。
    #[test]
    fn tc_a5_2_fail_closed_and_out_of_scope() {
        // 未知命令 ⇒ 写类（fail-closed）。
        assert!(assess_bash("someunknownutil --flag").write_class);
        // 无法解析（引号不平衡）⇒ 写类。
        assert!(assess_bash("echo \"unclosed").write_class);
        // 越界：绝对路径 / .. / ~ / $VAR / $() 子壳 / cd 出界后写。
        for cmd in [
            "echo hi > /etc/hosts",
            "echo hi > ../x.txt",
            "echo hi > ~/x.txt",
            "echo hi > $HOME/x.txt",
            "rm -rf /tmp/x",
            "cp a /etc/hosts",
            "cd /tmp && touch x",
            "tee $(pwd)/f.txt",
        ] {
            let a = assess_bash(cmd);
            assert!(a.write_class, "{cmd} 应为写类：{a:?}");
            assert!(a.out_of_scope, "{cmd} 应标越界：{a:?}");
        }
        // 读类边界：sed 无 -i / git 只读子命令 / 管道只读链。
        for cmd in ["sed s/a/b f.txt", "git log --oneline", "find . -name x"] {
            assert!(!assess_bash(cmd).write_class, "{cmd} 应为只读");
        }
        // cd 无目标 / cd 界内：不标越界。
        assert!(!assess_bash("cd").out_of_scope);
        assert!(!assess_bash("cd build && ls").out_of_scope);
        // 多段：只读段 + 写段混合。
        let a = assess_bash("ls; rm x");
        assert!(a.write_class && !a.out_of_scope);
        // 引号内 `>` 不算重定向（粗粒度接受面）。
        let a = assess_bash("grep \"a>b\" file");
        assert!(!a.write_class, "引号内 > 不触发：{a:?}");
        // fd 变体：>&2 / 2>/dev/null 区分。
        assert!(!assess_bash("ls >&2").write_class);
        assert!(assess_bash("ls 2>/dev/null").write_class);
        // is_outside_workspace 公开口径（workspace 无关的字符串判定）。
        assert!(is_outside_workspace(
            "/etc/hosts",
            std::path::Path::new("/ws")
        ));
        assert!(!is_outside_workspace(
            "out.txt",
            std::path::Path::new("/ws")
        ));
        // 引号段跳过后仍能定位段外重定向。
        let a = assess_bash("echo \"x\" > out.txt");
        assert!(a.write_class, "引号后的重定向应命中：{a:?}");
        // 空段（连续分隔符）容忍；fd 复制 + 文件重定向混合。
        let a = assess_bash("ls;;rm x");
        assert!(a.write_class && !a.out_of_scope, "空段不误判越界：{a:?}");
        let a = assess_bash("ls 2>&1 > x.txt");
        assert!(
            a.write_class && !a.out_of_scope,
            "fd 复制 + 界内重定向：{a:?}"
        );
        // 空串 fail-closed。
        assert!(assess_bash("   ").write_class);
        // 界内写：写类但非越界。
        let a = assess_bash("rm -rf build");
        assert!(a.write_class && !a.out_of_scope, "界内写：{a:?}");
        // 读类带绝对路径：只读放行（F9：bash 读不受沙箱约束）。
        let a = assess_bash("cat /etc/hostname");
        assert!(!a.write_class && !a.out_of_scope);
    }
}

/// 命令位是否**已知**（读白名单或写表命中——#206 T1 供 Lane 分类消费：
/// 未知命令位不可静态判定可逆性 ⇒ fail-closed 归 Lane B）。
#[must_use]
pub fn head_is_known(command: &str) -> bool {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return false;
    }
    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    let head = tokens[0].trim_start_matches('(').trim_end_matches(';');
    if head == "git" {
        return true; // git 子命令读写分类已由 assess_bash 覆盖
    }
    READ_COMMANDS.contains(&head) || WRITE_COMMANDS.contains(&head)
}
