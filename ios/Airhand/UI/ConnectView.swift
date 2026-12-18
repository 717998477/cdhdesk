import SwiftUI
import UIKit

extension ExtensionResolution {
    /// nativeBounds 始终按竖屏报告，按当前屏幕方向排列宽高。
    @MainActor static func localScreen(_ display: UIScreen? = nil) -> Self {
        let screen = display ?? UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow?.screen }.first ?? UIScreen.main
        let px = screen.nativeBounds.size
        return Self(width: Int(px.width), height: Int(px.height)).oriented(screen.bounds.width > screen.bounds.height)
    }
}

struct ExtensionOrientationPicker: View {
    @Binding var selection: ExtensionOrientation

    var body: some View {
        Picker(L.t("extension_orientation"), selection: $selection) {
            ForEach(ExtensionOrientation.allCases, id: \.self) { mode in
                Text(L.t("extension_\(mode.rawValue)")).tag(mode)
            }
        }
        .pickerStyle(.segmented)
    }
}

/// 首页（远程）：输入 6 位控制码，或者从“我的设备”里点一下就连
struct ConnectView: View {
    @Bindable var app: AppModel
    @State private var digits = ""
    @FocusState private var focused: Bool
    @State private var renaming: SavedDevice?
    @State private var newName = ""
    @State private var deleting: SavedDevice?
    @State private var closingTerminal: TerminalSession?
    @State private var matchScreen = true
    @State private var localOrientation = ExtensionOrientation.follow
    @State private var measuredScreen: ExtensionResolution?
    @State private var followCustom = false
    @State private var width = ""
    @State private var height = ""
    @State private var sizeError = false

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    header
                    if app.settings.server.trimmingCharacters(in: .whitespaces).isEmpty {
                        setupCard
                    }
                    if let s = app.session, s.phase == .live, !app.showingSession {
                        liveCard(s)
                    }
                    ForEach(app.terminals, id: \.code) { t in
                        if Self.showsCard(t), !app.showingTerminal { terminalCard(t) }
                    }
                    codeCard
                    devices
                }
                .padding(.horizontal, 20)
                .padding(.bottom, 32)
                .frame(maxWidth: 640)
                .frame(maxWidth: .infinity)
            }
            .scrollDismissesKeyboard(.interactively)
            .background(background)
            .toolbar(.hidden, for: .navigationBar)
        }
        .onGeometryChange(for: CGSize.self) { $0.size } action: { _ in measuredScreen = screenResolution }
        .alert(L.t("rename"), isPresented: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } })) {
            TextField(L.t("device_name_placeholder"), text: $newName)
            Button(L.t("save")) {
                if let d = renaming { app.devices.rename(d.code, to: newName) }
                renaming = nil
            }
            Button(L.t("cancel"), role: .cancel) { renaming = nil }
        }
        .confirmationDialog(L.t("device_delete_title"), isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
                            titleVisibility: .visible, presenting: deleting) { d in
            Button(L.t("delete"), role: .destructive) { delete(d) }
        } message: { d in
            Text(L.t("device_delete_text", d.title))
        }
        .confirmationDialog(L.t("disconnect_title"),
                            isPresented: Binding(get: { closingTerminal != nil }, set: { if !$0 { closingTerminal = nil } }),
                            titleVisibility: .visible, presenting: closingTerminal) { t in
            Button(L.t("disconnect")) { app.closeTerminal(t) }
        } message: { t in
            Text(L.t("terminal_close_all_text", t.hostName, t.tabs.count))
        }
    }

    /// 终端还开着（连着或者在重连）：首页上显示它的卡片，点一下回去
    private static func showsCard(_ t: TerminalSession) -> Bool {
        switch t.phase {
        case .live, .reconnecting, .ended: return true
        case .waitingHost: return t.presented
        default: return false
        }
    }

    private var background: some View {
        ZStack(alignment: .top) {
            Theme.bg.ignoresSafeArea()
            RadialGradient(colors: [Theme.c1.opacity(0.35), .clear], center: .topLeading, startRadius: 0, endRadius: 420)
                .ignoresSafeArea()
            RadialGradient(colors: [Theme.c3.opacity(0.16), .clear], center: .topTrailing, startRadius: 0, endRadius: 360)
                .ignoresSafeArea()
        }
    }

    private var header: some View {
        HStack(alignment: .center) {
            HStack(spacing: 10) {
                Image("Logo").resizable().frame(width: 34, height: 34).clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
                Text("Airhand").font(.system(size: 28, weight: .bold, design: .rounded)).foregroundStyle(Theme.text)
            }
            Spacer()
            ServerPill(app: app)
        }
        .padding(.top, 12)
    }

    private var setupCard: some View {
        Card {
            VStack(alignment: .leading, spacing: 10) {
                Label(L.t("setup_server_title"), systemImage: "server.rack").font(.headline).foregroundStyle(Theme.text)
                Text(L.t("setup_server_body")).font(.subheadline).foregroundStyle(Theme.sub)
                Button(L.t("go_settings")) { app.tab = .settings }.buttonStyle(SecondaryButtonStyle(tint: Theme.c3))
            }
        }
    }

    private func liveCard(_ s: RemoteSession) -> some View {
        Button { app.showingSession = true } label: {
            HStack(spacing: 12) {
                DeviceIcon(os: s.os, size: 40)
                VStack(alignment: .leading, spacing: 2) {
                    Text(s.hostName).font(.headline).foregroundStyle(.white)
                    Text(L.t(s.viewOnly ? "view_only" : s.extensionSize != nil ? "extension_mode" : "session_live_card"))
                        .font(.caption).foregroundStyle(.white.opacity(0.8))
                }
                Spacer()
                Image(systemName: "arrow.up.left.and.arrow.down.right").foregroundStyle(.white)
            }
            .padding(14)
            .background(Theme.gradient, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        }
        .buttonStyle(.plain)
    }

    /// 终端还开着：点一下回到终端，右边的 × 断开连接并保留终端（先问一下）
    private func terminalCard(_ t: TerminalSession) -> some View {
        Button { app.showTerminal(t) } label: {
            HStack(spacing: 12) {
                Image(systemName: "terminal").font(.title2).foregroundStyle(.white).frame(width: 40, height: 40)
                VStack(alignment: .leading, spacing: 2) {
                    Text(t.hostName).font(.headline).foregroundStyle(.white)
                    Text(terminalStatus(t)).font(.caption).foregroundStyle(.white.opacity(0.8))
                }
                Spacer()
                Button { closingTerminal = t } label: {
                    Image(systemName: "xmark.circle.fill").font(.title3).foregroundStyle(.white.opacity(0.85))
                        .frame(width: 40, height: 40).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(L.t("terminal_disconnect"))
            }
            .padding(14)
            .background(Theme.gradient, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        }
        .buttonStyle(.plain)
    }

    private func terminalStatus(_ t: TerminalSession) -> String {
        switch t.phase {
        case .ended: return L.t("session_ended")
        case .waitingHost, .reconnecting: return L.t("session_reconnecting")
        default: return L.t("terminal_live_card", t.tabs.count)
        }
    }

    // ── 控制码 ──

    private var connecting: Bool { app.connectingCode != nil && app.connectingCode == Code.parse(digits) }
    private var connectingTerminal: Bool { app.connectingTerminalCode != nil && app.connectingTerminalCode == Code.parse(digits) }

    private var screenResolution: ExtensionResolution { .localScreen() }

    private func chosenSize(_ screen: ExtensionResolution) -> ExtensionResolution {
        if matchScreen { return screen.selecting(localOrientation, screen: screen) }
        let size = ExtensionResolution(width: Int(width) ?? 0, height: Int(height) ?? 0, follow: followCustom)
        return followCustom ? size.oriented(screen.landscape) : size
    }

    private func setCustom(_ size: ExtensionResolution) {
        width = String(size.width)
        height = String(size.height)
        followCustom = size.follow
        sizeError = false
    }

    private func presetTitle(_ size: ExtensionResolution, screen: ExtensionResolution) -> String {
        var text = "\(size.width) × \(size.height)"
        if size.width != size.height { text += " · " + L.t(size.landscape ? "extension_landscape" : "extension_portrait") }
        if size == screen.oriented(size.landscape) { text += " · " + L.t("extension_native") }
        return text
    }

    private var resolutionFields: some View {
        let screen = measuredScreen ?? screenResolution
        let size = chosenSize(screen)
        return VStack(alignment: .leading, spacing: 8) {
            Text(L.t("extension_resolution")).font(.subheadline.weight(.medium))
            Picker(L.t("extension_resolution"), selection: $matchScreen) {
                Text(L.t("extension_local")).tag(true)
                Text(L.t("extension_custom")).tag(false)
            }
            .pickerStyle(.segmented)
            .onChange(of: matchScreen) {
                if !matchScreen && width.isEmpty && height.isEmpty {
                    let local = screen.selecting(localOrientation, screen: screen)
                    setCustom(local.valid ? ExtensionResolution(width: local.width, height: local.height) : screen.presets.first ?? screen)
                }
                sizeError = false
            }
            if matchScreen {
                Text(verbatim: "\(size.width) × \(size.height) px").monospacedDigit().font(.footnote)
            } else {
                if !screen.presets.isEmpty {
                    Menu(L.t("extension_presets")) {
                        ForEach(screen.presets, id: \.self) { preset in
                            Button(presetTitle(preset, screen: screen)) { setCustom(preset) }
                        }
                    }
                }
                HStack(spacing: 12) {
                    dimension("extension_width", value: $width, shown: size.width, size: size)
                    dimension("extension_height", value: $height, shown: size.height, size: size)
                }
            }
            if size.valid && size.width != size.height {
                ExtensionOrientationPicker(selection: Binding(get: { size.orientation }, set: { mode in
                    if matchScreen { localOrientation = mode }
                    else { setCustom(size.selecting(mode, screen: screen)) }
                }))
            }
            Text(L.t(sizeError ? "extension_invalid" : "extension_off"))
                .font(.footnote).foregroundStyle(sizeError ? Theme.bad : Theme.sub)
        }
    }

    private func dimension(_ label: String, value: Binding<String>, shown: Int, size: ExtensionResolution) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(L.t(label)).font(.caption)
            TextField(L.t(label), text: Binding(get: { followCustom ? String(shown) : value.wrappedValue }, set: { text in
                if followCustom { setCustom(ExtensionResolution(width: size.width, height: size.height)) }
                value.wrappedValue = text
                sizeError = false
            })).keyboardType(.numberPad).textFieldStyle(.roundedBorder)
        }
    }

    private var codeCard: some View {
        Card(padding: 20) {
            VStack(alignment: .leading, spacing: 16) {
                VStack(alignment: .leading, spacing: 4) {
                    Text(L.t("connect_title")).font(.title3.weight(.bold)).foregroundStyle(Theme.text)
                    Text(L.t("connect_hint")).font(.subheadline).foregroundStyle(Theme.sub)
                }
                VStack(spacing: 6) {
                    HStack(spacing: 6) {
                        modeButton("control")
                        modeButton("view_only", viewOnly: true)
                    }
                    HStack(spacing: 6) {
                        modeButton("extension_mode", extend: true)
                        modeButton("terminal", terminal: true)
                    }
                }
                if app.settings.preferExtension {
                    resolutionFields
                } else if app.settings.preferViewOnly || app.settings.preferTerminal {
                    Text(L.t(app.settings.preferViewOnly ? "view_only_hint" : "terminal_connect_hint"))
                        .font(.footnote).foregroundStyle(Theme.sub).fixedSize(horizontal: false, vertical: true)
                }
                CodeBoxes(digits: digits, focused: focused, error: app.connectError != nil)
                    .contentShape(Rectangle())
                    .onTapGesture { focused = true }
                    .overlay {
                        TextField("", text: $digits)
                            .keyboardType(.numberPad)
                            .textContentType(.oneTimeCode)
                            .focused($focused)
                            .opacity(0.01)
                            .onChange(of: digits) { _, v in onDigits(v) }
                    }
                if let e = app.connectError {
                    Label(e, systemImage: "exclamationmark.circle.fill")
                        .font(.footnote).foregroundStyle(Theme.bad)
                        .fixedSize(horizontal: false, vertical: true)
                        .transition(.opacity)
                }
                HStack(spacing: 10) {
                    PasteButton(payloadType: String.self) { strings in
                        guard let code = strings.lazy.compactMap({ Code.find($0) }).first else {
                            DispatchQueue.main.async { app.show(L.t("connect_no_code_in_clipboard")) }
                            return
                        }
                        DispatchQueue.main.async { digits = code }
                    }
                    .labelStyle(.titleAndIcon)
                    .buttonBorderShape(.roundedRectangle(radius: 12))
                    .tint(Theme.cardHi)
                    Spacer()
                    if app.settings.preferExtension, Code.parse(digits) != nil, !connecting {
                        Button(L.t("connect")) { submit() }
                    }
                }
            }
        }
        .animation(.easeInOut(duration: 0.2), value: app.connectError)
    }

    /// 输满控制码、粘贴控制码时按实心按钮连接。
    private func modeButton(_ label: String, terminal: Bool = false, viewOnly: Bool = false, extend: Bool = false) -> some View {
        let primary = app.settings.preferTerminal == terminal && app.settings.preferViewOnly == viewOnly && app.settings.preferExtension == extend
        let busy = terminal ? connectingTerminal : connecting && app.session?.requestedViewOnly == viewOnly && (app.session?.extensionSize != nil) == extend
        return Button {
            if busy {
                if terminal {
                    if let t = app.terminals.first(where: { $0.code == app.connectingTerminalCode }) { app.closeTerminal(t) }
                } else { app.closeSession() }
                return
            }
            var settings = app.settings
            settings.preferTerminal = terminal
            settings.preferViewOnly = viewOnly
            settings.preferExtension = extend
            app.settings = settings
            if extend && !primary { focused = false; return }
            if Code.parse(digits) != nil { submit() } else { focused = true }
        } label: {
            if busy {
                ProgressView().tint(primary ? .white : Theme.c3).accessibilityLabel(L.t("connecting"))
            } else {
                Text(L.t(label)).lineLimit(1).minimumScaleFactor(0.7)
            }
        }
        .buttonStyle(ModeButtonStyle(primary: primary, enabled: Code.parse(digits) != nil))
    }

    private func onDigits(_ v: String) {
        let clean = String(v.filter { $0.isASCII && $0.isNumber }.prefix(6))
        if clean != v { digits = clean; return }
        if app.connectError != nil { app.connectError = nil }
        if clean.count == 6 { submit() }
    }

    private func submit() {
        guard let code = Code.parse(digits) else {
            if digits.count == 6 { app.connectError = L.t("problem_invalid_code") }
            return
        }
        focused = false
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
        if app.settings.preferTerminal { openTerminal(code) } else { openDevice(code) }
    }

    private func openDevice(_ code: String) {
        if app.settings.preferExtension {
            let size = chosenSize(screenResolution)
            guard size.valid else { sizeError = true; return }
            app.connect(code: code, extensionSize: size)
        } else {
            app.connect(code: code)
        }
    }

    private func openTerminal(_ code: String) {
        app.openTerminal(code: code)
    }

    // ── 我的设备 ──

    private var devices: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionTitle(text: L.t("my_devices"))
            if app.devices.list.isEmpty {
                Card {
                    HStack(spacing: 12) {
                        Image(systemName: "sparkles.tv").font(.title2).foregroundStyle(Theme.faint)
                        Text(L.t("my_devices_empty")).font(.subheadline).foregroundStyle(Theme.sub)
                    }
                }
            } else {
                ForEach(app.devices.list) { d in
                    DeviceRow(app: app, device: d, openDevice: openDevice, openTerminal: openTerminal)
                        .contextMenu {
                            Button { openTerminal(d.code) } label: { Label(L.t("terminal_open"), systemImage: "terminal") }
                            if d.os == .windows || d.os == .mac {
                                Toggle(L.t("device_auto_privacy"), isOn: Binding(
                                    get: { d.autoPrivacy == true },
                                    set: { app.devices.setAutoPrivacy(d.code, on: $0) }
                                ))
                            }
                            Button { newName = d.title; renaming = d } label: { Label(L.t("rename"), systemImage: "pencil") }
                            Button {
                                UIPasteboard.general.string = Code.format(d.code)
                                app.show(L.t("copied"))
                            } label: { Label(L.t("copy_code"), systemImage: "doc.on.doc") }
                            Button(role: .destructive) { deleting = d } label: { Label(L.t("delete"), systemImage: "trash") }
                        }
                }
            }
        }
    }

    private func delete(_ d: SavedDevice) {
        if app.session?.code == d.code { app.closeSession() }
        if let t = app.terminals.first(where: { $0.code == d.code }) { app.closeTerminal(t) }
        app.devices.remove(d.code)
        app.show(L.t("device_deleted", d.title), action: L.t("undo")) { app.devices.restore(d) }
    }
}

