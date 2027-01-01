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
    cd blood/tui
    "$blood" pkg fetch
    "$blood" build tui.main --release -o "{{justfile_directory()}}/target/blood/bphux"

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
    tar --zstd -xf "$PHUX_TEST_ARCHIVE" target/debug/phux

# Run phux with its terminal client: `just blood-tui attach`. It is a developer
# build, so it has a server of its own.
[group('build')]
[doc('Try the Blood terminal client: just blood-tui attach.')]
[positional-arguments]
blood-tui *ARGS: blood-tui-build
    cargo build --locked -p phux
    PHUX_BLOOD_TUI="{{justfile_directory()}}/target/blood/bphux" target/debug/phux "$@"


# phux in Blood, one program with its edge and the page of `phux web` in it. No Rust is compiled but a changed edge:
# what it carries is ready-made (tools/src/blood/ready.ts). It is a developer build, so it has a server of its own.
[group('build')]
[doc('Build phux in Blood: target/blood/phux.')]
build-blood: worktree-claim
    bun tools/main.ts blood-ready phux target/blood/phux

# Without the page, which takes longer than phux, unless it is for `phux web`.
[group('build')]
[doc('Build phux in Blood and run it: just run-blood attach.')]
[positional-arguments]
run-blood *ARGS: worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    page=()
    if [[ "${1:-}" != web ]]; then page=(--without-page); fi
    bun tools/main.ts blood-ready phux target/blood/phux ${page[@]+"${page[@]}"}
    exec target/blood/phux "$@"

# Blood remembers which tests passed on the same code, if they ask nothing of the system.
[group('test')]
[doc("Blood's own tests of the packages that changed, or of those named: just test-blood server cli.")]
[positional-arguments]
test-blood *PACKAGES: worktree-claim
    dev/test-env-runner.sh --all bun tools/main.ts blood-ready test "$@"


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
        --test server --no-run
    fi
    bun tools/main.ts blood-tui-check --phux target/debug/phux --blood target/blood/bphux "$@"

# Drives the Blood client step by step, on its own and next to the server's own client.
[group('test')]
[doc('Check the Blood terminal client step by step, and on a server.')]
blood-server-check: blood-tui-build && (worktree-verify "blood-server-check")
    #!/usr/bin/env bash
    set -euo pipefail
    if [[ -n "${PHUX_TEST_ARCHIVE:-}" ]]; then just blood-unpack; else
      # As the channel ships it.
      cargo build --locked -p phux
    fi
    bun tools/main.ts blood-client-live target/blood/bphux target/debug/phux
    bun tools/main.ts blood-client-check target/blood/bphux target/debug/phux


# The program that a judge tries when nobody names one, with the edge beside it, where it looks first. The judges take
# the edge and the tests ready-made too, and compile them when their Rust has changed.
[private]
_judged-blood:
    #!/usr/bin/env bash
    set -euo pipefail
    bun tools/main.ts blood-ready phux target/blood/phux --release --without-page
    ln -sfn "$(bun tools/main.ts blood-ready edge)" target/blood/phux-edge

# Runs phux's end-to-end tests with the Rust command line and another server: the one in blood/cli,
# or the program that PHUX_TEST_SERVER names. Prints which pass. Those in
# tools/src/blood/server-judge*.toml have to, and a new one that does is named. `--listed` runs only
# those, with `--shard M/N` one part of them, and a nextest filterset only what it selects. With `--late` the disk of
# the server is slow. CI names what it has built: PHUX_TEST_SERVER and BPHUX.
[group('test')]
[doc('Judge a phux server by the end-to-end tests: just server-judge [--late] [--listed [--shard M/N] | FILTER].')]
[positional-arguments]
server-judge *ARGS: worktree-claim blood-tui-build && (worktree-verify "server-judge")
    #!/usr/bin/env bash
    set -euo pipefail
    server="${PHUX_TEST_SERVER:-}"
    if [[ -z "$server" ]]; then
      just _judged-blood
      server="{{justfile_directory()}}/target/blood/phux"
    fi
    # Some tests attach, and some have a phux 1.x beside it.
    export PHUX_TEST_BLOOD_TUI="{{justfile_directory()}}/target/blood/bphux"
    bun tools/main.ts old-phux
    bun tools/main.ts server-judge --server "$server" "$@"

# Runs phux's end-to-end tests with the command line in blood/cli, or the one that PHUX_TEST_CLI
# names, wherever they run `phux`. tools/src/blood/cli-judge.toml names what goes to the Rust command
# line, and the tests that do not pass yet; all others have to. Tests of web pages need CHROME, which
# names a Chromium. CI names what it has built: PHUX_TEST_CLI, PHUX_TEST_EDGE and BPHUX.
[group('test')]
[doc('Judge the command line in Blood by the end-to-end tests: just cli-judge [--shard M/N] [FILTER].')]
[positional-arguments]
cli-judge *ARGS: worktree-claim blood-tui-build && (worktree-verify "cli-judge")
    #!/usr/bin/env bash
    set -euo pipefail
    cli="${PHUX_TEST_CLI:-}"
    if [[ -z "$cli" ]]; then
      just _judged-blood
      cli="{{justfile_directory()}}/target/blood/phux"
    fi
    export PHUX_TEST_BLOOD_TUI="{{justfile_directory()}}/target/blood/bphux"
    bun tools/main.ts old-phux
    bun tools/main.ts cli-judge --cli "$cli" "$@"

# The same with one program as all of phux, command line and server, and no Rust phux that the tests
# could reach: what would happen today if it took its place. Prints how many pass, and the others by
# the command that they ask for. CI names what it has built: PHUX_TEST_CLI, PHUX_TEST_EDGE and BPHUX.
[group('test')]
[doc('Judge phux in Blood without any Rust phux: just switch-judge [--shard M/N] [FILTER].')]
[positional-arguments]
switch-judge *ARGS: worktree-claim blood-tui-build && (worktree-verify "switch-judge")
    #!/usr/bin/env bash
    set -euo pipefail
    phux="${PHUX_TEST_CLI:-}"
    if [[ -z "$phux" ]]; then
      just _judged-blood
      phux="{{justfile_directory()}}/target/blood/phux"
    fi
    export PHUX_TEST_BLOOD_TUI="{{justfile_directory()}}/target/blood/bphux"
    bun tools/main.ts old-phux
    bun tools/main.ts switch-judge --phux "$phux" "$@"

# Every probe of the terminal client with phux in Blood and with the release that people have: what that one does,
# this one has to do too. CI names what it has built: PHUX_TEST_CLI and BPHUX.
[group('test')]
[doc('Hold phux in Blood against the release that is out, by the terminal client: just beside-stable [--jobs N].')]
[positional-arguments]
beside-stable *ARGS: worktree-claim blood-tui-build && (worktree-verify "beside-stable")
    #!/usr/bin/env bash
    set -euo pipefail
    phux="${PHUX_TEST_CLI:-}"
    if [[ -z "$phux" ]]; then
      just _blood-member cli phux.main phux
      phux="{{justfile_directory()}}/target/blood/phux"
      cargo build -p phux-pairing
      ln -sfn "${CARGO_TARGET_DIR:-{{justfile_directory()}}/target}/debug/phux-edge" "${phux%/*}/phux-edge"
    fi
    bun tools/main.ts beside-stable --phux "$phux" --blood target/blood/bphux "$@"
