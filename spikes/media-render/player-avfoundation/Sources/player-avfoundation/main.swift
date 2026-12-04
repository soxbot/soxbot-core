// #2-T3：路径 (i) AVFoundation + Metal 最小预览 —— CLI 与 AppKit 装配。
// 契约：spikes/media-render/README.md（--scenario/--scenario-name/--sample-dir；--speed 仅 mock，真实播放器恒速 1）
// MR-1.10 release；MR-1.12 CAMetalLayer（禁 AVPlayerLayer）·窗口 1920×1080·S1=2×2 网格/S2S3 全窗；
// MR-1.13 vsync FIFO（CVDisplayLink 节拍 + CAMetalLayer FIFO）；MR-1.14 presented 计数 = MTLDrawable.addPresentedHandler（墙钟）；
// MR-1.15 注入 self|cgevent 双模。

import AppKit
import Metal

struct CLI {
    var scenario: String = ""
    var scenarioName: String = ""
    var sampleDir: String = ""
    var assetsDir: String = ""
    var s2Injection: String = "self"
    var s3Injection: String = "self"
}

enum CLIError: Error, CustomStringConvertible {
    case missing(String)
    case badValue(String)
    var description: String {
        switch self {
        case .missing(let f): return "缺必填参数（\(f)）"
        case .badValue(let m): return "参数非法：\(m)"
        }
    }
}

