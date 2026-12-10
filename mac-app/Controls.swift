import AppKit
import Combine
import IOKit.hid

enum Modifier: String, Codable, CaseIterable, Identifiable {
    case none, option, shift, control, command

    var id: String { rawValue }
    var title: String {
        switch self {
        case .none: return "Nessuno"
        case .option: return "⌥ Opzione"
        case .shift: return "⇧ Maiuscole"
        case .control: return "⌃ Ctrl"
        case .command: return "⌘ Comando"
        }
    }

    var flag: NSEvent.ModifierFlags {
        switch self {
        case .none: return []
        case .option: return .option
        case .shift: return .shift
        case .control: return .control
        case .command: return .command
        }
    }
}

enum ActionKind: String, Codable, CaseIterable, Identifiable {
    case missionControl, appExpose, showDesktop, launchpad, previousApp
    case spaceLeft, spaceRight, displayLeft, displayRight
    case finder, screenshot, previousTab, nextTab
    case downloads, desktop, application, folder, website, shortcut, wait

    var id: String { rawValue }
    var title: String {
        switch self {
        case .missionControl: return "Mission Control"
        case .appExpose: return "Finestre dell’app (Exposé)"
        case .showDesktop: return "Mostra Scrivania"
        case .launchpad: return "Launchpad"
        case .previousApp: return "App precedente"
        case .spaceLeft: return "Spazio a sinistra"
        case .spaceRight: return "Spazio a destra"
        case .displayLeft: return "Puntatore sul monitor a sinistra"
        case .displayRight: return "Puntatore sul monitor a destra"
        case .finder: return "Apri Finder"
        case .screenshot: return "Apri Istantanea schermo"
        case .previousTab: return "Scheda precedente"
        case .nextTab: return "Scheda successiva"
        case .downloads: return "Apri Download"
        case .desktop: return "Apri Scrivania"
        case .application: return "Apri un’app"
        case .folder: return "Apri una cartella"
        case .website: return "Apri un sito"
        case .shortcut: return "Esegui un comando rapido"
        case .wait: return "Attendi"
        }
    }
}

enum TabBrowser: String, CaseIterable {
    case safari = "com.apple.Safari"
    case chrome = "com.google.Chrome"
    case edge = "com.microsoft.edgemac"

    var title: String {
        switch self {
        case .safari: return "Safari"
        case .chrome: return "Google Chrome"
        case .edge: return "Microsoft Edge"
        }
    }

    func tabScript(offset: Int) -> String {
        let current = self == .safari ? "index of current tab" : "active tab index"
        let select = self == .safari ? "set current tab to tab targetIndex" : "set active tab index to targetIndex"
        return """
        tell application id "\(rawValue)"
            if not (exists front window) then return
            tell front window
                set tabCount to count of tabs
                if tabCount < 2 then return
                set currentIndex to \(current)
                set targetIndex to (currentIndex + \(offset) + tabCount - 1) mod tabCount + 1
                \(select)
            end tell
        end tell
        """
    }
}

enum Activation: String, CaseIterable, Identifiable {
    case tap, hold, up, down, left, right

    static let holdDuration: TimeInterval = 0.45
    static let gestureDistance = 36.0
    var id: String { rawValue }

    var title: String {
        switch self {
        case .tap: return "Clic breve"
        case .hold: return "Pressione lunga"
        case .up: return "↑ Su"
        case .down: return "↓ Giù"
        case .left: return "← Sinistra"
        case .right: return "→ Destra"
        }
    }

    var hint: String {
        switch self {
        case .tap: return "Premi e rilascia senza spostare il mouse."
        case .hold: return "Tieni premuto per almeno 0,45 s, poi rilascia."
        case .up, .down, .left, .right:
            return "Tieni premuto, muovi il mouse nella direzione scelta e rilascia."
        }
    }
}

enum PhysicalControl: String, Codable, CaseIterable, Identifiable {
    case back, forward, middle, thumb, thumbWheel, mode

    var id: String { rawValue }
    var title: String {
        switch self {
        case .back: return "Laterale Indietro"
        case .forward: return "Laterale Avanti"
        case .middle: return "Clic della rotella"
        case .thumb: return "Tasto sotto il pollice"
        case .thumbWheel: return "Rotellina del pollice"
        case .mode: return "Tasto sopra la rotella"
        }
    }
}

struct MacroStep: Codable, Identifiable {
    var id = UUID()
    var kind: ActionKind
    var argument = ""
    var delay = 0.3
}

struct MouseBinding: Codable, Identifiable {
    var id = UUID()
    var name: String
    var button: Int?
    var modifier: Modifier = .option
    var appID: String?
    var appName: String?
    var steps: [MacroStep]
    var extraSteps: [String: [MacroStep]]?
    var physical: PhysicalControl?
    var wheelWithoutClick: Bool?
    var reverseWheel: Bool?
    var wheelAtWindowTop: Bool?
    var fallbackToGlobal: Bool?

    func actions(for activation: Activation) -> [MacroStep] {
        activation == .tap ? steps : extraSteps?[activation.rawValue] ?? []
    }

    mutating func setActions(_ actions: [MacroStep], for activation: Activation) {
        if activation == .tap {
            steps = actions
        } else {
            var extra = extraSteps ?? [:]
            extra[activation.rawValue] = actions.isEmpty ? nil : actions
            extraSteps = extra
        }
    }

    func sharesInput(with other: MouseBinding) -> Bool {
        guard appID == other.appID, modifier == other.modifier else { return false }
        if let button, let otherButton = other.button { return button == otherButton }
        if let physical, let otherPhysical = other.physical { return physical == otherPhysical }
        return false
    }

