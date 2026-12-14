// The shipped first-send stage writers, compiled with inert values. The
// warning path reads one label; the test supplies it.
import Foundation

final class RuneView {}

final class RuneElement {
    struct Item {
        let label: String?
    }
    var item: Item?
}

enum Step: String {
    case sessions, prompt, send, reply, questionSend, questionAwait, questionPick
    case questionSubmit, stopSend, stopWait, stopSettling, launch, done
}

@MainActor
final class QualificationOpenCode {
    private var frames = 0
    private var firstSend: (frames: Int, time: Int64)?
    private var recordedFirstSendWarning = false
    private var stageEnteredUnixMs: Int64 = 0
    private var diagnostics = OpenCodeStage()
    private var warningLabel: String?
    private var write: ([String: Any], String) throws -> Void = { _, _ in }

    private func element(_ surface: RuneView, _ key: String) -> RuneElement? {
        guard key == "opencode-compose-words", let warningLabel else { return nil }
        let element = RuneElement()
        element.item = RuneElement.Item(label: warningLabel)
        return element
    }
}
