# agent-panes

Opens two panes beside your coding agents, after the Rex sidecar and crab pond
in [phall1/rex-extensions](https://github.com/phall1/rex-extensions):

- **Sidecar**, to the right of each agent pane: the agent and its state with a
  turn timer, the model, context and folder, what you asked, the tool it is
  running now, the files it changed (from git) and a short log. Errors show in
  red. It closes a few seconds after its agent exits.
- **Crab pond**, a strip under the first agent in a session: one crab per agent.
  A crab waves while its agent works, sleeps (`z`) when idle and turns red
  (`!!`) when the agent needs you. It closes when the session has no agents.

phux supplies which agent runs in which pane and its state (`phux agent list`).
For Claude Code the sidecar also reads the session's transcript under
`~/.claude/projects/` for the model, context tokens, prompt and tool calls.
Codex, OpenCode, Pi and Gemini panes show state and changes. It reads local
files only: no network.

- `open-panes` runs `agents.py ensure` on every `agent-state-changed` hook.
  Under an exclusive lock it opens the pond, then the sidecar, once per agent
  pane, with `phux spawn --target`. It records the panes it opened under
  `$XDG_STATE_HOME/phux-agent-panes/` (or `~/.local/state/phux-agent-panes/`)
  and skips them, because phux reads "Claude" on a sidecar's screen and would
  take it for an agent.

Only panes that sit in a layout get panes beside them: `phux spawn --target`
needs a split leaf, so an agent started with a bare `phux spawn` is skipped.

## Turning it on

Add the manifest to your `config.toml`, from a phux source checkout:

```toml
plugins = [
  { manifest = "/path/to/phux/plugins/agent-panes/phux-plugin.toml" },
]
```

Or install it: `phux plugin install no-phux/phux/plugins/agent-panes`. The
server reads plugin hooks at start, so it takes effect at its next start or
upgrade. `phux plugin disable com.phux.agent-panes` stops new panes from
opening. It needs `python3` (3.9 or newer) on the server's `PATH`. Set
`PHUX_BIN` to run a phux other than the one on `PATH`.

## Testing

`python3 plugins/agent-panes/agents_test.py` checks the transcript parser and
the drawings without phux or an agent.
