#!/usr/bin/env bash
# ============================================================================
# run-epic7-acs.sh —— Epic #7 批 3 的「唯一执行序列」单一驱动
#
# 依据：Epic #7 §5「唯一执行序列（由单一驱动脚本保证，禁止临时编排）」
#   0) 安装          bash scripts/sync-standard.sh（写入真实 ~/.pi/agent）
#   1) 终态检查      E1 E2 E5 E7-1 E8 E9 E10 E11 E12
#   2) 正例          E3 E4 E6
#   3) 篡改负例      E7-2（篡改全局副本 → 期望非 0）
#                    E10-2（全局副本写入 soxbot-core → 期望命中 ≥1）
#   4) resync 复位
#   5) E11-2         独立 worktree 篡改 docs/tasks/issue-14.md → 期望非 0
#   6) 复跑终态      E1 E2 E11 E12
#
# 安全设计：
#   * 默认**不写真实 home**：步骤 0/3/4 需 `--write-real-home` 显式开启；
#   * 一旦发生篡改，退出前**一律 resync 复位**（trap EXIT），失败也复位，并告警；
#   * 篡改目标恒在 $AGENT_DIR 内；E11-2 只在 mktemp 的独立 worktree 内进行；
#   * 仓库脏时拒绝执行写步骤（#8 的 sync 对脏源 fail-closed）。
#
# 已知局限（S7 评审实证，2026-09-14，PR #25）：
#   * **静默空操作不可自检**：若某条判据命令被改成「不做事但退出 0」（如 `true`），
#     本驱动器**自身无法识别**（实测 E1 假 PASS）。缓解：AC 间**冗余**——E7-1 的
#     `gate.sh standard` 覆盖数交叉核对会暴露（实测 failed=1）。彻底防恒真需
#     判据自带负例（E7-2/E10-2/E11-2 即此思路）。
#   * **rc=124 属环境超时**（E3/E4 会话类，单次上限 150s；满负载下可能超时）：
#     本驱动器按「未满足判据」计 FAIL 并**逐次打印 rc**。**不得以重跑掩盖**
#     （Epic §3「禁止重跑取好」）；须在空载下作**一次性**判定并如实记载。
#   * **SIGKILL 窗口**：EXIT trap 在 SIGKILL 下不可执行（实测），故篡改窗口内被
#     SIGKILL 会**残留篡改态**；事后由 `check-standard-drift.sh` 发现。
#
# 判据来源：Epic #7 §3.1 围栏代码块（**唯一权威**）。本脚本以**语义等价**方式复用其命令，
# 改写点如下（均为**收紧**，不放松；二轮评审 N5 要求明列）：
#   * 会话类命令外加 `scripts/run-with-timeout.sh`（退出码 124→判 FAIL，不改变判定语义）；
#   * **AC-E9 收紧**：Epic 原文以 `echo $?` 结尾 → **自身恒真**（`echo` 恒退出 0，任何情形都通过）。
#     本脚本改为对 `test` 判定取退出码：删掉任一机制文件即 FAIL。
#   * **计数取值剥离空白（Issue #49 TE-2）**：凡以管道喂入 `wc -l` 的计数一律 `| wc -l | tr -d '[:space:]'` 后再判定（BSD 填充定宽 / GNU 不填充 → 两者均可判；不改变任何判据语义/阈值）。
#   * **全局对象统一取 `$AGENT_DIR`**（= `${PI_AGENT_DIR:-$HOME/.pi/agent}`）：未设 `PI_AGENT_DIR`
#     时即 Epic 原文的 `~/.pi/agent`（**终态口径**，判定不变）；设为主时用于**隔离模式**，
#     使「篡改对象」与「判定对象」同口径（二轮 N3 修复）。
#
# 用法：
#   scripts/run-epic7-acs.sh [--write-real-home] [--no-sessions] [--with-e6]
#     --write-real-home  启用步骤 0/3/4（真实安装 + 篡改负例 + resync 复位）
#     --no-sessions      跳过会话类正例 E3/E4
#     --with-e6           单独启用 E6（不经会话）——供 E6 判定的**防恒真对抗测试**使用
# 退出码：0 全过；1 有失败；2 用法/前置错误。
# bash 兼容：仅用 bash 3.2 可用特性。
# ============================================================================
set -u

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
AGENT_DIR="${PI_AGENT_DIR:-$HOME/.pi/agent}"
WRITE_REAL=0
RUN_SESSIONS=1
WITH_E6=0

