// #2-T6：CGEvent 注入器（MR-1.15 外注主路径）。
// 职责：等 window.json+ready.json → 按 scenarios.json 序列在墙钟时刻注入 S2 键+点击 / S3 拖动手势；
// 逐事件记录 injected_ns（CLOCK_REALTIME，与播放器同钟）→ injections.jsonl；S3 由 merge_injections.py 回填 latency.jsonl。
// 边界：注入器独立进程组运行（measure.sh setsid），不进播放器 pgid（M4 聚合不受污染）。
// fail-loud：TCC 无障碍授权缺失（事件不达）→ 超时退出 2；window/ready 缺失 → 退出 2。
import AppKit
import CoreGraphics

func nowNs() -> UInt64 { clock_gettime_nsec_np(CLOCK_REALTIME) }

struct Jump { let seq: Int; let track: Int; let targetS: Double; let atNs: UInt64 }
struct Scrub { let step: Int; let targetS: Double; let atNs: UInt64 }

struct View { let x: Double, y: Double, w: Double, h: Double }

func readJSON(_ path: String) -> [String: Any]? {
    guard let d = FileManager.default.contents(atPath: path) else { return nil }
    return (try? JSONSerialization.jsonObject(with: d)) as? [String: Any]
}

func log(_ s: String) { FileHandle.standardError.write(("[inj] " + s + "\n").data(using: .utf8)!) }

let args = Array(CommandLine.arguments.dropFirst())
var scenario = "", sname = "", sampleDir = ""
var timeoutSec = 120.0
var i = 0
while i < args.count {
    switch args[i] {
    case "--scenario": scenario = args[i + 1]; i += 2
    case "--scenario-name": sname = args[i + 1]; i += 2
    case "--sample-dir": sampleDir = args[i + 1]; i += 2
    case "--timeout-sec": timeoutSec = Double(args[i + 1]) ?? 120; i += 2
    default: log("未知参数 \(args[i])"); exit(2)
    }
}
guard !scenario.isEmpty, !sname.isEmpty, !sampleDir.isEmpty else { log("缺参数"); exit(2) }
guard sname == "S2" || sname == "S3" else { log("仅 S2/S3 需要注入（S1 无注入）"); exit(2) }

let deadline = nowNs() + UInt64(timeoutSec * 1e9)

// 1) 等 window.json（播放器 didFinishLaunching 落盘：视图全局矩形 + 刷新率 + 前台自报）
var view: View?
var refreshHz = 0.0
while view == nil {
    if nowNs() > deadline { log("超时：window.json 未出现（播放器未起/未授权落盘）"); exit(2) }
    if let wj = readJSON(sampleDir + "/window.json") {
        view = View(x: wj["x"] as! Double, y: wj["y"] as! Double,
                    w: wj["w"] as! Double, h: wj["h"] as! Double)
        refreshHz = wj["refresh_hz"] as! Double
        if refreshHz < 59.0 { log("⚠︎ 刷新率 \(refreshHz)Hz < 60（MR-1.13 受控要求）——继续但记录") }
    } else { usleep(5000) }
}
guard let v = view else { exit(2) }
log("视图 global=(\(v.x),\(v.y)) \(v.w)×\(v.h) @\(refreshHz)Hz")

// AppKit 坐标（主屏左下原点）→ CGEvent 坐标（主屏左上原点）
let primaryH = NSScreen.screens.first?.frame.height ?? 1080
func cgY(_ appkitBottom: Double, height: Double) -> Double { primaryH - appkitBottom - height }

// 2) 等 ready.json first_presented_ns（t0 = 播放起点）
var t0: UInt64?
while t0 == nil {
    if nowNs() > deadline { log("超时：ready.json 未出现"); exit(2) }
    if let rj = readJSON(sampleDir + "/ready.json"), let f = rj["first_presented_ns"] as? UInt64 { t0 = f }
    else { usleep(5000) }
}
log("t0=\(t0!)")

// 3) 解析场景序列
guard let doc = readJSON(scenario) else { log("场景文件不可读"); exit(2) }
var jumps: [Jump] = []
var scrubs: [Scrub] = []
if sname == "S2" {
    let s2 = doc["s2"] as! [String: Any]
    let js = s2["jumps"] as! [[String: Any]]
    for j in js {
        let at = UInt64((j["at_s"] as! Double) * 1e9)
        jumps.append(Jump(seq: j["seq"] as! Int, track: j["track"] as! Int,
                          targetS: j["target_s"] as! Double, atNs: t0! + at))
    }
} else {
    let s3 = doc["s3"] as! [String: Any]
    let ss = s3["scrub"] as! [[String: Any]]
    for s in ss {
        let at = UInt64((s["at_ms"] as! Double) * 1e6)
        scrubs.append(Scrub(step: s["step"] as! Int, targetS: s["target_s"] as! Double, atNs: t0! + at))
    }
}
jumps.sort { $0.atNs < $1.atNs }
scrubs.sort { $0.atNs < $1.atNs }
log("序列：\(sname) jumps=\(jumps.count) scrubs=\(scrubs.count)")

