import AppKit
import CoreGraphics
import Darwin
import SwiftUI

enum FlowSide: String, CaseIterable, Identifiable {
    case left, right

    var id: String { rawValue }
    var title: String { self == .left ? "A sinistra del Mac" : "A destra del Mac" }
}

struct LanAddress: Identifiable {
    let interface: String
    let address: String
    var id: String { address }
}

private struct FlowInput {
    let kind: NSEvent.EventType
    let location: CGPoint
    let dx: Int
    let dy: Int
    let scrollX: Int
    let scrollY: Int
    let button: Int
    let modifiers: NSEvent.ModifierFlags

    init(_ event: NSEvent) {
        kind = event.type
        location = event.cgEvent?.location ?? .zero
        modifiers = event.modifierFlags
        switch event.type {
        case .mouseMoved, .leftMouseDragged, .rightMouseDragged, .otherMouseDragged:
            dx = Int(event.deltaX.rounded())
            dy = Int(event.deltaY.rounded())
        default:
            dx = 0
            dy = 0
        }
        if event.type == .scrollWheel {
            let multiplier: CGFloat = event.hasPreciseScrollingDeltas ? 8 : 120
            scrollX = Int((-event.scrollingDeltaX * multiplier).rounded())
            scrollY = Int((event.scrollingDeltaY * multiplier).rounded())
        } else {
            scrollX = 0
            scrollY = 0
        }
        switch event.type {
        case .leftMouseDown, .leftMouseUp, .rightMouseDown, .rightMouseUp, .otherMouseDown, .otherMouseUp:
            button = event.buttonNumber
        default:
            button = -1
        }
    }
}

@MainActor
final class FlowController: ObservableObject {
    @Published var addresses: [LanAddress] = []
    @Published var address = ""
    @Published var side: FlowSide = .right
    @Published private(set) var code = ""
    @Published private(set) var manualAddress = ""
    @Published private(set) var pin = ""
    @Published private(set) var copyFeedback = ""
    @Published private(set) var message = "Avvia Flow dopo aver collegato Mac e PC alla stessa rete."
    @Published private(set) var active = false
    @Published private(set) var connected = false
    @Published private(set) var remote = false

    private var child: Process?
    private var input: Pipe?
    private var output: Pipe?
    private var errors: Pipe?
    private var connectionID: UUID?
    private var buffered = Data()
    private var globalMonitor: Any?
    private var localMonitor: Any?
    private var screenObserver: NSObjectProtocol?
    private var sessionObserver: NSObjectProtocol?
    private var edgeTimer: Timer?
    private var shields: [NSPanel] = []
    private var parkPoint = CGPoint.zero
    private var cursorDetached = false
    private var pendingMove: (x: Int, y: Int)?
    private var moveScheduled = false
    private var cooldown = 0.0
    private var edgeEnteredAt: TimeInterval?

    init() { refreshAddresses() }

    func refreshAddresses() {
        var first: UnsafeMutablePointer<ifaddrs>?
        guard getifaddrs(&first) == 0, let first else { return }
        defer { freeifaddrs(first) }
        var node: UnsafeMutablePointer<ifaddrs>? = first
        var found: [LanAddress] = []
        while let current = node {
            let interface = current.pointee
            node = interface.ifa_next
            guard let socket = interface.ifa_addr, socket.pointee.sa_family == UInt8(AF_INET),
                  interface.ifa_flags & UInt32(IFF_LOOPBACK) == 0,
                  interface.ifa_flags & UInt32(IFF_UP) != 0 else { continue }
            var value = [CChar](repeating: 0, count: Int(NI_MAXHOST))
            let result = getnameinfo(socket, socklen_t(socket.pointee.sa_len), &value, socklen_t(value.count),
                                     nil, 0, NI_NUMERICHOST)
            if result == 0 {
                found.append(LanAddress(interface: String(cString: interface.ifa_name), address: String(cString: value)))
            }
        }
        addresses = found.sorted { ($0.interface.hasPrefix("en") ? 0 : 1, $0.interface) <
            ($1.interface.hasPrefix("en") ? 0 : 1, $1.interface) }
        if !addresses.contains(where: { $0.address == address }) { address = addresses.first?.address ?? "" }
    }

