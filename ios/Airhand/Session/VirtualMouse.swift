import UIKit

/// 顶部把手，下方等宽的左键、滚轮和右键。外面的手指仍交给画面或游戏按键。
final class VirtualMouseView: UIView {
    var moved: (VirtualMouse) -> Void = { _ in }
    var holding: (Bool) -> Void = { _ in }
    private let output: GameOutput
    private var mouse: VirtualMouse?
    private var area: CGRect = .zero

    private enum Part {
        case grip, left, wheel, right

        var bind: String? {
            switch self {
            case .left: return "mouse:left"
            case .right: return "mouse:right"
            default: return nil
            }
        }
    }

    private struct Contact {
        let part: Part
        let start: CGPoint
        let original: VirtualMouse
        var dragging = false
        var sent = 0
    }

    private var contacts: [ObjectIdentifier: Contact] = [:]

    init(output: GameOutput) {
        self.output = output
        super.init(frame: .zero)
        backgroundColor = .clear
        isOpaque = false
        isHidden = true
        isMultipleTouchEnabled = true
        contentMode = .redraw
    }

    required init?(coder: NSCoder) { fatalError() }

    func apply(_ settings: VirtualMouse?) {
        var next = settings?.enabled == true ? settings : nil
        if let s = next {
            next?.x = min(1, max(0, s.x))
            next?.y = min(1, max(0, s.y))
            next?.size = min(VirtualMouse.sizes.upperBound, max(VirtualMouse.sizes.lowerBound, s.size))
            next?.opacity = min(VirtualMouse.opacities.upperBound, max(VirtualMouse.opacities.lowerBound, s.opacity))
        }
        guard mouse != next else { return }
        reset()
        mouse = next
        isHidden = next == nil
        alpha = CGFloat(next?.opacity ?? 100) / 100
        place(in: area)
        setNeedsDisplay()
    }

    func place(in area: CGRect) {
        self.area = area
        guard let mouse, area.width > 0, area.height > 0 else { frame = .zero; return }
        let k = min(CGFloat(mouse.size) / 100, area.width / 180, area.height / 96)
        let w = 180 * k, h = 96 * k
        frame = CGRect(x: area.minX + (area.width - w) * mouse.x, y: area.minY + (area.height - h) * mouse.y, width: w, height: h)
    }

    private func pressed(_ part: Part) -> Bool {
        contacts.values.contains { $0.part == part }
    }

    private func changed() {
        holding(pressed(.left) || pressed(.right))
        setNeedsDisplay()
    }

    /// 用父视图坐标，面板移动后仍以最初落点为准。滑出按键、跨过分界也不换区。
    func begin(_ id: ObjectIdentifier, at p: CGPoint) {
        guard let mouse, contacts[id] == nil, frame.contains(p) else { return }
        let part: Part
        if p.y < frame.minY + frame.height / 3 { part = .grip }
        else if p.x < frame.minX + frame.width / 3 { part = .left }
        else if p.x >= frame.maxX - frame.width / 3 { part = .right }
        else { part = .wheel }
        if part.bind == nil && pressed(part) { return }
        contacts[id] = Contact(part: part, start: p, original: mouse)
        if let key = part.bind {
            output.press(key)
            output.tick()
        }
        changed()
    }

    func move(_ id: ObjectIdentifier, to p: CGPoint) {
        guard var c = contacts[id] else { return }
        let dx = p.x - c.start.x, dy = p.y - c.start.y
        switch c.part {
        case .grip:
            guard c.dragging || hypot(dx, dy) >= 8 else { return }
            c.dragging = true
            let w = area.width - frame.width, h = area.height - frame.height
            if w > 0 { mouse?.x = min(1, max(0, c.original.x + dx / w)) }
            if h > 0 { mouse?.y = min(1, max(0, c.original.y + dy / h)) }
            place(in: area)
        case .wheel:
            // 向上拨为正，24 点一格（120）。从起点算累计值，慢慢滑也不丢小数。
            guard c.dragging || abs(dy) >= 4 else { return }
            c.dragging = true
            let total = Int(-dy * 5)
            if total != c.sent { output.send([Input.wheel(0, total - c.sent)]) }
            c.sent = total
        case .left, .right: return
        }
        contacts[id] = c
    }

