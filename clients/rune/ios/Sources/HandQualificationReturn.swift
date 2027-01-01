#if targetEnvironment(simulator)
import UIKit

extension HandSurface {
    /// The app comes back to a connection that may have gone quiet. A ping goes out at once, and what is typed waits
    /// for the answer; with no answer within two seconds, the app dials again and types into the same pane. The relay
    /// holds the current connection silent: nothing passes and nothing closes, so the app can only learn of it from
    /// silence. The counter of the reopening step carries on: the expected word is the echo of the shell's count.
    /// A connection the app dials after the silence is an ordinary one; the silenced connection stays the relay's latest.
    func checkOnReturn(_ probe: QualificationProbe) async throws {
        try await wait("the pane to take letters") { phux_native_writes(self.handle) == 1 }
        try await wait("the keyboard before the check") { self.keyboard.isUp }
        // An empty prompt first: its wrapped rows would sit above the caret where the step reads its answers.
        keyboard.qualify("PS1=")
        // The pane rests first: letters typed just before the silence are not vouched for yet, and count as lost.
        try await Task.sleep(for: .seconds(3))
        try await wait("the pane at rest") { self.link?.isPaused == true && !self.owesFrame }
        try await Task.sleep(for: .seconds(2))
        var count = "12"
        count = try await returnCase(probe, silenced: true, prior: count, digit: "3")
        count = try await returnCase(probe, silenced: false, prior: count, digit: "4")
        probe.note("return: both cases passed, counter \(count)")
    }

    /// One case: optionally silence the current connection, resign and become active as the app does, type one whole
    /// line once the keyboard has its document back, and expect it once in the pane. The silence is released right after
    /// that line is read, and a second line then shows the count did not move. A silent case gives one more connection;
    /// a plain one gives the same number.
    private func returnCase(_ probe: QualificationProbe, silenced: Bool, prior: String, digit: String) async throws -> String {
        let word = "RETURN" + UUID().uuidString.prefix(8)
        let expected = word + prior + digit
        let taken = tookCount
        if silenced, !QualificationRelay.silenceLatest() {
            throw NativeFailure.message("No relayed connection to hold silent: the reopening step must come before this one")
        }
        // Released in every case that fails before the line is read: a held connection must not pass anything then.
        defer { QualificationRelay.unsilenceLatest() }
        NotificationCenter.default.post(name: UIApplication.willResignActiveNotification, object: nil)
        try await Task.sleep(for: .milliseconds(300))
        let became = ContinuousClock.now
        NotificationCenter.default.post(name: UIApplication.didBecomeActiveNotification, object: nil)
        // rests() suspends the keyboard's input, so the document is the thing to wait for, not the pane's letters.
        try await wait("the keyboard's document back after becoming active", seconds: 2) {
            self.keyboard.isUp && self.keyboard.input.context != nil
        }
        let typedMs = Int(became.duration(to: .now) / .milliseconds(1))
        keyboard.qualify("a=${a}\(digit); echo \(word)$a")
        // A line is read with a finger, and the pane is away while the app takes its next connection.
        if silenced {
            var at: [Float] = [0, 0, 0, 0]
            try await wait("the pane on the next connection") { self.tookCount > taken && phux_native_caret(self.handle, &at, at.count) }
        }
        let line = try await until("the line typed after the return, once") { try await self.wordAboveCaret() } is: { $0 == expected }
        if silenced { QualificationRelay.unsilenceLatest() }
        let connections = tookCount - taken
        probe.note("return: silenced \(silenced), typed \(typedMs) ms after becoming active, line \(screenLine(line)), connections \(taken) before, \(tookCount) now")
        guard keyboard.isUp else { throw NativeFailure.message("The keyboard went away after the return.") }
        let wanted = silenced ? 1 : 0
        guard connections == wanted else {
            throw NativeFailure.message("The return gave \(connections) new connection(s), wanted \(wanted) with silenced \(silenced)")
        }
        // The count must not move after a second line of its own: nothing the old connection kept back may add.
        try await Task.sleep(for: .seconds(1))
        let second = "SECOND" + UUID().uuidString.prefix(8)
        keyboard.qualify("echo \(second)$a")
        let after = try await until("the second line after the return") { try await self.wordAboveCaret() } is: { $0 == second + prior + digit }
        guard tookCount - taken == connections else {
            throw NativeFailure.message("A connection came after the return's line: \(tookCount - taken) new, wanted \(connections); the read was \(screenLine(after))")
        }
        keyboard.qualify("")
        return prior + digit
    }
}
#endif
