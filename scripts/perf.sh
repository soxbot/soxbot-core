#!/usr/bin/env bash
# perf gate 入口（T13 #85，Epic §4.11 四类指标聚合）。
#   无参  ：快路径——measure_s4_11（首事件/吞吐量级/取消）+ perf_framing（帧层）
#           + budget_wallclock（#170-M3 迁出的发布/取消预算墙钟）。
#           【--include-ignored：#170-M3 起预算墙钟用例迁入本面（`#[ignore]`）。
#             为什么不用 `-- --ignored`：只跑被标记用例会在漏迁/改名时静默 0 用例
#             假绿；`--include-ignored` 连普通用例一起跑 + passed 计数防呆双保险】
#   --full：追加 30s 全样本吞吐 + 慢消费者 p99（throughput_30s / f7_slow_consumer_p99 --ignored，约 50s+）
# 指标落位表：bench/README.md
set -u -o pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "${ROOT_DIR}"

# perf_guard <期望 passed 数> <cargo 命令…>：跑完核对 passed 计数——
# 用例数不符（0 用例假绿 / 用例被漏迁或改名）⇒ fail-closed（#170-M3）。
perf_guard() {
  local expect="$1"
  shift
  local log
  log="$(mktemp)"
  if ! "$@" >"$log" 2>&1; then
    cat "$log" >&2
    rm -f "$log"
    exit 1
  fi
  tail -n 3 "$log"
  local passed
  passed="$(sed -n 's/^test result: ok\. \([0-9][0-9]*\) passed.*/\1/p' "$log" | tail -n 1)"
  rm -f "$log"
  if [ "${passed:-0}" -ne "$expect" ]; then
    printf '[perf] 防呆：passed=%s（期望 %s）——0 用例/漏迁假绿拦截（#170-M3）\n' "${passed:-0}" "$expect" >&2
    exit 1
  fi
}

set -e
if [ "${1:-}" = "--full" ]; then
  printf '[perf] 帧层（perf_framing）\n'
  perf_guard 3 cargo test -q -p soxbot-protocol --test perf_framing
  printf '[perf] Run 级三项（measure_s4_11）\n'
  perf_guard 3 cargo test -q -p soxbot-runtime --test measure_s4_11
  printf '[perf] 预算墙钟（budget_wallclock，#170-M3）\n'
  perf_guard 2 cargo test -q -p soxbot-runtime --test budget_wallclock -- --include-ignored
  printf '[perf] 30s 全样本吞吐（throughput_30s --ignored）\n'
  cargo test -q -p soxbot-runtime --test throughput_30s -- --ignored --nocapture
  printf '[perf] 慢消费者 p99 基线对照（f7_slow_consumer_p99 --ignored）\n'
  cargo test -q -p soxbot-runtime --test f7_slow_consumer_p99 -- --ignored --nocapture
else
  printf '[perf] 快路径：帧层 + Run 级三项 + 预算墙钟（30s 全样本用 --full）\n'
  perf_guard 3 cargo test -q -p soxbot-protocol --test perf_framing -- --include-ignored
  perf_guard 3 cargo test -q -p soxbot-runtime --test measure_s4_11 -- --include-ignored
  perf_guard 2 cargo test -q -p soxbot-runtime --test budget_wallclock -- --include-ignored
fi
printf '[perf] 全部通过 ✓\n'