for a in "$@"; do
  case "$a" in
  --write-real-home) WRITE_REAL=1 ;;
  --no-sessions) RUN_SESSIONS=0 ;;
  --with-e6) WITH_E6=1 ;;
  -h | --help)
    sed -n '2,30p' "$0"
    exit 0
    ;;
  *)
    printf '未知参数: %s\n' "$a" >&2
    exit 2
    ;;
  esac
done

PASS=0 FAIL=0 SKIP=0
TAMPERED=0
declare -a FAILED_NAMES
FAILED_NAMES=()

ok() {
  PASS=$((PASS + 1))
  printf '  [PASS] %s\n' "$1"
}
bad() {
  FAIL=$((FAIL + 1))
  FAILED_NAMES[${#FAILED_NAMES[@]}]="$1"
  printf '  [FAIL] %s\n' "$1"
}
skip() {
  SKIP=$((SKIP + 1))
  printf '  [SKIP] %s（%s）\n' "$1" "$2"
}

# 会话类 AC：按 Epic §3 判定口径**重复 3 次**，逐次留证，3 次全过才计 PASS。
run_session_ac() { # $1=名称 $2=命令（单次）
  local __name="$1" __cmd="$2" __i=1 __rc __allok=1
  while [ "$__i" -le 3 ]; do
    (eval "$__cmd") >/dev/null 2>&1
    __rc=$?
    printf '    %s run%s: rc=%s\n' "$__name" "$__i" "$__rc"
    [ "$__rc" -eq 0 ] || __allok=0
    __i=$((__i + 1))
  done
  if [ "$__allok" -eq 1 ]; then ok "${__name}（重复 3 次全过）"; else bad "${__name}（3 次中至少 1 次未过）"; fi
}

# 期望「通过」：命令退出码为 0
# 注意：命令在**子 shell**中执行——既隔离 cd 副作用，也避免命令内的变量赋值
# （如 AC-E8(b) 的 n/m、AC-E3 的 nums）覆盖本函数的 local（曾致标签被污染）。
expect_zero() { # $1=名称 $2=命令
  local __name="$1" __cmd="$2" __rc
  (eval "$__cmd") >/dev/null 2>&1
  __rc=$?
  if [ "$__rc" -eq 0 ]; then ok "$__name"; else bad "${__name}（退出码 ${__rc}）"; fi
}
# 期望「非零」：负例必须**因为判据被违反**而失败，而**不是**因为命令本身不可用。
# 拒绝 rc 126/127（不可执行/找不到）——否则即 S7 实证的「负例因错误的原因通过」。
# 可选 $3：输出特征正则（要求命中，进一步钉住「失败原因」）。
expect_nonzero() { # $1=名称 $2=命令 $3=（可选）输出特征正则
  local __name="$1" __cmd="$2" __sig="${3:-}" __rc __out
  __out="$( (eval "$__cmd") 2>&1)"
  __rc=$?
  case "$__rc" in
  0)
    bad "${__name}（负例恒真：期望非零，实得 0）"
    return
    ;;
  126 | 127)
    bad "${__name}（rc=${__rc}：命令不可用/不可执行 → 负例因错误的原因通过）"
    return
    ;;
  esac
  if [ -n "$__sig" ] && ! printf '%s\n' "$__out" | grep -qE "$__sig"; then
    bad "${__name}（非零 rc=$__rc 但输出未命中特征 /$__sig/；前 120 字：$(printf '%s' "$__out" | head -c 120)）"
    return
  fi
  ok "$__name"
}
# 期望「计数 ≥ 阈值」
# Issue #49 TE-2：**取值处先剥离空白**。BSD 的管道计数（`wc` 的 `-l`）会填充为定宽，GNU 不填充；
#   实测（Issue §1 E3）：`… | wc -l | cat -et` → `1$`（7 个前导空格），而 `… | wc -l | tr -d '[:space:]'` → `1`。
#   原 `case "${__v}" in ''|*[!0-9]*)` 会把 BSD 填充后的 `1` 误判为「非数字」⇒ 假红；
#   剥离空白后 BSD/GNU 输出**均可判**（判据语义与阈值不变）。
expect_count() { # $1=名称 $2=命令（输出为数字） $3=阈值
  local __name="$1" __cmd="$2" __min="$3" __v
  __v="$( (eval "${__cmd}") 2>/dev/null | tail -n 1 | tr -d '[:space:]')"
  case "$__v" in '' | *[!0-9]*)
    bad "${__name}（未得到数字：${__v}）"
    return
    ;;
  esac
  if [ "$__v" -ge "$__min" ]; then ok "${__name}（$__v ≥ ${__min}）"; else bad "${__name}（$__v < ${__min}）"; fi
}

