---
group: connect
order: 2
nav: Desktop and mobile
---

# Clients

Open the same session on your desktop and phone. Both clients use the
same [server](./concepts.md#clients), so input from either can reach the
running program.

## Which client

| Client | How you get it | Best for | Docs |
| --- | --- | --- | --- |
| Terminal UI | `phux`, in any terminal; ships with every release | keyboard-first work, SSH, tmux habits | [Terminal UI](#terminal-ui), [Getting started](./getting-started.md#in-a-terminal) |
| Desktop app | `curl -fsSL https://phux.sh/install \| sh -s -- --app` (macOS 14+ on Apple silicon, Linux) | a native app: mouse, palette, Inbox, notifications | [Desktop](#desktop), [Getting started](./getting-started.md#in-the-desktop-app) |
| Your phone | the iPhone beta on TestFlight; Android in closed testing | checking on agents and answering them away from the desk | [Phones](#phones) |
| Native terminal windows | `phux native create`, one pane per terminal window | a tiling window manager that does its own layout | [Native terminal windows](#native-terminal-windows) |
| Coding agents | `phux mcp`, registered with your agent | an agent that reads panes, types into them and waits | [MCP](./agents.md#mcp) |
| Scripts | `phux snapshot`, `phux run`, `phux wait` with `--json` | automation from any language | [Scripting](./scripting.md) |

What a plugin can draw in each client is in
[Plugins](./plugins.md#what-each-client-draws).

## Terminal UI

`phux` and `phux attach` run the terminal UI in your current terminal. It
ships in every release and is the reference client; it draws panes with
[libghostty](./libghostty.md), the emulator the server uses.
[Getting started](./getting-started.md) covers it.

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

Tested with terminal-browser 0.16.2. Older releases that predate its terminal
socket API need a terminal-browser upgrade before pane integration works.

The coordinator supplies `TERMINAL_BROWSER_TERMINAL_SOCKET` automatically.
Its local, same-user socket implements terminal-browser protocol 1: pane
discovery, listing, cardinal neighbors, splits in all four directions, text
delivery and the Ctrl-V clipboard key. A terminal-browser tab is a phux
tab; terminal-browser stays scoped to the panes shown together, even inside a
wrapper's nested PTY. Split commands execute as argv in the caller's cwd,
not as text typed into a shell.

Focus stays client-local: phux does not advertise `focusPane`, so the browser
cannot switch a person's focused pane. Left/up splits create beside the
anchor, then swap positions; if the second edit fails, the error names the
created pane rather than relaunching or killing it.

The desktop app displays the browser directly. The terminal UI needs an outer terminal
with Kitty graphics support; its mouse positions have cell resolution,
while the app preserves device-pixel positions. File and shared-memory image transfers remain
disabled; terminal-browser falls back to portable inline frames. To force
that path, set `TERMINAL_BROWSER_FRAMES=inline`. The socket is local to the
machine running the coordinator; it is not forwarded over SSH or exposed
on a network listener.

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
keeps running; Ctrl-C and Ctrl-Z go to the program; closing
the terminal window leaves the shell running. The app and the CLI see and manage the same
terminals when on the same server. Native clients never change layout or
focus. One PTY has one size, so the last resize wins.

Limits: local sockets only, VT output rendered by the emulator (image and
scrollback fidelity follow the compatibility emitter), and no automatic
reconnect: reattach after a connection failure.

<a id="phux-rune"></a>

## Desktop

The [desktop app](../clients/rune/README.md) runs on
macOS 14+ (Apple silicon) and x86_64 or arm64 Linux with Vulkan and
glibc 2.39:

```sh
curl -fsSL https://phux.sh/install | sh -s -- --app
```

The app installs the CLI if missing, starts or reuses the server and updates
itself. Quitting detaches. It ships as signed `rune-v*` releases. On Windows,
run the CLI and server in WSL 2.

Find sessions and agents across hosts in the sidebar. It also shows Git
changes, popups and [mirrored windows](./resource-kinds.md) you can control.

**Inbox.** Press <kbd>⌘I</kbd> on macOS or <kbd>Ctrl+Shift+I</kbd> on Linux.
Use **Clear** on one row or **Clear all** in the header. Clearing a question
hides it without answering. **Clear all** skips pending approvals.

**macOS permissions.** Choose **Manage Permissions** in the command palette.
Select **Grant…** beside a permission and follow the prompts in System Settings.
Save work in every pane before choosing [**Restart server to apply**](./install.md#macos-permissions).

### Two hosts in one app window

Open a workspace on a [hub](./remote.md#linking-machines), with a session
already running on the other host. Right-click a terminal pane or open the
command palette and choose **Split on Another Host…**. Choose your host's
**Split Right** row for side-by-side panes or **Split Down** to stack them.
Each pane shows its host, the new shell uses that host's working-directory
defaults, and the split is saved in your workspace.

## Browser

The browser client in the repository draws a session with
libghostty compiled to WebAssembly over WebSocket. It is not shipped and the
server's browser listener is off by default. **A browser needs an enrolled
client certificate to reach a paired server.**

## Phones

1. Install the [iPhone beta](https://phux.sh/download/ios) or an Android
   test build. Connect the phone to a network that can reach the host.
2. In the desktop app on the computer, open the palette and choose **Pair a
   Phone**. If prompted, review **Allow phones to connect** before enabling
   remote access. On a host already configured for pairing, you can instead
   run `phux pair --qr` in a private terminal.
3. Scan the QR code on the phone. Treat it like a password. If it expires,
   generate a fresh one. If the server can't advertise a reachable address,
   check [Tailscale](./remote.md#machines-on-your-tailnet) or set up a
   [relay](./remote.md#relays).
4. Open an existing session and check the host and pane before typing.
   In [the mobile app](../clients/rune/MOBILE.md), swipe between splits.
   In the iPhone composer, Return inserts a line break. Tap the up arrow
   to send.

On iPhone, scroll inside the card above the terminal to read the question.
Tapping a permission option sends it immediately. For a form, fill in the
fields and tap **Submit response**.

During reconnect, you may see the last screen. Wait for live output and
check what arrived. If you see **Outcome unknown** or **The answer may
not have landed**, read the pane. Don’t resend the answer.

To retire a phone, find its ID with `phux pair ls` on the computer and run
`phux pair revoke ID` to block new connections.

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

Add `theme` to an existing `[[remote]]` entry. It applies when you attach
to that host or focus its satellite pane. Choose a theme from
`phux theme list` or the app's picker.

```toml
[[remote]]
name = "prod"
endpoint = "ssh://prod"
theme = "red-alert"

[host]
theme = "nord"        # this machine's own panes
```

For missing themes, the app keeps your chosen theme. The terminal UI uses
its default at startup and rejects the change on reload.

## Pane icons

`[[icons]]` puts an icon before a pane's name by foreground `process` or
`cwd` glob, and `[[sessions]]` gives a session a palette colour
([config reference](./reference/config.md)). An icon a program sets with
[`OSC 1337 SetUserVar=phux_icon`](./program-sequences.md#pane-icon-osc-1337-setuservar)
wins. Both live in your config, not on the server: `phux config reload`
applies an edit to the terminal UI; the app reads them at start.

## Your own

[Embed a terminal](./embedding.md) puts a phux terminal in your app.
