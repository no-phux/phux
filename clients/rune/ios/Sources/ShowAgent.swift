import Observation
import SwiftUI
import UIKit

/// Shows the agent something on this phone: the person goes on using Phux while it keeps pictures of the screen, what
/// they say and what they draw, and hands that over as files. A lab, which Blood asks for with the order `show-agent`.
@MainActor
@Observable
final class ShowAgent {
    static let shared = ShowAgent()

    enum Stage: Equatable { case idle, recording, discarded, sending, sent, failed }

    enum Outcome: Sendable {
        /// The overview, the notes, and then the pictures.
        case files([String])
        /// The person let it go.
        case nothing
        case fault(String)
    }

    /// Something on the screen with a name, in the window.
    struct Place: Sendable {
        let frame: CGRect
        let name: String
    }

    struct Job {
        weak var surface: UIView?
        /// What VoiceOver would read of the screen now.
        let places: @MainActor () -> [Place]
        /// Something else in the app listens to the microphone.
        let listens: @MainActor () -> Bool
        let haptic: @MainActor (String) -> Void
        let waits: @MainActor (String) -> Void
        let done: @MainActor (Outcome) -> Void
    }

    /// One showing, from its start until its files are there.
    @MainActor
    private final class Take {
        let job: Job
        let film: ShowAgentFilm
        let voice: ShowAgentVoice
        let folder: URL
        let began = ProcessInfo.processInfo.systemUptime
        var fingers: ShowAgentTouches?
        var touches: [ShownTouch] = []
        /// A finger lifted then, and what it did may still move.
        var settling: TimeInterval? = 0
        var looked: TimeInterval = 0
        /// What is drawn on.
        var sheet: (picture: UIImage, at: TimeInterval, places: [Place])?
        var time: TimeInterval { ProcessInfo.processInfo.systemUptime - began }

        init(job: Job, film: ShowAgentFilm, folder: URL) {
            (self.job, self.film, self.folder) = (job, film, folder)
            voice = ShowAgentVoice(folder: folder)
        }
    }

    private(set) var stage = Stage.idle
    private(set) var startedAt = Date()
    private(set) var isDrawing = false
    /// A few words beside the strip.
    private(set) var notice: String?

    @ObservationIgnored private(set) var window: ShowAgentWindow?
    @ObservationIgnored private var take: Take?
    @ObservationIgnored private var beats: Task<Void, Never>?
    /// What comes by itself: the end of Undo, or of the strip.
    @ObservationIgnored private var later: Task<Void, Never>?
    @ObservationIgnored private var unsay: Task<Void, Never>?

    /// So long may one showing take.
    private static let longest: TimeInterval = 600
    private static let folderName = "show-agent-"

    // MARK: Going in

