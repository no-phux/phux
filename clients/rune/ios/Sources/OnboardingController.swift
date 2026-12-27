import UIKit

/// First run is Scan, Paste or Find a computer—not a credential form. A
/// staged pairing takes the whole screen, so confirming is never one row
/// among other ways to connect.
@MainActor
final class OnboardingController: UITableViewController {
    private enum Screen { case choices, review, enrolling, finish }

    var connected: (([String: Any]) -> Void)?
    var closed: (() -> Void)?
    /// "Look around first": the demo host, offered while no computer is open.
    var demo: (() -> Void)?
    private let saved: [String: Any]?
    /// The computer this phone already opens.
    private let current: String?
    /// Every paired computer; tapping one opens it without pairing again.
    private var computers = HostSettings.computers
    let flow: PairingFlow
    private var camera: Task<Void, Never>?
    private var displayed = Screen.choices
    /// A problem no alert could deliver, kept in the list until one can.
    private var notice: PairingFlow.Problem?

    init(values: [String: Any]?, flow: PairingFlow = PairingFlow()) {
        saved = values
        self.flow = flow
        current = values.map { _ in HostSettings.computerName ?? "your computer" }
        super.init(style: .insetGrouped)
    }
    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
    isolated deinit { camera?.cancel() }

    override func viewDidLoad() {
        super.viewDidLoad()
        title = current == nil ? "Connect a computer" : "Change computer"
        navigationItem.leftBarButtonItem = UIBarButtonItem(systemItem: .cancel,
            primaryAction: UIAction { [weak self] _ in self?.cancel() })
        pasteConfiguration = UIPasteConfiguration(forAccepting: NSString.self)
        flow.changed = { [weak self] in self?.refresh() }
        flow.failed = { [weak self] in self?.interrupt($0) }
        flow.connected = { [weak self] values in
            UINotificationFeedbackGenerator().notificationOccurred(.success)
            self?.connected?(values)
        }
        tableView.accessibilityIdentifier = "rune-onboarding"
        tableView.sectionHeaderHeight = UITableView.automaticDimension
        tableView.estimatedSectionHeaderHeight = 160
        registerForTraitChanges([UITraitPreferredContentSizeCategory.self]) { (self: Self, _: UITraitCollection) in
            self.tableView.reloadData() // Header heights are not re-measured on their own.
        }
    }

    @discardableResult
    func receive(_ link: String) -> Bool {
        loadViewIfNeeded()
        let accepted = flow.receive(link)
        if accepted { tableView.scrollToRow(at: IndexPath(row: 0, section: 0), at: .top, animated: false) }
        return accepted
    }

    private var screen: Screen {
        switch flow.stage {
        case .welcome: .choices
        case .review: .review
        case .enrolling: .enrolling
        case .finish: .finish
        }
    }

    private func refresh() {
        let previous = displayed
        displayed = screen
        if flow.problem == nil { notice = nil }
        isModalInPresentation = displayed == .enrolling
        tableView.separatorStyle = displayed == .choices ? .singleLine : .none
        guard displayed != previous, view.window != nil else { tableView.reloadData(); return }
        UIView.transition(with: tableView, duration: 0.2, options: .transitionCrossDissolve) {
            self.tableView.reloadData()
        }
        UIAccessibility.post(notification: .screenChanged, argument: nil)
    }

    private func cancel() {
        camera?.cancel(); camera = nil
        flow.cancel()
        dismiss(animated: true, completion: closed)
    }

    /// The demo's section, last, while no computer is open.
    private var offersDemo: Bool { current == nil && demo != nil }

    override func numberOfSections(in tableView: UITableView) -> Int {
        screen == .choices ? (offersDemo ? 4 : 3) : 1
    }

    override func tableView(_ tableView: UITableView, numberOfRowsInSection section: Int) -> Int {
        switch screen {
        case .choices: section == 0 ? max(computers.count, 1) + (notice == nil ? 0 : 1) : section == 1 ? 3 : 1
        case .review, .finish: 2
        case .enrolling: 0
        }
    }

    override func tableView(_ tableView: UITableView, titleForHeaderInSection section: Int) -> String? {
        guard screen == .choices else { return nil }
        return [current == nil ? "Your terminals, wherever you are" : "Your computers",
                "Choose how to connect", "More options", "Not ready to pair?"][section]
    }

    override func tableView(_ tableView: UITableView, viewForHeaderInSection section: Int) -> UIView? {
        switch flow.stage {
        case .welcome: nil
        case .review(let invite):
            OnboardingHero(symbol: "desktopcomputer", title: "Pair with \(invite.name)?",
                detail: "This phone will connect to \(invite.host). Only continue if that's your computer.")
        case .enrolling(let name):
            OnboardingHero(symbol: nil, title: "Pairing with \(name)…",
                detail: flow.code.map { "Confirm this code on your computer: \($0)" }
                    ?? "Giving this phone its own key. This takes a few seconds.")
        case .finish:
            OnboardingHero(symbol: "key", title: "Almost there", detail: flow.message ?? "")
        }
    }

