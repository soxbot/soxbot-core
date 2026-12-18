#!/usr/bin/env python3
"""#2-T1：素材核对清单自动化（T1 验收载体·MR-1.1/1.2/1.8 机械核对）。

核对项：容器/编码/分辨率/帧率/帧数/像素格式/BT.709 三标/all-intra/音频规格/
seg1 脉冲对齐（k×800 ±1 采样，600 个）/seg2-3 静音/SHA-256 与 manifest 一致。
产物 assets/verify_report.json；任何一项 FAIL ⇒ 退出码 1。
运行：python3 gen/verify_assets.py
"""
import hashlib
import json
import subprocess
import sys
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "assets"
SR = 48000
PULSE_PERIOD = 800
checks: list[dict] = []

def check(name: str, ok: bool, detail: str) -> None:
    checks.append({"name": name, "pass": bool(ok), "detail": detail})

def probe(path: Path, extra: list[str] | None = None) -> dict:
    cmd = ["ffprobe", "-hide_banner", "-loglevel", "error", "-of", "json"]
    if extra:
        cmd += extra
    cmd += [str(path)]
    try:
        out = subprocess.run(cmd, capture_output=True, text=True).stdout
        return json.loads(out)
    except (json.JSONDecodeError, FileNotFoundError, KeyError) as e:
        sys.exit(f"✘ ffprobe 失败（{path.name}）：{e}")

def pcm(path: Path) -> np.ndarray:
    raw = subprocess.run(["ffmpeg", "-v", "error", "-i", str(path), "-f", "s16le",
                          "-ac", "2", "-ar", str(SR), "-"], capture_output=True).stdout
    return np.frombuffer(raw, dtype=np.int16).reshape(-1, 2)

def main() -> None:
    try:
        manifest = json.loads((ASSETS / "manifest.json").read_text(encoding="utf-8"))
    except (FileNotFoundError, json.JSONDecodeError) as e:
        sys.exit(f"✘ manifest.json 缺失或坏 JSON（先跑 make_assets.py）：{e}")
    for seg in (1, 2, 3):
        p = ASSETS / f"seg{seg}.mov"
        st = probe(p, ["-show_streams", "-show_format", "-count_frames"])
        v = next(s for s in st["streams"] if s["codec_type"] == "video")
        a = next(s for s in st["streams"] if s["codec_type"] == "audio")
        tag = f"seg{seg}"
        check(f"{tag} 编码/分辨率", v["codec_name"] == "h264" and v["width"] == 1920 and v["height"] == 1080,
              f"{v['codec_name']} {v['width']}x{v['height']}")
        check(f"{tag} 帧率/帧数", v["r_frame_rate"] == "60/1" and v.get("nb_read_frames") == "600",
              f"{v['r_frame_rate']} · {v.get('nb_read_frames')} 帧")
        check(f"{tag} 时长 10.0s", abs(float(st["format"]["duration"]) - 10.0) <= 0.05,
              f"{float(st['format']['duration']):.3f}s")
        check(f"{tag} 像素格式/BT.709", v["pix_fmt"] == "yuv420p"
              and v.get("color_space") == "bt709" and v.get("color_primaries") == "bt709"
              and v.get("color_transfer") == "bt709",
              f"{v['pix_fmt']} · {v.get('color_space')}/{v.get('color_primaries')}/{v.get('color_transfer')}")
        kf = probe(p, ["-select_streams", "v", "-show_frames",
                       "-show_entries", "frame=key_frame"]).get("frames", [])
        n_i = sum(1 for f in kf if f["key_frame"] == 1)
        check(f"{tag} all-intra", len(kf) == 600 and n_i == 600, f"IDR {n_i}/600")
        check(f"{tag} 音频规格", a["sample_rate"] == "48000" and str(a["channels"]) == "2"
              and a["codec_name"] == "pcm_s16le", f"{a['codec_name']} {a['sample_rate']}Hz x{a['channels']}")  # channels 回 int
        arr = pcm(p)
        if seg == 1:
            loud = np.flatnonzero(np.abs(arr[:, 0]) > 0.5 * 32767)
            starts, prev = [], -10
            for i in loud:
                if i - prev > 1:
                    starts.append(int(i))
                prev = int(i)
            dev = max(abs(s - k * PULSE_PERIOD) for k, s in enumerate(starts)) if len(starts) == 600 else 10**9
            check(f"{tag} 脉冲对齐", len(starts) == 600 and dev <= 1,
                  f"{len(starts)} 脉冲 · 最大偏移 {dev} 采样（判据 ±1）")
        else:
            check(f"{tag} 静音", int(np.abs(arr).max()) == 0, f"峰值 {int(np.abs(arr).max())}")
        h = hashlib.sha256(p.read_bytes()).hexdigest()
        check(f"{tag} SHA-256 与 manifest 一致", h == manifest[f"seg{seg}.mov"]["sha256"], h[:16] + "…")
    (ASSETS / "verify_report.json").write_text(
        json.dumps({"all_pass": all(c["pass"] for c in checks), "checks": checks},
                   ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    for c in checks:
        print(("✓" if c["pass"] else "✘"), c["name"], "—", c["detail"])
    if not all(c["pass"] for c in checks):
        sys.exit("✘ 核对清单存在 FAIL")
    print(f"✓ 核对清单 {len(checks)}/{len(checks)} 全过")

if __name__ == "__main__":
    main()
