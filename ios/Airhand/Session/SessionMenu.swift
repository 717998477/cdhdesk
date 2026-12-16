import SwiftUI
import UIKit

struct SessionMenuActions {
    var closeMenu: () -> Void
    var keyboard: () -> Void
    var fit: () -> Void
    var rotate: (() -> Void)?
    var files: () -> Void
    var mode: (String) -> Void
    var editGame: (GameLayout) -> Void
    var tips: () -> Void
    var disconnect: () -> Void
    var minimize: () -> Void
}

/// 远程画面的菜单（从画面边上的圆钮打开）：顶部是对方和连接信息，下面是常用操作和几个子页面
struct SessionMenu: View {
    let app: AppModel
    @Bindable var session: RemoteSession
    let ui: SessionUIState
    let actions: SessionMenuActions

    private var computer: Bool { !session.os.isPhone }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    header
                    if let locked = session.viewOnlyLocked {
                        Toggle(isOn: Binding(get: { session.viewOnly }, set: session.setViewOnly)) {
                            VStack(alignment: .leading, spacing: 4) {
                                Label(L.t("view_only"), systemImage: "eye")
                                Text(locked ? session.viewOnlyLabel : L.t("view_only_hint"))
                                    .font(.footnote).foregroundStyle(Theme.sub)
                            }
                        }
                        .disabled(locked || session.viewOnlyPending || session.phase != .live)
                    }
                    tiles
                    if let size = session.extensionSize, size.width != size.height, session.extensionState == .on {
                        VStack(alignment: .leading, spacing: 8) {
                            Text("\(L.t("extension_orientation")) · \(size.width) × \(size.height) px").font(.subheadline)
                            if session.extensionRotatable {
                                ExtensionOrientationPicker(selection: Binding(
                                    get: { size.orientation }, set: session.setExtensionOrientation
                                ))
                            } else {
                                Text(L.t(session.extensionShared ? "extension_shared" : "extension_update"))
                                    .font(.footnote).foregroundStyle(Theme.sub)
                            }
                        }
                    }
                    pages
                }
                .padding(.horizontal, 18)
                .padding(.vertical, 12)
            }
            .background(Theme.bg.ignoresSafeArea())
            .navigationTitle(session.hostName)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button(action: actions.closeMenu) {
                        Label(L.t("menu_return"), systemImage: "xmark")
                    }
                    .labelStyle(.iconOnly)
                }
            }
        }
        .preferredColorScheme(.dark)
    }

    // ── 顶部 ──

    private var header: some View {
        HStack(spacing: 14) {
            DeviceIcon(os: session.os, size: 48)
            VStack(alignment: .leading, spacing: 4) {
                Text(statsLine).font(.caption).foregroundStyle(Theme.sub).lineLimit(2)
                if let stats = session.stats, let details = routeDetails(stats) {
                    Text(details).font(.caption).foregroundStyle(Theme.sub)
                }
                if session.phase == .live, let code = session.safety {
                    SafetyCodeButton(code: code, remote: session.os).id(code)
                }
            }
            Spacer(minLength: 0)
        }
    }

    private func routeDetails(_ s: Stats) -> String? {
        var parts: [String] = []
        switch s.routeState {
        case "waiting", "punching": parts.append(L.t("route_trying"))
        case "punchFailed": parts.append(L.t("route_punch_failed"))
        case "handshakeFailed": parts.append(L.t("route_handshake_failed"))
        case "relayFaster": parts.append(L.t("route_relay_faster"))
        case "measuring", "standby": parts.append(L.t("route_standby"))
        case "lost": parts.append(L.t("route_lost"))
        case "relayOnly": parts.append(L.t("route_relayOnly"))
        case "noAnswer", "unavailable": parts.append(L.t("route_unavailable"))
        default: break
        }
        if let family = s.family { parts.append("IPv\(family)") }
        if let ms = s.directMs { parts.append(L.t("path_direct") + String(format: " %.1f ms", ms)) }
        if let ms = s.relayMs { parts.append(L.t("path_relayed") + String(format: " %.1f ms", ms)) }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private var statsLine: String {
        var parts: [String] = []
        if session.viewOnly { parts.append(L.t("view_only")) }
        if session.extensionSize != nil { parts.append(L.t("extension_mode")) }
        if let e = session.encoder { parts.append(e.codec.short) }
        if let s = session.stats {
            parts.append("\(Int(s.fps.rounded())) fps")
            if let r = s.rttMs { parts.append(L.t("latency_ms", Int(r.rounded()))) }
            parts.append(s.kbps >= 1000 ? String(format: "%.1f Mbps", s.kbps / 1000) : "\(Int(s.kbps)) kbps")
            if s.width > 0 { parts.append("\(s.width)×\(s.height)") }
            parts.append(s.direct ? L.t("path_direct") : L.t("path_relayed"))
        }
        return parts.isEmpty ? (session.hostOs.isEmpty ? Code.format(session.code) : session.hostOs) : parts.joined(separator: " · ")
    }

    // ── 常用操作 ──

    private var tiles: some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 84), spacing: 10)], spacing: 10) {
            if !session.viewOnly {
                tile("keyboard", L.t("menu_keyboard")) { actions.keyboard() }
            }
            tile(session.audioOn ? "speaker.wave.2.fill" : "speaker.slash", L.t("menu_sound"), on: session.audioOn) {
                session.setAudio(!session.audioOn)
            }
            if let st = session.micState, !session.viewOnly {
                tile(session.micOn ? "mic.fill" : "mic.slash", L.t("menu_mic"), on: session.micOn, dim: st != "ready" && !session.micOn) {
                    session.setMic(!session.micOn)
                }
            }
            if computer && !session.viewOnly {
                tile(ui.effectiveMode == "touch" ? "hand.point.up.left" : "rectangle.and.hand.point.up.left",
                     ui.effectiveMode == "touch" ? L.t("mode_touch") : L.t("mode_trackpad")) {
                    actions.mode(ui.effectiveMode == "touch" ? "trackpad" : "touch")
                }
                tile(session.mouseLock ? "lock.fill" : "lock.open", L.t("menu_mouse_lock"), on: session.mouseLock) {
                    session.mouseLock.toggle()
                }
            }
            tile("arrow.down.right.and.arrow.up.left", L.t("menu_fit")) { actions.fit() }
            if let r = actions.rotate { tile("rotate.right", L.t("menu_rotate"), action: r) }
            if !session.viewOnly {
                tile("doc.badge.arrow.up", L.t("menu_files")) { actions.files() }
            }
            if !session.viewOnly { tile("hand.raised", L.t("menu_help")) { actions.tips() } }
            tile("rectangle.portrait.and.arrow.forward", L.t("menu_minimize")) { actions.minimize() }
            tile("xmark.circle.fill", L.t("disconnect"), tint: Theme.bad) { actions.disconnect() }
        }
    }

    private func tile(_ icon: String, _ title: String, on: Bool = false, dim: Bool = false, tint: Color = Theme.text,
                      action: @escaping () -> Void) -> some View {
        Button {
            UIImpactFeedbackGenerator(style: .light).impactOccurred()
            action()
        } label: {
            VStack(spacing: 8) {
                Image(systemName: icon).font(.system(size: 20, weight: .semibold))
                    .foregroundStyle(on ? .white : tint)
                Text(title).font(.caption.weight(.medium)).foregroundStyle(on ? .white : Theme.sub).lineLimit(1).minimumScaleFactor(0.7)
            }
            .frame(maxWidth: .infinity, minHeight: 74)
            .background {
                RoundedRectangle(cornerRadius: 16, style: .continuous)
                    .fill(on ? AnyShapeStyle(Theme.gradient) : AnyShapeStyle(Theme.card))
            }
            .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(Theme.stroke))
            .opacity(dim ? 0.5 : 1)
        }
        .buttonStyle(.plain)
    }

    // ── 子页面 ──

    private var pages: some View {
        VStack(spacing: 0) {
            if !session.viewOnly {
                NavigationLink { ShortcutsPage(session: session) } label: { row("command", L.t("menu_shortcuts")) }
                Divider().overlay(Theme.stroke).padding(.leading, 50)
            }
            NavigationLink { QualityPage(app: app, session: session) } label: {
                row("sparkles.tv", L.t("menu_quality"), value: Preset.match(session.quality).map { L.t("preset_\($0.rawValue)") })
            }
            if !session.viewOnly {
                Divider().overlay(Theme.stroke).padding(.leading, 50)
                NavigationLink { ClipboardPage(app: app, session: session) } label: { row("doc.on.clipboard", L.t("menu_clipboard")) }
            }
            if session.displays.count > 1 && session.extensionSize == nil {
                Divider().overlay(Theme.stroke).padding(.leading, 50)
                NavigationLink { DisplaysPage(session: session) } label: {
                    row("display.2", L.t("menu_displays"))
                }
            }
            if session.virtualDisplay != nil, !session.viewOnly {
                Divider().overlay(Theme.stroke).padding(.leading, 50)
                NavigationLink { VirtualDisplayPage(session: session) } label: {
                    row("display", L.t("virtual_title"))
                }
            }
            if session.hostMute != nil, !session.viewOnly {
                Divider().overlay(Theme.stroke).padding(.leading, 50)
                Toggle(isOn: Binding(get: { session.hostMute == true }, set: { session.setHostMute($0) })) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text(L.t("host_mute")).foregroundStyle(Theme.text)
                        Text(L.t(session.hostMuteFailed ? "host_mute_failed" : "host_mute_desc"))
                            .font(.footnote).foregroundStyle(Theme.sub)
                    }
                }
                .padding(.horizontal, 16).padding(.vertical, 12)
            }
            // 防窥模式：对方（Windows、Mac）说了它的状态才有；点开是开关和说明（开不了时写着为什么）
            if let p = session.privacyState, !session.viewOnly {
                Divider().overlay(Theme.stroke).padding(.leading, 50)
                NavigationLink { PrivacyPage(session: session) } label: {
                    row(p.active ? "lock.shield.fill" : "lock.shield", L.t("privacy_toggle"), value: L.t(p.active ? "on" : "off"))
                }
            }
            // 手柄：对方说了它能不能接才有；点开是开关、现在怎么样、这里用过的手柄
            if let g = session.gamepadState, !session.viewOnly {
                Divider().overlay(Theme.stroke).padding(.leading, 50)
                NavigationLink { GamepadPage(session: session) } label: {
                    row("gamecontroller.fill", L.t("gamepads"), value: L.t(session.gamepadEnabled && g == .ready ? "on" : "off"))
                }
            }
            if computer && !session.viewOnly {
                Divider().overlay(Theme.stroke).padding(.leading, 50)
                NavigationLink { GamePage(app: app, session: session, edit: actions.editGame) } label: {
                    row("gamecontroller", L.t("menu_game"), value: app.games.pref(session.code).enabled ? L.t("on") : L.t("off"))
                }
            }
        }
        .background(Theme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(Theme.stroke))
    }

    private func row(_ icon: String, _ title: String, value: String? = nil) -> some View {
        HStack(spacing: 14) {
            Image(systemName: icon).font(.system(size: 17, weight: .semibold)).foregroundStyle(Theme.c3).frame(width: 24)
            Text(title).foregroundStyle(Theme.text)
            Spacer()
            if let value { Text(value).foregroundStyle(Theme.sub).font(.subheadline) }
            Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(Theme.faint)
        }
        .padding(.horizontal, 16)
        .frame(minHeight: 52)
        .contentShape(Rectangle())
    }
}

