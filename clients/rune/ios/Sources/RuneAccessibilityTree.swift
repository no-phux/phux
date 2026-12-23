import UIKit

/// Which of Rune's nodes a reader stops on, in reading order.
///
/// A control (a button, a tab, a row, a field, the terminal) is one stop,
/// and the labels drawn inside it are its value; a heading, a label and a
/// named group with nothing to stop on inside are text. Groups are walked
/// through. A node a UIKit control stands for leaves its place to that
/// control. A node off screen is left out unless a list it is in can scroll
/// it in.
extension RuneAccessibility {
    static func read(_ tree: [String: Any], natives: Set<String>, bounds: CGRect) -> Reading {
        var walk = Walk(natives: natives, bounds: bounds)
        walk.visit(tree, id: "", clip: Clip(rect: bounds, scroller: nil))
        return Reading(items: walk.items, screens: walk.screens, live: walk.live.joined(separator: " "))
    }
}

/// Roles a reader hears as one thing: what they draw inside is theirs.
private let leafRoles: Set<String> = [
    "button", "default-button", "tab", "link", "check-box", "switch", "radio-button", "slider",
    "spin-button", "list-item", "menu-item", "menu-item-check-box", "menu-item-radio",
    "list-box-option", "text-input", "search-input", "multiline-text-input", "password-input",
    "combo-box", "editable-combo-box", "terminal", "image", "label",
]
/// Roles that are worth a stop for their words alone.
private let textRoles: Set<String> = ["heading", "status", "alert"]
/// Rune's synthetic live announcer: an unkeyed one-point status leaf
/// directly under the window, read as speech and never as a stop.
private let announcerBounds = CGRect(x: 0, y: 0, width: 1, height: 1)
/// Actions that make a node something to do rather than something to read.
private let doing: Set<String> = ["click", "increment", "decrement", "custom-action", "expand", "collapse"]
private let scrolling: Set<String> = ["scroll-up", "scroll-down", "scroll-left", "scroll-right"]

/// Where a node's children can show: the view, narrowed by each list
/// they are in, and the nearest such list.
private struct Clip {
    var rect: CGRect
    var scroller: RuneAccessibility.Scroller?
}

/// One node of `phux_rune_ios_tree`, read.
private struct Node {
    let raw: [String: Any]
    var key: String? { raw["key"] as? String }
    var role: String { raw["role"] as? String ?? "" }
    var name: String { raw["name"] as? String ?? "" }
    var value: String? { (raw["value"] as? String).flatMap { $0.isEmpty ? nil : $0 } }
    var states: Set<String> { Set(raw["states"] as? [String] ?? []) }
    var actions: Set<String> { Set(raw["actions"] as? [String] ?? []) }
    var children: [Node] { (raw["children"] as? [[String: Any]] ?? []).map(Node.init) }
    var rect: CGRect? {
        guard let b = raw["bounds"] as? [Double], b.count == 4, b[2] >= 1, b[3] >= 1 else { return nil }
        return CGRect(x: b[0], y: b[1], width: b[2], height: b[3])
    }
    var custom: [RuneAccessibility.Custom] {
        (raw["customActions"] as? [[String: Any]] ?? []).compactMap { action in
            guard let id = action["id"] as? Int, let name = action["description"] as? String else { return nil }
            return RuneAccessibility.Custom(id: id, name: name)
        }
    }
    var screen: Bool { role == "dialog" || role == "alert-dialog" || states.contains("modal") }
    var live: Bool { states.contains("live-polite") || states.contains("live-assertive") }
    /// Rune's exact synthetic announcer shape, never a reader stop.
    var announcer: Bool {
        role == "status" && key == nil && live && children.isEmpty && rect == announcerBounds
    }
    var acts: Bool { !actions.isDisjoint(with: doing) }
    /// A status or alert with nothing to do inside: its text is the stop.
    var textHolder: Bool { (role == "status" || role == "alert") && !actsInside }
    var named: Bool { !name.isEmpty || value != nil || (textHolder && !textInside.isEmpty) }
    /// A stop of its own: something to do, or words worth hearing.
    var stop: Bool { named && (acts || leafRoles.contains(role) || textRoles.contains(role)) }
    /// Whether anything inside is a stop of its own to do.
    var actsInside: Bool { children.contains { $0.acts || $0.actsInside } }
    /// One thing: its insides are its value.
    var whole: Bool { (leafRoles.contains(role) || textHolder) && !actsInside }
    /// The words a reader hears for it, from its name, value, or the text
    /// a status or alert holds inside.
    var label: String {
        if !name.isEmpty { return name }
        if let value { return value }
        return textHolder ? textInside.joined(separator: ", ") : ""
    }
    /// The words drawn inside it that its name doesn't already say.
    var inside: [String] {
        children.flatMap { child -> [String] in
            let words = child.name.isEmpty ? child.value ?? "" : child.name
            return words.isEmpty ? child.inside : [words] + child.inside
        }
    }
    /// The words a status or alert holds, with blank text left out.
    var textInside: [String] {
        inside.filter { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    }
}

private struct Walk {
    let natives: Set<String>
    let bounds: CGRect
    var items: [RuneAccessibility.Item] = []
    var screens: [String] = []
    var live: [String] = []

