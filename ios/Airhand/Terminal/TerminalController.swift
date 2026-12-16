import Observation
import SwiftUI
import UIKit

/// 远程终端（全屏）：上面是标题栏和标签，中间是终端（TerminalCanvas），下面是快捷键栏
/// （Esc、Tab、Ctrl、Alt、方向键……）。弹出软键盘时终端不改大小（不然每开关一次键盘对方就重排一次）：快捷键栏挪到
/// 键盘上面，画布把光标所在的行挪到它上面。
///
/// 会话本身在 TerminalSession 里（属于整个应用），这个界面只是显示它：左上角的返回回到首页、终端保持打开
/// （首页上点一下回来），菜单里“结束终端”才结束它（里面的程序随之结束）。和 Android 的 TerminalActivity 一样
final class TerminalController: UIViewController {
    let app: AppModel
    let session: TerminalSession
    private let keyField = KeyField()
    private let keys = TerminalKeyState()
    private let ui = TerminalUIState()
    private var topHost: UIHostingController<TerminalTopBar>!
    private var barHost: UIHostingController<TerminalKeyBar>!
    private var overlayHost: UIHostingController<TerminalOverlay>!
    private var toastHost: UIHostingController<TerminalToast>!
    private let composingLabel = UILabel()
    private lazy var canvas = TerminalCanvas(session: session)
    private var shownScreen: Int64 = 0
    private var keyboardHeight: CGFloat = 0
    private var lastBell: CFTimeInterval = 0

    static let topHeight: CGFloat = 90
    static let barHeight: CGFloat = 50

    init(app: AppModel, session: TerminalSession) {
        self.app = app
        self.session = session
        super.init(nibName: nil, bundle: nil)
        modalPresentationStyle = .fullScreen
    }

    required init?(coder: NSCoder) { fatalError() }

    override var preferredStatusBarStyle: UIStatusBarStyle { .lightContent }
    override var canBecomeFirstResponder: Bool { true }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = TerminalCanvas.background
        view.addSubview(canvas)
        session.refresh = { [weak self] in self?.canvas.refresh() }
        keys.session = session

        keyField.frame = CGRect(x: -100, y: -100, width: 10, height: 10)
        keyField.onText = { [weak self] t in self?.keys.text(t) }
        keyField.onBackspace = { [weak self] in self?.keys.key("Backspace") }
        keyField.onEnter = { [weak self] in self?.keys.key("Enter") }
        keyField.onComposing = { [weak self] s in self?.setComposing(s) }
        keyField.onPresses = { [weak self] p, down in self?.hardwareKeys(p, down, typing: true) ?? false }
        view.addSubview(keyField)

        overlayHost = UIHostingController(rootView: TerminalOverlay(session: session, close: { [weak self] in
            guard let self else { return }
            self.session.closeTab(self.session.active)
        }))
        overlayHost.view.backgroundColor = .clear
        addChild(overlayHost)
        view.addSubview(overlayHost.view)
        overlayHost.didMove(toParent: self)

        topHost = UIHostingController(rootView: TerminalTopBar(session: session, actions: TerminalTopBar.Actions(
            back: { [weak self] in self?.app.showingTerminal = false },
            copy: { [weak self] in self?.openCopy() },
            paste: { [weak self] in self?.paste() },
            bottom: { [weak self] in self?.session.scrollToBottom() },
            rename: { [weak self] tab in self?.rename(tab) },
            help: { [weak self] in self?.showHelp() },
            disconnect: { [weak self] in
                guard let self else { return }
                self.app.closeTerminal(self.session)
            },
            close: { [weak self] in self?.confirmClose() }
        )))
        topHost.view.backgroundColor = .clear
        addChild(topHost)
        view.addSubview(topHost.view)
        topHost.didMove(toParent: self)

