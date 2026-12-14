# Agent tools

Agent launch templates, pane identity wrappers, and integration tools used by
the starter distro. To inspect the plugin without changing your own config,
run these commands from the repository root:

```sh
export XDG_CONFIG_HOME="$PWD/plugins/agent-tools/config"

cargo run -q -p phux --bin phux -- config plugins          # com.phux.demo.agent-tools 0.1.0 (enabled)
cargo run -q -p phux --bin phux -- config run com.phux.demo.agent-tools inspect
cargo run -q -p phux --bin phux -- config run com.phux.demo.agent-tools inspect --json
```

`just plugin-demo` runs the same discover/validate/run sequence. Every action
in `phux-plugin.toml` runs the same way: `list-integrations`,
`validate-integrations`, `status-integrations`, `link-integration`,
`unlink-integration`, `detect-agents`, `smoke-integrations`, and
`smoke-agent-wrap`. `--json` wraps an action's
stdout in the stable action result schema (argv, cwd, exit code, stderr,
duration).

## Agent bench

The `agent-bench` workspace profile composes inspection actions and shows
four roles. The demo scripts that operate on a live server are not actions.
Run `scripts/launch-bench.sh`, `scripts/list-bench.sh`, or
`scripts/drive-bench.sh` with `sh` and an explicit `PHUX_SOCKET`. They create
one session per role, list the role/session table, or send keys to one role.
Roles launch as plain shells, not real agent binaries. Customize with `AGENT_BENCH_ROLES`,
`AGENT_BENCH_PROFILE`, `AGENT_BENCH_STATE`, `AGENT_BENCH_ROLE`,
and `AGENT_BENCH_KEYS`.

## Persistent state and migration

Runtime invocations default to `PHUX_PLUGIN_STATE` outside the package:
integration links use its `integrations/` subdirectory; bench tables use the
state root. `AGENT_TOOLS_STATE_DIR`, `AGENT_BENCH_STATE_DIR`, and
`AGENT_BENCH_STATE` still override those defaults. A sidecar-specific state
path is used as supplied, never collapsed into a shared parent. Running the
scripts directly from managed revisions resolves that external root through
`phux plugin state-path MANIFEST --default-for-script` (`PHUX_BIN` selects the CLI).
Rust determines ownership through canonical paths, including symlinked stores;
unmanaged checkouts still default to `<plugin>/state`. Implicit defaults require
the resolver; failure never falls back into code. Explicit overrides bypass resolution.

Managed updates and bundled refreshes copy known legacy `state/` without
overwriting, preserve originals and retain the complete previous tree.
Identical files make interrupted migration restartable; initial conflicts stop
the update and report the exact paths for comparison. Successful migrations
record durable source-content receipts under `.phux-legacy-migrations/` in the
external state root, so later updates do not replay stale originals over evolved
state. Unknown package-local files remain at their original absolute paths.

## Integration templates

`integrations/*.toml` are sample manifests for terminal-native agents
(`codex`, `claude-code`, `gemini-cli`, `grok`, `pi`, `omp`, `opencode`,
`generic-shell-agent`). Each declares an id, display name, version, status,
capabilities, launch command, link-state policy, opt-in detection command,
optional `required_executables` (a template is listed only when all are on
`PATH`), and session identity policy.

A template's `[agent_identity] kind` also claims the provider an agent started
in an ordinary shell reports through its `AgentSession` (`claude` from the
Claude Code hooks, `pi`, `omp`, `opencode` from their phux extensions). With
this plugin enabled, `phux archive export` archives that session's native id
and `phux archive import` resumes it through the template's `resume_args`.
A template with `fork_args` (Claude Code, Codex, pi) also lets
`phux agent fork PANE` start a copy of the conversation beside it. When the
template also has `fresh_args` (Claude Code, pi), the fork gets a new id
through them and resumes into its own conversation after a restart, so a
template should declare both only if the agent accepts them together.

- `link-integration` / `unlink-integration` write under
  `$PHUX_PLUGIN_STATE/integrations`; they never install or run the agent. They default to
  Codex and Claude Code. For the scripts' environment overrides, run them
  directly rather than through the action runner.
- `status-integrations` reports `missing`, `current`, or `outdated` against the
  checked-in template version.
- Selecting `detect-agents` explicitly opts in to checking `PATH` for
  configured CLI executables. Direct script use still requires
  `AGENT_TOOLS_DETECT=1` and accepts `AGENT_TOOLS_PATH` for tests.
- `list-integrations` and `validate-integrations` read the launch templates.
- `smoke-integrations` exercises validate, list, link, status, fake-CLI
  detection, and unlink in a temporary state directory.

## Automatic agent identity

`scripts/phux-agent-wrap.sh` wraps an agent command so its pane carries a
`phux.agent/v1` record (ADR-0040) from launch until exit. The sidebar and
`phux agent list` prefer that record over the OSC-title heuristic, which
remains as a fallback for unwrapped agents. Each template's `[launch]` runs its
agent through the wrapper:

```toml
[launch]
command = ["sh", "${PHUX_PLUGIN_ROOT}/scripts/phux-agent-wrap.sh", "--name", "claude", "--kind", "claude", "--", "claude"]
working_directory = "workspace"
```

`phux launch <integration>` resolves that command from an enabled plugin, expands `${PHUX_PLUGIN_ROOT}`,
and spawns a pane. The server injects `PHUX_TERMINAL_ID` into every pane it
spawns, so the wrapper self-targets with no configuration:

```sh
phux launch --list
phux launch claude-code
phux launch codex -- --model o3   # extra args pass through
phux launch codex --print         # print the argv without spawning
```

To start a wrapped agent in an existing pane, run the wrapper directly (or
alias it), passing `--target` / `AGENT_WRAP_TARGET` when `PHUX_TERMINAL_ID` is
not set. For plain `claude` outside phux, `phux agent install-claude` installs
the product shim with lifecycle hooks instead.

The wrapper resolves its pane once and never falls back to the focused pane,
because the exit-time clear would race focus and could delete a sibling
agent's record; with no target it writes nothing but still launches the agent.
Record writes are best-effort and argv-only (no `eval`). `PHUX_AGENT_PHUX_BIN`
points at a non-`PATH` `phux`. `smoke-agent-wrap` checks targeting, event
payloads, failure and command-not-found records, and signal forwarding against
a stub `phux`, with no server.

### Lifecycle state

Interactive agents declare only identity and leave lifecycle to provider
screen/title rules. Grok's wrapper passes `--stream-single-turn` only for
one-turn modes (`-p` / `--single`, `--prompt-file`, `--prompt-json`), whose
blank viewport would otherwise hide progress: it opens an AgentSession and
emits `session_start` and `prompt` (a character count), then `stop` on exit 0
(with a one-second `done` grace) and `session_end` with a reason on every
outcome, closing the exact child it opened. Interactive `grok` never opens the
stream, which would pin it `working` for the whole session.
