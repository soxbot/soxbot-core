#!/usr/bin/env bash
# ============================================================================
# check-task-ledger.sh —— Issue #35 的机械判定（M1a 任务台账收口）
#
# 唯一真源：docs/tasks/issue-3.md §3 任务清单；Epic #3 正文仅摘要 + 引用。
# 覆盖：AC-Y-1 / AC-Y-1b / AC-Y-2 .. AC-Y-9 / AC-Y-11 / AC-Y-12 / AC-Y-13
#       （AC-Y-10 为「注入七种破坏→必须非零」的负例，由 scripts/negative-tests.sh
#        的 TC-Y-3/4/9/10/11/12/13 覆盖，不在本脚本内自证）
#
# 用法：
#   scripts/check-task-ledger.sh [--online|--offline] [--ledger PATH] [--body PATH] [--json]
#     --online   （默认）额外执行 AC-Y-4：用 gh 对账 Issue #4/#6 状态
#     --offline  显式降级：AC-Y-4 记 NOT_VERIFIED（**不得用作 S5/S6 门禁证据**）
#     --ledger   台账路径（默认 docs/tasks/issue-3.md）——负例注入用
#     --body     正文路径（默认 gh issue view 3 --json body -q .body 的实时输出）——负例注入用
#     --json     以 JSON 行输出
# 退出码：0 = 无 FAIL（NOT_VERIFIED 不计 FAIL）；1 = 有 FAIL；2 = 前置不满足
#
# 机械计数纪律（对齐 Issue #33/#34）：所有计数**只统计台账数据行**（`^\| T[0-9]`），
# 说明性文本 / 引用块 / Issue 正文中的示例字符串一律不计入（AC-Y-13 负例固化）。
#
# bash 兼容性：仅 bash 3.2 可用特性。
# ============================================================================
set -u -o pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
LEDGER="${ROOT_DIR}/docs/tasks/issue-3.md"
BODY_FILE=""
MODE="online"
AS_JSON=0
# AC-Y-12 口径（v4 裁定 #3=B）：不依赖环境快照；本机实测基线 = 1（见 Issue #35 §1.3）
DRIFT_BASELINE="${DRIFT_BASELINE:-1}"

while [ $# -gt 0 ]; do
  case "$1" in
  --online) MODE="online" ;;
  --offline) MODE="offline" ;;
  --ledger)
    shift
    LEDGER="$1"
    ;;
  --body)
    shift
    BODY_FILE="$1"
    ;;
  --json) AS_JSON=1 ;;
  -h | --help)
    sed -n '2,22p' "$0"
    exit 0
    ;;
  *)
    printf '未知参数: %s\n' "$1" >&2
    exit 2
    ;;
  esac
  shift
done

N_PASS=0
N_FAIL=0
report() { # $1=AC $2=实际 $3=期望 $4=状态
  if [ "$AS_JSON" = "1" ]; then
    printf '{"ac":"%s","actual":"%s","expected":"%s","status":"%s"}\n' "$1" "$2" "$3" "$4"
  else
    printf '%s: %s（期望 %s）[%s]\n' "$1" "$2" "$3" "$4"
  fi
  case "$4" in
  PASS) N_PASS=$((N_PASS + 1)) ;;
  FAIL) N_FAIL=$((N_FAIL + 1)) ;;
  esac
}
cnt() { # $1=文件 $2=正则 → 输出计数（无匹配为 0）
  grep -cE "$2" "$1" 2>/dev/null | head -n 1
}
# shellcheck disable=SC2016  # awk 单引号内的 `$` 为 awk 语义（有意，非 shell 展开）
fld() { # $1=表行 $2=列号(1=Task) → 去首尾空格
  printf '%s' "$1" | awk -F'|' -v n="$2" '{v=$(n+1); gsub(/^[ \t]+|[ \t]+$/,"",v); print v}'
}
task_lines() { grep -E '^\| T[0-9]' "$1" 2>/dev/null || true; }

# ── 前置：台账存在（否则 2） ─────────────────────────────────────────────────
if [ ! -f "$LEDGER" ]; then
  printf '前置不满足：台账不存在 %s\n' "$LEDGER" >&2
  exit 2
fi

# ── 前置：取正文（不落盘到仓库） ─────────────────────────────────────────────
TMPD="$(mktemp -d)" || {
  printf '前置不满足：mktemp 失败\n' >&2
  exit 2
}
trap 'rm -rf "$TMPD"' EXIT
BODY=""
if [ -n "$BODY_FILE" ]; then
  [ -f "$BODY_FILE" ] || {
    printf '前置不满足：--body 文件不存在 %s\n' "$BODY_FILE" >&2
    exit 2
  }
  BODY="$BODY_FILE"
