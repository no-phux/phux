#if targetEnvironment(simulator)
extension HandSurface {
    /// How many frames the repaint step still drops. handPresentFrame takes one off each time it is asked to draw.
    @MainActor static var dropsLeft = 0
    /// Frames that got through, counted where they are drawn.
    @MainActor static var framesDrawn = 0

    /// Takes one drop off the count, once per frame asked for.
    @MainActor static func takeDroppedFrame() -> Bool {
        guard dropsLeft > 0 else { return false }
        dropsLeft -= 1
        return true
    }

    /// A frame Metal drops while the view is at rest must come again. The pane comes to rest, ten frames are dropped
    /// in turn, and one visible change is made with a single character and nothing after it, so only the app can draw.
    /// Each letter is drawn two or three times on its own, so a fix asks again once per refresh and gets through after
    /// the drops run out; without it nothing asks again. The frames drawn since are the judge, not the screen: Blood's
    /// state has the character whether or not anything is drawn.
    func repaintStep(_ probe: QualificationProbe) async throws {
        try await wait("the pane at rest") { self.link?.isPaused == true && !self.owesFrame }
        try await Task.sleep(for: .seconds(1))
        guard link?.isPaused == true, !owesFrame else {
            throw NativeFailure.message("The pane moved after it came to rest: owed \(owesFrame)")
        }
        defer { HandSurface.dropsLeft = 0 }
        let before = HandSurface.framesDrawn
        let started = ContinuousClock.now
        HandSurface.dropsLeft = 10
        keyboard.input.insertText("z")
        let firstMs = try await owedFrameDrew(since: before, started: started)
        let drawn = HandSurface.framesDrawn - before
        let first = firstMs.map { "\($0) ms" } ?? "none"
        probe.note("repaint: \(drawn) frame(s) drawn after the drops, first after \(first), \(HandSurface.dropsLeft) drop(s) left, owed \(owesFrame), link paused \(link?.isPaused == true)")
        guard firstMs != nil else {
            throw NativeFailure.message("The dropped frame was never drawn again: \(drawn) frame(s) after the change, \(HandSurface.dropsLeft) drop(s) left, owed \(owesFrame)")
        }
        keyboard.input.deleteBackward()
    }

    /// Waits up to two seconds for a frame drawn after the drops, with the view at rest. Returns how long that took in
    /// milliseconds, or nil when none came.
    private func owedFrameDrew(since before: Int, started: ContinuousClock.Instant) async throws -> Int? {
        for _ in 0..<20 {
            if HandSurface.framesDrawn > before, !owesFrame, link?.isPaused == true {
                return Int(started.duration(to: .now) / .milliseconds(1))
            }
            try await Task.sleep(for: .milliseconds(100))
        }
        return nil
    }
}
#endif
