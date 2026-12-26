import UIKit

/// The runner's request to exercise the Liquid Glass controls: a Darwin
/// notification, posted inside the simulator after the terminal screenshot.
private let glassSignal = "sh.phux.rune.qualification.glass"

// Darwin notifications arrive on an arbitrary thread; like a wake, the weak
// probe is read only after hopping to the main queue.
private final class GlassSignalBox: @unchecked Sendable {
    weak var probe: QualificationProbe?
    func schedule() { DispatchQueue.main.async { [self] in probe?.glassRequested() } }
}

// Compiled only for the simulator: no device build can execute a command
// from launch arguments or connect to an arbitrary host filesystem socket.
@MainActor
final class QualificationProbe {
    var composerStep = QualificationComposerStep.open
    let composerMarker = QualificationEvidence.composerMarker
    weak var surface: RuneView?
    private let glassBox = GlassSignalBox()
    /// The terminal's glass controls when the runner asked, until the tapped
    /// back button's Sessions page shows its own.
    private var glassBefore: [[String: Any]]?
    private var glassRecorded = false
    private let pairingLink: String?
    private let resuming: Bool
    let connectionEndpoint: String?
    private let session: String
    private let command: String
    private let marker: String
    private let openCodePrompt: String?
    private let openCodeQuestion: String?
    private let openCodeAgent: String?
    /// The relaunch pass: the original and launched agents to reopen, and
    /// the direct journey's prompt whose earlier turn must persist.
    private let openCodeResumeOriginal: String?
    private let openCodeResumeLaunched: String?
    private let openCodeResumePrompt: String?
    private(set) var progress = QualificationProgress()
    private var backgroundFrames: UInt64?
    private var backgroundTerminal: String?
    private var foregroundMarker = ""
    private var foregroundInputSent = false
    private var composerCloseQueued = false
    var keyboardControl: String? = "phone-more"
    var controlProbe: [String: String] = [:]
    private var inputContracts: [String] = []
    private var imported = false
    private var keyID: String?
    private var connectedEndpoint: String?
    /// The last input gate written to `rune-input-gate.json`.
    private var inputGate: Bool?
    var probeSnapshot: NSDictionary?
    private lazy var walk = QualificationReader(
        wake: { [weak self] in self?.surface?.wake() },
        write: { [unowned self] in try write($0, name: $1) })
    private lazy var openCodeJourney: QualificationOpenCode? = {
        guard let prompt = openCodePrompt, let question = openCodeQuestion,
              let agent = openCodeAgent else { return nil }
        return QualificationOpenCode(agent: agent, prompt: prompt, question: question) {
            [unowned self] in try write($0, name: $1)
        }
    }()
    private lazy var openCodeResumeJourney: QualificationOpenCodeResume? = {
        guard let original = openCodeResumeOriginal, let launched = openCodeResumeLaunched,
              let prompt = openCodeResumePrompt else { return nil }
        return QualificationOpenCodeResume(
            original: original, launched: launched,
            echo: QualificationEvidence.openCodeMarker + prompt) {
            [unowned self] in try write($0, name: $1)
        }
    }()

    func testInputContracts() async throws {
        #if targetEnvironment(simulator)
        let directory = try FileManager.default.url(for: .documentDirectory, in: .userDomainMask,
                                                     appropriateFor: nil, create: true)
        let name = (resuming ? "resume-" : "") + "rune-connection-diagnostics.jsonl"
        let captured = directory.appendingPathComponent(name).path.withCString {
            phux_rune_ios_capture_connection_diagnostics($0)
        }
        if !captured { NSLog("Qualification connection diagnostics could not start.") }
        inputContracts = try InputContractTests.run()
        inputContracts += try NativeControlsContractTests.run()
        inputContracts += try HapticsContractTests.run()
        inputContracts += try RuneAccessibilityContractTests.run()
        inputContracts += try await PairingContractTests.run()
        inputContracts += try EarlierAppContractTests.run()
        #endif
    }

