import UIKit

/// What is seen of a swipe to another pane or tab.
extension HandSurface {
    // Animate the presentation layer only. Moving the view would change the
    // finger's coordinates and the keyboard guide during the gesture.
    private var swipeOffset: CGFloat { 32 * tanh(touches.displacement / 100) }

    func followSwipe() {
        if phux_native_slide(handle, Float(touches.displacement), false) {
            link?.isPaused = false
            return
        }
        guard !UIAccessibility.isReduceMotionEnabled else { return }
        let shift = CABasicAnimation(keyPath: "transform.translation.x")
        let offset = swipeOffset
        shift.fromValue = offset
        shift.toValue = offset
        shift.speed = 0
        shift.duration = 1
        layer.add(shift, forKey: "swipe")
    }

    func settleSwipe(committed: Bool) {
        layer.removeAnimation(forKey: "swipe")
        if phux_native_slide(handle, Float(touches.displacement), !committed) { return }
        guard !UIAccessibility.isReduceMotionEnabled else { return }
        let spring = CASpringAnimation(keyPath: "transform.translation.x")
        spring.fromValue = committed ? -swipeOffset : swipeOffset
        spring.toValue = 0
        spring.stiffness = 420
        spring.damping = 40
        spring.duration = spring.settlingDuration
        layer.add(spring, forKey: "swipe")
    }
}
