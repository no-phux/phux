import UIKit

/// One finger, as Blood takes a pointer: a tap or a held thing is a press, a
/// long press is said by itself, and all else scrolls and coasts.
@MainActor
struct HandTouches {
    /// How far a finger may wander and still tap.
    static let slop: CGFloat = 8
    static let hold: TimeInterval = 0.4
    /// How late the hold's timer may run before it waits for queued touches.
    static let lateness: TimeInterval = 0.1
    /// The wait for queued touches before a late hold is decided.
    static let deferral: TimeInterval = 0.05

    enum State { case idle, pressed, held, scrolling }
    private(set) var state = State.idle
    private(set) var origin = CGPoint.zero
    private var last = CGPoint.zero
    private var coast = HandCoast()

    mutating func began(at point: CGPoint) {
        state = .pressed
        origin = point
        last = point
        coast = HandCoast()
    }

    mutating func holds() { state = .held }

    /// How far to scroll for a finger that is at `point` now, or nil while it
    /// presses. `carries`: Blood drags something with it, so it scrolls nothing.
    mutating func moved(to point: CGPoint, at time: TimeInterval, carries: Bool) -> CGVector? {
        if state == .pressed, hypot(point.x - origin.x, point.y - origin.y) > Self.slop {
            state = carries ? .held : .scrolling
            coast.begins(abs(point.x - origin.x) > abs(point.y - origin.y) ? .horizontal : .vertical, at: time)
        }
        guard state == .scrolling else { return nil }
        let step = coast.step(from: last, to: point, at: time)
        last = point
        return step
    }

    /// The coast that a lifted finger leaves, if it was fast enough.
    mutating func ended(at time: TimeInterval) -> HandCoast? {
        defer { state = .idle }
        return state == .scrolling && coast.lifts(at: time) ? coast : nil
    }

    mutating func cancelled() { state = .idle }
}

/// A scroll along one axis, and how it goes on by itself. It slows down as
/// UIScrollView's does.
struct HandCoast {
    private static let slowing = 0.998
    /// Points a second. Below the first a lift is a stop; below the second a coast is over.
    private static let least = 60.0, over = 12.0

    private var axis = NSLayoutConstraint.Axis.vertical
    private var speed = 0.0
    private var time: TimeInterval = 0

    mutating func begins(_ axis: NSLayoutConstraint.Axis, at time: TimeInterval) {
        self.axis = axis
        self.time = time
    }

    mutating func step(from: CGPoint, to: CGPoint, at now: TimeInterval) -> CGVector {
        let moved = axis == .horizontal ? to.x - from.x : to.y - from.y
        let spent = now - time
        if spent > 0 {
            let weight = min(1, spent / 0.05)
            speed += (moved / spent - speed) * weight
            time = now
        }
        return vector(moved)
    }

    /// Whether a finger that lifts now was still moving.
    mutating func lifts(at now: TimeInterval) -> Bool {
        guard now - time < 0.08, abs(speed) >= Self.least else { return false }
        time = now
        return true
    }

    /// How far it went until `now`, or nil when it is over.
    mutating func next(at now: TimeInterval) -> CGVector? {
        let spent = max(0, now - time)
        guard abs(speed) >= Self.over else { return nil }
        let kept = pow(Self.slowing, spent * 1000)
        // The integral of a speed that falls by `slowing` each millisecond.
        let moved = speed * (kept - 1) / (log(Self.slowing) * 1000)
        speed *= kept
        time = now
        return vector(moved)
    }

    private func vector(_ moved: Double) -> CGVector {
        axis == .horizontal ? CGVector(dx: moved, dy: 0) : CGVector(dx: 0, dy: moved)
    }
}

/// Scrolls by trackpad or wheel. It takes no touches.
@MainActor
final class HandWheel: UIPanGestureRecognizer {
    private let scrolled: (State, CGPoint, CGPoint) -> Void

    init(_ scrolled: @escaping (State, CGPoint, CGPoint) -> Void) {
        self.scrolled = scrolled
        super.init(target: nil, action: nil)
        allowedScrollTypesMask = .all
        allowedTouchTypes = []
        addTarget(self, action: #selector(step))
    }

    @objc private func step() {
        guard let view else { return }
        scrolled(state, translation(in: view), location(in: view))
        setTranslation(.zero, in: view)
    }
}
