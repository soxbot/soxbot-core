#!/usr/bin/env bash
# ============================================================================
# check-doc-flags.sh —— 文档履约门禁：文档里承诺的旗标必须真的存在（2026-12）
#
# 判据（两条）
# ----
# ① **旗标存在性**：已跟踪的 `*.md` 中，凡以 `soxbot <flag>` 形态出现的长旗标
#    （`--x`），都必须能在 CLI 解析器（`crates/cli/src/args.rs` 的**非测试段**）
#    里找到。
# ② **ADR 索引覆盖率**（2026-12 追加）：`docs/design/decisions/adr-*.md` 的每个
#    文件都必须被 `docs/design/decisions/README.md` 以 `(adr-….md)` 链接一次。
#    理由：实测存量 41 份 ADR 未登记（adr-039/040/049/055–095）——与 ① 同族，
#    「新增 ADR 忘了登记索引」没有错误的代码行，单测看不见。
#
# 为什么需要它（业主 2026-12 实测）
# -------------------------------
# 这轮集中出现一类「**呈现不诚实**」缺陷：文档/界面承诺了代码里并不存在的
# 能力。已实测的两例：
#   · `--from-pi` 在开源前随 pi 耦合一起移除，但产品文档里仍写着它
#     （用户照着敲 ⇒ 未知旗标错误）；
#   · 落地页写「Windows 一行安装」，而当时根本没有 Windows 资产。
# 这类缺陷**没有错误的代码行**（代码是对的，文档是旧承诺）⇒ 行覆盖看不见、
# 单测也不会失败。唯一机械可判的形态就是「文档提到的旗标 ⊆ 解析器接受的旗标」。
#
# 口径（诚实边界，不得读作「文档全对」）
# --------------------------------------
# 只覆盖**旗标名存在性**：文档里写的 `--flag` 不被 `args.rs` 接受 ⇒ 红。
# **不覆盖**：旗标语义/默认值/组合是否与文档描述一致；不覆盖非 `soxbot <flag>`
# 形态的承诺（如「Windows 支持」「Homebrew 一行安装」——那要靠人工或实跑验证）。
#
# 反假守卫（R3 强制，缺一不可）
# ----------------------------
# · `--self-negative`：注入一条不存在的旗标 ⇒ 必须非零退出并指名该文件；
#   同时断言**已知存在的旗标**（`--init`）不误报（判据有鉴别力）。
# · 扫描面为空（0 个 .md 或 0 个已知旗标）⇒ fail-closed（不得「没扫到所以通过」）。
#
# 用法
# ----
#   bash scripts/check-doc-flags.sh                    # 判定
#   bash scripts/check-doc-flags.sh --self-negative    # 反向验证（必跑）
#   bash scripts/check-doc-flags.sh --report           # 只打印已知旗标
#
# 退出码：0 = 无违规；1 = 有违规；2 = 前置不满足（fail-closed）。
# ============================================================================
set -u -o pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR" || exit 2

ARGS_RS="crates/cli/src/args.rs"
MODE="${1:-check}"

# 抽取解析器非测试段里的「旗标形」字符串字面量（`-x` / `--xxx`）。
known_flags() { # $1 = args.rs 路径
  python3 - "$1" <<'PY'
import re, sys, pathlib
src = pathlib.Path(sys.argv[1]).read_text(encoding="utf-8")
cut = src.find("#[cfg(test)]")
if cut > 0:
    src = src[:cut]
out = set()
for m in re.findall(r'"([^"]+)"', src):
    v = m.rstrip("=")
    if re.fullmatch(r"--?[A-Za-z0-9][A-Za-z0-9_-]*", v):
        out.add(v)
for f in sorted(out):
    print(f)
PY
}

