// #2-T6：M2 采集器（MR-1.16：≥120fps 屏幕采集 + 离线比对）。
// 设计要点：SCStream 同时挂 .screen 与 .audio 输出——两者 PTS 同属 SCK host 时基，
// 因此「视频帧号出现时刻」与「音频脉冲起点」可直接相减得 A/V 漂移（无需外部对齐）。
// 窗口级采集（desktopIndependentWindow）：全屏级实测上限 ~95-110fps 不达标；
// 窗口级实测 165-189fps 达标（本工具运行时自检，未达门槛即 fail-loud）。
//
// 产物（写入 --out 目录）：
//   frames.bin       每帧一格灰度裁剪（右下角帧号区，half-res），固定长度拼接连写
//   frames.idx.jsonl 每帧一行 {seq,pts_ns,offset,len,width,height}
//   audio.wav        PCM s16le 48k stereo（系统音频；脉冲轨由此离线提取）
//   meta.json        采集门禁证据：窗口/显示/交付帧率/量化误差/裁剪几何
//
// 构建：swiftc -O -parse-as-library m2_capture.swift -o bin/m2_capture
// 用法：m2_capture --out <dir> [--sec 62] [--title-prefix "sox.spike"] [--min-fps 120]
//                  [--crop-w 600] [--crop-h 200] [--downscale 2]
import ScreenCaptureKit
import CoreMedia
import CoreGraphics
import AppKit
import Foundation

func err(_ s: String) { FileHandle.standardError.write((s + "\n").data(using: .utf8)!) }
func die(_ s: String) -> Never { err("✘ [m2cap] " + s); exit(2) }

struct Config {
    var outDir = ""
    var seconds = 62.0
    var titlePrefix = "sox.spike"
    var minFps = 120.0
    var cropW = 600
    var cropH = 200
    var downscale = 2
    // #2-T6 音频隔离实验：window = desktopIndependentWindow（视频窗口级）
    // display = display 与窗口同屏（SCContentFilter(display:excludingWindows:)）
    var filter: Filter = .window

    enum Filter: String {
        case window, display
    }

    static func parse() -> Config {
        var c = Config()
        let args = Array(CommandLine.arguments.dropFirst())
        var i = 0
        while i < args.count {
            switch args[i] {
            case "--out": c.outDir = args[i + 1]; i += 2
            case "--sec": c.seconds = Double(args[i + 1]) ?? c.seconds; i += 2
            case "--title-prefix": c.titlePrefix = args[i + 1]; i += 2
            case "--min-fps": c.minFps = Double(args[i + 1]) ?? c.minFps; i += 2
            case "--crop-w": c.cropW = Int(args[i + 1]) ?? c.cropW; i += 2
            case "--crop-h": c.cropH = Int(args[i + 1]) ?? c.cropH; i += 2
            case "--downscale": c.downscale = Int(args[i + 1]) ?? c.downscale; i += 2
            case "--filter":
                guard let f = Config.Filter(rawValue: args[i + 1]) else { die("--filter 必须为 window|display") }
                c.filter = f; i += 2
            default: die("未知参数 \(args[i])")
            }
        }
        guard !c.outDir.isEmpty else { die("缺 --out") }
        c.downscale = max(1, c.downscale)
        return c
    }

    var cropPxW: Int { cropW / downscale }
    var cropPxH: Int { cropH / downscale }
    var cropLen: Int { cropPxW * cropPxH }
}

// MARK: - 采集状态（SCK 回调线程 → 主线程，NSLock 保护）
final class Sink: @unchecked Sendable {
    private let lk = NSLock()
    private var framesFH: FileHandle?
    private var idxFH: FileHandle?
    private var lastPTS: Double = -1
    private var gaps: [Double] = []
    private var seq = 0
    private var firstPTS: Double = -1
    private var audioSamples: [Int16] = []
    private var audioFirstPTS: Double = -1
    private let cfg: Config
    var debugFirstFrames = 0
    var dumpFirst = 0
    var anchorLocked = false
    var anchorX0 = 0, anchorY0 = 0
    var dumpPNG = ProcessInfo.processInfo.environment["M2CAP_DUMP_PNG"] == "1"
    var audioEntries = 0
    var audioDropDataBuf = 0
    var audioDropSize = 0
    var audioDropAbl = 0
    var audioDropNoData = 0

