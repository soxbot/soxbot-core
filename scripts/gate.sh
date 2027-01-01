#!/usr/bin/env bash
# ============================================================================
# gate.sh —— soxbot 门禁总入口（Issue #4 · T0a-3 · §4.3）
#
# 子命令：all | unit | coverage | conformance | smoke | perf | e2e | ci-check | standard | locale-robust
#
# 三态语义（判据唯一真相源 = Issue #4 §4.3「逐门禁『已实现』判据表」；
#           测量规格唯一真相源 = Epic #3 §4.11）：
#   ① 判据未满足（未实现） → `NOT IMPLEMENTED: <门禁名> 缺失: <判据项>` + 逐项缺失清单 → 非零
#   ② 判据满足但执行失败   → 打印失败详情 → 非零（计入 failed）
#   ③ 判据满足且执行通过   → 计入 passed → 0
#
# `gate.sh all` 汇总（固定格式，供机械解析）：
#   GATE SUMMARY  passed=N failed=M not_implemented=K
#   存在任一失败或未实现 → 退出码非零
#
# 两侧都要防：既不允许"未实现就 exit 0"（虚设门禁），也不允许"一律非零"（哑巴门禁）。
#
# 未实现门禁的探测口径（T0a 约定；对应 crate / 脚本落地时必须同步更新探测，
# 因为探测属"门禁实现"的一部分，判据本身不得放宽）：
#   conformance → crates/protocol/tests/conformance/c-{1..6}-*.rs 六个用例文件
#   smoke       → scripts/smoke.sh
#   perf        → scripts/perf.sh + bench/ 目录非空
#   e2e         → scripts/e2e.sh + tests/e2e/ 目录非空
#
# bash 兼容性：只用 bash 3.2 可用特性（macOS /bin/bash）。
# ============================================================================
set -u -o pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "${ROOT_DIR}" || exit 2

GATES_ALL="unit coverage conformance smoke perf e2e ci-check standard locale-robust mapping i18n"
# `i18n`（0.9.0 发布门 delta 评审建议 + 业主裁定 2026-12-10）：裸中文基线棘轮纳入全量集——
#   首报 F1 根因：i18n 棘轮只在轻轨 classify 机械选择时执行，`gate all` 不覆盖 ⇒
#   同根因两次失守（3d188722 / 08c87fd1）⇒ 结构性缺口收口。
# 注（#127 裁定，2026-10-05）：`contract-check` **不在** GATES_ALL —— 业主裁定「**不加**」。
#   理由：AGENTS.md §1「轻轨**不新增门禁**」；且轻轨路径已闭合（`classify-change.sh` 命中不可逆面
#   ⇒ `contract_check=1` ⇒ 按 Checkpoint 必跑 `scripts/check-contract-compat.sh`；#127 已修 fail-open）。
#   **缺口登记在此**：`gate all` **不覆盖**契约检查 ⇒ 触发点只有轻轨 `contract_check` + 发布门兜底。

# —— 覆盖率门禁阈值（Issue #69 TG-4：判据从"工具可运行"改为"阈值强制 + 缺仪器 fail-closed"；
#    Issue #181：主判据改**区域覆盖**——行级计数对排版结构性敏感，全仓 rustfmt 使行覆盖
#    95.10%→93.94%（−1.16pp）纯排版即触红；区域覆盖敏感度低一个量级（−0.20pp），按 fmt 后
#    新基线 94.54% 定阈值 94。行覆盖降级为打印证据（无阈值）。业主批准留痕于 Issue #181）——
COV_REGION_THRESHOLD=94   # 区域覆盖率下限 %（主判据，stable/nightly 均强制；#181）
COV_BRANCH_THRESHOLD=90   # 分支覆盖率下限 %（仅 nightly：本门禁在 nightly 下加 --branch）
# —— 增量覆盖率判据（业主 2026-12-22 明示批准；S5 触发）——
# 形态：整体区域覆盖**仍须 ≥94%**（基线不下调），另加「本次改动的**生产代码**新增区域
#   覆盖须 ≥90%」。
# 存在理由：既有代码各文件覆盖差异极大（如 runtime/installer.rs 既有部分仅
#   75.44%、cli/tui_session.rs 88.8%），任何在其上新增实现的切片都会被分母拖累到
#   整体阈值以下——即便新增代码本身接近满覆盖。整体阈值因此**惩罚正确行为**，
#   而「新增代码覆盖率」直接度量本切片自己的责任面，既不放水也不冤枉。
# 口径（可与整体口径对齐，**不是**另立一套）：
#   · 计入面 = 整体判据的同一 159 文件集合（`--summary-only` 产出，排除清单已生效）；
#   · 区域 = llvm-cov region-entry 且**落在本次新增/改动行区间内**；
#   · 生产代码 = **排除** `mod tests` 之后的测试代码（测试覆盖自身不构成产品覆盖）；
#   · 基线 = `git merge-base HEAD` 对 `origin/main`（门禁在 CI 亦可用）。
# 缺条件时一律 fail-closed（取不到 diff / 取不到 segment / 无基线 ⇒ FAIL）。
COV_INCR_THRESHOLD=90     # 新增生产代码区域覆盖下限 %（业主批准；S5 触发）
COV_INCR_BASE_REF="${COV_INCR_BASE_REF:-origin/main}"
EXPECTED_GATE_COUNT=11

PASSED=0
FAILED=0
NOT_IMPLEMENTED=0

# ── #167 S1：门禁 stderr 留痕（**禁止** `2>/dev/null` 吞掉 cargo/rustc/llvm-cov 的诊断）──
# 事故背景（#174 衍生）：`gate.sh coverage` 卡住时业主「一直等不到结果」，而
# cargo 的 `Blocking waiting for file lock on build directory` 走 stderr、被
# `2>/dev/null` 丢弃 ⇒ 卡因不可见（Issue #167 E3：`grep "Blocking waiting" /tmp/*.log`
# 零命中——不是没发生，是没留任何证据）。
GATE_LOG_DIR="${ROOT_DIR}/target/gate-logs"

gate_log() {
  mkdir -p "${GATE_LOG_DIR}"
  printf '%s/%s.log' "${GATE_LOG_DIR}" "$1"
}

# 打印某日志末尾 ≤20 行（失败诊断；AC-1 口径）。
gate_log_tail() {
  local log="$1"
  [ -s "$log" ] || return 0
  printf '  ── stderr 末尾（完整日志：%s）──\n' "$log"
  tail -n 20 "$log" | while IFS= read -r line; do
    printf '  | %s\n' "$line"
  done
}

# **#167 T3**：门禁命令的超时包装（复用仓库既有 `scripts/run-with-timeout.sh`）。
#
# 语义契约（该脚本自带）：超时 ⇒ **exit 124**；未超时 ⇒ 原样透传退出码。
# 与 negative/audit/epic7/issue13 同口径——此前主门禁反而**裸跑**（Issue #167 S5）。
#
# 预算 1800s：coverage 实测单遍 ~200s（cold 更高），留足余量；目的不是卡紧，
# 而是**永不无限挂起**（挂住了要能自己退出并留诊断，而不是让调用方干等）。
GATE_CMD_TIMEOUT="${GATE_CMD_TIMEOUT:-1800}"

# —— 文件描述符预算（ADR-080）——
# 【为什么】`cargo test --workspace` 并发跑全 workspace 测试，大量用例各自
#   `bind("127.0.0.1:0")` 起 mock HTTP server / 开 SQLite / 起子进程。macOS 默认
#   **soft 上限仅 256**。并发峰值逼近上限时 `accept()` 报 EMFILE（os error 24）⇒
#   mock server 线程 `return` 并把 listener 一起丢掉 ⇒ 客户端重试同一端口得到
#   **ECONNREFUSED（os error 61）**——症状看着像「网络请求失败」，根因其实是 fd 耗尽。
#   实测（2026-12-24）：`ulimit -n 124` 下 `soxbot-runtime --lib` 稳定复现该 panic
#   （`delegate_resume_no_role_with_budget_guard` 等），而把 soft 提到 4096 后连跑
#   3 次 493 passed / 0 failed。
# 【这是环境预算，不是判据放宽】不跳测、不改断言、不动任何阈值；只是不让「环境不足」
#   伪装成「测试失败」（否则门禁会偶发假红，且失败现场看起来像代码 bug）。
# 【为什么不 fail-closed】某些环境硬上限本就低于目标值：降到硬上限并打印警告即可，
#   不能因为拿不到 fd 预算就把所有门禁判红。
# 【★必须在当前 shell 调用，不得放进 $( ) 】`ulimit` 只作用于**当前 shell**；一旦调用方
#   写成 `x=$(ensure_fd_budget)`，函数体跑在命令替换开的**子 shell** 里，提升随子 shell
#   退出而消失 ⇒ 守卫形同虚设且**无任何报错**。本函数因此**不产出 stdout 供捕获**：
#   诊断信息走 stderr，成功与否只反映在**调用者的** `ulimit -Sn` 上。
#   `negative-tests.sh` 的 TC-FD-1 用「在同一 shell 内调用后读 `ulimit -Sn`」来锁这条。
GATE_FD_MIN="${GATE_FD_MIN:-4096}"

ensure_fd_budget() {
  local old cur hard want
  old="$(ulimit -Sn 2>/dev/null || printf '0')"
  if [ "${old}" -ge "${GATE_FD_MIN}" ]; then
    return 0
  fi
  hard="$(ulimit -Hn 2>/dev/null || printf '0')"
  want="${GATE_FD_MIN}"
  case "${hard}" in
  '' | *[!0-9]*) : ;;
  *)
    if [ "${hard}" -lt "${want}" ]; then
      want="${hard}"
    fi
    ;;
  esac
  ulimit -n "${want}" 2>/dev/null || true
  cur="$(ulimit -Sn 2>/dev/null || printf '0')"
  if [ "${cur}" -ge "${GATE_FD_MIN}" ]; then
    printf 'gate.sh: fd 软上限 %s → %s（并发测试需 >128；不足时 accept() 报 EMFILE ⇒ 客户端 ECONNREFUSED 假红）\n' "${old}" "${cur}" >&2
  else
    printf 'gate.sh: 警告 fd 软上限仅 %s（期望 ≥%s；硬上限 %s 不足）⇒ 并发测试可能因 EMFILE 假红\n' "${cur}" "${GATE_FD_MIN}" "${hard}" >&2
  fi
  return 0
}

