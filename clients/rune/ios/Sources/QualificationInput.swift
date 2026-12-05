import UIKit

extension QualificationProbe {
    /// Open keyboard input by using the same canvas touch path as a thumb tap.
    static func tapCanvas(_ surface: RuneView, bridge: NativeBridge) {
        let point = CGPoint(x: surface.bounds.midX, y: surface.bounds.midY)
        let now = ProcessInfo.processInfo.systemUptime
        bridge.touch(UInt64.max, phase: 0, point: point, seconds: now)
        bridge.touch(UInt64.max, phase: 2, point: point, seconds: now + 0.01)
        surface.wake()
    }

    static func markerCommand(_ marker: String) -> String {
        let octal = "[[\(marker)]]\n".utf8.map { String(format: "\\%03o", Int($0)) }.joined()
        return "printf '\(octal)'"
    }

    func typeCommand(_ command: String, input: RuneInput, bridge: NativeBridge) {
        // Same attempt clock as the InputKey send, written before it.
        bridge.traceInputReady()
        // The same UIKit override used by the system keyboard; not an
        // OS-generated keystroke/IME qualification claim.
        input.insertText(command)
        input.insertText("\n")
    }
}
