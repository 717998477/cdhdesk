import UIKit

/// 游戏按键发出去的东西：同一个键被几处按着（摇杆的 W 和一个 W 按钮）时都松开才松开。
/// 画面上的手柄（`pad:` 的按钮、手柄的摇杆）有变化就把它整个现在的样子交出去（[pad]），由 Gamepads 插到对方电脑上
final class GameOutput {
    var send: ([JSON]) -> Void = { _ in }
    /// 拖动转视角：移动了多少点（交给画面换算成相对移动）
    var look: (CGFloat, CGFloat) -> Void = { _, _ in }
    /// 画面上的手柄现在的样子（变了才给）
    var pad: (PadState) -> Void = { _ in }
    var haptics = true
    private var counts: [String: Int] = [:]
    private var wheels: [String: Timer] = [:]
    /// 按着的手柄的摇杆：哪一边（left / right）、推到哪里（-1...1，Y 向上为正）
    private var sticks: [ObjectIdentifier: (side: String, x: Float, y: Float)] = [:]
    private var padSent = PadState()

    func press(_ k: String) {
        counts[k, default: 0] += 1
        guard counts[k] == 1 else { return }
        if k.hasPrefix("pad:") {
            pushPad()
        } else if k.hasPrefix("mouse:") {
            send([Input.button(String(k.dropFirst(6)), true)])
        } else if k.hasPrefix("wheel:") {
            let dy = k == "wheel:up" ? 120 : -120
            send([Input.wheel(0, dy)])
            // 按着就一格一格地转下去
            wheels[k] = Timer.scheduledTimer(withTimeInterval: 0.12, repeats: true) { [weak self] _ in self?.send([Input.wheel(0, dy)]) }
        } else {
            send([Input.key(k, true)])
        }
    }

    func release(_ k: String) {
        guard let n = counts[k] else { return }
        if n > 1 { counts[k] = n - 1; return }
        counts[k] = nil
        if k.hasPrefix("pad:") {
            pushPad()
        } else if k.hasPrefix("mouse:") {
            send([Input.button(String(k.dropFirst(6)), false)])
        } else if k.hasPrefix("wheel:") {
            wheels.removeValue(forKey: k)?.invalidate()
        } else {
            send([Input.key(k, false)])
        }
    }

    /// 手柄的摇杆 `owner` 推到了 (`x`, `y`)；都是 0 就是放开了
    func stick(_ owner: AnyObject, side: String, x: Float, y: Float) {
        let id = ObjectIdentifier(owner)
        if x == 0 && y == 0 { sticks[id] = nil } else { sticks[id] = (side: side, x: x, y: y) }
        pushPad()
    }

    /// 全部松开，画面上的手柄放回原位
    func releaseAll() {
        for k in Array(counts.keys) {
            counts[k] = 1
            release(k)
        }
        sticks.removeAll()
        pushPad()
    }

    /// 画面上的手柄现在的样子：按着的手柄按钮、扳机（按到底），手柄的摇杆推到哪里（同一边两个摇杆时加起来）
    private func pushPad() {
        var b = 0, lt = 0, rt = 0
        for k in counts.keys {
            guard let name = GameItem.padButton(k) else { continue }
            switch name {
            case "lt": lt = 255
            case "rt": rt = 255
            default: b |= XInput.names[name] ?? 0
            }
        }
        var l: (Float, Float) = (0, 0), r: (Float, Float) = (0, 0)
        for s in sticks.values {
            if s.side == "right" { r.0 += s.x; r.1 += s.y } else { l.0 += s.x; l.1 += s.y }
        }
        let state = PadState(
            buttons: b, leftTrigger: lt, rightTrigger: rt,
            leftX: PadState.stick(l.0), leftY: PadState.stick(l.1), rightX: PadState.stick(r.0), rightY: PadState.stick(r.1)
        )
        guard state != padSent else { return }
        padSent = state
        pad(state)
    }

