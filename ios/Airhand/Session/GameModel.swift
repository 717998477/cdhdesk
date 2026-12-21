import Foundation
import Observation

/// 游戏按键：叠在画面上的按钮和摇杆（控制电脑时用），和 Android 版的功能一样。
/// 按钮发的是协议里已有的按键、鼠标键、滚轮和相对移动，被控端不用做什么。
/// 按钮、摇杆也可以是画面上的手柄（Xbox 360 手柄）的按钮（`pad:a` 这样）、方向键、左右摇杆：和接着的手柄一样
/// 插到对方电脑上（见 Gamepads.swift），对方要能接手柄。
struct GameItem: Codable, Identifiable, Equatable {
    enum Kind: String, Codable { case button, stick }

    var id = UUID()
    var kind: Kind
    /// 中心在画面上的位置（0..1）
    var x: Double
    var y: Double
    /// 直径（点）
    var size: Double
    /// 按钮：按下的键（最多 3 个，组合键按顺序按下、倒序松开）：W3C 的 code，或者 `mouse:left`、`wheel:up`、`pad:a` 这样的；
    /// 摇杆：上、左、下、右（也可以是手柄的方向键 [dpad]）
    var keys: [String]
    var label: String = ""
    /// 点一下切换（按下 / 松开），否则按住
    var toggle = false
    /// 按着的时候拖动可以转视角
    var look = false
    /// 摇杆推出边缘时加按的键
    var sprint: String? = nil
    /// 摇杆从拇指落下的地方开始
    var floating = true
    /// 摇杆是画面上的手柄的左 / 右摇杆（`left` / `right`）：推多远发多远，不按 [keys]。
    /// 可选的：旧版本存的没有这一项，旧版本读到时当作 WASD 摇杆
    var analog: String? = nil

    static let wasd = ["KeyW", "KeyA", "KeyS", "KeyD"]
    static let arrows = ["ArrowUp", "ArrowLeft", "ArrowDown", "ArrowRight"]
    /// 手柄的方向键（摇杆按方向键，8 个方向）
    static let dpad = ["pad:up", "pad:left", "pad:down", "pad:right"]

    /// 画面上的手柄的按钮（XInput 的按钮位见 `XInput.names`；扳机 lt / rt 按着是按到底）
    static let padButtons = ["a", "b", "x", "y", "lb", "rb", "lt", "rt", "back", "start", "guide", "ls", "rs", "up", "down", "left", "right"]

    /// 手柄按钮上写的（和 Xbox 手柄一样）；方向键前面加个 D，和键盘的方向键分开
    private static let padNames = [
        "a": "A", "b": "B", "x": "X", "y": "Y", "lb": "LB", "rb": "RB", "lt": "LT", "rt": "RT",
        "back": "Back", "start": "Start", "guide": "Xbox", "ls": "LS", "rs": "RS",
        "up": "D↑", "down": "D↓", "left": "D←", "right": "D→",
    ]

    /// 手柄按钮的名字（`a`、`lt`……）；不是手柄的按钮时为 nil
    static func padButton(_ k: String) -> String? {
        guard k.hasPrefix("pad:") else { return nil }
        let b = String(k.dropFirst(4))
        return padButtons.contains(b) ? b : nil
    }

    /// 用到了画面上的手柄（手柄的按钮、方向键、摇杆）
    var usesPad: Bool {
        analog != nil || keys.contains { GameItem.padButton($0) != nil } || sprint.flatMap(GameItem.padButton) != nil
    }

    /// 摇杆推出边缘时可以加按的键：手柄的摇杆是按下摇杆（LS / RS），别的是 Shift、Ctrl、Alt、空格
    var sprintKeys: [String] { analog != nil ? ["pad:ls", "pad:rs"] : ["ShiftLeft", "ControlLeft", "AltLeft", "Space"] }

    /// 摇杆的哪一种：`wasd`、`arrows`、`dpad`、`left`、`right`（设置里选）
    var stickKind: String {
        get {
            if let analog { return analog }
            if keys == GameItem.dpad { return "dpad" }
            return keys == GameItem.arrows ? "arrows" : "wasd"
        }
        set {
            switch newValue {
            case "left", "right": analog = newValue; keys = GameItem.wasd
            case "dpad": analog = nil; keys = GameItem.dpad
            case "arrows": analog = nil; keys = GameItem.arrows
            default: analog = nil; keys = GameItem.wasd
            }
            // 换了一种摇杆，原来加按的键不合适了就去掉
            if let s = sprint, !sprintKeys.contains(s) { sprint = nil }
        }
    }