    override func tableView(_ tableView: UITableView, titleForFooterInSection section: Int) -> String? {
        switch (screen, section) {
        case (.choices, 0):
            current.map { _ in "Tap a computer to switch to it, or swipe to forget it. Pairing another adds it here." }
                ?? "Nothing to type. Pairing gives this phone its own key for your computer."
        case (.choices, 1):
            "On your computer, run \(pairCommand). Scan the QR code it shows, or copy its link and paste it here. Tailscale can find your computers and fetch the code for you."
        case (.choices, 2): "Only for troubleshooting or a custom address."
        case (.choices, _): "Sample agents on a pretend computer. Nothing connects or is saved."
        case (.review, _): flow.message
        default: nil
        }
    }

    override func tableView(_ tableView: UITableView, cellForRowAt indexPath: IndexPath) -> UITableViewCell {
        switch screen {
        case .choices: choice(at: indexPath)
        case .review where indexPath.row == 0: action("Pair & Connect", "confirm-pairing") { $0.confirm() }
        case .finish where indexPath.row == 0: action("Try Again", "retry-pairing-save") { $0.confirm() }
        default: action("Cancel", "cancel-pairing", prominent: false) { $0.cancel() }
        }
    }

    private func action(_ title: String, _ identifier: String, prominent: Bool = true,
                        _ perform: @escaping (PairingFlow) -> Void) -> UITableViewCell {
        let cell = PairingActionCell(title: title, prominent: prominent, tint: view.tintColor) { [weak self] in
            if let self { perform(self.flow) }
        }
        cell.accessibilityIdentifier = identifier
        return cell
    }

    private func choice(at indexPath: IndexPath) -> UITableViewCell {
        switch (indexPath.section, indexPath.row) {
        case (0, let row) where row < max(computers.count, 1): return status(row)
        case (0, _):
            let cell = row(notice?.title ?? "", detail: notice?.message ?? "",
                           icon: "exclamationmark.triangle.fill", tint: .systemOrange, tappable: false)
            cell.accessibilityIdentifier = "pairing-notice"
            return cell
        case (2, _):
            return row("Advanced setup", detail: "Enter connection settings by hand", icon: "slider.horizontal.3")
        case (3, _):
            let cell = row("Look around first", detail: "Try phux with a demo computer", icon: "eye")
            cell.accessibilityIdentifier = "look-around"
            return cell
        default:
            let choices = [("Scan pairing QR", "Use this phone's camera", "qrcode.viewfinder"),
                           ("Paste pairing link", "Use the link you copied from your computer", "doc.on.clipboard"),
                           ("Find with Tailscale", "Sign in and choose a computer", "network")]
            let choice = choices[indexPath.row]
            let cell = row(choice.0, detail: choice.1, icon: choice.2)
            cell.accessibilityIdentifier = ["scan-pairing", "paste-pairing", "find-tailnet"][indexPath.row]
            if indexPath.row == 1 { cell.accessoryView = pasteControl() }
            return cell
        }
    }

    private func status(_ index: Int) -> UITableViewCell {
        guard computers.indices.contains(index) else {
            return row("Welcome to phux", detail: "Keep your terminals running on your computer. Open them here.",
                       icon: "desktopcomputer", tappable: false)
        }
        let computer = computers[index]
        let endpoint = computer["endpoint"] as? String
        guard endpoint != HostSettings.currentEndpoint else {
            let cell = row(current ?? HostSettings.label(computer), detail: "Open on this phone",
                           icon: "checkmark.circle.fill", tappable: false)
            cell.accessibilityIdentifier = "current-computer"
            return cell
        }
        let cell = row(HostSettings.label(computer), detail: URLComponents(string: endpoint ?? "")?.host ?? "",
                       icon: "desktopcomputer")
        cell.accessibilityIdentifier = "saved-computer"
        return cell
    }

    /// A paired computer other than the open one, by row.
    private func saved(_ indexPath: IndexPath) -> String? {
        guard screen == .choices, indexPath.section == 0, computers.indices.contains(indexPath.row),
              let endpoint = computers[indexPath.row]["endpoint"] as? String,
              endpoint != HostSettings.currentEndpoint else { return nil }
        return endpoint
    }

    private func open(_ endpoint: String) {
        do {
            guard let values = try HostSettings.select(endpoint) else { return }
            UISelectionFeedbackGenerator().selectionChanged()
            connected?(values)
        } catch {
            show(PairingFlow.Problem(title: "Couldn't open that computer", message: error.localizedDescription))
        }
    }

    override func tableView(_ tableView: UITableView,
                            trailingSwipeActionsConfigurationForRowAt indexPath: IndexPath) -> UISwipeActionsConfiguration? {
        guard let endpoint = saved(indexPath) else { return nil }
        let name = HostSettings.label(computers[indexPath.row])
        let forget = UIContextualAction(style: .destructive, title: "Forget") { [weak self] _, _, done in
            done(false)
            self?.confirmForget(endpoint, name: name)
        }
        return UISwipeActionsConfiguration(actions: [forget])
    }