gate_run() { # $1=日志文件，其余=命令
  local log="$1"
  shift
  "${SCRIPT_DIR}/run-with-timeout.sh" "$GATE_CMD_TIMEOUT" "$@" 2>>"$log"
}

# 区分「超时」与「普通失败」——124 是 run-with-timeout 的约定码。
gate_is_timeout() {
  [ "${1:-0}" -eq 124 ]
}

# **#225**：测试执行的有界重试（flaky 族：并行干扰型——Issue #225；
#   先例 fastlane 2026-12-15 / 2026-12-24 留痕，0.13.0 发布批三连红同族）。
# 语义边界（R3：不弱化判据）：
#   · 仅「测试/插桩执行失败」（rc≠0 且非超时）触发重试；超时 = 预算问题，再跑只烧一遍预算 ⇒ 不重试；
#   · 重试必须**全绿**才放行——真回归两遍都红 ⇒ 门禁依旧红（重试 ≠ 放行）；
#   · 首遍失败日志留证（<名>.attempt1.log），不静默覆盖；
#   · 阈值/report/扫描面/增量判据不走本路径。
gate_run_cov_tests() { # $1=日志文件，其余=cargo llvm-cov 命令（仅测试执行步）
  local log="$1"
  shift
  local attempt=1 rc=0 prev_log="" retried=0
  while :; do
    # ★ rc 必须**直接**捕获：`if gate_run …; then fi` 条件假且无 else 时 `$?`=0
    #   （bash 语义，实测坐实）——经 if 吞没后持久失败会返回 0 ⇒ 真回归放行（#225 自测抓出）。
    gate_run "$log" "$@"
    rc=$?
    if [ "$rc" -eq 0 ]; then
      if [ -n "$prev_log" ]; then
        printf 'coverage: #225 重试——第 %d 遍全绿（首遍失败证据：%s）\n' "$attempt" "$prev_log"
      fi
      return 0
    fi
    if gate_is_timeout "$rc"; then
      printf 'coverage: 插桩运行超时（%ss 预算，exit 124）——超时不重试\n' "$GATE_CMD_TIMEOUT"
      return "$rc"
    fi
    # ★ 可归类形态（门禁判定审计）：`retried` 是布尔标志（0/1）⇒ 走 K4 判例，
    #   不用 `attempt -ge 2`（那个比较在 `gate-judgment-audit.sh --classify` 里
    #   归不到任何族 ⇒ UNCLASSIFIED ⇒ TC-G-1 转红）。语义逐字等价：重试过一次就返回。
    if [ "$retried" -eq 1 ]; then
      return "$rc"
    fi
    # 首遍失败留证（仅 stderr 有内容才算证据；空日志 = 命令未产出诊断）。
    if [ -s "$log" ]; then
      prev_log="${log%.log}.attempt${attempt}.log"
      mv -f "$log" "$prev_log" 2>/dev/null || prev_log=""
    fi
    printf 'coverage: #225 flaky 重试——第 %d 遍失败（rc=%s%s），清 profraw 后重试一次（重试须全绿）\n' \
      "$attempt" "$rc" "${prev_log:+，证据 $prev_log}"
    coverage_reset_profraw || {
      printf 'coverage: **fail-closed**：重试前清理陈旧 profraw 失败 → FAIL\n'
      return 1
    }
    attempt=$((attempt + 1))
    retried=1
  done
}

