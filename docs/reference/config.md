# Config settings

Every `config.toml` section and setting, with the shipped defaults.

<!--
GENERATED FILE - do not edit. A unit test byte-compares this page
against `phux gen-reference-docs` output and fails on any drift, so
hand edits do not survive. Regenerate with `just docs-gen`.
-->

The configuration surface of `~/.config/phux/config.toml`. The loader layers your file on top of the annotated defaults shown at the bottom of this page: every key you set wins, everything you omit keeps tracking the shipped default. Scaffold a starter file with `phux config init`, validate yours with `phux config check`, and inspect the effective merged result with `phux config show`.

## Sections

| Section | Contents |
|---|---|
| `[defaults]` | Server-wide defaults: shell, `TERM`, scrollback depth, mouse tracking, spawn-time cwd policy, session naming, multi-view window sizing. |
| `[keybindings]` | Prefix chord, the prefix-table and global binding maps, and the which-key popup knobs. |
| `[status]` | Status-bar composition: widget lists for the left, center, and right slots, plus which outer-terminal row the bar reserves. |
| `[sidebar]` | The window sidebar: enabled by default; width defaults to 20 columns, 0 adapts to 28–40; position chooses the docking edge. |
| `[chrome]` | Responsive-chrome breakpoints: the column and row counts at which overlays go full-bleed and the sidebar yields its columns back to the panes. |
| `[notifications]` | Agent notifications the TUI posts when an agent blocks or finishes: delivery mode (terminal OSC, system, bell, off), the OSC dialect, per-event toggles, focus suppression, and sound. |
| `[[hooks.<event>]]` | Event hooks: per event name, an array of `when` predicates each paired with an action to run on match. |
| `[[plugins]]` | Declarative plugin manifests composed into this config; each entry names a `phux-plugin.toml` path and an enabled flag. |
| `[builtin-plugins]` | First-party plugins compiled into phux, on or off by short name (`phux plugin enable NAME`); `phux config check` warns about a name phux does not ship, which loads nothing. |
| `[[satellites]]` | Federation satellites a hub routes to: name, endpoint, token-file path, certificate pin, the client certificate a paired satellite requires, and an optional `color` like `[[remote]]`'s. |
| `[[connector]]` | Outbound relay links this server supervises: relay endpoint, token-file path, and certificate pin. |
| `[[uplink]]` | Hubs this server dials out to as a satellite, written by `phux host join`: satellite name, hub endpoint, the hub's CA pin, the enrolled identity's paths, and `link` (`full`, `mail-only`, or `share-only`). |
| `[share]` | Share folders this hub serves. `enabled` is on unless set false, which refuses the share channel. Each `[[share.entries]]` folder needs `name` and `path`. `joined` is `rw` (the default), `ro`, or `none`: the access a full join receives. `exclude` drops named machines from that implicit grant. An empty list exposes nothing. |
| `[[mirrors]]` | Displays and windows a 1.x server keeps mirrored. In 2.0 it is `phux spawn --window screen`. |
| `[[producers]]` | Commands kept running as document producers, each in its own `producer-*` session, restarted with backoff and live-reloaded. |
| `[[remote]]` | Remote phux servers this machine attaches to, written by `phux host add` and resolved by `phux attach <name>`; `color` overrides a host's automatic colour. |
| `[host]` | This machine as clients draw it: `color` overrides its automatic colour (`phux host color --local`). |
| `[[projects]]` | Named projects `phux project open <name>` resolves: a checkout path and an optional out-of-repo recipe. |
| `[[sessions]]` | A colour for a session by name, drawn beside it in the sidebar: `color` is one of the host palette's ids. |
| `[[icons]]` | An icon drawn before a pane's name, by foreground `process` or `cwd` glob; a program-set icon comes first. |
| `[theme]` | Free-form color slots (`slot = "color"`) consumed by the renderer. |
| `[experimental]` | Superseded by `[labs]`; `predictive-echo` here is still read when `[labs]` leaves it unset. |
| `[developer]` | Developer mode: `mode = true` turns on observability for working on phux, such as the desktop app's performance overlay. Labs never depend on it. |
| `[labs]` | Feature flags by lab id (`phux config labs list`), read by the server and every client; an absent id is the lab's default, and a retired id still loads. |
| `[policy]` | The authorization posture read at server start: `local` (owner socket only) or `paired` (workload mTLS, scope ceilings enforced at dispatch). |
| `[plugin-settings]` | What a plugin wants to know from you, in a table named by its id: `[plugin-settings."com.phux.browser"]`. Only the plugin reads it, so its page says what may stand there. |
| `[browser]` | A certificate that browsers trust, beside the one that paired devices know: `certificate = "tailscale"`, or the paths of two PEM files as `certificate` and `key`. |
| `[audit]` | How the server writes its signed audit log: `reads` is `summary` (default, folds local owner reads into one `command.summary` record per minute) or `full` (one record per read). |
| `[voice]` | The server-side transcriber behind `TRANSCRIBE`: an argv that turns an uploaded clip into text for a paste. |
| `[iroh]` | Direct device-to-device connections: `enabled` lets paired devices dial this server by its iroh endpoint id (`phux pair --iroh`); `relays` names your own iroh relays in place of n0's. |
| `[organize]` | Who judges where panes belong, on a 1.x server: repository matching, or `TypeSafe`'s Jev with `jev = true`. |
| `[update]` | The terminal UI's background release check: `check = false` stops it looking for a newer phux while a client is attached, and the Blood desktop app from looking once a day. |
| `[restore]` | Whether a starting server relaunches the panes the last server stop ended, as `phux restore` does by hand, and the `[[restore.program]]` commands a relaunch may resume a program with. |
| `[forward]` | What `phux forward` may reach from this server: whether it serves TCP forwarding at all, the targets a client may reach besides the server's own loopback, and whether it brokers ssh-agent requests from its panes. |
| `[lua]` | The Rex-compatible Lua file whose actions and keys the terminal client loads, and which `phux lua` checks and runs; see docs/lua.md. |
| `[rune]` | Settings the desktop app reads at launch; a key set here wins over the choice saved in the app. |
| `[limits]` | Server-enforced ceilings that are not a per-pane spawn default: the largest L3 metadata value the server stores at one key. |

## Scalar keys

Every scalar knob with its shipped default, serialized from the schema itself, plus the tri-state knobs whose shipped state is *unset* and whose unset meaning is spelled out in place of a value. Keys that are simply absent by default (`defaults.shell`, `defaults.spawn-on-attach`) and composite keys — widget lists, binding tables, hook and registry arrays — do not appear here; the annotated config below documents them in place.

