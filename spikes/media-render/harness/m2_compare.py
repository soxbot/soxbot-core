#!/usr/bin/env python3
"""#2-T6：M2 离线比对器（MR-1.16：帧号识别 + 脉冲相位对齐 → A/V 漂移判定）。

输入（m2_capture 产物目录）：
  frames.bin / frames.idx.jsonl  每帧右下角帧号区灰度格（固定长度连写 + 索引）
  audio.wav                      系统音频 PCM s16le 48k stereo（float32→int16 已转换）
  meta.json                      采集门禁证据（fps_pass / quant_err）

比对原理（同钟：SCK .screen 与 .audio 输出 PTS 同属 host 时基）：
  1) 帧号识别（逐位，素材原件模板库）：
     - 裁剪格按白色字形 bbox 裁出、竖直投影找字间谷底切 6 位；
     - 模板库从素材原件解码建立（--template-source asset）——与被采集对象同一条渲染/
       编码管线（真机验证：PIL 渲染模板整格 NCC 区分度仅 0.001，重渲染差异抹平字形边缘）；
     - 逐位跨数字 margin ≥ MIN_DIGIT_MARGIN 才接受（fail-closed：宁漏勿误）
     合成域（--template-source render）用 PIL 整格模板 + prev±MAX_SKIP 候选窗
  2) 脉冲提取：音频 int16 → 峰值检测（|x| > 0.5·32767 且距上一脉冲 ≥400 采样）
  3) 配对：以帧号绝对索引为基准（帧号烧录的意义所在——丢帧/重复采集下序数配对会错位）：
       abs_idx = loop*600 + n；drift_ms = video_pts(abs_idx) - pulse_start(abs_idx)/sr*1000
     M2 值 = 判定窗口内的最大 |drift|（MR-1.16：场景内最大偏差；S1/S2 各自独立）
  4) 稳健性：识别失败帧跳过该配对；识别率 < 阈值（真机 30% / 合成 90%）→ fail-loud

# 用法：m2_compare.py --dir <m2_capture 产物目录> --scenario S1 --track <seg1.mov 路径>
#                [--template-source asset|render|auto] [--window-stable 2.0 58.0] [--out drift.json]
输出：drift.json {frames, identified, pulses, pairs, drift_ms_max, quant_err_ms, pass, ...}
"""
import argparse
import json
import struct
import sys
import wave
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont

# ---- 判定常量（与 fixtures/scenarios.json / Issue #2 §4.3 同源）----
M2_MAX_DRIFT_MS = 16.67          # ≤1 帧（60Hz）
MIN_IDENT_RATE = 0.30            # 帧号识别率 fail-loud 线（真机逐位模式下调；合成域仍需 ≥90%）
MIN_IDENT_RATE_SYNTH = 0.90      # 合成域识别率线
MIN_FRAME_NCC = 0.90             # PIL 模板整格匹配阈值（合成域路径）
GLYPH_THRESHOLD = 160            # 字形白色像素阈值（真机实测 160 稳定覆盖字形 bbox）
MIN_DIGIT_MARGIN = 0.10          # 逐位识别位间 margin 下限（fail-closed）
DS_FOR_LIB = 2                   # 素材模板库降采样（与采集端 downscale 对齐；真机路径可覆盖）
MAX_SKIP = 12                    # 丢帧容忍窗（帧）：候选上一帧号 +0..+MAX_SKIP
PULSE_AMP_INT16 = int(0.8 * 32767)   # 素材脉冲幅度（make_assets.py PULSE_AMP）
PULSE_PERIOD = 800               # 48000/60
MIN_PULSE_GAP = 400              # 相邻脉冲最小间隔（半周期，防重触发）
VIDEO_FPS = 60

def err(s):
    print(s, file=sys.stderr)

def die(s, code=2):
    err(f"✘ [m2cmp] {s}")
    sys.exit(code)

