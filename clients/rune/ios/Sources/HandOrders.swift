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
final class HandOrders {
    unowned let surface: HandSurface
    private var bytes = [UInt8](repeating: 0, count: 4096)
    private lazy var attachments = makeAttachments()

    init(surface: HandSurface) { self.surface = surface }

    func drain() {
        while surface.handle != 0 {
            let count = phux_native_order(surface.handle, &bytes, bytes.count)
            guard count > 0 else { return }
            if count > UInt64(bytes.count) { bytes = [UInt8](repeating: 0, count: Int(count)); continue }
            let data = Data(bytes.prefix(Int(count)))
            if bytes.count > 4096 { bytes = [UInt8](repeating: 0, count: 4096) }
            guard let order = try? JSONDecoder().decode(HandOrder.self, from: data) else { continue }
            #if targetEnvironment(simulator)
            let start = CACurrentMediaTime()
            #endif
            carryOut(order)
            #if targetEnvironment(simulator)
            HandSurface.noteOrder(order.what, since: start)
            #endif
        }
    }

    func carryOut(_ order: HandOrder) {
        switch order.what {
        case "dial": dial(order.text, line: order.n)
        case "hosts": surface.answer(order.n, computers())
        case "copy": UIPasteboard.general.string = order.text
        case "paste": paste(order.n)
        case "attach": attachments.show(request: order.n, over: surface, at: surface.attachFrom)
        case "show-agent": showAgent(order.n)
        case "link": open(order.text)
        case "computers": surface.computersRequested?()
        case "old": surface.olderServer?(order.text)
        case "words":
            if let back = try? JSONDecoder().decode(ReturnedWords.self, from: Data(order.text.utf8)) {
                surface.wordsReturned?(back)
            }
        case "ring": surface.haptics.play(["soft"])
        case "tap": surface.haptics.play(["light"])
        case "keyboard": surface.keyboard.toggle()
        case "ground": surface.stands(onDark: order.text == "dark")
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

    /// A picture goes as a file, which Blood takes away once it is sent.
    private func paste(_ n: UInt32) {
        if let text = UIPasteboard.general.string {
            #if targetEnvironment(simulator)
            HandSurface.pasted = text
            #endif
            return surface.answer(n, text)
        }
        guard let picture = Attachments.pasted() else { return surface.answer(n, nil) }
        guard let path = Attachments.kept(picture) else { return surface.answer(n, nil) }
        surface.answer(n, picture: path)
    }

    private func makeAttachments() -> Attachments {
        let made = Attachments()
        made.covering = { [weak surface] in surface?.keyboard.cover($0) }
        made.waits = { [weak surface] n, says in surface?.answer(n, Self.json(["waits": says])) }
        made.picked = { [weak surface] n, all in surface?.answer(n, Self.answer(all)) }
        return made
    }

    /// The person shows something, and the answer comes once they are done. See ShowAgent.swift.
    private func showAgent(_ n: UInt32) {
        ShowAgent.shared.begin(ShowAgent.Job(
            surface: surface,
            places: { [weak surface] in surface?.named ?? [] },
            listens: { [weak surface] in surface?.dictates ?? false },
            haptic: { [weak surface] in surface?.haptics.play([$0]) },
            waits: { [weak surface] says in surface?.answer(n, Self.json(["waits": says])) },
            done: { [weak surface] outcome in
                let said: [String: Any] = switch outcome {
                case let .files(all): ["files": all]
                case .nothing: ["files": [String]()]
                case let .fault(why): ["fault": why]
                }
                surface?.answer(n, Self.json(said))
            }))
    }

    /// The paths of all that was picked, or of none: half of it would look like all.
    static func answer(_ all: [PickedCopy]) -> String? {
        if all.isEmpty { return nil }
        let there = all.compactMap { if case let .there(path) = $0 { path } else { nil } }
        if there.count == all.count { return json(["files": there]) }
        there.forEach { try? FileManager.default.removeItem(atPath: $0) }
        return json(["fault": all.count == 1 ? fault(all[0])
            : "\(all.count - there.count) of \(all.count) files could not be read or are too large, so none was attached."])
    }

    private static func fault(_ one: PickedCopy) -> String {
        guard case let .tooLarge(size) = one else {
            return "It could not be read, so nothing was attached. If it is only in iCloud, check the connection."
        }
        let megabyte = 1024 * 1024
        let most = Attachments.maximumBytes / megabyte
        return "It has \(max(size / megabyte, most + 1)) MB, and no more than \(most) MB can be attached."
    }

    private static func json(_ said: [String: Any]) -> String? {
        (try? JSONSerialization.data(withJSONObject: said)).map { String(decoding: $0, as: UTF8.self) }
    }

    /// The address of a computer by the name that Blood knows it by.
    static func endpoint(_ name: String) -> String? {
        named(HostSettings.computers).first { $0.name == name }?.computer["endpoint"] as? String
    }

    /// As `phux host ls --json` says it. The one used last is first, for that one opens at the start.
    private func computers() -> String? {
        let last = HostSettings.currentEndpoint
        let all = Self.named(HostSettings.computers)
        let isLast = { (one: (name: String, computer: [String: Any])) in one.computer["endpoint"] as? String == last }
        let hosts = (all.filter(isLast) + all.filter { !isLast($0) }).map { ["name": $0.name, "endpoint": $0.computer["endpoint"] ?? "", "enabled": true] }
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
