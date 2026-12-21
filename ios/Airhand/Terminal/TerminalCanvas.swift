import CoreText
import UIKit

/// Only the selected tab owns a display list. A keyboard animation or cursor
/// blink reuses shaped Core Text lines without crossing the Rust boundary.
final class TerminalCanvas: UIView {
    static let background = UIColor(red: 11 / 255, green: 13 / 255, blue: 20 / 255, alpha: 1)
    private static let cursor = UIColor(red: 170 / 255, green: 184 / 255, blue: 1, alpha: 0.76)
    private let session: TerminalSession
    private var screen: Int64 = 0
    private var dirty = true
    private var full = true
    private var fontSize = 0
    private var fonts: [UIFont] = []
    private var cw: CGFloat = 1
    private var ch: CGFloat = 1
    private var baseline: CGFloat = 0
    private var shift: CGFloat = 0
    private var cursorX = 0
    private var cursorY = 0
    private var flags = 0
    private var offset = 0
    private var history = 0
    private var blinkOn = true
    private var blink: Timer?
    private var resize: DispatchWorkItem?
    private var sync: DispatchWorkItem?
    private var lastSize = CGSize.zero
    private var rows: [[Run]] = []
    private struct Run {
        let x: CGFloat
        let width: CGFloat
        let bg: CGColor?
        let line: CTLine
        let scale: CGFloat
    }

    var covered: CGFloat = 0 {
        didSet { if covered != oldValue { setNeedsDisplay() } }
    }

