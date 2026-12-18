#!/usr/bin/env bash
# #2-T2：采集编排器（TC-AC2-1/2-4）——warmup 丢弃 + N 判定样本 + 环境快照逐样本自动落盘。
# 用法：
#   measure.sh --bin "<player 命令模板>" --scenario <scenarios.json> --scenario-name S1|S2|S3 \
#              --label <路径标签> --results <dir> [--samples 20] [--warmup 2] [--injection self|cgevent]
#   measure.sh validate --results <dir> [--scenarios S1,S2,S3] [--expect-samples 20] [--expect-labels 2]
# 播放器契约见 README.md（mock_player.py 为参考实现）。bash 3.2 兼容（macOS 自带）。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")" && pwd)"

if [ "${1:-}" = "validate" ]; then
  shift
  exec python3 "$ROOT/metrics.py" validate "$@"
fi

bin="" scenario="" sname="" label="" results="" injection="self"
samples=20 warmup=2 start_sample=1
while [ $# -gt 0 ]; do
  case "$1" in
    --bin) bin="$2"; shift 2 ;;
    --scenario) scenario="$2"; shift 2 ;;
    --scenario-name) sname="$2"; shift 2 ;;
    --label) label="$2"; shift 2 ;;
    --results) results="$2"; shift 2 ;;
    --samples) samples="$2"; shift 2 ;;
    --warmup) warmup="$2"; shift 2 ;;
    --injection) injection="$2"; shift 2 ;;
    --start-sample) start_sample="$2"; shift 2 ;;
    *) echo "未知参数：$1" >&2; exit 2 ;;
  esac
done
case "$injection" in self|cgevent) ;; *) echo "--injection 仅 self|cgevent" >&2; exit 2 ;; esac
for v in "$bin" "$scenario" "$sname" "$label" "$results"; do
  if [ -z "$v" ]; then echo "缺必填参数（--bin/--scenario/--scenario-name/--label/--results）" >&2; exit 2; fi
done
if [ ! -f "$scenario" ]; then echo "场景文件不存在：$scenario" >&2; exit 2; fi

