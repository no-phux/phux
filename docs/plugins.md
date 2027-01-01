---
group: customize
order: 5
---

# Plugin API

Use a `phux-plugin.toml` manifest to add commands, panes, themes and hooks.

**Plugins run as you.** Each command runs in a separate process with your
permissions. Review the code and build steps before installing.

## Managing plugins

```sh
phux plugin install someone/phux-plugin          # github.com/someone/phux-plugin
phux plugin install someone/dotfiles/plugins/x   # a subdirectory
phux plugin install https://git.example/p.git --subdir plugins/x --rev v1.2.0
phux config reload
```

`install` copies the plugin, runs `[[build]]` and adds it to your config.
`unlink` removes the config entry. `remove` also removes the lock entry
so updates stop fetching it. See [install options](./reference/cli.md#phux-plugin-install)
and [restoring a locked revision](../plugins/README.md#copies-installed-with-plugin-install).

Trust is explicit. A git install or update with `[[build]]` steps prints them
and asks `[y/N]` (`--yes` skips; without a terminal it refuses). Approval is
remembered by a hash of the step argv, not of the files those steps run. A
token in a URL is stripped before it is stored or printed; use a git
credential helper for private repositories.

When changes apply:

- Actions, keys, panes, widgets, sidebar sections and themes: `phux config
  reload`. A queued reload is not proof that every connected client adopted the
  new generation.
- `[[events]]` hooks, `[[startup]]` sidecars and Lua scripts use the server:
  `phux plugin enable`, `disable`, `remove` and `phux config reload` signal the
  running server.

With multiple local servers, `phux --socket PATH plugin inspect ID` shows that
server's runtime state. `list`, `enable`, `disable` and `remove` also accept
`--socket`: it selects the server to query or signal, while config edits still
apply to the current profile.

## Writing a plugin

```sh
phux plugin new hello        # manifest, one action, one hook, a script, a README
phux plugin validate hello
phux plugin link hello
phux config reload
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

`command` is an argument list. Commands run in the plugin directory.
To use shell syntax, call the shell explicitly as in `log-exit` above.
Build steps time out after five minutes.

### Manifest fields

Use a regular UTF-8 file up to 1 MiB; every section below the root is
optional. See the [manifest schema](./spec/plugin.schema.json) for types. Use
plain array names: the loader rejects `-append` keys even if an editor suggests
them. `[[workspaces]]` is a legacy alias for `[[profiles]]`. Run `phux plugin
validate` on the directory to check versions and paths.

Action permissions are in [Plugin action dialogue](./plugin-dialogue.md); Lua
script permissions are in [Lua capabilities](./lua.md#plugin-event-scripts).
Granting a picker to an action gives a Lua script no filesystem access.

The [manifest schema](./spec/plugin.schema.json) lists required and optional
fields for each section. Start with `id`, `name`, `version` and `min_phux_version`.
[Defaults and limits](./plugin-manifest.md) has what they accept.

| To add | Section | Example |
| --- | --- | --- |
| A command | `[[actions]]` | [External picker](../examples/plugins/external-picker/README.md) |
| [A word for `phux`](#a-word-for-phux) | `command` | [Omarchy](../plugins/omarchy/phux-plugin.toml) |
| A status item | `[[widgets]]` | [Session count](../examples/plugins/lua-sessions/phux-plugin.toml) |
| A colour scheme | `[[themes]]` | [Theme pack](../examples/plugins/theme-pack/README.md) |
| A background process | `[[startup]]` | [Agent sidecar](../examples/plugins/agent-sidecar/README.md) |
| A Lua event handler | `[[lua.scripts]]` | [Journal](../examples/plugins/lua-journal/README.md) |
| [Conversations](./plugin-talks.md) | `[[talks]]` | An agent's own notes, read in phux |
| [Tiles](./plugin-creators.md) | `[[creators]]` | [Web pages](../plugins/browser/phux-plugin.toml) |
| A desktop view | `[ui]` | [Agent board](../examples/plugins/agent-board/README.md) |

### Lua script grants

All [event scripts](./lua.md#plugin-event-scripts) in a plugin share
`[lua.capabilities]`. Each key defaults to `false`; scripts can always read
their own plugin. For the three list grants, `true` allows all and `false` is
equivalent to `[]`.

| Key | Type | Scope |
| --- | --- | --- |
| `exec` | Boolean or string array | Exact program names or paths for `rex.exec` and pane command arrays. `git` and `/usr/bin/git` are distinct. Shell command strings and typing into a terminal (including `initial_input`) require `true`. |
| `read` | Boolean or string array | Files and directories, including descendants, for reading, loading and `require`. |
| `write` | Boolean or string array | Files and directories for writing, creating, removing and renaming. |
| `network` | Boolean | Other servers via `rex.server` and opening URLs via `client.url.open`. |

Relative paths start at the plugin root; `~/` expands to the home directory.
Native modules and precompiled chunks require all four grants set to `true`.

With restricted grants, `io.open` modes containing `+` need both read and
write access, and `os.rename` needs write access to both paths. On denial,
`io.open`, `os.rename` and `os.remove` return `nil, message`; `io.lines`,
`io.input` and `io.output` raise. `os.exit` raises, and `debug` keeps only
`debug.getinfo`, which leaves out `func`, and `debug.traceback`.

Even with all grants, `io.popen` and `os.execute` raise; use `rex.exec`. A
`shell` path in launch options must pass the `exec` check, including in nested
layouts. What types into a terminal, or does what only someone who may type
there can do, requires `exec = true`: `pane.send_key`, `block.event`, and
`write`, `clear`, `reset`, `resize` and `program_resume_records` of
`com.superlogical.terminal`. With phux in Blood, its `list_dir` requires
`read = true`; `block.call`, `block.method`, `server.config_reload` and
actions of your own Lua file require all four grants.

### Lua process options

Pass a nonempty argv to `rex.exec` or `rex.exec.start`; numbers become
strings. Both take an optional second options table:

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

`start` exposes `process.pid`; `process:wait(0)` polls. A wait limit alone
returns `nil, "timeout"` without stopping the child.

Unix `process:kill()` defaults to `TERM`. Names ignore case and an optional
`SIG` prefix: `HUP`, `INT`, `QUIT`, `KILL`, `USR1`, `USR2`, `TERM`, `STOP`,
`CONT`; `1`, `2`, `3`, `9` and `15` are also accepted. Unsupported signals and
non-Unix hosts return `false`.

### What each process gets

All run from the package with `PHUX_PLUGIN_ID`, `PHUX_PLUGIN_ROOT` and
persistent `PHUX_PLUGIN_STATE` outside replaceable code.

- **Actions** get a scrubbed environment: only `PATH`, `HOME`, `LANG`,
  `LC_ALL`, `TMPDIR`, `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_STATE_HOME`
  and `PHUX_BIN`, plus `PHUX_PLUGIN_ACTION_ID` and `PHUX_ACTION_CONTEXT`. On
  Unix `PHUX_SOCKET` is deliberately unusable, so a nested `phux` does not
  silently reach your server.
- **Event hooks** get a [config hook's environment](./hooks.md#matching)
  plus `PHUX_PLUGIN_EVENT_ID`. The server queues up to 64 events and runs up to
  8 hooks at once; a full queue drops the event and a full concurrency slot
  drops the run. Each hook has 30 seconds. Use a startup sidecar for
  long-lived processes: phux stops the hook's process group even when the
  command exits successfully. The CLI handles `worktree-created` separately,
  before it starts the session.
- **Panes** are ordinary panes with `PHUX_PLUGIN_PANE_ID`, `PHUX_SOCKET` and
  `PHUX_TERMINAL_ID`.
- **Startup sidecars**: see [below](#startup-sidecars).
- **Creators**: as a sidecar, and `PHUX_CREATOR_SERVER`.

A plugin's `exec` widget runs in the client with no added plugin variables,
from the client's working directory.

## What each client draws

| Declaration | Terminal UI | Desktop app |
| --- | --- | --- |
| `[[actions]]` | palette, keys | palette |
| `[[links]]` | no (the URL picker copies) | ⌘-click |
| `[[sidebar]]` | between Agents and Sessions | between the session list and its footer |
| `[[widgets]]` | its status-bar slot | `exec` and `text`, in the title bar |
| `[[panes]]` | palette, keys | no |
| `[ui]` | no | with `[labs] plugin-ui` ([In-app UI](#in-app-ui)) |

The Blood app has `[[actions]]` and `[[panes]]` in Find, with their keys. The
first time an action would type, copy, open a link or notify, the app asks
whether that plugin may; `desktop.toml` keeps the answer under `[plugins]`. An
action that fails shows its last lines and offers **Run Again**. Its `[[links]]`
work as above, and a right click on a link lists every plugin that matches, also
for a plain word such as `EGG-12`. Its session list shows `[[sidebar]]` sections
for the panes of every session and computer, and the words of `exec` and `text`
widgets. **Plugins** in Find turns a plugin on or off and changes what it may do.

The desktop app runs plugins on Linux and macOS. Its phone form draws actions
only, and the iOS app runs no plugin commands.

A `[[sidebar]]` section is a heading over `rows` reserved rows, one per pane of
the attached session whose `format` resolves every token (`none` when no pane
does, `+N more` past its rows), in tab then split order. A click shows that
pane. Rows drop control characters and stop at 256 characters. At most four
sections are laid, and only while the client's own list keeps eight rows; the
last declared yields first.

An `exec` widget runs on its `interval` (at least a second), stopping at the
interval or ten seconds, whichever is sooner. It shows stdout's first line,
read to at most 4 KiB; the rest is drained and stderr discarded. A non-zero
exit still shows what it printed; a start failure or timeout keeps the last
good line. The terminal UI draws its SGR colours; the app draws the words in
its own ink, escapes stripped, and leaves other widget kinds (clock, tab list,
prefix) to its own chrome. The app re-reads sections and widgets when
`config.toml` changes.

phux owns the `PHUX_` prefix. A plugin names its own settings another way
(`CONTINUUM_DIR`, `AGENT_TOOLS_STATE_DIR`): `phux` reports a `PHUX_*` variable
it does not know as a mistake, and the names it does set are in the
[environment reference](./reference/environment.md#the-phux_-prefix).

## Running actions

An action runs on the machine that invokes it: the TUI palette or key, the
app's palette, `phux config run`, or MCP.

```sh
phux config run example.pane-tools summarize \
  --target-json '{"host":"hub","resource_handle":"worker/@7"}' \
  --input-json '{"format":"short"}'
```

It prints the action's output and exits with its code. Bind one yourself with
`plugin-action` ([Key bindings](./keys.md#tables)); `input = { ... }` in the
binding passes JSON input.

### A word for `phux`

With `command = "omarchy"` at the top of the manifest, `phux omarchy setup` runs
the action `setup` of a plugin that is on. `phux --help` lists such words, and
`phux omarchy --help` lists the actions. Words typed behind the action follow its
`command`, one argument each, and no shell reads them.

The script takes the place of `phux`: the terminal, the output and the exit code
are its own, without the limits of `phux config run`. It also has the environment
it was typed in, so a `phux` in it reaches the same server and may do what
whoever typed it may, and no more. It starts in the package like every action;
`$OLDPWD` is the folder it was typed in.

A word has at most 32 lower-case letters, digits and `-`, a letter first. phux's
own words win, and when two plugins bring the same one, neither runs; `phux plugin
enable`, `link` and `install` say so. `phux plugin log` notes that an action
started, without the words behind it. phux 2.0.4 and older refuse a manifest with
`command` at its top, unless it also says `manifest = 2`.

`PHUX_ACTION_CONTEXT` is versioned JSON (at most 16 KiB) with `schema_version`,
`executor`, `source`, `target`, `input` and `observed`. The UI captures the
target before the job starts, so an action must not look up the client's later
focus. Missing or ambiguous target facts are absent, never guessed. An action
that needs the server must call a public operation from an authorized client.

## Portable action dialogue

An action with `protocol = "stdio-v1"` holds a dialogue with the invoking
client: it can read panes, ask the person to pick or type, and focus, open or
close panes. [Plugin action dialogue](./plugin-dialogue.md) defines the
manifest fields, wire format, scope and standalone examples.

## Link handlers

A `[[links]]` entry runs when you ⌘-click (Ctrl-click off macOS) a link it
takes in the app instead of the default open. The first handler whose
`schemes` or `patterns` match wins; a pattern is a glob over the whole link
where `*` matches anything. With no match, the click opens as before. A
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
describe the pane. Each fills inside one argv element and is also set as
`PHUX_LINK_URL`, `PHUX_LINK_PATH`, `PHUX_LINK_LINE`, `PHUX_LINK_PANE`,
`PHUX_LINK_HOST` and `PHUX_LINK_CWD`. A shell command (`sh -c` and the like)
may not use placeholders: it reads the variables, so output cannot inject
code. A link that starts with `-` matches no handler.

- `run_on = "client"` (the default) runs on the machine you clicked from,
  in the pane's directory when the pane is local, else the plugin's.
- `run_on = "pane-host"` opens a split beside the pane running the command
  in its directory, on the server that runs it. A federated satellite's
  pane refuses it; open a client on that machine.

The terminal UI's URL picker still only copies.

## In-app UI

A `[ui]` table declares scripts the desktop app runs in the app's window, in
a confined JavaScript engine: no files, network, processes or `eval`, only the
listed capabilities you allow. It is a lab: a build with the `plugin-ui`
feature runs them while `[labs] plugin-ui` is on.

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
nothing, so older-minor scripts run unchanged; a manifest asking for a newer
minor than the app's loads, with what that minor added absent (`phux plugin
validate` says so). A new major is refused. 0.2 added `storage` and panels; an
older phux refuses a manifest asking for `storage` because it does not know
the capability.

`phux plugin validate` checks that the entry is a regular `.js` file inside
the folder, the contract parses and has this phux's major, and every
capability is known. Only the older desktop app draws `[ui]`; every other client
ignores it. [examples/plugins/agent-board](../examples/plugins/agent-board/README.md)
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
- Started once the server accepts connections, including after `phux upgrade`.
  The environment is the server's minus pane identity, plus `PHUX_SOCKET`,
  `PHUX_PLUGIN_NAME`, `PHUX_PLUGIN_VERSION`, `PHUX_PLUGIN_STATE` (the
  sidecar's private state directory) and `PHUX_PLUGIN_STATE_ROOT` (the stable
  package state root). Stdin is `/dev/null`; output goes to a rotated log
  ([files](./reference/files.md)).
- A failure restarts it with backoff from 1 to 30 seconds; the sixth failure
  in ten minutes gives up until the next start or disable/enable. Exit 0 is a
  deliberate stop.
- On server exit, upgrade or disable, the process group gets `SIGTERM`, then
  `SIGKILL` after 5 seconds. Orphans from a killed server are reaped on the
  next start.

**A sidecar has owner-level access to `PHUX_SOCKET`**, and while connected
it keeps an idle server alive.

## Lua event scripts

A `[[lua.scripts]]` entry runs a Lua file the server keeps running as a
[startup sidecar](#startup-sidecars), as rexd runs a Rex `rex-plugin.toml`
script. [Lua: plugin event scripts](./lua.md#plugin-event-scripts) covers the
manifest, runtime limits and `[lua.capabilities]` grants.

## Listing a plugin

Give the repository the [GitHub topic `phux-plugin`](https://github.com/topics/phux-plugin)
and include a `phux-plugin.toml` that `phux plugin validate` accepts.

## On a 2.0 server

The same package runs there, with the same variables, state directory and log.
Only what its commands read of `phux` can differ:
[the list](./scripting.md#on-a-20-server).

## First-party plugins

[`plugins/`](../plugins/README.md) holds the optional first-party plugins;
the starter [distro](./distros.md) enables some of them.

[Built-in plugins](./builtin-plugins.md) ship inside phux and are switched
on and off by name under `[builtin-plugins]`: `agent-stats` (work per
agent), `agent-tools`, `browser` (web pages, on by default), `continuum`, `host-stats` (this host's load, memory,
swap, disk and agents over the last day, sampled by a startup sidecar),
`omarchy` ([an Omarchy desktop](./distros.md#omarchy); its command works while
it is off), `teleport` (move sessions, git state, and agent conversations
between hosts), and `usage` (vendor plan limits).

An `[[actions]]` entry that includes `"session-drop"` in its `contexts` runs
when you drag a session header onto another reachable computer in the desktop
app's sidebar. Its `PHUX_ACTION_CONTEXT` `input` carries `event`
(`"session-drop"`), `source_host`, `source_local`, `source_session`,
`source_session_key`, `target_host`, and `target_local`.

## Debugging

- `phux plugin validate` checks every configured manifest, including an `on`
  that names no hook event.
- `phux config keys` lists plugin keys as `plugin <id>`.
- `phux plugin log [--failed]` shows recent action, hook and sidecar runs with
  exit status and duration; `--startup [ID]` prints sidecar logs.

If an action is missing, check `phux plugin list` and reopen the palette after
reloading. If a hook never logs, check `phux plugin inspect ID` for the
server's reload status, then trigger the event again.
