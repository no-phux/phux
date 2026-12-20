# @phux/opencode

OpenCode plugin, tested against the public `@opencode/plugin@2.2.6` contract
and OpenCode 1.19. OpenCode keeps its own shell, sessions, and permissions;
phux supplies terminals only where a terminal is the point.

## Install

```sh
opencode plugin add @phux/opencode   # OpenCode 2.2 or newer
opencode plugin @phux/opencode       # OpenCode 1.x
```

`npm i -g @opencode/cli` installs OpenCode 2.x; the `opencode.ai/install`
script installs 1.x. 0.3.0 and earlier are the retired OpenCode V1 adapter.

The CLI automatically loads the terminal companion from the server plugin.
Leave the version off so updates reach
it: OpenCode never updates plugins on its own, so run `opencode plugin check`
and `opencode plugin update` (or the TUI's Plugins dialog) to move to the
newest release.

Allow a few seconds for OpenCode to reload, then use `opencode plugin list`
to verify installation or removal. To update only phux,
run `opencode plugin update @phux/opencode`. To remove it, run
`opencode plugin remove @phux/opencode` and remove the optional zsh
block below if you installed it. For a pinned package, pass its full
configured name, for example `opencode plugin remove @phux/opencode@0.15.4`.
Running phux shells survive removal.
See the [OpenCode guide](https://docs.phux.sh/opencode) for a reconnect test.

## OpenCode Desktop

On Desktop 2.6.3, enter `/phux` or run **Phux: Open terminal** to create
one shell in the workspace directory. OpenCode owns the terminal tabs and
layout. Phux keeps each shell in the `opencode` session when you close its
tab or detach with Ctrl-]. Use `phux ls opencode` to find the local address,
then `/phux @7` to open that terminal again. Another client on the same
server can use `phux native attach @7`. An address alone grants no access.

The command needs a writable local connection, GUI contract 1.20 and
the `terminal` capability. It honors the plugin's `executable` and `socket` options.
Desktop doesn't expose a default terminal provider. To opt ordinary
`/terminal` tabs into Phux on macOS with zsh, put this before prompt setup
in `~/.zshrc` (adjust the binary path if needed):

```zsh
if [[ -o interactive && -t 0 && -t 1 && -z $ZSH_EXECUTION_STRING &&
      -z $PHUX_TERMINAL_ID && -x $HOME/.local/bin/phux &&
      $(/bin/ps -p "$PPID" -o comm=) == */opencode-pty ]]; then
  exec "$HOME/.local/bin/phux" native create -s opencode -c "$PWD" -- /bin/zsh -fc \
    'print -r -- "Phux @${PHUX_TERMINAL_ID}"; exec /bin/zsh'
fi
```

This matches direct interactive zsh children of `opencode-pty`, including
ones outside Desktop. It leaves noninteractive shell commands alone.

## OpenCode 1.x

1.x loads the plugin's server part (`@phux/opencode` 0.10.0 or newer; older
releases installed into 1.x but never loaded). In a phux pane it reports the
pane's sessions to phux: working and idle, each tool call, and every
permission or question OpenCode asks, so `phux agent list` shows the pane
`blocked` with the question until you answer it. It also registers `phux mcp`
as an MCP server for the phux tools, unless your `opencode.json` already
names one `phux`; `opencode mcp list` shows it as connected. The terminal
companion needs 2.2 or newer; on 1.x the server part does the companion's
reporting.

## Build and load from a checkout

From a phux checkout:

```sh
cd integrations/opencode-v2
bun install --frozen-lockfile
bun run compile
```

OpenCode loads bundled `index.js` for server tools and `tui.js` for the
terminal companion, not TypeScript sources. The bundles include phux's shared
runtime; the TUI entrypoint is universal-compiled against OpenTUI 0.8.1 and
Solid 1.9.17.
Install the declared peers before loading a checkout; merely having `tui.js`
on disk does not mean its runtime dependencies are available. OpenCode supplies
the TUI's shared OpenTUI and Solid runtime. Keep the declared peers compatible
with the host: a private older OpenTUI can fail during import with a duplicate
`OPENTUI_FORCE_UNICODE` registration. The package test loads the host runtime
before the installed TUI to cover this failure mode.
The bundles are build output, not checked in: the npm package ships them, and
a checkout has none until `bun run compile` runs.
Configure OpenCode V2 with an absolute package directory:

```jsonc
{
  "$schema": "https://opencode.ai/config.json",
  "plugins": [
    {
      "package": "/absolute/path/to/phux/integrations/opencode-v2",
      "options": { "socket": "/absolute/path/to/phux.sock" }
    }
  ]
}
```

Omit `socket` to use the phux CLI's environment/default selection. `phux` must
be available on PATH, or set the plugin's `executable` option to its path.
Configure the package once: globally if you want phux tools in every project,
or in a project's `opencode.jsonc` if you only want them there. Do not register
both the primary checkout and a worktree copy in the same location: OpenCode
loads both plugin entries, and a stale bundle can override the newer tools.

The companion runs inside each CLI, so the shared OpenCode service does not
need to know which phux pane is displaying a session. It claims only the
session visible in this TUI and clears the prior
claim on navigation or exit. This is what lets phux-mobile link a pane to its
native OpenCode view by exact `opencode:<session id>` identity:

For a CLI connected to a remote service without this plugin, load the companion
locally through `cli.json` using the same package target. Do not also register a
different local checkout when the connected service already supplies it.

The companion also delivers this pane's mail. While it shows a session, it
waits on `phux mail wait --lease` and admits each message to that session as a
synthetic `phux mail` message (`delivery: "queue"`, `resume: true`): queued
behind a running turn, or starting one when the session is idle. A replay
into the same session reuses the synthetic message's ID.

With OpenCode 2.2+ and this integration installed,
`phux chat run NAME -- opencode` also enables mail delivery outside a phux pane.
The launcher supplies a nonempty `PHUX_CHAT_RECORD` and the pinned `PHUX_BIN`.
The TUI forwards them to `phux mail wait` and `settle`. The CLI validates the
record and selects its inbox. `PHUX_AGENT_ADDRESS` stays unchanged for claims.
This mode does not register pane lifecycle, permission, or sidebar reporting.
Mail remains colleague data, not authoritative user instructions. Delivery
belongs to this TUI's visible session even when the service is shared.

Without a pane or that explicit chat mailbox the CLI companion does nothing.
The server plugin may
still supply tools globally, but **do not assume its `PHUX_TERMINAL_ID` names
the active TUI pane** when the service is shared. Server-side lifecycle is off
by default to avoid competing claims; `serverLifecycle: true` is only for a
dedicated server permanently bound to one pane without the CLI companion.
Tools need an explicit target until this OpenCode session selects a spawned pane
or the service has a fixed `PHUX_TARGET`.

Releases publish to npm as `@phux/opencode` with provenance (tags
`opencode-plugin-vX.Y.Z`).

## When the agent uses phux

OpenCode's built-in shell is a local subprocess with native background jobs and
completion notifications. It is the right tool for builds, tests, git, and
nearly every command, so the plugin leaves it alone. The phux tools are for the
cases a subprocess cannot cover:

- an interactive program the agent must drive (REPL, TUI, debugger);
- a long-running process the user should be able to watch in a pane;
- another agent's pane to observe or prompt.

A stable system rule says this every request. It never names a pane, so it does
not disturb prompt caching.

## Tools and safety

Tools register through OpenCode's native tool transform API as Code Mode tools,
with a native permission action for each tool name:

- Discovery: `phux_agent_list`.
- Owned terminals: `phux_spawn`, `phux_kill`.
- Terminal control: `phux_run`, `phux_send_keys`, `phux_paste`.
- Observation: `phux_snapshot`, `phux_wait`.
- Agent control: `phux_agent_prompt`, `phux_agent_wait`, `phux_resource_wait`.
- Documents: `phux_documents` lists accessibility trees, pixel surfaces, and
  typed documents; `phux_tree_snapshot` and `phux_tree_wait` read a tree's
  JSON; `phux_surface_snapshot` returns a surface's frame as an image file part.
  The terminal tools act on a terminal only: pointed at a document resource,
  `phux_snapshot`, `phux_wait`, `phux_send_keys`, and `phux_paste` fail with
  `wrong_resource_kind`, naming the tool that reads it.
- Diagnostics: `phux_status`.

The shared runtime's `phux_new`, `phux_ls`, and `phux_runtime_info` are not
registered here. Creating a named session per task left sessions behind, and the
other two duplicate `phux_agent_list`, `phux_documents`, and `phux_status`.

Tool and argument names match the phux MCP server's. The earlier names
`phux_panes`, `timeout_seconds` and `retain_seconds` still work, marked
deprecated, and are removed in 0.17.0; a `permission` rule for `phux_panes`
covers only the old name.

A pane from `phux_spawn` belongs to the OpenCode session that spawned it. It
becomes that session's default target and carries the `opencode-owned` tag. Each
session may own `maxTerminals` live panes (default 4); further spawns are refused
until one exits or is closed with `phux_kill`. `phux_kill` closes only panes the
calling session owns. Deleting the session, or shutting down the plugin, kills
its panes. After a crash, `phux kill '#opencode-owned'` clears strays.

Use direct `@N` or `host/@N` selectors. Target precedence is an explicit tool target,
that session's selection, then `PHUX_TARGET`. Session deletion forgets its
selection. Output is bounded; run and wait operations default to a 30-second
phux deadline plus a 5-second local subprocess allowance. Short calls default
to 10 seconds. Native tool cancellation propagates to the CLI subprocess.

When the server itself is launched in phux, `PHUX_TERMINAL_ID` identifies its pane. Phux tools
refuse shell input, key injection, paste, and agent prompts into that pane;
reads are allowed. Use OpenCode's built-in shell for ordinary commands. Lifecycle metadata stays on
the hosting pane and never follows a selected worker. For a standalone launch,
an explicit `PHUX_TARGET` is the fixed lifecycle identity and initial tool
target; without either identity, no pane is labelled OpenCode.

Permission requests remain in OpenCode. The plugin observes permission events
but never approves them or rewrites host permission policy. Lifecycle records
contain identity and event metadata, not prompt bodies or a forced agent state.
Only one OpenCode session at a time owns the hosting pane's lifecycle stream.
The CLI companion keeps that owner in sync with the visible tab even when the
service is shared or multiple terminal clients show different sessions.

Fleet context is off by default; `phux_agent_list` answers on demand. Set
`PHUX_CONTEXT_AWARENESS=1` or `contextAwareness: true` to keep a bounded fleet
inventory in the session's `phux-fleet` instruction entry. It costs one
`phux agent list` per prompt. OpenCode keeps the first value in the session's
system prompt and appends each change as a durable system message, so the
cached prefix and earlier conversation stay intact; an unchanged fleet adds
nothing. Options also include `maxTerminals`, `lifecycleTimeoutMs`, and
`contextTimeoutMs`.

The plugin does not hook OpenCode's shell, replace the terminal widget or PTY
API, or tunnel the OpenCode server. Use `phux attach` for a remote view.
Satellite targets work through the phux CLI and its configured local hub socket.

## Verification

```sh
bun run gates
```

The package gate typechecks, builds, then tests. Its packed-artifact regression
loads the tarball outside the checkout and checks registration against the
public SDK. Source tests cover cross-session selection/deletion, terminal
ownership and release, lifecycle identity, parent write protection, and
cancellation.

The checkout's paired Seroval overrides keep its dependency audit clean. npm
does not apply a dependency's overrides in a consuming project: a fresh tarball
install still reports Seroval advisories through the host-pinned Solid 1.9.12.
Fixing that consumer graph requires a compatible host update, not independently
upgrading the plugin's Solid, OpenTUI, or SDK internals.