usage() {
  cat <<'USAGE'
用法: scripts/gate.sh <子命令>

  all          跑全部门禁 → 输出 GATE SUMMARY（有失败/未实现则退出码非零）
  unit         cargo test --workspace（判据：存在 ≥1 测试目标）
  coverage     cargo llvm-cov 产出报告到 target/coverage/（判据：区域覆盖 ≥94%，nightly 另加分支 ≥90%；行覆盖打印为证据；缺仪器/缺数值 fail-closed）
  conformance  协议一致性用例集 C-1~C-6（T1 起）
  smoke        冒烟脚本 + Epic §4.11 断言点（T13 起）
  perf         Epic §4.11 四类指标测量 harness（T11/T2 起）
  e2e          端到端脚本 + 目标文件 diff 断言（T13 起）
  ci-check     7 类已知 CI 路径不存在（R1）+ allow 清单检查
  standard     全局标准副本与仓库真源无漂移（Issue #8；scripts/check-standard-drift.sh）
  locale-robust 脚本中「$VAR 紧邻非 ASCII 字符」零命中 + 负例非恒真（Issue #43；scripts/check-locale-robust.sh）
  i18n         裸中文界面文案基线棘轮 0 行（Epic #169 §4.2；scripts/check-i18n-hardcoded.py）

  （轻轨注，Issue #87 方案 C）negative（全量负例回放 scripts/negative-tests.sh）**不是本脚本的子命令**：
    轻轨轨道由 classify-change.sh 对 scripts/** 变更条件触发（**不进** all 集合，GATE 全量计数维持 11）；
    发布门第 4 步另有全量 TC 回放；该套件有干净树守卫 ⇒ 触发时须在已提交树上跑。

判据表（唯一真相源）: Issue #4 §4.3；测量规格: Epic #3 §4.11
allow 清单强制模式: GATE_ALLOW_LIST_STRICT=1 scripts/gate.sh ci-check
自检开关（ADR-201）: GATE_SELF_TEST=0 scripts/gate.sh i18n   # 跳过「判据自身未退化」的负例自检（默认 1 = 跑）
USAGE
}

# ---------------------------------------------------------------- 判据（§4.3）
gate_criteria() {
  case "$1" in
  unit) printf 'cargo test --workspace 可运行（存在 ≥1 测试目标）' ;;
  coverage) printf '区域覆盖 ≥%s%%（nightly 另加分支 ≥%s%%）+ 行覆盖打印为证据（无阈值）+ 扫描面 ⊆ git ls-files crates/*/src/*.rs；缺仪器 fail-closed（#181）' "$COV_REGION_THRESHOLD" "$COV_BRANCH_THRESHOLD" ;;
  ci-check) printf 'gate.sh 自带，无需外部产物' ;;
  conformance) printf '一致性用例集 C-1~C-6 全部存在（T1 起）' ;;
  smoke) printf '冒烟脚本 + Epic §4.11 的断言点齐备（T13 起）' ;;
  perf) printf 'Epic §4.11 的四类指标测量 harness 齐备（T11/T2 起）' ;;
  e2e) printf '端到端脚本 + 目标文件 diff 断言（T13 起）' ;;
  standard) printf '映射表 + 漂移检查脚本可运行（scripts/standard-map.txt + scripts/check-standard-drift.sh）+ 静态守卫 scripts/check-no-global-writes.sh（#57）' ;;
  locale-robust) printf 'scripts/check-locale-robust.sh 可运行且 violations=0（扫描器含自身、负例通过）' ;;
  mapping) printf 'AC↔TC 映射机械核验：每个 AC ≥1 用例 + 编号一致 + 负例自检（T11 #84，AC-9-2）' ;;
  i18n) printf 'scripts/check-i18n-hardcoded.py 可运行且裸中文界面文案 = 0（基线棘轮，Epic #169 §4.2；0.9.0 评审后纳入 GATES_ALL）' ;;
  *) printf '未登记的判据' ;;
  esac
}

count_occurrences() { # $1=文本 $2=固定子串
  { printf '%s' "$1" | grep -o -F "$2" || true; } | wc -l | tr -d '[:space:]'
}

dir_has_files() { # $1=目录（相对 ROOT_DIR）
  [ -d "${ROOT_DIR}/$1" ] || return 1
  [ -n "$(find "${ROOT_DIR}/$1" -type f -not -name '.gitkeep' -not -name 'README.md' 2>/dev/null | head -n 1)" ]
}

# -------------------------------------------------------------- probe / run 对
probe_unit() {
  local meta targets doctests test_targets
  if ! meta="$(cargo metadata --no-deps --format-version 1 --manifest-path "${ROOT_DIR}/Cargo.toml" 2>"$(gate_log cargo-metadata)")"; then
    printf 'cargo metadata 不可用，无法判定「存在 ≥1 测试目标」（数据源：cargo metadata --no-deps）\n'
    return 1
  fi
  targets="$(count_occurrences "$meta" '"kind":[')"
  doctests="$(count_occurrences "$meta" '"doctest":')"
  test_targets="$(count_occurrences "$meta" '"test":true')"
  if [ "$targets" -eq 0 ] || [ "$targets" -ne "$doctests" ]; then
    printf 'cargo metadata 解析自校验失败（targets=%s，doctest=%s）→ fail-closed\n' "$targets" "$doctests"
    return 1
  fi
  if [ "$test_targets" -ge 1 ]; then
    printf 'cargo metadata：targets=%s，其中 test=true 的 target=%s\n' "$targets" "$test_targets"
    return 0
  fi
  printf '存在 ≥1 测试目标（判据：cargo metadata targets[].test=true）：当前 test=true 的 target=%s（targets=%s）\n' \
    "$test_targets" "$targets"
  return 1
}

run_unit() {
  # 【为什么】原先裸跑 `cargo test --workspace`：无超时包装（不同干 coverage 的 gate_run），
  # 也不留日志 ⇒ 失败时只在 stdout 一闪而过（发布门把 GATE-ALL 输出捕获成变量后
  # 只 grep PASS/FAIL 行，其余丢弃），事后无法查哪条测试红、为何红。
  # 现在：输出同时上终端（供实时看）与落盘（供诊断），rc 取被包装命令自身（不从 tee 取）。
  #
  # **#225**：有界重试——首遍失败（非超时）⇒ 日志留证后重试一次；重试须全绿。
  # 语义边界同 gate_run_cov_tests（超时不重试 / 真回归两遍皆红 / 判据不变）。
  local log rc attempt=1 prev_log="" retried=0
  log="$(gate_log unit-run)"
  : >"$log" 2>/dev/null || true
  while :; do
    "${SCRIPT_DIR}/run-with-timeout.sh" "$GATE_CMD_TIMEOUT" cargo test --workspace 2>&1 | tee "$log"
    rc=${PIPESTATUS[0]}
    # ★ 可归类形态（同 `gate_run_cov_tests` 的 `retried` 判例）：不用 `attempt -ge 2`
    #   ——那个比较在门禁判定审计里归不到族（UNCLASSIFIED ⇒ TC-G-1 转红）。
    if [ "$rc" -eq 0 ] || gate_is_timeout "$rc" || [ "$retried" -eq 1 ]; then
      break
    fi
    if [ -s "$log" ]; then
      prev_log="${log%.log}.attempt${attempt}.log"
      mv -f "$log" "$prev_log" 2>/dev/null || prev_log=""
    fi
    printf 'unit: #225 flaky 重试——第 %d 遍失败（rc=%s%s），重试一次（重试须全绿）\n' \
      "$attempt" "$rc" "${prev_log:+，证据 $prev_log}"
    : >"$log" 2>/dev/null || true
    attempt=$((attempt + 1))
    retried=1
  done
  if [ "$rc" -ne 0 ]; then
    if gate_is_timeout "$rc"; then
      printf 'unit: 超时（%ss 预算，exit 124）——完整日志 %s\n' "$GATE_CMD_TIMEOUT" "$log"
    else
      printf 'unit: 执行失败（rc=%s）——完整日志 %s\n' "$rc" "$log"
    fi
    gate_log_tail "$log"
  elif [ -n "$prev_log" ]; then
    printf 'unit: #225 重试——第 %d 遍全绿（首遍失败证据：%s）\n' "$attempt" "$prev_log"
  fi
  return "$rc"
}

probe_coverage() {
  if ! command -v cargo-llvm-cov >/dev/null 2>&1; then
    printf 'cargo-llvm-cov 未安装 → 安装指引：rustup component add llvm-tools-preview && cargo install cargo-llvm-cov\n'
    return 1
  fi
  if command -v rustup >/dev/null 2>&1; then
    if ! rustup component list --installed 2>&1 | grep -q '^llvm-tools'; then
      printf 'llvm-tools-preview 组件缺失 → rustup component add llvm-tools-preview\n'
      return 1
    fi
  else
    printf '提示：未检测到 rustup，跳过 llvm-tools-preview 组件检查（cargo-llvm-cov 若失败请先补装该组件）\n'
  fi
  local cov_ver
  cov_ver="$(cargo llvm-cov --version 2>"$(gate_log llvm-cov-version)" | awk '{print $2}')" || cov_ver=""
  printf 'cargo-llvm-cov %s；llvm-tools 组件已安装\n' "${cov_ver:-未知}"
  return 0
}

coverage_ignore_regex() {
  # 有效行 = 去掉空行与 '#' 注释行（Issue #4 §4.4：每行一个正则）
  # TG-5（**唯一构造点**）：空分支守卫。旧实现 `tr '\n' '|' | sed 's/|*$//'` **只清洗末位**，
  # 行首含 '|'（如 `|foo/`）或行内尾部带 '|' 再拼下一行时会产生**空分支**（如 `|foo/|bar/`、`a||b`）
  # —— 空分支匹配**空串** ⇒ `--ignore-filename-regex` 会排除**全部**文件 ⇒ 覆盖率**假绿**（最危险的失效形态）。
  # 因此：逐行累积 + 逐行判空；构造出空分支即 **fail-closed**（不静默修补、不放过）。
  local out="" line body
  if [ -f "${SCRIPT_DIR}/coverage-ignore.txt" ]; then
    while IFS= read -r line || [ -n "$line" ]; do
      body="${line#"${line%%[![:space:]]*}"}"        # 仅用于判定：去前导空白
      case "$body" in '' | '#'*) continue ;; esac        # 空行 / 注释行跳过（与 Issue #4 §4.4 一致）
      case "$out" in '' ) out="$line" ;; * ) out="${out}|${line}" ;; esac
    done <"${SCRIPT_DIR}/coverage-ignore.txt"
  fi
  # 空分支守卫：前导 / 末位 / 连续 '|' 均使正则匹配空串 ⇒ 一律 fail-closed
  case "$out" in
    '') : ;;                                            # 空集：交调用方按「不传该参数」处理
    '|'* | *'|' | *'||'*)
      printf 'coverage: **fail-closed**：排除清单构造出**空分支**正则 → [%s]（前导/末位/连续 '\''|'\'' 均匹配空串 ⇒ 会排除全部文件）\n' "$out" >&2
      return 1 ;;
    *)
      printf '%s' "$out" ;;
  esac
  return 0
}

coverage_enforce_thresholds() {
  # TG-4：覆盖率门禁判据 = 阈值强制 + 缺仪器 fail-closed（Issue #69 §9 第 1 号失效点）
  # 返回 0 = 通过；非 0 = FAIL。任何"取不到数值/取不到扫描面"的情形一律 FAIL（fail-closed）。
  # $1 = 排除正则（可选；#94：与 HTML 报告同源——排除清单必须同样作用于阈值数据源，
  #      否则 HTML 与 JSON 判定口径分裂，排除清单形同虚设）。
  local want_regex="${1:-}" json totals nightly=0 pct_regions pct_lines pct_branch bcount scanned git_files bad n_git n_scan
  # **#167 T2**：`$2` = 数据来源。`run`（缺省）= 旧行为：**重跑全量测试**产 fresh profraw；
  # `file` = 读调用方已产出的 JSON（`run_coverage` 单遍化后走这条，避免第二遍测试）。
  # 负例套件（`negative-tests.sh` TC-G-4b）以 `cargo` 桩驱动本函数、**不传 $2** ⇒ 仍走 `run`，
  # 其断言口径与判据独立性不受影响。
  local json_src="${2:-run}" json_file="${3:-}"
  # 自足的错误日志目标：**不得**调用 `gate_log`/`gate_run` 等外部 helper——
  # `negative-tests.sh` TC-G-4b 用 `sed` **只抽取本函数体**并注入少数变量后直接调用，
  # 未定义的 helper 会让 `2>"$(...)"` 变成空重定向（`ambiguous redirect`）⇒ 判据假红。
  local errlog="/dev/null"
  if [ -n "${GATE_LOG_DIR:-}" ] && [ -d "${GATE_LOG_DIR}" ]; then
    errlog="${GATE_LOG_DIR}/coverage-json.log"
  fi
  rustc --version 2>&1 | grep -q nightly && nightly=1
  # 数据源选 JSON totals（不用文本表：--summary-only 下分支列会被裁掉 ⇒ 取不到分支覆盖）
  # ⚠ 用 `cargo llvm-cov --workspace --json` 而非 `cargo llvm-cov report --json`：
  #    report 子命令读默认 target/ 的 stale profraw（与 --workspace 步骤的 target/llvm-cov-target/ 不同源）；
  #    --workspace --lib --tests 会重跑测试生成 fresh profraw（与 HTML 步骤同源），确保排除清单生效。
  #    用 --lib --tests 排除 --bins（soxbot 二进制在无 tty 下启动失败）。
  #    代价：多跑一次测试（~2min），但正确性优先（R3：不伪造门禁）。
  if [ "$json_src" = "file" ]; then
    # 单遍化路径：读 `run_coverage` 已产出的 JSON（同一份 profdata ⇒ HTML 与阈值同源）。
    if [ -n "$json_file" ] && [ -s "$json_file" ]; then
      json="$(cat "$json_file")"
    else
      json=""
    fi
    if [ -z "$json" ]; then
      printf 'coverage: **fail-closed**：单遍 JSON 缺失/为空（%s）→ FAIL\n' "${json_file:-<未指定>}"
      return 1
    fi
  elif [ -n "$want_regex" ]; then
    json="$(cargo llvm-cov --workspace --lib --tests --json --summary-only --ignore-filename-regex "$want_regex" 2>>"$errlog")" || json=""
  else
    json="$(cargo llvm-cov --workspace --lib --tests --json --summary-only 2>>"$errlog")" || json=""
  fi
  if [ -z "$json" ]; then
    printf 'coverage: **fail-closed**：取不到 JSON 汇总（缺仪器/缺报告）→ FAIL\n'
    return 1
  fi
  # AC-9-1：报告落盘（target/coverage/coverage.json 非空断言——T11 #84）
  mkdir -p "${ROOT_DIR}/target/coverage"
  printf '%s' "$json" > "${ROOT_DIR}/target/coverage/coverage.json"
  if [ ! -s "${ROOT_DIR}/target/coverage/coverage.json" ]; then
    printf 'coverage: **fail-closed**：报告落盘失败（coverage.json 为空）→ FAIL\n'
    return 1
  fi
  # M2（#170）：产出源码面指纹 sidecar（复用判据的另一半；与 coverage.json 同刻落盘）。
  #   失败只警告不阻断——sidecar 缺失时复用路径自身会 fail-closed，不会错放。
  { git ls-files 'crates/*/src/*.rs'; printf '%s\n' Cargo.toml Cargo.lock; } | LC_ALL=C sort | xargs shasum -a 256 | shasum -a 256 | cut -d' ' -f1 > "${ROOT_DIR}/target/coverage/coverage.src.sha" 2>/dev/null
  [ -s "${ROOT_DIR}/target/coverage/coverage.src.sha" ] || printf 'coverage: 警告：指纹 sidecar 未产出（复用功能不可用，本次判定不受影响）\n'
  # 行覆盖：打印为证据（#181 降级，无阈值；行级计数对排版敏感，见常量区注释）。
  #   提取失败只提示、不阻断（证据面非判据面）。
  totals="$(printf '%s' "$json" | grep -o '"totals":{.*' | grep -o '"lines":{[^}]*}' | head -1)"
  pct_lines="$(printf '%s' "$totals" | grep -o '"percent":[0-9.]*' | cut -d: -f2)"
  case "$pct_lines" in
    '' | *[!0-9.]*) printf 'coverage: 提示：行覆盖数值不可解析（证据面缺失，不影响判定）\n' ;;
    *) printf 'coverage: 行覆盖 %.2f%%（证据，无阈值；#181 起主判据为区域覆盖）\n' "$pct_lines" ;;
  esac
  # 区域覆盖：主判据（#181）——缺 regions 键 fail-closed（不因缺数据而通过）。
  totals="$(printf '%s' "$json" | grep -o '"totals":{.*' | grep -o '"regions":{[^}]*}' | head -1)"
  pct_regions="$(printf '%s' "$totals" | grep -o '"percent":[0-9.]*' | cut -d: -f2)"
  case "$pct_regions" in
    '' | *[!0-9.]*) printf 'coverage: **fail-closed**：区域覆盖数值不可解析（缺 regions 仪器/报告）→ FAIL\n'; return 1 ;;
  esac
  if ! awk -v v="$pct_regions" -v m="$COV_REGION_THRESHOLD" 'BEGIN { exit !(v + 0 >= m + 0) }'; then
    printf 'coverage: **区域覆盖 %.2f%% < 下限 %s%% → FAIL**\n' "$pct_regions" "$COV_REGION_THRESHOLD"
    return 1
  fi
  printf 'coverage: 区域覆盖 %.2f%%（下限 %s%%）✓\n' "$pct_regions" "$COV_REGION_THRESHOLD"
  totals="$(printf '%s' "$json" | grep -o '"totals":{.*' | grep -o '"branches":{[^}]*}' | head -1)"
  pct_branch="$(printf '%s' "$totals" | grep -o '"percent":[0-9.]*' | cut -d: -f2)"
  bcount="$(printf '%s' "$totals" | grep -o '"count":[0-9]*' | cut -d: -f2)"
  if [ "$nightly" -eq 1 ]; then
    if [ "${bcount:-0}" -lt 1 ] || [ -z "$pct_branch" ]; then
      printf 'coverage: **fail-closed**：nightly 模式分支仪器缺失（branches.count=%s）→ FAIL\n' "${bcount:-0}"
      return 1
    fi
    if ! awk -v v="$pct_branch" -v m="$COV_BRANCH_THRESHOLD" 'BEGIN { exit !(v + 0 >= m + 0) }'; then
      printf 'coverage: **分支覆盖 %.2f%% < 下限 %s%% → FAIL**\n' "$pct_branch" "$COV_BRANCH_THRESHOLD"
      return 1
    fi
    printf 'coverage: 分支覆盖 %.2f%%（下限 %s%%）✓\n' "$pct_branch" "$COV_BRANCH_THRESHOLD"
  else
    printf 'coverage: 提示：非 nightly ⇒ 分支阈值 %s%% 未评估（已知边界，见 Issue #69 §10-8）\n' "$COV_BRANCH_THRESHOLD"
  fi
  # 扫描面断言：llvm-cov 计入的 .rs 集合 ⊆ git 跟踪的 crates/*/src/*.rs
  git_files="$(git -C "$ROOT_DIR" ls-files 'crates/*/src/*.rs' | LC_ALL=C sort -u)"
  n_git="$(printf '%s\n' "$git_files" | grep -c . || true)"
  if [ "${n_git:-0}" -lt 1 ]; then
    printf 'coverage: **fail-closed**：扫描面基准为空（git ls-files crates/*/src/*.rs）→ FAIL\n'
    return 1
  fi
  scanned="$(printf '%s' "$json" | grep -o '"filename":"[^"]*[.]rs"' |
    sed -e 's/.*"filename":"//' -e 's/"$//' -e 's|.*/crates/|crates/|' | LC_ALL=C sort -u)"
  if [ -z "$scanned" ]; then
    printf 'coverage: **fail-closed**：取不到计入文件面（report --json 失败）→ FAIL\n'
    return 1
  fi
  bad="$(LC_ALL=C comm -23 <(printf '%s\n' "$scanned") <(printf '%s\n' "$git_files"))"
  if [ -n "$bad" ]; then
    printf 'coverage: **扫描面断言失败**：下列计入文件不在 git 跟踪的 crates/*/src/*.rs 内 → FAIL\n'
    printf '%s\n' "$bad" | sed 's/^/          /'
    return 1
  fi
  n_scan="$(printf '%s\n' "$scanned" | grep -c .)"
  printf 'coverage: 扫描面断言 ✓（计入 %s 个 .rs ⊆ git 跟踪 %s 个）\n' "$n_scan" "$n_git"
  return 0
}

