import UIKit

/// A display link keeps its target, which must not be the view.
@MainActor
final class HandTick: NSObject {
    private weak var surface: HandSurface?
    init(_ surface: HandSurface) { self.surface = surface }
    @objc func tick(_ link: CADisplayLink) { surface?.ticked(link) }
}