    mutating func visit(_ raw: [String: Any], id: String, clip: Clip) {
        visit(Node(raw: raw), id: id, clip: clip, parentRole: "")
    }

    private mutating func visit(_ node: Node, id: String, clip: Clip, parentRole: String) {
        if node.screen { screens.append(id) }
        recordLive(node)
        if isAnnouncer(node, under: parentRole) { return }
        if appendNative(node) { return }
        let before = items.count
        let item = node.stop ? self.item(node, id: id, clip: clip) : nil
        if let item { items.append(item) }
        if item != nil && node.whole { return }
        let inner = narrowed(clip, by: node)
        for (index, child) in node.children.enumerated() {
            visit(child, id: child.key ?? "\(id)/\(index)", clip: inner, parentRole: node.role)
        }
        appendFallbackText(node, id: id, clip: clip, before: before)
    }

    /// Leave a UIKit control's place to it; true when it stands here.
    private mutating func appendNative(_ node: Node) -> Bool {
        guard let key = node.key, natives.contains(key) else { return false }
        items.append(native(key))
        return true
    }

    /// A named group with nothing inside to stop on is read as text.
    private mutating func appendFallbackText(_ node: Node, id: String, clip: Clip, before: Int) {
        guard items.count == before else { return }
        guard node.named, node.role != "window" else { return }
        if let text = item(node, id: id, clip: clip) {
            items.append(text)
        }
    }

    /// Record what a live region says; the reading order is decided below.
    private mutating func recordLive(_ node: Node) {
        guard node.live else { return }
        live += [node.name, node.value ?? ""].filter { !$0.isEmpty }
    }

    /// Whether `node` is Rune's synthetic announcer under the window.
    private func isAnnouncer(_ node: Node, under parentRole: String) -> Bool {
        parentRole == "window" && node.announcer
    }

    /// The clip `node`'s children show in: a scroll view's own rect.
    private func narrowed(_ clip: Clip, by node: Node) -> Clip {
        guard let key = node.key, let rect = node.rect, node.role == "scroll-view" else { return clip }
        let scroller = RuneAccessibility.Scroller(key: key, actions: node.actions.intersection(scrolling))
        return Clip(rect: clip.rect.intersection(rect), scroller: scroller)
    }

    /// `node` as a stop, if it shows or a list can scroll it in.
    private func item(_ node: Node, id: String, clip: Clip) -> RuneAccessibility.Item? {
        guard let rect = node.rect else { return nil }
        let whole = clip.rect.contains(rect)
        let shown = whole ? rect : rect.intersection(clip.rect)
        let visible = !shown.isNull && shown.width >= 1 && shown.height >= 1
        guard visible || clip.scroller != nil else { return nil }
        let frame = visible ? shown : rect
        let label = node.label
        var value = node.name.isEmpty ? nil : node.value
        if node.whole, value == nil {
            let words = node.textHolder ? node.textInside : node.inside
            let more = words.filter { !label.contains($0) }
            value = more.isEmpty ? nil : more.joined(separator: ", ")
        }
        return RuneAccessibility.Item(
            id: id, key: node.key, role: node.role, label: label, value: value,
            hint: (node.raw["description"] as? String).flatMap { $0.isEmpty ? nil : $0 }, states: node.states, actions: node.actions,
            custom: node.custom,
            frame: [frame.minX, frame.minY, frame.width, frame.height].map { Double($0) },
            whole: whole, scroller: clip.scroller, native: false)
    }

    private func native(_ key: String) -> RuneAccessibility.Item {
        RuneAccessibility.Item(id: key, key: key, role: "native", label: "", value: nil, hint: nil,
                               states: [], actions: [], custom: [], frame: [0, 0, 0, 0], whole: true,
                               scroller: nil, native: true)
    }
}
