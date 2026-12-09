import AppKit
import CoreGraphics

enum DisplayNavigator {
    enum Direction {
        case left, right
    }

    enum Result {
        case moved, noDisplayInDirection, unavailable
    }

    @MainActor
    static func move(_ direction: Direction, from origin: CGPoint?) -> Result {
        guard let cursor = CGEvent(source: nil)?.location else { return .unavailable }
        let displays = NSScreen.screens.compactMap { screen -> CGRect? in
            guard let number = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber else { return nil }
            return CGDisplayBounds(number.uint32Value)
        }
        let start = origin ?? cursor
        guard displays.contains(where: { $0.contains(start) }) else { return .unavailable }
        guard let target = destination(direction, from: start, displays: displays) else { return .noDisplayInDirection }
        return CGWarpMouseCursorPosition(target) == .success ? .moved : .unavailable
    }

    static func destination(_ direction: Direction, from origin: CGPoint, displays: [CGRect]) -> CGPoint? {
        guard let current = displays.first(where: { $0.contains(origin) }) else { return nil }
        let toRight = direction == .right
        let candidates = displays.filter { toRight ? $0.midX > current.midX : $0.midX < current.midX }

        func distance(_ display: CGRect) -> (CGFloat, CGFloat) {
            let horizontal = toRight ? display.minX - current.maxX : current.minX - display.maxX
            let vertical = max(0, display.minY - origin.y, origin.y - display.maxY)
            return (hypot(max(0, horizontal), vertical), abs(display.midX - current.midX))
        }

        guard let display = candidates.min(by: { distance($0) < distance($1) }) else { return nil }
        let inset = min(24, display.width / 2)
        let margin = min(8, display.height / 2)
        let x = toRight ? display.minX + inset : display.maxX - inset
        let y = max(display.minY + margin, min(display.maxY - margin, origin.y))
        return CGPoint(x: x, y: y)
    }
}
