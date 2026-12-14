// The first-send warning is sticky through every later record.

extension QualificationOpenCode {
    func prepareForCheck(frames: Int, sent: (frames: Int, time: Int64)?, entered: Int64,
                         label: String?,
                         write: @escaping ([String: Any], String) throws -> Void) {
        self.frames = frames
        self.firstSend = sent.map { (frames: $0.frames, time: $0.time) }
        self.stageEnteredUnixMs = entered
        warningLabel = label
        self.write = write
    }
    func labelForCheck(_ label: String?) { warningLabel = label }
    func recordForCheck(_ stage: Step) { record(stage) }
    func warningForCheck() { recordFirstSendWarning(RuneView()) }
}

var writes: [([String: Any], String)] = []
let journey = QualificationOpenCode()
journey.prepareForCheck(
    frames: 7, sent: (5, 1000), entered: 900,
    label: "Delivery unconfirmed: 3 attempts. Your prompt is back in the field."
) {
    writes.append(($0, $1))
}
journey.recordForCheck(.send)
precondition(writes.count == 1)
precondition(writes[0].1 == "rune-opencode-stage.json")
let sent = writes[0].0
precondition(Set(sent.keys) == ["schema", "stage", "frames",
                                "stage_entered_unix_ms", "first_send_unix_ms"])
precondition(sent["stage"] as? String == "send")
precondition(sent["first_send_unix_ms"] as? Int64 == 1000)

// The reply stage captures the warning with the first send's own frame count.
journey.warningForCheck()
precondition(writes.count == 2)
let reply = writes[1].0
precondition(reply["stage"] as? String == "reply")
precondition(reply["frames"] as? Int == 5)
precondition((reply["stage_entered_unix_ms"] as? Int64 ?? 0) > 0)
precondition(reply["first_send_unix_ms"] as? Int64 == 1000)
precondition(reply["first_send_warning"] as? String == "unconfirmed")
let warningTime = reply["warning_unix_ms"] as? Int64
precondition((warningTime ?? 0) > 0)
precondition(Set(reply.keys) == ["schema", "stage", "frames", "stage_entered_unix_ms",
                                 "first_send_unix_ms", "first_send_warning",
                                 "warning_unix_ms"])

// Every later stage record carries the same evidence instead of erasing it.
for stage in [Step.questionSend, .questionAwait, .questionPick, .questionSubmit,
              .stopSend, .stopWait, .stopSettling, .launch, .done] {
    let before = writes.count
    journey.recordForCheck(stage)
    precondition(writes.count == before + 1)
    let record = writes.last!.0
    precondition(record["stage"] as? String == stage.rawValue)
    precondition(record["first_send_unix_ms"] as? Int64 == 1000)
    precondition(record["first_send_warning"] as? String == "unconfirmed")
    precondition(record["warning_unix_ms"] as? Int64 == warningTime)
}

// A second observation cannot replace the first kind or time.
let writesBeforeSecondWarning = writes.count
journey.labelForCheck("Not sent: refused")
journey.warningForCheck()
precondition(writes.count == writesBeforeSecondWarning)
precondition(writes.last!.0["first_send_warning"] as? String == "unconfirmed")
precondition(writes.last!.0["warning_unix_ms"] as? Int64 == warningTime)

// An unrelated words row records nothing at all.
var plain: [([String: Any], String)] = []
let quiet = QualificationOpenCode()
quiet.prepareForCheck(frames: 2, sent: (1, 10), entered: 20, label: "Ready") {
    plain.append(($0, $1))
}
quiet.warningForCheck()
precondition(plain.isEmpty)
quiet.labelForCheck("Not sent: refused")
quiet.warningForCheck()
precondition(plain.count == 1)
precondition(plain[0].0["first_send_warning"] as? String == "refused")
precondition(plain[0].0["first_send_unix_ms"] as? Int64 == 10)
