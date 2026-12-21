import Foundation
import Observation
import UIKit

/// 一台电脑一条连接。每个标签独立持有 Rust 终端屏幕、重连位置和流量窗口。
/// pump 所在的线程解析终端输出，主线程只收到处理后的字节数、响铃和应答。
@Observable
final class TerminalSession {
    /// 终端现在怎么样（会话连着的时候）：正在开 / 接回、开着、里面的程序退出了、开不了
    enum TermState { case opening, open, exited, failed }

    /// 开不了的原因（Rust 的 `TermError`：unavailable / noUser / tooMany / expired / spawnFailed）和技术信息
    struct TermError: Equatable {
        var error: String
        var detail: String?
    }

    /// 画布上的手势，界面来处理
    enum Gesture { case tap, longPress, bell }

    let code: String
    var server: String { client.address }
    var deviceId: String { deviceKey(server, code) }
    private(set) var phase: RemoteSession.Phase = .connecting
    private(set) var hostName: String
    private(set) var hostOs: String
    /// 对方报告的平台（Hello 之后才有）
    private(set) var platform: OsKind = .unknown
    /// 往返时延（输入、输出都走控制通道）
    private(set) var rttMs: Double?
    /// 安全码（连上之后才有）：对方屏幕上显示的是同一个
    private(set) var safety: String?
    @Observable
    final class Tab: Identifiable {
        let id: Int
        var label: String
        var unread = false
        var state: TermState = .opening
        var exitCode: Int?
        var error: TermError?
        var screen: Int64
        @ObservationIgnored var cols: Int
        @ObservationIgnored var rows: Int
        @ObservationIgnored var term = 0
        @ObservationIgnored var token: String?
        @ObservationIgnored var received: Int64 = 0
        @ObservationIgnored var replay: Int64 = 0
        @ObservationIgnored var acked: Int64 = 0
        @ObservationIgnored var ack: DispatchWorkItem?
        @ObservationIgnored var timeout: DispatchWorkItem?

        init(_ number: Int, cols: Int, rows: Int) {
            id = number
            label = "#\(number)"
            self.cols = cols
            self.rows = rows
            screen = Native.screenCreate(cols, rows)
        }

        func cancelTimers() {
            ack?.cancel()
            ack = nil
            timeout?.cancel()
            timeout = nil
        }

        func dispose() {
            cancelTimers()
            Native.screenRelease(screen)
            screen = 0
        }
    }

    static let maxTabs = 8
    private(set) var tabs: [Tab]
    private(set) var active: Tab
    var termState: TermState { active.state }
    var exitCode: Int? { active.exitCode }
    var termError: TermError? { active.error }
    private(set) var fontSize: Int
    @ObservationIgnored var refresh: (() -> Void)?
    @ObservationIgnored var presented = false

    @ObservationIgnored var onPhase: ((RemoteSession.Phase) -> Void)?
    @ObservationIgnored var onGesture: ((Gesture) -> Void)?

    /// 对方的平台：连上之后以对方报告的为准，之前按系统名称猜
    var os: OsKind { platform != .unknown ? platform : OsKind.of(hostOs) }

    @ObservationIgnored private weak var app: AppModel?
    @ObservationIgnored private let client: ControllerClient
    @ObservationIgnored private let saved: SavedDevice?
    @ObservationIgnored private var resume: String?
    @ObservationIgnored private var hostKey: String?
    @ObservationIgnored private var pairing: String?
    @ObservationIgnored private let wake = NSCondition()
    @ObservationIgnored private var woken = false
    @ObservationIgnored private var closed = false
    @ObservationIgnored private var connectedOnce = false
    @ObservationIgnored private var handle: Int64 = 0
    @ObservationIgnored private var sid: Int64 = -1
    @ObservationIgnored private var handlerIds: [UUID] = []

    // ── 终端的状态（主线程）──

    @ObservationIgnored private var nextTerm = 0
    @ObservationIgnored private var nextNumber = 1

    /// 终端会话用不上画质，Rust 那边要一个：按默认的
    private static let settings = Quality(fps: 30, kbps: 4000, maxShort: 1080, adaptive: true, codec: .h264)
    /// 一次最多粘贴这么多（和桌面一样）
    static let maxPaste = 512 * 1024
    /// 一条输入最多这么多个字（长的粘贴分几条发）
    private static let inputChunk = 16 * 1024
    static let fontRange = 8...28

