#!/usr/bin/env bash
# ============================================================================
# negative-tests.sh —— Issue #4 §5 的**负向用例** + 回归用例（可复跑）
#
#   TC-AC2-2  注入 core → shell-tui 违规依赖 → check-deps.sh 必须非零且指出违规边
#   TC-AC2-3（补充·正向）  注入**外部依赖**（serde）→ check-deps.sh 必须 exit=0（不误报）
#                          ▶ 回归用例：S6 验收发现「把外部依赖当内部依赖断言」的缺陷
#   TC-AC2-4（补充·防假阴）外部依赖必须**被看见**（解析到的依赖计数 +1）而**不参与**
#                          方向断言（内部边数不变）——防「静默忽略未知依赖」的假阴
#   TC-AC2-5（补充·fail-closed）`path` 依赖但不属 workspace 成员 → 判为「未分类」且非零
#   TC-AC2-6（补充·组合）  外部依赖 + 内部违规同时存在 → **只报内部违规**（外部不污染）
#   TC-AC3-2  注入「必通过桩」（**基线机械选定的**未实现门禁的判据探测 + 执行体恒真）
#             → 汇总计数必须变为 passed+1 / not_implemented-1（证明三态计数真实工作，
#             不是"恒非零哑巴"）。★**可注入面 = 合成 NI 门禁**（Issue #87 TW-1 T5）：
#             T13 conformance 目录式迁移后基线已无 not_implemented 门禁 ⇒ 先向临时
#             worktree 的 gate.sh 注入合成 NI 门禁 synth-ni（GATES_ALL 声明 + 分期计数
#             配套 +1，但其判据文件不存在 ⇒ NOT IMPLEMENTED，精确复刻「门禁声明了但
#             判据缺失/被移除」的分期事故），再从基线输出机械提取 NI 集合首项打桩；
#             若该集合为空 ⇒ 判 FAIL 并要求随分期重新设计（**不得**把期望改成"今天
#             观测到的值"充数）。
#   TC-AC3-2-S1（补充）  仅 probe 恒真 + **执行体真实失败** ⇒ 必须计为 `failed`
#             （与 not_implemented 区分）。T0a 期靠"conformance 用例文件不存在 ⇒ run
#             必然失败"成立；T1 交付后该前提消失 ⇒ 改为**注入一个必定失败的
#             conformance 用例**重建前提（期望值 `0/1/0` 因此**保持不变**，不是把
#             期望改成观测值）。
#   TC-T1-17  conformance 门禁负例（Issue #67 / AC-7）：注入必定失败的 conformance
#             用例 ⇒ `gate.sh conformance` 必须 rc≠0 且摘要含 `failed=1`；恢复（逐字
#             sha256 核对）后必须 rc=0 ⇒ 证明新门禁**非恒真**。
#   TC-AC3-3  人为令 cargo test 失败 → `gate.sh unit` 必须计为 failed（与
#             not_implemented 区分）
#   TC-AC3-4（补充）ci-check 的 allow 配对判定**只认真属性行**：同一文件、同一
#             字符串，三组前缀形态必须可分 —— (i) 真属性行且无 TODO ⇒ rc≠0；
#             (ii) 仅注释提及且无 TODO ⇒ rc=0（本次假阳的回归锁）；
#             (iii) 真属性行 + TODO ⇒ rc=0。对应真源修法：`gate.sh::run_ci_check`
#             的属性侧锚定为 `^[[:space:]]*#!\[allow\(dead_code\)\]`（TODO 侧保持
#             子串 —— `TODO(remove-allow)` 本身就是注释约定，锚定会漏检）。
#
# 全部在**临时 git worktree** 中执行（不污染工作区）；结束断言原工作区
# `git status --porcelain` 为空。
#
# 前置：当前工作区必须已提交（干净）——worktree 从 HEAD 建立，未提交改动不会进入。
#
# 副作用：仅在 mktemp 临时目录 + 临时 worktree 内写入；退出时清理临时目录。
#   ★ 例外：**编译缓存跨运行保留**（见下方「编译缓存」段）——只有 target/neg-cache/ 下的
#     缓存 worktree 与 CARGO_TARGET_DIR 目录会留下来（都在 .gitignore 的 target/ 内）。
#     `SOXBOT_NEG_NO_CACHE=1` ⇒ 回到「每次全新 mktemp 目录 + 结束后删光」的旧形态。
#
# ★★ 路径约定（改本脚本前必读）——夹具路径一律从 map **机械派生** ★★
#   （Issue #87 TW-1 T1 修订；#72 方案 a：安装布局与真源**同深度**——`templates/` 段在**两侧**都保留，
#    `AGENTS.global.md → AGENTS.md`、`.pi/agents/* → agents/*` 等例外逐字随表。）
#   ⇒ 夹具埋障/装配点**禁止硬编码**全局侧路径，一律经下方 `map_dst`/`map_src` 从
#     `scripts/standard-map.txt` 右/左列派生 ⇒ 布局再变时夹具随 map 自动跟随，
#     消除 Issue #87 族(a) 的结构性根因（12 条夹具沉在 #72 之前的旧布局路径上静默失效）。
#   ⚠️ 本文件曾被一次盲目替换（a3d08c6）按“仓库侧”规则整片改过，导致 13 个用例
#      在**不存在的路径**上做装配（如 ln/mkdir 静默失败）而假绿/假红 —— Issue #71；
#      Issue #87 族(a) 以同型机制复发（#72 改布局后夹具未跟 map）。故立规如上，
#      且改本文件时仍**不要**对 `docs/agents/` 做全局替换。
# bash 兼容性：只用 bash 3.2 可用特性。
# ============================================================================
set -u -o pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

PASS=0
FAIL=0
SKIPPED=0
NA=0
FAILED_CASES=""

ok() {
  PASS=$((PASS + 1))
  printf '[PASS] %s\n' "$1"
}

ko() {
  FAIL=$((FAIL + 1))
  FAILED_CASES="${FAILED_CASES} $1"
  printf '[FAIL] %s\n' "$1"
}

# TT-3：**每处跳过必须打印原因并计入 SKIPPED**（消除静默降级；AC-2/AC-3）
#   行格式保持 `        · <用例> 跳过（<原因>）` —— 与 testing-gates.md 的跳过行正则
#   `^[[:space:]]*· .*跳过` 及 AC-2 的跳过行计数口径一致。
skipped() { # $1=用例编号/说明 $2=原因（可诊断信息，如 rc 与 stderr 首行）
  SKIPPED=$((SKIPPED + 1))
  printf '        · %s 跳过（%s）\n' "$1" "$2"
}

# ★开源检出守卫（open-source guard）：真源在内部流程文档（docs/agents/**、docs/tasks/**、
#   .pi/agents/*）里的 TC 组，在**真源不在检出中**时判据不适用 —— 计入 NA（not applicable），
#   打印原因、显式可见，**不计入 passed 也不计入 failed/skipped**（不静默降级、不读作通过）。
na() { # $1=用例组说明 $2=原因
  NA=$((NA + 1))
  printf '        · %s 不适用（%s）\n' "$1" "$2"
}

# ★判据必须看 **HEAD**（不是磁盘）：本脚本的全部用例都跑在 `git worktree add --detach HEAD`
#   出来的临时树里，那棵树只含 HEAD 的内容。本地磁盘即使留着未跟踪的 docs/agents/**，
#   worktree 里也没有 ⇒ 按磁盘判定会让开源检出照样跑出一堆与真源缺席相关的红。
INTERNAL_DOCS_PRESENT=0
if git -C "${ROOT_DIR}" cat-file -e "HEAD:docs/agents/AGENTS.global.md" 2>/dev/null; then
  INTERNAL_DOCS_PRESENT=1
fi

assert_eq() { # $1=期望 $2=实际 $3=用例说明
  if [ "$1" = "$2" ]; then
    printf '        · %s = %s ✓\n' "$3" "$2"
  else
    ko "$CASE 断言失败：$3 期望 [$1] 实际 [$2]"
  fi
  return 0
}

assert_summary() { # $1=输出 $2=期望 passed $3=期望 failed $4=期望 not_implemented
  assert_eq "$2" "$(summary_count "$1" passed)" "passed"
  assert_eq "$3" "$(summary_count "$1" failed)" "failed"
  assert_eq "$4" "$(summary_count "$1" not_implemented)" "not_implemented"
}

summary_count() { # $1=输出 $2=计数名
  printf '%s\n' "$1" | grep '^GATE SUMMARY' | tail -n 1 | sed -n "s/.*$2=\([0-9][0-9]*\).*/\1/p"
}

# ── ★基线计数（**从仓库推导，不写死**）：`check-no-global-writes.sh` 的 checked 口径
#    （该脚本 :61 写死）＝ 扫描面 `scripts/**/*.sh` 文件数 − 自身排除数（恰为 1）。
#    动机（Issue #67 的 S6/S7 教训）：**写死数字**会在「scripts/ 下增删 .sh」时**必然失效**
#    —— 本 Issue 已因此踩过两次：① 门禁分期计数（TC-AC3-2，TT-5 修）；② 脚本计数（TC-I-1/TC-I-2/TC-64-1/TC-64-9）。
BASELINE_NW_FILES="$(LC_ALL=C find "${ROOT_DIR}/scripts" -type f -name '*.sh' 2>/dev/null | LC_ALL=C wc -l | tr -d ' ')"
BASELINE_CHECKED="$((BASELINE_NW_FILES - 1))"

deps_count() { # $1=check-deps.sh 输出 → 解析到的依赖总数（含外部依赖）
  printf '%s\n' "$1" | sed -n 's/.*dependencies=\([0-9][0-9]*\).*/\1/p' | tail -n 1
}

internal_edges_count() { # $1=check-deps.sh 输出 → 内部边数
  printf '%s\n' "$1" | sed -n 's/.*内部边=\([0-9][0-9]*\).*/\1/p' | tail -n 1
}

# ------------------------------------------------------------------ 前置检查
if [ -n "$(git -C "$ROOT_DIR" status --porcelain)" ]; then
  printf 'negative-tests: ERROR 工作区不干净 → 先提交（worktree 从 HEAD 建立，未提交改动不会进入）\n'
  git -C "$ROOT_DIR" status --porcelain
  exit 2
fi

TMP_BASE="$(mktemp -d "${TMPDIR:-/tmp}/soxbot-negatives.XXXXXX")" || exit 2

# ---------------------------------------------------------------- 编译缓存
# 【为什么】每次运行都从全新 mktemp 目录编译 ⇒ 每轮全量冷编译（实测一次发布门的
#   NEGATIVE 步骤 ~330s，其中编译占大头；同一套 unit/coverage 在 BEFORE/AFTER 各跑
#   一次，等于把同一份冷编译付三遍）。改为固定缓存目录（都在 .gitignore 的 target/
#   内，不污染工作区），跨运行保留 worktree 与 CARGO_TARGET_DIR。
#
# 【为什么 WT 与 NEG_TARGET 必须**同时**固定】cargo 的增量指纹**不认包路径**：实测
#   两个不同路径、同名同版本的包共用一个 CARGO_TARGET_DIR 时会互相复用产物
#   （w1 应输出 1，实际输出 2）。若只固定 target 而 WT 仍是随机路径，新 WT 会复用到
#   上一轮同名 crate 的旧产物 ⇒ 判据静默失真（比慢更糟）。
# 【为什么 WT 必须**跨运行保留**】`git worktree add` 写出的文件 mtime 全为「现在」
#   ⇒ 比缓存产物新 ⇒ cargo 判定全部重编，缓存白留。因此复用已存在的 WT（只做
#   checkout -f 到新 HEAD），不删除不重建。
# 【判据不变】本段只换「在哪编译/在哪检出」，不删用例、不改任何断言。
# 【逃生】SOXBOT_NEG_NO_CACHE=1 ⇒ 回到旧形态（mktemp 全新目录、结束删光、每次冷编译）。
NEG_CACHE_DIR="${ROOT_DIR}/target/neg-cache"
if [ -n "${SOXBOT_NEG_NO_CACHE:-}" ]; then
  WT="${TMP_BASE}/wt"
  NEG_TARGET="${TMP_BASE}/target"
  NEG_CACHE_ACTIVE=0
else
  WT="${NEG_CACHE_DIR}/wt"
  NEG_TARGET="${NEG_CACHE_DIR}/target"
  NEG_CACHE_ACTIVE=1
  mkdir -p "$NEG_CACHE_DIR" || exit 2
fi

# ---------------------------------------------------------------- 失败现场留痕
# 【为什么】本脚本曾经「失败但无料可查」：`TC-AC3-2 M2 复用未生效` 那次 91/1（以及
#   `unit` 偶发 FAIL）事后只剩一行用例名，没有任何日志。三处堵点：① `trap cleanup` 的
#   `rm -rf "$TMP_BASE"` 把 tc-ac3-2-before/after.log 一起删掉；② `$WT/target/gate-logs/`
#   会被下一轮门禁（AFTER 或下一次运行）覆盖 ⇒ BEFORE 那次的 coverage-run.log 到诊断
#   时已不存在；③ FAILED_CASES 只有用例名，不含日志。
# 【做法】失败（FAIL != 0）时把 TMP_BASE 整个拷到 target/neg-failures/<RUN_ID>/（在
#   .gitignore 的 target/ 内，不污染工作区、不影响「工作区仍无改动」类断言）；成功照旧
#   删光。另有用例内的 `snapshot_forensics` 在**日志还存在的那一刻**把 gate-logs 快照
#   进 TMP_BASE/forensics/<tag>/，避免被 AFTER 覆盖。
NEG_FAILURE_DIR="${ROOT_DIR}/target/neg-failures"
RUN_ID="$(date +%Y%m%d-%H%M%S)-$$"
# 失败现场**有界保留**（ADR-217）：此前只写不删，实测攒到 13 份 / 26M。
# 保留最近 N 份（默认 5），更老的删掉 —— 现场的价值在「最近那次」，旧的可弃。
NEG_KEEP_FAILURES="${NEG_KEEP_FAILURES:-5}"

# 裁剪 neg-failures：按 mtime 倒序保留前 N 个，其余 rm -rf。失败时也调用（先拷贝再裁剪，
# 保证刚生成的那份一定在 N 个之内）。
prune_failures() {
  [ -d "${NEG_FAILURE_DIR}" ] || return 0
  local n=0
  # 目录名形如 YYYYMMDD-HHMMSS-pid ⇒ 字典序即时间序；用 ls -1r 倒序。
  while IFS= read -r d; do
    [ -n "${d}" ] || continue
    n=$((n + 1))
    if [ "${n}" -gt "${NEG_KEEP_FAILURES}" ]; then
      rm -rf "${NEG_FAILURE_DIR}/${d}" 2>/dev/null || true
    fi
  done <<EOF
$(ls -1 "${NEG_FAILURE_DIR}" 2>/dev/null | sort -r)
EOF
  return 0
}

cleanup() {
  if [ "${FAIL:-0}" -ne 0 ]; then
    _fdst="${NEG_FAILURE_DIR}/${RUN_ID}"
    mkdir -p "$_fdst" 2>/dev/null || true
    cp -R "${TMP_BASE}/." "$_fdst/" 2>/dev/null || true
    {
      printf 'RUN_ID=%s\n' "$RUN_ID"
      printf 'HEAD=%s\n' "$(git -C "$ROOT_DIR" rev-parse HEAD 2>/dev/null)"
      printf 'NEG_CACHE_ACTIVE=%s\n' "${NEG_CACHE_ACTIVE:-0}"
      printf 'WT=%s\n' "$WT"
      printf 'NEG_TARGET=%s\n' "$NEG_TARGET"
      printf 'FAILED_CASES=%s\n' "${FAILED_CASES}"
    } >"$_fdst/forensics-summary.txt" 2>/dev/null || true
    # ★必须走 stderr：SUMMARY 是最后一行 stdout（AC-17-3 的 tail -1 契约），cleanup 在
    #   EXIT 时跑，往 stdout 写会破坏该契约。
    printf 'negative-tests: 失败现场已保留（含 before/after 快照与 gate-logs）→ %s\n' "$_fdst" >&2
    prune_failures
  fi
  if [ "${NEG_CACHE_ACTIVE:-0}" = "1" ]; then
    # 缓存保留：只 unregister 失败残留不删目录（目录留着供下次增量）。
    :
  else
    git -C "$ROOT_DIR" worktree remove --force "$WT" >/dev/null 2>&1 || true
    git -C "$ROOT_DIR" worktree prune >/dev/null 2>&1 || true
  fi
  rm -rf "$TMP_BASE"
}
trap cleanup EXIT

# 复用已存在的缓存 worktree（不重建、不刷新 mtime）；否则新建。
#
# ★★ 基点必须是**根仓的 HEAD**，不是 `HEAD`（评审 F-1，实测）：
#   `git -C "$WT" ... HEAD` 里的 `HEAD` 解析到**子 worktree 自己**的 detached HEAD
#   （不是 $ROOT_DIR 的）⇒ 复用分支会停在「首次建缓存那次」的旧提交上，缓存开启时
#   跑的其实是旧源码树。隔离实验：root c1→c2→c3、WT 停 c1，跑该命令后 WT 仍 c1。
#   故显式取 `$(git -C "$ROOT_DIR" rev-parse HEAD)`，并在复用后断言两者相等。
ROOT_HEAD="$(git -C "$ROOT_DIR" rev-parse HEAD)"
if [ "${NEG_CACHE_ACTIVE:-0}" = "1" ] && [ -e "${WT}/.git" ]; then
  if ! git -C "$WT" checkout --detach --force "${ROOT_HEAD}" >/dev/null 2>&1; then
    # 缓存 worktree 已损坏 ⇒ 丢弃重建（宁可冷编译一次，不要半坏缓存）。
    git -C "$ROOT_DIR" worktree remove --force "$WT" >/dev/null 2>&1 || true
    git -C "$ROOT_DIR" worktree prune >/dev/null 2>&1 || true
    git -C "$ROOT_DIR" worktree add --detach "$WT" HEAD >/dev/null 2>&1 || {
      printf 'negative-tests: ERROR 无法创建缓存 git worktree（%s）\n' "$WT"
      exit 2
    }
  fi
else
  if ! git -C "$ROOT_DIR" worktree add --detach "$WT" "${ROOT_HEAD}" >/dev/null 2>&1; then
    printf 'negative-tests: ERROR 无法创建临时 git worktree（%s）\n' "$WT"
    exit 2
  fi
fi
# ★断言 WT 的 HEAD 就是根仓的 HEAD（评审 F-1 的判据：同一输入两处答案必须相等）。
#   不复用旧树、不静默跑旧源码 —— 不相等即 fail-closed（exit 2，不是继续跑）。
WT_HEAD="$(git -C "$WT" rev-parse HEAD 2>/dev/null || printf '')"
if [ "${WT_HEAD}" != "${ROOT_HEAD}" ]; then
  printf 'negative-tests: ERROR 缓存 worktree 未推进到当前 HEAD（WT=%s，root=%s）\n' \
    "${WT_HEAD:-?}" "${ROOT_HEAD}"
  exit 2
fi
printf 'negative-tests: worktree = %s（HEAD=%s，编译缓存=%s）\n' \
  "$WT" "$(git -C "$ROOT_DIR" rev-parse --short HEAD)" \
  "$([ "${NEG_CACHE_ACTIVE:-0}" = "1" ] && printf 'on' || printf 'off')"

# ★ profraw 清理（只有缓存开启时才需要，但做了无害）：
#   gate.sh 的 profraw 清理用的是**相对路径** `target/llvm-cov-target`（相对 WT）；
#   而本脚本设了 CARGO_TARGET_DIR ⇒ cargo-llvm-cov 实际把 profraw 写在
#   `$NEG_TARGET/llvm-cov-target/`。缓存保留后两处都会跨运行累积 —— 未清理的累积
#   profraw 会让测量被历史运行污染（#169 T5-C：591 个旧 profraw 曾把覆盖率压到
#   88.96% 假值）。故**在每次运行开头**把两处的 profraw/profdata 都删干净。
#   ★评审 F-5：这里原先 `2>/dev/null || true` 把「路径不存在（find rc=1）」也吞了
#   （首轮两目录都不存在 ⇒ 静默不清理，与 gate.sh 的 fail-closed 不同口径；实测曾残留
#   95 个 profraw）。改为先 `mkdir -p` 再 `find`，并**不吞失败**（删不掉即 fail-closed）。
for d in "${NEG_TARGET}/llvm-cov-target" "${WT}/target/llvm-cov-target"; do
  mkdir -p "$d" || {
    printf 'negative-tests: ERROR 无法创建 profraw 清理目录（%s）\n' "$d"
    exit 2
  }
  if ! find "$d" -maxdepth 1 \( -name '*.profraw' -o -name '*.profdata' \) -delete 2>/dev/null; then
    printf 'negative-tests: ERROR profraw 清理失败（%s）\n' "$d"
    exit 2
  fi
done

reset_worktree() {
  git -C "$WT" checkout -- . >/dev/null 2>&1 || true
  git -C "$WT" clean -fd >/dev/null 2>&1 || true
}

# ★失败现场快照：`$WT/target/gate-logs/` 会被**下一轮**门禁覆盖（TC-AC3-2 的 AFTER 会盖掉
#   BEFORE 的 coverage-run.log），所以必须在「日志还在的那一刻」拷进 TMP_BASE/forensics/。
#   失败时 cleanup 会把整个 TMP_BASE 拷到 target/neg-failures/<RUN_ID>/ 留档。
snapshot_forensics() { # $1=tag（如 before / after）
  local dst="${TMP_BASE}/forensics/$1"
  mkdir -p "$dst" 2>/dev/null || true
  [ -d "${WT}/target/gate-logs" ] && cp -R "${WT}/target/gate-logs/." "$dst/" 2>/dev/null
  for f in coverage.src.sha coverage.json coverage-json.log; do
    [ -s "${WT}/target/coverage/$f" ] && cp "${WT}/target/coverage/$f" "$dst/" 2>/dev/null
  done
  return 0
}

# ★缓存跨运行复用 ⇒ 上一次若在注入中途被中断，WT 里会留着补丁。开工先复位一次。
reset_worktree

# 把某个门禁的「判据探测」（可含「执行体」）替换为恒真桩（TC-AC3-2 / 补充用例）
# ★目标门禁由**调用方按基线机械选定**（见 TC-AC3-2），本函数**不写死** conformance。
# $1=gate.sh 路径 $2=门禁名（如 smoke / perf / e2e / conformance） $3=probe|probe+run
# 注意：awk 重定向会丢掉可执行位 → 必须显式补回，否则 gate.sh 退出码 126（假失败）
stub_gate() {
  local file="$1" gate="$2" mode="$3" fn
  fn="${gate//-/_}"
  awk -v fn="${fn}" -v mode="${mode}" '
    $0 == "probe_" fn "() {" {
      print "probe_" fn "() { printf \"STUB-PROBE: 恒真桩（TC-AC3-2: " fn "）\\n\"; return 0; }"
      skip = 1; next
    }
    mode == "probe+run" && $0 == "run_" fn "() {" {
      print "run_" fn "() { printf \"STUB-RUN: 恒真桩（TC-AC3-2: " fn "）\\n\"; return 0; }"
      skip = 1; next
    }
    skip == 1 && $0 == "}" { skip = 0; next }
    skip == 0 { print }
  ' "${file}" >"${file}.stub" || return 1
  chmod +x "${file}.stub"
  mv "${file}.stub" "${file}"
}

# 从 `gate.sh all` 输出**机械提取**集合（不目测）—— 供 TC-AC3-2 做「集合迁移」断言，
# 而不必把与分期绑定的计数值写死。返回空格分隔、已排序去重的门禁名（空集时为空串）。
# ★必须过滤出**门禁名形态**（`^[a-z][a-z0-9-]*$`）：`gate.sh all` 的输出里还混有
#   **子门禁/子扫描器**的 `[PASS]` 行（如 `locale-robust` 内部 `check-locale-robust.sh`
#   打印的 `[PASS] 负例非恒真：…` / `[PASS] 扫描器（AC-1）：…`，以及
#   `check-task-ledger.sh` 的 `[PASS] TC-Y-*`）⇒ 不过滤会把集合大小算多，
#   进而使「计数 == 集合大小」断言假红（已实测）。
ni_set() { # $1=gate.sh 输出 → `^NOT IMPLEMENTED: <gate>` 的门禁名
  printf '%s\n' "$1" | sed -n 's/^NOT IMPLEMENTED: \([^ ][^ ]*\).*/\1/p' | grep -E '^[a-z][a-z0-9-]*$' | sort -u | tr '\n' ' ' | sed -e 's/ *$//'
}
passed_set() { # $1=gate.sh 输出 → `^\[PASS\] <gate>` 的门禁名
  printf '%s\n' "$1" | sed -n 's/^\[PASS\] \([^ ][^ ]*\).*/\1/p' | grep -E '^[a-z][a-z0-9-]*$' | sort -u | tr '\n' ' ' | sed -e 's/ *$//'
}
set_size() { # $1=空格分隔集合 → 元素个数（空串 ⇒ 0）
  printf '%s\n' "$1" | wc -w | tr -d '[:space:]'
}

# ── TC-AC3-2 专用：向**临时 worktree** 的 gate.sh 注入「合成 NI 门禁」synth-ni ────
# （Issue #87 TW-1 T5 注入式重设计）T13 conformance 目录式迁移后，基线已无 not_implemented
# 门禁 ⇒ 原「取 NI 集合首项打桩」的注入面消失。本函数在 worktree 内重建可注入面——精确复刻
# 「门禁**声明了**但**判据缺失/被移除**」的真实分期事故形态：
#   ① GATES_ALL 追加 synth-ni（声明进集合）；② EXPECTED_GATE_COUNT 11→12（分期配套改动，
#     模拟合法分期提交；缺此步 run_all 会先撞「内部一致性 fail-closed」而污染 delta 场景）；
#   ③ 注入 probe_synth_ni/run_synth_ni：probe 探测**不存在的判据文件**
#     scripts/synth-gate-criteria.txt ⇒ NOT IMPLEMENTED（gate_criteria 落未登记 `*)` 分支，
#     打印「未登记的判据」）；run 在判据未满足时必须拒绝执行（与真实门禁三态语义一致，
#     恒真桩注入后才允许通过）。
# 三处改点全部自证生效（fail-closed）+ sha256 前后对照；恢复靠调用方 reset_worktree。
inject_synth_ni_gate() {
  local file="$1" snip before_sha after_sha decl gates probe_hits run_hits
  before_sha="$(shasum -a 256 "$file" | awk '{print $1}')"
  snip="${TMP_BASE}/synth-ni.snip"
  cat >"$snip" <<'SYNTH_NI_PROBES'
probe_synth_ni() {
  # 合成 NI 门禁（TC-AC3-2 注入，仅存在于临时 worktree）：GATES_ALL 声明了本门禁，
  # 但其判据（scripts/synth-gate-criteria.txt）不存在 ⇒ probe 失败 ⇒ NOT IMPLEMENTED。
  if [ -f "${ROOT_DIR}/scripts/synth-gate-criteria.txt" ]; then
    printf '合成门禁判据齐备（异常：临时 worktree 不应存在该文件）\n'
    return 0
  fi
  printf '合成门禁判据文件缺失：%s\n' "${ROOT_DIR}/scripts/synth-gate-criteria.txt"
  return 1
}

run_synth_ni() {
  # 判据未满足 ⇒ 不得执行（恒真桩注入后才允许通过 —— 与真实门禁的三态语义一致）
  printf '合成门禁执行体被调用（TC-AC3-2 场景下 probe 未通过时不应到达此处）\n'
  return 1
}

SYNTH_NI_PROBES
  awk -v snip="$snip" '
    !d1 && /^GATES_ALL=/ { sub(/mapping i18n"$/, "mapping i18n synth-ni\""); d1 = 1 }
    !d2 && /^EXPECTED_GATE_COUNT=11$/ { sub(/=11$/, "=12"); d2 = 1 }
    !d3 && /^execute_gate\(\) \{/ {
      while ((getline l < snip) > 0) print l
      close(snip)
      d3 = 1
    }
    { print }
    END { exit !(d1 && d2 && d3) }
  ' "$file" >"$file.new" || { rm -f "$file.new" "$snip"; printf 'ERROR: 合成 NI 门禁注入未命中全部三处改点 → fail-closed\n' >&2; return 1; }
  chmod +x "$file.new"
  mv "$file.new" "$file"
  rm -f "$snip"
  after_sha="$(shasum -a 256 "$file" | awk '{print $1}')"
  decl="$(LC_ALL=C sed -n 's/^EXPECTED_GATE_COUNT=\([0-9][0-9]*\).*/\1/p' "$file")"
  gates="$(LC_ALL=C sed -n 's/^GATES_ALL="\(.*\)"$/\1/p' "$file")"
  probe_hits="$(LC_ALL=C grep -c '^probe_synth_ni() {' "$file" || true)"
  run_hits="$(LC_ALL=C grep -c '^run_synth_ni() {' "$file" || true)"
  printf '        · 合成 NI 门禁注入 gate.sh：sha256 %s → %s（声明 + 分期配套 + 判据体三处改点）\n' "${before_sha:0:12}" "${after_sha:0:12}"
  printf '        · 自证：EXPECTED_GATE_COUNT=%s（期望 12）｜ GATES_ALL 尾项=%s（期望 synth-ni）｜ probe_synth_ni=%s 处 / run_synth_ni=%s 处（各期望 1）\n' \
    "$decl" "${gates##* }" "$probe_hits" "$run_hits"
  if [ "$decl" != "12" ] || [ "${gates##* }" != "synth-ni" ]; then
    printf 'ERROR: 合成 NI 门禁注入未生效（声明 / 分期配套改点漂移）→ fail-closed\n' >&2
    return 1
  fi
  # 判定行一条一 claim（--classify 可归类；复合 || 串会被判 UNCLASSIFIED，#87 TW-1 T4 口径）
  if [ "$probe_hits" -ne 1 ]; then
    printf 'ERROR: 合成 NI 门禁注入未生效（probe_synth_ni 判据体缺失）→ fail-closed\n' >&2
    return 1
  fi
  if [ "$run_hits" -ne 1 ]; then
    printf 'ERROR: 合成 NI 门禁注入未生效（run_synth_ni 判据体缺失）→ fail-closed\n' >&2
    return 1
  fi
  return 0
}

# ── 夹具路径解析函数（Issue #87 TW-1 T1；#72 方案 a 同深度双口径）─────────────
#   dst/src 均从 `scripts/standard-map.txt`（字面量 `src<TAB>dst`）**机械派生**，禁止硬编码：
#     map_dst <仓库侧 src>  → 全局侧 dst（右列；同深度 ⇒ templates/ 两侧一致，AGENTS.md 型例外随表）
#     map_src <全局侧 dst>  → 仓库侧 src（反查）
#   表中无此条目 ⇒ rc=1（fail-closed，拒绝伪造路径）。启动期正反例自证（#71 前科：
#   夹具在不存在的路径上装配 ⇒ 假绿/假红——故解析坏了**立即**失败，不留哑巴夹具）。
STD_MAP_TXT="${ROOT_DIR}/scripts/standard-map.txt"
map_dst() { # $1=仓库侧 src 相对路径 → 打印全局侧 dst
  local d
  d="$(awk -F'\t' -v s="$1" '$1 == s { print $2; exit }' "$STD_MAP_TXT")"
  [ -n "$d" ] || return 1
  printf '%s\n' "$d"
}
map_src() { # $1=全局侧 dst 相对路径 → 打印仓库侧 src
  local s
  s="$(awk -F'\t' -v d="$1" '$2 == d { print $1; exit }' "$STD_MAP_TXT")"
  [ -n "$s" ] || return 1
  printf '%s\n' "$s"
}
# 正例（同深度：templates/ 两侧一致）×2 + 反查正例 + 反例（未知 src 必须失败）
G_DST_WF="$(map_dst docs/agents/templates/workflow.md)" || {
  printf 'negative-tests: ERROR map_dst 正例（workflow）失败 → standard-map.txt 不可读或条目漂移\n' >&2
  exit 2
}
G_DST_ROLES="$(map_dst docs/agents/templates/roles.md)" || {
  printf 'negative-tests: ERROR map_dst 正例（roles）失败\n' >&2
  exit 2
}
[ "$(map_src "$G_DST_WF")" = "docs/agents/templates/workflow.md" ] || {
  printf 'negative-tests: ERROR map_src 反查失败\n' >&2
  exit 2
}
if map_dst docs/agents/__no_such_negtest__.md >/dev/null 2>&1; then
  printf 'negative-tests: ERROR map_dst 反例未失败（未知 src 被伪造成路径）\n' >&2
  exit 2
fi

# ---------- TC-AC3-2-S1 / TC-T1-17 共用：向**临时 worktree** 注入一个必定失败的
# conformance 用例（真实进入 `cargo test --workspace --test conformance` 的编译单元）。
# * 注入点 `crates/protocol/tests/conformance/c-1-*.rs` —— 被 `crates/protocol/tests/conformance.rs`
#   以 `#[path]` 真实 include ⇒ 新 `#[test]` 会被 libtest **收集并执行**（不是被忽略的裸文件）；
# * **不用** `#[ignore]` / 跳测：失败必须真实发生（`cargo test` rc≠0）；
# * 每次调用都打印「注入前 / 注入后」计数与注入体原文 ⇒ **自证注入真的生效**；
# * 恢复靠 `reset_worktree`（`git checkout -- .`）⇒ 调用方自行做 sha256 逐字核对。
CONF_INJECT_REL="crates/protocol/tests/conformance/c-1-version-match-handshake.rs"
CONF_INJECT_MARK="tc_t1_17_injected_failing_case"

inject_conformance_failure() {
  local target="${WT}/${CONF_INJECT_REL}" before_marks after_marks before_tests after_tests
  if [ ! -f "${target}" ]; then
    printf 'ERROR: 注入目标不存在（%s）→ fail-closed\n' "${CONF_INJECT_REL}"
    return 1
  fi
  before_marks="$(grep -c "${CONF_INJECT_MARK}" "${target}" || true)"
  before_tests="$(grep -cE '^[[:space:]]*#\[test\]' "${target}" || true)"
  printf '        · 注入前 %s：标记命中=%s（期望 0）｜#[test] 数=%s｜sha256=%s\n' \
    "${CONF_INJECT_REL}" "${before_marks}" "${before_tests}" "$(shasum -a 256 "${target}" | awk '{print $1}')"
  cat >>"${target}" <<'INJECT_T1_17'

#[test]
fn tc_t1_17_injected_failing_case() {
    panic!("TC-T1-17 注入的必定失败 conformance 用例（负例自证；仅存在于临时 worktree）");
}
INJECT_T1_17
  after_marks="$(grep -c "${CONF_INJECT_MARK}" "${target}" || true)"
  after_tests="$(grep -cE '^[[:space:]]*#\[test\]' "${target}" || true)"
  printf '        · 注入后 %s：标记命中=%s（期望 ≥1）｜#[test] 数=%s（期望 = 注入前 +1）｜sha256=%s\n' \
    "${CONF_INJECT_REL}" "${after_marks}" "${after_tests}" "$(shasum -a 256 "${target}" | awk '{print $1}')"
  printf '        · 注入体（尾 6 行原文）：\n'
  tail -n 6 "${target}" | sed -e 's/^/          /'
  if [ "${after_marks}" -lt 1 ] || [ "${after_tests}" -le "${before_tests}" ]; then
    printf 'ERROR: 注入未生效（标记命中=%s，#[test] 数 %s → %s）→ fail-closed\n' \
      "${after_marks}" "${before_tests}" "${after_tests}"
    return 1
  fi
  return 0
}

# ============================================================ TC-AC2-2（负向）
CASE="TC-AC2-2"
printf '\n===== %s：注入 core → shell-tui 违规依赖（临时 worktree）=====\n' "$CASE"
reset_worktree
printf '\nsoxbot-shell-tui = { path = "../shell-tui" }\n' >>"${WT}/crates/core/Cargo.toml"
if grep -q 'soxbot-shell-tui' "${WT}/crates/core/Cargo.toml"; then
  printf '        · 违规依赖已注入 crates/core/Cargo.toml ✓\n'
else
  ko "$CASE 注入失败（补丁未生效，后续断言不可信）"
fi
OUT_AC2="$(cd "$WT" && ./scripts/check-deps.sh 2>&1)"
RC_AC2=$?
printf '%s\n' "$OUT_AC2" | sed -e 's/^/        | /'
if [ "$RC_AC2" -ne 0 ]; then
  ok "$CASE check-deps.sh 返回非零（退出码 ${RC_AC2}）"
else
  ko "$CASE check-deps.sh 未检出违规（退出码 0）"
fi
if printf '%s\n' "$OUT_AC2" | grep -q 'VIOLATION: 白名单外内部依赖：soxbot-core → soxbot-shell-tui'; then
  ok "$CASE 违规边被明确指出（soxbot-core → soxbot-shell-tui）"
else
  ko "$CASE 未打印期望的违规边（soxbot-core → soxbot-shell-tui）"
fi
if printf '%s\n' "$OUT_AC2" | grep -q '白名单登记的 crate 不存在\|解析自校验失败'; then
  ko "$CASE 出现与违规边无关的噪声失败（说明检查逻辑不可信）"
else
  ok "$CASE 失败仅来自违规边（无噪声）"
fi
reset_worktree

# --------------------------- TC-AC2-3 / TC-AC2-4（正向回归：外部依赖不参与方向断言）
CASE="TC-AC2-3（补充·正向）"
printf '\n===== %s：外部依赖（serde）不得被当成内部依赖误报 =====\n' "$CASE"
reset_worktree
BASE_AC23="$(cd "$WT" && ./scripts/check-deps.sh 2>&1)"
RC_BASE_AC23=$?
BASE_DEPS="$(deps_count "$BASE_AC23")"
BASE_EDGES="$(internal_edges_count "$BASE_AC23")"
printf '        基线: exit=%s dependencies=%s 内部边=%s\n' "$RC_BASE_AC23" "$BASE_DEPS" "$BASE_EDGES"
if [ "$RC_BASE_AC23" -eq 0 ]; then
  ok "$CASE 基线（无外部依赖）exit=0"
else
  ko "$CASE 基线应 exit=0，实际 ${RC_BASE_AC23}"
fi
printf '\nserde = "1"\n' >>"${WT}/crates/host/Cargo.toml"
if grep -q '^serde' "${WT}/crates/host/Cargo.toml"; then
  printf '        · 外部依赖 serde 已注入 crates/host/Cargo.toml ✓\n'
else
  ko "$CASE 注入失败（补丁未生效，后续断言不可信）"
fi
OUT_AC23="$(cd "$WT" && ./scripts/check-deps.sh 2>&1)"
RC_AC23=$?
printf '%s\n' "$OUT_AC23" | sed -e 's/^/        | /'
if [ "$RC_AC23" -eq 0 ]; then
  ok "$CASE 注入外部依赖后 exit=0（不误报）"
else
  ko "$CASE 注入外部依赖后 exit=${RC_AC23}（误报回归：外部依赖被当成内部依赖断言）"
fi
if printf '%s\n' "$OUT_AC23" | grep -q '^VIOLATION'; then
  ko "$CASE 输出中出现 VIOLATION（外部依赖被误判为违规）"
else
  ok "$CASE 无任何 VIOLATION（外部依赖不参与方向断言）"
fi
if printf '%s\n' "$OUT_AC23" | grep -q '非内部依赖（外部 crate：registry / git；不参与方向断言）：' &&
  printf '%s\n' "$OUT_AC23" | grep -q 'soxbot-host.*serde'; then
  ok "$CASE 外部依赖被显式列出（看得见、不误报）"
else
  ko "$CASE 未列出外部依赖（存在被静默忽略的风险）"
fi
if printf '%s\n' "$OUT_AC23" | grep -q 'registry+'; then
  ok "$CASE 打印外部依赖来源（source），分类依据可复核"
else
  ko "$CASE 未打印外部依赖来源（source）"
fi

CASE="TC-AC2-4（补充·防假阴）"
printf '\n===== %s：外部依赖必须"被看见"（依赖计数 +1）而非被静默忽略 =====\n' "$CASE"
NEW_DEPS="$(deps_count "$OUT_AC23")"
NEW_EDGES="$(internal_edges_count "$OUT_AC23")"
assert_eq "$((BASE_DEPS + 1))" "$NEW_DEPS" "dependencies（解析到的依赖总数 +1）"
assert_eq "$BASE_EDGES" "$NEW_EDGES" "内部边（不变：外部依赖不参与断言）"
if printf '%s\n' "$OUT_AC23" | grep -q '^check-deps: 解析自校验 OK'; then
  ok "$CASE 解析自校验通过（原始依赖计数 == 解析依赖计数，含外部依赖）"
else
  ko "$CASE 解析自校验未通过"
fi
reset_worktree

# --------------------------------- TC-AC2-5（fail-closed：未分类依赖）
CASE="TC-AC2-5（补充·fail-closed）"
printf '\n===== %s：path 依赖但不属 workspace 成员 → 未分类，必须非零 =====\n' "$CASE"
reset_worktree
mkdir -p "${TMP_BASE}/outside/ext/src"
cat >"${TMP_BASE}/outside/ext/Cargo.toml" <<'EOF'
[package]
name = "ext"
version = "0.0.1"
edition = "2024"
EOF
printf 'pub fn f() {}\n' >"${TMP_BASE}/outside/ext/src/lib.rs"
# ★路径用**绝对**形式：本夹具原用 `../../../outside/ext`（依赖「WT 的父目录 = TMP_BASE」
#   这个结构）。编译缓存开启后 WT 挪到 target/neg-cache/wt ⇒ 相对路径解析到别处 ⇒ 静默失效。
#   绝对路径与 WT 位置无关（判据本身只看「path 依赖但不属 workspace 成员」）。
printf '\next = { path = "%s/outside/ext" }\n' "${TMP_BASE}" >>"${WT}/crates/host/Cargo.toml"
OUT_AC25="$(cd "$WT" && ./scripts/check-deps.sh 2>&1)"
RC_AC25=$?
printf '%s\n' "$OUT_AC25" | sed -e 's/^/        | /'
if [ "$RC_AC25" -ne 0 ]; then
  ok "$CASE exit=${RC_AC25}（非零）"
else
  ko "$CASE 未分类依赖被放过（exit=0）"
fi
if printf '%s\n' "$OUT_AC25" | grep -q 'VIOLATION: 未分类依赖'; then
  ok "$CASE 归类为「未分类依赖」并 fail-closed 上报"
else
  ko "$CASE 未按「未分类依赖」上报"
fi
if printf '%s\n' "$OUT_AC25" | grep -q 'VIOLATION: 白名单外内部依赖'; then
  ko "$CASE 未分类依赖被错误归入「白名单外内部依赖」（分类仍不正确）"
else
  ok "$CASE 未分类依赖未被错误归入内部依赖违规"
fi
reset_worktree

# --------------------------- TC-AC2-6（组合：内部拦截 + 外部不误报）
CASE="TC-AC2-6（补充·组合）"
printf '\n===== %s：serde（外部）+ core → shell-tui（内部）→ 只报内部违规 =====\n' "$CASE"
reset_worktree
printf '\nserde = "1"\n' >>"${WT}/crates/host/Cargo.toml"
printf '\nsoxbot-shell-tui = { path = "../shell-tui" }\n' >>"${WT}/crates/core/Cargo.toml"
OUT_AC26="$(cd "$WT" && ./scripts/check-deps.sh 2>&1)"
RC_AC26=$?
VIOL_LINES="$(printf '%s\n' "$OUT_AC26" | grep -c '^VIOLATION' || true)"
printf '%s\n' "$OUT_AC26" | grep -E '^VIOLATION|解析自校验' | sed -e 's/^/        | /'
if [ "$RC_AC26" -ne 0 ]; then
  ok "$CASE 内部违规被拦截（exit=${RC_AC26}，未放宽）"
else
  ko "$CASE 内部违规未被拦截"
fi
assert_eq "1" "$VIOL_LINES" "VIOLATION 条数（仅内部违规）"
if printf '%s\n' "$OUT_AC26" | grep -q 'VIOLATION: 白名单外内部依赖：soxbot-core → soxbot-shell-tui'; then
  ok "$CASE 指出内部违规边（soxbot-core → soxbot-shell-tui）"
else
  ko "$CASE 未指出内部违规边"
fi
if printf '%s\n' "$OUT_AC26" | grep '^VIOLATION' | grep -q 'serde'; then
  ko "$CASE serde 被误报为违规"
else
  ok "$CASE serde 未被误报（外部依赖不参与断言）"
fi
reset_worktree

# ============================================================ TC-AC3-2（负向）
# ★注入式重设计（Issue #87 TW-1 T5）：T13 conformance 目录式迁移后，基线已**无 not_implemented
#   门禁** ⇒ 原「取基线 NI 集合首项打桩」的注入面消失；且空 TARGET_GATE 曾令下方两个
#   case 匹配语句在空集上空转误判（模式 `*"  "*` 恰匹配空门禁名拼接 ⇒ 次生 2 行假红）。
#   现改为：先向临时 worktree 注入**合成 NI 门禁 synth-ni**（声明了但判据缺失 ⇒ NOT
#   IMPLEMENTED，见 inject_synth_ni_gate），再机械提取 NI 集合首项打桩 ⇒ delta（NI→PASS
#   迁移）场景可机械重建。断言面一条不删：打桩前非零 / 目标机械选定 / 目标不在 passed /
#   桩注入生效 / passed+1 / not_implemented-1 / failed 不变 / 迁入 passed / 移出 NI /
#   计数==集合大小×2。空 TARGET_GATE 情形只报一条 ko——其余 delta 断言全部收拢进
#   else 分支（空门禁名不再进入任何 case 匹配）。
CASE="TC-AC3-2"
printf '\n===== %s：注入合成 NI 门禁 → 恒真桩 → 汇总三态计数真实变化（临时 worktree）=====\n' "$CASE"
reset_worktree
inject_synth_ni_gate "${WT}/scripts/gate.sh"
BEFORE_ALL="$(cd "$WT" && CARGO_TARGET_DIR="$NEG_TARGET" ./scripts/gate.sh all 2>&1)"
RC_BEFORE=$?
printf '%s\n' "$BEFORE_ALL" > "${TMP_BASE}/tc-ac3-2-before.log"
snapshot_forensics before
printf '        · 诊断(BEFORE后)：sidecar存在=%s JSON存在=%s\\n' "$([ -s "${WT}/target/coverage/coverage.src.sha" ] && echo yes || echo no)" "$([ -s "${WT}/target/coverage/coverage.json" ] && echo yes || echo no)"
printf '        · 诊断(BEFORE)：%s\\n' "$(printf '%s\n' "$BEFORE_ALL" | grep '^GATE SUMMARY' | tail -n 1)"
BEFORE_SUMMARY="$(printf '%s\n' "$BEFORE_ALL" | grep '^GATE SUMMARY' | tail -n 1)"
BEFORE_NI="$(ni_set "$BEFORE_ALL")"
BEFORE_PASSED="$(passed_set "$BEFORE_ALL")"
printf '        打桩前: %s（gate.sh all 退出码 %s）\n' "$BEFORE_SUMMARY" "$RC_BEFORE"
printf '        打桩前集合（机械提取）：not_implemented=[%s] passed=[%s]\n' "$BEFORE_NI" "$BEFORE_PASSED"
if [ "$RC_BEFORE" -ne 0 ]; then
  ok "$CASE 打桩前 all 非零（存在尚未实现的门禁 ⇒ not_implemented 集合非空）"
else
  ko "$CASE 打桩前 all 竟为零（未实现门禁未被判为 not_implemented）"
fi
# ★目标门禁**不写死分期**：从基线输出机械提取 `NOT IMPLEMENTED` 集合取首项作为打桩对象。
#   （合成 NI 注入保证集合非空；若为空说明注入面失效 ⇒ 判 FAIL 并要求随分期重新设计，
#   **不得**把期望改成当前观测值充数。）
TARGET_GATE="$(printf '%s\n' "$BEFORE_NI" | awk '{print $1}')"
if [ -z "$TARGET_GATE" ]; then
  ko "$CASE 基线 not_implemented 集合为空 ⇒ 本用例前提（存在未实现门禁）不成立，须随分期重新设计（**不得**把期望改成当前观测值充数）"
else
  ok "$CASE 打桩目标由基线机械选定：${TARGET_GATE}（取自 not_implemented 集合首项）"
  case " $BEFORE_PASSED " in
  *" $TARGET_GATE "*) ko "$CASE 目标 $TARGET_GATE 同时出现在 passed 集合内（集合提取不可信）" ;;
  *) ok "$CASE 目标 $TARGET_GATE 不在 passed 集合内（打桩前它确为未实现）" ;;
  esac
  stub_gate "${WT}/scripts/gate.sh" "$TARGET_GATE" "probe+run"
  if grep -q 'STUB-PROBE' "${WT}/scripts/gate.sh" && grep -q 'STUB-RUN' "${WT}/scripts/gate.sh"; then
    printf '        · 恒真桩已注入（%s 的 probe + run）✓\n' "$TARGET_GATE"
  else
    ko "$CASE 桩注入失败（补丁未生效，后续断言不可信）"
  fi
  # M2（#170）：AFTER 跑的仍是打桩后的 gate.sh（仅 scripts 变更 ⇒ 源码面指纹不变）⇒
  #   复用 BEFORE 刚产出的 JSON+sidecar（显式 opt-in；指纹不一致或缺侧车时 fail-closed，
  #   本用例断言面不变——只换数据源，不换判据）。BEFORE 不传 ⇒ 产出侧车供 AFTER 复用。
  #   用显式 export：行内 `VAR=y` 前缀在 `$( )` 命令替换内的传递在本仓 bash 下未达
  #   （诊断实测：AFTER 的 gate.sh 看不到该变量 ⇒ 走主路径 rm -rf 把 BEFORE 的 JSON 删了
  #   ⇒ 下一轮 BEFORE 又要重跑插桩，复用机制整体失效）。跑完立即 unset，防止污染后续用例。
  export GATE_COVERAGE_JSON_REUSE="${WT}/target/coverage/coverage.json"
  AFTER_ALL="$(cd "$WT" && CARGO_TARGET_DIR="$NEG_TARGET" ./scripts/gate.sh all 2>&1)"
  unset GATE_COVERAGE_JSON_REUSE
  RC_AFTER=$?
  AFTER_SUMMARY="$(printf '%s\n' "$AFTER_ALL" | grep '^GATE SUMMARY' | tail -n 1)"
  AFTER_NI="$(ni_set "$AFTER_ALL")"
  AFTER_PASSED="$(passed_set "$AFTER_ALL")"
  printf '        打桩后: %s（gate.sh all 退出码 %s）\n' "$AFTER_SUMMARY" "$RC_AFTER"
  printf '        打桩后集合（机械提取）：not_implemented=[%s] passed=[%s]\n' "$AFTER_NI" "$AFTER_PASSED"
  printf '%s\n' "$AFTER_ALL" | grep -E 'STUB-PROBE|STUB-RUN|^\[PASS\]|^\[FAIL\]' | sed -e 's/^/        | /'
  # ★delta 断言（T5 起改为 if/ok/ko 直陈：成功路径计入 [PASS] 台账，失败路径语义不变）
  if [ "$(($(summary_count "$BEFORE_ALL" passed) + 1))" = "$(summary_count "$AFTER_ALL" passed)" ]; then
    ok "$CASE 三态计数真实变化：passed $(summary_count "$BEFORE_ALL" passed) → $(summary_count "$AFTER_ALL" passed)（+1：恒真桩把唯一 NI 门禁判为通过）"
  else
    ko "$CASE 断言失败：passed（+1）期望 [$(($(summary_count "$BEFORE_ALL" passed) + 1))] 实际 [$(summary_count "$AFTER_ALL" passed)]"
  fi
  if [ "$(($(summary_count "$BEFORE_ALL" not_implemented) - 1))" = "$(summary_count "$AFTER_ALL" not_implemented)" ]; then
    ok "$CASE 三态计数真实变化：not_implemented $(summary_count "$BEFORE_ALL" not_implemented) → $(summary_count "$AFTER_ALL" not_implemented)（-1：与 passed +1 成对，无数字巧合）"
  else
    ko "$CASE 断言失败：not_implemented（-1）期望 [$(($(summary_count "$BEFORE_ALL" not_implemented) - 1))] 实际 [$(summary_count "$AFTER_ALL" not_implemented)]"
  fi
  assert_eq "$(summary_count "$BEFORE_ALL" failed)" "$(summary_count "$AFTER_ALL" failed)" "failed（不变）"
  # ★集合迁移（防「数字巧合」：例如某门禁由 passed→failed 也能凑出计数变化）
  case " $AFTER_PASSED " in
  *" $TARGET_GATE "*) ok "$CASE $TARGET_GATE 已迁入 passed 集合（not_implemented ⇒ PASS）" ;;
  *) ko "$CASE $TARGET_GATE 未迁入 passed 集合（集合 = [$AFTER_PASSED]）" ;;
  esac
  case " $AFTER_NI " in
  *" $TARGET_GATE "*) ko "$CASE $TARGET_GATE 仍在 not_implemented 集合内（桩未生效）" ;;
  *) ok "$CASE $TARGET_GATE 已从 not_implemented 集合移除" ;;
  esac
  # ★计数与集合逐值一致（三态计数不得与集合提取矛盾）
  assert_eq "$(summary_count "$AFTER_ALL" passed)" "$(set_size "$AFTER_PASSED")" "passed 计数 == [PASS] 集合大小"
  assert_eq "$(summary_count "$AFTER_ALL" not_implemented)" "$(set_size "$AFTER_NI")" "not_implemented 计数 == NOT IMPLEMENTED 集合大小"
  # M2（#170）：marker 断言用**落盘文件比对**：AFTER_ALL 曾观测到「同一变量 grep 前后不一致」
  #   的一次性矛盾（diag3：断言 grep 未命中、紧接着诊断 grep 命中同一变量）——落盘比对
  #   绕开管道/变量边缘行为，且留下物理证据（trap 清理前可查）。
  printf '%s\n' "$AFTER_ALL" > "${TMP_BASE}/tc-ac3-2-after.log"
  snapshot_forensics after
  if LC_ALL=C grep -q 'M2 复用生效' "${TMP_BASE}/tc-ac3-2-after.log"; then
    ok "$CASE M2 复用生效（AFTER 复用 BEFORE 的 coverage JSON，未重跑插桩测试）"
  else
    ko "$CASE M2 复用未生效（AFTER 未复用 BEFORE 的 JSON；期望 marker 未出现）"
    printf '        · 诊断：sidecar=%s 存在=%s ｜ JSON=%s 存在=%s\\n' "${WT}/target/coverage/coverage.src.sha" "$([ -s "${WT}/target/coverage/coverage.src.sha" ] && echo yes || echo no)" "${WT}/target/coverage/coverage.json" "$([ -s "${WT}/target/coverage/coverage.json" ] && echo yes || echo no)"
    printf '        · 诊断：AFTER 落盘=%s/tc-ac3-2-after.log（trap 清理前可查）\\n' "${TMP_BASE}"
    printf '        · 诊断：BEFORE gate 摘要=%s\\n' "${BEFORE_SUMMARY}"
  fi
fi
reset_worktree

# ------------------------- TC-AC3-2 补充：仅探针恒真 + 执行体真实失败 → 计为 failed
CASE="TC-AC3-2-S1（补充）"
printf '\n===== %s：仅探针恒真、执行体真实失败 → 必须计为 failed（与 not_implemented 区分）=====\n' "$CASE"
reset_worktree
BEFORE_ONE="$(cd "$WT" && CARGO_TARGET_DIR="$NEG_TARGET" ./scripts/gate.sh conformance 2>&1)"
RC_BEFORE_ONE=$?
printf '        打桩前: %s（rc=%s）\n' "$(printf '%s\n' "$BEFORE_ONE" | grep '^GATE SUMMARY' | tail -n 1)" "$RC_BEFORE_ONE"
# 基线 = 「该门禁已实现且执行通过」的三态签名（passed=1 failed=0 not_implemented=0）——
# 这是**单门禁已实现且跑绿**的定义值，与「当前有几个门禁已实现」的分期无关。
if [ "$RC_BEFORE_ONE" -eq 0 ] && printf '%s\n' "$BEFORE_ONE" | grep -q '^\[PASS\] conformance'; then
  ok "$CASE 基线：conformance 门禁已实现且执行通过（rc=0 + [PASS] conformance）"
else
  ko "$CASE 基线：conformance 门禁未实现或未通过（rc=${RC_BEFORE_ONE}）⇒ 本用例前提不成立"
fi
assert_summary "$BEFORE_ONE" 1 0 0
# ★意图保留（Issue #67 §18.2 纪律 2）：probe 打桩为恒真**之后**，必须重建「执行体真实失败」的
#   前提 ⇒ 注入一个必定失败的 conformance 用例。**不得**把期望 `0/1/0` 改成观测值。
stub_gate "${WT}/scripts/gate.sh" "conformance" "probe"
if grep -q 'STUB-PROBE' "${WT}/scripts/gate.sh" && ! grep -q 'STUB-RUN' "${WT}/scripts/gate.sh"; then
  printf '        · 仅探针恒真桩已注入（执行体 run_conformance 保持真实）✓\n'
else
  ko "$CASE 桩注入失败或误改执行体（probe 恒真 / run 必须保持真实）"
fi
if inject_conformance_failure; then
  ok "$CASE 已注入必定失败的 conformance 用例（执行体真实失败的前提已重建）"
else
  ko "$CASE 注入必定失败的 conformance 用例失败（前提未重建，后续断言不可信）"
fi
AFTER_ONE="$(cd "$WT" && CARGO_TARGET_DIR="$NEG_TARGET" ./scripts/gate.sh conformance 2>&1)"
RC_AFTER_ONE=$?
printf '        打桩+注入后: %s（rc=%s）\n' "$(printf '%s\n' "$AFTER_ONE" | grep '^GATE SUMMARY' | tail -n 1)" "$RC_AFTER_ONE"
if printf '%s\n' "$AFTER_ONE" | grep -q "$CONF_INJECT_MARK"; then
  ok "$CASE 失败来源 = 注入用例本身（输出含 ${CONF_INJECT_MARK}）"
else
  ko "$CASE 输出未提及注入用例（失败来源不明 ⇒ 可能不是「执行体真实失败」）"
fi
assert_summary "$AFTER_ONE" 0 1 0
reset_worktree

# ============================================================ TC-M2（#170 M2：coverage 复用守卫）
# 判据 = coverage_reuse_check()（#170 M2 新增）。本组以 sed 抽取函数体 + 受控夹具驱动，
# 不跑 llvm-cov（不重插桩 ⇒ 秒级，同 TC-G-4b 形态）；fail-closed 三态必配**变异验证**。
CASE="TC-M2"
printf '\n===== %s：coverage JSON 复用判据（指纹一致放行 / 缺失与篡改 fail-closed / 判据非恒真）=====\n' "$CASE"
reset_worktree
m2_fn="${TMP_BASE}/creuse_fn.sh"
sed -n '/^coverage_reuse_check() {/,/^}/p' "$WT/scripts/gate.sh" >"$m2_fn"
printf '        判据函数行数=%s（提取自 gate.sh）\n' "$(wc -l <"$m2_fn" | tr -d '[:space:]')"
if grep -q 'coverage_reuse_check()' "$m2_fn"; then
  ok "$CASE 判据函数可抽取（gate.sh 含 coverage_reuse_check 定义）"
else
  ko "$CASE 判据函数抽取失败（gate.sh 缺 coverage_reuse_check 定义，负例驱动不可信）"
fi
m2_now="$( { git ls-files 'crates/*/src/*.rs'; printf '%s\n' Cargo.toml Cargo.lock; } | LC_ALL=C sort | xargs shasum -a 256 | shasum -a 256 | cut -d' ' -f1)"
m2_sha="${TMP_BASE}/m2.sha"
printf '%s\n' "$m2_now" >"$m2_sha"
m2_json="${TMP_BASE}/m2-coverage.json"
printf '{"totals":{"lines":{"count":56545,"missed":2819,"percent":95.0146}}}' >"$m2_json"
m2_bad_json="${TMP_BASE}/m2-bad.json"
m2_call='sh -c "cd '"$PWD"' && . '"$m2_fn"' 2>/dev/null; coverage_reuse_check \"$1\" \"$2\"" sh'
# (i) 指纹一致 ⇒ rc=0（合法复用）
if sh -c "cd '$PWD' && . '$m2_fn' 2>/dev/null; coverage_reuse_check '$m2_json' '$m2_sha'" 2>/dev/null; then
  ok "$CASE (i) 指纹一致 ⇒ rc=0（合法复用路径放行）"
else
  ko "$CASE (i) 指纹一致却拒放行（判据过严，复用功能失效）"
fi
# (ii) sidecar 缺失 ⇒ rc=1 + 点名
m2_rc=0
m2_out="$(sh -c "cd '$PWD' && . '$m2_fn' 2>/dev/null; coverage_reuse_check '$m2_json' '${TMP_BASE}/no-such.sha'" 2>&1)" || m2_rc=$?
if [ "$m2_rc" -eq 1 ] && printf '%s' "$m2_out" | grep -q 'sidecar 缺失'; then
  ok "$CASE (ii) sidecar 缺失 ⇒ rc=1 + 点名（fail-closed）"
else
  ko "$CASE (ii) sidecar 缺失未被拦截（输出=[$m2_out]）"
fi
# (iii) 篡改 sidecar ⇒ rc=1 + 点名（附反向对照：伪造指纹 ≠ 当前指纹 ⇒ 判据非恒真）
printf 'deadbeef0000000000000000000000000000000000000000000000000000000000\n' >"${TMP_BASE}/m2-tamper.sha"
m2_out="$(sh -c "cd '$PWD' && . '$m2_fn' 2>/dev/null; coverage_reuse_check '$m2_json' '${TMP_BASE}/m2-tamper.sha'" 2>&1)"
if printf '%s' "$m2_out" | grep -q '指纹不一致'; then
  ok "$CASE (iii) 篡改 sidecar ⇒ rc=1 + 点名（sidecar=deadbeef… 当前指纹已在输出中回显）"
else
  ko "$CASE (iii) 篡改未被拦截（输出=[$m2_out]）"
fi
# (iv) 反向对照（判据非恒真）：同夹具、真指纹 ⇒ rc=0，与 (iii) 形成对照 ⇒ 判据有鉴别力
if sh -c "cd '$PWD' && . '$m2_fn' 2>/dev/null; coverage_reuse_check '$m2_json' '$m2_sha'" 2>/dev/null; then
  ok "$CASE (iv) 反向对照：真指纹同夹具 ⇒ rc=0（(iii) 的红来自判据，非夹具问题）"
else
  ko "$CASE (iv) 反向对照失败（真指纹也红 ⇒ 判据恒红，无鉴别力）"
fi
reset_worktree

# ============================================================ TC-M1（#170 M1：negative 触发面判定守卫）
# 判据 = classify-change.sh 的 gates_for_path()（**业主 2026-12 裁定「收敛测试」后的口径**：
#   scripts/** ⇒ **不得**含 negative；crates/** ⇒ 不得含）。negative-tests.sh 是**全量负例回放**
#   （内部跑两次 `gate.sh all` + `gate.sh unit`），挂轻轨等于每次改脚本几小时 ⇒ 已移出轻轨，
#   交专用测试机（test-machine-loop.sh 已含）与发布门（release-gate.sh 第 4 步）。
#   与 TC-M2 同形态：sed 抽取函数体 + 直驱单路径（不碰真实 git 状态，秒级）。
#   ★变异验证（TC-M1-3）：**注入**「scripts ⇒ negative」分支 ⇒ (i) 必红——证明 (i) 的绿
#   来自判据而非夹具（防恒真守卫，R3）。
#   纪律：本脚本自身改动不再自动触发 negative（须手工 `bash scripts/negative-tests.sh`，
#   或交专用测试机）——这正是本次收敛的目的。
CASE="TC-M1"
printf '\n===== %s：negative 触发面判定（scripts 不含 / crates 不含 / 变异必红）=====\n' "$CASE"
reset_worktree
gpf_fn="${TMP_BASE}/gpf_fn.sh"
sed -n '/^gates_for_path() {/,/^}/p' "$WT/scripts/classify-change.sh" >"$gpf_fn"
if grep -q 'gates_for_path()' "$gpf_fn"; then
  ok "$CASE 判定函数可抽取（classify-change.sh 含 gates_for_path 定义）"
else
  ko "$CASE 判定函数抽取失败（classify-change.sh 缺 gates_for_path 定义，负例驱动不可信）"
fi
# (i) scripts/** ⇒ 判定串**不得**含 negative（业主 2026-12「收敛测试」裁定；TC-M1-2）
m1_out="$(sh -c ". '$gpf_fn'; gates_for_path 'scripts/gate.sh'" 2>/dev/null)"
case " ${m1_out} " in
*" negative "*)
  ko "$CASE (i) scripts/** 的 gates 仍含 negative（实得 [$m1_out]；全量回放又挂回轻轨了）" ;;
*)
  ok "$CASE (i) scripts/** ⇒ gates 不含 negative（实得 [$m1_out]）" ;;
esac
# (ii) crates/** ⇒ 判定串不得含 negative（TC-M1-1）
m1_out="$(sh -c ". '$gpf_fn'; gates_for_path 'crates/core/src/foo.rs'" 2>/dev/null)"
case " ${m1_out} " in
*" negative "*)
  ko "$CASE (ii) crates/** 的 gates 竟含 negative（实得 [$m1_out]；AC-1 收窄失效）" ;;
*)
  ok "$CASE (ii) crates/** ⇒ gates 不含 negative（实得 [$m1_out]）" ;;
esac
# (iii) 反向对照（判据有鉴别力）：纯文档面 ⇒ 不含 negative/unit
#      （2026-12 起文档面会带 doc-flags：文档履约门禁的触发面 = *.md + args.rs，
#       这是**有意**的触发面，不构成「收窄失效」；故断言改为「不含 negative/unit」）
m1_out="$(sh -c ". '$gpf_fn'; gates_for_path 'docs/design/README.md'" 2>/dev/null)"
case " ${m1_out} " in
*" negative "* | *" unit "*)
  ko "$CASE (iii) 纯文档面的 gates 意外含 negative/unit（实得 [$m1_out]）" ;;
*)
  ok "$CASE (iii) 纯文档面 ⇒ 不含 negative/unit（实得 [$m1_out]；判据有鉴别力）" ;;
esac
# (v) doc-flags 触发面（业主 2026-12）：文档面 ⇒ 命中 doc-flags；解析器面
#     （`crates/cli/src/args.rs` 同时命中 crates/* 的 unit/coverage/i18n）⇒ **含** doc-flags；
#     普通 crate 源码（不碰文档/解析器）⇒ 不选（触发面不扩大）。
m1_doc="$(sh -c ". '$gpf_fn'; gates_for_path 'docs/design/README.md'" 2>/dev/null)"
m1_args="$(sh -c ". '$gpf_fn'; gates_for_path 'crates/cli/src/args.rs'" 2>/dev/null)"
m1_src="$(sh -c ". '$gpf_fn'; gates_for_path 'crates/core/src/agent/supervisor.rs'" 2>/dev/null)"
if [ "$m1_doc" = "doc-flags" ]; then
  ok "$CASE (v) 文档面（*.md）命中 doc-flags（实得 [$m1_doc]）"
else
  ko "$CASE (v) 文档面未命中 doc-flags（实得 [$m1_doc]；期望 doc-flags）"
fi
case " ${m1_args} " in
*" doc-flags "*)
  ok "$CASE (v) 解析器面（args.rs）含 doc-flags（实得 [$m1_args]；同时带 crates/* 的 unit/coverage/i18n）" ;;
*)
  ko "$CASE (v) 解析器面未命中 doc-flags（实得 [$m1_args]）" ;;
esac
case " ${m1_src} " in
*" doc-flags "*)
  ko "$CASE (v) 非文档/解析器面竟命中 doc-flags（实得 [$m1_src]；触发面扩大）" ;;
*)
  ok "$CASE (v) 非文档/解析器面不选 doc-flags（实得 [$m1_src]）" ;;
esac
# (iv) 变异验证（TC-M1-3）：**注入**「scripts ⇒ negative」分支 ⇒ (i) 的绿必须转红
#      （方向反转：新口径是「不含」，故变异要往「含」的方向注入，才证明 (i) 非恒真）
sed 's|scripts/\*) acc="${acc} locale-robust" ;;|scripts/*) acc="${acc} locale-robust negative" ;;|' \
  "$gpf_fn" >"${gpf_fn}.mut"
if grep -q 'locale-robust negative' "${gpf_fn}.mut"; then
  m1_out="$(sh -c ". '${gpf_fn}.mut'; gates_for_path 'scripts/gate.sh'" 2>/dev/null)"
  case " ${m1_out} " in
  *" negative "*)
    ok "$CASE (iv) 变异验证：注入 scripts ⇒ negative 分支后判定含 negative（TC-M1-3 ⇒ 守卫非恒真）" ;;
  *)
    ko "$CASE (iv) 变异后 scripts/** 仍不含 negative（变异未生效，TC-M1-3 无从证明）" ;;
  esac
else
  ko "$CASE (iv) 变异未生效（.mut 副本不含注入分支，TC-M1-3 无从证明）"
fi
reset_worktree

# ★开源检出守卫（open-source guard）
if [ "${INTERNAL_DOCS_PRESENT}" -eq 0 ]; then
  na "TC-M3（unit 面计时断言登记表：docs/agents/gate-judgment-audit.md）" "内部流程文档缺席（docs/agents/** 不随开源仓库分发）→ 判据不适用"
else
# ============================================================ TC-M3（Issue #170 AC-4）
CASE="TC-M3（AC-4：unit 面时间不等式断言 == 登记表逐项相等；ignore 排除面正确；合成探针防恒真）"
printf '\n===== %s =====\n' "$CASE"
M3_DOC="${ROOT_DIR}/docs/agents/gate-judgment-audit.md"
M3_T="$(mktemp -d "${TMPDIR:-/tmp}/soxbot-m3.XXXXXX")"
# 词法级抽取器（cfg(test) 测试函数 × assert 块平衡括号 × Duration × 不等式判别子；
# 字符串字面量/turbofish 剥离；raw string 掩码；#[ignore] 且含 Duration 断言 ⇒ IGNORED 排除面（非计时 ignore 不入面）
cat > "${M3_T}/scan.pl" <<'PL'
use strict; use warnings;
sub mask {
  my $t=shift; my $n=length $t; my @m=(1)x($n+1); my $i=0;
  while($i<$n){ my $c=substr($t,$i,1);
    if($c eq 'r' && ($i==0 || substr($t,$i-1,1)!~ /[A-Za-z0-9_]/) && substr($t,$i)=~/^r(#+)"/){
      my $h=$1; my $cl=index($t,"\"$h",$i+length($h)+2);
      if($cl>0){ $m[$_]=0 for $i..$cl+length($h); $i=$cl+1+length($h); next; } }
    if($c eq '"'){ $m[$i++]=0;
      while($i<$n){ my $d=substr($t,$i,1);
        if($d eq '\\'){$m[$i]=0;$m[$i+1]=0;$i+=2;next;}
        $m[$i++]=0; last if $d eq '"'; } next; }
    if($c eq '/' && $i+1<$n && substr($t,$i+1,1) eq '/'){ my $j=index($t,"\n",$i); $j=$n if $j<0; $m[$_]=0 for $i..$j-1; $i=$j; next; }
    if($c eq '/' && $i+1<$n && substr($t,$i+1,1) eq '*'){ my $j=index($t,'*/',$i+2); $j=$n-2 if $j<0; $m[$_]=0 for $i..$j+1; $i=$j+2; next; }
    if($c eq "'"){ my $j=$i+1;
      if($j<$n && substr($t,$j,1) eq '\\'){ $j+=2;
        if($j>0 && substr($t,$j-1,1) eq 'u' && $j<$n && substr($t,$j,1) eq '{'){ my $cb=index($t,'}',$j); $j=$cb+1 if $cb>0; } }
      else { $j+=1; }
      if($j<$n && substr($t,$j,1) eq "'"){ $m[$_]=0 for $i..$j; $i=$j+1; next; }
      $i++; next; }
    $i++; }
  return \@m;
}
for my $f (@ARGV) {
  open my $fh,'<',$f or next; local $/; my $t=<$fh>; close $fh;
  my $n=length $t; my $m=mask($t);
  my %out;
  while($t=~/\#\[(?:tokio::)?test\b/g){
    my $a=$-[0]; next unless $m->[$a];
    my $ls=$a; while($ls>0){ my $ps=($ls<=1)?-1:rindex($t,"\n",$ls-1); my $pl=substr($t,$ps+1,$ls-$ps-1); last unless $pl=~/^[ \t]*\#\[/; $ls=$ps+1; }
    substr($t,$a)=~/\bfn\s+(\w+)/ or next;
    my ($fo,$fn)=($a+$-[0],$1);
    my $ign=(substr($t,$ls,$fo-$ls)=~/\bignore\b/)?1:0;
    my $j=$fo; $j++ while $j<$n && !($m->[$j] && substr($t,$j,1) eq '{');
    my $d=1; my $s=++$j;
    while($j<$n && $d>0){ if($m->[$j]){ my $ch=substr($t,$j,1); $d++ if $ch eq '{'; $d-- if $ch eq '}'; } $j++; }
    my $body=substr($t,$s,$j-1-$s);
    my $hits=0;
    while($body=~/assert(?:_eq|_ne)?\s*!\s*\(/g){
      my $p=$s+$+[0]-1; my $dp=1; my $k=$p+1; my $blk='';
      while($k<$n && $dp>0){ my $ch=substr($t,$k,1); $blk.=$ch;
        if($m->[$k]){ $dp++ if $ch eq '('; $dp-- if $ch eq ')'; } $k++; }
      $blk=~s/"(?:[^"\\]|\\.)*"//g; $blk=~s/::<[^<>]*>//g;
      if($blk=~/Duration/ && $blk=~/(?<![<>=!])(<=|>=)|(?<![<>=!-])<(?![<=])|(?<![<>=!-])>(?![>=])/){ $hits++; }
    }
    if ($hits) { $out{$fn}= $ign ? "IGNORED" : "n=$hits"; }
  }
  printf "%s %s %s\n",$f,$_, $out{$_} for sort keys %out;
}
PL
# (iii) 合成探针（非恒真对照）：真命中=1 / ignore 排除=0 / eq 形态=0
M3P1="${M3_T}/m3p1.rs"; M3P2="${M3_T}/m3p2.rs"; M3P3="${M3_T}/m3p3.rs"
cat > "${M3P1}" <<'EOF'
#[test]
fn m3_probe_true_hit() {
    let el = std::time::Duration::from_millis(3);
    assert!(el < std::time::Duration::from_millis(10), "p1 真命中");
}
EOF
cat > "${M3P2}" <<'EOF'
#[test]
#[ignore = "m3 探针：ignore 排除面"]
fn m3_probe_ignored() {
    let el = std::time::Duration::from_millis(3);
    assert!(el < std::time::Duration::from_millis(10), "p2 ignore 应排除");
}
EOF
cat > "${M3P3}" <<'EOF'
#[test]
fn m3_probe_eq_shape() {
    let c = std::time::Duration::from_millis(5);
    assert_eq!(c, std::time::Duration::from_millis(5), "p3 等式形态不计");
}
EOF
m3_p1="$(perl "${M3_T}/scan.pl" "${M3P1}" 2>/dev/null | grep -c 'n=' || true)"
m3_p2="$(perl "${M3_T}/scan.pl" "${M3P2}" 2>/dev/null | grep -c 'n=' || true)"
m3_p3="$(perl "${M3_T}/scan.pl" "${M3P3}" 2>/dev/null | grep -c 'n=' || true)"
# (i) 实测面（$WT 工作树 crates/**，相对路径）== 登记面（gate-judgment-audit.md §9 真源：n= 断言面 + IGNORED 排除面，逐项 diff）
m3_live="$(cd "${WT}" && find crates -name '*.rs' -print0 | xargs -0 perl "${M3_T}/scan.pl" 2>/dev/null | LC_ALL=C sort)"
m3_live_n="$(printf '%s\n' "${m3_live}" | LC_ALL=C grep -c . || true)"
m3_reg="$({ sed -n 's/^| `\(crates\/[^`]* n=[0-9][0-9]*\)` |.*/\1/p' "${M3_DOC}"; sed -n 's/^| `\(crates\/[^`]* IGNORED\)` |.*/\1/p' "${M3_DOC}"; } | LC_ALL=C sort)"
m3_reg_n="$(printf '%s\n' "${m3_reg}" | LC_ALL=C grep -c . || true)"
printf '        · 登记面 %s 项 vs 实测面 %s 项 ｜ 合成探针 p1/p2/p3 = %s/%s/%s（期望 1/0/0）\n' "${m3_reg_n}" "${m3_live_n}" "${m3_p1}" "${m3_p2}" "${m3_p3}"
if [ "${m3_reg_n}" -ge 1 ] && [ "${m3_reg}" = "${m3_live}" ] &&
  [ "${m3_p1}" = "1" ] && [ "${m3_p2}" = "0" ] && [ "${m3_p3}" = "0" ]; then
  ok "${CASE}：**unit 面时间不等式断言面 + ignore 排除面 == 登记表逐项相等**（${m3_reg_n} 项：断言面 + IGNORED 排除面——排除面机械可见，摘除 ignore 即红）；合成探针 1/0/0 ⇒ 判据**非恒真"
else
  ko "${CASE} 失败 → 登记[${m3_reg}] vs 实测[${m3_live}] ｜ 探针 p1/p2/p3=${m3_p1}/${m3_p2}/${m3_p3}（新增计时断言未登记 / ignore 误吸 / eq 误报 → 改登记表或修判据）"
fi
rm -rf "${M3_T}" 2>/dev/null || true
printf '用例：TC-M3（Issue #170 AC-4：unit 面时间不等式断言面 == 登记表逐项相等（新增未登记即红，单向通道闭合）；ignore 排除面正确；合成探针非恒真）\n'
fi  # ★开源检出守卫 结束
# ============================================================ TC-M7（Issue #170 AC-10）
CASE="TC-M7（AC-10：覆盖债务报告——双路交叉闭合（lcov DA vs export-JSON segments 移植），单侧丢失/篡改必红；fixture 变异与真 profdata 报告）"
printf '\n===== %s =====\n' "$CASE"
M7_T="$(mktemp -d "${TMPDIR:-/tmp}/soxbot-m7.XXXXXX")"
M7_SCRIPT="${ROOT_DIR}/scripts/coverage-debt-report.py"

# ── fixture：合成 lcov + export JSON（同源数据两路；SF 绝对路径 `/crates/` 截断形态）──
#   文件面取仓库真实文件（R2/R3 走真路径），行数据为合成值。
m7_abs_root="$(pwd)"
m7_sf_line() { # $1=仓库相对路径 ⇒ 合成 SF 绝对路径
  printf '%s/crates/%s\n' "${m7_abs_root}" "$1"
}
# 选两个真实文件作为靶面：init.rs（真实 .map_err 行）与 lifecycle.rs（全命中）
m7_file_a="cli/src/init.rs"
m7_file_b="runtime/src/lifecycle.rs"
m7_abs_a="$(m7_sf_line "${m7_file_a}")"
m7_abs_b="$(m7_sf_line "${m7_file_b}")"
# ★★ 行号**机械派生**，禁止硬编码（本夹具曾写死 :249） ★★
#   失效形态（已实测复现，2026-11-09）：`init.rs` 只要在该行**之前**增删任意行数，
#   硬编码的 :249 就落到别的语句上 ⇒ `kind_of()` 返回非 MapErr ⇒ 报告 `MapErr=0`
#   ⇒ 断言必红。**而 `negative` 门禁仅在 `scripts/**` 变更时触发**（classify-change.sh
#   ：143），改 `init.rs` 时根本不跑它 ⇒ 该回归**静默通过**，是被 `--init` 的
#   roles/ 脚手架改动实体撞出来的。
#   ⇒ 从被测源码取「首个 `.map_err(` 行」，与 `coverage-debt-report.py::kind_of`
#     判定同一真源，行号漂移自动跟随（这比原硬编码**更紧**：它保证靶行仍是 MapErr）。
m7_pick_map_err_line() { # $1=仓库相对路径（crates/ 之后）⇒ 首个 .map_err( 的 1-based 行号
  awk '/\.map_err\(/ { print NR; exit }' "${ROOT_DIR}/crates/$1"
}
m7_line_a="$(m7_pick_map_err_line "${m7_file_a}")"
if [ -z "${m7_line_a}" ]; then
  ko "TC-M7 前置：无法从 ${m7_file_a} 派生 .map_err 靶行（夹具不可信）"
  m7_line_a=1 # 兜底：避免 set -u 下后面 printf 空值；已记 FAIL
fi
# 合成数据：init.rs 该 .map_err 行未覆盖、其余命中；lifecycle.rs 全命中。
#   JSON segments 与 lcov DA 从同一合成数据展开（seg: [line,col,count,hasCount,entry,gap]）。
m7_gen_fixture() { # $1=lcov 输出路径 $2=json 输出路径 $3=drop(0/1)：1 ⇒ 删掉靶 .map_err 行（漏报变异）
  local drop="$3"
  local la="${m7_line_a}"
  local l1=$((la + 1))
  local l2=$((la + 2))
  local seg_all="[[${la},1,0,true,true,false],[${la},20,0,true,false,false],[${l1},1,1,true,true,false],[${l2},1,1,true,true,false]]"
  local seg_drop="[[${l1},1,1,true,true,false],[${l2},1,1,true,true,false]]"
  local cfg_segs="${seg_all}"
  if [ "${drop}" = "1" ]; then cfg_segs="${seg_drop}"; fi
  {
    printf 'TN:\n'
    printf 'SF:%s\n' "${m7_abs_a}"
    printf 'DA:%s,0\nDA:%s,1\nDA:%s,1\n' "${la}" "${l1}" "${l2}"
    printf 'LF:3\nLH:2\n'
    printf 'end_of_record\n'
    printf 'TN:\n'
    printf 'SF:%s\n' "${m7_abs_b}"
    printf 'DA:10,1\nDA:11,1\n'
    printf 'LF:2\nLH:2\n'
    printf 'end_of_record'
  } >"$1"
  {
    printf '{"data":[{"files":[\n'
    printf '{"filename":"%s","segments":%s},\n' "${m7_abs_a}" "${cfg_segs}"
    printf '{"filename":"%s","segments":[[10,1,1,true,true,false],[11,1,1,true,true,false]]}\n' "${m7_abs_b}"
    printf '],"totals":{}}]}\n'
  } >"$2"
}
m7_gen_fixture "${M7_T}/base.lcov" "${M7_T}/base.json" 0
m7_gen_fixture "${M7_T}/drop.lcov" "${M7_T}/drop.json" 1

# ① 功能：基准 fixture 报告 init.rs:<靶行>（含两路一致）→ rc=0
m7_base_rc=0
python3 "${M7_SCRIPT}" --lcov "${M7_T}/base.lcov" --json "${M7_T}/base.json" \
  >"${M7_T}/base.out" 2>"${M7_T}/base.err" || m7_base_rc=$?
m7_base_line="$(grep -c "init.rs:${m7_line_a} MapErr" "${M7_T}/base.out" || true)"
m7_base_sum="$(grep -c 'COVERAGE-DEBT-SUMMARY' "${M7_T}/base.out" || true)"
if [ "${m7_base_rc}" = "0" ] && [ "${m7_base_line}" -ge 1 ] && [ "${m7_base_sum}" = "1" ]; then
  ok "${CASE}：① 基准 fixture 报告产出点名行 + SUMMARY（rc=0）"
else
  ko "${CASE} ①失败：rc=${m7_base_rc} 点名行=${m7_base_line} SUMMARY=${m7_base_sum}（stderr: $(head -1 "${M7_T}/base.err")）"
fi

# ② 变异（TC-M7-2）：错误路径行被删（lcov+JSON 同步删 ⇒ 单路视角「自洽」，双路交叉仍一致？否——
#   同步删在两路同删时交叉仍一致，红不出来；**漏报的现形面是「期望面 R2/R3/R4」与「DA vs JSON 的发射面差异」**：
#   真实威胁 = 只改一路（报告生成器 bug/外部篡改）⇒ 交叉红。fixture 用「只删 lcov 路」模拟。
m7_drop_rc=0
grep -v "^DA:${m7_line_a},0$" "${M7_T}/base.lcov" >"${M7_T}/droplcov.lcov"
python3 "${M7_SCRIPT}" --lcov "${M7_T}/droplcov.lcov" --json "${M7_T}/base.json" \
  >"${M7_T}/drop.out" 2>"${M7_T}/drop.err" || m7_drop_rc=$?
if [ "${m7_drop_rc}" != "0" ] && grep -q '双路未覆盖行集不一致' "${M7_T}/drop.err"; then
  ok "${CASE}：② 变异红（lcov 单侧删错误路径行 ⇒ 交叉不一致 fail-closed）"
else
  ko "${CASE} ②失败：删行变异未红（rc=${m7_drop_rc}，stderr: $(head -1 "${M7_T}/drop.err")）"
fi

# ③ 单路后门：fixture 模式只给一路 ⇒ 必须 fail-closed 拒绝
m7_half_rc=0
python3 "${M7_SCRIPT}" --lcov "${M7_T}/base.lcov" \
  >"${M7_T}/half.out" 2>"${M7_T}/half.err" || m7_half_rc=$?
if [ "${m7_half_rc}" != "0" ] && grep -q '成对给齐' "${M7_T}/half.err"; then
  ok "${CASE}：③ 单路 fixture 拒绝（后门堵死）"
else
  ko "${CASE} ③失败：单路未拒绝（rc=${m7_half_rc}）"
fi

# ④ 真 profdata 报告（有则真跑校验格式；无则显式 skip 留痕——AC-3 不静默）
# ★文件名由 cargo-llvm-cov 按**工作区目录名**派生（`sox.bot.profdata` / `soxbot-fresh.profdata`…）
#   ⇒ 不写死：机械发现 target/llvm-cov-target/ 下第一个非空 *.profdata。
M7_PROF=""
for _m7p in target/llvm-cov-target/*.profdata; do
  [ -s "${_m7p}" ] || continue
  M7_PROF="${_m7p}"
  break
done
if [ -n "${M7_PROF}" ] && [ -s "${M7_PROF}" ]; then
  m7_real_rc=0
  python3 "${M7_SCRIPT}" --profdata "${M7_PROF}" --out "${M7_T}/real.txt" \
    >"${M7_T}/real.out" 2>"${M7_T}/real.err" || m7_real_rc=$?
  m7_real_sum="$(grep -c 'COVERAGE-DEBT-SUMMARY' "${M7_T}/real.txt" || true)"
  m7_real_pt="$(grep -c 'crates/.*:[0-9][0-9]* ' "${M7_T}/real.txt" || true)"
  if [ "${m7_real_rc}" = "0" ] && [ "${m7_real_sum}" = "1" ]; then
    ok "${CASE}：④ 真 profdata 报告 rc=0 + SUMMARY（点名 ${m7_real_pt} 处错误形态未覆盖行）"
  else
    ko "${CASE} ④失败：rc=${m7_real_rc} SUMMARY=${m7_real_sum}（stderr: $(head -1 "${M7_T}/real.err")）"
  fi
else
  skipped "TC-M7 ④真 profdata 报告" "profdata 缺失（先跑 gate.sh coverage 产出）；fixture 三态已验，真报告待 coverage 门禁产出后复验"
fi

# ⑤⑥ 期望面「跳过无可执行代码的文件」判据的**双向**守卫（2026-12 修 TC-M7 既有红：
#   `crates/core/src/project/mod.rs` 只有 `pub mod`/`pub use`，LLVM 不生成 region
#   ⇒ 永远不在 SF 集 ⇒ 若算进期望面则 R3 恒假红）。
#   ⑤ 反向对照（**防恒真**）：把**有 `fn` 的文件**从 SF 集里摘掉 ⇒ 必须仍被 R3 抓住
#     （证明「跳过」只对无 fn 文件生效，不是把 R3 关了）。
#   ⑥ 正向：纯重导出文件被跳过时**必须打印文件名**（可诊断，不是静默）。
m7_noexec="${ROOT_DIR}/crates/core/src/project/mod.rs"
m7_hasexec="${ROOT_DIR}/crates/core/src/project/notify.rs"
if [ -f "${m7_noexec}" ] && [ -f "${m7_hasexec}" ]; then
  # ⑤ 有 fn 的文件缺席于 SF ⇒ 必须报「整段漏报」；无 fn 的 mod.rs 缺席则不报
  m7_probe_rc=0
  python3 - "${m7_noexec}" "${m7_hasexec}" <<'PY' >"${M7_T}/probe.txt" 2>&1 || m7_probe_rc=$?
import sys, importlib.util, os
spec = importlib.util.spec_from_file_location("cdr", os.path.join("scripts", "coverage-debt-report.py"))
m = importlib.util.module_from_spec(spec)
# 只取函数定义，不跑 main
src = open("scripts/coverage-debt-report.py", encoding="utf-8").read()
head = src.split("def main(")[0].replace('os.path.dirname(os.path.dirname(os.path.abspath(__file__)))', 'os.getcwd()')
ns = {"__name__": "cdr", "__file__": os.path.abspath("scripts/coverage-debt-report.py")}
exec(compile(head, "cdr", "exec"), ns)
noexec_rel = "crates/core/src/project/mod.rs"
hasexec_rel = "crates/core/src/project/notify.rs"
print("NOEXEC_HAS_EXEC", ns["has_executable_code"](noexec_rel))
print("HASEXEC_HAS_EXEC", ns["has_executable_code"](hasexec_rel))
PY
  m7_noexec_has="$(grep -c '^NOEXEC_HAS_EXEC False$' "${M7_T}/probe.txt" || true)"
  m7_hasexec_has="$(grep -c '^HASEXEC_HAS_EXEC True$' "${M7_T}/probe.txt" || true)"
  if [ "${m7_noexec_has}" = "1" ] && [ "${m7_hasexec_has}" = "1" ]; then
    ok "${CASE}：⑤ 判据双向（无 fn 的 mod.rs ⇒ 跳过；有 fn 的 notify.rs ⇒ 留在期望面，R3 仍生效）"
  else
    ko "${CASE} ⑤失败：noexec_has=${m7_noexec_has} hasexec_has=${m7_hasexec_has}（probe: $(head -3 "${M7_T}/probe.txt")）"
  fi
  # ⑦ `is_test_only_module` 双向（2027-01：`assembly_tests.rs` 是只有 `#[cfg(test)]`
  #   才编的测试文件、LLVM 无 region ⇒ 也在期望面外；它有 `#[test] fn` 所以 ⑤ 的
  #   has_executable_code 拦不住）。防恒真：普通源文件必须返回 False。
  python3 - <<'PYSYM' >"${M7_T}/probe2.txt" 2>&1 || true
import os
src = open("scripts/coverage-debt-report.py", encoding="utf-8").read()
head = src.split("def main(")[0].replace('os.path.dirname(os.path.dirname(os.path.abspath(__file__)))', 'os.getcwd()')
ns = {"__name__": "cdr", "__file__": os.path.abspath("scripts/coverage-debt-report.py")}
exec(compile(head, "cdr", "exec"), ns)
print("TESTONLY_FILE", ns["is_test_only_module"]("crates/runtime/src/assembly_tests.rs"))
print("NORMAL_FILE", ns["is_test_only_module"]("crates/runtime/src/assembly.rs"))
PYSYM
  m7_t1="$(grep -c '^TESTONLY_FILE True$' "${M7_T}/probe2.txt" || true)"
  m7_t2="$(grep -c '^NORMAL_FILE False$' "${M7_T}/probe2.txt" || true)"
  if [ "${m7_t1}" = "1" ] && [ "${m7_t2}" = "1" ]; then
    ok "${CASE}：⑦ 纯测试模块判据双向（assembly_tests.rs ⇒ 跳过；assembly.rs ⇒ 留期望面）"
  else
    ko "${CASE} ⑦失败：t1=${m7_t1} t2=${m7_t2}（probe: $(head -3 "${M7_T}/probe2.txt")）"
  fi
  # ⑥ 跳过时打印文件名（可诊断，非静默）—— 仅真 profdata 存在时跑
  if [ -n "${M7_PROF}" ] && [ -s "${M7_PROF}" ]; then
    m7_skip_ok="$(grep -c '期望面跳过无可执行代码的文件' "${M7_T}/real.err" || true)"
    if [ "${m7_skip_ok}" -ge 1 ]; then
      ok "${CASE}：⑥ 跳过时打印文件名（可诊断，非静默；命中 ${m7_skip_ok} 处）"
    else
      ko "${CASE} ⑥失败：跳过了却无诊断输出（stderr 无「期望面跳过」行）"
    fi
  fi
fi

rm -rf "${M7_T}" 2>/dev/null || true
printf '用例：TC-M7（Issue #170 AC-10：覆盖债务报告双路交叉闭合；单侧篡改红、单路后门拒绝、真 profdata 报告格式校验；期望面跳过无 fn 文件的双向守卫）\n'
# ============================================================ TC-T1-17（负向）
CASE="TC-T1-17"
printf '\n===== %s：注入失败的 conformance 用例 → gate.sh conformance 必须非零；恢复后归零 =====\n' "$CASE"
reset_worktree
CONF_SHA_BEFORE="$(shasum -a 256 "${WT}/${CONF_INJECT_REL}" | awk '{print $1}')"
CONF_SHA_HEAD="$(git -C "$WT" show "HEAD:${CONF_INJECT_REL}" | shasum -a 256 | awk '{print $1}')"
printf '        恢复基线 sha256：工作树=%s｜HEAD=%s\n' "$CONF_SHA_BEFORE" "$CONF_SHA_HEAD"
if [ "$CONF_SHA_BEFORE" = "$CONF_SHA_HEAD" ]; then
  ok "$CASE 注入前工作树文件与 HEAD 逐字一致（sha256 相等 ⇒ 恢复判据可信）"
else
  ko "$CASE 注入前工作树文件与 HEAD 不一致（sha256 不等 ⇒ 恢复判据不可信）"
fi
CONF_BASE="$(cd "$WT" && CARGO_TARGET_DIR="$NEG_TARGET" ./scripts/gate.sh conformance 2>&1)"
RC_CONF_BASE=$?
printf '        注入前: rc=%s｜%s\n' "$RC_CONF_BASE" "$(printf '%s\n' "$CONF_BASE" | grep '^GATE SUMMARY' | tail -n 1)"
if [ "$RC_CONF_BASE" -eq 0 ]; then
  ok "$CASE 注入前 gate.sh conformance rc=0（门禁基线为绿 ⇒ 恢复后的对照可信）"
else
  ko "$CASE 注入前 gate.sh conformance rc=${RC_CONF_BASE}（基线非绿 ⇒ 恢复后归零不构成证据）"
fi
assert_summary "$CONF_BASE" 1 0 0
if inject_conformance_failure; then
  ok "$CASE 已注入必定失败的 conformance 用例（自证见上：标记命中 0→1、#[test] 计数 +1）"
else
  ko "$CASE 注入失败（前提未建立，后续断言不可信）"
fi
CONF_INJ="$(cd "$WT" && CARGO_TARGET_DIR="$NEG_TARGET" ./scripts/gate.sh conformance 2>&1)"
RC_CONF_INJ=$?
printf '        注入后: rc=%s｜%s\n' "$RC_CONF_INJ" "$(printf '%s\n' "$CONF_INJ" | grep '^GATE SUMMARY' | tail -n 1)"
printf '%s\n' "$CONF_INJ" | grep -E "^\[FAIL\] conformance|^NOT IMPLEMENTED|$CONF_INJECT_MARK|CONFORMANCE SUMMARY passed=|^test result:" | sed -e 's/^/        | /'
if [ "$RC_CONF_INJ" -ne 0 ]; then
  ok "$CASE 注入后 gate.sh conformance rc=${RC_CONF_INJ}（≠0 ⇒ 门禁对失败用例真实转红）"
else
  ko "$CASE 注入后 gate.sh conformance 竟 rc=0（门禁恒真／假绿）"
fi
assert_summary "$CONF_INJ" 0 1 0
# 恢复：`reset_worktree`（git checkout）⇒ **逐字还原**（sha256 必须与注入前相等、标记残留必须为 0）
reset_worktree
CONF_SHA_AFTER="$(shasum -a 256 "${WT}/${CONF_INJECT_REL}" | awk '{print $1}')"
CONF_MARK_AFTER="$(grep -c "$CONF_INJECT_MARK" "${WT}/${CONF_INJECT_REL}" || true)"
printf '        恢复后 sha256=%s（期望 = 注入前 %s）｜残留标记=%s（期望 0）\n' "$CONF_SHA_AFTER" "$CONF_SHA_BEFORE" "$CONF_MARK_AFTER"
assert_eq "$CONF_SHA_BEFORE" "$CONF_SHA_AFTER" "恢复后 sha256 逐字还原"
assert_eq "0" "$CONF_MARK_AFTER" "恢复后注入标记残留数"
CONF_RESTORE="$(cd "$WT" && CARGO_TARGET_DIR="$NEG_TARGET" ./scripts/gate.sh conformance 2>&1)"
RC_CONF_RESTORE=$?
printf '        恢复后: rc=%s｜%s\n' "$RC_CONF_RESTORE" "$(printf '%s\n' "$CONF_RESTORE" | grep '^GATE SUMMARY' | tail -n 1)"
if [ "$RC_CONF_RESTORE" -eq 0 ] && printf '%s\n' "$CONF_RESTORE" | grep -q '^\[PASS\] conformance'; then
  ok "$CASE 恢复后 gate.sh conformance rc=0（注入红 / 恢复绿 ⇒ 非恒真）"
else
  ko "$CASE 恢复后 gate.sh conformance rc=${RC_CONF_RESTORE}（未归绿）"
fi
assert_summary "$CONF_RESTORE" 1 0 0
reset_worktree

# ============================================================ TC-AC3-3（负向）
CASE="TC-AC3-3"
printf '\n===== %s：人为令 cargo test 失败 → gate.sh unit 必须计为 failed =====\n' "$CASE"
reset_worktree
cat >>"${WT}/crates/host/src/lib.rs" <<'EOF'

#[cfg(test)]
mod injected_failure {
    #[test]
    fn injected() {
        panic!("TC-AC3-3 注入的失败用例");
    }
}
EOF
if grep -q 'injected_failure' "${WT}/crates/host/src/lib.rs"; then
  printf '        · 失败用例已注入 crates/host/src/lib.rs ✓\n'
else
  ko "$CASE 注入失败（补丁未生效，后续断言不可信）"
fi
OUT_AC3="$(cd "$WT" && CARGO_TARGET_DIR="$NEG_TARGET" ./scripts/gate.sh unit 2>&1)"
RC_AC3=$?
printf '        输出尾行: %s\n' "$(printf '%s\n' "$OUT_AC3" | grep -E '^GATE SUMMARY|^\[FAIL\]|^\[PASS\]' | tr '\n' ' ')"
if [ "$RC_AC3" -ne 0 ]; then
  ok "$CASE gate.sh unit 返回非零（退出码 ${RC_AC3}）"
else
  ko "$CASE gate.sh unit 竟返回 0（失败未被检出）"
fi
assert_summary "$OUT_AC3" 0 1 0
if printf '%s\n' "$OUT_AC3" | grep -q '^NOT IMPLEMENTED'; then
  ko "$CASE 失败被误判为 not_implemented（三态未区分）"
else
  ok "$CASE 失败未被误判为 not_implemented（三态可区分）"
fi
reset_worktree

# ============================================================ TC-AC3-4（负向）
CASE="TC-AC3-4"
printf '\n===== %s：ci-check 的 allow 配对判定只认「真属性行」——注释提及不得误判（§18 假阳回归锁）=====\n' "$CASE"
# 口径（scripts/gate.sh::run_ci_check）：
#   · 属性侧 = **锚定真属性行** `^[[:space:]]*#!\[allow\(dead_code\)\]`；
#   · TODO 侧 = **子串**（`TODO(remove-allow)` 本身就是**注释约定**，无法锚定到代码构造）。
# 三组共用**同一文件 + 同一字符串**，只改「前缀形态」⇒ 行为必须可分（否则属恒真/恒假）。
AC34_REL="crates/protocol/src/frame.rs"
AC34_FILE="${WT}/${AC34_REL}"
AC34_ATTR_RE='^[[:space:]]*#!\[allow\(dead_code\)\]'
AC34_SUB_RE='#!\[allow\(dead_code\)\]'
AC34_TODO_RE='TODO\(remove-allow\)'

ac34_hits() { # $1=文件 $2=正则 → 命中行数（无命中 ⇒ 0）
  grep -cE "$2" "$1" 2>/dev/null || true
}
ac34_triple() { # $1=ci-check 输出 $2=字段名 → 数值
  printf '%s\n' "$1" | grep 'ALLOW-LIST  files=' | tail -n 1 | sed -n "s/.*$2=\([0-9][0-9]*\).*/\1/p"
}
ac34_ci() { # 在 worktree 内跑 ci-check ⇒ 写全局 AC34_RC / AC34_OUT
  AC34_OUT="$(cd "$WT" && ./scripts/gate.sh ci-check 2>&1)"
  AC34_RC=$?
}
ac34_prepend() { # $1=文件 $2=要前置的文本（`\n` 会被解释为换行）
  local tmp="$1.ac34tmp"
  printf '%b' "$2" >"${tmp}" || return 1
  cat "$1" >>"${tmp}" || return 1
  mv "${tmp}" "$1"
}

reset_worktree
AC34_SHA_BASE="$(shasum -a 256 "${AC34_FILE}" | awk '{print $1}')"
printf '        靶文件 = %s（sha256 基线 = %s）\n' "$AC34_REL" "$AC34_SHA_BASE"
printf '        注入前命中数：锚定属性=%s（期望 0）｜未锚定子串=%s（期望 0）｜TODO=%s（期望 0）\n' \
  "$(ac34_hits "${AC34_FILE}" "$AC34_ATTR_RE")" "$(ac34_hits "${AC34_FILE}" "$AC34_SUB_RE")" "$(ac34_hits "${AC34_FILE}" "$AC34_TODO_RE")"
if [ "$(ac34_hits "${AC34_FILE}" "$AC34_ATTR_RE")" = "0" ] && [ "$(ac34_hits "${AC34_FILE}" "$AC34_SUB_RE")" = "0" ] &&
  [ "$(ac34_hits "${AC34_FILE}" "$AC34_TODO_RE")" = "0" ]; then
  ok "$CASE 靶文件注入前既无该属性也无 TODO（三组注入的对照前提成立）"
else
  ko "$CASE 靶文件已含属性/子串/TODO ⇒ 对照前提不成立（应换靶文件）"
fi
ac34_ci
AC34_BASE_RC=$AC34_RC
AC34_BASE_FILES="$(ac34_triple "$AC34_OUT" files)"
AC34_BASE_TODO="$(ac34_triple "$AC34_OUT" todo_marker)"
AC34_BASE_UNPAIRED="$(ac34_triple "$AC34_OUT" unpaired)"
printf '        基线（未注入）：rc=%s｜files/todo/unpaired=%s/%s/%s\n' \
  "$AC34_BASE_RC" "$AC34_BASE_FILES" "$AC34_BASE_TODO" "$AC34_BASE_UNPAIRED"
if [ "$AC34_BASE_RC" -eq 0 ] && [ "$AC34_BASE_UNPAIRED" = "0" ] && [ -n "$AC34_BASE_FILES" ]; then
  ok "$CASE 基线（未注入）：ci-check rc=0 且 unpaired=0（三组注入的对照可信）"
else
  ko "$CASE 基线（未注入）：ci-check rc=${AC34_BASE_RC} / unpaired=${AC34_BASE_UNPAIRED} ⇒ 对照不可信"
fi

# ---- (i) 真属性行 + **无** TODO ⇒ 必须仍 rc=1（不得降低检出力）
ac34_prepend "${AC34_FILE}" '#![allow(dead_code)]\n'
printf '        (i) 注入后命中数：锚定属性=%s（期望 1）｜未锚定子串=%s（期望 1）｜TODO=%s（期望 0）｜注入首行原文=[%s]\n' \
  "$(ac34_hits "${AC34_FILE}" "$AC34_ATTR_RE")" "$(ac34_hits "${AC34_FILE}" "$AC34_SUB_RE")" \
  "$(ac34_hits "${AC34_FILE}" "$AC34_TODO_RE")" "$(sed -n '1p' "${AC34_FILE}")"
ac34_ci
AC34_I_RC=$AC34_RC
printf '        (i) ci-check rc=%s｜files/todo/unpaired=%s/%s/%s\n' "$AC34_I_RC" \
  "$(ac34_triple "$AC34_OUT" files)" "$(ac34_triple "$AC34_OUT" todo_marker)" "$(ac34_triple "$AC34_OUT" unpaired)"
if [ "$AC34_I_RC" -ne 0 ]; then
  ok "$CASE (i) 真属性且无 TODO ⇒ ci-check rc=${AC34_I_RC}（非零，检出力未削弱）"
else
  ko "$CASE (i) 真属性且无 TODO 竟 rc=0（检出力被削弱）"
fi
assert_eq "$((AC34_BASE_FILES + 1))" "$(ac34_triple "$AC34_OUT" files)" "(i) allow 检出数（基线 +1）"
assert_eq "$((AC34_BASE_UNPAIRED + 1))" "$(ac34_triple "$AC34_OUT" unpaired)" "(i) unpaired（基线 +1）"
if printf '%s\n' "$AC34_OUT" | grep -qF "${AC34_REL}"; then
  ok "$CASE (i) 失败指名靶文件 ${AC34_REL}"
else
  ko "$CASE (i) 未指名靶文件（${AC34_REL}）"
fi
reset_worktree
assert_eq "$AC34_SHA_BASE" "$(shasum -a 256 "${AC34_FILE}" | awk '{print $1}')" "(i) 恢复后 sha256 逐字还原"

# ---- (ii) 仅**注释提及**该字符串且无 TODO ⇒ 必须 rc=0（★本次假阳的回归锁）
ac34_prepend "${AC34_FILE}" '//! 注：曾含 #![allow(dead_code)]（**仅注释提及**；TC-AC3-4 注入）\n'
printf '        (ii) 注入后命中数：锚定属性=%s（期望 0）｜未锚定子串=%s（期望 1 ⇒ 字符串确实存在）｜TODO=%s（期望 0）｜注入首行原文=[%s]\n' \
  "$(ac34_hits "${AC34_FILE}" "$AC34_ATTR_RE")" "$(ac34_hits "${AC34_FILE}" "$AC34_SUB_RE")" \
  "$(ac34_hits "${AC34_FILE}" "$AC34_TODO_RE")" "$(sed -n '1p' "${AC34_FILE}")"
ac34_ci
AC34_II_RC=$AC34_RC
printf '        (ii) ci-check rc=%s｜files/todo/unpaired=%s/%s/%s\n' "$AC34_II_RC" \
  "$(ac34_triple "$AC34_OUT" files)" "$(ac34_triple "$AC34_OUT" todo_marker)" "$(ac34_triple "$AC34_OUT" unpaired)"
if [ "$AC34_II_RC" -eq 0 ]; then
  ok "$CASE (ii) 仅注释提及 ⇒ ci-check rc=0（假阳已消除；同文件同字符串而 (i) 为 rc=${AC34_I_RC} ⇒ 判据有鉴别力）"
else
  ko "$CASE (ii) 仅注释提及 ⇒ ci-check rc=${AC34_II_RC}（仍假阳）"
fi
assert_eq "$AC34_BASE_FILES" "$(ac34_triple "$AC34_OUT" files)" "(ii) allow 检出数（= 基线：注释不计入）"
assert_eq "$AC34_BASE_UNPAIRED" "$(ac34_triple "$AC34_OUT" unpaired)" "(ii) unpaired（= 基线）"
if printf '%s\n' "$AC34_OUT" | grep -qF "${AC34_REL}"; then
  ko "$CASE (ii) 靶文件仍被列入 ALLOW-LIST（注释被误判为真属性）"
else
  ok "$CASE (ii) 靶文件未被列入 ALLOW-LIST（注释不被当作真属性）"
fi
reset_worktree
assert_eq "$AC34_SHA_BASE" "$(shasum -a 256 "${AC34_FILE}" | awk '{print $1}')" "(ii) 恢复后 sha256 逐字还原"

# ---- (iii) 真属性 + TODO ⇒ rc=0（合法配对不得误判）
ac34_prepend "${AC34_FILE}" '#![allow(dead_code)]\n// TODO(remove-allow): TC-AC3-4 注入的配对标记\n'
printf '        (iii) 注入后命中数：锚定属性=%s（期望 1）｜未锚定子串=%s（期望 1）｜TODO=%s（期望 1）｜注入首行原文=[%s]｜次行原文=[%s]\n' \
  "$(ac34_hits "${AC34_FILE}" "$AC34_ATTR_RE")" "$(ac34_hits "${AC34_FILE}" "$AC34_SUB_RE")" \
  "$(ac34_hits "${AC34_FILE}" "$AC34_TODO_RE")" "$(sed -n '1p' "${AC34_FILE}")" "$(sed -n '2p' "${AC34_FILE}")"
ac34_ci
AC34_III_RC=$AC34_RC
printf '        (iii) ci-check rc=%s｜files/todo/unpaired=%s/%s/%s\n' "$AC34_III_RC" \
  "$(ac34_triple "$AC34_OUT" files)" "$(ac34_triple "$AC34_OUT" todo_marker)" "$(ac34_triple "$AC34_OUT" unpaired)"
if [ "$AC34_III_RC" -eq 0 ]; then
  ok "$CASE (iii) 真属性 + TODO（配对）⇒ ci-check rc=0（合法配对不误判）"
else
  ko "$CASE (iii) 真属性 + TODO ⇒ ci-check rc=${AC34_III_RC}（合法配对被误判）"
fi
assert_eq "$((AC34_BASE_FILES + 1))" "$(ac34_triple "$AC34_OUT" files)" "(iii) allow 检出数（基线 +1：真属性仍被检出）"
assert_eq "$((AC34_BASE_TODO + 1))" "$(ac34_triple "$AC34_OUT" todo_marker)" "(iii) todo_marker（基线 +1）"
assert_eq "$AC34_BASE_UNPAIRED" "$(ac34_triple "$AC34_OUT" unpaired)" "(iii) unpaired（= 基线）"
if printf '%s\n' "$AC34_OUT" | grep -qF "${AC34_REL}"; then
  ok "$CASE (iii) 靶文件被列入 ALLOW-LIST（真属性被看见）"
else
  ko "$CASE (iii) 靶文件未列入 ALLOW-LIST（真属性被漏检）"
fi
reset_worktree
AC34_SHA_AFTER="$(shasum -a 256 "${AC34_FILE}" | awk '{print $1}')"
printf '        三组恢复后：sha256=%s（期望 = 基线 %s）｜残留「属性/子串」命中数=%s（期望 0）｜残留 tmp 文件数=%s（期望 0）\n' \
  "$AC34_SHA_AFTER" "$AC34_SHA_BASE" "$(ac34_hits "${AC34_FILE}" "$AC34_SUB_RE")" "$(find "${WT}" -name '*.ac34tmp' | wc -l | tr -d '[:space:]')"
assert_eq "$AC34_SHA_BASE" "$AC34_SHA_AFTER" "(iii) 恢复后 sha256 逐字还原"
assert_eq "0" "$(git -C "$WT" status --porcelain | wc -l | tr -d '[:space:]')" "恢复后临时 worktree 无残留改动"
reset_worktree

# ---------------------------------------------- TC-AC4-2 补充：清单漂移必非零
CASE="TC-AC4-2-S1（补充）"
printf '\n===== %s：排除清单缺项/多项 → check-coverage-ignore.sh 必须非零并打印差异 =====\n' "$CASE"
reset_worktree
BASE_AC4_OUT="$(cd "$WT" && ./scripts/check-coverage-ignore.sh 2>&1)"
RC_AC4_BASE=$?
printf '%s\n' "$BASE_AC4_OUT" | sed -e 's/^/        | /'
if [ "$RC_AC4_BASE" -eq 0 ]; then
  ok "$CASE 未篡改时返回 0"
else
  ko "$CASE 未篡改时已非零（基线不可信）"
fi
# 「多项」：多加一行正则
printf '/extra-ignore-regex/\n' >>"${WT}/scripts/coverage-ignore.txt"
EXTRA_OUT="$(cd "$WT" && ./scripts/check-coverage-ignore.sh 2>&1)"
RC_AC4_EXTRA=$?
if [ "$RC_AC4_EXTRA" -ne 0 ] && printf '%s\n' "$EXTRA_OUT" | grep -q '^+'; then
  ok "$CASE 多项 → 非零（退出码 ${RC_AC4_EXTRA}）并打印 + 差异行"
else
  ko "$CASE 多项未被检出（退出码 ${RC_AC4_EXTRA}）"
fi
# 「缺项」：删掉一行已登记正则
reset_worktree
grep -v -F '/OUT_DIR/' "${WT}/scripts/coverage-ignore.txt" >"${WT}/scripts/coverage-ignore.txt.tmp" &&
  mv "${WT}/scripts/coverage-ignore.txt.tmp" "${WT}/scripts/coverage-ignore.txt"
MISS_OUT="$(cd "$WT" && ./scripts/check-coverage-ignore.sh 2>&1)"
RC_AC4_MISS=$?
if [ "$RC_AC4_MISS" -ne 0 ] && printf '%s\n' "$MISS_OUT" | grep -q '^-'; then
  ok "$CASE 缺项 → 非零（退出码 ${RC_AC4_MISS}）并打印 - 差异行"
else
  ko "$CASE 缺项未被检出（退出码 ${RC_AC4_MISS}）"
fi
reset_worktree

# --------------------------------------------------- 结束断言：原工作区未被污染
CASE="工作区清洁"
printf '\n===== %s：原工作区 git status --porcelain 必须为空 =====\n' "$CASE"
if [ -z "$(git -C "$ROOT_DIR" status --porcelain)" ]; then
  ok "$CASE 原工作区未被污染（git status --porcelain 为空）"
else
  ko "$CASE 原工作区被污染"
  git -C "$ROOT_DIR" status --porcelain | sed -e 's/^/        | /'
fi

# ★TT-step3：n57_nument 自 span 上提（span 在开源检出下被守卫跳过；TC-G-2 仍需它）
n57_nument() { # $1=任意字符串 → stdout=非负整数（非数值/空 → 0；判定在外层，绝不静默）
  case "${1:-}" in
  '' | *[!0-9]*) printf '0\n' ;;
  *) printf '%s\n' "$1" ;;
  esac
}

# ============================================================================
# ★开源检出守卫（open-source guard）
if [ "${INTERNAL_DOCS_PRESENT}" -eq 0 ]; then
  na "Issue #8/#14/#17/#23/#26/#35/#32/#39/#47/#54/#53/#59/#57/#60/#64/#65（标准同步/台账/文档机械断言，真源 docs/agents/** + docs/tasks/**）" "内部流程文档缺席（docs/agents/** 不随开源仓库分发）→ 判据不适用"
else
# Issue #8 —— 标准同步 / 漂移检查：负向与回归用例（全部在临时 PI_AGENT_DIR 内）
# ============================================================================
printf '\n── Issue #8: 标准同步与漂移检查 ──\n'
STD_TMP="$(mktemp -d)" || {
  printf 'ERROR: mktemp 失败\n' >&2
  exit 1
}
STD_AGENT="${STD_TMP}/agent"
mkdir -p "$STD_AGENT"
SYNC="${ROOT_DIR}/scripts/sync-standard.sh"
DRIFT="${ROOT_DIR}/scripts/check-standard-drift.sh"

# TC-8-1 正向：同步到空全局目录，随后零漂移
if PI_AGENT_DIR="$STD_AGENT" "$SYNC" >"$STD_TMP/s1.log" 2>&1 &&
  PI_AGENT_DIR="$STD_AGENT" "$DRIFT" >"$STD_TMP/d1.log" 2>&1; then
  ok "TC-8-1 同步 + 零漂移（正向，防哑巴门禁）"
else
  ko "TC-8-1 同步 + 零漂移（见 $STD_TMP/s1.log）"
fi

# TC-8-2 篡改全局副本 → 必须非零且指名文件
# ★埋障点 = map 右列（机械派生）：#72 方案 a 后 dst 同深度（templates/ 保留）；
#   旧布局路径 `docs/agents/workflow.md` 已非安装物，篡改它 = 埋在真空 ⇒ 静默失效（#87 族a）。
printf '\n> tampered-by-negative-test\n' >>"$STD_AGENT/$G_DST_WF"
if PI_AGENT_DIR="$STD_AGENT" "$DRIFT" >"$STD_TMP/d2.log" 2>&1; then
  ko "TC-8-2 篡改必须被检出"
elif grep -qF "DRIFT: $G_DST_WF" "$STD_TMP/d2.log"; then
  ok "TC-8-2 篡改必须被检出（且指名文件）"
else
  ko "TC-8-2 篡改被检出但未指名文件"
fi

# TC-8-3 缺真源 → 非零
printf 'docs/agents/__not_exist__.md\tdocs/agents/x.md\n' >"$STD_TMP/map-missing.txt"
if STANDARD_MAP="$STD_TMP/map-missing.txt" PI_AGENT_DIR="$STD_AGENT" "$DRIFT" >"$STD_TMP/d3.log" 2>&1; then
  ko "TC-8-3 缺真源必须非零"
elif grep -q '真源缺失' "$STD_TMP/d3.log"; then
  ok "TC-8-3 缺真源必须非零"
else
  ko "TC-8-3 缺真源非零但无「真源缺失」提示"
fi

# TC-8-4 空映射（仅注释）→ 非零（fail-closed，防空转假绿）
printf '# only comments\n' >"$STD_TMP/map-empty.txt"
if STANDARD_MAP="$STD_TMP/map-empty.txt" PI_AGENT_DIR="$STD_AGENT" "$DRIFT" >"$STD_TMP/d4.log" 2>&1; then
  ko "TC-8-4 空映射必须非零"
elif grep -q '无有效条目' "$STD_TMP/d4.log"; then
  ok "TC-8-4 空映射必须非零（fail-closed）"
else
  ko "TC-8-4 空映射非零但无「无有效条目」提示"
fi

# TC-8-5 --dry-run 不得写盘
STD2="$(mktemp -d)/agent" || {
  printf 'ERROR: mktemp 失败\n' >&2
  exit 1
}
mkdir -p "$STD2"
PI_AGENT_DIR="$STD2" "$SYNC" --dry-run >"$STD_TMP/s5.log" 2>&1 || true
if [ -z "$(find "$STD2" -type f 2>/dev/null | head -n 1)" ]; then
  ok "TC-8-5 --dry-run 不写盘"
else
  ko "TC-8-5 --dry-run 写了盘"
fi

# TC-8-6 幂等：第二次同步应报「无变更」且文件不变
PI_AGENT_DIR="$STD_AGENT" "$SYNC" >/dev/null 2>&1
H1="$(find "$STD_AGENT" -type f -not -name '.standard-version' -print0 | sort -z | xargs -0 shasum | shasum | awk '{print $1}')"
PI_AGENT_DIR="$STD_AGENT" "$SYNC" >"$STD_TMP/s6.log" 2>&1
H2="$(find "$STD_AGENT" -type f -not -name '.standard-version' -print0 | sort -z | xargs -0 shasum | shasum | awk '{print $1}')"
if grep -q '无变更' "$STD_TMP/s6.log" && [ "$H1" = "$H2" ]; then
  ok "TC-8-6 幂等（第二次无变更且内容不变）"
else
  ko "TC-8-6 幂等失败"
fi

# TC-8-7 ★ 未提交/未跟踪的真源必须拒绝同步（F3：提交级溯源）
#   m3（S7）：改在**临时 worktree** 内造未跟踪文件，不污染真实工作区
WT1="$STD_TMP/wt1"
if git -C "$ROOT_DIR" worktree add --detach "$WT1" HEAD >/dev/null 2>&1; then
  printf 'x\n' >"$WT1/docs/agents/.tmp-untracked-negtest.md"
  printf 'docs/agents/.tmp-untracked-negtest.md\tdocs/agents/.tmp-x.md\n' >"$STD_TMP/map-untracked.txt"
  if STANDARD_MAP="$STD_TMP/map-untracked.txt" PI_AGENT_DIR="$STD_AGENT" "$WT1/scripts/sync-standard.sh" >"$STD_TMP/s7.log" 2>&1; then
    ko "TC-8-7 未跟踪真源必须拒绝同步（无提交级溯源）"
  elif grep -q '不在 HEAD' "$STD_TMP/s7.log"; then
    ok "TC-8-7 未跟踪真源必须拒绝同步（fail-closed，且不污染真实工作区）"
  else
    ko "TC-8-7 被拒绝但原因不是「不在 HEAD」"
  fi
  git -C "$ROOT_DIR" worktree remove --force "$WT1" >/dev/null 2>&1 || true
else
  ko "TC-8-7 无法建立临时 worktree"
fi

# TC-8-8 全局目录不存在 → 非零
if PI_AGENT_DIR="${STD_TMP}/__no_such_dir__" "$DRIFT" >"$STD_TMP/d8.log" 2>&1; then
  ko "TC-8-8 全局目录不存在必须非零"
else
  ok "TC-8-8 全局目录不存在必须非零"
fi

# TC-8-9 gate 口径一致：STANDARD_MAP 被 probe_standard 识别（空映射 → NOT IMPLEMENTED）
if STANDARD_MAP="$STD_TMP/map-empty.txt" PI_AGENT_DIR="$STD_AGENT" "$ROOT_DIR/scripts/gate.sh" standard >"$STD_TMP/g9.log" 2>&1; then
  ko "TC-8-9 空映射时 gate.sh standard 必须非零"
elif grep -q 'NOT IMPLEMENTED' "$STD_TMP/g9.log"; then
  ok "TC-8-9 空映射 → gate 判为 NOT IMPLEMENTED（三态与 STANDARD_MAP 口径一致）"
else
  ko "TC-8-9 gate 非零但未判为 NOT IMPLEMENTED"
fi

# TC-8-10 备份真实产生且可恢复
BACKUP_DIR="$(find "$STD_AGENT" -maxdepth 1 -type d -name '.standard-backup-*' 2>/dev/null | sort | tail -n 1)"
if [ -n "$BACKUP_DIR" ] && [ -n "$(find "$BACKUP_DIR" -type f 2>/dev/null | head -n 1)" ]; then
  ok "TC-8-10 同步前自动备份已产生且非空"
else
  ko "TC-8-10 未产生备份目录或备份为空"
fi

# ── S7 findings 负向用例（B1 路径穿越 / M1 末行无换行 / M2 原子性 /
#    m1 备份唯一 / m2 符号链接真源）─────────────────────────────────────────
STD3="$STD_TMP/agent3"
mkdir -p "$STD3"
STD5="$STD_TMP/agent5"
mkdir -p "$STD5"
ESC_ROOT="$STD_TMP/escape-root"
STD6="$ESC_ROOT/agent"
mkdir -p "$STD6"

evil_case() { # $1=名称 $2=映射文件
  if STANDARD_MAP="$2" PI_AGENT_DIR="$STD6" "$SYNC" >"$STD_TMP/evil.log" 2>&1; then
    ko "$1 必须被拒绝"
  elif grep -q 'ERROR' "$STD_TMP/evil.log"; then
    ok "$1 必须被拒绝"
  else
    ko "$1 非零但无 ERROR 说明"
  fi
}
printf 'docs/agents/templates/roles.md\t../ESCAPE.txt\n' >"$STD_TMP/map-e11.txt"
evil_case "TC-8-11 dst=../ 穿越" "$STD_TMP/map-e11.txt"
printf 'docs/agents/templates/roles.md\t../../DEEP.txt\n' >"$STD_TMP/map-e12.txt"
evil_case "TC-8-12 dst=../../ 深穿越" "$STD_TMP/map-e12.txt"
printf 'docs/agents/templates/roles.md\tdocs/agents/x.md\textra\n' >"$STD_TMP/map-e13.txt"
evil_case "TC-8-13 dst 含第三列 TAB" "$STD_TMP/map-e13.txt"
printf '/etc/hosts\tdocs/agents/x.md\n' >"$STD_TMP/map-e14.txt"
evil_case "TC-8-14 src 绝对路径" "$STD_TMP/map-e14.txt"
if [ -e "$ESC_ROOT/ESCAPE.txt" ] || [ -e "$STD_TMP/DEEP.txt" ]; then
  ko "TC-8-11/12 逃逸文件被创建"
else
  ok "TC-8-11/12 未在全局目录外创建任何文件"
fi
# drift 侧同样不得越界读
if STANDARD_MAP="$STD_TMP/map-e11.txt" PI_AGENT_DIR="$STD6" "$DRIFT" >"$STD_TMP/d11.log" 2>&1; then
  ko "TC-8-11b drift 侧必须拒绝越界 dst"
elif grep -q 'ERROR' "$STD_TMP/d11.log"; then
  ok "TC-8-11b drift 侧拒绝越界 dst（不越界读）"
else
  ko "TC-8-11b drift 非零但无 ERROR 说明"
fi

# TC-8-15 ★ M1：映射末行无换行也必须被检查到
{
  printf 'docs/agents/templates/workflow.md\tdocs/agents/templates/workflow.md\n'
  printf 'docs/agents/templates/roles.md\tdocs/agents/templates/roles.md'
} >"$STD_TMP/map-nonl.txt"
STANDARD_MAP="$STD_TMP/map-nonl.txt" PI_AGENT_DIR="$STD3" "$SYNC" >/dev/null 2>&1
printf '\n> tamper-last-line\n' >>"$STD3/docs/agents/templates/roles.md"
if STANDARD_MAP="$STD_TMP/map-nonl.txt" PI_AGENT_DIR="$STD3" "$DRIFT" >"$STD_TMP/d15.log" 2>&1; then
  ko "TC-8-15 末行无换行被静默跳过（M1 未修）"
elif grep -q 'DRIFT: docs/agents/templates/roles.md' "$STD_TMP/d15.log"; then
  ok "TC-8-15 末行无换行仍被检查到（M1 已修）"
else
  ko "TC-8-15 非零但未指名末行文件"
fi
STANDARD_MAP="$STD_TMP/map-nonl.txt" PI_AGENT_DIR="$STD3" "$SYNC" >/dev/null 2>&1
if STANDARD_MAP="$STD_TMP/map-nonl.txt" PI_AGENT_DIR="$STD3" "$DRIFT" 2>&1 | grep -q 'OK（2 个文件'; then
  ok "TC-8-15b 覆盖数含末行条目（2/2）"
else
  ko "TC-8-15b 覆盖数未含末行条目"
fi

# TC-8-16 ★ M2：拒绝同步必须原子（校验先于写盘）
STD4="$STD_TMP/agent4"
mkdir -p "$STD4/docs/agents"
printf 'ORIGINAL\n' >"$STD4/docs/agents/workflow.md"
{
  printf 'docs/agents/templates/roles.md\tdocs/agents/roles.md\n'
  printf 'docs/agents/templates/workflow.md\t../escape.md\n'
} >"$STD_TMP/map-atomic.txt"
rc16=0
STANDARD_MAP="$STD_TMP/map-atomic.txt" PI_AGENT_DIR="$STD4" "$SYNC" >"$STD_TMP/s16.log" 2>&1 || rc16=$?
if [ "$rc16" -ne 0 ] && [ "$(cat "$STD4/docs/agents/workflow.md")" = "ORIGINAL" ]; then
  ok "TC-8-16 拒绝同步是原子的（校验先于写盘）"
else
  ko "TC-8-16 非原子：拒绝前已改写文件（rc=${rc16}）"
fi

# TC-8-17 ★ m2：已提交的符号链接真源必须被拒绝（清单哈希会失真）
WT2="$STD_TMP/wt2"
if git -C "$ROOT_DIR" worktree add --detach "$WT2" HEAD >/dev/null 2>&1; then
  ln -s templates/roles.md "$WT2/docs/agents/rollink.md"
  git -C "$WT2" add docs/agents/rollink.md
  git -C "$WT2" -c user.name=soxbot-negative-test -c user.email=negative-test@example.invalid commit -q -m "tmp symlink for negative test"
  printf 'docs/agents/rollink.md\tdocs/agents/rollink.md\n' >"$STD_TMP/map-link.txt"
  if STANDARD_MAP="$STD_TMP/map-link.txt" PI_AGENT_DIR="$STD3" "$WT2/scripts/sync-standard.sh" >"$STD_TMP/s17.log" 2>&1; then
    ko "TC-8-17 已提交符号链接真源必须被拒绝"
  elif grep -q '符号链接' "$STD_TMP/s17.log"; then
    ok "TC-8-17 已提交符号链接真源必须被拒绝"
  else
    ko "TC-8-17 被拒但原因不是符号链接"
  fi
  git -C "$ROOT_DIR" worktree remove --force "$WT2" >/dev/null 2>&1 || true
else
  ko "TC-8-17 无法建立临时 worktree"
fi

# TC-8-18 ★ m1：同秒多次覆盖性同步必须产生独立备份
STANDARD_MAP="$STD_TMP/map-nonl.txt" PI_AGENT_DIR="$STD5" "$SYNC" >/dev/null 2>&1
printf '\n> v2\n' >>"$STD5/docs/agents/templates/workflow.md"
STANDARD_MAP="$STD_TMP/map-nonl.txt" PI_AGENT_DIR="$STD5" "$SYNC" >/dev/null 2>&1
printf '\n> v3\n' >>"$STD5/docs/agents/templates/workflow.md"
STANDARD_MAP="$STD_TMP/map-nonl.txt" PI_AGENT_DIR="$STD5" "$SYNC" >/dev/null 2>&1
n18="$(find "$STD5" -maxdepth 1 -type d -name '.standard-backup-*' | wc -l | tr -d ' ')"
if [ "$n18" -ge 2 ]; then
  ok "TC-8-18 同秒多次同步产生独立备份（n=${n18}）"
else
  ko "TC-8-18 备份目录被复用（n=${n18}）"
fi

rm -rf "$STD_TMP" "$(dirname "$STD2")" 2>/dev/null || true

# ============================================================================
# Issue #14 —— 标准机制补全：A1–A6 / B1–B7 / C1 的行为用例（临时 PI_AGENT_DIR）
# ============================================================================
printf '\n── Issue #14: 标准机制补全 ──\n'
T14="$(mktemp -d)" || {
  printf 'ERROR: mktemp 失败\n' >&2
  exit 1
}
AG14="$T14/agent"
mkdir -p "$AG14"
SYNC14="$ROOT_DIR/scripts/sync-standard.sh"
PI_AGENT_DIR="$AG14" "$SYNC14" >"$T14/install.log" 2>&1
rc14=$?

# TC-14-1 manifest 基线（相对路径 + sha256 + repo_head）
# ★期望值**现算**（AC-3②）：manifest 应列出的文件数 = standard-map.txt 的条目数（**禁止写死字面量**）。
#   守卫：映射读不到（=0）⇒ 直接 FAIL，避免 0==0 的**假绿**。
n14exp=$(grep -cve '^[[:space:]]*$' -e '^[[:space:]]*#' "$ROOT_DIR/scripts/standard-map.txt" 2>/dev/null || printf 0)
n1=$(awk -F'\t' '$1=="file"{c++} END{print c+0}' "$AG14/.standard-version" 2>/dev/null)
h1=$(grep -c '^repo_head=' "$AG14/.standard-version" 2>/dev/null)
if [ "$rc14" -eq 0 ] && [ "${n14exp:-0}" -ge 1 ] && [ "${n1:-0}" -eq "${n14exp:-0}" ] && [ "${h1:-0}" -eq 1 ]; then
  ok "TC-14-1 manifest 基线（$n1 个文件 = 映射条目 ${n14exp:-未取到} + repo_head）"
else
  ko "TC-14-1 manifest 基线（rc=$rc14 n=${n1:-?} 现算期望=${n14exp:-未取到} h=${h1:-?}）"
fi

# TC-14-4 版本唯一来源 = 源仓 HEAD
want14=$(git -C "$ROOT_DIR" rev-parse HEAD)
got14=$(sed -n 's/^repo_head=//p' "$AG14/.standard-version" 2>/dev/null)
if [ "$want14" = "$got14" ]; then ok "TC-14-4 版本来源 = 源仓 HEAD"; else ko "TC-14-4 版本来源（want=$want14 got=${got14}）"; fi

# TC-14-5 哈希可复算（对提交对象取哈希）
dst14=$(awk -F'\t' '$1=="file"{print $2; exit}' "$AG14/.standard-version" 2>/dev/null)
src14=$(awk -F'\t' -v d="$dst14" '$2==d{print $1; exit}' "$ROOT_DIR/scripts/standard-map.txt")
sha_doc=$(awk -F'\t' -v d="$dst14" '$1=="file"&&$2==d{print $3}' "$AG14/.standard-version" 2>/dev/null)
sha_calc=$(git -C "$ROOT_DIR" show "HEAD:$src14" 2>/dev/null | shasum -a 256 | awk '{print $1}')
if [ -n "$sha_doc" ] && [ "$sha_doc" = "$sha_calc" ]; then
  ok "TC-14-5 哈希可复算（${dst14}）"
else
  ko "TC-14-5 哈希不可复算（${dst14}）"
fi

# TC-14-7 四路径（含 docs/principles/red-lines.md）
if [ -f "$AG14/AGENTS.md" ] && [ -d "$AG14/docs/agents" ] && [ -f "$AG14/docs/principles/red-lines.md" ] && [ -d "$AG14/agents" ]; then
  ok "TC-14-7 四路径齐备（含 docs/principles/red-lines.md）"
else
  ko "TC-14-7 四路径不齐备"
fi

# TC-14-18 角色逐对一致（B2）
r18=0
for f in "$ROOT_DIR"/.pi/agents/*.md; do cmp -s "$f" "$AG14/agents/$(basename "$f")" || r18=1; done
if [ "$r18" -eq 0 ]; then ok "TC-14-18 .pi/agents 与 agents/ 逐对一致（B2）"; else ko "TC-14-18 角色逐对不一致"; fi

# TC-14-10 gate.sh standard（临时全局目录）
if PI_AGENT_DIR="$AG14" "$ROOT_DIR/scripts/gate.sh" standard >/dev/null 2>&1; then
  ok "TC-14-10 gate.sh standard（临时目录）通过（B4）"
else
  ko "TC-14-10 gate.sh standard 未通过"
fi

# TC-14-6 写入前自动备份（含被覆盖内容）
# ★埋障点/备份副本检查点均从 map 派生（G_DST_WF，map 右列）——备份目录内布局与安装布局同构
printf 'tamper-for-backup\n' >>"$AG14/$G_DST_WF"
PI_AGENT_DIR="$AG14" "$SYNC14" >/dev/null 2>&1
bdir=$(find "$AG14" -maxdepth 1 -type d -name '.standard-backup-*' 2>/dev/null | sort | tail -n 1)
if [ -n "$bdir" ] && grep -q 'tamper-for-backup' "$bdir/$G_DST_WF" 2>/dev/null; then
  ok "TC-14-6 写入前自动备份（含被覆盖内容）"
else
  ko "TC-14-6 备份未含被覆盖内容"
fi

# TC-14-2 --uninstall（只删自有文件 + 删 manifest）
PI_AGENT_DIR="$AG14" "$SYNC14" --uninstall >"$T14/uninstall.log" 2>&1
rcu=$?
left14=$(find "$AG14" -type f -not -path '*/.standard-backup-*' 2>/dev/null | wc -l | tr -d ' ')
if [ "$rcu" -eq 0 ] && [ "$left14" -eq 0 ] && [ ! -f "$AG14/.standard-version" ]; then
  ok "TC-14-2 --uninstall 只删自有文件并移除 manifest"
else
  ko "TC-14-2 --uninstall（rc=$rcu 残留=${left14}）"
fi

# TC-14-3 A3 外来同名文件 → fail-closed 拒绝且不覆盖
AG3="$T14/agent3"
mkdir -p "$AG3/$(dirname "$G_DST_ROLES")"   # 外来同名文件的父目录 = map 派生 dst 的父目录
printf 'FOREIGN\n' >"$AG3/$G_DST_ROLES"     # ★A3 埋障点 = map 右列（旧路径非 dst ⇒ 同步恒成功，#87 族a）
PI_AGENT_DIR="$AG3" "$SYNC14" >"$T14/a3.log" 2>&1
rc3=$?
if [ "$rc3" -ne 0 ] && [ "$(cat "$AG3/$G_DST_ROLES")" = FOREIGN ]; then
  ok "TC-14-3 外来同名文件 fail-closed 拒绝、不覆盖（A3）"
else
  ko "TC-14-3 A3 未拒绝（rc=${rc3}）"
fi

# TC-14-9 / 11 / 12 / 13 / 14（静态与去重断言）
if grep -q 'drift-check' "$ROOT_DIR/AGENTS.md" && grep -q 'drift-check' "$ROOT_DIR/docs/README.md"; then
  ok "TC-14-9 两处声明已机制化（含 drift-check，B3）"
else
  ko "TC-14-9 声明未机制化（B3）"
fi
n_sh14=$(find "$ROOT_DIR/scripts" -name '*.sh' | wc -l | tr -d ' ')
if grep -q 'ls scripts/\*.sh' "$ROOT_DIR/docs/tasks/issue-14.md"; then
  ok "TC-14-11 scripts 交付清单以实测核对（当前 $n_sh14 个 .sh，B5）"
else
  ko "TC-14-11 scripts 清单未登记（B5）"
fi
# TC-14-12（#17 F-2 更正）草稿目录处置必须与**实测**一致：目录存在 → 登记实体证据 + 处置留痕，
# 且不得再声称「本机**不存在**」（旧断言建立在与事实相反的前提上，恒真/恒假皆失真）
if grep -q '草稿目录' "$ROOT_DIR/docs/tasks/issue-14.md" &&
  grep -q 'workflow-draft' "$ROOT_DIR/docs/tasks/issue-14.md" &&
  grep -E '已删除|已迁移|书面豁免' "$ROOT_DIR/docs/tasks/issue-14.md" >/dev/null 2>&1 &&
  ! grep -F '本机**不存在**' "$ROOT_DIR/docs/tasks/issue-14.md" >/dev/null 2>&1; then
  ok "TC-14-12 草稿目录处置与实测一致并留痕（B6；实测存在=$([ -e "$HOME/dev/soxbot-core-workflow-draft" ] && echo yes || echo no)）"
else
  ko "TC-14-12 草稿目录处置未留痕（B6）"
fi
if [ -f "$ROOT_DIR/scripts/standard-replacements.txt" ] && grep -q 'soxbot-core' "$ROOT_DIR/scripts/standard-replacements.txt"; then
  ok "TC-14-13 去项目化替换清单文件化（B7）"
else
  ko "TC-14-13 替换清单缺失（B7）"
fi
n_mech=$(find "$ROOT_DIR/scripts" \( -name '*install-global*' -o -name '*global-install*' \) 2>/dev/null | wc -l | tr -d ' ')
if [ "$n_mech" -eq 0 ]; then
  ok "TC-14-14 未并存第二套同步机制（C1）"
else
  ko "TC-14-14 存在第二套机制（C1，$n_mech 个）"
fi

# TC-14-F1（F-1）manifest 含越界条目 → fail-closed 且外部文件不被删
AGF1="$T14/agent-f1"
mkdir -p "$AGF1"
PI_AGENT_DIR="$AGF1" "$SYNC14" >/dev/null 2>&1
printf 'VICTIM\n' >"$T14/z9-victim.txt"
printf 'file\t../z9-victim.txt\tdeadbeef\n' >>"$AGF1/.standard-version"
PI_AGENT_DIR="$AGF1" "$SYNC14" >"$T14/f1.log" 2>&1
rcf1=$?
if [ "$rcf1" -ne 0 ] && [ -f "$T14/z9-victim.txt" ] && [ "$(cat "$T14/z9-victim.txt")" = VICTIM ]; then
  ok "TC-14-F1 越界 manifest 条目 → fail-closed 且外部文件未被删"
else
  ko "TC-14-F1 越界 manifest 未被拒绝或外部文件被删（rc=${rcf1}）"
fi

# TC-14-F2（F-2）AGENT_DIR 内符号链接子目录 → 拒绝写穿（外部无文件）
AGF2="$T14/agent-f2"
OUT2="$T14/outside-f2"
mkdir -p "$AGF2" "$OUT2"
ln -s "$OUT2" "$AGF2/docs"
PI_AGENT_DIR="$AGF2" "$SYNC14" >"$T14/f2.log" 2>&1
rcf2=$?
nout2=$(find "$OUT2" -mindepth 1 2>/dev/null | wc -l | tr -d ' ')
if [ "$rcf2" -ne 0 ] && [ "${nout2:-0}" -eq 0 ]; then
  ok "TC-14-F2 符号链接子目录 → 拒绝写穿（外部条目 0 个，含目录）"
else
  ko "TC-14-F2 未拒绝或已写穿（rc=$rcf2 外部条目=${nout2}）"
fi

# TC-14-F7（F-7）已装文件被换成指向外部的符号链接 → resync 必须拒绝且外部内容未变
AGF7="$T14/agent-f7"
OUT7="$T14/outside-f7"
mkdir -p "$AGF7" "$OUT7"
PI_AGENT_DIR="$AGF7" "$SYNC14" >/dev/null 2>&1
printf 'ORIGINAL-OUTSIDE\n' >"$OUT7/victim.md"
rm -f "$AGF7/$G_DST_WF"                    # ★被换成符号链接的目标 = map 右列 dst
ln -s "$OUT7/victim.md" "$AGF7/$G_DST_WF"
PI_AGENT_DIR="$AGF7" "$SYNC14" >"$T14/f7.log" 2>&1
rcf7=$?
if [ "$rcf7" -ne 0 ] && [ "$(cat "$OUT7/victim.md")" = ORIGINAL-OUTSIDE ]; then
  ok "TC-14-F7 目标为符号链接 → 拒绝覆盖且外部内容未变"
else
  ko "TC-14-F7 未拒绝或外部被覆盖（rc=${rcf7}）"
fi

# TC-14-F3（F-3）manifest 缺失 → 必须重建（不得早退而静默丢失所有权）
AGF3="$T14/agent-f3"
mkdir -p "$AGF3"
PI_AGENT_DIR="$AGF3" "$SYNC14" >/dev/null 2>&1
rm -f "$AGF3/.standard-version"
PI_AGENT_DIR="$AGF3" "$SYNC14" >"$T14/f3.log" 2>&1
n3=$(awk -F'\t' '$1=="file"{c++} END{print c+0}' "$AGF3/.standard-version" 2>/dev/null)
# ★期望值**现算**（AC-3②，与 TC-14-1 同源）——**就地重算**，不依赖前面区块的变量
#   （`set -u` 下引用他处变量会在某些执行路径上变成未绑定展开 ⇒ 未绑定即中止；此处不承担该风险）
#   守卫：映射读不到（=0）⇒ 直接 FAIL，避免 0==0 的**假绿**。
n3exp=$(grep -cve '^[[:space:]]*$' -e '^[[:space:]]*#' "$ROOT_DIR/scripts/standard-map.txt" 2>/dev/null || printf 0)
if [ -f "$AGF3/.standard-version" ] && [ "${n3exp:-0}" -ge 1 ] && [ "${n3:-0}" -eq "${n3exp:-0}" ]; then
  ok "TC-14-F3 manifest 缺失 → 已重建（$n3 条 = 映射条目 ${n3exp}）"
else
  ko "TC-14-F3 manifest 未重建（n=${n3:-0} 现算期望=${n3exp:-?}）"
fi

# TC-14-F8（S7 blocker）硬链接 dst → 拒绝覆盖且外部内容未变
AGF8="$T14/agent-f8"
OUT8="$T14/outside-f8"
mkdir -p "$AGF8" "$OUT8"
PI_AGENT_DIR="$AGF8" "$SYNC14" >/dev/null 2>&1
printf 'ORIGINAL-HARDLINK\n' >"$OUT8/victim.md"
rm -f "$AGF8/$G_DST_ROLES"                 # ★硬链接目标 = map 右列 dst
ln "$OUT8/victim.md" "$AGF8/$G_DST_ROLES"
PI_AGENT_DIR="$AGF8" "$SYNC14" >"$T14/f8.log" 2>&1
rcf8=$?
if [ "$rcf8" -ne 0 ] && [ "$(cat "$OUT8/victim.md")" = ORIGINAL-HARDLINK ]; then
  ok "TC-14-F8 硬链接目标 → 拒绝覆盖且外部内容未变"
else
  ko "TC-14-F8 未拒绝或外部被写穿（rc=${rcf8}）"
fi

# TC-14-F9（S7 finding 2）--allow-dirty 下工作树真源为符号链接 → 拒绝
AGF9="$T14/agent-f9"
WT9="$T14/wt9"
mkdir -p "$AGF9"
if git -C "$ROOT_DIR" worktree add --detach "$WT9" HEAD >/dev/null 2>&1; then
  ln -sf /etc/hosts "$WT9/docs/agents/templates/roles.md"
  if PI_AGENT_DIR="$AGF9" "$WT9/scripts/sync-standard.sh" --allow-dirty >"$T14/f9.log" 2>&1; then
    ko "TC-14-F9 --allow-dirty 下符号链接真源未被拒"
  elif grep -q '符号链接' "$T14/f9.log"; then
    ok "TC-14-F9 --allow-dirty 下工作树符号链接真源 → 拒绝"
  else
    ko "TC-14-F9 被拒但原因不是符号链接"
  fi
  git -C "$ROOT_DIR" worktree remove --force "$WT9" >/dev/null 2>&1 || true
else
  ko "TC-14-F9 无法建立临时 worktree"
fi

# TC-14-F10（S7 finding 3）映射重复 dst → 拒绝（防 last-wins 掩盖映射错误）
AGF10="$T14/agent-f10"
mkdir -p "$AGF10"
printf 'docs/agents/templates/roles.md\tdocs/agents/templates/roles.md\ndocs/agents/templates/roles.md\tdocs/agents/templates/roles.md\n' >"$T14/map-dup.txt"
if STANDARD_MAP="$T14/map-dup.txt" PI_AGENT_DIR="$AGF10" "$SYNC14" >"$T14/f10.log" 2>&1; then
  ko "TC-14-F10 重复 dst 未被拒"
elif grep -q '重复 dst' "$T14/f10.log"; then
  ok "TC-14-F10 映射重复 dst → 拒绝"
else
  ko "TC-14-F10 被拒但原因不是重复 dst"
fi

rm -rf "$T14"

# ============================================================================
# Issue #17 —— S7 复审整改（F-1 nlink / F-2 B6 / F-3 死链 / F-4 只读 /
#              F-5 目录占位 / F-8 临时文件名 / F-6 SUMMARY 末行口径）
# ============================================================================
printf '\n── Issue #17: S7 复审整改 ──\n'
T17="$(mktemp -d)" || {
  printf 'ERROR: mktemp 失败\n' >&2
  exit 1
}
SYNC17="$ROOT_DIR/scripts/sync-standard.sh"

# TC-17-1（A1 / F-1）nlink() 平台无关且返回**单值整数**；硬链接 dst fail-closed
NL17="$T17/nlink.sh"
sed -n '/^nlink() {/,/^}/p' "$SYNC17" >"$NL17"
if [ -s "$NL17" ]; then
  printf 'x\n' >"$T17/a"
  ln "$T17/a" "$T17/b"
  NL_OUT="$(
    # shellcheck source=/dev/null  # 有意：运行时 source 生成的脚本（#69 TG-6 修 SC1090）
    . "$NL17"
    nlink "$T17/b"
  )"
  NL_LINES="$(printf '%s\n' "$NL_OUT" | wc -l | tr -d ' ')"
  if [ "$NL_LINES" -eq 1 ] && [ "$NL_OUT" -eq 2 ] 2>/dev/null; then
    ok "TC-17-1a nlink() 单值整数（=${NL_OUT}，行数=${NL_LINES}）"
  else
    ko "TC-17-1a nlink() 非单值整数（行数=${NL_LINES}，首行=$(printf '%s' "$NL_OUT" | head -1 | cut -c1-48)）"
  fi
else
  ko "TC-17-1a 无法从 sync-standard.sh 抽取 nlink()（契约破坏）"
fi
AG17a="$T17/agent-hardlink"
OUT17a="$T17/outside-hardlink"
mkdir -p "$AG17a" "$OUT17a"
PI_AGENT_DIR="$AG17a" "$SYNC17" >/dev/null 2>&1
# 抗空过（防"因无关原因失败也算通过"）：前置安装必须真的产出目标文件，否则本用例结论不成立
# ★目标 = map 右列 dst（机械派生）——#72 后 roles.md 落 docs/agents/templates/ 下
if [ ! -f "$AG17a/$G_DST_ROLES" ]; then
  ko "TC-17-1b 前置安装未产出目标文件（脏工作区等）→ 不视为通过"
  ko "TC-17-1c 前置安装不成立 → 结论不成立"
else
  printf 'ORIGINAL-17\n' >"$OUT17a/victim.md"
  rm -f "$AG17a/$G_DST_ROLES"
  ln "$OUT17a/victim.md" "$AG17a/$G_DST_ROLES"
  PI_AGENT_DIR="$AG17a" "$SYNC17" >"$T17/hardlink.log" 2>&1
  rc17a=$?
  # 拒绝原因必须**指名硬链接**（不能只因其它原因非零就算通过）
  if [ "$rc17a" -ne 0 ] && grep -q '硬链接' "$T17/hardlink.log" && [ "$(cat "$OUT17a/victim.md")" = ORIGINAL-17 ]; then
    ok "TC-17-1b 硬链接 dst → 指名拒绝且外部内容未变（rc=${rc17a}）"
  else
    ko "TC-17-1b 硬链接守卫未生效或原因不符（rc=${rc17a}，log=$(head -1 "$T17/hardlink.log" | cut -c1-60)）"
  fi
  # 且不得写穿：目标内容必须仍是外部文件内容（角色文件未被覆盖）
  if [ "$(cat "$AG17a/$G_DST_ROLES" 2>/dev/null)" = ORIGINAL-17 ]; then
    ok "TC-17-1c 硬链接目标未被覆盖（外部 inode 未写穿）"
  else
    ko "TC-17-1c 硬链接目标被覆盖（写穿共享 inode）"
  fi
fi

# TC-17-2（A2 / F-2）B6 行与实测一致：登记实体证据 + 处置留痕，且不得再声称「不存在」
if grep -q '草稿目录' "$ROOT_DIR/docs/tasks/issue-14.md" &&
  grep -E '已删除|已迁移|书面豁免' "$ROOT_DIR/docs/tasks/issue-14.md" >/dev/null 2>&1 &&
  ! grep -F '本机**不存在**' "$ROOT_DIR/docs/tasks/issue-14.md" >/dev/null 2>&1 &&
  grep -q 'workflow-draft' "$ROOT_DIR/docs/tasks/issue-14.md"; then
  ok "TC-17-2 B6 行已更正（实测存在=$([ -e "$HOME/dev/soxbot-core-workflow-draft" ] && echo yes || echo no)；处置留痕）"
else
  ko "TC-17-2 B6 行未更正或未留痕（B6 / F-2）"
fi

# TC-17-3（A3 / F-3）AGENTS.global.md 不得含指向 docs/agents/red-lines.md 的死链
if [ "$(grep -c 'docs/agents/red-lines\.md' "$ROOT_DIR/docs/agents/AGENTS.global.md")" -eq 0 ] &&
  grep -q 'docs/principles/red-lines.md' "$ROOT_DIR/docs/agents/AGENTS.global.md" &&
  [ -f "$ROOT_DIR/docs/principles/red-lines.md" ]; then
  ok "TC-17-3 red-lines 链接指向真源 docs/principles/（无死链）"
else
  ko "TC-17-3 red-lines 仍为死链（F-3）"
fi

# TC-17-4（A4 / F-4）--list-orphans 必须严格只读（空目录保持空；已装目录逐文件校验和不变）
AG17e="$T17/agent-empty-lister"
mkdir -p "$AG17e"
PI_AGENT_DIR="$AG17e" "$SYNC17" --list-orphans >"$T17/lister-empty.log" 2>&1
n17e="$(find "$AG17e" -type f | wc -l | tr -d ' ')"
AG17i="$T17/agent-lister"
mkdir -p "$AG17i"
PI_AGENT_DIR="$AG17i" "$SYNC17" >/dev/null 2>&1
snap17() { (cd "$1" && find . -type f | sort | while IFS= read -r f; do printf '%s %s\n' "$(shasum -a 256 "$f" | awk '{print $1}')" "$f"; done); }
BEFORE17="$(snap17 "$AG17i")"
PI_AGENT_DIR="$AG17i" "$SYNC17" --list-orphans >"$T17/lister.log" 2>&1
AFTER17="$(snap17 "$AG17i")"
if [ "$n17e" -eq 0 ] && [ -n "$BEFORE17" ] && [ "$BEFORE17" = "$AFTER17" ]; then
  ok "TC-17-4 --list-orphans 严格只读（空目录 0 文件；已装 $(printf '%s\n' "$AFTER17" | grep -c .) 个文件校验和不变）"
else
  ko "TC-17-4 --list-orphans 非只读（空目录文件数=${n17e}，已装目录是否不变=$([ "$BEFORE17" = "$AFTER17" ] && echo yes || echo no)）"
fi

# TC-17-5（A5 / F-5）外来**目录**占位 dst → fail-closed、零写入、无临时残留
AG17d="$T17/agent-dirplace"
mkdir -p "$AG17d/$G_DST_ROLES"   # ★目录占位点 = map 右列 dst（旧路径非 dst ⇒ 同步恒成功，#87 族a）
PI_AGENT_DIR="$AG17d" "$SYNC17" >"$T17/dirplace.log" 2>&1
rc17d=$?
files17d="$(find "$AG17d" -type f | wc -l | tr -d ' ')"
resid17d="$(find "$AG17d" \( -name '*.tmp.*' -o -name '.sync-tmp.*' \) -print | wc -l | tr -d ' ')"
if [ "$rc17d" -ne 0 ] && [ "$files17d" -eq 0 ] && [ "$resid17d" -eq 0 ] && [ -d "$AG17d/$G_DST_ROLES" ] &&
  grep -q '目录' "$T17/dirplace.log"; then
  ok "TC-17-5 目录占位 dst → 指名 fail-closed（rc=${rc17d}，写入=${files17d}，残留=${resid17d}）"
else
  ko "TC-17-5 目录占位未被拒（rc=${rc17d}，写入=${files17d}，残留=${resid17d}）"
fi

# TC-17-6（A6 / F-8）临时文件名必须唯一不可预测（mktemp），不得再用 PID 拼接的可预测名；且无残留
# ★改**断言**而非埋障（#87 逐条处方）：本用例断言「同步成功且 roles.md 落在其应在的位置」——
#   #72 方案 a 后该位置即 map 右列（docs/agents/templates/roles.md），断言随之随 map 派生，语义不变。
if ! grep -qF 'tmp="$D.tmp.' "$SYNC17" && grep -qF 'mktemp "$(dirname "$D")/' "$SYNC17"; then
  AG17t="$T17/agent-tmpname"
  mkdir -p "$AG17t"
  PI_AGENT_DIR="$AG17t" "$SYNC17" >/dev/null 2>&1
  resid17t="$(find "$AG17t" \( -name '*.tmp.*' -o -name '.sync-tmp.*' \) -print | wc -l | tr -d ' ')"
  if [ "$resid17t" -eq 0 ] && [ -f "$AG17t/$G_DST_ROLES" ]; then
    ok "TC-17-6 临时文件名唯一化（mktemp O_EXCL）+ 同步成功且无残留"
  else
    ko "TC-17-6 同步后残留临时文件 $resid17t 个（F-8）"
  fi
else
  ko "TC-17-6 仍使用可预测临时文件名（F-8）"
fi

# TC-17-7（A7 / F-6）SUMMARY 必须位于用例清单**之后**（末行口径 → AC-17-3 可达）；F-6 流程项已登记
sum17="$(grep -n 'NEGATIVE TESTS SUMMARY' "$ROOT_DIR/scripts/negative-tests.sh" | tail -1 | cut -d: -f1)"
list17="$(grep -n '用例：TC-AC2-2' "$ROOT_DIR/scripts/negative-tests.sh" | tail -1 | cut -d: -f1)"
f17=0
grep -q 'SUMMARY 末行原文' "$ROOT_DIR/docs/tasks/issue-17.md" 2>/dev/null && f17=1
# 承载表逐行绑定（同 AC-14-8 口径）：A1–A7 每行须有 TC-17-* 且不得为占位
bind17=0
for id17 in A1 A2 A3 A4 A5 A6 A7; do
  line17="$(grep -E "^\| $id17 \|" "$ROOT_DIR/docs/tasks/issue-17.md" 2>/dev/null)"
  if [ -z "$line17" ]; then
    bind17=1
    break
  fi
  if ! printf '%s\n' "$line17" | grep -qE '\| *(已实现|已验收|豁免) *\| *TC-17-[0-9]+ *\|'; then
    bind17=1
    break
  fi
  if printf '%s\n' "$line17" | grep -qE '待办|待填'; then
    bind17=1
    break
  fi
done
if [ -n "$sum17" ] && [ -n "$list17" ] && [ "$sum17" -gt "$list17" ] && [ "$f17" -eq 1 ] && [ "$bind17" -eq 0 ]; then
  ok "TC-17-7 SUMMARY 位于用例清单之后（第 $sum17 行 > 第 $list17 行；AC-17-3 可达）+ F-6 已登记 + 承载表 A1–A7 逐行绑定"
else
  ko "TC-17-7 SUMMARY 未置于末行 / F-6 未登记 / 承载表未绑定（summary=$sum17 list=$list17 f6=$f17 bind=${bind17}）"
fi

rm -rf "$T17"

# ══════════════════════════════════════════════════════════════════════════
# Issue #13：非交互与自动化场景的安全语义（AC-D1..D5 的机械判据）
#   本节只用**仓库内**可判据：脚本行为 + 文档逐字子串 + 生成侧（临时 PI_AGENT_DIR）。
#   真实 ~/.pi/agent 终态侧不在本节断言（须按 Issue #13 §5.1 序列先 sync；
#   本节禁触碰真实 home），故以**生成侧**（sync 产物）作为等价机械判据。
# ══════════════════════════════════════════════════════════════════════════
T13="$(mktemp -d)" || {
  printf 'ERROR: mktemp 失败\n' >&2
  exit 1
}
WT13="$ROOT_DIR/scripts/run-with-timeout.sh"
WF13="$ROOT_DIR/docs/agents/templates/workflow.md"
AG13="$ROOT_DIR/docs/agents/AGENTS.global.md"
AC13="$ROOT_DIR/docs/tasks/issue-13.md"

# TC-13-1（AC-D1 的前置包装 / §5 TC-D6-1）超时路径必须返回 124
if [ -f "$WT13" ]; then
  rc13_1=0
  "$WT13" 1 sleep 5 >"$T13/t1.log" 2>&1 || rc13_1=$?
  if [ "$rc13_1" -eq 124 ]; then
    ok "TC-13-1 超时路径返回 124（可移植包装，不依赖 coreutils 语义）"
  else
    ko "TC-13-1 超时路径未返回 124（rc=${rc13_1}，out=$(head -1 "$T13/t1.log" | cut -c1-60)）"
  fi
else
  ko "TC-13-1 缺少 scripts/run-with-timeout.sh（AC-D1/D4 的可移植超时包装）"
fi

# TC-13-2 非超时路径：退出码原样透传（0 与 7）
if [ -f "$WT13" ]; then
  rc13_2a=0
  "$WT13" 10 true >/dev/null 2>&1 || rc13_2a=$?
  rc13_2b=0
  "$WT13" 10 sh -c 'exit 7' >/dev/null 2>&1 || rc13_2b=$?
  if [ "$rc13_2a" -eq 0 ] && [ "$rc13_2b" -eq 7 ]; then
    ok "TC-13-2 非超时路径退出码透传（0 与 7）"
  else
    ko "TC-13-2 非超时路径退出码未透传（0→${rc13_2a}，7→${rc13_2b}）"
  fi
else
  ko "TC-13-2 缺少 scripts/run-with-timeout.sh"
fi

# TC-13-3 回退路径：PATH 裁剪（无 timeout/gtimeout）时仍须 124 且透传
mkdir -p "$T13/bin"
ln -s "$(command -v sleep)" "$T13/bin/sleep" 2>/dev/null
if [ -f "$WT13" ] && [ -x "$T13/bin/sleep" ]; then
  rc13_3a=0
  PATH="$T13/bin" /bin/bash "$WT13" 1 sleep 5 >/dev/null 2>&1 || rc13_3a=$?
  rc13_3b=0
  PATH="$T13/bin" /bin/bash "$WT13" 10 true >/dev/null 2>&1 || rc13_3b=$?
  if [ "$rc13_3a" -eq 124 ] && [ "$rc13_3b" -eq 0 ]; then
    ok "TC-13-3 纯 bash 回退路径（无 coreutils timeout）超时=124、透传=0"
  else
    ko "TC-13-3 回退路径失败（超时→${rc13_3a}，透传→${rc13_3b}）"
  fi
else
  ko "TC-13-3 无法构造回退环境（$T13/bin/sleep 不可执行）"
fi

# TC-13-9（#167 S6）超时**必须整组回收**——不得让孙进程孤儿化
#
# 缺陷现场：`negative-tests.sh` 用 1800s 包 `cargo llvm-cov`。旧实现超时只
# `kill "$child"`（直接子进程 = cargo），真正在跑的测试二进制变成孤儿继续空转
# ⇒ 门禁"以为收完了"、用户看到「一直没结果」。本机实测曾积压 4 个 5 小时前的
# 孤儿 `soxbot_cli-*`（ppid=1），即历次超时的残骸。
#
# 判据必须**反向对照**：证明「掐掉修复 ⇒ 残留 > 0」，否则本断言可能是恒真
# （例如用了错误的匹配模式，或孙进程根本没被起出来）。
TOK13="zz13tok$$"
rc13_9=0
if [ -f "$WT13" ]; then
  # ① 修复后：超时必须把孙进程一并收掉
  "$WT13" 1 /bin/bash -c "/bin/bash -c 'sleep 1301' & sleep 1301" >/dev/null 2>&1 || true
  # 给信号一点落地时间
  deadline13=0
  while [ "$deadline13" -lt 20 ]; do
    n13=$(ps -eo command= | grep -c "^sleep 1301\$")
    [ "$n13" -eq 0 ] && break
    sleep 0.5
    deadline13=$((deadline13 + 1))
  done
  n13=$(ps -eo command= | grep -c "^sleep 1301\$")
  # ② 反向对照：不带 `set -m` 的同形包装（= 旧实现语义）必须泄漏
  leak13=0
  /bin/bash -c '"$@" & child=$!; e=0; while [ "$e" -lt 1 ]; do kill -0 "$child" 2>/dev/null || exit 0; sleep 1; e=$((e+1)); done; kill -TERM "$child" 2>/dev/null || true; sleep 1; kill -KILL "$child" 2>/dev/null || true; wait "$child" 2>/dev/null || true' _ \
    /bin/bash -c "/bin/bash -c 'sleep 1302' & sleep 1302" >/dev/null 2>&1 || true
  sleep 0.5
  leak13=$(ps -eo command= | grep -c "^sleep 1302\$")
  pkill -f '^sleep 130[12]$' 2>/dev/null || true
  if [ "$n13" -eq 0 ] && [ "$leak13" -gt 0 ]; then
    ok "TC-13-9 超时整组回收（修复后残留 0；旧实现反向对照残留 ${leak13} ⇒ 断言非恒真）"
  else
    rc13_9=1
    ko "TC-13-9 整组回收未成立（修复后残留=${n13} 期望 0；反向对照残留=${leak13} 期望 >0）"
  fi
else
  ko "TC-13-9 缺少 scripts/run-with-timeout.sh"
fi

# TC-13-10（#167 S6）超时包装**不得往 stderr 灌噪音**，且被包装命令的 stderr 必须原样透传
#
# 缺陷现场：修 TC-13-9 时引入 `set -m`，bash 随即在作业被杀时往**自己的** stderr
# 打 `line N: PID Terminated: 15 "$@"`。而门禁日志正是 #167 的核心产出物
# （S1 把 `2>/dev/null` 换成落盘就是为了让失败可诊断）——再灌噪音等于抵消 S1。
# 修法是 fd 分离（真实 stderr → fd3 交给子进程，bash 自用 stderr 关掉）。
# 两个方向都必须断言，防「把 stderr 整个关掉」这种伪修复。
if [ -f "$WT13" ]; then
  noisy13=0
  : >"$T13/n1.log"
  "$WT13" 1 sleep 1303 >/dev/null 2>"$T13/n1.log" || true
  [ -s "$T13/n1.log" ] && noisy13=1
  # 透传方向：子进程写到 stderr 的内容必须真的到 stderr（两种路径都测）
  got13a="$("$WT13" 10 /bin/sh -c 'echo P13OK >&2' 2>&1 >/dev/null || true)"
  got13b="$("$WT13" 1 /bin/sh -c 'echo P13TO >&2; sleep 1304' 2>&1 >/dev/null || true)"
  pkill -f '^sleep 130[34]$' 2>/dev/null || true
  if [ "$noisy13" -eq 0 ] && [ "$got13a" = "P13OK" ] && [ "$got13b" = "P13TO" ]; then
    ok "TC-13-10 超时包装 stderr 洁净（噪音 0）+ 子进程 stderr 双路径透传（OK/TO）"
  else
    ko "TC-13-10 stderr 纪律未成立（噪音=${noisy13} 期望 0；透传=[${got13a}]/[${got13b}] 期望 P13OK/P13TO）"
  fi
else
  ko "TC-13-10 缺少 scripts/run-with-timeout.sh"
fi

# TC-13-11（#167 S6 回归）超时包装**不得让子进程被 SIGTTIN 停住**
#
# 缺陷现场（**修 1 自己引入的回归**，实测抓到）：`set -m` 之后 bash 不再把后台命令的
# stdin 自动接到 `/dev/null`，子进程转而继承调用者的终端 ⇒ 一旦读 stdin 就被
# **SIGTTIN 停住（STAT=T）**。实测后果：`gate.sh coverage` 的整条进程组
# （cargo-llvm-cov / cargo / 测试二进制）集体变 `T`，CPU 只走 0.02s、日志 0 增量
# —— 表现与「卡死」完全一致，**比修之前更糟**。修法是显式 `</dev/null`。
#
# 判据两个方向，防「把 stdin 整个关掉」的伪修复：
#   ① 读 stdin 的子进程**必须能正常结束**（不得停在 T）；
#   ② 它会**读到 EOF**（`read` 返回非 0），而不是读到调用者的数据。
if [ -f "$WT13" ]; then
  t13_11=0
  # ① 用超时包装跑「读 stdin」的命令；正常应立刻退出（read 遇 EOF）
  out13_11="$("$WT13" 5 /bin/sh -c 'read x; echo "READ_RC=$?"' 2>&1 || true)"
  case "$out13_11" in
  *READ_RC=*) : ;;
  *) t13_11=1 ;;
  esac
  # ② 不得停在 T —— 用 sleep 短命令，跑完必须已经退出（wait 返回）
  "$WT13" 5 /bin/sh -c 'sleep 1305' >/dev/null 2>&1 || true
  stuck13=$(ps -eo state=,command= | grep '^T.*sleep 1305$' | wc -l | tr -d ' ')
  pkill -f '^sleep 130[05]$' 2>/dev/null || true
  if [ "$t13_11" -eq 0 ] && [ "$stuck13" -eq 0 ]; then
    ok "TC-13-11 子进程 stdin 不被 SIGTTIN 停住（read 立即 EOF 返回；无 T 态残留）"
  else
    ko "TC-13-11 stdin 纪律未成立（read 输出=[${out13_11}] 期望含 READ_RC=；T 态残留=${stuck13} 期望 0）"
  fi
else
  ko "TC-13-11 缺少 scripts/run-with-timeout.sh"
fi

# TC-13-4（AC-D2）workflow.md 四处逐字断言：标题 + 条款 A + 条款 B + 例外
d13_4=0
grep -q "非交互与自动化" "$WF13" || d13_4=1
grep -q "非交互/自动化场景一律以只读白名单启动" "$WF13" || d13_4=1
grep -q "无审批通道时不可批准，故拒绝执行" "$WF13" || d13_4=1
grep -q "允许以登记工具集" "$WF13" || d13_4=1
if [ "$d13_4" -eq 0 ]; then
  ok "TC-13-4 AC-D2 四处逐字断言全命中（标题/条款A/条款B/例外）"
else
  ko "TC-13-4 AC-D2 断言缺失（缺失位=${d13_4}）"
fi

# TC-13-5（AC-D5）新增 `### 非交互与自动化` 章节内必须含 fail-closed 逐字子串
if sed -n '/^### 非交互与自动化/,/^## /p' "$WF13" | grep -q "无审批通道 → 不可批准 → 拒绝执行"; then
  ok "TC-13-5 AC-D5 章节内含 fail-closed 逐字子串"
else
  ko "TC-13-5 AC-D5 章节内缺 fail-closed 串（或章节标题不符）"
fi

# TC-13-6（AC-D3）源侧约定句 + 链接目标可达 + 生成侧（临时 PI_AGENT_DIR 的 sync 产物）
d13_6=0
grep -q "自动化与门禁一律只读启动；写操作需显式审批通道" "$AG13" || d13_6=1
[ -f "$WF13" ] || d13_6=1
AG13G="$T13/agent-gen"
mkdir -p "$AG13G"
PI_AGENT_DIR="$AG13G" "$ROOT_DIR/scripts/sync-standard.sh" >"$T13/sync13.log" 2>&1 || d13_6=1
grep -q "自动化与门禁一律只读启动；写操作需显式审批通道" "$AG13G/AGENTS.md" 2>/dev/null || d13_6=1
if [ "$d13_6" -eq 0 ]; then
  ok "TC-13-6 AC-D3 源侧 + 链接目标 + 生成侧（同步产物 AGENTS.md）三处均含约定句"
else
  ko "TC-13-6 AC-D3 未满足（缺失位=${d13_6}；生成侧=$AG13G/AGENTS.md）"
fi

# TC-13-7（承载表逐行绑定，同 AC-14-8 口径）A1–A7 每行须有 TC-13-* 且不得为占位
bind13=0
for id13 in A1 A2 A3 A4 A5 A6 A7; do
  line13="$(grep -E "^\| $id13 \|" "$AC13" 2>/dev/null)"
  if [ -z "$line13" ]; then
    bind13=1
    break
  fi
  if ! printf '%s\n' "$line13" | grep -qE '\| *(已实现|已验收|豁免) *\| *TC-13-[0-9]+ *\|'; then
    bind13=1
    break
  fi
  if printf '%s\n' "$line13" | grep -qE '待办|待填'; then
    bind13=1
    break
  fi
done
if [ "$bind13" -eq 0 ]; then
  ok "TC-13-7 issue-13.md 承载表 A1–A7 逐行绑定且非占位"
else
  ko "TC-13-7 承载表未绑定或仍为占位（bind=${bind13}）"
fi

# TC-13-8（§5.1）唯一执行序列驱动必须存在、可执行、内容完整，且 sync 须由 --with-sync 显式开启
DRV13="$ROOT_DIR/scripts/run-issue13-acs.sh"
d13_8=0
[ -f "$DRV13" ] || d13_8=1
[ -x "$DRV13" ] || d13_8=1
grep -q 'ISSUE13 ACS SUMMARY' "$DRV13" 2>/dev/null || d13_8=1
for a13 in AC-D1 AC-D4a AC-D4b TC-D6-1; do
  grep -q "$a13" "$DRV13" 2>/dev/null || d13_8=1
done
grep -q -- '--with-sync' "$DRV13" 2>/dev/null || d13_8=1
grep -q 'WITH_SYNC' "$DRV13" 2>/dev/null || d13_8=1
if [ "$d13_8" -eq 0 ]; then
  ok "TC-13-8 §5.1 驱动脚本完整（三机制 AC + TC-D6-1 自检 + sync 由 --with-sync 显式门控）"
else
  ko "TC-13-8 §5.1 驱动脚本缺失或不完整（d=${d13_8}）"
fi

rm -rf "$T13"

# ==================================================== Issue #23：备份记录的诚实性
#   缺陷：**全新安装**路径上 `.standard-version` 曾记下一个**从未创建**的 `backup_dir`
#         （`mkdir` 只在"目标已存在"或"既有 manifest"时发生）→ 回滚指引悬空（Q9 同类）。
#   TC-23-1 全新安装 ⇒ 所记 backup_dir 必须为空、或真实存在（AC-BK-1）
#   TC-23-2 覆盖式同步 ⇒ 所记目录存在且**含被覆盖文件的副本**（AC-BK-2）
#   TC-23-3 未产生备份时 ⇒ 摘要不得声称「备份: <路径>」（AC-BK-3）
#   TC-23-4 **防恒真** ⇒ 人为构造悬空 backup_dir 的 manifest，同式判定须非 0（AC-BK-4）
T23="$(mktemp -d)"
# AC-BK-1/2/4 的**同式判定**（逐字取自 Issue #23 §4）
bk_ok() { # $1=PI_AGENT_DIR；返回 0 = 合格
  local d
  d="$(grep '^backup_dir=' "$1/.standard-version" 2>/dev/null | cut -d= -f2-)"
  [ -z "$d" ] || [ -d "$d" ]
}

A23a="$T23/fresh"
mkdir -p "$A23a"
out23a="$(PI_AGENT_DIR="$A23a" "$SYNC" 2>&1)"
rc23a=$?
if [ "$rc23a" -eq 0 ] && bk_ok "$A23a"; then
  ok "TC-23-1 全新安装：backup_dir 为空或真实存在（AC-BK-1）"
else
  ko "TC-23-1 全新安装记了悬空 backup_dir（rc=${rc23a}，d=$(grep '^backup_dir=' "$A23a/.standard-version" 2>/dev/null | cut -d= -f2-)）"
fi
if printf '%s\n' "$out23a" | grep -qE '备份: .+'; then
  ko "TC-23-3 未产生备份却声称「备份: <路径>」（AC-BK-3）"
else
  ok "TC-23-3 未产生备份时摘要不含「备份: <路径>」（AC-BK-3）"
fi

A23b="$T23/overwrite"
mkdir -p "$A23b"
PI_AGENT_DIR="$A23b" "$SYNC" >/dev/null 2>&1
printf '\n篡改注入\n' >>"$A23b/$G_DST_ROLES" # 制造"将被覆盖"的变更项（★埋障点 = map 右列 dst，#87 族a）
out23b="$(PI_AGENT_DIR="$A23b" "$SYNC" 2>&1)"
rc23b=$?
d23b="$(grep '^backup_dir=' "$A23b/.standard-version" 2>/dev/null | cut -d= -f2-)"
n23b="$(grep -c '篡改注入' "$d23b/$G_DST_ROLES" 2>/dev/null || true)"
if [ "$rc23b" -eq 0 ] && [ -n "$d23b" ] && [ -d "$d23b" ] && [ "${n23b:-0}" -ge 1 ]; then
  ok "TC-23-2 覆盖式同步：所记目录存在且含被覆盖文件的副本（AC-BK-2）"
else
  ko "TC-23-2 覆盖式同步未记有效备份（rc=${rc23b}，d='$d23b'，备份内篡改副本=${n23b:-0}，摘要=$(printf '%s' "$out23b" | tr '\n' ' ' | cut -c1-120)）"
fi

A23c="$T23/dangling"
mkdir -p "$A23c"
printf 'backup_dir=%s\n' "$A23c/.standard-backup-nonexistent" >"$A23c/.standard-version"
if bk_ok "$A23c"; then
  ko "TC-23-4 判定恒真：悬空 backup_dir 未被识破（AC-BK-4）"
else
  ok "TC-23-4 判定非恒真：悬空 backup_dir 被识破（AC-BK-4）"
fi
rm -rf "$T23"
# ── TC-26-1/26-2：威胁矩阵 §1 的语义锚引用 ↔ 现行实现（Issue #26 §2 第 6 条；#63 方案 b 重构）──
# 背景：#36（b1503c5）与本 PR 上一提交相隔 6 秒合并，即令矩阵 15 处引用**静默失效、零报警**。
# 本 TC 把「引用行仍含所声称守卫的关键字」变成**机械门禁**。
# **#63 方案 b（语义锚）**：引用从「`:行号`」改为「`⟦关键字#N⟧`」= 脚本中**第 N 个**含字面
# `关键字` 的行——**纯格式化（空白/换行变化）不再使锚层失效**（行号无关）；
# sha256 全文基准与矩阵自锚**保留**（残余必改点 2，见矩阵 §1 前导与 AC-1 量化）。
# 期望表：`关键字#N|该行必须包含的子串`（claim 为空 ⇒ 纯存在性断言；**两侧均不得含 `|`**；
# claim 为**子串断言**——含前缀误命中可能〔如 -gt 1 命中 -gt 100〕，与旧行号方案同弱或更强，兜底为 BASE）。
# 与矩阵**双向耦合**（双因子结构保留）：矩阵锚集 ↔ 本表锚集**双射**（UNCOVERED/STALE）；
# 锚解析到的行必须含 claim（MISMATCH）。矩阵篡改 #N ⇒ 双射破 ⇒ 检出（TC-26-2）。
# 以下期望表内的 `$v`/`$backup/`/`$CHANGED` 等必须保持**字面量**（与脚本源码逐字比对），
# 故用单引号包裹 —— SC2016 在此为**有意为之**，非缺陷。
# shellcheck disable=SC2016
MX_SPEC='check_rel() {#1|$3=报错附注
-z "$v"#1|if [ -z
nlink() {#1|单值整数
assert_inside_agent() {#1|其父目录须已存在
assert_ancestor_inside() {#1|祖先可能尚未创建
rm_owned() {#1|绝对路径
[ -f "$f" ]#1|return 0
assert_inside_agent "$f"#1|return 1
manifest_dsts() {#1|
manifest 条目（uninstall）#1||| exit 1
[ -n "${src:-}" ]#1|IFS="$TAB"
check_rel "$src"#1||| exit 1
'"'"'dst'"'"' "行: $src"#1|check_rel "$dst"
"120000"#1|"$mode" =
-L "$S"#1|if
grep -qxF "$dst" "$SEEN"#1|if
[ -d "$D" ]#1|if
[ -d "$D" ]#2|#17 F-5
! cmp -s "$S" "$D"#1|[ -f "$D" ]
manifest 条目（Z9 差集）#1||| exit 1
[ "$LIST_ORPHANS" -eq 1 ]#1|if
.standard-backup-#1|$ts-$$
mkdir -p "$backup/#1|$(dirname "$dst")
mkdir -p "$backup/#2|$(dirname "$dst")
manifest 条目（备份·孤儿）#1||| exit 1
manifest 条目（Z9 清理）#1||| exit 1
-L "$D"#1|if
nlink "$D"#1|-gt 1
assert_ancestor_inside "$D"#1||| exit 1
assert_inside_agent "$D"#2||| exit 1
mktemp "$(dirname "$D")#1|.sync-tmp.XXXXXXXX
cp "$S" "$tmp"#1|if !
mv -f "$tmp" "$D"#1|
done <"$CHANGED"#3|
show "HEAD:$src"#1|shasum -a 256
[ "${allow_global_write}" -eq 0 ]#1|guard_target
危险上下文（%s）#1|拒绝写入全局标准目录'
MX_FILE="${ROOT_DIR}/docs/principles/threat-matrix.md"
mx_check() { # $1=matrix $2=script → 输出 "MISMATCH=n UNCOVERED=n STALE=n BASE=0|1"
  # #63 方案 b：锚 = `关键字#N` ⇒ 脚本中第 N 个**含字面关键字**的行；claim 非空时该行必须含 claim。
  # 双因子保留：矩阵锚集 ↔ 本表锚集**双射**（UNCOVERED/STALE）；锚解析行内容 ↔ claim（MISMATCH）。
  # 锚字段（首 `|` 之前）不得含 `|`；claim 可含 `|`（只按首管道切分）。
  local mx="$1" sc="$2" r e a kw n nth claim refs mism=0 unc=0 stale=0 base=0 decl act
  # ★隔离口径（Issue §4 前置定义）：锚集比对一律 LC_ALL=C——UTF-8 collation 会把
  # `Z9 清理` 与 `Z9 差集` 判等（ICU 忽略异部首汉字差异），sort -u 即静默折叠锚（#63 实测教训）。
  # 提取域 = 全文（pr-review #1：§4 锚实例同入锚层校验；§2.6/前导的格式样例
  # `⟦关键字#N⟧` 由下方 grep -v 精确滤除——实测全文域与 §1 域锚集相等且多护 §4）。
  refs="$(LC_ALL=C grep -oE '⟦[^⟧]+⟧' "$mx" |
    sed 's/^⟦//;s/⟧$//' | LC_ALL=C grep -v '^关键字#N$' | LC_ALL=C sort -u)"
  while IFS= read -r r; do
    [ -n "$r" ] || continue
    printf '%s\n' "$MX_SPEC" | cut -d'|' -f1 | LC_ALL=C grep -qxF -- "$r" || unc=$((unc + 1))
  done <<EOF
$refs
EOF
  while IFS= read -r e; do
    [ -n "$e" ] || continue
    a="${e%%|*}"
    claim="${e#*|}"
    printf '%s\n' "$refs" | LC_ALL=C grep -qxF -- "$a" || stale=$((stale + 1))
    kw="${a%#*}"
    n="${a##*#}"
    nth="$(LC_ALL=C grep -Fn -- "$kw" "$sc" | sed -n "${n}p")"
    if [ -z "$nth" ]; then
      mism=$((mism + 1))
      continue
    fi
    if [ -n "$claim" ] && ! printf '%s\n' "$nth" | cut -d: -f2- | LC_ALL=C grep -qF -- "$claim"; then
      mism=$((mism + 1))
    fi
  done <<EOF
$MX_SPEC
EOF
  decl="$(grep -oE 'sha256 `[0-9a-f]{64}`' "$mx" | grep -oE '[0-9a-f]{64}' | head -1)"
  act="$(shasum -a 256 "$sc" | awk '{print $1}')"
  if [ -n "$decl" ] && [ "$decl" = "$act" ]; then base=1; fi
  printf 'MISMATCH=%s UNCOVERED=%s STALE=%s BASE=%s\n' "$mism" "$unc" "$stale" "$base"
}

CASE="TC-26-1"
mx_out="$(mx_check "$MX_FILE" "$SYNC")"
if [ "$mx_out" = "MISMATCH=0 UNCOVERED=0 STALE=0 BASE=1" ]; then
  ok "TC-26-1 矩阵 §1 语义锚全部解析到现行实现（锚集双射 + 行声明相符）且基准 sha256 匹配"
else
  ko "TC-26-1 矩阵锚与实现不符（${mx_out}）——改 scripts/sync-standard.sh 语义面须同提交重核矩阵（§2 第 6 条）"
fi

CASE="TC-26-2（补充·防恒真）"
mxb="$(mktemp -d)"
sed 's/⟦nlink "$D"#1⟧/⟦nlink "$D"#2⟧/' "$MX_FILE" >"$mxb/bad.md"
mxb_out="$(mx_check "$mxb/bad.md" "$SYNC")"
rm -rf "$mxb"
if [ "$mxb_out" = "MISMATCH=0 UNCOVERED=0 STALE=0 BASE=1" ]; then
  ko "TC-26-2 校验器恒真：人为错行引用未被识破（${mxb_out}）"
else
  ok "TC-26-2 校验器非恒真：人为错行引用被识破（${mxb_out}）"
fi

# 矩阵**自校验锚**（§1 前导 self-sha256；§2 第 7 条）：把含 `self-sha256 = ` 的行中 64 位十六进制
# 整体替换为 64 个 `0` 后对全文求 SHA-256，必须等于该字段原值 → 检出**静默篡改**。
mx_self() { # $1=matrix → OK / MISMATCH / NOANCHOR
  local mx="$1" d c z
  d="$(grep -oE 'self-sha256 = [0-9a-f]{64}' "$mx" | head -1 | grep -oE '[0-9a-f]{64}')"
  [ -n "$d" ] || {
    printf 'NOANCHOR\n'
    return 0
  }
  z="$(printf '0%.0s' $(seq 64))"
  c="$(sed "/self-sha256 = /s/$d/$z/" "$mx" | shasum -a 256 | awk '{print $1}')"
  if [ "$d" = "$c" ]; then printf 'OK\n'; else printf 'MISMATCH\n'; fi
}

CASE="TC-26-3（矩阵自锚·防静默篡改）"
mxs="$(mx_self "$MX_FILE")"
if [ "$mxs" = "OK" ]; then
  ok "TC-26-3 矩阵自校验锚一致（self-sha256 OK）"
else
  ko "TC-26-3 矩阵自锚不符（${mxs}）——改矩阵须同提交重算 self-sha256（§2 第 7 条）"
fi

CASE="TC-26-3-S1（补充·防恒真）"
mxb2="$(mktemp -d)"
sed 's/⟦check_rel "$src"#1⟧/⟦check_rel "$src"#9⟧/' "$MX_FILE" >"$mxb2/tampered.md"
mxs2="$(mx_self "$mxb2/tampered.md")"
rm -rf "$mxb2"
if [ "$mxs2" = "OK" ]; then
  ko "TC-26-3-S1 自锚恒真：人为篡改后仍判 OK（${mxs2}）"
else
  ok "TC-26-3-S1 自锚非恒真：人为篡改被检出（${mxs2}）"
fi

# ════════════════ TC-Y-1..TC-Y-13：Issue #35 M1a 任务台账收口 ════════════════
# 判据主体：scripts/check-task-ledger.sh（AC-Y-1..AC-Y-9 / 11 / 12 / 13）
# 退役工具：scripts/retire-epic3-sections.sh（幂等；AC-Y-11 第二半句）
CASE="TC-Y-1/2/5/7（正向）"
T_Y="$(mktemp -d)"
CTL="$ROOT_DIR/scripts/check-task-ledger.sh"
RETIRE="$ROOT_DIR/scripts/retire-epic3-sections.sh"
LEDG="$ROOT_DIR/docs/tasks/issue-3.md"
BODYF=""
# 可移植超时包装（Issue #13 的 AC-D1/D4 产物）：本机 macOS 无 GNU `timeout`（裸调用 rc=127），
# 故一律经 `scripts/run-with-timeout.sh`（超时 → 124 / 未超时 → 原样透传）。预算保持 90 秒。
# TT-2：**不再无条件丢弃 stderr** —— 用 `2>&1 >文件`（先复制 fd2 到命令替换管道，再把 fd1
# 重定向到文件）把 stderr 捕获到变量、stdout 原样落入 body.md（两者**不混流**）。
WT_Y="${ROOT_DIR}/scripts/run-with-timeout.sh"
# 0.8.1 发布门（#197 批次）：gh 单发偶发 504 ⇒ BODYF 取空 ⇒ TC-Y-10b 误判（首个红因）。
# 3 次尝试 + 1s/2s 退避（与 check-task-ledger.sh AC-Y-4 修复同形）；取不到仍走既有
# skipped 路径（BODY_WHY 如实归因），断言面不变。
gh_body3() { # $1=超时秒 → 成功时把正文写 $2 并 rc=0；3 次全失败 rc=1
  local i
  for i in 1 2 3; do
    if "${WT_Y}" "$1" gh issue view 3 --json body -q .body >"$2" 2>/dev/null && [ -s "$2" ]; then
      return 0
    fi
    [ "$i" -lt 3 ] && sleep "$i"
  done
  return 1
}
BODY_RC=0
BODY_ERR=""
if gh_body3 90 "${T_Y}/body.md"; then
  BODYF="${T_Y}/body.md"
else
  BODY_RC=1
  BODY_ERR="gh issue view 3 三次尝试均失败（含 1s/2s 退避）"
  printf '        ! 取正文失败：%s\n' "${BODY_ERR}"
fi
# TT-3：跳过原因的可诊断文案（rc + stderr 首行）；4 处跳过分支共用，避免各自静默
BODY_WHY="未能取得正文：rc=${BODY_RC}"
if [ -n "${BODY_ERR}" ]; then
  BODY_WHY="未能取得正文：rc=${BODY_RC}；stderr 首行=$(printf '%s\n' "${BODY_ERR}" | head -n 1)"
fi

out_y="$("$CTL" 2>&1)"
rc_y=$?
if [ "$rc_y" -eq 0 ] && printf '%s\n' "$out_y" | grep -q '^LEDGER CHECK SUMMARY  passed=13 failed=0$'; then
  ok "TC-Y-1 判定脚本全绿（passed=13 failed=0；含 AC-Y-1/1b/2/5/7）"
else
  ko "TC-Y-1 判定脚本未全绿（rc=${rc_y}）"
  printf '%s\n' "$out_y" | sed -e 's/^/        | /'
fi

if printf '%s\n' "$out_y" | grep -q 'AC-Y-3:.*\[PASS\]' && printf '%s\n' "$out_y" | grep -q 'AC-Y-4:.*\[PASS\]'; then
  ok "TC-Y-2 T0a/T0b=done 与 gh #4/#6=CLOSED 对账一致（AC-Y-3/AC-Y-4）"
else
  ko "TC-Y-2 状态对账未通过（AC-Y-3/AC-Y-4 非 PASS）"
fi

if printf '%s\n' "$out_y" | grep -q 'AC-Y-5:.*\[PASS\]' && printf '%s\n' "$out_y" | grep -q 'AC-Y-7:.*\[PASS\]' && printf '%s\n' "$out_y" | grep -q 'AC-Y-8:.*\[PASS\]'; then
  ok "TC-Y-5 nightly/stable 限定、TC 计数=46、T14/T2/T7/T1/T11 承载齐全（AC-Y-5/7/8）"
else
  ko "TC-Y-5 覆盖率/计数/承载判据未通过"
fi

if printf '%s\n' "$out_y" | grep -q 'AC-Y-12:.*\[PASS\]'; then
  ok "TC-Y-7 check-standard-drift.sh 不劣化（AC-Y-12）"
else
  ko "TC-Y-7 漂移劣化（AC-Y-12 非 PASS）"
fi

CASE="TC-Y-3（负例·状态 fail-closed）"
awk -F'|' 'BEGIN{OFS="|"} /^\| T0a /{$5=" in_progress "} {print}' "$LEDG" >"$T_Y/l3.md"
if "$CTL" --ledger "$T_Y/l3.md" >"$T_Y/o3.txt" 2>&1; then
  ko "TC-Y-3 负例恒真：T0a=in_progress 仍判通过"
elif grep -q 'AC-Y-3:.*\[FAIL\]' "$T_Y/o3.txt"; then
  ok "TC-Y-3 负例生效：T0a 非 done 被 AC-Y-3 检出"
else
  ko "TC-Y-3 非零但未指到 AC-Y-3"
fi

CASE="TC-Y-4（负例·critical / 负责人）"
awk -F'|' 'BEGIN{OFS="|"} /^\| T3 /{gsub(/critical: true/,"")} {print}' "$LEDG" >"$T_Y/l4a.md"
if "$CTL" --ledger "$T_Y/l4a.md" >"$T_Y/o4a.txt" 2>&1; then
  ko "TC-Y-4① 负例恒真：删条件 critical 后仍通过（AC-Y-6）"
elif grep -q 'AC-Y-6:.*\[FAIL\]' "$T_Y/o4a.txt"; then
  ok "TC-Y-4① 删一条 critical: true → AC-Y-6 检出（集合不再相等）"
else
  ko "TC-Y-4① 非零但未指到 AC-Y-6"
fi
awk -F'|' 'BEGIN{OFS="|"} /^\| T12 /{$6=" test-acceptor "} {print}' "$LEDG" >"$T_Y/l4b.md"
if "$CTL" --ledger "$T_Y/l4b.md" >"$T_Y/o4b.txt" 2>&1; then
  ko "TC-Y-4② 负例恒真：T12 负责人=test-acceptor 仍通过（AC-Y-9）"
elif grep -q 'AC-Y-9:.*\[FAIL\]' "$T_Y/o4b.txt"; then
  ok "TC-Y-4② T12 负责人改 test-acceptor → AC-Y-9 检出（独立性违规）"
else
  ko "TC-Y-4② 非零但未指到 AC-Y-9"
fi

CASE="TC-Y-6（幂等）"
"$CTL" >"$T_Y/i1.txt" 2>&1
ir1=$?
"$CTL" >"$T_Y/i2.txt" 2>&1
ir2=$?
if [ "$ir1" = "$ir2" ] && cmp -s "$T_Y/i1.txt" "$T_Y/i2.txt"; then
  ok "TC-Y-6a 判定脚本幂等（两次 rc=$ir1/$ir2 且输出逐字节一致）"
else
  ko "TC-Y-6a 判定脚本非幂等（rc=$ir1/${ir2}）"
fi
if [ -n "$BODYF" ]; then
  bash "$RETIRE" --in "$BODYF" --out "$T_Y/ret2.md" >/dev/null 2>&1
  n_ref2="$(grep -cE '^> \*\*.*：见 docs/tasks/issue-3\.md' "$T_Y/ret2.md")"
  # 引用行期望值随退役推进增长：4（#35 时点）→ 6（#35×4 + #39×2，Issue #39 TZ-5）
  if [ "$n_ref2" = "6" ]; then
    ok "TC-Y-6b 退役替换幂等（对已退役正文再执行 → 引用行仍为 6）"
  else
    ko "TC-Y-6b 退役替换非幂等（引用行=${n_ref2}，期望 6）"
  fi
else
  skipped "TC-Y-6b" "${BODY_WHY}"
fi

CASE="TC-Y-8（离线降级语义）"
mkdir -p "$T_Y/bin"
printf '#!/bin/sh\nexit 127\n' >"$T_Y/bin/gh"
chmod +x "$T_Y/bin/gh"
PATH="$T_Y/bin:$PATH" "$CTL" >"$T_Y/o8a.txt" 2>&1
rc8a=$?
if [ "$rc8a" -eq 2 ]; then
  ok "TC-Y-8a gh 不可用且默认 --online → 退出码 2（fail-closed，不得算通过）"
else
  ko "TC-Y-8a gh 不可用时未 fail-closed（rc=${rc8a}，期望 2）"
fi
if [ -n "$BODYF" ]; then
  PATH="$T_Y/bin:$PATH" "$CTL" --offline --body "$BODYF" >"$T_Y/o8b.txt" 2>&1
  rc8b=$?
  if [ "$rc8b" -eq 0 ] && grep -q 'AC-Y-4:.*\[NOT_VERIFIED\]' "$T_Y/o8b.txt"; then
    ok "TC-Y-8b 显式 --offline → AC-Y-4 记 NOT_VERIFIED，其余照判（rc=0）"
  else
    ko "TC-Y-8b --offline 降级语义不符（rc=${rc8b}）"
  fi
else
  skipped "TC-Y-8b" "${BODY_WHY}"
fi

CASE="TC-Y-9（防自指污染）"
cp "$LEDG" "$T_Y/p9.md"
printf '\n本表使用 critical: true 标注关键路径；负责人可为 test-acceptor。\n' >>"$T_Y/p9.md"
if "$CTL" --ledger "$T_Y/p9.md" >"$T_Y/o9.txt" 2>&1; then
  if grep -q 'AC-Y-6:.*\[PASS\]' "$T_Y/o9.txt" && grep -q 'AC-Y-9:.*\[PASS\]' "$T_Y/o9.txt"; then
    ok "TC-Y-9 说明文字被污染后 AC-Y-6/AC-Y-9 计数与集合不变"
  else
    ko "TC-Y-9 污染后 AC-Y-6/9 判据异常"
  fi
else
  ko "TC-Y-9 说明文字被计入（污染后判定非零）"
fi

# TC-Y-10：分两半（原文 AC-Y-10④ 与 v4 收紧后的锚互斥，见 PR body 的规格冲突说明）
#   (a) 注入**粗体任务行**（匹配 AC-Y-1 锚 `^\| \*\*T[0-9]`）→ AC-Y-1 必须 FAIL（证明判据**非恒真**）
#   (b) 注入 §7 风险表式的 `| **TUI…` 行 → AC-Y-1 必须**仍 PASS**（证明锚**未过宽**，v4 F1 收紧保持）
CASE="TC-Y-10a（防恒真）"
if [ -n "$BODYF" ]; then
  cp "$BODYF" "$T_Y/b10a.md"
  printf '%s\n' '| **T1** | 注入行（负例） | — | 主 Agent | 主 Agent | 待建 | — | — | — |' >>"$T_Y/b10a.md"
  if "$CTL" --body "$T_Y/b10a.md" >"$T_Y/o10a.txt" 2>&1; then
    ko "TC-Y-10a 判据恒真：注入粗体任务行后 AC-Y-1 仍为 0"
  elif grep -q 'AC-Y-1:.*\[FAIL\]' "$T_Y/o10a.txt"; then
    ok "TC-Y-10a 注入粗体任务行 → AC-Y-1 检出（判据非恒真）"
  else
    ko "TC-Y-10a 非零但未指到 AC-Y-1"
  fi
else
  skipped "TC-Y-10a" "${BODY_WHY}"
fi
CASE="TC-Y-10b（防锚过宽）"
if [ -n "$BODYF" ]; then
  cp "$BODYF" "$T_Y/b10b.md"
  printf '%s\n' '| **TUI 终端兼容性（CJK 宽度、resize）** | 中/中 | 缓解 | — |' >>"$T_Y/b10b.md"
  if "$CTL" --body "$T_Y/b10b.md" >"$T_Y/o10b.txt" 2>&1 && grep -q 'AC-Y-1:.*\[PASS\]' "$T_Y/o10b.txt"; then
    ok "TC-Y-10b **TUI…（非 T+数字）不误命中 → 锚保持收紧（v4 F1）"
  else
    ko "TC-Y-10b 锚过宽回归：**TUI… 行使 AC-Y-1 非零"
  fi
else
  skipped "TC-Y-10b" "${BODY_WHY}"
fi

CASE="TC-Y-11（负例·内容迁移存活）"
grep -v '^| T0a |' "$LEDG" >"$T_Y/l11.md"
if "$CTL" --ledger "$T_Y/l11.md" >"$T_Y/o11.txt" 2>&1; then
  ko "TC-Y-11 负例恒真：删台账 T0a 行后仍通过（AC-Y-1b）"
elif grep -q 'AC-Y-1b:.*\[FAIL\]' "$T_Y/o11.txt"; then
  ok "TC-Y-11 删台账 T0a 行 → AC-Y-1b 检出（内容未存活）"
else
  ko "TC-Y-11 非零但未指到 AC-Y-1b"
fi

CASE="TC-Y-12（负例·覆盖率限定）"
awk '{ if ($0 ~ /^\| 覆盖率 \|/) gsub(/固定日期 nightly/,"固定日期 X"); print }' "$LEDG" >"$T_Y/l12.md"
if "$CTL" --ledger "$T_Y/l12.md" >"$T_Y/o12.txt" 2>&1; then
  ko "TC-Y-12 负例恒真：去掉 nightly 后仍通过（AC-Y-5）"
elif grep -q 'AC-Y-5:.*\[FAIL\]' "$T_Y/o12.txt"; then
  ok "TC-Y-12 §9 覆盖率行去掉 nightly → AC-Y-5 检出"
else
  ko "TC-Y-12 非零但未指到 AC-Y-5"
fi

CASE="TC-Y-13（负例·承载补全）"
grep -v '^| T14 |' "$LEDG" >"$T_Y/l13.md"
if "$CTL" --ledger "$T_Y/l13.md" >"$T_Y/o13.txt" 2>&1; then
  ko "TC-Y-13 负例恒真：删 T14 行后仍通过（AC-Y-8）"
elif grep -q 'AC-Y-8:.*\[FAIL\]' "$T_Y/o13.txt"; then
  ok "TC-Y-13 删 T14 行 → AC-Y-8 检出"
else
  ko "TC-Y-13 非零但未指到 AC-Y-8"
fi

rm -rf "$T_Y"

# ════════════ TC-X-1/2/7/8/9/10/11/12：Issue #32 分期术语一致性负例（TX-5）════════════
# 判据主体：scripts/check-phasing-consistency.sh（AC-1..AC-9 / AC-11）。
#
# 三条硬纪律（防「负例恒真」）：
#   1) **必须断言「具体那条 AC 红」且 rc == 1**：只断言 rc != 0 **不够** —— 判据在
#      **结构性缺陷**（缺文件/缺锚点/缺列）时返回 rc=2（fail-closed），那会让负例
#      **恒真**。故每条破坏注入都同时断言「退出码 == 1」**且**「输出含期望的
#      `[FAIL] AC-x`」。
#   2) **临时副本必须「干净可用」**：判据用 $BASH_SOURCE/.. 解析仓库根，且其 AC-11 会
#      调用 scripts/check-standard-drift.sh（其标准映射表的**真源侧**同时含
#      `docs/**` 与 `.pi/agents/*.md`）。故副本必须复现**完整相对布局**：
#      `scripts/` + `docs/` + `.pi/` **三目录整拷**；缺任一 → AC-11 fail-closed
#      （rc=2）→ 负例又变成恒真。
#   3) **三向对照**：TC-X-7 在**未注入破坏**时跑同款判据 → rc == 0 且无 FAIL，
#      与 TC-X-1 / TC-X-2 构成「破坏→非零、未破坏→零」的三向对照。
CASE="TC-X（Issue #32 分期术语一致性负例）"
T_X="$(mktemp -d)" || {
  printf 'ERROR: mktemp 失败\n' >&2
  exit 2
}
X_REPO="$T_X/repo"
X_ADR12="docs/design/decisions/adr-012-phasing-and-verification-gates.md"
X_ADR14="docs/design/decisions/adr-014-concurrency-model.md"
X_CLI="docs/design/product/cli-surface.md"
X_OUT=""
X_RC=0

x_reset() { # 重建「干净可用」临时副本（三目录整拷 → 复现相对布局）
  rm -rf "$X_REPO"
  mkdir -p "$X_REPO"
  cp -R "$ROOT_DIR/scripts" "$X_REPO/scripts"
  cp -R "$ROOT_DIR/docs" "$X_REPO/docs"
  cp -R "$ROOT_DIR/.pi" "$X_REPO/.pi"
}

x_run() { # 运行判据：stdout+stderr → ${X_OUT}，退出码 → ${X_RC}
  X_OUT="$(LC_ALL=C bash "$X_REPO/scripts/check-phasing-consistency.sh" 2>&1)"
  X_RC=$?
  printf '%s\n' "$X_OUT" >"$T_X/last.out"
}

x_expect_fail() { # $1=TC 名 $2=说明 $3..=期望 FAIL 正则（ERE，**全部**须命中）
  local tc="$1" desc="$2"
  local p missing=""
  shift 2
  if [ "$X_RC" -eq 2 ]; then
    ko "${tc} ${desc} → rc=2（fail-closed，结构性缺陷）而非 1：负例恒真，副本布局或注入有误"
    return 0
  fi
  if [ "$X_RC" -ne 1 ]; then
    ko "${tc} ${desc} → 期望 rc=1，实际 rc=${X_RC}"
    return 0
  fi
  for p in "$@"; do
    printf '%s\n' "$X_OUT" | grep -qE -- "$p" || missing="${missing} ${p}"
  done
  if [ -z "$missing" ]; then
    ok "${tc} ${desc} → rc=1 且期望 FAIL 全部命中"
  else
    ko "${tc} ${desc} → rc=1 但缺少期望 FAIL：${missing}"
  fi
}

x_verdicts() { # $1=判据输出文件 → stdout：判定行（PASS/FAIL）+ 汇总行
  grep -E '^(\[PASS\]|\[FAIL\]|PHASING CHECK SUMMARY)' "$1"
}

# --- TC-X-7（防恒真·正向对照）：未注入破坏 → rc=0 且全绿 ---------------------
CASE="TC-X-7（防恒真·正向对照）"
printf '\n===== %s：未注入破坏 → rc=0（三向对照的零侧）=====\n' "$CASE"
x_reset
x_run
printf '%s\n' "$X_OUT" >"$T_X/x7.out"
if [ "$X_RC" -eq 0 ] &&
  ! printf '%s\n' "$X_OUT" | grep -q '^\[FAIL\]' &&
  printf '%s\n' "$X_OUT" | grep -qF '[PASS] AC-1①' &&
  printf '%s\n' "$X_OUT" | grep -qF '[PASS] AC-6②'; then
  ok "TC-X-7 未注入破坏 → rc=0 且 AC-1①/AC-6② 全 PASS（与 TC-X-1/2 构成三向对照）"
else
  ko "TC-X-7 未注入破坏时应 rc=0 且无 FAIL，实际 rc=${X_RC}"
fi

# --- TC-X-1（AC-10①）：删 adr-012 的 M1a 行 → 必须精确指 AC-1 ----------------
CASE="TC-X-1（删 adr-012 的 M1a 行）"
printf '\n===== %s：删 adr-012 的 M1a 行 =====\n' "$CASE"
x_reset
grep -vF '| **M1a** |' "$X_REPO/$X_ADR12" >"$T_X/x1.md"
mv "$T_X/x1.md" "$X_REPO/$X_ADR12"
x_run
x_expect_fail "TC-X-1" "删 adr-012 的 M1a 行" '^\[FAIL\] AC-1① '

# --- TC-X-2（AC-10②）：cli-surface §5 某行期次改回裸 M1 → 必须指 AC-6 ---------
CASE="TC-X-2（§5 期次改回裸 M1）"
printf '\n===== %s：cli-surface §5 期次改回裸 M1 =====\n' "$CASE"
x_reset
sed -e 's#带 prompt 作为首条输入 | M1a |#带 prompt 作为首条输入 | M1 |#' \
  "$X_REPO/$X_CLI" >"$T_X/x2.md"
mv "$T_X/x2.md" "$X_REPO/$X_CLI"
x_run
x_expect_fail "TC-X-2" "cli-surface §5 期次改回裸 M1" '^\[FAIL\] AC-6② '

# --- TC-X-8（防自指污染）：§5 说明文字（非表格行）追加 M1/M1a → 判定与计数不变 -
CASE="TC-X-8（防自指污染·说明文字不计入）"
printf '\n===== %s：§5 说明文字追加 M1（M1a）=====\n' "$CASE"
x_reset
awk 'BEGIN { ins = 0 }
     { if (ins == 0 && $0 ~ /^## 6\./) {
         print "> 说明（负例注入·非表格行）：本阶段为 M1（M1a），M1 为汇总口径，不得计入期次统计。"
         ins = 1
       }
       print }' "$X_REPO/$X_CLI" >"$T_X/x8.md"
mv "$T_X/x8.md" "$X_REPO/$X_CLI"
x_run
printf '%s\n' "$X_OUT" >"$T_X/x8.out"
if [ "$X_RC" -ne 0 ]; then
  ko "TC-X-8 §5 说明文字追加 M1/M1a → 期望 rc=0，实际 rc=${X_RC}"
elif ! diff -q <(x_verdicts "$T_X/x7.out") <(x_verdicts "$T_X/x8.out") >/dev/null; then
  ko "TC-X-8 §5 说明文字追加 M1/M1a → 判定结果发生变化（说明文字被计入，自指污染）"
elif ! diff -q <(grep -F 'AC-6 实测：§5 表格数据行数=' "$T_X/x7.out") \
  <(grep -F 'AC-6 实测：§5 表格数据行数=' "$T_X/x8.out") >/dev/null; then
  ko "TC-X-8 §5 说明文字追加 M1/M1a → AC-6 计数发生变化"
else
  ok "TC-X-8 §5 说明文字追加 M1/M1a → rc=0 且判定与计数逐行不变（行锚定生效）"
fi

# --- TC-X-9（AC-5 / AC-5b 负例）：双文件各注入一处「第一期」→ 两条都要红 -------
CASE="TC-X-9（双文件注入「第一期」）"
printf '\n===== %s：adr-014 与 cli-surface 各注入「第一期」=====\n' "$CASE"
x_reset
printf '\n（负例注入：第一期术语残留。）\n' >>"$X_REPO/$X_ADR14"
printf '\n（负例注入：第一期术语残留。）\n' >>"$X_REPO/$X_CLI"
x_run
x_expect_fail "TC-X-9" "adr-014 与 cli-surface 各注入一处「第一期」" \
  '^\[FAIL\] AC-5① ' '^\[FAIL\] AC-5b '

# --- TC-X-10（AC-6b③ 负例）：§7 期次值删掉一条命令 → 必须指 AC-6b③ -----------
CASE="TC-X-10（§7 删掉一条命令）"
printf '\n===== %s：cli-surface §7 期次值删掉 /quit =====\n' "$CASE"
x_reset
sed -e 's#`/compact` `/copy` `/quit` #`/compact` `/copy` #' \
  "$X_REPO/$X_CLI" >"$T_X/x10.md"
mv "$T_X/x10.md" "$X_REPO/$X_CLI"
x_run
x_expect_fail "TC-X-10" "§7 期次值删掉 /quit" '^\[FAIL\] AC-6b③ '

# --- TC-X-11（AC-2 负例）：M1a 出口条件改为「待定」→ 必须指 AC-2 ---------------
CASE="TC-X-11（M1a 出口条件改为「待定」）"
printf '\n===== %s：adr-012 M1a 出口条件改为「待定」=====\n' "$CASE"
x_reset
awk '{ if ($0 ~ /^\| \*\*M1a\*\* \|/) {
         print "| **M1a** | 负例注入（出口条件占位） | 待定 |"
         next
       }
       print }' "$X_REPO/$X_ADR12" >"$T_X/x11.md"
mv "$T_X/x11.md" "$X_REPO/$X_ADR12"
x_run
x_expect_fail "TC-X-11" "M1a 出口条件改为「待定」" '^\[FAIL\] AC-2 M1a 出口条件为空或占位'

# --- TC-X-12（AC-6d② 负例·防静默取一侧）：删 §6 差异登记注 → 必须指 AC-6d② ---
CASE="TC-X-12（删 §6 差异登记注）"
printf '\n===== %s：cli-surface §6 差异登记注被删除 =====\n' "$CASE"
x_reset
grep -vF '与 Epic #3 §2.3 字面的差异' "$X_REPO/$X_CLI" >"$T_X/x12.md"
mv "$T_X/x12.md" "$X_REPO/$X_CLI"
x_run
x_expect_fail "TC-X-12" "§6 差异登记注被删除" '^\[FAIL\] AC-6d② '

rm -rf "$T_X"

# ════════════ TC-Z-2 / TC-Z-3 / TC-Z-7：Issue #39 Epic #3 正文迁移负例（TZ-4）════════════
# 判据主体：scripts/check-issue3-migration.sh（AC-1..AC-8；支持 `--body PATH` / `--ledger PATH` /
#           `--offline`）与 scripts/check-task-ledger.sh（AC-Y-1 的引用行期望值 = **6**）。
#
# 三条硬纪律（与 TC-X 同源，防「负例恒真」）：
#   1) **既断言非零、又断言指名**：只断言 rc != 0 **不够** —— 判据在**前置不满足**时返回
#      rc=2（fail-closed），那会让负例恒真。故每条破坏注入都同时要求「期望的 `AC-x … [FAIL]`」
#      出现（rc=2 时输出为「前置不满足…」→ grep 落空 → 判 ko，不会假通过）。
#   2) **副本破坏只在 mktemp 目录内**：真实仓库文件与 Epic #3 发布产物均不被修改。
#   3) **两侧破坏**：TC-Z-7 对引用行「减 1（6 → 5）」与「加 1（6 → 7）」**两侧**都注入，
#      证明「恰 6」既防**遗漏**也防**冒充**。
CASE="TC-Z-2/TC-Z-3/TC-Z-7（Issue #39 正文迁移负例）"
T_Z="$(mktemp -d)" || {
  printf 'ERROR: mktemp 失败\n' >&2
  exit 2
}
CIM_Z="${ROOT_DIR}/scripts/check-issue3-migration.sh"
CTL_Z="${ROOT_DIR}/scripts/check-task-ledger.sh"
LEDG_Z="${ROOT_DIR}/docs/tasks/issue-3.md"
WT_Z="${ROOT_DIR}/scripts/run-with-timeout.sh"
# 引用行 ②（§12 环境事实）逐字：删掉它即「引用行遗漏」的破坏注入。
REF2_Z='> **环境事实（实测）**：见 docs/tasks/issue-3.md §12。'
BODY_Z=""
BODY_Z_RC=0
BODY_Z_ERR=""
# 0.8.1 发布门（#197 批次）：同 gh_body3 —— 3 次尝试 + 1s/2s 退避吸收 gh 504 抖动；
# 取不到仍走既有 skipped 路径（BODY_Z_WHY 如实归因），断言面不变。
gh_body_z() { # $1=超时秒 $2=输出文件 → 成功 rc=0；3 次全失败 rc=1
  local i
  for i in 1 2 3; do
    if "${WT_Z}" "$1" gh issue view 3 --json body -q .body >"$2" 2>/dev/null && [ -s "$2" ]; then
      return 0
    fi
    [ "$i" -lt 3 ] && sleep "$i"
  done
  return 1
}
if gh_body_z 90 "${T_Z}/body.md"; then
  BODY_Z="${T_Z}/body.md"
else
  BODY_Z_RC=1
  BODY_Z_ERR="gh issue view 3 三次尝试均失败（含 1s/2s 退避）"
  printf '        ! 取正文失败：%s\n' "${BODY_Z_ERR}"
fi
BODY_Z_WHY="未能取得正文：rc=${BODY_Z_RC}"
if [ -n "${BODY_Z_ERR}" ]; then
  BODY_Z_WHY="未能取得正文：rc=${BODY_Z_RC}；stderr 首行=$(printf '%s\n' "${BODY_Z_ERR}" | head -n 1)"
fi

# --- TC-Z-2（AC-2 负例）：正文副本删掉引用行 ② → 必须非零且指 AC-2 ---------------
CASE="TC-Z-2（删引用行 ② → AC-2）"
if [ -n "${BODY_Z}" ]; then
  grep -vF "${REF2_Z}" "${BODY_Z}" >"${T_Z}/b2.md"
  if "${CIM_Z}" --offline --body "${T_Z}/b2.md" >"${T_Z}/o2.txt" 2>&1; then
    ko "TC-Z-2 负例恒真：删掉引用行 ② 后 check-issue3-migration.sh 仍判通过"
  elif grep -q 'AC-2:.*\[FAIL\]' "${T_Z}/o2.txt"; then
    ok "TC-Z-2 删引用行 ② → 判定非零且 AC-2 检出（引用行形态计数 ≠ 2）"
  else
    ko "TC-Z-2 非零但未指到 AC-2（疑似 rc=2 前置不满足 → 负例恒真）"
    sed -e 's/^/        | /' "${T_Z}/o2.txt"
  fi
else
  skipped "TC-Z-2" "${BODY_Z_WHY}"
fi

# --- TC-Z-3（AC-3 负例）：台账副本 §11.1 删 1 行数据行 → 必须非零且指 AC-3 ---------
# 判据面在**台账**（§11.1 数据行下界 22），故破坏注入走 `--ledger`（正文不参与）。
CASE="TC-Z-3（§11.1 删 1 行数据行 → AC-3）"
# shellcheck disable=SC2016  # awk 单引号内的 `$0` 为 awk 语义（有意，非 shell 展开）
awk 'BEGIN { d = 0 } { if (d == 0 && $0 ~ /^\| F1 \|/) { d = 1; next } print }' \
  "${LEDG_Z}" >"${T_Z}/l3.md"
if "${CIM_Z}" --offline --ledger "${T_Z}/l3.md" >"${T_Z}/o3.txt" 2>&1; then
  ko "TC-Z-3 负例恒真：§11.1 删 1 行数据行（22 → 21）后判定脚本仍判通过"
elif grep -q 'AC-3:.*\[FAIL\]' "${T_Z}/o3.txt"; then
  ok "TC-Z-3 §11.1 删 1 行数据行（22 → 21）→ 判定非零且 AC-3 检出（逐小节下界）"
else
  ko "TC-Z-3 非零但未指到 AC-3（疑似 rc=2 前置不满足 → 负例恒真）"
  sed -e 's/^/        | /' "${T_Z}/o3.txt"
fi

# --- TC-Z-7①（AC-8 负例·遗漏侧）：引用行 6 → 5 → check-task-ledger.sh 必须非零 ---
CASE="TC-Z-7①（引用行 6 → 5·遗漏侧）"
if [ -n "${BODY_Z}" ]; then
  grep -vF "${REF2_Z}" "${BODY_Z}" >"${T_Z}/b7a.md"
  rc_z7a=0
  "${CTL_Z}" --body "${T_Z}/b7a.md" >"${T_Z}/o7a.txt" 2>&1 || rc_z7a=$?
  if [ "${rc_z7a}" -eq 0 ]; then
    ko "TC-Z-7① 负例恒真：引用行 6 → 5 后 check-task-ledger.sh 仍判通过"
  elif grep -q 'AC-Y-1:.*\[FAIL\]' "${T_Z}/o7a.txt"; then
    ok "TC-Z-7① 引用行 6 → 5（遗漏）→ 判定非零（rc=${rc_z7a}）且 AC-Y-1 检出"
  else
    ko "TC-Z-7① 非零但未指到 AC-Y-1（疑似 rc=2 前置不满足 → 负例恒真）"
    sed -e 's/^/        | /' "${T_Z}/o7a.txt"
  fi
else
  skipped "TC-Z-7①" "${BODY_Z_WHY}"
fi

# --- TC-Z-7②（AC-8 负例·冒充侧）：引用行 6 → 7 → check-task-ledger.sh 必须非零 ---
CASE="TC-Z-7②（引用行 6 → 7·冒充侧）"
if [ -n "${BODY_Z}" ]; then
  cp "${BODY_Z}" "${T_Z}/b7b.md"
  printf '%s\n' '> **负例注入（冒充引用行，TC-Z-7②）**：见 docs/tasks/issue-3.md §9。' >>"${T_Z}/b7b.md"
  rc_z7b=0
  "${CTL_Z}" --body "${T_Z}/b7b.md" >"${T_Z}/o7b.txt" 2>&1 || rc_z7b=$?
  if [ "${rc_z7b}" -eq 0 ]; then
    ko "TC-Z-7② 负例恒真：引用行 6 → 7 后 check-task-ledger.sh 仍判通过"
  elif grep -q 'AC-Y-1:.*\[FAIL\]' "${T_Z}/o7b.txt"; then
    ok "TC-Z-7② 引用行 6 → 7（冒充）→ 判定非零（rc=${rc_z7b}）且 AC-Y-1 检出"
  else
    ko "TC-Z-7② 非零但未指到 AC-Y-1（疑似 rc=2 前置不满足 → 负例恒真）"
    sed -e 's/^/        | /' "${T_Z}/o7b.txt"
  fi
else
  skipped "TC-Z-7②" "${BODY_Z_WHY}"
fi

rm -rf "${T_Z}"

# ════════════ TC-F-4 / TC-F-5：Issue #47 提交后自动格式化纪律（文档机械断言）════════════
# 背景（Issue #47 §1）：pi-lens 的自动重排 / 自动修正会发生在 `git commit` **之后**，
#   制造「被验证产物 ≠ 被提交产物」的静默偏差。TF-1 / TF-2 已把处置纪律写入
#   `docs/agents/templates/appendix/lessons.md`（小节「## 1. 提交后自动格式化的处置」）与
#   `docs/agents/templates/git-conventions.md`（§7「提交后工作区必须为空」）。
#   ★ Issue #70（双轨化）：原载体 `workflow.md` 已将条款正文下沉到 appendix/lessons.md，
#     本组断言改指**新载体**（条款仍然存在、强度不变）；workflow.md 仅保留链接引用。
#   AC-5：把「条款存在」钉成**关键词计数**断言（防条款被后续编辑**静默删除**）。
#   AC-6：**反向**断言 —— 条款正文**不得**进 `docs/agents/AGENTS.global.md`
#         （该文件是**仓库真源**，只以链接引用 workflow.md；生成物是全局副本 ~/.pi/agent/AGENTS.md）。
# 三条纪律：
#   1) 变量引用一律 `${VAR}` 定界（scripts/check-locale-robust.sh 禁「裸 `$VAR` 紧邻非 ASCII」）；
#   2) 探针须**自证有鉴别力**：TC-F-5 的「0 命中」若探针认不出条款正文，就是恒真断言
#      ⇒ 同一组特征串在 workflow.md 上必须 ≥ 1；
#   3) 计数为 0 / 文件缺失时**打印实际计数**（不打印「命中 / 未命中」这类无信息量文案）。
# 位置说明：本文件按 Issue 顺序追加分组，故 #47 紧随 #39（TC-Z）之后、SUMMARY 之前。
CASE="TC-F-4（AC-5·关键词计数）"
printf '\n===== %s：两处条款关键词计数（防条款被静默删除）=====\n' "${CASE}"

# Issue #70（双轨化）后：相关条款自 workflow.md **迁入** appendix/lessons.md；
# 故本条改指条款的**新载体**（断言强度不变；workflow.md 已不再承载条款正文）。
WF47="${ROOT_DIR}/docs/agents/templates/appendix/lessons.md"
GC47="${ROOT_DIR}/docs/agents/templates/git-conventions.md"
AG47="${ROOT_DIR}/docs/agents/AGENTS.global.md"

# 关键词清单：**每行一个**（含空格的 `git status` 用逐行读，不做词拆分）
F47_WF_KEYS='提交后
git status
语义等价
sync-standard.sh
drift'
# AC-6 的条款正文特征串（**条款独有**：现行 AGENTS.global.md 中 0 命中，见 Issue #47 §5.1 基线）
F47_AG_KEYS='提交后必检
重排前
比对等价
提交后自动格式化的处置'

# 字面（-F）计数：文件缺失 / 读取失败 → 0（判定在外层，绝不静默）
f47_count() { # $1=文件 $2=字面子串 → stdout=非负整数
  local n
  n="$(grep -c -F -- "$2" "$1" 2>/dev/null || true)"
  case "${n:-}" in
  '' | *[!0-9]*) printf '0\n' ;;
  *) printf '%s\n' "${n}" ;;
  esac
}

# 逐行关键字的计数扫描：stdout 每行 `关键字=计数`
f47_scan() { # $1=文件 $2=关键字（每行一个）→ stdout "关键字=计数"
  local f="$1" kw n
  printf '%s\n' "$2" | while IFS= read -r kw; do
    [ -n "${kw}" ] || continue
    n="$(f47_count "${f}" "${kw}")"
    printf '%s=%s\n' "${kw}" "${n}"
  done
}

F47_WF_SCAN="$(f47_scan "${WF47}" "${F47_WF_KEYS}")"
F47_WF_ZERO="$(printf '%s\n' "${F47_WF_SCAN}" | grep -v -E '=[1-9][0-9]*$' || true)"
F47_GC_N="$(f47_count "${GC47}" 'git status --porcelain')"
printf '        · appendix/lessons.md 实际计数：\n'
printf '%s\n' "${F47_WF_SCAN}" | sed -e 's/^/          /'
printf '        · git-conventions.md 「git status --porcelain」实际计数：%s\n' "${F47_GC_N}"
if [ -z "${F47_WF_ZERO}" ] && [ "${F47_GC_N}" -ge 1 ]; then
  ok "TC-F-4（AC-5）两处条款关键词计数全部 ≥1（appendix/lessons.md 五项；git-conventions.md porcelain=${F47_GC_N}）"
else
  ko "TC-F-4（AC-5）条款关键词缺失或为 0 → 实际计数：appendix/lessons.md[$(printf '%s' "${F47_WF_ZERO}" | tr '\n' ' ')] git-conventions.md porcelain=${F47_GC_N}"
fi

# TC-F-5：反向断言（AC-6）—— 条款正文不得进 AGENTS.global.md。
# 防恒真（两条）：
#   (a) 同一组特征串在条款新载体 appendix/lessons.md 上必须 ≥1（否则探针无鉴别力「0 命中」无意义）；
#   (b) **[ -f "${AG47}" ] 显式存在性检查**——文件缺失时所有计数退化为 0，若只比计数，
#       反向断言会**假绿（fail-open）**；故真源文件必须存在。
CASE="TC-F-5（AC-6·反向断言）"
printf '\n===== %s：条款正文不得进 AGENTS.global.md（含探针鉴别力自证）=====\n' "${CASE}"
F47_AG_SCAN="$(f47_scan "${AG47}" "${F47_AG_KEYS}")"
F47_AG_HIT="$(printf '%s\n' "${F47_AG_SCAN}" | grep -E '=[1-9][0-9]*$' || true)"
F47_WF_SAME="$(f47_scan "${WF47}" "${F47_AG_KEYS}")"
F47_WF_LOW="$(printf '%s\n' "${F47_WF_SAME}" | grep -v -E '=[1-9][0-9]*$' || true)"
printf '        · AGENTS.global.md 实际计数（期望全 0）：\n'
printf '%s\n' "${F47_AG_SCAN}" | sed -e 's/^/          /'
printf '        · 同组特征串在 appendix/lessons.md 实际计数（期望全 ≥1，探针鉴别力）：\n'
printf '%s\n' "${F47_WF_SAME}" | sed -e 's/^/          /'
if [ -f "${AG47}" ] && [ -z "${F47_AG_HIT}" ] && [ -z "${F47_WF_LOW}" ]; then
  ok "TC-F-5（AC-6）条款正文未进 AGENTS.global.md（特征串 0 命中；同组串在 appendix/lessons.md 均 ≥1 ⇒ 探针非恒真）"
else
  ko "TC-F-5（AC-6）反向断言失败 → AGENTS.global.md 存在=$([ -f "${AG47}" ] && printf yes || printf no)；实际命中[$(printf '%s' "${F47_AG_HIT}" | tr '\n' ' ')]；探针在 appendix/lessons.md 未命中[$(printf '%s' "${F47_WF_LOW}" | tr '\n' ' ')]"
fi

# ════════════ TC-B-4 / TC-B-5：Issue #54 本地分支卫生（文档机械断言 + 临时仓库 WARN 非恒真）════════════
# 背景（Issue #54 §3）：AC-3 把 `git-conventions.md §2` 早已存在但**从未被核验**的
#   「合并后删除分支」规则钉进 `docs/agents/templates/workflow.md` 的 DoD 节（S8 行）；AC-2 提供
#   离线 warn-only 检查脚本 `scripts/check-branch-hygiene.sh`（只查本地、任何路径 rc=0）。
#   AC-5 要求把二者变成**负例**：① 条款关键词计数（防条款被后续编辑**静默删除**）；
#   ② 在**临时 git 仓库**里真的造出「存在非 main 分支」局面 ⇒ 脚本确实输出 `[WARN]`。
#   两场景（main-only / 增一分支）**都要断言**：只断言单场景的用例会退化成恒真。
# 三条纪律（与 TC-F-4/F-5 同款）：
#   1) 变量引用一律 `${VAR}` 定界（scripts/check-locale-robust.sh 禁「裸 `$VAR` 紧邻非 ASCII」）；
#   2) 探针须**自证有鉴别力**：TC-B-5 的「远端关键字 0 命中」若探针认不出关键字，就是恒真
#      断言 ⇒ 同一探针须在对照片（含三个关键字的字面文本）上 ≥1 命中；
#   3) 计数为 0 / 目录或仓库构造失败时**打印实际值**，绝不静默降级。
# 位置说明：本文件按 Issue 顺序追加分组，故 #54 紧随 #47（TC-F）之后、SUMMARY 之前。
WF54="${ROOT_DIR}/docs/agents/templates/workflow.md"
HYG54="${ROOT_DIR}/scripts/check-branch-hygiene.sh"

# 计数（字面 -F）：**文件**与**文本**两个入口；文件缺失 / 读取失败 → 0（判定在外层，绝不静默）
b54_count_file() { # $1=文件 $2=字面子串 → stdout=命中行数
  local n
  n="$(grep -c -F -- "$2" "$1" 2>/dev/null || true)"
  case "${n:-}" in
  '' | *[!0-9]*) printf '0\n' ;;
  *) printf '%s\n' "${n}" ;;
  esac
}

b54_count_text() { # $1=文本 $2=字面子串 → stdout=命中行数
  local n
  n="$(printf '%s\n' "$1" | grep -c -F -- "$2" 2>/dev/null || true)"
  case "${n:-}" in
  '' | *[!0-9]*) printf '0\n' ;;
  *) printf '%s\n' "${n}" ;;
  esac
}

# BRANCH HYGIENE SUMMARY 的字段取值（取最后一行 SUMMARY）
b54_summary_field() { # $1=脚本输出 $2=字段名（total / non_main / rc）→ stdout=数值
  printf '%s\n' "$1" | grep '^BRANCH HYGIENE SUMMARY' | tail -n 1 | sed -n "s/.*$2=\([0-9][0-9]*\).*/\1/p"
}

# 检查目标行（证明 `--repo DIR` 被真正采纳，而不是静默回落到别处）
b54_target_of() { # $1=脚本输出 → stdout=INFO 检查目标 的值
  printf '%s\n' "$1" | sed -n 's/^INFO  检查目标 = //p' | head -n 1
}

# TC-B-4（AC-5① / AC-3）：**只在 DoD 节范围内**计数。全文件计数会被别处的 `git branch`
#   污染 ⇒ 即使 S8 行的条款被静默删除，全文件断言仍绿（假绿）。故必须限定节范围。
CASE="TC-B-4（AC-5①·DoD 节关键词计数）"
printf '\n===== %s：DoD 节内 `删除分支` / `git branch` 计数 ≥1（防条款被静默删除）=====\n' "${CASE}"
B54_DOD="$(sed -n '/^## 7\. 交付物清单/,/^## 8\./p' "${WF54}" 2>/dev/null || true)"
B54_DOD_N="$(printf '%s\n' "${B54_DOD}" | sed -e '/^$/d' | grep -c '' || true)"
B54_DEL="$(b54_count_text "${B54_DOD}" '删除分支')"
B54_GB="$(b54_count_text "${B54_DOD}" 'git branch')"
printf '        · DoD 节范围锚 = `## 7. 交付物清单` → `## 8.`；实测非空行数 = %s（期望 ≥1，否则锚失效）\n' "${B54_DOD_N}"
printf '        · DoD 节内 `删除分支` 命中行数 = %s（期望 ≥1）\n' "${B54_DEL}"
printf '        · DoD 节内 `git branch` 命中行数 = %s（期望 ≥1）\n' "${B54_GB}"
if [ "${B54_DOD_N}" -ge 1 ] && [ "${B54_DEL}" -ge 1 ] && [ "${B54_GB}" -ge 1 ]; then
  ok "TC-B-4（AC-5①）DoD 节内「删除分支」=${B54_DEL}、「git branch」=${B54_GB}（节非空 ${B54_DOD_N} 行；两计数均 ≥1）"
else
  ko "TC-B-4（AC-5①）DoD 节关键词缺失或为 0 → 实际值：节非空行数=${B54_DOD_N}、「删除分支」=${B54_DEL}、「git branch」=${B54_GB}"
fi

# TC-B-5（AC-5② / AC-2）：临时 git 仓库两场景。
#   (a) 只有 main        ⇒ 输出含 `[OK]`、无 `[WARN]`、SUMMARY total=1 non_main=0、rc=0
#   (b) 再增一分支 tmp-extra ⇒ 输出含 `[WARN]`、无 `[OK]`、SUMMARY total=2 non_main=1、rc=0
#   （b）是关键：**证明 `[WARN]` 分支可达**，否则「warn-only 恒 rc=0」会掩盖「永远不打 WARN」。
#   另断言脚本内 `ls-remote` / `fetch` / `gh` 合计 0 命中（离线），且**同一探针**在对照片 ≥1（防恒真）。
CASE="TC-B-5（AC-5②·临时仓库 WARN 非恒真）"
printf '\n===== %s：临时 git 仓库 (a) 仅 main ⇒ [OK] ｜ (b) 增一分支 ⇒ [WARN]（两场景均 rc=0）=====\n' "${CASE}"
B54_TMP="$(mktemp -d "${TMPDIR:-/tmp}/soxbot-b54.XXXXXX" 2>/dev/null || true)"
if [ -z "${B54_TMP}" ] || [ ! -d "${B54_TMP}" ]; then
  ko "TC-B-5（AC-5②）无法创建临时目录（mktemp -d 失败；实际值 B54_TMP=[${B54_TMP}]）"
else
  B54_REPO="${B54_TMP}/repo"
  mkdir -p "${B54_REPO}"
  B54_INIT_RC=0
  git -C "${B54_REPO}" init -q -b main >/dev/null 2>&1 || B54_INIT_RC=$?
  B54_CMT_RC=0
  if [ "${B54_INIT_RC}" -eq 0 ]; then
    git -C "${B54_REPO}" -c commit.gpgsign=false -c user.name=neg-b54 -c user.email=neg-b54@example.invalid \
      commit -q --allow-empty -m 'neg-b54 init' >/dev/null 2>&1 || B54_CMT_RC=$?
  fi
  if [ "${B54_INIT_RC}" -ne 0 ] || [ "${B54_CMT_RC}" -ne 0 ]; then
    ko "TC-B-5（AC-5②）临时仓库构造失败 → 无法判定（实际值：git init rc=${B54_INIT_RC}、git commit rc=${B54_CMT_RC}）；不静默跳过"
  else
    # ---- 场景 (a)：只有 main
    B54_A_RC=0
    B54_A="$(bash "${HYG54}" --repo "${B54_REPO}" 2>/dev/null)" || B54_A_RC=$?
    B54_A_OK="$(b54_count_text "${B54_A}" '[OK]')"
    B54_A_WARN="$(b54_count_text "${B54_A}" '[WARN]')"
    B54_A_TOTAL="$(b54_summary_field "${B54_A}" total)"
    B54_A_NM="$(b54_summary_field "${B54_A}" non_main)"
    B54_A_TARGET="$(b54_target_of "${B54_A}")"
    # ---- 场景 (b)：增一分支 tmp-extra（驱动脚本**同一入口** --repo）
    B54_ADD_RC=0
    git -C "${B54_REPO}" checkout -q -b tmp-extra >/dev/null 2>&1 || B54_ADD_RC=$?
    B54_B_RC=0
    B54_B="$(bash "${HYG54}" --repo "${B54_REPO}" 2>/dev/null)" || B54_B_RC=$?
    B54_B_OK="$(b54_count_text "${B54_B}" '[OK]')"
    B54_B_WARN="$(b54_count_text "${B54_B}" '[WARN]')"
    B54_B_TOTAL="$(b54_summary_field "${B54_B}" total)"
    B54_B_NM="$(b54_summary_field "${B54_B}" non_main)"
    B54_B_TARGET="$(b54_target_of "${B54_B}")"
    B54_BRANCHES="$(git -C "${B54_REPO}" for-each-ref --format='%(refname:short)' refs/heads/ 2>/dev/null | tr '\n' ' ')"
    # ---- 离线断言：脚本内三关键字合计 0 命中（含对照片自证探针有鉴别力）
    B54_REMOTE_N=$(($(b54_count_file "${HYG54}" 'ls-remote') + $(b54_count_file "${HYG54}" 'fetch') + $(b54_count_file "${HYG54}" 'gh')))
    B54_HYG_N="$(b54_count_file "${HYG54}" '' || true)"
    B54_CTRL='git ls-remote --heads origin'
    B54_CTRL="${B54_CTRL}
git fetch origin --prune"
    B54_CTRL="${B54_CTRL}
gh pr list --state open"
    B54_CTRL_N=$(($(b54_count_text "${B54_CTRL}" 'ls-remote') + $(b54_count_text "${B54_CTRL}" 'fetch') + $(b54_count_text "${B54_CTRL}" 'gh')))
    printf '        · (a) 仅 main：rc=%s ｜ `[OK]` 行=%s ｜ `[WARN]` 行=%s ｜ SUMMARY total=%s non_main=%s ｜ 检查目标=[%s]\n' \
      "${B54_A_RC}" "${B54_A_OK}" "${B54_A_WARN}" "${B54_A_TOTAL}" "${B54_A_NM}" "${B54_A_TARGET}"
    printf '        · (b) 增分支后（HEAD 分支=%s；refs/heads/=[%s]；checkout rc=%s）：rc=%s ｜ `[OK]` 行=%s ｜ `[WARN]` 行=%s ｜ SUMMARY total=%s non_main=%s ｜ 检查目标=[%s]\n' \
      "$(git -C "${B54_REPO}" rev-parse --abbrev-ref HEAD 2>/dev/null)" "${B54_BRANCHES}" "${B54_ADD_RC}" \
      "${B54_B_RC}" "${B54_B_OK}" "${B54_B_WARN}" "${B54_B_TOTAL}" "${B54_B_NM}" "${B54_B_TARGET}"
    printf '        · 离线探针：脚本内 ls-remote+fetch+gh 合计 = %s（期望 0；脚本源 %s 行）｜ 对照片同一探针合计 = %s（期望 ≥1，探针鉴别力）\n' \
      "${B54_REMOTE_N}" "${B54_HYG_N}" "${B54_CTRL_N}"
    if [ "${B54_A_RC}" -eq 0 ] && [ "${B54_A_OK}" -ge 1 ] && [ "${B54_A_WARN}" -eq 0 ] &&
      [ "${B54_A_TOTAL}" = "1" ] && [ "${B54_A_NM}" = "0" ] && [ "${B54_A_TARGET}" = "${B54_REPO}" ] &&
      [ "${B54_ADD_RC}" -eq 0 ] &&
      [ "${B54_B_RC}" -eq 0 ] && [ "${B54_B_OK}" -eq 0 ] && [ "${B54_B_WARN}" -ge 1 ] &&
      [ "${B54_B_TOTAL}" = "2" ] && [ "${B54_B_NM}" = "1" ] && [ "${B54_B_TARGET}" = "${B54_REPO}" ] &&
      [ "${B54_HYG_N}" -ge 1 ] && [ "${B54_REMOTE_N}" -eq 0 ] && [ "${B54_CTRL_N}" -ge 1 ]; then
      ok "TC-B-5（AC-5②）(a) 仅 main → [OK] total=1 non_main=0 rc=${B54_A_RC}；(b) 增分支 → [WARN] total=2 non_main=1 rc=${B54_B_RC}（两场景均断言；--repo 目标=临时仓库；脚本内 ls-remote/fetch/gh 合计 ${B54_REMOTE_N} 命中，探针对照片 ${B54_CTRL_N} 命中）"
    else
      ko "TC-B-5（AC-5②）临时仓库场景断言失败 → 实际值：a{rc=${B54_A_RC},[OK]=${B54_A_OK},[WARN]=${B54_A_WARN},total=${B54_A_TOTAL},non_main=${B54_A_NM},target=[${B54_A_TARGET}]} b{rc=${B54_B_RC},[OK]=${B54_B_OK},[WARN]=${B54_B_WARN},total=${B54_B_TOTAL},non_main=${B54_B_NM},target=[${B54_B_TARGET}],checkout_rc=${B54_ADD_RC}} offline{script_hits=${B54_REMOTE_N},script_lines=${B54_HYG_N},control_hits=${B54_CTRL_N}}"
    fi
  fi
  rm -rf "${B54_TMP}"
fi

# ════════════ TC-N-1 / TC-N-2：Issue #53「报告落盘 / 固定字段自报」条款（文档机械断言）════════════
# 背景（Issue #53 §1 / AC-6）：#53 把两条纪律写入**四锚**（A/B/C/D）——
#   ① 报告落盘证据必须可核（`行数`/`字节`/`wc -l -c`/`对账`/`补交`/`lines=`/`bytes=`）；
#   ② **不得以他人转述替代证据**（新增 / 直接可取的 `artifact 路径`）。
#   AC-6① 要求把「条款存在」钉成**区间内关键词计数**断言（防条款被后续编辑**静默删除**）；
#   AC-6② 要求该探针**自证有鉴别力**（对照片必须 0 命中、真值必须 ≥1，二者必须不同）
#        且 **fail-closed**（锚标题缺失 / 区间为空 ⇒ 立即 FAIL，绝不把「区间空 ⇒ 计数 0」
#        误判成通过，也不静默跳过）。
#
# ★★ 区间抽取**一律用 `sed -n '/起/,/止/p'`，禁止 `awk '/起/,/止/'` ★★
#   当终止锚也能匹配起始行时（例如起 `^### X`、止 `^### `），BSD awk 会在**首行同时匹配两端**
#   ⇒ 区间退化为 1 行，关键词计数假 0（假红/假绿皆可能）。sed 无此行为（本机实测）。
#   故本处锚点字符串内**不得出现 `/`**（sed 以 `/` 为定界符）。
#
# 三条纪律（与 TC-F-4/F-5、TC-B-4/B-5 同款）：
#   1) 变量引用一律 `${VAR}` 定界（scripts/check-locale-robust.sh）；
#   2) 探针自证鉴别力（对照片 0 命中 + 真值 ≥1 + 两者必须不同）；
#   3) 计数为 0 / 文件缺失 / 锚缺失时**打印实际值**并判 FAIL，绝不静默降级。
# 位置说明：本文件按 Issue 顺序追加分组，故 #53 紧随 #54（TC-B）之后、SUMMARY 之前。
WF53="${ROOT_DIR}/docs/agents/templates/workflow.md"
TG53="${ROOT_DIR}/docs/agents/templates/testing-gates.md"
# Issue #70：转述证据条款自 issue-guide.md §10.3 迁入 appendix/lessons.md §4
# （锚 D 不再指向 issue-guide.md，故 IG53 变量已随之下线）。
TN53="${ROOT_DIR}/docs/agents/templates/appendix/tuning.md"
LS53="${ROOT_DIR}/docs/agents/templates/appendix/lessons.md"

# 对照片特征串：**必然不存在**于本仓库任何流程文档（用于 TC-N-2① 的「无」侧）
N53_ABSENT='__N53_ABSENT_PROBE__'

# 非法 / 非数值 → 0（判定在外层，绝不静默）
n53_num() { # $1=任意字符串 → stdout=非负整数
  case "${1:-}" in
  '' | *[!0-9]*) printf '0\n' ;;
  *) printf '%s\n' "$1" ;;
  esac
}

n53_count_file() { # $1=文件 $2=ERE → stdout=命中行数（文件缺失 → 0）
  local n
  n="$(grep -c -E -- "$2" "$1" 2>/dev/null || true)"
  n53_num "${n}"
}

n53_count_text() { # $1=文本 $2=字面子串（-F）→ stdout=命中行数
  local n
  n="$(printf '%s\n' "$1" | grep -c -F -- "$2" 2>/dev/null || true)"
  n53_num "${n}"
}

n53_nonempty() { # $1=文本 → stdout=非空行数（空文本 → 0，不会因 printf 的换行假计 1 行）
  local n
  n="$(printf '%s\n' "$1" | sed -e '/^$/d' | grep -c '' || true)"
  n53_num "${n}"
}

n53_field() { # $1=N53PROBE 机器行所在输出 $2=字段名（title/region/ctrl/keysum/zeros）→ stdout=数值
  printf '%s\n' "$1" | sed -n "s/.*${2}=\([0-9][0-9]*\).*/\1/p" | tail -n 1
}

# 单锚探针：stdout = 诊断行 + 末尾机器行 `N53PROBE name=… title=… region=… ctrl=… keysum=… zeros=… rc=…`
#   rc=0 ⇒ 标题锚存在 ∧ 区间非空 ∧ 每个关键词计数 ≥1 ∧ 对照片 0 命中 ∧ 关键词项数 ≥1
n53_probe() { # $1=锚名 $2=文件 $3=标题锚(ERE) $4=起始锚(ERE) $5=终止锚(ERE) $6=关键词（每行一个）
  local name="$1" file="$2" title="$3" start="$4" end="$5" keys="$6"
  local title_n region region_n ctrl_n kw n keysum zeros kw_n bad kwhits
  bad=0
  keysum=0
  zeros=0
  kw_n=0
  kwhits=""
  if [ ! -f "${file}" ]; then
    printf '        · 锚 %s FAIL：锚缺失（文件不存在：%s）\n' "${name}" "${file}"
    printf 'N53PROBE name=%s title=0 region=0 ctrl=0 keysum=0 zeros=0 kw_n=0 rc=1\n' "${name}"
    return 1
  fi
  title_n="$(n53_count_file "${file}" "${title}")"
  # ★ 区间抽取：sed（**不是** awk；见上文陷阱说明）
  region="$(sed -n "/${start}/,/${end}/p" "${file}" 2>/dev/null || true)"
  region_n="$(n53_nonempty "${region}")"
  ctrl_n="$(n53_count_text "${region}" "${N53_ABSENT}")"
  # 关键词按**行**读（`wc -l -c` 含空格 ⇒ 不可按空白拆分）
  while IFS= read -r kw; do
    [ -n "${kw}" ] || continue
    kw_n=$((kw_n + 1))
    n="$(n53_count_text "${region}" "${kw}")"
    kwhits="${kwhits}${kw}=${n} "
    keysum=$((keysum + n))
    if [ "${n}" -lt 1 ]; then
      zeros=$((zeros + 1))
    fi
  done <<N53_KW_EOF
${keys}
N53_KW_EOF
  printf '        · 锚 %s：标题锚命中=%s ｜ 区间非空行数=%s ｜ 关键词项数=%s ｜ 关键词计数：%s\n' \
    "${name}" "${title_n}" "${region_n}" "${kw_n}" "${kwhits}"
  printf '        · 锚 %s：对照片 `%s` 同区间命中=%s（期望 0）\n' "${name}" "${N53_ABSENT}" "${ctrl_n}"
  # fail-closed：文件/标题锚/区间/关键词项任一缺失 ⇒ FAIL（绝不把「区间空 ⇒ 计数 0」当通过）
  if [ "${title_n}" -lt 1 ]; then
    printf '        · 锚 %s FAIL：锚缺失（标题锚 [%s] 在 %s 命中 %s 次）\n' "${name}" "${title}" "${file}" "${title_n}"
    bad=1
  fi
  if [ "${region_n}" -lt 1 ]; then
    printf '        · 锚 %s FAIL：锚缺失/区间为空（[%s] → [%s] 非空行 %s 行）\n' "${name}" "${start}" "${end}" "${region_n}"
    bad=1
  fi
  if [ "${kw_n}" -lt 1 ]; then
    printf '        · 锚 %s FAIL：关键词清单为空（0 项 ⇒ 断言会恒真，必须 FAIL）\n' "${name}"
    bad=1
  fi
  if [ "${zeros}" -gt 0 ]; then
    printf '        · 锚 %s FAIL：关键词计数为 0 的有 %s 项（真实计数见上）\n' "${name}" "${zeros}"
    bad=1
  fi
  if [ "${ctrl_n}" -ne 0 ]; then
    printf '        · 锚 %s FAIL：对照片 `%s` 命中 %s 次（期望 0 ⇒ 探针恒真）\n' "${name}" "${N53_ABSENT}" "${ctrl_n}"
    bad=1
  fi
  printf 'N53PROBE name=%s title=%s region=%s ctrl=%s keysum=%s zeros=%s kw_n=%s rc=%s\n' \
    "${name}" "${title_n}" "${region_n}" "${ctrl_n}" "${keysum}" "${zeros}" "${kw_n}" "${bad}"
  if [ "${bad}" -ne 0 ]; then
    return 1
  fi
  return 0
}

# 四锚：A（报告落盘 / 自报口径）与 B（落盘条款）在 appendix/tuning.md，
#       C 在 testing-gates.md，D 在 appendix/lessons.md（D 的终止锚不存在 ⇒ 取到文件尾）
# Issue #70：A/B 原在 workflow.md，随双轨化迁入 tuning.md（本处改指新载体，断言强度不变）。
N53_NAMES=(A B C D)
N53_FILES=("${TN53}" "${TN53}" "${TG53}" "${LS53}")
N53_TITLE_A=('^## 3\.' '^## 3\.' '^## 6\. 验收报告' '^## 4\. 不得以他人转述替代证据')
N53_START_A=('^## 3\.' '^## 3\.' '^## 6\. 验收报告' '^## 4\. 不得以他人转述替代证据')
N53_END_A=('^## 4\.' '^## 4\.' '^## 7\.' '^## 5\.')
N53_KW_A='行数
字节
wc -l -c
对账
补交
lines=
bytes='
N53_KW_B='落盘
行数'
N53_KW_D='转述
artifact 路径'
N53_KEYS_LISTS=("${N53_KW_A}" "${N53_KW_B}" "${N53_KW_B}" "${N53_KW_D}")
N53_SED_C=(
  "sed -n '/^## 3\./,/^## 4\./p' docs/agents/templates/appendix/tuning.md"
  "sed -n '/^## 3\./,/^## 4\./p' docs/agents/templates/appendix/tuning.md"
  "sed -n '/^## 6\. 验收报告/,/^## 7\./p' docs/agents/templates/testing-gates.md"
  "sed -n '/^## 4\./,/^## 5\./p' docs/agents/templates/appendix/lessons.md"
)

CASE="TC-N-1（Issue #53·AC-6①·四锚存在 + 关键词计数）"
printf '\n===== %s：四锚标题存在 + 区间内关键词计数全部 ≥1（防条款被静默删除）=====\n' "${CASE}"
printf '        · 区间抽取一律 `sed -n ...`（**禁 awk**；awk 在「终止锚也能匹配起始行」时会退化为 1 行）：\n'
N53_I=0
while [ "${N53_I}" -lt 4 ]; do
  printf '          %s: %s\n' "${N53_NAMES[${N53_I}]}" "${N53_SED_C[${N53_I}]}"
  N53_I=$((N53_I + 1))
done
N53_N=4
N53_FAILN=0
N53_I=0
while [ "${N53_I}" -lt "${N53_N}" ]; do
  N53_RC=0
  N53_OUT="$(n53_probe "${N53_NAMES[${N53_I}]}" "${N53_FILES[${N53_I}]}" "${N53_TITLE_A[${N53_I}]}" \
    "${N53_START_A[${N53_I}]}" "${N53_END_A[${N53_I}]}" "${N53_KEYS_LISTS[${N53_I}]}")" || N53_RC=$?
  printf '%s\n' "${N53_OUT}"
  N53_TITLE_R[${N53_I}]="$(n53_field "${N53_OUT}" title)"
  N53_REGION_R[${N53_I}]="$(n53_field "${N53_OUT}" region)"
  N53_CTRL_R[${N53_I}]="$(n53_field "${N53_OUT}" ctrl)"
  N53_KEYS_R[${N53_I}]="$(n53_field "${N53_OUT}" keysum)"
  N53_ZEROS_R[${N53_I}]="$(n53_field "${N53_OUT}" zeros)"
  N53_KWN_R[${N53_I}]="$(n53_field "${N53_OUT}" kw_n)"
  N53_RCS_R[${N53_I}]="${N53_RC}"
  if [ "${N53_RC}" -ne 0 ]; then
    N53_FAILN=$((N53_FAILN + 1))
  fi
  N53_I=$((N53_I + 1))
done
N53_DESC="A{title=${N53_TITLE_R[0]},region=${N53_REGION_R[0]},kw=${N53_KWN_R[0]},keysum=${N53_KEYS_R[0]},zeros=${N53_ZEROS_R[0]},rc=${N53_RCS_R[0]}} B{title=${N53_TITLE_R[1]},region=${N53_REGION_R[1]},kw=${N53_KWN_R[1]},keysum=${N53_KEYS_R[1]},zeros=${N53_ZEROS_R[1]},rc=${N53_RCS_R[1]}} C{title=${N53_TITLE_R[2]},region=${N53_REGION_R[2]},kw=${N53_KWN_R[2]},keysum=${N53_KEYS_R[2]},zeros=${N53_ZEROS_R[2]},rc=${N53_RCS_R[2]}} D{title=${N53_TITLE_R[3]},region=${N53_REGION_R[3]},kw=${N53_KWN_R[3]},keysum=${N53_KEYS_R[3]},zeros=${N53_ZEROS_R[3]},rc=${N53_RCS_R[3]}}"
if [ "${N53_FAILN}" -eq 0 ]; then
  ok "TC-N-1（AC-6①）四锚标题存在 + 区间关键词计数全部 ≥1（A:7 项/B:2 项/C:2 项/D:2 项；失败锚数=${N53_FAILN}；实测 ${N53_DESC}）"
else
  ko "TC-N-1（AC-6①）锚存在性/关键词计数失败（失败锚数=${N53_FAILN}）→ 各锚实际值：${N53_DESC}"
fi

CASE="TC-N-2（Issue #53·AC-6②·探针鉴别力自证 + fail-closed）"
printf '\n===== %s：对照片 0 命中 / 真值 ≥1（有鉴别力）｜锚缺失即判 FAIL（fail-closed 自证）=====\n' "${CASE}"
N53_N2_BAD=0
N53_I=0
while [ "${N53_I}" -lt "${N53_N}" ]; do
  printf '        · 锚 %s：对照片 `%s` 命中=%s ｜ 真值关键词合计命中=%s ｜ 关键词项数=%s ⇒ 区分度(%s vs %s)%s\n' \
    "${N53_NAMES[${N53_I}]}" "${N53_ABSENT}" "${N53_CTRL_R[${N53_I}]}" "${N53_KEYS_R[${N53_I}]}" "${N53_KWN_R[${N53_I}]}" \
    "${N53_CTRL_R[${N53_I}]}" "${N53_KEYS_R[${N53_I}]}" "$([ "${N53_CTRL_R[${N53_I}]}" != "${N53_KEYS_R[${N53_I}]}" ] && printf '（不同 ⇒ 有鉴别力）' || printf '（相同 ⇒ 无鉴别力）')"
  # ① 对照片必须 0；② 真值必须 ≥1 且必须与对照片**不同**（否则探针恒真/恒假）；③ 关键词项数 ≥1
  if [ "${N53_CTRL_R[${N53_I}]}" -ne 0 ] || [ "${N53_KEYS_R[${N53_I}]}" -lt 1 ] ||
    [ "${N53_CTRL_R[${N53_I}]}" = "${N53_KEYS_R[${N53_I}]}" ] || [ "${N53_KWN_R[${N53_I}]}" -lt 1 ]; then
    N53_N2_BAD=$((N53_N2_BAD + 1))
  fi
  N53_I=$((N53_I + 1))
done
N53_CTRLSUM_N=0
N53_I=0
while [ "${N53_I}" -lt "${N53_N}" ]; do
  N53_CTRLSUM_N=$((N53_CTRLSUM_N + N53_CTRL_R[${N53_I}]))
  N53_I=$((N53_I + 1))
done
# ③ fail-closed 自证：对**不存在的锚**调用同一探针 ⇒ 必须 rc≠0 且打印「锚缺失」
#   （若探针把「区间为空」当作「计数 0 ⇒ 通过」，这里就会 rc=0 ⇒ 自证失败）
N53_FC_RC=0
N53_FC_OUT="$(n53_probe 'N53-FC' "${WF53}" '^### __N53_ABSENT_ANCHOR__' '^### __N53_ABSENT_ANCHOR__' '^### S8 合并归档' '行数')" || N53_FC_RC=$?
printf '%s\n' "${N53_FC_OUT}"
N53_FC_HIT="$(n53_count_text "${N53_FC_OUT}" '锚缺失')"
printf '        · fail-closed 自证实际值：不存在的锚 → rc=%s（期望 ≠0）｜ 输出含「锚缺失」的行数=%s（期望 ≥1）\n' \
  "${N53_FC_RC}" "${N53_FC_HIT}"
if [ "${N53_FC_RC}" -eq 0 ] || [ "${N53_FC_HIT}" -lt 1 ]; then
  N53_N2_BAD=$((N53_N2_BAD + 1))
fi
# 四锚自身未通过 ⇒ 鉴别力/区分度断言无意义，一律计 FAIL（不静默）
if [ "${N53_FAILN}" -ne 0 ]; then
  N53_N2_BAD=$((N53_N2_BAD + 1))
fi
if [ "${N53_N2_BAD}" -eq 0 ]; then
  ok "TC-N-2（AC-6②）探针有鉴别力（对照片合计命中=${N53_CTRLSUM_N}=0，四锚真值合计=${N53_KEYS_R[0]}+${N53_KEYS_R[1]}+${N53_KEYS_R[2]}+${N53_KEYS_R[3]} 均 ≥1 且与 0 不同）+ fail-closed 自证成立（不存在锚 → rc=${N53_FC_RC}≠0 且打印「锚缺失」${N53_FC_HIT} 行）"
else
  ko "TC-N-2（AC-6②）失败（失败项数=${N53_N2_BAD}）→ 对照片合计命中=${N53_CTRLSUM_N}（期望 0）；四锚 ctrl/keysum= A{${N53_CTRL_R[0]}/${N53_KEYS_R[0]}} B{${N53_CTRL_R[1]}/${N53_KEYS_R[1]}} C{${N53_CTRL_R[2]}/${N53_KEYS_R[2]}} D{${N53_CTRL_R[3]}/${N53_KEYS_R[3]}}；fail-closed 自证 rc=${N53_FC_RC}「锚缺失」行=${N53_FC_HIT}；四锚 TC-N-1 失败数=${N53_FAILN}"
fi

# ════════════ TC-W-1 ~ TC-W-5：Issue #57「不写全局标准目录」守卫（AC-6①~⑤）════════════
# 背景（Issue #57 §1/§4/§5）：两条防线 ——
#   ① **运行时守卫** `scripts/sync-standard.sh`：链接工作区（`.git` 是文件，或 `--git-dir`
#      ≠ `--git-common-dir`）+ `PI_AGENT_DIR` 非空未设 ⇒ **写盘前** fail-closed（rc=1、零写入、
#      stderr 含指引关键词）；旁路 `SYNC_ALLOW_GLOBAL_WRITE=1` / `--allow-global-write` ⇒ rc=0；
#      主工作区不误伤（rc=0）；`PI_AGENT_DIR=""`（显式空串）⇒ rc=1（视同未设置）。
#   ② **静态守卫** `scripts/check-no-global-writes.sh`：判据 1（写向量 W ∧ 全局目录字面量 L ∧
#      ¬PI_AGENT_DIR）/ 判据 2（`sync-standard.sh` 守卫关键词，防静默删除）/ 判据 3（隔离条款
#      关键词，防文档退化）；退出码 **0/1/2 三者不得混同**（2 = 自身错误 fail-closed）。
#
# ★★ 安全铁律（**本组被测的正是「防误写全局目录」**）：凡运行 `sync-standard.sh` 的步骤，
#    一律 `HOME=<mktemp -d>`（**隔离 HOME**）且**预建** `${HM}/.pi/agent`；真实 `~/.pi/agent`
#    **绝不进入任何命令**（本组内既不读也不写真实 HOME）。注入一律在 `mktemp -d` 的副本内。
#
# ★★ 区间抽取一律 `sed -n '/起/,/止/p'`，禁 `awk`（BSD awk 在起止同匹配首行时会截断成 1 行）。
#
# 三条纪律（与 TC-F-4/F-5、TC-B-4/B-5、TC-N-1/N-2 同款）：
#   1) 变量引用一律 `${VAR}` 定界（scripts/check-locale-robust.sh）；
#   2) 探针**自证有鉴别力**：对照片 0 命中 / 真值 ≥1，且**移除注入即转绿**（否则恒真/恒假）；
#   3) 计数为 0 / 目标缺失 / 锚缺失时**打印真实值**（rc、命中数、路径）并判 FAIL，绝不静默降级。
#
# 注入实现说明（TC-W-2）："副本内新增一行"以实现为**扫描面内新增一个单行 `*.sh`**，
#   行号确定为 `:1`，从而可**精确断言**"指名 文件:行号"；反向对照 = 删除该文件（即移除注入）。
N57_CHECKER="${ROOT_DIR}/scripts/check-no-global-writes.sh"
N57_SYNC="${ROOT_DIR}/scripts/sync-standard.sh"
N57_DOC="${ROOT_DIR}/docs/agents/templates/standard-sync.md"
N57_TMP="$(mktemp -d "${TMPDIR:-/tmp}/soxbot-n57.XXXXXX")"
N57_WBAD=0

n57_kw() { # $1=文件 $2=子串 → stdout=命中行数（grep -c 的 0 也照实返回）
  local n
  n="$(LC_ALL=C grep -c -e "$2" "$1" 2>/dev/null)" || n="${n:-0}"
  printf '%s\n' "${n:-0}"
}

n57_field() { # $1=检查器输出 $2=字段（violations/checked/rc）→ stdout=数值（缺 → 空串）
  printf '%s\n' "$1" | sed -n "s/.*NO-GLOBAL-WRITES SUMMARY .*${2}=\([0-9][0-9]*\).*/\1/p" | tail -n 1
}


n57_make_copy() { # $1=目标根 → 建立检查器所需**最小完整副本**（scripts/ + docs/agents/templates/standard-sync.md）
  local d="$1"
  mkdir -p "${d}/docs/agents/templates" || return 1
  cp -R "${ROOT_DIR}/scripts" "${d}/scripts" || return 1
  cp "${N57_DOC}" "${d}/docs/agents/templates/standard-sync.md" || return 1
  return 0
}

n57_run_checker() { # $1=仓库根 → stdout=检查器全量输出（rc 由调用方以 `|| rc=$?` 捕获）
  bash "$1/scripts/check-no-global-writes.sh" 2>&1
}

# ---------------------------------------------------------------- TC-W-1（AC-6⑤ 五场景）
CASE="TC-W-1（AC-6⑤·运行时守卫五场景）"
printf '\n===== %s：链接 wt + 未隔离 ⇒ rc=1 且零写入（四关键词齐）；两旁路 + 主工作区 ⇒ rc=0 且写入>0；PI_AGENT_DIR 空串 ⇒ rc=1 且零写入 =====\n' "${CASE}"
N57_H="$(mktemp -d "${TMPDIR:-/tmp}/soxbot-n57home.XXXXXX")"
N57_WT="${N57_TMP}/wt"
N57_WT_ADD=0
git -C "${ROOT_DIR}" worktree add --detach "${N57_WT}" HEAD >/dev/null 2>&1 || N57_WT_ADD=$?
printf '        · 隔离 HOME=%s ｜ 链接工作区=%s（worktree add rc=%s）｜ 隔离 HOME 与真实 HOME 相同？=%s（必须 no）\n' \
  "${N57_H}" "${N57_WT}" "${N57_WT_ADD}" "$([ "${N57_H}" = "${HOME:-}" ] && printf yes || printf no)"
[ "${N57_WT_ADD}" -eq 0 ] || N57_WBAD=$((N57_WBAD + 1))
[ "${N57_H}" = "${HOME:-}" ] && N57_WBAD=$((N57_WBAD + 1))
# (a) 链接工作区 + PI_AGENT_DIR **未设**（`env -u` 强制未设，免被外层环境污染）
N57_HA="${N57_H}/a"
mkdir -p "${N57_HA}/.pi/agent"
N57_OUT_A="${N57_TMP}/a.out"
N57_RC_A=0
env -u PI_AGENT_DIR HOME="${N57_HA}" bash "${N57_WT}/scripts/sync-standard.sh" >"${N57_OUT_A}" 2>&1 || N57_RC_A=$?
N57_W_A="$(find "${N57_HA}/.pi/agent" -mindepth 1 2>/dev/null | wc -l | tr -d ' ')"
N57_KW_A_PID="$(n57_kw "${N57_OUT_A}" 'PI_AGENT_DIR')"
N57_KW_A_ISO="$(n57_kw "${N57_OUT_A}" '隔离')"
N57_KW_A_WT="$(n57_kw "${N57_OUT_A}" 'worktree')"
N57_KW_A_ENV="$(n57_kw "${N57_OUT_A}" 'SYNC_ALLOW_GLOBAL_WRITE')"
N57_KW_A_HOME="$(n57_kw "${N57_OUT_A}" "${N57_H}")"
printf '        · (a) 链接 wt + 未隔离 ⇒ rc=%s（期望 1）｜ 隔离 HOME 内条目=%s（期望 0）｜ 关键词命中 PI_AGENT_DIR=%s 隔离=%s worktree=%s SYNC_ALLOW_GLOBAL_WRITE=%s（均期望 ≥1）｜ 输出含隔离 HOME 前缀=%s（期望 ≥1 ⇒ 证明隔离 HOME 真的生效）\n' \
  "${N57_RC_A}" "${N57_W_A}" "${N57_KW_A_PID}" "${N57_KW_A_ISO}" "${N57_KW_A_WT}" "${N57_KW_A_ENV}" "${N57_KW_A_HOME}"
if [ "${N57_RC_A}" -ne 1 ] || [ "${N57_W_A}" -ne 0 ] || [ "${N57_KW_A_PID}" -lt 1 ] || [ "${N57_KW_A_ISO}" -lt 1 ] ||
  [ "${N57_KW_A_WT}" -lt 1 ] || [ "${N57_KW_A_ENV}" -lt 1 ] || [ "${N57_KW_A_HOME}" -lt 1 ]; then
  N57_WBAD=$((N57_WBAD + 1))
fi
# (b) 环境变量旁路
N57_HB="${N57_H}/b"
mkdir -p "${N57_HB}/.pi/agent"
N57_OUT_B="${N57_TMP}/b.out"
N57_RC_B=0
env -u PI_AGENT_DIR HOME="${N57_HB}" SYNC_ALLOW_GLOBAL_WRITE=1 bash "${N57_WT}/scripts/sync-standard.sh" >"${N57_OUT_B}" 2>&1 || N57_RC_B=$?
N57_W_B="$(find "${N57_HB}/.pi/agent" -mindepth 1 2>/dev/null | wc -l | tr -d ' ')"
printf '        · (b) 环境变量旁路 SYNC_ALLOW_GLOBAL_WRITE=1 ⇒ rc=%s（期望 0）｜ 隔离 HOME 内写入条目=%s（期望 >0）\n' "${N57_RC_B}" "${N57_W_B}"
if [ "${N57_RC_B}" -ne 0 ] || [ "${N57_W_B}" -lt 1 ]; then
  N57_WBAD=$((N57_WBAD + 1))
fi
# (c) 命令行旁路
N57_HC="${N57_H}/c"
mkdir -p "${N57_HC}/.pi/agent"
N57_OUT_C="${N57_TMP}/c.out"
N57_RC_C=0
env -u PI_AGENT_DIR HOME="${N57_HC}" bash "${N57_WT}/scripts/sync-standard.sh" --allow-global-write >"${N57_OUT_C}" 2>&1 || N57_RC_C=$?
N57_W_C="$(find "${N57_HC}/.pi/agent" -mindepth 1 2>/dev/null | wc -l | tr -d ' ')"
printf '        · (c) 命令行旁路 --allow-global-write ⇒ rc=%s（期望 0）｜ 隔离 HOME 内写入条目=%s（期望 >0）\n' "${N57_RC_C}" "${N57_W_C}"
if [ "${N57_RC_C}" -ne 0 ] || [ "${N57_W_C}" -lt 1 ]; then
  N57_WBAD=$((N57_WBAD + 1))
fi
# (d) **主工作区**（本仓库 `$ROOT_DIR`）不加旁路 ⇒ rc=0（日常语义不误伤；仅写隔离 HOME）
N57_HD="${N57_H}/d"
mkdir -p "${N57_HD}/.pi/agent"
N57_OUT_D="${N57_TMP}/d.out"
N57_RC_D=0
# F-1（S6）：ROOT_DIR 若本身是**链接工作区**（`.git` 是文件），则本场景期望**反过来**——
#   守卫**应当**拒绝（rc=1、零写入）。原实现内嵌「ROOT_DIR = 主工作区」假设 ⇒ worktree 内跑套件会假红。
N57_D_IS_WT=0
[ -f "${ROOT_DIR}/.git" ] && N57_D_IS_WT=1
env -u PI_AGENT_DIR HOME="${N57_HD}" bash "${N57_SYNC}" >"${N57_OUT_D}" 2>&1 || N57_RC_D=$?
N57_W_D="$(find "${N57_HD}/.pi/agent" -mindepth 1 2>/dev/null | wc -l | tr -d ' ')"
printf '        · (d) 主工作区（%s）不加旁路 ⇒ rc=%s（隔离 HOME 内写入条目=%s）｜ ROOT_DIR 是链接工作区？=%s（=1 时本场景期望 rc=1/写入 0）\n' "${N57_SYNC}" "${N57_RC_D}" "${N57_W_D}" "${N57_D_IS_WT}"
if [ "${N57_D_IS_WT}" -eq 1 ]; then
  if [ "${N57_RC_D}" -ne 1 ] || [ "${N57_W_D}" -ne 0 ]; then
    N57_WBAD=$((N57_WBAD + 1))
    printf '        · (d) FAIL：ROOT_DIR 为链接工作区 ⇒ 期望守卫拒绝（rc=1/写入 0），实际 rc=%s/写入=%s\n' "${N57_RC_D}" "${N57_W_D}"
  fi
elif [ "${N57_RC_D}" -ne 0 ] || [ "${N57_W_D}" -lt 1 ]; then
  N57_WBAD=$((N57_WBAD + 1))
fi
# (e) PI_AGENT_DIR 显式空串（第三态：视同未设置）
N57_HE="${N57_H}/e"
mkdir -p "${N57_HE}/.pi/agent"
N57_OUT_E="${N57_TMP}/e.out"
N57_RC_E=0
env HOME="${N57_HE}" PI_AGENT_DIR="" bash "${N57_WT}/scripts/sync-standard.sh" >"${N57_OUT_E}" 2>&1 || N57_RC_E=$?
N57_W_E="$(find "${N57_HE}/.pi/agent" -mindepth 1 2>/dev/null | wc -l | tr -d ' ')"
N57_KW_E_PID="$(n57_kw "${N57_OUT_E}" 'PI_AGENT_DIR')"
printf '        · (e) PI_AGENT_DIR=""（显式空串）⇒ rc=%s（期望 1）｜ 隔离 HOME 内条目=%s（期望 0）｜ 关键词 PI_AGENT_DIR=%s（期望 ≥1）\n' \
  "${N57_RC_E}" "${N57_W_E}" "${N57_KW_E_PID}"
if [ "${N57_RC_E}" -ne 1 ] || [ "${N57_W_E}" -ne 0 ] || [ "${N57_KW_E_PID}" -lt 1 ]; then
  N57_WBAD=$((N57_WBAD + 1))
fi
if [ "${N57_WBAD}" -eq 0 ]; then
  ok "TC-W-1（AC-6⑤）五场景全部符合：a{rc=${N57_RC_A},写入=${N57_W_A},kw=${N57_KW_A_PID}/${N57_KW_A_ISO}/${N57_KW_A_WT}/${N57_KW_A_ENV},隔离HOME命中=${N57_KW_A_HOME}} b{rc=${N57_RC_B},写入=${N57_W_B}} c{rc=${N57_RC_C},写入=${N57_W_C}} d{rc=${N57_RC_D},写入=${N57_W_D}} e{rc=${N57_RC_E},写入=${N57_W_E}}（真实 HOME 全程未参与）"
else
  ko "TC-W-1（AC-6⑤）失败项数=${N57_WBAD} → 实际值：wt_add_rc=${N57_WT_ADD} ｜ a{rc=${N57_RC_A},写入=${N57_W_A},kw=${N57_KW_A_PID}/${N57_KW_A_ISO}/${N57_KW_A_WT}/${N57_KW_A_ENV},home=${N57_KW_A_HOME}} ｜ b{rc=${N57_RC_B},写入=${N57_W_B}} ｜ c{rc=${N57_RC_C},写入=${N57_W_C}} ｜ d{rc=${N57_RC_D},写入=${N57_W_D}} ｜ e{rc=${N57_RC_E},写入=${N57_W_E}} ｜ 隔离HOME=${N57_H} ｜ 诊断输出=${N57_TMP}/[abcde].out"
fi
N57_WT_RM=0
git -C "${ROOT_DIR}" worktree remove --force "${N57_WT}" >/dev/null 2>&1 || N57_WT_RM=$?
git -C "${ROOT_DIR}" worktree prune >/dev/null 2>&1 || true
printf '        · 清理：worktree remove rc=%s ｜ prune 已执行 ｜ wt 目录残留=%s（期望 0）\n' \
  "${N57_WT_RM}" "$([ -d "${N57_WT}" ] && printf 1 || printf 0)"

# ---------------------------------------------------------------- TC-W-2（AC-6① 判据 1 注入）
CASE="TC-W-2（AC-6①·判据 1 注入 + 反向转绿）"
printf '\n===== %s：副本扫描面新增一行「向全局目录写文件」的注入 ⇒ rc=1 且指名 文件:行号；移除该行 ⇒ rc=0 =====\n' "${CASE}"
N57_C2="${N57_TMP}/copy2"
N57_C2_MK=0
n57_make_copy "${N57_C2}" || N57_C2_MK=$?
N57_C2_OUT0=""
N57_C2_RC0=0
N57_C2_OUT0="$(n57_run_checker "${N57_C2}")" || N57_C2_RC0=$?
N57_C2_V0="$(n57_nument "$(n57_field "${N57_C2_OUT0}" violations)")"
N57_C2_K0="$(n57_nument "$(n57_field "${N57_C2_OUT0}" checked)")"
N57_INJ="${N57_C2}/scripts/zz-n57-injected.sh"
# ★ 注入串必须**间接构造**：本脚本自身也在判据 1 的扫描面内，
#   若同一行同时出现「重定向符」与「全局目录字面量」，检查器会**自我命中**（假红）。
N57_GT='>'
N57_BADLINE="printf x ${N57_GT} ~/.pi/agent/hack"
printf '%s\n' "${N57_BADLINE}" >"${N57_INJ}"
N57_C2_OUT1=""
N57_C2_RC1=0
N57_C2_OUT1="$(n57_run_checker "${N57_C2}")" || N57_C2_RC1=$?
N57_C2_V1="$(n57_nument "$(n57_field "${N57_C2_OUT1}" violations)")"
N57_C2_K1="$(n57_nument "$(n57_field "${N57_C2_OUT1}" checked)")"
N57_C2_NAMED="$(n57_nument "$(printf '%s\n' "${N57_C2_OUT1}" | LC_ALL=C grep -c -F 'zz-n57-injected.sh:1: 判据1违规' || true)")"
printf '        · 注入行内容=%s ｜ 注入位置=%s\n' "${N57_BADLINE}" "${N57_INJ}"
rm -f "${N57_INJ}"
N57_C2_OUT2=""
N57_C2_RC2=0
N57_C2_OUT2="$(n57_run_checker "${N57_C2}")" || N57_C2_RC2=$?
N57_C2_V2="$(n57_nument "$(n57_field "${N57_C2_OUT2}" violations)")"
N57_C2_K2="$(n57_nument "$(n57_field "${N57_C2_OUT2}" checked)")"
printf '        · 对照片（未注入）rc=%s violations=%s checked=%s（期望 0/0/≥1）｜ 注入后 rc=%s violations=%s checked=%s（期望 1/≥1/对照片+1）｜ 指名 `zz-n57-injected.sh:1: 判据1违规` 命中=%s（期望 ≥1）｜ 移除注入后 rc=%s violations=%s checked=%s（期望 0/0/=对照片 ⇒ 反向转绿）\n' \
  "${N57_C2_RC0}" "${N57_C2_V0}" "${N57_C2_K0}" "${N57_C2_RC1}" "${N57_C2_V1}" "${N57_C2_K1}" "${N57_C2_NAMED}" "${N57_C2_RC2}" "${N57_C2_V2}" "${N57_C2_K2}"
if [ "${N57_C2_MK}" -ne 0 ] || [ "${N57_C2_RC0}" -ne 0 ] || [ "${N57_C2_V0}" -ne 0 ] || [ "${N57_C2_K0}" -lt 1 ] ||
  [ "${N57_C2_RC1}" -ne 1 ] || [ "${N57_C2_V1}" -lt 1 ] || [ "${N57_C2_K1}" -ne "$((N57_C2_K0 + 1))" ] || [ "${N57_C2_NAMED}" -lt 1 ] ||
  [ "${N57_C2_RC2}" -ne 0 ] || [ "${N57_C2_V2}" -ne 0 ] || [ "${N57_C2_K2}" -ne "${N57_C2_K0}" ]; then
  N57_WBAD=$((N57_WBAD + 1))
  ko "TC-W-2（AC-6①）判据 1 注入未按预期（副本构建 rc=${N57_C2_MK}）→ 实际值：对照片{rc=${N57_C2_RC0},violations=${N57_C2_V0},checked=${N57_C2_K0}} 注入后{rc=${N57_C2_RC1},violations=${N57_C2_V1},checked=${N57_C2_K1}} 指名=${N57_C2_NAMED} 移除后{rc=${N57_C2_RC2},violations=${N57_C2_V2},checked=${N57_C2_K2}} ｜ 副本=${N57_C2}"
else
  ok "TC-W-2（AC-6①）判据 1 注入生效且反向转绿：对照片 rc=${N57_C2_RC0}/violations=${N57_C2_V0}/checked=${N57_C2_K0} ⇒ 注入后 rc=${N57_C2_RC1}/violations=${N57_C2_V1}/checked=${N57_C2_K1} 且指名命中=${N57_C2_NAMED} ⇒ 移除后 rc=${N57_C2_RC2}/violations=${N57_C2_V2}/checked=${N57_C2_K2}（探针有鉴别力，非恒真）"
fi

# ---------------------------------------------------------------- TC-W-3（AC-6② 判据 2 注入）
CASE="TC-W-3（AC-6②·判据 2 注入）"
printf '\n===== %s：副本的 sync-standard.sh 删掉 SYNC_ALLOW_GLOBAL_WRITE ⇒ 检查器 rc=1；还原 ⇒ rc=0 =====\n' "${CASE}"
N57_C3="${N57_TMP}/copy3"
N57_C3_MK=0
n57_make_copy "${N57_C3}" || N57_C3_MK=$?
N57_C3_SYNC="${N57_C3}/scripts/sync-standard.sh"
N57_C3_M0="$(n57_kw "${N57_C3_SYNC}" 'SYNC_ALLOW_GLOBAL_WRITE')"
N57_C3_OUT0=""
N57_C3_RC0=0
N57_C3_OUT0="$(n57_run_checker "${N57_C3}")" || N57_C3_RC0=$?
N57_C3_V0="$(n57_nument "$(n57_field "${N57_C3_OUT0}" violations)")"
LC_ALL=C sed -e 's/SYNC_ALLOW_GLOBAL_WRITE/__N57_REDACTED__/g' "${N57_C3_SYNC}" >"${N57_TMP}/w3.tmp" || true
cp "${N57_TMP}/w3.tmp" "${N57_C3_SYNC}"
N57_C3_M1="$(n57_kw "${N57_C3_SYNC}" 'SYNC_ALLOW_GLOBAL_WRITE')"
N57_C3_OUT1=""
N57_C3_RC1=0
N57_C3_OUT1="$(n57_run_checker "${N57_C3}")" || N57_C3_RC1=$?
N57_C3_V1="$(n57_nument "$(n57_field "${N57_C3_OUT1}" violations)")"
N57_C3_MARK="$(n57_nument "$(printf '%s\n' "${N57_C3_OUT1}" | LC_ALL=C grep -c -F '判据2违规' || true)")"
cp "${N57_SYNC}" "${N57_C3_SYNC}"
N57_C3_OUT2=""
N57_C3_RC2=0
N57_C3_OUT2="$(n57_run_checker "${N57_C3}")" || N57_C3_RC2=$?
N57_C3_V2="$(n57_nument "$(n57_field "${N57_C3_OUT2}" violations)")"
printf '        · 标记数 SYNC_ALLOW_GLOBAL_WRITE 删除前=%s（期望 ≥1）→ 删除后=%s（期望 0）｜ rc 基线=%s（violations=%s）→ 注入后=%s（期望 1，且 **不得** 为 2）violations=%s 判据2违规命中=%s ｜ 还原后 rc=%s violations=%s\n' \
  "${N57_C3_M0}" "${N57_C3_M1}" "${N57_C3_RC0}" "${N57_C3_V0}" "${N57_C3_RC1}" "${N57_C3_V1}" "${N57_C3_MARK}" "${N57_C3_RC2}" "${N57_C3_V2}"
if [ "${N57_C3_MK}" -ne 0 ] || [ "${N57_C3_RC0}" -ne 0 ] || [ "${N57_C3_V0}" -ne 0 ] || [ "${N57_C3_M0}" -lt 1 ] || [ "${N57_C3_M1}" -ne 0 ] ||
  [ "${N57_C3_RC1}" -ne 1 ] || [ "${N57_C3_V1}" -lt 1 ] || [ "${N57_C3_MARK}" -lt 1 ] || [ "${N57_C3_RC2}" -ne 0 ] || [ "${N57_C3_V2}" -ne 0 ]; then
  N57_WBAD=$((N57_WBAD + 1))
  ko "TC-W-3（AC-6②）判据 2 注入未按预期（副本构建 rc=${N57_C3_MK}）→ 实际值：标记数 ${N57_C3_M0}→${N57_C3_M1} ｜ rc ${N57_C3_RC0}/注入后 ${N57_C3_RC1}/还原后 ${N57_C3_RC2} ｜ violations=${N57_C3_V1} 判据2命中=${N57_C3_MARK} ｜ 副本=${N57_C3}"
else
  ok "TC-W-3（AC-6②）判据 2 注入转红且还原转绿：标记数 ${N57_C3_M0}→${N57_C3_M1} ⇒ rc=${N57_C3_RC1}（≠2，未与自身错误混同）violations=${N57_C3_V1} 判据2违规命中=${N57_C3_MARK}；还原 ⇒ rc=${N57_C3_RC2} violations=${N57_C3_V2}"
fi

# ---------------------------------------------------------------- TC-W-4（AC-6③ 判据 3 注入）
CASE="TC-W-4（AC-6③·判据 3 注入）"
printf '\n===== %s：副本的 docs/agents/templates/standard-sync.md 删掉 `隔离` ⇒ 检查器 rc=1；还原 ⇒ rc=0 =====\n' "${CASE}"
N57_C4="${N57_TMP}/copy4"
N57_C4_MK=0
n57_make_copy "${N57_C4}" || N57_C4_MK=$?
N57_C4_DOC="${N57_C4}/docs/agents/templates/standard-sync.md"
N57_C4_M0="$(n57_kw "${N57_C4_DOC}" '隔离')"
N57_C4_OUT0=""
N57_C4_RC0=0
N57_C4_OUT0="$(n57_run_checker "${N57_C4}")" || N57_C4_RC0=$?
N57_C4_V0="$(n57_nument "$(n57_field "${N57_C4_OUT0}" violations)")"
LC_ALL=C sed -e 's/隔离//g' "${N57_C4_DOC}" >"${N57_TMP}/w4.tmp" || true
cp "${N57_TMP}/w4.tmp" "${N57_C4_DOC}"
N57_C4_M1="$(n57_kw "${N57_C4_DOC}" '隔离')"
N57_C4_W1="$(n57_kw "${N57_C4_DOC}" 'worktree')"
N57_C4_OUT1=""
N57_C4_RC1=0
N57_C4_OUT1="$(n57_run_checker "${N57_C4}")" || N57_C4_RC1=$?
N57_C4_V1="$(n57_nument "$(n57_field "${N57_C4_OUT1}" violations)")"
N57_C4_MARK="$(n57_nument "$(printf '%s\n' "${N57_C4_OUT1}" | LC_ALL=C grep -c -F '判据3违规' || true)")"
cp "${N57_DOC}" "${N57_C4_DOC}"
N57_C4_OUT2=""
N57_C4_RC2=0
N57_C4_OUT2="$(n57_run_checker "${N57_C4}")" || N57_C4_RC2=$?
N57_C4_V2="$(n57_nument "$(n57_field "${N57_C4_OUT2}" violations)")"
printf '        · `隔离` 计数 删除前=%s（期望 ≥1）→ 删除后=%s（期望 0；`worktree` 仍=%s ⇒ 只破坏一项）｜ rc 基线=%s（violations=%s）→ 注入后=%s（期望 1）violations=%s 判据3违规命中=%s ｜ 还原后 rc=%s violations=%s\n' \
  "${N57_C4_M0}" "${N57_C4_M1}" "${N57_C4_W1}" "${N57_C4_RC0}" "${N57_C4_V0}" "${N57_C4_RC1}" "${N57_C4_V1}" "${N57_C4_MARK}" "${N57_C4_RC2}" "${N57_C4_V2}"
if [ "${N57_C4_MK}" -ne 0 ] || [ "${N57_C4_RC0}" -ne 0 ] || [ "${N57_C4_V0}" -ne 0 ] || [ "${N57_C4_M0}" -lt 1 ] || [ "${N57_C4_M1}" -ne 0 ] || [ "${N57_C4_W1}" -lt 1 ] ||
  [ "${N57_C4_RC1}" -ne 1 ] || [ "${N57_C4_V1}" -lt 1 ] || [ "${N57_C4_MARK}" -lt 1 ] || [ "${N57_C4_RC2}" -ne 0 ] || [ "${N57_C4_V2}" -ne 0 ]; then
  N57_WBAD=$((N57_WBAD + 1))
  ko "TC-W-4（AC-6③）判据 3 注入未按预期（副本构建 rc=${N57_C4_MK}）→ 实际值：隔离 ${N57_C4_M0}→${N57_C4_M1} worktree=${N57_C4_W1} ｜ rc ${N57_C4_RC0}/注入后 ${N57_C4_RC1}/还原后 ${N57_C4_RC2} ｜ violations=${N57_C4_V1} 判据3命中=${N57_C4_MARK} ｜ 副本=${N57_C4}"
else
  ok "TC-W-4（AC-6③）判据 3 注入转红且还原转绿：隔离 计数 ${N57_C4_M0}→${N57_C4_M1}（worktree 仍 ${N57_C4_W1}）⇒ rc=${N57_C4_RC1} violations=${N57_C4_V1} 判据3违规命中=${N57_C4_MARK}；还原 ⇒ rc=${N57_C4_RC2} violations=${N57_C4_V2}"
fi

# ---------------------------------------------------------------- TC-W-5（AC-6④ fail-closed ⇒ rc=2）
CASE="TC-W-5（AC-6④·fail-closed ⇒ rc=2，不得与违规 rc=1 混同）"
printf '\n===== %s：检查器置于无 `../scripts` 的位置 / 副本移除判据 3 目标文档 ⇒ 必须 rc=2（**不是** 1，且不计入 failed）=====\n' "${CASE}"
N57_BARE="${N57_TMP}/bare"
mkdir -p "${N57_BARE}"
cp "${N57_CHECKER}" "${N57_BARE}/check-no-global-writes.sh"
N57_BARE_SRCDIR=0
[ -d "${N57_TMP}/scripts" ] && N57_BARE_SRCDIR=1
N57_BARE_OUT=""
N57_BARE_RC=0
N57_BARE_OUT="$(bash "${N57_BARE}/check-no-global-writes.sh" 2>&1)" || N57_BARE_RC=$?
N57_BARE_HIT="$(n57_nument "$(printf '%s\n' "${N57_BARE_OUT}" | LC_ALL=C grep -c -F '扫描面缺失' || true)")"
N57_C5="${N57_TMP}/copy5"
N57_C5_MK=0
n57_make_copy "${N57_C5}" || N57_C5_MK=$?
N57_C5_DOC="${N57_C5}/docs/agents/templates/standard-sync.md"
rm -f "${N57_C5_DOC}"
N57_C5_OUT=""
N57_C5_RC=0
N57_C5_OUT="$(n57_run_checker "${N57_C5}")" || N57_C5_RC=$?
N57_C5_V="$(n57_nument "$(n57_field "${N57_C5_OUT}" violations)")"
N57_C5_K="$(n57_nument "$(n57_field "${N57_C5_OUT}" checked)")"
N57_C5_HIT="$(n57_nument "$(printf '%s\n' "${N57_C5_OUT}" | LC_ALL=C grep -c -F 'fail-closed' || true)")"
printf '        · (i) 无 `../scripts`（父目录 %s 内 scripts 目录存在？=%s，期望 0）⇒ rc=%s（期望 2，且 ≠1）｜ 输出含「扫描面缺失」=%s（期望 ≥1）\n' \
  "${N57_TMP}" "${N57_BARE_SRCDIR}" "${N57_BARE_RC}" "${N57_BARE_HIT}"
printf '        · (ii) 判据 3 目标文档缺失（%s，构建 rc=%s）⇒ rc=%s（期望 2，且 ≠1）｜ violations=%s（期望 0 ⇒ 证明 rc=2 由 fail-closed 而非违规产生）｜ checked=%s ｜ 输出含 fail-closed=%s（期望 ≥1）\n' \
  "${N57_C5_DOC}" "${N57_C5_MK}" "${N57_C5_RC}" "${N57_C5_V}" "${N57_C5_K}" "${N57_C5_HIT}"
if [ "${N57_BARE_SRCDIR}" -ne 0 ] || [ "${N57_BARE_RC}" -ne 2 ] || [ "${N57_BARE_HIT}" -lt 1 ] ||
  [ "${N57_C5_MK}" -ne 0 ] || [ "${N57_C5_RC}" -ne 2 ] || [ "${N57_C5_V}" -ne 0 ] || [ "${N57_C5_HIT}" -lt 1 ]; then
  N57_WBAD=$((N57_WBAD + 1))
  ko "TC-W-5（AC-6④）fail-closed 未按预期 → 实际值：bare{父含 scripts=${N57_BARE_SRCDIR},rc=${N57_BARE_RC},扫描面缺失命中=${N57_BARE_HIT}} 副本{构建 rc=${N57_C5_MK},rc=${N57_C5_RC},violations=${N57_C5_V},checked=${N57_C5_K},fail-closed 命中=${N57_C5_HIT}} ｜ bare=%s/check-no-global-writes.sh 副本=${N57_C5}"
else
  ok "TC-W-5（AC-6④）fail-closed 成立且与违规不混同：无 ../scripts ⇒ rc=${N57_BARE_RC}（≠1）「扫描面缺失」命中=${N57_BARE_HIT}；判据 3 目标缺失 ⇒ rc=${N57_C5_RC}（≠1）violations=${N57_C5_V}（=0 ⇒ 非违规导致）checked=${N57_C5_K} fail-closed 命中=${N57_C5_HIT}"
fi

if [ "${N57_WBAD}" -eq 0 ]; then
  rm -rf "${N57_TMP}" "${N57_H}" 2>/dev/null || true
  printf '        · TC-W 组失败项数=0 ⇒ 已清理临时目录（%s 与隔离 HOME %s）；真实 ~/.pi/agent 未参与任何命令\n' "${N57_TMP}" "${N57_H}"
else
  printf '        · TC-W 组失败项数=%s ⇒ 保留临时目录供诊断：%s（隔离 HOME：%s）；真实 ~/.pi/agent 未参与任何命令\n' "${N57_WBAD}" "${N57_TMP}" "${N57_H}"
fi

# ════════════ TC-I-1 / TC-I-2：Issue #60「判据 1b（同文件间接写法）」负例（AC-1/AC-2/AC-3/AC-4/AC-6）════════════
# 背景（Issue #60 §1.1/§4 / docs/tasks/issue-60.md）：判据 1 是**逐行**文本判定
#   （**同一行**同时含 全局目录字面量 L ∧ 写向量 W ∧ ¬PI_AGENT_DIR）⇒ 两行间接写法**漏检**：
#       D="$HOME/.pi/agent"; printf x > "$D/hack"      # 两行分开 ⇒ 判据 1 各自都不命中 ⇒ 漏检
#   TZ-1 为检查器新增**判据 1b**（同文件变量传递 / 多跳拼接；两遍线性扫描 + 声明式文法 + any-kill）。
#   本组用例把两件事同时钉死：
#     · **四类注入必红**（AC-1：rc=1 且报「间接」+ `文件:行号`）+ **反向转绿**（AC-2：删注入 ⇒ rc=0）；
#     · **三类排除形态必不红**（AC-3：rc=0，防假红）+ 本仓**逐值硬基线** + fail-closed（rc=2 ≠ 1）。
#
# ★★ 自指陷阱（两处，务必遵守；本脚本**自身**就在判据 1/1b 的扫描面 `scripts/**/*.sh` 内）：
#   ① 注入样例**不得**以「完整 L 字面量」形式出现在本文件文本中（否则本脚本**自我命中** = 假红）。
#      故 L 一律**运行时拼接**：`${N60_DH}`（`$` + `HOME` 字面量）+ `${N60_PI}`（目录后缀）；
#      重定向符由 `${N60_GT}` 给出 —— 与 TC-W-2 的 `N57_GT` 同一手法。
#   ② 本文件内**唯一**已携带 L 的变量是既有的 `N57_BADLINE`（TC-W-2 的注入串）⇒ 本组任何
#      「含 W 词 / 重定向」的行都**不得**引用它（否则判据 1b 会把本脚本自己判成间接违规）。
#
# 三条纪律（同 TC-F-4/F-5、TC-B-4/B-5、TC-N-1/N-2、TC-W-1~5、TC-S-1/S-2）：
#   1) 变量引用一律 `${VAR}` 定界（scripts/check-locale-robust.sh）；
#   2) 探针**自证有鉴别力**：对照片 0 命中 vs 真值 ≥1，且二者**不同**；
#   3) 计数为 0 / 目标缺失 / 锚缺失时**打印真实值**并判 FAIL（fail-closed），绝不静默降级。
# ★ 区间抽取一律 `sed -n`，**禁 awk**（本组不抽区间，仅逐值断言）。
N60_GT='>'
N60_DH="\$HOME"
N60_PI='/.pi/agent'
N60_L_HOME="${N60_DH}${N60_PI}"
N60_L_TILDE="~${N60_PI}"

n60_field() { # $1=检查器输出 $2=字段名（violations/checked/rc）→ stdout=数值（缺 → 空串）
  printf '%s\n' "${1}" | sed -n "s/.*NO-GLOBAL-WRITES SUMMARY .*${2}=\([0-9][0-9]*\).*/\1/p" | tail -n 1
}

n60_num() { # $1=任意字符串 → stdout=非负整数（非法/空 → 0；判定在外层，绝不静默）
  case "${1:-}" in
  '' | *[!0-9]*) printf '0\n' ;;
  *) printf '%s\n' "${1}" ;;
  esac
}

n60_cnt() { # $1=文本 $2=字面子串（-F）→ stdout=命中行数
  local n
  n="$(printf '%s\n' "${1}" | LC_ALL=C grep -c -F -- "${2}" 2>/dev/null || true)"
  n60_num "${n}"
}

n60_copy() { # $1=目标根 → 检查器所需**最小完整副本**（scripts/ 全量 + docs/ 全量 ⇒ 判据 2/3 前置满足）
  local d="$1"
  mkdir -p "${d}" || return 1
  cp -R "${ROOT_DIR}/scripts" "${d}/scripts" || return 1
  cp -R "${ROOT_DIR}/docs" "${d}/docs" || return 1
  return 0
}

n60_run() { # $1=仓库根 → stdout=检查器全量输出（rc 由调用方以 `|| rc=$?` 捕获）
  bash "$1/scripts/check-no-global-writes.sh" 2>&1
}

# 单类注入的「红 ⇒ 转绿」循环：写入注入文件 ⇒ 断言 rc=1/指名 ⇒ 删除 ⇒ 断言 rc=0（同副本，非恒真）
n60_cycle() { # $1=类号 $2=注入文件名 $3=期望违规行号 $4..=注入内容（逐行）
  local cls="$1" fname="$2" eline="$3"
  shift 3
  local f l rc1 rc2 o1 o2 v1 k1 i1 nm v2 k2 i2
  f="${N60_C1}/scripts/${fname}"
  : >"${f}" || return 1
  for l in "$@"; do
    printf '%s\n' "${l}" >>"${f}" || return 1
  done
  rc1=0
  o1="$(n60_run "${N60_C1}")" || rc1=$?
  v1="$(n60_num "$(n60_field "${o1}" violations)")"
  k1="$(n60_num "$(n60_field "${o1}" checked)")"
  i1="$(n60_cnt "${o1}" '间接')"
  nm="$(n60_cnt "${o1}" "${fname}:${eline}: 判据1b违规")"
  printf '        · 类 %s（%s，期望违规行 :%s）：注入后 rc=%s（期望 1）｜ violations=%s（期望 ≥1）｜ checked=%s（期望 %s = 对照片+1）｜ 「间接」命中=%s（期望 ≥1）｜ 指名「%s:%s: 判据1b违规」命中=%s（期望 ≥1）\n' \
    "${cls}" "${fname}" "${eline}" "${rc1}" "${v1}" "${k1}" "$((N60_C1_K0 + 1))" "${i1}" "${fname}" "${eline}" "${nm}"
  if [ "${rc1}" -ne 1 ] || [ "${v1}" -lt 1 ] || [ "${i1}" -lt 1 ] || [ "${nm}" -lt 1 ] || [ "${k1}" -ne "$((N60_C1_K0 + 1))" ]; then
    N60_BAD1=$((N60_BAD1 + 1))
    printf '        · 类 %s FAIL（fail-closed：打印真实值）rc=%s violations=%s checked=%s 间接=%s 指名=%s ｜ 检查器输出前 5 行：\n' \
      "${cls}" "${rc1}" "${v1}" "${k1}" "${i1}" "${nm}"
    printf '%s\n' "${o1}" | head -5
  fi
  rm -f "${f}"
  rc2=0
  o2="$(n60_run "${N60_C1}")" || rc2=$?
  v2="$(n60_num "$(n60_field "${o2}" violations)")"
  k2="$(n60_num "$(n60_field "${o2}" checked)")"
  i2="$(n60_cnt "${o2}" '间接')"
  printf '        · 类 %s 反向转绿（删除 %s）：rc=%s（期望 0）｜ violations=%s（期望 0）｜ checked=%s（期望 %s）｜ 「间接」命中=%s（期望 0）\n' \
    "${cls}" "${fname}" "${rc2}" "${v2}" "${k2}" "${N60_C1_K0}" "${i2}"
  if [ "${rc2}" -ne 0 ] || [ "${v2}" -ne 0 ] || [ "${k2}" -ne "${N60_C1_K0}" ] || [ "${i2}" -ne 0 ]; then
    N60_BAD1=$((N60_BAD1 + 1))
    printf '        · 类 %s FAIL（反向转绿未成立）rc=%s violations=%s checked=%s 间接=%s\n' \
      "${cls}" "${rc2}" "${v2}" "${k2}" "${i2}"
  fi
  return 0
}

# ---------------------------------------------------------------- TC-I-1（AC-1/AC-2 四类注入 + 反向转绿）
CASE="TC-I-1（AC-1/AC-2·判据 1b 四类间接注入 + 反向转绿）"
printf '\n===== %s：副本内四类注入（①单跳赋值+重定向 ②多跳拼接+W 词 ③「~」字面量+mkdir ④花括号+export 前缀声明）各 ⇒ rc=1 且含「间接」+ 文件:行号；删注入 ⇒ 同副本 rc=0（非恒真）=====\n' "${CASE}"
N60_T1="$(mktemp -d "${TMPDIR:-/tmp}/soxbot-n60a.XXXXXX")"
N60_BAD1=0
N60_C1="${N60_T1}/copy1"
N60_C1_MK=0
n60_copy "${N60_C1}" || N60_C1_MK=$?
N60_C1_O0=""
N60_C1_R0=0
N60_C1_O0="$(n60_run "${N60_C1}")" || N60_C1_R0=$?
N60_C1_V0="$(n60_num "$(n60_field "${N60_C1_O0}" violations)")"
N60_C1_K0="$(n60_num "$(n60_field "${N60_C1_O0}" checked)")"
N60_C1_I0="$(n60_cnt "${N60_C1_O0}" '间接')"
printf '        · 对照片（副本构建 rc=%s，未注入）：rc=%s（期望 0）｜ violations=%s（期望 0）｜ checked=%s（**硬断言 15**，与本仓同值）｜ 「间接」命中=%s（期望 0 ⇒ 探针在无注入时不命中）\n' \
  "${N60_C1_MK}" "${N60_C1_R0}" "${N60_C1_V0}" "${N60_C1_K0}" "${N60_C1_I0}"
if [ "${N60_C1_MK}" -ne 0 ] || [ "${N60_C1_R0}" -ne 0 ] || [ "${N60_C1_V0}" -ne 0 ] || [ "${N60_C1_K0}" -ne "${BASELINE_CHECKED}" ] || [ "${N60_C1_I0}" -ne 0 ]; then
  N60_BAD1=$((N60_BAD1 + 1))
  printf '        · 对照片 FAIL（fail-closed）：构建 rc=%s rc=%s violations=%s checked=%s 间接=%s ｜ 副本=%s\n' \
    "${N60_C1_MK}" "${N60_C1_R0}" "${N60_C1_V0}" "${N60_C1_K0}" "${N60_C1_I0}" "${N60_C1}"
fi
# 四类注入（每类：写文件 ⇒ 红 + 指名 + 「间接」；删文件 ⇒ 绿）
n60_cycle 1 zz-i60-inj1.sh 2 "D=\"${N60_L_HOME}\"" "printf x ${N60_GT} \"\$D/hack\""
n60_cycle 2 zz-i60-inj2.sh 3 "A=\"${N60_L_HOME}\"" "B=\"\$A/x\"" "cp y \"\$B\""
n60_cycle 3 zz-i60-inj3.sh 2 "D=${N60_L_TILDE}" "mkdir -p \"\$D/zz\""
n60_cycle 4 zz-i60-inj4.sh 2 "export D=\"${N60_L_HOME}\"" "printf x ${N60_GT} \"\${D}/hack\""
# 探针鉴别力自证（AC-1「非恒真」）：对照片 0 命中 vs 真值 ≥1，且二者**不同**
printf '        · 探针鉴别力自证：对照片「间接」命中=%s（期望 0）vs 四类真值均 ≥1 ⇒ %s\n' \
  "${N60_C1_I0}" "$([ "${N60_C1_I0}" -eq 0 ] && printf '0 ≠ ≥1 ⇒ 有鉴别力' || printf '对照片非 0 ⇒ 无鉴别力')"
if [ "${N60_C1_I0}" -ne 0 ]; then
  N60_BAD1=$((N60_BAD1 + 1))
fi
if [ "${N60_BAD1}" -eq 0 ]; then
  ok "TC-I-1（AC-1/AC-2）判据 1b 四类间接注入全部检出（各 rc=1 且含「间接」+ 「文件:行号」）且删除注入后同副本 rc=0（反向转绿 ⇒ 非恒真）：对照片 rc=${N60_C1_R0}/violations=${N60_C1_V0}/checked=${N60_C1_K0}/间接=${N60_C1_I0} ⇒ 四类注入后 rc=1/间接≥1/checked=$((N60_C1_K0 + 1)) ⇒ 删除后 rc=0/violations=0/checked=${N60_C1_K0}"
else
  ko "TC-I-1（AC-1/AC-2）失败项数=${N60_BAD1} → 对照片{构建 rc=${N60_C1_MK},rc=${N60_C1_R0},violations=${N60_C1_V0},checked=${N60_C1_K0}（期望 ${BASELINE_CHECKED}）,间接=${N60_C1_I0}} ｜ 副本=${N60_C1}"
fi
if [ "${N60_BAD1}" -eq 0 ]; then
  rm -rf "${N60_T1}" 2>/dev/null || true
  printf '        · TC-I-1 失败项数=0 ⇒ 已清理临时目录 %s；检查器**只读**，真实 HOME 未参与任何命令\n' "${N60_T1}"
else
  printf '        · TC-I-1 失败项数=%s ⇒ 保留临时目录供诊断：%s\n' "${N60_BAD1}" "${N60_T1}"
fi

# ---------------------------------------------------------------- TC-I-2（AC-3/AC-4 不假红 + 基线硬值 + fail-closed）
CASE="TC-I-2（AC-3/AC-4·不假红 + 本仓基线硬值 + 三类安全写法 + fail-closed）"
printf '\n===== %s：① 本仓 rc=0 且 violations=0/checked=基线值（逐值硬断言）② 副本三类排除形态（重赋值后安全写 / 同名跨函数 / 前缀拆分）⇒ **必须 rc=0** ③ 探针鉴别力自证（对照片 0 vs 真值 ≥1）④ 检查器置于无「../scripts」处 ⇒ rc=2（**不得**与 rc=1 混同）=====\n' "${CASE}"
N60_T2="$(mktemp -d "${TMPDIR:-/tmp}/soxbot-n60b.XXXXXX")"
N60_BAD2=0
# ① 本仓逐值硬基线（AC-3①）
N60_R_O=""
N60_R_RC=0
N60_R_O="$(bash "${ROOT_DIR}/scripts/check-no-global-writes.sh" 2>&1)" || N60_R_RC=$?
N60_R_V="$(n60_num "$(n60_field "${N60_R_O}" violations)")"
N60_R_K="$(n60_num "$(n60_field "${N60_R_O}" checked)")"
N60_R_I="$(n60_cnt "${N60_R_O}" '间接')"
printf '        · ① 本仓 「bash scripts/check-no-global-writes.sh」：rc=%s（**硬断言 0**）｜ violations=%s（**硬断言 0**）｜ checked=%s（**硬断言 15**）｜ 「间接」命中=%s（期望 0）｜ 原始汇总行：%s\n' \
  "${N60_R_RC}" "${N60_R_V}" "${N60_R_K}" "${N60_R_I}" "$(printf '%s\n' "${N60_R_O}" | LC_ALL=C grep -F 'NO-GLOBAL-WRITES SUMMARY' | tail -n 1)"
if [ "${N60_R_RC}" -ne 0 ] || [ "${N60_R_V}" -ne 0 ] || [ "${N60_R_K}" -ne "${BASELINE_CHECKED}" ] || [ "${N60_R_I}" -ne 0 ]; then
  N60_BAD2=$((N60_BAD2 + 1))
  printf '        · ① FAIL（fail-closed：打印真实值）rc=%s violations=%s checked=%s 间接=%s（期望 0/0/15/0）\n' \
    "${N60_R_RC}" "${N60_R_V}" "${N60_R_K}" "${N60_R_I}"
fi
# ② 副本内三类安全写法 ⇒ 必须 rc=0（AC-3⑤，本 Issue 的**核心回归**：不得假红）
N60_C2="${N60_T2}/copy2"
N60_C2_MK=0
n60_copy "${N60_C2}" || N60_C2_MK=$?
printf '%s\n' "D=\"${N60_L_HOME}\"" "D=\"/tmp/x\"" "printf x ${N60_GT} \"\$D/f\"" >"${N60_C2}/scripts/zz-i60-safe1.sh"
printf '%s\n' "f_setup() { D=\"${N60_L_HOME}\"; }" "f_out() { local D=\"\$1\"; printf x ${N60_GT} \"\$D/out\"; }" >"${N60_C2}/scripts/zz-i60-safe2.sh"
printf '%s\n' "X=\"\$HOME\"" "D=\"\$X${N60_PI}\"" "printf x ${N60_GT} \"\$D/hack\"" >"${N60_C2}/scripts/zz-i60-safe3.sh"
N60_S_O=""
N60_S_RC=0
N60_S_O="$(n60_run "${N60_C2}")" || N60_S_RC=$?
N60_S_V="$(n60_num "$(n60_field "${N60_S_O}" violations)")"
N60_S_K="$(n60_num "$(n60_field "${N60_S_O}" checked)")"
N60_S_I="$(n60_cnt "${N60_S_O}" '间接')"
printf '        · ② 副本 + 三类排除形态（safe1 重赋值后安全写 / safe2 同名跨函数 / safe3 前缀拆分）：构建 rc=%s ⇒ rc=%s（**期望 0**）｜ violations=%s（期望 0 ⇒ 不假红）｜ checked=%s（期望 %s = 对照片 %s + 3 ⇒ 三个文件**确实被扫到**）｜ 「间接」命中=%s（期望 0）\n' \
  "${N60_C2_MK}" "${N60_S_RC}" "${N60_S_V}" "${N60_S_K}" "$((N60_R_K + 3))" "${N60_R_K}" "${N60_S_I}"
printf '        · safe3（前缀拆分，§1.2 排除清单第 4 项）的语义：检查器**不覆盖** ⇒ 要求 rc=0 只表示「**不得**变成假红」，**不**表示该写法无害；本 Issue **不**声称已穷尽（AC-7）\n'
if [ "${N60_C2_MK}" -ne 0 ] || [ "${N60_S_RC}" -ne 0 ] || [ "${N60_S_V}" -ne 0 ] || [ "${N60_S_K}" -ne "$((N60_R_K + 3))" ] || [ "${N60_S_I}" -ne 0 ]; then
  N60_BAD2=$((N60_BAD2 + 1))
  printf '        · ② FAIL（fail-closed：打印真实值）构建 rc=%s rc=%s violations=%s checked=%s 间接=%s ｜ 副本=%s ｜ 检查器输出前 5 行：\n' \
    "${N60_C2_MK}" "${N60_S_RC}" "${N60_S_V}" "${N60_S_K}" "${N60_S_I}" "${N60_C2}"
  printf '%s\n' "${N60_S_O}" | head -5
fi
# ③ 探针鉴别力自证：对照片（= ②的副本，0 命中）vs 真值（同一副本注入 ①类 ⇒ ≥1）
N60_P_F="${N60_C2}/scripts/zz-i60-probe.sh"
printf '%s\n' "D=\"${N60_L_HOME}\"" "printf x ${N60_GT} \"\$D/hack\"" >"${N60_P_F}"
N60_P_O=""
N60_P_RC=0
N60_P_O="$(n60_run "${N60_C2}")" || N60_P_RC=$?
N60_P_I="$(n60_cnt "${N60_P_O}" '间接')"
rm -f "${N60_P_F}"
N60_Q_O=""
N60_Q_RC=0
N60_Q_O="$(n60_run "${N60_C2}")" || N60_Q_RC=$?
N60_Q_I="$(n60_cnt "${N60_Q_O}" '间接')"
printf '        · ③ 探针鉴别力自证：对照片「间接」=%s（期望 0）｜真值（同一副本 + ②类注入文件）=%s（期望 ≥1）⇒ 二者%s ｜ 真值 rc=%s（期望 1）｜ 移除后「间接」=%s（期望 0）rc=%s（期望 0）\n' \
  "${N60_S_I}" "${N60_P_I}" "$([ "${N60_S_I}" -ne "${N60_P_I}" ] && printf '不同 ⇒ 有鉴别力' || printf '相同 ⇒ 无鉴别力')" \
  "${N60_P_RC}" "${N60_Q_I}" "${N60_Q_RC}"
if [ "${N60_S_I}" -ne 0 ] || [ "${N60_P_I}" -lt 1 ] || [ "${N60_S_I}" -eq "${N60_P_I}" ] || [ "${N60_P_RC}" -ne 1 ] || [ "${N60_Q_I}" -ne 0 ] || [ "${N60_Q_RC}" -ne 0 ]; then
  N60_BAD2=$((N60_BAD2 + 1))
fi
# ④ fail-closed：检查器置于**没有「../scripts」**的位置 ⇒ rc=2（与 rc=1 不混同）
N60_BARE="${N60_T2}/bare"
mkdir -p "${N60_BARE}"
cp "${ROOT_DIR}/scripts/check-no-global-writes.sh" "${N60_BARE}/check-no-global-writes.sh"
N60_BSRC=0
[ -d "${N60_T2}/scripts" ] && N60_BSRC=1
N60_B_OUT=""
N60_B_RC=0
N60_B_OUT="$(bash "${N60_BARE}/check-no-global-writes.sh" 2>&1)" || N60_B_RC=$?
N60_B_V="$(n60_num "$(n60_field "${N60_B_OUT}" violations)")"
N60_B_K="$(n60_num "$(n60_field "${N60_B_OUT}" checked)")"
N60_B_ERR="$(n60_cnt "${N60_B_OUT}" '扫描面缺失')"
printf '        · ④ fail-closed：检查器置于 %s（其父目录 %s 下 scripts 目录存在？=%s，**期望 0**）⇒ rc=%s（**期望 2**，且 ≠1、≠0）｜ violations=%s（期望 0 ⇒ 证明 rc=2 由 fail-closed 而非违规产生）｜ checked=%s ｜ 输出含「扫描面缺失」=%s（期望 ≥1）\n' \
  "${N60_BARE}" "${N60_T2}" "${N60_BSRC}" "${N60_B_RC}" "${N60_B_V}" "${N60_B_K}" "${N60_B_ERR}"
if [ "${N60_BSRC}" -ne 0 ] || [ "${N60_B_RC}" -ne 2 ] || [ "${N60_B_RC}" -eq 1 ] || [ "${N60_B_V}" -ne 0 ] || [ "${N60_B_ERR}" -lt 1 ]; then
  N60_BAD2=$((N60_BAD2 + 1))
  printf '        · ④ FAIL（fail-closed ≠ 违规）父含 scripts=%s rc=%s violations=%s checked=%s 扫描面缺失命中=%s\n' \
    "${N60_BSRC}" "${N60_B_RC}" "${N60_B_V}" "${N60_B_K}" "${N60_B_ERR}"
fi
if [ "${N60_BAD2}" -eq 0 ]; then
  ok "TC-I-2（AC-3/AC-4）不假红 + 基线硬值 + fail-closed 齐备：本仓 rc=${N60_R_RC}/violations=${N60_R_V}/checked=${N60_R_K}（逐值硬断言）｜ 三类排除形态（重赋值后安全写/同名跨函数/前缀拆分）rc=${N60_S_RC} violations=${N60_S_V} checked=${N60_S_K}（=$((N60_R_K + 3)) ⇒ 三个文件确实被扫）｜ 探针对照片 ${N60_S_I} vs 真值 ${N60_P_I}（不同 ⇒ 有鉴别力）｜ 无 ../scripts ⇒ rc=${N60_B_RC}（≠1）「扫描面缺失」=${N60_B_ERR}"
else
  ko "TC-I-2（AC-3/AC-4）失败项数=${N60_BAD2} → 本仓{rc=${N60_R_RC},violations=${N60_R_V},checked=${N60_R_K}（期望 ${BASELINE_CHECKED}）,间接=${N60_R_I}} ｜ 安全写法副本{构建 rc=${N60_C2_MK},rc=${N60_S_RC},violations=${N60_S_V},checked=${N60_S_K}（期望 $((N60_R_K + 3))）,间接=${N60_S_I}} ｜ 探针{对照片 ${N60_S_I} vs 真值 ${N60_P_I},真值 rc=${N60_P_RC},移除后 ${N60_Q_I}/${N60_Q_RC}} ｜ fail-closed{父含 scripts=${N60_BSRC},rc=${N60_B_RC},violations=${N60_B_V},checked=${N60_B_K},扫描面缺失=${N60_B_ERR}}"
fi
if [ "${N60_BAD2}" -eq 0 ]; then
  rm -rf "${N60_T2}" 2>/dev/null || true
  printf '        · TC-I-2 失败项数=0 ⇒ 已清理临时目录 %s；检查器**只读**，真实 HOME 与全局标准目录均未参与任何命令\n' "${N60_T2}"
else
  printf '        · TC-I-2 失败项数=%s ⇒ 保留临时目录供诊断：%s\n' "${N60_BAD2}" "${N60_T2}"
fi

# ════════════ TC-64-1 ~ TC-64-9：Issue #64「判据 1b 两处边沿收窄（变体 (G)）」负例（AC-1/AC-2/AC-3②/AC-4/AC-5）════════════
# 背景（Issue #64 §4-§7 / docs/tasks/issue-64.md / S3 复裁定取 (G) / TX-1 提交 bd71144）：
#   TX-1 对判据 1b 做**两处收窄**：① **判定段 ②** 由「只检**每行第一个** W 词的实参区间」改为
#   「**逐 W 词迭代**」（F-3 漏检收窄）；② **收集段**在既有「行首裸声明」之外，额外识别
#   「**紧邻 `{` 之后**的行内裸声明」（F-1 假红收窄；**不做通用语句切分** ⇒ 无“假段”）。
#   本组为 AC-1 / AC-2 / AC-3②（F-2 **维持登记**）/ 切分守卫（⑥）/ (G) 残余（E1/E2 行为断言）/
#   AC-4 反向 各加**成对**用例（真值 + 对照片）。**不重复** #60 的 TC-I-1/TC-I-2
#   （四类注入 / 三类安全写法 / 本仓硬值），仅**引用**其结果。
#
# ★★ 自指陷阱（必须遵守；本文件自身就在判据 1/1b 的扫描面 `scripts/**/*.sh` 内）——同 TC-I 组三条：
#   ① 夹具**不得**以「完整 L 字面量」形式出现在本文件文本中 ⇒ L 一律运行时拼接
#      （复用 #60 的 `${N60_DH}` + `${N60_PI}` = `${N60_L_HOME}`；重定向符用 `${N60_GT}`）；
#   ② 本文件内**唯一**已携带 L 的变量是既有的 `N57_BADLINE` ⇒ 本组任何含 W 词 / 重定向的行
#      **不得**引用它；
#   ③ 本组夹具文本含 `{ local D`（E1/E2 的陷阱文本）⇒ 本检查器会 **kill 名字 `D`**
#      （`D` 在本文件内**非携带变量** ⇒ 无副作用）；但**不得**把携带 L 的变量名写进此类文本。
#
# ★ 非恒真纪律（每个 CASE 都**双向可证**）：每例都跑「真值 + 对照片」两份夹具并打印两个 rc，
#   断言里要求二者**不同**（或真值配「反向转绿：删注入 ⇒ rc=0」）；对照片一律**保留先行赋值行**
#   （S2 F-1 教训：缺先行行 ⇒ 用例恒绿、不可判别 —— 本组 TC-64-3 已实测并登记该坎）。
# ★ 计数口径：本组每 CASE 恰好贡献 1 个 `ok`（或 1 个 `ko`）⇒ 全量 `133 +9 = 142`。
n64_write() { # $1=副本根 $2=夹具文件名 $3..=夹具行（逐行写入副本内 scripts/$2）
  local f="$1/scripts/$2"
  shift 2
  : >"${f}" || return 1
  local l
  for l in "$@"; do
    printf '%s\n' "${l}" >>"${f}" || return 1
  done
  return 0
}

n64_probe() { # $1=副本根 ⇒ 设置 N64_RC / N64_OUT / N64_V / N64_K / N64_I
  N64_RC=0
  N64_OUT="$(n60_run "$1" 2>&1)" || N64_RC=$?
  N64_V="$(n60_num "$(n60_field "${N64_OUT}" violations)")"
  N64_K="$(n60_num "$(n60_field "${N64_OUT}" checked)")"
  N64_I="$(n60_cnt "${N64_OUT}" '间接')"
  return 0
}

n64_case() { # $1=夹具文件名 $2=期望违规行号 $3..=夹具行 ⇒ 建副本 → 对照片 → 注入真值 → 删注入
  local fn="$1" eline="$2"
  shift 2
  N64_T2="$(mktemp -d "${TMPDIR:-/tmp}/soxbot-n64.XXXXXX")"
  N64_C="${N64_T2}/copy"
  N64_MK=0
  n60_copy "${N64_C}" || N64_MK=$?
  n64_probe "${N64_C}" # 对照片（无注入）
  N64_K0="${N64_K}"
  N64_B_RC="${N64_RC}"
  N64_B_V="${N64_V}"
  n64_write "${N64_C}" "${fn}" "$@" # 注入真值
  n64_probe "${N64_C}"
  N64_P_RC="${N64_RC}"
  N64_P_V="${N64_V}"
  N64_P_K="${N64_K}"
  N64_P_I="${N64_I}"
  N64_P_NM="$(n60_cnt "${N64_OUT}" "${fn}:${eline}: 判据1b违规")"
  N64_P_DIRECT="$(n60_cnt "${N64_OUT}" "${fn}:${eline}: 判据1违规")"
  rm -f "${N64_C}/scripts/${fn}" # 反向转绿
  n64_probe "${N64_C}"
  N64_Q_RC="${N64_RC}"
  N64_Q_V="${N64_V}"
  N64_Q_K="${N64_K}"
  return 0
}

n64_cleanup() { # 清理当前夹具副本（断言失败时调用方**不**调用 ⇒ 保留供诊断）
  if [ -n "${N64_T2:-}" ]; then
    rm -rf "${N64_T2}" 2>/dev/null || true
    N64_T2=""
  fi
  return 0
}

# ---------------------------------------------------------------- TC-64-1（AC-1 正例·F-3）
CASE="TC-64-1（AC-1 正例·F-3 逐 W 词迭代：同行**第 2 个** W 词的实参含集合内变量）"
printf '\n===== %s：夹具＝先行赋值 + `rm /tmp/x; mkdir -p "$D/zz"`（变量只出现在**第 2 个** W 词的实参里）⇒ 必须 rc=1 且含「间接」+ 指名；删注入 ⇒ 同副本 rc=0（反向转绿 ⇒ 非恒真）=====\n' "${CASE}"
n64_case zz-i64-a1.sh 2 "D=\"${N60_L_HOME}\"" "rm /tmp/x; mkdir -p \"\$D/zz\""
printf '        · 对照片（无注入）rc=%s violations=%s checked=%s ｜ 注入后 rc=%s violations=%s checked=%s（期望 %s）「间接」=%s 指名「zz-i64-a1.sh:2: 判据1b违规」=%s ｜ 反向转绿（删注入）rc=%s violations=%s checked=%s\n' \
  "${N64_B_RC}" "${N64_B_V}" "${N64_K0}" "${N64_P_RC}" "${N64_P_V}" "${N64_P_K}" "$((N64_K0 + 1))" "${N64_P_I}" "${N64_P_NM}" "${N64_Q_RC}" "${N64_Q_V}" "${N64_Q_K}"
if [ "${N64_B_RC}" -eq 0 ] && [ "${N64_B_V}" -eq 0 ] && [ "${N64_K0}" -eq "${BASELINE_CHECKED}" ] &&
  [ "${N64_P_RC}" -eq 1 ] && [ "${N64_P_V}" -ge 1 ] && [ "${N64_P_I}" -ge 1 ] && [ "${N64_P_NM}" -ge 1 ] &&
  [ "${N64_P_K}" -eq "$((N64_K0 + 1))" ] &&
  [ "${N64_Q_RC}" -eq 0 ] && [ "${N64_Q_V}" -eq 0 ] && [ "${N64_Q_K}" -eq "${N64_K0}" ]; then
  ok "${CASE}：对照片 rc=0/violations=0/checked=${N64_K0}；注入后 rc=1/violations=${N64_P_V}/checked=${N64_P_K}（=对照片+1 ⇒ 该文件确实被扫）且含「间接」（${N64_P_I}）与指名「zz-i64-a1.sh:2: 判据1b违规」（${N64_P_NM}）；删注入 ⇒ rc=0/violations=0/checked=${N64_Q_K}（反向转绿 ⇒ 非恒真；改前基线此处 rc=0＝F-3 漏检）"
else
  ko "${CASE} 失败 → 对照片{构建 rc=${N64_MK},rc=${N64_B_RC},v=${N64_B_V},k=${N64_K0}} 注入后{rc=${N64_P_RC},v=${N64_P_V},k=${N64_P_K},ind=${N64_P_I},named=${N64_P_NM},direct=${N64_P_DIRECT}} 反向{rc=${N64_Q_RC},v=${N64_Q_V},k=${N64_Q_K}} ｜ 副本=${N64_T2}"
fi
n64_cleanup

# ---------------------------------------------------------------- TC-64-2（AC-1 反例）
CASE="TC-64-2（AC-1 反例·无 L 变量 ⇒ rc=0；对照片＝携带 L 的赋值 + 变量在**第 1 个** W 词实参 ⇒ rc=1 ⇒ 有鉴别力）"
printf '\n===== %s =====\n' "${CASE}"
n64_case zz-i64-a2.sh 2 'E=/tmp/x' 'rm /tmp/x; mkdir -p /tmp/zz'
N64_A2_RC="${N64_P_RC}"
N64_A2_V="${N64_P_V}"
N64_A2_K="${N64_P_K}"
N64_A2_NM="${N64_P_NM}"
n64_cleanup
n64_case zz-i64-a2.sh 2 "D=\"${N60_L_HOME}\"" 'mkdir -p "$D/zz"; rm /tmp/x'
N64_B2_RC="${N64_P_RC}"
N64_B2_V="${N64_P_V}"
N64_B2_I="${N64_P_I}"
n64_cleanup
printf '        · 反例（无 L 变量，**不含**携带 L 的赋值）rc=%s violations=%s checked=%s ｜ 对照片（同一 W 词行 + 携带 L 的赋值且被引用）rc=%s violations=%s 「间接」=%s ⇒ 两值%s\n' \
  "${N64_A2_RC}" "${N64_A2_V}" "${N64_A2_K}" "${N64_B2_RC}" "${N64_B2_V}" "${N64_B2_I}" \
  "$([ "${N64_A2_RC}" -ne "${N64_B2_RC}" ] && printf '不同 ⇒ 有鉴别力' || printf '相同 ⇒ 无鉴别力')"
if [ "${N64_A2_RC}" -eq 0 ] && [ "${N64_A2_V}" -eq 0 ] && [ "${N64_A2_NM}" -eq 0 ] &&
  [ "${N64_B2_RC}" -eq 1 ] && [ "${N64_B2_V}" -ge 1 ] && [ "${N64_B2_I}" -ge 1 ]; then
  ok "${CASE}：反例 rc=0/violations=0/checked=${N64_A2_K} 且**无**任何「判据1b违规」（指名命中=${N64_A2_NM}）；对照片 rc=1/violations=${N64_B2_V}/「间接」=${N64_B2_I} ⇒ 绿的成因是「无携带 L 的变量」而非检查器恒绿（$([ "${N64_A2_RC}" -ne "${N64_B2_RC}" ] && printf '两值不同' || printf '两值相同'))"
else
  ko "${CASE} 失败 → 反例{rc=${N64_A2_RC},v=${N64_A2_V},k=${N64_A2_K},named=${N64_A2_NM}} 对照片{rc=${N64_B2_RC},v=${N64_B2_V},ind=${N64_B2_I}}"
fi

# ---------------------------------------------------------------- TC-64-3（AC-2 正例·F-1 假红已收窄）
CASE="TC-64-3（AC-2 正例·行内内联裸声明 f() { local D; … } ⇒ rc=0；对照片＝删去内联声明 ⇒ rc=1 ⇒ 有鉴别力）"
printf '\n===== %s：注：夹具**必含先行赋值行**（否则 D 不进集合 C ⇒ 恒绿、不可判别；本组已实测登记）=====\n' "${CASE}"
n64_case zz-i64-b1.sh 2 "D=\"${N60_L_HOME}\"" 'f() { local D; printf x > "$D/f"; }'
N64_B1_RC="${N64_P_RC}"
N64_B1_V="${N64_P_V}"
N64_B1_K="${N64_P_K}"
N64_B1_NM="${N64_P_NM}"
N64_B1_IND="${N64_P_I}"
n64_cleanup
n64_case zz-i64-b1.sh 2 "D=\"${N60_L_HOME}\"" 'printf x > "$D/f"'
N64_C1_RC="${N64_P_RC}"
N64_C1_V="${N64_P_V}"
N64_C1_NM="${N64_P_NM}"
n64_cleanup
printf '        · 正例（含内联裸声明）rc=%s violations=%s checked=%s 「间接」=%s ｜ 对照片（无内联声明）rc=%s violations=%s 指名「zz-i64-b1.sh:2: 判据1b违规」=%s ⇒ 两值%s\n' \
  "${N64_B1_RC}" "${N64_B1_V}" "${N64_B1_K}" "${N64_B1_IND}" "${N64_C1_RC}" "${N64_C1_V}" "${N64_C1_NM}" \
  "$([ "${N64_B1_RC}" -ne "${N64_C1_RC}" ] && printf '不同 ⇒ 有鉴别力' || printf '相同 ⇒ 无鉴别力')"
if [ "${N64_B1_RC}" -eq 0 ] && [ "${N64_B1_V}" -eq 0 ] && [ "${N64_B1_NM}" -eq 0 ] && [ "${N64_B1_IND}" -eq 0 ] &&
  [ "${N64_C1_RC}" -eq 1 ] && [ "${N64_C1_V}" -ge 1 ] && [ "${N64_C1_NM}" -ge 1 ]; then
  ok "${CASE}：正例 rc=0/violations=0/checked=${N64_B1_K}/「间接」=0（F-1 假红已收窄；改前基线此处 rc=1）；对照片 rc=1/violations=${N64_C1_V} 且指名「zz-i64-b1.sh:2: 判据1b违规」（${N64_C1_NM}）⇒ 绿的成因是「行内内联裸声明使该名字移出集合 C」而非恒绿"
else
  ko "${CASE} 失败 → 正例{rc=${N64_B1_RC},v=${N64_B1_V},k=${N64_B1_K},ind=${N64_B1_IND}} 对照片{rc=${N64_C1_RC},v=${N64_C1_V},named=${N64_C1_NM}}"
fi

# ---------------------------------------------------------------- TC-64-4（AC-2 反例）
CASE="TC-64-4（AC-2 反例·无内联声明 ⇒ rc=1 且指名 + 「间接」；对照片＝加上内联裸声明 ⇒ rc=0 ⇒ 非恒真）"
printf '\n===== %s =====\n' "${CASE}"
n64_case zz-i64-b2.sh 2 "D=\"${N60_L_HOME}\"" 'printf x > "$D/f"'
N64_D1_RC="${N64_P_RC}"
N64_D1_V="${N64_P_V}"
N64_D1_I="${N64_P_I}"
N64_D1_NM="${N64_P_NM}"
N64_D1_DIRECT="${N64_P_DIRECT}"
N64_D1_Q="${N64_Q_RC}"
n64_cleanup
n64_case zz-i64-b2.sh 2 "D=\"${N60_L_HOME}\"" 'f() { local D; printf x > "$D/f"; }'
N64_D2_RC="${N64_P_RC}"
N64_D2_V="${N64_P_V}"
n64_cleanup
printf '        · 反例（无内联声明）rc=%s violations=%s 「间接」=%s 指名「判据1b违规（重定向目标位）」=%s（判据1直接命中=%s）｜ 对照片（加内联声明）rc=%s violations=%s ⇒ 两值%s ｜ 反向转绿（删注入）rc=%s\n' \
  "${N64_D1_RC}" "${N64_D1_V}" "${N64_D1_I}" "${N64_D1_NM}" "${N64_D1_DIRECT}" "${N64_D2_RC}" "${N64_D2_V}" \
  "$([ "${N64_D1_RC}" -ne "${N64_D2_RC}" ] && printf '不同' || printf '相同')" "${N64_D1_Q}"
if [ "${N64_D1_RC}" -eq 1 ] && [ "${N64_D1_V}" -ge 1 ] && [ "${N64_D1_I}" -ge 1 ] && [ "${N64_D1_NM}" -ge 1 ] &&
  [ "${N64_D2_RC}" -eq 0 ] && [ "${N64_D2_V}" -eq 0 ] && [ "${N64_D1_Q}" -eq 0 ]; then
  ok "${CASE}：反例 rc=1/violations=${N64_D1_V} 且含「间接」（${N64_D1_I}）与指名「判据1b违规（重定向目标位）」（${N64_D1_NM}）；对照片（加内联声明）rc=0/violations=0 ⇒ 红转绿的成因是内联声明（非恒真）；删注入 ⇒ rc=${N64_D1_Q}"
else
  ko "${CASE} 失败 → 反例{rc=${N64_D1_RC},v=${N64_D1_V},ind=${N64_D1_I},named=${N64_D1_NM},direct=${N64_D1_DIRECT}} 对照片{rc=${N64_D2_RC},v=${N64_D2_V}} 反向{rc=${N64_D1_Q}}"
fi

# ---------------------------------------------------------------- TC-64-5（AC-3② F-2 维持登记·行为断言）
CASE="TC-64-5（AC-3② F-2 **维持登记**·行为断言：echo rm \"\$D\" ⇒ 当前 rc=1；对照片＝echo x \"\$D\"（实参无 W 词）rc=0 ⇒ 非恒真）"
printf '\n===== %s：★这是**已登记的边界**（词名当实参 ⇒ 按文本级 W 词命中），**非期望语义**；本 Issue 按 S3 裁定**维持登记**，此例仅断言“当前行为”以防静默变化 =====\n' "${CASE}"
n64_case zz-i64-c1.sh 2 "D=\"${N60_L_HOME}\"" 'echo rm "$D"'
N64_E1_RC="${N64_P_RC}"
N64_E1_V="${N64_P_V}"
N64_E1_I="${N64_P_I}"
N64_E1_NM="${N64_P_NM}"
n64_cleanup
n64_case zz-i64-c1.sh 2 "D=\"${N60_L_HOME}\"" 'echo x "$D"'
N64_E2_RC="${N64_P_RC}"
N64_E2_V="${N64_P_V}"
N64_E2_I="${N64_P_I}"
n64_cleanup
printf '        · 行为断言（`echo rm "$D"`，词名在引号内）rc=%s violations=%s 「间接」=%s 指名=%s ｜ 对照片（`echo x "$D"`，实参里**无** W 词）rc=%s violations=%s 「间接」=%s ⇒ 两值%s\n' \
  "${N64_E1_RC}" "${N64_E1_V}" "${N64_E1_I}" "${N64_E1_NM}" "${N64_E2_RC}" "${N64_E2_V}" "${N64_E2_I}" \
  "$([ "${N64_E1_RC}" -ne "${N64_E2_RC}" ] && printf '不同 ⇒ 有鉴别力' || printf '相同 ⇒ 无鉴别力')"
if [ "${N64_E1_RC}" -eq 1 ] && [ "${N64_E1_V}" -ge 1 ] && [ "${N64_E1_I}" -ge 1 ] && [ "${N64_E1_NM}" -ge 1 ] &&
  [ "${N64_E2_RC}" -eq 0 ] && [ "${N64_E2_V}" -eq 0 ]; then
  ok "${CASE}：行为断言成立（当前 rc=1/violations=${N64_E1_V}/「间接」=${N64_E1_I}/指名=${N64_E1_NM}；**已登记边界，非期望语义**）；对照片 rc=0/violations=0 ⇒ 红的成因是实参里的 W 词（两值不同 ⇒ 探针有鉴别力）"
else
  ko "${CASE} 行为已变化（**需 S3/S7 复审**）→ 真值{rc=${N64_E1_RC},v=${N64_E1_V},ind=${N64_E1_I},named=${N64_E1_NM}} 对照片{rc=${N64_E2_RC},v=${N64_E2_V},ind=${N64_E2_I}}"
fi

# ---------------------------------------------------------------- TC-64-6（切分守卫 ⑥）
CASE="TC-64-6（切分守卫 ⑥：引号内含 local D **文本** + 同文件**经 D 的真实写** ⇒ **必须仍 rc=1**，防误杀导致新漏检）"
printf '\n===== %s：夹具＝先行赋值 + `echo "a; local D; b"`（引号内陷阱文本）+ `rm -rf "$D/x"`；对照片＝同一陷阱文本但**删去真实写** ⇒ rc=0 =====\n' "${CASE}"
n64_case zz-i64-d1.sh 3 "D=\"${N60_L_HOME}\"" 'echo "a; local D; b"' 'rm -rf "$D/x"'
N64_F1_RC="${N64_P_RC}"
N64_F1_V="${N64_P_V}"
N64_F1_I="${N64_P_I}"
N64_F1_NM="${N64_P_NM}"
n64_cleanup
n64_case zz-i64-d1.sh 2 "D=\"${N60_L_HOME}\"" 'echo "a; local D; b"'
N64_F2_RC="${N64_P_RC}"
N64_F2_V="${N64_P_V}"
N64_F2_NM="${N64_P_NM}"
n64_cleanup
printf '        · 真值（陷阱文本 + 经 D 的真实写）rc=%s violations=%s 「间接」=%s 指名「zz-i64-d1.sh:3: 判据1b违规」=%s ｜ 对照片（仅陷阱文本、无真实写）rc=%s violations=%s 指名=%s ⇒ 两值%s（**不得**同为 0）\n' \
  "${N64_F1_RC}" "${N64_F1_V}" "${N64_F1_I}" "${N64_F1_NM}" "${N64_F2_RC}" "${N64_F2_V}" "${N64_F2_NM}" \
  "$([ "${N64_F1_RC}" -ne "${N64_F2_RC}" ] && printf '不同 ⇒ 有鉴别力' || printf '相同 ⇒ 无鉴别力')"
if [ "${N64_F1_RC}" -eq 1 ] && [ "${N64_F1_V}" -ge 1 ] && [ "${N64_F1_I}" -ge 1 ] && [ "${N64_F1_NM}" -ge 1 ] &&
  [ "${N64_F2_RC}" -eq 0 ] && [ "${N64_F2_V}" -eq 0 ] && [ "${N64_F2_NM}" -eq 0 ]; then
  ok "${CASE}：真值 rc=1/violations=${N64_F1_V}/「间接」=${N64_F1_I}/指名=${N64_F1_NM}（引号内陷阱文本**未**造成误杀 ⇒ 未出现新漏检）；对照片（无真实写）rc=0 ⇒ 红由真实写引起（两值不同 ⇒ 非恒真）"
else
  ko "${CASE} 失败（**疑似误杀 ⇒ 新漏检**）→ 真值{rc=${N64_F1_RC},v=${N64_F1_V},ind=${N64_F1_I},named=${N64_F1_NM}} 对照片{rc=${N64_F2_RC},v=${N64_F2_V},named=${N64_F2_NM}} ｜ 副本=${N64_T2}"
fi

# ---------------------------------------------------------------- TC-64-7（(G) 残余 E1·行为断言）
CASE="TC-64-7（(G) 残余 E1 **行为断言**：引号内含 { local D 文本 ⇒ **已知漏检 rc=0**；对照片＝同一结构但陷阱文本声明的是**别的名字** ⇒ rc=1 ⇒ 非恒真）"
printf '\n===== %s：★这是**已声明的 (G) 残余**（引号内 `{ local NAME` 文本被当作行内裸声明 ⇒ 误 kill ⇒ 同文件经该变量的真实写被抑制）⇒ **已知漏检，非期望语义**；本 Issue 按头注释 ①(a) 条登记，此例仅断言“当前行为”以防静默变化 =====\n' "${CASE}"
n64_case zz-i64-e1.sh 3 "D=\"${N60_L_HOME}\"" 'echo "{ local D"' 'rm -rf "$D/x"'
N64_G1_RC="${N64_P_RC}"
N64_G1_V="${N64_P_V}"
N64_G1_NM="${N64_P_NM}"
N64_G1_IND="${N64_P_I}"
n64_cleanup
n64_case zz-i64-e1.sh 3 "D=\"${N60_L_HOME}\"" 'echo "{ local E"' 'rm -rf "$D/x"'
N64_G2_RC="${N64_P_RC}"
N64_G2_V="${N64_P_V}"
N64_G2_NM="${N64_P_NM}"
N64_G2_IND="${N64_P_I}"
n64_cleanup
printf '        · 行为断言（陷阱文本声明**携带变量 D**）rc=%s violations=%s 「间接」=%s 指名=%s（**已知漏检**）｜ 对照片（陷阱文本声明**别的名字 E**、保留同一真实写）rc=%s violations=%s 「间接」=%s 指名=%s ⇒ 两值%s ✓ 有鉴别力\n' \
  "${N64_G1_RC}" "${N64_G1_V}" "${N64_G1_IND}" "${N64_G1_NM}" "${N64_G2_RC}" "${N64_G2_V}" "${N64_G2_IND}" "${N64_G2_NM}" \
  "$([ "${N64_G1_RC}" -ne "${N64_G2_RC}" ] && printf '不同' || printf '相同')"
if [ "${N64_G1_RC}" -eq 0 ] && [ "${N64_G1_V}" -eq 0 ] && [ "${N64_G1_NM}" -eq 0 ] &&
  [ "${N64_G2_RC}" -eq 1 ] && [ "${N64_G2_V}" -ge 1 ] && [ "${N64_G2_NM}" -ge 1 ]; then
  ok "${CASE}：行为断言成立（陷阱夹具 rc=0/violations=0 且无任何判据1b指名 —— **已声明的 (G) 残余、已知漏检，非期望语义**）；对照片（声明别的名字）rc=1/violations=${N64_G2_V}/指名=${N64_G2_NM} ⇒ 两值不同、探针有鉴别力 ⇒ 非恒真"
else
  ko "${CASE} 行为已变化（**需 S3/S7 复审并同步头注释**）→ 陷阱夹具{rc=${N64_G1_RC},v=${N64_G1_V},ind=${N64_G1_IND},named=${N64_G1_NM}} 对照片{rc=${N64_G2_RC},v=${N64_G2_V},ind=${N64_G2_IND},named=${N64_G2_NM}}"
fi

# ---------------------------------------------------------------- TC-64-8（(G) 残余 E2·行为断言）
CASE="TC-64-8（(G) 残余 E2 **行为断言**：heredoc 体内含 { local D ⇒ **已知漏检 rc=0**；对照片＝陷阱文本声明别的名字 ⇒ rc=1 ⇒ 非恒真）"
printf '\n===== %s：★同为**已声明的 (G) 残余**（heredoc 体不被解析 ⇒ 其内 `{ local NAME` 文本仍可误 kill）⇒ **已知漏检，非期望语义** =====\n' "${CASE}"
n64_case zz-i64-f1.sh 5 "D=\"${N60_L_HOME}\"" 'cat <<EOF' '{ local D' 'EOF' 'rm -rf "$D/x"'
N64_H1_RC="${N64_P_RC}"
N64_H1_V="${N64_P_V}"
N64_H1_NM="${N64_P_NM}"
N64_H1_IND="${N64_P_I}"
n64_cleanup
n64_case zz-i64-f1.sh 5 "D=\"${N60_L_HOME}\"" 'cat <<EOF' '{ local E' 'EOF' 'rm -rf "$D/x"'
N64_H2_RC="${N64_P_RC}"
N64_H2_V="${N64_P_V}"
N64_H2_NM="${N64_P_NM}"
N64_H2_IND="${N64_P_I}"
n64_cleanup
printf '        · 行为断言（heredoc 体内声明**携带变量 D**）rc=%s violations=%s 「间接」=%s 指名=%s（**已知漏检**）｜ 对照片（体内声明**别的名字 E**、保留同一真实写）rc=%s violations=%s 「间接」=%s 指名=%s ⇒ 两值%s ✓ 有鉴别力\n' \
  "${N64_H1_RC}" "${N64_H1_V}" "${N64_H1_IND}" "${N64_H1_NM}" "${N64_H2_RC}" "${N64_H2_V}" "${N64_H2_IND}" "${N64_H2_NM}" \
  "$([ "${N64_H1_RC}" -ne "${N64_H2_RC}" ] && printf '不同' || printf '相同')"
if [ "${N64_H1_RC}" -eq 0 ] && [ "${N64_H1_V}" -eq 0 ] && [ "${N64_H1_NM}" -eq 0 ] &&
  [ "${N64_H2_RC}" -eq 1 ] && [ "${N64_H2_V}" -ge 1 ] && [ "${N64_H2_NM}" -ge 1 ]; then
  ok "${CASE}：行为断言成立（陷阱夹具 rc=0/violations=0 且无任何判据1b指名 —— **已声明的 (G) 残余、已知漏检，非期望语义**）；对照片（体内声明别的名字）rc=1/violations=${N64_H2_V}/指名=${N64_H2_NM} ⇒ 两值不同 ⇒ 非恒真"
else
  ko "${CASE} 行为已变化（**需 S3/S7 复审并同步头注释**）→ 陷阱夹具{rc=${N64_H1_RC},v=${N64_H1_V},ind=${N64_H1_IND},named=${N64_H1_NM}} 对照片{rc=${N64_H2_RC},v=${N64_H2_V},ind=${N64_H2_IND},named=${N64_H2_NM}}"
fi

# ---------------------------------------------------------------- TC-64-9（AC-4 反向·基线硬值）
CASE="TC-64-9（AC-4 反向·本仓（无注入）violations=0/checked=${BASELINE_CHECKED}/rc=0 逐值硬断言 + 本组副本对照片同值）"
printf '\n===== %s =====\n' "${CASE}"
N64_REPO_O=""
N64_REPO_RC=0
N64_REPO_O="$(bash "${ROOT_DIR}/scripts/check-no-global-writes.sh" 2>&1)" || N64_REPO_RC=$?
N64_REPO_V="$(n60_num "$(n60_field "${N64_REPO_O}" violations)")"
N64_REPO_K="$(n60_num "$(n60_field "${N64_REPO_O}" checked)")"
N64_REPO_I="$(n60_cnt "${N64_REPO_O}" '间接')"
N64_T9="$(mktemp -d "${TMPDIR:-/tmp}/soxbot-n64i.XXXXXX")"
N64_C9="${N64_T9}/copy"
N64_MK9=0
n60_copy "${N64_C9}" || N64_MK9=$?
n64_probe "${N64_C9}"
printf '        · 本仓（无注入）rc=%s violations=%s checked=%s 「间接」=%s ｜ 本组副本对照片（无注入）构建 rc=%s rc=%s violations=%s checked=%s ⇒ 逐值%s（与 TC-I-2① 同口径；此处为本组**自包含**的必要对照）\n' \
  "${N64_REPO_RC}" "${N64_REPO_V}" "${N64_REPO_K}" "${N64_REPO_I}" "${N64_MK9}" "${N64_RC}" "${N64_V}" "${N64_K}" \
  "$([ "${N64_REPO_RC}" -eq 0 ] && [ "${N64_REPO_V}" -eq 0 ] && [ "${N64_REPO_K}" -eq "${BASELINE_CHECKED}" ] && [ "${N64_RC}" -eq 0 ] && [ "${N64_V}" -eq 0 ] && [ "${N64_K}" -eq "${BASELINE_CHECKED}" ] && printf '齐备' || printf '不齐备（见 FAIL）')"
if [ "${N64_REPO_RC}" -eq 0 ] && [ "${N64_REPO_V}" -eq 0 ] && [ "${N64_REPO_K}" -eq "${BASELINE_CHECKED}" ] && [ "${N64_REPO_I}" -eq 0 ] &&
  [ "${N64_MK9}" -eq 0 ] && [ "${N64_RC}" -eq 0 ] && [ "${N64_V}" -eq 0 ] && [ "${N64_K}" -eq "${BASELINE_CHECKED}" ]; then
  ok "${CASE}：本仓 rc=0/violations=0/checked=${BASELINE_CHECKED}/「间接」=0（逐值硬断言）且本组副本对照片同值（rc=0/violations=0/checked=${N64_K}）⇒ 本组新增用例未污染基线（AC-4 反向）"
else
  ko "${CASE} 失败 → 本仓{rc=${N64_REPO_RC},v=${N64_REPO_V},k=${N64_REPO_K},ind=${N64_REPO_I}} 副本{构建 rc=${N64_MK9},rc=${N64_RC},v=${N64_V},k=${N64_K}}"
fi
rm -rf "${N64_T9}" 2>/dev/null || true

# ════════ TC-65-1 ~ TC-65-4：Issue #65 判据 1b 的 kill **序贯语义** ════════
# 背景（Issue #65 §1）：旧版把 kill 记为「kill 名单」，并在收集结束后对全文件再由减一次
#   （与文件内先后顺序**无关**）⇒ 裸声明（`local D` / `declare D` / `readonly D` / `export D`）
#   成为**终态**：其后 `D="$HOME/.pi/agent"` 这类「携带 L 的赋值」**不再把名字加回**集合，
#   于是同文件内经 `$D` 的真实全局写被**静默放过**（= 真实漏检；HEAD 亦漏）。
# 修法：kill 与 add 改为**序贯事件**（`<行号><TAB><add|kill><TAB><名字>`），判定段按行序
#   lockstep 重放（每个事件只处理一次）⇒ 取「最后一个 ≤ 写行的事件」判 membership。
# 本组用 `n64_case`（副本 + 对照片 + 指名 + 反向转绿），与 TC-64-* 同口径。
#
# ★ 三条纪律（与 TC-60 / TC-64 同款）：① 变量引用一律 `${VAR}`；② 探针须**自证有鉴别力**
#   （对照片 vs 真值必须不同）；③ 计数为 0 / 构建失败时**打印真实值**并判 FAIL，绝不静默降级。

# ---------------------------------------------------------------- TC-65-1（AC-1 正例）
CASE="TC-65-1（AC-1 正例·**裸声明（独占行）之后**的携带-L 赋值必须**重新入集**）"
printf '\n===== %s：夹具＝`local D` / `D="%s"` / `mkdir -p "\$D/zz"` ⇒ 必须 rc=1 且指名 :3（改前 rc=0＝漏检）；删注入 ⇒ rc=0（反向转绿 ⇒ 非恒真）=====\n' "${CASE}" "${N60_L_HOME}"
n64_case zz-i65-a1.sh 3 "local D" "D=\"${N60_L_HOME}\"" "mkdir -p \"\$D/zz\""
printf '        · 对照片（无注入）rc=%s violations=%s checked=%s ｜ 注入后 rc=%s violations=%s checked=%s（期望 %s）「间接」=%s 指名「zz-i65-a1.sh:3: 判据10f违规」=%s ｜ 反向转绿（删注入）rc=%s violations=%s checked=%s\n' \
  "${N64_B_RC}" "${N64_B_V}" "${N64_K0}" "${N64_P_RC}" "${N64_P_V}" "${N64_P_K}" "$((N64_K0 + 1))" "${N64_P_I}" "${N64_P_NM}" "${N64_Q_RC}" "${N64_Q_V}" "${N64_Q_K}"
if [ "${N64_B_RC}" -eq 0 ] && [ "${N64_B_V}" -eq 0 ] && [ "${N64_K0}" -eq "${BASELINE_CHECKED}" ] &&
  [ "${N64_P_RC}" -eq 1 ] && [ "${N64_P_V}" -ge 1 ] && [ "${N64_P_I}" -ge 1 ] && [ "${N64_P_NM}" -ge 1 ] &&
  [ "${N64_P_K}" -eq "$((N64_K0 + 1))" ] &&
  [ "${N64_Q_RC}" -eq 0 ] && [ "${N64_Q_V}" -eq 0 ] && [ "${N64_Q_K}" -eq "${N64_K0}" ]; then
  ok "${CASE}：对照片 rc=0/violations=0/checked=${N64_K0}；注入后 rc=1/violations=${N64_P_V}/checked=${N64_P_K} 且含「间接」（${N64_P_I}）与指名「zz-i65-a1.sh:3: 判据1b违规」（${N64_P_NM}）；删注入 ⇒ rc=0/violations=0/checked=${N64_Q_K}（反向转绿 ⇒ 非恒真；**改前基线此处 rc=0 = Issue #65 漏检**）"
else
  ko "${CASE} 失败 → 对照片{构建 rc=${N64_MK},rc=${N64_B_RC},v=${N64_B_V},k=${N64_K0}} 注入后{rc=${N64_P_RC},v=${N64_P_V},k=${N64_P_K},ind=${N64_P_I},named=${N64_P_NM},direct=${N64_P_DIRECT}} 反向{rc=${N64_Q_RC},v=${N64_Q_V},k=${N64_Q_K}} ｜ 副本=${N64_T2}"
fi
n64_cleanup

# ---------------------------------------------------------------- TC-65-2（AC-1 正例·四种裸声明形态）
CASE="TC-65-2（AC-1 正例·local / declare / readonly / export 四种裸声明**均不得**成为终态）"
printf '\n===== %s：四种裸声明各建独立副本 ⇒ 均应 rc=1 且指名 :3；每例删注入 ⇒ rc=0（反向转绿）=====\n' "${CASE}"
N65_BAD=0
N65_IDX=0
for n65_kw in local declare readonly export; do
  N65_IDX=$((N65_IDX + 1))
  n64_case "zz-i65-k${N65_IDX}.sh" 3 "${n65_kw} D" "D=\"${N60_L_HOME}\"" "mkdir -p \"\$D/zz\""
  if [ "${N64_MK}" -ne 0 ] || [ "${N64_B_RC}" -ne 0 ] || [ "${N64_B_V}" -ne 0 ] ||
    [ "${N64_P_RC}" -ne 1 ] || [ "${N64_P_NM}" -lt 1 ] || [ "${N64_Q_RC}" -ne 0 ] || [ "${N64_Q_V}" -ne 0 ]; then
    N65_BAD=$((N65_BAD + 1))
    printf '        · `%s D` ⇒ FAIL（构建 rc=%s ｜ 注入后 rc=%s violations=%s 指名=%s ｜ 反向 rc=%s violations=%s）\n' \
      "${n65_kw}" "${N64_MK}" "${N64_P_RC}" "${N64_P_V}" "${N64_P_NM}" "${N64_Q_RC}" "${N64_Q_V}"
  else
    printf '        · `%s D` ⇒ rc=1 且指名（注入后 violations=%s 指名=%s）｜ 反向转绿 rc=0\n' \
      "${n65_kw}" "${N64_P_V}" "${N64_P_NM}"
  fi
  n64_cleanup
done
if [ "${N65_BAD}" -eq 0 ]; then
  ok "${CASE}：四种裸声明后，携带 L 的赋值均**重新入集**（各 rc=1 且指名 :3、各反向转绿 rc=0）"
else
  ko "${CASE}：${N65_BAD}/${N65_IDX} 种形态仍漏检（改前为 4/4 全漏）"
fi

# ---------------------------------------------------------------- TC-65-3（AC-1 反例·kill 在 add 之后）
CASE="TC-65-3（AC-1 反例·kill 在 add **之后** ⇒ 必须 rc=0；对照片＝删去后置 kill ⇒ rc=1 ⇒ 有鉴别力）"
printf '\n===== %s：夹具＝`D="%s"` / `local D` / `mkdir -p "\$D/zz"` ⇒ 必须 rc=0（写行处 D 已被 kill）；对照片＝删去第 2 行 ⇒ 必须 rc=1 ====\n' "${CASE}" "${N60_L_HOME}"
N65_T3="$(mktemp -d "${TMPDIR:-/tmp}/soxbot-n65c.XXXXXX")"
N65_C3="${N65_T3}/copy"
N65_C3_MK=0
n60_copy "${N65_C3}" || N65_C3_MK=$?
printf 'D="%s"\nlocal D\nmkdir -p "$D/zz"\n' "${N60_L_HOME}" >"${N65_C3}/scripts/zz-i65-f.sh"
n64_probe "${N65_C3}"
N65_F_RC="${N64_RC}"
N65_F_V="${N64_V}"
N65_F_K="${N64_K}"
printf 'D="%s"\nmkdir -p "$D/zz"\n' "${N60_L_HOME}" >"${N65_C3}/scripts/zz-i65-f.sh"
n64_probe "${N65_C3}"
N65_F2_RC="${N64_RC}"
N65_F2_V="${N64_V}"
N65_F2_K="${N64_K}"
N65_F2_NM="$(n60_cnt "${N64_OUT}" 'zz-i65-f.sh:2: 判据1b违规')"
printf '        · 反例（后置 kill）rc=%s violations=%s checked=%s ｜ 对照片（无 kill）rc=%s violations=%s checked=%s 指名=%s ⇒ 探针%s\n' \
  "${N65_F_RC}" "${N65_F_V}" "${N65_F_K}" "${N65_F2_RC}" "${N65_F2_V}" "${N65_F2_K}" "${N65_F2_NM}" \
  "$([ "${N65_F_RC}" -eq 0 ] && [ "${N65_F2_RC}" -eq 1 ] && printf '有鉴别力（同一夹具仅差一行 ⇒ 结论相反）' || printf '**无**鉴别力（见 FAIL）')"
if [ "${N65_C3_MK}" -eq 0 ] && [ "${N65_F_RC}" -eq 0 ] && [ "${N65_F_V}" -eq 0 ] &&
  [ "${N65_F2_RC}" -eq 1 ] && [ "${N65_F2_V}" -ge 1 ] && [ "${N65_F2_NM}" -ge 1 ]; then
  ok "${CASE}：反例 rc=0/violations=0（写行处最后一个事件为 kill ⇒ 不携带 L）；对照片 rc=1/violations=${N65_F2_V} 且指名「zz-i65-f.sh:2: 判据1b违规」（${N65_F2_NM}）⇒ 非恒真，且未把 §1 的镜像例改红"
else
  ko "${CASE} 失败 → 反例{构建 rc=${N65_C3_MK},rc=${N65_F_RC},v=${N65_F_V},k=${N65_F_K}} 对照片{rc=${N65_F2_RC},v=${N65_F2_V},k=${N65_F2_K},named=${N65_F2_NM}} ｜ 副本=${N65_T3}"
fi
rm -rf "${N65_T3}" 2>/dev/null || true

# ---------------------------------------------------------------- TC-65-4（性能·近线性）
CASE="TC-65-4（性能·行序重放必须保持**近线性**：完整副本上检查器墙钟 ≤5s）"
printf '\n===== %s：完整副本（scripts/ 全量，含本脚本自身）上计时 ⇒ 必须 ≤5s（“写行 × 事件”二次扫描的中间实现为 41s ⇒ 59× 回归）=====\n' "${CASE}"
N65_T4="$(mktemp -d "${TMPDIR:-/tmp}/soxbot-n65d.XXXXXX")"
N65_C4="${N65_T4}/copy"
N65_C4_MK=0
n60_copy "${N65_C4}" || N65_C4_MK=$?
N65_T0="$(date +%s)"
n60_run "${N65_C4}" >/dev/null 2>&1 || true
N65_T1="$(date +%s)"
N65_DT=$((N65_T1 - N65_T0))
printf '        · 完整副本构建 rc=%s ｜ 检查器耗时 %ss（上限 5s）\n' "${N65_C4_MK}" "${N65_DT}"
if [ "${N65_C4_MK}" -eq 0 ] && [ "${N65_DT}" -le 5 ]; then
  ok "${CASE}：完整副本 ≤ 5s（行序重放为「每个事件只处理一次」的 lockstep ⇒ 近线性）"
else
  ko "${CASE} 失败 → 构建 rc=${N65_C4_MK} 耗时 ${N65_DT}s（>5s ⇒ 行序判定退化为二次扫描）"
fi
rm -rf "${N65_T4}" 2>/dev/null || true

# ════════════ TC-S-1 / TC-S-2：Issue #59「第 5 要素」（哈希/行号快照断言文件的自动格式化处置）════════════
# 背景（Issue #59 §1.1 / §4）：TY-1 在 `docs/agents/templates/workflow.md` 的**既有**小节
#   `### 提交后自动格式化的处置（强制）` = **锚 A**（终止锚 = 下一个 `## `，实测
#   `## 5. 阶段交付物清单（DoD）`）内**追加第 5 要素**（快照断言文件上的两种处置 + 优先级/时序）。
#   AC-4：把「条款存在」钉成 **锚 A 区间内的关键词计数** —— K 七词 + K2 四词 + K3 三串 = **13 项**，
#         每词 ≥1 才 PASS（**改前基线 13 项全为 0** ⇒ 断言非恒真）；并**自证探针有鉴别力**
#         （对照片 0 命中）且 **fail-closed**（文件缺失 / 锚缺失 / 区间为空 / 词项为空 ⇒ 立即 FAIL，
#         绝不把「区间空 ⇒ 计数 0」当通过，也不静默跳过）。
#   AC-5：**反向**断言 —— 条款正文**不得**进 `docs/agents/AGENTS.global.md`（K3 三串 0 命中），
#         且同一组特征串在 `workflow.md`（含锚 A 区间内）必须 ≥1（否则「0 命中」无鉴别力）。
#
# ★★ 区间抽取**一律** `sed -n '/起/,/止/p'`，**禁** `awk '/起/,/止/'`：终止锚也能匹配起始行时
#    （例如起 `^### X`、止 `^## `）BSD awk 会把区间截断成 1 行 ⇒ 计数假 0（本仓实测过 1 行 vs 21 行）。
#    故锚点字符串内**不得出现 `/`**（sed 以 `/` 为定界符）。
#
# 三条纪律（与 TC-F-4/F-5、TC-N-1/N-2 同款）：
#   1) 变量引用一律 `${VAR}` 定界（scripts/check-locale-robust.sh）；
#   2) 探针须**自证有鉴别力**（对照片 0 命中 vs 真值 ≥1，且二者必须不同）；
#   3) 计数为 0 / 文件缺失 / 锚缺失 / 区间为空时**打印真实值**并判 FAIL，绝不静默降级。
# 位置说明：本文件按 Issue 顺序追加分组，故 #59 紧随 #57（TC-W）之后、SUMMARY 之前。
WF59="${ROOT_DIR}/docs/agents/templates/appendix/lessons.md"
AG59="${ROOT_DIR}/docs/agents/AGENTS.global.md"

# 锚 A（第 5 要素所在小节）与终止锚（下一个 `## `）
# Issue #70：该小节自 workflow.md `### 提交后自动格式化的处置（强制）` 迁入 lessons.md `## 1.`。
N59_TITLE='^## 1\. 提交后自动格式化的处置'
N59_START='^## 1\. 提交后自动格式化的处置'
N59_END='^## 2\.'
# 对照片特征串：**必然不存在**于本仓库任何流程文档（用于「探针有鉴别力」的「无」侧）
N59_ABSENT='__N59_ABSENT_PROBE__'
# fail-closed 自证用：**不存在**的文件 / **不存在**的锚
N59_NOFILE="${ROOT_DIR}/docs/agents/__N59_ABSENT_FILE__.md"
N59_NOANCHOR='^### __N59_ABSENT_ANCHOR__'

# K（7 词）/ K2（4 词）/ K3（3 串）——**每行一个**（含 `-` 与空格的串不做词拆分）
N59_K='快照断言
sha256
行号
同提交
重核
self-sha256
MX_SPEC'
N59_K2='适用对象
快照断言
threat-matrix
TC-26'
N59_K3='以本要素为准
同一专用提交
不产生提交'

n59_num() { # $1=任意字符串 → stdout=非负整数（非法/空 → 0；判定在外层，绝不静默）
  case "${1:-}" in
  '' | *[!0-9]*) printf '0\n' ;;
  *) printf '%s\n' "${1}" ;;
  esac
}

n59_count_file() { # $1=文件 $2=ERE → stdout=命中行数（文件缺失 → 0）
  local n
  n="$(grep -c -E -- "${2}" "${1}" 2>/dev/null || true)"
  n59_num "${n}"
}

n59_count_file_lit() { # $1=文件 $2=字面子串（-F）→ stdout=命中行数（文件缺失 → 0）
  local n
  n="$(grep -c -F -- "${2}" "${1}" 2>/dev/null || true)"
  n59_num "${n}"
}

n59_count_text() { # $1=文本 $2=字面子串（-F）→ stdout=命中行数
  local n
  n="$(printf '%s\n' "${1}" | grep -c -F -- "${2}" 2>/dev/null || true)"
  n59_num "${n}"
}

n59_nonempty() { # $1=文本 → stdout=非空行数（空文本 → 0）
  local n
  n="$(printf '%s\n' "${1}" | sed -e '/^$/d' | grep -c '' || true)"
  n59_num "${n}"
}

n59_region() { # $1=文件 $2=起始锚 $3=终止锚 → stdout=区间文本（★ sed，**禁 awk**）
  sed -n "/${2}/,/${3}/p" "${1}" 2>/dev/null || true
}

n59_field() { # $1=探针输出 $2=数值字段名（title/end/region/ctrl/keysum/zeros/kw_n/rc）→ stdout=数值
  printf '%s\n' "${1}" | sed -n "s/.*${2}=\([0-9][0-9]*\).*/\1/p" | tail -n 1
}

n59_hits() { # $1=探针输出 → stdout=`hits=` 字段原文（每词真实计数，失败诊断用）
  printf '%s\n' "${1}" | sed -n 's/.*hits=\(.*\) rc=[0-9][0-9]*.*/\1/p' | tail -n 1
}

# 单组探针：stdout = 诊断行（含**每个词的真实计数**）+ 机器行
#   `N59PROBE group=… title=… end=… region=… ctrl=… keysum=… zeros=… kw_n=… hits=… rc=…`
#   rc=0 ⇒ 文件存在 ∧ 标题锚存在 ∧ 终止锚存在 ∧ 区间非空 ∧ 每词 ≥1 ∧ 对照片 0 命中 ∧ 词项 ≥1
n59_probe() { # $1=组名 $2=关键词清单（每行一个）[$3=文件 $4=标题锚 $5=起始锚 $6=终止锚]
  local name="${1}" keys="${2}" file="${3:-${WF59}}" title="${4:-${N59_TITLE}}" start="${5:-${N59_START}}" end="${6:-${N59_END}}"
  local title_n end_n region region_n ctrl_n kw n keysum zeros kw_n bad kwhits zeros_list
  bad=0
  keysum=0
  zeros=0
  kw_n=0
  kwhits=""
  zeros_list=""
  if [ ! -f "${file}" ]; then
    printf '        · 组 %s FAIL：锚缺失（文件不存在：%s）\n' "${name}" "${file}"
    printf 'N59PROBE group=%s title=0 end=0 region=0 ctrl=0 keysum=0 zeros=0 kw_n=0 hits= rc=1\n' "${name}"
    return 1
  fi
  title_n="$(n59_count_file "${file}" "${title}")"
  end_n="$(n59_count_file "${file}" "${end}")"
  # ★ 区间抽取：sed（**不是** awk；见上文陷阱说明）
  region="$(n59_region "${file}" "${start}" "${end}")"
  region_n="$(n59_nonempty "${region}")"
  ctrl_n="$(n59_count_text "${region}" "${N59_ABSENT}")"
  while IFS= read -r kw; do
    [ -n "${kw}" ] || continue
    kw_n=$((kw_n + 1))
    n="$(n59_count_text "${region}" "${kw}")"
    kwhits="${kwhits}${kw}=${n} "
    keysum=$((keysum + n))
    if [ "${n}" -lt 1 ]; then
      zeros=$((zeros + 1))
      zeros_list="${zeros_list}${kw} "
    fi
  done <<N59_KW_EOF
${keys}
N59_KW_EOF
  printf '        · 组 %s：标题锚命中=%s ｜ 终止锚命中=%s ｜ 区间非空行数=%s ｜ 词项=%s ｜ **每词真实计数**：%s\n' \
    "${name}" "${title_n}" "${end_n}" "${region_n}" "${kw_n}" "${kwhits}"
  printf '        · 组 %s：对照片 `%s` 同区间命中=%s（期望 0）\n' "${name}" "${N59_ABSENT}" "${ctrl_n}"
  if [ "${title_n}" -lt 1 ]; then
    printf '        · 组 %s FAIL：锚缺失（标题锚 [%s] 在 %s 命中 %s 次）\n' "${name}" "${title}" "${file}" "${title_n}"
    bad=1
  fi
  if [ "${end_n}" -lt 1 ]; then
    printf '        · 组 %s FAIL：锚缺失（终止锚 [%s] 在 %s 命中 %s 次 ⇒ 区间会一路取到文件尾）\n' "${name}" "${end}" "${file}" "${end_n}"
    bad=1
  fi
  if [ "${region_n}" -lt 1 ]; then
    printf '        · 组 %s FAIL：锚缺失/区间为空（[%s] → [%s] 非空行 %s 行）\n' "${name}" "${start}" "${end}" "${region_n}"
    bad=1
  fi
  if [ "${kw_n}" -lt 1 ]; then
    printf '        · 组 %s FAIL：词清单为空（0 项 ⇒ 断言会恒真，必须 FAIL）\n' "${name}"
    bad=1
  fi
  if [ "${zeros}" -gt 0 ]; then
    printf '        · 组 %s FAIL：计数为 0 的词 %s 项：%s（真实计数见上）\n' "${name}" "${zeros}" "${zeros_list}"
    bad=1
  fi
  if [ "${ctrl_n}" -ne 0 ]; then
    printf '        · 组 %s FAIL：对照片 `%s` 命中 %s 次（期望 0 ⇒ 探针恒真）\n' "${name}" "${N59_ABSENT}" "${ctrl_n}"
    bad=1
  fi
  printf 'N59PROBE group=%s title=%s end=%s region=%s ctrl=%s keysum=%s zeros=%s kw_n=%s hits=%s rc=%s\n' \
    "${name}" "${title_n}" "${end_n}" "${region_n}" "${ctrl_n}" "${keysum}" "${zeros}" "${kw_n}" "${kwhits}" "${bad}"
  if [ "${bad}" -ne 0 ]; then
    return 1
  fi
  return 0
}

CASE="TC-S-1（AC-4·锚 A 区间 K/K2/K3 共 13 词计数 ≥1）"
printf '\n===== %s：锚 A 标题 + 终止锚存在 ｜ 区间内 K(7)+K2(4)+K3(3)=13 词各 ≥1 ｜ 对照片 0 命中 =====\n' "${CASE}"
printf "        · 区间抽取（★ 一律 sed，**禁 awk**）：sed -n '/%s/,/%s/p' docs/agents/templates/workflow.md\n" "${N59_START}" "${N59_END}"
N59_GNAMES=(K K2 K3)
N59_GKEYS=("${N59_K}" "${N59_K2}" "${N59_K3}")
N59_GEXPECT=(7 4 3)
N59_GN=3
N59_GI=0
N59_TITLE_N=0
N59_END_N=0
N59_REGION_N=0
N59_KWN=0
N59_KEYSUM=0
N59_ZEROS=0
N59_CTRL=0
N59_BADRC=0
N59_HITS_ALL=""
while [ "${N59_GI}" -lt "${N59_GN}" ]; do
  N59_GRC=0
  N59_GOUT="$(n59_probe "${N59_GNAMES[${N59_GI}]}" "${N59_GKEYS[${N59_GI}]}")" || N59_GRC=$?
  printf '%s\n' "${N59_GOUT}"
  N59_GT="$(n59_field "${N59_GOUT}" title)"
  N59_GE="$(n59_field "${N59_GOUT}" end)"
  N59_GR="$(n59_field "${N59_GOUT}" region)"
  N59_GC="$(n59_field "${N59_GOUT}" ctrl)"
  N59_GK="$(n59_field "${N59_GOUT}" keysum)"
  N59_GZ="$(n59_field "${N59_GOUT}" zeros)"
  N59_GW="$(n59_field "${N59_GOUT}" kw_n)"
  N59_GEXP="${N59_GEXPECT[${N59_GI}]}"
  N59_HITS_ALL="${N59_HITS_ALL}${N59_GNAMES[${N59_GI}]}{$(n59_hits "${N59_GOUT}")}"
  if [ "${N59_GI}" -eq 0 ]; then
    N59_TITLE_N="${N59_GT}"
    N59_END_N="${N59_GE}"
    N59_REGION_N="${N59_GR}"
  fi
  N59_KWN=$((N59_KWN + N59_GW))
  N59_KEYSUM=$((N59_KEYSUM + N59_GK))
  N59_ZEROS=$((N59_ZEROS + N59_GZ))
  N59_CTRL=$((N59_CTRL + N59_GC))
  if [ "${N59_GRC}" -ne 0 ] || [ "${N59_GW}" -ne "${N59_GEXP}" ]; then
    N59_BADRC=$((N59_BADRC + 1))
  fi
  N59_GI=$((N59_GI + 1))
  N59_HITS_ALL="${N59_HITS_ALL} "
done
# 「13 词」= **去重后 13 个词**（K7 + K2 4 + K3 3 = **14 个条目**；`快照断言` 在 K 与 K2 中**各计一次**
#   ⇒ 条目数 14、去重数 13）。两者**均硬断言**，不用任何一边掩盖另一边。
N59_ENTRIES_EXP=14
N59_UNIQUE_EXP=13
N59_UNIQUE_N="$(printf '%s\n%s\n%s\n' "${N59_K}" "${N59_K2}" "${N59_K3}" | sed -e '/^$/d' | LC_ALL=C sort -u | grep -c '' || true)"
N59_UNIQUE_N="$(n59_num "${N59_UNIQUE_N}")"
N59_DESC="title=${N59_TITLE_N} end=${N59_END_N} region=${N59_REGION_N} kw_n=${N59_KWN}(期望 ${N59_ENTRIES_EXP}=7+4+3) uniq=${N59_UNIQUE_N}(期望 ${N59_UNIQUE_EXP}) keysum=${N59_KEYSUM} zeros=${N59_ZEROS} ctrl=${N59_CTRL}(期望 0) bad_rc=${N59_BADRC}(期望 0)｜${N59_HITS_ALL}"
printf '        · 合计：%s\n' "${N59_DESC}"
if [ "${N59_BADRC}" -ne 0 ] || [ "${N59_KWN}" -ne "${N59_ENTRIES_EXP}" ] || [ "${N59_UNIQUE_N}" -ne "${N59_UNIQUE_EXP}" ] ||
  [ "${N59_ZEROS}" -ne 0 ] || [ "${N59_CTRL}" -ne 0 ] ||
  [ "${N59_TITLE_N}" -lt 1 ] || [ "${N59_END_N}" -lt 1 ] || [ "${N59_REGION_N}" -lt 1 ]; then
  ko "TC-S-1（AC-4）锚 A 区间 K/K2/K3 词计数未按预期（fail-closed）→ 实际值：${N59_DESC}"
else
  ok "TC-S-1（AC-4）锚 A 存在（标题 ${N59_TITLE_N} / 终止 ${N59_END_N}）且区间 ${N59_REGION_N} 行内 K7+K2-4+K3-3 = ${N59_ENTRIES_EXP} 条目（去重 ${N59_UNIQUE_N}=13 词）全部 ≥1（计数合计 ${N59_KEYSUM}）；对照片「${N59_ABSENT}」命中 ${N59_CTRL}=0 ⇒ 非恒真；组失败数=${N59_BADRC}"
fi

CASE="TC-S-2（AC-5·反向断言 + 探针鉴别力自证 + fail-closed 自证）"
printf '\n===== %s：K3 三串在 docs/agents/AGENTS.global.md 必须 0 命中；同串在 workflow.md 必须 ≥1；文件/锚缺失 ⇒ rc≠0 且打印「锚缺失」=====\n' "${CASE}"
N59_Y2_BAD=0
N59_AG_EXIST=0
[ -f "${AG59}" ] && N59_AG_EXIST=1
N59_AG_TOTAL=0
N59_WF_TOTAL=0
N59_AG_LIST=""
N59_WF_LIST=""
printf '        · 反向断言目标文件 `%s` 存在=%s（期望 1）；**文件不存在时计数必然退化为 0（假绿）** ⇒ 显式判 FAIL\n' "${AG59}" "${N59_AG_EXIST}"
if [ "${N59_AG_EXIST}" -ne 1 ]; then
  N59_Y2_BAD=$((N59_Y2_BAD + 1))
fi
N59_K3_ARR=()
N59_K3_N=0
while IFS= read -r N59_ONE; do
  [ -n "${N59_ONE}" ] || continue
  N59_K3_ARR[${N59_K3_N}]="${N59_ONE}"
  N59_K3_N=$((N59_K3_N + 1))
done <<N59_K3_EOF
${N59_K3}
N59_K3_EOF
N59_REGION_A="$(n59_region "${WF59}" "${N59_START}" "${N59_END}")"
N59_K3I=0
while [ "${N59_K3I}" -lt "${N59_K3_N}" ]; do
  N59_STR="${N59_K3_ARR[${N59_K3I}]}"
  N59_AGH="$(n59_count_file_lit "${AG59}" "${N59_STR}")"
  N59_WFH="$(n59_count_file_lit "${WF59}" "${N59_STR}")"
  N59_WFRH="$(n59_count_text "${N59_REGION_A}" "${N59_STR}")"
  N59_AG_TOTAL=$((N59_AG_TOTAL + N59_AGH))
  N59_WF_TOTAL=$((N59_WF_TOTAL + N59_WFH))
  N59_AG_LIST="${N59_AG_LIST}${N59_STR}=${N59_AGH} "
  N59_WF_LIST="${N59_WF_LIST}${N59_STR}=${N59_WFH} "
  printf '        · 特征串 `%s`：AGENTS.global.md 命中=%s（期望 0）｜ workflow.md 命中=%s（期望 ≥1）｜ 其中锚 A 区间内=%s（期望 ≥1）\n' \
    "${N59_STR}" "${N59_AGH}" "${N59_WFH}" "${N59_WFRH}"
  if [ "${N59_AGH}" -ne 0 ] || [ "${N59_WFH}" -lt 1 ] || [ "${N59_WFRH}" -lt 1 ]; then
    N59_Y2_BAD=$((N59_Y2_BAD + 1))
  fi
  N59_K3I=$((N59_K3I + 1))
done
N59_DISC="$(printf 'AGENTS.global.md 合计=%s（期望 0）vs workflow.md 合计=%s（期望 ≥3）⇒ %s' \
  "${N59_AG_TOTAL}" "${N59_WF_TOTAL}" "$([ "${N59_AG_TOTAL}" != "${N59_WF_TOTAL}" ] && printf '不同 ⇒ 有鉴别力' || printf '相同 ⇒ 无鉴别力')")"
printf '        · 探针鉴别力自证：%s\n' "${N59_DISC}"
printf '        · 逐串实测：AG[%s] WF[%s]\n' "${N59_AG_LIST}" "${N59_WF_LIST}"
if [ "${N59_AG_TOTAL}" -ne 0 ] || [ "${N59_WF_TOTAL}" -lt 3 ] || [ "${N59_AG_TOTAL}" = "${N59_WF_TOTAL}" ]; then
  N59_Y2_BAD=$((N59_Y2_BAD + 1))
fi
# fail-closed 自证①：**文件不存在** ⇒ 同一探针必须 rc≠0 且打印「锚缺失」（否则「0 命中」可被缺失文件伪造）
N59_FC1_RC=0
N59_FC1_OUT="$(n59_probe 'Y59-FC-FILE' "${N59_K3}" "${N59_NOFILE}")" || N59_FC1_RC=$?
printf '%s\n' "${N59_FC1_OUT}"
N59_FC1_HIT="$(n59_count_text "${N59_FC1_OUT}" '锚缺失')"
# fail-closed 自证②：**锚不存在** ⇒ 同上，并须打印「区间为空」（区间不得退化为「计数 0 ⇒ 通过」）
N59_FC2_RC=0
N59_FC2_OUT="$(n59_probe 'Y59-FC-ANCHOR' "${N59_K3}" "${WF59}" "${N59_NOANCHOR}" "${N59_NOANCHOR}" "${N59_END}")" || N59_FC2_RC=$?
printf '%s\n' "${N59_FC2_OUT}"
N59_FC2_HIT="$(n59_count_text "${N59_FC2_OUT}" '锚缺失')"
N59_FC2_EMPTY="$(n59_count_text "${N59_FC2_OUT}" '区间为空')"
printf '        · fail-closed 自证实际值：文件不存在（%s）→ rc=%s（期望 ≠0）「锚缺失」行=%s（期望 ≥1）｜ 锚不存在（%s）→ rc=%s（期望 ≠0）「锚缺失」=%s（≥1）「区间为空」=%s（≥1）\n' \
  "${N59_NOFILE}" "${N59_FC1_RC}" "${N59_FC1_HIT}" "${N59_NOANCHOR}" "${N59_FC2_RC}" "${N59_FC2_HIT}" "${N59_FC2_EMPTY}"
if [ "${N59_FC1_RC}" -eq 0 ] || [ "${N59_FC1_HIT}" -lt 1 ] || [ "${N59_FC2_RC}" -eq 0 ] ||
  [ "${N59_FC2_HIT}" -lt 1 ] || [ "${N59_FC2_EMPTY}" -lt 1 ]; then
  N59_Y2_BAD=$((N59_Y2_BAD + 1))
fi
if [ "${N59_Y2_BAD}" -eq 0 ]; then
  ok "TC-S-2（AC-5）K3 三串未进 AGENTS.global.md（合计命中 ${N59_AG_TOTAL}=0）且同串在 workflow.md 合计 ${N59_WF_TOTAL}（≥3）⇒ 探针有鉴别力；fail-closed 自证成立（文件不存在 rc=${N59_FC1_RC}≠0「锚缺失」${N59_FC1_HIT} 行；锚不存在 rc=${N59_FC2_RC}≠0「锚缺失」${N59_FC2_HIT} 行「区间为空」${N59_FC2_EMPTY} 行）"
else
  ko "TC-S-2（AC-5）失败（失败项数=${N59_Y2_BAD}）→ 文件存在=${N59_AG_EXIST}；${N59_DISC}；逐串 AG[${N59_AG_LIST}] WF[${N59_WF_LIST}]；fail-closed 自证 rc=${N59_FC1_RC}/${N59_FC2_RC}「锚缺失」=${N59_FC1_HIT}/${N59_FC2_HIT}「区间为空」=${N59_FC2_EMPTY}"
fi

printf '用例：TC-AC2-2 / TC-AC2-3（补充·正向）/ TC-AC2-4（补充·防假阴）/ TC-AC2-5（补充·fail-closed）/\n'
printf '      TC-X-1/2/7/8/9/10/11/12（Issue #32 分期术语一致性判定负例：具体 FAIL + rc==1；含正向对照与自指污染防护）\n'
printf '      TC-AC2-6（补充·组合）/ TC-AC3-2 / TC-AC3-2-S1（补充）/ TC-T1-17（conformance 门禁负例）/ TC-AC3-3 /\n'
printf '      TC-AC4-2-S1（补充）/ TC-AC3-4（补充·ci-check 属性侧锚定）/ 工作区清洁\n'
printf '      TC-8-1~18（Issue #8 标准同步与漂移检查；含 S7 findings 的 B1/M1/M2/m1/m2 专项）\n'
printf '      TC-14-1~14（A1–A6 / B1–B7 / C1）+ TC-14-F1~F3（S6）+ F8~F10（S7）\n'
printf '      TC-17-1~7（Issue #17 S7 复审整改：nlink 平台无关 / B6 更正 / 只读 / fail-closed / 唯一临时名）\n'
printf '      TC-13-1~8（Issue #13 非交互安全语义：超时包装三路径 / AC-D2 四串 / AC-D5 章节串 / AC-D3 生成侧 / 承载表绑定 / §5.1 驱动脚本）\n'
printf '      TC-23-1~4（Issue #23 备份记录诚实性：全新安装不记悬空 backup_dir / 覆盖式备份真实存在且含副本 / 摘要与清单一致 / 防恒真负例）\n'
printf '      TC-26-1~3（Issue #26 威胁矩阵：`:行号` ↔ 现行实现 + 脚本基准 sha256 + 矩阵自锚；均含防恒真对照）\n'
printf '      TC-Y-1~13（Issue #35 M1a 任务台账收口：台账唯一真源 / 正文退役 / 状态与列语义对账 / 自指污染与锚过宽的七种破坏注入）\n'
printf '      TC-Z-2/3/7（Issue #39 Epic #3 正文迁移负例：删引用行 ② → AC-2 / §11.1 删 1 行 → AC-3 / 引用行 5、7 两侧 → AC-8 恰 6）\n'
printf '      TC-F-4/F-5（Issue #47 提交后自动格式化纪律：workflow.md 五项 + git-conventions.md porcelain 计数 ≥1；AGENTS.global.md 反向 0 命中且探针非恒真）\n'
printf '      TC-B-4/B-5（Issue #54 本地分支卫生：DoD 节内 `删除分支`/`git branch` 计数 ≥1；临时仓库仅 main ⇒ [OK] / 增一分支 ⇒ [WARN]，两场景均 rc=0；脚本内 ls-remote/fetch/gh 合计 0 命中且探针对照片 ≥1）\n'
printf '      TC-N-1/N-2（Issue #53 报告落盘与自报条款：四锚 sed 区间关键词计数全部 ≥1；对照片恒 0 命中 ⇒ 探针有鉴别力；锚缺失/区间为空 ⇒ fail-closed 判 FAIL）\n'
printf '      TC-S-1/S-2（Issue #59 第 5 要素（哈希/行号快照断言文件的自动格式化处置）：锚 A 区间 K7+K2-4+K3-3=13 词各 ≥1 且打印每词真实计数；对照片 0 命中 ⇒ 非恒真；AGENTS.global.md 反向 0 命中且同串在 workflow.md ≥1 ⇒ 有鉴别力；文件/锚缺失 ⇒ rc≠0 且打印「锚缺失」）\n'
printf '      TC-W-1~5（Issue #57 全局写守卫：链接 wt 五场景 fail-closed/双旁路/主工作区/空串；判据1 注入转红 + 反向转绿；判据2/3 注入转红；扫描面缺失/文档缺失 ⇒ rc=2 且与 rc=1 不混同）\n'
printf '      TC-I-1/I-2（Issue #60 判据 1b（同文件间接写法）：四类注入（单跳赋值+重定向/多跳拼接+W 词/「~」字面量+mkdir/花括号+export 前缀声明）各 ⇒ 副本 rc=1 且含「间接」+ 「文件:行号」；删注入 ⇒ 同副本 rc=0（反向转绿·非恒真）；本仓 rc=0 且 violations=0/checked=基线值 逐值硬断言；三类排除形态（重赋值后安全写/同名跨函数/前缀拆分）⇒ rc=0（不假红）；探针鉴别力自证；无「../scripts」⇒ rc=2 且与 rc=1 不混同）\n'
printf '      TC-64-1~9（Issue #64 判据 1b 两处边沿收窄（变体 (G)）：AC-1 正例（同行**第 2 个** W 词实参含集合内变量）⇒ rc=1+「间接」+指名 / 反例（无 L 变量）⇒ rc=0 且对照片 rc=1；AC-2 正例（行内内联裸声明 `f() { local D; … }`）⇒ rc=0 且对照片 rc=1 / 反例（无内联声明）⇒ rc=1+「间接」+指名；AC-3②（F-2 `echo rm "$D"`）**维持登记**的行为断言 rc=1 且对照片 rc=0；切分守卫（⑥ 引号内 `local D` 文本 + 经 D 真实写）⇒ **仍 rc=1**（未误杀 ⇒ 无新漏检）；(G) 残余 E1/E2 行为断言 rc=0（**已知漏检**）且对照片 rc=1 ⇒ 非恒真；AC-4 反向：本仓 + 本组对照片 rc=0/violations=0/checked=基线值 逐值硬断言）\n'
printf '      TC-65-1~4（Issue #65 判据 1b 的 kill **序贯语义**：裸声明（local/declare/readonly/export）之后的携带-L 赋值必须**重新入集** ⇒ 各 rc=1 且指名 :3；镜像例（kill 在 add 之后）⇒ rc=0 且对照片 rc=1（⇒ 非恒真、未把镜像例改红）；四种裸声明形态全维回归；性能 lockstep 近线性 ≤5s）\n'
fi  # ★开源检出守卫 结束

# ════════════════ TC-G-2：Issue #69 AC-2「A 类形态」成对双向负例（逐条）════════════════
# 分类器 = **仓内** `scripts/gate-judgment-audit.sh --forms` / `--forms-stdin`（TG-2 已把 A/B
#   形态规则**正式入仓**）⇒ 本组断言的是**仓内分类器的实际行为**，不再是内嵌副本（残余 1 已关闭）。
# ★D-5（真缺陷；样例 `check-deps.sh:81`）：`-[fdes]` 原判据过宽 ⇒ `sed -e 's/…/'` / `grep -e PAT`
#   的**选项**被误判为文件测试。仓内 `FR_FTEST` 已收紧为「**条件位置**」；本组把**过宽原判据**
#   从仓内常量 `FR_LOOSE` **读出**（单一真相源，缺失即 FAIL）并在同一反向集上做**成对对照**。
#
# 四条断言（逐条打印实测值；指名到 `文件:行号`）：
#   ① 每形态**正向**（6 行夹具：4 个 A 形态 + 2 个 B 形态）⇒ 分类串必须 == `A A A A B B`
#   ② 每形态**反向**（8 行夹具：4 条注释/散文 + 3 条 D-5 形态 + 1 条 B 散文）⇒ **0 行**判 A/B
#   ③ **D-5 成对对照**：过宽原判据在同一反向集上命中 ≥2 行（收紧版 0 行）⇒ 收紧必要且有效
#   ④ **逐条回放**（AC-2 的「A 类清单每一条」）：仓内 A 类清单（`--forms` 产出，**唯一来源**）
#      每一条：**原文 ⇒ 判 A**（无漏检）且 **加 `# ` 前缀 ⇒ 不判 A**（无误判）
#
# ★非恒真证据方式（**已变更，如实登记**）：规则入仓后测试无法再"逐规则禁用"
#   ⇒ 改以 **成对双方向**（① 真构造 ⇒ A ／ ② 散文 ⇒ 非 A）＋ **④ 逐条回放** ＋ ③ D-5 对照
#   共同构成判别力证据：**恒真**分类器会在 ② 失败；**恒假**分类器会在 ①④ 失败。
FR_AUDIT="${ROOT_DIR}/scripts/gate-judgment-audit.sh"
G2_T="$(mktemp -d "${TMPDIR:-/tmp}/soxbot-g2.XXXXXX")"
G2_POS="${G2_T}/pos.txt"
G2_NEG="${G2_T}/neg.txt"
cat >"${G2_POS}" <<'G2POS'
if [ -x "${ROOT_DIR}/scripts/check-no-global-writes.sh" ]; then
if [ ! -f "${IGNORE_FILE}" ]; then
if diff -u "$E" "$A" >/dev/null 2>&1; then
case "${BRANCH}" in
if command -v rustc >/dev/null 2>&1; then
if kill -0 "${PID}" 2>/dev/null; then
G2POS
cat >"${G2_NEG}" <<'G2NEG'
# 见 scripts/gate.sh 的判据（散文提及 ⇒ 不得判 A）
# if [ -f "$X" ]; then 的说明（注释 ⇒ 不得判 A）
# 用 diff -u 比对（注释 ⇒ 不得判 A）
# case x in（注释 ⇒ 不得判 A）
sed -e 's/x/y/' "$f"
grep -e PATTERN "$f"
[ -n "$x" ] && sed -e 's/a/b/'
# command -v 用于探测（注释 ⇒ 不得判 B）
G2NEG
fr_classes() { # $1=文件 ⇒ stdout=每行一个分类（剔除 SUMMARY）
  bash "${FR_AUDIT}" --forms-stdin <"${1}" 2>/dev/null | LC_ALL=C grep -v '^JUDGMENT FORMS SUMMARY' || true
}
CASE="TC-G-2（AC-2·A 类形态成对双向：真构造 ⇒ 检出并指名；散文/注释提及 ⇒ 不误判）"
printf '\n===== %s：分类器 = 仓内 --forms-stdin；① 每形态正向 ② 每形态反向 ③ D-5 成对对照（过宽原判据自 FR_LOOSE 读出）④ 逐条回放（A 类清单每一条：原文⇒A、注释化⇒非A）=====\n' "${CASE}"
# ③ 的过宽侧改走**仓内** `--forms-loose`（两侧同源 ⇒ 单一真相源；原为 sed 抽常量 + 本地 grep）
FR_POS_EXPECT="A A A A B B"
FR_POS_GOT="$(fr_classes "${G2_POS}" | tr '\n' ' ' | LC_ALL=C sed 's/[[:space:]]*$//')"
FR_NEG_RAW="$(fr_classes "${G2_NEG}" | tr '\n' ' ' | LC_ALL=C sed 's/[[:space:]]*$//')"
FR_NEG_AB="$(fr_classes "${G2_NEG}" | LC_ALL=C grep -c '^[AB]$' || true)"
G2_LOOSE_RAW="$(bash "${FR_AUDIT}" --forms-loose <"${G2_NEG}" 2>/dev/null | LC_ALL=C grep -c '^A$' || true)"
G2_LOOSE_HITS="$(n57_nument "${G2_LOOSE_RAW:-}")"
printf '        · ① 每形态正向（6 行）⇒ [%s]（期望 [%s]）｜ ② 每形态反向（8 行）⇒ [%s]，判 A/B 的 %s 行（期望 0）｜ ③ D-5 成对对照：过宽原判据（仓内 --forms-loose）在同一反向集上判 A 的 %s 行（期望 ≥2）\n' \
  "${FR_POS_GOT}" "${FR_POS_EXPECT}" "${FR_NEG_RAW}" "${FR_NEG_AB}" "${G2_LOOSE_HITS}"
if [ "${FR_POS_GOT}" = "${FR_POS_EXPECT}" ] && [ "${FR_NEG_AB}" -eq 0 ] && [ "${G2_LOOSE_HITS}" -ge 2 ]; then
  ok "${CASE}：① 四个 A 形态与两个 B 形态**各就各位**（[${FR_POS_GOT}]，经**仓内**分类器判定）；② 仅**注释/散文**提及 ⇒ 0 误判（[${FR_NEG_RAW}]）；③ **D-5 成对对照成立且两侧同源** —— 仓内 「--forms-loose」（过宽原判据）判 A 的 ${G2_LOOSE_HITS} 行 vs 仓内 「--forms-stdin」（收紧版）0 行 ⇒ 收紧**必要且有效**"
else
  ko "${CASE} 失败 → ①[${FR_POS_GOT}] 期望[${FR_POS_EXPECT}] ｜ ②[${FR_NEG_RAW}]（判 A/B ${FR_NEG_AB} 行，期望 0）｜ ③过宽判据（仓内 --forms-loose）判 A=${G2_LOOSE_HITS}（期望 ≥2）｜ 夹具=${G2_T}"
fi

# ④ 逐条回放：仓内 A 类清单（唯一来源 = --forms）
FR_FACE_RC=0
FR_FACE_OUT="$(bash "${FR_AUDIT}" --forms 2>/dev/null)" || FR_FACE_RC=$?
FR_A_LIST="$(printf '%s\n' "${FR_FACE_OUT}" | LC_ALL=C grep -E ':A$' || true)"
FR_B_LIST="$(printf '%s\n' "${FR_FACE_OUT}" | LC_ALL=C grep -E ':B$' || true)"
FR_A_N="$(printf '%s\n' "${FR_A_LIST}" | LC_ALL=C grep -c . || true)"
FR_B_N="$(printf '%s\n' "${FR_B_LIST}" | LC_ALL=C grep -c . || true)"
FR_T1="${G2_T}/a-raw.txt"
FR_T2="${G2_T}/a-comment.txt"
: >"${FR_T1}"
: >"${FR_T2}"
while IFS= read -r fr_it; do
  [ -n "${fr_it}" ] || continue
  fr_rest="${fr_it%:*}"
  fr_ln="${fr_rest##*:}"
  fr_f="${fr_rest%:*}"
  fr_text="$(LC_ALL=C sed -n "${fr_ln}p" "${fr_f}")"
  printf '%s\n' "${fr_text}" >>"${FR_T1}"
  printf '# %s\n' "${fr_text}" >>"${FR_T2}"
done <<<"${FR_A_LIST}"
FR_REPLAY_A="$(fr_classes "${FR_T1}" | LC_ALL=C grep -c '^A$' || true)"
FR_REPLAY_AB="$(fr_classes "${FR_T2}" | LC_ALL=C grep -c '^[AB]$' || true)"
FR_A_SAMPLE="$(printf '%s\n' "${FR_A_LIST}" | head -n 3 | tr '\n' ' ' | LC_ALL=C sed 's/[[:space:]]*$//')"
printf '        · ④ A 类清单（--forms 产出）＝%s 条（样例：%s）｜ B 类＝%s 条 ｜ 逐条回放：原文判 A 的 %s/%s（期望全中）｜ 加井号前缀后判 A/B 的 %s 行（期望 0）\n' \
  "${FR_A_N}" "${FR_A_SAMPLE}" "${FR_B_N}" "${FR_REPLAY_A}" "${FR_A_N}" "${FR_REPLAY_AB}"
if [ "${FR_FACE_RC}" -eq 0 ] && [ "${FR_A_N}" -ge 1 ] && [ "${FR_REPLAY_A}" -eq "${FR_A_N}" ] && [ "${FR_REPLAY_AB}" -eq 0 ]; then
  ok "${CASE} ④ 逐条回放：A 类清单 **${FR_A_N} 条**（B 类 ${FR_B_N} 条）**全部**满足「原文 ⇒ A」（${FR_REPLAY_A}/${FR_A_N}）且「加井号前缀 ⇒ 非 A」（${FR_REPLAY_AB} 行，期望 0）⇒ **逐条**双向均成立（含收窄后的 D-5 形态：真实源码行不得被漏检、注释化后不得误判）"
else
  ko "${CASE} ④ 逐条回放失败 → --forms rc=${FR_FACE_RC} ｜ A=${FR_A_N}（期望 ≥1）｜ 原文判 A=${FR_REPLAY_A}（期望 =${FR_A_N}）｜ 注释化后判 A/B=${FR_REPLAY_AB}（期望 0）｜ 临时目录=${G2_T}"
fi
rm -rf "${G2_T}" 2>/dev/null || true
printf '用例：TC-G-2（Issue #69 AC-2 A 类形态成对双向：分类器=**仓内** --forms-stdin；① 每形态正向 6 行 ⇒ `A A A A B B` ② 每形态反向 8 行 ⇒ 0 判 A/B ③ D-5 成对对照（过宽原判据 ≥2 行 vs 收紧版 0 行）④ **逐条回放**：仓内 A 类清单每一条 原文⇒A、加 `# ` 前缀⇒非 A）\n'

# ★开源检出守卫（open-source guard）
if [ "${INTERNAL_DOCS_PRESENT}" -eq 0 ]; then
  na "TC-G-1（审计表 N 一致性：docs/agents/gate-judgment-audit.md）" "内部流程文档缺席（docs/agents/** 不随开源仓库分发）→ 判据不适用"
else
# ════════════════ TC-G-1：Issue #69 AC-1「N 一致性 + 四项证据齐 + 限定子空间」════════════════
# ★把「N/面漂移必须回写」从**人工纪律**变成**机器断言**：审计表记载值 == 脚本实测值。
#   （此前 N 已漂移 5 次—1066→1177→1201→1210→1251—全靠人记得回写；本组使它一次忘记即红。）
# ★S6 验收缺陷 B 修法：断言范围由「仅合计」**扩展为逐族逐项**——
#   §3 逐族 F1–F9、§4① 旧面/定稿面/差、§4② 合计+N、§4③ 文件数+合计，全部逐项比对。
# ★S6 验收缺陷 A 修法：**把 `--classify`（裁定「丙」限定子空间 ③⑤）接入机器守卫**——
#   它此前不在任何门禁/复现清单内 ⇒ 静默腐烂至 rc=1 而无人知。
G1_AUD="${ROOT_DIR}/scripts/gate-judgment-audit.sh"
G1_DOC="${ROOT_DIR}/docs/agents/gate-judgment-audit.md"
G1_T="$(mktemp -d "${TMPDIR:-/tmp}/soxbot-g1.XXXXXX")"
CASE="TC-G-1（AC-1：审计表 N/文件数/族合计/**逐族 F1–F9**/§4① 三项 == 脚本实测；四项证据 ①②③④ 齐；**--classify 子空间 rc=0**）"
printf '\n===== %s =====\n' "${CASE}"
g1_out="$(bash "${G1_AUD}" 2>&1)"
g1_n_live="$(printf '%s\n' "${g1_out}" | LC_ALL=C sed -n 's/^并集 N（sort -u 去重计数）=[[:space:]]*\([0-9][0-9]*\).*/\1/p' | head -n 1)"
g1_f_live="$(printf '%s\n' "${g1_out}" | LC_ALL=C sed -n 's/^文件数 = *\([0-9][0-9]*\)；.*/\1/p' | head -n 1)"
g1_s_live="$(printf '%s\n' "${g1_out}" | LC_ALL=C sed -n 's/^F[1-9] = *\([0-9][0-9]*\).*/\1/p' | LC_ALL=C awk '{s += $1} END {print s + 0}')"
g1_fams_live="$(printf '%s\n' "${g1_out}" | LC_ALL=C sed -n 's/^\(F[1-9]\) = *\([0-9][0-9]*\).*/\1=\2/p' | tr '\n' ' ' | LC_ALL=C sed 's/[[:space:]]*$//')"
g1_face_live="$(printf '%s\n' "${g1_out}" | LC_ALL=C sed -n 's/^旧面（§13 七族候选）行数 *= *\([0-9][0-9]*\).*/\1/p' | head -n 1) $(printf '%s\n' "${g1_out}" | LC_ALL=C sed -n 's/^定稿面（F1–F9）行数 *= *\([0-9][0-9]*\).*/\1/p' | head -n 1) $(printf '%s\n' "${g1_out}" | LC_ALL=C sed -n 's/^旧面 ∖ 定稿面（comm -23）= *\([0-9][0-9]*\).*/\1/p' | head -n 1)"
g1_n_doc="$(LC_ALL=C sed -n 's/.*并集 N = \([0-9][0-9]*\).*/\1/p' "${G1_DOC}" | head -n 1)"
g1_f_doc="$(LC_ALL=C sed -n 's/.*文件 \([0-9][0-9]*\) 个.*/\1/p' "${G1_DOC}" | head -n 1)"
g1_s_doc="$(LC_ALL=C sed -n 's/.*族计数合计 \*\*\([0-9][0-9]*\)\*\*.*/\1/p' "${G1_DOC}" | head -n 1)"
g1_fams_doc="$(LC_ALL=C awk -F'|' '/^[|] \*\*F[1-9]\*\*/ {for (i = NF; i >= 1; i--) if ($i ~ /^ *\*\*[0-9][0-9]*\*\* *$/) {v = $i; gsub(/[^0-9]/, "", v); printf "F%s=%s ", substr($2, 5, 1), v; break}}' "${G1_DOC}" | LC_ALL=C sed 's/[[:space:]]*$//')"
g1_face_doc="$(LC_ALL=C sed -n 's/.*旧面 \*\*\([0-9][0-9]*\)\*\* ／ 定稿面 \*\*\([0-9][0-9]*\)\*\* ／ \*\*差 = \([0-9][0-9]*\)\*\*.*/\1 \2 \3/p' "${G1_DOC}" | head -n 1)"
g1_ev1="$(printf '%s\n' "${g1_out}" | LC_ALL=C grep -c '① 超集自证' || true)"
g1_ev2="$(printf '%s\n' "${g1_out}" | LC_ALL=C grep -c '② 族计数' || true)"
g1_ev3="$(printf '%s\n' "${g1_out}" | LC_ALL=C grep -c '③ 每文件命中数' || true)"
bash "${G1_AUD}" --canary >/dev/null 2>&1
g1_ev4_rc=$?
g1_cls_out="$(bash "${G1_AUD}" --classify 2>&1)"
g1_cls_rc=$?
g1_cls_u="$(printf '%s\n' "${g1_cls_out}" | LC_ALL=C sed -n 's/^ASSERT-5 未归类=\([0-9][0-9]*\)（须 0）$/\1/p' | head -n 1)"
g1_cls_c="$(printf '%s\n' "${g1_cls_out}" | LC_ALL=C sed -n 's/^ASSERT-3 C违规=\([0-9][0-9]*\)（须 0）$/\1/p' | head -n 1)"
# ★S7 Finding #1 加固：K6 **覆盖项集合**必须与审计表 §4.1 登记集合**逐项相等**
#   （否则「往 K6 加一条即把 C-VIOLATION 洗成规格」是一条**无机器问责的单向通道**）
g1_ovr_s_list="$(bash "${G1_AUD}" --classify-override 2>/dev/null | LC_ALL=C grep -v '^JUDGMENT ' | LC_ALL=C grep . | LC_ALL=C sort -u)"
g1_ovr_d_list="$(LC_ALL=C sed -n 's/^| `\([^`]*\)` | .*$/\1/p' "${G1_DOC}" | LC_ALL=C grep -E '^-?[a-z-]+\.sh:' | LC_ALL=C sort -u)"
g1_ovr_n="$(printf '%s\n' "${g1_ovr_s_list}" | LC_ALL=C grep -c . || true)"
g1_ovr_dn="$(printf '%s\n' "${g1_ovr_d_list}" | LC_ALL=C grep -c . || true)"
g1_ovr_script="$(printf '%s\n' "${g1_ovr_s_list}" | tr '\n' ' ' | LC_ALL=C sed 's/[[:space:]]*$//')"
g1_ovr_doc="$(printf '%s\n' "${g1_ovr_d_list}" | tr '\n' ' ' | LC_ALL=C sed 's/[[:space:]]*$//')"
# 非恒真控制：抽取器对**合成文档行**必须读出 999/888/777 + 逐族 F1=111 + §4① 222/333/4
g1_probe="${G1_T}/doc-probe.md"
printf '| 现测规模 | **文件 999 个**｜族计数合计 **888**｜**并集 N = 777**（重叠 46 行） |\n| **F1** | x | y | **111** |\n| **①** | z | 旧面 **222** ／ 定稿面 **333** ／ **差 = 4** ✅ |\n' >"${g1_probe}"
g1_p_n="$(LC_ALL=C sed -n 's/.*并集 N = \([0-9][0-9]*\).*/\1/p' "${g1_probe}")"
g1_p_f="$(LC_ALL=C sed -n 's/.*文件 \([0-9][0-9]*\) 个.*/\1/p' "${g1_probe}")"
g1_p_s="$(LC_ALL=C sed -n 's/.*族计数合计 \*\*\([0-9][0-9]*\)\*\*.*/\1/p' "${g1_probe}")"
g1_p_fams="$(LC_ALL=C awk -F'|' '/^[|] \*\*F[1-9]\*\*/ {for (i = NF; i >= 1; i--) if ($i ~ /^ *\*\*[0-9][0-9]*\*\* *$/) {v = $i; gsub(/[^0-9]/, "", v); printf "F%s=%s ", substr($2, 5, 1), v; break}}' "${g1_probe}" | LC_ALL=C sed 's/[[:space:]]*$//')"
g1_p_face="$(LC_ALL=C sed -n 's/.*旧面 \*\*\([0-9][0-9]*\)\*\* ／ 定稿面 \*\*\([0-9][0-9]*\)\*\* ／ \*\*差 = \([0-9][0-9]*\)\*\*.*/\1 \2 \3/p' "${g1_probe}" | head -n 1)"
printf '        · 审计表记载 N=%s 文件=%s 合计=%s ｜ 脚本实测 N=%s 文件=%s 合计=%s ｜ 逐族 表[%s] vs 实测[%s] ｜ §4① 表[%s] vs 实测[%s]\n' \
  "${g1_n_doc}" "${g1_f_doc}" "${g1_s_doc}" "${g1_n_live}" "${g1_f_live}" "${g1_s_live}" "${g1_fams_doc}" "${g1_fams_live}" "${g1_face_doc}" "${g1_face_live}"
printf '        · 证据①②③ 各 %s/%s/%s 条 ｜ 证据④ --canary rc=%s ｜ **--classify** rc=%s（未归类=%s C违规=%s，须 0）｜ ★**K6 覆盖项 %s 条** 脚本[%s] vs 表§4.1[%s] ｜ 抽取器合成对照 %s/%s/%s/逐族%s/§4①%s\n' \
  "${g1_ev1}" "${g1_ev2}" "${g1_ev3}" "${g1_ev4_rc}" "${g1_cls_rc}" "${g1_cls_u}" "${g1_cls_c}" "${g1_ovr_n}" "${g1_ovr_script}" "${g1_ovr_doc}" "${g1_p_n}" "${g1_p_f}" "${g1_p_s}" "${g1_p_fams}" "${g1_p_face}"
if [ -n "${g1_n_doc}" ] && [ -n "${g1_n_live}" ] && [ "${g1_n_doc}" = "${g1_n_live}" ] &&
  [ -n "${g1_f_doc}" ] && [ -n "${g1_f_live}" ] && [ "${g1_f_doc}" = "${g1_f_live}" ] &&
  [ -n "${g1_s_doc}" ] && [ -n "${g1_s_live}" ] && [ "${g1_s_doc}" = "${g1_s_live}" ] &&
  [ -n "${g1_fams_doc}" ] && [ "${g1_fams_doc}" = "${g1_fams_live}" ] &&
  [ -n "${g1_face_doc}" ] && [ "${g1_face_doc}" = "${g1_face_live}" ] &&
  [ "${g1_ev1}" -ge 1 ] && [ "${g1_ev2}" -ge 1 ] && [ "${g1_ev3}" -ge 1 ] && [ "${g1_ev4_rc}" -eq 0 ] &&
  [ "${g1_cls_rc}" -eq 0 ] && [ "${g1_cls_u}" = "0" ] && [ "${g1_cls_c}" = "0" ] &&
  [ "${g1_ovr_n}" -ge 1 ] && [ "${g1_ovr_n}" = "${g1_ovr_dn}" ] &&
  [ -n "${g1_ovr_script}" ] && [ "${g1_ovr_script}" = "${g1_ovr_doc}" ] &&
  [ "${g1_p_n}" = "777" ] && [ "${g1_p_f}" = "999" ] && [ "${g1_p_s}" = "888" ] &&
  [ "${g1_p_fams}" = "F1=111" ] && [ "${g1_p_face}" = "222 333 4" ]; then
  ok "${CASE}：**审计表与脚本逐项同源** —— N=${g1_n_doc}、文件数 ${g1_f_doc}、族计数合计 ${g1_s_doc}、**逐族 [${g1_fams_doc}]**、§4① [${g1_face_doc}] **全部一致**；四项证据齐（①②③ 均在输出、④ --canary rc=0）；★**「--classify」限定子空间（裁定丙 ③⑤）rc=0**（未归类=${g1_cls_u}、C违规=${g1_cls_c}）且**已接入本断言 ⇒ 再不会静默腐烂**；★**K6 覆盖项集合与审计表 §4.1 逐项相等**（${g1_ovr_n} 条）⇒ 「登记覆盖启发式」这条**单向通道已被机器问责**（新增覆盖而未登记即红）；抽取器合成对照 777/999/888/F1=111/222 333 4 通过 ⇒ 比较**非恒真**"
else
  ko "${CASE} 失败 → 表 N=${g1_n_doc} vs 实测 ${g1_n_live} ｜ 表 文件=${g1_f_doc} vs ${g1_f_live} ｜ 表 合计=${g1_s_doc} vs ${g1_s_live} ｜ 逐族 表[${g1_fams_doc}] vs 实测[${g1_fams_live}] ｜ §4① 表[${g1_face_doc}] vs 实测[${g1_face_live}] ｜ 证据 ①②③=${g1_ev1}/${g1_ev2}/${g1_ev3} ④rc=${g1_ev4_rc} ｜ --classify rc=${g1_cls_rc} 未归类=${g1_cls_u} C违规=${g1_cls_c} ｜ K6 覆盖项 脚本[${g1_ovr_script}] vs 表[${g1_ovr_doc}] ｜ 抽取器对照=${g1_p_n}/${g1_p_f}/${g1_p_s}/${g1_p_fams}/${g1_p_face}"
fi
rm -rf "${G1_T}" 2>/dev/null || true
printf '用例：TC-G-1（Issue #69 AC-1 逐项一致性：审计表 N/文件数/族合计/§3 逐族 F1–F9/§4① 旧面·定稿面·差 == 脚本实测（★漂移未回写即红）；四项证据 ①②③④ 齐；**--classify 限定子空间 rc=0 且已接入守卫**；抽取器合成对照非恒真）\n'
fi  # ★开源检出守卫 结束

# ════════════════ TC-G-11：Issue #69 AC-1 证据④「金丝雀反向探针」+ D1/D2/D3 潜在漏面 ════════════
# D1/D2/D3 = §4.6/§5.6 登记的**潜在漏面**（F5 行首 `test`、F8 `(( ))`、F9 `until`）：
#   三者必须由金丝雀**以行首形态**命中（行首是 D1 的原始失效条件：`^` 分支曾要求 `test` 前有空白）。
CASE="TC-G-11（AC-1 证据④：金丝雀 17/17 + 面外 0 + D1/D2/D3 以**行首**形态命中）"
printf '\n===== %s =====\n' "${CASE}"
g11_out="$(bash "${ROOT_DIR}/scripts/gate-judgment-audit.sh" --canary 2>&1)"
g11_rc=$?
g11_concl="$(printf '%s\n' "${g11_out}" | LC_ALL=C grep -oE '命中 [0-9]+/[0-9]+；面外命中 [0-9]+' | head -n 1)"
g11_hit="$(printf '%s\n' "${g11_out}" | LC_ALL=C grep -c '^PASS  行' || true)"
g11_fail="$(printf '%s\n' "${g11_out}" | LC_ALL=C grep -c '^FAIL' || true)"
g11_d1="$(printf '%s\n' "${g11_out}" | LC_ALL=C grep -c '^PASS  行4   test' || true)"
g11_d2="$(printf '%s\n' "${g11_out}" | LC_ALL=C grep -c '^PASS  行16  (( ))' || true)"
g11_d3="$(printf '%s\n' "${g11_out}" | LC_ALL=C grep -c '^PASS  行17  until' || true)"
g11_s1="$(LC_ALL=C grep -cE '^test -f "\$path"$' "${ROOT_DIR}/scripts/gate-judgment-audit.sh" || true)"
g11_s2="$(LC_ALL=C grep -cE '^\(\( n > 0 \)\)$' "${ROOT_DIR}/scripts/gate-judgment-audit.sh" || true)"
g11_s3="$(LC_ALL=C grep -cE '^until read -r line; do :; done$' "${ROOT_DIR}/scripts/gate-judgment-audit.sh" || true)"
printf '        · 金丝雀 rc=%s ｜ 结论「%s」｜ PASS 行 %s 条 / FAIL %s 条 ｜ D1（行首 test）PASS=%s 夹具行首=%s ｜ D2（(( ))）PASS=%s 夹具行首=%s ｜ D3（until）PASS=%s 夹具行首=%s\n' \
  "${g11_rc}" "${g11_concl}" "${g11_hit}" "${g11_fail}" "${g11_d1}" "${g11_s1}" "${g11_d2}" "${g11_s2}" "${g11_d3}" "${g11_s3}"
if [ "${g11_rc}" -eq 0 ] && [ "${g11_concl}" = "命中 17/17；面外命中 0" ] && [ "${g11_hit}" -eq 17 ] && [ "${g11_fail}" -eq 0 ] &&
  [ "${g11_d1}" -eq 1 ] && [ "${g11_d2}" -eq 1 ] && [ "${g11_d3}" -eq 1 ] &&
  [ "${g11_s1}" -eq 1 ] && [ "${g11_s2}" -eq 1 ] && [ "${g11_s3}" -eq 1 ]; then
  ok "${CASE}：金丝雀**双向**成立（17/17 命中、面外动作 **0** 命中、rc=0）⇒ 探针既有正向检出又有反向排除；★D1/D2/D3 三个**潜在漏面**由**行首形态**夹具命中（PASS 行4/16/17 且夹具源行确在行首）⇒ 登记的空边界已转为**可复跑的反向探针**"
else
  ko "${CASE} 失败 → rc=${g11_rc} 结论「${g11_concl}」PASS=${g11_hit} FAIL=${g11_fail} ｜ D1 PASS=${g11_d1}/夹具=${g11_s1} ｜ D2 PASS=${g11_d2}/夹具=${g11_s2} ｜ D3 PASS=${g11_d3}/夹具=${g11_s3}"
fi
printf '用例：TC-G-11（Issue #69 AC-1 证据④ 金丝雀反向探针：17/17 命中 + 面外 0（双向）；D1 行首 test / D2 (( )) / D3 until 三个潜在漏面以行首形态命中）\n'

# ★开源检出守卫（open-source guard）
if [ "${INTERNAL_DOCS_PRESENT}" -eq 0 ]; then
  na "TC-G-3（C 类计数派生性：docs/agents/**）" "内部流程文档缺席（docs/agents/** 不随开源仓库分发）→ 判据不适用"
else
# ════════════════ TC-G-3：Issue #69 AC-3「C 类仓库依赖计数为派生值」════════════════
CASE="TC-G-3（AC-3：C 类计数**派生**自活的扫描面——无硬编码、增删对象即随动）"
printf '\n===== %s =====\n' "${CASE}"
G3_SH="${ROOT_DIR}/scripts/check-no-global-writes.sh"
g3_out="$(bash "${G3_SH}" 2>&1)"
g3_rc=$?
g3_line="$(printf '%s\n' "${g3_out}" | LC_ALL=C grep '^NO-GLOBAL-WRITES SUMMARY ' | tail -n 1)"
g3_viol="$(printf '%s\n' "${g3_line}" | LC_ALL=C sed -n 's/.*violations=\([0-9][0-9]*\) .*/\1/p')"
g3_checked="$(printf '%s\n' "${g3_line}" | LC_ALL=C sed -n 's/.*checked=\([0-9][0-9]*\) .*/\1/p')"
g3_files="$(LC_ALL=C find "${ROOT_DIR}/scripts" -type f -name '*.sh' 2>/dev/null | LC_ALL=C wc -l | tr -d ' ')"
g3_expect=$((g3_files - 1))
g3_init="$(LC_ALL=C grep -c '^CHECKED=0$' "${G3_SH}" || true)"
g3_step="$(LC_ALL=C grep -c 'CHECKED=\$((CHECKED + 1))' "${G3_SH}" || true)"
g3_hard="$(LC_ALL=C grep -c '^CHECKED=[0-9][0-9]*$' "${G3_SH}" || true)"
g3_face="$(LC_ALL=C grep -c 'find "\${SCAN_DIR}" -type f -name .\*\.sh.' "${G3_SH}" || true)"
printf '        · 实测 violations=%s checked=%s rc=%s ｜ 派生期望 = 活的扫描面 %s 个 *.sh − 1（自身排除）= %s ｜ CHECKED 初值赋值 %s 处、累加 %s 处、硬编码常量赋值 %s 处（期望 1/1/1：唯一常量是初值 0）｜ 扫描面为活 find：%s\n' \
  "${g3_viol}" "${g3_checked}" "${g3_rc}" "${g3_files}" "${g3_expect}" "${g3_init}" "${g3_step}" "${g3_hard}" "${g3_face}"
if [ "${g3_rc}" -eq 0 ] && [ "${g3_viol}" = "0" ] && [ -n "${g3_checked}" ] && [ "${g3_checked}" = "${g3_expect}" ] &&
  [ "${g3_files}" -ge 2 ] && [ "${g3_init}" -eq 1 ] && [ "${g3_step}" -eq 1 ] && [ "${g3_hard}" -eq 1 ] && [ "${g3_face}" -eq 1 ]; then
  ok "${CASE}：\`checked=${g3_checked}\` **逐字等于**活的派生期望（扫描面 ${g3_files} 个 \`*.sh\` − 1 自身排除）⇒ **增删脚本即随动、无字面量数值比较**；\`CHECKED\` 仅有初值常量赋值 1 处（\`=0\`）＋ 循环累加 1 处 ⇒ **无硬编码计数**；扫描面为**活 find**（非写死清单）⇒ 非恒真"
else
  ko "${CASE} 失败 → rc=${g3_rc} violations=${g3_viol} checked=${g3_checked}（期望 ${g3_expect}）｜ 初值=${g3_init} 累加=${g3_step} 硬编码=${g3_hard}（期望 1/1/1）｜ 活 find=${g3_face}"
fi
printf '用例：TC-G-3（Issue #69 AC-3 C 类计数派生性：checked == 活的扫描面文件数−1（无硬编码、增删随动）+ CHECKED 仅初值常量/累加各 1 处 + 扫描面为活 find）\n'
fi  # ★开源检出守卫 结束

# ════════════════ TC-G-8：Issue #69 AC-6「覆盖率扫描面 ⊆ 跟踪源码」════════════════
CASE="TC-G-8（AC-6：扫描面 ⊆ git 跟踪源码 + 排除清单不误伤真实文件）"
printf '\n===== %s =====\n' "${CASE}"
G8_GATE="${ROOT_DIR}/scripts/gate.sh"
G8_IGN="${ROOT_DIR}/scripts/coverage-ignore.txt"
g8_face="$(LC_ALL=C grep -c "ls-files 'crates/\*/src/\*.rs'" "${G8_GATE}" || true)"
g8_comm="$(LC_ALL=C grep -c 'comm -23' "${G8_GATE}" || true)"
g8_pb="$(LC_ALL=C grep -c 'pb\\.rs' "${G8_IGN}" || true)"
g8_n="$(git -C "${ROOT_DIR}" ls-files 'crates/*/src/*.rs' | LC_ALL=C wc -l | tr -d ' ')"
g8_out="$(git -C "${ROOT_DIR}" ls-files 'crates/*/src/*.rs' | LC_ALL=C grep -cE '(/target/|^crates/[^/]+/tests/|\.pb\.rs$)' || true)"
g8_pat="$(LC_ALL=C grep -m 1 'pb' "${G8_IGN}")"
g8_hit_pb="$(printf '%s\n' 'crates/core/src/x.pb.rs' | LC_ALL=C grep -cE "${g8_pat}" || true)"
g8_hit_ok="$(printf '%s\n' 'crates/core/src/x.rs' | LC_ALL=C grep -cE "${g8_pat}" || true)"
printf '        · 扫描面字面量（ls-files crates/*/src/*.rs）%s 处 ｜ comm -23 %s 处 ｜ 排除清单含 pb 模式 %s 处 ｜ 实测跟踪源码 %s 个：其中落在 /target/ 或 crates/*/tests/ 或 *.pb.rs 的 **%s 个**（期望 0）｜ 排除模式判别力：x.pb.rs 命中 %s（期望 1）/ x.rs 命中 %s（期望 0）\n' \
  "${g8_face}" "${g8_comm}" "${g8_pb}" "${g8_n}" "${g8_out}" "${g8_hit_pb}" "${g8_hit_ok}"
if [ "${g8_face}" -ge 1 ] && [ "${g8_comm}" -ge 1 ] && [ "${g8_pb}" -ge 1 ] && [ "${g8_n}" -ge 1 ] && [ "${g8_out}" -eq 0 ] &&
  [ "${g8_hit_pb}" -eq 1 ] && [ "${g8_hit_ok}" -eq 0 ]; then
  ok "${CASE}：扫描面字面量 + \`comm -23\` 子集判定均在位；实测 **${g8_n} 个**跟踪 \`crates/*/src/*.rs\` **无一**落在 \`/target/\`、\`crates/*/tests/\`、\`*.pb.rs\`（0 个）⇒ 子集关系在**活的仓库**上成立；排除模式对合成路径**有判别力**（\`x.pb.rs\` 命中 / \`x.rs\` 不命中）⇒ 非恒真（★**活覆盖率报告**的 \`14 ⊆ 14\` 证据见 §5.10：需 \`cargo llvm-cov\`，本组只断言可静态复现的不变量）"
else
  ko "${CASE} 失败 → 扫描面字面量=${g8_face} comm=${g8_comm} pb=${g8_pb} ｜ 跟踪源码=${g8_n} 越界=${g8_out}（期望 0）｜ 排除模式判别力 pb=${g8_hit_pb}（期望 1）/ rs=${g8_hit_ok}（期望 0）"
fi
printf '用例：TC-G-8（Issue #69 AC-6 覆盖率扫描面：gate.sh 含 git 跟踪扫描面字面量与 comm -23 子集判定；实测跟踪 crates/*/src/*.rs 无一落在 /target/、crates/*/tests/、*.pb.rs；排除模式对合成路径有判别力）\n'

# ════════════════ TC-G-9：Issue #69 AC-7「门禁常量未改」════════════════
# ★锚更新纪律（Issue #87 TW-1 T2 / AC-4）：期望值与白名单是**独立硬锚**（不从 gate.sh 动态派生，
#   否则退化为 gate.sh 自检复读、掏空「门禁集合未改」检出力）；**改门禁集合的提交必须同提交更新
#   此锚与判据表**（#84 加 mapping 漏同步正是本用例要防的事在自身重演）。
CASE="TC-G-9（AC-7：EXPECTED_GATE_COUNT 与 GATES_ALL 自洽、门禁集合未改、每条均有判据）"
printf '\n===== %s =====\n' "${CASE}"
G9_GATE="${ROOT_DIR}/scripts/gate.sh"
g9_decl="$(LC_ALL=C sed -n 's/^EXPECTED_GATE_COUNT=\([0-9][0-9]*\).*/\1/p' "${G9_GATE}" | head -n 1)"
g9_all="$(LC_ALL=C sed -n 's/^GATES_ALL="\(.*\)"$/\1/p' "${G9_GATE}" | head -n 1)"
g9_n="$(printf '%s\n' "${g9_all}" | LC_ALL=C wc -w | tr -d ' ')"
g9_set="$(printf '%s\n' "${g9_all}" | LC_ALL=C tr ' ' '\n' | LC_ALL=C sort | LC_ALL=C tr '\n' ' ' | LC_ALL=C sed 's/[[:space:]]*$//')"
g9_crit_missing=0
for g9_g in ${g9_all}; do
  LC_ALL=C grep -qE "^  ${g9_g}\)" "${G9_GATE}" || g9_crit_missing=$((g9_crit_missing + 1))
done
# ★真对照（替换原「10 词字符串数出 10」的弱自证）：GATES_ALL 与 gate_criteria 分支数
#   是**两个独立来源**，若新增门禁而漏登记判据分支 ⇒ 二者不等 ⇒ 转红。
g9_branches="$(LC_ALL=C grep -cE "^  [a-z0-9-]+\)" "${G9_GATE}" || true)"
g9_p="$([ "${g9_branches}" -eq "${g9_n}" ] && printf 'independent' || printf 'mismatch')" 
printf '        · 声明 EXPECTED_GATE_COUNT=%s ｜ GATES_ALL 实际 %s 个 ｜ 集合=[%s] ｜ 缺判据分支的门禁 %s 个（期望 0）｜ ★独立来源对照：gate_criteria 分支数 %s vs GATES_ALL 词数 %s ⇒ %s（期望 independent）\n' \
  "${g9_decl}" "${g9_n}" "${g9_set}" "${g9_crit_missing}" "${g9_branches}" "${g9_n}" "${g9_p}"
if [ "${g9_decl}" = "11" ] && [ "${g9_n}" = "${g9_decl}" ] &&
  [ "${g9_set}" = "ci-check conformance coverage e2e i18n locale-robust mapping perf smoke standard unit" ] &&
  [ "${g9_crit_missing}" -eq 0 ] && [ "${g9_branches}" -eq "${g9_n}" ] && [ "${g9_p}" = "independent" ]; then
  ok "${CASE}：\`EXPECTED_GATE_COUNT=${g9_decl}\` **未改**且与 \`GATES_ALL\` 实际词数 **自洽**（${g9_n} 个）；门禁集合与登记一致（unit/coverage/conformance/smoke/perf/e2e/ci-check/standard/locale-robust/mapping/i18n）；**每个门禁都有 \`gate_criteria\` 分支**（缺 0 个）⇒ 新增/删除/改名门禁而忘记同步常量**必被抓住**；★**独立来源对照成立**：gate_criteria 分支数 == GATES_ALL 词数（两个独立来源互证 ⇒ 新增门禁而未登记判据即红，非弱自证）（★活三元组 \`6/0/3\` 与 NI 集合的实测证据见 §5.10 + 每次 \`gate.sh all\` 运行的 \`GATE SUMMARY\`）"
else
  ko "${CASE} 失败 → 声明=${g9_decl}（期望 11）实际=${g9_n} 集合=[${g9_set}] 缺判据=${g9_crit_missing}（期望 0）计数器对照=${g9_p}（期望 independent）"
fi
printf '用例：TC-G-9（Issue #69 AC-7 门禁常量未改：EXPECTED_GATE_COUNT=11 与 GATES_ALL 词数自洽 + 门禁集合未改（含 #84 mapping + 0.9.0 评审后纳入 i18n）+ 每门禁均有 gate_criteria 分支 + 计数器判别力对照）\n'

# ---------------------------------------------- TC-G-4b（TG-4b）：覆盖率判据负例解耦
# 判据 = coverage_enforce_thresholds()（Issue #69 TG-4a 新增）。本组以**受控 JSON** 驱动判据，
# 不进 llvm-cov（不重插桩）⇒ 可确定性复现；每类**必配反向对照**以证明判据有鉴别力（非恒真）。
CASE="TC-G-4b"
printf '\n===== %s：覆盖率判据（区域阈值 / nightly 分支阈值 / 缺仪器 fail-closed / 扫描面断言）负例解耦（#181 主判据改区域） =====\n' "$CASE"
reset_worktree
g4b_rg="$(sed -n 's/^COV_REGION_THRESHOLD=\([0-9.]*\).*/\1/p' "$WT/scripts/gate.sh" | head -1)"
g4b_br="$(sed -n 's/^COV_BRANCH_THRESHOLD=\([0-9.]*\).*/\1/p' "$WT/scripts/gate.sh" | head -1)"
g4b_fn="${TMP_BASE}/covfn.sh"
sed -n '/^coverage_enforce_thresholds() {/,/^}/p' "$WT/scripts/gate.sh" >"$g4b_fn"
printf '        常量（取自 gate.sh 真源）区域=%s 分支=%s ｜ 判据函数行数=%s\n' "${g4b_rg:-未取到}" "${g4b_br:-未取到}" "$(wc -l <"$g4b_fn" | tr -d '[:space:]')"
assert_eq "94" "$g4b_rg" "区域阈值常量 = 94（#181 设计值：fmt 后新基线 94.54%，余量 0.54pp）"
assert_eq "90" "$g4b_br" "分支阈值常量 = 90（#69 TG-4a 设计值）"
# 常量被引用的证据：文档文本必须**引用常量**（而非复制数字），避免判定与文档脱钩
if grep -q '\$COV_REGION_THRESHOLD' "$WT/scripts/gate.sh" && grep -q '\$COV_BRANCH_THRESHOLD' "$WT/scripts/gate.sh"; then
  ok "$CASE 判据文本引用阈值常量（\$COV_REGION_THRESHOLD / \$COV_BRANCH_THRESHOLD ⇒ 文档与判定同源）"
else
  ko "$CASE 判据文本未引用阈值常量（文档与判定可能脱钩）"
fi
if grep -q "COV_LINE_THRESHOLD" "$WT/scripts/gate.sh"; then
  ko "$CASE 残留旧行阈值常量 COV_LINE_THRESHOLD（#181 已移除，存在 ⇒ 判据面双源漂移）"
else
  ok "$CASE 旧行阈值常量已移除（行覆盖降级为证据，无残留判据面）"
fi
if grep -q "区域覆盖 ≥${g4b_rg}%" "$WT/scripts/gate.sh"; then
  ok "$CASE --help 判据文本含真实常量值（区域覆盖 ≥${g4b_rg}%）；常量变更而未改文档可被抓出"
else
  ko "$CASE --help 判据文本与常量不一致（未含 区域覆盖 ≥${g4b_rg}%）"
fi

g4b_json() { # $1=区域%（none=省略 regions 键） $2=分支% $3=分支count $4=ghost|空
  local extra="" rg="\"regions\":{\"count\":1000,\"covered\":940,\"percent\":$1},"
  [ "$1" = "none" ] && rg=""
  [ "$4" = "ghost" ] && extra=',{"filename":"'"$WT"'/crates/ghost/src/phantom.rs","summary":{}}'
  printf '{"data":[{"files":[{"filename":"%s/crates/cli/src/lib.rs","summary":{}}%s],"totals":{"%s\"lines\":{\"count\":100,\"covered\":90,\"percent\":99.9},\"branches\":{\"count\":%s,\"percent\":%s}}}]}' \
    "$WT" "$extra" "$rg" "$3" "$2"
}
g4b_run() { # $1=区域% $2=分支% $3=bcount $4=extra $5=nightly|stable $6=cargo_ok|empty
  local nl=""
  [ "$5" = "nightly" ] && nl="1"
  bash -c '
    ROOT_DIR="$1"; COV_REGION_THRESHOLD="$2"; COV_BRANCH_THRESHOLD="$3"; NL="$4"; JSON="$5"; FN="$6"; MODE="$7"
    rustc() { if [ -n "$NL" ]; then printf "rustc 1.99.0-nightly\n"; else printf "rustc 1.85.0\n"; fi; }
    cargo() { if [ "$MODE" = "empty" ]; then return 1; fi; printf "%s" "$JSON"; }
    . "$FN"
    coverage_enforce_thresholds; printf "RC=%s\n" "$?"
  ' _ "$WT" "$g4b_rg" "$g4b_br" "$nl" "$(g4b_json "$1" "$2" "$3" "$4")" "$g4b_fn" "$6" 2>&1
}
g4b_rc() { printf '%s\n' "$1" | sed -n 's/^RC=//p' | tail -1; }

# (i) 区域阈值：低于下限 ⇒ FAIL；恰等于下限 ⇒ PASS（成对 ⇒ 边界有鉴别力）
o="$(g4b_run 93.9 0 0 '' stable ok)"
if [ "$(g4b_rc "$o")" = "1" ] && printf '%s' "$o" | grep -q '区域覆盖 93.90% < 下限 94%'; then
  ok "$CASE (i) 区域覆盖 93.90% < 下限 94% ⇒ rc=1 且打印比较式"
else
  ko "$CASE (i) 区域覆盖低于下限未 FAIL（rc=$(g4b_rc "$o")）"
fi
o="$(g4b_run 94.0 0 0 '' stable ok)"
if [ "$(g4b_rc "$o")" = "0" ]; then
  ok "$CASE (i) 反向对照：区域覆盖 94.00% = 下限 ⇒ rc=0（阈值判定非恒真）"
else
  ko "$CASE (i) 区域覆盖等于下限却 FAIL（rc=$(g4b_rc "$o")）"
fi
# (i-b) 行覆盖降级为证据：区域达标、行数值缺失 ⇒ rc=0（证据面缺失不阻断；#181）
o="$(g4b_run none 0 0 '' stable ok)"
if [ "$(g4b_rc "$o")" = "1" ] && printf '%s' "$o" | grep -q 'fail-closed.*区域覆盖数值不可解析'; then
  ok "$CASE (i-b) 缺 regions 键 ⇒ 主判据 fail-closed rc=1（不因缺数据而通过）"
else
  ko "$CASE (i-b) 缺 regions 键未 fail-closed（rc=$(g4b_rc "$o")）"
fi
# (ii) nightly 分支阈值：低于下限 ⇒ FAIL；等于 ⇒ PASS；无分支仪器 ⇒ fail-closed
o="$(g4b_run 99.0 89.9 10 '' nightly ok)"
if [ "$(g4b_rc "$o")" = "1" ] && printf '%s' "$o" | grep -q '分支覆盖 89.90% < 下限 90%'; then
  ok "$CASE (ii) nightly：分支 89.90% < 90% ⇒ rc=1 且打印比较式"
else
  ko "$CASE (ii) nightly 分支低于下限未 FAIL（rc=$(g4b_rc "$o")）"
fi
o="$(g4b_run 99.0 90.0 10 '' nightly ok)"
if [ "$(g4b_rc "$o")" = "0" ]; then
  ok "$CASE (ii) 反向对照：nightly 分支 90.00% = 下限 ⇒ rc=0"
else
  ko "$CASE (ii) nightly 分支等于下限却 FAIL（rc=$(g4b_rc "$o")）"
fi
o="$(g4b_run 99.0 0 0 '' nightly ok)"
if [ "$(g4b_rc "$o")" = "1" ] && printf '%s' "$o" | grep -q 'fail-closed.*分支仪器缺失'; then
  ok "$CASE (ii) nightly 但 branches.count=0（缺仪器）⇒ fail-closed rc=1"
else
  ko "$CASE (ii) nightly 缺分支仪器未 fail-closed（rc=$(g4b_rc "$o")）"
fi
o="$(g4b_run 99.0 0 0 '' stable ok)"
if [ "$(g4b_rc "$o")" = "0" ] && printf '%s' "$o" | grep -q '非 nightly ⇒ 分支阈值 90% 未评估'; then
  ok "$CASE (ii) stable：分支阈值明确打印「未评估」（不伪装已评估）、且不误报 FAIL"
else
  ko "$CASE (ii) stable 下分支阈值行为不符合登记边界（rc=$(g4b_rc "$o")）"
fi
# (iii) 缺仪器 fail-closed：取不到 JSON ⇒ FAIL（不因「无数据」而通过）
o="$(g4b_run 99.0 99.0 10 '' stable empty)"
if [ "$(g4b_rc "$o")" = "1" ] && printf '%s' "$o" | grep -q 'fail-closed.*取不到 JSON 汇总'; then
  ok "$CASE (iii) 取不到 JSON 汇总 ⇒ fail-closed rc=1（缺仪器不通过）"
else
  ko "$CASE (iii) 缺仪器未 fail-closed（rc=$(g4b_rc "$o")）"
fi
# (iv) 扫描面断言：混入非 git 跟踪文件 ⇒ FAIL 且点名；同 JSON 去掉污染 ⇒ PASS（成对）
o="$(g4b_run 99.0 0 0 ghost stable ok)"
if [ "$(g4b_rc "$o")" = "1" ] && printf '%s' "$o" | grep -q 'crates/ghost/src/phantom.rs'; then
  ok "$CASE (iv) 扫描面：计入面含非跟踪文件 ⇒ rc=1 且点名该文件"
else
  ko "$CASE (iv) 扫描面未拦截非跟踪文件（rc=$(g4b_rc "$o")）"
fi
o="$(g4b_run 99.0 0 0 '' stable ok)"
if [ "$(g4b_rc "$o")" = "0" ] && printf '%s' "$o" | grep -q '扫描面断言 ✓'; then
  ok "$CASE (iv) 反向对照：同一 JSON 去除污染 ⇒ rc=0 + 打印扫描面通过（断言非恒真）"
else
  ko "$CASE (iv) 干净扫描面却未通过（rc=$(g4b_rc "$o")）"
fi
reset_worktree
assert_eq "0" "$(git -C "$ROOT_DIR" status --porcelain | wc -l | tr -d '[:space:]')" "TG-4b 组结束后本仓工作区仍无改动（判据测试不落污染）"
printf '用例：TC-G-4b（Issue #181 覆盖率判据负例解耦：区域阈值边界成对 / nightly 分支阈值成对 + 缺分支仪器 fail-closed / 缺 regions 键 fail-closed / stable 不伪装已评估 / 缺 JSON fail-closed / 扫描面污染拦截与反向对照 / 判据文本与阈值常量同源 / 旧行常量残留拦截）\n'

# ---------------------------------------------- TC-G-4c：增量覆盖率判据负例解耦
# 判据 = coverage_increment_enforce()（业主 2026-12-22 批准；S5 触发）。
# 危险形态：判据恒真（永远放行）⇒ 新增代码可以零测试而门禁全绿。
# 因此每类**必配反向对照**，并用受控 JSON 驱动（不进 llvm-cov，秒级可复现）。
CASE="TC-G-4c"
printf '\n===== %s：增量覆盖率判据（新增生产代码区域覆盖 / 阈值边界成对 / 缺数据 fail-closed / 无新增区域放行）负例解耦 =====\n' "$CASE"
reset_worktree
g4c_thr="$(sed -n 's/^COV_INCR_THRESHOLD=\([0-9.]*\).*/\1/p' "$WT/scripts/gate.sh" | head -1)"
g4c_fn="${TMP_BASE}/incrfn.sh"
sed -n '/^coverage_increment_enforce() {/,/^}/p' "$WT/scripts/gate.sh" >"$g4c_fn"
printf '        常量（取自 gate.sh 真源）增量阈值=%s ｜ 判据函数行数=%s\n' "${g4c_thr:-未取到}" "$(wc -l <"$g4c_fn" | tr -d '[:space:]')"
assert_eq "90" "$g4c_thr" "增量阈值常量 = 90（业主 2026-12-22 批准）"
if grep -q '\$COV_INCR_THRESHOLD' "$WT/scripts/gate.sh"; then
  ok "$CASE 判据文本引用阈值常量（\$COV_INCR_THRESHOLD ⇒ 文档与判定同源）"
else
  ko "$CASE 判据文本未引用阈值常量（判定与文档可能脱钩）"
fi

# 构造受控夹具：**真实 git 仓库**（不桩 git）——diff 解析是判据的真实依赖，
# 桩掉它会让负例与判据脱钩（实测：桩 diff 的行号与 segment 不重叠 ⇒ 判据走
# 「不适用」分支，负例假绿）。
g4c_setup() { # $1=covered(1/0)  $2=是否把新增区域放进 mod tests
  local cov="$1" intests="$2"
  local repo="${TMP_BASE}/g4c_repo"
  rm -rf "$repo"
  mkdir -p "$repo/crates/x/src"
  git -C "$repo" init -q
  git -C "$repo" config user.email "neg@test"
  git -C "$repo" config user.name "neg"
  printf '// base\n' >"$repo/crates/x/src/a.rs"
  git -C "$repo" add -A >/dev/null
  git -C "$repo" commit -qm base >/dev/null
  git -C "$repo" branch -m main >/dev/null 2>&1 || true
  git -C "$repo" update-ref refs/remotes/origin/main HEAD
  # 新增 2 行（真实 hunk 为 +2,2 ⇒ 第 2–3 行）。
  { printf '// base\n'; printf 'fn f() {\n'; printf '}\n'; } >"$repo/crates/x/src/a.rs"
  if [ "$intests" = "tests" ]; then
    # 把新增行推到 mod tests 之后：判据须把它当测试代码排除（⇒ 无新增生产区域）。
    printf '// base\nmod tests {\nfn f() {\n}\n' >"$repo/crates/x/src/a.rs"
  fi
  # segment 必须落在**真实**新增行区间内（否则判据按设计走「不适用」）。
  #
  # 行号**从 git diff 实测**，不手算：手算的 `2..3` 一旦与夹具写入形状脱钩
  # （少一个 `\n`、base 多一行、`-U0` hunk 口径变化），segment 就落在不重叠区间
  # ⇒ 判据走 `NO_ADDED_PROD_REGIONS` ⇒ (ii) 零覆盖负例与 (iv) 测试代码负例
  # **一起静默转绿**，而负例自己不会红。这与 `7b9eb7c` 修的「桩 diff 与判据脱钩」
  # 是同一类问题，只是从「桩 git」变成了「手算行号」。
  #
  # 解析：`@@ -a[,b] +S[,C] @@` ⇒ 取 `+S,C`（缺 `,C` 时为 1）。只取**第一个** hunk
  # （夹具只有一个，多 hunk 说明夹具形状已变，下面的断言会当场红）。
  local hunk_start hunk_count seg1 seg2
  read -r hunk_start hunk_count <<EOF_HUNK
$(git -C "$repo" diff -U0 -- crates/x/src/a.rs | awk '/^@@ /{
    for (i = 1; i <= NF; i++) {
      if (substr($i, 1, 1) == "+") {
        split(substr($i, 2), a, ",");
        print a[1], ((2 in a) ? a[2] : 1);
        exit;
      }
    }
  }')
EOF_HUNK
  if [ -z "${hunk_start:-}" ] || [ -z "${hunk_count:-}" ]; then
    ko "$CASE g4c_setup 解析不出真实 hunk（夹具与 git diff 脱钩）⇒ 判据会静默走「不适用」"
    return 1
  fi
  # **自检**：JSON 里报的 segment 区间必须与 git 实测 hunk 逐字相等。
  # 这样夹具形状一漂，本组当场红——而不是让 (ii)/(iv) 假绿。
  seg1="$hunk_start"
  seg2=$((hunk_start + hunk_count - 1))
  # 期望行数按模式区分（两种模式的新增行数**本就不同**——不是"允许漂移"）：
  #   - notests：`// base` 三行 → 新增 2 行（hunk `+2,2` ⇒ 2..3）；
  #   - tests  ：`// base` 四行 → 新增 3 行（hunk `+2,3` ⇒ 2..4），把新增行推到 mod tests 之后。
  # 断言的是「实测 == 该模式下的手算值」；任何一侧变化都会让本组先红。
  local want_start want_end
  if [ "$intests" = "tests" ]; then want_start=2; want_end=4; else want_start=2; want_end=3; fi
  assert_eq "$want_start" "$seg1" "g4c 夹具：实测 hunk 起点与手算值一致"
  assert_eq "$want_end" "$seg2" "g4c 夹具：实测 hunk 终点与手算值一致"
  printf '{"data":[{"files":[{"filename":"%s/crates/x/src/a.rs","segments":[[%s,1,%s,true,true,false],[%s,1,%s,true,true,false]],"summary":{"regions":{"count":2,"covered":0,"notcovered":2,"percent":0}}}]}]}' \
    "$repo" "$seg1" "$cov" "$seg2" "$cov" >"${TMP_BASE}/g4c_seg.json"
  printf '{"data":[{"files":[{"filename":"%s/crates/x/src/a.rs","summary":{}}]}]}' "$repo" >"${TMP_BASE}/g4c_so.json"
}
g4c_run() { # $1=repo 路径
  bash -c '
    ROOT_DIR="$1"; COV_INCR_THRESHOLD="$2"; COV_INCR_BASE_REF="origin/main"; SEG="$3"; SO="$4"; FN="$5"
    . "$FN"
    coverage_increment_enforce "$SEG" "$SO"; printf "RC=%s\n" "$?"
  ' _ "$1" "$g4c_thr" "${TMP_BASE}/g4c_seg.json" "${TMP_BASE}/g4c_so.json" "$g4c_fn" 2>&1
}
g4c_rc() { printf '%s\n' "$1" | sed -n 's/^RC=//p' | tail -1; }

# (i) 新增区域已覆盖 ⇒ 100% ⇒ PASS
g4c_setup 1 notests
o="$(g4c_run "${TMP_BASE}/g4c_repo")"
if [ "$(g4c_rc "$o")" = "0" ] && printf '%s' "$o" | grep -q '新增生产代码区域覆盖 100.00%'; then
  ok "$CASE (i) 新增区域全覆盖 ⇒ rc=0 且打印 100.00%"
else
  ko "$CASE (i) 新增区域全覆盖却未通过（rc=$(g4c_rc "$o")；out=$(printf '%s' "$o" | tr '\n' '|')）"
fi

# (ii) 新增区域未覆盖 ⇒ 0% ⇒ FAIL（反向对照：证明判据非恒真）
g4c_setup 0 notests
o="$(g4c_run "${TMP_BASE}/g4c_repo")"
if [ "$(g4c_rc "$o")" = "1" ] && printf '%s' "$o" | grep -q "新增生产代码区域覆盖 0.00% < 下限 ${g4c_thr}%"; then
  ok "$CASE (ii) 新增区域零覆盖 ⇒ rc=1 且打印比较式"
else
  ko "$CASE (ii) 新增区域零覆盖未 FAIL（rc=$(g4c_rc "$o")）"
fi

# (iii) 缺带 segment 的 JSON ⇒ fail-closed（不因「缺数据」而通过）
printf '{}' >"${TMP_BASE}/g4c_empty.json"
o="$(bash -c '
  ROOT_DIR="$1"; COV_INCR_THRESHOLD="$2"; COV_INCR_BASE_REF=origin/main; SEG="$3"; SO="$4"; FN="$5"
  . "$FN"
  coverage_increment_enforce "$SEG" "$SO"; printf "RC=%s\n" "$?"
' _ "$WT" "$g4c_thr" "${TMP_BASE}/g4c_empty.json" "${TMP_BASE}/g4c_so.json" "$g4c_fn" 2>&1)"
if [ "$(g4c_rc "$o")" = "1" ] && printf '%s' "$o" | grep -q 'fail-closed.*无 segments'; then
  ok "$CASE (iii) 数据源无 segments ⇒ fail-closed rc=1"
else
  ko "$CASE (iii) 无 segments 未 fail-closed（rc=$(g4c_rc "$o")）"
fi

# (iv) 新增行全部落在 mod tests 之后 ⇒ 判为测试代码、无新增生产区域 ⇒ 明确放行
g4c_setup 1 tests
o="$(g4c_run "${TMP_BASE}/g4c_repo")"
if [ "$(g4c_rc "$o")" = "0" ] && printf '%s' "$o" | grep -q '增量判据不适用'; then
  ok "$CASE (iv) 新增行全在 mod tests 内 ⇒ 打印「不适用」并放行（测试代码不算产品覆盖）"
else
  ko "$CASE (iv) 新增行在 mod tests 内时行为不符（rc=$(g4c_rc "$o")）"
fi
reset_worktree
assert_eq "0" "$(git -C "$ROOT_DIR" status --porcelain | wc -l | tr -d '[:space:]')" "TC-G-4c 组结束后本仓工作区仍无改动（判据测试不落污染）"
printf '用例：TC-G-4c（增量覆盖率判据负例解耦：全覆盖 PASS / 零覆盖 FAIL 成对 / 缺 segments fail-closed / 无新增区域明确放行 / 阈值常量与判定同源）\n'

# 判据 = coverage_ignore_regex()（@@唯一构造点）。危险形态：正则含**空分支**（前导/末位/连续 '|'）
# ⇒ 匹配**空串** ⇒ `--ignore-filename-regex` 排除**全部**文件 ⇒ 覆盖率**假绿**。
# 旧实现 `tr '\n' '|' | sed 's/|*$//'` **只治末位**；本组用**反向对照**证明新守卫非恒真。
CASE="TC-G-5"
printf '\n===== %s：排除正则空分支守卫（前导/末位/连续 | ⇒ fail-closed；旧实现同输入会漏）=====\n' "$CASE"
reset_worktree
g5fn="${TMP_BASE}/g5fn.sh"
sed -n '/^coverage_ignore_regex() {/,/^}/p' "$WT/scripts/gate.sh" >"$g5fn"
printf '        判据函数行数=%s（提取自 gate.sh）\n' "$(wc -l <"$g5fn" | tr -d '[:space:]')"
assert_eq "1" "$(grep -c '^coverage_ignore_regex() {' "$WT/scripts/gate.sh")" "TG-5 构造点唯一（定义恰 1 处）"
assert_eq "1" "$(grep -c 'regex="\$(coverage_ignore_regex)"' "$WT/scripts/gate.sh")" "TG-5 调用点唯一（恰 1 处）"
if grep -A2 'regex="\$(coverage_ignore_regex)"' "$WT/scripts/gate.sh" | grep -q 'fail-closed'; then
  ok "$CASE 调用点对构造失败 fail-closed 阻断（不落入「空集」分支继续）"
else
  ko "$CASE 调用点未阻断构造失败（可能把假绿当通过）"
fi
g5_run() { # $1=清单内容 → 打印 "RC=<n>" 与判据输出
  local d out
  d="$(mktemp -d "${TMP_BASE}/g5.XXXXXX")"
  printf '%s' "$1" >"${d}/coverage-ignore.txt"
  out="$(bash -c 'SCRIPT_DIR="$1"; . "$2"; coverage_ignore_regex; printf "%s" "RC=$?"' _ "$d" "$g5fn" 2>&1)"
  rm -rf "$d"
  printf '%s\n' "$out"
}
g5_rc() { printf '%s\n' "$1" | sed -n 's/.*RC=//p' | tail -1; }
g5_old() { # 旧实现（tr+sed 只治末位）—— 用于反向对照
  local d
  d="$(mktemp -d "${TMP_BASE}/g5old.XXXXXX")"
  printf '%s' "$1" >"${d}/l.txt"
  grep -v '^[[:space:]]*#' "${d}/l.txt" | grep -v '^[[:space:]]*$' | tr '\n' '|' | sed -e 's/|*$//'
  rm -rf "$d"
}
# (i) 真实清单：新构造点必须与旧实现**逐字一致**（合法输入无行为变更）+ 无末位/前导空分支
# 注意：必须喂**清单原文**（不能先 tr 成单行——单行内含 '|' 本身即空分支 ⇒ 会被正确拒绝）
g5_real="$(g5_run "$(cat "$WT/scripts/coverage-ignore.txt")")"
g5_expect="$(g5_old "$(cat "$WT/scripts/coverage-ignore.txt")")"
assert_eq "0" "$(g5_rc "$g5_real")" "TG-5 (i) 真实清单构造 rc=0"
assert_eq "$g5_expect" "$(printf '%s' "$g5_real" | sed 's/RC=.*//' | sed -e 's/[[:space:]]*$//')" "TG-5 (i) 真实清单：新构造点与旧实现逐字一致（无行为变更）"
case "$g5_expect" in '|'*|*'|'|*'||'*) ko "TG-5 (i) 真实清单正则含空分支（${g5_expect}）" ;; *) ok "TG-5 (i) 真实清单正则无前导/末位/连续空分支（判据非恒真：旧实现会漏这些）" ;; esac
# (ii) 行首 '|' ⇒ fail-closed（旧实现放出 |foo/|/keep/ ⇒ 空分支泄漏）
g5_a="$(g5_run '|foo/
/keep/
')"
if [ "$(g5_rc "$g5_a")" = "1" ] && printf '%s' "$g5_a" | grep -q '空分支'; then
  ok "$CASE (ii) 行首 '|' ⇒ fail-closed rc=1 且打印「空分支」"
else
  ko "$CASE (ii) 行首 '|' 未被拦截（rc=$(g5_rc "$g5_a")）"
fi
g5_old_a="$(g5_old '|foo/
/keep/
')"
case "$g5_old_a" in '|'*) ok "$CASE (ii) 反向对照：旧实现同一输入仍放出 [$g5_old_a]（含空分支）⇒ 新守卫非恒真、确有增益" ;; *) ko "$CASE (ii) 反向对照失败：旧实现在该输入上竟无空分支" ;; esac
# (iii) 行内尾部 '|' + 后续行 ⇒ 连续空分支 ⇒ fail-closed
g5_b="$(g5_run '/a|
/b/
')"
if [ "$(g5_rc "$g5_b")" = "1" ] && printf '%s' "$g5_b" | grep -q '空分支'; then
  ok "$CASE (iii) 行内尾部 '|' + 后续行 ⇒ 连续空分支 ⇒ fail-closed rc=1"
else
  ko "$CASE (iii) 连续空分支未被拦截（rc=$(g5_rc "$g5_b")）"
fi
# (iv) 末位 '|' 单独成行 ⇒ fail-closed（旧实现会「静默吞掉」该 '|'）
g5_c="$(g5_run '/a/
|
')"
if [ "$(g5_rc "$g5_c")" = "1" ]; then
  ok "$CASE (iv) 末位单独 '|' 行 ⇒ fail-closed rc=1（不静默吞掉用户输入）"
else
  ko "$CASE (iv) 末位单独 '|' 行未被拦截（rc=$(g5_rc "$g5_c")）"
fi
# (v) 全空/注释 ⇒ 空集 rc=0（边界保留：调用方按「不传该参数」处理）+ 反向对照：旧实现同样为空
g5_d="$(g5_run '# 注释

   -- 这里不是注释
')"
assert_eq "0" "$(g5_rc "$g5_d")" "TG-5 (v) 全空/注释 ⇒ rc=0（空集边界保留）"
if printf '%s' "$g5_d" | sed 's/RC=.*//' | grep -q '/'; then
  ko "TG-5 (v) 注释行被误当正则收入"
else
  ok "$CASE (v) 注释/空行未收入正则（与 Issue #4 §4.4 一致）"
fi
reset_worktree
assert_eq "0" "$(git -C "$ROOT_DIR" status --porcelain | wc -l | tr -d '[:space:]')" "TG-5 组结束后本仓工作区仍无改动"
printf '用例：TC-G-5（Issue #69 TG-5 排除正则空分支守卫：构造点/调用点唯一 + 调用点 fail-closed + 真实清单与旧实现逐字一致 + 行首/行内尾部/末位空分支三类 fail-closed + 旧实现反向对照证明非恒真 + 空集边界保留）\n'

# ════════════════ TC-SU-1：sync-standard.sh --allow-untracked-sources ══════════════
# ★本组**刻意放在开源守卫之外**：判据不依赖 docs/agents/**（内部流程文档），而用
#   「HEAD 已有目录 + 工作树里的未跟踪文件」构造 ⇒ 开源检出同样可跑、可复跑。
#   被测行为（ADR-077）：默认仍 fail-closed；旗标显式豁免并在 manifest 标 `worktree`；
#   旗标**不**打开符号链接那道防线；全在 HEAD 内时计数为 0（计数是派生的，不是写死的）。
CASE="TC-SU-1（--allow-untracked-sources：默认仍拒 / 旗标放行且标 worktree / 符号链接仍拒 / 计数为 0）"
printf '\n===== %s =====\n' "$CASE"
TSU="$(mktemp -d "${TMPDIR:-/tmp}/soxbot-su.XXXXXX")" || {
  printf 'ERROR: mktemp 失败\n' >&2
  exit 2
}
SU_WT="${TSU}/wt"
if git -C "$ROOT_DIR" worktree add --detach "$SU_WT" HEAD >/dev/null 2>&1; then
  SU_SRC="docs/principles/.tmp-untracked-su.md"
  printf 'untracked source for negative test\n' >"${SU_WT}/${SU_SRC}"
  # 映射同时含「未跟踪真源」与「HEAD 内真源」：前者标 worktree、后者保持普通行，
  # 才能验出「旗标不污染可溯源条目」（只有一条时后者断言恒假）。
  printf '%s\t%s\n' "$SU_SRC" "$SU_SRC" >"${TSU}/map-untracked.txt"
  printf 'docs/principles/red-lines.md\tdocs/principles/red-lines.md\n' >>"${TSU}/map-untracked.txt"
  # 反向对照用映射：只含 HEAD 内真源（red-lines.md 在 HEAD）
  printf 'docs/principles/red-lines.md\tdocs/principles/red-lines.md\n' >"${TSU}/map-head.txt"

  # (i) 默认（不带旗标）⇒ 必须拒绝，且原因是「不在 HEAD」
  SU_A1="${TSU}/agent-a1"
  mkdir -p "$SU_A1"
  su_rc1=0
  STANDARD_MAP="${TSU}/map-untracked.txt" PI_AGENT_DIR="$SU_A1" \
    "${SU_WT}/scripts/sync-standard.sh" >"${TSU}/a1.log" 2>&1 || su_rc1=$?
  if [ "$su_rc1" -ne 0 ] && grep -q '不在 HEAD' "${TSU}/a1.log"; then
    ok "$CASE (i) 默认不带旗标 → 仍 fail-closed（rc=${su_rc1}，原因含「不在 HEAD」）"
  else
    ko "$CASE (i) 默认未拒绝（rc=${su_rc1}）——旗标一旦成为默认即失防"
  fi

  # (ii) 带旗标 ⇒ rc=0；manifest 标 worktree 且 untracked_source_files=1
  SU_A2="${TSU}/agent-a2"
  mkdir -p "$SU_A2"
  su_rc2=0
  STANDARD_MAP="${TSU}/map-untracked.txt" PI_AGENT_DIR="$SU_A2" \
    "${SU_WT}/scripts/sync-standard.sh" --allow-untracked-sources >"${TSU}/a2.log" 2>&1 || su_rc2=$?
  su_manifest="${SU_A2}/.standard-version"
  su_cnt="$(awk -F= '$1=="untracked_source_files"{print $2}' "$su_manifest" 2>/dev/null)"
  su_wtlines="$(awk -F'\t' '$1=="file" && $4=="worktree"' "$su_manifest" 2>/dev/null | wc -l | tr -d ' ')"
  su_plain="$(awk -F'\t' '$1=="file" && $4!="worktree" && $2=="docs/principles/red-lines.md"' "$su_manifest" 2>/dev/null | wc -l | tr -d ' ')"
  if [ "$su_rc2" -eq 0 ]; then
    ok "$CASE (ii) 带 --allow-untracked-sources → rc=0（显式豁免生效）"
  else
    ko "$CASE (ii) 带旗标仍被拒（rc=${su_rc2}，见 ${TSU}/a2.log）"
  fi
  assert_eq "1" "$su_cnt" "(ii) manifest untracked_source_files"
  assert_eq "1" "$su_wtlines" "(ii) manifest 中第 4 列 worktree 的行数（不可溯源条目显式可见）"
  assert_eq "1" "$su_plain" "(ii) HEAD 内的真源仍标普通行（旗标不污染可溯源条目）"

  # (iii) 带旗标 + 工作树真源为符号链接 ⇒ 仍拒绝（旗标不打开这道防线）
  SU_A3="${TSU}/agent-a3"
  mkdir -p "$SU_A3"
  ln -sf /etc/hosts "${SU_WT}/docs/principles/.tmp-link-su.md" 2>/dev/null || true
  printf 'docs/principles/.tmp-link-su.md\tdocs/principles/.tmp-link-su.md\n' >"${TSU}/map-link.txt"
  su_rc3=0
  STANDARD_MAP="${TSU}/map-link.txt" PI_AGENT_DIR="$SU_A3" \
    "${SU_WT}/scripts/sync-standard.sh" --allow-untracked-sources >"${TSU}/a3.log" 2>&1 || su_rc3=$?
  if [ "$su_rc3" -ne 0 ] && grep -q '符号链接' "${TSU}/a3.log"; then
    ok "$CASE (iii) 带旗标 + 符号链接真源 → 仍拒绝（旗标不打开该防线）"
  else
    ko "$CASE (iii) 符号链接未被拒（rc=${su_rc3}）"
  fi

  # (iv) 反向对照：只有 HEAD 内真源（不带旗标）⇒ rc=0 且计数为 0
  SU_A4="${TSU}/agent-a4"
  mkdir -p "$SU_A4"
  su_rc4=0
  STANDARD_MAP="${TSU}/map-head.txt" PI_AGENT_DIR="$SU_A4" \
    "${SU_WT}/scripts/sync-standard.sh" >"${TSU}/a4.log" 2>&1 || su_rc4=$?
  su_cnt4="$(awk -F= '$1=="untracked_source_files"{print $2}' "${SU_A4}/.standard-version" 2>/dev/null)"
  if [ "$su_rc4" -eq 0 ]; then
    ok "$CASE (iv) 反向对照：只有 HEAD 内真源、不带旗标 → rc=0"
  else
    ko "$CASE (iv) 反向对照 rc=${su_rc4}（默认不该拦 HEAD 内真源）"
  fi
  assert_eq "0" "$su_cnt4" "(iv) 全在 HEAD 内 → untracked_source_files=0（计数派生，非写死）"

  git -C "$ROOT_DIR" worktree remove --force "$SU_WT" >/dev/null 2>&1 || true
  git -C "$ROOT_DIR" worktree prune >/dev/null 2>&1 || true
else
  ko "$CASE 无法建立临时 worktree"
fi
rm -rf "$TSU"
printf '用例：TC-SU-1（sync-standard.sh --allow-untracked-sources：默认仍 fail-closed；带旗标 rc=0 且 manifest 标 worktree/untracked_source_files 计数；旗标不打开符号链接防线；全在 HEAD 内时计数为 0）\n'

# ════════════════ TC-FD-1：gate.sh fd 预算（ADR-080）══════════════════════════
# ★本组**刻意放在开源守卫之外**：判据只依赖 `scripts/gate.sh` 里的 `ensure_fd_budget()`，
#   不读任何内部流程文档 ⇒ 开源检出同样可跑、可复跑。
# 被测行为（ADR-080）：并发 `cargo test --workspace` 峰值 fd 逼近 macOS 默认 soft 256 ⇒
#   mock server `accept()` 报 EMFILE ⇒ 线程 `return` 丢掉 listener ⇒ 客户端重试得到
#   ECONNREFUSED（症状像网络故障，实为 fd 耗尽）。修法是**环境预算**而非放宽判据。
# 四条断言：① soft 不足时提升到 GATE_FD_MIN；② soft 已足时不动、不打印；
#   ③ hard 不足时降到 hard 且只警告（不 fail-closed，因为「拿不到预算」不等于「测试该红」）；
#   ④ 判据函数定义唯一（同 TC-G-5 的「构造点唯一」口径）。
CASE="TC-FD-1（gate.sh fd 预算：不足则提升 / 已足不动 / hard 不足只警告 / 定义唯一）"
printf '\n===== %s =====\n' "$CASE"
FD_FN="${TMP_BASE}/fd-fn.sh"
sed -n '/^GATE_FD_MIN=/,/^}$/p' "$ROOT_DIR/scripts/gate.sh" >"$FD_FN"
assert_eq "1" "$(grep -c '^ensure_fd_budget() {' "$ROOT_DIR/scripts/gate.sh")" "TC-FD-1 判据函数定义唯一（恰 1 处）"
if grep -q 'ensure_fd_budget$' "$ROOT_DIR/scripts/gate.sh" && [ "$(grep -c '^  ensure_fd_budget$' "$ROOT_DIR/scripts/gate.sh")" -ge 1 ]; then
  ok "$CASE 启动路径确实调用 ensure_fd_budget（不是死函数）"
else
  ko "$CASE 定义存在但启动路径未调用（死函数 ⇒ 守卫形同虚设）"
fi
fd_run() { # $1=要设的 soft，$2=要设的 hard（空=不改）→ 打印 "S=<n> H=<n> OUT=<诊断>"
  # ★不能把整段包进 $( ) 再读 ulimit：命令替换会开**子 shell**，`ulimit` 只作用于子
  #   shell，观测到的永远是外层值（本组自测时踩过两次）。故：诊断重定向到临时文件，
  #   `ulimit -Sn` 在**同一 shell** 内读取后一并写入。
  local out_f rc
  out_f="$(mktemp "${TMP_BASE}/fd.XXXXXX")"
  if [ -n "$2" ]; then ulimit -Hn "$2" 2>/dev/null || true; fi
  ulimit -Sn "$1" 2>/dev/null || true
  # shellcheck disable=SC1090
  . "$FD_FN"
  ensure_fd_budget 2>"${out_f}.diag"
  printf 'S=%s H=%s OUT=%s\n' "$(ulimit -Sn)" "$(ulimit -Hn)" "$(cat "${out_f}.diag" 2>/dev/null)"
  rm -f "$out_f" "${out_f}.diag"
  return 0
}
fd_soft() { printf '%s\n' "$1" | sed -n 's/^S=\([0-9]*\).*/\1/p'; }
fd_diag() { printf '%s\n' "$1" | sed -n 's/^S=[0-9]* H=[^ ]* OUT=//p'; }
# (i) soft 124 + hard unlimited ⇒ 提升到 4096（正是本次实测复现故障的形态）
fd1="$(fd_run 124 '')"
assert_eq "4096" "$(fd_soft "$fd1")" "TC-FD-1 (i) soft 124 ⇒ 提升到 4096"
case "$fd1" in *'软上限'*'→'*) ok "$CASE (i) 提升时打印来源与目标（可诊断）" ;; *) ko "$CASE (i) 提升未打印诊断信息（${fd1}）" ;; esac
# (ii) soft 已足（4096）⇒ 不动、不打印
fd2="$(fd_run 4096 '')"
assert_eq "4096" "$(fd_soft "$fd2")" "TC-FD-1 (ii) soft 已足 ⇒ 不改动"
if [ -z "$(fd_diag "$fd2")" ]; then
  ok "$CASE (ii) soft 已足 ⇒ 不打印（静默）"
else
  ko "$CASE (ii) soft 已足却打印了（${fd2}）"
fi
# (iii) hard 1024 < 目标 ⇒ 降到 hard 并只警告（rc 仍 0，不 fail-closed）
fd3="$(fd_run 124 1024)"
assert_eq "1024" "$(fd_soft "$fd3")" "TC-FD-1 (iii) hard 不足 ⇒ 降到硬上限 1024"
case "$fd3" in *'警告'*) ok "$CASE (iii) hard 不足时打印警告（不 fail-closed）" ;; *) ko "$CASE (iii) hard 不足未警告（${fd3}）" ;; esac
printf '用例：TC-FD-1（gate.sh fd 预算：soft 不足则提升到 GATE_FD_MIN / soft 已足不动不打印 / hard 不足降级并只警告 / 判据函数定义唯一且启动路径真调用）\n'

if [ "$FAIL" -ne 0 ]; then
  printf '失败用例：%s\n' "$FAILED_CASES"
fi
# SUMMARY 必须是**最后一行输出**（AC-17-3 的 `tail -1` 口径）——固定契约，勿在其后追加输出。
if [ "${NA:-0}" -ne 0 ]; then
  printf '\nNEGATIVE TESTS NOT-APPLICABLE  count=%s（判据真源为内部流程文档，不随开源仓库分发 ⇒ 不计 passed/failed，不读作通过）\n' "${NA}"
fi
printf '\nNEGATIVE TESTS SUMMARY  passed=%s failed=%s skipped=%s\n' "${PASS}" "${FAIL}" "${SKIPPED}"
if [ "$FAIL" -ne 0 ]; then
  exit 1
fi
# TT-3 / AC-3：skipped>0 → exit 2（fail-closed，与 FAIL 的 exit 1 区分）
if [ "$SKIPPED" -ne 0 ]; then
  exit 2
fi
exit 0
