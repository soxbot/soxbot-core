// #2-T3：路径 (i) 引擎——AVFoundation 解码（每轨 AVComposition 60s = 10s 素材 × 6 段）+ Metal/CAMetalLayer 呈现。
//
// 口径对齐（spikes/media-render/README.md 登记版）：
//  - frames.csv 每行 = 一个呈现的合成帧（vsync drawable）；S1 logical_id = t0（脉冲基准轨）f<段内帧>；S2 = 活跃轨
//  - boundary = 媒体时间跨过段边界（10s）后首个呈现帧（转移基标记；三轨同钟锁步 → 接缝重合）
//  - presented_at_ns = MTLDrawable.addPresentedHandler 触发时的 CLOCK_REALTIME 墙钟（MR-1.14 (i) 语义）
//  - M1 窗口 = [首内容帧上屏, +60s]（墙钟锚定，handler 落值）；S2 窗口 = [首内容上屏, total_s]
//  - 节拍 = CVDisplayLink（显示刷新率，环境固定 60Hz·MR-1.13）；共享状态一律经 lock

import AVFoundation
import AppKit
import CoreVideo
import Metal
import QuartzCore

/// CLOCK_REALTIME 墙钟（ns）——与路径 (ii) 及 harness 口径同源
func nowNs() -> UInt64 { clock_gettime_nsec_np(CLOCK_REALTIME) }

private var oneVsync = 1.0 / 60.0   // MR-1.13（R2 修订）：按窗口屏实测刷新率在 startDisplayLink() 重写（内置 120Hz ⇒ 8.33ms）

private var machTimebase: (numer: UInt32, denom: UInt32) = {
    var tb = mach_timebase_info_data_t()
    mach_timebase_info(&tb)
    return (tb.numer, tb.denom)
}()

/// CVTimeStamp.hostTime（mach 绝对时间）→ 秒
func cvHostToSeconds(_ host: UInt64) -> Double {
    Double(host) * Double(machTimebase.numer) / Double(machTimebase.denom) / 1e9
}
let t0Mark = DispatchTime.now().uptimeNanoseconds
func diag(_ s: String) {
    let el = Double(DispatchTime.now().uptimeNanoseconds &- t0Mark) / 1e9
    FileHandle.standardError.write(String(format: "[%.3f] ", el).appending(s).appending("\n").data(using: .utf8)!)
}

/// 视图层：backing layer = CAMetalLayer（MR-1.12：禁 AVPlayerLayer，渲染全经 CAMetalLayer）
final class SpikeVideoView: NSView {
    let metalLayer = CAMetalLayer()

    override func makeBackingLayer() -> CALayer { metalLayer }

    override func layout() {
        super.layout()
        // 渲染分辨率 = 视频原生 1080p（1×）；窗口点尺寸由窗口系统决定（S4 resize 时布局按比例）
        metalLayer.drawableSize = bounds.size
        metalLayer.contentsScale = 1
    }
}

private let shaderSource = """
#include <metal_stdlib>
using namespace metal;

struct QuadOut {
    float4 position [[position]];
    float2 uv;
};

vertex QuadOut quadVertex(uint vid [[vertex_id]],
                          constant float4 &region [[buffer(0)]]) {
    float2 pos[6] = { float2(-1,-1), float2(1,-1), float2(-1,1),
                      float2(-1,1), float2(1,-1),  float2(1,1) };
    float2 p = pos[vid];
    QuadOut o;
    o.position = float4(p * region.zw + region.xy, 0.0, 1.0); // region: xy=NDC 中心, zw=半宽/半高
    o.uv = float2((p.x + 1.0) * 0.5, 0.5 - p.y * 0.5);           // CVMetalTexture 行 0 = 图像顶部：屏幕底部(p.y=-1)须采图像底行(uv.y=1)，防上下翻转（#2-T6 实证缺陷）
    return o;
}

fragment float4 nv12Fragment(QuadOut in [[stage_in]],
                             texture2d<float> yTex [[texture(0)]],
                             texture2d<float> uvTex [[texture(1)]]) {
    constexpr sampler s(address::clamp_to_edge, filter::linear);
    float y = yTex.sample(s, in.uv).r;
    float2 uv = uvTex.sample(s, in.uv).rg;
    // BT.709 limited(video) → RGB（与路径 (ii) wgsl 同一数学；MR-1.17：只记录，不调整）
    float Y = 1.1644 * (y - 0.0625);
    float Cb = uv.x - 0.5;
    float Cr = uv.y - 0.5;
    float r = Y + 1.7927 * Cr;
    float g = Y - 0.2132 * Cb - 0.5329 * Cr;
    float b = Y + 2.1124 * Cb;
    return float4(clamp(r, 0.0, 1.0), clamp(g, 0.0, 1.0), clamp(b, 0.0, 1.0), 1.0);
}
"""

