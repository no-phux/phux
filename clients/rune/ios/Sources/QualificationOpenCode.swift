import UIKit

/// The independent native OpenCode journey: open the authorized agent from
/// Sessions, type into the system field, press the real Send control, see the
/// loopback model's response, answer one native question, and stop a held
/// stream. No terminal input is sent on this path.
///
/// A settled painted frame stops production drawing, so every branch below
/// either performs a real action (which wakes the surface) or returns as
/// waiting; no branch only changes `step` and waits for another frame.
@MainActor
final class QualificationOpenCode {
    private enum Step: String {
        case sessions, prompt, send, reply, questionSend, questionAwait, questionPick
        case questionSubmit, stopSend, stopWait, launch, done
    }
    private static let fieldLabel = "OpenCode prompt"
    private static let stopPrompt = "HOLD_STREAM_FOR_STOP-RUNE-IOS-20261210"
    private static let streamMarker = "SYNTHETIC-STUB-STREAMING-HOLD: waiting for Stop"
    private static let optionKey = "q-opt-0"
    private static let optionLabel = "Cedar"
    private static let submitKey = "q-next"
    private static let submitLabel = "Submit"
    private let agent: String
    private let prompt: String
    private let questionPrompt: String
    private let write: ([String: Any], String) throws -> Void
    private var step = Step.sessions
    private var started = false
    private var opened = false
    private var frames = 0
    private var sawReply = false
    private var selected = false
    private var submitPresses = 0
    private var sawQuestionReply = false
    private var firstSend: (frames: Int, time: Int64)?
    private var recordedFirstSendWarning = false
    /// The host wall-clock millisecond this stage was recorded at, kept so a
    /// later warning write never drops the stage's own entry time.
    private var stageEnteredUnixMs: Int64 = 0
    /// The direct journey's receipt, completed by the in-app launch pass.
    private var directReceipt: [String: Any]?
    private lazy var launchJourney = QualificationOpenCodeLaunch(
        original: agent, echo: QualificationEvidence.openCodeMarker + prompt,
        directTexts: [prompt, questionPrompt, Self.stopPrompt,
                      QualificationEvidence.openCodeQuestionReply,
                      QualificationEvidence.openCodeMarker + prompt]) {
        [unowned self] in try write($0, name: $1)
    }

    init(agent: String, prompt: String, question: String,
         write: @escaping ([String: Any], String) throws -> Void) {
        self.agent = agent
        self.prompt = prompt
        self.questionPrompt = question
        self.write = write
    }

