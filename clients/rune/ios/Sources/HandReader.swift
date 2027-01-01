import UIKit

/// What VoiceOver, Switch Control and Voice Control have of a Blood view: an
/// element for each thing that Blood drew, kept as long as the thing is there,
/// so that the cursor stays where it was.
@MainActor
final class HandReader {
    private unowned let surface: HandSurface
    private var known: [UInt64: Element] = [:]
    private(set) var elements: [Element] = []

    init(_ surface: HandSurface) { self.surface = surface }

    func scroll(_ direction: UIAccessibilityScrollDirection) -> Bool {
        let bounds = surface.bounds
        let step: CGFloat
        switch direction {
        case .down: step = -bounds.height / 2
        case .up: step = bounds.height / 2
        default: return false
        }
        surface.point(3, CGPoint(x: bounds.midX, y: bounds.midY))
        surface.scroll(by: CGVector(dx: 0, dy: step), 0)
        surface.turn()
        UIAccessibility.post(notification: .pageScrolled, argument: nil)
        return true
    }

    func update(_ nodes: UnsafeBufferPointer<A11yNode>, _ text: UnsafeBufferPointer<UInt8>, focus: UInt64?) {
        var next: [UInt64: Element] = [:]
        var moved = nodes.count != elements.count
        let ordered = nodes.enumerated().map { index, node in
            let element = known[node.id] ?? Element(node.id, surface)
            moved = element.take(node, text) || moved || elements[index] !== element
            next[node.id] = element
            return element
        }
        known = next
        elements = ordered
        if let focus, let element = next[focus] {
            UIAccessibility.post(notification: .layoutChanged, argument: element)
        } else if moved {
            UIAccessibility.post(notification: .layoutChanged, argument: nil)
        }
    }

    final class Element: UIAccessibilityElement {
        private let node: UInt64
        private weak var surface: HandSurface?

        init(_ node: UInt64, _ surface: HandSurface) {
            self.node = node
            self.surface = surface
            super.init(accessibilityContainer: surface)
        }

        /// True when it is somewhere else than before.
        func take(_ node: A11yNode, _ text: UnsafeBufferPointer<UInt8>) -> Bool {
            accessibilityLabel = words(text, node.label_at, node.label_len)
            accessibilityValue = words(text, node.value_at, node.value_len)
            accessibilityTraits = Self.traits(role: UInt32(node.role), flags: UInt32(node.flags))
            let frame = CGRect(x: CGFloat(node.x), y: CGFloat(node.y), width: CGFloat(node.w), height: CGFloat(node.h))
            guard frame != accessibilityFrameInContainerSpace else { return false }
            accessibilityFrameInContainerSpace = frame
            return true
        }

        private func words(_ text: UnsafeBufferPointer<UInt8>, _ at: UInt32, _ length: UInt32) -> String? {
            guard length > 0, Int(at) + Int(length) <= text.count else { return nil }
            return String(decoding: text[Int(at)..<Int(at) + Int(length)], as: UTF8.self)
        }

        private static func traits(role: UInt32, flags: UInt32) -> UIAccessibilityTraits {
            var traits: UIAccessibilityTraits = switch role {
            case UI_A11Y_ROLE_BUTTON, UI_A11Y_ROLE_RADIO_BUTTON, UI_A11Y_ROLE_LIST_ITEM: .button
            case UI_A11Y_ROLE_SWITCH: [.button, .toggleButton]
            case UI_A11Y_ROLE_HEADING: .header
            case UI_A11Y_ROLE_IMAGE: .image
            case UI_A11Y_ROLE_TEXT_FIELD: []
            default: .staticText
            }
            if flags & UI_A11Y_FLAG_DISABLED != 0 { traits.insert(.notEnabled) }
            if flags & (UI_A11Y_FLAG_SELECTED | UI_A11Y_FLAG_CHECKED) != 0 { traits.insert(.selected) }
            return traits
        }

        override func accessibilityActivate() -> Bool {
            guard !accessibilityTraits.contains(.notEnabled), let surface else { return false }
            return surface.act(UI_A11Y_ACT_PRESS, on: node)
        }

        override func accessibilityElementDidBecomeFocused() {
            _ = surface?.act(UI_A11Y_ACT_VOICE, on: node)
        }
    }
}