    func end(_ id: ObjectIdentifier, cancelled: Bool = false) {
        guard let c = contacts.removeValue(forKey: id) else { return }
        if let key = c.part.bind { output.release(key) }
        if c.part == .grip, let mouse, mouse != c.original {
            if cancelled {
                self.mouse = c.original
                place(in: area)
            } else {
                moved(mouse) // 松手才保存一次
            }
        }
        changed()
    }

    func reset() {
        for id in Array(contacts.keys) { end(id, cancelled: true) }
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        // 外接鼠标的左右键已经由 GCMouse 发出，不能在这里再点一次。
        for t in touches where t.type != .indirectPointer { begin(ObjectIdentifier(t), at: t.location(in: superview)) }
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        for t in touches { move(ObjectIdentifier(t), to: t.location(in: superview)) }
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        for t in touches {
            move(ObjectIdentifier(t), to: t.location(in: superview))
            end(ObjectIdentifier(t))
        }
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        for t in touches { end(ObjectIdentifier(t), cancelled: true) }
    }

    override func draw(_ rect: CGRect) {
        guard let ctx = UIGraphicsGetCurrentContext(), bounds.width > 0 else { return }
        ctx.scaleBy(x: bounds.width / 180, y: bounds.height / 96)
        let accent = UIColor(red: 0.36, green: 0.49, blue: 1, alpha: 1)
        let panel = UIBezierPath(roundedRect: CGRect(x: 0, y: 0, width: 180, height: 96), cornerRadius: 18)
        UIColor(red: 0.08, green: 0.095, blue: 0.14, alpha: 1).setFill()
        panel.fill()
        UIColor(white: 1, alpha: 0.55).setStroke()
        panel.lineWidth = 1.5
        panel.stroke()
        (pressed(.grip) ? accent : UIColor(white: 1, alpha: 0.82)).setFill()
        UIBezierPath(roundedRect: CGRect(x: 66, y: 13.5, width: 48, height: 5), cornerRadius: 2.5).fill()
        UIColor(white: 1, alpha: 0.3).setStroke()
        ctx.setLineWidth(1)
        ctx.strokeLineSegments(between: [
            CGPoint(x: 8, y: 32), CGPoint(x: 172, y: 32), CGPoint(x: 60, y: 39), CGPoint(x: 60, y: 88),
            CGPoint(x: 120, y: 39), CGPoint(x: 120, y: 88),
        ])
        let attrs: [NSAttributedString.Key: Any] = [.font: UIFont.boldSystemFont(ofSize: 15), .foregroundColor: UIColor.white]
        for (i, part) in [Part.left, .wheel, .right].enumerated() {
            let cx = CGFloat(i * 60 + 30)
            if pressed(part) {
                accent.setFill()
                UIBezierPath(roundedRect: CGRect(x: cx - 26, y: 36, width: 52, height: 56), cornerRadius: 13).fill()
            }
            if part != .wheel {
                let label = L.t(part == .left ? "game_mouse_left" : "game_mouse_right") as NSString
                let size = label.size(withAttributes: attrs)
                label.draw(at: CGPoint(x: cx - size.width / 2, y: 64 - size.height / 2), withAttributes: attrs)
            }
        }
        UIColor.white.setStroke()
        ctx.setLineWidth(2.5)
        ctx.setLineCap(.round)
        ctx.strokeLineSegments(between: [
            CGPoint(x: 84, y: 50), CGPoint(x: 90, y: 45), CGPoint(x: 96, y: 50), CGPoint(x: 90, y: 45),
            CGPoint(x: 84, y: 78), CGPoint(x: 90, y: 83), CGPoint(x: 96, y: 78), CGPoint(x: 90, y: 83),
        ])
        for y: CGFloat in [59, 64, 69] {
            ctx.strokeLineSegments(between: [CGPoint(x: 82, y: y), CGPoint(x: 98, y: y)])
        }
    }
}
