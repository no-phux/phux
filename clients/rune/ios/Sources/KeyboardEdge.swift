import UIKit

/// A clear point on the system keyboard's top edge, in the surface it is
/// added to: its frame is where the keyboard settles, its presentation
/// where UIKit draws it this frame, on the keyboard's own curve. The
/// surface keeps its size as the keyboard moves; Rune lays out the settled
/// room at once and draws what docks on the keyboard on the drawn edge.
final class KeyboardEdge: UIView {
    func install(in surface: UIView) {
        isUserInteractionEnabled = false
        accessibilityElementsHidden = true
        translatesAutoresizingMaskIntoConstraints = false
        surface.addSubview(self)
        NSLayoutConstraint.activate([
            leadingAnchor.constraint(equalTo: surface.leadingAnchor),
            widthAnchor.constraint(equalToConstant: 1),
            heightAnchor.constraint(equalToConstant: 1),
            topAnchor.constraint(equalTo: surface.keyboardLayoutGuide.topAnchor)])
    }

    /// The keyboard's overlap of a surface `height` tall: where it settles
    /// and where it is drawn this frame.
    func overlap(of height: CGFloat) -> (target: CGFloat, presented: CGFloat) {
        let settled = frame.minY
        let drawn = layer.presentation()?.frame.minY ?? settled
        return (max(0, height - settled), max(0, height - drawn))
    }
}
