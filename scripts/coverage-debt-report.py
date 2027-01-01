#!/usr/bin/env python3
# ============================================================================
# coverage-debt-report.py —— M7（Issue #170 / AC-10）覆盖债务报告
#
# 输入（三选一，互斥）：
#   --profdata FILE   llvm-cov profdata（缺省 target/llvm-cov-target/sox.bot.profdata）：
#                     脚本内部对同一 profdata 产出 **lcov 与 export JSON 双路**，
#                     交叉比对后出报告（默认模式，双路为本脚本现生成，无外部输入）。
#   --lcov F --json F2  fixture 模式（TC-M7 变异入口）：直接给两路输入做交叉比对。
#                     **必须成对给齐**，缺一 fail-closed（单路即绕过交叉的后门，不留）。
# 处理：两路各自提取「未覆盖行集」，**逐文件集合必须相等**——
#   - lcov 路：llvm-cov 官方 gcov 层逐行发射（LineCoverageStats 遍历，DA:l,count）；
#   - JSON 路：export JSON segments 按上游 LineCoverageStats 语义（LLVM
#     CoverageMapping.cpp:1571， faithful port）独立推导。
#   两条独立代码路径对同一数据发射 ⇒ 任一路被篡改/丢失（TC-M7-2「漏报」）⇒
#   交叉不一致 ⇒ 红。单侧篡改两路同一致的伪造不在威胁模型内（fixture 入口为
#   本仓测试专用；真实模式两路同源自一份 profdata）。
# 分类：未覆盖行按错误路径形态分类（判别子对齐 issue-170 §4.3 枚举）：
#   MapErr（行含 .map_err()）/ ErrArm（行含 => Err()）/
#   UnwrapOr（unwrap_or|.unwrap()|.expect()）/ Other（行尾 ? 传播）；
#   其余未覆盖行不计入点名清单，只计入 non_error 汇总。
# fail-closed：
#   R1 工具失败 / 输入缺失 / 为空 / 无 SF 段 → rc=1 点名原因；
#   R2 SF 不在 git 跟踪的 crates/*/src/*.rs 面（排除清单后）/ 文件不在工作树 → rc=1；
#   R3 期望面文件缺失于 SF 集（整段删除式漏报）→ rc=1；
#   R4 双路未覆盖行集不一致（删行/删段/截断式漏报）→ rc=1；
#   R5 lcov 段缺 LF 行 / DA 行非法 → rc=1（结构损坏）。
# 输出：`file:line kind` 点名清单 + SUMMARY 行；--out 同源落盘。
# ============================================================================
import argparse
import json
import os
import re
import subprocess
import sys
import tempfile

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DEFAULT_PROFDATA = os.path.join(REPO, "target/llvm-cov-target/sox.bot.profdata")
IGNORE_FILE = os.path.join(REPO, "scripts/coverage-ignore.txt")


def fail(msg: str) -> "None":
    print(f"coverage-debt: **fail-closed**：{msg}", file=sys.stderr)


def load_ignore_regex():
    if not os.path.isfile(IGNORE_FILE):
        return None
    pats = []
    with open(IGNORE_FILE, encoding="utf-8") as fh:
        for raw in fh:
            pat = raw.strip()
            if not pat or pat.startswith("#"):
                continue
            pats.append(pat)
    return "|".join(pats) if pats else None


def git_tracked_sources():
    out = subprocess.run(
        ["git", "-C", REPO, "ls-files", "crates/*/src/*.rs"],
        capture_output=True, text=True, check=False,
    ).stdout
    return sorted({ln for ln in out.splitlines() if ln})