/// 6 个数字格子
struct CodeBoxes: View {
    let digits: String
    let focused: Bool
    let error: Bool

    var body: some View {
        HStack(spacing: 8) {
            ForEach(0..<6, id: \.self) { i in
                let ch = i < digits.count ? String(digits[digits.index(digits.startIndex, offsetBy: i)]) : ""
                let active = focused && i == min(digits.count, 5)
                ZStack {
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .fill(Theme.cardHi)
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .stroke(error ? Theme.bad.opacity(0.8) : (active ? Theme.c2 : Theme.stroke), lineWidth: active || error ? 2 : 1)
                    Text(ch).font(.system(size: 26, weight: .semibold, design: .rounded)).monospacedDigit().foregroundStyle(Theme.text)
                    if active && ch.isEmpty {
                        RoundedRectangle(cornerRadius: 1).fill(Theme.c3).frame(width: 2, height: 24)
                            .modifier(Blink())
                    }
                }
                .frame(height: 58)
                if i == 2 { Spacer().frame(width: 6) }
            }
        }
    }
}

private struct Blink: ViewModifier {
    @State private var on = true
    func body(content: Content) -> some View {
        content.opacity(on ? 1 : 0).onAppear {
            withAnimation(.easeInOut(duration: 0.55).repeatForever()) { on = false }
        }
    }
}

