#if targetEnvironment(simulator)
import UIKit

extension HandSurface {
    /// Finds a number that has left the screen, which only the history has, and comes back to where letters go.
    func findStep(_ probe: QualificationProbe) async throws {
        try probe.checkpoint("find: lines")
        keyboard.qualify("seq 300")
        // The rows of 1000 and more are not there, so 137 is in the text once, unless a word of an earlier step has it.
        try await until("the last of the lines") { try await self.wordAboveCaret() } is: { $0 == "300" }
        run("find-in-pane")
        try await wait("the field to find with") { self.keyboard.isUp && self.keyboard.intoState == "field" && self.keyboard.input.context != nil }
        try probe.checkpoint("find: typed")
        keyboard.input.insertText("137")
        var said = ""
        try await wait("how often the number is there") {
            said = self.reader.elements.compactMap(\.accessibilityLabel).first { $0.range(of: #"^[1-9][0-9]* of [1-9][0-9]*$"#, options: .regularExpression) != nil } ?? ""
            return !said.isEmpty
        }
        probe.note("find: \(said)")
        try await picture("ios-hand-find", probe)
        try await press("Close")
        try await wait("the keyboard back with the pane") { self.keyboard.isUp && self.keyboard.intoState == "pane" && self.keyboard.input.context != nil }
        let word = "FOUND" + UUID().uuidString.prefix(8)
        keyboard.qualify("echo \(word)")
        try await until("the line typed after the find") { try await self.wordAboveCaret() } is: { $0 == word }
        keyboard.qualify("")
    }
}
#endif
