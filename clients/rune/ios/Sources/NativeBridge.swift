import Foundation
import UIKit
import GameController

// The wake context is independently retained by Rust's last Arc<Waker>.
// Its weak UIKit owner is read only after dispatching to the main queue.
final class WakeBox: @unchecked Sendable {
    weak var view: RuneView?
    func schedule() { DispatchQueue.main.async { [self] in view?.runtimeWake() } }
}

// Network path updates arrive on a private queue; like a wake, the weak
// UIKit owner is read only after hopping to the main queue.
final class PathBox: @unchecked Sendable {
    weak var view: RuneView?
    func schedule() { DispatchQueue.main.async { [self] in view?.pathChanged() } }
}

private let nativeWake: @convention(c) (UnsafeMutableRawPointer?) -> Void = { context in
    guard let context else { return }
    Unmanaged<WakeBox>.fromOpaque(context).takeUnretainedValue().schedule()
}
private let nativeRelease: @convention(c) (UnsafeMutableRawPointer?) -> Void = { context in
    if let context { Unmanaged<WakeBox>.fromOpaque(context).release() }
}

struct InputContext {
    let token: UInt64
    let revision: UInt64
    let kind: String
    let label: String?
    let text: String
    let anchor: Int
    let focus: Int
    let multiline: Bool
    let optionAsMeta: Bool
    let wanted: Bool
    let caret: CGRect?

    init?(_ value: Any?) {
        guard let value = value as? [String: Any], let token = value["token"] as? UInt64,
              let revision = value["revision"] as? UInt64, let kind = value["kind"] as? String,
              let text = value["text"] as? String, let anchor = value["anchor"] as? Int,
              let focus = value["focus"] as? Int else { return nil }
        self.token = token; self.revision = revision; self.kind = kind; self.text = text
        label = value["label"] as? String
        self.anchor = anchor; self.focus = focus
        multiline = value["multiline"] as? Bool ?? false
        optionAsMeta = value["option_as_meta"] as? Bool ?? false
        wanted = value["wanted"] as? Bool ?? false
        if let r = value["caret"] as? [Double], r.count == 4 {
            caret = CGRect(x: r[0], y: r[1], width: r[2], height: r[3])
        } else { caret = nil }
    }
}

// NSRange loses the active end of a selection. Keep Rune's directional pair
// alongside UIKit's normalized range, including unchanged selection callbacks.
struct InputSelection {
    var anchor: Int
    var focus: Int
    var range: NSRange {
        NSRange(location: min(anchor, focus), length: abs(anchor - focus))
    }

    mutating func update(_ range: NSRange) {
        guard range != self.range else { return }
        let start = range.location, end = NSMaxRange(range)
        if start == anchor { focus = end }
        else if end == anchor { focus = start }
        else if anchor > focus { anchor = end; focus = start }
        else { anchor = start; focus = end }
    }
}

@MainActor
final class NativeBridge {
    private var pointer: UnsafeMutableRawPointer?
    private let identity: NativeIdentity?
    isolated deinit { close() }

    init(layer: CAMetalLayer, size: CGSize, scale: CGFloat, dark: Bool,
         configuration: [String: Any], wake: WakeBox) throws {
        identity = configuration["chain_pem"] == nil ? nil : try NativeIdentity(configuration:configuration)
        let bytes = try JSONSerialization.data(withJSONObject: configuration)
        let text = String(decoding: bytes, as: UTF8.self)
        let context = Unmanaged.passRetained(wake).toOpaque()
        // Ownership of the retained wake box transfers even when create fails.
        pointer = text.withCString {
            phux_rune_ios_create(Unmanaged.passUnretained(layer).toOpaque(), size.width,
                                 size.height, scale, dark, $0, context, nativeWake, nativeRelease, identity?.handle)
        }
        if pointer == nil { throw NativeFailure.message(Self.error()) }
    }

    func close() {
        guard let pointer else { return }
        self.pointer = nil
        phux_rune_ios_destroy(pointer)
    }

    static func validate(_ configuration: [String: Any]) throws {
        let bytes = try JSONSerialization.data(withJSONObject:configuration)
        _ = try String(decoding:bytes,as:UTF8.self).withCString { try object(phux_rune_ios_validate($0)) }
    }

    func resize(_ size: CGSize, scale: CGFloat) {
        phux_rune_ios_resize(pointer, size.width, size.height, scale)
    }

    func displayHz(_ hz: Double) {
        phux_rune_ios_display_hz(hz)
    }

