#if targetEnvironment(simulator)
import UIKit

/// The stand-in claude steps and the taps in a pane in Claude's modes. Split from HandQualification.swift to stay under the
/// file-size guard.
extension HandSurface {
    /// A pane in Claude's modes: mouse reporting, the alternate screen, bracketed paste and focus reporting. The agent
    /// is not set: phux 2.0 reports blocked only from a program it has seen as an agent, and typing ends it. Every tap
    /// is checked on its own: plain, a second plain one after a put-away, drift at once, drift after a pause, and after
    /// leaving the pane and opening it again. Each checkpoint names the tap-path flags before the wait it precedes.
    func claudePane(_ probe: QualificationProbe, session: () -> HandReader.Element?) async throws {
        let center = CGPoint(x: bounds.midX, y: bounds.midY)
        let drift = [center, CGPoint(x: center.x + 4, y: center.y + 4), center]
        let watch = KeyboardWatch(shown: keyboard.isUp)
        let marker = "C" + UUID().uuidString.prefix(8)
        try probe.checkpoint("claude pane start")
        try await readyShell(marker: marker)
        keyboard.qualify("printf '\\033[?1049h\\033[?1000h\\033[?1006h\\033[?2004h\\033[?1004h'; stty -echo; read -r ignored; stty echo; printf '\\033[?1049l\\033[?1000l\\033[?1006l\\033[?2004l\\033[?1004l'")
        try await expect("a pane that takes letters in Claude's modes", watch) { phux_native_writes(self.handle) == 1 }
        try probe.checkpoint(flags("modes set"))
        try await putAway("first put-away", watch)
        try probe.checkpoint(flags("first tap, plain"))
        await touch([center])
        try await expectTapped("the keyboard after a first plain tap", watch, probe)
        try await putAway("second put-away", watch)
        try probe.checkpoint(flags("second tap, plain"))
        await touch([center])
        try await expectTapped("the keyboard after a second plain tap", watch, probe)
        try await putAway("third put-away", watch)
        try probe.checkpoint(flags("drift, at once"))
        await touch(drift)
        try await expectTapped("the keyboard after drift at once", watch, probe)
        try await putAway("fourth put-away", watch)
        try await Task.sleep(for: .seconds(1))
        try probe.checkpoint(flags("drift, after a pause"))
        await touch(drift)
        try await expectTapped("the keyboard after drift after a pause", watch, probe)
        run("back")
        try await expect("the list after leaving the pane", watch) { session() != nil }
        try await expect("the session opened again", watch) { session()?.accessibilityActivate() == true }
        try await expect("a pane that takes letters after reopening", watch) { phux_native_writes(self.handle) == 1 }
        try probe.checkpoint(flags("reopened, before tap"))
        await touch([center])
        try await expectTapped("the keyboard after reopening", watch, probe)
        try probe.checkpoint(flags("reopened, after tap"))
        // The same order as the failed round, repeated: a drift as the first tap after a put-away.
        for round in 1...3 {
            try await putAway("repeat \(round) put-away", watch)
            try probe.checkpoint(flags("repeat \(round), drift first"))
            await touch(drift)
            try await expectTapped("the keyboard after repeat \(round)", watch, probe)
        }
        try await quickTaps(probe, typed: false)
        // Ends the read: the modes go off after it, and the taps' reports never reach bash.
        keyboard.qualify("")
    }

    /// A program named claude (a link to sh) reports itself blocked to phux, as a Claude hook does, then shows a
    /// permission dialog: a rule line, the question, a numbered option. That is the shape the claude rule reads as
    /// blocked (crates/phux-agent-rules/rules/claude.toml, prompt-permission-dialog), so the state holds on the screen
    /// alone (docs/program-sequences.md, Precedence, point 5). The step checks the program saw blocked before the
    /// phone taps the pane, and the answer typed on the phone must reach the program.
    func claudeQuestion(_ probe: QualificationProbe) async throws {
        let center = CGPoint(x: bounds.midX, y: bounds.midY)
        let watch = KeyboardWatch(shown: keyboard.isUp)
        let marker = "Q" + UUID().uuidString.prefix(8)
        try probe.checkpoint("question: start")
        try await readyShell(marker: marker)
        keyboard.qualify("d=$(mktemp -d) && ln -s \"$(command -v sh)\" \"$d/claude\" && M=\(marker)")
        try await settledCaret("after the link")
        keyboard.qualify("printf '%s\\n' 'phux agent report-state . blocked || { printf \"REPORTFAILED%s\\n\" \"$M\"; exit 1; }' 'for i in 1 2 3 4 5 6 7 8 9 10; do phux agent list --json | grep -q blocked && break; sleep 1; done' 'phux agent list --json | grep -q blocked || { printf \"NOTBLOCKED%s\\n\" \"$M\"; exit 1; }' 'r=$(printf \"\\342\\224\\200%.0s\" $(seq 20)); printf \"%b\\n\" \"$r\" \" Do you want to proceed?\" \" \\342\\235\\257 1. Yes\" \"   2. No\"' 'printf \"QUESTION%s\\n\" \"$M\"' 'read a' 'printf \"GOT%s\\n\" \"$a\"' 'read x' > \"$d/q.sh\"")
        try await settledCaret("after the script")
        keyboard.qualify("M=\(marker) \"$d/claude\" \"$d/q.sh\"")
        try await until("the question in the pane") { try await self.wordAboveCaret() } is: { $0 == "QUESTION\(marker)" }
        try probe.checkpoint(flags("question shown, blocked"))
        try await putAway("the question", watch)
        try probe.checkpoint(flags("answer, tap"))
        await touch([center])
        try await expectTapped("the keyboard for the answer", watch, probe)
        try probe.checkpoint(flags("answer, typed"))
        keyboard.qualify("ANSWER\(marker)")
        try await until("the answer read by the program") { try await self.wordAboveCaret() } is: { $0 == "GOTANSWER\(marker)" }
        keyboard.qualify("")
        try probe.checkpoint("question: done")
    }

