#!/usr/bin/env bash
# ============================================================================
# check-issue3-migration.sh —— Issue #39 的机械判定（Epic #3 正文的评审记录 / 附录迁移）
#
# 唯一真源（仓库内、可 PR、可 diff）：
#   - 评审 findings 处置记录（第 1 轮 + 第 2 轮）→ docs/tasks/issue-3.md §11（11.1 / 11.2）
#   - 环境事实（实测）                          → docs/tasks/issue-3.md §12
#   - Epic #3 正文退化为 **2 行引用**（无并发控制的摘要面 ⇒ lost update 面）
#
# 覆盖：AC-1 / AC-2 / AC-3 / AC-4 / AC-7 / AC-8
#   明确不在本脚本范围（见末尾 INFO 行，不静默省略）：
#   - AC-5（fail-closed 负例：删引用行 / 删台账 1 行 → 必须非零）
#     由 scripts/negative-tests.sh 的 TC-Z-2 / TC-Z-3 / TC-Z-7 覆盖（TZ-4）；
#   - AC-6（迁移前后 check-standard-drift.sh 退出码不劣化）
#     必须在**同一工作区、迁移提交前后各一次、期间不混入其它改动**的前提下独立跑（TZ-4/S5），
#     故本脚本**不内置**跑 drift（否则归因窗口被混入本脚本自身的运行，结果不可归因）。
#
# 用法：
#   scripts/check-issue3-migration.sh [--online|--offline] [--body PATH] [--ledger PATH]
#     --online   （默认）用 `gh issue view 3 --json body -q .body` 取**实时发布产物**
#     --body     对给定正文文件判定（供负例注入；文件不存在 / 为空 → 退出 2）
#     --ledger   台账路径（默认 docs/tasks/issue-3.md）——负例注入用
#     --offline  显式降级：gh 不可用且未给 --body 时 AC-1/AC-2/AC-7/AC-8 记 NOT_VERIFIED；
#                **离线结论不得用作 S5/S6 门禁证据**（逐字对齐 check-task-ledger.sh 同名契约）
# 退出码：0 = 无 FAIL（NOT_VERIFIED 不计 FAIL）；1 = 有 FAIL；2 = 前置不满足
#
# AC-8 的构成（脚本内注明，逐字写死）：正文全量引用行 = 6 = **#35 交付的 4 行 + #39 新增的 2 行**。
#   故 `scripts/check-task-ledger.sh` 的 AC-Y-1 与 `scripts/negative-tests.sh` 的 TC-Y-6b
#   的期望常量必须**同批次**演进为 6；本脚本以「配套一致性」子检查把「常量未与正文同步」
#   这一失败模式机械锁定（S2 评审 F1 的风险面）。
#
# 机械计数纪律（对齐 Issue #33/#34）：只统计**目标节区**内的行（行锚定 + 节区锚定）；
#   数据行 = 节区内 `^\| ` 行 − 表头 − 表格分隔行。分隔行的**紧凑写法**（`|---|`，不匹配
#   `^\| `）与**宽松写法**（`| --- |`，匹配 `^\| `）均被显式排除 ⇒ 计数对 markdownlint
#   自动格式化不敏感。说明性文本 / 引用块一律不计入。
#
# bash 兼容性：仅 bash 3.2 可用特性（macOS /bin/bash）。
# ============================================================================
set -u -o pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
LEDGER="${ROOT_DIR}/docs/tasks/issue-3.md"
BODY_FILE=""
MODE="online"
TMPD=""

# ── 期望常量（逐字写死；禁止正则派生 —— Issue #39 §2.1） ─────────────────────
# 自指检查：两行**不得**包含旧式完整标题（`S2 评审 findings 处置记录（第 1 轮，glm-5.3）`
# 或 `附录：环境事实（实测，2026-09-13）`），否则 AC-1 的计数会被自身文本污染（#33 同族陷阱）。
REF1='> **S2 评审 findings 处置记录（第 1 轮 + 第 2 轮，唯一真源）**：见 docs/tasks/issue-3.md §11。'
REF2='> **环境事实（实测）**：见 docs/tasks/issue-3.md §12。'

# 引用行形态
REF_PART_RE='^> \*\*.*见 docs/tasks/issue-3\.md §1[12]'
REF_ALL_RE='^> \*\*.*：见 docs/tasks/issue-3\.md'