def has_executable_code(rel_path: str) -> bool:
    """该源文件里有没有会被 llvm-cov 记录区域的代码？

    **为什么需要这条**：`crates/core/src/project/mod.rs` 这类**纯重导出**文件
    只有 `pub mod` / `pub use`，没有任何 `fn` / `impl` / `struct` 的可执行体 ⇒
    LLVM 不生成任何 region ⇒ 该文件**永远不出现在 SF 集里**。若把它算进期望面，
    R3 就会把它判成「整段漏报」→ 恒定假红（实测：TC-M7 ④ 因此红）。

    判据取「文件里有没有 `fn` 声明」——保守（宁可多留一个文件进期望面，也不
    放过真有代码的文件）。**这是放宽 R3 的唯一一处**，所以：
      · 只跳过**完全没有 `fn`** 的文件（有 `fn` 就必须出现在 SF 集里，仍会被 R3 抓）；
      · 跳过时把文件名打印出来（可诊断，不是静默）；
      · 与 `git ls-files crates/*/src/*.rs` 的「面」是两件事：面仍是 git 面，
        期望面 = 面里**有可执行代码**的那些。
    """
    path = os.path.join(REPO, rel_path)
    try:
        with open(path, encoding="utf-8", errors="replace") as fh:
            for line in fh:
                # 先剥行注释（`//` 之后），避免注释里提到 `fn` 就误判为有代码。
                # 再按**词边界**找 `fn`（`fn` / `pub fn` / `async fn` / `unsafe fn` 都命中）。
                code = line.split("//", 1)[0]
                if re.search(r"\bfn\b", code):
                    return True
    except OSError:
        return True  # 读不到 ⇒ 保守：留在期望面里（让 R2/R3 去报）
    return False


def is_test_only_module(rel_path: str) -> bool:
    """该文件是否**纯测试模块**（只被 `#[cfg(test)]` 通过 `#[path]` 引入）？

    判据取**文件名以 `_tests.rs` 结尾**——这是本仓 `#[path = "<name>_tests.rs"]`
    + `#[cfg(test)] mod tests;` 的约定（如 `runtime/src/assembly_tests.rs`）。
    这类文件在非测试构建里根本不编译 ⇒ LLVM 不生成 region ⇒ 永远不在 SF 集。

    与 `has_executable_code` 的分工：那个看「有没有 fn」（纯重导出/`mod.rs`），
    这个看「是不是只有 `#[cfg(test)]` 才编的测试文件」——它有 `fn`（`#[test] fn`）
    ⇒ 前一条判据拦不住它（实测 `assembly_tests.rs` 因此被判整段漏报）。
    """
    return os.path.basename(rel_path).endswith("_tests.rs")


def expect_face():
    regex = load_ignore_regex()
    files = git_tracked_sources()
    if regex:
        rx = re.compile(regex)
        files = [f for f in files if not rx.search(f)]
    # 纯重导出文件（无 fn）不进期望面：LLVM 不为它生成 region ⇒ 永远不在 SF 集。
    skipped = [f for f in files if not has_executable_code(f)]
    for f in skipped:
        print(f"coverage-debt: 期望面跳过无可执行代码的文件（LLVM 无 region）：{f}",
              file=sys.stderr)
    # 纯测试模块（`*_tests.rs`，只被 `#[cfg(test)] #[path]` 引入）同理不进期望面。
    testonly = [f for f in files if f not in set(skipped) and is_test_only_module(f)]
    for f in testonly:
        print(f"coverage-debt: 期望面跳过纯测试模块（#[cfg(test)] 才编，LLVM 无 region）：{f}",
              file=sys.stderr)
    files = [f for f in files if f not in set(skipped) and f not in set(testonly)]
    if not files:
        fail("期望文件面为空（git ls-files crates/*/src/*.rs 过滤后）")
    return None, files


def norm_path(p: str) -> str:
    """SF/JSON 文件路径 → 仓库相对路径。"""
    if p.startswith(REPO + "/"):
        return p[len(REPO) + 1:]
    i = p.find("/crates/")
    if i >= 0:
        return p[i + 1:]
    return p


def llvm_cov_report(fmt: str, profdata: str, out_path: str, ignore_regex) -> bool:
    cmd = ["cargo", "llvm-cov", "report", f"--{fmt}", "--output-path", out_path]
    if ignore_regex:
        cmd += ["--ignore-filename-regex", ignore_regex]
    r = subprocess.run(cmd, cwd=REPO, capture_output=True, text=True, check=False)
    if r.returncode != 0:
        fail(f"llvm-cov report --{fmt} 失败（rc={r.returncode}）：{r.stderr.strip()[:400]}")
        return False
    return True


