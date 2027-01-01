import UIKit

/// Presses a held key of a hardware keyboard again. UIKit reports a press once and repeats only what it writes as
/// text itself, so a key that `PhoneInput` takes before that has no repeat of its own. The newest key wins, as on any keyboard.
@MainActor
final class KeyRepeat {
    // ponytail: UIKit does not tell an app the person's Key Repeat setting, so these stay as they are.
    static let delay: TimeInterval = 0.4
    static let interval: TimeInterval = 0.1

    private var held: UIKeyboardHIDUsage?
    private var timer: Timer?

    /// `again` says whether the key still had somewhere to go. The first no ends it.
    func start(_ key: UIKeyboardHIDUsage, after delay: TimeInterval = KeyRepeat.delay,
               every interval: TimeInterval = KeyRepeat.interval, again: @escaping @MainActor () -> Bool) {
        stop()
        held = key
        let timer = Timer(fire: Date(timeIntervalSinceNow: delay), interval: interval, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, self.held == key else { return }
                if !again() { self.stop() }
            }
        }
        self.timer = timer
        RunLoop.main.add(timer, forMode: .common)
    }

    /// A key came up. Without its modifier the held one would be another key.
    func ended(_ key: UIKeyboardHIDUsage) {
        let modifiers = UIKeyboardHIDUsage.keyboardLeftControl.rawValue...UIKeyboardHIDUsage.keyboardRightGUI.rawValue
        if key == held || modifiers.contains(key.rawValue) { stop() }
    }

    func stop() {
        timer?.invalidate()
        timer = nil
        held = nil
    }
}
