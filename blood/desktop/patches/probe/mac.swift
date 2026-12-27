// Acts on the app's window as a person at a Mac does. usage: mac COMMAND PID [ARGUMENT...]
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

/// Keys and clicks go to whatever is in front, which can be a person's own terminal. Only the app under test gets
/// them, unless PROBE_ANYWHERE says that the step is about other programs.
let anywhere = ProcessInfo.processInfo.environment["PROBE_ANYWHERE"] == "1"
func checkKeys() {
  if anywhere { return }
  let top = onScreen().first { $0.level == 0 }
  let front = NSWorkspace.shared.frontmostApplication
  if top?.pid != pid || front?.processIdentifier != pid { fail("no key sent: \(front?.localizedName ?? "nothing") is in front, with a window of \(top?.name ?? "nothing") on top") }
}
func checkClick(_ at: CGPoint) {
  if anywhere { return }
  // From the Dock's level up there are clear windows as large as the screen, which let clicks through.
  let below = Int(CGWindowLevelForKey(.dockWindow))
  let top = onScreen().first { $0.level >= 0 && $0.level < below && $0.frame.contains(at) }
  guard let top, top.pid == pid || top.pid == getpid() else { fail("no click sent: \(top?.name ?? "nothing") is at \(at)") }
}

/// The window's frame, from the top left of the screen.
func window() -> CGRect {
  let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
  for one in all where one[kCGWindowOwnerPID as String] as? pid_t == pid && one[kCGWindowLayer as String] as? Int == 0 {
    return CGRect(dictionaryRepresentation: one[kCGWindowBounds as String] as! CFDictionary)!
  }
  fail("no window")
}
func post(_ type: CGEventType, _ at: CGPoint, _ button: Int = 0, _ flags: CGEventFlags = [], clicks: Int = 1) {
  if type != .mouseMoved && type != .leftMouseDragged && type != .leftMouseUp { checkClick(at) }
  let event = CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: at, mouseButton: CGMouseButton(rawValue: UInt32(button))!)!
  event.flags = flags
  event.setIntegerValueField(.mouseEventButtonNumber, value: Int64(button))
  if clicks > 1 { event.setIntegerValueField(.mouseEventClickState, value: Int64(clicks)) }
  event.post(tap: .cghidEventTap)
  pause(60)
}
/// Letters as a person types them, whatever the keyboard's layout.
func type(_ text: String) {
  for letter in text {
    checkKeys()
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
  for word in words.dropLast() where word != "repeat" { flags.insert(held[word]!) }
  checkKeys()
  // One physical press, optional system repeats, then a single release.
  let presses = words.first == "repeat" ? 4 : 1
  for i in 0...presses {
    let event = CGEvent(keyboardEventSource: nil, virtualKey: codes[words.last!]!, keyDown: i < presses)!
    event.flags = flags
    if i > 0 && i < presses { event.setIntegerValueField(.keyboardEventAutorepeat, value: 1) }
    event.post(tap: .cghidEventTap)
    pause(40)
  }
}
func tap(_ at: CGPoint) {
  post(.mouseMoved, at)
  post(.leftMouseDown, at)
  post(.leftMouseUp, at)
}
/// A place in the window: 0 0 is its top left, 1 1 its bottom right.
func part(_ x: String, _ y: String) -> CGPoint {
  let frame = window()
  return CGPoint(x: frame.minX + frame.width * Double(x)!, y: frame.minY + frame.height * Double(y)!)
}
func press(_ at: CGPoint, _ times: Int) {
  post(.mouseMoved, at)
  for n in 1...times {
    post(.leftMouseDown, at, clicks: n)
    post(.leftMouseUp, at, clicks: n)
  }
}
func resize(_ width: Double, _ height: Double) {
  guard let front = attribute(AXUIElementCreateApplication(pid), kAXFocusedWindowAttribute) else { fail("no window in front") }
  var size = CGSize(width: width, height: height)
  let said = AXUIElementSetAttributeValue(front as! AXUIElement, kAXSizeAttribute as CFString, AXValueCreate(.cgSize, &size)!)
  if said != .success { fail("the window took no size: \(said.rawValue)") }
}
func place(_ x: Double, _ y: Double) {
  guard let front = attribute(AXUIElementCreateApplication(pid), kAXFocusedWindowAttribute) else { fail("no window in front") }
  var at = CGPoint(x: x, y: y)
  let said = AXUIElementSetAttributeValue(front as! AXUIElement, kAXPositionAttribute as CFString, AXValueCreate(.cgPoint, &at)!)
  if said != .success { fail("the window did not move: \(said.rawValue)") }
}
/// Holds the button from one place of the window to another, as when text is marked.
func mark(_ from: CGPoint, _ to: CGPoint) {
  post(.mouseMoved, from)
  post(.leftMouseDown, from)
  for step in 1...12 {
    let part = CGFloat(step) / 12
    post(.leftMouseDragged, CGPoint(x: from.x + (to.x - from.x) * part, y: from.y + (to.y - from.y) * part))
  }
  post(.leftMouseUp, to)
}
func spot() -> CGPoint { CGPoint(x: Double(args[3])!, y: Double(args[4])!) }
/// Where the thing is that a screen reader calls so.
func frame(of name: String) -> CGRect {
  let named: (AXUIElement) -> Bool = { element in
    [kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute].contains { attribute(element, $0) as? String == name }
  }
  guard let found = find(AXUIElementCreateApplication(pid), 40, named), let place = attribute(found, "AXFrame") else { fail("nothing called \(name)") }
  var frame = CGRect.zero
  AXValueGetValue(place as! AXValue, .cgRect, &frame)
  return frame
}
func click(_ name: String) {
  let frame = frame(of: name)
  tap(CGPoint(x: frame.midX, y: frame.midY))
}

/// A round button of the window in front, by the mouse.
func light(_ which: String) {
  guard let front = attribute(AXUIElementCreateApplication(pid), kAXFocusedWindowAttribute), let button = attribute(front as! AXUIElement, which),
    let place = attribute(button as! AXUIElement, "AXFrame") else { fail("no \(which)") }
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
/// Those of the app, in the Dock too.
func windows() -> [AXUIElement] { attribute(AXUIElementCreateApplication(pid), kAXWindowsAttribute) as? [AXUIElement] ?? [] }
func area(_ window: AXUIElement) -> String {
  var at = CGPoint.zero, size = CGSize.zero
  if let value = attribute(window, kAXPositionAttribute) { AXValueGetValue(value as! AXValue, .cgPoint, &at) }
  if let value = attribute(window, kAXSizeAttribute) { AXValueGetValue(value as! AXValue, .cgSize, &size) }
  return "\(Int(size.width)) x \(Int(size.height)) at \(Int(at.x)) \(Int(at.y))"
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

/// A window of its own beside the app's, from which something is dragged into it.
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
func drag(_ what: [String], to: CGPoint) {
  let app = NSApplication.shared
  app.setActivationPolicy(.accessory)
  let target = window(), screen = NSScreen.main!.frame
  let left = min(target.maxX + 20, screen.width - 220)
  let own = NSWindow(contentRect: NSRect(x: left, y: screen.height - target.minY - 220, width: 200, height: 200),
                     styleMask: [.borderless], backing: .buffered, defer: false)
  own.level = .floating
  own.backgroundColor = .systemBlue
  own.contentView = Source(what.map { ($0.hasPrefix("/") ? NSURL(fileURLWithPath: $0) : $0.contains("://") ? NSURL(string: $0)! : $0 as NSString) as NSPasteboardWriting })
  own.orderFrontRegardless()
  DispatchQueue.global().async {
    pause(800)
    let from = CGPoint(x: left + 100, y: target.minY + 120)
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
case "type": type(args[3])
case "chord": for one in args.dropFirst(3) { chord(one); pause(150) }
case "click": click(args[3])
case "tap": tap(spot())
case "press": press(part(args[3], args[4]), args.count > 5 ? Int(args[5])! : 1)
case "size": resize(Double(args[3])!, Double(args[4])!)
case "place": place(Double(args[3])!, Double(args[4])!)
// From before the first letter of one text to after the last of another.
case "mark":
  let from = frame(of: args[3]), to = frame(of: args[4])
  print("marks from \(from) to \(to)")
  mark(CGPoint(x: from.minX + 1, y: from.midY), CGPoint(x: to.maxX - 1, y: to.midY))
case "frame": print("\(Int(window().width)) x \(Int(window().height))")
case "red": light(kAXCloseButtonAttribute)
case "yellow": light(kAXMinimizeButtonAttribute)
case "shade": shade(args[3])
case "windows": print("windows \(windows().count)")
case "docked": print("docked \(windows().filter { attribute($0, kAXMinimizedAttribute) as? Bool == true }.count)")
case "places": print(windows().map(area).sorted().joined(separator: "\n"))
case "panels": print("panels \(onScreen().filter { $0.pid == pid && $0.level == Int(CGWindowLevelForKey(.floatingWindow)) }.count)")
case "here": print("here \(onScreen().filter { $0.pid == pid && $0.level == 0 }.count)")
// Whether a window of another program is as large as the screen.
case "fills": print("fills \(onScreen().filter { $0.pid != pid && $0.level == 0 && $0.frame.size == NSScreen.main!.frame.size }.count)")
case "prompts": for one in onScreen() where askers.contains(one.name) { print("prompt of \(one.name) \(one.frame)") }
// Whether some app keeps the keyboard from the others.
case "secure": print("secure \(IsSecureEventInputEnabled())")
case "picture":
  NSPasteboard.general.clearContents()
  NSPasteboard.general.setData(try! Data(contentsOf: URL(fileURLWithPath: args[3])), forType: .png)
case "dockmenu": dockMenu(args[3], args[4])
case "iconmenu": iconMenu(args.count > 3 ? args[3] : nil)
case "tree": for window in windows() { tree(window) }
case "menus": menus(attribute(AXUIElementCreateApplication(pid), kAXMenuBarAttribute) as! AXUIElement, 0)
case "drag": drag(Array(args.dropFirst(5)), to: part(args[3], args[4]))
default: fail("no command \(args[1])")
}
