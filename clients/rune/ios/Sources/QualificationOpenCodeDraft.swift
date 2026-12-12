import Foundation

/// The composer guard for the native OpenCode journey: type the next prompt
/// only after resolving whatever the field already holds. The only words this
/// may remove are the exact prompt the journey just sent, and only after its
/// reply reached the exact original timeline. Any other held text stops the
/// journey truthfully; it is never typed into, and never deleted.
///
/// UIKit-free, so the host's Swift gate executes this shipped decision.
@MainActor
enum OpenCodeDraft {
    /// The authoritative input context, as the native mirror reports it.
    struct Owner: Equatable {
        let token: UInt64
        let kind: String
        let label: String?
        let wanted: Bool
        let composing: Bool
    }

    enum Failure: Error, Equatable {
        case notFocused
        case composing
        case notReady
        case unexpectedText
        case ownerChanged
        case notCleared
        case notInserted
    }

    /// The shipped input surface this guard reads and mutates.
    @MainActor
    protocol Field: AnyObject {
        var draftOwner: Owner? { get }
        var draftText: String? { get }
        func draftSelectAll()
        func draftDeleteBackward()
        func draftInsert(_ text: String)
    }

    /// Type `next` into `label`'s field. `previous` is the prompt this
    /// journey sent immediately before; `ready` proves, at every mutation,
    /// that the actor is on the exact original timeline and that the prior
    /// reply needed to remove its own restored words has arrived.
    @discardableResult
    static func type(_ next: String, previous: String?, label: String,
                     into field: Field, ready: () -> Bool) throws -> Owner {
        guard let start = qualified(field.draftOwner, label) else {
            throw Failure.notFocused
        }
        guard !start.composing else { throw Failure.composing }
        try bind(field, start, ready)
        let held = field.draftText ?? ""
        guard field.draftOwner == start else { throw Failure.ownerChanged }
        if !held.isEmpty {
            try clear(held, previous: previous, field: field, start: start, ready: ready)
        }
        return try insert(next, field: field, start: start, ready: ready)
    }

    /// Both the actor's stage/resource and the input's owner must hold right
    /// before every real mutation: reading readiness may itself change them.
    private static func bind(_ field: Field, _ start: Owner, _ ready: () -> Bool) throws {
        guard ready() else { throw Failure.notReady }
        guard field.draftOwner == start else { throw Failure.ownerChanged }
    }

    /// Remove only the exact prior prompt, with one selection and one
    /// deletion, while the same qualified owner and original timeline hold
    /// immediately before each mutation.
    private static func clear(_ held: String, previous: String?, field: Field,
                              start: Owner, ready: () -> Bool) throws {
        guard let previous, !previous.isEmpty, held == previous else {
            throw Failure.unexpectedText
        }
        try bind(field, start, ready)
        guard field.draftText == previous else { throw Failure.unexpectedText }
        field.draftSelectAll()
        guard field.draftOwner == start else { throw Failure.ownerChanged }
        guard field.draftText == previous else { throw Failure.unexpectedText }
        try bind(field, start, ready)
        guard field.draftText == previous else { throw Failure.unexpectedText }
        field.draftDeleteBackward()
        guard field.draftOwner == start else { throw Failure.ownerChanged }
        guard (field.draftText ?? "").isEmpty else { throw Failure.notCleared }
    }

    /// Type into the now-empty field and require the authoritative document
    /// to be exactly the new draft.
    private static func insert(_ next: String, field: Field, start: Owner,
                               ready: () -> Bool) throws -> Owner {
        try bind(field, start, ready)
        guard (field.draftText ?? "").isEmpty else { throw Failure.ownerChanged }
        field.draftInsert(next)
        guard let typed = field.draftOwner, typed == start, field.draftText == next else {
            throw Failure.notInserted
        }
        return typed
    }

    private static func qualified(_ owner: Owner?, _ label: String) -> Owner? {
        guard let owner, owner.kind == "field", owner.label == label, owner.wanted
        else { return nil }
        return owner
    }
}

extension OpenCodeDraft.Failure: LocalizedError {
    var errorDescription: String? {
        switch self {
        case .notFocused: "The OpenCode prompt is not the focused field."
        case .composing: "The OpenCode prompt is composing text or dictating."
        case .notReady: "The OpenCode timeline is not the original agent ready for this step."
        case .unexpectedText: "The OpenCode prompt holds words this journey did not just send."
        case .ownerChanged: "The OpenCode prompt changed owner during the draft correction."
        case .notCleared: "Clearing the journey's restored prompt left text behind."
        case .notInserted: "The OpenCode prompt did not take the journey's next draft."
        }
    }
}

/// The stage document's sticky first-send diagnostic: the exact shape the
/// host's `RawStage` accepts. A later stage must never erase an observed
/// warning, including the launch pass's own records.
struct OpenCodeStage {
    private(set) var firstSendUnixMs: Int64?
    private(set) var warning: String?
    private(set) var warningUnixMs: Int64?

    mutating func sent(at unixMs: Int64) {
        firstSendUnixMs = unixMs
    }

    mutating func warn(_ kind: String, at unixMs: Int64) {
        warning = kind
        warningUnixMs = unixMs
    }

    func document(stage: String, frames: Int, entered: Int64) -> [String: Any] {
        var data: [String: Any] = ["schema": 1, "stage": stage, "frames": frames,
                                   "stage_entered_unix_ms": entered]
        if let firstSendUnixMs { data["first_send_unix_ms"] = firstSendUnixMs }
        if let warning {
            data["first_send_warning"] = warning
            if let warningUnixMs { data["warning_unix_ms"] = warningUnixMs }
        }
        return data
    }

    /// Ride the sticky fields along on the launch pass's stage record, which
    /// writes the same file through the journey's own callback.
    func merged(into stage: [String: Any]) -> [String: Any] {
        var data = stage
        if let firstSendUnixMs, data["first_send_unix_ms"] == nil {
            data["first_send_unix_ms"] = firstSendUnixMs
        }
        if let warning {
            if data["first_send_warning"] == nil { data["first_send_warning"] = warning }
            if let warningUnixMs, data["warning_unix_ms"] == nil {
                data["warning_unix_ms"] = warningUnixMs
            }
        }
        return data
    }
}
