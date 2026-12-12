import UIKit

/// The in-app launch pass of the native OpenCode journey: from Sessions, press
/// New once, see the auto-opened new session's live timeline, then return to
/// Sessions, resume the pre-created agent and find its earlier turn, with a
/// real terminal/agent round trip in between.
///
/// The launched agent is identified by the Sessions rows the launch adds, not
/// by a title. The host joins those rows to the server's own topology and
/// agent record, which is where the native id and guardian parent come from.
@MainActor
final class QualificationOpenCodeLaunch {
    struct Evidence {
        let rows: [String]
        let presses: Int
        let statusSeen: Bool
        let frames: Int
    }

    private enum Step: String {
        case launchBack, launchPress, launchTimeline, launchReturn, launchRows
        case resumeOriginal, resumedTimeline, mixedTerminal, mixedTerminalWait
        case mixedBack, mixedRows, mixedTimeline
    }

    private let original: String
    private let echo: String
    private let directTexts: [String]
    private let write: ([String: Any], String) throws -> Void
    private var step = Step.launchBack
    private var started = false
    private var frames = 0
    private var before: Set<String> = []
    private var added: [String] = []
    private var presses = 0
    private var statusSeen = false
    private var scrolls = 0
    private var evidence: Evidence?

    init(original: String, echo: String, directTexts: [String],
         write: @escaping ([String: Any], String) throws -> Void) {
        self.original = original
        self.echo = echo
        self.directTexts = directTexts
        self.write = write
    }

    /// One settled frame. Returns the whole proof exactly once, when the
    /// launched session, the resumed original and the terminal round trip
    /// have all been observed.
    func observe(surface: RuneView) throws -> Evidence? {
        guard evidence == nil else { return evidence }
        frames += 1
        if !started {
            started = true
            record(step)
        }
        switch step {
        case .launchBack: try leaveTimeline(surface)
        case .launchPress: try pressNew(surface)
        case .launchTimeline: try awaitLaunched(surface)
        case .launchReturn: try returnToSessions(surface)
        case .launchRows: try awaitLaunchedRows(surface)
        case .resumeOriginal:
            if try activate(surface, original) {
                enter(.resumedTimeline)
            }
        case .resumedTimeline: try awaitResumed(surface)
        case .mixedTerminal: try openTerminal(surface)
        case .mixedTerminalWait: try awaitTerminal(surface)
        case .mixedBack: try leaveTerminal(surface)
        case .mixedRows: try reopenOriginal(surface)
        case .mixedTimeline: try awaitMixed(surface)
        }
        return evidence
    }

    private func leaveTimeline(_ surface: RuneView) throws {
        if hasRow(surface, original) {
            enter(.launchPress)
            return
        }
        guard try tapBack(surface) else { return }
        enter(.launchPress)
    }

    private func pressNew(_ surface: RuneView) throws {
        let current = Set(QualificationOpenCodeView.rows(surface))
        if before.isEmpty {
            before = current
        }
        guard current.contains(original),
              let status = QualificationOpenCodeView.element(surface, "opencode-launch-status"),
              status.item?.role == "status" else { return }
        statusSeen = true
        guard presses == 0 else { return }
        guard let button = QualificationOpenCodeView.element(surface, "opencode-new-session"),
              button.item?.role == "button",
              button.item?.states.contains("disabled") != true else { return }
        guard button.accessibilityActivate() else {
            throw NativeFailure.message("Rune refused the New OpenCode session button.")
        }
        presses = 1
        enter(.launchTimeline)
    }

    private func awaitLaunched(_ surface: RuneView) throws {
        guard QualificationOpenCodeView.seesLabel(surface, "Live", whole: true),
              QualificationOpenCodeView.seesAction(
                surface, "opencode-open-terminal", "Open terminal"),
              isFresh(surface) else { return }
        enter(.launchReturn)
    }

    private func returnToSessions(_ surface: RuneView) throws {
        guard try tapBack(surface) else { return }
        enter(.launchRows)
    }

