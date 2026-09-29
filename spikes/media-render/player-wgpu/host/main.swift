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
    let obj: [String: Any] = [
        "x": Double(global.origin.x), "y": Double(global.origin.y),
        "w": Double(global.width), "h": Double(global.height),
        "refresh_hz": rate, "frontmost": front, "display_id": Int(screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? CGDirectDisplayID ?? 0),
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

    init(engine: OpaquePointer?, window: NSWindow, sampleDir: String) {
        self.engine = engine
        self.window = window
        self.sampleDir = sampleDir
        let v = SpikeVideoView(frame: NSRect(x: 0, y: 0, width: 1920, height: 1080))
        let layer = v.metalLayer
        layer.pixelFormat = .bgra8Unorm
        layer.framebufferOnly = true
        layer.maximumDrawableCount = 3
        layer.isOpaque = true
        layer.drawableSize = CGSize(width: 1920, height: 1080)
        v.wantsLayer = true
        videoView = v
        window.contentView = v
        window.center()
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

        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1920, height: 1080),
                              styleMask: [.titled, .closable, .resizable],
                              backing: .buffered, defer: false)
        window.title = "sox.spike — path(ii) Rust+wgpu"
        window.center()

        // 引擎（先建视图拿 layer 指针）
        let v = SpikeVideoView(frame: NSRect(x: 0, y: 0, width: 1920, height: 1080))
        let layer = v.metalLayer
        layer.pixelFormat = .bgra8Unorm
        layer.framebufferOnly = true
        layer.maximumDrawableCount = 3
        layer.isOpaque = true
        layer.drawableSize = CGSize(width: 1920, height: 1080)

        let cfg: [String: Any] = [
            "scenario": scenario, "name": name, "sample_dir": sample,
            "assets_dir": assets, "s2_inj": s2, "s3_inj": s3,
            "layer": UInt64(UInt(bitPattern: Unmanaged.passUnretained(layer).toOpaque())),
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

        let delegate = AppDelegate(engine: engine, window: window, sampleDir: sample)
        app.delegate = delegate
        // contentView 在 AppDelegate.init 内装配（同一 view 实例）
        window.contentView = delegate.videoView
        app.run()
        engine_free(engine)
        return 0
    }
}

exit(AppBootstrap.run())
