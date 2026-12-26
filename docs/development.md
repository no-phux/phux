---
group: internals
order: 6
---

# Development

Set up a development environment, build phux and check your changes.

[Contributing](../CONTRIBUTING.md) · [Architecture](./architecture.md)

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

### Run guards without installing Nix

CI uses [jdix](https://github.com/jdx/jdix) for guards and agent integrations.
From the repo root with the pinned Bun on PATH, run:

```sh
mise exec github:jdx/jdix@1.1.0 -- jdix x --no-build \
  .#actionlint .#shellcheck .#just .#nodejs_26 .#python3 .#jq .#minisign -- just guards
```

For integrations, keep Node 26.15.1 or newer, npm and Bun on PATH and run:

```sh
mise exec github:jdx/jdix@1.1.0 -- jdix x --no-build .#just -- just agent-integrations-check
```

These commands use `flake.lock` and jdix's private store. A cache miss stops
the command. Warnings about ignored Cachix settings are expected; these tools
come from the default NixOS cache. Full dev shells still use Nix: jdix 1.1.0
lacks macOS dev shells and requires Bubblewrap with user namespaces on Linux.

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

CI's `native setup` lane uses neither Mise nor Nix; reproduce it with
`bun tools/main.ts setup-rust native`, Zig from
`bun tools/main.ts install-zig DIRECTORY`, and `just native-smoke`.

## libghostty-vt

The terminal engine is Ghostty's C library
([libghostty in phux](./libghostty.md)). On Linux and macOS (arm64, x86_64),
the default static build links a checksummed prebuilt `libghostty-vt.a`, so it
needs no Zig. Other targets or flavors, offline builds and failed downloads
build from source with Zig 0.17.1, cached outside `target/`.
`bun tools/main.ts ghostty-pin` validates the pin and reports prebuilt
coverage. `LIBGHOSTTY_VT_SYS_FROM_SOURCE=1` forces a source build,
`GHOSTTY_SOURCE_DIR` builds a local Ghostty checkout, and `GHOSTTY_DIR` (an
install prefix with `lib/` and `include/`) links a library you built.

## Build cache (mbx)

```text
just / cargo ──► mbx (one content-keyed store shared by all worktrees,
                  managed target/ symlink, machine-wide compiler pool)
                    ├─ Forge: optional LLVM-free rustc backend for dev builds
                    └─ cargo-gc: optional per-worktree target generations
```

Every `cargo` from either environment, and every `just` recipe, runs through
[mbx](https://mr-boxington.jdx.dev). A `cargo` outside both environments
bypasses it; use `mise exec -- cargo` or `nix develop -c cargo`. Opt out with
`PHUX_NO_MBX=1` before `nix develop`, or `mr_boxington = false` on the Rust
tool in an untracked `mise.local.toml`.

Keep crates reusable across worktrees: no compile-time checkout path in
library or test code (read `CARGO_MANIFEST_DIR` at run time); `just guards`
enforces it. Rust `E0514` means the toolchain changed under a build: check
`rustc -V` and `mbx doctor`, then `mbx clean "$PWD"`.

## Forge (developer builds)

`just build`, `build-release` and `install-dev` (and so `just rebuild`)
compile with [Forge](https://github.com/0xtlt/forge), a rustc backend without
LLVM, when `~/.forge/bin/forge` exists. It runs the Cargo on PATH, so mbx
still applies. Clean release builds run about five times faster, with runtime
within a few percent of LLVM; measurements and method are in
[`forge-eval/RESULTS.md`](../forge-eval/RESULTS.md). Forge falls back to LLVM
by itself, crate by crate, for anything it cannot compile, and entirely when
`rust-toolchain.toml` names a rustc its plugin was not built for. Tests,
gates, CI and release packaging stay on plain Cargo.

```sh
curl -fsSL https://raw.githubusercontent.com/0xtlt/forge/main/install.sh | sh
~/.forge/bin/forge doctor
PHUX_NO_FORGE=1 just build   # one build with plain Cargo
```

Switching between Forge and Cargo in one worktree rebuilds the workspace
crates once.

## Cargo-gc

[cargo-gc](https://cargo-gc.leostera.dev/) bounds stale build artifacts in
each worktree's target directory. It runs the Cargo on PATH, including the
mbx wrapper above; it does not replace mbx's shared store or its disk budget.
It is optional, so the standard `just` gates and CI remain unchanged.

```sh
brew tap leostera/cargo-gc https://github.com/leostera/cargo-gc
brew install leostera/cargo-gc/cargo-gc
# Without Homebrew (Rust >= 1.89):
# cargo install --git https://github.com/leostera/cargo-gc --locked
cargo gc --version
just gc build --locked -p phux
just gc test --locked -p phux-protocol
just gc clippy --locked -p phux-protocol --all-targets -- -D warnings
just gc --dry-run
```

Do not use `cargo install cargo-gc`: the crates.io name is unrelated. The
default keeps eight generations, with no size cap. Keep separate target
directories for worktrees and toolchains, including rust-analyzer's checks.
To reclaim artifacts that predate tracking, run all normal build/test/check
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
| one real agent, with no login (Linux, `bwrap`) | `just agent-real claude` (or codex, grok, opencode, pi, omp) |
| browser client | `just web-check` |
| desktop and mobile app (Rune) | `just rune-check` |
| everything | `just check` |

Run `just doctor <scope>` for the area first.

## Browser client

Client work uses the committed `clients/phux-web/vendor/ghostty-vt.wasm`
and needs no engine compiler. It needs the Rust wasm target
(`bun tools/main.ts setup-rust web`), Node, `wasm-pack`, `binaryen`, and
`wasm-bindgen-cli` at the exact version the client manifests pin;
`just doctor web` checks all of them.

```sh
cd clients/phux-web && wasm-pack build --target web --release --out-dir pkg
wasm-pack test --node
```

Browser e2e needs Chrome, a matching chromedriver, and a server:
`PHUX_DEMO_PANE=cat cargo run --locked -p phux-server --example ws_demo_server`.
The engine is built from [blood/engine](../blood/engine/README.md). The `blood`
workflow rebuilds and commits it. To build it yourself, set `BLOOD` to the
compiler and run `bash clients/phux-web/scripts/build-vt-wasm.sh`.

## Rune desktop

The [desktop and mobile app](../clients/rune/README.md), code name Rune, is
its own Cargo workspace in `clients/rune`. It builds on Apple silicon macOS
and on x86_64/arm64 Linux with X11 or Wayland and a Vulkan driver (lavapipe
works for tests). Debian-family packages:

```sh
sudo apt-get install -y libfontconfig1-dev libfreetype-dev libxkbcommon-dev \
  libxkbcommon-x11-dev libwayland-dev libx11-dev libxi-dev libxcb1-dev \
  libvulkan-dev mesa-vulkan-drivers
```

Run the app against a disposable dev server on a temp socket, never the
installed one ([Develop](../clients/rune/README.md#develop)).

## Validating a change

Start with the affected crate. Preview the [CI checks](./ci.md) before running them.

```sh
just crate-check phux-server      # one crate: fmt, clippy, rustdoc, tests
just test                         # cargo nextest run --workspace
just test-report --base origin/main   # every test to the end; rerun failures on main
just check --dry-run              # the lanes your diff selects against origin/main
just check --preflight            # committed mergeability only, no builds
just check                        # run those lanes: the PR bar
```

`just check` simulates merging committed changes into `origin/main`.
It includes uncommitted edits when choosing which checks to run.

Test processes never inherit `PHUX_*`: `dev/test-env-runner.sh` strips all
but its listed knobs, so add a new test knob there.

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
for you, not removed. `--outputs-only` never removes a worktree, which suits
a scheduled job; `git worktree lock` opts a worktree out.

### Running the result

```sh
just build        # target/debug/phux
just install-dev  # install it to Cargo's bin dir
just rebuild      # install, then hot-swap the dev server, keeping its sessions
```

A development build uses the `dev` profile, with its own socket, state and
server. Never replace the installed `phux` or `phux upgrade` the production
server.

On macOS, `install-dev` signs the binary before it installs it
(`packaging/sign-dev-macos.sh`), as `sh.phux.server.dev` with the first "Apple Development" identity in your keychain, or the one
`PHUX_DEV_CODESIGN_IDENTITY` names. macOS keys a privacy grant (Full Disk
Access, Screen Recording, Accessibility) to that signature, so a grant given
to the development server once survives every rebuild. Without an identity
the build keeps its ad hoc signature, and each rebuild loses the grants and
adds a row to System Settings.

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

```sh
just soak-long-smoke
just soak-long 24h --clients 8 --rate 200
```

The [harness](../crates/phux-server/examples/release_soak/) starts an isolated
server with temporary state. See [nightly runs](../.github/workflows/soak.yml)
for cross-version coverage.

```text
numbered output → test server ┬─ Unix socket, QUIC, WSS, relay → check byte order
                              ├─ stalled reader → resync and walk history
                              └─ optional app and browser → check visible progress
```

Clients drop connections, detach cleanly and interrupt attachment at different
stages. Each reconnect reads the history again. The run stops at the first gap,
duplicate, stalled client, invalid history, memory breach or unexpected exit.
It also fails if any required route or recovery path went untested.

| Add to `just soak-long 24h` | What it tests |
| --- | --- |
| `--with-rune BIN` | Headless desktop app. On Linux, point `VK_DRIVER_FILES` at lavapipe's ICD for software Vulkan. |
| `--with-rune-phone` | Adds the phone layout to the desktop run. |
| `--with-browser` | Headless Chrome via `wasm-pack test`. Set `CHROME` and `CHROMEDRIVER` or use `nix develop .#browser`. |
| `--loopback-posture` | Local plaintext WebSocket without a bearer. QUIC keeps pinned TLS; the relay still requires a bearer. |

Inspect `~/phux-release-soak/<stamp>/`. Start with `failure.json` or
`success.json`, then compare `config.json`, `checkpoint.json` and
`metrics.jsonl` with the server and client logs. Failed runs retain the
server's temporary directory. Rendering clients report the newest visible
`SQ` token so you can distinguish a frozen display from a stalled stream.

`just soak-two 60` is the hour for a 2.0 server: 60 terminals, clients that come
and go, and eight upgrades. It fails when memory, open files, threads, files on
disk or the time of a key rise.

**Across hosts:** use an isolated test network. The server listens on all
interfaces and prints a secret token and certificate pin. Keep `DIR` short
enough for a Unix socket path under 100 bytes.

```sh
# Server
release_soak serve --dir DIR --quic 0.0.0.0:7444
# Client: substitute the test host, token and pin
release_soak --connect quic://HOST:7444 --token HEX --pin PIN
```

This tests QUIC only. Check `DIR/server-rss.jsonl` on the server and stop
the server when the run finishes.

## Performance

`just perf-icount` counts instructions with callgrind over fixed hot paths and
fails the `rust icount` lane when a count rises more than five percent over
`benchmarks/icount-baseline.json`. Run it inside `nix develop` on x86_64;
other platforms' counts are not comparable. To accept a new baseline, run
`just perf-icount --update`, commit the file with the change that justifies
it, and add a `Perf-Baseline: update` commit trailer or the `perf-baseline`
PR label. CI reads the label from the event, so add it before `ci` runs.

Typing is measured on two paths, never averaged: the server writes plain text
to the pane where it reads it, and queues every other key through three
threads (Enter, Ctrl keys, and all keys once a program turns on the Kitty
keyboard protocol).

| What | How |
| --- | --- |
| Instructions per key and per output chunk | `key_inline`, `key_queued` and `output_forward` in `just perf-icount` |
| The same on a 2.0 server, a picture for 20 viewers, lists of 200 blocks and a change among them, for the owner and for a guest with eight narrow grants | `key2`, `output2`, `picture2`, `sessions2`, `session2` and `commit2` in `just perf-icount` |
| State locks, allocations and thread handoffs per key | `crates/phux-server/tests/key_path.rs`: exact, and changed only on purpose |
| Time between hops of a real server | `python3 benchmarks/echo_hops.py gate BEFORE AFTER`, two release builds on a quiet machine |
| A live server | `echo.inline` and `echo.server` in `phux perf` |

`gate` runs `BEFORE` against itself to learn the noise first. Add
`--slow-after` with the same build twice to see it fail.

Build observability: `just timings -p phux` (one package's Cargo timeline;
compare like with like), `just dep-stats` (the whole lock graph;
`cargo tree --locked -p phux -e normal,build` for one build),
`just complexity`, `just llvm-lines`, `just bloat`. At run time: `phux perf`,
`phux perf trace` and `phux perf alloc`
([CLI reference](./reference/cli.md)). A new hot path needs only a
`phux_perf` histogram to appear in reports and traces.
