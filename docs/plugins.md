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
- `[[events]]` hooks: server start in this source revision. Do not restart a
  production server just to qualify an example; use a disposable dev server.
- `[[startup]]` sidecars: `phux plugin enable`, `disable`, and
  `phux config reload` reconcile them in the running server.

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

### What each process gets

All run from the package with `PHUX_PLUGIN_ID`, `PHUX_PLUGIN_ROOT`, and
persistent `PHUX_PLUGIN_STATE` outside replaceable code.

- **Actions** get a scrubbed environment: only `PATH`, `HOME`, `LANG`,
  `LC_ALL`, `TMPDIR`, `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_STATE_HOME`,
  and `PHUX_BIN`, plus `PHUX_PLUGIN_ACTION_ID` and `PHUX_ACTION_CONTEXT`. On
  Unix `PHUX_SOCKET` is deliberately unusable, so a nested `phux` does not
  silently reach your server.
- **Event hooks** get a [config hook's environment](./hooks.md#matching)
  plus `PHUX_PLUGIN_EVENT_ID`.
- **Panes** are ordinary panes with `PHUX_PLUGIN_PANE_ID`, `PHUX_SOCKET`,
  and `PHUX_TERMINAL_ID`.
- **Startup sidecars**: see [below](#startup-sidecars).

A plugin's `exec` widget runs in the client with no plugin variables, from
the client's working directory.

## What each client draws

| Declaration | Terminal UI | Phux Rune |
| --- | --- | --- |
| `[[actions]]` | palette, keys | palette |
| `[[links]]` | no (the URL picker copies) | ⌘-click |
| `[[sidebar]]` | between Agents and Sessions | between the session list and its footer |
| `[[widgets]]` | its status-bar slot | `exec` and `text`, in the title bar |
| `[[panes]]` | palette, keys | no |
| `[ui]` | no | with `[labs] plugin-ui` ([In-app UI](#in-app-ui)) |

Rune runs plugins on Linux and macOS. Its phone form draws actions only,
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
Rune draws the words in its own ink, escapes stripped, and leaves the other
widget kinds (a clock, the tab list, the prefix) to its own chrome. Rune
reads sections and widgets again when `config.toml` changes.

phux owns the `PHUX_` prefix. A plugin names its own settings another way
(`CONTINUUM_DIR`, `AGENT_TOOLS_STATE_DIR`): `phux` reports a `PHUX_*`
variable it does not know as a mistake, and the names it does set are in the
[environment reference](./reference/environment.md#the-phux_-prefix).

## Running actions

An action runs on the machine that invokes it: the TUI palette or a key,
Rune's palette, `phux config run`, or MCP.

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

`stdio-v1` provides shared session/catalog interfaces and standalone examples.
**Client availability is separate:** hello advertises actual adapter support.
A valid manifest, install, or simulated test does not prove an effect works in an
installed client. Qualify the exact CLI/TUI/Rune binaries; the legacy presentation
table above is not a stdio capability declaration.

An action opts in explicitly; omission keeps legacy captured stdout/stderr:

```toml
[[actions]]
id = "context"
title = "Session agent context"
contexts = ["pane"]
command = ["python3", "sidecar.py"]
protocol = "stdio-v1"
capabilities = ["panes.read", "client.pick", "client.input", "panes.focus", "panes.open", "panes.close"]
shortcut = "ctrl+alt+a"
```

`shortcut` is a modifier chord, distinct from TUI prefix `keys`. Unknown protocol
or capability names fail validation. User bindings take precedence. Explicit
plugin-qualified bindings avoid ambiguous action names:

```toml
[keybindings.global]
"F7" = { action = "plugin-action", plugin = "com.phux.example.agent-sidecar", id = "context" }
```

Supporting clients expose the same action in their palette and effective keys.
Do not invent a frontend-specific manifest, fallback socket, or arbitrary RPC
method when an effect is unsupported.

### Wire and scope

The host sends one JSON-line hello with `protocol = "stdio-v1"`, captured
`context`, supported `capabilities`, persistent `state_path` and ephemeral
`invocation_path`. These match `PHUX_PLUGIN_STATE` and `PHUX_PLUGIN_INVOCATION`;
the latter is unique to this invocation, pinned through owned-pane retirement.
The child emits one request at a time; IDs start at 1 and increase by exactly 1:

```json
{"type":"request","id":1,"effect":{"effect":"read_panes"}}
```

A correlated host reply has `type = "reply"`, `id`, and `result`. Successful
values are tagged with `kind`; other outcomes are explicit:

```json
{"type":"reply","id":1,"result":{"status":"unsupported","reason":"no captured client session"}}
```

Finish with `{"type":"complete","message":"Context closed"}` and exit zero.
Stdout is protocol; stderr is diagnostics, never control. Normative result shapes:
[`wire.rs`](../crates/phux-plugin/src/wire.rs); owned Rust channel API:
[`session.rs`](../crates/phux-plugin/src/session.rs). No Python SDK required.
Limits: 64 KiB frames, 256 rows/facts, 128 requests, 120-second deadline; adapters
may impose less. Malformed/oversized/duplicate frames and child death fail closed.
Path queries are at most 1024 UTF-8 bytes; results contain at most 128 unique paths,
1024 bytes each and 8192 bytes total. Screen text is at most 8192 bytes.
Both reads return explicit `truncated`; bounded results are not complete listings.

A child can atomically publish sanitized presentation data (at most 65536 bytes
per file) into its private invocation directory. Only its own admitted declared
pane receives that same courier path. Persistent preferences stay in plugin state;
never use a shared latest-session snapshot. Path/data conveys no authority. A
viewer must not recreate a retired directory. A remote primary unable to execute
the local installed package must refuse pane presentation, not assume shared paths.

| Capability | Typed effect | Scope |
| --- | --- | --- |
| `client.pick` | `pick` | Searchable bounded rows, returns stable item ID or cancellation. |
| `client.input` | `input` | Text input on the invoking client, or cancellation. |
| `panes.read` | `read_panes`, `read_screen` | Captured session facts or bounded text of the original pane, never later focus. |
| `paths.read` | `list_paths` | Search query on the captured pane's host/cwd/route; no replacement target or cwd. |
| `panes.focus` | `focus_pane` | Exact visible pane, this client's focus only. |
| `panes.resize` | `resize_pane` | Captured client's arrangement, ordinary layout resize. |
| `panes.open` | `open_pane` | This plugin's manifest-declared pane; returns an invocation-owned opaque handle. |
| `panes.close` | `close_pane` | Only that invocation's owned handle, not an arbitrary resource. |
| `panes.paste` | `paste` | Original captured execution through ordinary untrusted-input admission. |
| `client.notify` | `notify` | Bounded notice in the invoking client. |

A supplied `--target-json` is data, not observed authority. Headless CLI/MCP cannot
borrow another user's attached client. An interactive CLI may render its own
pick/input only when its adapter implements them; it cannot focus another client.
A connection epoch, route, target execution, layout and catalog generation are
revalidated immediately before effects. Disable, disconnect, replacement and
shutdown must retire outstanding replies and owned UI. Missing identity refuses;
there is no fallback to later focus. Ordinary manifests/processes are still
trusted programs, not a sandbox.

`cancelled`, `unsupported`, `refused`, `stale`, `unknown_delivery` and
`protocol_failure` are not success. Never fabricate a receipt or retry unknown
paste delivery: it may already have arrived.

### Standalone examples and qualification

- [External picker](../examples/plugins/external-picker/README.md): captured-host
  `list_paths` query/refine, containing project directories, captured-screen links,
  searchable selection, shell-quoted original-target paste and durable counters.
  Truncation is shown; warming/refusal stops visibly without retry. No local stat,
  remote-cwd enumeration, or title-only fallback.
- [Agent sidecar](../examples/plugins/agent-sidecar/README.md): scoped session
  facts, searchable local focus, persistent filter/counts and an owned contextual
  overlay. Refresh publishes bounded sanitized facts into that invocation's courier,
  never another caller's snapshot. The supervised worker records heartbeat/start/
  stop state without opening its inherited owner socket.

Both install as ordinary directories copied anywhere outside the source tree:

```sh
phux plugin validate /absolute/path/agent-sidecar
phux plugin install /absolute/path/agent-sidecar
phux config reload
# In a supporting client: palette → Session agent context; or Ctrl+Alt+A.
phux plugin update com.phux.example.agent-sidecar
phux config reload
phux plugin log --failed
phux plugin log --startup worker
phux plugin disable com.phux.example.agent-sidecar
```

`PHUX_PLUGIN_STATE` belongs to the plugin identity, not a replaceable code revision.
Keep preferences there; do not write settings beside the manifest. Existing
startup subdirectories may differ from action/pane state; use the provided path,
not inferred parents. Linked packages are explicitly mutable development sources.
`plugin restore --json`, in extension-platform builds, restores locked content;
it is not `update`/latest. Check your CLI's `plugin --help` for availability.
Configured `enabled`, installed files and exit zero are not observed activation
health. Inspect supported health reports, `plugin log`, startup logs and `doctor`
as separate observations; unreachable observers are unknown, not healthy.

```sh
just extension-examples
just extension-examples --mode basic --phux /abs/dev/phux --output /tmp/ext-basic-new
just extension-examples --mode all --phux /abs/dev/phux --rune /abs/dev/phux-rune --output /tmp/ext-full-new
```

Default: copied-package simulated-host tests. Basic: real CLI install/list/toggle.
Full: private profiles/sockets, real TUI PTYs and Rune
`--realtime --script --tree --snap`; typed reads/effects, contextual panel text,
input destinations and multiline refusal/cancel while another client watches.
Missing adapters fail. Rendered Rune evidence does not prove a native window or bridge.
The driver never replaces an installed phux, uses a live server, or kills by port/name.

## Link handlers

A `[[links]]` entry runs when you ⌘-click (Ctrl-click off macOS) a link it
takes in Rune, instead of the default open. The first handler whose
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

A `[ui]` table declares scripts Phux Rune's desktop app runs inside the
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
| `storage` | a small store of its own (up to 64 KiB) in Phux Rune's preferences |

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

A `[[lua.scripts]]` entry is a [Lua](./lua.md) event script, as a Rex
`rex-plugin.toml` declares one for rexd: `rex.on` handlers the server keeps
running.

```toml
[[lua.scripts]]
name = "notify"
path = "lua/notify.lua"

[lua.capabilities]
exec = ["notify-send"]
```

```lua
rex.on("terminal.bell", function(ctx)
  rex.exec{ "notify-send", "bell in " .. ctx.block_id }
end)
print("listening")
```

- Each script is a [startup sidecar](#startup-sidecars) named by `name`:
  the same limits, environment, log, restarts, and `phux plugin inspect`
  row. `phux plugin log --startup notify` prints its log.
- The server runs it with its own `phux`, as `phux lua do SCRIPT --all`
  would: it hears every session, including later ones, from the plugin's
  folder. `print` lines are stamped with the time and written at once.
- A handler error is logged and the script keeps going. So is a handler
  that runs past 50 million Lua instructions; the script's Lua may hold at
  most 64 MiB. An error at the top
  of the file, or the process dying, is a failure and restarts it. A script
  with no handlers, or one that calls `rex.stop(0)`, stops.
- It reaches only what `[lua.capabilities]` grants: `exec`, `read`, and
  `write` take a list or `true`, and `network` takes `true` or `false`.
  The default is nothing, except reading the plugin's own folder. What is
  refused fails with `capability denied: ...`.

## Listing a plugin

Give the repository the [GitHub topic `phux-plugin`](https://github.com/topics/phux-plugin)
and include a `phux-plugin.toml` that `phux plugin validate` accepts.

## First-party plugins

[`plugins/`](../plugins/README.md) holds the optional first-party plugins;
the starter [distro](./distros.md) enables some of them. For a minimal
plugin to copy, see the [theme example](../examples/plugins/theme-pack/README.md).

## Debugging

- `phux plugin validate` checks every configured manifest, including an
  `on` that names no hook event.
- `phux config keys` lists plugin keys as `plugin <id>`.
- `phux plugin log [--failed]` shows recent action, hook, and sidecar runs
  with exit status and duration; `--startup [ID]` prints sidecar logs.

A missing action means the plugin is disabled or you haven't reloaded. A
hook that never logs means the server hasn't restarted since you enabled it.