    func begin(_ job: Job) {
        switch stage {
        case .recording, .sending: return job.done(.nothing)
        case .discarded: drop()
        case .idle, .sent, .failed: break
        }
        later?.cancel()
        window?.isHidden = true
        window = nil
        guard let surface = job.surface, let app = surface.window, let scene = app.windowScene, let folder = Self.folder() else {
            stage = .idle
            return job.done(.fault("The phone could not start to show its screen. Try again."))
        }
        let take = Take(job: job, film: ShowAgentFilm(scene: scene, surface: surface, folder: folder), folder: folder)
        let fingers = ShowAgentTouches(named: { Self.name(at: $0, in: job.places()) }, seen: { [weak take] down, up, from, to, on in
            guard let take else { return }
            take.touches.append(ShownTouch(at: max(0, down - take.began), from: from, to: to, on: on))
            take.settling = up - take.began
        })
        app.addGestureRecognizer(fingers)
        take.fingers = fingers
        self.take = take
        (startedAt, isDrawing, notice, stage) = (Date(), false, nil, .recording)
        window = ShowAgentWindow(over: app, in: scene, agent: self)
        job.haptic("medium")
        UIAccessibility.post(notification: .announcement, argument: "Showing the agent. Use Phux as you like, and talk.")
        beats = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(200))
                self?.beat()
            }
        }
        Task { [weak self] in
            if await !take.voice.allowed(), self?.take === take { self?.say("No microphone · pictures only") }
        }
    }

    /// A folder for what is kept meanwhile. Only one showing runs, so others there are of an app that was ended.
    private static func folder() -> URL? {
        let files = FileManager.default
        let all = files.temporaryDirectory
        for old in (try? files.contentsOfDirectory(at: all, includingPropertiesForKeys: nil)) ?? []
        where old.lastPathComponent.hasPrefix(folderName) { try? files.removeItem(at: old) }
        let folder = all.appending(path: folderName + UUID().uuidString)
        return (try? files.createDirectory(at: folder, withIntermediateDirectories: false)) == nil ? nil : folder
    }

    // MARK: Being in it

    private func beat() {
        guard let take, stage == .recording || stage == .discarded else { return }
        // The app closed what was shown.
        guard take.job.surface?.window != nil else { return drop() }
        guard UIApplication.shared.applicationState == .active else { return }
        let now = take.time
        if now > Self.longest, stage == .recording { return send() }
        if now > Self.longest - 30, notice == nil { say("Sends in 30 seconds", seconds: 30) }
        if !take.job.listens() { take.voice.keepListening(at: now) }
        guard !isDrawing, take.fingers?.down == 0 else { return }
        if let lifted = take.settling {
            // What a touch started has come to rest by then.
            if now - lifted > 0.45 { look(take, .touch) }
        } else if now - take.looked > 2 { look(take, .change) }
    }

    private func look(_ take: Take, _ why: ShownMoment.Why) {
        (take.settling, take.looked) = (nil, take.time)
        take.film.look(at: take.time, why: take.film.moments.isEmpty ? .start : why)
    }

    private func say(_ words: String, seconds: Double = 4) {
        notice = words
        UIAccessibility.post(notification: .announcement, argument: words)
        unsay?.cancel()
        unsay = Task { [weak self] in
            try? await Task.sleep(for: .seconds(seconds))
            if !Task.isCancelled { self?.notice = nil }
        }
    }

    func toggleDrawing() {
        guard stage == .recording, let take else { return }
        if isDrawing {
            endDrawing(take)
            take.job.haptic("soft")
            return UIAccessibility.post(notification: .announcement, argument: "Kept. Phux takes touches again.")
        }
        guard let picture = take.film.shoot() else { return say("This can't be drawn on") }
        take.sheet = (picture, take.time, take.job.places())
        isDrawing = true
        window?.freeze(picture)
        take.job.haptic("light")
        UIAccessibility.post(notification: .announcement, argument: "Draw on the screen with a finger.")
    }

    /// Keeps what was drawn, and gives the app back.
    private func endDrawing(_ take: Take) {
        guard isDrawing else { return }
        isDrawing = false
        if let sheet = take.sheet, let strokes = window?.ink.strokes, !strokes.isEmpty {
            take.film.keep(sheet.picture, at: sheet.at, why: .ink, strokes: strokes, around: Self.names(around: strokes, in: sheet.places))
        }
        take.sheet = nil
        take.settling = take.time
        window?.thaw(animated: true)
    }

    /// The phone was folded, opened or turned.
    func screenResized() {
        guard let take else { return }
        endDrawing(take)
        take.settling = take.time
    }

    /// The smallest thing there that has a name.
    private static func name(at place: CGRect, in all: [Place]) -> String? {
        let there = all.filter { $0.frame.contains(place.origin) }
        return there.min { $0.frame.width * $0.frame.height < $1.frame.width * $1.frame.height }?.name
    }

    private static func names(around strokes: [[InkSample]], in all: [Place]) -> [String] {
        guard let box = ShowAgentReport.box(strokes) else { return [] }
        let there = all.filter { $0.frame.intersects(box) }
        return there.sorted { $0.frame.width * $0.frame.height < $1.frame.width * $1.frame.height }.prefix(6).map(\.name)
    }

    // MARK: Getting out

    func send() {
        guard stage == .recording, let take else { return }
        endDrawing(take)
        // The last thing that they saw.
        if take.time - take.looked > 0.45 { look(take, .change) }
        stage = .sending
        take.job.haptic("light")
        close(take)
        take.job.waits("Getting what you showed ready.")
        let length = take.time
        // The person may be away from the phone at once.
        let app = UIApplication.shared
        let away = app.beginBackgroundTask(withName: "show-agent")
        Task {
            let outcome = await self.files(of: take, length: length)
            try? FileManager.default.removeItem(at: take.folder)
            self.finish(take, outcome)
            app.endBackgroundTask(away)
        }
    }

    private func files(of take: Take, length: TimeInterval) async -> Outcome {
        let moments = await take.film.finish()
        let words = await take.voice.words()
        let report = ShowAgentReport(moments: moments, words: words, touches: take.touches, silence: take.voice.trouble,
                                     length: length, phone: Self.phone(take.job.surface))
        let files = await Task.detached(priority: .userInitiated) { report.write() }.value
        return files.map(Outcome.files) ?? .fault("The phone could not keep the pictures of its screen, so nothing was sent.")
    }

    private func finish(_ take: Take, _ outcome: Outcome) {
        var sent = false
        if case .files = outcome { sent = true }
        stage = sent ? .sent : .failed
        take.job.haptic(sent ? "success" : "error")
        UIAccessibility.post(notification: .announcement, argument: sent ? "Sent" : "Couldn't send")
        self.take = nil
        take.job.done(outcome)
        later = Task { [weak self] in
            try? await Task.sleep(for: .seconds(sent ? 1.4 : 3))
            if !Task.isCancelled { self?.leave() }
        }
    }

    /// Lets go of it, which can be taken back for a while. Until then it goes on.
    func discard() {
        guard stage == .recording, let take else { return }
        endDrawing(take)
        stage = .discarded
        take.job.haptic("warning")
        UIAccessibility.post(notification: .announcement, argument: "Discarded. Undo is beside it.")
        later = Task { [weak self] in
            try? await Task.sleep(for: .seconds(UIAccessibility.isVoiceOverRunning ? 15 : 4))
            if !Task.isCancelled { self?.drop() }
        }
    }

    func undoDiscard() {
        guard stage == .discarded, let take else { return }
        later?.cancel()
        stage = .recording
        take.job.haptic("light")
    }

    private func drop() {
        guard let take else { return }
        later?.cancel()
        close(take)
        take.voice.forget()
        try? FileManager.default.removeItem(at: take.folder)
        self.take = nil
        leave()
        take.job.done(.nothing)
    }

    private func close(_ take: Take) {
        beats?.cancel()
        unsay?.cancel()
        (notice, isDrawing) = (nil, false)
        if let fingers = take.fingers { fingers.view?.removeGestureRecognizer(fingers) }
        take.voice.stop()
    }

    /// The strip slides away, and its window goes with it.
    private func leave() {
        stage = .idle
        let window = window
        later = Task { [weak self] in
            try? await Task.sleep(for: StripMotion.overlayLinger)
            guard !Task.isCancelled else { return }
            window?.isHidden = true
            self?.window = nil
        }
    }

    /// What the agent should know of the phone.
    private static func phone(_ surface: UIView?) -> [String] {
        var system = utsname()
        uname(&system)
        let model = withUnsafeBytes(of: &system.machine) { String(decoding: $0.prefix { $0 != 0 }, as: UTF8.self) }
        let info = Bundle.main.infoDictionary
        let version = info?["CFBundleShortVersionString"] as? String ?? "?"
        let build = info?["CFBundleVersion"] as? String ?? "?"
        var all = ["\(model), iOS \(UIDevice.current.systemVersion), Phux \(version) (\(build))"]
        guard let surface, let window = surface.window else { return all }
        let (size, safe, traits) = (window.bounds.size, window.safeAreaInsets, window.traitCollection)
        all.append("Screen \(Int(size.width)) × \(Int(size.height)) points at \(Int(traits.displayScale))x, "
            + "\(traits.horizontalSizeClass == .regular ? "regular" : "compact") width, "
            + "safe area top \(Int(safe.top)), left \(Int(safe.left)), bottom \(Int(safe.bottom)), right \(Int(safe.right))")
        all.append("\(traits.userInterfaceStyle == .dark ? "Dark" : "Light") look, text size \(traits.preferredContentSizeCategory.rawValue.replacing("UICTContentSizeCategory", with: ""))"
            + (UIAccessibility.isReduceMotionEnabled ? ", Reduce Motion on" : ""))
        return all
    }
}
