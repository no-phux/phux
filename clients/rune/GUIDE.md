# What the phux app does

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
  setup --json`; on macOS also permissions, granted in one pass: **Grant**
  opens the first missing privacy pane with `phux server permissions --open
  SERVICE`, and as each is granted the next pane opens by itself, the window
  staying beside System Settings until the last. The sheet offers the
  program the server's access goes to, to drag in, and says so when that is
  a bare file rather than the signed phux Server; a server outside an
  installed phux Server is moved into it first (`phux upgrade`). A grant made
  while the server ran reaches its panes after **Restart server to apply**
  (`phux server restart`), which the pass does itself when nothing is
  running); **Bring your setup**, shown only with
  Claude Code, Codex or OpenCode installed (`phux migrate --json --agent ID`
  opens the agent's pane beside it; key bindings move, themes and fonts
  don't); and **All set**, which starts an agent it found (**Start Claude
  Code here**, after `phux skill setup`) in a session of its own through
  your login shell, or offers the keys tour when none is installed, with
  three keys from the keymap. Enter
  continues; Escape goes back. A quit resumes at the same step. An older
  phux reads **Update phux to enable this**. **Get Started** in the palette
  or Settings reopens it; runs aimed at a server never open it on their own.
  On macOS **Manage Permissions**, in the palette, the Help menu and
  Settings, opens the permissions sheet by itself.
- **Hosts.** The switcher under the sidebar's title moves the window to
  any host in the CLI's registry; the choice is remembered, and sessions
  keep running wherever they are. On desktop, automatic refreshes of expanded
  hosts pause while the window is offscreen and resume when it returns;
  connections and completed responses still drain. **Add a host** takes
  `me@host`, one from your tailnet or from `~/.ssh/config`, and runs
  `phux host add --install` over the ssh access you already have.
  **Set up** waits for an address or SSH alias, and stays unavailable while
  another setup is running; the address field remains editable.
  Onboarding offers the same hosts to tick and sets them up one by one. An
  added host's sessions join the sidebar beside this computer's, and the
  window stays where it is until you open one. A
  window shows one host at a time. On a new computer the local server is
  empty, so sessions living elsewhere appear only once that host is added.
  Opening a `phux://connect?...` or
  `https://phux.sh/connect?...` link from `phux pair` (relay links too)
  opens Hosts asking to pair with where it dials; **Pair** runs
  `phux host add NAME --code -` and lists its sessions in the sidebar, and a bad or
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
  a reply can't land on whatever the agent moved on to. The focused pane's
  agent's question shows as a card you can answer with a click, in the
  window's one notification stack.
- **Notification stack.** Everything that comes and goes stacks bottom left,
  like a phone's notifications: toasts nearest the window's foot, the
  focused pane's question above them, an available update above that. Each
  is the same card, and each makes room for the next as it arrives or
  leaves. On a phone the stack hangs from the top of the terminal: the
  front notice, then the question.
- **Notifications.** When something needs you and you can't see it, the
  installed app posts a notification once (macOS, or on Linux through
  `notify-send`); clicking it goes there, and it is withdrawn when answered
  or seen. The Dock icon counts what's waiting.
- **On the Mac.** Open With, services, Dock, menu bar, notification
  replies, AppleScript, privacy: [MAC.md](./MAC.md).
- **Tabs.** The session's tabs, shared with the terminal UI.
  ⌘T opens a pane in a new tab, ⌘1–⌘9 switch, double-click renames, and a
  drag reorders tabs on the server. In a crowded strip, use the mouse wheel,
  hold a dragged tab at either edge to scroll, or click the chevron beside
  **+** to find a tab in this session by name or number. Rest the pointer
  on a tab for a moment to preview it: its state, what runs in it and where.
  Prefer a plain terminal? Fold the sidebar (⌘B): the tabs move to the top
  from the first one, with **+**, and the session's name heads them as a menu
  of every session to switch to. With the sidebar docked, the strip starts at
  two tabs. Clicking the active tab goes back to the last one.
- **Zoom.** ⌘+ (or ⌘=) and ⌘− change the terminal's text size and ⌘0
  restores the default. The sidebar, tabs and OpenCode keep the interface
  size, which ⌥⌘=, ⌥⌘− and ⌥⌘0 change on their own.
- **Sidebar.** Compact sessions and their panes, always visible locally,
  each with its tool's icon and whether it needs you. Sessions and panes
  drag separately.
  ⌘J jumps to what needs you; ⌘B folds the sidebar; folded, it comes
  out over the panes while the pointer rests on the window's left edge and
  goes when the pointer leaves it, and the tabs take the top with a session
  menu at their head, its dot lit while any session needs you.
  [Sidebar navigation](./SIDEBAR.md) covers states, child panes, session actions
  and moving work between sessions.
- **Command palette.** ⌘K (or ⌘P) reaches every pane, session and
  action by fuzzy search ([keys, menus and sequences](./KEYBOARD.md)).
  **Keyboard Shortcuts: Essentials** lists the keys
  worth learning first, each row runnable, with every chord one row further;
  the first time a window connects, a tip offers it. Hovering **+ Pane**
  or **+ Session** at the foot of the sidebar shows their keys in a tooltip,
  without shifting either button.
