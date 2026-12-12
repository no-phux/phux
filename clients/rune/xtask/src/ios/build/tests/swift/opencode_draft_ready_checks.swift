// The pending draft must still be the exact words, in the exact field.
extension QualificationOpenCode {
    func draftReadyForCheck(_ input: RuneInput, _ draft: String) -> Bool {
        draftReady(input, draft)
    }
}

let prompt = "RUNE-IOS-OPENCODE-20261210"
let input = RuneInput()
input.context = InputContext(kind: "field", label: "OpenCode prompt", text: prompt)
precondition(QualificationOpenCode().draftReadyForCheck(input, prompt))
precondition(!QualificationOpenCode().draftReadyForCheck(input, prompt + " "))
precondition(!QualificationOpenCode().draftReadyForCheck(input, String(prompt.dropLast())))
precondition(!QualificationOpenCode().draftReadyForCheck(
    input, "RUNE-IOS-OPENCODE-20261210RUNE-IOS-OPENCODE-QUESTION-20261210"))
input.context = InputContext(kind: "field", label: "Agent prompt", text: prompt)
precondition(!QualificationOpenCode().draftReadyForCheck(input, prompt))
input.context = InputContext(kind: "terminal", label: "OpenCode prompt", text: prompt)
precondition(!QualificationOpenCode().draftReadyForCheck(input, prompt))
input.context = nil
precondition(!QualificationOpenCode().draftReadyForCheck(input, prompt))
