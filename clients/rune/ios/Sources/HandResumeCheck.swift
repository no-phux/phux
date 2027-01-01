#if targetEnvironment(simulator)
import UIKit

/// Leaving the app and coming back, as the check on a simulator does it.
extension HandSurface {
    /// The app loses focus and gets it back with the keyboard up: a letter typed after that must still reach the pane.
    /// Each step has its own checkpoint, so a failed run names the step that broke.
    func resumeKeepsTyping(_ probe: QualificationProbe, pause: Int) async throws {
        let word = "RESUMED" + UUID().uuidString.prefix(8)
        try probe.checkpoint("resume: before resign")
        let writes = keyboard.input.documentWrites
        NotificationCenter.default.post(name: UIApplication.willResignActiveNotification, object: nil)
        try await Task.sleep(for: .milliseconds(300))
        guard keyboard.input.context == nil else {
            throw NativeFailure.message("The app resigned active and kept the keyboard's document")
        }
        try probe.checkpoint("resume: document gone")
        let taken = tookCount
        if pause == 200, !QualificationRelay.silenceLatest() { throw NativeFailure.message("Nothing to silence") }
        NotificationCenter.default.post(name: UIApplication.didBecomeActiveNotification, object: nil)
        try await wait("the keyboard's document back after resume") { self.keyboard.input.context != nil }
        // The keyboard is really up here, and UIKit, given the document again, can hold the main thread.
        guard keyboard.input.documentWrites == writes else {
            throw NativeFailure.message("The resume gave the keyboard its document again: \(keyboard.input.documentWrites - writes) times")
        }
        try probe.checkpoint("resume: document back")
        try await wait("the pane to make room again after resume") { self.keyboardRoom > self.safeAreaInsets.bottom + 1 }
        try probe.checkpoint("resume: room back")
        try await Task.sleep(for: .milliseconds(pause))
        // Nobody can type while the keyboard is away. Each of the three was there once, and UIKit can take one back.
        try await wait("the keyboard to type with after resume: up, with its document, in a room of its own") {
            self.keyboard.isUp && self.keyboard.input.context != nil && self.keyboardRoom > self.safeAreaInsets.bottom + 1
        }
        // The shell waits one column into a line, since a prompt may be longer than the word above it. On a full screen
        // the line scrolls, and a caret at its start would be where it was before.
        let (before, place, typed) = (sizeFacts(), caretPlace(), ContinuousClock.now)
        keyboard.qualify("echo \(word); printf ' '; read x")
        let history = await sizeHistory(from: before)
        try probe.checkpoint("resume: typed after \(pause) ms: \(history)")
        if tookCount > taken { try await answerAfterRedial(probe, from: place, typed: typed) }
        if pause == 200, tookCount == taken { throw NativeFailure.message("The silence gave no redial") }
        // Read only below, a line that comes late would pass.
        guard caretPlace() != place else { throw NativeFailure.message("No answer to the line typed after resume") }
        // Nobody else shows this pane, so there is nobody to take its size from.
        guard !history.contains("taken true") else { throw NativeFailure.message("The size was taken without need") }
        try await until("the word typed after resume") { try await self.wordAboveCaret() } is: { $0 == word }
        keyboard.qualify("")
        try await settledCaret("after the word typed after resume")
    }

    /// A server that says nothing for two seconds after a return is given up, and the app dials again. What was typed
    /// waits for the new connection, so its answer may take longer than it does over the old one.
    private func answerAfterRedial(_ probe: QualificationProbe, from place: CGPoint, typed: ContinuousClock.Instant) async throws {
        try await wait("the answer to the line typed after resume, over a new connection", seconds: 15) {
            // Without a pane the caret's place reads as zeros.
            var at: [Float] = [0, 0, 0, 0]
            return phux_native_caret(self.handle, &at, at.count) && self.caretPlace() != place
        }
        probe.note("resume: the app dialled again, and the answer was there \(Int(typed.duration(to: .now) / .milliseconds(1))) ms after the line was typed")
    }

    /// Each change of the sizes, of what was sent and of the caret in the two seconds after a line was typed. Events
    /// that went out and a caret that stays tell a line that the program did not answer from one that never left.
    private func sizeHistory(from before: String) async -> String {
        let start = Date()
        var last = before
        var all = ["before \(before)"]
        while Date().timeIntervalSince(start) < 2 {
            let now = sizeFacts()
            if now != last, all.count < 40 { all.append("+\(Int(Date().timeIntervalSince(start) * 1000)) \(now)") }
            last = now
            try? await Task.sleep(for: .milliseconds(20))
        }
        return all.joined(separator: "; ")
    }

    private func caretPlace() -> CGPoint {
        var at: [Float] = [0, 0, 0, 0]
        _ = phux_native_caret(handle, &at, at.count)
        return CGPoint(x: CGFloat(at[0]), y: CGFloat(at[1]))
    }

    private func sizeFacts() -> String {
        var bytes = [UInt8](repeating: 0, count: 256)
        let count = phux_native_sizes(handle, &bytes, bytes.count)
        let at = caretPlace()
        return "\(String(decoding: bytes.prefix(Int(count)), as: UTF8.self)) caret \(Int(at.x)),\(Int(at.y)) writes \(phux_native_writes(handle))"
    }
}
#endif
