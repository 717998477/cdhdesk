import SwiftUI
import UIKit
import Observation

/// 画面还没来、断线重连、对方离线、会话结束时盖在画面上的那一层
struct SessionOverlay: View {
    let session: RemoteSession
    let ui: SessionUIState
    let close: () -> Void

    var body: some View {
        ZStack {
            Color.black.opacity(session.phase == .live ? 0.35 : 0.8).ignoresSafeArea()
            VStack(spacing: 18) {
                switch session.phase {
                case .connecting:
                    spinner(L.t("session_connecting", session.hostName))
                    button(L.t("cancel"), close)
                case .live:
                    if session.extensionSize != nil, session.extensionState != .on {
                        switch session.extensionState {
                        case nil, .starting: spinner(L.t("extension_starting"))
                        case .privacy: Text(L.t("extension_privacy"))
                        case .unavailable: Text(L.t("problem_extension_unavailable"))
                        default: Text(L.t("extension_failed"))
                        }
                        button(L.t("disconnect"), close)
                    } else {
                        spinner(L.t("session_waiting_video"))
                    }
                case .reconnecting:
                    spinner(L.t("session_reconnecting"))
                    button(L.t("disconnect"), close)
                case .waitingHost:
                    DeviceIcon(os: session.os, size: 64).opacity(0.7)
                    Text(L.t("session_waiting_host", session.hostName)).font(.title3.weight(.semibold)).foregroundStyle(.white)
                    Text(L.t("session_waiting_host_detail")).font(.subheadline).foregroundStyle(Theme.sub)
                    HStack(spacing: 12) {
                        button(L.t("retry")) { session.retryNow() }
                        button(L.t("disconnect"), close)
                    }
                case .ended(let p), .failed(let p):
                    Image(systemName: "bolt.horizontal.circle").font(.system(size: 48)).foregroundStyle(Theme.sub)
                    Text(L.t("session_ended")).font(.title3.weight(.semibold)).foregroundStyle(.white)
                    Text(Messages.problem(p)).font(.subheadline).foregroundStyle(Theme.sub).multilineTextAlignment(.center)
                    button(L.t("close"), close)
                case .closed:
                    EmptyView()
                }
            }
            .padding(32)
            .frame(maxWidth: 460)
        }
        .preferredColorScheme(.dark)
    }

    private func spinner(_ text: String) -> some View {
        VStack(spacing: 14) {
            ProgressView().controlSize(.large).tint(.white)
            Text(text).font(.headline).foregroundStyle(.white).multilineTextAlignment(.center)
        }
    }

    private func button(_ t: String, _ f: @escaping () -> Void) -> some View {
        Button(t, action: f).buttonStyle(SecondaryButtonStyle())
    }
}

/// 画面顶上的提示：被控端的问题（缺权限、采集失败）、只能看、剪贴板来了这类短提示
struct SessionBanner: View {
    let session: RemoteSession
    let app: AppModel
    @State private var hidden: Set<String> = []

    private var lines: [(String, String, Color)] {
        var out: [(String, String, Color)] = []
        if session.viewOnly, session.phase == .live {
            out.append(("viewOnly", session.viewOnlyLabel, Theme.sub))
        }
        for (k, n) in session.notices.sorted(by: { $0.key < $1.key }) {
            if session.viewOnly && n.kind == "missingPermissions" && !n.screen { continue }
            if let text = Messages.notice(n, host: session.os) { out.append((k, text, Theme.warn)) }
        }
        if let e = session.audioError { out.append(("audio", L.t("audio_playback_failed", e), Theme.warn)) }
        return out.filter { !hidden.contains($0.0) }
    }