// 4) 注入原语（注入后立刻取墙钟 = injected_ns；同 CLOCK_REALTIME 时钟域）
let src = CGEventSource(stateID: .hidSystemState)

func postKey(_ ch: String) -> UInt64 {
    let codes: [String: CGKeyCode] = ["1": 18, "2": 19, "3": 20] // kVK_ANSI_1/2/3
    let down = CGEvent(keyboardEventSource: src, virtualKey: codes[ch]!, keyDown: true)
    // 布局无关：直接设 unicode 串（宿主按 charactersIgnoringModifiers=="1"/"2"/"3" 匹配）
    down?.keyboardSetUnicodeString(stringLength: 1, unicodeString: Array(ch.utf16))
    down?.post(tap: .cghidEventTap)
    usleep(15000)
    let up = CGEvent(keyboardEventSource: src, virtualKey: codes[ch]!, keyDown: false)
    up?.post(tap: .cghidEventTap)
    return nowNs()
}

func postClick(_ x: Double, _ y: Double) -> UInt64 {
    let pt = CGPoint(x: x, y: y)
    CGEvent(mouseEventSource: src, mouseType: .leftMouseDown, mouseCursorPosition: pt, mouseButton: .left)?.post(tap: .cghidEventTap)
    usleep(40000)
    CGEvent(mouseEventSource: src, mouseType: .leftMouseUp, mouseCursorPosition: pt, mouseButton: .left)?.post(tap: .cghidEventTap)
    return nowNs()
}

func postDrag(fromX: Double, toX: Double, y: Double) -> UInt64 {
    let steps = 6
    for k in 0...steps {
        let x = fromX + (toX - fromX) * Double(k) / Double(steps)
        let pt = CGPoint(x: x, y: y)
        if k == 0 {
            CGEvent(mouseEventSource: src, mouseType: .leftMouseDown, mouseCursorPosition: pt, mouseButton: .left)?.post(tap: .cghidEventTap)
        } else {
            CGEvent(mouseEventSource: src, mouseType: .leftMouseDragged, mouseCursorPosition: pt, mouseButton: .left)?.post(tap: .cghidEventTap)
        }
        usleep(12000)
    }
    CGEvent(mouseEventSource: src, mouseType: .leftMouseUp,
            mouseCursorPosition: CGPoint(x: toX, y: y), mouseButton: .left)?.post(tap: .cghidEventTap)
    return nowNs()
}

func waitUntil(_ atNs: UInt64) {
    while true {
        let now = nowNs()
        if now >= atNs { return }
        let remainUs = Double(atNs - now) / 1000.0
        usleep(useconds_t(min(remainUs, 2000)))
    }
}

// 5) 执行序列并落 injections.jsonl（原子写临时文件后改名）
let outPath = sampleDir + "/injections.jsonl"
var lines: [String] = []
let yC = cgY(v.y, height: v.h) + v.h / 2  // 视图垂直中心（CG 坐标）

func xFor(_ targetS: Double) -> Double { v.x + (targetS / 10.0) * v.w } // MR-1.15 同构映射

if sname == "S2" {
    for j in jumps {
        waitUntil(j.atNs)
        // 每跳 = 键(切活跃轨) + 点击(x→target)；injected_ns 取点击后墙钟（seek 语义时刻）
        let _ = postKey(String(j.track + 1))
        usleep(30000)
        let x = xFor(j.targetS)
        let ns = postClick(x, yC)
        lines.append(String(format: "{\"kind\":\"jump\",\"seq\":%d,\"track\":%d,\"target_s\":%.3f,\"injected_ns\":%llu,\"x\":%.1f,\"y\":%.1f}", j.seq, j.track, j.targetS, ns, x, yC))
        log("jump seq=\(j.seq) track=\(j.track) target=\(j.targetS)s ns=\(ns)")
    }
} else {
    for s in scrubs {
        waitUntil(s.atNs)
        let xT = xFor(s.targetS)
        let xS = max(v.x, xT - 60) // 拖动手势：从目标左侧 60px 拖到位（>3px 阈值成立）
        let ns = postDrag(fromX: xS, toX: xT, y: yC)
        lines.append(String(format: "{\"kind\":\"scrub\",\"step\":%d,\"target_s\":%.3f,\"injected_ns\":%llu,\"x\":%.1f,\"y\":%.1f}", s.step, s.targetS, ns, xT, yC))
        log("scrub step=\(s.step) target=\(s.targetS)s ns=\(ns)")
    }
}

let tmp = outPath + ".tmp"
try lines.joined(separator: "\n").appending(lines.isEmpty ? "" : "\n").write(toFile: tmp, atomically: true, encoding: .utf8)
_ = try? FileManager.default.replaceItemAt(URL(fileURLWithPath: outPath), withItemAt: URL(fileURLWithPath: tmp))
log("完成：\(lines.count) 条 → \(outPath)")
