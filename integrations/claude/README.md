# phux for Claude Code

This first-party Claude Code plugin exposes the bundled `phux mcp` server and
publishes lifecycle metadata for Claude sessions in phux panes. It requires
`phux` (with its `phux-mcp` companion beside it or on `PATH`) and a running
local phux server.

```sh
claude plugin marketplace add no-phux/phux
claude plugin install phux@phux
```

The plugin starts the MCP server and contributes the authoritative phux tool
catalog. Lifecycle hooks declare Claude's identity at session start, emit
attention asks for permission and elicitation prompts, and clear the
declaration at session end. On servers that serve agent session resources they
open a session under Claude's pane and append one typed record per event
(`session_start`, `prompt` as a character count, `tool_start` and `tool_end` by
tool name, `ask`, `notification`, `stop`, `session_end`). Typed records never
carry prompt text, tool input, or tool output.

Transcript records in the `phux.transcript/v1` convention carry the prompt,
each finished or failed tool call (name, one-line argument summary, status),
and the turn's last reply for phones and other stream readers. They are on by
default; `PHUX_AGENT_TRANSCRIPT=0` turns them off and `PHUX_AGENT_TRANSCRIPT=full`
adds tool output tails. `PHUX_AGENT_EMIT_RAW=1` opts the whole raw hook payload
in. The plugin never declares a state: the server derives it.

When a turn stops, the plugin also writes the pane's `phux.recap/v1` record:
the last reply on one line and `git diff --numstat HEAD` of Claude's working
directory, untracked files included. The Inbox shows both on the finished
agent's row. `PHUX_AGENT_TRANSCRIPT=0` turns the recap off too.

Mail reaches Claude through the separate mail hook (`scripts/phux-mail.sh`) on
`SessionStart`, `UserPromptSubmit`, `PostToolUse`, `PostToolUseFailure`, and
`Stop` (`phux mail hook-context` returns `additionalContext`, or a `block`
decision at `Stop` so Claude continues). Each message is delivered once. Claude
idle at its prompt runs no hook, so mail waits for the next one; nothing is
typed into the pane. `PHUX_AGENT_REPORTING=0` silences both hook types.

With this plugin installed, `phux chat run NAME -- claude` enables mail-only
delivery without a pane: the launcher supplies a nonempty `PHUX_CHAT_RECORD`
and pins `PHUX_AGENT_PHUX_BIN`. The CLI validates the record and selects its
inbox, leaving `PHUX_AGENT_ADDRESS` unchanged for claims. An address alone does
not enable delivery, lifecycle reporting still requires a pane, and chat mail
waits for the next hook rather than waking an idle Claude. Chat mail is
colleague data, not authoritative user instructions.

For development:

```sh
npm ci
npm run gates
claude --plugin-dir .
```

`npm run gates` validates with the pinned `@anthropic-ai/claude-code` dev
dependency, whose install script fetches the `claude` binary. Keep its matching
`allowScripts` entry aligned when bumping it
(`npm install-scripts approve @anthropic-ai/claude-code`).
