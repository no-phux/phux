// The passing of touches is from ScrawlKit by Kit Langton (github.com/kitlangton/scrawl at 706ea6e).
// MIT License: ../ScrawlKit-LICENSE.txt.

import SwiftUI
import UIKit

/// A window above the app for the strip and, while the person draws, a still picture of the screen with their ink on
/// it. It is never in the pictures. A touch goes through to the app unless it is on the strip, or draws.
final class ShowAgentWindow: UIWindow {
    private unowned let agent: ShowAgent
    private var regions: [OverlayRegion: CGRect] = [:]
    private var drawing: UITouch?
    private var laidOut = CGSize.zero
    private let still = UIImageView()
    let ink = InkView()

    init(over app: UIWindow, in scene: UIWindowScene, agent: ShowAgent) {
        self.agent = agent
        super.init(windowScene: scene)
        windowLevel = .alert + 10
        backgroundColor = .clear
        let host = StripHost(rootView: StripOverlay(agent: agent) { [weak self] region, frame in
            self?.regions[region] = frame.isEmpty ? nil : frame
        })
        host.app = app
        host.view.backgroundColor = .clear
        rootViewController = host
        still.isHidden = true
        for view in [still, ink] {
            view.frame = bounds
            view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        }
        // Under the strip, whenever UIKit adds that.
        insertSubview(still, at: 0)
        insertSubview(ink, at: 1)
        laidOut = bounds.size
        isHidden = false
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) { fatalError() }

    /// The screen stands still under the pencil: what is drawn on is what is sent, whatever the app shows by then.
    func freeze(_ picture: UIImage) {
        ink.clear(animated: false)
        still.image = picture
        still.alpha = 1
        still.isHidden = false
        guard !UIAccessibility.isReduceMotionEnabled else { return }
        // A screenshot's blink says that it was taken.
        let blink = UIView(frame: bounds)
        blink.backgroundColor = .white
        blink.alpha = 0.35
        blink.isUserInteractionEnabled = false
        insertSubview(blink, aboveSubview: still)
        UIView.animate(withDuration: 0.3, delay: 0, options: .curveEaseOut) { blink.alpha = 0 } completion: { _ in
            blink.removeFromSuperview()
        }
    }

    /// The app moves again.
    func thaw(animated: Bool) {
        drawing = nil
        ink.clear(animated: animated)
        guard animated, !still.isHidden else {
            still.isHidden = true
            still.image = nil
            return
        }
        UIView.animate(withDuration: 0.2) { self.still.alpha = 0 } completion: { [weak self] _ in
            // The pencil may be back by then.
            guard let self, !self.agent.isDrawing else { return }
            self.still.isHidden = true
            self.still.image = nil
        }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        guard bounds.size != laidOut else { return }
        laidOut = bounds.size
        // The phone was folded or opened, and the still has another shape than the screen.
        agent.screenResized()
    }

    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        if regions.values.contains(where: { $0.insetBy(dx: -8, dy: -8).contains(point) }) {
            return super.hitTest(point, with: event)
        }
        return agent.isDrawing ? self : nil
    }

    // One finger draws at a time; others count for nothing until it lifts.
    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard agent.isDrawing, drawing == nil, let touch = touches.first else { return }
        drawing = touch
        ink.began(touch, with: event)
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        if let drawing, touches.contains(drawing) { ink.moved(drawing, with: event) }
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let drawing, touches.contains(drawing) else { return }
        ink.ended(drawing, with: event)
        self.drawing = nil
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        touchesEnded(touches, with: event)
    }
}

/// The clock above stays as the app has it: the window on top is the one that iOS asks.
private final class StripHost: UIHostingController<StripOverlay> {
    weak var app: UIWindow?

    override var preferredStatusBarStyle: UIStatusBarStyle {
        app?.rootViewController?.preferredStatusBarStyle ?? .default
    }
}

private struct StripOverlay: View {
    let agent: ShowAgent
    let reportFrame: @MainActor (OverlayRegion, CGRect) -> Void

    var body: some View {
        StripPlacement(mode: mode, actions: actions, notice: agent.notice)
    }

    private var mode: ShowAgentStrip.Mode? {
        switch agent.stage {
        case .idle: nil
        case .recording: .recording(startedAt: agent.startedAt, isDrawing: agent.isDrawing)
        case .discarded: .discarded
        case .sending: .sending
        case .sent: .sent
        case .failed: .failed
        }
    }

    private var actions: ShowAgentStrip.Actions {
        ShowAgentStrip.Actions(
            toggleDrawing: { agent.toggleDrawing() },
            discard: { agent.discard() },
            send: { agent.send() },
            undoDiscard: { agent.undoDiscard() },
            reportFrame: reportFrame
        )
    }
}
