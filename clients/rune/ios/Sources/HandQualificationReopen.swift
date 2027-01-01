#if targetEnvironment(simulator)
import UIKit

extension HandSurface {
    /// The connection is cut and the app dials again. The pane and its tabs are carried over, so the caret never goes
    /// away and nothing waits for an empty session. The first line adds 1 to a counter in the shell, and is typed at the
    /// first turn after the new connection is taken, before the greeting. The second adds 2 and echoes the counter with
    /// a word, about 100 ms later, while the slow relay still holds the picture back; then the relay speeds up. The
    /// keyboard must stay up throughout.
    /// The cut is `shutdown` on the socket Blood holds; Blood closes the descriptor itself, so the check never closes it.
    func reopenKeepsTyping(_ probe: QualificationProbe) async throws {
        let before = "BEFORE" + UUID().uuidString.prefix(8)
        let word = "COUNT" + UUID().uuidString.prefix(8)
        let expected = word + "12"
        try await wait("the keyboard before the cut") { self.keyboard.isUp }
        // The shell keeps the count: `a=` starts it empty, the hook adds 1 and then 2, and the word shows the total. Lost
        // first line: 2. Doubled: 112. Wrong order: something else.
        // No prompt: a long one wraps, and then the row above the caret is the prompt's and not the answer.
        keyboard.qualify("PS1=; a=")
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
            self.keyboard.qualify("a=${a}1")
            Task { @MainActor [weak self] in
                try? await Task.sleep(for: .milliseconds(100))
                guard let self else { return }
                self.keyboard.qualify("a=${a}2; echo \(word)$a")
                QualificationRelay.speedUp()
            }
        }
        // The next connection, the session's own, goes through the slow relay, so turns fall between its greeting and picture.
        QualificationRelay.slowDown()
        relaysNew = true
        defer {
            onTurnEnd = nil
            relaysNew = false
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
        // Only the line above the caret can be read back. The count shows once and in order: 12 is both lines, once each.
        var read = ""
        for _ in 0..<10 where read != expected {
            read = try await wordAboveCaret()
        }
        guard read == expected else {
            throw NativeFailure.message("the word above the caret was \(screenLine(read)), not \"\(expected)\": a lost first line reads 2, a doubled one 112, a wrong order something else")
        }
        guard keyboard.isUp else { throw NativeFailure.message("The keyboard went away after the lines typed at the reconnect.") }
        keyboard.qualify("")
    }

    /// That step again and again, with the app left and entered in between. Only a run that looks for a rare failure asks
    /// for it. After a failure it also tries whether leaving and entering the app helps.
    func reopens(_ probe: QualificationProbe) async throws {
        defer { QualificationRelay.dials = 0 }
        for round in 0..<probe.reopens {
            // The one that failed was dialled for 3 seconds.
            QualificationRelay.dials = Double(round % 4) + 0.5
            do { try await reopenKeepsTyping(probe) } catch {
                probe.note("reopen \(round + 1) of \(probe.reopens) dialled for \(QualificationRelay.dials) s failed: \(standing)")
                try? await leaveAndEnter()
                try? await Task.sleep(for: .seconds(5))
                let read = (try? await wordAboveCaret()) ?? "nothing"
                probe.note("after leaving and entering, read \(screenLine(read)): \(standing)")
                throw error
            }
            try await leaveAndEnter()
        }
        if probe.reopens > 0 { probe.note("reopened \(probe.reopens) times: \(standing)") }
    }

    private func leaveAndEnter() async throws {
        NotificationCenter.default.post(name: UIApplication.willResignActiveNotification, object: nil)
        try await Task.sleep(for: .milliseconds(300))
        NotificationCenter.default.post(name: UIApplication.didBecomeActiveNotification, object: nil)
        try await wait("the keyboard after leaving and entering") { self.keyboard.isUp && self.keyboard.input.context != nil }
    }

    /// Whether the app's own warning for keys typed as the link dropped is on screen.
    var lostKeysNoticeShown: Bool {
        reader.elements.contains { $0.accessibilityLabel?.contains("Keys typed as the link dropped") == true }
    }
}
#endif
