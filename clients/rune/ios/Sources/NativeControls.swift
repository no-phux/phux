import UIKit

/// Rune lays out, names and handles each button. Painted controls need only
/// a transparent UIKit touch and accessibility target. For system controls,
/// Rune leaves space for UIKit to draw the glass, symbol and title together.
@MainActor
final class NativeControls {
    /// Dispatch is not execution or delivery. A rejected dispatch must not
    /// be confused with an unavailable button that has not been tapped yet.
    enum TapResult: String { case unavailable, rejected, queued }
    enum Availability: String { case missing, disabled, noWindow = "no-window", ready }

    private struct Look: Equatable {
        var label: String
        var title: String?
        var subtitle: String?
        var subtitleInk: [Double]?
        var leading: Bool
        var symbol: String
        var enabled: Bool
        var dark: Bool
        var ink: [Double]
        var badge: [Double]?
        var painted: Bool
        var square: Bool
    }

    @MainActor
    private final class Control {
        let button: UIButton
        let badge = UIView()
        var look: Look?
        var queued = false
        init(button: UIButton) { self.button = button }
    }

    /// Weak, not unowned: a closing surface removes its controls from its
    /// own deinit, when every reference to it is already dead.
    private weak var host: UIView?
    private var controls: [String: Control] = [:]
    /// True only when Rune queued the control's accessibility action.
    var pressed: ((String) -> Bool)?

    init(host: UIView) { self.host = host }

    /// Bring the buttons to the frame's list: where Rune drew each, in its
    /// reading order. Moves follow Rune's own motion, so UIKit animates none.
    func update(_ specs: [[String: Any]]) {
        // Resolve the last valid occurrence before a superseded spec can
        // replace a live button with a different UIKit type.
        var seen = Set<String>()
        var targets: [(String, Look, CGRect, CGFloat)] = []
        for spec in specs.reversed() {
            guard let id = spec["id"] as? String, let rect = spec["rect"] as? [Double],
                  rect.count == 4, let look = Self.look(spec), seen.insert(id).inserted else { continue }
            let frame = CGRect(x: rect[0], y: rect[1], width: rect[2], height: rect[3])
            targets.append((id, look, frame, CGFloat(spec["opacity"] as? Double ?? 1)))
        }
        var ordered: [UIView] = []
        UIView.performWithoutAnimation {
            for (id, look, frame, alpha) in targets.reversed() {
                let control = control(for: id, painted: look.painted)
                if control.look != look { apply(look, to: control) }
                if control.button.frame != frame {
                    control.button.frame = frame
                    control.badge.frame.origin.x = frame.width - 15
                }
                if control.button.alpha != alpha { control.button.alpha = alpha }
                ordered.append(control.button)
            }
            for (id, control) in controls where !seen.contains(id) {
                control.button.removeFromSuperview()
                controls.removeValue(forKey: id)
            }
            order(ordered)
        }
    }

    private func order(_ ordered: [UIView]) {
        // Reordering unchanged controls marks the host for layout, which
        // draws again. Check the real hierarchy so new non-controls still
        // stay beneath the buttons, without perpetuating idle frames.
        guard let host, !host.subviews.suffix(ordered.count).elementsEqual(ordered, by: { $0 === $1 }) else { return }
        for button in ordered { host.bringSubviewToFront(button) }
    }

    func removeAll() { update([]) }

    /// The buttons UIKit shows now, by Rune key: a reader meets each in
    /// the place Rune's tree gives it (RuneAccessibility.swift).
    var buttons: [String: UIView] { controls.mapValues(\.button) }

    /// Simulator qualification: the native controls UIKit hosts now.
    var evidence: [[String: Any]] {
        controls.sorted { $0.key < $1.key }.map { id, control in
            let frame = control.button.frame
            return ["id": id, "frame": [frame.minX, frame.minY, frame.width, frame.height],
                    "enabled": control.button.isEnabled, "label": control.button.accessibilityLabel ?? "",
                    "shown": control.button.window != nil && control.button.alpha > 0.01]
        }
    }

    /// Simulator qualification: dispatch the real UIKit button and observe
    /// Rune's synchronous queue result, never infer handler execution.
    func availability(_ id: String) -> Availability {
        guard let control = controls[id] else { return .missing }
        guard control.button.isEnabled else { return .disabled }
        guard control.button.window != nil else { return .noWindow }
        return .ready
    }

    func tap(_ id: String) -> TapResult {
        guard let control = controls[id], availability(id) == .ready else { return .unavailable }
        let button = control.button
        control.queued = false
        button.sendActions(for: .primaryActionTriggered)
        return control.queued ? .queued : .rejected
    }

