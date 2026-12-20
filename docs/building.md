---
group: build
order: 0
title: Build on phux: JSON CLI, MCP, wire protocol, OSC 7501 and plugins
description: There is no published SDK or client library yet. A program builds on the JSON CLI, MCP, the wire protocol, unpublished Rust client crates, OSC 7501, or plugins.
---

# Build on phux

How a program drives phux, shows its agents, or reports status into a pane.
There is no published SDK or client library yet.

## Entry points

- [Versioned `--json`](./scripting.md#json-output-and-errors). Text is the
  [CLI reference](./reference/cli.md).
- [MCP](./agents.md#mcp): `phux mcp` over stdio. The
  [parity table](./reference/parity.md) maps tools to commands.
- [`phux watch`](./scripting.md#watching-events): one JSON object per line.
- [Server protocol](./protocol.md): length-prefixed binary frames.
  [Compatibility](./compatibility.md) is the 1.x rule;
  [`wire-schema.json`](./spec/wire-schema.json) is generated from the codec.
- [Program Status Protocol (OSC 7501)](./program-protocol.md): one escape
  sequence, no library, no socket.
- [Plugin API](./plugins.md): a directory with a `phux-plugin.toml`.
- [Lua](./lua.md): run Rex `init.lua` configuration, plugins, and scripts.
- [Resource kinds](./resource-kinds.md): `phux agent doc serve` turns JSON
  lines on a pipe into a typed document every client draws.
- [Agent integrations](./agents.md#agent-setup).
- [Calling phux from a program](./agent-quickstart.md#call-phux-from-a-program)
  and [Embed phux](./embedding.md).

## Extend a client without taking its authority

A portable action declares `protocol = "stdio-v1"`, requested capabilities and
an argv in its manifest. The shared session owner launches it from the package
and sends a captured-context hello over private stdio. The action can request
bounded pick/input, captured-session facts/screen text, captured-host path search,
local focus/resize, owned panes, original-target paste and notifications through
the invoking adapter. Path queries do not supply a new target, cwd or route.
It cannot pass a client ID, socket, replacement target or general RPC method to
acquire a different caller's scope. Unsupported/refused/stale and unknown-delivery
results must not become success or an automatic retry.

[`wire.rs`](../crates/phux-plugin/src/wire.rs) is the normative JSON shape;
[`session.rs`](../crates/phux-plugin/src/session.rs) provides async and synchronous
Rust channel endpoints. A Python or shell package needs no Rust SDK. See the
[external picker](../examples/plugins/external-picker/README.md) and
[agent sidecar](../examples/plugins/agent-sidecar/README.md) for standalone
packages, durable `PHUX_PLUGIN_STATE`, per-invocation `PHUX_PLUGIN_INVOCATION`
presentation couriers and supervised worker trust. Context panels refresh only
that invocation's bounded sanitized facts. They do not spawn phux to bypass scope,
open a remote cwd locally, or use pane titles as a screen-text fallback.

Install/configure/bind/invoke/reload/update/diagnose/disable instructions and the
**adapter/restore availability** are in
[plugins](./plugin-dialogue.md). The shared contract is committed;
that alone is not a claim that every installed client implements it.

## Session inventory

`phux ls --json` returns `schema_version: 4`. Check `unreachable[]` for
satellite diagnostics even on exit 0. An empty array alone cannot prove
complete coverage: `hosts_complete` says whether the server could enumerate
all hosts. A `SESSION` argument scopes the inventory to that session,
keeps only the local host group and sets `hosts_complete` to false.

`phux ls --all --json` (`schema_version: 1`) lists `hosts[]` in registry order after
`kind: "local"` (`name: "local"`, hostname as `label`). Each `kind: "remote"`
adds `endpoint` and uses its registry name for `name` and `label`.
Concurrent probes have 3 s each. `reachable: true` gives name-sorted
`sessions[]` as below; `false` gives `[]` and `error` (exit 0).
Registry read failure exits 1 (`remote_unresolved`).
The table describes v4.

| Path | Fields |
| --- | --- |
| `sessions[]` | `name`, `windows`, `attached`, `attached_clients`, `keep_empty`, `empty`, `lifetime` (`persistent`, `ephemeral` or null), `members`, nullable `key` and `project_link`, optional `touched` (higher means more recent) |
| `sessions[].exec` | Member counts: `dormant`, `starting`, `running`, `stopping`, `completed`, `failed`, `lost`, `abandoned` |
| `sessions[].project` | Null or `id`, `name`, `checkout`, `linked_worktree`, nullable `branch` and `host`. Group by `project_link` first, then project `id`. |
| `sessions[].panes[]` | With `SESSION` or `--detail`: `status` and nullable `id`, `key`, `title`, `cwd`. Stopped records can lack a live ID. |
| `terminals[]` | Selector strings such as `@7` or `mini/@7` |
| `resources[]` | `id`, `kind`, `lifecycle`, nullable `parent`, `key` and `exit`. Optional `name`, `producer`, `control`, `unseen` and `process`. |
| `resources[].exit` | `exited_at_ms`, `retained_until_ms`, nullable `status`, `signal` and `reason` |
| `hosts[]` | `local`, `reachable`, nullable `host` and `unreachable` (diagnostic) |
| `hosts[].sessions[]` | `name`, host-local `id`, `windows`, `panes` (count), `attached`, `attached_clients`, nullable `active_terminal` |

`attached` means `attached_clients > 0`. With a known lifetime, `keep_empty`
means persistent and `empty` means zero members. Older servers can report
an empty session by window count instead. A newer execution state can count
toward `members` without incrementing any `exec` counter.

Pane `status` is display text. Values include `not started`, `starting`,
`running`, `waiting`, `stopping`, `stopped by restart`, `failed to start`,
`lost`, `abandoned`, `unknown`, `exited` and `done`. A nonzero exit shows
`failed (exit N)`. A signal shows `failed (signal N)` except for signals
1, 2, 9 and 15, which count as `done` on completion. Read the resource's
`exit` for the numeric outcome.

`terminals[]` includes only `terminal` IDs. Resource `kind` can also be
`agent_session`, `accessibility_tree`, `pixel_surface`, `document`, `process`
or `unknown`. Resource `exit.reason` is `exited`, `killed`, `parent_closed`,
`server_shutdown` or null for an unrecognized reason.

`lifecycle` is `running`, `frozen` or `exited`. Document `producer` is
`connected` or `gone`; `control` can be `page`, `window` or `display`.
A terminal's `unseen` can be `output`, `bell` or `finished`.

`--process` adds `process` to terminal rows. Distinguish a missing field
from null (read failed). The object contains:

- `child`: null or `pid` and nullable `start_ms`.
- `foreground`: null or `pgid`, nullable `start_ms` and nullable `name`.
- `cwd`: path or null.
- `prompt`: `state` (`unknown`, `at_prompt`, `running`) and nullable `last_exit_code`.
- `exit`: null or `reason` and nullable `status`, `signal`, `exited_at_ms`.
  Resource exit reasons, `"unknown"` or future strings. Only resource `exit` has a retention deadline.

## Companion terminal panes

A companion such as [bypane](https://github.com/vladzima/bypane) can run
next to an agent without taking the attached client's focus. Inside a pane,
`PHUX_SOCKET` selects its server and `PHUX_TERMINAL_ID` is its local numeric
ID. Read `phux resource show --json @N` for the exact pane's session, then
match that name in `phux ls --json` to get its persistent session key. Use
both the socket and key when scoping companion IPC: names and numeric pane
IDs alone are not unique across servers.

Use `phux spawn --target @N --split vertical --ratio 0.56 -- COMMAND …` to
run a companion on the right with 44% of the split. Use `horizontal` for
below. This does not attach a client or select a pane. Focus belongs to the
attached client; don't approximate it with a server-wide focused target.
In the mobile app, opt in under **Settings → Labs → bypane companion**
(`[labs] bypane-companion = true` on the client). A phux-aware build of bypane
labels its companion pane `bypane`; the mobile app offers a one-tap route between it and
its launch parent in the same session. The shortcut only changes what's
shown in that client; it doesn't type or submit anything. Turning the lab off
hides the shortcut without closing either pane.

Route user-requested feedback to the captured origin, never to `.`. Use
`phux paste --untrusted @N` with text on stdin, without sending Enter.
If the origin does not use bracketed paste, text can arrive as raw input:
strip control characters and replace line breaks before sending.

## Connect

`phux` finds the user's server; `--socket` or `PHUX_SOCKET` picks another.
With no server, commands exit 1 with `no_server`: tell the user to run
`phux server` or `phux service install` rather than starting one. Joined
[hub](./remote.md#linking-machines) machines appear as `mini/@7`. An app
that cannot run `phux` (a phone) speaks the [protocol](./protocol.md) over
QUIC after `phux pair`, and gets wire frames instead of the JSON below.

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

One row per pane, agent or not (`agent.kind` is `unknown` for no agent).
`terminal` is the address every other command takes. `state` is one of the
[agent states](./agents.md#agent-states); sort by `attention`. Show
`explanation`, which `phux agent explain` also prints. `title` is the title
the program set, else the pane's `phux rename` label. `address` is the
`%name` that reaches this pane, else `null` with `address_refusal` saying
why. `phux agent show --json @1` prints one pane; `--state blocked` keeps
only agents waiting on a person.

## Agent state

Agent state is evidence-ranked; screen is the floor. The order is in
[Precedence](./program-sequences.md#precedence). A screen that matches no
rule reads as `idle`, never `blocked`.

It has not been measured on a live Claude Code, Codex, OpenCode, or pi session, with or without an integration installed.

## Read and answer asks

An agent asks through a [`phux-ask` title](./program-sequences.md#questions-the-phux-ask-title)
or `phux ask`. Every watcher of the pane gets:

<!-- contract: asked-event -->
```json
{"event":"asked","terminal":"@1","id":"deploy-7","question":"Deploy to staging?","suggestions":["yes","no"],"elapsed_seconds":null,"seq":12,"ts_ms":1794690502155}
```

`phux ask --json` acknowledges a report. Its receipt has `schema_version: 1`
and the question fields above, without the event's `seq` or `ts_ms`.
An omitted or empty `--id` becomes `ask-<pid>`. Keep the ID within 128
UTF-8 bytes and the question within 4096. Supply at most 16 `--suggest`
values of up to 512 bytes each, in display order. Questions and suggestions
must contain non-whitespace text. SDK-owned panes require their native
controller.

While a title question is open, the row's `title` is the `phux-ask` line,
so a client can read it without waiting. A `phux ask` question sets no
title; read it with `phux agent questions @1`. Answer either with:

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

The receipt records the answer's `source`:

| `source` | Input |
| --- | --- |
| `choice` | `--choice N` sends suggestion N verbatim, counting from 1. |
| `text` | `--text` accepts free text when there are no suggestions. Otherwise it matches ignoring outer whitespace and ASCII case. It sends the original text. |
| `unlisted` | `--text TEXT --allow-unlisted` sends text outside a nonempty list. |

Answers must contain non-whitespace text, fit in 4096 UTF-8 bytes and
contain neither CR nor LF. phux checks the live question ID. It refuses
if the foreground process is the pane's own shell outside line mode.
Missing occupant data alone does not block delivery. phux sends one
paste plus Enter and tries to withdraw the question after acknowledgment.

In `phux attach`, `C-a q` opens the question even if it predates the
attach. Picking a choice answers it; typing leaves it open.
Branch on `error.code` (exit 2 unless marked):

| Code | Do |
| --- | --- |
| `satellite_target` | Run on the satellite's own server. |
| `no_such_target` (exit 1) | Resolve the pane again. |
| `ask_unidentified` | Ask the publisher to include an ID. |
| `ask_stale`, `no_active_ask` | Read the pane again. |
| `no_answer`, `invalid_answer` | Supply a choice or valid text. |
| `no_suggestions` | Use `--text` alone. |
| `unlisted_answer`, `choice_out_of_range` | Pick a listed choice or allow unlisted text. |
| `answer_refused` | Nothing written. Back off if busy (exit 1); correct the request on exit 2. |
| `answer_delivery_unknown` (exit 3) | Read the pane. Do not resend. |

## Follow events

`phux watch --json @1` prints events until the pane closes; for agents,
show `agent_state` and `asked`. A watch never attaches or resizes. When
resume information is available, it appears on the last line of stderr:

<!-- contract: watch-cursor -->
```json
{"cursor":"2b5af13f10d9a1f69188f055261b9722:12","cursor_void":false}
```

Pass a non-null `cursor` to `--after` to replay held events first. `cursor_void: true`
(a previous server run) or a `journal_gap` event means events were missed:
re-read `phux agent list`. For a fleet, `phux watch --all --json` streams
every pane's events and the server's own (`session_created`,
`resource_removed`, ...) on one connection, with the same cursor; each
line's `event` names its kind, never `unknown` for one this phux knows.
[`examples/agents/06-client.sh`](../examples/agents/06-client.sh) runs this
whole loop against a throwaway server.

## Who is typing

`phux resource show --json` carries, as `controller`, the connection that
last typed into the pane (key or paste, attached or via `send-keys`):

```json
{ "client": 7, "client_name": "phux-mobile", "route": "bearer-quic", "remote": true, "platform": "ios" }
```

`client` matches `input_holder` and `viewers`. `client_name` is
self-reported or `null`; phux sends `phux-tui/<v>`, `phux-cli/<v>` (any
headless verb, including MCP `phux_run`), or `phux-mcp/<v>`. `route` is the
[`phux whoami`](./remote.md#who-can-do-what) `auth_route`; `remote` is
`false` for the owner socket and loopback. `platform` is the client's
`HELLO` word (`[a-z0-9-]{1,16}`), absent if none. `controller` is `null`
once that connection closes; through a hub it names the hub. `phux watch`
emits `controller_changed`. Use it to pick a prompt, never to grant
anything.

## Who sized a pane

When views of one pane differ in size, the pane takes one view's size and
the others letterbox or crop it. `phux resource show --json` names that view
as `sized_by`: the connection whose `RESIZE_TERMINAL` or viewport last set
the pane's size, with the same `client`, `client_name` and `platform` as
`controller`:

```json
{ "client": 9, "client_name": "phux-rune/0.9.0", "platform": "ios" }
```

It is `null` once that connection closes. A client subscribes to the
Terminal-scoped `phux.sized-by/v1` key to say who made a pane smaller; the
terminal UI and desktop app write it in the letterbox margin, and Lock view
size takes the size back.

## Which ports a pane listens on

`phux resource show --json` carries, as `ports`, the TCP sockets in
`LISTEN` state held by any process in the pane's tree (the dev server
`npm run dev` started, not only the foreground program):

```json
[{ "port": 5173, "address": "127.0.0.1", "family": "ipv4", "pid": 4242 }]
```

One entry per bound `(family, address, port)`, sorted by port, at most 64:
`[::]:3000` and `0.0.0.0:3000` are two entries, and workers sharing one
socket are one, naming the lowest `pid`. `address` tells loopback only
(`127.0.0.1`, `::1`) from every interface (`0.0.0.0`, `::`). `[]` is a tree
listening on nothing. `null` is no answer: not sampled yet, an older
server, a platform other than Linux and macOS, or a pane whose processes
the server can no longer read (an `exec sudo`). The server samples with
the pane's foreground process, so a new listener shows within about five
seconds; the list is `[]` once the pane's process exits.

The list can be up to five seconds old, so `pid` names a process that may
have exited since, and its number may already belong to another. Use it
to tell entries apart, never to signal a process.

`phux watch` emits `ports_changed` with the whole list
(`{"event":"ports_changed","terminal":"@3","ports":[...]}`) each time it
changes. Like `controller_changed` it is a level, not a journaled event, so
`--after` does not replay it: read `resource show` for the current list.
A server-wide watch holds three metadata subscriptions per pane (agent,
controller, ports) of the connection's 512.

The record is the server-owned `phux.ports/v1` Terminal key. A client
runtime follows it only for the panes it asks about
(`ControlPlane::follow_ports`, then `listening_ports` and
`PaneDescriptor::ports`), since each followed pane holds one of those
subscriptions.

## Host checklist

`phux doctor --json` ends with a `checklist`, which clients also get by
asking the server
([What works here](./troubleshooting.md#what-works-here)):

```json
{"schema_version": 1, "items": [{"id": "notifications", "title": "Asks and notifications",
  "status": "off", "reason": "...", "fix_command": null,
  "fix_action": "enable_notifications", "push_devices": []}]}
```

- `id`: `agent_status`, `notifications`, `remote_reach`, `file_transfer`,
  `restore`, `skill`; skip unknown ids.
- `status`: `ok`, `off`, `waiting` (will work without help), `unknown`
  (could not check).
- `fix_command`: commands to run on the host, one per line, or `null`.
- `fix_action`: a one-tap client action (`enable_notifications`) or `null`.
- `push_devices`: `notifications` only, device ids holding a push grant.

Adding an item or field keeps `schema_version`; renaming or removing one
bumps it.

## Version rules

`--json` documents and errors follow
[JSON output and errors](./scripting.md#json-output-and-errors);
`phux watch` lines carry no `schema_version` but follow the same rule. The wire
follows [Compatibility](./compatibility.md). Each `contract:` block on this
page is checked by
[`client_contract.rs`](../crates/phux/src/commands/agent/client_contract.rs).

## Not shipped

`phux-protocol` is the only crate meant for crates.io, and it is published
by hand ([Releasing](./releasing.md#npm-and-cratesio)), so the crates.io copy
can trail the wire this release speaks; depend on it by git tag for the
current one. The client and embed crates are `publish = false`. There is no Python or JavaScript client package.

There is no JSON socket. A client speaks the binary
[transports](./protocol.md#transports) or spawns `phux` and reads stdout.

There is no example application.
[`examples/agents`](../examples/agents/README.md) holds scripts that spawn
`phux`.

[llms.txt](./llms.txt) is this repository's builder index.
