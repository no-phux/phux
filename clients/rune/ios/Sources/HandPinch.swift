import UIKit

/// Two fingers over a terminal. Its text follows how far they are apart, and what they are moved up or down scrolls.
@MainActor
final class HandPinch: UIPinchGestureRecognizer, UIGestureRecognizerDelegate {
    enum Step { case began, moved(by: CGFloat, down: CGFloat), ended, cancelled }

    private let stepped: (Step, CGPoint) -> Bool
    private let mayBegin: (CGPoint) -> Bool
    private var last = CGPoint.zero
    /// Blood has it, until one finger lifts. The one that stays does nothing more.
    private var goes = false

    init(mayBegin: @escaping (CGPoint) -> Bool, _ stepped: @escaping (Step, CGPoint) -> Bool) {
        self.mayBegin = mayBegin
        self.stepped = stepped
        super.init(target: nil, action: nil)
        delegate = self
        addTarget(self, action: #selector(step))
    }

    func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool {
        mayBegin(location(in: view))
    }

    @objc private func step() {
        guard let view else { return }
        switch state {
        case .began:
            last = location(in: view)
            goes = stepped(.began, last)
            if goes { move(to: last) }
        case .changed where goes:
            // With one finger left the middle would jump to it.
            if numberOfTouches < 2 { finish(.ended) } else { move(to: location(in: view)) }
        case .ended: finish(.ended)
        case .cancelled, .failed: finish(.cancelled)
        default: break
        }
    }

    private func move(to at: CGPoint) {
        _ = stepped(.moved(by: scale, down: at.y - last.y), at)
        last = at
    }

    private func finish(_ how: Step) {
        guard goes else { return }
        goes = false
        _ = stepped(how, last)
    }
}

/// What two fingers did so far.
struct HandPinching {
    /// How far their middle may wander before it scrolls: nobody spreads two fingers evenly.
    static let slop: CGFloat = 10
    private(set) var size: UInt32 = 0
    private var wandered: CGFloat = 0
    private(set) var scrolls = false

    init(size: UInt32) { self.size = size }

    /// True when the text would get another size than a moment ago.
    mutating func lands(on next: UInt32) -> Bool {
        defer { size = next }
        return next != size
    }

    /// How far the text goes. It is drawn `scale` times as large, so it goes by less than the fingers.
    mutating func scroll(down: CGFloat, scale: CGFloat) -> (by: CGFloat, first: Bool)? {
        if scrolls { return (down / max(scale, 0.1), false) }
        wandered += down
        guard abs(wandered) > Self.slop else { return nil }
        scrolls = true
        return ((wandered - (wandered < 0 ? -Self.slop : Self.slop)) / max(scale, 0.1), true)
    }
}

extension HandSurface {
    func pinches() -> HandPinch {
        HandPinch(mayBegin: { [weak self] at in
            // A finger that selects or drags something goes on with that.
            guard let self, touches.state != .held else { return false }
            return phux_native_pane_at(handle, Float(at.x), Float(at.y))
        }, { [weak self] in self?.pinched($0, at: $1) ?? false })
    }

    /// One step of two fingers. The simulator's check makes them too. False when Blood does nothing with them.
    @discardableResult
    func pinched(_ step: HandPinch.Step, at: CGPoint) -> Bool {
        defer { wake() }
        switch step {
        case .began:
            coast = nil
            let size = phux_native_pinch(handle, 0, 1, Float(at.x), Float(at.y))
            guard size > 0 else { return false }
            pinching = HandPinching(size: size)
            haptics.prepare(["selection"])
        case .moved(let scale, let down):
            guard pinching != nil else { return false }
            let size = phux_native_pinch(handle, 1, Float(scale), 0, 0)
            if size > 0, pinching?.lands(on: size) == true { haptics.play(["selection"]) }
            if let (by, first) = pinching?.scroll(down: down, scale: scale) { twoFingers(scroll: by, first: first, at: at) }
        case .ended, .cancelled:
            guard let done = pinching else { return false }
            pinching = nil
            if done.scrolls { scroll(by: .zero, UI_WHEEL_PHASE_ENDED << UI_WHEEL_PHASE_SHIFT) }
            if case .ended = step { _ = phux_native_pinch(handle, 2, 1, 0, 0) } else { _ = phux_native_pinch(handle, 3, 1, 0, 0) }
        }
        return true
    }

    private func twoFingers(scroll by: CGFloat, first: Bool, at: CGPoint) {
        if first { point(3, at) }
        scroll(by: CGVector(dx: 0, dy: by), (first ? UI_WHEEL_PHASE_BEGAN : UI_WHEEL_PHASE_CHANGED) << UI_WHEEL_PHASE_SHIFT)
    }
}