    private func awaitLaunchedRows(_ surface: RuneView) throws {
        guard hasRow(surface, original) else { return }
        let after = Set(QualificationOpenCodeView.rows(surface))
        let fresh = after.subtracting(before).sorted()
        if fresh.count > 2 {
            throw NativeFailure.message(
                "The launch added \(fresh.count) Sessions rows, not one agent and its guardian.")
        }
        guard fresh.count == 2 else { return }
        added = fresh
        enter(.resumeOriginal)
    }

    private func awaitResumed(_ surface: RuneView) throws {
        guard QualificationOpenCodeView.seesLabel(surface, "Live", whole: true) else { return }
        if QualificationOpenCodeView.seesLabel(surface, echo, whole: false)
            || QualificationOpenCodeView.treeHasLabel(surface, echo) {
            enter(.mixedTerminal)
            return
        }
        try scrollUp(surface)
    }

    private func openTerminal(_ surface: RuneView) throws {
        guard let button = QualificationOpenCodeView.element(surface, "opencode-open-terminal"),
              button.item?.states.contains("disabled") != true else { return }
        guard button.accessibilityActivate() else {
            throw NativeFailure.message("Rune refused the OpenCode timeline's Open terminal action.")
        }
        enter(.mixedTerminalWait)
    }

    private func awaitTerminal(_ surface: RuneView) throws {
        _ = surface.reader.current()
        let terminal = surface.reader.reading.items.contains { $0.role == "terminal" }
        let action = QualificationOpenCodeView.element(surface, "opencode-open-terminal")
        guard terminal, action == nil else { return }
        enter(.mixedBack)
    }

    private func leaveTerminal(_ surface: RuneView) throws {
        if hasRow(surface, original) {
            enter(.mixedRows)
            return
        }
        guard try tapBack(surface) else { return }
        enter(.mixedRows)
    }

    private func reopenOriginal(_ surface: RuneView) throws {
        guard hasRow(surface, original),
              added.allSatisfy({ hasRow(surface, $0) }) else { return }
        if try activate(surface, original) {
            enter(.mixedTimeline)
        }
    }

    private func awaitMixed(_ surface: RuneView) throws {
        guard QualificationOpenCodeView.seesLabel(surface, "Live", whole: true) else { return }
        evidence = Evidence(rows: added, presses: presses, statusSeen: statusSeen,
                            frames: frames)
    }

    // MARK: Observation

    private func enter(_ next: Step) {
        step = next
        record(next)
    }

    private func record(_ stage: Step) {
        let entered = Int64(Date().timeIntervalSince1970 * 1000)
        try? write(["schema": 1, "stage": stage.rawValue, "frames": frames,
                    "stage_entered_unix_ms": entered], "rune-opencode-stage.json")
    }

    private func activate(_ surface: RuneView, _ id: String) throws -> Bool {
        guard let element = QualificationOpenCodeView.rowElement(surface, id) else { return false }
        guard element.accessibilityActivate() else {
            throw NativeFailure.message("Rune refused the OpenCode Sessions row.")
        }
        return true
    }

    private func hasRow(_ surface: RuneView, _ id: String) -> Bool {
        QualificationOpenCodeView.hasRow(surface, id)
    }

    private func tapBack(_ surface: RuneView) throws -> Bool {
        guard surface.nativeControlAvailability("phone-back") == .ready else { return false }
        guard surface.tapNativeControl("phone-back") == .queued else {
            throw NativeFailure.message("Rune refused the OpenCode screen's back button.")
        }
        return true
    }

    private func scrollUp(_ surface: RuneView) throws {
        guard scrolls < 6 else {
            throw NativeFailure.message("The resumed OpenCode timeline did not show its earlier turn.")
        }
        guard let key = QualificationOpenCodeView.scrollKey(surface) else { return }
        scrolls += 1
        guard surface.reader.perform(key, "scroll-up") else {
            throw NativeFailure.message("Rune refused to scroll the resumed OpenCode timeline.")
        }
    }

    /// A fresh launched session carries none of the direct journey's turns.
    private func isFresh(_ surface: RuneView) -> Bool {
        !directTexts.contains { QualificationOpenCodeView.seesLabel(surface, $0, whole: false) }
    }
}
