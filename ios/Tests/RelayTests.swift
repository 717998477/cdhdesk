import Foundation
import XCTest
@testable import Airhand

final class RelayTests: XCTestCase {
    private let home = "home:4433"
    private let work = "work:4433"
    private let a = String(repeating: "ab", count: 32)
    private let b = String(repeating: "12", count: 32)

    func testDeviceWatchFiltersCredentialsAndKeepsMostRecent128() throws {
        let token = String(repeating: "ab", count: 16)
        var watch = DeviceWatch(server: home)
        var list = [
            SavedDevice(code: "500000", name: "Other", resume: String(repeating: "cd", count: 16), server: work),
            SavedDevice(code: "123456", name: "Legacy", resume: token),
            SavedDevice(code: "012345", name: "Invalid", resume: token, server: home),
            SavedDevice(code: "234567", name: "Short", resume: "ab", server: home),
            SavedDevice(code: "345678", name: "Signed", resume: String(repeating: "-1", count: 16), server: home),
        ]
        for i in 0..<130 {
            list.append(SavedDevice(code: String(500000 + i), name: "Desk", resume: token, server: home))
        }
        XCTAssertNil(watch.replace(list))
        let command = try XCTUnwrap(watch.setConnected(true))
        let wire = try XCTUnwrap(Json.parse(Json.string(command)))
        XCTAssertEqual(wire.str("cmd"), "watchDevices")
        let targets = try XCTUnwrap(wire["devices"] as? [JSON])
        XCTAssertEqual(targets.compactMap { $0.int("code") }, Array(500000...500127))
        XCTAssertEqual(targets.first?["resume"] as? [Int], Array(repeating: 0xab, count: 16))
        list[5].alias = "Renamed"
        XCTAssertNil(watch.replace(list))
    }

    func testDevicePresenceReplacementAndDisconnect() throws {
        let token = String(repeating: "ab", count: 16)
        var first = SavedDevice(code: "123456", name: "First", resume: token, server: home)
        let second = SavedDevice(code: "234567", name: "Second", resume: token, server: home)
        var watch = DeviceWatch(server: home)
        XCTAssertNil(watch.setConnected(true))
        let initial = try XCTUnwrap(watch.replace([first, second])?.int("generation"))
        let event: JSON = ["generation": initial, "online": [123456, 999999], "offline": [234567]]
        watch.apply(event)
        XCTAssertEqual(watch.presence, [first.id: true, second.id: false])
        watch.apply(["generation": initial, "online": [234567], "offline": [Int]()])
        XCTAssertEqual(watch.presence, [second.id: true])
        first.resume = String(repeating: "cd", count: 16)
        let renewed = try XCTUnwrap(watch.replace([first, second])?.int("generation"))
        watch.apply(event)
        XCTAssertTrue(watch.presence.isEmpty)
        let fresh: JSON = ["generation": renewed, "online": [123456], "offline": [Int]()]
        watch.apply(fresh)
        XCTAssertEqual(watch.presence, [first.id: true])
        let disconnected = try XCTUnwrap(watch.setConnected(false))
        XCTAssertEqual((disconnected["devices"] as? [JSON])?.count, 0)
        watch.apply(fresh)
        XCTAssertTrue(watch.presence.isEmpty)
        let reconnected = try XCTUnwrap(watch.setConnected(true)?.int("generation"))
        XCTAssertNotEqual(renewed, reconnected)
        watch.apply(fresh)
        XCTAssertTrue(watch.presence.isEmpty)
        let cancel = try XCTUnwrap(watch.replace([]))
        XCTAssertEqual((cancel["devices"] as? [JSON])?.count, 0)
    }

