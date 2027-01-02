// Looks at a Mac app the way a person and a screen reader do: its windows, its accessibility tree,
// and keys and clicks that arrive through the system. Only for tests; it needs the Accessibility permission.
//
//   mac-probe trusted | windows PID | tree PID | type PID TEXT | key PID KEY [cmd,shift,ctrl,alt] |
//   press PID TITLE | resize PID WIDTH HEIGHT | drag PID X Y DX DY | double PID X Y |
//   fullscreen PID on|off | clear PID | retina | handler SCHEME |
//   bookmark FILE [APP]
// X and Y count from the top left corner of the window.
import AppKit
import ApplicationServices

func fail(_ text: String) -> Never {
  FileHandle.standardError.write(Data("mac-probe: \(text)\n".utf8))
  exit(1)
}

func value(_ element: AXUIElement, _ name: String) -> AnyObject? {
  var found: CFTypeRef?
  return AXUIElementCopyAttributeValue(element, name as CFString, &found) == .success ? found : nil
}

func children(_ element: AXUIElement) -> [AXUIElement] {
  value(element, kAXChildrenAttribute) as? [AXUIElement] ?? []
}

func frame(_ element: AXUIElement) -> CGRect {
  var point = CGPoint.zero
  var size = CGSize.zero
  if let raw = value(element, kAXPositionAttribute) { AXValueGetValue(raw as! AXValue, .cgPoint, &point) }
  if let raw = value(element, kAXSizeAttribute) { AXValueGetValue(raw as! AXValue, .cgSize, &size) }
  return CGRect(origin: point, size: size)
}

/// Visits at most 3000 elements, so that a loop in an app's tree ends.
func walk(_ root: AXUIElement, _ visit: (AXUIElement, Int) -> Bool) {
  var stack = [(root, 0)]
  var seen = 0
  while let (element, depth) = stack.popLast(), seen < 3000 {
    seen += 1
    if !visit(element, depth) { return }
    stack.append(contentsOf: children(element).reversed().map { ($0, depth + 1) })
  }
}

func describe(_ element: AXUIElement, _ depth: Int) -> String {
  let text = { (name: String) -> String in
    guard let raw = value(element, name) else { return "" }
    let line = "\(raw)".replacingOccurrences(of: "\n", with: "\\n")
    return line.isEmpty ? "" : " \(name.dropFirst(2).lowercased())=\"\(line.prefix(400))\""
  }
  let at = frame(element)
  let names = [kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute, kAXFocusedAttribute]
  let role = value(element, kAXRoleAttribute) as? String ?? "?"
  let box = "[\(Int(at.minX)),\(Int(at.minY)) \(Int(at.width))x\(Int(at.height))]"
  return String(repeating: "  ", count: depth) + role + " " + box + names.map(text).joined()
}

// The US layout, which the test machines have.
let plain: [Character: CGKeyCode] = [
  "a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7, "c": 8, "v": 9, "b": 11, "q": 12,
  "w": 13, "e": 14, "r": 15, "y": 16, "t": 17, "1": 18, "2": 19, "3": 20, "4": 21, "6": 22, "5": 23,
  "=": 24, "9": 25, "7": 26, "-": 27, "8": 28, "0": 29, "]": 30, "o": 31, "u": 32, "[": 33, "i": 34,
  "p": 35, "l": 37, "j": 38, "'": 39, "k": 40, ";": 41, "\\": 42, ",": 43, "/": 44, "n": 45, "m": 46,
  ".": 47, " ": 49,
]
let shifted: [Character: Character] = [">": ".", "_": "-", "\"": "'", "$": "4", "(": "9", ")": "0", "+": "=", "|": "\\"]
let named: [String: CGKeyCode] = ["return": 36, "tab": 48, "escape": 53, "left": 123, "right": 124, "down": 125, "up": 126]

func strike(_ code: CGKeyCode, _ flags: CGEventFlags) {
  let source = CGEventSource(stateID: .hidSystemState)
  for down in [true, false] {
    guard let event = CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: down) else { fail("no key event") }
    event.flags = flags
    event.post(tap: .cghidEventTap)
    usleep(12_000)
  }
}

