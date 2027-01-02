import UIKit

extension HandSurface {
    // MARK: What the orders bring

    /// From where the menu of photos and files opens: the paperclip's place in the row of keys, which is there with
    /// the keyboard. Without it the order came from the More menu, and the keyboard may come back over the foot of
    /// the screen while this menu is open, so it opens from the More button at the top.
    var attachFrom: CGRect {
        let side: CGFloat = 44
        guard keyboardRoom > safeAreaInsets.bottom else {
            return CGRect(x: bounds.width - safeAreaInsets.right - side - 8, y: safeAreaInsets.top, width: side, height: side)
        }
        return CGRect(x: safeAreaInsets.left + 8, y: bounds.height - keyboardRoom - 52, width: side, height: side)
    }

    /// What has a name on the screen now, in the window.
    var named: [ShowAgent.Place] {
        reader.elements.compactMap { one in
            guard let name = one.accessibilityLabel, !name.isEmpty else { return nil }
            return ShowAgent.Place(frame: convert(one.accessibilityFrameInContainerSpace, to: window), name: name)
        }
    }

    /// The sheet that writes down speech has the microphone.
    var dictates: Bool {
        var top = window?.rootViewController
        while let over = top?.presentedViewController { top = over }
        return top is DictationSheet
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
