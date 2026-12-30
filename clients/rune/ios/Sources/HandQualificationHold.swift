#if targetEnvironment(simulator)
import UIKit

extension HandSurface {
    /// A hold that comes late, on a main thread that was busy. The timer's callback runs first and the lift after it,
    /// which is the order a late timer makes. Both are direct calls here, not UIKit events: this check cannot make the
    /// run loop deliver a lift in the middle of a stall. Thread.sleep holds the main thread past the hold, so the timer
    /// is due when the callback runs.
    func holdStall(_ probe: QualificationProbe) async throws {
        try probe.checkpoint("hold stall: start")
        let place = aboveCaret()
        try logLandingParts(at: place, probe)
        try await awayKeyboard("hold stall, finger still down")
        // One: the finger stays down, so a late hold must still select.
        let stillDown = try await stallCase(at: place, fingerUp: false, deferring: true).selected
        guard stillDown else {
            throw NativeFailure.message("A finger still down at a late hold did not select text")
        }
        try await awayKeyboard("hold stall, lift first")
        // Two: the lift comes before the hold is decided. With the deferral, the lift wins: no selection, keyboard up.
        let liftedFirst = try await stallCase(at: place, fingerUp: true, deferring: true)
        guard !liftedFirst.selected, liftedFirst.keyboard else {
            throw NativeFailure.message("A late hold selected text before the lift came: selected \(liftedFirst.selected), keyboard \(liftedFirst.keyboard)")
        }
        try await awayKeyboard("hold stall, lift first, no deferral")
        // Three: the same stall without the deferral must show the bug. If it does not, the check proves nothing.
        let bug = try await stallCase(at: place, fingerUp: true, deferring: false)
        guard bug.selected, !bug.keyboard else {
            throw NativeFailure.message("The stall without the deferral did not reproduce the bug: selected \(bug.selected), keyboard \(bug.keyboard)")
        }
        try probe.checkpoint("hold stall: bug shown without the deferral")
        // Ends with a plain tap, so the keyboard is up again for the steps after this one.
        await touch([place])
        try await wait("the keyboard after a plain tap") { self.keyboard.isUp }
    }

    /// The first finger's landing, with each part timed. The times go to the check's log only.
    private func logLandingParts(at place: CGPoint, _ probe: QualificationProbe) throws {
        let clock = { ProcessInfo.processInfo.systemUptime }
        let start = clock()
        haptics.prepare()
        let prepared = clock()
        _ = phux_native_pane_at(handle, Float(place.x), Float(place.y))
        let found = clock()
        turn()
        let turned = clock()
        let ms = { (from: TimeInterval, to: TimeInterval) in String(format: "%.1f", (to - from) * 1000) }
        try probe.checkpoint("landing parts ms: prepare \(ms(start, prepared)), pane_at \(ms(prepared, found)), turn \(ms(found, turned))")
    }

    /// One finger down at `place`, the main thread held past the hold, then the timer's callback, then (if `fingerUp`)
    /// the lift. Returns what the screen showed a second later.
    private func stallCase(at place: CGPoint, fingerUp: Bool, deferring: Bool) async throws -> (selected: Bool, keyboard: Bool) {
        holdDefers = deferring
        defer { holdDefers = true }
        stall(at: place, fingerUp: fingerUp)
        try await Task.sleep(for: .seconds(1))
        let selected = reader.elements.contains { $0.accessibilityLabel == "Copy" }
        let up = keyboard.isUp
        if !fingerUp { lifted(at: place, at: ProcessInfo.processInfo.systemUptime) }
        if selected { await touch([CGPoint(x: bounds.midX, y: place.y - 90)]) }
        return (selected, up)
    }

    /// The synchronous part of a stall. Thread.sleep is unavailable from async code, so it lives here.
    private func stall(at place: CGPoint, fingerUp: Bool) {
        landed(at: place)
        Thread.sleep(forTimeInterval: 0.6)
        holdCame()
        if fingerUp { lifted(at: place, at: ProcessInfo.processInfo.systemUptime) }
    }

    private func awayKeyboard(_ what: String) async throws {
        try await putAway(what, KeyboardWatch(shown: keyboard.isUp))
    }
}
#endif
