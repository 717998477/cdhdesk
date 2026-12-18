import Foundation
import XCTest
@testable import Airhand

final class SessionMenuTests: XCTestCase {
    func testViewOnlyKeepsMediaAndDisplayPickerButNoInput() {
        let groups = SessionMenuPages(viewOnly: true, phone: false, displays: 2, extending: false, gamepads: true)
        XCTAssertEqual(groups.tabs, [.quick, .media])
        XCTAssertEqual(groups.pages(for: .media), [.quality, .audio, .displays])
        // 菜单还开着的时候被控端改为仅观看。
        XCTAssertEqual(groups.pages(for: .input), [.quick])
        XCTAssertEqual(groups.pages(for: .game), [.quick])
    }

    func testTabsFollowHostCapabilities() {
        let phone = SessionMenuPages(viewOnly: false, phone: true, displays: 1, extending: false, gamepads: true)
        XCTAssertEqual(phone.tabs, [.quick, .media, .input, .keys, .help])
        XCTAssertEqual(phone.pages(for: .keys), [.navigation])
        XCTAssertEqual(phone.pages(for: .input), [.pointer, .keyboard, .clipboard])
        XCTAssertEqual(phone.pages(for: .media), [.quality, .audio])

        let desktop = SessionMenuPages(viewOnly: false, phone: false, displays: 2, extending: false, gamepads: true)
        XCTAssertEqual(desktop.tabs, [.quick, .media, .input, .game, .help])
        XCTAssertEqual(desktop.pages(for: .game), [.game, .gamepads])
        let extended = SessionMenuPages(viewOnly: false, phone: false, displays: 2, extending: true, gamepads: false)
        XCTAssertEqual(extended.pages(for: .media), [.quality, .audio])
        XCTAssertEqual(extended.pages(for: .game), [.game])
    }

    func testEdgeCoversLandscapeInsetOnBothSides() {
        let bounds = CGRect(x: 0, y: 0, width: 874, height: 402)
        let safe = CGRect(x: 60, y: 0, width: 754, height: 381)
        for right in [false, true] {
            let edge = MenuEdgeLayout(bounds: bounds, safe: safe, right: right, fraction: 0.35)
            let line = edge.line.offsetBy(dx: edge.frame.minX, dy: edge.frame.minY)
            XCTAssertTrue(safe.contains(line))
            XCTAssertEqual(edge.frame.height, 72)
            XCTAssertTrue(edge.frame.contains(CGPoint(x: right ? 873 : 0, y: line.midY)))
            XCTAssertTrue(edge.frame.contains(CGPoint(x: line.midX - 30, y: line.midY)))
            XCTAssertTrue(edge.frame.contains(CGPoint(x: line.midX + 30, y: line.midY)))
            XCTAssertFalse(edge.frame.contains(CGPoint(x: line.midX, y: line.midY + 50)))
            XCTAssertFalse(edge.frame.contains(CGPoint(x: bounds.midX, y: line.midY)))
        }
    }

    func testEdgeClampsToAvailableSpaceAboveKeyboard() {
        let bounds = CGRect(x: 0, y: 0, width: 390, height: 844)
        let safe = CGRect(x: 0, y: 47, width: 390, height: 410)
        let top = MenuEdgeLayout(bounds: bounds, safe: safe, right: false, fraction: -0.2)
        let bottom = MenuEdgeLayout(bounds: bounds, safe: safe, right: true, fraction: 1.5)
        XCTAssertEqual(top.frame.minY, safe.minY)
        XCTAssertGreaterThanOrEqual(top.frame.width, 44)
        XCTAssertEqual(bottom.frame.maxY, safe.maxY)
        XCTAssertEqual(bottom.frame.minY - top.frame.minY, top.travel)
        let short = MenuEdgeLayout(bounds: bounds, safe: CGRect(x: 0, y: 0, width: 390, height: 48),
                                   right: true, fraction: 0.5)
        XCTAssertEqual(short.travel, 0)
        XCTAssertEqual(short.frame.maxY, 48)
        XCTAssertEqual(short.line.height, 48)
    }

    func testOpenInwardAndDismissOutward() {
        for right in [false, true] {
            let sign: CGFloat = right ? 1 : -1
            XCTAssertTrue(MenuEdgeLayout.opens(right: right, dx: -16 * sign))
            XCTAssertFalse(MenuEdgeLayout.opens(right: right, dx: -12 * sign))
            XCTAssertFalse(MenuEdgeLayout.opens(right: right, dx: 60 * sign))
            XCTAssertTrue(MenuEdgeLayout.dismisses(right: right, translation: CGSize(width: 50 * sign, height: 5)))
            XCTAssertFalse(MenuEdgeLayout.dismisses(right: right, translation: CGSize(width: -50 * sign, height: 0)))
            XCTAssertFalse(MenuEdgeLayout.dismisses(right: right, translation: CGSize(width: 50 * sign, height: -90)))
        }
    }
}
