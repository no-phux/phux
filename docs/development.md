---
group: internals
order: 6
---

# Development

How to set up, build, and validate a change. [CONTRIBUTING](../CONTRIBUTING.md)
has the rules; [architecture](./architecture.md) maps the code.

## Choosing an environment

Pick one per shell. Mise (`mise.toml`) pins compilers, runtimes and gate
tools over your native toolchain. Nix (`flake.nix`) brings everything,
including browser toolchains and the SDK, and reproduces every CI lane.

```sh
mise install     # or: nix develop
just doctor      # scope: native (default), docs, core, server, integrations, web, desktop, ci
```

`bun tools/main.ts doctor <scope>` works before `just` is installed; it only
checks and prints remedies. Bun comes first: `mise install` or `nix develop`
provides the pinned one.

With direnv, `.envrc` loads Nix; an untracked `.envrc.local` containing
`export PHUX_ENV=mise` loads Mise instead. Do not activate one environment
inside the other. Mise has no `cargo-nextest`: install the
[prebuilt binary](https://nexte.st/docs/installation/pre-built-binaries/).

`just toolchain-check` fails when the version pins disagree anywhere.

## Platform packages

Mise and Nix install compilers, not the host SDK or linker. Inside Nix none
of this applies.

```sh
# Ubuntu / Debian (.cargo/config.toml links Linux GNU builds with mold)
sudo apt-get install -y git curl ca-certificates build-essential mold pkg-config xz-utils

# macOS: libghostty and the FFI need full Xcode, selected
sudo xcode-select -s /Applications/Xcode.app/Contents/Developer
brew install pkgconf
```

CI's `native setup` lane uses neither Mise nor
Nix; reproduce it with `bun tools/main.ts setup-rust native`, Zig from
`bun tools/main.ts install-zig DIRECTORY`, and `just native-smoke`.

## libghostty-vt

The terminal engine is Ghostty's C library ([libghostty in phux](./libghostty.md)).
On Linux and macOS (arm64, x86_64) the default static build links a
checksummed prebuilt `libghostty-vt.a`, so it needs no Zig. Other targets or
flavors, offline builds and failed downloads build from source with Zig
0.17.1, cached outside `target/`. `bun tools/main.ts ghostty-pin`
validates the pin and reports prebuilt coverage. `LIBGHOSTTY_VT_SYS_FROM_SOURCE=1`
forces a source build, `GHOSTTY_SOURCE_DIR` builds a local Ghostty checkout,
and `GHOSTTY_DIR` (an install prefix with `lib/` and `include/`) links a
library you built.

## Build cache (mbx)

Every `cargo` from either environment, and every `just` recipe, runs through
[mbx](https://mr-boxington.jdx.dev): one content-keyed store shared by all
worktrees, a managed `target/` symlink, and a machine-wide compiler pool.
A `cargo` outside both environments bypasses it; use `mise exec -- cargo` or
`nix develop -c cargo`.

Opt out with `PHUX_NO_MBX=1` before `nix develop`, or `mr_boxington = false`
on the Rust tool in an untracked `mise.local.toml`.
Keep crates reusable across worktrees: no compile-time checkout path in
library or test code (read `CARGO_MANIFEST_DIR` at run time); `just guards`
enforces it. Rust `E0514` means the toolchain changed under a build: check
`rustc -V` and `mbx doctor`, then `mbx clean "$PWD"`.

## Forge (developer builds)

`just build`, `build-release` and `install-dev` (and so `just
rebuild`) compile with [Forge](https://github.com/0xtlt/forge), a rustc
backend without LLVM, when `~/.forge/bin/forge` exists. It runs the Cargo on
PATH, so mbx still applies. On phux, a clean release build takes 78 s instead
of 381 s, and a warm rebuild after touching `phux-server` takes 9 s instead of
40 s. Runtime stays within a few percent of LLVM; the measurements and the
method are in [`forge-eval/RESULTS.md`](../forge-eval/RESULTS.md). Forge falls
back to LLVM by itself, crate by crate, for anything it cannot compile, and
entirely when `rust-toolchain.toml` names a rustc its plugin was not built for.
Tests, gates, CI and release packaging stay on plain Cargo.

```sh
curl -fsSL https://raw.githubusercontent.com/0xtlt/forge/main/install.sh | sh
~/.forge/bin/forge doctor
PHUX_NO_FORGE=1 just build   # one build with plain Cargo
```

Switching between Forge and Cargo in one worktree rebuilds the workspace
crates once.

## Cargo-gc

[cargo-gc](https://cargo-gc.leostera.dev/) bounds stale build artifacts in each
worktree's target directory. It runs the Cargo on PATH, including the mbx
wrapper above; it does not replace mbx's shared store or its disk budget.
It is optional, so the standard `just` gates and CI remain unchanged.

```sh
brew tap leostera/cargo-gc https://github.com/leostera/cargo-gc
brew install leostera/cargo-gc/cargo-gc
# Without Homebrew (Rust >= 1.89):
# cargo install --git https://github.com/leostera/cargo-gc --locked
cargo gc --version
just gc build --locked -p phux -p phux-mcp
just gc test --locked -p phux-protocol
just gc clippy --locked -p phux-protocol --all-targets -- -D warnings
just gc --dry-run
```

Do not use `cargo install cargo-gc`: the crates.io name is unrelated.
The default keeps eight generations, with no size cap. Keep separate target
directories for worktrees and toolchains, including rust-analyzer's checks.
To reclaim artifacts that predate tracking, run all your normal build/test/check
configurations through cargo-gc first, inspect `just gc --unused --dry-run`,
and get approval before `just gc --unused`. Do not sweep active sibling
worktrees or reach for `cargo clean` as routine maintenance.

## Pick your work area

| Area | First check |
| ---- | ----------- |
| docs | `just docs-check` |
| pure Rust | `just core-check` |
| server, TUI, CLI, FFI | `just crate-check phux-server` |
| agent integrations | `just integration-check pi` (or runtime, opencode-v2, opencode-rune, omp, claude, grok, muse, minimal) |
| browser client | `just web-check` |
| desktop and mobile app (Rune) | `just rune-check` |
| everything | `just check` |

Run `just doctor <scope>` for the area first.

## Browser client

Client work uses the committed `clients/phux-web/vendor/ghostty-vt.wasm`
and needs no Zig. It needs the Rust wasm target (`bun tools/main.ts setup-rust web`),
Node, `wasm-pack`, `binaryen`, and `wasm-bindgen-cli` at the exact version the
client manifests pin; `just doctor web` checks all of them.

```sh
cd clients/phux-web && wasm-pack build --target web --release --out-dir pkg
wasm-pack test --node
```

Browser e2e needs Chrome, a matching chromedriver, and a server:
`PHUX_DEMO_PANE=cat cargo run --locked -p phux-server --example ws_demo_server`.
`bash clients/phux-web/scripts/build-vt-wasm.sh` rebuilds the engine with the pinned Zig
(`--check` verifies the committed one).

## Rune desktop

The [desktop and mobile app](../clients/rune/README.md), code name Rune, is its own Cargo
workspace in `clients/rune`. It builds on Apple silicon macOS and on x86_64/arm64 Linux with
X11 or Wayland and a Vulkan driver (lavapipe works for tests). Debian-family
packages:

```sh
sudo apt-get install -y libfontconfig1-dev libfreetype-dev libxkbcommon-dev \
  libxkbcommon-x11-dev libwayland-dev libx11-dev libxi-dev libxcb1-dev \
  libvulkan-dev mesa-vulkan-drivers
```

Run the app against a disposable dev server on a temp socket, never the
installed one ([Develop](../clients/rune/README.md#develop)).

## Validating a change

Start narrow, then widen with the blast radius:

```sh
just crate-check phux-server      # one crate: fmt, clippy, rustdoc, tests
just test                         # cargo nextest run --workspace
just test-report --base origin/main   # every test to the end; rerun failures on main
just check --dry-run              # the lanes your diff selects against origin/main
just check --preflight            # committed mergeability only, no builds
just check                        # run those lanes: the PR bar
```

`just check` runs the lanes `ci.yml` would run for your diff, through the
same recipes; [CI](./ci.md) explains the routing. A scoped pass is not a
full pass. `just check` first simulates merging your committed branch into
`origin/main` and names conflicting paths; fetch `origin`, merge it into your
branch, and resolve them before spending time on builds. Uncommitted edits
count for routing, not for the merge simulation.

Test processes never inherit `PHUX_*`: `dev/test-env-runner.sh` strips
all but its listed knobs, so add a new test knob there.

Generated files (`just docs-gen`, `just design-gen`, the
[wire schema](./protocol.md#changing-the-wire)) are byte-compared by tests
that name their remedy. Tests read the `.cast` recordings under
`docs/assets/`; keep them there.

### Worktrees

Gate recipes refuse an agent session in the primary checkout, on `main`, or
in a worktree another live session leases (exit 3). `just worktree-release`
hands one on; `PHUX_WORKTREE_TAKEOVER=1` takes a live one over and
`PHUX_PRIMARY_CHECKOUT=1` allows a deliberate integration run.

Finished worktrees keep their build output until someone removes them.
`just worktree-prune` reports what it would reclaim from idle linked
worktrees: nothing touched for six hours, no live lease, no process inside,
not locked. `--apply` removes each clean worktree whose work has landed and
deletes its branch. Landed means its HEAD is in `origin/main`, merging it
would change nothing, or `gh` finds a merged PR containing it, so a squash
merge counts whatever the branch was called and whether it was pushed. Every
other idle worktree loses only its `target` and ignored `node_modules`.
Dirty worktrees, work that has not landed and detached checkouts are listed
for you, not removed. `--outputs-only` never removes a worktree, which suits a
scheduled job; `git worktree lock` opts a worktree out.

### Running the result

```sh
just build        # target/debug/phux and phux-mcp
just install-dev  # install them to Cargo's bin dir
just rebuild      # install, then hot-swap the dev server, keeping its sessions
```

A development build uses the `dev` profile, with its own socket, state and
server. Never replace the installed `phux` or `phux upgrade` the production
server.

On macOS, `install-dev` signs the two binaries before it installs them
(`packaging/sign-dev-macos.sh`), as `sh.phux.server.dev` and `sh.phux.mcp.dev`
with the first "Apple Development" identity in your keychain, or the one
`PHUX_DEV_CODESIGN_IDENTITY` names. macOS keys a privacy grant (Full Disk
Access, Screen Recording, Accessibility) to that signature, so a grant given
to the development server once survives every rebuild. Without an identity the
build keeps its ad hoc signature, and each rebuild loses the grants and adds a
row to System Settings.

## Plugin examples

`just extension-examples` tests the
[standalone plugin examples](./plugin-dialogue.md#standalone-examples) as
copied packages against a simulated host. It fails on a missing adapter.

```sh
just extension-examples
just extension-examples --mode basic --phux /abs/dev/phux --output /tmp/ext-basic-new
just extension-examples --mode all --phux /abs/dev/phux --rune /abs/dev/phux-rune --output /tmp/ext-full-new
```

Basic adds a real CLI install, list and toggle. Full adds private profiles
and sockets, real TUI PTYs and Rune `--realtime --script --tree --snap`:
typed reads and effects, contextual panel text, input destinations, and
multiline refusal and cancel while another client watches. Rendered Rune
output does not prove a native window or bridge. The driver never replaces
an installed phux, uses a live server, or kills by port or name.

## Release soak

`just soak-long 24h` runs the long multi-client release soak; `just
soak-long-smoke` runs it for 60 seconds. Nightly, the `soak` workflow runs
it for an hour on Linux and for half an hour each way against the previous
release; the 24-hour run stays local. The harness is
`crates/phux-server/examples/release_soak/`. Extra flags pass through:
`just soak-long 24h --clients 8 --rate 200`, and `--help` lists them.

It starts its own server in a child process with a temp socket and state
directory. That child re-execs itself with a cleared environment, so no
`PHUX_*` and no default path reaches it, and it refuses a default or
production socket. The server seeds one pane with 50,000 warm history
lines (the server keeps what the shipped 10 MiB history budget holds), a
full-screen alternate screen, and a producer that writes
`SQ<12 digits>.` tokens at 200 lines a second. Eight wire clients attach
over UDS, QUIC, `wss://` and a relay route. Every remote route runs the
routable posture even though it is dialed on loopback: TLS with the
certificate pinned and a bearer minted into the server's temp store. The
relay is an in-process production relay inside the server child, and the
server's connector holds its route; relay clients run their session end to
end with the server inside the relayed stream. `--loopback-posture` runs
the posture `phux server` keeps on localhost instead: no listener takes a
bearer, and the one WebSocket listener is plaintext `ws://`, which a local
page dials. QUIC keeps TLS with the pinned certificate, and the relay
route keeps the bearer too, since a relayed consumer is never local. The
last client, on UDS, stops reading for the stall period with a history
request outstanding. This laps the server's output ring, so it has to
recover through a tombstone and a fresh generation.

A run fails at its first violation, and nothing is retried:

- a gap, duplicate or reordering in a generation's wire `seq` or in its
  content tokens, or content that goes backwards across generations;
- a stuck resync: no live output at the fleet's front within 15 s
  (`--resync-limit`) of connecting, a tombstone, or a stall ending;
- a live client more than 10 s behind the fleet, or 10 s without output;
- a history page unanswered for 10 s, a broken page lineage, a complete
  history walk whose row count differs from the first walk's, or a history
  tombstone for a cursor the server never issued. The server may tombstone
  any cursor it issued, such as `EXPIRED` for one left unused for 30 s;
- the server exiting, or server RSS over 768 MiB or client RSS over
  512 MiB;
- an RSS trend. After warm-up (a tenth of the run, between 20 s and 30
  min), the median of the next six samples is the baseline. The trailing
  six-sample median may then grow by the larger of 50 %
  (`--rss-growth-pct`) and 64 MiB. History, the output ring and the
  per-client queues are all bounded, so steady state should be flat. The
  margin covers allocator fragmentation and the transient buffers of
  history paging, while a leak of a few MiB an hour still crosses it
  within a day.

Active clients reconnect every `--reconnect-every` (a 96th of the run,
between 10 s and 15 min). They alternate graceful `DETACH` with a dropped
link, and each reconnect first cuts a throwaway attach at one of the six
bootstrap milestones, from `HELLO_OK` to `ATTACH_READY`. Every reconnect
walks the whole history again. At the end the run checks coverage: every
transport carried output, every client saw output and walked history, active clients reconnected, the
stalled client completed a stall cycle, and every milestone was cut.

Artifacts go to `~/phux-release-soak/<stamp>/` (not `target/`, which a
`cargo clean` or build-cache GC can delete mid-run): `config.json`,
`metrics.jsonl` (RSS and front per sample), `checkpoint.json` (rewritten
every minute), `server.stderr.log`, then `success.json` or
`failure.json`. `failure.json` holds the first failure, the fleet's state
and RSS, and it is never overwritten. A failed run also keeps the server's
temp directory.

Across hosts, run `release_soak serve --dir DIR --quic 0.0.0.0:7444` on the
server host. Keep `DIR` short: a socket path must stay under 100 bytes. It
prints one JSON line with a bearer token minted into its own temp store
and its certificate pin. On the client host, run
`release_soak --connect quic://HOST:7444 --token HEX --pin PIN`. Every
client then uses QUIC. The server host logs its own RSS to
`DIR/server-rss.jsonl`, and stopping it is up to you.

Rendering clients join with flags. `--with-rune BIN` runs a `phux-rune`
binary headless (`--realtime`, a 1100x720 window) on the server's socket,
with its own home and preferences and no `PHUX_*`. `--with-rune-phone` adds
a second window in the phone form at 393x852, which is the core the iOS app
shares. On Linux a software Vulkan works: set `VK_DRIVER_FILES` to
lavapipe's ICD. The windows draw at 20 fps and scale 1, which still shows
every producer write; on lavapipe they take about 1 and 0.35 cores. A
pane keeps at most eight native history cuts and a viewer past that waits
for a slot, so rendering clients join on top of the eight wire clients and
overfill the pane, the way a phone, a desktop, a browser and agents share one. `--with-browser` runs `clients/phux-web/tests/e2e_soak.rs`
in headless Chrome through `wasm-pack test` (`CHROME` and `CHROMEDRIVER`
choose the binaries, as in `nix develop .#browser`). The page connects the
way the shipped one does. By default it attaches over `wss://`, offering
the bearer on the upgrade (never in the URL); with `--loopback-posture` it
attaches over plaintext `ws://` with no bearer. Chrome trusts only the
server's key (`--ignore-certificate-errors-spki-list`). The wire fleet's
routes are unchanged. Both attach to the soak session and stay attached. The browser
takes the fleet's 200x60. Rune's windows are smaller, so under the
default `smallest` policy the pane shrinks to theirs. The producer's
cursor-addressed rows then clamp to the last row, and the wire fleet,
which reads bytes, is unaffected.

A rendering client cannot see byte gaps, so it reports what it shows:
the newest `SQ` token on screen and when it last grew. Rune writes this to
`RUNE_SOAK_JSON` every second, and the browser prints a `phux-soak` line.
A participant fails the run when it exits, when it shows nothing within
10 minutes (a cold browser compiles its test first), or when the token on
screen goes backwards. It also fails when the token stalls for 10 s, lags
the fleet's front of 10 s earlier, or the report stops changing. Memory
fails over 1 GiB or on the RSS trend above: Rune's RSS, and for the
browser its wasm memory plus JS heap. Each participant's output and
reports land in the artifacts (`rune.log`, `rune.json`, `browser.log`),
and `metrics.jsonl` and `checkpoint.json` carry their state.

## Performance

`just perf-icount` counts instructions with callgrind over fixed hot paths and
fails the `rust icount` lane when a count rises more than five percent over
`benchmarks/icount-baseline.json`. Run it inside `nix develop` on x86_64;
other platforms' counts are not comparable. To accept a new baseline, run
`just perf-icount --update`, commit the file with the change that justifies
it, and add a `Perf-Baseline: update` commit trailer or the `perf-baseline`
PR label. CI reads the label from the event, so add it before `ci` runs.

Build observability: `just timings -p phux` (one package's Cargo timeline;
compare like with like), `just dep-stats` (the whole lock graph;
`cargo tree --locked -p phux-mcp -e normal,build` for one build),
`just complexity`, `just llvm-lines`, `just bloat`. At run time: `phux perf`, `phux perf trace` and
`phux perf alloc` ([CLI reference](./reference/cli.md)). A new hot path needs
only a `phux_perf` histogram to appear in reports and traces.
