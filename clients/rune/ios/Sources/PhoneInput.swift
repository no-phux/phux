import UIKit

// UIKit implements UITextInput, including marked text and dictation. Blood
// paints the document; this backing view supplies the OS input services.
// Raw-capture mutation ordering follows phux-mobile's RawTerminalTextField.
@MainActor
final class PhoneInput: UITextView, UITextViewDelegate {
    static let sentinel = "\u{200B}"
    /// The raw capture document: the caret sits between two sentinels, so a
    /// keyboard can move it either way. Third-party keyboards (Hex and the
    /// like) move the cursor by `adjustTextPosition`; each step is an arrow.
    static let rawDocument = sentinel + sentinel
    private(set) var context: InputContext?
    var send: (([String: Any], InputContext) -> [String: Any]?)?
    var didDismiss: ((InputContext) -> Void)?
    /// A system picker over the surface holds the keyboard; its taking and
    /// returning it is not the person dismissing it.
    var covered = false
    private var mutationDepth = 0
    private var synchronizing = false
    private var composition: InputContext?
    private var dismissedToken: UInt64?
    private var selection = InputSelection(anchor: 0, focus: 0)
    private var trackpad: Trackpad?
    private var raw: Bool { context?.kind != "field" }
    private var dictating: Bool { textInputMode?.primaryLanguage == "dictation" }
    private var composing: Bool { markedTextRange != nil || dictating }
    #if targetEnvironment(simulator)
    /// How often UIKit was given a text or a selection, and how long each part of the last `synchronize` took. With the
    /// keyboard up each of these may wait for the keyboard's own process.
    private(set) var documentWrites = 0
    private(set) var steps: [String] = []
    override var text: String! { didSet { documentWrites += 1 } }
    override var selectedRange: NSRange { didSet { documentWrites += 1 } }
    #endif

    init() {
        super.init(frame: .zero, textContainer: nil)
        delegate = self
        backgroundColor = .clear; textColor = .clear; tintColor = .clear
        isScrollEnabled = false; contentInset = .zero; textContainerInset = .zero
        keyboardType = .default; autocapitalizationType = .none
        autocorrectionType = .no; spellCheckingType = .no
        smartDashesType = .no; smartQuotesType = .no; smartInsertDeleteType = .no
        keyboardAppearance = .dark
        accessibilityLabel = "Terminal keyboard"
        accessibilityIdentifier = "rune-native-input"
        NotificationCenter.default.addObserver(self, selector: #selector(publish),
            name: UITextInputMode.currentInputModeDidChangeNotification, object: nil)
    }
    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

    /// Runs one call to UIKit, and times it for the check.
    private func timed(_ what: String, _ body: () -> Void) {
        #if targetEnvironment(simulator)
        let began = ContinuousClock.now
        defer { steps.append("\(what) \(Int(began.duration(to: .now) / .milliseconds(1))) ms") }
        #endif
        body()
    }

    func synchronize(_ next: InputContext) {
        synchronizing = true
        #if targetEnvironment(simulator)
        steps = []
        #endif
        defer {
            synchronizing = false
            flushFinishedComposition()
        }
        if composing, composition == nil { composition = context }
        let next = cancelStaleComposition(next)
        if let current = context, current.token != next.token { retire() }
        guard !covered else { return }
        // Once the host acknowledges dismissal, an explicit tap can reopen the
        // same terminal document, even though its input token didn't change.
        if !next.wanted, dismissedToken == next.token { dismissedToken = nil }
        guard next.wanted, dismissedToken != next.token else {
            retire()
            return
        }
        dismissedToken = nil
        context = next
        accessibilityLabel = next.label ?? (next.kind == "field" ? "Edit field" : "Terminal keyboard")
        if composition == nil { restoreDocument(next) }
        if !isFirstResponder { timed("first responder") { becomeFirstResponder() } }
    }

    private func sameDocument(_ first: InputContext, _ second: InputContext) -> Bool {
        first.token == second.token && first.revision == second.revision
    }

    private func flushFinishedComposition() {
        // A frame can arrive after dictation mode ends but before its mode-change
        // notification. Publish the buffered result, rather than overwrite it.
        guard composition != nil, !composing else { return }
        publish()
    }

    private func cancelStaleComposition(_ next: InputContext) -> InputContext {
        guard let composition, !sameDocument(composition, next) else { return next }
        retire() // unmark/resign callbacks must not commit the previous document
        guard composition.token == next.token else { return next }
        // The old revision cannot address the current owner. Cancel only its
        // preedit overlay using the freshly received authoritative context.
        let result = send?(["op":"cancel"], next)
        return InputContext(result?["input"]) ?? next
    }

