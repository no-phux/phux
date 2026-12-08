# What Phux Rune does

Everything the desktop app does, feature by feature. [README.md](./README.md)
installs it; [Getting started](../../docs/getting-started.md#in-the-desktop-app)
covers the first keys.

## What it does

The app finds `phux` (`--phux`, `PHUX_BIN`, `~/.local/bin`,
`/opt/homebrew/bin`, `/usr/local/bin`, `~/.cargo/bin`, then `PATH`), starts or
reuses the server with `phux server --ensure`, and attaches the most recent
session (or `--session NAME`). It never creates a session on its own.

- **Getting started.** An installed app's first connection walks through
  five steps in the terminal area: **Welcome**; **Look** (colour scheme,
  sidebar, themes and, on macOS, a Glass slider from solid to Liquid Glass
  behind the window chrome, all applied live); **Agents** (`phux skill
  setup --json`; on macOS also permissions, with a sheet that opens each privacy pane with
  `phux server permissions --open SERVICE`, offers the server's app to drag
  in, and polls until it is granted); **Bring your setup**, shown only with
  Claude Code, Codex or OpenCode installed (`phux migrate --json --agent ID`
  opens the agent's pane beside it; key bindings move, themes and fonts
  don't); and **All set**, which starts an agent it found (**Start Claude
  Code here**, after `phux skill setup`) in a session of its own through
  your login shell, or offers the keys tour when none is installed, with
  three keys from the keymap. Enter
  continues; Escape goes back. A quit resumes at the same step. An older
  phux reads **Update phux to enable this**. **Get Started** in the palette
  or Settings reopens it; runs aimed at a server never open it on their own.
- **Machines.** The switcher under the sidebar's title moves the window to
  any machine in the CLI's registry; the choice is remembered, and sessions
  keep running wherever they are. On desktop, automatic refreshes of expanded
  machines pause while the window is offscreen and resume when it returns;
  connections and completed responses still drain. **Add a machine** takes `me@host`, a
  machine from your tailnet or a host from `~/.ssh/config`, and runs
   `phux host add --install` over the ssh access you already have.
   **Set up** waits for an address or SSH alias, and stays unavailable while
   another setup is running; the address field remains editable.
  Onboarding offers the same hosts to tick and sets them up one by one. A window shows one machine at a time. On a new
  computer the local server is empty, so sessions living elsewhere appear
  only once that machine is added. Opening a `phux://connect?...` or
  `https://phux.sh/connect?...` link from `phux pair` (relay links too)
  opens Machines asking to pair with where it dials; **Pair** runs
  `phux host add NAME --code -` and moves the window there, and a bad or
  spent link says why. On Linux a later plain launch, or one a link
  starts, goes to the running window instead of opening another; runs
  given `--session`, `--socket` or `--phux` still open their own.
- **Pair a phone.** Settings → **Remote Hosts**, **Pair a Phone** in the
  palette, or the card on onboarding's last step shows a QR and a copyable
  link from `phux pair --json --enroll`, with its expiry counting down and
  **New code**. It says which network the phone uses (tailnet, local
  network or relay). When remote access is off it says what turning it on
  means and waits for **Allow phones to connect** (`--enable`). With no
  tailnet it offers **Get Tailscale** instead; other refusals are one
  sentence with **Copy details**. **Paired
  devices** lists what `phux pair ls` says can connect; **Revoke** runs
  `phux pair revoke` so that device can't connect again.
- **Updates.** Settings → **About & Updates** controls automatic checks,
  local phux management, and the phux release channel. Downloads and server
  handoffs still need a click. [Updates and release channels](./UPDATES.md)
  covers the channels, verification, restart behavior, and the app's own feed.
- **Diagnostics.** Panics, startup and update outcomes are logged on this
  computer, with credentials and your home directory removed: `rune-panic.log`,
  `rune.log` and `rune-update.log` in `~/Library/Logs/Phux`, or
  `$XDG_STATE_HOME/phux-rune` (`~/.local/state/phux-rune`) on Linux. **Copy
  diagnostics** in Settings puts them on the clipboard with the app's state.
  Nothing is ever sent anywhere.
- **Inbox.** ⌘I opens one drawer of everything waiting on you, across every
  session: what agents are asking, with their suggested answers (click, or
  ⌘1–⌘9) and a reply field; actions the server is holding for approval
  (⌘↩ approves, ⌘⌫ denies; plain Return never does); finished agents and
  failed commands. Answers go through the runtime's stale-question gate, so
  a reply can't land on whatever the agent moved on to. The focused pane
  shows its agent's question as a card you can answer with a click.
- **Notifications.** When something needs you and you can't see it, the
  installed app posts a notification once (macOS, or on Linux through
  `notify-send`); clicking it goes there, and it is withdrawn when answered
  or seen. The Dock icon counts what's waiting.
- **On the Mac.** Open With, Finder services, a Dock menu, AppleScript and
  the privacy prompts: [MAC.md](./MAC.md).
- **Tabs.** The session's tabs, shared with the terminal UI.
  ⌘T opens a terminal in a new tab, ⌘1–⌘9 switch, clicking the shown tab
  goes back, double-click renames, and a drag reorders them on the server. The strip appears from two tabs up; a
  dot marks a tab that needs you, and a jump from anywhere lands on the
  right tab.
- **Sidebar.** Compact sessions and their panes, always visible locally,
  each with its tool's icon and whether it needs you. Sessions and panes
  drag separately.
  ⌘J jumps to what needs you; ⌘B folds the sidebar.
  [Sidebar navigation](./SIDEBAR.md) covers states, child panes, session actions
  and moving work between sessions.
- **Command palette.** ⌘K (or ⌘P) reaches every terminal, session and
  action by fuzzy search. **Keyboard Shortcuts: Essentials** lists the keys
  worth learning first, each row runnable, with every chord one row further;
  the first time a window connects, a tip offers it. Hovering **+ Terminal**
  or **+ Session** at the foot of the sidebar shows their keys in a tooltip,
  without shifting either button.
- **Changes.** **Show Changes** in the palette opens what Git says changed
  in the focused terminal's checkout: the branch, each staged, unstaged and
  untracked file, and the picked file's diff. ↑ and ↓ pick a file, `r` or
  **Refresh** reads again, Escape closes. It only reads; nothing is staged
  from here. A diff over 2,000 lines shows its start and says so.
- **Popup.** **Popup…** in the palette runs a command you type in a floating
  terminal, in the focused terminal's folder, until it exits or you press ⌘W.
- **Quick terminal.** Turn it on in Settings › Terminal (or set
  `quick-terminal = "ctrl+backquote"`, any chord, in `[rune]`), and that
  chord drops a terminal over whatever app is in front, without switching to
  this window, and hides it again; so does clicking away. Recording a new
  chord applies at once, and a chord something else holds is refused with
  who holds it, when that's known. It holds the `quick` session on this
  computer. Rune reserves that session name: an existing session named
  `quick` is reused, and sessions with that name are left out of the main
  window's sidebar and palette even when the quick terminal is off. Rename
  unrelated sessions to keep them listed. `quick-terminal-size`
  and `quick-terminal-edge` size it and pick the top or bottom of the
  display. **Move to a Tab** in its palette moves the terminal into this
  window's session. While the chord is on, closing this window keeps the app
  for the chord, and the Dock brings it back
  ([config](../../docs/config.md#rune)).
- **Insert Path.** ⌥; (or ⇧⌘I) opens a picker at the cursor that searches
  the focused pane's folder on the machine it runs on. Return types the path at the prompt as one shell word, relative to
  that folder and quoted only when it must be.
- **Splits.** The selected session's arrangement is the server-stored split
  tree the terminal UI uses, so both show the same layout. Each pane floats
  as its own rounded glass card, the one with the keyboard raised.
  Split, move between panes, zoom one, drag the gutters between cards; new
  splits and ratios are written back to the server. A split shows at its
  size before the server answers.
- **Terminal.** The runtime's draw list: colours, bold and italic,
  underlines, box and block glyphs, wide characters, cursor (with blink) and
  selection, on device-pixel cells. Each pane follows its own size. Programs
  that track the mouse get it; the wheel scrolls history, or sends arrows in
  full-screen programs that keep DEC 1007 on (a setting turns that off).
  Input methods compose at the cursor. Kitty images draw over their cells
  (under the text for a negative z), placeholders included, with one upload
  per image or frame.
- **Find.** ⌘F searches the focused pane's loaded history, newest first:
  ↩ and ⌘G walk back, ⇧↩ and ⌘⇧G forward, Aa toggles case, ⌘E searches
  for the selection. The match is selected and scrolled to.
- **Images and files.** Paste an image, paste or drop files, or take a
  screenshot straight into a pane ([IMAGES.md](./IMAGES.md)).
- **Links.** Hold ⌘ over a URL (or an OSC 8 hyperlink) to underline it and
  see where it goes in the title bar; ⌘-click opens it. On the phone form a
  tap on a link opens it, and a drag across one still selects. URLs wrapped
  across rows count. Paths to files that exist count too, absolute, `~/` or
  relative to the pane's directory, with or without a `:line:col` suffix;
  ⌘-click opens the file with its default app. A pane on another machine
  links paths only for a [handler](../../docs/plugins.md#link-handlers).
- **Plugins.** Enabled [plugins](../../docs/plugins.md#what-each-client-draws)
  add their actions to the palette and, on Linux and macOS, their
  `[[sidebar]]` sections and `[[widgets]]` to the desktop window. A section
  is a heading over its reserved rows below the session list, one row per
  terminal its `format` resolves for; a press shows it. A short window drops
  sections, last declared first, before the list gives up rows. `exec` and
  `text` widgets show plain words in the title bar.
- **History.** Scrolled back, a pane shows where it is in its history and a
  pill back to the live tail that counts the lines that arrived meanwhile.
- **Settings.** The sliders button at the right of the desktop title bar
  opens Settings, even with the sidebar folded. ⌘, (Ctrl-Shift-, on Linux)
  and **Settings** in the command palette open it too. It has grouped
  Appearance, Terminal, Notifications,
  Remote Hosts, Developer, and About & Updates sections, with local navigation
  on desktop and category drilldown on phone. Search Settings matches names,
  descriptions, categories and current values across all sections, including
  useful aliases such as **font**, **zoom**, and **colours**. **Theme**
  opens the existing live-preview palette; Return keeps a choice and Escape
  restores the old theme, both returning to Settings. **Font** steps through
  the system monospace, the bundled JetBrains Mono and two the platform ships;
  `font_family` in Rune's prefs can name any installed family, and one that
  isn't installed shows the system's. **Interface size** (Appearance, 80% to
  200%) scales the sidebar, tabs, palette and Settings and leaves the
  terminal's text alone. Font, text size, interface size, glass,
  notifications, Option as Meta (macOS), copy on select, wheel arrows, and
  close confirmation are remembered immediately. A `[rune]` table in
  `config.toml` overrides any of them, and sets the sidebar's width
  ([config](../../docs/config.md#rune)). Diagnostics stays available in development builds; update errors
  and protocol warnings remain visible during search. A program's own OSC
  colours beat the theme. A soft upper edge and wider lower fade show where
  more settings are hidden. Keyboard-revealed controls stay clear of the fades;
  an edge with no hidden content stays opaque.
- **Themes.** The palette switches themes by name (`nord`) and **Change
  Theme** lists them with each one shown live as the highlight moves:
  Return keeps it, Escape puts the old one back. A Ghostty config on this machine (`theme`,
  `config-file` includes, `palette`, `background`, `foreground`,
  `cursor-color`) is read at launch and offered as the **Ghostty** theme.
  On Omarchy, the **Omarchy** theme
  takes the current Omarchy theme's colours and accent, repaints within
  seconds when you switch Omarchy themes, and is the default until you pick
  another. `just rune-demo` films the themes into
  `clients/rune/demo/themes.mp4`.
- **Sessions.** ⇧⌘S switches session by name, or creates one with the name
  you typed. Double-click a session to rename it; the palette also renames
  tabs and ends sessions.
- **Typing.** What you type shows as typed while the server confirms it,
  never underlined.
- Closing the window detaches; the server and its programs keep running. The
  window title follows the focused terminal.

## Keys and mouse

Every command, its `[rune.keys]` name and its keys on macOS and Linux are in
[Desktop app shortcuts](../../docs/reference/app-keys.md), generated from the
app's command table. The mouse adds:

| Mouse (macOS) | Action |
| --- | --- |
| ⌘-click | Open the link under it |
| ⌥-click | Move a shell prompt's cursor there |
| Drag, double- and triple-click | Select by cell, word, line (Shift selects over mouse-tracking programs) |

On Linux the same chords use Ctrl-Shift (split down is Ctrl-Shift-E, copy
mode Ctrl-Shift-X, Ctrl-click opens links); plain Ctrl chords go to the shell. Ctrl and Alt chords follow the key's
position, so Ctrl-C is ^C on any layout.

In a text field, use the native editing keys: ⌘C/V/A on macOS, plain
Ctrl+C/V/A on Linux, where Shift+Insert (Omarchy's Super+V) also pastes
into the field. Terminal clipboard chords never act on the terminal
behind a focused Find field.

On macOS, **Option as Meta** makes Option chords reach the terminal instead
of composing layout characters. Native text fields keep normal Option input.

A paste with line breaks into a program without bracketed paste would run
each line; the window asks first (Return pastes, Esc cancels).

## Read-only mirrors

Markdown documents render with bundled [tmd](https://github.com/jtnk/tmd),
with a source switch and a [replaceable renderer](../../docs/config.md#markdown-viewer).
The first adapter uses print mode in the native document pane, not a second
terminal or browser runtime.

The palette opens AccessibilityTree and PixelSurface resources beside
terminals, and can start a page, tree or surface producer.
[MIRRORS.md](./MIRRORS.md) covers live and read-only mirrors and starting a
source.
