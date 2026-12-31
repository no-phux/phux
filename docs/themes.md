---
group: customize
order: 2
nav: Change themes
---

# Themes

Themes change the status bar, sidebar, borders, pickers and popups; programs
in panes keep your terminal's colours.

phux has the desktop app's themes built in:

```sh
phux theme list
phux theme set nord
phux theme show
```

To try a palette of your own, save the [example](#write-a-theme) as
`colors.toml` and run `phux theme set --file "$PWD/colors.toml"`.

## Install and select

A theme is a directory with an [Omarchy](https://omarchy.org) `colors.toml`
at its root; any Omarchy theme works unchanged. `phux theme install` takes a
git URL, a directory, or a converted Ghostty or OpenCode theme file (`.json`,
terminal or desktop kind). An OpenCode theme drawing both modes installs as
`NAME` and `NAME-light`. Nothing runs. [Plugins](./plugins.md) can ship
themes. For one name, an installed theme wins over a plugin's, and both win
over a built-in one.

`[theme]` selects a palette with `name` (any in `phux theme list`) or `file`
(any `colors.toml`); `file` wins if both are set.

```toml
[theme]
name = "nord"                                                     # a name in phux theme list
# file = "~/.local/state/omarchy/current/theme/colors.toml"      # any colors.toml on disk
```

`phux theme set NAME` or `--file PATH` writes one key, removes the other,
and signals a reload. Pointing `file` at Omarchy's current theme follows its
switcher ([`phux omarchy setup`](./distros.md#omarchy) wires the repaint
hook). The desktop app wears the same theme until you choose another one in
the app. With nothing selected, the chrome uses the house look (`phux`, or
`phux-light` in light mode).

Edits to the selected `colors.toml` apply live: the terminal client notices
a save within about a second and repaints; an unparsable save is ignored and
the last good theme stays.

`phux theme list` marks the selected theme with `*`; `phux theme show [NAME]`
prints resolved colours and foreground-on-background contrast, flagging
anything under 4.5:1.

## Write a theme

Each key in `colors.toml` is `#rrggbb`. The base colours suffice:

```toml
mode = "dark"
accent = "#bef264"
selection = "#293628"
background = "#0f1218"
foreground = "#c9d1dc"
red = "#f87171"
yellow = "#fde047"
green = "#86efac"
cyan = "#67e8f9"
blue = "#7aa2f7"
magenta = "#c4b5fd"
```

phux derives the rest as Omarchy does: `bright_*` and darker backgrounds,
legacy `bg`, `fg`, `color0`..`color15` aliases, and `blue` for a missing
`accent`. Without `mode`, `light.mode` beside `colors.toml` or a light
background makes it light. An underivable colour fails the load and the
error names it.

## How a theme is resolved

The [design-language solver](./design-language.md) turns the palette into
roles: `background` ground, `foreground` body text and its dim/faint tiers,
`accent` focus, `selection` the selected row, and `yellow`, `blue`, `green`,
`red` the needs-you, working, done and failed tones. Colours move toward
black or white only as far as needed to clear their floor (4.5:1 text, 5:1
status tones) on every panel and wash; a theme that already clears keeps its
colours. A grey accent quieter than unfocused labels (Omarchy's Vantablack)
gives focus body text, so focus is never the dimmest thing on screen.

The result is fitted to the terminal:

- 24-bit (`COLORTERM=truecolor` or `24bit`): as solved.
- 256 colours: snapped to entries 16 to 255 (never 0 to 15, which you may
  remap), stepping further if snapping costs contrast.
- 16 colours: a semantic ANSI map per background; selection in reverse video.
- `NO_COLOR` (non-empty) or `TERM=dumb`: no colour. Every state also has a
  mark and word.

At attach phux asks the terminal for its background (OSC 11) and solves
against it; for the house look the reply also picks light or dark. Without a
reply, `COLORFGBG` picks the mode, else dark.

## Override one slot

Every other `[theme]` key overrides one chrome slot and always wins; slot
names and values are in the `[theme]` block of the
[annotated defaults](./reference/config.md#the-annotated-default-config).

```toml
[theme]
name = "nord"
accent = "#ff9e64"
surface = "reset"        # transparent sidebar, status bar, and modal fill
```

A colour is a name (`"cyan"`), hex, an ANSI index (`"12"`), or `"reset"`. A
slot you set is used exactly, never snapped, so on a terminal without 24-bit
colour use an index or name and keep it above 4.5:1 against `surface`.
Status-bar widgets can name a slot as `theme.<slot>`
([Styles](./status-bar.md#styles-and-colours)).

## Debugging

`phux config check` flags unknown slots (with the nearest name), unparsable
colours, and a `name` or `file` that loads no theme. phux ignores a bad slot,
but a missing `name` makes `phux config reload` refuse the file.

```text
theme.acent: unknown name: unknown theme slot `acent` (did you mean `accent`?); the override is ignored
```