    /// 按钮上显示的文字
    func title(os: OsKind) -> String {
        if !label.isEmpty { return label }
        if kind == .stick {
            switch stickKind {
            case "left": return L.t("game_pad_left_stick")
            case "right": return L.t("game_pad_right_stick")
            case "dpad": return L.t("game_pad_dpad")
            case "arrows": return "↑←↓→"
            default: return "WASD"
            }
        }
        return keys.map { GameItem.keyLabel($0, os: os) }.joined(separator: "+")
    }

    static func keyLabel(_ k: String, os: OsKind) -> String {
        if let b = padButton(k) { return padNames[b] ?? b }
        switch k {
        case "mouse:left": return L.t("game_mouse_left")
        case "mouse:right": return L.t("game_mouse_right")
        case "mouse:middle": return L.t("game_mouse_middle")
        case "mouse:back": return "M4"
        case "mouse:forward": return "M5"
        case "wheel:up": return L.t("game_wheel_up")
        case "wheel:down": return L.t("game_wheel_down")
        default: return KeyMap.label(k, os: os)
        }
    }
}

struct GameLayout: Codable, Identifiable, Equatable {
    var id = UUID()
    var name: String
    var opacity: Double = 0.65
    var lookSpeed: Double = 1.0
    var haptics = true
    var items: [GameItem] = []

    /// 有画面上的手柄的按钮、摇杆（没有了的话拔掉画面上的手柄）
    var usesPad: Bool { items.contains { $0.usesPad } }
}

/// 独立于游戏方案。位置按面板剩余的可移动距离保存，转屏后仍然在屏内。
struct VirtualMouse: Codable, Equatable {
    var enabled = false
    var x = 0.94
    var y = 0.88
    var size = 100
    var opacity = 75

    static let sizes = 80...140
    static let opacities = 20...100
}

/// 每台设备的选择：游戏按键开关、方案和虚拟鼠标
struct GamePref: Codable, Equatable {
    var enabled = false
    var layout: UUID?
    var mouse: VirtualMouse?
}

@Observable
final class GameStore {
    private(set) var layouts: [GameLayout] = []
    private(set) var prefs: [String: GamePref] = [:]
    var tipsShown = false

    private struct File: Codable {
        var layouts: [GameLayout]
        var prefs: [String: GamePref]
        var tipsShown: Bool?
    }

    private let file = "game.json"

    init(primary: String) {
        if let f = SharedStore.read(file, as: File.self) {
            layouts = f.layouts
            prefs = f.prefs
            tipsShown = f.tipsShown ?? false
            let legacy = prefs.keys.filter { !$0.contains("/") }
            for code in legacy {
                prefs[deviceKey(primary, code)] = prefs.removeValue(forKey: code)
            }
            if !legacy.isEmpty { save() }
        }
    }

    private func save() { SharedStore.write(file, File(layouts: layouts, prefs: prefs, tipsShown: tipsShown)) }

    func markTipsShown() { tipsShown = true; save() }

    func pref(_ code: String) -> GamePref { prefs[code] ?? GamePref() }

    func setMouse(_ code: String, _ mouse: VirtualMouse) {
        var p = pref(code)
        p.mouse = mouse
        prefs[code] = p
        save()
    }

    /// 这台设备现在用的方案（开着才有）
    func active(_ code: String) -> GameLayout? {
        let p = pref(code)
        guard p.enabled else { return nil }
        return layouts.first { $0.id == p.layout } ?? layouts.first
    }

    func setEnabled(_ code: String, _ on: Bool) {
        var p = pref(code)
        p.enabled = on
        if on, p.layout == nil || !layouts.contains(where: { $0.id == p.layout }) {
            if layouts.isEmpty { layouts.append(GameTemplates.shooter()) }
            p.layout = layouts.first?.id
        }
        prefs[code] = p
        save()
    }

    func select(_ code: String, _ id: UUID) {
        var p = pref(code)
        p.layout = id
        prefs[code] = p
        save()
    }

    @discardableResult
    func add(_ l: GameLayout) -> GameLayout {
        layouts.append(l)
        save()
        return l
    }

    func update(_ l: GameLayout) {
        guard let i = layouts.firstIndex(where: { $0.id == l.id }) else { return }
        layouts[i] = l
        save()
    }

    func duplicate(_ l: GameLayout) -> GameLayout {
        var c = l
        c.id = UUID()
        c.name = L.t("game_copy_name", l.name)
        c.items = l.items.map { var i = $0; i.id = UUID(); return i }
        return add(c)
    }

    func delete(_ id: UUID) {
        layouts.removeAll { $0.id == id }
        save()
    }
}

/// 模板：射击、技能、方向键、手柄、空白（坐标按横屏摆）
enum GameTemplates {
    static func button(_ x: Double, _ y: Double, _ size: Double, _ keys: [String], label: String = "", toggle: Bool = false, look: Bool = false) -> GameItem {
        GameItem(kind: .button, x: x, y: y, size: size, keys: keys, label: label, toggle: toggle, look: look)
    }

