#!/usr/bin/env bash
# perf gate 入口（T13 #85，Epic §4.11 四类指标聚合）。
#   无参  ：快路径——measure_s4_11（首事件/吞吐量级/取消）+ perf_framing（帧层）
#   --full：追加 30s 全样本吞吐（throughput_30s -- --ignored，约 30s+）
# 指标落位表：bench/README.md
set -u -o pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "${ROOT_DIR}"

set -e
if [ "${1:-}" = "--full" ]; then
  printf '[perf] 帧层（perf_framing）\n'
  cargo test -q -p soxbot-protocol --test perf_framing
  printf '[perf] Run 级三项（measure_s4_11）\n'
  cargo test -q -p soxbot-runtime --test measure_s4_11
  printf '[perf] 30s 全样本吞吐（throughput_30s --ignored）\n'
  cargo test -q -p soxbot-runtime --test throughput_30s -- --ignored --nocapture
  printf '[perf] 慢消费者 p99 基线对照（f7_slow_consumer_p99 --ignored）\n'
  cargo test -q -p soxbot-runtime --test f7_slow_consumer_p99 -- --ignored --nocapture
else
  printf '[perf] 快路径：帧层 + Run 级三项（30s 全样本用 --full）\n'
  cargo test -q -p soxbot-protocol --test perf_framing
  cargo test -q -p soxbot-runtime --test measure_s4_11
fi
printf '[perf] 全部通过 ✓\n'
