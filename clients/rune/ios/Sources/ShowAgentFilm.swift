import UIKit
import UIKit.UIGestureRecognizerSubclass

/// One picture of the screen, and when and why it was taken.
struct ShownMoment: Sendable {
    enum Why: Sendable { case start, touch, change, ink }
    let at: TimeInterval
    let why: Why
    let file: URL
    /// The screen, in points.
    let size: CGSize
    var strokes: [[InkSample]] = []
    /// What the app has where the ink is.
    var around: [String] = []
}

/// What a finger did in the app.
struct ShownTouch: Sendable {
    let at: TimeInterval
    let from: CGPoint
    let to: CGPoint
    let on: String?
    var isTap: Bool { hypot(to.x - from.x, to.y - from.y) < 12 }
}

/// The pictures of one showing. It draws the app's own windows, so iOS asks nothing, and no other app and no password
/// field's system keyboard is ever in them.
@MainActor
final class ShowAgentFilm {
    private let scene: UIWindowScene
    private let folder: URL
    /// Whose keyboard guide says how much of the screen the keyboard has.
    private weak var surface: UIView?
    private(set) var moments: [ShownMoment] = []
    private var saves: [Task<Bool, Never>] = []
    private var last: [UInt8] = []

    init(scene: UIWindowScene, surface: UIView, folder: URL) {
        (self.scene, self.surface, self.folder) = (scene, surface, folder)
    }

    /// The screen now. Nil when there is nothing to draw it from.
    func shoot() -> UIImage? {
        let space = scene.effectiveGeometry.coordinateSpace.bounds
        let windows = scene.windows.filter {
            !($0 is ShowAgentWindow) && !$0.isHidden && $0.alpha > 0.01 && !$0.frame.isEmpty
                && !NSStringFromClass(type(of: $0)).contains("Keyboard")
        }.sorted { $0.windowLevel < $1.windowLevel }
        guard !space.isEmpty, !windows.isEmpty else { return nil }
        let format = UIGraphicsImageRendererFormat.preferred()
        format.opaque = true
        format.preferredRange = .standard
        return UIGraphicsImageRenderer(bounds: space, format: format).image { context in
            UIColor.black.setFill()
            context.fill(space)
            // Not `layer.render`, which leaves out what Metal drew.
            for window in windows { window.drawHierarchy(in: window.frame, afterScreenUpdates: false) }
            keyboard(in: space)
        }
    }

    /// Another process draws the keyboard, and it comes out black. A panel stands in for it.
    private func keyboard(in space: CGRect) {
        guard let surface, let window = surface.window else { return }
        let guide = surface.convert(surface.keyboardLayoutGuide.layoutFrame, to: window)
        let frame = CGRect(x: 0, y: guide.minY, width: space.width, height: space.maxY - guide.minY)
        guard frame.height > window.safeAreaInsets.bottom + 1 else { return }
        UIColor.secondarySystemBackground.resolvedColor(with: surface.traitCollection).setFill()
        UIRectFill(frame)
        let words = NSAttributedString(string: "Keyboard", attributes: [
            .font: UIFont.systemFont(ofSize: 15, weight: .medium),
            .foregroundColor: UIColor.secondaryLabel.resolvedColor(with: surface.traitCollection),
        ])
        let size = words.size()
        words.draw(at: CGPoint(x: frame.midX - size.width / 2, y: frame.midY - size.height / 2))
    }

    /// Takes a picture and keeps it, unless the screen still looks as it did in the one before.
    func look(at time: TimeInterval, why: ShownMoment.Why) {
        guard let picture = shoot() else { return }
        let now = Self.coarse(picture)
        guard Self.differs(now, last) else { return }
        last = now
        keep(picture, at: time, why: why)
    }

    func keep(_ picture: UIImage, at time: TimeInterval, why: ShownMoment.Why, strokes: [[InkSample]] = [], around: [String] = []) {
        let file = folder.appending(path: "moment-\(moments.count).jpg")
        moments.append(ShownMoment(at: time, why: why, file: file, size: picture.size, strokes: strokes, around: around))
        saves.append(Task.detached(priority: .utility) {
            guard let data = picture.jpegData(compressionQuality: 0.95) else { return false }
            return (try? data.write(to: file)) != nil
        })
    }

    /// The pictures that are on disk, once all of them had their time.
    func finish() async -> [ShownMoment] {
        var there: [ShownMoment] = []
        for (at, save) in saves.enumerated() where await save.value { there.append(moments[at]) }
        return there
    }

    private nonisolated static let cells = CGSize(width: 24, height: 48)

    /// The picture as a few grey cells, which is enough to see whether the screen changed.
    nonisolated static func coarse(_ picture: UIImage) -> [UInt8] {
        let (wide, high) = (Int(cells.width), Int(cells.height))
        var grey = [UInt8](repeating: 0, count: wide * high)
        guard let image = picture.cgImage else { return grey }
        grey.withUnsafeMutableBytes { bytes in
            let context = CGContext(data: bytes.baseAddress, width: wide, height: high, bitsPerComponent: 8, bytesPerRow: wide,
                                    space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue)
            context?.interpolationQuality = .medium
            context?.draw(image, in: CGRect(origin: .zero, size: cells))
        }
        return grey
    }

    /// A caret that blinks is no change.
    nonisolated static func differs(_ one: [UInt8], _ other: [UInt8]) -> Bool {
        guard one.count == other.count else { return true }
        return zip(one, other).count { abs(Int($0) - Int($1)) > 8 } > 2
    }
}

/// Sees every finger in the app's window and takes none of them.
final class ShowAgentTouches: UIGestureRecognizer, UIGestureRecognizerDelegate {
    /// How many fingers are down.
    private(set) var down = 0
    private var origin: (touch: UITouch, at: TimeInterval, place: CGPoint, name: String?)?
    private let named: (CGRect) -> String?
    private let seen: (TimeInterval, TimeInterval, CGPoint, CGPoint, String?) -> Void

    /// `named` says what the app has at a place, asked before the touch changes it. `seen` gets when the finger came
    /// down and lifted, from where to where, and that name.
    init(named: @escaping (CGRect) -> String?, seen: @escaping (TimeInterval, TimeInterval, CGPoint, CGPoint, String?) -> Void) {
        self.named = named
        self.seen = seen
        super.init(target: nil, action: nil)
        cancelsTouchesInView = false
        delaysTouchesBegan = false
        delaysTouchesEnded = false
        delegate = self
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
        down += touches.count
        guard origin == nil, let touch = touches.first else { return }
        let place = touch.location(in: view)
        origin = (touch, touch.timestamp, place, named(CGRect(origin: place, size: .zero)))
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) { lifted(touches) }
    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent) { lifted(touches) }

    private func lifted(_ touches: Set<UITouch>) {
        down = max(0, down - touches.count)
        if let origin, touches.contains(origin.touch) {
            self.origin = nil
            seen(origin.at, origin.touch.timestamp, origin.place, origin.touch.location(in: view), origin.name)
        }
        if down == 0 { state = .failed }
    }

    override func reset() {
        super.reset()
        down = 0
        origin = nil
    }

    override func canPrevent(_: UIGestureRecognizer) -> Bool { false }
    override func canBePrevented(by _: UIGestureRecognizer) -> Bool { false }
    func gestureRecognizer(_: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith _: UIGestureRecognizer) -> Bool { true }
}
