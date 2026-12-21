# agent-stats

Publishes how much work each pane's agent has done as the
`phux.agent-stats/v1` Global metadata key, so every client (the phone, the
desktop, a script) can use an agent's task count and time worked. It reads
phux's own agent states and stores tallies locally.

- `record-agent-state` counts `agent-state-changed` events.
- `prune-on-exit` forgets a pane when it exits.
- `publish-on-attach` runs it on `client-attached` and republishes.
- `show` prints the default local socket's document from the palette or through
  `phux config run com.phux.agent-stats show`.

Each run updates one file per server socket in `PHUX_PLUGIN_STATE` and
writes the key while still holding the lock, so concurrent hooks cannot
overwrite a newer document. Existing tallies are read from the profile's
old `agent-stats/` directory until the plugin saves its first update.

## Turning it on

The plugin ships with phux. To start collecting, add this to `config.toml`:

```toml
[builtin-plugins]
agent-stats = true
```

Set `agent-stats = false` to stop collecting from the bundled plugin, or
use `phux plugin enable agent-stats` and `phux plugin disable agent-stats`
to update the setting. Run `phux config reload` after editing `config.toml` by
hand. If you already list a copy under `[[plugins]]`, that entry takes
precedence. Existing scripts and installed hooks can still use the
`agent stats` subcommand and its `--publish` flag.

## Contract

Key `phux.agent-stats/v1`, Global scope, written by the host's owner and
readable by every client allowed `observe@global`. The value is compact
JSON, at most 16 KiB:

```json
{"v":1,"agents":{"12":{"kind":"claude","name":"fox","turns":4,"working_s":731,"first_seen_ms":1762500000000,"updated_ms":1762500900000}}}
```

| Field | Meaning |
| --- | --- |
| `v` | Always `1`. Fields are only ever added; ignore unknown ones. |
| `agents` | One entry per pane, keyed by its terminal id (the `@N` number, as text). |
| `kind` | The agent kind (`claude`, `codex`, ...). |
| `name` | The agent's name, at most 48 characters; empty when anonymous. |
| `turns` | Tasks finished: each move into `done`, plus `working` to `idle` for agents that never say done. `done` then `idle` counts once. |
| `working_s` | Whole seconds spent in `working`, including the current stretch up to when the document was written. |
| `first_seen_ms` | When this pane's agent was first seen (Unix ms). |
| `updated_ms` | When its state last changed (Unix ms). |

An entry disappears when its pane exits. A different agent kind in the same
pane starts a fresh entry. At most the 128 most recently updated agents are
kept. A server restart resets every tally, because terminal ids restart with
it; an upgrade keeps them. The document is rewritten on every state change,
pane exit, and attach, not on a timer: for a live clock, a client adds the
time since it received the value for an agent it sees in `working`.
