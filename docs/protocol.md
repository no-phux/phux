---
group: build
order: 3
---

# Server protocol

Clients exchange binary frames with a phux server and negotiate features when they connect.

[`phux-protocol`](../crates/phux-protocol) defines the wire format.
Look up frames and fields in [`wire-schema.json`](./spec/wire-schema.json)
and permissions in the [kinds reference](./reference/kinds.md).
The [web client](../clients/phux-web) uses the same Rust codec in WebAssembly.

## Transports

A Unix socket locally; QUIC or WebSocket (one binary message per frame) under
TLS remotely; `phux stdio-bridge` over SSH stdio. Servers predating the
WebTransport removal served it too; the wire keeps its listener kind, policy
transport, and `auth_route` values so older reports decode, and no server
since sends them.

## Framing

```text
frame = length:u32-be | type:u8 | body
length = 1..=16 MiB (1..=16 KiB before HELLO completes)
field = id:varint | wire_type:u8 (=4) | length:varint | value
```

A connection whose first byte is `{` is a creator program speaking JSON lines, not a frame; before HELLO a frame is at most 16 KiB, so its first byte is 0.

- Match fields by id in any order; skip unknown ids.
- Nested records are positional big-endian (`u32 length || bytes` strings),
  except organization records and some event bodies, which nest tagged fields
  ([codec](../crates/phux-protocol/src/wire/frame/org.rs)). Top-level UTF-8
  values are raw bytes.
- A non-final record carries `u32` length; readers skip bytes past known
  fields. Field ids are append-only and never reused.
- `FRAME_COMPRESSED` wraps one deflated inner frame body when the client
  offered compression, never for a frame that settles a request, and only
  when it shrinks the body.

## Handshake

