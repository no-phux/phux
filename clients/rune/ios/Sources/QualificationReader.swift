import UIKit

/// The runner's request to walk Rune's drawing as VoiceOver does: a Darwin
/// notification, posted inside the simulator once the glass step left the
/// Sessions page up.
private let readerSignal = "sh.phux.rune.qualification.reader"

private final class ReaderSignalBox: @unchecked Sendable {
    weak var reader: QualificationReader?
    func schedule() { DispatchQueue.main.async { [self] in reader?.requested() } }
}

/// Simulator qualification of `RuneView.accessibilityElements`: the
/// Sessions page's rows, activating one through its element (the call
/// VoiceOver's double tap makes) until the terminal shows, then the Inbox.
/// Written to `rune-reader.json` for `xtask ios qualify` to check.
@MainActor
final class QualificationReader {
    private enum Step { case idle, sessions, terminal, inbox, done }
    /// What a row that opens something is called, over protocol 1 and 2.
    private static let rows = ["phone-session-pane-", "phone-two-block-row-"]
    private let box = ReaderSignalBox()
    private let write: ([String: Any], String) throws -> Void
    /// A page at rest draws no frame by itself.
    private let wake: () -> Void
    private var step = Step.idle
    private var evidence: [String: Any] = ["schema": 1]

    init(wake: @escaping () -> Void, write: @escaping ([String: Any], String) throws -> Void) {
        self.wake = wake
        self.write = write
        box.reader = self
        let observer = Unmanaged.passRetained(box).toOpaque()
        CFNotificationCenterAddObserver(CFNotificationCenterGetDarwinNotifyCenter(), observer, { _, observer, _, _, _ in
            guard let observer else { return }
            Unmanaged<ReaderSignalBox>.fromOpaque(observer).takeUnretainedValue().schedule()
        }, readerSignal as CFString, nil, .deliverImmediately)
    }

    fileprivate func requested() {
        guard step == .idle else { return }
        step = .sessions
        wake()
    }

    /// One frame, drawn anew or not: take the walk's next step once its page shows.
    func observe(_ surface: RuneView?) throws {
        guard let surface, step != .idle, step != .done else { return }
        let reader = surface.reader
        _ = reader.current()
        let reading = reader.reading
        switch step {
        case .sessions: try sessions(reading, reader: reader)
        case .terminal: terminal(reading, surface: surface)
        case .inbox: try inbox(reading)
        case .idle, .done: break
        }
    }

    private func sessions(_ reading: RuneAccessibility.Reading, reader: RuneAccessibility) throws {
        guard reading.screens.contains("phone-navigation-layer-modal") else { return }
        let rows = reader.elements.compactMap { $0 as? RuneElement }
            .filter { row in Self.rows.contains { row.item?.key?.hasPrefix($0) == true } }
        guard let row = rows.first else { return }
        evidence["sessions"] = Self.stops(reading)
        evidence["activated"] = row.item?.key
        guard row.accessibilityActivate() else {
            throw NativeFailure.message("Rune refused a Sessions row's accessibility activation.")
        }
        step = .terminal
    }

    private func terminal(_ reading: RuneAccessibility.Reading, surface: RuneView) {
        guard reading.screens.isEmpty, reading.items.contains(where: { $0.role == "terminal" }) else { return }
        evidence["terminal"] = Self.stops(reading)
        surface.openLink("phux://inbox")
        step = .inbox
    }

    private func inbox(_ reading: RuneAccessibility.Reading) throws {
        guard reading.screens.contains("inbox-scrim") else { return }
        evidence["inbox"] = Self.stops(reading)
        evidence["screens"] = reading.screens
        try write(evidence, "rune-reader.json")
        step = .done
    }

    /// What a reader meets, in order: Rune's stops and UIKit's controls.
    private static func stops(_ reading: RuneAccessibility.Reading) -> [[String: Any]] {
        reading.items.map { item in
            item.native ? ["native": item.key ?? ""] :
                ["key": item.key ?? "", "role": item.role, "label": item.label, "frame": item.frame]
        }
    }
}
