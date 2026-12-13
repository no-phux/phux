private enum CheckError: Error { case sentinel }

// The shipped lazy callback is private, so this same-file extension drives
// the exact closure the app installs rather than a copy of it.
extension QualificationOpenCode {
    func forwardedWrite(_ receipt: [String: Any], _ name: String) throws {
        try launchJourney.writeForCheck(receipt, name)
    }

    func markFirstSendForCheck(_ sent: Int64, warning: String, at time: Int64) {
        diagnostics.sent(at: sent)
        diagnostics.warn(warning, at: time)
    }
}

extension QualificationOpenCodeLaunch {
    func writeForCheck(_ receipt: [String: Any], _ name: String) throws {
        try write(receipt, name)
    }
}

var forwarded: [([String: Any], String)] = []
let receipt: [String: Any] = ["schema": 1, "stage": "done", "frames": 12]
let journey = QualificationOpenCode(
    agent: "agent-1", prompt: "prompt", question: "question"
) { data, name in
    forwarded.append((data, name))
}
try journey.forwardedWrite(receipt, "rune-opencode.json")
precondition(forwarded.count == 1, "one receipt, one write")
precondition(forwarded[0].1 == "rune-opencode.json", "the file name is forwarded")
precondition(forwarded[0].0["schema"] as? Int == 1, "the receipt is forwarded whole")
precondition(forwarded[0].0["stage"] as? String == "done")
precondition(forwarded[0].0["frames"] as? Int == 12)

// A refused write must surface through the same callback, unwrapped.
let failing = QualificationOpenCode(
    agent: "agent-2", prompt: "prompt", question: "question"
) { _, _ in
    throw CheckError.sentinel
}
do {
    try failing.forwardedWrite(["schema": 1], "rune-opencode-stage.json")
    preconditionFailure("a refused write must propagate")
} catch CheckError.sentinel {
} catch {
    preconditionFailure("a write must propagate its own error")
}

// The launch pass writes the same stage file: its record keeps the journey's
// sticky first-send warning, while a non-stage receipt stays untouched.
var stages: [([String: Any], String)] = []
let warned = QualificationOpenCode(
    agent: "agent-3", prompt: "prompt", question: "question"
) { data, name in
    stages.append((data, name))
}
warned.markFirstSendForCheck(1000, warning: "unconfirmed", at: 1250)
try warned.forwardedWrite(["schema": 1, "stage": "launchBack", "frames": 40,
                           "stage_entered_unix_ms": 1400], "rune-opencode-stage.json")
precondition(stages.count == 1)
precondition(stages[0].1 == "rune-opencode-stage.json")
let launchStage = stages[0].0
precondition(launchStage["stage"] as? String == "launchBack")
precondition(launchStage["frames"] as? Int == 40)
precondition(launchStage["first_send_unix_ms"] as? Int64 == 1000)
precondition(launchStage["first_send_warning"] as? String == "unconfirmed")
precondition(launchStage["warning_unix_ms"] as? Int64 == 1250)
try warned.forwardedWrite(receipt, "rune-opencode.json")
precondition(stages.count == 2)
precondition(stages[1].1 == "rune-opencode.json")
precondition(stages[1].0["first_send_warning"] == nil)
precondition(NSDictionary(dictionary: stages[1].0).isEqual(to: receipt))
