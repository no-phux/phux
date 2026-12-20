import AppIntents
import UIKit

/// The Action Button's one voice action (or Siri's, or a Shortcuts tile):
/// open Phux listening, then start Claude Code on what was said, in a new
/// session on the default host, in the folder last used there. Host and
/// Folder pin a shortcut elsewhere. Named as the earlier app's Start Agent
/// was, so an Action Button set to that before still finds it.
struct StartAgentIntent: AppIntent {
    static let title: LocalizedStringResource = "Talk to Phux"
    static let description = IntentDescription(
        "Opens Phux listening, then starts Claude Code on what you say. Say \"on powerhouse in tennis, …\" to pick a host and folder.")
    static let supportedModes: IntentModes = .foreground

    @Parameter(title: "Host", description: "A computer's name. Empty is your default host.")
    var host: String?

    @Parameter(title: "Folder", description: "A folder's name or path. Empty is the last one used on that host.")
    var folder: String?

    @MainActor
    func perform() async throws -> some IntentResult {
        DictationCenter.shared.request(TalkRequest(host: host, folder: folder))
        return .result()
    }
}

/// The first Action Button shortcut: words for one session. Kept so a
/// button set to it still works; a session that isn't there (its old
/// default, `commander`) starts an agent instead.
struct DictateIntent: AppIntent {
    static let title: LocalizedStringResource = "Dictate to Phux"
    static let description = IntentDescription(
        "Opens Phux listening, then sends what you say to a session's terminal.")
    static let supportedModes: IntentModes = .foreground

    @Parameter(title: "Session", default: "")
    var session: String

    static var parameterSummary: some ParameterSummary { Summary("Dictate to \(\.$session)") }

    @MainActor
    func perform() async throws -> some IntentResult {
        DictationCenter.shared.request(TalkRequest(session: session))
        return .result()
    }
}

struct PhuxShortcuts: AppShortcutsProvider {
    static var appShortcuts: [AppShortcut] {
        AppShortcut(intent: StartAgentIntent(),
                    phrases: ["Talk to \(.applicationName)", "Start an agent in \(.applicationName)"],
                    shortTitle: "Talk to Phux", systemImageName: "waveform")
    }
}

/// Where the words go. Nil is the default: a new agent, on the default
/// host, in the folder last used there.
struct TalkRequest: Equatable, Encodable {
    var session: String?
    var host: String?
    var folder: String?

    init(session: String? = nil, host: String? = nil, folder: String? = nil) {
        let given = { (text: String?) in
            text.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.flatMap { $0.isEmpty ? nil : $0 }
        }
        (self.session, self.host, self.folder) = (given(session), given(host), given(folder))
    }
}

/// Rune's answer to "where can words go": hosts with their folders (the
/// one used last first), the default host, and the sessions.
struct TalkMenu {
    struct Host { let name: String; let folders: [String] }
    let host: String
    let hosts: [Host]
    let sessions: [String]

    init(_ object: [String: Any]) {
        host = object["host"] as? String ?? ""
        hosts = (object["hosts"] as? [[String: Any]] ?? []).map {
            Host(name: $0["name"] as? String ?? "", folders: $0["folders"] as? [String] ?? [])
        }
        sessions = object["sessions"] as? [String] ?? []
    }

    func folders(on host: String) -> [String] { hosts.first { $0.name == host }?.folders ?? [] }
}

extension RuneView {
    func talkMenu() -> TalkMenu? { (try? bridge?.talkMenu()).map(TalkMenu.init) }
    func setTalkHost(_ name: String) { bridge?.setTalkHost(name) }

    /// Words for `request`: Rune holds them until the computer is there.
    func talk(_ request: TalkRequest, _ words: String) {
        var body = (try? JSONSerialization.jsonObject(with: JSONEncoder().encode(request))) as? [String: Any] ?? [:]
        body["words"] = words
        guard let data = try? JSONSerialization.data(withJSONObject: body) else { return }
        bridge?.talk(String(decoding: data, as: UTF8.self))
        wake()
    }
}

/// Where a run of the shortcut waits for the app to be able to listen: a
/// cold launch runs it before the window exists.
@MainActor
final class DictationCenter {
    static let shared = DictationCenter()
    private var pending: TalkRequest?
    /// Shows the sheet for a request; set once the window can.
    var present: ((TalkRequest) -> Void)? {
        didSet { if let present, let request = pending { pending = nil; present(request) } }
    }

    func request(_ request: TalkRequest) {
        if let present { present(request) } else { pending = request }
    }
}

