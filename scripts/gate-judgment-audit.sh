#!/usr/bin/env bash
# gate-judgment-audit.sh — 门禁判定提取面（定稿）+ 四项证据自证
#
# 归属：Issue #69（门禁判定器精度审计）/ TG-1a
#   本片只交付：提取面脚本 + 四项证据
#     ① 超集自证（旧面 ∖ 定稿面 = ∅）  ② 族计数 + 并集 N
#     ③ 每文件命中数（含 0 命中）        ④ 金丝雀反向探针（--canary）
#   审计表文档与 §4.6 空边界声明回写由 TG-1b 承接。
#
# 用法：
#   scripts/gate-judgment-audit.sh            # 打印证据 ①②③ + 差异登记（候选→定稿，逐条理由）
#   scripts/gate-judgment-audit.sh --canary   # 证据 ④：金丝雀反向探针（临时目录，跑完即删）
#
# 盘查面：`git ls-files 'scripts/*.sh'` 全量（**含本脚本自身，不排除任何文件**）。
# 退出码：0 = 全部断言通过；1 = 断言失败（超集被破坏 / 金丝雀缺族 / 面外入面）。

set -uo pipefail

ROOT="$(git rev-parse --show-toplevel)"
cd "$ROOT" || exit 1

WORK="$(mktemp -d)"
cleanup() { rm -rf "$WORK"; }
trap cleanup EXIT

# ── 候选七族（逐字取自 Issue #69 §13「提取面（七族候选）」）────────────────
# 仅用于「旧面」与超集自证；盘查口径以定稿族 F1–F9 为准。
C1='(^|[^[:alnum:]_])grep([[:space:]]|$)'
C2='\[\[?[[:space:]]|(^|[^[:alnum:]_-])-(eq|ne|lt|gt|ge|le)([^[:alnum:]_]|$)'
C3='(^|[[:space:]])case[[:space:]].*[[:space:]]in([[:space:]]|$)'
C4='command[[:space:]]+-v|type[[:space:]]+-[pP]'
C5='(^|[;|&(]|&&|\|\||then|do|else|elif|if|while|!)[[:space:]]+test[[:space:]]'
C6='(^|[^[:alnum:]_-])(cmp|diff)([[:space:]]|$)'
C7='(^|[^[:alnum:]_-])kill[[:space:]]+-0|kill[[:space:]]+-s[[:space:]]+0'
CAND="${C1}|${C2}|${C3}|${C4}|${C5}|${C6}|${C7}"

# ── 定稿族：F1–F7 = 候选（唯 F5 加宽），F8/F9 为新增；理由见「差异登记」──────
F1="$C1"
F2="$C2"
F3="$C3"
F4="$C4"
F5='(^|[;|&(]|&&|\|\||then|do|else|elif|if|while|!)[[:space:]]*test[[:space:]]'
F6="$C6"
F7="$C7"
F8='(^|[;|&(]|&&|\|\||then|do|else|elif|if|while|until)[[:space:]]*\(\('
F9='(^|[[:space:];|&(])until([[:space:]]|$)'
FIN="${F1}|${F2}|${F3}|${F4}|${F5}|${F6}|${F7}|${F8}|${F9}"

# ── ★A/B 形态规则（Issue #69 TG-2，收紧版；`--forms` 专用）──────────────────
#   A = 断言**绑定具体仓库构造**（四形态之一）；B = **能力/进程存活探测**（不绑定构造）。
#   ★D-5（真缺陷；样例 `check-deps.sh:81`）：`-[fdes]` 原判据过宽 ⇒ `sed -e 's/…/'` /
#     `grep -e PAT` 的**选项**被误判为文件测试。FR_FTEST 收紧为「**条件位置**」：
#     `-[fdes]` 必须出现在 `[` / `[[` / `test` / `!` 的**同一表达式内**（其间不得出现 `]`）。
FR_PATH='(^|[^[:alnum:]_-])(scripts|crates|docs|proto)/|(^|[^[:alnum:]_-])(AGENTS\.md|Cargo\.toml)([^[:alnum:]_]|$)'
FR_FTEST='(^|[^[:alnum:]_])(\[|\[\[|!|test)[[:space:]]+[^]]*-[fdes]([[:space:]]|$)'
FR_F6='(^|[^[:alnum:]_-])(cmp|diff)([[:space:]]|$)'
FR_F3='(^|[[:space:]])case[[:space:]].*[[:space:]]in([[:space:]]|$)'
FR_B='(^|[^[:alnum:]_-])(command[[:space:]]+-v|type[[:space:]]+-[pP])|(^|[^[:alnum:]_-])kill[[:space:]]+(-0|-s[[:space:]]+0)'
# D-5 的**过宽原判据**（仅供测试做成对对照，**不**参与分类）
FR_LOOSE='(^|[^[:alnum:]_-])-[fdes]([[:space:]]|$)'