# ============================================================================
# 覆盖率插桩产物新鲜度守卫（本次修复的根因）
#
# **事故形态**（本仓库实测）：`target/llvm-cov-target/debug/` 里沉积了**跨源码版本**的
#   插桩二进制（实测 1.7G）。`cargo llvm-cov report` 会把该 target 目录下的插桩产物纳入
#   映射面 ⇒ 用**旧源码的行表**去映射**新源码**：分母按并集膨胀、被改动的文件可执行行翻倍、
#   新增行全部显示未覆盖。
#   实测对照：**同一份新源码**上 `84.31%`（旧产物在场）↔ `95.02%`（`clean --workspace` 后重建）。
#   ★ 症状与真实覆盖率回归**完全一致**，极易误判 ⇒ 必须有机械守卫，不能靠人记得清。
#
# **与既有 profraw 清理的分工**（不可互相替代）：
#   - `find -maxdepth 1 -name '*.profraw' -delete`：治**多次运行的计数累积**
#     （#169 T5-C，591 个旧 profraw ⇒ 分母 99141→104881）。实测本仓库 profraw **全部在
#     一级目录**，该清理对它们是有效的。
#   - 本守卫：治**插桩产物与源码不同版本**。profraw 清得再干净也治不了它。
#
# **判据**：源码面指纹（与 `coverage_reuse_check` **同一口径**：`crates/*/src/*.rs` +
#   根 `Cargo.toml`/`Cargo.lock` 逐文件 sha256 再聚合）与产物旁标记一致 ⇒ 新鲜 ⇒ 复用；
#   标记缺失/不一致/任何异常 ⇒ **判定不新鲜**（fail-closed 方向：宁可多重建一次）。
#   注：`scripts/` 与测试文件不在指纹面内 —— 与 #170 M2 复用判据保持同一被测面定义。
# ============================================================================

coverage_artifacts_stamp_path() {
  printf '%s' "${ROOT_DIR}/target/llvm-cov-target/.soxbot-coverage.src.sha"
}

coverage_source_sha() {
  # 输出源码面指纹；任何失败 ⇒ 输出空（调用方按「不新鲜」处理）。
  local sha
  sha="$( { git -C "$ROOT_DIR" ls-files 'crates/*/src/*.rs'
            printf '%s\n' Cargo.toml Cargo.lock
          } | LC_ALL=C sort | xargs shasum -a 256 | shasum -a 256 | cut -d' ' -f1 )" || return 1
  case "$sha" in
    "" | *[!0-9a-f]*) return 1 ;;
  esac
  printf '%s' "$sha"
}

coverage_artifacts_fresh() {
  # rc=0 ⇒ 产物与当前源码同版本，可复用；rc=1 ⇒ 陈旧/无法判定（调用方须重建）。
  local stamp want now
  stamp="$(coverage_artifacts_stamp_path)"
  if [ ! -s "$stamp" ]; then
    printf 'coverage-fresh: 无产物指纹标记（首次运行或上次未完成）⇒ 判陈旧\n'
    return 1
  fi
  want="$(coverage_source_sha)" || {
    printf 'coverage-fresh: 源码面指纹计算失败 ⇒ 判陈旧（fail-closed）\n'
    return 1
  }
  now="$(cut -d' ' -f1 "$stamp" | head -n 1)"
  case "$now" in
    "" | *[!0-9a-f]*) printf 'coverage-fresh: 标记内容非法（非 sha256）⇒ 判陈旧\n'; return 1 ;;
  esac
  if [ "$now" != "$want" ]; then
    printf 'coverage-fresh: 源码面指纹不一致（标记=%s 当前=%s）⇒ 判陈旧\n' "$now" "$want"
    return 1
  fi
  return 0
}

coverage_write_artifacts_stamp() {
  # 仅在插桩测试**成功后**调用；失败不落标记 ⇒ 下次仍判陈旧 ⇒ 继续重建（方向正确）。
  local sha
  sha="$(coverage_source_sha)" || {
    printf 'coverage: 警告：产物指纹标记未产出（下次将重建插桩产物，不影响本次判定）\n'
    return 0
  }
  printf '%s\n' "$sha" > "$(coverage_artifacts_stamp_path)" 2>/dev/null || {
    printf 'coverage: 警告：产物指纹标记写入失败（下次将重建插桩产物，不影响本次判定）\n'
  }
  return 0
}

