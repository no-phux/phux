---
group: customize
order: 3.5
nav: Screens, colours and icons
---

# Screens, colours and icons

Look up how phux behaves on several screens at once, how to use it without its
own tabs, and how to colour and mark your machines.

For the apps themselves, see [Desktop and phone](./clients.md).

## Several screens at once

When several clients show one session, the smallest view sets each pane's
size by default; `[defaults] window-size = "active"` sizes it for the client
you used last. A client can lock its view size (`phux attach --lock-size`, or
Lock view size in the palette): while it is attached, other clients see its
panes letterboxed or cropped instead of resizing them. A letterboxed pane in
the terminal UI names the client that sized it, such as "Sized by
phux-rune's phone"; Lock view size takes the size back.

## In the terminal UI

A document, mirrored window, accessibility tree, or agent pane another client
placed in the arrangement ([resource kinds](./resource-kinds.md)) shows as a
tile naming its kind and title. Typing there does nothing. Killing such a
pane only closes the view; `reopen-views` shows a hidden document again.

`phux rec` records a pane to a cast, GIF, or APNG; `phux play` plays one in a
new pane.

## terminal-browser

[terminal-browser](https://terminal-browser.com/) runs Chromium inside a
terminal pane. Install it separately, then run it from a new phux pane:

```sh
terminal-browser open localhost:3000
terminal-browser open ./plan.html --split right --size 0.4
terminal-browser ls
terminal-browser action -- snapshot
```

The desktop app supports pixel-accurate clicks. In the terminal UI, use a
terminal with Kitty graphics support. Clicks land on cells. If images fail,
try `TERMINAL_BROWSER_FRAMES=inline`.

Use a terminal-browser release with the terminal socket API.
`TERMINAL_BROWSER_TERMINAL_SOCKET` is local to your user and stays off
SSH. The browser can split panes in the current tab but can't move your
focus. If a left or upward split fails after creating a pane, check the
pane named in the error before retrying.

## Native terminal windows

`phux native create` shows one server-owned pane in a native terminal window
of your emulator, with no sidebar, tabs, status bar, or layout; your
window manager tiles them.

```sh
phux native create                      # a new terminal in session omarchy
phux native create -s work -c ~/src -- bash
phux ls omarchy
phux native attach @3                   # reattach by exact address
```

Each `create` makes a distinct terminal. Ctrl-] detaches and the process
keeps running; Ctrl-C and Ctrl-Z go to the program; close the terminal window
and the shell keeps running. The app and the CLI see and manage the same
terminals on the same server. Native clients never change layout or focus,
and one PTY has one size, so the last resize wins.

Limits: local sockets only; the emulator renders VT output (image and
scrollback fidelity follow the compatibility emitter); there is no automatic
reconnect, so reattach after a connection failure.

<a id="phux-rune"></a>

## Two hosts in one app window

Open a workspace on a [hub](./remote-reference.md#linking-machines), with a session
already running on the other host. Right-click a terminal pane or open the
command palette and choose **Split on Another Host…**. Choose your host's
**Split Right** row for side-by-side panes or **Split Down** to stack them.
Each pane shows its host, the new shell uses that host's working-directory
defaults, and the split is saved in your workspace.

## Browser

[Try the browser demo](https://phux.sh) or [build the web client](../clients/phux-web/README.md).
The server's WebSocket listener is off by default. A paired server requires
an enrolled client certificate.

### Served by the server

A release build serves the browser client itself: a plain `GET /` on the
WebSocket listener returns the page, which dials the listener it came from,
so nothing else hosts it or needs an origin list. Only the bundle's own files
exist, everything else is 404, and no credential is needed: the page holds no
secret, and a link's token stays in the `#` fragment, which a browser never
sends. Each response carries a CSP that limits scripts, styles and
connections to that origin (plus WebAssembly compilation),
`Referrer-Policy: no-referrer` and `X-Content-Type-Options: nosniff`. At
most 32 responses are in flight at once, each within 20 seconds.

`phux share link` prints this page's `https://HOST:PORT/#token=…` only when
the listener has
[a certificate browsers trust](./remote-reference.md#a-certificate-browsers-trust),
so no one learns to click through a warning on a link that carries the
token. Otherwise, and in builds without the embedded client (`PHUX_WEB_PKG`
unset at build time, where every path is 404), it prints a
`https://phux.sh/connect?url=…` link.

## Host colours

Every client derives a host's colour from its name. To override it,
pick a [palette colour](./reference/cli.md#phux-host-color).

```sh
phux host color mini violet
phux host color --local sky
phux host color mini auto        # back to the hash
```

## Host themes

Add `theme` to an existing `[[remote]]` entry. It applies when you attach to
that host or focus its satellite pane. Choose a theme from `phux theme list`
or the app's picker.

```toml
[[remote]]
name = "prod"
endpoint = "ssh://prod"
theme = "red-alert"

[host]
theme = "nord"        # this machine's own panes
```

For missing themes, the app keeps your chosen theme. The terminal UI uses its
default at startup and rejects the change on reload.

## Pane icons

`[[icons]]` puts an icon before a pane's name by foreground `process` or `cwd`
glob, and `[[sessions]]` gives a session a palette colour
([config reference](./reference/config.md)). An icon a program sets with
[`OSC 1337 SetUserVar=phux_icon`](./program-sequences.md#pane-icon-osc-1337-setuservar)
wins. Both live in your config, not on the server: `phux config reload`
applies an edit to the terminal UI; the app reads them at start.

## On an iPhone

In the box where you write to an agent, Return starts a new line and the up arrow
sends. Swipe to move between split panes. To read a long question, scroll inside
the card above the terminal; if it's a form, fill it in and tap
**Submit response**. After a dropped connection you may briefly see an old
screen, so wait for it to move before you answer.