/// 与服务器的连接状态
struct ServerPill: View {
    let app: AppModel

    var body: some View {
        switch app.controller.server {
        case .connected: StatusPill(color: Theme.good, text: L.t("server_online"))
        case .connecting: StatusPill(color: Theme.warn, text: L.t("server_connecting"), spinning: true)
        case .disconnected: StatusPill(color: Theme.bad, text: L.t("server_offline"))
        }
    }
}

/// 首页的连接方式：输满控制码时用的那种是实心的（渐变），其余是描边的
private struct ModeButtonStyle: ButtonStyle {
    var primary: Bool
    var enabled: Bool

    func makeBody(configuration: Configuration) -> some View {
        let shape = RoundedRectangle(cornerRadius: 16, style: .continuous)
        return configuration.label
            .font(.headline)
            .foregroundStyle(primary ? Color.white : Theme.text)
            .frame(maxWidth: .infinity, minHeight: 52)
            .background(Theme.gradient.opacity(primary ? (enabled ? 1 : 0.35) : 0), in: shape)
            .background(Theme.cardHi, in: shape)
            .overlay(shape.stroke(Theme.c2.opacity(primary ? 0 : 0.6)))
            .opacity(!primary && !enabled ? 0.6 : 1)
            .scaleEffect(configuration.isPressed ? 0.98 : 1)
            .animation(.spring(duration: 0.2), value: configuration.isPressed)
    }
}

