import UIKit

/// Time in the background for the last word of a surface that the person leaves.
@MainActor
final class HandLeaving {
    private var time = UIBackgroundTaskIdentifier.invalid
    private var sending: Task<Void, Never>?

    /// The network sends what `say` says after this call. Without time of its own the app can be stopped before that.
    func leave(_ say: () -> Void) {
        end()
        time = UIApplication.shared.beginBackgroundTask { self.end() }
        say()
        sending = Task {
            try? await Task.sleep(for: .seconds(1))
            if !Task.isCancelled { end() }
        }
    }

    func end() {
        sending?.cancel(); sending = nil
        guard time != .invalid else { return }
        UIApplication.shared.endBackgroundTask(time)
        time = .invalid
    }
}
