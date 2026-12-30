#if targetEnvironment(simulator)
import UIKit

/// The check's counts of what `drawsTooSoon` does, simulator builds only. A run's times differ with what else its Mac
/// does, these do not.
@MainActor
struct HandPaceCounts {
    static var all = HandPaceCounts()

    private var drawn = 0
    private var held = 0
    /// How often Metal asked for another picture, because letters or icons were left out of one.
    var leftOut = 0
    /// Drawn less than a refresh after the one before: by the display link or the layout, or in an ordinary turn, which
    /// must not happen.
    private var soonMust = 0
    private var soonTurn = 0
    /// Since when a picture is owed, and the longest that one was.
    private var owedSince: (at: TimeInterval, round: Int)?
    private var longestOwed: (time: TimeInterval, rounds: Int) = (0, 0)
    /// The last pictures handed to Metal: when, whether the layout's own, and in which round of the main loop.
    private var handed: [(at: TimeInterval, layout: Bool, round: Int)] = []

    /// How often the main loop has gone round. The observer comes after UIKit's own, which ends the transaction that a
    /// layout's picture is shown with.
    private static var rounds = 0
    private static let watch: Void = {
        let ends = CFRunLoopActivity.beforeWaiting.rawValue | CFRunLoopActivity.exit.rawValue
        let observer = CFRunLoopObserverCreateWithHandler(nil, ends, true, CFIndex.max) { _, _ in
            MainActor.assumeIsolated { HandPaceCounts.rounds += 1 }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
    }()

    mutating func hold() {
        held += 1
        owe()
    }

    mutating func owe() {
        if owedSince == nil { owedSince = (CACurrentMediaTime(), Self.rounds) }
    }

    /// One picture asked of Metal. Called before the surface notes when it was. The main thread stood still meanwhile, so
    /// what the surface says of itself now was so when the picture began. A slow one's answer says what it met.
    mutating func draw(on surface: HandSurface, since start: TimeInterval, lost: Bool) -> String {
        let now = CACurrentMediaTime()
        _ = Self.watch
        let before = handed.filter { start - $0.at < 0.05 }
        let own = handed.last { $0.layout }
        if lost { owe() } else { count(on: surface, start) }
        handed = Array((handed + [(at: now, layout: surface.laysOut, round: Self.rounds)]).suffix(8))
        guard now - start > 0.1 else { return "" }
        let shown = surface.window != nil && !surface.isHidden && surface.alpha > 0
        let active = UIApplication.shared.applicationState == .active
        let kind = surface.laysOut ? "the layout's own" : (surface.mustDraw ? "the link's" : "a turn's")
        let place = "view \(shown ? "on" : "off") screen, app \(active ? "active" : "not active")"
        let owns = before.filter { $0.layout }.count
        let recent = "\(before.count) handed over in the 50 ms before, \(owns) of them the layout's own"
        let last = own.map {
            "the last of the layout's own \(ms(start - $0.at)) ms and \(Self.rounds - $0.round) rounds before"
        }
        return ", \(kind), \(recent), \(last ?? "none of the layout's own"), \(place)"
    }

    private mutating func count(on surface: HandSurface, _ start: TimeInterval) {
        drawn += 1
        if start - surface.drawnAt < surface.refresh {
            if surface.laysOut || surface.mustDraw { soonMust += 1 } else { soonTurn += 1 }
        }
        if let since = owedSince, start - since.at > longestOwed.time {
            longestOwed = (start - since.at, Self.rounds - since.round)
        }
        owedSince = nil
    }

    var summary: String {
        // Few rounds in a long time: the main thread stood still.
        let longest = "longest owed \(ms(longestOwed.time)) ms and \(longestOwed.rounds) rounds"
        let owed = owedSince.map { "one owed for \(ms(CACurrentMediaTime() - $0.at)) ms" } ?? "none owed"
        let soon = "sooner than a refresh \(soonMust) by link or layout and \(soonTurn) by a turn"
        return "pictures: \(drawn) drawn, \(held) held back, \(leftOut) with something left out, \(longest), \(owed), \(soon)"
    }

    private func ms(_ time: TimeInterval) -> Int { Int((time * 1000).rounded()) }
}
#endif
