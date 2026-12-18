#!/usr/bin/env bash
# ============================================================================
# spike #3（Issue #153）测量驱动 —— 按 §4.2 **登记规格**跑全矩阵并落证据。
#
# 登记规格对应关系：
#   MR-1.1 环境固定项   → 每次运行打印 ENV 行（rustc / macOS / ureq / 代理变量）
#   MR-1.2 固定夹具     → mock.rs（accept → 3 帧 → 静默不关）
#   MR-1.3 耗时 N=5     → 每案 5 次**独立进程**（线程/句柄必须在干净进程里测）
#                         + T_idle=60s 复跑 1 次确认线性
#   MR-1.4 服务端侧关闭 → mock 侧 read 观察，记 server_closed=（客户端自述不采信）
#   MR-1.5 泄漏         → threads_pre/post + fds(lsof) + devfd(/dev/fd 无偏差交叉核对)
#   MR-1.6 改动量       → 另见 count-loc.sh（机械计数）
#   MR-1.7 TLS 双态     → s1-http 与 s1-https **分别**登记
#
# §4.4 环境失控防护：每案前 30s 静默期（QUIET_SECS 可覆盖，但**改动须在 ADR 登记**）。
# ============================================================================
set -u -o pipefail
cd "$(dirname "$0")" || exit 2

OUT="${OUT:-$(cd ../../docs/design/decisions && pwd)/evidence/spike-idle-read}"
QUIET="${QUIET_SECS:-30}"
RUNS="${RUNS:-5}"
BIN=./target/debug/idle-read-interrupt

mkdir -p "$OUT" || exit 2
cargo build --quiet || exit 1

echo "== spike #153 全矩阵 $(date -u +%FT%TZ) quiet=${QUIET}s runs=${RUNS} out=${OUT}"

run_case() {
  local label="$1"; shift
  local f="$OUT/${label}.log"
  : > "$f"
  printf '### case=%s quiet_secs=%s started=%s\n' "$label" "$QUIET" "$(date -u +%FT%TZ)" | tee -a "$f"
  sleep "$QUIET"
  local i
  for i in $(seq 1 "$RUNS"); do
    echo "--- run $i" | tee -a "$f" >/dev/null
    perl -e 'alarm 120; exec @ARGV' "$BIN" "$@" --label "$label" 2>&1 \
      | tee -a "$f" \
      | grep -E '^RESULT|^NOTE' || true
  done
}

run_case s1-http   --case s1 --idle-ms 2000
run_case s1-https  --case s1 --tls --idle-ms 2000
run_case s2-http   --case s2 --idle-ms 2000
run_case s3-http   --case s3 --idle-ms 2000
# MR-1.3：T_idle 取 2s 便于实验，**同时**以 60s 复跑 1 次确认线性。
RUNS=1 run_case s1-http-idle60s --case s1 --idle-ms 60000

shopt -s nullglob
LOGS=("$OUT"/*.log)
echo "== 全矩阵完成；证据 log 数=${#LOGS[@]}"
