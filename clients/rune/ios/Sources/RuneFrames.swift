import UIKit
import QuartzCore

/// The display link's target: each vsync draws the view's next frame.
@MainActor
final class DisplayTick: NSObject {
    weak var owner: RuneView?
    @objc func tick(_ link: CADisplayLink) { owner?.drawFrame() }
}

extension RuneView {
    /// Whether a point of the view shows a point of the drawable: unscaled
    /// contents with the wrong layer scale draw the terminal several times
    /// too large, which no report from inside Rune can see.
    var showsPixelsAtScale: Bool {
        guard let metal = layer as? CAMetalLayer else { return false }
        let (drawable, scale) = (metal.drawableSize, metal.contentsScale)
        return abs(drawable.width - bounds.width * scale) <= 1 && abs(drawable.height - bounds.height * scale) <= 1
    }
}
