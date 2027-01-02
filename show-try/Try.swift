import Metal
import QuartzCore
import SwiftUI
import AVFoundation
import UIKit
enum NativeFailure: LocalizedError { case message(String)
    var errorDescription: String? { if case let .message(m) = self { m } else { nil } } }
enum Attachments { static let maximumBytes = 48 * 1024 * 1024 }

/// Quarters in four colours with moving bars, drawn by Metal and nothing else.
final class MetalView: UIView {
    override class var layerClass: AnyClass { CAMetalLayer.self }
    let device = MTLCreateSystemDefaultDevice()!
    lazy var queue = device.makeCommandQueue()!
    var lit = 0
    func draw() {
        let metal = layer as! CAMetalLayer
        metal.device = device; metal.pixelFormat = .bgra8Unorm; metal.framebufferOnly = ProcessInfo.processInfo.arguments.contains("--framebuffer-only")
        metal.contentsScale = window!.screen.scale
        metal.drawableSize = CGSize(width: bounds.width * metal.contentsScale, height: bounds.height * metal.contentsScale)
        guard let drawable = metal.nextDrawable() else { return }
        let source = "#include <metal_stdlib>\nusing namespace metal; vertex float4 v(uint i [[vertex_id]]) { float2 p = float2((i << 1) & 2, i & 2); return float4(p * 2 - 1, 0, 1); } fragment float4 f(float4 p [[position]]) { uint x = uint(p.x) / 200, y = uint(p.y) / 200; return ((x + y) & 1) ? float4(0.1, 0.5, 0.9, 1) : float4(0.95, 0.8, 0.2, 1); }"
        let library = try! device.makeLibrary(source: source, options: nil)
        let d = MTLRenderPipelineDescriptor(); d.vertexFunction = library.makeFunction(name: "v"); d.fragmentFunction = library.makeFunction(name: "f"); d.colorAttachments[0].pixelFormat = .bgra8Unorm
        let pass = MTLRenderPassDescriptor(); pass.colorAttachments[0].texture = drawable.texture; pass.colorAttachments[0].loadAction = .clear; pass.colorAttachments[0].storeAction = .store
        let buffer = queue.makeCommandBuffer()!, e = buffer.makeRenderCommandEncoder(descriptor: pass)!
        e.setRenderPipelineState(try! device.makeRenderPipelineState(descriptor: d)); e.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3); e.endEncoding()
        buffer.present(drawable); buffer.commit()
    }
    override func touchesEnded(_: Set<UITouch>, with _: UIEvent?) { lit += 1 }
}

