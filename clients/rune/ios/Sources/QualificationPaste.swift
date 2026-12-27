import UIKit

/// The runner's request to paste into a computer over protocol 2: a Darwin
/// notification, posted inside the simulator after the terminal screenshot.
private let pasteSignal = "sh.phux.rune.qualification.paste"

private final class PasteSignalBox: @unchecked Sendable {
    weak var paste: QualificationPaste?
    func schedule() { DispatchQueue.main.async { [self] in paste?.requested() } }
}

/// Simulator qualification of the key bar's Paste: one line goes to the shell
/// at once; two lines for a program that would run each wait for a yes.
/// The app puts the text on the pasteboard itself, so the system's own "Allow
/// Paste" question is not part of it. Written to `rune-paste.json`.
@MainActor
final class QualificationPaste {
    private enum Step { case idle, line, ran, ready, asked, sent, done }
    private static let question = "Paste 2 lines?"
    private let box = PasteSignalBox()
    private unowned let probe: QualificationProbe
    private var step = Step.idle

    init(probe: QualificationProbe) {
        self.probe = probe
        box.paste = self
        let observer = Unmanaged.passRetained(box).toOpaque()
        CFNotificationCenterAddObserver(CFNotificationCenterGetDarwinNotifyCenter(), observer, { _, observer, _, _, _ in
            guard let observer else { return }
            Unmanaged<PasteSignalBox>.fromOpaque(observer).takeUnretainedValue().schedule()
        }, pasteSignal as CFString, nil, .deliverImmediately)
    }

    /// Only after the terminal report: it must not disturb input evidence.
    fileprivate func requested() {
        guard step == .idle, probe.progress.finished else { return }
        step = .line
        paste("echo '[[PASTE_'ONE']]'")
    }

    /// One frame, drawn anew or not: go on once the terminal shows the last step.
    func observe(input: RuneInput, bridge: NativeBridge) throws {
        guard step != .idle, step != .done else { return }
        let tree = try bridge.tree()
        let terminal = try bridge.report(marker: "")["terminal_id"] as? String ?? ""
        let shows = { QualificationEvidence.presents($0, terminal: terminal, tree: tree) }
        switch step {
        case .line where shows("PASTE_'ONE'"):
            step = .ran
            input.insertText("\n")
        case .ran where shows("PASTE_ONE"):
            step = .ready
            // Reads two lines, and takes them as typed: it knows no paste.
            probe.typeCommand("echo '[[PASTE_'READY']]'; head -n 2 | tr a-z A-Z", input: input, bridge: bridge)
        case .ready where shows("PASTE_READY"):
            step = .asked
            paste("first\n[[paste_two]]\n")
        case .asked where try asks(tree):
            guard !shows("paste_two") else { throw NativeFailure.message("Two lines were pasted before the yes.") }
            step = .sent
            press("confirm-ok")
        case .sent where shows("PASTE_TWO"):
            step = .done
            UIPasteboard.general.items = []
            try probe.write(["schema": 1, "line": "PASTE_ONE", "question": Self.question, "lines": "PASTE_TWO"],
                            name: "rune-paste.json")
        default: break
        }
    }

    private func asks(_ tree: [String: Any]) throws -> Bool {
        let words = try JSONSerialization.data(withJSONObject: tree)
        return String(decoding: words, as: UTF8.self).contains(Self.question)
    }

    private func paste(_ text: String) {
        UIPasteboard.general.string = text
        press("phone-key-Paste")
    }

    private func press(_ key: String) {
        guard let surface = probe.surface, surface.reader.perform(key, "click") else {
            probe.failure("Rune refused a press of \(key)."); return
        }
    }
}
