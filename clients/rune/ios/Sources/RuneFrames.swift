import UIKit
import QuartzCore
import SafariServices

/// The display link's target: each vsync draws the view's next frame.
@MainActor
final class DisplayTick: NSObject {
    weak var owner: RuneView?
    @objc func tick(_ link: CADisplayLink) { owner?.drawFrame(targetTimestamp: link.targetTimestamp) }
}

extension RuneView {
    /// Whether a point of the view shows a point of the drawable: unscaled
    /// contents with the wrong layer scale draw the terminal several times
    /// too large, which no report from inside Rune can see.
    var showsPixelsAtScale: Bool {
        guard let metal = layer as? CAMetalLayer else { return false }
        let (drawable, scale) = (metal.drawableSize, metal.contentsScale)
        return abs(drawable.width - bounds.width * scale) <= 1 && abs(drawable.height - bounds.height * scale) <= 1
    }

    /// A link Rune forwarded from the computer, in the app's own browser:
    /// the system one would background the app, and iOS would then suspend
    /// the forward serving the page. With nothing to present over, the
    /// system browser still beats not opening it at all.
    func browse(_ url: URL) {
        guard var top = window?.rootViewController else {
            UIApplication.shared.open(url)
            return
        }
        while let next = top.presentedViewController { top = next }
        let browser = SFSafariViewController(url: url)
        browser.dismissButtonStyle = .done
        top.present(browser, animated: true)
    }
}
