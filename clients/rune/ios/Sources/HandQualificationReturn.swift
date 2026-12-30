#if targetEnvironment(simulator)
import UIKit

extension HandSurface {
    /// The app comes back to a connection that may have gone quiet. A ping goes out at once, and what is typed waits
    /// for the answer; with no answer within two seconds, the app dials again and types into the same pane. The relay
    /// holds the current connection silent: nothing passes and nothing closes, so the app can only learn of it from
    /// silence. The counter of the reopening step carries on: the expected word is the echo of the shell's count.
    /// Connections made after the silence go through the relay as the others do.
    func checkOnReturn(_ probe: QualificationProbe) async throws {
        try await wait("the pane to take letters") { phux_native_writes(self.handle) == 1 }
        try await wait("the keyboard before the check") { self.keyboard.isUp }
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
    /// line, and expect it once in the pane. A silent case gives one more connection; a plain one gives the same number.
    private func returnCase(_ probe: QualificationProbe, silenced: Bool, prior: String, digit: String) async throws -> String {
        let word = "RETURN" + UUID().uuidString.prefix(8)
        let expected = word + prior + digit
        let taken = tookCount
        relayNext = true
        if silenced { QualificationRelay.silenceLatest() }
        // Released only after the line is read, or the case fails: a held connection must not pass anything before that.
        defer {
            QualificationRelay.unsilenceLatest()
            relayNext = false
        }
        NotificationCenter.default.post(name: UIApplication.willResignActiveNotification, object: nil)
        try await Task.sleep(for: .milliseconds(300))
        NotificationCenter.default.post(name: UIApplication.didBecomeActiveNotification, object: nil)
        keyboard.qualify("a=${a}\(digit); echo \(word)$a")
        let line = try await until("the line typed after the return, once") { try await self.wordAboveCaret() } is: { $0 == expected }
        let connections = tookCount - taken
        probe.note("return: silenced \(silenced), line \(screenLine(line)), connections \(taken) before, \(tookCount) now")
        guard keyboard.isUp else { throw NativeFailure.message("The keyboard went away after the return.") }
        let wanted = silenced ? 1 : 0
        guard connections == wanted else {
            throw NativeFailure.message("The return gave \(connections) new connection(s), wanted \(wanted) with silenced \(silenced)")
        }
        // Nothing the held connection kept back may add to the pane after the line.
        try await Task.sleep(for: .seconds(1))
        guard tookCount - taken == wanted else {
            throw NativeFailure.message("A connection came after the return's line: \(tookCount - taken) new, wanted \(wanted)")
        }
        keyboard.qualify("")
        return prior + digit
    }
}
#endif
