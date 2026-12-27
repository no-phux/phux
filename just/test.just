# Unit, e2e, stress, and example smokes. Keep --workspace feature union
# aligned across test/e2e/stress (CONTRIBUTING.md).


# Test-lane only: bound auto-spawned daemons (ADR-0063 keeps production
# unattended servers up). Lanes that `env_clear()` re-arm from
# `AutoSpawnedServer::IDLE_BACKSTOP` instead. Do not export this justfile-wide.
AUTO_SPAWN_BACKSTOP := "PHUX_AUTO_SPAWN_EXIT_AFTER_IDLE=600"


# Workspace unit pool via nextest. Same --workspace feature union as e2e/stress
# (CONTRIBUTING.md). Optional profiler surfaces compile under lint/doc instead.
#
# CI's plan sets the scope: PHUX_UNIT_MODE (workspace, rdeps, narrow, skip),
# PHUX_UNIT_TARGETS for narrow, and PHUX_NEXTEST_FILTERSET for rdeps.
# PHUX_TEST_ARCHIVE names a `just test-archive` output to run without
# compiling; its e2e binaries hold only #[ignore]d tests, so they select none.
# PHUX_NEXTEST_PARTITION (nextest's `--partition`, e.g. count:1/3) runs one
# shard of an archive run, so CI splits the pool across runners.
[group('test')]
[doc('Run the workspace unit test pool via nextest.')]
test: worktree-claim old-phux && (worktree-verify "test")
    #!/usr/bin/env bash
    set -euo pipefail
    archive="${PHUX_TEST_ARCHIVE:-}"
    shard=()
    if [[ -n "$archive" && -n "${PHUX_NEXTEST_PARTITION:-}" ]]; then shard=(--partition "$PHUX_NEXTEST_PARTITION"); fi
    # Build selection stays --workspace for main and for library changes (see
    # the e2e note). A tests/-only PR sets PHUX_UNIT_MODE=narrow and builds
    # that integration test, not the other binaries. rdeps only filters
    # execution after the build.
    if [[ "${PHUX_UNIT_MODE:-workspace}" == "narrow" ]]; then
      IFS=',' read -ra specs <<< "${PHUX_UNIT_TARGETS:?PHUX_UNIT_TARGETS is required}"
      if [[ -n "$archive" ]]; then
        filter=""
        for spec in "${specs[@]}"; do
          IFS=':' read -r pkg bin _ <<< "$spec"
          one="binary_id(${pkg}::${bin})"
          filter="${filter:+${filter} + }${one}"
        done
        # Gated targets hold `#[ignore]`d tests only, so building them is the check.
        {{AUTO_SPAWN_BACKSTOP}} cargo nextest run --archive-file "$archive" \
          --workspace-remap "{{justfile_directory()}}" --no-tests=warn -E "$filter" \
          ${shard[@]+"${shard[@]}"}
        exit 0
      fi
      # A spec is `package:binary`, plus `:feature+feature` when the target
      # is gated behind non-default `required-features`. Gated targets hold
      # `#[ignore]`d tests only, so building them is the check.
      for spec in "${specs[@]}"; do
        IFS=':' read -r pkg bin feats <<< "$spec"
        features=()
        if [[ -n "$feats" ]]; then features=(--features "${feats//+/,}" --no-tests=warn); fi
        {{AUTO_SPAWN_BACKSTOP}} cargo nextest run -p "$pkg" --test "$bin" ${features[@]+"${features[@]}"}
      done
      exit 0
    fi
    if [[ "${PHUX_UNIT_MODE:-workspace}" == "skip" ]]; then
      echo "unit pool skipped: no library or integration-test inputs changed"
      exit 0
    fi
    filter="${PHUX_NEXTEST_FILTERSET:-}"
    if [[ -n "$archive" ]]; then
      source=(--archive-file "$archive" --workspace-remap "{{justfile_directory()}}")
    else
      source=(--workspace {{TEST_FEATURES}})
    fi
    extra=()
    if [[ -n "$filter" ]]; then extra+=(-E "$filter"); fi
    # An rdeps filterset can select nothing; that is a pass, not an error.
    {{AUTO_SPAWN_BACKSTOP}} cargo nextest run "${source[@]}" --no-tests=warn \
      ${extra[@]+"${extra[@]}"} ${shard[@]+"${shard[@]}"}

