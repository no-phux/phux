---
group: customize
order: 5
---

# Plugin API: build extensions for the phux terminal multiplexer

phux is a terminal multiplexer with a plugin API. A plugin is a directory
with a `phux-plugin.toml` manifest whose commands run as separate processes.
It adds actions, panes, status-bar widgets,
sidebar sections, themes, hooks, agent declarations, and supervised
sidecars. Every `phux plugin` subcommand and flag is in the
[CLI reference](./reference/cli.md#phux-plugin); the manifest schema is
[plugin.schema.json](./spec/plugin.schema.json).

**A plugin runs as you.** phux never loads plugin code into the server and
runs every command as a separate process, but that is not a sandbox. A
plugin's commands and build steps can do anything your user can. Read one
before you install it.

## Managing plugins

```sh
phux plugin install someone/phux-plugin          # github.com/someone/phux-plugin
phux plugin install someone/dotfiles/plugins/x   # a subdirectory
phux plugin install https://git.example/p.git --subdir plugins/x --rev v1.2.0
phux config reload
```

`install` copies the plugin, runs its `[[build]]` steps, and adds a
`[[plugins]]` entry to your config; sources, `plugins.lock`, and `update`
are in the [CLI reference](./reference/cli.md#phux-plugin-install).
`phux plugin remove ID` unlinks it and drops it from `plugins.lock`, so
`update` stops fetching it; `unlink` only takes it out of your config.

Trust is explicit. A git install or update with `[[build]]` steps prints
them and asks `[y/N]` (`--yes` skips; without a terminal it refuses).
Approval is remembered by a hash of the step argv, not of the files those
steps run. A token in a URL is stripped before it is stored or printed; use
a git credential helper for private repositories.

When changes apply:

- Actions, keys, panes, widgets, sidebar sections, themes: `phux config reload`.
  A queued reload is not proof that each connected client adopted a generation.
- `[[events]]` hooks, `[[startup]]` sidecars and Lua scripts:
  `phux plugin enable`, `disable`, `remove` and `phux config reload`
  signal the running server.

With multiple local servers, `phux --socket PATH plugin inspect ID` shows
that server's runtime state. `list`, `enable`, `disable` and `remove` also
accept `--socket`. It selects the server to query or signal; config edits
still apply to the current profile.

## Writing a plugin

```sh
phux plugin new hello        # manifest, one action, one hook, a script, a README
phux plugin validate hello
phux plugin link hello
```

A manifest:

```toml
id = "example.pane-tools"
name = "Pane Tools"
version = "0.1.0"
min_phux_version = "0.0.2"

[[actions]]
id = "summarize"
title = "Summarize pane"
contexts = ["pane"]
command = ["python3", "summarize.py"]
keys = "t s"                       # C-a t s; your bindings win

[[events]]
id = "log-exit"
title = "Log pane exit"
on = "pane-exit"                   # a hook event
command = ["sh", "-c", "echo \"$PHUX_EXIT_CODE\" >> exits.log"]

[[sidebar]]
id = "exits"
title = "Last exit"
format = "{window}: exit {exit}"   # a pane gets a row only when every token resolves
rows = 3
```

`command` is always an argv, never a shell string; it runs from the plugin
directory. The tables are `[[actions]]`, `[[events]]`, `[[panes]]`
(`placement` = `split`, `tab`, `zoomed`, `overlay`), `[[widgets]]` (a
[widget](./reference/widgets.md) plus a `slot`), `[[sidebar]]`,
`[[themes]]` (a `path` to a directory with `colors.toml`), `[[agents]]`,
`[[build]]` (killed after five minutes), and `[[startup]]`.
`platforms = ["linux", "macos"]` limits the plugin or one entry.

### Manifest fields

Use a regular UTF-8 file up to 1 MiB. All sections below the root are
optional. See the [manifest schema](./spec/plugin.schema.json) for types.
Use plain array names: the loader rejects `-append` keys even if an editor
suggests them. `[[workspaces]]` is a legacy alias for `[[profiles]]`.
Run `phux plugin validate` on the directory to check versions and paths.

For action permissions see [the dialogue protocol](./plugin-dialogue.md).
For script permissions see [Lua capabilities](./lua.md#plugin-event-scripts).
Granting a picker to an action does not give a Lua script filesystem access.

| Section | Required | Optional |
| --- | --- | --- |
| Root | `id`, `name`, `version`, `min_phux_version` | `actions`, `agents`, `build`, `description`, `events`, `links`, `lua`, `panes`, `platforms`, `profiles`, `rex_api`, `sidebar`, `startup`, `themes`, `ui`, `widgets` |
| `[lua.capabilities]` | — | `exec`, `network`, `read`, `write` |
| `[[actions]]` | `id`, `title`, `command` | `capabilities`, `contexts`, `description`, `keys`, `platforms`, `protocol`, `shortcut` |
| `[[agents]]` | `id`, `label` | `attention`, `contexts`, `description`, `state` |
| `[[build]]` | `command` | `platforms` |
| `[[events]]` | `id`, `title`, `on`, `command` | `description`, `platforms` |
| `[[links]]` | `id`, `title`, `command` | `contexts`, `description`, `patterns`, `platforms`, `run_on`, `schemes` |
| `[lua]` | — | `capabilities`, `scripts` |
| `[[lua.scripts]]` | `name`, `path` | `platforms` |
| `[[panes]]` | `id`, `title`, `command` | `description`, `placement`, `platforms` |
| `[[profiles]]` | `id`, `title` | `actions`, `agents`, `contexts`, `description`, `events`, `panes` |
| `[[sidebar]]` | `id`, `title`, `format` | `rows` |
| `[[startup]]` | `id`, `command` | `platforms` |
| `[[themes]]` | `name`, `path` | — |
| `[ui]` | `entry`, `contract` | `capabilities` |
| `[[widgets]]` | `id`, `kind` | `slot` |
| `[[profiles.panes]]` | `id`, `pane`, `role` | `description` |

### Manifest defaults and limits

- `platforms` accepts `linux`, `macos`, `windows`. Omit it to allow all;
  an empty array matches none.
- Actions default to `protocol = "legacy"`. A nonempty `capabilities` list
  requires `"stdio-v1"` and cannot repeat a capability.
- Each link handler needs at least one scheme or pattern.
- Plugin IDs and Lua script names take 1–120 ASCII letters, digits,
  underscores, hyphens or colons after trimming. Plugin IDs can also
  contain dots. Dot-only IDs and `server` (any case) are reserved.
- `command` is a nonempty array of strings. Each part is trimmed and
  must remain nonempty.
- Agent `state`: `unknown` (default), `idle`, `working`, `blocked`.
  `attention`: `none`, `low`, `normal` (default), `high`.
- Pane `placement`: `overlay` (default), `split`, `tab`, `zoomed`.
- Sidebar `rows`: 1–8 (default 3). Widget `slot`: `left`, `center`,
  `right` (default). Options depend on the widget `kind`.
- If present, `rex_api` must be the integer `1`. Lua script names share
  the eight-entry limit and ID namespace with `[[startup]]`. Use a
  relative `/`-separated path to a `.lua` file under the plugin root.
  Symlinks are refused, including intermediate directories.

### Lua script grants

All [event scripts](./lua.md#plugin-event-scripts) in a plugin share
`[lua.capabilities]`. Each key defaults to `false`. Scripts can always
read their own plugin. For the three list grants, `true` allows all
and `false` is equivalent to `[]`.

| Key | Type | Scope |
| --- | --- | --- |
| `exec` | Boolean or string array | Exact program names or paths for `rex.exec` and pane command arrays. `git` and `/usr/bin/git` are distinct. Shell command strings and typing into a terminal (including `initial_input`) require `true`. |
| `read` | Boolean or string array | Files and directories, including descendants, for reading, loading and `require`. |
| `write` | Boolean or string array | Files and directories for writing, creating, removing and renaming. |
| `network` | Boolean | Other servers via `rex.server` and opening URLs via `client.url.open`. |

Relative paths start at the plugin root; `~/` expands to the home directory.
Native modules and precompiled chunks require all four grants set to `true`.

With restricted grants, `io.open` modes containing `+` require both read and
write access. `os.rename` needs write access to both paths. On denial,
`io.open`, `os.rename` and `os.remove` return `nil, message`; `io.lines`,
`io.input` and `io.output` raise an error. `os.exit` raises an error, and
only `debug.getinfo` and `debug.traceback` remain in `debug`.

Even with all grants, `io.popen` and `os.execute` raise errors. Use `rex.exec`.
A `shell` path in launch options must pass the `exec` check, including in
nested layouts. `pane.send_key` and `com.superlogical.terminal.write` require
`exec = true`.

### Lua process options

Pass a nonempty argument list to `rex.exec` or `rex.exec.start`. Numbers
become strings. Both accept an optional second table:

| Key | Meaning |
| --- | --- |
| `cwd`, `stdin` | Working directory and input strings. `cwd` expands `~` and `~/`. Only `start` accepts `stdin = true` to keep the pipe open for `process:write`. |
| `clear_env`, `env` | `clear_env = true` drops inherited variables before applying the `env` table. String or number values set a variable; `false` removes it. |
| `timeout` | Positive seconds from launch. Checked during waits. Default: none. |
| `stdout`, `stderr` | Capture by default. `false` discards. Only `start` takes chunk callbacks. Discarded and callback streams return empty strings. |
| `text`, `detach` | `text` is accepted and ignored. Only `start` accepts `detach` (default false) to skip termination when the runtime exits. |

`rex.exec` and `process:wait()` return `code`, `stdout`, `stderr` and `ok`
(exit 0 without timeout). A command timeout sets `timed_out = true`.
On Unix, signal termination sets `code = -1` and `signal`.

`start` exposes `process.pid`. `process:wait(0)` polls. A wait limit
alone returns `nil, "timeout"` without stopping the child.
Unix `process:kill()` defaults to `TERM`. Names ignore case and an
optional `SIG` prefix: `HUP`, `INT`, `QUIT`, `KILL`, `USR1`, `USR2`, `TERM`,
`STOP`, `CONT`. Accepted numbers: 1, 2, 3, 9, 15. Unsupported signals and
non-Unix hosts return `false`.

### What each process gets

All run from the package with `PHUX_PLUGIN_ID`, `PHUX_PLUGIN_ROOT`, and
persistent `PHUX_PLUGIN_STATE` outside replaceable code.

- **Actions** get a scrubbed environment: only `PATH`, `HOME`, `LANG`,
  `LC_ALL`, `TMPDIR`, `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_STATE_HOME`,
  and `PHUX_BIN`, plus `PHUX_PLUGIN_ACTION_ID` and `PHUX_ACTION_CONTEXT`. On
  Unix `PHUX_SOCKET` is deliberately unusable, so a nested `phux` does not
  silently reach your server.
- **Event hooks** get a [config hook's environment](./hooks.md#matching)
  plus `PHUX_PLUGIN_EVENT_ID`. The server queues up to 64 events and
  runs up to 8 hooks at once. A full queue drops the event; hitting the
  concurrency limit drops individual runs. Each server hook has 30 seconds.
  Use a startup sidecar for long-lived processes: phux stops the hook's
  process group even when the command exits successfully. The CLI handles
  `worktree-created` separately, before it starts the session.
- **Panes** are ordinary panes with `PHUX_PLUGIN_PANE_ID`, `PHUX_SOCKET`,
  and `PHUX_TERMINAL_ID`.
- **Startup sidecars**: see [below](#startup-sidecars).

A plugin's `exec` widget runs in the client with no plugin variables, from
the client's working directory.

## What each client draws

| Declaration | Terminal UI | Desktop app |
| --- | --- | --- |
| `[[actions]]` | palette, keys | palette |
| `[[links]]` | no (the URL picker copies) | ⌘-click |
| `[[sidebar]]` | between Agents and Sessions | between the session list and its footer |
| `[[widgets]]` | its status-bar slot | `exec` and `text`, in the title bar |
| `[[panes]]` | palette, keys | no |
| `[ui]` | no | with `[labs] plugin-ui` ([In-app UI](#in-app-ui)) |

The desktop app runs plugins on Linux and macOS. Its phone form draws actions only,
and the iOS app runs no plugin commands.

A `[[sidebar]]` section means the same in both: a heading over `rows`
reserved rows, one row per pane of the attached session whose `format`
resolves every token (`none` when no pane does, `+N more` past its rows),
in tab then split order; a click shows that pane. Rows drop control
characters and stop at 256 characters. At most four sections are laid, and
only while the client's own list keeps eight rows; the last declared yields
first.

An `exec` widget runs on its `interval` (at least a second), stops at the
interval or ten seconds, whichever is sooner, and shows the first line of
stdout, read to at most 4 KiB; the rest is drained and stderr discarded. A
non-zero exit still shows what it printed; a command that fails to start or
times out keeps the last good line. The terminal UI draws its SGR colours;
the app draws the words in its own ink, escapes stripped, and leaves the other
widget kinds (a clock, the tab list, the prefix) to its own chrome. The app
reads sections and widgets again when `config.toml` changes.

phux owns the `PHUX_` prefix. A plugin names its own settings another way
(`CONTINUUM_DIR`, `AGENT_TOOLS_STATE_DIR`): `phux` reports a `PHUX_*`
variable it does not know as a mistake, and the names it does set are in the
[environment reference](./reference/environment.md#the-phux_-prefix).

## Running actions

An action runs on the machine that invokes it: the TUI palette or a key,
the app's palette, `phux config run`, or MCP.

```sh
phux config run example.pane-tools summarize \
  --target-json '{"host":"hub","resource_handle":"worker/@7"}' \
  --input-json '{"format":"short"}'
```

It prints the action's output and exits with its code. Bind one yourself
with `plugin-action` ([Key bindings](./keys.md#tables)); `input = { ... }`
in the binding passes JSON input.

`PHUX_ACTION_CONTEXT` is versioned JSON (at most 16 KiB) with
`schema_version`, `executor`, `source`, `target`, `input`, and `observed`.
The UI captures the target before the job starts, so an action must not
look up the client's later focus. Missing or ambiguous target facts are
absent, never guessed. An action that needs the server must call a public
operation from an authorized client.

## Portable action dialogue

An action that sets `protocol = "stdio-v1"` holds a dialogue with the client
that ran it: it can read panes, ask the person to pick or type, and focus,
open, or close panes. [Plugin action dialogue](./plugin-dialogue.md) has the
manifest fields, the wire format and scope, and the standalone examples.

## Link handlers

A `[[links]]` entry runs when you ⌘-click (Ctrl-click off macOS) a link it
takes in the app, instead of the default open. The first handler whose
`schemes` or `patterns` match wins; a pattern is a glob over the whole link
where `*` matches anything. With no match the click opens as before. A
handler's pattern also makes a matching word clickable, in panes on other
machines too.

```toml
[[links]]
id = "edit"
title = "Open in Neovim"
patterns = ["*.rs:*"]
run_on = "pane-host"
command = ["nvim", "+{line}", "{path}"]
```

`{url}` is the link as clicked, `{path}` and `{line}` split a `:line[:col]`
suffix off it, and `{pane}`, `{host}` (empty for this machine) and `{cwd}`
describe the pane. Each fills in inside one argv element and is also set
as `PHUX_LINK_URL`, `PHUX_LINK_PATH`, `PHUX_LINK_LINE`, `PHUX_LINK_PANE`,
`PHUX_LINK_HOST` and `PHUX_LINK_CWD`. A shell command (`sh -c` and the
like) may not use placeholders: it reads the variables, so output can't
inject code. A link that starts with `-` matches no handler.

- `run_on = "client"` (the default) runs on the machine you clicked from,
  in the pane's directory when the pane is local, else the plugin's.
- `run_on = "pane-host"` opens a split beside the pane running the command
  in its directory, on the server that runs it. A federated satellite's
  pane refuses it; open a client on that machine.

The terminal UI's URL picker still only copies.

## In-app UI

A `[ui]` table declares scripts the desktop app runs inside the
app's window, in a confined JavaScript engine: no files, network, processes or
`eval`, only the capabilities the table lists and you allow. It is a lab:
a build with the `plugin-ui` feature runs them while `[labs] plugin-ui` is
on.

```toml
[ui]
entry = "ui.js"                  # a .js file under the plugin folder
contract = "0.2"                 # the major must match; a newer minor loads
capabilities = ["panes.read", "panes.focus", "actions.run", "storage"]
```

| Capability | What the scripts get |
| --- | --- |
| `panes.read` | the facts a `[[sidebar]]` format reads: each pane's title, folder, tab, agent and its state |
| `panes.focus` | show a pane, only when you press something the plugin drew |
| `actions.run` | run one of this plugin's own `[[actions]]`, only when you press |
| `storage` | a small store of its own (up to 64 KiB) in the desktop app's preferences |

The contract is `MAJOR.MINOR`. A minor adds to the surface and removes
nothing, so scripts written for an older minor run unchanged; a manifest
asking for a newer minor than the app's loads, and what that minor added
is absent (`phux plugin validate` says so). A new major is refused. 0.2
added `storage` and panels; an older phux refuses a manifest that asks for
`storage`, as it doesn't know the capability.

`phux plugin validate` checks that the entry is a regular `.js` file inside
the folder, the contract parses and its major is this phux's, and every
capability is known. The terminal UI, the phone and the iOS app ignore
`[ui]`. Writing the scripts, the prompt that turns a plugin on, and the
security model are in
[clients/rune/PLUGIN_UI.md](../clients/rune/PLUGIN_UI.md), and
[examples/plugins/agent-board](../examples/plugins/agent-board/README.md)
is a working plugin to copy.

## Startup sidecars

A `[[startup]]` entry is a long-running process the server supervises for
its lifetime, such as a local web server.

```toml
[[startup]]
id = "web"
command = ["bun", "server.ts"]
```

- At most 8 per manifest and 8 across all plugins, in `[[plugins]]` order.
- Started once the server accepts connections, including after `phux
  upgrade`. Environment is the server's minus pane identity, plus
  `PHUX_SOCKET`, `PHUX_PLUGIN_NAME`, `PHUX_PLUGIN_VERSION`, and
  `PHUX_PLUGIN_STATE` (a private state directory). Stdin is `/dev/null`;
  output goes to a rotated log ([files](./reference/files.md)).
- A failure restarts it with backoff from 1 to 30 seconds; the sixth failure
  in ten minutes gives up until the next start or a disable/enable. Exit 0
  is a deliberate stop.
- On server exit, upgrade, or disable, the process group gets `SIGTERM`,
  then `SIGKILL` after 5 seconds. Orphans from a killed server are reaped on
  the next start.

**A sidecar has owner-level access to `PHUX_SOCKET`**, and while connected
it keeps an idle server alive.

## Lua event scripts

A `[[lua.scripts]]` entry runs a Lua file the server keeps running as a
[startup sidecar](#startup-sidecars), as rexd runs a Rex `rex-plugin.toml`
script. [Lua: plugin event scripts](./lua.md#plugin-event-scripts) has the
manifest, the runtime limits, and what `[lua.capabilities]` grants.

## Listing a plugin

Give the repository the [GitHub topic `phux-plugin`](https://github.com/topics/phux-plugin)
and include a `phux-plugin.toml` that `phux plugin validate` accepts.

## First-party plugins

[`plugins/`](../plugins/README.md) holds the optional first-party plugins;
the starter [distro](./distros.md) enables some of them.

[Built-in plugins](./builtin-plugins.md) ship inside phux and are switched
on and off by name under `[builtin-plugins]`.

## Debugging

- `phux plugin validate` checks every configured manifest, including an
  `on` that names no hook event.
- `phux config keys` lists plugin keys as `plugin <id>`.
- `phux plugin log [--failed]` shows recent action, hook, and sidecar runs
  with exit status and duration; `--startup [ID]` prints sidecar logs.

If an action is missing, check `phux plugin list` and reopen the palette
after reloading. If a hook never logs, check `phux plugin inspect ID` for
the server's reload status, then trigger the event again.
