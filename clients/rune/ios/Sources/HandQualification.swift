#if targetEnvironment(simulator)
import UIKit

extension HandSurface {
    /// Opens the check's session from the list as VoiceOver does, taps the
    /// pane, types into its shell with the keyboard, and selects, copies and
    /// scrolls with a finger. The answer never stands in the typed line. It
    /// ends as large as the smallest phone, where a finger selects too.
    func qualify(_ probe: QualificationProbe) async throws {
        if !probe.onList {
            try await wait("the upgrade alert") { self.upgradeShown(for: probe.session) }
            try await picture("ios-upgrade", probe, last: true)
            try probe.finish(["upgrade": "2.0"])
            return
        }
        let marker = "B" + UUID().uuidString.prefix(8)
        let coded = marker.utf8.map { String(format: "\\%03o", $0) }.joined()
        pin(CGSize(width: 393, height: 852))
        // The computer has the same name, and is no button.
        func session() -> HandReader.Element? {
            reader.elements.first { $0.accessibilityTraits.contains(.button) && $0.accessibilityLabel?.hasPrefix(probe.session) == true }
        }
        try await wait("the session in the list") { session() != nil }
        try await picture("ios-hand-list", probe)
        try probe.checkpoint("open session")
        try await wait("the session in the list") { session()?.accessibilityActivate() == true }
        try await wait("a pane that takes letters") { phux_native_writes(self.handle) == 1 }
        await touch([CGPoint(x: bounds.midX, y: bounds.midY)])
        try await wait("the keyboard") { self.keyboard.isUp }
        try await wait("the pane to make room for the keyboard") { self.keyboardRoom > self.safeAreaInsets.bottom + 1 }
        // The app is dark until a person chooses otherwise, and this phone is light.
        try await wait("a keyboard as dark as the terminal") { self.keyboard.input.keyboardAppearance == .dark }
        try probe.checkpoint("shell output")
        // A size that is taken 0.4 s after coming back must not disturb a line that is typed just then.
        for pause in [0, 200, 350, 420, 600] { try await resumeKeepsTyping(probe, pause: pause) }
        // The shell waits below the answer, so its place is known.
        keyboard.qualify("seq 200; printf '\(coded)\\n'; read x")
        try await until("the shell's answer") { try await self.wordAboveCaret() } is: { $0 == marker }
        try await picture("ios-hand-input", probe)
        let place = aboveCaret()
        let far = bounds.height / 4
        try probe.checkpoint("scroll")
        await touch(line(from: place, by: far))
        let older = try await until("older lines after a scroll") { try await self.word(at: place) } is: {
            (1...199).contains(Int($0) ?? 0)
        }
        try await picture("ios-hand-scroll", probe)
        await touch(line(from: place, by: -far))
        try await until("the newest line after a scroll back") { try await self.wordAboveCaret() } is: { $0 == marker }
        try await select(at: aboveCaret(), probe: probe, expected: marker)
        try await picture("ios-hand", probe)
        try await keyboardKey(probe)
        pin(CGSize(width: 320, height: 568))
        try await until("the shell's answer on a small phone") { try await self.wordAboveCaret() } is: { $0 == marker }
        try await picture("ios-hand-small", probe)
        try await claudePane(probe, session: session)
        keyboard.qualify("")
        run("back")
        try await wait("the list on a small phone") { session() != nil }
        try await picture("ios-hand-small-list", probe, last: true)
        try probe.finish(["marker": marker, "older": older])
    }

