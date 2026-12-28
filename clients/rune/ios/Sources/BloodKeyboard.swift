import UIKit

@MainActor
final class BloodKeyboard: UIView {
    var onText: ((String) -> Void)?
    var copyScreen: (() -> Void)?
    var selectScreen: (() -> Void)?
    var preedit: ((String) -> Void)?
    var visible: Bool { input.isFirstResponder }

    private let input = RuneInput()
    private var token: UInt64 = 0

    init() {
        super.init(frame: .zero)
        input.frame = bounds
        input.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        addSubview(input)
        input.send = { [weak self] operation, _ in
            switch operation["op"] as? String {
            case "copy": self?.copyScreen?()
            case "select_all": self?.selectScreen?()
            case "preedit": self?.preedit?(operation["text"] as? String ?? "")
            default: self?.preedit?("")
            }
            if let bytes = BloodKeys.encode(operation) { self?.onText?(bytes) }
            return nil
        }
    }

    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

    func show() {
        guard !visible else { return }
        // UIKit can dismiss the keyboard itself. A new token re-arms RuneInput.
        token &+= 1
        let context = InputContext([
            "token": token, "revision": UInt64(0), "kind": "terminal",
            "text": "", "anchor": 0, "focus": 0, "wanted": true
        ])!
        input.synchronize(context)
    }

    func hide() { input.retire() }
    #if targetEnvironment(simulator)
    func qualify(_ text: String) {
        show()
        input.insertText(text)
        input.insertText("\n")
    }
    #endif
}

// Match blood/web/page/keys.ts. RuneInput owns marked text until commit.
private enum BloodKeys {
    static func encode(_ operation: [String: Any]) -> String? {
        switch operation["op"] as? String {
        case "text": return operation["text"] as? String
        case "paste": return (operation["text"] as? String).map(paste)
        case "key": return key(operation)
        default: return nil
        }
    }

    private static let named = [
        "Enter": 13, "Tab": 9, "Backspace": 127, "Escape": 27,
        "Left": 57350, "Right": 57351, "Up": 57352, "Down": 57353
    ]

    private static let plain = ["Enter": "\r", "Tab": "\t", "Backspace": "\u{7f}"]

    private static func modifiers(_ operation: [String: Any]) -> Int {
        var mods = 1
        if operation["shift"] as? Bool == true { mods += 1 }
        if operation["alt"] as? Bool == true { mods += 2 }
        if operation["ctrl"] as? Bool == true { mods += 4 }
        if operation["command"] as? Bool == true { mods += 8 }
        return mods
    }

    private static func key(_ operation: [String: Any]) -> String? {
        guard let name = operation["name"] as? String else { return nil }
        let mods = modifiers(operation)
        if mods == 1, let bytes = plain[name] { return bytes }
        if let code = named[name] { return "\u{1b}[\(code);\(mods)u" }
        let scalars = name.lowercased().unicodeScalars
        guard scalars.count == 1, let scalar = scalars.first else { return nil }
        return "\u{1b}[\(scalar.value);\(mods)u"
    }

    private static func paste(_ text: String) -> String {
        // Removing one terminator can join two fragments into another.
        let end = "\u{1b}[201~"
        var bytes = Array("\u{1b}[200~".utf8)
        for byte in text.utf8 {
            bytes.append(byte)
            if byte == 0x7e, bytes.suffix(end.utf8.count).elementsEqual(end.utf8) {
                bytes.removeLast(end.utf8.count)
            }
        }
        return String(decoding: bytes, as: UTF8.self) + end
    }
}