    func prepareConnection() async throws -> [String: Any] {
        #if targetEnvironment(simulator)
        if resuming {
            guard let saved = try HostSettings.load() else { throw NativeFailure.message("No saved identity to resume.") }
            try NativeIdentity(configuration: saved).validate(configuration: saved)
            keyID = saved["key_id"] as? String
            connectedEndpoint = saved["endpoint"] as? String
            return saved
        }
        guard let pairingLink else { throw NativeFailure.message("Missing qualification pairing link.") }
        let endpoint = connectionEndpoint, session = session
        let flow = PairingFlow(enroll: { invite, _ in
            var issued = try await NativeIdentity.enroll(configuration: invite.configuration, ticket: invite.ticket)
            if let endpoint { issued["endpoint"] = endpoint }
            issued["session"] = session
            return issued
        })
        var saved: [String: Any]?
        flow.connected = { saved = $0 }
        flow.receive(pairingLink)
        guard case .review = flow.stage else { throw NativeFailure.message("Pairing payload import failed.") }
        flow.confirm() // Same explicit confirmation operation as the native button.
        await flow.qualificationOperation?.value
        guard let saved else { throw NativeFailure.message(flow.message ?? "Pairing did not connect.") }
        imported = true
        keyID = saved["key_id"] as? String
        connectedEndpoint = saved["endpoint"] as? String
        return saved
        #else
        throw NativeFailure.message("Qualification is unavailable on a device.")
        #endif
    }

    init?(arguments: [String]) {
        #if targetEnvironment(simulator)
        guard let parsed = QualificationProbeArguments(arguments) else { return nil }
        self.session = parsed.session
        self.command = parsed.command
        self.marker = parsed.marker
        self.openCodePrompt = parsed.openCode?.prompt
        self.openCodeQuestion = parsed.openCode?.question
        self.openCodeAgent = parsed.openCode?.agent
        self.openCodeResumeOriginal = parsed.openCodeResume?.original
        self.openCodeResumeLaunched = parsed.openCodeResume?.launched
        self.openCodeResumePrompt = parsed.openCodeResume?.prompt
        self.resuming = parsed.resuming
        if parsed.openCodeResume != nil || parsed.resuming {
            pairingLink = nil; connectionEndpoint = nil
            observeGlassSignal()
            return
        }
        guard let filename = parsed.configuration, filename == "qualification-connection.json" else { return nil }
        do {
            let configuration = try readQualificationFixture(filename)
            guard let link = configuration["pairing_link"] as? String else { return nil }
            self.pairingLink = link
            self.connectionEndpoint = configuration["qualification_endpoint"] as? String
        } catch { return nil }
        observeGlassSignal()
        #else
        return nil
        #endif
    }

    private func observeGlassSignal() {
        glassBox.probe = self
        let box = Unmanaged.passRetained(glassBox).toOpaque()
        CFNotificationCenterAddObserver(CFNotificationCenterGetDarwinNotifyCenter(), box, { _, observer, _, _, _ in
            guard let observer else { return }
            Unmanaged<GlassSignalBox>.fromOpaque(observer).takeUnretainedValue().schedule()
        }, glassSignal as CFString, nil, .deliverImmediately)
    }

    /// Note the terminal's glass controls, then tap the real back button.
    /// Only after the terminal report: it must not disturb input evidence.
    fileprivate func glassRequested() {
        guard progress.finished, glassBefore == nil, !glassRecorded, let surface else { return }
        let before = surface.glassEvidence
        guard surface.tapNativeControl("phone-back") == .queued else {
            failure("The native Liquid Glass back button could not be tapped."); return
        }
        glassBefore = before
    }

    /// The Sessions page the glass back button opened, once its own glass
    /// dock shows and the covered top bar's glass is gone. The drawer slides
    /// in from the left, so the bar's trailing controls stay uncovered (and
    /// rightly glass) until it lands; wait for all of them.
    private func recordGlass() throws {
        guard let before = glassBefore, !glassRecorded, let surface else { return }
        let after = surface.glassEvidence
        let ids = Set(after.compactMap { $0["id"] as? String })
        let isTwo = try surface.bridge?.report(marker: marker)["protocol"] as? Int == 2
        let topBar: Set<String> = ["phone-back", isTwo ? "phone-inbox" : "phone-more"]
        // Over protocol 2 a phone makes no sessions yet.
        guard isTwo || ids.contains("phone-session-new"), ids.contains("phone-navigation-close"),
              ids.isDisjoint(with: topBar) else { return }
        try write(["schema": 1, "tapped": "phone-back", "terminal": before, "sessions": after],
                  name: "rune-glass.json")
        glassRecorded = true
    }