| Key | Default |
|---|---|
| `audit.reads` | `"summary"` |
| `chrome.compact-cols` | `64` |
| `chrome.compact-rows` | `18` |
| `chrome.dim-unfocused` | `false` |
| `chrome.min-pane-cols` | `40` |
| `chrome.new-tab-after-current` | `false` |
| `chrome.title` | `"{session}: {window}"` |
| `defaults.agent-log-bytes` | `4194304` |
| `defaults.approval-max-pending` | `64` |
| `defaults.approval-max-pending-total` | `1024` |
| `defaults.approval-ttl-secs` | `120` |
| `defaults.browser` | unset — the Chrome or Chromium that is found. An argv: `chrome`, `chromium` or a path, then its arguments |
| `defaults.browser-shim` | unset — on when the server has no screen (not macOS, and neither `DISPLAY` nor `WAYLAND_DISPLAY` set) and was given no `BROWSER`, off otherwise. `true` / `false` force it |
| `defaults.clipboard-read` | `"deny"` |
| `defaults.clipboard-write` | `"allow"` |
| `defaults.cwd-inheritance` | `"inherit-focused"` |
| `defaults.event-journal-bytes` | `1048576` |
| `defaults.event-journal-entries` | `4096` |
| `defaults.history-bytes` | `10485760` |
| `defaults.history-limit` | `50000` |
| `defaults.keep-awake` | `"off"` |
| `defaults.lock-size` | `false` |
| `defaults.mouse` | `true` |
| `defaults.retain-on-exit` | `false` |
| `defaults.retain-on-exit-max` | `256` |
| `defaults.retain-on-exit-max-secs` | `86400` |
| `defaults.retain-on-exit-secs` | `600` |
| `defaults.session-name-template` | `"${cwd-basename}"` |
| `defaults.shell-integration` | `false` |
| `defaults.term` | `"auto"` |
| `defaults.window-size` | `"smallest"` |
| `developer.mode` | `false` |
| `experimental.predictive-echo` | unset — deprecated: read only when `labs.predictive-echo` is unset |
| `forward.agent` | `false` |
| `forward.tcp` | `true` |
| `iroh.enabled` | `false` |
| `keybindings.copy-mode-stay` | `false` |
| `keybindings.defaults` | `true` |
| `keybindings.prefix` | `"C-a"` |
| `keybindings.which-key` | `true` |
| `keybindings.which-key-delay-ms` | `400` |
| `labs.block-model` | does nothing since phux 2.0 |
| `labs.bypane-companion` | unset — off. `true` shows a shortcut between bypane and its launch pane in the app's phone layout |
| `labs.flood-screens` | unset — off. `true` has the app follow a flooding pane as screens, then restore its history once output stops |
| `labs.opencode-auto-view` | unset — off. `true` switches a shown terminal to a new OpenCode conversation automatically and requires `labs.opencode-timeline` |
| `labs.opencode-timeline` | unset — on. `false` hides OpenCode conversations in the app on desktop and phone |
| `labs.plugin-ui` | unset — off. `true` runs plugins' `[ui]` scripts in a desktop app build with the `plugin-ui` feature |
| `labs.predictive-echo` | unset — the app only: on for another machine's terminals on the desktop, off on the phone. `true` / `false` force it |
| `labs.resync-logs` | does nothing since phux 2.0 |
| `limits.metadata-value-bytes` | `262144` |
| `notifications.blocked` | `true` |
| `notifications.done` | `true` |
| `notifications.from-programs` | `"notes"` |
| `notifications.mode` | `"terminal"` |
| `notifications.sound` | `false` |
| `notifications.suppress-focused` | `true` |
| `notifications.terminal-protocol` | `"auto"` |
| `organize.jev` | `false` |
| `organize.jev-key-command` | unset — `TYPESAFE_API_KEY` only. An argv whose trimmed stdout is the key, run when `jev = true` and the variable is unset |
| `organize.offline` | `false` |
| `policy.mode` | unset — `local`, and a configured remote listener, relay connector, or workload authority location refuses to start the server. `local` admits the owner socket only; `paired` requires an enrolled workload certificate on every TLS connection |
| `policy.tailnet-owner` | `false` |
| `restore.on-start` | `true` |
| `restore.program-resume` | `false` |
| `restore.scrollback` | `0` |
| `share.bulk-delete-limit` | `20` |
| `share.bulk-delete-window-secs` | `10` |
| `share.enabled` | `true` |
| `share.max-file-bytes` | `8388608` |
| `share.max-share-bytes` | `10737418240` |
| `share.trash-ttl-secs` | `3600` |
| `share.write-rate-bytes` | `33554432` |
| `share.write-rate-window-secs` | `10` |
| `sidebar.agents-share` | `50` |
| `sidebar.enabled` | `true` |
| `sidebar.hosts` | `true` |
| `sidebar.hosts-refresh-secs` | `10` |
| `sidebar.position` | `"left"` |
| `sidebar.rail` | `true` |
| `sidebar.recent-first` | `false` |
| `sidebar.width` | `20` |
| `status.position` | `"top"` |
| `update.check` | `true` |
| `voice.timeout-secs` | unset — 30. Seconds before the transcriber is killed and the request refused |
| `voice.transcriber` | unset — `TRANSCRIBE` is refused with a remedy. An argv; `{path}` is replaced by the uploaded clip's path and stdout is the transcript |

## What a 2.0 server does nothing with

A phux 2.0 server and its terminal UI load these and do nothing with them. `phux config check`, `phux config set` and the server's log name those that you set.

| Key | Instead |
|---|---|
| `defaults.cwd-inheritance` | a new pane begins in the folder of the one in front; `phux spawn --cwd` and `phux new --cwd` name another |
| `defaults.fixed-cwd` | `phux spawn --cwd` and `phux new --cwd` name a folder |
| `defaults.window-size` | whoever types in a pane sizes it; `defaults.lock-size` and `phux attach --lock-size` keep yours |
| `defaults.retain-on-exit` | `phux spawn --retain` keeps a pane after its program ended |
| `defaults.retain-on-exit-secs` | `phux spawn --retain` keeps a pane after its program ended |
| `defaults.retain-on-exit-max-secs` | `phux spawn --retain` keeps a pane after its program ended |
| `defaults.retain-on-exit-max` | `phux spawn --retain` keeps a pane after its program ended |
| `defaults.event-journal-entries` | the server has its own limit |
| `defaults.event-journal-bytes` | the server has its own limit |
| `limits.metadata-value-bytes` | the server has its own limit |
| `sidebar.hosts` | the sidebar asks no command for other computers |
| `sidebar.hosts-provider` | the sidebar asks no command for other computers |
| `sidebar.hosts-refresh-secs` | the sidebar asks no command for other computers |
| `sidebar.view` | the sidebar has one view |
| `sidebar.views` | the sidebar has one view |
| `sessions` | the terminal UI draws no colour for it |
| `host.color` | the terminal UI draws no colour for it; `phux host ls --json` still names it |
| `remote[].color` | the terminal UI draws no colour for it; `phux host ls --json` still names it |
| `satellites[].color` | the terminal UI draws no colour for it; `phux host ls --json` still names it |
| `organize` | `phux organize` sorts by repository alone, and asks nobody |
| `share` | `phux share create` shares a folder, and `phux config check` prints that line for each one here |
| `voice` | nothing there turns speech into text |
| `mirrors` | `phux spawn --window screen` shows a screen there; keep it until your 1.x sessions have come over |
| `producers` | none is started, and `phux spawn -- COMMAND` runs one but does not start it again; keep it until your 1.x sessions have come over |
| `labs.block-model` | 2.0 is what it tried out |
| `labs.resync-logs` | the 2.0 server logs no such thing |

