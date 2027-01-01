import UIKit

#if targetEnvironment(simulator)

/// The calls of the system's Korean keyboard. It has no marked text: it takes the syllable before the caret out and
/// writes what the next letter makes of it.
extension InputContractTests {
    static func hangul() throws {
        let f = try Fixture(kind: "terminal", text: "", anchor: 0, focus: 0)
        /// What stands in the terminal after all that was sent.
        func shown() -> String {
            f.sent.reduce(into: "") { line, one in
                if one == "key Backspace" { _ = line.popLast() } else if one.hasPrefix("text ") { line += one.dropFirst(5) }
            }
        }
        func before() -> String { f.input.text.replacingOccurrences(of: PhoneInput.sentinel, with: "") }
        /// WAS is what the keyboard looks for. Without it the letter stands alone.
        func letter(_ letter: String, _ was: String = "", _ now: String = "") {
            guard !was.isEmpty, before().hasSuffix(was) else { return f.input.insertText(letter) }
            if was.count > 1 {
                let caret = f.input.selectedRange.location, length = was.utf16.count
                f.input.selectedRange = NSRange(location: caret - length, length: length)
                f.input.textViewDidChangeSelection(f.input)
            }
            f.input.deleteBackward()
            f.input.textViewDidChange(f.input)
            f.input.insertText(now)
            f.input.textViewDidChange(f.input)
        }
        func hanguk() {
            letter("ㅎ"); letter("ㅏ", "ㅎ", "하"); letter("ㄴ", "하", "한")
            letter("ㄱ"); letter("ㅜ", "ㄱ", "구"); letter("ㄱ", "구", "국")
        }
        hanguk()
        try require(shown() == "한국", "Hangul came apart: \(f.sent)")
        letter("ㅇ"); letter("ㅓ", "ㅇ", "어")
        f.input.insertText(" ")
        try require(f.input.text == PhoneInput.rawDocument, "A space ends what can still change")
        letter("ㄷ"); letter("ㅏ", "ㄷ", "다"); letter("ㄹ", "다", "달"); letter("ㄱ", "달", "닭")
        try require(shown() == "한국어 닭", "A double final consonant came apart: \(f.sent)")
        letter("ㅣ", "닭", "달기")
        letter("ㅁ", "달기", "달김")
        try require(shown() == "한국어 달김", "Two syllables written anew went wrong: \(f.sent)")
        // Backspace takes a letter out of the syllable, then what stood before.
        letter("", "김", "기")
        for _ in 0..<3 { f.input.deleteBackward() }
        try require(shown() == "한국어", "Backspace took out something else: \(f.sent)")
        // What the cursor may have left behind is not changed any more.
        for move in [{ f.input.named("Left") }, { f.input.forget() }, { f.input.insertText("\n") }, { f.input.suspend(); try? f.synchronize() }] {
            f.input.insertText("하")
            move()
            let sent = f.sent.count
            letter("ㄴ", "하", "한")
            try require(Array(f.sent[sent...]) == ["text ㄴ"], "An old syllable was changed: \(f.sent[sent...])")
        }
        f.input.setMarkedText("日本", selectedRange: NSRange(location: 2, length: 0))
        f.input.unmarkText()
        try require(f.sent.last == "text 日本", "Marked text after Hangul must send only itself: \(f.sent)")
        try require(f.input.text == PhoneInput.rawDocument, "Raw buffer was not reset")
    }
}
#endif
