#if targetEnvironment(simulator)
import UIKit

extension HandSurface {
    /// Swipes over the terminal switch panes, and typing goes to the pane that has the focus. The panes come from the
    /// app's own split-right, and each pane's word is read before anything is typed there, so the check knows which pane
    /// has the focus. Rightward swipes go to the previous pane, leftward to the next (Window.swipe_pane). Each finger
    /// goes through touch(), which runs finishSwipe() on lift. That is the switch this step proves. The movement is not
    /// proved: touch() calls followSwipe() after each move as touchesMoved does, so touchesMoved's own call is not run here.
    /// The quick second swipe is last, so the cases before it still report if it is red.
    func swipeStep(_ probe: QualificationProbe) async throws {
        let tag = String(UUID().uuidString.prefix(6)).uppercased()
        let a = "PA" + tag, b = "PB" + tag, c = "PC" + tag
        keyboard.qualify("")
        try probe.checkpoint("swipe: pane A")
        try await typeWord(a, "pane A")
        run("split-right")
        try await Task.sleep(for: .milliseconds(600))
        try probe.checkpoint("swipe: pane B")
        try await typeWord(b, "pane B")
        run("split-right")
        try await Task.sleep(for: .milliseconds(600))
        try probe.checkpoint("swipe: pane C")
        try await typeWord(c, "pane C")
        // Starts on C, the last pane made.
        try probe.checkpoint("swipe: clear swipe to the previous pane")
        await swipe(by: 110)
        try await expectPane(b, "pane B after a swipe right")
        try await typeWord("T1" + tag, "a typed word in pane B")
        try probe.checkpoint("swipe: clear swipe to the next pane")
        await swipe(by: -110)
        try await expectPane(c, "pane C after a swipe left")
        try await typeWord("T2" + tag, "a typed word in pane C")
        try probe.checkpoint("swipe: a short swipe changes nothing")
        await swipe(by: 20)
        try await expectPane(c, "pane C after a short swipe")
        try await typeWord("T3" + tag, "a typed word after a short swipe")
        try probe.checkpoint("swipe: a swipe at the first pane changes nothing")
        await swipe(by: 110)
        try await expectPane(b, "pane B on the way to A")
        await swipe(by: 110)
        try await expectPane(a, "pane A on the way back")
        await swipe(by: 110)
        try await expectPane(a, "pane A after a rightward swipe at the first pane")
        try await typeWord("T4" + tag, "a typed word after a swipe at the first pane")
        try probe.checkpoint("swipe: one swipe back returns")
        await swipe(by: -110)
        try await expectPane(b, "pane B after a swipe left")
        await swipe(by: 110)
        try await expectPane(a, "pane A after a swipe back")
        try await typeWord("T5" + tag, "a typed word after a swipe back")
        try probe.checkpoint("swipe: a vertical drag still scrolls")
        await dragVertically(by: 200)
        try await typeWord("T6" + tag, "a typed word after a vertical drag")
        try probe.checkpoint("swipe: a second swipe right, right after the first")
        await swipe(by: -110)
        try await expectPane(b, "pane B before the quick swipes")
        await swipe(by: -110)
        try await expectPane(c, "pane C before the quick swipes")
        await swipe(by: 110)
        await swipe(by: 110)
        try await expectPane(a, "pane A after two quick rightward swipes")
        try await typeWord("T7" + tag, "a typed word after two quick swipes")
    }

    /// Types a word into the pane that has the focus, and waits for it there.
    private func typeWord(_ word: String, _ what: String) async throws {
        keyboard.qualify("echo \(word)")
        try await until("\(what) to show its word") { try await self.wordAboveCaret() } is: { $0 == word }
    }

    /// Waits until the pane with this word has the focus: its word is the line above the caret.
    private func expectPane(_ word: String, _ what: String) async throws {
        try await until("\(what) to have the focus") { try await self.wordAboveCaret() } is: { $0 == word }
    }

    /// A finger that pulls horizontally by `dx` points, from the middle of the pane. Positive is rightward.
    private func swipe(by dx: CGFloat) async {
        let y = aboveCaret().y
        let x = bounds.midX
        await touch((0...12).map { CGPoint(x: x + dx * CGFloat($0) / 12, y: y) })
    }

    /// A finger that pulls vertically by `dy` points, from the middle of the pane, and so scrolls.
    private func dragVertically(by dy: CGFloat) async {
        let y = aboveCaret().y
        let x = bounds.midX
        await touch((0...12).map { CGPoint(x: x, y: y + dy * CGFloat($0) / 12) })
    }
}
#endif
