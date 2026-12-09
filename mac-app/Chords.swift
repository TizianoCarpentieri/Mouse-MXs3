import AppKit
import AudioToolbox
import CoreGraphics

@MainActor
final class MacChords {
    private struct Held {
        let down: CGEvent
        var dragging = false
        var used = false
    }

    private static let marker: Int64 = 0x4D_58_43_48
    private var tap: CFMachPort?
    private var source: CFRunLoopSource?
    private var buttons: [Int: Held] = [:]
    private var mutedMiddle = false
    private var commandHeld = false
    private var switchRemainder: Int64 = 0
    private var volumeRemainder: Int64 = 0
    var enabled: () -> Bool = { false }

    func start() -> Bool {
        guard tap == nil else { return true }
        guard CGPreflightListenEventAccess(), CGPreflightPostEventAccess() else { return false }
        let kinds: [CGEventType] = [
            .rightMouseDown, .rightMouseUp, .otherMouseDown, .otherMouseUp,
            .rightMouseDragged, .otherMouseDragged, .mouseMoved, .scrollWheel
        ]
        let mask = kinds.reduce(CGEventMask(0)) { $0 | (CGEventMask(1) << $1.rawValue) }
        guard let port = CGEvent.tapCreate(
            tap: .cgSessionEventTap, place: .headInsertEventTap, options: .defaultTap,
            eventsOfInterest: mask, callback: { _, kind, event, context in
                guard let context else { return Unmanaged.passUnretained(event) }
                return Unmanaged<MacChords>.fromOpaque(context).takeUnretainedValue().handle(kind, event)
            }, userInfo: Unmanaged.passUnretained(self).toOpaque()
        ), let stream = CFMachPortCreateRunLoopSource(kCFAllocatorDefault, port, 0) else { return false }
        tap = port
        source = stream
        // The event tap callback runs on the main thread, including when a menu is open.
        CFRunLoopAddSource(CFRunLoopGetMain(), stream, .commonModes)
        CGEvent.tapEnable(tap: port, enable: true)
        return true
    }

    func stop() {
        cancel()
        if let source { CFRunLoopRemoveSource(CFRunLoopGetMain(), source, .commonModes) }
        if let tap { CFMachPortInvalidate(tap) }
        source = nil
        tap = nil
    }

    func cancel() {
        finishSwitch()
        let location = CGEvent(source: nil)?.location
        for (button, held) in buttons where held.dragging {
            let kind: CGEventType = button == 1 ? .rightMouseUp : .otherMouseUp
            if let up = CGEvent(mouseEventSource: nil, mouseType: kind,
                                mouseCursorPosition: location ?? held.down.location,
                                mouseButton: CGMouseButton(rawValue: UInt32(button)) ?? .center) {
                up.setIntegerValueField(.mouseEventButtonNumber, value: Int64(button))
                post(up)
            }
        }
        buttons.removeAll()
        mutedMiddle = false
        switchRemainder = 0
        volumeRemainder = 0
    }

    private func handle(_ kind: CGEventType, _ event: CGEvent) -> Unmanaged<CGEvent>? {
        let passthrough = Unmanaged.passUnretained(event)
        if kind == .tapDisabledByTimeout || kind == .tapDisabledByUserInput {
            cancel()
            if let tap { CGEvent.tapEnable(tap: tap, enable: true) }
            return passthrough
        }
        guard event.getIntegerValueField(.eventSourceUserData) != Self.marker else { return passthrough }
        guard enabled() else {
            if !buttons.isEmpty || commandHeld || mutedMiddle { cancel() }
            return passthrough
        }

        switch kind {
        case .rightMouseDown, .otherMouseDown:
            let button = kind == .rightMouseDown ? 1 : number(of: event)
            if button == 2, var back = buttons[3], !back.dragging {
                back.used = true
                buttons[3] = back
                mutedMiddle = true
                mediaKey(7)
                return nil
            }
            guard [1, 3, 4].contains(button), let down = event.copy() else { return passthrough }
            buttons[button] = Held(down: down)
            if button == 1 { switchRemainder = 0 }
            if button == 3 { volumeRemainder = 0 }
            return nil
        case .rightMouseUp, .otherMouseUp:
            let button = kind == .rightMouseUp ? 1 : number(of: event)
            if button == 2 && mutedMiddle {
                mutedMiddle = false
                return nil
            }
            guard let held = buttons.removeValue(forKey: button) else { return passthrough }
            if button == 1 { finishSwitch() }
            if !held.used {
                if !held.dragging { post(held.down) }
                post(event)
            }
            return nil
        case .mouseMoved, .rightMouseDragged, .otherMouseDragged:
            for button in Array(buttons.keys) {
                guard var held = buttons[button], !held.used, !held.dragging else { continue }
                let delta = max(abs(event.location.x - held.down.location.x), abs(event.location.y - held.down.location.y))
                if delta >= 5 {
                    held.dragging = true
                    buttons[button] = held
                    post(held.down)
                }
            }
        case .scrollWheel:
            let points = event.getIntegerValueField(.scrollWheelEventPointDeltaAxis1)
            let lines = event.getIntegerValueField(.scrollWheelEventDeltaAxis1)
            let horizontal = event.getIntegerValueField(.scrollWheelEventPointDeltaAxis2)
            guard abs(points) > abs(horizontal) || (horizontal == 0 && lines != 0) else { return passthrough }
            let precise = event.getIntegerValueField(.scrollWheelEventIsContinuous) != 0
            let stepPoints = precise ? points : 0
            if use(1) {
                let steps = Self.steps(lines: lines, points: stepPoints, remainder: &switchRemainder)
                if steps != 0 { switchApps(steps) }
            } else if use(3) {
                let steps = Self.steps(lines: lines, points: stepPoints, remainder: &volumeRemainder)
                for _ in 0..<abs(steps) { mediaKey(steps > 0 ? 0 : 1) }
            } else if use(4) {
                event.flags.insert(.maskControl)
                post(event)
            } else {
                return passthrough
            }
            return nil
        default:
            break
        }
        return passthrough
    }

