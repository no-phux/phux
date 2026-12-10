import UIKit

/// Each finger's identity for Rune, from the touch that lands it to the one
/// that lifts or cancels it.
@MainActor
struct TouchIdentities {
    private var identities: [ObjectIdentifier: UInt64] = [:]
    private var next: UInt64 = 0

    /// `touches` in `phase` (0 began, 1 moved, 2 ended, 3 cancelled), each
    /// with its identity and its own timestamp, which Rune times a lift's
    /// speed by. A move also yields the samples UIKit coalesced into it, in
    /// order: on a 120 Hz screen the digitizer reports more often than the
    /// event is delivered, and a least-squares speed wants every one.
    mutating func samples(
        _ touches: Set<UITouch>, phase: UInt32, event: UIEvent?
    ) -> [(identity: UInt64, sample: UITouch)] {
        var out: [(identity: UInt64, sample: UITouch)] = []
        for touch in touches {
            let key = ObjectIdentifier(touch)
            if phase == 0 { next += 1; identities[key] = next }
            guard let identity = identities[key] else { continue }
            let samples = phase == 1 ? (event?.coalescedTouches(for: touch) ?? [touch]) : [touch]
            for sample in samples.isEmpty ? [touch] : samples { out.append((identity, sample)) }
            if phase >= 2 { identities.removeValue(forKey: key) }
        }
        return out
    }

    /// Every finger still down, forgotten: the ones a deactivation cancels.
    mutating func removeAll() -> [UInt64] {
        defer { identities.removeAll() }
        return Array(identities.values)
    }
}

/// A scroll by trackpad or wheel (an iPad's, a mouse's, iPhone Mirroring's).
/// It takes no touches, so a finger's drag stays Rune's own.
@MainActor
final class PointerScroll: UIPanGestureRecognizer {
    init() {
        super.init(target: nil, action: nil)
        allowedScrollTypesMask = .all
        allowedTouchTypes = []
        addTarget(self, action: #selector(scrolled))
    }

    /// Each step's own distance, as Rune takes it.
    @objc private func scrolled() {
        guard let view = view as? RuneView, view.active else { return }
        let phase: UInt32
        switch state {
        case .began: phase = 0
        case .changed: phase = 1
        case .ended, .cancelled: phase = 2
        default: return
        }
        view.bridge?.scroll(phase: phase, by: translation(in: view), at: location(in: view))
        setTranslation(.zero, in: view)
        view.wake()
    }
}

/// Text size by pinch: the text follows the fingers live, about where they
/// landed, and its size steps once as they lift, so the terminal refits
/// once a gesture.
@MainActor
struct PinchTrack {
    private var origin = CGPoint.zero

    /// `pinch`'s phase as Rune takes it (0 began, 1 changed, 2 ended,
    /// 3 cancelled) and where it landed in `view`; nil for a state Rune
    /// has no phase for.
    mutating func phase(of pinch: UIPinchGestureRecognizer, in view: UIView) -> (phase: UInt32, at: CGPoint)? {
        switch pinch.state {
        case .began: origin = pinch.location(in: view); return (0, origin)
        case .changed: return (1, origin)
        case .ended: return (2, origin)
        case .cancelled, .failed: return (3, origin)
        default: return nil
        }
    }
}
