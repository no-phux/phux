import UIKit

/// One Blood surface for all paired computers. UIKit owns pairing and system sheets.
@MainActor
final class PhoneController: UIViewController, UIAdaptivePresentationControllerDelegate {
    private(set) var hand: HandSurface?
    private let probe = QualificationProbe(arguments: ProcessInfo.processInfo.arguments)
    private var qualificationTask: Task<Void, Never>?
    private var started = false
    private var pendingLink: String?
    private var pendingCard: String?
    /// What Blood is drawn on, for the clock above it.
    private var onDark: Bool?
    private let empty = UIContentUnavailableView(configuration: .empty())
    isolated deinit { qualificationTask?.cancel() }

    override var preferredStatusBarStyle: UIStatusBarStyle {
        guard hand != nil, let onDark else { return .default }
        return onDark ? .lightContent : .darkContent
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = UIColor(named: "LaunchGround") ?? .systemBackground
        empty.frame = view.bounds
        empty.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        empty.isHidden = true
        view.addSubview(empty)
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        guard !started else { return }
        started = true
        if let probe { qualify(probe); return }
        let outcome = EarlierHosts.carry()
        EarlierHosts.notice = outcome?.notice
        if HostSettings.computers.isEmpty {
            showSetup(outcome?.refusal)
        } else {
            openHand()
        }
        if let link = pendingLink {
            pendingLink = nil
            connection(link: link)
        } else if hand == nil { connection() }
        else { showNotice() }
    }

    private func showSetup(_ reason: String?) {
        var content = UIContentUnavailableConfiguration.empty()
        content.image = UIImage(systemName: "desktopcomputer")
        content.text = "Connect a computer"
        content.secondaryText = reason ?? "Pair with a computer running phux 2 to open your sessions."
        content.button = .borderedProminent()
        content.button.title = "Pair a computer"
        content.buttonProperties.primaryAction = UIAction { [weak self] _ in self?.connection() }
        empty.configuration = content
        empty.isHidden = false
    }

    private func qualify(_ probe: QualificationProbe) {
        qualificationTask = Task { [weak self] in
            do {
                try await probe.testInputContracts()
                _ = try await probe.prepareConnection()
                guard !Task.isCancelled, let self else { return }
                self.openHand()
                #if targetEnvironment(simulator)
                guard let hand = self.hand else { throw NativeFailure.message("Blood did not open") }
                try await hand.qualify(probe)
                #endif
            } catch {
                #if targetEnvironment(simulator)
                if let hand = self?.hand { probe.note("when it failed: \(hand.standing)") }
                #endif
                probe.preparationFailure(error.localizedDescription, detail: (error as? NativeFailure)?.errorDescription)
            }
        }
    }

    private static let pairingSchemes = Set(
        (Bundle.main.object(forInfoDictionaryKey: "CFBundleURLTypes") as? [[String: Any]] ?? [])
            .flatMap { $0["CFBundleURLSchemes"] as? [String] ?? [] })

    static func isPairingWebLink(_ url: URL) -> Bool {
        url.scheme == "https" && url.host() == "phux.sh" && url.path() == "/connect"
    }

    func importPairing(_ url: URL) {
        if url.scheme == "phux", ["inbox", "pane"].contains(url.host() ?? "") {
            if let hand { hand.openLink(url.absoluteString) }
            else { pendingCard = url.absoluteString }
            return
        }
        guard let scheme = url.scheme, Self.pairingSchemes.contains(scheme) || Self.isPairingWebLink(url) else { return }
        guard started else { pendingLink = url.absoluteString; return }
        connection(link: url.absoluteString)
    }

    func presentationControllerDidDismiss(_ presentationController: UIPresentationController) {
        setupClosed()
    }

    private func setupClosed() {
        if HostSettings.computers.isEmpty { showSetup(EarlierHosts.notice); return }
        if let hand { hand.run("refresh") } else { openHand() }
        showNotice()
    }