func type(_ text: String) {
  for raw in text {
    if let code = plain[raw] { strike(code, []); continue }
    let lower = shifted[raw] ?? Character(raw.lowercased())
    guard let code = plain[lower] else { fail("no key for \(raw)") }
    strike(code, .maskShift)
  }
}

func windows(_ pid: pid_t) -> [[String: Any]] {
  let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
  return all.filter { $0[kCGWindowOwnerPID as String] as? pid_t == pid && $0[kCGWindowLayer as String] as? Int == 0 }
}

func mouse(_ kind: CGEventType, _ at: CGPoint, _ clicks: Int64 = 1) {
  let source = CGEventSource(stateID: .hidSystemState)
  guard let event = CGEvent(mouseEventSource: source, mouseType: kind, mouseCursorPosition: at, mouseButton: .left) else { fail("no mouse event") }
  event.setIntegerValueField(.mouseEventClickState, value: clicks)
  event.post(tap: .cghidEventTap)
  usleep(30_000)
}

func firstWindow(_ app: AXUIElement) -> AXUIElement {
  guard let window = (value(app, kAXWindowsAttribute) as? [AXUIElement])?.first else { fail("no window") }
  return window
}

func numbers(_ texts: ArraySlice<String>) -> [Double] {
  texts.map { text in
    guard let number = Double(text) else { fail("not a number: \(text)") }
    return number
  }
}

func front(_ pid: pid_t) {
  guard let app = NSRunningApplication(processIdentifier: pid) else { fail("no app \(pid)") }
  app.activate()
  for _ in 0..<50 where !app.isActive { usleep(100_000); app.activate() }
  if !app.isActive { fail("the app does not come to the front") }
}

let args = CommandLine.arguments
guard args.count > 1 else { fail("no command") }
if args[1] == "trusted" {
  print(AXIsProcessTrusted())
  exit(AXIsProcessTrusted() ? 0 : 1)
}
if args[1] == "handler" {
  guard args.count == 3, let link = URL(string: "\(args[2])://x") else { fail("no scheme") }
  guard let app = NSWorkspace.shared.urlForApplication(toOpen: link) else { fail("no app opens \(args[2])") }
  print(app.path)
  exit(0)
}
if args[1] == "bookmark" {
  // Keeps one of the app, or says where the kept one leads to.
  guard args.count > 2 else { fail("no file") }
  let file = URL(fileURLWithPath: args[2])
  do {
    if args.count > 3 { try URL(fileURLWithPath: args[3]).bookmarkData().write(to: file); exit(0) }
    var stale = false
    print(try URL(resolvingBookmarkData: Data(contentsOf: file), options: .withoutUI, bookmarkDataIsStale: &stale).path)
  } catch { fail("\(error)") }
  exit(0)
}
if args[1] == "retina" {
  // A mode with two pixels to a point, as on every Mac that Apple sells.
  let display = CGMainDisplayID()
  let all = [kCGDisplayShowDuplicateLowResolutionModes: true] as CFDictionary
  let modes = CGDisplayCopyAllDisplayModes(display, all) as? [CGDisplayMode] ?? []
  let dense = modes.filter { $0.pixelWidth == 2 * $0.width && $0.width >= 1000 }
  guard let mode = dense.max(by: { $0.width < $1.width }) else {
    fail("none of the display's \(modes.count) modes has two pixels to a point")
  }
  guard CGDisplaySetDisplayMode(display, mode, nil) == .success else { fail("the display keeps its mode") }
  print("\(mode.width)x\(mode.height) points, \(mode.pixelWidth)x\(mode.pixelHeight) pixels")
  // The mode lasts as long as this program.
  sleep(UInt32(args.count > 2 ? args[2] : "") ?? 0)
  exit(0)
}
guard args.count > 2, let pid = pid_t(args[2]) else { fail("no process") }
let app = AXUIElementCreateApplication(pid)

