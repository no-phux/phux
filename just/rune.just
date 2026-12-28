# The Rune client (clients/rune). Its workspace and lock are its own, so these
# are the only recipes that reach it; the rune-host action runs rune-lint's and rune-test's lines.
[group('rune')]
[doc('Lint and test the phone client')]
rune-check: rune-lint rune-test

[group('rune')]
[doc('Format check, clippy and rustdoc for the phone client')]
rune-lint: worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    cd clients/rune
    cargo fmt --all --check
    # The shipping build links opencode-view.
    cargo clippy --locked --all-targets -- -D warnings
    cargo clippy --locked --all-targets --all-features -- -D warnings
    # The opt-out build still compiles the feature-off seams.
    cargo check --locked --no-default-features
    # Rustdoc with warnings denied, matching root `just doc`.
    RUSTDOCFLAGS='-D warnings' cargo doc --locked --lib --no-deps --all-features
    # The iOS and Android drivers (`cargo xtask`).
    cargo clippy --locked --all-targets --package xtask -- -D warnings
    cargo clippy --locked --all-targets --package phux-rune-ios -- -D warnings

[group('rune')]
[doc('Tests (code policy included) for the phone client')]
rune-test: worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    cd clients/rune
    # In one command, so that both share one build of the client.
    cargo test --locked --all-features --package phux-rune --package phux-rune-ios
    bash scripts/ui-test.sh
    cargo test --locked --package xtask
    bun test scripts/notice-texts.test.ts

[group('rune')]
[doc('Replay phone views and native effects before GPU paint')]
ui-test: worktree-claim
    cd clients/rune && bash scripts/ui-test.sh

# Each `*_visual_review_frames` test paints through Rune's real renderer;
# the harness (src/test_support/snap.rs) refuses a DIR inside the checkout.
[group('rune')]
[doc('Paint every review frame into absolute DIR/<family>/, or only tests matching FILTER')]
rune-snap DIR FILTER="visual_review_frames": worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    [[ "{{DIR}}" == /* ]] || { echo "rune-snap: DIR must be absolute: {{DIR}}" >&2; exit 2; }
    cd clients/rune
    # All features, as rune-check tests: the opencode-view gallery paints too.
    # A filter that names no test would paint nothing and pass.
    tests="$(cargo test --locked --all-features --lib -- --list "{{FILTER}}")"
    grep -q ': test$' <<<"$tests" || { echo "rune-snap: no test matches {{FILTER}}" >&2; exit 1; }
    # Never a production server's address or another run's preferences.
    unset $(compgen -e | grep -E '^(SIMCTL_CHILD_)?PHUX_')
    RUNE_SNAP_DIR="{{DIR}}" RUNE_PREFS_DIR="{{DIR}}/prefs" \
        cargo test --locked --all-features --lib "{{FILTER}}" -- --test-threads=1

# Claim a fresh DIR, paint every frame into it, then package and check it
# (src/test_support/review.rs). See clients/rune/VISUAL_REVIEW.md.
[group('rune')]
[doc('Paint and package a visual review bundle into a fresh absolute DIR outside the checkout')]
rune-review DIR: worktree-claim
    cd clients/rune && RUNE_REVIEW_DIR="{{DIR}}" cargo test --locked --all-features --lib --quiet test_support::review::claim_review_dir -- --exact
    {{just_executable()}} rune-snap "{{DIR}}"
    cd clients/rune && RUNE_REVIEW_DIR="{{DIR}}" cargo test --locked --all-features --lib --quiet test_support::review::package_review_dir -- --exact
    @echo "Evidence: {{DIR}}/index.html"
    @echo "NOT REVIEWED: complete {{DIR}}/judgments.md after inspecting before and after."

# The motion gate (clients/rune/src/motion_gate.rs): the window driven as a
# person and a server drive it, every frame read for a pop, jump, flicker,
# snap or spring that never settles. Seconds, not minutes: run it after
# every change to how something moves.
[group('rune')]
[doc('Run the motion gate, every cell or those matching CELL, and print each finding')]
rune-motion CELL="": worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    cd clients/rune
    for v in $(env | grep -oE '^(SIMCTL_CHILD_)?PHUX_[A-Za-z0-9_]*' || true); do unset "$v"; done
    out="$(mktemp -d)/motion-gate"
    status=0
    # The phone cells' frames are held to a 120 Hz budget (`src/motion_gate/times.rs`).
    MOTION_GATE="{{CELL}}" MOTION_GATE_OUT="$out" MOTION_GATE_BUDGET=1 \
        cargo test --locked --lib --quiet motion_gate::motion_gate >/dev/null 2>&1 || status=$?
    if [[ -s "$out.times" ]]; then sort -k 12 "$out.times"; fi
    if [[ -s "$out" ]]; then cat "$out"; else
        echo "rune-motion: the gate did not run; cargo test --lib motion_gate::motion_gate shows why" >&2
        exit 1
    fi
    exit $status

# Each cell's frames as the app paints them, the ones that changed, four to
# a row: DIR/<cell>.png and DIR/<cell>.txt (each frame's number and time).
[group('rune')]
[doc('Film the motion gate cells matching CELL into contact sheets under absolute DIR; CROP=x,y,w,h points films a region at full size')]
rune-film DIR CELL="" CROP="": worktree-claim
    #!/usr/bin/env bash
    set -euo pipefail
    [[ "{{DIR}}" == /* ]] || { echo "rune-film: DIR must be absolute: {{DIR}}" >&2; exit 2; }
    cd clients/rune
    for v in $(env | grep -oE '^(SIMCTL_CHILD_)?PHUX_[A-Za-z0-9_]*' || true); do unset "$v"; done
    [[ -z "{{CROP}}" ]] || export RUNE_FILM_CROP="{{CROP}}"
    # Only what this run filmed: DIR may hold an earlier run's films.
    stamp=$(mktemp); trap 'command rm -f "$stamp"' EXIT
    # The gate fails on its findings and still films them.
    MOTION_GATE="{{CELL}}" RUNE_FILM="{{CELL}}" RUNE_FILM_DIR="{{DIR}}" \
        cargo test --locked --lib --quiet motion_gate::motion_gate >/dev/null 2>&1 || true
    films=$(find "{{DIR}}" -maxdepth 1 -name '*.png' -newer "$stamp" 2>/dev/null | sort)
    [[ -n "$films" ]] || { echo "rune-film: nothing filmed; cargo test --lib motion_gate::motion_gate shows why" >&2; exit 1; }
    echo "$films"

[group('rune')]
[doc("Advisories, licenses and sources over Rune's own lockfile")]
rune-deny:
    cargo-deny --manifest-path clients/rune/Cargo.toml --config clients/rune/deny.toml --locked check

# Builds, signs and publishes to the permanent page, then installs over the
# phone's existing pairing (clients/rune/ios/DELIVERY.md). ARGS: local, --rev REV,
# watch, install-watch [MINUTES], uninstall-watch.
[group('rune')]
[doc('Deliver to the registered iPhone; use "local" to qualify main on this Mac')]
phone *ARGS:
    clients/rune/ios/phone.sh {{ARGS}}
