import AVFoundation
import UIKit
import XCTest
@testable import Airhand

final class SessionTests: XCTestCase {
    @MainActor
    func testTapsNearLineHitLocalViewNotRemoteCanvas() {
        let canvas = SessionCanvas(frame: CGRect(x: 0, y: 0, width: 874, height: 402))
        let edge = MenuEdgeLine()
        canvas.addSubview(edge)
        edge.layoutIn(canvas.bounds.insetBy(dx: 60, dy: 0))
        let y = edge.frame.midY
        for distance: CGFloat in [1, 55, 65, 90] {
            let point = CGPoint(x: edge.right ? canvas.bounds.width - distance : distance, y: y)
            XCTAssertTrue(canvas.hitTest(point, with: nil) === edge)
        }
        XCTAssertTrue(canvas.hitTest(CGPoint(x: 437, y: y), with: nil) === canvas)
        var opened = false
        edge.onOpen = { opened = true }
        XCTAssertTrue(edge.accessibilityActivate())
        XCTAssertTrue(opened)
    }

    @MainActor
    func testPhoneNavigationKeysReflectSupportedActions() {
        XCTAssertEqual(NavKeysBar.supported([.recents, .notifications, .back]), [.back, .recents])
        XCTAssertEqual(NavKeysBar.supported([.volumeUp]), [])
    }

    func testEdgeKeyboardIsOptInAndSaved() throws {
        var settings = try JSONDecoder().decode(AppSettings.self, from: Data("{}".utf8))
        XCTAssertFalse(settings.doubleTapKeyboard)
        settings.doubleTapKeyboard = true
        let saved = try JSONEncoder().encode(settings)
        XCTAssertTrue(try JSONDecoder().decode(AppSettings.self, from: saved).doubleTapKeyboard)
    }

    func testCodeModeDoesNotChangeSavedDeviceAction() throws {
        let computer = SavedDevice(code: "123456", name: "Desk", hostOs: "Windows 11")
        let tablet = SavedDevice(code: "345678", name: "Tablet", hostOs: "iPadOS 18")
        var settings = AppSettings()
        for mode in ConnectMode.allCases {
            settings.codeMode = mode
            settings = try JSONDecoder().decode(AppSettings.self, from: JSONEncoder().encode(settings))
            XCTAssertEqual(settings.codeMode, mode)
            XCTAssertEqual(settings.preferViewOnly, mode == .viewOnly)
            XCTAssertEqual(settings.preferTerminal, mode == .terminal)
            XCTAssertEqual(settings.preferExtension, mode == .extend)
            XCTAssertEqual(computer.defaultMode, .control)
            XCTAssertEqual(tablet.defaultMode, .viewOnly)
        }
        for key in ConnectMode.allCases.map(\.rawValue) + ["control_hint", "extension_short", "menu_more"] {
            XCTAssertNotNil(L.zhTable[key], key)
            XCTAssertNotNil(L.enTable[key], key)
        }
    }

    func testAutoPrivacyIsOptInForExistingDevices() throws {
        let original = SavedDevice(code: "482913", name: "Mac", hostOs: "macOS")
        let data = try JSONEncoder().encode(original)
        var device = try JSONDecoder().decode(SavedDevice.self, from: data)
        XCTAssertNil(device.autoPrivacy)
        device.autoPrivacy = true
        let saved = try JSONEncoder().encode(device)
        XCTAssertEqual(try JSONDecoder().decode(SavedDevice.self, from: saved), device)
    }

    func testAutoHostMuteIsOptInAndIndependentOfPrivacy() throws {
        let original = SavedDevice(code: "482913", name: "Mac", autoPrivacy: true)
        var device = try JSONDecoder().decode(SavedDevice.self, from: JSONEncoder().encode(original))
        XCTAssertNil(device.autoHostMute)
        device.autoPrivacy = false
        device.autoHostMute = true
        let saved = try JSONEncoder().encode(device)
        XCTAssertEqual(try JSONDecoder().decode(SavedDevice.self, from: saved), device)
    }

