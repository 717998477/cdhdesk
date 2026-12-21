import SwiftUI
import UIKit

struct SessionMenuActions {
    var closeMenu: (@escaping () -> Void) -> Void
    var keyboard: () -> Void
    var fit: (() -> Void)?
    var rotate: (() -> Void)?
    var files: () -> Void
    var mode: (String) -> Void
    var editGame: (GameLayout) -> Void
    var disconnect: () -> Void
    var minimize: () -> Void
}

/// 菜单本身不能改变会话锁定的横竖屏方向。
final class SessionMenuHost: UIHostingController<SessionMenu> {
    override var supportedInterfaceOrientations: UIInterfaceOrientationMask {
        presentingViewController?.supportedInterfaceOrientations ?? super.supportedInterfaceOrientations
    }
    override var prefersStatusBarHidden: Bool { true }
    override var prefersHomeIndicatorAutoHidden: Bool { true }
}

private extension SessionTab {
    var icon: String {
        switch self {
        case .quick: return "square.grid.2x2"
        case .media: return "play.rectangle"
        case .input: return "computermouse"
        case .game: return "gamecontroller"
        case .keys: return "iphone"
        case .help: return "questionmark.circle"
        }
    }
}

/// 和 Android 一样，页签靠近打开菜单的那一侧。侧栏和内容分别滚动，关闭按钮始终可见。
struct SessionMenu: View {
    @Bindable var app: AppModel
    @Bindable var session: RemoteSession
    let ui: SessionUIState
    let right: Bool
    let actions: SessionMenuActions
    @Environment(\.layoutDirection) private var direction
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var visible = false
    @State private var selected = SessionTab.quick
    @State private var lastPage: [SessionTab: SessionPage] = [:]

    private var trailing: Bool { right == (direction == .leftToRight) }
    private var groups: SessionMenuPages {
        SessionMenuPages(viewOnly: session.viewOnly, phone: session.os.isPhone, displays: session.displays.count,
                         extending: session.extensionSize != nil, gamepads: session.gamepadState != nil)
    }

    var body: some View {
        GeometryReader { geo in
            let width = max(0, min(440, geo.size.width - 36))
            let height = max(0, min(552, geo.size.height - 16))
            let inset = trailing ? geo.safeAreaInsets.trailing : geo.safeAreaInsets.leading
            let shape = RoundedRectangle(cornerRadius: 24, style: .continuous)
            ZStack(alignment: trailing ? .trailing : .leading) {
                Color.black.opacity(visible ? 0.14 : 0).ignoresSafeArea()
                    .contentShape(Rectangle())
                    .onTapGesture { close() }
                    .accessibilityHidden(true)
                panel(compact: height < 340)
                    .frame(width: width, height: height)
                    .background(LinearGradient(colors: [Color(hex: 0x27324B), Theme.bg, Color(hex: 0x1B2041)],
                                               startPoint: .topLeading, endPoint: .bottomTrailing).opacity(0.8))
                    .background(.thinMaterial)
                    .clipShape(shape)
                    .overlay(shape.strokeBorder(.white.opacity(0.18)))
                    .contentShape(Rectangle())
                    .simultaneousGesture(DragGesture(minimumDistance: 16).onEnded { drag in
                        if MenuEdgeLayout.dismisses(right: right, translation: drag.translation) { close() }
                    })
                    .accessibilityAction(.escape) { close() }
                    .allowsHitTesting(visible)
                    .padding(.horizontal, 8)
                    .offset(x: visible ? 0 : (right ? 1 : -1) * (width + inset + 8))
            }
        }
        .preferredColorScheme(.dark)
        .onAppear {
            withAnimation(reduceMotion ? nil : .easeOut(duration: 0.22)) { visible = true }
        }
    }

    /// 退场动画结束前保留整层命中区域。打开键盘、选文件等操作要等控制器收回后再执行。
    private func close(then perform: @escaping () -> Void = {}) {
        guard visible else { return }
        withAnimation(reduceMotion ? nil : .easeIn(duration: 0.16), completionCriteria: .removed) {
            visible = false
        } completion: {
            actions.closeMenu(perform)
        }
    }

