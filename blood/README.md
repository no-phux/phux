# phux in Blood

An evaluation of rewriting phux in [Blood](https://github.com/anomalyco/blood),
measured on 2026-12-22 with Blood v0.0.19 and phux 0.187.0. Existing Rust counts
for nothing here: the question is what phux should be made of, not what is
cheap to keep.

## Answer

**Blood should own everything between the program's bytes and the pixels. Rust
should keep the locks and the keys.** In order:

| # | Replace | With | Why it ranks here | Gate |
|---|---|---|---|---|
| 1 | libghostty, in the server and every client | Blood `vt` | Best evidence: matches libghostty on ordinary output, 2.5× faster on TUI redraws, hosts cleanly inside Rust | Snapshots, Kitty graphics, the bugs below |
| 2 | `phux-web` (Rust wasm + ghostty wasm + glue between them) | One Blood module | Two wasm modules with separate memories become one; the engine is faster and smaller there too | #1, and `ui/terminal` building for wasm |
| 3 | The TUI (`phux-tui`, 70k lines) | Blood `tui` + `vt` on the client in this folder | The client already works against a real server | A multi-pane session kernel |
| 4 | The desktop and mobile app (`clients/rune`, 156k lines) | Blood `ui`, starting from its `bterm` app | The largest prize: one UI stack, and `bterm` is already a tabbed, split GPU terminal | Tray, file drop, updater, Linux text input and accessibility do not exist in Blood |
| 5 | Server state and ordering rules (`phux-core::apply`, output fencing) | Blood models first, then the code | Blood can check every ordering, not a sample of them | A compatible snapshot and journal format |
| 6 | Server I/O shell | Blood reactor | Only worth it once 1 and 5 are in | Hot upgrade and process adoption, below |

**Never move:** pairing, credentials, TLS and QUIC, iroh, release-signature
checks. Blood's own security notes call its crypto unaudited and say not to use
it in production. A bug there costs trust, and users would notice no gain.

**Not worth moving:** `tools/` (TypeScript), the plugins, and most of the CLI.
Nothing there is slow or fragile in a way Blood fixes.

**Status: 1 and 2 are being built on the `BLOOD` branch.** See
[The engine](#the-engine). The rest of this document is the evaluation as it was
measured on 2026-12-22, before that work began.

## The engine

[`ghostty/`](./ghostty) implements libghostty-vt's own C interface on Blood's
`vt` package. phux links it by pointing `GHOSTTY_DIR` at it, so no phux code
changes, and phux's own tests decide when it is done. The browser client runs
the same source as `clients/phux-web/vendor/ghostty-vt.wasm`: 1,153 KB (444 KB
gzipped) where libghostty's was 1,429 KB (434 KB). The client around it is still
Rust in a module of its own.

- `stubs.blood` is generated and lists the calls not written yet. Each answers
  "unsupported".
- What ships links it, and an engine that cannot be built stops the build:

  | Build | Engine | Where |
  |---|---|---|
  | Command line: Linux, macOS | Blood | `packaging/build-release-binaries.sh` |
  | Desktop app: Linux, macOS | Blood | `cargo xtask package`, and `rune-host` for its tests |
  | iOS app | Blood | `cargo xtask ios build` |
  | App library for Apple systems | Blood | `packaging/build-mobile-ffi-xcframework.sh` |
  | Nix package | Blood | `nix/blood-engine.nix` |
  | Nix package on an Intel Mac | libghostty | `nix/package.nix` |
  | Android app and app library | libghostty | `cargo xtask android build`, `packaging/build-mobile-ffi-android.sh` |

  Not run yet: the macOS and iOS app builds (`rune-macos.yml`), and the whole Nix
  package (`nix-package.yml`), of which only the arm64 Linux engine was built.
- The `blood` channel's phux also carries the terminal client in
  [`client/`](./client) and attaches with it. `blood-client` builds it and
  `blood-packed` installs a packed archive and looks at which UI runs. The other
  channels leave it out.
- Android stays because Blood makes no static library for it
  (`--staticlib is supported for arm64 Apple and Linux ELF targets only`), does not
  know x86_64 Android at all, and needs API 28 where phux supports 24. An Intel
  Mac also has no static library. Windows has no engine to replace: phux builds
  only its engine-free client library there, and people run the Linux build in WSL.
  Blood would need a static library there too.
- phux's whole test pool passes on this engine. CI runs it on arm64 and x86_64,
  and any failure stops the build.
- Left alone, Blood builds for AVX2 on x86-64 and ARMv8.2 on Linux arm64, and a
  program built so dies on an older processor, such as a Raspberry Pi 4's.
  `blood-engine` asks for the oldest ones instead, and `ghostty/baseline.sh`
  looks for newer instructions in every engine CI builds.
- `ghostty/nulls.sh` calls every entry point of an engine with the nulls the header
  allows, because a trap in one answers zero, which reads as success.
- Snapshots use libghostty's wire format, so old and new builds of phux can
  attach to each other.
- Blood passes C structs by pointer on every processor, and holds pointers in 64
  bits even in wasm. `byvalue.*` and `word.*` are the per-processor corrections.

```sh
just blood just build          # any build or test command, on this engine
just blood just test

# The engine alone; the second argument is a Blood target, such as ios-arm64.
export GHOSTTY_DIR="$(bun tools/main.ts blood-engine ~/blood-toolchains)"

# Long sessions through snapshots and resizes against what libghostty made of them; half a minute.
blood/ghostty/suites.sh OUT history

# Random input on two engines, every cell compared. Both are shared libraries.
python3 blood/ghostty/diff.py OURS.dylib LIBGHOSTTY.dylib 3000
```

`.config/blood-toolchain.json` pins one Blood commit for the compiler, the engine
and the terminal client. `bun tools/main.ts roll-blood` moves it to the newest commit whose CI
passed; then run `blood pkg lock` in `blood/ghostty` and in `blood/client`. The `blood` workflow also tests that newest commit. When phux's
tests and the terminal client's pass on it, the workflow moves the pin and both
locks and commits the browser module it built, so none is updated by hand. The
release a commit calls itself also builds it. While Blood has not published that
release, `roll-blood` and the workflow leave the pin where it is.

`bun tools/main.ts install-blood DIRECTORY` takes the compiler that the `blood` workflow built; `gh`
has to be signed in. While a run is still building it, the command waits, for half an hour at most.
Without any it stops, unless `PHUX_BUILD_BLOOD=1` tells it to build the compiler,
which can take over an hour. To try another commit, push its pin to
a branch of this repository and start the workflow there: the compiler is ready in about ten minutes.

Known differences from libghostty that remain: Tab clears a pending wrap, and the
blank before a wrapped wide character loses its colours and its protection when
that character is erased, overwritten or scrolled away. The terminal client uses
`vt` without the corrections in `ghostty/`, so there plain erases also take what
`ESC V` protects. Images do not move with a partial scroll region.
Reading one cell through the C interface takes about 20 ns where libghostty
takes about 5. Text whose background changes on every few characters, in red or
green alone, is about six times slower, because Blood's style hash barely uses
the background; pictures drawn with coloured blocks are not affected and are
faster.

Five differences are libghostty's faults, and stay. A line that scrolled out of a
scroll region leaves its wrap behind, and so does an erased row, so a resize joins
lines that were apart. A full page can lose the link of the text being written.
The blank before a wide character that wrapped loses its colours in a resize.
When a window gets narrower at a bash prompt that Ghostty's integration marks, the
top line can scroll into the history though there are empty rows below.

Known bug in the Rust terminal client that the Blood one copies, so that their
screens can be compared: a status-bar button ignores its own `style`. The
shipped config asks for a dim `+ session`, and both draw it bold in the
default colour. Fix both together: `style` is split off as an option common to
every widget before the button reads it.

## What was built and measured

Everything in this table was run. The rest of the document says where a claim
comes from reading only.

| Question | Result |
|---|---|
| Can a Blood program be a phux client? | Yes. [`client/`](./client) is about 380 lines with no Rust and no libghostty. It does the handshake, attaches, keeps a replica and types keys. |
| Does it show the right screen? | 40 of 40 live screens match `phux snapshot` as text, at four sizes, including wide text, the alternate screen, scroll regions and `man`. |
| Is its input right? | Attach and typed letters match bytes recorded from phux's own TUI. |
| Does the engine keep history through resizes? | 1,000 of 1,000 shell-like histories match libghostty in every row and the cursor, at 80, 50, 120 and 80 columns, in both grapheme modes. |
| Does it match cell by cell (text, colour, flags)? | Ordinary output: 2,746 of 3,000 fuzz cases, or 2,948 once explicit `0` counts are set aside. Rare and malformed input: 1,730, or 1,830. |
| Can Rust own a Blood engine? | Yes. [`engine/`](./engine) is a 53-line C ABI. 3,200 terminals from Rust left memory flat (16.2 to 16.6 MiB), four threads worked, and freed or made-up handles were refused. |
| Does it build for what phux ships? | macOS 11+, iOS, iOS simulator, Linux x86_64 and arm64: yes, as static libraries. Android arm64: only as a shared library. **Android x86_64 and static Intel Mac: refused.** Only the macOS build was run. |
| Can Blood prove a phux rule? | Yes, for a model of it. [`model/`](./model) covers output fencing: 18 states, 34 transitions, no stale output. |

### Speed

MiB/s at 200×60, best of several passes, in three separate rounds. The machine
was busy (load 27 to 52 on 14 cores), so read ratios, not absolutes.

| Input | Blood | libghostty | Reading |
|---|---|---|---|
| TUI redraws | 298, 303, 307 | 117, 122, 123 | 2.5× faster |
| `git log -p` in colour | 517, 494, 418 | 357, 344, 262 | about 1.5× faster |
| Heavy styling | 315, 333, 204 | 216, 218, 221 | mixed |
| Unicode | 343, 409, 299 | 364, 349, 341 | about even |
| Plain ASCII | 1343, 1026, 1021 | 1156, 1127, 1120 | about even |

This is engine speed. phux's own flood test is bounded by more than the engine,
so users may not feel it. In 256-byte writes from Rust the TUI rate drops from
341 to 192 MiB/s.

In Node, both as wasm, Blood is ahead on every input: 1192 vs 614 (ASCII), 253
vs 142 (styling), 297 vs 255 (Unicode), 218 vs 86 (TUI), 542 vs 229 (`git log`).
A Blood module with the calls a browser client needs is 1,045 KB (364 KB
gzipped). phux's `ghostty-vt.wasm` is 1,429 KB (434 KB). The call lists are close
but not identical.

### Where the engines disagreed

The engine above corrects 1 and 4. Blood has corrected 2 and 3 since.

1. Explicit `0` counts (`CSI 0 S`, `CSI 0 M` and similar): Blood acts as if it
   were 1, libghostty as 0. Most ordinary-output differences are this. Which one
   xterm agrees with was not checked.
2. Selective erase (`CSI ? J`, `CSI ? K`): Blood appears not to implement it.
3. Erase with left and right margins on: Blood does not erase outside them. This
   looks like a Blood bug.
4. Grapheme clustering (mode 2027) is on by default in Blood and off in
   libghostty. A replacement must turn it off when it creates a terminal, or
   emoji widths change under every program.
5. Smaller ones: DEL, a lone regional indicator's width, the background of a
   wide-character wrap spacer, and a few last-column cases.

No input crashed or trapped either engine in 6,000 fuzz cases each.

**Not tested:** Kitty graphics, search, selection, mouse encoding, query replies,
Linux and mobile at run time, or anything on a real phux user's day.

### What the model shows

`reserve_pump` in `crates/phux-server/src/state/resource_table/pumps.rs` keeps
every old output fence so "a third admission cannot bypass a first admission
still draining". The model finds no way to break that rule. Then it plants two
plausible shortcuts, waiting only for the previous generation and treating an
abort request as finished, and catches both. The first needs exactly three
attaches to fail, which is the case the comment warns about and a test written
by hand would easily miss.

It checks a model written from the Rust, not the Rust itself. Blood can also
check a model against its implementation, but only when that is in Blood. That is
the real argument for #5.

## The plan

Each stage ships on its own and has a reason to stop.

1. **Shadow engine.** Put `engine/` behind phux's engine trait as an opt-in
   build. Developer servers feed both engines and log the first differing cell.
   Report the disagreements above. *Stop if* a week of real use still finds new
   differences, or Blood breaks the API twice.
2. **Native snapshot.** phux's fast attach sends libghostty's own snapshot
   format, which Blood cannot read. Either write a decoder or define a phux
   format both engines produce. Define our own: it ends the coupling that makes
   an engine change a protocol change. *Stop if* attach gets slower.
3. **Browser on Blood.** Replace both wasm modules with one. It is the easiest
   client to roll back, since a deploy undoes it. *Stop if* the page gets larger
   or the terminal code will not build for wasm.
4. **TUI on Blood.** [`parity/`](./parity) measures how far it is. Grow `client/` into panes, status bar and keymaps, and ship
   it beside the Rust one. *Stop if* it cannot pass the existing end-to-end suite.
5. **Drop libghostty.** With 1 to 4 done, delete `phux-vt`, the Zig toolchain, the
   prebuilt engine archives and the wasm build scripts.
6. **App on Blood.** Only when Blood has a tray, file drop and Linux text input,
   or phux decides to write them. Start desktop-only; phones last.
7. **Server core, then server.** Move `phux-core::apply` with its model, then the
   I/O shell around it.

Until 5, every stage can be removed by deleting a build option.

## Why not the whole server first

These come from reading both codebases. None was tried.

- Hot upgrade replaces the server while programs keep running. It passes open
  terminals to the new process, and Blood's `pty` cannot adopt one.
- Blood learns that a child exited only by polling. phux reacts to it.
- On macOS, Blood cannot say which process is on the other end of a socket.
- Blood's SQLite refuses some statements phux uses, such as `VACUUM INTO`. Its
  TLS has no client certificates, and there is no iroh.
- Upgrade blobs, the organization store and the work store have frozen formats
  that a new server must read exactly.

What Blood would improve there is real: deterministic time (77 of the 92 server
test files that sleep use the real clock) and exhaustive ordering checks.

## Problems found in Blood

Not reported upstream.

- The installer fails at its last step when GNU `mv` is first on `PATH` on macOS
  (`mv: invalid option -- 'h'`). The toolchain itself installs.
- Two builds of one project at once fail with "source was superseded by a newer
  owner".

Compiler errors were good: each of my mistakes named the line and usually the fix.

## Run it

```sh
export BLOOD=/path/to/blood          # v0.0.20
export GHOSTTY=/path/to/libghostty   # include/ and lib/, the build phux pins

blood/bench/run.sh /tmp/blood-out                 # engine comparison, about 20 s
(cd blood/client && $BLOOD test && $BLOOD build bphux.main --release -o /tmp/bphux)
(cd blood/model && $BLOOD test)

# Attach to a throwaway server. This types into the session and resizes it.
/tmp/bphux SOCKET SESSION 80x24 300 'ls
'
blood/bench/live.py /tmp/bphux /path/to/phux SOCKET SESSION 40
```

`engine/host.rs` is the Rust side: build `engine/` with `--emit staticlib` and
link it with `rustc`. `bench/wasm/` holds the browser module and its Node race;
building it needs `wasm-ld`.