1. Client `HELLO`: name, protocol `major.minor.patch`, capabilities (Terminal
   profiles, [resource kinds](./compatibility.md#a-newer-server-an-older-client),
   compression, display features).
2. Another major gets `ERROR` `VERSION_INCOMPATIBLE` and close; any minor/
   patch is admitted.
3. The server authorizes ([remote authority](./remote.md)) and picks one
   offered Terminal profile, or sends `ERROR` `CODEC_UNAVAILABLE` and closes.
4. `HELLO_OK`: server version, feature bits (`features`, `features_ext`,
   `features_ext2`), instance id, selected profile, size limits. Trailing
   capability words are omitted when empty; absent means unsupported.
   `features_ext2` bit `0x1` is `ARCHIVED_LAUNCH_ADMISSION` (current-host
   archived execution enforcement, not raw approval).

Without a Terminal profile, binding a Terminal stream is refused
`CODEC_UNAVAILABLE` and the connection stays. Before `HELLO_OK` only `HELLO`
and `PING` are accepted; `PONG` echoes the `PING` nonce and is server-to-client
only. Check a feature bit before sending what it gates; degrade that feature
without it ([compatibility](./compatibility.md)).

## Attach and output

```text
client ──ATTACH (session or pane, viewport)──▶ server
       ◀──ATTACHED, BOOTSTRAP_BEGIN/CHUNK/READY per Terminal/document, ATTACH_READY
       ◀──RESOURCE_OUTPUT (per-stream seq) / RESOURCE_CLOSED
       ──DETACH──▶ ◀──DETACHED
```

`GET_SCREEN` reads text without attaching, and
[`SEARCH`](#searching-what-panes-hold) finds it. Terminal bootstrap profiles:

- **Native state**: libghostty checkpoint; only profile with history paging.
- **Synthesized VT, raw**: repaint then raw PTY bytes; any emulator.
- **Synthesized VT, state sync**: deltas against a per-client reference,
  acknowledged with `FRAME_ACK`.

A successful `SPAWN_RESOURCE` subscribes its connection to the new Terminal
without `ATTACH`; input leases and authorization still apply.

### Generations, publication, and history

- Attach cuts state at inclusive `base_seq`; live output starts at
  `base_seq + 1`. A generation has nonzero `stream_id` and `bootstrap_id`,
  contiguous chunks.
- Decode into invisible staging; never rewrite native checkpoint bytes.
  Publish atomically only after engine decode and `BOOTSTRAP_READY`;
  `ATTACH_READY` replaces neither. Tombstones retire generations even if late
  frames arrive; keep the last view display-only until replacement is ready.
- Producer ids are unique per connection, resyncs included; reattach
  tombstones the generation, then live. A hub names relayed generations itself,
  so no consumer sees an id twice. A `BOOTSTRAP_BEGIN` over a live relayed
  generation is a tombstone plus that BEGIN; later frames old end the link. A
  hub consumer with nothing to draw always has a deadline: reattach or, past a
  few asks, end with uncorrelated `RESOURCE_EXHAUSTED` in its own words, never
  the satellite's. Redial of the same satellite process, delivery overflow, and
  an answered attach with no screen only bring the deadline forward.
- On gap, overflow, resize, or codec discontinuity, fence and recut; never
  skip bytes or replay into an obsolete replica. Recovery is bounded and ends
  in an explicit error. A lagging `AgentSession` replays from the session ring;
  evicted records tombstone `OUTBOUND_GAP` and rebootstrap.
- Only StateSync live output is acknowledged: `FRAME_ACK` is cumulative,
  generation-bound, sent after applying to the replica (not proof of paint).
- A client that sends `HELLO.LAG_SCREENS` (field 17) on a native-state
  connection admits a state-sync generation on the same stream. While it lags
  behind a flood, the server tombstones its native generation and publishes
  one, sending row diffs paced by `FRAME_ACK` and no new history. Once the
  pane is quiet, a native generation replaces it.
- Native history is a bounded pull lease on immutable snapshots, not durable
  scrollback. Authenticate each page before requesting the next; the final
  page authenticates `FINISH` with no trailing bytes. A history tombstone or
  decode failure never retires a healthy live generation.

### QUIC stream routing

With `QUIC_STREAMS`, control stays on the control stream and terminal traffic
uses client-opened bidirectional streams, each starting with `STREAM_BIND` (its
stream id is not the QUIC stream number). Binding needs authorization for that
terminal; frame provenance must match it. Separate QUIC streams are unordered,
so a viewport update crosses a control `PING`/`PONG`
[barrier](../crates/phux-client-runtime/src/session.rs) before dependent
terminal-stream work.

## Input

A Terminal takes `INPUT_KEY` (libghostty key vocabulary), `INPUT_MOUSE`,
`INPUT_FOCUS`, `INPUT_PASTE`, and `VIEWPORT_RESIZE`; the server encodes them
for the PTY from terminal modes and clients never generate escape sequences.
`VIEWPORT_COLORS` sends outer terminal colors after a theme switch. A document
takes `SEND_DOCUMENT_INPUT` ([below](#commands-events-resources)).

### Terminal queries

The server's terminal answers each child query once; suppress replica replies.
The server discards `INPUT_TERMINAL_REPLY`.

### Receipts, retries, and backpressure

With `ACKNOWLEDGED_INPUT`, one logical batch is one `APPLY_INPUT`.

- Retry with the same operation id and payload, never a new id; safe only
  against the same `HELLO_OK` server incarnation within the ten-minute dedupe
  window (keyed creates and supervisory operations follow the same rule).
  Otherwise read state and reconcile.
- Saturation refuses new ids; it never evicts live receipts. OK means the PTY
  writer flushed, not that the child consumed it. `INPUT_DELIVERY_UNKNOWN` may
  have written bytes: reconcile, never resubmit.
- With `features_ext2.QUIET_INPUT`, `APPLY_INPUT.quiet_ms` writes only if no
  attached client typed into the pane for that long and no typed line is
  unsubmitted; otherwise `PRECONDITION_FAILED`, nothing written, same id may
  retry. Without the bit never send it: an older server ignores it and writes
  at once.
- With `features_ext2.PRINCIPAL_LEASE`, a pane's `ACQUIRE_INPUT` with a
  `ttl_ms` is held by the caller's principal: any of its connections may type
  or `RELEASE_INPUT` it, and closing the taker's connection leaves it held.
  Revoking the principal's credential releases it (`Released`, no actor).
  `RELEASE_INPUT` answers `INPUT_LEASE_HELD` while someone else holds it. An
  older server releases a lease when its connection closes.
- Legacy `INPUT_*` and `ROUTE_INPUT` are ordered by connection backpressure
  with no per-frame receipts; never split one logical command into pastes. To
  confirm ordered input send a protocol `PING` after the frames; only a `PONG`
  with that probe's nonce confirms receipt (not a WebSocket pong or delayed
  earlier reply).

**Resuming typed input.** `HELLO_OK.TYPED_STREAM` identifies a connection's
input stream; after a drop send its token in `HELLO.TYPED_RESUME`. The issuing
server incarnation keeps it for one minute after disconnect, stops taking input
on the old connection, and returns the final count of `INPUT_KEY` and
`INPUT_PASTE` frames in `HELLO_OK.TYPED_RESUMED`. Replay only retained frames
beyond that count, in order; absent count means warn and skip replay.

The client counts a private image path sent as `INPUT_PASTE` but never retains
it for replay (the upload consumes no input position). It retains up to 1 MiB
per connection, skips replay if the count requires an evicted frame or the drop
lasted over 30 s, and allows 10 s after reconnect for terminals to accept input
before reporting remaining queued frames lost.

Events are bounded wakeups over level state; after a journal gap reread state.
For delayed cleanup use `KILL_RESOURCE_IF` bound to the allocation instance
token (not `HELLO_OK.server_id`); on refusal never fall back to an
unconditional kill.

## Commands, events, resources

Everything else is a `COMMAND` answered by `COMMAND_RESULT` or a subscribed
`EVENT`. Every resource has a kind; tolerate unknown kinds.

- With `features_ext2.ATTACH_SIZE`, `ATTACH_RESOURCE` may end with the size
  the subscriber shows a Terminal at (`cols`, `rows`, cell `w`, `h`, each
  `u16`; `0 x 0` cell keeps the server's; zero `cols`/`rows` is no size so a
  later field stays reachable). The server applies it as that client's
  `RESIZE_TERMINAL` before capturing the first screen, so one screen arrives
  already sized. Without the bit never send it: an older server skips it.
- With `features_ext2.CREATE_RETAIN`, `RESOURCE_CREATE` may carry
  `RETAIN_SECS` (`u32`; `0` asks for the server default, every value capped
  as a spawn's `retain_secs` is): the Terminal stays `Exited`, with its last
  screen and, when placed, its leaf, for that long after its process exits.
  Without the bit, never send it: an older server skips it.
- `AccessibilityTree` and `PixelSurface` are whole documents (≤4 MiB) replaced
  with `PUBLISH_RESOURCE_STATE`: bootstrap gives the newest at `0 x 0`, each
  later one is one `RESOURCE_OUTPUT`; a lapped viewer tombstones
  `OUTBOUND_GAP` and recuts newest. No input, ACK, or history request.
- A `Document` names its MIME type in `SPAWN_RESOURCE.provider`
  ([resource kinds](./resource-kinds.md)).
- `SEND_DOCUMENT_INPUT` relays unread and unjournaled to the spawning
  connection only: `OK` once queued, `NOT_PRODUCER` if gone, `OVERFLOW` if
  mailbox full.
- An `AgentSession` or document has one immutable parent Terminal; purging the
  parent closes children atomically; closing a child never kills the parent
  ([organization](./organization.md)).
- `REPORT_ASKED` and the `asked` event share one tagged body (`event_asked`);
  optional tag 5 `RESOURCE` (a tagged `ResourceId`) names a live document on
  the asking server for the person to open to answer. The server refuses one
  that is not; a hub re-tags a satellite's. An older peer skips the tag.
- Organization commands own membership/arrangement; no metadata key
  [carries a layout](./compatibility.md#session-layouts). `RESOURCE_CREATE`
  placement needs `CREATE` and `ORGANIZE` on the destination session, no
  cross-session anchor.
- `GET_CREATION` returns a retained creation receipt or `NOT_FOUND` (needs
  `INVENTORY` on the original session; missing does not prove it never ran).
  `DESCRIBE_API` returns public workflow schemas ([scripting](./scripting.md)).
- `PERF_CONTROL` (traces, heap accounting) works on the owner socket only;
  delegated and remote grants cannot enable it.

[Host operations](./protocol-files.md) covers files, checkout, push, shares,
and agent endpoints.

### Searching what panes hold

`SEARCH` (tag `0x61`, `features_ext2.SEARCH`) looks for plain text on one line,
1 to 512 bytes, in all that up to 1024 resources of any kind still hold, in the order
sent. Fields: resource ids, text, `exact` (capitals count), `each` (most hits
per resource), `limit` (most hits per answer, up to 500), optional `after`. The
answer is JSON in `CommandValue::Json`:

```json
{"hits":[{"pane":0,"up":12,"text":"error: no such file","at":0,"count":1}],
 "rows":31200,"next":{"pane":0,"up":31200,"rows":50024,"hits":1}}
```

- `pane` is a place in the ids sent. A hit is a line with its soft wraps joined,
  cut to 512 bytes around the first match; `at` is that match's byte, `up` how
  far it is from the end as the answer was made (in a Terminal, rows above the
  last row of the screen), `count` the
  matches in the line.
- Newest line first, resource by resource. An answer comes after at most about
  100 ms, so it can have no hits and a `next`. The first one comes after about
  20 ms once it has a hit. Send the same query with `after`
  set to `next` to go on; not asking is how to cancel.
- `next` says what to skip, also when the Terminal prints meanwhile and its full
  history loses rows: no row is looked through twice. Its fields are the server's.
- Rows are read 512 at a time, one block for all searches, after the
  Terminal's keys and output. A line longer than 256 rows is searched in parts.
- `skipped` lists what was not looked through, as `{"pane":1,"why":"no_text"}`:
  `no_text` is a kind this server reads no text of (it reads Terminals), `silent`
  one that gave no rows within 50 ms, as while it starts a client. Skip unknown
  reasons. A resource that is gone, or that the grant may not `OBSERVE`, is
  left out without a word.
- All ids are of one server. A hub passes the query to a satellite with
  `SEARCH`, and refuses for one without.

## Changing the wire

- Allocate type bytes in `wire/frame/catalog.rs` and sub-tags in `*tags.rs`
  beside it; duplicates fail to compile. Append field ids to `tlv_body!` in
  `wire/field/`.
- Gate new behavior with an extension capability bit; `features` and published
  bit positions are frozen. `ServerFeatureExt` owns the first extension word
  and `ServerFeatureExt2` the next; absent means unsupported, not permission to
  try. Restore/relaunch admission checks the executing peer's current word,
  including federation hops. Follow [Making a change
  compatible](./compatibility.md#making-a-change-compatible).
- Classify every new command in `kinds.rs`, or dispatch denies it.
- Regenerate, then fill any `?` types in the schema:

  ```sh
  PHUX_UPDATE_WIRE_SCHEMA=1 cargo nextest run -p phux-protocol wire_schema_matches
  just docs-gen
  ```

- Protocol 2 is being built beside this one in `crates/phux-protocol/src/v2`,
  behind the Cargo feature `line2`. Of the released ones only the blood channel's
  phux speaks it, at a socket called `phux2.sock`. Its schema is
  [`wire-schema-2.json`](./spec/wire-schema-2.json), written by
  `PHUX_UPDATE_WIRE_SCHEMA=1 cargo test -p phux-wire-fixtures --features line2 --test v2 schema`.
- Add roundtrip and snapshot tests in `crates/phux-protocol/tests/it/`.