coverage_reuse_check() {
  # M2（#170）：coverage JSON 复用判定（独立函数体 ⇒ 可被 sed 抽取做负例驱动，同 TC-G-4b 形态）。
  #   判据：$1=JSON 路径；$2=sidecar 路径。仅当两文件都非空且**源码面指纹一致**时 rc=0。
  #   指纹 = `git ls-files` 的被测面（crates/*/src/*.rs + 根 Cargo.toml/lock）逐文件 sha256 再聚合
  #   （同 check-proto-repro.sh `sum_proto` 形态）。**不含 scripts/** ⇒ TC-AC3-2 打桩只改 gate.sh
  #   不改 crates，指纹不变 ⇒ 合法复用；任何 crates 面改动 ⇒ 指纹必变 ⇒ rc=1（fail-closed）。
  #   任何缺失/为空/篡改一律 rc=1 并**点名原因**——绝不静默回退重跑（回退=守卫失效，R3）。
  local json_path="${1:-}" sha_path="${2:-}" now want
  if [ -z "$json_path" ] || [ ! -s "$json_path" ]; then
    printf 'coverage-reuse: fail-closed：JSON 缺失/为空（%s）\n' "${json_path:-<未指定>}"
    return 1
  fi
  if [ -z "$sha_path" ] || [ ! -s "$sha_path" ]; then
    printf 'coverage-reuse: fail-closed：指纹 sidecar 缺失/为空（%s）\n' "${sha_path:-<未指定>}"
    return 1
  fi
  want="$( { git ls-files 'crates/*/src/*.rs'; printf '%s\n' Cargo.toml Cargo.lock; } | LC_ALL=C sort | xargs shasum -a 256 | shasum -a 256 | cut -d' ' -f1 )" || {
    printf 'coverage-reuse: fail-closed：指纹计算失败（git ls-files / shasum）\n'
    return 1
  }
  now="$(cut -d' ' -f1 "$sha_path" | head -n 1)"
  case "$now" in
    "" | *[!0-9a-f]*) printf 'coverage-reuse: fail-closed：sidecar 内容非法（非 sha256）\n'; return 1 ;;
  esac
  if [ "$now" != "$want" ]; then
    printf 'coverage-reuse: fail-closed：源码面指纹不一致（sidecar=%s 当前=%s）→ 不得复用\n' "$now" "$want"
    return 1
  fi
  return 0
}

coverage_increment_enforce() {
  # 增量覆盖率判据（业主 2026-12-22 明示批准；S5 触发）：**本次改动的生产代码**
  # 新增区域覆盖须 ≥ COV_INCR_THRESHOLD。
  #
  # 为什么需要它（判据设计的根据，不是借口）：
  #   整体阈值 94% 是**全仓平均**。既有代码各文件差异极大（runtime/installer.rs
  #   既有部分 75.44%、cli/tui_session.rs 88.8%），任何在这类文件上新增实现的切片
  #   都会被分母拖到 94% 以下——即使新增代码本身接近满覆盖。整体阈值因此会惩罚
  #   正确行为；而本判据直接度量**本切片自己的责任面**，既不放水也不冤枉。
  #
  # 与整体判据**同口径**（不是另立一套）：
  #   · 计入面：整体判据同一文件集合（`--summary-only` 产出 ⇒ 排除清单已生效）；
  #   · 区域：llvm-cov region-entry，且落在本次新增/改动行区间内；
  #   · 生产代码：排除 `mod tests` 之后的测试代码（测试覆盖自身不算产品覆盖）。
  #
  # fail-closed：取不到基线/取不到 segment/取不到 diff ⇒ FAIL（不因"无从判定"而放行）。
  #
  # $1 = 带 segment 的完整 report JSON（`report --json`，**不能**加 --summary-only——
  #      该旗标会裁掉 segments，见下方 guard）；
  # $2 = 同源 `--summary-only` JSON（提供整体判据的文件集合）。
  local seg_json="$1" so_json="$2" base_ref="${COV_INCR_BASE_REF:-origin/main}"
  if [ ! -s "$seg_json" ] || [ ! -s "$so_json" ]; then
    printf 'coverage: **fail-closed**：增量判据缺数据（seg=%s so=%s）→ FAIL\n' "$seg_json" "$so_json"
    return 1
  fi
  # guard：带 segment 的 JSON 里必须真有 segments，否则说明调用方传错了文件
  # （例如误用 --summary-only）⇒ 判据会恒判 0/0，必须在此拦截而不是静默通过。
  if ! grep -q '"segments"' "$seg_json"; then
    printf 'coverage: **fail-closed**：增量判据数据源无 segments（误用 --summary-only？）→ FAIL\n'
    return 1
  fi
  local base
  if ! base="$(git -C "$ROOT_DIR" merge-base "$base_ref" HEAD 2>/dev/null)" || [ -z "$base" ]; then
    printf 'coverage: **fail-closed**：增量判据取不到基线（%s）→ FAIL\n' "$base_ref"
    return 1
  fi
  local py_out rc
  py_out="$(python3 - "$ROOT_DIR" "$seg_json" "$so_json" "$base" <<'PY'
import json, re, subprocess, sys
root, seg_p, so_p, base = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
seg = json.load(open(seg_p))
so = json.load(open(so_p))
# 计入面 = 整体判据的文件集合（排除清单已由 --summary-only 生效）。
counted = {f['filename'] for f in so['data'][0]['files']}
diff = subprocess.run(
    ["git", "-C", root, "diff", "-U0", base, "--", "crates/*/src/*.rs"],
    capture_output=True, text=True).stdout
hunks, cur = {}, None
for line in diff.splitlines():
    if line.startswith("+++ b/"):
        cur = line[6:]
        hunks.setdefault(cur, [])
    elif line.startswith("@@") and cur:
        m = re.match(r"@@ -\d+(?:,\d+)? \+(\d+)(?:,(\d+))? @@", line)
        if m:
            s = int(m.group(1))
            c = int(m.group(2)) if m.group(2) else 1
            if c > 0:
                hunks[cur].append((s, s + c - 1))

def tests_start(rel):
    try:
        lines = open(root + "/" + rel, encoding="utf-8").read().splitlines()
    except OSError:
        return None
    for i, l in enumerate(lines, 1):
        if l.strip().startswith(("mod tests", "pub mod tests")):
            return i
    return None

tot = hit = 0
details = []
for f in seg['data'][0]['files']:
    fn = f['filename']
    if fn not in counted or not fn.startswith(root + "/"):
        continue
    rel = fn[len(root) + 1:]
    hs = hunks.get(rel)
    if not hs:
        continue
    ts = tests_start(rel)
    n = c = 0
    for s in (f.get('segments') or []):
        if len(s) < 5 or not s[4]:
            continue
        ln = s[0]
        if ts and ln >= ts:      # 测试代码不计入产品覆盖
            continue
        if any(a <= ln <= b for a, b in hs):
            n += 1
            if s[2] > 0:
                c += 1
    if n:
        tot += n
        hit += c
        details.append((rel, c, n, 100.0 * c / n))
if tot == 0:
    # 无新增生产区域（纯文档/纯测试改动）⇒ 判据不适用，明确打印后放行。
    print("NO_ADDED_PROD_REGIONS")
    sys.exit(0)
# 最差文件先列，便于定位。
details.sort(key=lambda d: d[3])
for rel, c, n, p in details:
    print("FILE %.2f %d/%d %s" % (p, c, n, rel))
print("TOTAL %.2f %d/%d" % (100.0 * hit / tot, hit, tot))
PY
)" || rc=$?
  if [ "${rc:-0}" -ne 0 ]; then
    printf 'coverage: **fail-closed**：增量判据计算失败（python/git）→ FAIL\n'
    return 1
  fi
  case "$py_out" in
    *NO_ADDED_PROD_REGIONS*)
      printf 'coverage: 增量判据不适用（本次无新增生产区域）✓\n'
      return 0 ;;
  esac
  local total_line pct
  total_line="$(printf '%s\n' "$py_out" | grep '^TOTAL ' | head -1)"
  pct="$(printf '%s' "$total_line" | cut -d' ' -f2)"
  case "$pct" in
    '' | *[!0-9.]*) printf 'coverage: **fail-closed**：增量判据数值不可解析（%s）→ FAIL\n' "$total_line"; return 1 ;;
  esac
  printf '%s\n' "$py_out" | grep '^FILE ' | while read -r _tag p _cov rel; do
    printf 'coverage:   新增生产区域 %s%%  %s\n' "$p" "$rel"
  done
  if ! awk -v v="$pct" -v m="$COV_INCR_THRESHOLD" 'BEGIN { exit !(v + 0 >= m + 0) }'; then
    printf 'coverage: **新增生产代码区域覆盖 %s%% < 下限 %s%% → FAIL**\n' "$pct" "$COV_INCR_THRESHOLD"
    return 1
  fi
  printf 'coverage: 新增生产代码区域覆盖 %s%%（下限 %s%%）✓\n' "$pct" "$COV_INCR_THRESHOLD"
  return 0
}

# T5-C 口径（**唯一构造点**，#225 重试复用同一函数——「怎么清」只在一处算）：
#   每次测量只含本源码版本的本次运行 ⇒ 测试跑前清 profraw/profdata。
#   T5-E：fresh worktree 无此目录时 `find` rc=1 = 无事可清，不是失败（先 mkdir -p）。
coverage_reset_profraw() {
  mkdir -p target/llvm-cov-target
  find target/llvm-cov-target -maxdepth 1 \( -name '*.profraw' -o -name '*.profdata' \) -delete 2>&1
}

