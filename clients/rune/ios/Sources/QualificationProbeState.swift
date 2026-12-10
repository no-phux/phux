import UIKit

extension QualificationProbe {
    /// Bounded, payload-free forensic state, not qualification input. Action
    /// results use the report read BEFORE that action; only a later frame's
    /// observation can witness its pending/cleared composer state.
    func recordProbe(_ report: [String: Any], input: RuneInput, afterAction: Bool = false) {
        #if targetEnvironment(simulator)
        let composer = report["composer"] as? [String: Any]
        let composeControl = surface?.glassEvidence.first { $0["id"] as? String == "phone-compose" }
        var value: [String: Any] = [
            "schema": 1, "composer_step": composerStep.rawValue,
            "send_queued": composerStep == .receipt,
            "input_injected": progress.injected, "qualification_finished": progress.finished,
            "report_before_action": afterAction,
            "connected": report["connected"] as? Bool ?? false,
            "input_ready": report["input_ready"] as? Bool ?? false,
            "initial_marker_seen": report["marker_seen"] as? Bool ?? false,
            "composer_present": composer != nil,
            "composer_pending": composer?["pending"] as? Bool ?? false,
            "composer_draft_empty": composer?["draft_empty"] as? Bool ?? false,
            "editor_present": input.context != nil,
            "editor_is_first_responder": input.isFirstResponder,
            "editor_is_composer": input.context?.label == "Terminal message",
            "editor_draft_empty": input.context?.text.isEmpty == true,
            "hardware_keyboard": report["hardware_keyboard"] as? Bool ?? false,
            "keyboard_overlap": report["keyboard_overlap"] as? Double ?? 0,
            "accessory_present": report["accessory_present"] as? Bool ?? false,
            "composer_owner_present": report["composer_owner_present"] as? Bool ?? false,
            "host_compose_present": composeControl != nil,
            "host_compose_enabled": composeControl?["enabled"] as? Bool ?? false,
            "host_compose_shown": composeControl?["shown"] as? Bool ?? false,
        ]
        // Fixed delivery facts only; never the submitted text or raw errors.
        value["composer_delivery"] = ComposerDeliveryEvidence.snapshot(report["composer_delivery"])
        value["control_dispatch"] = controlProbe
        let snapshot = value as NSDictionary
        guard !snapshot.isEqual(probeSnapshot) else { return }
        probeSnapshot = snapshot
        // Counters do not cause per-frame writes of an otherwise unchanged state.
        value["observed_report_frames"] = report["frames"] as? UInt64 ?? 0
        value["system_uptime_ms"] = UInt64(ProcessInfo.processInfo.systemUptime * 1000)
        do { try write(value, name: "rune-probe-state.json") }
        catch { NSLog("Qualification probe state could not be recorded.") }
        #endif
    }
}
