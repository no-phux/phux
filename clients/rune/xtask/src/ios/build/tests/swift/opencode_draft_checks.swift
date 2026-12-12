// Execute the shipped composer guard with an authoritative fake field. The
// only removable draft is the exact prompt this journey just sent, on the
// exact original timeline; every other state fails without a mutation.

@MainActor
final class DraftField: OpenCodeDraft.Field {
    var token: UInt64 = 11
    var kind = "field"
    var label: String? = "OpenCode prompt"
    var wanted = true
    var composing = false
    var text = ""
    var absent = false
    var ownerChangesAfter: Int?
    var changeOwnerOnSelect = false
    var changeOwnerOnDelete = false
    var ignoreDelete = false
    var insertResult: String?
    private(set) var calls: [String] = []
    private var ownerReads = 0

    var draftOwner: OpenCodeDraft.Owner? {
        ownerReads += 1
        if let ownerChangesAfter, ownerReads > ownerChangesAfter { token &+= 1_000 }
        guard !absent else { return nil }
        return OpenCodeDraft.Owner(token: token, kind: kind, label: label,
                                   wanted: wanted, composing: composing)
    }
    var draftText: String? { text }
    func draftSelectAll() {
        calls.append("selectAll")
        if changeOwnerOnSelect { token &+= 1_000 }
    }
    func draftDeleteBackward() {
        calls.append("delete")
        if changeOwnerOnDelete {
            token &+= 1_000
            text = "NEW OWNER'S DRAFT"
        } else if !ignoreDelete {
            text = ""
        }
    }
    func draftInsert(_ value: String) {
        calls.append("insert:\(value)")
        text = insertResult ?? value
    }
}

@MainActor
func expectDraftFailure(_ expected: OpenCodeDraft.Failure, _ body: () throws -> Void) {
    do {
        try body()
        preconditionFailure("expected \(expected)")
    } catch let failure as OpenCodeDraft.Failure {
        precondition(failure == expected, "expected \(expected), got \(failure)")
    } catch {
        preconditionFailure("unexpected error \(error)")
    }
}

let label = "OpenCode prompt"

// The first prompt has no earlier words of this journey's: an empty field
// takes it unchanged.
let first = DraftField()
try OpenCodeDraft.type("first", previous: nil, label: label, into: first,
                       confirmed: { false })
precondition(first.text == "first")
precondition(first.calls == ["insert:first"])
precondition(first.token == 11)

// A populated field before the first prompt is someone else's draft.
let residual = DraftField()
residual.text = "RESIDUAL"
expectDraftFailure(.unexpectedText) {
    try OpenCodeDraft.type("first", previous: nil, label: label, into: residual,
                           confirmed: { false })
}
precondition(residual.calls.isEmpty)
precondition(residual.text == "RESIDUAL")

// After the reply, the exact prior prompt may be cleared with one selection
// and one deletion, on the same qualified owner and token.
let restored = DraftField()
restored.text = "prior"
var confirmations = 0
try OpenCodeDraft.type("question", previous: "prior", label: label, into: restored,
                       confirmed: { confirmations += 1; return true })
precondition(restored.calls == ["selectAll", "delete", "insert:question"])
precondition(confirmations == 2, "both the clear and the insertion recheck the resource")
precondition(restored.text == "question")
precondition(restored.token == 11)

// An empty field after a successful send needs no clear at all.
let cleared = DraftField()
try OpenCodeDraft.type("question", previous: "prior", label: label, into: cleared,
                       confirmed: { true })
precondition(cleared.calls == ["insert:question"])

// The same exact words are not enough before their reply was confirmed.
let unconfirmed = DraftField()
unconfirmed.text = "prior"
expectDraftFailure(.unexpectedText) {
    try OpenCodeDraft.type("question", previous: "prior", label: label, into: unconfirmed,
                           confirmed: { false })
}
precondition(unconfirmed.calls.isEmpty)
precondition(unconfirmed.text == "prior")