## The annotated default config

The base layer embedded in the binary (the files under `crates/phux-config/src/default/`, joined in order), verbatim. `phux config init` writes a fully-commented projection of it, and `phux config show --default` prints it.

```toml
# phux default configuration.
#
# These are the settings phux ships with. Your ~/.config/phux/config.toml
# is layered on top: any key you set there replaces the one below, and
# everything you leave out keeps its default. Keep your file to the
# settings you actually change.
#
#   phux config check   validate your file
#   phux config show    print the merged result
#   phux config keys    list every key binding and where it came from
#
# Key syntax:
#   C-a     Ctrl+a
#   M-a     Alt+a (also A-a)
#   S-a     Shift+a; a bare capital "A" means the same
#   Tab     a named key: Tab, BackTab, Enter, Esc, Space, Backspace,
#           Delete, Insert, Up, Down, Left, Right, Home, End, PageUp,
#           PageDown, F1 to F24, in any case
#   ctrl-a  the same as C-a; alt-, shift- and cmd- work too, and join up:
#           ctrl-shift-left
#   |       punctuation is the key you press, so "|" is Shift+\ on a
#           US layout; on other layouts write S- explicitly
#
# Every setting is listed at https://docs.phux.sh/reference/config.

[defaults]
# shell: the program a new pane runs. Unset uses the login shell, then $SHELL, then /bin/sh.

# TERM for programs in new panes. "auto" is xterm-phux, phux's own entry
# (styled underlines, synchronized output, true colour), once `phux
# terminfo setup` has installed it, and xterm-256color until then:
# 256 colours and the standard xterm keys, everywhere. Set "ghostty" for
# its terminfo and the kitty keyboard protocol once the programs you use
# handle it (htop is the usual holdout).
term = "auto"

# Scrollback per pane. Whichever limit is reached first trims the oldest
# lines, and on anything wider than a narrow pane the byte limit is the
# one that binds, so history-bytes decides how deep a pane goes:
#
#   history-bytes      rows kept at 80 cols   at 200 cols
#   2 MiB              ~2669                  ~1030
#   10 MiB (default)   ~14400                 ~5790
#   32 MiB             ~47500                 ~19031
#
# The cost is memory, and only once a pane has printed that much: an idle
# pane holds nothing, a flooded one about this many bytes. Multiply by
# your busy panes before raising it. 67108864 (64 MiB) is the maximum.
history-limit = 50000
history-bytes = 10485760

# How much of each agent's event log phux keeps (`phux agent log`). The
# oldest records drop first. 67108864 (64 MiB) is the maximum.
agent-log-bytes = 4194304

# How many recent events the server keeps for a watcher (`phux watch`,
# `phux wait`) that reconnects, so it can catch up on what it missed.
# Whichever limit is reached first drops the oldest. 1048576 events and
# 67108864 bytes are the maximums.
event-journal-entries = 4096
event-journal-bytes = 1048576

# Have new panes' shells (zsh, bash, fish) mark their prompts and commands, so
# `phux wait --output-only`, copy mode's last-output key and the exit widget
# work without a line in your shell's startup file. Read when the server
# starts. `phux config shell-integration SHELL` prints the same snippet to load
# yourself instead.
shell-integration = false

# On a machine with no screen, a program that opens a browser (a sign-in,
# `gh auth login`) goes nowhere. With this on, panes get a stand-in `BROWSER`
# (and an `xdg-open`, last on PATH) that asks you whether to open the link on
# your own machine; declined, or with nobody to ask, it prints the link in the
# pane and copies it to your clipboard. Nothing opens by itself. Unset, it is
# on when the server has no screen (not macOS, and no DISPLAY or
# WAYLAND_DISPLAY) and no BROWSER; true or false forces it. Read when the server starts.
# browser-shim = true

# The older place for what shows web pages in panes here. It counts while
# `command` under `[plugin-settings."com.phux.browser"]` says nothing.
# browser = ["chromium"]

# Keep a pane inspectable after its program exits: its exit status, last
# screen, and scrollback stay until they expire or are closed. Off by
# default; `phux run` and `phux spawn` can ask for it per pane. A kept
# pane holds its scrollback in memory. 4096 is the maximum count.
retain-on-exit = false
retain-on-exit-secs = 600
retain-on-exit-max-secs = 86400
retain-on-exit-max = 256

# Mouse support: click a pane to focus it, drag a divider to resize.
# false leaves the mouse to your terminal's own selection.
mouse = true

# What happens when a program copies to the clipboard (OSC 52): "allow"
# copies, "ask" asks first, "deny" ignores it. Only the focused pane can
# copy.
clipboard-write = "allow"

# Whether a program may read your clipboard (OSC 52): "deny" never answers,
# "ask" asks first, "allow" answers. Only the focused pane can read.
clipboard-read = "deny"

# Where a new pane starts:
#   "inherit-focused"     the focused pane's directory (like tmux)
#   "home"                always $HOME
#   "session-root"        the directory the session was created in
#   "last-cwd-per-window" the last directory used in that tab
#   "fixed"               always fixed-cwd ($HOME when unset), for new
#                         sessions too
# Following the focused pane needs your shell to report its directory
# (OSC 7); most do.
cwd-inheritance = "inherit-focused"
# fixed-cwd = "~/notes"

# spawn-on-attach: the command a plain `phux` runs when it creates its
# first session, through `$SHELL -c`. `phux new` ignores it. Unset runs
# the shell.
# spawn-on-attach = "htop"

# Names for sessions phux creates for you. ${cwd-basename} is the
# directory you ran phux from, so a row of project checkouts reads as
# their names in the session picker; ${random-name} is a word pair such as
# drifting-cedar. Set "default" for one fixed name.
session-name-template = "${cwd-basename}"

# attach-session: the session a plain `phux`, `phux attach` and a new desktop app
# window open instead of the one used last, created when missing.
# `phux attach NAME` and links still win.
# attach-session = "scratch"

