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
  and then stays on the shell. A folder must exist on this Mac; while the
  window shows another machine, a folder is refused. `perform` runs any
  command the command palette offers, by its title or its `[rune.keys]`
  name (`every action` lists them). A session is referred to by its `id`,
  which stays the same while it is open.

  `cargo xtask qualify` proves the dictionary on the packaged app: the app,
  opened with `--check-applescript REPORT` against a temp server, scripts
  itself (`NSAppleScript`, so no Automation prompt) and writes what each
  command answered to `applescript.json`. `cargo xtask package` checks the
  sdef with `xmllint` against Apple's DTD and with `sdp`.
- **Shortcuts.** The Shortcuts app, Spotlight and Siri offer **Run Command
  in Phux**, **New Phux Session** and **Show Phux Session**. They hand the
  window the same requests as AppleScript's `run command`, `new session`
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

## Not yet

- **More windows.** Rune can open more (`rune::open_window`), but the app
  keeps one connection, frame, services provider, AppleScript target and
  Dock menu per process.
- **Quitting during a server update.** While a server update is due,
  quitting leaves the app as it was and the download is dropped. **Restart &
  update server** moves both. Linux has already replaced the files by then.
