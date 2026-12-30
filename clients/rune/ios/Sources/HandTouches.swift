import UIKit

/// The steps of a landing, timed for the check's log. Only a simulator build keeps the times.
struct LandingClock {
    private(set) var steps: [String] = []
    private var mark = ProcessInfo.processInfo.systemUptime

    mutating func step(_ name: String) {
        #if targetEnvironment(simulator)
        let now = ProcessInfo.processInfo.systemUptime
        steps.append("\(name) \(Int(((now - mark) * 1000).rounded())) ms")
        mark = now
        #endif
    }
}

/// Lock each touch to one interaction until lift or cancellation.
@MainActor
struct HandTouches {
    /// How far a finger may wander and still tap.
    static let slop: CGFloat = 8
    static let hold: TimeInterval = 0.4
    /// The wait for queued touches before a hold is decided. Every hold waits this once, so a lift already queued behind
    /// the timer wins. The first timer is due `hold - deferral` after the landing, so a long press still comes at `hold`.
    static let deferral: TimeInterval = 0.05
    /// How long a finger stays down before the haptics are readied, well before the hold is due.
    static let prepareDelay: TimeInterval = 0.15

    enum State { case idle, pressed, held, scrolling, swiping }
    private(set) var state = State.idle
    private(set) var origin = CGPoint.zero
    private var last = CGPoint.zero
    private var coast = HandCoast()
    private var direction: CGFloat = 0
    private var down: TimeInterval = 0

    mutating func began(at point: CGPoint, time: TimeInterval) {
        down = time
        state = .pressed
        origin = point
        last = point
        coast = HandCoast()
    }

    mutating func holds() { state = .held }

    mutating func moved(to point: CGPoint, at time: TimeInterval, carries: Bool,
                        canSwipe: (CGFloat) -> Bool) -> CGVector? {
        let dx = point.x - origin.x, dy = point.y - origin.y
        if state == .pressed, hypot(dx, dy) > Self.slop {
            if carries { state = .held; return nil }
            let horizontal = abs(dx) > abs(dy) * 1.5
            state = horizontal && canSwipe(dx) ? .swiping : .scrolling
            direction = dx < 0 ? -1 : 1
            coast.begins(horizontal ? .horizontal : .vertical, at: state == .swiping ? down : time)
        }
        guard state == .scrolling || state == .swiping else { return nil }
        let step = coast.step(from: last, to: point, at: time)
        last = point
        return state == .scrolling ? step : nil
    }

    var displacement: CGFloat { direction * max(0, direction * (last.x - origin.x)) }

    func commits(at time: TimeInterval) -> Bool {
        let travel = abs(displacement)
        guard travel >= 26, travel > abs(last.y - origin.y) * 1.25 else { return false }
        let velocity = direction * coast.velocity(at: time)
        return velocity > -240 && travel + max(0, velocity) * 0.06 >= 56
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

    func velocity(at now: TimeInterval) -> Double { now - time < 0.08 ? speed : 0 }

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
        guard abs(velocity(at: now)) >= Self.least else { return false }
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