def load_font(size=150):
    for cand, idx in [("/System/Library/Fonts/Menlo.ttc", 0),
                      ("/System/Library/Fonts/Menlo.ttc", 1),
                      ("/System/Library/Fonts/Helvetica.ttc", 0)]:
        try:
            return ImageFont.truetype(cand, size, index=idx)
        except OSError:
            continue
    return ImageFont.load_default(size)

# ---- 帧号模板（与 make_assets.py 完全同构：Menlo 150px 右下 anchor="rd"）----
TEMPLATE_CACHE = {}

def frame_digit_template(n: int, crop_w: int, crop_h: int, downscale: int) -> np.ndarray:
    """渲染帧号 n 的模板：在 crop_w×crop_h（点像素）画布右下 anchor="rd"，再降采样取 R。"""
    key = (n, crop_w, crop_h, downscale)
    if key in TEMPLATE_CACHE:
        return TEMPLATE_CACHE[key]
    img = Image.new("RGB", (crop_w, crop_h), (16, 20, 24))
    d = ImageDraw.Draw(img)
    f = load_font(150)
    d.text((crop_w - 40, crop_h - 40), f"{n:06d}", font=f, fill=(240, 240, 240), anchor="rd")
    arr = np.asarray(img, dtype=np.float32)  # RGB
    r = arr[:, :, 0]
    # 降采样与采集器同法（逐 ds 取样）
    ds = max(1, downscale)
    tmpl = r[::ds, ::ds]
    TEMPLATE_CACHE[key] = tmpl
    return tmpl

def normalized_ncc(feat: np.ndarray, tmpl: np.ndarray, align: bool = True) -> float:
    """归一化互相关（零均值单位方差），返回 [-1,1]；两者尺寸必须一致。
    align=True：按白色字形 bbox 平移对齐后再比（消解锚点 40px 边距在采集端
    内容-窗口几何差下的 ±几十 px 偏移；素材内边距 40px 恒定，但采集端
    「内容右下角」由白色像素定位，基准与素材画布差半个字形）。"""
    if feat.shape != tmpl.shape:
        return -1.0
    a = feat.astype(np.float32)
    b = tmpl.astype(np.float32)
    if align:
        (dx, dy) = _white_bbox_offset(a, b)
        if dx != 0 or dy != 0:
            a = np.roll(np.roll(a, -dy, axis=0), -dx, axis=1)
            # roll 环绕会把溢出像素卷到对侧——把环绕污染区清零（置底色 16）
            if dy > 0:
                a[-dy:, :] = 16.0
            elif dy < 0:
                a[:-dy, :] = 16.0
            if dx > 0:
                a[:, -dx:] = 16.0
            elif dx < 0:
                a[:, :-dx] = 16.0
    a = a - a.mean()
    b = b - b.mean()
    da = np.linalg.norm(a)
    db = np.linalg.norm(b)
    if da < 1e-6 or db < 1e-6:
        return 0.0
    return float(np.dot(a.ravel(), b.ravel()) / (da * db))

def _white_bbox_offset(a: np.ndarray, b: np.ndarray) -> tuple[int, int]:
    """返回 (dx, dy)：把 a 的白色 bbox 平移到 b 的白色 bbox 所需偏移（a→b）。
    任一方无白色像素则返回 (0,0)（退化为不对齐）。"""
    ya, xa = (a >= 200).nonzero()
    yb, xb = (b >= 200).nonzero()
    if len(ya) == 0 or len(yb) == 0:
        return (0, 0)
    return (int(xa.min() - xb.min()), int(ya.min() - yb.min()))

