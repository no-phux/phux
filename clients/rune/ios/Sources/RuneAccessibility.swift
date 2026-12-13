import UIKit

/// VoiceOver, Switch Control and Voice Control over Rune's own drawing.
///
/// Rune draws into one Metal layer, which UIKit cannot see into. Its
/// accessibility tree (`phux_rune_ios_tree`: roles, names, values, states,
/// actions and bounds in view points) becomes one `UIAccessibilityElement`
/// per stop a reader makes, in the tree's reading order. A control UIKit
/// already draws as Liquid Glass keeps its own button, in the place Rune's
/// tree gives it. What a reader asks of an element goes back to Rune by key
/// (`phux_rune_ios_accessibility_action`), through the handlers a finger
/// reaches; one Rune refuses falls back to a touch at the element.
@MainActor
final class RuneAccessibility {
    /// One stop for a reader, read from one tree node.
    struct Item: Hashable {
        /// The node's key, or its nearest keyed ancestor's and its path below.
        var id: String
        /// What Rune acts on; a node without one takes a touch.
        var key: String?
        var role: String
        var label: String
        var value: String?
        var hint: String?
        var states: Set<String>
        var actions: Set<String>
        var custom: [Custom]
        /// Where it shows, in view points (clipped to its list and the view).
        var frame: [Double]
        /// Whether all of it shows; one partly scrolled away is revealed on focus.
        var whole: Bool
        /// The scroll view a three-finger swipe over it scrolls.
        var scroller: Scroller?
        /// A UIKit control stands here instead.
        var native: Bool
    }

    struct Custom: Hashable { var id: Int; var name: String }
    struct Scroller: Hashable { var key: String; var actions: Set<String> }

    /// What a tree reads as: its stops, the dialogs that make its screen,
    /// and what its live regions say.
    struct Reading: Equatable {
        var items: [Item] = []
        var screens: [String] = []
        var live = ""
    }

    /// What changed since the reader last heard: VoiceOver moves to a new
    /// screen, or re-reads a changed layout in place.
    enum Change: Equatable { case none, content, layout, screen }

    /// The tree now; nil when Rune can't say (no surface yet).
    var tree: () -> [String: Any]? = { nil }
    /// UIKit's own controls by Rune key.
    var natives: () -> [String: UIView] = { [:] }
    /// Ask Rune for `verb` on `key` (Bridge.h); true when it queued.
    var act: (String, String) -> Bool = { _, _ in false }

    private weak var host: UIView?
    private var pool: [String: RuneElement] = [:]
    private(set) var reading = Reading()
    private(set) var elements: [Any] = []
    /// The reading VoiceOver last heard about.
    private var heard = Reading()
    private var stale = true
    private var pending: DispatchWorkItem?

    init(host: UIView) { self.host = host }

    /// Whether a reader that follows notifications is on now. Voice Control
    /// and Full Keyboard Access read `accessibilityElements` when they ask.
    static var listening: Bool { UIAccessibility.isVoiceOverRunning || UIAccessibility.isSwitchControlRunning }

    /// A frame drew: the tree may have moved. Read it again when asked, or
    /// shortly if a reader is listening, so it hears what changed.
    func frameDrew() {
        stale = true
        guard Self.listening, pending == nil else { return }
        let work = DispatchWorkItem { [weak self] in
            self?.pending = nil
            self?.announce()
        }
        pending = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.15, execute: work)
    }

    /// The elements now, for `accessibilityElements`.
    func current() -> [Any] {
        if stale { refresh() }
        return elements
    }

    /// Read the tree and tell VoiceOver what changed since it last heard.
    func announce() {
        refresh()
        let change = Self.change(from: heard, to: reading)
        let said = reading.live != heard.live ? reading.live : ""
        heard = reading
        switch change {
        case .screen: UIAccessibility.post(notification: .screenChanged, argument: nil)
        case .layout: UIAccessibility.post(notification: .layoutChanged, argument: nil)
        case .content, .none: break
        }
        if !said.isEmpty { UIAccessibility.post(notification: .announcement, argument: said) }
    }

    private func refresh() {
        stale = false
        guard let host, let tree = tree() else { return }
        let natives = natives()
        apply(Self.read(tree, natives: Set(natives.keys), bounds: host.bounds), natives: natives)
    }

    /// Make `reading` the elements, reusing each by id so VoiceOver's
    /// focus stays on the element it was on. A UIKit control the tree has
    /// no place for still reads, last.
    @discardableResult
    func apply(_ reading: Reading, natives: [String: UIView] = [:]) -> Change {
        let change = Self.change(from: self.reading, to: reading)
        self.reading = reading
        guard let host else { return change }
        var kept: [String: RuneElement] = [:]
        elements = reading.items.compactMap { item -> Any? in
            if item.native { return item.key.flatMap { natives[$0] } }
            let element = pool[item.id] ?? RuneElement(accessibilityContainer: host)
            element.configure(item, reader: self)
            kept[item.id] = element
            return element
        }
        let placed = Set(reading.items.filter(\.native).compactMap(\.key))
        elements += natives.filter { !placed.contains($0.key) }.sorted { $0.key < $1.key }.map(\.value)
        pool = kept
        return change
    }

    static func change(from old: Reading, to new: Reading) -> Change {
        if old.screens != new.screens { return .screen }
        if old.items.map(\.id) != new.items.map(\.id) { return .layout }
        return old == new ? .none : .content
    }

    // MARK: What a reader asks

    func activate(_ item: Item) -> Bool {
        guard let key = item.key else { return false }
        if item.actions.contains("click") { return perform(key, "click") }
        return item.actions.contains("focus") && perform(key, "focus")
    }

    func perform(_ key: String, _ verb: String) -> Bool {
        let done = act(key, verb)
        if done { stale = true }
        return done
    }

    /// A three-finger swipe. VoiceOver names the finger's direction: up
    /// brings what is below into view, left the page to the right.
    func scroll(_ item: Item?, _ direction: UIAccessibilityScrollDirection) -> Bool {
        let verb: String? = switch direction {
        case .up: "scroll-down"
        case .down: "scroll-up"
        case .left: "scroll-right"
        case .right: "scroll-left"
        default: nil
        }
        if let verb, let scroller = item?.scroller, scroller.actions.contains(verb) {
            return perform(scroller.key, verb)
        }
        return page(direction)
    }

    /// Sideways, with nothing to scroll: the tab or session beside, as a
    /// finger's swipe pages them.
    func page(_ direction: UIAccessibilityScrollDirection) -> Bool {
        switch direction {
        case .left, .next: perform("", "page-forward")
        case .right, .previous: perform("", "page-back")
        default: false
        }
    }

    /// The scrub gesture: the page on top goes, as its close control does.
    func escape() -> Bool { perform("", "escape") }

    /// Focus landed on a row its list shows only part of: scroll it in.
    func reveal(_ item: Item) {
        guard !item.whole, let key = item.key, item.actions.contains("scroll-into-view") else { return }
        _ = perform(key, "scroll-into-view")
    }
}