    static func buttonName(_ button: Int) -> String {
        switch button {
        case 2: return "Clic rotella"
        case 3: return "Laterale Indietro"
        case 4: return "Laterale Avanti"
        default: return "Tasto \(button + 1)"
        }
    }

    static var presets: [MouseBinding] {
        let thumbGestures: [String: [MacroStep]] = [
            Activation.hold.rawValue: [MacroStep(kind: .showDesktop)],
            Activation.up.rawValue: [MacroStep(kind: .missionControl)],
            Activation.down.rawValue: [MacroStep(kind: .appExpose)],
            Activation.left.rawValue: [MacroStep(kind: .spaceLeft)],
            Activation.right.rawValue: [MacroStep(kind: .spaceRight)]
        ]
        let displayGestures: [String: [MacroStep]] = [
            Activation.left.rawValue: [MacroStep(kind: .displayLeft)],
            Activation.right.rawValue: [MacroStep(kind: .displayRight)]
        ]
        var middleGestures = displayGestures
        middleGestures[Activation.up.rawValue] = [MacroStep(kind: .missionControl)]
        middleGestures[Activation.down.rawValue] = [MacroStep(kind: .appExpose)]
        let mouse = [
            MouseBinding(name: PhysicalControl.back.title, button: 3, modifier: .none,
                         steps: [], extraSteps: [Activation.hold.rawValue: [MacroStep(kind: .finder)]],
                         physical: .back),
            MouseBinding(name: PhysicalControl.forward.title, button: 4, modifier: .none,
                         steps: [], extraSteps: [Activation.hold.rawValue: [MacroStep(kind: .screenshot)]],
                         physical: .forward),
            MouseBinding(name: PhysicalControl.middle.title, button: 2, modifier: .none, steps: [],
                         extraSteps: middleGestures, physical: .middle),
            MouseBinding(name: PhysicalControl.thumb.title, button: nil, modifier: .none,
                         steps: [MacroStep(kind: .missionControl)], extraSteps: thumbGestures, physical: .thumb),
            MouseBinding(name: PhysicalControl.thumbWheel.title, button: nil, modifier: .none, steps: [],
                         extraSteps: displayGestures, physical: .thumbWheel, reverseWheel: true),
            MouseBinding(name: PhysicalControl.mode.title, button: nil, modifier: .none, steps: [], physical: .mode)
        ]
        return mouse + TabBrowser.allCases.map(browserWheel)
    }

    static func browserWheel(_ browser: TabBrowser) -> MouseBinding {
        MouseBinding(name: PhysicalControl.thumbWheel.title, button: nil, modifier: .none,
                     appID: browser.rawValue, appName: browser.title, steps: [], extraSteps: [
                        Activation.left.rawValue: [MacroStep(kind: .previousTab)],
                        Activation.right.rawValue: [MacroStep(kind: .nextTab)]
                     ], physical: .thumbWheel, wheelWithoutClick: true, reverseWheel: true)
    }

    var isBrowserTabPreset: Bool {
        guard steps.isEmpty, extraSteps?.count == 2, actions(for: .left).map(\.kind) == [.previousTab],
              actions(for: .right).map(\.kind) == [.nextTab] else { return false }
        if physical == .middle {
            return name == "Cambia scheda" && button == 2 && modifier == .none && fallbackToGlobal == true
        }
        return physical == .thumbWheel && name == PhysicalControl.thumbWheel.title && button == nil &&
            wheelWithoutClick == true && (modifier == .none || modifier == .option)
    }
}

struct ButtonPress {
    let bindingID: UUID
    let timestamp: TimeInterval
    let origin: CGPoint
    var fallbackBindingID: UUID?
    var moved = false

    mutating func observe(_ position: CGPoint) {
        if direction(at: position) != nil { moved = true }
    }

    func activation(at position: CGPoint, timestamp now: TimeInterval) -> Activation? {
        if let direction = direction(at: position) { return direction }
        if moved { return nil }
        let duration = now - timestamp
        guard duration >= 0 else { return nil }
        return duration >= Activation.holdDuration ? .hold : .tap
    }

    private func direction(at position: CGPoint) -> Activation? {
        let x = position.x - origin.x
        let y = position.y - origin.y
        guard max(abs(x), abs(y)) >= Activation.gestureDistance else { return nil }
        if abs(x) > abs(y) { return x < 0 ? .left : .right }
        return y < 0 ? .up : .down
    }
}

private struct ButtonEvent {
    let type: NSEvent.EventType
    let button: Int
    let modifiers: NSEvent.ModifierFlags
    let timestamp: TimeInterval
    let position: CGPoint

    init(_ event: NSEvent) {
        type = event.type
        button = event.buttonNumber
        modifiers = event.modifierFlags
        timestamp = event.timestamp
        position = event.cgEvent?.location ?? CGPoint(x: NSEvent.mouseLocation.x, y: -NSEvent.mouseLocation.y)
    }
}

struct HorizontalWheelTurn {
    private var lastTimestamp: TimeInterval?
    private var distance: CGFloat = 0
    private var used = false

    mutating func record(_ delta: CGFloat, timestamp: TimeInterval, precise: Bool) -> Activation? {
        if lastTimestamp.map({ timestamp - $0 > 0.24 || timestamp < $0 }) ?? true {
            distance = 0
            used = false
        }
        lastTimestamp = timestamp
        guard !used else { return nil }
        distance = distance.sign == delta.sign ? distance + delta : delta
        guard abs(distance) >= (precise ? 12 : 1) else { return nil }
        used = true
        return distance > 0 ? .left : .right
    }
}