    func tick() {
        guard haptics else { return }
        UIImpactFeedbackGenerator(style: .light).impactOccurred(intensity: 0.7)
    }
}

/// 叠在画面上的按钮和摇杆。空白处不拦触摸（交给下面的画面）
final class GameLayerView: UIView {
    let output = GameOutput()
    private(set) lazy var mouse = VirtualMouseView(output: output)
    private(set) var layout: GameLayout?
    private var controls: [GameControl] = []
    var os: OsKind = .windows

    override init(frame: CGRect) {
        super.init(frame: frame)
        isMultipleTouchEnabled = true
        backgroundColor = .clear
        addSubview(mouse)
    }

    required init?(coder: NSCoder) { fatalError() }

    func apply(_ l: GameLayout?) {
        if l == layout { return }
        mouse.reset()
        output.releaseAll()
        controls.forEach { $0.removeFromSuperview() }
        controls.removeAll()
        layout = l
        output.haptics = l?.haptics ?? true
        guard let l else { return }
        for item in l.items {
            let c: GameControl = item.kind == .stick ? GameStick(item: item, output: output) : GameButton(item: item, output: output, os: os)
            c.alpha = l.opacity
            insertSubview(c, belowSubview: mouse)
            controls.append(c)
        }
        setNeedsLayout()
    }

    /// 打开菜单、切到后台、断线、打开键盘：按着的键全部松开（包括切换着的）
    func releaseAll() {
        mouse.reset()
        controls.forEach { $0.reset() }
        output.releaseAll()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let area = bounds.inset(by: safeAreaInsets)
        mouse.place(in: area.insetBy(dx: 6, dy: 6))
        for c in controls {
            let s = c.item.size * (c.item.kind == .stick ? 1.35 : 1)
            let center = CGPoint(x: area.minX + area.width * c.item.x, y: area.minY + area.height * c.item.y)
            c.frame = CGRect(x: center.x - s / 2, y: center.y - s / 2, width: s, height: s)
        }
    }

    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        let v = super.hitTest(point, with: event)
        return v === self ? nil : v
    }
}

class GameControl: UIView {
    let item: GameItem
    let output: GameOutput

    init(item: GameItem, output: GameOutput) {
        self.item = item
        self.output = output
        super.init(frame: .zero)
        isMultipleTouchEnabled = false
        isExclusiveTouch = false
    }

    required init?(coder: NSCoder) { fatalError() }
    func reset() {}
}

/// 按钮：按住就是按着那个键；“点一下切换”的点一下按下、再点一下松开。手指滑出去也不松开
final class GameButton: GameControl {
    private let label = UILabel()
    private let ring = CAShapeLayer()
    private var down = false
    private var toggled = false
    private var lastPoint: CGPoint?

    init(item: GameItem, output: GameOutput, os: OsKind) {
        super.init(item: item, output: output)
        backgroundColor = UIColor(white: 0.08, alpha: 0.55)
        layer.borderColor = UIColor(white: 1, alpha: 0.35).cgColor
        layer.borderWidth = 1.5
        label.text = item.title(os: os)
        // 手柄的 A B X Y：和 Xbox 手柄上一样的颜色
        label.textColor = item.label.isEmpty ? GameButton.padColor(item.keys) ?? .white : .white
        label.font = .systemFont(ofSize: max(11, min(18, item.size * 0.26)), weight: .bold)
        label.adjustsFontSizeToFitWidth = true
        label.minimumScaleFactor = 0.5
        label.textAlignment = .center
        addSubview(label)
        ring.fillColor = nil
        ring.strokeColor = UIColor(red: 0.07, green: 0.83, blue: 0.93, alpha: 1).cgColor
        ring.lineWidth = 3
        ring.isHidden = true
        layer.addSublayer(ring)
    }

    required init?(coder: NSCoder) { fatalError() }

