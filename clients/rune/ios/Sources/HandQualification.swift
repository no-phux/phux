#if targetEnvironment(simulator)
import UIKit

/// How long one tap's landing took, and how late the main thread came back from its rest, in milliseconds.
struct TouchTiming {
    let landMs: TimeInterval
    let lateMs: TimeInterval
}

/// A write to a socket whose other end has closed is an error, and not the end of the app. The setting is read
/// first, so that without it the check says so before the write ends the app.
private func outlivesClosedPipe() throws {
    var now = sigaction()
    guard sigaction(SIGPIPE, nil, &now) == 0,
          unsafeBitCast(now.__sigaction_u.__sa_handler, to: Int.self) == unsafeBitCast(SIG_IGN, to: Int.self) else {
        throw NativeFailure.message("The app does not ignore SIGPIPE.")
    }
    var ends: [Int32] = [-1, -1]
    guard socketpair(AF_UNIX, SOCK_STREAM, 0, &ends) == 0 else {
        throw NativeFailure.message("No pair of sockets: errno \(errno).")
    }
    defer { close(ends[0]) }
    close(ends[1])
    let sent = write(ends[0], [UInt8(0)], 1)
    let why = errno
    guard sent == -1, why == EPIPE else {
        throw NativeFailure.message("A write to a closed socket gave \(sent), errno \(why).")
    }
}