final class Path1Renderer: NSObject {
    // MARK: 配置（只读）
    private let cli: CLI
    private let doc: ScenarioDoc
    private unowned let view: SpikeVideoView
    private let commandQueue: MTLCommandQueue
    private var pipeline: MTLRenderPipelineState!
    private var textureCache: CVMetalTextureCache?
    private var metalLayer: CAMetalLayer { view.metalLayer }

    // MARK: 播放器（每轨一个 AVPlayer；合成 60s；t0=seg1 脉冲基准轨）
    private var players: [AVPlayer] = []
    private var outputs: [AVPlayerItemVideoOutput] = []

    private let writer: ArtifactWriter
    private let lock = NSLock()

    // MARK: 共享状态（lock 保护）
    private enum Phase { case idle, waitingStart, preroll, running, done }
    private var phase: Phase = .idle                 // idle = 显示链未启动
    private var startWall: UInt64 = 0                // 首内容帧上屏墙钟（handler 落值）
    private var pending: PendingSeek?
    private var confirmArmed = false
    private var framesEmitted = 0
    private var lastInputWall: UInt64 = 0

    private enum PendingSeek {
        case jump(seq: Int, target: Double)
        case scrub(step: Int, injected: UInt64?, target: Double)
        var target: Double {
            switch self {
            case .jump(_, let t): return t
            case .scrub(_, _, let t): return t
            }
        }
    }

    // MARK: 显示链线程独占
    private var activeTrack = 0
    private var lastSegIdx = -1
    private var s2Next = 0
    private var s3Next = 0
    private var colorspaceWritten = false
    private var firstContentMarked = false           // 首个内容 drawable 只标记一次（防 double ready 写）
    private var tickCount = 0
    private var nilCopyCount = 0
    private var nilDrawableCount = 0
    private var dedupSkips = 0
    private var handlerFired = 0
    private var presentCalled = 0
    private var renderStart: UInt64 = 0
    private var renderMaxNs: UInt64 = 0
    private var renderSumNs: UInt64 = 0
    private var renderN = 0
    private var lastTickWallNs: UInt64?
    private var tickDeltaSum: UInt64 = 0
    private var tickDeltaN = 0
    private var copyMaxNs: UInt64 = 0
    private var encMaxNs: UInt64 = 0
    private var presMaxNs: UInt64 = 0
    private var acqMaxNs: UInt64 = 0
    private var cgeventSeq = 0
    private var cgeventStep = 0
    private var clickAnchor: CGPoint?
    private var dragActive = false
    private var isS1: Bool { cli.scenarioName == "S1" }

    private var displayLink: CVDisplayLink?
    private var lastPresentedTime: Double = -1      // presented handler 去重锡（同一次 present 的累积 handler 同 presentedTime）
    private let displayLinkCallback: CVDisplayLinkOutputCallback = { _, _, inOutputTime, _, _, ctx in
        guard let ctx else { return kCVReturnError }
        let r = Unmanaged<Path1Renderer>.fromOpaque(ctx).takeUnretainedValue()
        r.signalFromDisplayLink(inOutputTime.pointee)   // 回调只发信号：nextDrawable 阻塞不得拖垮显示链
        return kCVReturnSuccess
    }
    private let renderSem = DispatchSemaphore(value: 0)
    private var tsQueue: [CVTimeStamp] = []       // 1 信号 = 1 vsync = 1 渲染（单槽会在渲染偶发超时时丢拍）
    private var lastRenderedHost: UInt64 = 0
    private var renderThreadStarted = false
    private var lastTarget: Double = 0            // present(at:) 目标网格（严格递增·永不在过去）

    init(cli: CLI, view: SpikeVideoView, device: MTLDevice) throws {
        self.cli = cli
        self.doc = try ScenarioLoader.load(path: cli.scenario)
        self.view = view
        guard let cq = device.makeCommandQueue() else { throw CLIError.badValue("MTLCommandQueue 创建失败") }
        self.commandQueue = cq
        self.writer = try ArtifactWriter(sampleDir: cli.sampleDir)
        super.init()

        let lib = try device.makeLibrary(source: shaderSource, options: nil)
        let desc = MTLRenderPipelineDescriptor()
        desc.vertexFunction = lib.makeFunction(name: "quadVertex")
        desc.fragmentFunction = lib.makeFunction(name: "nv12Fragment")
        desc.colorAttachments[0].pixelFormat = metalLayer.pixelFormat
        pipeline = try device.makeRenderPipelineState(descriptor: desc)

        var cache: CVMetalTextureCache?
        guard CVMetalTextureCacheCreate(kCFAllocatorDefault, nil, device, nil, &cache) == kCVReturnSuccess,
              let c = cache else {
            throw CLIError.badValue("CVMetalTextureCache 创建失败")
        }
        textureCache = c

        try buildPlayers()
        installEventMonitors()

        diag("[path1] device=\(device.name) scenario=\(cli.scenarioName) "
             + "injection(s2=\(cli.s2Injection),s3=\(cli.s3Injection)) assets=\(cli.assetsDir)")
    }

