// Starts a program and says when the screen had its window, its first text and its last change, with the processor time
// and memory it had taken by then. usage: start SECONDS PROGRAM [ARGUMENT...]
import AppKit
import ScreenCaptureKit

func ms(_ ticks: UInt64) -> Double {
  var base = mach_timebase_info()
  mach_timebase_info(&base)
  return Double(ticks) * Double(base.numer) / Double(base.denom) / 1e6
}

final class Watch: NSObject, SCStreamOutput, @unchecked Sendable {
  var pid: pid_t = 0, began: Double = 0, last: Double = 0, base: [UInt32] = [], before: [UInt32] = [], step = 0

  func said(_ what: String, _ at: Double) {
    var use = rusage_info_v4()
    _ = withUnsafeMutablePointer(to: &use) { $0.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { proc_pid_rusage(pid, RUSAGE_INFO_V4, $0) } }
    print(String(format: "%@ %.0f ms cpu %.0f ms own %llu MB", what, at, ms(use.ri_user_time + use.ri_system_time), use.ri_phys_footprint >> 20), terminator: "; ")
  }
  func stream(_: SCStream, didOutputSampleBuffer sample: CMSampleBuffer, of _: SCStreamOutputType) {
    guard let facts = (CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]])?.first,
      facts[.status] as? Int == SCFrameStatus.complete.rawValue, let shown = facts[.displayTime] as? UInt64, let image = sample.imageBuffer
    else { return }
    CVPixelBufferLockBaseAddress(image, .readOnly)
    defer { CVPixelBufferUnlockBaseAddress(image, .readOnly) }
    let wide = CVPixelBufferGetWidth(image), high = CVPixelBufferGetHeight(image), row = CVPixelBufferGetBytesPerRow(image) / 4
    let from = CVPixelBufferGetBaseAddress(image)!.assumingMemoryBound(to: UInt32.self)
    var now = [UInt32](repeating: 0, count: wide * high)
    for y in 0..<high { for x in 0..<wide { now[y * wide + x] = from[y * row + x] & 0xffffff } }
    defer { before = now }
    if began == 0 { base = now; return }
    let at = ms(shown) - began
    var other = 0, changed = 0, edges = 0
    for i in 1..<now.count where now[i] != base[i] {
      other += 1
      if now[i] != now[i - 1] { edges += 1 }
    }
    for i in 0..<now.count where now[i] != before[i] { changed += 1 }
    // A cursor that blinks is no change.
    if changed > 2000 { last = at }
    if step == 0 && other > now.count / 10 { said("window", at); step = 1 }
    if step == 1 && edges > 1500 { said("text", at); step = 2 }
  }
}

let seconds = Double(CommandLine.arguments[1])!
let watch = Watch()
let screen = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true).displays[0]
let how = SCStreamConfiguration()
how.width = screen.width
how.height = screen.height
how.minimumFrameInterval = CMTime(value: 1, timescale: 120)
how.showsCursor = false
let stream = SCStream(filter: SCContentFilter(display: screen, excludingWindows: []), configuration: how, delegate: nil)
try stream.addStreamOutput(watch, type: .screen, sampleHandlerQueue: DispatchQueue(label: "watch"))
try await stream.startCapture()
try await Task.sleep(for: .seconds(1))
let program = Process()
program.executableURL = URL(fileURLWithPath: CommandLine.arguments[2])
program.arguments = Array(CommandLine.arguments.dropFirst(3))
program.standardOutput = FileHandle.standardError
watch.began = ms(mach_absolute_time())
try program.run()
watch.pid = program.processIdentifier
try await Task.sleep(for: .seconds(seconds))
try await stream.stopCapture()
if let picture = ProcessInfo.processInfo.environment["PICTURE"] {
  try Process.run(URL(fileURLWithPath: "/usr/sbin/screencapture"), arguments: ["-x", picture]).waitUntilExit()
}
watch.said("end", seconds * 1000)
print(String(format: "last change %.0f ms", watch.last))
program.terminate()
program.waitUntilExit()