private struct WheelEvent {
    let delta: CGFloat
    let timestamp: TimeInterval
    let precise: Bool
    let unphased: Bool
    let modifiers: NSEvent.ModifierFlags

    init?(_ event: NSEvent) {
        guard event.momentumPhase.isEmpty, abs(event.scrollingDeltaX) > abs(event.scrollingDeltaY) else { return nil }
        delta = event.isDirectionInvertedFromDevice ? -event.scrollingDeltaX : event.scrollingDeltaX
        timestamp = event.timestamp
        precise = event.hasPreciseScrollingDeltas
        unphased = event.phase.isEmpty
        modifiers = event.modifierFlags
    }
}

struct WheelWindowHeader {
    struct Window {
        let owner: pid_t
        let bounds: CGRect
    }

    static func contains(_ point: CGPoint, owner: pid_t) -> Bool {
        var displayID: CGDirectDisplayID = 0
        var displayCount: UInt32 = 0
        guard CGGetDisplaysWithPoint(point, 1, &displayID, &displayCount) == .success, displayCount == 1,
              let info = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
                as? [[String: Any]] else { return false }
        let windows: [Window] = info.compactMap { window in
            guard window[kCGWindowLayer as String] as? Int == 0,
                  (window[kCGWindowAlpha as String] as? Double ?? 1) > 0,
                  let pid = window[kCGWindowOwnerPID as String] as? Int32,
                  let bounds = window[kCGWindowBounds as String] as? NSDictionary,
                  let frame = CGRect(dictionaryRepresentation: bounds) else { return nil }
            return Window(owner: pid, bounds: frame)
        }
        return contains(point, owner: owner, display: CGDisplayBounds(displayID), windows: windows)
    }

    static func contains(_ point: CGPoint, owner: pid_t, display: CGRect, windows: [Window]) -> Bool {
        guard let hit = windows.first(where: { $0.bounds.contains(point) }), hit.owner == owner else { return false }
        let appWindows = windows.filter { $0.owner == owner }
        guard let front = appWindows.first(where: { $0.bounds.height >= 120 }),
              front.bounds.intersects(display) else { return false }

        func spansDisplay(_ frame: CGRect) -> Bool {
            abs(frame.minX - display.minX) <= 2 && abs(frame.maxX - display.maxX) <= 2
        }

        // Full-screen Chromium can move its controls down when the menu bar appears.
        let controls = appWindows.first { window in
            spansDisplay(window.bounds) && window.bounds.minY - display.minY >= -2
                && window.bounds.minY - display.minY <= 36 && (24...180).contains(window.bounds.height)
        }
        let page = appWindows.first { window in
            spansDisplay(window.bounds) && abs(window.bounds.maxY - display.maxY) <= 2
                && window.bounds.height >= display.height * 0.75
                && (controls != nil || abs(window.bounds.minY - display.minY) <= 2)
        }
        if let page {
            guard let controls, spansDisplay(hit.bounds) else { return false }
            if page.bounds.minY <= display.minY + 2 {
                return hit.bounds == controls.bounds && hit.bounds.height <= 64
            }
            return point.y >= controls.bounds.minY && point.y < page.bounds.minY
        }

        return front.bounds == hit.bounds && point.y - front.bounds.minY < 36
    }
}

struct UserSettings: Codable {
    static let currentPresetRevision = 9

    var enabled = true
    var bindings = MouseBinding.presets
    var presetRevision: Int? = UserSettings.currentPresetRevision
    var mouseChords: Bool? = true
    var modeSwitch: Bool? = true
    var launchAtLogin: Bool? = true

    mutating func addPresets() {
        for preset in MouseBinding.presets { addPreset(preset) }
        presetRevision = Self.currentPresetRevision
    }