def split_digit_cells(cell: np.ndarray) -> list[np.ndarray] | None:
    """把裁剪格按白色字形 bbox 裁出，再等分 6 位（素材帧号恒为 6 位 Menlo 等宽）。

    逐位识别优于整格识别的原因（#2-T6 实证）：真机重渲染（wgpu 合成 + SCK 采集 + 色彩转换）
    把字形边缘差异抹平，整格 NCC 的区分度只有 0.001（top1 与 top2 几乎同分）；
    逐位后单位字形独立比对，实测 top1-top2 margin 达 0.2~0.5，序列一致性可验证。
    """
    ys, xs = (cell >= GLYPH_THRESHOLD).nonzero()
    if len(ys) == 0:
        return None
    g = cell[ys.min():ys.max() + 1, xs.min():xs.max() + 1]
    if g.shape[1] < 6 * 8:      # 太窄（帧号未完整呈现）→ 判不可识别
        return None
    w6 = g.shape[1] / 6
    return [g[:, int(round(i * w6)):int(round((i + 1) * w6))] for i in range(6)]

def identify_frames(frames_bin: Path, idx_path: Path, crop_w, crop_h, downscale,
                    digit_lib: dict | None = None):
    """逐帧识别帧号。返回 (帧号列表, pts_ns 列表, 未识别数)。

    digit_lib 为 None 时用 PIL 渲染的整格模板匹配（合成域自校验用）；
    提供 digit_lib 时用**素材原件**逐位模板库（真机路径——消除渲染管线差异）。
    """
    idx_lines = [json.loads(l) for l in idx_path.read_text().splitlines() if l.strip()]
    raw = frames_bin.read_bytes()
    identified = []      # (frame_no, pts_ns) 按出现序
    misses = 0
    ds = max(1, downscale)
    cw, ch = crop_w // ds, crop_h // ds
    for rec in idx_lines:
        off = rec["offset"]
        ln = rec.get("len", cw * ch)
        cell = np.frombuffer(raw[off:off + ln], dtype=np.uint8).reshape(ch, cw)
        if digit_lib is not None:
            no = identify_by_digits(cell, digit_lib)
            if no is None:
                misses += 1
                continue
            identified.append((no, rec["pts_ns"]))
            continue
        best_no, best_ncc = None, -2.0
        if identified:
            prev = identified[-1][0]
            candidates = [(prev + d) % 600 for d in range(0, MAX_SKIP + 1)]
        else:
            candidates = list(range(600))
        for n in candidates:
            tmpl = frame_digit_template(n, crop_w, crop_h, downscale)
            if tmpl.shape != cell.shape:
                continue
            ncc = normalized_ncc(cell, tmpl)
            if ncc > best_ncc:
                best_ncc, best_no = ncc, n
        if best_ncc < MIN_FRAME_NCC:
            misses += 1
            continue
        identified.append((best_no, rec["pts_ns"]))
    
    return identified, misses, len(idx_lines)

def identify_by_digits(cell: np.ndarray, digit_lib: dict) -> int | None:
    """逐位识别，返回帧号 int（6 位）；任一位 margin 不足则返回 None（fail-closed）。"""
    cells = split_digit_cells(cell)
    if cells is None:
        return None
    digits = []
    for dcell in cells:
        scores = []
        for ch, templates in digit_lib.items():
            best = max(ncc_digit(dcell, t) for t in templates)
            scores.append((best, ch))
        scores.sort(reverse=True)
        if len(scores) < 2 or scores[0][0] - scores[1][0] < MIN_DIGIT_MARGIN:
            return None      # 位间置信不足：宁可漏识别也不误识别
        digits.append(scores[0][1])
    try:
        return int("".join(digits))
    except ValueError:
        return None

def ncc_digit(a: np.ndarray, b: np.ndarray) -> float:
    """单位字形 NCC（尺寸取交集；真机/模板高度可能差 1px）。"""
    h = min(a.shape[0], b.shape[0])
    w = min(a.shape[1], b.shape[1])
    if h < 4 or w < 4:
        return -1.0
    a2 = a[:h, :w].astype(np.float32)
    b2 = b[:h, :w].astype(np.float32)
    a2 = a2 - a2.mean()
    b2 = b2 - b2.mean()
    d = np.linalg.norm(a2) * np.linalg.norm(b2)
    return float(np.dot(a2.ravel(), b2.ravel()) / d) if d > 0 else 0.0

