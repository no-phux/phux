// Measures what a window shows, by looking at the screen. X Y W H is the part to look at, in points from its top left.
// usage: flood screen W H | flood colour PICTURE X Y W H | flood frames SECONDS X Y W H | flood keys N X Y W H | flood stop X Y W H | flood use SECONDS PID...
import AppKit
import ScreenCaptureKit

func ms(_ ticks: UInt64) -> Double {
  var base = mach_timebase_info()
  mach_timebase_info(&base)
  return Double(ticks) * Double(base.numer) / Double(base.denom) / 1e6
}
func now() -> Double { ms(mach_absolute_time()) }
func use(_ pid: pid_t) -> rusage_info_v4 {
  var all = rusage_info_v4()
  _ = withUnsafeMutablePointer(to: &all) { $0.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { proc_pid_rusage(pid, RUSAGE_INFO_V4, $0) } }
  return all
}

/// Keeps when the part of the screen changed.
final class Eye: NSObject, SCStreamOutput, @unchecked Sendable {
  let lock = NSLock()
  var before: [UInt32] = [], times: [Double] = []
  func changes(after: Double) -> [Double] { lock.withLock { times.filter { $0 > after } } }
  func stream(_: SCStream, didOutputSampleBuffer sample: CMSampleBuffer, of _: SCStreamOutputType) {
    guard let facts = (CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]])?.first,
      facts[.status] as? Int == SCFrameStatus.complete.rawValue, let shown = facts[.displayTime] as? UInt64, let image = sample.imageBuffer
    else { return }
    CVPixelBufferLockBaseAddress(image, .readOnly)
    defer { CVPixelBufferUnlockBaseAddress(image, .readOnly) }
    let wide = CVPixelBufferGetWidth(image), high = CVPixelBufferGetHeight(image), row = CVPixelBufferGetBytesPerRow(image) / 4
    let from = CVPixelBufferGetBaseAddress(image)!.assumingMemoryBound(to: UInt32.self)
    var seen = [UInt32](repeating: 0, count: wide * high)
    seen.withUnsafeMutableBufferPointer { to in for y in 0..<high { memcpy(to.baseAddress! + y * wide, from + y * row, wide * 4) } }
    if !before.isEmpty && seen != before { lock.withLock { times.append(ms(shown)) } }
    before = seen
  }
}
func watch(_ part: [String]) async throws -> (SCStream, Eye) {
  let n = part.map { Double($0)! }
  let display = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true).displays[0]
  let how = SCStreamConfiguration()
  how.sourceRect = CGRect(x: n[0], y: n[1], width: n[2], height: n[3])
  how.width = Int(n[2])
  how.height = Int(n[3])
  how.minimumFrameInterval = CMTime(value: 1, timescale: 120)
  how.showsCursor = false
  let eye = Eye()
  let stream = SCStream(filter: SCContentFilter(display: display, excludingWindows: []), configuration: how, delegate: nil)
  try stream.addStreamOutput(eye, type: .screen, sampleHandlerQueue: DispatchQueue(label: "eye"))
  try await stream.startCapture()
  try await Task.sleep(for: .milliseconds(700))
  return (stream, eye)
}
func press(_ code: CGKeyCode, _ text: String?, _ flags: CGEventFlags = []) {
  for down in [true, false] {
    let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down)!
    event.flags = flags
    if let text { let units = Array(text.utf16); event.keyboardSetUnicodeString(stringLength: units.count, unicodeString: units) }
    event.post(tap: .cghidEventTap)
  }
}
/// The smallest mode of the screen with that many points, for as long as somebody is logged in.
func enlarge(_ wide: Int, _ high: Int) {
  let screen = CGMainDisplayID()
  let modes = (CGDisplayCopyAllDisplayModes(screen, nil) as? [CGDisplayMode] ?? []).filter { $0.width >= wide && $0.height >= high }
  if let mode = modes.min(by: { $0.width * $0.height < $1.width * $1.height }) {
    var change: CGDisplayConfigRef?
    CGBeginDisplayConfiguration(&change)
    CGConfigureDisplayWithDisplayMode(change, screen, mode, nil)
    print("the change of the screen said \(CGCompleteDisplayConfiguration(change, .forSession).rawValue)")
  }
  let is_ = CGDisplayCopyDisplayMode(screen)!
  print("screen \(is_.width)x\(is_.height) points, \(is_.pixelWidth)x\(is_.pixelHeight) pixels, \(is_.refreshRate) Hz")
}
func keys(_ n: Int, _ part: [String]) async throws {
  let (stream, eye) = try await watch(part)
  var took: [Double] = []
  for _ in 0..<n {
    let at = now()
    press(0, "x")
    try await Task.sleep(for: .milliseconds(400))
    if let first = eye.changes(after: at).first { took.append(first - at) }
  }
  try await stream.stopCapture()
  took.sort()
  if took.isEmpty { print("no key of \(n) was seen"); return }
  print(String(format: "%d of %d keys seen, middle %.0f ms, worst %.0f ms", took.count, n, took[took.count / 2], took.last!))
}
/// Control-C, and how long the part goes on changing.
func stop(_ part: [String]) async throws {
  let (stream, eye) = try await watch(part)
  let at = now()
  press(8, nil, .maskControl)
  try await Task.sleep(for: .seconds(4))
  try await stream.stopCapture()
  let after = eye.changes(after: at)
  // The blinking cursor changes it too, but not twice within a tenth of a second.
  var last = at
  for t in after where t - last < 100 { last = t }
  print(String(format: "control-C: the output stood after %.0f ms; %d changes in 4 s", last - at, after.count))
}
/// Which pure colour a part of a picture of the screen has in it.
func colour(_ path: String, _ part: [String]) {
  guard let image = NSBitmapImageRep(data: (try? Data(contentsOf: URL(fileURLWithPath: path))) ?? Data()) else { print("no picture"); return }
  let scale = Double(image.pixelsWide) / Double(CGDisplayBounds(CGMainDisplayID()).width)
  let n = part.map { Double($0)! }
  var seen = ["red": 0, "green": 0, "blue": 0]
  for y in stride(from: n[1], to: n[1] + n[3], by: 2) { for x in stride(from: n[0], to: n[0] + n[2], by: 4) {
    guard let c = image.colorAt(x: Int(x * scale), y: Int(y * scale))?.usingColorSpace(.sRGB) else { continue }
    let of = [("red", c.redComponent), ("green", c.greenComponent), ("blue", c.blueComponent)].sorted { $0.1 > $1.1 }
    if of[0].1 - of[1].1 > 0.4 { seen[of[0].0]! += 1 }
  } }
  let most = seen.max { $0.value < $1.value }!
  print(most.value > 50 ? most.key : "none")
}
func cost(_ seconds: Double, _ pids: [pid_t]) async throws {
  let before = pids.map(use), at = now()
  try await Task.sleep(for: .seconds(seconds))
  let took = now() - at
  print(zip(pids, before).map { pid, old in
    let new = use(pid)
    let spent = ms(new.ri_user_time + new.ri_system_time) - ms(old.ri_user_time + old.ri_system_time)
    return String(format: "%.0f%% cpu %llu MB", spent / took * 100, new.ri_phys_footprint >> 20)
  }.joined(separator: ", "))
}

let args = Array(CommandLine.arguments.dropFirst())
switch args[0] {
case "screen": enlarge(Int(args[1])!, Int(args[2])!)
case "colour": colour(args[1], Array(args[2...]))
case "frames":
  let (stream, eye) = try await watch(Array(args[2...]))
  let at = now()
  try await Task.sleep(for: .seconds(Double(args[1])!))
  try await stream.stopCapture()
  print(String(format: "%.0f pictures a second", Double(eye.changes(after: at).count) / Double(args[1])!))
case "keys": try await keys(Int(args[1])!, Array(args[2...]))
case "stop": try await stop(Array(args[1...]))
case "use": try await cost(Double(args[1])!, args[2...].map { pid_t($0)! })
default: fatalError("no command \(args[0])")
}
