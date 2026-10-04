// #2-T6：TCC 授权探针（无障碍 + 屏幕录制）。
// 判据：无障碍授权（CGEventPost 前置）由 AXIsProcessTrusted() 判定；
//       屏幕录制授权（CGWindowList 截图/遮挡判据前置）由 CGPreflightScreenCaptureAccess() 判定。
// 输出：PROBE_PASS（无障碍已授）/ PROBE_FAIL_ACCESSIBILITY；附 SCREEN_CAPTURE_OK / SCREEN_CAPTURE_NO。
import ApplicationServices
import CoreGraphics
import Foundation

let ax = AXIsProcessTrusted()
let sc = CGPreflightScreenCaptureAccess()
print("accessibility=\(ax ? "OK" : "NO")")
print("screen_capture=\(sc ? "OK" : "NO")")
if ax { print("PROBE_PASS") } else { print("PROBE_FAIL_ACCESSIBILITY") }
exit(ax ? 0 : 1)