    mutating func upgradePresets() {
        let revision = presetRevision ?? 0
        if revision < 3 {
            for index in bindings.indices where bindings[index].physical == .middle || bindings[index].physical == .thumb {
                for (direction, old, updated) in [
                    (Activation.left, ActionKind.previousApp, ActionKind.spaceLeft),
                    (.right, .launchpad, .spaceRight)
                ] {
                    let actions = bindings[index].actions(for: direction)
                    if actions.count == 1 && actions[0].kind == old {
                        bindings[index].setActions([MacroStep(kind: updated)], for: direction)
                    }
                }
            }
            for preset in MouseBinding.presets where preset.appID == nil { addPreset(preset) }
        }
        if revision < 4 {
            for (physical, short, long, updated) in [
                (PhysicalControl.back, ActionKind.previousApp, ActionKind.missionControl, ActionKind.finder),
                (.forward, .downloads, .appExpose, .screenshot)
            ] {
                let expectedButton = physical == .back ? 3 : 4
                guard let index = bindings.firstIndex(where: {
                    $0.physical == physical && $0.button == expectedButton && $0.appID == nil && $0.modifier == .none
                }) else { continue }
                let tap = bindings[index].actions(for: .tap)
                let hold = bindings[index].actions(for: .hold)
                if tap.count == 1 && tap[0].kind == short { bindings[index].setActions([], for: .tap) }
                if hold.count == 1 && hold[0].kind == long {
                    bindings[index].setActions([MacroStep(kind: updated)], for: .hold)
                }
            }
        }
        if revision < 8 {
            for browser in TabBrowser.allCases {
                let preset = MouseBinding.browserWheel(browser)
                guard !bindings.contains(where: {
                    $0.appID == browser.rawValue && $0.physical == .thumbWheel && !$0.isBrowserTabPreset
                }) else { continue }
                if let index = bindings.firstIndex(where: { $0.appID == browser.rawValue && $0.isBrowserTabPreset }) {
                    var replacement = preset
                    replacement.id = bindings[index].id
                    if let reverse = bindings[index].reverseWheel { replacement.reverseWheel = reverse }
                    bindings[index] = replacement
                } else if revision < 4 {
                    addPreset(preset)
                }
            }
            for index in bindings.indices {
                let wheel = bindings[index]
                if wheel.physical == .thumbWheel && wheel.appID == nil && wheel.wheelWithoutClick != true &&
                    wheel.reverseWheel == nil && wheel.actions(for: .left).map(\.kind) == [.spaceLeft] &&
                    wheel.actions(for: .right).map(\.kind) == [.spaceRight] {
                    bindings[index].reverseWheel = true
                }
            }
        }
        if revision < 9 {
            for index in bindings.indices {
                let binding = bindings[index]
                guard binding.appID == nil, binding.modifier == .none else { continue }
                let middle = binding.physical == .middle && binding.button == 2
                let heldWheel = binding.physical == .thumbWheel && binding.wheelWithoutClick != true
                guard middle || heldWheel else { continue }

                if middle && binding.actions(for: .hold).map(\.kind) == [.showDesktop] {
                    bindings[index].setActions([], for: .hold)
                }
                if binding.actions(for: .left).map(\.kind) == [.spaceLeft] {
                    bindings[index].setActions([MacroStep(kind: .displayLeft)], for: .left)
                }
                if binding.actions(for: .right).map(\.kind) == [.spaceRight] {
                    bindings[index].setActions([MacroStep(kind: .displayRight)], for: .right)
                }
            }
        }
        presetRevision = Self.currentPresetRevision
    }

    @discardableResult
    mutating func addPreset(_ preset: MouseBinding) -> UUID {
        if let index = bindings.firstIndex(where: { $0.sharesInput(with: preset) }) {
            if bindings[index].physical == nil { bindings[index].physical = preset.physical }
            return bindings[index].id
        }
        bindings.append(preset)
        return preset.id
    }
}

struct ControlError: LocalizedError {
    var message: String
    var errorDescription: String? { message }
}

enum NativeTools {
    static func invoke(_ url: URL, _ arguments: [String]) async throws -> String {
        try await Task.detached(priority: .userInitiated) {
            let process = Process()
            let output = Pipe()
            process.executableURL = url
            process.arguments = arguments
            process.standardOutput = output
            process.standardError = output
            try process.run()
            let data = output.fileHandleForReading.readDataToEndOfFile()
            process.waitUntilExit()
            let text = String(decoding: data, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
            guard process.terminationStatus == 0 else {
                throw ControlError(message: text.isEmpty ? "Comando terminato con codice \(process.terminationStatus)." : text)
            }
            return text
        }.value
    }

    static func cli(_ arguments: [String]) async throws -> String {
        guard let url = Bundle.main.url(forAuxiliaryExecutable: "mx-control-cli") else {
            throw ControlError(message: "Il componente dei controlli macOS manca dall’app.")
        }
        return try await invoke(url, arguments)
    }
}

@MainActor
final class MouseControls: ObservableObject {
    let flow = FlowController()
    @Published var settings: UserSettings {
        didSet {
            if settings.enabled != oldValue.enabled { resetInput() }
            if settings.enabled != oldValue.enabled ||
                settings.modeSwitch != oldValue.modeSwitch || settings.mouseChords != oldValue.mouseChords {
                volumeChord = MacVolumeChord()
                updateInputServices(remote: flow.remote)
            }
            save()
        }
    }
    @Published var selection: UUID?
    @Published var learning: UUID? {
        didSet {
            resetInput()
            timeout?.cancel()
            timeout = nil
            if learning != nil {
                timeout = Task { [weak self] in
                    do { try await Task.sleep(nanoseconds: 12_000_000_000) }
                    catch { return }
                    self?.learning = nil
                    self?.report("Nessun tasto rilevato. Prova con la rotella centrale o un tasto laterale.", error: true)
                }
            }
        }
    }
    @Published var connected = false
    @Published private(set) var chordMonitorReady = false
    @Published private(set) var modeStatus = "Ricerca HID++ del mouse…"
    @Published private(set) var launchAtLoginStatus = ""
    private var modeDeviceConnected = false
    @Published var listening = false
    @Published var lastButton: String?
    @Published var lastWheel: Activation?
    @Published var message = ""
    @Published var error = false
    @Published var running = false
    @Published var shortcutNames: [String] = []
    @Published var loadingShortcuts = false
    @Published var pointer: Double?
    @Published var scroll: Double?
    @Published var adjusting = false
    var onStateChange: (() -> Void)?

    private let defaults: UserDefaults
    private let manageLoginAgent: Bool
    private let storageKey = "MXControl.macSettings.v1"
    private let manager = IOHIDManagerCreate(kCFAllocatorDefault, IOOptionBits(0))
    private var globalMonitor: Any?
    private var localMonitor: Any?
    private var activationObserver: NSObjectProtocol?
    private var timeout: Task<Void, Never>?
    private var currentApp: NSRunningApplication?
    private var previousApp: NSRunningApplication?
    private var presses: [Int: ButtonPress] = [:]
    private var middleHeld = false
    private var middleUsedByWheel = false
    private var wheelTurn = HorizontalWheelTurn()
    private var wheelBindingID: UUID?
    private let spaces = SpaceNavigator()
    private let chordMonitor = MacChords()
    private var volumeChord = MacVolumeChord()
    private let modeWatcher = ModeWatcher()
    private var flowSubscription: AnyCancellable?
    private var inputServicesStarted = false

