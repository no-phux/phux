import QuartzCore
import UIKit

extension HandSurface {
    /// Whether the screen has yet to show the last picture. Every picture takes one of the three that Metal has, and a
    /// fourth would hold up the main thread until one is free. The layout's own picture and the display link's are
    /// always drawn.
    var drawsTooSoon: Bool {
        !laysOut && !mustDraw && CACurrentMediaTime() - drawnAt < refresh
    }

    /// How long the screen shows one picture. Nothing off a screen has to wait.
    var refresh: TimeInterval {
        guard let screen = window?.screen else { return 0 }
        return 1 / Double(max(screen.maximumFramesPerSecond, 1))
    }

    /// The last picture lacks something that is ready now, or has its turn in the next one.
    func drawsMore() {
        #if targetEnvironment(simulator)
        HandPaceCounts.all.leftOut += 1
        #endif
        owesFrame = true
        if active { link?.isPaused = false }
    }
}
