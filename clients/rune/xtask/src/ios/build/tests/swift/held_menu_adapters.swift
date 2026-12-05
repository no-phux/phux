
import Foundation
import CoreGraphics
@MainActor class UIEvent {}
@MainActor class UIContextMenuConfiguration {}
@MainActor protocol UIContextMenuInteractionAnimating {
    func addCompletion(_ completion: @escaping () -> Void)
}
@MainActor final class Animator: UIContextMenuInteractionAnimating {
    var completions: [() -> Void] = []
    func addCompletion(_ completion: @escaping () -> Void) { completions.append(completion) }
    func finish() { for completion in completions { completion() } }
}
@MainActor class UIContextMenuInteraction {
    var onDismiss: (() -> Void)?
    func dismissMenu() { onDismiss?() }
}
@MainActor class UIView {
    var superview: UIView?
    var children: [UIView] = []
    func insertSubview(_ view: UIView, at index: Int) {
        children.insert(view, at: index)
        view.superview = self
    }
    func removeFromSuperview() {
        superview?.children.removeAll { $0 === self }
        superview = nil
    }
}
@MainActor class UIButton: UIView {
    enum Kind { case custom }
    init(type: Kind) {}
    var menu: UIMenu?
    var showsMenuAsPrimaryAction = false
    var isAccessibilityElement = true
    var frame = CGRect.zero
    var contextMenuInteraction: UIContextMenuInteraction? = UIContextMenuInteraction()
    func point(inside point: CGPoint, with event: UIEvent?) -> Bool { true }
    func performPrimaryAction() {}
    func contextMenuInteraction(_ interaction: UIContextMenuInteraction,
        willEndFor configuration: UIContextMenuConfiguration,
        animator: (any UIContextMenuInteractionAnimating)?) {}
}
@MainActor class UIImage { init?(systemName: String) {} }
@MainActor class UIAction {
    struct Attributes: OptionSet {
        let rawValue: Int
        static let destructive = Attributes(rawValue: 1)
    }
    let handler: (UIAction) -> Void
    init(title: String, image: UIImage?, attributes: Attributes,
         handler: @escaping (UIAction) -> Void) { self.handler = handler }
    func invoke() { handler(self) }
}
@MainActor class UIMenu {
    let children: [UIAction]
    var subtitle: String?
    init(title: String, children: [UIAction]) { self.children = children }
}