else
  if command -v gh >/dev/null 2>&1 && gh issue view 3 --json body -q .body >"$TMPD/body.md" 2>/dev/null; then
    BODY="$TMPD/body.md"
  elif command -v gh >/dev/null 2>&1 && gh issue view 3 --repo soxbot/soxbot-core --json body -q .body >"$TMPD/body.md" 2>/dev/null; then
    BODY="$TMPD/body.md"
  elif [ "$MODE" = "offline" ]; then
    printf '降级：gh 不可用且未给 --body → 正文类判据记 NOT_VERIFIED（--offline 显式降级）\n' >&2
  else
    printf '前置不满足：无法取得 Epic #3 正文（gh 不可用/无凭证）→ 退出 2（fail-closed）\n' >&2
    exit 2
  fi
fi

# ════════════════════════════════════════════════════════════════════════════
# AC-Y-1：Epic #3 正文不再承载任务台账；替换行恰为 4
# ════════════════════════════════════════════════════════════════════════════
REF_RE='^> \*\*.*：见 docs/tasks/issue-3\.md'
if [ -n "$BODY" ]; then
  b_tr=$(cnt "$BODY" '^\| \*\*T[0-9]')
  b_hd=$(cnt "$BODY" '^\| Task \|')
  b_61=$(cnt "$BODY" '^### 6\.1')
  b_62=$(cnt "$BODY" '^### 6\.2')
  b_8=$(cnt "$BODY" '^## 8\. 评分与 Checklist')
  b_ref=$(cnt "$BODY" "$REF_RE")
  b_sum="$b_tr$b_hd$b_61$b_62$b_8"
  # 引用行期望值随退役推进增长：4（#35 时点）→ 6（#35×4 + #39×2，Issue #39 TZ-5）
  if [ "$b_sum" = "00000" ] && [ "$b_ref" = "6" ]; then
    report "AC-Y-1" "正文锚点合计=0（T行=$b_tr 表头=$b_hd §6.1=$b_61 §6.2=$b_62 §8=${b_8}）；替换行=$b_ref" "锚点合计=0 且 替换行=6（构成 #35×4 + #39×2）" PASS
  else
    report "AC-Y-1" "正文锚点合计=${b_sum}（T行=$b_tr 表头=$b_hd §6.1=$b_61 §6.2=$b_62 §8=${b_8}）；替换行=$b_ref" "锚点合计=0 且 替换行=6（构成 #35×4 + #39×2）" FAIL
  fi
else
  report "AC-Y-1" "正文不可得（--offline 无 --body）" "锚点合计=0 且 替换行=6（构成 #35×4 + #39×2）" NOT_VERIFIED
fi

# ════════════════════════════════════════════════════════════════════════════
# AC-Y-1b：内容迁移存活（两侧都防：不是「删了就通过」）
# ════════════════════════════════════════════════════════════════════════════
l_s3=$(cnt "$LEDGER" '^## 3\. 任务清单')
l_t0a=$(cnt "$LEDGER" '^\| T0a \|')
l_hd=$(cnt "$LEDGER" '^\| Task \|')
if [ "${l_s3:-0}" -ge 1 ] && [ "${l_t0a:-0}" -ge 1 ] && [ "${l_hd:-0}" -ge 1 ]; then
  report "AC-Y-1b" "台账 §3=\"$l_s3\" T0a行=\"$l_t0a\" 表头=\"$l_hd\"" "三者均 >=1" PASS
else
  report "AC-Y-1b" "台账 §3=\"$l_s3\" T0a行=\"$l_t0a\" 表头=\"$l_hd\"" "三者均 >=1" FAIL
fi

# ════════════════════════════════════════════════════════════════════════════
# AC-Y-2：§3 表头逐字 + 列数 10
# ════════════════════════════════════════════════════════════════════════════
HDR_EXPECT='| Task | 内容 | 依赖 | 状态 | 负责人 | 验收人 | 子 Issue | 分支/提交 | 产出 | 备注 |'
act_hdr="$(grep -m1 '^| Task |' "$LEDGER" 2>/dev/null || true)"
act_cols=0
[ -n "$act_hdr" ] && act_cols="$(printf '%s' "$act_hdr" | awk -F'|' '{print NF-2}')"
if [ "$act_hdr" = "$HDR_EXPECT" ] && [ "$act_cols" = "10" ]; then
  report "AC-Y-2" "表头逐字一致；列数=$act_cols" "逐字一致；列数=10" PASS
else
  report "AC-Y-2" "表头=[$act_hdr]；列数=$act_cols" "逐字一致；列数=10" FAIL