run_coverage() {
  local out_dir="${ROOT_DIR}/target/coverage"
  local regex run_log json_file html_log  # TG-5（**唯一构造点**）：排除清单构造在**两个分支共用**（复用分支也要同一清单作用于阈值数据源，
  #   否则复用路径与主路径口径分裂）。构造失败（空分支）必须**阻断门禁**，不得落入「空集」分支而继续。
  regex="$(coverage_ignore_regex)" || {
    printf 'coverage: **fail-closed**：排除清单非法（见上）→ FAIL\n'
    return 1
  }
  # M2（#170）：**复用路径**（显式 opt-in，绝不自动）。调用方传入已产出的 JSON+指纹 sidecar；
  #   `coverage_reuse_check` 判定通过 ⇒ 跳过插桩测试（约省 4–5 分钟），走同一 `file` 模式判据
  #   （**同一判据**，不是跳过门禁：阈值/扫描面断言照跑）。判定失败 ⇒ **fail-closed 直接 FAIL，
  #   不回退重跑**（回退=复用守卫形同虚设，R3）。
  if [ -n "${GATE_COVERAGE_JSON_REUSE:-}" ]; then
    # 注意：不能在同一 `local` 行内互相引用——`set -u` 下 `${reuse_json%.json}` 会
    # 在赋值前展开 ⇒ unbound variable（实测抓到）。拆两行。
    local reuse_json="${GATE_COVERAGE_JSON_REUSE}"
    local reuse_sha="${GATE_COVERAGE_SHA_REUSE:-${reuse_json%.json}.src.sha}"
    if coverage_reuse_check "$reuse_json" "$reuse_sha" && [ "$(basename "$reuse_json")" = "coverage.json" ]; then
      printf 'coverage: M2 复用生效（%s；指纹一致，本机跑过完整插桩）\n' "$reuse_json"
      mkdir -p "$out_dir"
      printf '%s' "$(cat "$reuse_json")" > "${out_dir}/coverage.json"
      coverage_enforce_thresholds "$regex" file "${out_dir}/coverage.json" || return 1
      "${SCRIPT_DIR}/check-coverage-ignore.sh" || return 1
      printf 'coverage: M2 复用完成（未重跑插桩测试；JSON 与阈值同源）\n'
      return 0
    else
      printf 'coverage: **fail-closed**：GATE_COVERAGE_JSON_REUSE=%s 复用前提不成立（见上）→ FAIL\n' "$GATE_COVERAGE_JSON_REUSE"
      return 1
    fi
  fi
  rm -rf "$out_dir"
  mkdir -p "$out_dir"
  run_log="$(gate_log coverage-run)"
  html_log="$(gate_log coverage-html)"
  json_file="${out_dir}/coverage.raw.json"
  printf 'coverage: 排除清单有效正则 = [%s]（载体 scripts/coverage-ignore.txt；Issue #4 §4.4）\n' "${regex:-<空>}"
  # **#169 T5-C 修（测量污染）**：`llvm-cov` 把 `target/llvm-cov-target/` 下**所有**
  #   profraw 合并进本次结果 ⇒ 历史运行会污染测量（实测 591 个旧 profraw 时
  #   分母膨胀到 104881、覆盖率跌到 88.96% 假值）。因此**每次测量前清理**。
  #   ★ T5-E 修（fresh-worktree 边界）：目录不存在（首次运行/新 worktree）时
  #   `find` 以 rc=1 报「No such file or directory」——那是**无事可清**，不是失败；
  #   先建目录再清理，保持 fail-closed 语义只对「真删不掉」生效。
  # profraw 合并进本次结果。若不清理，历次运行（含不同源码版本、变异实验）的残留会累积
  # ⇒ 分母按并集膨胀、未覆盖行暴涨。实测：累积 591 个 profraw 时分母 99141 → 104881、
  # 覆盖率被压到 **88.96%（假值）**；连跑两次即从 158 涨到 226。
  # 清理 profraw/profdata ⇒ 每次测量只含本源码版本的本次运行（口径可复现）。
  # T5-E：先 `mkdir -p`（fresh worktree 无此目录时 `find` rc=1 ⇒ 误 fail-closed）。
  mkdir -p target/llvm-cov-target
  # **插桩产物新鲜度守卫**（详见 coverage_artifacts_fresh 注释）：
  #   源码面指纹一致 ⇒ 复用（省重建）；不一致/无标记 ⇒ `llvm-cov clean --workspace` 后重建。
  #   ★ 这一步与下面的 profraw 清理**不可互相替代**：profraw 清理只治「多次运行的计数累积」，
  #     治不了「debug/deps 里旧源码版本编译出的插桩二进制被 report 一并纳入映射面」。
  local clean_log
  clean_log="$(gate_log coverage-clean)"
  if coverage_artifacts_fresh; then
    printf 'coverage: 插桩产物新鲜（源码面指纹一致）⇒ 复用现有产物，不重建\n'
  else
    printf 'coverage: 插桩产物陈旧/缺失 ⇒ `cargo llvm-cov clean --workspace` 后重建\n'
    if ! gate_run "$clean_log" cargo llvm-cov clean --workspace; then
      printf 'coverage: **fail-closed**：清理陈旧插桩产物失败（stderr/日志 %s）→ FAIL\n' "$clean_log"
      gate_log_tail "$clean_log"
      return 1
    fi
    mkdir -p target/llvm-cov-target
    # 清理后标记作废：本次测试成功后重新落盘（失败则下次仍判「陈旧」⇒ 继续重建）。
    rm -f "$(coverage_artifacts_stamp_path)"
  fi
  if ! coverage_reset_profraw; then
    printf 'coverage: **fail-closed**：清理旧 profraw 失败（见上）→ FAIL\n'
    return 1
  fi
  # **#167 T2 单遍化**：只跑**一遍**测试（`--no-report` 产 fresh profraw），随后
  # `report` 两次读同一份 profdata 分别出 JSON 与 HTML。
  #
  # 旧实现跑两遍全量测试（`--html` 一遍 + 阈值判定 `--json` 一遍），实测 110–115s，
  # 紧贴 `bash` 工具 120s 上限 ⇒ 并行负载下必然越过（Issue #167 E1/E2 悬崖）。
  # `report` 复用 profdata 实测各 0s，且两路读**同一 profdata** ⇒ 口径天然同源
  # （旧注释担心的「report 读 stale profraw」不成立：紧接 `--no-report` 之后调用，
  #  其读的正是刚写入的 `target/llvm-cov-target/`）。
  #
  # **#167 T1**：stderr 落日志（`2>log`），不再 `2>/dev/null` —— 卡住时
  # `Blocking waiting for file lock` 必须留痕（Issue #167 E3）。
  if [ -n "$regex" ]; then
    gate_run_cov_tests "$run_log" cargo llvm-cov --workspace --lib --tests --no-report --ignore-filename-regex "$regex" || {
      printf 'coverage: 测试/插桩失败（stderr 下方；完整日志 %s）→ FAIL\n' "$run_log"
      gate_log_tail "$run_log"
      return 1
    }
  else
    printf 'coverage: 排除清单为空集 → 不传 --ignore-filename-regex（避免空正则匹配全部文件）\n'
    gate_run_cov_tests "$run_log" cargo llvm-cov --workspace --lib --tests --no-report || {
      printf 'coverage: 测试/插桩失败（stderr 下方；完整日志 %s）→ FAIL\n' "$run_log"
      gate_log_tail "$run_log"
      return 1
    }
  fi
  # 插桩测试成功 ⇒ 记录本次产物对应的源码面指纹（新鲜度守卫的另一半）。
  #   失败路径提前 return，不落标记 ⇒ 下次仍判陈旧 ⇒ 继续重建（方向正确）。
  coverage_write_artifacts_stamp
  # 出数：同一份 profdata ⇒ JSON（判定用）与 HTML（人看）口径一致。
  if [ -n "$regex" ]; then
    gate_run "$html_log" cargo llvm-cov report --json --summary-only --output-path "$json_file" --ignore-filename-regex "$regex" || {
      printf 'coverage: **fail-closed**：report --json 失败（日志 %s）→ FAIL\n' "$html_log"
      gate_log_tail "$html_log"
      return 1
    }
    gate_run "$html_log" cargo llvm-cov report --html --output-dir "$out_dir" --ignore-filename-regex "$regex" || {
      printf 'coverage: report --html 失败（日志 %s）→ FAIL\n' "$html_log"
      gate_log_tail "$html_log"
      return 1
    }
  else
    gate_run "$html_log" cargo llvm-cov report --json --summary-only --output-path "$json_file" || {
      printf 'coverage: **fail-closed**：report --json 失败（日志 %s）→ FAIL\n' "$html_log"
      gate_log_tail "$html_log"
      return 1
    }
    gate_run "$html_log" cargo llvm-cov report --html --output-dir "$out_dir" || {
      printf 'coverage: report --html 失败（日志 %s）→ FAIL\n' "$html_log"
      gate_log_tail "$html_log"
      return 1
    }
  fi
  if [ ! -f "${out_dir}/html/index.html" ]; then
    printf 'coverage: 报告未落盘（期望 %s/html/index.html；日志 %s）\n' "$out_dir" "$html_log"
    gate_log_tail "$html_log"
    return 1
  fi
  printf 'coverage: 报告已落盘 target/coverage/html/index.html（单遍测试：JSON+HTML 同源 profdata）\n'
  # 汇总数字打印（读同一份 profdata；stderr 落日志）
  if [ -s "$json_file" ]; then
    # 人看的逐文件表：`report` 缺省即 text 表（**不能**加 `--summary-only`——该旗标仅可与
    # --json/--lcov/--cobertura 同用，旧写法恒失败并打印「汇总数字打印失败」，实测已复现）。
    gate_run "$html_log" cargo llvm-cov report || printf 'coverage: 警告：逐文件表打印失败（日志 %s）\n' "$html_log"
  fi
  # TG-4：阈值强制 + 缺仪器 fail-closed（`file` 模式：读单遍 JSON，不重跑测试）
  coverage_enforce_thresholds "$regex" file "$json_file" || return 1
  # 增量判据（业主 2026-12-22 批准）：另产出**带 segment** 的 report JSON，
  # 配合上面同一份 `--summary-only` JSON 定「计入面」，度量本次改动的生产代码覆盖。
  #   必须在整体判据**之后**：整体判据先守住全仓下限，本判据守本切片责任面。
  #   ⚠ `report --json`（不加 --summary-only）才会带 segments，但**不会**应用排除清单；
  #     因此文件集合取自上面的 `$json_file`（--summary-only 产物，已应用清单）。
  local seg_json="${out_dir}/coverage.segments.json"
  if [ -n "$regex" ]; then
    gate_run "$html_log" cargo llvm-cov report --json --output-path "$seg_json" --ignore-filename-regex "$regex" || {
      printf 'coverage: **fail-closed**：report --json（带 segment）失败（日志 %s）→ FAIL\n' "$html_log"
      gate_log_tail "$html_log"
      return 1
    }
  else
    gate_run "$html_log" cargo llvm-cov report --json --output-path "$seg_json" || {
      printf 'coverage: **fail-closed**：report --json（带 segment）失败（日志 %s）→ FAIL\n' "$html_log"
      gate_log_tail "$html_log"
      return 1
    }
  fi
  coverage_increment_enforce "$seg_json" "$json_file" || return 1
  if rustc --version 2>&1 | grep -q nightly; then
    printf 'coverage: 工具链为 nightly，可用 --branch 取分支覆盖（本门禁默认不加该参数）\n'
  else
    printf 'coverage: 提示：当前工具链非 nightly，**分支覆盖数据不可用**（-Z coverage-options=branch 仅 nightly）\n'
    printf '          → 本门禁只产出 行/区域/函数 覆盖；分支阈值口径待业主裁定（Issue #4 风险记录）\n'
  fi
  "${SCRIPT_DIR}/check-coverage-ignore.sh" || return 1
  return 0
}