/// 只显示本端算出的数字，不能把本机的安全码再画到对方一侧，让人误以为已经核对过。
private struct SafetyCodeButton: View {
    let code: String
    let remote: OsKind
    @State private var showingHelp = false

    var body: some View {
        Button { showingHelp = true } label: {
            HStack(spacing: 6) {
                Label(L.t("session_safety", code), systemImage: "shield")
                Image(systemName: "info.circle").accessibilityHidden(true)
            }
            .font(.footnote.weight(.medium)).monospacedDigit()
            .foregroundStyle(Theme.c3)
            .frame(minHeight: 44).contentShape(Rectangle())
        }
        .accessibilityHint(L.t("safety_title"))
        .sheet(isPresented: $showingHelp) {
            NavigationStack {
                ScrollView {
                    VStack(alignment: .leading, spacing: 20) {
                        Text(L.t("safety_intro"))
                        Card {
                            VStack(spacing: 14) {
                                diagram
                                Text(L.t("safety_relay")).font(.footnote).foregroundStyle(Theme.sub)
                            }
                            .frame(maxWidth: .infinity)
                        }
                        Text(L.t("safety_check"))
                        Label(L.t("safety_match"), systemImage: "checkmark.circle.fill").foregroundStyle(Theme.good)
                        Label(L.t("safety_mismatch"), systemImage: "exclamationmark.triangle.fill").foregroundStyle(Theme.warn)
                    }
                    .padding(20)
                    .frame(maxWidth: 560)
                }
                .background(Theme.bg.ignoresSafeArea())
                .navigationTitle(L.t("safety_title"))
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) {
                        Button(L.t("done")) { showingHelp = false }
                    }
                }
            }
            .preferredColorScheme(.dark)
        }
    }

    private var diagram: some View {
        let local = device(UIDevice.current.userInterfaceIdiom == .pad ? "ipad" : "iphone", "settings_this_device", code)
        let peer = device(remote.symbol, "safety_peer", L.t("safety_read_peer"))
        let lock = Label(L.t("safety_encrypted"), systemImage: "lock.fill").font(.caption).foregroundStyle(Theme.good)
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: 16) { local; lock; peer }.fixedSize(horizontal: true, vertical: false)
            VStack(spacing: 16) { local; lock; peer }
        }
    }

    private func device(_ icon: String, _ title: String, _ detail: String) -> some View {
        VStack(spacing: 6) {
            Image(systemName: icon).font(.title).foregroundStyle(Theme.c3).accessibilityHidden(true)
            Text(L.t(title)).font(.caption).foregroundStyle(Theme.sub)
            Text(detail).font(.headline).monospacedDigit()
        }
        .accessibilityElement(children: .combine)
    }
}

