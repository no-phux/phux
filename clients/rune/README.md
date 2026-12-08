# phux on Rune

The phux desktop client, built on [Rune](https://github.com/anomalyco/rune), a
native GPU UI framework (wgpu, winit), over the same persistent server and
shared client runtime as the terminal UI. The same app runs a phone form
([MOBILE.md](./MOBILE.md)).

It replaced the GPUI desktop, which was retired after Desktop 0.62.0; its
last source is the `desktop-v0.62.0` tag. It is young: expect rough edges,
and keep the terminal UI at hand.

## Install

```sh
curl -fsSL https://phux.sh/install | sh -s -- --rune
```

This checks the archive's SHA-256, installs the phux CLI if you have none, and
puts **Phux Rune.app** in Applications, or on Linux the app in
`~/.local/share/phux-rune` with a menu entry and a `phux-rune` command. The
release signature is verified only with `minisign` on your `PATH`; without it
the digest comes from the unsigned feed, and `PHUX_REQUIRE_SIGNATURE=1` refuses
to go on ([Install](../../docs/install.md)). The app's own updates always
require the signature.

Or download the newest `rune-v*` release from
[Releases](https://github.com/no-phux/phux/releases?q=rune-v&expanded=true):

- **macOS (Apple silicon)**: `phux-rune-VERSION-macos-arm64.dmg` (from
  0.1.0; [phux.sh](https://phux.sh)'s **Download for Mac** links it). Open it
  and drag **Phux Rune.app** to Applications. The
  `phux-rune-VERSION-macos-arm64.zip` beside it is the updater's archive:
  unzip it and move the app to Applications. From 0.1.0-alpha.3 the app is
  Developer ID signed, Apple-notarized and stapled; earlier alphas were ad-hoc
  signed and Gatekeeper refuses them.
- **Linux**: `phux-rune-VERSION-linux-x86_64.tar.gz`, or
  `phux-rune-VERSION-linux-aarch64.tar.gz` on arm64, then run `phux-rune`.

Check an archive against its `.sha256` before opening it.

It needs macOS 14 on Apple silicon, or x86_64 or arm64 Linux with glibc 2.39
(Ubuntu 24.04 or newer), Vulkan and `libxkbcommon-x11`.

**Wayland is checked on one compositor.** See [Linux qualification](LINUX.md)
for the tested input methods, compositor limits and temporary cursor fix.

The app needs the phux CLI. When none is found it offers **Install phux**, which runs the
same installer as `curl -fsSL https://phux.sh/install | sh` (CLI in `~/.local/bin`, phux
Server.app on macOS, a PATH line in the shell profile) and then connects.
From 0.1.0-alpha.6 it updates itself; earlier alphas need this one download.

## First steps

The app finds `phux` (`--phux`, `PHUX_BIN`, `~/.local/bin`,
`/opt/homebrew/bin`, `/usr/local/bin`, `~/.cargo/bin`, then `PATH`), starts or
reuses the server, and attaches the session you used last. The first time, a
short guide walks through the look, your agents and the keys; **Get started**
in the command palette opens it again.

- [Getting started](../../docs/getting-started.md#in-the-desktop-app): the
  keys for tabs, splits, the palette and what needs you.
- [Desktop app shortcuts](../../docs/reference/app-keys.md): every command
  and its keys, and the names `[rune.keys]` rebinds them by.
- [What Phux Rune does](./GUIDE.md#what-it-does): every feature, the logs
  it keeps, and the mouse.
- [On the Mac](./MAC.md): Open With, services, the Dock, the menu bar,
  notification replies, AppleScript, Shortcuts and privacy prompts.

## Known gaps

- The server has no call to rename a single pane.
- Plugin sections and widgets are desktop only: the phone form's sessions
  sheet and status draw neither. Plugin `[[panes]]` are not offered yet, and
  widget kinds other than `exec` and `text` (a clock, the tab list) stay the
  terminal UI's, since Rune draws its own.
- Custom themes come from Ghostty, iTerm and Omarchy files. A chosen cursor
  shape beats the program's. Find covers the history the app has loaded,
  not the server's whole scrollback.
- A question raised through a hook before the app connected has no text
  to show (the server keeps only that one is pending); its card opens the
  terminal instead. Title-sentinel asks always show.
- The ACP host supports permission requests and Cursor's explicit ask/plan
  extensions, not optional form elicitation. The generic structured-form
  renderer and its controlled captures do not advertise that provider capability.
- Screen readers get no selection or scrollback; phone VoiceOver:
  simulator only ([more](ACCESSIBILITY.md), [phone](MOBILE_GAPS.md)).
- A GIF with no loop extension loops in a typed document instead of
  playing once: `image` reads it as an infinite loop, and Rune trusts it.
- On Wayland there is no middle-click paste, and only sway is checked; see
  [Linux qualification](LINUX.md).
- The update check draws off-screen, so a build that only fails when opening a
  real app window can still install.
- More on macOS (moving a tab to another app window) in
  [MAC.md](./MAC.md#not-yet).

## Develop

[DEVELOP.md](./DEVELOP.md) covers running against a dev server, the headless
tooling, packaging and the checks.
