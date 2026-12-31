import Foundation

/// Spacebar-trackpad travel as arrow keys, as phux-mobile's RawTrackpad did.
struct Trackpad {
    /// Points of floating-cursor travel per arrow. The keyboard already
    /// scales the finger up about 2.5x, so a cell's width (8pt) sent an
    /// arrow for every 3pt of finger: too twitchy to land a caret. This is
    /// about 7pt of finger, the arrow pad's step.
    static let step: CGFloat = 18
    /// A row is taller than a cell is wide, and a sideways swipe drifts.
    static let rowStep: CGFloat = 48
    var last: CGPoint
    var travel: CGFloat = 0
    var rise: CGFloat = 0

    /// The arrows the move to `point` is worth. A column step clears the
    /// vertical travel, so a sideways swipe's drift never adds up to a row.
    mutating func keys(to point: CGPoint) -> [String] {
        travel += point.x - last.x
        rise += point.y - last.y
        last = point
        let columns = Int((travel / Self.step).rounded(.towardZero))
        if columns != 0 {
            travel -= CGFloat(columns) * Self.step
            rise = 0
            return Array(repeating: columns < 0 ? "Left" : "Right", count: abs(columns))
        }
        let rows = Int((rise / Self.rowStep).rounded(.towardZero))
        rise -= CGFloat(rows) * Self.rowStep
        return Array(repeating: rows < 0 ? "Up" : "Down", count: abs(rows))
    }
}