# AC-1 三锚点（迁移后必须 0 命中）
ANC_9='^## 9\. S2 评审 findings'
ANC_APP='^## 附录：环境事实'
ANC_R2='^### 第 2 轮针对性复核'

# AC-3 逐小节下界（**数据行**，防「重复迁入第 1 轮 / 丢失第 2 轮」的此消彼长）
MIN_111=22
MIN_112=8
MIN_12=9

# AC-8 全量引用行期望值（构成 = #35×4 + #39×2）
REF_ALL_EXPECT=6

# 配套一致性：两个既有门禁脚本内的期望常量（可用环境变量指向临时副本以做回归自测）
GATE_LEDGER="${LEDGER_GATE_PATH:-${ROOT_DIR}/scripts/check-task-ledger.sh}"
GATE_NEG="${NEGTESTS_GATE_PATH:-${ROOT_DIR}/scripts/negative-tests.sh}"

N_PASS=0
N_FAIL=0
N_NV=0

usage() { sed -n '2,45p' "${0}"; }

while [ "${#}" -gt 0 ]; do
  case "${1}" in
  --online) MODE="online" ;;
  --offline) MODE="offline" ;;
  --body | --ledger)
    key="${1}"
    shift
    if [ -z "${1:-}" ]; then
      printf '前置不满足：%s 缺少参数\n' "${key}" >&2
      exit 2
    fi
    if [ "${key}" = "--body" ]; then BODY_FILE="${1}"; else LEDGER="${1}"; fi
    ;;
  -h | --help)
    usage
    exit 0
    ;;
  *)
    printf '未知参数: %s\n' "${1}" >&2
    exit 2
    ;;
  esac
  shift
done

report() { # ${1}=AC ${2}=实际取值 ${3}=期望 ${4}=状态
  printf '%s: %s（期望 %s）[%s]\n' "${1}" "${2}" "${3}" "${4}"
  case "${4}" in
  PASS) N_PASS=$((N_PASS + 1)) ;;
  FAIL) N_FAIL=$((N_FAIL + 1)) ;;
  NOT_VERIFIED) N_NV=$((N_NV + 1)) ;;
  esac
}

cnt() { # ${1}=文件 ${2}=ERE → 计数（无匹配 = 0）
  grep -cE "${2}" "${1}" 2>/dev/null | head -n 1
}