    private func restoreDocument(_ next: InputContext) {
        let desired = next.kind == "field" ? next.text : Self.rawDocument
        selection = next.kind == "field"
            ? InputSelection(anchor: next.anchor, focus: next.focus)
            : InputSelection(anchor: 1, focus: 1)
        programmatic {
            if text != desired { timed("text") { text = desired } }
            if selectedRange != selection.range { timed("selection") { selectedRange = selection.range } }
        }
    }

    func retire() {
        context = nil
        composition = nil
        programmatic {
            resignFirstResponder() // cancel dictation while callbacks are disarmed
            super.unmarkText()
            text = ""
        }
    }

    /// Inactive but still on screen (Control Center, a banner): forget the
    /// document without dropping a keyboard that would come straight back.
    /// A pane's is only the two sentinels, and stays. UIKit, given it again
    /// while the keyboard is up, may wait for the keyboard's own process, and
    /// the main thread stood still for 28 seconds there. What was composed or
    /// dictated ends, and a field's text goes.
    func suspend() {
        let kept = context?.kind == "terminal" ? Self.rawDocument : ""
        let ends = composing || composition != nil
        context = nil
        composition = nil
        guard ends || text != Self.rawDocument else { return }
        programmatic {
            super.unmarkText()
            text = kept
            if !kept.isEmpty { selectedRange = NSRange(location: 1, length: 0) }
        }
    }

    /// The keyboard belongs to the terminal's ground, not the system theme.
    func match(dark: Bool) {
        let appearance: UIKeyboardAppearance = dark ? .dark : .light
        guard keyboardAppearance != appearance else { return }
        keyboardAppearance = appearance
        if isFirstResponder { reloadInputViews() }
    }

    private func programmatic(_ body: () -> Void) {
        mutationDepth += 1
        defer { mutationDepth -= 1 }
        body()
    }
    private func mutate(_ body: () -> Void) {
        guard context != nil else { return }
        if dictating, composition == nil { composition = context }
        programmatic(body)
        publish()
    }
    override func insertText(_ value: String) {
        if value == "\n" || value == "\r", context?.multiline != true { enter() } else { mutate { super.insertText(value) } }
    }
    /// Return ends what is being composed or dictated: that goes first, whole, and then the key. Left to UIKit it
    /// would be a newline in the text, and wait there until dictation is over.
    private func enter() {
        if let captured = composition ?? (composing ? context : nil) {
            guard let current = context, sameDocument(captured, current) else { return }
            programmatic { super.unmarkText() }
            commit(captured)
        }
        guard let captured = context else { return }
        emit(["op":"key", "name":"Enter", "ctrl":false, "alt":false, "shift":false, "command":false], captured)
    }
    override func deleteBackward() { mutate { super.deleteBackward() } }
    override func replace(_ range: UITextRange, withText value: String) {
        mutate { super.replace(range, withText: value) }
    }
    override func setMarkedText(_ value: String?, selectedRange: NSRange) {
        if composition == nil { composition = context }
        mutate { super.setMarkedText(value, selectedRange: selectedRange) }
    }
    override func unmarkText() { mutate { super.unmarkText() } }

    @objc private func publish() {
        guard mutationDepth == 0, !synchronizing, let current = context else { return }
        if composing, composition == nil { composition = current }
        let captured = composition ?? current
        guard sameDocument(captured, current) else { return }
        if let marked = markedTextRange {
            let value = text(in: marked) ?? ""
            let selection = selectedTextRange
            let start = selection.map { max(0, offset(from: marked.start, to: $0.start)) } ?? 0
            let end = selection.map { max(0, offset(from: marked.start, to: $0.end)) } ?? start
            emit(["op":"preedit", "text":value, "anchor":start, "focus":end], captured)
            return
        }
        if dictating { return }
        commit(captured)
    }

    /// Sends what the document holds now.
    private func commit(_ captured: InputContext) {
        let finishedComposition = composition != nil
        composition = nil
        if raw { publishRaw(captured, finishedComposition: finishedComposition) } else {
            selection.update(selectedRange)
            emit(["op":"replace", "expected":captured.text, "text":text ?? "",
                  "anchor":selection.anchor, "focus":selection.focus], captured)
        }
    }