# When two clients view one pane at different sizes, which size wins:
#   "smallest" the smallest view; bigger ones get blank margins (like tmux)
#   "largest"  the largest view; smaller ones are cropped
#   "latest"   whichever client resized last
#   "active"   whichever client you last used (typed, clicked or focused):
#              pick up the phone and the pane fits it; go back to the
#              desktop and it fits the desktop again
#   "manual"   keep the current size
window-size = "smallest"

# Lock the terminal UI's view size when it attaches, as `phux attach
# --lock-size` does: while it is attached, other clients (a phone, a second
# laptop) see its panes letterboxed or cropped instead of resizing them.
# The palette's "Lock view size" / "Unlock view size" switch it live.
lock-size = false

# Keep the machine from going to sleep by itself while agents are busy:
#   "off"               never (the default)
#   "while-agents-work" while any agent is working; sleep is allowed again
#                       about 15 seconds after the last one stops
#   "always"            for as long as the phux server runs
# Uses caffeinate on macOS and systemd-inhibit on Linux. The screen may
# still turn off, and closing a laptop lid still puts it to sleep.
# `phux status` shows whether sleep is being held off. Read at server start.
keep-awake = "off"

# Variables every new pane starts with, over the server's own environment
# (a server systemd, launchd or ssh started has little of it); `--env` on
# one spawn still wins. On Linux, panes also get what /etc/environment
# sets and the server lacks, as an ssh login does; on macOS, the per-user
# TMPDIR when the server has none. So where /etc/environment names another
# XDG_CONFIG_HOME, phux in a pane reads other settings than the server.
# Values are never logged. Read when the server starts.
#
# [defaults.env]
# GH_HOST = "github.example.com"

# Share folders this hub serves on the share channel (`phux-share/1`).
# `enabled = false` refuses the channel and lists nothing. Adding an entry
# makes it read-write for every machine whose satellite entry says
# `link = "full"`, unless `joined` narrows that or `exclude` names the
# machine. A share key is a separate grant and is not widened by `joined`.
# An empty list exposes nothing and creates nothing. `name` is 1 to 64
# bytes of a-z, 0-9, and `-`, the same grammar as a share grant.
#
# [share]
# enabled = true
#
# [[share.entries]]
# name = "notes"
# path = "~/phux-shares/notes"
# joined = "rw"            # rw (default), ro, or none
# exclude = ["sandbox"]    # named machines with no implicit grant here

[keybindings]
# The prefix. Press it, then a key from the prefix table below.
prefix = "C-a"

# false starts from an empty keymap: only your own bindings apply, plus the
# command-palette keys (prefix then Space, : or ?) until you bind the
# palette yourself. The desktop app's chords have their own switch, [rune] key-defaults.
defaults = true

# After the prefix, hesitate for which-key-delay-ms and a popup lists
# every key you can press next, rebinds included. It never eats a key:
# whatever you press runs as if the popup were not there, and Esc cancels
# the prefix.
which-key = true
which-key-delay-ms = 400

# true keeps copy mode open after y copies, with the selection dropped.
copy-mode-stay = false

# Keys pressed after the prefix. Set a key to "none" to unbind it.
# https://docs.phux.sh/reference/keys lists these grouped as the popup
# shows them.
[keybindings.prefix-table]
# Split. " and % are tmux's keys; | and - draw the divider they make.
'"' = { action = "split-pane", direction = "horizontal" }
"%" = { action = "split-pane", direction = "vertical" }
"|" = { action = "split-pane", direction = "vertical" }
"-" = { action = "split-pane", direction = "horizontal" }

# Close the focused pane; X closes the whole tab after asking. close-view
# (no key; in the palette and context menu) hides a pane without ending
# it, and reopen-views brings hidden panes back.
"x" = "kill-pane"
"X" = "close-tab"

# Move between panes: h j k l like vim, o / ; in order, = back to the
# last one.
"h" = { action = "focus-direction", direction = "left" }
"j" = { action = "focus-direction", direction = "down" }
"k" = { action = "focus-direction", direction = "up" }
"l" = { action = "focus-direction", direction = "right" }
"o" = "next-pane"
";" = "previous-pane"
"=" = "last-pane"
# i numbers every pane for a moment; press a number to jump to that pane.
"i" = "display-panes"

# Tabs inside one split (`phux slot add` makes them): } and { show the
# focused split's next or previous tab, in this client only.
"}" = "next-split-tab"
"{" = "previous-split-tab"

# Zoom the focused pane to fill the tab, and back.
"z" = "toggle-zoom"

# Show or hide the sidebar. e moves the keyboard into it: arrows or j/k
# move, Enter opens the row, Esc goes back to the pane.
"b" = "toggle-sidebar"
"e" = "focus-sidebar"

# Copy mode: scroll back, search, select, and copy. Vi keys and arrows move, y
# copies, Esc leaves.
"[" = "copy-mode"

# Tabs (tmux's names, like new-window, still work). 0-9 jump to the tab
# with that number in the status bar; < and > move the tab left or right.
"c" = "new-tab"
"n" = "next-tab"
"p" = "previous-tab"
# t toggles between this tab and the one you were on before it.
"t" = "last-tab"
"Tab" = "next-tab"
"0" = { action = "select-tab", index = 0 }
"1" = { action = "select-tab", index = 1 }
"2" = { action = "select-tab", index = 2 }
"3" = { action = "select-tab", index = 3 }
"4" = { action = "select-tab", index = 4 }
"5" = { action = "select-tab", index = 5 }
"6" = { action = "select-tab", index = 6 }
"7" = { action = "select-tab", index = 7 }
"8" = { action = "select-tab", index = 8 }
"9" = { action = "select-tab", index = 9 }
"<" = { action = "move-tab", delta = -1 }
">" = { action = "move-tab", delta = 1 }

# Open a new tab in a directory you pick (G), or find a path and type it
# into the pane (F).
"G" = "go-to-directory"
"F" = "find-path"

# Rename the tab (,) or the session ($). Give a name to skip the prompt:
#   "," = { action = "rename-tab", name = "build" }
"," = "rename-tab"
"$" = "rename-session"

# The command palette: every action, searchable, with its key. Space is
# the easy one; : and ? open it too.
"Space" = "command-palette"
":" = "command-palette"
"?" = "command-palette"

# Pick a tab from every session (w), or a session (s).
"w" = "tab-picker"
"s" = "session-picker"

# Agents. A opens every agent with its state and whether it needs you;
# a steps the sidebar's agent filter (all, this session's, needs you);
# q jumps to the next pane waiting for an answer and Q goes back. v visits
# the waiting panes, then what nobody has seen yet (a finished agent or a
# bell, then new output), oldest first, in every session.
"A" = "agent-fleet"
"a" = "agents-filter"
"q" = "next-attention"
"Q" = "return-from-attention"
"v" = "next-unseen"

