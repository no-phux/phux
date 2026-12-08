import AppIntents
import Foundation

// Shortcuts, Spotlight and Siri actions for the Mac app. `cargo xtask
// package` compiles this file into the app's executable and writes the
// App Intents metadata beside it (MAC.md); a Cargo-only build has none.
// Each action hands its request to Rust through the same bridge
// AppleScript uses (src/features/opened/scripting/intents.rs), which
// validates it, waits for the server's sessions and answers once it ran.

/// Rust's answer: `error` is nil when the request ran; `session` names the
/// session it ran in, when there is one. Both are borrowed for the call.
typealias PhuxIntentDone = @convention(c) (
    UnsafeMutableRawPointer?, UnsafePointer<CChar>?, UnsafePointer<CChar>?
) -> Void

@_silgen_name("phux_intent_run")
func phuxIntentRun(
    _ command: UnsafePointer<CChar>?, _ folder: UnsafePointer<CChar>?,
    _ context: UnsafeMutableRawPointer?, _ done: PhuxIntentDone)

@_silgen_name("phux_intent_new_session")
func phuxIntentNewSession(
    _ name: UnsafePointer<CChar>?, _ folder: UnsafePointer<CChar>?,
    _ context: UnsafeMutableRawPointer?, _ done: PhuxIntentDone)

@_silgen_name("phux_intent_show")
func phuxIntentShow(
    _ session: UnsafePointer<CChar>?, _ context: UnsafeMutableRawPointer?,
    _ done: PhuxIntentDone)

/// Why phux couldn't do an action, as Rust said it.
struct PhuxIntentError: Error, CustomLocalizedStringResourceConvertible {
    let message: String
    var localizedStringResource: LocalizedStringResource { "\(message)" }
}

/// One waiting action, kept alive across the call into Rust.
private final class Waiting: @unchecked Sendable {
    let continuation: CheckedContinuation<String?, Error>
    init(_ continuation: CheckedContinuation<String?, Error>) { self.continuation = continuation }
}

/// Rust answers each request exactly once, on the main thread.
private let answered: PhuxIntentDone = { context, error, session in
    guard let context else { return }
    let waiting = Unmanaged<Waiting>.fromOpaque(context).takeRetainedValue()
    if let error {
        waiting.continuation.resume(throwing: PhuxIntentError(message: String(cString: error)))
    } else {
        waiting.continuation.resume(returning: session.map { String(cString: $0) })
    }
}

/// Hand one request to Rust and wait for its answer: the session it ran in.
@MainActor
private func ask(
    _ call: (UnsafeMutableRawPointer, @escaping PhuxIntentDone) -> Void
) async throws -> String? {
    try await withCheckedThrowingContinuation { continuation in
        call(Unmanaged.passRetained(Waiting(continuation)).toOpaque(), answered)
    }
}

/// A folder's path for Rust, or nil.
private func path(_ folder: URL?) -> String? { folder?.path(percentEncoded: false) }

struct RunCommandIntent: AppIntent {
    static let title: LocalizedStringResource = "Run Command in Phux"
    static let description = IntentDescription(
        "Opens a new tab in the session Phux shows and runs a command line in your login shell. The tab stays open on the shell afterwards.")
    static let openAppWhenRun = true

    @Parameter(title: "Command Line")
    var command: String

    @Parameter(title: "Folder", description: "Where to run it. Without it, the folder of the terminal in front.")
    var folder: URL?

    static var parameterSummary: some ParameterSummary {
        Summary("Run \(\.$command) in Phux") { \.$folder }
    }

    @MainActor
    func perform() async throws -> some IntentResult & ReturnsValue<String?> {
        let (command, folder) = (self.command, path(self.folder))
        let session = try await ask { context, done in
            command.withCString { command in
                withOptional(folder) { phuxIntentRun(command, $0, context, done) }
            }
        }
        return .result(value: session)
    }
}

struct NewSessionIntent: AppIntent {
    static let title: LocalizedStringResource = "New Phux Session"
    static let description = IntentDescription(
        "Creates a Phux session and shows it, once the server lists it.")
    static let openAppWhenRun = true

    @Parameter(title: "Name", description: "Without it, the folder's name, or one Phux chooses.")
    var name: String?

    @Parameter(title: "Folder", description: "Where its first terminal starts.")
    var folder: URL?

    static var parameterSummary: some ParameterSummary {
        Summary("New Phux session") {
            \.$name
            \.$folder
        }
    }

    @MainActor
    func perform() async throws -> some IntentResult & ReturnsValue<String?> {
        let (name, folder) = (self.name, path(self.folder))
        let session = try await ask { context, done in
            withOptional(name) { name in
                withOptional(folder) { phuxIntentNewSession(name, $0, context, done) }
            }
        }
        return .result(value: session)
    }
}

struct ShowSessionIntent: AppIntent {
    static let title: LocalizedStringResource = "Show Phux Session"
    static let description = IntentDescription("Brings Phux to the front showing a session.")
    static let openAppWhenRun = true

    @Parameter(title: "Session")
    var session: String

    static var parameterSummary: some ParameterSummary { Summary("Show \(\.$session) in Phux") }

    @MainActor
    func perform() async throws -> some IntentResult {
        let session = self.session
        _ = try await ask { context, done in
            session.withCString { phuxIntentShow($0, context, done) }
        }
        return .result()
    }
}

/// `text` as a C string for the call, or NULL.
private func withOptional<T>(_ text: String?, _ body: (UnsafePointer<CChar>?) -> T) -> T {
    guard let text else { return body(nil) }
    return text.withCString(body)
}

struct PhuxShortcuts: AppShortcutsProvider {
    static var appShortcuts: [AppShortcut] {
        AppShortcut(
            intent: NewSessionIntent(), phrases: ["New \(.applicationName) session"],
            shortTitle: "New Session", systemImageName: "plus.rectangle.on.rectangle")
        AppShortcut(
            intent: RunCommandIntent(), phrases: ["Run a command in \(.applicationName)"],
            shortTitle: "Run Command", systemImageName: "terminal")
    }
}