    private func panel(compact: Bool) -> some View {
        let menu = groups
        let tab = menu.tabs.contains(selected) ? selected : .quick
        let pages = menu.pages(for: tab)
        let page = lastPage[tab].flatMap { pages.contains($0) ? $0 : nil } ?? pages[0]
        return HStack(spacing: 0) {
            if !trailing { rail(menu.tabs, selected: tab, compact: compact) }
            VStack(spacing: 0) {
                if pages.count > 1 {
                    HStack(spacing: 2) {
                        ForEach(pages, id: \.self) { item in
                            Button { lastPage[tab] = item } label: {
                                Text(L.t(item.rawValue))
                                    .font(.caption.weight(item == page ? .bold : .medium))
                                    .multilineTextAlignment(.center)
                                    .fixedSize(horizontal: false, vertical: true)
                                    .frame(maxWidth: .infinity, minHeight: 44)
                                    .background(.white.opacity(item == page ? 0.16 : 0), in: RoundedRectangle(cornerRadius: 12))
                                    .contentShape(Rectangle())
                            }
                            .accessibilityAddTraits(item == page ? .isSelected : [])
                        }
                    }
                    .buttonStyle(.plain)
                    .padding(3)
                    .background(.black.opacity(0.22), in: RoundedRectangle(cornerRadius: 15))
                    .padding(10)
                } else if tab != .quick {
                    Text(page == .help ? GestureHelp(mode: ui.effectiveMode).title : L.t(page.rawValue)).font(.headline)
                        .frame(maxWidth: .infinity, alignment: .leading).padding(14)
                }
                content(page)
                    .id(page)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                    .scrollContentBackground(.hidden)
                    .scrollBounceBehavior(.basedOnSize)
            }
            if trailing { rail(menu.tabs, selected: tab, compact: compact) }
        }
    }

    private func rail(_ tabs: [SessionTab], selected tab: SessionTab, compact: Bool) -> some View {
        VStack(spacing: 2) {
            Button { close() } label: {
                Image(systemName: "xmark").font(.headline)
                    .frame(width: 52, height: 44).contentShape(Rectangle())
            }
            .keyboardShortcut(.cancelAction)
            .accessibilityLabel(L.t("menu_return"))
            GeometryReader { geo in
                ScrollView {
                    VStack(spacing: compact ? 0 : 6) {
                        ForEach(tabs, id: \.self) { item in
                            let active = tab == item
                            Button { selected = item } label: {
                                VStack(spacing: compact ? 1 : 4) {
                                    Image(systemName: item.icon).font(.system(size: compact ? 18 : 21))
                                        .overlay(alignment: .topTrailing) {
                                            if marked(item) { Circle().fill(Theme.good).frame(width: 7, height: 7) }
                                        }
                                    Text(L.t(item.rawValue)).font(.caption2.weight(.semibold))
                                        .multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
                                }
                                .foregroundStyle(active ? .white : Theme.sub)
                                .frame(maxWidth: .infinity, minHeight: compact ? 44 : 54)
                                .background(Theme.gradient.opacity(active ? 0.6 : 0), in: RoundedRectangle(cornerRadius: 15))
                                .contentShape(Rectangle())
                            }
                            .accessibilityAddTraits(active ? .isSelected : [])
                        }
                    }
                    .frame(minHeight: geo.size.height)
                }
                .scrollIndicators(.hidden)
                .scrollBounceBehavior(.basedOnSize)
            }
        }
        .buttonStyle(.plain)
        .padding(4)
        .frame(width: 64)
        .background(.white.opacity(0.055))
    }

    private func marked(_ tab: SessionTab) -> Bool {
        (tab == .input && session.mouseLock) || (tab == .game && app.games.active(session.deviceId) != nil)
    }

    @ViewBuilder private func content(_ page: SessionPage) -> some View {
        switch page {
        case .quick: QuickPage(session: session, ui: ui, actions: actions, finish: close)
        case .quality: QualityPage(app: app, session: session)
        case .audio: AudioPage(session: session)
        case .displays: DisplaysPage(session: session) { close() }
        case .pointer:
            List {
                if !session.os.isPhone {
                    Section {
                        VirtualMouseOptions(store: app.games, code: session.deviceId)
                    } footer: {
                        Text(L.t("virtual_mouse_desc"))
                    }
                    Toggle(L.t("menu_mouse_lock"), isOn: $session.mouseLock)
                }
                Toggle(isOn: $app.settings.localCursor) {
                    MenuLabel(title: "local_cursor", detail: "local_cursor_desc")
                }
            }
        case .keyboard: ShortcutsPage(app: app, session: session) { close() }
        case .clipboard: ClipboardPage(app: app, session: session) { close() }
        case .game: GamePage(app: app, session: session) { layout in close { actions.editGame(layout) } }
        case .gamepads: GamepadPage(session: session)
        case .navigation:
            List {
                Toggle(isOn: $app.settings.navKeys) {
                    MenuLabel(title: "nav_keys", detail: "nav_keys_desc")
                }
            }
        case .help: GestureHelp(mode: ui.effectiveMode)
        }
    }
}