# 单行分类：置全局 FR_CLS（A|B|-）。注释行与空行一律 `-`（§5.23 的 P1：注释不参与判定）。
fr_class_line() { # $1=行文本
  local line="${1}" trimmed
  trimmed="${line#"${line%%[![:space:]]*}"}"
  case "${trimmed}" in
  \#* | '')
    FR_CLS='-'
    return 0
    ;;
  esac
  if [[ ${line} =~ ${FR_PATH} ]] || [[ ${line} =~ ${FR_FTEST} ]] ||
    [[ ${line} =~ ${FR_F6} ]] || [[ ${line} =~ ${FR_F3} ]]; then
    FR_CLS='A'
  elif [[ ${line} =~ ${FR_B} ]]; then
    FR_CLS='B'
  else
    FR_CLS='-'
  fi
  return 0
}

# --forms：对**定稿面**（F1–F9）逐行分类，输出 `file:lineno:A|B` + SUMMARY
forms_face() {
  local rec f ln content a=0 b=0 n=0 files
  files="$(surface_files | LC_ALL=C wc -l | tr -d ' ')"
  while IFS= read -r rec; do
    [ -n "${rec}" ] || continue
    f="${rec%%:*}"
    rec="${rec#*:}"
    ln="${rec%%:*}"
    content="${rec#*:}"
    fr_class_line "${content}"
    case "${FR_CLS}" in
    A)
      a=$((a + 1))
      printf '%s:%s:A\n' "${f}" "${ln}"
      ;;
    B)
      b=$((b + 1))
      printf '%s:%s:B\n' "${f}" "${ln}"
      ;;
    *) n=$((n + 1)) ;;
    esac
  done <<<"$(surface_files | extract "${FIN}")"
  printf 'JUDGMENT FORMS SUMMARY  a=%s b=%s neither=%s files=%s rc=0\n' "${a}" "${b}" "${n}" "${files}"
  return 0
}

# --classify-override：打印 **K6 覆盖项**（K6 命中且被 C 启发式认定者）的 `file:var:-op lit` 清单
#   与 --classify **共用同一 awk 程序与同一 K6 表**（单一真相源）⇒ 二者不可能语义分歧。
#   用途：让「登记覆盖启发式」这件事**必须被登记到审计表**（否则 TC-G-1 的集合相等断言转红）。
classify_override() {
  local dir awkf outf k6 f n out
  dir="$(cd "$(dirname "$0")" && pwd)"
  awkf="$(mktemp)" || return 1
  outf="$(mktemp)" || { rm -f "$awkf"; return 1; }
  classify_awk >"$awkf"
  k6="$(classify_k6)"
  while IFS= read -r f; do
    [ -n "${f}" ] || continue
    "${dir}/run-with-timeout.sh" 30 awk -v k6="${k6}" -f "${awkf}" "${f}" "${f}" >>"${outf}" || {
      printf 'FAIL  分类：%s（超时或 awk 失败）\n' "${f}"
      rm -f "${awkf}" "${outf}"
      return 1
    }
  done < <(surface_files)
  out="$(LC_ALL=C awk -F: '$NF == "K6o" {b = $1; sub(/^scripts\//, "", b); print b ":" $3 ":" $(NF - 1)}' "${outf}" | LC_ALL=C sort -u)"
  n="$(printf '%s\n' "${out}" | LC_ALL=C grep -c . || true)"
  printf '%s\n' "${out}" | LC_ALL=C grep . || true
  printf 'JUDGMENT CLASSIFY-OVERRIDE SUMMARY  overrides=%s；须与 docs/agents/gate-judgment-audit.md 的 §4.1 登记集合逐项相等\n' "${n}"
  rm -f "${awkf}" "${outf}"
  return 0
}