// ───────────────────────────── 快捷键 ─────────────────────────────

/// 快捷键页：控制手机时是对方支持的系统操作；控制电脑时是按对方系统的快捷键，可以添加、改（铅笔）、
/// 点“编辑”后拖动排序、删自己加的。和键盘的快捷键面板是同一份列表（`ShortcutStore`）
struct ShortcutsPage: View {
    let session: RemoteSession
    @Environment(\.dismiss) private var dismiss
    @State private var editor: SavedShortcut?

    var body: some View {
        let os = session.os
        let store = ShortcutStore.shared
        let shortcuts = store.list(for: os)
        let editable = ShortcutProfiles.supports(os)
        List {
            if let actions = session.hello?.actions, !actions.isEmpty {
                Section {
                    ForEach(actions, id: \.self) { a in
                        Button(L.t("action_\(a.rawValue)")) {
                            session.system(a)
                            dismiss()
                        }
                    }
                }
            }
            if editable {
                Section {
                    ForEach(shortcuts) { item in
                        HStack {
                            Button(item.label()) {
                                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                                session.input(Input.chord(item.codes))
                            }
                            Spacer()
                            Button { editor = item } label: { Image(systemName: "pencil") }
                                .buttonStyle(.borderless)
                                .accessibilityLabel(L.t("shortcut_edit"))
                        }
                        .deleteDisabled(!item.isCustom)
                    }
                    .onMove { source, destination in
                        var items = shortcuts
                        items.move(fromOffsets: source, toOffset: destination)
                        store.save(items, for: os)
                    }
                    .onDelete { offsets in
                        var items = shortcuts
                        items.remove(atOffsets: IndexSet(offsets.filter { shortcuts[$0].isCustom }))
                        store.save(items, for: os)
                    }
                }
            }
        }
        .scrollContentBackground(.hidden)
        .background(Theme.bg)
        .navigationTitle(L.t("menu_shortcuts"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.visible, for: .navigationBar)
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                if editable {
                    EditButton()
                    Button { editor = SavedShortcut.custom() } label: {
                        Image(systemName: "plus")
                    }
                    .accessibilityLabel(L.t("shortcut_add"))
                }
            }
        }
        .sheet(item: $editor) { item in
            ShortcutEditor(shortcut: item, os: os) { changed in store.upsert(changed, for: os) }
        }
    }
}

