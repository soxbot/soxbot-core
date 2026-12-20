#!/usr/bin/env bash
# =============================================================================
# scripts/check-phasing-consistency.sh
#
# Issue #32（chore(design): 分期术语收口）的机械判定脚本 —— TX-4 产出。
# 覆盖 AC-1..AC-9 / AC-11（含 AC-5b / AC-6b / AC-6c / AC-6d）；AC-10 为负例集合，
# 由 scripts/negative-tests.sh（TX-5）承载。
#
# 设计要点
#   * 纯本地：不调用 gh、不访问网络；只读仓库文件 → 可离线复跑。
#   * fail-closed：文件缺失 / 节区锚点缺失 / 表头无「期次」列 → 打印 FATAL
#     并以非零退出码（2）结束；不静默通过。
#   * 行锚定：所有计数只统计「表格数据行」（^| 开头、且非分隔行、非表头行）；
#     说明性文本、引用块、图注一律不计入。
#   * 逐条打印：每条 AC 打印实际取值（不打印裸 PASS/FAIL）。
#   * 末尾打印汇总：PHASING CHECK SUMMARY passed=N failed=M；failed>0 → 退出码 1。
#   * 节区锚点（写死）：## 5.→## 6.（§5）、## 6.→## 7.（§6）、## 7.→## 8.（§7）、
#     ## 9.→## 10.（§9）、### 待验证→EOF。
#   * G1（AC-6 / AC-6c / AC-6b②）：期次单元格允许带「同格注明」，取单元格内
#     首个匹配 (?<![A-Za-z0-9])M1a|M1b|M1c|M2\+|M7(?![A-Za-z0-9]) 的 token。
#   * G2（AC-6b③）：命令单元格取其中全部 /[a-z][a-z-]+ 子串
#     （括注中 / 后紧跟空格或非 ASCII 字符者不计）。
#   * 依赖：bash + awk + grep + sed + sort；无 python3 依赖。
# =============================================================================

set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ADR012="$ROOT/docs/design/decisions/adr-012-phasing-and-verification-gates.md"
ADR014="$ROOT/docs/design/decisions/adr-014-concurrency-model.md"
CLI="$ROOT/docs/design/product/cli-surface.md"

passed=0
failed=0

ok() {
  passed=$((passed + 1))
  printf '[PASS] %s\n' "$*"
}
bad() {
  failed=$((failed + 1))
  printf '[FAIL] %s\n' "$*"
}

die() { # fail-closed：结构性缺陷（缺文件 / 缺锚点 / 缺列）→ 退出码 2
  printf 'FATAL: %s\n' "$*" >&2
  printf 'PHASING CHECK SUMMARY passed=%d failed=%d\n' "$passed" "$failed"
  exit 2
}

# --- 基础工具 ---------------------------------------------------------------

trim() { printf '%s' "$1" | sed -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//'; }

require_file() { # $1 = 路径
  [ -f "$1" ] || die "文件缺失：$1"
}

require_anchor() { # $1 = 文件, $2 = ERE, $3 = 锚点描述
  grep -qE -- "$2" "$1" || die "锚点不存在：$3（文件 $1，正则 $2）"
}

# 节区抽取：$1 文件, $2 起始 ERE, $3 结束 ERE（空串 = 到 EOF）。不含起止行本身。
section() {
  LC_ALL=C awk -v s="$2" -v e="$3" '
    insec == 0 && $0 ~ s { insec = 1; next }
    insec == 1 {
      if (e != "" && $0 ~ e) exit
      print
    }
  ' "$1"
}

# 表格数据行（stdin → stdout）：^| 开头；剔除分隔行与表头行（表头 = 紧随分隔行者）。
table_rows() {
  LC_ALL=C awk '
    /^\|/ { n++; lines[n] = $0; next }
    END {
      for (i = 1; i <= n; i++) {
        if (lines[i] ~ /^\|[ :|-]+$/) continue                     # 分隔行
        if (i < n && lines[i + 1] ~ /^\|[ :|-]+$/) continue         # 表头行
        print lines[i]
      }
    }
  '
}

# 取表格行的第 N 个单元格（1-based）。切分对转义竖线 \| 免疫。
cell() { # $1 = 行文本, $2 = 列序号
  printf '%s' "$1" | LC_ALL=C awk -v want="$2" '{
    s = $0; gsub(/\\\|/, "~~P~~", s)
    n = split(s, f, "|")
    if (want + 1 > n) { print ""; exit }
    c = f[want + 1]; gsub(/~~P~~/, "|", c)
    print c
  }'
}

