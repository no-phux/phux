# Developer builds and install-dev/rebuild.

# Forge (github.com/0xtlt/forge) compiles the developer builds below without
# LLVM when it is installed: clean release builds run about 5x faster with
# runtime within a few percent (forge-eval/RESULTS.md). Forge falls back to
# LLVM by itself, crate by crate, for anything it cannot compile, and for a
# toolchain its plugin was not built for. PHUX_NO_FORGE=1 uses plain Cargo.
# CI, tests and release packaging do not use it.
forge_bin := env("FORGE_HOME", home_directory() / ".forge") / "bin" / "forge"
cargo_build := if env("PHUX_NO_FORGE", "") != "" { "cargo" } else if path_exists(forge_bin) == "true" { quote(forge_bin) } else { "cargo" }

# Run Cargo with artifact collection; no arguments collects without building.
# Optional tool: ordinary build/test gates still work without cargo-gc.
[group('build')]
[positional-arguments]
gc *ARGS: worktree-claim
    cargo gc "$@"


# Build the developer executables (debug).
[group('build')]
build: worktree-claim
    {{ cargo_build }} build --locked -p phux -p phux-mcp


# Build every workspace target, including test harnesses, examples and benches.
[group('build')]
build-all: worktree-claim
    cargo build --workspace --all-targets


# Release executables with full LTO.
[group('build')]
build-release: worktree-claim
    {{ cargo_build }} build --locked -p phux -p phux-mcp --release


# Build the current checkout and atomically install its developer binaries.
# Cargo's bin dir only. The curl installer owns `$HOME/.local/bin`; a debug
# build already uses the `dev` profile so it cannot steal that server.
# On macOS the binaries are signed with a local identity under a fixed
# identifier (packaging/sign-dev-macos.sh), so privacy grants survive rebuilds.
[group('build')]
[doc('Build and atomically install the developer binaries into Cargo bin dir.')]
install-dev: worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    {{ cargo_build }} build -p phux -p phux-mcp
    install_dir="${CARGO_HOME:-$HOME/.cargo}/bin"
    mkdir -p "$install_dir"
    install -m 755 target/debug/phux "$install_dir/.phux.new"
    install -m 755 target/debug/phux-mcp "$install_dir/.phux-mcp.new"
    # macOS: one privacy identity across rebuilds. Sign the staged copies, never
    # the installed files a running server is using.
    bash packaging/sign-dev-macos.sh "$install_dir/.phux.new" "$install_dir/.phux-mcp.new"
    mv -f "$install_dir/.phux.new" "$install_dir/phux"
    mv -f "$install_dir/.phux-mcp.new" "$install_dir/phux-mcp"
    echo "installed development binaries to $install_dir"
    echo "phux -> $install_dir/phux"


# Install the rebuilt developer binaries, then hot-swap a server that was
# already started from the source-install path, preserving sessions (ADR-0032).
# A server originally started by Homebrew needs a one-time restart first.
[group('build')]
[doc('Install rebuilt binaries, then hot-swap the running server, keeping sessions.')]
rebuild: worktree-claim
    just install-dev
    "${CARGO_HOME:-$HOME/.cargo}/bin/phux" upgrade


# Watch loop — the test build already checks the workspace.
[group('build')]
watch:
    cargo watch -s 'just test'
