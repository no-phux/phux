# Contributor setup: doctor, native smoke, toolchain pins.
# Native CI uses the rustup/zig helpers (bun tools/main.ts setup-rust,
# install-zig); humans use mise or nix.


# Check prerequisites for only this work area; also works without just:
# bun tools/main.ts doctor SCOPE.
[group('setup')]
doctor SCOPE="native":
    bun tools/main.ts doctor "{{SCOPE}}"


# Activate the tracked Git hooks. The relative path makes every worktree run
# its own checkout's .beads/hooks. Beads owns the managed blocks there; the
# repository's checks are chained after them.
[group('setup')]
[doc('Activate the tracked Git hooks (.beads/hooks) in every worktree.')]
hooks-install:
    git config core.hooksPath .beads/hooks


# Native contributor smoke: real compiler/linker/VT build and codec tests, no Nix.
[group('setup')]
native-smoke: worktree-claim
    bun tools/main.ts native-smoke


# Scaffold a commented starter config into a worktree-local XDG dir
# (./.phux-xdg) so you can test config changes without touching your real
# ~/.config/phux. Re-run freely: `phux config init` refuses to clobber.
# Inspect the result with: XDG_CONFIG_HOME="$PWD/.phux-xdg" phux config show
[group('setup')]
[doc('Scaffold a starter config into a worktree-local XDG dir (./.phux-xdg).')]
scaffold-config:
    XDG_CONFIG_HOME="{{justfile_directory()}}/.phux-xdg" cargo run -q -p phux --bin phux -- config init


# Rust's native manifest, verified Zig manifest, Mise, the Nix flake, CI,
# standalone WASM workspaces, and pinned container builders agree on their
# toolchains. Static: reads files, so it runs on a CI checkout with no Nix, no
# Mise and no compilers, which is why it runs in the `guards` lane.
[group('setup')]
[doc('Toolchain pins agree across manifests, Mise, Nix, CI, and containers.')]
toolchain-check:
    cd tools && bun test ./src/policy/toolchain-sync.test.ts


# Print the toolchain we are pinned to.
[group('setup')]
toolchain:
    @rustc --version
    @cargo --version


# Run COMMAND on phux's Blood terminal engine instead of libghostty:
# `just blood just build`, `just blood cargo run -p phux`. The first run builds
# the pinned Blood compiler, which takes minutes and needs clang.
[group('setup')]
[doc('Run a build or test command on the Blood terminal engine.')]
blood +COMMAND:
    #!/usr/bin/env bash
    set -euo pipefail
    # On its own line, so that a failed build stops here and never means libghostty.
    GHOSTTY_DIR="$(bun tools/main.ts blood-engine "${XDG_CACHE_HOME:-$HOME/.cache}/phux/blood")"
    export GHOSTTY_DIR
    {{COMMAND}}
