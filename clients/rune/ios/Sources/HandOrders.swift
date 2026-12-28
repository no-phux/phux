import UIKit

/// What Blood asks of the phone after a turn (`Order` in blood/phone/edge.blood).
struct HandOrder: Decodable {
    let what: String
    let n: UInt32
    let text: String
}

/// Carries them out: the ways to paired computers, the pasteboard, links and
/// the bell. Nothing here decides what a computer may do; pairing and the
/// Keychain do.
@MainActor
struct HandOrders {
    unowned let surface: HandSurface

    func carryOut(_ order: HandOrder) {
        switch order.what {
        case "dial": dial(order.text, line: order.n)
        case "hosts": surface.answer(order.n, computers())
        case "copy": UIPasteboard.general.string = order.text
        case "paste": surface.answer(order.n, UIPasteboard.general.string)
        case "link": open(order.text)
        case "computers": surface.computersRequested?()
        case "workspace": surface.workspaceRequested?()
        case "ring": surface.haptics.play(["soft"])
        default: NSLog("Phux: the app asked for %@, which this phone does not know", order.what)
        }
    }

    /// Names are what a person calls a computer, and Blood knows it by them. Of
    /// two alike the second gets its address too.
    static func named(_ computers: [[String: Any]]) -> [(name: String, computer: [String: Any])] {
        var taken: Set<String> = []
        return computers.map { computer in
            var name = HostSettings.label(computer)
            if !taken.insert(name).inserted {
                name += " (\(computer["endpoint"] as? String ?? ""))"
                taken.insert(name)
            }
            return (name, computer)
        }
    }

    /// As `phux host ls --json` says it.
    private func computers() -> String? {
        let hosts = Self.named(HostSettings.computers).map { ["name": $0.name, "endpoint": $0.computer["endpoint"] ?? "", "enabled": true] }
        guard let data = try? JSONSerialization.data(withJSONObject: ["hosts": hosts]) else { return nil }
        return String(decoding: data, as: UTF8.self)
    }

    private func dial(_ name: String, line: UInt32) {
        do {
            guard let computer = Self.named(HostSettings.computers).first(where: { $0.name == name })?.computer,
                  let endpoint = computer["endpoint"] as? String,
                  var values = try HostSettings.credentials(endpoint) else {
                throw NativeFailure.message("This phone is not paired with \(name) any more.")
            }
            values.removeValue(forKey: "name")
            let identity = values["chain_pem"] == nil ? nil : try NativeIdentity(configuration: values)
            let json = try JSONSerialization.data(withJSONObject: values)
            let way = String(decoding: json, as: UTF8.self).withCString { phux_blood_way_pipe($0, identity?.handle) }
            guard way >= 0 else { throw NativeFailure.message(NativeBridge.error()) }
            surface.took(way, line: line)
        } catch { surface.refused(error.localizedDescription, line: line) }
    }

    private func open(_ text: String) {
        guard let url = URL(string: text), ["http", "https", "mailto"].contains(url.scheme?.lowercased() ?? "")
        else { return }
        UIApplication.shared.open(url)
    }
}