probe_conformance() {
  local missing=0 case_dir="${ROOT_DIR}/crates/protocol/tests/conformance" n
  for n in 1 2 3 4 5 6; do
    if ! find "$case_dir" -type f -name "c-${n}-*.rs" 2>/dev/null | head -n 1 | grep -q .; then
      printf '一致性用例 C-%s 缺失（约定路径：crates/protocol/tests/conformance/c-%s-*.rs）\n' "$n" "$n"
      missing=1
    fi
  done
  [ "$missing" -eq 0 ] || return 1
  printf '一致性用例集 C-1~C-6 齐备（crates/protocol/tests/conformance/）\n'
  return 0
}

run_conformance() {
  # 超时包装（ADR-214 同族）：conformance 也是 `gate.sh all` 的一员，此前**裸跑** cargo
  # ⇒ 调用方被强杀时测试二进制会孤儿化。与 `run_unit` 同口径（run-with-timeout + 整组回收）。
  "${SCRIPT_DIR}/run-with-timeout.sh" "$GATE_CMD_TIMEOUT" cargo test --workspace --test conformance
}

probe_smoke() {
  if [ -x "${SCRIPT_DIR}/smoke.sh" ]; then
    printf '冒烟脚本存在：scripts/smoke.sh\n'
    return 0
  fi
  printf '冒烟脚本缺失：scripts/smoke.sh（须实现 Epic §4.11 的冒烟断言点）\n'
  return 1
}

run_smoke() {
  "${SCRIPT_DIR}/smoke.sh"
}

probe_perf() {
  local missing=0
  if [ ! -x "${SCRIPT_DIR}/perf.sh" ]; then
    printf '测量 harness 入口缺失：scripts/perf.sh\n'
    missing=1
  fi
  if ! dir_has_files "bench"; then
    printf '四类指标 harness 目录缺失或为空：bench/（首事件延迟 / 事件吞吐 / 取消时效 / 并发客户端，Epic §4.11）\n'
    missing=1
  fi
  [ "$missing" -eq 0 ] || return 1
  printf '测量 harness 齐备：scripts/perf.sh + bench/\n'
  return 0
}

run_perf() {
  "${SCRIPT_DIR}/perf.sh"
}

probe_e2e() {
  local missing=0
  if [ ! -x "${SCRIPT_DIR}/e2e.sh" ]; then
    printf '端到端脚本缺失：scripts/e2e.sh\n'
    missing=1
  fi
  if ! dir_has_files "tests/e2e"; then
    printf '端到端用例目录缺失或为空：tests/e2e/（须含目标文件 diff 断言）\n'
    missing=1
  fi
  [ "$missing" -eq 0 ] || return 1
  printf '端到端资产齐备：scripts/e2e.sh + tests/e2e/\n'
  return 0
}

run_e2e() {
  "${SCRIPT_DIR}/e2e.sh"
}

probe_ci_check() {
  printf '无需外部产物（gate.sh 自带固定检查）\n'
  return 0
}

run_ci_check() {
  local rc=0 spec path label spec_list
  printf 'ci-check: 7 类已知 CI 路径逐一断言不存在（Issue #4 AC-5 / R1）\n'
  spec_list=".github/workflows|1/7 .gitlab-ci.yml|2/7 .circleci|3/7 .travis.yml|4/7 azure-pipelines.yml|5/7 .buildkite|6/7 Jenkinsfile|7/7 .azure-pipelines.yml|变体"
  for spec in $spec_list; do
    path="${spec%%|*}"
    label="${spec##*|}"
    if [ -e "${ROOT_DIR}/${path}" ]; then
      printf '  [FAIL] 存在 CI 配置：%s（%s）→ 违反 R1（禁止 GitHub Actions / 任何托管 CI）\n' "$path" "$label"
      rc=1
    else
      printf '  [ OK ] 不存在：%s（%s）\n' "$path" "$label"
    fi
  done

  printf 'allow 清单检查（Issue #4 §4.5：骨架期允许，M1a 收口时必须为空）\n'
  local rs_files allow_count=0 todo_count=0 unpaired=0 f has_allow has_todo
  rs_files="$(git ls-files -co --exclude-standard -- '*.rs' 2>/dev/null | sort)"
  if [ -z "$rs_files" ]; then
    rs_files="$(find . -name '*.rs' -not -path './target/*' -not -path './.git/*' -not -path './.pi/*' 2>/dev/null | sed -e 's|^\./||' | sort)"
  fi
  # S7 finding #1（minor）修复：两级来源皆空 → fail-closed（防 strict 模式空转假绿）
  if [ -z "$rs_files" ]; then
    printf '  [FAIL] 未发现任何 .rs 文件（清单来源异常：git ls-files 与 find 均为空）→ fail-closed\n'
    rc=1
  fi
  while IFS= read -r f; do
    [ -n "$f" ] || continue
    has_allow=0
    has_todo=0
    # 属性侧：**锚定为真实属性行**（Issue #67 · TT-5 修法；§18 假阳回归锁）。
    #   原实现用**未锚定子串** `grep -q -F` ⇒ **文档注释里“提到”该字符串**也会被当成真属性。
    #   实测假阳：`crates/protocol/src/lib.rs:9` 的注释（TT-2 删属性时留下的说明）⇒ has_allow=1
    #   而无 TODO ⇒ 误判“标注不成对” ⇒ 干净树上 ci-check rc=1（§18 已登记）。
    grep -qE '^[[:space:]]*#!\[allow\(dead_code\)\]' "$f" && has_allow=1
    # TODO 侧：**保持子串匹配（故意不锚定）** —— `TODO(remove-allow)` 本身就是**注释约定**，
    #   其载体是任意注释形式（`//` / `//!` / `///` 前缀 + 续行），不构成可锚定的代码构造；
    #   硬把两侧做成“对称锚定”会**漏检**合法的配对标记 ⇒ 削弱 M1a 收口判据。
    grep -q -F 'TODO(remove-allow)' "$f" && has_todo=1
    if [ "$has_allow" -eq 1 ]; then
      allow_count=$((allow_count + 1))
      printf '  ALLOW-LIST  %s\n' "$f"
    fi
    [ "$has_todo" -eq 1 ] && todo_count=$((todo_count + 1))
    if [ "$has_allow" -ne "$has_todo" ]; then
      unpaired=$((unpaired + 1))
      printf '  [FAIL] 标注不成对：%s（#![allow(dead_code)]=%s / TODO(remove-allow)=%s）\n' "$f" "$has_allow" "$has_todo"
      rc=1
    fi
  done <<EOF
${rs_files}
EOF
  printf '  ALLOW-LIST  files=%s  todo_marker=%s  unpaired=%s\n' "$allow_count" "$todo_count" "$unpaired"
  if [ "${GATE_ALLOW_LIST_STRICT:-0}" = "1" ] && [ "$allow_count" -ne 0 ]; then
    printf '  [FAIL] GATE_ALLOW_LIST_STRICT=1：allow 清单必须为空（M1a 收口判据，Issue #4 §4.5）\n'
    rc=1
  else
    printf '  ALLOW-LIST  status=informational（设 GATE_ALLOW_LIST_STRICT=1 可强制为空）\n'
  fi
  return "$rc"
}