// ───────────────────────────── 画质 ─────────────────────────────

struct QualityPage: View {
    let app: AppModel
    let session: RemoteSession

    var body: some View {
        List {
            Section {
                ForEach(Preset.allCases) { p in
                    Button {
                        session.setQuality(p.quality(session.quality.codec))
                        app.settings.preset = p.rawValue
                    } label: {
                        HStack {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(L.t("preset_\(p.rawValue)")).foregroundStyle(Theme.text)
                                Text(L.t("preset_\(p.rawValue)_desc")).font(.caption).foregroundStyle(Theme.sub)
                            }
                            Spacer()
                            if Preset.match(session.quality) == p { Image(systemName: "checkmark").foregroundStyle(Theme.c3) }
                        }
                    }
                }
            }
            Section(L.t("codec")) {
                let usable = session.usableCodecs
                let auto = app.settings.codec.isEmpty || !usable.contains(where: { $0.wire == app.settings.codec })
                Button {
                    session.setCodec(nil)
                } label: {
                    HStack {
                        Text(L.t("codec_auto_value", usable.first?.short ?? "H.264")).foregroundStyle(Theme.text)
                        Spacer()
                        if auto { Image(systemName: "checkmark").foregroundStyle(Theme.c3) }
                    }
                }
                ForEach(usable) { c in
                    Button {
                        session.setCodec(c)
                    } label: {
                        HStack {
                            Text(c.label).foregroundStyle(Theme.text)
                            Spacer()
                            if !auto && session.quality.codec == c { Image(systemName: "checkmark").foregroundStyle(Theme.c3) }
                        }
                    }
                }
                if let e = session.encoder {
                    Text(L.t("encoder_info", e.codec.label, e.width, e.height, e.name, e.hardware ? L.t("hardware") : L.t("software")))
                        .font(.caption).foregroundStyle(Theme.sub)
                }
            }
            Section {
                Toggle(isOn: Binding(get: { session.avSyncOn }, set: { session.setAvSync($0) })) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(L.t("av_sync"))
                        Text(L.t("av_sync_desc")).font(.caption).foregroundStyle(Theme.sub)
                    }
                }
            }
        }
        .scrollContentBackground(.hidden)
        .background(Theme.bg)
        .navigationTitle(L.t("menu_quality"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.visible, for: .navigationBar)
    }
}

