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
- **Dock menu.** **New Tab**, **New Session** and your sessions, or
  **Open Inbox** when there are none.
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

- **More windows.** Rune can open more (`rune::open_window`), but the app
  keeps one connection, frame, services provider, AppleScript target and
  Dock menu per process.
- **Shortcuts actions.** App Intents are Swift types whose metadata Xcode
  generates at build time, and this app is built by Cargo alone. AppleScript
  covers scripting until then.
- **Quitting during a server update.** While a server update is due,
  quitting leaves the app as it was and the download is dropped. **Restart &
  update server** moves both. Linux has already replaced the files by then.