    private func connection(link: String? = nil) {
        if let nav = presentedViewController as? UINavigationController,
           let form = nav.viewControllers.first as? OnboardingController {
            guard let link else { return }
            nav.popToRootViewController(animated: false)
            if nav.presentedViewController != nil {
                nav.dismiss(animated: false) { form.receive(link) }
            } else { form.receive(link) }
            return
        }
        let form = OnboardingController(values: try? HostSettings.load())
        form.closed = { [weak self] in self?.setupClosed() }
        form.connected = { [weak self] _ in
            AgentCard.shared.forget()
            EarlierHosts.notice = nil
            self?.dismiss(animated: true) { self?.setupClosed() }
        }
        let nav = UINavigationController(rootViewController: form)
        if let link { form.receive(link) }
        present(nav, animated: true)
        nav.presentationController?.delegate = self
    }

    private func openHand() {
        let surface = HandSurface(onList: probe?.onList ?? false)
        surface.frame = view.bounds
        surface.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        surface.failed = { [weak self] in self?.failed($0) }
        surface.computersRequested = { [weak self] in self?.connection() }
        surface.olderServer = { [weak self] in self?.upgrade($0) }
        surface.wordsReturned = { [weak self] in self?.giveBack($0) }
        surface.groundChanged = { [weak self] in
            self?.onDark = $0
            self?.setNeedsStatusBarAppearanceUpdate()
        }
        hand = surface
        empty.isHidden = true
        view.addSubview(surface)
        if let link = pendingCard { pendingCard = nil; surface.openLink(link) }
        if probe == nil {
            DictationCenter.shared.present = { [weak self] in self?.dictate(to: $0) }
        }
    }

    private func failed(_ reason: String) {
        hand?.close()
        hand?.removeFromSuperview()
        hand = nil
        setNeedsStatusBarAppearanceUpdate()
        probe?.preparationFailure(reason)
        showSetup(reason)
    }

    private func upgrade(_ name: String) {
        hand?.olderComputer = name
        hand?.run("back")
        let alert = UIAlertController(title: "Update phux on \(name)",
            message: "This phone needs phux 2. Your pairing is saved. Update the computer, then reconnect.",
            preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "Computers", style: .default) { [weak self] _ in self?.connection() })
        alert.addAction(UIAlertAction(title: "OK", style: .cancel))
        present(alert, animated: true)
    }

    private func dictate(to target: TalkRequest) {
        var top: UIViewController = self
        while let next = top.presentedViewController { top = next }
        let sheet = talkSheet(target)
        if let open = top as? DictationSheet, let under = open.presentingViewController {
            if open.target == target { open.pressedAgain(); return }
            open.cancel { under.present(sheet, animated: true) }
            return
        }
        top.present(sheet, animated: true)
    }

    private func talkSheet(_ target: TalkRequest, back: ReturnedWords? = nil) -> DictationSheet {
        let chips = TalkChips(request: target, menu: { [weak self] in self?.hand?.talkMenu() },
                              makeDefault: { [weak self] in self?.hand?.setTalkHost($0) })
        let sheet = DictationSheet(target: target, chips: chips, back: back)
        sheet.send = { [weak self] request, words in self?.hand?.talk(request, words) }
        return sheet
    }

    /// Over whatever is open, also a sheet that listens to the next words.
    private func giveBack(_ back: ReturnedWords) {
        var top: UIViewController = self
        while let next = top.presentedViewController {
            // Nothing can be shown while the sheet that sent them is still going away.
            guard !next.isBeingDismissed else {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { [weak self] in self?.giveBack(back) }
                return
            }
            top = next
        }
        var target = TalkRequest(host: back.x.host, folder: back.x.folder)
        (target.pickedHost, target.pickedFolder) = (back.x.picked_host, back.x.picked_folder)
        // Home is an empty path, and a choice too.
        if target.pickedFolder { target.folder = back.x.folder }
        top.present(talkSheet(target, back: back), animated: true)
    }

    private func showNotice() {
        guard let notice = EarlierHosts.notice, presentedViewController == nil else { return }
        let alert = UIAlertController(title: "Some computers weren't carried over", message: notice, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "Change Computer", style: .default) { [weak self] _ in
            EarlierHosts.notice = nil
            self?.connection()
        })
        alert.addAction(UIAlertAction(title: "OK", style: .cancel) { _ in EarlierHosts.notice = nil })
        present(alert, animated: true)
    }
}
