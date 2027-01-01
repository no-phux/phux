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

# macOS: libghostty needs full Xcode, selected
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
| server, TUI, CLI | `just crate-check phux-server` |
| agent integrations | `just integration-check pi` (or runtime, opencode-v2, opencode-rune, omp, claude, grok, muse, minimal) |
| one real agent, with no login (Linux, `bwrap`) | `just agent-real claude` (or codex, grok, opencode, pi, omp) |
| OpenCode in its terminal and as a chat (Linux, `bwrap`) | `just agent-real opencode target/debug/phux --chat` |
| phone client (Rune) | `just rune-check` |
| everything | `just check` |

Run `just doctor <scope>` for the area first.

## Phone client

The [phone client](../clients/rune/README.md), code name Rune, is its own
Cargo workspace in `clients/rune`. Its phone window opens on Apple silicon macOS
and on x86_64/arm64 Linux with X11 or Wayland and a Vulkan driver (lavapipe
works for tests). Debian-family packages:

```sh
sudo apt-get install -y libfontconfig1-dev libfreetype-dev libxkbcommon-dev \
  libxkbcommon-x11-dev libwayland-dev libx11-dev libxi-dev libxcb1-dev \
  libvulkan-dev mesa-vulkan-drivers
```

Run it against a disposable dev server on a temp socket, never the
installed one ([Develop](../clients/rune/DEVELOP.md)).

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
just build-blood  # target/blood/phux, the one in Blood (blood/README.md)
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

`just soak-server 60` runs a server for an hour: 60 terminals, clients that come
and go, and eight upgrades, while one person stays at the terminal client, one
has a phone and one looks at a web page. It fails when memory, open files,
threads, files on disk or the time of a key rise. It needs a browser: `CHROME`
names one.

To soak two versions against each other, name another phux for one side:

```sh
SOAK_SERVER=/path/to/phux just soak-server 30    # its server, these clients
SOAK_CLIENTS=/path/to/phux just soak-server 30   # its clients, this server
```

[Nightly](../.github/workflows/soak.yml) runs it on the newest stable release.

## Performance

`just perf-icount` counts instructions with callgrind over fixed hot paths and
fails the `rust icount` lane when a count rises more than five percent over
`benchmarks/icount-baseline.json`. Run it inside `nix develop` on x86_64;
other platforms' counts are not comparable. To accept a new baseline, run
`just perf-icount --update`, commit the file with the change that justifies
it, and add a `Perf-Baseline: update` commit trailer or the `perf-baseline`
PR label. CI reads the label from the event, so add it before `ci` runs.

How soon a typed letter is drawn is compared in `build-cli.yml` with one named
build, `.config/typing-phux.json`, before a build of the blood channel is
published. That name is moved by hand, and only to a build that is as fast or
faster on Intel and on AMD. For two release builds by hand:
`bun tools/main.ts blood-echo --gate BEFORE AFTER`. It fails when the middle
letter takes 1 ms longer to be drawn, or the slowest of twenty 5 ms longer
while nothing else runs, and always allows as much as BEFORE differs from
itself. Beside a pane that floods it also fails when a megabyte of the flood
takes a quarter longer, or, when BEFORE's server is in Blood too, longer than
BEFORE differs from itself. CI compares with the build that is out as well, as
soon as that one is in Blood. `--late 2` makes AFTER answer 2 ms later, which
must fail.

The counts cover a key, output, a picture for 20 viewers, lists of 200 blocks and a
change among them, each for the owner and for a guest with eight narrow grants.

Build observability: `just timings -p phux` (one package's Cargo timeline;
compare like with like), `just dep-stats` (the whole lock graph;
`cargo tree --locked -p phux -e normal,build` for one build),
`just complexity`, `just llvm-lines`, `just bloat`.