extension HandSurface {
    /// Where slow taps are written while the check runs. Set by qualify; touch reads it.
    @MainActor static var timingProbe: QualificationProbe?
    /// What Paste took from the pasteboard last.
    @MainActor static var pasted: String?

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
        try outlivesClosedPipe()
        let marker = "B" + UUID().uuidString.prefix(8)
        HandSurface.timingProbe = probe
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
        let first = await touch([CGPoint(x: bounds.midX, y: bounds.midY)])
        probe.note("first tap: landed \(first.landMs) ms, main back late \(first.lateMs) ms, steps \(HandSurface.lastLanding)")
        try await wait("the keyboard") { self.keyboard.isUp }
        try await wait("the pane to make room for the keyboard") { self.keyboardRoom > self.safeAreaInsets.bottom + 1 }
        // A fresh install follows the phone until the person chooses a theme.
        let expected: UIKeyboardAppearance = traitCollection.userInterfaceStyle == .light ? .light : .dark
        try await wait("a keyboard matching the system theme") { self.keyboard.input.keyboardAppearance == expected }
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
        try await holdStall(probe)
        pin(CGSize(width: 320, height: 568))
        try await until("the shell's answer on a small phone") { try await self.wordAboveCaret() } is: { $0 == marker }
        try await picture("ios-hand-small", probe)
        try await quickTaps(probe, typed: true)
        try await repaintStep(probe)
        try await pinchStep(probe)
        try await claudePane(probe, session: session)
        try await claudeQuestion(probe)
        keyboard.qualify("")
        try await reopenKeepsTyping(probe)
        try await checkOnReturn(probe)
        // Last: the swipes leave three new panes, and nothing runs after them.
        // The resume launch reopens the session with the first launch's panes, so there is no room to split again.
        if !probe.resuming { try await swipeStep(probe) }
        run("back")
        try await wait("the list on a small phone") { session() != nil }
        try await picture("ios-hand-small-list", probe, last: true)
        try probe.finish(["marker": marker, "older": older])
    }

    /// The key for the keyboard in the row above it: away and back with the key alone, and away with it, then back with
    /// a tap on the pane.
    private func keyboardKey(_ probe: QualificationProbe) async throws {
        let watch = KeyboardWatch(shown: keyboard.isUp)
        for back in ["the key", "a tap on the pane"] {
            try probe.checkpoint(flags("keyboard key: away, then \(back)"))
            try await press("Hide the keyboard")
            try await expect("the keyboard put away by its key", watch) { !self.keyboard.isUp }
            try await expect("UIKit to report the keyboard away", watch) { !watch.shown }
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
        // The keyboard docks to the simulator screen. A short surface at
        // the top can end entirely above it, even with the keyboard visible.
        let bottom = superview?.bounds.maxY ?? size.height
        frame = CGRect(x: 0, y: max(0, bottom - size.height), width: size.width, height: size.height)
        layoutIfNeeded()
    }

    /// The lane takes the file away once it has its picture. It tries three
    /// times, for 30 seconds each.
    func picture(_ name: String, _ probe: QualificationProbe, last: Bool = false) async throws {
        // What moves has come to rest by then.
        try await Task.sleep(for: .seconds(1))
        try probe.write(["schema": 1, "shown": name, "last": last], name: "hand.json")
        let taken = URL.documentsDirectory.appending(path: "hand.json")
        try await wait("the picture", seconds: 120) { !FileManager.default.fileExists(atPath: taken.path) }
    }

    /// The second letter of the row above the one where the next letter comes. The corner while there is no pane.
    func aboveCaret() -> CGPoint {
        guard let at = caret() else { return .zero }
        return CGPoint(x: CGFloat(at[0] + at[2] * 1.5), y: CGFloat(at[1] - at[3] / 2))
    }

    /// Where the next letter comes, as x, y, width and height, while there is a pane for it.
    func caret() -> [Float]? {
        var at: [Float] = [0, 0, 0, 0]
        return phux_native_caret(handle, &at, at.count) ? at : nil
    }

    /// The keyboard comes up in its own time, and the lines move with it.
    func wordAboveCaret() async throws -> String {
        var place = CGPoint.zero
        for _ in 0..<10 {
            try await wait("a pane to read from") { self.caret() != nil }
            if place == .zero { place = aboveCaret() }
            try await Task.sleep(for: .seconds(1))
            let now = aboveCaret()
            if now == place { break }
            place = now
        }
        return try await word(at: place)
    }

    /// Rests a finger there and presses Copy above what that selects.
    func word(at place: CGPoint, picture probe: QualificationProbe? = nil) async throws -> String {
        UIPasteboard.general.string = ""
        await touch([place], resting: HandTouches.hold + 0.2)
        for _ in 0..<20 where pickMenu("Copy") == nil { try await Task.sleep(for: .milliseconds(100)) }
        if let probe, pickMenu("Copy") != nil { try await picture("ios-hand-selection", probe) }
        // Where it is now: it moves with its row when the program prints.
        guard let copy = pickMenu("Copy") else { return "" }
        await touch([CGPoint(x: copy.midX, y: copy.midY)])
        try await Task.sleep(for: .milliseconds(200))
        try await letGo(at: place)
        try nothingPasted()
        return UIPasteboard.general.string ?? ""
    }

    /// Where a word of the menu over a selection is, while there is one.
    func pickMenu(_ word: String) -> CGRect? {
        reader.elements.first { $0.accessibilityLabel == word }?.accessibilityFrameInContainerSpace
    }

    /// Lets go of the selection, and is done once its menu is gone. Paste is in the middle of that menu, which goes up and
    /// down with its row whenever the program prints. So the finger comes down beside the menu, where it never is. While
    /// the app takes a new connection there is no pane to touch. The menu is away with it and comes back with it.
    func letGo(at place: CGPoint) async throws {
        var beside: CGPoint?
        try await wait("the pane beside the menu of the selection") {
            beside = nil
            guard self.inPane(place) else { return false }
            guard self.pickMenu("Copy") != nil else { return true }
            guard let last = self.pickMenu("Select All") else { return false }
            let at = CGPoint(x: last.maxX + 8, y: place.y)
            guard self.inPane(at) else { return false }
            beside = at
            return true
        }
        guard let beside else { return }
        await touch([beside])
        try await wait("the selection let go") { self.inPane(place) && self.pickMenu("Copy") == nil }
    }

    private func inPane(_ at: CGPoint) -> Bool { phux_native_pane_at(handle, Float(at.x), Float(at.y)) }

    /// No step pastes. A finger of the check that hits Paste puts the word it copied last at the prompt, and that looks as
    /// if the phone had sent letters twice.
    func nothingPasted() throws {
        guard let text = HandSurface.pasted else { return }
        throw NativeFailure.message("The check itself hit Paste: \(screenLine(text)) went into the pane, and was not typed or sent twice")
    }

    private func line(from: CGPoint, by far: CGFloat) -> [CGPoint] {
        let start = far > 0 ? from.y - far : from.y
        return (0...12).map { CGPoint(x: bounds.midX, y: start + far * CGFloat($0) / 12) }
    }

    /// One finger along these points, a point a frame. Returns how long landing took and how late the main thread came
    /// back from the rest after it. A tap that is slow on either goes to the check's log, whichever tap it is.
    @discardableResult
    func touch(_ path: [CGPoint], resting: TimeInterval = 0.05) async -> TouchTiming {
        let landing = timed { landed(at: path[0]) }
        let rest = path.count > 1 ? 0.016 : resting
        let before = ProcessInfo.processInfo.systemUptime
        try? await Task.sleep(for: .seconds(rest))
        let late = ProcessInfo.processInfo.systemUptime - before - rest
        for point in path.dropFirst() {
            moved(to: point, at: ProcessInfo.processInfo.systemUptime)
            // touchesMoved makes this call itself; the check makes it here so a swipe moves the same way.
            if touches.state == .swiping { followSwipe() }
            wake()
            try? await Task.sleep(for: .milliseconds(16))
        }
        lifted(at: path[path.count - 1], at: ProcessInfo.processInfo.systemUptime)
        let timing = TouchTiming(landMs: landing * 1000, lateMs: late * 1000)
        if timing.landMs > 100 || timing.lateMs > 100 {
            HandSurface.timingProbe?.note("slow tap: landed \(timing.landMs) ms, main back late \(timing.lateMs) ms")
        }
        return timing
    }

    /// Runs `work` and says how long it took, in seconds.
    private func timed(_ work: () -> Void) -> TimeInterval {
        let start = ProcessInfo.processInfo.systemUptime
        work()
        return ProcessInfo.processInfo.systemUptime - start
    }

    func wait(_ what: String, seconds: Int = 30, until done: () -> Bool) async throws {
        for _ in 0..<seconds * 10 {
            if done() { return }
            try await Task.sleep(for: .milliseconds(100))
        }
        try nothingPasted()
        throw NativeFailure.message("Phux on the phone did not show \(what): \(diagnostics(nil))")
    }

    @discardableResult
    func until(_ what: String, _ read: () async throws -> String, is wanted: (String) -> Bool) async throws -> String {
        var last = ""
        for _ in 0..<8 {
            last = try await read()
            if wanted(last) { return last }
            try await Task.sleep(for: .milliseconds(500))
        }
        try nothingPasted()
        throw NativeFailure.message("Phux on the phone did not show \(what): last line \(screenLine(last)), \(diagnostics(nil))")
    }

    /// What the last read showed, for an error. The step's own short markers are named; anything else is only counted.
    func screenLine(_ text: String) -> String {
        let marker = text.count <= 40 && text.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == ":") }
        return marker ? "\"\(text)\"" : "\(text.count) characters"
    }
}

/// What UIKit said about the keyboard since this was made: shown, or put away.
@MainActor
final class KeyboardWatch {
    private(set) var shown: Bool
    private var observers: [NSObjectProtocol] = []

    /// `shown` is how it stands now. A tap while the keyboard slides away is followed by a late "hidden", so whoever
    /// puts it away waits for that report first.
    init(shown: Bool) {
        self.shown = shown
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
