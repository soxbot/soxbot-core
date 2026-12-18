// #2-T4 路径(ii) Swift 宿主：窗口 + CAMetalLayer + CVDisplayLink 节拍 + 事件转发（薄胶水层）
// 架构（ADR-006 候选 (ii)）：Rust engine（解码/音频/合成/场景）渲染进宿主 CAMetalLayer；
// 宿主仅提供原生窗口/视图生命周期与输入转发。
import AppKit
import Metal
import QuartzCore

// FFI（libspike_path2.dylib）
@_silgen_name("engine_new") func engine_new(_ cfg: UnsafePointer<CChar>) -> OpaquePointer?
@_silgen_name("engine_start") func engine_start(_ e: OpaquePointer?) -> Int32
@_silgen_name("engine_signal") func engine_signal(_ e: OpaquePointer?)
@_silgen_name("engine_key") func engine_key(_ e: OpaquePointer?, _ track: Int64)
@_silgen_name("engine_click") func engine_click(_ e: OpaquePointer?, _ x: Double, _ y: Double, _ w: Double)
@_silgen_name("engine_drag_end") func engine_drag_end(_ e: OpaquePointer?, _ x: Double, _ y: Double, _ w: Double)
@_silgen_name("engine_done") func engine_done(_ e: OpaquePointer?) -> Int32
@_silgen_name("engine_resize") func engine_resize(_ e: OpaquePointer?, _ w: UInt32, _ h: UInt32)
@_silgen_name("engine_free") func engine_free(_ e: OpaquePointer?)

func nowNs() -> UInt64 { clock_gettime_nsec_np(CLOCK_REALTIME) }

final class SpikeVideoView: NSView {
    let metalLayer = CAMetalLayer()

    override func makeBackingLayer() -> CALayer { metalLayer }
    override func layout() {
        super.layout()
        // 渲染分辨率 = 视频原生 1080p（1×）；S4 resize 时保持与窗口比例一致
        metalLayer.drawableSize = bounds.size
        metalLayer.contentsScale = 1
    }
}

// window.json 写入（T6 注入器定位面）：视频视图全局屏幕矩形 + 屏幕刷新率 + 前台状态
func writeWindowJSON(_ view: NSView, _ dir: String) {
    guard let win = view.window, let screen = win.screen else { return }
    let global = win.convertToScreen(view.convert(view.bounds, to: nil))
    var rate: Double = 0
    if let did = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? CGDirectDisplayID,
       let mode = CGDisplayCopyDisplayMode(did) {
        rate = mode.refreshRate
    }
    let front = NSWorkspace.shared.frontmostApplication?.processIdentifier == ProcessInfo.processInfo.processIdentifier
    // T6：遮挡自报（NSWindow.occlusionState 免 TCC 权威信号；wgpu 对遮挡窗口报 Occluded 零呈现）
    let onScreen = win.occlusionState.contains(.visible)
    let obj: [String: Any] = [
        "x": Double(global.origin.x), "y": Double(global.origin.y),
        "w": Double(global.width), "h": Double(global.height),
        "refresh_hz": rate, "frontmost": front, "on_screen": onScreen,
        "display_id": Int(screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? CGDirectDisplayID ?? 0),
    ]
    let url = URL(fileURLWithPath: dir).appendingPathComponent("window.json")
    let tmp = url.deletingLastPathComponent().appendingPathComponent(".window.json.tmp")
    try? JSONSerialization.data(withJSONObject: obj).write(to: tmp)
    try? FileManager.default.removeItem(at: url)
    try? FileManager.default.moveItem(at: tmp, to: url)
    FileHandle.standardError.write("[window] \(global) @\(rate)Hz front=\(front)\n".data(using: .utf8)!)
}

final class AppDelegate: NSObject, NSApplicationDelegate, NSWindowDelegate {
    let engine: OpaquePointer?
    let videoView: SpikeVideoView
    let window: NSWindow
    let sampleDir: String
    var displayLink: CVDisplayLink?
    var clickAnchor: CGPoint?
    var dragActive = false
    var doneTimer: Timer?

