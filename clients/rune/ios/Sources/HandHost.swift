import QuartzCore
import UIKit

// What Blood asks of the view it draws in: `ui.WindowHost` on its Metal
// renderer. Blood's own BloodViewController answers only the calls that its
// one-line fields need (anomalyco/blood #519, #520, #522), so this one is ours.
// A host is the handle of `phux_native_open`, never a pointer.

@MainActor
enum HandHosts {
    private struct Weak { weak var surface: HandSurface? }
    private static var all: [UInt64: Weak] = [:]

    static func add(_ surface: HandSurface, _ handle: UInt64) { all[handle] = Weak(surface: surface) }
    static func remove(_ handle: UInt64) { all[handle] = nil }
    static subscript(_ handle: UInt64) -> HandSurface? { all[handle]?.surface }
    static func renderer(_ handle: UInt64) -> OpaquePointer? { self[handle]?.renderer }
}

/// Knows a picture that the screen may never show. One drawn with the view's own
/// layout lands in UIKit's transaction. Of what is drawn before that is
/// committed, Core Animation can go on showing the older one, so it is drawn
/// once more afterwards.
@MainActor
final class HandFrameOrder {
    /// The main thread has one transaction for all views.
    static let main = HandFrameOrder()
    private var open = false

    /// Whether this picture came while the transaction of an earlier one was open.
    func isLate(layingOut: Bool) -> Bool {
        let late = open
        guard layingOut, !open else { return late }
        open = true
        // Core Animation commits in an observer of order 2,000,000, and this is called after it.
        let activities = CFRunLoopActivity.beforeWaiting.rawValue | CFRunLoopActivity.exit.rawValue
        let committed = CFRunLoopObserverCreateWithHandler(nil, activities, false, 2_000_001) { [weak self] _, _ in
            MainActor.assumeIsolated { self?.open = false }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), committed, .commonModes)
        return late
    }
}

@MainActor @_cdecl("blood_ui_capabilities")
func handCapabilities() -> UInt64 { UInt64(UI_CAP_TRIS | UI_CAP_ICONS | UI_CAP_A11Y | UI_CAP_IME) }

@MainActor @_cdecl("blood_ui_adopt")
func handAdopt(_ host: UInt64) -> UInt64 { HandHosts[host] == nil ? 0 : host }

@MainActor @_cdecl("blood_ui_now_ns")
func handNow() -> UInt64 { UInt64(CACurrentMediaTime() * 1e9) }

/// The view follows the system and lays out by itself.
@MainActor @_cdecl("blood_ui_set_theme")
func handSetTheme(_ host: UInt64, _ light: UInt64) -> UInt64 { 1 }

@MainActor @_cdecl("blood_ui_set_min_size")
func handSetMinSize(_ host: UInt64, _ wide: Float, _ high: Float) -> UInt64 { 1 }

/// Nothing lies behind a phone's view that could shine through, so Blood fills the ground itself.
@MainActor @_cdecl("blood_ui_set_glass")
func handSetGlass(_ host: UInt64, _ knobs: UnsafePointer<GlassKnobs>?, _ count: UInt64) -> UInt64 { 0 }

/// A phone's view always fills the screen.
@MainActor @_cdecl("blood_ui_toggle_fullscreen")
func handToggleFullscreen(_ host: UInt64) -> UInt64 { 0 }

@MainActor @_cdecl("blood_ui_measure_text")
func handMeasureText(_ host: UInt64, _ text: UnsafePointer<UInt8>?, _ length: UInt64, _ size: Float,
                     _ weight: UInt64, _ family: UnsafePointer<UInt8>?, _ familyLength: UInt64) -> Float {
    guard let metal = HandHosts.renderer(host) else { return 0 }
    return ui_metal_measure_text(metal, text, length, size, UInt32(truncatingIfNeeded: weight), family, familyLength)
}

@MainActor @_cdecl("blood_ui_font_metrics")
func handFontMetrics(_ host: UInt64, _ size: Float, _ face: UInt64, _ out: UnsafeMutablePointer<Float>?,
                     _ capacity: UInt64) -> UInt64 {
    guard let metal = HandHosts.renderer(host), let out, capacity >= 4,
          ui_metal_font_metrics(metal, size, UInt32(truncatingIfNeeded: face), out) else { return 0 }
    return 4
}

@MainActor @_cdecl("blood_ui_font")
func handFont(_ host: UInt64, _ face: UInt64, _ spec: UnsafePointer<UInt8>?, _ length: UInt64,
              _ weight: UInt64) -> UInt64 {
    guard let metal = HandHosts.renderer(host), let spec else { return 0 }
    return ui_metal_register_face(metal, UInt32(truncatingIfNeeded: face), spec, length,
                                  UInt32(truncatingIfNeeded: weight)) ? 1 : 0
}

@MainActor @_cdecl("blood_ui_font_features")
func handFontFeatures(_ host: UInt64, _ face: UInt64, _ spec: UnsafePointer<UInt8>?, _ length: UInt64) -> UInt64 {
    guard let metal = HandHosts.renderer(host) else { return 0 }
    return ui_metal_set_face_features(metal, UInt32(truncatingIfNeeded: face), spec, length) ? 1 : 0
}

@MainActor @_cdecl("blood_ui_field_offsets")
func handFieldOffsets(_ host: UInt64, _ text: UnsafePointer<UInt8>?, _ length: UInt64, _ size: Float,
                      _ face: UInt64, _ bytes: UnsafePointer<UInt64>?, _ count: UInt64,
                      _ out: UnsafeMutablePointer<Float>?, _ capacity: UInt64) -> UInt64 {
    guard let metal = HandHosts.renderer(host) else { return 0 }
    return ui_metal_field_offsets(metal, text, length, size, face, bytes, count, out, capacity)
}