    func start() {
        guard child == nil, !address.isEmpty,
              let executable = Bundle.main.url(forAuxiliaryExecutable: "mx-control-cli") else {
            message = "Seleziona un indirizzo di rete del Mac."
            return
        }
        let process = Process()
        let input = Pipe()
        let output = Pipe()
        let errors = Pipe()
        let generation = UUID()
        connectionID = generation
        buffered.removeAll()
        process.executableURL = executable
        process.arguments = ["flow", "host", "--ip", address]
        process.standardInput = input
        process.standardOutput = output
        process.standardError = errors
        let fd = input.fileHandleForWriting.fileDescriptor
        let flags = fcntl(fd, F_GETFL)
        guard flags != -1, fcntl(fd, F_SETFL, flags | O_NONBLOCK) != -1 else {
            message = "Non riesco ad avviare il canale locale per Flow."
            return
        }
        // A stopped helper must produce a recoverable EPIPE on the main thread.
        signal(SIGPIPE, SIG_IGN)
        output.fileHandleForReading.readabilityHandler = { [weak self] handle in
            let data = handle.availableData
            if data.isEmpty { handle.readabilityHandler = nil }
            DispatchQueue.main.async { [weak self] in self?.receive(data, generation: generation) }
        }
        errors.fileHandleForReading.readabilityHandler = { [weak self] handle in
            let data = handle.availableData
            if data.isEmpty { handle.readabilityHandler = nil }
            guard !data.isEmpty else { return }
            let detail = String(decoding: data, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
            DispatchQueue.main.async { [weak self] in
                if self?.connectionID == generation && !detail.isEmpty { self?.message = detail }
            }
        }
        process.terminationHandler = { [weak self] _ in
            DispatchQueue.main.async { [weak self] in
                guard self?.connectionID == generation else { return }
                self?.stop(status: nil)
            }
        }
        do {
            try process.run()
            self.input = input
            self.output = output
            self.errors = errors
            child = process
            active = true
            message = "Avvio di Flow…"
            installMonitors()
            if localMonitor == nil { stop(status: "Gli eventi del mouse nella finestra Flow non sono disponibili.") }
        } catch {
            output.fileHandleForReading.readabilityHandler = nil
            errors.fileHandleForReading.readabilityHandler = nil
            connectionID = nil
            message = error.localizedDescription
        }
    }

    func stop(status: String? = "Flow disattivato.") {
        releaseCapture()
        connectionID = nil
        if let globalMonitor { NSEvent.removeMonitor(globalMonitor) }
        if let localMonitor { NSEvent.removeMonitor(localMonitor) }
        if let screenObserver { NotificationCenter.default.removeObserver(screenObserver) }
        if let sessionObserver { NSWorkspace.shared.notificationCenter.removeObserver(sessionObserver) }
        globalMonitor = nil
        localMonitor = nil
        screenObserver = nil
        sessionObserver = nil
        edgeTimer?.invalidate()
        edgeTimer = nil
        output?.fileHandleForReading.readabilityHandler = nil
        errors?.fileHandleForReading.readabilityHandler = nil
        try? input?.fileHandleForWriting.close()
        input = nil
        output = nil
        errors = nil
        child = nil
        active = false
        connected = false
        code = ""
        manualAddress = ""
        pin = ""
        copyFeedback = ""
        if let status { message = status }
    }

    func copyCode(to clipboard: NSPasteboard = .general) {
        guard !code.isEmpty else { return }
        clipboard.clearContents()
        if clipboard.setString(code, forType: .string), clipboard.string(forType: .string) == code {
            copyFeedback = "Copiato negli appunti del Mac. Per collegare il PC puoi digitare indirizzo e PIN."
        } else {
            copyFeedback = "Il Mac non ha confermato la copia. Usa indirizzo e PIN sul PC."
        }
    }

    private func installMonitors() {
        let mask: NSEvent.EventTypeMask = [
            .mouseMoved, .leftMouseDragged, .rightMouseDragged, .otherMouseDragged,
            .leftMouseDown, .leftMouseUp, .rightMouseDown, .rightMouseUp, .otherMouseDown, .otherMouseUp,
            .scrollWheel
        ]
        globalMonitor = NSEvent.addGlobalMonitorForEvents(matching: mask) { [weak self] event in
            MainActor.assumeIsolated { self?.handle(event) }
        }
        localMonitor = NSEvent.addLocalMonitorForEvents(matching: mask) { [weak self] event in
            MainActor.assumeIsolated { self?.handle(event) }
            return event
        }
        screenObserver = NotificationCenter.default.addObserver(
            forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: .main
        ) { [weak self] _ in
            DispatchQueue.main.async { [weak self] in self?.leaveFromMac() }
        }
        sessionObserver = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.sessionDidResignActiveNotification, object: nil, queue: .main
        ) { [weak self] _ in
            DispatchQueue.main.async { [weak self] in self?.leaveFromMac() }
        }
    }