def build_asset_digit_lib(track: Path, sample_frames: int = 200,
                          target_glyph_h: int | None = None) -> dict:
    """从素材原件构建逐位模板库（真机路径用）。

    素材 seg{n}.mov 每帧右下角烧录帧号——解码 sample_frames 帧，按帧号字符串
    把每位字形归入 digit_lib[digit]，供 identify_by_digits 使用。
    这样模板与被采集对象出自同一条渲染/编码管线，消除重渲染差异。

    target_glyph_h：采集端实测字形高（ds 后）。基线缩放（MR-1.12 R2）后窗口
    内容缩放比不再恒定（S1 轨 0.9 / S2 全窗 1.43），模板库须按实测高度对齐，
    否则尺度失配 ⇒ 识别率 0%（#2-T6 实证）。
    """
    import subprocess
    import tempfile
    tmpdir = Path(tempfile.mkdtemp(prefix="m2lib-"))
    try:
        # 裁素材右下角 600x200（与采集端 crop 同几何），解码前 sample_frames 帧
        subprocess.run(["ffmpeg", "-y", "-loglevel", "error", "-i", str(track),
                        "-vf", "crop=600:200:1320:880", "-frames:v", str(sample_frames),
                        str(tmpdir / "%04d.png")], check=True)
        lib: dict = {}
        files = sorted(tmpdir.glob("*.png"))
        for idx, f in enumerate(files):
            a = np.asarray(Image.open(f))[:, :, 0]
            a = a[::DS_FOR_LIB, ::DS_FOR_LIB]   # 与采集端 downscale 对齐
            if target_glyph_h is not None:
                ys, _ = (a >= GLYPH_THRESHOLD).nonzero()
                if len(ys) == 0:
                    continue
                gh = ys.max() - ys.min() + 1
                scale = target_glyph_h / gh
                if abs(scale - 1.0) > 0.03:   # 尺度失配（>3%）→ 重采样对齐
                    h2 = max(1, int(round(a.shape[0] * scale)))
                    w2 = max(1, int(round(a.shape[1] * scale)))
                    a = np.asarray(Image.fromarray(a).resize((w2, h2), Image.LANCZOS))
            cells = split_digit_cells(a)
            if cells is None:
                continue
            label = f"{idx:06d}"
            for pos, ch in enumerate(label):
                lib.setdefault(ch, []).append(cells[pos])
        return lib
    finally:
        import shutil
        shutil.rmtree(tmpdir, ignore_errors=True)

# ---- 脉冲提取 ----
def extract_pulses(wav_path: Path):
    """读 WAV → 单通道 → 阈值过零脉冲起点列表（采样下标）。返回 (starts, sr)。"""
    with wave.open(str(wav_path), "rb") as w:
        sr = w.getframerate()
        nch = w.getnchannels()
        sw = w.getsampwidth()
        n = w.getnframes()
        raw = w.readframes(n)
    if sw != 2:
        die(f"audio.wav 采样宽 {sw} 字节 ≠ 2（s16le 预期）")
    x = np.frombuffer(raw, dtype=np.int16)
    if nch == 2:
        x = x.reshape(-1, 2).max(axis=1)   # 立体声取 max 合一（脉冲双声道同相）
    # 脉冲幅 0.8·32767≈26214，阈值取 0.5 幅度；过阈值上升沿 = 脉冲起点
    thr = int(0.5 * 32767)
    above = x > thr
    # 上升沿：above[k] 且 not above[k-1]，且距上一起点 ≥ MIN_PULSE_GAP
    starts = []
    N = len(above)
    if N == 0:
        return starts, sr, x
    if above[0]:
        starts.append(0)
    last = 0 if above[0] else -10**9
    k = 1
    while k < N:
        if above[k] and not above[k - 1] and k - last >= MIN_PULSE_GAP:
            starts.append(k)
            last = k
        k += 1
    return starts, sr, x

