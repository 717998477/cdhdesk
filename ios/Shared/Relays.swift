import Foundation

/// 地址决定连接、证书和设备的归属，备注名只用于显示。
struct Relay: Codable, Equatable, Identifiable {
    var server: String
    var fingerprint = ""
    var name = ""
    var remembered: String?

    var id: String { server }
    var label: String { name.isEmpty ? server : name }
    var trustJson: Any {
        guard fingerprint.isEmpty, let remembered else { return NSNull() }
        return ["server": server, "fp": remembered]
    }

    /// 改备注或首次记住证书不需要重连。
    func needsRestart(_ next: Relay?) -> Bool {
        guard let next else { return true }
        return server != next.server || fingerprint != next.fingerprint || (remembered != nil && remembered != next.remembered)
    }

    static let maxExtra = 16
    static let maxName = 60

    static func validAddress(_ value: String) -> Bool {
        let s = value.trimmingCharacters(in: .whitespacesAndNewlines)
        guard s.utf8.count <= 512, let i = s.lastIndex(of: ":"), i != s.startIndex else { return false }
        let host = s[..<i], port = s[s.index(after: i)...]
        guard port.allSatisfy({ $0.isASCII && $0.isNumber }), let n = Int(port), (1...65535).contains(n),
              !host.contains(where: \.isWhitespace), host.rangeOfCharacter(from: .controlCharacters) == nil else { return false }
        return host.hasPrefix("[") == host.hasSuffix("]") && (host.hasPrefix("[") || !host.contains(":"))
    }

    static func normalizeFp(_ value: String) -> String? {
        let hex = value.filter { $0 != ":" && !$0.isWhitespace }
        guard hex.isEmpty || hex.count == 64 && hex.allSatisfy({ $0.isASCII && $0.isHexDigit }) else { return nil }
        return hex.lowercased()
    }

    static func validated(_ list: [Relay], primary: String) -> [Relay] {
        var seen: Set<String> = [primary.lowercased()]
        return list.prefix(maxExtra).compactMap { entry in
            var r = entry
            r.server = r.server.trimmingCharacters(in: .whitespacesAndNewlines)
            guard validAddress(r.server), let pin = normalizeFp(r.fingerprint) else { return nil }
            r.fingerprint = pin
            // 损坏的信任记录不能当成“尚未连接过”。
            if let fp = r.remembered {
                guard let learned = normalizeFp(fp), !learned.isEmpty else { return nil }
                r.remembered = learned
            }
            guard seen.insert(r.server.lowercased()).inserted else { return nil }
            return r
        }
    }
}

extension AppSettings {
    var primaryRelay: Relay {
        Relay(server: server, fingerprint: fingerprint, remembered: trustServer == server ? trustFp : nil)
    }
    var servers: [Relay] { [primaryRelay] + relays }
    var selectedRelay: Relay { relays.first { $0.server == selectedServer } ?? primaryRelay }
    func relay(_ address: String) -> Relay? { server == address ? primaryRelay : relays.first { $0.server == address } }

    /// original 为 nil 表示新增，空字符串可以是尚未配置的主服务器。
    mutating func setRelay(original: String?, address: String, fingerprint fp: String, name: String = "", forget: Bool = false) {
        let old = original.flatMap { relay($0) }
        var addr = address.trimmingCharacters(in: .whitespacesAndNewlines)
        if let original, original.lowercased() == addr.lowercased() { addr = original }
        guard Relay.validAddress(addr), let pin = Relay.normalizeFp(fp),
              !servers.contains(where: { $0.server != original && $0.server.lowercased() == addr.lowercased() }) else { return }
        let keep = !forget && addr == original && pin.isEmpty && old?.fingerprint.isEmpty == true
        let learned = keep ? old?.remembered : nil
        if original == server {
            server = addr
            fingerprint = pin
            trustServer = learned == nil ? nil : addr
            trustFp = learned
            return
        }
        let label = String(name.trimmingCharacters(in: .whitespacesAndNewlines).prefix(Relay.maxName))
        let entry = Relay(server: addr, fingerprint: pin, name: label, remembered: learned)
        if let original {
            guard let i = relays.firstIndex(where: { $0.server == original }) else { return }
            relays[i] = entry
            if selectedServer == original { selectedServer = addr }
        } else if relays.count < Relay.maxExtra && !server.isEmpty {
            relays.append(entry)
            selectedServer = addr
        }
    }

    mutating func removeRelay(_ address: String) {
        relays.removeAll { $0.server == address }
        if selectedServer == address { selectedServer = "" }
    }

    mutating func learnTrust(_ address: String, fp: String) {
        guard let old = relay(address), old.fingerprint.isEmpty, old.remembered == nil,
              let learned = Relay.normalizeFp(fp), !learned.isEmpty else { return }
        if address == server {
            trustServer = address
            trustFp = learned
        } else if let i = relays.firstIndex(where: { $0.server == address }) {
            relays[i].remembered = learned
        }
    }
}
