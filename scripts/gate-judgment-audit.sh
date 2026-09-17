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
          实测本仓库当前 0 行（$((…)) 算术展开不匹配 F8）。方向：加宽。
D3  新增 F9：until 命令位置
    理由：Issue #69 §4.6 将 until 列为待补验证命令项；TC-G-11 金丝雀要求命中。
          until <cond> 的循环条件即判定点。实测本仓库当前 0 行。方向：加宽。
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

rc=0
case "${1:-}" in
  --canary) canary || rc=1 ;;
  "") main || rc=1 ;;
  -h | --help) usage ;;
  *)
    printf '未知参数：%s\n' "$1" >&2
    usage >&2
    rc=2
    ;;
esac
exit "$rc"