# 首个期次 token（G1）：词边界锚定，允许同格注明。注意：**必须从参数取输入**，
# 不得读 stdin（否则会吞掉外层 while 循环的 heredoc 输入）。
first_phase_token() {
  printf '%s' "$1" | LC_ALL=C awk '{
    s = $0
    n = split("M1a M1b M1c M2+ M7", cand, " ")
    bestpos = 0; best = ""
    for (k = 1; k <= n; k++) {
      c = cand[k]; start = 1
      while (1) {
        p = index(substr(s, start), c)
        if (p == 0) break
        pos = start + p - 1
        cb = (pos == 1) ? "" : substr(s, pos - 1, 1)
        ca = substr(s, pos + length(c), 1)
        if (cb !~ /[A-Za-z0-9]/ && ca !~ /[A-Za-z0-9]/) {
          if (bestpos == 0 || pos < bestpos || (pos == bestpos && length(c) > length(best))) {
            bestpos = pos; best = c
          }
          break
        }
        start = pos + 1
      }
    }
    print best
  }'
}

# 单元格内是否存在「裸 M1」（词边界，即不属于 M1a/M1b/M1c/M1x 等）；从参数取输入
has_bare_m1() {
  printf '%s' "$1" | LC_ALL=C awk '{
    s = $0; start = 1
    while (1) {
      p = index(substr(s, start), "M1")
      if (p == 0) break
      pos = start + p - 1
      cb = (pos == 1) ? "" : substr(s, pos - 1, 1)
      ca = substr(s, pos + 2, 1)
      if (cb !~ /[A-Za-z0-9]/ && ca !~ /[A-Za-z0-9]/) { print "yes"; exit }
      start = pos + 1
    }
    print "no"
  }'
}

# 期次枚举校验：合法 → 输出 token；否则输出空
enum_ok() { # $1 = token
  case "$1" in
  M1a | M1b | M1c | M2+ | M7) printf '%s' "$1" ;;
  *) printf '' ;;
  esac
}

# 命令提取（G2）：stdin = 单元格文本 → stdout = 命令（每行一个）
extract_commands() {
  LC_ALL=C grep -oE '/[a-z][a-z-]+' || true
}