    var body: some View {
        VStack(spacing: 8) {
            if let t = app.toast {
                HStack(spacing: 10) {
                    Text(t.text).font(.footnote.weight(.medium)).foregroundStyle(.white)
                    if let a = t.action {
                        Button(a) {
                            app.toastAction?()
                            app.toast = nil
                        }.font(.footnote.weight(.bold)).foregroundStyle(Theme.c3)
                    }
                }
                .padding(.horizontal, 14).padding(.vertical, 9)
                .background(.ultraThinMaterial, in: Capsule())
                .transition(.move(edge: .top).combined(with: .opacity))
                .task(id: t.id) {
                    try? await Task.sleep(for: .seconds(t.action == nil ? 2.4 : 6))
                    if app.toast?.id == t.id { withAnimation { app.toast = nil } }
                }
            }
            ForEach(lines, id: \.0) { k, text, color in
                Button {
                    withAnimation { _ = hidden.insert(k) }
                } label: {
                    HStack(alignment: .top, spacing: 8) {
                        Image(systemName: color == Theme.warn ? "exclamationmark.triangle.fill" : "eye").foregroundStyle(color)
                        Text(text).font(.footnote).foregroundStyle(.white).multilineTextAlignment(.leading)
                        Image(systemName: "xmark").font(.caption2).foregroundStyle(Theme.faint)
                    }
                    .padding(.horizontal, 14).padding(.vertical, 10)
                    .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                }
                .buttonStyle(.plain)
            }
        }
        .frame(maxWidth: 560)
        .animation(.spring(duration: 0.3), value: app.toast)
        .preferredColorScheme(.dark)
    }
}

/// 控制手机时画面下方的返回 / 主页 / 最近任务
struct NavKeysBar: View {
    let keys: [SystemAction]
    let action: (SystemAction) -> Void

    static func supported(_ actions: [SystemAction]) -> [SystemAction] {
        [SystemAction.back, .home, .recents].filter { actions.contains($0) }
    }

    var body: some View {
        HStack {
            Spacer()
            ForEach(keys, id: \.self) { a in
                key(a == .back ? "arrowtriangle.backward.fill" : a == .home ? "circle" : "square", a)
                Spacer()
            }
        }
        .frame(height: 52)
        .frame(maxHeight: .infinity, alignment: .top)
        .background(Color.black)
    }

    private func key(_ icon: String, _ a: SystemAction) -> some View {
        Button { action(a) } label: {
            Image(systemName: icon).font(.system(size: 18, weight: .semibold)).foregroundStyle(.white.opacity(0.85))
                .frame(width: 64, height: 44).contentShape(Rectangle())
        }
        .accessibilityLabel(L.t("action_\(a.rawValue)"))
    }
}

/// 键盘那里现在是系统键盘（0）还是快捷键面板（1）
@Observable final class InputPageState { var selected = 0 }

/// 软键盘上面的一排特殊键：Esc、Tab、Ctrl、Alt、Shift、Win（Mac 上是 ⌘）、方向键、Home / End、PgUp / PgDn、Del、F1–F12。
/// 控制电脑时右边多一个“快捷键”：点了把系统键盘换成快捷键面板（`ShortcutInputPanel`），这时它变成“键盘”，再点换回来
struct KeyBar: View {
    let state: KeyboardState
    let os: OsKind
    let page: InputPageState
    let switchPage: (Int) -> Void
    let hide: () -> Void

    private let keys: [String] = ["Escape", "Tab", "MOD:ControlLeft", "MOD:AltLeft", "MOD:ShiftLeft", "MOD:MetaLeft",
                                  "ArrowLeft", "ArrowUp", "ArrowDown", "ArrowRight", "Home", "End", "PageUp", "PageDown", "Delete"]
        + (1...12).map { "F\($0)" }