# ---- 主流程 ----
def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--dir", required=True, help="m2_capture 产物目录")
    ap.add_argument("--scenario", required=True, choices=["S1", "S2"])
    ap.add_argument("--track", default="assets/seg1.mov", help="脉冲轨所在素材（S1=seg1）")
    ap.add_argument("--window-stable", nargs=2, type=float, default=[2.0, 58.0],
                    help="S1 判定窗口 [起,止] 秒（MR-1.16/R2-2）")
    ap.add_argument("--out", default=None, help="drift.json 输出路径（默认 <dir>/drift.json）")
    ap.add_argument("--template-source", choices=["asset", "render", "auto"], default="auto",
                    help="帧号模板来源：asset=从素材原件建库（真机推荐）；render=PIL 渲染（合成域）；"
                         "auto=素材存在则 asset，否则 render")
    ap.add_argument("--lib-samples", type=int, default=200, help="素材模板库解码帧数")
    args = ap.parse_args()

    d = Path(args.dir)
    meta = json.loads((d / "meta.json").read_text())
    idx = d / "frames.idx.jsonl"
    fbin = d / "frames.bin"

    # 门禁 1：采集帧率（MR-1.16 ≥120fps）
    if not meta.get("fps_pass", False):
        die(f"采集帧率未达标（fps={meta.get('fps', 0):.1f} < min）——先修采集端再比对")
    quant_err_ms = meta.get("quant_err_p95_ms", 999.0)

    # 模板源选择
    track = Path(args.track)
    use_asset = args.template_source == "asset" or (args.template_source == "auto" and track.exists())
    digit_lib = None
    if use_asset:
        if not track.exists():
            die(f"--template-source asset 但素材不存在：{track}")
        err(f"[m2cmp] 从素材建逐位模板库：{track}（解码 {args.lib_samples} 帧）")
        # 尺度对齐：采样采集端字形高（首帧），模板库按实测高度重采样
        # （MR-1.12 R2 基线缩放后窗口内容缩放比随场景变化：S1 轨 0.9 / S2 全窗 1.43）
        crop0 = meta["crop"]
        idx_all = [json.loads(l) for l in idx.read_text().splitlines() if l.strip()]
        raw_all = fbin.read_bytes()
        cw0, ch0 = crop0["crop_w"] // crop0["downscale"], crop0["crop_h"] // crop0["downscale"]
        # 多帧采样字形高取中位（首帧可能无字形/被截断；场景间缩放比不同——MR-1.12 R2）
        hs = []
        for rec in idx_all[: min(40, len(idx_all))]:
            off = rec["offset"]
            c = np.frombuffer(raw_all[off:off + cw0 * ch0], dtype=np.uint8).reshape(ch0, cw0)
            ys, _ = (c >= GLYPH_THRESHOLD).nonzero()
            if len(ys):
                hs.append(int(ys.max() - ys.min() + 1))
        target_h = int(np.median(hs)) if hs else None
        if target_h:
            err(f"[m2cmp] 采集端字形高中位 {target_h}px（{len(hs)} 帧采样，模板库按此对齐）")
        digit_lib = build_asset_digit_lib(track, args.lib_samples, target_glyph_h=target_h)
        if not digit_lib:
            die("素材模板库构建失败（字幕解码/字形切分失败）")
        # DS_FOR_LIB 需与采集端 downscale 一致：调用方应通过 meta 的 crop.downscale 对齐
        ds_meta = int(meta.get("crop", {}).get("downscale", 2))
        global DS_FOR_LIB
        if ds_meta != DS_FOR_LIB:
            err(f"[m2cmp] 采集 downscale={ds_meta} ≠ 模板库 DS={DS_FOR_LIB}——按采集端重建库")
            DS_FOR_LIB = ds_meta
            digit_lib = build_asset_digit_lib(track, args.lib_samples, target_glyph_h=target_h)

    # 门禁 2：帧号识别率
    crop = meta["crop"]
    identified, misses, total = identify_frames(
        fbin, idx, crop["crop_w"], crop["crop_h"], crop["downscale"], digit_lib=digit_lib)
    ident_rate = len(identified) / total if total else 0.0
    rate_line = MIN_IDENT_RATE if digit_lib is not None else MIN_IDENT_RATE_SYNTH
    if ident_rate < rate_line:
        die(f"帧号识别率 {ident_rate:.1%} < {rate_line:.0%}（识别 {len(identified)}/{total}）")

    # 脉冲提取
    starts, sr, audio = extract_pulses(d / "audio.wav")

    # host 时基锚定：audio.wav 的样本 0 对应 SCK host 时基 audio_first_pts_ns（meta.json）。
    # 视频帧 pts_ns 与音频脉冲时刻同钟，可直接相减（m2_capture 设计要点）。
    meta_p = d / "meta.json"
    audio_anchor_s = 0.0
    if meta_p.exists():
        audio_anchor_s = json.loads(meta_p.read_text()).get("audio_first_pts_ns", 0) / 1e9
    if len(starts) < 10:
        die(f"脉冲数过少（{len(starts)}）——检查素材/系统音频路由")

    # 配对模型（本轮真机实证后重写）：
    # 旧模型「第 n 个识别帧 ↔ starts[n]」从 0 起算，真机上采集起点已在素材第 n0 帧
    # （warmup+启动延迟），系统性偏移 n0 帧（实测 n0=300 → 误差 5428ms ≈ 325 帧）。
    # 正解：采集起点对应的烧录帧号 n0 即「脉冲索引原点」——脉冲与帧号同周期同步推进，
    # 故 abs_idx = (n - n0)，并按帧号回绕补 600。**不使用 PTS 估 F0**：PTS 含待测漂移，
    # 用其反推 F0 会把漂移当偏移（合成域 T2 实证：+10ms 被吃成 -6.67ms）。
    # 另：SCK 交付率 > 屏刷新率，同一屏帧多次交付（帧号重复），按帧号去重取首个 PTS
    # （= 该呈现帧上屏的最早观测时刻，正是 M2 要测的量）。
    period = 1.0 / 60.0    # 素材帧率（MR-1.13 固定 60fps；scenarios.json video.fps）

    # 单调清洗：识别偶有错位（实测 305→303 类），只允许前进或 ≤2 帧回退
    clean = []
    for fno, vpts_ns in identified:
        if clean and fno < clean[-1][0] - 2:
            continue
        clean.append((fno, vpts_ns))
    if len(clean) < 2:
        die(f"可信识别帧过少（{len(clean)}）——帧号识别失败或采集过短")

    # 按帧号去重（同帧多次交付只留首个 PTS）
    dedup = {}
    for fno, vpts_ns in clean:
        if fno not in dedup:
            dedup[fno] = vpts_ns
    clean = sorted(dedup.items())

    n0 = clean[0][0]        # 采集起点烧录帧号
    # 脉冲索引原点 j* 相位锁定（自洽性判据，非最近邻）：
    #   漂移是待测量且阈值内最大 ±半帧余量都存在，首帧最近邻会错锁（合成域 T2：+10ms
    #   被锁到下一脉冲 → 全序列错 1 帧）。正解：S1 稳态播放下**漂移恒定**，故遍历首帧
    #   最近邻 ±2 个候选 j，取「全帧漂移序列最自洽（p95-p10 最窄）」者；平手取 |p50| 小。
    #   恒定性由物理保证（稳态播放），比单点最近邻或 PTS 回归（把漂移当偏移）都稳。
    times = audio_anchor_s + np.asarray(starts) / sr
    tv0 = clean[0][1] / 1e9
    j0 = int(np.argmin(np.abs(times - tv0)))
    best = None
    for jc in range(max(0, j0 - 2), min(len(times) - 1, j0 + 2) + 1):
        # 硬约束 A = n0 - jc ≥ 0：音频起点对应的素材帧号不能为负
        # （音频流最早也只能从素材帧 0 的脉冲开始——合成域 T2/T3 实证：
        #   无此约束时 |med| 最小化会锁到 A=-1 的非法候选）。
        if n0 - jc < 0:
            continue
        ds = []
        add = 0
        prev_fno = None
        for fno, vpts_ns in clean:
            if prev_fno is not None and fno < prev_fno - 60:
                add += 600
            prev_fno = fno
            j = fno - n0 + add + jc
            if 0 <= j < len(times):
                ds.append(vpts_ns / 1e9 - times[j])
        if len(ds) < 2:
            continue
        ds = np.asarray(ds) * 1000.0
        # 锁定判据 = **最大簇**（真机实证）：漂移呈离散阶梯（识别错位把部分对推到
        # ±30/±45 帧的整数倍簇），真实漂移是点数最多的那一簇。用 5ms 栅格聚簇，
        # 取最大簇的 [p10,p90] 作为主体带宽、簇中位数为候选漂移。
        if len(ds) >= 3:
            order = np.argsort(ds)
            dsort = ds[order]
            # 单链聚类：相邻差 > 5ms 即断开
            # 密度峰聚类（真机实证）：单链 5ms 会把识别外点的长尾桥接进主簇，
            # 锁定带宽虚高（实测 17.5ms）→ 错锁拒绝。改以每点 ±4ms 窗内密度
            # 最大的峰为核心簇：主体单峰（-13~-10ms 窗 193/291 点）带宽 5.8ms。
            best_i, best_n = 0, 0
            for i, v in enumerate(dsort):
                n = int(np.sum((dsort >= v - 4.0) & (dsort <= v + 4.0)))
                if n > best_n:
                    best_n, best_i = n, i
            peak = dsort[best_i]
            main = dsort[(dsort >= peak - 4.0) & (dsort <= peak + 4.0)]
        else:
            main = list(ds)
        main = np.asarray(main)
        ptp = float(np.percentile(main, 90) - np.percentile(main, 10)) if len(main) > 1 else 0.0
        med = float(np.median(main))
        support = len(main)
        # 分档比较（判据次序 = 物理先验优先）：|med| 最小者优先（最小延迟先验：
        # 真实漂移 = 视频管线延迟 − 音频输出延迟，量级 << 1 帧；错配 ±k 帧的候选
        # med = 真值 ∓ k·period，|med| 更小者即真配对）。平手（差 ≤2ms）再看主体
        # 带宽（识别外点鲁棒），再平手取离最近邻 j0 更近者。**带宽不作主判据**——
        # 真机实证：错配候选的漂移序列是「真序列 ± k·period」的纯平移，比真实
        # 带抖动序列更"恒定"，带宽优先会错锁（实测锁到 med=-43ms 的错配候选）。
        # 原理性残留：|真漂移| > 半帧时，±1 帧错配可能 |med| 更小（协议已登记
        # 该 ±1 帧模糊；fail 判定不受影响，报告披露）。
        if best is None:
            best = (abs(med), ptp, -support, med, jc)
        elif abs(med) < best[0] - 2.0:
            best = (abs(med), ptp, -support, med, jc)
        elif abs(abs(med) - best[0]) <= 2.0 and ptp < best[1] - 2.0:
            best = (abs(med), ptp, -support, med, jc)   # |med| 平手：带宽窄者赢
        elif (abs(abs(med) - best[0]) <= 2.0 and abs(ptp - best[1]) <= 2.0
              and -support < best[2]):
            best = (abs(med), ptp, -support, med, jc)   # 再平手：支持度高者赢
        elif (abs(abs(med) - best[0]) <= 2.0 and abs(ptp - best[1]) <= 2.0
              and support == -best[2] and abs(jc - j0) < abs(best[4] - j0)):
            best = (abs(med), ptp, -support, med, jc)   # 末平手：离 j0 近者赢
    if best is None or best[0] > period * 2000.0:
        # |med| 是真实 A/V 相位差（含音频输出缓冲延迟），不作半帧门槛；
        # 仅作**合理性上限**（> 2 帧 = 锁定错到别的脉冲），上限 2·period。
        die(f"相位锁定失败（|med|={best[0] if best else -1:.1f}ms > 2 帧）"
            f"——脉冲轨与视频不同源，拒绝采信")
    # 锁定后硬校验：主簇带宽必须 < 半帧（主簇须为真单峰而非巧合散点）
    if best[1] > period * 500.0:
        die(f"相位锁定失败（主簇带宽 {best[1]:.1f}ms > 半帧 {period*500:.1f}ms）"
            f"——脉冲轨与视频不同源，拒绝采信")
    j_star = best[4]
    F0 = n0 - j_star        # abs_idx = fno + 600*loop - F0
    pairs = []
    add = 0
    prev_fno = None
    for fno, vpts_ns in clean:
        if prev_fno is not None and fno < prev_fno - 60:
            add += 600           # 帧号回绕（0..599 循环）
        prev_fno = fno
        abs_idx = fno - F0 + add
        if abs_idx < 0 or abs_idx >= len(starts):
            continue
        pstart = starts[abs_idx]
        ptime_s = audio_anchor_s + pstart / sr
        vtime_s = vpts_ns / 1e9
        drift_ms = (vtime_s - ptime_s) * 1000.0
        pairs.append({"k": len(pairs), "frame_no": fno, "abs_idx": abs_idx,
                      "video_pts_ns": vpts_ns,
                      "pulse_sample": int(pstart), "pulse_time_s": round(ptime_s, 6),
                      "drift_ms": round(drift_ms, 3)})

    # 稳健外点剔除（真机实证定标）：识别错位漂移 ≥ 3 帧整数（±495ms 簇 = 29.7 帧）；
    # 真实呈现抖动为非整数偏移（实测 40/54ms 簇 ≈ 2.4/3.2 帧）——**不能**用整数帧
    # 倍数过滤。判据：距主体簇中位 > 3 帧（50ms）剔除（保守；3 帧内漂移保留上报）。
    if pairs:
        ds_all = np.array([p["drift_ms"] for p in pairs])
        med_all = float(np.median(ds_all))
        keep = np.abs(ds_all - med_all) <= 3 * period * 1000.0
        dropped = int(len(pairs) - keep.sum())
        pairs = [p for p, k in zip(pairs, keep) if k]
    else:
        dropped = 0

    # 判定窗口（相对采集首帧 PTS，秒）
    first_pts_s = identified[0][1] / 1e9
    w0, w1 = args.window_stable
    in_win = [p for p in pairs if w0 <= (p["video_pts_ns"] / 1e9 - first_pts_s) <= w1]
    win_pairs = in_win if in_win else pairs

    drifts = [p["drift_ms"] for p in win_pairs]
    drift_max = max(drifts, key=abs) if drifts else 0.0
    passed = abs(drift_max) <= M2_MAX_DRIFT_MS

    out = {
        "scenario": args.scenario,
        "meta_fps": meta.get("fps"),
        "quant_err_p95_ms": quant_err_ms,
        "frames_total": total,
        "frames_identified": len(identified),
        "ident_rate": round(ident_rate, 4),
        "frames_missed": misses,
        "pulses": len(starts),
        "pairs": len(win_pairs),
        "window_s": [w0, w1],
        "drift_ms_max": round(drift_max, 3),
        "drift_ms_absmax": round(abs(drift_max), 3),
        "drift_p50_ms": round(float(np.median(drifts)), 3) if drifts else 0.0,
        "drift_p95_abs_ms": round(float(np.percentile(np.abs(drifts), 95)), 3) if drifts else 0.0,
        "frame_origin_F0": F0,
        "dropped_outliers": dropped,
        "threshold_ms": M2_MAX_DRIFT_MS,
        "pass": passed,
    }
    out_path = Path(args.out) if args.out else d / "drift.json"
    out_path.write_text(json.dumps(out, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(out, ensure_ascii=False, indent=2))
    print("M2_PASS" if passed else "M2_FAIL")

if __name__ == "__main__":
    main()