    func observe(surface: RuneView, input: RuneInput) throws {
        guard step != .done else { return }
        frames += 1
        if !started {
            started = true
            record(step)
        }
        switch step {
        case .sessions:
            let row = element(surface, "phone-session-pane-\(agent)")
            if row == nil {
                guard !opened else { return }
                guard surface.nativeControlAvailability("phone-back") == .ready else { return }
                guard surface.tapNativeControl("phone-back") == .queued else { return }
                opened = true
                return
            }
            guard let row else { return }
            guard row.accessibilityActivate() else {
                throw NativeFailure.message("Rune refused the OpenCode Sessions row.")
            }
            enter(.prompt)
        case .prompt:
            // Opening the authorized pane can draw its composer before
            // the service's event stream has finished connecting. Start
            // this journey from the actual live conversation, not its shell.
            guard seesReply(surface, "Live"),
                  element(surface, "opencode-phone-send") != nil,
                  try focusPrompt(surface, input) else { return }
            input.insertText(prompt)
            enter(.send)
        case .send:
            guard seesReply(surface, "Live"), draftReady(input, prompt),
                  press(surface, "opencode-phone-send") else { return }
            firstSend = (frames, Self.wallMilliseconds())
            enter(.reply)
        case .reply:
            if !sawReply {
                guard seesAction(surface, "opencode-open-terminal", "Open terminal"),
                      seesReply(surface, QualificationEvidence.openCodeMarker + prompt) else {
                    recordFirstSendWarning(surface)
                    return
                }
                sawReply = true
            }
            // The composer may need a focus tap after a reply; the reply can
            // then scroll away, so the observation above is latched once.
            guard try focusPrompt(surface, input) else { return }
            input.insertText(questionPrompt)
            enter(.questionSend)
        case .questionSend:
            guard draftReady(input, questionPrompt),
                  press(surface, "opencode-phone-send") else { return }
            enter(.questionAwait)
        case .questionAwait:
            guard submitPresses == 0,
                  let option = element(surface, Self.optionKey),
                  option.item?.label == Self.optionLabel,
                  let next = element(surface, Self.submitKey),
                  next.item?.label == Self.submitLabel else { return }
            guard option.accessibilityActivate() else {
                throw NativeFailure.message("Rune refused the Cedar answer.")
            }
            enter(.questionPick)
        case .questionPick:
            if !selected {
                guard let option = element(surface, Self.optionKey),
                      let states = option.item?.states,
                      states.contains("checked") || states.contains("selected") else { return }
                selected = true
            }
            guard submitPresses == 0 else { return }
            guard let next = element(surface, Self.submitKey) else {
                throw NativeFailure.message("The question closed before its Submit control.")
            }
            guard next.item?.label == Self.submitLabel,
                  next.item?.states.contains("disabled") != true else { return }
            guard next.accessibilityActivate() else {
                throw NativeFailure.message("Rune refused the question Submit control.")
            }
            submitPresses = 1
            enter(.questionSubmit)
        case .questionSubmit:
            if !sawQuestionReply {
                // The answered form's dock leaves and the model's distinct
                // final reply arrives; both are real service events that
                // wake the app.
                guard element(surface, Self.optionKey) == nil,
                      element(surface, Self.submitKey) == nil,
                      seesReply(surface, QualificationEvidence.openCodeQuestionReply) else {
                    return
                }
                sawQuestionReply = true
            }
            guard try focusPrompt(surface, input) else { return }
            input.insertText(Self.stopPrompt)
            enter(.stopSend)
        case .stopSend:
            guard draftReady(input, Self.stopPrompt),
                  press(surface, "opencode-phone-send") else { return }
            enter(.stopWait)
        case .stopWait:
            // Stop can appear optimistically before the model has even
            // received this turn. Wait for its actual visible first chunk.
            guard let firstSend, seesReply(surface, Self.streamMarker),
                  press(surface, "opencode-phone-stop") else { return }
            let receipt: [String: Any] = [
                "schema": 1,
                "agent": agent,
                "prompt": prompt,
                "response": QualificationEvidence.openCodeMarker + prompt,
                "input_kind": "field",
                "field_label": Self.fieldLabel,
                "send": "opencode-phone-send",
                "first_send_unix_ms": firstSend.time,
                "stop": "opencode-phone-stop",
                "stop_prompt": Self.stopPrompt,
                "question_prompt": questionPrompt,
                "question_option": Self.optionKey,
                "question_label": Self.optionLabel,
                "question_selected": selected,
                "question_submit": Self.submitKey,
                "question_submit_label": Self.submitLabel,
                "question_submit_presses": submitPresses,
                "question_response": QualificationEvidence.openCodeQuestionReply,
                "frames": frames,
                "input": "UIKit insertText into the labelled OpenCode prompt",
            ]
            directReceipt = receipt
            enter(.launch)
        case .launch:
            guard let direct = directReceipt,
                  let launch = try launchJourney.observe(surface: surface) else { return }
            var receipt = direct
            receipt["launched_rows"] = launch.rows
            receipt["auto_opened_agent"] = launch.autoOpened
            receipt["resumed_pane"] = launch.resumedPane
            receipt["mixed_terminal_pane"] = launch.terminalPane
            receipt["launch_presses"] = launch.presses
            receipt["launch_status_seen"] = launch.statusSeen
            receipt["launch_frames"] = launch.frames
            receipt["launched_live"] = true
            receipt["launched_fresh"] = true
            receipt["resumed_agent"] = agent
            receipt["resumed_turn"] = QualificationEvidence.openCodeMarker + prompt
            receipt["resumed_turn_visible"] = launch.turnVisible
            receipt["resumed_turn_drawn"] = launch.turnDrawn
            receipt["mixed_terminal"] = true
            try write(receipt, "rune-opencode.json")
            enter(.done)
        case .done:
            break
        }
    }

    /// Record the stage for a timeout's diagnosis; never a success claim.
    private func enter(_ next: Step) {
        step = next
        record(next)
    }

    private func record(_ stage: Step) {
        let entered = Self.wallMilliseconds()
        stageEnteredUnixMs = entered
        var data: [String: Any] = ["schema": 1, "stage": stage.rawValue,
                                   "frames": frames, "stage_entered_unix_ms": entered]
        if let firstSend { data["first_send_unix_ms"] = firstSend.time }
        try? write(data, "rune-opencode-stage.json")
    }

    /// Capture a diagnostic transition once, not the potentially private
    /// text. A late delivery may still satisfy the original strict journey.
    private func recordFirstSendWarning(_ surface: RuneView) {
        guard !recordedFirstSendWarning, let firstSend,
              let label = element(surface, "opencode-compose-words")?.item?.label
        else { return }
        let warning: String
        if label.hasPrefix("Delivery unconfirmed") {
            warning = "unconfirmed"
        } else if label.hasPrefix("Not sent:") {
            warning = "refused"
        } else {
            return
        }
        recordedFirstSendWarning = true
        try? write(["schema": 1, "stage": Step.reply.rawValue, "frames": firstSend.frames,
                    "stage_entered_unix_ms": stageEnteredUnixMs,
                    "first_send_unix_ms": firstSend.time, "first_send_warning": warning,
                    "warning_unix_ms": Self.wallMilliseconds()], "rune-opencode-stage.json")
    }

    private static func wallMilliseconds() -> Int64 {
        Int64(Date().timeIntervalSince1970 * 1000)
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

    /// A projected action a reader can take now. The phone's sticky header is
    /// an unnamed group the reader flattens rather than a stop, so the real
    /// Open terminal button inside it is the visible proof the timeline is
    /// front and fully drawn.
    private func seesAction(_ surface: RuneView, _ key: String, _ label: String) -> Bool {
        _ = surface.reader.current()
        return surface.reader.reading.items.contains {
            $0.key == key && $0.role == "button" && $0.label == label && $0.whole
        }
    }
}
