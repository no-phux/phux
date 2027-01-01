import AVFAudio
import Speech
import UIKit

/// A sheet that listens and shows what it heard, editable, over the
/// terminal, with chips for where it goes (`TalkChips`); Send hands the
/// words to the selected computer. On-device
/// recognition where the phone has it, so the words stay on the phone.
@MainActor
final class DictationSheet: UIViewController {
    let target: TalkRequest
    let chips: TalkChips
    var send: ((TalkRequest, String) -> TalkResult?)?
    private let words = UITextView()
    private let status = UILabel()
    private let sendButton = UIButton(configuration: .prominentGlass())
    private let engine = AVAudioEngine()
    private var task: SFSpeechRecognitionTask?
    private var request: SFSpeechAudioBufferRecognitionRequest?
    /// The user has edited by hand: the recognizer no longer writes.
    private var edited = false
    /// Listening has begun, or been refused; it never begins twice.
    private var began = false
    /// Sent, cancelled or replaced: a permission answered late starts nothing.
    private var closed = false
    private var tapped = false
    private let back: ReturnedWords?

    /// With `back` it shows words that could not be sent, and does not listen.
    init(target: TalkRequest, chips: TalkChips, back: ReturnedWords? = nil) {
        self.target = target
        self.chips = chips
        self.back = back
        began = back != nil
        edited = back != nil
        super.init(nibName: nil, bundle: nil)
        modalPresentationStyle = .pageSheet
        if let sheet = sheetPresentationController {
            sheet.detents = [.medium(), .large()]
            sheet.prefersGrabberVisible = true
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

    override func viewDidLoad() {
        super.viewDidLoad()
        let title = UILabel()
        title.text = "Talk to Phux"
        title.font = .preferredFont(forTextStyle: .headline)
        title.adjustsFontForContentSizeCategory = true
        status.font = .preferredFont(forTextStyle: .subheadline)
        status.adjustsFontForContentSizeCategory = true
        status.textColor = .secondaryLabel
        status.numberOfLines = 0
        status.text = "Listening…"
        words.font = .preferredFont(forTextStyle: .title3)
        words.adjustsFontForContentSizeCategory = true
        words.backgroundColor = .clear
        words.accessibilityLabel = "What you said"
        words.delegate = self

        var cancel = UIButton.Configuration.glass()
        cancel.image = UIImage(systemName: "xmark")
        let cancelButton = UIButton(configuration: cancel, primaryAction: UIAction { [weak self] _ in
            self?.finish(sending: false)
        })
        cancelButton.accessibilityLabel = "Cancel"
        sendButton.configuration?.title = "Send"
        sendButton.configuration?.image = UIImage(systemName: "arrow.up")
        sendButton.configuration?.imagePlacement = .trailing
        sendButton.configuration?.imagePadding = 6
        sendButton.addAction(UIAction { [weak self] _ in self?.finish(sending: true) }, for: .primaryActionTriggered)
        sendButton.isEnabled = back != nil
        if let back {
            words.text = back.x.words
            status.text = "Not sent. \(back.why)"
        }

        let header = UIStackView(arrangedSubviews: [cancelButton, title, sendButton])
        header.alignment = .center
        header.spacing = 12
        title.textAlignment = .center
        // Only the title takes the room that is left.
        title.setContentHuggingPriority(.init(1), for: .horizontal)
        let column = UIStackView(arrangedSubviews: [header, chips, status, words])
        column.axis = .vertical
        column.spacing = 12
        column.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(column)
        let margins = view.layoutMarginsGuide
        NSLayoutConstraint.activate([
            column.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor, constant: 20),
            column.leadingAnchor.constraint(equalTo: margins.leadingAnchor),
            column.trailingAnchor.constraint(equalTo: margins.trailingAnchor),
            column.bottomAnchor.constraint(equalTo: view.keyboardLayoutGuide.topAnchor, constant: -12),
        ])
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        Task { await listen() }
    }

    // Gone, not a swipe that bounced back: that keeps listening.
    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        closed = true
        stop()
    }

    /// Another press of the Action Button while listening: send.
    func pressedAgain() { finish(sending: true) }

