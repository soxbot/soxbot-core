#!/usr/bin/env bash
# #2-T2：采集编排器（TC-AC2-1/2-4）——warmup 丢弃 + N 判定样本 + 环境快照逐样本自动落盘。
# 用法：
#   measure.sh --bin "<player 命令模板>" --scenario <scenarios.json> --scenario-name S1|S2|S3 \
#              --label <路径标签> --results <dir> [--samples 20] [--warmup 2]
#   measure.sh validate --results <dir> [--scenarios S1,S2,S3] [--expect-samples 20] [--expect-labels 2]
# 播放器契约见 README.md（mock_player.py 为参考实现）。bash 3.2 兼容（macOS 自带）。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")" && pwd)"

if [ "${1:-}" = "validate" ]; then
  shift
  exec python3 "$ROOT/metrics.py" validate "$@"
fi

bin="" scenario="" sname="" label="" results=""
samples=20 warmup=2
while [ $# -gt 0 ]; do
  case "$1" in
    --bin) bin="$2"; shift 2 ;;
    --scenario) scenario="$2"; shift 2 ;;
    --scenario-name) sname="$2"; shift 2 ;;
    --label) label="$2"; shift 2 ;;
    --results) results="$2"; shift 2 ;;
    --samples) samples="$2"; shift 2 ;;
    --warmup) warmup="$2"; shift 2 ;;
    *) echo "未知参数：$1" >&2; exit 2 ;;
  esac
done
for v in "$bin" "$scenario" "$sname" "$label" "$results"; do
  if [ -z "$v" ]; then echo "缺必填参数（--bin/--scenario/--scenario-name/--label/--results）" >&2; exit 2; fi
done
if [ ! -f "$scenario" ]; then echo "场景文件不存在：$scenario" >&2; exit 2; fi

total=$((warmup + samples))
i=1
while [ "$i" -le "$total" ]; do
  if [ "$i" -le "$warmup" ]; then
    kind="warmup"; idx=$i
  else
    kind="sample"; idx=$((i - warmup))
  fi
  sid="$(printf '%02d' "$idx")"
  sd="$results/$sname/$label/${kind}-${sid}"
  mkdir -p "$sd"
  # 环境快照（TC-AC2-4：逐样本自动落盘并与样本同目录关联；system_profiler 全量太慢→节选关键行）
  {
    echo "== pmset =="; pmset -g 2>/dev/null || true
    echo "== display =="; system_profiler SPDisplaysDataType 2>/dev/null | grep -iE 'refresh|resolution|origin' || true
    echo "== sys =="; sysctl -n hw.ncpu 2>/dev/null || true; sysctl -n vm.loadavg 2>/dev/null || true
    sw_vers 2>/dev/null || true
    echo "== captured_at_ns =="; python3 -c 'import time; print(time.time_ns())'
  } > "$sd/snapshot.txt"

  bash -c "exec $bin --scenario '$scenario' --scenario-name '$sname' --sample-dir '$sd'" > "$sd/player.log" 2>&1 &
  # exec：包裹 shell 自替换 → pgid 组内仅播放器及其子进程（避免 sh 瞬态成员污染 M4 Δcputime）
  pid=$!
  cpu_pid=""
  if [ "$sname" = "S1" ]; then
    python3 "$ROOT/sample_cpu.py" --pid "$pid" --scenario "$scenario" --scenario-name S1 --sample-dir "$sd" &
    cpu_pid=$!
  fi
  if ! wait "$pid"; then
    echo "✘ 播放器退出码非零（$sd/player.log）" >&2
    exit 1
  fi
  if [ -n "$cpu_pid" ]; then
    wait "$cpu_pid"   # m4.json 落盘后才算样本完成（fail-loud 在采样器内部）
  fi
  python3 "$ROOT/metrics.py" compute --scenario "$scenario" --scenario-name "$sname" \
    --sample-dir "$sd" --csv "$results/$sname/$label.csv" --label "$label" --sample-id "${kind}-${sid}"
  i=$((i + 1))
done
echo "✓ $sname/$label：$warmup warmup（丢弃）+ $samples 判定样本 → $results/$sname/$label.csv"
