import UIKit

/// The room a frame is laid out with.
struct HandLayout: Equatable {
    let size: CGSize
    let scale: CGFloat
    let insets: UIEdgeInsets
    let typing: Bool
}

extension HandSurface {
    func usableScreen(_ size: CGSize, _ scale: CGFloat) -> HandLayout {
        var insets = safeAreaInsets
        // The inner display can put the status bar on one side and report
        // zero top inset. Leave the header clear of both rounded corners.
        if size.width > size.height, insets.top == 0 {
            insets.top = 10
            insets.left = max(insets.left, 24)
            insets.right = max(insets.right, 24)
        }
        let keys = edge.overlap(of: bounds.height).target
        let up = keyboard.isUp && keys > insets.bottom
        if up { insets.bottom = keys }
        return HandLayout(size: size, scale: scale, insets: insets, typing: up)
    }
}
