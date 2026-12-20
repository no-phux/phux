import UIKit

#if targetEnvironment(simulator)

/// Private UIKit views only: never mounts into Rune's window or takes input.
@MainActor
enum NativeControlsContractTests {
    private struct Failure: Error, CustomStringConvertible {
        let description: String
    }

    @MainActor
    private final class CountingHost: UIView {
        var reorders = 0
        override func bringSubviewToFront(_ view: UIView) {
            reorders += 1
            super.bringSubviewToFront(view)
        }
    }

    private static func require(_ condition: @autoclosure () -> Bool, _ message: String) throws {
        if !condition() { throw Failure(description: message) }
    }

    private static func specs(_ ids: [String]) -> [[String: Any]] {
        ids.map { id in
            ["id": id, "label": id, "symbol": "circle", "title": id.uppercased(),
             "rect": [20.0, 40.0, 100.0, 48.0], "ink": [1.0, 1.0, 1.0],
             "enabled": true, "dark": true, "opacity": 1.0]
        }
    }

    private static func requireOrder(_ host: CountingHost, _ ids: [String]) throws {
        let suffix = host.subviews.suffix(ids.count).compactMap(\.accessibilityLabel)
        try require(suffix == ids, "Native control reading/topmost order changed")
    }

    private static func requireStable(_ host: CountingHost, _ controls: NativeControls,
                                      _ values: [[String: Any]]) throws {
        host.reorders = 0
        for _ in 0..<100 { controls.update(values) }
        try require(host.reorders == 0, "Identical native controls redundantly reordered UIKit views")
    }

    static func run() throws -> [String] {
        let host = CountingHost(frame: CGRect(x: 0, y: 0, width: 320, height: 568))
        let editor = UIView()
        editor.accessibilityLabel = "editor"
        host.addSubview(editor)
        let controls = NativeControls(host: host)
        controls.update(specs(["a", "b", "c"]))
        try requireStable(host, controls, specs(["a", "b", "c"]))
        try requireOrder(host, ["a", "b", "c"])
        try ordering(host, controls)
        try foreignViews(host, controls)
        try emptyAndDuplicateIDs(host, controls)
        try changedAppearance(host, controls)
        try paintedTarget(host, controls)
        try queueResults()
        try closedByDyingHost()
        return ["native-control-stability", "native-control-teardown"]
    }

    private static func paintedTarget(_ host: CountingHost, _ controls: NativeControls) throws {
        var values = specs(["a"])
        values[0]["badge"] = [1.0, 0.0, 0.0]
        controls.update(values)
        values[0]["painted"] = true
        controls.update(values)
        guard let button = controls.buttons["a"] as? UIButton else {
            throw Failure(description: "Missing painted target")
        }
        try requireStable(host, controls, values)
        try require(host.hitTest(CGPoint(x: 70, y: 64), with: nil) === button,
                    "Painted target lost UIKit hit testing")
        try require(button.isAccessibilityElement && button.accessibilityLabel == "a" &&
                    button.accessibilityTraits.contains(.button), "Painted target lost button semantics")
        button.isHighlighted = true
        button.layoutIfNeeded()
        try require(button.buttonType == .custom && button.configuration == nil &&
                    !button.isOpaque && button.backgroundColor == .clear &&
                    button.currentImage == nil && button.currentTitle == nil,
                    "UIKit painted over Rune's button")
        button.isHighlighted = false
        var pressed: [String] = []
        controls.pressed = { pressed.append($0); return true }
        button.sendActions(for: .primaryActionTriggered)
        controls.pressed = nil
        try require(pressed == ["a"], "Painted button did not dispatch exactly once")
        values[0]["enabled"] = false
        controls.update(values)
        try require(!button.isEnabled && controls.availability("a") == .disabled,
                    "Painted button ignored disabled state")
        controls.update(specs(["a"]))
        let restored = controls.buttons["a"] as? UIButton
        try require(button.superview == nil && restored?.configuration?.image != nil &&
                    host.subviews.filter { $0 is UIButton }.count == 1, "System symbol did not return cleanly")
        controls.removeAll()
    }

    /// Dispatch once into a private non-key window. A missing/rejecting Rune
    /// callback cannot reuse an earlier true or masquerade as queued input.
    private static func queueResults() throws {
        guard let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first else {
            throw Failure(description: "Native control contract has no window scene")
        }
        let keyWindow = scene.keyWindow
        let window = UIWindow(windowScene: scene)
        let host = UIView(frame: CGRect(x: 0, y: 0, width: 320, height: 568))
        let controls = NativeControls(host: host)
        controls.update(specs(["a"]))
        try require(controls.availability("missing") == .missing, "Missing control was not distinguished")
        try require(controls.availability("a") == .noWindow, "Detached control was not distinguished")
        try require(controls.tap("a") == .unavailable, "Detached control dispatched input")
        window.addSubview(host)
        try require(controls.availability("a") == .ready, "Mounted enabled control was not ready")
        try require(controls.tap("a") == .rejected, "Missing callback claimed Rune queue acceptance")
        var calls = 0
        var admit = true
        controls.pressed = { _ in calls += 1; return admit }
        try require(controls.tap("a") == .queued && calls == 1, "Accepted button was not dispatched once")
        admit = false
        try require(controls.tap("a") == .rejected && calls == 2, "Rejected callback reused stale acceptance")
        controls.pressed = nil
        try require(controls.tap("a") == .rejected && calls == 2, "Removed callback reused stale acceptance")
        var disabled = specs(["a"])
        disabled[0]["enabled"] = false
        controls.update(disabled)
        try require(controls.availability("a") == .disabled, "Disabled control was not distinguished")
        try require(controls.tap("a") == .unavailable && calls == 2, "Disabled control dispatched input")
        controls.removeAll()
        try require(controls.availability("a") == .missing, "Removed control was not distinguished")
        try require(controls.tap("a") == .unavailable && calls == 2, "Removed control dispatched input")
        try require(scene.keyWindow === keyWindow, "Control contract stole the key window")
    }