    func frame(leadSeconds: Double = 0) throws -> [String: Any] {
        try Self.object(leadSeconds > 0
            ? phux_rune_ios_frame_at(pointer, leadSeconds)
            : phux_rune_ios_frame(pointer))
    }
    func report(marker: String) throws -> [String: Any] {
        try marker.withCString { try Self.object(phux_rune_ios_report(pointer, $0)) }
    }
    /// Qualification log only. Call immediately before the probe types.
    func traceInputReady() { phux_rune_ios_trace_input_ready(pointer) }
    func tree() throws -> [String: Any] { try Self.object(phux_rune_ios_tree(pointer)) }
    func input(_ operation: [String: Any], context: InputContext) throws -> [String: Any] {
        var operation = operation
        operation["token"] = context.token
        operation["revision"] = context.revision
        let data = try JSONSerialization.data(withJSONObject: operation)
        return try String(decoding: data, as: UTF8.self).withCString {
            try Self.object(phux_rune_ios_input(pointer, $0))
        }
    }
    func touch(_ identity: UInt64, phase: UInt32, point: CGPoint, seconds: Double) {
        phux_rune_ios_touch(pointer, identity, phase, point.x, point.y, seconds)
    }
    /// True when Rune queued the native control's press for its next frame.
    func press(_ id: String) -> Bool { id.withCString { phux_rune_ios_press(pointer, $0) } }
    /// A reader's `verb` for the tree node keyed `key` (Bridge.h lists them):
    /// true when Rune queued or did it.
    func accessibilityAction(_ key: String, _ verb: String) -> Bool {
        key.withCString { k in verb.withCString { phux_rune_ios_accessibility_action(pointer, k, $0) } }
    }
    /// The long-press menu picked verb `id`: true when Rune ran it.
    func menuPick(_ request: UInt64, _ id: String) -> Bool {
        id.withCString { phux_rune_ios_menu_pick(pointer, request, $0) }
    }
    func menuDismiss(_ request: UInt64) { phux_rune_ios_menu_dismiss(pointer, request) }
    /// A tapped card, widget or Dynamic Island: true when the link was one.
    func openLink(_ link: String) -> Bool { link.withCString { phux_rune_ios_open_link(pointer, $0) } }
    /// Words the Action Button heard, for session `session`.
    func dictate(_ words: String, to session: String) {
        session.withCString { s in words.withCString { phux_rune_ios_dictate(pointer, s, $0) } }
    }
    /// Talk to Phux's words and where they go, as JSON.
    func talk(_ request: String) { request.withCString { phux_rune_ios_talk(pointer, $0) } }
    /// Talk to Phux's menus: hosts, their folders, and the sessions.
    func talkMenu() throws -> [String: Any] { try Self.object(phux_rune_ios_talk_menu(pointer)) }
    func setTalkHost(_ name: String) { name.withCString { phux_rune_ios_set_talk_host(pointer, $0) } }
    /// Where the phone's computers post its agent counts while it is closed.
    func setLive(device: String, gateway: String, grant: String) {
        device.withCString { d in gateway.withCString { g in grant.withCString { phux_rune_ios_set_live(pointer, d, g, $0) } } }
    }
    func paste(_ text: String) {
        // A C string ends at its first NUL; a pasteboard's text need not.
        text.replacingOccurrences(of: "\0", with: "").withCString { phux_rune_ios_paste(pointer, $0) }
    }
    /// One picked file for `request`; nil when it could not be read.
    func attach(_ file: Attachments.File?, request: UInt64) {
        let bytes = file?.data ?? Data()
        (file?.fileExtension ?? "").withCString { name in
            bytes.withUnsafeBytes {
                phux_rune_ios_attach(pointer, request, name, $0.bindMemory(to: UInt8.self).baseAddress, $0.count)
            }
        }
    }
    func keyboard(target: CGFloat, presented: CGFloat) {
        phux_rune_ios_keyboard(pointer, target, presented)
    }
    func foreground() { phux_rune_ios_foreground(pointer) }
    func pathChanged() { phux_rune_ios_path_changed(pointer) }
    func pinch(phase: UInt32, scale: CGFloat, at point: CGPoint) {
        phux_rune_ios_pinch(pointer, phase, scale, point.x, point.y)
    }
    func active(_ active: Bool) { phux_rune_ios_active(pointer, active) }
    /// A secondary click at `point`: true when Rune offers Paste there.
    func scroll(phase: UInt32, by delta: CGPoint, at point: CGPoint) {
        phux_rune_ios_scroll(pointer, phase, delta.x, delta.y, point.x, point.y)
    }
    func secondaryClick(_ point: CGPoint) -> Bool { phux_rune_ios_secondary_click(pointer, point.x, point.y) }
    /// The system's appearance and the accessibility settings Rune has no
    /// API for: increased contrast, Reduce Transparency, Bold Text, the text
    /// size, and whether VoiceOver or Switch Control reads the screen.
    func traits(dark: Bool, reducedMotion: Bool, increasedContrast: Bool,
                reduceTransparency: Bool, boldText: Bool, contentSize: UIContentSizeCategory,
                assistive: Bool) {
        contentSize.rawValue.withCString {
            phux_rune_ios_traits(pointer, dark, reducedMotion, increasedContrast, reduceTransparency,
                                 boldText, $0, assistive)
        }
        // A hardware keyboard keeps the key bar down; its (dis)connecting lays out too.
        phux_rune_ios_hardware_keyboard(pointer, GCKeyboard.coalesced != nil)
    }

    static func object(_ pointer: UnsafeMutablePointer<CChar>?) throws -> [String: Any] {
        guard let pointer else { throw NativeFailure.message(error()) }
        defer { phux_rune_ios_free(pointer) }
        let data = Data(String(cString: pointer).utf8)
        guard let object = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw NativeFailure.message("Phux returned invalid native state.")
        }
        return object
    }
    private static func error() -> String {
        guard let pointer = phux_rune_ios_error() else { return "Phux could not start." }
        defer { phux_rune_ios_free(pointer) }
        let data = Data(String(cString: pointer).utf8)
        let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
        return object?["error"] as? String ?? "Phux could not start."
    }
}

enum NativeFailure: LocalizedError {
    case message(String)
    var errorDescription: String? { if case let .message(message) = self { message } else { nil } }
}