fi

# ════════════════════════════════════════════════════════════════════════════
# AC-Y-3：T0a / T0b 状态与子 Issue 列
# ════════════════════════════════════════════════════════════════════════════
r_t0a="$(grep -m1 '^| T0a |' "$LEDGER" 2>/dev/null || true)"
r_t0b="$(grep -m1 '^| T0b |' "$LEDGER" 2>/dev/null || true)"
st_a="$(fld "$r_t0a" 4)"
si_a="$(fld "$r_t0a" 7)"
st_b="$(fld "$r_t0b" 4)"
si_b="$(fld "$r_t0b" 7)"
a_ok=0
case "$st_a" in done) a_ok=1 ;; esac
case "$si_a" in *'#4'*) a_ok=$((a_ok + 1)) ;; esac
b_ok=0
case "$st_b" in done) b_ok=1 ;; esac
case "$si_b" in *'#6'*) b_ok=$((b_ok + 1)) ;; esac
if [ "$a_ok" = "2" ] && [ "$b_ok" = "2" ]; then
  report "AC-Y-3" "T0a 状态=$st_a 子Issue=${si_a}；T0b 状态=$st_b 子Issue=$si_b" "均 done；子Issue 含 #4 / #6" PASS
else
  report "AC-Y-3" "T0a 状态=$st_a 子Issue=${si_a}；T0b 状态=$st_b 子Issue=$si_b" "均 done；子Issue 含 #4 / #6" FAIL
fi

# ════════════════════════════════════════════════════════════════════════════
# AC-Y-4：GitHub 事实源对账（仅 --online）
# ════════════════════════════════════════════════════════════════════════════
if [ "$MODE" = "offline" ]; then
  report "AC-Y-4" "显式降级（--offline）——不得用作 S5/S6 门禁证据" "Issue #4/#6 = CLOSED 且与 done 一致" NOT_VERIFIED
else
  # 0.8.1 发布门（#197 批次）：gh 单发偶发 504 ⇒ `|| true` 取空 ⇒ AC-Y-4 误判 FAIL
  # （TC-Y-6a 首发红即此根因）。吸收网络抖动：3 次尝试 + 1s/2s 退避（ADR-041 同形）；
  # 持续失败仍落到原 FAIL 路径（**不降级 NOT_VERIFIED——不得弱化门禁**，R3）。
  gh_state() { # $1=issue 号 → 输出 state；3 次尝试全失败 ⇒ 空串（走原 FAIL）
    local i out
    for i in 1 2 3; do
      out="$(gh issue view "$1" --json state -q .state 2>/dev/null)" && {
        printf '%s' "$out"
        return 0
      }
      [ "$i" -lt 3 ] && sleep "$i"
    done
    return 0
  }
  s4="$(gh_state 4)"
  s6="$(gh_state 6)"
  if [ "$s4" = "CLOSED" ] && [ "$s6" = "CLOSED" ] && [ "$st_a" = "done" ] && [ "$st_b" = "done" ]; then
    report "AC-Y-4" "#4=$s4 #6=${s6}；台账 T0a/T0b=done" "均 CLOSED 且与 done 一致" PASS
  else
    report "AC-Y-4" "#4=$s4 #6=${s6}；台账 T0a=$st_a T0b=$st_b" "均 CLOSED 且与 done 一致" FAIL
  fi
fi

# ════════════════════════════════════════════════════════════════════════════
# AC-Y-5：§9 覆盖率行须同时含 nightly / stable / 「仅 `gate.sh coverage` 门禁」
# ════════════════════════════════════════════════════════════════════════════
cov_line="$(grep -m1 '^| 覆盖率 |' "$LEDGER" 2>/dev/null || true)"
c_n=0
c_s=0
c_g=0
case "$cov_line" in *nightly*) c_n=1 ;; esac
case "$cov_line" in *stable*) c_s=1 ;; esac
case "$cov_line" in *'仅 `gate.sh coverage` 门禁'*) c_g=1 ;; esac
if [ "$c_n$c_s$c_g" = "111" ]; then
  report "AC-Y-5" "覆盖率行含 nightly/stable/仅 gate.sh coverage 门禁" "三者齐备" PASS
else
  report "AC-Y-5" "覆盖率行 nightly=$c_n stable=$c_s 仅gate=$c_g" "三者齐备" FAIL
fi