# The whole unit pool to the end, listing every failure. `--base origin/main`
# reruns the failures on that ref and reports only the ones that pass there. Other arguments go to nextest in place of the
# workspace selection: `just test-report -p phux-server`.
[group('test')]
[doc('Run every unit test to the end and report only unexplained failures.')]
test-report *ARGS: worktree-claim old-phux && (worktree-verify "test-report")
    PHUX_TEST_FEATURES='{{TEST_FEATURES}}' bun tools/main.ts test-report {{ARGS}}


# `phux-server/measure` builds the e2e lane's `perf` target, which a
# default-feature build skips. The feature is empty: it changes no code and no
# dependency's feature set, so the unit pool and e2e share one build.
# `line2` compiles the unfinished 2.0 code in beside 1.x, so its tests run too.
# It may change nothing else, and only the `blood` channel ships it
# (tools/src/policy/line2.test.ts).
TEST_FEATURES := "--features phux-server/measure,phux-server/line2,phux/line2,phux-client/line2,phux-protocol/line2,phux-wire-fixtures/line2"


# Compile every target `just test` and `just e2e` run into one nextest archive
# (PHUX_TEST_ARCHIVE, default target/nextest/phux-tests.tar.zst) for CI's
# tests and e2e jobs. It holds the test binaries, the `phux` executable the
# tests spawn, and the libraries those link at run time. PHUX_UNIT_MODE=narrow
# builds only PHUX_UNIT_TARGETS, plus the e2e set unless PHUX_E2E=false.
[group('test')]
[doc('Build the unit and e2e test binaries into one nextest archive.')]
test-archive: worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    archive="${PHUX_TEST_ARCHIVE:-{{justfile_directory()}}/target/nextest/phux-tests.tar.zst}"
    mkdir -p "$(dirname "$archive")"
    targets=(--lib --bins --tests)
    features=()
    if [[ "${PHUX_UNIT_MODE:-workspace}" == "narrow" ]]; then
      targets=()
      IFS=',' read -ra specs <<< "${PHUX_UNIT_TARGETS:?PHUX_UNIT_TARGETS is required}"
      for spec in "${specs[@]}"; do
        IFS=':' read -r pkg bin feats <<< "$spec"
        if [[ -n "$feats" ]]; then features+=(--features "${pkg}/${feats//+/,${pkg}/}"); fi
        targets+=(--test "$bin")
      done
      if [[ "${PHUX_E2E:-true}" == "true" ]]; then
        selection="$(bun tools/main.ts e2e-select)"
        eval "$selection"
        targets+=("${e2e_targets[@]}")
      fi
    fi
    cargo nextest archive --workspace {{TEST_FEATURES}} ${features[@]+"${features[@]}"} \
      "${targets[@]}" --archive-file "$archive"
    # The binaries hold the same dependencies over and over. A window that
    # spans several of them makes what every CI shard downloads much smaller.
    # nextest 0.9.150 does this itself: --zstd-long.
    if [[ -n "${CI:-}" ]]; then
      zstd --decompress --stdout "$archive" | zstd -T0 -3 --long=27 --force -o "$archive.long"
      mv "$archive.long" "$archive"
    fi


# Every other ignored test of 2.0, so that a new one is run too. The one about a
# film needs ffmpeg, and some need the terminal client (`blood-tui-check`).
# Without a browser, or without a test, this fails.
[group('test')]
[doc('Web pages on a 2.0 server, in the browser that CHROME names.')]
page-tests: worktree-claim && (worktree-verify "page-tests")
    #!/usr/bin/env bash
    set -euo pipefail
    if [[ "${PHUX_UNIT_MODE:-}" == narrow && ",$PHUX_UNIT_TARGETS" != *,phux:server2:* ]]; then
      echo "page tests skipped: this narrow archive does not have them"
      exit 0
    fi
    CHROME="${CHROME:-$(command -v chromium)}"
    export CHROME
    selection="$(bun tools/main.ts e2e-select)"
    eval "$selection"
    source=(-p phux --features phux/line2 --test server2)
    if [[ -n "${PHUX_TEST_ARCHIVE:-}" ]]; then
      source=(--archive-file "$PHUX_TEST_ARCHIVE" --workspace-remap "{{justfile_directory()}}")
    fi
    {{AUTO_SPAWN_BACKSTOP}} cargo nextest run "${source[@]}" --run-ignored ignored-only \
      --test-threads=1 --no-fail-fast -E "binary(=server2) - test(/^(page::film|soak)::/) - ($attaching_filter)"


