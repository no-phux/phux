#if targetEnvironment(simulator)
import UIKit

extension BloodTerminal {
    /// Use the same pairing and isolated shell as the full workspace test.
    /// Never put the expected response verbatim in the terminal's input.
    func qualify(_ probe: QualificationProbe) async throws {
        let marker = "B" + UUID().uuidString.prefix(8)
        let bytes = marker.utf8.map { String(format: "\\%03o", $0) }.joined()
        var sent = false
        for _ in 0..<300 {
            try await Task.sleep(for: .milliseconds(100))
            if connected && !sent {
                keyboard.qualify("printf '\(bytes)\\n'")
                sent = true
            }
            if sent && grid.visibleText.contains(marker) {
                let directory = try FileManager.default.url(for: .documentDirectory, in: .userDomainMask,
                                                             appropriateFor: nil, create: true)
                try await Task.sleep(for: .milliseconds(400))
                let screen = UIGraphicsImageRenderer(bounds: bounds).image { _ in
                    drawHierarchy(in: bounds, afterScreenUpdates: true)
                }
                guard let png = screen.pngData() else { throw NativeFailure.message("Missing Blood screenshot") }
                try png.write(to: directory.appendingPathComponent("blood-terminal.png"), options: .atomic)
                try probe.write(["schema": 1, "marker_seen": true, "keyboard": keyboard.visible], name: "blood-terminal.json")
                keyboard.hide()
                return
            }
        }
        throw NativeFailure.message("Blood terminal did not echo the challenge: \(state)")
    }
}
#endif