# ADR 索引覆盖率（同族缺陷的机械守卫）。
#
# 为什么：本轮系列里反复出现「新增 ADR 却忘了在 README 索引里登记」——
#   实测存量 41 份（adr-039/040/049/055-095）不在索引表里。
#   它与「文档承诺不存在的能力」同族：**没有错误的代码行**，单测看不见。
#
# 判据：docs/design/decisions/adr-*.md 的每一个文件，都必须被
#   docs/design/decisions/README.md 以 (adr-….md) 形态链接一次。
#   反向不查（索引里多出来的链接 = 死链，由人工守）。
adr_index_check() {
  python3 - <<"PYADR"
import glob, pathlib, re
files = {pathlib.Path(f).name for f in glob.glob("docs/design/decisions/adr-*.md")}
readme_p = pathlib.Path("docs/design/decisions/README.md")
if not files or not readme_p.is_file():
    print("__EMPTY_ADR__")
    raise SystemExit(2)
listed = set(re.findall(r"\((adr-[^)]+\.md)\)", readme_p.read_text(encoding="utf-8")))
missing = sorted(files - listed)   # 有文件没登记（前向）
dead = sorted(listed - files)      # 登记了但文件不存在（反向 = 死链）
for m in missing:
    print("missing: " + m)
for d in dead:
    print("dead: " + d)
print("__ADRMISS__%d__ADRDEAD__%d__ADRTOTAL__%d__" % (len(missing), len(dead), len(files)))
PYADR
}

# 扫描已跟踪的 *.md（+ 可选 `DOC_FLAGS_EXTRA` 里的额外文件，供 self-negative 注入）。
# 输出：`<file>:<line>:<flag>` 逐条违规 + 一行 `__SCANNED__..__FLAGS__..__HITS__..`。
scan() { # $1 = 已知旗标文件
  python3 - "$1" <<'PY'
import os, re, subprocess, sys, pathlib
known = {l.strip() for l in pathlib.Path(sys.argv[1]).read_text().splitlines() if l.strip()}
if not known:
    print("__EMPTY_KNOWN__")
    raise SystemExit(2)
files = subprocess.run(["git", "ls-files", "*.md"], capture_output=True, text=True).stdout.split()
extra = [f for f in os.environ.get("DOC_FLAGS_EXTRA", "").split(os.pathsep) if f]
files = files + extra
if not files:
    print("__EMPTY_FILES__")
    raise SystemExit(2)
pat = re.compile(r"soxbot\s+(--[a-z][a-z0-9-]+)")
hits = 0
for f in files:
    try:
        lines = pathlib.Path(f).read_text(encoding="utf-8", errors="ignore").splitlines()
    except OSError:
        continue
    for i, line in enumerate(lines, 1):
        for m in pat.findall(line):
            hits += 1
            if m not in known:
                print(f"{f}:{i}:{m}")
print(f"__SCANNED__{len(files)}__FLAGS__{len(known)}__HITS__{hits}")
PY
}