total=$((warmup + samples + start_sample - 1))
i=1
while [ "$i" -le "$total" ]; do
  if [ "$i" -le "$warmup" ]; then
    kind="warmup"; idx=$i
  elif [ "$i" -le $((warmup + start_sample - 1)) ]; then
    i=$((i + 1)); continue   # --start-sample：跳过已采序号（与已落盘样本零碰撞）
  else
    kind="sample"; idx=$((i - warmup))
  fi
  sid="$(printf '%02d' "$idx")"
  sd="$results/$sname/$label/${kind}-${sid}"
  # #2-T6 实证补丁：必须清空复用目录。mkdir -p 会保留上一轮产物（尤其陈旧 ready.json），
  # 导致 sample_cpu.py 读到旧 first_presented_ns → 采样窗口落在过去 → 0 采样点 fail-loud
  #（bg-2/bg-3 两次整批中断的根因）。逐样本目录是本轮专用，删除不损失已完成样本的数据。
  rm -rf "$sd"
  mkdir -p "$sd"
  # 环境快照（TC-AC2-4：逐样本自动落盘并与样本同目录关联；system_profiler 全量太慢→节选关键行）
  {
    echo "== pmset =="; pmset -g 2>/dev/null || true
    echo "== display =="; system_profiler SPDisplaysDataType 2>/dev/null | grep -iE 'refresh|resolution|origin' || true
    echo "== sys =="; sysctl -n hw.ncpu 2>/dev/null || true; sysctl -n vm.loadavg 2>/dev/null || true
    sw_vers 2>/dev/null || true
    echo "== captured_at_ns =="; python3 -c 'import time; print(time.time_ns())'
  } > "$sd/snapshot.txt"

  # 播放器注入旗标（MR-1.15：cgevent 时 S2/S3 传 cgevent；S1 无注入不受影响）
  bin_full="$bin"
  if [ "$injection" = "cgevent" ]; then
    case "$sname" in
      S2) bin_full="$bin --s2-injection cgevent" ;;
      S3) bin_full="$bin --s3-injection cgevent" ;;
    esac
  fi
  bash -c "exec $bin_full --scenario '$scenario' --scenario-name '$sname' --sample-dir '$sd'" > "$sd/player.log" 2>&1 &
  # exec：包裹 shell 自替换 → pgid 组内仅播放器及其子进程（避免 sh 瞬态成员污染 M4 Δcputime）
  pid=$!
  cpu_pid=""
  inj_pid=""
  # 遮挡门禁（#2-T6 实证补丁：内置屏全屏窗口遮挡 → occl 丢 visible → Metal presented handler
  # 不触发 → frames.csv 零行；且 window.json 自报 on_screen=true 不可信，须以 occlusion_check 双重核验）
  # 播放器起播后 window.json 才落盘（2s 周期重写）——轮询等待，15s 窗口内 occlusion_check 必须 PASS；
  # mock 播放器（measure.test.sh 自校验用）无窗口体系 → 跳过（occlusion 门禁只对真实播放器生效）
  occ_ok=""
  case "$bin" in
    *mock_player*) occ_ok=1 ;;
    *)
      for _ in 1 2 3 4 5; do
        if [ -f "$sd/window.json" ]; then
          if "$ROOT/bin/occlusion_check" --sample-dir "$sd" > "$sd/occlusion.log" 2>&1; then
            occ_ok=1
          fi
          break
        fi
        sleep 3
      done
      ;;
  esac
  if [ -z "$occ_ok" ]; then
    echo "✘ 遮挡门禁未过（$sd/occlusion.log）——窗口被遮挡/不可见，样本作废" >&2
    kill -- -"$pid" 2>/dev/null || kill "$pid" 2>/dev/null || true
    exit 1
  fi
  # 注入器独立进程组（python os.setsid+execv 自替换，macOS 无 setsid）启动：
  # 不进播放器 pgid（M4 不受污染）；S1 无注入。注入器自身等 window.json/ready.json（内部 fail-loud 超时退出 2）
  if [ "$injection" = "cgevent" ] && [ "$sname" != "S1" ]; then
    python3 -c 'import os,sys; os.setsid(); os.execv(sys.argv[1], sys.argv[1:])' \
      "$ROOT/bin/cg_injector" --scenario "$scenario" --scenario-name "$sname" \
      --sample-dir "$sd" --timeout-sec 150 > "$sd/injector.log" 2>&1 &
    inj_pid=$!
  fi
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
  # 注入器收尾：正常应已自行退出；仍在 → 超时痕迹保留并终止（fail-loud 记录在 injector.log）
  if [ -n "$inj_pid" ]; then
    if ! kill -0 "$inj_pid" 2>/dev/null; then
      wait "$inj_pid" || echo "⚠︎ 注入器退出码非零（$sd/injector.log）" >&2
    else
      kill "$inj_pid" 2>/dev/null || true
      echo "⚠︎ 注入器未自行退出（已终止；见 $sd/injector.log）" >&2
    fi
  fi
  # cgevent S3：injected_ns 回填（对账 fail-loud；S2 无 latency 面无需合并）
  if [ "$injection" = "cgevent" ] && [ "$sname" = "S3" ]; then
    python3 "$ROOT/merge_injections.py" --sample-dir "$sd"
  fi
  python3 "$ROOT/metrics.py" compute --scenario "$scenario" --scenario-name "$sname" \
    --sample-dir "$sd" --csv "$results/$sname/$label.csv" --label "$label" --sample-id "${kind}-${sid}"
  i=$((i + 1))
done
echo "✓ $sname/$label：$warmup warmup（丢弃）+ $samples 判定样本 → $results/$sname/$label.csv（injection=$injection）"
