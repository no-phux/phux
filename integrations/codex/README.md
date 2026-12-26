# phux for Codex

Install the Codex plugin. It requires `phux` on `PATH`,
with its `phux-mcp` companion beside it or on `PATH`.

```sh
codex plugin marketplace add no-phux/phux
codex plugin add phux@phux
```

From a phux checkout, `codex plugin marketplace add .` loads that copy instead.

Start a new Codex session inside a phux pane and trust the plugin's hooks when
Codex asks. They tell phux what Codex does and which conversation it has, also
after `/new`. They send no text of the conversation. `PHUX_AGENT_REPORTING=0`
turns them off.

By default all Codex windows share one background server, which runs the hooks
and `phux mcp` of every window in the pane of the first. The hooks say nothing
there; what Codex writes to its own terminal still tells phux if it works, asks
or is done. With `daemon_auto_start = false` under `[features]` in
`~/.codex/config.toml`, each window has a server of its own.

The plugin starts `phux mcp` and passes through the pane, tmux and profile
environment. Ask Codex to check its phux mail or invoke the `phux:phux-mail`
skill; it reads on demand and acknowledges each message after
handling it. An idle Codex waits for a prompt.

For an invited conversation, start Codex with `phux chat run NAME -- codex`.
The skill uses the exact conversation record supplied by the launcher to select
the inbox. From a Rex terminal, run `rex run -- phux chat run NAME -- codex`.

To remove the plugin, run `codex plugin remove phux@phux`. If you registered a
standalone `phux` MCP server earlier, use one installation per Codex session to
keep tool names unambiguous.

After building developer binaries with `just build`, run the offline install
and mail round-trip smoke:

```sh
python3 integrations/codex/test/smoke.py target/debug/phux
```
