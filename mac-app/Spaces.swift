import AppKit
import Carbon
import CoreGraphics

enum SpaceDirection {
    case left, right

    var offset: Int { self == .left ? -1 : 1 }
}

@MainActor
final class SpaceNavigator {
    enum Result {
        case switched, boundary, chooseInMissionControl
    }

    private typealias MainConnection = @convention(c) () -> Int32
    private typealias ReadLayout = @convention(c) (Int32) -> Unmanaged<CFArray>?
    private typealias ReadDisplay = @convention(c) (Int32) -> Unmanaged<CFString>?
    private typealias ReadWindowSpaces = @convention(c) (Int32, Int32, CFArray) -> Unmanaged<CFArray>?
    private typealias LookUpProcess = @convention(c) (pid_t, UnsafeMutablePointer<ProcessSerialNumber>) -> Int32
    private typealias FocusWindow = @convention(c) (UnsafeMutablePointer<ProcessSerialNumber>, UInt32, UInt32) -> Int32

    private let skyLight = dlopen("/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight", RTLD_LAZY)
    private let applicationServices = dlopen("/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices", RTLD_LAZY)

    private struct Display {
        let identifier: String
        let orderedSpaces: [UInt64]
        let current: UInt64
    }

    private struct Window {
        let id: CGWindowID
        let application: NSRunningApplication
    }

    func move(_ direction: SpaceDirection) async -> Result {
        guard let skyLight, let applicationServices,
              let main = dlsym(skyLight, "CGSMainConnectionID"),
              let read = dlsym(skyLight, "CGSCopyManagedDisplaySpaces"),
              let readSpaces = dlsym(skyLight, "CGSCopySpacesForWindows"),
              let lookup = dlsym(applicationServices, "GetProcessForPID"),
              let focusSymbol = dlsym(skyLight, "_SLPSSetFrontProcessWithOptions") else {
            return .chooseInMissionControl
        }
        let connection = unsafeBitCast(main, to: MainConnection.self)()
        let readLayout = unsafeBitCast(read, to: ReadLayout.self)
        let activeIdentifier = dlsym(skyLight, "CGSCopyActiveMenuBarDisplayIdentifier")
            .flatMap { unsafeBitCast($0, to: ReadDisplay.self)(connection)?.takeRetainedValue() }
            .map { $0 as String }
        let displays = layout(readLayout, connection)
        guard let display = displays.first(where: { $0.identifier == activeIdentifier })
                ?? (displays.count == 1 ? displays.first : nil),
              let currentIndex = display.orderedSpaces.firstIndex(of: display.current) else {
            return .chooseInMissionControl
        }
        let nextIndex = currentIndex + direction.offset
        guard display.orderedSpaces.indices.contains(nextIndex) else { return .boundary }
        let target = display.orderedSpaces[nextIndex]

        let windowSpaces = unsafeBitCast(readSpaces, to: ReadWindowSpaces.self)
        guard let window = frontWindow(of: target, membership: windowSpaces, connection: connection) else {
            return .chooseInMissionControl
        }
        let original = frontWindow(of: display.current, membership: windowSpaces,
                                   connection: connection, options: .optionOnScreenOnly)
        let process = unsafeBitCast(lookup, to: LookUpProcess.self)
        let focusWindow = unsafeBitCast(focusSymbol, to: FocusWindow.self)
        // Focus the existing window in response to a physical mouse gesture.
        // Changing WindowServer's current Space alone does not make it visible.
        func focus(_ window: Window) -> Bool {
            var psn = ProcessSerialNumber()
            return process(window.application.processIdentifier, &psn) == 0
                && focusWindow(&psn, window.id, 0x200) == 0
        }

        func currentSpace() -> UInt64? {
            layout(readLayout, connection).first { $0.identifier == display.identifier }?.current
        }

        func waitFor(_ window: Window, in space: UInt64, attempts: Int) async -> Bool {
            for _ in 0..<attempts {
                do { try await Task.sleep(nanoseconds: 80_000_000) } catch { return false }
                if currentSpace() == space && windows(.optionOnScreenOnly).contains(where: {
                    ($0[kCGWindowNumber as String] as? CGWindowID) == window.id
                }) {
                    return true
                }
            }
            return false
        }

        if focus(window), await waitFor(window, in: target, attempts: 5) { return .switched }
        if let original,
           window.application.processIdentifier != original.application.processIdentifier,
           window.application.activate(options: [.activateIgnoringOtherApps]) {
            try? await Task.sleep(nanoseconds: 240_000_000)
            _ = focus(window)
            if await waitFor(window, in: target, attempts: 8) { return .switched }
            if let current = currentSpace(), current != display.current && current != target {
                _ = original.application.activate(options: [.activateIgnoringOtherApps])
                try? await Task.sleep(nanoseconds: 240_000_000)
                _ = focus(original)
                _ = await waitFor(original, in: display.current, attempts: 6)
            }
        }
        return .chooseInMissionControl
    }

    private func layout(_ read: ReadLayout, _ connection: Int32) -> [Display] {
        let displays = read(connection)?.takeRetainedValue() as? [[String: Any]] ?? []
        return displays.compactMap { data in
            guard let identifier = data["Display Identifier"] as? String,
                  let entries = data["Spaces"] as? [[String: Any]],
                  let current = (data["Current Space"] as? [String: Any])?["id64"] as? UInt64 else { return nil }
            return Display(identifier: identifier, orderedSpaces: entries.compactMap { $0["id64"] as? UInt64 }, current: current)
        }
    }

    private func frontWindow(of target: UInt64, membership: ReadWindowSpaces, connection: Int32,
                             options: CGWindowListOption = .optionAll) -> Window? {
        for window in windows(options) {
            guard window[kCGWindowLayer as String] as? Int == 0,
                  let id = window[kCGWindowNumber as String] as? CGWindowID,
                  let pid = window[kCGWindowOwnerPID as String] as? Int32,
                  let application = NSRunningApplication(processIdentifier: pid),
                  application.activationPolicy == .regular, !application.isHidden,
                  (window[kCGWindowAlpha as String] as? Double ?? 1) > 0 else { continue }
            let number = NSNumber(value: id)
            let spaces = membership(connection, 7, [number] as CFArray)?.takeRetainedValue() as? [NSNumber] ?? []
            if spaces.count == 1 && spaces[0].uint64Value == target { return Window(id: id, application: application) }
        }
        return nil
    }

    private func windows(_ options: CGWindowListOption) -> [[String: Any]] {
        CGWindowListCopyWindowInfo(options, kCGNullWindowID) as? [[String: Any]] ?? []
    }
}