/// The sheet's chips: New agent or a session, then host and folder. They
/// show the defaults; a pick sends only what was picked, so a spoken
/// "on powerhouse" still counts for the rest.
@MainActor
final class TalkChips: UIStackView {
    private(set) var request: TalkRequest
    private let menu: () -> TalkMenu?
    private let makeDefault: (String) -> Void
    private let destination = TalkChips.chip()
    private let host = TalkChips.chip()
    private let folder = TalkChips.chip()

    init(request: TalkRequest, menu: @escaping () -> TalkMenu?, makeDefault: @escaping (String) -> Void) {
        self.request = request
        self.menu = menu
        self.makeDefault = makeDefault
        super.init(frame: .zero)
        spacing = 8
        alignment = .leading
        let menus: [(UIButton, (TalkChips) -> () -> [UIMenuElement])] =
            [(destination, TalkChips.destinationItems), (host, TalkChips.hostItems), (folder, TalkChips.folderItems)]
        for (chip, build) in menus {
            chip.menu = UIMenu(children: [UIDeferredMenuElement.uncached { [weak self] done in
                MainActor.assumeIsolated { done(self.map { build($0)() } ?? []) }
            }])
            addArrangedSubview(chip)
        }
        addArrangedSubview(UIView())
        refresh()
    }

    @available(*, unavailable)
    required init(coder: NSCoder) { fatalError("init(coder:) is not supported") }

    private static func chip() -> UIButton {
        var look = UIButton.Configuration.glass()
        look.buttonSize = .small
        look.titleLineBreakMode = .byTruncatingMiddle
        look.indicator = .popup
        let chip = UIButton(configuration: look)
        chip.showsMenuAsPrimaryAction = true
        return chip
    }

    private var place: (host: String, folders: [String]) {
        let menu = menu()
        let host = request.host ?? menu?.host ?? "This computer"
        return (host, menu?.folders(on: host) ?? [])
    }

    private func refresh() {
        // A session that isn't there (Dictate's old `commander`): an agent instead.
        if let session = request.session, let sessions = menu()?.sessions, !sessions.isEmpty,
           !sessions.contains(session) {
            request.session = nil
        }
        let agent = request.session == nil
        destination.configuration?.title = request.session ?? "New agent"
        destination.configuration?.image = UIImage(systemName: agent ? "sparkles" : "terminal")
        destination.accessibilityLabel = agent ? "Starts a new agent" : "Sends to session \(request.session ?? "")"
        let (name, folders) = place
        host.isHidden = !agent
        folder.isHidden = !agent
        host.configuration?.title = name
        host.configuration?.image = UIImage(systemName: "desktopcomputer")
        host.accessibilityLabel = "On \(name)"
        let path = request.folder ?? folders.first
        folder.configuration?.title = path.map { ($0 as NSString).lastPathComponent } ?? "Home"
        folder.configuration?.image = UIImage(systemName: "folder")
        folder.accessibilityLabel = "In \(path ?? "the home folder")"
    }

    private func pick(_ title: String, image: String? = nil, subtitle: String? = nil, on: Bool,
                      _ change: @escaping (inout TalkRequest) -> Void) -> UIAction {
        let action = UIAction(title: title, subtitle: subtitle, image: image.flatMap { UIImage(systemName: $0) },
                              state: on ? .on : .off) { [weak self] _ in
            guard let self else { return }
            change(&request)
            refresh()
        }
        return action
    }

    private func destinationItems() -> [UIMenuElement] {
        let agent = pick("New agent", image: "sparkles", on: request.session == nil) { $0.session = nil }
        let sessions = (menu()?.sessions ?? []).map { name in
            pick(name, image: "terminal", on: request.session == name) { $0.session = name }
        }
        return [agent, UIMenu(title: "Send to a session", options: .displayInline, children: sessions)]
    }

    private func hostItems() -> [UIMenuElement] {
        let menu = menu()
        let current = place.host
        let hosts = (menu?.hosts ?? []).map { host in
            pick(host.name, image: "desktopcomputer", on: host.name == current) {
                $0.host = host.name
                $0.folder = nil
            }
        }
        let standing = UIAction(title: "Start here by default", image: UIImage(systemName: "star"),
                                state: menu?.host == current ? .on : .off) { [weak self] _ in
            self?.makeDefault(current)
            self?.refresh()
        }
        return hosts + [UIMenu(options: .displayInline, children: [standing])]
    }

    private func folderItems() -> [UIMenuElement] {
        let (_, folders) = place
        let current = request.folder ?? folders.first
        return folders.map { path in
            pick((path as NSString).lastPathComponent, image: "folder", subtitle: path, on: path == current) {
                $0.folder = path
            }
        }
    }
}
