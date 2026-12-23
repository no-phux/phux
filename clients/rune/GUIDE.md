# What the phux app does

Everything the desktop app does, feature by feature. [README.md](./README.md)
installs it; [Getting started](../../docs/getting-started.md#in-the-desktop-app)
covers the first keys.

## What it does

The app finds `phux` (`--phux`, `PHUX_BIN`, `~/.local/bin`,
`/opt/homebrew/bin`, `/usr/local/bin`, `~/.cargo/bin`, then `PATH`), starts or
reuses the server with `phux server --ensure`, and attaches the most recent
session (or `--session NAME`). It never creates a session on its own.

- **Getting started.** The first run of an installed app walks through steps
  in the terminal area: **Welcome**; **Look** (colour scheme, sidebar, theme
  and, on macOS, a Glass slider, all applied live); **Agents** (`phux skill
  setup --json` — the *phux agent skill* card —, optional *Open agents in
  phux* shims from `phux agent install-shim --all --json`, and on macOS
  **System permissions**); **Bring your setup** (shown when Claude Code, Codex
  or OpenCode is present: `phux migrate --json --agent ID` opens the agent's
  pane beside it; key bindings move, themes and fonts don't); **Add your other
  hosts** (hosts from your SSH config and tailnet, ticked and set up one by
  one); and **You're ready to start** — **Open a pane**, **Start Claude Code**
  (or Codex, OpenCode, Pi) in a session of its own through your login shell,
  three keys from the keymap with every chord a row further, and a **Pair a
  phone** card. On Linux it also offers to keep sessions running after logout.

  Enter continues and **Back** returns; Escape steps back (skipping on
  Welcome); a quit resumes at the same step. An older phux reads **Update phux to enable
  this**. **Get Started** in the palette or Settings reopens the guide; runs
  aimed at a server never open it on their own. On macOS **Manage
  Permissions** (palette, Help menu and Settings) opens the permissions sheet
  directly. The sheet lists Full Disk Access, Screen Recording and
  Accessibility, each with its own **Grant…**, plus **Grant all**. A pass
  opens the first missing System Settings pane with `phux server permissions
  --open SERVICE`, keeping the window beside it until the last; it moves a
  server outside the installed phux Server into it (`phux upgrade`) and
  restarts an idle server at the end (`phux server restart`). A grant made
  while the server was running reaches the panes after **Restart server to
  apply**. The program the access belongs to is shown to drag into the list,
  and a bare file (Homebrew, a source build) is named as that exact file.
- **Hosts.** The switcher at the top of the sidebar moves the window to any
  host in the CLI's registry; the choice is remembered and sessions keep
  running where they are. Hidden windows pause automatic refreshes of expanded
  hosts while connections and completed responses still drain. **Add a host**
  takes `me@host`, a tailnet member, or a `~/.ssh/config` entry and runs
  `phux host add --install` over the SSH access you already have. **Set up**
  and its address field stay usable while another setup runs. An added host's
  sessions join the sidebar beside this computer's, and the window stays put
  until you open one; a window shows one host at a time. A new computer's
  local server is empty, so sessions elsewhere appear once that host is added.
  A `phux://connect?...` or `https://phux.sh/connect?...` link from `phux
  pair` opens Hosts asking to pair with where it dials; **Pair** runs `phux
  host add NAME --code -`, lists its sessions, and a bad or spent link says
  why. On Linux a later plain launch, or one a pairing link starts, goes to
  the running window instead of opening another; runs with `--session`,
  `--socket` or `--phux` still open their own.
- **Pair a phone.** Settings → **Remote hosts**, **Pair a Phone** in the
  palette, or the card on onboarding's last step offers a QR and copyable link
  from `phux pair --json --enroll`, with its expiry counting down and **New
  code**. It says which network the phone uses (tailnet, local network, relay
  or direct). With remote access off it says what allowing means and waits for
  **Allow phones to connect** (`--enable`). With no tailnet it offers **Get
  Tailscale**, **Check again**, and pairing without Tailscale. Other refusals
  are one sentence with **Copy details**. **Paired devices** lists what `phux
  pair ls` says can connect; **Revoke** runs `phux pair revoke`.
- **Updates.** Settings → **About & updates** controls automatic checks,
  local phux management and the phux release channel. Downloads and server
  handoffs need a click. [Updates and release channels](./UPDATES.md) covers
  channels, verification, restart behavior and the app's own feed.
- **Diagnostics.** Panics, startup and update outcomes are logged locally with
  credentials and your home directory removed: `rune-panic.log`, `rune.log`
  and `rune-update.log` in `~/Library/Logs/Phux`, or
  `$XDG_STATE_HOME/phux-rune` (`~/.local/state/phux-rune`) on Linux. **Copy
  diagnostics** in Settings puts them on the clipboard with the app's state.
  Nothing is sent anywhere.
- **Inbox.** ⌘I opens one drawer of everything waiting across every session:
  agent questions with suggested answers (click, or ⌘1–⌘9) and a reply field;
  actions the server holds for approval (⌘↩ approves, ⌘⌫ denies; plain Return
  never does); finished agents and failed commands. Answers go through the
  runtime's stale-question gate, so a reply can't land on whatever the agent
  moved on to. The focused pane's agent question also appears as an answerable
  card in the notification stack.
- **Notification stack.** Toasts, the focused pane's question and an
  available update stack in one corner of the panes — bottom right by default,
  chosen in Settings → Appearance → **Notifications** — each making room
  for the next. Desktop toasts are a compact single line; click one for
  full details and actions. Routine desktop closes stay quiet; Undo Close
  remains in the menu and on ⇧⌘T. Toasts sit nearest the edge, then the
  question, then the update. On a phone the stack hangs from the top of the
  terminal: front notice, then question.
- **Notifications.** When something needs you while you are elsewhere, the
  installed app posts a notification once (macOS, or Linux through
  `notify-send`); clicking it goes there, and it is withdrawn when answered or
  seen. The Dock icon counts what's waiting.
- **On the Mac.** Open With, services, Dock, menu bar, notification replies,
  AppleScript, privacy: [MAC.md](./MAC.md).
- **Tabs.** The session's tabs are shared with the terminal UI. ⌘T opens a
  pane in a new tab, ⌘1–⌘9 switch, double-click renames, and a drag reorders
  tabs on the server. In a crowded strip use the wheel, hold a dragged tab at
  either edge to scroll, or click the chevron beside **+** to find a tab by
  name or number. Resting the pointer on a tab previews its state and what
  runs in it. Prefer a plain terminal? Fold the sidebar (⌘B): tabs move to the
  top from the first tab, with **+**, headed by a session menu with a dot
  while any session needs you. With the sidebar docked, the strip starts at
  two tabs. Clicking the active tab returns to the last one.
- **Zoom.** ⌘+ (or ⌘=) and ⌘− change the terminal's text size; ⌘0 resets it.
  The sidebar, tabs and OpenCode keep the interface size, which ⌥⌘=, ⌥⌘− and
  ⌥⌘0 change on their own.
- **Sidebar.** Compact sessions and panes, with tool icons and attention
  marks. At the foot, the view name (above the creation buttons) picks a view
  or searches configured ones; **Switch** opens recent sessions and searches
  conversations; **+** adds a pane and **+ Session** a new session. ⌘J jumps to
  what needs you; ⌘B folds the sidebar; folded, it peeks on the left edge and
  the tabs take the top. [Sidebar navigation](./SIDEBAR.md) covers states,
  child panes, session actions and moving work.
- **Command palette.** ⌘K (or ⌘P) reaches every pane, session and action by
  fuzzy search ([keys, menus and sequences](./KEYBOARD.md)). **Keyboard
  Shortcuts: Essentials** lists the keys worth learning first, each runnable,
  with the full list a row further; the first connection offers it. Hovering
  **+ Pane** or **+ Session** shows its key in a tooltip without shifting the
  button.
- **Changes.** **Show Changes** shows what Git reports for the focused
  terminal's checkout: branch, staged, unstaged and untracked files, and the
  picked file's diff. ↑/↓ pick a file, `r` or **Refresh** reads again, Escape
  closes. It only reads; nothing is staged here. A diff over 2,000 lines shows
  its start and says so.
- **Popup.** **Run command in popup…** runs a command you type in a floating
  terminal in the focused terminal's folder until it exits or you press ⌘W.
- **Quick terminal.** Turn it on in Settings › Terminal (or set
  `quick-terminal = "ctrl+backquote"`, any chord, in `[rune]`). That chord
  drops a terminal over whatever app is in front without switching to this
  window, and hides it again; clicking away does too. Recording a new chord
  applies at once, and a chord another app holds is refused with its holder
  when known. It holds the `quick` session on this computer; the name is
  reserved: an existing `quick` session is reused, and any session named
  `quick` is left out of the main window's sidebar and palette even when the
  quick terminal is off. `quick-terminal-size` and `quick-terminal-edge` size
  it and pick the top or bottom of the display. **Move to a Tab** in its
  palette moves the terminal into this window's session. While the chord is
  on, closing the window keeps the app (and the Dock brings it back)
  ([config](../../docs/config.md#rune)).
- **Insert Path.** ⌥; (or ⇧⌘I) opens a picker at the cursor searching the
  focused pane's folder on its host. Return types the path at the prompt as
  one shell word, relative to that folder and quoted only when needed.
- **Splits.** The selected session's server-stored split tree is shared with
  the terminal UI, so both show the same layout. Each pane is a rounded glass
  card, the one with the keyboard raised. Split, move between panes, zoom one,
  drag the gutters; new splits and ratios are written back to the server. A
  split shows at its size before the server answers.
- **Terminal.** The runtime's draw list: colours, bold and italic,
  underlines, box and block glyphs, wide characters, cursor with blink, and
  selection on device-pixel cells, with contrast, padding colour, palette,
  cursor and type in Settings. Each pane follows its own size. Programs that
  track the mouse get it; the wheel scrolls history, or sends arrows in
  full-screen programs that keep DEC 1007 on (a setting turns that off). Input
  methods compose at the cursor. Kitty images draw over their cells (under
  the text for a negative z), placeholders included, with one upload per image
  or frame.
- **Find.** ⌘F searches the focused pane's loaded history, newest first: ↩
  and ⌘G walk back, ⇧↩ and ⇧⌘G forward, **Aa** toggles case, ⌘E searches for
  the selection. The match is selected and scrolled to.
- **Images and files.** Paste an image, paste or drop files, or take a
  screenshot straight into a pane ([IMAGES.md](./IMAGES.md)).
- **Links.** Hold ⌘ over a URL (or OSC 8 hyperlink) to underline it and see
  its target in the title bar; ⌘-click opens it. On the phone a tap opens it,
  and a drag across one still selects. URLs wrapped across rows count. Existing
  files count too: absolute, `~/` or relative to the pane's directory, with or
  without `:line:col`, bare names `ls` prints, and names with spaces. ⌘-click
  opens a file with its default app; ⌘Y shows it in Quick Look (⌘Y again
  closes it). A pane on another host links paths only for a
  [handler](../../docs/plugins.md#link-handlers).
- **Plugins.** Enabled [plugins](../../docs/plugins.md#what-each-client-draws)
  add actions to the palette and, on Linux and macOS, `[[sidebar]]` sections
  and `[[widgets]]` to the desktop window. A section is a heading over its
  reserved rows below the session list, one row per terminal its `format`
  resolves for; a press shows it. A short window drops sections, last declared
  first, before the list gives up rows. `exec` and `text` widgets show plain
  words in the title bar.
- **History.** Scrolled back, a pane shows where it is in history and a pill
  back to the live tail counting lines that arrived meanwhile.
- **Settings.** The sliders button at the right of the desktop title bar, ⌘,
  (Ctrl-Shift-, on Linux), or **Settings** in the palette opens Settings:
  appearance, terminal, keyboard, notifications, remote hosts and more,
  searchable by name and value ([SETTINGS.md](./SETTINGS.md)).
- **Just the Terminal UI.** ⌥⇧⌘T, or the palette, swaps the window for one
  pane running the terminal UI on the session you were in, with no chrome; the
  same command or a detach brings the window back. A
  [scene](./SCENES.md) plays over the swap: `pixels`, `crt`, `melt`, or a WGSL
  script of your own in `~/.config/phux/scenes/`, picked in the palette.
- **Themes.** The palette switches themes by name (`nord`); **Change Theme**
  lists them, each shown live as the highlight moves: Return keeps it, Escape
  restores the old one. Your Ghostty config is **Ghostty** (and **Ghostty
  Light**); Ghostty, iTerm and OpenCode theme files in `~/.config/phux/themes/`
  are themes too, and a shown one repaints when you save its file. On Omarchy,
  **Omarchy** takes its colours and accent, follows a switch within seconds,
  and is the default until you pick another. `just rune-demo` films the themes
  into `clients/rune/demo/themes.mp4`.
- **Sessions.** ⇧⌘S switches session by name, or creates one with the name
  you typed. Double-click a session to rename it; the palette also renames
  tabs (an empty name restores the automatic one) and closes sessions.
- **Typing.** What you type appears as typed while the server confirms it,
  never underlined.

Closing the window detaches; the server and its programs keep running. The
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
mode Ctrl-Shift-X, Ctrl-click opens links); plain Ctrl chords go to the shell.
Chords follow the letter on the key: Ctrl-C is the key that types c, on Dvorak and
AZERTY too. On a layout without Latin letters they follow the key's position.

In a text field, use the native editing keys: ⌘C/V/A on macOS, plain
Ctrl+C/V/A on Linux, where Shift+Insert (Omarchy's Super+V) also pastes into
the field. Terminal clipboard chords never act on the terminal behind a
focused Find field.

On macOS, **Option as Meta** (Settings → Terminal, or the palette) makes
Option chords reach the terminal as Esc-prefixed keys instead of composing
layout characters: **Off**, **Both**, **Left only** or **Right only**. Left
only keeps the right Option for characters such as `@` or `[` on a German
layout. Native text fields keep normal Option input.

A paste with line breaks into a program without bracketed paste would run
each line; the window asks first (Return pastes, Escape cancels).

## Read-only mirrors

The palette opens Markdown documents, rendered with bundled
[tmd](https://github.com/jtnk/tmd), and AccessibilityTree and PixelSurface
resources beside panes, and can start a page, tree or surface producer.
[MIRRORS.md](./MIRRORS.md) covers them and starting a source.