    private func publishRaw(_ captured: InputContext, finishedComposition: Bool) {
        let value = text ?? ""
        if value == Self.rawDocument, !finishedComposition { return }
        var body = Substring(value)
        if body.hasPrefix(Self.sentinel) { body = body.dropFirst() }
        if body.hasSuffix(Self.sentinel) { body = body.dropLast() }
        let committed = String(body)
        // Only the sentinel before the caret went: an actual Backspace.
        let deleted = value.isEmpty || (value == Self.sentinel && selectedRange.location == 0)
        // Reset before the next key or a reentrant callback can arrive.
        programmatic { text = Self.rawDocument; selectedRange = NSRange(location: 1, length: 0) }
        if finishedComposition, committed.isEmpty {
            emit(["op":"cancel"], captured)
            return
        }
        // An IME/dictation replacement can remove the sentinels themselves.
        // Only a lost leading sentinel outside a composition is a Backspace.
        if deleted { emit(["op":"key", "name":"Backspace"], captured) }
        if !committed.isEmpty { emit(["op":"text", "text":committed], captured) }
    }

    private func emit(_ operation: [String: Any], _ captured: InputContext) {
        guard let result = send?(operation, captured) else { return }
        if let next = InputContext(result["input"]) {
            // Rejected edits (including recoverable C ABI errors) still carry
            // an authoritative document. Never leave a stale UIKit buffer.
            if result["accepted"] as? Bool != true { retire() }
            synchronize(next)
        }
    }
    func named(_ name: String, ctrl: Bool = false, alt: Bool = false,
               shift: Bool = false, command: Bool = false) {
        guard !composing, let captured = context else { return }
        emit(["op":"key", "name":name, "ctrl":ctrl, "alt":alt,
              "shift":shift, "command":command], captured)
    }
    override func paste(_ sender: Any?) {
        guard raw else { super.paste(sender); return }
        guard !composing else { return }
        if let captured = context, let value = UIPasteboard.general.string {
            emit(["op":"paste", "text":value], captured)
        }
    }
    override func copy(_ sender: Any?) {
        guard raw else { super.copy(sender); return }
        guard !composing else { return }
        if let captured = context { emit(["op":"copy"], captured) }
    }
    override func selectAll(_ sender: Any?) {
        guard raw else { super.selectAll(sender); return }
        guard !composing else { return }
        if let captured = context { emit(["op":"select_all"], captured) }
    }
    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let unhandled = Set(presses.filter { press in
            guard !composing, let key = press.key else { return true }
            return !handleKey(key.charactersIgnoringModifiers, flags: key.modifierFlags)
        })
        if !unhandled.isEmpty { super.pressesBegan(unhandled,with:event) }
    }

    // Kept separate from UIPress construction so the app's input contract
    // probe can exercise the same hardware routing as UIKit.
    @discardableResult
    func handleKey(_ characters: String, flags: UIKeyModifierFlags) -> Bool {
        guard !composing, context != nil else { return false }
        if raw, clipboardCommand(characters, flags: flags) { return true }
        // UIKit calls the Backspace key "delete" and gives forward Delete DEL.
        var names = [UIKeyCommand.inputUpArrow:"Up", UIKeyCommand.inputDownArrow:"Down",
            UIKeyCommand.inputLeftArrow:"Left", UIKeyCommand.inputRightArrow:"Right",
            UIKeyCommand.inputHome:"Home", UIKeyCommand.inputEnd:"End",
            UIKeyCommand.inputPageUp:"PageUp", UIKeyCommand.inputPageDown:"PageDown",
            UIKeyCommand.inputEscape:"Escape", "\r":"Enter", "\t":"Tab",
            UIKeyCommand.inputDelete:"Backspace", "\u{7F}":"Delete"]
        for n in 1...12 { names["UIKeyInputF\(n)"] = "F\(n)" }
        let name = names[characters]
        // Ctrl or Command going down has no character, and a key not named
        // here can have a long one. Rust refuses both, and a refusal drops
        // the keyboard.
        guard name != nil || characters.count == 1, routesKey(name, flags: flags) else { return false }
        named(name ?? characters, ctrl:flags.contains(.control),
              alt:flags.contains(.alternate), shift:flags.contains(.shift), command:flags.contains(.command))
        return true
    }

    private func routesKey(_ name: String?, flags: UIKeyModifierFlags) -> Bool {
        if !raw {
            if name == "Enter" { return context?.multiline != true }
            if name == "Up" || name == "Down" { return context?.multiline != true }
            return name == "Escape" || name == "Tab"
        }
        // A bare Return or Backspace stays in UIKit's text pipeline with the
        // characters around it. Sent from here, one in a burst of fast key
        // presses overtakes text still on its way: "seq 1 300" then Return
        // ran "seq" alone.
        let chorded = !flags.intersection([.shift, .control, .alternate, .command]).isEmpty
        if name == "Enter" || name == "Backspace" { return chorded }
        // Option-only characters/dead keys stay UIKit-owned unless the
        // person explicitly chose Option as Meta in terminal Settings.
        if name != nil { return true }
        return flags.contains(.control) || flags.contains(.command)
            || (flags.contains(.alternate) && context?.optionAsMeta == true)
    }

    private func clipboardCommand(_ characters: String, flags: UIKeyModifierFlags) -> Bool {
        guard flags.intersection([.command, .control, .alternate]) == .command else { return false }
        switch characters.lowercased() {
        case "c": copy(nil)
        case "v": paste(nil)
        case "a": selectAll(nil)
        default: return false
        }
        return true
    }
    func textViewDidChange(_ textView: UITextView) { publish() }
    func textViewDidChangeSelection(_ textView: UITextView) {
        guard mutationDepth == 0, !synchronizing, markedTextRange == nil,
              !dictating, composition == nil, let captured = context else { return }
        if raw {
            // A keyboard moved the caret (a third-party spacebar drag): each
            // character it moved is an arrow, and the caret goes back.
            let moved = selectedRange.length == 0 ? selectedRange.location - 1 : 0
            programmatic { selectedRange = NSRange(location: 1, length: 0) }
            for _ in 0..<abs(moved) { named(moved < 0 ? "Left" : "Right") }
        } else {
            selection.update(selectedRange)
            emit(["op":"selection", "anchor":selection.anchor,
                  "focus":selection.focus], captured)
        }
    }
    // The system keyboard's spacebar trackpad. Left to UIKit it would walk
    // the caret through the two-sentinel document by text geometry; in raw
    // capture the finger's travel becomes arrows and the caret stays put.
    override func beginFloatingCursor(at point: CGPoint) {
        guard raw, !composing else { return super.beginFloatingCursor(at: point) }
        trackpad = Trackpad(last: point)
    }
    override func updateFloatingCursor(at point: CGPoint) {
        guard trackpad != nil else { return super.updateFloatingCursor(at: point) }
        for name in trackpad!.keys(to: point) { named(name) }
    }
    override func endFloatingCursor() {
        guard trackpad != nil else { return super.endFloatingCursor() }
        trackpad = nil
    }

    func textViewDidEndEditing(_ textView: UITextView) {
        guard !synchronizing, !covered, let captured = context else { return }
        dismissedToken = captured.token
        context = nil
        composition = nil
        didDismiss?(captured)
    }
    override var accessibilityValue: String? {
        get { raw ? (text ?? "").replacingOccurrences(of: Self.sentinel, with: "") : text }
        set {}
    }
}

