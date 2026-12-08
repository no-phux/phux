import UIKit

/// The haptics a frame asked for (`requests.haptics`, oldest first, by
/// name), played on generators bound to the surface. Each is prepared when
/// a finger lands and again after it plays, so a tick lands with the frame
/// that drew it rather than after the Taptic Engine wakes. UIKit honours
/// System Haptics and Low Power Mode.
@MainActor
final class Haptics {
    private let selection: UISelectionFeedbackGenerator
    private let impacts: [String: UIImpactFeedbackGenerator]
    private let notification: UINotificationFeedbackGenerator

    /// Rune's impact names and the styles they play as.
    static let styles: [String: UIImpactFeedbackGenerator.FeedbackStyle] =
        ["light": .light, "medium": .medium, "heavy": .heavy, "soft": .soft, "rigid": .rigid]

    convenience init(view: UIView) {
        self.init(selection: UISelectionFeedbackGenerator(view: view),
                  impacts: Self.styles.mapValues { UIImpactFeedbackGenerator(style: $0, view: view) },
                  notification: UINotificationFeedbackGenerator(view: view))
    }

    init(selection: UISelectionFeedbackGenerator, impacts: [String: UIImpactFeedbackGenerator],
         notification: UINotificationFeedbackGenerator) {
        self.selection = selection
        self.impacts = impacts
        self.notification = notification
    }

    /// A finger landed: whatever it does next plays at once.
    func prepare() {
        selection.prepare()
        for impact in impacts.values { impact.prepare() }
        notification.prepare()
    }

    /// Play `names` in order. An unknown name (a newer Rune's) plays nothing.
    func play(_ names: [String]) {
        for name in names {
            switch name {
            case "selection": selection.selectionChanged(); selection.prepare()
            case "success": notify(.success)
            case "warning": notify(.warning)
            case "error": notify(.error)
            default:
                guard let impact = impacts[name] else { continue }
                impact.impactOccurred()
                impact.prepare()
            }
        }
    }

    private func notify(_ outcome: UINotificationFeedbackGenerator.FeedbackType) {
        notification.notificationOccurred(outcome)
        notification.prepare()
    }
}

#if targetEnvironment(simulator)

/// The generators are prepared on touch-down and after each play, and a
/// frame's haptics play in order. Counting generators only: nothing buzzes.
@MainActor
enum HapticsContractTests {
    private struct Failure: Error, CustomStringConvertible {
        let description: String
    }

    private final class Selection: UISelectionFeedbackGenerator {
        var log: [String] = []
        override func prepare() { log.append("prepare") }
        override func selectionChanged() { log.append("selection") }
    }

    private final class Impact: UIImpactFeedbackGenerator {
        var log: [String] = []
        override func prepare() { log.append("prepare") }
        override func impactOccurred() { log.append("impact") }
    }

    private final class Notification: UINotificationFeedbackGenerator {
        var log: [String] = []
        override func prepare() { log.append("prepare") }
        override func notificationOccurred(_ type: FeedbackType) { log.append("notify-\(type.rawValue)") }
    }

    private static func require(_ condition: @autoclosure () -> Bool, _ message: String) throws {
        if !condition() { throw Failure(description: message) }
    }

    static func run() throws -> [String] {
        let view = UIView()
        let selection = Selection(view: view), notification = Notification(view: view)
        let impacts = Haptics.styles.mapValues { Impact(style: $0, view: view) }
        let haptics = Haptics(selection: selection, impacts: impacts, notification: notification)
        haptics.prepare()
        try require(selection.log == ["prepare"] && notification.log == ["prepare"]
                    && impacts.values.allSatisfy { $0.log == ["prepare"] },
                    "A touch-down left a haptic generator unprepared")
        haptics.play(["medium", "selection", "success", "unknown", "medium"])
        try require(impacts["medium"]?.log == ["prepare", "impact", "prepare", "impact", "prepare"],
                    "An impact did not play, or was not prepared again after playing")
        try require(selection.log == ["prepare", "selection", "prepare"], "A selection tick did not play")
        try require(notification.log == ["prepare", "notify-\(UINotificationFeedbackGenerator.FeedbackType.success.rawValue)",
                                          "prepare"], "A success did not play")
        try require(impacts["light"]?.log == ["prepare"], "A haptic played that the frame did not ask for")
        return ["haptics-prepared-and-ordered"]
    }
}

#endif
