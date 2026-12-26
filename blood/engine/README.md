# The terminal engine

What a pane's program writes goes in here, and the screen, the history, encoded keys and snapshots come
out. It speaks libghostty-vt's C interface over Blood's own terminal, `vt`, so the Rust crates link it
with `GHOSTTY_DIR` in place of libghostty. `ghostty` in a name means that interface.

| | |
|---|---|
| `abi.blood` | Pointers, records, memory and callbacks shared with C |
| `failure.blood` | What a trap in here does: the host's log and an error, not a silent success |
| `terminal/` | A terminal's life: writing, settings, callbacks, tracked places |
| `grid/` | Reading cells, and the captured frame that a client draws |
| `select/` | Words, lines and mouse gestures |
| `format/` | A screen as text, HTML or VT |
| `input/` | Keys, mouse, focus and paste as bytes |
| `kitty/` | Images |
| `snapshot/` | A whole terminal as bytes, in libghostty's format, so old and new builds of phux attach to each other |

```sh
just blood just test                # phux's tests on this engine; they judge it
(cd blood/engine && $BLOOD test)    # its own few
pdev bench blood/engine  # output, a redraw, a long history
bun tools/main.ts blood-engine DIR  # builds it and prints what GHOSTTY_DIR takes
```

Only what phux or the browser client calls is here. When a change in phux calls another function, the
link fails and names it. A static library links every wrapper of the Rust bindings that is not generic
or `#[inline]`, called or not, which only the iOS library's build shows.

phux asks for history to be packed a page at a time (`ghostty_terminal_compress`), and `vt` packs it.
What C reads directly has to be open: `grid/packed.blood` opens those pages and puts them back.

A trap loses the terminal that was in use, history and all. The pane's actor notices, puts a fresh one in
its place and has the program draw again (`actor/revive.rs` in phux-terminal). A client whose own engine
traps drops its copy at the next output and asks the server for a new one; until then that pane stands still.

## Where it runs

Every shipped build has it, and an engine that cannot be built stops the build. The browser client loads
it as `clients/phux-web/vendor/ghostty-vt.wasm`; there too a pointer in a record is 64 bits.
Two builds still have libghostty, because Blood makes no static library for them: the Android
[app](../../clients/rune/xtask/src/android.rs) and [library](../../packaging/build-mobile-ffi-android.sh), and the
[Nix package](../../nix/package.nix) on an Intel Mac. For Android it also needs API 28, and phux supports 24.

Left alone, Blood builds for processors newer than some that phux runs on. `blood-engine` asks for the
oldest, and `packaging/check-engine-baseline.sh` looks at every engine that CI builds.

## Where it differs from libghostty

For a fault of Blood's `vt` the number is its issue.

- Tab clears a pending wrap ([4392](https://github.com/anomalyco/blood/issues/4392)).
- The blank before a wide character that wrapped loses its colours and protection when that character
  is erased, overwritten or scrolled away ([4341](https://github.com/anomalyco/blood/issues/4341)).
- Images do not move with a scroll region that is not the whole screen
  ([6428](https://github.com/anomalyco/blood/issues/6428)).
- Each call from C costs about 11 ns before it does anything
  ([815](https://github.com/anomalyco/blood/issues/815)): reading a cell takes 17 ns, and 1 in libghostty. So
  phux reads text and replays through the formatter, in one call.
- Text whose background changes every few characters, in red or green alone, is three times slower than
  other text ([6252](https://github.com/anomalyco/blood/issues/6252)); mended at Blood, after our pin.
- A VT text prints its way over every soft wrap. libghostty steps over blanks there, and a replay loses the
  wrap when a line runs on into a row that begins empty or coloured. `loses_wraps` in phux-terminal mends that.

[The overview](../README.md) says which compiler builds it and how that moves.
