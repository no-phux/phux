#if targetEnvironment(simulator)
import UIKit

/// A tap while the keyboard is still sliding away, after a pause. It is judged by the pane's room above the safe area
/// and, in the plain pane, by a typed line that arrives. UIKit's shown and hidden reports are not used: they come late,
/// so a check on them can fail with the keyboard on screen.
extension HandSurface {
    static let quickTapPauses = [0, 100, 200, 300]

    /// `typed` is false in Claude's modes: there the shell's read has echo off, so a typed line cannot be seen.
    func quickTaps(_ probe: QualificationProbe, typed: Bool) async throws {
        for pause in HandSurface.quickTapPauses {
            try await quickTap(probe, pauseMs: pause, typed: typed)
        }
    }

    private func quickTap(_ probe: QualificationProbe, pauseMs: Int, typed: Bool) async throws {
        // Tap inside the visible terminal even before the keyboard moves.
        let center = CGPoint(x: bounds.midX, y: (bounds.height - keyboardRoom + safeAreaInsets.top) / 2)
        let name = "quick tap, pause \(pauseMs) ms" + (typed ? "" : ", Claude's modes")
        try probe.checkpoint("\(name): start")
        if typed {
            // An empty line ends the shell's read, so the typed line below lands at a prompt.
            keyboard.qualify("")
            try await settledCaret("before \(name)")
        }
        try probe.checkpoint(flags("\(name): away"))
        _ = keyboard.input.resignFirstResponder()
        try await Task.sleep(for: .milliseconds(pauseMs))
        await touch([center])
        try await Task.sleep(for: .seconds(1))
        try probe.checkpoint(flags("\(name): judged"))
        try await wait("the pane above the keyboard after \(name)") { self.keyboardRoom > self.safeAreaInsets.bottom + 1 }
        guard phux_native_writes(handle) == 1 else {
            throw NativeFailure.message("\(name): the pane does not take letters: \(diagnostics(nil))")
        }
        if typed { try await typedLineArrives(name) }
    }

    private func typedLineArrives(_ name: String) async throws {
        let word = "QUICK" + UUID().uuidString.prefix(8)
        keyboard.qualify("echo \(word); read x")
        try await until("the typed line after \(name)") { try await self.wordAboveCaret() } is: { $0 == word }
        keyboard.qualify("")
        try await settledCaret("after \(name)")
    }
}
#endif
