import Foundation

/// One qualification probe's launch arguments, parsed once. A missing flag,
/// a contradictory mode, or a device build's absent simulator path yields
/// `nil`, so no half-written journey can run.
struct QualificationProbeArguments {
    let session: String
    let resuming: Bool
    let command: String
    let marker: String
    /// The private pairing fixture's file name, when the app is fresh.
    let configuration: String?
    /// The direct OpenCode journey's prompt, question and pre-created agent.
    let openCode: (prompt: String, question: String, agent: String)?
    /// The relaunch pass's original and launched agents, and the direct
    /// journey's prompt whose earlier turn must persist.
    let openCodeResume: (original: String, launched: String, prompt: String)?

    init?(_ arguments: [String]) {
        func value(_ flag: String) -> String? {
            guard let at = arguments.firstIndex(of: flag), at + 1 < arguments.count else { return nil }
            return arguments[at + 1]
        }
        guard let session = value("--qualification-session") else { return nil }
        let resuming = arguments.contains("--qualification-resume")
        let prompt = value("--qualification-opencode")
        let question = value("--qualification-opencode-question")
        let agent = value("--qualification-opencode-agent")
        let resumeOriginal = value("--qualification-opencode-resume")
        let resumeLaunched = value("--qualification-opencode-launched")
        let resumePrompt = value("--qualification-opencode-resume-prompt")
        self.session = session
        self.resuming = resuming
        self.command = value("--qualification-input") ?? ""
        self.marker = value("--qualification-marker") ?? ""
        self.configuration = value("--qualification-configuration")
        if resumeOriginal != nil || resumeLaunched != nil || resumePrompt != nil {
            guard resuming, prompt == nil, question == nil, agent == nil,
                  let resumeOriginal, !resumeOriginal.isEmpty,
                  let resumeLaunched, !resumeLaunched.isEmpty,
                  let resumePrompt, !resumePrompt.isEmpty else { return nil }
            self.openCode = nil
            self.openCodeResume = (resumeOriginal, resumeLaunched, resumePrompt)
            return
        }
        self.openCodeResume = nil
        if let prompt {
            guard let agent, !agent.isEmpty, let question, !question.isEmpty else { return nil }
            self.openCode = (prompt, question, agent)
        } else {
            guard !command.isEmpty, !marker.isEmpty else { return nil }
            self.openCode = nil
        }
        if resuming && openCode != nil { return nil }
    }
}

/// The fresh launch's private pairing document. It is removed as it is read,
/// so no later launch can replay the enrollment ticket.
func readQualificationFixture(_ filename: String) throws -> [String: Any] {
    let directory = try FileManager.default.url(for: .documentDirectory, in: .userDomainMask,
                                                 appropriateFor: nil, create: false)
    let path = directory.appendingPathComponent(filename)
    let bytes = try Data(contentsOf: path)
    try FileManager.default.removeItem(at: path)
    guard let value = try JSONSerialization.jsonObject(with: bytes) as? [String: Any] else {
        throw NativeFailure.message("Invalid qualification fixture.")
    }
    return value
}
