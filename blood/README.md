# phux in Blood

The parts of phux that are written in [Blood](https://github.com/anomalyco/blood).

| Folder | What it is | How far it is |
|---|---|---|
| [`ghostty/`](./ghostty/README.md) | The terminal engine, behind libghostty's C interface | In every shipped build that Blood can make a library for |
| [`client/`](./client) | The terminal client, `bphux` | [`parity/`](./parity/README.md), measured against the Rust one |
| [`desktop/`](./desktop/README.md) | The desktop app | [`desktop/GAPS.md`](./desktop/GAPS.md) lists what is missing |
| [`parity/`](./parity/README.md) | What the Rust client does, and which of it the Blood one does | |
| [`bench/`](./bench) | Speed against libghostty, natively and in a browser | |
| [`engine/`](./engine), [`model/`](./model) | A small C interface, and a model of output fencing, both from the evaluation | |

[Why Blood, and for what](./EVALUATION.md) is the evaluation of 2026-12-22 that this began with.

## Work on it

```sh
bun tools/main.ts install-blood ~/blood-toolchains   # the pinned compiler
export BLOOD=~/blood-toolchains/blood-COMMIT/blood

(cd blood/client && $BLOOD test .)            # the terminal client
bun tools/main.ts desk test .                 # the desktop app
bun tools/main.ts desk run blood/desktop/scripts/*.desk   # and by hand, as it were
bun tools/main.ts blood-lint                  # all of it
just blood just test                          # phux's own tests on the Blood engine
just blood-tui-check                          # the terminal client against the Rust one
```

## Measure it

```sh
(cd blood/client && $BLOOD bench .)                       # drawing, finding, the palette
bun tools/main.ts desk bench app/desk_bench_tests.blood   # a window and a key
GHOSTTY=/path/to/libghostty blood/bench/run.sh OUT        # the engine against libghostty, about 20 s
```

`GHOSTTY` holds the `include/` and `lib/` of the libghostty that phux pins. `bench --save` and
`--compare` say whether a change made something slower. Keep the machine quiet meanwhile.

`blood/bench/live.py` attaches the client to a throwaway server and compares its screen with
`phux snapshot`; it types into the session and resizes it. `bench/wasm/` holds the browser module and its
Node race; building it needs `wasm-ld`. `engine/host.rs` is the Rust side of `engine/`: build that with
`--emit staticlib` and link it with `rustc`.

## Move to a newer Blood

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

The desktop app changes Blood's `ui`: `desktop/patches/` holds the changes, and `bun tools/main.ts desk-patches`
says whether they fit a commit. A test that a patch adds to a file of Blood's stands before the first test
there, not at the end, where Blood adds its own.
