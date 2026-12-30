#if targetEnvironment(simulator)
import UIKit

/// The check's counts of what `drawsTooSoon` does, simulator builds only. A run's times differ with what else its Mac
/// does, these do not.
@MainActor
struct HandPaceCounts {
    static var all = HandPaceCounts()

    private var drawn = 0
    private var held = 0
    /// Drawn less than a refresh after the one before: by the display link or the layout, or in an ordinary turn, which
    /// must not happen.
    private var soonMust = 0
    private var soonTurn = 0
    /// Since when a picture is owed, and the longest that one was.
    private var owedSince: TimeInterval?
    private var longestOwed: TimeInterval = 0
    /// When each of the last pictures was handed to Metal.
    private var handed: [TimeInterval] = []

    mutating func hold() {
        held += 1
        owe()
    }

    mutating func owe() {
        if owedSince == nil { owedSince = CACurrentMediaTime() }
    }

    /// One picture asked of Metal. Called before the surface notes when it was. The main thread stood still meanwhile, so
    /// what the surface says of itself now was so when the picture began. A slow one's answer says what it met.
    mutating func draw(on surface: HandSurface, since start: TimeInterval, lost: Bool) -> String {
        let now = CACurrentMediaTime()
        let before = handed.filter { start - $0 < 0.05 }.count
        if lost { owe() } else { count(on: surface, start) }
        handed = Array((handed + [now]).suffix(8))
        guard now - start > 0.1 else { return "" }
        let shown = surface.window != nil && !surface.isHidden && surface.alpha > 0
        let active = UIApplication.shared.applicationState == .active
        let kind = surface.laysOut ? "the layout's own" : (surface.mustDraw ? "the link's" : "a turn's")
        let place = "view \(shown ? "on" : "off") screen, app \(active ? "active" : "not active")"
        return ", \(kind), \(before) handed over in the 50 ms before, \(place)"
    }

    private mutating func count(on surface: HandSurface, _ start: TimeInterval) {
        drawn += 1
        if start - surface.drawnAt < surface.refresh {
            if surface.laysOut || surface.mustDraw { soonMust += 1 } else { soonTurn += 1 }
        }
        if let since = owedSince { longestOwed = max(longestOwed, start - since) }
        owedSince = nil
    }

    var summary: String {
        let longest = "longest owed \(ms(longestOwed)) ms"
        let owed = owedSince.map { "one owed for \(ms(CACurrentMediaTime() - $0)) ms" } ?? "none owed"
        let soon = "sooner than a refresh \(soonMust) by link or layout and \(soonTurn) by a turn"
        return "pictures: \(drawn) drawn, \(held) held back, \(longest), \(owed), \(soon)"
    }

    private func ms(_ time: TimeInterval) -> Int { Int((time * 1000).rounded()) }
}
#endif