# --forms-loose：用 **D-5 过宽原判据**（FR_LOOSE）分类 stdin（A|-）+ SUMMARY
#   用途：① 诊断「收紧前排除了哪些行」 ② 供 TC-G-2 ③ 做**两侧都走仓内分类器**的成对对照
#   （同时使 FR_LOOSE 成为**被真正使用**的常量，消除 SC2034）
forms_loose() {
  local line a=0 n=0
  while IFS= read -r line || [ -n "${line}" ]; do
    if [[ ${line} =~ ${FR_LOOSE} ]]; then
      printf 'A\n'
      a=$((a + 1))
    else
      printf -- '-\n'
      n=$((n + 1))
    fi
  done
  printf 'JUDGMENT FORMS-LOOSE SUMMARY  a=%s neither=%s rc=0\n' "${a}" "${n}"
  return 0
}

# --forms-stdin：stdin 每行 ⇒ 一行分类（A|B|-）+ SUMMARY（供测试做逐条/成对断言）
forms_stdin() {
  local line a=0 b=0 n=0
  while IFS= read -r line || [ -n "${line}" ]; do
    fr_class_line "${line}"
    printf '%s\n' "${FR_CLS}"
    case "${FR_CLS}" in
    A) a=$((a + 1)) ;;
    B) b=$((b + 1)) ;;
    *) n=$((n + 1)) ;;
    esac
  done
  printf 'JUDGMENT FORMS SUMMARY  a=%s b=%s neither=%s rc=0\n' "${a}" "${b}" "${n}"
  return 0
}

# 盘查面文件列表（git 跟踪的全部 scripts/*.sh）
surface_files() { git ls-files 'scripts/*.sh'; }

# 提取：stdin 收文件列表，输出 `file:lineno:content`
extract() { # $1 = ERE
  local pat="$1" f
  while IFS= read -r f; do
    grep -nE -- "$pat" "$f" | sed "s|^|${f}:|"
  done
}

# 逐族计数：对每个文件 `grep -cE` 后求和
count_family() { # $1 = ERE
  local pat="$1" f c total=0
  while IFS= read -r f; do
    c=$(grep -cE -- "$pat" "$f" || true)
    total=$((total + c))
  done
  printf '%s\n' "$total"
}

usage() {
  cat <<'USAGE'
用法：
  scripts/gate-judgment-audit.sh            证据 ①②③ + 差异登记
  scripts/gate-judgment-audit.sh --canary   证据 ④ 金丝雀反向探针（临时目录，跑完即删）
  scripts/gate-judgment-audit.sh --forms    A/B 形态分类（**A 类清单唯一来源**）：逐行 `file:line:A|B` + SUMMARY
  scripts/gate-judgment-audit.sh --forms-stdin   stdin 每行 ⇒ 一行分类（A|B|-）+ SUMMARY（供逐条/成对断言）
  scripts/gate-judgment-audit.sh --forms-loose   stdin 每行 ⇒ 用 **D-5 过宽原判据**分类（A|-）+ SUMMARY（成对对照/诊断）
  scripts/gate-judgment-audit.sh --classify-override  K6 **覆盖项**清单（可问责面；须与审计表 §4.1 相等）
USAGE
}