def parse_lcov_uncovered(path: str):
    """lcov → (per-file uncovered line set, sf_paths)。同时做 R5 结构校验。"""
    unc = {}
    sf_seen = []
    sf = None
    da_lines = set()
    da_hit = set()
    has_lf = False
    for raw in open(path, encoding="utf-8", errors="replace"):
        ln = raw.rstrip("\n")
        if ln.startswith("SF:"):
            if sf is not None:
                fail(f"SF 嵌套（上一段未以 end_of_record 收口）")
                return None, None
            sf = norm_path(ln[3:])
            sf_seen.append(sf)
            unc.setdefault(sf, set())
            da_lines = set()
            da_hit = set()
            has_lf = False
        elif ln.startswith("DA:") and sf is not None:
            parts = ln[3:].split(",")
            try:
                no, hits = int(parts[0]), int(parts[1])
            except (ValueError, IndexError):
                fail(f"{sf} 段 DA 行非法（{ln[:40]}）")
                return None, None
            if no < 1 or hits < 0:
                fail(f"{sf} 段 DA 行非法（line={no} count={hits}）")
                return None, None
            da_lines.add(no)
            if hits > 0:
                da_hit.add(no)
        elif ln.startswith("LF:") and sf is not None:
            has_lf = True
        elif ln == "end_of_record":
            if sf is None:
                fail("end_of_record 出现在 SF 段之外")
                return None, None
            if not has_lf:
                fail(f"{sf} 段缺 LF 行（lcov 结构损坏）")
                return None, None
            unc[sf] = da_lines - da_hit
            sf = None
    if sf is not None:
        fail("lcov 以 SF 段中途截断（缺 end_of_record）")
        return None, None
    if not sf_seen:
        fail("lcov 无任何 SF 段（空报告）")
        return None, None
    return unc, sf_seen


def uncovered_from_segments(segs):
    """Faithful port of LLVM LineCoverageStats（CoverageMapping.cpp:1571）。"""
    byline = {}
    for s in segs:
        byline.setdefault(s[0], []).append(s)
    if not byline:
        return set()
    unmapped = set()
    wrapped = None
    for line in range(min(byline), max(byline) + 1):
        lsegs = byline.get(line, [])
        minrc = 0
        for s in lsegs:
            if (not s[5]) and s[3] and s[4] and minrc < 2:
                minrc += 1
        start_skipped = bool(lsegs) and (not lsegs[0][3]) and lsegs[0][4]
        mapped = (not start_skipped) and ((wrapped is not None and wrapped[3]) or minrc > 0)
        if not mapped:
            mapped = mapped or any(s[4] and s[3] for s in lsegs)
        if mapped:
            ec = wrapped[2] if wrapped is not None else 0
            if minrc:
                for s in lsegs:
                    if (not s[5]) and s[3] and s[4]:
                        ec = max(ec, s[2])
            if ec == 0:
                unmapped.add(line)
        wrapped = lsegs[-1] if lsegs else wrapped
    return unmapped


def parse_json_uncovered(path: str):
    """export JSON → per-file uncovered line set（segments 独立推导）。"""
    with open(path, encoding="utf-8") as fh:
        d = json.load(fh)
    data = d.get("data") or []
    if not data or "files" not in data[0]:
        fail("export JSON 结构异常（缺 data[0].files）")
        return None
    unc = {}
    for f in data[0]["files"]:
        fn = f.get("filename")
        if not fn:
            fail("export JSON 文件条目缺 filename")
            return None
        segs = f.get("segments") or []
        for s in segs:
            if not isinstance(s, list) or len(s) < 6:
                fail(f"{fn} 的 segment 形态异常（{str(s)[:60]}）")
                return None
        unc[norm_path(fn)] = uncovered_from_segments(segs)
    return unc


def cross_check(lcov_unc, sf_seen, json_unc, expect, full_mode):
    """R2/R3/R4：git 面双向 + 双路一致性。返回 True=通过。

    full_mode=True（真实 profdata 模式）：git 期望面双向断言生效（SF ⊆ git 面
    且 git 面 ⊆ SF；fixture 文件面是子集，无法过全量双向 ⇒ 该断言仅真实模式生效）。
    full_mode=False（fixture 模式）：只做双路逐文件交叉一致性 + SF 存在性。
    """
    ok = True
    sf_set = set(sf_seen)
    if full_mode:
        for f in sf_set:
            if f not in set(expect):
                fail(f"SF 不在 git 跟踪的 crates/*/src/*.rs 面（排除清单后）：{f}")
                ok = False
        if not ok:
            return False
        missing = [f for f in expect if f not in sf_set]
        if missing:
            for f in missing[:5]:
                fail(f"期望面文件缺失于 SF 集（整段漏报）：{f}")
            if len(missing) > 5:
                fail(f"……另有 {len(missing) - 5} 个")
            ok = False
    for f in sf_set:
        if not os.path.isfile(os.path.join(REPO, f)):
            fail(f"SF 文件不在工作树：{f}")
            ok = False
    if set(json_unc) != sf_set:
        only_json = sorted(set(json_unc) - sf_set)[:5]
        only_sf = sorted(sf_set - set(json_unc))[:5]
        fail(f"双路文件面不一致：仅 JSON={only_json} 仅 lcov={only_sf}")
        ok = False
    if not ok:
        return False
    for f in sorted(sf_set):
        if lcov_unc.get(f, set()) != json_unc.get(f, set()):
            a = sorted(lcov_unc.get(f, set()) - json_unc.get(f, set()))[:8]
            b = sorted(json_unc.get(f, set()) - lcov_unc.get(f, set()))[:8]
            fail(f"双路未覆盖行集不一致（漏报即红）：{f} 仅lcov={a} 仅json={b}")
            ok = False
    return ok


