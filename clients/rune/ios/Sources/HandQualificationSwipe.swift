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
            // PS1 is emptied, so the caret stays in column 0 after each command. aboveCaret() takes the column right of
            // the caret's own, and a prompt of "bash-3.2$ " would leave the finger on nothing.
            keyboard.qualify(fill ? "PS1=; seq 60; echo \(word)" : "echo \(word)")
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
            // The old pane first gets an empty prompt, so its caret stands in column 0. A new pane's prompt moves the caret
            // right, whatever the shell says before it. Nothing is typed until then, and a refused split is named.
            let old = "OLD\(pane)" + tag
            keyboard.qualify("PS1=; echo \(old)")
            try await until("the old pane to show \(old)") { try await self.wordAboveCaret() } is: { $0 == old }
            if pane > 0 { last[pane - 1] = old }
            let left = aboveCaret().x
            run("split-right")
            if pane == 1 {
                try await typeRightAfterSplit(pane, "FILL\(pane)" + tag)
                last[pane] = "FILL\(pane)" + tag
            } else {
                try await wait("the prompt of new pane \(pane + 1)") { self.aboveCaret().x > left }
                try await typeWord(pane, "FILL\(pane)" + tag, "new pane \(pane + 1)", fill: true)
            }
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
        // A program that takes the mouse, as Claude does full-screen (1000, 1002, 1003, 1006). A cat in the pane writes
        // what it gets to a file. A vertical drag arrives as wheel turns and the pane stays; a sideways one switches to
        // the previous pane and sends the program no wheel turn. Modes come off again before anything reads the file,
        // since a tap in a mouse-tracking pane goes to the program. The wheel count cannot tell a sideways turn apart from
        // a vertical one; the switch is checked by the pane's word.
        try probe.checkpoint("swipe: vertical drag in a pane that takes the mouse")
        // It says when it starts, and takes the mouse eight seconds later: the tap that reads that word has to be the shell's.
        // The word and the sleep are one program: the sh of a Mac sometimes says "child setpgid: Operation not permitted"
        // when it starts one, and that may not come below the word.
        let ready = "MOUSE" + tag
        keyboard.qualify("f=$(mktemp); (echo \(ready); sleep 8); printf '\\033[?1000h\\033[?1002h\\033[?1003h\\033[?1006h'; stty raw -echo; perl -e 'alarm 12; exec \"cat\"' > \"$f\"; stty sane")
        try await until("the program that takes the mouse to start") { try await self.wordAboveCaret() } is: { $0 == ready }
        try await Task.sleep(for: .seconds(9))
        await swipeVertically(by: -120)
        try probe.checkpoint("swipe: sideways drag in a pane that takes the mouse")
        await swipe(by: 110)
        try await expect(1, "pane 2 after a sideways drag over a program that takes the mouse")
        try probe.checkpoint("swipe: modes off, then the wheel count")
        try await Task.sleep(for: .seconds(12))
        await swipe(by: -110)
        // A switch takes a moment. Typing at once could reach pane 2, where $f is empty, and the count would be wrong.
        // expect() is not used here: its tap would go to the program.
        try await Task.sleep(for: .seconds(1))
        keyboard.qualify("printf '\\033[?1000l\\033[?1002l\\033[?1003l\\033[?1006l'; n=$(LC_ALL=C grep -a -o '<6[45];' \"$f\" | wc -l); rm -f \"$f\"; echo WHEELS$((n))")
        try await until("the wheel turns the program got") { try await self.wordAboveCaret() } is: {
            $0.hasPrefix("WHEELS") && $0 != "WHEELS0"
        }
        try probe.checkpoint("swipe: a second swipe right, right after the first")
        await swipe(by: 110)
        await swipe(by: 110)
        try await expect(0, "pane 1 after two quick rightward swipes")
        try await typeWord(0, "T4" + tag, "a typed word after two quick swipes")
    }

    /// A finger that pulls vertically by `dy` points, from the middle of the pane.
    private func swipeVertically(by dy: CGFloat) async {
        let y = aboveCaret().y
        let x = bounds.midX
        await touch((0...12).map { CGPoint(x: x, y: y + dy * CGFloat($0) / 12) })
    }

    /// Types into the new pane right after its split, with no wait for it to show. One frame passes first, so the split is
    /// under way and not yet shown. The text must still reach the new pane, and the keyboard must stay up until it is there.
    private func typeRightAfterSplit(_ pane: Int, _ word: String) async throws {
        try await Task.sleep(for: .milliseconds(16))
        let wasUp = keyboard.isUp
        keyboard.qualify("PS1=; seq 60; echo \(word)")
        var seen = ""
        for _ in 0..<8 {
            seen = try await wordAboveCaret()
            if seen == word { break }
            try await Task.sleep(for: .milliseconds(500))
        }
        guard seen == word else {
            throw NativeFailure.message("What was typed right after a split did not reach the new pane \(pane + 1): last line \(screenLine(seen))")
        }
        guard wasUp, keyboard.isUp else {
            throw NativeFailure.message("The keyboard went away between the split of pane \(pane + 1) and its new pane")
        }
    }

    /// A finger that pulls horizontally by `dx` points, from the middle of the pane. Positive is rightward.
    private func swipe(by dx: CGFloat) async {
        let y = aboveCaret().y
        let x = bounds.midX
        await touch((0...12).map { CGPoint(x: x + dx * CGFloat($0) / 12, y: y) })
    }
}
#endif
