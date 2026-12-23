# Agent tools

The [starter distro](../../distros/starter/README.md) includes launch
templates and a wrapper that identifies each agent's pane.

```sh
phux launch --list
phux launch codex --print     # inspect the command without starting it
phux launch claude-code
```

Run `just plugin-demo` from the repository root to inspect the plugin,
validate templates and test with temporary state. To run one action:

```sh
XDG_CONFIG_HOME="$PWD/plugins/agent-tools/config" \
  phux config run com.phux.demo.agent-tools inspect --json
```

See [action results](../../docs/config-results.md) for the JSON fields.

## Integration templates

Start with an [existing template](./integrations). `required_executables`
controls whether a launch appears on this machine. All required programs
must be on `PATH`.

| Action | Effect |
| --- | --- |
| `list-integrations`, `validate-integrations` | Read the templates. |
| `link-integration`, `unlink-integration` | Update records for Codex and Claude Code by default. Neither installs nor launches an agent. |
| `status-integrations` | Compare the linked version with the template: `missing`, `current` or `outdated`. |
| `detect-agents` | Search `PATH` on request. Direct scripts need `AGENT_TOOLS_DETECT=1`; tests can set `AGENT_TOOLS_PATH`. |
| `smoke-integrations`, `smoke-agent-wrap` | Exercise the scripts with fake executables. |

`[agent_identity] kind` matches a session reported by a hook or extension,
even when the agent started in a regular shell. Archive export saves its
native session ID. Import uses `resume_args` to reopen it.

`fork_args` enables `phux agent fork PANE`. To resume the copy independently
after a restart, the agent must also accept `fresh_args` alongside `fork_args`.

## Automatic agent identity

```text
phux launch → wrapper → publish phux.agent/v1 → run agent → clear record
```

The [wrapper](./scripts/phux-agent-wrap.sh) uses `PHUX_TERMINAL_ID`.
Outside a pane, specify `--target` or `AGENT_WRAP_TARGET`. Without a target
it still runs the agent but writes no record. It never follows focus:
switching panes mustn't clear another agent's identity.

Set `PHUX_AGENT_PHUX_BIN` or `PHUX_BIN` if phux isn't on `PATH`. For Claude
Code outside phux, see [launch shims](../../docs/agents.md#launch-from-any-terminal).

### Lifecycle state

Interactive wrappers declare identity and leave activity to
[agent detection](../../docs/program-sequences.md#precedence).
Grok's single-turn modes can leave the screen blank, so the wrapper uses
`--stream-single-turn` to report progress. It sends the prompt length,
reports `stop` on success and closes its own session on every exit.

## Agent bench

Run the [scripts](./scripts) with `sh`. They use the selected server
(`PHUX_SOCKET`) and start shells for the roles.

| Script | Action |
| --- | --- |
| `launch-bench.sh` | Create one session per role. |
| `list-bench.sh` | List the roles and sessions. |
| `drive-bench.sh` | Send keys to the selected role. |

## Persistent state and migration

Links live under `$PHUX_PLUGIN_STATE/integrations`; bench tables use the
state root. Direct scripts accept `AGENT_TOOLS_STATE_DIR`,
`AGENT_BENCH_STATE_DIR` and `AGENT_BENCH_STATE`. See [state locations](../README.md#where-state-lives)
and [moving an old checkout](../README.md#moving-from-examplesplugins).