def kind_of(line: str):
    if ".map_err(" in line:
        return "MapErr"
    if "=> Err(" in line:
        return "ErrArm"
    if "unwrap_or" in line or ".unwrap()" in line or ".expect(" in line:
        return "UnwrapOr"
    if re.search(r"\?;?\s*$", line):
        return "Other"
    return None


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--profdata", default=None)
    ap.add_argument("--lcov", default=None)
    ap.add_argument("--json", default=None)
    ap.add_argument("--out", default=None)
    args = ap.parse_args()

    ignore_regex = load_ignore_regex()
    _, expect = expect_face()
    if expect is None:
        return 1

    tmpdir = tempfile.mkdtemp(prefix="coverage-debt.")
    tmp_lcov = os.path.join(tmpdir, "report.lcov")
    tmp_json = os.path.join(tmpdir, "report.json")
    try:
        if args.lcov or args.json:
            if not (args.lcov and args.json):
                fail("fixture 模式必须 --lcov 与 --json 成对给齐（单路即绕过交叉的后门）")
                return 1
            lcov_path, json_path = args.lcov, args.json
        else:
            profdata = args.profdata or DEFAULT_PROFDATA
            if not os.path.isfile(profdata) or os.path.getsize(profdata) == 0:
                fail(f"profdata 缺失/为空（{profdata}）——先跑 `bash scripts/gate.sh coverage` 产出")
                return 1
            if not llvm_cov_report("lcov", profdata, tmp_lcov, ignore_regex):
                return 1
            if not llvm_cov_report("json", profdata, tmp_json, ignore_regex):
                return 1
            lcov_path, json_path = tmp_lcov, tmp_json

        lcov_unc, sf_seen = parse_lcov_uncovered(lcov_path)
        if lcov_unc is None:
            return 1
        json_unc = parse_json_uncovered(json_path)
        if json_unc is None:
            return 1
        full_mode = not (args.lcov or args.json)
        if not cross_check(lcov_unc, sf_seen, json_unc, expect, full_mode):
            fail("解析/校验失败（漏报视为报告失败）")
            return 1

        # 分类 + 点名清单
        lines_out = []
        n_kind = {"MapErr": 0, "ErrArm": 0, "UnwrapOr": 0, "Other": 0}
        n_other = 0
        for f in sorted(lcov_unc):
            src_path = os.path.join(REPO, f)
            src = open(src_path, encoding="utf-8", errors="replace").readlines()
            for no in sorted(lcov_unc[f]):
                if 1 <= no <= len(src):
                    k = kind_of(src[no - 1].rstrip("\n"))
                else:
                    k = "Other"
                if k:
                    n_kind[k] += 1
                    lines_out.append(f"{f}:{no} {k}")
                else:
                    n_other += 1
        summary = (
            f"COVERAGE-DEBT-SUMMARY MapErr={n_kind['MapErr']} ErrArm={n_kind['ErrArm']} "
            f"UnwrapOr={n_kind['UnwrapOr']} Other={n_kind['Other']} "
            f"non_error={n_other} files={len(lcov_unc)}"
        )
        body = "\n".join(lines_out + [summary])
        if not lines_out:
            body += "\n（全部错误路径已覆盖：0 处未覆盖行）"
        if args.out:
            with open(args.out, "w", encoding="utf-8") as fh:
                fh.write(body + "\n")
            print(body)
            print(f"coverage-debt: 报告已落盘 {args.out}")
        else:
            print(body)
            print("coverage-debt: 报告完成（--out 可落盘）")
        return 0
    finally:
        for p in (tmp_lcov, tmp_json):
            if os.path.exists(p):
                os.unlink(p)
        os.rmdir(tmpdir)


if __name__ == "__main__":
    sys.exit(main())
