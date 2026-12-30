#if targetEnvironment(simulator)
import UIKit

extension HandSurface {
    /// What the last landing took, step by step, for the first tap's note in the check's log.
    @MainActor static var lastLanding = ""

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
        // Four: the hold is counted from the end of the landing. Stalls that end just before the hold and just after it,
        // each lifted (no selection, keyboard up) and still down (selected).
        for milliseconds in [380, 420, 480] {
            let seconds = Double(milliseconds) / 1000
            let lifted = try await landingStep("hold after a landing, lifted after \(milliseconds) ms", stallFor: seconds, fingerUp: true)
            guard !lifted.selected, lifted.keyboard else {
                throw NativeFailure.message("A lift \(milliseconds) ms after a landing selected text: selected \(lifted.selected), keyboard \(lifted.keyboard)")
            }
            let down = try await landingStep("hold after a landing, still down after \(milliseconds) ms", stallFor: seconds, fingerUp: false)
            guard down.selected else {
                throw NativeFailure.message("A finger still down \(milliseconds) ms after a landing did not select text")
            }
        }
        // Ends with a plain tap, so the keyboard is up again for the steps after this one.
        await touch([aboveCaret()])
        try await wait("the keyboard after a plain tap") { self.keyboard.isUp }
    }

    /// Puts the keyboard away, reads the place, then runs one stall. The finger is lifted after the stall when it
    /// stayed down, and the menu and keyboard are read only once they settle (or a second passes).
    private func stallStep(_ what: String, fingerUp: Bool, deferring: Bool) async throws -> (selected: Bool, keyboard: Bool) {
        try await putAway(what, KeyboardWatch(shown: keyboard.isUp))
        let place = aboveCaret()
        holdDefers = deferring
        defer { holdDefers = true }
        stall(at: place, fingerUp: fingerUp)
        if !fingerUp {
            // A late hold waits 50 ms before it is decided. Lifting first would cancel that wait and count a tap.
            guard await settle(1, { self.touches.state == .held }) else {
                throw NativeFailure.message("The hold never came with the finger still down")
            }
            lifted(at: place, at: ProcessInfo.processInfo.systemUptime)
        }
        let selected = await settle(1) { self.copyShown }
        let up = await settle(1) { self.keyboard.isUp }
        if selected { await touch([CGPoint(x: bounds.midX, y: place.y - 90)]) }
        return (selected, up)
    }

    /// A landing, then a stall, with the real timer and no direct call. The lift (`fingerUp`) comes at once after the stall,
    /// before the timer runs; otherwise the finger stays down and the real timer must hold it.
    private func landingStep(_ what: String, stallFor: TimeInterval, fingerUp: Bool) async throws -> (selected: Bool, keyboard: Bool) {
        try await putAway(what, KeyboardWatch(shown: keyboard.isUp))
        let place = aboveCaret()
        holdDefers = true
        landed(at: place)
        Thread.sleep(forTimeInterval: stallFor)
        if fingerUp {
            lifted(at: place, at: ProcessInfo.processInfo.systemUptime)
        } else {
            guard await settle(1, { self.touches.state == .held }) else {
                throw NativeFailure.message("The hold never came \(Int(stallFor * 1000)) ms after a landing, with the finger still down")
            }
            lifted(at: place, at: ProcessInfo.processInfo.systemUptime)
        }
        let selected = await settle(1) { self.copyShown }
        let up = await settle(1) { self.keyboard.isUp }
        if selected { await touch([CGPoint(x: bounds.midX, y: place.y - 90)]) }
        return (selected, up)
    }

    /// Copy is drawn only once the finger is lifted, so the check waits for it rather than reading it at once.
    private var copyShown: Bool {
        reader.elements.contains { $0.accessibilityLabel == "Copy" }
    }

    /// Polls for `done` every 100 ms for up to `seconds`, and returns what it saw last.
    private func settle(_ seconds: Double, _ done: () -> Bool) async -> Bool {
        for _ in 0..<Int(seconds * 10) {
            if done() { return true }
            try? await Task.sleep(for: .milliseconds(100))
        }
        return done()
    }

    /// The synchronous part of a stall. Thread.sleep is unavailable from async code, so it lives here.
    private func stall(at place: CGPoint, fingerUp: Bool) {
        landed(at: place)
        Thread.sleep(forTimeInterval: 0.6)
        holdCame()
        if fingerUp { lifted(at: place, at: ProcessInfo.processInfo.systemUptime) }
    }
}
#endif