        barHost = UIHostingController(rootView: TerminalKeyBar(
            keys: keys, ui: ui,
            paste: { [weak self] in self?.paste() },
            toggleKeyboard: { [weak self] in self?.setKeyboard(!(self?.keyField.isFirstResponder ?? false)) }
        ))
        barHost.view.backgroundColor = .clear
        addChild(barHost)
        view.addSubview(barHost.view)
        barHost.didMove(toParent: self)

        toastHost = UIHostingController(rootView: TerminalToast(app: app))
        toastHost.view.backgroundColor = .clear
        toastHost.sizingOptions = [.intrinsicContentSize]
        addChild(toastHost)
        view.addSubview(toastHost.view)
        toastHost.didMove(toParent: self)

        composingLabel.font = .systemFont(ofSize: 18)
        composingLabel.textColor = .white
        composingLabel.textAlignment = .center
        composingLabel.backgroundColor = UIColor.black.withAlphaComponent(0.85)
        composingLabel.layer.cornerRadius = 10
        composingLabel.clipsToBounds = true
        composingLabel.isHidden = true
        view.addSubview(composingLabel)

        session.onGesture = { [weak self] g in self?.gesture(g) }
        NotificationCenter.default.addObserver(self, selector: #selector(keyboardFrame(_:)), name: UIResponder.keyboardWillChangeFrameNotification, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(keyboardFrame(_:)), name: UIResponder.keyboardWillHideNotification, object: nil)
        observe { [weak self] in self?.sessionChanged() }
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        if !keyField.isFirstResponder { becomeFirstResponder() }
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        keyField.resignFirstResponder()
    }

    /// 观察 TerminalSession 的变化（UIKit 里用 Observation）
    private func observe(_ apply: @escaping () -> Void) {
        withObservationTracking(apply) { [weak self] in
            DispatchQueue.main.async { if self != nil { self?.observe(apply) } }
        }
    }

    private func sessionChanged() {
        let phase = session.phase
        let state = session.termState
        if shownScreen != session.active.screen {
            // Discard a pending composition and sticky modifiers, never commit
            // the previous tab's text to the newly selected shell.
            keys.session = nil
            keyField.text = ""
            keyField.unmarkText()
            setComposing("")
            keys.ctrl = .off
            keys.alt = .off
            shownScreen = session.active.screen
            keys.screen = shownScreen
            keys.session = session
        }
        canvas.configure()
        // 正常显示着终端时不盖东西（盖着的那一层会挡住手指）
        overlayHost.view.isHidden = phase == .live && state == .open
        // 提示来了 / 没了：按它的大小重新摆（没有提示时是 0 高，不挡手指）
        _ = app.toast
        view.setNeedsLayout()
        // 连接断了、程序退出了、开不了：收起键盘（不然挡着卡片上的按钮）
        if phase != .live || state == .exited || state == .failed { setKeyboard(false) }
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        let b = view.bounds
        let safe = view.safeAreaInsets
        let width = b.width - safe.left - safe.right
        let bottom = b.height - safe.bottom
        let barY = keyboardHeight > 0 ? b.height - keyboardHeight - Self.barHeight : bottom - Self.barHeight
        // 横屏键盘有时只留几行字。只移动画布，不改变尺寸，收键盘后标签栏回到原位。
        let compact = keyboardHeight > Self.topHeight && barY - safe.top < 200
        topHost.view.isHidden = compact
        topHost.view.frame = CGRect(x: safe.left, y: safe.top, width: width, height: Self.topHeight)
        let termTop = safe.top + (compact ? 0 : Self.topHeight)
        let termHeight = max(0, bottom - Self.barHeight - safe.top - Self.topHeight)
        let term = CGRect(x: safe.left, y: termTop, width: width, height: termHeight)
        canvas.frame = term
        overlayHost.view.frame = term
        let toast = toastHost.view.intrinsicContentSize
        let toastWidth = min(width - 32, max(toast.width, 0))
        toastHost.view.frame = CGRect(x: b.midX - toastWidth / 2, y: termTop + 8, width: toastWidth, height: max(toast.height, 0))
        barHost.view.frame = CGRect(x: safe.left, y: barY, width: width, height: Self.barHeight)
        canvas.covered = max(0, term.maxY - barY)
        if !composingLabel.isHidden {
            let size = composingLabel.sizeThatFits(CGSize(width: width - 32, height: 40))
            let w = min(width - 32, size.width + 28)
            composingLabel.frame = CGRect(x: b.midX - w / 2, y: barY - 48, width: w, height: 40)
        }
    }