    override func layoutSubviews() {
        super.layoutSubviews()
        layer.cornerRadius = bounds.width / 2
        label.frame = bounds.insetBy(dx: 6, dy: 6)
        ring.path = UIBezierPath(ovalIn: bounds.insetBy(dx: -3, dy: -3)).cgPath
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        lastPoint = touches.first?.location(in: self)
        output.tick()
        if item.toggle {
            toggled.toggle()
            if toggled { item.keys.forEach(output.press) } else { item.keys.reversed().forEach(output.release) }
            ring.isHidden = !toggled
        } else if !down {
            down = true
            item.keys.forEach(output.press)
        }
        setPressed(true)
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard item.look, let lastPoint, let t = touches.first else { return }
        let p = t.location(in: self)
        output.look(p.x - lastPoint.x, p.y - lastPoint.y)
        self.lastPoint = p
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) { up() }
    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) { up() }

    private func up() {
        lastPoint = nil
        setPressed(false)
        if !item.toggle, down {
            down = false
            item.keys.reversed().forEach(output.release)
        }
    }

    override func reset() {
        lastPoint = nil
        down = false
        toggled = false
        ring.isHidden = true
        setPressed(false)
    }

    /// Xbox 手柄上 A B X Y 的颜色（按钮只按其中一个时）
    static func padColor(_ keys: [String]) -> UIColor? {
        guard keys.count == 1 else { return nil }
        switch GameItem.padButton(keys[0]) {
        case "a": return UIColor(red: 0.49, green: 0.83, blue: 0.13, alpha: 1)
        case "b": return UIColor(red: 1, green: 0.35, blue: 0.31, alpha: 1)
        case "x": return UIColor(red: 0.29, green: 0.66, blue: 1, alpha: 1)
        case "y": return UIColor(red: 1, green: 0.82, blue: 0.18, alpha: 1)
        default: return nil
        }
    }

    private func setPressed(_ p: Bool) {
        UIView.animate(withDuration: 0.08) {
            self.transform = p ? CGAffineTransform(scaleX: 0.92, y: 0.92) : .identity
            self.backgroundColor = p ? UIColor(red: 0.36, green: 0.49, blue: 1, alpha: 0.75) : UIColor(white: 0.08, alpha: 0.55)
        }
    }
}

/// 摇杆：8 个方向（斜着推同时按两个），方向边界和中间的死区都有回差；推出边缘时可以加按一个键。
/// 手柄的摇杆（`item.analog`）推多远发多远：中间一点死区，推到边缘是推到底，摇杆头上写着 L / R
final class GameStick: GameControl {
    /// 手柄的摇杆中间的死区（半径的比例）：拇指放着不动、轻轻一碰不算推
    static let analogDead: CGFloat = 0.06

    private let base = UIView()
    private let knob = UIView()
    private let knobLabel = UILabel()
    private var origin: CGPoint = .zero
    private var dir: Int? // 0..7，0 = 右，逆时针
    private var sprinting = false
    private var active = false

    override init(item: GameItem, output: GameOutput) {
        super.init(item: item, output: output)
        base.backgroundColor = UIColor(white: 0.08, alpha: 0.45)
        base.layer.borderColor = UIColor(white: 1, alpha: 0.3).cgColor
        base.layer.borderWidth = 1.5
        base.isUserInteractionEnabled = false
        knob.backgroundColor = UIColor(white: 1, alpha: 0.75)
        knob.isUserInteractionEnabled = false
        addSubview(base)
        addSubview(knob)
        if let side = item.analog {
            knobLabel.text = side == "right" ? "R" : "L"
            knobLabel.textColor = UIColor(white: 0, alpha: 0.7)
            knobLabel.font = .systemFont(ofSize: max(11, item.size * 0.14), weight: .bold)
            knobLabel.textAlignment = .center
            knob.addSubview(knobLabel)
        }
    }

    required init?(coder: NSCoder) { fatalError() }

    private var radius: CGFloat { item.size / 2 }

