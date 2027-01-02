---
group: customize
order: 8
---

# Lua

Use Rex Lua scripts to bind keys, define actions and work with phux sessions.

phux runs Lua 5.1. Use `rex.exec` for commands; `io.popen` and `os.execute`
are disabled.

## Point phux at the file

```toml
# config.toml
[lua]
init = "~/.config/rex/init.lua"
```

Without `init`, phux loads `init.lua` beside `config.toml` when one exists; a
relative path resolves from the folder containing `config.toml`.

```sh
phux lua check            # load it; list problems with the line that caused each
phux lua actions          # actions, their arguments and where each was defined
phux lua keymap           # its keys, and each in phux's key syntax
```

Every flag is in the [CLI reference](./reference/cli.md#phux-lua).
`check`, `actions` and `keymap` exit nonzero on configuration errors.
`check` counts actions, bindings, default key removals, modes and settings; if
loading stops, counts cover only what ran. `check --json` includes diagnostics
and the settings themselves. `actions` and `keymap` never print partial lists.
With `--json`, Lua `print`, `io.write` and `io.stdout:write` are discarded so
the result can be piped to a JSON reader; this includes `lua do`.

## Try the examples

- [Session picker](../examples/lua/sessions.lua): copy `sessions.lua` beside
  `init.lua`, add `require("sessions")` and run `phux config reload`. Press
  Ctrl+Alt+S or choose **Switch session by name** in the palette. It asks
  the server for sessions only when opened.
- [Session count](../examples/plugins/lua-sessions/phux-plugin.toml):
  a status widget that runs `phux lua do` every 30 seconds.
- [Agent bell](../examples/plugins/lua-agent-bell/bell.lua): a bell from a
  local pane in an `agent-*` session raises a native `phux notify` warning.
  Its `exec` grant allows **any** `phux` command. Read the script first.

From a checkout, try an example manifest with `phux` on `PATH`:

```sh
phux plugin validate examples/plugins/lua-sessions
phux plugin link examples/plugins/lua-sessions
phux config reload
```

Use the same commands for `examples/plugins/lua-agent-bell`.

See [managing plugins](./plugins.md#managing-plugins) for startup scripts,
versioned installs and removal.

## Set up Lua Language Server

Run this in the workspace where you edit your Lua files:

```sh
phux lua types > rex.d.lua
```

LuaLS reads the file for completion and diagnostics. Keep it in
the workspace or add its directory to `Lua.workspace.library`. Set
`Lua.runtime.version` to `Lua 5.1`. In scripts that use script-only methods,
give a local alias the script type:

```lua
local script = rex --[[@as Rex.Script]]
script.sleep(0.5)
```

`rex.call` takes the Rex methods provided
by its host, such as `session.list`.

`phux lua types --check rex.d.lua` exits 1 if the file is stale.

## In the terminal client

`phux attach` loads the file. Its actions are in the command palette, and its
keys work as keys bound in `config.toml` do:

- A key without a mode goes in `[keybindings.global]`, so it works without the
  prefix; `mode/key` goes in that key mode.
- Rex's `cmd` is phux's `D-` (Super): `alt+cmd+f` is `M-D-f`. A terminal sends
  `D-` keys only when it speaks the kitty keyboard protocol and does not keep
  the key for itself.
- A key may name one of Rex's own actions, such as
  `rex.bind("cmd+d", "pane.split", { direction = "down" })`.
- `rex.mode` declares a phux key mode. Use lowercase ASCII letters, digits,
  `-` and `_` in its name. Binding `resize/h` creates `resize` even without
  a declaration. `client.mode.enter { name = ... }`
  is phux's `enter-mode`, and `client.mode.exit` is `exit-mode`.
- `rex.unbind` removes a key phux binds by default.
- `config.toml` wins within each table. Unbinding a prefix key leaves
  the same chord available globally and in modes.
- To find `resize/h`, use `rex.bindings{mode="resize", key="h"}`.
  An invalid `key` reports an error and matches nothing.
- `phux config reload` also checks the Lua file. If key discovery fails,
  the previous settings stay active. Run `phux lua check` for details.
- The client gives the file 3 seconds to name its keys: one that runs
  longer, or waits on a slow `rex.exec` at load, loses those after that. The Lua thread allows 30 seconds.

What only a client can do runs in the client that ran the action, since
phux keeps focus, zoom, and floating panes in each client:

| Rex | In the terminal client |
| --- | --- |
| `pane.split`, `pane.split.left` ... | `split-pane`; a left or up split opens right or below |
| `pane.focus`, `session.focus_direction` | `focus-direction` |
| `session.focus_block` | `focus-pane` |
| `pane.zoom`, `session.zoom_block` | `toggle-zoom` |
| `pane.resize` | `resize-pane` |
| `pane.move`, `pane.move.left` ... | move the pane by swapping it with its neighbor |
| `pane.rename` | prompt for a pane label |
| `pane.send_key` | the key's bytes, typed into the pane |
| `client.tab.*`, `session.focus_window` | `new-tab`, `select-tab`, ... |
| `session.select` | `switch-session` |
| `session.new_window` | create a tab and activate it in the calling client unless `focus = false` |
| `session.new_layer` | open one popup running the layer's first block and return its `layer_id` and `block_ids` |
| `session.close_layer` | close the popup identified by the returned `layer_id` |
| `client.url.open` | the system's opener |
| `rex.ui.pick`, `rex.ui.input` | a list, or a one-line prompt |

Pass up to 2,000 items with distinct IDs, numbered from 1 without gaps. Type
to filter, or set `value` to start with a filter; `placeholder` hints at what
to type when the field is empty, and `confirm` labels the submit action. With
`multiple = true`, Tab toggles a check and Enter returns checked IDs in list
order, including hidden rows; if nothing is checked, Enter returns the
highlighted ID. For one choice, `allow_other = true` accepts unmatched
text as `{ text = ... }`.

A question waits until no other question is on screen. Dismissal returns
`cancelled`. Its timeout includes the queue and defaults to 300 seconds
(maximum 3,600). Errors from an action show on the status bar.

Lua reaches the server over the socket the client attached through. Attached
over SSH or QUIC, Lua runs without a server: its server calls fail.

The Blood terminal client runs it in a process beside it:

- `reload-config` reloads it. After a mistake the last good keys stay. A script
  that still runs after two seconds is stopped, unless it waits for your answer.
- Server calls to another machine fail for now.
- After three unanswered questions in a row more are `cancelled` until you run
  an action or key.
- One layer is open at a time. Calls that change one, and
  `session.float_block`, are `unsupported`.

## In the desktop app

The desktop app on macOS and Linux loads the same file when it opens, on
a Lua thread of its own:

- Its actions are rows in the command palette, each showing its key.
- A key without a mode and with one chord binds in the app, as a `[rune.keys]`
  line does; a `[rune.keys]` line for that chord wins. Mode keys and sequences
  such as `ctrl+b>c` stay with the terminal client.
- `rex.unbind` frees the app's own chord.
- `rex.ui.pick` and `rex.ui.input` open the app's picker sheet. Typing filters
  a pick; with `multiple`, Tab ticks an item.
- Splits, focus, resizing, zoom, tabs, sessions and the palette run the app's
  own commands. `pane.send_key`, floating panes, and focusing a pane or tab by
  id are not available.
- An error from an action, and a `warn` or `error` log line, shows as a notice.
  Other log lines go to the app's event log.
- Server calls fail with `unsupported` for now: Lua in the app has no server
  connection yet.

The [Blood app](./blood-desktop.md#your-lua-file) loads the file too, and server
calls work there.

## From a shell

```sh
phux lua do pick_file                 # an action from the file
phux lua do tidy.lua --all            # a script; --for 10 keeps it 10 seconds
phux lua do -e 'return assert(rex.call("session.list"))'
phux lua do -e 'return rex.args.id' --args '{"id":3}' id=7  # prints 7 offline
```

`KEY=VALUE` pairs override the JSON object in `--args`; the last pair wins.
The script sees `id=7` as a number in `rex.args`. With `--action`, the action
reads the same input using its declared types. So
`args = { id = "string", count = "number?" }` makes `id` required, passes `"7"`
to the action, and lets you omit `count`. Use `--args -` to read JSON from
stdin; if the script comes from stdin (`phux lua do -`), pass JSON inline or
use `--args @FILE`.

Server calls and event subscriptions need a running server. `rex.call` returns
`nil, error` on failure; `assert` makes the CLI report it and exit 1. `phux lua
do` supports `rex.on`, `rex.wait`, timers and events. `terminal.process_changed`
follows server updates to the pane's foreground process. A script run inside a
pane starts in that pane's session. A script has no client, so client actions
fail with `no_client`.

## The API

[Lua API](./lua-api.md) lists the functions, methods, events and timers.

## What differs from Rex

- Ids are phux's: `session:<key>`, `window:<session>/<group-hex>` and `block:<N>`
  (the pane's `PHUX_TERMINAL_ID`).
- `session.new_split` places a block beside another block or,
  [with the server in Blood](./lua-api.md#with-the-server-in-blood), beside all
  that is in a window. It can't place one beside a split within another.
- The client runs the file's top level twice on each load: once on its own
  thread to read keys, once on the Lua thread that runs actions. Server calls
  fail on the first run.

## Which Lua a plugin needs

A plugin manifest names the revision of this Lua API its code was written
for, as Rex's `rex-plugin.toml` does:

```toml
# phux-plugin.toml
rex_api = 1
```

phux runs revision 1. `phux plugin install`, `update` and `validate` refuse a
plugin that needs a newer revision and say to upgrade phux; an update that
would need one keeps the installed copy. The revision changes only when Lua
written for the new API would misbehave on an older phux. `phux lua check
--json` prints it as `rex_api`.

## Plugins that run `rex`

Some plugins run the Rex command-line tool from helper scripts, such as a file
picker that types its choice with `rex send`. phux writes its own `rex` to
`rex-bin/` in its state folder (`~/.local/state/phux`) and names that folder in
`REX_BIN_DIR` for Lua, the commands Lua starts, and the panes Lua floats. That
`rex` runs these on phux:

| Command | On phux |
| --- | --- |
| `rex send -b PANE -- TEXT` | types `TEXT` into the pane |
| `rex block capture -b PANE` | prints the pane's screen and scrollback |
| `rex do SCRIPT KEY=VALUE ...` | `phux lua do`; `--for 30m` takes Rex's units |
| `rex focus PANE` | succeeds while the pane exists: a float hands focus back when it closes |

Other commands exit 2. `-S` is ignored: it runs on the server Lua uses.

The `rex` of a phux whose command line is in Blood also runs `ls`, `new`, `run`,
`split`, `kill`, `send-key`, `capture`, `move`, `swap`, `wait`, `whoami`,
`config reload`, `api call`, and the `session`, `window`, `block` and `client`
commands, with Rex's flags and exit codes. There a plugin that starts the `rex`
inside Rex's app gets this one, so plugins written for Rex on macOS run as they
are. To start Rex itself, run it through a shell.

## Plugin event scripts

A plugin's `[[lua.scripts]]` entry in `phux-plugin.toml` is a Lua event script,
as a Rex `rex-plugin.toml` declares one for rexd: `rex.on` handlers the server
keeps running. Start with the
[journal manifest](../examples/plugins/lua-journal/phux-plugin.toml) and
[handlers](../examples/plugins/lua-journal/lua/journal.lua); they need no
grants.

- Each script is a [startup sidecar](./plugins.md#startup-sidecars) named by
  `name`: the same limits, environment, log, restarts and `phux plugin inspect`
  row. `phux plugin log --startup journal` prints its log.
- The server runs it with its own `phux`, as `phux lua do SCRIPT --all` would:
  it hears every session, including later ones, from the plugin's folder.
  `print` lines are stamped with the time and written at once.
- A handler error is logged and the script keeps going, as is a handler that
  runs past 50 million Lua instructions; the script's Lua has a 64 MiB budget.
  An error at the top of the file, or the process dying, is a failure and
  restarts it. A script with no handlers, or one that calls `rex.stop(0)`,
  stops.
- See [script grants](./plugins.md#lua-script-grants) and
  [process options](./plugins.md#lua-process-options). A refused operation
  reports `capability denied: ...`.
