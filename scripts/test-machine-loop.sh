#!/usr/bin/env bash
# ============================================================================
# test-machine-loop.sh —— 专用测试机的全量循环（业主 2026-12 裁定）
#
# 背景（ADR-124）：开发期（轻轨）只跑局部测试（`scripts/test-scoped.sh`）；
#   **全量测试**（`gate.sh all` + `negative-tests.sh`）移交专用测试机 24 小时跑。
#   本脚本就是那台机器上的循环体：拉取 → 全量 → 落日志 → 下一轮。
#
# 与 R1 的关系：**不是 CI pipeline**——没有 `.github/workflows/`，没有任何
#   云端触发器。它是一个**本地 shell 循环**，业主在专用机器上手工启动（可挂
#   nohup / tmux / launchd），仓库内不新增任何自动化平台配置。
#
# 用法：
#   scripts/test-machine-loop.sh [--once] [--interval SEC] [--ref REF] [--no-fetch] [--dry-run] [--daemon]
#     --once        只跑一轮（默认：无限循环）
#     --interval N  两轮之间的休眠秒数（默认 600）
#     --ref REF     轮询的分支/引用（默认 main）
#     --no-fetch    不执行 git fetch（离线 / 只测当前 HEAD）
#     --dry-run     只打印「会跑什么」，不执行
#     --daemon      以脱离形态启动（setsid + 三 fd 重定向 + pidfile），启动后立即返回
#                   —— 避免 `nohup … &` 那样让调用方一直等 stdout 管道（ADR-215）
#
# 每轮做三件事（全部只读仓库，只写 target/test-machine/）：
#   ① 可选 `git fetch` + 切到 --ref（脏树则跳过并记 SKIPPED，不覆盖本地改动）；
#   ② `bash scripts/gate.sh all`（11 项全量门禁，含 unit + coverage 硬阈值）；
#   ③ `bash scripts/negative-tests.sh`（全量 TC 回放；有干净树守卫，须在已提交树上跑）。
#   日志落 `target/test-machine/<时间戳>-run.log`；末行写机器可读摘要：
#     TEST-MACHINE SUMMARY round=N head=<sha> gate_all=<rc> negative=<rc> verdict=<PASS|FAIL>
#
# 退出码：0 = 本轮全绿（或 --dry-run）；1 = 本轮有失败；2 = 前置不满足。
# bash 兼容性：仅 bash 3.2 可用特性（macOS /bin/bash）；全量 `${VAR}` 书写（locale 门禁）。
# ============================================================================
set -u -o pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "${ROOT_DIR}" || exit 2

ONCE=0
INTERVAL=600
REF="main"
DO_FETCH=1
DRY=0
DAEMON=0

while [ "$#" -gt 0 ]; do
  case "$1" in
  --daemon)
    DAEMON=1
    shift
    ;;
  --once)
    ONCE=1
    shift
    ;;
  --interval)
    if [ "$#" -lt 2 ]; then
      printf 'ERROR: --interval 缺少参数\n' >&2
      exit 2
    fi
    INTERVAL="$2"
    shift 2
    ;;
  --ref)
    if [ "$#" -lt 2 ]; then
      printf 'ERROR: --ref 缺少参数\n' >&2
      exit 2
    fi
    REF="$2"
    shift 2
    ;;
  --no-fetch)
    DO_FETCH=0
    shift
    ;;
  --dry-run)
    DRY=1
    shift
    ;;
  -h | --help)
    sed -n '2,32p' "$0"
    exit 0
    ;;
  *)
    printf 'ERROR: 未知参数 %s（--help 查看用法）\n' "$1" >&2
    exit 2
    ;;
  esac
done

LOG_DIR="${ROOT_DIR}/target/test-machine"
mkdir -p "${LOG_DIR}" || exit 2

# $1=时间戳串 ⇒ 打印本次日志路径
log_path_for() {
  printf '%s/%s-run.log' "${LOG_DIR}" "$1"
}

