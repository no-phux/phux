import QuartzCore
import UIKit

extension HandSurface {
    /// Whether the screen has yet to show the last picture. Every picture takes one of the three that Metal has, and a
    /// fourth would hold up the main thread until one is free. The layout's own picture and the display link's are
    /// always drawn.
    var drawsTooSoon: Bool {
        guard !laysOut, !mustDraw, let screen = window?.screen else { return false }
        return CACurrentMediaTime() - drawnAt < 1 / Double(max(screen.maximumFramesPerSecond, 1))
    }

    /// The last picture lacks something that is ready now, or has its turn in the next one.
    func drawsMore() {
        owesFrame = true
        if active { link?.isPaused = false }
    }
}
