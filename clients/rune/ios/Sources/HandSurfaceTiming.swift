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

    @MainActor func noteDraw(since start: TimeInterval, lost: Bool) {
        let ms = Int(((CACurrentMediaTime() - start) * 1000).rounded())
        let met = HandPaceCounts.all.draw(on: self, since: start, lost: lost)
        HandSurface.lastDraw = "draw \(ms) ms, \(lost ? "dropped a frame" : "no frame dropped")\(met)"
        if !lost { HandSurface.framesDrawn += 1 }
    }

    /// The orders of this turn that took over 10 ms, by kind only: their text can hold what a person copied.
    @MainActor static var slowOrders: [String] = []

    @MainActor static func noteOrder(_ what: String, since start: TimeInterval) {
        let ms = Int(((CACurrentMediaTime() - start) * 1000).rounded())
        if ms > 10 { slowOrders.append("\(what) \(ms) ms") }
    }

    /// The renderer's trace lines, read back: the largest fourth number (the maximum) of each timing field, and the drops.
    /// Only those fields are read from the file; anything else it holds is skipped.
    @MainActor static func traceSummary() -> String {
        let url = URL.documentsDirectory.appending(path: "blood-ui-metal-trace.txt")
        guard let text = try? String(contentsOf: url, encoding: .utf8) else { return "trace: none" }
        let fields = ["present_us", "permit_us", "glyph_us", "drawable_us", "encode_commit_us", "sched_us"]
        var worst: [String: Int] = [:]
        var drops = 0
        var lines = 0
        for line in text.split(separator: "\n") where line.hasPrefix("ui metal trace: ") {
            lines += 1
            for token in line.split(separator: " ") {
                let pair = token.split(separator: "=", maxSplits: 1)
                guard pair.count == 2 else { continue }
                if pair[0] == "drops", let count = Int(pair[1]) { drops = max(drops, count) }
                guard fields.contains(String(pair[0])), let last = pair[1].split(separator: "/").last,
                      let us = Int(last) else { continue }
                worst[String(pair[0]), default: 0] = max(worst[String(pair[0]), default: 0], us)
            }
        }
        guard lines > 0 else { return "trace: no lines" }
        let parts = fields.map { "\($0) \(worst[$0] ?? 0)" }
        return "trace over \(lines) lines: \(parts.joined(separator: ", ")), drops \(drops)"
    }

    @MainActor func noteTurn(_ marks: LandingClock, begun: TimeInterval) {
        let draw = HandSurface.lastDraw.isEmpty ? "no draw" : HandSurface.lastDraw
        HandSurface.lastDraw = ""
        HandSurface.lastTurn = (marks.steps + HandSurface.slowOrders.map { "order " + $0 }).joined(separator: ", ")
        HandSurface.slowOrders = []
        let ms = Int(((CACurrentMediaTime() - begun) * 1000).rounded())
        if ms > 100 {
            let before = HandSurface.events.reversed().map {
                "\(Int(((begun - $0.at) * 1000).rounded())) ms after \($0.name)"
            }
            let since = before.isEmpty ? "no event before" : before.joined(separator: ", ")
            HandSurface.timingProbe?.note("slow turn \(ms) ms, \(since): \(HandSurface.lastTurn); \(draw); \(HandSurface.traceSummary())")
        }
        let writes = phux_native_writes(handle)
        if writes == 1 && HandSurface.lastWrites != 1 { HandSurface.mark("a pane came up") }
        HandSurface.lastWrites = writes
    }
}

extension HandSurface {
    /// Whether the keyboard has come up at least once in this launch.
    @MainActor static var keyboardCameUp = false

    /// What `follow()` did to the keyboard, when it took more than 20 ms: the change made, and whether this was the
    /// first time the keyboard came up in this launch. A `follow()` that changed nothing never gets here.
    @MainActor static func noteFollow(_ branch: String, since began: ContinuousClock.Instant, steps: [String]) {
        let ms = Int(began.duration(to: .now) / .milliseconds(1))
        let firstUp = branch == "show" && !keyboardCameUp
        if branch == "show" { keyboardCameUp = true }
        guard ms > 20 else { return }
        timingProbe?.note("keyboard follow \(branch) \(ms) ms, first time up in this launch: \(firstUp), \(steps.isEmpty ? "UIKit given nothing" : steps.joined(separator: ", "))")
    }
}
#endif