    // ───────────────────────────── 键盘 ─────────────────────────────

    private var active: Bool { session.phase == .live && (session.termState == .open || session.termState == .opening) }

    func setKeyboard(_ on: Bool) {
        if on {
            guard active else { return }
            keyField.becomeFirstResponder()
        } else if keyField.isFirstResponder {
            keyField.resignFirstResponder()
            becomeFirstResponder()
        }
    }

    @objc private func keyboardFrame(_ n: Notification) {
        var h: CGFloat = 0
        if n.name != UIResponder.keyboardWillHideNotification, let f = n.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect {
            let local = view.convert(f, from: nil)
            h = max(0, view.bounds.maxY - local.minY)
        }
        ui.keyboard = h > 0 && keyField.isFirstResponder
        if h == keyboardHeight { return }
        keyboardHeight = h
        UIView.animate(withDuration: 0.25) {
            self.view.setNeedsLayout()
            self.view.layoutIfNeeded()
        }
    }

    /// 输入法正在组字（拼音等）的内容，显示在快捷键栏上方
    private func setComposing(_ s: String) {
        composingLabel.text = s
        composingLabel.isHidden = s.isEmpty
        view.setNeedsLayout()
    }

    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if !hardwareKeys(presses, true, typing: false) { super.pressesBegan(presses, with: event) }
    }

    override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if !hardwareKeys(presses, false, typing: false) { super.pressesEnded(presses, with: event) }
    }

    /// 外接键盘发给终端的键。`typing`：输入框拿着键盘（打的字交给它，输入法要组字），只拦特殊键和 Ctrl / Alt 的组合；
    /// 不然（软键盘收起来了）所有的键都在这里发。⌘ 的组合键留给系统（⌘V 粘贴、⌘Tab……）
    private func hardwareKeys(_ presses: Set<UIPress>, _ down: Bool, typing: Bool) -> Bool {
        if typing && keyField.markedTextRange != nil { return false }
        var handled = false
        for p in presses {
            guard let k = p.key else { continue }
            let f = k.modifierFlags
            if f.contains(.control), KeyMap.code(hid: k.keyCode.rawValue) == "Tab" {
                handled = true
                if down, let index = session.tabs.firstIndex(where: { $0 === session.active }) {
                    let count = session.tabs.count
                    let delta = f.contains(.shift) ? count - 1 : 1
                    session.select(session.tabs[(index + delta) % count])
                }
                continue
            }
            guard active else { continue }
            if f.contains(.command) { continue }
            let ctrl = f.contains(.control)
            let alt = f.contains(.alternate)
            if let name = Self.namedKey(k.keyCode.rawValue, typing: typing) {
                handled = true
                if down { keys.key(name, shift: f.contains(.shift), ctrl: ctrl, alt: alt) }
            } else if ctrl || alt || !typing {
                let s = ctrl || alt ? k.charactersIgnoringModifiers : k.characters
                guard !s.isEmpty else { continue }
                handled = true
                if down { keys.text(s, ctrl: ctrl, alt: alt) }
            }
        }
        return handled
    }

    /// 按名字发的键。输入框拿着键盘时回车、退格交给它（输入法可能要用）
    private static func namedKey(_ hid: Int, typing: Bool) -> String? {
        guard let code = KeyMap.code(hid: hid) else { return nil }
        switch code {
        case "Enter", "NumpadEnter": return typing ? nil : "Enter"
        case "Backspace": return typing ? nil : "Backspace"
        case "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Escape", "Tab", "Home", "End", "PageUp", "PageDown",
             "Delete", "Insert":
            return code
        default:
            return code.count <= 3 && code.hasPrefix("F") ? code : nil
        }
    }

    // ───────────────────────────── 手势、菜单 ─────────────────────────────

    /// 画布上的手势：点一下弹出键盘，长按复制文字，响铃时震一下（最多一秒一次）
    private func gesture(_ g: TerminalSession.Gesture) {
        switch g {
        case .tap:
            setKeyboard(true)
        case .longPress:
            UIImpactFeedbackGenerator(style: .medium).impactOccurred()
            openCopy()
        case .bell:
            let now = CACurrentMediaTime()
            if now - lastBell > 1 {
                lastBell = now
                UIImpactFeedbackGenerator(style: .light).impactOccurred()
            }
        }
    }

    private func paste() {
        guard let text = UIPasteboard.general.string, !text.isEmpty else {
            app.show(L.t("clipboard_empty"))
            return
        }
        session.paste(text)
    }

    private func openCopy() {
        session.copyText { [weak self] text in
            guard let self, self.presentedViewController == nil else { return }
            let nav = UINavigationController(rootViewController: TerminalCopyController(text: text) { [weak self] in
                self?.app.show(L.t("copied"))
            })
            nav.overrideUserInterfaceStyle = .dark
            if let sheet = nav.sheetPresentationController {
                sheet.detents = [.medium(), .large()]
                sheet.prefersGrabberVisible = true
            }
            self.setKeyboard(false)
            self.present(nav, animated: true)
        }
    }

    private func showHelp() {
        let a = UIAlertController(title: L.t("terminal"), message: L.t("terminal_help"), preferredStyle: .alert)
        a.addAction(UIAlertAction(title: L.t("close"), style: .cancel))
        present(a, animated: true)
    }

    private func rename(_ tab: TerminalSession.Tab) {
        let a = UIAlertController(title: L.t("terminal_rename"), message: nil, preferredStyle: .alert)
        a.addTextField { $0.text = tab.label; $0.clearButtonMode = .whileEditing }
        a.addAction(UIAlertAction(title: L.t("cancel"), style: .cancel))
        a.addAction(UIAlertAction(title: L.t("save"), style: .default) { [weak a] _ in
            let text = a?.textFields?.first?.text?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            tab.label = text.isEmpty ? "#\(tab.id)" : String(text.prefix(24))
        })
        present(a, animated: true)
    }

    private func confirmClose() {
        let tab = session.active
        let title = "\(session.hostName) · \(tab.label)"
        let a = UIAlertController(title: L.t("terminal_close_title"), message: L.t("terminal_close_text", title), preferredStyle: .alert)
        a.addAction(UIAlertAction(title: L.t("cancel"), style: .cancel))
        a.addAction(UIAlertAction(title: L.t("terminal_close"), style: .destructive) { [weak self] _ in self?.session.closeTab(tab) })
        present(a, animated: true)
    }
}