run_check() { # $1 = args.rs 路径
  local kf tmp out rc violations nfiles nflags nhits count
  kf="$(mktemp -t docflags)"
  tmp="$(mktemp -t docflags-out)"
  trap 'rm -f "$kf" "$tmp"' RETURN
  if [ ! -f "$1" ]; then
    printf 'doc-flags: 解析器源码缺失（%s）→ fail-closed\n' "$1"
    return 2
  fi
  known_flags "$1" >"$kf"
  if [ ! -s "$kf" ]; then
    printf 'doc-flags: 已知旗标集合为空（抽取失败）→ fail-closed\n'
    return 2
  fi
  out="$(scan "$kf" 2>&1)"
  rc=$?
  printf '%s\n' "$out" >"$tmp"
  case "$out" in
    *__EMPTY_KNOWN__*)
      printf 'doc-flags: 已知旗标为空 → fail-closed\n'
      return 2
      ;;
    *__EMPTY_FILES__*)
      printf 'doc-flags: 未发现任何已跟踪 .md（扫描面为空）→ fail-closed\n'
      return 2
      ;;
  esac
  violations="$(grep -v '^__SCANNED__' "$tmp" | grep -v '^doc-flags:' || true)"
  nfiles="$(sed -n 's/.*__SCANNED__\([0-9]*\)__.*/\1/p' "$tmp" | head -1)"
  nflags="$(sed -n 's/.*__FLAGS__\([0-9]*\)__.*/\1/p' "$tmp" | head -1)"
  nhits="$(sed -n 's/.*__HITS__\([0-9]*\).*/\1/p' "$tmp" | head -1)"
  count=0
  if [ -n "$violations" ]; then
    count="$(printf '%s\n' "$violations" | wc -l | tr -d '[:space:]')"
    printf 'doc-flags: 文档承诺了 args.rs 不接受的旗标（%s 处）：\n' "$count"
    printf '%s\n' "$violations" | while IFS= read -r l; do
      printf '  %s\n' "$l"
    done
  fi
  printf 'doc-flags: 扫描 .md=%s ｜ 已知旗标=%s ｜ soxbot <flag> 命中=%s ｜ 违规=%s\n' \
    "${nfiles:-?}" "${nflags:-?}" "${nhits:-?}" "$count"

  # ADR 索引覆盖率（第二判据，见 adr_index_check）——`DOC_FLAGS_SKIP_ADR=1` 供 self-negative
  # 单独隔离第一条判据。
  local adrcount=0 adrdead=0 adrtotal=?
  if [ "${DOC_FLAGS_SKIP_ADR:-0}" != "1" ]; then
    local adrout
    adrout="$(adr_index_check 2>&1)"
    case "$adrout" in
      *__EMPTY_ADR__*) printf 'doc-flags: ADR 目录或 README 缺失 → fail-closed\n'; return 2 ;;
    esac
    adrcount="$(printf '%s\n' "$adrout" | sed -n 's/.*__ADRMISS__\([0-9]*\)__.*/\1/p' | head -1)"
    adrdead="$(printf '%s\n' "$adrout" | sed -n 's/.*__ADRDEAD__\([0-9]*\)__.*/\1/p' | head -1)"
    adrtotal="$(printf '%s\n' "$adrout" | sed -n 's/.*__ADRTOTAL__\([0-9]*\)__.*/\1/p' | head -1)"
    if [ "${adrcount:-0}" -gt 0 ]; then
      printf 'doc-flags: 有 ADR 未登记进 README 索引（%s 份）：\n' "$adrcount"
      printf '%s\n' "$adrout" | grep '^missing: ' | sed 's/^missing: /  /'
    fi
    if [ "${adrdead:-0}" -gt 0 ]; then
      printf 'doc-flags: README 索引里有死链（指向不存在的 ADR，%s 条）：\n' "$adrdead"
      printf '%s\n' "$adrout" | grep '^dead: ' | sed 's/^dead: /  /'
    fi
    printf 'doc-flags: ADR 索引覆盖 %s/%s（未登记=%s ｜ 死链=%s）\n' \
      "$(( ${adrtotal:-0} - ${adrcount:-0} ))" "${adrtotal:-?}" "${adrcount:-0}" "${adrdead:-0}"
  fi

  [ "$count" -eq 0 ] || return 1
  [ "${adrcount:-0}" -eq 0 ] || return 1
  [ "${adrdead:-0}" -eq 0 ] || return 1
  return "${rc}"
}