    init(defaults: UserDefaults = .standard, monitor: Bool = true) {
        self.defaults = defaults
        self.manageLoginAgent = monitor
        let saved = defaults.data(forKey: storageKey)
            .flatMap { try? JSONDecoder().decode(UserSettings.self, from: $0) }
        var initial = saved ?? UserSettings()
        if (initial.presetRevision ?? 0) < UserSettings.currentPresetRevision {
            initial.upgradePresets()
            if let data = try? JSONEncoder().encode(initial) { defaults.set(data, forKey: storageKey) }
        }
        settings = initial
        selection = initial.bindings.first(where: { $0.physical == .back })?.id ?? initial.bindings.first?.id
        IOHIDManagerSetDeviceMatching(manager, ["VendorID": 0x046d, "ProductID": 0xb034] as CFDictionary)
        refreshConnection()
        guard monitor else { return }
        syncLaunchAtLoginOnStartup()
        inputServicesStarted = true
        chordMonitor.enabled = { [weak self] in
            guard let self else { return false }
            return self.settings.enabled && self.settings.mouseChords != false &&
                (self.connected || self.modeDeviceConnected) && !self.flow.remote && self.learning == nil
        }
        modeWatcher.status = { [weak self] status, connected in
            guard let self else { return }
            self.modeStatus = status
            if self.modeDeviceConnected != connected {
                self.modeDeviceConnected = connected
                self.refreshConnection()
                if !connected { self.chordMonitor.cancel() }
            }
        }
        flowSubscription = flow.$remote.dropFirst().sink { [weak self] remote in
            self?.resetInput()
            self?.updateInputServices(remote: remote)
        }
        updateInputServices(remote: flow.remote)
        trackApps()
        let mask: NSEvent.EventTypeMask = [.otherMouseDown, .otherMouseDragged, .otherMouseUp, .scrollWheel]
        // AppKit invokes both monitor callbacks on the main thread.
        globalMonitor = NSEvent.addGlobalMonitorForEvents(matching: mask) { [weak self] event in
            self?.receiveEvent(event)
        }
        localMonitor = NSEvent.addLocalMonitorForEvents(matching: mask) { [weak self] event in
            self?.receiveEvent(event)
            return event
        }
        listening = globalMonitor != nil
        if !listening { report("Il monitor dei tasti del mouse non è disponibile.", error: true) }
    }

    func stop() {
        inputServicesStarted = false
        flowSubscription = nil
        chordMonitor.stop()
        modeWatcher.setEnabled(false)
        flow.stop()
        if let globalMonitor { NSEvent.removeMonitor(globalMonitor) }
        if let localMonitor { NSEvent.removeMonitor(localMonitor) }
        if let activationObserver { NSWorkspace.shared.notificationCenter.removeObserver(activationObserver) }
        globalMonitor = nil
        localMonitor = nil
        activationObserver = nil
        listening = false
    }

    func refreshInputServices() {
        refreshConnection()
        updateInputServices(remote: flow.remote)
    }

    func setLaunchAtLogin(_ enabled: Bool) {
        if manageLoginAgent {
            do {
                try LoginAgent.sync(enabled: enabled)
                launchAtLoginStatus = ""
            } catch {
                launchAtLoginStatus = error.localizedDescription
                report(error.localizedDescription, error: true)
                onStateChange?()
                return
            }
        }
        settings.launchAtLogin = enabled
    }

    private func syncLaunchAtLoginOnStartup() {
        let enabled = settings.launchAtLogin != false
        do {
            try LoginAgent.sync(enabled: enabled)
            launchAtLoginStatus = ""
        } catch {
            launchAtLoginStatus = error.localizedDescription
        }
    }

    private func updateInputServices(remote: Bool) {
        guard inputServicesStarted else { return }
        let chordsActive = settings.enabled && settings.mouseChords != false && !remote
        if chordsActive {
            chordMonitorReady = chordMonitor.start()
        } else {
            chordMonitor.stop()
            chordMonitorReady = false
        }
        modeWatcher.setEnabled(settings.enabled && settings.modeSwitch != false && !remote)
    }

    func refreshConnection() {
        let detected = modeDeviceConnected || (IOHIDManagerCopyDevices(manager).map { CFSetGetCount($0) > 0 } ?? false)
        if connected != detected { connected = detected }
    }

    func addBinding() {
        let binding = MouseBinding(name: "Nuova macro", button: nil, steps: [MacroStep(kind: .missionControl)])
        settings.bindings.append(binding)
        selection = binding.id
        learning = nil
    }

    func removeBinding(_ id: UUID) {
        settings.bindings.removeAll { $0.id == id }
        if learning == id { learning = nil }
        if selection == id { selection = settings.bindings.first?.id }
    }

    func restorePresets() {
        settings.addPresets()
        selection = selection ?? settings.bindings.first?.id
        report("Profilo Mac aggiunto agli abbinamenti liberi.")
    }

    func select(_ physical: PhysicalControl) {
        if let existing = settings.bindings.first(where: { $0.physical == physical && $0.appID == nil }) {
            selection = existing.id
        } else if let preset = MouseBinding.presets.first(where: { $0.physical == physical }) {
            selection = settings.addPreset(preset)
        }
        learning = nil
    }

