import UIKit

/// The independent native OpenCode journey: open the authorized agent from
/// Sessions, type into the system field, press the real Send control, and see
/// the loopback model's response. No terminal input is sent on this path.
@MainActor
final class QualificationOpenCode {
    private enum Step {
        case sessions, timeline, field, send, response, stopEdit, stopSend, stopWait, done
    }
    private static let fieldLabel = "OpenCode prompt"
    private static let stopPrompt = "HOLD_STREAM_FOR_STOP-RUNE-IOS-20261210"
    private static let streamMarker = "SYNTHETIC-STUB-STREAMING-HOLD: waiting for Stop"
    private let agent: String
    private let prompt: String
    private let write: ([String: Any], String) throws -> Void
    private var step = Step.sessions
    private var opened = false
    private var frames = 0

    init(agent: String, prompt: String, write: @escaping ([String: Any], String) throws -> Void) {
        self.agent = agent
        self.prompt = prompt
        self.write = write
    }

    func observe(surface: RuneView, input: RuneInput) throws {
        guard step != .done else { return }
        frames += 1
        let row = element(surface, "phone-session-pane-\(agent)")
        switch step {
        case .sessions:
            if row == nil && !opened {
                guard surface.nativeControlAvailability("phone-back") == .ready else { return }
                guard surface.tapNativeControl("phone-back") == .queued else { return }
                opened = true
                return
            }
            guard let row else { return }
            guard row.accessibilityActivate() else {
                throw NativeFailure.message("Rune refused the OpenCode Sessions row.")
            }
            step = .timeline
        case .timeline:
            guard element(surface, "opencode-phone-send") != nil,
                  try focusPrompt(surface, input) else { return }
            step = .field
        case .field:
            guard input.context?.kind == "field",
                  input.context?.label == Self.fieldLabel else { return }
            input.insertText(prompt)
            step = .send
        case .send:
            guard draftReady(input, prompt), press(surface, "opencode-phone-send") else { return }
            step = .response
        case .response:
            guard element(surface, "opencode-phone-header") != nil,
                  seesReply(surface, QualificationEvidence.openCodeMarker + prompt) else { return }
            step = .stopEdit
        case .stopEdit:
            guard try focusPrompt(surface, input), draftReady(input, "") else { return }
            input.insertText(Self.stopPrompt)
            step = .stopSend
        case .stopSend:
            guard draftReady(input, Self.stopPrompt),
                  press(surface, "opencode-phone-send") else { return }
            step = .stopWait
        case .stopWait:
            // Stop can appear optimistically before the model has even
            // received this turn. Wait for its actual visible first chunk.
            guard seesReply(surface, Self.streamMarker),
                  press(surface, "opencode-phone-stop") else { return }
            let receipt: [String: Any] = [
                "schema": 1,
                "agent": agent,
                "prompt": prompt,
                "response": QualificationEvidence.openCodeMarker + prompt,
                "input_kind": "field",
                "field_label": Self.fieldLabel,
                "send": "opencode-phone-send",
                "stop": "opencode-phone-stop",
                "stop_prompt": Self.stopPrompt,
                "frames": frames,
                "input": "UIKit insertText into the labelled OpenCode prompt",
            ]
            try write(receipt, "rune-opencode.json")
            step = .done
        case .done:
            break
        }
    }

    private func focusPrompt(_ surface: RuneView, _ input: RuneInput) throws -> Bool {
        guard let field = element(surface, "prompt"),
              field.item?.role == "text-input" || field.item?.role == "multiline-text-input"
        else { return false }
        if input.context?.kind != "field" {
            guard field.accessibilityActivate() else {
                throw NativeFailure.message("Rune refused to focus the OpenCode prompt.")
            }
            return false
        }
        guard input.context?.label == Self.fieldLabel else {
            throw NativeFailure.message("Native input is not the OpenCode prompt.")
        }
        return true
    }

    private func draftReady(_ input: RuneInput, _ draft: String) -> Bool {
        input.context?.kind == "field" && input.context?.label == Self.fieldLabel
            && input.context?.text == draft
    }

    private func press(_ surface: RuneView, _ key: String) -> Bool {
        if surface.nativeControlAvailability(key) == .ready {
            return surface.tapNativeControl(key) == .queued
        }
        guard let button = element(surface, key), button.item?.states.contains("disabled") != true
        else { return false }
        return button.accessibilityActivate()
    }

    private func element(_ surface: RuneView, _ key: String) -> RuneElement? {
        _ = surface.reader.current()
        return surface.reader.elements.compactMap { $0 as? RuneElement }
            .first { $0.item?.key == key || $0.item?.id == key }
    }

    /// The native accessibility projection of what is visible now: only the
    /// reader's unclipped items, never an off-screen tree or a hidden field.
    private func seesReply(_ surface: RuneView, _ text: String) -> Bool {
        _ = surface.reader.current()
        return surface.reader.reading.items.contains {
            $0.whole && $0.role == "label" && $0.label == text
        }
    }
}
