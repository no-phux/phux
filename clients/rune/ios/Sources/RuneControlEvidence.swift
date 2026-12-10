import UIKit

extension RuneView {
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
