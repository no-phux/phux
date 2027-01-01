# Developer builds and install-dev/rebuild.

# Forge (github.com/0xtlt/forge) compiles the Rust builds below without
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


# phux is one program, with its edge and the page of `phux web` in it. No Rust is compiled but a changed edge: what it
# carries is ready-made (tools/src/blood/ready.ts). It is a developer's build, so it has a server of its own.
[group('build')]
[doc('Build phux: target/blood/phux.')]
build: worktree-claim
    bun tools/main.ts blood-ready phux target/blood/phux


# Without the page, which takes longer than phux, unless it is for `phux web`.
[group('build')]
[doc('Build phux and run it: just run attach.')]
[positional-arguments]
run *ARGS: worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    page=()
    if [[ "${1:-}" != web ]]; then page=(--without-page); fi
    bun tools/main.ts blood-ready phux target/blood/phux ${page[@]+"${page[@]}"}
    exec target/blood/phux "$@"


# What the tests run that are still Rust, and nobody ships.
[group('build')]
[doc('Build the phux in Rust: target/debug/phux.')]
build-rust: worktree-claim
    {{ cargo_build }} build --locked -p phux


# Build every workspace target, including test harnesses, examples and benches.
[group('build')]
build-all: worktree-claim
    cargo build --workspace --all-targets


# Build the current checkout and atomically install its developer binaries.
# Cargo's bin dir only. The curl installer owns `$HOME/.local/bin`; a
# developer's build says in itself that it is one, and uses the `dev` profile
# there too, so it cannot steal that server.
# On macOS the binaries are signed with a local identity under a fixed
# identifier (packaging/sign-dev-macos.sh), so privacy grants survive rebuilds.
[group('build')]
[doc('Build and atomically install the developer binaries into Cargo bin dir.')]
install-dev: worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    bun tools/main.ts blood-ready phux target/blood/phux
    install_dir="${CARGO_HOME:-$HOME/.cargo}/bin"
    mkdir -p "$install_dir"
    install -m 755 target/blood/phux "$install_dir/.phux.new"
    install -m 755 packaging/phux-mcp "$install_dir/.phux-mcp.new"
    # macOS: one privacy identity across rebuilds. Sign the staged copies, never
    # the installed files a running server is using.
    bash packaging/sign-dev-macos.sh "$install_dir/.phux.new"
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