@main final class App: UIResponder, UIApplicationDelegate {
    func application(_: UIApplication, configurationForConnecting s: UISceneSession, options: UIScene.ConnectionOptions) -> UISceneConfiguration {
        let c = UISceneConfiguration(name: nil, sessionRole: s.role); c.delegateClass = Scene.self; return c }
}
final class Scene: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    func scene(_ scene: UIScene, willConnectTo _: UISceneSession, options _: UIScene.ConnectionOptions) {
        let w = UIWindow(windowScene: scene as! UIWindowScene); w.rootViewController = Root(); w.makeKeyAndVisible(); window = w }
}
final class Root: UIViewController {
    let metal = MetalView(), field = UITextField()
    override var preferredStatusBarStyle: UIStatusBarStyle { .lightContent }
    override func viewDidAppear(_ animated: Bool) { super.viewDidAppear(animated)
        metal.frame = view.bounds; view.addSubview(metal); metal.draw()
        let label = UILabel(frame: CGRect(x: 40, y: 120, width: 300, height: 40)); label.text = "UIKit label"; label.backgroundColor = .white; metal.addSubview(label)
        field.frame = CGRect(x: 40, y: 180, width: 200, height: 40); field.backgroundColor = .white; metal.addSubview(field)
        Task { if ProcessInfo.processInfo.arguments.contains("--matrix") { await matrix() } else { await run() } } }
    func log(_ s: String) { print(s); NSLog("TRY %@", s)
        let f = URL.documentsDirectory.appending(path: "log.txt"); let old = (try? String(contentsOf: f, encoding: .utf8)) ?? ""; try? (old + s + "\n").write(to: f, atomically: true, encoding: .utf8) }
    func step(_ name: String, _ ms: Int) async { try? name.write(to: URL.documentsDirectory.appending(path: "step.txt"), atomically: true, encoding: .utf8)
        try? await Task.sleep(for: .milliseconds(ms))
        for _ in 0..<(name.hasPrefix("5") ? 20 : 150) where FileManager.default.fileExists(atPath: URL.documentsDirectory.appending(path: "step.txt").path) { try? await Task.sleep(for: .milliseconds(100)) } }
    /// What one way to capture gives: what it answered, and how bright it is on the whole and how much it varies.
    func shot(_ draw: (UIGraphicsImageRendererContext) -> Bool) -> String {
        let format = UIGraphicsImageRendererFormat(); format.scale = 1; format.opaque = true
        var ok = false
        let image = UIGraphicsImageRenderer(bounds: view.window!.bounds, format: format).image { c in ok = draw(c) }
        let g = ShowAgentFilm.coarse(image)
        return "\(ok ? "yes" : "no")/\(g.map(Int.init).reduce(0, +) / max(g.count, 1))/\(Set(g).count)"
    }
    func all(_ name: String) {
        let w = view.window!
        let t = CACurrentMediaTime()
        let wf = shot { _ in w.drawHierarchy(in: w.bounds, afterScreenUpdates: false) }; let t1 = CACurrentMediaTime()
        let wt = shot { _ in w.drawHierarchy(in: w.bounds, afterScreenUpdates: true) }; let t2 = CACurrentMediaTime()
        let vf = shot { [view] _ in view!.drawHierarchy(in: w.bounds, afterScreenUpdates: false) }
        let mf = shot { [metal] _ in metal.drawHierarchy(in: w.bounds, afterScreenUpdates: false) }
        let lr = shot { c in w.layer.render(in: c.cgContext); return true }
        let sv = shot { _ in guard let v = w.snapshotView(afterScreenUpdates: false) else { return false }; return v.drawHierarchy(in: w.bounds, afterScreenUpdates: true) }
        log("\(name): window \(wf) \(Int((t1 - t) * 1000))ms | window-after \(wt) \(Int((t2 - t1) * 1000))ms | root \(vf) | metal \(mf) | render \(lr) | snapshot \(sv)")
    }
    func times(_ name: String, _ n: Int = 4) async { for i in 0..<n { all("\(name) #\(i)"); try? await Task.sleep(for: .milliseconds(700)) } }
    func matrix() async {
        try? await Task.sleep(for: .seconds(1))
        await times("nothing else there")
        let plain = UIWindow(windowScene: view.window!.windowScene!); plain.windowLevel = .alert + 10; plain.rootViewController = UIViewController(); plain.isHidden = false
        await times("a clear window above")
        let glass = UIHostingController(rootView: Color.clear.frame(width: 60, height: 200).glassEffect(.regular, in: .capsule)); glass.view.backgroundColor = .clear
        plain.rootViewController = glass
        await times("glass above")
        plain.isHidden = true
        await times("glass hidden")
        let link = CADisplayLink(target: self, selector: #selector(redraw)); link.add(to: .main, forMode: .common)
        await times("metal moves")
        plain.isHidden = false
        await times("metal moves, glass above"); plain.isHidden = true
        link.isPaused = true
        if await AVAudioApplication.requestRecordPermission() {
            let a = AVAudioSession.sharedInstance(); try? a.setCategory(.playAndRecord, options: [.mixWithOthers]); try? a.setActive(true)
            let e = AVAudioEngine(); _ = e.inputNode; try? e.start(); log("engine \(e.isRunning)")
            await times("microphone on"); e.stop(); try? a.setActive(false)
            await times("microphone off")
        }
        try? "done".write(to: URL.documentsDirectory.appending(path: "done.txt"), atomically: true, encoding: .utf8)
    }
    @objc func redraw() { metal.draw() }
    func run() async {
        let a = ShowAgent.shared, agent = a
        var outcome: ShowAgent.Outcome?
        try? await Task.sleep(for: .seconds(1))
        agent.begin(.init(surface: metal, places: { [metal] in [.init(frame: metal.bounds, name: "the pane"), .init(frame: CGRect(x: 40, y: 120, width: 300, height: 40), name: "UIKit label")] }, listens: { false }, haptic: { _ in }, waits: { [weak self] in self?.log("waits \($0)") }, done: { outcome = $0 }))
        await step("1-strip", 1500)
        field.becomeFirstResponder(); await step("2-keyboard", 1200)
        let t = CACurrentMediaTime(); agent.toggleDrawing(); log("freeze \((CACurrentMediaTime() - t) * 1000) ms, drawing \(agent.isDrawing)")
        agent.window?.ink.draw(through: (0...60).map { let r = Double($0) / 60 * 2 * .pi; return CGPoint(x: 180 + 150 * cos(r), y: 140 + 45 * sin(r)) })
        agent.window?.ink.draw(through: (0...30).map { CGPoint(x: 120 + Double($0) * 3, y: 420 - Double($0) * 7) })
        await step("3-drawn", 600)
        agent.toggleDrawing(); field.resignFirstResponder(); await step("4-back", 900)
        let middle = CGPoint(x: 200, y: 500); log("through \(agent.window?.hitTest(middle, with: nil) == nil)")
        agent.discard(); await step("5-discarded", 900); agent.undoDiscard(); await step("6-undone", 900)
        agent.send(); await step("7-sending", 50)
        for _ in 0..<900 where outcome == nil { try? await Task.sleep(for: .milliseconds(100)) }
        log("outcome \(String(describing: outcome)) stage \(agent.stage)")
        if case let .files(files) = outcome { for (i, f) in files.enumerated() { try? FileManager.default.copyItem(atPath: f, toPath: URL.documentsDirectory.appending(path: "file-\(i + 1).\((f as NSString).pathExtension)").path) } }
        await step("8-sent", 500); await step("9-gone", 2500); log("window gone \(agent.window == nil)")
        try? "done".write(to: URL.documentsDirectory.appending(path: "done.txt"), atomically: true, encoding: .utf8)
    }
}
