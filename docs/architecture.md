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
| `phux-client-core` | sans-IO session kernel, layout, predictive echo |
| `phux-client-runtime` | native client: dialing, reconnect, engine thread, grid publication |
| `phux-client` | headless client behind CLI and MCP |
| `phux-resource` | kind-neutral substrate: stream, lifecycle, facets, companions |
| `phux-talk` | conversations with agents through their own APIs, on a thread beside the server's |
| `phux-agent-session` | `AgentSession` record stream and `phux.agent/v1` state |
| `phux-terminal` | Terminal kind: PTY, libghostty actor, replay, input encoding, agent detection |
| `phux-terminal-api` | engine-independent Terminal contracts and ports |
| `phux-server` | the daemon; links no VT library and no PTY |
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
- Rune's [shape ratchets](../clients/rune/DEVELOP.md#shape): `Desk` and
  `Connection` gain no field, features import no sibling, and shared code
  names phone modules no more often than today.
- `design-gen --check` and generated reference pages fail on hand edits or
  stale exports.

## Clients

`phux-client-core` takes frames and returns effects without I/O.
`phux-client-runtime` adds dialing, reconnect, an engine thread for replicas,
and a publication table; Rune uses it, while the TUI and browser run the
kernel in their own loops. The [consumer contract](./embedding.md) owns epochs, delivery, and draw-list rules.

The native driver owns shared-control locking, resumable engine round trips,
clocks/backoff, and attempt tracing. It releases the control lock during an
engine batch, then folds outcomes only into the connection epoch that issued
them; a retired completion cannot reset a replacement publication.
`ControlPlane::new(now, options)` and `observe_time(now)` take explicit
monotonic observations (input, upload, and organization expiry never sample a
platform clock). Connected and embedded `Client` frame pumps share the native
handoff; direct control-plane drivers supply fresh observations themselves.
Native construction/lifetime and callback retirement stay separate from the
synchronous handle.

The terminal UI (`blood/client`) paints pane interiors from libghostty and its
chrome into one buffer of cells, and writes what changed. Rune paints the runtime draw
list with the [Rune](https://github.com/anomalyco/rune) framework.

### Layout stability

A click, selection, hover, or scroll never resizes or moves other UI unless
resizing is the point. Chrome slots refuse to shrink; changed labels sit in
slots sized for their widest value; hints stay laid out invisibly on other
rows; controls depend on mode, never the highlighted row. Regression tests
assert identical bounds across the interaction.

## Agents and authority

Mail and claims have a store of their own
([organization](./organization.md#mail-and-claims), [substrate](./substrate.md)).

### Whose word on an agent counts

The [detector](../crates/phux-terminal/src/agent_detect/detector.rs) of a
terminal finds the agent by its foreground process and says what it does. Its
evidence has [ranks](../crates/phux-agent-session/src/state.rs), weakest first:
screen rules, a hook's report, the record stream of a live agent session.

- While a stream has the word, a hook's report waits and the screen is not
  published. When the stream ends, the screen is read anew.
- A hook's word is not final: a screen that a rule knows can replace it.
- A hook's report that comes before the process is known waits for it a moment.
- What `phux agent set` declares is no evidence. It is
  [a value at the block](../crates/phux/src/commands/verbs/declared.rs), beside
  what was found, and whoever lists agents puts it on top. So neither
  overwrites the other.

Users see this as [one list](./program-sequences.md#precedence).

### Checking a right, and taking it back

A creator declares what each thing it offers takes, and
[`rights.rs`](../crates/phux-server/src/server/rights.rs) compares that with the
grant for each request and block. Nothing is worked out once at admission.

- A block that moves can leave a grant's reach.
  [`withdraw.rs`](../crates/phux-server/src/server/withdraw.rs) then ends the
  views and input leases that the client may not have any more, in the step that
  moved it.
- [`watch.rs`](../crates/phux-server/src/server/watch.rs) judges every
  connection that is here on a record: when one comes, when a record changes and
  when one runs out. If the record gives less than at the greeting, the
  connection ends, and the client has to come again.
- The order counts: the connection is cut first, so that nothing it has sent is
  done any more. Then its leases end, and then the rest of it goes. Programs
  run on.
- A record that can't be read for a moment is no verdict. A registry that stays
  broken for [a few seconds](../crates/phux-server/src/runtime/revocation.rs)
  ends the connections that rely on it. Don't make every error a revocation, and
  don't go on for good with the last state that was fine.

### A satellite that dials out

[`uplink.rs`](../crates/phux-server/src/uplink.rs) holds one connection to the
hub, and joins each stream that the hub opens to the satellite's own socket,
byte for byte. The satellite takes the hub for its owner. For a paired device
that passes through, the hub writes into `HELLO` what it
[may do there at most](../crates/phux-server/src/server/within.rs), and the
satellite holds it to that. This only takes away, so a hub that is not trusted
is not made safe by it. To end the link, revoke the satellite's credential on
the hub ([linking machines](./remote-reference.md#linking-machines)).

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
| authorization | `phux-server/src/server/rights.rs`, `edge/`, `policy.rs`, `workload.rs` |
| remote access | `phux/src/commands/enroll.rs`, `remote_target.rs`, `phux-client-runtime/src/dial.rs`, `phux-server/src/transport/` |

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
