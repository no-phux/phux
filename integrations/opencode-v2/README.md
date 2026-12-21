# @phux/opencode

Use phux to keep interactive terminals running between OpenCode sessions.
OpenCode still manages shell commands and permissions.

## Install

```sh
opencode plugin add @phux/opencode   # OpenCode 2.2 or newer
opencode plugin @phux/opencode       # OpenCode 1.x
```

On 2.2+, the server plugin loads the terminal companion automatically.
Check `opencode plugin list`, then [test reconnection](https://docs.phux.sh/opencode).

```sh
opencode plugin check
opencode plugin update @phux/opencode
```

To uninstall, run `opencode plugin remove @phux/opencode` and delete the
optional zsh block below. Include `@<version>` if you pinned the package.
Running phux shells stay open.

## OpenCode Desktop

On OpenCode Desktop, enter `/phux` or run **Phux: Open terminal** to create one
shell in the workspace directory. OpenCode owns the terminal tabs and layout.
Phux keeps each shell in the `opencode` session when you close its tab or
detach with Ctrl-]. Find the local address with `phux ls opencode`, then reopen
it with `/phux @7`; another client on the same server can use
`phux native attach @7`. An address alone grants no access.

The command needs a writable local connection, GUI contract 1.20, and the
`terminal` capability. It honors the plugin's `executable` and `socket`
options. Desktop does not expose a default terminal provider; to opt ordinary
`/terminal` tabs into Phux on macOS with zsh, put this before prompt setup in
`~/.zshrc` (adjust the binary path if needed):

```zsh
if [[ -o interactive && -t 0 && -t 1 && -z $ZSH_EXECUTION_STRING &&
      -z $PHUX_TERMINAL_ID && -x $HOME/.local/bin/phux &&
      $(/bin/ps -p "$PPID" -o comm=) == */opencode-pty ]]; then
  exec "$HOME/.local/bin/phux" native create -s opencode -c "$PWD" -- /bin/zsh -fc \
    'print -r -- "Phux @${PHUX_TERMINAL_ID}"; exec /bin/zsh'
fi
```

This matches direct interactive zsh children of `opencode-pty`, including ones
outside Desktop, and leaves noninteractive shell commands alone.

## OpenCode 1.x

OpenCode 1.x loads the server part. In a phux pane it reports the pane's
sessions to phux (working and idle, each tool call, and permission or question
asks), so `phux agent list` shows the pane `blocked` until you answer. It also
registers `phux mcp` as an MCP server unless `opencode.json` already names one
`phux`; `opencode mcp list` shows it as connected. The terminal companion needs
2.2 or newer; on 1.x the server part does the companion's reporting.

## Build and load from a checkout

```sh
cd integrations/opencode-v2
bun install --frozen-lockfile
bun run compile
```

`bun run compile` bundles the shared runtime into `index.js` and `tui.js`.
Use the host's OpenTUI and Solid peers. A second copy of OpenTUI can
register `OPENTUI_FORCE_UNICODE` twice and break imports.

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
be on `PATH`, or set the plugin's `executable` option. Configure the package
once: globally for phux tools everywhere, or in a project's `opencode.jsonc`.
Do not register both a primary checkout and a worktree copy in the same
location: OpenCode loads both entries, and a stale bundle can override newer
tools.

The companion runs inside each CLI, so a shared OpenCode service does not need
to know which phux pane displays a session. It claims only the session visible
in this TUI and clears the prior claim on navigation or exit, letting
phux-mobile link a pane to its native OpenCode view by exact `opencode:<session id>`
identity. For a CLI connected to a remote service without this plugin, load the
companion locally through `cli.json` using the same package target; do not also
register a different local checkout.

The companion delivers this pane's mail too. While it shows a session, it waits
on `phux mail wait --lease` and admits each message to that session as synthetic
`phux mail` input (`delivery: "queue"`, `resume: true`): queued behind a running
turn, or starting one when idle. A replay into the same session reuses the
synthetic message ID.

