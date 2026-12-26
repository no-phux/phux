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
  is the 1.x rule and [`wire-schema.json`](./spec/wire-schema.json) is generated.
- [Program Status Protocol (OSC 7501)](./program-protocol.md): one escape
  sequence, no socket.
- [Plugin API](./plugins.md): a `phux-plugin.toml` directory.
- [Lua](./lua.md): Rex configuration, plugins, and scripts.
- [Resource kinds](./resource-kinds.md): `phux agent doc serve` publishes a
  typed document over a pipe.
- [Write a creator](./creators.md): show your own conversations and jobs as
  blocks. For phux 2.0; not in a release yet.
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
retry. [`wire.rs`](../crates/phux-plugin/src/wire.rs) is the normative shape;
[`session.rs`](../crates/phux-plugin/src/session.rs) has Rust channels, so
Python or shell packages need no Rust SDK. See the [external
picker](../examples/plugins/external-picker/README.md) and [agent
sidecar](../examples/plugins/agent-sidecar/README.md) for standalone packages,
durable `PHUX_PLUGIN_STATE`, per-invocation `PHUX_PLUGIN_INVOCATION` couriers,
and supervised workers. Context panels refresh only that invocation's bounded
sanitized facts; they never spawn phux to bypass scope, open a remote cwd
locally, or fall back to pane titles. Install/bind/reload/diagnose steps and
adapter availability are in [plugins](./plugin-dialogue.md).

## Session inventory

