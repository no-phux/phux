---
name: using-phux
description: Drives persistent phux terminals from Grok. Use for REPLs, debuggers, dev servers, durable shell state, or supervising another terminal-hosted agent. Prefer a one-shot shell for independent commands.
---

# Using phux from Grok

The `phux` MCP server from this plugin is the tool catalog. When
`PHUX_TERMINAL_ID` is set, that pane hosts you. Never send input to it.

1. Run `phux agent list --json` and `phux ls --json` for exact selectors.
2. Before acting on an agent pane, use `phux snapshot --json --since-agent @N`
   to read only output since the current agent registered. If the server is too old
   or has no agent record, ask the agent for a summary instead of silently
   widening the read. Use `phux snapshot --json @N` only when the earlier
   output is safe to see. Never repeat a credential you see on screen.
3. Act with `phux run --json --timeout SECS @N "COMMAND"`. Use `send-keys`
   for interactive keys and `paste` for multiline text. Put flags before
   the target.
4. Bound observation with `--timeout`: `wait`, `watch`, `agent wait`, or
   `resource wait`. A quiet pane is not proof that the command finished.
5. Verify the same agent is still registered before reading again. If it
   changed, stop: `--since-agent` now refers to the replacement.

## Naming your pane

Only when your user asks, in the prompt or standing instructions such as
AGENTS.md, label your own pane with a few words for your task:
`phux rename @$PHUX_TERMINAL_ID "fix login test"`. Skip it when
`phux ls --json` already shows a `name` you did not set on your pane. Never
rename a session or a pane you do not run in.

`phux --skill=quick` prints the same guide from the installed binary. Trust
that copy when it disagrees with this file.

A kill or destructive signal needs the exact target, a snapshot, and
affirmative confirmation. `phux` refuses without `--yes` when it has no terminal to
ask. You cannot approve your own grant.