// ───────────────────────────── 剪贴板、显示器 ─────────────────────────────

struct ClipboardPage: View {
    let app: AppModel
    let session: RemoteSession
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        List {
            Section {
                Button { send(type: false) } label: { item("doc.on.clipboard", "clipboard_send", "clipboard_send_desc") }
                Button { send(type: true) } label: { item("keyboard.badge.ellipsis", "clipboard_type", "clipboard_type_desc") }
            }
        }
        .scrollContentBackground(.hidden)
        .background(Theme.bg)
        .navigationTitle(L.t("menu_clipboard"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.visible, for: .navigationBar)
    }

    private func item(_ icon: String, _ t: String, _ d: String) -> some View {
        HStack(spacing: 14) {
            Image(systemName: icon).foregroundStyle(Theme.c3).frame(width: 26)
            VStack(alignment: .leading, spacing: 2) {
                Text(L.t(t)).foregroundStyle(Theme.text)
                Text(L.t(d)).font(.caption).foregroundStyle(Theme.sub)
            }
        }
    }

    private func send(type: Bool) {
        guard let text = UIPasteboard.general.string, !text.isEmpty else {
            app.show(L.t("clipboard_empty"))
            return
        }
        if type {
            session.typeText(text)
        } else {
            session.sendClipboard(text)
            app.show(L.t("clipboard_sent"))
        }
        dismiss()
    }
}

