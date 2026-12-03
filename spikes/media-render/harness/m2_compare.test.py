#!/usr/bin/env python3
"""#2-T6：M2 比对器自校验（统计自校验判例：harness/measure.test.sh 同款思路）。

不依赖真机采集，合成一组**已知真值**的 M2 产物目录，验证 m2_compare.py 能测回已知漂移：
  - 合成 frames.bin/idx.jsonl：按 make_assets.py 同构渲染帧号 0..N-1，PTS = k·(1/60) + 已知漂移
  - 合成 audio.wav：脉冲轨，起点 = k·800 采样（严格 60Hz）
  - 断言：测回 drift_ms_max ≈ 注入漂移（±1.5ms 容差），且 pass/fail 判定与注入一致

覆盖用例：
  T1 零漂移 → pass（|drift| ≈ 0）
  T2 +10ms 漂移 → pass（< 16.67ms 阈值）
  T3 -20ms 漂移 → fail（> 1 帧，量化可分辨）
  T4 帧号识别鲁棒性：抽掉 5% 帧 + 加噪声 → 识别率仍 ≥90% 且漂移结论不变

运行：python3 harness/m2_compare.test.py
"""
import json
import shutil
import subprocess
import sys
import tempfile
import wave
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).resolve().parent
SR = 48000
VIDEO_FPS = 60
PULSE_PERIOD = SR // VIDEO_FPS
PULSE_AMP = 0.8
PULSE_WIDTH = 8
CROP_W, CROP_H, DS = 600, 200, 2      # 与采集器默认一致
CW, CH = CROP_W // DS, CROP_H // DS

def font(size=150):
    for cand, idx in [("/System/Library/Fonts/Menlo.ttc", 0),
                      ("/System/Library/Fonts/Menlo.ttc", 1),
                      ("/System/Library/Fonts/Helvetica.ttc", 0)]:
        try:
            return ImageFont.truetype(cand, size, index=idx)
        except OSError:
            continue
    return ImageFont.load_default(size)

def render_cell(n: int, noise_seed=None) -> np.ndarray:
    """与 make_assets.py + m2_compare.frame_digit_template 完全同构的裁剪格（灰度 R 通道）。"""
    img = Image.new("RGB", (CROP_W, CROP_H), (16, 20, 24))
    d = ImageDraw.Draw(img)
    d.text((CROP_W - 40, CROP_H - 40), f"{n:06d}", font=font(150),
           fill=(240, 240, 240), anchor="rd")
    arr = np.asarray(img, dtype=np.uint8)[:, :, 0]
    cell = arr[::DS, ::DS]
    if noise_seed is not None:
        rng = np.random.default_rng(noise_seed)
        cell = np.clip(cell.astype(np.int16) + rng.integers(-6, 7, cell.shape), 0, 255).astype(np.uint8)
    return cell

def make_audio(frames: int, drift_ms: float) -> np.ndarray:
    """脉冲轨：声学起点 = k·800 采样（音频时间恒为真值）；返回 int16 立体声。"""
    total = frames * PULSE_PERIOD + PULSE_PERIOD
    buf = np.zeros((total, 2), dtype=np.int16)
    v = int(PULSE_AMP * 32767)
    for k in range(frames):
        s = k * PULSE_PERIOD
        buf[s:s + PULSE_WIDTH, :] = v
    return buf

def build_case(tmp: Path, drift_ms: float, drop_rate=0.0, noise=False, frames=180):
    """合成一套产物目录。视频 PTS = 音频真值 + drift（正值 = 视频晚于音频）。"""
    tmp.mkdir(parents=True, exist_ok=True)
    idx_lines, cells = [], []
    drop_every = int(1 / drop_rate) if drop_rate > 0 else 0
    for k in range(frames):
        if drop_every and k % drop_every == 0:
            continue
        n = k % 600
        cell = render_cell(n, noise_seed=k if noise else None)
        cells.append(cell.tobytes())
        pts_ns = int((k / VIDEO_FPS + drift_ms / 1000.0) * 1e9)
        idx_lines.append({"seq": len(cells) - 1, "pts_ns": pts_ns,
                          "offset": (len(cells) - 1) * CW * CH, "len": CW * CH,
                          "width": CW, "height": CH})
    (tmp / "frames.bin").write_bytes(b"".join(cells))
    (tmp / "frames.idx.jsonl").write_text("\n".join(json.dumps(x) for x in idx_lines) + "\n")
    audio = make_audio(frames, drift_ms)
    with wave.open(str(tmp / "audio.wav"), "wb") as w:
        w.setnchannels(2); w.setsampwidth(2); w.setframerate(SR)
        w.writeframes(audio.tobytes())
    (tmp / "meta.json").write_text(json.dumps({
        "fps": 150.0, "fps_pass": True, "quant_err_p95_ms": 6.0,
        "frames": len(cells), "audio_samples": int(audio.size),
        "crop": {"w": CW, "h": CH, "downscale": DS, "crop_w": CROP_W, "crop_h": CROP_H},
    }, indent=2))
    return tmp

def run_compare(dirpath: Path, scenario="S1", window=None):
    cmd = [sys.executable, str(HERE / "m2_compare.py"), "--dir", str(dirpath),
           "--scenario", scenario]
    if window:
        cmd += ["--window-stable", str(window[0]), str(window[1])]
    p = subprocess.run(cmd, capture_output=True, text=True)
    dj = dirpath / "drift.json"
    d = json.loads(dj.read_text()) if dj.exists() else None
    return p.returncode, d, p.stdout + p.stderr

CASES = [
    # (名字, 注入漂移ms, drop_rate, noise, 期望 pass)
    ("T1 零漂移", 0.0, 0.0, False, True),
    ("T2 +10ms 漂移", 10.0, 0.0, False, True),
    ("T3 -20ms 漂移", -20.0, 0.0, False, False),
    ("T4 5%丢帧+噪声鲁棒", 5.0, 0.05, True, True),
]

def main():
    base = Path(tempfile.mkdtemp(prefix="m2cmp-test-"))
    fails = []
    print(f"== M2 比对器自校验（{len(CASES)} 用例）==")
    for name, drift, drop, noise, expect_pass in CASES:
        d = build_case(base / name.replace(" ", "_"), drift, drop, noise)
        # 判定窗口放宽到全片（合成数据无起播瞬态）
        rc, res, log = run_compare(d, window=(0.0, 3.0))
        if res is None:
            fails.append((name, f"无 drift.json（rc={rc}）：{log[-400:]}"))
            print(f"✘ {name}: 无比对结果")
            continue
        got = res["drift_ms_max"]
        ok_drift = abs(got - drift) <= 1.5
        ok_pass = res["pass"] == expect_pass
        ok_ident = res["ident_rate"] >= 0.90
        status = "✓" if (ok_drift and ok_pass and ok_ident) else "✘"
        print(f"{status} {name}: 测回 {got:+.2f}ms（真值 {drift:+.1f}）· pass={res['pass']}"
              f"（期望 {expect_pass}）· 识别率 {res['ident_rate']:.1%}")
        if not (ok_drift and ok_pass and ok_ident):
            fails.append((name, f"drift={got} vs {drift}; pass={res['pass']} vs {expect_pass}; ident={res['ident_rate']}"))
    shutil.rmtree(base, ignore_errors=True)
    print(f"== 结果：{len(CASES) - len(fails)}/{len(CASES)} 通过 ==")
    if fails:
        for n, why in fails:
            print(f"  ✘ {n}: {why}", file=sys.stderr)
        sys.exit(1)
    print("✓ M2 比对器自校验全过")

if __name__ == "__main__":
    main()