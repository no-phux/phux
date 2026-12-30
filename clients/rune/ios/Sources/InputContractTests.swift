import UIKit

#if targetEnvironment(simulator)

// App-internal qualification probe: no XCTest dependency in the shipped host.
@MainActor
enum InputContractTests {
    private struct Failure: Error, CustomStringConvertible {
        let description: String
    }

    private static func require(_ value: @autoclosure () -> Bool, _ message: String) throws {
        if !value() { throw Failure(description: message) }
    }

    @MainActor
    private final class Fixture {
        let input = PhoneInput()
        var snapshot: [String: Any]
        var operations: [[String: Any]] = []
        var reject = false

        init(kind: String = "field", text: String = "abc", anchor: Int = 3,
             focus: Int = 3, multiline: Bool = false) throws {
            snapshot = ["token":UInt64(7), "revision":UInt64(0), "kind":kind,
                "text":text, "anchor":anchor, "focus":focus,
                "multiline":multiline, "wanted":true]
            input.send = { [weak self] operation, context in
                self?.reply(operation, context: context)
            }
            try synchronize()
        }

        /// The operations in short, such as "text ls" and "key Enter".
        var sent: [String] {
            operations.map { "\($0["op"] ?? "") \($0["text"] ?? $0["name"] ?? "")" }
        }

        func synchronize() throws {
            guard let context = InputContext(snapshot) else {
                throw Failure(description:"Input fixture produced an invalid snapshot.")
            }
            input.synchronize(context)
        }

        private func reply(_ operation: [String: Any], context: InputContext) -> [String: Any] {
            operations.append(operation.merging(["revision":context.revision]) { _, new in new })
            if reject { return ["accepted":false, "input":snapshot, "error":"Rejected edit"] }
            if operation["op"] as? String == "replace" {
                snapshot["text"] = operation["text"]
                snapshot["anchor"] = operation["anchor"]
                snapshot["focus"] = operation["focus"]
                snapshot["revision"] = context.revision + 1
            }
            if operation["op"] as? String == "selection" {
                snapshot["anchor"] = operation["anchor"]
                snapshot["focus"] = operation["focus"]
            }
            return ["accepted":true, "input":snapshot]
        }
    }

    static func run() throws -> [String] {
        try fieldEditing()
        try rejectedEdit()
        try compositionRevision()
        try rawComposition()
        try rawReturn()
        try rawReplacement()
        try rawCursor()
        try hardwareRouting()
        try directionalSelection()
        try dismissal()
        try resumption()
        try framesInOrder()
        return ["field-editing", "rejected-edit", "composition-revision", "raw-composition", "raw-return",
                "raw-replacement", "raw-cursor", "hardware-routing", "directional-selection", "dismissal", "resumption",
                "frames-in-order"]
    }

    private static func framesInOrder() throws {
        let order = HandFrameOrder()
        try require(!order.isLate(layingOut: false), "A picture outside a layout is drawn once")
        try require(!order.isLate(layingOut: true), "The first picture of a layout is drawn once")
        try require(order.isLate(layingOut: false), "The next one in its transaction must be drawn again")
        try require(order.isLate(layingOut: true), "So must a second layout's")
        // One pass of the run loop commits it.
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        try require(!order.isLate(layingOut: false), "After the commit a picture is drawn once")
    }

    private static func fieldEditing() throws {
        let f = try Fixture()
        try require(!f.input.handleKey(UIKeyCommand.inputDelete, flags: []), "UIKit must own field Backspace")
        try require(!f.input.handleKey("\u{7F}", flags: []), "UIKit must own field Delete")
        f.input.deleteBackward()
        f.input.insertText("x")
        try require(f.input.text == "abx", "Backspace must not resurrect text")
        try require(f.snapshot["text"] as? String == "abx", "Field reply must reconcile immediately")
        let multiline = try Fixture(multiline: true)
        try require(!multiline.input.handleKey("\r", flags: []), "UIKit must own multiline Return")
        multiline.input.insertText("\n")
        try require(multiline.input.text == "abc\n", "Multiline Return must insert newline")
        let single = try Fixture()
        try require(single.input.handleKey("\r", flags: []), "Single-line Return must submit")
        try require(single.operations.last?["name"] as? String == "Enter", "Single-line named submit missing")
        single.snapshot["text"] = "updated"
        single.snapshot["anchor"] = 7; single.snapshot["focus"] = 7
        single.snapshot["revision"] = UInt64(1)
        single.input.named("Tab")
        try require(single.input.text == "updated", "Accepted named key must reconcile authoritative field text")
    }

