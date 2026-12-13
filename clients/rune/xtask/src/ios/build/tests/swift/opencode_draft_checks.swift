// Execute the shipped composer guard with an authoritative fake field. Every
// mutation is bound to the exact original timeline, including an empty first
// or later field; the only removable draft is the exact prompt this journey
// just sent, after its reply was confirmed.

@MainActor
final class DraftField: OpenCodeDraft.Field {
    var token: UInt64 = 11
    var kind = "field"
    var label: String? = "OpenCode prompt"
    var wanted = true
    var composing = false
    var text = ""
    var absent = false
    var resourceReady = true
    var ownerChangesAfter: Int?
    var changeOwnerOnSelect = false
    var changeOwnerOnDelete = false
    var changeResourceOnSelect = false
    var changeResourceOnDelete = false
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
        if changeResourceOnSelect { resourceReady = false }
    }
    func draftDeleteBackward() {
        calls.append("delete")
        if changeOwnerOnDelete {
            token &+= 1_000
            text = "NEW OWNER'S DRAFT"
        } else if !ignoreDelete {
            text = ""
        }
        if changeResourceOnDelete { resourceReady = false }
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

// An empty first field takes the prompt on the exact original timeline, and
// readiness is checked again immediately before the insert.
let first = DraftField()
var firstChecks = 0
let typedFirst = try OpenCodeDraft.type("first", previous: nil, label: label, into: first) {
    firstChecks += 1
    return true
}
precondition(typedFirst.token == 11)
precondition(first.text == "first")
precondition(first.calls == ["insert:first"])
precondition(firstChecks == 2, "the empty path rechecks readiness before its insert")
precondition(first.token == 11)

// An empty first field on any other resource is never typed into.
let firstElsewhere = DraftField()
expectDraftFailure(.notReady) {
    try OpenCodeDraft.type("first", previous: nil, label: label, into: firstElsewhere) {
        false
    }
}
precondition(firstElsewhere.calls.isEmpty)
precondition(firstElsewhere.text == "")

// A later empty field still needs the prior reply's readiness.
let unconfirmedEmpty = DraftField()
expectDraftFailure(.notReady) {
    try OpenCodeDraft.type("question", previous: "prior", label: label,
                           into: unconfirmedEmpty) { false }
}
precondition(unconfirmedEmpty.calls.isEmpty)
precondition(unconfirmedEmpty.text == "")

// Readiness that changes between the first check and the insert stops it.
let emptyLeft = DraftField()
var emptyChecks = 0
expectDraftFailure(.notReady) {
    try OpenCodeDraft.type("question", previous: "prior", label: label, into: emptyLeft) {
        emptyChecks += 1
        return emptyChecks == 1
    }
}
precondition(emptyLeft.calls.isEmpty)
precondition(emptyLeft.text == "")

// A populated field before the first prompt is someone else's draft.
let residual = DraftField()
residual.text = "RESIDUAL"
expectDraftFailure(.unexpectedText) {
    try OpenCodeDraft.type("first", previous: nil, label: label, into: residual) { true }
}
precondition(residual.calls.isEmpty)
precondition(residual.text == "RESIDUAL")

// After the reply, the exact prior prompt may be cleared with one selection
// and one deletion, on the same qualified owner and original timeline.
let restored = DraftField()
restored.text = "prior"
var restoredChecks = 0
let typedQuestion = try OpenCodeDraft.type(
    "question", previous: "prior", label: label, into: restored
) {
    restoredChecks += 1
    return true
}
precondition(typedQuestion.token == 11)
precondition(restored.calls == ["selectAll", "delete", "insert:question"])
precondition(restoredChecks == 4, "readiness before the insert, selection, deletion and insert")
precondition(restored.text == "question")
precondition(restored.token == 11)

// The same exact words are not enough before their reply was confirmed.
let unconfirmed = DraftField()
unconfirmed.text = "prior"
expectDraftFailure(.notReady) {
    try OpenCodeDraft.type("question", previous: "prior", label: label, into: unconfirmed) {
        false
    }
}
precondition(unconfirmed.calls.isEmpty)
precondition(unconfirmed.text == "prior")

// Different held words are never deleted, even on the right timeline.
let other = DraftField()
other.text = "FOREIGN"
expectDraftFailure(.unexpectedText) {
    try OpenCodeDraft.type("question", previous: "prior", label: label, into: other) { true }
}
precondition(other.calls.isEmpty)
precondition(other.text == "FOREIGN")

// A takeover before any mutation fails without touching the field.
let before = DraftField()
before.text = "prior"
before.ownerChangesAfter = 1
expectDraftFailure(.ownerChanged) {
    try OpenCodeDraft.type("question", previous: "prior", label: label, into: before) { true }
}
precondition(before.calls.isEmpty)
precondition(before.text == "prior")

// A takeover during the selection fails before any deletion on the new owner.
let duringSelection = DraftField()
duringSelection.text = "prior"
duringSelection.changeOwnerOnSelect = true
expectDraftFailure(.ownerChanged) {
    try OpenCodeDraft.type("question", previous: "prior", label: label,
                           into: duringSelection) { true }
}
precondition(duringSelection.calls == ["selectAll"])
precondition(duringSelection.text == "prior")

// A takeover during the deletion never inserts into the new owner.
let duringDelete = DraftField()
duringDelete.text = "prior"
duringDelete.changeOwnerOnDelete = true
expectDraftFailure(.ownerChanged) {
    try OpenCodeDraft.type("question", previous: "prior", label: label,
                           into: duringDelete) { true }
}
precondition(duringDelete.calls == ["selectAll", "delete"])
precondition(duringDelete.text == "NEW OWNER'S DRAFT")

// A resource change with an unchanged token, before the selection, mutates
// nothing at all.
let beforeSelect = DraftField()
beforeSelect.text = "prior"
var beforeSelectChecks = 0
expectDraftFailure(.notReady) {
    try OpenCodeDraft.type("question", previous: "prior", label: label, into: beforeSelect) {
        beforeSelectChecks += 1
        return beforeSelectChecks == 1
    }
}
precondition(beforeSelect.calls.isEmpty)
precondition(beforeSelect.text == "prior")

// A resource change during the selection forbids the deletion.
let leftSelect = DraftField()
leftSelect.text = "prior"
leftSelect.changeResourceOnSelect = true
expectDraftFailure(.notReady) {
    try OpenCodeDraft.type("question", previous: "prior", label: label, into: leftSelect) {
        leftSelect.resourceReady
    }
}
precondition(leftSelect.calls == ["selectAll"])
precondition(leftSelect.text == "prior")

// A resource change during the deletion forbids the insertion.
let leftDelete = DraftField()
leftDelete.text = "prior"
leftDelete.changeResourceOnDelete = true
expectDraftFailure(.notReady) {
    try OpenCodeDraft.type("question", previous: "prior", label: label, into: leftDelete) {
        leftDelete.resourceReady
    }
}
precondition(leftDelete.calls == ["selectAll", "delete"])
precondition(leftDelete.text == "")

// A deletion that leaves text fails without inserting.
let failedDelete = DraftField()
failedDelete.text = "prior"
failedDelete.ignoreDelete = true
expectDraftFailure(.notCleared) {
    try OpenCodeDraft.type("question", previous: "prior", label: label,
                           into: failedDelete) { true }
}
precondition(failedDelete.calls == ["selectAll", "delete"])
precondition(failedDelete.text == "prior")

// A refused or divergent insertion reports the authoritative result and
// never retries with another clear.
let rejected = DraftField()
rejected.insertResult = ""
expectDraftFailure(.notInserted) {
    try OpenCodeDraft.type("question", previous: nil, label: label, into: rejected) { true }
}
precondition(rejected.calls == ["insert:question"])
precondition(rejected.text == "")

// Composition or dictation is never cleared underneath the person typing.
let composing = DraftField()
composing.text = "prior"
composing.composing = true
expectDraftFailure(.composing) {
    try OpenCodeDraft.type("question", previous: "prior", label: label, into: composing) { true }
}
precondition(composing.calls.isEmpty)

// Only the named field, wanted and present, is the journey's to type into.
@MainActor
func expectWrongField(_ configure: (DraftField) -> Void) {
    let wrong = DraftField()
    configure(wrong)
    expectDraftFailure(.notFocused) {
        try OpenCodeDraft.type("question", previous: nil, label: label, into: wrong) { true }
    }
    precondition(wrong.calls.isEmpty)
}
expectWrongField { $0.label = "Agent prompt" }
expectWrongField { $0.kind = "terminal" }
expectWrongField { $0.wanted = false }
expectWrongField { $0.absent = true }
