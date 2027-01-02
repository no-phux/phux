---
group: internals
order: 0
---

# Architecture

The server runs programs. Clients render their output and send input.

[Concepts](./concepts.md) · [Protocol](./protocol.md) · [Session records](./organization.md) · [Design decisions](./decisions.md)

## One server, many clients

Each user runs one `phux-server` per profile (runtime and state paths carry
the profile name). The server hosts resources: identity, kind, lifecycle, and
ordered output stream. Everything else is a client: TUI, desktop, Rune mobile
app (`clients/rune`), browser, `phux` subcommands, MCP adapter, and remote
attach.

```text
clients ──wire──▶ phux-server (one current-thread Tokio + LocalSet)
                   ├─ ServerState mutex (never held across await)
                   ├─ Terminal task: PTY + libghostty Terminal (!Send) + input encoder
                   │    ├─ publication owner: caches, gates, native cuts, cancellation
                   │    └─ process owner: input admission, child identity/exit, PTY release
                   └─ helpers: pane writer, PTY readers/poller, input lane, blocking pools
```

- A live Terminal stays on its server thread; other threads receive snapshots
  and `Send` mode snapshots.
- Publication and process ownership are separate temporal owners on that
  thread. Bootstrap/activation replies carry drop-owned exact capture
  capabilities, transferred only on the actual pump handoff; withdrawal
  cannot retire a replacement even with an unchanged cursor. Input admission
  closes before EOF observation; child identity and exit survive PTY release.
  Neither owner adds a data-plane hop; rendering stays pooled and queues,
  credits, and capture interest stay bounded. Host capture contexts expose
  client-scoped effects, never general state borrows.
- A stream attach reserves its exact generation under the state lock before
  awaiting (`ATTACH_RESOURCE`, `STREAM_BIND`, session `ATTACH`), cancelling
  the predecessor immediately. The new source waits for the predecessor's
  running task before emitting; publication/cancellation/fault cleanup/detach/
  reaping affect only their reservation. Session `ATTACH` withdraws streams it
  does not open; a pane closed mid-`ATTACH` vacates its slot without
  cancelling siblings.
- Natural close drains instead of aborting: close asks the admitted emitter
  for a final capture (including one created by a publication pending when
  close began). The generation keeps authority after the registry forgets the
  resource; `RESOURCE_CLOSED` follows that final generation.

`phux upgrade` re-executes the server in place: the old process validates the
candidate and passes the listening socket and every PTY file descriptor;
processes in panes never notice.

## Bytes out, events in

```text
program ──bytes──▶ PTY ──▶ phux-terminal (libghostty) ──RESOURCE_OUTPUT──▶ client replica
client input ──key/mouse/focus/paste──▶ server encodes by terminal modes ──▶ PTY
```

After a bootstrap that brings a fresh replica up to date, Terminal output is
the raw VT stream; the TUI and Rune feed their own libghostty replicas, while
the [native terminal client](./clients.md) may negotiate synthesized VT.
Input is structured key/mouse/focus/paste events encoded by the server
against current modes. A text-only client sends `GET_SCREEN` (`phux
snapshot`).

## Crates

Only `phux-protocol` is published; Cargo manifests define the edges.

