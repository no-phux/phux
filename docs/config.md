---
group: customize
order: 0
---

# Configuration file

Run `phux config path` to find `config.toml`. Set only what you change, then
run `phux config check` and `phux config reload`.

[When changes apply](#when-a-change-takes-effect) · [Defaults](./reference/config.md)

```sh
phux config init        # commented copy of every default; inert until uncommented
phux config show        # merged settings in effect (--default: shipped; --layers: who set each key)
phux config keys        # every key binding and where it came from
```

## Coming from another multiplexer

`phux migrate --print` shows the prompt without starting an agent; choose
the phux prefix yourself:

```sh
phux migrate --source tmux --prefix C-b --print
phux migrate --source zellij --print
```

Without `--print`, [`phux migrate`](./reference/cli.md#phux-migrate) opens
that prompt in your coding agent to edit, check and reload the file and
report skipped bindings. Review the diff, then run `phux config keys`.
Recreate Zellij layouts in a [project recipe](./projects.md). Ghostty, Herdr
and [Rex](./lua.md) are also sources.

To import a running tmux without an agent, preview or save with `--output`
(refuses to overwrite files):

```sh
phux config import-tmux --output tmux-preview.toml && phux config check tmux-preview.toml
```

`phux config import-tmux --apply` writes `tmux-import.toml` beside your
config and prepends it to `extends`, so your own settings win; it refuses
to overwrite an earlier import. Check and reload. To undo, remove the entry
from `extends`, delete the layer, then check and reload.
[Getting started](./getting-started.md#coming-from-tmux) lists tmux
differences.

## Where it lives

`$XDG_CONFIG_HOME/phux/config.toml`, else `~/.config/phux/config.toml`;
`phux config path` prints it. No flag selects another file; set
`XDG_CONFIG_HOME` to try an isolated config.

Each process reads its own machine's file. A remote client uses its own keys,
theme, and status bar; `[defaults]`, hooks, and `[policy]` come from the
server.

`phux config init --distro starter` adds an `extends` line for the
[starter distribution](./distros.md).

## When a change takes effect

phux doesn't watch the file: run `phux config reload` or `reload-config`. A
file failing validation sends nothing. A client that can't reload keeps its
settings and shows a toast; a server refusal keeps them and exits nonzero
with the reason. An applied reload names the top-level sections that changed
since the server last loaded the file. On older servers, "reload signalled"
confirms only that the request was sent.

| Settings | Take effect |
| --- | --- |
| Key bindings, which-key, theme, status bar, `[chrome]`, `[notifications]` except `from-programs`, clipboard policy, `[[sessions]]` colours, plugin actions, panes and sidebar sections | On `phux config reload` |
| `[notifications] from-programs` | When the server starts |
| `[builtin-plugins]` | On `phux plugin enable` or `disable`; [reload after manual edits](./builtin-plugins.md) |
| `[[hooks.<event>]]`, plugin event hooks, `[[satellites]]`, `[[uplink]]` | On server reload |
| `[sidebar]` layout and hosts, `mouse` | On the next attach |
| [`update.check`](./privacy.md#on-by-default) | The terminal UI checks on attach; reloading with `check = false` also suppresses pending notices |
| The rest of `[defaults]`, `[policy]`, `[voice]`, `[limits]`, `[[restore.program]]` | When the server starts |

Replacing [hooks](./reference/hooks.md) cancels running hooks and discards
queued events even if unchanged; events during replacement are dropped.
`worktree-created` is separate: the CLI reads the file and runs the first
matching config action, if executable, then each matching plugin hook in
sequence (30 seconds each).

`phux upgrade` restarts the server in place without closing panes, picking
up start-time settings. The Settings page shows each setting's timing.

## Checking a file

`phux config check [PATH]` reports key path and source layer per finding. A
missing default file is clean; an explicit path must exist. For CI, see
[JSON report, exit codes and integer limits](./config-results.md#configuration-inputs-and-provenance).

```text
$ phux config check
sidebar.enabledd: unknown key: unknown field `enabledd`, expected one of `enabled`, `width`, ...
keybindings.prefix-table.q: unknown name: unknown action `kill-pain` (did you mean `kill-pane`?)
2 problems
```

A broken file never locks you out. Attach falls back to shipped defaults and
shows the error on the status bar; a failed reload keeps the old config, and
a server refuses to start on it. One bad binding disables only itself.

Editor completion (taplo, Even Better TOML) comes from the schema:

```toml
#:schema https://raw.githubusercontent.com/no-phux/phux/main/docs/spec/config.schema.json
```

## Layers

`extends` stacks files: shipped defaults, each extended file in order
(recursively), then the declaring file. Later wins.

```toml
extends = ["base", "work.toml"]

[status]
right-append = [{ kind = "cwd" }]
```

- An absolute path is used as written; a relative path or any `.toml` name is
  relative to the declaring file; a bare name like `base` means
  `layers/base.toml` beside it.
- Tables merge key by key. An array replaces the one beneath it; spell the
  key `<name>-append` to add instead. You can't set both in one table.

For dotfiles, keep shared settings in `layers/base.toml` and start each
machine's `config.toml` with `extends = ["base"]`. Keep `[[remote]]`,
`[[connector]]`, `[[uplink]]`, and `[[satellites]]` out of the shared layer:
`phux host add` writes them per machine, pointing at local token files.

## Built-in plugins

Use `phux plugin enable NAME` or edit [built-in plugins](./builtin-plugins.md)
in `config.toml`.

## Settings page

<kbd>C-a</kbd> <kbd>S</kbd> lists every setting with its value, default,
layer, and when it applies. Editing changes one line of `config.toml`, keeps
comments, refuses an invalid result, then reloads. <kbd>Delete</kbd> removes
your override; <kbd>C-z</kbd> undoes. A value from an extended file names
that file.

<a id="rune"></a>

## Desktop app

At launch, `[rune]` overrides saved preferences. Enable Settings › Developer
› Developer mode to use **Copy Settings as TOML** in the palette. See
[`RuneCfg`](./spec/config.schema.json) for types and
[effective limits](./config-results.md#effective-limits) for numeric
settings.

For example:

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
folded-tabs-shown = false         # a folded sidebar leaves a hover toolbar hidden
```

`motion`: `snappy` runs the springs a fifth quicker, `off` lands changes at
once; Reduce Motion turns it off. Settings → Appearance → Animation changes
it while the key is unset.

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

`minimum-contrast`: faint text is lightened or darkened, keeping its hue,
until it reads; box-drawing, block and Powerline glyphs keep their colours.
Increase Contrast raises the floor to at least 4.5. Any `cursor-style` other
than `"program"` overrides the program. Ligature features are dropped.

The app also offers every Ghostty theme file (no extension or `.ghostty`),
iTerm preset (`.itermcolors`) and OpenCode theme (`.json`) in a `themes`
folder beside `config.toml` (`~/.config/phux/themes/`), named after the
file; pick one by name or set `theme = "file:<name>"`. An OpenCode file
drawing both modes is `<name>` and `<name>-light`. The folder is reread as
files save, so a theme follows its file within a second.

`quick-terminal` shows a `quick` session over the front app;
`phux attach quick` reaches it. `ssh-agent` supplies the agent to an app
opened from the Dock, which misses your shell's `SSH_AUTH_SOCK`
([SSH](./ssh.md)). The right-Cmd tap is the [chief of staff](./acp.md).
`smooth-scroll` and `trackpad-gestures` stay on unless false
([pointer and trackpad](../clients/rune/POINTER.md)). `[rune.keys]` binds
the app's shortcuts ([Key bindings](./keys.md#rune-shortcuts)).

### Program activity

What the app does when a terminal reaches a status: one table per status,
each key optional. Unset keys keep defaults; `blocked`, `done`, `sound` and
`suppress-focused` from the terminal UI's `[notifications]` carry over
(`suppress-focused = false`, or Settings → Notifications → **Alert for the
focused pane**, also alerts for panes in view).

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

Desktop Markdown documents render through bundled tmd by default; **Source**
and **Rendered** switch views. To replace the renderer, give argv (not a
shell command):

```toml
[rune]
markdown-viewer = ["/absolute/path/to/renderer", "--width", "{width}"]
# markdown-viewer = []  # source only
```

The renderer reads UTF-8 Markdown on stdin and writes plain UTF-8 to stdout;
only `{width}` expands. It runs locally, even for remote documents, with a
three-second deadline and 2 MiB output cap, falling back to source on
failure. It is trusted local configuration, not a sandbox: choose one that
never executes document code or fetches assets.

## Sidebar views

A view says what the sidebar nests by, which machines and rows it shows, its
order, folds and density. The app ships `sessions` (default), `projects`,
`machines`, `attention` and `flat`. Pick one from the palette ("Sidebar
view: …") and it is remembered; custom views go under `[sidebar.views]`:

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

A built-in-named view replaces it; unset keys come from `sessions`. The app
rereads the file on change. The project you are viewing and current machine
start open; folds stick per view. `arranged` is the dragged order, shared by
every client.

## Developer mode and labs

A lab ships off, or decided for you, until ready. `[labs]` holds choices by
lab id; the server, `phux attach`, the app and CLI read the same file. Each
lab's scope (`server`, `client` or `system`) says where the choice applies.

```toml
[labs]
predictive-echo = true  # absent: the lab's default

[developer]
mode = true             # observability: the app's performance overlay
```

Labs appear in every client's Settings. Developer mode is separate:
observability for working on phux, such as the app's performance overlay.

```sh
phux config labs list            # every lab, its state and scope
phux config labs set predictive-echo on    # on, off or default
phux config labs developer on
```

Client-scoped labs apply on next attach (the app applies at once);
server-scoped ones on `phux config reload` or next server start. A removed
lab still loads; `phux config check` warns about it.

## Predictive echo

`[labs] predictive-echo` draws typing in the app before the server echoes
it; the terminal UI ignores it. It replaces `[experimental] predictive-echo`,
still read when `[labs]` leaves it unset. Unset, it is on
for another machine's terminals and off for this computer's; mobile enables
it once the round trip reaches 150 ms. After each Enter nothing is drawn
until the program echoes a key, so a password prompt never shows your
typing. Only a program that turns echo off without an Enter first could show
a guess, for up to about five seconds; nothing extra is sent.

## Tailnet owner devices

With [Tailscale](https://tailscale.com), your own devices can reach this
machine without pairing:

```toml
[policy]
mode = "paired"
tailnet-owner = true
```

A device connecting to the QUIC listener on this machine's tailnet address
gets a paired device's access when local Tailscale says it belongs to the
same user. Never on a LAN or public listener, never over WebSocket. Tagged
devices, devices shared from another tailnet, other users, and devices
presenting a client certificate still need `phux pair`. If Tailscale can't
answer, or this machine is tagged, nobody gets in this way. Connections are
audited as `tailnet:<login>` ([Security](./security.md)). Run
`phux upgrade` to apply the change.