# Settings page.
"S" = "settings"

# Move every tab, whole, into the session for its repository (`phux organize`).
# Nothing is closed, and organize-undo reverses it.
"O" = "organize"

# Write a bug report bundle (`phux report show` opens it).
"B" = "report-bug"

# rec-mark (no key) drops a marker while `phux rec` is recording:
#   "M" = { action = "rec-mark", label = "intro" }

# Sessions: C makes a new one, N and P cycle, ) goes back to the last.
"C" = "new-session"
# T asks for a branch name, then makes a git worktree for it beside the
# focused pane's repository and switches to its session.
"T" = "new-worktree"
# U lists the links in the focused pane, history included; Enter copies one.
"U" = "url-picker"
"N" = "next-session"
"P" = "previous-session"
")" = "last-session"

# Detach. The session keeps running; `phux` brings you back.
"d" = "detach"

# Take the keyboard from an agent driving the pane (W), give it back (g),
# pause the pane's program (f) and resume it (u). Signals that end a
# program are left to `phux signal`, so a stray key cannot kill one.
"W" = "take-input"
"g" = "give-input"
"f" = { action = "signal-terminal", signal = "freeze" }
"u" = { action = "signal-terminal", signal = "resume" }

# y types into every pane of this tab at once, until you press it again;
# each pane's title rule says [sync] while it is on.
"y" = "sync-panes"

# Resize the focused pane by 5 cells. R enters resize mode, below, to
# keep resizing without pressing the prefix each time.
"H" = { action = "resize-pane", direction = "left",  amount = 5 }
"J" = { action = "resize-pane", direction = "down",  amount = 5 }
"K" = { action = "resize-pane", direction = "up",    amount = 5 }
"L" = { action = "resize-pane", direction = "right", amount = 5 }
"R" = { action = "enter-mode", name = "resize" }

# reload-config (no key; in the palette) applies your config file without
# detaching. Bind it if you edit the file often:
#   "r" = "reload-config"

[keybindings.global]
# Keys that work without the prefix. None ship, so every key reaches the
# program in the pane until you add one here:
#   "M-Enter" = "toggle-zoom"

# Key modes. A mode is a set of keys that work without the prefix while
# the mode is on. enter-mode turns one on and the status bar shows its
# name; exit-mode, or Esc unless the mode binds Esc, turns it off. Add
# once = true to enter-mode to leave after one of the mode's keys:
#   "r" = { action = "enter-mode", name = "resize", once = true }
# Make your own with a [keybindings.modes.NAME] table; "none" unbinds a
# key in a mode like anywhere else.
#
# Resize mode (prefix, then R): h j k l and the arrows resize the focused
# pane by 1 cell, H J K L by 5. Enter or Esc leaves.
[keybindings.modes.resize]
"h" = { action = "resize-pane", direction = "left",  amount = 1 }
"j" = { action = "resize-pane", direction = "down",  amount = 1 }
"k" = { action = "resize-pane", direction = "up",    amount = 1 }
"l" = { action = "resize-pane", direction = "right", amount = 1 }
"Left" = { action = "resize-pane", direction = "left",  amount = 1 }
"Down" = { action = "resize-pane", direction = "down",  amount = 1 }
"Up" = { action = "resize-pane", direction = "up",    amount = 1 }
"Right" = { action = "resize-pane", direction = "right", amount = 1 }
"H" = { action = "resize-pane", direction = "left",  amount = 5 }
"J" = { action = "resize-pane", direction = "down",  amount = 5 }
"K" = { action = "resize-pane", direction = "up",    amount = 5 }
"L" = { action = "resize-pane", direction = "right", amount = 5 }
"Enter" = "exit-mode"

# exclusive = true: keys the mode does not bind do nothing, so a stray
# key cannot type into the pane while you resize. Without it they work
# as they do outside the mode.
[keybindings.mode-options.resize]
exclusive = true

# Plugin packages are declarative manifests. phux can inspect them with
# `phux plugin list --json`, validate/link/toggle/unlink them with
# `phux plugin`, project their agent-state declarations with
# `phux config agents --json`, and execute action entries with
# `phux config run PLUGIN ACTION [--json]`; `phux plugin log` lists
# recent action and hook runs with their exit status and output tail.
# The server runs enabled plugins' `[[events]]` hooks, and the TUI opens
# their `[[panes]]` (every placement) and lays out their `[[sidebar]]`
# sections; the desktop app runs their `[[links]]` handlers on ⌘-click. The manifest
# path may be absolute or relative to this config file.
#
# [[plugins]]
# manifest = "/path/to/plugin/phux-plugin.toml"
# enabled = true
#
# A minimal phux-plugin.toml:
#   id = "example.agent-tools"
#   name = "Agent Tools"
#   version = "0.1.0"
#   min_phux_version = "0.0.2"
#
#   [[actions]]
#   id = "summarize"
#   title = "Summarize pane"
#   contexts = ["pane"]
#   command = ["python3", "summarize.py"]
#
#   [[agents]]
#   id = "codex"
#   label = "Codex"
#   state = "blocked"      # unknown | idle | working | blocked
#   attention = "high"     # none | low | normal | high
#   contexts = ["workspace", "pane"]
#
#   [[events]]
#   id = "exit"
#   title = "Pane exited"
#   on = "pane-exit"          # a hook event name (docs.phux.sh/reference/hooks)
#   command = ["sh", "-c", "printf exited"]
#
#   [[panes]]
#   id = "board"
#   title = "Agent Board"
#   placement = "split"    # split | tab | zoomed | overlay (a floating box)
#   command = ["agent-board"]
#
#   [[sidebar]]            # a fixed band between Agents and Sessions
#   id = "exits"
#   title = "Last exit"
#   format = "{window}: exit {exit}"   # agent cwd exit index state title window
#   rows = 3                           # 1-8; a pane rows when every token resolves
#
#   [[links]]
#   id = "ticket"
#   title = "Open ticket"
#   patterns = ["https://linear.app/*"]   # whole-link globs; or schemes = ["https"]
#   run_on = "client"      # client | pane-host (a split beside the pane)
#   command = ["agent-ticket", "{url}"]   # url path line pane host cwd

# Built-in plugins ship inside phux: no download, loaded from the copy phux
# keeps under its data directory (~/.local/share/phux). Each one is on or
# off by its short name, and `phux plugin enable|disable NAME` writes the
# same key. `phux config check` warns about a name phux does not ship,
# which is ignored at load. A built-in whose plugin a `[[plugins]]` entry already
# lists is not loaded twice; that entry wins.
[builtin-plugins]
agent-stats = false
agent-tools = false
browser = true
continuum = false
host-stats = false
teleport = false
usage = false