    init(engine: OpaquePointer?, window: NSWindow, sampleDir: String, view: SpikeVideoView) {
        self.engine = engine
        self.window = window
        self.sampleDir = sampleDir
        // T6 宿主修正：单实例视图——AppBootstrap 创建并已配置（同层既接引擎又被窗口展示）；
        // 双实例会致引擎渲染进孤儿 layer（窗口黑屏，M2 屏采失效）
        videoView = view
        window.contentView = view
        // 定位由 AppBootstrap 择屏完成（此处不得 center，防拉回默认屏）
        super.init()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        FileHandle.standardError.write("[path2] didFinishLaunching\n".data(using: .utf8)!)
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        videoView.layoutSubtreeIfNeeded()
        writeWindowJSON(videoView, self.sampleDir)

        // 显示链：回调只发信号（渲染在 Rust 线程）
        var link: CVDisplayLink?
        if let screen = window.screen,
           let did = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? CGDirectDisplayID {
            CVDisplayLinkCreateWithCGDisplay(did, &link)
            FileHandle.standardError.write("[path2] display link bound to CGDisplay \(did)\n".data(using: .utf8)!)
        }
        if link == nil { CVDisplayLinkCreateWithActiveCGDisplays(&link) }
        guard let l = link else { NSApp.terminate(nil); return }
        displayLink = l
        let ctx = Unmanaged.passUnretained(self).toOpaque()
        let cb: CVDisplayLinkOutputCallback = { _, _, _, _, _, p in
            guard let p else { return kCVReturnError }
            let d = Unmanaged<AppDelegate>.fromOpaque(p).takeUnretainedValue()
            engine_signal(d.engine)
            return kCVReturnSuccess
        }
        CVDisplayLinkSetOutputCallback(l, cb, ctx)
        CVDisplayLinkStart(l)

        // 终态轮询（主线程收尾）
        doneTimer = Timer.scheduledTimer(withTimeInterval: 0.1, repeats: true) { [weak self] _ in
            guard let self, let e = self.engine else { return }
            if engine_done(e) == 1 {
                self.doneTimer?.invalidate()
                if let dl = self.displayLink { CVDisplayLinkStop(dl) }
                FileHandle.standardError.write("[path2] done → terminate\n".data(using: .utf8)!)
                NSApp.terminate(nil)
            }
        }

        installEventMonitors()

        // 周期重写 window.json（2s）：运行中可见性证据（采数门禁/事后审计用）
        let wdir = sampleDir
        Timer.scheduledTimer(withTimeInterval: 2.0, repeats: true) { [weak self] _ in
            guard let self, self.videoView.window != nil else { return }
            writeWindowJSON(self.videoView, wdir)
        }
    }

    func applicationWillTerminate(_ notification: Notification) {
        if let dl = displayLink { CVDisplayLinkStop(dl) }
    }

    // MARK: 事件转发（MR-1.15 cgevent：键 1/2/3 / 点击=seek / 拖动手势=scrub 步）
    func installEventMonitors() {
        NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .leftMouseDown, .leftMouseDragged, .leftMouseUp]) {
            [weak self] e in
            self?.handle(e)
            return e
        }
    }

    private func xToSeconds(_ x: CGFloat, seg: Double) -> Double {
        let b = videoView.bounds
        guard b.width > 0 else { return 0 }
        return min(max((x - b.minX) / b.width, 0), 0.9999) * seg
    }

    // S2/S3 段长由场景 JSON 决定；宿主不经 JSON——映射交给 engine（传 10s 段长口径一致）
    private let segmentSeconds: Double = 10.0

    private func handle(_ e: NSEvent) {
        guard let engine, e.window === window else { return }
        switch e.type {
        case .keyDown:
            guard let ch = e.charactersIgnoringModifiers, ["1", "2", "3"].contains(ch) else { return }
            engine_key(engine, Int64(Int(ch)!) - 1)
        case .leftMouseDown:
            clickAnchor = videoView.convert(e.locationInWindow, from: nil)
            dragActive = false
        case .leftMouseDragged:
            if let a = clickAnchor {
                let p = videoView.convert(e.locationInWindow, from: nil)
                if abs(p.x - a.x) > 3 || abs(p.y - a.y) > 3 { dragActive = true }
            }
        case .leftMouseUp:
            guard clickAnchor != nil else { return }
            let p = videoView.convert(e.locationInWindow, from: nil)
            clickAnchor = nil
            let x = Double(p.x), y = Double(p.y), w = Double(videoView.bounds.width)
            if dragActive {
                engine_drag_end(engine, x, y, w)
            } else {
                engine_click(engine, x, y, w)
            }
        default:
            break
        }
    }
}