    static func stick(_ x: Double, _ y: Double, _ keys: [String], sprint: String? = nil) -> GameItem {
        GameItem(kind: .stick, x: x, y: y, size: 150, keys: keys, sprint: sprint, floating: true)
    }

    static func shooter() -> GameLayout {
        let zh = L.zh
        return GameLayout(name: L.t("game_tpl_shooter"), items: [
            stick(0.15, 0.70, GameItem.wasd, sprint: "ShiftLeft"),
            button(0.86, 0.66, 86, ["mouse:left"], label: zh ? "开火" : "Fire", look: true),
            button(0.93, 0.27, 60, ["mouse:right"], label: zh ? "开镜" : "Aim"),
            button(0.93, 0.86, 62, ["Space"], label: zh ? "跳" : "Jump"),
            button(0.79, 0.88, 54, ["KeyC"], label: zh ? "蹲" : "Crouch"),
            button(0.74, 0.70, 50, ["KeyR"], label: zh ? "换弹" : "Reload"),
            button(0.70, 0.88, 46, ["KeyE"]),
            button(0.64, 0.75, 46, ["KeyQ"]),
            button(0.70, 0.12, 44, ["Digit1"]),
            button(0.77, 0.12, 44, ["Digit2"]),
            button(0.84, 0.12, 44, ["Digit3"]),
            button(0.06, 0.13, 44, ["Tab"]),
            button(0.13, 0.13, 44, ["Escape"]),
        ])
    }

    static func skills() -> GameLayout {
        GameLayout(name: L.t("game_tpl_skills"), items: [
            button(0.62, 0.86, 58, ["KeyQ"]),
            button(0.71, 0.86, 58, ["KeyW"]),
            button(0.80, 0.86, 58, ["KeyE"]),
            button(0.90, 0.80, 70, ["KeyR"]),
            button(0.92, 0.58, 50, ["KeyD"]),
            button(0.84, 0.64, 50, ["KeyF"]),
            button(0.06, 0.40, 42, ["Digit1"]),
            button(0.06, 0.52, 42, ["Digit2"]),
            button(0.06, 0.64, 42, ["Digit3"]),
            button(0.06, 0.76, 42, ["Digit4"]),
            button(0.06, 0.13, 44, ["KeyB"]),
            button(0.52, 0.88, 50, ["Space"]),
        ])
    }

    static func arrows() -> GameLayout {
        GameLayout(name: L.t("game_tpl_arrows"), items: [
            stick(0.16, 0.68, GameItem.arrows),
            button(0.72, 0.80, 64, ["KeyZ"]),
            button(0.82, 0.68, 64, ["KeyX"]),
            button(0.92, 0.56, 64, ["KeyC"]),
            button(0.84, 0.90, 56, ["Space"]),
            button(0.94, 0.86, 50, ["Enter"]),
            button(0.06, 0.13, 44, ["Escape"]),
        ])
    }

    /// 画面上的 Xbox 360 手柄（和 Android 版的一样摆）：左手左摇杆、方向键，右手 A B X Y、右摇杆，
    /// 肩键扳机在上面两角，Back / 西瓜键 / Start 在中间
    static func gamepad() -> GameLayout {
        func pad(_ x: Double, _ y: Double, _ size: Double, _ b: String) -> GameItem { button(x, y, size, ["pad:" + b]) }
        func analog(_ x: Double, _ y: Double, _ size: Double, _ side: String) -> GameItem {
            GameItem(kind: .stick, x: x, y: y, size: size, keys: GameItem.wasd, floating: true, analog: side)
        }
        return GameLayout(name: L.t("game_tpl_gamepad"), items: [
            analog(0.12, 0.58, 140, "left"),
            GameItem(kind: .stick, x: 0.30, y: 0.80, size: 110, keys: GameItem.dpad, floating: false),
            analog(0.64, 0.80, 110, "right"),
            pad(0.875, 0.76, 54, "a"),
            pad(0.949, 0.60, 54, "b"),
            pad(0.801, 0.60, 54, "x"),
            pad(0.875, 0.44, 54, "y"),
            pad(0.06, 0.11, 50, "lt"),
            pad(0.15, 0.11, 50, "lb"),
            pad(0.82, 0.11, 50, "rb"),
            pad(0.91, 0.11, 50, "rt"),
            pad(0.42, 0.11, 40, "back"),
            pad(0.50, 0.11, 40, "guide"),
            pad(0.58, 0.11, 40, "start"),
            pad(0.27, 0.45, 42, "ls"),
            pad(0.52, 0.66, 42, "rs"),
        ])
    }

    static func blank() -> GameLayout { GameLayout(name: L.t("game_tpl_blank")) }
}
