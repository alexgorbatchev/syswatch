// Say which window a process has on the screen, and fail if it has none.
// Unlike a screenshot, this needs no Screen Recording permission, which sessions
// over SSH do not have.
//
//   swift mac-window.swift <pid>
import CoreGraphics
import Foundation

guard CommandLine.arguments.count == 2, let pid = Int(CommandLine.arguments[1]) else {
    fputs("usage: mac-window.swift <pid>\n", stderr)
    exit(2)
}
let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
for window in windows where window[kCGWindowOwnerPID as String] as? Int == pid {
    guard window[kCGWindowLayer as String] as? Int == 0,
        let bounds = window[kCGWindowBounds as String] as? [String: Double],
        let width = bounds["Width"], let height = bounds["Height"], width > 400, height > 300
    else { continue }
    print("window on screen: \(Int(width))x\(Int(height))")
    exit(0)
}
fputs("process \(pid) has no window on the screen\n", stderr)
exit(1)
