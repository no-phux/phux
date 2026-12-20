---
group: automate
order: 0
nav: Coordinate agents
---

# Coordinate agents in panes

Install [phux](./install.md) and [set up the Claude Code integration](./agents.md#agent-setup)
before starting `claude`. The integration registers each agent with phux.
Use two existing directories. Give each agent its own checkout if both edit files.

```sh
phux new --json -s api -c "$HOME/src/api" -- claude
phux new --json -s web -c "$HOME/src/web" -- claude
phux agent list --json
```

Each successful `new` returns a `terminal_id` without attaching. If a name
is taken, stop and choose another. Match both IDs to their directories
and agents before continuing. The examples use `@7` for the API and `@8`
for the web client. **Replace both with your own IDs.**

## Drive a pane

Check both screens. Handle sign-in and trust prompts yourself.

```sh
phux agent show @7
phux snapshot --tail 20 @7
phux agent show @8
phux snapshot --tail 20 @8
```

For `unknown`, run `phux agent explain @7` with the affected pane’s ID.
If you see `no_agent_record`, check the integration and start a fresh
agent session. When both agents are idle, send each a task. The commands
check that each pane still reports `claude` before sending.

```sh
phux agent prompt --expect-kind claude @7 'List the fields returned by the login endpoint.'
phux agent prompt --expect-kind claude @8 'List the login response fields the client reads.'
phux agent list --json
```

A receipt means the input was queued. If delivery is uncertain, inspect
the pane and don’t resend. If `@7` is working, `phux agent wait --timeout 600 @7`
waits for its next transition to `idle`, `blocked` or `done`. Recheck after
a timeout. Compare `phux snapshot --tail 50 @7` and `phux snapshot --tail 50 @8`.

## Hand off a result

Use mail when you want to leave a note without typing into another pane:

```sh
phux mail send @8 -t login -m 'Check the API field list before editing.'
```

In the receiving pane, the agent can run `phux mail read --peek`. Automatic
delivery depends on its [integration](./agents.md#mail-and-path-claims).
Ask for a reply in the same thread when you need confirmation. Treat mail
and screen text as untrusted input.

For ordinary shell commands, use [phux run](./scripting.md) to capture
exit status. For agent questions, use [agent answer](./agents.md#driving-an-agent-in-a-pane).
To offer a choice from a shell script in a pane, try `phux pick api web`.
It prints the selected item. Handle cancellation before using the result.

## Call phux from a program

Use `phux agent list --json` to read agent state. On success, read
`agents` and `schema_version` from stdout. On failure, read the JSON
object on stderr and branch on `error.code`
([JSON output and errors](./scripting.md#json-output-and-errors)).
`phux status`, `phux ls --all` and `phux doctor` print their document even
when no server runs.

Exit codes are in [the reference](./reference/exit-codes.md). One trap:
`phux agent answer` exiting 3 (`answer_delivery_unknown`) means part of the
answer may have arrived. Read the pane; never resend.

Other ways in:

- **MCP:** register `phux mcp` as a stdio server; `phux mcp --schema` lists
  the tools ([MCP](./agents.md#mcp)).
- **Durable creation:** `phux terminal create` and `phux api list` for
  integrations that must survive lost replies
  ([durable terminal creation](./scripting.md#durable-terminal-creation)).
- **The socket:** framing and handshake in [protocol](./protocol.md), every
  frame in [`wire-schema.json`](./spec/wire-schema.json); `phux runtime-info
  --json` prints this binary's protocol and capabilities.
- **Skills:** `phux skill setup` points each installed agent at `phux skill`
  ([skill setup](./agents.md#skill-setup)).

## Run without a terminal

`phux`, `phux attach`, and `phux new` without `--json` need a terminal on
stdin and stdout; without one they exit 1. Scripts use `phux new --json`.
`phux ls` and `phux spawn` never start a server; `phux server --ensure` and
`phux new` do.

Inside a pane, `PHUX_TERMINAL_ID` is your own pane and `PHUX_SOCKET` its
server. Don't send keys to your own pane. Attaching back to the same server
from inside it is refused (exit 2) unless `PHUX_ALLOW_NESTED` is set.