/// 终端界面的状态（SwiftUI 部分观察）
@Observable
final class TerminalUIState {
    /// 软键盘开着
    var keyboard = false
}

/// 远程终端的键盘：软键盘打的字、快捷键栏的特殊键、外接键盘，都交给 TerminalSession。
/// Ctrl / Alt 在快捷键栏上是“粘滞”的（和远程画面的快捷键栏一样）：点一下只对下一个键有效，再点一下锁定，再点取消。
/// 比如点 Ctrl 再在软键盘上打 c，发出去的就是 Ctrl+C（0x03）
@Observable
final class TerminalKeyState {
    var ctrl: KeyboardState.Sticky = .off
    var alt: KeyboardState.Sticky = .off
    @ObservationIgnored weak var session: TerminalSession?
    @ObservationIgnored var screen: Int64 = 0

    func toggleCtrl() { ctrl = Self.next(ctrl) }
    func toggleAlt() { alt = Self.next(alt) }

    private static func next(_ s: KeyboardState.Sticky) -> KeyboardState.Sticky {
        switch s {
        case .off: return .once
        case .once: return .locked
        case .locked: return .off
        }
    }

    private func consumeOnce() {
        if ctrl == .once { ctrl = .off }
        if alt == .once { alt = .off }
    }

    /// 按一个特殊键（KeyboardEvent.key：Escape、ArrowUp……），带上快捷键栏上点了的修饰键
    func key(_ name: String, shift: Bool = false, ctrl withCtrl: Bool = false, alt withAlt: Bool = false) {
        guard session?.active.screen == screen else { return }
        session?.key(name, ctrl: withCtrl || ctrl != .off, alt: withAlt || alt != .off, shift: shift)
        consumeOnce()
    }