    func conflict(for binding: MouseBinding) -> Bool {
        guard binding.button != nil else { return false }
        return settings.bindings.contains { $0.id != binding.id && $0.sharesInput(with: binding) }
    }

    func report(_ text: String, error isError: Bool = false) {
        message = text
        error = isError
    }

    func fetchShortcuts() async {
        guard !loadingShortcuts else { return }
        loadingShortcuts = true
        defer { loadingShortcuts = false }
        do {
            let output = try await NativeTools.invoke(URL(fileURLWithPath: "/usr/bin/shortcuts"), ["list"])
            shortcutNames = output.split(whereSeparator: \.isNewline).map(String.init)
            if shortcutNames.isEmpty { report("Crea un comando nell’app Comandi Rapidi per usarlo qui.") }
        } catch {
            report(error.localizedDescription, error: true)
        }
    }

    func readMotion() async {
        guard !adjusting else { return }
        adjusting = true
        defer { adjusting = false }
        refreshConnection()
        guard connected else {
            pointer = nil
            scroll = nil
            return
        }
        do {
            pointer = try await motionValue("cursore")
            scroll = try await motionValue("scroll")
        } catch {
            report(error.localizedDescription, error: true)
        }
    }

    func setMotion(_ control: String, _ value: Double) async {
        guard !adjusting else { return }
        adjusting = true
        defer { adjusting = false }
        do {
            let applied = try await motionValue(control, value)
            if control == "cursore" { pointer = applied } else { scroll = applied }
            report("Velocità applicata all’MX Master 3S.")
        } catch {
            report(error.localizedDescription, error: true)
        }
    }

    func run(_ binding: MouseBinding, activation: Activation, testing: Bool = false, pointerOrigin: CGPoint? = nil) async {
        guard !running else { return }
        running = true
        defer { running = false }
        do {
            let steps = binding.actions(for: activation)
            guard !steps.isEmpty else { throw ControlError(message: "Aggiungi almeno un’azione.") }
            for step in steps { try validate(step) }
            var feedback: String?
            for (index, step) in steps.enumerated() {
                if let result = try await execute(step, appID: binding.appID, pointerOrigin: index == 0 ? pointerOrigin : nil) {
                    feedback = result
                }
            }
            let result = testing ? "Prova completata" : "Eseguito"
            report(feedback ?? "\(result) · \(binding.name) · \(activation.title)")
        } catch {
            report(error.localizedDescription, error: true)
        }
    }

    private func receiveEvent(_ event: NSEvent) {
        guard !flow.remote else { return }
        if !connected && event.type == .otherMouseDown && event.buttonNumber == 3 { refreshConnection() }
        if !chordMonitorReady, settings.enabled, settings.mouseChords != false, learning == nil,
           connected, volumeChord.handle(event) {
            if event.type != .scrollWheel { presses.removeValue(forKey: event.buttonNumber) }
            return
        }
        if event.type == .scrollWheel {
            guard let input = WheelEvent(event) else { return }
            receiveWheel(input)
        } else {
            if event.type == .otherMouseDragged && presses[event.buttonNumber] == nil { return }
            receive(ButtonEvent(event))
        }
    }

    private func resetInput() {
        chordMonitor.cancel()
        volumeChord = MacVolumeChord()
        presses.removeAll()
        middleHeld = false
        middleUsedByWheel = false
        wheelTurn = HorizontalWheelTurn()
        wheelBindingID = nil
    }

    private func receiveWheel(_ input: WheelEvent) {
        let flags = input.modifiers.intersection([.option, .shift, .control, .command])
        guard input.unphased || middleHeld || !flags.isEmpty else { return }
        if !connected { refreshConnection() }
        guard connected else { return }
        let application = NSWorkspace.shared.frontmostApplication
        let appID = application?.bundleIdentifier
        let wheels = settings.bindings.filter { $0.physical == .thumbWheel }
        let matching = wheels.filter { wheel in
            guard wheel.appID == nil || wheel.appID == appID,
                  (wheel.wheelWithoutClick == true) != middleHeld else { return false }
            if wheel.wheelWithoutClick == true {
                guard flags == wheel.modifier.flag, input.unphased || wheel.modifier != .none else { return false }
            } else {
                guard !middleUsedByWheel else { return false }
            }
            return !wheel.actions(for: wheelDirection(input.delta, binding: wheel)).isEmpty
        }
        let binding = matching.first(where: { $0.appID != nil }) ?? matching.first
        let direction = wheelDirection(input.delta, binding: binding ?? wheels.first(where: { $0.appID == nil }))
        if lastWheel != direction { lastWheel = direction }
        if binding == nil { wheelBindingID = nil }
        guard settings.enabled, learning == nil, let binding else { return }
        if middleHeld && middleUsedByWheel { return }
        if binding.wheelWithoutClick == true && binding.wheelAtWindowTop == true && binding.appID != nil {
            guard let point = CGEvent(source: nil)?.location, let application,
                  WheelWindowHeader.contains(point, owner: application.processIdentifier) else {
                wheelBindingID = nil
                return
            }
        }
        if wheelBindingID != binding.id {
            wheelBindingID = binding.id
            wheelTurn = HorizontalWheelTurn()
        }
        let delta = binding.reverseWheel == true ? -input.delta : input.delta
        guard let activation = wheelTurn.record(delta, timestamp: input.timestamp, precise: input.precise),
              !binding.actions(for: activation).isEmpty else { return }
        if middleHeld { middleUsedByWheel = true }
        dispatch(binding, activation)
    }