    init(session: TerminalSession) {
        self.session = session
        super.init(frame: .zero)
        backgroundColor = Self.background
        isOpaque = true
        clipsToBounds = true
        contentMode = .redraw
        let tap = UITapGestureRecognizer(target: self, action: #selector(tapped))
        let hold = UILongPressGestureRecognizer(target: self, action: #selector(held(_:)))
        tap.require(toFail: hold)
        addGestureRecognizer(tap)
        addGestureRecognizer(hold)
        let pan = UIPanGestureRecognizer(target: self, action: #selector(panned(_:)))
        pan.maximumNumberOfTouches = 1
        addGestureRecognizer(pan)
        // UIKit supplies momentum for indirect scrolling. Don't run the touch fling a second time.
        let wheel = UIPanGestureRecognizer(target: self, action: #selector(wheeled(_:)))
        wheel.allowedScrollTypesMask = .all
        wheel.allowedTouchTypes = []
        wheel.cancelsTouchesInView = false
        addGestureRecognizer(wheel)
        addGestureRecognizer(UIPinchGestureRecognizer(target: self, action: #selector(pinched(_:))))
        configure()
    }

    required init?(coder: NSCoder) { fatalError() }

    func configure() {
        guard screen != session.active.screen || fontSize != session.fontSize else { return }
        stopFling()
        wheelRest = 0
        screen = session.active.screen
        fontSize = session.fontSize
        let size = CGFloat(fontSize)
        fonts = (0..<4).map { style in
            let f = UIFont.monospacedSystemFont(ofSize: size, weight: style & 1 == 0 ? .regular : .bold)
            let traits = f.fontDescriptor.symbolicTraits.union(.traitItalic)
            if style & 2 != 0, let descriptor = f.fontDescriptor.withSymbolicTraits(traits) {
                return UIFont(descriptor: descriptor, size: size)
            }
            return f
        }
        let font = fonts[0]
        cw = ("M" as NSString).size(withAttributes: [.font: font]).width
        ch = ceil(max(font.lineHeight, size * 1.3))
        baseline = (ch + font.ascender + font.descender) / 2
        rows.removeAll(keepingCapacity: true)
        flags = 0
        full = true
        fit()
        refresh()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        if bounds.size != lastSize {
            lastSize = bounds.size
            fit()
        }
    }

    private func fit() {
        resize?.cancel()
        guard bounds.width > 8, bounds.height > 4 else { return }
        let cols = min(500, max(2, Int((bounds.width - 8) / cw)))
        let lines = min(300, max(1, Int((bounds.height - 4) / ch)))
        let work = DispatchWorkItem { [weak self] in
            guard let self, self.screen == self.session.active.screen else { return }
            self.session.resize(cols, lines)
        }
        resize = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.08, execute: work)
    }

    func refresh() {
        dirty = true
        blinkOn = true
        setNeedsDisplay()
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil {
            stopFling()
            blink?.invalidate()
            blink = nil
            resize?.cancel()
            sync?.cancel()
        } else {
            full = true
            fit()
            refresh()
        }
    }

    private func updateBlink() {
        if flags & 3 == 0 || flags & 4 == 0 || window == nil {
            blink?.invalidate()
            blink = nil
            blinkOn = true
        } else if blink == nil {
            blink = Timer.scheduledTimer(withTimeInterval: 0.55, repeats: true) { [weak self] _ in
                self?.blinkOn.toggle()
                self?.setNeedsDisplay()
            }
        }
    }

    private static func color(_ argb: UInt32) -> UIColor {
        UIColor(red: CGFloat((argb >> 16) & 255) / 255, green: CGFloat((argb >> 8) & 255) / 255,
                blue: CGFloat(argb & 255) / 255, alpha: 1)
    }

    /// See crates/airhand-mobile/src/terminal/frame.rs. Only damaged rows are replaced.
    private func readFrame() {
        guard screen != 0, screen == session.active.screen else { return }
        guard let data = Native.screenFrame(screen, full: full) else {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.016) { [weak self] in self?.setNeedsDisplay() }
            return
        }
        dirty = false
        full = false
        data.withUnsafeBytes { (b: UnsafeRawBufferPointer) in
            var i = 0
            func word() -> Int {
                defer { i += 2 }
                return Int(UInt16(littleEndian: b.loadUnaligned(fromByteOffset: i, as: UInt16.self)))
            }
            func color() -> UInt32 {
                defer { i += 4 }
                return UInt32(littleEndian: b.loadUnaligned(fromByteOffset: i, as: UInt32.self))
            }
            _ = word()
            let count = word()
            cursorX = word()
            cursorY = word()
            flags = word()
            offset = word()
            history = word()
            if rows.count != count { rows = Array(repeating: [], count: count) }
            while i < b.count {
                let y = word()
                let runs = word()
                rows[y].removeAll(keepingCapacity: true)
                for _ in 0..<runs {
                    let x = CGFloat(word()) * cw
                    let width = CGFloat(word()) * cw
                    let fg = color()
                    let bg = color()
                    let style = word()
                    let len = word()
                    let text = String(decoding: b[i..<(i + len)], as: UTF8.self)
                    i += len
                    var attrs: [NSAttributedString.Key: Any] = [
                        .font: fonts[style & 3], .foregroundColor: Self.color(fg), .ligature: 0, .kern: 0,
                    ]
                    if style & 4 != 0 { attrs[.underlineStyle] = NSUnderlineStyle.single.rawValue }
                    if style & 8 != 0 { attrs[.strikethroughStyle] = NSUnderlineStyle.single.rawValue }
                    let line = CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: attrs))
                    let actual = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
                    rows[y].append(Run(x: x, width: width, bg: bg == 0xff0b0d14 ? nil : Self.color(bg).cgColor,
                                       line: line, scale: min(1, width / max(1, actual))))
                }
            }
        }
        sync?.cancel()
        if flags & 16 != 0 {
            let work = DispatchWorkItem { [weak self] in self?.refresh() }
            sync = work
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.16, execute: work)
        }
        updateBlink()
    }

    override func draw(_ rect: CGRect) {
        guard let ctx = UIGraphicsGetCurrentContext() else { return }
        if dirty { readFrame() }
        ctx.setFillColor(Self.background.cgColor)
        ctx.fill(rect)
        let visible = max(1, bounds.height - covered)
        let bottom = offset > 0 ? rows.count : cursorY + 1
        shift = max(0, min(covered, 5 + CGFloat(bottom) * ch - visible))
        ctx.clip(to: CGRect(x: 0, y: 0, width: bounds.width, height: visible))
        for (y, row) in rows.enumerated() {
            let top = 2 + CGFloat(y) * ch - shift
            if top + ch < 0 || top >= visible { continue }
            for run in row {
                if let bg = run.bg {
                    ctx.setFillColor(bg)
                    ctx.fill(CGRect(x: 4 + run.x, y: top, width: run.width, height: ch))
                }
                ctx.textMatrix = CGAffineTransform(scaleX: run.scale, y: -1)
                ctx.textPosition = CGPoint(x: 4 + run.x, y: top + baseline)
                CTLineDraw(run.line, ctx)
            }
        }
        if blinkOn, flags & 3 != 0 {
            let shape = flags & 3
            let y = 2 + CGFloat(cursorY) * ch - shift
            ctx.setFillColor(Self.cursor.cgColor)
            ctx.fill(CGRect(x: 4 + CGFloat(cursorX) * cw, y: shape == 2 ? y + ch - 2 : y,
                            width: shape == 3 ? 2 : cw, height: shape == 2 ? 2 : ch))
        }
        if offset > 0, history > 0 {
            let h = max(12, visible * CGFloat(rows.count) / CGFloat(history + rows.count))
            let y = (visible - h) * (1 - CGFloat(offset) / CGFloat(history))
            ctx.setFillColor(Self.cursor.cgColor)
            ctx.fill(CGRect(x: bounds.width - 3, y: y, width: 3, height: h))
        }
    }

    private var startFont: CGFloat = 0
    private var rest: CGFloat = 0
    private var wheelRest: CGFloat = 0
    private var fling: CADisplayLink?
    private var velocity: CGFloat = 0

    @objc private func tapped() {
        stopFling()
        session.onGesture?(.tap)
    }

    @objc private func held(_ g: UILongPressGestureRecognizer) {
        if g.state == .began {
            stopFling()
            session.onGesture?(.longPress)
        }
    }

    @objc private func pinched(_ g: UIPinchGestureRecognizer) {
        if g.state == .began { stopFling(); startFont = CGFloat(fontSize) }
        if g.state == .changed { session.setFont(Int((startFont * g.scale).rounded())) }
    }

    private func scroll(_ dy: CGFloat, _ point: CGPoint) {
        guard screen == session.active.screen else { return }
        rest += dy
        let n = Int(rest / ch)
        guard n != 0 else { return }
        rest -= CGFloat(n) * ch
        scrollLines(n, point)
    }

    private func scrollLines(_ n: Int, _ point: CGPoint) {
        session.scroll(n, x: Int((point.x - 4) / cw), y: Int((point.y + shift - 2) / ch))
    }

    @objc private func wheeled(_ g: UIPanGestureRecognizer) {
        guard screen == session.active.screen, g.state == .began || g.state == .changed || g.state == .ended else { return }
        if g.state == .began { stopFling() }
        let dy = g.translation(in: self).y
        g.setTranslation(.zero, in: self)
        if wheelRest * dy < 0 { wheelRest = 0 }
        wheelRest += dy
        let n = Int(wheelRest / ch)
        guard n != 0 else { return }
        wheelRest -= CGFloat(n) * ch
        scrollLines(n, g.location(in: self))
    }

    @objc private func panned(_ g: UIPanGestureRecognizer) {
        switch g.state {
        case .began:
            stopFling()
            rest = 0
        case .changed:
            scroll(g.translation(in: self).y, g.location(in: self))
            g.setTranslation(.zero, in: self)
        case .ended where flags & 8 == 0:
            velocity = g.velocity(in: self).y
            if abs(velocity) > 250 {
                fling = CADisplayLink(target: self, selector: #selector(step(_:)))
                fling?.add(to: .main, forMode: .common)
            }
        default: break
        }
    }

    private func stopFling() {
        fling?.invalidate()
        fling = nil
    }

    @objc private func step(_ link: CADisplayLink) {
        guard flags & 8 == 0, abs(velocity) > 20, velocity > 0 ? offset < history : offset > 0 else {
            stopFling()
            return
        }
        let dt = min(link.targetTimestamp - link.timestamp, 0.05)
        scroll(velocity * CGFloat(dt), .zero)
        velocity *= CGFloat(exp(-dt / 0.325))
    }
}
