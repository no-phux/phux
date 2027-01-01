#if targetEnvironment(simulator)
import UIKit

extension HandSurface {
    /// What the last landing took, step by step, for the first tap's note in the check's log.
    @MainActor static var lastLanding = ""
    /// The parts of the last `turn()`, step by step.
    @MainActor static var lastTurn = ""

    /// A hold that comes late, on a main thread that was busy. The timer's callback runs first and the lift after it,
    /// which is the order a late timer makes. Both are direct calls here, not UIKit events: this check cannot make the
    /// run loop deliver a lift in the middle of a stall. Thread.sleep holds the main thread past the hold, so the timer
    /// is due when the callback runs. Each case puts the keyboard away first and reads the place after that, because
    /// the lines move when the keyboard goes.
    func holdStall(_ probe: QualificationProbe) async throws {
        try probe.checkpoint("hold stall: start")
        // One: the finger stays down through the stall. Once it is lifted, a late hold must still have selected.
        let stillDown = try await stallStep("hold stall, finger still down", fingerUp: false, deferring: true)
        guard stillDown.selected else {
            throw NativeFailure.message("A finger still down at a late hold did not select text: keyboard \(stillDown.keyboard)")
        }
        // Two: the lift comes before the hold is decided. With the deferral, the lift wins: no selection, keyboard up.
        let liftedFirst = try await stallStep("hold stall, lift first", fingerUp: true, deferring: true)
        guard !liftedFirst.selected, liftedFirst.keyboard else {
            throw NativeFailure.message("A late hold selected text before the lift came: selected \(liftedFirst.selected), keyboard \(liftedFirst.keyboard)")
        }
        // Three: the same stall without the deferral must show the bug. If it does not, the check proves nothing.
        let bug = try await stallStep("hold stall, lift first, no deferral", fingerUp: true, deferring: false)
        guard bug.selected, !bug.keyboard else {
            throw NativeFailure.message("The stall without the deferral did not reproduce the bug: selected \(bug.selected), keyboard \(bug.keyboard)")
        }
        try probe.checkpoint("hold stall: bug shown without the deferral")
        // Four: stalls of 380, 440 and 480 ms after the landing. The first timer is due at 350 ms, so each stall
        // runs past it and the callback waits its deferral. Lifted: no selection, keyboard up. Still down: selected.
        for milliseconds in [380, 440, 480] {
            let length = Double(milliseconds) / 1000
            let lifted = try await stallStep("hold after a landing, lifted after \(milliseconds) ms", fingerUp: true, deferring: true, length: length)
            guard !lifted.selected, lifted.keyboard else {
                throw NativeFailure.message("A lift \(milliseconds) ms after a landing selected text: selected \(lifted.selected), keyboard \(lifted.keyboard)")
            }
            let down = try await stallStep("hold after a landing, still down after \(milliseconds) ms", fingerUp: false, deferring: true, length: length)
            guard down.selected else {
                throw NativeFailure.message("A finger still down \(milliseconds) ms after a landing did not select text")
            }
        }
        // Ends with a plain tap, so the keyboard is up again for the steps after this one.
        await touch([aboveCaret()])
        try await wait("the keyboard after a plain tap") { self.keyboard.isUp }
    }

    /// Puts the keyboard away, reads the place, then runs one stall. The finger is lifted after the stall when it
    /// stayed down, and the menu and keyboard are read only once they settle (or a second or three pass).
    private func stallStep(_ what: String, fingerUp: Bool, deferring: Bool, length: TimeInterval = 0.6) async throws -> (selected: Bool, keyboard: Bool) {
        try await putAway(what, KeyboardWatch(shown: keyboard.isUp))
        // The lines go on moving for a while after the keyboard is away.
        try await settledCaret("before \(what)")
        let place = aboveCaret()
        holdDefers = deferring
        defer { holdDefers = true }
        stall(at: place, fingerUp: fingerUp, length: length)
        if !fingerUp {
            // A late hold waits 50 ms before it is decided. Lifting first would cancel that wait and count a tap.
            guard await settle(3, { self.touches.state == .held }) else {
                throw NativeFailure.message("The hold never came with the finger still down")
            }
            lifted(at: place, at: ProcessInfo.processInfo.systemUptime)
        }
        // One of the two has to come, and a slow Mac can take more than a second to draw it.
        let selects = !fingerUp || !deferring
        let selected = await settle(selects ? 3 : 1) { self.copyShown }
        let up = await settle(selects ? 1 : 3) { self.keyboard.isUp }
        if selected { try await letGo(at: place) }
        return (selected, up)
    }

    /// Copy is drawn only once the finger is lifted, so the check waits for it rather than reading it at once.
    private var copyShown: Bool {
        pickMenu("Copy") != nil
    }

    /// Polls for `done` every 100 ms for up to `seconds`, and returns what it saw last.
    private func settle(_ seconds: Double, _ done: () -> Bool) async -> Bool {
        for _ in 0..<Int(seconds * 10) {
            if done() { return true }
            try? await Task.sleep(for: .milliseconds(100))
        }
        return done()
    }

    /// The synchronous part of a stall. Thread.sleep is unavailable from async code, so it lives here. The landing is
    /// inside the stall, so the length counts from the landing, as a real finger's does.
    private func stall(at place: CGPoint, fingerUp: Bool, length: TimeInterval) {
        landed(at: place)
        Thread.sleep(forTimeInterval: length)
        holdCame()
        if fingerUp { lifted(at: place, at: ProcessInfo.processInfo.systemUptime) }
    }
}
#endif