    override func layoutSubviews() {
        super.layoutSubviews()
        if !active { origin = CGPoint(x: bounds.midX, y: bounds.midY) }
        place(knobAt: origin)
    }

    private func place(knobAt p: CGPoint) {
        base.frame = CGRect(x: origin.x - radius, y: origin.y - radius, width: radius * 2, height: radius * 2)
        base.layer.cornerRadius = radius
        let k = radius * 0.8
        knob.frame = CGRect(x: p.x - k / 2, y: p.y - k / 2, width: k, height: k)
        knob.layer.cornerRadius = k / 2
        knobLabel.frame = knob.bounds
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let t = touches.first else { return }
        active = true
        origin = item.floating ? t.location(in: self) : CGPoint(x: bounds.midX, y: bounds.midY)
        update(t.location(in: self))
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        if active, let t = touches.first { update(t.location(in: self)) }
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) { reset() }
    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) { reset() }

    override func reset() {
        set(dir: nil)
        setSprint(false)
        if let side = item.analog { output.stick(self, side: side, x: 0, y: 0) }
        active = false
        origin = CGPoint(x: bounds.midX, y: bounds.midY)
        place(knobAt: origin)
    }

    private func update(_ p: CGPoint) {
        let dx = p.x - origin.x, dy = p.y - origin.y
        let dist = hypot(dx, dy)
        let clamped = dist > radius ? CGPoint(x: origin.x + dx / dist * radius, y: origin.y + dy / dist * radius) : p
        place(knobAt: clamped)
        if let side = item.analog {
            // 手柄的摇杆：死区以外按比例到边缘；Y 向上为正
            let d0 = GameStick.analogDead
            let m = dist <= radius * d0 || radius <= 0 ? 0 : (min(dist / radius, 1) - d0) / (1 - d0)
            output.stick(self, side: side, x: Float(m > 0 ? dx / dist * m : 0), y: Float(m > 0 ? -dy / dist * m : 0))
            if item.sprint != nil {
                if m > 0 && dist > radius * 0.95 { setSprint(true) } else if dist < radius * 0.8 { setSprint(false) }
            }
            return
        }
        // 死区有回差：按着方向时 0.18 以下才松开，没按时 0.28 以上才按下
        let dead = radius * (dir == nil ? 0.28 : 0.18)
        if dist < dead {
            set(dir: nil)
            setSprint(false)
            return
        }
        let angle = atan2(-dy, dx) // 向上为正
        var a = angle < 0 ? angle + 2 * .pi : angle
        let sector = CGFloat.pi / 4
        if let d = dir {
            // 方向边界有回差：离开当前方向的扇区再多 8° 才换
            let center = CGFloat(d) * sector
            var diff = abs(a - center)
            if diff > .pi { diff = 2 * .pi - diff }
            if diff <= sector / 2 + .pi / 22.5 { a = center }
        }
        let next = Int((a / sector).rounded()) % 8
        set(dir: next)
        if item.sprint != nil {
            if dist > radius * 0.95 { setSprint(true) } else if dist < radius * 0.8 { setSprint(false) }
        }
    }

    /// 方向 → 按着的键（keys：上、左、下、右）
    private func keys(_ d: Int?) -> [String] {
        guard let d, item.keys.count == 4 else { return [] }
        let up = item.keys[0], left = item.keys[1], down = item.keys[2], right = item.keys[3]
        return [[right], [up, right], [up], [up, left], [left], [down, left], [down], [down, right]][d]
    }

    private func set(dir d: Int?) {
        guard d != dir else { return }
        let old = Set(keys(dir)), new = Set(keys(d))
        for k in old.subtracting(new) { output.release(k) }
        for k in keys(d) where !old.contains(k) { output.press(k) }
        if dir == nil && d != nil { output.tick() }
        dir = d
    }

    private func setSprint(_ on: Bool) {
        guard on != sprinting, let s = item.sprint else { return }
        sprinting = on
        if on { output.press(s); output.tick() } else { output.release(s) }
    }
}