- **Changes.** **Show Changes** in the palette opens what Git says changed
  in the focused terminal's checkout: the branch, each staged, unstaged and
  untracked file, and the picked file's diff. ↑ and ↓ pick a file, `r` or
  **Refresh** reads again, Escape closes. It only reads; nothing is staged
  from here. A diff over 2,000 lines shows its start and says so.
- **Popup.** **Run command in popup…** in the palette runs a command you type in a floating
  terminal, in the focused terminal's folder, until it exits or you press ⌘W.
- **Quick terminal.** Turn it on in Settings › Terminal (or set
  `quick-terminal = "ctrl+backquote"`, any chord, in `[rune]`), and that
  chord drops a terminal over whatever app is in front, without switching to
  this window, and hides it again; so does clicking away. Recording a new
  chord applies at once, and a chord something else holds is refused with
  who holds it, when that's known. It holds the `quick` session on this
  computer. The app reserves that session name: an existing session named
  `quick` is reused, and sessions with that name are left out of the main
  window's sidebar and palette even when the quick terminal is off. Rename
  unrelated sessions to keep them listed. `quick-terminal-size`
  and `quick-terminal-edge` size it and pick the top or bottom of the
  display. **Move to a Tab** in its palette moves the terminal into this
  window's session. While the chord is on, closing this window keeps the app
  for the chord, and the Dock brings it back
  ([config](../../docs/config.md#rune)).
- **Insert Path.** ⌥; (or ⇧⌘I) opens a picker at the cursor that searches
  the focused pane's folder on the host it runs on. Return types the path at the prompt as one shell word, relative to
  that folder and quoted only when it must be.
- **Splits.** The selected session's arrangement is the server-stored split
  tree the terminal UI uses, so both show the same layout. Each pane floats
  as its own rounded glass card, the one with the keyboard raised.
  Split, move between panes, zoom one, drag the gutters between cards; new
  splits and ratios are written back to the server. A split shows at its
  size before the server answers.
- **Terminal.** The runtime's draw list: colours, bold and italic,
  underlines, box and block glyphs, wide characters, cursor (with blink) and
  selection, on device-pixel cells, with contrast, padding colour, palette,
  cursor and type in Settings. Each pane follows its own size. Programs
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
  relative to the pane's directory, with or without a `:line:col` suffix,
  and so do bare names an `ls` prints and names with spaces in them;
  ⌘-click opens the file with its default app, and ⌘Y shows it in Quick
  Look's own panel (⌘Y or space again closes it). A pane on another host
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
- **Settings.** The sliders button at the right of the desktop title bar,
  ⌘, (Ctrl-Shift-, on Linux) or **Settings** in the palette opens Settings:
  appearance, terminal, keyboard, notifications, remote hosts and more,
  searchable by name and value ([SETTINGS.md](./SETTINGS.md)).
- **Just the Terminal UI.** ⌥⇧⌘T, or the palette, swaps the window for one
  pane running the terminal UI on the session you were in, with no chrome;
  the same command or a detach brings the window back. A
  [scene](./SCENES.md) plays over the swap: `pixels`, `crt`, `melt`, or a
  WGSL script of your own in `~/.config/phux/scenes/`, picked in the palette.
- **Themes.** The palette switches themes by name (`nord`) and **Change
  Theme** lists them with each one shown live as the highlight moves:
  Return keeps it, Escape puts the old one back. Your Ghostty config is
  **Ghostty** (and **Ghostty Light**); Ghostty, iTerm and OpenCode
  theme files in `~/.config/phux/themes/` are themes too, and one you are
  showing repaints as you save its file. On Omarchy, **Omarchy** takes its colours and accent,
  follows a switch within seconds, and is the default until you pick
  another. `just rune-demo` films the themes into
  `clients/rune/demo/themes.mp4`.
- **Sessions.** ⇧⌘S switches session by name, or creates one with the name
  you typed. Double-click a session to rename it; the palette also renames
  tabs (an empty name restores the automatic one) and closes sessions.
- **Typing.** What you type shows as typed while the server confirms it,
  never underlined.
- Closing the window detaches; the server and its programs keep running. The
  window title follows the focused pane.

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

On macOS, **Option as Meta** (Settings → Terminal, or the palette) makes
Option chords reach the terminal as Esc-prefixed keys instead of composing
layout characters: **Off**, **Both**, **Left only** or **Right only**. Left
only keeps the right Option for characters such as `@` or `[` on a German
layout. Native text fields keep normal Option input.

A paste with line breaks into a program without bracketed paste would run
each line; the window asks first (Return pastes, Esc cancels).

## Read-only mirrors

The palette opens Markdown documents, rendered with bundled
[tmd](https://github.com/jtnk/tmd), and AccessibilityTree and PixelSurface
resources beside panes, and can start a page, tree or surface producer.
[MIRRORS.md](./MIRRORS.md) covers them and starting a source.