# -------------------------------------------------------------------- 调度器
probe_standard() {
  local map="${STANDARD_MAP:-${ROOT_DIR}/scripts/standard-map.txt}" chk="${ROOT_DIR}/scripts/check-standard-drift.sh" n
  local src dst total missing
  [ -f "$map" ] || {
    printf '缺少映射表 scripts/standard-map.txt\n'
    return 1
  }
  [ -s "$map" ] || {
    printf '映射表为空 scripts/standard-map.txt\n'
    return 1
  }
  [ -x "$chk" ] || {
    printf '漂移检查脚本不可执行 scripts/check-standard-drift.sh\n'
    return 1
  }
  # #57 AC-4：静态守卫必须存在且可执行（防静默删除）
  [ -x "${ROOT_DIR}/scripts/check-no-global-writes.sh" ] || {
    printf '静态守卫不可执行 scripts/check-no-global-writes.sh（#57 AC-4）\n'
    return 1
  }
  # ★开源检出守卫：本门禁的判据是「仓库真源 ↔ 全局安装物」同步，真源是内部流程文档
  #   （docs/agents/**、.pi/agents/*），不随开源仓库分发。真源缺席 ⇒ 判据不满足 ⇒
  #   not_implemented（三态语义：显式可见、不被读作通过，也不把开源检出判成 failed）。
  total=0
  missing=0
  while IFS=$'\t' read -r src dst; do
    case "$src" in '' | '#'*) continue ;; esac
    total=$((total + 1))
    [ -e "${ROOT_DIR}/${src}" ] || missing=$((missing + 1))
  done <"$map"
  if [ "$missing" -gt 0 ]; then
    printf '映射真源缺失 %s/%s 条（内部流程文档不随开源仓库分发）→ 判据不满足\n' "$missing" "$total"
    return 1
  fi
  n="$(grep -cvE '^[[:space:]]*(#|$)' "$map" || true)"
  if [ "${n:-0}" -lt 1 ]; then
    printf '映射表无有效条目 → fail-closed\n'
    return 1
  fi
  printf '映射条目 %s 条；全局目录 %s\n' "$n" "${PI_AGENT_DIR:-$HOME/.pi/agent}"
  return 0
}

run_standard() {
  # M1（S7）：漂移检查的覆盖数必须等于映射条目数，否则 fail-closed
  # （防"末行被静默跳过 → probe 说有 N 条、实际只查 N-1 个"的假绿）
  local map expect out rc got
  map="${STANDARD_MAP:-${ROOT_DIR}/scripts/standard-map.txt}"
  expect="$(grep -cvE '^[[:space:]]*(#|$)' "$map" || true)"
  out="$("${ROOT_DIR}/scripts/check-standard-drift.sh" 2>&1)"
  rc=$?
  printf '%s\n' "$out"
  [ "$rc" -eq 0 ] || return "$rc"
  got="$(printf '%s\n' "$out" | sed -n 's/.*OK（\([0-9]*\) 个文件.*/\1/p')"
  if [ "${got:-}" != "${expect:-}" ]; then
    printf '  [FAIL] 覆盖数不一致：映射条目 %s，实际检查 %s → fail-closed\n' "${expect:-?}" "${got:-?}"
    return 1
  fi
  # #57 AC-4：静态守卫（不写全局标准目录）——退出码语义 0/1/2，任一非 0 即门禁失败
  out="$("${ROOT_DIR}/scripts/check-no-global-writes.sh" 2>&1)"
  rc=$?
  printf '%s\n' "$out"
  [ "$rc" -eq 0 ] || return "$rc"
  return 0
}

probe_locale_robust() {
  local s="${SCRIPT_DIR}/check-locale-robust.sh"
  if [ ! -f "$s" ]; then
    printf '门禁脚本缺失：scripts/check-locale-robust.sh（Issue #43；须含扫描器 + 负例，且自身在扫描范围内）\n'
    return 1
  fi
  printf '门禁脚本就绪：scripts/check-locale-robust.sh（扫描器含自身、不豁免；含负例自测）\n'
  return 0
}

run_locale_robust() {
  bash "${SCRIPT_DIR}/check-locale-robust.sh"
}

probe_mapping() {
  local s="${SCRIPT_DIR}/check-ac-tc-mapping.sh"
  if [ ! -f "$s" ]; then
    printf '门禁脚本缺失：scripts/check-ac-tc-mapping.sh（T11 #84；AC-9-2）\n'
    return 1
  fi
  # ★开源检出守卫：AC↔TC 映射矩阵本体在 docs/tasks/issue-3.md（内部任务台账，不随
  #   开源仓库分发）。台账缺席 ⇒ 判据不满足 ⇒ not_implemented（三态语义：显式可见，
  #   不被读作通过，也不把开源检出判成 failed）。
  if [ ! -f "${ROOT_DIR}/docs/tasks/issue-3.md" ]; then
    printf '映射矩阵台账缺失：docs/tasks/issue-3.md（内部任务台账不随开源仓库分发）→ 判据不满足\n'
    return 1
  fi
  printf '门禁脚本就绪：scripts/check-ac-tc-mapping.sh（每 AC ≥1 用例 + 负例自检）\n'
  return 0
}

run_mapping() {
  bash "${SCRIPT_DIR}/check-ac-tc-mapping.sh" || return 1
  # R3 反假守卫（ADR-201）：注释写「负例自检必跑」但此前**没有任何自动路径调它**
  #   ⇒ 判定通过后补跑 `--self-negative`（秒级），否则判据可以退化成恒真而不被发觉。
  #   开关 `GATE_SELF_TEST`：默认 1（gate.sh all / 单门禁都跑）；
  #   轻轨按 classify 只在「判据脚本自身改动」时置 1（见 classify-change.sh）。
  [ "${GATE_SELF_TEST:-1}" = "1" ] || return 0
  bash "${SCRIPT_DIR}/check-ac-tc-mapping.sh" --self-negative
}

probe_i18n() {
  local s="${SCRIPT_DIR}/check-i18n-hardcoded.py"
  if [ ! -f "$s" ]; then
    printf '门禁脚本缺失：scripts/check-i18n-hardcoded.py（Epic #169 §4.2；裸中文基线棘轮）\n'
    return 1
  fi
  printf '门禁脚本就绪：scripts/check-i18n-hardcoded.py（受管 .rs 扫描 + 基线棘轮 fail-closed）\n'
  return 0
}

run_i18n() {
  python3 "${SCRIPT_DIR}/check-i18n-hardcoded.py" || return 1
  # R3 反假守卫（ADR-201）：同 run_mapping——此前 `--self-test` 被标注「必跑」但无人调。
  #   ⚠ 自检耗时 ~30s（主判定也 ~30s）⇒ 默认 1，但轻轨仅在判据脚本自身改动时置 1。
  [ "${GATE_SELF_TEST:-1}" = "1" ] || return 0
  python3 "${SCRIPT_DIR}/check-i18n-hardcoded.py" --self-test
}

execute_gate() {
  local gate="$1" fn_id probe_out probe_rc
  fn_id="${gate//-/_}"
  probe_out="$(probe_${fn_id})"
  probe_rc=$?

  if [ "$probe_rc" -ne 0 ]; then
    NOT_IMPLEMENTED=$((NOT_IMPLEMENTED + 1))
    printf 'NOT IMPLEMENTED: %s 缺失: %s\n' "$gate" "$(gate_criteria "$gate")"
    if [ -n "$probe_out" ]; then
      printf '%s\n' "$probe_out" | while IFS= read -r line; do
        printf '  - 缺失项: %s\n' "$line"
      done
    fi
    printf '  判据来源: Issue #4 §4.3；测量规格唯一真相源: Epic #3 §4.11\n'
    return 1
  fi

  if [ -n "$probe_out" ]; then
    printf '%s\n' "$probe_out" | while IFS= read -r line; do
      printf '  · %s\n' "$line"
    done
  fi
  printf '[RUN ] %s（判据已满足）\n' "$gate"
  if "run_${fn_id}"; then
    PASSED=$((PASSED + 1))
    printf '[PASS] %s\n' "$gate"
    return 0
  fi
  FAILED=$((FAILED + 1))
  printf '[FAIL] %s（判据已满足但执行失败，与 not_implemented 区分）\n' "$gate"
  return 1
}

print_summary() {
  printf 'GATE SUMMARY  passed=%s failed=%s not_implemented=%s\n' "$PASSED" "$FAILED" "$NOT_IMPLEMENTED"
}

# 门禁收尾：回收测试残留的孤儿进程（ADR-212）。
#   放在 `GATE SUMMARY` **之后**：negative-tests.sh / release-gate.sh 都按
#   `grep '^GATE SUMMARY' | tail -1` 取摘要行，清扫输出必须排在摘要之后才不污染解析。
#   清扫失败只告警、**不改门禁结论**（它不是判据，是卫生）。
#   开关 `GATE_SWEEP_ORPHANS=0` 可关（默认 1）。
sweep_orphans_after_gate() {
  [ "${GATE_SWEEP_ORPHANS:-1}" = "1" ] || return 0
  local script="${SCRIPT_DIR}/sweep-orphans.sh"
  [ -f "${script}" ] || return 0
  if ! bash "${script}" >/dev/null 2>&1; then
    printf 'gate.sh: 警告：孤儿进程清扫失败（不影响门禁结论）\n'
  fi
  return 0
}

summary_exit_code() {
  if [ "$FAILED" -ne 0 ] || [ "$NOT_IMPLEMENTED" -ne 0 ]; then
    return 1
  fi
  return 0
}

run_all() {
  local gate total
  for gate in $GATES_ALL; do
    execute_gate "$gate"
  done
  total=$((PASSED + FAILED + NOT_IMPLEMENTED))
  if [ "$total" -ne "$EXPECTED_GATE_COUNT" ]; then
    printf 'gate.sh 内部一致性失败：实际执行 %s 个门禁，期望 %s 个 → fail-closed\n' "$total" "$EXPECTED_GATE_COUNT"
    print_summary
    return 2
  fi
  print_summary
  summary_exit_code
}

run_one() {
  execute_gate "$1"
  print_summary
  summary_exit_code
}

case "${1:-}" in
all)
  ensure_fd_budget
  run_all
  rc=$?
  sweep_orphans_after_gate
  exit "${rc}"
  ;;
unit | coverage | conformance | smoke | perf | e2e | ci-check | standard | locale-robust | mapping | i18n)
  ensure_fd_budget
  run_one "$1"
  rc=$?
  sweep_orphans_after_gate
  exit "${rc}"
  ;;
'' | -h | --help)
  usage
  exit 2
  ;;
*)
  printf 'gate.sh: 未知子命令: %s\n\n' "$1"
  usage
  exit 2
  ;;
esac
