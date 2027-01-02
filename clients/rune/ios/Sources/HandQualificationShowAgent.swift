#if targetEnvironment(simulator)
import UIKit

extension HandSurface {
    /// Shows the agent the pane, draws on it, and reads what comes of that: the pictures have what Metal drew, and the
    /// ink. The simulator has no microphone that talks, so there are no words.
    func showAgent(_ probe: QualificationProbe) async throws {
        try probe.checkpoint("show the agent")
        let agent = ShowAgent.shared
        var outcome: ShowAgent.Outcome?
        var second: ShowAgent.Outcome?
        agent.begin(job { outcome = $0 })
        agent.begin(job { second = $0 })
        guard case .nothing = second, agent.stage == .recording, let over = agent.window else {
            throw NativeFailure.message("A second showing did not leave the first alone.")
        }
        let middle = CGPoint(x: over.bounds.midX, y: over.bounds.midY)
        guard over.hitTest(middle, with: nil) == nil else { throw NativeFailure.message("The strip's window takes touches meant for Phux.") }
        try await Task.sleep(for: .seconds(1))
        let blank = ShowAgentFilm.coarse(UIGraphicsImageRenderer(bounds: bounds).image { _ in })
        let begun = CACurrentMediaTime()
        agent.toggleDrawing()
        probe.note("show agent: the screen stood still after \(Int((CACurrentMediaTime() - begun) * 1000)) ms")
        guard agent.isDrawing, over.hitTest(middle, with: nil) === over else {
            throw NativeFailure.message("The pencil does not take a finger on the screen.")
        }
        over.ink.draw(through: (0...60).map { at in
            let turn = Double(at) / 60 * 2 * .pi
            return CGPoint(x: middle.x - 40 + 90 * cos(turn), y: middle.y - 120 + 50 * sin(turn))
        })
        try await picture("ios-show-agent", probe)
        agent.toggleDrawing()
        agent.discard()
        agent.undoDiscard()
        agent.send()
        try await wait("what was shown", seconds: 90) { outcome != nil }
        guard case let .files(files) = outcome, files.count >= 3, files[1].hasSuffix(".md"),
              let overview = UIImage(contentsOfFile: files[0]), let drawn = UIImage(contentsOfFile: files[2]) else {
            throw NativeFailure.message("A showing brought no files.")
        }
        guard ShowAgentFilm.differs(ShowAgentFilm.coarse(drawn), blank), Self.colours(drawn) > 20 else {
            throw NativeFailure.message("A picture of the screen lacks what Metal drew.")
        }
        probe.note("show agent: \(files.count) files; \(String(decoding: FileManager.default.contents(atPath: files[1]) ?? Data(), as: UTF8.self))")
        try await wait("the strip gone") { agent.window == nil }
        let sheet = UIImageView(image: overview)
        sheet.contentMode = .scaleAspectFit
        sheet.backgroundColor = .black
        sheet.frame = window?.bounds ?? bounds
        window?.addSubview(sheet)
        try await picture("ios-show-agent-sent", probe)
        sheet.removeFromSuperview()
        files.forEach { try? FileManager.default.removeItem(atPath: $0) }
    }

    private func job(_ done: @escaping @MainActor (ShowAgent.Outcome) -> Void) -> ShowAgent.Job {
        ShowAgent.Job(surface: self, places: { [weak self] in self?.named ?? [] }, listens: { true },
                      haptic: { _ in }, waits: { _ in }, done: done)
    }

    /// How many shades the middle of it has. Text has many, and a surface that stayed away has one.
    private static func colours(_ picture: UIImage) -> Int {
        let side = 200
        guard let image = picture.cgImage, let part = image.cropping(to: CGRect(x: 0, y: image.height / 4, width: image.width, height: image.height / 4)) else { return 0 }
        var grey = [UInt8](repeating: 0, count: side * side)
        grey.withUnsafeMutableBytes { bytes in
            let context = CGContext(data: bytes.baseAddress, width: side, height: side, bitsPerComponent: 8, bytesPerRow: side,
                                    space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue)
            context?.draw(part, in: CGRect(x: 0, y: 0, width: side, height: side))
        }
        return Set(grey).count
    }
}
#endif