# 参数名提取（AC-6c 键规范）：stdin = 单元格文本 → stdout = 参数名（每行一个）
extract_params() {
  LC_ALL=C awk '{
    s = $0
    while (match(s, /`[^`]*`/)) {
      content = substr(s, RSTART + 1, RLENGTH - 2)
      s = substr(s, RSTART + RLENGTH)
      n = split(content, parts, ",")
      best = ""
      for (i = 1; i <= n; i++) {
        p = parts[i]
        sub(/^[ \t]+/, "", p)
        sub(/[ \t].*$/, "", p)
        if (p == "") continue
        if (best == "") best = p
        if (substr(p, 1, 2) == "--" && (substr(best, 1, 2) != "--" || length(p) > length(best))) best = p
      }
      if (best != "" && best != "--") print best
    }
  }'
}

norm_set() { # stdin → stdout：去空行、排序、去重
  sed '/^[[:space:]]*$/d' | sort -u
}

# 集合比对：$1 = 标签, $2 = 期望（空格分隔）, $3 = 实测（多行）
cmp_set() {
  local label="$1" exp ob n
  exp=$(printf '%s\n' $2 | norm_set)
  ob=$(printf '%s\n' "$3" | norm_set)
  n=$(printf '%s\n' "$exp" | sed '/^[[:space:]]*$/d' | wc -l | tr -d ' ')
  if [ "$exp" = "$ob" ]; then
    ok "${label}：集合相等（$n 项）"
  else
    bad "${label}：集合不等（期望 $n 项）；缺失=[$(comm -23 <(printf '%s\n' "$exp") <(printf '%s\n' "$ob") | tr '\n' ' ')] 多余=[$(comm -13 <(printf '%s\n' "$exp") <(printf '%s\n' "$ob") | tr '\n' ' ')]"
  fi
}

# --- 期望值表（源自 Issue #32 §2.3 值表，逐条写死）---------------------------

# 2026-12：`onboard`（plan-onboard-provider-login S1）进 §5 表（期次 M1c）⇒ 行数 10→11，
# M1c 分布 4→5。有意识的表面扩张，与 §6 的 #132/#124 登记同款。
EXP_SEC5_ROWS=11
EXP_SEC5_M1A=5 # soxbot / -p / --init / runtime / version
EXP_SEC5_M1C=5 # config / install / update / doctor / onboard
EXP_SEC5_M2P=1 # gui

EXP_CMD_TOTAL=28
EXP_CMD_M1A='/new /resume /model /thinking /settings /compact /copy /quit /status /logs /reload /view-prompt'
EXP_CMD_M1B=''
EXP_CMD_M1C='/role /runs /cancel /session /fork /clone /name /tree /export /import /login /logout /hotkeys /changelog'
EXP_CMD_M7='/attach /detach'

# #132 建档：`@path`（**裸位置参数**附件）+ 管道 stdin 进 §6 参数表 ⇒ 全集 38→39、M1a 31→32。
# 这是**有意识的表面扩张**（不是漂移）：业主裁定 (b) 已落档 cli-surface.md §6 语义注。
# #124 CLI-6 建档：`-nbt/--no-builtin-tools` 进 §6 参数表 ⇒ 全集 39→40、M1a 32→33。
# 同样是**有意识的表面扩张**（#124 §3 的 CLI-6 行本就含它；语义见 cli-surface.md §6.2）。
# #124 CLI-7 建档：`--no-themes` / `--offline` 进 §6 参数表 ⇒ 全集 40→42、M1a 33→35。
# 同属**有意识的表面扩张**（#124 §3 的 CLI-7 行含二者；语义见 cli-surface.md §6.3）。
# #124 CLI-7 ②(a) 建档：`--use-theme`（= `--theme` 别名）进 §6 参数表 ⇒ 全集 42→43、M1a 35→36。
# #124 CLI-8 本体后置（业主裁定 (b)，2026-10-05）：`--runtime` / `--runtime-url` 的期次由 **M1a → M2+**
#（语义 = 后置到 T12「daemon Run 通道」；cli-surface.md §6 表与 §6.1 已同步）。
# ⇒ 它们是**期次迁移**（不是删除）：全集仍含二者（43 不变），M1a 集合 36→34。
EXP_PARAM_TOTAL=43
EXP_PARAM_M1A='--provider --model --thinking --api-key --list-models --models --continue --resume --session --fork --new --name --session-dir --no-session --system-prompt --append-system-prompt --no-context-files --tools --exclude-tools --no-tools --no-builtin-tools --no-themes --offline --use-theme --approve --no-approve --print --export --tui-mode --theme --verbose --help --version @path'
EXP_PARAM_M1B='--approval-policy'
EXP_PARAM_M1C='--role --skill --no-skills --mcp --no-mcp --mode'

EXP_DIFF_NOTE='与 Epic #3 §2.3 字面的差异'

printf '=== 分期术语一致性判定（Issue #32 §3：AC-1..AC-9 / AC-11）===\n'
printf '仓库根：%s\n' "$ROOT"

# --- 前置条件（fail-closed）--------------------------------------------------

require_file "$ADR012"
require_file "$ADR014"
require_file "$CLI"
require_anchor "$ADR012" '^## 里程碑' 'adr-012 里程碑节'
require_anchor "$ADR012" '^### 待验证' 'adr-012 待验证节'
require_anchor "$ADR012" '^\| 里程碑 \| 内容 \| 出口条件 \|' 'adr-012 里程碑表头'

# 节区锚点必须都在（否则「锚点不存在」= fail-closed）
for a in '^## 5\.' '^## 6\.' '^## 7\.' '^## 8\.' '^## 9\.' '^## 10\.'; do
  require_anchor "$CLI" "$a" "cli-surface 节区锚点 $a"
done

# 三张表的表头必须含独立「期次」列（缺列 → fail-closed）
require_phase_column() { # $1 = 节区名, $2 = 节区文本
  local name="$1" text="$2" hdr found
  hdr=$(printf '%s\n' "$text" | LC_ALL=C awk '
    /^\|/ { n++; lines[n] = $0; next }
    END { for (i = 1; i < n; i++) if (lines[i + 1] ~ /^\|[ :|-]+$/) { print lines[i]; exit } }
  ')
  [ -n "$hdr" ] || die "$name 表格表头缺失（未找到表格）"
  found="no"
  local i=2
  while :; do
    local c
    c=$(cell "$hdr" "$i")
    [ -n "$c" ] || break
    [ "$(trim "$c")" = "期次" ] && {
      found="yes"
      break
    }
    i=$((i + 1))
    [ "$i" -le 8 ] || break
  done
  [ "$found" = "yes" ] || die "$name 表头缺独立「期次」列（表头：${hdr}）"
}

SEC5=$(section "$CLI" '^## 5\.' '^## 6\.')
SEC6=$(section "$CLI" '^## 6\.' '^## 7\.')
SEC7=$(section "$CLI" '^## 7\.' '^## 8\.')
SEC9=$(section "$CLI" '^## 9\.' '^## 10\.')

[ -n "$SEC5" ] || die "§5 节区为空（锚点 ## 5. → ## 6.）"
[ -n "$SEC6" ] || die "§6 节区为空（锚点 ## 6. → ## 7.）"
[ -n "$SEC7" ] || die "§7 节区为空（锚点 ## 7. → ## 8.）"
[ -n "$SEC9" ] || die "§9 节区为空（锚点 ## 9. → ## 10.）"

require_phase_column 'cli-surface §5' "$SEC5"
require_phase_column 'cli-surface §6' "$SEC6"
require_phase_column 'cli-surface §7' "$SEC7"

printf '\n---------------- AC-1（adr-012：M1/M1a/M1b/M1c 行数）----------------\n'
# --- AC-1 -------------------------------------------------------------------
c1_tri=$(grep -cE '^\| \*\*M1[abc]\*\*' "$ADR012")
c1_m1=$(grep -cE '^\| \*\*M1\*\*' "$ADR012")
m1row=$(grep -E '^\| \*\*M1\*\*' "$ADR012")
printf 'AC-1 实测：M1[abc] 行数=%s（期望 3）；裸 M1 行数=%s（期望 1）\n' "$c1_tri" "$c1_m1"
printf 'AC-1 实测：M1 行原文=%s\n' "$m1row"
[ "$c1_tri" -eq 3 ] && ok "AC-1① M1[abc] 行数=3" || bad "AC-1① M1[abc] 行数=${c1_tri}（期望 3）"
[ "$c1_m1" -eq 1 ] && ok "AC-1② 裸 M1 行数=1" || bad "AC-1② 裸 M1 行数=${c1_m1}（期望 1）"
case "$m1row" in
*M1a*) ok "AC-1③ M1 行含 M1a（汇总语义可判）" ;;
*) bad "AC-1③ M1 行不含 M1a：$m1row" ;;
esac

printf '\n---------------- AC-2（三行出口条件非占位）----------------\n'
# --- AC-2 -------------------------------------------------------------------
for m in M1a M1b M1c; do
  row=$(grep -E -- "^\| \*\*$m\*\*" "$ADR012")
  cond=$(trim "$(cell "$row" 3)")
  printf 'AC-2 实测：%s 第 3 列（出口条件）=「%s」\n' "$m" "$cond"
  case "$cond" in
  "" | - | — | TBD | 待定 | 待补)
    bad "AC-2 $m 出口条件为空或占位：[$cond]"
    ;;
  *)
    ok "AC-2 $m 出口条件非空且非占位"
    ;;
  esac
done

printf '\n---------------- AC-3（待验证段：旧悬空行=0，Issue #2>=1）----------------\n'
# --- AC-3 -------------------------------------------------------------------
pend=$(section "$ADR012" '^### 待验证' '')
c3_sp2=$(printf '%s\n' "$pend" | grep -c '^- SP2 ' || true)
c3_iss2=$(printf '%s\n' "$pend" | grep -c 'Issue #2' || true)
printf 'AC-3 实测：待验证段行数=%s；`^- SP2 `=%s（期望 0）；含 `Issue #2` 行数=%s（期望 >=1）\n' \
  "$(printf '%s\n' "$pend" | grep -c '.' || true)" "$c3_sp2" "$c3_iss2"
[ "$c3_sp2" -eq 0 ] && ok 'AC-3① 待验证段旧悬空行（行锚定 "^- SP2 "）=0' || bad "AC-3① 待验证段旧悬空行（行锚定 \"^- SP2 \"）=${c3_sp2}（期望 0）"
[ "$c3_iss2" -ge 1 ] && ok "AC-3② 待验证段含 Issue #2 行数=${c3_iss2}（>=1）" || bad "AC-3② 待验证段含 Issue #2 行数=${c3_iss2}（期望 >=1）"

printf '\n---------------- AC-4（adr-012 关联行含 adr-014）----------------\n'
# --- AC-4 -------------------------------------------------------------------
rel_lines=$(grep -n '^- 关联：' "$ADR012" || true)
printf 'AC-4 实测：`^- 关联：` 命中行：\n%s\n' "${rel_lines:-（无）}"
if [ -z "$rel_lines" ]; then
  bad 'AC-4 未找到「- 关联：」行'
else
  if printf '%s\n' "$rel_lines" | grep -q 'adr-014'; then
    ok "AC-4 关联行含 adr-014"
  else
    bad "AC-4 关联行不含 adr-014：$rel_lines"
  fi
fi

printf '\n---------------- AC-5（adr-014：第一期=0 / M1a>=2 / 并发键期次）----------------\n'
# --- AC-5 -------------------------------------------------------------------
c5_ph=$(grep -c '第一期' "$ADR014" || true)
c5_m1a=$(grep -c 'M1a' "$ADR014" || true)
printf 'AC-5 实测：adr-014「第一期」=%s（期望 0）；「M1a」=%s（期望 >=2）\n' "$c5_ph" "$c5_m1a"
[ "$c5_ph" -eq 0 ] && ok "AC-5① adr-014 第一期=0" || bad "AC-5① adr-014 第一期=${c5_ph}（期望 0）"
[ "$c5_m1a" -ge 2 ] && ok "AC-5② adr-014 M1a=${c5_m1a}（>=2）" || bad "AC-5② adr-014 M1a=${c5_m1a}（期望 >=2）"

for key in max_concurrent_runs per_session_max queue_policy; do
  krow=$(grep -E -- "^\| \`concurrency\.$key\`" "$ADR014" || true)
  printf 'AC-5 实测：键 %s 行：%s\n' "$key" "${krow:-（未找到）}"
  if [ -z "$krow" ]; then
    bad "AC-5③ 未找到三键行之一：$key"
  elif printf '%s' "$krow" | grep -q 'M1a'; then
    ok "AC-5③ 三键行 $key 含 M1a"
  else
    bad "AC-5③ 三键行 $key 不含 M1a：$krow"
  fi
done
krow4=$(grep -E -- '^\| `concurrency\.per_run_max_agents`' "$ADR014" || true)
printf 'AC-5 实测：键 per_run_max_agents 行：%s\n' "${krow4:-（未找到）}"
if [ -z "$krow4" ]; then
  bad "AC-5④ 未找到 per_run_max_agents 行"
elif printf '%s' "$krow4" | grep -q 'M4'; then
  ok "AC-5④ per_run_max_agents 行含 M4"
else
  bad "AC-5④ per_run_max_agents 行不含 M4：$krow4"
fi

printf '\n---------------- AC-5b（cli-surface：第一期=0）----------------\n'
# --- AC-5b ------------------------------------------------------------------
c5b=$(grep -c '第一期' "$CLI" || true)
printf 'AC-5b 实测：cli-surface「第一期」=%s（期望 0）\n' "$c5b"
[ "$c5b" -eq 0 ] && ok "AC-5b cli-surface 第一期=0" || bad "AC-5b cli-surface 第一期=${c5b}（期望 0）"

printf '\n---------------- AC-6（§5 期次列：G1 token 规则 + 裸 M1=0）----------------\n'
# --- AC-6 -------------------------------------------------------------------
s5_rows=$(printf '%s\n' "$SEC5" | table_rows)
s5_n=0
s5_tokok=0
s5_bare=0
s5_dist_m1a=0
s5_dist_m1b=0
s5_dist_m1c=0
s5_dist_m2p=0
s5_dist_m7=0
idx=0
while IFS= read -r row; do
  [ -n "$row" ] || continue
  idx=$((idx + 1))
  c=$(cell "$row" 3)
  tok=$(first_phase_token "$c")
  bare=$(has_bare_m1 "$c")
  s5_n=$((s5_n + 1))
  printf 'AC-6 实测：§5 数据行[%d] 期次单元格=「%s」→ G1 token=%s；裸 M1=%s\n' "$idx" "$(trim "$c")" "${tok:-<无>}" "$bare"
  if [ "$tok" != "$(enum_ok "$tok")" ] || [ -z "$tok" ]; then
    : # 记入下方 FAIL 计数
  else
    s5_tokok=$((s5_tokok + 1))
    case "$tok" in
    M1a) s5_dist_m1a=$((s5_dist_m1a + 1)) ;;
    M1b) s5_dist_m1b=$((s5_dist_m1b + 1)) ;;
    M1c) s5_dist_m1c=$((s5_dist_m1c + 1)) ;;
    M2+) s5_dist_m2p=$((s5_dist_m2p + 1)) ;;
    M7) s5_dist_m7=$((s5_dist_m7 + 1)) ;;
    esac
  fi
  [ "$bare" = "no" ] || s5_bare=$((s5_bare + 1))