    private func confirmForget(_ endpoint: String, name: String) {
        let alert = UIAlertController(title: "Forget \(name)?",
            message: "This phone removes its key for \(name). To use it again, pair it again.", preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "Forget", style: .destructive) { [weak self] _ in
            guard let self else { return }
            do { try HostSettings.forget(endpoint) }
            catch { NSLog("Forgetting a computer left cleanup: %@", error.localizedDescription) }
            self.computers = HostSettings.computers
            self.tableView.reloadData()
        })
        alert.addAction(UIAlertAction(title: "Cancel", style: .cancel))
        present(alert, animated: true)
    }

    /// Pasting through the system control never asks; tapping the row does, once.
    private func pasteControl() -> UIPasteControl {
        let options = UIPasteControl.Configuration()
        options.displayMode = .iconOnly
        let paste = UIPasteControl(configuration: options)
        // UITableView accessory views need their own nonzero bounds;
        // intrinsic content size alone leaves this control invisible.
        paste.frame = CGRect(x: 0, y: 0, width: 44, height: 44)
        paste.accessibilityLabel = "Paste pairing link"
        paste.target = self
        return paste
    }

    private func row(_ title: String, detail: String, icon: String, tint: UIColor? = nil,
                     tappable: Bool = true) -> UITableViewCell {
        let cell = UITableViewCell.titled(title, detail: detail, icon: icon, tint: tint ?? view.tintColor)
        cell.accessoryType = tappable ? .disclosureIndicator : .none
        cell.selectionStyle = tappable ? .default : .none
        return cell
    }

    override func tableView(_ tableView: UITableView, shouldHighlightRowAt indexPath: IndexPath) -> Bool {
        screen == .choices && indexPath.section > 0 || saved(indexPath) != nil
    }

    override func tableView(_ tableView: UITableView, didSelectRowAt indexPath: IndexPath) {
        tableView.deselectRow(at: indexPath, animated: true)
        guard screen == .choices else { return }
        if let endpoint = saved(indexPath) { open(endpoint); return }
        switch (indexPath.section, indexPath.row) {
        case (1, 0): scan()
        case (1, 1): pasteLink()
        case (1, _): tailnet()
        case (2, _): advanced()
        case (3, _): demo?()
        default: break
        }
    }

    override func paste(itemProviders: [NSItemProvider]) {
        guard screen != .enrolling, let provider = itemProviders.first,
              provider.canLoadObject(ofClass: NSString.self) else { return }
        provider.loadObject(ofClass: NSString.self) { [weak self] value, _ in
            guard let text = value as? String else { return }
            Task { @MainActor [weak self] in self?.receive(text) }
        }
    }

    private func pasteLink() {
        let text = UIPasteboard.general.string?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        guard !text.isEmpty else {
            show(PairingFlow.Problem(title: "There's no link to paste",
                message: "Copy the whole link that \(pairCommand) prints on your computer, then try again."))
            return
        }
        receive(text)
    }

    private func scan() {
        guard camera == nil else { return }
        camera = Task { [weak self] in
            defer { self?.camera = nil }
            do {
                try await PairingScanner.cameraReady()
                guard !Task.isCancelled, let self, self.view.window != nil else { return }
                let scanner = PairingScanner()
                scanner.received = { [weak self] in self?.receive($0) }
                scanner.failed = { [weak self] in self?.cameraFailed($0) }
                let navigation = UINavigationController(rootViewController: scanner)
                navigation.overrideUserInterfaceStyle = .dark
                self.present(navigation, animated: true)
            } catch { self?.cameraFailed(error.localizedDescription) }
        }
    }

    private func advanced() {
        let form = ConnectionForm(values: saved)
        form.connected = { [weak self] in self?.connected?($0) }
        navigationController?.pushViewController(form, animated: true)
    }

    private func tailnet() {
        let controller = TailscaleSetupController()
        controller.received = { [weak self] text in self?.receive(text) ?? false }
        navigationController?.pushViewController(controller, animated: true)
    }

    /// A failure must interrupt: felt, spoken and shown, not left in a footnote.
    private func interrupt(_ problem: PairingFlow.Problem) {
        UINotificationFeedbackGenerator().notificationOccurred(.error)
        UIAccessibility.post(notification: .announcement, argument: "\(problem.title). \(problem.message)")
        notice = show(problem) ? nil : problem
        tableView.reloadData()
    }

    private func cameraFailed(_ message: String) {
        let denied = PairingScanner.needsSettings
        show(PairingFlow.Problem(title: denied ? "Phux can't use the camera" : "The camera can't scan right now",
                                 message: message), settings: denied)
    }

    /// Only while this screen is the one in front. Returns whether it was shown.
    @discardableResult
    private func show(_ problem: PairingFlow.Problem, settings: Bool = false) -> Bool {
        guard view.window != nil, presentedViewController == nil,
              navigationController.map({ $0.topViewController === self }) ?? true else { return false }
        let alert = UIAlertController.alert(title: problem.title, message: problem.message)
        if settings {
            alert.addAction(UIAlertAction(title: "Open Settings", style: .default) { _ in
                if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
            })
        }
        alert.addAction(UIAlertAction(title: "OK", style: .cancel))
        present(alert, animated: true)
        return true
    }
}