    init(app: AppModel, code: String, pairing: String?) {
        self.app = app
        let client = app.controller
        self.client = client
        self.code = code
        self.pairing = pairing
        saved = app.devices.get(deviceKey(client.address, code))
        resume = saved?.resume.isEmpty == false ? saved?.resume : nil
        hostKey = saved?.hostKey
        hostName = saved?.title ?? Code.format(code)
        hostOs = saved?.hostOs ?? ""
        let font = min(max(app.settings.terminalFont, Self.fontRange.lowerBound), Self.fontRange.upperBound)
        fontSize = font
        let b = UIScreen.main.bounds
        let tab = Tab(1, cols: min(max(Int((b.width - 8) / (CGFloat(font) * 0.6)), 20), 500),
                      rows: min(max(Int((b.height - 220) / (CGFloat(font) * 1.3)), 5), 300))
        tabs = [tab]
        active = tab
    }

    func select(_ tab: Tab) {
        guard !closed, tabs.contains(where: { $0 === tab }) else { return }
        tab.unread = false
        active = tab
    }

    func addTab() {
        guard !closed, nextTerm > 0, phase == .live, tabs.count < Self.maxTabs else { return }
        nextNumber += 1
        let tab = Tab(nextNumber, cols: active.cols, rows: active.rows)
        tabs.append(tab)
        select(tab)
        open(tab)
    }

    func closeTab(_ tab: Tab) {
        guard !closed, let index = tabs.firstIndex(where: { $0 === tab }) else { return }
        if tab.state == .open { command { Commands.terminalClose($0, tab.term) } }
        if tabs.count == 1 { app?.closeTerminal(self); return }
        tabs.remove(at: index)
        if active === tab { select(tabs[min(index, tabs.count - 1)]) }
        tab.dispose()
    }

    func start() {
        handlerIds.append(client.onHostOnline { [weak self] c in if c == self?.code { self?.signal() } })
        var was: ServerState?
        handlerIds.append(client.onServer { [weak self] s in
            if s.isConnected, was?.isConnected != true { self?.signal() }
            was = s
        })
        let t = Thread { [weak self] in self?.run() }
        t.name = "airhand-terminal"
        t.qualityOfService = .userInteractive
        t.start()
    }

    // ───────────────────────────── 连接 ─────────────────────────────

    private func signal() {
        wake.lock()
        woken = true
        wake.broadcast()
        wake.unlock()
    }

    private func sleep(_ seconds: Double) {
        wake.lock()
        if !woken && !closed { _ = wake.wait(until: Date().addingTimeInterval(seconds)) }
        woken = false
        wake.unlock()
    }

    /// 在主线程上改终端的状态（会话关了就不改了）
    private func ui(_ f: @escaping () -> Void) {
        DispatchQueue.main.async { if !self.closed { f() } }
    }

    private func setPhase(_ p: RemoteSession.Phase) {
        DispatchQueue.main.async {
            guard self.phase != .closed || p == .closed else { return }
            self.phase = p
            self.onPhase?(p)
        }
    }

    private func run() {
        client.acquire()
        defer {
            client.release()
            if closed { setPhase(.closed) }
        }
        var attempts = 0
        while !closed {
            if let p = waitServer(connectedOnce ? .infinity : 12) {
                setPhase(.failed(p))
                break
            }
            if closed { break }
            let h = client.handle
            // 终端会话用不上画质和声音（对方不采集画面）
            let route = DispatchQueue.main.sync { app?.settings.route ?? .auto }
            let cmd = Commands.connect(code: code, resume: resume, settings: Self.settings, hostKey: hostKey, pairing: pairing,
                                       audio: false, terminal: true, route: route)
            let r = Json.parse(Native.ctlCall(h, Json.string(cmd))) ?? ["err": ["kind": "failed", "detail": "bad reply"]]
            if closed {
                if let ok = r.obj("ok"), let s = ok.int("sid") { _ = Native.ctlCall(h, Json.string(Commands.disconnect(UInt32(s)))) }
                break
            }
            if let ok = r.obj("ok"), let s = ok.int("sid") {
                attempts = 0
                onConnected(h, ok, UInt32(s))
                guard let end = pump(h, UInt32(s)) else { break }
                sid = -1
                DispatchQueue.main.async { self.rttMs = nil }
                if closed { break }
                if !end.retry {
                    // 对方断开了我们、换了控制码：终端也结束了，凭证不再有用
                    if end.problem.kind == "kicked" || end.problem.kind == "codeChanged" {
                        resume = nil
                    }
                    setPhase(.ended(end.problem))
                    break
                }
                setPhase(.reconnecting(end.problem))
                sleep(0.8)
                continue
            }
            let p = Problem.parse(r.obj("err"))
            attempts += 1
            switch p.kind {
            // 和远程画面一样：带着凭证而对方不在线时等它上线
            case "hostOffline":
                setPhase(.waitingHost(p))
                sleep(60)
            // 重连凭证作废了：还没连上过就丢掉凭证、用控制码直接连；连上过就不再自动重连
            case "kicked":
                let retryPlain = resume != nil && !connectedOnce
                resume = nil
                if retryPlain { continue }
                setPhase(connectedOnce ? .ended(p) : .failed(p))
                return
            case "notConnected", "serverTimeout", "serverLost":
                if !connectedOnce && attempts >= 3 {
                    setPhase(.failed(p))
                    return
                }
                if connectedOnce { setPhase(.reconnecting(p)) }
                sleep(1.6)
            default:
                setPhase(connectedOnce ? .ended(p) : .failed(p))
                return
            }
        }
    }