    private func use(_ button: Int) -> Bool {
        guard var held = buttons[button], !held.dragging else { return false }
        held.used = true
        buttons[button] = held
        return true
    }

    private func number(of event: CGEvent) -> Int {
        Int(event.getIntegerValueField(.mouseEventButtonNumber))
    }

    private static func steps(lines: Int64, points: Int64, remainder: inout Int64) -> Int {
        // Preserve the smaller vertical deltas of high-resolution scroll reports.
        let delta = points == 0 ? lines * 20 : points
        if remainder.signum() != delta.signum() { remainder = 0 }
        let total = remainder + delta
        remainder = total % 20
        return Int(max(-4, min(4, total / 20)))
    }

    private func switchApps(_ steps: Int) {
        if !commandHeld && !CGEventSource.flagsState(.combinedSessionState).contains(.maskCommand) {
            key(0x37, down: true, flags: .maskCommand)
            commandHeld = true
        }
        let flags: CGEventFlags = steps < 0 ? [.maskCommand, .maskShift] : .maskCommand
        for _ in 0..<abs(steps) {
            key(0x30, down: true, flags: flags)
            key(0x30, down: false, flags: flags)
        }
    }

    private func finishSwitch() {
        guard commandHeld else { return }
        commandHeld = false
        key(0x37, down: false, flags: [])
    }

    private func key(_ code: CGKeyCode, down: Bool, flags: CGEventFlags) {
        guard let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down) else { return }
        event.flags = flags
        post(event)
    }

    private func mediaKey(_ code: Int) {
        // NX_SUBTYPE_AUX_CONTROL_BUTTON uses the high word for the device key code.
        for transition in [0xA00, 0xB00] {
            if let event = NSEvent.otherEvent(with: .systemDefined, location: .zero, modifierFlags: [],
                                              timestamp: 0, windowNumber: 0, context: nil,
                                              subtype: 8, data1: (code << 16) | transition, data2: -1)?.cgEvent {
                post(event)
            }
        }
    }

    private func post(_ event: CGEvent) {
        event.setIntegerValueField(.eventSourceUserData, value: Self.marker)
        event.post(tap: .cghidEventTap)
    }
}

struct MacVolumeChord {
    private var start: CGPoint?
    private var usedBack = false
    private var usedMiddle = false
    private var remainder: CGFloat = 0

    mutating func handle(_ event: NSEvent) -> Bool {
        switch event.type {
        case .otherMouseDown where event.buttonNumber == 3:
            start = event.cgEvent?.location ?? event.locationInWindow
            usedBack = false
            remainder = 0
        case .otherMouseDragged where event.buttonNumber == 3:
            if let start, !usedBack {
                let point = event.cgEvent?.location ?? event.locationInWindow
                if max(abs(point.x - start.x), abs(point.y - start.y)) >= 5 { self.start = nil }
            }
        case .otherMouseUp where event.buttonNumber == 3:
            let used = usedBack
            start = nil
            usedBack = false
            return used
        case .otherMouseDown where event.buttonNumber == 2 && start != nil:
            usedBack = true
            usedMiddle = true
            OutputVolume.toggleMute()
            return true
        case .otherMouseUp where event.buttonNumber == 2 && usedMiddle:
            usedMiddle = false
            return true
        case .scrollWheel where start != nil:
            let vertical = event.scrollingDeltaY
            guard event.momentumPhase.isEmpty, abs(vertical) > abs(event.scrollingDeltaX) else { return false }
            let delta = event.isDirectionInvertedFromDevice ? -vertical : vertical
            let units = event.hasPreciseScrollingDeltas ? delta / 12 : delta
            if units.sign != remainder.sign { remainder = 0 }
            remainder += units
            let steps = Int(max(-4, min(4, remainder)))
            remainder.formTruncatingRemainder(dividingBy: 1)
            usedBack = true
            if steps != 0 { OutputVolume.adjust(steps: steps) }
            return true
        default:
            break
        }
        return false
    }
}

