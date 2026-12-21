import UIKit
import XCTest
@testable import Airhand

/// 游戏按键里画面上的手柄：按钮、扳机、摇杆拼成整个手柄的样子；摇杆换种类；方案存取（和 Android 的 GameControlsTest 对应）
final class GameTests: XCTestCase {
    func testMouseIsIndependentOfGameLayoutAndOptionalInOldPreferences() throws {
        let old = try JSONDecoder().decode(GamePref.self, from: Data(#"{"enabled":true}"#.utf8))
        XCTAssertNil(old.mouse)
        let pref = GamePref(enabled: false, mouse: VirtualMouse(enabled: true, x: 0.2, y: 1, size: 120, opacity: 55))
        XCTAssertEqual(try JSONDecoder().decode(GamePref.self, from: JSONEncoder().encode(pref)), pref)
    }

    @MainActor
    func testMouseButtonsShareGamePressesAndResetOnInterruption() {
        let game = GameLayerView(frame: CGRect(x: 0, y: 0, width: 800, height: 400))
        let mouse = game.mouse
        game.output.haptics = false
        var events: [JSON] = []
        game.output.send = { events += $0 }
        mouse.apply(VirtualMouse(enabled: true, x: 0, y: 0))
        game.layoutIfNeeded()
        XCTAssertTrue(game.hitTest(CGPoint(x: 35, y: 70), with: nil) === mouse)
        XCTAssertNil(game.hitTest(CGPoint(x: 300, y: 200), with: nil))
        let left = ObjectIdentifier(game), right = ObjectIdentifier(mouse)
        mouse.begin(left, at: CGPoint(x: 35, y: 70))
        mouse.begin(right, at: CGPoint(x: 155, y: 70))
        mouse.move(left, to: CGPoint(x: 300, y: 200))
        game.output.press("mouse:left")
        mouse.end(left)
        XCTAssertEqual(events.count, 2)
        game.releaseAll()
        mouse.end(right)
        XCTAssertEqual(events.compactMap { $0.str("button") }, ["left", "right", "right", "left"])
        XCTAssertEqual(events.map { $0.bool("down") }, [true, true, false, false])
        mouse.apply(nil)
        XCTAssertNil(game.hitTest(CGPoint(x: 35, y: 70), with: nil))
    }

    @MainActor
    func testMouseWheelAndLocalDragNeverClick() {
        let out = GameOutput()
        let mouse = VirtualMouseView(output: out)
        var events: [JSON] = []
        var saved: [VirtualMouse] = []
        out.send = { events += $0 }
        mouse.moved = { saved.append($0) }
        mouse.apply(VirtualMouse(enabled: true, x: 0, y: 0))
        mouse.place(in: CGRect(x: 0, y: 0, width: 800, height: 400))
        let id = ObjectIdentifier(mouse)
        mouse.begin(id, at: CGPoint(x: 90, y: 64))
        mouse.move(id, to: CGPoint(x: 15, y: 61))
        XCTAssertTrue(events.isEmpty)
        mouse.move(id, to: CGPoint(x: 15, y: 51.75))
        mouse.move(id, to: CGPoint(x: 15, y: 40))
        mouse.move(id, to: CGPoint(x: 15, y: 64))
        mouse.end(id)
        XCTAssertEqual(events.compactMap { $0.int("dy") }, [61, 59, -120])
        mouse.begin(id, at: CGPoint(x: 90, y: 16))
        mouse.move(id, to: CGPoint(x: 2000, y: 2000))
        mouse.reset()
        XCTAssertEqual(mouse.frame.origin, .zero)
        XCTAssertTrue(saved.isEmpty)
        mouse.begin(id, at: CGPoint(x: 90, y: 16))
        mouse.move(id, to: CGPoint(x: 2000, y: 2000))
        mouse.end(id)
        XCTAssertEqual(saved, [VirtualMouse(enabled: true, x: 1, y: 1)])
        mouse.place(in: CGRect(x: 30, y: 40, width: 300, height: 700))
        XCTAssertEqual(mouse.frame.maxX, 330)
        XCTAssertEqual(mouse.frame.maxY, 740)
        XCTAssertEqual(events.count, 3)
    }

    func testPadButtonsTriggersAndSticksMakeUpThePad() {
        let out = GameOutput()
        var states: [PadState] = []
        var events: [JSON] = []
        out.pad = { states.append($0) }
        out.send = { events += $0 }

        out.press("pad:a")
        XCTAssertEqual(states.last, PadState(buttons: XInput.a))
        // 扳机按着是按到底
        out.press("pad:lt")
        XCTAssertEqual(states.last, PadState(buttons: XInput.a, leftTrigger: 255))
        // 同一个键两处按着：都松开才松开
        out.press("pad:a")
        out.release("pad:a")
        XCTAssertEqual(states.count, 2)
        out.release("pad:a")
        XCTAssertEqual(states.last, PadState(leftTrigger: 255))

        // 摇杆推到哪里发到哪里（Y 向上为正），放开就回到中间
        let stick = NSObject()
        out.stick(stick, side: "left", x: 0, y: 1)
        XCTAssertEqual(states.last, PadState(leftTrigger: 255, leftY: 32767))
        out.stick(stick, side: "left", x: 0, y: 0)
        XCTAssertEqual(states.last, PadState(leftTrigger: 255))
        out.stick(stick, side: "right", x: -1, y: 0)
        XCTAssertEqual(states.last, PadState(leftTrigger: 255, rightX: -32768))

        // 全部松开：手柄放回原位；已经在原位就不再发
        out.releaseAll()
        XCTAssertEqual(states.last, PadState())
        let n = states.count
        out.releaseAll()
        XCTAssertEqual(states.count, n)

        // 键盘的键照常发，不动手柄
        out.press("KeyW")
        XCTAssertEqual(states.count, n)
        XCTAssertEqual(events.count, 1)
        XCTAssertTrue(events.allSatisfy { $0.str("type") == "key" })
    }

    func testStickKinds() {
        var s = GameItem(kind: .stick, x: 0.5, y: 0.5, size: 150, keys: GameItem.wasd, sprint: "ShiftLeft")
        XCTAssertFalse(s.usesPad)
        XCTAssertEqual(s.stickKind, "wasd")
        // Shift 不是手柄摇杆的加按键：换成手柄的摇杆时去掉
        s.stickKind = "left"
        XCTAssertEqual(s.analog, "left")
        XCTAssertNil(s.sprint)
        XCTAssertTrue(s.usesPad)
        s.sprint = "pad:ls"
        s.stickKind = "right"
        XCTAssertEqual(s.sprint, "pad:ls")
        s.stickKind = "dpad"
        XCTAssertEqual(s.keys, GameItem.dpad)
        XCTAssertNil(s.analog)
        XCTAssertNil(s.sprint)
        XCTAssertTrue(s.usesPad)
        XCTAssertEqual(GameItem.padButton("pad:lt"), "lt")
        XCTAssertNil(GameItem.padButton("pad:zz"))
        XCTAssertNil(GameItem.padButton("KeyA"))
        XCTAssertEqual(GameItem.keyLabel("pad:guide", os: .windows), "Xbox")
    }

    func testGamepadTemplateRoundTripsAndOldLayoutsStillLoad() throws {
        let l = GameTemplates.gamepad()
        XCTAssertTrue(l.usesPad)
        XCTAssertFalse(GameTemplates.shooter().usesPad)
        XCTAssertEqual(l.items.filter { $0.analog != nil }.count, 2)
        let back = try JSONDecoder().decode(GameLayout.self, from: JSONEncoder().encode(l))
        XCTAssertEqual(back, l)

        // 以前存的摇杆没有 analog：照样读出来，是按键的摇杆
        let old = """
        {"id":"\(UUID().uuidString)","kind":"stick","x":0.2,"y":0.7,"size":150,"keys":["KeyW","KeyA","KeyS","KeyD"],
         "label":"","toggle":false,"look":false,"floating":true}
        """
        let item = try JSONDecoder().decode(GameItem.self, from: Data(old.utf8))
        XCTAssertNil(item.analog)
        XCTAssertEqual(item.stickKind, "wasd")
    }
}
