import UIKit
import QuartzCore
import Network
import GameController

@MainActor
final class RuneView: UIView {
    override class var layerClass: AnyClass { CAMetalLayer.self }
    let editor = RuneInput()
    var connectionRequested: (() -> Void)?
    var groundChanged: ((UIColor) -> Void)?
    var failed: ((String) -> Void)?
    var qualification: QualificationProbe?
    private var configuration: [String: Any]
    private(set) var bridge: NativeBridge?
    private let tick = DisplayTick()
    private var displayLink: CADisplayLink?
    private var timer: DispatchWorkItem?
    private(set) var active = false
    private var drawing = false
    private var inputWakePending = false
    private let keyboardEdge = KeyboardEdge()
    /// The keyboard is still on its way: draw every frame until it lands.
    private var keyboardMoving = false
    private var fingers = TouchIdentities()
    private var cadence = FrameCadence()
    private(set) var controls: NativeControls?
    private let attachments = Attachments()
    private let heldMenu = HeldMenu()
    private let pasteMenu = PasteMenu()
    private lazy var haptics = Haptics(view: self)
    private let path = NWPathMonitor()
    /// A tapped card's link, until Rune can take it.
    private var link: String?
    /// Rune's link to its computer is up, as of the last drawn frame.
    private(set) var attached = false
    private var pathSettled = false
    private var pathWork: DispatchWorkItem?
    isolated deinit { close() }

