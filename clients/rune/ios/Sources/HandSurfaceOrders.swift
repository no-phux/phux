import UIKit

extension HandSurface {
    // MARK: What the orders bring

    /// The paperclip's place in the row of keys, from where the menu of photos and files opens.
    var attachFrom: CGRect {
        CGRect(x: safeAreaInsets.left + 8, y: bounds.height - max(keyboardRoom, safeAreaInsets.bottom) - 52, width: 44, height: 44)
    }

    func answer(_ n: UInt32, _ text: String?) {
        let bytes = Array((text ?? "").utf8)
        phux_native_answer(handle, n, text != nil, bytes, bytes.count)
        wake()
    }

    func answer(_ n: UInt32, picture path: String) {
        let bytes = Array(path.utf8)
        phux_native_picture(handle, n, bytes, bytes.count)
        wake()
    }

    func took(_ way: Int32, line: UInt32) {
        var handed = way
        #if targetEnvironment(simulator)
        HandSurface.mark("a connection just taken")
        tookWay = way
        tookCount += 1
        if relaysNew { handed = QualificationRelay.relayed(way) }
        #endif
        phux_native_way(handle, line, handed)
        wake()
    }

    func refused(_ why: String, line: UInt32) {
        let bytes = Array(why.utf8)
        phux_native_no_way(handle, line, bytes, bytes.count)
        wake()
    }
}