    /// Puts the keyboard away as the person does, and waits for UIKit to have done it.
    func putAway(_ what: String, _ watch: KeyboardWatch) async throws {
        _ = keyboard.input.resignFirstResponder()
        try await expect("the keyboard put away: \(what)", watch) { !self.keyboard.isUp }
        try await expect("UIKit to report the keyboard away", watch) { !watch.shown }
    }

    /// The tap-path flags, as plain words for a checkpoint name: what the app held when this step began.
    func flags(_ step: String) -> String {
        "\(step) wanted=\(keyboard.wanted) isUp=\(keyboard.isUp) into=\(keyboard.intoState) began=\(beganInPane) writes=\(phux_native_writes(handle)) touches=\(touches.state)"
    }

    /// The shell reads the word at the start of its line, so the finger lands on it whatever the prompt is. An empty
    /// line ends the read it leaves; the modes line that follows then runs as a command. Each line is typed only once
    /// the caret has stopped moving, so bash is back at its prompt and no line lands in the middle of its start-up.
    func readyShell(marker: String) async throws {
        let ready = "READY\(marker)"
        keyboard.qualify("")
        try await settledCaret("after the earlier read")
        keyboard.qualify("echo \(ready); read x")
        _ = try await until("the shell's prompt") { try await self.wordAboveCaret() } is: { $0 == ready }
        keyboard.qualify("")
        try await settledCaret("after the ready read")
    }

    /// Waits until the caret's place has not changed for half a second: the shell has finished what it was doing.
    func settledCaret(_ what: String) async throws {
        var last: [Float] = []
        var stillSince = Date()
        for _ in 0..<300 {
            var at: [Float] = [0, 0, 0, 0]
            _ = phux_native_caret(handle, &at, at.count)
            if at != last {
                last = at
                stillSince = Date()
            } else if Date().timeIntervalSince(stillSince) >= 0.5 {
                return
            }
            try await Task.sleep(for: .milliseconds(100))
        }
        throw NativeFailure.message("Phux on the phone did not settle \(what)")
    }

    /// The tap is taken: the keyboard is up and UIKit has shown it, and it stays shown after a moment.
    func expectTapped(_ what: String, _ watch: KeyboardWatch, _ probe: QualificationProbe) async throws {
        try await expect(what, watch) { self.keyboard.isUp }
        // isUp is set before UIKit reports the keyboard shown: wait for that report with the normal limit, then
        // check it stays up. A slow runner may take well over a second to show it.
        try probe.checkpoint("\(what): isUp, waiting for shown")
        try await expect("UIKit to report the keyboard shown: \(what)", watch) { watch.shown }
        try await Task.sleep(for: .milliseconds(600))
        guard self.keyboard.isUp, watch.shown else {
            throw NativeFailure.message("\(what): the keyboard went away after it was shown: \(diagnostics(watch))")
        }
    }

    /// Waits for `done`, and names what the app held if it never comes.
    func expect(_ what: String, _ watch: KeyboardWatch, until done: () -> Bool) async throws {
        do { try await wait(what, until: done) } catch {
            throw NativeFailure.message("\(what): \(diagnostics(watch))")
        }
    }

    func diagnostics(_ watch: KeyboardWatch?) -> String {
        let shown = watch.map { "\($0.shown)" } ?? "unwatched"
        return "wanted=\(keyboard.wanted) isUp=\(keyboard.isUp) touches=\(touches.state) writes=\(phux_native_writes(handle)) keyboardShown=\(shown)"
    }
}
#endif