    private static func look(_ spec: [String: Any]) -> Look? {
        guard let label = spec["label"] as? String, let symbol = spec["symbol"] as? String,
              let ink = spec["ink"] as? [Double], ink.count == 3 else { return nil }
        let badge = (spec["badge"] as? [Double]).flatMap { $0.count == 3 ? $0 : nil }
        let subtitleInk = (spec["subtitle_ink"] as? [Double]).flatMap { $0.count == 3 ? $0 : nil }
        return Look(label: label, title: spec["title"] as? String, subtitle: spec["subtitle"] as? String,
                    subtitleInk: subtitleInk, leading: spec["leading"] as? Bool ?? false, symbol: symbol,
                    enabled: spec["enabled"] as? Bool ?? true, dark: spec["dark"] as? Bool ?? true,
                    ink: ink, badge: badge,
                    painted: spec["painted"] as? Bool ?? false, square: spec["square"] as? Bool ?? false)
    }

    private func control(for id: String, painted: Bool) -> Control {
        // Button type is immutable. Reuse the target until face ownership changes.
        if let existing = controls[id] {
            if existing.look?.painted == painted { return existing }
            existing.button.removeFromSuperview()
        }
        let button = UIButton(type: painted ? .custom : .system)
        if painted {
            button.isOpaque = false
            button.backgroundColor = .clear
            button.isAccessibilityElement = true
            button.accessibilityTraits.insert(.button)
        }
        let control = Control(button: button)
        button.addAction(UIAction { [weak self, weak control] _ in
            control?.queued = self?.pressed?(id) ?? false
        }, for: .primaryActionTriggered)
        if !painted {
            control.badge.isUserInteractionEnabled = false
            control.badge.isAccessibilityElement = false
            button.addSubview(control.badge)
        }
        host?.addSubview(button)
        controls[id] = control
        return control
    }

    private func apply(_ look: Look, to control: Control) {
        let button = control.button
        control.look = look
        button.isEnabled = look.enabled
        button.accessibilityLabel = look.label
        guard !look.painted else { return }
        let ink = Self.color(look.ink)
        var configuration = UIButton.Configuration.glass()
        configuration.cornerStyle = look.square ? .fixed : .capsule
        if look.square { configuration.background.cornerRadius = 0 }
        configuration.baseForegroundColor = ink
        configuration.preferredSymbolConfigurationForImage =
            UIImage.SymbolConfiguration(pointSize: 15, weight: .medium)
        configuration.image = UIImage(systemName: look.symbol)
        if look.leading {
            // A navigation title: where you are, what it is doing, and a
            // chevron saying it opens a choice.
            let title = UIFontMetrics(forTextStyle: .body)
                .scaledFont(for: .systemFont(ofSize: 17, weight: .semibold), maximumPointSize: 20)
            let detail = UIFontMetrics(forTextStyle: .footnote)
                .scaledFont(for: .systemFont(ofSize: 13, weight: .regular), maximumPointSize: 16)
            configuration.attributedTitle = AttributedString(look.title ?? "", attributes: AttributeContainer([.font: title]))
            if let subtitle = look.subtitle, !subtitle.isEmpty {
                var attributes = AttributeContainer([.font: detail])
                attributes.foregroundColor = look.subtitleInk.map(Self.color) ?? ink.withAlphaComponent(0.6)
                configuration.attributedSubtitle = AttributedString(subtitle, attributes: attributes)
            }
            configuration.titleAlignment = .leading
            configuration.titlePadding = 1
            configuration.titleLineBreakMode = .byTruncatingTail
            configuration.subtitleLineBreakMode = .byTruncatingTail
            configuration.imagePlacement = .trailing
            configuration.imagePadding = 6
            // A quiet chevron: the glass's foreground would draw it at full ink.
            let chevron = UIImage.SymbolConfiguration(pointSize: 11, weight: .semibold)
            configuration.image = UIImage(systemName: look.symbol, withConfiguration: chevron)?
                .withTintColor(ink.withAlphaComponent(0.45), renderingMode: .alwaysOriginal)
            configuration.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 18, bottom: 0, trailing: 18)
            button.contentHorizontalAlignment = .leading
        } else if let title = look.title {
            // Rune laid out a touch-height capsule; the title grows with
            // Dynamic Type until it would crowd that height, then truncates.
            let font = UIFontMetrics(forTextStyle: .body)
                .scaledFont(for: .systemFont(ofSize: 15, weight: .medium), maximumPointSize: 20)
            configuration.attributedTitle = AttributedString(title, attributes: AttributeContainer([.font: font]))
            configuration.titleLineBreakMode = .byTruncatingTail
            configuration.imagePadding = 6
            configuration.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 12, bottom: 0, trailing: 12)
        } else {
            configuration.contentInsets = .zero
        }
        button.configuration = configuration
        button.overrideUserInterfaceStyle = look.dark ? .dark : .light
        button.largeContentTitle = look.title ?? look.label
        button.showsLargeContentViewer = true
        if let badge = look.badge {
            // Rune's own place for it: the upper trailing shoulder.
            control.badge.backgroundColor = Self.color(badge)
            control.badge.frame = CGRect(x: button.bounds.width - 15, y: 7, width: 8, height: 8)
            control.badge.layer.cornerRadius = 4
            control.badge.isHidden = false
        } else {
            control.badge.isHidden = true
        }
    }

    private static func color(_ srgb: [Double]) -> UIColor {
        UIColor(red: srgb[0], green: srgb[1], blue: srgb[2], alpha: 1)
    }
}
