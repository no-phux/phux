// Drive the actual actor with inert adapters: every prompt type is bound to
// the original timeline and its fresh token, every send rechecks that token
// and the exact draft, and a reply latches only on the original timeline.

@MainActor
final class ActorStage {
    let surface = RuneView()
    let input = RuneInput()
    let journey: QualificationOpenCode

    init(agent: String = "@3") {
        journey = QualificationOpenCode(agent: agent, prompt: "prompt", question: "question") {
            _, _ in
        }
    }
}

extension QualificationOpenCode {
    func seedForCheck(_ stage: String, reply: Bool = false, questionReply: Bool = false) {
        step = Step(rawValue: stage) ?? .sessions
        sawReply = reply
        sawQuestionReply = questionReply
    }

    var stepForCheck: String { step.rawValue }
    var pendingTokenForCheck: UInt64? { pendingDraftToken }
    var sawReplyForCheck: Bool { sawReply }
    var sawQuestionReplyForCheck: Bool { sawQuestionReply }
    func seedFirstSend() { firstSend = (1, 1000) }
}

@MainActor
func actorElement(_ key: String, role: String, label: String? = nil,
                  states: Set<String> = []) -> RuneElement {
    let element = RuneElement()
    element.item = RuneElement.Item(key: key, id: nil, role: role, label: label,
                                    states: states)
    element.activate = { true }
    return element
}

func readingItem(key: String? = nil, role: String, label: String,
                 whole: Bool = true) -> RuneReading.Item {
    RuneReading.Item(key: key, role: role, label: label, whole: whole)
}

@MainActor
func showPrompt(_ stage: ActorStage, live: Bool = true) {
    stage.surface.reader.elements = [actorElement("prompt", role: "editable-combo-box"),
                                     actorElement("opencode-phone-send", role: "button")]
    stage.surface.reader.reading.items = live
        ? [readingItem(role: "label", label: "Live")] : []
    stage.surface.timeline = "@3"
    stage.surface.availability["opencode-phone-send"] = .ready
}

@MainActor
func typedFirstPrompt(_ stage: ActorStage) throws {
    stage.input.context = InputContext(token: 1, revision: 1, kind: "field",
                                       label: "OpenCode prompt", text: "", wanted: true)
    showPrompt(stage)
    stage.journey.seedForCheck("prompt")
    try stage.journey.observe(surface: stage.surface, input: stage.input)
    precondition(stage.input.calls == ["insert:prompt"])
    precondition(stage.journey.pendingTokenForCheck == 1)
    precondition(stage.journey.stepForCheck == "send")
}

// The exact typed prompt sends once, with the token this type captured.
let sent = ActorStage()
try typedFirstPrompt(sent)
try sent.journey.observe(surface: sent.surface, input: sent.input)
precondition(sent.surface.taps == ["opencode-phone-send"])
precondition(sent.journey.stepForCheck == "reply")
try sent.journey.observe(surface: sent.surface, input: sent.input)
precondition(sent.surface.taps.count == 1, "one send, never a retry")

// Every send predicate rechecks the fresh token, wanted input, composition,
// the exact draft and the original timeline; none of these may send.
@MainActor
func expectNoSend(_ mutate: (ActorStage) -> Void) throws {
    let stage = ActorStage()
    try typedFirstPrompt(stage)
    mutate(stage)
    try stage.journey.observe(surface: stage.surface, input: stage.input)
    precondition(stage.surface.taps.isEmpty)
    precondition(stage.journey.stepForCheck == "send")
}
try expectNoSend { $0.input.context?.token = 2 }
try expectNoSend { $0.input.context?.text = "promptX" }
try expectNoSend { $0.surface.timeline = "@9" }
try expectNoSend { $0.input.context?.wanted = false }
try expectNoSend { $0.input.markedTextRange = NSObject() }
try expectNoSend { $0.input.context = nil }

// A wrong-timeline reply must not latch; returning to the original with the
// reply no longer visible still must not authorize a clear.
let reply = ActorStage()
reply.input.context = InputContext(token: 7, revision: 1, kind: "field",
                                   label: "OpenCode prompt", text: "prompt", wanted: true)
reply.surface.timeline = "@9"
reply.surface.reader.elements = [actorElement("prompt", role: "text-input")]
let openTerminal = readingItem(key: "opencode-open-terminal", role: "button",
                               label: "Back to terminal")
let replyLabel = readingItem(role: "label", label: "SYNTHETIC-STUB-REPLY-OK: prompt")
reply.surface.reader.reading.items = [openTerminal, replyLabel]
reply.surface.availability["opencode-phone-send"] = .ready
reply.journey.seedForCheck("reply")
try reply.journey.observe(surface: reply.surface, input: reply.input)
precondition(!reply.journey.sawReplyForCheck)
precondition(reply.input.calls.isEmpty)

reply.surface.timeline = "@3"
reply.surface.reader.reading.items = [openTerminal]
try reply.journey.observe(surface: reply.surface, input: reply.input)
precondition(!reply.journey.sawReplyForCheck)
precondition(reply.input.calls.isEmpty, "a wrong-timeline latch never authorizes clearing")

// The exact reply on the original timeline latches, then clears this
// journey's own restored prompt and types the question with its token.
reply.surface.reader.reading.items = [openTerminal, replyLabel]
try reply.journey.observe(surface: reply.surface, input: reply.input)
precondition(reply.journey.sawReplyForCheck)
precondition(reply.input.calls == ["selectAll", "delete", "insert:question"])
precondition(reply.journey.pendingTokenForCheck == 7)
precondition(reply.journey.stepForCheck == "questionSend")

