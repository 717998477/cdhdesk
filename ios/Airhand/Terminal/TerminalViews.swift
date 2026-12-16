import SwiftUI
import UIKit

private let barColor = Color(red: 21 / 255, green: 25 / 255, blue: 37 / 255)

/// 终端上面的标题栏：返回（终端保持打开）、连的是哪台、延迟、菜单
struct TerminalTopBar: View {
    struct Actions {
        var back: () -> Void
        var copy: () -> Void
        var paste: () -> Void
        var bottom: () -> Void
        var rename: (TerminalSession.Tab) -> Void
        var help: () -> Void
        var disconnect: () -> Void
        var close: () -> Void
    }

    let session: TerminalSession
    let actions: Actions

    private var dot: Color {
        switch session.phase {
        case .live: return Theme.good
        case .connecting, .reconnecting, .waitingHost: return Theme.warn
        default: return Theme.bad
        }
    }

    private var rtt: (String, Color) {
        guard let ms = session.rttMs.map({ Int($0.rounded()) }) else { return ("— ms", Theme.faint) }
        return ("\(ms) ms", ms < 60 ? Theme.good : (ms < 150 ? Theme.warn : Theme.bad))
    }

    var body: some View {
        VStack(spacing: 0) {
            header.frame(height: 48)
            tabs.frame(height: 42)
        }
        .background(barColor)
        .preferredColorScheme(.dark)
    }

    private var tabs: some View {
        HStack(spacing: 0) {
            ScrollViewReader { proxy in
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 5) {
                        ForEach(session.tabs) { tab in
                            let selected = session.active === tab
                            Button { session.select(tab) } label: {
                                HStack(spacing: 6) {
                                    if let color = marker(tab) {
                                        Circle().fill(color).frame(width: 7, height: 7)
                                    }
                                    Text(tab.label).lineLimit(1).font(.subheadline.weight(.semibold))
                                        .frame(minWidth: 28, maxWidth: 144)
                                }
                                .padding(.horizontal, 13).frame(height: 36)
                                .foregroundStyle(Color.white.opacity(selected ? 1 : 0.75))
                                .background(selected ? Theme.c2.opacity(0.55) : Color.white.opacity(0.07),
                                            in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                            }
                            .buttonStyle(.plain)
                            .accessibilityAddTraits(selected ? .isSelected : [])
                            .id(tab.id)
                            .contextMenu {
                                Button { actions.rename(tab) } label: { Label(L.t("terminal_rename"), systemImage: "pencil") }
                            }
                        }
                    }
                    .padding(.horizontal, 8)
                }
                .onChange(of: session.active.id, initial: true) { _, id in
                    proxy.scrollTo(id, anchor: .center)
                }
            }
            Button { session.addTab() } label: {
                Image(systemName: "plus").font(.system(size: 18, weight: .semibold))
                    .frame(width: 48, height: 42).contentShape(Rectangle())
            }
            .foregroundStyle(.white)
            .accessibilityLabel(L.t("terminal_new_tab"))
            .disabled(session.phase != .live || session.tabs.count >= TerminalSession.maxTabs)
        }
    }

    private func marker(_ tab: TerminalSession.Tab) -> Color? {
        switch tab.state {
        case .failed: return Theme.bad
        case .exited: return .gray
        case .opening: return Theme.warn
        case .open: return tab.unread ? Theme.good : nil
        }
    }

    private var header: some View {
        HStack(spacing: 8) {
            Button(action: actions.back) {
                Image(systemName: "chevron.backward").font(.system(size: 18, weight: .semibold)).foregroundStyle(.white)
                    .frame(width: 44, height: 44).contentShape(Rectangle())
            }
            .accessibilityLabel(L.t("terminal_minimize"))
            Circle().fill(dot).frame(width: 8, height: 8)
            Image(systemName: "terminal").font(.system(size: 14)).foregroundStyle(.white.opacity(0.7))
            Text(session.hostName).font(.headline).foregroundStyle(.white).lineLimit(1)
            if session.phase == .live {
                Text(rtt.0).font(.caption.monospacedDigit()).foregroundStyle(rtt.1)
            }
            Spacer(minLength: 8)
            Menu {
                Button { actions.rename(session.active) } label: { Label(L.t("terminal_rename"), systemImage: "pencil") }
                Button(action: actions.copy) { Label(L.t("terminal_copy"), systemImage: "doc.on.doc") }
                Button(action: actions.paste) { Label(L.t("terminal_paste"), systemImage: "doc.on.clipboard") }
                Button(action: actions.bottom) { Label(L.t("terminal_bottom"), systemImage: "arrow.down.to.line") }
                Section(L.t("terminal_font_size", session.fontSize)) {
                    Button { session.setFont(session.fontSize + 1) } label: {
                        Label(L.t("terminal_font_larger"), systemImage: "textformat.size.larger")
                    }
                    .disabled(session.fontSize >= TerminalSession.fontRange.upperBound)
                    Button { session.setFont(session.fontSize - 1) } label: {
                        Label(L.t("terminal_font_smaller"), systemImage: "textformat.size.smaller")
                    }
                    .disabled(session.fontSize <= TerminalSession.fontRange.lowerBound)
                }
                Button(action: actions.help) { Label(L.t("menu_help"), systemImage: "questionmark.circle") }
                Button(action: actions.disconnect) { Label(L.t("terminal_disconnect"), systemImage: "rectangle.portrait.and.arrow.right") }
                Button(role: .destructive, action: actions.close) { Label(L.t("terminal_close"), systemImage: "power") }
                    .disabled(session.phase != .live || session.termState != .open)
            } label: {
                Image(systemName: "ellipsis.circle").font(.system(size: 20)).foregroundStyle(.white)
                    .frame(width: 44, height: 44).contentShape(Rectangle())
            }
            .accessibilityLabel(L.t("menu_more"))
        }
        .padding(.horizontal, 4)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(barColor)
        .preferredColorScheme(.dark)
    }
}

