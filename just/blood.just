# The terminal client in Blood (blood/client, blood/parity). Set BLOOD to a
# compiler; otherwise an installed one is used, or our CI's build of the pinned one.

[private]
blood-tui-build: worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    blood="${BLOOD:-$(command -v blood || true)}"
    if [[ -z "$blood" && -x "$HOME/.blood/bin/blood" ]]; then blood="$HOME/.blood/bin/blood"; fi
    if [[ -z "$blood" ]]; then
      blood="$(bun tools/main.ts install-blood "${XDG_CACHE_HOME:-$HOME/.cache}/phux/blood")/blood"
    fi
    mkdir -p "{{justfile_directory()}}/target/blood"
    cd blood/client
    "$blood" pkg fetch
    "$blood" build bphux.main --release -o "{{justfile_directory()}}/target/blood/bphux"


# Run phux with the Blood client in place of its terminal UI: `just blood-tui
# attach`. It is a developer build, so it has a server of its own.
[group('build')]
[doc('Try the Blood terminal client: just blood-tui attach.')]
[positional-arguments]
blood-tui *ARGS: blood-tui-build
    cargo build --locked -p phux --features phux/blood-tui
    PHUX_BLOOD_TUI="{{justfile_directory()}}/target/blood/bphux" target/debug/phux "$@"


# Drives both terminal clients on throwaway servers, then runs the end-to-end
# tests that can judge another client. The Rust UI must pass every probe, and
# the Blood client everything recorded in blood/parity/results.json; --record
# writes that file and its page. --no-suites leaves the end-to-end tests out.
[group('test')]
[doc('Measure the Blood terminal client against the Rust one.')]
[positional-arguments]
blood-tui-check *ARGS: blood-tui-build && (worktree-verify "blood-tui-check")
    #!/usr/bin/env bash
    set -euo pipefail
    # Builds target/debug/phux with the tests, so that they share one build.
    cargo nextest run --locked -p phux --features phux/blood-tui \
      --test terminal_e2e --test automation_e2e --test lifecycle_e2e --no-run
    bun tools/main.ts blood-tui-compare --phux target/debug/phux --blood target/blood/bphux "$@"

# Drives the Blood client against the unfinished 2.0 server, next to that server's own client.
[group('test')]
[doc('Check the Blood terminal client on a server of protocol 2.0.')]
blood-two-check: blood-tui-build && (worktree-verify "blood-two-check")
    #!/usr/bin/env bash
    set -euo pipefail
    # The programs of 2.0 come last: `line2` builds phux's crates again.
    cargo build --locked -p phux --features phux/blood-tui --bin phux
    cargo build --locked -p phux --features phux/line2 --bin phux2-server --bin phux2-attach
    bun tools/main.ts blood-client-two target/blood/bphux target/debug/phux \
      target/debug/phux2-server target/debug/phux2-attach