sect_scan() { # ${1}=文件 ${2}=节区锚点 ERE ${3}=锚点层级 ${4}=占位词 ERE
  # → 输出 "存在 all sep hdr data ph"（节区 = 锚点行起，至下一个同/更高层级标题或 EOF）
  awk -v pat="${2}" -v lev="${3}" -v phre="${4}" '
    function levelof(l,   k) { k = 0; while (substr(l, k + 1, 1) == "#") k++; return k }
    BEGIN { insec = 0; exist = 0; all = 0; sep = 0; hdr = 0; data = 0; ph = 0 }
    {
      if (insec == 0) {
        if ($0 ~ pat) { insec = 1; exist = 1 } else next
      } else if ($0 ~ /^#+ / && levelof($0) <= lev) { exit }
      if ($0 ~ /^\| /) {
        all++
        if ($0 ~ /^[|: -]+$/ && $0 ~ /-/) { sep++; next }
        if (hdr == 0) { hdr = 1; next }
        data++
      }
      if ($0 ~ phre) ph++
    }
    END { printf "%d %d %d %d %d %d\n", exist, all, sep, hdr, data, ph }' "${1}"
}

replay_body() { # ${1}=输入正文 ${2}=输出文件：按三锚点重放替换（锚点不存在 → 无操作）
  awk -v r1="${REF1}" -v r2="${REF2}" '
    function levelof(l,   k) { k = 0; while (substr(l, k + 1, 1) == "#") k++; return k }
    function isanchor(l) {
      return (l ~ /^## 9\. S2 评审 findings/ || l ~ /^## 附录：环境事实/ || l ~ /^### 第 2 轮针对性复核/)
    }
    { L[NR] = $0 }
    END {
      first = 0
      for (i = 1; i <= NR; i++) if (isanchor(L[i])) { first = i; break }
      if (first == 0) { for (i = 1; i <= NR; i++) print L[i]; exit }
      for (i = 1; i <= NR; i++) {
        if (isanchor(L[i])) {
          lev = levelof(L[i]); del[i] = 1
          for (j = i + 1; j <= NR; j++) {
            if (L[j] ~ /^#+ / && levelof(L[j]) <= lev) break
            del[j] = 1
          }
        }
      }
      for (i = 1; i <= NR; i++) {
        if (i == first) { print r1; print r2 }
        if (!(i in del)) print L[i]
      }
    }' "${1}" >"${2}"
}

extract_const() { # ${1}=脚本 ${2}=变量名（不含 `$`）→ 打印 `"<名>" = "<数字>"` 中的数字
  sed -nE "s/.*${2}\" = \"([0-9]+)\".*/\\1/p" "${1}" 2>/dev/null | head -n 1
}

# ── 前置 ①：台账存在 ────────────────────────────────────────────────────────
if [ ! -f "${LEDGER}" ]; then
  printf '前置不满足：台账不存在 %s\n' "${LEDGER}" >&2
  exit 2
fi

# ── 前置 ②：取正文（不落盘到仓库） ──────────────────────────────────────────
TMPD="$(mktemp -d)" || {
  printf '前置不满足：mktemp 失败\n' >&2
  exit 2
}
trap 'rm -rf "${TMPD}"' EXIT

BODY=""
if [ -n "${BODY_FILE}" ]; then
  if [ ! -f "${BODY_FILE}" ]; then
    printf '前置不满足：--body 文件不存在 %s\n' "${BODY_FILE}" >&2
    exit 2
  fi
  if [ ! -s "${BODY_FILE}" ]; then
    printf '前置不满足：--body 文件为空 %s\n' "${BODY_FILE}" >&2
    exit 2
  fi
  BODY="${BODY_FILE}"
else
  gh_ok=0
  if command -v gh >/dev/null 2>&1; then
    if gh issue view 3 --json body -q .body >"${TMPD}/body.md" 2>/dev/null && [ -s "${TMPD}/body.md" ]; then
      gh_ok=1
    elif gh issue view 3 --repo soxbot/soxbot-core --json body -q .body >"${TMPD}/body.md" 2>/dev/null && [ -s "${TMPD}/body.md" ]; then
      gh_ok=1
    fi
  fi
  if [ "${gh_ok}" = "1" ]; then
    BODY="${TMPD}/body.md"
  elif [ "${MODE}" = "offline" ]; then
    printf '降级：gh 不可用/取正文失败且未给 --body → 正文类判据（AC-1/AC-2/AC-7/AC-8）记 NOT_VERIFIED（--offline 显式降级）\n' >&2
  else
    printf '前置不满足：无法取得 Epic #3 正文（gh 不可用 / 无凭证 / 正文为空）→ 退出 2（fail-closed）\n' >&2
    exit 2
  fi
fi

printf '== check-issue3-migration.sh（Issue #39）模式=%s 正文=%s 台账=%s ==\n' \
  "${MODE}" "${BODY:-<不可得>}" "${LEDGER}"

# ════════════════════════════════════════════════════════════════════════════
# AC-1：正文三锚点必须全部 0 命中（评审记录 / 附录 / 第 2 轮小节均已退役）
# ════════════════════════════════════════════════════════════════════════════
if [ -n "${BODY}" ]; then
  a9=$(cnt "${BODY}" "${ANC_9}")
  aapp=$(cnt "${BODY}" "${ANC_APP}")
  ar2=$(cnt "${BODY}" "${ANC_R2}")
  a_sum="${a9}${aapp}${ar2}"
  if [ "${a_sum}" = "000" ]; then
    report "AC-1" "§9锚点=${a9} 附录锚点=${aapp} 第2轮锚点=${ar2}" "三锚点全 = 0" PASS
  else
    report "AC-1" "§9锚点=${a9} 附录锚点=${aapp} 第2轮锚点=${ar2}" "三锚点全 = 0" FAIL
  fi
else
  report "AC-1" "正文不可得（--offline 无 --body）" "三锚点全 = 0" NOT_VERIFIED
fi

# ════════════════════════════════════════════════════════════════════════════
# AC-2：引用行形态计数 = 2，**且**与 §2.1 写死的两行逐字一致（两者并存，防措辞缝隙）
# ════════════════════════════════════════════════════════════════════════════
if [ -n "${BODY}" ]; then
  n_part=$(cnt "${BODY}" "${REF_PART_RE}")
  grep -E "${REF_PART_RE}" "${BODY}" >"${TMPD}/part.txt" 2>/dev/null || true
  printf '%s\n%s\n' "${REF1}" "${REF2}" | LC_ALL=C sort >"${TMPD}/exp.sorted"
  LC_ALL=C sort "${TMPD}/part.txt" >"${TMPD}/act.sorted"
  verbatim=0
  cmp -s "${TMPD}/exp.sorted" "${TMPD}/act.sorted" && verbatim=1
  order_ok=0
  printf '%s\n%s\n' "${REF1}" "${REF2}" >"${TMPD}/exp.inorder"
  cmp -s "${TMPD}/exp.inorder" "${TMPD}/part.txt" && order_ok=1
  if [ "${n_part}" = "2" ] && [ "${verbatim}" = "1" ]; then
    report "AC-2" "引用行=${n_part}；与 §2.1 两行逐字一致=${verbatim}（顺序①→②=${order_ok}，仅记录不判定）" \
      "= 2 且逐字一致" PASS
  else
    report "AC-2" "引用行=${n_part}；与 §2.1 两行逐字一致=${verbatim}" "= 2 且逐字一致" FAIL
  fi
else
  report "AC-2" "正文不可得（--offline 无 --body）" "= 2 且逐字一致" NOT_VERIFIED
fi

# ════════════════════════════════════════════════════════════════════════════
# AC-3 / AC-4：台账 §11.1 / §11.2 / §12 逐小节数据行下界 + 占位词 = 0
# ════════════════════════════════════════════════════════════════════════════
PH_RE='待填|待办|TODO'
read -r e111 all111 sep111 hdr111 d111 ph111 <<EOF
$(sect_scan "${LEDGER}" '^### 11\.1' 3 "${PH_RE}")
EOF
read -r e112 all112 sep112 hdr112 d112 ph112 <<EOF
$(sect_scan "${LEDGER}" '^### 11\.2' 3 "${PH_RE}")
EOF
read -r e12 all12 sep12 hdr12 d12 ph12 <<EOF
$(sect_scan "${LEDGER}" '^## 12\.' 2 "${PH_RE}")
EOF

if [ "${e111}" = "1" ] && [ "${e112}" = "1" ] && [ "${e12}" = "1" ] &&
  [ "${d111}" -ge "${MIN_111}" ] && [ "${d112}" -ge "${MIN_112}" ] && [ "${d12}" -ge "${MIN_12}" ]; then
  report "AC-3" "11.1 数据行=${d111}（≥${MIN_111}）；11.2 数据行=${d112}（≥${MIN_112}）；§12 数据行=${d12}（≥${MIN_12}）；节区存在=1/1/1" \
    "逐小节达标" PASS
else
  report "AC-3" "11.1 数据行=${d111}（≥${MIN_111}）；11.2 数据行=${d112}（≥${MIN_112}）；§12 数据行=${d12}（≥${MIN_12}）；节区存在=${e111}/${e112}/${e12}" \
    "逐小节达标" FAIL
fi

ph_sum=$((ph111 + ph112 + ph12))
if [ "${ph_sum}" -eq 0 ]; then
  report "AC-4" "占位词（待填/待办/TODO）=${ph111}+${ph112}+${ph12}=0" "= 0" PASS
else
  report "AC-4" "占位词（待填/待办/TODO）=${ph111}+${ph112}+${ph12}" "= 0" FAIL
fi

# 附：AC-3 的计数口径自证（原始 `^\| ` 计数含表头与分隔行，供复核）
printf 'AC-3 口径明细：11.1 all=%s sep=%s hdr=%s → data=%s；11.2 all=%s sep=%s hdr=%s → data=%s；§12 all=%s sep=%s hdr=%s → data=%s\n' \
  "${all111}" "${sep111}" "${hdr111}" "${d111}" \
  "${all112}" "${sep112}" "${hdr112}" "${d112}" \
  "${all12}" "${sep12}" "${hdr12}" "${d12}"

# ════════════════════════════════════════════════════════════════════════════
# AC-7：幂等（**脚本内置重放**，不依赖人工重复操作）
#   对给定正文按三锚点重放替换（锚点不存在 → 无操作）→ 再计引用行，仍须**恰 = 2**
# ════════════════════════════════════════════════════════════════════════════
if [ -n "${BODY}" ]; then
  replay_body "${BODY}" "${TMPD}/replayed.md"
  n_replay=$(cnt "${TMPD}/replayed.md" "${REF_PART_RE}")
  n_replay_all=$(cnt "${TMPD}/replayed.md" "${REF_ALL_RE}")
  applied=0
  cmp -s "${BODY}" "${TMPD}/replayed.md" || applied=1
  if [ "${n_replay}" = "2" ]; then
    report "AC-7" "重放后引用行=${n_replay}（全量引用行=${n_replay_all}；重放是否改动正文=${applied}）" "= 2" PASS
  else
    report "AC-7" "重放后引用行=${n_replay}（重放是否改动正文=${applied}）" "= 2" FAIL
  fi
else
  report "AC-7" "正文不可得（--offline 无 --body）" "= 2" NOT_VERIFIED
fi

# ════════════════════════════════════════════════════════════════════════════
# AC-8：正文全量引用行 **恰 = 6**（构成 = #35×4 + #39×2）
#   ⚠ #35 的 check-task-ledger.sh（AC-Y-1）与 negative-tests.sh（TC-Y-6b）使用同一口径，
#     故**同批次**须把其期望常量 4 → 6；下为「配套一致性」子检查（≠6 即非零）。
# ════════════════════════════════════════════════════════════════════════════
c1="$(extract_const "${GATE_LEDGER}" 'b_ref')"
c2="$(extract_const "${GATE_NEG}" 'n_ref2')"
const_ok=0
if [ "${c1}" = "${REF_ALL_EXPECT}" ] && [ "${c2}" = "${REF_ALL_EXPECT}" ]; then const_ok=1; fi
if [ -n "${BODY}" ]; then
  n_all=$(cnt "${BODY}" "${REF_ALL_RE}")
  if [ "${n_all}" = "${REF_ALL_EXPECT}" ] && [ "${const_ok}" = "1" ]; then
    report "AC-8" "正文全量引用行=${n_all}（构成 #35×4 + #39×2）；配套常量 check-task-ledger=${c1:-<解析失败>} negative-tests=${c2:-<解析失败>}" \
      "正文 = 6 且配套常量 = 6" PASS
  else
    report "AC-8" "正文全量引用行=${n_all}；配套常量 check-task-ledger=${c1:-<解析失败>} negative-tests=${c2:-<解析失败>}" \
      "正文 = 6 且配套常量 = 6" FAIL
  fi
else
  if [ "${const_ok}" = "1" ]; then
    report "AC-8" "正文不可得；配套常量 check-task-ledger=${c1} negative-tests=${c2}" "正文 = 6 且配套常量 = 6" NOT_VERIFIED
  else
    report "AC-8" "正文不可得；配套常量 check-task-ledger=${c1:-<解析失败>} negative-tests=${c2:-<解析失败>}（常量未与正文同步 → 机械判失败）" \
      "正文 = 6 且配套常量 = 6" FAIL
  fi
fi

# ── 范围外（显式声明，不静默省略） ──────────────────────────────────────────
printf 'AC-5: 负例（删引用行 / 台账节区删 1 行 → 判定必须非零）由 scripts/negative-tests.sh 的 TC-Z-2/TC-Z-3/TC-Z-7 覆盖 [OUT_OF_SCOPE]\n'
printf 'AC-6: 迁移前后 check-standard-drift.sh 退出码不劣化 → 须同工作区、迁移提交前后各一次独立跑（TZ-4/S5），本脚本不内置跑 drift [OUT_OF_SCOPE]\n'

if [ -z "${BODY}" ]; then
  printf '声明：本次运行处于 --offline 降级模式（无正文）→ 正文类判据不可判定；离线结论不得用作 S5/S6 门禁证据\n'
fi

printf 'ISSUE3 MIGRATION SUMMARY  passed=%s failed=%s not_verified=%s\n' "${N_PASS}" "${N_FAIL}" "${N_NV}"
if [ "${N_FAIL}" -ne 0 ]; then exit 1; fi
exit 0
