# Settings

The sliders button at the right of the desktop title bar opens Settings, even
with the sidebar folded. ⌘, (Ctrl-Shift-, on Linux) and **Settings** in the
command palette open it too.

It has grouped Appearance, Terminal, Keyboard, Notifications, Remote Hosts,
Labs, Developer, and About & Updates sections, with local navigation on desktop and category
drilldown on phone. Search Settings matches names, descriptions, categories
and current values across all sections, including useful aliases such as
**font**, **zoom**, and **colours**.

Every setting is reachable from the keyboard, with macOS Keyboard navigation
on or off: Tab visits each switch, menu and stepper. The command palette lists
each setting by name with its value beside it: Return flips a
switch or steps a value in place, and opens Settings at a setting that has
more to choose.

- **Theme** opens the existing live-preview palette; Return keeps a choice and
  Escape restores the old theme, both returning to Settings.
- **Colour scheme** (Appearance) is Auto, Light or Dark, as onboarding offers
  it: Light and Dark pick a theme in that scheme, Auto follows the system.
- **Ground** (Appearance) picks what the sidebar, the title bar and the
  gutters between panes sit on: **Flat** (the theme's colour), **Gradient**
  (that colour warmed toward the theme's accent) or **Image**. **Ground
  picture** then chooses the picture, which is scaled to cover the window
  under a veil of the theme's colour so the sidebar stays readable. Panes
  never show it. Increase Contrast draws flat, and Liquid Glass shows
  instead when it is on.
- **Notifications** (Appearance) picks the corner of the panes where toasts,
  an agent's question and update notices stack: bottom left (the default),
  bottom right, top left or top right. The toasts keep nearest the edge.
  A phone's stack stays at the top of the terminal.
  `[rune] notifications-corner`, `sidebar-hover-peek` and `tab-previews`
  set the same three from `config.toml`.
- **Peek sidebar on hover** and **Tab previews** (Appearance) switch off the
  folded sidebar's hover peek and the card a resting pointer shows under a
  tab.
- **Colour scheme**, **Density**, **Font**, **Font features**, **Ground**, **Notifications** and **Liquid Glass** are pop-up
  buttons: a press opens the platform's menu over the row with the current
  value checked, and any value is one pick away. Where there is no native
  pop-up menu (Linux, the phone) the same choices open in the app's own menu
  at the row.
- **Font** offers the system monospace, the bundled JetBrains Mono and two the
  platform ships; `font_family` in Rune's prefs can name any installed family,
  which the menu then lists too, and one that isn't installed shows the
  system's.
- **Classic tabs** (Appearance) keeps the tab bar at the top from the first
  tab and hides the sidebar. It remembers your choice across launches. Turn
  it off to restore the previous layout. In a wide window, showing the
  sidebar also leaves Classic tabs. In a narrow one, the sidebar peeks over it.
- **Bigger Text**, **Smaller Text** and **Default Text Size** (⌘+, ⌘−, ⌘0)
  change only the terminal's text size and remember it. The interface size
  stays put. On Linux use Ctrl+Shift with =, − or 0.
- **Interface size** (Appearance, 80% to 200%) scales the sidebar, tabs,
  palette and Settings and leaves the terminal's text alone. On a Mac it is on
  top of the system's [Text size](./ACCESSIBILITY.md#display).
- On the desktop one Escape, ⌘W or ⇧⌘W closes Settings, even with a search
  typed, and takes no pane with it. On a phone Escape clears the search, then
  goes back a level.
- **Keyboard** lists every command with its shortcut; see
  [KEYBOARD.md](./KEYBOARD.md#settings--keyboard). Search finds a command by
  name, by its keys, or by **shortcut** and **keybinding**.

Font, text size, interface size, glass, notifications, Option as Meta (macOS),
copy on select, wheel arrows, and close confirmation are remembered
immediately. A `[rune]` table in `config.toml` overrides any of them, and sets
the sidebar's width ([config](../../docs/config.md#rune)).

Diagnostics stays available in development builds; update errors and protocol
warnings remain visible during search. A program's own OSC colours beat the
theme. A soft upper edge and wider lower fade show where more settings are
hidden. Keyboard-revealed controls stay clear of the fades; an edge with no
hidden content stays opaque.
