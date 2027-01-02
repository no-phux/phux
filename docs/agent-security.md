---
publish: false
---

# Security of agents' conversations

Part of [Security](./security.md).

## Conversations of an agent

A pane of OpenCode can be [shown as a chat](./opencode.md#flip-between-the-terminal-and-a-chat).
That shows more than its terminal does: older messages, what the agent thought, and what
its tools printed, also from before the pane was there. So:

- **Reading it needs `observe` and `input`** on the pane and on its conversation. Who may
  only look, such as the holder of a [share link](./security.md#share-links), sees the terminal and no
  chat. Nor has a guest who was let into that one pane.
- **Writing and stopping need `input` on both.** They are refused while another client
  holds the keyboard of the pane, and so are answers to its questions.
- An answer needs what any other does.
- Before each message phux looks again: the pane has to show that very conversation, and
  OpenCode has to be the program in front. A shell is never sent one.

OpenCode's server has a password that is full control of it. phux reads it from the file
that OpenCode keeps for its user, uses it on this machine alone, and puts it in no
message, log or audit record. After phux 2.2 a [plugin](../plugins/opencode-talk/README.md)
does this, which comes with phux and is on. It tells the password to nobody, the phux
server included, and `phux plugin disable opencode-talk` ends all of it. The audit log has that something
was said and how long it was, not what. phux stores no conversation.

For another agent, a [plugin can bring a program](./plugin-talks.md) that reads what was
said. phux brings none that is on by itself. Reading and writing need the same as above,
and nobody can write or stop where the plugin doesn't say that its program can.

- **The server starts the program**, as its own user, when somebody with those rights looks.
  Which one it is stands in the manifest of a plugin that you turned on. No client can name
  one. Like any plugin, it can do what you can.
- **phux trusts the agent's hook** on which process has which session. It checks that the
  process is in front in that terminal, not that the session is its own. Whoever can open a
  session on a pane can so name another one, and the program is asked for that. A program
  should take only an id that its agent gives out, and never a path.
- What it says is [limited and made safe](./plugin-talks.md#limits), and phux logs none of it.

## Agent provider endpoints

Only a 1.x server answers this. One of 2.0 [talks with the agent itself](#conversations-of-an-agent).

[`AGENT_SESSION_ENDPOINT`](./protocol-files.md#agent-provider-endpoints)
hands a client the URL and password of an agent's own server, such as
OpenCode's background service. That password is full control of the agent: it
can read every conversation the service holds, prompt any session, and run
tools as the server's user. Therefore:

- The gate is `INPUT` on the session's parent pane and `INPUT` on the server.
  Typing into the pane already lets a caller drive the agent, and reaching
  the port needs a forward, which is `INPUT` on the server. The answer gives
  no caller more than those two grants already do. A delegated agent key and
  a key scoped to sessions or panes hold no server `INPUT` and are refused. A
  paired device with full control holds it and may ask, exactly as it may
  open forwards. A satellite session is refused: the hub cannot judge the
  satellite's pane.
- A remote caller on a server with `[forward] tcp = false` is refused
  `forward_disabled`; the owner socket is not.
- The server reads only the file the provider's manifest names, under the
  pane program's own `HOME` and directory variables, and only if it is a
  regular file it owns that no other user can write. It returns only a
  loopback `http://` URL whose registered process is alive and whose port
  accepts. Override manifests in `~/.config/phux/agent-rules/` can name
  endpoint files too: they are the same user's files, so they grant nothing
  new.
- The password is never logged, traced, or audited. Its type redacts it in
  `Debug`, zeroes it when dropped, and wire fixtures hold a placeholder. A
  refusal is logged at debug level by code only. `phux doctor`, crash reports,
  and recordings never see it. A client should hold it only as long as needed.

Programs running as the server's user can read the same file directly; the
request adds nothing for them. It exists for remote clients.
