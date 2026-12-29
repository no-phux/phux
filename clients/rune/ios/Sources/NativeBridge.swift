import Foundation

/// The credential bridge owns returned strings until the caller frees them.
enum NativeBridge {
    static func validate(_ configuration: [String: Any]) throws {
        let bytes = try JSONSerialization.data(withJSONObject: configuration)
        _ = try String(decoding: bytes, as: UTF8.self).withCString { try object(phux_rune_ios_validate($0)) }
    }

    static func object(_ pointer: UnsafeMutablePointer<CChar>?) throws -> [String: Any] {
        guard let pointer else { throw NativeFailure.message(error()) }
        defer { phux_rune_ios_free(pointer) }
        let data = Data(String(cString: pointer).utf8)
        guard let object = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw NativeFailure.message("Phux returned invalid native state.")
        }
        return object
    }

    static func error() -> String {
        guard let pointer = phux_rune_ios_error() else { return "Phux could not start." }
        defer { phux_rune_ios_free(pointer) }
        let data = Data(String(cString: pointer).utf8)
        let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
        return object?["error"] as? String ?? "Phux could not start."
    }
}

enum NativeFailure: LocalizedError {
    case message(String)
    var errorDescription: String? { if case let .message(message) = self { message } else { nil } }
}

struct InputContext {
    let token: UInt64
    let revision: UInt64
    let kind: String
    let label: String?
    let text: String
    let anchor: Int
    let focus: Int
    let multiline: Bool
    let optionAsMeta: Bool
    let wanted: Bool

    init?(_ value: Any?) {
        guard let value = value as? [String: Any], let token = value["token"] as? UInt64,
              let revision = value["revision"] as? UInt64, let kind = value["kind"] as? String,
              let text = value["text"] as? String, let anchor = value["anchor"] as? Int,
              let focus = value["focus"] as? Int else { return nil }
        self.token = token; self.revision = revision; self.kind = kind; self.text = text
        label = value["label"] as? String
        self.anchor = anchor; self.focus = focus
        multiline = value["multiline"] as? Bool ?? false
        optionAsMeta = value["option_as_meta"] as? Bool ?? false
        wanted = value["wanted"] as? Bool ?? false
    }
}

/// NSRange loses the active end of a selection.
struct InputSelection {
    var anchor: Int
    var focus: Int
    var range: NSRange { NSRange(location: min(anchor, focus), length: abs(anchor - focus)) }

    mutating func update(_ range: NSRange) {
        guard range != self.range else { return }
        let start = range.location, end = NSMaxRange(range)
        if start == anchor { focus = end }
        else if end == anchor { focus = start }
        else if anchor > focus { anchor = end; focus = start }
        else { anchor = start; focus = end }
    }
}