/// One of Rune's nodes as UIKit's element for it.
@MainActor
final class RuneElement: UIAccessibilityElement {
    private(set) var item: RuneAccessibility.Item?
    private weak var reader: RuneAccessibility?

    func configure(_ item: RuneAccessibility.Item, reader: RuneAccessibility) {
        self.reader = reader
        guard item != self.item else { return }
        self.item = item
        let f = item.frame
        accessibilityFrameInContainerSpace = CGRect(x: f[0], y: f[1], width: f[2], height: f[3])
        accessibilityIdentifier = item.key
        accessibilityLabel = item.label
        accessibilityValue = item.value
        accessibilityHint = item.hint
        accessibilityTraits = RuneAccessibility.traits(item)
        accessibilityCustomActions = RuneAccessibility.customActions(item, reader: reader)
    }

    override func accessibilityActivate() -> Bool {
        guard let item, let reader else { return false }
        return reader.activate(item)
    }
    override func accessibilityIncrement() {
        if let key = item?.key { _ = reader?.perform(key, "increment") }
    }
    override func accessibilityDecrement() {
        if let key = item?.key { _ = reader?.perform(key, "decrement") }
    }
    override func accessibilityScroll(_ direction: UIAccessibilityScrollDirection) -> Bool {
        reader?.scroll(item, direction) ?? false
    }
    override func accessibilityPerformEscape() -> Bool { reader?.escape() ?? false }
    override func accessibilityElementDidBecomeFocused() {
        if let item { reader?.reveal(item) }
    }
}

extension RuneAccessibility {
    /// UIKit's traits for what Rune says the node is and does.
    static func traits(_ item: Item) -> UIAccessibilityTraits {
        var traits = roleTraits[item.role] ?? []
        if item.actions.contains("increment") || item.actions.contains("decrement") { traits.insert(.adjustable) }
        if traits.isEmpty && item.actions.contains("click") { traits.insert(.button) }
        if item.states.contains("selected") || item.states.contains("checked") { traits.insert(.selected) }
        if item.states.contains("disabled") { traits.insert(.notEnabled) }
        return traits
    }

    private static let roleTraits: [String: UIAccessibilityTraits] = [
        "button": .button, "default-button": .button, "tab": .button, "menu-item": .button,
        "list-box-option": .button, "check-box": .toggleButton, "switch": .toggleButton,
        "radio-button": .button, "link": .link, "heading": .header, "image": .image,
        "label": .staticText, "status": .staticText, "alert": .staticText,
        "search-input": .searchField, "slider": .adjustable,
        "spin-button": .adjustable, "terminal": [.staticText, .updatesFrequently],
    ]

    /// The rotor's actions: the node's own (Rename tab, Close tab), its
    /// hold menu, and folding.
    static func customActions(_ item: Item, reader: RuneAccessibility) -> [UIAccessibilityCustomAction] {
        guard let key = item.key else { return [] }
        var named = item.custom.map { ($0.name, "custom:\($0.id)") }
        let offered = [("Show menu", "context-menu"), ("Expand", "expand"), ("Collapse", "collapse")]
        named += offered.filter { item.actions.contains($0.1) && !foldShown(item, $0.1) }
        return named.map { name, verb in
            UIAccessibilityCustomAction(name: name) { [weak reader] _ in reader?.perform(key, verb) ?? false }
        }
    }

    /// Expand is offered only folded, Collapse only unfolded.
    private static func foldShown(_ item: Item, _ verb: String) -> Bool {
        (verb == "expand" && item.states.contains("expanded")) ||
            (verb == "collapse" && item.states.contains("collapsed"))
    }
}