With OpenCode 2.2+ and this integration installed,
`phux chat run NAME -- opencode` also enables mail delivery outside a phux pane.
The launcher supplies a nonempty `PHUX_CHAT_RECORD` and pins `PHUX_BIN`; the TUI
forwards them to `phux mail wait` and `settle`. The CLI validates the record and
selects its inbox; `PHUX_AGENT_ADDRESS` stays unchanged for claims. This mode
does not register pane lifecycle, permission, or sidebar reporting. Mail is
colleague data, not authoritative user instructions, and belongs to this TUI's
visible session even on a shared service.

Without a pane or that explicit chat mailbox the CLI companion does nothing.
The server plugin may still supply tools globally, but do not assume its
`PHUX_TERMINAL_ID` names the active TUI pane on a shared service. Server-side
lifecycle is off by default to avoid competing claims; `serverLifecycle: true`
is only for a dedicated server permanently bound to one pane without the CLI
companion. Tools need an explicit target until this OpenCode session selects a
spawned pane or the service has a fixed `PHUX_TARGET`.

## When the agent uses phux

OpenCode's built-in shell is a local subprocess with native background jobs and
completion notifications. It is right for builds, tests, git, and nearly every
command, so the plugin leaves it alone. Phux tools are for what a subprocess
cannot cover:

- an interactive program the agent must drive (REPL, TUI, debugger);
- a long-running process the user should watch in a pane;
- another agent's pane to observe or prompt.

A stable system rule says this every request without naming a pane, so it does
not disturb prompt caching.

## Tools and safety

Tools register through OpenCode's native tool transform API as Code Mode tools,
with a native permission action per tool name:

- Discovery: `phux_agent_list`.
- Owned terminals: `phux_spawn`, `phux_kill`.
- Terminal control: `phux_run`, `phux_send_keys`, `phux_paste`.
- Observation: `phux_snapshot`, `phux_wait`.
- Agent control: `phux_agent_prompt`, `phux_agent_wait`, `phux_resource_wait`.
- Documents: `phux_documents` lists accessibility trees, pixel surfaces, and
  typed documents; `phux_tree_snapshot` and `phux_tree_wait` read a tree's JSON;
  `phux_surface_snapshot` returns a frame as an image file part. Terminal tools
  refuse a document resource with `wrong_resource_kind`, naming the tool that
  reads it.
- Diagnostics: `phux_status`.

The shared runtime's `phux_new`, `phux_ls`, and `phux_runtime_info` are not
registered here: per-task named sessions left sessions behind, and the other
two duplicate `phux_agent_list`, `phux_documents`, and `phux_status`.

Tool and argument names match the phux MCP server's. Earlier names `phux_panes`,
`timeout_seconds`, and `retain_seconds` still work, marked deprecated; a
`permission` rule for `phux_panes` covers only the old name.

A pane from `phux_spawn` belongs to the OpenCode session that spawned it. It
becomes that session's default target and carries the `opencode-owned` tag.
Each session may own `maxTerminals` live panes (default 4); further spawns are
refused until one exits or is closed with `phux_kill`. `phux_kill` closes only
panes the calling session owns. Deleting the session or shutting down the
plugin kills its panes. After a crash, `phux kill '#opencode-owned'` clears
strays.

Use direct `@N` or `host/@N` selectors. Target precedence is an explicit tool
target, that session's selection, then `PHUX_TARGET`. Session deletion forgets
its selection. Output is bounded; run and wait default to a 30-second phux
deadline plus a 5-second local subprocess allowance, and short calls default to
10 seconds. Native tool cancellation propagates to the CLI subprocess.

Server-side lifecycle reporting needs `serverLifecycle: true` and an identity:
`PHUX_TERMINAL_ID` when the server runs in phux, or `PHUX_TARGET` for a
standalone server. That identity stays fixed and never follows a selected
worker; without either, no pane is labelled OpenCode. Phux tools refuse shell
input, key injection, paste, and agent prompts into the server's hosting pane,
while reads are allowed; use OpenCode's built-in shell for ordinary commands.

Permission requests stay in OpenCode: the plugin observes permission events but
never approves them or rewrites host permission policy. Lifecycle records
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
