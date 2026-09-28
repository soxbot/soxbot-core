#!/usr/bin/env python3
"""#2-T1：统一素材生成（MR-1.1/1.2/1.8 + 每帧烧录帧号）。

产物 spikes/media-render/assets/seg{1,2,3}.mov（**不入 git**——SHA-256 入 manifest）：
- 视频 1080p60 all-intra（-g 1）·BT.709 三标·600 帧/段；帧号 Menlo 大字右下（逐像素确定→利于 T6 模板匹配）
- 音频 48kHz 立体声 PCM（s16le，**无编码器延迟→脉冲采样位精确**）：
  seg1 每帧等间隔脉冲轨（800 采样/脉冲，宽 8，幅 0.8，双声道）；seg2/3 数字静音（MR-1.2）
依赖：Pillow + numpy + ffmpeg（homebrew 9.x 无 drawtext → 帧渲染走 Pillow）
运行：python3 gen/make_assets.py
"""
import hashlib
import json
import subprocess
import sys
from pathlib import Path
from typing import IO

import numpy as np
from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "assets"
W, H, FPS, N = 1920, 1080, 60, 600  # 600 帧 = 10s
SR = 48000
PULSE_PERIOD = SR // FPS  # 800
PULSE_WIDTH = 8
PULSE_AMP = 0.8

def font(size: int):  # FreeTypeFont 为主；load_default 兜底返回 ImageFont——不标返回型
    for cand, idx in [("/System/Library/Fonts/Menlo.ttc", 0),
                      ("/System/Library/Fonts/Menlo.ttc", 1),
                      ("/System/Library/Fonts/Helvetica.ttc", 0)]:
        try:
            return ImageFont.truetype(cand, size, index=idx)
        except OSError:
            continue
    return ImageFont.load_default(size)  # Pillow ≥10.1 兜底

def make_audio(seg: int) -> np.ndarray:
    buf = np.zeros((SR * 10, 2), dtype=np.int16)
    if seg == 1:  # 仅轨道 1 携带脉冲轨（MR-1.2：其余轨静音，避免混叠无法归属）
        for k in range(N):  # 每帧一个脉冲（600 个）
            s = k * PULSE_PERIOD
            v = int(PULSE_AMP * 32767)
            buf[s : s + PULSE_WIDTH, :] = v
    return buf

def make_video(seg: int, f_big, f_small, stdin: IO[bytes]) -> None:
    for n in range(N):
        img = Image.new("RGB", (W, H), (16, 20, 24))
        d = ImageDraw.Draw(img)
        x = (n * 11) % (W - 60)  # 决定性运动条（scrub 可视性；帧间必有差异）
        d.rectangle([x, 200, x + 40, H - 200], fill=(48, 130, 200))
        d.text((40, 36), f"seg{seg}  1080p60  BT.709  all-intra", font=f_small, fill=(140, 150, 160))
        d.text((W - 40, H - 40), f"{n:06d}", font=f_big, fill=(240, 240, 240), anchor="rd")
        stdin.write(img.tobytes())  # RGB24 raw

def main() -> None:
    ASSETS.mkdir(exist_ok=True)
    f_big, f_small = font(150), font(36)
    manifest = {}
    for seg in (1, 2, 3):
        out = ASSETS / f"seg{seg}.mov"
        audio = ASSETS / f".seg{seg}.pcm"
        make_audio(seg).tofile(audio)
        cmd = ["ffmpeg", "-y", "-hide_banner", "-loglevel", "error",
               "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{W}x{H}", "-r", str(FPS), "-i", "pipe:0",
               "-f", "s16le", "-ar", str(SR), "-ac", "2", "-i", str(audio),
               "-c:v", "libx264", "-preset", "ultrafast", "-g", "1", "-keyint_min", "1",
               "-pix_fmt", "yuv420p", "-colorspace", "bt709",
               "-color_primaries", "bt709", "-color_trc", "bt709",
               # 实验定案（2026-09-29）：VUI 是唯一被 ffprobe/运行时稳定读取的通道——
               # colr 原子路线（-movflags +write_colr）已试写但 primaries/transfer 不被映射（probe=None）
               "-x264-params", "colormatrix=bt709:colorprim=bt709:transfer=bt709",
               "-c:a", "pcm_s16le", "-shortest", str(out)]
        with subprocess.Popen(cmd, stdin=subprocess.PIPE) as proc:
            stdin = proc.stdin
            if stdin is None:  # stdin=PIPE 保证非 None；类型收窄用
                sys.exit("✘ Popen stdin 管道未建立")
            make_video(seg, f_big, f_small, stdin)
            stdin.close()
            if proc.wait() != 0:
                sys.exit(f"✘ ffmpeg seg{seg} 编码失败")
        audio.unlink()
        data = out.read_bytes()
        manifest[f"seg{seg}.mov"] = {
            "sha256": hashlib.sha256(data).hexdigest(),
            "bytes": len(data),
            "spec": "1080p60 all-intra BT.709 · PCM 48k stereo · "
                    + ("脉冲轨 800样本/帧" if seg == 1 else "静音"),
        }
        print(f"✓ seg{seg}.mov  {len(data) / 1e6:.1f} MB")
    (ASSETS / "manifest.json").write_text(
        json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print("✓ manifest.json")

if __name__ == "__main__":
    main()