    private static func rejectedEdit() throws {
        let f = try Fixture()
        f.reject = true
        f.input.insertText("lost")
        try require(f.input.text == "abc", "Rejected edit must restore authoritative text")
        try require(f.input.context?.text == "abc", "Recoverable error must keep host armed")
        f.reject = false
        f.input.insertText("x")
        try require(f.input.text == "abcx", "Next edit must start from recovered snapshot")
    }

    private static func compositionRevision() throws {
        let f = try Fixture()
        f.input.setMarkedText("に", selectedRange: NSRange(location: 1, length: 0))
        try require(f.input.markedTextRange != nil, "Probe failed to start UIKit composition")
        try f.synchronize()
        try require(f.input.markedTextRange != nil, "Same revision must preserve marked text")
        f.snapshot["revision"] = UInt64(1)
        f.snapshot["text"] = "remote"
        f.snapshot["anchor"] = 6; f.snapshot["focus"] = 6
        try f.synchronize()
        f.input.unmarkText()
        try require(f.input.text == "remote", "External revision must cancel stale composition")
        try require(f.operations.contains { $0["op"] as? String == "cancel" }, "External revision left a stale preedit overlay")
        let edits = f.operations.filter { $0["op"] as? String == "replace" }
        try require(edits.allSatisfy { $0["text"] as? String == "remote" }, "Stale composition document was committed")
    }

    private static func rawComposition() throws {
        let f = try Fixture(kind: "terminal", text: "", anchor: 0, focus: 0)
        f.input.setMarkedText("に", selectedRange: NSRange(location: 1, length: 0))
        f.input.setMarkedText("日本", selectedRange: NSRange(location: 2, length: 0))
        try require(!f.input.handleKey("c", flags: .command), "Composition must own hardware commands")
        f.input.copy(nil)
        f.input.unmarkText()
        f.input.textViewDidChange(f.input)
        let committed = f.operations.filter { $0["op"] as? String == "text" }
        try require(committed.count == 1, "CJK commit must be sent exactly once")
        try require(committed.first?["text"] as? String == "日本", "CJK commit lost characters")
        try require(!f.operations.contains { $0["op"] as? String == "copy" }, "Copy escaped composition guard")
        try require(f.input.text == PhoneInput.rawDocument, "Raw buffer was not reset")
        let canceled = try Fixture(kind: "terminal", text: "", anchor: 0, focus: 0)
        canceled.input.setMarkedText("日", selectedRange: NSRange(location: 1, length: 0))
        let range = canceled.input.textRange(from: canceled.input.beginningOfDocument,
                                             to: canceled.input.endOfDocument)!
        canceled.input.replace(range, withText: "")
        canceled.input.unmarkText()
        try require(!canceled.operations.contains { $0["op"] as? String == "key" },
                    "Canceling composition must not synthesize terminal Backspace")
        try require(canceled.operations.last?["op"] as? String == "cancel",
                    "Canceling composition must clear the preedit overlay")
        let preserved = try Fixture(kind: "terminal", text: "", anchor: 0, focus: 0)
        preserved.input.setMarkedText("日", selectedRange: NSRange(location: 1, length: 0))
        preserved.input.setMarkedText("", selectedRange: NSRange(location: 0, length: 0))
        preserved.input.unmarkText()
        try require(preserved.operations.last?["op"] as? String == "cancel",
                    "Canceling composition with the sentinel intact must clear preedit")
    }

    /// Return is always the key, and what was being composed goes before it, once.
    private static func rawReturn() throws {
        for value in ["\n", "\r"] {
            let f = try Fixture(kind: "terminal", text: "", anchor: 0, focus: 0)
            f.input.insertText("ls")
            f.input.insertText(value)
            f.input.textViewDidChange(f.input)
            try require(f.sent == ["text ls", "key Enter"], "Return must send Enter after the text: \(f.sent)")
        }
        let f = try Fixture(kind: "terminal", text: "", anchor: 0, focus: 0)
        f.input.setMarkedText("日本", selectedRange: NSRange(location: 2, length: 0))
        f.input.insertText("\n")
        f.input.textViewDidChange(f.input)
        try require(Array(f.sent.suffix(2)) == ["text 日本", "key Enter"] && f.sent.filter { $0 == "text 日本" }.count == 1,
                    "Return must commit the composition once and then send Enter: \(f.sent)")
        try require(f.input.text == PhoneInput.rawDocument, "Return left text in the raw buffer")
        f.input.insertText("x")
        try require(f.sent.last == "text x", "Typing after Return must send only its text: \(f.sent)")
    }