// Different held words are never deleted, even with a confirmed reply.
let other = DraftField()
other.text = "FOREIGN"
expectDraftFailure(.unexpectedText) {
    try OpenCodeDraft.type("question", previous: "prior", label: label, into: other,
                           confirmed: { true })
}
precondition(other.calls.isEmpty)
precondition(other.text == "FOREIGN")

// A takeover before any mutation fails without touching the field.
let before = DraftField()
before.text = "prior"
before.ownerChangesAfter = 1
expectDraftFailure(.ownerChanged) {
    try OpenCodeDraft.type("question", previous: "prior", label: label, into: before,
                           confirmed: { true })
}
precondition(before.calls.isEmpty)
precondition(before.text == "prior")

// A takeover during the selection fails before any deletion on the new owner.
let duringSelection = DraftField()
duringSelection.text = "prior"
duringSelection.changeOwnerOnSelect = true
expectDraftFailure(.ownerChanged) {
    try OpenCodeDraft.type("question", previous: "prior", label: label, into: duringSelection,
                           confirmed: { true })
}
precondition(duringSelection.calls == ["selectAll"])
precondition(duringSelection.text == "prior")

// A takeover during the deletion never inserts into the new owner.
let duringDelete = DraftField()
duringDelete.text = "prior"
duringDelete.changeOwnerOnDelete = true
expectDraftFailure(.ownerChanged) {
    try OpenCodeDraft.type("question", previous: "prior", label: label, into: duringDelete,
                           confirmed: { true })
}
precondition(duringDelete.calls == ["selectAll", "delete"])
precondition(duringDelete.text == "NEW OWNER'S DRAFT")

// A deletion that leaves text fails without inserting.
let failedDelete = DraftField()
failedDelete.text = "prior"
failedDelete.ignoreDelete = true
expectDraftFailure(.notCleared) {
    try OpenCodeDraft.type("question", previous: "prior", label: label, into: failedDelete,
                           confirmed: { true })
}
precondition(failedDelete.calls == ["selectAll", "delete"])
precondition(failedDelete.text == "prior")

// A refused or divergent insertion reports the authoritative result and
// never retries with another clear.
let rejected = DraftField()
rejected.insertResult = ""
expectDraftFailure(.notInserted) {
    try OpenCodeDraft.type("question", previous: nil, label: label, into: rejected,
                           confirmed: { false })
}
precondition(rejected.calls == ["insert:question"])
precondition(rejected.text == "")

// The resource must still be the original when the insertion happens.
let leftResource = DraftField()
leftResource.text = "prior"
var resourceChecks = 0
expectDraftFailure(.notFocused) {
    try OpenCodeDraft.type("question", previous: "prior", label: label, into: leftResource,
                           confirmed: { resourceChecks += 1; return resourceChecks == 1 })
}
precondition(leftResource.calls == ["selectAll", "delete"])
precondition(leftResource.text == "")

// Composition or dictation is never cleared underneath the person typing.
let composing = DraftField()
composing.text = "prior"
composing.composing = true
expectDraftFailure(.composing) {
    try OpenCodeDraft.type("question", previous: "prior", label: label, into: composing,
                           confirmed: { true })
}
precondition(composing.calls.isEmpty)

// Only the named field, wanted and present, is the journey's to type into.
@MainActor
func expectWrongField(_ configure: (DraftField) -> Void) {
    let wrong = DraftField()
    configure(wrong)
    expectDraftFailure(.notFocused) {
        try OpenCodeDraft.type("question", previous: nil, label: label, into: wrong,
                               confirmed: { false })
    }
    precondition(wrong.calls.isEmpty)
}
expectWrongField { $0.label = "Agent prompt" }
expectWrongField { $0.kind = "terminal" }
expectWrongField { $0.wanted = false }
expectWrongField { $0.absent = true }
