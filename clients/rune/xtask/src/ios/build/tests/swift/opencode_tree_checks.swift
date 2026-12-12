import CoreGraphics
import Foundation

let viewport = CGRect(x: 0, y: 0, width: 393, height: 852)

func window(_ panes: [[String: Any]]) -> [String: Any] {
    ["role": "window", "bounds": [0.0, 0.0, 393.0, 852.0], "children": panes]
}

func pane(
    _ id: String,
    _ x: Double,
    _ children: [[String: Any]],
    _ states: [String] = []
) -> [String: Any] {
    var node: [String: Any] = [
        "role": "generic",
        "key": "pane-\(id)",
        "bounds": [x, 0.0, 393.0, 852.0],
        "children": children,
    ]
    if !states.isEmpty { node["states"] = states }
    return node
}

func terminal(_ id: String) -> [String: Any] {
    ["role": "terminal", "key": "grid-\(id)", "bounds": [0.0, 0.0, 393.0, 852.0]]
}

func timeline(_ id: String) -> [String: Any] {
    [
        "role": "region",
        "key": "opencode-\(id)",
        "bounds": [0.0, 0.0, 393.0, 852.0],
        "children": [
            [
                "role": "button",
                "key": "opencode-open-terminal",
                "label": "Open terminal",
                "bounds": [0.0, 0.0, 100.0, 44.0],
            ]
        ],
    ]
}

let grid = QualificationOpenCodeTree.Item(key: "grid-@2", role: "terminal", whole: true)
let action = CGRect(x: 0, y: 0, width: 100, height: 44)

// The split stage keeps its off-screen sibling in the same tree; only the
// focused pane is the current terminal.
let split = window([
    pane("@1", -500, [terminal("@1")]),
    pane("@2", 0, [terminal("@2")]),
])
precondition(
    QualificationOpenCodeTree.terminalPane(
        tree: split, items: [grid], viewport: viewport, screens: []
    ) == "@2",
    "the off-screen split sibling must not be current"
)

// Two on-screen panes are a transition, not a current pane.
let twoTimelines = window([
    pane("@3", 0, [timeline("@3")]),
    pane("@4", 0, [timeline("@4")]),
])
precondition(
    QualificationOpenCodeTree.timelinePane(
        tree: twoTimelines, viewport: viewport, action: action, screens: []
    ) == nil,
    "two visible panes must be ambiguous"
)

let visibleTimeline = window([pane("@3", 0, [timeline("@3")])])
precondition(
    QualificationOpenCodeTree.timelinePane(
        tree: visibleTimeline, viewport: viewport, action: action, screens: []
    ) == "@3",
    "the visible pane with its whole action must be current"
)
precondition(
    QualificationOpenCodeTree.timelinePane(
        tree: visibleTimeline, viewport: viewport, action: nil, screens: []
    ) == nil,
    "a clipped or settling action is not current"
)
precondition(
    QualificationOpenCodeTree.timelinePane(
        tree: visibleTimeline,
        viewport: viewport,
        action: action,
        screens: ["phone-navigation-layer-modal"]
    ) == nil,
    "a modal-covered stage is not current"
)

let offscreenTimeline = window([pane("@3", -500, [timeline("@3")])])
precondition(
    QualificationOpenCodeTree.timelinePane(
        tree: offscreenTimeline, viewport: viewport, action: action, screens: []
    ) == nil,
    "an off-screen leaving pane is not current"
)

let inertTimeline = window([pane("@2", 0, [timeline("@2")], ["disabled"])])
precondition(
    QualificationOpenCodeTree.timelinePane(
        tree: inertTimeline, viewport: viewport, action: action, screens: []
    ) == nil,
    "an inert pane is not current"
)

let mismatchedGrid = window([pane("@2", 0, [terminal("@1")])])
precondition(
    QualificationOpenCodeTree.terminalPane(
        tree: mismatchedGrid, items: [grid], viewport: viewport, screens: []
    ) == nil,
    "the terminal item and pane card must name the same resource"
)

let twoGrids = [grid, QualificationOpenCodeTree.Item(key: "grid-@1", role: "terminal", whole: true)]
precondition(
    QualificationOpenCodeTree.terminalPane(
        tree: split, items: twoGrids, viewport: viewport, screens: []
    ) == nil,
    "two visible terminal grids are ambiguous"
)
precondition(
    QualificationOpenCodeTree.terminalPane(
        tree: split, items: [grid], viewport: viewport, screens: ["sheet"]
    ) == nil,
    "a sheet-covered terminal is not current"
)
