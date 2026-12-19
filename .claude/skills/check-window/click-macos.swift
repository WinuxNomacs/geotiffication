// Clicks at a point of the screen, in points, as a real mouse does: Accessibility's own click does not reach the map.
// Usage: swift click-macos.swift <x> <y>
import CoreGraphics
import Foundation

let arguments = CommandLine.arguments
let point = CGPoint(x: Double(arguments[1])!, y: Double(arguments[2])!)
for type in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
    CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point, mouseButton: .left)!.post(tap: .cghidEventTap)
    usleep(80_000)
}