    /// 等到连上服务器。返回 nil 表示连上了；第一次连接时等不到就返回原因（和 RemoteSession 一样）
    private func waitServer(_ limit: Double) -> Problem? {
        let start = Date()
        while !closed {
            switch client.state {
            case .connected:
                if client.handle != 0 { return nil }
            case .disconnected(let reason):
                if !connectedOnce && ["incompatible", "certMismatch", "failed"].contains(reason.kind) { return reason }
                if Date().timeIntervalSince(start) > limit { return reason }
            case .connecting:
                if Date().timeIntervalSince(start) > limit { return Problem(kind: "serverTimeout") }
            }
            Thread.sleep(forTimeInterval: 0.1)
        }
        return nil
    }

    /// 连上了（第一次和每次重连）：记进"我的设备"，开终端（断线前开着的就接回来）
    private func onConnected(_ h: Int64, _ ok: JSON, _ s: UInt32) {
        handle = h
        sid = Int64(s)
        resume = Resume.fromJson(ok.arr("resume")) ?? resume
        if let k = ok.str("hostKey"), !k.isEmpty { hostKey = k }
        pairing = nil
        connectedOnce = true
        let safety = ok.str("safety")
        let name = ok.str("hostName") ?? ""
        let os = ok.str("hostOs") ?? ""
        let r = resume ?? ""
        let key = hostKey
        ui {
            self.safety = safety?.isEmpty == false ? safety : nil
            if !name.isEmpty, self.saved?.alias.isEmpty != false { self.hostName = name }
            if !os.isEmpty { self.hostOs = os }
            // 和桌面一样：只记下这台电脑和重连凭证
            self.app?.devices.connected(server: self.server, code: self.code, name: name, os: os, resume: r, hostKey: key)
            if self.nextTerm == 0 {
                // 新页面先等被控端的列表；旧版不会发列表。
                DispatchQueue.main.asyncAfter(deadline: .now() + 3) { [weak self] in
                    guard let self, self.handle == h, self.sid == Int64(s) else { return }
                    self.restore([])
                }
            } else {
                self.tabs.forEach { self.open($0) }
            }
        }
        setPhase(.live)
        Log.info("terminal session connected to \(code) (\(name), \(os))")
    }

    /// 读会话数据直到会话结束。返回 (原因, 是否重连)；用户关闭时返回 nil
    private func pump(_ h: Int64, _ s: UInt32) -> (problem: Problem, retry: Bool)? {
        while !closed {
            if client.handle != h { return (Problem(kind: "serverLost", detail: "connection restarted"), true) }
            switch Native.ctlPollSession(h, s, 250) {
            case .timeout: continue
            case .gone: return (Problem(kind: "sessionEnded"), true)
            case .data(let b):
                // 终端会话只有事件（JSON），没有画面、声音
                guard b.first == UInt8(ascii: "{"), let e = Json.parse(b) else { continue }
                if e.str("type") == "closed" {
                    _ = Native.ctlCall(h, Json.string(Commands.disconnect(s)))
                    return (Problem.parse(e.obj("reason")), (e["retry"] as? Bool) ?? true)
                }
                handleEvent(e)
            }
        }
        return nil
    }

