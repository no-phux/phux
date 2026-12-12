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

    /// Sessions is the page on top of the stage; the pane beneath it is not
    /// what a person is looking at.
    static func onSessions(_ surface: RuneView) -> Bool {
        _ = surface.reader.current()
        return surface.reader.reading.screens.contains("phone-navigation-layer-modal")
    }

    /// The one keyed pane card whose subtree contains `key`: the actual
    /// resource on screen, never a global row or a title.
    static func pane(_ surface: RuneView, containing key: String) -> String? {
        guard let tree = try? surface.bridge?.tree() else { return nil }
        return pane(in: tree) { subtree($0, hasKey: key) }
    }

    /// The one keyed pane card whose subtree draws `role`: a terminal pane.
    static func pane(_ surface: RuneView, withRole role: String) -> String? {
        guard let tree = try? surface.bridge?.tree() else { return nil }
        return pane(in: tree) { subtree($0, hasRole: role) }
    }

    private static func pane(
        in tree: [String: Any],
        containing matches: ([String: Any]) -> Bool
    ) -> String? {
        var found: String?
        var count = 0
        func walk(_ node: [String: Any]) {
            if let id = paneID(node), matches(node) {
                found = id
                count += 1
            }
            for child in node["children"] as? [[String: Any]] ?? [] {
                walk(child)
            }
        }
        walk(tree)
        return count == 1 ? found : nil
    }

    /// A pane card's local resource id (`pane-@4` → `@4`).
    private static func paneID(_ node: [String: Any]) -> String? {
        guard let key = node["key"] as? String, key.hasPrefix("pane-") else { return nil }
        let id = key.dropFirst("pane-".count)
        guard id.first == "@", id.dropFirst().allSatisfy(\.isNumber) else { return nil }
        return String(id)
    }

    private static func subtree(_ node: [String: Any], hasKey key: String) -> Bool {
        if node["key"] as? String == key { return true }
        return (node["children"] as? [[String: Any]] ?? []).contains {
            subtree($0, hasKey: key)
        }
    }

    private static func subtree(_ node: [String: Any], hasRole role: String) -> Bool {
        if node["role"] as? String == role { return true }
        return (node["children"] as? [[String: Any]] ?? []).contains {
            subtree($0, hasRole: role)
        }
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
        _ = surface.reader.current()
        return surface.reader.reading.items.contains {
            $0.key == key && $0.role == "button" && $0.label == label && $0.whole
        }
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