# What a plugin wants to know from you, in a table named by the plugin's id.
# phux passes over it: the plugin's own words say what may stand there.
#
# [plugin-settings."com.phux.browser"]
# command = ["chromium"]   # what shows web pages in tiles; unset, what is found
[plugin-settings]

# Federation satellites are remote phux servers a hub can route to. The registry
# lands before routing so operators can declare stable names and endpoints.
# The hub authenticates to a satellite as an ordinary remote consumer:
# run `phux pair` on the satellite host, save the printed token
# into an owner-only file on the hub, and record that file's path plus the
# printed certificate fingerprint here. The token itself never goes in this
# file — only the path to it.
#
# [[satellites]]
# name = "devbox"
# endpoint = "quic://devbox.example:8788"
# enabled = true
# token-file = "/home/me/.local/state/phux/satellites/devbox.token"
# cert-fingerprint = "AB:CD:..."
# # A satellite in `paired` mode also wants the hub's enrolled client
# # certificate, the same pair a [[remote]] entry records:
# client-cert = "/home/me/.local/state/phux/satellites/devbox.client.pem"
# client-key = "/home/me/.local/state/phux/satellites/devbox.client.key"
# color = "navy"   # optional palette id; `phux host color --role satellite`
# link = "full"    # positive full-join marker. Only `full` grants implicit
#                  # share access. Absent means no share.

# Outbound connectors let this server reach consumers through a self-hosted
# relay without accepting inbound traffic. Each link is supervised
# independently. The relay is blind: each consumer runs TLS to this server
# inside the relayed stream, so the relay forwards only ciphertext.
# Keep the enrollment token in an owner-only file, never inline.
#
# [[connector]]
# relay = "relay.example:4433"
# token-file = "/home/me/.local/state/phux/connectors/relay.token"
# cert-fingerprint = "AB:CD:..."

# Uplinks make this server a satellite of a hub that cannot dial it (a
# sandbox behind NAT): the server dials the hub and serves the
# hub's streams over that one connection, so it needs no listener. `phux
# host join CODE` (the code comes from `phux host ticket NAME` on the hub)
# enrolls a key it keeps and writes the entry; edit by hand only to disable
# one. The key stays in an owner-only file, never inline.
#
# [[uplink]]
# name = "sandbox"
# hub = "hub.example:8788"
# ca-fingerprint = "sha256:..."
# client-cert = "/home/me/.local/state/phux/uplinks/uplink.sandbox.0123456789abcdef.pem"
# client-key = "/home/me/.local/state/phux/uplinks/uplink.sandbox.0123456789abcdef.key"
# link = "full"    # or "mail-only" or "share-only". Only full dials the hub.

# Screens and windows that a 1.x server keeps mirrored. In phux 2.0
# `phux spawn --window screen` shows a screen as a tile, and nothing reads
# this table. Keep it until your 1.x sessions have come over.
#
# [[mirrors]]
# target = "display"          # or "display:OUTPUT", "App", "App:title"
# format = "jpeg"             # png (default) or jpeg
# quality = 70                # 1-100, jpeg only
# max-width = 1920
# interval-ms = 1000

# Standing producers: any command this server keeps running as a document
# producer, in its own session
# `producer-<name>`, restarted with backoff when it exits; `phux config reload` adds and removes them. A first
# word `phux` is this server's own binary.
#
# [[producers]]
# name = "downloads"
# command = ["phux", "agent", "doc", "folder", "/home/me/Downloads"]

# Remote phux servers this machine attaches TO: `phux attach
# mini` resolves the endpoint, certificate pin, and token recorded here, so
# you never retype them. `phux host add me@mini` writes an entry for you
# over ssh; edit by hand only to relabel or retarget one. As with
# satellites, the token itself never goes in this file — token-file points
# at an owner-only file holding one hex token on one line. `session` picks
# the session to attach on arrival; omit it and the remote server's own
# last-attach memory decides, exactly as a local naked `phux` does. `ssh`
# is the destination the entry was set up through, which an attach uses to
# restart a stopped server there; `direct` is a paired `quic://` route kept
# beside an `ssh://` endpoint until it answers, when the attach promotes it.
#
# [[remote]]
# name = "mini"
# endpoint = "quic://mini.example:8788"
# token-file = "/home/me/.local/state/phux/remotes/mini.token"
# cert-fingerprint = "AB:CD:..."
# session = "main"
# ssh = "me@mini"
# forward-agent = true        # serve your ssh-agent there while attached
# forward-agent-keys = ["SHA256:..."]   # and only these keys (docs/ssh.md)
#
# An older phux refuses a config with the two forward-agent keys.
#
# A server reached through a relay registers the relay as its
# endpoint, the relay's pin as cert-fingerprint, and the relay route as
# tls-server-name, the TLS server name every dial offers. `phux pair
# --relay-route ROUTE` on the server prints a link that `phux attach
# --remote NAME --code` registers this way.
#
# A routed entry also needs the server's certificate authority pinned for
# that relay pin and route in `known-authorities` beside this file:
# every dial runs end to end with the server inside the relayed stream, so the
# relay sees only ciphertext. `phux attach --remote NAME --code LINK` and
# `phux host add ... --ca-fingerprint` write that pin; a hand-written entry
# without it is refused on every dial.
#
# [[remote]]
# name = "studio"
# endpoint = "quic://relay.example:4433"
# token-file = "/home/me/.local/state/phux/remotes/studio.token"
# cert-fingerprint = "AB:CD:..."
# tls-server-name = "studio"

# Projects: names `phux project open NAME` resolves. Each entry is
# a checkout `path` (absolute or `~/`); phux never scans for repositories.
# The checkout's own `.phux/project.toml` recipe runs only once its exact
# bytes are approved (`phux project trust`). `recipe` points at a recipe
# kept outside the repository instead, trusted because you wrote it here.
#
# [[projects]]
# name = "phux"
# path = "~/code/phux"
#
# [[projects]]
# name = "site"
# path = "~/code/site"
# recipe = "~/.config/phux/recipes/site.toml"

# Session colours: the colour every client that reads this file draws a
# session in, by name, from the host palette (blue, violet, magenta, sky,
# coral, olive, slate, copper, green, navy). A session with no entry keeps
# its plain look, and any other colour name fails the load. An older phux
# refuses a config with this table, so upgrade it first.
#
# [[sessions]]
# name = "api"
# color = "coral"

# Pane icons: a glyph (an emoji or a Nerd Font symbol) drawn before a
# pane's name in the tab bar and the desktop's lists. The first entry whose
# `process` (the foreground program's name) and `cwd` (a folder, `*` for
# any run of characters, `~` for home) all match wins. A program in the
# pane can set its own icon, which comes first
# (docs/program-sequences.md). An older phux refuses this table.
#
# [[icons]]
# icon = "🦀"
# process = "cargo"
#
# [[icons]]
# icon = "🏢"
# cwd = "~/work/*"