main() {
  local rc=0

  echo "══ ① 超集自证：旧面 ∖ 定稿面 = ∅ ═════════════════════════════════════"
  surface_files | extract "$CAND" | sort >"$WORK/old.txt"
  surface_files | extract "$FIN" | sort >"$WORK/final.txt"
  local old_n final_n only_old
  old_n=$(wc -l <"$WORK/old.txt")
  final_n=$(wc -l <"$WORK/final.txt")
  only_old=$(comm -23 "$WORK/old.txt" "$WORK/final.txt" | wc -l)
  printf '旧面（§13 七族候选）行数 = %s\n' "$old_n"
  printf '定稿面（F1–F9）行数      = %s\n' "$final_n"
  printf '旧面 ∖ 定稿面（comm -23）= %s   ← 必须为 0\n' "$only_old"
  if [ "$only_old" -eq 0 ]; then
    printf '结论：超集成立（PASS）\n'
  else
    printf '结论：超集被破坏（FAIL）\n'
    comm -23 "$WORK/old.txt" "$WORK/final.txt" | head -20
    rc=1
  fi

  echo "══ ② 族计数 + 并集 N ═════════════════════════════════════════════════"
  local i v c
  for i in 1 2 3 4 5 6 7 8 9; do
    v="F$i"
    c=$(surface_files | count_family "${!v}")
    printf 'F%s = %5s  %s\n' "$i" "$c" "${!v}"
  done
  local union_n
  union_n=$(surface_files | extract "$FIN" | sort -u | wc -l)
  printf '并集 N（sort -u 去重计数）= %s\n' "$union_n"

  echo "══ ③ 每文件命中数（含 0 命中；git ls-files 'scripts/*.sh' 全量）═══════"
  local f n total=0
  while IFS= read -r f; do
    n=$(grep -cE -- "$FIN" "$f" || true)
    total=$((total + n))
    printf '%-46s %s\n' "$f" "$n"
  done < <(surface_files)
  printf '文件数 = %s；逐文件命中合计 = %s\n' "$(surface_files | wc -l)" "$total"

  echo "══ 差异登记（候选 → 定稿，逐条给理由）════════════════════════════════"
  cat <<'DIFFS'
D1  F5：前缀后的 [[:space:]]+ 改为 [[:space:]]*
    理由：候选 ERE 的 ^ 分支要求 test 前至少一个空白 ⇒ 行首命令位置的 test 被漏。
          实测本仓库当前 0 行受影响（N 不变），属潜在漏面；TC-G-11 金丝雀要求命中。
          方向：加宽（超集保持）。
D2  新增 F8：(( )) 作条件
    理由：Issue #69 §4.6 将「(( … )) 作条件」登记为空边界并写明「出现须扩面」；
          算术条件是对数值事实的分支判定（与 F2 的 -eq/-ge/-lt 同类）。
          实测本仓库当前 4 行（真实判定 1 = 金丝雀夹具；另 3 为本脚本 awk 程序文本里的 `((` 条件形态）。方向：加宽。
D3  新增 F9：until 命令位置
    理由：Issue #69 §4.6 将 until 列为待补验证命令项；TC-G-11 金丝雀要求命中。
          until <cond> 的循环条件即判定点。实测本仓库当前 4 行（真实判定 1 = 金丝雀夹具；另 3 为注解/散文文本）。方向：加宽。
DIFFS

  return "$rc"
}

canary() {
  local d="$WORK/canary"
  mkdir -p "$d/scripts"
  local in_file="$d/scripts/canary-in.sh"
  local out_file="$d/scripts/canary-out.sh"

  # 17 类已知判定构造，每行一个（行号 1..17 与 names 数组一一对应）
  cat <<'CANARY_IN' >"$in_file"
grep -q "needle" "$file"
[ -n "$value" ]
[[ "$value" == "expected" ]]
test -f "$path"
case "$mode" in
command -v git >/dev/null
cmp -s "$a" "$b"
diff -u "$a" "$b"
diff -q "$a" "$b"
git diff --quiet
kill -0 "$pid"
[ "$n" -eq 0 ]
[ "$n" -ge 1 ]
[ "$n" -lt 5 ]
[ "$f" -nt "$g" ]
(( n > 0 ))
until read -r line; do :; done
CANARY_IN

  # 面外动作（纯动作条件，非判定构造）⇒ 必须不入面
  cat <<'CANARY_OUT' >"$out_file"
if cp "$src" "$dst"; then :; fi
while mv "$a" "$b"; do :; done
CANARY_OUT

  local names=(
    'grep -q' '[' '[[' 'test' 'case' 'command -v' 'cmp -s' 'diff -u' 'diff -q'
    'git diff --quiet' 'kill -0' '-eq' '-ge' '-lt' '-nt' '(( ))' 'until'
  )

  echo "══ ④ 金丝雀反向探针（临时目录：${d}；跑完即删）═══════════════════════"
  echo "canary-in.sh 行数 = $(wc -l <"$in_file")；canary-out.sh 行数 = $(wc -l <"$out_file")"

  local hits
  hits="$(grep -nE -- "$FIN" "$in_file" | cut -d: -f1)"

  local fail=0 hit=0 i ln
  for i in "${!names[@]}"; do
    ln=$((i + 1))
    if grep -qx -- "$ln" <<<"$hits"; then
      printf 'PASS  行%-3s %s\n' "$ln" "${names[$i]}"
      hit=$((hit + 1))
    else
      printf 'FAIL  行%-3s %s（未命中定稿面）\n' "$ln" "${names[$i]}"
      fail=1
    fi
  done

  local out_n
  out_n="$(grep -cE -- "$FIN" "$out_file" || true)"
  if [ "$out_n" -eq 0 ]; then
    printf 'PASS  面外动作不入面（canary-out.sh 命中 = 0）\n'
  else
    printf 'FAIL  面外动作入面（canary-out.sh 命中 = %s）\n' "$out_n"
    fail=1
  fi

  printf '金丝雀结论：命中 %s/17；面外命中 %s；rc=%s\n' "$hit" "$out_n" "$fail"
  return "$fail"
}

