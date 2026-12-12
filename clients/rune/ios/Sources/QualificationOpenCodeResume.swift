import UIKit

/// The relaunched app's OpenCode pass: from its saved identity alone, open the
/// exact launched agent's live timeline, then resume the pre-created agent,
/// verify it is the painted pane, and find the earlier turn the direct journey
/// left visibly in it.
@MainActor
final class QualificationOpenCodeResume {
    private enum Step: String {
        case resumeSessions, resumeLaunchedTimeline, resumeBack, resumeOriginalTimeline, resumeDone
    }

    private let original: String
    private let launched: String
    private let echo: String
    private let write: ([String: Any], String) throws -> Void
    private var step = Step.resumeSessions
    private var started = false
    private var frames = 0
    private var backed = false
    private var scrolls = 0
    private var launchedPane: String?
    private var originalPane: String?
    private var turnVisible = false
    private var turnDrawn = false

    init(original: String, launched: String, echo: String,
         write: @escaping ([String: Any], String) throws -> Void) {
        self.original = original
        self.launched = launched
        self.echo = echo
        self.write = write
    }

    func observe(surface: RuneView) throws {
        guard step != .resumeDone else { return }
        frames += 1
        if !started {
            started = true
            record(step)
        }
        switch step {
        case .resumeSessions: try arrive(surface)
        case .resumeLaunchedTimeline: try awaitLaunched(surface)
        case .resumeBack: try awaitRows(surface)
        case .resumeOriginalTimeline: try awaitOriginal(surface)
        case .resumeDone: break
        }
    }

    /// The restored screen may be the last timeline or Sessions already.
    private func arrive(_ surface: RuneView) throws {
        if bothRows(surface) {
            guard try activate(surface, launched) else { return }
            enter(.resumeLaunchedTimeline)
            return
        }
        guard !backed else { return }
        guard surface.nativeControlAvailability("phone-back") == .ready else { return }
        guard surface.tapNativeControl("phone-back") == .queued else {
            throw NativeFailure.message("Rune refused the relaunched screen's back button.")
        }
        backed = true
    }

    private func awaitLaunched(_ surface: RuneView) throws {
        guard !QualificationOpenCodeView.onSessions(surface),
              QualificationOpenCodeView.seesLabel(surface, "Live", whole: true),
              QualificationOpenCodeView.seesAction(
                surface, "opencode-open-terminal", "Open terminal"),
              let pane = QualificationOpenCodeView.pane(
                surface, containing: "opencode-open-terminal"),
              pane == launched else { return }
        launchedPane = pane
        guard surface.nativeControlAvailability("phone-back") == .ready else {
            throw NativeFailure.message("The relaunched OpenCode back button is not ready.")
        }
        guard surface.tapNativeControl("phone-back") == .queued else {
            throw NativeFailure.message("Rune refused the relaunched OpenCode back button.")
        }
        enter(.resumeBack)
    }

    private func awaitRows(_ surface: RuneView) throws {
        guard bothRows(surface),
              try activate(surface, original) else { return }
        enter(.resumeOriginalTimeline)
    }

    private func awaitOriginal(_ surface: RuneView) throws {
        guard !QualificationOpenCodeView.onSessions(surface),
              QualificationOpenCodeView.seesLabel(surface, "Live", whole: true),
              let pane = QualificationOpenCodeView.pane(
                surface, containing: "opencode-open-terminal"),
              pane == original else { return }
        originalPane = pane
        guard QualificationOpenCodeView.seesLabel(surface, echo, whole: true) else {
            turnDrawn = turnDrawn || QualificationOpenCodeView.treeHasLabel(surface, echo)
            try scrollUp(surface)
            return
        }
        turnVisible = true
        guard let launchedPane, let originalPane else { return }
        let receipt: [String: Any] = [
            "schema": 1, "original": original, "launched": launched,
            "original_pane": originalPane, "launched_pane": launchedPane,
            "relaunched_identity": true, "launched_live": true, "original_live": true,
            "original_turn": echo, "original_turn_visible": turnVisible,
            "original_turn_drawn": turnDrawn, "frames": frames,
        ]
        try write(receipt, "rune-opencode-resume.json")
        enter(.resumeDone)
    }

    private func bothRows(_ surface: RuneView) -> Bool {
        QualificationOpenCodeView.hasRow(surface, original)
            && QualificationOpenCodeView.hasRow(surface, launched)
    }

    private func activate(_ surface: RuneView, _ id: String) throws -> Bool {
        guard let element = QualificationOpenCodeView.rowElement(surface, id) else { return false }
        guard element.accessibilityActivate() else {
            throw NativeFailure.message("Rune refused the relaunched Sessions row.")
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

    private func enter(_ next: Step) {
        step = next
        record(next)
    }

    private func record(_ stage: Step) {
        let entered = Int64(Date().timeIntervalSince1970 * 1000)
        try? write(["schema": 1, "stage": stage.rawValue, "frames": frames,
                    "stage_entered_unix_ms": entered], "rune-opencode-stage.json")
    }
}
