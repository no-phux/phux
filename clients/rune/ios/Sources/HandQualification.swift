#if targetEnvironment(simulator)
import UIKit

extension HandSurface {
    /// Opens the check's session from the list as VoiceOver does, types into
    /// its shell with the keyboard, and copies the answer from the screen.
    /// The answer never stands in the line that is typed.
    func qualify(_ probe: QualificationProbe) async throws {
        let marker = "B" + UUID().uuidString.prefix(8)
        let coded = marker.utf8.map { String(format: "\\%03o", $0) }.joined()
        try await wait("the session in the list") {
            guard let row = self.reader.elements.first(where: { $0.accessibilityLabel?.hasPrefix(probe.session) == true })
            else { return false }
            return row.accessibilityActivate()
        }
        try await wait("a pane that takes letters") { phux_native_writes(self.handle) == 1 }
        keyboard.qualify("printf '\(coded)\\n'")
        UIPasteboard.general.string = ""
        try await wait("the shell's answer") {
            self.run("select-all")
            self.run("copy")
            return UIPasteboard.general.string?.contains(marker) == true
        }
        try probe.write(["schema": 1, "marker_seen": true, "keyboard": keyboard.isUp], name: "hand.json")
        // The lane takes the file once it has its picture.
        let taken = URL.documentsDirectory.appending(path: "hand.json")
        try await wait("the picture") { !FileManager.default.fileExists(atPath: taken.path) }
    }

    private func wait(_ what: String, until done: () -> Bool) async throws {
        for _ in 0..<300 {
            if done() { return }
            try await Task.sleep(for: .milliseconds(100))
        }
        throw NativeFailure.message("Phux on the phone did not show \(what)")
    }
}
#endif
