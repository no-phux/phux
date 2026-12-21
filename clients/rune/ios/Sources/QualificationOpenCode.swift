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
        case questionSubmit, stopSend, stopWait, stopSettling, launch, done
    }
    private static let fieldLabel = "OpenCode prompt"
    private static let stopPrompt = "HOLD_STREAM_FOR_STOP-RUNE-IOS-20261210"
    private static let streamMarker = "SYNTHETIC-STUB-STREAMING-HOLD: waiting for Stop"
    private static let optionKey = "q-opt-0"
    private static let optionLabel = "Cedar"
    private static let submitKey = "q-next"
    private static let submitLabel = "Send"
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
    /// The authoritative token this actor's last successful type landed on.
    private var pendingDraftToken: UInt64?
    /// First-send warning evidence stays sticky: every later stage record,
    /// including the launch pass's, carries it instead of erasing it.
    private var diagnostics = OpenCodeStage()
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
        [unowned self] data, name in
        if name == "rune-opencode-stage.json" {
            try write(diagnostics.merged(into: data), name)
        } else {
            try write(data, name)
        }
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
            // The first prompt has no earlier words of this journey's, so a
            // populated field is someone else's draft and stops the journey.
            // Even this empty field is typed into only on the exact agent.
            try typeDraft(prompt, previous: nil, input: input) {
                onOriginalTimeline(surface)
            }
            enter(.send)
        case .send:
            guard seesReply(surface, "Live"), pendingDraftReady(surface, input, prompt),
                  press(surface, "opencode-phone-send") else { return }
            firstSend = (frames, Self.wallMilliseconds())
            enter(.reply)
        case .reply:
            if !sawReply {
                guard seesAction(surface, "opencode-open-terminal", "Back to terminal"),
                      seesReply(surface, QualificationEvidence.openCodeMarker + prompt),
                      onOriginalTimeline(surface) else {
                    recordFirstSendWarning(surface)
                    return
                }
                sawReply = true
            }
            // The composer may need a focus tap after a reply; the reply can
            // then scroll away, so the observation above is latched once.
            guard try focusPrompt(surface, input) else { return }
            // A delivery Rune could not confirm puts this prompt back in the
            // field. Only the exact words this journey sent, on the exact
            // original timeline, may be cleared for the question.
            try typeDraft(questionPrompt, previous: prompt, input: input) {
                sawReply && onOriginalTimeline(surface)
            }
            enter(.questionSend)
        case .questionSend:
            guard pendingDraftReady(surface, input, questionPrompt),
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
                throw NativeFailure.message("The question closed before its Send control.")
            }
            guard next.item?.label == Self.submitLabel,
                  next.item?.states.contains("disabled") != true else { return }
            guard next.accessibilityActivate() else {
                throw NativeFailure.message("Rune refused the question Send control.")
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
                      seesReply(surface, QualificationEvidence.openCodeQuestionReply),
                      onOriginalTimeline(surface) else {
                    return
                }
                sawQuestionReply = true
            }
            guard try focusPrompt(surface, input) else { return }
            try typeDraft(Self.stopPrompt, previous: questionPrompt, input: input) {
                sawQuestionReply && onOriginalTimeline(surface)
            }
            enter(.stopSend)
        case .stopSend:
            guard pendingDraftReady(surface, input, Self.stopPrompt),
                  press(surface, "opencode-phone-send") else { return }
            enter(.stopWait)
        case .stopWait:
            // Stop can appear optimistically before the model has even
            // received this turn. Wait for its actual visible first chunk.
            guard let firstSend, onOriginalTimeline(surface), seesReply(surface, Self.streamMarker),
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
            enter(.stopSettling)
        case .stopSettling:
            // A queued Stop is not an idle conversation. Stay on the original
            // live composer until the busy-only control is gone, even disabled.
            guard onOriginalTimeline(surface), seesReply(surface, "Live"),
                  element(surface, "opencode-phone-send") != nil,
                  element(surface, "opencode-phone-stop") == nil else { return }
            enter(.launch)
            fallthrough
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
        if let firstSend { diagnostics.sent(at: firstSend.time) }
        try? write(diagnostics.document(stage: stage.rawValue, frames: frames,
                                        entered: entered), "rune-opencode-stage.json")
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
        diagnostics.sent(at: firstSend.time)
        diagnostics.warn(warning, at: Self.wallMilliseconds())
        try? write(diagnostics.document(stage: Step.reply.rawValue, frames: firstSend.frames,
                                        entered: stageEnteredUnixMs), "rune-opencode-stage.json")
    }

    private static func wallMilliseconds() -> Int64 {
        Int64(Date().timeIntervalSince1970 * 1000)
    }

    private func focusPrompt(_ surface: RuneView, _ input: RuneInput) throws -> Bool {
        guard let field = element(surface, "prompt"),
              let role = field.item?.role,
              ["text-input", "multiline-text-input", "editable-combo-box"].contains(role)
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

    /// The visible timeline is exactly this journey's original agent.
    private func onOriginalTimeline(_ surface: RuneView) -> Bool {
        QualificationOpenCodeView.timelinePane(surface) == agent
    }

    /// Type the next prompt and remember the authoritative token it landed
    /// on, for this send's exact pending-draft check.
    private func typeDraft(_ draft: String, previous: String?, input: RuneInput,
                           ready: () -> Bool) throws {
        let owner = try OpenCodeDraft.type(draft, previous: previous,
                                           label: Self.fieldLabel, into: input, ready: ready)
        pendingDraftToken = owner.token
    }

    /// The exact draft this actor typed is still the pending prompt, in the
    /// same token, wanted, not composing, on the original timeline.
    private func pendingDraftReady(_ surface: RuneView, _ input: RuneInput,
                                   _ draft: String) -> Bool {
        guard let token = pendingDraftToken, let owner = input.draftOwner else { return false }
        return draftReady(input, draft) && owner.token == token && owner.wanted
            && !owner.composing && onOriginalTimeline(surface)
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
    /// Back to terminal button inside it is the visible proof the timeline is
    /// front and fully drawn.
    private func seesAction(_ surface: RuneView, _ key: String, _ label: String) -> Bool {
        _ = surface.reader.current()
        return surface.reader.reading.items.contains {
            $0.key == key && $0.role == "button" && $0.label == label && $0.whole
        }
    }
}

/// The guard reads and mutates the same authoritative field the keyboard
/// does, including marked text and dictation state.
extension RuneInput: OpenCodeDraft.Field {
    var draftOwner: OpenCodeDraft.Owner? {
        context.map {
            OpenCodeDraft.Owner(token: $0.token, kind: $0.kind, label: $0.label,
                                wanted: $0.wanted,
                                composing: markedTextRange != nil
                                    || textInputMode?.primaryLanguage == "dictation")
        }
    }
    var draftText: String? { context?.text }
    func draftSelectAll() { selectAll(nil) }
    func draftDeleteBackward() { deleteBackward() }
    func draftInsert(_ text: String) { insertText(text) }
}