// The question send rechecks the exact question draft and one press.
reply.input.context?.text = "questionX"
try reply.journey.observe(surface: reply.surface, input: reply.input)
precondition(reply.surface.taps.isEmpty)
reply.input.context?.text = "question"
try reply.journey.observe(surface: reply.surface, input: reply.input)
precondition(reply.surface.taps == ["opencode-phone-send"])
precondition(reply.journey.stepForCheck == "questionAwait")

// The question dock legitimately retires the token and the answered reply is
// latched on the original timeline; the stop draft must capture the fresh
// token that typing actually landed on. Dock/Submit identity is pre-existing
// and is not changed by this recovery contract.
reply.input.context = InputContext(token: 9, revision: 2, kind: "field",
                                   label: "OpenCode prompt", text: "", wanted: true)
reply.surface.reader.elements = [actorElement("prompt", role: "text-input"),
                                 actorElement("q-opt-0", role: "button", label: "Cedar"),
                                 actorElement("q-next", role: "button", label: "Send")]
try reply.journey.observe(surface: reply.surface, input: reply.input)
precondition(reply.journey.stepForCheck == "questionPick")
reply.surface.reader.elements = [actorElement("prompt", role: "text-input"),
                                 actorElement("q-opt-0", role: "button", label: "Cedar",
                                              states: ["selected"]),
                                 actorElement("q-next", role: "button", label: "Send")]
try reply.journey.observe(surface: reply.surface, input: reply.input)
precondition(reply.journey.stepForCheck == "questionSubmit")

reply.surface.reader.elements = [actorElement("prompt", role: "text-input")]
reply.surface.reader.reading.items = [
    readingItem(role: "label", label: "SYNTHETIC-STUB-QUESTION-ANSWERED-CEDAR"),
]
try reply.journey.observe(surface: reply.surface, input: reply.input)
precondition(reply.journey.sawQuestionReplyForCheck)
precondition(reply.input.context?.text == "HOLD_STREAM_FOR_STOP-RUNE-IOS-20261210")
precondition(reply.journey.pendingTokenForCheck == 9)
precondition(reply.journey.stepForCheck == "stopSend")

try reply.journey.observe(surface: reply.surface, input: reply.input)
precondition(reply.surface.taps.count == 2)
precondition(reply.journey.stepForCheck == "stopWait")

// A queued Stop must not navigate away while the original turn is busy.
reply.journey.seedFirstSend()
reply.surface.reader.reading.items = [
    readingItem(role: "label", label: "SYNTHETIC-STUB-STREAMING-HOLD: waiting for Stop"),
]
reply.surface.availability["opencode-phone-stop"] = .ready
try reply.journey.observe(surface: reply.surface, input: reply.input)
precondition(reply.surface.taps.last == "opencode-phone-stop")
showPrompt(reply)
reply.surface.reader.elements.append(actorElement("opencode-phone-stop", role: "button",
                                                  states: ["disabled"]))
try reply.journey.observe(surface: reply.surface, input: reply.input)
precondition(reply.journey.stepForCheck == "stopSettling")
showPrompt(reply)
reply.surface.timeline = "@9"
try reply.journey.observe(surface: reply.surface, input: reply.input)
precondition(reply.journey.stepForCheck == "stopSettling")
showPrompt(reply)
try reply.journey.observe(surface: reply.surface, input: reply.input)
precondition(reply.journey.stepForCheck == "launch")
precondition(reply.surface.taps.count == 3)

// The stop send refuses a non-original timeline and a token that changed
// after the actor typed it.
let stale = ActorStage()
stale.journey.seedForCheck("questionSubmit", questionReply: true)
stale.input.context = InputContext(token: 4, revision: 1, kind: "field",
                                   label: "OpenCode prompt", text: "", wanted: true)
stale.surface.timeline = "@3"
stale.surface.reader.elements = [actorElement("prompt", role: "text-input"),
                                 actorElement("opencode-phone-send", role: "button")]
stale.surface.reader.reading.items = [
    readingItem(role: "label", label: "SYNTHETIC-STUB-QUESTION-ANSWERED-CEDAR"),
]
stale.surface.availability["opencode-phone-send"] = .ready
try stale.journey.observe(surface: stale.surface, input: stale.input)
precondition(stale.journey.pendingTokenForCheck == 4)
precondition(stale.journey.stepForCheck == "stopSend")
stale.surface.timeline = "@9"
try stale.journey.observe(surface: stale.surface, input: stale.input)
precondition(stale.surface.taps.isEmpty)
stale.surface.timeline = "@3"
stale.input.context?.token = 5
try stale.journey.observe(surface: stale.surface, input: stale.input)
precondition(stale.surface.taps.isEmpty, "a token change without a fresh type never sends")

// The stop draft is writable only as the named field on the original agent.
stale.input.context?.token = 4
stale.input.context?.kind = "terminal"
try stale.journey.observe(surface: stale.surface, input: stale.input)
precondition(stale.surface.taps.isEmpty)
stale.input.context?.kind = "field"
try stale.journey.observe(surface: stale.surface, input: stale.input)
precondition(stale.surface.taps == ["opencode-phone-send"])
precondition(stale.journey.stepForCheck == "stopWait")
