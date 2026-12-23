---
group: customize
order: 3
nav: Status bar and sidebar
---

# Status bar and sidebar

Use the status bar for information you check often and the sidebar to switch sessions and inspect agents.

<kbd>C-a</kbd> <kbd>b</kbd> toggles the sidebar in the terminal UI. See
[defaults](./reference/config.md#the-annotated-default-config) and
[widget options](./reference/widgets.md).

## The status bar

`[status]` has `left`, `center`, and `right` lists of widgets drawn in
order. A widget is a table with `kind` and options, or a bare kind string.
`position` is `"top"` or `"bottom"`.

```toml
[status]
center = [{ kind = "text", value = " prod ", style = { fg = "black", bg = "red", bold = true } }]
right-append = [{ kind = "exec", command = "uptime | cut -d, -f1", interval = "30s" }]
```

Setting a slot replaces the shipped list; `<slot>-append` adds to it. All
three slots `[]` removes the bar and returns its row to the panes. Plugin
widgets come last.

### Widget kinds

Kinds: `windows`, `session-name`, `time`, `cwd`, `exit`, `exec`, `text`,
`spacer`, `button`, `switch`, `help-hints`. Options are in
[Status bar widgets](./reference/widgets.md); a `button` clicks one
argument-free [action](./reference/actions.md).

Every kind also takes `style` (`fg`, `bg`, `bold`, `dim`, `italic`,
`underline`, `reverse`) and `min-cols`/`max-cols` width bounds on the
terminal. Only plain cells inherit the widget style; outside bounds the
widget takes no room.

```toml
[status]
right = [
  { kind = "session-name", min-cols = 65 },
  { kind = "time", format = " %H:%M ", min-cols = 65 },
  { kind = "button", label = "+ session", action = "new-session", min-cols = 65 },
  { kind = "switch", max-cols = 64 },
]
```

The shipped bar uses this: at 64 columns or fewer, session name, clock and
`+ session` give way to the `agents` chip.

### Styles and colours

A colour is a name, `#rrggbb`, an ANSI index, or `theme.<slot>` following a
[theme](./themes.md#override-one-slot) slot. The shipped bar uses theme slots,
so a theme recolours it with the chrome.

## The sidebar

**Agents** lists agents under filter chips (`all`, `this`, `need`);
**Sessions** lists sessions with the current one's tabs nested, grouped by
machine. Click a row to go there. <kbd>C-a</kbd> <kbd>a</kbd> steps the
filter, remembered across attaches. Plugins can add fixed sections between
the panels. A tab or agent row whose pane nobody has seen carries its
[unseen mark](./scripting.md#unseen-marks): `✓` finished, `•` bell, a faint
`·` printed. Status-bar tabs show the same marks.

Hidden, the sidebar folds to a three-column rail: agents needing you (click
for the agents list), a dot per session colored like its Sessions row with
the current one on the selection bed (click to switch), and `›` on the
bottom row to reopen. `rail = false` hides it.

```toml
[sidebar]
width = 0           # 0 adapts to a quarter of the terminal, 28 to 40 columns
position = "right"
agents-share = 50   # percent of the height for Agents; 0 drops the panel
rail = true         # hidden, keep the three-column rail
```

**`[sidebar]` applies on attach**, not reload: detach and attach again.

Below the sidebar's width plus `[chrome] min-pane-cols`, the strip folds to
the rail (or yields when even the rail won't fit); showing it where it can't
fit rings the bell. <kbd>C-a</kbd> <kbd>A</kbd> or the `agents` chip opens
the agents list full-screen instead.

With `hosts = true`, Sessions lists every machine you use, refreshed every
`hosts-refresh-secs` by `phux ls --all --json`; `hosts-provider` replaces
that command with any argv printing the same JSON.

## Breakpoints

`[chrome]` `compact-cols` and `compact-rows` are the sizes at or below which
popups fill width or height instead of floating; `min-pane-cols` is the pane
width the sidebar must leave. `0` turns a threshold off.

## Notifications

`[notifications]` notifies when an agent blocks or asks for you, and once
when a working agent finishes (cancelled if you look first). `mode` is
`terminal` (OSC, reaching your desktop over SSH), `system`, `bell`, or
`off`. `terminal-protocol = "auto"` guesses the OSC dialect; over SSH pin
`osc9`, `osc777`, or `osc99`. Inside tmux it needs
`set -g allow-passthrough on`. A `warn` or `error`
[note](./scripting.md#notes) for an unseen pane notifies the same way.

### Muting a pane

```sh
phux notify-mode @4 off              # this pane
phux notify-mode work unread-only    # every pane in session "work" now
phux notify-mode @4 on
```

`unread-only` keeps state, badges, and counts but raises no toast, sound, or
system notification; `off` also drops the pane from counts such as the
Dock's. The server stores the mode in `phux.notify/v1` metadata, honoured by
every client and preserved across `phux upgrade`. A session, tab, or tag
target sets its current panes; later panes start `on`.

## Debugging

`phux config check` reports unknown widget kinds or options (with a
suggestion) and `min-cols` above `max-cols`, at paths like
`status.right[0]`. A bar that fails to build shows the error in its place,
and `phux config reload` refuses the file.
