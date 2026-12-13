// Inert adapters for the actual actor source and its real composer guard.
// Only the actor's own surface APIs are modeled; this is not a UIKit claim.
import Foundation

enum QualificationEvidence {
    static let openCodeMarker = "SYNTHETIC-STUB-REPLY-OK: "
    static let openCodeQuestionReply = "SYNTHETIC-STUB-QUESTION-ANSWERED-CEDAR"
}

enum NativeFailure: LocalizedError {
    case message(String)
    var errorDescription: String? {
        if case let .message(message) = self { message } else { nil }
    }
}

enum ControlAvailability {
    case ready, unavailable
}

enum ControlTap {
    case queued, unavailable, rejected
}

final class RuneElement {
    struct Item {
        var key: String?
        var id: String?
        var role: String?
        var label: String?
        var states: Set<String> = []
    }
    var item: Item?
    var activate: (() -> Bool)?
    func accessibilityActivate() -> Bool { activate?() ?? false }
}

struct RuneReading {
    struct Item {
        let key: String?
        let role: String
        let label: String
        let whole: Bool
    }
    var items: [Item] = []
}

final class RuneReader {
    var elements: [Any] = []
    var reading = RuneReading()
    func current() -> [Any] { elements }
}

final class RuneView {
    let reader = RuneReader()
    var timeline: String?
    var availability: [String: ControlAvailability] = [:]
    private(set) var taps: [String] = []

    func nativeControlAvailability(_ key: String) -> ControlAvailability {
        availability[key] ?? .unavailable
    }

    func tapNativeControl(_ key: String) -> ControlTap {
        guard nativeControlAvailability(key) == .ready else { return .unavailable }
        taps.append(key)
        return .queued
    }
}

@MainActor
enum QualificationOpenCodeView {
    static func timelinePane(_ surface: RuneView) -> String? { surface.timeline }
}

struct InputContext {
    var token: UInt64
    var revision: UInt64
    var kind: String
    var label: String?
    var text: String
    var wanted: Bool
}

struct TextInputMode {
    let primaryLanguage: String?
}

@MainActor
final class RuneInput {
    var context: InputContext?
    var markedTextRange: AnyObject?
    var textInputMode: TextInputMode?
    var refusesInsert = false
    private(set) var calls: [String] = []
    private var selected = false

    func selectAll(_ sender: Any?) {
        calls.append("selectAll")
        selected = true
    }

    func deleteBackward() {
        calls.append("delete")
        if selected { context?.text = "" }
        selected = false
    }

    func insertText(_ value: String) {
        calls.append("insert:\(value)")
        if !refusesInsert { context?.text = value }
    }
}

@MainActor
final class QualificationOpenCodeLaunch {
    struct Evidence {
        let rows: [String]
        let autoOpened: String
        let resumedPane: String
        let terminalPane: String
        let turnVisible: Bool
        let turnDrawn: Bool
        let presses: Int
        let statusSeen: Bool
        let frames: Int
    }

    init(original: String, echo: String, directTexts: [String],
         write: @escaping ([String: Any], String) throws -> Void) {}

    func observe(surface: RuneView) throws -> Evidence? { nil }
}
