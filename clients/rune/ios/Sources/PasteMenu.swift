import UIKit
import UIKit.UIGestureRecognizerSubclass

/// Paste over the terminal, where a hold lifted or a secondary click
/// landed: the system's own edit menu, its one action running the view's
/// paste. Presenting takes no touch, so the terminal keeps its gestures.
@MainActor
final class PasteMenu: NSObject, @MainActor UIEditMenuInteractionDelegate {
    var paste: (() -> Void)?
    private lazy var interaction = UIEditMenuInteraction(delegate: self)

    /// Open it where a frame's `paste_menu` request says, if it says. It goes
    /// when a sheet covers the terminal, as one opened by a link does.
    func follow(_ requests: [String: Any], over view: UIView) {
        if requests["covered"] as? Bool == true, interaction.view != nil { return close() }
        guard let at = requests["paste_menu"] as? [Double], at.count == 2 else { return }
        if interaction.view !== view { view.addInteraction(interaction) }
        let point = CGPoint(x: at[0], y: at[1])
        interaction.presentEditMenu(with: UIEditMenuConfiguration(identifier: nil, sourcePoint: point))
    }

    private func close() {
        interaction.dismissMenu()
        interaction.view?.removeInteraction(interaction)
    }

    func editMenuInteraction(_ interaction: UIEditMenuInteraction, menuFor configuration: UIEditMenuConfiguration,
                             suggestedActions: [UIMenuElement]) -> UIMenu? {
        // Asking whether there is text reads nothing, so it asks no one.
        guard UIPasteboard.general.hasStrings else { return nil }
        let paste = UIAction(title: "Paste", image: UIImage(systemName: "doc.on.clipboard")) { [weak self] _ in
            self?.paste?()
        }
        return UIMenu(children: [paste])
    }
}

/// A pointer's secondary click (an iPad trackpad, a mouse, iPhone
/// Mirroring), which `take` claims or leaves to the view as a touch.
@MainActor
final class SecondaryClick: UIGestureRecognizer {
    private let take: (CGPoint) -> Bool
    init(_ take: @escaping (CGPoint) -> Bool) {
        self.take = take
        super.init(target: nil, action: nil)
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
        guard event.buttonMask == .secondary, let view, let touch = touches.first,
              take(touch.location(in: view)) else {
            state = .failed
            return
        }
        state = .recognized
    }
}
