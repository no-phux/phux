# phux for Grok

This first-party Grok plugin exposes the bundled `phux mcp` server and publishes
lifecycle metadata for Grok Build sessions in phux panes. It requires `phux`
(with its `phux-mcp` companion beside it or on `PATH`) and a running local phux
server.

```sh
grok plugin marketplace add no-phux/phux
grok plugin install phux@phux --trust
```

If the marketplace download times out (Grok allows 15 seconds), install from a
checkout:

```sh
git clone --depth 1 https://github.com/no-phux/phux
grok plugin install ./phux/integrations/grok --trust
```

Grok also loads plugins installed for Claude Code. Both phux plugins are named
`phux`, and Grok keeps its own, so with both installed a Grok pane gets one set
of lifecycle hooks and one MCP server. With only the Claude Code plugin, Grok
runs that plugin's hooks and the pane reports as Claude; install this one too.
`[compat.claude]` settings don't reach Claude plugins, and
`[plugins] disabled = ["phux"]` in `~/.grok/config.toml` turns off both.

The plugin starts the MCP server. Lifecycle hooks declare Grok's identity at
session start, emit attention asks for permission and elicitation prompts, and
clear the declaration at session end. On servers that serve agent session
resources they also open a session under Grok's pane. Typed records never carry
prompt text, tool input, or tool output.
`PHUX_AGENT_TRANSCRIPT=0` turns transcript entries off; the plugin never
declares a state.

Mail reaches Grok through the separate mail hook (`scripts/phux-mail.sh`) on the
events Grok reads: `PostToolUse` and `PostToolUseFailure` carry
`additionalContext`, and `Stop` carries a `block` decision, each message once.
Idle Grok runs no hook, so mail waits until the next one; nothing is typed into
the pane. `PHUX_AGENT_REPORTING=0` silences both hook types.

With this plugin installed, `phux chat run NAME -- grok` enables mail-only
delivery without a pane: the launcher supplies a nonempty `PHUX_CHAT_RECORD`
and pins `PHUX_AGENT_PHUX_BIN`. The CLI validates the record and selects its
inbox, leaving `PHUX_AGENT_ADDRESS` unchanged for claims. An address alone does
not enable delivery; chat mail waits for the next registered hook without idle
wake-up and is colleague data, not authoritative user instructions. Lifecycle
hooks no-op unless `PHUX_TERMINAL_ID` is set; outside a pane, mail also stays
quiet unless the explicit chat record is set.