done <<<"$s5_rows"

printf 'AC-6 实测：§5 表格数据行数=%s（期望 %s）；期次 token∈枚举=%s；分布 M1a=%s M1b=%s M1c=%s M2+=%s M7=%s\n' \
  "$s5_n" "$EXP_SEC5_ROWS" "$s5_tokok" "$s5_dist_m1a" "$s5_dist_m1b" "$s5_dist_m1c" "$s5_dist_m2p" "$s5_dist_m7"
[ "$s5_n" -gt 0 ] || bad "AC-6 §5 表格数据行为 0（锚定失败）"
[ "$s5_n" -eq "$s5_tokok" ] && ok "AC-6① §5 期次 token∈枚举的行数=$s5_tokok/${s5_n}（全量）" ||
  bad "AC-6① §5 期次 token∈枚举的行数=$s5_tokok/${s5_n}（存在枚举外/空值）"
[ "$s5_bare" -eq 0 ] && ok "AC-6② §5 裸 M1 期次单元格=0" || bad "AC-6② §5 裸 M1 期次单元格=${s5_bare}（期望 0）"
[ "$s5_n" -eq "$EXP_SEC5_ROWS" ] && ok "AC-6③ §5 数据行数=${EXP_SEC5_ROWS}（与值表 (a) 一致）" ||
  bad "AC-6③ §5 数据行数=${s5_n}（期望 ${EXP_SEC5_ROWS}）"