| Crate | Role |
| --- | --- |
| `phux-protocol` | wire codec, message catalog, capabilities, kind catalog (also authorization classifier); pure Rust |
| `phux-vt` | libghostty glue: conversions, render pool, replay helpers |
| `phux-core` | domain records and pure `apply()`; no I/O |
| `phux-config-core` | config location, `extends` layering, profile and socket paths |
| `phux-config` | `config.toml` schema, loader, defaults, validators |
| `phux-design` | [design tokens](./design-language.md) and theme solver |
| `phux-perf` | lock-free histograms of the server and its terminals |
| `phux-git` | the user's `git`/`gh` behind checkout methods |
| `phux-beneath` | Unix `openat(O_NOFOLLOW)` walk and atomic rename |
| `phux-agent-rules` | agent detection manifests |
| `phux-dial` | QUIC/WebSocket dialing, TLS pinning, [quictun](https://github.com/no-phux/quictun) binding |
| `phux-work` | SQLite store of mail and claims, with a single-writer keeper |
| `phux-record` | asciicast codec, VT replay, GIF/APNG export |
| `phux-plugin` | plugin action runtime contracts |
| `phux-lua` | [Lua](./lua.md): Rex configuration, plugins, and scripts |
| `phux-usage` | plan-usage collector (`phux.usage/v1`) |
| `phux-chat` | [chats](./chat.md) as blocks: a creator that is linked in |
| `phux-share` | shared folders as blocks: the files, the trash, the search and what changed |
| `phux-document` | texts and pictures as blocks, which clients draw themselves |
| `phux-page` | web pages as blocks: the program of the [plugin `browser`](../plugins/browser/README.md) |
| `phux-screen` | the screen of a Mac as a film, by ScreenCaptureKit, and its pictures as JPEG and PNG; empty on other systems |
| `phux-tile` | what a program has that makes tiles of pictures: its connection as a creator, coming back after an upgrade, its folder, the newest picture |
| `phux-window` | programs with windows as blocks: on Linux each on a screen of its own that nobody sits at, and what is on the screen of whoever sits there |
| `phux-frozen` | frozen persisted-format fixtures; test support |
| `phux-client-core` | what a client keeps of a session, and the picture of a terminal; no I/O |
| `phux-client-runtime` | reaching a server: dialing, sign-in, pairing, sessions, port forwards |
| `phux-client` | headless client behind CLI and MCP |
| `phux-resource` | kind-neutral substrate: stream, lifecycle, facets, companions |
| `phux-talk` | conversations with agents through their own APIs, on a thread beside the server's |
| `phux-agent-session` | `AgentSession` record stream and `phux.agent/v1` state |
| `phux-terminal` | Terminal kind: PTY, libghostty actor, replay, input encoding, agent detection |
| `phux-terminal-api` | engine-independent Terminal contracts and ports |
| `phux-server` | the daemon; links no VT library and no PTY |
| `phux-edge` | everything of it that touches a network: who comes in, from where, and the ways to other computers |
| `phux-pairing` | the commands that pair computers, for `phux` and for the edge alone |
| `phux-mcp` | `phux mcp`: MCP over stdio |
| `phux-old-server` | starts a released 1.x server for the 1.x client's tests; dev-only |
| `phux-creator-kit` | checks any creator of blocks against the contract in `phux-resource`; dev-only |
| `phux-wire-fixtures` | client-side frame builders; dev-only |
| `phux` | the `phux` binary: argument parsing and dispatch |

`phux-core` and `phux-protocol` do not depend on each other. The server
turns the types of one into those of the other in
[`edge`](../crates/phux-server/src/edge/given.rs). A block keeps its key and
its number for good, and neither is given to another one.

Outside the root workspace: `clients/rune` (own workspace/lock) and
`plugins/nvim`. `integrations/` holds agent-host packages that run the `phux`
CLI and never speak the wire.

## Enforced boundaries

These hold because a gate fails when they break.

- `bun tools/main.ts build-features-check` reads Cargo's production graph:
  `phux-server`, `phux-terminal-api`, and `phux-config` reach no
  `phux-terminal`, libghostty, or PTY crate; `phux-server` reaches no
  `phux-client-core`.
- [`substrate_boundary.rs`](../crates/phux-resource/tests/substrate_boundary.rs):
  `phux-resource` names no kind's concepts.
- [`substrate-harness-names.test.ts`](../tools/src/policy/substrate-harness-names.test.ts)
  (`just guards`): production code of `phux-core`, `phux-protocol`,
  `phux-resource`, `phux-client-runtime`, `phux-terminal-api`, and `phux-vt`
  names no agent harness (`claude`, `codex`, `opencode`, …). Harnesses are data
  there; their code lives in the serving app or integration.
- `design-gen --check` and generated reference pages fail on hand edits or
  stale exports.

## Clients

`phux-client-core` keeps what a client knows of a session and of each terminal,
without I/O. `phux-client-runtime` reaches a server: it dials, signs in, pairs
and forwards ports. `phux-client` puts the two together for the commands, MCP
and [your own program](./embedding.md).

The terminal UI (`blood/client`) paints pane interiors from libghostty and its
chrome into one buffer of cells, and writes what changed. The desktop app
(`blood/desktop`) and the phone apps draw the same tiles in windows.

### Layout stability

A click, selection, hover, or scroll never resizes or moves other UI unless
resizing is the point. Chrome slots refuse to shrink; changed labels sit in
slots sized for their widest value; hints stay laid out invisibly on other
rows; controls depend on mode, never the highlighted row. Regression tests
assert identical bounds across the interaction.

## Agents and authority

The server checks authority on every dispatch. The kind catalog classifies
each frame and the grant must cover it ([remote](./remote.md), [agents](./agents.md)). Mail
and claims have a store of their own
([organization](./organization.md#mail-and-claims),
[substrate](./substrate.md)).

### How the server chooses agent activity

When a pane shows unexpected activity, check the occupant first, then the
evidence for its state, then what the program reports about itself.

1. The [terminal detector](../crates/phux-terminal/src/agent_detect/publish.rs)
   tracks the foreground process group and its start time when available.
   Restarting the same kind of agent can change the occupant and restart
   the startup grace period. The detector retracts the identity after two
   consecutive observations of a non-agent. Failed process queries do not count
   ([occupancy tests](../crates/phux-terminal/src/agent_detect/tests/occupancy.rs)).
2. A [session stream](../crates/phux-terminal/src/agent_detect/detector.rs)
   takes precedence over hook reports and screen rules. While the session
   is live, a screen match cannot displace `working` or `blocked`. After
   the stream reports `done`, only an explicit idle match can move it to
   `idle`. If no rule matches, the detector keeps `done`
   ([stream tests](../crates/phux-terminal/src/agent_detect/tests/stream.rs)).
3. The server [builds the terminal block's status](../crates/phux-server/src/server/terminal/found.rs)
   from detector events, then [applies OSC 7501 program status](../crates/phux-server/src/server/terminal/own.rs).
   With an active session, it skips records with a nonempty `id` unless
   they report `blocked`. This lets another conversation ask for help
   without replacing the visible conversation's activity on every update.

### Plan usage snapshots

The [usage plugin](../plugins/usage/README.md) runs
`phux agent usage --publish` on client attach and agent state changes.
`observe@global` clients read Global `phux.usage/v1`: the same JSON as `phux
agent usage --json` (fields in [agent setup and usage](./json-results.md#agent-setup-and-usage)
and [snapshot types](../crates/phux-usage/src/model.rs)), at most 16 KiB.
Readers ignore unknown fields; judge freshness by each plan's `status` (`ok`,
`stale`, `unavailable`, `error`) and `fetched_at_ms`. Times are Unix ms and
nullable; usage may exceed 100%; `account` is a 12-digit hex fingerprint,
never credentials or email.

The [publisher](../crates/phux/src/commands/plan_usage.rs) skips a busy lock or
a run within ten seconds of the last, and writes a missing snapshot, changed
host/plan, or one at least five minutes old (read-time changes alone do not
count). `--refresh` bypasses the ten-second check and forces a write;
`phux.usage.refresh/v1` asks the next collection to check sources early once.
Both are [values](./lua-api.md#server-and-client-methods) named after the
plugin: `com.phux.usage/v1` and `com.phux.usage.refresh/v1`.
Vendor rate limits still apply.

## Where to look

| To change | Start at |
| --- | --- |
| server behavior | `phux-server/src/server/mod.rs`, which says how its parts join |
| blocks | `phux-core/src/block/`, `phux-server/src/creators/`, `phux-server/src/edge/` |
| input handling | `phux-server/src/server/typing.rs`, `server/terminal/` |
| terminal UI | `blood/client`: `net/`, `state/`, `input/`, `screen/` |
| the wire | `phux-protocol/src/v2/`; then [regenerate](./protocol.md) |
| CLI/config docs | `phux/src/commands/cli.rs`, `commands/<verb>.rs`, `phux-config/src/schema.rs`; then `just docs-gen` |
| agent detection | `phux-agent-rules/rules/*.toml`, `phux-terminal/src/agent_detect/` |
| authorization | `phux-server/src/server/rights.rs`, `edge/`; `phux-edge/src/policy.rs`, `workload.rs` |
| remote access | `phux-pairing/src/commands/enroll.rs`, `remote_target.rs`, `phux-client-runtime/src/dial.rs`, `phux-edge/src/transport/` |

Each kind of block comes from a creator, a program that connects as a client
does. The terminal is one that the server runs itself, in
`phux-server/src/server/terminal/`. The server knows of a kind only what its
creator declares. The executable injects `TerminalEngineFactory`.

## Decisions

Current constraints and reasons are in [decisions](./decisions.md).

## Historical decisions

Retired numbered ADRs are archived at
[`d21db2e3`](https://github.com/no-phux/phux/tree/d21db2e345aeaff43a681b3a04dfd43f2cc082ca/docs/adr);
search with `git grep -i <term> d21db2e345aeaff43a681b3a04dfd43f2cc082ca -- docs/adr/`.