@MainActor @_cdecl("blood_ui_image")
func handImage(_ host: UInt64, _ image: UInt64, _ rgba: UnsafePointer<UInt8>?, _ length: UInt64,
               _ wide: UInt64, _ high: UInt64) -> UInt64 {
    guard let metal = HandHosts.renderer(host), let wide = UInt32(exactly: wide),
          let high = UInt32(exactly: high) else { return 0 }
    return UInt64(ui_metal_upload_image(metal, UInt32(truncatingIfNeeded: image), rgba, length, wide, high))
}

@MainActor @_cdecl("blood_ui_image_release")
func handImageRelease(_ host: UInt64, _ image: UInt64) -> UInt64 {
    guard let metal = HandHosts.renderer(host) else { return 0 }
    ui_metal_release_image(metal, UInt32(truncatingIfNeeded: image))
    return 1
}

@MainActor @_cdecl("blood_ui_present_frame")
func handPresentFrame(
    _ host: UInt64, _ quads: UnsafePointer<QuadInst>?, _ quadCount: UInt64,
    _ tris: UnsafePointer<TriInst>?, _ triCount: UInt64, _ icons: UnsafePointer<IconRun>?, _ iconCount: UInt64,
    _ runs: UnsafePointer<TextRun>?, _ runCount: UInt64, _ text: UnsafePointer<UInt8>?, _ textLength: UInt64,
    _ strokes: UnsafePointer<StrokeInst>?, _ strokeCount: UInt64,
    _ images: UnsafePointer<ImageInst>?, _ imageCount: UInt64,
    _ clips: UnsafePointer<ClipRect>?, _ clipCount: UInt64, _ flags: UInt64, _ sidebar: UInt64
) -> UInt64 {
    guard let surface = HandHosts[host], let metal = surface.renderer else { return 0 }
    let counts = [quadCount, triCount, iconCount, runCount, strokeCount, imageCount, clipCount]
    guard counts.allSatisfy({ $0 <= UInt64(UInt32.max) }) else { return 0 }
    #if targetEnvironment(simulator)
    if HandSurface.takeDroppedFrame() {
        surface.owesFrame = true
        return 0
    }
    #endif
    // The display link draws it at the next refresh.
    if surface.drawsTooSoon {
        surface.owesFrame = true
        #if targetEnvironment(simulator)
        HandPaceCounts.all.hold()
        #endif
        return 0
    }
    let dropped = ui_metal_dropped_frames(metal)
    // With the view's own layout, a frame lands in UIKit's transaction, so the
    // two never show different sizes.
    let sync = surface.laysOut ? UI_METAL_FRAME_SYNC : 0
    let late = HandFrameOrder.main.isLate(layingOut: surface.laysOut)
    #if targetEnvironment(simulator)
    let drawStart = CACurrentMediaTime()
    #endif
    let spent = ui_metal_render_frame(
        metal, quads, UInt32(quadCount), tris, UInt32(triCount), icons, UInt32(iconCount),
        runs, UInt32(runCount), text, textLength, strokes, UInt32(strokeCount),
        images, UInt32(imageCount), clips, UInt32(clipCount), 0, sync)
    let lost = ui_metal_dropped_frames(metal) != dropped
    surface.owesFrame = lost || late
    #if targetEnvironment(simulator)
    surface.noteDraw(since: drawStart, lost: lost)
    #endif
    surface.drawnAt = CACurrentMediaTime()
    return spent
}

@MainActor @_cdecl("blood_ui_a11y_update")
func handAccessibilityUpdate(
    _ host: UInt64, _ nodes: UnsafePointer<A11yNode>?, _ count: UInt64,
    _ removed: UnsafePointer<UInt64>?, _ removedCount: UInt64,
    _ text: UnsafePointer<UInt8>?, _ length: UInt64, _ focus: UInt64, _ focusChanged: UInt64
) -> UInt64 {
    guard let surface = HandHosts[host], count <= UInt64(UInt32.max) else { return 0 }
    let all = UnsafeBufferPointer(start: nodes, count: nodes == nil ? 0 : Int(count))
    // The state of a focused field, for Blood's own text field. Ours is `PhoneInput`.
    if all.count == 1, all[0].role == UInt32(UI_A11Y_ROLE_TEXT_FIELD), all[0].w == 0, all[0].h == 0 { return 1 }
    let words = UnsafeBufferPointer(start: text, count: text == nil ? 0 : Int(length))
    surface.reader.update(all, words, focus: focusChanged == 1 ? focus : nil)
    return 1
}

@MainActor @_cdecl("blood_ui_a11y_announce")
func handAnnounce(_ host: UInt64, _ text: UnsafePointer<UInt8>?, _ length: UInt64, _ polite: UInt64) -> UInt64 {
    guard HandHosts[host] != nil, let text, length > 0 else { return 0 }
    let words = String(decoding: UnsafeBufferPointer(start: text, count: Int(length)), as: UTF8.self)
    let said = NSAttributedString(string: words, attributes: [.accessibilitySpeechQueueAnnouncement: polite != 0])
    UIAccessibility.post(notification: .announcement, argument: said)
    return 1
}

/// The view asks for the place itself, with `phux_native_caret`.
@MainActor @_cdecl("blood_ui_set_ime_cursor")
func handSetImeCursor(_ host: UInt64, _ cursor: UnsafePointer<ImeCursor>?, _ count: UInt64) -> UInt64 { 1 }

@MainActor @_cdecl("blood_ui_haptic")
func handHaptic(_ host: UInt64, _ kind: UInt64) -> UInt64 {
    guard let surface = HandHosts[host] else { return 0 }
    surface.haptics.play(["selection"])
    return 1
}