# ── --classify：TG-1b2 分类器（§5.14 / §5.18 / §5.19；断言 ③ 与 ⑤）─────────
# 把每个「数字比较处」归入 K/C 类，并断言：
#   ⑤ 未归类 == 0（反恒真，§5.12.1）   ③ C 类行内无字面量数值比较 == 0（AC-3①）
# ★安全：awk 一律经 run-with-timeout.sh 包裹（移植期曾因 RSTART/RLENGTH 全局覆盖致无限循环）。
# ── K6 登记表：**契约常量**（格式 `<basename>|<变量>|<op>|<字面量>`，';' 分隔）──────────
#  登记 = 声明「该比较是**规格**，不是"仓库计数与被比较的裸数值"」。每条须能回答「为何是规格」。
#  既有 16 条（§5.17 登记，理由见 docs/tasks/issue-69.md §5.1）：check-phasing-consistency.sh 的
#   c1_tri/c1_m1/c5_m1a/c6d_note（判据文本）；negative-tests.sh 的 n18/NL_OUT/NL_LINES/f17/N53_I/
#   N59_WF_TOTAL/N59_AG_TOTAL/h1/rc13_2b（负例期望）；run-with-timeout.sh 的 grace；sync-standard.sh 的 D；
#   run-epic7-acs.sh 的 c。
#  ★S6 验收缺陷 A 后补 15 条（均为**负例期望规格**或**性能规格**，非仓库规模断言）：
#   negative-tests.sh|N65_DT|le|5        性能规格：TC-65-4「完整副本 + 行序判定」≤5s（退化为二次即红）
#   negative-tests.sh|G2_LOOSE_HITS|ge|2 D-5 成对对照规格：**过宽原判据**在同一反向集上须命中 ≥2 行
#   negative-tests.sh|g11_hit|eq|17      金丝雀夹具规格：17 类判定构造须各就各位
#   negative-tests.sh|g11_d1|eq|1        ↑ D1（行首 test）在 canary 中命中恰 1 次
#   negative-tests.sh|g11_d2|eq|1        ↑ D2（`(( ))` 条件）命中恰 1 次
#   negative-tests.sh|g11_d3|eq|1        ↑ D3（行首 until）命中恰 1 次
#   negative-tests.sh|g11_s1|eq|1        夹具源行规格：D1 行首形态在夹具源中**恰 1 行**（防形态被改走样）
#   negative-tests.sh|g11_s2|eq|1        ↑ D2；negative-tests.sh|g11_s3|eq|1  ↑ D3
#   negative-tests.sh|g3_files|ge|2      非真空规格：活的扫描面至少 2 个 *.sh（否则派生断言恒真）
#   negative-tests.sh|g3_init|eq|1       代码结构规格：CHECKED 初值常量赋值恰 1 处
#   negative-tests.sh|g3_step|eq|1       ↑ 累加式恰 1 处；negative-tests.sh|g3_hard|eq|1 ↑ 硬编码恰 1 处（仅初值）
#   negative-tests.sh|g3_face|eq|1       ↑ 扫描面为"活 find"恰 1 处
#   negative-tests.sh|g8_hit_pb|eq|1     判别力规格：合成 `*.pb.rs` 须被排除模式命中（`*.rs` 不得命中）
#
#  ★#87 TW-1 T4 后补 3 条（未归类清零；均为规格/夹具，非仓库规模断言）：
#   negative-tests.sh|D|gt|1         夹具源行规格：TC-26 语义锚期望表（MX_SPEC）中 nlink 单值整数锚的
#                                    claim 子串「gt 1」——被数对象是夹具字面量，非仓库计数
#   smoke.sh|waited|ge|300           性能规格：smoke 冒烟 5 分钟预算看门狗（SMOKE_ASSERT_5_TIMEOUT_5MIN，
#                                    超时即杀即败；300 秒为预算常量，与 run-with-timeout.sh|grace 同型）
#   smoke.sh|waited|le|300           ↑ 同一预算的收尾断言（轮询耗时不得超过 300）
#
#  ★登记优先于启发式：显式登记可覆盖 C 启发式误判（被数对象是夹具/字面量而非仓库规模时）。
classify_k6() {
  printf '%s' 'check-phasing-consistency.sh|c1_tri|eq|3;check-phasing-consistency.sh|c1_m1|eq|1;check-phasing-consistency.sh|c5_m1a|ge|2;check-phasing-consistency.sh|c6d_note|eq|1;negative-tests.sh|n18|ge|2;negative-tests.sh|NL_OUT|eq|2;negative-tests.sh|NL_LINES|eq|1;negative-tests.sh|f17|eq|1;negative-tests.sh|N53_I|lt|4;negative-tests.sh|N59_WF_TOTAL|lt|3;negative-tests.sh|N59_AG_TOTAL|ne|0;negative-tests.sh|h1|eq|1;negative-tests.sh|rc13_2b|eq|7;run-with-timeout.sh|grace|lt|2;sync-standard.sh|D|gt|1;run-epic7-acs.sh|c|le|1;negative-tests.sh|N65_DT|le|5;negative-tests.sh|G2_LOOSE_HITS|ge|2;negative-tests.sh|g11_hit|eq|17;negative-tests.sh|g11_d1|eq|1;negative-tests.sh|g11_d2|eq|1;negative-tests.sh|g11_d3|eq|1;negative-tests.sh|g11_s1|eq|1;negative-tests.sh|g11_s2|eq|1;negative-tests.sh|g11_s3|eq|1;negative-tests.sh|g3_files|ge|2;negative-tests.sh|g3_init|eq|1;negative-tests.sh|g3_step|eq|1;negative-tests.sh|g3_hard|eq|1;negative-tests.sh|g3_face|eq|1;negative-tests.sh|g8_hit_pb|eq|1;negative-tests.sh|D|gt|1;negative-tests.sh|probe_hits|ne|1;negative-tests.sh|run_hits|ne|1;negative-tests.sh|deadline13|lt|20;smoke.sh|waited|ge|300;smoke.sh|waited|le|300;install.sh|RUSTC_MINOR|lt|96'
}