private enum OutputVolume {
    static func adjust(steps: Int) {
        update(kAudioHardwareServiceDeviceProperty_VirtualMainVolume, value: Float32(0)) {
            max(0, min(1, $0 + Float32(steps) / 16))
        }
    }

    static func toggleMute() {
        update(kAudioDevicePropertyMute, value: UInt32(0)) { $0 == 0 ? 1 : 0 }
    }

    private static func update<T>(_ selector: AudioObjectPropertySelector, value: T, transform: (T) -> T) {
        var device = AudioDeviceID(kAudioObjectUnknown)
        var output = AudioObjectPropertyAddress(mSelector: kAudioHardwarePropertyDefaultOutputDevice,
                                                mScope: kAudioObjectPropertyScopeGlobal,
                                                mElement: kAudioObjectPropertyElementMain)
        var deviceSize = UInt32(MemoryLayout.size(ofValue: device))
        guard AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &output, 0, nil, &deviceSize, &device) == noErr,
              device != kAudioObjectUnknown else { return }
        var address = AudioObjectPropertyAddress(mSelector: selector, mScope: kAudioDevicePropertyScopeOutput,
                                                 mElement: kAudioObjectPropertyElementMain)
        var current = value
        var size = UInt32(MemoryLayout.size(ofValue: current))
        let result = withUnsafeMutableBytes(of: &current) {
            AudioObjectGetPropertyData(device, &address, 0, nil, &size, $0.baseAddress!)
        }
        guard result == noErr else { return }
        var updated = transform(current)
        _ = withUnsafeBytes(of: &updated) {
            AudioObjectSetPropertyData(device, &address, 0, nil, size, $0.baseAddress!)
        }
    }
}

@MainActor
final class ModeWatcher {
    var status: (String, Bool) -> Void = { _, _ in }
    private var enabled = false
    private var child: Process?
    private var input: Pipe?
    private var output: Pipe?
    private var generation: UUID?
    private var buffer = Data()

    func setEnabled(_ enabled: Bool) {
        self.enabled = enabled
        if enabled {
            if child == nil { start() }
        } else {
            if let input { try? input.fileHandleForWriting.close() }
            input = nil
            status("Cambio canale MagSpeed in pausa.", false)
        }
    }

    private func start() {
        guard let executable = Bundle.main.url(forAuxiliaryExecutable: "mx-control-cli") else {
            status("Componente HID++ del bundle non disponibile.", false)
            return
        }
        let process = Process()
        let input = Pipe()
        let output = Pipe()
        let id = UUID()
        self.generation = id
        buffer.removeAll()
        process.executableURL = executable
        process.arguments = ["mode-listen", "2"]
        process.standardInput = input
        process.standardOutput = output
        process.standardError = output
        output.fileHandleForReading.readabilityHandler = { [weak self] handle in
            let data = handle.availableData
            if data.isEmpty { handle.readabilityHandler = nil }
            DispatchQueue.main.async { [weak self] in self?.receive(data, generation: id) }
        }
        process.terminationHandler = { [weak self] _ in
            DispatchQueue.main.async { [weak self] in self?.terminated(generation: id) }
        }
        do {
            try process.run()
            child = process
            self.input = input
            self.output = output
        } catch {
            output.fileHandleForReading.readabilityHandler = nil
            generation = nil
            status(error.localizedDescription, false)
        }
    }

    private func receive(_ data: Data, generation: UUID) {
        guard enabled, self.generation == generation else { return }
        buffer.append(data)
        while let end = buffer.firstIndex(of: 10) {
            let line = String(decoding: buffer[..<end], as: UTF8.self)
            buffer.removeSubrange(...end)
            status(line, line.hasPrefix("MagSpeed ·"))
        }
    }

    private func terminated(generation: UUID) {
        guard self.generation == generation else { return }
        self.generation = nil
        self.output?.fileHandleForReading.readabilityHandler = nil
        input = nil
        output = nil
        child = nil
        guard enabled else { return }
        status("Riconnessione HID++ del mouse…", false)
        DispatchQueue.main.asyncAfter(deadline: .now() + 2) { [weak self] in
            guard let self, self.enabled, self.child == nil else { return }
            self.start()
        }
    }
}
