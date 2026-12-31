import UIKit

extension PhoneInput {
    /// What UIKit calls the keys that write no text. `HandKeyboard` has a code for each name.
    /// UIKit calls the Backspace key "delete" and gives forward Delete DEL.
    static let names: [String: String] = {
        var names = [UIKeyCommand.inputUpArrow:"Up", UIKeyCommand.inputDownArrow:"Down",
            UIKeyCommand.inputLeftArrow:"Left", UIKeyCommand.inputRightArrow:"Right",
            UIKeyCommand.inputHome:"Home", UIKeyCommand.inputEnd:"End",
            UIKeyCommand.inputPageUp:"PageUp", UIKeyCommand.inputPageDown:"PageDown",
            UIKeyCommand.inputEscape:"Escape", "\r":"Enter", "\t":"Tab",
            UIKeyCommand.inputDelete:"Backspace", "\u{7F}":"Delete"]
        for n in 1...12 { names["UIKeyInputF\(n)"] = "F\(n)" }
        return names
    }()

    /// A chord goes by the place of its key where the layout has no Latin letters.
    func characters(of key: UIKey) -> String {
        let written = key.charactersIgnoringModifiers
        guard !key.modifierFlags.isDisjoint(with: [.command, .control]) else { return written }
        return KeyPlace.character(written, usage: key.keyCode.rawValue, language: textInputMode?.primaryLanguage)
    }
}
