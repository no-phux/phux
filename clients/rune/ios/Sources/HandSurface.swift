import QuartzCore
import UIKit

/// phux itself on a phone: the desktop app's own state and drawing in Blood
/// (blood/phone), which this view gives touches, keys, sizes and time. It is
/// drawn under the bars and the keyboard, and Blood lays out beside them.
@MainActor
final class HandSurface: UIView {
    override class var layerClass: AnyClass { CAMetalLayer.self }

    private(set) var handle: UInt64 = 0
    /// Blood's `UiMetal`.
    private(set) var renderer: OpaquePointer?
    private(set) var laysOut = false
    /// The last frame found no drawable, so it is drawn once more.
    var owesFrame = false
    private(set) lazy var haptics = Haptics(view: self)
    private(set) lazy var reader = HandReader(self)
    var failed: ((String) -> Void)?
    /// The person wants to pair or change a computer.
    var computersRequested: (() -> Void)?
    var olderComputer: String?
    /// The person went to a computer with a phux before 2.0, by its name in the list.
    var olderServer: ((String) -> Void)?
    /// An agent could not be started, and here is what was said.
    var wordsReturned: ((ReturnedWords) -> Void)?
    /// The app is drawn on a dark ground now, or on a light one.
    var groundChanged: ((Bool) -> Void)?

    private let onList: Bool
    private let edge = KeyboardEdge()
    private(set) lazy var keyboard = HandKeyboard(self)
    /// The bottom inset the pane lays out with: the keyboard's room while it is up.
    var keyboardRoom: CGFloat { layout?.insets.bottom ?? 0 }
    private lazy var clock = HandClock(self)
    private var active = UIApplication.shared.applicationState == .active
    private var turning = false
    private var asks: UInt32 = 0
    private var finger: UITouch?
    private(set) var touches = HandTouches()
    private(set) var beganInPane = false
    private var holding: DispatchWorkItem?
    /// Whether this hold has already waited its deferral for queued touches.
    private var deferredHold = false
    /// The simulator check turns this off to show the bug the deferral is for. Always on in use.
    var holdDefers = true
    private var coast: HandCoast?
    private let leaving = HandLeaving()
    /// What a scroll in whole sixteenths of a point left out.
    private var rest = CGVector.zero
    var link: CADisplayLink?
    #if targetEnvironment(simulator)
    /// The socket of the connection the phone took last. The check cuts it, and Blood closes it itself.
    var tookWay: Int32 = -1
    /// How many connections the phone has taken, so the check can tell a new one from the first.
    var tookCount = 0
    /// The check's hook for one turn: it runs at the end of `turn()` and clears itself when it is done.
    var onTurnEnd: (() -> Void)?
    /// Set by the check: the next connection the phone takes goes through the slow relay.
    var relayNext = false
    #endif
    private struct Layout: Equatable {
        let size: CGSize
        let scale: CGFloat
        let insets: UIEdgeInsets
        let typing: Bool
    }
    private var layout: Layout?
    private lazy var orders = HandOrders(surface: self)