    private func handleEvent(_ e: JSON) {
        switch e.str("type") {
        case "hello":
            let p = OsKind.fromWire(e.str("platform"))
            let name = e.str("hostname") ?? ""
            ui {
                self.platform = p
                if !name.isEmpty, self.saved?.alias.isEmpty != false { self.hostName = name }
            }
        case "stats":
            let rtt = e.dbl("rttMs")
            ui { self.rttMs = rtt }
        case "terminalAvailable":
            let tokens = (e["terminals"] as? [JSON] ?? []).prefix(Self.maxTabs).compactMap { $0.str("token") }
            let connectedSid = sid
            ui { if self.sid == connectedSid { self.restore(tokens) } }
        case "terminalOpened", "terminalUpdate", "terminalExited", "terminalFailed":
            guard let term = e.int("term") else { return }
            ui {
                if let tab = self.tabs.first(where: { $0.term == term }) { self.event(e, tab) }
            }
        default: break
        }
    }

    // ───────────────────────────── 终端（主线程）─────────────────────────────

    /// 新页面恢复这个控制端留在被控端的标签；网络重连时沿用现有屏幕和字节位置。
    private func restore(_ tokens: [String]) {
        guard !closed, nextTerm == 0, sid >= 0 else { return }
        for _ in tokens.dropFirst() {
            nextNumber += 1
            tabs.append(Tab(nextNumber, cols: active.cols, rows: active.rows))
        }
        for (tab, token) in zip(tabs, tokens) { tab.token = token }
        tabs.forEach { open($0) }
    }

    /// 标签 id 不变；线上的 term 每次重新分配，过期的消息不再匹配。
    private func open(_ tab: Tab) {
        guard sid >= 0, tab.screen != 0, tab.state != .exited, tab.state != .failed else { return }
        tab.cancelTimers()
        tab.state = .opening
        nextTerm += 1
        let id = nextTerm
        tab.term = id
        let back = tab.token.map { (token: $0, offset: tab.received) }
        command { Commands.terminalOpen($0, id, cols: tab.cols, rows: tab.rows, resume: back, screen: tab.screen) }
        let w = DispatchWorkItem { [weak self, weak tab] in
            guard let self, let tab, tab.term == id, tab.state == .opening, self.sid >= 0 else { return }
            tab.error = TermError(error: "unavailable", detail: "no answer (the remote Airhand may be too old for terminals)")
            tab.state = .failed
        }
        tab.timeout = w
        DispatchQueue.main.asyncAfter(deadline: .now() + 15, execute: w)
    }