    private static func rawReplacement() throws {
        let f = try Fixture(kind: "terminal", text: "", anchor: 0, focus: 0)
        let range = f.input.textRange(from: f.input.beginningOfDocument, to: f.input.endOfDocument)!
        f.input.replace(range, withText: "你好")
        try require(f.operations.count == 1, "Sentinel replacement must not synthesize Backspace")
        try require(f.operations.first?["text"] as? String == "你好", "Replacement dropped committed text")
        f.input.deleteBackward()
        try require(f.operations.last?["name"] as? String == "Backspace", "Actual sentinel deletion must send Backspace")
        // Dictation's fallback delivery uses insertText; a whole phrase must
        // survive sentinel reset and a trailing delegate callback exactly once.
        f.input.insertText("spoken 日本 🧑‍💻")
        f.input.textViewDidChange(f.input)
        let phrases = f.operations.filter { $0["text"] as? String == "spoken 日本 🧑‍💻" }
        try require(phrases.count == 1, "Dictation-style phrase delivery was dropped or duplicated")
    }

    private static func rawCursor() throws {
        let f = try Fixture(kind: "terminal", text: "", anchor: 0, focus: 0)
        func keys() -> [String] { f.operations.compactMap { $0["name"] as? String } }
        // A third-party keyboard's adjustTextPosition moves UIKit's caret.
        for location in [0, 2] {
            f.input.selectedRange = NSRange(location: location, length: 0)
            f.input.textViewDidChangeSelection(f.input)
        }
        try require(keys() == ["Left", "Right"], "Keyboard caret moves must become arrows: \(keys())")
        try require(f.input.selectedRange == NSRange(location: 1, length: 0), "The raw caret must return between sentinels")
        // The system keyboard's spacebar trackpad: 18pt a column, 48pt a row.
        f.input.beginFloatingCursor(at: .zero)
        f.input.updateFloatingCursor(at: CGPoint(x: 37, y: 3))
        f.input.updateFloatingCursor(at: CGPoint(x: 37, y: 60))
        f.input.endFloatingCursor()
        try require(keys() == ["Left", "Right", "Right", "Right", "Down"], "Trackpad travel must become arrows: \(keys())")
        try require(f.input.text == PhoneInput.rawDocument, "The trackpad must not edit the raw buffer")
        f.input.insertText("x")
        try require(f.operations.last?["text"] as? String == "x" && keys().count == 5, "Typing after a move must send only its text")
    }

    private static func hardwareRouting() throws {
        let f = try Fixture(kind: "terminal", text: "", anchor: 0, focus: 0)
        try require(!f.input.handleKey("e", flags: .alternate), "Option-only text must stay with UIKit")
        try require(f.input.handleKey("c", flags: .command), "Command-C must use explicit copy")
        try require(f.operations.last?["op"] as? String == "copy", "Command-C routed to desktop clipboard")
        try require(f.input.handleKey("a", flags: .command), "Command-A must use explicit select-all")
        try require(f.operations.last?["op"] as? String == "select_all", "Command-A routed to desktop handler")
        try require(!f.input.handleKey("\r", flags: []), "A bare terminal Return must keep its place among typed text")
        f.input.insertText("\n")
        try require(f.operations.last?["name"] as? String == "Enter", "UIKit's Return must still send Enter")
        try require(!f.input.handleKey(UIKeyCommand.inputDelete, flags: []), "A bare terminal Backspace must keep its place too")
        try require(f.input.handleKey(UIKeyCommand.inputDelete, flags: .alternate), "A chorded Backspace is its own key")
        try require(f.operations.last?["name"] as? String == "Backspace", "Option-Backspace went under another name")
        try require(f.input.handleKey("\r", flags: .shift), "A chorded Return is its own key")
        try require(f.input.handleKey(UIKeyCommand.inputUpArrow, flags: []), "Arrows have no text to order with")
        try require(!f.input.handleKey("", flags: .control), "Control going down is not a key yet")
        try require(!f.input.handleKey("", flags: .command), "Command going down is not a key yet")
        try require(!f.input.handleKey("UIKeyInputF13", flags: .control), "A key Rust has no name for must not be sent")
        for (key, name) in [UIKeyCommand.inputHome: "Home", UIKeyCommand.inputEnd: "End",
                            UIKeyCommand.inputPageUp: "PageUp", UIKeyCommand.inputPageDown: "PageDown",
                            "\u{7F}": "Delete", UIKeyCommand.f1: "F1", UIKeyCommand.f12: "F12"] {
            try require(f.input.handleKey(key, flags: []), "\(name) must reach the terminal")
            try require(f.operations.last?["name"] as? String == name, "\(name) went under another name")
        }
        try require(f.input.handleKey("c", flags: .control), "Control-C must reach the terminal")
    }