final class AppBootstrap {
    static func run() -> Int32 {
        var scenario = "", name = "", sample = "", assets = "", s2 = "self", s3 = "self"
        var it = Array(CommandLine.arguments.dropFirst()).makeIterator()
        while let a = it.next() {
            func v() -> String { it.next() ?? "" }
            switch a {
            case "--scenario": scenario = v()
            case "--scenario-name": name = v()
            case "--sample-dir": sample = v()
            case "--assets-dir": assets = v()
            case "--s2-injection": s2 = v()
            case "--s3-injection": s3 = v()
            default: FileHandle.standardError.write("✘ 未知参数 \(a)\n".data(using: .utf8)!); return 2
            }
        }
        for (f, s) in [("--scenario", scenario), ("--scenario-name", name), ("--sample-dir", sample)] where s.isEmpty {
            FileHandle.standardError.write("✘ 缺参数 \(f)\n".data(using: .utf8)!)
            return 2
        }
        if assets.isEmpty {
            assets = URL(fileURLWithPath: scenario).deletingLastPathComponent()
                .deletingLastPathComponent().appendingPathComponent("assets").path
        }

        let app = NSApplication.shared
        app.setActivationPolicy(.regular)

        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1728, height: 972),
                              styleMask: [.titled, .closable, .resizable],
                              backing: .buffered, defer: false)
        window.title = "sox.spike — path(ii) Rust+wgpu"
        // T6 修正：窗口随活动空间（实证：非活动桌面时 wgpu surface 报 Occluded 零呈现，M1 假掉帧）
        window.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        // MR-1.12（R2 修订，MR-1.9 重登记）：选最高刷新率且可见区容纳 1728×972 基线的屏幕（MR-1.13 修订：固定 120Hz）
        if let fit = NSScreen.screens.first(where: { $0.visibleFrame.width >= 1728 && $0.visibleFrame.height >= 972 }) {
            let vf = fit.visibleFrame
            window.setFrameOrigin(NSPoint(x: vf.midX - 864, y: vf.midY - 486))
            // T5-F3 修复（#2-T6 实证）：居中在基线容不下的屏会触发 constrainFrameRect 按比例缩窗（1920→1728），
            // setFrameOrigin 只搬位不还原——强制恢复基线（(i) 同款修复，跨路径几何一致性 MR-1.17）
            window.setFrame(NSRect(origin: NSPoint(x: vf.midX - 864, y: vf.midY - 486),
                                   size: NSSize(width: 1728, height: 1019)), display: false)
            FileHandle.standardError.write(String(format: "[window-fix] restored content 1728×972, frame=%.0f×%.0f\n", window.frame.width, window.frame.height).data(using: .utf8)!)
        } else {
            window.center()
            FileHandle.standardError.write("⚠︎ 无可见区 ≥1728×972 的屏幕，回退居中（window.json 会被注入器拒收）\n".data(using: .utf8)!)
        }

        // 引擎（唯一视图实例：同层既接引擎又被窗口展示）
        let v = SpikeVideoView(frame: NSRect(x: 0, y: 0, width: 1728, height: 972))
        let layer = v.metalLayer
        layer.pixelFormat = .bgra8Unorm
        layer.framebufferOnly = true
        layer.maximumDrawableCount = 3
        layer.isOpaque = true
        layer.colorspace = CGColorSpace(name: CGColorSpace.sRGB) // T5-F5：显式 sRGB（MR-1.17 记录不调整）
        layer.drawableSize = CGSize(width: 1728, height: 972)
        v.wantsLayer = true

        let cfg: [String: Any] = [
            "scenario": scenario, "name": name, "sample_dir": sample,
            "assets_dir": assets, "s2_inj": s2, "s3_inj": s3,
            "refresh_hz": window.screen.flatMap {
                ($0.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? CGDirectDisplayID)
                    .flatMap { CGDisplayCopyDisplayMode($0)?.refreshRate }
            } ?? 60.0, // MR-1.13（R2 修订）：窗口屏实测刷新率（引擎半帧容差用）
            "layer": UInt64(UInt(bitPattern: Unmanaged.passUnretained(layer).toOpaque())),
            "surface": ["surface_colorspace": "kCGColorSpaceSRGB",
                        "drawable_w": 1728, "drawable_h": 972, "backing_scale": 1.0],
        ]
        let cfgJSON = String(data: try! JSONSerialization.data(withJSONObject: cfg), encoding: .utf8)!
        let engine = cfgJSON.withCString { p in engine_new(p) }
        guard let engine else {
            FileHandle.standardError.write("✘ engine_new 失败\n".data(using: .utf8)!)
            return 2
        }
        if engine_start(engine) != 0 {
            FileHandle.standardError.write("✘ engine_start 失败\n".data(using: .utf8)!)
            return 2
        }

        let delegate = AppDelegate(engine: engine, window: window, sampleDir: sample, view: v)
        app.delegate = delegate
        window.makeKeyAndOrderFront(nil)
        app.run()
        engine_free(engine)
        return 0
    }
}

exit(AppBootstrap.run())