struct DisplaysPage: View {
    let session: RemoteSession

    var body: some View {
        List {
            ForEach(session.displays) { d in
                Button { session.selectDisplay(d.index) } label: {
                    HStack {
                        Image(systemName: "display").foregroundStyle(Theme.c3)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(d.name.isEmpty ? L.t("display_n", d.index + 1) : d.name).foregroundStyle(Theme.text)
                            Text("\(d.width)×\(d.height)\(d.primary ? " · " + L.t("display_primary") : "")").font(.caption).foregroundStyle(Theme.sub)
                        }
                        Spacer()
                        if d.index == session.currentDisplay { Image(systemName: "checkmark").foregroundStyle(Theme.c3) }
                    }
                }
            }
        }
        .scrollContentBackground(.hidden)
        .background(Theme.bg)
        .navigationTitle(L.t("menu_displays"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.visible, for: .navigationBar)
    }

}

private struct VirtualDisplayPage: View {
    let session: RemoteSession
    @State private var mode = 0
    @State private var width = ""
    @State private var height = ""
    @State private var scale = 0
    @State private var invalid = false
    @State private var screen = ExtensionResolution.localScreen()

    var body: some View {
        Form {
            if let display = session.virtualDisplay {
                if display.width > 0 {
                    Text("\(display.width) × \(display.height)" + (display.actualScale > 0 ? " · \(display.actualScale)%" : ""))
                }
                Text(L.t("virtual_\(display.state)")).font(.footnote).foregroundStyle(Theme.sub)
                if session.extensionSize == nil {
                    Section(L.t("virtual_resolution")) {
                        Picker(L.t("virtual_resolution"), selection: $mode) {
                            Text(L.t("virtual_primary")).tag(0)
                            Text(L.t("virtual_follow") + " · \(screen.width) × \(screen.height)").tag(1)
                            Text(L.t("extension_custom")).tag(2)
                        }
                        if mode == 2 {
                            Menu(L.t("extension_presets")) {
                                ForEach(screen.presets, id: \.self) { size in
                                    Button("\(size.width) × \(size.height)") { setCustom(size) }
                                }
                            }
                            HStack {
                                TextField(L.t("extension_width"), text: $width)
                                Text("×")
                                TextField(L.t("extension_height"), text: $height)
                            }
                            .keyboardType(.numberPad)
                        }
                        if invalid { Text(L.t("extension_invalid")).font(.footnote).foregroundStyle(Theme.bad) }
                    }
                }
                Picker(L.t("virtual_scale"), selection: $scale) {
                    Text(L.t("virtual_primary")).tag(0)
                    Text(L.t("virtual_recommended")).tag(1)
                    ForEach([100, 125, 150, 175, 200], id: \.self) { n in Text("\(n)%").tag(n) }
                }
                Button(L.t("virtual_apply")) { apply() }.disabled(!display.editable)
            } else {
                Text(L.t("session_reconnecting"))
            }
        }
        .onAppear {
            guard let d = session.virtualDisplay else { return }
            setCustom(d.size.valid ? d.size : screen)
            mode = d.size.follow ? 1 : d.size.valid ? 2 : 0
            scale = d.scale
        }
        .onGeometryChange(for: CGSize.self) { $0.size } action: { _ in screen = .localScreen() }
        .scrollDismissesKeyboard(.interactively)
        .scrollContentBackground(.hidden)
        .background(Theme.bg)
        .navigationTitle(L.t("virtual_title"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.visible, for: .navigationBar)
    }

    private func setCustom(_ size: ExtensionResolution) {
        width = String(size.width)
        height = String(size.height)
        invalid = false
    }

    private func apply() {
        let size: ExtensionResolution
        switch mode {
        case 0: size = ExtensionResolution(width: 0, height: 0)
        case 1: size = screen.selecting(.follow, screen: screen)
        default: size = ExtensionResolution(width: Int(width) ?? 0, height: Int(height) ?? 0)
        }
        invalid = mode != 0 && !size.valid
        if !invalid { session.configureVirtualDisplay(size, scale: scale) }
    }
}

// ───────────────────────────── 防窥模式 ─────────────────────────────

/// 防窥模式：显示对方实际的屏幕和键鼠保护状态（和桌面版工具栏的盾牌菜单一样）。
/// 开关下面写着现在怎么样：正在打开、开着、没能打开的原因、开不了的原因
struct PrivacyPage: View {
    let session: RemoteSession

