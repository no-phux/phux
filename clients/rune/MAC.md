# phux on the Mac

What the desktop app does with macOS beyond its window. Everything here
needs the packaged app (`cargo xtask package`): it is declared in the
bundle's `Info.plist`.

- **Open With and the Dock icon.** Finder's **Open With**, a folder dropped
  on the Dock icon and `open -a "Phux Rune" DIR` open a new tab at that
  folder; a file opens one at its folder.
- **Services.** Finder's services menu has **New phux Terminal at Folder**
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
- **Dock menu.** **New Tab**, **New Session** and your sessions, or
  **Open Inbox** when there are none.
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
- **AppleScript.** Script Editor's **Open Dictionary** lists three commands:

  ```applescript
  tell application "Phux Rune"
      run command "make test" at POSIX file "/path/to/project"
      new session named "review" at POSIX file "/path/to/project"
      show "review"
  end tell
  ```

  `run command` opens a tab that runs the line in your login shell and then
  stays on the shell. A folder must exist on this Mac; while the window shows
  another machine, a folder is refused.
- **Privacy prompts.** Programs in a terminal inherit the app's privacy
  identity, so macOS asks on phux's behalf when one wants the camera, the
  microphone, contacts, location or another protected resource. The prompt
  says a program in a phux terminal asked, and that phux itself does not use
  it.
- **Accent colour.** Settings → **Use the system accent colour**
  (`[rune] system-accent = true`) tints buttons, switches and focus rings
  with the accent picked in System Settings. Off by default.

## Not yet

- **More windows.** Rune can open more (`rune::open_window`), but the app
  keeps one connection, frame, services provider, AppleScript target and
  Dock menu per process.
- **Shortcuts actions.** App Intents are Swift types whose metadata Xcode
  generates at build time, and this app is built by Cargo alone. AppleScript
  covers scripting until then.
- **Quitting during a server update.** While a server update is due,
  quitting leaves the app as it was and the download is dropped. **Restart &
  update server** moves both. Linux has already replaced the files by then.
