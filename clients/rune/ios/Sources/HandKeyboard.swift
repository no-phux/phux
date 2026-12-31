import UIKit

/// The system's keyboard for whatever takes letters in Blood: a pane once a
/// person taps it, and a field as long as it has the focus. `PhoneInput` holds
/// the input methods, dictation and hardware keys; Blood holds the text.
@MainActor
final class HandKeyboard {
    let input = PhoneInput()
    private unowned let surface: HandSurface
    private enum Into: UInt32 { case nothing, pane, field }
    /// The person has it up for the panes.
    private(set) var wanted = false
    /// The person put it away while a field had the focus.
    private var dismissed = false
    private var into = Into.nothing
    private var token: UInt64 = 0
    private var following = false
    private var hiding = false
    private var endHide: Task<Void, Never>?

    var isUp: Bool { input.isFirstResponder }
    /// Where the keyboard was last told to go, for the simulator check.
    var intoState: String { "\(into)" }

    init(_ surface: HandSurface) {
        self.surface = surface
        input.send = { [weak self] operation, _ in self?.take(operation); return nil }
        input.didDismiss = { [weak self] _ in self?.dismissedByPerson() }
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(willHide), name: UIResponder.keyboardWillHideNotification, object: nil)
        center.addObserver(self, selector: #selector(didHide), name: UIResponder.keyboardDidHideNotification, object: nil)
    }

    // UIKit can finish an outgoing dismissal after accepting a new first
    // responder. Keep the tap pending until that transition finishes.
    @objc private func willHide(_ note: Notification) {
        guard into == .pane else { return }
        hiding = true
        endHide?.cancel()
        let duration = note.userInfo?[UIResponder.keyboardAnimationDurationUserInfoKey] as? Double ?? 0.25
        // An interrupted animation can omit didHide.
        endHide = Task { [weak self] in
            try? await Task.sleep(for: .seconds(duration + 0.05))
            if !Task.isCancelled { self?.didHide() }
        }
    }

    @objc private func didHide() {
        guard hiding else { return }
        hiding = false
        endHide?.cancel()
        endHide = nil
        surface.wake()
    }

    #if targetEnvironment(simulator)
    func qualify(_ line: String) {
        input.insertText(line)
        input.insertText("\n")
    }
    #endif

    /// A tap that was no scroll and no long press.
    func tapped() {
        wanted = into == .pane || wanted
        dismissed = false
        follow()
    }

    /// A picker of the system is over the surface and has the keyboard, or it is gone.
    func cover(_ on: Bool) {
        input.covered = on
        if !on { follow(); surface.wake() }
    }

    /// The key for it above the keyboard. Away it goes as when a person puts it away, so that it stays away.
    func toggle() {
        if isUp { _ = input.resignFirstResponder() } else { tapped() }
    }

    private func dismissedByPerson() {
        if into == .field { dismissed = true } else { wanted = false }
        surface.setNeedsLayout()
    }

    /// Up or down, as what has the focus in Blood now wants it. UIKit lays the
    /// surface out while the keyboard goes, and that comes back here: to ask
    /// again before it is gone would never end.
    func follow() {
        guard !following else { return }
        following = true
        defer { following = false }
        let now = Into(rawValue: phux_native_writes(surface.handle)) ?? .nothing
        // A press takes the focus from a field. The room of the keyboard would move a card
        // from under the finger, so it goes when that lifts.
        if now == .nothing && isUp && surface.touches.state == .pressed { return }
        if now != into { into = now; dismissed = false; input.forget() }
        let shown = into == .field ? !dismissed : into == .pane && wanted
        if shown && into == .pane && hiding && !isUp { return }
        if shown { place() }
        // Resigning active drops the input's document while the keyboard stays up. Taking it back here is what
        // makes typing work again, so a document that is gone counts as a change. A covered input is left alone.
        let lost = shown && isUp && input.context == nil && !input.covered
        guard shown != isUp || lost else { return }
        #if targetEnvironment(simulator)
        let began = ContinuousClock.now
        defer { HandSurface.noteFollow(lost ? "lost" : shown ? "show" : "hide", since: began, steps: input.steps) }
        #endif
        // UIKit may put it away by itself. A new token brings it back.
        token &+= 1
        input.synchronize(InputContext([
            "token": token, "revision": UInt64(0), "kind": "terminal",
            "text": "", "anchor": 0, "focus": 0, "wanted": shown
        ])!)
        if shown == isUp && !lost { surface.setNeedsLayout() }
    }