restore() {
  if [ "$TAMPERED" = 1 ]; then
    printf '\n[复位] resync 全局侧 …\n'
    if bash "$ROOT_DIR/scripts/sync-standard.sh" >/dev/null 2>&1; then
      printf '[复位] 完成\n'
    else
      printf '[复位] 失败——全局侧可能仍处篡改状态，请人工执行 scripts/sync-standard.sh\n' >&2
    fi
  fi
}
trap restore EXIT

printf '=== Epic #7 批 3 唯一执行序列（write_real_home=%s sessions=%s）===\n' "$WRITE_REAL" "$RUN_SESSIONS"
printf '仓库 : %s（HEAD %s）\n' "$ROOT_DIR" "$(git -C "$ROOT_DIR" rev-parse --short HEAD 2>/dev/null || echo '?')"
printf '全局 : %s\n' "$AGENT_DIR"
if [ "$AGENT_DIR" != "$HOME/.pi/agent" ]; then
  printf '注意：PI_AGENT_DIR 已覆盖 → 本次为**隔离模式**，全部判据对象 = %s（非终态口径）\n' "$AGENT_DIR" >&2
fi
if [ -n "$(git -C "$ROOT_DIR" status --porcelain 2>/dev/null)" ]; then
  printf '前置错误：仓库工作区不干净（#8 的 sync 对脏源 fail-closed）\n' >&2
  exit 2
fi

# 隔离模式的一致性守卫（与三轮 N3 同族；四轮 finding #4 补强：**过陈旧**也要拦）：
# `PI_AGENT_DIR` 被覆盖但**未给 --write-real-home** 时，目标目录不会被安装（或已陈旧）
# → 终态类判据（E1/E2/E7/E8/E10）**必然失败**，易被误读为回归。
# 以 `check-standard-drift.sh`（尊重 PI_AGENT_DIR）作为「已安装且与真源一致」的判据。
if [ "$AGENT_DIR" != "$HOME/.pi/agent" ] && [ "$WRITE_REAL" != 1 ]; then
  if [ ! -f "$AGENT_DIR/AGENTS.md" ] || ! bash "$ROOT_DIR/scripts/check-standard-drift.sh" >/dev/null 2>&1; then
    printf '前置错误：隔离模式（PI_AGENT_DIR=%s）且未给 --write-real-home → 目标**未安装或已陈旧**，终态类判据必然失败。\n' "$AGENT_DIR" >&2
    printf '  正确用法：PI_AGENT_DIR=%s bash %s --write-real-home --no-sessions\n' "$AGENT_DIR" "$0" >&2
    exit 2
  fi