    private static func directionalSelection() throws {
        let f = try Fixture(anchor: 3, focus: 1)
        f.input.textViewDidChangeSelection(f.input)
        try require(f.operations.last?["anchor"] as? Int == 3, "Reversed anchor was normalized")
        try require(f.operations.last?["focus"] as? Int == 1, "Reversed focus was normalized")
        f.input.insertText("X")
        try require(f.input.text == "aX", "Directional selection replacement failed")
        var selection = InputSelection(anchor: 4, focus: 2)
        selection.update(NSRange(location: 1, length: 3))
        try require(selection.anchor == 4 && selection.focus == 1, "Moving reverse focus lost direction")
    }

    private static func dismissal() throws {
        let f = try Fixture()
        var dismissals = 0
        f.input.didDismiss = { _ in dismissals += 1 }
        f.input.textViewDidEndEditing(f.input)
        try f.synchronize()
        try require(f.input.context == nil, "Stale frame reopened natively dismissed input")
        try require(dismissals == 1, "Native dismissal must be emitted once")
        f.snapshot["wanted"] = false
        try f.synchronize()
        try require(f.input.context == nil, "Acknowledging dismissal must keep input hidden")
        f.snapshot["wanted"] = true
        try f.synchronize()
        try require(f.input.context != nil, "The same owner must be able to reopen input")
        f.input.textViewDidEndEditing(f.input)
        f.snapshot["token"] = UInt64(8)
        try f.synchronize()
        try require(f.input.context?.token == 8, "A new owner must be able to request input")
    }

    /// The app stops being active and is back, with a new token as the keyboard gives one.
    private static func resumption() throws {
        let caret = NSRange(location: 1, length: 0)
        func isBare(_ input: PhoneInput) -> Bool { input.text == PhoneInput.rawDocument && input.selectedRange == caret }
        func resume(_ f: Fixture) throws {
            try require(f.input.context == nil, "An inactive app must forget whose document it is")
            f.snapshot["token"] = UInt64(8)
            try f.synchronize()
            try require(f.input.context?.token == 8, "The app is back without an owner for its input")
        }
        func pane() throws -> Fixture { try Fixture(kind: "terminal", text: "", anchor: 0, focus: 0) }

        let same = try pane()
        let writes = same.input.documentWrites
        same.input.suspend()
        same.input.insertText("unsent")
        try require(same.operations.isEmpty, "An inactive app sent something: \(same.sent)")
        try resume(same)
        try require(same.input.documentWrites == writes, "A resume where nothing changed gave UIKit a text or a selection")
        try require(isBare(same.input), "A pane's caret must still be between the sentinels")
        same.input.insertText("ls")
        same.input.insertText("\n")
        same.input.deleteBackward()
        try require(same.sent == ["text ls", "key Enter", "key Backspace"], "Typing after a resume went wrong: \(same.sent)")

        // UIKit itself changes the document meanwhile.
        let changed = try pane()
        changed.input.suspend()
        changed.input.text = "dictated"
        changed.input.textViewDidChange(changed.input)
        try require(changed.operations.isEmpty, "An inactive app sent a change: \(changed.sent)")
        try resume(changed)
        try require(isBare(changed.input) && changed.operations.isEmpty, "A document that changed meanwhile was not put right")

        let composing = try pane()
        composing.input.setMarkedText("日本", selectedRange: NSRange(location: 2, length: 0))
        composing.input.suspend()
        try require(composing.input.markedTextRange == nil && isBare(composing.input), "An inactive app must end a composition")
        try resume(composing)
        composing.input.insertText("x")
        try require(composing.sent.last == "text x" && !composing.sent.contains("text 日本"),
                    "A composition that was ended came back: \(composing.sent)")

        let field = try Fixture()
        field.input.suspend()
        try require(field.input.text.isEmpty, "An inactive app must not keep a field's text")
        try resume(field)
        try require(field.input.text == "abc", "A field's text must be back with its owner")
        field.input.textViewDidEndEditing(field.input)
        field.input.suspend()
        try require(field.input.text.isEmpty, "The text of a field that was put away must go too")
    }
}
#endif
