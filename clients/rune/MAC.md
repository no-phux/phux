# phux on the Mac

What the desktop app does with macOS beyond its windows. Everything here
needs the packaged app (`cargo xtask package`): it is declared in the
bundle's `Info.plist`.

- **More windows.** ⌘N (**File › New Window**, or the Dock menu) opens
  another window on the same machine as the one in front, a step down and
  right of it, with a new session; ⌘⇧N starts a new session in the window
  you're in. Each window has its own connection, session, tabs and focus,
  and **Window** lists them all. What the system hands the app (Open With,
  services, the Dock menu, AppleScript) goes to the window in front. The
  first window keeps its frame for the next launch, checks for updates and
  posts the notifications (other windows still toast a note); closing it
  while another is open only hides it, and the app quits with its last
  window unless the quick terminal's chord is on.
  Settings changed in one window reach the others at the next launch.
- **Open With and the Dock icon.** Finder's **Open With**, a folder dropped
  on the Dock icon and `open -a "Phux Rune" DIR` open a new tab at that
  folder; a file opens one at its folder.
- **Dropped folders.** A folder dragged from Finder onto the title bar or
  the tab row opens a new tab at it, with one tab as with many, and onto the
  sidebar's sessions a new session named after it; a file opens at its
  folder. Dropped on a pane, it pastes the path, as
  in Terminal. A window showing another machine takes no folder drops: the
  folder is on this Mac.
- **Services.** Finder's services menu has **New phux Tab at Folder**
  and **New phux Session at Folder**, which starts a session named after the
  folder (`-2`, `-3` added while that name is taken).
- **Menu bar.** File, Edit, View, Terminal, Window and Help hold every
  command in groups, each with the chord `[rune.keys]` gives it now; a chord
  you rebind shows its new keys, and one set to `"none"` shows none. Find is
  under Edit. Toggles say what they will do (**Show Sidebar**, **Exit Full
  Screen**), Zoom Pane and Lock Tab are checked while on, and a command with
  nothing to act on is greyed out.
- **Full screen.** A window closed full screen or zoomed reopens that way, on
  the display it was on, unless `new-window-screen` names another one.
  Leaving full screen returns to its last ordinary size.
- **Open at login.** Settings → Notifications → **Open at login** registers
  the app with System Settings → General → Login Items, so the quick
  terminal's chord, notifications and the Dock's count work from boot. The
  system owns the choice: when it waits for your approval the row says so
  and opens Login Items, and it reads the system again each time Settings
  shows or the window comes back, so an approval given there shows at once.
  A build outside the app bundle can't register.
- **Quick terminal privacy.** Screen sharing, recordings and screenshots
  leave the quick terminal out (`[rune] quick-terminal-private`, on by
  default; Settings → Terminal). This is the system's best effort, not a
  guarantee against every capture tool.
- **Secure keyboard entry at password prompts.** While the pane in front
  waits on a password (`sudo`, `ssh`, `read -s`: echo off in line mode, as
  the server reads the pane's tty), macOS stops other apps reading the
  keyboard, and a lock marked **Secure input** sits on the pane. It lets go
  when the prompt ends, the window loses focus, or the pane closes; a
  full-screen program that turns echo off never counts. Settings → Terminal
  (`[rune] secure-input`, on by default) turns it off.
- **Dock menu.** **New Window**, **New Tab**, **New Session** and the front
  window's sessions, or **Open Inbox** when there are none.
- **Menu bar icon.** Settings → Notifications → **Show in menu bar**
  (`[rune] menu-bar-icon`, off by default) puts a prompt glyph in the menu
  bar with how many things wait on you beside it. Its menu lists them (a
  pick goes there), then your sessions, **New Session** and **Show phux**.
  While it is up, closing the window keeps the app running, so the icon
  stays; **Show phux** or the Dock brings the window back.
- **Actionable notifications.** A held action's notification has
  **Approve** and **Deny**; an agent's typed question has **Reply**, whose
  text goes to that question through the stale-question gate. Neither
  brings the window forward; a plain click does.
- **Attention.** A blocked agent bounces the Dock icon until you look
  (critical), a failed command bounces it once; `[rune.activity]` turns
  each status's notification, Dock count, bounce and sound on or off
  ([config](../../docs/config.md#program-activity)).
- **AppleScript.** Script Editor's **Open Dictionary** lists phux's
  sessions and actions, and four commands:

  ```applescript
  tell application "Phux Rune"
      set review to new session named "review" at POSIX file "/path/to/project"
      run command "make test" at POSIX file "/path/to/project"
      perform "Split Right"
      name of every session
      count sessions
      name of current session
      show review
      perform action id "toggle-sidebar"
  end tell
  ```

  `new session` returns once the server lists the session, so the script
  can use it straight away; `run command` returns the session that holds
  its tab. `run command` opens a tab that runs the line in your login shell
  and then stays on the shell. Each acts in the window in front. A folder
  must exist on this Mac; while that window shows another machine, a
  folder is refused. `perform` runs any command the command palette
  offers, by its title or its `[rune.keys]` name (`every action` lists
  them). A session is referred to by its `id`, which stays the same while
  it is open.

  `cargo xtask qualify` proves the dictionary on the packaged app: the app,
  opened with `--check-applescript REPORT` against a temp server, scripts
  itself (`NSAppleScript`, so no Automation prompt) and writes what each
  command answered to `applescript.json`. `cargo xtask package` checks the
  sdef with `xmllint` against Apple's DTD and with `sdp`.
- **Shortcuts.** The Shortcuts app, Spotlight and Siri offer **Run Command
  in Phux**, **New Phux Session** and **Show Phux Session**. They hand the
  window in front the same requests as AppleScript's `run command`, `new session`
  and `show`, with the same checks, and Run Command and New Session return
  the session's name. `cargo xtask package` compiles
  `macos/Intents/PhuxIntents.swift` into the app's executable and writes
  the App Intents metadata (`Contents/Resources/Metadata.appintents`) with
  `appintentsmetadataprocessor`, as Xcode would; a Cargo-only build has no
  actions.
- **Privacy prompts.** Programs in a terminal inherit the app's privacy
  identity, so macOS asks on phux's behalf when one wants the camera, the
  microphone, contacts, location or another protected resource. The prompt
  says a program in a phux terminal asked, and that phux itself does not use
  it.
- **Accent colour.** Settings → **Use the system accent colour**
  (`[rune] system-accent = true`) tints buttons, switches and focus rings
  with the accent picked in System Settings. Off by default.
- **Trackpad and wheel.** Pinch to zoom a pane, double-tap with two fingers,
  swipe the sidebar in from its edge, and eased wheel notches with a
  draggable history rail: [Pointer, wheel and trackpad](./POINTER.md).
- **Display P3.** Settings → Terminal → **Display P3 colors**
  (`[rune] display-p3 = true`) reads theme and program colours as Display
  P3, as Ghostty's `window-colorspace = display-p3` does, on a wide-colour
  window: on a P3 display the ANSI colours are more saturated. The window's
  colour space is fixed as it opens, so it applies at the next launch. The
  chrome keeps its sRGB tokens; a wide-colour window blends them in linear
  light. Off by default.
- **Increase Contrast.** With Accessibility → Display → Increase contrast
  on, terminal text is held to 4.5:1 against its background
  (`[rune] minimum-contrast` raises it further).

## Not yet

- **Moving a tab to another window.** Each window shows its own sessions;
  a tab can't be dragged out to a window of its own or into another one.
- **Quitting during a server update.** While a server update is due,
  quitting leaves the app as it was and the download is dropped. **Restart &
  update server** moves both. Linux has already replaced the files by then.
