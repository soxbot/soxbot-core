#!/usr/bin/env bash
# #2-T6：120 判定样本总采集（受控环境门禁 → 3 场景 × 2 路径 × (2 warmup + 20 判定) → validate）
# 用法：collect_all.sh [--samples 20] [--warmup 2] [--injection cgevent]
# 前提（fail-loud 逐项核验）：
#   1. cgevent 需终端「无障碍」（CGEventPost）+「屏幕录制」（CGWindowList 遮挡门禁）授权
#   2. 接电（pmset AC Power）·刷新率 60Hz（window.json 自报）·窗口可见（on_screen）
# 采样后逐样本 m1_drop>10% 或步数缺失 → 标记作废（重采由 --retry 轮次处理）
set -euo pipefail
ROOT="$(cd "$(dirname "$0")" && pwd)"
MEDIA="$(cd "$ROOT/.." && pwd)"
samples=20 warmup=2 injection=cgevent results="$MEDIA/harness/results-t6"
while [ $# -gt 0 ]; do
  case "$1" in
    --samples) samples="$2"; shift 2 ;;
    --warmup) warmup="$2"; shift 2 ;;
    --injection) injection="$2"; shift 2 ;;
    --results) results="$2"; shift 2 ;;
    *) echo "未知参数 $1" >&2; exit 2 ;;
  esac
done
echo "== 环境门禁 =="
if [ "$injection" = "cgevent" ]; then
  [ -x "$ROOT/bin/tcc_probe" ] || { echo "✘ 缺 bin/tcc_probe——先跑 bash $ROOT/build.sh" >&2; exit 2; }
  "$ROOT/bin/tcc_probe" 2>/dev/null | grep -q PROBE_PASS || { echo "✘ TCC 无障碍未授权（CGEventPost 静默丢弃）——系统设置→隐私与安全性→辅助功能 授予终端（本会话宿主=Ghostty）后重试" >&2; exit 2; }
fi
pmset -g ps | grep -q "AC Power" || { echo "✘ 未接电（受控环境要求）" >&2; exit 2; }
echo "✓ 环境门禁通过（injection=$injection）"

P1="$MEDIA/player-avfoundation/bin/player-avfoundation"
P2="$MEDIA/player-wgpu/bin/player-wgpu"
SC="$MEDIA/fixtures/scenarios.json"
rc=0
for sname in S1 S2 S3; do
  for entry in "avfoundation|$P1" "wgpu|$P2"; do
    label="${entry%%|*}"; binp="${entry#*|}"
    echo "== $sname/$label（$injection·$samples 判定 + $warmup warmup）=="
    bash "$ROOT/measure.sh" --bin "$binp" --scenario "$SC" --scenario-name "$sname" \
      --label "$label" --results "$results" --samples "$samples" --warmup "$warmup" \
      --injection "$injection" || rc=1
  done
done
echo "== validate =="
python3 "$ROOT/metrics.py" validate --results "$results" --scenarios S1,S2,S3 \
  --expect-samples "$samples" --expect-labels 2 || rc=1
if [ "$rc" = "0" ]; then echo "✓ 采集完成 → $results"; else echo "✘ 存在失败组合（缺失作废重采）" >&2; fi
exit $rc