    /// `RuneView.close` as its deinit runs it: pairing again replaces the
    /// surface, and the controls must not read the host it is freeing.
    private static func closedByDyingHost() throws {
        @MainActor
        final class Host: UIView {
            var controls: NativeControls?
            isolated deinit { controls?.removeAll() }
        }
        weak var button: UIView?
        autoreleasepool {
            let host = Host(frame: CGRect(x: 0, y: 0, width: 320, height: 568))
            let controls = NativeControls(host: host)
            controls.update(specs(["a"]))
            button = host.subviews.last
            host.controls = controls
        }
        try require(button == nil, "A freed surface kept its native controls")
    }

    private static func ordering(_ host: CountingHost, _ controls: NativeControls) throws {
        controls.update(specs(["c", "a", "b"]))
        try requireOrder(host, ["c", "a", "b"])
        try requireStable(host, controls, specs(["c", "a", "b"]))
        // Overlapping real buttons: UIKit's hit-test order must follow the specs.
        guard let hit = host.hitTest(CGPoint(x: 70, y: 64), with: nil),
              let top = host.subviews.last else {
            throw Failure(description: "Overlapping native control could not be hit tested")
        }
        try require(hit === top || hit.isDescendant(of: top),
                    "Overlapping native controls changed UIKit hit-test ownership")
        controls.update(specs(["a", "c"]))
        try requireOrder(host, ["a", "c"])
        try require(controls.evidence.count == 2, "Removed native control remains mounted")
    }

    private static func foreignViews(_ host: CountingHost, _ controls: NativeControls) throws {
        let above = UIView()
        host.addSubview(above)
        controls.update(specs(["a", "c"]))
        try requireOrder(host, ["a", "c"])
        let between = UIView()
        host.insertSubview(between, at: host.subviews.count - 1)
        controls.update(specs(["a", "c"]))
        try requireOrder(host, ["a", "c"])
        try requireStable(host, controls, specs(["a", "c"]))
        try require(above.superview === host && between.superview === host,
                    "Updating native controls removed an unrelated UIKit view")
    }

    private static func emptyAndDuplicateIDs(_ host: CountingHost, _ controls: NativeControls) throws {
        controls.update([])
        try require(controls.evidence.isEmpty, "Empty specs retained native controls")
        try require(!host.subviews.contains { $0 is UIButton }, "Empty specs left a UIKit button mounted")
        try requireStable(host, controls, [])
        let duplicate = specs(["a", "b", "a", "c"])
        controls.update(duplicate)
        try requireOrder(host, ["b", "a", "c"])
        try require(controls.evidence.count == 3, "Duplicate id created duplicate UIKit buttons")
        try requireStable(host, controls, duplicate)

        var mixed = specs(["a", "b", "b", "a", "c", "b", "a"])
        mixed[1]["painted"] = true
        mixed[3]["painted"] = true
        mixed[5]["rect"] = [0.0]
        mixed[6].removeValue(forKey: "label")
        controls.update(mixed)
        let painted = controls.buttons["a"] as? UIButton
        let system = controls.buttons["b"] as? UIButton
        try require(painted?.buttonType == .custom && system?.configuration?.image != nil,
                    "Mixed duplicates ignored the last valid button type")
        try requireStable(host, controls, mixed)
        try requireOrder(host, ["b", "a", "c"])
        try require(controls.buttons["a"] === painted && controls.buttons["b"] === system &&
                    host.subviews.filter { $0 is UIButton }.count == 3,
                    "Mixed duplicates replaced or detached a live button")
    }

    private static func changedAppearance(_ host: CountingHost, _ controls: NativeControls) throws {
        guard let button = host.subviews.last as? UIButton else {
            throw Failure(description: "Native control button missing")
        }
        let oldInk = button.configuration?.baseForegroundColor
        var changed = specs(["c"])
        changed[0]["rect"] = [30.0, 90.0, 140.0, 52.0]
        changed[0]["opacity"] = 0.5
        changed[0]["enabled"] = false
        changed[0]["ink"] = [1.0, 0.0, 0.0]
        controls.update(changed)
        try requireStable(host, controls, changed)
        try requireOrder(host, ["c"])
        try require(button.frame == CGRect(x: 30, y: 90, width: 140, height: 52),
                    "Changed native control geometry was ignored")
        try require(button.alpha == 0.5 && !button.isEnabled, "Changed native control state was ignored")
        try require(button.configuration?.baseForegroundColor != oldInk, "Changed native control look was ignored")
        changed[0]["square"] = true
        controls.update(changed)
        try require(button.configuration?.cornerStyle == .fixed &&
                    button.configuration?.background.cornerRadius == 0,
                    "Square corners did not reach the UIKit button")
        try require(button.frame == CGRect(x: 30, y: 90, width: 140, height: 52),
                    "Square corners changed the native hit target")
        changed[0]["square"] = false
        controls.update(changed)
        try require(button.configuration?.cornerStyle == .capsule,
                    "Rounded mode did not restore the UIKit capsule")
        controls.removeAll()
    }
}

#endif