    func observe(bridge: NativeBridge, input: RuneInput, surfaceAtScale: Bool, didPresent: Bool) throws {
        let inOpenCode = openCodeResumeJourney != nil || openCodeJourney != nil
        if !inOpenCode { try walk.observe(surface) }
        guard didPresent else { return }
        if inOpenCode {
            observeOpenCodeJourney(input: input)
            return
        }
        try recordResumedFrame(bridge, input: input)
        try recordGlass()
        guard !progress.finished else { return }
        var report = try bridge.report(marker: marker)
        if let message = report["error"] as? String, !message.isEmpty {
            failure(message); return
        }
        if progress.refusedAfterReady(refusals: report["input_refusals"] as? UInt64 ?? 0) {
            failure("input refused after input_ready"); return
        }
        recordProbe(report, input: input)
        injectInput(report, input: input, bridge: bridge)
        guard progress.injected, report["marker_seen"] as? Bool == true else { return }
        // The view of protocol 2 has no composer yet.
        if !resuming, report["protocol"] as? Int != 2 {
            guard try exerciseComposer(input, bridge: bridge, report: report) else { return }
            report["composer_through_native"] = true
        }
        // UIKit can still be resizing the surface as the keyboard arrives.
        // Publish only a presented frame whose drawable matches the view.
        guard surfaceAtScale else { return }
        report["input_through_native"] = true
        report["transport"] = connectedEndpoint?.hasPrefix("wss://") == true ? "paired-wss" : "paired-quic"
        report["onboarding_import"] = imported
        report["onboarding_confirmed"] = imported
        report["resumed_identity"] = resuming
        report["surface_at_scale"] = surfaceAtScale
        report["key_id"] = keyID
        report["input_contracts"] = inputContracts
        report["input_evidence"] = "UIKit insertText entry; not physical OS typing or IME automation"
        try progress.publish {
            try QualificationEvidence.publish(report: report, tree: bridge.tree(), session: session,
                marker: marker, didPresent: didPresent, write: { try self.write($0, name: $1) })
        }
        if progress.finished { recordProbe(report, input: input, afterAction: true) }
    }

    /// One OpenCode journey frame. A thrown guard is terminal: the failure
    /// state must stop the next presented frame from typing or sending again.
    /// The direct and relaunch passes are mutually exclusive and keep their
    /// own receipts; neither falls through into the terminal proof.
    private func observeOpenCodeJourney(input: RuneInput) {
        if let journey = openCodeResumeJourney {
            guard !progress.finished, let surface else { return }
            do { try journey.observe(surface: surface) }
            catch {
                failure(error.localizedDescription)
                try? write(["schema": 1, "error": error.localizedDescription],
                           name: "rune-opencode-resume.json")
            }
            return
        }
        if let journey = openCodeJourney {
            guard !progress.finished, let surface else { return }
            do { try journey.observe(surface: surface, input: input) }
            catch {
                failure(error.localizedDescription)
                try? write(["schema": 1, "error": error.localizedDescription],
                           name: "rune-opencode.json")
            }
        }
    }

    private func recordResumedFrame(_ bridge: NativeBridge, input: RuneInput) throws {
        guard let backgroundFrames, let backgroundTerminal else { return }
        let expected = foregroundInputSent ? foregroundMarker : marker
        let report = try bridge.report(marker: expected)
        guard report["input_refusals"] as? UInt64 == 0 else {
            throw NativeFailure.message("Rune refused terminal input during native foreground qualification.")
        }
        let frames = report["frames"] as? UInt64 ?? 0
        guard frames > backgroundFrames, report["session"] as? String == session,
              report["terminal_id"] as? String == backgroundTerminal,
              report["marker_seen"] as? Bool == true,
              QualificationEvidence.presents(expected, terminal: backgroundTerminal,
                                             tree: try bridge.tree()) else { return }
        if !foregroundInputSent {
            try typeForegroundChallenge(bridge, input: input, report: report)
            return
        }
        try write(["schema": 1, "background_frames": backgroundFrames, "resumed_frames": frames,
                   "marker_seen": true, "foreground_marker": foregroundMarker], name: "rune-lifecycle.json")
        self.backgroundFrames = nil
    }

