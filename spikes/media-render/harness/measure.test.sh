#!/usr/bin/env bash
# #2-T2：harness 统计自校验（TC-AC2-3 + 门禁豁免补偿证据①）。
# 构造数据 → 已知答案核对：median/P90、M1 口径（boundary 不计分子分母）、M3 中位数、
# 端到端 mock 跑（warmup 丢弃 + 快照落盘 + CSV 行）、validate 双向一致（PASS 与故意破坏 → FAIL）。
# 全过退出 0；任一失败退出 1。运行：bash harness/measure.test.sh
set -u
ROOT="$(cd "$(dirname "$0")" && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
pass=0; fail=0
ck() {
  if [ "$1" -eq 0 ]; then echo "  ✓ $2"; pass=$((pass + 1));
  else echo "  ✘ $2"; fail=$((fail + 1)); fi
}

echo "[1] lib_stats：median / P90（nearest-rank）"
. "$ROOT/lib_stats.sh"
m="$(printf '3\n1\n2\n' | stats_median)"; [ "$m" = "2.000000" ]; ck $? "median{3,1,2}=2.000000（得 $m）"
m="$(printf '4\n1\n3\n2\n' | stats_median)"; [ "$m" = "2.500000" ]; ck $? "median 偶数个=2.500000（得 $m）"
m="$(printf '1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n' | stats_p90)"; [ "$m" = "9.000000" ]; ck $? "p90{1..10}=9（nearest-rank；得 $m）"
m="$(printf '1\n2\n3\n4\n5\n6\n7\n8\n9\n' | stats_p90)"; [ "$m" = "9.000000" ]; ck $? "p90{1..9}=9（ceil(8.1)→9；得 $m）"

echo "[2] M1 口径：boundary 不计入分子/分母（MR-1.1）"
python3 - "$TMP" <<'PY'
import pathlib, sys
tmp = pathlib.Path(sys.argv[1])
rows = [f"{1000+i},t0:f{i:04d},0" for i in range(100)] + [f"{2000+i},t0:f{i:04d},1" for i in range(15)]
full = tmp / "full"; full.mkdir(parents=True)
(full / "frames.csv").write_text("presented_at_ns,logical_id,boundary\n" + "\n".join(rows) + "\n")
short = tmp / "short"; short.mkdir(parents=True)
(short / "frames.csv").write_text("presented_at_ns,logical_id,boundary\n" + "\n".join(rows[:64] + rows[100:]) + "\n")
PY
d="$(python3 -c "import sys; sys.path.insert(0,'$ROOT'); import metrics, pathlib; d,_=metrics.m1_from_frames(pathlib.Path('$TMP/full/frames.csv'),100); print(round(d,4))")"
[ "$d" = "0.0" ]; ck $? "全呈（100 非boundary/100 期望）→ drop=0.0（得 $d）"
d="$(python3 -c "import sys; sys.path.insert(0,'$ROOT'); import metrics, pathlib; d,_=metrics.m1_from_frames(pathlib.Path('$TMP/short/frames.csv'),100); print(round(d,4))")"
[ "$d" = "36.0" ]; ck $? "缺 36 帧非boundary → drop=36.0（得 $d）"

echo "[3] M3 口径：latency 中位数"
python3 - "$TMP" <<'PY'
import json, pathlib, sys
lines = [json.dumps({"step": i, "injected_ns": 1_000_000_000 + i * 1_000_000_000,
                     "first_presented_ns": 1_000_000_000 + i * 1_000_000_000 + (10 + 10 * i) * 1_000_000})
         for i in range(5)]
pathlib.Path(sys.argv[1], "lat.jsonl").write_text("\n".join(lines) + "\n")
PY
m="$(python3 -c "import sys; sys.path.insert(0,'$ROOT'); import metrics, pathlib; print(round(metrics.m3_from_latency(pathlib.Path('$TMP/lat.jsonl')),3))")"
[ "$m" = "30.0" ]; ck $? "latency{10..50ms} 中位数=30.0（得 $m）"

echo "[4] 端到端 mock（S1/S2/S3 · warmup 丢弃 + 快照 + CSV）"
cat > "$TMP/scen.json" <<'JSON'
{
  "video": {"w": 1920, "h": 1080, "fps": 60, "segment_seconds": 1, "segments": 3, "loops": 4},
  "s1": {"expected_total_presentations": 240, "boundary_excluded": 3,
         "expected_counted_presentations": 237, "stable_window_s": [0.05, 0.35]},
  "s2": {"jumps": [{"seq": 0, "track": 0, "target_s": 5.0, "backward": false, "at_s": 0.0},
                    {"seq": 1, "track": 1, "target_s": 2.0, "backward": true, "at_s": 3.5}], "total_s": 7.0},
  "s3": {"scrub": [{"step": 0, "at_ms": 0, "target_s": 1.0},
                    {"step": 1, "at_ms": 200, "target_s": 2.0},
                    {"step": 2, "at_ms": 400, "target_s": 3.0}], "injection_interval_ms": 200},
  "m4": {"sample_window_s": [0.05, 0.35], "sample_interval_ms": 100}
}
JSON
for s in S1 S2 S3; do
  bash "$ROOT/measure.sh" --bin "python3 $ROOT/mock_player.py --speed 30" --scenario "$TMP/scen.json" \
    --scenario-name "$s" --label mockA --results "$TMP/results" --samples 2 --warmup 1 >/dev/null 2>&1
  ck $? "measure.sh $s（mock·1 warmup + 2 判定样本）"
done
[ -s "$TMP/results/S1/mockA/sample-01/snapshot.txt" ]; ck $? "环境快照逐样本落盘且非空"
grep -q "^S1,mockA,sample-01,m1_drop,0.0000,percent$" "$TMP/results/S1/mockA.csv"; ck $? "S1 m1_drop=0%（240 帧构造·接缝 boundary 正确排除）"
grep -qE "^S1,mockA,sample-01,m4_cores,[0-9.]+,cores$" "$TMP/results/S1/mockA.csv"; ck $? "S1 m4_cores 数值行在"
grep -qE "^S2,mockA,sample-01,frames,[0-9]+,count$" "$TMP/results/S2/mockA.csv"; ck $? "S2 frames 完整性哨兵行在"
awk -F, '$4=="m3_ms" && $5+0>0 {f=1} END {exit !f}' "$TMP/results/S3/mockA.csv"; ck $? "S3 m3_ms>0"

echo "[5] validate：双向一致（PASS + 故意破坏 → FAIL）"
bash "$ROOT/measure.sh" validate --results "$TMP/results" --scenarios S1,S2,S3 --expect-samples 2 --expect-labels 1 >/dev/null 2>&1
ck $? "完整树 → validate PASS"
rm -rf "$TMP/results/S1/mockA/sample-02"
if bash "$ROOT/measure.sh" validate --results "$TMP/results" --scenarios S1 --expect-samples 2 --expect-labels 1 >/dev/null 2>&1; then
  ck 1 "删样本目录后 → validate 应 FAIL"
else
  ck 0 "删样本目录后 → validate FAIL（CSV↔目录双向一致被破坏被捕获）"
fi

echo "──"
echo "自校验：$pass 过 / $fail 败"
[ "$fail" -eq 0 ]
