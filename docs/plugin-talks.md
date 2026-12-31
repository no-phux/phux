---
publish: false
---

# A plugin that reads conversations

phux shows what you and an agent said in place of the agent's terminal. For
OpenCode it asks OpenCode. For another agent, a [plugin](./plugins.md) can bring
a program that knows where that agent keeps it:

```toml
[[talks]]
provider = "acme"
command = ["acme-reads"]
only_reads = true
env = ["ACME_HOME"]
```

- `provider` is the agent, by the name in `phux agent session open --provider`.
  `opencode` is taken. When two plugins name the same agent, the first one counts.
- `command` runs in the plugin's folder and speaks the [Agent Client
  Protocol](https://agentclientprotocol.com) on its input and output. `phux` as its
  first word is the phux that the server is.
- `only_reads` has to be `true`. The agent's terminal has the same session open, so
  the program may start or go on with nothing: it only says what is there.
- `env` names up to eight variables that the program gets as the agent has them.

Without such a plugin phux starts nothing, and there is only the terminal. The one for
[Claude Code](../plugins/claude-talk/README.md) is an example, and is off until you
install it.

## When it runs

It starts when somebody looks at the conversation, one for each, and ends half a
minute after the last one looks away. phux then ends it with everything in its
process group. It also ends when the plugin is turned off. When it ends by itself,
people see that it did, and it starts again when they open the conversation again.

phux only shows a conversation that is certain. The agent's hook has to say which
process has it: `PHUX_AGENT_PID=1234 phux agent session open … --native-id ID`.
That process has to be the one in front of its terminal.

## What they say

phux is the client, with version 1 of the protocol. The program needs the
capability `loadSession`:

```json
{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{},"clientInfo":{"name":"phux","version":"…"}}}
{"jsonrpc":"2.0","id":1,"method":"session/load","params":{"sessionId":"ID","cwd":"/home/ada/parser","mcpServers":[]}}
```

`sessionId` is the `--native-id`, and `cwd` is where the agent runs. Whoever may open a
session on the pane chooses that id: take only one that the agent could have given out,
and never a path. The program
answers the second once it has sent all of the conversation as `session/update`,
and goes on sending what the agent and the person say in the terminal.

- phux shows `user_message_chunk`, `agent_message_chunk`, `agent_thought_chunk`,
  `tool_call`, `tool_call_update`, and the title in `session_info_update`. It passes
  over every other update. Give each message a `messageId`.
- What was said can become another one, as when a person goes back in it. Send
  `{"jsonrpc":"2.0","method":"_phux/session/changed"}`, and phux loads the session
  again in place of what it has, at most once a second. This one is phux's own.
- phux never prompts. It answers `session/request_permission` with `cancelled`, and
  every other request with "Method not found".
- When you can't read the conversation, answer with an error. People see its
  `message`. Better none than a wrong conversation.

## Limits

phux trusts none of it. It keeps the last 200 entries and 512 KiB, takes out what
a terminal would obey, and cuts what is longer than an entry can be. A line over
1 MiB, or one that is no message of the protocol, ends the program. More than
8 MiB in a second waits. While it loads, it may say nothing for ten seconds, and
has a minute for all.

What it writes to its error output is thrown away, as it could have the
conversation in it. phux writes none of it into its log.