    private func receive(_ data: Data, generation: UUID) {
        guard generation == connectionID else { return }
        buffered.append(data)
        while let end = buffered.firstIndex(of: 10) {
            let line = buffered.prefix(upTo: end)
            buffered.removeSubrange(...end)
            guard let payload = try? JSONSerialization.jsonObject(with: Data(line)) as? [String: Any],
                  let type = payload["type"] as? String else { continue }
            switch type {
            case "invitation":
                code = payload["code"] as? String ?? ""
                manualAddress = payload["manual_address"] as? String ?? ""
                pin = payload["pin"] as? String ?? ""
                copyFeedback = ""
                message = "Scrivi indirizzo e PIN in MX Control sul PC."
            case "pin_locked":
                pin = ""
                message = "Troppi tentativi. Premi Ferma Flow e Avvia Flow per un nuovo PIN."
            case "connected":
                connected = true
                message = "PC collegato. Spingi il puntatore oltre il bordo scelto."
                let timer = Timer(timeInterval: 1.0 / 30.0, repeats: true) { [weak self] _ in
                    DispatchQueue.main.async { [weak self] in self?.checkEdge() }
                }
                edgeTimer?.invalidate()
                edgeTimer = timer
                RunLoop.main.add(timer, forMode: .common)
            case "returned":
                guard remote else { continue }
                releaseCapture(y: payload["y"] as? Int)
                message = "Mouse sul Mac."
            case "disconnected":
                connected = false
                edgeTimer?.invalidate()
                edgeTimer = nil
                releaseCapture()
                message = "PC disconnesso. Puoi ricollegarlo finché Flow è attivo."
            default: break
            }
        }
    }

    private func handle(_ event: NSEvent) {
        guard connected, remote else { return }
        handleRemote(FlowInput(event))
    }

    private func checkEdge() {
        let now = ProcessInfo.processInfo.systemUptime
        guard connected, !remote, now >= cooldown,
              NSEvent.pressedMouseButtons == 0, let cursor = CGEvent(source: nil)?.location else {
            edgeEnteredAt = nil
            return
        }
        let screen = CGDisplayBounds(CGMainDisplayID())
        let onHorizontalEdge: Bool
        switch side {
        case .right: onHorizontalEdge = (screen.maxX - 1...screen.maxX).contains(cursor.x)
        case .left: onHorizontalEdge = (screen.minX...screen.minX + 1).contains(cursor.x)
        }
        guard onHorizontalEdge, cursor.y >= screen.minY + 25 && cursor.y < screen.maxY - 25 else {
            edgeEnteredAt = nil
            return
        }
        // Do not steal the transition to another local display at the same edge.
        let across = CGPoint(x: side == .right ? screen.maxX + 1 : screen.minX - 1, y: cursor.y)
        if NSScreen.screens.contains(where: { screenID($0) != CGMainDisplayID() &&
            CGDisplayBounds(screenID($0)).contains(across) }) {
            edgeEnteredAt = nil
            return
        }
        guard let entered = edgeEnteredAt else {
            edgeEnteredAt = now
            return
        }
        guard now - entered >= 0.17 else { return }
        edgeEnteredAt = nil
        let normalized = Int(((cursor.y - screen.minY) / max(screen.height - 1, 1) * 65535).clamped(to: 0...65535))
        takeCapture(screen: screen, y: normalized)
    }

