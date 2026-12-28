import UIKit
import CoreText

@MainActor
final class BloodGrid: UIView {
    var onResize: ((Int, Int, Int, Int) -> Void)? {
        didSet { lastSize = nil; setNeedsLayout() }
    }
    var onTap: (() -> Void)?
    var onScroll: ((Int, Int, Int) -> Void)?

    private typealias Cell = BloodGridFrame.Cell
    private var lines = [[Cell]]()
    private var columns = 0
    private var cursor = 0
    private var shape = 0
    private var pointSize: CGFloat = 12
    private var pinchStart: CGFloat = 12
    private var painter = BloodPainter(size: 12, scale: 1)
    private var lastSize: (Int, Int, Int, Int)?
    private var scrollOrigin = CGPoint.zero

    override init(frame: CGRect) {
        super.init(frame: frame)
        isOpaque = true
        clipsToBounds = true
        backgroundColor = BloodPainter.paper
        contentMode = .redraw
        isAccessibilityElement = true
        accessibilityLabel = "Terminal"
        accessibilityTraits = [.button, .updatesFrequently]
        accessibilityHint = "Double-tap to type. Swipe with three fingers to scroll."
        addGestureRecognizer(UITapGestureRecognizer(target: self, action: #selector(tapped)))
        addGestureRecognizer(UIPinchGestureRecognizer(target: self, action: #selector(pinched)))
        let pan = UIPanGestureRecognizer(target: self, action: #selector(scrolled))
        pan.maximumNumberOfTouches = 1
        pan.allowedScrollTypesMask = .all
        addGestureRecognizer(pan)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override func layoutSubviews() {
        super.layoutSubviews()
        guard bounds.width > 0, bounds.height > 0 else { return }
        let scale = max(1, contentScaleFactor)
        if painter.scale != scale || painter.size != pointSize {
            painter = BloodPainter(size: pointSize, scale: scale)
            setNeedsDisplay()
        }
        let cols = max(1, Int(bounds.width / painter.width))
        let rows = max(1, Int(bounds.height / painter.height))
        let w = Int((painter.width * scale).rounded()), h = Int((painter.height * scale).rounded())
        let size = (cols, rows, w, h)
        if let lastSize, lastSize == size { return }
        lastSize = size
        onResize?(cols, rows, w, h)
    }

    @discardableResult
    func apply(_ data: Data) -> Bool {
        guard let frame = BloodGridFrame(data) else { return false }
        if columns != frame.cols || lines.count != frame.rows {
            columns = frame.cols
            lines = Array(repeating: [], count: frame.rows)
            setNeedsDisplay()
        } else if cursor > 0 {
            invalidate(row: (cursor - 1) / columns)
        }
        for (y, cells) in frame.changed {
            lines[y] = cells
            invalidate(row: y)
        }
        cursor = frame.cursor
        shape = frame.shape
        if cursor > 0 { invalidate(row: (cursor - 1) / columns) }
        return true
    }

    private func invalidate(row: Int) {
        setNeedsDisplay(CGRect(x: 0, y: CGFloat(row) * painter.height,
                               width: bounds.width, height: painter.height))
    }

    override func draw(_ rect: CGRect) {
        guard let context = UIGraphicsGetCurrentContext() else { return }
        BloodPainter.paper.setFill()
        context.fill(rect)
        let first = max(0, Int(rect.minY / painter.height))
        let end = min(lines.count, Int(ceil(rect.maxY / painter.height)))
        guard first < end else { return }
        context.textMatrix = .identity
        for y in first..<end {
            let x = cursor - 1 - y * columns
            painter.draw(lines[y], row: y, cursor: x, shape: shape, in: context)
        }
    }

    @objc private func tapped() { onTap?() }

    @objc private func pinched(_ pinch: UIPinchGestureRecognizer) {
        if pinch.state == .began { pinchStart = pointSize }
        let size = min(32, max(7, (pinchStart * pinch.scale).rounded()))
        pointSize = pinch.state == .cancelled ? pinchStart : size
        setNeedsLayout()
    }

    @objc private func scrolled(_ pan: UIPanGestureRecognizer) {
        let delta = pan.translation(in: self)
        if pan.state == .began {
            let point = pan.location(in: self)
            scrollOrigin = CGPoint(x: point.x - delta.x, y: point.y - delta.y)
        }
        guard pan.state != .cancelled, pan.state != .failed else { return }
        let steps = Int(delta.y / painter.height)
        guard steps != 0 else { return }
        pan.setTranslation(CGPoint(x: 0, y: delta.y - CGFloat(steps) * painter.height), in: self)
        let col = min(columns, 1 + Int(max(0, scrollOrigin.x) / painter.width))
        let row = min(lines.count, 1 + Int(max(0, scrollOrigin.y) / painter.height))
        if col > 0, row > 0 { onScroll?(col, row, steps) }
    }

    var visibleText: String {
        lines.map { row in
            var text = row.map(\.visibleText).joined()
            while text.last == " " { text.removeLast() }
            return text
        }.joined(separator: "\n")
    }

    override var accessibilityValue: String? {
        get { visibleText }
        set { super.accessibilityValue = newValue }
    }

    override func accessibilityActivate() -> Bool {
        guard let onTap else { return false }
        onTap()
        return true
    }

    override func accessibilityScroll(_ direction: UIAccessibilityScrollDirection) -> Bool {
        guard let onScroll, columns > 0, direction == .up || direction == .down else { return false }
        let steps = max(1, lines.count - 2)
        onScroll(1 + columns / 2, 1 + lines.count / 2, direction == .up ? steps : -steps)
        UIAccessibility.post(notification: .pageScrolled, argument: nil)
        return true
    }
}

@MainActor
private final class BloodPainter {
    typealias Cell = BloodGridFrame.Cell
    let size, scale, width, height: CGFloat
    private let fonts: [UIFont]
    private var glyphs = [[String: CTLine]](repeating: [:], count: 4)

    init(size: CGFloat, scale: CGFloat) {
        self.size = size
        self.scale = scale
        let font = UIFont.monospacedSystemFont(ofSize: size, weight: .regular)
        let bold = UIFont.monospacedSystemFont(ofSize: size, weight: .bold)
        fonts = [font, bold] + [font, bold].map {
            let descriptor = $0.fontDescriptor
            return UIFont(descriptor: descriptor.withSymbolicTraits(descriptor.symbolicTraits.union(.traitItalic))
                          ?? descriptor, size: size)
        }
        width = (("M" as NSString).size(withAttributes: [.font: font]).width * scale).rounded() / scale
        height = ceil(size * 1.35 * scale) / scale
    }

    static let paper = rgb(0x111111), ink = rgb(0xe6e6e6)
    private static let ansi: [UIColor] = {
        var colors = [0x1f1f1f, 0xf2777a, 0x8fcf7f, 0xe6c15c, 0x6cb0f5, 0xcf9bea, 0x5fcfcf, 0xcfcfcf,
                      0x7f7f7f, 0xff9a9c, 0xaee5a0, 0xffdc80, 0x93c8ff, 0xe2b8f7, 0x85e4e4, 0xffffff]
        let levels = [0, 95, 135, 175, 215, 255]
        for r in levels {
            for g in levels {
                for b in levels { colors.append(r << 16 | g << 8 | b) }
            }
        }
        for n in 0..<24 { colors.append((8 + n * 10) * 0x010101) }
        return colors.map { rgb(UInt32($0)) }
    }()

    private static func rgb(_ raw: UInt32) -> UIColor {
        UIColor(red: CGFloat(raw >> 16 & 255) / 255, green: CGFloat(raw >> 8 & 255) / 255,
                blue: CGFloat(raw & 255) / 255, alpha: 1)
    }

    private func color(_ raw: UInt32, default fallback: UIColor) -> UIColor {
        switch raw >> 24 {
        case 0: return fallback
        case 3: return Self.rgb(raw)
        default: return Self.ansi[Int(raw & 255)]
        }
    }

    func draw(_ cells: [Cell], row: Int, cursor: Int, shape: Int, in ctx: CGContext) {
        let top = CGFloat(row) * height
        ctx.saveGState()
        defer { ctx.restoreGState() }
        ctx.translateBy(x: 0, y: top)
        ctx.clip(to: CGRect(x: 0, y: 0, width: CGFloat(cells.count) * width, height: height))
        drawBackgrounds(cells, in: ctx)
        for (x, cell) in cells.enumerated() {
            let left = CGFloat(x) * width
            if x == cursor { drawCursor(shape, at: left, in: ctx) }
            let text = cell.visibleText
            if text.isEmpty || (text == " " && cell.marks < 128) { continue }
            let wide = x + 1 < cells.count && cells[x + 1].text.isEmpty
            let box = CGRect(x: left, y: 0, width: wide ? width * 2 : width, height: height)
            let blockCursor = x == cursor && shape < 3
            drawForeground(cell, text: text, box: box, blockCursor: blockCursor, in: ctx)
        }
    }

    // Paint every background first so the trailing cell can't erase a wide glyph.
    private func drawBackgrounds(_ cells: [Cell], in ctx: CGContext) {
        ctx.setShouldAntialias(false)
        for (x, cell) in cells.enumerated() {
            let reverse = cell.marks & 32 != 0
            if !reverse && cell.background == 0 { continue }
            let paper = reverse ? color(cell.foreground, default: Self.ink)
                                : color(cell.background, default: Self.paper)
            ctx.setFillColor(paper.cgColor)
            ctx.fill(CGRect(x: CGFloat(x) * width, y: 0, width: width, height: height))
        }
        ctx.setShouldAntialias(true)
    }

    private func drawCursor(_ shape: Int, at left: CGFloat, in ctx: CGContext) {
        let w = shape >= 5 ? 2 : width
        let h = (3...4).contains(shape) ? 2 : height
        ctx.setFillColor(Self.ink.cgColor)
        ctx.fill(CGRect(x: left, y: height - h, width: w, height: h))
    }

    private func drawForeground(_ cell: Cell, text: String, box: CGRect,
                                blockCursor: Bool, in ctx: CGContext) {
        let reverse = cell.marks & 32 != 0
        let ink = reverse ? color(cell.background, default: Self.paper)
                          : color(cell.foreground, default: Self.ink)
        ctx.setFillColor((blockCursor ? Self.paper : ink).cgColor)
        ctx.setAlpha(!blockCursor && cell.marks & 2 != 0 ? 0.6 : 1)
        if text != " " { drawGlyph(text, marks: cell.marks, box: box, in: ctx) }
        if !blockCursor { decorate(cell, ink: ink, box: box, in: ctx) }
        ctx.setAlpha(1)
    }

    private func drawGlyph(_ text: String, marks: UInt32, box: CGRect, in ctx: CGContext) {
        if let arms = Self.arms[text] {
            let x = box.midX - 0.5, y = box.midY - 0.5
            if arms & 1 != 0 { ctx.fill(CGRect(x: x, y: 0, width: 1, height: y + 1)) }
            if arms & 2 != 0 { ctx.fill(CGRect(x: x, y: y, width: box.maxX - x, height: 1)) }
            if arms & 4 != 0 { ctx.fill(CGRect(x: x, y: y, width: 1, height: height - y)) }
            if arms & 8 != 0 { ctx.fill(CGRect(x: box.minX, y: y, width: x + 1 - box.minX, height: 1)) }
            return
        }
        if let block = Self.blocks[text] {
            ctx.fill(block.applying(CGAffineTransform(scaleX: box.width / 8, y: height / 8))
                .offsetBy(dx: box.minX, dy: 0))
            return
        }
        let style = Int(marks & 1 | (marks & 4) >> 1)
        let font = fonts[style]
        let line: CTLine
        if let cached = glyphs[style][text] {
            line = cached
        } else {
            let fromContext = NSAttributedString.Key(kCTForegroundColorFromContextAttributeName as String)
            line = CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: [
                .font: font, fromContext: true, .ligature: 0
            ]))
            if glyphs[style].count < 512 { glyphs[style][text] = line }
        }
        let advance = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
        let baseline = ((height - font.lineHeight) / 2 + font.ascender)
        ctx.saveGState()
        ctx.translateBy(x: box.minX, y: (baseline * scale).rounded() / scale)
        ctx.scaleBy(x: box.width / max(box.width, advance), y: -1)
        ctx.textPosition = .zero
        CTLineDraw(line, ctx)
        ctx.restoreGState()
    }

    private static let arms = ["─": 10, "│": 5, "┌": 6, "┐": 12, "└": 3, "┘": 9, "├": 7,
                               "┤": 13, "┬": 14, "┴": 11, "┼": 15, "╴": 8, "╵": 1, "╶": 2, "╷": 4]
    private static let blocks: [String: CGRect] = {
        var blocks = ["█": CGRect(x: 0, y: 0, width: 8, height: 8),
                      "▀": CGRect(x: 0, y: 0, width: 8, height: 4),
                      "▐": CGRect(x: 4, y: 0, width: 4, height: 8),
                      "▔": CGRect(x: 0, y: 0, width: 8, height: 1),
                      "▕": CGRect(x: 7, y: 0, width: 1, height: 8)]
        for (i, glyph) in "▁▂▃▄▅▆▇".enumerated() {
            blocks[String(glyph)] = CGRect(x: 0, y: 7 - i, width: 8, height: i + 1)
        }
        for (i, glyph) in "▏▎▍▌▋▊▉".enumerated() {
            blocks[String(glyph)] = CGRect(x: 0, y: 0, width: i + 1, height: 8)
        }
        return blocks
    }()

    private func decorate(_ cell: Cell, ink: UIColor, box: CGRect, in ctx: CGContext) {
        func line(_ y: CGFloat) { ctx.fill(CGRect(x: box.minX, y: y, width: box.width, height: 1)) }
        if cell.marks & 128 != 0 { line(height / 2) }
        if cell.marks & 512 != 0 { line(0) }
        let kind = cell.marks >> 16
        guard kind > 0 else { return }
        ctx.setFillColor(color(cell.underline, default: ink).cgColor)
        if kind <= 2 {
            line(height - 2)
            if kind == 2 { line(height - 4) }
            return
        }
        let length: CGFloat = kind == 5 ? 4 : (kind == 4 ? 1 : 2)
        let period = length + 2
        var x = box.minX - box.minX.truncatingRemainder(dividingBy: period)
        while x < box.maxX {
            ctx.fill(box.intersection(CGRect(x: x, y: height - 2, width: length, height: 1)))
            if kind == 3 {
                ctx.fill(box.intersection(CGRect(x: x + length, y: height - 3, width: 2, height: 1)))
            }
            x += period
        }
    }
}