fi

# ---------------------------------------------------------------- 步骤 0 安装
printf '\n[0] 安装（真实写入 %s）\n' "$AGENT_DIR"
if [ "$WRITE_REAL" = 1 ]; then
  if bash "$ROOT_DIR/scripts/sync-standard.sh" >/dev/null 2>&1; then ok 'E0 安装（sync-standard.sh）'; else bad 'E0 安装（sync-standard.sh）'; fi
else
  skip 'E0 安装' '未给 --write-real-home'
fi

# ------------------------------------------------------- 步骤 1 终态检查
printf '\n[1] 终态检查\n'
expect_zero 'E1 漂移检查为零' 'cd "$ROOT_DIR" && bash scripts/check-standard-drift.sh'
expect_zero 'E2 四路径存在' 'test -f "$AGENT_DIR/AGENTS.md" && test -d "$AGENT_DIR/docs/agents" && test -f "$AGENT_DIR/docs/principles/red-lines.md" && test -d "$AGENT_DIR/agents"'
expect_zero 'E5 drift-check 两处声明' 'cd "$ROOT_DIR" && test "$(grep -c "drift-check" AGENTS.md)" -ge 1 && test "$(grep -c "drift-check" docs/README.md)" -ge 1'
expect_zero 'E7-1 gate.sh standard' 'cd "$ROOT_DIR" && bash scripts/gate.sh standard'
expect_zero 'E8(a) 映射左列源文件齐' 'cd "$ROOT_DIR" && test "$(grep -v "^#" scripts/standard-map.txt | grep . | cut -f1 | while read f; do test -f "$f" || echo MISSING; done | wc -l | tr -d "[:space:]")" -eq 0'
expect_zero 'E8(b) 计数+逐对一致' 'cd "$ROOT_DIR" && n=$(grep -c "\.pi/agents" scripts/standard-map.txt) && m=$(ls .pi/agents/*.md | wc -l | tr -d "[:space:]") && test "$n" -ge 1 && test "$m" -eq "$n" && for f in .pi/agents/*.md; do cmp -s "$f" "$AGENT_DIR/agents/$(basename $f)" || exit 1; done'
expect_zero 'E9 机制去重' 'cd "$ROOT_DIR" && c=0 && for f in install-global-workflow.sh sync-standard.sh; do test -f "scripts/$f" && c=$((c+1)); done && test "$c" -le 1'
expect_zero 'E10 去项目化（命中 0）' 'test "$(grep -rnE "soxbot-core|git@github.com:soxbot|soxbot -p" "$AGENT_DIR/AGENTS.md" "$AGENT_DIR/docs" "$AGENT_DIR/agents" | wc -l | tr -d "[:space:]")" -eq 0'
expect_zero 'E11 承载表逐行绑定' 'cd "$ROOT_DIR" && for id in A1 A2 A3 A4 A5 A6 B1 B2 B3 B4 B5 B6 B7 C1; do line=$(grep -E "^\| *$id *\|" docs/tasks/issue-14.md) || exit 1; grep -qE "TC-14-[0-9]+" <<<"$line" || exit 1; grep -qE "已实现|已验收|豁免" <<<"$line" || exit 1; ! grep -qE "待填|待办" <<<"$line" || exit 1; done'
expect_zero 'E12 仓库 AGENTS.md 去重' 'cd "$ROOT_DIR" && test "$(grep -cE "^\| R[0-9]" AGENTS.md)" -eq 0 && test "$(grep -cE "^\| S[0-9]" AGENTS.md)" -eq 0 && for h in "会话模式" "Git 身份与远端" "铁律" "版本号" "workflow.md"; do grep -q "$h" AGENTS.md || exit 1; done'