    var body: some View {
        VStack(spacing: 0) {
            if !state.composing.isEmpty {
                Text(state.composing).font(.callout).foregroundStyle(.white)
                    .padding(.horizontal, 12).padding(.vertical, 4)
                    .background(Theme.c2.opacity(0.5), in: Capsule())
                    .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 8).padding(.bottom, 4)
            }
            HStack(spacing: 0) {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(keys, id: \.self) { k in
                            if k.hasPrefix("MOD:") {
                                let m = String(k.dropFirst(4))
                                let st = state.state(m)
                                keyButton(KeyMap.label(m, os: os), highlight: st) {
                                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                                    state.toggle(m)
                                }
                            } else {
                                keyButton(KeyMap.label(k, os: os), highlight: .off) {
                                    UIImpactFeedbackGenerator(style: .light).impactOccurred(intensity: 0.6)
                                    state.press(k)
                                }
                            }
                        }
                    }
                    .padding(.horizontal, 8)
                }
                if ShortcutProfiles.supports(os) {
                    keyButton(L.t(page.selected == 1 ? "menu_keyboard" : "menu_shortcuts"), highlight: .off) {
                        UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        switchPage(page.selected == 1 ? 0 : 1)
                    }
                    .padding(.leading, 6)
                }
                Button(action: hide) {
                    Image(systemName: "keyboard.chevron.compact.down").font(.system(size: 17, weight: .semibold))
                        .foregroundStyle(.white).frame(width: 46, height: 40)
                }
                .accessibilityLabel(L.t("hide_keyboard"))
            }
            .frame(height: 50)
            .background(.ultraThinMaterial)
        }
        .preferredColorScheme(.dark)
    }

    private func keyButton(_ label: String, highlight: KeyboardState.Sticky, _ f: @escaping () -> Void) -> some View {
        Button(action: f) {
            Text(label).font(.system(size: 15, weight: .semibold)).foregroundStyle(.white)
                .frame(minWidth: 42, minHeight: 36).padding(.horizontal, 6)
                .background(
                    RoundedRectangle(cornerRadius: 9, style: .continuous)
                        .fill(highlight == .off ? Color.white.opacity(0.12) : (highlight == .locked ? Theme.c2 : Theme.c2.opacity(0.55)))
                )
                .overlay(alignment: .bottom) {
                    if highlight == .locked { Capsule().fill(.white).frame(width: 14, height: 2).padding(.bottom, 3) }
                }
        }
        .buttonStyle(.plain)
    }
}

/// 快捷键面板：选了“快捷键”时代替系统键盘（`SessionController` 把它设成输入框的 inputView）。
/// 上面还是那排特殊键，下面一格格的快捷键，点了就发；“编辑”时可以改、上下移、删自己加的。
/// 和菜单的快捷键页看同一份列表（`ShortcutStore`）
struct ShortcutInputPanel: View {
    let state: KeyboardState
    let os: OsKind
    let page: InputPageState
    let switchPage: (Int) -> Void
    let hide: () -> Void
    let edit: (SavedShortcut) -> Void
    @State private var editing = false
    @State private var flashedShortcut: String?
    @State private var flashGeneration = 0

    var body: some View {
        let store = ShortcutStore.shared
        let items = store.list(for: os)
        VStack(spacing: 0) {
            KeyBar(state: state, os: os, page: page, switchPage: switchPage, hide: hide)

            HStack {
                Button { edit(SavedShortcut.custom()) } label: {
                    Label(L.t("shortcut_add"), systemImage: "plus")
                }
                Spacer()
                Button(editing ? L.t("done") : L.t("shortcut_manage")) {
                    editing.toggle()
                }
            }
            .font(.subheadline.weight(.medium))
            .foregroundStyle(.white)
            .padding(.horizontal, 14)
            .frame(height: 38)

            ScrollView {
                Group {
                    if editing {
                        LazyVStack(spacing: 6) {
                            ForEach(Array(items.indices), id: \.self) { index in
                                let item = items[index]
                                HStack(spacing: 4) {
                                    Text(item.label()).font(.subheadline).lineLimit(1)
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                    action("pencil", L.t("shortcut_edit")) { edit(item) }
                                    action("arrow.up", L.t("shortcut_move_up"), disabled: index == 0) {
                                        store.move(index, by: -1, for: os)
                                    }
                                    action("arrow.down", L.t("shortcut_move_down"), disabled: index == items.count - 1) {
                                        store.move(index, by: 1, for: os)
                                    }
                                    if item.isCustom {
                                        action("trash", L.t("delete")) { store.delete(item, for: os) }
                                    } else {
                                        Color.clear.frame(width: 36, height: 40)
                                    }
                                }
                                .foregroundStyle(.white)
                                .padding(.leading, 12)
                                .padding(.trailing, 4)
                                .frame(height: 42)
                                .background(Color.white.opacity(0.12), in: RoundedRectangle(cornerRadius: 9))
                            }
                        }
                    } else {
                        LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible())], spacing: 8) {
                            ForEach(items) { item in
                                Button {
                                    UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                                    state.chord(item.codes)
                                    flashGeneration += 1
                                    let generation = flashGeneration
                                    flashedShortcut = item.id
                                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.22) {
                                        if flashGeneration == generation { flashedShortcut = nil }
                                    }
                                } label: {
                                    Text(item.label())
                                        .font(.subheadline.weight(.medium))
                                        .foregroundStyle(.white)
                                        .frame(maxWidth: .infinity, minHeight: 40)
                                }
                                .buttonStyle(ShortcutTileStyle(highlighted: flashedShortcut == item.id))
                            }
                        }
                    }
                }
                .padding(.horizontal, 10)
                .padding(.bottom, 10)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(Theme.bg)
        .ignoresSafeArea(.container, edges: .top)
        .preferredColorScheme(.dark)
    }

    private func action(_ icon: String, _ label: String, disabled: Bool = false,
                        _ perform: @escaping () -> Void) -> some View {
        Button(action: perform) {
            Image(systemName: icon).font(.system(size: 15, weight: .medium))
                .frame(width: 36, height: 40).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
        .disabled(disabled)
    }
}

