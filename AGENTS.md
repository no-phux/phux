# Agent instructions

phux is a terminal multiplexer. `just --list` shows the build and test gates.

## Building on phux

To drive phux from a program, start at [Build on phux](./docs/building.md).

## Blood

`bun tools/main.ts blood-lint FILE...` lints Blood code, and every finding fails. It runs by itself after each edit
of a `.blood` file, in `desk check` and in CI. Fix the cause before the next file; see
[The desktop app](./blood/desktop/README.md#check-and-look).
