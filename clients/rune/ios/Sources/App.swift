import UIKit

@main
@MainActor
final class AppDelegate: UIResponder, UIApplicationDelegate {
    static func main() {
        configHome()
        EarlierApp.forgetScenes() // Before UIKit reads its saved sessions.
        UIApplicationMain(CommandLine.argc, CommandLine.unsafeArgv, nil, NSStringFromClass(Self.self))
    }

    /// phux keeps config.toml (developer mode, Labs) under
    /// `$XDG_CONFIG_HOME`, else `$HOME/.config`. A device's `$HOME` is the
    /// app container, whose root an app may not write, so Settings could
    /// not save a switch there. Application Support is the app's own.
    /// Set once, before Rust or any other thread starts; an inherited
    /// value (a qualification run) is kept.
    private static func configHome() {
        guard let support = FileManager.default.urls(for: .applicationSupportDirectory,
                                                      in: .userDomainMask).first else { return }
        setenv("XDG_CONFIG_HOME", support.path, 0)
    }

    func application(_ application: UIApplication,
                     didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]?) -> Bool {
        EarlierApp.clearBadge()
        LivePush.listen()
        NotificationCenter.default.addObserver(self, selector: #selector(connecting),
                                               name: UIScene.willConnectNotification, object: nil)
        return true
    }

    @objc private func connecting(_ note: Notification) {
        if let scene = note.object as? UIScene { EarlierApp.claim(scene) }
    }

    func application(_ application: UIApplication, configurationForConnecting session: UISceneSession,
                     options: UIScene.ConnectionOptions) -> UISceneConfiguration {
        let configuration = UISceneConfiguration(name:"Rune", sessionRole:session.role)
        configuration.delegateClass = SceneDelegate.self
        return configuration
    }
}

@objc(PhuxRuneSceneDelegate)
@MainActor
final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private var root: RuneController?
    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        open(scene, url: options.urlContexts.first?.url ?? options.userActivities.compactMap(Self.webLink).first)
    }
    func open(_ scene: UIWindowScene, url: URL?) {
        let controller = RuneController()
        root = controller
        if let url { controller.importPairing(url) }
        let window = UIWindow(windowScene:scene)
        // UIKit's own controls take the house accent (the generated
        // AccentColor, with its dark and increased-contrast appearances).
        window.tintColor = UIColor(named: "AccentColor")
        // Rune draws its own header; a UIKit bar above it would double the chrome.
        window.rootViewController = controller
        self.window = window
        window.makeKeyAndVisible()
    }
    func scene(_ scene: UIScene, openURLContexts contexts: Set<UIOpenURLContext>) {
        if let url = contexts.first?.url { root?.importPairing(url) }
    }
    /// A universal link (the distributor's applinks:phux.sh): the same
    /// import and confirmation as a phux:// link.
    func scene(_ scene: UIScene, continue activity: NSUserActivity) {
        if let url = Self.webLink(activity) { root?.importPairing(url) }
    }
    nonisolated private static func webLink(_ activity: NSUserActivity) -> URL? {
        activity.activityType == NSUserActivityTypeBrowsingWeb ? activity.webpageURL : nil
    }
    func sceneDidBecomeActive(_ scene: UIScene) {
        for error in NativeIdentity.retryPendingCleanup() + HostSettings.retryPendingCleanup() {
            NSLog("Deferred credential cleanup: %@",error)
        }
        root?.setSceneActive(true)
    }
    func sceneWillResignActive(_ scene: UIScene) {
        AgentCard.shared.leave(connected: root?.surface?.attached == true)
        root?.setSceneActive(false)
    }
    func sceneDidEnterBackground(_ scene: UIScene) {
        root?.blood?.pause()
        root?.surface?.setActive(false)
    }
    // A quarter second before it is active: the link starts back meanwhile.
    func sceneWillEnterForeground(_ scene: UIScene) { root?.surface?.bridge?.foreground() }
    func sceneDidDisconnect(_ scene: UIScene) {
        root?.blood?.session.close()
        root?.surface?.close()
    }
}