private struct ShortcutTileStyle: ButtonStyle {
    let highlighted: Bool

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .background(
                Color.white.opacity(configuration.isPressed ? 0.29 : (highlighted ? 0.23 : 0.12)),
                in: RoundedRectangle(cornerRadius: 9)
            )
            .scaleEffect(configuration.isPressed ? 0.97 : 1)
            .animation(.easeOut(duration: 0.12), value: configuration.isPressed)
    }
}

/// 手势说明（第一次进入远程画面时，菜单里也能打开）
struct GestureTips: View {
    let mode: Gestures.Mode
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            let help = GestureHelp(mode: mode)
            help
                .scrollContentBackground(.hidden)
                .background(Theme.bg)
                .navigationTitle(help.title)
                .navigationBarTitleDisplayMode(.inline)
                .toolbar { ToolbarItem(placement: .confirmationAction) { Button(L.t("done")) { dismiss() } } }
        }
        .preferredColorScheme(.dark)
    }
}

struct GestureHelp: View {
    let mode: Gestures.Mode

    private var rows: [(String, String, String)] {
        switch mode {
        case .trackpad:
            return [("hand.point.up.left", "g_slide", "g_move_pointer"), ("hand.tap", "g_tap", "g_left_click"),
                    ("hand.point.up.braille", "g_hold_release", "g_right_click"), ("hand.draw", "g_hold_slide", "g_drag"),
                    ("hand.tap.fill", "g_two_tap", "g_right_click"), ("arrow.up.and.down", "g_two_slide", "g_scroll"),
                    ("arrow.up.left.and.arrow.down.right", "g_pinch", "g_zoom"), ("keyboard", "g_three_tap", "g_keyboard"),
                    ("computermouse", "g_mouse", "g_mouse_desc")]
        case .touch:
            return [("hand.tap", "g_tap", "g_click_there"), ("hand.point.up.braille", "g_long_press", "g_right_click_there"),
                    ("hand.draw", "g_slide", "g_drag"), ("hand.tap.fill", "g_two_tap", "g_right_click"),
                    ("arrow.up.and.down", "g_two_slide", "g_scroll"), ("arrow.up.left.and.arrow.down.right", "g_pinch", "g_zoom_pan"),
                    ("keyboard", "g_three_tap", "g_keyboard"), ("computermouse", "g_mouse", "g_mouse_desc")]
        case .passthrough:
            return [("hand.tap", "g_tap", "g_same_as_phone"), ("hand.draw", "g_slide", "g_same_as_phone"),
                    ("arrow.up.left.and.arrow.down.right", "g_pinch", "g_zoom_pan"), ("keyboard", "g_three_tap", "g_keyboard")]
        case .multitouch:
            return [("hand.tap", "g_tap", "g_same_as_phone"), ("hand.draw", "g_slide", "g_same_as_phone"),
                    ("arrow.up.left.and.arrow.down.right", "g_pinch", "g_same_as_phone"), ("keyboard", "g_menu_keyboard", "g_keyboard")]
        }
    }

    var title: String {
        switch mode {
        case .trackpad: return L.t("tips_trackpad")
        case .touch: return L.t("tips_touch")
        default: return L.t("tips_phone")
        }
    }

    var body: some View {
        List {
            Section {
                ForEach(rows, id: \.1) { icon, g, what in
                    HStack(spacing: 12) {
                        Image(systemName: icon).font(.title3).foregroundStyle(Theme.c3).frame(width: 28)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(L.t(g)).font(.headline)
                            Text(L.t(what)).font(.subheadline).foregroundStyle(Theme.sub)
                        }
                    }
                    .padding(.vertical, 4)
                }
            } footer: {
                Text(L.t("tips_menu"))
            }
        }
    }
}
