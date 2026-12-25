// Acts on the probe's window as a person at a Mac does. usage: mac COMMAND PID [ARGUMENT...]
import AppKit
import ApplicationServices
import Carbon

let args = CommandLine.arguments
let pid = pid_t(args[2])!

func fail(_ said: String) -> Never {
  FileHandle.standardError.write(Data((said + "\n").utf8))
  exit(1)
}
func pause(_ ms: UInt32) { usleep(ms * 1000) }

/// The window's frame, from the top left of the screen.
func window() -> CGRect {
  let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
  for one in all where one[kCGWindowOwnerPID as String] as? pid_t == pid && one[kCGWindowLayer as String] as? Int == 0 {
    return CGRect(dictionaryRepresentation: one[kCGWindowBounds as String] as! CFDictionary)!
  }
  fail("no window")
}
func post(_ type: CGEventType, _ at: CGPoint, _ button: Int = 0, _ flags: CGEventFlags = []) {
  let event = CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: at, mouseButton: CGMouseButton(rawValue: UInt32(button))!)!
  event.flags = flags
  event.setIntegerValueField(.mouseEventButtonNumber, value: Int64(button))
  event.post(tap: .cghidEventTap)
  pause(60)
}
func kinds(_ button: Int) -> (CGEventType, CGEventType, CGEventType) {
  switch button {
  case 0: return (.leftMouseDown, .leftMouseDragged, .leftMouseUp)
  case 1: return (.rightMouseDown, .rightMouseDragged, .rightMouseUp)
  default: return (.otherMouseDown, .otherMouseDragged, .otherMouseUp)
  }
}

func mouse() {
  let frame = window()
  let from = CGPoint(x: frame.minX + 100, y: frame.minY + 150), to = CGPoint(x: from.x + 80, y: from.y + 40)
  post(.mouseMoved, from)
  for button in 0..<5 {
    let (down, _, up) = kinds(button)
    post(down, from, button)
    post(up, from, button)
  }
  let (down, drag, up) = kinds(1)
  post(down, from, 1, .maskShift)
  post(drag, to, 1, .maskShift)
  post(up, to, 1, .maskShift)
  let scroll = CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2, wheel1: -12, wheel2: 7, wheel3: 0)!
  scroll.location = from
  scroll.flags = [] // or it has the Shift of the drag before it
  scroll.post(tap: .cghidEventTap)
}

func key(_ name: String, _ flags: CGEventFlags) {
  let codes: [String: CGKeyCode] = ["t": 17, "b": 11, "o": 31, "n": 45, "return": 36, "escape": 53, "comma": 43, "right": 124, "u": 32, "e": 14, "l": 37, "k": 40]
  for down in [true, false] {
    let event = CGEvent(keyboardEventSource: nil, virtualKey: codes[name]!, keyDown: down)!
    event.flags = flags
    event.post(tap: .cghidEventTap)
    pause(40)
  }
}