    private func wheelDirection(_ delta: CGFloat, binding: MouseBinding?) -> Activation {
        (delta > 0) != (binding?.reverseWheel == true) ? .left : .right
    }

    private func receive(_ input: ButtonEvent) {
        guard input.button >= 2 else { return }
        if input.type == .otherMouseDragged {
            presses[input.button]?.observe(input.position)
            return
        }
        refreshConnection()
        guard connected else {
            resetInput()
            return
        }
        if learning != nil {
            if input.type == .otherMouseUp { learn(input.button) }
            return
        }
        if input.button == 5 { recognizeThumb() }
        switch input.type {
        case .otherMouseDown:
            if input.button == 2 {
                middleHeld = true
                middleUsedByWheel = false
                wheelTurn = HorizontalWheelTurn()
            }
            beginPress(input)
        case .otherMouseUp:
            if input.button == 2 {
                middleHeld = false
                if middleUsedByWheel {
                    middleUsedByWheel = false
                    presses.removeValue(forKey: 2)
                    return
                }
            }
            endPress(input)
        default: break
        }
    }

    private func recognizeThumb() {
        guard let index = settings.bindings.firstIndex(where: { $0.physical == .thumb && $0.button == nil }) else { return }
        var binding = settings.bindings[index]
        binding.button = 5
        guard !conflict(for: binding) else { return }
        settings.bindings[index] = binding
        report("Tasto sotto il pollice rilevato come Tasto 6.")
    }

    private func learn(_ button: Int) {
        lastButton = MouseBinding.buttonName(button)
        guard let learning, let index = settings.bindings.firstIndex(where: { $0.id == learning }) else { return }
        var binding = settings.bindings[index]
        binding.button = button
        guard !conflict(for: binding) else {
            report("Il sistema usa lo stesso tasto per un’altra assegnazione. Scegli un modificatore o un’app diversa.", error: true)
            return
        }
        settings.bindings[index] = binding
        self.learning = nil
        report("Tasto riconosciuto · \(MouseBinding.buttonName(button))")
    }

    private func beginPress(_ input: ButtonEvent) {
        presses.removeValue(forKey: input.button)
        guard settings.enabled, !running else { return }
        let flags = input.modifiers.intersection([.option, .shift, .control, .command])
        let bundleID = NSWorkspace.shared.frontmostApplication?.bundleIdentifier
        let candidates = settings.bindings.filter { $0.button == input.button && $0.modifier.flag == flags }
        let specific = candidates.filter { $0.appID != nil && $0.appID == bundleID }
        let global = candidates.filter { $0.appID == nil }
        let matches = specific.isEmpty ? global : specific
        guard matches.count == 1, let binding = matches.first else { return }
        let fallback = binding.fallbackToGlobal == true && global.count == 1 ? global.first?.id : nil
        presses[input.button] = ButtonPress(bindingID: binding.id, timestamp: input.timestamp,
                                            origin: input.position, fallbackBindingID: fallback)
    }

    private func endPress(_ input: ButtonEvent) {
        lastButton = MouseBinding.buttonName(input.button)
        guard let press = presses.removeValue(forKey: input.button),
              let activation = press.activation(at: input.position, timestamp: input.timestamp),
              let binding = settings.bindings.first(where: { $0.id == press.bindingID && $0.button == input.button }) else { return }
        if !binding.actions(for: activation).isEmpty {
            dispatch(binding, activation, pointerOrigin: press.origin)
        } else if let id = press.fallbackBindingID,
                  let fallback = settings.bindings.first(where: { $0.id == id && $0.button == input.button }),
                  !fallback.actions(for: activation).isEmpty {
            dispatch(fallback, activation, pointerOrigin: press.origin)
        }
    }

    private func dispatch(_ binding: MouseBinding, _ activation: Activation, pointerOrigin: CGPoint? = nil) {
        Task {
            // Run after the current event monitor has returned the release to AppKit.
            guard self.settings.enabled, self.learning == nil else { return }
            await self.run(binding, activation: activation, pointerOrigin: pointerOrigin)
        }
    }

    private func trackApps() {
        remember(NSWorkspace.shared.frontmostApplication)
        activationObserver = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: .main
        ) { [weak self] notification in
            guard let self,
                  let application = notification.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication
            else { return }
            let pid = application.processIdentifier
            Task { @MainActor [weak self] in
                self?.remember(NSRunningApplication(processIdentifier: pid))
            }
        }
    }

    private func remember(_ application: NSRunningApplication?) {
        guard let application,
              application.processIdentifier != ProcessInfo.processInfo.processIdentifier,
              application.activationPolicy == .regular,
              application != currentApp else { return }
        previousApp = currentApp
        currentApp = application
    }

    private func validate(_ step: MacroStep) throws {
        switch step.kind {
        case .folder, .application:
            var directory: ObjCBool = false
            guard FileManager.default.fileExists(atPath: step.argument, isDirectory: &directory),
                  directory.boolValue else {
                throw ControlError(message: "Scegli una risorsa esistente per «\(step.kind.title)».")
            }
        case .website:
            guard let url = URL(string: step.argument),
                  ["https", "http"].contains(url.scheme?.lowercased() ?? ""),
                  let host = url.host, !host.isEmpty else {
                throw ControlError(message: "Inserisci un indirizzo completo che inizi con https:// o http://.")
            }
        case .shortcut:
            guard !step.argument.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
                  !step.argument.hasPrefix("-") else {
                throw ControlError(message: "Seleziona un comando rapido o scrivine il nome.")
            }
        case .wait:
            guard (0.1...10).contains(step.delay) else {
                throw ControlError(message: "L’attesa deve essere tra 0,1 e 10 secondi.")
            }
        default: break
        }
    }