This is what a 1.x server answers. A 2.0 server lists `blocks[]` instead, with
`schema_version: 5`: [what differs there](./scripting.md#on-a-20-server).

`phux ls --json` (`schema_version: 4`) is scoped by `SESSION` to that session's
local host group with `hosts_complete: false`. Check `unreachable[]` and
`hosts_complete` even on exit 0: empty `unreachable` alone does not prove
complete coverage.

`phux ls --all --json` (`schema_version: 1`) lists `hosts[]` in registry order
after `kind: "local"` (`name: "local"`, hostname as `label`). Remote hosts add
`endpoint` and use the registry name for `name` and `label`. Probes run
concurrently with 3 s each; `reachable: false` gives `[]` and `error` (exit
0). Registry read failure exits 1 (`remote_unresolved`).

| Path | Fields |
| --- | --- |
| `sessions[]` | `name`, `windows`, `attached`, `attached_clients`, `keep_empty`, `empty`, `lifetime` (`persistent`/`ephemeral`/null), `members`, nullable `key`, `project_link`, optional `touched`; `exec` counts `dormant`/`starting`/`running`/`stopping`/`completed`/`failed`/`lost`/`abandoned`; `panes[]` with `SESSION`/`--detail` has `status` and nullable `id`, `key`, `title`, `cwd`. |
| `sessions[].project` | Null or `id`, `name`, `checkout`, `linked_worktree`, nullable `branch`, `host`; group by `project_link` first, then project `id`. |
| `terminals[]`, `resources[]` | `terminals` holds only terminal selectors. Resources have `id`, `kind`, `lifecycle`, nullable `parent`, `key`, `exit`; optional `name`, `producer`, `control`, `unseen`, `process`. Exit: `exited_at_ms`, `retained_until_ms`, nullable `status`, `signal`, `reason`. |
| `hosts[]` | `local`, `reachable`, nullable `host`, `unreachable`; `hosts[].sessions[]`: `name`, host-local `id`, `windows`, `panes`, `attached`, `attached_clients`, nullable `active_terminal`. |

`attached` means `attached_clients > 0`; `keep_empty` means persistent and
`empty` means zero members. A newer execution state can count in `members`
without an `exec` counter. Pane `status` is display text (`not started`,
`starting`, `running`, `waiting`, `stopping`, `stopped by restart`, `failed
to start`, `lost`, `abandoned`, `unknown`, `exited`, `done`); nonzero exits
show `failed (exit N)`, signals `failed (signal N)` except 1, 2, 9, 15 which
count as `done`. Resource `kind` is `terminal`, `agent_session`,
`accessibility_tree`, `pixel_surface`, `document`, `process`, or `unknown`.
Exit `reason` is `exited`, `killed`, `parent_closed`, `server_shutdown`, or
null. `lifecycle` is `running`, `frozen`, `exited`; document `producer` is
`connected`/`gone`; `control` is `page`/`window`/`display`; `unseen` is
`output`/`bell`/`finished`.

`--process` adds `process` to terminal rows (`null` means read failed); it
contains `child` (`pid`, nullable `start_ms`), `foreground` (`pgid`, nullable
`start_ms`, `name`), `cwd`, `prompt` (`state`, nullable `last_exit_code`), and
`exit` (`reason`, nullable `status`, `signal`, `exited_at_ms`). Only resource
`exit` has a retention deadline.

## Companion terminal panes

A companion such as [bypane](https://github.com/vladzima/bypane) can run next
to an agent without taking focus. Inside a pane, `PHUX_SOCKET` selects the
server and `PHUX_TERMINAL_ID` is its numeric ID; match `phux resource show
--json @N`'s session in `phux ls --json` for its persistent session key. Scope
companion IPC by both socket and key: names and numeric IDs are not unique
across servers.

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
      "title": "phux-ask[deploy-7]:Deploy to staging??s=yes|no",
      "cwd": "/home/me/src/app",
      "sources": [
        {
          "kind": "agent_record",
          "signal": "phux.agent/v1 record published for this pane",
          "confidence": 1.0,
          "observed": "{\"name\":\"reviewer\",\"kind\":\"claude\",\"state\":\"blocked\"}"
        }
      ],
      "explanation": "the phux.agent/v1 record for this pane (ADR-0040)",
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
{"event":"asked","terminal":"@1","id":"deploy-7","question":"Deploy to staging?","suggestions":["yes","no"],"elapsed_seconds":null,"seq":12,"ts_ms":1794690502155}
```

`phux ask --json` acknowledges with `schema_version: 1` and the question
fields above (no `seq`/`ts_ms`). Omitted/empty `--id` becomes `ask-<pid>`.
Limits: ID 128 UTF-8 bytes, question 4096, at most 16 suggestions of 512 bytes,
each with non-whitespace text. SDK-owned panes require their native
controller. A pane whose shell is at its prompt refuses a question: nothing there
would read the answer. While a title question is open, `title` is the `phux-ask` line; a
`phux ask` question sets no title and is read with `phux agent questions @1`.
There, on a 2.0 server, `question` is one line, and one that does not fit in it
is whole in `body`.

On a 2.0 server whoever asks reads the answer, and phux types it nowhere:

```sh
answer=$(phux ask --wait --id deploy-7 --suggest yes --suggest no . "Deploy to staging?")
```

| `phux ask` exits | When |
| --- | --- |
| 0 | It is answered: stdout has the answer, and with `--json` the document has `answer` |
| 1 | The question was taken back (`not_answered`); Ctrl-C does that too |
| 124 | `--timeout` ran out (`timed_out`); the question stays open |

Without `--wait` it ends at once, and `phux ask --result deploy-7 .` prints the
answer later. The server keeps the last 16 in memory, and through an upgrade,
but not in its store or a log. A hook whose agent shows a dialog of its own adds
`--for-program`: people are told, and answer in that pane. phux types nothing
into a dialog. MCP `phux_ask` has `wait` and `timeout_secs`.

`--surface @7` (MCP `surface`) names a screen to use to answer, a document
resource such as a mirrored `pixel_surface`; the event and acknowledgement then
carry `surface`, and clients offer to open it.

```sh
phux agent answer --id deploy-7 --choice 1 --json @1
```

<!-- contract: agent-answer -->
```json
{
  "schema_version": 1,
  "terminal": "@1",
  "ask": { "id": "deploy-7", "question": "Deploy to staging?", "suggestions": ["yes", "no"] },
  "answer": "yes",
  "source": "choice",
  "operation_id": "59d77208-06fb-4a80-98c6-57a532297c49",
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
| `ask_stale`, `no_active_ask` | Read pane again. |
| `no_answer`, `invalid_answer`, `no_suggestions`, `unlisted_answer`, `choice_out_of_range` | Supply a valid listed/unlisted answer per the request. |
| `answer_refused` | Nothing written; back off if busy (exit 1), correct request on exit 2. |
| `answer_delivery_unknown` (exit 3) | Read the pane. Do not resend. |

## Follow events

`phux watch --json @1` prints events until the pane closes (for agents, show
`agent_state` and `asked`); it never attaches or resizes. When available,
resume information is the last stderr line:

<!-- contract: watch-cursor -->
```json
{"cursor":"2b5af13f10d9a1f69188f055261b9722:12","cursor_void":false}
```

Pass non-null `cursor` to `--after` to replay held events first.
`cursor_void: true` (previous server run) or `journal_gap` means missed events:
re-read `phux agent list`. `phux watch --all --json` streams every pane plus
server events (`session_created`, `resource_removed`, ...) on one connection
with the same cursor; `event` names the kind, never `unknown` for one this
phux knows. A 2.0 server has no cursor and
[some other events](./resource-kinds.md#on-a-20-server). [`examples/agents/06-client.sh`](../examples/agents/06-client.sh)
runs the loop against a throwaway server.

## Who is typing

This section and the four after it are for 1.x: a 2.0 server does not say
`controller`, `sized_by` or `ports` yet, and has none of these metadata keys.

`phux resource show --json` carries `controller` for the connection that last
typed into the pane (key/paste, attached or `send-keys`):

```json
{ "client": 7, "client_name": "phux-mobile", "route": "bearer-quic", "remote": true, "platform": "ios" }
```

`client` matches `input_holder`/`viewers`; `client_name` is self-reported or
`null` from `phux-tui/<v>`, `phux-cli/<v>` (any headless verb including MCP
`phux_run`), or `phux-mcp/<v>`. `route` is `phux whoami`'s `auth_route`;
`remote` is false for owner socket and loopback; `platform` is the client's
`HELLO` word (`[a-z0-9-]{1,16}`), absent if none. `controller` clears when the
connection closes; through a hub it names the hub. On a 2.0 server it is
whoever has the keyboard to itself, and `null` while nobody does. `phux watch` emits
`controller_changed`. Use it to pick a prompt, never to grant anything.

## Who sized a pane

When views differ in size, the pane takes one view's size and others letterbox
or crop. `phux resource show --json` names that view as `sized_by` (the
connection whose `RESIZE_TERMINAL` or viewport last set the size), with
`client`, `client_name`, `platform`:

```json
{ "client": 9, "client_name": "phux-rune/0.9.0", "platform": "ios" }
```

It clears when the connection closes. Clients subscribe to the Terminal-scoped
`phux.sized-by/v1` key to name who made a pane smaller; the TUI and desktop
app write it in the letterbox margin, and Lock view size takes it back.

A view that stops showing a pane sets `phux.view.size-release/v1` to `true` on it
(`features_ext2.SIZE_RELEASE`): the pane takes the size of the view used last
among the others that gave one.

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
none; `null` means not sampled yet, older server, other platform, or an
unreadable process tree (`exec sudo`). A 2.0 server
looks when it is asked, and says `more_ports: true` when there are more. The server samples the pane's process
tree on identity rechecks (about five seconds; sooner on foreground changes),
and `[]` once the pane process exits. The list can be five seconds old: `pid`
is for telling entries apart, never for signalling.

`phux watch` emits `ports_changed` with the whole list each change. Like
`controller_changed`, it is a level, not a journaled event, so `--after` does
not replay it; read `resource show` for the current list. A server-wide watch
follows three metadata keys per pane (agent, controller, ports). The record is
the server-owned `phux.ports/v1` Terminal key; a client runtime follows it
only for asked panes (`ControlPlane::follow_ports`, then `listening_ports`
and `PaneDescriptor::ports`).

## What runs in a pane

The server-owned `phux.pane-occupant/v1` Terminal key says it, and
`SUBSCRIBE_METADATA` tells each change, so nothing has to ask again. It needs
`observe` on the pane; a hub passes it on for a satellite's panes.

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

The server-owned global key `phux.agents.installed/v1` is a JSON array of names to
start them with, such as `["claude", "codex"]`. `GET_METADATA` answers with what is
known and makes the server ask your shell again, which takes a moment; subscribe
first to be told when the list is another one. Absent means not looked yet.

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
[`client_contract.rs`](../crates/phux/src/commands/agent/client_contract.rs).

## Not shipped

There is no standalone client SDK or JSON socket. For JSON, spawn `phux`
and read stdout as the [example scripts](../examples/agents/README.md) do.
Direct connections use the [binary protocol](./protocol.md#transports).

The client and embedding crates are unpublished. Pin them by git tag.
Use the same tag for `phux-protocol`: [manual publication](./releasing.md#npm-and-cratesio)
can lag a release.

[Builder index](./llms.txt)