[status]
# Left: the tab bar. The `windows` widget renders one entry per tab from
# `format` (`{index}` and `{name}`); a tab running an agent
# shows that agent's state glyph before its name. Every part is
# restylable — `active`/`inactive`/`index` take a style table (fg/bg color
# strings + bold/dim/italic/underline/reverse), and `separator`/`format`
# tune the layout, e.g.:
#   { kind = "windows", active = { fg = "black", bg = "green", bold = true }, inactive = { fg = "gray" }, separator = " | " }
# Right: session name + clock (the leading space in the time format keeps
# them apart).
#
# The shipped lineup: padded tabs left, empty center, session name
# + clock right. Destinations live on the prefix, the command palette
# (`prefix Space` / `:`), and the context menu — not as a permanent hint
# strip. `help-hints` remains available if you want the teaching bar back:
#   center = [{ kind = "help-hints" }]
# The tab `format` carries a leading
# and trailing space with a one-cell separator, so the active tab's fill
# reads as a padded chip rather than a highlight hugging the glyphs — and
# because every cell of a segment (padding included) is a click target,
# the padding also widens the mouse target by two columns per tab.
#
# The bar sits on the theme's `surface`, the same bed as the sidebar, so
# the two read as one frame around the panes. The active tab is the
# theme's `accent` + bold on its `selection_bg` (the sidebar's selected-row
# colour), a chip with one cell of padding either side. Inactive tabs are
# `dim` text with no fill, so the strip is not a row of slabs. The
# `{index}` selector recedes a step further, to `border`. Session name and
# clock recede to the same dim, and the clock keeps one cell of gutter from
# the edge, matching the sidebar's. The tabs ride the theme's slots, named
# `theme.<slot>`, so a `[theme]` name, file, or override recolours the bar
# with the rest of the chrome; any widget colour may name a slot this way
# (the `[theme]` block below lists the slots).
#
# A `button` runs one argument-free action on click. The `+` that follows
# the tabs opens a new tab, where a browser puts it; `+ session` in the
# top-right corner prompts for a new session's name. Both use the inactive tabs' ink,
# so they read as part of the strip rather than as alerts.
left = [
  { kind = "windows", format = " {index} {name} ", separator = " ", active = { fg = "theme.accent", bg = "theme.selection_bg", bold = true }, inactive = { fg = "theme.dim" }, index = { fg = "theme.border" } },
  { kind = "button", label = "+", action = "new-tab", style = { fg = "theme.dim", bold = true } },
]
center = []
# The right slot changes shape with the terminal, via the universal
# `min-cols` / `max-cols` options every widget accepts (they gate on the
# terminal's width, not the bar's or the widget's own share).
#
# Wide enough for ambient context (>64 columns): session name and clock.
# Narrower than that, those columns are worth more as an affordance: the
# sidebar is hidden, the tab strip has collapsed to the active tab, and
# nothing on screen says other work exists. So the clock and the session
# name step aside for an `agents` chip (the `switch` widget) — click it (or
# press prefix-A) for every agent, which on a small terminal opens
# full-screen.
right = [
  { kind = "session-name", min-cols = 65, style = { fg = "theme.dim" } },
  { kind = "time", format = " %a %H:%M ", min-cols = 65, style = { fg = "theme.dim" } },
  { kind = "button", label = "+ session", action = "new-session", min-cols = 65, style = { fg = "theme.dim" } },
  { kind = "switch", max-cols = 64, chip = { fg = "theme.accent", bold = true } },
]
# Which outer-terminal row the bar reserves: "top" (default) or "bottom".
# position = "top"

# Colours for phux's own chrome. Every slot below shows its shipped
# value, commented out, so you can see the whole palette at once and
# override one slot without hunting for its name. Values accept named colors ("cyan"), hex
# ("#7aa2f7") and ANSI indices ("12").
#
# Two keys select a whole palette underneath the slots: `name` is an
# installed theme (`phux theme list`, `phux theme install URL`) and
# `file` is any Omarchy-schema colors.toml, e.g. Omarchy's own current
# theme. Slots set here still override the selected theme.
#
# [theme]
# name            = "tokyo-night"
# file            = "~/.local/state/omarchy/current/theme/colors.toml"
# accent          = "#5acfd0"  # focus: modal titles, query caret, active tab
# title           = "#ece9e2"  # section/window titles (tracks text)
# chord           = "#ece9e2"  # keybinding chords (body text, drawn bold)
# action          = "#5acfd0"  # action labels (tracks accent)
# dim             = "#aeb5bd"  # the recessive register: hints, sub-lines
# border          = "#8e969f"  # rules and modal borders
# section_header  = "#aeb5bd"  # headings inside help / pickers
# error           = "#ff9a97"  # error and alarm text (the failed tone)
# text            = "#ece9e2"  # body copy ON a filled panel (see surface)
# surface         = "#111921"  # sidebar + modal fill; "reset" = transparent
# shadow          = "reset"    # floating-modal drop shadow; reset = off
# selection_fg    = "#ece9e2"  # selected list row / copy-mode strip fg
# selection_bg    = "#0e4650"  # selected list row / copy-mode strip bg
# attention       = "#efb656"  # needs you: the status-bar count, asked marker
# sidebar_section = "#8e969f"  # sidebar section headers, unknown/ended marks
# agent_idle      = "#aab1b9"  # agent lifecycle: nothing needs you
# agent_working   = "#8ebdfd"  # agent lifecycle: live progress
# agent_blocked   = "#efb656"  # agent lifecycle: needs you
# agent_done      = "#85d088"  # agent lifecycle: finished
# agent_failed    = "#ff9a97"  # a pane that failed (nonzero exit, lost host)
# divider         = "#8e969f"  # pane rules off the focused frame
# divider_focus   = "#5acfd0"  # the focused pane's own rules (also bold)
# pane_title      = "#aeb5bd"  # an unfocused pane's label on its top rule
# pane_title_focus = "#5acfd0" # the focused pane's label (also bold)
#
# These are the house look in dark mode on a 24-bit terminal. phux solves
# every slot from the selected theme (or the house look) so each one that
# paints text or a rule clears 4.5:1 (WCAG AA) against `surface`, in three
# ordered rungs: rules, recessive text, then focus plus BOLD. A slot set
# here is used exactly as written, on any terminal. Retinting one slot is
# fine; dropping a rung below the floor makes chrome that some people
# cannot see at all.

