# The terminal client in Blood (blood/client, blood/parity). Set BLOOD to a
# compiler; otherwise an installed one is used, or our CI's build of the pinned one.

[private]
blood-tui-build: worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    mkdir -p "{{justfile_directory()}}/target/blood"
    if [[ -n "${BPHUX:-}" ]]; then
      install -m 755 "$BPHUX" "{{justfile_directory()}}/target/blood/bphux"
      exit
    fi
    blood="${BLOOD:-$(command -v blood || true)}"
    if [[ -z "$blood" && -x "$HOME/.blood/bin/blood" ]]; then blood="$HOME/.blood/bin/blood"; fi
    if [[ -z "$blood" ]]; then
      blood="$(bun tools/main.ts install-blood "${XDG_CACHE_HOME:-$HOME/.cache}/phux/blood")/blood"
    fi
    cd blood/client
    "$blood" pkg fetch
    "$blood" build bphux.main --release -o "{{justfile_directory()}}/target/blood/bphux"

# phux's programs from a `just test-archive` archive, which has them for its tests.
[private]
blood-unpack:
    tar --zstd -xf "$PHUX_TEST_ARCHIVE" target/debug/phux target/debug/phux2-server target/debug/phux2-attach

# Run phux with the Blood client in place of its terminal UI: `just blood-tui
# attach`. It is a developer build, so it has a server of its own.
[group('build')]
[doc('Try the Blood terminal client: just blood-tui attach.')]
[positional-arguments]
blood-tui *ARGS: blood-tui-build
    cargo build --locked -p phux --features phux/blood-tui
    PHUX_BLOOD_TUI="{{justfile_directory()}}/target/blood/bphux" target/debug/phux "$@"


# CI hands on what other jobs built: BPHUX names a client, PHUX_TEST_ARCHIVE a
# `just test-archive` archive. Then the checks below compile nothing.
#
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
    if [[ -n "${PHUX_TEST_ARCHIVE:-}" ]]; then just blood-unpack; else
      cargo nextest run --locked -p phux --features phux/blood-tui \
        --test terminal_e2e --test automation_e2e --test lifecycle_e2e --no-run
    fi
    bun tools/main.ts blood-tui-compare --phux target/debug/phux --blood target/blood/bphux "$@"

# Drives the Blood client step by step against today's server, then against the unfinished 2.0
# server, next to that server's own client.
[group('test')]
[doc('Check the Blood terminal client step by step, and on a server of protocol 2.0.')]
blood-two-check: blood-tui-build && (worktree-verify "blood-two-check")
    #!/usr/bin/env bash
    set -euo pipefail
    # The programs of 2.0 come last: `line2` builds phux's crates again.
    if [[ -n "${PHUX_TEST_ARCHIVE:-}" ]]; then just blood-unpack; else
      cargo build --locked -p phux --features phux/blood-tui --bin phux
      cargo build --locked -p phux --features phux/line2 --bin phux2-server --bin phux2-attach
    fi
    bun tools/main.ts blood-client-live target/blood/bphux target/debug/phux
    bun tools/main.ts blood-client-two target/blood/bphux target/debug/phux \
      target/debug/phux2-server target/debug/phux2-attach