    var body: some View {
        List {
            if let s = session.privacyState {
                Section {
                    Toggle(isOn: Binding(get: { session.privacyState?.active ?? false }, set: { session.setPrivacy($0) })) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(L.t("privacy_toggle"))
                            Text(hint(s)).font(.caption).foregroundStyle(s == .failed ? Theme.bad : Theme.sub)
                        }
                    }
                    .disabled(!s.usable)
                } footer: {
                    if s.usable { Text(L.t("privacy_note")) }
                }
            } else {
                // 会话断了：对方还没重新说（重连上了接着显示，要不要开着已经在握手里告诉它了）
                Text(L.t("session_reconnecting")).foregroundStyle(Theme.sub)
            }
        }
        .scrollContentBackground(.hidden)
        .background(Theme.bg)
        .navigationTitle(L.t("privacy_toggle"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.visible, for: .navigationBar)
    }

    private func hint(_ s: PrivacyState) -> String {
        let mac = session.os == .mac
        switch s {
        case .unavailable: return L.t(mac ? "privacy_unavailable_mac" : "privacy_unavailable")
        case .notAllowed: return L.t("privacy_not_allowed")
        case .starting: return L.t(mac ? "privacy_starting_mac" : "privacy_starting")
        case .on: return L.t("privacy_on")
        case .screenOnly: return L.t("privacy_screen_only")
        case .failed: return L.t("privacy_failed", session.privacyDetail ?? "—")
        case .off: return L.t(mac ? "privacy_off_mac" : "privacy_off")
        }
    }
}

// ───────────────────────────── 手柄 ─────────────────────────────

/// 把这里接着的手柄插到对方电脑上（和桌面版工具栏的手柄菜单一样）：开关、现在怎么样（接不了的话为什么）、用过的手柄
struct GamepadPage: View {
    let session: RemoteSession

    var body: some View {
        List {
            if let s = session.gamepadState {
                Section {
                    Toggle(isOn: Binding(get: { session.gamepadEnabled }, set: { session.setGamepadEnabled($0) })) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(L.t("gamepad_toggle"))
                            Text(Self.hint(s, os: session.os, detail: session.gamepadDetail))
                                .font(.caption).foregroundStyle(s == .ready ? Theme.sub : Theme.bad)
                        }
                    }
                }
                Section(L.t("gamepads")) {
                    let pads = session.gamepads?.pads ?? []
                    if pads.isEmpty {
                        Text(L.t("gamepad_none")).foregroundStyle(Theme.sub)
                    }
                    ForEach(pads) { p in
                        HStack {
                            Text("\(p.pad + 1). \(p.name)")
                            Spacer()
                            if !p.rumble { Text(L.t("gamepad_no_rumble")).font(.caption).foregroundStyle(Theme.sub) }
                        }
                    }
                }
            } else {
                Text(L.t("session_reconnecting")).foregroundStyle(Theme.sub)
            }
        }
        .scrollContentBackground(.hidden)
        .background(Theme.bg)
        .navigationTitle(L.t("gamepads"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.visible, for: .navigationBar)
    }

    /// 对方能不能接手柄、为什么不能（和控制台的 gamepadHint 一样）
    static func hint(_ s: GamepadSupport, os: OsKind, detail: String?) -> String {
        switch s {
        case .ready: return L.t("gamepad_ready")
        case .noDriver: return L.t(os == .linux ? "gamepad_no_driver_linux" : "gamepad_no_driver_windows")
        case .noPermission: return L.t("gamepad_no_permission")
        case .failed: return L.t("gamepad_failed", detail ?? "—")
        case .unsupported: return L.t(os == .mac ? "gamepad_unsupported_mac" : "gamepad_unsupported")
        }
    }
}