    init(configuration: [String: Any]) {
        self.configuration = configuration
        super.init(frame: .zero)
        active = UIApplication.shared.applicationState == .active
        isMultipleTouchEnabled = true
        // Pin the last frame to UIKit's top during rotation. Layout sets
        // the layer scale so a 3x drawable keeps its size.
        layer.contentsGravity = .bottomLeft
        layer.masksToBounds = true
        addGestureRecognizer(UIPinchGestureRecognizer(target: self, action: #selector(pinched)))
        addGestureRecognizer(PointerScroll())
        addGestureRecognizer(SecondaryClick { [weak self] in
            guard let self, bridge?.secondaryClick($0) == true else { return false }
            wake(); return true
        })
        pasteMenu.paste = { [weak self] in self?.paste(nil) }
        backgroundColor = UIColor(named: "LaunchGround") ?? .black
        editor.send = { [weak self] operation, context in self?.send(operation, context: context) }
        editor.didDismiss = { [weak self] context in _ = self?.send(["op":"dismiss"], context: context) }
        addSubview(editor)
        keyboardEdge.install(in: self)
        attachments.covering = { [weak self] covered in
            self?.editor.covered = covered
            if !covered { self?.wake() }
        }
        heldMenu.picked = { [weak self] request, id in
            _ = self?.bridge?.menuPick(request, id)
            self?.wake()
        }
        heldMenu.dismissed = { [weak self] request in
            self?.bridge?.menuDismiss(request)
            self?.wake()
        }
        attachments.picked = { [weak self] request, file in
            self?.bridge?.attach(file, request: request)
            self?.wake()
        }
        // The text size, contrast and Bold Text are the view's own traits;
        // the appearance is the scene's (see `systemDark`).
        registerForTraitChanges([UITraitPreferredContentSizeCategory.self, UITraitAccessibilityContrast.self,
                                 UITraitLegibilityWeight.self]) {
            (view: RuneView, _:UITraitCollection) in view.refresh()
        }
        for name in [UIAccessibility.reduceMotionStatusDidChangeNotification,
                     UIAccessibility.reduceTransparencyStatusDidChangeNotification,
                     UIAccessibility.boldTextStatusDidChangeNotification,
                     UIAccessibility.voiceOverStatusDidChangeNotification,
                     UIAccessibility.switchControlStatusDidChangeNotification,
                     .GCKeyboardDidConnect, .GCKeyboardDidDisconnect] {
            NotificationCenter.default.addObserver(self,selector:#selector(preferencesChanged),name:name,object:nil)
        }
        tick.owner = self
        let link = CADisplayLink(target: tick, selector: #selector(DisplayTick.tick))
        link.preferredFrameRateRange = CAFrameRateRange(minimum: 30, maximum: 120, preferred: 120)
        link.add(to: .main, forMode: .common)
        link.isPaused = true
        displayLink = link
        let box = PathBox(); box.view = self
        path.pathUpdateHandler = { _ in box.schedule() }
        path.start(queue: DispatchQueue(label: "sh.phux.rune.path"))
    }
    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

    override func layoutSubviews() {
        super.layoutSubviews()
        guard active, window != nil, bounds.width > 0, bounds.height > 0 else { return }
        layer.contentsScale = window?.screen.scale ?? traitCollection.displayScale
        // Acquisition must see this flag: wgpu then presents with the same
        // Core Animation transaction as UIKit's keyboard/bounds change.
        let metal = layer as! CAMetalLayer
        let transactional = metal.presentsWithTransaction
        metal.presentsWithTransaction = true
        defer { metal.presentsWithTransaction = transactional }
        do {
            if bridge == nil {
                let box = WakeBox(); box.view = self
                bridge = try NativeBridge(layer: layer as! CAMetalLayer, size: bounds.size,
                    scale: window?.screen.scale ?? 1, dark: systemDark,
                    configuration: configuration, wake: box)
                configuration.removeValue(forKey: "token")
                if let gateway = LivePush.gateway {
                    bridge?.setLive(device: LivePush.device, gateway: gateway + "/live", grant: LivePush.grant)
                }
            }
            bridge?.resize(bounds.size, scale: window?.screen.scale ?? 1)
            bridge?.displayHz(Double(window?.screen.maximumFramesPerSecond ?? 60))
            bridge?.traits(dark: systemDark, reducedMotion: UIAccessibility.isReduceMotionEnabled,
                           increasedContrast: traitCollection.accessibilityContrast == .high,
                           reduceTransparency: UIAccessibility.isReduceTransparencyEnabled,
                           boldText: traitCollection.legibilityWeight == .bold || UIAccessibility.isBoldTextEnabled,
                           contentSize: traitCollection.preferredContentSizeCategory,
                           assistive: assistive)
            drawFrame()
        } catch { fail(error) }
    }

    /// A screen reader reads the view, so the terminal builds its screen as
    /// words. Qualification reads them as a reader would.
    private var assistive: Bool {
        UIAccessibility.isVoiceOverRunning || UIAccessibility.isSwitchControlRunning
            || qualification != nil
    }

    /// The scene reflects the user's setting. The window follows the theme.
    private var systemDark: Bool {
        (window?.windowScene?.traitCollection ?? traitCollection).userInterfaceStyle != .light
    }

    private weak var observedScene: UIWindowScene?
    private var sceneObservation: (any UITraitChangeRegistration)?
    override func didMoveToWindow() {
        super.didMoveToWindow()
        let scene = window?.windowScene
        guard scene !== observedScene else { return }
        if let old = sceneObservation { observedScene?.unregisterForTraitChanges(old) }
        observedScene = scene
        sceneObservation = scene?.registerForTraitChanges([UITraitUserInterfaceStyle.self]) {
            [weak self] (_: UIWindowScene, _: UITraitCollection) in self?.refresh()
        }
    }

    /// Leave touch samples to the next display tick.
    func wake() {
        // Respect drawable cooldown; the retry draws the latest state.
        guard cadence.acceptsWake(timerScheduled: timer != nil) else { return }
        resumeDrawing()
    }

    /// Draw runtime updates immediately when the link is idle.
    func runtimeWake() {
        guard cadence.acceptsWake(timerScheduled: timer != nil) else { return }
        if bridge != nil, cadence.drawsNow(linkPaused: displayLink?.isPaused != false) { drawFrame() }
        else { resumeDrawing() }
    }

    private func resumeDrawing() {
        guard active else { return }
        if displayLink?.isPaused == true { cadence.unpaused() }
        displayLink?.isPaused = false
        if bridge == nil { setNeedsLayout() }
    }

    /// Size, appearance or accessibility changed: lay out, which tells Rune.
    private func refresh() {
        setNeedsLayout()
        wake()
    }

    @objc private func preferencesChanged() { refresh() }

    /// Ignore the initial path and debounce Wi-Fi, cellular and VPN changes.
    func pathChanged() {
        guard pathSettled else { pathSettled = true; return }
        pathWork?.cancel()
        let work = DispatchWorkItem { [weak self] in
            guard let self, self.active else { return }
            self.bridge?.pathChanged()
            self.wake()
        }
        pathWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.4, execute: work)
    }

    /// Text size by pinch (`PinchTrack`).
    private var pinch = PinchTrack()
    @objc private func pinched(_ recognizer: UIPinchGestureRecognizer) {
        guard active, let step = pinch.phase(of: recognizer, in: self) else { return }
        bridge?.pinch(phase: step.phase, scale: recognizer.scale, at: step.at)
        wake()
    }

    func drawFrame(targetTimestamp: CFTimeInterval? = nil) {
        guard active, !drawing, let bridge else { return }
        guard window != nil, !isHidden, bounds.width > 0, bounds.height > 0 else {
            timer?.cancel(); timer = nil
            displayLink?.isPaused = true
            return
        }
        drawing = true
        inputWakePending = false
        cadence.ticked()
        defer { drawing = false }
        do {
            // A cold tap from the card waits for the computer.
            if attached, let link { self.link = nil; _ = bridge.openLink(link) }
            let keyboard = keyboardEdge.overlap(of: bounds.height)
            bridge.keyboard(target: keyboard.target, presented: keyboard.presented)
            keyboardMoving = abs(keyboard.target - keyboard.presented) >= 0.5
            let lead = targetTimestamp.map { max(0, min($0 - CACurrentMediaTime(), 0.05)) } ?? 0
            let frame = try bridge.frame(leadSeconds: lead)
            synchronizeInput(frame)
            // Not on an undrawn frame: the controls stay where it last drew.
            if let specs = frame["controls"] as? [[String: Any]] { nativeControls().update(specs) }
            if frame["drew"] as? Bool == true { reader.frameDrew() }
            scheduleFrame(frame)
            if let requests = frame["requests"] as? [String: Any] { serve(requests) }
            updateGround(frame)
            try qualification?.observe(bridge: bridge, input: editor, surfaceAtScale: showsPixelsAtScale,
                                       didPresent: frame["drew"] as? Bool == true)
        } catch { fail(error) }
    }

    /// Simulator qualification: a finger that taps the middle of what is shown.
    func tapStage() {
        let at = CGPoint(x: bounds.midX, y: bounds.height * 0.3)
        let now = ProcessInfo.processInfo.systemUptime
        bridge?.touch(.max, phase: 0, point: at, seconds: now)
        bridge?.touch(.max, phase: 2, point: at, seconds: now + 0.05)
        wake()
    }

    func openLink(_ link: String) {
        self.link = link
        wake()
    }

    /// Words the Action Button heard: Rune holds them until `session` shows.
    func dictate(_ words: String, to session: String) {
        bridge?.dictate(words, to: session)
        wake()
    }

    private func synchronizeInput(_ frame: [String: Any]) {
        guard let input = InputContext(frame["input"]) else { return }
        let floor = min(bounds.height, keyboardEdge.frame.minY)
        let caret = input.caret ?? CGRect(x: 4, y: max(0,floor - 24), width: 1, height: 20)
        editor.frame = CGRect(x: max(0,min(caret.minX,bounds.width-1)),
            y: max(0,min(caret.minY,bounds.height-1)), width: 1, height: max(1,caret.height))
        editor.synchronize(input)
    }

    private func scheduleFrame(_ frame: [String: Any]) {
        timer?.cancel(); timer = nil
        let drew = frame["drew"] as? Bool == true
        // `animating` also holds while a finger moves the terminal or a
        // coast it threw is live, so each step lands on a vsync; a moving
        // keyboard holds it too, so the key bar rides its edge.
        displayLink?.isPaused = !keyboardMoving && (!drew || !(frame["animating"] as? Bool ?? false))
        guard let after = cadence.nextWake(drew: drew, after: frame["wake_after_secs"] as? Double) else { return }
        let work = DispatchWorkItem { [weak self] in self?.resumeDrawing() }
        timer = work
        DispatchQueue.main.asyncAfter(deadline: .now() + after, execute: work)
    }

    private func updateGround(_ frame: [String: Any]) {
        guard frame["drew"] as? Bool == true,
              let ground = frame["ground"] as? [Double], ground.count == 3 else { return }
        let color = UIColor(red: ground[0], green: ground[1], blue: ground[2], alpha: 1)
        // Expanded, top-pinned contents expose this surface, not just the
        // controller behind it. Never expose the old launch colour as a band.
        if backgroundColor != color { backgroundColor = color }
        groundChanged?(color)
    }

    /// What the frame asked of the system: Rune reaches no pasteboard, link
    /// opener or haptics from inside a layer, so UIKit answers for it.
    private func serve(_ requests: [String: Any]) {
        if let text = requests["copied_text"] as? String { UIPasteboard.general.string = text }
        if requests["paste"] as? Bool == true { paste(requests["attaching"] as? UInt64) }
        if let at = requests["attach"] as? [Double], at.count == 4, let request = requests["attaching"] as? UInt64 {
            attachments.show(request: request, over: self, at: CGRect(x: at[0], y: at[1], width: at[2], height: at[3]))
        }
        heldMenu.reconcile(requests["menu_request"] as? UInt64)
        pasteMenu.show(requests["paste_menu"], over: self)
        if let menu = requests["menu"] as? [String: Any] { heldMenu.show(menu, over: self) }
        for link in requests["open_urls"] as? [String] ?? [] {
            guard let url = URL(string: link), ["http", "https", "mailto"].contains(url.scheme?.lowercased() ?? "")
            else { continue }
            UIApplication.shared.open(url)
        }
        for link in requests["open_in_app"] as? [String] ?? [] {
            guard let url = URL(string: link), ["http", "https"].contains(url.scheme?.lowercased() ?? "")
            else { continue }
            browse(url)
        }
        haptics.play(requests["haptics"] as? [String] ?? [])
        attached = requests["attached"] as? Bool ?? false
        if qualification == nil { AgentCard.shared.update(requests["presence"]) }
        if requests["connection"] as? Bool == true { connectionRequested?() }
    }

    /// The pasteboard's text, or its image as an attachment to `request`.
    private func paste(_ request: UInt64?) {
        if let text = UIPasteboard.general.string { bridge?.paste(text) }
        else if let request, let image = Attachments.pasted() { bridge?.attach(image, request: request) }
        wake()
    }

    private func nativeControls() -> NativeControls {
        if let controls { return controls }
        let made = NativeControls(host: self)
        made.pressed = { [weak self] id in self?.press(id) ?? false }
        controls = made
        return made
    }

    /// VoiceOver, Switch Control and Voice Control: Rune's tree as elements.
    private(set) lazy var reader: RuneAccessibility = {
        let reader = RuneAccessibility(host: self)
        reader.tree = { [weak self] in try? self?.bridge?.tree() }
        reader.natives = { [weak self] in self?.controls?.buttons ?? [:] }
        reader.act = { [weak self] key, verb in
            guard let self, active, let bridge, bridge.accessibilityAction(key, verb) else { return false }
            wake(); return true
        }
        return reader
    }()
    override var accessibilityElements: [Any]? { get { reader.current() } set {} }
    override func accessibilityPerformEscape() -> Bool { reader.escape() }
    override func accessibilityScroll(_ direction: UIAccessibilityScrollDirection) -> Bool {
        reader.page(direction)
    }

    /// A tap on a Liquid Glass control runs its Rune press in the next frame.
    private func press(_ id: String) -> Bool {
        guard active, let bridge, bridge.press(id) else { return false }
        wake()
        return true
    }

    private func send(_ operation: [String: Any], context: InputContext) -> [String: Any]? {
        guard active, let bridge else { return nil }
        do {
            let result = try bridge.input(operation, context: context)
            // Return the authoritative edit to RuneInput before a frame can
            // synchronize marked text. An idle link needn't wait for vsync.
            if !inputWakePending {
                inputWakePending = true
                DispatchQueue.main.async { [weak self] in
                    guard let self, inputWakePending else { return }
                    inputWakePending = false
                    runtimeWake()
                }
            }
            return result
        } catch { fail(error); return nil }
    }

    func setActive(_ active: Bool, keepingKeyboard: Bool = false) {
        guard self.active != active else {
            // Already inactive with its keyboard kept; now it must go.
            if !active, !keepingKeyboard { editor.retire() }
            return
        }
        if keepingKeyboard { editor.suspend() } else { editor.retire() }
        if !active {
            for identity in fingers.removeAll() { bridge?.touch(identity, phase:3, point:.zero, seconds:ProcessInfo.processInfo.systemUptime) }
        }
        bridge?.active(active)
        if !active {
            timer?.cancel(); timer = nil
            displayLink?.isPaused = true
        }
        if let bridge { qualification?.active(active,bridge:bridge) }
        self.active = active
        if active { cadence.reset(); refresh() }
    }

    func close() {
        setActive(false)
        displayLink?.invalidate(); displayLink = nil
        path.cancel(); pathWork?.cancel(); pathWork = nil
        editor.retire(); editor.resignFirstResponder()
        controls?.removeAll()
        bridge?.close(); bridge = nil
    }

    private func fail(_ error: Error) {
        setActive(false)
        failed?(error.localizedDescription)
    }

    /// Each touch, and every sample UIKit coalesced into a move, with its
    /// own timestamp (`TouchIdentities`).
    private func touches(_ touches: Set<UITouch>, phase: UInt32, event: UIEvent? = nil) {
        guard active else { return }
        // Whatever the finger does next plays with its frame.
        if phase == 0 { haptics.prepare() }
        for (identity, sample) in fingers.samples(touches, phase: phase, event: event) {
            bridge?.touch(identity, phase:phase, point:sample.location(in:self), seconds:sample.timestamp)
        }
        wake()
    }
    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) { self.touches(touches,phase:0) }
    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) { self.touches(touches,phase:1,event:event) }
    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) { self.touches(touches,phase:2) }
    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) { self.touches(touches,phase:3) }
}