if [ "$s5_dist_m1a" -eq "$EXP_SEC5_M1A" ] && [ "$s5_dist_m1c" -eq "$EXP_SEC5_M1C" ] && [ "$s5_dist_m2p" -eq "$EXP_SEC5_M2P" ] && [ "$s5_dist_m7" -eq 0 ] && [ "$s5_dist_m1b" -eq 0 ]; then
  ok "AC-6④ §5 期次分布与值表 (a) 一致（M1a:5 / M1c:4 / M2+:1）"
else
  bad "AC-6④ §5 期次分布与值表 (a) 不一致：M1a=${s5_dist_m1a}（期望 ${EXP_SEC5_M1A}）M1c=${s5_dist_m1c}（期望 ${EXP_SEC5_M1C}）M2+=${s5_dist_m2p}（期望 ${EXP_SEC5_M2P}）M1b=$s5_dist_m1b M7=$s5_dist_m7"
fi

printf '\n---------------- AC-6b（§7 命令：G2 提取 + 集合完备）----------------\n'
# --- AC-6b ------------------------------------------------------------------
s7_rows=$(printf '%s\n' "$SEC7" | table_rows)
obs_cmd_m1a=''
obs_cmd_m1b=''
obs_cmd_m1c=''
obs_cmd_m7=''
s7_nocmd=0
s7_nophase=0
s7_badphase=0
idx=0
all_cmd=''
while IFS= read -r row; do
  [ -n "$row" ] || continue
  idx=$((idx + 1))
  cmds=$(printf '%s' "$(cell "$row" 2)" | extract_commands)
  c=$(cell "$row" 4)
  tok=$(first_phase_token "$c")
  bare=$(has_bare_m1 "$c")
  printf 'AC-6b 实测：§7 数据行[%d] 命令=「%s」→ G2 提取=[%s]；期次单元格=「%s」→ token=%s；裸 M1=%s\n' \
    "$idx" "$(trim "$(cell "$row" 2)")" "$(printf '%s' "$cmds" | tr '\n' ' ')" "$(trim "$c")" "${tok:-<无>}" "$bare"
  [ -n "$cmds" ] || s7_nocmd=$((s7_nocmd + 1))
  if [ -z "$tok" ] || [ "$tok" != "$(enum_ok "$tok")" ]; then
    s7_badphase=$((s7_badphase + 1))
  fi
  [ "$bare" = "no" ] || s7_nophase=$((s7_nophase + 1))
  case "$tok" in
  M1a) obs_cmd_m1a="${obs_cmd_m1a}