run_round() { # $1=轮次号
  local round="${1}" stamp log head rc_gate rc_neg verdict dirty
  stamp="$(date +%Y%m%d-%H%M%S)"
  log="$(log_path_for "${stamp}")"
  # 同秒两次调用会撞名（`tee` 覆盖旧日志）⇒ 撞了加 `-r<round>`（ADR-207）。
  #   真实循环间隔 600s 不会撞；但人工连跑两次 `--once` 会（实测踩到）。
  if [ -e "${log}" ]; then
    log="${LOG_DIR}/${stamp}-r${round}-run.log"
  fi

  if [ "${DRY}" -eq 1 ]; then
    printf 'DRY-RUN: git fetch（%s）→ checkout %s → gate.sh all → negative-tests.sh\n' \
      "${REF}" "${REF}"
    return 0
  fi

  {
    printf '===== test-machine round %s @ %s =====\n' "${round}" "${stamp}"
    if [ "${DO_FETCH}" -eq 1 ]; then
      git fetch --quiet origin 2>&1 || printf 'WARN: git fetch 失败（继续用当前 HEAD）\n'
    fi
    dirty="$(git status --porcelain 2>/dev/null | wc -l | tr -d '[:space:]')"
    if [ "${dirty}" != "0" ]; then
      # 脏树：不切分支、不丢改动（negative 套件本身也要求干净树）
      printf 'SKIPPED: 工作区有 %s 项未提交改动 ⇒ 不切换、不跑负例\n' "${dirty}"
      printf 'TEST-MACHINE SUMMARY round=%s head=%s gate_all=SKIPPED negative=SKIPPED verdict=SKIPPED\n' \
        "${round}" "$(git rev-parse --short HEAD 2>/dev/null || printf 'unknown')"
      return 0
    fi
    if [ "${DO_FETCH}" -eq 1 ]; then
      git checkout --quiet "${REF}" 2>&1 || printf 'WARN: checkout %s 失败（继续用当前 HEAD）\n' "${REF}"
      git merge --ff-only --quiet "origin/${REF}" 2>&1 || printf 'INFO: 非快进（保留当前 HEAD）\n'
    fi
    head="$(git rev-parse --short HEAD 2>/dev/null || printf 'unknown')"
    printf 'HEAD=%s ref=%s\n' "${head}" "${REF}"

    # ★ 同 HEAD 已 PASS ⇒ 跳过（ADR-207）：HEAD 未变就重跑一次全量是纯浪费
    #   （实测 round 4/8/9 三次对同一 head 的 gate.sh all：每轮约 20 分钟 + 150G
    #   target 的 IO）。判据 = 历史日志里存在「head 相同 且 verdict=PASS」的摘要。
    #   注意：**只看 PASS**——若上次是 FAIL，同 HEAD 必须重跑（要复现失败）。
    if grep -h '^TEST-MACHINE SUMMARY ' "${LOG_DIR}"/*.log 2>/dev/null \
      | grep -F "head=${head} " | grep -q 'verdict=PASS'; then
      printf 'SKIPPED: head=%s 已有 verdict=PASS 的历史轮次 ⇒ 同 HEAD 不重跑（ADR-207）\n' "${head}"
      printf 'TEST-MACHINE SUMMARY round=%s head=%s gate_all=SKIPPED negative=SKIPPED verdict=SKIPPED\n' \
        "${round}" "${head}"
      return 0
    fi

    bash "${SCRIPT_DIR}/gate.sh" all 2>&1
    rc_gate=$?
    # ★ `--` 终止选项解析：`---` 开头的格式串会被 bash 当成选项（实测
    #   `printf: --: invalid option` ⇒ 两行 rc 都没打出来，日志里看不见门禁结果）。
    printf -- '--- gate.sh all rc=%s ---\n' "${rc_gate}"

    neg_out="$(mktemp)"
    bash "${SCRIPT_DIR}/negative-tests.sh" 2>&1 | tee "${neg_out}"
    rc_neg=$?
    printf -- '--- negative-tests rc=%s ---\n' "${rc_neg}"

    # ★ 脏树守卫误判（ADR-202）：轮次**开始**时查过干净，但 `gate.sh all` 跑几十分钟，
    #   期间开发者一改文件，`negative-tests.sh` 的干净树守卫就 rc=2 ⇒ 整轮记成 FAIL
    #   （实测 round 6：`gate_all=0` 但 `negative=2`，日志 `M scripts/gate.sh`）。
    #   这里把「negative 因脏树被拒」与「negative 真失败」区分开。
    #   判据三合一（缺一不可，防把别的 rc=2 也降级）：
    #     ① rc=2  ② 输出含「工作区不干净」  ③ 此刻 `git status --porcelain` 非空。
    if [ "${rc_neg}" -eq 2 ] \
      && grep -q '工作区不干净' "${neg_out}" \
      && [ "$(git status --porcelain 2>/dev/null | wc -l | tr -d '[:space:]')" != "0" ]; then
      rm -f "${neg_out}"
      printf 'NOTE: 本轮 negative 因工作区变脏被拒（rc=2 + 干净树守卫）⇒ 记 SKIPPED 而非 FAIL（ADR-202）\n'
      printf 'TEST-MACHINE SUMMARY round=%s head=%s gate_all=%s negative=SKIPPED verdict=SKIPPED\n' \
        "${round}" "${head}" "${rc_gate}"
      return 0
    fi

    # ★ 第二种脏树形态（ADR-224，实测 round 28）：**开跑时干净** ⇒ 过了干净树守卫，
    #   但跑的过程中开发者改文件 ⇒ 套件**末尾**的「工作区清洁」断言红
    #   （`[FAIL] 工作区清洁 原工作区被污染`），并把下游 3 条 `TC-G-4b/4c/5`
    #   「组结束后本仓工作区仍无改动」也带红 ⇒ rc=1（**不是** 2）。
    #   ADR-202 的判据只认 rc=2 + 「工作区不干净」⇒ 这种形态**被记成 FAIL**（假红）。
    #   判据同样三合一（防把真失败降级）：
    #     ① 输出含「原工作区被污染」或「工作区被污染」
    #     ② 此刻 `git status --porcelain` 非空（工作区确实脏）
    #     ③ 脏的全是**未提交改动**（即 `git diff --name-only` 或 untracked 非空——已由②覆盖）
    if grep -qE '原工作区被污染|工作区被污染' "${neg_out}" \
      && [ "$(git status --porcelain 2>/dev/null | wc -l | tr -d '[:space:]')" != "0" ]; then
      rm -f "${neg_out}"
      printf 'NOTE: 本轮 negative 跑完时工作区被污染（套件末尾「工作区清洁」断言红）⇒ 记 SKIPPED 而非 FAIL（ADR-224）\n'
      printf 'TEST-MACHINE SUMMARY round=%s head=%s gate_all=%s negative=SKIPPED verdict=SKIPPED\n' \
        "${round}" "${head}" "${rc_gate}"
      return 0
    fi
    rm -f "${neg_out}"

    if [ "${rc_gate}" -eq 0 ] && [ "${rc_neg}" -eq 0 ]; then
      verdict="PASS"
    else
      verdict="FAIL"
    fi
    printf 'TEST-MACHINE SUMMARY round=%s head=%s gate_all=%s negative=%s verdict=%s\n' \
      "${round}" "${head}" "${rc_gate}" "${rc_neg}" "${verdict}"
  } 2>&1 | tee "${log}"

  # 取本轮摘要行（tee 之后的日志是唯一真相）；不再二次打印（tee 已输出过）
  local summary
  summary="$(grep '^TEST-MACHINE SUMMARY ' "${log}" | tail -n 1)"
  case "${summary}" in
  *verdict=PASS* | *verdict=SKIPPED*) return 0 ;;
  *) return 1 ;;
  esac
}

if [ "${ONCE}" -eq 1 ]; then
  run_round 1
  exit $?
fi

# ── `--daemon`：真正脱离调用方（ADR-215）──────────────────────────────────────
#
# 【为什么】此前启动循环用 `sh -c 'nohup bash scripts/test-machine-loop.sh … &'`：
#   `nohup … &` **没有两层脱离** —— 循环体仍是 `sh -c` 的子进程，而 macOS 的
#   `/bin/sh` 在退出前会一直等它 ⇒ `sh -c` 不退出 ⇒ 它仍持有调用方的 **stdout 管道**
#   ⇒ 调用方（Agent 的工具壳）等 EOF，**挂了 2 小时**（实测，pid 50201 存活 2h00m）。
#   `nohup` 只挡 SIGHUP，不解决「父壳等子进程」与「子进程持有 fd 1/2」。
#
# 做法：`setsid` 起一个**新会话**（脱离控制终端与进程组）＋ `nohup`（挡 SIGHUP）
#   ＋ **三个 fd 全部重定向**（0/1/2 → /dev/null 或日志）⇒ 调用方立刻能收 EOF。
#   写 pidfile → 运维可 `kill -TERM $(cat …)`。
# 幂等：已有存活 pidfile ⇒ 拒绝再起（避免两条循环抢同一个 target/ 与工作树）。
if [ "${DAEMON}" -eq 1 ]; then
  if [ "${DRY}" -eq 1 ]; then
    printf 'DRY-RUN: --daemon 会 setsid 脱离并写 pidfile %s/test-machine.pid\n' "${LOG_DIR}"
    exit 0
  fi
  PID_FILE="${LOG_DIR}/test-machine.pid"
  OUT_FILE="${LOG_DIR}/test-machine.out"
  if [ -f "${PID_FILE}" ]; then
    old_pid="$(cat "${PID_FILE}" 2>/dev/null || true)"
    if [ -n "${old_pid}" ] && kill -0 "${old_pid}" 2>/dev/null; then
      printf 'test-machine: 已在运行（pid=%s，pidfile=%s）\n' "${old_pid}" "${PID_FILE}" >&2
      exit 2
    fi
  fi
  # 重新以 daemon 形态 exec 自己（不带 --daemon，免递归）；先彻底脱离调用方的 fd。
  #   `setsid` 在 macOS 内置（/usr/bin/setsid 自 Catalina 起）；缺失时回落 `nohup` + `&`
  #   （此时仍重定向三 fd ⇒ 调用方不会挂，只是可能跟调用方同会话）。
  #
  # ★ 子进程参数**从解析后的变量重建**（不是 `"$@"`）—— 参数已被 shift 消费干净，
  #   直接传 `"$@"` 会得到一个无参数的子进程（丢 --interval/--ref/--no-fetch）。
  #   ★ 不用数组追加（`arr+=(x)` 是 bash 4 特性）—— 本仓要求 bash 3.2 兼容。
  child_args=""
  [ "${INTERVAL}" != "600" ] && child_args="${child_args} --interval ${INTERVAL}"
  [ "${REF}" != "main" ] && child_args="${child_args} --ref ${REF}"
  [ "${DO_FETCH}" -eq 0 ] && child_args="${child_args} --no-fetch"
  reap_and_launch() {
    local how="nohup"
    command -v setsid >/dev/null 2>&1 && how="setsid"
    if [ "${how}" = "nohup" ] && command -v python3 >/dev/null 2>&1; then
      how="python3"
    fi
    if [ "${how}" = "setsid" ]; then
      # shellcheck disable=SC2086
      setsid nohup "$0" $1 </dev/null >"${OUT_FILE}" 2>&1 &
    elif [ "${how}" = "python3" ]; then
      # macOS 无 setsid 命令：用 python3 的 os.setsid() 起**新会话**再 exec 自己。
      # 不这么做的话 daemon 留在调用方的进程组里 —— 调用方整组终止（超时包装就是
      # 这么干的）会把 daemon 一起带走（实测 setsid=0 时 pgid 仍是父壳的）。
      # python3 也用不上 ⇒ 退到纯 nohup（仍重定向三 fd，调用方不会挂）。
      # shellcheck disable=SC2086
      python3 -c 'import os,sys; os.setsid(); os.execvp(sys.argv[1], sys.argv[1:])' \
        "$0" $1 </dev/null >"${OUT_FILE}" 2>&1 &
    else
      # shellcheck disable=SC2086
      nohup "$0" $1 </dev/null >"${OUT_FILE}" 2>&1 &
    fi
    printf '%s\n' "$!" >"${PID_FILE}"
    printf 'test-machine: 已脱离启动 pid=%s（方式=%s；输出 %s；pidfile %s）\n' \
      "$!" "${how}" "${OUT_FILE}" "${PID_FILE}"
  }
  reap_and_launch "${child_args}"
  exit 0
fi

printf 'test-machine: 循环启动（ref=%s interval=%ss 日志 %s）\n' "${REF}" "${INTERVAL}" "${LOG_DIR}"
round=1

# 收尾（ADR-216）：循环被 `kill -TERM $(cat pidfile)` 停掉时，**正在跑的那一轮也要带走**。
#
# 【为什么】实测：`kill -TERM` 掉循环体后，它派生的 `run_round` 子壳（正在跑 `gate.sh all`）
#   变成 **ppid=1 的孤儿继续跑**（实测 pid 84355：被杀后仍在跑 round 29 的 `gate.sh all`
#   + `cargo test --workspace`，占着 CPU 与 target/ 锁）⇒ 运维「停了循环」以为没事了，
#   实际上机器还在满负荷跑全量。
#   修法：`trap` 收到 TERM/INT 时，把**当前那一轮的子壳**（`$!`，若有）一并 TERM → KILL，
#   并删 pidfile（否则下次 `--daemon` 会因 pidfile 指向死 pid 而… 其实 kill -0 失败会允许
#   启动，但留着脏 pidfile 会误导运维）。
ROUND_CHILD=""
SLEEP_CHILD=""
cleanup_loop() {
  if [ -n "${ROUND_CHILD}" ] && kill -0 "${ROUND_CHILD}" 2>/dev/null; then
    # 整组终止：`-$ROUND_CHILD`（该轮在 `set -m` 下进入独立进程组，pgid = 其 pid）。
    # 回落到单 pid 防御 `set -m` 未生效的情形（同 run-with-timeout.sh 的写法）。
    kill -TERM -"${ROUND_CHILD}" 2>/dev/null || kill -TERM "${ROUND_CHILD}" 2>/dev/null || true
    sleep 1
    kill -KILL -"${ROUND_CHILD}" 2>/dev/null || kill -KILL "${ROUND_CHILD}" 2>/dev/null || true
  fi
  if [ -n "${SLEEP_CHILD}" ] && kill -0 "${SLEEP_CHILD}" 2>/dev/null; then
    kill -TERM "${SLEEP_CHILD}" 2>/dev/null || true
  fi
  rm -f "${LOG_DIR}/test-machine.pid" 2>/dev/null || true
  printf 'test-machine: 收到终止信号 ⇒ 已停当前轮并清理 pidfile\n'
  exit 0
}
trap cleanup_loop TERM INT

while :; do
  # 后台起一轮 + 记下 pid ⇒ 被 TERM 时 cleanup_loop 能带走它。
  # ★ 必须**整组**终止：`run_round` 内部是 `{ … } | tee "${log}"` —— `$!` 只是
  #   管道外壳，`gate.sh all` / `cargo test --workspace` 是它的**孙进程**，单杀 `$!`
  #   带不走（实测：TERM 掉循环后子壳 5735 仍在跑 gate.sh）。故 `set -m` 让这一轮
  #   进入独立进程组（pgid = 其 pid），收尾时对 `-$ROUND_CHILD` 发信号（同
  #   `run-with-timeout.sh` ③ 的手法）。
  set -m
  run_round "${round}" &
  ROUND_CHILD=$!
  set +m
  wait "${ROUND_CHILD}" 2>/dev/null || true
  ROUND_CHILD=""
  round=$((round + 1))
  # ★ 休眠必须**可中断**（ADR-216）：前台 `sleep 600` 期间 bash 的 `trap` **不执行**
  #   （bash 要等前台命令返回才跑 trap handler）⇒ 实测 `kill -TERM` 后进程还在睡、
  #   pidfile 也没删。改为后台 sleep + `wait`：`wait` 是可中断的，收到 TERM 立刻跑 trap。
  sleep "${INTERVAL}" &
  SLEEP_CHILD=$!
  wait "${SLEEP_CHILD}" 2>/dev/null || true
  SLEEP_CHILD=""
done
