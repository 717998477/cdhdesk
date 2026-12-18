import Foundation

/// 和 Android 的 SessionMenu 对应。会话中可能切到仅观看、拔掉显示器或失去手柄支持，
/// 所以每次都用当前能力检查选中的页签，不保留已经不可用的操作。
enum SessionTab: String, CaseIterable {
    case quick = "menu_quick", media = "menu_media", input = "menu_input"
    case game = "menu_gaming", keys = "menu_keys", help = "menu_gestures"
}

enum SessionPage: String {
    case quick = "menu_quick"
    case quality = "menu_quality", audio = "menu_audio", displays = "menu_displays"
    case pointer = "menu_pointer", keyboard = "menu_keyboard", clipboard = "menu_clipboard"
    case game = "menu_game", gamepads = "gamepads", navigation = "nav_keys", help = "menu_help"
}

struct SessionMenuPages {
    let viewOnly: Bool
    let phone: Bool
    let displays: Int
    let extending: Bool
    let gamepads: Bool

    var tabs: [SessionTab] {
        if viewOnly { return [.quick, .media] }
        return [.quick, .media, .input, phone ? .keys : .game, .help]
    }

    func pages(for tab: SessionTab) -> [SessionPage] {
        guard tabs.contains(tab) else { return [.quick] }
        switch tab {
        case .quick: return [.quick]
        case .media: return displays > 1 && !extending ? [.quality, .audio, .displays] : [.quality, .audio]
        case .input: return [.pointer, .keyboard, .clipboard]
        case .game: return gamepads ? [.game, .gamepads] : [.game]
        case .keys: return [.navigation]
        case .help: return [.help]
        }
    }
}

/// 细线画在安全区内，热区从物理边缘一直延伸到安全区内 44 pt。
/// 两者只占同一小段高度，不拦截屏幕其余部分的远程操作。
struct MenuEdgeLayout {
    let frame: CGRect
    let line: CGRect
    let travel: CGFloat

    init(bounds: CGRect, safe: CGRect, right: Bool, fraction: CGFloat) {
        let height = min(72, safe.height)
        travel = safe.height - height
        let width = min(bounds.width, 44 + (right ? bounds.maxX - safe.maxX : safe.minX - bounds.minX))
        frame = CGRect(x: right ? bounds.maxX - width : bounds.minX,
                       y: safe.minY + travel * min(max(fraction, 0), 1), width: width, height: height)
        let h = min(54, height)
        line = CGRect(x: (right ? safe.maxX - 9 : safe.minX + 3) - frame.minX,
                      y: (height - h) / 2, width: 6, height: h)
    }

    static func opens(right: Bool, dx: CGFloat) -> Bool {
        (right ? -dx : dx) >= 16
    }

    static func dismisses(right: Bool, translation: CGSize) -> Bool {
        let outward = right ? translation.width : -translation.width
        return outward > 40 && outward > abs(translation.height)
    }
}