    func testSelectionAndTrustAreIndependentOfTheHost() throws {
        let legacy = Data(#"{"server":"home:4433","fingerprint":"","trustServer":"home:4433","trustFp":"\#(a)"}"#.utf8)
        let original = try JSONDecoder().decode(AppSettings.self, from: legacy)
        XCTAssertEqual(original.selectedRelay.server, home)
        var settings = original
        settings.setRelay(original: nil, address: " \(work) ", fingerprint: "", name: " Work ")
        let added = settings.selectedRelay
        XCTAssertEqual(added.server, work)
        XCTAssertEqual(added.label, "Work")
        XCTAssertTrue(added.trustJson is NSNull)
        settings.learnTrust(work, fp: b)
        settings.learnTrust(work, fp: a)
        XCTAssertFalse(added.needsRestart(settings.selectedRelay))
        settings.setRelay(original: work, address: work, fingerprint: "", name: "Office")
        XCTAssertEqual(settings.primaryRelay, original.primaryRelay)
        XCTAssertEqual((settings.primaryRelay.trustJson as? [String: String])?["fp"], a)
        XCTAssertEqual((settings.selectedRelay.trustJson as? [String: String])?["fp"], b)
        XCTAssertEqual(try JSONDecoder().decode(AppSettings.self, from: JSONEncoder().encode(settings)), settings)
        settings.selectedServer = ""
        XCTAssertEqual(settings.selectedRelay, original.primaryRelay)
        settings.selectedServer = work
        var movedHost = settings
        movedHost.setRelay(original: home, address: "new:4433", fingerprint: "")
        XCTAssertNil(movedHost.primaryRelay.remembered)
        XCTAssertEqual(movedHost.selectedRelay, settings.selectedRelay)

        let learned = settings.selectedRelay
        settings.setRelay(original: work, address: work, fingerprint: "", forget: true)
        XCTAssertTrue(learned.needsRestart(settings.selectedRelay))
        XCTAssertNil(settings.selectedRelay.remembered)
        settings.setRelay(original: work, address: work, fingerprint: Array(repeating: "AB", count: 32).joined(separator: ":"))
        settings.learnTrust(work, fp: b)
        XCTAssertEqual(settings.selectedRelay.fingerprint, a)
        XCTAssertTrue(settings.selectedRelay.trustJson is NSNull)
        settings.setRelay(original: work, address: "[::1]:4433", fingerprint: "")
        XCTAssertEqual(settings.selectedRelay.server, "[::1]:4433")
        XCTAssertNil(settings.selectedRelay.remembered)
        settings.removeRelay("[::1]:4433")
        settings.learnTrust("[::1]:4433", fp: b)
        XCTAssertEqual(settings, original)
    }

    func testRejectDuplicatesInvalidAndDamagedServers() throws {
        var settings = AppSettings()
        settings.server = home
        settings.setRelay(original: nil, address: work, fingerprint: "")
        let original = settings
        for address in [" HOME:4433", "Work:4433", "r:0", "r:+80", "a b:1", "2001:db8::1:123", "no-port"] {
            settings.setRelay(original: nil, address: address, fingerprint: "")
        }
        settings.setRelay(original: home, address: work, fingerprint: "")
        settings.setRelay(original: work, address: home, fingerprint: "")
        settings.setRelay(original: nil, address: "other:4433", fingerprint: "ab")
        XCTAssertEqual(settings, original)
        settings.relays[0].remembered = "bad"
        let repaired = try JSONDecoder().decode(AppSettings.self, from: JSONEncoder().encode(settings))
        XCTAssertTrue(repaired.relays.isEmpty)
        XCTAssertEqual(repaired.selectedRelay.server, home)
    }

    func testLegacyDevicesAreMigratedOnceAndSameCodesStaySeparate() throws {
        let file = "devices-\(UUID().uuidString).json"
        defer { SharedStore.remove(file) }
        let code = "123456"
        SharedStore.write(file, [SavedDevice(code: code, name: "Desk", resume: "token1", hostKey: "key1")])
        let old = DeviceStore(primary: home, file: file)
        let desk = try XCTUnwrap(old.get(deviceKey(home, code)))
        XCTAssertEqual(desk.server, home)
        let store = DeviceStore(primary: work, file: file)
        XCTAssertTrue(store.devices(on: work).isEmpty)
        store.connected(server: work, code: code, name: "Laptop", os: "macOS", resume: "token2", hostKey: "key2")
        let workId = deviceKey(work, code)
        store.rename(workId, to: "Office")
        store.setAutoPrivacy(workId, on: true)
        store.setAutoHostMute(workId, on: true)
        store.connected(server: home, code: code, name: "", os: "", resume: "renewed", hostKey: nil)
        let saved = DeviceStore(primary: work, file: file)
        XCTAssertEqual(saved.get(desk.id)?.resume, "renewed")
        XCTAssertEqual(saved.get(desk.id)?.hostKey, "key1")
        XCTAssertNil(saved.get(desk.id)?.autoPrivacy)
        let laptop = try XCTUnwrap(saved.get(workId))
        XCTAssertEqual(laptop.title, "Office")
        XCTAssertEqual(laptop.hostKey, "key2")
        XCTAssertEqual(laptop.resume, "token2")
        XCTAssertEqual(laptop.autoPrivacy, true)
        XCTAssertEqual(laptop.autoHostMute, true)
        saved.remove(desk.id)
        XCTAssertTrue(saved.devices(on: home).isEmpty)
        saved.restore(desk)
        XCTAssertEqual(saved.devices(on: work), [laptop])
        XCTAssertEqual(saved.devices(on: home), [desk])
    }
}