/// Spacebar-trackpad travel as arrow keys, as phux-mobile's RawTrackpad did.
struct Trackpad {
    /// Points of floating-cursor travel per arrow. The keyboard already
    /// scales the finger up about 2.5x, so a cell's width (8pt) sent an
    /// arrow for every 3pt of finger: too twitchy to land a caret. This is
    /// about 7pt of finger, the arrow pad's step.
    static let step: CGFloat = 18
    /// A row is taller than a cell is wide, and a sideways swipe drifts.
    static let rowStep: CGFloat = 48
    var last: CGPoint
    var travel: CGFloat = 0
    var rise: CGFloat = 0

    /// The arrows the move to `point` is worth. A column step clears the
    /// vertical travel, so a sideways swipe's drift never adds up to a row.
    mutating func keys(to point: CGPoint) -> [String] {
        travel += point.x - last.x
        rise += point.y - last.y
        last = point
        let columns = Int((travel / Self.step).rounded(.towardZero))
        if columns != 0 {
            travel -= CGFloat(columns) * Self.step
            rise = 0
            return Array(repeating: columns < 0 ? "Left" : "Right", count: abs(columns))
        }
        let rows = Int((rise / Self.rowStep).rounded(.towardZero))
        rise -= CGFloat(rows) * Self.rowStep
        return Array(repeating: rows < 0 ? "Up" : "Down", count: abs(rows))
    }
}
