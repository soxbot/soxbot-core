#!/usr/bin/env python3
"""#2-T6：cgevent 模式 S3 注入时间合并（MR-1.15）。
latency.jsonl 的 injected_ns 由播放器置 null；本脚本按**确定性顺序**回填 injections.jsonl 的
injected_ns（同一 CLOCK_REALTIME 时钟域）。对账 fail-loud：
- scrub 注入数 ≠ latency 行数 → 退出 1（缺失作废重采的判定依据）
- 注入行序与 latency 行序的 step 不一致 → 退出 1
用法：merge_injections.py --sample-dir <dir>
"""
import argparse
import json
import os
import sys

p = argparse.ArgumentParser()
p.add_argument("--sample-dir", required=True)
a = p.parse_args()
sd = a.sample_dir

inj_path = os.path.join(sd, "injections.jsonl")
lat_path = os.path.join(sd, "latency.jsonl")
for path in (inj_path, lat_path):
    if not os.path.exists(path):
        print(f"✘ 缺 {path}", file=sys.stderr)
        sys.exit(1)

try:
    with open(inj_path, encoding="utf-8") as f:
        inj = [json.loads(line) for line in f if line.strip()]
    with open(lat_path, encoding="utf-8") as f:
        lat = [json.loads(line) for line in f if line.strip()]
except (json.JSONDecodeError, OSError) as e:
    print(f"✘ 产物读取失败：{e}", file=sys.stderr)
    sys.exit(1)

scrubs = [r for r in inj if r.get("kind") == "scrub"]

if len(scrubs) != len(lat):
    print(f"✘ 注入数 {len(scrubs)} ≠ latency 行数 {len(lat)}（缺失作废重采）", file=sys.stderr)
    sys.exit(1)

for idx, r in enumerate(lat):
    s = scrubs[idx]
    if r.get("step") != s["step"]:
        print(f"✘ step 错位：latency.step={r.get('step')} vs 注入.step={s['step']}", file=sys.stderr)
        sys.exit(1)
    r["injected_ns"] = s["injected_ns"]

tmp = lat_path + ".tmp"
try:
    with open(tmp, "w", encoding="utf-8") as f:
        for r in lat:
            f.write(json.dumps(r, separators=(",", ":")) + "\n")
    os.replace(tmp, lat_path)
except OSError as e:
    print(f"✘ 回写失败：{e}", file=sys.stderr)
    sys.exit(1)
print(f"✓ {len(lat)} 步 injected_ns 已回填（injections.jsonl ↔ latency.jsonl 对账通过）")
