import QuartzCore
import UIKit

extension HandSurface {
    // MARK: What Blood is told

    func send(_ kind: UInt32, mods: UInt32 = 0, a: Int32 = 0, b: Int32 = 0) {
        phux_native_event(handle, kind, mods, a, b, UInt64(CACurrentMediaTime() * 1e9))
    }

    func point(_ kind: UInt32, _ at: CGPoint, mods: UInt32 = 0) {
        send(kind, mods: mods, a: Int32((at.x * 16).rounded()), b: Int32((at.y * 16).rounded()))
    }

    func run(_ command: String) {
        let bytes = Array(command.utf8)
        phux_native_run(handle, bytes, bytes.count)
        wake()
    }

    func act(_ action: UInt32, on node: UInt64) -> Bool {
        guard active, handle != 0 else { return false }
        send(UI_EV_A11Y_ACTION, mods: action, a: Int32(truncatingIfNeeded: node), b: Int32(truncatingIfNeeded: node >> 32))
        wake()
        return true
    }
}