    private func typeForegroundChallenge(_ bridge: NativeBridge, input: RuneInput, report: [String: Any]) throws {
        // Initial qualification leaves the empty composer open. Dismiss it
        // once through its own control and wait for the raw terminal editor.
        if let composer = report["composer"] as? [String: Any] {
            guard !composerCloseQueued, composer["draft_empty"] as? Bool == true,
                  composer["pending"] as? Bool == false else { return }
            switch tapQualificationControl("phone-compose", input: input, report: report) {
            case .queued: composerCloseQueued = true
            case .unavailable: break
            case .rejected: throw NativeFailure.message("Rune rejected the resumed composer toggle.")
            }
            return
        }
        guard report["input_ready"] as? Bool == true,
              input.context?.kind == "terminal", input.context?.wanted == true, input.isFirstResponder else { return }
        foregroundInputSent = true
        typeCommand(Self.markerCommand(foregroundMarker), input: input, bridge: bridge)
        // Keep the last control dispatch with the already-collected scene
        // receipt too; probe-state files are retained only on failed runs.
        try write(["schema": 1, "foreground_marker": foregroundMarker, "input_through_native": true,
                   "control_dispatch": controlProbe],
                  name: "rune-foreground.json")
    }

    private func injectInput(_ report: [String: Any], input: RuneInput, bridge: NativeBridge) {
        if !progress.injected, report["input_ready"] as? Bool == true,
           report["session"] as? String == session, input.context == nil {
            openKeyboard(input: input, report: report)
            return
        }
        let shown = report["connected"] as? Bool == true &&
              report["session"] as? String == session &&
              (report["frames"] as? UInt64 ?? 0) > 0 &&
              input.context?.kind == "terminal" && input.context?.wanted == true && input.isFirstResponder
        let inputReady = report["input_ready"] as? Bool == true
        if shown && !progress.injected { recordInputGate(inputReady) }
        guard progress.claimInput(shown: shown, inputReady: inputReady,
                                  refusals: report["input_refusals"] as? UInt64 ?? 0) else { return }
        typeCommand(command, input: input, bridge: bridge)
        recordProbe(report, input: input, afterAction: true)
    }

    /// What the driver names if no report arrives: a frame is shown, and
    /// whether the client has said input would reach it. Written on change.
    private func recordInputGate(_ ready: Bool) {
        guard inputGate != ready else { return }
        inputGate = ready
        try? write(["schema": 1, "frame_shown": true, "input_ready": ready], name: "rune-input-gate.json")
    }

    func active(_ active:Bool, bridge:NativeBridge) {
        guard !active else { return }
        finishConnectionDiagnosticsIfRequested()
        foregroundInputSent = false
        composerCloseQueued = false
        if let report = try? bridge.report(marker:marker) {
            backgroundFrames = report["frames"] as? UInt64
            backgroundTerminal = report["terminal_id"] as? String
            foregroundMarker = UUID().uuidString
            if let backgroundFrames {
                do { try write(["schema":1,"background_frames":backgroundFrames,
                                "foreground_marker":foregroundMarker],name:"rune-background.json") }
                catch { failure(error.localizedDescription) }
            }
        }
    }

    private func finishConnectionDiagnosticsIfRequested() {
        #if targetEnvironment(simulator)
        guard let directory = try? FileManager.default.url(for: .documentDirectory, in: .userDomainMask,
                                                            appropriateFor: nil, create: false) else { return }
        let name = (resuming ? "resume-" : "") + "rune-connection-diagnostics.finish"
        guard FileManager.default.fileExists(atPath: directory.appendingPathComponent(name).path) else { return }
        // Lifecycle only, never a frame poll. A failure is recorded separately
        // from the authoritative first qualification report.
        if !phux_rune_ios_finish_connection_diagnostics() {
            NSLog("Qualification connection capture did not finish cleanly.")
        }
        #endif
    }

    func preparationFailure(_ message: String) {
        guard progress.claimFailure() else { return }
        #if targetEnvironment(simulator)
        // The awaited enrollment operation has returned, and open() has never
        // run. Publish the original failure only after seal cleanup returns:
        // report visibility then acknowledges finalization without a surface,
        // invented frame counts, or a second OS-lifecycle path.
        QualificationEvidence.preparationFailure(
            seal: { _ = phux_rune_ios_finish_connection_diagnostics() },
            publish: {
                try? self.write(["schema": 1, "error": message, "preparation_failed": true],
                                name: "rune-qualification.json")
            })
        #endif
    }

    func failure(_ message: String) {
        guard progress.claimFailure() else { return }
        try? write(["schema":1, "error":message], name:"rune-qualification.json")
    }
    func write(_ object: [String: Any], name: String) throws {
        let directory = try FileManager.default.url(for: .documentDirectory, in: .userDomainMask,
                                                    appropriateFor: nil, create: true)
        let bytes = try JSONSerialization.data(withJSONObject: object, options: [.prettyPrinted,.sortedKeys])
        try bytes.write(to: directory.appendingPathComponent(name), options: .atomic)
    }
}
