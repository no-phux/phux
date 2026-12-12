import UIKit

#if targetEnvironment(simulator)

/// The reader's elements from a recorded phone tree (`accessibility_json`
/// on the Sessions page and the terminal's tab strip, as the Rust tests in
/// `src/mobile/accessibility_tests.rs` drive them), built without Rune:
/// a private view, fake natives and a recording `act`.
@MainActor
enum RuneAccessibilityContractTests {
    private struct Failure: LocalizedError {
        let description: String
        var errorDescription: String? { "Reader contract: \(description)" }
    }

    private static func require(_ condition: @autoclosure () -> Bool, _ message: String) throws {
        if !condition() { throw Failure(description: message) }
    }

    /// A recorded Sessions page over a tab strip, plus a slider (no phone
    /// page draws one yet) for adjustable elements.
    static let recorded = #"""
    {"role":"window","name":"phux","bounds":[0,0,393,852],"children":[
     {"role":"dialog","key":"phone-navigation-layer-modal","name":"Sessions","states":["modal"],"bounds":[0,0,393,852],"children":[
      {"role":"heading","key":"phone-navigation-heading","name":"Sessions","bounds":[16,53,68.3,22]},
      {"role":"button","key":"phone-navigation-close","name":"Done","actions":["click","focus"],"bounds":[329.8,42,59.2,44]},
      {"role":"scroll-view","key":"phone-session-list","states":["clips"],"actions":["scroll-up","scroll-down","set-scroll-offset"],"bounds":[0,142,393,630],"children":[
       {"role":"heading","key":"phone-needs-you-heading","name":"Needs you, 2","actions":["click"],"bounds":[16,212,361,44],"children":[
        {"role":"button","key":"phone-needs-you-heading-open","name":"Open Inbox","actions":["click","focus"],"bounds":[317,212,44,44]}]},
       {"role":"button","key":"phone-session-1","name":"phux · 3 panes","states":["expanded"],"actions":["click","context-menu","collapse","scroll-into-view"],"bounds":[16,369,271,46]},
       {"role":"button","key":"phone-session-pane-@7","name":"android build · phux-mobile","actions":["click","scroll-into-view"],"bounds":[16,831,361,46]}]},
      {"role":"list-item","key":"inbox-item-@3","name":"codex, needs you","states":["selected"],"actions":["click"],"bounds":[8,60,377,108],"children":[
       {"role":"label","name":"codex","bounds":[36,72,35,16]},
       {"role":"label","name":"review #2617 · phux","bounds":[16,114,361,14]}]},
      {"role":"slider","key":"text-size","name":"Text size","value":"14","actions":["increment","decrement"],"bounds":[16,400,361,44]},
      {"role":"button","key":"phone-session-new","name":"New session","actions":["click"],"bounds":[125.9,776,141.2,44]},
      {"role":"tab","key":"phone-tab-1","name":"tab 2","actions":["click","custom-action"],"customActions":[{"id":-2114799661,"description":"Rename tab"},{"id":42,"description":"Close tab"}],"bounds":[180.4,788,54.2,44]},
      {"role":"terminal","key":"grid-@1","name":"Terminal","value":"$ ls","states":["read-only"],"bounds":[0,86,960,680]},
      {"role":"group","key":"parked","name":"Off stage","bounds":[400,86,393,702]}]},
     {"role":"status","states":["live-polite"],"name":"Copied","bounds":[0,0,1,1]}]}
    """#

    /// The OpenCode phone timeline at e8576a9d2: the sticky header is an
    /// unnamed group with only scroll-into-view, so the reader flattens it;
    /// the fully visible Back to terminal action inside it is the real stop,
    /// next to the loopback model's exact reply.
    static let phoneOpenCode = #"""
    {"role":"window","name":"phux","bounds":[0,0,393,852],"children":[
     {"role":"region","key":"opencode-@3","name":"OpenCode timeline","bounds":[0,86,393,766],"children":[
      {"role":"group","key":"opencode-phone-header","actions":["scroll-into-view"],"bounds":[0,86,393,48],"children":[
       {"role":"label","name":"Isolated Writable Live Session","actions":["scroll-into-view"],"bounds":[16,94,256.2,16]},
       {"role":"label","name":"Live","actions":["scroll-into-view"],"bounds":[16,110,256.2,16]},
       {"role":"button","key":"opencode-open-terminal","name":"Back to terminal","actions":["click","focus","scroll-into-view"],"bounds":[280.2,88,96.8,44]}]},
      {"role":"group","key":"timeline-area","bounds":[0,134,393,718],"children":[
       {"role":"region","key":"scroll-ses_embed_demo","name":"scrollable content","states":["clips"],"actions":["focus","scroll-up","scroll-down","set-scroll-offset"],"bounds":[0,134,393,718],"children":[
        {"role":"label","key":"text-msg_sv_5","name":"SYNTHETIC-STUB-REPLY-OK: RUNE-IOS-OPENCODE-20261210","actions":["scroll-into-view"],"bounds":[16,200,361,20]},
        {"role":"label","key":"text-msg_sv_6","name":"SYNTHETIC-STUB-REPLY-OK: RUNE-IOS-OPENCODE-20261210?","actions":["scroll-into-view"],"bounds":[16,230,361,20]},
        {"role":"label","key":"text-msg_sv_7","name":"SYNTHETIC-STUB-REPLY-OK: RUNE-IOS-OPENCODE-20261210","actions":["scroll-into-view"],"bounds":[16,900,361,20]}]}]}]}]}
    """#

    /// The phone's live regions at the launch boundary: the launch status
    /// and compose warning are polite, a failed checkout is an assertive
    /// alert, a status container's own text is one stop, a status with a
    /// real button keeps that button, and a live control is still a control.
    static let liveRegions = #"""
    {"role":"window","name":"phux","bounds":[0,0,393,852],"children":[
     {"role":"dialog","key":"phone-navigation-layer-modal","name":"Sessions","states":["modal"],"bounds":[0,0,393,852],"children":[
      {"role":"scroll-view","key":"phone-session-list","states":["clips"],"actions":["scroll-up","scroll-down"],"bounds":[0,142,393,630],"children":[
       {"role":"status","key":"opencode-launch-status","name":"mac · budget · /…/work","description":"mac · budget · /home/developer/workspaces/example/work","states":["live-polite"],"bounds":[16,300,361,22]}]},
      {"role":"status","key":"opencode-compose-words","name":"Not sent: the connection closed.","states":["live-polite"],"bounds":[16,400,361,20]},
      {"role":"alert","key":"changes-error","name":"Couldn’t read checkout","states":["live-assertive"],"bounds":[16,430,361,20]},
      {"role":"status","key":"empty-inbox","states":["live-polite"],"bounds":[16,460,361,120],"children":[
       {"role":"label","name":"Nothing needs you","bounds":[16,480,361,20]},
       {"role":"label","name":"What lands here shows up here.","bounds":[16,510,361,40]}]},
      {"role":"status","key":"update-status","name":"Update available","states":["live-polite"],"bounds":[16,600,361,60],"children":[
       {"role":"button","key":"update-now","name":"Update","actions":["click","focus"],"bounds":[16,612,120,44]}]},
      {"role":"button","key":"live-refresh","name":"Refresh feeds","states":["live-polite"],"actions":["click","focus"],"bounds":[16,700,140,44]},
      {"role":"status","key":"live-native-status","name":"Syncing","states":["live-polite"],"bounds":[16,760,140,22]}]},
     {"role":"status","states":["live-polite"],"name":"Copied","bounds":[0,0,1,1]}]}
    """#

    static func tree(_ text: String = recorded) throws -> [String: Any] {
        guard let tree = try JSONSerialization.jsonObject(with: Data(text.utf8)) as? [String: Any] else {
            throw Failure(description: "Recorded tree is not an object")
        }
        return tree
    }

    static func run() throws -> [String] {
        try elements()
        try actions()
        try changes()
        try phone()
        try live()
        return ["reader-elements", "reader-actions"]
    }

    private static func elements() throws {
        let host = UIView(frame: CGRect(x: 0, y: 0, width: 393, height: 852))
        let done = UIButton(type: .system)
        let reader = RuneAccessibility(host: host)
        let reading = RuneAccessibility.read(try tree(), natives: ["phone-session-new"], bounds: host.bounds)
        reader.apply(reading, natives: ["phone-session-new": done])
        let all = reader.elements
        let runes = all.compactMap { $0 as? RuneElement }
        let labels = runes.map { $0.accessibilityLabel ?? "" }
        try require(labels == ["Sessions", "Done", "Needs you, 2", "Open Inbox", "phux · 3 panes",
                               "android build · phux-mobile", "codex, needs you", "Text size",
                               "tab 2", "Terminal"], "Reader stops changed: \(labels)")
        try require(all.count == runes.count + 1 && all[8] as? UIButton === done,
                    "The native New session button left its place in reading order")
        try require(reading.live == "Copied" && reading.screens == ["phone-navigation-layer-modal"],
                    "Live text or screens misread")
        let by = Dictionary(uniqueKeysWithValues: runes.map { ($0.accessibilityLabel ?? "", $0) })
        try require(by["Sessions"]?.accessibilityTraits.contains(.header) == true, "Heading is no header")
        try require(by["Text size"]?.accessibilityTraits.contains(.adjustable) == true, "Slider is not adjustable")
        try require(by["Text size"]?.accessibilityValue == "14", "Slider lost its value")
        let item = by["codex, needs you"]
        try require(item?.accessibilityTraits.contains(.selected) == true, "Selected item is not selected")
        try require(item?.accessibilityValue == "review #2617 · phux", "Row did not read its own words")
        try require(by["Terminal"]?.accessibilityTraits.contains(.updatesFrequently) == true &&
                    by["Terminal"]?.accessibilityValue == "$ ls", "Terminal is not live text")
        try require(by["Done"]?.accessibilityFrameInContainerSpace == CGRect(x: 329.8, y: 42, width: 59.2, height: 44),
                    "Frame is not Rune's bounds")
        try require(by["Terminal"]?.accessibilityFrameInContainerSpace == CGRect(x: 0, y: 86, width: 393, height: 680),
                    "Terminal is not clipped to the view")
        // Below the list's edge, still reachable by scrolling it.
        let below = by["android build · phux-mobile"]?.item
        try require(below?.whole == false && below?.scroller?.key == "phone-session-list",
                    "A row its list scrolls away was dropped or not revealable")
        try require(by["Off stage"] == nil, "An off-screen page was read")
        let tab = by["tab 2"]?.accessibilityCustomActions?.map(\.name) ?? []
        try require(tab == ["Rename tab", "Close tab"], "Tab rotor actions: \(tab)")
        let session = by["phux · 3 panes"]?.accessibilityCustomActions?.map(\.name) ?? []
        try require(session == ["Show menu", "Collapse"], "Session rotor actions: \(session)")
    }

    private static func actions() throws {
        let host = UIView(frame: CGRect(x: 0, y: 0, width: 393, height: 852))
        let reader = RuneAccessibility(host: host)
        var asked: [String] = []
        var admit = true
        reader.act = { key, verb in asked.append("\(key) \(verb)"); return admit }
        reader.apply(RuneAccessibility.read(try tree(), natives: [], bounds: host.bounds))
        let by = Dictionary(uniqueKeysWithValues: reader.elements.compactMap { $0 as? RuneElement }
            .map { ($0.accessibilityLabel ?? "", $0) })
        try require(by["Done"]?.accessibilityActivate() == true, "Activation was not queued")
        by["Text size"]?.accessibilityIncrement()
        if let close = by["tab 2"]?.accessibilityCustomActions?.last { _ = close.actionHandler?(close) }
        _ = by["android build · phux-mobile"]?.accessibilityScroll(.up)
        _ = by["tab 2"]?.accessibilityScroll(.left)
        _ = by["Done"]?.accessibilityPerformEscape()
        by["android build · phux-mobile"]?.accessibilityElementDidBecomeFocused()
        try require(asked == ["phone-navigation-close click", "text-size increment", "phone-tab-1 custom:42",
                              "phone-session-list scroll-down", " page-forward", " escape",
                              "phone-session-pane-@7 scroll-into-view"], "Reader verbs: \(asked)")
        admit = false
        try require(by["Done"]?.accessibilityActivate() == false,
                    "A refused activation must fall back to VoiceOver's touch")
        try require(by["Terminal"]?.accessibilityActivate() == false, "The terminal is a touch, not a press")
    }

    private static func changes() throws {
        let host = UIView(frame: CGRect(x: 0, y: 0, width: 393, height: 852))
        let reader = RuneAccessibility(host: host)
        let bounds = host.bounds
        let sessions = RuneAccessibility.read(try tree(), natives: [], bounds: bounds)
        let first = reader.apply(sessions)
        try require(first == .screen, "A dialog's arrival is not a new screen")
        try require(reader.apply(sessions) == .none, "An unchanged tree changed")
        let kept = reader.elements.first as AnyObject?
        var moved = sessions
        moved.items[1].frame[1] += 10
        try require(reader.apply(moved) == .content, "A moved frame is more than content")
        try require(reader.elements.first as AnyObject? === kept, "An element was not reused by id")
        moved.items.removeLast()
        try require(reader.apply(moved) == .layout, "A gone stop is not a layout change")
    }

    /// The phone header's unnamed group is not a stop; the visible Open
    /// terminal action and the exact reply are. An off-screen copy of the
    /// reply and a near-miss label do not satisfy the journey's checks.
    private static func phone() throws {
        let host = UIView(frame: CGRect(x: 0, y: 0, width: 393, height: 852))
        let reading = RuneAccessibility.read(try tree(phoneOpenCode), natives: [], bounds: host.bounds)
        try require(!reading.items.contains { $0.key == "opencode-phone-header" },
                    "The unnamed phone header became a structural stop")
        let action = reading.items.first { $0.key == "opencode-open-terminal" }
        try require(action?.role == "button" && action?.label == "Back to terminal" && action?.whole == true,
                    "The visible Back to terminal action is not a whole projected stop")
        let reply = "SYNTHETIC-STUB-REPLY-OK: RUNE-IOS-OPENCODE-20261210"
        let exact = reading.items.filter { $0.whole && $0.role == "label" && $0.label == reply }
        try require(exact.count == 1, "The exact reply is \(exact.count) whole visible labels, not one")
        try require(reading.items.contains { $0.label == reply + "?" },
                    "The near-miss reply was not read as its own label")
        try require(!reading.items.contains { !$0.whole && $0.label == reply },
                    "An off-screen reply became a stop")
    }

    /// Live statuses and alerts stay in the reading order as static text;
    /// only the synthetic one-point window announcer is speech alone.
    private static func live() throws {
        let host = UIView(frame: CGRect(x: 0, y: 0, width: 393, height: 852))
        let reader = RuneAccessibility(host: host)
        let native = UILabel(frame: CGRect(x: 16, y: 760, width: 140, height: 22))
        let reading = RuneAccessibility.read(
            try tree(liveRegions), natives: ["live-native-status"], bounds: host.bounds)
        let by = Dictionary(uniqueKeysWithValues: reading.items.compactMap { item in
            item.key.map { ($0, item) }
        })
        let full = "mac · budget · /home/developer/workspaces/example/work"
        let launch = by["opencode-launch-status"]
        try require(launch?.role == "status" && launch?.label == "mac · budget · /…/work"
            && launch?.hint == full && launch?.whole == true,
            "The launch status is not a whole status with its full path: \(String(describing: launch))")
        try require(launch?.scroller?.key == "phone-session-list",
                    "The launch status left its list's scroller")
        try require(reading.screens == ["phone-navigation-layer-modal"],
                    "The phone dialog is not the reader's screen: \(reading.screens)")
        try require(by["opencode-compose-words"]?.role == "status",
                    "The compose warning is not a status")
        try require(by["changes-error"]?.role == "alert",
                    "The assertive alert is not an alert")
        try require(reading.items.filter { $0.key == "empty-inbox" }.count == 1
            && by["empty-inbox"]?.label.contains("Nothing needs you") == true
            && by["empty-inbox"]?.label.contains("What lands here shows up here.") == true,
            "A status container's text is not one stop")
        try require(!reading.items.contains { $0.label == "Nothing needs you" },
                    "A status container repeated its child labels")
        try require(by["update-status"] != nil && by["update-now"]?.role == "button",
                    "A button inside a status was pruned")
        try require(by["live-refresh"]?.role == "button", "A live button disappeared")
        try require(by["live-native-status"]?.native == true,
                    "A live node left no place for its native control")
        try require(!reading.items.contains { $0.label == "Copied" },
                    "The synthetic announcer became a stop")
        try require(reading.live.contains("Copied") && reading.live.contains("Syncing")
            && reading.live.contains("Refresh feeds"),
                    "Live announcements were lost: \(reading.live)")

        reader.apply(reading, natives: ["live-native-status": native])
        let all = reader.elements
        let runes = all.compactMap { $0 as? RuneElement }
        let elements = Dictionary(uniqueKeysWithValues: runes.compactMap { element in
            element.item?.key.map { ($0, element) }
        })
        try require(elements["opencode-launch-status"]?.accessibilityTraits.contains(.staticText) == true,
                    "The launch status is not static text")
        try require(elements["opencode-compose-words"]?.accessibilityTraits.contains(.staticText) == true,
                    "The compose warning is not static text")
        try require(elements["changes-error"]?.accessibilityTraits.contains(.staticText) == true,
                    "The alert is not static text")
        try require(elements["live-refresh"]?.accessibilityTraits.contains(.button) == true,
                    "The live button is not a button")
        try require(elements["update-now"]?.accessibilityTraits.contains(.button) == true,
                    "The button inside a status is not a button")
        try require(!runes.contains { $0.accessibilityLabel == "Copied" },
                    "The synthetic announcer became a reader element")
        let nativeIndex = all.firstIndex { $0 as? UILabel === native }
        let refreshIndex = all.firstIndex { ($0 as? RuneElement)?.item?.key == "live-refresh" }
        let nativeAfterRefresh = nativeIndex.flatMap { native in
            refreshIndex.map { native > $0 }
        }
        try require(nativeAfterRefresh == true,
                    "The native live control did not keep its reading place")
    }
}

#endif