/// 快捷键栏：终端里常用、软键盘上没有的键（Ctrl / Alt 点一下对下一个键有效，再点锁定）；最右边是粘贴和键盘的开关
struct TerminalKeyBar: View {
    let keys: TerminalKeyState
    let ui: TerminalUIState
    let paste: () -> Void
    let toggleKeyboard: () -> Void

    var body: some View {
        HStack(spacing: 0) {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    key("Esc") { keys.key("Escape") }
                    key("Tab") { keys.key("Tab") }
                    // Shift + Tab：反向（claude code 用它切换模式）
                    key("⇧Tab") { keys.key("Tab", shift: true) }
                    sticky("Ctrl", keys.ctrl) { keys.toggleCtrl() }
                    sticky("Alt", keys.alt) { keys.toggleAlt() }
                    key("←") { keys.key("ArrowLeft") }
                    key("↑") { keys.key("ArrowUp") }
                    key("↓") { keys.key("ArrowDown") }
                    key("→") { keys.key("ArrowRight") }
                    key("↵") { keys.key("Enter") }
                    key("^C") { keys.text("c", ctrl: true) }
                    key("Home") { keys.key("Home") }
                    key("End") { keys.key("End") }
                    key("PgUp") { keys.key("PageUp") }
                    key("PgDn") { keys.key("PageDown") }
                    ForEach(["~", "|", "/", "-", "`"], id: \.self) { c in
                        key(c) { keys.text(c) }
                    }
                    ForEach(1...12, id: \.self) { i in
                        key("F\(i)") { keys.key("F\(i)") }
                    }
                }
                .padding(.horizontal, 8)
            }
            Button(action: paste) {
                Image(systemName: "doc.on.clipboard").font(.system(size: 17, weight: .semibold))
                    .foregroundStyle(.white).frame(width: 44, height: 40)
            }
            .accessibilityLabel(L.t("terminal_paste"))
            Button(action: toggleKeyboard) {
                Image(systemName: ui.keyboard ? "keyboard.chevron.compact.down" : "keyboard").font(.system(size: 17, weight: .semibold))
                    .foregroundStyle(.white).frame(width: 46, height: 40)
            }
            .accessibilityLabel(L.t(ui.keyboard ? "hide_keyboard" : "menu_keyboard"))
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(barColor)
        .preferredColorScheme(.dark)
    }

    private func key(_ label: String, _ f: @escaping () -> Void) -> some View {
        Button {
            UIImpactFeedbackGenerator(style: .light).impactOccurred(intensity: 0.6)
            f()
        } label: {
            Text(label).font(.system(size: 15, weight: .semibold)).foregroundStyle(.white)
                .frame(minWidth: 42, minHeight: 36).padding(.horizontal, 6)
                .background(RoundedRectangle(cornerRadius: 9, style: .continuous).fill(Color.white.opacity(0.12)))
        }
        .buttonStyle(.plain)
    }

    private func sticky(_ label: String, _ state: KeyboardState.Sticky, _ f: @escaping () -> Void) -> some View {
        Button {
            UIImpactFeedbackGenerator(style: .light).impactOccurred()
            f()
        } label: {
            Text(label).font(.system(size: 15, weight: .semibold)).foregroundStyle(.white)
                .frame(minWidth: 46, minHeight: 36).padding(.horizontal, 6)
                .background(
                    RoundedRectangle(cornerRadius: 9, style: .continuous)
                        .fill(state == .off ? Color.white.opacity(0.12) : (state == .locked ? Theme.c2 : Theme.c2.opacity(0.55)))
                )
                .overlay(alignment: .bottom) {
                    if state == .locked { Capsule().fill(.white).frame(width: 14, height: 2).padding(.bottom, 3) }
                }
        }
        .buttonStyle(.plain)
    }
}

/// 终端上面的短提示（已复制、剪贴板是空的……）：终端全屏盖着首页，首页的提示看不到
struct TerminalToast: View {
    let app: AppModel

