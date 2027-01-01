import ActivityKit
import UIKit
import WidgetKit

/// Keeps the Lock Screen card, the Dynamic Island and the widgets on what
/// the computers last said about their agents. Nothing updates them while the app is
/// suspended, so each says when it was taken and the card goes stale.
@MainActor
final class AgentCard {
    static let shared = AgentCard()
    /// A reconnect relists its agents one by one: show where it settles.
    private static let settle: TimeInterval = 1
    private nonisolated static let fresh: TimeInterval = 15 * 60
    private var latest = AgentPresenceStore.read()
    private var shown = AgentPresenceStore.read()
    private var refresh: DispatchWorkItem?
    private var opening: Task<Void, Never>?
    private var work: DispatchWorkItem?
    /// ActivityKit's calls are async; one at a time keeps them in order.
    private var queue: Task<Void, Never>?

    /// Coalesce turns without serializing the whole list on every frame.
    func follow(_ hand: HandSurface) {
        guard refresh == nil else { return }
        let item = DispatchWorkItem { [weak hand] in
            self.refresh = nil
            if let hand { self.read(hand) }
        }
        refresh = item
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5, execute: item)
    }

    @discardableResult
    func read(_ hand: HandSurface) -> Bool {
        guard let choices = hand.handChoices(), !choices.hosts.isEmpty else { return false }
        var presence = choices.presence
        presence.at = latest?.at ?? 0
        guard presence != latest else { return true }
        presence.at = Date.now.timeIntervalSince1970
        latest = presence
        work?.cancel()
        let work = DispatchWorkItem { [weak self] in self?.show() }
        self.work = work
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.settle, execute: work)
        return true
    }

    /// A cold launch can deliver the link before layout, and then before
    /// the list arrives. Only the latest tap may still move the window.
    func open(_ target: CardTarget, on hand: HandSurface) {
        opening?.cancel()
        opening = Task { [weak hand] in
            for _ in 0..<40 {
                if Task.isCancelled { return }
                if let hand, target.open(on: hand) { return }
                try? await Task.sleep(for: .milliseconds(200))
            }
            guard !Task.isCancelled, let hand else { return }
            hand.cardError("That pane or inbox is unavailable. Check the computer’s connection.")
        }
    }

    /// Leaving the foreground: the last moment an activity may start, and
    /// what it shows is true as of now when `connected`.
    func leave(connected: Bool) {
        refresh?.cancel(); refresh = nil
        work?.cancel(); work = nil
        if connected { latest?.at = Date.now.timeIntervalSince1970 }
        let background = UIApplication.shared.beginBackgroundTask()
        show()
        let shown = queue
        Task {
            await shown?.value
            UIApplication.shared.endBackgroundTask(background)
        }
    }

    /// Another computer: nothing shown is about it.
    func forget() {
        opening?.cancel()
        refresh?.cancel(); refresh = nil
        work?.cancel(); work = nil
        latest = nil
        show()
    }

    private func show() {
        guard latest != shown else { return }
        shown = latest
        AgentPresenceStore.write(latest)
        WidgetCenter.shared.reloadTimelines(ofKind: AgentPresenceStore.widgetKind)
        let next = latest
        let previous = queue
        queue = Task {
            await previous?.value
            await Self.present(next)
        }
    }

    private nonisolated static func present(_ presence: AgentPresence?) async {
        var running = Activity<AgentActivity>.activities.filter {
            $0.activityState == .active || $0.activityState == .stale
        }
        guard let presence, !presence.quiet else {
            for activity in running { await activity.end(nil, dismissalPolicy: .immediate) }
            return
        }
        let content = ActivityContent(state: presence, staleDate: presence.date.addingTimeInterval(fresh),
                                      relevanceScore: Double(presence.waiting))
        if let activity = running.popLast() {
            await activity.update(content)
            for extra in running { await extra.end(nil, dismissalPolicy: .immediate) }
            return
        }
        guard ActivityAuthorizationInfo().areActivitiesEnabled else { return }
        do {
            let activity = try Activity.request(attributes: AgentActivity(), content: content,
                                                pushType: LivePush.gateway == nil ? nil : .token)
            await LivePush.follow(activity)
        }
        catch { NSLog("The Lock Screen card did not start: %@", error.localizedDescription) }
    }
}

extension HandChoices {
    /// Keep prompts and question text off the Lock Screen.
    var presence: AgentPresence {
        let waiting = panes.filter { $0.state == "needs_you" }
        let working = panes.filter { $0.state == "working" }
        let headline = waiting.isEmpty ? "\(working.count) working"
            : waiting.count == 1 ? "1 needs you" : "\(waiting.count) need you"
        let rows = (waiting + working).prefix(3).map { p in
            var url = URLComponents()
            url.scheme = "phux"
            url.host = "pane"
            url.path = "/\(p.pane)"
            url.queryItems = [URLQueryItem(name: "computer", value: p.host), URLQueryItem(name: "key", value: p.key)]
            let link = p.key.isEmpty ? nil : url.string
            return AgentPresence.Row(title: p.agent.isEmpty ? "Terminal" : p.agent, detail: "\(p.session) · \(p.host)",
                                     state: p.state, link: link ?? "phux://inbox")
        }
        return AgentPresence(waiting: waiting.count, working: working.count, headline: headline,
                             host: hosts.joined(separator: ", "), rows: rows, at: 0)
    }
}

enum CardTarget {
    case inbox
    case pane(String, computer: String?, key: String?)

    init?(_ text: String) {
        if text == "phux://inbox" { self = .inbox; return }
        guard text.hasPrefix("phux://pane/"), let url = URLComponents(string: text),
              url.fragment == nil else { return nil }
        let address = String(url.path.dropFirst())
        let parts = address.split(separator: "/", omittingEmptySubsequences: false)
        guard (1...2).contains(parts.count), !parts.contains(""), let last = parts.last,
              last.first == "@", let number = UInt32(last.dropFirst()), last == "@\(number)" else { return nil }
        guard let query = url.queryItems else { self = .pane(address, computer: nil, key: nil); return }
        guard query.count == 2, let host = query.first(where: { $0.name == "computer" })?.value,
              let key = query.first(where: { $0.name == "key" })?.value, !host.isEmpty, !key.isEmpty else { return nil }
        self = .pane(address, computer: host, key: key)
    }

    @MainActor func open(on hand: HandSurface) -> Bool {
        switch self {
        case .inbox: return hand.performHandAction(HandAction(what: "inbox"))
        case let .pane(address, computer, key):
            guard let choices = hand.handChoices() else { return false }
            let matches = choices.panes.filter {
                $0.pane == address && (computer == nil || ($0.host == computer && $0.key == key))
            }
            guard matches.count == 1, let pane = matches.first else { return false }
            return hand.performHandAction(HandAction(what: "visit", host: pane.host, session: pane.session,
                                                     pane: pane.pane, key: pane.key))
        }
    }
}

extension HandSurface {
    func refreshAgentCard() { AgentCard.shared.follow(self) }
    func leaveAgentCard() { AgentCard.shared.leave(connected: AgentCard.shared.read(self)) }

    @discardableResult
    func openLink(_ url: String) -> Bool {
        guard let target = CardTarget(url) else {
            cardError("This version of Phux can’t open that link.")
            return false
        }
        AgentCard.shared.open(target, on: self)
        return true
    }

    fileprivate func cardError(_ message: String) {
        var top = window?.rootViewController
        while let presented = top?.presentedViewController { top = presented }
        let alert = UIAlertController(title: "Couldn’t open link", message: message, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "OK", style: .default))
        top?.present(alert, animated: true)
    }
}