    func testMenuIsLocalized() {
        let keys = SessionTab.allCases.map(\.rawValue) + ["menu_open", "menu_swap_edge", "menu_pointer", "menu_audio",
            "tips_menu", "double_tap_keyboard", "double_tap_keyboard_desc", "g_menu_keyboard"]
        for key in keys {
            XCTAssertFalse(L.zhTable[key]?.isEmpty ?? true, key)
            XCTAssertFalse(L.enTable[key]?.isEmpty ?? true, key)
        }
    }

    func testSafetyCodeHelpIsLocalized() {
        XCTAssertTrue(L.t("session_safety", "012-345").contains("012-345"))
        for key in ["safety_title", "safety_intro", "safety_peer", "safety_read_peer", "safety_encrypted",
                    "safety_relay", "safety_check", "safety_match", "safety_mismatch", "menu_return"] {
            XCTAssertFalse(L.zhTable[key]?.isEmpty ?? true, key)
            XCTAssertFalse(L.enTable[key]?.isEmpty ?? true, key)
        }
    }

    func testPlaybackGraphNeverOpensInput() throws {
        let player = try AudioPlayer(sync: AvSync(), token: 1) { _, _ in }
        let first = try AudioIO.shared.makeEngine(player: player, mic: nil)
        let reconnect = try AudioIO.shared.makeEngine(player: player, mic: nil)
        XCTAssertFalse(first === reconnect)
        for graph in [first, reconnect] {
            XCTAssertTrue(graph.attachedNodes.contains { $0 is AVAudioSourceNode })
            // 不能为了检查而读 graph.inputNode，读取本身就会打开输入。
            XCTAssertFalse(graph.attachedNodes.contains { $0 is AVAudioInputNode })
        }
    }

    @MainActor
    func testHomeOrientationDoesNotKeepForcedLandscape() {
        for position in [UIDeviceOrientation.portrait, .portraitUpsideDown, .faceUp, .faceDown, .unknown] {
            XCTAssertEqual(SessionPresenter.homeOrientation(for: position), .portrait)
        }
        XCTAssertEqual(SessionPresenter.homeOrientation(for: .landscapeLeft), .landscapeRight)
        XCTAssertEqual(SessionPresenter.homeOrientation(for: .landscapeRight), .landscapeLeft)
    }

    func testPhoneOrientationPreference() throws {
        var settings = try JSONDecoder().decode(AppSettings.self, from: Data("{}".utf8))
        XCTAssertFalse(settings.followPhoneOrientation)
        settings.followPhoneOrientation = true
        let saved = try JSONEncoder().encode(settings)
        XCTAssertTrue(try JSONDecoder().decode(AppSettings.self, from: saved).followPhoneOrientation)
    }

    /// 回到首页只撤下显示层；再打开同一会话时，新画面也要能撤掉等待遮罩。
    @MainActor
    func testFirstFrameAfterReturningHome() throws {
        // 64 × 64 黑色关键帧（libx264 baseline，Annex B，含 SPS / PPS）。
        let data = try XCTUnwrap(Data(base64Encoded: "AAAAAWdCwArZBCbARAAAAwAEAAADAMo8SJkgAAAAAWjLg8sgAAABZYiEBLyYoAA4oycnJ1111111111114A="))
        let decoder = VideoDecoder(sync: AvSync(), requestKeyframe: {}, onTooLarge: { _, _, _ in XCTFail() })
        defer { decoder.release() }
        for seq: UInt32 in 1...2 {
            let ready = expectation(description: "First frame on layer \(seq)")
            decoder.setLayer(AVSampleBufferDisplayLayer()) {
                XCTAssertTrue(Thread.isMainThread)
                ready.fulfill()
            }
            decoder.submit(VideoPacket(seq: seq, key: true, codec: .h264, width: 64, height: 64,
                                       ptsUs: Int64(seq) * 40_000, data: data, offset: 0) {})
            wait(for: [ready], timeout: 5)
            decoder.setLayer(nil)
        }
    }
}