func parseCLI() throws -> CLI {
    var c = CLI()
    var it = Array(CommandLine.arguments.dropFirst()).makeIterator()
    while let a = it.next() {
        func value(_ flag: String) throws -> String {
            guard let v = it.next() else { throw CLIError.missing(flag) }
            return v
        }
        switch a {
        case "--scenario": c.scenario = try value(a)
        case "--scenario-name": c.scenarioName = try value(a)
        case "--sample-dir": c.sampleDir = try value(a)
        case "--assets-dir": c.assetsDir = try value(a)
        case "--s2-injection": c.s2Injection = try value(a)
        case "--s3-injection": c.s3Injection = try value(a)
        default: throw CLIError.badValue("未知参数 \(a)")
        }
    }
    for (f, v) in [("--scenario", c.scenario), ("--scenario-name", c.scenarioName), ("--sample-dir", c.sampleDir)] {
        if v.isEmpty { throw CLIError.missing(f) }
    }
    guard ["S1", "S2", "S3"].contains(c.scenarioName) else { throw CLIError.badValue("--scenario-name 必须为 S1|S2|S3") }
    guard ["self", "cgevent"].contains(c.s2Injection), ["self", "cgevent"].contains(c.s3Injection) else {
        throw CLIError.badValue("--s2-injection/--s3-injection 必须为 self|cgevent")
    }
    if c.assetsDir.isEmpty {
        // 默认：<scenario 目录>/../assets（仓库布局 fixtures/../assets）
        c.assetsDir = URL(fileURLWithPath: c.scenario).deletingLastPathComponent()
            .deletingLastPathComponent().appendingPathComponent("assets").path
    }
    return c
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
    // T6：遮挡自报（免 TCC 权威信号；与(ii)字段对齐）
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

final class AppDelegate: NSObject, NSApplicationDelegate {
    let cli: CLI
    let videoView: SpikeVideoView
    let renderer: Path1Renderer
    let window: NSWindow

    init(cli: CLI) throws {
        self.cli = cli
        guard let device = MTLCreateSystemDefaultDevice() else {
            throw CLIError.badValue("无可用 Metal 设备")
        }
        window = NSWindow(
            // MR-1.12（R2 修订，MR-1.9 重登记）：基线窗口内容 1728×972（0.9 等比缩放呈现 1080p 素材）。
            // 依据：60Hz 屏上 SCK 量化误差恒 ≈1 帧（17.3ms ≥ 16.67ms），M2「采集分辨率 < 1 帧」物理不可满足；
            // 唯一 120Hz 屏（内置）visibleFrame=1728×1084，容纳 1920×1080 不可行 ⇒ 基线降档为 1728×972。
            contentRect: NSRect(x: 0, y: 0, width: 1728, height: 972),
            styleMask: [.titled, .closable, .resizable],
            backing: .buffered, defer: false)
        window.title = "sox.spike — path(i) AVFoundation+Metal"
        // T6 修正：窗口随活动空间（与(ii)同口径；非活动桌面时 wgpu 遮挡敏感但 (i) 也需同受控口径）
        window.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        window.center()
        // MR-1.12（R2 修订）：选最高刷新率且可见区容纳 1728×972 基线的屏幕（当前 = 内置 120Hz 屏，MR-1.13 修订：固定 120Hz）
        if let fit = NSScreen.screens.first(where: { $0.visibleFrame.width >= 1728 && $0.visibleFrame.height >= 972 }) {
            let vf = fit.visibleFrame
            window.setFrameOrigin(NSPoint(x: vf.midX - 864, y: vf.midY - 486))
            // T5-F3 修复（#2-T6 实证）：window.center() 在基线容不下的屏会触发 constrainFrameRect 按比例缩窗
            //（实测 1920×1080 → 1728×998，SCK/CGWindowList 与 AppKit 自报不一致），setFrameOrigin 只搬位不还原——强制恢复基线尺寸
            let fixed = NSRect(origin: NSPoint(x: vf.midX - 864, y: vf.midY - 486),
                               size: NSSize(width: 1728, height: 1019)) // 972 内容 + 47 标题栏（titled）
            window.setFrame(fixed, display: false)
            FileHandle.standardError.write(String(format: "[window-fix] restored content 1728×972, frame=%.0f×%.0f\n", window.frame.width, window.frame.height).data(using: .utf8)!)
        }
        videoView = SpikeVideoView(frame: NSRect(x: 0, y: 0, width: 1728, height: 972))
        let layer = videoView.metalLayer
        layer.device = device
        layer.pixelFormat = .bgra8Unorm
        layer.framebufferOnly = true
        layer.maximumDrawableCount = 3          // FIFO 深度（MR-1.13）
        layer.isOpaque = true
        videoView.wantsLayer = true
        renderer = try Path1Renderer(cli: cli, view: videoView, device: device)
        window.contentView = videoView
        super.init()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        FileHandle.standardError.write("[path1] didFinishLaunching\n".data(using: .utf8)!)
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        videoView.layoutSubtreeIfNeeded()
        writeWindowJSON(videoView, cli.sampleDir)
        // 周期重写 window.json（2s）：运行中可见性证据
        let wdir = cli.sampleDir
        Timer.scheduledTimer(withTimeInterval: 2.0, repeats: true) { [weak self] _ in
            guard let self, self.videoView.window != nil else { return }
            writeWindowJSON(self.videoView, wdir)
        }
        renderer.startDisplayLink()             // 窗口就绪后启动 vsync 节拍（MR-1.13）
    }

    func applicationWillTerminate(_ notification: Notification) {
        renderer.finishAndWrite()
    }
}

final class AppBootstrap {
    static func run() -> Int32 {
        let cli: CLI
        do { cli = try parseCLI() } catch {
            FileHandle.standardError.write("✘ \(error)\n".data(using: .utf8)!)
            return 2
        }
        // 素材存在性 fail-loud
        for n in 1...3 {
            let p = URL(fileURLWithPath: cli.assetsDir).appendingPathComponent("seg\(n).mov")
            guard FileManager.default.fileExists(atPath: p.path) else {
                FileHandle.standardError.write("✘ 素材缺失：\(p.path)\n".data(using: .utf8)!)
                return 2
            }
        }
        let app = NSApplication.shared
        app.setActivationPolicy(.regular)
        let delegate: AppDelegate
        do { delegate = try AppDelegate(cli: cli) } catch {
            FileHandle.standardError.write("✘ \(error)\n".data(using: .utf8)!)
            return 2
        }
        app.delegate = delegate
        app.run() // 退出由渲染线程场景终态触发 NSApp.terminate
        return 0
    }
}

// 顶层入口（SwiftPM executable：main.swift 语义由文件名提供）
exit(AppBootstrap.run())
