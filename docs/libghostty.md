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

Both engines follow one libghostty revision. `bun tools/main.ts ghostty-pin`
checks that the Cargo lock's libghostty-rs rev resolves to the commit in
`nix/package.nix`, verifies the prebuilt
archives, and checks Zig compatibility. Build options are in
[development](./development.md#libghostty-vt).

## Snapshots

A client that attaches gets the screen, and as much history as it asks for, as
VT text. Any engine reads that, whatever its version.

An upgrade carries a terminal over whole, as a libghostty `GHOSTSNP` snapshot
with the history and Kitty images. The new server shows the screen at once and
takes the history in a part at a time. Its C ABI does not promise stable bytes,
so the new engine reads the snapshots before the old server goes. If it can't,
the terminals are carried as VT text.

## What phux adds

- **Record framing and CRC32C preflight** in
  [`snapshot_framing.rs`](../crates/phux-protocol/src/snapshot_framing.rs),
  shared by every replica; every record is checked before a
  history unit reaches the engine, so a corrupt suffix cannot partially apply.
- **PAGE lookahead.** For a PAGE without placements, phux supplies a local
  empty placement record so the stock decoder's extra header read does not
  poison at EOF. Nothing extra goes on the wire.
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
- Not the wire: `phux-protocol` is pure Rust; libghostty
  glue lives in `phux-vt`.
- A client replica never answers terminal queries; the server's terminal is
  the only answerer and the replica drops replies ([engine
  adapter](../crates/phux-client-core/src/engine/ghostty.rs)).
- Does not paint chrome or decide which agent occupies a pane.
- A text-only client runs no replica: it uses `GET_SCREEN`
  ([architecture](./architecture.md#bytes-out-events-in)).
