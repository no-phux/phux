# The engine

This folder implements libghostty-vt's own C interface on Blood's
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
  [`client/`](../client) and attaches with it. `blood-client` builds it and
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

Which compiler builds it, and how that moves to a newer one, is in [the overview](../README.md).
