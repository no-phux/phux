import UIKit
import UniformTypeIdentifiers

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
        if let text = UIPasteboard.general.string { return surface.answer(n, text) }
        guard let picture = Attachments.pasted() else { return surface.answer(n, nil) }
        guard let path = Self.kept(picture) else { return surface.answer(n, nil) }
        surface.answer(n, picture: path)
    }

    /// A copy that only this app can read, and its path.
    private static func kept(_ file: Attachments.File) -> String? {
        // The person reads this name while it is on its way.
        let image = UTType(filenameExtension: file.fileExtension)?.conforms(to: .image) == true
        let name = "\(image ? "photo" : "file")-\(UUID().uuidString.prefix(8).lowercased()).\(file.fileExtension)"
        let url = FileManager.default.temporaryDirectory.appending(path: name)
        do { try file.data.write(to: url, options: [.atomic, .completeFileProtection]) } catch { return nil }
        return url.path
    }

    private func makeAttachments() -> Attachments {
        let made = Attachments()
        made.covering = { [weak surface] in surface?.keyboard.cover($0) }
        made.picked = { [weak surface] n, files in surface?.answer(n, Self.answer(files.map { $0.flatMap(Self.kept) })) }
        return made
    }

    /// The paths of all that was picked, or of none: half of it would look like all.
    static func answer(_ paths: [String?]) -> String? {
        if paths.isEmpty { return nil }
        let there = paths.compactMap { $0 }
        let whole = there.count == paths.count
        if !whole { there.forEach { try? FileManager.default.removeItem(atPath: $0) } }
        let fault = paths.count == 1 ? "This file could not be read, or is larger than 48 MB."
            : "\(paths.count - there.count) of \(paths.count) files could not be read or are larger than 48 MB, so none was attached."
        let said: [String: Any] = ["files": whole ? there : [], "fault": whole ? "" : fault]
        return (try? JSONSerialization.data(withJSONObject: said)).map { String(decoding: $0, as: UTF8.self) }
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