# ── 可复用的两个判定（AC-Y-13 需要在「被污染副本」上重跑同一逻辑） ──────────
crit_set() { # $1=台账 → 输出排序后的 critical 行集（逗号分隔）
  task_lines "$1" | while IFS= read -r l; do
    note="$(fld "$l" 10)"
    case "$note" in *'critical: true'*) fld "$l" 1 ;; esac
  done | LC_ALL=C sort | tr '\n' ','
}
owner_set() { # $1=台账 → 负责人列取值集合
  task_lines "$1" | while IFS= read -r l; do fld "$l" 5; done | LC_ALL=C sort -u | tr '\n' ','
}
totacceptor_set() { # $1=台账 → 负责人=test-acceptor 的任务集合
  task_lines "$1" | while IFS= read -r l; do
    case "$(fld "$l" 5)" in test-acceptor) fld "$l" 1 ;; esac
  done | LC_ALL=C sort | tr '\n' ','
}

# ════════════════════════════════════════════════════════════════════════════
# AC-Y-6：critical 集合（恰 7 项且集合相等）+ T11 的「贯穿」断言
# ════════════════════════════════════════════════════════════════════════════
CRIT_EXPECT="T0a,T0b,T10,T12,T13,T3,T4,"
crit_act="$(crit_set "$LEDGER")"
crit_n="$(printf '%s' "$crit_act" | tr ',' '\n' | grep -c .)"
r_t11="$(grep -m1 '^| T11 |' "$LEDGER" 2>/dev/null || true)"
note_t11="$(fld "$r_t11" 10)"
t11_ok=0
case "$note_t11" in *'贯穿（gating T13）'*) t11_ok=1 ;; esac
if [ "$crit_act" = "$CRIT_EXPECT" ] && [ "$crit_n" = "7" ] && [ "$t11_ok" = "1" ]; then
  report "AC-Y-6" "critical=$crit_n 集合={$crit_act}；T11 贯穿标识=$t11_ok" "计数=7 且 集合相等；T11 含贯穿" PASS
else
  report "AC-Y-6" "critical=$crit_n 集合={$crit_act}；T11 贯穿标识=$t11_ok" "计数=7 且 集合相等；T11 含贯穿" FAIL
fi

# ════════════════════════════════════════════════════════════════════════════
# AC-Y-7：正文 TC 行数 = 46；台账声明含 46 且无「45 条 TC」
# ════════════════════════════════════════════════════════════════════════════
if [ -n "$BODY" ]; then
  tc_rows=$(cnt "$BODY" '^\| TC-')
else
  tc_rows="NA"
fi
decl_line="$(grep -m1 '条 TC' "$LEDGER" 2>/dev/null || true)"
stale45=$(cnt "$LEDGER" '45 条 TC')
d46=0
case "$decl_line" in *46*) d46=1 ;; esac
if [ "$tc_rows" = "46" ] && [ "$d46" = "1" ] && [ "$stale45" = "0" ]; then
  report "AC-Y-7" "正文 TC 行数=${tc_rows}；台账声明含46=${d46}；『45 条 TC』=$stale45" "46 / 含46 / 0" PASS
else
  report "AC-Y-7" "正文 TC 行数=${tc_rows}；台账声明含46=${d46}；『45 条 TC』=$stale45" "46 / 含46 / 0" FAIL
fi

# ════════════════════════════════════════════════════════════════════════════
# AC-Y-8：承载补全（T14 / T2 队列 / T7 排队 / T1 nightly / T11 子Issue 波次4）
# ════════════════════════════════════════════════════════════════════════════
has() { # $1=全文本 $2=子串 → 1/0
  case "$1" in *"$2"*) printf '1' ;; *) printf '0' ;; esac
}
l_t14="$(grep -m1 '^| T14 |' "$LEDGER" 2>/dev/null || true)"
r_t1="$(grep -m1 '^| T1 |' "$LEDGER" 2>/dev/null || true)"
r_t2="$(grep -m1 '^| T2 |' "$LEDGER" 2>/dev/null || true)"
r_t7="$(grep -m1 '^| T7 |' "$LEDGER" 2>/dev/null || true)"
e14=$(has "$l_t14" 'T14')
e2=$(has "$(fld "$r_t2" 2)" '队列')
e7=$(has "$(fld "$r_t7" 2)" '排队')
e1=$(has "$(fld "$r_t1" 9)" 'nightly')
e11=$(has "$(fld "$r_t11" 7)" '波次 4')
if [ "$e14$e2$e7$e1$e11" = "11111" ]; then
  report "AC-Y-8" "T14=$e14 T2队列=$e2 T7排队=$e7 T1 nightly=$e1 T11波次4=$e11" "五项齐备" PASS
else
  report "AC-Y-8" "T14=$e14 T2队列=$e2 T7排队=$e7 T1 nightly=$e1 T11波次4=$e11" "五项齐备" FAIL
fi

