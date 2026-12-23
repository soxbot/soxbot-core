#!/usr/bin/env bash
# ============================================================================
# load-flake-repro.sh —— 「并发负载下的偶发红」**有界**复现器（替代手工 while 探针）
#
# 由来（2026-12-23 事故）：定位 `multiline_input_preserves_newlines_in_goal_and_echo`
#   与 `p4a_tui_submit_splits_at_path_into_attachments` 在高 CPU 争用下偶发失败时，
#   现场用的是手写的一次性探针：
#       sh -c 'cd /tmp/sx-probe-wt && (while :; do :; done) & ×4 & sleep 1;
#              CARGO_TARGET_DIR=... cargo test ...; kill $(jobs -p)'
#   它在「末尾的那行 kill 走不到」时（超时被杀 / 前面 cargo 卡住 ⇒ 自清永不执行）
#   留下 4 个 `while :` 无限空转成为 ppid=1 的孤儿，静静烧了 **2 小时 07 分 / 单核 99.6%**
#   才被发现。本脚本把那次探针固化为**有界**形态，并把三条纪律写进实现：
#
#   D1 无界空转禁止：负载进程**自己**有寿命（截止时刻写进循环条件）——不依赖外部 kill。
#      ⚠️ 不能用 `timeout N sh -c 'while :'` 了事：`timeout` 被 SIGKILL 时不会替子进程
#      收尸，`sh` 照样变孤儿（第一版实测就踩了这个坑，见 one_round 注释）。
#   D2 收尾走 trap + 逐个 PID + 兜底 KILL：不把清理写在命令末尾「希望它执行到」。
#   D3 全程有墙钟上限：整脚本再套一层 `scripts/run-with-timeout.sh`（超时 124）。
#
# 用法：
#   scripts/load-flake-repro.sh [iterations] [hog_secs] [hogs]
#     默认 iterations=3、hog_secs=20、hogs=2（全部有上限，见 MAX_* 常量）。
#     环境变量 CARGO_TARGET_DIR 可指向别处，避免污染主工作树的构建缓存。
#
# 判据（退出码）：
#   0 = 所有轮次全绿（这一轮没复现出偶发）
#   1 = 至少一轮红（复现到了）—— 逐轮打印哪条测试红
#   2 = 参数非法
#   124 = 墙钟上限到（由 run-with-timeout.sh 给出）
#
# 已知边界（**不得读作**"跑了就一定能复现"）：
#   · 实测该偶发在**插桩**（cargo llvm-cov）下更容易触发（非插桩 3/3 通过），
#     故本脚本跑普通 lib 测试只能算「低成本探雷」，不是判定性证据。
#   · 负载靠空转凑 CPU 争用，与真实机器负载分布不同。
# ============================================================================
set -u

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT" || exit 2

MAX_ITER=10
MAX_HOG_SECS=60
MAX_HOGS=4
# 注：墙钟上限**不在这里**实现——本脚本自身不设墙钟（评审 F-6 指出早先的
#   `WALL_SECS=900` 是个从未被读取的死常量，已删）。D3 的墙钟由调用方套
#   `scripts/run-with-timeout.sh <秒> bash scripts/load-flake-repro.sh …` 提供
#   （超时 124），所以这里不再写一个看起来生效、实际无效的数字。

iterations="${1:-3}"
hog_secs="${2:-20}"
hogs="${3:-2}"

case "$iterations" in '' | *[!0-9]*) printf 'load-flake-repro: iterations 必须为正整数：%s\n' "$iterations" >&2; exit 2 ;; esac
case "$hog_secs" in '' | *[!0-9]*) printf 'load-flake-repro: hog_secs 必须为正整数：%s\n' "$hog_secs" >&2; exit 2 ;; esac
case "$hogs" in '' | *[!0-9]*) printf 'load-flake-repro: hogs 必须为正整数：%s\n' "$hogs" >&2; exit 2 ;; esac

if [ "$iterations" -lt 1 ] || [ "$iterations" -gt "$MAX_ITER" ]; then
  printf 'load-flake-repro: iterations 须在 1..%s 之间（有界）：%s\n' "$MAX_ITER" "$iterations" >&2
  exit 2
fi
if [ "$hog_secs" -lt 1 ] || [ "$hog_secs" -gt "$MAX_HOG_SECS" ]; then
  printf 'load-flake-repro: hog_secs 须在 1..%s 之间（有界）：%s\n' "$MAX_HOG_SECS" "$hog_secs" >&2
  exit 2
