#if targetEnvironment(simulator)
import UIKit

extension HandSurface {
    /// The session comes back after its connection is cut, with the app and the pane kept. While the session is empty
    /// (no pane has the letters, so `phux_native_caret` is false), a line typed once must reach the same pane. The check
    /// does not poll for that window: a hook at the end of `turn()` types the line the first time the caret is false.
    /// The cut is `shutdown` on the socket Blood holds; Blood closes the descriptor itself, so the check never closes it.
    func reopenKeepsTyping(_ probe: QualificationProbe) async throws {
        let word = "REOPEN" + UUID().uuidString.prefix(8)
        let late = "LATE" + UUID().uuidString.prefix(8)
        try await wait("the keyboard before the cut") { self.keyboard.isUp }
        keyboard.qualify("echo \(word); read x")
        try await until("the word typed before the cut") { try await self.wordAboveCaret() } is: { $0 == word }
        keyboard.qualify("")
        try probe.checkpoint("reopen: before the cut")
        guard tookWay >= 0 else { throw NativeFailure.message("No connection to cut: the phone took none.") }
        // The typed word settles first: keys still in flight when the link drops are the app's own warning.
        try await Task.sleep(for: .milliseconds(500))

        var fired = false
        var keyboardAtHook = false
        var writesAtHook: UInt32 = 0
        // Type only after the second connection is taken: before it, the line goes out on the old socket and is dropped on
        // purpose. The read end only: Blood sends before it reads, so a shut write end could be written into.
        let takenBefore = tookCount
        onTurnEnd = { [weak self] in
            guard let self, !fired, self.tookCount > takenBefore else { return }
            var at: [Float] = [0, 0, 0, 0]
            if phux_native_caret(self.handle, &at, at.count) { return }
            fired = true
            keyboardAtHook = self.keyboard.isUp
            writesAtHook = phux_native_writes(self.handle)
            self.keyboard.qualify("echo \(late); read x")
            QualificationRelay.speedUp()
            self.onTurnEnd = nil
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
        // Unchanged connections: Blood did not dial again in time. A higher count: the empty session passed between turns.
        guard fired else {
            throw NativeFailure.message("the empty session was never seen after the cut: connections \(takenBefore) before, \(tookCount) now")
        }
        probe.note("reopen: typed while empty, writes \(writesAtHook), keyboard up \(keyboardAtHook), connections \(tookCount)")
        guard keyboardAtHook else {
            throw NativeFailure.message("The keyboard was down when the empty session was seen.")
        }
        try probe.checkpoint("reopen: typed while empty")
        // While no pane is there the caret's place reads as zeros, so the line is not read until the pane is back.
        var back = false
        for _ in 0..<100 where !back {
            var caret: [Float] = [0, 0, 0, 0]
            back = phux_native_caret(handle, &caret, caret.count)
            if !back { try await Task.sleep(for: .milliseconds(100)) }
        }
        guard back else { throw NativeFailure.message("the pane did not come back after the cut") }
        try await until("the line typed while the session was empty") { try await self.wordAboveCaret() } is: { $0 == late }
        guard keyboard.isUp else { throw NativeFailure.message("The keyboard went away after the line typed while empty.") }
        keyboard.qualify("")
    }
}
#endif
