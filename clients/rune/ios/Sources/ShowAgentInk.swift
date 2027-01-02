// From ScrawlKit by Kit Langton (github.com/kitlangton/scrawl at 706ea6e), cut to what Phux shows.
// MIT License: ../ScrawlKit-LICENSE.txt.

import QuartzCore
import UIKit

/// The red ink on the still picture that is drawn on (`ShowAgentWindow`).
///
/// Every coalesced touch is a sample, smoothed and given a width by `InkStrokeBuilder` and drawn by `InkTrace` as a
/// curve. Finished stretches go into layers that never change, and only the live tip, through the touches that iOS
/// predicts, is drawn again on each touch. Predicted points are never kept.
final class InkView: UIView {
    nonisolated static let red = UIColor(red: 1.0, green: 0.231, blue: 0.188, alpha: 1)

    private final class Stroke {
        let container = CALayer()
        let live = CAShapeLayer()
        var builder = InkStrokeBuilder()
        var trace = InkTrace()
        /// Frozen stretches not yet moved into a layer of their own.
        var open = CGMutablePath()
        var openCount = 0
    }

    /// Frozen curve points per layer: the live layer draws at most this many plus the tip.
    private static let chunkPoints = 48

    /// The finished strokes, smoothed, in the order they were drawn.
    private(set) var strokes: [[InkSample]] = []
    private var containers: [CALayer] = []
    private var active: Stroke?

    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
        backgroundColor = .clear
        autoresizingMask = [.flexibleWidth, .flexibleHeight]
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) { fatalError() }

    // MARK: Touches

    func began(_ touch: UITouch, with event: UIEvent?) {
        begin()
        moved(touch, with: event)
    }

    func moved(_ touch: UITouch, with event: UIEvent?) {
        guard let active else { return }
        add(coalesced(touch, event), to: active)
        freeze(active)
        let predicted = event?.predictedTouches(for: touch) ?? []
        let ahead = active.builder.predicting(predicted.map { ($0.preciseLocation(in: self), $0.timestamp) })
        setLive(active, active.trace.tail(predicted: ahead))
    }

    /// The finger lifted, or the touch was cancelled: the stroke ends where it was.
    func ended(_ touch: UITouch, with event: UIEvent?) {
        guard let active else { return }
        add(coalesced(touch, event), to: active)
        finish(at: touch.preciseLocation(in: self), time: touch.timestamp)
    }

    private func begin() {
        let stroke = Stroke()
        withoutAnimation {
            stroke.container.frame = bounds
            stroke.live.fillColor = Self.red.cgColor
            stroke.live.fillRule = .nonZero
            stroke.container.addSublayer(stroke.live)
            layer.addSublayer(stroke.container)
        }
        containers.append(stroke.container)
        active = stroke
    }

    private func finish(at point: CGPoint, time: TimeInterval) {
        guard let stroke = active else { return }
        active = nil
        stroke.builder.finish(at: point, time: time)
        freeze(stroke)
        setLive(stroke, stroke.trace.tail(finished: true))
        strokes.append(stroke.trace.smoothedSamples)
    }

    #if targetEnvironment(simulator)
    /// A stroke through these points, as the simulator's check draws one.
    func draw(through points: [CGPoint]) {
        guard let last = points.last else { return }
        begin()
        guard let stroke = active else { return }
        for (at, point) in points.enumerated() { stroke.builder.add(point, at: Double(at) / 60) }
        finish(at: last, time: Double(points.count) / 60)
    }
    #endif

    /// Takes all ink away.
    func clear(animated: Bool) {
        active = nil
        strokes = []
        let gone = containers
        containers = []
        guard animated else { return withoutAnimation { gone.forEach { $0.removeFromSuperlayer() } } }
        CATransaction.begin()
        CATransaction.setCompletionBlock { MainActor.assumeIsolated { gone.forEach { $0.removeFromSuperlayer() } } }
        for layer in gone {
            let fade = CABasicAnimation(keyPath: "opacity")
            fade.fromValue = layer.presentation()?.opacity ?? layer.opacity
            fade.toValue = 0
            fade.duration = 0.2
            layer.opacity = 0
            layer.add(fade, forKey: "fade")
        }
        CATransaction.commit()
    }

    // MARK: Drawing

    private func coalesced(_ touch: UITouch, _ event: UIEvent?) -> [UITouch] {
        let touches = event?.coalescedTouches(for: touch) ?? []
        return touches.isEmpty ? [touch] : touches
    }

    private func add(_ touches: [UITouch], to stroke: Stroke) {
        for touch in touches { stroke.builder.add(touch.preciseLocation(in: self), at: touch.timestamp) }
    }

    /// Hands new samples to the trace and moves what became final out of the live layer.
    private func freeze(_ stroke: Stroke) {
        stroke.trace.append(stroke.builder.samples[stroke.trace.samples.count...])
        let frozen = stroke.trace.freeze()
        guard !frozen.isEmpty else { return }
        InkTrace.add(frozen, to: stroke.open)
        stroke.openCount += frozen.count
        guard stroke.openCount >= Self.chunkPoints else { return }
        let chunk = CAShapeLayer()
        chunk.fillColor = Self.red.cgColor
        chunk.fillRule = .nonZero
        chunk.path = stroke.open.copy()
        withoutAnimation { stroke.container.insertSublayer(chunk, below: stroke.live) }
        stroke.open = CGMutablePath()
        stroke.openCount = 0
    }

    private func setLive(_ stroke: Stroke, _ tail: [InkTrace.Point]) {
        let path = stroke.open.mutableCopy() ?? CGMutablePath()
        InkTrace.add(tail, to: path)
        withoutAnimation { stroke.live.path = path }
    }

    private func withoutAnimation(_ body: () -> Void) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        body()
        CATransaction.commit()
    }
}
