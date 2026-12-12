private enum CheckError: Error { case sentinel }

// The shipped lazy callback is private, so this same-file extension drives
// the exact closure the app installs rather than a copy of it.
extension QualificationOpenCode {
    func forwardedWrite(_ receipt: [String: Any], _ name: String) throws {
        try launchJourney.writeForCheck(receipt, name)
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
