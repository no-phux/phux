import CoreGraphics

/// The pane selection the native probe makes, free of UIKit so the host
/// contract harness can execute it with inert trees.
///
/// A phone stage can contain every split leaf: the focused pane on screen and
/// off-screen, inert siblings. A leaving page can still overlap for a frame.
/// Only one live, viewport-intersecting pane is the current resource, and a
/// modal or sheet means no stage pane is current at all.
enum QualificationOpenCodeTree {
    struct Item {
        let key: String?
        let role: String
        let whole: Bool
    }

    /// The one current pane's own live overflowing timeline scroll region.
    ///
    /// Pinned Rune advertises `scroll-up` for a scroll node with a zero
    /// vertical range, and the engine refuses that action; the producer also
    /// draws a live timeline before its messages arrive. Only the current
    /// pane's own scroll region with real vertical travel is eligible.
    static func timelineScrollKey(
        tree: [String: Any],
        viewport: CGRect,
        action: CGRect?,
        screens: [String]
    ) -> String? {
        guard screens.isEmpty, let action else { return nil }
        let panes = matchingPanes(tree, viewport) { node in
            subtree(node, hasKey: "opencode-open-terminal") && contains(node, action)
        }
        guard panes.count == 1, let pane = panes.first else { return nil }
        var found: [String] = []
        collectScrollKeys(pane, viewport, into: &found)
        return found.count == 1 ? found.first : nil
    }

    /// The one visible, non-inert pane whose subtree carries the timeline's
    /// visible whole Open-terminal action.
    static func timelinePane(
        tree: [String: Any],
        viewport: CGRect,
        action: CGRect?,
        screens: [String]
    ) -> String? {
        guard screens.isEmpty, let action else { return nil }
        return pane(tree, viewport) { node in
            subtree(node, hasKey: "opencode-open-terminal") && contains(node, action)
        }
    }

    /// The one visible whole terminal grid's pane: the reader's item and the
    /// keyed pane card must name the same resource.
    static func terminalPane(
        tree: [String: Any],
        items: [Item],
        viewport: CGRect,
        screens: [String]
    ) -> String? {
        guard screens.isEmpty else { return nil }
        let grids = items.filter { $0.role == "terminal" && $0.whole }
        guard grids.count == 1, let key = grids[0].key, let id = gridID(key) else { return nil }
        guard let matched = pane(tree, viewport, where: { subtree($0, hasKey: key) }) else {
            return nil
        }
        return matched == id ? matched : nil
    }

    private static func pane(
        _ tree: [String: Any],
        _ viewport: CGRect,
        where matches: ([String: Any]) -> Bool
    ) -> String? {
        let found = matchingPanes(tree, viewport, where: matches).compactMap(paneID)
        return found.count == 1 ? found.first : nil
    }

    /// Every live, viewport-intersecting pane whose subtree matches.
    private static func matchingPanes(
        _ tree: [String: Any],
        _ viewport: CGRect,
        where matches: ([String: Any]) -> Bool
    ) -> [[String: Any]] {
        var found: [[String: Any]] = []
        func walk(_ node: [String: Any]) {
            guard live(node) else { return }
            if paneID(node) != nil, intersects(node, viewport), matches(node) {
                found.append(node)
            }
            for child in node["children"] as? [[String: Any]] ?? [] {
                walk(child)
            }
        }
        walk(tree)
        return found
    }

    /// Every live visible overflowing scroll region inside `node`.
    private static func collectScrollKeys(
        _ node: [String: Any],
        _ viewport: CGRect,
        into found: inout [String]
    ) {
        guard live(node), intersects(node, viewport) else { return }
        if let key = scrollKey(node) { found.append(key) }
        for child in node["children"] as? [[String: Any]] ?? [] {
            if paneID(child) != nil { continue }
            collectScrollKeys(child, viewport, into: &found)
        }
    }

    /// A node's key when it is a live-up scroll region with real travel.
    private static func scrollKey(_ node: [String: Any]) -> String? {
        guard let key = node["key"] as? String, key.hasPrefix("scroll-") else { return nil }
        guard scrollsUp(node), overflowsVertically(node) else { return nil }
        return key
    }

    private static func scrollsUp(_ node: [String: Any]) -> Bool {
        ((node["actions"] as? [String]) ?? []).contains("scroll-up")
    }

    private static func overflowsVertically(_ node: [String: Any]) -> Bool {
        guard let scroll = node["scroll"] as? [Double], scroll.count >= 3 else { return false }
        return scroll[2] > 0.0
    }

    private static func paneID(_ node: [String: Any]) -> String? {
        guard let key = node["key"] as? String, key.hasPrefix("pane-") else { return nil }
        let id = key.dropFirst("pane-".count)
        guard id.first == "@", id.dropFirst().allSatisfy(\.isNumber) else { return nil }
        return String(id)
    }

    private static func gridID(_ key: String) -> String? {
        guard key.hasPrefix("grid-") else { return nil }
        let id = key.dropFirst("grid-".count)
        guard id.first == "@", id.dropFirst().allSatisfy(\.isNumber) else { return nil }
        return String(id)
    }

    /// Inert subtrees are disabled, and some also carry an explicit mark.
    private static func live(_ node: [String: Any]) -> Bool {
        if node["inert"] as? Bool == true { return false }
        return !((node["states"] as? [String]) ?? []).contains("disabled")
    }

    private static func intersects(_ node: [String: Any], _ viewport: CGRect) -> Bool {
        guard let rect = rect(node) else { return false }
        let shown = rect.intersection(viewport)
        return !shown.isNull && shown.width >= 1 && shown.height >= 1
    }

    private static func contains(_ node: [String: Any], _ action: CGRect) -> Bool {
        guard let rect = rect(node) else { return false }
        return rect.contains(CGPoint(x: action.midX, y: action.midY))
    }

    private static func rect(_ node: [String: Any]) -> CGRect? {
        guard let b = node["bounds"] as? [Double], b.count == 4, b[2] >= 1, b[3] >= 1 else {
            return nil
        }
        return CGRect(x: CGFloat(b[0]), y: CGFloat(b[1]),
                      width: CGFloat(b[2]), height: CGFloat(b[3]))
    }

    private static func subtree(_ node: [String: Any], hasKey key: String) -> Bool {
        if node["key"] as? String == key { return true }
        return (node["children"] as? [[String: Any]] ?? []).contains {
            subtree($0, hasKey: key)
        }
    }
}
