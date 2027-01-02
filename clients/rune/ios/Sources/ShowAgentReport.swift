import UIKit

/// Turns a showing into files that an agent reads: an overview of numbered pictures, notes with what was said and
/// done when, and the pictures themselves with the ink on them. Their names are lost on the way, so everything goes by
/// number: each picture carries its own, and the notes say which file it is.
struct ShowAgentReport: Sendable {
    let moments: [ShownMoment]
    let words: [ShownWords]
    let touches: [ShownTouch]
    /// Why there are no words.
    let silence: String?
    let length: TimeInterval
    let phone: [String]

    /// As many files as one order may bring, less the overview and the notes.
    private static let mostPictures = 8
    /// The bar with the number above each picture, in pixels.
    private static let bar: CGFloat = 72

    /// One that was chosen, with its number in the overview and its place among the files if it is one.
    struct Shown {
        let number: Int
        let moment: ShownMoment
        let file: Int?
    }

    /// Everything that was drawn on is there. The rest is spread over the time.
    func chosen() -> [Shown] {
        var order = moments.filter { $0.why == .ink }
        var rest = moments.filter { $0.why != .ink }
        let budget = min(12, max(6, 6 + Int(length - 40) / 10))
        while order.count < budget, !rest.isEmpty {
            // The one that is furthest in time from all that are in.
            let distance = { (one: ShownMoment) in order.map { abs($0.at - one.at) }.min() ?? -one.at }
            guard let next = rest.indices.max(by: { distance(rest[$0]) < distance(rest[$1]) }) else { break }
            order.append(rest.remove(at: next))
        }
        let whole = Set(order.prefix(Self.mostPictures).map(\.file))
        var file = 2
        return order.sorted { $0.at < $1.at }.enumerated().map { at, moment in
            guard whole.contains(moment.file) else { return Shown(number: at + 1, moment: moment, file: nil) }
            file += 1
            return Shown(number: at + 1, moment: moment, file: file)
        }
    }

    /// The paths, in the order they are to be sent. Nil when there is no picture, or no room for one.
    func write() -> [String]? {
        let all = chosen()
        let mark = UUID().uuidString.prefix(8).lowercased()
        var paths: [String] = []
        func keep(_ data: Data?, _ name: String) -> Bool {
            let file = FileManager.default.temporaryDirectory.appending(path: name)
            guard let data, data.count <= Attachments.maximumBytes,
                  (try? data.write(to: file, options: [.atomic, .completeFileProtection])) != nil else { return false }
            paths.append(file.path)
            return true
        }
        var kept = !all.isEmpty && keep(overview(all), "overview-\(mark).jpg") && keep(Data(notes(all).utf8), "notes-\(mark).md")
        for one in all where one.file != nil && kept {
            kept = autoreleasepool { keep(whole(one), "picture-\(one.number)-\(mark).jpg") }
        }
        if kept { return paths }
        paths.forEach { try? FileManager.default.removeItem(atPath: $0) }
        return nil
    }

    // MARK: Pictures

    private static func renderer(_ size: CGSize) -> UIGraphicsImageRenderer {
        let format = UIGraphicsImageRendererFormat()
        (format.scale, format.opaque, format.preferredRange) = (1, true, .standard)
        return UIGraphicsImageRenderer(size: size, format: format)
    }

    private func caption(_ one: Shown) -> String {
        "\(one.number)  ·  \(Self.clock(one.moment.at))" + (one.moment.why == .ink ? "  ·  drawn on" : "")
    }

    private func draw(_ text: String, in bar: CGRect, size: CGFloat) {
        UIColor(white: 0.11, alpha: 1).setFill()
        UIRectFill(bar)
        let words = NSAttributedString(string: text, attributes: [.font: UIFont.systemFont(ofSize: size, weight: .semibold), .foregroundColor: UIColor.white])
        words.draw(at: CGPoint(x: bar.minX + size / 2, y: bar.midY - words.size().height / 2))
    }

    /// The screen with its ink, in `frame`.
    private func draw(_ moment: ShownMoment, in frame: CGRect, _ context: CGContext) {
        UIImage(contentsOfFile: moment.file.path)?.draw(in: frame)
        guard !moment.strokes.isEmpty, moment.size.width > 0 else { return }
        context.saveGState()
        defer { context.restoreGState() }
        context.clip(to: frame)
        context.translateBy(x: frame.minX, y: frame.minY)
        context.scaleBy(x: frame.width / moment.size.width, y: frame.height / moment.size.height)
        context.setFillColor(InkView.red.cgColor)
        for stroke in moment.strokes {
            var trace = InkTrace()
            trace.append(stroke)
            context.addPath(InkTrace.path(trace.outline))
            context.fillPath(using: .winding)
        }
    }

    private func whole(_ one: Shown) -> Data? {
        guard let size = UIImage(contentsOfFile: one.moment.file.path)?.size else { return nil }
        let picture = Self.renderer(CGSize(width: size.width, height: size.height + Self.bar)).image { context in
            draw(caption(one), in: CGRect(x: 0, y: 0, width: size.width, height: Self.bar), size: 34)
            draw(one.moment, in: CGRect(x: 0, y: Self.bar, width: size.width, height: size.height), context.cgContext)
        }
        return picture.jpegData(compressionQuality: 0.9)
    }