    // MARK: 播放器构建
    private func buildPlayers() throws {
        let seg = doc.video.segment_seconds
        let loops = doc.video.loops
        let segRange = CMTimeRange(start: .zero, duration: CMTime(seconds: seg, preferredTimescale: 600))
        for t in 1...3 {
            let url = URL(fileURLWithPath: cli.assetsDir).appendingPathComponent("seg\(t).mov")
            let asset = AVURLAsset(url: url)
            let sema = DispatchSemaphore(value: 0)
            var vTrack: AVAssetTrack?
            var aTrack: AVAssetTrack?
            Task {
                vTrack = try? await asset.loadTracks(withMediaType: .video).first
                aTrack = try? await asset.loadTracks(withMediaType: .audio).first
                sema.signal()
            }
            sema.wait()
            guard let video = vTrack else { throw CLIError.badValue("seg\(t).mov 无视频轨") }

            let comp = AVMutableComposition()
            guard let cv = comp.addMutableTrack(withMediaType: .video, preferredTrackID: kCMPersistentTrackID_Invalid) else {
                throw CLIError.badValue("合成视频轨创建失败（seg\(t)）")
            }
            for k in 0..<loops {
                try cv.insertTimeRange(segRange, of: video, at: CMTime(seconds: Double(k) * seg, preferredTimescale: 600))
            }
            if let audio = aTrack,
               let ca = comp.addMutableTrack(withMediaType: .audio, preferredTrackID: kCMPersistentTrackID_Invalid) {
                for k in 0..<loops {
                    try? ca.insertTimeRange(segRange, of: audio, at: CMTime(seconds: Double(k) * seg, preferredTimescale: 600))
                }
            }
            let item = AVPlayerItem(asset: comp)
            let output = AVPlayerItemVideoOutput(pixelBufferAttributes: [
                kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
            ])
            item.add(output)
            let player = AVPlayer(playerItem: item)
            player.actionAtItemEnd = .none
            players.append(player)
            outputs.append(output)
        }
    }

    // MARK: 显示链（MR-1.13：vsync 节拍；绑定窗口所在屏，避免多屏下节拍错率）
    func startDisplayLink() {
        guard displayLink == nil else { return }
        if let screen = view.window?.screen,
           let did = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? CGDirectDisplayID {
            CVDisplayLinkCreateWithCGDisplay(did, &displayLink)
            diag("[path1] display link bound to CGDisplay \(did)")
        }
        if displayLink == nil { CVDisplayLinkCreateWithActiveCGDisplays(&displayLink) }
        guard let link = displayLink else { throwCLI("CVDisplayLink 创建失败"); return }
        let period = CVDisplayLinkGetActualOutputVideoRefreshPeriod(link)
        if period > 0 {
            diag("[path1] display refresh = \(String(format: "%.3f", 1.0 / period)) Hz")
        }
        let ctx = Unmanaged.passUnretained(self).toOpaque()
        CVDisplayLinkSetOutputCallback(link, displayLinkCallback, ctx)
        lock.lock()
        phase = .waitingStart
        lock.unlock()
        CVDisplayLinkStart(link)
        if !renderThreadStarted {
            renderThreadStarted = true
            let t = Thread { [weak self] in self?.renderThreadMain() }
            t.name = "spike.path1.render"
            t.stackSize = 1 << 20
            t.start()
        }
        // #2-T6 修复：CVDisplayLinkGetActualOutputVideoRefreshPeriod 在 Start 后立即读有竞态
        // （实测同批 sample-03/05 返回 0 → oneVsync 残留 60Hz 默认 16.67ms → 120Hz 下 slot 斜率 2×，
        //  m1_drop=-95%）。改以窗口屏 CGDisplayMode.refreshRate 为权威源（恒可得），
        //  CVDisplayLink 实测周期仅作交叉校验（偏差 >5% 时告警不覆盖）。
        var rate = 0.0
        if let screen = view.window?.screen,
           let did = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? UInt32,
           let mode = CGDisplayCopyDisplayMode(CGDirectDisplayID(did)) {
            rate = mode.refreshRate
        }
        if rate > 0 {
            oneVsync = 1.0 / rate
            diag("[path1] oneVsync = \(String(format: "%.2f", oneVsync * 1000))ms (modeRate=\(rate)Hz)")
        }
        let period2 = CVDisplayLinkGetActualOutputVideoRefreshPeriod(link)
        if period2 > 0 && rate > 0 && abs(period2 - 1.0 / rate) > 0.05 / rate {
            diag("[path1] ⚠︎ CVDisplayLink 实测周期 \(String(format: "%.2f", period2 * 1000))ms 与 modeRate \(rate)Hz 偏差 >5%（以 modeRate 为准）")
        }
        FileHandle.standardError.write(
            ("[path1] display link started refresh=\(period2 > 0 ? String(format: "%.3f", 1.0 / period2) : "?") Hz "
             + "modeRate=\(rate) Hz\n").data(using: .utf8)!)
    }

