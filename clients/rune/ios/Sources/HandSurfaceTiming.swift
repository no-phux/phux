#if targetEnvironment(simulator)
import QuartzCore

/// The check's timing of `turn()`, simulator builds only. A turn's parts are noted each time, and a turn over 100 ms is
/// noted with the event before it, so a run shows whether the tap causes a slow turn or only meets one.
extension HandSurface {
    /// What came before the turn now running, and when it came.
    @MainActor static var lastEvent = ""
    @MainActor static var lastEventAt: TimeInterval = 0

    @MainActor static func mark(_ event: String) {
        lastEvent = event
        lastEventAt = CACurrentMediaTime()
    }

    @MainActor static func noteTurn(_ marks: LandingClock, begun: TimeInterval) {
        lastTurn = marks.steps.joined(separator: ", ")
        let ms = Int(((CACurrentMediaTime() - begun) * 1000).rounded())
        guard ms > 100 else { return }
        let since = Int(((begun - lastEventAt) * 1000).rounded())
        timingProbe?.note("slow turn \(ms) ms, \(since) ms after \(lastEvent): \(lastTurn)")
    }
}
#endif
