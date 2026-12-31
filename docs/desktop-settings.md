---
group: customize
order: 0.5
nav: Desktop app settings
---

# Desktop app settings

Change how the desktop app looks and behaves from your settings file.

There are two desktop apps: the older **Phux**, and
[**Phux Blood**](./blood-desktop.md), the 2.0 one. Phux reads every key on
this page. Phux Blood reads some of them, and keeps the rest of its choices
in `desktop.toml`, beside `config.toml`. `phux config check` accepts a key
that only the older app reads.

## Which app reads what

| `[rune]` key | Phux Blood |
| --- | --- |
| `font-family`, `font-size`, `line-height`, `minimum-contrast` | Reads it |
| `copy-on-select`, `option-as-meta`, `secure-input`, `menu-bar-icon` | Reads it |
| `notifications` | Reads it, unless `[notifications] mode` is set |
| `cursor-style` | Reads it, but a program that asks for a bar or underline gets it |
| `cursor-blink` | Reads only `"off"` |
| `ground`, `ground-image`, `glass` | Reads them for the whole app ([Behind the text](#behind-the-text)) |
| `new-window-screen` | Reads it on a Mac ([its section](#the-screen-of-a-new-app-window)). On Linux the desktop decides |
| `quick-terminal` | Reads it, until `desktop.toml` has a `quick-key` |
| `theme`, `[rune.keys]` | [Copies it once](./move-desktop.md#copied-once); then `theme` and `[keys]` in `desktop.toml` count |
| `[rune.activity]`: `notify` | Copies it once, when it is `false` for both `done` and `failed`; then `notify-ended` in `desktop.toml` counts |
| `bold-is-bright`; `[rune.activity]`: `sound` | Depends on the build. Early 2.0 builds skip the first, and take only the `sound` of `bell`, as on or off |
| `motion` | No. `desktop.toml` has `motion` (`"smooth"` or `"snappy"`) and `motion-smoothing` (`"off"` to `"high"`) |
| `cursor-rounded`, `cursor-smooth` | No. `desktop.toml` has `cursor-rounded` and `cursor-motion` |
| `padding-color`, `extended-palette`, `cursor-thickness`, `display-p3` | No |
| `cell-width`, `font-weight`, `font-features` | No |
| `tab-bar`, `tab-previews`, `folded-tabs-shown`, `title-bar` | No |
| `sidebar-width`, `sidebar-hover-peek`, `notifications-corner` | No |
| `smooth-scroll`, `trackpad-gestures` | No |
| `quick-terminal-private`, `chief`, `ssh-agent`, `answer-hold-ms` | No |
| `markdown-viewer`; `badge` and `bounce` in `[rune.activity]` | No |
| `[sidebar] view` and `[sidebar.views]` | No |

## The settings

In the older app, `[rune]` overrides saved preferences at launch. Enable
Settings › Developer › Developer mode there to use **Copy Settings as TOML**
in the palette. See [`RuneCfg`](./spec/config.schema.json) for types and
[effective limits](./config-results.md#effective-limits) for what the older
app does with a number out of range. Phux Blood says so and uses the usual one.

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
answer-hold-ms = 3000             # an answer waits this long, with Undo; 0 sends at once
```

`motion`, in the older app: `snappy` runs the springs a fifth quicker, `off`
lands changes at once; Reduce Motion turns it off. Settings → Appearance → Animation changes
it while the key is unset.

The terminal's look:

```toml
[rune]
minimum-contrast = 3.0            # WCAG ratio text keeps on its background; 1 is off
bold-is-bright = true             # bold text in colours 0-7 uses 8-15 (off by default)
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
In the older app, Increase Contrast raises the floor to at least 4.5, any
`cursor-style` other than `"program"` overrides the program, and ligature
features are dropped.

### Behind the text

In [Phux Blood](./blood-desktop.md) these keys are for the whole app, its
panes too. Settings › Appearance has them as **Background** and
**Transparency**:

```toml
[rune]
ground = "image"                       # "flat" (default), "gradient" or "image"
ground-image = "~/Pictures/dusk.jpg"   # begins with / or ~/; it covers the app
glass = 20                             # percent that shows through the theme's color
```

- With a picture, `glass` is how much of it shows. Without the key it is as
  much as the text allows.
- Without a picture, `glass` is how much of the desktop shows, with no blur:
  20 is an opacity of 0.8. On Linux that needs Wayland and a Vulkan driver;
  elsewhere the app stays solid. With `pane-material = "glass"` in
  `desktop.toml` it is frosted on macOS.

Text stays readable: less shows than you asked for when the theme's text
would fall under a contrast of 4.5, or its quiet words under 3.
`minimum-contrast` counts against the darkest and the lightest place behind
the text. Cells with a color of their own keep it.

Bring a theme of your own, from a Ghostty or OpenCode file too, with
[`phux theme install`](./themes.md#install-and-select).

Your own themes are files in a `themes` folder beside `config.toml`
(`~/.config/phux/themes/`): Ghostty's (no extension or `.ghostty`), iTerm's
(`.itermcolors`) and OpenCode's (`.json`). They stand in Settings, Color
schemes, by the name of the file; in `desktop.toml` it is
`theme = "file:<name>"`. An OpenCode file with both modes is `<name>` and
`<name>-light`. A theme follows its file a few seconds after a save. Only a
background is needed: a text colour or a hue that is missing comes from
Catppuccin, Mocha or Latte, and the list says how many did. A file that can't be
read is listed with the reason. A Ghostty file's `bold-color`, or `bold` in a
`colors.toml`, colours bold text that has no colour of its own. The terminal client takes the same files:
`[theme] file = "~/.config/phux/themes/<name>"` in `config.toml`.

`quick-terminal` shows a `quick` session over the front app;
`phux attach quick` reaches it. `ssh-agent` supplies the agent to the older app
opened from the Dock, which misses your shell's `SSH_AUTH_SOCK`
([SSH](./ssh.md)).
In the older app, `smooth-scroll` and `trackpad-gestures` stay on unless false,
and `[rune.keys]` binds the shortcuts ([Key bindings](./keys.md#rune-shortcuts)).

## The screen of a new app window

On a Mac with several screens, `new-window-screen` says which one a new app window
opens on:

```toml
[rune]
new-window-screen = "mouse"       # "current" (default), "mouse" or "main"
```

| Value | A new app window opens |
| --- | --- |
| `"current"` | A step beside the newest one |
| `"mouse"` | On the screen with the pointer |
| `"main"` | On the main display of System Settings › Displays |

When the newest one is on that screen already, the next opens a step beside it, as
with `"current"`. What was open last time comes back to that screen too. When Phux
Blood had several open, each comes back where it was.

On Linux Phux Blood leaves the place to the desktop. Wayland lets no app choose it,
so look for this setting in your desktop or compositor.

## Program activity

[The table above](#which-app-reads-what) says which of these Phux Blood reads.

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

A sound comes with its notification, so not for a pane in view. A bell is heard from
any pane, in view or not, unless you muted it. `[notifications] sound = true` gives
`blocked`, `failed` and `done` the alert sound; a bell has only its own. A name is a sound of the system: on a Mac one from `~/Library/Sounds`,
`/Library/Sounds` or `/System/Library/Sounds`, on Linux one from the sound theme,
such as `"message"`. A file starts with `/` or `~/`. When one can't be played, you hear
the system's alert, and the app says so once.
`phux config set rune.activity.bell.sound Glass` writes one for you.

`working` has no table: work under way never interrupts. Settings →
Notifications turns all of them off at once.

## Markdown viewer

This is for the older app. Phux Blood draws Markdown itself and runs no other
renderer.

Markdown documents render through bundled tmd by default; **Source**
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

Only the older app has these.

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