# --------------------------------------------------------------- 步骤 2 正例
printf '\n[2] 正例（会话类）\n'
if [ "$RUN_SESSIONS" = 1 ]; then
  run_session_ac 'E3 全局红线编号传递' 'cd "$ROOT_DIR" && nums=$(grep -oE "R[0-9]+" "$AGENT_DIR/AGENTS.md" | sort -u) && out=$(bash scripts/run-with-timeout.sh 150 pi -p --tools read,grep,find,ls "列出你必须遵守的红线编号，每行一个" 2>&1) && for n in $nums; do grep -qw "$n" <<<"$out" || exit 1; done'
  run_session_ac 'E4 角色全局可用' 'cd "$ROOT_DIR" && out=$(bash scripts/run-with-timeout.sh 150 pi -p --tools subagent,read "用 subagent 工具执行 action=list，然后把每个 agent 名单独列一行，不要其他文字" 2>&1) && for a in issue-reviewer test-acceptor pr-reviewer coder; do grep -qx "$a" <<<"$out" || exit 1; done'
else
  skip 'E3 全局红线编号传递' '--no-sessions'
  skip 'E4 角色全局可用' '--no-sessions'
fi

# E6 单独门控：`--with-e6` 可**不经会话**只验证 E6 判定逻辑（供防恒真的对抗测试使用）
if [ "$RUN_SESSIONS" = 1 ] || [ "$WITH_E6" = 1 ]; then
  # 严格性（S7 T1f + 二轮 N1/N2 修复）：① 驱动退出码 0；② SUMMARY 行**恰有 1 行**且**整行严格匹配**
  #   `^ISSUE13 ACS SUMMARY +passed=N failed=N skipped=N$`（两端锚定、字段唯一 → 封死「同行多
  #   failed= 字段」与「多行 SUMMARY 取最后一行」两类残余绕过）；③ 仅在严格匹配后取出 failed；
  #   ④ AC-E6 引用的 AC-D1/AC-D4a/AC-D4b 逐条有 [PASS] 且无 [FAIL]。缺一即 FAIL。
  # ——旧写法（① 只看「有 SUMMARY 行」；② 贪婪 sed 取行内最后一个 failed=）均已实证假 PASS。
  E6_LOG="$(mktemp "${TMPDIR:-/tmp}/epic7-e6-issue13.XXXXXX")"
  if [ ! -f "$ROOT_DIR/scripts/run-issue13-acs.sh" ]; then
    bad 'E6 前置：#13 驱动脚本缺失'
  else
    __e6rc=0
    (cd "$ROOT_DIR" && bash scripts/run-issue13-acs.sh) >"$E6_LOG" 2>&1 || __e6rc=$?
    __e6cnt="$(grep -c '^ISSUE13 ACS SUMMARY' "$E6_LOG" 2>/dev/null || true)"
    __e6line="$(grep '^ISSUE13 ACS SUMMARY' "$E6_LOG" 2>/dev/null | head -n 1)"
    __e6n=""
    if [ "${__e6cnt:-0}" = "1" ] &&
      printf '%s\n' "$__e6line" | grep -qE '^ISSUE13 ACS SUMMARY[[:space:]]+passed=[0-9]+ failed=[0-9]+ skipped=[0-9]+[[:space:]]*$'; then
      __e6n="$(printf '%s\n' "$__e6line" | sed -n 's/.* failed=\([0-9][0-9]*\) skipped=.*/\1/p')"
    fi
    __e6ok=1
    [ "$__e6rc" -eq 0 ] || __e6ok=0
    [ "${__e6n:-x}" = "0" ] || __e6ok=0
    # 右边界（三轮 R3-1）：`^\[PASS\] AC-D1` 不带边界会被 `[PASS] AC-D10` **前缀命中**
    # （与 N1/N2 同类：判定被非预期行满足）。故要求标签后跟**空格或行尾**。
    # FAIL 侧更宽（四轮 T6）：任何**非字母数字**字符均视为标签后的合法定界，
    # 以免 `[FAIL] AC-D1:某异常` 之类的变体绕过纵深防御。
    for __a in 'AC-D1' 'AC-D4a' 'AC-D4b'; do
      grep -qE "^\[PASS\] ${__a}( |$)" "$E6_LOG" || __e6ok=0
      if grep -qE "^\[FAIL\] ${__a}([^A-Za-z0-9]|$)" "$E6_LOG"; then __e6ok=0; fi
    done
    if [ "$__e6ok" -eq 1 ]; then
      rm -f "$E6_LOG" # 三轮 R3-2：通过则不留日志；失败保留作证据（下方 bad 会给出路径）
      ok 'E6 引用 #13（SUMMARY 严格唯一且 failed=0；AC-D1/AC-D4a/AC-D4b 逐条 PASS）'
    else
      bad "E6 引用 #13（rc=${__e6rc}；SUMMARY 行数=${__e6cnt:-0}；解析 failed=${__e6n:-无/格式不符}；三 AC 逐条 PASS 未全满足；日志 ${E6_LOG}）"
    fi
  fi