// ───────────────────────────── 游戏按键 ─────────────────────────────

struct GamePage: View {
    let app: AppModel
    let session: RemoteSession
    let edit: (GameLayout) -> Void
    @State private var newSheet = false
    @State private var renaming: GameLayout?
    @State private var name = ""
    @State private var deleting: GameLayout?

    private var store: GameStore { app.games }

    var body: some View {
        List {
            Section {
                Toggle(isOn: Binding(get: { store.pref(session.code).enabled }, set: { store.setEnabled(session.code, $0) })) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(L.t("game_show"))
                        Text(L.t("game_show_desc")).font(.caption).foregroundStyle(Theme.sub)
                    }
                }
            } footer: {
                Text(L.t("game_tip"))
            }
            Section(L.t("game_layouts")) {
                if store.layouts.isEmpty {
                    Text(L.t("game_no_layouts")).foregroundStyle(Theme.sub)
                }
                ForEach(store.layouts) { l in
                    let selected = (store.active(session.code)?.id ?? store.pref(session.code).layout) == l.id
                    Button { store.select(session.code, l.id) } label: {
                        HStack {
                            Image(systemName: selected ? "largecircle.fill.circle" : "circle").foregroundStyle(selected ? Theme.c3 : Theme.faint)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(l.name).foregroundStyle(Theme.text)
                                Text("\(l.items.count)").font(.caption).foregroundStyle(Theme.sub)
                            }
                            Spacer()
                            Menu {
                                Button { edit(l) } label: { Label(L.t("game_edit"), systemImage: "slider.horizontal.3") }
                                Button { name = l.name; renaming = l } label: { Label(L.t("rename"), systemImage: "pencil") }
                                Button { _ = store.duplicate(l) } label: { Label(L.t("game_duplicate"), systemImage: "plus.square.on.square") }
                                Button(role: .destructive) { deleting = l } label: { Label(L.t("delete"), systemImage: "trash") }
                            } label: {
                                Image(systemName: "ellipsis.circle").font(.title3).foregroundStyle(Theme.sub).frame(width: 40, height: 36)
                            }
                        }
                    }
                }
                Button { newSheet = true } label: { Label(L.t("game_new"), systemImage: "plus") }
            }
            if let active = store.active(session.code) {
                Section {
                    Button { edit(active) } label: { Label(L.t("game_edit"), systemImage: "slider.horizontal.3") }
                }
            }
        }
        .scrollContentBackground(.hidden)
        .background(Theme.bg)
        .navigationTitle(L.t("menu_game"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.visible, for: .navigationBar)
        .confirmationDialog(L.t("game_new_title"), isPresented: $newSheet, titleVisibility: .visible) {
            Button(L.t("game_tpl_shooter")) { create(GameTemplates.shooter()) }
            Button(L.t("game_tpl_skills")) { create(GameTemplates.skills()) }
            Button(L.t("game_tpl_arrows")) { create(GameTemplates.arrows()) }
            Button(L.t("game_tpl_gamepad")) { create(GameTemplates.gamepad()) }
            Button(L.t("game_tpl_blank")) { create(GameTemplates.blank()) }
        }
        .alert(L.t("rename"), isPresented: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } })) {
            TextField(L.t("game_layout_name"), text: $name)
            Button(L.t("save")) {
                if var l = renaming, !name.trimmingCharacters(in: .whitespaces).isEmpty {
                    l.name = name.trimmingCharacters(in: .whitespaces)
                    store.update(l)
                }
                renaming = nil
            }
            Button(L.t("cancel"), role: .cancel) { renaming = nil }
        }
        .confirmationDialog(deleting.map { L.t("game_delete_title", $0.name) } ?? "", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
                            titleVisibility: .visible) {
            Button(L.t("delete"), role: .destructive) {
                if let d = deleting { store.delete(d.id) }
                deleting = nil
            }
        }
    }

    private func create(_ l: GameLayout) {
        let added = store.add(l)
        store.select(session.code, added.id)
        if !store.pref(session.code).enabled { store.setEnabled(session.code, true) }
        if l.items.isEmpty { edit(added) }
    }
}
