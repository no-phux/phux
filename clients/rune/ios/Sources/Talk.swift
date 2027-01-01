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
        "Opens Phux listening, then starts Claude Code on what you say. Say \"on powerhouse in tennis, …\" to pick a computer and folder.")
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

/// A missing session must never silently become a new agent.
struct DictateIntent: AppIntent {
    static let title: LocalizedStringResource = "Dictate to Phux"
    static let description = IntentDescription(
        "Opens Phux listening, then pastes what you say into a session’s terminal without pressing Return.")
    static let supportedModes: IntentModes = .foreground

    @Parameter(title: "Session", default: "")
    var session: String

    static var parameterSummary: some ParameterSummary { Summary("Dictate to \(\.$session)") }

    @MainActor
    func perform() async throws -> some IntentResult {
        var request = TalkRequest(session: session)
        // An unconfigured Dictate shortcut still requires a session pick.
        if request.session == nil { request.session = "" }
        DictationCenter.shared.request(request)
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
struct TalkRequest: Equatable {
    var session: String?
    var host: String?
    var folder: String?
    var endpoint: String?
    var key: String?
    /// Chosen by hand or in the shortcut, so what is said does not change it.
    var pickedHost = false
    var pickedFolder = false

    init(session: String? = nil, host: String? = nil, folder: String? = nil) {
        let given = { (text: String?) in
            text.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.flatMap { $0.isEmpty ? nil : $0 }
        }
        (self.session, self.host, self.folder) = (given(session), given(host), given(folder))
        (pickedHost, pickedFolder) = (self.host != nil, self.folder != nil)
    }
}

struct HandChoices: Decodable {
    struct Pane: Decodable {
        let host, session, pane, key, folder, agent, state: String
        let focused: Bool
    }
    /// Where an agent was last started on a computer.
    struct Last: Decodable { let host, folder: String }
    /// How many need the person, as the app's own list counts them: approvals too, which are no pane.
    var waiting = 0
    let hosts: [String]
    let panes: [Pane]
    let last: [Last]

    func terminal(_ name: String, on host: String) -> Pane? {
        let matches = panes.filter { $0.host == host && $0.session == name && $0.focused && !$0.key.isEmpty }
        return matches.count == 1 ? matches.first : nil
    }
}

struct HandAction: Codable {
    let what: String
    var host = "", session = "", pane = "", key = "", folder = "", words = ""
    var picked_host = false, picked_folder = false
}

/// Words whose agent could not be started (`Returned` in blood/phone/talk.blood).
struct ReturnedWords: Decodable {
    let why: String
    let x: HandAction
}

enum TalkResult {
    case sent
    case refused(String)
}

/// Pin the displayed defaults while listening. A reconnect or another
/// shortcut changing the default cannot move words to a different pane.
struct TalkMenu {
    struct Host { let name, endpoint: String; let folders: [String] }
    let host: String
    let hosts: [Host]
    let choices: HandChoices

    func folders(on host: String) -> [String] { hosts.first { $0.name == host }?.folders ?? [] }
}

extension HandSurface {
    func handChoices() -> HandChoices? {
        guard handle != 0 else { return nil }
        var bytes = [UInt8](repeating: 0, count: 4096)
        var n = phux_native_choices(handle, &bytes, bytes.count)
        if n > UInt64(bytes.count) {
            bytes = [UInt8](repeating: 0, count: Int(n))
            n = phux_native_choices(handle, &bytes, bytes.count)
        }
        guard n > 0, n <= UInt64(bytes.count) else { return nil }
        return try? JSONDecoder().decode(HandChoices.self, from: Data(bytes.prefix(Int(n))))
    }

    func performHandAction(_ action: HandAction) -> Bool {
        guard handle != 0, let data = try? JSONEncoder().encode(action),
              phux_native_action(handle, Array(data), data.count) else { return false }
        wake()
        return true
    }

    private static let talkDefault = "phux.talk.endpoint"

    func talkMenu() -> TalkMenu? {
        let choices = handChoices() ?? HandChoices(hosts: [], panes: [], last: [])
        let paired = HandOrders.named(HostSettings.computers)
        let hosts = paired.compactMap { item -> TalkMenu.Host? in
            guard let endpoint = item.computer["endpoint"] as? String,
                  paired.filter({ $0.name == item.name }).count == 1 else { return nil }
            let paths = choices.panes.filter { $0.host == item.name && $0.folder.hasPrefix("/") }.map(\.folder)
            var folders = Array(Set(paths)).sorted()
            if let last = choices.last.first(where: { $0.host == item.name })?.folder {
                folders.removeAll { $0 == last }
                folders.insert(last, at: 0)
            }
            return TalkMenu.Host(name: item.name, endpoint: endpoint, folders: folders)
        }
        let endpoint = UserDefaults.standard.string(forKey: Self.talkDefault) ?? HostSettings.currentEndpoint
        let name = hosts.first { $0.endpoint == endpoint }?.name ?? ""
        return TalkMenu(host: name, hosts: hosts, choices: choices)
    }

    func setTalkHost(_ name: String) {
        guard let endpoint = talkMenu()?.hosts.first(where: { $0.name == name })?.endpoint else { return }
        UserDefaults.standard.set(endpoint, forKey: Self.talkDefault)
    }

    @discardableResult
    func talk(_ request: TalkRequest, _ words: String) -> TalkResult {
        guard let menu = talkMenu() else { return .refused("Connect to a computer before sending.") }
        let host = request.host ?? ""
        if let endpoint = request.endpoint, !menu.hosts.contains(where: { $0.name == host && $0.endpoint == endpoint }) {
            return .refused("Choose a computer again. \(host) has changed.")
        }
        if let session = request.session {
            guard menu.choices.hosts.contains(host) else {
                return .refused("Connect to the selected computer or choose another one.")
            }
            guard let pane = menu.choices.terminal(session, on: host), pane.key == request.key,
                  performHandAction(HandAction(what: "paste", host: host, session: session,
                                               pane: pane.pane, key: pane.key, words: words)) else {
                return .refused("Open the terminal on \(host) and select the session again.")
            }
            return .sent
        }
        // Blood reads a computer and folder out of the words, and waits for the computer.
        let action = HandAction(what: "agent", host: host, session: "talk-\(UUID().uuidString.lowercased())",
                                folder: request.folder ?? "", words: words,
                                picked_host: request.pickedHost, picked_folder: request.pickedFolder)
        return performHandAction(action) ? .sent : .refused("Couldn’t start an agent. Reconnect and try again.")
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

/// The sheet's chips: New agent or a session, then host and folder.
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
        pin()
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
        let host = request.host ?? menu?.host ?? ""
        return (host, menu?.folders(on: host) ?? [])
    }

    private func pin() {
        let options = menu()
        let name = request.host ?? options?.host
        request.host = name
        let selected = options?.hosts.first { $0.name == name }
        request.endpoint = selected?.endpoint
        request.key = request.session.flatMap { options?.choices.terminal($0, on: name ?? "")?.key }
        request.folder = request.folder ?? selected?.folders.first ?? ""
        refresh()
    }

    private func refresh() {
        let agent = request.session == nil
        destination.configuration?.title = request.session == "" ? "Choose session" : request.session ?? "New agent"
        destination.configuration?.image = UIImage(systemName: agent ? "sparkles" : "terminal")
        destination.accessibilityLabel = agent ? "Starts a new agent" : "Sends to session \(request.session ?? "")"
        let (name, folders) = place
        folder.isHidden = !agent
        host.configuration?.title = name.isEmpty ? "Choose computer" : name
        host.configuration?.image = UIImage(systemName: "desktopcomputer")
        host.accessibilityLabel = name.isEmpty ? "Choose computer" : "On \(name)"
        let path = request.folder == "" ? nil : request.folder ?? folders.first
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
            pin()
        }
        return action
    }

    private func destinationItems() -> [UIMenuElement] {
        let agent = pick("New agent", image: "sparkles", on: request.session == nil) { $0.session = nil }
        let host = place.host
        let names = menu()?.choices.panes.filter { $0.host == host && $0.focused }.map(\.session) ?? []
        let sessions = names.map { name in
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
                ($0.pickedHost, $0.pickedFolder) = (true, false)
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
        return ([""] + folders.filter { !$0.isEmpty }).map { path in
            pick(path.isEmpty ? "Home" : (path as NSString).lastPathComponent, image: "folder", subtitle: path, on: path == current) {
                $0.folder = path
                $0.pickedFolder = true
            }
        }
    }
}