# Fast e2e + perf gates (every PR), without the tests that need a terminal
# client: `just blood-tui-check` runs those. #[ignore]d out of `just test`; serial +
# retries because these spin a real server+PTY. Keep --workspace so the
# feature union matches `test` (a `-p` selection recompiles tokio). Filterset
# names binaries; tools/src/policy/e2e-lanes.test.ts (in `just guards`) fails if an ignored *_e2e.rs is in
# no lane. Flag-stability story: CONTRIBUTING.md.
#
# The `--test` targets limit a standalone build to the binaries the filtersets
# name, so it does not compile the unit pool's lib-test harnesses.
# PHUX_TEST_ARCHIVE runs the same filtersets from a `just test-archive` output
# instead.
[group('test')]
[doc('Fast e2e + perf gates that spin a real server; every PR.')]
[positional-arguments]
e2e MODE="serial": worktree-claim && (worktree-verify "e2e")
    #!/usr/bin/env bash
    set -euo pipefail
    selection="$(bun tools/main.ts e2e-select)"
    eval "$selection"
    if [[ -n "${PHUX_TEST_ARCHIVE:-}" ]]; then
      source=(--archive-file "$PHUX_TEST_ARCHIVE" --workspace-remap "{{justfile_directory()}}")
      # One CI shard (see `test`).
      if [[ -n "${PHUX_NEXTEST_PARTITION:-}" ]]; then
        source+=(--partition "$PHUX_NEXTEST_PARTITION")
        # A narrowed lane can contain just one test split across two shards.
        source+=(${e2e_partition_extra[@]+"${e2e_partition_extra[@]}"})
      fi
    else
      source=(--workspace {{TEST_FEATURES}})
      # The full unit lane already built these binaries. Selecting only the
      # e2e targets would change Cargo's graph and rebuild their dependencies.
      case "$1:${PHUX_UNIT_MODE:-}" in
        local:workspace|local:rdeps) ;;
        *) source+=("${e2e_targets[@]}") ;;
      esac
    fi
    scheduling=(--test-threads=1)
    # A hosted runner has four cores, and most of these tests wait.
    if [[ "${NEXTEST_PROFILE:-}" == ci ]]; then scheduling=(--test-threads=2); fi
    if [[ "$1" == local ]]; then
      scheduling=(--profile=local-e2e --test-threads=4)
    fi
    {{AUTO_SPAWN_BACKSTOP}} cargo nextest run "${source[@]}" --run-ignored ignored-only \
      "${scheduling[@]}" --retries=2 -E "$e2e_filter"


# The release soak gate (soak.yml; lts.yml requires its pass). The e2e lane,
# then PHUX_SOAK_ROUNDS rounds of the incident guards: every graceful-upgrade
# test, including the descriptor-leak check (#1956), and the per-pane systemd
# scope that keeps oomd off the server (#2006; PHUX_TEST_REQUIRE_PANE_SCOPE=1 makes
# a missing user bus fail it). Then the stress storms.
[group('test')]
[doc('Release soak: e2e, repeated upgrade and pane-scope guards, stress storms.')]
soak: worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    just e2e
    for round in $(seq "${PHUX_SOAK_ROUNDS:-10}"); do
      echo "soak round $round"
      {{AUTO_SPAWN_BACKSTOP}} cargo nextest run --workspace {{TEST_FEATURES}} --test lifecycle_e2e \
        --run-ignored ignored-only --test-threads=1 --retries=2 \
        -E 'binary_id(phux::lifecycle_e2e) & (test(/upgrade/) | test(/own_systemd_scope/))'
    done
    just stress


# Heavy stress storms — off CI entirely: starvation-sensitive on 2-core
# runners, so run them locally on a multi-core box before risky merges. Also runs
# phux-terminal's perf_bursty_output (~110s, allocation count, not wall time).
# The `stress` features build the targets, which the default test build skips.
[group('test')]
[doc('Heavy stress storms; local only, off CI.')]
stress: worktree-claim
    cargo nextest run --workspace --run-ignored ignored-only \
      {{TEST_FEATURES}} --features phux-server/stress,phux-terminal/stress --test-threads=1 --retries=2 \
      -E 'binary_id(phux-server::stress) + binary_id(phux-terminal::perf_bursty_output)'


