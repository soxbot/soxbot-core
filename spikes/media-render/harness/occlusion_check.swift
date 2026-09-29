// #2-T6：遮挡门禁（受控环境前提核验）。
// 读 window.json → CGWindowList 取同空间屏上普通层窗口 → 计算与播放器窗口的重叠覆盖率；
// 覆盖率 > 容差 或 窗口不在屏 → exit 2（采数拒绝；T5-F1 实证：wgpu surface 对遮挡窗口报 Occluded 不呈现）。
// 用法：occlusion_check --sample-dir <dir> [--max-cover 0.05]
import AppKit
import CoreGraphics

func readJSON(_ path: String) -> [String: Any]? {
    guard let d = FileManager.default.contents(atPath: path) else { return nil }
    return (try? JSONSerialization.jsonObject(with: d)) as? [String: Any]
}

func err(_ s: String) { FileHandle.standardError.write((s + "\n").data(using: .utf8)!) }

var sampleDir = ""
var maxCover = 0.05
var args = Array(CommandLine.arguments.dropFirst())
var i = 0
while i < args.count {
    switch args[i] {
    case "--sample-dir": sampleDir = args[i + 1]; i += 2
    case "--max-cover": maxCover = Double(args[i + 1]) ?? 0.05; i += 2
    default: err("未知参数 \(args[i])"); exit(2)
    }
}
guard let wj = readJSON(sampleDir + "/window.json"),
      let x = wj["x"] as? Double, let y = wj["y"] as? Double,
      let w = wj["w"] as? Double, let h = wj["h"] as? Double,
      let dispId = wj["display_id"] as? Int, dispId != 0 else {
    err("[occ] window.json 缺失/不完整"); exit(2)
}
let playerRect = CGRect(x: x, y: y, width: w, height: h)

// CG 窗口坐标（左上原点）；AppKit window.json 的 y 是左下原点全局坐标——换算
let primaryH = NSScreen.screens.first?.frame.height ?? 1080
let playerCG = CGRect(x: x, y: primaryH - y - h, width: w, height: h)

let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
var covered: Double = 0
var frontOk = false
var found = false
for win in list {
    let ownerPid = win[kCGWindowOwnerPID as String] as? Int ?? -1
    let layer = win[kCGWindowLayer as String] as? Int ?? 0
    let bounds = win[kCGWindowBounds as String] as? [String: Double] ?? [:]
    guard let bx = bounds["X"], let by = bounds["Y"], let bw = bounds["Width"], let bh = bounds["Height"] else { continue }
    let r = CGRect(x: bx, y: by, width: bw, height: bh)
    if layer != 0 { continue } // 只看普通层（菜单/Dock 等高 z 不算业务遮挡）
    let pid = ProcessInfo.processInfo.processIdentifier
    // 匹配本进程普通层窗口：CGWindowBounds 含标题栏（视图矩形上移 ~14pt），用面积重叠判定而非中心点
    if ownerPid == pid {
        let inter0 = r.intersection(playerCG)
        let overlap = inter0.isNull ? 0.0 : inter0.width * inter0.height
        if overlap >= 0.5 * playerCG.width * playerCG.height {
            found = true
            frontOk = true // 普通层从高到低遍历：首个命中即本窗且为最前
            continue
        }
    }
    if found { continue } // 本窗之下（低 z）不遮挡
    let inter = r.intersection(playerCG)
    if !inter.isNull && inter.width > 0 && inter.height > 0 {
        covered += inter.width * inter.height
    }
}
// 门禁主判据：window.json on_screen 自报（NSWindow.occlusionState·免 TCC 权威信号）
let onScreen = wj["on_screen"] as? Bool ?? false
if !onScreen {
    err("[occ] ✘ on_screen=false（窗口被遮挡/在非活动 Space·wgpu 将报 Occluded 零呈现）")
    exit(2)
}
// CGWindowList 重叠检测：best-effort（终端无屏幕录制授权时列表盲，不算失败）
if found {
    let coverRatio = min(covered / (w * h), 1.0)
    err(String(format: "[occ] CGWindowList 覆盖率=%.3f 容差=%.2f", coverRatio, maxCover))
    if coverRatio > maxCover {
        err("[occ] ✘ 遮挡超容差（受控环境不成立，拒绝采数）")
        exit(2)
    }
} else {
    err("[occ] CGWindowList 未见本窗（终端或缺屏幕录制授权·以 on_screen 自报为准）")
}
print("[occ] PASS")