$cmds" ;;
  M1b) obs_cmd_m1b="${obs_cmd_m1b}
$cmds" ;;
  M1c) obs_cmd_m1c="${obs_cmd_m1c}
$cmds" ;;
  M7) obs_cmd_m7="${obs_cmd_m7}
$cmds" ;;
  esac
  all_cmd="${all_cmd}
$cmds"
done <<<"$s7_rows"

printf 'AC-6b 实测：§7 表格数据行数=%s；命令总数=%s（期望 %s）；期次 token 异常行=%s；裸 M1 期次单元格=%s\n' \
  "$idx" "$(printf '%s\n' "$all_cmd" | sed '/^[[:space:]]*$/d' | wc -l | tr -d ' ')" "$EXP_CMD_TOTAL" "$s7_badphase" "$s7_nophase"
printf 'AC-6b 实测：§7 期次分布 M1a=%s / M1b=%s / M1c=%s / M7=%s\n' \
  "$(printf '%s\n' "$obs_cmd_m1a" | sed '/^[[:space:]]*$/d' | sort -u | wc -l | tr -d ' ')" \
  "$(printf '%s\n' "$obs_cmd_m1b" | sed '/^[[:space:]]*$/d' | sort -u | wc -l | tr -d ' ')" \
  "$(printf '%s\n' "$obs_cmd_m1c" | sed '/^[[:space:]]*$/d' | sort -u | wc -l | tr -d ' ')" \
  "$(printf '%s\n' "$obs_cmd_m7" | sed '/^[[:space:]]*$/d' | sort -u | wc -l | tr -d ' ')"

[ "$s7_nocmd" -eq 0 ] && ok "AC-6b① §7 每行均提取到命令（无空值）" || bad "AC-6b① §7 有 $s7_nocmd 行未提取到命令"
[ "$s7_badphase" -eq 0 ] && ok "AC-6b② §7 期次 token 全部∈枚举且非空" || bad "AC-6b② §7 有 $s7_badphase 行期次 token 为空或枚举外"
[ "$s7_nophase" -eq 0 ] && ok "AC-6b② §7 裸 M1 期次单元格=0" || bad "AC-6b② §7 裸 M1 期次单元格=$s7_nophase"

dupc=$(printf '%s\n' "$all_cmd" | sed '/^[[:space:]]*$/d' | sort | uniq -d | tr '\n' ' ')
[ -z "$dupc" ] && ok "AC-6b③ §7 命令无重复（每命令恰好属一期）" || bad "AC-6b③ §7 命令重复（跨期次归属）：$dupc"
tot=$(printf '%s\n' "$all_cmd" | sed '/^[[:space:]]*$/d' | sort -u | wc -l | tr -d ' ')
[ "$tot" -eq "$EXP_CMD_TOTAL" ] && ok "AC-6b③ §7 命令全集=$EXP_CMD_TOTAL" || bad "AC-6b③ §7 命令全集=${tot}（期望 ${EXP_CMD_TOTAL}）"
cmp_set "AC-6b③ §7 M1a 命令" "$EXP_CMD_M1A" "$obs_cmd_m1a"
cmp_set "AC-6b③ §7 M1b 命令" "$EXP_CMD_M1B" "$obs_cmd_m1b"
cmp_set "AC-6b③ §7 M1c 命令" "$EXP_CMD_M1C" "$obs_cmd_m1c"
cmp_set "AC-6b③ §7 M7 命令" "$EXP_CMD_M7" "$obs_cmd_m7"