    private func takeCapture(screen: CGRect, y: Int) {
        guard !NSScreen.screens.isEmpty else { return }
        shields = NSScreen.screens.map { makeShield($0) }
        guard shields.allSatisfy(\.isVisible) else {
            releaseCapture()
            message = "La finestra di cattura non è disponibile."
            return
        }
        parkPoint = CGPoint(x: screen.midX, y: screen.midY)
        guard CGWarpMouseCursorPosition(parkPoint) == .success else {
            releaseCapture()
            message = "macOS non ha reso disponibile il puntatore."
            return
        }
        cursorDetached = CGAssociateMouseAndMouseCursorPosition(0) == .success
        remote = true
        if send(["type": "enter", "side": side.rawValue, "y": y]) {
            message = "Mouse su Windows. Torna dal bordo di ingresso."
        }
    }

    private func makeShield(_ screen: NSScreen) -> NSPanel {
        let panel = NSPanel(contentRect: screen.frame, styleMask: [.borderless, .nonactivatingPanel],
                            backing: .buffered, defer: false, screen: screen)
        panel.level = .popUpMenu
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle]
        panel.isOpaque = false
        panel.backgroundColor = NSColor.black.withAlphaComponent(0.06)
        panel.hasShadow = false
        panel.hidesOnDeactivate = false
        panel.ignoresMouseEvents = false
        panel.acceptsMouseMovedEvents = true
        panel.setFrame(screen.frame, display: true)
        let label = NSTextField(labelWithString: "Mouse su Windows   ·   Ctrl + ⌥ + clic per tornare")
        label.alignment = .center
        label.font = .systemFont(ofSize: 14, weight: .semibold)
        label.textColor = .white
        label.backgroundColor = NSColor.black.withAlphaComponent(0.78)
        label.drawsBackground = true
        label.frame = NSRect(x: (screen.frame.width - 360) / 2, y: screen.frame.height - 90, width: 360, height: 24)
        panel.contentView?.addSubview(label)
        panel.orderFrontRegardless()
        return panel
    }

    private func handleRemote(_ input: FlowInput) {
        switch input.kind {
        case .mouseMoved, .leftMouseDragged, .rightMouseDragged, .otherMouseDragged:
            queueMovement(x: input.dx, y: input.dy)
            if !cursorDetached && input.location != parkPoint && CGWarpMouseCursorPosition(parkPoint) != .success {
                leaveFromMac()
            }
        case .scrollWheel:
            guard flushMovement() else { return }
            if input.scrollX != 0 || input.scrollY != 0 {
                _ = send(["type": "wheel", "x": input.scrollX.clamped(to: -1200...1200),
                          "y": input.scrollY.clamped(to: -1200...1200)])
            }
        default:
            guard flushMovement() else { return }
            let names = ["left", "right", "middle", "back", "forward"]
            guard names.indices.contains(input.button) else { return }
            let down = [NSEvent.EventType.leftMouseDown, .rightMouseDown, .otherMouseDown].contains(input.kind)
            if down && input.modifiers.contains([.control, .option]) {
                leaveFromMac()
                return
            }
            _ = send(["type": "click", "button": names[input.button], "down": down])
        }
    }

    private func queueMovement(x: Int, y: Int) {
        guard x != 0 || y != 0 else { return }
        let next = (x: x.clamped(to: -4096...4096), y: y.clamped(to: -4096...4096))
        if let pending = pendingMove {
            let dx = pending.x + next.x
            let dy = pending.y + next.y
            if (pending.x * next.x >= 0 && pending.y * next.y >= 0) && abs(dx) <= 4096 && abs(dy) <= 4096 {
                pendingMove = (dx, dy)
            } else {
                guard flushMovement() else { return }
                pendingMove = next
            }
        } else {
            pendingMove = next
        }
        guard !moveScheduled else { return }
        moveScheduled = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.moveScheduled = false
            _ = self.flushMovement()
        }
    }

    private func flushMovement() -> Bool {
        guard let pending = pendingMove else { return true }
        pendingMove = nil
        return send(["type": "move", "dx": pending.x, "dy": pending.y])
    }

    private func leaveFromMac() {
        guard remote else { return }
        pendingMove = nil
        if send(["type": "leave"]) {
            releaseCapture()
            message = "Mouse sul Mac."
        }
    }

    private func releaseCapture(y: Int? = nil) {
        let wasRemote = remote
        remote = false
        pendingMove = nil
        if cursorDetached {
            _ = CGAssociateMouseAndMouseCursorPosition(1)
            cursorDetached = false
        }
        for panel in shields { panel.orderOut(nil) }
        shields.removeAll()
        edgeEnteredAt = nil
        cooldown = ProcessInfo.processInfo.systemUptime + 0.35
        if wasRemote {
            let screen = CGDisplayBounds(CGMainDisplayID())
            let x = side == .right ? screen.maxX - 12 : screen.minX + 12
            let yy = y.map { screen.minY + CGFloat($0.clamped(to: 0...65535)) / 65535 * (screen.height - 1) }
                ?? screen.midY
            _ = CGWarpMouseCursorPosition(CGPoint(x: x, y: yy))
        }
    }

    @discardableResult
    private func send(_ payload: [String: Any]) -> Bool {
        guard let fd = input?.fileHandleForWriting.fileDescriptor,
              var bytes = try? JSONSerialization.data(withJSONObject: payload) else { return false }
        bytes.append(10)
        let count = bytes.withUnsafeBytes { write(fd, $0.baseAddress, $0.count) }
        if count == bytes.count { return true }
        stop(status: "Flow interrotto. Il mouse è tornato sul Mac.")
        return false
    }

    private func screenID(_ screen: NSScreen) -> CGDirectDisplayID {
        (screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value ?? 0
    }
}

