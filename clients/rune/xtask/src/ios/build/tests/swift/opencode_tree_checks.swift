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

// A scroll region inside the current pane, by the producer's own shape.
func scroll(
    _ key: String,
    _ range: [Double],
    _ actions: [String] = ["focus", "scroll-up", "scroll-down", "set-scroll-offset"],
    _ bounds: [Double] = [0.0, 100.0, 393.0, 600.0]
) -> [String: Any] {
    ["role": "region", "key": key, "bounds": bounds, "actions": actions, "scroll": range]
}

// The current pane's own live overflowing region is eligible even though
// the producer calls it a region, not a scroll-view.
let scrolling = window([
    pane("@3", 0, [timeline("@3"), scroll("scroll-ses_original", [0.0, 120.0, 480.0])])
])
precondition(
    QualificationOpenCodeTree.timelineScrollKey(
        tree: scrolling, viewport: viewport, action: action, screens: []
    ) == "scroll-ses_original",
    "the current pane's overflowing region must be eligible"
)

// An inert zero-range sibling drawn before the active pane must not win.
let staleSibling = window([
    pane("@5", 0, [scroll("scroll-ses_launched", [0.0, 0.0, 0.0])], ["disabled"]),
    pane("@3", 0, [timeline("@3"), scroll("scroll-ses_original", [0.0, 300.0, 300.0])]),
])
precondition(
    QualificationOpenCodeTree.timelineScrollKey(
        tree: staleSibling, viewport: viewport, action: action, screens: []
    ) == "scroll-ses_original",
    "a stale sibling's zero-range scroll must not win"
)

// Pinned Rune advertises scroll-up with no vertical travel while the live
// timeline has no messages yet: the action alone is not eligibility.
let loading = window([
    pane("@3", 0, [timeline("@3"), scroll("scroll-ses_loading", [0.0, 0.0, 0.0])])
])
precondition(
    QualificationOpenCodeTree.timelineScrollKey(
        tree: loading, viewport: viewport, action: action, screens: []
    ) == nil,
    "advertised scroll-up without vertical travel must not be eligible"
)

// At the top of a real range is still eligible: the engine checks range.
let atTop = window([
    pane("@3", 0, [timeline("@3"), scroll("scroll-ses_top", [0.0, 0.0, 300.0])])
])
precondition(
    QualificationOpenCodeTree.timelineScrollKey(
        tree: atTop, viewport: viewport, action: action, screens: []
    ) == "scroll-ses_top",
    "zero offset with positive vertical travel must be eligible"
)

precondition(
    QualificationOpenCodeTree.timelineScrollKey(
        tree: window([pane("@3", 0, [timeline("@3")])]),
        viewport: viewport,
        action: action,
        screens: []
    ) == nil,
    "a pane without its own scroll region must not be eligible"
)

precondition(
    QualificationOpenCodeTree.timelineScrollKey(
        tree: window([
            pane("@3", 0, [scroll("scroll-ses_no_action", [0.0, 120.0, 480.0], ["scroll-down"])])
        ]),
        viewport: viewport,
        action: action,
        screens: []
    ) == nil,
    "a scroll region without scroll-up must not be eligible"
)

precondition(
    QualificationOpenCodeTree.timelineScrollKey(
        tree: window([
            pane("@3", 0, [timeline("@3"), scroll("scroll-ses_malformed", [0.0, 120.0])])
        ]),
        viewport: viewport,
        action: action,
        screens: []
    ) == nil,
    "a malformed scroll range must not be eligible"
)

precondition(
    QualificationOpenCodeTree.timelineScrollKey(
        tree: window([
            pane("@3", 0, [
                timeline("@3"),
                scroll("scroll-ses_offscreen", [0.0, 120.0, 480.0], ["scroll-up"], [0.0, 900.0, 393.0, 600.0]),
            ])
        ]),
        viewport: viewport,
        action: action,
        screens: []
    ) == nil,
    "an off-screen scroll region must not be eligible"
)

precondition(
    QualificationOpenCodeTree.timelineScrollKey(
        tree: window([
            pane("@3", 0, [
                timeline("@3"),
                ["role": "group", "key": "inert-wrap", "inert": true,
                 "bounds": [0.0, 100.0, 393.0, 600.0],
                 "children": [scroll("scroll-ses_inert", [0.0, 120.0, 480.0])]],
            ])
        ]),
        viewport: viewport,
        action: action,
        screens: []
    ) == nil,
    "a scroll region under an inert ancestor must not be eligible"
)

// The scroll belongs to a sibling, not the current pane.
precondition(
    QualificationOpenCodeTree.timelineScrollKey(
        tree: window([
            pane("@5", 0, [scroll("scroll-ses_other", [0.0, 120.0, 480.0])]),
            pane("@3", 0, [timeline("@3")]),
        ]),
        viewport: viewport,
        action: action,
        screens: []
    ) == nil,
    "a sibling pane's scroll region must not be eligible"
)

precondition(
    QualificationOpenCodeTree.timelineScrollKey(
        tree: window([
            pane("@3", 0, [timeline("@3"), scroll("scroll-one", [0.0, 120.0, 480.0]),
                          scroll("scroll-two", [0.0, 120.0, 480.0])])
        ]),
        viewport: viewport,
        action: action,
        screens: []
    ) == nil,
    "two scroll regions in the current pane must be ambiguous"
)

precondition(
    QualificationOpenCodeTree.timelineScrollKey(
        tree: scrolling, viewport: viewport, action: action,
        screens: ["phone-navigation-layer-modal"]
    ) == nil,
    "a modal-covered stage has no current timeline"
)
precondition(
    QualificationOpenCodeTree.timelineScrollKey(
        tree: scrolling, viewport: viewport, action: nil, screens: []
    ) == nil,
    "a settling or clipped Open terminal action has no current timeline"
)
precondition(
    QualificationOpenCodeTree.timelineScrollKey(
        tree: window([
            pane("@3", 0, [timeline("@3"), scroll("scroll-ses_a", [0.0, 120.0, 480.0])]),
            pane("@4", 0, [timeline("@4"), scroll("scroll-ses_b", [0.0, 120.0, 480.0])]),
        ]),
        viewport: viewport,
        action: action,
        screens: []
    ) == nil,
    "two current panes are a transition, not a scroll target"
)
