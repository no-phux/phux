import UIKit

/// The runner's request to exercise the Liquid Glass controls: a Darwin
/// notification, posted inside the simulator after the terminal screenshot.
private let glassSignal = "sh.phux.rune.qualification.glass"

// Darwin notifications arrive on an arbitrary thread; like a wake, the weak
// step is read only after hopping to the main queue.
private final class GlassSignalBox: @unchecked Sendable {
    weak var glass: QualificationGlass?
    func schedule() { DispatchQueue.main.async { [self] in glass?.requested() } }
}

/// Simulator qualification of the Liquid Glass controls: the terminal's own,
/// then those of the Sessions page that a tap on the real back button opens.
/// Written to `rune-glass.json` for `xtask ios qualify` to check.
@MainActor
final class QualificationGlass {
    private let box = GlassSignalBox()
    private unowned let probe: QualificationProbe
    /// The terminal's glass controls when the runner asked, until the tapped
    /// back button's Sessions page shows its own.
    private var before: [[String: Any]]?
    private var recorded = false

    init(probe: QualificationProbe) {
        self.probe = probe
        box.glass = self
        let observer = Unmanaged.passRetained(box).toOpaque()
        CFNotificationCenterAddObserver(CFNotificationCenterGetDarwinNotifyCenter(), observer, { _, observer, _, _, _ in
            guard let observer else { return }
            Unmanaged<GlassSignalBox>.fromOpaque(observer).takeUnretainedValue().schedule()
        }, glassSignal as CFString, nil, .deliverImmediately)
    }

    /// Note the terminal's glass controls, then tap the real back button.
    /// Only after the terminal report: it must not disturb input evidence.
    fileprivate func requested() {
        guard probe.progress.finished, before == nil, !recorded, let surface = probe.surface else { return }
        let shown = surface.glassEvidence
        guard surface.tapNativeControl("phone-back") == .queued else {
            probe.failure("The native Liquid Glass back button could not be tapped."); return
        }
        before = shown
    }

    /// The Sessions page the glass back button opened, once its own glass
    /// dock shows and the covered top bar's glass is gone. The drawer slides
    /// in from the left, so the bar's trailing controls stay uncovered (and
    /// rightly glass) until it lands; wait for all of them.
    func record(isTwo: @autoclosure () throws -> Bool) throws {
        guard let before, !recorded, let surface = probe.surface else { return }
        let after = surface.glassEvidence
        let ids = Set(after.compactMap { $0["id"] as? String })
        let two = try isTwo()
        let topBar: Set<String> = ["phone-back", two ? "phone-inbox" : "phone-more"]
        // Over protocol 2 a phone makes no sessions yet.
        guard two || ids.contains("phone-session-new"), ids.contains("phone-navigation-close"),
              ids.isDisjoint(with: topBar) else { return }
        try probe.write(["schema": 1, "tapped": "phone-back", "terminal": before, "sessions": after],
                        name: "rune-glass.json")
        recorded = true
    }
}
