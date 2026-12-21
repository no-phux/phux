# The phux app

The desktop app uses [Rune](https://github.com/anomalyco/rune) to display
the same sessions you use in a terminal or [on a phone](./MOBILE.md).

## Install

```sh
curl -fsSL https://phux.sh/install | sh -s -- --app
```

See [system requirements and install paths](../../docs/install.md#desktop-app).
The installer adds the CLI if missing. Set `PHUX_REQUIRE_SIGNATURE=1`
on the installer to require a signed checksum. [App updates](./UPDATES.md)
always require a signature.

- **macOS:** Open **Phux.app**. For a manual install, download the disk
  image from [phux.sh](https://phux.sh) and drag the app to Applications.
- **Linux:** Launch from the menu or run `phux-rune`. See
  [Linux support](./LINUX.md) for Wayland and input methods.

## First steps

The app finds `phux` (`--phux`, `PHUX_BIN`, `~/.local/bin`,
`/opt/homebrew/bin`, `/usr/local/bin`, `~/.cargo/bin`, then `PATH`), starts or
reuses the server, and attaches the session used last. The first time, a short
guide walks through the look, your agents and the keys; **Get Started** in the
command palette opens it again.

- [Getting started](../../docs/getting-started.md#in-the-desktop-app): tabs,
  splits, the palette and what needs you.
- [Desktop app shortcuts](../../docs/reference/app-keys.md): every command,
  its keys and the `[rune.keys]` name.
- [What the app does](./GUIDE.md#what-it-does): every feature, logs and the
  mouse.
- [On the Mac](./MAC.md): Open With, services, the Dock, menu bar,
  notification replies, AppleScript, Shortcuts and privacy prompts.

## Known gaps

- The app offers no way to label one pane; `phux rename PANE NAME` does.
- Plugin sections and widgets are desktop only: the phone form's sessions
  sheet and status draw neither. Widget kinds other than `exec` and `text` (a
  clock, the tab list) stay the terminal UI's, since the app draws its own.
  Plugin profiles launch only when they declare panes, not agents or events.
- Custom themes come from Ghostty, iTerm, OpenCode and Omarchy files. A chosen
  cursor shape beats the program's. Find covers the history the app has
  loaded, not the server's whole scrollback.
- A question raised through a hook before the app connected has no text to
  show (the server keeps only that one is pending); its card opens the
  terminal instead. Title-sentinel asks always show.
- The ACP host supports permission requests and Cursor's explicit ask/plan
  extensions, not optional form elicitation. The generic structured-form
  renderer and its controlled captures do not advertise that capability.
- Screen readers get no selection or scrollback; phone VoiceOver is
  simulator-only ([more](ACCESSIBILITY.md), [phone](MOBILE_GAPS.md)).
- A GIF with no loop extension loops in a typed document instead of playing
  once: `image` reads it as an infinite loop and the app trusts it.
- On Wayland there is no middle-click paste, and only sway is checked; see
  [Linux qualification](LINUX.md).
- The update check draws off-screen, so a build that fails only when opening
  a real app window can still install.
- Moving a tab to another app window: see [MAC.md](./MAC.md#not-yet).

## Develop

[DEVELOP.md](./DEVELOP.md) covers running against a dev server, headless
tooling, packaging and checks.
