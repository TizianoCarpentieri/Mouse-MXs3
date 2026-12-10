import AppKit
import SwiftUI
import UniformTypeIdentifiers

@main
@MainActor
final class MXControlApp: NSObject, NSApplicationDelegate {
    private static let showWindowNotification = Notification.Name("local.mxcontrol.mac.showWindow")

    private var controls: MouseControls?
    private var window: NSWindow?
    private var statusItem: NSStatusItem?
    private var pauseItem: NSMenuItem?
    private var launchAtLoginItem: NSMenuItem?

    static func main() {
        let application = NSApplication.shared
        let delegate = MXControlApp()
        application.delegate = delegate
        application.setActivationPolicy(.accessory)
        withExtendedLifetime(delegate) { application.run() }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        let myPID = ProcessInfo.processInfo.processIdentifier
        let bundleID = Bundle.main.bundleIdentifier ?? LoginAgent.label
        let existing = NSRunningApplication.runningApplications(withBundleIdentifier: bundleID)
            .filter { $0.processIdentifier != myPID }
        if !existing.isEmpty {
            if !CommandLine.arguments.contains("--background") {
                DistributedNotificationCenter.default().postNotificationName(
                    Self.showWindowNotification,
                    object: bundleID,
                    userInfo: nil,
                    deliverImmediately: true
                )
            }
            NSApplication.shared.terminate(nil)
            return
        }

        let controls = MouseControls()
        self.controls = controls

        let mainMenu = NSMenu()
        let rootItem = NSMenuItem()
        let appMenu = NSMenu()
        appMenu.addItem(NSMenuItem(title: "Chiudi finestra", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w"))
        appMenu.addItem(.separator())
        appMenu.addItem(NSMenuItem(title: "Esci da MX Control", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q"))
        rootItem.submenu = appMenu
        mainMenu.addItem(rootItem)
        let editRoot = NSMenuItem()
        let editMenu = NSMenu(title: "Modifica")
        for (title, action, key) in [
            ("Taglia", #selector(NSText.cut(_:)), "x"),
            ("Copia", #selector(NSText.copy(_:)), "c"),
            ("Incolla", #selector(NSText.paste(_:)), "v"),
            ("Seleziona tutto", #selector(NSText.selectAll(_:)), "a")
        ] {
            editMenu.addItem(NSMenuItem(title: title, action: action, keyEquivalent: key))
        }
        editRoot.submenu = editMenu
        mainMenu.addItem(editRoot)
        NSApplication.shared.mainMenu = mainMenu

        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        if let button = item.button {
            button.image = MXIcon.menuBarImage()
            button.toolTip = "MX Control"
        }
        let menu = NSMenu()
        let open = NSMenuItem(title: "Apri MX Control", action: #selector(showWindow), keyEquivalent: "")
        open.target = self
        menu.addItem(open)
        let pause = NSMenuItem(title: "", action: #selector(toggleMacros), keyEquivalent: "")
        pause.target = self
        menu.addItem(pause)
        let launchAtLogin = NSMenuItem(title: "Avvia all’accesso", action: #selector(toggleLaunchAtLogin), keyEquivalent: "")
        launchAtLogin.target = self
        menu.addItem(launchAtLogin)
        menu.addItem(.separator())
        menu.addItem(NSMenuItem(title: "Esci", action: #selector(NSApplication.terminate(_:)), keyEquivalent: ""))
        item.menu = menu
        statusItem = item
        pauseItem = pause
        launchAtLoginItem = launchAtLogin
        controls.onStateChange = { [weak self] in self?.updateStatusMenu() }
        updateStatusMenu()

        DistributedNotificationCenter.default().addObserver(
            self,
            selector: #selector(handleReopenNotification(_:)),
            name: Self.showWindowNotification,
            object: bundleID,
            suspensionBehavior: .deliverImmediately
        )

        if CommandLine.arguments.contains("--start-flow") {
            controls.flow.start()
            showWindow()
        }
    }

    @objc private func handleReopenNotification(_ notification: Notification) {
        showWindow()
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        showWindow()
        return true
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        false
    }

    func applicationWillTerminate(_ notification: Notification) {
        DistributedNotificationCenter.default().removeObserver(self)
        controls?.stop()
    }

    @objc private func toggleMacros() { controls?.settings.enabled.toggle() }

    @objc private func toggleLaunchAtLogin() {
        guard let controls else { return }
        let target = controls.settings.launchAtLogin == false
        controls.setLaunchAtLogin(target)
        if !controls.launchAtLoginStatus.isEmpty {
            showWindow()
        }
    }

    private func updateStatusMenu() {
        guard let controls else { return }
        pauseItem?.title = controls.settings.enabled ? "Metti in pausa le macro" : "Riattiva le macro"
        launchAtLoginItem?.state = controls.settings.launchAtLogin != false ? .on : .off
    }

    @objc private func showWindow() {
        guard let controls else { return }
        if window == nil {
            let window = NSWindow(
                contentRect: NSRect(x: 0, y: 0, width: 870, height: 630),
                styleMask: [.titled, .closable, .miniaturizable, .resizable],
                backing: .buffered,
                defer: false
            )
            window.title = "MX Control"
            window.minSize = NSSize(width: 720, height: 510)
            window.isReleasedWhenClosed = false
            window.contentView = NSHostingView(rootView: ControlWindow(controls: controls))
            window.center()
            self.window = window
        }
        controls.refreshConnection()
        NSApplication.shared.activate(ignoringOtherApps: true)
        window?.makeKeyAndOrderFront(nil)
    }
}

private enum MXIcon {
    static func menuBarImage() -> NSImage {
        let size = NSSize(width: 18, height: 18)
        let image = NSImage(size: size, flipped: true) { rect in
            let scale = min(rect.width, rect.height) * 0.94
            let ox = (rect.width - scale) / 2.0 + 0.4
            let oy = (rect.height - scale) / 2.0 + 0.1
            func pt(_ x: CGFloat, _ y: CGFloat) -> NSPoint {
                NSPoint(x: ox + x * scale, y: oy + y * scale)
            }

            let body = NSBezierPath()
            body.windingRule = .evenOdd
            body.move(to: pt(0.52, 0.11))
            body.curve(to: pt(0.77, 0.34), controlPoint1: pt(0.67, 0.11), controlPoint2: pt(0.76, 0.20))
            body.curve(to: pt(0.74, 0.80), controlPoint1: pt(0.78, 0.50), controlPoint2: pt(0.80, 0.67))
            body.curve(to: pt(0.48, 0.90), controlPoint1: pt(0.69, 0.89), controlPoint2: pt(0.59, 0.91))
            body.curve(to: pt(0.22, 0.72), controlPoint1: pt(0.38, 0.89), controlPoint2: pt(0.28, 0.82))
            body.curve(to: pt(0.26, 0.51), controlPoint1: pt(0.19, 0.65), controlPoint2: pt(0.21, 0.57))
            body.curve(to: pt(0.31, 0.21), controlPoint1: pt(0.28, 0.44), controlPoint2: pt(0.27, 0.31))
            body.curve(to: pt(0.52, 0.11), controlPoint1: pt(0.35, 0.13), controlPoint2: pt(0.43, 0.11))
            body.close()

            // MagSpeed scroll wheel cutout
            let wheelRect = NSRect(
                x: ox + 0.468 * scale,
                y: oy + 0.205 * scale,
                width: 0.115 * scale,
                height: 0.210 * scale
            )
            body.appendRoundedRect(wheelRect, xRadius: wheelRect.width * 0.48, yRadius: wheelRect.width * 0.48)

            // Mode-shift button cutout
            let modeSize = 0.068 * scale
            let modeRect = NSRect(
                x: ox + 0.525 * scale - modeSize / 2.0,
                y: oy + 0.465 * scale - modeSize / 2.0,
                width: modeSize,
                height: modeSize
            )
            body.appendOval(in: modeRect)

            NSColor.black.setFill()
            body.fill()

            // Side thumb-wheel pill along the left shoulder
            let thumbRect = NSRect(
                x: ox + 0.155 * scale,
                y: oy + 0.365 * scale,
                width: 0.072 * scale,
                height: 0.145 * scale
            )
            let thumbWheel = NSBezierPath(
                roundedRect: thumbRect,
                xRadius: thumbRect.width * 0.48,
                yRadius: thumbRect.width * 0.48
            )
            thumbWheel.fill()
            return true
        }
        image.isTemplate = true
        image.accessibilityDescription = "MX Control"
        return image
    }
}

private let accent = Color(red: 0.18, green: 0.54, blue: 0.51)

private enum Page: String, CaseIterable {
    case buttons = "Tasti e macro"
    case map = "Mappa del mouse"
    case motion = "Puntatore e scroll"
    case flow = "Flow"
}

private struct ControlWindow: View {
    @ObservedObject var controls: MouseControls
    @State private var page: Page = CommandLine.arguments.contains("--start-flow") ? .flow : .buttons

    var body: some View {
        VStack(spacing: 0) {
            header
            Divider()
            switch page {
            case .buttons: bindings
            case .map: mouseMap
            case .motion: MotionEditor(controls: controls)
            case .flow: FlowPane(flow: controls.flow)
            }
            Divider()
            footer
        }
        .background(Color(nsColor: .windowBackgroundColor))
        .accentColor(accent)
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 15) {
            HStack(spacing: 13) {
                if let appIcon = NSApplication.shared.applicationIconImage {
                    Image(nsImage: appIcon)
                        .resizable()
                        .interpolation(.high)
                        .frame(width: 47, height: 47)
                        .accessibilityHidden(true)
                }
                VStack(alignment: .leading, spacing: 4) {
                    Text("MX Master 3S").font(.title2.weight(.semibold))
                    HStack(spacing: 6) {
                        Circle().fill(controls.connected ? accent : .secondary).frame(width: 6, height: 6)
                        Text(controls.connected ? "Connesso via Bluetooth" : "Mouse Bluetooth non rilevato")
                            .font(.subheadline)
                            .foregroundColor(.secondary)
                    }
                }
                Spacer()
                Toggle("Macro attive", isOn: $controls.settings.enabled)
                    .toggleStyle(.switch)
                    .disabled(!controls.listening)
            }
            HStack {
                Picker("Sezione", selection: $page) {
                    ForEach(Page.allCases, id: \.self) { Text($0.rawValue).tag($0) }
                }
                .labelsHidden()
                .pickerStyle(.segmented)
                .frame(width: 487)
                Spacer()
                Button {
                    controls.refreshConnection()
                } label: {
                    Label("Aggiorna connessione", systemImage: "arrow.clockwise")
                        .labelStyle(.iconOnly)
                }
                .help("Aggiorna connessione")
            }
        }
        .padding(.horizontal, 23)
        .padding(.vertical, 16)
    }

    private var bindings: some View {
        HStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    Text("Tasti e macro").font(.headline)
                    Spacer()
                    Button { controls.addBinding() } label: { Image(systemName: "plus") }
                        .help("Aggiungi una macro")
                        .accessibilityLabel("Aggiungi una macro")
                }
                ScrollView {
                    VStack(spacing: 5) {
                        ForEach(controls.settings.bindings.sorted { $0.physical != nil && $1.physical == nil }) { binding in
                            Button {
                                controls.selection = binding.id
                                controls.learning = nil
                            } label: {
                                VStack(alignment: .leading, spacing: 5) {
                                    Text(binding.name.isEmpty ? "Macro senza nome" : binding.name)
                                        .font(.system(size: 13, weight: .semibold))
                                        .lineLimit(1)
                                    Text(summary(binding))
                                        .font(.caption)
                                        .lineLimit(1)
                                        .foregroundColor(.secondary)
                                    if let app = binding.appName {
                                        Text(app)
                                            .font(.caption2)
                                            .lineLimit(1)
                                            .foregroundColor(.secondary)
                                    }
                                }
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(9)
                                .contentShape(Rectangle())
                                .background(
                                    controls.selection == binding.id ? accent.opacity(0.17) : .clear,
                                    in: RoundedRectangle(cornerRadius: 8)
                                )
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
                Button("Aggiungi tasti del profilo Mac") { controls.restorePresets() }
            }
            .padding(14)
            .frame(width: 232)
            .background(Color(nsColor: .underPageBackgroundColor).opacity(0.34))

            Divider()

            if let binding = controls.settings.bindings.first(where: { $0.id == controls.selection }) {
                BindingEditor(controls: controls, binding: Binding(
                    get: { controls.settings.bindings.first(where: { $0.id == binding.id }) ?? binding },
                    set: { update in
                        if let index = controls.settings.bindings.firstIndex(where: { $0.id == update.id }) {
                            controls.settings.bindings[index] = update
                        }
                    }
                ))
                .id(binding.id)
            } else {
                VStack(spacing: 9) {
                    Text("Scegli un’assegnazione").font(.headline)
                    Button("Nuova macro") { controls.addBinding() }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
    }

    private func summary(_ binding: MouseBinding) -> String {
        if binding.fallbackToGlobal == true && binding.physical == .middle {
            return "Premi la rotella centrale e sposta il mouse ← o →"
        }
        if binding.physical == .thumbWheel {
            if binding.wheelWithoutClick != true { return "Tieni premuta la rotella centrale" }
            if binding.modifier != .none { return "\(binding.modifier.title) + rotellina" }
            return "Rotazione a sinistra e a destra"
        }
        guard binding.button != nil else { return "Da rilevare sul mouse" }
        let short = binding.steps.first?.kind.title ?? "Clic originale"
        let long = binding.actions(for: .hold).first?.kind.title
        let text = long.map { "\(short) · \($0)" } ?? short
        return binding.modifier == .none ? text : "\(binding.modifier.title) · \(text)"
    }

    private var mouseMap: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 9) {
                Text("Controlli del tuo MX Master 3S").font(.title3.weight(.semibold))
                Text("Seleziona un tasto per cambiare clic breve, pressione lunga o movimento.")
                    .foregroundColor(.secondary)
                    .padding(.bottom, 6)
                ForEach(PhysicalControl.allCases) { physical in
                    let binding = controls.settings.bindings.first(where: { $0.physical == physical && $0.appID == nil })
                    Button {
                        controls.select(physical)
                        page = .buttons
                    } label: {
                        mapRow(physical.title, detail: binding.map(summary) ?? "Aggiungi al profilo", editable: true)
                    }
                    .buttonStyle(.plain)
                }
                mapRow("Clic sinistro e destro", detail: "Selezione, trascinamento e menu contestuale", editable: false)
                mapRow("Rotella verticale MagSpeed", detail: "Scorrimento verticale. Con Ctrl può azionare lo zoom di macOS.", editable: false)
                mapRow("Easy-Switch sul fondo", detail: "Passa tra i computer già abbinati", editable: false)
                mapRow("Interruttore sul fondo", detail: "Accende e spegne il mouse", editable: false)
                Text("Nel browser gira la rotellina laterale per cambiare scheda. Con la rotella centrale premuta, gira la rotellina o sposta il mouse ← o → per passare al monitor accanto.")
                    .foregroundColor(.secondary)
                    .padding(.top, 5)
            }
            .padding(22)
            .frame(maxWidth: 720)
            .frame(maxWidth: .infinity)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func mapRow(_ title: String, detail: String, editable: Bool) -> some View {
        HStack {
            VStack(alignment: .leading, spacing: 3) {
                Text(title).font(.headline)
                Text(detail).font(.subheadline).foregroundColor(.secondary)
            }
            Spacer()
            if editable { Image(systemName: "chevron.right").foregroundColor(.secondary) }
        }
        .padding(11)
        .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 8))
        .contentShape(Rectangle())
    }

    private var footer: some View {
        HStack {
            Image(systemName: controls.error ? "exclamationmark.triangle" : "info.circle")
            Text(controls.message.isEmpty ? "Chiudendo questa finestra MX Control resta attivo nella barra dei menu." : controls.message)
                .lineLimit(2)
            Spacer()
            if let button = controls.lastButton { Text("Ultimo tasto: \(button)").lineLimit(1) }
            if let wheel = controls.lastWheel { Text("Rotellina \(wheel.title)").lineLimit(1) }
        }
        .font(.caption)
        .foregroundColor(controls.error ? .orange : .secondary)
        .padding(.horizontal, 16)
        .padding(.vertical, 9)
    }
}

private struct BindingEditor: View {
    @ObservedObject var controls: MouseControls
    @Binding var binding: MouseBinding
    @State private var confirmRemoval = false
    @State private var activation: Activation

    private var isWheel: Bool { binding.physical == .thumbWheel }
    private var steps: [MacroStep] { binding.actions(for: activation) }
    private var modes: [Activation] { isWheel ? [.left, .right] : Activation.allCases }

    init(controls: MouseControls, binding: Binding<MouseBinding>) {
        self.controls = controls
        _binding = binding
        _activation = State(initialValue: binding.wrappedValue.physical == .thumbWheel ? .left : .tap)
    }

    var body: some View {
        VStack(spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 17) {
                    if isWheel { wheelCard } else { triggerCard }
                    stepsCard
                }
                .padding(20)
            }
            Divider()
            HStack {
                Button {
                    confirmRemoval = true
                } label: {
                    Label("Elimina", systemImage: "trash")
                }
                .confirmationDialog("Eliminare questa assegnazione?", isPresented: $confirmRemoval) {
                    Button("Elimina assegnazione", role: .destructive) {
                        controls.removeBinding(binding.id)
                    }
                }
                Spacer()
                Label("Salvataggio automatico", systemImage: "checkmark")
                    .font(.caption)
                    .foregroundColor(.secondary)
                Button {
                    Task { await controls.run(binding, activation: activation, testing: true) }
                } label: {
                    Label("Prova", systemImage: "play.fill")
                }
                .buttonStyle(.borderedProminent)
                .disabled(steps.isEmpty || controls.running)
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 12)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private var triggerCard: some View {
        VStack(alignment: .leading, spacing: 11) {
            TextField("Nome dell’assegnazione", text: $binding.name)
                .font(.title3.weight(.semibold))
                .textFieldStyle(.roundedBorder)
            HStack {
                Label(binding.button.map(MouseBinding.buttonName) ?? "Da rilevare sul mouse", systemImage: "computermouse")
                Spacer()
                Button(controls.learning == binding.id ? "Annulla rilevamento" : "Rileva tasto") {
                    controls.refreshConnection()
                    if controls.learning == binding.id {
                        controls.learning = nil
                    } else {
                        controls.learning = binding.id
                        controls.report("Premi e rilascia il tasto del mouse da assegnare.")
                    }
                }
                .disabled(!controls.connected || !controls.listening)
            }
            HStack {
                Picker("Modificatore", selection: $binding.modifier) {
                    ForEach(Modifier.allCases) { Text($0.title).tag($0) }
                }
                .fixedSize()
                Spacer()
                appScope
            }
            if controls.conflict(for: binding) {
                Text("Combinazione già assegnata in questo ambito. Cambia tasto o modificatore.")
                    .font(.caption)
                    .foregroundColor(.orange)
            } else {
                Text(binding.physical == .thumb && binding.button == nil
                    ? "Premi il tasto sotto il pollice. Se macOS lo invia come Tasto 6 si associa da solo, altrimenti prova Rileva tasto."
                    : binding.button == nil && binding.physical != nil
                    ? "Prova Rileva tasto. Il tasto speciale si può assegnare se macOS lo espone."
                    : "L’app in uso riceve anche il clic originale. Se interferisce, scegli un modificatore.")
                    .font(.caption)
                    .foregroundColor(.secondary)
            }
        }
        .padding(14)
        .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 10))
    }

    private var wheelCard: some View {
        let standalone = Binding(
            get: { binding.wheelWithoutClick ?? false },
            set: { binding.wheelWithoutClick = $0 }
        )
        return VStack(alignment: .leading, spacing: 11) {
            HStack {
                Text("Rotellina del pollice").font(.title3.weight(.semibold))
                Spacer()
                appScope
            }
            Picker("Attivazione", selection: standalone) {
                Text("Con rotella centrale premuta").tag(false)
                Text("Rotellina da sola").tag(true)
            }
            if standalone.wrappedValue {
                Picker("Modificatore", selection: $binding.modifier) {
                    ForEach(Modifier.allCases) { Text($0.title).tag($0) }
                }
                .fixedSize()
                if binding.appID != nil {
                    Toggle("Solo sulla barra in alto", isOn: Binding(
                        get: { binding.wheelAtWindowTop ?? false },
                        set: { binding.wheelAtWindowTop = $0 }
                    ))
                }
            }
            Toggle("Inverti sinistra e destra", isOn: Binding(
                get: { binding.reverseWheel ?? false },
                set: { binding.reverseWheel = $0 }
            ))
            Text(standalone.wrappedValue && binding.appID != nil && binding.wheelAtWindowTop == true
                 ? "Porta il puntatore sulla barra in alto nella finestra attiva. Nella pagina la rotellina scorre in orizzontale."
                 : "Gira la rotellina per controllare il verso. L’app in uso può ricevere anche lo scorrimento originale.")
                .font(.caption)
                .foregroundColor(.secondary)
            if let wheel = controls.lastWheel {
                Text("Ultima rotazione rilevata: \(wheel.title)")
                    .font(.caption)
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 10))
    }

    private var appScope: some View {
        Menu {
            Button("Tutte le app") {
                binding.appID = nil
                binding.appName = nil
            }
            Button("Scegli un’app…") { chooseApp() }
        } label: {
            Label(binding.appName ?? "Tutte le app", systemImage: "square.on.square")
        }
        .fixedSize()
    }

    private var stepsCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            Picker("Quando", selection: $activation) {
                ForEach(modes) { variant in
                    Text(variant.title).tag(variant)
                }
            }
            .labelsHidden()
            .pickerStyle(.segmented)
            Text(isWheel ? "La macro parte quando giri la rotellina nel verso scelto." : activation.hint)
                .font(.caption)
                .foregroundColor(.secondary)
            HStack {
                Text("Azioni della macro").font(.headline)
                Spacer()
                Menu {
                    ForEach(ActionKind.allCases) { action in
                        Button(action.title) {
                            binding.setActions(steps + [MacroStep(kind: action)], for: activation)
                        }
                    }
                } label: {
                    Label("Aggiungi azione", systemImage: "plus")
                }
                .fixedSize()
            }
            if steps.isEmpty {
                Text(activation == .tap
                    ? "Azione originale. Aggiungi un’azione per il clic breve."
                    : "Nessuna macro per questo gesto. Scegli Aggiungi azione.")
                    .foregroundColor(.secondary)
                    .padding(.vertical, 8)
            }
            ForEach(Array(steps.enumerated()), id: \.element.id) { index, step in
                StepEditor(controls: controls, step: stepValue(step, activation: activation)) {
                    HStack(spacing: 8) {
                        Button { move(step.id, by: -1) } label: { Image(systemName: "chevron.up") }
                            .disabled(index == 0)
                            .help("Sposta prima")
                            .accessibilityLabel("Sposta prima")
                        Button { move(step.id, by: 1) } label: { Image(systemName: "chevron.down") }
                            .disabled(index + 1 == steps.count)
                            .help("Sposta dopo")
                            .accessibilityLabel("Sposta dopo")
                        Button { binding.setActions(steps.filter { $0.id != step.id }, for: activation) } label: { Image(systemName: "minus.circle") }
                            .help("Rimuovi azione")
                            .accessibilityLabel("Rimuovi azione")
                    }
                    .buttonStyle(.borderless)
                }
            }
        }
    }

    private func move(_ step: UUID, by offset: Int) {
        var reordered = steps
        guard let index = reordered.firstIndex(where: { $0.id == step }),
              reordered.indices.contains(index + offset) else { return }
        reordered.swapAt(index, index + offset)
        binding.setActions(reordered, for: activation)
    }

    private func stepValue(_ snapshot: MacroStep, activation mode: Activation) -> Binding<MacroStep> {
        Binding(
            get: { binding.actions(for: mode).first(where: { $0.id == snapshot.id }) ?? snapshot },
            set: { update in
                var actions = binding.actions(for: mode)
                if let index = actions.firstIndex(where: { $0.id == update.id }) {
                    actions[index] = update
                    binding.setActions(actions, for: mode)
                }
            }
        )
    }

    private func chooseApp() {
        NSApplication.shared.activate(ignoringOtherApps: true)
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.applicationBundle]
        panel.directoryURL = URL(fileURLWithPath: "/Applications", isDirectory: true)
        panel.prompt = "Usa app"
        guard panel.runModal() == .OK, let url = panel.url,
              let bundleID = Bundle(url: url)?.bundleIdentifier else { return }
        binding.appID = bundleID
        binding.appName = FileManager.default.displayName(atPath: url.path)
    }
}

private struct StepEditor<Trailing: View>: View {
    @ObservedObject var controls: MouseControls
    @Binding var step: MacroStep
    @ViewBuilder var trailing: () -> Trailing

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Picker("Azione", selection: $step.kind) {
                    ForEach(ActionKind.allCases) { Text($0.title).tag($0) }
                }
                .labelsHidden()
                .onChange(of: step.kind) { _ in step.argument = "" }
                Spacer()
                trailing()
            }
            switch step.kind {
            case .application, .folder:
                HStack {
                    Text(step.argument.isEmpty ? "Nessuna risorsa selezionata" : step.argument)
                        .lineLimit(1).truncationMode(.middle).foregroundColor(.secondary)
                    Spacer()
                    Button("Scegli…") { chooseResource() }
                }
            case .website:
                TextField("https://esempio.it", text: $step.argument)
                    .textFieldStyle(.roundedBorder)
                    .accessibilityLabel("Indirizzo del sito")
            case .shortcut:
                HStack {
                    TextField("Nome del comando rapido", text: $step.argument).textFieldStyle(.roundedBorder)
                    Button(controls.loadingShortcuts ? "Caricamento…" : "Carica elenco") {
                        Task { await controls.fetchShortcuts() }
                    }
                    .disabled(controls.loadingShortcuts)
                    if !controls.shortcutNames.isEmpty {
                        Menu("Scegli") {
                            ForEach(controls.shortcutNames, id: \.self) { name in
                                Button(name) { step.argument = name }
                            }
                        }
                        .fixedSize()
                    }
                }
            case .wait:
                Stepper(value: $step.delay, in: 0.1...10, step: 0.1) {
                    Text("\(step.delay.formatted(.number.precision(.fractionLength(1)))) s")
                }
            default:
                EmptyView()
            }
        }
        .padding(10)
        .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 8))
    }

    private func chooseResource() {
        NSApplication.shared.activate(ignoringOtherApps: true)
        let panel = NSOpenPanel()
        panel.prompt = "Aggiungi"
        if step.kind == .folder {
            panel.canChooseDirectories = true
            panel.canChooseFiles = false
        } else {
            panel.allowedContentTypes = [.applicationBundle]
            panel.directoryURL = URL(fileURLWithPath: "/Applications", isDirectory: true)
        }
        if panel.runModal() == .OK, let url = panel.url {
            step.argument = url.path
        }
    }
}

private struct MotionEditor: View {
    @ObservedObject var controls: MouseControls
    @State private var pointer = 0.75
    @State private var scroll = 0.35

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                Text("Velocità del mouse").font(.title3.weight(.semibold))
                Text("Regolazioni macOS per l’MX Master 3S Bluetooth, valide nella sessione corrente.")
                    .foregroundColor(.secondary)
                speed("Puntatore", systemImage: "cursorarrow", value: $pointer, applied: controls.pointer, command: "cursore")
                speed("Scorrimento", systemImage: "arrow.up.and.down", value: $scroll, applied: controls.scroll, command: "scroll")
                Button("Rileggi i valori") { Task { await controls.readMotion() } }
                    .disabled(controls.adjusting)
                zoomControls
                wheelControls
                systemControls
            }
            .frame(maxWidth: 650, alignment: .leading)
            .padding(22)
            .frame(maxWidth: .infinity)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .task { await controls.readMotion() }
        .onChange(of: controls.pointer) { if let value = $0 { pointer = value } }
        .onChange(of: controls.scroll) { if let value = $0 { scroll = value } }
    }

    @ViewBuilder private var zoomControls: some View {
        Divider()
        Text("Zoom con la rotella").font(.headline)
        Text("In Accessibilità → Zoom abilita il gesto di scorrimento con modificatore Ctrl. Tieni premuto il laterale Avanti e gira la rotella principale.")
            .foregroundColor(.secondary)
        Button("Apri Zoom di macOS") {
            if let url = URL(string: "x-apple.systempreferences:com.apple.preference.universalaccess?Seeing_Zoom") {
                NSWorkspace.shared.open(url)
            }
        }
    }

    @ViewBuilder private var wheelControls: some View {
        Divider()
        Toggle("Accordi con la rotella principale", isOn: Binding(
            get: { controls.settings.mouseChords != false },
            set: { controls.settings.mouseChords = $0 }
        ))
        Text("Destro e rotella cambiano app. Laterale Indietro e rotella regolano il volume. Con Indietro premuto puoi fare clic sulla rotella per il muto.")
            .foregroundColor(.secondary)
        if controls.settings.enabled && controls.settings.mouseChords != false && !controls.chordMonitorReady && !controls.flow.remote {
            Text("Il volume è disponibile con le uscite audio regolabili. Per cambiare app o usare lo zoom con i tasti del mouse, autorizza MX Control in Accessibilità e Monitoraggio input.")
                .foregroundColor(.secondary)
            HStack {
                Button("Apri Accessibilità") { openPrivacy("Privacy_Accessibility") }
                Button("Apri Monitoraggio input") { openPrivacy("Privacy_ListenEvent") }
                Button("Rileva di nuovo") { controls.refreshInputServices() }
            }
        }
        Toggle("MagSpeed premuto a lungo per passare a Windows (canale 2)", isOn: Binding(
            get: { controls.settings.modeSwitch != false },
            set: { controls.settings.modeSwitch = $0 }
        ))
        Text(controls.modeStatus).foregroundColor(.secondary)
        if controls.settings.modeSwitch != false && controls.modeStatus.contains("Monitoraggio input") {
            Text("Puoi cambiare canale con Easy-Switch sotto il mouse o usare Flow per passare al PC.")
                .foregroundColor(.secondary)
            Button("Apri Monitoraggio input") { openPrivacy("Privacy_ListenEvent") }
        }
    }

    @ViewBuilder private var systemControls: some View {
        Divider()
        Text("Avvio in background").font(.headline)
        Toggle("Avvia automaticamente all’accesso", isOn: Binding(
            get: { controls.settings.launchAtLogin != false },
            set: { controls.setLaunchAtLogin($0) }
        ))
        Text(controls.launchAtLoginStatus.isEmpty
             ? "MX Control si avvia nella barra dei menu senza comparire nel Dock e continua a funzionare in background quando chiudi questa finestra."
             : controls.launchAtLoginStatus)
            .foregroundColor(controls.launchAtLoginStatus.isEmpty ? .secondary : .orange)
    }

    private func openPrivacy(_ pane: String) {
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?\(pane)") {
            NSWorkspace.shared.open(url)
        }
    }

    private func speed(_ title: String, systemImage: String, value: Binding<Double>, applied: Double?, command: String) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Label(title, systemImage: systemImage).font(.headline)
            HStack {
                Slider(value: value, in: 0...3) { Text(title) }
                    .labelsHidden()
                Text(value.wrappedValue.formatted(.number.precision(.fractionLength(2))))
                    .monospacedDigit()
                    .frame(width: 47)
                Button("Applica") { Task { await controls.setMotion(command, value.wrappedValue) } }
                    .disabled(applied == nil || controls.adjusting)
            }
            if let applied {
                Text("Attuale \(applied.formatted(.number.precision(.fractionLength(2))))")
                    .font(.caption)
                    .foregroundColor(.secondary)
            }
        }
        .padding(14)
        .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 10))
    }
}
