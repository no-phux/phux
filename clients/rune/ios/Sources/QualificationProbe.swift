import UIKit

/// Only a simulator launch can consume the one-use pairing fixture. Launch
/// arguments never contain a credential or a command to execute.
@MainActor
final class QualificationProbe: NSObject {
    let session: String
    let onList: Bool
    let resuming: Bool
    /// How often the reopening step runs before its own turn: none, but for a run that looks for a rare failure.
    let reopens: Int
    private var contracts: [String] = []
    private var keyID: String?
    private var transport: String?
    private var failed = false
    private var stage = "contracts"
    #if targetEnvironment(simulator)
    private var notes: [String] = []
    #endif
    private var stem: String { (resuming ? "resume-" : "") + "blood-connection-diagnostics" }

    init?(arguments: [String]) {
        #if targetEnvironment(simulator)
        guard let at = arguments.firstIndex(of: "--qualification-session"),
              arguments.indices.contains(at + 1), arguments[at + 1] == "blood-ios-native" else { return nil }
        session = arguments[at + 1]
        resuming = arguments.contains("--qualification-resume")
        onList = !arguments.contains("--qualification-older")
        let count = arguments.firstIndex(of: "--qualification-reopens").map { arguments.dropFirst($0 + 1).first }
        reopens = count.flatMap { $0 }.flatMap(Int.init) ?? 0
        super.init()
        // Blood's renderer traces its frames to stderr when it is made, so stderr goes to a file this launch keeps.
        _ = setenv("BLOOD_UI_METAL_TRACE", "2", 1)
        _ = freopen(URL.documentsDirectory.appending(path: "blood-ui-metal-trace.txt").path, "a", stderr)
        #else
        return nil
        #endif
    }

    func testInputContracts() async throws {
        #if targetEnvironment(simulator)
        let trace = URL.documentsDirectory.appending(path: stem + ".jsonl")
        guard trace.path.withCString({ phux_rune_ios_capture_connection_diagnostics($0) }) else {
            throw NativeFailure.message("Could not start connection diagnostics.")
        }
        NotificationCenter.default.addObserver(self, selector: #selector(background),
            name: UIApplication.willResignActiveNotification, object: nil)
        contracts = try InputContractTests.run()
        contracts += try HapticsContractTests.run()
        contracts += try await PairingContractTests.run()
        contracts += try EarlierAppContractTests.run()
        #endif
    }

    func prepareConnection() async throws -> [String: Any] {
        #if targetEnvironment(simulator)
        stage = resuming ? "resume" : "pairing"
        let fixture = URL.documentsDirectory.appending(path: "qualification-connection.json")
        if !resuming { try await pair(fixture) }
        guard !FileManager.default.fileExists(atPath: fixture.path),
              let saved = try HostSettings.load(), HostSettings.computerName == session,
              let key = saved["key_id"] as? String, let endpoint = saved["endpoint"] as? String,
              let scheme = URLComponents(string: endpoint)?.scheme, ["quic", "wss"].contains(scheme)
        else { throw NativeFailure.message("Missing or invalid saved pairing.") }
        try NativeIdentity(configuration: saved).validate(configuration: saved)
        keyID = key
        transport = scheme
        stage = onList ? "session list" : "upgrade alert"
        return saved
        #else
        throw NativeFailure.message("Qualification is unavailable on a device.")
        #endif
    }

    #if targetEnvironment(simulator)
    private func pair(_ fixture: URL) async throws {
        let bytes = try Data(contentsOf: fixture)
        try FileManager.default.removeItem(at: fixture)
        guard let config = try JSONSerialization.jsonObject(with: bytes) as? [String: String],
              let link = config["pairing_link"] else { throw NativeFailure.message("Invalid fixture.") }
        let endpoint = config["qualification_endpoint"]
        let flow = PairingFlow(enroll: { invite, _ in
            var issued = try await NativeIdentity.enroll(configuration: invite.configuration, ticket: invite.ticket)
            if let endpoint { issued["endpoint"] = endpoint }
            return issued
        })
        var connected = false
        flow.connected = { _ in connected = true }
        flow.receive(link)
        guard case .review = flow.stage else { throw NativeFailure.message("Pairing import failed.") }
        flow.confirm()
        await flow.qualificationOperation?.value
        guard connected else { throw NativeFailure.message("Could not save pairing.") }
    }

    @objc private func background() {
        guard FileManager.default.fileExists(atPath: URL.documentsDirectory.appending(path: stem + ".finish").path),
              phux_rune_ios_finish_connection_diagnostics() else { return }
        try? write(["schema": 1, "sealed": true], name: "blood-background.json")
    }

    /// Timings and other facts that every later write carries, so that the last checkpoint does not hide them.
    func note(_ text: String) {
        #if targetEnvironment(simulator)
        notes.append(text)
        #endif
    }

    func checkpoint(_ name: String) throws {
        stage = name
        try write(["schema": 1, "stage": name, "notes": notes], name: "blood-probe-state.json")
    }

    func finish(_ proof: [String: Any]) throws {
        guard !failed, let keyID, let transport else { throw NativeFailure.message("No paired identity.") }
        var report: [String: Any] = ["schema": 1, "session": session, "key_id": keyID,
            "transport": transport, "resumed_identity": resuming, "input_contracts": contracts,
            "pid": ProcessInfo.processInfo.processIdentifier]
        report["proof"] = proof
        note(HandSurface.traceSummary())
        note(HandPaceCounts.all.summary)
        // The receipt takes no notes (its validator refuses other fields), so the timings go in the state file, written
        // last, which a green run keeps as evidence too.
        try checkpoint("finished")
        try write(report, name: "blood-qualification.json")
    }

    func write(_ object: [String: Any], name: String) throws {
        let bytes = try JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])
        try bytes.write(to: URL.documentsDirectory.appending(path: name), options: [.atomic, .completeFileProtection])
    }
    #endif

    /// `detail` is only ever a step's own message (a NativeFailure), never a platform error.
    func preparationFailure(_: String, detail: String? = nil) {
        #if targetEnvironment(simulator)
        guard !failed else { return }
        failed = true
        // Never persist a platform error, pairing link or clipboard contents.
        _ = phux_rune_ios_finish_connection_diagnostics()
        var failure: [String: Any] = ["schema": 1, "error": stage, "preparation_failed": true]
        if let detail { failure["detail"] = detail }
        failure["notes"] = notes
        try? write(failure, name: "blood-qualification.json")
        #endif
    }
}