# ════════════════════════════════════════════════════════════════════════════
# AC-Y-9：负责人列取值 ⊆ {主 Agent, coder, test-acceptor}；test-acceptor 行恰 = {T13}
# ════════════════════════════════════════════════════════════════════════════
own_act="$(owner_set "$LEDGER")"
ta_act="$(totacceptor_set "$LEDGER")"
own_bad=""
printf '%s' "$own_act" | tr ',' '\n' | while IFS= read -r v; do
  [ -z "$v" ] && continue
  case "$v" in '主 Agent' | coder | test-acceptor) ;; *) printf '%s\n' "$v" ;; esac
done >"$TMPD/own_bad"
own_bad="$(tr '\n' ',' <"$TMPD/own_bad")"
if [ -z "$own_bad" ] && [ "$ta_act" = "T13," ]; then
  report "AC-Y-9" "负责人集合={$own_act}；test-acceptor 行={$ta_act}" "⊆{主 Agent,coder,test-acceptor}；恰={T13}" PASS
else
  report "AC-Y-9" "负责人集合={$own_act}；越界={$own_bad}；test-acceptor 行={$ta_act}" "⊆{主 Agent,coder,test-acceptor}；恰={T13}" FAIL
fi

# ════════════════════════════════════════════════════════════════════════════
# AC-Y-11：幂等（内部连续判定两次 → 输出与退出码相同）
#   注：第二半句「对已退役正文重复执行锚点替换不产生第二条引用行」由
#   scripts/retire-epic3-sections.sh 的幂等性 + TC-Y-6 覆盖。
# ════════════════════════════════════════════════════════════════════════════
if [ "${CTL_INTERNAL:-0}" = "1" ]; then
  report "AC-Y-11" "内部 pass（由外层两次运行比对）" "两次输出/退出码相同" PASS
else
  r1="$TMPD/run1.txt"
  r2="$TMPD/run2.txt"
  CTL_INTERNAL=1 "$0" "$@" >"$r1" 2>&1
  rc1=$?
  CTL_INTERNAL=1 "$0" "$@" >"$r2" 2>&1
  rc2=$?
  if [ "$rc1" = "$rc2" ] && cmp -s "$r1" "$r2"; then
    report "AC-Y-11" "两次运行 rc=$rc1/$rc2 且输出逐字节相同" "两次一致（幂等）" PASS
  else
    report "AC-Y-11" "两次运行 rc=$rc1/${rc2}（输出不同）" "两次一致（幂等）" FAIL
  fi
fi

# ════════════════════════════════════════════════════════════════════════════
# AC-Y-12：标准漂移不劣化（基线由 DRIFT_BASELINE 给，默认 1）
# ════════════════════════════════════════════════════════════════════════════
bash "${ROOT_DIR}/scripts/check-standard-drift.sh" >/dev/null 2>&1
drift_rc=$?
if [ "$drift_rc" -le "$DRIFT_BASELINE" ]; then
  report "AC-Y-12" "drift rc=${drift_rc}（基线=${DRIFT_BASELINE}）" "rc <= 基线（不劣化）" PASS
else
  report "AC-Y-12" "drift rc=${drift_rc}（基线=${DRIFT_BASELINE}）" "rc <= 基线（不劣化）" FAIL
fi

# ════════════════════════════════════════════════════════════════════════════
# AC-Y-13：防自指污染（说明文字不得改变计数）
# ════════════════════════════════════════════════════════════════════════════
cp "$LEDGER" "$TMPD/poison_ledger.md"
printf '\n本表使用 critical: true 标注关键路径；负责人可为 test-acceptor。\n' >>"$TMPD/poison_ledger.md"
poison_crit="$(crit_set "$TMPD/poison_ledger.md")"
poison_own="$(owner_set "$TMPD/poison_ledger.md")"
poison_ta="$(totacceptor_set "$TMPD/poison_ledger.md")"
if [ "$poison_crit" = "$crit_act" ] && [ "$poison_own" = "$own_act" ] && [ "$poison_ta" = "$ta_act" ]; then
  report "AC-Y-13" "污染后 critical={$poison_crit} 负责人={$poison_own}" "与污染前一致" PASS
else
  report "AC-Y-13" "污染后 critical={$poison_crit} 负责人={$poison_own}（原 critical={$crit_act} 负责人={$own_act}）" "与污染前一致" FAIL
fi

# ════════════════════════════════════════════════════════════════════════════
printf 'LEDGER CHECK SUMMARY  passed=%s failed=%s\n' "$N_PASS" "$N_FAIL"
if [ "$N_FAIL" -ne 0 ]; then exit 1; fi
exit 0