/// Letters as a person types them, whatever the keyboard's layout.
func type(_ text: String) {
  for letter in text {
    let units = Array(String(letter).utf16)
    for down in [true, false] {
      let event = CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: down)!
      event.flags = []
      event.keyboardSetUnicodeString(stringLength: units.count, unicodeString: units)
      event.post(tap: .cghidEventTap)
      pause(8)
    }
  }
}
let codes: [String: CGKeyCode] = [
  "a": 0, "s": 1, "d": 2, "f": 3, "g": 5, "z": 6, "c": 8, "v": 9, "b": 11, "q": 12, "w": 13, "r": 15, "y": 16, "t": 17, "]": 30, "o": 31, "[": 33,
  "j": 38, "k": 40, ",": 43, "/": 44, "n": 45, "return": 36, "tab": 48, "escape": 53, "left": 123, "right": 124, "down": 125, "up": 126, "`": 50,
  "h": 4, "x": 7, "e": 14, "i": 34, "l": 37, "m": 46, "p": 35, "u": 32, "space": 49, "backslash": 42, "backspace": 51,
  "f1": 122, "f5": 96, "f10": 109, "f12": 111, "home": 115, "end": 119, "pageup": 116, "pagedown": 121, "delete": 117,
]
/// `cmd-shift-d`
func chord(_ name: String) {
  let words = name.split(separator: "-").map(String.init)
  let held: [String: CGEventFlags] = ["cmd": .maskCommand, "shift": .maskShift, "alt": .maskAlternate, "ctrl": .maskControl]
  var flags: CGEventFlags = []
  for word in words.dropLast() { flags.insert(held[word]!) }
  for down in [true, false] {
    let event = CGEvent(keyboardEventSource: nil, virtualKey: codes[words.last!]!, keyDown: down)!
    event.flags = flags
    event.post(tap: .cghidEventTap)
    pause(40)
  }
}
/// Turns the wheel over a point of the screen, up for more than 0 lines.
func wheel(_ at: CGPoint, _ lines: Int32) {
  post(.mouseMoved, at)
  let turn = CGEvent(scrollWheelEvent2Source: nil, units: .line, wheelCount: 1, wheel1: lines, wheel2: 0, wheel3: 0)!
  turn.location = at
  turn.post(tap: .cghidEventTap)
}
func tap(_ at: CGPoint) {
  post(.mouseMoved, at)
  post(.leftMouseDown, at)
  post(.leftMouseUp, at)
}
func spot() -> CGPoint { CGPoint(x: Double(args[3])!, y: Double(args[4])!) }
/// A click on the middle of what a screen reader calls so.
func click(_ name: String) {
  let named: (AXUIElement) -> Bool = { element in
    [kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute].contains { attribute(element, $0) as? String == name }
  }
  guard let found = find(AXUIElementCreateApplication(pid), 40, named), let place = attribute(found, "AXFrame") else { fail("nothing called \(name)") }
  var frame = CGRect.zero
  AXValueGetValue(place as! AXValue, .cgRect, &frame)
  tap(CGPoint(x: frame.midX, y: frame.midY))
}

/// The close button of the window in front, by the mouse.
func red() {
  guard let front = attribute(AXUIElementCreateApplication(pid), kAXFocusedWindowAttribute), let button = attribute(front as! AXUIElement, kAXCloseButtonAttribute),
    let place = attribute(button as! AXUIElement, "AXFrame") else { fail("no close button") }
  var frame = CGRect.zero
  AXValueGetValue(place as! AXValue, .cgRect, &frame)
  tap(CGPoint(x: frame.midX, y: frame.midY))
}
/// Every window that is on the screen in this space: whose it is, at which level, and where.
func onScreen() -> [(pid: pid_t, name: String, level: Int, frame: CGRect)] {
  (CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]).map { one in
    (one[kCGWindowOwnerPID as String] as! pid_t, one[kCGWindowOwnerName as String] as? String ?? "", one[kCGWindowLayer as String] as! Int,
      CGRect(dictionaryRepresentation: one[kCGWindowBounds as String] as! CFDictionary)!)
  }
}
/// The programs that ask a person for a right or a password.
let askers = ["UserNotificationCenter", "universalAccessAuthWarn", "SecurityAgent", "CoreServicesUIAgent", "System Settings", "tccd"]
/// How bright the middle of the window is, from 0 to 255, in a picture of the screen.
func shade(_ path: String) {
  guard let image = NSBitmapImageRep(data: (try? Data(contentsOf: URL(fileURLWithPath: path))) ?? Data()) else { fail("no picture") }
  let frame = window(), scale = Double(image.pixelsWide) / Double(CGDisplayBounds(CGMainDisplayID()).width)
  let lights = (0..<100).compactMap { image.colorAt(x: Int((frame.minX + 260 + Double($0) * 3) * scale), y: Int((frame.maxY - 30) * scale))?.usingColorSpace(.sRGB)?.greenComponent }
  let middle = lights.sorted()[lights.count / 2] * 255
  print("shade \(middle > 128 ? "light" : "dark") \(Int(middle))")
}

