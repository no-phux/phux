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
ordered output stream. Everything else is a client: TUI, Rune desktop/mobile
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
| `phux-perf` | lock-free histograms behind `phux perf` |
| `phux-git` | the user's `git`/`gh` behind checkout methods |
| `phux-beneath` | Unix `openat(O_NOFOLLOW)` walk and atomic rename |
| `phux-agent-rules` | agent detection manifests |
| `phux-crash` | fatal-signal terminal restore |
| `phux-dial` | QUIC/WebSocket dialing, TLS pinning, [quictun](https://github.com/no-phux/quictun) binding |
| `phux-work` | SQLite work store with single-writer keeper, and missions |
| `phux-coordinator` | durable coordinator event authority: witness fence, command admission, event log, projection, retention |
| `phux-record` | asciicast codec, VT replay, GIF/APNG export |
| `phux-plugin` | plugin action runtime contracts |
| `phux-lua` | [Lua](./lua.md): Rex configuration, plugins, and scripts |
| `phux-usage` | plan-usage collector (`phux.usage/v1`) |
| `phux-producer` | tree, surface, page, and document [producers](./resource-kinds.md#producers): AT-SPI, macOS Accessibility, `grim`/Wayland, DevTools |
| `phux-page` | web pages as blocks of a 2.0 server, through the same door as anybody's [creator](./creators.md) |
| `phux-frozen` | frozen persisted-format fixtures; test support |
| `phux-client-core` | sans-IO session kernel, layout, predictive echo; compiles to wasm |
| `phux-client-runtime` | native client: dialing, reconnect, engine thread, grid publication |
| `phux-client` | headless client behind CLI and MCP |
| `phux-client-ffi` | the one binding crate (UniFFI Swift and Kotlin), [ends with 2.0](./embedding.md#the-swift-and-kotlin-library-is-ending) |
| `phux-resource` | kind-neutral substrate: stream, lifecycle, facets, companions |
| `phux-agent-session` | `AgentSession` record stream and `phux.agent/v1` state |
| `phux-terminal` | Terminal kind: PTY, libghostty actor, replay, input encoding, agent detection |
| `phux-terminal-api` | engine-independent Terminal contracts and ports |
| `phux-server` | the daemon; links no VT library and no PTY |
| `phux-agent-host` | guardian process for native agent sessions over ACP |
| `phux-tui` | terminal UI, native VT driver, and the only ratatui chrome |
| `phux-mcp` | `phux mcp`: MCP over stdio |
| `phux-server-testkit` | server wire-test fixtures; dev-only |
| `phux-creator-kit` | checks any creator of blocks against the contract in `phux-resource`; dev-only |
| `phux-wire-fixtures` | client-side frame builders; wasm-safe, dev-only |
| `phux` | the `phux` binary: argument parsing and dispatch; `agent tree|surface|page|doc|app` run `phux-producer` |

`phux-core` and `phux-protocol` do not depend on each other. The server
bridges their ids in [`id_bridge.rs`](../crates/phux-server/src/id_bridge.rs):
core generational keys are not wire ids, and wire ids are never recycled
within an incarnation. Alias wire types with a `Wire` prefix when both are in
scope (`ResourceId as WireResourceId`).

Outside the root workspace: `clients/rune` (own workspace/lock),
`clients/phux-web` (browser client, libghostty compiled to wasm), and
`plugins/nvim`. `integrations/` holds agent-host packages that run the `phux`
CLI and never speak the wire.

## Enforced boundaries

These hold because a gate fails when they break.

- `bun tools/main.ts build-features-check` reads Cargo's production graph:
  `phux-server`, `phux-terminal-api`, and `phux-config` reach no
  `phux-terminal`, libghostty, or PTY crate; `phux-server` reaches no
  `phux-client-core`; `phux-mcp` by itself reaches no ratatui.
- Resource-kind correspondence and parent-first upgrade ordering are checked in
  [`upgrade/kinds/tests.rs`](../crates/phux-server/src/runtime/upgrade/kinds/tests.rs);
  host-operation and consumer tests cover authority, publication, and
  lifecycle. Source-directory placement is not an engine-ownership proof.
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
- `phux-client-core` builds for wasm in the browser lane (`just/web.just`).
- `design-gen --check` and generated reference pages fail on hand edits or
  stale exports.

## Clients

`phux-client-core` takes frames and returns effects without I/O.
`phux-client-runtime` adds dialing, reconnect, an engine thread for replicas,
and a publication table; Rune and the FFI use it, while the TUI and browser
run the kernel in their own loops. The [consumer contract](./embedding.md)
owns epochs, delivery, and draw-list rules.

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

The TUI paints pane interiors from libghostty through a cell-diffed buffer
and chrome with ratatui in disjoint regions. Rune paints the runtime draw
list with the [Rune](https://github.com/anomalyco/rune) framework.

### Layout stability

A click, selection, hover, or scroll never resizes or moves other UI unless
resizing is the point. Chrome slots refuse to shrink; changed labels sit in
slots sized for their widest value; hints stay laid out invisibly on other
rows; controls depend on mode, never the highlighted row. Regression tests
assert identical bounds across the interaction.

## Agents and authority

The server derives agent state on a tick from the foreground process and
manifest rules, with hysteresis; a host lifecycle stream outranks detection.
The record is published as `phux.agent/v1` metadata. Authority is checked on
every dispatch, not only admission: the kind catalog classifies each frame and
the grant must cover it ([remote](./remote.md), [agents](./agents.md)). Work
and missions use a separate keeper store
([organization](./organization.md#work-and-missions),
[substrate](./substrate.md)).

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
On a 2.0 server both are [values](./lua-api.md#server-and-client-methods) named after the
plugin: `com.phux.usage/v1` and `com.phux.usage.refresh/v1`.
Vendor rate limits still apply.

## Where to look

| To change | Start at |
| --- | --- |
| server behavior | `phux-server/src/runtime/mod.rs`, `runtime/connections/`, `state/mod.rs`, `runtime/apps/` |
| organization | `phux-core/src/apply.rs`, `phux-server/src/state/org.rs`, `org_store/` |
| input handling | `phux-server/src/runtime/apps/terminal/input_lane/` |
| TUI rendering | `phux-tui/src/attach/render.rs`, `attach/paint.rs`, `render/chrome`, `render/overlay` |
| the wire | `phux-protocol/src/wire/frame/catalog.rs`, `wire/frame/{tags,command_tags}.rs`, `wire/field/`, `caps/server_features.rs`, `kinds.rs`; then [regenerate](./protocol.md) |
| CLI/config docs | `phux/src/commands/cli.rs`, `commands/<verb>.rs`, `phux-config/src/schema.rs`; then `just docs-gen` |
| agent detection | `phux-agent-rules/rules/*.toml`, `phux-terminal/src/agent_detect/` |
| authorization | `phux-server/src/policy.rs`, `workload.rs`, `phux-protocol/src/kinds.rs` |
| remote access | `phux/src/commands/enroll.rs`, `remote_target.rs`, `phux-client-runtime/src/dial.rs`, `phux-server/src/transport/` |

Each resource kind implements `ResourceApp` in
`phux-server/src/runtime/apps/`. Host operation owners in
`runtime/commands/`, `runtime/spawn/`, `runtime/upgrade/kinds/`, and
`state/org/operation.rs` resolve current authority and exact affected
resources, retain registration ownership, and coordinate persistence,
effects, and publication. Apps receive stream/capture capabilities and engine
facts, not a generic context with unrelated state-table access. `app_for` is
exhaustive over kinds; upgrade ordering is checked against the catalog.
Kind-owned companions preserve direct engine access; the executable injects
`TerminalEngineFactory`.

## Decisions

Current constraints and reasons are in [decisions](./decisions.md).

## Historical decisions

Retired numbered ADRs are archived at
[`d21db2e3`](https://github.com/no-phux/phux/tree/d21db2e345aeaff43a681b3a04dfd43f2cc082ca/docs/adr);
search with `git grep -i <term> d21db2e345aeaff43a681b3a04dfd43f2cc082ca -- docs/adr/`.