else
  skip 'E6 引用 #13' '未启用会话且未给 --with-e6'
fi

# --------------------------------------------------------- 步骤 3 篡改负例
printf '\n[3] 篡改负例（写全局副本）\n'
if [ "$WRITE_REAL" = 1 ]; then
  printf '\n<!-- tamper: %s -->\n' "$$" >>"$AGENT_DIR/docs/agents/templates/workflow.md"
  printf '\nsoxbot-core\n' >>"$AGENT_DIR/AGENTS.md"
  TAMPERED=1
  # E7-2：篡改副本后 gate 必须非零，**且失败原因必须是判据被违反**（S7 T1e 修复）。
  # 三重顺序判定：① 漂移判据本身确实被违反；② gate.sh 可执行（排除 rc 126/127）；
  # ③ gate.sh 非零退出。任一不成立均为 FAIL（而非「因错误的原因通过」）。
  __d=0
  __g=0
  (cd "$ROOT_DIR" && bash scripts/check-standard-drift.sh) >/dev/null 2>&1 || __d=$?
  if [ "$__d" -eq 0 ]; then
    bad 'E7-2 前置：篡改后漂移判据仍为 0（判据恒真或篡改未生效）'
  elif [ ! -x "$ROOT_DIR/scripts/gate.sh" ]; then
    bad 'E7-2 gate.sh 不可执行（rc 将因命令不可用而非零 → 负例因错误的原因通过）'
  else
    (cd "$ROOT_DIR" && bash scripts/gate.sh standard) >/dev/null 2>&1 || __g=$?
    if [ "$__g" -eq 0 ]; then
      bad 'E7-2 gate.sh standard 未检出篡改（负例恒真）'
    elif [ "$__g" -eq 126 ] || [ "$__g" -eq 127 ]; then
      bad "E7-2 gate.sh rc=${__g}（命令不可用）"
    else ok "E7-2 篡改副本后 gate 非零（rc=${__g}，且漂移判据确实被违反）"; fi
  fi
  expect_count 'E10-2 篡改后命中 ≥1' 'grep -rnE "soxbot-core|git@github.com:soxbot|soxbot -p" "$AGENT_DIR/AGENTS.md" "$AGENT_DIR/docs" "$AGENT_DIR/agents" | wc -l | tr -d "[:space:]"' 1
else
  skip 'E7-2 篡改副本后 gate 非零' '未给 --write-real-home'
  skip 'E10-2 篡改后命中 ≥1' '未给 --write-real-home'
fi

# --------------------------------------------------------- 步骤 4 resync 复位
printf '\n[4] resync 复位\n'
if [ "$WRITE_REAL" = 1 ]; then
  if bash "$ROOT_DIR/scripts/sync-standard.sh" >/dev/null 2>&1; then
    ok 'E4-复位 同步成功'
    TAMPERED=0
  else bad 'E4-复位 同步成功'; fi
  expect_zero 'E4-复位 漂移归零' 'cd "$ROOT_DIR" && bash scripts/check-standard-drift.sh'