    /// 打的字
    func text(_ s: String, ctrl withCtrl: Bool = false, alt withAlt: Bool = false) {
        guard !s.isEmpty, session?.active.screen == screen else { return }
        session?.text(s, ctrl: withCtrl || ctrl != .off, alt: withAlt || alt != .off)
        consumeOnce()
    }
}

/// 复制文字：终端里最近的输出，选中一段复制，或者全部复制
final class TerminalCopyController: UIViewController {
    private let text: String
    private let copied: () -> Void
    private let textView = UITextView()
    private var scrolled = false

    init(text: String, copied: @escaping () -> Void) {
        self.text = text
        self.copied = copied
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError() }

    override func viewDidLoad() {
        super.viewDidLoad()
        title = L.t("terminal_copy")
        view.backgroundColor = TerminalCanvas.background
        textView.isEditable = false
        textView.isSelectable = true
        textView.backgroundColor = TerminalCanvas.background
        textView.textColor = text.isEmpty ? .gray : UIColor(red: 0.89, green: 0.9, blue: 0.94, alpha: 1)
        textView.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        textView.textContainerInset = UIEdgeInsets(top: 12, left: 10, bottom: 12, right: 10)
        textView.text = text.isEmpty ? L.t("terminal_copy_empty") : text
        textView.frame = view.bounds
        textView.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(textView)
        navigationItem.prompt = text.isEmpty ? nil : L.t("terminal_copy_hint")
        navigationItem.leftBarButtonItem = UIBarButtonItem(systemItem: .close, primaryAction: UIAction { [weak self] _ in
            self?.dismiss(animated: true)
        })
        if !text.isEmpty {
            navigationItem.rightBarButtonItem = UIBarButtonItem(title: L.t("terminal_copy_all"), primaryAction: UIAction { [weak self] _ in
                guard let self else { return }
                UIPasteboard.general.string = self.text
                self.copied()
                self.dismiss(animated: true)
            })
        }
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        // 一打开就在最后（最新的输出）
        guard !scrolled, !text.isEmpty, textView.bounds.height > 0 else { return }
        scrolled = true
        let y = max(0, textView.contentSize.height - textView.bounds.height + textView.adjustedContentInset.bottom)
        textView.setContentOffset(CGPoint(x: 0, y: y), animated: false)
    }
}

/// 把远程终端（UIKit）全屏推出来、收回去（AppModel.showingTerminal 改了就调用），和远程画面的 SessionPresenter 一样
enum TerminalPresenter {
    static func sync(_ app: AppModel) {
        guard let root = UIApplication.shared.connectedScenes.compactMap({ ($0 as? UIWindowScene)?.keyWindow }).first?.rootViewController else { return }
        let current = find(root)
        if app.showingTerminal, let s = app.terminal {
            if current?.session === s { return }
            if let current { current.dismiss(animated: false) }
            let vc = TerminalController(app: app, session: s)
            var host = root
            while let p = host.presentedViewController, !(p is TerminalController) { host = p }
            host.present(vc, animated: true)
        } else if let current, !current.isBeingDismissed {
            current.presentingViewController?.dismiss(animated: true)
        }
    }

    private static func find(_ root: UIViewController) -> TerminalController? {
        var v: UIViewController? = root
        while let c = v {
            if let t = c as? TerminalController { return t }
            v = c.presentedViewController
        }
        return nil
    }
}
