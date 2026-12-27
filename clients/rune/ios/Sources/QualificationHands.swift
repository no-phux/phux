import UIKit

/// The runner's request to do what people do most over protocol 2: a Darwin
/// notification, posted inside the simulator after the paste step.
private let handsSignal = "sh.phux.rune.qualification.hands"

private final class HandsSignalBox: @unchecked Sendable {
    weak var hands: QualificationHands?
    func schedule() { DispatchQueue.main.async { [self] in hands?.requested() } }
}

/// One finger, through the call that a real one takes: a point a frame.
private struct Finger {
    let path: [CGPoint]
    /// How long it rests where it landed.
    let rest: Double
    private var next = 0
    private var landed = 0.0

    init(path: [CGPoint], rest: Double = 0) {
        self.path = path
        self.rest = rest
    }

    static func across(from: CGPoint, to: CGPoint, rest: Double = 0) -> Finger {
        let steps = 12
        return Finger(path: (0...steps).map { step in
            let part = CGFloat(step) / CGFloat(steps)
            return CGPoint(x: from.x + (to.x - from.x) * part, y: from.y + (to.y - from.y) * part)
        }, rest: rest)
    }

    /// False once it has lifted.
    @MainActor
    mutating func moves(on bridge: NativeBridge) -> Bool {
        let now = ProcessInfo.processInfo.systemUptime
        if next == 0 { landed = now }
        if next == 1, now - landed < rest { return true }
        let isOver = next == path.count
        let phase: UInt32 = isOver ? 2 : (next == 0 ? 0 : 1)
        bridge.touch(.max, phase: phase, point: path[min(next, path.count - 1)], seconds: now)
        next += 1
        return !isOver
    }
}

/// Simulator qualification of what people do most: make a tab, swipe back to
/// the one before it, hold a finger still to choose words, which are copied,
/// (`rune-hands.json`), and say yes in the Inbox (`rune-answer.json`).
@MainActor
final class QualificationHands {
    private enum Step: String { case idle, fill, filled, sessions, tab, back, copied, inbox, done }
    private static let word = "HANDS"
    private let box = HandsSignalBox()
    private unowned let probe: QualificationProbe
    private var step = Step.idle {
        didSet {
            since = ProcessInfo.processInfo.systemUptime
            walked.append(["step": step.rawValue, "at": since, "tries": tries, "saw": saw])
            try? probe.write(["schema": 1, "walked": walked], name: "rune-hands-step.json")
        }
    }
    /// Each step so far with what was seen then, for a run that stops.
    private var walked: [[String: Any]] = []
    private var saw: [String: Any] = [:]
    /// Whether the app ever said that it copied.
    private var said = false
    /// When this step began, and how often a finger went down.
    private var since = 0.0
    private var tries = 0
    private var finger: Finger?
    private var frame: [Double] = []

    init(probe: QualificationProbe) {
        self.probe = probe
        box.hands = self
        let observer = Unmanaged.passRetained(box).toOpaque()
        CFNotificationCenterAddObserver(CFNotificationCenterGetDarwinNotifyCenter(), observer, { _, observer, _, _, _ in
            guard let observer else { return }
            Unmanaged<HandsSignalBox>.fromOpaque(observer).takeUnretainedValue().schedule()
        }, handsSignal as CFString, nil, .deliverImmediately)
    }

    /// Only after the terminal report: it must not disturb input evidence.
    fileprivate func requested() {
        guard step == .idle, probe.progress.finished else { return }
        step = .fill
        probe.surface?.wake()
    }

    /// One frame, drawn anew or not: the next step once the last one shows.
    func observe(input: RuneInput, bridge: NativeBridge) throws {
        guard step != .idle, step != .done, let surface = probe.surface else { return }
        // A page at rest draws no frame by itself.
        surface.wake()
        if finger != nil {
            if finger?.moves(on: bridge) == false { finger = nil }
            return
        }
        let terminal = try bridge.report(marker: "")["terminal_id"] as? String ?? ""
        // Known by its words: a terminal gets a new number each time it is opened.
        let isFirst = QualificationEvidence.presents(Self.word, terminal: terminal, tree: try bridge.tree())
        _ = surface.reader.current()
        let reading = surface.reader.reading
        said = said || reading.items.contains { $0.label.contains("Copied") }
        saw = ["terminal": terminal, "first": isFirst, "screens": reading.screens, "keyboard": input.isFirstResponder,
               "room": reading.items.first { $0.role == "terminal" }?.frame ?? [],
               "said": said,
               "copied": UIPasteboard.general.hasStrings]
        switch step {
        case .fill where input.context?.kind == "terminal":
            step = .filled
            // In small letters, so that only what it prints is the word. The
            // brackets are what the evidence knows a printed word by.
            probe.typeCommand("yes '[[hands]]' | head -n 80 | tr a-z A-Z", input: input, bridge: bridge)
        case .filled where isFirst:
            guard surface.tapNativeControl("phone-back") == .queued else { return }
            step = .sessions
        case .sessions where press("phone-two-add-", in: reading) != nil:
            step = .tab
        case .tab where !terminal.isEmpty && !isFirst:
            guard let room = roomAtRest(reading) else { return }
            tries += 1
            step = .back
            finger = .across(from: CGPoint(x: room.minX + 80, y: room.midY), to: CGPoint(x: room.maxX - 40, y: room.midY))
        case .back where isFirst:
            guard let room = roomAtRest(reading) else { return }
            tries += 1
            step = .copied
            UIPasteboard.general.items = []
            let y = room.minY + room.height * 0.3
            finger = .across(from: CGPoint(x: room.minX + 12, y: y), to: CGPoint(x: room.midX, y: y), rest: 0.8)
        case .copied where UIPasteboard.general.string?.contains(Self.word) == true:
            step = .inbox
            try probe.write(["schema": 1, "tab": "made", "swipe": "went back", "copied": Self.word, "fingers": tries], name: "rune-hands.json")
            surface.openLink("phux://inbox")
        // A page that still slides takes no finger, as a person sees too.
        case .back where isLate: step = .tab
        case .tab where isFirst && tries > 0: step = .back
        case .copied where isLate: step = .back
        case .inbox:
            guard let pressed = press("decide-Approve-", in: reading) else { return }
            step = .done
            try probe.write(["schema": 1, "pressed": pressed], name: "rune-answer.json")
        default: break
        }
    }

    /// The finger has lifted long ago, and nothing came of it.
    private var isLate: Bool { ProcessInfo.processInfo.systemUptime - since > 4 }

    /// Where the terminal is, once nothing covers it and it stands still.
    private func roomAtRest(_ reading: RuneAccessibility.Reading) -> CGRect? {
        let shown = reading.items.first { $0.role == "terminal" }?.frame ?? []
        defer { frame = shown }
        guard reading.screens.isEmpty, shown.count == 4, shown == frame else { return nil }
        return CGRect(x: shown[0], y: shown[1], width: shown[2], height: shown[3])
    }

    /// Press the first control whose key begins so. Nil while none takes it.
    private func press(_ prefix: String, in reading: RuneAccessibility.Reading) -> String? {
        let key = reading.items.compactMap(\.key).first { $0.hasPrefix(prefix) }
        guard let key, probe.surface?.reader.perform(key, "click") == true else { return nil }
        return key
    }
}
