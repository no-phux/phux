// Two presented frames after one terminal guard failure: the actual dispatch
// must not invoke the journey again, mutate, send or rewrite a receipt.

extension QualificationProbe {
    func dispatchForCheck(_ input: RuneInput) {
        observeOpenCodeJourney(input: input)
    }
}

let directSurface = RuneView()
directSurface.reader.elements = [actorElement("prompt", role: "text-input"),
                                 actorElement("opencode-phone-send", role: "button")]
directSurface.reader.reading.items = [readingItem(role: "label", label: "Live")]
directSurface.availability["opencode-phone-send"] = .ready
directSurface.timeline = "@3"

let directInput = RuneInput()
directInput.refusesInsert = true
directInput.context = InputContext(token: 1, revision: 1, kind: "field",
                                   label: "OpenCode prompt", text: "", wanted: true)
let directProbe = QualificationProbe()
let directJourney = QualificationOpenCode(
    agent: "@3", prompt: "prompt", question: "question"
) { data, name in
    try directProbe.write(data, name: name)
}
directJourney.seedForCheck("prompt")
directProbe.surface = directSurface
directProbe.openCodeJourney = directJourney

directProbe.dispatchForCheck(directInput)
precondition(directProbe.progress.finished)
precondition(directInput.calls == ["insert:prompt"], "the refused insert threw")
precondition(directSurface.taps.isEmpty)
precondition(directJourney.stepForCheck == "prompt")
let firstWrites = directProbe.writes.map { $0.1 }
precondition(firstWrites.contains("rune-opencode.json"))
precondition(firstWrites.contains("rune-qualification.json"))

// The field is now valid again; the next frame must not retry the type.
directInput.refusesInsert = false
directProbe.dispatchForCheck(directInput)
precondition(directInput.calls == ["insert:prompt"], "no second mutation")
precondition(directSurface.taps.isEmpty, "no second Send")
precondition(directJourney.stepForCheck == "prompt")
precondition(directProbe.writes.map { $0.1 } == firstWrites, "no receipt overwrite")

// The relaunch pass is symmetric: one failure stops the next frame too.
let resumeProbe = QualificationProbe()
let resumeSurface = RuneView()
resumeProbe.surface = resumeSurface
let resumeJourney = QualificationOpenCodeResume()
resumeProbe.openCodeResumeJourney = resumeJourney
resumeProbe.dispatchForCheck(RuneInput())
precondition(resumeJourney.observations == 1)
precondition(resumeProbe.progress.finished)
let resumeWrites = resumeProbe.writes.map { $0.1 }
precondition(resumeWrites == ["rune-qualification.json", "rune-opencode-resume.json"])
resumeProbe.dispatchForCheck(RuneInput())
precondition(resumeJourney.observations == 1, "no second resume frame")
precondition(resumeProbe.writes.map { $0.1 } == resumeWrites)