    /// The app loses focus and gets it back with the keyboard up: a letter typed after that must still reach the pane.
    /// Each step has its own checkpoint, so a failed run names the step that broke.
    private func resumeKeepsTyping(_ probe: QualificationProbe, pause: Int) async throws {
        let word = "RESUMED" + UUID().uuidString.prefix(8)
        try probe.checkpoint("resume: before resign")
        NotificationCenter.default.post(name: UIApplication.willResignActiveNotification, object: nil)
        try await Task.sleep(for: .milliseconds(300))
        guard keyboard.input.context == nil else {
            throw NativeFailure.message("The app resigned active and kept the keyboard's document")
        }
        try probe.checkpoint("resume: document gone")
        NotificationCenter.default.post(name: UIApplication.didBecomeActiveNotification, object: nil)
        try await wait("the keyboard's document back after resume") { self.keyboard.input.context != nil }
        try probe.checkpoint("resume: document back")
        try await wait("the pane to make room again after resume") { self.keyboardRoom > self.safeAreaInsets.bottom + 1 }
        try probe.checkpoint("resume: room back")
        try await Task.sleep(for: .milliseconds(pause))
        // The shell waits at the start of a line, since a prompt may be longer than the word above it.
        let before = sizeFacts()
        keyboard.qualify("echo \(word); read x")
        let history = await sizeHistory(from: before)
        NSLog("Phux: typed %d ms after resume: %@", pause, history)
        try probe.checkpoint("resume: typed after \(pause) ms: \(history)")
        try await until("the word typed after resume") { try await self.wordAboveCaret() } is: { $0 == word }
        keyboard.qualify("")
        try await settledCaret("after the word typed after resume")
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

    private func sizeFacts() -> String {
        var bytes = [UInt8](repeating: 0, count: 256)
        let count = phux_native_sizes(handle, &bytes, bytes.count)
        var at: [Float] = [0, 0, 0, 0]
        _ = phux_native_caret(handle, &at, at.count)
        return "\(String(decoding: bytes.prefix(Int(count)), as: UTF8.self)) caret \(Int(at[0])),\(Int(at[1])) writes \(phux_native_writes(handle))"
    }

    /// The key for the keyboard in the row above it: away and back with the key alone, and away with it, then back with
    /// a tap on the pane.
    private func keyboardKey(_ probe: QualificationProbe) async throws {
        let watch = KeyboardWatch()
        for back in ["the key", "a tap on the pane"] {
            try probe.checkpoint(flags("keyboard key: away, then \(back)"))
            try await press("Hide the keyboard")
            try await expect("the keyboard put away by its key", watch) { !self.keyboard.isUp }
            try await expect("the pane to take the keyboard's room", watch) { self.keyboardRoom <= self.safeAreaInsets.bottom + 1 }
            if back == "the key" {
                try await picture("ios-hand-away", probe)
                try await press("Show the keyboard")
            } else {
                await touch([CGPoint(x: bounds.midX, y: bounds.midY)])
            }
            try await expectTapped("the keyboard after \(back)", watch, probe)
        }
    }

    /// A finger on what VoiceOver calls this.
    private func press(_ name: String) async throws {
        var key: CGRect?
        try await wait("the key \(name)") {
            key = self.reader.elements.first { $0.accessibilityLabel == name }?.accessibilityFrameInContainerSpace
            return key != nil
        }
        if let key { await touch([CGPoint(x: key.midX, y: key.midY)]) }
    }

    /// A pane in Claude's modes: mouse reporting, the alternate screen, bracketed paste and focus reporting. The agent
    /// is not set: phux 2.0 reports blocked only from a program it has seen as an agent, and typing ends it. Every tap
    /// is checked on its own: plain, a second plain one after a put-away, drift at once, drift after a pause, and after
    /// leaving the pane and opening it again. Each checkpoint names the tap-path flags before the wait it precedes.
    private func claudePane(_ probe: QualificationProbe, session: () -> HandReader.Element?) async throws {
        let center = CGPoint(x: bounds.midX, y: bounds.midY)
        let drift = [center, CGPoint(x: center.x + 4, y: center.y + 4), center]
        let watch = KeyboardWatch()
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
        // Ends the read: the modes go off after it, and the taps' reports never reach bash.
        keyboard.qualify("")
    }

    /// Puts the keyboard away as the person does, and waits for UIKit to have done it.
    private func putAway(_ what: String, _ watch: KeyboardWatch) async throws {
        _ = keyboard.input.resignFirstResponder()
        try await expect("the keyboard put away: \(what)", watch) { !self.keyboard.isUp }
    }

    /// The tap-path flags, as plain words for a checkpoint name: what the app held when this step began.
    private func flags(_ step: String) -> String {
        "\(step) wanted=\(keyboard.wanted) isUp=\(keyboard.isUp) into=\(keyboard.intoState) began=\(beganInPane) writes=\(phux_native_writes(handle)) touches=\(touches.state)"
    }

    /// The shell reads the word at the start of its line, so the finger lands on it whatever the prompt is. An empty
    /// line ends the read it leaves; the modes line that follows then runs as a command. Each line is typed only once
    /// the caret has stopped moving, so bash is back at its prompt and no line lands in the middle of its start-up.
    private func readyShell(marker: String) async throws {
        let ready = "READY\(marker)"
        keyboard.qualify("")
        try await settledCaret("after the earlier read")
        keyboard.qualify("echo \(ready); read x")
        _ = try await until("the shell's prompt") { try await self.wordAboveCaret() } is: { $0 == ready }
        keyboard.qualify("")
        try await settledCaret("after the ready read")
    }

    /// Waits until the caret's place has not changed for half a second: the shell has finished what it was doing.
    private func settledCaret(_ what: String) async throws {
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
    private func expectTapped(_ what: String, _ watch: KeyboardWatch, _ probe: QualificationProbe) async throws {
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
    private func expect(_ what: String, _ watch: KeyboardWatch, until done: () -> Bool) async throws {
        do { try await wait(what, until: done) } catch {
            throw NativeFailure.message("\(what): \(diagnostics(watch))")
        }
    }

    private func diagnostics(_ watch: KeyboardWatch?) -> String {
        let shown = watch.map { "\($0.shown)" } ?? "unwatched"
        return "wanted=\(keyboard.wanted) isUp=\(keyboard.isUp) touches=\(touches.state) writes=\(phux_native_writes(handle)) keyboardShown=\(shown)"
    }

    private func upgradeShown(for computer: String) -> Bool {
        guard olderComputer == computer, var top = window?.rootViewController else { return false }
        while let next = top.presentedViewController { top = next }
        guard let alert = top as? UIAlertController, alert.viewIfLoaded?.window != nil,
              !alert.isBeingDismissed else { return false }
        return alert.title?.contains(computer) == true && alert.message?.contains("phux 2") == true
    }

    private func select(at place: CGPoint, probe: QualificationProbe, expected: String) async throws {
        try probe.checkpoint("selection")
        let copied = try await word(at: place, picture: probe)
        guard copied == expected else { throw NativeFailure.message("Selection did not copy the answer.") }
    }

    private func pin(_ size: CGSize) {
        autoresizingMask = []
        frame = CGRect(origin: .zero, size: size)
        layoutIfNeeded()
    }

    /// The lane takes the file away once it has its picture. It tries three
    /// times, for 30 seconds each.
    private func picture(_ name: String, _ probe: QualificationProbe, last: Bool = false) async throws {
        // What moves has come to rest by then.
        try await Task.sleep(for: .seconds(1))
        try probe.write(["schema": 1, "shown": name, "last": last], name: "hand.json")
        let taken = URL.documentsDirectory.appending(path: "hand.json")
        try await wait("the picture", seconds: 120) { !FileManager.default.fileExists(atPath: taken.path) }
    }

    /// The second letter of the row above the one where the next letter comes.
    private func aboveCaret() -> CGPoint {
        var at: [Float] = [0, 0, 0, 0]
        _ = phux_native_caret(handle, &at, at.count)
        return CGPoint(x: CGFloat(at[0] + at[2] * 1.5), y: CGFloat(at[1] - at[3] / 2))
    }

    /// The keyboard comes up in its own time, and the lines move with it.
    private func wordAboveCaret() async throws -> String {
        var place = aboveCaret()
        for _ in 0..<10 {
            try await Task.sleep(for: .seconds(1))
            let now = aboveCaret()
            if now == place { break }
            place = now
        }
        return try await word(at: place)
    }

    /// Rests a finger there and presses Copy above what that selects.
    private func word(at place: CGPoint, picture probe: QualificationProbe? = nil) async throws -> String {
        UIPasteboard.general.string = ""
        await touch([place], resting: HandTouches.hold + 0.2)
        var copy: CGRect?
        for _ in 0..<10 where copy == nil {
            try await Task.sleep(for: .milliseconds(100))
            copy = reader.elements.first { $0.accessibilityLabel == "Copy" }?.accessibilityFrameInContainerSpace
        }
        guard let copy else { return "" }
        if let probe { try await picture("ios-hand-selection", probe) }
        await touch([CGPoint(x: copy.midX, y: copy.midY)])
        try await Task.sleep(for: .milliseconds(200))
        // Lets go of the selection, away from its ends.
        await touch([CGPoint(x: bounds.midX, y: place.y - 90)])
        return UIPasteboard.general.string ?? ""
    }

    private func line(from: CGPoint, by far: CGFloat) -> [CGPoint] {
        let start = far > 0 ? from.y - far : from.y
        return (0...12).map { CGPoint(x: bounds.midX, y: start + far * CGFloat($0) / 12) }
    }

    /// One finger along these points, a point a frame.
    private func touch(_ path: [CGPoint], resting: TimeInterval = 0.05) async {
        landed(at: path[0])
        try? await Task.sleep(for: .seconds(path.count > 1 ? 0.016 : resting))
        for point in path.dropFirst() {
            moved(to: point, at: ProcessInfo.processInfo.systemUptime)
            wake()
            try? await Task.sleep(for: .milliseconds(16))
        }
        lifted(at: path[path.count - 1], at: ProcessInfo.processInfo.systemUptime)
    }

    private func wait(_ what: String, seconds: Int = 30, until done: () -> Bool) async throws {
        for _ in 0..<seconds * 10 {
            if done() { return }
            try await Task.sleep(for: .milliseconds(100))
        }
        throw NativeFailure.message("Phux on the phone did not show \(what)")
    }

    @discardableResult
    private func until(_ what: String, _ read: () async throws -> String, is wanted: (String) -> Bool) async throws -> String {
        var last = ""
        for _ in 0..<8 {
            last = try await read()
            if wanted(last) { return last }
            try await Task.sleep(for: .milliseconds(500))
        }
        throw NativeFailure.message("Phux on the phone did not show \(what)")
    }
}

/// What UIKit said about the keyboard since this was made: shown, or put away.
@MainActor
final class KeyboardWatch {
    private(set) var shown = false
    private var observers: [NSObjectProtocol] = []

    init() {
        let center = NotificationCenter.default
        observers = [
            center.addObserver(forName: UIResponder.keyboardDidShowNotification, object: nil, queue: .main) { [weak self] _ in
                Task { @MainActor in self?.shown = true }
            },
            center.addObserver(forName: UIResponder.keyboardDidHideNotification, object: nil, queue: .main) { [weak self] _ in
                Task { @MainActor in self?.shown = false }
            },
        ]
    }
}
#endif
