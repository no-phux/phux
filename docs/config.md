---
group: customize
order: 0
---

# Configuration file

Run `phux config path` to find `config.toml`. Set only the keys you want
to change. Check the result with `phux config check` before running
`phux config reload`. See [when changes apply](#when-a-change-takes-effect)
and the [defaults](./reference/config.md).

## Coming from another multiplexer

Preview the translation for your source. `--print` shows the prompt and
starts no agent. Check for conflicts with keys your editor uses.

```sh
phux migrate --source tmux --prefix C-b --print
phux migrate --source zellij --print
```

To apply a translation, run the chosen command without `--print`.
[`phux migrate`](./reference/cli.md#phux-migrate) asks your coding agent
to edit the file, check it, reload it and report skipped bindings. Review
the diff and run `phux config keys`. For Zellij layouts, recreate the
splits in a [project recipe](./projects.md). For Rex scripts, see
[Lua setup](./lua.md). Ghostty, Herdr and Rex are also migration sources.

Without an agent, [`phux config import-tmux`](./reference/cli.md#phux-config-import-tmux)
reads a running tmux. Preview and validate the output:

```sh
phux config import-tmux > tmux-preview.toml && phux config check tmux-preview.toml
```

`phux config import-tmux --apply` writes `tmux-import.toml` beside your config and
prepends it to `extends`, so your own settings still win. It refuses to
overwrite an earlier import. Check and reload the config. To undo the
import, remove it from `extends`, then check and reload again.

[Getting started](./getting-started.md#coming-from-tmux) lists what differs
from tmux.

## Where it lives

`$XDG_CONFIG_HOME/phux/config.toml`, else `~/.config/phux/config.toml`.
`phux config path` prints the resolved path. No flag points phux at another
file; set `XDG_CONFIG_HOME` for one shell to try a config in isolation.

Each process reads the file on its own machine. A client attached to a remote
server uses its own key bindings, theme, and status bar; `[defaults]`, hooks,
and `[policy]` come from the server's machine.

```sh
phux config init        # commented copy of every default; changes nothing until you uncomment
phux config show        # merged settings in effect (--default: shipped; --layers: who set each key)
phux config keys        # every key binding and where it came from
```

`phux config init --distro starter` adds an `extends` line for the starter
[distribution](./distros.md).

## When a change takes effect

phux never watches the file. `phux config reload` (or the `reload-config`
action) validates it first and signals nothing if it is invalid. A client
whose own re-read fails keeps its previous settings and shows a toast. If the
server refuses its own re-read, it keeps its running settings and the command
exits non-zero with the reason.

| Settings | Take effect |
| --- | --- |
| Key bindings, which-key, theme, status bar, `[chrome]`, `[notifications]`, clipboard policy, `[[sessions]]` colours, plugin actions, panes and sidebar sections | On `phux config reload` |
| `[builtin-plugins]` | On `phux plugin enable` or `disable`; [reload after manual edits](./builtin-plugins.md) |
| `[[hooks]]`, plugin event hooks, `[[satellites]]`, `[[uplink]]` | On `phux config reload`, by the server |
| `[sidebar]`, `mouse` | On the next attach |
| The rest of `[defaults]`, `[policy]`, `[voice]`, `[limits]`, `[[restore.program]]` | When the server starts |

`phux upgrade` restarts the server in place without closing panes, which is
how a running server picks up start-time settings. The Settings page shows
each setting's timing.

## Checking a file

`phux config check [PATH]` reports the key path and source layer for each
finding. A missing default file is clean. An explicit path must exist.
For CI, see the [JSON report, exit codes and integer limits](./json-results.md#configuration-inputs-and-provenance).

```text
$ phux config check
sidebar.enabledd: unknown key: unknown field `enabledd`, expected one of `enabled`, `width`, ...
keybindings.prefix-table.q: unknown name: unknown action `kill-pain` (did you mean `kill-pane`?)
2 problems
```

A broken file never locks you out. When it fails to load, attach runs on the
shipped defaults and shows the error on the status bar; a failed reload keeps
the config you had. A server refuses to start on it, so check before you
restart one. One bad key binding disables only itself.

Editor completion (taplo, Even Better TOML) comes from the schema:

```toml
#:schema https://raw.githubusercontent.com/no-phux/phux/main/docs/spec/config.schema.json
```

## Layers

`extends` stacks files. Order: shipped defaults, each extended file in the
order listed (recursively), then the file that extends them. Later wins.

```toml
extends = ["base", "work.toml"]

[status]
right-append = [{ kind = "cwd" }]
```

- An absolute path is used as written; a relative path or any `.toml` name is
  relative to the naming file; a bare name like `base` is
  `layers/base.toml` beside it.
- Tables merge key by key. An array replaces the one beneath it; spell the
  key `<name>-append` to add to the inherited array instead. You can't set
  both in one table.

For dotfiles, keep shared settings in `layers/base.toml` and start each
machine's `config.toml` with `extends = ["base"]`. Keep `[[remote]]`,
`[[connector]]`, `[[uplink]]`, and `[[satellites]]` out of the shared layer:
`phux host add` and friends write them per machine, pointing at token files
that exist only there.

## Built-in plugins

Some first-party [plugins](./builtin-plugins.md) ship inside phux
and are switched by short name:

```toml
[builtin-plugins]
continuum = true    # on
usage = false       # off
```

`phux plugin enable NAME` and `phux plugin disable NAME` write the same key.
`phux config check` names a key phux does not ship.

## Settings page

<kbd>C-a</kbd> <kbd>S</kbd> lists every setting with its value, default, the
layer that set it, and when a change applies. Edits change one line of your
`config.toml`, keep comments, refuse an edit that would make the file
invalid, then reload. <kbd>Delete</kbd> removes your override; <kbd>C-z</kbd>
undoes. A value set in an extended file names that file instead.

<a id="rune"></a>

## Desktop app

The desktop app reads `[rune]` at launch. A key set here wins over the
choice the app saved; a key left out stays the app's. With Settings › Developer ›
Developer mode on, **Copy Settings as TOML** in the app's palette copies your
current choices as this table. Key names and
values are in the [config schema](./spec/config.schema.json) (`RuneCfg`).

```toml
[rune]
theme = "nord"                    # "" follows the system
font-family = ["Berkeley Mono", "Symbols Nerd Font"]
tab-bar = "bottom"                # "auto" (default), "top", "bottom", "hidden"
glass = 40                        # macOS Liquid Glass behind the chrome, 0 to 100
motion = "snappy"                 # "natural" (default), "snappy" or "off"
sidebar-width = 280               # points, 160 to 480; unset follows the window or the dragged edge
quick-terminal = "ctrl+backquote" # global drop-down terminal; "none" is off
quick-terminal-private = true     # macOS: keep it out of screen sharing (default)
menu-bar-icon = true              # macOS: a menu bar icon counting what waits on you
secure-input = false              # macOS: no secure keyboard entry at password prompts
option-as-meta = "left"           # macOS: "off" (default), "both", "left", "right"; true is "both"
chief = "staff"                   # session the right-Cmd tap prompts; "none" is off
ssh-agent = "~/Library/Group Containers/2BUA8C4S2C.com.1password/t/agent.sock"
smooth-scroll = false             # wheel notches and Page Up/Down land whole rows
trackpad-gestures = false         # no pinch-to-zoom or sidebar swipe over panes
ground = "image"                  # what the chrome sits on: flat, gradient or image
ground-image = "~/Pictures/dusk.jpg"
notifications-corner = "top-right" # where toasts, questions and update notices stack
sidebar-hover-peek = false        # the folded sidebar stays folded under the pointer
tab-previews = false              # no card under a tab the pointer rests on
```

`motion` sets how panes, the sidebar, the palette and sheets move: `snappy`
runs the same springs a fifth quicker, `off` lands every change at once. The
system's Reduce Motion turns motion off whatever it says. Settings →
Appearance → Animation changes it while the key is unset.

The terminal's look:

```toml
[rune]
minimum-contrast = 3.0            # WCAG ratio text keeps on its background; 1 is off
padding-color = "auto"            # a program's background in the padding: "auto", "always", "off"
extended-palette = true           # colours 16-255 from the theme; false keeps xterm's
cursor-style = "bar"              # "program" (default), "block", "bar", "underline"
cursor-blink = "fast"             # "program", "off", "slow", "normal", "fast", or ms
cursor-thickness = 2.0            # a bar or underline's points, 0.5 to 4; unset is 2 pixels
cursor-rounded = true             # round the cursor's corners (off by default)
cursor-smooth = true              # glide to where it moves; Reduce Motion keeps it jumping
line-height = 1.3                 # 1.0 to 2.0 times the text size
cell-width = 0.0                  # extra width per cell, -0.2 to 0.5 of the text size
font-weight = 400                 # 100 to 900; bold is 300 heavier
font-features = ["zero", "cv02"]  # OpenType tags, optionally with a value ("ss01 0")
display-p3 = false                # macOS: read colours as Display P3 (next launch)
```

`minimum-contrast` works like Ghostty's: text whose colour barely reads on
its background is lightened or darkened, keeping its hue, until it reaches
the ratio; box drawing, blocks and Powerline glyphs keep their colours. With
macOS Increase Contrast on, the floor is at least 4.5. `cursor-style` other
than `"program"` wins over every program's request. Ligature features are
dropped: monospace text is shaped without them.

The app also offers a theme for every Ghostty theme file (no extension, or
`.ghostty`), iTerm preset (`.itermcolors`) and OpenCode theme (`.json`) in a
`themes` folder beside `config.toml` (`~/.config/phux/themes/`), named after
the file; pick it by name or set `theme = "file:<name>"`. An OpenCode file
that draws both modes is two themes, `<name>` and `<name>-light`. The app reads
the folder again as files are saved: the theme on screen follows its file
within a second, so you can write one by eye.

`quick-terminal` shows a session named `quick` over the front app; `phux
attach quick` reaches it too. `ssh-agent` matters because an app opened from
the Dock doesn't see your shell's `SSH_AUTH_SOCK` ([SSH](./ssh.md)). The
right-Cmd tap is the [chief of staff](./acp.md). `smooth-scroll` and
`trackpad-gestures` are on unless set false ([pointer and
trackpad](../clients/rune/POINTER.md)). `[rune.keys]` binds the app's
shortcuts ([Key bindings](./keys.md#rune-shortcuts)).

### Program activity

What the app does when a terminal you aren't looking at reaches a status:
one table per status, each key optional. A key left unset keeps the app's
default; `blocked`, `done` and `sound` in the terminal UI's
`[notifications]` carry over until `[rune.activity]` sets them.

```toml
[rune.activity.blocked]   # an agent blocked or asking you
notify = true             # system notification (default)
badge = true              # counted on the Dock icon (default)
bounce = true             # Dock icon bounces until you look (default)
sound = "Glass"           # true: the alert sound; a system sound or a file

[rune.activity.failed]    # a long command failed: notify, badge, one bounce
[rune.activity.done]      # an agent finished: notify, badge
notify = false

[rune.activity.bell]      # a bell: counted; in view, the pane's edge flashes
sound = true
```

`working` has no table: work under way never interrupts. Settings →
Notifications turns all of them off at once.

### Markdown viewer

Desktop Markdown documents render through the bundled tmd by default;
**Source** and **Rendered** switch views. To replace the renderer, give an
argv (not a shell command):

```toml
[rune]
markdown-viewer = ["/absolute/path/to/renderer", "--width", "{width}"]
# markdown-viewer = []  # source only
```

The renderer reads UTF-8 Markdown on stdin and writes plain UTF-8 to stdout.
Only `{width}` expands. It runs locally, even for remote documents, under a
three-second deadline and a 2 MiB output cap, falling back to source on
failure. It is trusted local configuration, not a sandbox: pick one that
never executes document code or fetches assets.

## Sidebar views

How the sidebar organizes your work is configuration. A view says what the
list nests by, which machines and rows it shows, their order, what starts
folded and how dense it draws. The app ships `sessions` (the default: each
session a quiet label over one-line rows, another machine's sessions under
its own heading), `projects`, `machines`, `attention` and `flat`; pick one from its palette
("Sidebar view: …") and it is remembered. Your own views go under `[sidebar.views]`:

```toml
[sidebar]
view = "work"                 # the view to open with

[sidebar.views.work]
title = "Work"
group = ["project", "session"] # host, project, session, state, kind; [] is flat
hosts = "all"                  # or "here": this machine and a hub's satellites
show = "all"                   # or "active", or "attention"
kinds = []                     # terminal, document, tree, surface; [] keeps all
order = "arranged"             # or "recent", "name", "attention"
fold = ["project"]             # levels that start folded
merge-single = false           # true: a one-row session draws as that row
density = "comfortable"        # or "compact": shorter rows, no gap, no detail
detail = true                  # each row's path or command, after its name
```

A view named after a built-in replaces it outright: its unset keys are the
`sessions` view's. The app reads the file again when it changes, so an edit
shows in the sidebar while you look at it. The project group holding what
you are looking at and the machine you are on always start open; a
project group you fold or open stays that way, per view. `arranged` is the
order you drag sessions into, shared by every client.

## Developer mode and labs

A lab is a feature that ships off, or decided for you, until it is ready.
`[labs]` holds your choices by lab id. The server, `phux attach`, the app and
the CLI read the same file, so one choice reaches every part of phux that
acts on that lab; its scope (`server`, `client` or `system`) says which.

```toml
[labs]
predictive-echo = true  # absent: the lab's default

[developer]
mode = true             # observability: the app's performance overlay
```

Labs are listed in every client's Settings: the terminal UI's Settings
page, and the app on the desktop and the phone. Developer mode is separate:
observability for working on phux, such as the app's performance overlay over
the terminals. From a shell:

```sh
phux config labs list            # every lab, its state and scope
phux config labs set predictive-echo on    # on, off or default
phux config labs developer on
```

A client-scoped lab applies on each client's next attach (the app applies it
at once); a server-scoped one on `phux config reload` or the next server
start. A lab that is removed from phux still loads from an old file;
`phux config check` names it.

## Predictive echo

`[labs] predictive-echo` draws your typing in the app before the server echoes
it; the terminal UI (`phux attach`) ignores it. It replaces `[experimental]
predictive-echo`, which is still read when `[labs]` leaves it unset. Unset, it is on for another machine's
terminals and off for this computer's; the mobile app leaves it off. It cannot see when a program turns
echo off, so a typed password can flash on your screen for up to about five
seconds; nothing extra is sent. Set it to `false` before typing secrets on a
shared screen, then reopen the app.

## Tailnet owner devices

With [Tailscale](https://tailscale.com), your own devices can reach this
machine with no pairing:

```toml
[policy]
mode = "paired"
tailnet-owner = true
```

A device connecting to the QUIC listener on this machine's tailnet address is
admitted with a paired device's access when the local Tailscale client says
it belongs to the same Tailscale user. Never on a LAN or public listener,
never over WebSocket. Tagged devices, devices shared in from another tailnet,
other users, and any device presenting a client certificate still need `phux
pair`. If Tailscale can't answer, or this machine is tagged, nobody gets in
this way. Each connection is audited as `tailnet:<login>`
([Security](./security.md)). Restart the server after changing it.
