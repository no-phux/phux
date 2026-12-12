import UIKit

/// Read-only projections of the phone's OpenCode surface, shared by the
/// in-app launch and reconnect probes. Rows, panes and actions are matched by
/// Rune key and rendered tree structure; no session title is ever identity.
@MainActor
enum QualificationOpenCodeView {
    static func element(_ surface: RuneView, _ key: String) -> RuneElement? {
        _ = surface.reader.current()
        return surface.reader.elements.compactMap { $0 as? RuneElement }
            .first { $0.item?.key == key || $0.item?.id == key }
    }

    static func row(_ id: String) -> String { "phone-session-pane-\(id)" }

    /// The keys a resource row can carry: its session card, or Needs you.
    private static let rowPrefixes = ["phone-session-pane-", "phone-needs-you-pane-"]

    /// Every local resource row drawn now, once per resource. A row listed
    /// in both places keeps one id here.
    static func rows(_ surface: RuneView) -> [String] {
        _ = surface.reader.current()
        let ids = surface.reader.elements.compactMap { element -> String? in
            guard let key = (element as? RuneElement)?.item?.key else { return nil }
            for prefix in rowPrefixes where key.hasPrefix(prefix) {
                let id = String(key.dropFirst(prefix.count))
                return id.hasPrefix("@") ? id : nil
            }
            return nil
        }
        return Array(Set(ids)).sorted()
    }

    static func hasRow(_ surface: RuneView, _ id: String) -> Bool {
        rows(surface).contains(id)
    }

    /// The row element wherever Sessions lists it: the session card or the
    /// Needs you band.
    static func rowElement(_ surface: RuneView, _ id: String) -> RuneElement? {
        element(surface, row(id)) ?? element(surface, "phone-needs-you-pane-\(id)")
    }

    /// The one live, on-screen pane whose subtree carries the visible whole
    /// Open-terminal action. Off-screen split leaves, inert siblings, a
    /// leaving page and any modal or sheet are not the current pane.
    static func timelinePane(_ surface: RuneView) -> String? {
        _ = surface.reader.current()
        guard let tree = try? surface.bridge?.tree() else { return nil }
        return QualificationOpenCodeTree.timelinePane(
            tree: tree,
            viewport: surface.bounds,
            action: actionFrame(surface, "opencode-open-terminal", "Open terminal"),
            screens: surface.reader.reading.screens
        )
    }

    /// The one visible whole terminal grid, bound to its live on-screen pane
    /// card. The reader already clips off-screen/inert siblings.
    static func terminalPane(_ surface: RuneView) -> String? {
        _ = surface.reader.current()
        guard let tree = try? surface.bridge?.tree() else { return nil }
        let items = surface.reader.reading.items.map {
            QualificationOpenCodeTree.Item(key: $0.key, role: $0.role, whole: $0.whole)
        }
        return QualificationOpenCodeTree.terminalPane(
            tree: tree,
            items: items,
            viewport: surface.bounds,
            screens: surface.reader.reading.screens
        )
    }

    /// An exact timeline label, either as a whole visible stop or as an
    /// earlier drawn row above the viewport.
    static func seesLabel(_ surface: RuneView, _ text: String, whole: Bool) -> Bool {
        _ = surface.reader.current()
        return surface.reader.reading.items.contains {
            $0.role == "label" && $0.label == text && (!whole || $0.whole)
        }
    }

    static func seesAction(_ surface: RuneView, _ key: String, _ label: String) -> Bool {
        actionFrame(surface, key, label) != nil
    }

    /// The whole visible action's frame, which the current pane must contain.
    static func actionFrame(_ surface: RuneView, _ key: String, _ label: String) -> CGRect? {
        _ = surface.reader.current()
        guard let item = surface.reader.reading.items.first(where: {
            $0.key == key && $0.role == "button" && $0.label == label && $0.whole
        }) else { return nil }
        let f = item.frame
        return CGRect(x: f[0], y: f[1], width: f[2], height: f[3])
    }

    /// The exact words anywhere in Rune's own tree, including a drawn earlier
    /// turn the reader's viewport does not project. Persistence evidence
    /// only; never a visibility proof.
    static func treeHasLabel(_ surface: RuneView, _ text: String) -> Bool {
        guard let tree = try? surface.bridge?.tree() else { return false }
        return treeHas(tree, text)
    }

    private static func treeHas(_ node: [String: Any], _ text: String) -> Bool {
        if node["name"] as? String == text || node["value"] as? String == text { return true }
        return (node["children"] as? [[String: Any]] ?? []).contains {
            treeHas($0, text)
        }
    }

    /// The timeline's own scroll view, by its Rune key.
    static func scrollKey(_ surface: RuneView) -> String? {
        guard let tree = try? surface.bridge?.tree() else { return nil }
        return scrollKey(tree)
    }

    private static func scrollKey(_ node: [String: Any]) -> String? {
        if let key = node["key"] as? String, key.hasPrefix("scroll-") { return key }
        for child in node["children"] as? [[String: Any]] ?? [] {
            if let found = scrollKey(child) { return found }
        }
        return nil
    }
}
