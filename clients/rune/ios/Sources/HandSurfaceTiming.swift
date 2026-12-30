#if targetEnvironment(simulator)
import QuartzCore

/// The check's timing of `turn()`, simulator builds only. A turn's parts are noted each time, and a turn over 100 ms is
/// noted with the last two events before it, so a run shows what the tap met. A pane that has just come up is an event:
/// Blood's writes answer goes from something else to 1.
extension HandSurface {
    /// The last two events, oldest first, each with when it came.
    @MainActor static var events: [(name: String, at: TimeInterval)] = []
    /// Blood's writes answer at the end of the last turn.
    @MainActor static var lastWrites: UInt32 = 0

    @MainActor static func mark(_ name: String) {
        events = Array((events + [(name, CACurrentMediaTime())]).suffix(2))
    }

    /// The last frame drawn: how long its draw took, and whether Metal dropped a frame.
    @MainActor static var lastDraw = ""

    @MainActor static func noteDraw(since start: TimeInterval, lost: Bool) {
        let ms = Int(((CACurrentMediaTime() - start) * 1000).rounded())
        lastDraw = "draw \(ms) ms, \(lost ? "dropped a frame" : "no frame dropped")"
    }

    @MainActor func noteTurn(_ marks: LandingClock, begun: TimeInterval) {
        let draw = HandSurface.lastDraw.isEmpty ? "no draw" : HandSurface.lastDraw
        HandSurface.lastDraw = ""
        HandSurface.lastTurn = marks.steps.joined(separator: ", ")
        let ms = Int(((CACurrentMediaTime() - begun) * 1000).rounded())
        if ms > 100 {
            let before = HandSurface.events.reversed().map {
                "\(Int(((begun - $0.at) * 1000).rounded())) ms after \($0.name)"
            }
            let since = before.isEmpty ? "no event before" : before.joined(separator: ", ")
            HandSurface.timingProbe?.note("slow turn \(ms) ms, \(since): \(HandSurface.lastTurn); \(draw)")
        }
        let writes = phux_native_writes(handle)
        if writes == 1 && HandSurface.lastWrites != 1 { HandSurface.mark("a pane came up") }
        HandSurface.lastWrites = writes
    }
}
#endif
