---
group: build
order: 3
---

# Server protocol

Every phux client talks to a server in binary messages, and so can yours.

This is protocol 2, of phux 2.0. Each message, with its fields and what they
mean, is in [`wire-schema-2.json`](./spec/wire-schema-2.json) and, as Rust, in
[`phux_protocol::v2`](../crates/phux-protocol/src/v2). The
[1.x protocol](#the-1x-protocol) is further down: the iPhone app
still speaks it to a 1.x server.

If you can run `phux`, you may not need any of this:
[its JSON](./building.md) has the same.

## Transports

A Unix socket locally, by default `phux2.sock`; QUIC or WebSocket (one binary message
per frame) under TLS remotely; `phux stdio-bridge` over SSH stdio.

## Framing

```text
frame = length:u32-be | type:u8 | body
length = 1..=16 MiB (1..=16 KiB before HELLO completes)
field = id:varint | wire_type:u8 (=4) | length:varint | value
```

Both protocols have these frames. In 2.0:

- Match fields by id in any order; skip unknown ids. A field that is not there
  was not said, which is not the same as zero or no.
- Field 1 is the request that is asked or answered, 2 the view's stream number,
  3 the caller that speaks, and 15 who asked another host for it. The greeting
  has its own.
- Records are JSON; output, input and pictures are bytes in the format that the
  message names.
- A request with a type that the server does not know gets an `ERROR`, and any
  other message `UNSUPPORTED`. The connection stays.

## Greeting

1. The client sends `HELLO`: its name, the version, and what it can do.
2. A server of another major version answers with an `ERROR` that says what to
   update, and closes. Any minor or patch is let in.
3. `HELLO_OK` has the host's key, the number of this client, who the server takes
   it for, and `features`: names of what it can do beyond 2.0.0. Do not send what
   an absent one stands for. An older server would pass over the field and do
   more than you asked.
4. `may` and `held` are what this connection may do in one place at least, in the
   words of `Verb`: `observe`, `input`, `create` and so on. `may` is free,
   `held` is what the owner has to say yes to each time. Offer a keyboard or a
   button by them. They grant nothing: each request is checked for its block, and
   `VIEW_OPENED.input` says whether that one takes typing. An older server leaves
   both away.

Only `HELLO`, `PING`, and `TO`, which asks for a linked computer, may come before
that. A server ends the connection with `DETACHED`.

## Reading, and what changes

A host has sessions, those have tabs, and tabs have blocks. A block is anything
that phux can show, and its creator says what: a terminal is one, a
[web page](./creator-tiles.md) another. Skip none because you do not know its
creator; show its name.

- `HOST_READ` and `SESSION_READ` answer the whole of a host or a session. An answer
  with `more` goes on in the next one.
- `SUBSCRIBE` first, then read. Each `EVENT` has the next number of `view` (what is
  stored) or of `live` (what is true just now). If one is missing, read again.
- Events with `more` belong to one change. Apply them together.
- `RESOLVE` says which blocks some words mean, such as `@7` or `%tests`. If it is
  more than one, ask the person.

## Requests

`APPLY` changes sessions, tabs and blocks. It names only what changes, never a
whole layout. `BLOCK_READ` runs a method that only reads and `BLOCK_CALL` one that
may change something, on a block or on the host. The methods of the host are in
[`v2/host.rs`](../crates/phux-protocol/src/v2/host.rs): files, folders, Git, and `host.search`, whose
answer has the [form it has in 1.x](#searching-what-panes-hold).

A block can be searched in two ways. Its creator declares the methods, whatever kind of block it is:

- `text` gives its words in rows, and only reads. `host.search` goes through them.
- `find` is for a block that looks through itself, such as a page of a browser. It marks what it
  finds in its own picture and brings one match into view. That moves what others see too, so it
  is a `write` that needs `input`.

`find` takes `{"text": "word", "exact": false, "step": 0}`. A `step` of 0 looks from what is in view, 1
goes to the next match and -1 to the one before. The answer is `{"at": 2, "of": 7, "more": false}`: `at`
counts from 1, and `more` says that not everything was looked through. An empty `text` ends the search
and takes the marks away. A creator also ends it by itself a little after nobody looks at the block
any more, since a client whose line broke cannot. The types are in
[`host/find.rs`](../crates/phux-protocol/src/v2/host/find.rs).

Whatever changes something has an operation id that you choose:

- Send the same request again with the same id, never with a new one. The server
  does it once and gives the first answer.
- It remembers that for two hours, also after a restart. `RECEIPT_READ` asks what
  became of one. A caller that sends more than 10,000 in that time has to wait.
- An `ERROR` says in `outcome` whether nothing happened, it failed, or nobody
  knows. If it says nothing, or that nobody knows, look before you do it again.

## Views

`VIEW_OPEN` watches one output of a block. It lists the formats that you can draw,
best first, and `VIEW_OPENED` says how the output comes:

| Delivery | What comes |
| --- | --- |
| Stream | A picture, then every byte after it, such as a terminal |
| Snapshot | Only the newest picture, such as a web page. Say `VIEW_SHOWN` for the next |
| Log | Numbered records, such as what an agent did. `LOG_GAP` names those that are gone |

- A picture is `CUT_BEGIN`, its `CUT_CHUNK`s and `CUT_READY`. Show the last one until
  the new one is complete. `OUTPUT` names the picture it goes on from; drop what
  goes on from another.
- A new picture may come at any time, such as after a new size or when you were too
  slow. It replaces everything before it.
- A terminal comes as `terminal.vt/1`, what any terminal emulator reads. Do not
  answer the questions in it: the server's own terminal has. `VIEW_UP` asks for more
  of the lines above the screen.
- `RESIZE` says how large the block is drawn at your end. Whose size counts is the
  server's choice; `SIZE_CLAIM` changes it.

## Typing

`INPUT` types into a view, without an answer. `VIEW_REFUSED` names one that did
nothing. A terminal takes `terminal.event/1`, a key as such: only the server knows
which bytes the program wants for it.

`SEND_INPUT` types once, whatever happens to the connection, and says what became
of it. Use it for scripts, for answers, and on a network that breaks. Its
conditions are `quiet_ms` (nobody typed there for so long), `run` and `for_reader`
(only while that program reads there).

A connection that went silent is not over, and may bring its `INPUT` much later.
So when you connect again, name the one before: send its `HELLO_OK.typed_stream`
as `HELLO.typed_resume`. The server then ends that one, takes nothing more of it,
and says in `typed_resumed` how many keys and pastes had come. What you sent
beyond that is lost; say so, and do not type it again by yourself. A server that
does not know the token says nothing of it. Nobody else can use yours.

`ASK_ANSWER` answers a block's question. `LEASE_CLAIM` takes the keyboard for one
client alone.

## Making blocks

A [creator](./creators.md) is a client that also makes blocks: it declares what it
has, and the server asks it to start, show and end them. `phux-creator-kit` checks
one against the rules.

`CREATORS_READ` asks what the creators of a server declare: how a tile is drawn, and
what can be asked of it, goes by that and not by names. `opens` in a creator's line
says which addresses and formats its flavors open there. Each is named once, at the
one that is to be asked, whether it runs already or not.

## Changing the wire

- Declare a message in `crates/phux-protocol/src/v2`: the struct, its bytes and its
  row in the schema are one declaration. Ids of messages and fields are never
  used again.
- How the protocol grows is in
  [`v2/rules.rs`](../crates/phux-protocol/src/v2/rules.rs), each rule with its test. A
  field that makes a request do less needs a name in `features`.
- Write the schema again with
  `PHUX_UPDATE_WIRE_SCHEMA=1 cargo test -p phux-wire-fixtures --test v2 schema`.
- The 1.x protocol does not change any more. Released servers and apps speak it.

## The 1.x protocol

For the iPhone app, which uses it with a 1.x server. A 2.0 server does not speak it. Frames and fields are in
[`wire-schema.json`](./spec/wire-schema.json). [Compatibility](./compatibility.md) says what
an older or a newer side does.

Its frames are those [above](#framing), but nested records are positional
big-endian (`u32 length || bytes` strings), except organization records and some
event bodies, which nest tagged fields
([codec](../crates/phux-protocol/src/wire/frame/org.rs)). A record that is not
last has a `u32` length; skip bytes past known fields. `FRAME_COMPRESSED` wraps one
deflated frame body when the client offered compression, never one that settles
a request.

### Handshake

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
only. It says that what the client sent before the `PING` was received, and
nothing of output that the server sent before it: that may still come. Check a feature bit before sending what it gates; degrade that feature
without it ([compatibility](./compatibility.md)).

### Attach and output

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

#### Generations, publication, and history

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

#### QUIC stream routing

With `QUIC_STREAMS`, control stays on the control stream and terminal traffic
uses client-opened bidirectional streams, each starting with `STREAM_BIND` (its
stream id is not the QUIC stream number). Binding needs authorization for that
terminal; frame provenance must match it. Separate QUIC streams are unordered,
so a viewport update crosses a control `PING`/`PONG`
[barrier](../crates/phux-client-runtime/src/session.rs) before dependent
terminal-stream work.

### Input

A Terminal takes `INPUT_KEY` (libghostty key vocabulary), `INPUT_MOUSE`,
`INPUT_FOCUS`, `INPUT_PASTE`, and `VIEWPORT_RESIZE`; the server encodes them
for the PTY from terminal modes and clients never generate escape sequences.
A document takes `SEND_DOCUMENT_INPUT` ([below](#commands-events-resources)).

#### Terminal queries

The server's terminal answers each child query once; suppress replica replies.
The server discards `INPUT_TERMINAL_REPLY`.

#### Receipts, retries, and backpressure

With `ACKNOWLEDGED_INPUT`, one logical batch is one `APPLY_INPUT`.

- Retry with the same operation id and payload, never a new id; safe only
  against the same `HELLO_OK` server incarnation within the ten-minute dedupe
  window (keyed creates and supervisory operations follow the same rule).
  Otherwise read state and reconcile.
- Saturation refuses new ids; it never evicts live receipts. OK means the PTY
  writer flushed, not that the child consumed it. `INPUT_DELIVERY_UNKNOWN` may
  have written bytes: reconcile, never resubmit.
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

### Commands, events, resources

Everything else is a `COMMAND` answered by `COMMAND_RESULT` or a subscribed
`EVENT`. Every resource has a kind; tolerate unknown kinds.

- With `features_ext2.ATTACH_SIZE`, `ATTACH_RESOURCE` may end with the size
  the subscriber shows a Terminal at (`cols`, `rows`, cell `w`, `h`, each
  `u16`; `0 x 0` cell keeps the server's; zero `cols`/`rows` is no size so a
  later field stays reachable). The server applies it as that client's
  `RESIZE_TERMINAL` before capturing the first screen, so one screen arrives
  already sized. Without the bit never send it: an older server skips it.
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
- Organization commands own membership/arrangement; no metadata key
  [carries a layout](./compatibility.md#session-layouts). `RESOURCE_CREATE`
  placement needs `CREATE` and `ORGANIZE` on the destination session, no
  cross-session anchor.

[Host operations](./protocol-files.md) covers files, checkout, push, shares,
agent endpoints, and in 2.0 [an agent's conversation](./protocol-files.md#a-panes-agent-as-a-conversation).

#### Searching what panes hold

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
