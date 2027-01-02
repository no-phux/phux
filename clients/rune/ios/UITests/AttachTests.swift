import XCTest

/// Attaches a photo and a video, and shows an agent the screen, as a person does, in the app as it opens for them: the paperclip above the keys, the
/// system's menu and its photo picker. What came of it is read on the server's own disk, which a simulator can see.
/// `cargo xtask ios qualify` puts the photo and the video in the library, and gives `TEST_RUNNER_*`.
final class AttachTests: XCTestCase {
    private let given = ProcessInfo.processInfo.environment
    private lazy var app = XCUIApplication(bundleIdentifier: given["ATTACH_APP"] ?? "")

    override func setUp() { continueAfterFailure = false }

    @MainActor
    func testPhotoAndVideo() throws {
        app.launch()
        try openPane()
        try attach("Photo", as: ["jpg", "jpeg"]) { $0.starts(with: [0xff, 0xd8, 0xff]) }
        // One of them is larger than what may be sent, and gets there smaller.
        for at in 0..<2 { try attach("Video", at, as: ["mov", "mp4"]) { $0.dropFirst(4).starts(with: Array("ftyp".utf8)) } }
        XCTAssert(uploads().contains { $0.pathExtension == "mp4" }, "the large video was not made smaller")
    }

    /// Shows an agent the settings, draws on them, and is back in the session with the pictures at its prompt.
    @MainActor
    func testShowAgent() throws {
        app.launch()
        try openPane()
        let before = Set(uploads())
        try choose("Show Agent")
        allow()
        let pencil = app.buttons["Draw"]
        try need(pencil, "the strip")
        try choose("Settings")
        let back = app.buttons["Close"]
        Thread.sleep(forTimeInterval: 2)
        pencil.tap()
        let (from, to) = (CGVector(dx: 0.2, dy: 0.25), CGVector(dx: 0.7, dy: 0.45))
        app.coordinate(withNormalizedOffset: from).press(forDuration: 0.1, thenDragTo: app.coordinate(withNormalizedOffset: to))
        picture("drawn on")
        pencil.tap()
        print("settings are open: \(back.exists)")
        picture("the app again")
        app.buttons["Send to the agent"].tap()
        picture("sending")
        try need(clip, "the session again", within: 90)
        var new: [URL] = []
        for _ in 0..<240 where !(new.contains { $0.pathExtension == "md" } && new.count > 2) {
            Thread.sleep(forTimeInterval: 0.5)
            new = uploads().filter { !before.contains($0) && !$0.lastPathComponent.hasPrefix(".") }
        }
        picture("handed over")
        guard let notes = new.first(where: { $0.pathExtension == "md" }) else { throw said("no notes came to the server") }
        let text = try String(contentsOf: notes, encoding: .utf8)
        print(text)
        XCTAssert(text.contains("Drew on picture"), "what was drawn is not in the notes")
        XCTAssert(new.filter { $0.pathExtension == "jpg" }.count > 1, "the pictures did not come")
        Thread.sleep(forTimeInterval: 5)
    }

    /// A row of the menu over the pane.
    @MainActor
    private func choose(_ row: String) throws {
        try need(app.buttons["More"].firstMatch, "More")
        app.buttons["More"].firstMatch.tap()
        let item = app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH %@", row)).firstMatch
        try need(item, "\(row) in the menu")
        item.tap()
    }

    /// The system asks for the microphone, and then for speech.
    @MainActor
    private func allow() {
        let system = XCUIApplication(bundleIdentifier: "com.apple.springboard")
        for _ in 0..<2 {
            let yes = system.buttons.matching(NSPredicate(format: "label IN %@", ["Allow", "OK"])).firstMatch
            if yes.waitForExistence(timeout: 6) { yes.tap() }
        }
    }

    @MainActor
    private func picture(_ name: String) {
        let one = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        (one.name, one.lifetime) = (name, .keepAlways)
        add(one)
    }

    @MainActor
    private var clip: XCUIElement { app.buttons["Attach a photo or file"] }

    @MainActor
    private func openPane() throws {
        if !clip.waitForExistence(timeout: 20) {
            let session = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", given["ATTACH_SESSION"] ?? "")).firstMatch
            if session.waitForExistence(timeout: 20) { session.tap() }
        }
        if !clip.waitForExistence(timeout: 5) { app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3)).tap() }
        try need(clip, "the paperclip")
        // What a new phone says of its keyboard.
        let tour = app.buttons["Continue"]
        if tour.waitForExistence(timeout: 3) { tour.tap() }
    }

    @MainActor
    private func attach(_ kind: String, _ at: Int = 0, as endings: [String], is right: (Data) -> Bool) throws {
        let before = Set(uploads())
        let library = app.buttons["Photo Library"]
        try openMenu(library)
        library.tap()
        let item = app.images.matching(NSPredicate(format: "label BEGINSWITH[c] %@", kind)).element(boundBy: at)
        try need(item, "a \(kind) in the picker", within: 60)
        // The picker's own process draws it, so XCTest finds no place on it that it would tap.
        item.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        let add = app.buttons.matching(NSPredicate(format: "label IN %@", ["Add", "Done"])).firstMatch
        try need(add, "the picker's Add")
        add.tap()
        var new: [URL] = []
        for _ in 0..<240 where new.isEmpty {
            Thread.sleep(forTimeInterval: 0.5)
            new = uploads().filter { !before.contains($0) && !$0.lastPathComponent.hasPrefix(".") && endings.contains($0.pathExtension.lowercased()) }
        }
        guard let one = new.first else { throw said("no \(kind) came to the server") }
        XCTAssert(right(try Data(contentsOf: one)), "\(one.lastPathComponent) is no \(kind)")
        // The next one may not be taken while the picker goes away.
        try need(clip, "the paperclip again")
        Thread.sleep(forTimeInterval: 2)
    }

    /// A tap can be lost while the picker before it goes away, and whoever sees no menu taps again.
    @MainActor
    private func openMenu(_ library: XCUIElement) throws {
        for tap in 1...3 {
            clip.tap()
            if library.waitForExistence(timeout: 7) {
                if tap > 1 { print("the menu came at tap \(tap)") }
                return
            }
        }
        throw said("the menu did not come after 3 taps")
    }

    private func uploads() -> [URL] {
        let all = FileManager.default.enumerator(at: URL(filePath: given["ATTACH_DATA"] ?? ""), includingPropertiesForKeys: nil)
        return (all?.compactMap { $0 as? URL } ?? []).filter { $0.path.contains("/uploads/") }
    }

    @MainActor
    private func need(_ element: XCUIElement, _ what: String, within seconds: TimeInterval = 20) throws {
        if !element.waitForExistence(timeout: seconds) { throw said("\(what) did not come") }
    }

    private struct Missing: Error, CustomStringConvertible { let description: String }

    /// With all that was on the screen, for whoever reads the log.
    @MainActor
    private func said(_ why: String) -> Missing {
        add(XCTAttachment(screenshot: XCUIScreen.main.screenshot()))
        print("\(why). On the screen:\n\(app.debugDescription)")
        return Missing(description: why)
    }
}