printf '\n---------------- AC-6c（§6 参数：键规范 + 集合完备）----------------\n'
# --- AC-6c ------------------------------------------------------------------
s6_rows=$(printf '%s\n' "$SEC6" | table_rows)
obs_p_m1a=''
obs_p_m1b=''
obs_p_m1c=''
all_p=''
idx=0
s6_badphase=0
s6_nophase=0
s6_noparam=0
while IFS= read -r row; do
  [ -n "$row" ] || continue
  idx=$((idx + 1))
  ps=$(printf '%s' "$(cell "$row" 2)" | extract_params)
  c=$(cell "$row" 3)
  tok=$(first_phase_token "$c")
  bare=$(has_bare_m1 "$c")
  printf 'AC-6c 实测：§6 数据行[%d] 参数=[%s]；期次单元格=「%s」→ G1 token=%s；裸 M1=%s\n' \
    "$idx" "$(printf '%s' "$ps" | tr '\n' ' ')" "$(trim "$c")" "${tok:-<无>}" "$bare"
  [ -n "$(printf '%s' "$ps" | tr -d '[:space:]')" ] || s6_noparam=$((s6_noparam + 1))
  if [ -z "$tok" ] || [ "$tok" != "$(enum_ok "$tok")" ]; then s6_badphase=$((s6_badphase + 1)); fi
  [ "$bare" = "no" ] || s6_nophase=$((s6_nophase + 1))
  case "$tok" in
  M1a) obs_p_m1a="${obs_p_m1a}
$ps" ;;
  M1b) obs_p_m1b="${obs_p_m1b}
$ps" ;;
  M1c) obs_p_m1c="${obs_p_m1c}
$ps" ;;
  esac
  all_p="${all_p}
$ps"
done <<<"$s6_rows"

printf 'AC-6c 实测：§6 表格数据行数=%s；参数总数=%s（期望 %s）；期次 token 异常行=%s；裸 M1 期次单元格=%s\n' \
  "$idx" "$(printf '%s\n' "$all_p" | sed '/^[[:space:]]*$/d' | sort -u | wc -l | tr -d ' ')" "$EXP_PARAM_TOTAL" "$s6_badphase" "$s6_nophase"
printf 'AC-6c 实测：§6 期次分布 M1a=%s / M1b=%s / M1c=%s\n' \
  "$(printf '%s\n' "$obs_p_m1a" | sed '/^[[:space:]]*$/d' | sort -u | wc -l | tr -d ' ')" \
  "$(printf '%s\n' "$obs_p_m1b" | sed '/^[[:space:]]*$/d' | sort -u | wc -l | tr -d ' ')" \
  "$(printf '%s\n' "$obs_p_m1c" | sed '/^[[:space:]]*$/d' | sort -u | wc -l | tr -d ' ')"

[ "$s6_noparam" -eq 0 ] && ok "AC-6c① §6 每行均提取到参数（无空值）" || bad "AC-6c① §6 有 $s6_noparam 行未提取到参数"
[ "$s6_badphase" -eq 0 ] && ok "AC-6c② §6 期次 token 全部∈枚举且非空" || bad "AC-6c② §6 有 $s6_badphase 行期次 token 为空或枚举外"
[ "$s6_nophase" -eq 0 ] && ok "AC-6c② §6 裸 M1 期次单元格=0" || bad "AC-6c② §6 裸 M1 期次单元格=$s6_nophase"
dupp=$(printf '%s\n' "$all_p" | sed '/^[[:space:]]*$/d' | sort | uniq -d | tr '\n' ' ')
[ -z "$dupp" ] && ok "AC-6c③ §6 参数无重复（每参数恰好属一期）" || bad "AC-6c③ §6 参数重复：$dupp"
totp=$(printf '%s\n' "$all_p" | sed '/^[[:space:]]*$/d' | sort -u | wc -l | tr -d ' ')
[ "$totp" -eq "$EXP_PARAM_TOTAL" ] && ok "AC-6c③ §6 参数全集=$EXP_PARAM_TOTAL" || bad "AC-6c③ §6 参数全集=${totp}（期望 ${EXP_PARAM_TOTAL}）"
cmp_set "AC-6c③ §6 M1a 参数" "$EXP_PARAM_M1A" "$obs_p_m1a"
cmp_set "AC-6c③ §6 M1b 参数" "$EXP_PARAM_M1B" "$obs_p_m1b"
cmp_set "AC-6c③ §6 M1c 参数" "$EXP_PARAM_M1C" "$obs_p_m1c"

printf '\n---------------- AC-6d（四超清单参数 = M1c + §6 差异登记串）----------------\n'
# --- AC-6d ------------------------------------------------------------------
for p in --role --skill --no-skills --no-mcp; do
  found=""
  idx2=0
  while IFS= read -r row; do
    [ -n "$row" ] || continue
    idx2=$((idx2 + 1))
    ps=$(printf '%s' "$(cell "$row" 2)" | extract_params)
    if printf '%s\n' "$ps" | grep -qxF -- "$p"; then
      found="$found [$p ← §6 数据行 $idx2 期次=$(first_phase_token "$(cell "$row" 3)")]"
    fi
  done <<<"$s6_rows"
  printf 'AC-6d 实测：参数 %s 在 §6 的期次：%s\n' "$p" "${found:-（未登记）}"
  case "$found" in
  *"期次=M1c"*) ok "AC-6d① $p 期次=M1c" ;;
  *) bad "AC-6d① $p 期次非 M1c 或未登记：$found" ;;
  esac
