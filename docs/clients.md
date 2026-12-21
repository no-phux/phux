---
group: connect
order: 2
nav: Desktop and mobile
---

# Clients

Open the same session on your desktop and phone. Input from either can reach the running program.

## Which client

| To… | Use |
| --- | --- |
| Work in your usual terminal or over SSH | [Terminal UI](#terminal-ui) |
| See notifications and answer questions in the Inbox | [Desktop app](#desktop) |
| Check on agents away from your desk | [Phone](#phones) |
| Let your window manager arrange panes | [Native terminal windows](#native-terminal-windows) |
| Put a session in a web page | [Browser](#browser) |
| Automate a pane | [MCP](./agents.md#mcp) or [scripts](./scripting.md) |

[How clients share a server](./concepts.md#clients) · [Plugin support](./plugins.md#what-each-client-draws)

## Terminal UI

Run `phux` in your terminal to [start or resume a session](./getting-started.md).

A document, mirrored window, accessibility tree, or agent pane another client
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

## Desktop

[Install the desktop app](./install.md#desktop-app) on macOS or Linux.
It starts or reuses your server. Quitting detaches. Use the sidebar to
find sessions, agents, Git changes and [mirrored windows](./resource-kinds.md)
across hosts.

**Inbox.** Press <kbd>⌘I</kbd> on macOS or <kbd>Ctrl+Shift+I</kbd> on Linux.
Use **Clear** on one row or **Clear all** in the header. Clearing a question
hides it without answering. **Clear all** skips pending approvals.

**macOS permissions.** Choose **Manage Permissions** in the command palette.
Select **Grant…** beside a permission and follow the prompts in System
Settings. Save work in every pane before choosing
[**Restart server to apply**](./install.md#macos-permissions).

### Two hosts in one app window

Open a workspace on a [hub](./remote.md#linking-machines), with a session
already running on the other host. Right-click a terminal pane or open the
command palette and choose **Split on Another Host…**. Choose your host's
**Split Right** row for side-by-side panes or **Split Down** to stack them.
Each pane shows its host, the new shell uses that host's working-directory
defaults, and the split is saved in your workspace.

## Browser

[Try the browser demo](https://phux.sh) or [build the web client](../clients/phux-web/README.md).
The server's WebSocket listener is off by default. A paired server requires
an enrolled client certificate.

## Phones

1. Get [iPhone beta access](https://phux.sh/download/ios) or an Android
   test build, then connect the phone to a network that can reach the host.
2. In the desktop app, open the palette and choose **Pair a Phone**. If
   prompted, review **Allow phones to connect** before enabling remote
   access. On a host already configured for pairing, you can instead run
   `phux pair --qr` in a private terminal.
3. Scan the QR code on the phone. Treat it like a password; generate a fresh
   one if it expires. If the server can't advertise a reachable address,
   check [Tailscale](./remote.md#machines-on-your-tailnet) or set up a
   [relay](./remote.md#relays).
4. Open an existing session and check the host and pane before typing. In
   [the mobile app](../clients/rune/MOBILE.md), swipe between splits. In the
   iPhone composer, Return inserts a line break; tap the up arrow to send.

On iPhone, scroll inside the card above the terminal to read the question.
Tapping a permission option sends it immediately. For a form, fill in the
fields and tap **Submit response**.

During reconnect, you may see the last screen. Wait for live output and check
what arrived. If you see **Outcome unknown** or **The answer may not have
landed**, read the pane instead of resending the answer.

To retire a phone, find its ID with `phux pair ls` on the computer and run
`phux pair revoke ID` to block new connections.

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

## Your own

[Embed a terminal](./embedding.md) puts a phux terminal in your app.
