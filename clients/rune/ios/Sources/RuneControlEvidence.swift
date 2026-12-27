import UIKit

extension RuneView {
    /// Simulator qualification: a finger that taps the middle of what is shown.
    func tapStage() {
        let at = CGPoint(x: bounds.midX, y: bounds.height * 0.3)
        let now = ProcessInfo.processInfo.systemUptime
        bridge?.touch(.max, phase: 0, point: at, seconds: now)
        bridge?.touch(.max, phase: 2, point: at, seconds: now + 0.05)
        wake()
    }

    /// Simulator qualification: the Liquid Glass controls on screen now.
    var glassEvidence: [[String: Any]] { controls?.evidence ?? [] }

    /// Simulator qualification: tap `id`'s real UIKit button.
    func tapNativeControl(_ id: String) -> NativeControls.TapResult {
        controls?.tap(id) ?? .unavailable
    }

    func nativeControlAvailability(_ id: String) -> NativeControls.Availability {
        controls?.availability(id) ?? .missing
    }
}
