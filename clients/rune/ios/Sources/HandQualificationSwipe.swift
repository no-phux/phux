#if targetEnvironment(simulator)
import UIKit

extension HandSurface {
    /// Swipes over the terminal switch panes, and typing goes to the pane that has the focus. Three new panes, made by
    /// the app's own split-right, and each is filled first ("seq 60; echo WORD") so the caret is at the bottom. Each
    /// pane's last typed word is kept here, and a pane has the focus when its last word is the line above the caret.
    /// Rightward swipes go to the previous pane and leftward to the next (Window.swipe_pane). They wrap round the whole
    /// frame, so no case swipes past the new panes. Each finger goes through touch(), which runs finishSwipe() on lift:
    /// that is the switch this step proves. The movement is not proved: touch() calls followSwipe() after each move, but
    /// touchesMoved's own call is not run here. The quick second swipe is last, so the cases before it still report.
    func swipeStep(_ probe: QualificationProbe) async throws {
        let tag = String(UUID().uuidString.prefix(6)).uppercased()
        var last = ["", "", ""]
        func typeWord(_ pane: Int, _ word: String, _ what: String, fill: Bool = false) async throws {
            keyboard.qualify(fill ? "seq 60; echo \(word)" : "echo \(word)")
            last[pane] = word
            try await until("\(what) to show its word") { try await self.wordAboveCaret() } is: { $0 == word }
        }
        func expect(_ pane: Int, _ what: String) async throws {
            let word = last[pane]
            try await until("\(what) to have the focus") { try await self.wordAboveCaret() } is: { $0 == word }
        }
        keyboard.qualify("")
        for pane in 0..<3 {
            try probe.checkpoint("swipe: make pane \(pane + 1)")
            run("split-right")
            try await Task.sleep(for: .milliseconds(600))
            try await typeWord(pane, "FILL\(pane)" + tag, "new pane \(pane + 1)", fill: true)
        }
        // Starts on the third new pane, the last one made.
        try probe.checkpoint("swipe: clear swipe to the previous pane")
        await swipe(by: 110)
        try await expect(1, "pane 2 after a swipe right")
        try await typeWord(1, "T1" + tag, "a typed word in pane 2")
        try probe.checkpoint("swipe: clear swipe to the next pane")
        await swipe(by: -110)
        try await expect(2, "pane 3 after a swipe left")
        try await typeWord(2, "T2" + tag, "a typed word in pane 3")
        try probe.checkpoint("swipe: a short swipe changes nothing")
        await swipe(by: 20)
        try await expect(2, "pane 3 after a short swipe")
        try await typeWord(2, "T3" + tag, "a typed word after a short swipe")
        try probe.checkpoint("swipe: a second swipe right, right after the first")
        await swipe(by: 110)
        await swipe(by: 110)
        try await expect(0, "pane 1 after two quick rightward swipes")
        try await typeWord(0, "T4" + tag, "a typed word after two quick swipes")
    }

    /// A finger that pulls horizontally by `dx` points, from the middle of the pane. Positive is rightward.
    private func swipe(by dx: CGFloat) async {
        let y = aboveCaret().y
        let x = bounds.midX
        await touch((0...12).map { CGPoint(x: x + dx * CGFloat($0) / 12, y: y) })
    }
}
#endif