    private func execute(_ step: MacroStep, appID: String?, pointerOrigin: CGPoint?) async throws -> String? {
        let home = FileManager.default.homeDirectoryForCurrentUser
        switch step.kind {
        case .missionControl:
            try open(URL(fileURLWithPath: "/System/Applications/Mission Control.app"))
        case .appExpose, .showDesktop:
            // The Monterey Mission Control launcher supports 1 for Desktop and 2 for App Exposé.
            let mode = step.kind == .showDesktop ? "1" : "2"
            _ = try await NativeTools.invoke(URL(fileURLWithPath: "/usr/bin/open"),
                ["-n", "-g", "/System/Applications/Mission Control.app", "--args", mode])
        case .launchpad:
            let paths = ["/System/Applications/Launchpad.app", "/System/Applications/Apps.app"]
            guard let path = paths.first(where: { FileManager.default.fileExists(atPath: $0) }) else {
                throw ControlError(message: "Il programma di avvio delle app non è disponibile.")
            }
            try open(URL(fileURLWithPath: path))
        case .previousApp:
            let front = NSWorkspace.shared.frontmostApplication
            let target = front?.processIdentifier == ProcessInfo.processInfo.processIdentifier ? currentApp : previousApp
            guard let target, !target.isTerminated, target.activate(options: [.activateIgnoringOtherApps]) else {
                throw ControlError(message: "Passa tra due app prima di usare questa azione.")
            }
        case .spaceLeft, .spaceRight:
            switch await spaces.move(step.kind == .spaceLeft ? .left : .right) {
            case .switched:
                break
            case .boundary:
                return step.kind == .spaceLeft ? "Sei già allo Spazio più a sinistra." : "Sei già allo Spazio più a destra."
            case .chooseInMissionControl:
                try open(URL(fileURLWithPath: "/System/Applications/Mission Control.app"))
                return step.kind == .spaceLeft ? "Scegli lo Spazio precedente nella barra in alto." : "Scegli lo Spazio successivo nella barra in alto."
            }
        case .displayLeft, .displayRight:
            let direction: DisplayNavigator.Direction = step.kind == .displayLeft ? .left : .right
            switch DisplayNavigator.move(direction, from: pointerOrigin) {
            case .moved:
                break
            case .noDisplayInDirection:
                return direction == .left ? "Nessun monitor a sinistra." : "Nessun monitor a destra."
            case .unavailable:
                throw ControlError(message: "Il puntatore non è disponibile per cambiare monitor.")
            }
        case .finder:
            try open(home)
        case .screenshot:
            try open(URL(fileURLWithPath: "/System/Applications/Utilities/Screenshot.app"))
        case .previousTab, .nextTab:
            let front = NSWorkspace.shared.frontmostApplication
            let active = front?.processIdentifier == ProcessInfo.processInfo.processIdentifier ? currentApp : front
            guard let identifier = appID ?? active?.bundleIdentifier, let browser = TabBrowser(rawValue: identifier),
                  !NSRunningApplication.runningApplications(withBundleIdentifier: identifier).isEmpty else {
                throw ControlError(message: "Apri una finestra di Safari, Chrome o Edge per cambiare scheda.")
            }
            do {
                _ = try await NativeTools.invoke(URL(fileURLWithPath: "/usr/bin/osascript"),
                                                 ["-e", browser.tabScript(offset: step.kind == .previousTab ? -1 : 1)])
            } catch {
                if error.localizedDescription.contains("(-1743)") {
                    throw ControlError(message: "Consenti a MX Control di controllare \(browser.title) in Privacy → Automazione.")
                }
                throw error
            }
        case .downloads:
            try open(FileManager.default.urls(for: .downloadsDirectory, in: .userDomainMask).first
                ?? home.appendingPathComponent("Downloads"))
        case .desktop:
            try open(FileManager.default.urls(for: .desktopDirectory, in: .userDomainMask).first
                ?? home.appendingPathComponent("Desktop"))
        case .application, .folder:
            try open(URL(fileURLWithPath: step.argument))
        case .website:
            if let url = URL(string: step.argument) { try open(url) }
        case .shortcut:
            _ = try await NativeTools.invoke(URL(fileURLWithPath: "/usr/bin/shortcuts"), ["run", step.argument])
        case .wait:
            try await Task.sleep(nanoseconds: UInt64(step.delay * 1_000_000_000))
        }
        return nil
    }

    private func open(_ url: URL) throws {
        guard NSWorkspace.shared.open(url) else {
            throw ControlError(message: "Impossibile aprire \(url.isFileURL ? url.lastPathComponent : url.absoluteString).")
        }
    }

    private func motionValue(_ control: String, _ value: Double? = nil) async throws -> Double {
        let arguments = value.map { [control, String($0)] } ?? [control]
        let text = try await NativeTools.cli(arguments)
        guard let field = text.split(whereSeparator: \.isWhitespace).last, let number = Double(field) else {
            throw ControlError(message: "Il valore di velocità non è disponibile.")
        }
        return number
    }

    private func save() {
        do {
            defaults.set(try JSONEncoder().encode(settings), forKey: storageKey)
            onStateChange?()
        } catch {
            report("Salvataggio delle assegnazioni non riuscito.", error: true)
        }
    }
}
