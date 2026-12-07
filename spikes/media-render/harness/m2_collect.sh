#!/usr/bin/env bash
# #2-T6（M2 正式采集）：S1+S2 × 双路径共 4 次采集 → 离线比对 → 汇总。
# 复现自试点（/tmp/m2s2pilot 结构）：player(--sample-dir) 与 m2_capture(--out cap) 同起，
# SCK 窗口级采集 ≥120fps（实测 165-189fps）；比对器 fail-closed（MR-1.16）。
# 用法：m2_collect.sh [--sec 62]
# 产物：<session>/<scenario>/<label>/{cap/, player/, drift.json}（不入 git，归档同 §5.5）
set -euo pipefail
ROOT="$(cd "$(dirname "$0")" && pwd)"
MEDIA="$(cd "$ROOT/.." && pwd)"
sec=62
while [ $# -gt 0 ]; do
  case "$1" in
    --sec) sec="$2"; shift 2 ;;
    *) echo "未知参数 $1" >&2; exit 2 ;;
  esac
done

# 环境门禁（fail-loud）：接电 + 屏幕采集授权（M2 用 injection=self（B1 裁定），不需 CGEvent 无障碍）
pmset -g ps | grep -q "AC Power" || { echo "✘ 未接电（受控环境要求）" >&2; exit 2; }
# 注意：tcc_probe 在无障碍缺失时整体 exit 1（PROBE_FAIL_ACCESSIBILITY），但 M2 只需 screen_capture=OK；
# pipefail 下不能依赖探针退出码，只看输出行
probe_out=$("$ROOT/bin/tcc_probe" 2>/dev/null || true)
echo "$probe_out" | grep -q "screen_capture=OK" || { echo "✘ 屏幕采集未授权（系统设置→隐私与安全性→屏幕录制）" >&2; exit 2; }

OUT="$ROOT/results-m2"
ts=$(date +%Y%m%d-%H%M%S)
session="$OUT/session-$ts"
mkdir -p "$session"

P1="$MEDIA/player-avfoundation/bin/player-avfoundation"
P2="$MEDIA/player-wgpu/bin/player-wgpu"
SC="$MEDIA/fixtures/scenarios.json"
CAP="$ROOT/bin/m2_capture"
ASSET="$MEDIA/assets/seg1.mov"
for f in "$P1" "$P2" "$CAP" "$SC" "$ASSET"; do
  [ -e "$f" ] || { echo "✘ 缺 $f" >&2; exit 2; }
done

for sname in S1 S2; do
  for entry in "avfoundation|$P1" "wgpu|$P2"; do
    label="${entry%%|*}"; binp="${entry#*|}"
    dir="$session/$sname/$label"
    mkdir -p "$dir"
    echo "== M2 正式采集 $sname/$label =="
    # 播放器后台跑完整场景（S1 连续 60s / S2 固定种子跳转；injection=self 为 B1 裁定）
    "$binp" --scenario "$SC" --scenario-name "$sname" \
      --sample-dir "$dir/player" --s2-injection self --s3-injection self \
      >"$dir/player.log" 2>&1 &
    ppid=$!
    # 等 ready（首帧上屏；ready.json 由播放器写入 player/）
    ready=0
    for i in $(seq 1 300); do
      if [ -f "$dir/player/ready.json" ]; then ready=1; break; fi
      if ! kill -0 "$ppid" 2>/dev/null; then break; fi
      sleep 0.1
    done
    [ "$ready" = "1" ] || { echo "✘ $sname/$label 播放器未就绪（30s 超时）" >&2; kill "$ppid" 2>/dev/null || true; exit 2; }
    # 采集器：窗口级 ≥120fps，--sec 覆盖场景时长
    "$CAP" --out "$dir/cap" --sec "$sec" --min-fps 120 --title-prefix "sox.spike" \
      >"$dir/cap.log" 2>&1 || { echo "✘ $sname/$label 采集失败" >&2; kill "$ppid" 2>/dev/null || true; exit 2; }
    wait "$ppid" || true
    # 离线比对（fail-closed；模板 auto=素材原件库）
    python3 "$ROOT/m2_compare.py" --dir "$dir/cap" --scenario "$sname" --track "$ASSET" \
      --template-source auto --out "$dir/drift.json"
    python3 -c "import json;d=json.load(open('$dir/drift.json'));print('  → drift_max={}ms pass={}'.format(d['drift_ms_max'],d['pass']))"
  done
done

echo "== 汇总 =="
python3 - "$session" <<'PYEOF'
import json, pathlib, sys
session = pathlib.Path(sys.argv[1])
rows = []
for sj in ("S1", "S2"):
    for lb in ("avfoundation", "wgpu"):
        d = json.load(open(session/sj/lb/"drift.json"))
        rows.append((sj, lb, d["drift_ms_max"], bool(d["pass"])))
print(f"{'scn':4} {'path':14} {'drift_max_ms':>12}  pass")
for r in rows:
    print(f"{r[0]:4} {r[1]:14} {r[2]:>12}  {'PASS' if r[3] else 'FAIL'}")
allpass = all(r[3] for r in rows)
print(f"\nM2 判据（MR-1.16/§4.3）：S1 与 S2 各自独立 ≤16.67ms（1帧@60Hz）→ {'双场景全达标' if allpass else '存在不达标（缺失即 Fail 口径：采集失败亦不达标）'}")
PYEOF
echo "session: $session"