    var body: some View {
        VStack {
            if let t = app.toast {
                Text(t.text).font(.footnote.weight(.medium)).foregroundStyle(.white)
                    .padding(.horizontal, 14).padding(.vertical, 9)
                    .background(.ultraThinMaterial, in: Capsule())
                    .transition(.opacity)
                    .task(id: t.id) {
                        try? await Task.sleep(for: .seconds(2.4))
                        if app.toast?.id == t.id { withAnimation { app.toast = nil } }
                    }
            }
        }
        .animation(.easeInOut(duration: 0.2), value: app.toast)
        .preferredColorScheme(.dark)
    }
}

/// 盖在终端上的那一层：正在打开、程序退出了 / 开不了，连接中、断线重连、对方离线、已结束（和远程画面的 SessionOverlay 一样）
struct TerminalOverlay: View {
    let session: TerminalSession
    let close: () -> Void

    var body: some View {
        ZStack {
            switch session.phase {
            case .live:
                switch session.termState {
                case .opening:
                    VStack {
                        HStack(spacing: 10) {
                            ProgressView().tint(.white)
                            Text(L.t("terminal_opening")).font(.subheadline).foregroundStyle(.white)
                        }
                        .padding(.horizontal, 14).padding(.vertical, 9)
                        .background(Color.black.opacity(0.75), in: Capsule())
                        .padding(.top, 12)
                        Spacer()
                    }
                case .exited, .failed:
                    Color.black.opacity(0.6).ignoresSafeArea()
                    done
                case .open:
                    Color.clear
                }
            case .closed:
                Color.clear
            default:
                Color.black.opacity(0.8).ignoresSafeArea()
                status
            }
        }
        .preferredColorScheme(.dark)
    }

    /// 程序退出了 / 开不了终端：重新打开一个，或者关掉
    private var done: some View {
        VStack(spacing: 16) {
            let failed = session.termState == .failed
            Image(systemName: failed ? "exclamationmark.triangle" : "terminal").font(.system(size: 40))
                .foregroundStyle(failed ? Theme.warn : .white)
            Text(failed ? L.t("terminal_failed")
                : (session.exitCode.map { L.t("terminal_exited_code", $0) } ?? L.t("terminal_exited")))
                .font(.headline).foregroundStyle(.white).multilineTextAlignment(.center)
            if failed, let e = session.termError {
                Text(Messages.termError(e.error, detail: e.detail)).font(.subheadline).foregroundStyle(Theme.sub)
                    .multilineTextAlignment(.center)
            }
            Button(L.t("terminal_restart")) { session.restart(session.active) }.buttonStyle(PrimaryButtonStyle(enabled: true))
            Button(L.t("close"), action: close).buttonStyle(SecondaryButtonStyle())
        }
        .padding(24)
        .frame(maxWidth: 380)
        .background(Theme.card, in: RoundedRectangle(cornerRadius: 20, style: .continuous))
        .padding(24)
    }

    @ViewBuilder private var status: some View {
        VStack(spacing: 18) {
            switch session.phase {
            case .connecting:
                spinner(L.t("session_connecting", session.hostName))
                Button(L.t("close"), action: close).buttonStyle(SecondaryButtonStyle())
            case .reconnecting(let p):
                spinner(L.t("session_reconnecting"))
                Text(Messages.problem(p)).font(.footnote).foregroundStyle(Theme.sub).multilineTextAlignment(.center)
                Button(L.t("close"), action: close).buttonStyle(SecondaryButtonStyle())
            case .waitingHost:
                Image(systemName: "icloud.slash").font(.system(size: 44)).foregroundStyle(Theme.sub)
                Text(L.t("session_waiting_host", session.hostName)).font(.title3.weight(.semibold)).foregroundStyle(.white)
                Text(L.t("session_waiting_host_detail")).font(.subheadline).foregroundStyle(Theme.sub).multilineTextAlignment(.center)
                HStack(spacing: 12) {
                    Button(L.t("retry")) { session.retryNow() }.buttonStyle(SecondaryButtonStyle())
                    Button(L.t("close"), action: close).buttonStyle(SecondaryButtonStyle())
                }
            case .ended(let p), .failed(let p):
                Image(systemName: "bolt.horizontal.circle").font(.system(size: 48)).foregroundStyle(Theme.sub)
                Text(L.t("session_ended")).font(.title3.weight(.semibold)).foregroundStyle(.white)
                Text(Messages.problem(p)).font(.subheadline).foregroundStyle(Theme.sub).multilineTextAlignment(.center)
                Button(L.t("close"), action: close).buttonStyle(SecondaryButtonStyle())
            case .live, .closed:
                EmptyView()
            }
        }
        .padding(32)
        .frame(maxWidth: 460)
    }

    private func spinner(_ text: String) -> some View {
        VStack(spacing: 14) {
            ProgressView().controlSize(.large).tint(.white)
            Text(text).font(.headline).foregroundStyle(.white).multilineTextAlignment(.center)
        }
    }
}