    private func event(_ e: JSON, _ tab: Tab) {
        switch e.str("type") {
        case "terminalOpened":
            guard tab.state == .opening else { return }
            tab.cancelTimers()
            let offset = (e["offset"] as? NSNumber)?.int64Value ?? 0
            if e.bool("resumed"), offset > tab.received { app?.show("\(tab.label) · " + L.t("terminal_gap")) }
            if !e.bool("resumed"), tab.token != nil { app?.show("\(tab.label) · " + L.t("terminal_new_shell")) }
            tab.token = e.str("token")
            if tab.label == "#\(tab.id)", let number = e.int("number") { tab.label = "#\(number)" }
            tab.replay = (e["replay"] as? NSNumber)?.int64Value ?? 0
            tab.received = offset
            tab.acked = offset
            tab.state = .open
            sendResize(tab)
        case "terminalUpdate":
            guard tab.state == .open else { return }
            tab.received += (e["bytes"] as? NSNumber)?.int64Value ?? 0
            if tab.received - tab.acked >= 32 * 1024 {
                tab.ack?.cancel()
                acknowledge(tab)
            } else if tab.ack == nil {
                let term = tab.term
                let w = DispatchWorkItem { [weak self, weak tab] in
                    if let tab, tab.term == term, tab.state == .open { self?.acknowledge(tab) }
                }
                tab.ack = w
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.03, execute: w)
            }
            if tab.received > tab.replay, let reply = e.str("reply"), !reply.isEmpty { send(reply, tab) }
            if tab === active {
                refresh?()
                if e.bool("bell") { onGesture?(.bell) }
            } else if !tab.unread {
                tab.unread = true
            }
        case "terminalExited":
            tab.cancelTimers()
            tab.token = nil
            tab.exitCode = e.int("code")
            tab.state = .exited
        case "terminalFailed":
            tab.cancelTimers()
            let error = e.str("error") ?? "unavailable"
            if error == "expired" { tab.token = nil }
            tab.error = TermError(error: error, detail: e.str("detail"))
            tab.state = .failed
        default: break
        }
    }

    private func acknowledge(_ tab: Tab) {
        tab.ack = nil
        tab.acked = tab.received
        command { Commands.terminalAck($0, tab.term, tab.received) }
    }

    /// 程序退出了 / 开不了之后，开一个新的终端
    func restart(_ tab: Tab) {
        guard !closed, tab.screen != 0 else { return }
        tab.dispose()
        tab.screen = Native.screenCreate(tab.cols, tab.rows)
        tab.token = nil
        tab.received = 0
        tab.exitCode = nil
        tab.error = nil
        tab.state = .opening
        open(tab)
    }

    private func sendResize(_ tab: Tab) {
        guard tab.state == .open else { return }
        command { Commands.terminalResize($0, tab.term, cols: tab.cols, rows: tab.rows) }
    }

    func resize(_ cols: Int, _ rows: Int) {
        let tab = active
        guard !closed, cols != tab.cols || rows != tab.rows else { return }
        tab.cols = cols
        tab.rows = rows
        _ = Native.screenAction(tab.screen, ["op": "resize", "cols": cols, "rows": rows])
        sendResize(tab)
        refresh?()
    }

    private func send(_ d: String, _ tab: Tab) {
        guard sid >= 0, tab.state == .open else { return }
        var rest = d.unicodeScalars[...]
        while !rest.isEmpty {
            let end = rest.index(rest.startIndex, offsetBy: Self.inputChunk, limitedBy: rest.endIndex) ?? rest.endIndex
            let part = String(rest[..<end])
            rest = rest[end...]
            command { Commands.terminalInput($0, tab.term, part) }
        }
    }

    private func input(_ action: JSON) {
        guard !closed, sid >= 0, phase == .live, active.state == .open else { return }
        send(Native.screenAction(active.screen, action), active)
        refresh?()
    }

    func key(_ name: String, ctrl: Bool = false, alt: Bool = false, shift: Bool = false) {
        let mods = (ctrl ? 4 : 0) + (alt ? 2 : 0) + (shift ? 1 : 0)
        input(["op": "key", "name": name, "mods": mods])
    }

    /// 软键盘 / 外接键盘打的字
    func text(_ s: String, ctrl: Bool = false, alt: Bool = false) {
        guard !s.isEmpty else { return }
        input(["op": "text", "text": s, "mods": (ctrl ? 4 : 0) + (alt ? 2 : 0)])
    }

    func paste(_ s: String) {
        guard !s.isEmpty else { return }
        guard s.utf16.count <= Self.maxPaste else { app?.show(L.t("terminal_too_long")); return }
        input(["op": "paste", "text": s, "enter": false])
    }

    func setFont(_ size: Int) {
        let s = min(max(size, Self.fontRange.lowerBound), Self.fontRange.upperBound)
        if fontSize != s { fontSize = s }
        if app?.settings.terminalFont != s { app?.settings.terminalFont = s }
    }

    func scroll(_ lines: Int, x: Int, y: Int) {
        input(["op": "scroll", "lines": lines, "x": max(0, x), "y": max(0, y)])
    }

    /// 回到最新的输出
    func scrollToBottom() { input(["op": "bottom"]) }

    /// 最近的输出的文字（"复制文字"）
    func copyText(_ done: @escaping (String) -> Void) {
        let screen = active.screen
        DispatchQueue.global(qos: .userInitiated).async {
            let text = Native.screenAction(screen, ["op": "copy"])
            DispatchQueue.main.async { [weak self] in
                if self?.active.screen == screen { done(text) }
            }
        }
    }

    // ───────────────────────────── 其他 ─────────────────────────────

    /// 给当前会话发命令（`make` 拿到会话的 sid）。没连上时丢掉
    private func command(_ make: (UInt32) -> JSON) {
        let h = handle
        let s = sid
        guard h != 0, s >= 0, !closed else { return }
        let cmd = make(UInt32(s))
        let r = Native.ctlCall(h, Json.string(cmd))
        if r.contains("\"err\"") { Log.warn("\(cmd.str("cmd") ?? "?") failed: \(r)") }
    }

    /// 立即重试（等对方上线时用户点了"重试"）
    func retryNow() { signal() }

    /// 断开并释放本地屏幕，终端继续在被控端运行。只有 closeTab 才结束程序。
    func close() {
        if closed { return }
        let (h, s) = (handle, sid)
        closed = true
        signal()
        handlerIds.forEach { client.removeHandler($0) }
        tabs.forEach { $0.dispose() }
        if h != 0, s >= 0 {
            DispatchQueue.global().async {
                _ = Native.ctlCall(h, Json.string(Commands.disconnect(UInt32(s))))
            }
        }
        if case .failed = phase {} else { phase = .closed }
    }
}
