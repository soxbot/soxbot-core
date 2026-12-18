#!/usr/bin/env python3
"""#2-T2：播放器契约**参考实现**（mock）——T3/T4 的接口样板 + harness 自测夹具。

契约（spikes/media-render/README.md 详载）：
  <player> --scenario <scenarios.json> --scenario-name S1|S2|S3 --sample-dir <dir> [--speed F]
写入 sample-dir：
  frames.csv   每呈现帧一行：presented_at_ns,logical_id,boundary（logical_id 跨循环稳定；接缝后首帧 boundary=1）
  ready.json   原子更新：first_presented_ns / last_seek_seq / last_first_presented_ns（harness 10ms 轮询面，MR-1.15）
  seeks.jsonl  每次 seek 一行（S2/S3）
  latency.jsonl S3 每步：{"step","injected_ns","first_presented_ns"}（T6 由 CGEvent 注入器写 injected_ns；mock 模拟）
--speed F：时间加速因子（mock 专用测试夹具；真实播放器恒 1）。
"""
import argparse
import json
import os
import sys
import time
from pathlib import Path


def atomic_json(path: Path, obj: dict) -> None:
    tmp = path.with_suffix(".tmp")
    tmp.write_text(json.dumps(obj), encoding="utf-8")
    os.replace(tmp, path)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--scenario", required=True)
    ap.add_argument("--scenario-name", required=True, choices=["S1", "S2", "S3"])
    ap.add_argument("--sample-dir", required=True)
    ap.add_argument("--speed", type=float, default=1.0)
    args = ap.parse_args()
    try:
        doc = json.loads(Path(args.scenario).read_text(encoding="utf-8"))
    except (FileNotFoundError, json.JSONDecodeError) as e:
        sys.exit(f"✘ 场景文件缺失或坏 JSON：{args.scenario} · {e}")
    out = Path(args.sample_dir)
    out.mkdir(parents=True, exist_ok=True)
    fps = doc["video"]["fps"]
    period = 1.0 / (fps * args.speed)  # 加速后的墙钟帧间隔
    first: dict = {}

    if args.scenario_name == "S1":
        rows = []
        for loop in range(doc["video"]["loops"]):
            for f in range(fps * int(doc["video"]["segment_seconds"])):
                presented = time.time_ns()
                if "first_presented_ns" not in first:
                    first["first_presented_ns"] = presented
                    first["pid"] = os.getpid()
                    atomic_json(out / "ready.json", first)
                boundary = 1 if (f == 0 and loop > 0) else 0  # 循环接缝后首帧（MR-1.1）
                rows.append(f"{presented},t0:f{f:04d},{boundary}")
                time.sleep(period)
        (out / "frames.csv").write_text("presented_at_ns,logical_id,boundary\n" + "\n".join(rows) + "\n", encoding="utf-8")
        return

    if args.scenario_name == "S2":
        rows, seeks = [], []
        for seq, j in enumerate(doc["s2"]["jumps"], 1):
            at = time.time_ns()
            seeks.append(json.dumps({"seq": seq, "track": j["track"], "target_s": j["target_s"], "at_ns": at}))
            first["last_seek_seq"] = seq
            first["last_first_presented_ns"] = at  # mock：立即呈现
            atomic_json(out / "ready.json", first)
            for f in range(fps * 3):  # 每跳后播 3s（≈40s 总长）
                presented = time.time_ns()
                rows.append(f"{presented},t{j['track']}:f{f:04d},0")
                time.sleep(period)
        (out / "frames.csv").write_text("presented_at_ns,logical_id,boundary\n" + "\n".join(rows) + "\n", encoding="utf-8")
        (out / "seeks.jsonl").write_text("\n".join(seeks) + "\n", encoding="utf-8")
        return

    # S3：scrub——latency.jsonl 每步 注入→首帧（mock：固定 33ms 模拟值 + 墙钟步进）
    lines = []
    for step in doc["s3"]["scrub"]:
        injected = time.time_ns()
        time.sleep(0.033 / args.speed)
        presented = time.time_ns()
        lines.append(json.dumps({"step": step["step"], "injected_ns": injected,
                                 "first_presented_ns": presented}))
        first["last_seek_seq"] = step["step"] + 1
        first["last_first_presented_ns"] = presented
        atomic_json(out / "ready.json", first)
        time.sleep((doc["s3"]["injection_interval_ms"] / 1000 - 0.033) / args.speed)
    (out / "latency.jsonl").write_text("\n".join(lines) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