fi
if [ "$hogs" -lt 1 ] || [ "$hogs" -gt "$MAX_HOGS" ]; then
  printf 'load-flake-repro: hogs 须在 1..%s 之间（有界）：%s\n' "$MAX_HOGS" "$hogs" >&2
  exit 2
fi

# 被测的两条测试（并发负载下曾偶发红，见脚本头由来）。
# ★两条都在**不同模块**下：p4a 那条属 `session_cli_tests`，不是 `tests`。
#   写错模块名时 cargo 不会报错、只会「0 passed; 639 filtered out」——
#   那等于静默什么都没跑，故下方另有「必须真的跑到 1 条」的断言。
TESTS="tui_session::tests::multiline_input_preserves_newlines_in_goal_and_echo
tui_session::session_cli_tests::p4a_tui_submit_splits_at_path_into_attachments"

HOG_PIDS=""
LOG=""

# D2：收尾一律走 trap —— 逐个 PID 先 TERM 再 KILL，不赌「命令末尾会执行到」。
cleanup() {
  # 先收负载进程（D1 已给它们 timeout，这里只是提前收，避免等满 hog_secs）
  for p in $HOG_PIDS; do
    kill -TERM "$p" 2>/dev/null || true
  done
  for p in $HOG_PIDS; do
    kill -KILL "$p" 2>/dev/null || true
  done
  if [ -n "$LOG" ] && [ -f "$LOG" ]; then
    rm -f "$LOG"
  fi
}
trap cleanup EXIT INT TERM

one_round() {
  # D1（**已修正**）：负载进程**自己**有寿命 —— 不靠外部 kill。
  #
  # ⚠️ 实测踩坑（2026-12-23，本脚本第一版）：写成 `timeout "$hog_secs" sh -c 'while :; do :; done' &`
  #   是**不够**的。`timeout` 本身是父进程，它被 SIGKILL（trap 的兜底 kill、或外层
  #   run-with-timeout 整组终止）时**不会替被包装的 `sh` 收尸** ⇒ `sh` 变孤儿继续空转。
  #   实测：第一版跑完被外层 600s 超时终止后，留下两个 `sh -c while :` 各烧满一核
  #   （etime 10:08、pcpu 99.1/98.1）。这正是要修的那个缺陷的翻版。
  #   ⇒ 改为**自终止循环**：把截止时刻算好写进循环条件，进程到点自己退出，
  #     不依赖任何外部信号 —— 即使整组被 KILL，它也自己走到头。
  i=0
  while [ "$i" -lt "$hogs" ]; do
    sh -c 'end=$(( $(date +%s) + '"$hog_secs"' )); while [ "$(date +%s)" -lt "$end" ]; do :; done' &
    HOG_PIDS="$HOG_PIDS $!"
    i=$((i + 1))
  done

  # ★不用管道喂 while：`printf | while read` 里的 `return 1` 只退子 shell，
  #   外层 rc 仍是 0（实测踩到：断言打印了却报绿）⇒ 改成 here-string 单层循环。
  round_fail=0
  while IFS= read -r t; do
    out="$(cargo test -p soxbot-cli --lib -- --exact "$t" 2>&1)"
    tail -3 <<EOF
$out
EOF
    # 反静默断言：模块名/测试名写错时 cargo 只说「0 passed; N filtered out」并 rc=0，
    # 那会让本脚本"看起来跑过了"其实什么都没跑 ⇒ 必须确认真的跑到 1 条。
    case "$out" in
      *"1 passed"*) : ;;
      *)
        printf 'load-flake-repro: 未真正执行到测试（可能模块名写错 ⇒ 被过滤）：%s\n' "$t" >&2
        round_fail=1
        ;;
    esac
  done <<EOF
$TESTS
EOF

  # 本轮负载提前结束（不等满 hog_secs）
  for p in $HOG_PIDS; do
    kill -KILL "$p" 2>/dev/null || true
  done
  HOG_PIDS=""
  [ "$round_fail" -eq 0 ] || return 1
  return 0
}

i=1
rc=0
while [ "$i" -le "$iterations" ]; do
  printf '=== iteration %s/%s (hogs=%s, hog_secs=%s) ===\n' "$i" "$iterations" "$hogs" "$hog_secs"
  if ! one_round; then
    rc=1
  fi
  i=$((i + 1))
done

printf 'LOAD FLAKE REPRO SUMMARY  iterations=%s hogs=%s hog_secs=%s rc=%s\n' "$iterations" "$hogs" "$hog_secs" "$rc"
exit "$rc"
