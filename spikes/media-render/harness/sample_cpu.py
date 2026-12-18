#!/usr/bin/env python3
"""#2-T2：M4 采样器——S1 稳定窗口内进程树聚合 CPU 核数与 RSS 峰值（MR-1.16/M4 口径）。

- 窗口：首帧呈现（ready.json first_presented_ns）后 [start_s, end_s]（场景登记，默认取 m4.sample_window_s）
- CPU 绝对核数 = Δcputime(进程树求和) / Δwall（ps cputime 增量口径，非 %CPU 瞬时值）
- RSS 峰值 = 窗口内每采样点进程树 RSS 之和的最大值
- 进程树口径：pgid 组（播放器主进程 + 同组子进程）；README 登记该代理口径
产物：<sample-dir>/m4.json。玩家早退：以最后有效采样收口（<2 采样点 ⇒ fail-loud）。
"""
import argparse
import json
import subprocess
import sys
import time
from pathlib import Path


def cputime_to_s(s: str) -> float:
    parts = s.strip().split(":")
    if len(parts) == 2:  # MM:SS.cc
        m, sec = parts
        return int(m) * 60 + float(sec)
    if len(parts) == 3:  # HH:MM:SS.cc
        return int(parts[0]) * 3600 + int(parts[1]) * 60 + float(parts[2])
    raise ValueError(f"无法解析 cputime：{s!r}")


def tree_sample(pgid: str) -> tuple[float, int] | None:
    """返回 (进程树 cputime 和, RSS 和 KB)；组内无进程 ⇒ None。"""
    out = subprocess.run(["ps", "-o", "cputime=,rss=", "-g", pgid],
                         capture_output=True, text=True)
    cpu_total, rss_total = 0.0, 0
    for line in out.stdout.splitlines():
        fields = line.split()
        if len(fields) < 2:
            continue
        rss_total += int(fields[-1])
        cpu_total += cputime_to_s(fields[0])
    if cpu_total == 0.0 and rss_total == 0:
        return None
    return cpu_total, rss_total


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--pid", type=int, required=True)
    ap.add_argument("--scenario", required=True)
    ap.add_argument("--scenario-name", default="S1")
    ap.add_argument("--sample-dir", required=True)
    ap.add_argument("--ready-timeout-s", type=float, default=30.0)
    args = ap.parse_args()
    try:
        doc = json.loads(Path(args.scenario).read_text(encoding="utf-8"))
    except (FileNotFoundError, json.JSONDecodeError) as e:
        sys.exit(f"✘ 场景文件缺失或坏 JSON：{args.scenario} · {e}")
    sname = args.scenario_name.lower()
    start_s, end_s = (doc[sname]["m4"]["sample_window_s"]
                      if "m4" in doc.get(sname, {}) else doc["m4"]["sample_window_s"])
    interval_ms = doc["m4"]["sample_interval_ms"]
    out_dir = Path(args.sample_dir)
    ready = out_dir / "ready.json"

    t_deadline = time.monotonic() + args.ready_timeout_s
    first_ns = None
    while time.monotonic() < t_deadline:
        if ready.exists():
            try:
                d = json.loads(ready.read_text(encoding="utf-8"))
                first_ns = d.get("first_presented_ns")
                if first_ns:
                    break
            except json.JSONDecodeError:
                pass  # 原子替换前的中间读——下一轮重试
        time.sleep(0.01)
    if first_ns is None:
        sys.exit(f"✘ ready.json 首帧时间戳超时（{args.ready_timeout_s}s）")

    pgid_out = subprocess.run(["ps", "-o", "pgid=", "-p", str(args.pid)],
                              capture_output=True, text=True).stdout.strip()
    if not pgid_out:
        sys.exit(f"✘ pid {args.pid} 已退出或不可查（pgid 失败）")

    start_ns = first_ns + int(start_s * 1e9)
    end_ns = first_ns + int(end_s * 1e9)
    now = time.time_ns()
    if now < start_ns:
        time.sleep((start_ns - now) / 1e9)

    samples: list[tuple[float, float, int]] = []  # (wall_ns, cputime_单调包络, rss_sum)
    cum_max = 0.0  # 成员中途退出不回吐已耗 CPU（组内 cputime 和非单调时的包络处理）
    while True:
        now = time.time_ns()
        if now >= end_ns:
            break
        s = tree_sample(pgid_out)
        if s is not None:
            cum_max = max(cum_max, s[0])
            samples.append((now, cum_max, s[1]))
        time.sleep(interval_ms / 1000.0)
    if len(samples) < 2:
        sys.exit(f"✘ M4 采样点不足（{len(samples)}<2）——窗口内进程树无有效样本")

    w0, c0, _ = samples[0]
    w1, c1, _ = samples[-1]
    wall_s = (w1 - w0) / 1e9
    cores = (c1 - c0) / wall_s if wall_s > 0 else 0.0
    rss_peak_mb = max(r for _, _, r in samples) / 1024.0
    result = {"cores": round(cores, 4), "rss_peak_mb": round(rss_peak_mb, 2),
              "wall_s": round(wall_s, 3), "samples": len(samples), "pgid": int(pgid_out),
              "window_s": [start_s, end_s],
              "口径": "M4：Δcputime/Δwall（pgid 进程树聚合·cputime 单调包络：成员退出不回吐）·RSS 树和峰值"}
    (out_dir / "m4.json").write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n",
                                     encoding="utf-8")


if __name__ == "__main__":
    main()
