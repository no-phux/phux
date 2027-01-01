# The terminal engine

What a pane's program writes goes in here, and the screen, the history, encoded keys and snapshots come
out. It works on Blood's own terminal, `vt`, and adds what libghostty does otherwise or more of. The
server in Blood uses it as it is (`blood/terminal`). `c/` is a package of its own: it speaks
libghostty-vt's C interface on top of this one, so the Rust crates link it with `GHOSTTY_DIR` in place of
libghostty. `ghostty` in a name means that interface. It goes when the Rust does.

| | |
|---|---|
| `terminal/` | A terminal's life: writing, settings, tracked places. `advance` stops at each thing a host has to do |
| `grid/` | Reading cells, and history that is packed |
| `format/` | A screen as text, HTML or VT |
| `input/` | Keys, mouse, focus and paste as bytes |
| `kitty/` | Images |
| `snapshot/` | A whole terminal as bytes, in libghostty's format, so old and new builds of phux attach to each other |
| `c/` | The C interface: pointers, memory and callbacks, the frame that a client draws, and selections |

```sh
just blood just test                # phux's tests on this engine; they judge it
(cd blood/engine && $BLOOD test)    # its own few, and those of `c/`
pdev bench blood/engine  # output, a redraw, a long history
bun tools/main.ts blood-engine DIR  # builds it and prints what GHOSTTY_DIR takes
```

Only what phux calls is in `c/`. When a change in phux calls another function, the
link fails and names it. A static library links every wrapper of the Rust bindings that is not generic
or `#[inline]`, called or not, which only the iOS library's build shows.

phux asks for history to be packed a page at a time (`ghostty_terminal_compress`), and `vt` packs it.
What C reads directly has to be open: `grid/packed.blood` opens those pages and puts them back.

## Where it runs

Every shipped build has it, and an engine that cannot be built stops the build.
Two builds still have libghostty, because Blood makes no static library for them: the Android
[app](../../clients/rune/xtask/src/android.rs), and the [Nix package](../../nix/package.nix) on an Intel Mac. For Android it also needs API 28, and phux supports 24.

Left alone, Blood builds for processors newer than some that phux runs on. `blood-engine` asks for the
oldest, and `packaging/check-engine-baseline.sh` looks at every engine that CI builds.

## Where it differs from libghostty

For a fault of Blood's `vt` the number is its issue.

- The blank before a wide character that wrapped loses its colours and protection when that character
  is erased, overwritten or scrolled away ([4341](https://github.com/anomalyco/blood/issues/4341)).
- Images do not move with a scroll region that is not the whole screen
  ([6428](https://github.com/anomalyco/blood/issues/6428)).
- Each call from C costs about 11 ns before it does anything
  ([815](https://github.com/anomalyco/blood/issues/815)): reading a cell takes 17 ns, and 1 in libghostty. So
  phux reads text and replays through the formatter, in one call.
- A VT text prints its way over every soft wrap. libghostty steps over blanks there, and a replay loses the
  wrap when a line runs on into a row that begins empty or coloured. `loses_wraps` in phux-terminal mends that.

[The overview](../README.md) says which compiler builds it and how that moves.

Search in all panes (`SEARCH`) reads rows as text and does not use `vt`'s own search: that one goes from the oldest
line to the newest, keeps its place in the terminal, folds only A to Z, and does not give the text of the line.