done
c6d_note=$(printf '%s\n' "$SEC6" | grep -cF -- "$EXP_DIFF_NOTE" || true)
printf 'AC-6d 实测：§6 节区内差异登记串「%s」命中行数=%s（期望 1）\n' "$EXP_DIFF_NOTE" "$c6d_note"
[ "$c6d_note" -eq 1 ] && ok "AC-6d② §6 差异登记串命中=1" || bad "AC-6d② §6 差异登记串命中=${c6d_note}（期望 1）"

printf '\n---------------- AC-7（/view-prompt 登记于 §7）----------------\n'
# --- AC-7 -------------------------------------------------------------------
vp_all=$(grep -n 'view-prompt' "$CLI" || true)
s7_start=$(grep -n '^## 7\.' "$CLI" | head -1 | cut -d: -f1)
s8_start=$(grep -n '^## 8\.' "$CLI" | head -1 | cut -d: -f1)
vp_sec=$(printf '%s\n' "$SEC7" | grep -c 'view-prompt' || true)
printf 'AC-7 实测：全文件 `view-prompt` 命中行数=%s；§7 节区行范围=%s..%s；§7 内命中数=%s\n' \
  "$(printf '%s\n' "$vp_all" | grep -c '.' || true)" "$s7_start" "$s8_start" "$vp_sec"
printf 'AC-7 实测：全文件命中明细：\n%s\n' "${vp_all:-（无）}"
[ "$vp_sec" -ge 1 ] && ok "AC-7 /view-prompt 命中位于 §7 节区内，次数=$vp_sec" ||
  bad "AC-7 /view-prompt 未在 §7 节区内登记（全文件命中：$(printf '%s' "$vp_all" | wc -l | tr -d ' ')）"

printf '\n---------------- AC-9（adr-012 M1a 出口条件交叉一致性）----------------\n'
# --- AC-9 -------------------------------------------------------------------
m1a_row=$(grep -E '^\| \*\*M1a\*\*' "$ADR012")
m1a_cond=$(trim "$(cell "$m1a_row" 3)")
printf 'AC-9 实测：M1a 出口条件=「%s」\n' "$m1a_cond"
for kw in SP1 SP5 覆盖率 冒烟; do
  if printf '%s' "$m1a_cond" | grep -qF -- "$kw"; then
    ok "AC-9 M1a 出口条件含 $kw"
  else
    bad "AC-9 M1a 出口条件不含 $kw"
  fi
done

printf '\n---------------- AC-8（§9 的 M1 行改标）----------------\n'
# --- AC-8 -------------------------------------------------------------------
m1_sec9=$(printf '%s\n' "$SEC9" | grep -E '^\| \*\*M1\*\*' || true)
printf 'AC-8 实测：§9 的 M1 行原文=%s\n' "${m1_sec9:-（未找到）}"
if [ -z "$m1_sec9" ]; then
  bad 'AC-8 §9 未找到「| **M1**」行'
else
  printf '%s' "$m1_sec9" | grep -qF 'M1c' && ok "AC-8① §9 M1 行含 M1c" || bad "AC-8① §9 M1 行不含 M1c"
  printf '%s' "$m1_sec9" | grep -qF 'Issue #3' && ok "AC-8② §9 M1 行含 Issue #3" || bad "AC-8② §9 M1 行不含 Issue #3"
  if printf '%s' "$m1_sec9" | grep -qE '(^|[^[:alnum:]])M1[[:space:]]*=[[:space:]]*§5 全部子命令'; then
    bad "AC-8③ §9 M1 行仍含「M1 = §5 全部子命令 …」旧表述"
  else
    ok "AC-8③ §9 M1 行不含「M1 = §5 全部子命令 …」旧表述"
  fi
fi

printf '\n---------------- AC-11（标准无漂移）----------------\n'
# --- AC-11 ------------------------------------------------------------------
drift_out=$(bash "$ROOT/scripts/check-standard-drift.sh" 2>&1)
drift_rc=$?
printf 'AC-11 实测：%s\n' "$drift_out"
printf 'AC-11 实测：check-standard-drift.sh 退出码=%s（期望 0）\n' "$drift_rc"
[ "$drift_rc" -eq 0 ] && ok "AC-11 标准漂移检查 rc=0" || bad "AC-11 标准漂移检查 rc=${drift_rc}（期望 0）"

printf '\nPHASING CHECK SUMMARY passed=%d failed=%d\n' "$passed" "$failed"
[ "$failed" -eq 0 ] || exit 1
exit 0
