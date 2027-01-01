#if targetEnvironment(simulator)
import UIKit

extension HandSurface {
    /// Two fingers change the size of the text, and moved down together they scroll. The shell says how many columns it
    /// has, before and after. Real touches cannot be made here, so this gives the steps that UIKit's recogniser gives.
    func pinchStep(_ probe: QualificationProbe) async throws {
        func columns(_ what: String) async throws -> Int {
            let tag = String(UUID().uuidString.prefix(4)).uppercased()
            // The shell waits, or zsh, which hears of a new size late, puts a % of its own below the answer. The empty
            // line is for a shell that took the new size while this was typed: the answer stood behind the question.
            keyboard.qualify("PS1=; echo; echo \(tag)X$(tput cols); read x")
            let line = try await until("the columns \(what)") { try await self.wordAboveCaret() } is: {
                $0.hasPrefix(tag + "X") && Int($0.dropFirst(5)) != nil
            }
            keyboard.qualify("")
            return Int(line.dropFirst(5)) ?? 0
        }
        // The new size goes to the computer and from there to the shell, so the first answer can still be the old one.
        func columns(_ what: String, other than: Int) async throws -> Int {
            for _ in 0..<4 {
                let now = try await columns(what)
                if now != than { return now }
                try await Task.sleep(for: .seconds(1))
            }
            return than
        }
        try probe.checkpoint("pinch: the columns before")
        let before = try await columns("before two fingers")
        try probe.checkpoint("pinch: two fingers apart, moved down")
        guard await twoFingers(to: 1.5, down: 60) else { throw NativeFailure.message("Two fingers over a terminal did nothing") }
        let larger = try await columns("after two fingers went apart", other: before)
        guard larger < before else { throw NativeFailure.message("Two fingers apart left \(larger) columns of \(before)") }
        try probe.checkpoint("pinch: two fingers together")
        _ = await twoFingers(to: CGFloat(larger) / CGFloat(before), down: 0)
        let after = try await columns("after two fingers came together", other: larger)
        guard after > larger else { throw NativeFailure.message("Two fingers together left \(after) columns of \(larger)") }
    }

    private func twoFingers(to scale: CGFloat, down: CGFloat) async -> Bool {
        let at = CGPoint(x: bounds.midX, y: aboveCaret().y)
        guard phux_native_pane_at(handle, Float(at.x), Float(at.y)), pinched(.began, at: at) else { return false }
        for step in 1...12 {
            let part = CGFloat(step) / 12
            pinched(.moved(by: 1 + (scale - 1) * part, down: down / 12), at: CGPoint(x: at.x, y: at.y + down * part))
            try? await Task.sleep(for: .milliseconds(16))
        }
        return pinched(.ended, at: CGPoint(x: at.x, y: at.y + down))
    }
}
#endif
