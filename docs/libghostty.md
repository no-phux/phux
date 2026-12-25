---
group: internals
order: 4
title: A terminal multiplexer built on libghostty — phux
---

# libghostty in phux

What the libghostty-vt engine does inside phux, what phux adds around it, and
what it deliberately does not do.

## What it does

The [pane actor](../crates/phux-terminal/src/actor/mod.rs) owns a
`libghostty_vt::Terminal`, the pane's PTY, and input encoders. `Terminal` is
`!Send`, so the actor runs on the server's current-thread `LocalSet`. That
terminal is the canonical screen: it parses PTY bytes and delivers OSC 7501
through `on_program_status` ([program protocol](./program-protocol.md)).
Clients feed the same VT bytes to their own libghostty terminal to reproduce
the screen; input returns as key/mouse/focus/paste events, encoded for the PTY
by the server. Selection and text extraction belong to libghostty.

The browser runs the [Blood engine](../blood/ghostty/README.md), which implements
libghostty-vt's C interface: [phux-web](../clients/phux-web/README.md) loads it
as `ghostty-vt.wasm` and paints its grid on a canvas.

Both engines follow one libghostty revision. `bun tools/main.ts ghostty-pin`
checks that the Cargo lock's libghostty-rs rev resolves to the commit in
`blood/ghostty/headers.sh` and `nix/package.nix`, verifies the prebuilt
archives, and checks Zig compatibility. Build options are in
[development](./development.md#libghostty-vt).

## Snapshot compatibility

Native attach ships libghostty snapshots. Codec id `5` is the libghostty-vt
1.x `GHOSTSNP` v1 snapshot (including Kitty images); id `4` is the pre-1.0
form, whose decoder cannot read 1.x image records. Current engines advertise
only `5`; peers without a shared codec negotiate synthesized VT. The 1.x C ABI
does not promise stable snapshot bytes.

- Capture is synchronous and scales with retained state. One snapshot retains
  at most 64 MiB with separate limits on records, history units, rows, and
  generations; exceeding one fails capture before READY (never silently drops
  history). The cap bounds retained output, not process memory.
- History is encoded eagerly and delivered on demand after READY. Pages share
  one immutable allocation, so later pruning, clearing, or reset cannot change
  captured bytes.

## What phux adds

- **Record framing and CRC32C preflight** in
  [`snapshot_framing.rs`](../crates/phux-protocol/src/snapshot_framing.rs),
  shared by native and browser replicas; every record is checked before a
  history unit reaches the engine, so a corrupt suffix cannot partially apply.
- **PAGE lookahead.** For a PAGE without placements, phux supplies a local
  empty placement record so the stock decoder's extra header read does not
  poison at EOF. Nothing extra goes on the wire.
- **Browser images.** Freestanding wasm disables Kitty graphics; the browser
  adapter discards placements/pixels and reports zero-row progress.
- **Local Clear** cancels pending parser input with CAN, writes CUP/ED, then
  replays saved continuation; over-limit pending input returns a retry error
  without touching the display.

Engine patches live in the fork and stay upstream-shaped; do not add transport
glue to the engine.

## Measuring capture

The C probes in `crates/phux-terminal/benches/c/` time stock encoding and
decoding against a separately built install prefix; see their header comments
for the command lines and arguments.

## What it does not do

- Not the multiplexer: sessions, tabs, and processes belong to the server.
- Not the wire: `phux-protocol` is pure Rust and compiles to wasm; libghostty
  glue lives in `phux-vt`.
- A client replica never answers terminal queries; the server's terminal is
  the only answerer and the replica drops replies ([engine
  adapter](../crates/phux-client-core/src/engine/ghostty.rs)).
- Does not paint chrome or decide which agent occupies a pane.
- A text-only client runs no replica: it uses `GET_SCREEN`
  ([architecture](./architecture.md#bytes-out-events-in)).