    private func overview(_ all: [Shown]) -> Data? {
        // About as wide as an agent sees a picture without it being made smaller.
        let wide = all.contains { $0.moment.size.width > $0.moment.size.height * 0.7 }
        let columns = min(all.count, wide ? 2 : 4)
        let (gap, bar): (CGFloat, CGFloat) = (12, 40)
        let cell: CGFloat = wide ? 764 : 376
        var frames: [CGRect] = []
        var top = gap
        for start in stride(from: 0, to: all.count, by: columns) {
            let row = all[start..<min(start + columns, all.count)]
            let heights = row.map { ($0.moment.size.height * cell / max($0.moment.size.width, 1)).rounded() }
            for (at, height) in heights.enumerated() {
                frames.append(CGRect(x: gap + CGFloat(at) * (cell + gap), y: top + bar, width: cell, height: height))
            }
            top += bar + (heights.max() ?? 0) + gap
        }
        let size = CGSize(width: gap + CGFloat(columns) * (cell + gap), height: top)
        let sheet = Self.renderer(size).image { context in
            UIColor(white: 0.25, alpha: 1).setFill()
            context.fill(CGRect(origin: .zero, size: size))
            for (one, frame) in zip(all, frames) {
                autoreleasepool {
                    draw(caption(one), in: CGRect(x: frame.minX, y: frame.minY - bar, width: frame.width, height: bar), size: 20)
                    draw(one.moment, in: frame, context.cgContext)
                }
            }
        }
        return sheet.jpegData(compressionQuality: 0.88)
    }

    // MARK: Notes

    func notes(_ all: [Shown]) -> String {
        var lines = ["# Shown on the phone", ""]
        lines.append("Somebody showed you Phux on their phone for \(Self.clock(length)). What they drew is red"
            + (words.isEmpty ? "." : ", and their words say what they want."))
        lines += ["", "The files were handed over in this order. Their names mean nothing, so go by the order and by the number on each picture.", ""]
        lines.append("1. The overview: every picture, small, with its number and time.")
        lines.append("2. These notes.")
        for one in all { if let file = one.file { lines.append("\(file). Picture \(one.number), full size.") } }
        lines += ["", "## Phone", ""] + phone.map { "- \($0)" }
        lines.append("- Positions are in points from the top left of the screen. "
            + "A full picture has a bar of \(Int(Self.bar)) pixels above the screen with its number.")
        lines += ["", "## What happened", ""]
        if let silence, words.isEmpty { lines.append("There are no words: \(silence)") ; lines.append("") }
        lines += happened(all).map { "- \(Self.clock($0.at)) \($0.text)" }
        return lines.joined(separator: "\n") + "\n"
    }

    private func happened(_ all: [Shown]) -> [(at: TimeInterval, text: String)] {
        var lines = words.map { said in
            let shown = all.last { $0.moment.at <= said.at + 0.5 }
            return (at: said.at, text: "Said: “\(said.text)”" + (shown.map { " (picture \($0.number))" } ?? ""))
        }
        lines += touches.map { (at: $0.at, text: Self.told($0)) }
        lines += all.map { (at: $0.moment.at, text: Self.told($0)) }
        // Of two at one time the first stays first.
        return lines.enumerated().sorted { ($0.element.at, $0.offset) < ($1.element.at, $1.offset) }.map(\.element)
    }

    private static func told(_ touch: ShownTouch) -> String {
        let on = touch.on.map { " “\(short($0))”" } ?? ""
        if touch.isTap { return "Tapped\(on) at \(point(touch.from))" }
        return "Dragged from\(on) \(point(touch.from)) to \(point(touch.to))"
    }

    private static func told(_ one: Shown) -> String {
        guard one.moment.why == .ink, let box = box(one.moment.strokes) else { return "Picture \(one.number)" }
        let near = one.moment.around.isEmpty ? "" : ", at " + one.moment.around.map { "“\(short($0))”" }.joined(separator: ", ")
        return "**Drew on picture \(one.number)** from \(point(box.origin)) to \(point(CGPoint(x: box.maxX, y: box.maxY)))\(near)"
    }

    /// Where the ink is.
    static func box(_ strokes: [[InkSample]]) -> CGRect? {
        let all = strokes.joined().map(\.point)
        guard let (left, right) = ends(all.map(\.x)), let (top, bottom) = ends(all.map(\.y)) else { return nil }
        // A dot has a place too.
        return CGRect(x: left, y: top, width: max(1, right - left), height: max(1, bottom - top))
    }

    private static func ends(_ all: [CGFloat]) -> (CGFloat, CGFloat)? {
        guard let least = all.min(), let most = all.max() else { return nil }
        return (least, most)
    }

    private static func point(_ at: CGPoint) -> String { "(\(Int(at.x)), \(Int(at.y)))" }

    private static func short(_ name: String) -> String {
        let line = name.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        return line.count > 80 ? line.prefix(80) + "…" : line
    }

    private static func clock(_ time: TimeInterval) -> String {
        let seconds = max(0, Int(time))
        return "\(seconds / 60):" + (seconds % 60 < 10 ? "0" : "") + "\(seconds % 60)"
    }
}
