import SwiftUI
import UIKit

/// 独立于 SessionCanvas 的本地触摸目标。手指从这里开始，拖出热区或手势失败也不交给画布。
final class MenuEdgeLine: UIView {
    var onOpen: () -> Void = {}
    var onKeyboard: () -> Void = {}
    var doubleTapEnabled: Bool {
        get { doubleTap.isEnabled }
        set { if doubleTap.isEnabled != newValue { doubleTap.isEnabled = newValue } }
    }
    private(set) var right = UserDefaults.standard.object(forKey: "menu.right") as? Bool ?? true
    private var fraction = min(1, max(0, CGFloat(UserDefaults.standard.object(forKey: "menu.y") as? Double ?? 0.35)))
    private var safe = CGRect.zero
    private var dragStart: CGFloat?
    private let line = CAGradientLayer()
    private let doubleTap = UITapGestureRecognizer()
    private var pressed = false { didSet { updateColor() } }
    private var hovered = false { didSet { updateColor() } }
    var capturesMouse: Bool { !isHidden && (pressed || hovered) }

    override init(frame: CGRect) {
        super.init(frame: frame)
        line.cornerRadius = 3
        line.borderWidth = 1
        line.borderColor = UIColor.black.withAlphaComponent(0.42).cgColor
        layer.addSublayer(line)
        updateColor()

        let tap = UITapGestureRecognizer(target: self, action: #selector(openMenu))
        doubleTap.numberOfTapsRequired = 2
        doubleTap.addTarget(self, action: #selector(keyboard))
        doubleTap.isEnabled = false
        tap.require(toFail: doubleTap)
        let pan = UIPanGestureRecognizer(target: self, action: #selector(drag(_:)))
        pan.maximumNumberOfTouches = 1
        let hold = UILongPressGestureRecognizer(target: self, action: #selector(hold(_:)))
        let gestures: [UIGestureRecognizer] = [tap, doubleTap, pan, hold]
        for gesture in gestures {
            gesture.cancelsTouchesInView = false
            addGestureRecognizer(gesture)
        }

        isAccessibilityElement = true
        accessibilityLabel = L.t("menu_open")
        accessibilityTraits = .button
        accessibilityCustomActions = [
            UIAccessibilityCustomAction(name: L.t("menu_swap_edge")) { [weak self] _ in
                self?.swapSide()
                return true
            }
        ]
    }

    required init?(coder: NSCoder) { fatalError() }

    override var isHidden: Bool {
        didSet {
            if isHidden && !oldValue {
                hovered = false
                pressed = false
            }
        }
    }

    func hover(at point: CGPoint?) {
        let inside = !isHidden && point.map { frame.contains($0) } == true
        if hovered != inside { hovered = inside }
    }

    private func updateColor() {
        line.colors = (pressed || hovered)
            ? [UIColor(Theme.c1).cgColor, UIColor(Theme.c3).cgColor]
            : [UIColor.white.withAlphaComponent(0.94).cgColor, UIColor(red: 0.62, green: 0.78, blue: 1, alpha: 0.85).cgColor]
    }

    private var layout: MenuEdgeLayout {
        MenuEdgeLayout(bounds: superview?.bounds ?? safe, safe: safe, right: right, fraction: fraction)
    }

    func layoutIn(_ area: CGRect) {
        safe = area
        let edge = layout
        frame = edge.frame
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        line.frame = edge.line
        CATransaction.commit()
    }

    override func accessibilityActivate() -> Bool {
        openMenu()
        return true
    }

    @objc private func openMenu() {
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
        onOpen()
    }

    @objc private func keyboard() {
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
        onKeyboard()
    }

    @objc private func hold(_ gesture: UILongPressGestureRecognizer) {
        if gesture.state == .began { swapSide() }
    }

    private func swapSide() {
        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        right.toggle()
        UserDefaults.standard.set(right, forKey: "menu.right")
        hovered = false
        layoutIn(safe)
    }

    @objc private func drag(_ gesture: UIPanGestureRecognizer) {
        let delta = gesture.translation(in: superview)
        // 起拖时锁定方向，上下移动时即使手指偏向屏幕内也不会打开菜单。
        if gesture.state == .began {
            let motion = delta == .zero ? gesture.velocity(in: superview) : delta
            dragStart = abs(motion.y) > abs(motion.x) ? fraction : nil
        }
        if let start = dragStart {
            let travel = layout.travel
            if gesture.state == .cancelled || gesture.state == .failed {
                fraction = start
            } else if travel > 0 {
                fraction = min(max(start + delta.y / travel, 0), 1)
            }
            frame = layout.frame
            if gesture.state == .ended { UserDefaults.standard.set(Double(fraction), forKey: "menu.y") }
        } else if gesture.state == .ended, MenuEdgeLayout.opens(right: right, dx: delta.x) {
            openMenu()
        }
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) { pressed = true }
    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {}
    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) { pressed = false }
    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) { pressed = false }
}