    init(cfg: Config) {
        self.cfg = cfg
        let framesPath = cfg.outDir + "/frames.bin"
        let idxPath = cfg.outDir + "/frames.idx.jsonl"
        FileManager.default.createFile(atPath: framesPath, contents: nil)
        FileManager.default.createFile(atPath: idxPath, contents: nil)
        framesFH = FileHandle(forWritingAtPath: framesPath)
        idxFH = FileHandle(forWritingAtPath: idxPath)
        if framesFH == nil || idxFH == nil { die("无法打开产物文件（检查 --out 目录权限）") }
    }

    // 从 BGRA 像素缓冲裁右下角帧号区并降采样为灰度（取 R 通道：白字≈240 / 底色≈16，
    // 素材为近中性灰阶，R 通道即足够判别，省一次 luma 加权）
    private func extractCrop(_ pb: CVPixelBuffer) -> [UInt8]? {
        CVPixelBufferLockBaseAddress(pb, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(pb, .readOnly) }
        guard let base = CVPixelBufferGetBaseAddress(pb) else { return nil }
        let stride = CVPixelBufferGetBytesPerRow(pb)
        let pw = CVPixelBufferGetWidth(pb), ph = CVPixelBufferGetHeight(pb)
        if dumpPNG && dumpFirst == 0 {
            dumpFirst += 1
            dumpPNGFile(pb, pw: pw, ph: ph, stride: stride)
        }
        // 自适应锚点：首帧全扫白色高亮区（帧号字 ≈240）定位内容区右下角。
        // 必要性：AppKit 可能把 1920×1080 基线钳制到实际显示区（T5-F3），内容区 ≠ 全窗
        // （本轮实证：3840 宽中右侧 960px 纯黑 letterbox，固定右下角裁剪全落在黑区）。
        if !anchorLocked {
            lk.lock()
            defer { lk.unlock() }
            if let (bx, by) = locateContentBottomRight(pb, pw: pw, ph: ph, stride: stride) {
                // 帧号字右下距内容边 40px（素材 make_assets：anchor="rd" 距 (W-40, H-40)），
                // 裁剪框右下对齐帧号字外沿 + 40px 边距：anchor = 内容右下角
                anchorX0 = max(0, bx + 40 - cfg.cropW)
                anchorY0 = max(0, by + 40 - cfg.cropH)
                anchorLocked = true
                err("[m2cap] anchor=(\(anchorX0),\(anchorY0)) 内容右下=(\(bx),\(by)) pb=\(pw)x\(ph)")
            }
        }
        guard anchorLocked else { return nil }   // 未定位前不落帧（丢弃首帧前的杂帧）
        let x0 = anchorX0, y0 = anchorY0
        let usedW = min(cfg.cropW, pw - x0), usedH = min(cfg.cropH, ph - y0)
        let cw = cfg.cropPxW, ch = cfg.cropPxH, ds = cfg.downscale
        var out = [UInt8](repeating: 0, count: cw * ch)
        let p = base.assumingMemoryBound(to: UInt8.self)
        var oy = 0, sy = 0
        while oy < ch && sy < usedH {
            let row = (y0 + sy) * stride
            var ox = 0, sx = 0
            while ox < cw && sx < usedW {
                out[oy * cw + ox] = p[row + (x0 + sx) * 4 + 2]  // BGRA → R
                ox += 1; sx += ds
            }
            oy += 1; sy += ds
        }
        return out
    }

