---
group: build
order: 0
title: Build on phux: JSON CLI, MCP, wire protocol, OSC 7501 and plugins
description: There is no published SDK or client library yet. A program builds on the JSON CLI, MCP, the wire protocol, unpublished Rust client crates, OSC 7501, or plugins.
---

# Build on phux

Drive a pane from code, show agent activity or report the status of your own program.

## Entry points

- [Versioned `--json`](./scripting.md#json-output-and-errors); text is the
  [CLI reference](./reference/cli.md).
- [MCP](./agents.md#mcp) over stdio; [parity table](./reference/parity.md).
- [`phux watch`](./scripting.md#watching-events): JSON lines.
- [Server protocol](./protocol.md): binary frames; [compatibility](./compatibility.md)
  is the 1.x rule and [`wire-schema-2.json`](./spec/wire-schema-2.json) is generated.
- [Program Status Protocol (OSC 7501)](./program-protocol.md): one escape
  sequence, no socket.
- [Plugin API](./plugins.md): a `phux-plugin.toml` directory.
- [Lua](./lua.md): Rex configuration, plugins, and scripts.
- [More than terminals](./resource-kinds.md): the kinds of blocks there are.
- [Write a creator](./creators.md): show your own conversations and jobs as
  blocks. For phux 2.0, which the `blood` channel has.
- [Agent integrations](./agents.md#agent-setup).
- [Calling phux from a program](./agent-quickstart.md#call-phux-from-a-program)
  and [Embed phux](./embedding.md).

## Extend a client without taking its authority

A `stdio-v1` action launches from its package with a captured-context hello
over private stdio. It may request bounded pick/input, captured session
facts/screen text, captured-host path search, local focus/resize, owned panes,
original-target paste, and client notifications. Path queries cannot supply a
new target, cwd, or route; it cannot pass a client ID, socket, replacement
target, or general RPC to acquire another caller's scope. Unsupported,
refused, stale, and unknown-delivery results are never success or automatic
retry. [`talk.blood`](../blood/client/state/talk.blood) has the shapes and
bounds. Python or shell packages need no SDK. See the [external
picker](../examples/plugins/external-picker/README.md) and [agent
sidecar](../examples/plugins/agent-sidecar/README.md) for standalone packages,
durable `PHUX_PLUGIN_STATE`, per-invocation `PHUX_PLUGIN_INVOCATION` couriers,
and supervised workers. Context panels refresh only that invocation's bounded
sanitized facts; they never spawn phux to bypass scope, open a remote cwd
locally, or fall back to pane titles. Install/bind/reload/diagnose steps and
adapter availability are in [plugins](./plugin-dialogue.md).

## Session inventory

`phux ls --json` (`schema_version: 5`) lists what this server has;
`phux ls SESSION --json` only that session, with what is in it.

| Path | Fields |
| --- | --- |
| `sessions[]` | `name`, `key`, `windows` (its tabs), `members`, `empty`, `lifetime` (`persistent` or `ephemeral`), nullable `project_link`, `attached`, `attached_clients`, `notices` (what is heard of a block made in it, as in `blocks[]`). `needs_you` counts what waits for a person, `unseen` what finished or rang since one looked. |
| `blocks[]` | `id` (its key, which never means another), `at` (`@N`, or `HOST/@N` on another computer), `host`, `session` (a key), `creator`, `flavor`, `name`, `title`, `program`, `directory`, `state`, `activity`, `outcome`, `note`, `converses`, `needs_you`, `notices`, `place`, `runs_in`, `started_by`, `acts_for` |
| `computers[]` | Each linked computer: `name`, `reachable`, `error` if it is not, `sessions[]`. Empty with `SESSION`. `--all` adds the computers you added, and waits 3 s for each |

- `state` is `not_started`, `starting`, `running`, `stopping`, `ended`, `lost`,
  `down`, `closing`, `unmatched`, or `no_access` for one you may not see.
- `activity` is `idle`, `working`, `needs_you`, `done` or null.
- `outcome` is null until it ended: `how` (`exited`, `signaled`, `finished`,
  `not_started` or `unobserved`), `ok`, `code`, `signal`.
- `place` is `{"kind": "tab", "tab": KEY, "behind": false}`, or `detached` with a
  `reason`.
- `title` may change at any time: find a block by `id`.

More words and fields may come: skip what you don't know. An unreachable
computer does not make the command fail, so look at `reachable`.

## Companion terminal panes

A companion such as [bypane](https://github.com/vladzima/bypane) can run next
to an agent without taking focus. Inside a pane, `PHUX_SOCKET` selects the
server and `PHUX_TERMINAL_ID` is its numeric ID; match `phux resource show
--json @N`'s session in `phux ls --json` for its persistent session key. Scope
companion IPC by both socket and key: names and numeric IDs are not unique
across servers.

`phux spawn --parent @N -- COMMAND …` makes the new pane count as started by `@N`,
as one is that a program in `@N` spawns: `started_by` in `phux ls --json` names it,
with the evidence `unconfirmed`. `phux kill @N` says how many such panes go on
running, and `phux kill --children @N` ends them too.

`phux spawn --target @N --split vertical --ratio 0.56 -- COMMAND …` runs it on
the right with 44% of the split (`horizontal` for below), without attaching
or selecting a pane. In the mobile app opt in under **Settings → Labs →
bypane companion** (`[labs] bypane-companion = true` on the client). A
phux-aware bypane labels its pane `bypane`; the app offers a one-tap route to
its launch parent. That shortcut only changes client display; turning the lab
off hides it without closing panes. Route user-requested feedback to the
captured origin, never `.`: `phux paste --untrusted @N` with text on stdin,
no Enter. Without bracketed paste, strip controls and replace line breaks.

## Connect

`phux` finds the server; `--socket` or `PHUX_SOCKET` picks another. With no
server, commands exit 1 with `no_server`: tell the user to run `phux server`
or `phux service install` rather than starting one. Joined [hub](./remote-reference.md#linking-machines)
machines appear as `mini/@7`. A phone speaks the [protocol](./protocol.md)
over QUIC after `phux pair` and gets wire frames instead of this JSON.

## Read agents

```sh
phux agent list --json
```

<!-- contract: agent-list -->
```json
{
  "schema_version": 1,
  "agents": [
    {
      "terminal": "@1",
      "session": "demo",
      "window": "window-0",
      "agent": { "id": "claude", "label": "reviewer", "kind": "claude" },
      "state": "blocked",
      "confidence": 1.0,
      "attention": "high",
      "title": "Deploy the app",
      "cwd": "/home/me/src/app",
      "sources": [
        {
          "kind": "agent_record",
          "signal": "what `phux agent set` said",
          "confidence": 1.0,
          "observed": "{\"name\":\"reviewer\",\"kind\":\"claude\",\"state\":\"unknown\"}"
        }
      ],
      "explanation": "its creator says blocked",
      "agent_session": { "resource": "@2", "provider": "claude", "native_id": "4f0c2a9e" },
      "address": "%reviewer",
      "address_refusal": null
    }
  ]
}
```

One row per pane (`agent.kind: "unknown"` if none). `terminal` is the address
other commands take; `state` follows [agent states](./agent-reference.md#agent-states);
`attention` sorts rows. Show `explanation` (also `phux agent explain`). `title`
is the program title, else the pane's `phux rename` label. `address` is the
`%name`, else `null` with `address_refusal` saying why. `phux agent show --json
@1` prints one pane; `--state blocked` filters to agents waiting on a person.
`agent_session.native_id` is `null` until the agent has a conversation.

## Agent state

phux prefers explicit state reports and uses screen rules as a last resort.
Check [which source wins](./program-sequences.md#precedence) or run
`phux agent explain @7` for a specific pane. An idle screen alone cannot
tell you whether a task succeeded. Verify the result before acting on it.

## Read and answer asks

An agent asks through a [`phux-ask` title](./program-sequences.md#questions-the-phux-ask-title)
or `phux ask`. Every watcher of the pane gets:

<!-- contract: asked-event -->
```json
{"event":"asked","terminal":"@1","id":"deploy-7","revision":3,"question":"Deploy to staging?","suggestions":["yes","no"]}
```

Where there is more to it, it also has `body` (all of what is asked, such as a command or a
diff), `notes` (one for each suggestion, or null), `answerable: false` (only its own terminal can
answer) and `link`. Show `body` before you offer a yes.

`phux ask --json` acknowledges with `schema_version: 1`, the
fields above and a nullable `elapsed_seconds`. Omitted/empty `--id` becomes `ask-<pid>`.
Limits: ID 128 UTF-8 bytes, question 4096, at most 16 suggestions of 512 bytes,
each with non-whitespace text. SDK-owned panes require their native
controller. A pane whose shell is at its prompt can be asked about too: whoever ran `phux ask`
reads the answer. Either kind sets no `title` and is
read with `phux agent questions @1`. There `question` is one line, and one that does not fit in it
is whole in `body`.

Whoever asks reads the answer, and phux types it nowhere:

```sh
answer=$(phux ask --wait --id deploy-7 --suggest yes --suggest no . "Deploy to staging?")
```

| `phux ask` exits | When |
| --- | --- |
| 0 | It is answered: stdout has the answer, and with `--json` the document has `answer` |
| 1 | The question was taken back (`not_answered`); Ctrl-C and `kill` do that too |
| 124 | `--timeout` ran out (`timed_out`); the question stays open |

A question with `--wait` is open as long as its command waits, also about a pane whose shell is
at its prompt. When the command is gone without a word, as after `kill -9`, the server takes the
question back within 30 seconds.

Without `--wait` it ends at once, and `phux ask --result deploy-7 .` prints the
answer later. The server keeps the last 16 in memory, and through an upgrade,
but not in its store or a log. A restart of the server or a reboot drops them, and the question
that was open ([what is told then](./recovery.md#open-questions)). A hook whose agent shows a dialog of its own adds
`--for-program`: people are told, and answer in that pane. phux types nothing
into a dialog. MCP `phux_ask` has `wait` and `timeout_secs`.

`--surface @7` (MCP `surface`) names a block to use to answer, such as a web page; the event and acknowledgement then
carry `surface`, and clients offer to open it.

```sh
phux agent answer --id deploy-7 --revision 3 --choice 1 --json @1
```

`--revision` is the one that `phux agent questions` and the `asked` event gave
with the question. If the question changed since you read it, phux sends nothing
and says what is asked now. Programs should always pass it.

<!-- contract: agent-answer -->
```json
{
  "schema_version": 1,
  "terminal": "@1",
  "ask": { "id": "deploy-7", "revision": 3, "question": "Deploy to staging?", "suggestions": ["yes", "no"] },
  "answer": "yes",
  "source": "choice",
  "operation_id": "citu7teqxjeuhbrqeaixcet3rm",
  "delivered": true
}
```

Answer `source`: `choice` sends suggestion N verbatim (1-based); `text` accepts
free text when there are no suggestions, or matches ignoring outer whitespace
and ASCII case and sends the original text; `unlisted` with
`--text TEXT --allow-unlisted` sends outside a nonempty list. Answers need
non-whitespace text, at most 4096 UTF-8 bytes, no CR/LF. phux checks the live
question ID and refuses if the foreground process is the pane's own shell
outside line mode (missing occupant data alone does not block). It sends one
paste plus Enter and tries to withdraw the question after acknowledgment. The
server withdraws it when the pane's own shell is at its prompt again. In
`phux attach`, `C-a q` opens a question even if it predates attach; picking a
choice answers it, typing leaves it open. Branch on `error.code` (exit 2
unless marked):

| Code | Do |
| --- | --- |
| `satellite_target` | Run on the satellite's own server. |
| `no_such_target` (exit 1) | Resolve pane again. |
| `ask_unidentified` | Ask publisher for an ID. |
| `no_active_ask` | The question changed or is closed. Read it again before you answer. |
| `no_answer`, `invalid_answer`, `no_suggestions`, `unlisted_answer`, `choice_out_of_range` | Supply a valid listed/unlisted answer per the request. |
| `answer_refused` | Nothing written; back off if busy (exit 1), correct request on exit 2. |
| `outcome_unknown` | Read the pane. Do not resend. |

## Follow events

`phux watch --json @1` prints [events](./resource-kinds.md#watch-events) until the
block closes (for agents, show `needs_you` and `asked`); it never attaches or
resizes. `phux watch --all --json` has those of every block and session on one
connection. After a lost connection read `phux agent list` again.
[`examples/agents/06-client.sh`](../examples/agents/06-client.sh)
finds and answers a question on a throwaway server.

## Who is typing

`phux resource show --json` says in `controller` who has the keyboard to
themselves, and `null` while everybody may type:

```json
{ "client": 7, "client_name": "phux-mobile" }
```

`client` is the number of a connection, and `client_name` what it calls itself.
Use it to pick a prompt, never to grant anything.

`last_typed_by` says which client typed or pasted last:

```json
{ "client": 7, "client_name": "bphux/0.1.0", "platform": "ios", "remote": true }
```

`platform` is what the client says it runs on (`macos`, `linux`, `ios`,
`android`, `web`), or `null` when it says nothing. `remote` is true when it came
over the network or ssh. It names a client that has left too, until another one
types. It is `null` until someone types after the server starts or is upgraded,
and for a caller from whom anything on the server is hidden. `phux send-keys` and
other programs that send input don't count. Inside a pane,
`phux resource show --json` without a target asks about that pane. `phux watch`
prints `typist_changed`, with the same fields, when another client types.

## Who sized a pane

When views differ in size, the pane takes one view's size and others letterbox
or crop. `sized_by` in `phux resource show --json` names that view, with the same
two fields. The terminal UI and the desktop app write it in the margin, and Lock
view size takes the size back.

## Which ports a pane listens on

`phux resource show --json` carries `ports`: TCP sockets in `LISTEN` held by
any process in the pane's tree (including a dev server, not only the
foreground program):

```json
[{ "port": 5173, "address": "127.0.0.1", "family": "ipv4", "pid": 4242 }]
```

One entry per bound `(family, address, port)`, sorted by port, at most 64;
workers sharing one socket are one, naming the lowest `pid`. `address` tells
loopback (`127.0.0.1`, `::1`) from any interface (`0.0.0.0`, `::`). `[]` means
none, `null` that the server can't tell, as for an unreadable process tree
(`exec sudo`), and `more_ports: true` that there are more. The server looks when it
is asked and tells nobody of a change, so ask again. `pid` is for telling entries
apart, never for signalling.

## What runs in a pane

On the [wire](./protocol.md#reading-and-what-changes) a terminal's status has it as
`occupant`, and an event tells each change:

```json
{"foreground": "bash", "is_pane_shell": true, "background": false,
 "command": "cargo test", "exit": 101, "branch": "main"}
```

- `foreground` is the program in front, or the agent that a script hosts, and
  `script` the file an interpreter runs. `is_pane_shell` is the pane's own shell
  that waits; for any other program `since` is its start in Unix seconds.
- `command` is the last command as it was typed, on one line of at most 200
  characters, and `exit` its status once it ended. Only shells that mark their
  commands (OSC 133) have them.
- `branch` is what Git has checked out in the pane's folder, or a short hash. It
  is read when a command ends or output rests, for every pane of that checkout.
- `password` and `line_mode` are the tty's, `icon` what a program
  [set](./program-sequences.md). Absent keys are not known; skip unknown ones.

## Which agents are installed

On the wire the host's method `host.agents` answers with the names to start them
with, such as `["claude", "codex"]`. It asks your shell, which takes a moment.

## Host checklist

`phux doctor --json` ends with `checklist`, which clients also get by asking
the server ([What works here](./troubleshooting.md)):

```json
{"schema_version": 1, "items": [{"id": "notifications", "title": "Asks and notifications",
  "status": "off", "reason": "...", "fix_command": null,
  "fix_action": "enable_notifications", "push_devices": []}]}
```

- `id`: `agent_status`, `notifications`, `remote_reach`, `file_transfer`,
  `restore`, `skill`; skip unknown.
- `status`: `ok`, `off`, `waiting`, `unknown`.
- `fix_command` (host commands, one per line) and `fix_action` (one-tap
  client action) are nullable.
- `push_devices`: `notifications` only, device ids holding a push grant.
Adding an item or field keeps `schema_version`; renaming or removing bumps it.

## Version rules

`--json` follows [JSON output and errors](./scripting.md#json-output-and-errors);
`phux watch` lines carry no `schema_version` but follow the same rule. The
wire follows [Compatibility](./compatibility.md). Each `contract:` block on
this page is checked by
[`building.rs`](../crates/phux/tests/server/building.rs).

## Not shipped

There is no standalone client SDK or JSON socket. For JSON, spawn `phux`
and read stdout as the [example scripts](../examples/agents/README.md) do.
Direct connections use the [binary protocol](./protocol.md#transports).

The client and embedding crates are unpublished. Pin them by git tag.
Use the same tag for `phux-protocol`: [manual publication](./releasing.md#npm-and-cratesio)
can lag a release.

[Builder index](./llms.txt)
