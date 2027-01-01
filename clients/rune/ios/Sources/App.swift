import UIKit

@main
@MainActor
final class AppDelegate: UIResponder, UIApplicationDelegate {
    static func main() {
        // A write to a socket whose other end has closed is an error for whoever writes, and not the end of the app.
        // It holds for both ends of the pipe to the network and for any other socket. Before a thread starts.
        signal(SIGPIPE, SIG_IGN)
        configHome()
        EarlierApp.forgetScenes() // Before UIKit reads its saved sessions.
        UIApplicationMain(CommandLine.argc, CommandLine.unsafeArgv, nil, NSStringFromClass(Self.self))
    }

    /// phux keeps config.toml (developer mode, Labs) under
    /// `$XDG_CONFIG_HOME`, else `$HOME/.config`, and what its views
    /// remember under `$XDG_STATE_HOME`. A device's `$HOME` is the
    /// app container, whose root an app may not write, so Settings could
    /// not save a switch there. Application Support is the app's own.
    /// Set once, before Rust or any other thread starts; an inherited
    /// value (a qualification run) is kept.
    private static func configHome() {
        guard let support = FileManager.default.urls(for: .applicationSupportDirectory,
                                                      in: .userDomainMask).first else { return }
        setenv("XDG_CONFIG_HOME", support.path, 0)
        setenv("XDG_STATE_HOME", support.path, 0)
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
    private var root: PhoneController?
    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        open(scene, url: options.urlContexts.first?.url ?? options.userActivities.compactMap(Self.webLink).first)
    }
    func open(_ scene: UIWindowScene, url: URL?) {
        let controller = PhoneController()
        root = controller
        if let url { controller.importPairing(url) }
        let window = UIWindow(windowScene:scene)
        // UIKit's own controls take the house accent (the generated
        // AccentColor, with its dark and increased-contrast appearances).
        window.tintColor = UIColor(named: "AccentColor")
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
    }
    func sceneWillResignActive(_ scene: UIScene) {
        root?.hand?.leaveAgentCard()
    }
    func sceneDidDisconnect(_ scene: UIScene) {
        root?.hand?.close()
    }
}
