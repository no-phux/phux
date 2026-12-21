# phux for Muse

A CLI operating guide and shell helpers for headless agents. This is not a Muse
plugin or lifecycle adapter; it needs only shell execution, `phux`, and `jq`. It
does not install software or change agent configuration.

## Use from a source checkout

From `integrations/muse`, read `SKILL.md` and source the harness-neutral library
at `../../.agents/lib/phux-agent.sh`:

```sh
. ../../.agents/lib/phux-agent.sh
pane=$(phux_spawn muse-build)   # creates an ephemeral session, prints @N
phux_run "$pane" 'printf hello' # command output and exit status
phux_snap "$pane"
phux_kill "$pane"             # only this exact pane, no confirmation prompt
```

`phux_spawn` uses the CLI's create-only `new` path, which can start a server on
demand. `phux_init`, reads, cleanup, and `scripts/setup.sh` never start one;
choose the server deliberately with `PHUX_SOCKET` or `PHUX_PROFILE` and never
target a production socket from a source build. See
[development](../../docs/development.md#running-the-result) and
[installation](../../docs/install.md).

Helpers use exact local `@N` targets and reject the hosting pane from
`PHUX_TERMINAL_ID`. For federation, interactive input, agent lifecycle, mail,
and path claims, use the raw CLI in `SKILL.md` and the
[agent guide](../../docs/agents.md); there are no shell aliases for those.

## Checks

```sh
npm run gates                 # syntax, structural and mocked CLI behavior tests
./scripts/setup.sh            # check dependencies and existing server, no writes
./scripts/smoke.sh /path/to/test.sock
```

The smoke test requires an explicit **isolated** server socket, overriding any
inherited `PHUX_SOCKET`. It creates one ephemeral session, runs a command,
observes its marker, and kills its exact pane on success, failure, or handled
signal; it never stops the server. The `run` result, not the marker alone,
establishes command completion.

Helpers keep caller variables, options, and traps intact in subshells. Timeouts
are positive integer seconds (default 20; `PHUX_AGENT_TIMEOUT` overrides it);
zero or unbounded waits are refused. CLI diagnostics go to stderr, and
`phux_run` preserves failed child output and exit status. A timeout stops
observation, not the process; never resend uncertain input.

`CHANGELOG.md` and `package.json` track this integration independently of the
phux release. CI runs these gates in the integrations lane, including when the
shared shell library changes.
