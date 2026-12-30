#if targetEnvironment(simulator)
import UIKit

extension HandSurface {
    /// The connection is cut and the app dials again. The pane and its tabs are carried over, so the caret never goes
    /// away and nothing waits for an empty session. The first line is typed at the first turn after the new connection
    /// is taken, before the greeting. The second is typed about 100 ms later, while the slow relay still holds the
    /// picture back; then the relay speeds up. The keyboard must stay up throughout.
    /// The cut is `shutdown` on the socket Blood holds; Blood closes the descriptor itself, so the check never closes it.
    func reopenKeepsTyping(_ probe: QualificationProbe) async throws {
        let before = "BEFORE" + UUID().uuidString.prefix(8)
        let first = "FIRST" + UUID().uuidString.prefix(8)
        let second = "SECOND" + UUID().uuidString.prefix(8)
        try await wait("the keyboard before the cut") { self.keyboard.isUp }
        keyboard.qualify("echo \(before)")
        try await until("the line typed before the cut") { try await self.wordAboveCaret() } is: { $0 == before }
        keyboard.qualify("")
        try probe.checkpoint("reopen: before the cut")
        guard tookWay >= 0 else { throw NativeFailure.message("No connection to cut: the phone took none.") }
        // The typed line settles first: keys still in flight when the link drops are the app's own warning.
        try await Task.sleep(for: .milliseconds(500))

        var fired = false
        var keyboardAtHook = false
        var caretAtHook = false
        var writesAtHook: UInt32 = 0
        var noticeAtHook = false
        // Type only after the second connection is taken: before it, the line goes out on the old socket and is dropped on
        // purpose. The read end only: Blood sends before it reads, so a shut write end could be written into.
        let takenBefore = tookCount
        onTurnEnd = { [weak self] in
            guard let self, !fired, self.tookCount > takenBefore else { return }
            fired = true
            var at: [Float] = [0, 0, 0, 0]
            caretAtHook = phux_native_caret(self.handle, &at, at.count)
            keyboardAtHook = self.keyboard.isUp
            writesAtHook = phux_native_writes(self.handle)
            noticeAtHook = self.lostKeysNoticeShown
            self.onTurnEnd = nil
            self.keyboard.qualify("echo \(first)")
            Task { @MainActor [weak self] in
                try? await Task.sleep(for: .milliseconds(100))
                guard let self else { return }
                self.keyboard.qualify("echo \(second)")
                QualificationRelay.speedUp()
            }
        }
        // The next connection, the session's own, goes through the slow relay, so turns fall between its greeting and picture.
        relayNext = true
        defer {
            onTurnEnd = nil
            relayNext = false
        }
        guard shutdown(tookWay, SHUT_RD) == 0 else {
            throw NativeFailure.message("The connection could not be cut: errno \(errno).")
        }
        try probe.checkpoint("reopen: cut")
        for _ in 0..<100 {
            if fired { break }
            try await Task.sleep(for: .milliseconds(100))
        }
        // Unchanged connections: no turn came after the new one was taken.
        guard fired else {
            throw NativeFailure.message("no turn came after the new connection: connections \(takenBefore) before, \(tookCount) now")
        }
        probe.note("reopen: first line at the first turn after the new connection, writes \(writesAtHook), keyboard up \(keyboardAtHook), caret \(caretAtHook), lost-keys notice \(noticeAtHook), connections \(tookCount)")
        guard keyboardAtHook else {
            throw NativeFailure.message("The keyboard was down at the first turn after the new connection.")
        }
        try probe.checkpoint("reopen: typed at the first turn")
        // While no pane is there the caret's place reads as zeros, so the line is not read until the pane is back.
        var back = false
        for _ in 0..<100 where !back {
            var caret: [Float] = [0, 0, 0, 0]
            back = phux_native_caret(handle, &caret, caret.count)
            if !back { try await Task.sleep(for: .milliseconds(100)) }
        }
        guard back else { throw NativeFailure.message("the pane did not come back after the cut") }
        // Only the line above the caret can be read back, so the second line is read here; the first is not.
        try await until("the second line typed while the picture was held back") { try await self.wordAboveCaret() } is: { $0 == second }
        guard keyboard.isUp else { throw NativeFailure.message("The keyboard went away after the lines typed at the reconnect.") }
        keyboard.qualify("")
    }

    /// Whether the app's own warning for keys typed as the link dropped is on screen.
    var lostKeysNoticeShown: Bool {
        reader.elements.contains { $0.accessibilityLabel?.contains("Keys typed as the link dropped") == true }
    }
}
#endif