    private func listen() async {
        // Once per sheet: a swipe that bounces back appears it again.
        guard !began else { return }
        began = true
        let speech = await Self.speechAuthorization()
        guard !closed else { return }
        guard speech == .authorized else {
            return refuse("Speech recognition is off for Phux. Turn it on in Settings, or type here.")
        }
        let microphone = await AVAudioApplication.requestRecordPermission()
        guard !closed else { return }
        guard microphone else {
            return refuse("The microphone is off for Phux. Turn it on in Settings, or type here.")
        }
        guard let recognizer = SFSpeechRecognizer(), recognizer.isAvailable else {
            return refuse("Dictation isn't available right now. Type here instead.")
        }
        do {
            try start(recognizer)
        } catch {
            stop()
            refuse("Couldn't listen: \(error.localizedDescription)")
        }
    }

    /// Built outside the main actor: Speech answers on its own queue.
    nonisolated private static func speechAuthorization() async -> SFSpeechRecognizerAuthorizationStatus {
        await withCheckedContinuation { done in
            SFSpeechRecognizer.requestAuthorization { done.resume(returning: $0) }
        }
    }

    private func start(_ recognizer: SFSpeechRecognizer) throws {
        let request = SFSpeechAudioBufferRecognitionRequest()
        request.shouldReportPartialResults = true
        request.addsPunctuation = true
        request.requiresOnDeviceRecognition = recognizer.supportsOnDeviceRecognition
        // Set first, so a failure below is still undone by stop().
        self.request = request
        let audio = AVAudioSession.sharedInstance()
        try audio.setCategory(.record, mode: .measurement, options: .duckOthers)
        try audio.setActive(true, options: .notifyOthersOnDeactivation)
        let input = engine.inputNode
        input.installTap(onBus: 0, bufferSize: 1024, format: input.outputFormat(forBus: 0),
                         block: Self.feed(request))
        tapped = true
        engine.prepare()
        try engine.start()
        task = recognizer.recognitionTask(with: request, resultHandler: Self.heard(self))
    }

    /// Built outside the main actor: the tap runs on the audio thread.
    nonisolated private static func feed(_ request: SFSpeechAudioBufferRecognitionRequest) -> AVAudioNodeTapBlock {
        { buffer, _ in request.append(buffer) }
    }

    /// Built outside the main actor: results arrive on the recognizer's queue.
    nonisolated private static func heard(_ sheet: DictationSheet)
        -> @Sendable (SFSpeechRecognitionResult?, (any Error)?) -> Void {
        { [weak sheet] result, error in
            let text = result?.bestTranscription.formattedString
            let final = result?.isFinal ?? false
            let failed = error != nil
            DispatchQueue.main.async { sheet?.show(text, final: final, failed: failed) }
        }
    }

    private func show(_ text: String?, final: Bool, failed: Bool) {
        guard !closed, !edited else { return }
        if let text {
            words.text = text
            sendButton.isEnabled = !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        }
        if final || failed {
            stop()
            status.text = words.text.isEmpty ? "Didn't catch that. Type here instead." : "Done listening."
        }
    }

    private func refuse(_ message: String) {
        status.text = message
        words.becomeFirstResponder()
    }

    private func stop() {
        guard request != nil else { return }
        engine.stop()
        if tapped { engine.inputNode.removeTap(onBus: 0); tapped = false }
        request?.endAudio()
        request = nil
        task?.finish()
        task = nil
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }

    /// Put away unsent, as Cancel does: another session's sheet replaces it.
    func cancel(then next: @escaping () -> Void) {
        closed = true
        stop()
        dismiss(animated: false, completion: next)
    }

    private func finish(sending: Bool) {
        guard !closed else { return }
        edited = true
        stop()
        let text = words.text.trimmingCharacters(in: .whitespacesAndNewlines)
        if sending {
            guard !text.isEmpty else { return refuse("Type what you want to send.") }
            switch send?(chips.request, text) {
            case .sent: break
            case .refused(let why): return refuse(why)
            case nil: return refuse("Connect to a computer before sending.")
            }
        }
        closed = true
        dismiss(animated: true)
    }
}

extension DictationSheet: UITextViewDelegate {
    func textViewDidBeginEditing(_ textView: UITextView) {
        // A hand edit wins over the recognizer from here on.
        let listening = request != nil
        edited = true
        stop()
        if listening { status.text = "Editing." }
    }

    func textViewDidChange(_ textView: UITextView) {
        sendButton.isEnabled = !textView.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }
}
