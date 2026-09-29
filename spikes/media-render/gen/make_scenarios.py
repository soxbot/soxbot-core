#!/usr/bin/env python3
"""#2-T1：场景与口径固化（MR-1.3~1.6 + S2 瞬态窗口落盘）。

产物 fixtures/scenarios.json——判定口径的**采数前登记**载体（TC-AC3-2）：
- S1：3 轨同播 60s（每轨素材循环 6 次；循环边界帧不计入 M1 分子/分母）
- S2：10 次随机定位跳转（固定种子，含跨轨、含向后；跳转后 500ms 瞬态排除）
- S3：连续 scrub 5s（固定 seek 序列 + 固定间隔）
- S4：resize/全屏/多显示器——仅录屏定性，不产生 CSV 判定行
运行：python3 gen/make_scenarios.py  （幂等：同种子必产出同一文件）
"""
import json
import random
from pathlib import Path

SEED = 20260929  # 登记种子（MR-1.4：固定种子/固定序列；复跑使用同一序列）
FPS = 60
SEG_SECONDS = 10.0
LOOPS = 6
TRACKS = 3

def s2_jumps() -> list[dict]:
    rng = random.Random(SEED)
    jumps = []
    cur = dict.fromkeys(range(TRACKS), 0.0)
    for i in range(10):
        t = rng.randrange(TRACKS)
        backward = i % 3 == 2  # 保底：每第 3 跳向后（含向后为 MR-1.4 硬性要求）
        if backward:
            target = round(rng.uniform(0.5, max(0.6, cur[t] - 0.5)), 3)
        else:
            target = round(rng.uniform(0.0, SEG_SECONDS - 0.5), 3)
        jumps.append({"seq": i, "track": t, "target_s": target,
                      "backward": target < cur[t], "at_s": round(2.0 + i * 3.5, 1)})
        cur[t] = target
    return jumps

def s3_scrub() -> list[dict]:
    # 连续 scrub 5s：固定 25 个 seek 目标，间隔 200ms（MR-1.5：固定 seek 序列与间隔）
    seq = []
    for i in range(25):
        phase = i / 24 * 2  # 0→2 往返（决定性扫掠）
        tri = 1 - abs(phase % 2 - 1)  # 三角波 0..1
        seq.append({"step": i, "at_ms": 200 * i,
                    "target_s": round(0.5 + tri * (SEG_SECONDS - 1.0), 3)})
    return seq

def main() -> None:
    # 合成流口径（2026-09-29 W2a 修正登记）：S1 的 frames.csv 每行 = 一个呈现的合成帧（vsync drawable），
    # 期望基数 = 60s × 60fps = 3600（与 Issue §4.3 已批口径一致）。
    # 原登记 boundary_excluded=TRACKS*(LOOPS-1)=15 把逐轨接缝计数与单流期望基数混算（算术缺陷：
    # 任何自洽实现下完美播放器都会得出负掉帧率）。三轨同钟锁步 → 接缝在合成帧上重合，
    # 合成流的接缝帧数 = LOOPS-1 = 5。修改依据：本文件头「改口径必须改脚本并重登记」+ MR-1.9（实现前钉死行语义）。
    s1_expected = FPS * 60  # 3600：60s × 60fps（合成流：每 vsync 一个呈现帧）
    boundary_excluded = LOOPS - 1  # 5：三轨锁步接缝重合，每个接缝一个合成 boundary 帧
    doc = {
        "seed": SEED,
        "generated_by": "gen/make_scenarios.py（幂等复现；改口径必须改脚本并重登记）",
        "video": {"w": 1920, "h": 1080, "fps": FPS, "segment_seconds": SEG_SECONDS,
                  "segments": TRACKS, "loops": LOOPS},
        "s1": {
            "mr": "MR-1.3",
            "desc": "3 轨同播 60 秒连续播放；每轨素材循环 6 次填充",
            "expected_total_presentations": s1_expected,
            "boundary_excluded": boundary_excluded,
            "expected_counted_presentations": s1_expected - boundary_excluded,
            "loop_semantics": "frames.csv 每行 = 一个呈现的合成帧（W2a 修正：合成流口径）；"
                              "播放器在循环接缝后首个合成帧标 boundary=1（三轨同钟锁步→接缝重合）；"
                              "M1 = (expected_counted − 非boundary实呈)/expected_counted（MR-1.1 口径）",
            "stable_window_s": [2.0, 58.0],  # M2 S1 判定窗口（排除起播前 2s；R2-2）
        },
        "s2": {
            "mr": "MR-1.4",
            "desc": "10 次随机定位跳转（固定种子；含跨轨、含向后）",
            "jumps": s2_jumps(),
            "transient_rule": "每次跳转后排除首个 500ms；跳转后稳定 ≥1s 起算判定窗口（R2-2）",
            "total_s": 40.0,
        },
        "s3": {
            "mr": "MR-1.5",
            "desc": "连续 scrub 5 秒；统一 CGEvent 注入（MR-1.15），首帧更新走 ready.json 轮询",
            "scrub": s3_scrub(),
            "injection_interval_ms": 200,
        },
        "s4": {"mr": "MR-1.6", "desc": "resize/全屏/多显示器——仅录屏 + 定性记录，不产生 CSV 判定行"},
        "m4": {"mr": "MR-1.16/M4",
               "cpu_cores": "Δcputime/Δwall（进程树聚合，含子进程）",
               "rss": "稳定期峰值",
               "sample_window_s": [2.0, 58.0], "sample_interval_ms": 250},
    }
    out = Path(__file__).resolve().parent.parent / "fixtures" / "scenarios.json"
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(doc, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"✓ {out}")

if __name__ == "__main__":
    main()