private extension Comparable {
    func clamped(to range: ClosedRange<Self>) -> Self { min(max(self, range.lowerBound), range.upperBound) }
}

struct FlowPane: View {
    @ObservedObject var flow: FlowController

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 15) {
                Text("Passaggio al bordo").font(.title2.weight(.semibold))
                Text("Il mouse resta abbinato al Mac. Flow inoltra puntatore, clic e rotelle al PC quando oltrepassi il bordo.")
                    .foregroundColor(.secondary)
                VStack(alignment: .leading, spacing: 12) {
                    Picker("Posizione di Windows", selection: $flow.side) {
                        ForEach(FlowSide.allCases) { Text($0.title).tag($0) }
                    }
                    .disabled(flow.active)
                    Picker("Indirizzo del Mac", selection: $flow.address) {
                        ForEach(flow.addresses) { Text("\($0.address) · \($0.interface)").tag($0.address) }
                    }
                    .disabled(flow.active)
                    HStack {
                        Button(flow.active ? "Ferma Flow" : "Avvia Flow") {
                            if flow.active { flow.stop() } else { flow.start() }
                        }
                        .buttonStyle(.borderedProminent)
                        .disabled(!flow.active && flow.address.isEmpty)
                        Button("Aggiorna rete") { flow.refreshAddresses() }.disabled(flow.active)
                    }
                    if !flow.pin.isEmpty {
                        HStack(alignment: .top, spacing: 30) {
                            pairingValue("Indirizzo Mac", flow.manualAddress)
                            pairingValue("PIN", flow.pin)
                        }
                        Text("Digita questi due valori su Windows e premi Collega al Mac.")
                            .font(.caption)
                            .foregroundColor(.secondary)
                    }
                    if !flow.code.isEmpty {
                        DisclosureGroup("Codice per la versione precedente") {
                            VStack(alignment: .leading, spacing: 6) {
                                Text(flow.code).font(.system(.caption, design: .monospaced)).textSelection(.enabled)
                                Button("Copia codice sul Mac") { flow.copyCode() }
                                if !flow.copyFeedback.isEmpty {
                                    Text(flow.copyFeedback).font(.caption).foregroundColor(.secondary)
                                }
                            }
                        }
                    }
                }
                .padding(16)
                .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 10))
                Text(flow.message)
                Text("Per tornare al Mac, attraversa il bordo di ingresso sul PC oppure premi Ctrl + ⌥ e fai clic.")
                    .font(.callout)
                    .foregroundColor(.secondary)
            }
            .frame(maxWidth: 650, alignment: .leading)
            .padding(24)
            .frame(maxWidth: .infinity)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func pairingValue(_ label: String, _ value: String) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(label).font(.caption).foregroundColor(.secondary)
            Text(value).font(.system(.title2, design: .monospaced)).textSelection(.enabled)
        }
    }
}