    private func throwCLI(_ m: String) {
        FileHandle.standardError.write("✘ \(m)\n".data(using: .utf8)!)
        DispatchQueue.main.async { NSApp.terminate(nil) }
    }

    /// 显示链回调：存最新 vsync 时间戳并唤醒渲染线程（O(1)，绝不在回调里做重活）
    func signalFromDisplayLink(_ ts: CVTimeStamp) {
        lock.lock()
        tsQueue.append(ts)
        lock.unlock()
        renderSem.signal()
    }

    /// 专用渲染线程主循环
    func renderThreadMain() {
        while true {
            renderSem.wait()
            lock.lock()
            let ts = tsQueue.isEmpty ? nil : tsQueue.removeFirst()
            let host = ts?.hostTime ?? 0
            let stale = (host != 0 && host == lastRenderedHost)
            if !stale { lastRenderedHost = host }
            let done = (phase == .done)
            lock.unlock()
            if done { return }
            if stale || ts == nil { continue }
            autoreleasepool { [self] in
                tickFromDisplayLink(ts!)
            }
        }
    }

    func tickFromDisplayLink(_ ts: CVTimeStamp) {
        autoreleasepool { [self] in
            lock.lock()
            let ph = phase
            lock.unlock()
            guard ph != .idle, ph != .done else { return }

            let tickNow = nowNs()
            if let last = lastTickWallNs {
                lock.lock(); tickDeltaSum += tickNow &- last; tickDeltaN += 1; lock.unlock()
            }
            lastTickWallNs = tickNow
            tickCount += 1
            if tickCount == 1 {
                diag("[path1] first vsync tick")
            }
            if tickCount % 60 == 0 && ph != .done {
                let it = players[0].currentItem
                lock.lock()
                let fe = framesEmitted
                lock.unlock()
                diag("[path1][diag] tick=\(tickCount) phase=\(ph) frames=\(fe) "
                     + "occl=\(view.window.map { Int($0.occlusionState.rawValue) } ?? -1) "
                     + "p0.rate=\(players[0].rate) p0.t=\(CMTimeGetSeconds(players[0].currentTime())) "
                     + "p0.tcs=\(players[0].timeControlStatus.rawValue) p1.t=\(CMTimeGetSeconds(players[1].currentTime())) p2.t=\(CMTimeGetSeconds(players[2].currentTime())) "
                     + "t0.status=\(it?.status.rawValue ?? -1) t0.dur=\(CMTimeGetSeconds(it?.duration ?? .invalid)) "
                     + "nilCopy=\(nilCopyCount) nilDraw=\(nilDrawableCount) dedup=\(dedupSkips) "
                     + "presented=\(presentCalled) hFired=\(handlerFired) "
                     + "renderMaxMs=\(String(format: "%.1f", Double(renderMaxNs) / 1e6)) "
                     + "copyMax=\(String(format: "%.1f", Double(copyMaxNs) / 1e6)) "
                     + "encMax=\(String(format: "%.1f", Double(encMaxNs) / 1e6)) "
                     + "presMax=\(String(format: "%.1f", Double(presMaxNs) / 1e6)) "
                     + "acqMax=\(String(format: "%.1f", Double(acqMaxNs) / 1e6)) "
                     + "renderAvgMs=\(renderN > 0 ? String(format: "%.1f", Double(renderSumNs) / Double(renderN) / 1e6) : "?") "
                     + "tickAvgMs=\(tickDeltaN > 0 ? String(format: "%.1f", Double(tickDeltaSum) / Double(tickDeltaN) / 1e6) : "?")")
                lock.lock()
                renderSumNs = 0; renderN = 0; tickDeltaSum = 0; tickDeltaN = 0
                lock.unlock()
            }

            switch ph {
            case .waitingStart:
                if isS1 {
                    players.forEach { $0.play() }       // 三 player 同拍启动（锁步）
                } else {
                    players[0].play()                   // S2/S3：仅活跃轨（音频跟随活跃轨）
                }
                lock.lock(); phase = .preroll; lock.unlock()
            case .preroll, .running:
                if ph == .running { tickScenario() }
                renderFrame(ts)
            case .idle, .done:
                break
            }
        }
    }