func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
  var value: CFTypeRef?
  return AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success ? value : nil
}
/// Presses the button named `title` as a screen reader does.
func press(_ title: String, in element: AXUIElement) -> Bool {
  for child in attribute(element, kAXChildrenAttribute) as? [AXUIElement] ?? [] {
    let names = [kAXTitleAttribute, kAXDescriptionAttribute].map { attribute(child, $0) as? String }
    if attribute(child, kAXRoleAttribute) as? String == kAXButtonRole && names.contains(title) {
      print("AXPress said \(AXUIElementPerformAction(child, kAXPressAction as CFString).rawValue)")
      return true
    }
    if press(title, in: child) { return true }
  }
  return false
}
/// What a screen reader finds in the window: each thing with what it is in, and whether it is alone there.
func tree(_ element: AXUIElement) {
  let children = attribute(element, kAXChildrenAttribute) as? [AXUIElement] ?? []
  for child in children {
    let said = [kAXTitleAttribute, kAXValueAttribute, kAXDescriptionAttribute].compactMap { attribute(child, $0) as? String }
    let name = said.first { !$0.isEmpty } ?? ""
    let roles = [child, element].map { attribute($0, kAXRoleAttribute) as? String ?? "?" }
    print("found \(roles[0]) '\(name)' alone=\(children.count == 1) in \(roles[1])")
    tree(child)
  }
}
/// Every element of what the system shows as notices, with what can be done to it.
func notices(_ element: AXUIElement, _ visit: (AXUIElement, String, [String]) -> Bool) -> Bool {
  for child in attribute(element, kAXChildrenAttribute) as? [AXUIElement] ?? [] {
    var names: CFArray?
    AXUIElementCopyActionNames(child, &names)
    let texts = [kAXTitleAttribute, kAXValueAttribute, kAXDescriptionAttribute].compactMap { attribute(child, $0) as? String }
    if visit(child, texts.filter { !$0.isEmpty }.joined(separator: " | "), names as? [String] ?? []) || notices(child, visit) { return true }
  }
  return false
}
/// Prints them, or does what is called `wanted`: a button, or an action of the notice.
/// Presses that button of a notice, within ten seconds. `text` is said when the notice shows it.
func answer(_ wanted: String, _ text: String?) {
  var shown = text == nil
  for _ in 0..<50 {
    // It may come up between the two looks, so its button waits for its text.
    if !shown, let text, notices(shower(), { _, said, _ in said.contains(text) }) { print("shown \(text)"); shown = true }
    if shown && notice(wanted) { return }
    pause(200)
  }
  fail("no notice with \(wanted)")
}
func shower() -> AXUIElement {
  AXUIElementCreateApplication(NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.notificationcenterui").first?.processIdentifier ?? 0)
}
func notice(_ wanted: String?) -> Bool {
  guard let shower = NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.notificationcenterui").first else { return false }
  return notices(AXUIElementCreateApplication(shower.processIdentifier)) { element, text, actions in
    guard let wanted else {
      print("notice \(text) actions=\(actions.map { $0.replacingOccurrences(of: "\n", with: ";") })")
      return false
    }
    let action = actions.first { $0.hasPrefix("Name:\(wanted)\n") } ?? (text == wanted ? kAXPressAction : nil)
    guard let action else { return false }
    print("\(wanted) said \(AXUIElementPerformAction(element, action as CFString).rawValue)")
    return true
  }
}
func role(_ element: AXUIElement) -> String { attribute(element, kAXRoleAttribute) as? String ?? "" }
func find(_ element: AXUIElement, _ depth: Int = 6, _ right: (AXUIElement) -> Bool) -> AXUIElement? {
  if right(element) { return element }
  if depth == 0 { return nil }
  for child in attribute(element, kAXChildrenAttribute) as? [AXUIElement] ?? [] { if let found = find(child, depth - 1, right) { return found } }
  return nil
}
/// Opens the menu of `owner` as a person does, and picks `title` in it.
func pick(_ title: String, from owner: AXUIElement, by action: String) {
  // Opening a menu keeps the app busy until it closes, so this call does not come back in time.
  DispatchQueue.global().async { AXUIElementPerformAction(owner, action as CFString) }
  for _ in 0..<30 {
    pause(200)
    guard let item = find(owner, 6, { role($0) == kAXMenuItemRole && attribute($0, kAXTitleAttribute) as? String == title }) else { continue }
    print("picked \(title): \(AXUIElementPerformAction(item, kAXPressAction as CFString).rawValue)")
    // Until the menu is gone it takes the clicks.
    for _ in 0..<20 where find(owner, 6, { role($0) == kAXMenuItemRole && attribute($0, "AXFrame") != nil && attribute($0, kAXTitleAttribute) as? String == title }) != nil { pause(100) }
    return
  }
  fail("no \(title) in the menu")
}
func dockMenu(_ app: String, _ title: String) {
  guard let dock = NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.dock").first else { fail("no Dock") }
  guard let picture = find(AXUIElementCreateApplication(dock.processIdentifier), 4, { role($0) == "AXDockItem" && attribute($0, kAXTitleAttribute) as? String == app }) else { fail("no \(app) in the Dock") }
  pick(title, from: picture, by: kAXShowMenuAction)
}
/// Without a title the menu stays open, for a picture, and what is in it is printed.
func iconMenu(_ title: String?) {
  guard let bar = attribute(AXUIElementCreateApplication(pid), "AXExtrasMenuBar") else { fail("no icon in the menu bar") }
  guard let icon = (attribute(bar as! AXUIElement, kAXChildrenAttribute) as? [AXUIElement])?.first else { fail("nothing in it") }
  print("icon \(attribute(icon, kAXTitleAttribute) as? String ?? "") \(attribute(icon, kAXDescriptionAttribute) as? String ?? "")")
  if let title { pick(title, from: icon, by: kAXPressAction); return }
  DispatchQueue.global().async { AXUIElementPerformAction(icon, kAXPressAction as CFString) }
  pause(1000)
  menus(icon, 0)
}
func menus(_ element: AXUIElement, _ depth: Int) {
  for child in attribute(element, kAXChildrenAttribute) as? [AXUIElement] ?? [] {
    let title = attribute(child, kAXTitleAttribute) as? String ?? ""
    let key = attribute(child, kAXMenuItemCmdCharAttribute) as? String ?? ""
    let role = attribute(child, kAXRoleAttribute) as? String ?? ""
    if role != kAXMenuRole { print(String(repeating: "  ", count: depth) + "\(title.isEmpty ? "-" : title) \(key)") }
    menus(child, role == kAXMenuRole ? depth : depth + 1)
  }
}

/// A window of its own beside the probe's, from which something is dragged into it.
final class Source: NSView, NSDraggingSource {
  let items: [NSPasteboardWriting]
  init(_ items: [NSPasteboardWriting]) { self.items = items; super.init(frame: NSRect(x: 0, y: 0, width: 200, height: 200)) }
  required init?(coder: NSCoder) { nil }
  func draggingSession(_: NSDraggingSession, sourceOperationMaskFor _: NSDraggingContext) -> NSDragOperation { .copy }
  func draggingSession(_: NSDraggingSession, endedAt _: NSPoint, operation: NSDragOperation) {
    print("the drag ended with operation \(operation.rawValue)")
    exit(operation == .copy ? 0 : 1)
  }
  override func acceptsFirstMouse(for _: NSEvent?) -> Bool { true }
  override func mouseDown(with _: NSEvent) {}
  override func mouseDragged(with event: NSEvent) {
    beginDraggingSession(with: items.map { item in
      let one = NSDraggingItem(pasteboardWriter: item)
      one.setDraggingFrame(bounds.insetBy(dx: 80, dy: 80), contents: nil)
      return one
    }, event: event, source: self)
  }
}
func drag(_ what: [String]) {
  let app = NSApplication.shared
  app.setActivationPolicy(.accessory)
  let target = window(), screen = NSScreen.main!.frame
  let own = NSWindow(contentRect: NSRect(x: target.maxX + 20, y: screen.height - target.minY - 220, width: 200, height: 200),
                     styleMask: [.borderless], backing: .buffered, defer: false)
  own.level = .floating
  own.backgroundColor = .systemBlue
  own.contentView = Source(what.map { ($0.hasPrefix("/") ? NSURL(fileURLWithPath: $0) : $0.contains("://") ? NSURL(string: $0)! : $0 as NSString) as NSPasteboardWriting })
  own.orderFrontRegardless()
  DispatchQueue.global().async {
    pause(800)
    let from = CGPoint(x: target.maxX + 120, y: target.minY + 120), to = CGPoint(x: target.minX + 200, y: target.minY + 200)
    post(.mouseMoved, from)
    post(.leftMouseDown, from)
    for step in 1...20 {
      let part = CGFloat(step) / 20
      post(.leftMouseDragged, CGPoint(x: from.x + (to.x - from.x) * part, y: from.y + (to.y - from.y) * part))
    }
    pause(300)
    post(.leftMouseUp, to)
    pause(4000)
    fail("the drag did not end")
  }
  app.run()
}

switch args[1] {
case "mouse": mouse()
case "type": type(args[3])
case "chord": for one in args.dropFirst(3) { chord(one); pause(150) }
case "click": click(args[3])
case "tap": tap(spot())
case "red": red()
case "shade": shade(args[3])
case "windows": print("windows \((attribute(AXUIElementCreateApplication(pid), kAXWindowsAttribute) as? [AXUIElement] ?? []).count)")
case "panels": print("panels \(onScreen().filter { $0.pid == pid && $0.level == Int(CGWindowLevelForKey(.floatingWindow)) }.count)")
case "here": print("here \(onScreen().filter { $0.pid == pid && $0.level == 0 }.count)")
// Whether a window of another program is as large as the screen.
case "fills": print("fills \(onScreen().filter { $0.pid != pid && $0.level == 0 && $0.frame.size == NSScreen.main!.frame.size }.count)")
case "prompts": for one in onScreen() where askers.contains(one.name) { print("prompt of \(one.name) \(one.frame)") }
case "wheel": wheel(spot(), Int32(args[5])!)
// Whether some app keeps the keyboard from the others.
case "secure": print("secure \(IsSecureEventInputEnabled())")
case "picture":
  NSPasteboard.general.clearContents()
  NSPasteboard.general.setData(try! Data(contentsOf: URL(fileURLWithPath: args[3])), forType: .png)
case "key": key(args[3], args.contains("plain") ? [] : args.contains("shift") ? [.maskCommand, .maskShift] : args.contains("option") ? .maskAlternate : .maskCommand)
// `dock` puts the window into the Dock or takes it out, `full` does the same with full screen.
case "dock", "full":
  let windows = attribute(AXUIElementCreateApplication(pid), kAXWindowsAttribute) as? [AXUIElement] ?? []
  let name = args[1] == "dock" ? kAXMinimizedAttribute : "AXFullScreen"
  let set = windows.map { AXUIElementSetAttributeValue($0, name as CFString, args[3] == "in" ? kCFBooleanTrue : kCFBooleanFalse) }
  if set.isEmpty || set.contains(where: { $0 != .success }) { fail("\(name): \(set.map(\.rawValue))") }
case "dockmenu": dockMenu(args[3], args[4])
case "iconmenu": iconMenu(args.count > 3 ? args[3] : nil)
case "front": print("front \(NSWorkspace.shared.frontmostApplication?.processIdentifier == pid)")
case "away":
  let windows = attribute(AXUIElementCreateApplication(pid), kAXWindowsAttribute) as? [AXUIElement] ?? []
  print("away \(windows.filter { attribute($0, kAXMinimizedAttribute) as? Bool == true }.count)")
case "press": if !press(args[3], in: AXUIElementCreateApplication(pid)) { fail("no button \(args[3])") }
case "tree": for window in attribute(AXUIElementCreateApplication(pid), kAXWindowsAttribute) as? [AXUIElement] ?? [] { tree(window) }
case "notices": _ = notice(nil)
case "notice": answer(args[3], args.count > 4 ? args[4] : nil)
case "menus": menus(attribute(AXUIElementCreateApplication(pid), kAXMenuBarAttribute) as! AXUIElement, 0)
case "drag": drag(Array(args.dropFirst(3)))
case "service":
  let board = NSPasteboard(name: .init("phux-probe"))
  board.clearContents()
  board.writeObjects([NSURL(fileURLWithPath: args[4])])
  NSUpdateDynamicServices()
  // The system reads the list of services after the app is known, and says nothing when it has.
  for _ in 0..<20 { if NSPerformService(args[3], board) { exit(0) }; pause(500) }
  fail("no service \(args[3])")
default: fail("no command \(args[1])")
}