    /// 扫描白色高亮像素（帧号字，R≥200）的最右下坐标（帧号字右下角）。
    /// 采样步长 4（1080p 内容足够；帧号字 150px 高，200px 带内必然命中）。
    private func locateContentBottomRight(_ pb: CVPixelBuffer, pw: Int, ph: Int, stride: Int) -> (Int, Int)? {
        guard let base = CVPixelBufferGetBaseAddress(pb) else { return nil }
        let p = base.assumingMemoryBound(to: UInt8.self)
        // 帧号字在内容区右下角 600×200 带内。从全图右下向左上扫描第一个白色像素。
        // 但要跳过纯黑 letterbox：白色判定 R≥200。
        var bestX = -1, bestY = -1
        var y = ph - 1
        while y >= 0 && bestY < 0 {
            let row = y * stride
            var x = pw - 4
            while x >= 0 {
                let r = p[row + x * 4 + 2]
                if r >= 200 {
                    bestX = x
                    bestY = y
                    break
                }
                x -= 4
            }
            y -= 4
        }
        guard bestY >= 0 else { return nil }
        // 精化：从 bestY 向下找该字的最下沿，向右找最右沿（步长 1）
        var by = bestY
        outer: while by < ph - 1 {
            let row = (by + 1) * stride
            var found = false
            var x = max(0, bestX - 60)
            while x <= min(pw - 1, bestX + 60) {
                if p[row + x * 4 + 2] >= 200 { found = true; break }
                x += 1
            }
            if !found { break outer }
            by += 1
        }
        var bx = bestX
        outer2: while bx < pw - 1 {
            let row = by * stride
            var found = false
            var yy = max(0, by - 60)
            while yy <= min(ph - 1, by + 1) {
                if p[yy * stride + (bx + 1) * 4 + 2] >= 200 { found = true; break }
                yy += 1
            }
            if !found { break outer2 }
            bx += 1
        }
        return (bx, by)
    }