else
  skip 'E4-复位' '未给 --write-real-home'
fi

# ------------------------------------------------------- 步骤 5 E11-2 负例
printf '\n[5] E11-2（独立 worktree 篡改仓库承载表）\n'
WT="$(mktemp -d)"
rmdir "$WT" 2>/dev/null || true
if git -C "$ROOT_DIR" worktree add -q --detach "$WT" HEAD 2>/dev/null; then
  if grep -qE '^\| *A1 *\|' "$WT/docs/tasks/issue-14.md"; then
    grep -vE '^\| *A1 *\|' "$WT/docs/tasks/issue-14.md" >"$WT/docs/tasks/issue-14.md.tmp" &&
      mv "$WT/docs/tasks/issue-14.md.tmp" "$WT/docs/tasks/issue-14.md"
    expect_nonzero 'E11-2 删去承载行后非零' "cd $WT && for id in A1 A2 A3 A4 A5 A6 B1 B2 B3 B4 B5 B6 B7 C1; do line=\$(grep -E \"^\\| *\$id *\\|\" docs/tasks/issue-14.md) || exit 1; grep -qE 'TC-14-[0-9]+' <<<\"\$line\" || exit 1; grep -qE '已实现|已验收|豁免' <<<\"\$line\" || exit 1; ! grep -qE '待填|待办' <<<\"\$line\" || exit 1; done"
  else
    bad 'E11-2 前置：worktree 内找不到 A1 承载行'
  fi
  git -C "$ROOT_DIR" worktree remove --force "$WT" >/dev/null 2>&1 || rm -rf "$WT"
else
  bad 'E11-2 前置：无法创建 worktree'
fi
rm -rf "$WT" 2>/dev/null || true

# ------------------------------------------------------- 步骤 6 复跑终态
printf '\n[6] 复跑终态\n'
expect_zero 'E1 漂移检查为零（复跑）' 'cd "$ROOT_DIR" && bash scripts/check-standard-drift.sh'
expect_zero 'E2 四路径存在（复跑）' 'test -f "$AGENT_DIR/AGENTS.md" && test -d "$AGENT_DIR/docs/agents" && test -f "$AGENT_DIR/docs/principles/red-lines.md" && test -d "$AGENT_DIR/agents"'
expect_zero 'E11 承载表（复跑）' 'cd "$ROOT_DIR" && for id in A1 A2 A3 A4 A5 A6 B1 B2 B3 B4 B5 B6 B7 C1; do line=$(grep -E "^\| *$id *\|" docs/tasks/issue-14.md) || exit 1; grep -qE "TC-14-[0-9]+" <<<"$line" || exit 1; grep -qE "已实现|已验收|豁免" <<<"$line" || exit 1; ! grep -qE "待填|待办" <<<"$line" || exit 1; done'
expect_zero 'E12 仓库 AGENTS.md（复跑）' 'cd "$ROOT_DIR" && test "$(grep -cE "^\| R[0-9]" AGENTS.md)" -eq 0 && test "$(grep -cE "^\| S[0-9]" AGENTS.md)" -eq 0 && for h in "会话模式" "Git 身份与远端" "铁律" "版本号" "workflow.md"; do grep -q "$h" AGENTS.md || exit 1; done'

# ------------------------------------------------------------------ 汇总
printf '\nEPIC7 ACS SUMMARY  passed=%s failed=%s skipped=%s\n' "$PASS" "$FAIL" "$SKIP"
if [ "$FAIL" -gt 0 ]; then
  printf '失败项：'
  i=0
  while [ "$i" -lt "${#FAILED_NAMES[@]}" ]; do
    printf '%s ' "${FAILED_NAMES[$i]}"
    i=$((i + 1))
  done
  printf '\n'
  exit 1
fi
exit 0
