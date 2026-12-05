---
group: connect
order: 2
---

# Clients

The programs that show sessions from a phux server. All speak the same
[protocol](./protocol.md), so several can show one session at once.

## Portable extensions and client support

Packages are directories with `phux-plugin.toml`, not per-client registries. The
shared catalog normalizes plugin-qualified actions, panes, profiles, links,
sidebar sections, widgets, themes and agent declarations. A declaration being
configured or valid does not mean a client can present it. Legacy surface support
is listed in [plugins](./plugins.md#what-each-client-draws).

Opt-in [`stdio-v1` actions](./plugins.md#portable-action-dialogue) use private stdio
and a captured caller. The shared interface covers searchable pick/input,
captured-session facts/screen text, captured-host path search, client-local focus/
resize, declared invocation-owned panes, original-target paste and notifications.
Private invocation couriers carry bounded sanitized panel data without sharing
another caller's session; only that invocation's pane receives its courier path. A supporting adapter
advertises its actual capabilities in hello; a missing capability must be explicit,
never a dead row or a fallback to a different client's focus. Manifest `shortcut`
is a portable modifier chord; TUI `keys` is still a prefix-table sequence. Explicit
plugin-qualified user bindings override defaults.

**Availability:** qualify the exact CLI/TUI/Rune adapters, not merely a manifest
or shared crate. Headless effects require explicit unsupported/refused results;
`--target-json` is data, not a live client credential. Interactive CLI support,
where implemented, owns its own picker/input rather than borrowing a desktop.
Remote primaries unable to execute the installed local pane package must refuse
presentation, not assume shared filesystem paths. This is not a claim of browser,
phone, iOS or MCP presentation parity.
Rune's confined `[ui]` scripts remain a separate presentation tier, not a second
package/state/action authority. External processes remain trusted user programs.

The [picker](../examples/plugins/external-picker/README.md) and
[sidecar](../examples/plugins/agent-sidecar/README.md) can be copied and installed
outside this checkout. `just extension-examples` exercises copied packages with a
simulated host. The explicit-binary `--mode all` driver starts private servers and
two real TUI clients, plus Rune `--realtime --script --tree --snap`; it checks
acknowledged effects and input destinations while another client watches. Missing
adapters fail. Screenshots/element trees qualify rendered behavior, not a native
OS window or accessibility bridge. See [plugins](./plugins.md#portable-action-dialogue)
for install, bind, invoke, reload, update, restore availability, health and disable.

## Terminal UI

`phux` and `phux attach` run the terminal UI in your current terminal. It
ships in every release and is the reference client; it draws panes with
[libghostty](./libghostty.md), the emulator the server uses.
[Getting started](./getting-started.md) covers it.

A document, window mirror, accessibility tree, or agent pane another client
placed in the arrangement ([resource kinds](./resource-kinds.md)) shows as a
tile naming its kind and title. Typing there does nothing. Killing such a
pane only closes the view; `reopen-views` shows a hidden document again.

`phux rec` records a pane to a cast, GIF, or APNG; `phux play` plays one in a
new pane.

### terminal-browser

[terminal-browser](https://terminal-browser.com/) runs Chromium inside a
terminal pane. Install it separately, then run it from a new phux pane:

```sh
terminal-browser open localhost:3000
terminal-browser open ./plan.html --split right --size 0.4
terminal-browser ls
terminal-browser action -- snapshot
```

Tested with terminal-browser 0.16.2. Older releases that predate its terminal
socket API need a terminal-browser upgrade before pane integration works.

The coordinator supplies `TERMINAL_BROWSER_TERMINAL_SOCKET` automatically.
Its local, same-user socket implements terminal-browser protocol 1: pane
discovery, listing, cardinal neighbors, splits in all four directions, text
delivery and the Ctrl-V clipboard key. A tab is a phux arrangement group;
terminal-browser stays scoped to the panes shown together, even inside a
wrapper's nested PTY. Split commands execute as argv in the caller's cwd,
not as text typed into a shell.

Focus stays client-local: phux does not advertise `focusPane`, so the browser
cannot switch a person's focused pane. Left/up splits create beside the
anchor, then swap positions; if the second edit fails, the error names the
created pane rather than relaunching or killing it.

Rune displays the browser directly. The terminal UI needs an outer terminal
with Kitty graphics support; its mouse positions have cell resolution,
while Rune preserves device-pixel positions. File and shared-memory image transfers remain
disabled; terminal-browser falls back to portable inline frames. To force
that path, set `TERMINAL_BROWSER_FRAMES=inline`. The socket is local to the
machine running the coordinator; it is not forwarded over SSH or exposed
on a network listener.

## Native terminal windows

`phux native create` shows one server-owned terminal in your emulator's own
window, with no sidebar, tabs, status bar, or layout; your window manager
tiles the windows.

```sh
phux native create                      # a new terminal in session omarchy
phux native create -s work -c ~/src -- bash
phux ls omarchy
phux native attach @3                   # reattach by exact address
```

Each `create` makes a distinct terminal. Ctrl-] detaches and the process
keeps running; Ctrl-C and Ctrl-Z go to the program; closing the window
leaves the shell running. Rune and the CLI see and manage the same
terminals when on the same server. Native clients never change layout or
focus. One PTY has one size, so the last resize wins.

Limits: local sockets only, VT output rendered by the emulator (image and
scrollback fidelity follow the compatibility emitter), and no automatic
reconnect: reattach after a connection failure.

## Desktop

[Phux Rune](../clients/rune/README.md) is the desktop app, an alpha client
for macOS 14+ (Apple silicon) and x86_64 or arm64 Linux with Vulkan and
glibc 2.39:

```sh
curl -fsSL https://phux.sh/install | sh -s -- --rune
```

It installs the CLI if missing, starts or reuses the server, and updates
itself. It never creates sessions or stops the server on its own; quitting
detaches. It shows every session and agent state on this machine and every
added machine, draws documents, trees, and pixel surfaces, sends input to
mirrors, and has a command palette, the server-stored splits, find, Git
changes, and popups. It ships as signed `rune-v*` releases. The same app has
a [phone form](../clients/rune/MOBILE.md). On Windows, run the CLI and
server in WSL 2.

### Two hosts in one window

Open a workspace on a [hub](./remote.md#linking-machines), with a session
already running on the other host. Right-click a terminal pane or open the
command palette and choose **Split on Another Host…**. Choose your host's
**Split Right** row for side-by-side panes or **Split Down** to stack them.
Each pane shows its host, the new shell uses that host's working-directory
defaults, and the split is saved in your workspace.

## Browser

An experimental browser client in the repository draws a session with
libghostty compiled to WebAssembly over WebTransport or WebSocket. It is not
shipped and the server's browser listeners are off by default. **A browser
needs an enrolled client certificate to reach a paired server**, which
WebTransport can't present, so use WebSocket.

## Phones

The iPhone app is a public beta on
[TestFlight](https://phux.sh/download/ios); Android is in closed testing and
not yet on Google Play. Scan `phux pair --qr`
([pairing with a link](./remote.md#pairing-with-a-link)). Off your network,
pair through a [relay](./remote.md#relays) with
`phux pair --relay-route home`.

## Host colours

Each machine gets one of eight palette colours hashed from its name, the
same on every client. Amber, mint, and red stay reserved for agent state.
Override one:

```sh
phux host color mini violet
phux host color --local sky
phux host color mini auto        # back to the hash
```

## Host themes

A whole theme says which machine you are on louder than a colour. Name one
on a host's entry and Rune and the terminal UI wear it while you view that
machine (attached to it, or a hub's satellite pane of that name), and go
back to your own theme when you leave:

```toml
[[remote]]
name = "prod"
theme = "red-alert"   # as `phux theme list` (terminal UI) or Rune's picker names it

[host]
theme = "nord"        # this machine's own panes
```

Each client looks the name up in its own themes; one it does not have
keeps your theme. Unset, nothing switches.

## Pane icons

`[[icons]]` puts an icon before a pane's name by foreground `process` or
`cwd` glob, and `[[sessions]]` gives a session a palette colour
([config reference](./reference/config.md)). An icon a program sets with
[`OSC 1337 SetUserVar=phux_icon`](./program-sequences.md#pane-icon-osc-1337-setuservar)
wins. Both live in your config, not on the server: `phux config reload`
applies an edit to the terminal UI; Rune reads them at start.

## Your own

[Embed a terminal](./embedding.md) puts a phux terminal in your app.