    /// Where the candidates of an input method open.
    private func place() {
        var at: [Float] = [4, Float(surface.bounds.midY), 1, 20]
        _ = phux_native_caret(surface.handle, &at, at.count)
        let frame = CGRect(x: CGFloat(at[0]), y: CGFloat(at[1]), width: 1, height: max(1, CGFloat(at[3])))
        if input.frame != frame { input.frame = frame }
    }

    private func take(_ operation: [String: Any]) {
        let text = operation["text"] as? String ?? ""
        switch operation["op"] as? String {
        case "text": write(text, done: true)
        case "preedit": write(text, done: false, from: operation["anchor"] as? Int ?? 0, to: operation["focus"] as? Int ?? 0)
        case "cancel": write("", done: false)
        case "key": press(operation)
        // Blood asks for the pasteboard itself, so that a paste goes the same way from here as from its menu.
        case "paste": surface.run("paste")
        case "copy": surface.run("copy")
        case "select_all": surface.run("select-all")
        default: return
        }
        surface.wake()
    }

    /// The selection comes in UTF-16, and Blood counts bytes.
    private func write(_ text: String, done: Bool, from: Int = 0, to: Int = 0) {
        let bytes = Array(text.utf8)
        func at(_ units: Int) -> UInt32 {
            let index = text.utf16.index(text.startIndex, offsetBy: units, limitedBy: text.endIndex) ?? text.endIndex
            return UInt32(text[..<index].utf8.count)
        }
        phux_native_text(surface.handle, bytes, bytes.count, done, at(from), at(to))
    }

    private static let named: [String: Int32] = {
        var named = [
            "Enter": UI_KEY_ENTER, "Tab": UI_KEY_TAB, "Backspace": UI_KEY_BACKSPACE, "Escape": UI_KEY_ESCAPE,
            "Up": UI_KEY_UP, "Down": UI_KEY_DOWN, "Left": UI_KEY_LEFT, "Right": UI_KEY_RIGHT,
            "Home": UI_KEY_HOME, "End": UI_KEY_END, "PageUp": UI_KEY_PAGE_UP, "PageDown": UI_KEY_PAGE_DOWN,
            "Delete": UI_KEY_DELETE
        ]
        for n in 1...12 { named["F\(n)"] = UI_KEY_F1 + Int32(n) - 1 }
        return named
    }()

    /// The key of an operation of `PhoneInput` as Blood has it, or nil for one that Blood has no code for.
    static func key(of operation: [String: Any]) -> (code: Int32, mods: UInt32)? {
        guard let name = operation["name"] as? String else { return nil }
        let scalars = name.lowercased().unicodeScalars
        guard let code = named[name] ?? (scalars.count == 1 ? scalars.first.map { Int32($0.value) } : nil) else { return nil }
        var mods: UInt32 = 0
        for (word, bit) in [("command", UI_MOD_CMD), ("shift", UI_MOD_SHIFT), ("alt", UI_MOD_OPT), ("ctrl", UI_MOD_CTRL),
                            ("repeat", UI_MOD_REPEAT)] where operation[word] as? Bool == true { mods |= bit }
        return (code, mods)
    }

    private func press(_ operation: [String: Any]) {
        guard let key = Self.key(of: operation) else { return }
        surface.send(7, mods: key.mods, a: key.code)
    }
}
