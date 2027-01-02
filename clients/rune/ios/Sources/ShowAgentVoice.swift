import AVFAudio
import Speech

/// Something that was said, and when.
struct ShownWords: Sendable {
    let at: TimeInterval
    let text: String
}

/// Listens while the person shows something, and writes it down afterwards on the phone itself. A call or another
/// sheet that takes the microphone leaves a gap, and not the end: every stretch has its own file and start.
@MainActor
final class ShowAgentVoice {
    private var engine: AVAudioEngine?
    private var parts: [(at: TimeInterval, file: AVAudioFile, url: URL)] = []
    private let folder: URL
    private var mayListen = false
    private var closed = false
    /// Why there are no words, for the person and the agent.
    private(set) var trouble: String?
    /// The phone has the language that it writes down, or why it has not. Nil while it fetches that.
    private var model: Result<Void, any Error>?
    private var fetching: Task<Void, Never>?
    private var tried: TimeInterval = -.infinity

    init(folder: URL) { self.folder = folder }

    /// Asks for the microphone and speech recognition when nobody did before.
    func allowed() async -> Bool {
        guard await AVAudioApplication.requestRecordPermission() else {
            trouble = "The microphone is off for Phux in Settings."
            return false
        }
        guard await Self.speechAuthorization() == .authorized else {
            trouble = "Speech recognition is off for Phux in Settings."
            return false
        }
        guard !closed else { return false }
        mayListen = true
        // The phone may have to fetch its language first. That can go on while the person talks.
        fetching = Task { [weak self] in
            do {
                try await Self.fetchModel()
                self?.model = .success(())
            } catch { self?.model = .failure(error) }
        }
        return true
    }

    /// Built outside the main actor: Speech answers on its own queue.
    nonisolated private static func speechAuthorization() async -> SFSpeechRecognizerAuthorizationStatus {
        await withCheckedContinuation { done in
            SFSpeechRecognizer.requestAuthorization { done.resume(returning: $0) }
        }
    }

    /// Listens if it may and does not. `time` is now, since the showing began.
    func keepListening(at time: TimeInterval) {
        guard mayListen, !closed, engine?.isRunning != true, time - tried > 1 else { return }
        tried = time
        rest()
        do { try listen(at: time) } catch {
            rest()
            if parts.isEmpty { trouble = "The microphone could not be used." }
        }
    }

    private func listen(at time: TimeInterval) throws {
        let audio = AVAudioSession.sharedInstance()
        try audio.setCategory(.playAndRecord, mode: .default, options: [.mixWithOthers, .defaultToSpeaker, .allowBluetoothA2DP])
        // Without this the phone does not tap back while it listens.
        try audio.setAllowHapticsAndSystemSoundsDuringRecording(true)
        try audio.setActive(true)
        let engine = AVAudioEngine()
        let format = engine.inputNode.outputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0 else { throw CocoaError(.featureUnsupported) }
        let url = folder.appending(path: "voice-\(parts.count).caf")
        let file = try AVAudioFile(forWriting: url, settings: format.settings)
        engine.inputNode.installTap(onBus: 0, bufferSize: 4096, format: format, block: Self.write(to: file))
        self.engine = engine
        engine.prepare()
        try engine.start()
        parts.append((time, file, url))
        trouble = nil
    }

    /// Built outside the main actor: the tap runs on the audio thread.
    nonisolated private static func write(to file: AVAudioFile) -> AVAudioNodeTapBlock {
        { buffer, _ in try? file.write(from: buffer) }
    }

    private func rest() {
        guard let engine else { return }
        engine.inputNode.removeTap(onBus: 0)
        engine.stop()
        self.engine = nil
    }

    func stop() {
        guard !closed else { return }
        closed = true
        let listened = engine != nil
        rest()
        parts.forEach { $0.file.close() }
        if listened { try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation) }
    }

    func forget() {
        stop()
        fetching?.cancel()
    }

    /// What was said, after `stop`. Never fails: why there is nothing is in `trouble`.
    func words() async -> [ShownWords] {
        guard !parts.isEmpty else { return [] }
        defer { fetching?.cancel() }
        do {
            try await fetched()
            var all: [ShownWords] = []
            for part in parts { all += try await Self.read(part.url, from: part.at) }
            if all.isEmpty { trouble = "Nothing was said." }
            return all
        } catch {
            trouble = (error as? NativeFailure)?.errorDescription ?? "The phone could not turn what was said into words."
            return []
        }
    }

    /// Waits for the language, and not for ever: a slow connection must not keep the pictures.
    private func fetched() async throws {
        for _ in 0..<300 {
            if let model { return try model.get() }
            try await Task.sleep(for: .milliseconds(200))
        }
        throw NativeFailure.message("The phone was still fetching what it needs to write down speech.")
    }

    nonisolated private static func transcriber() async throws -> SpeechTranscriber {
        guard SpeechTranscriber.isAvailable else {
            throw NativeFailure.message("This phone cannot turn speech into words by itself.")
        }
        guard let locale = await SpeechTranscriber.supportedLocale(equivalentTo: .current) else {
            throw NativeFailure.message("This phone does not write down its language by itself.")
        }
        return SpeechTranscriber(locale: locale, transcriptionOptions: [], reportingOptions: [], attributeOptions: [])
    }

    nonisolated private static func fetchModel() async throws {
        let transcriber = try await transcriber()
        try await AssetInventory.assetInstallationRequest(supporting: [transcriber])?.downloadAndInstall()
    }

    nonisolated private static func read(_ url: URL, from start: TimeInterval) async throws -> [ShownWords] {
        let file = try AVAudioFile(forReading: url)
        guard file.length > 0 else { return [] }
        let transcriber = try await transcriber()
        let analyzer = SpeechAnalyzer(modules: [transcriber])
        let heard = Task {
            var all: [ShownWords] = []
            for try await result in transcriber.results where result.isFinal {
                let text = String(result.text.characters).trimmingCharacters(in: .whitespacesAndNewlines)
                if !text.isEmpty { all.append(ShownWords(at: start + result.range.start.seconds, text: text)) }
            }
            return all
        }
        do {
            if let end = try await analyzer.analyzeSequence(from: file) {
                try await analyzer.finalizeAndFinish(through: end)
            } else {
                await analyzer.cancelAndFinishNow()
            }
        } catch {
            heard.cancel()
            throw error
        }
        return try await heard.value
    }
}
