#!/usr/bin/env python3
"""#2-T2：指标计算 + 120 判定样本单元校验（TC-AC2-2/AC2-3 口径）。

compute：读 sample-dir 产物 → 追加 CSV 行（scenario,label,sample,metric,value,unit）
  S1: m1_drop(%)·m4_cores·m4_rss_mb   S2: frames（M2 判定为 T6 采集面，T2 记完整性哨兵）
  S3: m3_ms（latency.jsonl 中位数·nearest-rank 与 lib_stats.sh 同口径）
validate：results/<S>/<label>.csv 逐样本单元核对必需指标 → 总数应 = 场景×路径×N。
"""
import argparse
import json
import math
import sys
from pathlib import Path

REQUIRED = {"S1": {"m1_drop", "m4_cores", "m4_rss_mb"},
            "S2": {"frames"}, "S3": {"m3_ms"}}

def median(vals: list[float]) -> float:
    xs = sorted(vals)
    n = len(xs)
    if n == 0:
        raise ValueError("空序列")
    return xs[(n - 1) // 2] if n % 2 else (xs[n // 2 - 1] + xs[n // 2]) / 2

def m1_from_frames(path: Path, expected_counted: int) -> tuple[float, int]:
    # #2-T6 修订（MR-1.13 R2 重登记的机械推论）：呈现基线 120Hz vsync 下，60fps 媒体帧每帧被采样
    # 成对重复（实测 gap p50=8.32ms、unique=600、rows≈2×60fps）。「计数呈现」= 媒体帧推进事件
    #（logical_id 相对前一行变化），vsync 重复采样不计入分子分母——与 60Hz 口径的「每行=一帧呈现」等价。
    counted = 0
    prev = None
    lines = path.read_text(encoding="utf-8").splitlines()[1:]  # 跳过表头
    for ln in lines:
        parts = ln.split(",")
        if len(parts) == 3 and parts[2] == "0":  # boundary=1 不计入分子分母（MR-1.1）
            if parts[1] != prev:
                counted += 1
                prev = parts[1]
    return (expected_counted - counted) / expected_counted * 100.0, counted

def m3_from_latency(path: Path) -> float:
    vals = []
    for ln in path.read_text(encoding="utf-8").splitlines():
        if ln.strip():
            try:
                d = json.loads(ln)
            except json.JSONDecodeError as e:
                raise ValueError(f"latency.jsonl 坏行：{ln!r}（{e}）") from e
            vals.append((d["first_presented_ns"] - d["injected_ns"]) / 1e6)
    return median(vals)

def cmd_compute(a: argparse.Namespace) -> None:
    try:
        doc = json.loads(Path(a.scenario).read_text(encoding="utf-8"))
    except (FileNotFoundError, json.JSONDecodeError) as e:
        sys.exit(f"✘ 场景文件缺失或坏 JSON：{a.scenario} · {e}")
    sd = Path(a.sample_dir)
    rows: list[tuple[str, str, str]] = []  # (metric, value, unit)
    if a.scenario_name == "S1":
        s1 = doc["s1"]
        drop, counted = m1_from_frames(sd / "frames.csv", s1["expected_counted_presentations"])
        rows.append(("m1_drop", f"{drop:.4f}", "percent"))
        try:
            m4 = json.loads((sd / "m4.json").read_text(encoding="utf-8"))
        except (FileNotFoundError, json.JSONDecodeError) as e:
            sys.exit(f"✘ m4.json 缺失或坏 JSON（先跑 sample_cpu.py）：{e}")
        rows.append(("m4_cores", f"{m4['cores']:.4f}", "cores"))
        rows.append(("m4_rss_mb", f"{m4['rss_peak_mb']:.2f}", "MB"))
    elif a.scenario_name == "S2":
        n = sum(1 for ln in (sd / "frames.csv").read_text(encoding="utf-8").splitlines()[1:] if ln.strip())
        rows.append(("frames", str(n), "count"))
    else:
        rows.append(("m3_ms", f"{m3_from_latency(sd / 'latency.jsonl'):.3f}", "ms"))
    csv = Path(a.csv)
    if not csv.exists():
        csv.parent.mkdir(parents=True, exist_ok=True)
        csv.write_text("scenario,label,sample,metric,value,unit\n", encoding="utf-8")
    with csv.open("a", encoding="utf-8") as f:
        for metric, value, unit in rows:
            f.write(f"{a.scenario_name},{a.label},{a.sample_id},{metric},{value},{unit}\n")

def cmd_validate(a: argparse.Namespace) -> int:
    results = Path(a.results)
    total, problems = 0, []
    for sname in a.scenarios.split(","):
        base = results / sname
        if not base.exists():
            problems.append(f"{sname}: 无结果目录")
            continue
        for label_dir in sorted(p for p in base.iterdir() if p.is_dir()):
            label = label_dir.name
            csv_path = base / f"{label}.csv"
            dirs = sorted(d.name for d in label_dir.glob("sample-*"))
            csv_ids: dict[str, set[str]] = {}
            if csv_path.exists():
                for ln in csv_path.read_text(encoding="utf-8").splitlines()[1:]:
                    parts = ln.split(",")
                    if len(parts) == 6 and parts[2].startswith("sample-"):
                        csv_ids.setdefault(parts[2], set()).add(parts[3])
            total += len(dirs)
            if len(dirs) < a.expect_samples:
                problems.append(f"{sname}/{label}: 判定样本 {len(dirs)}<{a.expect_samples}")
            for d in dirs:
                lack = REQUIRED[sname] - csv_ids.get(d, set())
                if lack:
                    problems.append(f"{sname}/{label}/{d}: 缺指标 {sorted(lack)}")
                # #2-T6 机械判据：S1 slot 斜率（logical_id 媒体推进 / 墙钟）须 ≈1.0x。
                # oneVsync 竞态（CVDisplayLinkGetActualOutputVideoRefreshPeriod 返回 0）会让
                # slot 以 2× 推进 → m1_drop 负值；此处以帧推进中位斜率 fail-loud 拦截坏样本。
                if sname == "S1":
                    import statistics
                    fr = Path(label_dir) / d / "frames.csv"
                    try:
                        frs = [ln.split(",") for ln in
                               fr.read_text(encoding="utf-8").splitlines()[1:] if ln.strip()]
                        if len(frs) >= 700:
                            ts = [int(r[0]) / 1e9 for r in frs]
                            ids = [int(r[1].split("f")[1]) for r in frs]
                            seg, media, prev = 0, [], -1
                            for idx in ids:
                                if idx < prev:
                                    seg += 1
                                prev = idx
                                media.append(seg * 600 + idx)
                            slopes = [ (media[k]/60 - media[k-600]/60) / (ts[k]-ts[k-600])
                                       for k in range(600, len(ts), 300) if ts[k]-ts[k-600] > 0.1 ]
                            med = statistics.median(slopes) if slopes else 0.0
                            # #2-T6 判据修订（正式采集实证）：[0.9,1.1] 对称窗会误伤环境节拍噪声——
                            # WindowServer 抢占拖慢 CVDisplayLink tick（9-10ms，120Hz 名义 8.33ms），
                            # slot 斜率随之 0.82-0.88x（媒体推进率=1000/tickAvg/2，实证模型比率 std 0.06）。
                            # oneVsync 竞态的指纹是 >1.5x 抢跑；节拍噪声只会 <1.0x。上限保留 1.1，
                            # 下限放宽 0.75（tick≤11.1ms；再慢即负载失控仍 fail-loud）。
                            if not (0.75 <= med <= 1.1):
                                problems.append(
                                    f"{sname}/{label}/{d}: slot 斜率 {med:.3f}x 超出 [0.75,1.1]（竞态抢跑/负载失控）")
                    except (OSError, ValueError, IndexError):
                        problems.append(f"{sname}/{label}/{d}: frames.csv 缺失或坏行")
            for sid in csv_ids:
                if sid not in dirs:
                    problems.append(f"{sname}/{label}/{sid}: CSV 有行但样本目录缺失（双向一致被破坏）")
    expect = a.expect_samples * len(a.scenarios.split(",")) * a.expect_labels
    print(f"validate: 判定样本单元 {total}（期望 {expect}）")
    for p in problems:
        print(f"  ✘ {p}")
    if problems:
        print("validate: FAIL")
        return 1
    print("validate: PASS")
    return 0

def main() -> None:
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    c = sub.add_parser("compute")
    c.add_argument("--scenario", required=True)
    c.add_argument("--scenario-name", required=True, choices=["S1", "S2", "S3"])
    c.add_argument("--sample-dir", required=True)
    c.add_argument("--csv", required=True)
    c.add_argument("--label", required=True)
    c.add_argument("--sample-id", required=True)
    c.set_defaults(fn=cmd_compute)
    v = sub.add_parser("validate")
    v.add_argument("--results", required=True)
    v.add_argument("--scenarios", default="S1,S2,S3")
    v.add_argument("--expect-samples", type=int, default=20)
    v.add_argument("--expect-labels", type=int, default=2)
    v.set_defaults(fn=cmd_validate)
    a = ap.parse_args()
    try:
        sys.exit(a.fn(a))
    except (FileNotFoundError, json.JSONDecodeError, ValueError, KeyError) as e:
        sys.exit(f"✘ metrics：{e}")

if __name__ == "__main__":
    main()