if [ "$MODE" = "--self-negative" ]; then
  TMPD="$(mktemp -d -t docflags-neg)"
  trap 'rm -rf "$TMPD"' EXIT
  # ① 基线：真实树必须通过（否则对照不可信）。
  if ! run_check "$ARGS_RS" >/dev/null 2>&1; then
    printf 'doc-flags 负例自检失效：真实树基线不是绿 ⇒ 无法证明检出力\n'
    exit 1
  fi
  # ② 注入一条不存在的旗标 ⇒ 必须红，并指名该文件。
  printf 'run soxbot --no-such-flag-xyz to fail\n' >"$TMPD/fake.md"
  neg="$TMPD/neg.out"
  if DOC_FLAGS_EXTRA="$TMPD/fake.md" run_check "$ARGS_RS" >"$neg" 2>&1; then
    printf 'doc-flags 负例自检失效：注入未知旗标却仍 PASS\n'
    exit 1
  fi
  if ! grep -q 'fake.md' "$neg"; then
    printf 'doc-flags 负例自检失效：报红但未指名注入文件\n'
    cat "$neg"
    exit 1
  fi
  # ③ 正向对照：已知存在的旗标不得误报（判据有鉴别力）。
  printf 'run soxbot --init then soxbot --help\n' >"$TMPD/ok.md"
  pos="$TMPD/pos.out"
  if ! DOC_FLAGS_EXTRA="$TMPD/ok.md" run_check "$ARGS_RS" >"$pos" 2>&1; then
    printf 'doc-flags 负例自检失效：真实存在的旗标被误报（判据恒真）\n'
    cat "$pos"
    exit 1
  fi
  # ④ ADR 索引判据的反假：注入一个未登记的 adr-*.md ⇒ 必须红且指名该文件。
  #    用 `DOC_FLAGS_SKIP_ADR` 无关——这一臂直接测 adr_index_check，
  #    故先在临时副本树里造一个 `adr-999-…md`（不改真树）。
  probe="docs/design/decisions/adr-999-selfneg-probe.md"
  trap 'rm -f "docs/design/decisions/adr-999-selfneg-probe.md"; rm -rf "$TMPD"' EXIT
  printf '# ADR-999\n' > "$probe"
  adr_neg="$(adr_index_check 2>&1 || true)"
  rm -f "$probe"
  if ! printf '%s\n' "$adr_neg" | grep -q 'adr-999-selfneg-probe.md'; then
    printf 'doc-flags 负例自检失效：注入未登记 ADR 却未被 adr_index_check 检出\n'
    printf '%s\n' "$adr_neg"
    exit 1
  fi
  # ⑤ 正向对照：真实树 ADR 索引必须全登记（否则 §④ 的检出无意义）。
  adr_pos="$(adr_index_check 2>&1)"
  case "$adr_pos" in
    *__ADRMISS__0__*) : ;;
    *) printf 'doc-flags 负例自检失效：真实树 ADR 索引覆盖不满\n%s\n' "$adr_pos"; exit 1 ;;
  esac
  # ⑥ 反向（死链）判据的反假：在 README 里造一条指向不存在 ADR 的链接 ⇒ 必须报 dead 并指名。
  readme_bak="$TMPD/README.bak"
  cp docs/design/decisions/README.md "$readme_bak"
  trap 'cp "$readme_bak" docs/design/decisions/README.md 2>/dev/null; rm -f "docs/design/decisions/adr-999-selfneg-probe.md"; rm -rf "$TMPD"' EXIT
  printf '\n| x | [adr-999](adr-999-ghost.md) | ghost |\n' >> docs/design/decisions/README.md
  dead_neg="$(adr_index_check 2>&1 || true)"
  cp "$readme_bak" docs/design/decisions/README.md
  if ! printf '%s\n' "$dead_neg" | grep -q 'adr-999-ghost.md'; then
    printf 'doc-flags 负例自检失效：注入死链却未被 adr_index_check 检出\n'
    printf '%s\n' "$dead_neg"
    exit 1
  fi
  case "$dead_neg" in
    *__ADRDEAD__1__*) : ;;
    *) printf 'doc-flags 负例自检失效：注入死链但 ADRDEAD 计数不是 1\n%s\n' "$dead_neg"; exit 1 ;;
  esac
  printf 'doc-flags 负例自检通过（注入未知旗标被检出 + 已知旗标不误报 + 未登记 ADR 被检出 + 死链被检出）\n'
  exit 0
fi

if [ "$MODE" = "--report" ]; then
  kf="$(mktemp -t docflags-r)"
  trap 'rm -f "$kf"' EXIT
  known_flags "$ARGS_RS" >"$kf"
  printf '已知旗标（%s 个）：\n' "$(wc -l <"$kf" | tr -d '[:space:]')"
  cat "$kf"
  exit 0
fi

run_check "$ARGS_RS"
