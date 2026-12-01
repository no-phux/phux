import UIKit

extension QualificationProbe {
    /// Exercise the UIKit buttons and editor. The output marker is encoded
    /// in the draft so shell echo alone cannot match it.
    func exerciseComposer(_ input: RuneInput, bridge: NativeBridge, report: [String: Any]) throws -> Bool {
        switch composerStep {
        case .open:
            if queueControl("phone-compose", input: input, report: report) {
                composerStep = .edit
                recordProbe(report, input: input, afterAction: true)
            }
        case .edit:
            try editComposer(input, bridge: bridge, report: report)
        case .receipt:
            guard input.context?.text.isEmpty == true else { return false }
            return try bridge.report(marker: composerMarker)["marker_seen"] as? Bool == true
        }
        return false
    }

    private func editComposer(_ input: RuneInput, bridge: NativeBridge, report: [String: Any]) throws {
        guard input.isFirstResponder, input.context?.label == "Terminal message" else { return }
        if input.context?.text.isEmpty == true {
            input.insertText(Self.markerCommand(composerMarker))
            recordProbe(report, input: input, afterAction: true)
            return
        }
        let observation = try bridge.report(marker: composerMarker)
        guard observation["marker_seen"] as? Bool == false else {
            failure("A terminal draft was delivered before Send."); return
        }
        let next = composerStep.afterSend(inputReady: observation["input_ready"] as? Bool == true) {
            queueControl("phone-compose-send", input: input, report: report)
        }
        if next != composerStep {
            composerStep = next
            recordProbe(report, input: input, afterAction: true)
        }
    }

    private func queueControl(_ id: String, input: RuneInput, report: [String: Any]) -> Bool {
        switch surface?.tapNativeControl(id) ?? .unavailable {
        case .unavailable: return false // No action dispatched: ordinary readiness polling.
        case .queued: return true // Execution and delivery remain unproved.
        case .rejected:
            failure("Rune rejected a native qualification control before queueing.")
            recordProbe(report, input: input, afterAction: true)
            return false // Failure is latched; never dispatch this action again.
        }
    }
}
