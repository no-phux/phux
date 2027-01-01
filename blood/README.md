# phux in Blood

The parts of phux that are written in [Blood](https://github.com/anomalyco/blood).

| Folder | What it is | How far it is |
|---|---|---|
| [`engine/`](./engine/README.md) | The terminal engine, behind libghostty's C interface | In every shipped build that Blood can make a library for |
| [`client/`](./client) | The terminal client | What `phux attach` runs; `just blood-tui-check` tries it. [`tui/`](./tui) is the program `bphux` with it alone |
| [`web/`](./web) | The client in a browser: `client/` as WebAssembly, and its page | What `phux web` gives out |
| [`phone/`](./phone) | The mobile event loop and C interface | The iOS app and Android's opt-in native workspace |
| [`desktop/`](./desktop/README.md) | The shared graphical workspace and desktop host | [`desktop/GAPS.md`](./desktop/GAPS.md) lists what is missing |
| [`voice/`](./voice) | `phux-voice`, which turns speech into text with the engine of Hex (`.config/hex.json`) | Beside the desktop app; it speaks lines of JSON |
| [`server/`](./server/README.md) | phux's server, `phuxd` | The start of it: it lets clients in and has no terminals. `just server-judge` tries it |
| [`config/`](./config) | phux's settings: every key with its default, check, help and reference; the files, and how one is written | For the server and commands in Blood; its tests compare it with what `phux config` said. `client/` still has its own |
| [`plugin/`](./plugin) | Plugins: the reader and checker of `phux-plugin.toml`, the store with its lock file, getting one from git, and what is known of each | For the server and `phux plugin`. Its Carried service has files in the program, from `carried.c` |
| [`dev/`](./dev) | What a person and CI check Blood code with, `pdev` | Takes over from `tools/src/blood` piece by piece; `pdev bench` so far |
| [`model/`](./model) | Small models of the server that try every order of steps | phux-server's tests walk each on the real code; `blood run . -- NAME > FILE` writes the graph |
| [`cli/`](./cli) | The command line: `phux ls`, `phux run` and the rest | The first commands; the Rust one ships |
| [`wire/`](./wire) | Protocol 2: every message and record, typed, to read and to write | For the server in Blood; `client/` still has its own |

## Where code goes

- Keep wire formats, terminal replicas and shared session rules in `client/`. Put terminal I/O in `client/net/`
  and cell drawing in `client/screen/`. `web/` supplies browser input and displays those cells.
- Put shared controls in `desktop/base/` and window layout and gesture routing in `desktop/app/`.
  `phone/` connects the workspace to the native hosts in [`clients/rune/`](../clients/rune/).
  The hosts handle device input, keyboard, lifecycle and platform rendering.
- `engine/` implements the terminal library's C interface. `client/` uses Blood's `vt` directly.
  Keep server test models in `model/` and development commands in `dev/`.
- `wire/made/` is written by `bun tools/main.ts blood-wire` from the protocol's schema. What no schema says, such as
  framing and limits, stands beside it by hand.

## Work on it

```sh
bun tools/main.ts install-blood ~/blood-toolchains   # the pinned compiler
export BLOOD=~/blood-toolchains/blood-COMMIT/blood

(cd blood/engine && $BLOOD test .)            # the engine's own tests
(cd blood/client && $BLOOD test .)            # the terminal client
(cd blood/model && $BLOOD test .)             # the models of the server
(cd blood/cli && $BLOOD test .)               # the command line
(cd blood/server && $BLOOD test .)            # the server
(cd blood/wire && $BLOOD test .)              # protocol 2
bun tools/main.ts blood-wire                  # its messages and records anew, after a change to the schema
bun tools/main.ts desk test .                 # the desktop app
bun tools/main.ts desk run blood/desktop/scripts/*.desk   # and by hand, as it were
bun tools/main.ts voice test .                # what turns speech into text; Linux needs cmake
bun tools/main.ts web-app check               # the client in a browser, and its page
bun tools/main.ts web-app build DIRECTORY     # PHUX_WEB_PAGE=DIRECTORY has `phux web` use it
bun tools/main.ts blood-lint                  # all of it
just blood just test                          # phux's own tests on the Blood engine
just server-judge                             # the server, by phux's own tests
just cli-judge                                # the command line, by the same tests
just blood-tui-check                          # the terminal client, by every probe and phux's own tests
```

## Ours, though Blood has a package for it

- `config/` and `client/input/layers.blood` read settings on `toml` and not by `config`: `extends` and `x-append` are phux's rules, and `config`
  forgets the line of a value.
- `cli/verb/` parses on its own and takes only single values from `cli`: people know the errors of the Rust parser by
  their words, and a command in `cli` keeps its options to itself, so no completion or tool can be made from it.

## Measure it

```sh
(cd blood/dev && $BLOOD build --dev pdev.main -o /tmp/pdev)
/tmp/pdev bench blood/client                           # drawing, finding, the palette
bun tools/main.ts desk bench app/desk_bench_tests.blood   # a window and a key
```

CI runs the first against `blood/client/bench.json`, and fails when a benchmark allocates over a tenth more than
recorded. Times are printed and stop nothing. `--save` records anew.

## Move to a newer Blood

`.config/blood-toolchain.json` pins one Blood commit for the compiler, the engine
and the terminal client. `bun tools/main.ts roll-blood` moves it to the newest commit whose CI
passed; then run `blood pkg lock` in `blood/engine` and in `blood/client`. The `blood` workflow also tests that newest commit. When phux's
tests and the terminal client's pass on it, the workflow moves the pin and both
locks and commits the browser module it built, so none is updated by hand. The
release a commit calls itself also builds it. While Blood has not published that
release, `roll-blood` and the workflow leave the pin where it is.

`bun tools/main.ts install-blood DIRECTORY` takes the compiler that the `blood` workflow built; `gh`
has to be signed in. While a run is still building it, the command waits, for half an hour at most.
Without any it stops, unless `PHUX_BUILD_BLOOD=1` tells it to build the compiler,
three minutes on 32 cores and longer on fewer. To try another commit, push its pin to
a branch of this repository and start the workflow there: the compiler is ready in about ten minutes.

The desktop app changes Blood's `ui`: `desktop/patches/` holds the changes, and `bun tools/main.ts desk-patches`
says whether they fit a commit. A test that a patch adds to a file of Blood's stands before the first test
there, not at the end, where Blood adds its own.