# The sidebar (prefix-b toggles it), ON by default.
#
#   Agents      every agent, in stable order, under a chip row that
#               filters it in one click: `all`, `this` (this session's),
#               or `need` (blocked or asking, or finished and not yet
#               looked at); an `@` chip steps through the machines when
#               agents run on more than one. `prefix a` steps the same
#               filter, and the choice is kept across attaches.
#   Sessions    session names, with the current session's tabs nested
#               below and a host line per machine when there is more
#               than one.
#
# Clicking an agent row navigates to its tab, switching sessions if needed.
# Session names and host rows switch to that session with its host qualifier.
# The Agents and Sessions headings open their full management views. Agents
# overflow opens the agents dashboard; Sessions overflow opens the picker.
# The footer keeps a single New tab row; Commands and Settings live on
# the palette and the context menu.
#
# Width 20 (the default) fits a badge, a name, and a right-hand tag and
# leaves the terminal its columns. A positive width reserves exactly that
# many columns; 0 adapts to one quarter of the viewport, bounded to 28–40
# columns, for longer names on a wide terminal. It docks on the `position` edge ("left" or "right")
# and the panes tile into the remaining area. `prefix-b` turns it off, and
# that choice now sticks across session switches for the life of the
# attach.
#
# The strip yields on a terminal too narrow to afford it: below
# resolved width + 40 columns it is not reserved at all and the panes get the
# whole viewport back, because a strip that leaves 30 columns of actual
# work is costing you the very panes it exists to help you move between.
# At those widths `prefix-b` rings the bell instead of toggling nothing,
# and the agents dashboard (`prefix A`, or the status bar's `agents` chip)
# is the navigation surface — it opens full-screen there.
#
# Agents on top and Sessions below share the body at a fixed line:
# `agents-share` is the Agents panel's percent of the body, half (50) by
# default, whatever the agent population. Gaining or resolving an agent never
# moves Sessions; an empty Agents panel keeps its header and a quiet
# placeholder. Set `agents-share = 0` to drop the panel and give Sessions the
# whole strip.
#
# `recent-first = true` lists the session you used last on top instead of in
# the order you arranged them.
#
# [sidebar]
# enabled = true
# width = 20
# position = "left"
# agents-share = 50
# recent-first = false

# Responsive-chrome breakpoints. The chrome adapts to small terminals
# around three thresholds; these move them without moving the behaviour.
# Shipped values shown, each derived from content rather than from a
# round number.
#
# `compact-cols` / `compact-rows`: at or below these a viewport is
# column- or row-starved, and overlays go full-bleed on that axis
# instead of floating. The axes are judged independently, because a
# short wide terminal and a narrow tall one want opposite things. Raise
# them for full-bleed pickers on a roomier terminal; lower them to keep
# floating modals on a small one.
#
# `min-pane-cols`: the narrowest pane area worth tiling into. The
# `[sidebar]` strip is not reserved below `[sidebar] width` + this, so
# lowering it keeps the strip on a narrower terminal.
#
# All three are plain counts with no reserved values: 0 disables a
# threshold, a very large value pins the opposite, and both are
# legitimate configurations rather than errors.
#
# `new-tab-after-current`: a new tab opens right after the one in view
# instead of at the end of the strip.
#
# `dim-unfocused`: in a tab with several panes, the ones without focus
# are painted faint. How faint is up to your terminal.
#
# `title`: the window title of the terminal phux runs in, which your
# window manager and window switcher show. `{session}` is the session
# name and `{window}` the tab in view. The old title comes back on
# detach; "" leaves the title alone.
#
# [chrome]
# compact-cols = 64
# compact-rows = 18
# min-pane-cols = 40
# new-tab-after-current = false
# dim-unfocused = false
# title = "{session}: {window}"

# Agent notifications. The TUI
# posts one when an agent becomes blocked or asks for you, and when an
# agent that was working finishes. "Finished" fires once per run: looking
# at the pane before the notification goes out cancels it, and an agent
# in the pane you are looking at stays quiet while the terminal window
# has focus (suppress-focused). Bursts inside a second coalesce into one.
#
# `mode`: "terminal" writes an OSC notification to the outer terminal,
# so it reaches your desktop over SSH too; "system" uses the desktop
# notifier of the machine the TUI runs on (osascript on macOS,
# notify-send elsewhere); "bell" rings the terminal bell; "off".
#
# `terminal-protocol`: "auto" picks OSC 99 for kitty, OSC 777 for
# Ghostty, WezTerm, and foot, and OSC 9 otherwise. Over SSH the
# environment may not name your terminal, so pin "osc9", "osc777", or
# "osc99" if auto guesses wrong. Inside tmux the sequence is wrapped for
# passthrough (tmux needs `set -g allow-passthrough on`).
#
# A note a program posts with `phux notify` shows as a toast; a warn or
# error note for a pane you can't see also notifies, the same way.
#
# `from-programs`: "notes" makes each OSC 9 and OSC 777 from a pane its
# note, at most one a second per pane, and a notification when the pane
# is out of sight. "off" keeps only the bell each one rings. The server
# reads it when it starts.
#
# [notifications]
# mode = "terminal"
# terminal-protocol = "auto"
# blocked = true
# done = true
# suppress-focused = true
# sound = false
# from-programs = "notes"

# Authorization posture. Read once
# at server start; a change needs a restart.
#
# Unset is `local`, except that a configured remote listener, relay
# connector, or workload authority location (`PHUX_WORKLOAD_CA`, ...)
# refuses to start the server and names `paired` as the remedy: nothing
# ever grants a remote connection the owner's authority.
# The overlay listener is auto-bound only under `paired`.
#
# `local`: the owner's Unix socket only. A configured remote listener
# (`--listen`, `--quic`, their environment variables,
# or a `[[connector]]`) refuses to start the server.
#
# `paired`: the owner's Unix socket keeps full authority; every TLS
# connection must present a workload certificate enrolled with
# `phux workload add-key` and holds only its registry ceiling.
#
# [policy]
# mode = "paired"

# A certificate that browsers trust, beside the one that paired devices know
# (`docs/remote-reference.md#a-certificate-that-browsers-trust`). Read at server
# start; the certificate itself is read again when it is renewed.
#
# "tailscale" has Tailscale get one for this machine's name in the tailnet,
# which puts that name into public logs for good. Or name two PEM files.
#
# [browser]
# certificate = "tailscale"
# certificate = "/home/ana/certs/box.pem"
# key = "/home/ana/certs/box.key"

# Signed audit log (`docs/security.md#audit-log`). Read at server start.
#
# `summary` (default) folds local owner reads (`GET_*`, `ARRANGEMENT_GET`,
# `MIRROR_PROVIDE`, local `connection.open`/`close`) into one `command.summary`
# record per minute per (client, action, target). Remote reads and all
# `change` and `security` records always write one record each.
# `full` writes every local read and connection individually. A machine policy
# with `audit-reads = "full"` overrides `summary`.
#
# [audit]
# reads = "summary"
```