    /// `onList`: with the list, and not with what was open last.
    init(onList: Bool = false) {
        self.onList = onList
        super.init(frame: .zero)
        backgroundColor = UIColor(named: "LaunchGround") ?? .black
        layer.contentsGravity = .topLeft
        edge.install(in: self)
        addSubview(keyboard.input)
        addGestureRecognizer(HandWheel { [weak self] in self?.wheel($0, by: $1, at: $2) })
        addGestureRecognizer(UIHoverGestureRecognizer(target: self, action: #selector(hovered)))
        registerForTraitChanges([UITraitUserInterfaceStyle.self, UITraitPreferredContentSizeCategory.self]) { (view: HandSurface, _: UITraitCollection) in view.look() }
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(look), name: UIAccessibility.reduceMotionStatusDidChangeNotification, object: nil)
        center.addObserver(self, selector: #selector(rests), name: UIApplication.willResignActiveNotification, object: nil)
        center.addObserver(self, selector: #selector(leaves), name: UIApplication.didEnterBackgroundNotification, object: nil)
        center.addObserver(self, selector: #selector(resumes), name: UIApplication.didBecomeActiveNotification, object: nil)
    }
    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
    isolated deinit { close() }

    func close() {
        clock.stop()
        link?.invalidate(); link = nil
        holding?.cancel()
        keyboard.input.retire()
        if handle != 0 { phux_native_close(handle); HandHosts.remove(handle); handle = 0 }
        if let renderer { ui_metal_destroy(renderer) }
        renderer = nil
    }

    // MARK: Size and look

    override func didMoveToWindow() {
        super.didMoveToWindow()
        link?.invalidate(); link = nil
        guard window != nil else { return }
        let link = CADisplayLink(target: HandTick(self), selector: #selector(HandTick.tick))
        link.preferredFrameRateRange = CAFrameRateRange(minimum: 30, maximum: 120, preferred: 120)
        link.isPaused = true
        link.add(to: .main, forMode: .common)
        self.link = link
    }

    override func safeAreaInsetsDidChange() {
        super.safeAreaInsetsDidChange()
        setNeedsLayout()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        guard active, let scale = window?.screen.scale, bounds.width >= 1, bounds.height >= 1 else { return }
        let size = CGSize(width: bounds.width.rounded(.down), height: bounds.height.rounded(.down))
        let next = usableScreen(size, scale)
        // A moving caret also lays out its parent. Only a change to the usable
        // screen needs a synchronous Metal frame.
        guard next != layout else { return }
        if layout?.size != size || layout?.scale != scale {
            guard resize(size, scale) else { return }
        }
        layout = next
        let insets = next.insets
        phux_native_hand(handle, Float(insets.top), Float(insets.left),
                         Float(insets.bottom), Float(insets.right), next.typing)
        laysOut = true
        turn()
        laysOut = false
    }

    private func usableScreen(_ size: CGSize, _ scale: CGFloat) -> Layout {
        var insets = safeAreaInsets
        // The inner display can put the status bar on one side and report
        // zero top inset. Leave the header clear of both rounded corners.
        if size.width > size.height, insets.top == 0 {
            insets.top = 10
            insets.left = max(insets.left, 24)
            insets.right = max(insets.right, 24)
        }
        let keys = edge.overlap(of: bounds.height).target
        let up = keyboard.isUp && keys > insets.bottom
        if up { insets.bottom = keys }
        return Layout(size: size, scale: scale, insets: insets, typing: up)
    }

    private func resize(_ size: CGSize, _ scale: CGFloat) -> Bool {
        layer.contentsScale = scale
        if let renderer {
            ui_metal_resize(renderer, UInt32(size.width), UInt32(size.height), Float(scale))
        } else {
            let layer = Unmanaged.passUnretained(layer).toOpaque()
            renderer = ui_metal_create(layer, UInt32(size.width), UInt32(size.height), Float(scale), false)
            guard renderer != nil else { failed?("This phone's screen could not be drawn on."); return false }
        }
        if handle == 0 { open() }
        phux_native_resize(handle, Float(size.width), Float(size.height), Float(scale), true)
        return true
    }

    private func open() {
        let icons = Bundle.main.path(forResource: "JetBrainsMonoNLNerdFontMono-Regular", ofType: "ttf") ?? ""
        handle = Array(icons.utf8).withUnsafeBufferPointer { phux_native_open(isDark, onList, $0.baseAddress, $0.count) }
        HandHosts.add(self, handle)
        look()
    }

    private var isDark: Bool { traitCollection.userInterfaceStyle != .light }

    @objc private func look() {
        // All kinds of text grow alike here, by as much as the text of a list does.
        let text = UIFontMetrics(forTextStyle: .body).scaledValue(for: 100) / 100
        phux_native_look(handle, isDark, UIAccessibility.isReduceMotionEnabled, Float(text))
        wake()
    }

    /// The app is drawn dark or light, which need not be the system's look.
    func stands(onDark dark: Bool) {
        keyboard.input.match(dark: dark)
        groundChanged?(dark)
    }

    @objc private func rests() {
        guard active else { return }
        endTouch()
        coast = nil
        turn()
        // After the turn: it must not hand the document straight back while the app is still active.
        keyboard.input.suspend()
        phux_native_save(handle)
        active = false
        clock.stop()
        link?.isPaused = true
    }

    /// Not already in `rests`: a call or Control Center is no reason to change what other screens show.
    @objc private func leaves() {
        guard handle != 0 else { return }
        leaving.leave { phux_native_leave(handle) }
    }

    @objc private func resumes() {
        active = true
        phux_native_returned(handle)
        layout = nil
        setNeedsLayout()
    }

    // MARK: Turns

    /// A turn soon: before the next frame when frames are being drawn, or else as soon as this event is over.
    func wake() {
        if link?.isPaused == false { return }
        clock.soon()
    }

    func turn() {
        guard active, !turning, handle != 0, renderer != nil else { return }
        turning = true
        var marks = LandingClock()
        #if targetEnvironment(simulator)
        let begun = CACurrentMediaTime()
        #endif
        asks = phux_native_turn(handle)
        marks.step("native")
        turning = false
        orders.drain()
        marks.step("orders")
        guard handle != 0 else { return } // An order can replace this view.
        keyboard.follow()
        marks.step("keyboard")
        #if targetEnvironment(simulator)
        if let hook = onTurnEnd { hook() }
        #endif
        clock.follow(handle)
        marks.step("clock")
        refreshAgentCard()
        marks.step("agent")
        link?.isPaused = !(owesFrame || coast != nil || asks & 1 != 0)
        #if targetEnvironment(simulator)
        noteTurn(marks, begun: begun)
        #endif
    }

    func ticked(_ link: CADisplayLink) {
        if let step = coast?.next(at: link.targetTimestamp) {
            scroll(by: step, UI_WHEEL_PHASE_CHANGED << UI_WHEEL_MOMENTUM_SHIFT)
        } else if coast != nil {
            coast = nil
            scroll(by: .zero, UI_WHEEL_PHASE_ENDED << UI_WHEEL_MOMENTUM_SHIFT)
        }
        if owesFrame, let size = layout?.size {
            // Blood draws a view at rest again for a size, also for the same one, and not for a tick. The bit keeps
            // what a finger holds, as in Blood's own view.
            point(2, CGPoint(x: size.width, y: size.height), mods: 1 << 24)
        }
        send(1)
        turn()
    }

    // MARK: Events

    func send(_ kind: UInt32, mods: UInt32 = 0, a: Int32 = 0, b: Int32 = 0) {
        phux_native_event(handle, kind, mods, a, b, UInt64(CACurrentMediaTime() * 1e9))
    }

    private func point(_ kind: UInt32, _ at: CGPoint, mods: UInt32 = 0) {
        send(kind, mods: mods, a: Int32((at.x * 16).rounded()), b: Int32((at.y * 16).rounded()))
    }

    private func scroll(by step: CGVector, _ phase: UInt32) {
        let x = step.dx * 16 + rest.dx, y = step.dy * 16 + rest.dy
        rest = CGVector(dx: x - x.rounded(.towardZero), dy: y - y.rounded(.towardZero))
        send(6, mods: phase | UI_WHEEL_PRECISE, a: Int32(x), b: Int32(y))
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

    // MARK: Fingers

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard active, finger == nil, let touch = touches.first else { return }
        let at = touch.location(in: self)
        if event?.buttonMask.contains(.secondary) == true {
            point(4, at, mods: 1 << 16)
            point(5, at, mods: 1 << 16)
            return turn()
        }
        finger = touch
        landed(at: at, time: touch.timestamp)
    }

    /// The first finger is down. These three are what a touch comes to, and what the simulator's check does.
    func landed(at: CGPoint, time: TimeInterval = CACurrentMediaTime()) {
        var clock = LandingClock()
        #if targetEnvironment(simulator)
        HandSurface.mark("a landing")
        #endif
        haptics.prepare(after: HandTouches.prepareDelay, ["medium"])
        clock.step("haptics")
        coast = nil
        touches.began(at: at, time: time)
        beganInPane = phux_native_pane_at(handle, Float(at.x), Float(at.y))
        clock.step("pane_at")
        point(3, at)
        point(4, at)
        clock.step("points")
        // Now, so that `asks` says whether Blood drags with this finger. The hold is counted from after it: a long
        // landing is not a long press.
        turn()
        clock.step("turn")
        #if targetEnvironment(simulator)
        HandSurface.lastLanding = clock.steps.joined(separator: ", ") + "; in turn: " + HandSurface.lastTurn
        #endif
        deferredHold = false
        armHold(after: HandTouches.hold - HandTouches.deferral)
    }

    private func armHold(after delay: TimeInterval) {
        holding?.cancel()
        let work = DispatchWorkItem { [weak self] in self?.holdCame() }
        holding = work
        DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: work)
    }

    /// The hold's timer fired. A lift the main thread has not handled yet may be queued behind this timer. Every hold
    /// waits one deferral for those touches, and holds only if the finger is still down then.
    func holdCame() {
        if holdDefers && !deferredHold {
            deferredHold = true
            return armHold(after: HandTouches.deferral)
        }
        held()
    }

    private func held() {
        guard touches.state == .pressed, !carries else { return }
        touches.holds()
        phux_native_hold(handle, Float(touches.origin.x), Float(touches.origin.y))
        haptics.play(["medium"])
        turn()
    }

    /// Blood drags something with the finger.
    private var carries: Bool { asks & 16 != 0 }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let finger, touches.contains(finger) else { return }
        let tracking = self.touches.state == .swiping
        for sample in event?.coalescedTouches(for: finger) ?? [finger] { moved(to: sample.location(in: self), at: sample.timestamp) }
        if self.touches.state == .swiping { followSwipe() }
        if !tracking { wake() }
    }

    func moved(to at: CGPoint, at time: TimeInterval) {
        let before = touches.state
        let origin = touches.origin
        let handle = self.handle
        let step = touches.moved(to: at, at: time, carries: carries) { dx in
            phux_native_swipe(handle, Float(origin.x), Float(origin.y), Float(dx), false)
        }
        if touches.state != .pressed { holding?.cancel() }
        if touches.state == .scrolling { haptics.cancelPreparing() }
        if touches.state == .swiping && before != .swiping { haptics.cancelPreparing(); haptics.prepare(["selection"]) }
        if before == .pressed && (touches.state == .swiping || step != nil) {
            send(UI_EV_BLUR)
        }
        if let step {
            if before == .pressed { point(3, touches.origin); rest = .zero }
            scroll(by: step, (before == .pressed ? UI_WHEEL_PHASE_BEGAN : UI_WHEEL_PHASE_CHANGED) << UI_WHEEL_PHASE_SHIFT)
        } else if touches.state == .held { point(3, at) }
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let finger, touches.contains(finger) else { return }
        self.finger = nil
        lifted(at: finger.location(in: self), at: finger.timestamp)
    }

    func lifted(at: CGPoint, at time: TimeInterval) {
        moved(to: at, at: time)
        holding?.cancel()
        haptics.cancelPreparing()
        let state = touches.state
        if state == .swiping { finishSwipe(at: time) }
        coast = touches.ended(at: time)
        if state == .scrolling {
            scroll(by: .zero, UI_WHEEL_PHASE_ENDED << UI_WHEEL_PHASE_SHIFT)
            if coast != nil { scroll(by: .zero, UI_WHEEL_PHASE_BEGAN << UI_WHEEL_MOMENTUM_SHIFT) }
        } else if state != .swiping { point(5, at) }
        turn()
        if state == .pressed && beganInPane { keyboard.tapped() }
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let finger, touches.contains(finger) else { return }
        endTouch()
        wake()
    }

    private func endTouch() {
        holding?.cancel()
        haptics.cancelPreparing()
        guard finger != nil else { return }
        finger = nil
        if touches.state == .swiping { settleSwipe(committed: false) }
        touches.cancelled()
        send(UI_EV_BLUR)
    }

    private func finishSwipe(at time: TimeInterval) {
        let start = touches.origin
        let committed = touches.commits(at: time) &&
            phux_native_swipe(handle, Float(start.x), Float(start.y), Float(touches.displacement), true)
        settleSwipe(committed: committed)
        if committed { haptics.play(["selection"]) }
    }

    // Animate the presentation layer only. Moving the view would change the
    // finger's coordinates and the keyboard guide during the gesture.
    private var swipeOffset: CGFloat { 32 * tanh(touches.displacement / 100) }

    func followSwipe() {
        guard !UIAccessibility.isReduceMotionEnabled else { return }
        let shift = CABasicAnimation(keyPath: "transform.translation.x")
        let offset = swipeOffset
        shift.fromValue = offset
        shift.toValue = offset
        shift.speed = 0
        shift.duration = 1
        layer.add(shift, forKey: "swipe")
    }

    private func settleSwipe(committed: Bool) {
        layer.removeAnimation(forKey: "swipe")
        guard !UIAccessibility.isReduceMotionEnabled else { return }
        let spring = CASpringAnimation(keyPath: "transform.translation.x")
        spring.fromValue = committed ? -swipeOffset : swipeOffset
        spring.toValue = 0
        spring.stiffness = 420
        spring.damping = 40
        spring.duration = spring.settlingDuration
        layer.add(spring, forKey: "swipe")
    }

    @objc private func hovered(_ hover: UIHoverGestureRecognizer) {
        guard finger == nil else { return }
        point(3, hover.state == .ended ? CGPoint(x: -1, y: -1) : hover.location(in: self))
        wake()
    }

    private func wheel(_ state: UIGestureRecognizer.State, by step: CGPoint, at place: CGPoint) {
        let phase: UInt32 = switch state {
        case .began: UI_WHEEL_PHASE_BEGAN
        case .changed: UI_WHEEL_PHASE_CHANGED
        default: UI_WHEEL_PHASE_ENDED
        }
        coast = nil
        point(3, place)
        scroll(by: CGVector(dx: step.x, dy: step.y), phase << UI_WHEEL_PHASE_SHIFT)
        wake()
    }

    // MARK: Accessibility

    override var accessibilityElements: [Any]? { get { reader.elements } set {} }

    override func accessibilityPerformEscape() -> Bool { run("back"); return true }

    override func accessibilityScroll(_ direction: UIAccessibilityScrollDirection) -> Bool {
        let step: CGFloat
        switch direction {
        case .down: step = -bounds.height / 2
        case .up: step = bounds.height / 2
        default: return false
        }
        point(3, CGPoint(x: bounds.midX, y: bounds.midY))
        scroll(by: CGVector(dx: 0, dy: step), 0)
        turn()
        UIAccessibility.post(notification: .pageScrolled, argument: nil)
        return true
    }
}