/// “我的设备”里的一行：点一下按当前的画面模式连接，右边的终端图标只开终端（不传画面）
struct DeviceRow: View {
    let app: AppModel
    let device: SavedDevice
    var openDevice: (String) -> Void
    var openTerminal: (String) -> Void = { _ in }

    private var session: RemoteSession? { app.session?.code == device.code ? app.session : nil }
    private var terminal: TerminalSession? { app.terminals.first(where: { $0.code == device.code }) }

    private var terminalWaiting: Bool {
        if let terminal, !terminal.presented, case .waitingHost = terminal.phase { return true }
        return false
    }

    private var waiting: Bool {
        if case .waitingHost = session?.phase { return true }
        return terminalWaiting
    }

    private var connecting: Bool { app.connectingCode == device.code || app.connectingTerminalCode == device.code }

    var body: some View {
        Button {
            if waiting { return }
            openDevice(device.code)
        } label: {
            HStack(spacing: 14) {
                DeviceIcon(os: device.os)
                VStack(alignment: .leading, spacing: 3) {
                    Text(device.title).font(.headline).foregroundStyle(Theme.text).lineLimit(1)
                    if waiting {
                        Text(L.t("device_waiting")).font(.caption).foregroundStyle(Theme.warn)
                    } else {
                        Text([Code.format(device.code), device.hostOs, relativeTime(device.lastConnected)]
                            .filter { !$0.isEmpty }.joined(separator: " · "))
                            .font(.caption).foregroundStyle(Theme.sub).lineLimit(1)
                    }
                }
                Spacer(minLength: 8)
                if connecting {
                    ProgressView().tint(Theme.c3)
                } else if waiting {
                    Button(L.t("cancel")) {
                        if terminalWaiting, let terminal { app.closeTerminal(terminal) } else { app.closeSession() }
                    }
                    .buttonStyle(SecondaryButtonStyle(tint: Theme.sub))
                } else {
                    Button { openTerminal(device.code) } label: {
                        Image(systemName: "terminal").font(.body.weight(.semibold)).foregroundStyle(Theme.c3)
                            .frame(width: 40, height: 40).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(L.t("terminal_open"))
                    Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(Theme.faint)
                }
            }
            .padding(14)
            .background(Theme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(waiting ? Theme.warn.opacity(0.4) : Theme.stroke))
        }
        .buttonStyle(.plain)
    }
}

/// 输入配对码（对方要求配对、或者对方的身份变了）
struct PairingSheet: View {
    let app: AppModel
    let request: AppModel.PairingRequest
    @State private var code = ""
    @FocusState private var focused: Bool
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            HStack {
                Text(L.t("pairing_title")).font(.title2.weight(.bold)).foregroundStyle(Theme.text)
                Spacer()
                Button { dismiss() } label: { Image(systemName: "xmark.circle.fill").font(.title2).foregroundStyle(Theme.faint) }
            }
            Label(Messages.problem(request.problem), systemImage: request.problem.kind == "hostKeyChanged" ? "exclamationmark.shield.fill" : "lock.shield.fill")
                .font(.subheadline)
                .foregroundStyle(request.problem.kind == "pairingRequired" ? Theme.sub : Theme.warn)
                .fixedSize(horizontal: false, vertical: true)
            CodeBoxes(digits: code, focused: focused, error: false)
                .contentShape(Rectangle())
                .onTapGesture { focused = true }
                .overlay {
                    TextField("", text: $code).keyboardType(.numberPad).textContentType(.oneTimeCode).focused($focused).opacity(0.01)
                        .onChange(of: code) { _, v in
                            let c = String(v.filter { $0.isASCII && $0.isNumber }.prefix(6))
                            if c != v { code = c } else if c.count == 6 { submit() }
                        }
                }
            Text(L.t("pairing_hint")).font(.footnote).foregroundStyle(Theme.sub)
            Button(L.t("connect")) { submit() }
                .buttonStyle(PrimaryButtonStyle(enabled: code.count == 6))
                .disabled(code.count != 6)
            Spacer()
        }
        .padding(24)
        .background(Theme.bg.ignoresSafeArea())
        .onAppear { focused = true }
    }

    private func submit() {
        guard code.count == 6 else { return }
        dismiss()
        if request.terminal {
            app.openTerminal(code: request.code, pairing: code)
        } else {
            app.connect(code: request.code, pairing: code, viewOnly: request.viewOnly, extensionSize: request.extensionSize)
        }
    }
}