switch args[1] {
case "windows":
  for window in windows(pid) {
    let box = window[kCGWindowBounds as String] as? [String: Any] ?? [:]
    print(window[kCGWindowNumber as String] ?? 0, box["X"] ?? 0, box["Y"] ?? 0, box["Width"] ?? 0, box["Height"] ?? 0)
  }
  exit(windows(pid).isEmpty ? 1 : 0)
case "tree":
  walk(app) { element, depth in
    print(describe(element, depth))
    return true
  }
case "type" where args.count == 4:
  front(pid)
  type(args[3])
case "key" where args.count >= 4:
  front(pid)
  guard let code = named[args[3]] ?? plain[Character(args[3])] else { fail("no key \(args[3])") }
  let held = args.count > 4 ? args[4].split(separator: ",").map(String.init) : []
  let bits: [String: CGEventFlags] = ["cmd": .maskCommand, "shift": .maskShift, "ctrl": .maskControl, "alt": .maskAlternate]
  strike(code, held.reduce(into: CGEventFlags()) { $0.insert(bits[$1] ?? []) })
case "press" where args.count == 4:
  var done = false
  walk(app) { element, _ in
    let says = [kAXTitleAttribute, kAXDescriptionAttribute].contains { value(element, $0) as? String == args[3] }
    if says { done = AXUIElementPerformAction(element, kAXPressAction as CFString) == .success }
    return !done
  }
  if !done { fail("nothing named \"\(args[3])\" can be pressed") }
case "resize" where args.count == 5:
  let window = firstWindow(app)
  var size = CGSize(width: Double(args[3]) ?? 0, height: Double(args[4]) ?? 0)
  guard let wanted = AXValueCreate(.cgSize, &size) else { fail("no size") }
  if AXUIElementSetAttributeValue(window, kAXSizeAttribute as CFString, wanted) != .success { fail("the window keeps its size") }
case "drag" where args.count == 7:
  front(pid)
  let n = numbers(args[3...])
  let corner = frame(firstWindow(app)).origin
  let from = CGPoint(x: corner.x + n[0], y: corner.y + n[1])
  mouse(.mouseMoved, from)
  mouse(.leftMouseDown, from)
  for step in 1...20 {
    let part = Double(step) / 20
    mouse(.leftMouseDragged, CGPoint(x: from.x + n[2] * part, y: from.y + n[3] * part))
  }
  mouse(.leftMouseUp, CGPoint(x: from.x + n[2], y: from.y + n[3]))
case "double" where args.count == 5:
  front(pid)
  let n = numbers(args[3...])
  let corner = frame(firstWindow(app)).origin
  let at = CGPoint(x: corner.x + n[0], y: corner.y + n[1])
  mouse(.mouseMoved, at)
  for click in 1...2 {
    mouse(.leftMouseDown, at, Int64(click))
    mouse(.leftMouseUp, at, Int64(click))
  }
case "fullscreen" where args.count == 4:
  let window = firstWindow(app)
  if AXUIElementSetAttributeValue(window, "AXFullScreen" as CFString, (args[3] == "on") as CFBoolean) != .success { fail("the window refuses") }
  for _ in 0..<50 where value(window, "AXFullScreen") as? Bool != (args[3] == "on") { usleep(100_000) }
  if value(window, "AXFullScreen") as? Bool != (args[3] == "on") { fail("nothing happened") }
case "clear":
  // Whether anything with a name lies under the window's own buttons.
  var buttons = CGRect.null
  var others: [(CGRect, String)] = []
  walk(firstWindow(app)) { element, depth in
    let kind = value(element, kAXSubroleAttribute) as? String ?? ""
    if ["AXCloseButton", "AXMinimizeButton", "AXZoomButton", "AXFullScreenButton"].contains(kind) {
      buttons = buttons.union(frame(element))
    } else if [kAXStaticTextRole, kAXButtonRole].contains(value(element, kAXRoleAttribute) as? String ?? "") {
      others.append((frame(element), describe(element, 0)))
    }
    return true
  }
  if buttons.isNull { print("the window shows no buttons"); exit(0) }
  let under = others.filter { $0.0.intersects(buttons) }
  if !under.isEmpty { fail("under the buttons at \(buttons): " + under.map { $0.1 }.joined(separator: "; ")) }
default:
  fail("unknown command \(args[1])")
}
