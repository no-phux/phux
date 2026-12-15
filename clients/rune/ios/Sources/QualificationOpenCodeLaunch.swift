import UIKit

/// The in-app launch pass of the native OpenCode journey: from Sessions, press
/// New once, see the auto-opened new session's live timeline, then return to
/// Sessions, resume the pre-created agent and find its earlier turn, with a
/// real terminal/agent round trip in between.
///
/// The launched agent is the exact pane card the app auto-opened, not a row
/// or a title. The host joins that id to the server's own topology and agent
/// record, which is where the native id and guardian parent come from.
///
/// A settled painted frame stops production drawing. Every branch below
/// either performs a real action (which wakes the surface) or returns as
/// waiting; a satisfied wait immediately performs the next action.
@MainActor
final class QualificationOpenCodeLaunch {
    struct Evidence {
        let rows: [String]
        let autoOpened: String
        let resumedPane: String
        let terminalPane: String
        let turnVisible: Bool
        let turnDrawn: Bool
        let presses: Int
        let statusSeen: Bool
        let frames: Int
    }

    private enum Step: String {
        case launchBack, launchPress, launchTimeline, launchRows
        case resumedTimeline, mixedTerminal, mixedRows, mixedTimeline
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
    private var autoOpened: String?
    private var resumedPane: String?
    private var terminalPane: String?
    private var presses = 0
    private var statusSeen = false
    private var turnVisible = false
    private var turnDrawn = false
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
    /// exact auto-opened pane, the resumed original, its visible earlier
    /// turn and the terminal round trip have all been observed.
    func observe(surface: RuneView) throws -> Evidence? {
        guard evidence == nil else { return evidence }
        frames += 1
        if !started {
            started = true
            record(step)
        }
        switch step {
        case .launchBack, .launchPress: try advanceToPress(surface)
        case .launchTimeline: try advanceLaunched(surface)
        case .launchRows: try advanceRows(surface)
        case .resumedTimeline: try advanceResumed(surface)
        case .mixedTerminal: try advanceTerminal(surface)
        case .mixedRows, .mixedTimeline: try advanceMixedReturn(surface)
        }
        return evidence
    }

    // MARK: Launch

    private func advanceToPress(_ surface: RuneView) throws {
        if step == .launchBack {
            guard !hasRow(surface, original) else {
                step = .launchPress
                record(step)
                try pressNew(surface)
                return
            }
            guard try tapBack(surface) else { return }
            enter(.launchPress)
            return
        }
        try pressNew(surface)
    }

    private func pressNew(_ surface: RuneView) throws {
        noteStatus(surface)
        let current = Set(QualificationOpenCodeView.rows(surface))
        guard current.contains(original), presses == 0 else { return }
        let key = "opencode-new-session"
        let pressed: Bool
        switch surface.nativeControlAvailability(key) {
        case .ready:
            guard let button = surface.controls?.buttons[key] as? UIButton,
                  button.accessibilityLabel == "New OpenCode session",
                  button.bounds.height >= 44 else { return }
            pressed = surface.tapNativeControl(key) == .queued
        case .missing:
            guard let button = QualificationOpenCodeView.element(surface, key),
                  button.item?.role == "button",
                  button.item?.states.contains("disabled") != true else { return }
            pressed = button.accessibilityActivate()
        case .disabled, .noWindow:
            return
        }
        guard pressed else {
            throw NativeFailure.message("Rune refused the New OpenCode session button.")
        }
        before = current
        presses = 1
        enter(.launchTimeline)
    }

    private func advanceLaunched(_ surface: RuneView) throws {
        noteStatus(surface)
        guard QualificationOpenCodeView.seesLabel(surface, "Live", whole: true),
              let pane = QualificationOpenCodeView.timelinePane(surface),
              pane != original,
              isFresh(surface) else { return }
        autoOpened = pane
        guard try tapBack(surface) else { return }
        enter(.launchRows)
    }

    private func advanceRows(_ surface: RuneView) throws {
        guard hasRow(surface, original) else { return }
        let after = Set(QualificationOpenCodeView.rows(surface))
        let fresh = after.subtracting(before).sorted()
        if fresh.count > 2 {
            throw NativeFailure.message(
                "The launch added \(fresh.count) Sessions rows, not one agent and its guardian.")
        }
        guard fresh.count == 2 else { return }
        added = fresh
        try resumeOriginal(surface)
    }

    // MARK: Original

    private func resumeOriginal(_ surface: RuneView) throws {
        guard try activate(surface, original) else {
            throw NativeFailure.message("The original OpenCode Sessions row is not actionable.")
        }
        enter(.resumedTimeline)
    }

    private func advanceResumed(_ surface: RuneView) throws {
        guard QualificationOpenCodeView.seesLabel(surface, "Live", whole: true),
              QualificationOpenCodeView.seesAction(
                surface, "opencode-open-terminal", "Back to terminal"),
              let pane = QualificationOpenCodeView.timelinePane(surface),
              pane == original else { return }
        resumedPane = pane
        if QualificationOpenCodeView.seesLabel(surface, echo, whole: true) {
            turnVisible = true
            try openTerminal(surface)
            return
        }
        turnDrawn = turnDrawn || QualificationOpenCodeView.treeHasLabel(surface, echo)
        try scrollUp(surface)
    }

    private func openTerminal(_ surface: RuneView) throws {
        guard let button = QualificationOpenCodeView.element(surface, "opencode-open-terminal"),
              button.item?.states.contains("disabled") != true else { return }
        guard button.accessibilityActivate() else {
            throw NativeFailure.message("Rune refused the OpenCode timeline's Back to terminal action.")
        }
        enter(.mixedTerminal)
    }

    // MARK: Mixed return

    private func advanceTerminal(_ surface: RuneView) throws {
        guard let pane = QualificationOpenCodeView.terminalPane(surface) else { return }
        terminalPane = pane
        guard try tapBack(surface) else { return }
        enter(.mixedRows)
    }

    private func advanceMixedReturn(_ surface: RuneView) throws {
        switch step {
        case .mixedRows:
            guard hasRow(surface, original),
                  added.allSatisfy({ hasRow(surface, $0) }) else { return }
            guard try activate(surface, original) else {
                throw NativeFailure.message("The original OpenCode Sessions row is not actionable.")
            }
            enter(.mixedTimeline)
        case .mixedTimeline:
            guard QualificationOpenCodeView.seesLabel(surface, "Live", whole: true),
                  let pane = QualificationOpenCodeView.timelinePane(surface),
                  pane == original else { return }
            finish()
        default:
            return
        }
    }

    private func finish() {
        guard let autoOpened, let resumedPane, let terminalPane else { return }
        evidence = Evidence(
            rows: added,
            autoOpened: autoOpened,
            resumedPane: resumedPane,
            terminalPane: terminalPane,
            turnVisible: turnVisible,
            turnDrawn: turnDrawn,
            presses: presses,
            statusSeen: statusSeen,
            frames: frames
        )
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

    private func noteStatus(_ surface: RuneView) {
        if let status = QualificationOpenCodeView.element(surface, "opencode-launch-status"),
           status.item?.role == "status" {
            statusSeen = true
        }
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

    /// An extra negative: none of the direct journey's turns are visible on
    /// the auto-opened pane. The exact pane identity is the proof.
    private func isFresh(_ surface: RuneView) -> Bool {
        !directTexts.contains { QualificationOpenCodeView.seesLabel(surface, $0, whole: false) }
    }
}