# The long multi-client release soak (phux-slogic.5.8): a throwaway server,
# eight clients over UDS, QUIC, wss and a relay, one stalled. Nightly soak.yml
# runs 1h of it on Linux; longer runs are local. Artifacts in ~/phux-release-soak/<stamp>/;
# see docs/development.md#release-soak and crates/phux-server/examples/release_soak/.
[group('test')]
[doc('Long multi-client release soak against a throwaway server.')]
soak-long DURATION="24h" *ARGS: worktree-claim
    cargo run --release -p phux-server --example release_soak -- --duration {{DURATION}} {{ARGS}}


# 60 terminals in a 2.0 server, clients that come and go, blocks that are made
# and closed, and eight upgrades. Fails when its memory, open files, threads,
# files on disk or the time of a key rise. Linux only; soak.yml runs it nightly.
[group('test')]
[doc('Long soak of a 2.0 server.')]
soak-two MINUTES="60": worktree-claim
    SOAK_MINUTES={{MINUTES}} cargo test --locked --profile icount -p phux --features line2 \
      --test server2 -- --ignored --exact soak::nothing_rises


[group('test')]
[doc('60-second smoke of the long release soak.')]
soak-long-smoke: (soak-long "60s" "--sample-every" "2s")


# Spins a real `phux` server + session, drives a scripted scenario (heavy
# colored output, a 2nd client attach, a resize storm, an input line) and
# writes screen snapshots + a summary to /tmp/phux-repro-<ts>/ for
# inspection. See crates/phux-server/examples/e2e-repro.rs.
#
# One-command real-server repro of a lag/crash edge case.
[group('test')]
e2e-repro: worktree-claim
    cargo run -p phux-server --example e2e-repro


# Also exercised by automation_e2e from CI's same-checkout test archive.
[group('test')]
[doc('Build the checkout CLI and run the agent example.')]
examples-smoke: worktree-claim && (worktree-verify "examples-smoke")
    cargo build --locked -p phux --bin phux
    PHUX="{{justfile_directory()}}/target/debug/phux" bash dev/test-env-runner.sh --all bash examples/agents/tests/examples-smoke.sh


# Protocol-only by default; pass explicit dev binaries and a new external
# --output directory for lifecycle, real TUI, and rendered Rune qualification.
[group('test')]
[doc('Qualify portable external examples; default is copied-package protocol tests.')]
extension-examples *args: worktree-claim && (worktree-verify "extension-examples")
    python3 examples/plugins/qualify.py {{args}}


# Use this checkout's CLI: standalone editor and real client behavior must be
# qualified together. Includes clean Neovim and two attached TUI PTYs.
[group('test')]
[doc('Qualify standalone Neovim routing, packaging, lifecycle and two real TUI clients.')]
nvim-check phux="target/debug/phux": worktree-claim && (worktree-verify "nvim-check")
    bash plugins/nvim/tests/check.sh "{{phux}}"


# Run the checked-in plugin package through the same discover/validate/run
# sequence documented in plugins/agent-tools/README.md.
[group('test')]
[doc('Run the checked-in plugin package through discover, validate, and run.')]
plugin-demo: worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    export XDG_CONFIG_HOME="{{justfile_directory()}}/plugins/agent-tools/config"
    cargo build --locked -p phux --bin phux
    demo() { bash dev/test-env-runner.sh --all "${CARGO_TARGET_DIR:-target}/debug/phux" "$@"; }
    demo config plugins
    demo config plugins --json
    demo config run com.phux.demo.agent-tools inspect
    demo config run com.phux.demo.agent-tools inspect --json
    demo config run com.phux.demo.agent-tools list-integrations
    demo config run com.phux.demo.agent-tools validate-integrations
    demo config run com.phux.demo.agent-tools status-integrations
    demo config run com.phux.demo.agent-tools smoke-integrations
    demo config run com.phux.demo.agent-tools detect-agents


# Stable-cargo test for environments without nextest.
[group('test')]
test-cargo: worktree-claim old-phux
    {{AUTO_SPAWN_BACKSTOP}} cargo test --workspace


# A real agent in a pane, against a scripted model on this machine: no login,
# no network, nobody's home. Needs bubblewrap and the agent on PATH.
[group('test')]
[doc('Check which conversation phux knows of a real agent: claude, codex, grok, opencode, pi, omp.')]
agent-real AGENT PHUX="target/debug/phux" SERVER="1": worktree-claim
    bun tools/main.ts agent-real "{{AGENT}}" --phux "{{PHUX}}" --server "{{SERVER}}"
