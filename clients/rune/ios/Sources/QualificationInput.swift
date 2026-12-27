import UIKit

extension QualificationProbe {
    /// Open input through the visible UIKit controls on the resting canvas.
    func openKeyboard(input: RuneInput, report: [String: Any]) {
        guard let control = keyboardControl else { return }
        // Over protocol 2 the bar has no menu: a tap on the block opens it.
        if report["protocol"] as? Int == 2 {
            keyboardControl = nil
            surface?.tapStage()
            return
        }
        switch tapQualificationControl(control, input: input, report: report) {
        case .queued: keyboardControl = control == "phone-more" ? "phone-show-keyboard" : nil
        case .unavailable: break
        case .rejected: failure("Rune rejected the control that opens terminal input.")
        }
    }

    static func markerCommand(_ marker: String) -> String {
        let octal = "[[\(marker)]]\n".utf8.map { String(format: "\\%03o", Int($0)) }.joined()
        return "printf '\(octal)'"
    }

    func typeCommand(_ command: String, input: RuneInput, bridge: NativeBridge) {
        // Same attempt clock as the InputKey send, written before it.
        bridge.traceInputReady()
        // The same UIKit override used by the system keyboard; not an
        // OS-generated keystroke/IME qualification claim.
        input.insertText(command)
        input.insertText("\n")
    }
}
