// Prints the number, size and title of each window of a process on screen, one per line, for `screencapture -l`.
// Usage: swift window-macos.swift <pid>
import CoreGraphics
import Foundation

guard CommandLine.arguments.count == 2, let pid = Int(CommandLine.arguments[1]) else {
    FileHandle.standardError.write("usage: swift window-macos.swift <pid>\n".data(using: .utf8)!)
    exit(2)
}
let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
    as? [[String: Any]] ?? []
for window in windows where (window[kCGWindowOwnerPID as String] as? Int) == pid {
    let number = window[kCGWindowNumber as String] as? Int ?? 0
    let bounds = window[kCGWindowBounds as String] as? [String: Double] ?? [:]
    // Without the permission to record the screen, titles of other programs' windows are left out.
    let title = window[kCGWindowName as String] as? String ?? "?"
    print("\(number) \(Int(bounds["Width"] ?? 0))x\(Int(bounds["Height"] ?? 0)) \(title)")
}