@MainActor
final class RuneController: UIViewController, UIAdaptivePresentationControllerDelegate {
    private(set) var surface: RuneView?
    private(set) var blood: BloodTerminal?
    private let probe = QualificationProbe(arguments:ProcessInfo.processInfo.arguments)
    private var started = false
    private var pendingLink: String?
    private var pendingCard: String?
    private var qualificationTask: Task<Void,Never>?
    /// What the surface's edges show; UIKit continues it under the status
    /// bar and home indicator so the terminal is not framed by system chrome.
    private static let launchGround = UIColor(named: "LaunchGround") ?? .black
    private var ground = RuneController.launchGround
    private let empty = EmptyState()
    /// What an update could not carry from the app it replaced.
    private var refusal: String?
    isolated deinit { qualificationTask?.cancel() }
    private var groundIsDark: Bool {
        var (red, green, blue): (CGFloat, CGFloat, CGFloat) = (0, 0, 0)
        ground.getRed(&red, green: &green, blue: &blue, alpha: nil)
        return 0.2126 * red + 0.7152 * green + 0.0722 * blue < 0.5
    }
    override var preferredStatusBarStyle: UIStatusBarStyle { groundIsDark ? .lightContent : .darkContent }
    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = ground
        empty.frame = view.bounds
        empty.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        empty.isHidden = true // Until launch knows there is no saved computer.
        view.addSubview(empty)
    }
    private func paint(_ ground: UIColor) {
        guard ground != self.ground else { return }
        self.ground = ground
        view.backgroundColor = ground
        matchThemeMode()
        setNeedsStatusBarAppearanceUpdate()
        surface?.editor.match(dark: groundIsDark)
    }
    /// UIKit's sheets, menus and alerts take the terminal theme's mode, as
    /// Rune's chrome does, not the system appearance: a light terminal is
    /// not framed by dark system sheets. With no terminal there is no theme,
    /// only the launch ground, so first-run setup takes the system's. The
    /// surface still reads the system's own appearance from its scene
    /// (`RuneView.systemDark`).
    private func matchThemeMode() {
        let themed: UIUserInterfaceStyle = groundIsDark ? .dark : .light
        view.window?.overrideUserInterfaceStyle = blood != nil ? .dark : (surface == nil ? .unspecified : themed)
    }
    private func showDisconnected() {
        if let refusal {
            empty.show(title: "Pair your computer again", detail: refusal, primary: "Pair a computer") {
                [weak self] in self?.showConnection()
            }
            return
        }
        empty.show(title: "No computer connected",
            detail: "Pair this phone with a computer running Phux to open its terminals here.",
            primary: "Connect a computer", action: { [weak self] in self?.showConnection() },
            secondary: "Look around first", other: { [weak self] in self?.openDemo() })
    }
    /// The demo host (`mobile::demo::ENDPOINT` in Rust): canned panes, no
    /// network, nothing saved. Exit demo asks for the connection sheet.
    private func openDemo() { open(["endpoint": "phux-demo:"]) }
    /// A surface that cannot open or draw is replaced, not left dead under
    /// an alert: retrying builds a new one from the saved computer.
    private func showFailure(_ message: String) {
        surface?.close(); surface?.removeFromSuperview(); surface = nil
        paint(Self.launchGround)
        empty.show(title: "Couldn't open the terminal", detail: message, primary: "Try Again",
            action: { [weak self] in self?.reopen() },
            secondary: "Change computer", other: { [weak self] in self?.showConnection() })
    }
    private func reopen() {
        do {
            if let configuration = try HostSettings.load() { open(configuration, resuming: true) }
            else if refusal != nil { showDisconnected() }
            else { showConnection() }
        } catch { showFailure(error.localizedDescription) }
    }
    override func viewDidAppear(_ animated:Bool) {
        super.viewDidAppear(animated)
        matchThemeMode()
        guard !started else { return }
        started = true
        if let probe {
            qualify(probe)
            return
        }
        if let outcome = EarlierHosts.carry() {
            EarlierHosts.notice = outcome.notice
            refusal = outcome.carried == nil ? outcome.refusal : nil
        }
        if let link = pendingLink {
            pendingLink = nil
            connection(link: link)
            return
        }
        reopen()
    }

    private func qualify(_ probe: QualificationProbe) {
        qualificationTask = Task { [weak self] in
            do {
                try await probe.testInputContracts()
                let configuration = try await probe.prepareConnection()
                guard !Task.isCancelled, let self else { return }
                #if targetEnvironment(simulator)
                if ProcessInfo.processInfo.arguments.contains("--qualification-blood") {
                    self.open(configuration)
                    guard let terminal = self.blood else { throw NativeFailure.message("No Blood terminal") }
                    try await terminal.qualify(probe)
                }
                #endif
                self.open(configuration, workspace: true)
            } catch { probe.preparationFailure(error.localizedDescription); self?.show(error.localizedDescription) }
        }
    }
    /// The schemes the bundle declares (`cargo xtask ios build --url-scheme`), so a
    /// distributor's own scheme pairs exactly like the preview's.
    private static let pairingSchemes: Set<String> = Set(
        (Bundle.main.object(forInfoDictionaryKey: "CFBundleURLTypes") as? [[String: Any]] ?? [])
            .flatMap { $0["CFBundleURLSchemes"] as? [String] ?? [] })

    /// A tapped card, widget or Dynamic Island. The system hands the app
    /// its own links whichever schemes the bundle declares.
    private static func isCardLink(_ url: URL) -> Bool {
        url.scheme == "phux" && ["inbox", "pane"].contains(url.host() ?? "")
    }

    /// The phux.sh pairing page, the one web link the app opens: a custom
    /// scheme any app can register, a universal link only this one.
    static func isPairingWebLink(_ url: URL) -> Bool {
        url.scheme == "https" && url.host() == "phux.sh" && url.path() == "/connect"
    }

    func importPairing(_ url: URL) {
        if Self.isCardLink(url) {
            guard started else { pendingCard = url.absoluteString; return }
            if blood != nil, let saved = try? HostSettings.load() {
                pendingCard = url.absoluteString
                open(saved, resuming: true, workspace: true)
            } else { surface?.openLink(url.absoluteString) }
            return
        }
        guard let scheme = url.scheme, Self.pairingSchemes.contains(scheme) || Self.isPairingWebLink(url) else { return }
        guard started else { pendingLink = url.absoluteString; return }
        connection(link: url.absoluteString)
    }

    private func showConnection() { connection(link: nil) }

    func setSceneActive(_ active: Bool) {
        // A native setup sheet must own input even after returning from a
        // camera permission prompt or Tailscale's approval browser. Without
        // one, a passing interruption (Control Center, a banner) keeps the
        // keyboard it would only bring straight back.
        // The camera is a navigation controller too, but not setup.
        let covered = presentedViewController is UINavigationController
            && !(presentedViewController is UIImagePickerController)
        surface?.setActive(active && !covered, keepingKeyboard: !covered)
        if active && !covered { blood?.session.resume() }
    }

    func presentationControllerDidDismiss(_ presentationController: UIPresentationController) {
        setupClosed()
    }

    /// Setup went away without pairing. Opened by a pairing link at launch,
    /// it came before the saved computer did: backing out returns to it.
    private func setupClosed() {
        if surface == nil, blood == nil, let saved = try? HostSettings.load() { open(saved, resuming: true) }
        setSceneActive(UIApplication.shared.applicationState == .active)
    }

    private func connection(link: String?) {
        if let nav = presentedViewController as? UINavigationController,
           let form = nav.viewControllers.first as? OnboardingController {
            guard link != nil else { return }
            nav.popToRootViewController(animated: false)
            deliver(link, to: form, navigation: nav)
            return
        }
        if surface == nil, blood == nil, empty.isHidden { showDisconnected() }
        // Unreadable saved settings must not block pairing again.
        let form = OnboardingController(values: try? HostSettings.load())
        form.closed = { [weak self] in self?.setupClosed() }
        form.demo = { [weak self] in self?.dismiss(animated: true) { self?.openDemo() } }
        form.connected = { [weak self] configuration in
            AgentCard.shared.forget()
            EarlierHosts.notice = nil // Its own pairing replaced what that described.
            self?.dismiss(animated:true) { self?.open(configuration) }
        }
        let nav = UINavigationController(rootViewController: form)
        if let link { form.receive(link) }
        surface?.setActive(false)
        blood?.pause()
        present(nav, animated:true)
        nav.presentationController?.delegate = self
    }

    private func deliver(_ link: String?, to form: OnboardingController, navigation: UINavigationController) {
        guard let link else { return }
        if navigation.presentedViewController != nil {
            navigation.dismiss(animated: false) { form.receive(link) }
        } else { form.receive(link) }
    }
    private func show(_ message:String) {
        let alert = UIAlertController.alert(title: "Phux couldn't start", message: message)
        alert.addAction(UIAlertAction(title:"OK",style:.default))
        present(alert,animated:true)
    }
    private func open(_ saved: [String: Any], resuming: Bool = false, workspace: Bool = false) {
        surface?.close(); surface?.removeFromSuperview(); surface = nil
        blood?.session.close(); blood?.removeFromSuperview(); blood = nil
        DictationCenter.shared.present = nil
        // Words only: what banners call the computer. A tailnet name reads
        // best as its first label; an address stays whole.
        var configuration = saved
        if resuming { configuration["resume"] = true }
        if let name = HostSettings.computerName {
            let label = name.split(separator: ".").first.map(String.init) ?? name
            let hostname = name.contains(where: \.isLetter) && !name.contains(" ")
            configuration["name"] = hostname ? label : name
        }
        if workspace || pendingCard != nil || configuration["endpoint"] as? String == "phux-demo:" {
            openWorkspace(configuration)
        } else { openTerminal(configuration) }
    }

    private func openTerminal(_ configuration: [String: Any]) {
        let terminal = BloodTerminal(configuration: configuration)
        terminal.frame = view.bounds
        terminal.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        terminal.changeComputer = { [weak self] in self?.showConnection() }
        terminal.openWorkspace = { [weak self] in self?.open(configuration, workspace: true) }
        terminal.openSession = { [weak self] in self?.chooseSession(configuration) }
        terminal.explainLink = { [weak self] in self?.confirmLink($0) }
        blood = terminal
        empty.isHidden = true
        view.addSubview(terminal)
        paint(terminal.backgroundColor ?? .black)
        matchThemeMode()
        showNotice()
        if probe == nil {
            DictationCenter.shared.present = { [weak self] request in
                self?.open(configuration, workspace: true)
                self?.dictate(to: request)
            }
        }
    }

    private func chooseSession(_ configuration: [String: Any]) {
        let alert = UIAlertController(title: "Open session", message: nil, preferredStyle: .alert)
        alert.addTextField { field in
            field.placeholder = "Session name"
            field.autocapitalizationType = .none
            field.autocorrectionType = .no
            field.text = configuration["session"] as? String
        }
        alert.addAction(UIAlertAction(title: "Cancel", style: .cancel))
        alert.addAction(UIAlertAction(title: "Open", style: .default) { [weak self, weak alert] _ in
            guard let text = alert?.textFields?.first?.text, !text.isEmpty else { return }
            var next = configuration
            next["session"] = text
            self?.open(next)
        })
        present(alert, animated: true)
    }

    private func confirmLink(_ text: String) {
        guard presentedViewController == nil, let url = URL(string: text),
              ["http", "https"].contains(url.scheme?.lowercased() ?? ""), let host = url.host else { return }
        let alert = UIAlertController(title: "Open \(host)?", message: text, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "Cancel", style: .cancel))
        alert.addAction(UIAlertAction(title: "Open", style: .default) { _ in UIApplication.shared.open(url) })
        present(alert, animated: true)
    }

    private func openWorkspace(_ saved: [String: Any]) {
        var configuration = saved
        let app = Bundle.main.infoDictionary ?? [:]
        if let title = app["CFBundleDisplayName"] as? String, let version = app["CFBundleShortVersionString"] as? String {
            configuration["app"] = "\(title) \(version)"
        }
        // About's device line: the model identifier ("iPhone18,1") and the
        // system, words only.
        var system = utsname()
        uname(&system)
        let model = withUnsafeBytes(of: &system.machine) { bytes in
            String(decoding: bytes.prefix(while: { $0 != 0 }), as: UTF8.self)
        }
        let device = UIDevice.current
        configuration["device"] = "\(model) · \(device.systemName) \(device.systemVersion)"
        let surface = RuneView(configuration:configuration)
        surface.qualification = probe
        probe?.surface = surface
        surface.failed = { [weak self] message in
            self?.probe?.failure(message)
            self?.showFailure(message)
        }
        surface.editor.match(dark: groundIsDark)
        surface.connectionRequested = { [weak self] in self?.showConnection() }
        surface.groundChanged = { [weak self] ground in self?.paint(ground) }
        empty.isHidden = true
        surface.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(surface)
        NSLayoutConstraint.activate([
            surface.topAnchor.constraint(equalTo:view.safeAreaLayoutGuide.topAnchor),
            surface.leadingAnchor.constraint(equalTo:view.safeAreaLayoutGuide.leadingAnchor),
            surface.trailingAnchor.constraint(equalTo:view.safeAreaLayoutGuide.trailingAnchor),
            // Not the keyboard's top: the surface keeps its size as the
            // keyboard moves, and what docks on it rides its edge
            // (`KeyboardEdge.swift`).
            surface.bottomAnchor.constraint(equalTo:view.safeAreaLayoutGuide.bottomAnchor)])
        self.surface = surface
        // A theme whose ground is the launch ground repaints nothing.
        matchThemeMode()
        if let link = pendingCard { pendingCard = nil; surface.openLink(link) }
        // Only once there is a computer to send to; a run before waits here.
        if probe == nil { DictationCenter.shared.present = { [weak self] in self?.dictate(to: $0) } }
        showNotice()
    }

    /// The Action Button: listen for `target`, or send if already listening.
    private func dictate(to target: TalkRequest) {
        // Over whatever is in front (an alert, the attachment picker), not instead of it.
        var top: UIViewController = self
        while let next = top.presentedViewController { top = next }
        let chips = TalkChips(request: target, menu: { [weak self] in self?.surface?.talkMenu() },
                              makeDefault: { [weak self] in self?.surface?.setTalkHost($0) })
        let sheet = DictationSheet(target: target, chips: chips)
        sheet.send = { [weak self] request, words in self?.surface?.talk(request, words) }
        if let open = top as? DictationSheet, let under = open.presentingViewController {
            if open.target == target { open.pressedAgain(); return }
            // One microphone: another target's sheet replaces this one.
            open.cancel { under.present(sheet, animated: true) }
            return
        }
        top.present(sheet, animated: true)
    }

    private func showNotice() {
        guard let notice = EarlierHosts.notice, probe == nil, presentedViewController == nil else { return }
        let alert = UIAlertController(title: "Some computers weren't carried over", message: notice, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "Change Computer", style: .default) { [weak self] _ in
            EarlierHosts.notice = nil
            self?.showConnection()
        })
        alert.addAction(UIAlertAction(title: "OK", style: .cancel) { _ in EarlierHosts.notice = nil })
        present(alert, animated: true)
    }
}

/// What the root shows without a surface, so dismissing setup or a failed
/// open never leaves a blank screen. Dark like the launch screen.
@MainActor
private final class EmptyState: UIView {
    private let body = UIContentUnavailableView(configuration: .empty())
    init() {
        super.init(frame: .zero)
        overrideUserInterfaceStyle = .dark
        body.frame = bounds
        body.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        addSubview(body)
    }
    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

    func show(title: String, detail: String, primary: String, action: @escaping () -> Void,
              secondary: String? = nil, other: (() -> Void)? = nil) {
        var content = UIContentUnavailableConfiguration.empty()
        content.image = UIImage(systemName: "desktopcomputer")
        content.text = title
        content.secondaryText = detail
        content.button = .borderedProminent()
        content.button.baseForegroundColor = .systemBackground // White on the light accent is unreadable.
        content.button.title = primary
        content.buttonProperties.primaryAction = UIAction { _ in action() }
        if let secondary, let other {
            content.secondaryButton = .bordered()
            content.secondaryButton.title = secondary
            content.secondaryButtonProperties.primaryAction = UIAction { _ in other() }
        }
        body.configuration = content
        isHidden = false
    }
}