classify_awk() {
  cat <<'GJA_CLASSIFY_AWK'
# TG-1b2 分类器 · awk 版（移植自 /tmp/kclass.py：§5.18 规则集）
# 用法：awk -v k6="<登记表>" -f kclass.awk FILE FILE     （同一文件传两次：第 1 遍收集赋值，第 2 遍判定）
# 输出：file:line:var:-op lit:class
BEGIN {
  FS = ":"
  n = split(k6, e, ";")
  for (i = 1; i <= n; i++) {
    split(e[i], parts, "|")
    K6[parts[1] SUBSEP parts[2] SUBSEP parts[3] SUBSEP parts[4]] = 1
  }
}
# ── 第 1 遍：收集本文件的变量赋值，标记"由仓库枚举/计数赋值"者 ──
FNR == NR {
  if (match($0, /^[ \t]*(local[ \t]+|export[ \t]+|readonly[ \t]+)?[A-Za-z_][A-Za-z0-9_]*=/)) {
    m = substr($0, RSTART, RLENGTH)
    sub(/^[ \t]*(local[ \t]+|export[ \t]+|readonly[ \t]+)?/, "", m)
    sub(/=/, "", m)
    rhs = substr($0, RSTART + RLENGTH)
    if (rhs ~ /(git ls-files|ls |find |grep -c|grep -o|wc -l|wc -c|git rev-parse|git worktree|cargo |shellcheck )/ &&
        rhs ~ /(crates\/|docs\/|scripts\/|AGENTS\.md|ls-files)/) C[m] = 1
    # ★K4 派生（S6 缺陷 A 修法）：**裸赋 0/1** 的变量即布尔标志 —— 消除对"标志名白名单"的依赖，
    #   而白名单正是本模式静默腐烂的结构性根因（每加一个 flag 都要手工登记）。
    if (rhs ~ /^[ \t]*[01][ \t]*(#.*)?$/) BOOL[m] = 1
  }
  next
}
# ── 第 2 遍：判定每个数字比较处 ──
{
  nb = split(FILENAME, bb, "/"); base = bb[nb]   # ★basename 必须在读到文件后计算（BEGIN 里 FILENAME 为空）
  if ($0 ~ /^[ \t]*#/) next
  rest = $0
  while (match(rest, /-(eq|ne|lt|gt|ge|le)[ \t]+[0-9]+/)) {
    os = RSTART; ol = RLENGTH          # ★必须先存：RSTART/RLENGTH 是全局变量，后续 match() 会覆盖
    seg = substr(rest, os, ol)
    pre = substr(rest, 1, os - 1)
    match(seg, /-[a-z]+/);            op  = substr(seg, RSTART + 1, RLENGTH - 1)
    match(seg, /[0-9]+/);             lit = substr(seg, RSTART, RLENGTH) + 0
    var = "(无名)"; p = pre
    while (match(p, /\$\{?[A-Za-z_][A-Za-z0-9_]*/)) {
      var = substr(p, RSTART, RLENGTH); sub(/^\$\{?/, "", var)
      p = substr(p, RSTART + RLENGTH)
    }
    # 位置参数（${3} / $1）也参与判定：命名成 argvN，使其可被归类（S6 缺陷 A 修法）
    if (var == "(无名)" && pre ~ /\$\{?[0-9]/) {
      match(pre, /\$\{?[0-9]+/); var = substr(pre, RSTART, RLENGTH)
      gsub(/[${}]/, "", var); var = "argv" var
    }
    v = tolower(var)
    # ★K6（显式登记）**优先于**一切启发式（含 C 判定）：规格声明可覆盖启发式误报。
    #   例：`g11_s1 -eq 1`、`g8_hit_pb -eq 1` 被 C 启发式误判（其被数对象是夹具/字面量，非仓库规模）。
    # ★登记命中且该变量被 C 启发式认定 ⇒ 记为 **K6o（override）**：
    #   使「显式登记覆盖启发式」成为**可观测对象**，从而可被机器问责（见 --classify-override
    #   与 TC-G-1 的集合相等断言）——否则它是一个**单向通过通道**（登记即可洗白，无人转红）。
    if ((base SUBSEP var SUBSEP op SUBSEP lit) in K6) cls = (C[var] ? "K6o" : "K6")
    else if (C[var]) {
      cls = ((op == "ge" && lit == 1) || (op == "gt" && lit == 0) ||
             (op == "ne" && lit == 0) || (op == "eq" && lit == 0)) ? "C-guard" : "C-VIOLATION"
    }
    else if (lit == 124 || lit == 126 || lit == 127 || lit == 141) cls = "K1b"
    else if (v ~ /(^|_)(rc|ret|status|code|fail|ok|bad|err)/ && (lit == 0 || lit == 1 || lit == 2)) cls = "K1"
    else if ((BOOL[var] || v ~ /^argv[0-9]+$/) && (op == "eq" || op == "ne") && (lit == 0 || lit == 1)) cls = "K4"
    else if (v ~ /(^has_|_ok$|ok$|_seen$|_used$|_only$|^dry$|^scan_only$|^run_negcase$|^uninstall$|^list_orphans$|^self_excluded$|^with_sync$|^agree$|^res$|^nightly$|^has_todo$|^has_allow$|^n59_ag_exist$|allok$|^hit$|^manifest_missing$|^n57_d_is_wt$)/ &&
             (op == "eq" || op == "ne") && lit == 1) cls = "K4"
    else if (var == "(无名)" && (op == "lt" || op == "le" || op == "ge" || op == "gt") && lit >= 2) cls = "K2p"
    else if (v ~ /^(i|j|k|n|idx|__i)$/ && (op == "le" || op == "lt" || op == "ge" || op == "gt")) cls = "K5"
    else if ((op == "eq" && lit == 0) || (op == "ne" && lit == 0) || (op == "gt" && lit == 0) ||
             (op == "ge" && lit == 1) || (op == "lt" && lit == 1)) cls = "K2"
    else cls = "UNCLASSIFIED"
    printf "%s:%d:%s:-%s %d:%s\n", FILENAME, FNR, var, op, lit, cls
    rest = substr(rest, os + ol)      # ★用保存的偏移推进，不得用被覆盖后的 RSTART/RLENGTH
  }
}
GJA_CLASSIFY_AWK
}

classify() {
  local dir awkf outf f k6 rc=0
  dir="$(cd "$(dirname "$0")" && pwd)"
  awkf="$(mktemp)" || return 1
  outf="$(mktemp)" || { rm -f "$awkf"; return 1; }
  classify_awk >"$awkf"
  k6="$(classify_k6)"
  while IFS= read -r f; do
    [ -n "$f" ] || continue
    "$dir/run-with-timeout.sh" 30 awk -v k6="$k6" -f "$awkf" "$f" "$f" >>"$outf" || {
      printf 'FAIL  分类：%s（超时或 awk 失败）\n' "$f"
      rc=1
    }
  done < <(surface_files)
  # ★缺陷 D 修法：行数**现测派生**（原为硬编码「427 行」——与本 Issue 要消灭的"写死计数"同型）
  local total
  total="$(LC_ALL=C wc -l <"$outf" | tr -d ' ')"
  printf '限定（丙）：本模式仅强制【数字比较子空间】内的 ③⑤（现测 %s 行）；' "${total}"
  printf '全face 分类覆盖率未达 100%%，未覆盖形态与规模见 docs/tasks/issue-69.md §5.24 —— 本模式不宣称全face 通过\n'
  if ! awk -F: '
        { c[$NF]++; t++ }
        END {
          printf "分类分布：K2=%d K1=%d K4=%d K6=%d K6o=%d K5=%d K1b=%d K2p=%d C-guard=%d 总=%d\n", \
                 c["K2"], c["K1"], c["K4"], c["K6"], c["K6o"], c["K5"], c["K1b"], c["K2p"], c["C-guard"], t
          printf "K6 覆盖项（override，须与审计表登记集合逐项相等）：%d 条\n", c["K6o"]
          printf "ASSERT-5 未归类=%d（须 0）\n", c["UNCLASSIFIED"]
          printf "ASSERT-3 C违规=%d（须 0）\n", c["C-VIOLATION"]
          exit ((c["UNCLASSIFIED"] + c["C-VIOLATION"]) > 0) ? 1 : 0
        }' "$outf"; then
    printf 'FAIL  分类断言不通过（未归类或 C 违规 > 0）；明细（前 20）：\n'
    awk -F: '$NF == "UNCLASSIFIED" || $NF == "C-VIOLATION"' "$outf" | head -20
    rc=1
  fi
  rm -f "$awkf" "$outf"
  return "$rc"
}

rc=0
case "${1:-}" in
  --canary) canary || rc=1 ;;
  --classify) classify || rc=1 ;;
  --classify-override) classify_override || rc=1 ;;
  --forms) forms_face || rc=1 ;;
  --forms-stdin) forms_stdin || rc=1 ;;
  --forms-loose) forms_loose || rc=1 ;;
  "") main || rc=1 ;;
  -h | --help) usage ;;
  *)
    printf '未知参数：%s\n' "$1" >&2
    usage >&2
    rc=2
    ;;
esac
exit "$rc"