    private func dumpPNGFile(_ pb: CVPixelBuffer, pw: Int, ph: Int, stride: Int) {
        CVPixelBufferLockBaseAddress(pb, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(pb, .readOnly) }
        guard let base = CVPixelBufferGetBaseAddress(pb) else { return }
        var rgba = [UInt8](repeating: 0, count: pw * ph * 4)
        for y in 0..<ph {
            let src = base.assumingMemoryBound(to: UInt8.self) + y * stride
            memcpy(&rgba[y * pw * 4], src, pw * 4)
            // BGRA→RGBA swap
            for x in 0..<pw {
                let o = y * pw * 4 + x * 4
                rgba.swapAt(o, o + 2)
            }
        }
        let ctx = CGContext(data: &rgba, width: pw, height: ph, bitsPerComponent: 8,
                            bytesPerRow: pw * 4, space: CGColorSpaceCreateDeviceRGB(),
                            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        if let img = ctx?.makeImage(),
           let dest = CGImageDestinationCreateWithURL(URL(fileURLWithPath: cfg.outDir + "/debug_frame.png") as CFURL, "public.png" as CFString, 1, nil) {
            CGImageDestinationAddImage(dest, img, nil)
            CGImageDestinationFinalize(dest)
            err("[m2cap] 已保存 debug_frame.png（\(pw)x\(ph)）")
        }
    }

    /// 诊断：右下角裁剪区的亮度直方图摘要（定位全 0 问题）
    private func sumCropRegion(_ pb: CVPixelBuffer) -> String {
        guard let base = CVPixelBufferGetBaseAddress(pb) else { return "no-base" }
        let stride = CVPixelBufferGetBytesPerRow(pb)
        let pw = CVPixelBufferGetWidth(pb), ph = CVPixelBufferGetHeight(pb)
        let x0 = max(0, pw - cfg.cropW), y0 = max(0, ph - cfg.cropH)
        let p = base.assumingMemoryBound(to: UInt8.self)
        // 全图采样 8x8 网格的平均 R，帮助判断全黑/黑边
        var sections: [Int] = []
        for gy in 0..<3 {
            for gx in 0..<3 {
                let sx = gx * (pw / 3) + (pw / 6)
                let sy = gy * (ph / 3) + (ph / 6)
                var total = 0
                for dy in Swift.stride(from: 0, to: 20, by: 4) {
                    for dx in Swift.stride(from: 0, to: 20, by: 4) {
                        total += Int(p[(sy + dy) * stride + (sx + dx) * 4 + 2])
                    }
                }
                sections.append(total / 25)
            }
        }
        // 裁剪区 R 均值
        var cropSum = 0, n = 0
        for y in Swift.stride(from: y0, to: min(y0 + cfg.cropH, ph), by: 4) {
            for x in Swift.stride(from: x0, to: min(x0 + cfg.cropW, pw), by: 4) {
                cropSum += Int(p[y * stride + x * 4 + 2]); n += 1
            }
        }
        return "3x3=[\(sections.map(String.init).joined(separator: ","))] crop_avg=\(n > 0 ? cropSum / n : -1)"
    }

    func addVideo(_ sb: CMSampleBuffer) {
        let pts = CMSampleBufferGetPresentationTimeStamp(sb).seconds
        guard let pb = CMSampleBufferGetImageBuffer(sb) else { return }
        guard let crop = extractCrop(pb) else { return }
        lk.lock()
        if lastPTS > 0 { gaps.append(pts - lastPTS) }
        lastPTS = pts
        if firstPTS < 0 { firstPTS = pts }
        let off = UInt64(seq) * UInt64(cfg.cropLen)
        framesFH?.write(Data(crop))
        let line = "{\"seq\":\(seq),\"pts_ns\":\(Int64(pts * 1e9)),\"offset\":\(off),\"len\":\(cfg.cropLen),\"width\":\(cfg.cropPxW),\"height\":\(cfg.cropPxH)}\n"
        idxFH?.write(line.data(using: .utf8)!)
        seq += 1
        lk.unlock()
    }

    func addAudio(_ sb: CMSampleBuffer) {
        audioEntries += 1
        let pts = CMSampleBufferGetPresentationTimeStamp(sb).seconds
        guard CMSampleBufferGetDataBuffer(sb) != nil else { audioDropDataBuf += 1; return }
        // 修正（本轮两次实证）：① ABL 二次调用 100% 非 noErr（entries=307 全弃）；② DataBuffer
        // 是 float32 **非交错（planar）**双平面 [L..L][R..R]，按交错直读会把两平面串接，
        // 脉冲数翻倍、周期全乱（实测 8.33ms 中位 vs 素材 16.67ms）。正确做法：按平面取
        // L/R，交织后写 WAV。
        guard let dataBuf = CMSampleBufferGetDataBuffer(sb) else { audioDropDataBuf += 1; return }
        var totalLen = 0
        var bufPtr: UnsafeMutablePointer<Int8>?
        guard CMBlockBufferGetDataPointer(dataBuf, atOffset: 0, lengthAtOffsetOut: nil,
                                          totalLengthOut: &totalLen, dataPointerOut: &bufPtr) == noErr,
              let bp = bufPtr, totalLen >= 8 else { audioDropNoData += 1; return }
        let planeLen = totalLen / 2          // 每平面字节数（float32 单声道 × N 帧）
        let frames = planeLen / 4
        guard frames > 0 else { audioDropSize += 1; return }
        if audioEntries == 1 {
            err("[m2cap] audio-diag#1: entries=\(audioEntries) bytes=\(totalLen) planeFrames=\(frames) pts=\(pts)")
        }
        let fp = UnsafeRawPointer(bp).assumingMemoryBound(to: Float.self)
        lk.lock()
        if audioFirstPTS < 0 { audioFirstPTS = pts }
        audioSamples.reserveCapacity(audioSamples.count + frames * 2)
        for i in 0..<frames {
            let l = max(-1.0, min(1.0, fp[i]))
            let r = max(-1.0, min(1.0, fp[planeLen / 4 + i]))
            audioSamples.append(Int16(l * 32767.0))
            audioSamples.append(Int16(r * 32767.0))
        }
        lk.unlock()
    }

    func stats() -> (Int, Double, Double, Double, Int, Double, [Int16]) {
        lk.lock(); defer { lk.unlock() }
        let sorted = gaps.sorted()
        var p50 = 0.0, p95 = 0.0
        if !sorted.isEmpty {
            p50 = sorted[sorted.count / 2] * 1000
            p95 = sorted[min(sorted.count - 1, Int(Double(sorted.count) * 0.95))] * 1000
        }
        let dur = lastPTS > firstPTS ? lastPTS - firstPTS : 0
        let fps = dur > 0 ? Double(max(0, seq - 1)) / dur : 0
        return (seq, fps, p50, p95, audioSamples.count, audioFirstPTS, audioSamples)
    }
}

final class Output: NSObject, SCStreamOutput {
    let sink: Sink
    init(_ s: Sink) { sink = s }
    func stream(_ s: SCStream, didOutputSampleBuffer sb: CMSampleBuffer, of t: SCStreamOutputType) {
        guard sb.isValid else { return }
        if t == .screen { sink.addVideo(sb) }
        else if t == .audio { sink.addAudio(sb) }
    }
}

func writeWav(_ samples: [Int16], to path: String) throws {
    var wav = Data()
    let dataBytes = samples.count * 2
    func le32(_ v: UInt32) -> Data { var x = v.littleEndian; return Data(bytes: &x, count: 4) }
    func le16(_ v: UInt16) -> Data { var x = v.littleEndian; return Data(bytes: &x, count: 2) }
    wav.append("RIFF".data(using: .ascii)!); wav.append(le32(UInt32(36 + dataBytes)))
    wav.append("WAVE".data(using: .ascii)!); wav.append("fmt ".data(using: .ascii)!)
    wav.append(le32(16)); wav.append(le16(1)); wav.append(le16(2))
    wav.append(le32(48000)); wav.append(le32(48000 * 2 * 2)); wav.append(le16(4)); wav.append(le16(16))
    wav.append("data".data(using: .ascii)!); wav.append(le32(UInt32(dataBytes)))
    samples.withUnsafeBufferPointer { buf in
        let raw = UnsafeRawPointer(buf.baseAddress!).assumingMemoryBound(to: UInt8.self)
        wav.append(UnsafeBufferPointer(start: raw, count: dataBytes))
    }
    try wav.write(to: URL(fileURLWithPath: path))
}

// MARK: - 主流程
func run(_ cfg: Config) async -> Never {
    do {
        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        guard let win = content.windows.first(where: { w in
            (w.title ?? "").hasPrefix(cfg.titlePrefix) && w.frame.width > 320 && w.frame.height > 200
        }) else {
            let titles = content.windows.compactMap { $0.title }.filter { !$0.isEmpty }.prefix(12)
            die("未找到标题前缀「\(cfg.titlePrefix)」的播放器窗口；屏上窗口：\(Array(titles))")
        }
        err("[m2cap] 窗口：\(win.title ?? "?") frame=\(win.frame)")

        let scale = NSScreen.screens.first(where: {
            $0.frame.contains(NSPoint(x: win.frame.midX, y: win.frame.midY))
        })?.backingScaleFactor ?? 2.0
        let capW = Int((win.frame.width * scale).rounded())
        let capH = Int((win.frame.height * scale).rounded())

        let scfg = SCStreamConfiguration()
        scfg.minimumFrameInterval = CMTime(value: 1, timescale: 240)
        scfg.queueDepth = 120
        scfg.showsCursor = false
        scfg.width = capW
        scfg.height = capH
        scfg.scalesToFit = false
        scfg.pixelFormat = kCVPixelFormatType_32BGRA
        scfg.capturesAudio = true
        scfg.sampleRate = 48000
        scfg.channelCount = 2
        scfg.excludesCurrentProcessAudio = false

        let sink = Sink(cfg: cfg)
        let output = Output(sink)
        let filter: SCContentFilter
        switch cfg.filter {
        case .window:
            filter = SCContentFilter(desktopIndependentWindow: win)
        case .display:
            // 同屏 display 过滤：排除其它窗口仅保留目标窗口，音频源为整屏
            guard let disp = content.displays.first(where: { d in
                let f = CGRect(x: CGFloat(d.frame.origin.x), y: CGFloat(d.frame.origin.y),
                               width: CGFloat(d.width), height: CGFloat(d.height))
                return f.intersects(win.frame)
            }) else { die("未找到窗口所在 display") }
            err("[m2cap] display filter: id=\(disp.displayID) frame=\(disp.frame)")
            filter = SCContentFilter(display: disp, excludingWindows: content.windows.filter { $0.windowID != win.windowID })
        }
        let stream = SCStream(filter: filter, configuration: scfg, delegate: nil)
        try stream.addStreamOutput(output, type: .screen,
                                   sampleHandlerQueue: DispatchQueue(label: "m2.screen", qos: .userInteractive))
        try stream.addStreamOutput(output, type: .audio,
                                   sampleHandlerQueue: DispatchQueue(label: "m2.audio", qos: .userInteractive))
        try await stream.startCapture()
        err("[m2cap] 已启动（目标 \(String(format: "%.1f", cfg.seconds))s，cap=\(capW)x\(capH)，crop=\(cfg.cropPxW)x\(cfg.cropPxH)）")
        try await Task.sleep(nanoseconds: UInt64(cfg.seconds * 1e9))
        // #2-T6-M2 正式采集修复：播放器播完退出 → 被采集窗口关闭 → SCK 流随窗口终止，
        // 此时 stopCapture 报 -3808。数据（frames/audio 样本）已完整进入 sink，
        // 收尾失败不应丢弃全部产物——容忍该错误并照常落盘，meta.json 留痕。
        var streamEndedEarly = false
        do {
            try await stream.stopCapture()
        } catch {
            err("[m2cap] stopCapture 异常（流随窗口提前终止，产物照常落盘）：\(error)")
            streamEndedEarly = true
        }

        let (n, fps, p50, p95, audioCount, audioPTS, samples) = sink.stats()
        try writeWav(samples, to: cfg.outDir + "/audio.wav")

        let pass = fps >= cfg.minFps && n > 0
        let meta: [String: Any] = [
            "window_title": win.title ?? "",
            "filter": cfg.filter.rawValue,
            "window_frame": ["x": win.frame.origin.x, "y": win.frame.origin.y,
                             "w": win.frame.width, "h": win.frame.height],
            "capture_px": ["w": capW, "h": capH],
            "crop": ["w": cfg.cropPxW, "h": cfg.cropPxH, "downscale": cfg.downscale,
                     "crop_w": cfg.cropW, "crop_h": cfg.cropH],
            "frames": n,
            "fps": fps,
            "gap_p50_ms": p50,
            "gap_p95_ms": p95,
            "quant_err_p95_ms": p95,
            "min_fps": cfg.minFps,
            "fps_pass": pass,
            "audio_samples": audioCount,
            "audio_first_pts_ns": Int64(audioPTS * 1e9),
            "requested_sec": cfg.seconds,
            "stream_ended_early": streamEndedEarly,
        ]
        let jd = try JSONSerialization.data(withJSONObject: meta, options: [.prettyPrinted, .sortedKeys])
        try jd.write(to: URL(fileURLWithPath: cfg.outDir + "/meta.json"))
        print("M2CAP frames=\(n) fps=\(String(format: "%.1f", fps)) gap_p50=\(String(format: "%.2f", p50))ms gap_p95=\(String(format: "%.2f", p95))ms audio=\(audioCount) samples")
        err("[m2cap] audio-diag-final: entries=\(sink.audioEntries) drop{dataBuf=\(sink.audioDropDataBuf) size=\(sink.audioDropSize) abl=\(sink.audioDropAbl) noData=\(sink.audioDropNoData)}")
        print(pass ? "M2CAP_FPS_PASS" : "M2CAP_FPS_FAIL(\(String(format: "%.1f", fps)) < \(String(format: "%.0f", cfg.minFps)))")
        print(p95 <= 8.33 ? "M2CAP_QUANT_PASS" : "M2CAP_QUANT_FAIL(p95=\(String(format: "%.2f", p95))ms)")
        exit(pass ? 0 : 3)
    } catch {
        die("SCK 失败：\(error)")
    }
}

@main
struct M2Main {
    static func main() {
        let cfg = Config.parse()
        try? FileManager.default.createDirectory(atPath: cfg.outDir, withIntermediateDirectories: true)
        let sem = DispatchSemaphore(value: 0)
        DispatchQueue.global().async {
            Task { _ = await run(cfg); sem.signal() }
        }
        let t = Timer(timeInterval: cfg.seconds + 30, repeats: false) { _ in
            print("M2CAP_TIMEOUT"); exit(3)
        }
        RunLoop.main.add(t, forMode: .default)
        while sem.wait(timeout: .now() + 0.2) == .timedOut {
            RunLoop.main.run(until: Date().addingTimeInterval(0.1))
        }
    }
}