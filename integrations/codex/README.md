# phux for Codex

Install the Codex plugin from a phux checkout. Put both `phux` and its
bundled `phux-mcp` on `PATH`.

```sh
codex plugin marketplace add .
codex plugin add phux@phux
```

Start a new Codex session inside a phux pane. The plugin starts `phux mcp`
and passes through the pane address and profile. Ask Codex to check its
phux mail or invoke the `phux:phux-mail` skill. It reads on demand and acknowledges
each message after handling it. An idle Codex waits for a prompt.

For an invited conversation, start Codex with `phux chat run NAME -- codex`.
The skill uses the exact conversation record supplied by the launcher to
select the inbox. Use this same launch path from a Rex terminal, or run
`rex run -- phux chat run NAME -- codex` to open one.

To remove the plugin, run `codex plugin remove phux@phux`. If you
registered a standalone `phux` MCP server earlier, use one installation
per Codex session to keep tool names unambiguous.

Run the offline installation and mail round-trip smoke after building the
developer binaries with `just build`.

```sh
python3 integrations/codex/test/smoke.py target/debug/phux
```
