import UIKit

#if targetEnvironment(simulator)

/// A press as UIKit reports it, which no app can make otherwise.
@MainActor
private final class MadeUpPress: UIPress {
    private final class Key: UIKey {
        var (written, code, held) = ("", UIKeyboardHIDUsage.keyboardErrorUndefined, UIKeyModifierFlags())
        override var charactersIgnoringModifiers: String { written }
        override var keyCode: UIKeyboardHIDUsage { code }
        override var modifierFlags: UIKeyModifierFlags { held }
    }
    private let made: Key
    override var key: UIKey? { made }

    init(_ written: String, _ code: UIKeyboardHIDUsage, _ held: UIKeyModifierFlags) {
        made = Key()
        (made.written, made.code, made.held) = (written, code, held)
        super.init()
    }
}

/// The keys of a hardware keyboard, up to the code that Blood gets.
extension InputContractTests {
    static func hardwareRouting() throws {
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
            try require(HandKeyboard.key(of: f.operations.last ?? [:]) != nil, "\(name) must reach Blood")
        }
        try require(f.input.handleKey("c", flags: .control), "Control-C must reach the terminal")
        try require(HandKeyboard.key(of: f.operations.last ?? [:])! == (99, UI_MOD_CTRL), "Control-C reached Blood as another key")
        for flags in [UIKeyModifierFlags.control, .command] {
            f.input.pressesBegan([MadeUpPress("ㅏ", .keyboardK, flags)], with: nil)
            try require(HandKeyboard.key(of: f.operations.last ?? [:])?.code == 107, "K of a Korean keyboard must reach Blood as K")
        }
        f.input.pressesBegan([MadeUpPress("ㅊ", .keyboardC, .command)], with: nil)
        try require(f.operations.last?["op"] as? String == "copy", "Command-C of a Korean keyboard must copy")
        for name in PhoneInput.names.values {
            try require(HandKeyboard.key(of: ["name":name]) != nil, "Blood gets no key for \(name)")
        }
        try require(HandKeyboard.key(of: ["name":"F12"])?.code == UI_KEY_F12, "F12 has the code of another key")
    }

    /// They are text that UIKit writes, with the layout of the person's keyboard, and no key of ours.
    static func shiftedSymbols() throws {
        let f = try Fixture(kind: "terminal", text: "", anchor: 0, focus: 0)
        for symbol in [":", "?", "{"] {
            try require(!f.input.handleKey(symbol, flags: .shift), "UIKit must write \(symbol)")
            f.input.insertText(symbol)
        }
        try require(f.sent == ["text :", "text ?", "text {"], "Shifted symbols went as something else: \(f.sent)")
    }

    static func heldKey() throws {
        func pass(_ seconds: TimeInterval) { RunLoop.main.run(until: Date(timeIntervalSinceNow: seconds)) }
        let f = try Fixture(kind: "terminal", text: "", anchor: 0, focus: 0)
        let held = KeyRepeat()
        func hold() {
            held.start(.keyboardDownArrow, after: 0.02, every: 0.02) {
                f.input.handleKey(UIKeyCommand.inputDownArrow, flags: [], again: true)
            }
        }
        hold()
        try require(f.sent.isEmpty, "A key must not repeat at once")
        pass(0.3)
        try require(f.sent.count > 1 && Set(f.sent) == ["key Down"], "A held arrow must repeat: \(f.sent)")
        try require(HandKeyboard.key(of: f.operations.last ?? [:])! == (UI_KEY_DOWN, UI_MOD_REPEAT), "Blood must know a repeat")
        held.ended(.keyboardA)
        let before = f.sent.count
        pass(0.1)
        try require(f.sent.count > before, "Another key coming up must not end the repeat")
        for (up, why) in [(UIKeyboardHIDUsage.keyboardDownArrow, "The key"), (.keyboardLeftControl, "A modifier")] {
            hold()
            held.ended(up)
            let still = f.sent.count
            pass(0.1)
            try require(f.sent.count == still, "\(why) coming up must end the repeat")
        }
        hold()
        f.input.retire()
        let last = f.sent.count
        pass(0.1)
        try require(f.sent.count == last, "A key must not repeat into an input that is gone")
    }
}
#endif