private struct MenuLabel: View {
    let title: String
    let detail: String

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(L.t(title))
            Text(L.t(detail)).font(.caption).foregroundStyle(Theme.sub)
        }
    }
}

private struct QuickPage: View {
    let session: RemoteSession
    let ui: SessionUIState
    let actions: SessionMenuActions
    let finish: (@escaping () -> Void) -> Void
    @State private var virtualSettings = false
    @ScaledMetric(relativeTo: .caption) private var tileWidth: CGFloat = 70

    var body: some View {
        if virtualSettings, session.virtualDisplay != nil, !session.viewOnly {
            VStack(spacing: 0) {
                Button { virtualSettings = false } label: {
                    Label(L.t("virtual_title"), systemImage: "chevron.backward")
                        .font(.headline).frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 14).frame(minHeight: 48)
                }
                .buttonStyle(.plain)
                VirtualDisplayPage(session: session)
            }
        } else {
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    header
                    if let locked = session.viewOnlyLocked {
                        Toggle(isOn: Binding(get: { session.viewOnly }, set: session.setViewOnly)) {
                            VStack(alignment: .leading, spacing: 4) {
                                Label(L.t("view_only"), systemImage: locked ? "lock" : "eye").font(.subheadline.weight(.semibold))
                                Text(locked ? session.viewOnlyLabel : L.t("view_only_hint")).font(.caption).foregroundStyle(Theme.sub)
                            }
                        }
                        .disabled(locked || session.viewOnlyPending || session.phase != .live)
                        .padding(10)
                        .background(.white.opacity(0.08), in: RoundedRectangle(cornerRadius: 14))
                    }
                    tiles
                    if let size = session.extensionSize, session.extensionState == .on {
                        VStack(alignment: .leading, spacing: 8) {
                            if session.extensionPositionSupported {
                                ExtensionPositionPicker(selection: Binding(
                                    get: { size.position }, set: session.setExtensionPosition
                                ))
                                .disabled(session.extensionShared || session.phase != .live)
                            }
                            if session.extensionRotatable {
                                Text("\(L.t("extension_orientation")) · \(size.width) × \(size.height) px").font(.subheadline)
                                ExtensionOrientationPicker(selection: Binding(
                                    get: { size.orientation }, set: session.setExtensionOrientation
                                ))
                            }
                            if session.extensionShared || !session.extensionPositionSupported {
                                Text(L.t(session.extensionShared ? "extension_shared" : "extension_update"))
                                    .font(.footnote).foregroundStyle(Theme.sub)
                            }
                        }
                    }
                    if session.virtualDisplay != nil, !session.viewOnly {
                        Button { virtualSettings = true } label: {
                            HStack {
                                Label(L.t("virtual_title"), systemImage: "display")
                                Spacer()
                                Image(systemName: "chevron.forward").foregroundStyle(Theme.sub)
                            }
                            .font(.subheadline).frame(minHeight: 44).contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                    if session.privacyState != nil, !session.viewOnly { PrivacyControl(session: session) }
                    Button(role: .destructive) { finish(actions.disconnect) } label: {
                        Label(L.t("disconnect"), systemImage: "xmark.circle")
                            .font(.subheadline.weight(.semibold)).foregroundStyle(Theme.bad)
                            .frame(maxWidth: .infinity, minHeight: 46)
                            .background(Theme.bad.opacity(0.12), in: RoundedRectangle(cornerRadius: 14))
                    }
                }
                .padding(14)
            }
        }
    }

    // ── 顶部 ──

    private var header: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 10) {
                DeviceIcon(os: session.os, size: 40)
                VStack(alignment: .leading, spacing: 0) {
                    Text(session.hostName.isEmpty ? Code.format(session.code) : session.hostName)
                        .font(.headline).lineLimit(1)
                    if session.phase == .live, let code = session.safety {
                        SafetyCodeButton(code: code, remote: session.os).id(code)
                    }
                }
            }
            Text(statsLine).font(.caption).foregroundStyle(Theme.sub)
            if let stats = session.stats, let details = routeDetails(stats) {
                Text(details).font(.caption).foregroundStyle(Theme.sub)
            }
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

    @ViewBuilder private var tiles: some View {
        row(count: (session.viewOnly ? 1 : 2) + (actions.rotate == nil ? 0 : 1)) {
            if !session.viewOnly {
                tile("keyboard", L.t("menu_keyboard")) { finish(actions.keyboard) }
            }
            tile(session.audioOn ? "speaker.wave.2.fill" : "speaker.slash", L.t("menu_sound"), on: session.audioOn) {
                session.setAudio(!session.audioOn)
            }
            if let rotate = actions.rotate { tile("rotate.right", L.t("menu_rotate")) { finish(rotate) } }
        }
        if !session.viewOnly {
            row(count: 2) {
                tile("rectangle.and.hand.point.up.left", L.t("mode_trackpad"), on: ui.effectiveMode == .trackpad) {
                    finish { actions.mode("trackpad") }
                }
                tile("hand.point.up.left", L.t("mode_touch"), on: ui.effectiveMode != .trackpad) {
                    finish { actions.mode("touch") }
                }
            }
        }
        row(count: (session.viewOnly ? 1 : 2) + (actions.fit == nil ? 0 : 1)) {
            if let fit = actions.fit { tile("arrow.down.right.and.arrow.up.left", L.t("menu_fit")) { finish(fit) } }
            if !session.viewOnly {
                tile("doc.badge.arrow.up", L.t("menu_files")) { finish(actions.files) }
            }
            tile("rectangle.portrait.and.arrow.forward", L.t("menu_minimize")) { finish(actions.minimize) }
        }
    }

    private func row<Content: View>(count: Int, @ViewBuilder content: () -> Content) -> some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 8, content: content).frame(minWidth: tileWidth * CGFloat(count))
            VStack(spacing: 8, content: content)
        }
    }

    private func tile(_ icon: String, _ title: String, on: Bool = false, action: @escaping () -> Void) -> some View {
        Button {
            UIImpactFeedbackGenerator(style: .light).impactOccurred()
            action()
        } label: {
            VStack(spacing: 5) {
                Image(systemName: icon).font(.system(size: 18, weight: .semibold))
                Text(title).font(.caption.weight(.medium)).multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .foregroundStyle(on ? .white : Theme.text)
            .padding(5)
            .frame(maxWidth: .infinity, minHeight: 58)
            .background {
                RoundedRectangle(cornerRadius: 14, style: .continuous)
                    .fill(on ? AnyShapeStyle(Theme.gradient) : AnyShapeStyle(Color.white.opacity(0.08)))
                    .opacity(on ? 0.65 : 1)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(on ? .isSelected : [])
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
    @Bindable var app: AppModel
    let session: RemoteSession
    let close: () -> Void
    @State private var editMode = EditMode.inactive
    @State private var editor: SavedShortcut?

    var body: some View {
        let os = session.os
        let store = ShortcutStore.shared
        let shortcuts = store.list(for: os)
        let editable = ShortcutProfiles.supports(os)
        List {
            Toggle(isOn: $app.settings.doubleTapKeyboard) {
                MenuLabel(title: "double_tap_keyboard", detail: "double_tap_keyboard_desc")
            }
            if let actions = session.hello?.actions, !actions.isEmpty {
                Section {
                    ForEach(actions, id: \.self) { a in
                        Button(L.t("action_\(a.rawValue)")) {
                            session.system(a)
                            close()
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
                                close()
                            }
                            Spacer()
                            Button { editor = item } label: { Image(systemName: "pencil") }
                                .buttonStyle(.borderless)
                                .accessibilityLabel(L.t("shortcut_edit"))
                        }
                        .deleteDisabled(!item.isCustom || !editMode.isEditing)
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
                } header: {
                    HStack {
                        Text(L.t("menu_shortcuts"))
                        Spacer()
                        EditButton()
                        Button { editor = SavedShortcut.custom() } label: {
                            Image(systemName: "plus").frame(width: 44, height: 44).contentShape(Rectangle())
                        }
                        .accessibilityLabel(L.t("shortcut_add"))
                    }
                    .font(.subheadline)
                    .textCase(nil)
                }
            }
        }
        .environment(\.editMode, $editMode)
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
        }
    }
}

private struct AudioPage: View {
    let session: RemoteSession

    var body: some View {
        List {
            Toggle(L.t("play_audio"), isOn: Binding(get: { session.audioOn }, set: session.setAudio))
            if session.hostMute != nil, !session.viewOnly {
                Toggle(isOn: Binding(get: { session.hostMute == true }, set: session.setHostMute)) {
                    MenuLabel(title: "host_mute", detail: session.hostMuteFailed ? "host_mute_failed" : "host_mute_desc")
                }
            }
            Toggle(isOn: Binding(get: { session.avSyncOn }, set: session.setAvSync)) {
                MenuLabel(title: "av_sync", detail: "av_sync_desc")
            }
            .disabled(!session.audioOn)
            if let state = session.micState, !session.viewOnly {
                let unavailable = state != "ready" && !session.micOn
                Toggle(isOn: Binding(get: { session.micOn }, set: session.setMic)) {
                    if unavailable {
                        MenuLabel(title: "menu_mic", detail: state == "busy" ? "mic_busy" : "mic_unavailable")
                    } else {
                        Label(L.t("menu_mic"), systemImage: "mic")
                    }
                }
                .disabled(unavailable)
            }
        }
    }
}

// ───────────────────────────── 剪贴板、显示器 ─────────────────────────────

struct ClipboardPage: View {
    let app: AppModel
    let session: RemoteSession
    let close: () -> Void

    var body: some View {
        List {
            Section {
                Button { send(type: false) } label: { item("doc.on.clipboard", "clipboard_send", "clipboard_send_desc") }
                Button { send(type: true) } label: { item("keyboard.badge.ellipsis", "clipboard_type", "clipboard_type_desc") }
            }
        }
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
        close()
    }
}

struct DisplaysPage: View {
    let session: RemoteSession
    let close: () -> Void

    var body: some View {
        List {
            ForEach(session.displays) { d in
                Button {
                    session.selectDisplay(d.index)
                    close()
                } label: {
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
        .pickerStyle(.menu)
        .scrollDismissesKeyboard(.interactively)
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
private struct PrivacyControl: View {
    let session: RemoteSession

    var body: some View {
        if let s = session.privacyState {
            VStack(alignment: .leading, spacing: 4) {
                Toggle(L.t("privacy_toggle"), isOn: Binding(get: { session.privacyState?.active ?? false }, set: session.setPrivacy))
                    .font(.subheadline.weight(.semibold)).disabled(!s.usable)
                Text(hint(s)).font(.caption).foregroundStyle(s == .failed ? Theme.bad : Theme.sub)
                if s.usable { Text(L.t("privacy_note")).font(.caption).foregroundStyle(Theme.sub) }
            }
        }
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

/// 两个菜单共用同一份设置。用步进器，不和侧栏的横滑关闭手势冲突。
private struct VirtualMouseOptions: View {
    let store: GameStore
    let code: String
    var shortcut = false

    private var mouse: VirtualMouse { store.pref(code).mouse ?? VirtualMouse() }

    private func binding<T>(_ key: WritableKeyPath<VirtualMouse, T>) -> Binding<T> {
        Binding(get: { mouse[keyPath: key] }, set: { value in
            var next = mouse
            next[keyPath: key] = value
            store.setMouse(code, next)
        })
    }

    var body: some View {
        Toggle(L.t("virtual_mouse"), isOn: binding(\.enabled))
        if !shortcut && mouse.enabled {
            Stepper(L.t("game_size") + " \(mouse.size)%", value: binding(\.size), in: VirtualMouse.sizes, step: 5)
            Stepper(L.t("game_opacity") + " \(mouse.opacity)%", value: binding(\.opacity), in: VirtualMouse.opacities, step: 5)
        }
    }
}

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
                Toggle(isOn: Binding(get: { store.pref(session.deviceId).enabled }, set: { store.setEnabled(session.deviceId, $0) })) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(L.t("game_show"))
                        Text(L.t("game_show_desc")).font(.caption).foregroundStyle(Theme.sub)
                    }
                }
                // 这里只放快捷开关，大小和不透明度在「鼠标与触控」里调。
                VirtualMouseOptions(store: store, code: session.deviceId, shortcut: true)
            } footer: {
                Text(L.t("game_tip"))
            }
            Section(L.t("game_layouts")) {
                if store.layouts.isEmpty {
                    Text(L.t("game_no_layouts")).foregroundStyle(Theme.sub)
                }
                ForEach(store.layouts) { l in
                    let selected = (store.active(session.deviceId)?.id ?? store.pref(session.deviceId).layout) == l.id
                    Button { store.select(session.deviceId, l.id) } label: {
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
            if let active = store.active(session.deviceId) {
                Section {
                    Button { edit(active) } label: { Label(L.t("game_edit"), systemImage: "slider.horizontal.3") }
                }
            }
        }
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
        store.select(session.deviceId, added.id)
        if !store.pref(session.deviceId).enabled { store.setEnabled(session.deviceId, true) }
        if l.items.isEmpty { edit(added) }
    }
}
