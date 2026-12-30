#if targetEnvironment(simulator)
extension HandSurface {
    /// Set by the repaint step: the next frame that handPresentFrame is asked for is dropped, as Metal drops one.
    @MainActor static var dropNextFrame = false
    /// Frames that got through, counted where they are drawn.
    @MainActor static var framesDrawn = 0

    /// Reads and clears the drop, once per frame.
    @MainActor static func takeDroppedFrame() -> Bool {
        let dropped = dropNextFrame
        dropNextFrame = false
        return dropped
    }

    /// A frame Metal drops while the view is at rest must come again. The pane comes to rest, the next frame is
    /// dropped, and one visible change is made with a single character and nothing after it, so only the app can
    /// draw. The frames drawn since are the judge, not the screen: Blood's state has the character whether or not
    /// anything is drawn.
    func repaintStep(_ probe: QualificationProbe) async throws {
        try await wait("the pane at rest") { self.link?.isPaused == true && !self.owesFrame }
        try await Task.sleep(for: .seconds(1))
        guard link?.isPaused == true, !owesFrame else {
            throw NativeFailure.message("The pane moved after it came to rest: owed \(owesFrame)")
        }
        let before = HandSurface.framesDrawn
        HandSurface.dropNextFrame = true
        keyboard.input.insertText("z")
        try await wait("the typed letter's frame to be dropped") { !HandSurface.dropNextFrame }
        let settled = try await owedFrameDrew(since: before)
        let drawn = HandSurface.framesDrawn - before
        probe.note("repaint: \(drawn) frame(s) drawn after the dropped one, owed \(owesFrame), link paused \(link?.isPaused == true)")
        try await picture("ios-repaint", probe)
        guard settled else {
            throw NativeFailure.message("The dropped frame was never drawn again: \(drawn) frame(s) after the change, owed \(owesFrame)")
        }
        keyboard.input.deleteBackward()
    }

    /// Waits up to five seconds for the frame that the drop owes, and says whether it drew and the view came to rest.
    private func owedFrameDrew(since before: Int) async throws -> Bool {
        for _ in 0..<50 {
            if HandSurface.framesDrawn > before, !owesFrame, link?.isPaused == true { return true }
            try await Task.sleep(for: .milliseconds(100))
        }
        return false
    }
}
#endif
