import Foundation

/// The scripted composer advances only after the real native control queues.
enum QualificationComposerStep: String {
    case open, edit, receipt

    func afterSend(inputReady: Bool, queue: () -> Bool) -> Self {
        guard self == .edit, inputReady else { return self }
        return queue() ? .receipt : .edit
    }
}

/// The shipped probe's one-shot input and terminal outcome, independent of UIKit.
/// A later live connection must not revive a failed qualification.
struct QualificationProgress {
    private(set) var injected = false
    private(set) var finished = false
    private var failed = false
    /// The client's refusal count when input was claimed on `input_ready`.
    private var refusalsAtInput: UInt64?

    mutating func claimInput(when ready: Bool) -> Bool {
        guard ready, !finished, !injected else { return false }
        injected = true
        return true
    }

    /// A drawn frame can precede the shown terminal's attach (PHUX-834):
    /// input is claimed only once the client also reports `input_ready`.
    mutating func claimInput(shown: Bool, inputReady: Bool, refusals: UInt64) -> Bool {
        guard claimInput(when: shown && inputReady) else { return false }
        refusalsAtInput = refusals
        return true
    }

    /// Input claimed on `input_ready` must never be refused; one refusal is
    /// a hard failure, not something to retry.
    func refusedAfterReady(refusals: UInt64) -> Bool {
        guard let refusalsAtInput else { return false }
        return refusals > refusalsAtInput
    }

    mutating func publish(_ write: () throws -> Bool) rethrows {
        guard !finished else { return }
        finished = try write()
    }

    mutating func claimFailure() -> Bool {
        guard !failed else { return false }
        failed = true
        finished = true
        return true
    }
}

/// Qualification's readiness file must describe the frame whose tree was saved.
enum QualificationEvidence {
    static let composerMarker = "RUNE_IOS_COMPOSER_OK"

    /// A pre-consumer failure report also acknowledges that synchronous seal
    /// cleanup returned. It is never rendered-input or lifecycle evidence.
    static func preparationFailure(seal: () -> Void, publish: () -> Void) {
        seal()
        publish()
    }

    static func publish(report: [String: Any], tree: [String: Any], session: String, marker: String,
                        didPresent: Bool, write: ([String: Any], String) throws -> Void) throws -> Bool {
        guard didPresent, report["connected"] as? Bool == true, report["session"] as? String == session,
              report["input_ready"] as? Bool == true, report["input_refusals"] as? UInt64 == 0,
              report["marker_seen"] as? Bool == true,
              let frames = report["frames"] as? UInt64, frames > 0,
              let terminal = report["terminal_id"] as? String, !terminal.isEmpty,
              let words = gridWords(terminal, tree: tree) else { return false }
        guard contains(marker, in: words) else { return false }
        // The live receipt may lead the presented tree. Every composer claim
        // needs its closed output in this same selected-grid snapshot.
        if report["composer_through_native"] as? Bool == true {
            guard contains(composerMarker, in: words),
                  let composer = report["composer"] as? [String: Any],
                  composer["draft_empty"] as? Bool == true,
                  composer["pending"] as? Bool == false else { return false }
        }
        var capturedTree = tree
        capturedTree["qualification"] = [
            "schema": 1, "marker": marker, "frames": frames, "terminal_id": terminal
        ]
        var capturedReport = report
        capturedReport["tree_marker_seen"] = true
        capturedReport["tree_frames"] = frames
        // The Python driver treats report existence as readiness. Each write
        // is atomic; a report can never expose an absent or preceding tree.
        try write(capturedTree, "rune-tree.json")
        try write(capturedReport, "rune-qualification.json")
        return true
    }

    static func presents(_ marker: String, terminal: String, tree: [String: Any]) -> Bool {
        guard let words = gridWords(terminal, tree: tree) else { return false }
        return contains(marker, in: words)
    }

    private static func gridWords(_ terminal: String, tree: [String: Any]) -> String? {
        guard let grid = grid(tree, key: "grid-\(terminal)") else { return nil }
        return (grid["children"] as? [[String: Any]] ?? []).flatMap { labels($0) }.joined()
    }

    private static func grid(_ node: [String: Any], key: String) -> [String: Any]? {
        if node["key"] as? String == key { return node }
        for child in node["children"] as? [[String: Any]] ?? [] {
            if let found = grid(child, key: key) { return found }
        }
        return nil
    }

    private static func labels(_ node: [String: Any]) -> [String] {
        var words: [String] = []
        if node["role"] as? String == "label", let name = node["name"] as? String {
            words.append(name)
        }
        for child in node["children"] as? [[String: Any]] ?? [] {
            words += labels(child)
        }
        return words
    }

    private static func contains(_ marker: String, in words: String) -> Bool {
        guard !marker.isEmpty else { return false }
        // No soft-wrap flag distinguishes rows from styled runs. The command
        // prints a closed witness: even a wrapped RESUMED suffix cannot close
        // the initial phase's witness. A prompt on the next row is harmless.
        return words.replacingOccurrences(of: "\n", with: "").contains("[[" + marker + "]]")
    }
}
