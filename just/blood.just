# The terminal client in Blood (blood/client). Set BLOOD to a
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

# The page that `phux web` gives out, in the browser that CHROME names. PHUX_WEB_PAGE names a built one.
[group('test')]
[doc('Check phux web in Chromium, on a server of its own.')]
web-check: worktree-claim && (worktree-verify "web-check")
    #!/usr/bin/env bash
    set -euo pipefail
    if [[ -n "${PHUX_TEST_ARCHIVE:-}" ]]; then just blood-unpack; else
      cargo build --locked -p phux --bin phux
    fi
    if [[ -z "${PHUX_WEB_PAGE:-}" ]]; then
      export PHUX_WEB_PAGE="{{justfile_directory()}}/target/blood/web"
      bun tools/main.ts web-app build "$PHUX_WEB_PAGE"
    fi
    try=(bun tools/main.ts web-app try target/debug/phux)
    if [[ -n "${CHROME:-}" ]]; then exec "${try[@]}"; fi
    # The one page that it opens is ours, and Ubuntu lets no browser make a sandbox.
    if [[ -n "${CI:-}" ]]; then export CHROME_ARGS=--no-sandbox; fi
    nix develop .#browser -c bash -c 'CHROME="$(command -v chromium)" "$@"' web-check "${try[@]}"

# phux's programs from a `just test-archive` archive, which has them for its tests.
[private]
blood-unpack:
    tar --zstd -xf "$PHUX_TEST_ARCHIVE" target/debug/phux target/debug/phux2-server

# Clippy also as phux is built alone, with only the features that it asks for itself.
[private]
blood-lint: fmt-check lint
    cargo clippy -p phux --all-targets -- -D warnings

# Run phux with its terminal client: `just blood-tui attach`. It is a developer
# build, so it has a server of its own.
[group('build')]
[doc('Try the Blood terminal client: just blood-tui attach.')]
[positional-arguments]
blood-tui *ARGS: blood-tui-build
    cargo build --locked -p phux
    PHUX_BLOOD_TUI="{{justfile_directory()}}/target/blood/bphux" target/debug/phux "$@"


# CI hands on what other jobs built: BPHUX names a client, PHUX_TEST_ARCHIVE a
# `just test-archive` archive. Then the checks below compile nothing.
#
# Drives the Blood client on throwaway servers through every probe, then runs phux's end-to-end tests
# that attach. With PROBE it runs those alone.
[group('test')]
[doc('Check the Blood terminal client: just blood-tui-check [PROBE...].')]
[positional-arguments]
blood-tui-check *ARGS: blood-tui-build && (worktree-verify "blood-tui-check")
    #!/usr/bin/env bash
    set -euo pipefail
    # Builds target/debug/phux with the tests, so that they share one build.
    if [[ -n "${PHUX_TEST_ARCHIVE:-}" ]]; then just blood-unpack; else
      cargo nextest run --locked -p phux --test terminal_e2e \
        --test automation_e2e --test lifecycle_e2e \
        --test server2 --no-run
    fi
    bun tools/main.ts blood-tui-check --phux target/debug/phux --blood target/blood/bphux "$@"

# Drives the Blood client step by step, on its own and next to the server's own client.
[group('test')]
[doc('Check the Blood terminal client step by step, and on a server of protocol 2.0.')]
blood-two-check: blood-tui-build && (worktree-verify "blood-two-check")
    #!/usr/bin/env bash
    set -euo pipefail
    if [[ -n "${PHUX_TEST_ARCHIVE:-}" ]]; then just blood-unpack; else
      # As the channel ships it.
      cargo build --locked -p phux \
        --bin phux --bin phux2-server
    fi
    bun tools/main.ts blood-client-live target/blood/bphux target/debug/phux
    bun tools/main.ts blood-client-two target/blood/bphux target/debug/phux \
      target/debug/phux2-server
