# Settings

The sliders button at the right of the desktop title bar opens Settings, even
with the sidebar folded. ⌘, (Ctrl-Shift-, on Linux) and **Settings** in the
command palette open it too.

Settings has grouped **Appearance**, **Terminal**, **Keyboard**,
**Notifications**, **Remote hosts**, **Labs**, **Developer** and **About &
updates** sections, with a category rail on desktop and category drilldown on
phone. Search matches names, descriptions, categories and current values
across all sections, including aliases such as **font**, **zoom** and
**colours**.

Every setting is reachable from the keyboard, with macOS Keyboard navigation
on or off: Tab visits each switch, menu and stepper. The command palette lists
each setting by name with its value beside it: Return flips a switch or steps
a value in place, and opens Settings at a setting that has more to choose.

- **Theme** opens the live-preview palette; Return keeps a choice and Escape
  restores the old theme, both returning to Settings.
- **Style** (Appearance, phone only) keeps the same colours while switching
  between Classic (raised controls) and Angular (flat, square controls).
  Classic remembers its own **Square corners** switch. Changing the theme
  leaves the style in place.
- **Colour scheme** (Appearance) is Auto, Light or Dark, as onboarding offers
  it: Light and Dark pick a theme in that scheme, Auto follows the system.
- **Ground** (Appearance) picks what the sidebar, title bar and gutters
  between panes sit on: **Flat** (the theme's colour), **Gradient** (that
  colour warmed toward the theme's accent) or **Image**. **Ground picture**
  chooses the picture, scaled to cover the window under a veil of the theme's
  colour so the sidebar stays readable; panes never show it. Increase Contrast
  draws flat, and Liquid Glass shows instead when it is on.
- **Notifications** (Appearance) picks the corner of the panes where toasts,
  an agent's question and update notices stack: bottom left, bottom right (the
  default), top left or top right. Toasts keep nearest the edge. A phone's
  stack stays at the top of the terminal.
- **Peek sidebar on hover** and **Tab previews** (Appearance) switch off the
  folded sidebar's hover peek and the card a resting pointer shows under a
  tab. `[rune]`'s `notifications-corner`, `sidebar-hover-peek` and
  `tab-previews` set those three in `config.toml`.
- **Colour scheme**, **Density**, **Font**, **Font features**, **Ground**,
  **Notifications** (corner), **Liquid Glass**, **Animation**, **Option as
  Meta**, **Undo Close time limit** and **Closing last tab** are pop-up
  buttons: a press opens the platform's menu over the row with the current
  value checked, one pick away. Where there is no native pop-up menu (Linux,
  the phone) the same choices open in the app's own menu at the row.
- **Font** offers the system monospace, bundled JetBrains Mono and two
  platform fonts (Menlo and Courier New on a Mac; DejaVu Sans Mono and
  Liberation Mono on Linux). `font_family` prefs or `[rune] font-family` can
  name any installed family, which the menu then lists too; one not installed
  shows the system's.
- **Classic tabs** is now the folded sidebar (⌘B): with the sidebar folded
  the tabs stay at the top from the first tab, headed by a session menu;
  showing the sidebar restores the sidebar layout. A saved Classic tabs choice
  folds the sidebar once. **Keep tabs shown with the sidebar folded**
  (Appearance) keeps the toolbar and tabs visible even when the toolbar
  otherwise shows only on hover.
- **Bigger Text**, **Smaller Text** and **Default Text Size** (⌘+, ⌘−, ⌘0)
  change only the terminal's text size and remember it; the interface size
  stays put. On Linux use Ctrl+Shift with =, − or 0.
- **Interface size** (Appearance, 80% to 200%) scales the sidebar, tabs,
  palette and Settings and leaves the terminal's text alone. On a Mac it sits
  on top of the system's [Text size](./ACCESSIBILITY.md#display).
- On the desktop one Escape, ⌘W or ⇧⌘W closes Settings, even with a search
  typed, and takes no pane with it. On a phone Escape clears the search, then
  goes back a level.
- **Keyboard** lists every command with its shortcut; see
  [KEYBOARD.md](./KEYBOARD.md#settings--keyboard). Search finds a command by
  name, by its keys, or by **shortcut** and **keybinding**.

Settings changes are saved immediately. A `[rune]` table in `config.toml`
overrides any saved setting (its row says **Set in config.toml**) and sets the
sidebar's width ([config](../../docs/config.md#rune)).

Update errors and protocol warnings stay visible during search, outside the
results list. A program's own OSC colours beat the theme. A soft upper edge
and wider lower fade show where more settings are hidden; keyboard-revealed
controls stay clear of the fades, and an edge with no hidden content stays
opaque.