    // MARK: 场景推进（每 vsync；仅 running）
    private func tickScenario() {
        lock.lock()
        let anchor = startWall
        lock.unlock()
        guard anchor != 0 else { return }

        let elapsed = Double(nowNs() &- anchor) / 1e9

        switch cli.scenarioName {
        case "S1":
            if elapsed >= 60.0 { finish() }
        case "S2":
            if cli.s2Injection == "self" {
                let jumps = doc.s2.jumps
                if s2Next < jumps.count && elapsed >= jumps[s2Next].at_s {
                    let j = jumps[s2Next]
                    s2Next += 1
                    if j.track != activeTrack { switchActive(to: j.track) }
                    issueSeek(track: j.track, target: j.target_s,
                              pending: .jump(seq: j.seq + 1, target: j.target_s), playOnConfirm: true)
                }
            }
            if elapsed >= doc.s2.total_s && cli.s2Injection == "self" { finish() }
        case "S3":
            if cli.s3Injection == "self" {
                let steps = doc.s3.scrub
                if s3Next < steps.count && elapsed >= Double(steps[s3Next].at_ms) / 1000.0 {
                    let st = steps[s3Next]
                    s3Next += 1
                    issueSeek(track: 0, target: st.target_s,
                              pending: .scrub(step: st.step, injected: nowNs(), target: st.target_s), playOnConfirm: true)
                }
                if s3Next >= steps.count && elapsed >= Double(steps.last!.at_ms) / 1000.0 + 0.5 { finish() }
            }
        default:
            finish()
        }

        // cgevent 空闲超时（MR-1.15 外注模式：无事件 30s 自动收尾防悬挂）
        if (cli.scenarioName == "S2" && cli.s2Injection == "cgevent")
            || (cli.scenarioName == "S3" && cli.s3Injection == "cgevent") {
            lock.lock(); let last = lastInputWall; lock.unlock()
            if last != 0 && nowNs() &- last > 30_000_000_000 {
                diag("[path1] cgevent 空闲超时，收尾")
                finish()
            }
        }
    }

