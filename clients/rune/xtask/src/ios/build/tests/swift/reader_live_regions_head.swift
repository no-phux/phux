import Foundation
import CoreGraphics

/// The reader's own types, inert: the shipped tree code needs only these,
/// so this host test runs it without UIKit or the phone app.
enum RuneAccessibility {
    struct Item: Hashable {
        var id: String
        var key: String?
        var role: String
        var label: String
        var value: String?
        var hint: String?
        var states: Set<String>
        var actions: Set<String>
        var custom: [Custom]
        var frame: [Double]
        var whole: Bool
        var scroller: Scroller?
        var native: Bool
    }

    struct Custom: Hashable {
        var id: Int
        var name: String
    }

    struct Scroller: Hashable {
        var key: String
        var actions: Set<String>
    }

    struct Reading: Equatable {
        var items: [Item] = []
        var screens: [String] = []
        var live = ""
    }
}

func readerTree(_ children: [[String: Any]]) -> [String: Any] {
    ["role": "window", "name": "phux", "bounds": [0.0, 0.0, 393.0, 852.0], "children": children]
}

func readerNode(
    _ role: String,
    key: String? = nil,
    name: String? = nil,
    value: String? = nil,
    description: String? = nil,
    states: [String] = [],
    actions: [String] = [],
    bounds: [Double] = [16.0, 300.0, 361.0, 22.0],
    children: [[String: Any]] = []
) -> [String: Any] {
    var node: [String: Any] = ["role": role, "bounds": bounds]
    if let key { node["key"] = key }
    if let name { node["name"] = name }
    if let value { node["value"] = value }
    if let description { node["description"] = description }
    if !states.isEmpty { node["states"] = states }
    if !actions.isEmpty { node["actions"] = actions }
    if !children.isEmpty { node["children"] = children }
    return node
}

func readerReading(
    _ children: [[String: Any]],
    natives: Set<String> = []
) -> RuneAccessibility.Reading {
    RuneAccessibility.read(
        readerTree(children),
        natives: natives,
        bounds: CGRect(x: 0, y: 0, width: 393, height: 852)
    )
}
