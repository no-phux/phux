---
publish: false
---

# A plugin that reads conversations

phux shows what you and an agent said in place of the agent's terminal. A
[plugin](./plugins.md) brings the program that knows where the agent keeps it, or how
to ask the agent. The one for [OpenCode](../plugins/opencode-talk/README.md) comes with
phux after 2.2 and is on, and yours can do all that it does. phux 2.2 and older ask
OpenCode themselves.

```toml
[[talks]]
provider = "acme"
command = ["acme-reads"]
only_reads = true
env = ["ACME_HOME"]
```

- `provider` is the agent, by the name in `phux agent session open --provider`.
  When two plugins name the same agent, the first one counts, and yours come before
  those of phux. In phux 2.2 and older `opencode` is taken.
- `command` runs in the plugin's folder and speaks the [Agent Client
  Protocol](https://agentclientprotocol.com) on its input and output. `phux` as its
  first word is the phux that the server is.
- `only_reads` is `true` for a program that only says what is there. The agent's
  terminal has the same session open, so it may start or go on with nothing.
- `env` names up to eight variables that the program gets as the agent has them. One that
  the agent doesn't have the program doesn't get either, whatever phux itself has.

Without such a plugin phux starts nothing, and there is only the terminal. The one for
[Claude Code](../plugins/claude-talk/README.md) is an example that only reads, and is
off until you install it.

### One that also writes

When the agent has a service that its terminal uses too, a program can write there.
phux 2.2 and older refuse such a manifest. Put `manifest = 2` at its top:

```toml
only_reads = false
can = ["tell", "stop", "answer"]
asks_agent = true
own_server = ["--standalone"]
```

- `can` says what it does for a person: `tell` writes to the agent, `stop` ends its
  turn, and `answer` answers what it asks. It is asked for nothing else.
- `asks_agent` says that the program asks the agent itself whether it has that session,
  and refuses any other. Then the agent's hook need not say which process it is.
- `own_server` names up to eight arguments that give the agent a service which the
  program doesn't reach. phux then shows only the terminal, and says why. The program
  never sees how the agent was started.

## When it runs

It starts when somebody looks at the conversation, one for each, and ends half a
minute after the last one looks away. One that can do more also runs when something is
wanted of it, and while the agent waits for a person. phux then ends it with everything in its
process group. It also ends when the plugin is turned off. When it ends by itself,
people see that it did, and it starts again when they open the conversation again.

phux only shows a conversation that is certain. The agent's hook has to say which
process has it: `PHUX_AGENT_PID=1234 phux agent session open … --native-id ID`.
That process has to be the one in front of its terminal. With `asks_agent` phux
finds it there by itself when the hook doesn't say.

Before each message, stop and answer phux looks again: it has to be the same process,
and still in front.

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
- phux never sends `session/prompt`. It answers `session/request_permission` with `cancelled`, and
  every other request with "Method not found".
- When you can't read the conversation, answer with an error. People see its
  `message`. Better none than a wrong conversation.

### What ACP has no words for

These are phux's own, and begin with `_phux`. A program that only reads needs none.

To phux, as the `update` of a `session/update`:

| `sessionUpdate` | Fields |
| --- | --- |
| `_phux_entry` | All of one entry, in place of the one of that name: `messageId`, `role` (`user`, `assistant`, `thinking`, `tool`, `system`), `text`, `final`, `queued`, `truncated`, and `tool` with `name`, `summary`, `status` (`running`, `ok`, `error`) and `output` |
| `_phux_drop` | `messageId` of what is gone |
| `_phux_state` | What changed of `busy`, `agent`, `model` and `older`. `away` says why the agent isn't reached now, until you say something newer. `over` says why it never will be again. Without a field it only says that you are there |

`_phux/session/questions` has `sessionId` and `questions`: all that the agent asks now,
each with `id`, `title`, `body`, `form` and `answerable`. People answer one from any list
of phux, with or without the conversation open. One that isn't `answerable` is answered
in the terminal.

From phux, each with an `id` and the `sessionId`, and only what `can` names:

| Method | Other fields | Your `result` |
| --- | --- | --- |
| `_phux/session/tell` | `operation`, `text` | `{"entry": MESSAGE_ID}` |
| `_phux/session/stop` | | `{"stopped": true}`, or `false` when nothing ran |
| `_phux/session/answer` | `id`, `reply` | `{"taken": true}`, or `false` when somebody was sooner |

- The same `operation` again is the same message: say it once.
- When it wasn't done, answer with an error whose `message` says why. When it may have
  been done, give the error `"data": {"unknown": true}`, and phux says so.
- A conversation that is still to begin comes as `params._meta.phux.fresh` of
  `session/load`: its `id`, `directory`, `agent` and `model`. The first `tell` begins it.
- phux waits fifteen seconds. Do nothing later than that, and give up well before: the
  program for OpenCode does after about ten.
- `tell` and `stop` can come before you have answered `session/load`, or together with
  it. Do them as soon as the agent is reached; the conversation can wait.

## Limits

phux trusts none of it. It keeps the last 200 entries and 512 KiB, takes out what
a terminal would obey, and cuts what is longer than an entry can be. A line over
1 MiB, or one that is no message of the protocol, ends the program. More than
8 MiB in a second waits. While it loads, it may say nothing for ten seconds, and
has a minute for all.

What it writes to its error output is thrown away, as it could have the
conversation in it. phux writes none of it into its log.