    // MARK: 渲染 + 取帧 + 行生成（AVCustomRender 模式：显示链 vsync 槽 → itemTime → decode-ahead）
    private func renderFrame(_ ts: CVTimeStamp) {
        let renderStart = nowNs()
        // present 目标网格：严格递增、永不在过去（信号滞后时前推到未来 vsync）——
        // 两次 present 不可能落进同一 latch 间隔 → 不存在互相顶掉（MR-1.13 FIFO 语义）
        let signalHost = cvHostToSeconds(ts.hostTime)
        lock.lock()
        lastTarget = lastTarget == 0 ? signalHost + oneVsync
                   : max(lastTarget + oneVsync, signalHost + oneVsync)
        let vsyncTarget = lastTarget
        lock.unlock()
        let lead = vsyncTarget - signalHost               // ≥ 1 vsync；内容时刻随之平移 → 屏上内容零漂移
        lock.lock(); let ph = phase; let pend = pending; let armed = confirmArmed; lock.unlock()
        let layer = metalLayer
        let dw = layer.drawableSize.width
        let dh = layer.drawableSize.height
        guard ph != .done, dw > 0, dh > 0 else { return }
        let isRunning = (ph == .running)

        struct RegionDraw {
            var track: Int
            var rect: (x: Double, y: Double, w: Double, h: Double) // 归一化，y 向下
        }
        let regions: [RegionDraw] = isS1
            ? [RegionDraw(track: 0, rect: (0, 0, 0.5, 0.5)),    // 2×2 网格：t0 左上
               RegionDraw(track: 1, rect: (0.5, 0, 0.5, 0.5)),  // t1 右上
               RegionDraw(track: 2, rect: (0, 0.5, 0.5, 0.5))]  // t2 左下
            : [RegionDraw(track: activeTrack, rect: (0, 0, 1, 1))]

        // 取帧：按 vsync 槽时刻要帧（decode-ahead；不可得时回退最近帧，呈现节拍不变）
        var planes: [(y: MTLTexture?, uv: MTLTexture?)] = .init(repeating: (nil, nil), count: regions.count)
        var slotTimes: [CMTime] = .init(repeating: .invalid, count: regions.count)
        var firstContentNow = false
        let copyStart = nowNs()
        for (i, r) in regions.enumerated() {
            let out = outputs[r.track]
            var slot = out.itemTime(for: ts)
            if !slot.isValid || slot.seconds < 0 { slot = players[r.track].currentTime() }
            if lead > 0 { slot = CMTimeAdd(slot, CMTime(seconds: lead, preferredTimescale: 600)) }
            slotTimes[i] = slot
            guard let pb = out.copyPixelBuffer(forItemTime: slot, itemTimeForDisplay: nil) else {
                lock.lock(); nilCopyCount += 1; lock.unlock()
                continue                                          // 解码未就绪：沿用上一帧纹理（行照常，M2 由 T6 判内容滞后）
            }
            planes[i] = (makePlane(pb, plane: 0, format: .r8Unorm),
                         makePlane(pb, plane: 1, format: .rg8Unorm))
            if !colorspaceWritten { writeColorspace(pb: pb) }
            if i == 0 && armed { firstContentNow = true }         // seek 完成后首个成功取帧的 vsync 槽 = 首帧更新
        }
        if firstContentNow { lock.lock(); confirmArmed = false; lock.unlock() }

        let copyEnd = nowNs()
        // preroll：等待 t0 首帧（t0 = 主区域）
        if ph == .preroll && planes[0].y == nil { return }   // 尚无内容：不取 drawable，不产生任何行
        if ph == .preroll {
            // 首内容在渲染线程即完成状态迁移（presented handler 可能丢失——单点依赖会死锁）
            lock.lock()
            phase = .running
            startWall = nowNs()                               // handler 落值后精化（≤1 vsync 量化）
            lastInputWall = startWall
            lock.unlock()
        }

        // 行内容（draw 时定：内容与 drawable 绑定；logical_id = vsync 槽媒体时间，滞后即 M2 漂移的语义）
        // S3 不写 frames.csv（mock 对齐：S3 仅 latency）
        let emitRow = (isRunning || (ph == .preroll && planes[0].y != nil)) && cli.scenarioName != "S3"
        var rowLogical = ""
        var rowBoundary = 0
        if emitRow {
            let slot = slotTimes[0].isValid ? slotTimes[0].seconds : 0
            let perSeg = Int(Double(doc.video.fps) * doc.video.segment_seconds)
            let idx = Int((slot * Double(doc.video.fps)).rounded(.down))
            let segIdx = Int(slot / doc.video.segment_seconds)
            let lidTrack = isS1 ? 0 : activeTrack
            rowLogical = String(format: "t%d:f%04d", lidTrack, idx % perSeg)
            if segIdx > lastSegIdx && segIdx > 0 { rowBoundary = 1 }   // 转移基：接缝后首个合成帧
            lastSegIdx = max(lastSegIdx, segIdx)
        }

        // 编码 + 呈现（FIFO；MR-1.12/1.13）
        let acqStart = nowNs()
        guard let drawable = layer.nextDrawable(), let cmd = commandQueue.makeCommandBuffer() else {
            lock.lock(); nilDrawableCount += 1; lock.unlock()
            return
        }
        let acqEnd = nowNs()
        lock.lock()
        if acqEnd &- acqStart > acqMaxNs { acqMaxNs = acqEnd &- acqStart }
        lock.unlock()
        let rpd = MTLRenderPassDescriptor()
        rpd.colorAttachments[0].texture = drawable.texture
        rpd.colorAttachments[0].loadAction = .clear
        rpd.colorAttachments[0].storeAction = .store
        rpd.colorAttachments[0].clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 1)
        guard let enc = cmd.makeRenderCommandEncoder(descriptor: rpd) else { return }
        enc.setRenderPipelineState(pipeline)
        for (i, r) in regions.enumerated() {
            guard let y = planes[i].y, let uv = planes[i].uv else { continue }
            let ndcX = Float((r.rect.x + r.rect.w / 2) * 2 - 1)
            let ndcY = Float(1 - (r.rect.y + r.rect.h / 2) * 2)   // AppKit y 向下 → NDC y 向上
            var region = SIMD4<Float>(ndcX, ndcY, Float(r.rect.w), Float(r.rect.h))
            enc.setVertexBytes(&region, length: MemoryLayout<SIMD4<Float>>.stride, index: 0)
            enc.setFragmentTexture(y, index: 0)
            enc.setFragmentTexture(uv, index: 1)
            enc.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 6)
        }
        enc.endEncoding()
        let encEnd = nowNs()
        cmd.commit()
        drawable.present(at: vsyncTarget)   // 排队到本帧目标 vsync：偶发连发不会互相顶掉（MR-1.13 FIFO）
        lock.lock(); presentCalled += 1; lock.unlock()
        let presEnd = nowNs()
        lock.lock()
        let dur = nowNs() &- renderStart
        if dur > renderMaxNs { renderMaxNs = dur }
        renderSumNs += dur; renderN += 1
        if copyEnd &- copyStart > copyMaxNs { copyMaxNs = copyEnd &- copyStart }
        if encEnd &- copyEnd > encMaxNs { encMaxNs = encEnd &- copyEnd }
        if presEnd &- encEnd > presMaxNs { presMaxNs = presEnd &- encEnd }
        lock.unlock()

        // 呈现回调（MR-1.14 (i)：真实上屏后触发；行/ready/latency 全在上屏墙钟落值）
        // #2-T6 修复：原判据 (ph == .preroll) 在此处恒 false——phase 已在渲染线程先切 .running（L484），
        // 导致 S1 的 ready.json 永不落盘（sample_cpu.py 等首帧时间戳超时）。改用一次性标记（与 preroll 无关）。
        let isFirstContent = planes[0].y != nil && !firstContentMarked
        if isFirstContent { firstContentMarked = true }
        let capturedRow = rowLogical
        let capturedBoundary = rowBoundary
        let capturedPending = pend
        let confirmFirst = firstContentNow
        if confirmFirst {
            // 渲染线程同步清 pending：恰好一次确认（handler 异步清会滞后 1–N vsync 致重复行）
            lock.lock(); pending = nil; lock.unlock()
        }
            drawable.addPresentedHandler { [weak self] d in
            guard let self else { return }
            let presented = nowNs()
            self.lock.lock(); self.handlerFired += 1; self.lock.unlock()
            // 去重锡：drawable 回收后旧 handler 随新 present 再触发时，presentedTime 相同 → 只写一次
            let pt = d.presentedTime
            self.lock.lock()
            let dup = (pt > 0 && pt == self.lastPresentedTime)
            if !dup { self.lastPresentedTime = pt } else { self.dedupSkips += 1 }
            self.lock.unlock()
            if dup { return }
            if isFirstContent {
                // 精化窗口锚（首内容真实上屏墙钟）；phase 已在渲染线程迁移（handler 丢失不致死锁）
                self.writer.updateReady(["first_presented_ns": presented, "pid": getpid()])
                self.lock.lock()
                self.startWall = presented
                self.lastInputWall = presented
                self.lock.unlock()
            }
            if !capturedRow.isEmpty {
                self.lock.lock(); let runningNow = self.phase == .running; self.lock.unlock()
                if runningNow {
                    self.writer.appendFrame("\(presented),\(capturedRow),\(capturedBoundary)")
                    self.lock.lock(); self.framesEmitted += 1; self.lock.unlock()
                }
            }
            if confirmFirst, let p = capturedPending {
                // seek 后首内容上屏：S2 写 ready（seq）；S3 写 latency + ready（step+1，mock 对齐）
                switch p {
                case .jump(let seq, _):
                    self.writer.updateReady(["last_first_presented_ns": presented, "last_seek_seq": seq])
                case .scrub(let step, let injected, _):
                    self.writer.appendLatency(["step": step, "injected_ns": injected ?? NSNull(),
                                               "first_presented_ns": presented])
                    self.writer.updateReady(["last_seek_seq": step + 1, "last_first_presented_ns": presented])
                }
            }
        }
    }

    // MARK: 事件注入面（MR-1.15 cgevent 模式：键 1/2/3 切活跃轨；点击=seek（S2）；拖动手势=scrub 步（S3））
    private func installEventMonitors() {
        NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .leftMouseDown, .leftMouseDragged, .leftMouseUp]) {
            [weak self] e in
            self?.handleEvent(e)
            return e
        }
    }

    private func xToSeconds(_ x: CGFloat) -> Double {
        let b = view.bounds
        guard b.width > 0 else { return 0 }
        return min(max((x - b.minX) / b.width, 0), 0.9999) * doc.video.segment_seconds
    }

    private func handleEvent(_ e: NSEvent) {
        lock.lock()
        guard phase == .running, e.window === view.window else { lock.unlock(); return }
        lastInputWall = nowNs()
        lock.unlock()

        switch e.type {
        case .keyDown:
            guard cli.s2Injection == "cgevent",
                  let ch = e.charactersIgnoringModifiers, ["1", "2", "3"].contains(ch) else { return }
            switchActive(to: Int(ch)! - 1)
        case .leftMouseDown:
            clickAnchor = view.convert(e.locationInWindow, from: nil)
            dragActive = false
        case .leftMouseDragged:
            if let a = clickAnchor {
                let p = view.convert(e.locationInWindow, from: nil)
                if abs(p.x - a.x) > 3 || abs(p.y - a.y) > 3 { dragActive = true }
            }
        case .leftMouseUp:
            guard clickAnchor != nil else { return }
            let p = view.convert(e.locationInWindow, from: nil)
            clickAnchor = nil
            if cli.scenarioName == "S2" && cli.s2Injection == "cgevent" {
                cgeventSeq += 1
                let target = xToSeconds(p.x)
                issueSeek(track: activeTrack, target: target,
                          pending: .jump(seq: cgeventSeq, target: target), playOnConfirm: true)
            } else if cli.scenarioName == "S3" && cli.s3Injection == "cgevent" && dragActive {
                cgeventStep += 1
                let target = xToSeconds(p.x)
                issueSeek(track: 0, target: target,
                          pending: .scrub(step: cgeventStep, injected: nil, target: target), playOnConfirm: true)
            }
        default:
            break
        }
    }

    private func switchActive(to t: Int) {
        guard t != activeTrack else { return }
        players[activeTrack].pause()
        activeTrack = t
        lastSegIdx = -1
        players[t].play()
    }

    private func issueSeek(track: Int, target: Double, pending: PendingSeek, playOnConfirm: Bool) {
        lock.lock()
        self.pending = pending
        lock.unlock()
        switch pending {
        case .jump(let seq, _):
            // S2 跳转行（at_ns = 派发墙钟，mock 对齐）；cgevent 同构
            writer.appendSeek(["seq": seq, "track": track, "target_s": target, "at_ns": nowNs()])
        case .scrub:
            break
        }
        players[track].seek(to: CMTime(seconds: target, preferredTimescale: 600),
                            toleranceBefore: .zero, toleranceAfter: .zero,
                            completionHandler: { [weak self] _ in
                                guard let self else { return }
                                self.lock.lock()
                                self.confirmArmed = true
                                self.lock.unlock()
                                if playOnConfirm { self.players[track].play() }
                            })
    }

    // MARK: 色彩证据（MR-1.17：运行时标签落盘，只记录不调整）
    private func writeColorspace(pb: CVPixelBuffer) {
        colorspaceWritten = true
        let fourcc = OSType(CVPixelBufferGetPixelFormatType(pb))
        let bytes = [UInt8((fourcc >> 24) & 0xFF), UInt8((fourcc >> 16) & 0xFF),
                     UInt8((fourcc >> 8) & 0xFF), UInt8(fourcc & 0xFF)]
        let fmt = String(bytes: bytes, encoding: .ascii) ?? "?"
        func attach(_ key: CFString) -> Any {
            CVBufferCopyAttachment(pb, key, nil) ?? NSNull()
        }
        let dict: [String: Any] = [
            "path": "avfoundation",
            "cv_pixel_format_fourcc": fmt,
            "cv_ycbcr_matrix": attach(kCVImageBufferYCbCrMatrixKey),
            "cv_color_primaries": attach(kCVImageBufferColorPrimariesKey),
            "cv_transfer_function": attach(kCVImageBufferTransferFunctionKey),
            "metal_pixel_format": "\(metalLayer.pixelFormat)",
            "layer_colorspace": metalLayer.colorspace?.name.map { "\($0)" } ?? NSNull(),
            "drawable_size": [Int(metalLayer.drawableSize.width), Int(metalLayer.drawableSize.height)],
            "backing_scale": Double(view.window?.backingScaleFactor ?? 1),
            "decoder": "AVFoundation/AVPlayer(VideoToolbox)"
        ]
        writer.writeColorspace(dict)
        diag("[path1] colorspace \(dict)")
    }

    // MARK: 终态
    func finishAndWrite() { finish() }

    private func finish() {
        lock.lock()
        guard phase != .done else { lock.unlock(); return }
        phase = .done
        lock.unlock()
        if let link = displayLink { CVDisplayLinkStop(link) }
        players.forEach { $0.pause() }
        writer.finish()
        diag("[path1] finish frames=\(framesEmitted)")
        DispatchQueue.main.async { NSApp.terminate(nil) }
    }

    private func makePlane(_ pb: CVPixelBuffer, plane: Int, format: MTLPixelFormat) -> MTLTexture? {
        guard let cache = textureCache else { return nil }
        var tex: CVMetalTexture?
        let w = CVPixelBufferGetWidthOfPlane(pb, plane)
        let h = CVPixelBufferGetHeightOfPlane(pb, plane)
        let r = CVMetalTextureCacheCreateTextureFromImage(kCFAllocatorDefault, cache, pb, nil,
                                                          format, w, h, plane, &tex)
        guard r == kCVReturnSuccess, let t = tex else { return nil }
        return CVMetalTextureGetTexture(t)
    }

    func rebuildRegions() { /* 区域为归一化坐标，布局无关；保留钩子 */ }
}
